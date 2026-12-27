//! P10: the audio stands still (a driver that stops asking for sound) while a controller is played. Afterwards the presses
//! made meanwhile don't all fire at once, and nothing that was let go or moved is lost.
mod common;
use std::time::{Duration, Instant};

use common::*;
use perform_engine::controller::map::ControllerMap;
use perform_engine::output_fake::{FakeDevice, FakeOpen, FakeRig};
use perform_engine::{Command, Engine, OutputConfig, State, Track};
use serde_json::json;

const DEV: &str = "dev";

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
#[track_caller]
fn wait(e: &Engine, what: &str, f: impl Fn(&State) -> bool) {
    let t0 = Instant::now();
    while !f(&e.state()) {
        assert!(t0.elapsed() < Duration::from_secs(5), "timed out: {what}");
        nap(3);
    }
}

#[test]
fn after_a_stall_no_press_fires_late_and_no_release_or_fader_is_lost() {
    let r = FakeRig::new(vec![FakeDevice::new(DEV, "Fake", 2)]);
    let e = Engine::new(OutputConfig { device: perform_engine::engine::OutputDevice::Fake(r.clone()), sample_rate: None, buffer_frames: Some(256), midi_autoconnect: false }).unwrap();
    for d in 0..3 {
        e.load_track(d, Track::from_samples(sine(110.0, 60.0, 0.2), 48_000, Some(120.0)), "t").unwrap();
    }
    let mut inputs = Vec::new();
    for d in 0..3 {
        for (n, a, p) in [(1, "deck.cue", json!({})), (2, "deck.play_toggle", json!({})), (3, "deck.beat_jump", json!({"beats": 8.0})), (4, "deck.jog_touch", json!({}))] {
            inputs.push(json!({"midi": format!("9{d} 0{n}"), "action": a, "deck": d, "params": p}));
        }
        inputs.push(json!({"midi": format!("B{d} 01"), "enc": "abs7", "action": "deck.volume", "deck": d}));
        inputs.push(json!({"midi": format!("B{d} 02"), "enc": "abs7", "action": "deck.eq_low", "deck": d}));
        inputs.push(json!({"midi": format!("B{d} 03"), "enc": "rel_offset", "action": "deck.jog", "deck": d}));
    }
    let m = json!({"id": "t", "name": "T", "decks": 3, "inputs": inputs, "options": {"vinyl_default": true}});
    let u = e.unit_add("Box", ControllerMap::from_json(&m.to_string()).unwrap(), true).unwrap();
    e.unit_plug(u, true).unwrap();
    let midi = |b: &[u8]| e.unit_midi_in(u, b, None).unwrap();
    wait(&e, "loaded", |s| s.decks[..3].iter().all(|d| d.status == "ready" && d.duration > 0.0));
    midi(&[0x90, 2, 127, 0x90, 2, 0, 0xB0, 1, 127, 0xB0, 2, 64]);
    midi(&[0x91, 1, 127]); // CUE held on the second deck: it is heard
    midi(&[0x92, 2, 127, 0x92, 2, 0]);
    wait(&e, "all three run", |s| s.decks[0].position > 0.2 && s.decks[1].position > 0.1 && s.decks[2].position > 0.1);
    midi(&[0x92, 4, 127]); // a hand on the third one's platter
    wait(&e, "held", |s| s.decks[2].scratching);

    r.set_open(DEV, FakeOpen::Silent);
    nap(30);
    let still = e.state();
    // A second and a half of a DJ who hears nothing.
    for k in 0..5 {
        midi(&[0x90, 3, 127, 0x90, 3, 0]);
        if k < 3 {
            midi(&[0x91, 2, 127, 0x91, 2, 0]);
            let _ = e.command(Command::TogglePlay { deck: 1 }); // and on the screen (refused once the queue is full)
        }
        for i in 0..400u32 {
            midi(&[0xB0, 1, 20 + (i % 100) as u8, 0xB2, 3, 0x48]);
        }
        nap(100);
    }
    midi(&[0x91, 1, 0, 0x92, 4, 0]); // CUE and the platter let go
    midi(&[0xB0, 1, 40]);
    midi(&[0xB0, 2, 20]);
    nap(500);
    assert_eq!(e.state().decks[0].position, still.decks[0].position, "the audio stood still all along");
    r.set_open(DEV, FakeOpen::Works);
    wait(&e, "goes on", |s| s.decks[0].position > still.decks[0].position + 0.2);
    let s = e.state();
    assert!((s.decks[0].volume - 40.0 / 127.0).abs() < 1e-6, "volume {}", s.decks[0].volume);
    assert!((s.decks[0].eq.low - 20.0 / 127.0).abs() < 1e-6, "eq {:?}", s.decks[0].eq);
    assert!(s.decks[0].playing && s.decks[0].position < still.decks[0].position + 3.0, "no jump fired: {} to {}", still.decks[0].position, s.decks[0].position);
    assert!(!s.decks[1].playing, "PLAY pressed in the silence starts nothing");
    let at = s.decks[1].position;
    assert!(s.decks[2].playing && !s.decks[2].scratching, "the platter is let go");
    nap(200);
    assert_eq!(e.state().decks[1].position, at, "CUE is let go");
    // And a press now is a press.
    midi(&[0x91, 2, 127, 0x91, 2, 0]);
    wait(&e, "plays", |s| s.decks[1].playing);
}

/// Many more than the queue holds: the last place of each control and every release arrive, in order.
#[test]
fn a_full_queue_loses_only_presses() {
    let (mut c, mut h) = core();
    load(&mut h, 0, clicks(120.0, 0.0, 20.0), Some(120.0));
    render(&mut c, 256);
    h.command(Command::Cue { deck: 0, down: true }).unwrap();
    render(&mut c, 4800);
    for i in 0..3000 {
        h.command(Command::Volume { deck: 0, value: (i % 100) as f64 / 100.0 }).unwrap();
        h.command(Command::Crossfader { value: (i % 90) as f64 / 100.0 }).unwrap();
    }
    assert!(h.command(Command::TogglePlay { deck: 0 }).is_err());
    h.command(Command::Cue { deck: 0, down: false }).unwrap();
    h.command(Command::Volume { deck: 0, value: 0.42 }).unwrap();
    for _ in 0..4 {
        render(&mut c, 256);
        h.flush();
    }
    render(&mut c, 9600);
    let s = snap(&mut h);
    assert_eq!((s.decks[0].volume, s.crossfader), (0.42, (2999 % 90) as f64 / 100.0));
    assert!(!s.decks[0].playing && s.decks[0].position == s.decks[0].cue_point);
}
