//! [units] Several controllers at once: two (and three) units played hard together, one pulled out in the middle, the
//! XDJ-AZ next to a normal unit, decks E and F, and the actions of the box beside the controller. Simulated units only.
mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use perform_engine::controller::map::{akai_midimix, builtin_maps, ControllerMap};
use perform_engine::controller::Runner;
use perform_engine::controller_sim::LedState;
use perform_engine::fx::{FxKind, MASTER};
use perform_engine::state::Snapshot;
use perform_engine::{Command, Engine, OutputConfig, State, Track};
use serde_json::{json, Value};

const SR: u32 = 48_000;

fn engine(decks: &[u8]) -> Engine {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for &d in decks {
        let pcm = common::sine(110.0 * (d + 1) as f64, 60.0, 0.2);
        e.load_track(d, Track::from_samples(pcm, SR, Some(120.0)), &format!("t{d}")).unwrap();
    }
    wait(&e, "loaded", |s| decks.iter().all(|&d| s.decks[d as usize].status == "ready"));
    e
}

fn wait(e: &Engine, what: &str, f: impl Fn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        if f(&e.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

fn map(inputs: Value, extra: Value) -> ControllerMap {
    let mut m = json!({"id": "t", "name": "T", "decks": 6, "inputs": inputs});
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    ControllerMap::from_json(&m.to_string()).unwrap()
}

fn quiet() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.volume = 1.0;
        d.eq = [0.5; 3];
        d.filter = 0.5;
    }
    s.knobs.filter = [0.4, 1.0, 0.0];
    s
}

fn add(e: &Engine, port: &str, m: ControllerMap) -> u32 {
    let id = e.unit_add(port, m, true).unwrap();
    e.unit_plug(id, true).unwrap();
    id
}

// ---------------------------------------------------------------- each unit for itself

#[test]
fn each_unit_has_its_own_map_shift_and_lights() {
    let e = engine(&[0, 4]);
    let mix = add(&e, "MIDI Mix", akai_midimix());
    let shifty = add(
        &e,
        "Pad",
        map(
            json!([
                {"midi": "90 01", "action": "shift"},
                {"midi": "90 02", "action": "deck.play", "deck": 0, "layer": "normal"},
                {"midi": "90 02", "action": "deck.start", "deck": 0, "layer": "shift"},
            ]),
            json!({}),
        ),
    );
    assert_ne!(mix, shifty);
    assert_eq!(e.unit_add("MIDI Mix", akai_midimix(), true).unwrap(), mix, "one port, one unit");
    assert!(e.unit_add("XDJ-AZ", akai_midimix(), true).is_err(), "the AZ has its own path");
    // Shift held on one: the other's buttons are not shifted, and the same message means another thing there.
    e.unit_midi_in(shifty, &[0x90, 1, 127], None).unwrap();
    let call = |m: &str, p: Value| e.controller_call(m, &p).unwrap();
    assert_eq!(call("state", json!({"unit": shifty}))["shift"], true);
    assert_eq!(call("state", json!({"unit": mix}))["shift"], false);
    assert_eq!(call("state", json!({}))["shift"], false);
    // PLAY E on the MIDImix, and only its own light.
    e.unit_midi_in(mix, &[0x90, 3, 127, 0x90, 3, 0], None).unwrap();
    wait(&e, "E plays", |s| s.decks[4].playing);
    let mut leds = LedState::default();
    leds.apply(&e.unit_take_out(mix).unwrap());
    assert!(leds.lit(0x90, 3) && leds.lit(0x90, 4), "play and loaded E lit");
    assert!(!leds.lit(0x90, 24), "F is not playing");
    assert!(e.unit_take_out(shifty).unwrap().is_empty(), "no lights in its map");
    let units = call("units", json!({}));
    assert_eq!(units.as_array().unwrap().len(), 3);
    assert_eq!(units[1]["map"]["id"], "akai-midimix");
}

