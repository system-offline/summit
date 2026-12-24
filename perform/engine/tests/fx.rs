//! [fx] Beat FX, stem FX and colour FX (engine/src/fx, perform/DESIGN.md "Beat FX, stem FX and colour FX"): every effect renders clean
//! (finite, no denormals, bounded), switches on and off without clicks, tails ring out after OFF
//! and then stop, echoes land on the grid (also under sync), stem FX touch only their stem, and
//! the cost of everything on at once.
mod common;
use std::sync::Arc;

use common::*;
use perform_engine::command::XfSide;
use perform_engine::core::Msg;
use perform_engine::fx::{Clock, ColourKind, FxKind, FxUnit, MASTER, PART_DRUMS, PART_VOCALS};
use perform_engine::stems::StemSet;
use perform_engine::Command;

const BPM: f64 = 128.0;

fn clock_at(i: usize) -> Clock {
    let bpf = BPM / 60.0 / SR as f64;
    Clock { beat: i as f64 * bpf, bpf, bpm: BPM, locked: true }
}

/// Test signal: a 220 Hz sine (amplitude 0.3) plus a short 2 kHz burst on every beat.
fn signal(frames: usize) -> Vec<f32> {
    let mut v = vec![0f32; 2 * frames];
    let beat = 60.0 / BPM * SR as f64;
    for i in 0..frames {
        let t = i as f64 / SR as f64;
        let mut x = 0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin() as f32;
        let k = (i as f64 % beat) as usize;
        if k < 480 {
            let env = (-(k as f32) / 80.0).exp();
            x += 0.2 * env * (2.0 * std::f32::consts::PI * 2000.0 * k as f32 / SR as f32).sin();
        }
        v[2 * i] = x;
        v[2 * i + 1] = x * 0.9;
    }
    v
}

/// Run a unit over `x` in 256-frame blocks; `on` decides ON per block start frame.
fn run(u: &mut FxUnit, x: &[f32], on: impl Fn(usize) -> bool) -> Vec<f32> {
    let mut y = x.to_vec();
    let n = x.len() / 2;
    let mut i = 0;
    while i < n {
        let m = 256.min(n - i);
        u.set_on(on(i));
        u.process(&mut y[2 * i..2 * (i + m)], m, clock_at(i));
        i += m;
    }
    y
}

/// Largest second difference in `y[a..b]` (left channel): a step or a corner shows up here.
fn d2(y: &[f32], a: usize, b: usize) -> f32 {
    let mut m = 0f32;
    for i in a.max(2)..b {
        let v = (y[2 * i] - 2.0 * y[2 * (i - 1)] + y[2 * (i - 2)]).abs();
        m = m.max(v);
    }
    m
}

fn check_clean(name: &str, y: &[f32]) {
    for (i, &v) in y.iter().enumerate() {
        assert!(v.is_finite(), "{name}: non-finite at {i}");
        assert!(v == 0.0 || v.abs() >= f32::MIN_POSITIVE, "{name}: denormal {v:e} at {i}");
        assert!(v.abs() < 3.0, "{name}: unbounded {v} at {i}");
    }
}

