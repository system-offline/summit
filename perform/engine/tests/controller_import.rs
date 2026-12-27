//! rekordbox CSV importer, MIDI learn, and the generic runner features the DJControl map doesn't
//! use (Pioneer-style relative jogs, global 14-bit faders, 4-deck routing, shift layers, events).
use perform_engine::controller::map::{Binding, ControllerMap, Encoding, Layer};
use perform_engine::controller::rekordbox::{import_csv, list, DEFAULT_DIR};
use perform_engine::controller::{LearnTarget, Runner};
use perform_engine::state::Snapshot;
use perform_engine::xdjaz_map::CtlEvent;
use perform_engine::{Command, EqBand, HotcueAction, JogMode};
use serde_json::json;

fn snap() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.volume = 1.0;
        d.eq = [0.5; 3];
        d.filter = 0.5;
        d.pitch_range = 8.0;
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
    }
    s.crossfader = 0.5;
    s
}

/// A made-up controller in rekordbox's CSV format (not AlphaTheta's file).
const CSV: &str = "@file,1,TEST-4DECK,,,,,,,,,,,,
#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment
,,,,,,,,,,,,,,
# Deck,,,,,,,,,,,,,,
PlayPause,PlayPause,Button,900B,0,1,2,3,900B,0,1,2,3,Fast,Play
JumpToTrackStart,Cue+Shift,Button,9048,0,1,2,3,,,,,,Fast,
Cue,Cue,Button,900C,0,1,2,3,900C,0,1,2,3,Fast,
JogScratch,JogScratch,JogRotate,B022,0,1,2,3,,,,,,RO,
JogTouch,JogTouch,JogTouch,9036,0,1,2,3,,,,,,RO,
TempoSlider,TempoSlider,KnobSliderHiRes,B000,0,1,2,3,,,,,,Fast,
Shift,Shift,Button,903F,0,1,2,3,,,,,,RO,
Slip,Slip,Button,9040,0,1,2,3,,,,,,,
ChannelFader,ChannelFader,KnobSliderHiRes,B013,0,1,2,3,,,,,,,
CrossFader,CrossFader,KnobSliderHiRes,B61F,,,,,,,,,,Fast,
CFXParameterCH2,CFXParameterCH2,KnobSlider,B618,,,,,,,,,,Fast,
Browse,Browse,Rotary,B640,,,,,,,,,,,
Load,Load,Button,,9646,9647,9648,9649,,,,,,,
PAD1_HotCue,PAD1_PadMode1,Pad,9000,7,9,11,13,9000,7,9,11,13,Fast,
PAD1_HotCue+Shift,PAD1_PadMode1+Shift,Pad,9000,8,10,12,14,,,,,,Fast,
PAD7_BeatLoop,PAD7_PadMode7,Pad,9062,7,9,11,13,,,,,,Fast,
PAD2_BeatJump,PAD2_PadMode3,Pad,9021,7,9,11,13,,,,,,Fast,
PAD1_Sampler,PAD1_PadMode4,Pad,9030,7,9,11,13,,,,,,Fast,
#Disabled,Disabled,Button,9099,0,1,,,,,,,,,
LoadedIndicator,LoadedIndicator,Indicator,,,,,,,9F00,9F01,9F02,9F03,RO,
ChannelLevel,ChannelLevel,Indicator,,,,,,B002,0,1,,,RO,
MidiOutInterval,MidiOutInterval,Parameter,2,,,,,,,,,,,
";

