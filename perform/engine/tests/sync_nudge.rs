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

// ---------------------------------------------------------------- SYNC matches the tempo only (`Command::SyncPhase` off)

/// Two decks playing out of phase, SYNC in tempo-only mode pressed on deck 1 (126 BPM track, master at 120).
fn tempo_only(len: f64) -> (perform_engine::core::Core, perform_engine::core::CoreHandle, f64) {
    let (mut core, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, len), Some(120.0));
    load(&mut h, 1, clicks(126.0, 0.1, len), Some(126.0));
    render(&mut core, 256);
    h.command(Command::SyncPhase { on: false }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Master { deck: 0 }).unwrap();
    h.command(Command::Seek { deck: 1, seconds: 2.37 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.7));
    let before = offset_ms(&mut h);
    h.command(Command::SyncMode { deck: 1, on: true }).unwrap();
    render(&mut core, 256);
    (core, h, before)
}

fn tempo(h: &mut perform_engine::core::CoreHandle, d: usize) -> f64 {
    let s = snap(h);
    s.decks[d].bpm * s.decks[d].rate
}

/// The offset now and `wait` seconds later; the deck is synced, at the master's tempo, and not phase-locked.
fn stays(what: &str, core: &mut perform_engine::core::Core, h: &mut perform_engine::core::CoreHandle, wait: f64) -> (f64, f64) {
    let after = offset_ms(h);
    render(core, secs(wait));
    let later = offset_ms(h);
    let s = snap(h);
    let (t0, t1) = (tempo(h, 0), tempo(h, 1));
    println!("[synctempo] {what}: offset {after:.2} ms, {wait} s later {later:.2} ms (moved {:.3} ms); tempo {t1:.3} vs master {t0:.3}", later - after);
    assert!(s.decks[1].synced, "{what}");
    assert!((t1 - t0).abs() < 0.05, "{what}: tempo {t1} vs {t0}");
    assert!(s.decks[1].sync_error_ms.is_nan(), "{what}: not phase-locked");
    assert!((later - after).abs() < 1.0, "{what}: the offset must stay: {after} ms, then {later} ms");
    (after, later)
}

#[test]
fn tempo_only_sync_does_not_move_the_deck() {
    let (mut core, mut h, before) = tempo_only(60.0);
    let (after, _) = stays("(a) SYNC pressed out of phase", &mut core, &mut h, 8.0);
    println!("[synctempo] (a) offset before the press {before:.2} ms, after {after:.2} ms");
    assert!(before.abs() > 20.0, "the decks start out of phase: {before} ms");
    assert!((after - before).abs() < 1.5, "SYNC must not move the deck: {before} ms → {after} ms");
}

#[test]
fn tempo_only_sync_stays_where_seek_hot_cue_and_play_put_it() {
    let (mut core, mut h, _) = tempo_only(60.0);
    h.command(Command::Seek { deck: 1, seconds: 11.111 }).unwrap();
    render(&mut core, secs(0.2));
    stays("(b) seek", &mut core, &mut h, 4.0);
    h.command(Command::Hotcue { deck: 1, index: 0, action: perform_engine::HotcueAction::Set, seconds: Some(20.07) }).unwrap();
    render(&mut core, secs(0.3));
    h.command(Command::Hotcue { deck: 1, index: 0, action: perform_engine::HotcueAction::Trigger, seconds: None }).unwrap();
    render(&mut core, secs(0.2));
    let p = snap(&mut h).decks[1].position;
    assert!((p - 20.07 - 0.2 * 120.0 / 126.0).abs() < 0.02, "the hot cue plays from its own place: {p}");
    stays("(b) hot cue", &mut core, &mut h, 4.0);
    h.command(Command::Pause { deck: 1 }).unwrap();
    render(&mut core, secs(0.83));
    let paused = snap(&mut h).decks[1].position;
    render(&mut core, secs(0.5));
    assert!((snap(&mut h).decks[1].position - paused).abs() < 1e-6, "paused, it stands still");
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut core, secs(0.2));
    let p = snap(&mut h).decks[1].position;
    assert!((p - paused - 0.2 * 120.0 / 126.0).abs() < 0.02, "PLAY starts at once from where it stood: {paused} → {p}");
    stays("(b) pause, play", &mut core, &mut h, 4.0);
}

