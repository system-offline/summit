//! Offline audit of AlphaTheta XDJ-AZ MIDI mapping against rekordbox's bundled CSVs
//! (`XDJ-AZ.midi.csv` and `XDJ-AZ MIDI.midi.csv`) and end-to-end virtual unit tests.
#![cfg(all(feature = "xdjaz", not(target_os = "android")))]

use std::path::Path;
use std::time::{Duration, Instant};

use perform_engine::command::{AutoCueMode, XfSide};
use perform_engine::controller::map::ControllerMap;
use perform_engine::controller::rekordbox;
use perform_engine::controller_sim::{LedState, MidiPort, Script, VirtualAzPort};
use perform_engine::fx::FxKind;
use perform_engine::state::Snapshot;
use perform_engine::xdjaz_map::{rel_twos, AzMapper, CtlEvent, PadMode, PAD_ON};
use perform_engine::{Command, Engine, OutputConfig, Track};

const SR: u32 = 44_100;

fn snap() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
        d.pitch_range = 8.0;
        d.volume = 1.0;
        d.loaded = true;
    }
    s.crossfader = 0.5;
    s
}

fn parse_msg_hex(s: &str) -> Option<(u8, u8)> {
    let s = s.trim();
    if s.len() != 4 {
        return None;
    }
    let st = u8::from_str_radix(&s[0..2], 16).ok()?;
    let d1 = u8::from_str_radix(&s[2..4], 16).ok()?;
    (st & 0x80 != 0).then_some((st, d1))
}

fn expand_csv_inputs(base: &str, cols: &[&str]) -> Vec<(u8, u8)> {
    let b = parse_msg_hex(base);
    let mut v = Vec::new();
    let mut any_deck = false;
    for c in cols {
        let c = c.trim();
        if c.is_empty() {
            continue;
        }
        any_deck = true;
        if c.len() == 4 {
            if let Some(m) = parse_msg_hex(c) {
                v.push(m);
            }
        } else if let (Some((st, d1)), Ok(ch)) = (b, c.parse::<u8>()) {
            if ch < 16 {
                v.push((st | ch, d1));
            }
        }
    }
    if !any_deck {
        if let Some(m) = b {
            v.push(m);
        }
    }
    v
}

#[test]
fn every_xdjaz_csv_row_is_accounted_for() {
    let dir = Path::new(rekordbox::DEFAULT_DIR);
    let csv_path = dir.join("XDJ-AZ.midi.csv");
    let midi_csv_path = dir.join("XDJ-AZ MIDI.midi.csv");
    if !csv_path.exists() {
        eprintln!("rekordbox XDJ-AZ CSV not found at {}: skipped", csv_path.display());
        return;
    }
    // Both bundled CSVs must import and validate cleanly through the generic importer.
    for path in [&csv_path, &midi_csv_path] {
        let res = rekordbox::import_file(path).unwrap();
        res.map.validate().unwrap();
        ControllerMap::from_json(&res.map.to_json_pretty()).unwrap();
    }

    let raw = std::fs::read_to_string(&csv_path).unwrap();
    let s = snap();
    let mut m = AzMapper::new();
    let mut checked = 0usize;
    let mut unmapped = Vec::new();
    for (lineno, line) in raw.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim_end_matches('\r');
        if line.starts_with("@file") || line.starts_with("#name") || line.starts_with("# ") || line.trim_matches(',').trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 14 {
            continue;
        }
        let (name, func, kind, inp) = (cols[0].trim(), cols[1].trim(), cols[2].trim(), cols[3].trim());
        if kind == "Parameter" || kind == "Indicator" || kind == "JogIndicator" {
            continue;
        }
        let msgs = expand_csv_inputs(inp, &cols[4..8]);
        if msgs.is_empty() {
            continue;
        }
        for (st, d1) in msgs {
            let before = m.log.len();
            let bytes: Vec<u8> = match kind {
                "KnobSliderHiRes" => vec![st, d1, 0x40, st, d1 + 0x20, 0x00],
                "Value" if (st & 0xF0) == 0xB0 && d1 == 0x1C => vec![st, d1, 0x40, st, 0x3C, 0x00],
                "Rotary" => vec![st, d1, 0x01, st, d1, 0x7F],
                "JogRotate" | "Difference" => vec![st, d1, 0x41],
                "KnobSlider" => vec![st, d1, 0x40],
                "Button" | "Pad" | "JogTouch" => vec![st, d1, 0x7F, st, d1, 0x00],
                _ => continue,
            };
            let _ = m.feed_at(&bytes, &s, 100.0 + checked as f64);
            checked += 1;
            let added = m.log.len().saturating_sub(before);
            for entry in m.log.iter().rev().take(added) {
                if let Some(note) = entry.note.as_deref() {
                    if note.starts_with("unmapped") {
                        unmapped.push(format!("line {}: {name}/{func} ({kind}) {} -> {note}", lineno + 1, entry.bytes));
                    }
                }
            }
        }
    }
    assert!(checked > 200, "expected >200 CSV input checks, got {checked}");
    assert!(unmapped.is_empty(), "unmapped XDJ-AZ CSV rows:\n{}", unmapped.join("\n"));
}

