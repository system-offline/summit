//! [sync] A synced deck can still be moved by hand when the beat grid is off: what the jog's edge (pitch bend) and
//! its top plate do to the offset between the decks, and whether sync keeps it.
mod common;
use common::*;
use perform_engine::{Command, JogMode};

/// Offset between the decks' beats, in ms of the master's time (−250..250 at 120 BPM).
fn offset_ms(h: &mut perform_engine::core::CoreHandle) -> f64 {
    let s = snap(h);
    let phase = |p: f64, off: f64, bpm: f64| ((p - off) * bpm / 60.0).rem_euclid(1.0);
    let mut d = phase(s.decks[1].position, s.decks[1].beat_offset, 126.0) - phase(s.decks[0].position, s.decks[0].beat_offset, 120.0);
    d -= d.round();
    d * 500.0
}

fn synced() -> (perform_engine::core::Core, perform_engine::core::CoreHandle) {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 60.0), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.1, 60.0), Some(126.0));
    render(&mut core, 256);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 1, seconds: 2.37 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.7));
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, secs(1.0));
    assert!(offset_ms(&mut h).abs() < 1.0);
    (core, h)
}

fn report(what: &str, core: &mut perform_engine::core::Core, h: &mut perform_engine::core::CoreHandle) -> (f64, f64) {
    let after = offset_ms(h);
    render(core, secs(8.0));
    let later = offset_ms(h);
    let s = snap(h);
    println!("[syncnudge] {what}: offset right after {after:.1} ms, 8 s later {later:.1} ms; synced {}, tempo {:.2}", s.decks[1].synced, s.decks[1].bpm * s.decks[1].rate);
    assert!(s.decks[1].synced);
    assert!((s.decks[1].bpm * s.decks[1].rate - 120.0).abs() < 0.05);
    (after, later)
}

#[test]
fn edge_of_the_jog_on_the_synced_deck() {
    let (mut core, mut h) = synced();
    for _ in 0..40 {
        h.command(Command::Jog { deck: 1, delta: 2.0, mode: JogMode::Nudge }).unwrap();
        render(&mut core, secs(0.0125));
    }
    render(&mut core, secs(0.5));
    let (after, later) = report("edge, synced deck", &mut core, &mut h);
    assert!(after.abs() > 20.0 && (later - after).abs() < 1.0, "the hand's shift must stay: {after} ms, then {later} ms");
}

#[test]
fn edge_of_the_jog_on_the_master() {
    let (mut core, mut h) = synced();
    for _ in 0..40 {
        h.command(Command::Jog { deck: 0, delta: 2.0, mode: JogMode::Nudge }).unwrap();
        render(&mut core, secs(0.0125));
    }
    render(&mut core, secs(0.5));
    report("edge, master deck", &mut core, &mut h);
}

#[test]
fn top_of_the_jog_on_the_synced_deck() {
    let (mut core, mut h) = synced();
    h.command(Command::JogTouch { deck: 1, down: true }).unwrap();
    for _ in 0..40 {
        h.command(Command::Jog { deck: 1, delta: 4.5, mode: JogMode::Scratch }).unwrap();
        render(&mut core, secs(0.0125));
    }
    h.command(Command::JogTouch { deck: 1, down: false }).unwrap();
    render(&mut core, secs(0.5));
    report("top plate, synced deck", &mut core, &mut h);
}