#[test]
fn learning_is_per_unit_and_reaches_deck_f() {
    let e = engine(&[]);
    let mix = add(&e, "MIDI Mix", akai_midimix());
    let empty = add(&e, "New box", map(json!([]), json!({})));
    e.controller_call("learn.arm", &json!({"unit": empty, "action": "deck.volume", "deck": 5})).unwrap();
    e.unit_midi_in(mix, &[0xB0, 61, 90], None).unwrap(); // the other unit's fader is not the answer
    e.unit_midi_in(empty, &[0xB3, 7, 90], None).unwrap();
    let m = e.controller_call("map.get", &json!({"unit": empty})).unwrap();
    assert_eq!((m["inputs"][0]["midi"].as_str(), m["inputs"][0]["deck"].as_u64()), (Some("B3 07"), Some(5)));
    assert_eq!(e.controller_call("map.get", &json!({"unit": mix})).unwrap()["id"], "akai-midimix");
    // A deck the map's routing leaves out (the MIDImix has E and F) gets a place of its own.
    e.controller_call("learn.arm", &json!({"unit": mix, "action": "deck.play_toggle", "deck": 0})).unwrap();
    e.unit_midi_in(mix, &[0x90, 26, 127], None).unwrap();
    let m = e.controller_call("map.get", &json!({"unit": mix})).unwrap();
    assert_eq!(m["routing"], json!([4, 5, 0]));
}

// ---------------------------------------------------------------- the same control on two units