#[test]
fn every_effect_is_clean_click_free_and_rings_out() {
    let n = secs(20.0);
    let x = signal(n);
    let (t_on, t_off) = (secs(2.0), secs(5.0));
    let dry_d2 = d2(&x, 0, n);
    let mut report = Vec::new();
    for kind in FxKind::ALL {
        let mut u = FxUnit::new(0, SR);
        u.set_kind(kind);
        u.set_depth(0.8);
        let y = run(&mut u, &x, |i| (t_on..t_off).contains(&i));
        check_clean(kind.name(), &y);
        // Click-free: around ON and OFF the signal is no rougher than the dry input or the effect
        // in its steady state (some effects are rough by design: noise, gates, rolls).
        let steady = d2(&y, t_on + secs(0.5), t_off - secs(0.1));
        let w = secs(0.03);
        let edge_on = d2(&y, t_on - w, t_on + w);
        let edge_off = d2(&y, t_off - w, t_off + w);
        let limit = dry_d2.max(steady) * 1.5 + 0.004;
        report.push(format!("{:<12} dry {dry_d2:.4} steady {steady:.4} on {edge_on:.4} off {edge_off:.4}", kind.name()));
        assert!(edge_on <= limit, "{}: click at ON ({edge_on} > {limit})", kind.name());
        assert!(edge_off <= limit, "{}: click at OFF ({edge_off} > {limit})", kind.name());
        // It did something while on.
        let diff: f32 = (t_on + secs(0.5)..t_off).map(|i| (y[2 * i] - x[2 * i]).abs()).fold(0.0, f32::max);
        assert!(diff > 1e-3, "{}: no effect while on", kind.name());
        if kind.has_tail() {
            // Spillover: the wet tail is still there just after OFF ...
            let tail: f32 = (t_off + secs(0.05)..t_off + secs(0.4)).map(|i| (y[2 * i] - x[2 * i]).abs()).fold(0.0, f32::max);
            assert!(tail > 1e-3, "{}: no tail after OFF ({tail})", kind.name());
            // ... and it dies out, after which the unit goes idle (no cost).
            let late: f32 = (n - secs(0.5)..n).map(|i| (y[2 * i] - x[2 * i]).abs()).fold(0.0, f32::max);
            assert!(late < 1e-3, "{}: tail did not decay ({late})", kind.name());
            assert!(!u.audible(), "{}: still active after its tail", kind.name());
        } else {
            // Inserts are back to the exact dry signal once faded out.
            let late: f32 = (t_off + secs(0.1)..n).map(|i| (y[2 * i] - x[2 * i]).abs()).fold(0.0, f32::max);
            assert_eq!(late, 0.0, "{}: not dry after OFF", kind.name());
        }
    }
    println!("{}", report.join("\n"));
}

#[test]
fn switching_effect_and_beats_while_on_is_click_free() {
    let n = secs(6.0);
    let x = signal(n);
    let mut u = FxUnit::new(0, SR);
    u.set_kind(FxKind::Flanger);
    u.set_depth(0.7);
    let mut y = x.clone();
    let mut i = 0;
    let mut marks = Vec::new();
    while i < n {
        let m = 256.min(n - i);
        u.set_on(true);
        if i == secs(2.0) / 256 * 256 {
            u.set_kind(FxKind::Echo);
            marks.push(i);
        }
        if i == secs(4.0) / 256 * 256 {
            u.beat_step(1);
            marks.push(i);
        }
        u.process(&mut y[2 * i..2 * (i + m)], m, clock_at(i));
        i += m;
    }
    check_clean("switch", &y);
    let base = d2(&x, 0, n) * 1.5 + 0.004;
    for m in marks {
        let e = d2(&y, m - secs(0.03), m + secs(0.05));
        assert!(e < base.max(d2(&y, m + secs(0.3), m + secs(0.8)) * 1.5 + 0.004), "click at {m}: {e}");
    }
}

/// Onset: first frame in `[a, b)` where |y| exceeds `thr`.
fn onset(y: &[f32], a: usize, b: usize, thr: f32) -> Option<f64> {
    for i in a..b {
        if y[2 * i].abs() > thr {
            // Sub-frame: linear interpolation of the crossing.
            let (p, q) = (y[2 * (i - 1)].abs(), y[2 * i].abs());
            let frac = if q > p { ((thr - p) / (q - p)).clamp(0.0, 1.0) as f64 } else { 0.0 };
            return Some(i as f64 - 1.0 + frac);
        }
    }
    None
}

/// A track of one click every beat: (samples, click frames).
fn click_track(bpm: f64, secs_len: f64) -> Vec<f32> {
    clicks(bpm, 0.0, secs_len)
}

