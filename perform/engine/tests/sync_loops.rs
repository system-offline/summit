//! [sync] Beat sync with loops that aren't a whole number of beats (1/2, 1/4, 1/8 rolls, 3/4,
//! manual loops), on the follower and on the master, key lock on and off. A roll must stay a
//! roll: the looping deck never leaves its loop, and a master's roll never drags its followers
//! about. After the loop both decks are back in phase.
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::Command;

const BPM: f64 = 125.0;
const BEAT: f64 = 60.0 / BPM;

fn rig(keylock: bool) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    for d in 0..2u8 {
        load(&mut h, d, clicks(BPM, 0.0, 60.0), Some(BPM));
    }
    render(&mut c, 512);
    for d in 0..2u8 {
        h.command(Command::Keylock { deck: d, on: keylock }).unwrap();
        h.command(Command::Quantize { deck: d, on: true }).unwrap();
    }
    h.command(Command::Pitch { deck: 0, value: 0.25 }).unwrap(); // +2 %
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    render(&mut c, secs(1.0));
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut c, secs(4.0));
    (c, h)
}

/// Beat-phase distance between the decks, ms.
fn flam(h: &mut CoreHandle) -> f64 {
    let s = h.snapshot();
    let d = (s.decks[0].position - s.decks[1].position) / BEAT;
    ((d - d.round()) * BEAT * 1000.0).abs()
}

/// Render `t` seconds; count the jumps in `deck`'s position that aren't the loop's own wrap, and
/// the blocks where it is outside its loop.
fn watch(c: &mut Core, h: &mut CoreHandle, deck: usize, t: f64) -> (usize, usize) {
    let mut out = vec![0f32; 2 * 128];
    let (mut jumps, mut outside) = (0, 0);
    let mut last = h.snapshot().decks[deck].position;
    for _ in 0..(secs(t) / 128) {
        c.render(&mut out);
        let s = h.snapshot().decks[deck];
        let step = s.position - last;
        last = s.position;
        let (a, b) = (s.loop_start, s.loop_end);
        let mut e = step - 128.0 / SR as f64 * s.tempo;
        if a.is_finite() {
            e -= ((e / (b - a)).round()) * (b - a);
            if s.position < a - 0.002 || s.position > b + 0.002 {
                outside += 1;
            }
        }
        if e.abs() > 0.004 {
            jumps += 1;
        }
    }
    (jumps, outside)
}

#[test]
fn a_synced_followers_roll_stays_in_its_loop() {
    for keylock in [false, true] {
        for beats in [0.75, 0.5, 0.25, 0.125, 0.0625] {
            let (mut c, mut h) = rig(keylock);
            h.command(Command::Loop { deck: 1, beats }).unwrap();
            render(&mut c, secs(0.3)); // (settle: the first pass, the stretcher's latency)
            let (jumps, outside) = watch(&mut c, &mut h, 1, 4.0);
            h.command(Command::Loop { deck: 1, beats: 0.0 }).unwrap();
            render(&mut c, secs(2.0));
            let f = flam(&mut h);
            println!("follower loop {beats} keylock {keylock}: {jumps} jumps, {outside} blocks outside, {f:.2} ms after");
            if std::env::var("PROBE").is_err() { assert!(jumps == 0 && outside == 0 && f < 2.0, "follower loop {beats} keylock {keylock}: {jumps} jumps, {outside} outside, {f:.2} ms after"); }
        }
    }
}

#[test]
fn a_masters_roll_does_not_drag_its_followers() {
    for keylock in [false, true] {
        for beats in [0.75, 0.5, 0.25, 0.125] {
            let (mut c, mut h) = rig(keylock);
            h.command(Command::Loop { deck: 0, beats }).unwrap();
            let (jumps, _) = watch(&mut c, &mut h, 1, 4.0);
            h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
            render(&mut c, secs(2.0));
            let f = flam(&mut h);
            println!("master loop {beats} keylock {keylock}: follower jumped {jumps} times, {f:.2} ms after");
            if std::env::var("PROBE").is_err() { assert!(jumps == 0 && f < 2.0, "master loop {beats} keylock {keylock}: follower jumped {jumps} times, {f:.2} ms after"); }
        }
    }
}
