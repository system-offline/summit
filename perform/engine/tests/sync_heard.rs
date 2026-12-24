//! A deck that is synced and heard never jumps because of what the master does: started, scratched, stopped, ended,
//! handed over. It keeps its place, and comes back onto the beat by bending (`core::SYNC_GLIDE`).
mod common;
use common::*;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::{Command, JogMode};

fn go(h: &mut CoreHandle, v: &[Command]) {
    v.iter().for_each(|&c| h.command(c).unwrap());
}

/// Render `t` s; the largest step of `deck`'s position off its own speed (ms), and the fastest and slowest it ran.
fn watch(c: &mut Core, h: &mut CoreHandle, deck: usize, t: f64) -> (f64, f64, f64) {
    let (mut worst, mut lo, mut hi) = (0f64, 9f64, 0f64);
    let mut l = snap(h).decks[deck];
    for _ in 0..(t * SR as f64 / 128.0) as usize {
        render(c, 128);
        let k = snap(h).decks[deck];
        let off = k.position - l.position - 0.5 * (k.speed + l.speed) * 128.0 / SR as f64;
        worst = worst.max(off.abs() * 1e3);
        (lo, hi) = (lo.min(k.speed), hi.max(k.speed));
        l = k;
    }
    (worst, lo, hi)
}

/// How far `b`'s beat is from `a`'s, ms (tracks with their first beat at 0).
fn flam(h: &mut CoreHandle, a: usize, b: usize) -> f64 {
    let s = snap(h);
    let beat = |d: usize| s.decks[d].position * s.decks[d].bpm / 60.0;
    let e = beat(a) - beat(b);
    (e - e.round()) * 60_000.0 / (s.decks[a].bpm * s.decks[a].rate)
}

fn rig(keylock: bool, bpm: [f64; 3]) -> (Core, CoreHandle) {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    for d in 0..3u8 {
        load(&mut h, d, clicks(bpm[d as usize], 0.0, 120.0), Some(bpm[d as usize]));
        go(&mut h, &[Command::Keylock { deck: d, on: keylock }, Command::VinylTimes { deck: d, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 }]);
    }
    render(&mut c, 256);
    (c, h)
}

fn synced_pair(keylock: bool, bpm: [f64; 3]) -> (Core, CoreHandle) {
    let (mut c, mut h) = rig(keylock, bpm);
    go(&mut h, &[Command::Play { deck: 0 }, Command::Master { deck: 0 }, Command::Seek { deck: 1, seconds: 8.17 }, Command::Play { deck: 1 }]);
    render(&mut c, secs(0.7));
    go(&mut h, &[Command::SyncMode { deck: 1, on: true }]);
    render(&mut c, secs(1.0));
    assert!(bpm[1] < 100.0 || flam(&mut h, 0, 1).abs() < 0.5, "SYNC locks at once");
    (c, h)
}

#[test]
fn a_scratched_master_does_not_drag_the_heard_deck() {
    for keylock in [false, true] {
        let (mut c, mut h) = synced_pair(keylock, [120.0, 124.0, 120.0]);
        go(&mut h, &[Command::JogTouch { deck: 0, down: true }]);
        let mut worst = 0f64;
        for k in 0..60 {
            go(&mut h, &[Command::Jog { deck: 0, delta: if k < 35 { -6.0 } else { 4.0 }, mode: JogMode::Scratch }]);
            worst = worst.max(watch(&mut c, &mut h, 1, 0.005).0);
        }
        go(&mut h, &[Command::JogTouch { deck: 0, down: false }]);
        let at = flam(&mut h, 0, 1);
        let (jump, lo, hi) = watch(&mut c, &mut h, 1, 14.0);
        println!("scratched master, key lock {keylock}: {at:.0} ms apart, largest step {:.2} ms, speed {lo:.3}..{hi:.3}, {:.2} ms apart at the end", worst.max(jump), flam(&mut h, 0, 1));
        assert!(worst.max(jump) < 1.5, "key lock {keylock}: jumped {:.1} ms", worst.max(jump));
        assert!(flam(&mut h, 0, 1).abs() < 1.0, "back on the beat by bending: {:.1} ms", flam(&mut h, 0, 1));
    }
}

/// With the fader down it goes there at once, as before.
#[test]
fn a_deck_nobody_hears_jumps_into_phase() {
    let (mut c, mut h) = synced_pair(false, [120.0, 124.0, 120.0]);
    go(&mut h, &[Command::Volume { deck: 1, value: 0.0 }]);
    render(&mut c, secs(0.2));
    go(&mut h, &[Command::JogTouch { deck: 0, down: true }]);
    for _ in 0..30 {
        go(&mut h, &[Command::Jog { deck: 0, delta: -6.0, mode: JogMode::Scratch }]);
        render(&mut c, 256);
    }
    go(&mut h, &[Command::JogTouch { deck: 0, down: false }]);
    render(&mut c, secs(0.6));
    assert!(flam(&mut h, 0, 1).abs() < 1.0, "{:.1} ms", flam(&mut h, 0, 1));
}

