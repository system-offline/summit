//! The buzz at a hot cue ("eeeeeeh", 2026-12-24): on a synced deck, a cue less than half a beat from the start
//! of the track. In phase was before the track's start; sync jumped there, landed on 0, was still out of phase
//! and jumped again in every buffer: the same 3 to 12 ms over and over, for up to half a beat per press.
//! The track here is noise, which never repeats: any repetition in the output is the deck's own.
//! `cargo test --profile fasttest -p perform_engine --test cue_buzz -- --nocapture`
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::GridSet;
use perform_engine::{Command, HotcueAction};
use std::sync::Arc;

const LEN: f64 = 30.0;

fn noise(seed: u64) -> Vec<f32> {
    let mut x = seed | 1;
    (0..secs(LEN))
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = 0.6 * ((x >> 40) as f32 / (1u64 << 24) as f32 - 0.5);
            [v, v]
        })
        .collect()
}

/// Two noise tracks; deck 1 leads (silent), deck 0 synced to it if `sync`.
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
    for c in [Command::Volume { deck: 1, value: 0.0 }, Command::Loop { deck: 1, beats: 32.0 }, Command::Play { deck: 1 }] {
        h.command(c).unwrap();
    }
    render(&mut c, 4096);
    if sync {
        h.command(Command::Sync { deck: 0 }).unwrap();
    }
    (c, h)
}

/// (Nearly silent windows don't count.) How much of `x` is what was heard `lag` frames before (0 = nothing, 1 = all), the worst 30 ms.
fn repeats(x: &[f32], lag: usize) -> f64 {
    let w = secs(0.03);
    (lag..x.len().saturating_sub(w))
        .step_by(w / 4)
        .map(|i| {
            let (mut ab, mut aa, mut bb) = (0.0f64, 2.0, 2.0);
            for k in i..i + w {
                let (a, b) = (x[k] as f64, x[k - lag] as f64);
                ab += a * b;
                aa += a * a;
                bb += b * b;
            }
            ab / (aa * bb).sqrt()
        })
        .fold(0.0, f64::max)
}

#[test]
fn no_buzz_at_a_cue_near_the_start_of_a_synced_track() {
    let mut worst = 0f64;
    for keylock in [false, true] {
        for frames in [128usize, 256, 512] {
            for at in [0.0, 0.05, 0.2, 9.137, LEN - 0.1] {
                let (mut c, mut h) = rig(keylock, true, 126.0);
                h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(at) }).unwrap();
                h.command(Command::Seek { deck: 0, seconds: 12.0 }).unwrap();
                h.command(Command::Play { deck: 0 }).unwrap();
                render(&mut c, secs(0.3));
                let mut buf = vec![0f32; 2 * frames];
                let mut x = Vec::new();
                // Presses all round the beat (0.31 s against 0.469 s).
                for _ in 0..12 {
                    h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }).unwrap();
                    for _ in 0..secs(0.31) / frames {
                        c.render(&mut buf);
                        x.extend(left(&buf));
                    }
                }
                let r = repeats(&x, frames);
                worst = worst.max(r);
                println!("[buzz] keylock {keylock:<5} {frames:>3} fr, cue at {at:6.3}: {:.0} % the buffer before", r * 100.0);
            }
        }
    }
    assert!(worst < 0.4, "the deck repeats itself: {worst:.2}");
}

/// ...and it comes in on the beat, with the cue's first sound, whenever it is pressed. PLAY from the top too.
#[test]
fn in_phase_from_the_cues_first_sample() {
    for keylock in [false, true] {
        for k in 0..10 {
            for play in [false, true] {
                let (mut c, mut h) = rig(keylock, true, 126.0);
                h.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(0.0) }).unwrap();
                h.command(Command::Seek { deck: 0, seconds: if play { 0.0 } else { 12.0 } }).unwrap();
                if !play {
                    h.command(Command::Play { deck: 0 }).unwrap();
                }
                render(&mut c, secs(0.3 + 0.047 * k as f64));
                h.command(if play { Command::Play { deck: 0 } } else { Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None } }).unwrap();
                // From the press until it sounds: at most half a beat, and then from the start or in phase past it.
                let t0 = (0..400).find(|_| { c.render(&mut [0f32; 256]); let s = &h.snapshot().decks[0]; s.running && s.position > 0.0 && s.position < 1.0 });
                assert!(t0.is_some_and(|b| b * 128 < secs(0.26)), "never came in: {t0:?}");
                render(&mut c, secs(0.05));
                let s = h.snapshot();
                let d = (s.decks[0].beat - s.decks[1].beat).rem_euclid(1.0);
                let ms = (d - d.round()) * 60e3 / 128.0;
                assert!(ms.abs() < 3.0, "keylock {keylock} play {play} press {k}: {ms:.1} ms off the beat");
            }
        }
    }
}

