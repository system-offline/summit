//! [sync] Beat sync on static and dynamic grids, measured: two decks on synthetic tracks (tempo
//! steps, ramps, a played track with per-beat jitter), rendered sample-accurately through the
//! engine (offline, each deck's own output captured), the kick flam between the decks measured
//! for 2 minutes. Plus loops, beat jumps and master switching mid-sync, keylock on and off.
//!
//! `cargo test -p perform_engine --test sync_dynamic -- --nocapture` prints the table.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::{GridMode, GridSet, GridSpec, GridsSpec, Marker};
use perform_engine::Command;

const KICK_SIGMA: f64 = 0.0004; // s: Gaussian envelope of the synthetic kick

/// A "kick" (1.5 kHz Gaussian-windowed burst, symmetric) at every beat time, at fractional
/// sample positions.
fn kicks(beats: &[f64], secs: f64) -> Vec<f32> {
    let sr = SR as f64;
    let n = (secs * sr) as usize;
    let mut v = vec![0f32; 2 * n];
    for &tb in beats {
        let c = tb * sr;
        let a = (c - 0.003 * sr).max(0.0) as usize;
        let b = ((c + 0.003 * sr) as usize).min(n);
        for i in a..b {
            let t = (i as f64 - c) / sr;
            let y = (-(t / KICK_SIGMA).powi(2)).exp() * (2.0 * std::f64::consts::PI * 1500.0 * t).cos();
            let s = 0.8 * y as f32;
            v[2 * i] += s;
            v[2 * i + 1] += s;
        }
    }
    v
}

/// Beat times from a tempo function bpm(beat index) starting at `t0`.
fn beat_times(t0: f64, secs: f64, bpm: impl Fn(usize, f64) -> f64) -> Vec<f64> {
    let mut out = vec![];
    let mut t = t0;
    let mut i = 0;
    while t < secs {
        out.push(t);
        t += 60.0 / bpm(i, t);
        i += 1;
    }
    out
}

/// Tiny deterministic PRNG (no dev-dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.next().max(1e-12), self.next());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

struct Material {
    name: &'static str,
    beats: Vec<f64>,
    /// The analyser's dynamic grid: one marker per beat (the hits).
    dynamic: GridSpec,
    /// The analyser's static grid: least-squares constant fit.
    static_: GridSpec,
}

fn material(name: &'static str, beats: Vec<f64>) -> Material {
    let markers: Vec<Marker> = beats
        .windows(2)
        .enumerate()
        .map(|(i, w)| Marker { time: w[0], bpm: 60.0 / (w[1] - w[0]), beat_in_bar: (i % 4) as u8 + 1, flags: 0 })
        .collect();
    let n = beats.len() as f64;
    let (sx, sy) = ((0..beats.len()).map(|i| i as f64).sum::<f64>(), beats.iter().sum::<f64>());
    let sxx = (0..beats.len()).map(|i| (i * i) as f64).sum::<f64>();
    let sxy = beats.iter().enumerate().map(|(i, b)| i as f64 * b).sum::<f64>();
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    let icpt = (sy - slope * sx) / n;
    let bpm = 60.0 / slope;
    Material {
        name,
        beats,
        dynamic: GridSpec { bpm, first_beat: 0.0, beats_per_bar: 4, markers, confidence: Some(0.9), source: Some("analyzed".into()) },
        static_: GridSpec { bpm, first_beat: icpt, beats_per_bar: 4, markers: vec![], confidence: Some(0.9), source: Some("analyzed_static".into()) },
    }
}

const LEN: f64 = 150.0;

