//! Everything a DJ's hands do to a playing deck, at random, for minutes: loops in / out / halved / doubled / moved,
//! hot cues, slip, reverse, key lock, sync, platter, doubles. Between two commands a deck does one thing only: it
//! plays on, at its speed, round its loop. No jump nobody asked for, no racing, no clicks, no NaN.
//! `MONKEY=seed` replays one run. `cargo test --profile fasttest -p perform_engine --test dj_monkey -- --nocapture`
mod common;
use common::*;
use perform_engine::core::Msg;
use perform_engine::grid::GridSet;
use perform_engine::{Command, HotcueAction, JogMode};
use std::sync::Arc;

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
    fn f(&mut self) -> f64 {
        self.n(1 << 20) as f64 / (1 << 20) as f64
    }
}

const LEN: f64 = 24.0;

fn track(bpm: f64, f: f64) -> Vec<f32> {
    let n = secs(LEN);
    let mut v = vec![0f32; 2 * n];
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let b = t % (60.0 / bpm);
        let y = 0.2 * (std::f64::consts::TAU * f * t).sin() + 0.4 * (-b * 14.0).exp() * (std::f64::consts::TAU * 50.0 * b).sin();
        v[2 * i] = y as f32;
        v[2 * i + 1] = y as f32;
    }
    v
}

fn command(r: &mut Rng, touched: &mut bool, slip: &mut bool, rev: &mut bool) -> Command {
    let deck = 0;
    let beats = [0.0, 0.03125, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0][r.n(10)];
    match r.n(20) {
        0 | 1 => Command::Loop { deck, beats },
        2 => Command::LoopIn { deck },
        3 => Command::LoopOut { deck },
        4 => Command::Reloop { deck },
        5 | 6 => Command::BeatJump { deck, beats: [-16.0, -4.0, -1.0, 1.0, 4.0, 16.0][r.n(6)] },
        7..=9 => Command::Hotcue { deck, index: r.n(4) as u8, action: HotcueAction::Trigger, seconds: None },
        10 => {
            *slip = !*slip;
            Command::Slip { deck, on: *slip }
        }
        11 => {
            *rev = !*rev;
            Command::Reverse { deck, on: *rev }
        }
        12 => Command::Keylock { deck, on: r.n(2) == 0 },
        13 => Command::Sync { deck },
        14 => Command::Pitch { deck, value: r.f() * 2.0 - 1.0 },
        15 => Command::Quantize { deck, on: r.n(2) == 0 },
        16 | 17 => {
            *touched = !*touched;
            Command::JogTouch { deck, down: *touched }
        }
        18 => Command::Jog { deck, delta: r.f() * 20.0 - 10.0, mode: if *touched { JogMode::Scratch } else { JogMode::Nudge } },
        _ => Command::Play { deck },
    }
}

