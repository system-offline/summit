//! Taking over and letting go, through the app's own engine on simulated units: a slider or knob takes over only once it
//! reaches the value in use, however that value came about, and what a press started always ends.
mod common;
use perform_engine::controller::map::ControllerMap;
use perform_engine::{CtlEvent, Engine, OutputConfig, State, Track};
use serde_json::{json, Value};
use std::time::Duration;

const SR: u32 = 48_000;

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
}
fn wait(e: &Engine, what: &str, f: impl Fn(&State) -> bool) -> State {
    for _ in 0..600 {
        let s = e.state();
        if f(&s) {
            return s;
        }
        nap(5)
    }
    panic!("timed out: {what}");
}
/// Two tracks (126 and `bpm` BPM), deck 1 playing, and one simulated unit with `inputs` plugged in.
fn setup(bpm: f64, inputs: Value) -> (Engine, u32) {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for (d, bpm) in [(0u8, 126.0), (1, bpm)] {
        e.load_track(d, Track::from_samples(common::sine(110.0 * (d + 1) as f64, 60.0, 0.2), SR, Some(bpm)), &format!("t{d}")).unwrap();
    }
    wait(&e, "loaded", |s| s.decks[..2].iter().all(|d| d.status == "ready"));
    json_cmd(&e, json!({"type": "sync_phase", "on": false}));
    let u = add(&e, "Box", inputs);
    json_cmd(&e, json!({"type": "play", "deck": 0}));
    wait(&e, "deck 1 plays", |s| s.decks[0].playing);
    (e, u)
}
fn add(e: &Engine, name: &str, inputs: Value) -> u32 {
    let m = json!({"id": name, "name": name, "decks": 2, "inputs": inputs});
    let u = e.unit_add(name, ControllerMap::from_json(&m.to_string()).unwrap(), true).unwrap();
    e.unit_plug(u, true).unwrap();
    u
}
fn json_cmd(e: &Engine, v: Value) {
    e.command_json(&v.to_string()).unwrap();
}
fn midi(e: &Engine, u: u32, b: &[u8]) {
    e.unit_midi_in(u, b, None).unwrap();
    nap(60);
}
fn press(e: &Engine, u: u32, n: u8) {
    midi(e, u, &[0x91, n, 127]);
    midi(e, u, &[0x91, n, 0]);
}
fn tempo_unit() -> Value {
    json!([
        {"midi": "B1 00", "enc": "abs7", "action": "deck.pitch", "deck": 1},
        {"midi": "91 01", "action": "deck.sync_toggle", "deck": 1},
        {"midi": "91 02", "action": "deck.play_toggle", "deck": 1},
        {"midi": "91 03", "action": "app.load", "deck": 1},
        {"midi": "91 04", "action": "deck.pitch_reset", "deck": 1},
        {"midi": "91 05", "action": "deck.master", "deck": 1},
        {"midi": "91 06", "action": "deck.loop", "deck": 1, "params": {"beats": 4.0}},
        {"midi": "91 07", "action": "deck.loop_halve", "deck": 1},
        {"midi": "B1 07", "enc": "abs7", "action": "deck.volume", "deck": 1},
        {"midi": "B1 08", "enc": "abs7", "action": "deck.eq_low", "deck": 1}])
}
fn rate(e: &Engine) -> f64 {
    e.state().decks[1].rate
}

#[test]
fn first_touch_after_sync_or_reset_does_not_jump() {
    let (e, u) = setup(120.0, tempo_unit());
    press(&e, u, 2);
    press(&e, u, 1);
    wait(&e, "at deck 1's tempo", |s| (s.decks[1].rate - 1.05).abs() < 1e-3);
    press(&e, u, 1);
    // The slider was never moved since it was plugged in, and stands far below.
    midi(&e, u, &[0xB1, 0, 10]);
    assert!((rate(&e) - 1.05).abs() < 1e-3, "{}", rate(&e));
    press(&e, u, 4);
    midi(&e, u, &[0xB1, 0, 12]);
    assert!((rate(&e) - 1.0).abs() < 1e-6, "{}", rate(&e));
    // It passes 0 % and leads.
    midi(&e, u, &[0xB1, 0, 70]);
    midi(&e, u, &[0xB1, 0, 127]);
    assert!((rate(&e) - 1.08).abs() < 1e-3, "{}", rate(&e));
}

