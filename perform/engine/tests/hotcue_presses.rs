//! [r37] Hot cues pressed over and over: each press is one jump, and what plays between and after them is the track.
//! `cargo test --profile fasttest -p perform_engine --test hotcue_presses -- --nocapture`
mod common;
use common::*;
use perform_engine::{Command, HotcueAction};

/// Chords, a kick on each beat and a hat between: something to hear a buzz in.
fn music(bpm: f64, len: f64, root: f64) -> Vec<f32> {
    let n = secs(len);
    let beat = 60.0 / bpm;
    let mut v = vec![0f32; 2 * n];
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let (b, bar) = (t % beat, (t / (4.0 * beat)) as usize);
        let r = root * [1.0, 1.1892, 0.8909, 1.3348][bar % 4];
        let tau = std::f64::consts::TAU;
        let mut y = 0.0;
        for (k, h) in [1.0, 1.26, 1.5, 2.0, 3.0].iter().enumerate() {
            y += 0.07 * (tau * r * h * t + k as f64).sin();
        }
        y += 0.5 * (-b * 14.0).exp() * (tau * (45.0 * b + 6.0 * (1.0 - (-b * 30.0).exp()))).sin();
        v[2 * i] = y as f32;
        v[2 * i + 1] = y as f32;
    }
    v
}

/// Energy (dB re the signal) above 6 kHz, where the music has none: clicks and buzzes do. The worst 20 ms.
fn harsh(x: &[f32]) -> f64 {
    let mut y: Vec<f64> = x.iter().map(|v| *v as f64).collect();
    for _ in 0..4 {
        // four one-pole high-passes at 6 kHz
        let a = 1.0 / (1.0 + std::f64::consts::TAU * 6000.0 / SR as f64);
        let (mut px, mut py) = (0.0, 0.0);
        for v in y.iter_mut() {
            let o = a * (py + *v - px);
            (px, py) = (*v, o);
            *v = o;
        }
    }
    let sig = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt().max(1e-9);
    y.chunks(882).skip(1).map(|c| (c.iter().map(|v| v * v).sum::<f64>() / c.len() as f64).sqrt()).fold(0.0, f64::max).max(1e-9).log10() * 20.0 - 20.0 * sig.log10()
}