/// Smallpools-style whole-BPM tempo map: 8-bar sections at 120, 121, 122, 123, 122, 121 …
fn steps() -> Material {
    let map = [120.0, 121.0, 122.0, 123.0, 122.0, 121.0];
    material("steps 120..123 (whole-BPM map)", beat_times(0.05, LEN, |i, _| map[(i / 32) % map.len()]))
}
/// Smooth accelerando 118 → 130 BPM over the track.
fn ramp() -> Material {
    material("ramp 118->130", beat_times(0.02, LEN, |_, t| 118.0 + 12.0 * t / LEN))
}
/// Played: a pulse drifting ±1.5 BPM around 122 with per-hit scatter (σ 3 ms, ≤ 7 ms).
fn played() -> Material {
    let pulse = beat_times(0.1, LEN, |_, t| 122.0 + 1.5 * (t / 23.0).sin());
    let mut r = Rng(0x5eed);
    let beats = pulse.iter().map(|t| t + (0.003 * r.gauss()).clamp(-0.007, 0.007)).collect();
    material("played 122+-1.5, 3 ms jitter", beats)
}
/// Machine-tight constant tempo (the master deck in most runs).
fn constant(bpm: f64) -> Material {
    material("constant", beat_times(0.0, LEN, |_, _| bpm))
}

fn grids(m: &Material, mode: GridMode) -> Arc<GridSet> {
    let spec = GridsSpec { static_: Some(m.static_.clone()), dynamic: Some(m.dynamic.clone()), mode: Some(mode) };
    Arc::new(GridSet::from_spec(&spec, SR))
}

fn put(h: &mut CoreHandle, deck: u8, m: &Material, mode: GridMode) {
    let t = load(h, deck, kicks(&m.beats, LEN), Some(m.static_.bpm));
    let _ = t;
    h.send(Msg::Grids { deck, gen: deck as u64 + 1, grids: grids(m, mode) }).unwrap();
}

/// Kick times (s of output) in one deck's own output: energy centroid around each burst.
fn detect(x: &[f32], win_ms: f64) -> Vec<f64> {
    let sr = SR as f64;
    let w = (win_ms * 0.001 * sr) as usize;
    let mut out = vec![];
    let mut i = 0;
    let n = x.len();
    while i < n {
        if x[i].abs() > 0.15 {
            let a = i;
            let b = (i + w).min(n);
            let k = (a..b).max_by(|&p, &q| x[p].abs().partial_cmp(&x[q].abs()).unwrap()).unwrap();
            let (lo, hi) = (k.saturating_sub(w), (k + w).min(n));
            let (mut s, mut sw) = (0.0f64, 0.0f64);
            for j in lo..hi {
                let e = (x[j] as f64).powi(2);
                s += e * j as f64;
                sw += e;
            }
            out.push(s / sw / sr);
            i = k + (0.06 * sr) as usize;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Stats {
    n: usize,
    p50: f64,
    p99: f64,
    max: f64,
    missed: usize,
    /// Follower pitch wobble: RMS of its rate around a 4 s moving average, cents (keylock off:
    /// what you hear as pitch movement).
    wobble_cents: f64,
}

/// Flam (ms) between each master kick and the nearest follower kick, within [from, to) s.
fn flam(a: &[f64], b: &[f64], from: f64, to: f64) -> Stats {
    let mut v = vec![];
    let mut missed = 0;
    let mut j = 0;
    for &t in a.iter().filter(|&&t| t >= from && t < to) {
        while j + 1 < b.len() && (b[j + 1] - t).abs() <= (b[j] - t).abs() {
            j += 1;
        }
        match b.get(j) {
            Some(&u) if (u - t).abs() < 0.05 => v.push(((u - t) * 1000.0).abs()),
            _ => missed += 1,
        }
    }
    v.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let q = |p: f64| if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * p).round() as usize] };
    Stats { n: v.len(), p50: q(0.5), p99: q(0.99), max: v.last().copied().unwrap_or(f64::NAN), missed, wobble_cents: f64::NAN }
}

/// Render `secs` capturing decks 0 and 1 separately; `at(t, h)` fires commands at block edges.
fn run(core: &mut Core, h: &mut CoreHandle, secs: f64, mut at: impl FnMut(f64, &mut CoreHandle)) -> (Vec<f32>, Vec<f32>) {
    let block = 256;
    let total = (secs * SR as f64) as usize;
    let (mut a, mut b) = (Vec::with_capacity(total), Vec::with_capacity(total));
    let mut out = vec![0f32; 2 * block];
    let (mut sa, mut sb) = (vec![0f32; 2 * block], vec![0f32; 2 * block]);
    let mut done = 0;
    while done < total {
        at(done as f64 / SR as f64, h);
        {
            let mut stems: [&mut [f32]; 2] = [&mut sa, &mut sb];
            core.render_with_stems(&mut out, Some(&mut stems));
        }
        a.extend(sa.chunks(2).map(|c| c[0]));
        b.extend(sb.chunks(2).map(|c| c[0]));
        done += block;
    }
    (a, b)
}

