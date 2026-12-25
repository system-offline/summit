//! When a move really starts, sample-accurately, with key lock off and on: rolls, loop-in / loop-out,
//! loop exit, hot cues. The source is silent but for short bursts at known places, so the output
//! says which part of the track plays when.
//! `cargo test --profile fasttest -p perform_engine --test keylock_moves -- --nocapture`
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::{Command, HotcueAction};

const LO: f64 = 1500.0;
const HI: f64 = 5000.0;

/// A burst (Gaussian, 1 ms wide) of `f` Hz centred at `t` seconds.
fn burst(v: &mut [f32], t: f64, f: f64) {
    let c = t * SR as f64;
    for i in (c as usize).saturating_sub(200)..((c as usize) + 200).min(v.len() / 2) {
        let x = (i as f64 - c) / SR as f64;
        let y = 0.7 * (-(x / 0.0006).powi(2)).exp() * (2.0 * std::f64::consts::PI * f * x).cos();
        v[2 * i] += y as f32;
        v[2 * i + 1] += y as f32;
    }
}

/// Times (s) of the bursts of `f` Hz in `x`, by correlation with a windowed complex tone.
fn find(x: &[f32], f: f64) -> Vec<f64> {
    let w = 2.0 * std::f64::consts::PI * f / SR as f64;
    let half = 60i64;
    let env: Vec<f64> = (0..x.len() as i64)
        .map(|c| {
            let (mut a, mut b) = (0.0, 0.0);
            for k in -half..=half {
                let i = c + k;
                if i >= 0 && i < x.len() as i64 {
                    let g = (-(k as f64 / 29.0).powi(2)).exp() * x[i as usize] as f64;
                    a += g * (w * k as f64).cos();
                    b += g * (w * k as f64).sin();
                }
            }
            (a * a + b * b).sqrt()
        })
        .collect();
    let mut out = Vec::new();
    for i in 1..env.len() - 1 {
        let r = 240.min(i)..(240.min(env.len() - 1 - i));
        if env[i] > 2.5 && env[i - r.start..=i + r.end].iter().all(|&e| e <= env[i]) {
            out.push(i as f64 / SR as f64);
        }
    }
    out
}

struct Rig {
    c: Core,
    h: CoreHandle,
    frames: usize,
}

impl Rig {
    fn new(track: Vec<f32>, bpm: f64, keylock: bool, frames: usize) -> Rig {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, track, Some(bpm));
        render(&mut c, 256);
        let set = perform_engine::grid::GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.0,"beats_per_bar":4}}}}"#), SR).unwrap();
        h.send(perform_engine::core::Msg::Grids { deck: 0, gen: 1, grids: std::sync::Arc::new(set) }).unwrap();
        h.command(Command::Keylock { deck: 0, on: keylock }).unwrap();
        h.command(Command::Pitch { deck: 0, value: 0.5 }).unwrap(); // +3 % (default ±6 % range)
        Rig { c, h, frames }
    }
    fn go(&mut self, secs_: f64) -> Vec<f32> {
        let mut out = vec![0f32; 2 * self.frames];
        let mut res = Vec::new();
        while (res.len() as f64) < secs_ * SR as f64 {
            self.c.render(&mut out);
            res.extend(out.chunks(2).map(|c| c[0]));
        }
        res
    }
    /// Play until the audible position passes `t` seconds; returns it.
    fn until(&mut self, t: f64) -> f64 {
        loop {
            let p = self.h.snapshot().decks[0].position;
            if p >= t {
                return p;
            }
            self.go(self.frames as f64 / SR as f64 * 0.5);
        }
    }
    fn cmd(&mut self, c: Command) {
        self.h.command(c).unwrap();
    }
}

const RATE: f64 = 1.03;

fn nearest(v: &[f64], t: f64) -> f64 {
    v.iter().map(|x| x - t).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(f64::NAN) * 1e3
}