#[test]
fn a_fader_and_an_eq_moved_on_the_screen_first_wait() {
    let (e, u) = setup(120.0, tempo_unit());
    press(&e, u, 2);
    json_cmd(&e, json!({"type": "volume", "deck": 1, "value": 0.8}));
    json_cmd(&e, json!({"type": "eq", "deck": 1, "band": "low", "value": 0.1}));
    nap(60);
    midi(&e, u, &[0xB1, 7, 20, 0xB1, 8, 100]);
    let s = e.state();
    assert!((s.decks[1].volume - 0.8).abs() < 1e-6 && (s.decks[1].eq.low - 0.1).abs() < 1e-6, "{:?}", (s.decks[1].volume, &s.decks[1].eq));
    // One that stands right there answers at once.
    midi(&e, u, &[0xB1, 7, 101]);
    midi(&e, u, &[0xB1, 7, 60]);
    assert!((e.state().decks[1].volume - 60.0 / 127.0).abs() < 1e-3);
}

#[test]
fn moving_the_slider_while_synced_keeps_its_pickup() {
    let (e, u) = setup(120.0, tempo_unit());
    press(&e, u, 2);
    press(&e, u, 1);
    wait(&e, "at deck 1's tempo", |s| (s.decks[1].rate - 1.05).abs() < 1e-3);
    // Up through the tempo and away again: nothing happens, deck 2 follows.
    for v in [64u8, 100, 105, 120, 127, 60, 20] {
        midi(&e, u, &[0xB1, 0, v]);
        assert!((rate(&e) - 1.05).abs() < 1e-3, "{v}");
    }
    press(&e, u, 5);
    wait(&e, "deck 2 leads", |s| s.master == Some(1));
    midi(&e, u, &[0xB1, 0, 18]);
    assert!((rate(&e) - 1.05).abs() < 1e-3, "{}", rate(&e));
}

#[test]
fn a_value_changed_behind_the_slider_makes_it_wait() {
    let (e, u) = setup(120.0, tempo_unit());
    // The slider leads...
    midi(&e, u, &[0xB1, 0, 64]);
    midi(&e, u, &[0xB1, 0, 110]);
    assert!(rate(&e) > 1.05);
    // ...then the deck is doubled from the other one, with its tempo.
    e.instant_double(1, 0).unwrap();
    wait(&e, "doubled", |s| (s.decks[1].rate - 1.0).abs() < 1e-6);
    nap(400);
    midi(&e, u, &[0xB1, 0, 112]);
    assert!((rate(&e) - 1.0).abs() < 1e-6, "{}", rate(&e));
}

#[test]
fn after_a_sync_beyond_the_range_the_slider_works_and_nothing_jumps() {
    let (e, u) = setup(111.0, tempo_unit()); // +13.5 % at ±8 %
    press(&e, u, 2);
    press(&e, u, 1);
    let at = 126.0 / 111.0;
    wait(&e, "at deck 1's tempo", |s| (s.decks[1].rate - at).abs() < 1e-3);
    press(&e, u, 1);
    midi(&e, u, &[0xB1, 0, 80]);
    let s = e.state();
    assert!((s.decks[1].rate - at).abs() < 1e-3, "no jump: {}", s.decks[1].rate);
    assert_eq!(s.decks[1].pitch_range, 16.0, "a range that holds the tempo");
    midi(&e, u, &[0xB1, 0, 118]);
    midi(&e, u, &[0xB1, 0, 100]);
    assert!((rate(&e) - (1.0 + 0.16 * (100.0 / 127.0 * 2.0 - 1.0))).abs() < 1e-3, "it leads: {}", rate(&e));
}