struct Case {
    master: Material,
    follower: Material,
    mode: GridMode,
    keylock: bool,
}

/// Master on deck 0 from 0 s, follower on deck 1 cued 7.3 s in, synced at 1 s; measure from
/// 5 s to the end (2 minutes and more). Returns the flam stats.
fn measure(c: &Case, events: impl FnMut(f64, &mut CoreHandle)) -> Stats {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    put(&mut h, 0, &c.master, c.mode);
    put(&mut h, 1, &c.follower, c.mode);
    render(&mut core, 256);
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::Keylock { deck: 1, on: c.keylock }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 1, seconds: 7.3 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    let mut events = events;
    let mut synced = false;
    let mut rates = vec![];
    let (a, b) = run(&mut core, &mut h, 128.0, |t, h| {
        if !synced && t >= 1.0 {
            synced = true;
            h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
        }
        if t >= 5.0 {
            rates.push(h.snapshot().decks[1].rate);
        }
        events(t, h);
    });
    let win = if c.keylock { 6.0 } else { 2.0 };
    let (ka, kb) = (detect(&a, win), detect(&b, win));
    let mut s = flam(&ka, &kb, 5.0, 127.0);
    // Wobble: rate vs its 4 s centred moving average (blocks of 256 frames).
    let w = (4.0 * SR as f64 / 256.0) as usize;
    let mut acc = 0.0;
    let mut n = 0;
    for i in w / 2..rates.len().saturating_sub(w / 2) {
        let avg: f64 = rates[i - w / 2..i + w / 2].iter().sum::<f64>() / w as f64;
        acc += (1200.0 * (rates[i] / avg).log2()).powi(2);
        n += 1;
    }
    s.wobble_cents = (acc / n.max(1) as f64).sqrt();
    s
}

fn row(label: &str, s: Stats) {
    eprintln!(
        "| {label:<58} | {:>4} | {:>7.3} | {:>7.3} | {:>7.3} | {:>3} | {:>6.2} |",
        s.n, s.p50, s.p99, s.max, s.missed, s.wobble_cents
    );
}

fn header(title: &str) {
    eprintln!("\n{title}\n| case | kicks | p50 ms | p99 ms | max ms | missed | wobble ¢ rms |\n|---|---|---|---|---|---|---|");
}

#[test]
fn machine_tight_dynamic_sync_is_sub_millisecond() {
    header("Machine-tight material, follower synced to a constant 124 BPM master");
    for keylock in [false, true] {
        for (f, mode) in [(steps(), GridMode::Dynamic), (ramp(), GridMode::Dynamic), (steps(), GridMode::Static), (ramp(), GridMode::Static)] {
            let label = format!("{} / {:?} / keylock {}", f.name, mode, if keylock { "on" } else { "off" });
            let s = measure(&Case { master: constant(124.0), follower: f, mode, keylock }, |_, _| {});
            row(&label, s);
            if mode == GridMode::Dynamic {
                assert!(s.missed == 0, "{label}: missed {}", s.missed);
                assert!(s.p99 < 0.5, "{label}: p99 {} ms", s.p99);
            }
        }
    }
    // Both decks dynamic: a ramping master, a stepping follower.
    for keylock in [false, true] {
        let label = format!("master ramp, follower steps / Dynamic / keylock {}", if keylock { "on" } else { "off" });
        let s = measure(&Case { master: ramp(), follower: steps(), mode: GridMode::Dynamic, keylock }, |_, _| {});
        row(&label, s);
        assert!(s.missed == 0 && s.p99 < 0.5, "{label}: {s:?}");
    }
}