fn deck(h: &mut CoreHandle) -> perform_engine::state::DeckSnap {
    h.snapshot().decks[0].clone()
}

/// What a loop does when the deck is sent elsewhere, at the end of the track, and with a quick IN / OUT.
#[test]
fn loops_end_and_fit() {
    for keylock in [false, true] {
        for slip in [false, true] {
            let (mut c, mut h) = rig(keylock, false, 120.0);
            let mut go = |cmd: Command, s: f64| {
                h.command(cmd).unwrap();
                render(&mut c, secs(s));
                deck(&mut h)
            };
            let cue = |i: u8, at: Option<f64>| Command::Hotcue { deck: 0, index: i, action: if at.is_some() { HotcueAction::Set } else { HotcueAction::Trigger }, seconds: at };
            go(cue(0, Some(4.02)), 0.01);
            go(cue(1, Some(10.52)), 0.01);
            go(Command::Slip { deck: 0, on: slip }, 0.01);
            go(Command::Seek { deck: 0, seconds: 10.01 }, 0.01);
            go(Command::Play { deck: 0 }, 0.2);
            go(Command::Quantize { deck: 0, on: true }, 0.0);
            assert_eq!(go(Command::Loop { deck: 0, beats: 4.0 }, 0.3).loop_beats, 4.0);
            go(Command::Quantize { deck: 0, on: false }, 0.0);
            // A cue inside the loop: the loop stays.
            let s = go(cue(1, None), 0.1);
            assert!(s.loop_beats == 4.0 && (s.position - 10.62).abs() < 0.03, "{} {}", s.loop_beats, s.position);
            // One outside: the loop is over, the deck plays on from the cue (slip or not), RELOOP brings it back.
            let s = go(cue(0, None), 0.5);
            assert!(s.loop_beats == 0.0 && s.loop_start.is_nan() && (s.position - 4.52).abs() < 0.03, "slip {slip}: {} at {}", s.loop_beats, s.position);
            // (It began where it was pressed, 0.21 s in: quantize is off.)
            let s = go(Command::Reloop { deck: 0 }, 0.1);
            assert!(s.loop_beats == 4.0 && (s.position - 10.31).abs() < 0.03, "{} {}", s.loop_beats, s.position);
            go(Command::Loop { deck: 0, beats: 0.0 }, 0.1);
            // 8 beats don't fit any more 2 s before the end: 4 do, and the deck plays on.
            go(Command::Seek { deck: 0, seconds: LEN - 1.99 }, 0.1);
            let s = go(Command::Loop { deck: 0, beats: 8.0 }, 6.0);
            assert!(s.playing && s.loop_beats == 2.0, "playing {} in {} beats", s.playing, s.loop_beats);
            let s = go(Command::Loop { deck: 0, beats: 16.0 }, 3.0);
            assert!(s.playing && s.loop_beats == 2.0, "doubled past the end: playing {} in {}", s.playing, s.loop_beats);
            go(Command::Loop { deck: 0, beats: 0.0 }, 0.01);
            go(Command::Slip { deck: 0, on: false }, 0.01);
            // IN and OUT within the same quantized beat.
            go(Command::Seek { deck: 0, seconds: 5.0 }, 0.02);
            go(Command::Play { deck: 0 }, 0.02);
            go(Command::Quantize { deck: 0, on: true }, 0.01);
            go(Command::LoopIn { deck: 0 }, 0.1);
            let s = go(Command::LoopOut { deck: 0 }, 0.7);
            assert!((s.loop_beats - 1.0).abs() < 1e-6, "{}", s.loop_beats);
        }
    }
}