#[test]
fn browser_zoom_autocue_load_double_and_mixer_faders() {
    let mut s = snap();
    let mut m = AzMapper::new();

    // Two's complement rotary decoding.
    assert_eq!(rel_twos(0x01), 1);
    assert_eq!(rel_twos(0x05), 5);
    assert_eq!(rel_twos(0x7F), -1);
    assert_eq!(rel_twos(0x7B), -5);

    // Browser encoder & Zoom on channel 0 (CSV channel) and channel 4 (fallback).
    for ch in [0u8, 4u8] {
        m.events.clear();
        let _ = m.feed(&[0xB0 | ch, 0x4F, 0x01, 0xB0 | ch, 0x4F, 0x7F, 0xB0 | ch, 0x4F, 0x00, 0xB0 | ch, 0x4F, 0x40], &s);
        assert_eq!(m.events, vec![CtlEvent::Browse { delta: 1 }, CtlEvent::Browse { delta: -1 }], "browse ch {ch}");
        m.events.clear();
        let _ = m.feed(&[0xB0 | ch, 0x60, 0x02, 0xB0 | ch, 0x60, 0x7E, 0xB0 | ch, 0x60, 0x00, 0xB0 | ch, 0x60, 0x40], &s);
        assert_eq!(m.events, vec![CtlEvent::Zoom { delta: 2 }, CtlEvent::Zoom { delta: -2 }], "zoom ch {ch}");
        m.events.clear();
        let _ = m.feed(&[0x90 | ch, 0x33, 0x7F, 0x90 | ch, 0x61, 0x7F, 0x90 | ch, 0x5F, 0x7F, 0x90 | ch, 0x32, 0x7F], &s);
        assert_eq!(
            m.events,
            vec![CtlEvent::BrowsePress, CtlEvent::BrowsePress, CtlEvent::BrowsePress, CtlEvent::Back],
            "browser buttons ch {ch}"
        );
        m.events.clear();
        let _ = m.feed(&[0x90 | ch, 0x30, 0x7F, 0x90 | ch, 0x62, 0x7F, 0x90 | ch, 0x31, 0x7F, 0x90 | ch, 0x5D, 0x7F], &s);
        assert!(m.events.is_empty(), "unsupported browser buttons ch {ch}");
    }

    // AutoCue toggle on decks 1..4.
    for d in 0..4u8 {
        assert_eq!(m.feed(&[0x90 | d, 0x34, 0x7F], &s), vec![Command::AutoCue { mode: AutoCueMode::FirstAudio }]);
        assert_eq!(m.feed(&[0x90 | d, 0x34, 0x7F], &s), vec![Command::AutoCue { mode: AutoCueMode::Off }]);
    }

    // Load single click vs double-click instant double (deterministic timestamps).
    m.events.clear();
    m.feed_at(&[0x90, 0x51, 0x7F], &s, 1.0);
    assert_eq!(m.events, vec![CtlEvent::Load { deck: 0 }]);
    m.events.clear();
    // Second click > 0.5 s later: still Load.
    m.feed_at(&[0x90, 0x51, 0x7F], &s, 1.6);
    assert_eq!(m.events, vec![CtlEvent::Load { deck: 0 }]);
    m.events.clear();
    // Second click within 0.5 s on paused deck 0 while deck 1 is loaded: InstantDouble.
    m.feed_at(&[0x90, 0x51, 0x7F], &s, 1.9);
    assert_eq!(m.events, vec![CtlEvent::InstantDouble { deck: 0, from: 1 }]);
    assert_eq!(m.doubles, vec![(0, 1)]);
    // Load LED mirrors LoadedIndicator.
    assert!(m.leds(&s, false).contains(&(0x90, 0x51, 0x7F)));
    s.decks[0].loaded = false;
    assert!(m.leds(&s, false).contains(&(0x90, 0x51, 0x00)));
    s.decks[0].loaded = true;

    // Crossfader and channel faders when paused (immediate control).
    assert_eq!(m.feed(&[0xB4, 0x0B, 0x7F], &s), vec![Command::Crossfader { value: 1.0 }]);
    assert_eq!(m.feed(&[0xB4, 0x11, 0x00], &s), vec![Command::Volume { deck: 0, value: 0.0 }]);
    assert_eq!(m.feed(&[0xB4, 0x14, 0x7F], &s), vec![Command::Volume { deck: 3, value: 1.0 }]);
    // Crossfader assign A / Thru / B.
    assert_eq!(m.feed(&[0xB4, 0x41, 0x00], &s), vec![Command::CrossfaderAssign { deck: 0, side: XfSide::A }]);
    assert_eq!(m.feed(&[0xB4, 0x42, 0x40], &s), vec![Command::CrossfaderAssign { deck: 1, side: XfSide::Thru }]);
    assert_eq!(m.feed(&[0xB4, 0x43, 0x7F], &s), vec![Command::CrossfaderAssign { deck: 2, side: XfSide::B }]);

    // Soft takeover on channel fader and crossfader while playing / after note_other.
    let mut s_play = snap();
    s_play.decks[0].playing = true;
    s_play.decks[0].volume = 0.8;
    s_play.crossfader = 0.8;
    let mut m2 = AzMapper::new();
    m2.note_other("deck.volume/0");
    m2.note_other("crossfader");
    assert!(m2.feed_at(&[0xB4, 0x11, 0x20], &s_play, 10.0).is_empty(), "volume waits below target");
    assert!(matches!(m2.events.last(), Some(CtlEvent::Pickup { control, deck: 0, hardware: Some(_), .. }) if control == "deck.volume"));
    assert_eq!(m2.feed_at(&[0xB4, 0x11, 0x7F], &s_play, 10.1), vec![Command::Volume { deck: 0, value: 1.0 }]);
    assert!(m2.feed_at(&[0xB4, 0x0B, 0x20], &s_play, 10.2).is_empty(), "crossfader waits below target");
    assert_eq!(m2.feed_at(&[0xB4, 0x0B, 0x7F], &s_play, 10.3), vec![Command::Crossfader { value: 1.0 }]);
}

