//! [ctlview] The controls a DJ's hands are on (jog wheels, channel faders, crossfader) work on every DDJ whose map comes
//! from rekordbox's files, by simulated MIDI into a real core. The same check for each unit; skipped without rekordbox.

mod common;
use common::*;
use perform_engine::command::{Command, JogMode};
use perform_engine::controller::map::ControllerMap;
use perform_engine::controller::rekordbox::{import_csv, import_file, list, DEFAULT_DIR};
use perform_engine::controller::runner::Runner;
use perform_engine::core::{Core, CoreHandle};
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
