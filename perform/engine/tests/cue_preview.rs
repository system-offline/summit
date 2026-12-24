//! CUE held on a stopped deck plays from the cue point, the same place at every press, whatever the other decks do
//! (2026-12-24: with SYNC on, each press jumped into phase with the master, up to half a beat from the cue).
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::GridSet;
use perform_engine::Command;
use std::sync::Arc;

const CUE: f64 = 4.1;

fn noise(seed: u64) -> Vec<f32> {
    let mut x = seed | 1;
    (0..secs(30.0))
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = 0.6 * ((x >> 40) as f32 / (1u64 << 24) as f32 - 0.5);
            [v, v]
        })
        .collect()
}

/// Deck 1 plays, silent; deck 0 stands at its cue.
fn rig(keylock: bool, sync: bool, bpm: f64) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    for (d, b) in [(0u8, bpm), (1, 128.0)] {
        load(&mut h, d, noise(77 + d as u64), Some(b));
        render(&mut c, 256);
        let g = GridSet::from_json(&format!(r#"{{"static":{{"bpm":{b},"first_beat":0.02,"beats_per_bar":4}}}}"#), SR).unwrap();
        h.send(Msg::Grids { deck: d, gen: d as u64 + 1, grids: Arc::new(g) }).unwrap();
        h.command(Command::Keylock { deck: d, on: keylock }).unwrap();
    }
    h.command(Command::Volume { deck: 1, value: 0.0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    h.command(Command::Seek { deck: 0, seconds: CUE }).unwrap();
    render(&mut c, 4096);
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    render(&mut c, 4096);
    if sync {
        h.command(Command::Sync { deck: 0 }).unwrap();
        render(&mut c, 4096);
    }
    (c, h)
}

#[test]
fn every_press_starts_at_the_cue() {
    let src = left(&noise(77));
    let mut bad = vec![];
    for sync in [false, true] {
        for keylock in [false, true] {
            for bpm in [128.0, 126.0] {
                let (mut c, mut h) = rig(keylock, sync, bpm);
                let mut at = vec![];
                for k in 0..12 {
                    h.command(Command::Cue { deck: 0, down: true }).unwrap();
                    let x = left(&render(&mut c, secs(0.12)));
                    let s = h.snapshot().decks[0].clone();
                    at.push((s.position - CUE) * 1000.0);
                    if bpm == 128.0 {
                        // Heard: which place of the track is 40 to 60 ms after the press?
                        let (a, n) = (secs(0.04), secs(0.02));
                        let from = secs(CUE - 0.3);
                        let best = (0..secs(0.6)).max_by(|&i, &j| {
                            let f = |o: usize| (0..n).map(|q| x[a + q] * src[from + o + q]).sum::<f32>();
                            f(i).total_cmp(&f(j))
                        });
                        let heard = (from + best.unwrap()) as f64 / SR as f64 - CUE - 0.04;
                        if heard.abs() > 0.012 {
                            bad.push(format!("sync {sync} keylock {keylock}: press {k} is heard from {:.1} ms beside the cue", heard * 1000.0));
                        }
                    }
                    h.command(Command::Cue { deck: 0, down: false }).unwrap();
                    // Presses all round the beat, some very quick.
                    render(&mut c, secs([0.31, 0.02, 0.17][k % 3]));
                }
                let (lo, hi) = at.iter().fold((f64::MAX, f64::MIN), |m, v| (m.0.min(*v), m.1.max(*v)));
                println!("[cue] sync {sync:<5} keylock {keylock:<5} {bpm}: 120 ms after the press at {lo:.2} to {hi:.2} ms");
                if hi - lo > 1.0 {
                    bad.push(format!("sync {sync} keylock {keylock} {bpm}: spread of {:.1} ms", hi - lo));
                }
                let s = h.snapshot().decks[0].clone();
                if (s.position - CUE).abs() > 0.001 {
                    bad.push(format!("sync {sync} keylock {keylock}: released at {:.4}, the cue was {CUE}", s.position));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// PLAY pressed while CUE is held is a real start: with SYNC on, on the beat.
#[test]
fn play_from_a_held_cue_is_in_phase() {
    for keylock in [false, true] {
        let (mut c, mut h) = rig(keylock, true, 126.0);
        h.command(Command::Cue { deck: 0, down: true }).unwrap();
        render(&mut c, secs(0.13));
        h.command(Command::TogglePlay { deck: 0 }).unwrap();
        h.command(Command::Cue { deck: 0, down: false }).unwrap();
        render(&mut c, secs(0.3));
        let s = h.snapshot();
        let d = (s.decks[0].beat - s.decks[1].beat).rem_euclid(1.0);
        let ms = (d - d.round()) * 60e3 / 128.0;
        assert!(s.decks[0].playing && ms.abs() < 3.0, "{ms:.1} ms off the beat");
    }
}