#[test]
fn imports_a_rekordbox_csv() {
    let r = import_csv(CSV, "TEST-4DECK.midi.csv");
    let m = &r.map;
    m.validate().unwrap();
    assert_eq!(m.name, "TEST-4DECK");
    assert_eq!(m.id, "rekordbox-test-4deck");
    assert_eq!(m.decks, 4);
    assert_eq!(m.routing, vec![Some(0), Some(1), Some(2), Some(3)]);
    // Per-deck channels ORed into the status.
    let play: Vec<_> = m.inputs.iter().filter(|b| b.action == "deck.play_toggle").map(|b| (b.midi.as_str(), b.deck)).collect();
    assert_eq!(play, vec![("90 0B", Some(0)), ("91 0B", Some(1)), ("92 0B", Some(2)), ("93 0B", Some(3))]);
    // 14-bit pair, relative jog, whole-message deck columns, global filter for CH2.
    let tempo = m.inputs.iter().find(|b| b.action == "deck.pitch").unwrap();
    assert_eq!((tempo.enc, tempo.lsb.as_deref()), (Encoding::Abs14, Some("B0 20")));
    let jog = m.inputs.iter().find(|b| b.action == "deck.jog").unwrap();
    assert_eq!(jog.enc, Encoding::RelOffset);
    let load: Vec<_> = m.inputs.iter().filter(|b| b.action == "app.load").map(|b| b.midi.clone()).collect();
    assert_eq!(load, vec!["96 46", "96 47", "96 48", "96 49"]);
    let cfx = m.inputs.iter().find(|b| b.action == "deck.filter").unwrap();
    assert_eq!((cfx.deck, cfx.enc), (Some(1), Encoding::Abs7));
    assert_eq!(m.inputs.iter().find(|b| b.action == "app.browse").unwrap().enc, Encoding::RelTwos);
    // Pads: hot cue on channel 7, delete on 8, beat loop pad 7 = 1 beat.
    assert!(m.inputs.iter().any(|b| b.midi == "97 00" && b.action == "deck.hotcue" && b.deck == Some(0)));
    assert!(m.inputs.iter().any(|b| b.midi == "98 00" && b.action == "deck.hotcue_clear"));
    assert!(m.inputs.iter().any(|b| b.midi == "97 62" && b.action == "deck.loop" && b.params == json!({"beats": 1.0})));
    // Unmapped functions are listed, the commented-out row is not.
    let un: Vec<_> = r.map.unmapped.iter().map(|u| u.function.as_str()).collect();
    assert!(m.inputs.iter().any(|b| b.midi == "90 40" && b.action == "deck.slip_toggle"));
    assert!(m.inputs.iter().any(|b| b.midi == "97 30" && b.action == "sampler.pad" && b.deck == Some(0)));
    assert!(!un.contains(&"ChannelLevel"));
    assert!(!un.iter().any(|u| u.starts_with("Disabled")));
    // LEDs.
    assert!(m.outputs.iter().any(|l| l.midi == "B0 02" && l.state == "deck.level" && l.deck == Some(0)));
    assert!(m.outputs.iter().any(|l| l.midi == "91 0B" && l.state == "deck.playing" && l.deck == Some(1)));
    assert!(m.outputs.iter().any(|l| l.midi == "9F 00" && l.state == "deck.loaded"));
    assert!(m.outputs.iter().any(|l| l.midi == "97 00" && l.state == "deck.hotcue"));
    assert!(m.notes.iter().any(|n| n.contains("2 ms")));
    // Round trip through JSON.
    let back = ControllerMap::from_json(&m.to_json_pretty()).unwrap();
    assert_eq!(&back, m);
}