/// (first pass late ms, bursts heard from beyond the loop, exit late ms)
fn roll(bpm: f64, beats: f64, keylock: bool, frames: usize) -> (f64, usize, f64) {
    let beat = 60.0 / bpm;
    let l = beats * beat;
    let b = 16.0 * beat;
    let mut v = vec![0f32; 2 * secs(20.0)];
    burst(&mut v, b + 0.6 * l, LO); // in the loop
    burst(&mut v, b + 1.6 * l, HI); // just past it
    let mut r = Rig::new(v, bpm, keylock, frames);
    r.cmd(Command::Quantize { deck: 0, on: true });
    r.cmd(Command::Seek { deck: 0, seconds: b - 1.0 });
    r.cmd(Command::Play { deck: 0 });
    let p = r.until(b + 0.002);
    r.cmd(Command::Loop { deck: 0, beats });
    let x = r.go(8.0 * l / RATE + 0.1);
    let (lo, hi) = (find(&x, LO), find(&x, HI));
    // Second pass: the first burst the loop itself brings back.
    let due = (b + 1.6 * l - p) / RATE;
    let after: Vec<f64> = lo.iter().copied().filter(|t| *t > due - 0.4 * l).collect();
    let late = after.first().map(|t| (t - due) * 1e3).unwrap_or(f64::NAN);
    // Out again, a third into the loop.
    let mut p = r.h.snapshot().decks[0].position;
    while !(p > b + 0.1 * l && p < b + 0.5 * l) {
        r.go(0.0001);
        p = r.h.snapshot().decks[0].position;
    }
    r.cmd(Command::Loop { deck: 0, beats: 0.0 });
    let y = r.go(3.0 * l / RATE + 0.3);
    let out = find(&y, HI).first().map(|t| (t - (b + 1.6 * l - p) / RATE) * 1e3).unwrap_or(f64::NAN);
    (late, hi.len(), out)
}

/// Loop-in, then loop-out one beat later: (first repeat late ms, bursts heard from beyond)
fn manual(bpm: f64, keylock: bool, frames: usize) -> (f64, usize) {
    let beat = 60.0 / bpm;
    let b = 16.0 * beat;
    let mut v = vec![0f32; 2 * secs(20.0)];
    burst(&mut v, b + 0.02, LO);
    burst(&mut v, b + beat + 0.03, HI);
    let mut r = Rig::new(v, bpm, keylock, frames);
    r.cmd(Command::Seek { deck: 0, seconds: b - 1.0 });
    r.cmd(Command::Play { deck: 0 });
    let a = r.until(b);
    r.cmd(Command::LoopIn { deck: 0 });
    r.until(a + beat);
    r.cmd(Command::LoopOut { deck: 0 });
    let x = r.go(0.8 * beat / RATE);
    // The loop starts over now, at `a` (which may lie a little past `b`).
    (nearest(&find(&x, LO), (b + 0.02 - a) / RATE), find(&x, HI).len())
}

/// Hot cue while playing, a burst 6 ms after the cue: (late ms, its level against the varispeed one dB)
fn hotcue(bpm: f64, keylock: bool, frames: usize, wait: f64) -> (f64, f64) {
    let mut v = vec![0f32; 2 * secs(20.0)];
    burst(&mut v, 12.006, LO);
    burst(&mut v, 13.0, LO); // the same burst in steady play: the reference level
    let mut r = Rig::new(v, bpm, keylock, frames);
    r.cmd(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(12.0) });
    r.cmd(Command::Seek { deck: 0, seconds: 2.0 });
    r.cmd(Command::Play { deck: 0 });
    r.go(0.3 + wait);
    r.cmd(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None });
    let x = r.go(1.2);
    let peak = |a: usize, b: usize| x[a..b].iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
    let head = peak(0, 2400);
    let steady = peak(secs(0.9), secs(1.1));
    (nearest(&find(&x[..4800], LO), 0.006 / RATE), 20.0 * (head / steady).log10())
}

/// Every move starts when it was asked for. (Before: with key lock on, a 1/8 roll began 57-84 ms late and
/// played on past its end, was up to 146 ms late to let go, hot cues came 5 ms late with their attack
/// down by up to 34 dB.)
#[test]
fn moves_start_on_time() {
    for keylock in [false, true] {
        let limit = if keylock { 3.0 } else { 0.05 };
        for bpm in [100.0, 128.0, 174.0] {
            for frames in [64usize, 256, 512] {
                let k = format!("keylock {keylock} {bpm} BPM {frames} fr");
                for beats in [1.0, 0.25, 0.125] {
                    let (late, beyond, exit) = roll(bpm, beats, keylock, frames);
                    println!("[moves] {k}: loop {beats:<5}: second pass {late:+7.2} ms, {beyond} heard past the end, exit {exit:+7.2} ms");
                    assert!(late.abs() < limit && exit.abs() < limit && beyond == 0, "{k} loop {beats}: {late} {beyond} {exit}");
                }
                let (late, beyond) = manual(bpm, keylock, frames);
                println!("[moves] {k}: loop-out   : first repeat {late:+7.2} ms, {beyond} heard past the end");
                assert!(late.abs() < limit && beyond == 0, "{k} loop-out: {late} {beyond}");
                for i in 0..8 {
                    let (late, level) = hotcue(bpm, keylock, frames, i as f64 * 0.0037);
                    println!("[moves] {k}: hot cue    : {late:+.2} ms, attack {level:+.1} dB");
                    assert!(late.abs() < limit.min(1.0) && level.abs() < 2.0, "{k} hot cue: {late} ms {level} dB");
                }
            }
        }
    }
}
