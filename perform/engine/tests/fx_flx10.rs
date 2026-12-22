//! [fx] Pioneer DDJ-FLX10 FX section, colour FX, pad FX and stem buttons, with simulated MIDI
//! (no device): the rekordbox CSV importer's map (rekordbox's own file, read-only from its app
//! bundle; skipped when rekordbox isn't installed) drives a real core, and the snapshot shows the
//! result. LEDs are checked as bytes only; the unit itself is in perform/HARDWARE_TODO.md.
mod common;
use std::path::Path;
use std::sync::Arc;

use common::*;
use perform_engine::controller::rekordbox::{import_csv, import_file, DEFAULT_DIR};
use perform_engine::controller::Runner;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{ColourKind, FxKind, MASTER};
use perform_engine::stems::StemSet;
use perform_engine::Command;

/// A made-up controller in rekordbox's CSV format using rekordbox's function names (not
/// AlphaTheta's file): checks the importer without rekordbox installed.
const CSV: &str = "@file,1,TEST-FX,,,,,,,,,,,,
#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment
FX1BeatDown,FX1BeatDown,Button,944A,,,,,944A,,,,,,beat down
FX1BeatUp,FX1BeatUp,Button,944B,,,,,944B,,,,,,beat up
FX1-1Select.ECHO,ECHO,Button,9421,,,,,,,,,,,FX select
FX1-1Select.ROLL,ROLL,Button,942B,,,,,,,,,,,FX select
FX1Assign.CH2,,Button,9411,,,,,,,,,,,assign
FX1Assign.MASTER,,Button,9414,,,,,,,,,,,assign
FX1Assign.MIC,,Button,9415,,,,,,,,,,,assign
FX1-1,FX1-1,KnobSliderHiRes,B402,,,,,,,,,,,depth
FX1-1On,FX1-1On,Button,9447,,,,,9447,,,,,,on
FXPartSelectVocal,FXPartSelectVocal,Button,961B,,,,,961B,,,,,,part
FXPartSelectInst,FXPartSelectInst,Button,961D,,,,,961D,,,,,,part
CFX1On,CFX1On,Button,9600,,,,,9600,,,,,RO;Fast,CFX SPACE On/Off
CFX6On,CFX6On,Button,9605,,,,,9605,,,,,RO;Fast,CFX FILTER On/Off
CFXParameterCH1,CFXParameterCH1,KnobSliderHiRes,B617,,,,,,,,,,Fast,CH1 CFX Depth
ActivePartButtonVocal,ActivePartVocal,Button,900E,0,1,2,3,900E,0,1,2,3,,vocal
PAD1_PadMode2,PAD1_PadMode2,Pad,9010,7,9,11,13,9010,7,9,11,13,Fast,pad fx1
PAD6_PadMode5,PAD6_PadMode5,Pad,9045,7,9,11,13,9045,7,9,11,13,Fast,stems pad
";

fn snapz() -> perform_engine::state::Snapshot {
    let mut s = perform_engine::state::Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.volume = 1.0;
        d.eq = [0.5; 3];
        d.filter = 0.5;
    }
    s
}

