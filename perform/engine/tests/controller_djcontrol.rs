//! The DJControl MIX table tests (midi_map.rs), run against the data-driven map (controller/maps/djcontrol_mix.json).
use perform_engine::controller::Runner as Mapper;
use perform_engine::midi::{GOODBYE, HELLO};
use perform_engine::state::Snapshot;
use perform_engine::{Command, EqBand, HeadphoneMode, HotcueAction, JogMode};

fn snap() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.volume = 1.0;
        d.eq = [0.5; 3];
        d.filter = 0.5;
        d.pitch_range = 8.0;
        d.rate = 1.0;
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
    }
    s.crossfader = 0.5;
    s.master_volume = 0.8;
    s.headphone_volume = 0.8;
    s.cue_mix = 0.5;
    s
}

fn one(m: &mut Mapper, s: &Snapshot, bytes: &[u8]) -> Option<Command> {
    let v = m.feed(bytes, s);
    assert!(v.len() <= 1, "{bytes:02X?} → {v:?}");
    v.into_iter().next()
}

#[test]
fn deck_buttons() {
    let s = snap();
    let mut m = Mapper::new();
    for (st, deck) in [(0x91u8, 0u8), (0x92, 1)] {
        assert_eq!(one(&mut m, &s, &[st, 0x07, 0x7F]), Some(Command::TogglePlay { deck }));
        assert_eq!(one(&mut m, &s, &[st, 0x07, 0x00]), None, "play release does nothing");
        assert_eq!(one(&mut m, &s, &[st, 0x06, 0x7F]), Some(Command::Cue { deck, down: true }));
        assert_eq!(one(&mut m, &s, &[st, 0x06, 0x00]), Some(Command::Cue { deck, down: false }));
        assert_eq!(one(&mut m, &s, &[st, 0x05, 0x7F]), Some(Command::Sync { deck }));
        assert_eq!(one(&mut m, &s, &[st, 0x0C, 0x7F]), Some(Command::Pfl { deck, on: true }));
        assert_eq!(one(&mut m, &s, &[st, 0x08, 0x7F]), Some(Command::JogTouch { deck, down: true }));
        assert_eq!(one(&mut m, &s, &[st, 0x08, 0x00]), Some(Command::JogTouch { deck, down: false }));
        // note-off form of a release
        assert_eq!(one(&mut m, &s, &[st - 0x10, 0x06, 0x40]), Some(Command::Cue { deck, down: false }));
    }
    // PFL toggles against the current state.
    let mut s2 = snap();
    s2.decks[1].pfl = true;
    assert_eq!(one(&mut m, &s2, &[0x92, 0x0C, 0x7F]), Some(Command::Pfl { deck: 1, on: false }));
}

#[test]
fn shift_layer() {
    let s = snap();
    let mut m = Mapper::new();
    assert_eq!(one(&mut m, &s, &[0x90, 0x03, 0x7F]), None);
    assert!(m.shift);
    for (st, deck) in [(0x94u8, 0u8), (0x95, 1)] {
        assert_eq!(one(&mut m, &s, &[st, 0x07, 0x7F]), Some(Command::TogglePlay { deck }));
        assert_eq!(one(&mut m, &s, &[st, 0x06, 0x7F]), Some(Command::Seek { deck, seconds: 0.0 }));
        assert_eq!(one(&mut m, &s, &[st, 0x05, 0x7F]), Some(Command::Keylock { deck, on: true }));
        assert_eq!(
            one(&mut m, &s, &[st, 0x0C, 0x7F]),
            Some(Command::HeadphoneMode { mode: HeadphoneMode::Split }),
            "shift + PFL toggles headphone mode"
        );
    }
    let mut s2 = snap();
    s2.split = true;
    assert_eq!(one(&mut m, &s2, &[0x94, 0x0C, 0x7F]), Some(Command::HeadphoneMode { mode: HeadphoneMode::Blend }));
    // shifted jog = seek
    assert_eq!(one(&mut m, &s, &[0xB4, 0x0A, 0x01]), Some(Command::Jog { deck: 0, delta: 1.0, mode: JogMode::Seek }));
    assert_eq!(one(&mut m, &s, &[0xB5, 0x0A, 0x7F]), Some(Command::Jog { deck: 1, delta: -1.0, mode: JogMode::Seek }));
    assert_eq!(one(&mut m, &s, &[0x90, 0x03, 0x00]), None);
    assert!(!m.shift);
}