fn run(seed: u64) -> Vec<String> {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    for (d, bpm) in [(0u8, 126.0), (1, 128.0)] {
        load(&mut h, d, track(bpm, 220.0 + 110.0 * d as f64), Some(bpm));
        render(&mut c, 256);
        let g = GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.1,"beats_per_bar":4}}}}"#), SR).unwrap();
        h.send(Msg::Grids { deck: d, gen: d as u64 + 1, grids: Arc::new(g) }).unwrap();
    }
    for (i, s) in [0.0, 0.05, 9.3, LEN - 0.08].into_iter().enumerate() {
        h.command(Command::Hotcue { deck: 0, index: i as u8, action: HotcueAction::Set, seconds: Some(s) }).unwrap();
    }
    h.command(Command::Volume { deck: 1, value: 0.0 }).unwrap();
    h.command(Command::Loop { deck: 1, beats: 16.0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    let frames = [64usize, 128, 256, 512, 441][r.n(5)];
    let mut buf = vec![0f32; 2 * frames];
    let (mut touched, mut slip, mut rev) = (false, false, false);
    let mut log: Vec<String> = Vec::new();
    let mut bad = Vec::new();
    let mut last: Option<perform_engine::state::DeckSnap> = None;
    let mut quant_jump_left = 0.0f64;
    for step in 0..60 {
        let prev_snap = h.snapshot().decks[0].clone();
        let cmd = command(&mut r, &mut touched, &mut slip, &mut rev);
        match cmd {
            // [H5] An early quantized hotcue trigger while playing defers its jump to the next 1/4-beat grid tick.
            Command::Hotcue { action: HotcueAction::Trigger, .. } if prev_snap.quantize && prev_snap.playing && !touched && !rev => {
                quant_jump_left = 0.20;
            }
            Command::Quantize { on: false, .. }
            | Command::JogTouch { .. }
            | Command::Reverse { .. }
            | Command::Loop { .. }
            | Command::LoopOut { .. }
            | Command::Reloop { .. }
            | Command::BeatJump { .. } => {
                quant_jump_left = 0.0;
            }
            _ => {}
        }
        h.command(cmd).unwrap();
        log.push(format!("{cmd:?}"));
        let blocks = (r.f().powi(2) * 0.6 * SR as f64 / frames as f64) as usize + 1;
        let mut jumps = 0;
        for b in 0..blocks {
            c.render(&mut buf);
            let s = h.snapshot().decks[0].clone();
            let t = (b * frames) as f64 / SR as f64;
            let mut say = |why: String| {
                if bad.len() < 3 {
                    let from = log.len().saturating_sub(9);
                    bad.push(format!("seed {seed} ({frames} fr) step {step} +{:.0} ms: {why}; loop {:.3}..{:.3} pos {:.3} speed {:.3} keylock {} slip {} rev {} sync {}\n     {}", t * 1e3, s.loop_start, s.loop_end, s.position, s.speed, s.keylock, s.slip, s.reverse, s.synced, log[from..].join("\n     ")));
                }
            };
            if buf.iter().any(|v| !v.is_finite() || v.abs() > 1.3) {
                say("wild samples".into());
            }
            if s.speed.abs() > 1.6 && !(touched && t < 0.3) {
                say(format!("runs at {:.2}x", s.speed));
            }
            let dt = frames as f64 / SR as f64;
            if let Some(l) = last.as_ref().filter(|l| t > 0.03 && !touched && s.running && l.running && s.position > 0.001 && s.position < LEN - 0.001) {
                let mut off = s.position - l.position - 0.5 * (s.speed + l.speed) * dt;
                let ll = s.loop_end - s.loop_start;
                if ll > 0.0 {
                    off -= ll * (off / ll).round();
                }
                if off.abs() > 0.0035 {
                    if quant_jump_left > 0.0 {
                        quant_jump_left = 0.0;
                    } else {
                        jumps += 1;
                        if jumps == 1 {
                            say(format!("jumps by itself, {:+.1} ms", off * 1e3));
                        }
                    }
                }
            }
            quant_jump_left = (quant_jump_left - dt).max(0.0);
            last = Some(s);
        }
        if !h.snapshot().decks[0].playing && !touched {
            // Ran out at an end: back into the middle.
            if rev { rev = false; h.command(Command::Reverse { deck: 0, on: false }).unwrap(); }
            h.command(Command::Seek { deck: 0, seconds: 8.0 }).unwrap();
            h.command(Command::Play { deck: 0 }).unwrap();
            log.push("(ran out: seek 8, play)".into());
            for _ in 0..(SR as usize / 10 / frames) { c.render(&mut buf); }
            last = None;
        }
    }
    bad
}

#[test]
fn a_deck_only_does_what_it_is_told() {
    if let Some(seed) = std::env::var("MONKEY").ok().and_then(|s| s.parse().ok()) {
        println!("{}", run(seed).join("\n"));
        return;
    }
    let (mut n, mut all) = (0, Vec::new());
    for seed in 1..=std::env::var("MONKEYS").ok().and_then(|s| s.parse().ok()).unwrap_or(40) {
        let b = run(seed);
        n += !b.is_empty() as usize;
        all.extend(b.into_iter().take(1));
    }
    println!("[monkey] {n} runs went wrong");
    assert!(all.is_empty(), "{}", all[..all.len().min(6)].join("\n"));
}