/// The master stops, ends or is ejected with a third deck playing unsynced beside the pair: the synced deck leads on,
/// at its own tempo and place. (The other one became master, and the synced deck jumped up to half a beat to it.)
#[test]
fn when_the_master_goes_the_synced_deck_leads_on() {
    for how in [Command::Pause { deck: 0 }, Command::Eject { deck: 0 }, Command::BeatJump { deck: 0, beats: 233.0 }] {
        for keylock in [false, true] {
            let (mut c, mut h) = synced_pair(keylock, [120.0, 124.0, 127.0]);
            go(&mut h, &[Command::Seek { deck: 2, seconds: 5.123 }, Command::Play { deck: 2 }]);
            render(&mut c, secs(0.5));
            let rate = snap(&mut h).decks[1].rate;
            go(&mut h, &[how]);
            let (jump, lo, hi) = watch(&mut c, &mut h, 1, 2.0);
            let s = snap(&mut h);
            assert_eq!(s.master, 1, "{how:?}");
            assert!(jump < 1.0 && (hi - lo) < 0.002 && (s.decks[1].rate - rate).abs() < 0.002, "{how:?}: jumped {jump:.1} ms, speed {lo:.3}..{hi:.3}");
        }
    }
}

/// MASTER pressed on a deck that isn't in step: the synced one takes its tempo and bends onto its beat.
#[test]
fn a_new_master_out_of_step_is_bent_to() {
    let (mut c, mut h) = synced_pair(true, [120.0, 124.0, 121.0]);
    go(&mut h, &[Command::Seek { deck: 2, seconds: 5.2 }, Command::Play { deck: 2 }]);
    render(&mut c, secs(0.5));
    go(&mut h, &[Command::Master { deck: 2 }]);
    let (jump, ..) = watch(&mut c, &mut h, 1, 12.0);
    assert!(jump < 1.5, "jumped {jump:.1} ms");
    assert!(flam(&mut h, 2, 1).abs() < 1.0, "{:.1} ms", flam(&mut h, 2, 1));
}

/// A follower nudged off the grid by ear, then made master: the old one keeps that place, nothing moves.
#[test]
fn a_hand_over_keeps_what_was_set_by_ear() {
    for keylock in [false, true] {
        let (mut c, mut h) = synced_pair(keylock, [120.0, 124.0, 120.0]);
        for _ in 0..60 {
            go(&mut h, &[Command::Jog { deck: 1, delta: 3.0, mode: JogMode::Nudge }]);
            render(&mut c, 256);
        }
        render(&mut c, secs(1.5));
        let set = flam(&mut h, 0, 1);
        assert!(set.abs() > 22.0, "(nudged only {set:.1} ms)");
        go(&mut h, &[Command::SyncMode { deck: 0, on: true }, Command::Master { deck: 1 }]);
        let (jump, lo, hi) = watch(&mut c, &mut h, 0, 3.0);
        let now = flam(&mut h, 0, 1);
        assert!(jump < 1.0 && (now - set).abs() < 1.0 && hi - lo < 0.01, "key lock {keylock}: jumped {jump:.1} ms, {set:.1} ms apart became {now:.1}, speed {lo:.3}..{hi:.3}");
    }
}

/// Three decks, one at half the tempo: it becomes master, and the third goes on at its own speed.
#[test]
fn a_half_time_master_does_not_halve_the_others() {
    let (mut c, mut h) = synced_pair(false, [140.0, 70.5, 141.0]);
    go(&mut h, &[Command::Play { deck: 2 }, Command::SyncMode { deck: 2, on: true }]);
    render(&mut c, secs(1.0));
    let before = snap(&mut h).decks[2].rate;
    go(&mut h, &[Command::Master { deck: 1 }]);
    let (jump, ..) = watch(&mut c, &mut h, 2, 2.0);
    let after = snap(&mut h).decks[2].rate;
    assert!((after - before).abs() < 0.005 && jump < 1.0, "rate {before:.3} became {after:.3}, jumped {jump:.1} ms");
}

/// Started before its first beat can be in time it waits; the master jumps meanwhile: it still comes in on the beat.
#[test]
fn a_waiting_deck_comes_in_on_the_beat_after_the_master_jumped() {
    let (mut worst, mut waited) = (0f64, 0);
    for k in 0..12 {
        let (mut c, mut h) = rig(false, [120.0, 124.0, 120.0]);
        go(&mut h, &[Command::Quantize { deck: 0, on: false }, Command::Play { deck: 0 }, Command::Master { deck: 0 }, Command::SyncMode { deck: 1, on: true }]);
        render(&mut c, secs(1.02 + 0.04 * k as f64));
        go(&mut h, &[Command::Play { deck: 1 }]);
        render(&mut c, 1024);
        if snap(&mut h).decks[1].position > 0.0 {
            continue; // (Its place in time was not before the track's start: nothing to wait for.)
        }
        waited += 1;
        go(&mut h, &[Command::Seek { deck: 0, seconds: 7.11 + 0.03 * k as f64 }]);
        for _ in 0..375 {
            render(&mut c, 128);
            if snap(&mut h).decks[1].position > 0.02 {
                break;
            }
        }
        let (at, (step, ..)) = (flam(&mut h, 0, 1), watch(&mut c, &mut h, 1, 0.5));
        println!("{k}: {at:.2} ms beside the beat, then a step of {step:.2} ms");
        worst = worst.max(at.abs()).max(step);
    }
    assert!(waited > 3);
    assert!(worst < 4.5, "{worst:.1} ms beside the beat, or jumped");
}