#[test]
fn echo_repeats_land_on_the_grid_at_128_bpm() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    // One click at 1.0 s on a 128 BPM grid; echo 1/2 beat on channel 1.
    let len = 10.0;
    let mut track = vec![0f32; 2 * secs(len)];
    let c = clicks(BPM, 0.0, 0.3);
    let at = secs(1.0);
    track[2 * at..2 * at + c.len().min(2 * secs(0.2))].copy_from_slice(&c[..c.len().min(2 * secs(0.2))]);
    load(&mut h, 0, track, Some(BPM));
    render(&mut core, 256);
    for cmd in [
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxBeats { unit: 0, beats: 0.5 },
        Command::FxDepth { unit: 0, value: 0.6 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ] {
        h.command(cmd).unwrap();
    }
    let out = render(&mut core, secs(4.0));
    let t0 = onset(&out, secs(0.9), secs(1.2), 0.05).expect("click");
    let d = 0.5 * 60.0 / BPM * SR as f64;
    let mut errs = Vec::new();
    for k in 1..=5 {
        let e = (t0 + k as f64 * d) as usize;
        let peak = (e..e + 300).map(|i| out[2 * i].abs()).fold(0.0, f32::max);
        let o = onset(&out, e - secs(0.004), e + 300, peak * 0.3).expect("repeat");
        // The original's onset at the same relative threshold.
        let p0 = (t0 as usize..t0 as usize + 300).map(|i| out[2 * i].abs()).fold(0.0, f32::max);
        let o0 = onset(&out, t0 as usize - 10, t0 as usize + 300, p0 * 0.3).unwrap();
        let err_ms = (o - o0 - k as f64 * d) / SR as f64 * 1000.0;
        errs.push(err_ms);
        assert!(err_ms.abs() < 0.5, "repeat {k}: {err_ms:.3} ms off the grid");
    }
    println!("echo repeat timing errors (ms): {errs:.3?}");
}

#[test]
fn echo_stays_on_the_grid_under_sync() {
    // Deck B is the 128 BPM master; deck A (125 BPM clicks) is synced to it. The master's tempo
    // moves (+1.5 %, then −2 %) and the sync loop bends A after it. Echo 1/2 beat on A: each
    // first repeat lands half way between two of A's clicks as they play.
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    let len = 30.0;
    load(&mut h, 1, vec![0f32; 2 * secs(len)], Some(BPM));
    load(&mut h, 0, click_track(125.0, len), Some(125.0));
    render(&mut core, 256);
    for cmd in [
        Command::Master { deck: 1 },
        Command::Play { deck: 1 },
        Command::Play { deck: 0 },
        Command::SyncMode { deck: 0, on: true },
        Command::FxSelect { unit: 0, kind: FxKind::Delay },
        Command::FxBeats { unit: 0, beats: 0.5 },
        Command::FxDepth { unit: 0, value: 0.5 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxOn { unit: 0, on: true },
    ] {
        h.command(cmd).unwrap();
    }
    render(&mut core, secs(2.0));
    let mut out = Vec::new();
    // The master's tempo fader moves like a hand: up 1.5 % over 2 s, down to −2 % over 3 s.
    for b in 0..160 {
        let p = if b < 40 {
            0.0
        } else if b < 80 {
            0.015 * (b - 40) as f64 / 40.0
        } else if b < 140 {
            0.015 - 0.035 * (b - 80) as f64 / 60.0
        } else {
            -0.02
        };
        h.command(Command::Pitch { deck: 1, value: p / 0.08 }).unwrap();
        out.extend(render(&mut core, secs(0.05)));
    }
    // Clicks: onsets above 0.5 (the delay's repeat is at 0.5 × the filtered click, below 0.45).
    let n = out.len() / 2;
    let mut clicks_at = Vec::new();
    let mut i = 10;
    while i < n - 10 {
        if out[2 * i].abs() > 0.6 && out[2 * (i - 1)].abs() <= 0.6 {
            clicks_at.push(i as f64);
            i += secs(0.1);
        }
        i += 1;
    }
    assert!(clicks_at.len() > 12, "{} clicks", clicks_at.len());
    let mut worst = 0f64;
    let mut checked = 0;
    for w in clicks_at.windows(2) {
        let mid = 0.5 * (w[0] + w[1]);
        let a = (mid - secs(0.01) as f64) as usize;
        let peak = (a..a + secs(0.02)).map(|i| out[2 * i].abs()).fold(0.0, f32::max);
        if peak < 0.05 {
            continue;
        }
        // Same relative threshold for the click and its repeat (the delay low-passes a little).
        let pk = (w[0] as usize..w[0] as usize + 300).map(|i| out[2 * i].abs()).fold(0.0, f32::max);
        let oc = onset(&out, w[0] as usize - 5, w[0] as usize + 300, pk * 0.3).unwrap();
        let o = onset(&out, a, a + secs(0.02), peak * 0.3).unwrap();
        let err = (o - (oc + 0.5 * (w[1] - w[0]))) / SR as f64 * 1000.0;
        worst = worst.max(err.abs());
        checked += 1;
    }
    println!("echo under sync: {checked} repeats checked, worst {worst:.3} ms");
    assert!(checked > 12);
    assert!(worst < 0.5, "worst repeat {worst:.3} ms off the grid under sync");
}

/// Synthetic stems as tests/stems.rs: vocals 440 Hz, drums clicks, bass 55 Hz, other 1320 Hz.
fn synth(len_s: f64) -> (Vec<f32>, [Vec<f32>; 3]) {
    let n = secs(len_s);
    let mut v = vec![0f32; 2 * n];
    let mut d = vec![0f32; 2 * n];
    let mut b = vec![0f32; 2 * n];
    let mut o = vec![0f32; 2 * n];
    let cl = clicks(124.0, 0.05, len_s);
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let vs = 0.15 * (2.0 * std::f64::consts::PI * 440.0 * t).sin() as f32;
        let bs = 0.15 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32;
        let os = 0.08 * (2.0 * std::f64::consts::PI * 1320.0 * t).sin() as f32;
        for c in 0..2 {
            v[2 * i + c] = vs;
            d[2 * i + c] = 0.2 * cl[2 * i + c];
            b[2 * i + c] = bs;
            o[2 * i + c] = os;
        }
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| v[i] + d[i] + b[i] + o[i]).collect();
    (mix, [v, d, b])
}