#[test]
fn a_wide_range_does_not_widen_the_jump() {
    let (e, u) = setup(120.0, tempo_unit());
    json_cmd(&e, json!({"type": "pitch_range", "deck": 1, "percent": 50.0}));
    json_cmd(&e, json!({"type": "pitch", "deck": 1, "value": 0.1}));
    press(&e, u, 2);
    let before = rate(&e);
    // 2.5 % away in tempo is not "there".
    let v = ((0.1 + 0.05 + 1.0) / 2.0 * 127.0) as u8;
    midi(&e, u, &[0xB1, 0, v]);
    assert!((rate(&e) - before).abs() < 1e-6, "{before} -> {}", rate(&e));
}

#[test]
fn load_twice_doubles_the_deck_and_pickup_marks_go_with_the_unit() {
    let (e, u) = setup(120.0, tempo_unit());
    press(&e, u, 3);
    press(&e, u, 3);
    let s = wait(&e, "doubled", |s| s.decks[1].path == s.decks[0].path);
    assert_eq!(s.decks[1].path.as_deref(), Some("t0"));
    let ev = e.take_controller_events();
    assert!(ev.contains(&CtlEvent::InstantDouble { deck: 1, from: 0 }), "{ev:?}");
    // A mark is on the screen; the cable comes out, or the unit is taken away: the mark goes.
    for remove in [false, true] {
        e.unit_plug(u, true).unwrap();
        json_cmd(&e, json!({"type": "pitch", "deck": 1, "value": 0.9}));
        nap(60);
        midi(&e, u, &[0xB1, 0, 10]);
        let ev = e.take_controller_events();
        assert!(ev.iter().any(|e| matches!(e, CtlEvent::Pickup { hardware: Some(_), .. })), "{ev:?}");
        if remove { e.unit_remove(u).unwrap() } else { e.unit_plug(u, false).unwrap() }
        let ev = e.take_controller_events();
        assert!(ev.iter().any(|e| matches!(e, CtlEvent::Pickup { hardware: None, deck: 1, .. })), "{ev:?}");
    }
}

#[test]
fn a_loop_button_ends_its_loop_after_it_was_halved() {
    let (e, u) = setup(120.0, tempo_unit());
    press(&e, u, 2);
    let beats = |s: &State| s.decks[1].loop_.as_ref().map(|l| l.beats);
    press(&e, u, 6);
    wait(&e, "a loop", |s| beats(s).is_some());
    press(&e, u, 7);
    press(&e, u, 6);
    wait(&e, "the loop ended", |s| beats(s).is_none());
    // One started elsewhere is resized, as before.
    json_cmd(&e, json!({"type": "loop", "deck": 1, "beats": 2.0}));
    wait(&e, "a loop from the screen", |s| beats(s).is_some());
    press(&e, u, 6);
    wait(&e, "resized", |s| s.decks[1].loop_.is_some());
}