#[test]
fn tempo_only_sync_keeps_the_hand_on_either_jog() {
    // (c) the edge of the synced deck's jog
    let (mut core, mut h, before) = tempo_only(60.0);
    for _ in 0..40 {
        h.command(Command::Jog { deck: 1, delta: 2.0, mode: JogMode::Nudge }).unwrap();
        render(&mut core, secs(0.0125));
    }
    render(&mut core, secs(0.5));
    let (after, _) = stays("(c) edge, synced deck", &mut core, &mut h, 8.0);
    println!("[synctempo] (c) shifted by {:.1} ms", after - before);
    assert!((after - before).abs() > 20.0, "the nudge shifts it: {before} → {after}");

    // (d) its top plate, scratched and let go
    let (mut core, mut h, before) = tempo_only(60.0);
    h.command(Command::JogTouch { deck: 1, down: true }).unwrap();
    for _ in 0..40 {
        h.command(Command::Jog { deck: 1, delta: 4.5, mode: JogMode::Scratch }).unwrap();
        render(&mut core, secs(0.0125));
    }
    h.command(Command::JogTouch { deck: 1, down: false }).unwrap();
    render(&mut core, secs(0.5));
    let (after, _) = stays("(d) top plate, synced deck", &mut core, &mut h, 8.0);
    println!("[synctempo] (d) shifted by {:.1} ms", after - before);
    assert!((after - before).abs() > 20.0, "the scratch shifts it and it does not snap back: {before} → {after}");

    // (e) the edge of the master's jog: the synced deck keeps the SET tempo, the master moves against it
    let (mut core, mut h, before) = tempo_only(60.0);
    for _ in 0..40 {
        h.command(Command::Jog { deck: 0, delta: 2.0, mode: JogMode::Nudge }).unwrap();
        render(&mut core, secs(0.0125));
        assert!((tempo(&mut h, 1) - 120.0).abs() < 0.05, "the master's bend is not followed");
    }
    render(&mut core, secs(0.5));
    let (after, _) = stays("(e) edge, master deck", &mut core, &mut h, 8.0);
    println!("[synctempo] (e) shifted by {:.1} ms", after - before);
    assert!((after - before).abs() > 20.0, "the master's nudge shifts it against the synced deck: {before} → {after}");
}

#[test]
fn tempo_only_sync_follows_the_masters_tempo_fader() {
    let (mut core, mut h, _) = tempo_only(60.0);
    // Default Pioneer pitch range is ±6% (H7): 0.5 → +3% (123.6), −0.25 → −1.5% (118.2).
    for (value, bpm) in [(0.5, 123.6), (-0.25, 118.2), (0.0, 120.0)] {
        h.command(Command::Pitch { deck: 0, value }).unwrap();
        render(&mut core, secs(0.1));
        let (t0, t1) = (tempo(&mut h, 0), tempo(&mut h, 1));
        println!("[synctempo] (f) master fader {value}: master {t0:.3}, synced deck {t1:.3}");
        assert!((t0 - bpm).abs() < 0.01 && (t1 - bpm).abs() < 0.05, "fader {value}: {t0} / {t1}, want {bpm}");
        stays("(f) master tempo fader", &mut core, &mut h, 3.0);
    }
}

#[test]
fn tempo_only_sync_does_not_drift_over_a_minute() {
    let (mut core, mut h, _) = tempo_only(80.0);
    render(&mut core, secs(0.5)); // (the press itself has settled)
    let (after, later) = stays("(g) 60 s", &mut core, &mut h, 60.0);
    println!("[synctempo] (g) drift over 60 s: {:.4} ms", later - after);
}

#[test]
fn tempo_and_beat_again_locks_the_beat() {
    let (mut core, mut h, before) = tempo_only(60.0);
    assert!(before.abs() > 20.0);
    h.command(Command::SyncPhase { on: true }).unwrap();
    render(&mut core, secs(1.0));
    assert!(offset_ms(&mut h).abs() < 1.0, "back in tempo and beat, the deck is on the beat: {}", offset_ms(&mut h));
}