#[test]
fn last_one_wins_and_nothing_jumps() {
    let e = engine(&[0]);
    e.command_json(r#"{"type":"volume","deck":0,"value":1.0}"#).unwrap();
    e.command_json(r#"{"type":"play","deck":0}"#).unwrap();
    wait(&e, "plays", |s| s.decks[0].playing);
    let vol = |id| add(&e, id, map(json!([{"midi": "B0 07", "enc": "abs7", "action": "deck.volume", "deck": 0}]), json!({})));
    let (a, b) = (vol("A"), vol("B"));
    // Long enough for a wrong jump to show; a busy machine gets longer for the right one.
    let send = |u, v: u8, want: i32| {
        e.unit_midi_in(u, &[0xB0, 7, v], None).unwrap();
        std::thread::sleep(Duration::from_millis(25));
        let now = || (e.state().decks[0].volume * 127.0).round() as i32;
        for _ in 0..100 {
            if now() == want {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        now()
    };
    assert_eq!(send(b, 20, 127), 127, "a fader standing low takes nothing over from a playing deck");
    assert_eq!(send(a, 127, 127), 127);
    assert_eq!(send(a, 60, 60), 60, "A leads");
    assert_eq!(send(b, 40, 60), 60, "B is below: it waits");
    assert_eq!(send(b, 70, 70), 70, "B passed the value: it leads");
    assert_eq!(send(a, 50, 70), 70, "A turned away from it: it waits");
    assert_eq!(send(a, 90, 90), 90, "A passed it: it leads again");
}

// ---------------------------------------------------------------- plugged out and in

#[test]
fn unplugging_lets_go_of_what_was_held_and_the_music_plays_on() {
    let e = engine(&[0, 1]);
    e.command_json(r#"{"type":"play","deck":0}"#).unwrap();
    let held = map(
        json!([
            {"midi": "90 01", "action": "deck.cue", "deck": 1},
            {"midi": "90 02", "action": "fx.on_hold", "params": {"unit": 1}},
            {"midi": "90 03", "action": "deck.jog_touch", "deck": 0},
            {"midi": "90 04", "action": "shift"},
        ]),
        json!({}),
    );
    let u = add(&e, "Box", held);
    for how in ["unplugged", "switched off", "another map"] {
        e.unit_midi_in(u, &[0x90, 1, 127, 0x90, 2, 127, 0x90, 4, 127], None).unwrap();
        wait(&e, "held", |s| s.decks[1].position > 0.02 && s.fx.units[1].on);
        let p0 = e.state().decks[0].position;
        let t0 = Instant::now();
        match how {
            "unplugged" => e.unit_plug(u, false).unwrap(),
            "switched off" => e.unit_switch(u, false).unwrap(),
            _ => {
                let m = e.controller_call("map.get", &json!({"unit": u})).unwrap();
                e.controller_call("map.set", &json!({"unit": u, "map": m})).unwrap();
            }
        }
        wait(&e, how, |s| s.decks[1].position < 0.01 && !s.fx.units[1].on);
        std::thread::sleep(Duration::from_millis(200));
        let s = e.state();
        let moved = s.decks[0].position - p0;
        assert!(s.decks[0].playing && (moved - t0.elapsed().as_secs_f64()).abs() < 0.06, "{how}: deck A moved {moved}");
        assert_eq!(e.controller_call("state", &json!({"unit": u})).unwrap()["shift"], false);
        match how {
            "unplugged" => e.unit_plug(u, true).unwrap(),
            "switched off" => e.unit_switch(u, true).unwrap(),
            _ => {}
        }
    }
    // A hand on the platter when the plug comes out: the record runs on.
    e.unit_midi_in(u, &[0x90, 3, 127], None).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let p = e.state().decks[0].position;
    e.unit_plug(u, false).unwrap();
    wait(&e, "runs on", |s| s.decks[0].position > p + 0.2);
}

#[test]
fn a_release_finds_its_press_through_shift_and_map_changes() {
    let mut r = Runner::with_map(map(
        json!([
            {"midi": "90 01", "action": "shift"},
            {"midi": "90 02", "action": "deck.cue", "deck": 4, "layer": "normal"},
            {"midi": "90 02", "action": "deck.start", "deck": 4, "layer": "shift"},
        ]),
        json!({}),
    ));
    let s = quiet();
    assert_eq!(r.feed(&[0x90, 2, 127], &s), [Command::Cue { deck: 4, down: true }]);
    r.feed(&[0x90, 1, 127], &s);
    assert_eq!(r.feed(&[0x90, 2, 0], &s), [Command::Cue { deck: 4, down: false }], "shift pressed meanwhile");
    assert_eq!(r.feed(&[0x90, 2, 127], &s), [Command::Seek { deck: 4, seconds: 0.0 }]);
    assert!(r.feed(&[0x80, 2, 64], &s).is_empty());
    assert!(r.let_go().is_empty());
}

#[test]
fn three_units_played_hard_while_one_comes_and_goes() {
    let e = engine(&[0, 1, 4, 5]);
    for d in [0, 1, 4, 5] {
        e.command_json(&json!({"type": "play", "deck": d}).to_string()).unwrap();
    }
    wait(&e, "all play", |s| [0, 1, 4, 5].iter().all(|&d: &usize| s.decks[d].playing));
    let player = map(
        json!([
            {"midi": "90 01", "action": "deck.jog_touch", "deck": 0},
            {"midi": "B0 01", "enc": "rel_offset", "action": "deck.jog", "deck": 0, "params": {"mode": "nudge"}},
            {"midi": "B0 02", "lsb": "B0 22", "enc": "abs14", "action": "deck.eq_low", "deck": 0},
            {"midi": "B0 03", "lsb": "B0 23", "enc": "abs14", "action": "deck.eq_low", "deck": 1},
        ]),
        json!({}),
    );
    let a = add(&e, "Player", player);
    let mix = add(&e, "MIDI Mix", akai_midimix());
    let stop = AtomicBool::new(false);
    // Time one message of `a` takes from arrival to the audio queue.
    let measure = |n: usize| {
        let mut v: Vec<f64> = (0..n)
            .map(|i| {
                let m = [0xB0, 1, if i % 2 == 0 { 0x41 } else { 0x3F }];
                let t = Instant::now();
                e.unit_midi_in(a, &m, None).unwrap();
                let d = t.elapsed().as_secs_f64() * 1e6;
                std::thread::sleep(Duration::from_micros(300));
                d
            })
            .collect();
        v.sort_by(|x, y| x.total_cmp(y));
        (v[n / 2], v[n * 99 / 100])
    };
    let alone = measure(2000);
    let t0 = Instant::now();
    let p0: Vec<f64> = e.state().decks.iter().map(|d| d.position).collect();
    let mut both = (0.0, 0.0);
    std::thread::scope(|s| {
        let (e, stop) = (&e, &stop);
        s.spawn(move || {
            // Every knob and button of the box as fast as a hand can't, but the PLAY / LOAD / SYNC keys.
            let mut i = 0u32;
            while !stop.load(Ordering::Relaxed) {
                let (cc, v) = ([19, 61, 46, 47, 48, 16, 17, 18, 31][i as usize % 9], (i * 7 % 128) as u8);
                e.unit_midi_in(mix, &[0xB0, cc, v], None).unwrap();
                e.unit_midi_in(mix, &[0x90, [1, 7, 10, 13, 16, 18][i as usize % 6], if i / 6 % 2 == 0 { 127 } else { 0 }], None).unwrap();
                e.unit_take_out(mix).unwrap();
                i += 1;
                std::thread::sleep(Duration::from_micros(200));
            }
        });
        s.spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(40));
                e.unit_plug(mix, false).unwrap();
                std::thread::sleep(Duration::from_millis(10));
                e.unit_plug(mix, true).unwrap();
            }
        });
        s.spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                e.unit_midi_in(0, &[0xB1, 0, 64], None).unwrap_err(); // unit 0 is a real port here: only `midi_in`
                e.midi_in(&[0xB1, 0x0A, 1]);
                e.state();
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        both = measure(2000);
        stop.store(true, Ordering::Relaxed);
    });
    println!("[units] one message, arrival to audio queue: alone median {:.1} us, p99 {:.1} us; with two others played hard {:.1} / {:.1} us", alone.0, alone.1, both.0, both.1);
    assert!(both.0 < alone.0 * 3.0 + 20.0 && both.1 < 1500.0, "{alone:?} {both:?}");
    let dt = t0.elapsed().as_secs_f64();
    for d in [1, 4, 5] {
        let s = e.state();
        assert!(s.decks[d].playing, "deck {d}");
        let moved = s.decks[d].position - p0[d];
        assert!((moved - dt).abs() < 0.25, "deck {d} moved {moved:.2} s in {dt:.2} s");
    }
}

/// 14-bit pairs of one unit never mix with another's, nor two effect units' knobs with each other.
#[test]
fn fourteen_bit_pairs_stay_apart() {
    let m = map(
        json!([
            {"midi": "BF 01", "lsb": "BF 21", "enc": "abs14", "action": "fx.depth", "params": {"unit": 0}},
            {"midi": "BF 02", "lsb": "BF 22", "enc": "abs14", "action": "fx.depth", "params": {"unit": 1}},
        ]),
        json!({}),
    );
    let mut r = Runner::with_map(m);
    let c = r.feed(&[0xBF, 1, 100, 0xBF, 2, 10, 0xBF, 0x21, 0, 0xBF, 0x22, 0], &quiet());
    let want = |unit, msb: u16| Command::FxDepth { unit, value: ((msb << 7) as f64) / 16383.0 };
    assert_eq!(c, [want(0, 100), want(1, 10)]);
}

// ---------------------------------------------------------------- the actions of the box

#[test]
fn encoder_clicks_inside_one_block_all_count() {
    let (mut c, mut h) = common::core();
    let kind = |h: &mut _| common::snap(h).fx[1].kind;
    common::render(&mut c, 256);
    let k0 = kind(&mut h).index();
    let mut r = Runner::with_map(map(
        json!([
            {"midi": "BF 40", "enc": "rel_twos", "action": "fx.kind_step", "params": {"unit": 1}},
            {"midi": "BF 41", "enc": "rel_twos", "action": "fx.beat_step", "params": {"unit": 1}},
            {"midi": "BF 42", "enc": "rel_twos", "action": "fx.channel_step", "params": {"unit": 1, "decks": 6}},
            {"midi": "90 24", "action": "fx.band_toggle", "params": {"unit": 1, "band": "low"}},
            {"midi": "90 25", "action": "fx.band_toggle", "params": {"unit": 1, "band": "mid"}},
            {"midi": "90 26", "action": "fx.band_toggle", "params": {"unit": 1, "band": "hi"}},
            {"midi": "B0 01", "enc": "abs7", "action": "filter.resonance"},
            {"midi": "B0 02", "enc": "abs7", "action": "filter.width"},
            {"midi": "B0 03", "enc": "abs7", "action": "filter.drive"},
        ]),
        json!({}),
    ));
    let mut go = |c: &mut _, h: &mut perform_engine::core::CoreHandle, b: &[u8]| {
        let s = common::snap(h);
        for m in r.feed(b, &s) {
            h.command(m).unwrap();
        }
        common::render(c, 256);
        common::snap(h)
    };
    // Three clicks right, one left, all before the next block.
    let s = go(&mut c, &mut h, &[0xBF, 0x40, 1, 0xBF, 0x40, 1, 0xBF, 0x40, 1, 0xBF, 0x40, 127]);
    assert_eq!(s.fx[1].kind.index(), (k0 + 2) % FxKind::ALL.len());
    let b0 = s.fx[1].beats;
    let list = s.fx[1].kind.beat_list();
    let at = list.iter().position(|b| *b == b0).unwrap();
    let s = go(&mut c, &mut h, &[0xBF, 0x41, 2]);
    assert_eq!(s.fx[1].beats, list[(at + 2).min(list.len() - 1)], "a fast turn (2) is two steps");
    // A … F, then the master, then A again.
    let first = s.fx[1].channel;
    let mut seen = vec![first];
    for _ in 0..7 {
        seen.push(go(&mut c, &mut h, &[0xBF, 0x42, 1]).fx[1].channel);
    }
    assert_eq!(seen[7], first, "{seen:?}");
    assert!((0..6).all(|d| seen.contains(&d)) && seen.contains(&MASTER), "{seen:?}");
    // LOW and MID off in one go; the last range can't be switched off.
    let s = go(&mut c, &mut h, &[0x90, 0x24, 127, 0x90, 0x25, 127]);
    assert_eq!(s.fx[1].bands, 4);
    assert_eq!(go(&mut c, &mut h, &[0x90, 0x26, 127]).fx[1].bands, 4);
    // Three filter knobs in one block (SEND ALL): none loses another's value.
    let s = go(&mut c, &mut h, &[0xB0, 1, 127, 0xB0, 2, 0, 0xB0, 3, 127]);
    assert_eq!(s.knobs.filter, [1.0, 0.0, 1.0]);
}

#[test]
fn x_pad_is_on_while_touched_at_the_beat_under_the_finger() {
    let mut r = Runner::with_map(map(
        json!([
            {"midi": "9F 50", "action": "fx.xpad_touch", "params": {"unit": 0}},
            {"midi": "BF 15", "lsb": "BF 35", "enc": "abs14", "action": "fx.xpad", "params": {"unit": 0}},
        ]),
        json!({}),
    ));
    let s = quiet();
    let list = s.fx[0].kind.beat_list();
    let pos = |v: u8| [0xBF, 0x15, v, 0xBF, 0x35, 0];
    r.feed(&[0x9F, 0x50, 127, 0x9F, 0x50, 0], &s);
    assert!(r.feed(&pos(0), &s).is_empty(), "the finger is off: the beat waits");
    let on = r.feed(&[0x9F, 0x50, 127], &s);
    assert_eq!(on, [Command::FxBeats { unit: 0, beats: list[0] }, Command::FxOn { unit: 0, on: true }], "the beat first, then on");
    assert_eq!(r.feed(&pos(127), &s), [Command::FxBeats { unit: 0, beats: *list.last().unwrap() }]);
    assert!(r.feed(&pos(126), &s).is_empty(), "same place: nothing sent again");
    assert_eq!(r.feed(&[0x9F, 0x50, 0], &s), [Command::FxOn { unit: 0, on: false }]);
    assert!(r.feed(&pos(3), &s).is_empty(), "the lifting finger changes nothing");
    r.feed(&[0x9F, 0x50, 127], &s);
    assert_eq!(r.let_go(), [Command::FxOn { unit: 0, on: false }], "unplugged under the finger");
}

#[test]
fn midimix_first_dump_changes_nothing_that_sounds() {
    let mut r = Runner::with_map(akai_midimix());
    let mut s = quiet();
    s.decks[4].playing = true;
    s.fx[1].on = true;
    r.live = true; // as in the app
    r.connected(true);
    // SEND ALL: every knob and fader standing at 10.
    let dump: Vec<u8> = (16..=31).chain(46..=62).flat_map(|c| [0xB0, c, 10]).collect();
    let c = r.feed(&dump, &s);
    let e_or_fx = |c: &Command| c.deck() == Some(4) || matches!(c, Command::FxSelect { .. } | Command::FxBeats { .. } | Command::FxDepth { unit: 1, .. } | Command::FilterKnob { .. });
    assert!(!c.iter().any(e_or_fx), "{c:?}");
    // The silent deck F takes its knobs as they stand.
    assert!(c.contains(&Command::Volume { deck: 5, value: 10.0 / 127.0 }));
    // The middle has no click on this unit: near it is exactly flat.
    let m = r.feed(&[0xB0, 58, 65], &s);
    assert_eq!(m, [Command::Eq { deck: 5, band: perform_engine::command::EqBand::High, value: 0.5 }]);
    // The effect knob then picks by position.
    let k = r.feed(&[0xB0, 28, 127], &s);
    assert_eq!(k, [Command::FxSelect { unit: 1, kind: *FxKind::ALL.last().unwrap() }]);
}

#[test]
fn taps_are_timed_by_the_event() {
    let mut r = Runner::with_map(akai_midimix());
    let s = quiet();
    let mut last = Vec::new();
    for i in 0..5 {
        last = r.feed_at(&[0x90, 15, 127, 0x90, 15, 0], &s, 100.0 + i as f64 * 60.0 / 128.0);
    }
    assert!(matches!(last[..], [Command::FxTempo { bpm }] if (bpm - 128.0).abs() < 1e-6), "{last:?}");
}

#[test]
fn lights_and_rings_show_values() {
    let led = |state: &str, p: Value| json!({"midi": "B0 30", "state": state, "params": p});
    let val = |state: &str, p: Value, s: &Snapshot| {
        let v = Runner::with_map(map(json!([]), json!({"outputs": [led(state, p)]}))).leds(s);
        v[0].2
    };
    let mut s = quiet();
    s.fx[1].depth = 0.5;
    assert_eq!(val("fx.depth", json!({"unit": 1, "lo": 1, "hi": 11}), &s), 6, "a ring with 11 lights");
    s.fx[1].channel = MASTER;
    assert_eq!(val("fx.channel_at", json!({"unit": 1, "lo": 0, "hi": 6}), &s), 6);
    s.fx[0].bands = 0b110;
    assert_eq!(val("fx.band", json!({"unit": 0, "band": "low"}), &s), 0);
    assert_eq!(val("fx.band", json!({"unit": 0, "band": "hi"}), &s), 127);
    s.fx[0].quantize = true;
    assert_eq!(val("fx.quantize", json!({}), &s), 127);
    assert_eq!(val("filter.width", json!({"lo": 0, "hi": 127}), &s), 127);
}

#[test]
fn old_maps_load_as_they_were() {
    let old = r#"{"id":"user-old","name":"Old","options":{"takeover":0.03},"inputs":[{"midi":"90 01","action":"deck.play","deck":3}]}"#;
    let m = ControllerMap::from_json(old).unwrap();
    assert_eq!((m.options.center_zone, m.decks, m.routing.len()), (0.0, 2, 0));
    assert_eq!(Runner::with_map(m).feed(&[0x90, 1, 127], &quiet()), [Command::Play { deck: 3 }]);
    for m in builtin_maps() {
        assert_eq!(ControllerMap::from_json(&m.to_json_pretty()).unwrap(), m, "{}", m.id);
    }
}

// ---------------------------------------------------------------- next to the XDJ-AZ

#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
#[test]
fn the_xdj_az_and_a_box_do_not_disturb_each_other() {
    use perform_engine::controller_sim::{MidiPort, VirtualAzPort};
    let e = engine(&[0, 1, 4]);
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)));
    let mix = add(&e, "MIDI Mix", akai_midimix());
    az.send(&[0x90, 0x00, 0x7F]); // PLAY 1 on the AZ
    e.unit_midi_in(mix, &[0x90, 3, 127], None).unwrap(); // PLAY E on the box
    wait(&e, "both play", |s| s.decks[0].playing && s.decks[4].playing);
    // CUE 2 held on the AZ when its plug comes out.
    az.send(&[0x91, 0x01, 0x7F]);
    wait(&e, "cue sounds", |s| s.decks[1].position > 0.05);
    az.sim.set_unplugged(true);
    let end = Instant::now() + Duration::from_secs(6);
    while e.state().decks[1].position > 0.01 {
        assert!(Instant::now() < end, "the AZ's cue stayed held");
        std::thread::sleep(Duration::from_millis(20));
    }
    let s = e.state();
    assert!(s.decks[0].playing && s.decks[4].playing, "the music plays on");
    e.unit_midi_in(mix, &[0x90, 3, 0, 0x90, 3, 127], None).unwrap();
    wait(&e, "the box still works", |s| !s.decks[4].playing);
}