/// Pads and buttons whose release is another message, because SHIFT or the pad mode changed under the finger.
#[test]
fn what_a_press_started_ends_with_the_button() {
    use perform_engine::command::Command;
    use perform_engine::controller::Runner;
    use perform_engine::state::Snapshot;
    let m = json!({"id": "p", "name": "P", "decks": 2, "inputs": [
        {"midi": "90 1B", "action": "app.pad_mode", "deck": 0, "params": {"mode": "hot_cue"}},
        {"midi": "97 10", "action": "fx.pad", "deck": 0, "params": {"kind": "echo", "beats": 0.5}},
        {"midi": "98 10", "action": "fx.pad", "deck": 0, "params": {"kind": "roll", "beats": 0.25}},
        {"midi": "97 30", "action": "sampler.pad", "deck": 0, "params": {"index": 0}},
        {"midi": "98 30", "action": "sampler.stop", "deck": 0, "params": {"index": 0}},
        {"midi": "90 0C", "action": "deck.cue", "deck": 0},
        {"midi": "90 48", "action": "deck.start", "deck": 0},
        {"midi": "90 36", "action": "deck.jog_touch", "deck": 0},
        {"midi": "90 67", "action": "deck.jog_touch", "deck": 0}]});
    let mut r = Runner::with_map(ControllerMap::from_json(&m.to_string()).unwrap());
    r.live = true;
    let s = Snapshot::default();
    let ends = |c: &[Command]| {
        matches!(c, [Command::FxPad { down: false, .. } | Command::SamplerPad { down: false, .. } | Command::Cue { down: false, .. } | Command::JogTouch { down: false, .. }])
    };
    for (down, up) in [
        ([0x97, 0x10, 127], [0x98, 0x10, 0]), // SHIFT pressed while the pad is held
        ([0x98, 0x10, 127], [0x97, 0x10, 0]), // SHIFT let go first
        ([0x97, 0x10, 127], [0x97, 0x00, 0]), // another pad mode
        ([0x97, 0x30, 127], [0x98, 0x30, 0]),
        ([0x90, 0x0C, 127], [0x90, 0x48, 0]),
        ([0x90, 0x36, 127], [0x90, 0x67, 0]),
    ] {
        assert_eq!(r.feed(&down, &s).len(), 1, "{down:02X?}");
        let c = r.feed(&up, &s);
        assert!(ends(&c), "{down:02X?} {up:02X?}: {c:?}");
        assert!(r.let_go().is_empty(), "nothing is left held");
    }
    // Another pad's release, and a button that was pressed itself, let go of nothing.
    r.feed(&[0x97, 0x10, 127], &s);
    assert!(r.feed(&[0x97, 0x11, 0], &s).is_empty());
    r.feed(&[0x90, 0x0C, 127], &s);
    r.feed(&[0x90, 0x48, 127], &s);
    assert!(r.feed(&[0x90, 0x48, 0], &s).is_empty());
    assert_eq!(r.let_go().len(), 2);
}

/// MIDI learn: a brush against a slider that has a job doesn't take it.
#[test]
fn learn_takes_a_control_with_a_job_only_when_it_is_clearly_moved() {
    use perform_engine::controller::{LearnTarget, Runner};
    use perform_engine::state::Snapshot;
    let m = json!({"id": "l", "name": "L", "decks": 2, "inputs": [{"midi": "B6 1F", "enc": "abs14", "lsb": "B6 3F", "action": "crossfader"}]});
    let mut r = Runner::with_map(ControllerMap::from_json(&m.to_string()).unwrap());
    r.live = true;
    let s = Snapshot::default();
    let t: LearnTarget = serde_json::from_value(json!({"action": "deck.volume", "deck": 0})).unwrap();
    r.learn_arm(t.clone()).unwrap();
    r.feed(&[0xB6, 0x1F, 64, 0xB6, 0x3F, 1, 0xB6, 0x1F, 66, 0xB6, 0x3F, 90], &s);
    assert!(r.learning(), "a nudge: still waiting for the control");
    assert_eq!(r.map().inputs.len(), 1);
    assert_eq!(r.map().inputs[0].action, "crossfader");
    // A slider without a job is taken at once.
    r.feed(&[0xB0, 0x13, 5], &s);
    assert!(!r.learning());
    assert_eq!(r.map().inputs.len(), 2);
    // Moved clearly: it is meant.
    r.learn_arm(t).unwrap();
    for v in [66u8, 75, 85, 95] {
        r.feed(&[0xB6, 0x1F, v], &s);
    }
    assert!(!r.learning());
    assert!(!r.map().inputs.iter().any(|b| b.action == "crossfader"));
}