#[test]
fn played_material_is_bounded_and_smooth() {
    header("Played material (per-beat markers on scattered hits), follower synced to 124 BPM");
    for (mode, keylock) in [(GridMode::Dynamic, false), (GridMode::Dynamic, true), (GridMode::Static, false)] {
        let label = format!("{} / {:?} / keylock {}", played().name, mode, if keylock { "on" } else { "off" });
        let s = measure(&Case { master: constant(124.0), follower: played(), mode, keylock }, |_, _| {});
        row(&label, s);
        if mode == GridMode::Dynamic {
            // The hits themselves scatter ±7 ms around the pulse: bounded by that, never lost.
            assert!(s.missed == 0 && s.max < 12.0, "{label}: {s:?}");
        }
    }
}

#[test]
fn loops_jumps_and_master_switch_mid_sync() {
    header("Events mid-sync (dynamic grids: master ramp, follower steps)");
    for keylock in [false, true] {
        let kl = if keylock { "on" } else { "off" };
        // Master 4-beat loop for 8 s, master beat jumps ±8, follower 2-beat loop, follower jump.
        let s = measure(&Case { master: ramp(), follower: steps(), mode: GridMode::Dynamic, keylock }, |t, h| {
            let at = |x: f64| (t - x).abs() < 0.003;
            if at(20.0) {
                h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
            }
            if at(28.0) {
                h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
            }
            if at(40.0) {
                h.command(Command::BeatJump { deck: 0, beats: 8.0 }).unwrap();
            }
            if at(50.0) {
                h.command(Command::BeatJump { deck: 0, beats: -8.0 }).unwrap();
            }
            if at(60.0) {
                h.command(Command::Loop { deck: 1, beats: 2.0 }).unwrap();
            }
            if at(66.0) {
                h.command(Command::Loop { deck: 1, beats: 0.0 }).unwrap();
            }
            if at(75.0) {
                h.command(Command::BeatJump { deck: 1, beats: 16.0 }).unwrap();
            }
        });
        let label = format!("loops + beat jumps on both decks / keylock {kl}");
        row(&label, s);
        assert!(s.missed <= 2 && s.p99 < 0.5, "{label}: {s:?}");

        // Master hand-over: deck 1 becomes master at 30 s, deck 0 syncs to it; back at 80 s.
        let s = measure(&Case { master: ramp(), follower: steps(), mode: GridMode::Dynamic, keylock }, |t, h| {
            let at = |x: f64| (t - x).abs() < 0.003;
            if at(30.0) {
                h.command(Command::Master { deck: 1 }).unwrap();
                h.command(Command::SyncMode { deck: 0, on: true }).unwrap();
            }
            if at(80.0) {
                h.command(Command::Master { deck: 0 }).unwrap();
            }
        });
        let label = format!("master switch 0->1->0 mid-sync / keylock {kl}");
        row(&label, s);
        assert!(s.missed <= 2 && s.p99 < 0.5, "{label}: {s:?}");

        // Grid switch on the follower mid-sync: Static <-> Dynamic.
        let s = measure(&Case { master: constant(124.0), follower: steps(), mode: GridMode::Dynamic, keylock }, |t, h| {
            let at = |x: f64| (t - x).abs() < 0.003;
            if at(40.0) {
                h.command(Command::SyncGrid { deck: 1, mode: GridMode::Static }).unwrap();
            }
            if at(45.0) {
                h.command(Command::SyncGrid { deck: 1, mode: GridMode::Dynamic }).unwrap();
            }
        });
        let label = format!("follower Dynamic->Static->Dynamic at 40/45 s / keylock {kl}");
        row(&label, s);
        assert!(s.p50 < 0.5, "{label}: {s:?}");
    }
}

