//! [ctlview] The controls a DJ's hands are on (jog wheels, channel faders, crossfader) work on every DDJ whose map comes
//! from rekordbox's files, by simulated MIDI into a real core. The same check for each unit; skipped without rekordbox.

mod common;
use common::*;
use perform_engine::command::{Command, JogMode};
use perform_engine::controller::map::ControllerMap;
use perform_engine::controller::rekordbox::{import_csv, import_file, list, DEFAULT_DIR};
use perform_engine::controller::runner::Runner;
use perform_engine::core::{Core, CoreHandle};
use perform_engine::fx::FxKind;
use perform_engine::xdjaz_map::CtlEvent;
use std::collections::HashSet;
use std::path::Path;

struct Rig {
    core: Core,
    h: CoreHandle,
    r: Runner,
}

impl Rig {
    fn new(map: ControllerMap) -> Rig {
        let (mut core, mut h) = core();
        for d in 0..4 {
            load(&mut h, d, clicks(120.0, 0.0, 20.0), Some(120.0));
        }
        render(&mut core, 256);
        Rig { core, h, r: Runner::with_map(map) }
    }
    fn midi(&mut self, bytes: &[u8]) -> Vec<Command> {
        let s = self.h.snapshot();
        let cmds = self.r.feed(bytes, &s);
        for c in &cmds {
            self.h.command(*c).unwrap();
        }
        render(&mut self.core, secs(0.02));
        cmds
    }
}

/// Jog, channel faders and crossfader of one DDJ, on each of its decks. Returns what doesn't work.
fn hands(map: ControllerMap) -> Vec<String> {
    let mut bad = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            bad.push(what);
        }
    };
    let decks = map.decks;
    let mut rig = Rig::new(map);
    // The faders start at the top and in the middle, as Summit does, then move.
    for d in 0..decks {
        let i = d as usize;
        for v in [127u8, 96, 64] {
            rig.midi(&[0xB0 | d, 0x13, v, 0xB0 | d, 0x33, 0]);
        }
        let v = rig.h.snapshot().decks[i].volume;
        check((v - 0.5).abs() < 0.02, format!("fader {}: volume {v}", d + 1));

        // A hand on the platter and a turn: scratch, forwards and back.
        rig.midi(&[0x90 | d, 0x36, 0x7F]);
        let at = rig.h.snapshot().decks[i].position;
        let c = rig.midi(&[0xB0 | d, 0x22, 0x40 + 20]);
        check(matches!(c[..], [Command::Jog { deck, mode: JogMode::Scratch, delta }] if deck == d && delta > 0.0), format!("scratch {}: {c:?}", d + 1));
        for _ in 0..10 {
            rig.midi(&[0xB0 | d, 0x22, 0x40 + 20]);
        }
        let on = rig.h.snapshot().decks[i].position;
        check(on > at + 0.05, format!("scratch {} moves the track: {at} -> {on}", d + 1));
        for _ in 0..5 {
            rig.midi(&[0xB0 | d, 0x22, 0x40 - 20]);
        }
        let back = rig.h.snapshot().decks[i].position;
        check(back < on, format!("scratch {} back: {on} -> {back}", d + 1));
        rig.midi(&[0x90 | d, 0x36, 0x00]);
        // The side of the wheel bends.
        let c = rig.midi(&[0xB0 | d, 0x21, 0x42]);
        check(matches!(c[..], [Command::Jog { deck, mode: JogMode::Nudge, .. }] if deck == d), format!("bend {}: {c:?}", d + 1));
    }
    for v in [64u8, 100, 127] {
        rig.midi(&[0xB6, 0x1F, v, 0xB6, 0x3F, 127]);
    }
    let x = rig.h.snapshot().crossfader;
    check(x > 0.98, format!("crossfader {x}"));
    bad
}

fn unit(name: &str) -> Option<ControllerMap> {
    let path = Path::new(DEFAULT_DIR).join(format!("{name}.midi.csv"));
    if !path.exists() {
        eprintln!("rekordbox's {name} map not installed: skipped");
        return None;
    }
    Some(import_file(&path).unwrap().map)
}

#[test]
fn ddj_flx10_jogs_and_faders() {
    if let Some(m) = unit("DDJ-FLX10") {
        assert_eq!(m.decks, 4);
        assert_eq!(hands(m), Vec::<String>::new());
    }
}