#[test]
fn vinyl_and_jogs() {
    let s = snap();
    let mut m = Mapper::new();
    assert!(m.vinyl, "vinyl mode on by default");
    // Untouched top = nudge; touched top = scratch; edge always nudge.
    assert_eq!(one(&mut m, &s, &[0xB1, 0x0A, 0x01]), Some(Command::Jog { deck: 0, delta: 1.0, mode: JogMode::Nudge }));
    one(&mut m, &s, &[0x91, 0x08, 0x7F]);
    assert_eq!(one(&mut m, &s, &[0xB1, 0x0A, 0x7F]), Some(Command::Jog { deck: 0, delta: -1.0, mode: JogMode::Scratch }));
    assert_eq!(one(&mut m, &s, &[0xB1, 0x0A, 0x03]), Some(Command::Jog { deck: 0, delta: 3.0, mode: JogMode::Scratch }));
    assert_eq!(one(&mut m, &s, &[0xB1, 0x09, 0x7E]), Some(Command::Jog { deck: 0, delta: -2.0, mode: JogMode::Nudge }));
    assert_eq!(one(&mut m, &s, &[0xB2, 0x09, 0x01]), Some(Command::Jog { deck: 1, delta: 1.0, mode: JogMode::Nudge }));
    one(&mut m, &s, &[0x91, 0x08, 0x00]);
    // Vinyl off: touch ignored, top = nudge.
    assert_eq!(one(&mut m, &s, &[0x91, 0x03, 0x7F]), None);
    assert!(!m.vinyl);
    assert_eq!(one(&mut m, &s, &[0x91, 0x08, 0x7F]), None);
    assert_eq!(one(&mut m, &s, &[0xB1, 0x0A, 0x01]), Some(Command::Jog { deck: 0, delta: 1.0, mode: JogMode::Nudge }));
    assert_eq!(m.log.back().unwrap().note, None);
}

#[test]
fn knobs_and_faders() {
    let s = snap();
    let mut m = Mapper::new();
    for (st, deck) in [(0xB1u8, 0u8), (0xB2, 1)] {
        assert_eq!(one(&mut m, &s, &[st, 0x00, 127]), Some(Command::Volume { deck, value: 1.0 }));
        assert_eq!(one(&mut m, &s, &[st, 0x02, 0]), Some(Command::Eq { deck, band: EqBand::Low, value: 0.0 }));
        assert_eq!(one(&mut m, &s, &[st, 0x01, 64]), Some(Command::Filter { deck, value: 64.0 / 127.0 }));
    }
    assert_eq!(one(&mut m, &s, &[0xB0, 0x00, 0]), Some(Command::Crossfader { value: 0.0 }));
    assert_eq!(one(&mut m, &s, &[0xB0, 0x03, 127]), Some(Command::MasterVolume { value: 1.0 }));
    assert_eq!(one(&mut m, &s, &[0xB0, 0x04, 100]), Some(Command::HeadphoneVolume { value: 100.0 / 127.0 }));
}

