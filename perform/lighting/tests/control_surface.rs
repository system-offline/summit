//! Control surface against a mock (no MIDI port, nothing sent to any device): the Control One
//! default map (pads → scenes, colour pads latched, strobe held + rate knob, blackout, touch strip
//! → master, fog hold), MIDI learn, LED feedback (RGB222) recorded, SysEx builders, and the whole
//! path through a running `LightingSystem` (MIDI in → render thread → live status).
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perform_lighting::control::*;
use perform_lighting::live::*;
use perform_lighting::scene::Scene;
use perform_lighting::show::Color;
use perform_lighting::system::{Status, SurfaceHandler};
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings, Venue};

fn shared() -> Arc<Mutex<Shared>> {
    let sc = |id: &str, c: Color| Scene::solid(id, id, "all", c, 1.0);
    let slots = vec![sc("s1", Color::rgb(255, 0, 0)), sc("s2", Color::rgb(0, 0, 255))];
    Arc::new(Mutex::new(Shared { map: control_one_default_map(), scene_slots: slots, ..Default::default() }))
}

fn run(s: &mut Surface, msg: &[u8], st: &mut Settings, status: &Status) -> Vec<LiveCmd> {
    let mut out = vec![];
    s.handle(msg, st, &mut |c| out.push(c), status);
    out
}

#[test]
fn default_map_is_complete_and_conflict_free() {
    let m = control_one_default_map();
    assert!(conflicts(&m).is_empty());
    // 32 pads + 4 bank + 9 colour + full/blackout/UV + play/back/override + 4 effect + 2 knobs + strip
    assert_eq!(m.bindings.len(), 32 + 4 + 9 + 3 + 4 + 4 + 2 + 1);
    // SoundSwitch's autoloop numbering: note n → slot (n%4)*8 + n/4
    let slot_of = |n: u8| m.bindings.iter().find(|b| b.input == format!("note:1:{n}")).map(|b| b.action.clone());
    assert_eq!(slot_of(0), Some(Action::SceneSlot { slot: 0 }));
    assert_eq!(slot_of(1), Some(Action::SceneSlot { slot: 8 }));
    assert_eq!(slot_of(4), Some(Action::SceneSlot { slot: 1 }));
    // the JSON round-trips (UI edits it)
    let j = serde_json::to_string(&m).unwrap();
    let back: ControlMap = serde_json::from_str(&j).unwrap();
    assert_eq!(back, m);
}

#[test]
fn rgb222_leds() {
    assert_eq!(rgb222(Color::rgb(255, 0, 0), 3), 0x30);
    assert_eq!(rgb222(Color::rgb(0, 255, 0), 3), 0x0C);
    assert_eq!(rgb222(Color::rgb(0, 0, 255), 3), 0x03);
    assert_eq!(rgb222(Color::WHITE, 3), 0x3F);
    assert_eq!(rgb222(Color::rgb(255, 0, 0), 1), 0x10);
    assert_eq!(rgb222(Color::BLACK, 3), 0);
}