#[test]
fn ddj_flx4_jogs_and_faders() {
    if let Some(m) = unit("DDJ-FLX4") {
        assert_eq!(m.decks, 2);
        assert_eq!(hands(m), Vec::<String>::new());
    }
}

/// Every bundled file: a unit with its jogs, faders or crossfader commented out gets them, and nothing is bound twice.
#[test]
fn no_unit_lacks_its_jogs_and_no_message_is_bound_twice() {
    let Ok(files) = list(None) else {
        eprintln!("rekordbox not installed at {DEFAULT_DIR}: skipped");
        return;
    };
    let mut bad = Vec::new();
    for f in &files {
        let text = String::from_utf8_lossy(&std::fs::read(&f.path).unwrap()).into_owned();
        let m = import_file(Path::new(&f.path)).unwrap().map;
        for (row, action) in [("#JogScratch,", "deck.jog"), ("#JogTouch,", "deck.jog_touch"), ("#ChannelFader,", "deck.volume"), ("#CrossFader,", "crossfader")] {
            if text.lines().any(|l| l.starts_with(row)) && !m.inputs.iter().any(|b| b.action == action) {
                bad.push(format!("{}: no {action}", f.name));
            }
        }
        let mut used = HashSet::new();
        for b in &m.inputs {
            for k in std::iter::once(&b.midi).chain(&b.lsb) {
                if !used.insert(k.clone()) {
                    bad.push(format!("{}: {k} bound twice ({})", f.name, b.label));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Made-up file: known control rows count although commented out, an ordinary row keeps its message, other '#' rows
/// stay comments.
#[test]
fn only_known_commented_rows_count() {
    let csv = "@file,1,TEST
#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment
#JogScratch,JogScratch,JogRotate,B022,0,1,,,,,,,,RO,Scratch
#JogPitchBend,JogPitchBend,JogRotate,B022,0,1,,,,,,,,RO,Bend
#CrossFader,CrossFader,KnobSliderHiRes,B61F,,,,,,,,,,Fast,Crossfader
#PlayPause,PlayPause,Button,900B,0,1,,,,,,,,Fast,Play
#CrossFaderReverseSetting,CrossFaderReverseSetting,Button,B61E,,,,,,,,,,Fast,
Cue,Cue,Button,B61F,,,,,,,,,,Fast,
Cue,Cue,Button,900C,0,1,,,,,,,,Fast,
";
    let r = import_csv(&csv.replace("Cue,Cue,Button,B61F", "MasterLevel,MasterLevel,KnobSlider,B61F"), "TEST.midi.csv");
    let got: Vec<_> = r.map.inputs.iter().map(|b| (b.midi.as_str(), b.action.as_str())).collect();
    assert!(got.contains(&("B0 22", "deck.jog")) && got.contains(&("B1 22", "deck.jog")), "{got:?}");
    assert_eq!(got.iter().filter(|g| g.0 == "B0 22").count(), 1, "{got:?}");
    assert_eq!(got.iter().find(|g| g.0 == "B6 1F").unwrap().1, "master_volume", "the ordinary row keeps it");
    assert!(!got.iter().any(|g| g.1 == "deck.play_toggle" || g.1 == "crossfader"), "{got:?}");
}

// ---------------------------------------------------------------- the buttons next to them

/// The same check for each unit: load, beat FX, loop, memory cues, sync, tempo range, pads; then what only one has.
fn buttons(map: ControllerMap, flx10: bool) {
    let mut rig = Rig::new(map);
    rig.h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut rig.core, secs(1.0));
    let press = |r: &mut Rig, st: u8, n: u8| {
        let c = r.midi(&[st, n, 0x7F]);
        r.midi(&[st, n, 0]);
        c
    };
    // LOAD asks the app once per press.
    rig.r.take_events();
    press(&mut rig, 0x96, 0x46);
    press(&mut rig, 0x96, 0x47);
    let ev = rig.r.take_events();
    assert!(matches!(ev[..], [CtlEvent::Load { deck: 0 }, CtlEvent::Load { deck: 1 }]), "{ev:?}");

    // LOAD twice: the other deck's track at the same place (asked of the app). Not on a deck that plays.
    press(&mut rig, 0x96, 0x47);
    let ev = rig.r.take_events();
    assert!(matches!(ev[..], [CtlEvent::InstantDouble { deck: 1, from: 0 }]), "{ev:?}");
    press(&mut rig, 0x96, 0x46);
    press(&mut rig, 0x96, 0x46);
    let ev = rig.r.take_events();
    assert!(matches!(ev[..], [CtlEvent::Load { deck: 0 }, CtlEvent::Load { deck: 0 }]), "{ev:?}");

    // LOOP: nothing is sent for the light until a loop runs; then the unit's buttons send 1/2 and 2X.
    let says = |r: &mut Rig, force: bool| {
        let s = r.h.snapshot();
        let l = r.r.led_updates(&s, force);
        l.chunks(3).filter(|m| m[0] == 0x9F && m[1] == 0x04).map(|m| m[2]).collect::<Vec<_>>()
    };
    assert!(says(&mut rig, true).is_empty(), "no loop: nothing is sent, not even off");
    rig.h.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    render(&mut rig.core, secs(0.05));
    assert_eq!(says(&mut rig, false), vec![0x7F]);
    assert!(says(&mut rig, false).is_empty(), "sent once");
    press(&mut rig, 0x90, 0x12);
    assert_eq!(rig.h.snapshot().decks[0].loop_beats, 2.0, "1/2");
    press(&mut rig, 0x90, 0x13);
    press(&mut rig, 0x90, 0x13);
    assert_eq!(rig.h.snapshot().decks[0].loop_beats, 8.0, "2X");
    rig.h.command(Command::Loop { deck: 0, beats: 0.0 }).unwrap();
    render(&mut rig.core, secs(0.05));
    assert_eq!(says(&mut rig, false), vec![0], "cleared after the loop");
    assert!(says(&mut rig, true).is_empty(), "and then quiet");
    assert!(rig.r.goodbye().windows(3).any(|w| w == [0x9F, 0x04, 0x00]), "cleared on leaving");

    // Memory cues: store, delete, call.
    let memory = |r: &mut Rig| r.h.snapshot().decks[0].memory.iter().filter(|m| !m.is_nan()).count();
    let had = memory(&mut rig);
    press(&mut rig, 0x90, 0x3D);
    assert_eq!(memory(&mut rig), had + 1, "stored");
    let c = press(&mut rig, 0x90, 0x51);
    assert!(matches!(c[..], [Command::CallCue { deck: 0, direction: -1 }]), "{c:?}");
    let c = press(&mut rig, 0x90, 0x53);
    assert!(matches!(c[..], [Command::CallCue { deck: 0, direction: 1 }]), "{c:?}");
    let c = press(&mut rig, 0x90, 0x3E);
    assert!(matches!(c[..], [Command::MemoryCue { deck: 0, .. }]), "{c:?}");

    // The tempo range goes round.
    let before = rig.h.snapshot().decks[0].pitch_range;
    press(&mut rig, 0x90, 0x60);
    assert_ne!(rig.h.snapshot().decks[0].pitch_range, before);
    // PAD FX while held; stems pad 1 = vocals; key shift pad.
    rig.midi(&[0x97, 0x10, 0x7F]);
    assert!(rig.h.snapshot().fx[2].on, "pad FX held");
    rig.midi(&[0x97, 0x10, 0]);
    assert!(!rig.h.snapshot().fx[2].on, "and let go");
    let c = press(&mut rig, 0x97, 0x40);
    assert!(matches!(c[..], [Command::StemPart { deck: 0, part: 1, .. }]), "{c:?}");
    let c = press(&mut rig, 0x97, 0x70);
    assert!(matches!(c[..], [Command::KeyShift { deck: 0, .. }]), "{c:?}");

    // Beat FX: beats, tap (from the second one) and back to the track's tempo.
    let beats = rig.h.snapshot().fx[0].beats;
    press(&mut rig, 0x94, 0x4B);
    assert!(rig.h.snapshot().fx[0].beats > beats);
    press(&mut rig, 0x94, 0x4A);
    assert_eq!(rig.h.snapshot().fx[0].beats, beats);
    press(&mut rig, 0x94, 0x6B);
    let c = press(&mut rig, 0x94, 0x6B);
    assert!(matches!(c[..], [Command::FxTempo { bpm }] if bpm > 0.0), "{c:?}");
    let c = press(&mut rig, 0x94, 0x66);
    assert!(matches!(c[..], [Command::FxTempo { bpm }] if bpm == 0.0), "{c:?}");

    if flx10 {
        press(&mut rig, 0x90, 0x40);
        assert!(rig.h.snapshot().decks[0].slip);
        press(&mut rig, 0x90, 0x40);
        assert!(!rig.h.snapshot().decks[0].slip);
        // CALL stopped the deck: on again.
        rig.h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut rig.core, secs(1.0));
        // SLIP REVERSE held: backwards, then on from where the track would have been, slip off again.
        let at = rig.h.snapshot().decks[0].position;
        rig.midi(&[0x90, 0x15, 0x7F]);
        render(&mut rig.core, secs(0.5));
        let s = rig.h.snapshot().decks[0];
        assert!(s.reverse && s.position < at, "{} from {at}", s.position);
        rig.midi(&[0x90, 0x15, 0]);
        render(&mut rig.core, secs(0.2));
        let s = rig.h.snapshot().decks[0];
        assert!(!s.reverse && !s.slip && (s.position - at - 0.74).abs() < 0.1, "{} from {at}", s.position);
        // Tempo reset, crossfader sides.
        rig.h.command(Command::Pitch { deck: 0, value: 0.03 }).unwrap();
        press(&mut rig, 0x90, 0x41);
        assert_eq!(rig.h.snapshot().decks[0].pitch, 0.0);
        let mut side = |n: u8| {
            press(&mut rig, 0x90, n);
            rig.h.snapshot().decks[0].xf_assign
        };
        let (a, thru, b) = (side(0x16), side(0x1D), side(0x18));
        assert!(a != thru && thru != b && a != b, "{a} {thru} {b}");
        // LOW CUT ECHO is Echo without the lows, and the next effect has them again.
        let c = press(&mut rig, 0x94, 0x20);
        assert!(matches!(c[..], [Command::FxSelect { unit: 0, kind: FxKind::Echo }, Command::FxBands { unit: 0, bands: 6 }]), "{c:?}");
        let c = press(&mut rig, 0x94, 0x24);
        assert!(matches!(c[..], [Command::FxSelect { unit: 0, kind: FxKind::Reverb }, Command::FxBands { unit: 0, bands: 7 }]), "{c:?}");
        // PART ISO: the EQ knob's middle is the whole part, all the way down none of it.
        let c = rig.midi(&[0xB0, 0x0C, 0, 0xB0, 0x2C, 0]);
        assert!(c.iter().any(|c| matches!(c, Command::Stem { deck: 0, stem: 0, level: Some(l), .. } if *l == 0.0)), "{c:?}");
    } else {
        // CH SELECT 1: FX1 on deck 1; 2: FX2 on deck 2, never the master. The one select button goes round.
        press(&mut rig, 0x94, 0x47);
        press(&mut rig, 0x95, 0x47);
        let s = rig.h.snapshot();
        assert!(s.fx[0].on && s.fx[0].channel == 0 && s.fx[1].on && s.fx[1].channel == 1, "{:?}", s.fx);
        rig.h.command(Command::FxChannel { unit: 1, channel: perform_engine::fx::MASTER }).unwrap();
        press(&mut rig, 0x95, 0x11);
        assert_eq!(rig.h.snapshot().fx[1].channel, 1, "the switch itself");
        let k = s.fx[0].kind;
        press(&mut rig, 0x94, 0x63);
        assert_ne!(rig.h.snapshot().fx[0].kind, k);
        press(&mut rig, 0x94, 0x64);
        assert_eq!(rig.h.snapshot().fx[0].kind, k, "SHIFT: back");
    }
}

#[test]
fn ddj_flx10_buttons() {
    if let Some(m) = unit("DDJ-FLX10") {
        buttons(m, true);
    }
}

#[test]
fn ddj_flx4_buttons() {
    if let Some(m) = unit("DDJ-FLX4") {
        buttons(m, false);
    }
}

// ---------------------------------------------------------------- taking over, and the size of a turn

/// In the app: a fader nobody hears takes over at once; one that is heard waits, and the app is told where it stands.
#[test]
fn a_fader_waits_only_where_it_is_heard() {
    let Some(m) = unit("DDJ-FLX10") else { return };
    let mut rig = Rig::new(m);
    rig.r.live = true;
    rig.r.connected(false);
    // Deck 2 stands still: its fader is where the hand is at once.
    rig.midi(&[0xB1, 0x13, 40, 0xB1, 0x33, 0]);
    assert!((rig.h.snapshot().decks[1].volume - 40.0 / 128.0).abs() < 0.01);
    assert!(rig.r.take_events().is_empty());
    // Deck 1 plays at full volume; the fader stands at a third.
    rig.h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut rig.core, secs(0.2));
    for v in [40u8, 60, 80] {
        assert!(rig.midi(&[0xB0, 0x13, v, 0xB0, 0x33, 0]).is_empty(), "no jump at {v}");
    }
    let ev = rig.r.take_events();
    let CtlEvent::Pickup { control, deck: 0, hardware: Some(h), value } = &ev[..][0] else { panic!("{ev:?}") };
    assert!(ev.len() == 1 && control == "deck.volume" && (h - 80.0 / 128.0).abs() < 0.01 && *value == 1.0, "{ev:?}");
    rig.midi(&[0xB0, 0x13, 127, 0xB0, 0x33, 127]);
    let ev = rig.r.take_events();
    assert!(matches!(ev[..], [CtlEvent::Pickup { hardware: None, .. }]), "{ev:?}");
    rig.midi(&[0xB0, 0x13, 64, 0xB0, 0x33, 0]);
    assert!((rig.h.snapshot().decks[0].volume - 0.5).abs() < 0.01, "and follows");
    // Crossfaded away: not heard, so the fader needs no pickup even after the screen moved it.
    rig.h.command(Command::Crossfader { value: 1.0 }).unwrap();
    render(&mut rig.core, secs(0.1));
    let c = Command::Volume { deck: 0, value: 1.0 };
    rig.r.note_external(&c);
    rig.h.command(c).unwrap();
    render(&mut rig.core, secs(0.1));
    rig.midi(&[0xB0, 0x13, 20, 0xB0, 0x33, 0]);
    assert!(rig.h.snapshot().decks[0].volume < 0.2);
}

/// One turn of the wheel is counted without touching the track, and sets the size of a turn.
#[test]
fn one_turn_sets_the_jog() {
    let Some(m) = unit("DDJ-FLX10") else { return };
    let mut rig = Rig::new(m);
    rig.r.measure_jog(true);
    rig.midi(&[0x90, 0x36, 0x7F]);
    for _ in 0..150 {
        assert!(rig.midi(&[0xB0, 0x22, 0x40 + 10]).is_empty());
    }
    rig.midi(&[0x90, 0x36, 0]);
    assert_eq!(rig.r.jog_measured(), Some(1500.0));
    assert_eq!(rig.r.measure_jog(false), Some(1500.0));
    let turn = |r: &mut Rig| {
        let c = r.midi(&[0xB0, 0x22, 0x41]);
        let [Command::Jog { delta, .. }] = c[..] else { panic!("{c:?}") };
        delta
    };
    let before = turn(&mut rig);
    let default_ticks = rig.r.map().options.jog_ticks_per_rev;
    assert_eq!(default_ticks, 2048.0);
    rig.r.set_jog_ticks(1500.0);
    assert!((turn(&mut rig) / before - default_ticks / 1500.0).abs() < 1e-9);
}

/// The unit's own level knobs: followed, unless the user leaves them to the unit.
#[test]
fn flx4_level_knobs_can_be_left_to_the_unit() {
    let Some(m) = unit("DDJ-FLX4") else { return };
    let mut rig = Rig::new(m);
    assert!(!rig.midi(&[0xB6, 0x08, 0x20, 0xB6, 0x28, 0]).is_empty());
    rig.r.leave_levels = true;
    assert!(rig.midi(&[0xB6, 0x08, 0x40, 0xB6, 0x28, 0, 0xB6, 0x0D, 0x40, 0xB6, 0x2D, 0]).is_empty());
}

// ---------------------------------------------------------------- [build] the colour knobs' other job

fn deck_playing(m: ControllerMap) -> Rig {
    let mut rig = Rig::new(m);
    rig.r.live = true;
    rig.h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut rig.core, secs(1.0));
    rig
}

#[test]
fn ddj_flx10_builds() {
    use perform_engine::fx::{BuildKind, ColourKind};
    let Some(m) = unit("DDJ-FLX10") else { return };
    let mut rig = deck_playing(m);
    let press = |r: &mut Rig, st: u8, n: u8| { let c = r.midi(&[st, n, 0x7F]); r.midi(&[st, n, 0]); c };
    let knob = |r: &mut Rig, v: u8| r.midi(&[0xB6, 0x17, v, 0xB6, 0x37, 0]);
    let light = |r: &mut Rig, n: u8| {
        let s = r.h.snapshot();
        r.r.led_updates(&s, true).chunks(3).find(|m| m[0] == 0x96 && m[1] == n).map(|m| m[2] > 0)
    };
    press(&mut rig, 0x96, 0x00);
    assert!(rig.h.snapshot().colour.kind == ColourKind::Space && light(&mut rig, 0) == Some(true));
    // SHIFT + each colour button: its flavor, and its light.
    for (n, kind) in [(0x08u8, BuildKind::Lift), (0x09, BuildKind::Echo), (0x0B, BuildKind::Roll), (0x0A, BuildKind::Pump)] {
        press(&mut rig, 0x96, n);
        let b = rig.h.snapshot().build;
        assert!(b.knobs && b.kind == kind, "{b:?}");
        assert_eq!((0..4).filter(|&i| light(&mut rig, i) == Some(true)).collect::<Vec<_>>(), vec![n - 8]);
    }
    // The knob builds; the colour effect stays out of it.
    knob(&mut rig, 64);
    knob(&mut rig, 90);
    knob(&mut rig, 110);
    render(&mut rig.core, secs(0.3));
    let s = rig.h.snapshot();
    assert!(s.build.value[0] > 0.8 && s.build.active[0] && s.build.value[1] == 0.5 && s.colour.value[0] == 0.5, "{:?}", s.build);
    // SHIFT + BEAT FX ON: on the beat, and the knob does nothing until it has been home.
    let c = press(&mut rig, 0x94, 0x43);
    assert!(matches!(c[..], [Command::BuildRelease { deck: 0 }]), "{c:?}");
    render(&mut rig.core, secs(0.8));
    let s = rig.h.snapshot();
    assert!(s.build.amount[0] == 0.0 && s.build.spent[0], "{:?}", s.build);
    assert!(press(&mut rig, 0x94, 0x43).is_empty(), "nothing left to let go");
    // Built again, then the colour button alone: colour again, the build lets go, and the turned knob moves nothing.
    knob(&mut rig, 64);
    knob(&mut rig, 100);
    render(&mut rig.core, secs(0.2));
    assert!(rig.h.snapshot().build.amount[0] > 0.3);
    press(&mut rig, 0x96, 0x00);
    let s = rig.h.snapshot();
    assert!(!s.build.knobs && s.build.value[0] == 0.5 && s.colour.kind == ColourKind::Space, "{:?}", s.build);
    knob(&mut rig, 105);
    assert_eq!(rig.h.snapshot().colour.value[0], 0.5, "waits for the knob to pass the middle");
    knob(&mut rig, 60);
    assert!((rig.h.snapshot().colour.value[0] - 60.0 / 128.0).abs() < 0.01);
}

#[test]
fn ddj_flx4_builds() {
    use perform_engine::fx::BuildKind;
    let Some(m) = unit("DDJ-FLX4") else { return };
    let mut rig = deck_playing(m);
    let press = |r: &mut Rig, st: u8, n: u8| { let c = r.midi(&[st, n, 0x7F]); r.midi(&[st, n, 0]); c };
    let knob = |r: &mut Rig, v: u8| r.midi(&[0xB6, 0x17, v, 0xB6, 0x37, 0]);
    knob(&mut rig, 64);
    knob(&mut rig, 80);
    assert!((rig.h.snapshot().decks[0].filter - 80.0 / 128.0).abs() < 0.01, "the filter, as ever");
    knob(&mut rig, 64);
    press(&mut rig, 0x96, 0x00);
    let k = rig.h.snapshot().build.kind;
    press(&mut rig, 0x96, 0x08);
    let b = rig.h.snapshot().build;
    assert!(b.knobs && k == BuildKind::Lift && b.kind == BuildKind::Echo, "{b:?}");
    let light = { let s = rig.h.snapshot(); rig.r.led_updates(&s, true).chunks(3).find(|m| m[0] == 0x96 && m[1] == 0).map(|m| m[2] > 0) };
    assert_eq!(light, Some(true));
    knob(&mut rig, 64);
    knob(&mut rig, 20);
    render(&mut rig.core, secs(0.3));
    let s = rig.h.snapshot();
    assert!(s.build.active[0] && s.build.value[0] < 0.2 && (s.decks[0].filter - 0.5).abs() < 0.01, "{:?}", s.build);
    let c = press(&mut rig, 0x95, 0x43);
    assert!(matches!(c[..], [Command::BuildRelease { deck: 0 }]), "{c:?}");
    // Off again: the filter waits for its knob.
    press(&mut rig, 0x96, 0x00);
    assert!(!rig.h.snapshot().build.knobs);
    knob(&mut rig, 25);
    assert!((rig.h.snapshot().decks[0].filter - 0.5).abs() < 0.01);
}

/// Build is one channel's own: nothing on the crossfader, on any unit.
#[test]
fn build_is_never_on_the_crossfader() {
    for n in ["DDJ-FLX10", "DDJ-FLX4"] {
        let Some(m) = unit(n) else { continue };
        for b in m.inputs.iter().filter(|b| b.action.starts_with("build.") || b.params.get("build").is_some()) {
            assert!(b.action.starts_with("build.") || b.label.starts_with("CFXParameterCH"), "{n}: {b:?}");
        }
    }
}

/// What each unit reaches, for the feature map: `cargo test … -- --ignored --nocapture reach`.
#[test]
#[ignore]
fn print_reach() {
    for u in ["DDJ-FLX10", "DDJ-FLX4"] {
        let Some(m) = unit(u) else { continue };
        let r = import_file(&Path::new(DEFAULT_DIR).join(format!("{u}.midi.csv"))).unwrap();
        for x in &r.map.unmapped { println!("UNMAPPED|{u}|{}|{}|{}", x.function, x.midi, x.reason); }
        for b in m.inputs.iter().filter(|b| b.deck.unwrap_or(0) == 0) {
            println!("{u}|{}|{}|{:?}|{}|{}|{}", b.midi, b.action, b.layer, b.params, b.label, b.note.clone().unwrap_or_default());
        }
    }
}

/// The unit's pad mode reaches the app from its mode buttons, or from the first pad hit; its button then lights.
#[test]
fn pad_modes_are_followed() {
    for u in ["DDJ-FLX10", "DDJ-FLX4"] {
        let Some(m) = unit(u) else { continue };
        let mut rig = Rig::new(m);
        let modes = |r: &mut Runner| -> Vec<(u8, String)> {
            r.take_events().into_iter().filter_map(|e| if let CtlEvent::PadMode { deck, mode } = e { Some((deck, mode)) } else { None }).collect()
        };
        let lit = |rig: &mut Rig, note: u8| {
            let s = rig.h.snapshot();
            rig.r.leds(&s).into_iter().find(|l| (l.0, l.1) == (0x91, note)).map(|l| l.2 > 0)
        };
        assert_eq!(lit(&mut rig, 0x1B), None, "{u}: not known yet, so its lights are left alone");
        for (note, mode) in [(0x1E, "pad_fx1"), (0x20, "beat_jump"), (0x22, "sampler"), (0x69, "stems"), (0x6B, "pad_fx2"), (0x6D, "beat_loop"), (0x6F, "key_shift"), (0x1B, "hot_cue")] {
            assert!(rig.midi(&[0x91, note, 0x7F, 0x91, note, 0]).is_empty(), "{u} {mode}: the button itself plays nothing");
            assert_eq!(modes(&mut rig.r), [(1, mode.to_string())], "{u}");
            assert_eq!(lit(&mut rig, note), Some(true), "{u} {mode}");
        }
        assert_eq!(lit(&mut rig, 0x1E), Some(false), "{u}");
        // Chosen before Summit was opened: the first pad says it, once.
        rig.midi(&[0x97, 0x20, 0x7F, 0x97, 0x20, 0, 0x97, 0x21, 0x7F]);
        assert_eq!(modes(&mut rig.r), [(0, "beat_jump".to_string())], "{u}");
    }
}

/// ENIGMA JET "continues to rise or fall" (the manual): the endless phaser; FLANGER stays a flanger.
#[test]
fn enigma_jet_is_the_endless_phaser() {
    let Some(m) = unit("DDJ-FLX10") else { return };
    let kinds: Vec<_> = m.inputs.iter().filter(|b| b.action == "fx.select").filter_map(|b| b.params["kind"].as_str()).collect();
    assert!(kinds.contains(&"endless_phaser") && kinds.contains(&"flanger"), "{kinds:?}");
}