#[test]
fn pad_modes_fx_banks_pages_leds_and_parameter_shift() {
    let mut s = snap();
    let mut m = AzMapper::new();

    // Pad mode buttons emit CtlEvent::PadMode with exact PKPadModes names (except Keyboard).
    let expected = [
        (0x22u8, "hot_cue"),
        (0x23, "beat_loop"),
        (0x24, "pad_fx1"),
        (0x25, "beat_jump"),
        (0x27, "stems"),
        (0x28, "key_shift"),
        (0x29, "sampler"),
    ];
    for (note, mode_str) in expected {
        m.events.clear();
        assert!(m.feed(&[0x90, note, 0x7F], &s).is_empty());
        assert_eq!(m.events, vec![CtlEvent::PadMode { deck: 0, mode: mode_str.into() }], "note {note:#04x}");
    }
    m.events.clear();
    assert!(m.feed(&[0x90, 0x26, 0x7F], &s).is_empty());
    assert_eq!(m.pad_mode[0], PadMode::Keyboard);
    assert!(m.events.is_empty(), "Keyboard mode emits no CtlEvent::PadMode");

    // PAD FX bank & page switches (pads 5..8 + SHIFT, offset 0x08 on ch 9).
    m.events.clear();
    assert!(m.feed(&[0x99, 0x08, 0x7F], &s).is_empty());
    assert_eq!(m.events, vec![CtlEvent::PadMode { deck: 0, mode: "pad_fx1".into() }]);
    m.events.clear();
    assert!(m.feed(&[0x99, 0x1B, 0x7F], &s).is_empty());
    assert_eq!(m.events, vec![CtlEvent::PadMode { deck: 0, mode: "pad_fx2".into() }]);
    assert!(m.feed(&[0x99, 0x2E, 0x7F], &s).is_empty());
    assert!(m.feed(&[0x99, 0x41, 0x7F], &s).is_empty());

    // PAD FX LEDs: active pad + bank indicator light up on the selected bank/page.
    let fx = &mut s.fx[perform_engine::fx::PAD_UNIT];
    fx.on = true;
    fx.channel = 0;
    fx.kind = FxKind::Mobius; // PAD_FX2 slot 9 (index 8 -> pad 0, page 1, offset 0x07)
    fx.beats = 16.0;
    let leds = m.leds(&s, false);
    assert!(leds.contains(&(0x99, 0x1B, 0x7F)), "PAD FX2 bank LED lit");
    assert!(leds.contains(&(0x99, 0x08, 0x00)), "PAD FX1 bank LED off");
    assert!(leds.contains(&(0x95, 0x07, PAD_ON)), "PAD FX2 page 2 pad 1 lit");

    // Switch back to PAD FX1 page 1 and verify pad 1 (echo 0.25) lights.
    let _ = m.feed(&[0x99, 0x08, 0x7F, 0x99, 0x2E, 0x7F], &s);
    let fx = &mut s.fx[perform_engine::fx::PAD_UNIT];
    fx.kind = FxKind::Echo;
    fx.beats = 0.25;
    let leds = m.leds(&s, false);
    assert!(leds.contains(&(0x99, 0x08, 0x7F)), "PAD FX1 bank LED lit");
    assert!(leds.contains(&(0x95, 0x04, PAD_ON)), "PAD FX1 page 1 pad 1 lit");

    // Beat Jump Parameter1Left (0x99 0x30) / Parameter1Right (0x99 0x43) halve/double jump pads.
    assert_eq!(m.feed(&[0x95, 0x09, 0x7F], &s), vec![Command::BeatJump { deck: 0, beats: -1.0 }]);
    assert!(m.feed(&[0x99, 0x30, 0x7F], &s).is_empty());
    assert_eq!(m.feed(&[0x95, 0x09, 0x7F], &s), vec![Command::BeatJump { deck: 0, beats: -0.5 }]);
    assert!(m.feed(&[0x99, 0x43, 0x7F, 0x99, 0x43, 0x7F], &s).is_empty());
    assert_eq!(m.feed(&[0x95, 0x09, 0x7F], &s), vec![Command::BeatJump { deck: 0, beats: -2.0 }]);
    // Clamping at min (-4 -> 1/16) and max (+3 -> 8).
    for _ in 0..10 {
        let _ = m.feed(&[0x99, 0x30, 0x7F], &s);
    }
    assert_eq!(m.feed(&[0x95, 0x09, 0x7F], &s), vec![Command::BeatJump { deck: 0, beats: -1.0 / 16.0 }]);
    for _ in 0..10 {
        let _ = m.feed(&[0x99, 0x43, 0x7F], &s);
    }
    assert_eq!(m.feed(&[0x95, 0x09, 0x7F], &s), vec![Command::BeatJump { deck: 0, beats: -8.0 }]);

    // Key Shift Parameter1Left (0x99 0x36) / Parameter1Right (0x99 0x49) step semitones; pads 1..6 reset.
    s.decks[0].key_shift = 2.0;
    assert_eq!(m.feed(&[0x99, 0x36, 0x7F], &s), vec![Command::KeyShift { deck: 0, semitones: 1.0 }]);
    assert_eq!(m.feed(&[0x99, 0x49, 0x7F], &s), vec![Command::KeyShift { deck: 0, semitones: 3.0 }]);
    assert_eq!(m.feed(&[0x95, 0x10, 0x7F], &s), vec![Command::KeyShift { deck: 0, semitones: 0.0 }]);
    assert_eq!(m.feed(&[0x99, 0x10, 0x7F], &s), vec![Command::KeyShift { deck: 0, semitones: 0.0 }]);
}