#[test]
fn pads_buttons_knobs_and_strip() {
    let sh = shared();
    let rec = RecordSink::default();
    let mut s = Surface::new(sh.clone(), Box::new(rec.clone()));
    let mut st = Settings::default();
    let status = Status::default();
    // pad note 0 → scene slot 0
    let c = run(&mut s, &[0x90, 0x00, 0x7F], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::SceneGo { scene, .. }] if scene.id == "s1"));
    assert!(run(&mut s, &[0x80, 0x00, 0x00], &mut st, &status).is_empty(), "pad release does nothing");
    // empty slot: nothing
    assert!(run(&mut s, &[0x90, 0x02, 0x7F], &mut st, &status).is_empty());
    // colour pad 1 (0x24): latched toggle
    let c = run(&mut s, &[0x90, 0x24, 0x7F], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::Toggle(o)] if matches!(o.kind, OverrideKind::Color { color } if color == Color::rgb(255,0,0))));
    assert!(run(&mut s, &[0x90, 0x24, 0x00], &mut st, &status).is_empty(), "note-on vel 0 = release, ignored when latched");
    // strobe (0x39) momentary, rate from knob A (CC 71)
    run(&mut s, &[0xB0, 71, 127], &mut st, &status);
    let c = run(&mut s, &[0x90, 0x39, 0x7F], &mut st, &status);
    let LiveCmd::Press(o) = &c[0] else { panic!("{c:?}") };
    assert!(matches!(o.kind, OverrideKind::Strobe { every_beats, .. } if every_beats == 0.0625));
    // moving the knob while held re-times the held strobe
    let c = run(&mut s, &[0xB0, 71, 0], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::Press(o)] if matches!(o.kind, OverrideKind::Strobe { every_beats, .. } if every_beats == 1.0)));
    let c = run(&mut s, &[0x80, 0x39, 0x00], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::Release(id)] if id == "surface-strobe"));
    // blackout toggles the master blackout; touch strip (pitch bend) = master
    run(&mut s, &[0x90, 0x2E, 0x7F], &mut st, &status);
    assert!(st.blackout);
    run(&mut s, &[0xE0, 0x00, 0x40], &mut st, &status);
    assert!((st.master - 0.5).abs() < 0.01);
    // knob B = chase speed: centre releases, top = 4×
    let c = run(&mut s, &[0xB0, 72, 127], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::Press(o)] if matches!(o.kind, OverrideKind::ChaseSpeed { factor } if (factor - 4.0).abs() < 1e-3)));
    let c = run(&mut s, &[0xB0, 72, 64], &mut st, &status);
    assert!(matches!(&c[..], [LiveCmd::Release(_)]));
    // fog hold (0x3B)
    assert!(matches!(&run(&mut s, &[0x90, 0x3B, 0x7F], &mut st, &status)[..], [LiveCmd::FogHold(true)]));
    assert!(matches!(&run(&mut s, &[0x90, 0x3B, 0x00], &mut st, &status)[..], [LiveCmd::FogHold(false)]));
    // the input monitor saw it all; nothing was learned
    let g = sh.lock().unwrap();
    assert!(g.input_log.len() >= 10 && g.input_log.last().unwrap().starts_with("note:1:59"));
    assert!(g.learned.is_none());
}

#[test]
fn midi_learn_binds_the_next_control() {
    let sh = shared();
    let mut s = Surface::new(sh.clone(), Box::new(NullSink));
    let mut st = Settings::default();
    let status = Status::default();
    sh.lock().unwrap().learn = Some(Action::FogBurst);
    // the learn press itself does nothing else
    assert!(run(&mut s, &[0x91, 0x40, 0x7F], &mut st, &status).is_empty());
    {
        let g = sh.lock().unwrap();
        assert!(g.learn.is_none());
        assert_eq!(g.learned.as_ref().unwrap().input, "note:2:64");
        assert_eq!(g.map.source, "user");
    }
    assert!(matches!(&run(&mut s, &[0x91, 0x40, 0x7F], &mut st, &status)[..], [LiveCmd::FogBurst { .. }]));
    // learning onto a control that had a binding replaces it
    sh.lock().unwrap().learn = Some(Action::StackBack);
    run(&mut s, &[0x90, 0x2E, 0x7F], &mut st, &status);
    let g = sh.lock().unwrap();
    assert_eq!(g.map.bindings.iter().filter(|b| b.input == "note:1:46").count(), 1);
    assert!(conflicts(&g.map).is_empty());
}

#[test]
fn led_feedback_follows_state_and_only_sends_changes() {
    let sh = shared();
    let rec = RecordSink::default();
    let mut s = Surface::new(sh.clone(), Box::new(rec.clone()));
    let mut status = Status::default();
    s.feedback(&status);
    let first = rec.0.lock().unwrap().clone();
    // pad 0 = scene s1 (red) dim, pad 4 = s2 (blue) dim, empty pads dark; blackout dim red
    assert!(first.contains(&vec![0x90, 0x00, 0x10]));
    assert!(first.contains(&vec![0x90, 0x04, 0x01]));
    assert!(first.contains(&vec![0x90, 0x02, 0x00]));
    assert!(first.contains(&vec![0x90, 0x2E, 0x10]));
    assert!(first.iter().all(|m| m[0] == 0x90), "LEDs are note-ons on channel 1");
    rec.0.lock().unwrap().clear();
    s.feedback(&status);
    assert!(rec.0.lock().unwrap().is_empty(), "no change, nothing sent");
    status.settings.blackout = true;
    status.live.scene = Some("s1".into());
    status.live.scene_level = 1.0;
    status.live.overrides.push(OverrideStatus { id: "surface-strobe".into(), kind: "strobe".into(), level: 1.0, priority: 50, releasing: false, ..Default::default() });
    s.feedback(&status);
    let msgs = rec.0.lock().unwrap().clone();
    assert!(msgs.contains(&vec![0x90, 0x2E, 0x30]), "blackout lit");
    assert!(msgs.contains(&vec![0x90, 0x00, 0x30]), "active scene pad full red");
    assert!(msgs.contains(&vec![0x90, 0x39, 0x3F]), "strobe lit white");
    assert!(msgs.contains(&vec![0x90, 0x20, 0x3F]), "release-overrides lit while any is active");
    let g = sh.lock().unwrap();
    assert_eq!(g.led_log.len(), 64.min(g.leds_sent as usize));
}