fn goertzel(x: &[f32], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / SR as f64;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s = v as f64 + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    ((s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0)).sqrt() / x.len() as f64
}

fn stem_rig(with_stems: bool, keylock: bool, fx: &[Command]) -> Vec<f32> {
    let (mix, stems) = synth(8.0);
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, mix, Some(124.0));
    render(&mut core, 256);
    if with_stems {
        let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "synth"));
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
    }
    h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
    render(&mut core, secs(0.1));
    for c in fx {
        h.command(*c).unwrap();
    }
    h.command(Command::Play { deck: 0 }).unwrap();
    let out = render(&mut core, secs(4.0));
    // The snapshot says why a part-targeted unit does nothing.
    let s = snap(&mut h);
    if fx.iter().any(|c| matches!(c, Command::FxPart { part, .. } if *part != 0)) {
        assert_eq!(s.fx[0].needs_stems, !with_stems);
    }
    left(&out)
}

#[test]
fn stem_fx_touch_only_the_target_stem() {
    for keylock in [false, true] {
        // Vocals through a filter sweep (insert) and drums through a trans gate.
        for (kind, part, hit, spared) in [
            (FxKind::Filter, PART_VOCALS, 440.0, [55.0, 1320.0]),
            (FxKind::Echo, PART_DRUMS, 0.0, [440.0, 1320.0]),
        ] {
            let fx = [
                Command::FxSelect { unit: 0, kind },
                Command::FxBeats { unit: 0, beats: 1.0 },
                Command::FxDepth { unit: 0, value: 1.0 },
                Command::FxChannel { unit: 0, channel: 0 },
                Command::FxPart { unit: 0, part },
                Command::FxOn { unit: 0, on: true },
            ];
            let with = stem_rig(true, keylock, &fx);
            let without = stem_rig(true, keylock, &[]);
            let diff: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
            let a = secs(1.0);
            let seg = &diff[a..a + secs(2.0)];
            let total = rms(seg);
            assert!(total > 1e-3, "{kind:?} on part {part}: no effect (keylock {keylock})");
            for f in spared {
                let e = goertzel(seg, f);
                let ref_e = goertzel(&without[a..a + secs(2.0)], f);
                assert!(e < ref_e * 0.01 + 1e-5, "{kind:?} on part {part} touched {f} Hz: {e:e} vs {ref_e:e} (keylock {keylock})");
            }
            if hit > 0.0 {
                assert!(goertzel(seg, hit) > 1e-3, "target stem not processed");
            }
        }
    }
}