#[test]
fn virtual_az_end_to_end_new_controls() {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let samples = vec![0.0f32; 2 * SR as usize * 30];
    e.load_track(0, Track::from_samples(samples.clone(), SR, Some(120.0)), "t0").unwrap();
    e.load_track(1, Track::from_samples(samples, SR, Some(120.0)), "t1").unwrap();
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");

    let wait_for = |what: &str, f: &dyn Fn(&perform_engine::State) -> bool| {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if f(&e.state()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}");
    };

    // Mixer CCs: deck 1 volume, crossfader, crossfader assign.
    Script::new()
        .at(0.0, &[0xB4, 0x11, 0x40])
        .at(0.0, &[0xB4, 0x0B, 0x7F])
        .at(0.0, &[0xB4, 0x41, 0x40])
        .play(&mut az, true, |_| {});
    wait_for("mixer CCs", &|s| {
        (s.decks[0].volume - 64.0 / 127.0).abs() < 0.02 && (s.crossfader - 1.0).abs() < 0.02 && s.decks[0].crossfader_assign == "thru"
    });

    // PAD FX mode + pad 1 pressed: LED lights up in output stream.
    Script::new()
        .at(0.0, &[0x90, 0x24, 0x7F])
        .at(0.02, &[0x95, 0x04, 0x7F])
        .play(&mut az, true, |_| {});
    wait_for("pad fx on", &|s| s.fx.units[perform_engine::fx::PAD_UNIT].on);
    std::thread::sleep(Duration::from_millis(60));
    let mut leds = LedState::default();
    leds.apply(&az.take_output());
    assert!(leds.lit(0x95, 0x04), "PAD FX1 pad 1 LED lit");
    assert!(leds.lit(0x99, 0x08), "PAD FX1 bank LED lit");
    assert!(leds.lit(0x90, 0x51), "LOAD LED lit");
    Script::new().at(0.0, &[0x95, 0x04, 0x00]).play(&mut az, true, |_| {});

    // Beat Jump halved (Parameter1Left 99 30) then pad 2 (+0.5 beat = 0.25 s at 120 BPM).
    e.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    wait_for("seek to 10s", &|s| (s.decks[0].position - 10.0).abs() < 0.02);
    Script::new()
        .at(0.0, &[0x99, 0x30, 0x7F])
        .at(0.02, &[0x95, 0x1C, 0x7F])
        .play(&mut az, true, |_| {});
    wait_for("halved beat jump +0.5 beat", &|s| (s.decks[0].position - 10.25).abs() < 0.03);

    // Key Shift +1 (Parameter1Right 99 49).
    Script::new().at(0.0, &[0x99, 0x49, 0x7F]).play(&mut az, true, |_| {});
    wait_for("key shift +1", &|s| (s.decks[0].key_shift - 1.0).abs() < 0.01);

    // LOAD double-click on paused deck 2 doubles from loaded deck 1.
    let _ = e.take_controller_events();
    Script::new()
        .at(0.0, &[0x91, 0x51, 0x7F])
        .at(0.1, &[0x91, 0x51, 0x7F])
        .play(&mut az, true, |_| {});
    wait_for("double-click load doubles deck 2", &|s| s.decks[1].path.as_deref() == Some("t0"));
}