#[test]
fn importer_maps_rekordbox_fx_functions() {
    let r = import_csv(CSV, "TEST-FX.midi.csv");
    let m = &r.map;
    m.validate().unwrap();
    let find = |midi: &str| m.inputs.iter().find(|b| b.midi == midi).map(|b| (b.action.clone(), b.params.clone()));
    assert_eq!(find("94 4A").unwrap().0, "fx.beat_down");
    assert_eq!(find("94 21").unwrap(), ("fx.select".into(), serde_json::json!({"unit": 0, "kind": "echo"})));
    assert_eq!(find("94 11").unwrap(), ("fx.channel".into(), serde_json::json!({"unit": 0, "channel": 1})));
    assert_eq!(find("94 14").unwrap().1["channel"], MASTER as u64);
    assert!(find("94 15").is_none(), "MIC has no Summit channel");
    let depth = m.inputs.iter().find(|b| b.action == "fx.depth").unwrap();
    assert_eq!(depth.lsb.as_deref(), Some("B4 22"));
    assert_eq!(find("96 1D").unwrap().1["part"], 12, "INST = bass + inst");
    assert_eq!(find("96 00").unwrap().1["kind"], "space");
    // With colour type buttons the CFX knob is colour FX.
    assert_eq!(find("B6 17").unwrap().0, "colour.param");
    assert_eq!(find("90 0E").unwrap().0, "deck.stem_toggle");
    assert_eq!(find("97 10").unwrap(), ("fx.pad".into(), serde_json::json!({"kind": "echo", "beats": 0.25})));
    assert_eq!(find("97 45").unwrap().1, serde_json::json!({"kind": "roll", "beats": 0.25, "part": 2}));
    assert!(m.outputs.iter().any(|l| l.midi == "94 47" && l.state == "fx.on"));
    assert!(m.outputs.iter().any(|l| l.midi == "96 00" && l.state == "colour.kind"));
}

struct Rig {
    core: Core,
    h: CoreHandle,
    r: Runner,
}

impl Rig {
    fn new(map: perform_engine::controller::map::ControllerMap) -> Rig {
        let (mut core, mut h) = core();
        unity_mixer(&mut h);
        let (mix, stems) = synth();
        load(&mut h, 0, mix.clone(), Some(124.0));
        load(&mut h, 1, mix, Some(124.0));
        render(&mut core, 256);
        let set = Arc::new(StemSet::from_f32([&stems[0], &stems[1], &stems[2]], SR, "t"));
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut core, secs(0.1));
        Rig { core, h, r: Runner::with_map(map) }
    }
    /// Feed MIDI, run the commands, render a little.
    fn midi(&mut self, bytes: &[u8]) -> Vec<Command> {
        let s = self.h.snapshot();
        let cmds = self.r.feed(bytes, &s);
        for c in &cmds {
            self.h.command(*c).unwrap();
        }
        render(&mut self.core, secs(0.05));
        cmds
    }
    fn snap(&mut self) -> perform_engine::state::Snapshot {
        self.h.snapshot()
    }
}

fn synth() -> (Vec<f32>, [Vec<f32>; 3]) {
    let n = secs(12.0);
    let tone = |f: f64, a: f32| -> Vec<f32> {
        (0..2 * n).map(|i| a * (2.0 * std::f64::consts::PI * f * (i / 2) as f64 / SR as f64).sin() as f32).collect()
    };
    let (v, b) = (tone(440.0, 0.1), tone(55.0, 0.1));
    let d: Vec<f32> = clicks(124.0, 0.0, 12.0).iter().map(|x| 0.2 * x).collect();
    let mix = (0..2 * n).map(|i| v[i] + d[i] + b[i]).collect();
    (mix, [v, d, b])
}