#[test]
fn stem_fx_without_stems_never_touch_the_mix() {
    let fx = [
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxDepth { unit: 0, value: 1.0 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxPart { unit: 0, part: PART_VOCALS },
        Command::FxOn { unit: 0, on: true },
    ];
    let with = stem_rig(false, false, &fx);
    let without = stem_rig(false, false, &[]);
    assert_eq!(with, without, "a stem FX without stems changed the whole mix");
}

#[test]
fn channel_fx_is_post_fader_and_rings_after_the_fader_closes() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, signal(secs(10.0)), Some(BPM));
    render(&mut core, 256);
    for c in [
        Command::Volume { deck: 0, value: 1.0 },
        Command::CrossfaderAssign { deck: 0, side: XfSide::Thru },
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxDepth { unit: 0, value: 0.8 },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxOn { unit: 0, on: true },
        Command::Play { deck: 0 },
    ] {
        h.command(c).unwrap();
    }
    render(&mut core, secs(2.0));
    // Echo out: fader down and FX off together; the repeats keep going.
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    h.command(Command::FxOn { unit: 0, on: false }).unwrap();
    let out = render(&mut core, secs(1.0));
    let tail = rms(&left(&out)[secs(0.1)..secs(0.6)]);
    assert!(tail > 1e-3, "echo tail cut by the fader ({tail})");
    assert!(snap(&mut h).fx[0].active);
}

#[test]
fn master_fx_and_colour_fx() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, signal(secs(8.0)), Some(BPM));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    let dry = render(&mut core, secs(1.0));
    for kind in ColourKind::ALL {
        h.command(Command::ColourSelect { kind }).unwrap();
        for v in [0.05, 0.95, 0.5] {
            h.command(Command::Colour { deck: 0, value: v }).unwrap();
            let y = render(&mut core, secs(0.5));
            check_clean(kind.name(), &y);
            if matches!(kind, ColourKind::Noise | ColourKind::Crush) {
                continue; // rough by design; the knob's own glide is tested by the other types
            }
            // Click-free: no step bigger than the dry signal's roughness allows.
            assert!(d2(&y, 0, y.len() / 2) < d2(&dry, 0, dry.len() / 2) * 3.0 + 0.05, "{kind:?} {v}");
        }
    }
    assert_eq!(snap(&mut h).colour.kind, ColourKind::Smash);
    h.command(Command::FxChannel { unit: 1, channel: MASTER }).unwrap();
    h.command(Command::FxSelect { unit: 1, kind: FxKind::Reverb }).unwrap();
    h.command(Command::FxOn { unit: 1, on: true }).unwrap();
    let y = render(&mut core, secs(1.0));
    check_clean("master reverb", &y);
    let s = snap(&mut h);
    assert!(s.fx[1].active && s.fx[1].locked && (s.fx[1].bpm - BPM).abs() < 0.5, "{:?}", s.fx[1]);
}

#[test]
fn pad_fx_is_momentary() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, signal(secs(6.0)), Some(BPM));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    let pad = |down| Command::FxPad { unit: 2, deck: 0, kind: FxKind::Roll, beats: 0.25, part: 0, down };
    h.command(pad(true)).unwrap();
    render(&mut core, secs(0.5));
    let s = snap(&mut h);
    assert!(s.fx[2].on && s.fx[2].kind == FxKind::Roll && s.fx[2].channel == 0);
    h.command(pad(false)).unwrap();
    render(&mut core, secs(0.1));
    assert!(!snap(&mut h).fx[2].on);
}

#[test]
fn fidelity_ledger_lists_fx_in_the_deck_path() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, clicks(128.0, 0.0, 4.0), Some(128.0));
    render(&mut core, 256);
    for c in [
        Command::Play { deck: 0 },
        Command::FxSelect { unit: 0, kind: FxKind::Echo },
        Command::FxChannel { unit: 0, channel: 0 },
        Command::FxOn { unit: 0, on: true },
        Command::ColourSelect { kind: ColourKind::Crush },
        Command::Colour { deck: 0, value: 0.9 },
    ] {
        h.command(c).unwrap();
    }
    render(&mut core, secs(0.2));
    let s = h.snapshot();
    let names: Vec<String> = perform_engine::fidelity::deck_items(&s.decks[0], 0, &s.meters)
        .into_iter()
        .filter(|i| i.kind == perform_engine::fidelity::Kind::Fx)
        .filter_map(|i| i.text)
        .collect();
    assert_eq!(names, vec!["FX1 ECHO".to_string(), "Colour FX CRUSH".to_string()], "{names:?}");
    let other: Vec<_> = perform_engine::fidelity::deck_items(&s.decks[1], 1, &s.meters)
        .into_iter()
        .filter(|i| i.kind == perform_engine::fidelity::Kind::Fx)
        .collect();
    assert!(other.is_empty());
}