#[test]
fn pitch_14_bit() {
    let s = snap();
    let mut m = Mapper::new();
    // MSB then LSB: value on the LSB.
    assert_eq!(one(&mut m, &s, &[0xB1, 0x08, 0x40]), None);
    assert_eq!(one(&mut m, &s, &[0xB1, 0x28, 0x00]), Some(Command::Pitch { deck: 0, value: 8192.0 / 16383.0 * 2.0 - 1.0 }));
    assert_eq!(one(&mut m, &s, &[0xB2, 0x08, 0x7F]), None);
    assert_eq!(one(&mut m, &s, &[0xB2, 0x28, 0x7F]), Some(Command::Pitch { deck: 1, value: 1.0 }));
    assert_eq!(one(&mut m, &s, &[0xB2, 0x08, 0x00]), None);
    assert_eq!(one(&mut m, &s, &[0xB2, 0x28, 0x00]), Some(Command::Pitch { deck: 1, value: -1.0 }));
    // Full resolution: one LSB step is visible.
    assert_eq!(one(&mut m, &s, &[0xB1, 0x08, 0x20]), None);
    let a = one(&mut m, &s, &[0xB1, 0x28, 0x10]).unwrap();
    assert_eq!(one(&mut m, &s, &[0xB1, 0x08, 0x20]), None);
    let b = one(&mut m, &s, &[0xB1, 0x28, 0x11]).unwrap();
    match (a, b) {
        (Command::Pitch { value: va, .. }, Command::Pitch { value: vb, .. }) => {
            assert!(((vb - va) - 2.0 / 16383.0).abs() < 1e-12)
        }
        _ => panic!(),
    }
    // A controller that only ever sends MSB still works (after two MSBs in a row).
    let mut m = Mapper::new();
    assert_eq!(one(&mut m, &s, &[0xB1, 0x08, 0x10]), None);
    assert!(one(&mut m, &s, &[0xB1, 0x08, 0x11]).is_some());
}

#[test]
fn running_status_and_multiple_messages() {
    let s = snap();
    let mut m = Mapper::new();
    // B1 0A 01, then running status 0A 01 0A 01, then a note.
    let v = m.feed(&[0xB1, 0x0A, 0x01, 0x0A, 0x01, 0x0A, 0x7F, 0x91, 0x07, 0x7F], &s);
    assert_eq!(v.len(), 4);
    assert_eq!(v[2], Command::Jog { deck: 0, delta: -1.0, mode: JogMode::Nudge });
    assert_eq!(v[3], Command::TogglePlay { deck: 0 });
    // Split across calls.
    assert!(m.feed(&[0x92], &s).is_empty());
    assert!(m.feed(&[0x07], &s).is_empty());
    assert_eq!(m.feed(&[0x7F], &s), vec![Command::TogglePlay { deck: 1 }]);
    // Realtime bytes interleaved are ignored.
    assert_eq!(m.feed(&[0x91, 0xF8, 0x05, 0x7F], &s), vec![Command::Sync { deck: 0 }]);
}

#[test]
fn soft_takeover() {
    let mut s = snap();
    let mut m = Mapper::new();
    // First hardware value is taken as-is.
    assert!(one(&mut m, &s, &[0xB1, 0x00, 127]).is_some());
    s.decks[0].volume = 1.0;
    // The UI sets the volume to 0.3: the fader (at 1.0) must come down through 0.3 first.
    m.note_external(&Command::Volume { deck: 0, value: 0.3 });
    s.decks[0].volume = 0.3;
    assert_eq!(one(&mut m, &s, &[0xB1, 0x00, 120]), None);
    assert!(m.log.back().unwrap().note.as_deref().unwrap().starts_with("soft takeover"));
    assert_eq!(one(&mut m, &s, &[0xB1, 0x00, 80]), None);
    // Within the pickup window → takes over.
    assert!(one(&mut m, &s, &[0xB1, 0x00, 39]).is_some());
    assert!(one(&mut m, &s, &[0xB1, 0x00, 20]).is_some());
    // Crossing over in one jump also picks up.
    m.note_external(&Command::Volume { deck: 0, value: 0.5 });
    s.decks[0].volume = 0.5;
    assert!(one(&mut m, &s, &[0xB1, 0x00, 100]).is_some(), "20 → 100 crosses 0.5");

    // Pitch: sync moves the tempo; the fader must pick it up again.
    let mut m = Mapper::new();
    one(&mut m, &s, &[0xB1, 0x08, 0x40]);
    assert!(one(&mut m, &s, &[0xB1, 0x28, 0x00]).is_some());
    assert_eq!(one(&mut m, &s, &[0x91, 0x05, 0x7F]), Some(Command::Sync { deck: 0 }));
    s.decks[0].pitch = -0.5; // sync slowed the deck
    one(&mut m, &s, &[0xB1, 0x08, 0x41]);
    assert_eq!(one(&mut m, &s, &[0xB1, 0x28, 0x00]), None, "fader at +0.01 does not undo sync");
    one(&mut m, &s, &[0xB1, 0x08, 0x20]);
    assert!(one(&mut m, &s, &[0xB1, 0x28, 0x00]).is_some(), "crossed −0.5: picked up");
    // A new connection resets takeover: the controller's dump wins.
    m.note_external(&Command::Crossfader { value: 0.9 });
    m.reset_connection();
    assert!(one(&mut m, &s, &[0xB0, 0x00, 0]).is_some());
}