#[test]
fn pump_gate_freeze_and_filter_types_from_the_box() {
    use perform_engine::djfilter::Character;
    let mut r = Runner::with_map(akai_midimix());
    let mut s = quiet();
    let pump = r.feed(&[0x90, 9, 127, 0x90, 9, 0], &s);
    assert_eq!(
        pump,
        [
            Command::FxChannel { unit: 2, channel: MASTER },
            Command::FxPart { unit: 2, part: 0 },
            Command::FxSelect { unit: 2, kind: FxKind::Pump },
            Command::FxOn { unit: 2, on: true }
        ]
    );
    s.fx[2].kind = FxKind::Pump;
    s.fx[2].on = true;
    assert!(r.leds(&s).contains(&(0x90, 9, 127)), "PUMP lit");
    assert_eq!(r.feed(&[0x90, 9, 127], &s), [Command::FxOn { unit: 2, on: false }]);
    assert_eq!(r.feed(&[0x90, 25, 127], &s), [Command::FxFreeze { unit: 1, on: true }]);
    assert_eq!(r.let_go(), [Command::FxFreeze { unit: 1, on: false }], "unplugged with FREEZE held");
    r.feed(&[0xB0, 50, 0, 0xB0, 51, 0], &s);
    assert_eq!(r.feed(&[0xB0, 50, 127], &s), [Command::FilterCharacter { character: Character::Acid }]);
    assert_eq!(r.feed(&[0xB0, 51, 127], &s), [Command::FxSteps { unit: 1, pattern: perform_engine::fx::pump::PATTERNS[5].1 }]);
    // Deck E is a channel of its own, though the first maps' "4" is the master.
    let m = map(json!([{"midi": "90 01", "action": "fx.channel", "params": {"deck": 4}}, {"midi": "90 02", "action": "fx.channel", "params": {"channel": 4}}]), json!({}));
    let c = Runner::with_map(m).feed(&[0x90, 1, 127, 0x90, 2, 127], &s);
    assert_eq!(c, [Command::FxChannel { unit: 0, channel: 4 }, Command::FxChannel { unit: 0, channel: MASTER }]);
}