#[test]
fn scratch_pauses_the_loop_and_relocks() {
    let c = Case { master: constant(124.0), follower: steps(), mode: GridMode::Dynamic, keylock: false };
    let s = measure(&c, |t, h| {
        let at = |x: f64| (t - x).abs() < 0.003;
        if at(30.0) {
            h.command(Command::JogTouch { deck: 1, down: true }).unwrap();
        }
        if t > 30.0 && t < 30.5 {
            h.command(Command::Jog { deck: 1, delta: 3.0, mode: perform_engine::JogMode::Scratch }).unwrap();
        }
        if at(30.5) {
            h.command(Command::JogTouch { deck: 1, down: false }).unwrap();
        }
    });
    header("Scratch on the follower at 30 s");
    row("scratch 0.5 s, then relock", s);
    // The scratch itself flams (by design); from the release on it locks again.
    assert!(s.p50 < 0.5, "{s:?}");
}

/// One deck alone: does a hit come out when `position` says it does? Keylock off and on, at
/// fixed tempos and with the tempo changing every block (as under sync). Returns the error
/// (ms of output: detected − predicted from `position`) as (min, median, max).
fn latency_probe(keylock: bool, rate: f64, wobble: f64, legacy: bool) -> (f64, f64, f64) {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let beats: Vec<f64> = (0..200).map(|i| 0.5 + i as f64 * 0.25).collect();
    load(&mut h, 0, kicks(&beats, 52.0), Some(240.0));
    render(&mut core, 256);
    core.decks[0].legacy_latency = legacy;
    h.command(Command::PitchRange { deck: 0, percent: 16.0 }).unwrap();
    h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
    h.command(Command::Pitch { deck: 0, value: (rate - 1.0) / 0.16 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    let (mut pos, mut out) = (vec![], vec![]);
    let (mut buf, mut sa) = (vec![0f32; 512], vec![0f32; 512]);
    for k in 0..(40 * SR as usize / 256) {
        if wobble > 0.0 {
            let r = rate + wobble * (k as f64 * 0.02).sin();
            h.command(Command::Pitch { deck: 0, value: (r - 1.0) / 0.16 }).unwrap();
        }
        {
            let mut st: [&mut [f32]; 1] = [&mut sa];
            core.render_with_stems(&mut buf, Some(&mut st));
        }
        pos.push(snap(&mut h).decks[0].position);
        out.extend(sa.chunks(2).map(|c| c[0]));
    }
    let det = detect(&out, if keylock { 6.0 } else { 2.0 });
    let mut errs = vec![];
    for &b in &beats {
        if let Some(i) = (1..pos.len()).find(|&i| pos[i - 1] < b && pos[i] >= b) {
            let t = (i as f64 + (b - pos[i - 1]) / (pos[i] - pos[i - 1])) * 256.0 / SR as f64;
            if t < 2.0 {
                continue;
            }
            if let Some(d) = det.iter().map(|d| d - t).min_by(|x, y| x.abs().partial_cmp(&y.abs()).unwrap()) {
                errs.push(d * 1000.0);
            }
        }
    }
    errs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (errs[0], errs[errs.len() / 2], errs[errs.len() - 1])
}

#[test]
fn keylock_latency_probe() {
    eprintln!("\nAudible hit vs reported position, one deck (ms; min / median / max)");
    eprintln!("| keylock | tempo | per-block tempo change | latency model | min | median | max |\n|---|---|---|---|---|---|---|");
    let mut worst: f64 = 0.0;
    for (keylock, rate, wobble) in [
        (false, 1.0, 0.0),
        (false, 1.06, 0.03),
        (true, 0.92, 0.0),
        (true, 0.97, 0.0),
        (true, 1.0, 0.0),
        (true, 1.02, 0.0),
        (true, 1.06, 0.0),
        (true, 1.0, 0.03),
    ] {
        for legacy in [true, false] {
            if !keylock && legacy {
                continue;
            }
            let (a, m, b) = latency_probe(keylock, rate, wobble, legacy);
            let model = if !keylock { "varispeed (exact)" } else if legacy { "old: in + out x tempo" } else { "history + bias" };
            eprintln!("| {keylock} | {rate} | {} | {model} | {a:.3} | {m:.3} | {b:.3} |", if wobble > 0.0 { format!("±{wobble}") } else { "-".into() });
            if !legacy {
                worst = worst.max(a.abs()).max(b.abs());
            }
        }
    }
    assert!(worst < 0.2, "worst {worst} ms");
}