#[test]
fn pads() {
    let mut s = snap();
    let mut m = Mapper::new();
    for (st, deck) in [(0x96u8, 0u8), (0x97, 1)] {
        for i in 0..4u8 {
            assert_eq!(
                one(&mut m, &s, &[st, i, 0x7F]),
                Some(Command::Hotcue { deck, index: i, action: HotcueAction::Set, seconds: None }),
                "empty pad sets"
            );
            s.decks[deck as usize].hotcues[i as usize] = 3.0;
            assert_eq!(
                one(&mut m, &s, &[st, i, 0x7F]),
                Some(Command::Hotcue { deck, index: i, action: HotcueAction::Trigger, seconds: None }),
                "set pad triggers"
            );
            assert_eq!(
                one(&mut m, &s, &[st, 0x08 + i, 0x7F]),
                Some(Command::Hotcue { deck, index: i, action: HotcueAction::Clear, seconds: None }),
                "shift + pad clears"
            );
            assert_eq!(
                one(&mut m, &s, &[st, i, 0x00]),
                Some(Command::Hotcue { deck, index: i, action: HotcueAction::Release, seconds: None }),
                "pad release emits Release for hotcue gate"
            );
        }
        for (i, beats) in [1.0, 2.0, 4.0, 8.0].into_iter().enumerate() {
            assert_eq!(one(&mut m, &s, &[st, 0x30 + i as u8, 0x7F]), Some(Command::Loop { deck, beats }));
        }
        s.decks[deck as usize].loop_beats = 4.0;
        assert_eq!(one(&mut m, &s, &[st, 0x32, 0x7F]), Some(Command::Loop { deck, beats: 0.0 }), "same pad exits");
        assert_eq!(one(&mut m, &s, &[st, 0x20, 0x7F]), None);
        assert!(m.log.back().unwrap().note.as_deref().unwrap().contains("FX"));
        assert_eq!(one(&mut m, &s, &[st, 0x10, 0x7F]), None);
        assert!(m.log.back().unwrap().note.as_deref().unwrap().contains("sampler"));
    }
}

#[test]
fn log_and_leds() {
    let mut s = snap();
    let mut m = Mapper::new();
    for _ in 0..60 {
        m.feed(&[0xB1, 0x09, 0x01], &s);
    }
    assert_eq!(m.log.len(), 50);
    let e = m.log.back().unwrap();
    assert_eq!(e.bytes, "B1 09 01");
    assert_eq!(e.command.as_ref().unwrap()["type"], "jog");
    // LEDs: first call sends everything, then only changes.
    let all = m.led_updates(&s, false);
    assert_eq!(all.len() % 3, 0);
    assert!(all.len() >= 3 * 20);
    assert!(m.led_updates(&s, false).is_empty());
    s.decks[0].playing = true;
    s.decks[1].hotcues[2] = 1.0;
    let ch = m.led_updates(&s, false);
    assert!(ch.chunks(3).any(|c| c == [0x91, 0x07, 0x7F]));
    assert!(ch.chunks(3).any(|c| c == [0x97, 0x02, 0x7F]));
    assert_eq!(HELLO, [0xB0, 0x7F, 0x7F]);
    assert_eq!(GOODBYE, [0xB0, 0x7F, 0x00]);
}