#[test]
fn flx10_fx_section_drives_the_engine() {
    let path = Path::new(DEFAULT_DIR).join("DDJ-FLX10.midi.csv");
    if !path.exists() {
        eprintln!("rekordbox's DDJ-FLX10 map not at {}: skipped", path.display());
        return;
    }
    let imp = import_file(&path).unwrap();
    let mut rig = Rig::new(imp.map.clone());
    // FX select (ROLL), channel select CH1, beat ▶ twice, level/depth (14-bit), ON.
    rig.midi(&[0x94, 0x2B, 0x7F]);
    rig.midi(&[0x94, 0x10, 0x7F]);
    rig.midi(&[0x94, 0x4B, 0x7F, 0x94, 0x4B, 0x00, 0x94, 0x4B, 0x7F]);
    rig.midi(&[0xB4, 0x02, 0x60, 0xB4, 0x22, 0x00]);
    rig.midi(&[0x94, 0x47, 0x7F]);
    let s = rig.snap();
    let u = s.fx[0];
    assert_eq!((u.kind, u.channel, u.on), (FxKind::Roll, 0, true), "{u:?}");
    assert_eq!(u.beats, 0.75, "roll 1/4 → ▶ 1/2 → ▶ 3/4");
    assert!((u.depth - 0x60 as f64 * 128.0 / 16383.0).abs() < 1e-3, "{}", u.depth);
    // LED: FX ON lit.
    let leds = rig.r.led_updates(&s, true);
    assert!(leds.windows(3).any(|w| w == [0x94, 0x47, 0x7F]), "FX ON LED");
    // The DDJ's own state message turns it off.
    rig.midi(&[0x94, 0x46, 0x00]);
    assert!(!rig.snap().fx[0].on);
    // Part select: VOCAL, then INST (bass + inst) → stem FX on deck 1.
    rig.midi(&[0x96, 0x1B, 0x7F]);
    rig.midi(&[0x96, 0x1D, 0x7F]);
    assert_eq!(rig.snap().fx[0].part, 1 | 12);
    rig.midi(&[0x96, 0x1B, 0x7F]);
    assert_eq!(rig.snap().fx[0].part, 12);
    // Channel select MASTER.
    rig.midi(&[0x94, 0x14, 0x7F]);
    assert_eq!(rig.snap().fx[0].channel, MASTER);
    // Colour FX: D-ECHO button, CH1 knob right (14-bit), press D-ECHO again = off.
    rig.midi(&[0x96, 0x01, 0x7F]);
    assert_eq!(rig.snap().colour.kind, ColourKind::DubEcho);
    rig.midi(&[0xB6, 0x17, 0x70, 0xB6, 0x37, 0x00]);
    let s = rig.snap();
    assert!(s.colour.value[0] > 0.8 && s.colour.active[0], "{:?}", s.colour);
    rig.midi(&[0x96, 0x01, 0x7F]);
    assert_eq!(rig.snap().colour.kind, ColourKind::Off);
    // PAD FX1 mode, deck 1 pad 6 (roll 1/4) while held (pads on channel 7 = 0x97).
    let c = rig.midi(&[0x97, 0x15, 0x7F]);
    assert!(matches!(c[..], [Command::FxPad { unit: 2, deck: 0, kind: FxKind::Roll, down: true, .. }]), "{c:?}");
    assert!(rig.snap().fx[2].on);
    let s2 = rig.snap();
    let leds = rig.r.led_updates(&s2, false);
    assert!(leds.windows(3).any(|w| w == [0x97, 0x15, 0x7F]), "pad LED lit: {leds:02X?}");
    rig.midi(&[0x97, 0x15, 0x00]);
    assert!(!rig.snap().fx[2].on);
    // Stems pads (KEYBOARD mode): pad 6 = roll on the drums while held, pad 1 mutes vocals.
    rig.midi(&[0x97, 0x45, 0x7F]);
    let s = rig.snap();
    assert!(s.fx[2].on && s.fx[2].part == 2 && !s.fx[2].needs_stems, "{:?}", s.fx[2]);
    rig.midi(&[0x97, 0x45, 0x00]);
    rig.midi(&[0x97, 0x40, 0x7F]);
    assert!(!rig.snap().decks[0].stems.on[0], "vocals muted");
    // Stem button ACTIVE PART INST on deck 2: deck 2 has no stems → command runs, nothing to hear.
    let c = rig.midi(&[0x91, 0x0F, 0x7F]);
    assert!(matches!(c[..], [Command::StemPart { deck: 1, part: 12, .. }]), "{c:?}");
    // And on deck 1 the vocal button brings vocals back.
    rig.midi(&[0x90, 0x0E, 0x7F]);
    assert!(rig.snap().decks[0].stems.on[0]);
    println!(
        "DDJ-FLX10 map: {} inputs, {} LEDs, {} unmapped; fx bindings: {}",
        imp.mapped,
        imp.leds,
        imp.unmapped,
        imp.map.inputs.iter().filter(|b| b.action.starts_with("fx.") || b.action.starts_with("colour.") || b.action.starts_with("deck.stem")).count()
    );
}

