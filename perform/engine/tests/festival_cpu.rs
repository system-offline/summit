//! [perf] The worst set there is: six decks key-shifted under key lock with stems, synced, EQ and filter moving, colour FX on
//! every channel, a frozen reverb on the master, an echo on stems, four sampler loops. What the kept rows of the key
//! shift's reader (`phases.rs`) save, the two readers taking turns every 100 callbacks of the same set.
//! `cargo test --profile fasttest -p perform_engine --test festival_cpu -- --nocapture`
mod common;
mod perf_rig;
use perf_rig::*;
use perform_engine::core::Msg;
use perform_engine::sampler::{SampleAudio, SampleMode};
use perform_engine::Command;
use std::sync::Arc;

const DECKS: usize = 6;

fn rig(stem_fx: bool) -> Rig {
    let mut rig = Rig::with(DECKS, FULL);
    let h = &mut rig.cores[0].1;
    for deck in 0..DECKS as u8 {
        h.command(Command::KeyShift { deck, semitones: [3.0, -2.0, 5.0, -5.0, 1.0, 7.0][deck as usize] }).unwrap();
    }
    for slot in 0..4u8 {
        let a = Arc::new(SampleAudio::new(common::sine(200.0 + 50.0 * slot as f64, 1.9, 0.1), common::SR, None, Some(4.0)));
        perform_engine::sampler::keep(&a);
        h.send(Msg::Sample { slot, audio: Some(a), mode: SampleMode::Loop, level: 0.7 }).unwrap();
        h.command(Command::SamplerPad { slot, down: true, deck: 255 }).unwrap();
    }
    if !stem_fx {
        for unit in [1, 2] {
            h.command(Command::FxPart { unit, part: 0 }).unwrap();
        }
    }
    let mut out = vec![0f32; 256];
    for _ in 0..800 {
        rig.callback(&mut out);
    }
    rig.cores[0].1.command(Command::FxFreeze { unit: 0, on: true }).unwrap();
    rig
}

#[test]
fn six_decks_in_another_key() {
    if cfg!(debug_assertions) {
        return;
    }
    for (frames, stem_fx) in [(128usize, true), (128, false), (64, false)] {
        let mut rig = rig(stem_fx);
        let mut out = vec![0f32; 2 * frames];
        let mut t = [Vec::new(), Vec::new()];
        for k in 0..8000 {
            let rows = k / 100 % 2;
            if k % 100 == 0 {
                rig.cores[0].0.decks.iter_mut().for_each(|d| d.key_rd.on = rows == 1);
            }
            rig.twiddle();
            let c0 = cpu_us();
            rig.callback(&mut out);
            t[rows].push(cpu_us() - c0);
            rig.gc();
        }
        let b = frames as f64 / 48000.0 * 1e6;
        let q = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.total_cmp(b));
            (v.iter().sum::<f64>() / v.len() as f64, v[v.len() / 2], v[v.len() * 99 / 100])
        };
        let (a, z) = (q(&mut t[0]), q(&mut t[1]));
        println!("[perf] 6 decks, {frames} frames, stem FX {stem_fx}: mean {:.0} -> {:.0} µs, median {:.0} -> {:.0}, p99 {:.0} -> {:.0} ({:.0} % -> {:.0} % of {b:.0})", a.0, z.0, a.1, z.1, a.2, z.2, 100.0 * a.2 / b, 100.0 * z.2 / b);
        assert!(z.1 < 0.5 * b, "median {:.0} µs of {b:.0}", z.1);
        assert!(z.0 < a.0, "the rows save nothing");
    }
}