#[test]
fn imported_map_runs() {
    let mut r = Runner::with_map(import_csv(CSV, "TEST-4DECK.midi.csv").map);
    let s = snap();
    assert_eq!(r.feed(&[0x91, 0x0B, 0x7F], &s), vec![Command::TogglePlay { deck: 1 }]);
    // Deck 3 only exists on a 4-deck engine; with routing off it is dropped with a reason.
    let mut m2 = r.map().clone();
    m2.routing[2] = None;
    r.set_map(m2);
    assert!(r.feed(&[0x92, 0x0B, 0x7F], &s).is_empty());
    assert!(r.log.back().unwrap().note.as_deref().unwrap().contains("not routed"));
    // Pioneer jog: 0x41 = +1 tick at 720/rev → engine ticks 248/720.
    match r.feed(&[0xB0, 0x22, 0x41], &s)[..] {
        [Command::Jog { deck: 0, delta, mode: JogMode::Nudge }] => assert!((delta - 248.0 / 720.0).abs() < 1e-12),
        ref v => panic!("{v:?}"),
    }
    r.feed(&[0x90, 0x36, 0x7F], &s); // touch → scratch
    assert!(matches!(r.feed(&[0xB0, 0x22, 0x3F], &s)[..], [Command::Jog { mode: JogMode::Scratch, delta, .. }] if delta < 0.0));
    // Global 14-bit crossfader.
    assert!(r.feed(&[0xB6, 0x1F, 0x7F], &s).is_empty());
    assert_eq!(r.feed(&[0xB6, 0x3F, 0x7F], &s), vec![Command::Crossfader { value: 1.0 }]);
    // CH2 colour FX knob → deck B filter.
    assert_eq!(r.feed(&[0xB6, 0x18, 0], &s), vec![Command::Filter { deck: 1, value: 0.0 }]);
    // Pads and the shifted message.
    assert_eq!(
        r.feed(&[0x97, 0x00, 0x7F], &s),
        vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: None }]
    );
    assert_eq!(
        r.feed(&[0x98, 0x00, 0x7F], &s),
        vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Clear, seconds: None }]
    );
    assert_eq!(r.feed(&[0x99, 0x21, 0x7F], &s), vec![Command::BeatJump { deck: 1, beats: 1.0 }]);
    // Load and browse become app events.
    r.feed(&[0x96, 0x47, 0x7F, 0xB6, 0x40, 0x7F], &s);
    assert_eq!(r.take_events(), vec![CtlEvent::Load { deck: 1 }, CtlEvent::Browse { delta: -1 }]);
    // LEDs: outputs of unrouted decks are skipped.
    let leds = r.leds(&s);
    assert!(leds.iter().any(|l| (l.0, l.1) == (0x9F, 0x01)));
    assert!(!leds.iter().any(|l| (l.0, l.1) == (0x9F, 0x02)));
}

#[test]
fn shift_layers_and_routing() {
    // A plain MIDI controller whose buttons send the same message with shift held.
    let mut m = ControllerMap::from_json(
        r#"{"id":"t","name":"T","inputs":[
            {"midi":"90 10","action":"shift","label":"Shift"},
            {"midi":"90 01","action":"deck.play_toggle","deck":1,"label":"Play"},
            {"midi":"90 01","action":"deck.start","deck":1,"layer":"shift","label":"Start"},
            {"midi":"B0 07","action":"deck.eq_high","deck":0,"enc":"abs7","invert":true,"label":"Hi"}
        ]}"#,
    )
    .unwrap();
    m.routing = vec![Some(1), Some(0)]; // controller deck 2 = Summit deck A
    let mut r = Runner::with_map(m);
    let s = snap();
    assert_eq!(r.feed(&[0x90, 0x01, 0x7F], &s), vec![Command::TogglePlay { deck: 0 }]);
    r.feed(&[0x90, 0x10, 0x7F], &s);
    assert_eq!(r.feed(&[0x90, 0x01, 0x7F], &s), vec![Command::Seek { deck: 0, seconds: 0.0 }]);
    r.feed(&[0x80, 0x10, 0x00], &s);
    assert_eq!(r.feed(&[0xB0, 0x07, 0], &s), vec![Command::Eq { deck: 1, band: EqBand::High, value: 1.0 }]);
}