#[test]
fn runner_fx_actions_without_a_file() {
    let mut r = Runner::with_map(import_csv(CSV, "TEST-FX.midi.csv").map);
    let s = snapz();
    assert_eq!(r.feed(&[0x94, 0x2B, 0x7F], &s), vec![Command::FxSelect { unit: 0, kind: FxKind::Roll }]);
    assert_eq!(r.feed(&[0x94, 0x47, 0x7F], &s), vec![Command::FxOn { unit: 0, on: true }]);
    assert!(r.feed(&[0x94, 0x47, 0x00], &s).is_empty(), "toggle ignores release");
    assert_eq!(r.feed(&[0x96, 0x05, 0x7F], &s), vec![Command::ColourSelect { kind: ColourKind::Off }], "filter is the default: lit → off");
}

#[test]
fn xdjaz_pad_fx_pads_are_momentary() {
    use perform_engine::xdjaz_map::AzMapper;
    let mut m = AzMapper::new();
    let s = snapz();
    // Deck 1, pad 2 in PAD FX1 (channel 5, note 0x13 + 0x04): echo 1/2 while held.
    let (c, _) = m.map(&[0x95, 0x17, 0x7F], &s);
    assert_eq!(c, vec![Command::FxPad { unit: 2, deck: 0, kind: FxKind::Echo, beats: 0.5, part: 0, down: true }]);
    let (c, _) = m.map(&[0x85, 0x17, 0x00], &s);
    assert!(matches!(c[..], [Command::FxPad { down: false, .. }]));
    // PAD FX2 second page, pad 5 (channel 9 = deck 1 pads 5-8, note 0x07) = slot 13: trans 1 beat.
    let (c, _) = m.map(&[0x99, 0x07, 0x7F], &s);
    assert_eq!(c, vec![Command::FxPad { unit: 2, deck: 0, kind: FxKind::Trans, beats: 1.0, part: 0, down: true }]);
}

/// TRIM on the hardware: wherever the knob stands, touching it never jumps the level.
#[test]
fn a_trim_knob_picks_the_level_up() {
    use perform_engine::controller::runner::trim_from_knob;
    let csv = "@file,1,TEST\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\nGain,Gain,KnobSliderHiRes,B004,0,1,2,3,,,,,,Fast,Gain\n";
    let map = import_csv(csv, "TEST.midi.csv").map;
    assert!(map.inputs.iter().any(|b| b.midi == "B0 04" && b.action == "deck.trim" && b.lsb.as_deref() == Some("B0 24")), "{:?}", map.inputs);
    let mut rig = Rig::new(map);
    let trim = |r: &mut Rig| r.snap().decks[0].trim_db;
    // The knob stands far to the right when it is first touched: nothing, until it passes the middle.
    for v in [120u8, 110, 90, 75] {
        assert!(rig.midi(&[0xB0, 0x04, v, 0xB0, 0x24, 0]).is_empty(), "at {v}");
        assert_eq!(trim(&mut rig), 0.0);
    }
    rig.midi(&[0xB0, 0x04, 62, 0xB0, 0x24, 0]);
    assert!((trim(&mut rig) + 0.4).abs() < 0.3, "{}", trim(&mut rig));
    rig.midi(&[0xB0, 0x04, 32, 0xB0, 0x24, 0]);
    let low = trim(&mut rig);
    assert!((low + 6.0).abs() < 0.2, "{low}");
    // Moved on the screen: the knob waits again.
    let c = Command::Trim { deck: 0, db: 3.0, knob: false };
    rig.r.note_external(&c);
    rig.h.command(c).unwrap();
    render(&mut rig.core, 256);
    assert!(rig.midi(&[0xB0, 0x04, 30, 0xB0, 0x24, 0]).is_empty());
    assert_eq!(trim(&mut rig), 3.0);
    assert_eq!((trim_from_knob(0.0), trim_from_knob(0.5), trim_from_knob(1.0)), (-12.0, 0.0, 12.0));
}
