//! Presses on a controller through the whole engine: a file on its way to a deck, and the pad of a long loop.
mod common;
use std::time::Duration;

use perform_engine::controller::map::ControllerMap;
use perform_engine::{Engine, OutputConfig, State, Track};
use serde_json::json;

const SR: u32 = 48_000;

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
}
#[track_caller]
fn wait(e: &Engine, what: &str, f: impl Fn(&State) -> bool) {
    for _ in 0..1200 {
        if f(&e.state()) {
            return;
        }
        nap(5)
    }
    panic!("timed out: {what}");
}
fn setup() -> (Engine, u32) {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    e.load_track(0, Track::from_samples(common::sine(110.0, 60.0, 0.2), SR, Some(120.0)), "old").unwrap();
    wait(&e, "loaded", |s| s.decks[0].status == "ready" && s.decks[0].duration > 0.0);
    let m = json!({"id": "t", "name": "T", "decks": 2, "inputs": [
        {"midi": "91 02", "action": "deck.play_toggle", "deck": 0},
        {"midi": "91 03", "action": "deck.loop", "deck": 0, "params": {"beats": 32.0}}]});
    let u = e.unit_add("Box", ControllerMap::from_json(&m.to_string()).unwrap(), true).unwrap();
    e.unit_plug(u, true).unwrap();
    (e, u)
}
fn press(e: &Engine, u: u32, n: u8) {
    e.unit_midi_in(u, &[0x91, n, 127], None).unwrap();
    nap(30);
    e.unit_midi_in(u, &[0x91, n, 0], None).unwrap();
    nap(60);
}

#[test]
fn play_does_not_start_the_old_track_while_a_file_loads_or_after_it_failed() {
    let (e, u) = setup();
    let bad = std::env::temp_dir().join(format!("summit-not-audio-{}.wav", std::process::id()));
    std::fs::write(&bad, b"this is no sound").unwrap();
    e.load(0, bad.to_str().unwrap(), None).unwrap();
    press(&e, u, 2);
    wait(&e, "the load fails", |s| s.decks[0].status == "error");
    press(&e, u, 2);
    let s = e.state();
    let _ = std::fs::remove_file(&bad);
    assert!(!s.decks[0].playing && s.levels.master[0] < 0.001, "playing {}, level {}", s.decks[0].playing, s.levels.master[0]);
}

#[test]
fn the_pad_of_a_loop_too_long_for_the_track_switches_it_off_again() {
    let (e, u) = setup();
    e.command_json(r#"{"type":"seek","deck":0,"seconds":50.0}"#).unwrap();
    press(&e, u, 2);
    press(&e, u, 3);
    wait(&e, "a shorter loop", |s| s.decks[0].loop_.is_some());
    press(&e, u, 3);
    wait(&e, "the loop is off", |s| s.decks[0].loop_.is_none());
}