#[test]
fn many_presses() {
    let mut bad = Vec::new();
    for frames in [128usize, 256, 512] {
        for keylock in [false, true] {
            for (mode, name) in ["plain", "from pause", "slip", "loop", "synced follower", "leader of a synced deck", "quantize", "cue at the start", "cue 40 ms in", "stems", "drums out", "echo", "roll", "colour filter"].iter().enumerate() {
                for every in [0.03, 0.09, 0.17, 0.31] {
                    let (mut c, mut h) = core();
                    unity_mixer(&mut h);
                    let grid = |bpm: f64| std::sync::Arc::new(perform_engine::grid::GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.1,"beats_per_bar":4}}}}"#), SR).unwrap());
                    load(&mut h, 0, music(126.0, 40.0, 220.0), Some(126.0));
                    load(&mut h, 1, music(128.0, 40.0, 330.0), Some(128.0));
                    render(&mut c, 256);
                    for d in 0..2u8 {
                        let g = grid([126.0, 128.0][d as usize]);
                        h.send(perform_engine::core::Msg::Grids { deck: d, gen: 1, grids: g }).unwrap();
                        h.command(Command::Keylock { deck: d, on: keylock }).unwrap();
                        h.command(Command::Pitch { deck: d, value: 0.2 }).unwrap();
                    }
                    let two = mode == 4 || mode == 5;
                    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(match mode { 7 => 0.0, 8 => 0.04, _ => 12.137 }) }).unwrap();
                    h.command(Command::Quantize { deck: 0, on: mode == 6 }).unwrap();
                    h.command(Command::Seek { deck: 0, seconds: 5.0 }).unwrap();
                    if mode != 1 { h.command(Command::Play { deck: 0 }).unwrap(); }
                    if mode == 2 { h.command(Command::Slip { deck: 0, on: true }).unwrap(); }
                    if two {
                        h.command(Command::Volume { deck: 1, value: 0.0 }).unwrap();
                        h.command(Command::Play { deck: 1 }).unwrap();
                        render(&mut c, frames * 8);
                        h.command(Command::Sync { deck: if mode == 4 { 0 } else { 1 } }).unwrap();
                    }
                    use perform_engine::fx::{ColourKind, FxKind};
                    use perform_engine::stems::{StemAction, StemSet};
                    if mode == 9 || mode == 10 {
                        let (a, b, c3) = (music(126.0, 40.0, 110.0), music(126.0, 40.0, 165.0), music(126.0, 40.0, 277.0));
                        h.send(perform_engine::core::Msg::Stems { deck: 0, gen: 1, set: std::sync::Arc::new(StemSet::from_f32([&a, &b, &c3], SR, "t")) }).unwrap();
                    }
                    if mode == 10 { h.command(Command::Stem { deck: 0, stem: 1, action: StemAction::Off, level: None }).ok(); }
                    if mode == 11 || mode == 12 {
                        h.command(Command::FxSelect { unit: 0, kind: if mode == 11 { FxKind::Echo } else { FxKind::Roll } }).unwrap();
                        h.command(Command::FxChannel { unit: 0, channel: 0 }).unwrap();
                        h.command(Command::FxOn { unit: 0, on: true }).unwrap();
                    }
                    if mode == 13 {
                        h.command(Command::ColourSelect { kind: ColourKind::Filter }).unwrap();
                        h.command(Command::Colour { deck: 0, value: 0.7 }).unwrap();
                    }
                    let mut buf = vec![0f32; 2 * frames];
                    let mut out: Vec<f32> = Vec::new();
                    let (mut at, mut last, mut jumps, mut wrong) = (0usize, [f64::NAN; 2], [0; 2], 0);
                    let steps = |s: f64| (s * SR as f64 / frames as f64) as usize;
                    for _ in 0..steps(0.6) { c.render(&mut buf); }
                    if mode == 3 { h.command(Command::Loop { deck: 0, beats: 1.0 }).unwrap(); }
                    for _ in 0..steps(0.6) { c.render(&mut buf); }
                    let presses = 12;
                    let gap = steps(every).max(1);
                    let total = gap * presses + steps(1.0);
                    let mut settled = 0;
                    for s in 0..total {
                        if s % gap == 0 && at < presses {
                            h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
                            at += 1;
                        }
                        c.render(&mut buf);
                        out.extend(buf.chunks(2).map(|f| f[0]));
                        let snap = h.snapshot();
                        for d in 0..if two { 2 } else { 1 } {
                            let p = snap.decks[d].position;
                            if (p - last[d] - frames as f64 / SR as f64).abs() > 0.004 {
                                jumps[d] += 1;
                                if s > gap * presses + 8 { settled += 1; }
                            }
                            last[d] = p;
                        }
                        if buf.iter().any(|v| !v.is_finite() || v.abs() > 1.2) { wrong += 1; }
                    }
                    let hs = harsh(&out[2 * frames..]);
                    let zero = out[4 * frames..].chunks(64).filter(|c| c.iter().all(|v| v.abs() < 1e-5)).count();
                    let k = format!("{frames:>3} fr keylock {keylock:<5} {name:<24} every {every:.2}");
                    println!("[presses] {k}: jumps {:>3} / {:>3}, after the last {settled}, harsh {hs:6.1} dB, silent blocks {zero}, wild {wrong}", jumps[0], jumps[1]);
                    if settled > 0 && mode != 3 || jumps[0] > presses + 2 && mode != 3 && mode != 2 || wrong > 0 { bad.push(k); }
                }
            }
        }
    }
    println!("[presses] bad: {}\n{}", bad.len(), bad.join("\n"));
}