#[test]
fn midi_learn() {
    let mut r = Runner::with_map(ControllerMap::from_json(r#"{"id":"u","name":"Mine","inputs":[]}"#).unwrap());
    let s = snap();
    let rev = r.revision;
    // Button: the release before the press is not taken.
    r.learn_arm(LearnTarget { action: "deck.play_toggle".into(), deck: Some(1), params: json!(null), layer: Layer::Any, label: String::new() })
        .unwrap();
    assert!(r.feed(&[0x92, 0x05, 0x00], &s).is_empty());
    assert!(r.feed(&[0x92, 0x05, 0x7F], &s).is_empty(), "the learning press does not play");
    assert!(r.revision > rev);
    let b: &Binding = r.map().inputs.last().unwrap();
    assert_eq!((b.midi.as_str(), b.deck, b.enc, b.label.as_str()), ("92 05", Some(1), Encoding::Button, "Play / pause B"));
    assert_eq!(r.feed(&[0x92, 0x05, 0x7F], &s), vec![Command::TogglePlay { deck: 1 }]);
    // Fader: 14-bit detected from the LSB that follows.
    r.learn_arm(LearnTarget { action: "deck.volume".into(), deck: Some(0), params: json!(null), layer: Layer::Any, label: "Fader A".into() })
        .unwrap();
    r.feed(&[0xB0, 0x13, 0x40, 0xB0, 0x33, 0x00], &s);
    let b = r.map().inputs.iter().find(|b| b.action == "deck.volume").unwrap();
    assert_eq!((b.enc, b.lsb.as_deref()), (Encoding::Abs14, Some("B0 33")));
    assert!(r.feed(&[0xB0, 0x13, 0x7F], &s).is_empty());
    assert_eq!(r.feed(&[0xB0, 0x33, 0x7F], &s), vec![Command::Volume { deck: 0, value: 1.0 }]);
    // Jog: offset-64 style detected from the values.
    r.learn_arm(LearnTarget { action: "deck.jog".into(), deck: Some(0), params: json!({"mode": "nudge"}), layer: Layer::Any, label: String::new() })
        .unwrap();
    r.feed(&[0xB0, 0x21, 0x41], &s);
    assert_eq!(r.map().inputs.iter().find(|b| b.action == "deck.jog").unwrap().enc, Encoding::RelOffset);
    assert_eq!(r.feed(&[0xB0, 0x21, 0x3F], &s), vec![Command::Jog { deck: 0, delta: -1.0, mode: JogMode::Nudge }]);
    // Learning a new function on a used control replaces it (and says so).
    r.learn_arm(LearnTarget { action: "deck.cue".into(), deck: Some(1), params: json!(null), layer: Layer::Any, label: String::new() })
        .unwrap();
    r.feed(&[0x92, 0x05, 0x7F], &s);
    let st = r.learn_state();
    assert_eq!(st["result"]["replaced"][0]["action"], "deck.play_toggle");
    assert_eq!(r.feed(&[0x92, 0x05, 0x7F], &s), vec![Command::Cue { deck: 1, down: true }]);
    // Monitor shows what each control did.
    let mon = r.monitor_since(0);
    let last = mon.last().unwrap();
    assert_eq!((last.control.as_str(), last.action.as_deref(), last.deck), ("92 05", Some("deck.cue"), Some(1)));
    // Bad targets are refused.
    assert!(r.learn_arm(LearnTarget { action: "deck.hotcue".into(), deck: Some(0), params: json!(null), layer: Layer::Any, label: String::new() }).is_err());
    assert!(r.learn_arm(LearnTarget { action: "nope".into(), deck: None, params: json!(null), layer: Layer::Any, label: String::new() }).is_err());
}

/// Every map in the local rekordbox install converts and validates (skipped without rekordbox).
#[test]
fn imports_every_bundled_rekordbox_map() {
    let Ok(files) = list(None) else {
        eprintln!("rekordbox not installed at {DEFAULT_DIR}: skipped");
        return;
    };
    assert!(files.len() >= 60, "{}", files.len());
    let mut report = Vec::new();
    for f in &files {
        let r = perform_engine::controller::rekordbox::import_file(std::path::Path::new(&f.path)).unwrap();
        r.map.validate().unwrap();
        ControllerMap::from_json(&r.map.to_json_pretty()).unwrap();
        report.push(format!("{:28} in {:4} led {:3} unmapped {:4}", f.name, r.mapped, r.leds, r.unmapped));
        if f.name == "DDJ-FLX4" {
            let m = &r.map;
            for a in ["deck.play_toggle", "deck.cue", "deck.pitch", "deck.jog", "deck.volume", "crossfader", "deck.hotcue", "app.load"] {
                assert!(m.inputs.iter().any(|b| b.action == a), "FLX4 lacks {a}");
            }
            let mut r = Runner::with_map(m.clone());
            assert_eq!(r.feed(&[0x91, 0x0B, 0x7F], &snap()), vec![Command::TogglePlay { deck: 1 }]);
        }
    }
    eprintln!("{}", report.join("\n"));
}