#[test]
fn sysex_builders_match_the_decoded_protocol() {
    assert_eq!(sysex::device_inquiry(), vec![0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]);
    assert_eq!(sysex::query_active_usb_port(), vec![0xF0, 0x00, 0x01, 0x3F, 0x00, 0x54, 0x05, 0x00, 0x00, 0xF7]);
    assert_eq!(sysex::clear_screen(), vec![0xF0, 0x00, 0x01, 0x3F, 0x00, 0x54, 0x0A, 0x00, 0x07, 0x00, 0x00, 0x07, 0x00, 0x7F, 0x00, 0x00, 0xF7]);
    let t = sysex::draw_text(1, 1, 3, "SUMMIT é");
    assert_eq!(t.len(), 34);
    assert_eq!(&t[6..13], &[0x08, 0x00, 0x18, 0x00, 1, 1, 3]);
    assert_eq!(&t[13..21], b"SUMMIT ?");
    assert_eq!(t[33], 0xF7);
    assert_eq!(sysex::touch_strip(0x3FF, 15), vec![0xE0, 0x7F, 0x7F]);
    let mut reply = vec![0xF0, 0x7E, 0x00, 0x06, 0x02, 0x00, 0x01, 0x3F, 0x54, 0x00, 0x19, 1, 2, 3, 4, 0, 0, 0, 0, 0];
    reply.extend_from_slice(b"ABCDEF0123456789");
    reply.push(0xF7);
    assert_eq!(sysex::parse_inquiry_reply(&reply), Some(([1, 2, 3, 4], "ABCDEF0123456789".to_string())));
}

struct Fake(Instant);
impl DeckSource for Fake {
    fn read(&mut self) -> MixInput {
        MixInput { decks: perform_lighting::render::pad2([DeckInput::default(), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

#[test]
fn midi_through_a_running_system() {
    let v: Venue = serde_json::from_value(serde_json::json!({"version":1,"name":"T","fixtures":[
        {"id":1,"name":"P","universe":0,"address":1,"channels":[{"offset":0,"kind":"intensity"},{"offset":1,"kind":"red"},{"offset":2,"kind":"green"},{"offset":3,"kind":"blue"}]}]}))
    .unwrap();
    let sys = LightingSystem::start(v, Box::new(Fake(Instant::now())), Settings { autoloop: None, ..Default::default() }).unwrap();
    let sh = shared();
    let rec = RecordSink::default();
    sys.set_surface(Some(Box::new(Surface::new(sh.clone(), Box::new(rec.clone())))));
    sys.wait_frames(2, Duration::from_secs(2));
    let inlet = sys.midi_inlet();
    inlet.send(&[0x90, 0x00, 0x7F]); // scene slot 0 (red)
    inlet.send(&[0x90, 0x2D, 0x7F]); // full white (held)
    sys.wait_frames(3, Duration::from_secs(2));
    let st = sys.status();
    assert_eq!(st.live.scene.as_deref(), Some("s1"));
    assert!(st.live.overrides.iter().any(|o| o.id == "surface-full-white"));
    assert_eq!(&sys.universes()[0].1[0..4], &[255, 255, 255, 255]);
    inlet.send(&[0x80, 0x2D, 0x00]);
    inlet.send(&[0xE0, 0x00, 0x00]); // strip to 0 = master 0
    sys.wait_frames(3, Duration::from_secs(2));
    assert_eq!(sys.settings().master, 0.0, "surface writes the shared settings");
    assert_eq!(sys.universes()[0].1[0], 0);
    assert!(rec.0.lock().unwrap().contains(&vec![0x90, 0x00, 0x30]), "pad LED computed (recorded, not sent)");
    drop(sys);
}
