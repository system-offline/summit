//! Control surfaces (the SoundSwitch Control One's MIDI port, or any MIDI controller): bindings
//! from MIDI inputs to lighting actions, MIDI learn, and LED feedback.
//!
//! Runs in the render thread (`SurfaceHandler`): MIDI arrives through the system's pending queue and
//! is handled at the start of the next frame, which adds no visible latency (lights only change on
//! frames). The binding map is shared with the host (`Arc<Mutex<Shared>>`) for learn and the UI.
//!
//! **Nothing is sent to the device.** LED feedback is computed and recorded in `Shared::led_log`
//! (what *would* be sent) and handed to a `MidiSink`; the only sinks are `NullSink` and the tests'
//! recording sink. A real output goes in after the supervised test (perform/CONTROL_ONE.md).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::live::{LiveCmd, LiveMode, Override, OverrideKind};
use crate::render::Settings;
use crate::scene::{CueStack, Scene};
use crate::system::{Status, SurfaceHandler};

/// A MIDI input as text: "note:<ch>:<n>", "cc:<ch>:<n>", "pb:<ch>" (channel 1..16).
pub type InputKey = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Midi {
    NoteOn { ch: u8, note: u8, vel: u8 },
    NoteOff { ch: u8, note: u8 },
    Cc { ch: u8, cc: u8, val: u8 },
    PitchBend { ch: u8, val: u16 },
}

impl Midi {
    pub fn parse(b: &[u8]) -> Option<Midi> {
        let st = *b.first()?;
        let ch = st & 0x0F;
        match st & 0xF0 {
            0x90 if b.len() >= 3 => Some(if b[2] == 0 { Midi::NoteOff { ch, note: b[1] & 0x7F } } else { Midi::NoteOn { ch, note: b[1] & 0x7F, vel: b[2] & 0x7F } }),
            0x80 if b.len() >= 3 => Some(Midi::NoteOff { ch, note: b[1] & 0x7F }),
            0xB0 if b.len() >= 3 => Some(Midi::Cc { ch, cc: b[1] & 0x7F, val: b[2] & 0x7F }),
            0xE0 if b.len() >= 3 => Some(Midi::PitchBend { ch, val: (b[1] as u16 & 0x7F) | ((b[2] as u16 & 0x7F) << 7) }),
            _ => None,
        }
    }

    pub fn key(&self) -> InputKey {
        match *self {
            Midi::NoteOn { ch, note, .. } | Midi::NoteOff { ch, note } => format!("note:{}:{}", ch + 1, note),
            Midi::Cc { ch, cc, .. } => format!("cc:{}:{}", ch + 1, cc),
            Midi::PitchBend { ch, .. } => format!("pb:{}", ch + 1),
        }
    }

    /// (pressed?, absolute value 0..1).
    pub fn value(&self) -> (bool, f32) {
        match *self {
            Midi::NoteOn { vel, .. } => (true, vel as f32 / 127.0),
            Midi::NoteOff { .. } => (false, 0.0),
            Midi::Cc { val, .. } => (val >= 64, val as f32 / 127.0),
            Midi::PitchBend { val, .. } => (val >= 8192, val as f32 / 16383.0),
        }
    }
}

/// What a control does.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Fader → master dimmer.
    Master,
    /// Button: toggles the master blackout.
    Blackout,
    /// Button: an override; momentary (held) unless `override.latched` (toggle). A strobe with
    /// neither `hz` nor `every_beats` uses the surface's strobe-rate control.
    Override {
        #[serde(rename = "override")]
        ov: Override,
    },
    /// Button: release every override.
    ReleaseOverrides,
    /// Fader: strobe rate (1 → 1/16 beats, stepped musically); re-times held strobes.
    StrobeRate,
    /// Fader: chase speed ¼× … 4× (centre = 1×).
    ChaseSpeed,
    /// Button: fire the n-th saved scene (scenes.json order); the LED shows its swatch.
    SceneSlot { slot: usize },
    /// Button: fire a scene.
    Scene {
        id: String,
        #[serde(default)]
        fade_ms: Option<f32>,
    },
    SceneRelease,
    /// Fader: show ↔ scene mix.
    SceneMix,
    /// Button: GO on a stack (loads it first if `id` names another one).
    StackGo {
        #[serde(default)]
        id: Option<String>,
    },
    StackBack,
    /// Button: Build. Tap = a build that ends on the next phrase line (`bars` 0), after `bars`
    /// bars, or at the next drop; hold (> 0.5 s) = a manual build that drops on release.
    Build {
        #[serde(default)]
        bars: u32,
        #[serde(default)]
        until_drop: bool,
        #[serde(default)]
        params: crate::build::BuildParams,
    },
    /// Button: drop now (ends a running build with its hit).
    BuildDrop,
    /// Button: fog while held.
    FogHold,
    FogBurst,
    Mode { mode: LiveMode },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Binding {
    pub input: InputKey,
    #[serde(flatten)]
    pub action: Action,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// LED feedback for this control (note / cc out on the same number); None = no LED.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub led: Option<Led>,
}

/// LED feedback: message sent when the bound function is active / inactive.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Led {
    pub on: u8,
    pub off: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ControlMap {
    /// "Control One (default)" / "My map".
    pub name: String,
    /// Port-name match (substring, case-insensitive) this map is for.
    pub device: String,
    pub bindings: Vec<Binding>,
    /// "builtin" or "user" (learned / edited).
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// State shared between the host (UI calls) and the render-thread handler.
#[derive(Default)]
pub struct Shared {
    pub map: ControlMap,
    /// Scenes and stacks the bindings refer to, preloaded (the render thread never reads disk).
    pub scenes: HashMap<String, Scene>,
    pub stacks: HashMap<String, (CueStack, Vec<Option<Scene>>)>,
    /// All saved scenes in order, for `SceneSlot` pads.
    pub scene_slots: Vec<Scene>,
    /// MIDI learn: the action waiting for the next control the user touches.
    pub learn: Option<Action>,
    /// Set when learn bound something (the host saves the map and clears it).
    pub learned: Option<Binding>,
    /// Last inputs seen (newest last, 32 kept) for the UI's monitor / "why".
    pub input_log: Vec<String>,
    /// LED messages computed (newest last, 64 kept): what would be sent to the device.
    pub led_log: Vec<Vec<u8>>,
    pub leds_sent: u64,
    pub connected: bool,
    pub port: Option<String>,
}

impl Default for ControlMap {
    fn default() -> Self {
        ControlMap { name: String::new(), device: String::new(), bindings: vec![], source: String::new(), notes: vec![] }
    }
}

/// Where LED feedback goes.
pub trait MidiSink: Send + 'static {
    fn send(&mut self, msg: &[u8]);
}

/// Sends nothing (the default until the supervised device test).
pub struct NullSink;
impl MidiSink for NullSink {
    fn send(&mut self, _: &[u8]) {}
}

/// Records messages (tests).
#[derive(Clone, Default)]
pub struct RecordSink(pub Arc<Mutex<Vec<Vec<u8>>>>);
impl MidiSink for RecordSink {
    fn send(&mut self, msg: &[u8]) {
        self.0.lock().unwrap().push(msg.to_vec());
    }
}

pub struct Surface {
    pub shared: Arc<Mutex<Shared>>,
    sink: Box<dyn MidiSink>,
    /// Strobe period from the rate fader (beats).
    strobe_beats: f32,
    /// Overrides held / latched from this surface (input key → override), for re-timing strobes.
    held: HashMap<InputKey, Override>,
    /// Last LED value sent per input key.
    leds: HashMap<InputKey, u8>,
    feedback_due: bool,
    /// Build buttons held: when they went down.
    build_down: HashMap<InputKey, std::time::Instant>,
    fog_down: bool,
}

const STROBE_STEPS: [f32; 5] = [1.0, 0.5, 0.25, 0.125, 0.0625];

impl Surface {
    pub fn new(shared: Arc<Mutex<Shared>>, sink: Box<dyn MidiSink>) -> Surface {
        Surface { shared, sink, strobe_beats: 0.25, held: HashMap::new(), leds: HashMap::new(), feedback_due: true, build_down: HashMap::new(), fog_down: false }
    }

    fn strobe_fixup(&self, mut ov: Override) -> Override {
        if let OverrideKind::Strobe { hz, every_beats, .. } = &mut ov.kind {
            if *hz <= 0.0 && *every_beats <= 0.0 {
                *every_beats = self.strobe_beats;
            }
        }
        ov
    }
}

impl SurfaceHandler for Surface {
    fn handle(&mut self, msg: &[u8], settings: &mut Settings, live: &mut dyn FnMut(LiveCmd), status: &Status) {
        let Some(m) = Midi::parse(msg) else { return };
        let key = m.key();
        let (pressed, value) = m.value();
        let Ok(mut sh) = self.shared.try_lock() else { return };
        sh.input_log.push(format!("{key} {}", (value * 127.0).round()));
        if sh.input_log.len() > 32 {
            sh.input_log.remove(0);
        }
        // MIDI learn: the first press / move binds the waiting action
        if let Some(action) = sh.learn.clone() {
            let is_press = matches!(m, Midi::NoteOn { .. } | Midi::Cc { .. } | Midi::PitchBend { .. });
            if is_press {
                sh.learn = None;
                let led = matches!(m, Midi::NoteOn { .. }).then_some(Led { on: 127, off: 0 });
                let b = Binding { input: key.clone(), action, label: String::new(), led };
                sh.map.bindings.retain(|x| x.input != key);
                sh.map.bindings.push(b.clone());
                sh.map.source = "user".into();
                sh.learned = Some(b);
                self.feedback_due = true;
            }
            return;
        }
        let Some(b) = sh.map.bindings.iter().find(|b| b.input == key).cloned() else { return };
        match b.action {
            Action::Master => settings.master = value,
            Action::Blackout => {
                if pressed {
                    settings.blackout = !settings.blackout;
                }
            }
            Action::Override { ov } => {
                let ov = self.strobe_fixup(ov);
                if ov.latched {
                    if pressed {
                        live(LiveCmd::Toggle(ov.clone()));
                        self.held.retain(|k, o| *k == key || o.id != ov.id); // another pad of the same choice
                        if self.held.remove(&key).is_none() {
                            self.held.insert(key.clone(), ov);
                        }
                    }
                } else if pressed {
                    self.held.insert(key.clone(), ov.clone());
                    live(LiveCmd::Press(ov));
                } else {
                    self.held.remove(&key);
                    live(LiveCmd::Release(ov.id));
                }
            }
            Action::ReleaseOverrides => {
                if pressed {
                    self.held.clear();
                    live(LiveCmd::ReleaseAll { fade_ms: None });
                }
            }
            Action::StrobeRate => {
                let i = ((value * (STROBE_STEPS.len() as f32 - 0.001)).floor() as usize).min(STROBE_STEPS.len() - 1);
                let beats = STROBE_STEPS[i];
                if beats != self.strobe_beats {
                    self.strobe_beats = beats;
                    // re-time strobes held from this surface that follow the fader
                    for ov in self.held.values() {
                        if let OverrideKind::Strobe { hz, .. } = &ov.kind {
                            if *hz <= 0.0 {
                                let mut o = ov.clone();
                                if let OverrideKind::Strobe { every_beats, .. } = &mut o.kind {
                                    *every_beats = beats;
                                }
                                live(LiveCmd::Press(o));
                            }
                        }
                    }
                }
            }
            Action::ChaseSpeed => {
                let factor = 2f32.powf(4.0 * value - 2.0);
                if (factor - 1.0).abs() < 0.06 {
                    live(LiveCmd::Release("surface-chase".into()));
                } else {
                    live(LiveCmd::Press(Override::new("surface-chase", OverrideKind::ChaseSpeed { factor })));
                }
            }
            Action::Scene { id, fade_ms } => {
                if pressed {
                    if let Some(sc) = sh.scenes.get(&id) {
                        let f = fade_ms.unwrap_or(sc.fade_ms);
                        live(LiveCmd::SceneGo { scene: sc.clone(), fade_ms: f });
                    }
                }
            }
            Action::SceneSlot { slot } => {
                if pressed {
                    if let Some(sc) = sh.scene_slots.get(slot) {
                        live(LiveCmd::SceneGo { scene: sc.clone(), fade_ms: sc.fade_ms });
                    }
                }
            }
            Action::SceneRelease => {
                if pressed {
                    live(LiveCmd::SceneRelease { fade_ms: 500.0 });
                }
            }
            Action::SceneMix => live(LiveCmd::Mix(value)),
            Action::StackGo { id } => {
                if pressed {
                    let loaded = status.live.stack.as_ref().map(|s| s.id.clone());
                    match id {
                        Some(id) if loaded.as_deref() != Some(id.as_str()) => {
                            if let Some((st, scenes)) = sh.stacks.get(&id) {
                                live(LiveCmd::StackLoad { stack: st.clone(), scenes: scenes.clone(), go: true });
                            }
                        }
                        _ => live(LiveCmd::StackGo),
                    }
                }
            }
            Action::StackBack => {
                if pressed {
                    live(LiveCmd::StackBack);
                }
            }
            Action::Build { bars, until_drop, params } => {
                if pressed {
                    self.build_down.insert(key.clone(), std::time::Instant::now());
                    let mut ov = Override::new(SURFACE_BUILD, OverrideKind::Build { bars, until_drop, manual: false, params: params.clone() });
                    ov.latched = true;
                    live(LiveCmd::Press(ov));
                } else if let Some(t0) = self.build_down.remove(&key) {
                    // held: a manual-length build, the release is the drop
                    if t0.elapsed().as_secs_f32() > 0.5 {
                        live(LiveCmd::Release(SURFACE_BUILD.into()));
                    }
                }
            }
            Action::BuildDrop => {
                if pressed {
                    live(LiveCmd::Release(SURFACE_BUILD.into()));
                }
            }
            Action::FogHold => {
                self.fog_down = pressed;
                live(LiveCmd::FogHold(pressed));
            }
            Action::FogBurst => {
                if pressed {
                    live(LiveCmd::FogBurst { ms: None });
                }
            }
            Action::Mode { mode } => {
                if pressed {
                    live(LiveCmd::Mode { mode, fade_ms: 500.0 });
                }
            }
        }
        self.feedback_due = true;
    }

    /// Unplugged or switched off: nobody can let go of what is held on it any more (latched ones stay on; the app
    /// shows and releases them).
    fn detach(&mut self, live: &mut dyn FnMut(LiveCmd)) {
        for (_, ov) in self.held.drain().filter(|(_, o)| !o.latched) {
            live(LiveCmd::Release(ov.id));
        }
        if std::mem::take(&mut self.fog_down) {
            live(LiveCmd::FogHold(false));
        }
    }

    fn feedback(&mut self, status: &Status) {
        let Ok(mut sh) = self.shared.try_lock() else { return };
        let lv = &status.live;
        let mut out: Vec<(InputKey, Vec<u8>, u8)> = vec![];
        for b in &sh.map.bindings {
            let Some(mut led) = b.led else { continue };
            if let Action::SceneSlot { slot } = &b.action {
                // pad colour = the scene's swatch (dim when not up), dark when the slot is empty
                led = match sh.scene_slots.get(*slot) {
                    Some(sc) => Led { on: rgb222(sc.swatch(), 3), off: rgb222(sc.swatch(), 1) },
                    None => Led { on: 0, off: 0 },
                };
            }
            let active = match &b.action {
                Action::SceneSlot { slot } => sh.scene_slots.get(*slot).map(|sc| lv.scene.as_deref() == Some(sc.id.as_str()) && lv.scene_level > 0.0).unwrap_or(false),
                Action::Blackout => status.settings.blackout,
                Action::Override { ov } => lv.overrides.iter().any(|o| o.id == ov.id && !o.releasing && o.color == ov.kind.pad_color()),
                Action::Scene { id, .. } => lv.scene.as_deref() == Some(id.as_str()) && lv.scene_level > 0.0,
                Action::StackGo { id } => match (id, &lv.stack) {
                    (Some(i), Some(s)) => &s.id == i,
                    (None, Some(_)) => true,
                    _ => false,
                },
                Action::FogHold | Action::FogBurst => lv.fog.on,
                Action::Build { .. } | Action::BuildDrop => lv.overrides.iter().any(|o| o.kind == "build" && !o.releasing),
                Action::Mode { mode } => lv.mode == *mode,
                Action::ReleaseOverrides => !lv.overrides.is_empty(),
                _ => false,
            };
            let v = if active { led.on } else { led.off };
            if self.leds.get(&b.input) == Some(&v) {
                continue;
            }
            // same message type as the input (note → note on, cc → cc)
            let mut parts = b.input.split(':');
            let kind = parts.next().unwrap_or("");
            let ch = parts.next().and_then(|x| x.parse::<u8>().ok()).unwrap_or(1).clamp(1, 16) - 1;
            let n = parts.next().and_then(|x| x.parse::<u8>().ok()).unwrap_or(0) & 0x7F;
            let msg = match kind {
                "note" => vec![0x90 | ch, n, v & 0x7F],
                "cc" => vec![0xB0 | ch, n, v & 0x7F],
                _ => continue,
            };
            out.push((b.input.clone(), msg, v));
        }
        self.feedback_due = false;
        for (k, msg, v) in out {
            self.sink.send(&msg);
            sh.leds_sent += 1;
            sh.led_log.push(msg);
            if sh.led_log.len() > 64 {
                sh.led_log.remove(0);
            }
            self.leds.insert(k, v);
        }
    }
}

/// Override id of builds fired from a surface.
pub const SURFACE_BUILD: &str = "surface-build";

/// Inputs of a map that two bindings share (shown as a warning).
pub fn conflicts(map: &ControlMap) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for b in &map.bindings {
        *seen.entry(b.input.as_str()).or_default() += 1;
    }
    let mut v: Vec<String> = seen.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_string()).collect();
    v.sort();
    v
}

pub fn maps_dir() -> std::path::PathBuf {
    crate::data_dir().join("controls")
}

pub fn load_map(device_key: &str) -> Option<ControlMap> {
    let p = maps_dir().join(format!("{}.json", crate::show::sanitize(device_key)));
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

pub fn save_map(device_key: &str, map: &ControlMap) -> Result<(), String> {
    let p = maps_dir().join(format!("{}.json", crate::show::sanitize(device_key)));
    crate::write_atomic(&p, serde_json::to_string_pretty(map).unwrap().as_bytes())
}

// ------------------------------------------------------------------ SoundSwitch Control One

/// Port names of the Control One's class-compliant MIDI port (from SoundSwitch's
/// `JLC1Manager::Private::isJLC1Device`).
pub const CONTROL_ONE_PORTS: &[&str] = &["SoundSwitch Control One", "SoundSwitch ControlOne"];

/// Pad / button LED colour as the Control One wants it: velocity 0..63 in RGB222 (bits 5-4 red,
/// 3-2 green, 1-0 blue). `level` 1..3 scales the brightest component.
pub fn rgb222(c: crate::show::Color, level: u8) -> u8 {
    let r = c.r.max(c.w).max(c.a) as u32;
    let g = c.g.max(c.w).max(c.a / 2) as u32;
    let b = c.b.max(c.w).max(c.uv) as u32;
    let m = r.max(g).max(b);
    if m == 0 {
        return 0;
    }
    let q = |x: u32| ((x * level.min(3) as u32 + m / 2) / m).min(3) as u8;
    (q(r) << 4) | (q(g) << 2) | q(b)
}

const RED: u8 = 0x30;
const RED_DIM: u8 = 0x10;
const WHITE_ON: u8 = 0x3F;
const WHITE_DIM: u8 = 0x15;

/// The default Control One map (MIDI map decoded from SoundSwitch 2.10.3; see CONTROL_ONE.md,
/// "MIDI control surface"). Everything on channel 1.
pub fn control_one_default_map() -> ControlMap {
    use crate::show::Color;
    let note = |n: u8| format!("note:1:{n}");
    let mut b: Vec<Binding> = vec![];
    let mut add = |input: String, action: Action, label: &str, led: Option<Led>| b.push(Binding { input, action, label: label.into(), led });
    // 32 autoloop pads (0x00-0x1F) → scene slots, pad order = SoundSwitch's autoloop numbering
    for n in 0u8..32 {
        let slot = ((n % 4) * 8 + n / 4) as usize;
        add(note(n), Action::SceneSlot { slot }, &format!("Scene {}", slot + 1), Some(Led { on: 0, off: 0 }));
    }
    // bank buttons
    add(note(0x20), Action::ReleaseOverrides, "Release overrides", Some(Led { on: WHITE_ON, off: 0 }));
    add(note(0x21), Action::SceneRelease, "Back to the show", Some(Led { on: WHITE_DIM, off: WHITE_DIM }));
    add(note(0x22), Action::Mode { mode: LiveMode::Show }, "Show mode", Some(Led { on: 0x0C, off: 0x04 }));
    add(note(0x23), Action::Mode { mode: LiveMode::Mix }, "Mix mode", Some(Led { on: 0x0F, off: 0x05 }));
    // 9 colour pads → latched colour overrides
    let colours: [(&str, Color); 9] = [
        ("red", Color::rgb(255, 0, 0)),
        ("orange", Color::rgb(255, 80, 0)),
        ("yellow", Color::rgb(255, 220, 0)),
        ("green", Color::rgb(0, 255, 0)),
        ("cyan", Color::rgb(0, 255, 255)),
        ("blue", Color::rgb(0, 0, 255)),
        ("purple", Color { r: 120, g: 0, b: 255, w: 0, a: 0, uv: 120 }),
        ("magenta", Color::rgb(255, 0, 255)),
        ("pink", Color::rgb(255, 60, 140)),
    ];
    for (i, (name, c)) in colours.iter().enumerate() {
        let mut ov = Override::new("surface-colour", OverrideKind::Color { color: *c });
        ov.latched = true;
        ov.fade_in_ms = 150.0;
        ov.fade_out_ms = 300.0;
        add(note(0x24 + i as u8), Action::Override { ov }, &format!("Colour {name}"), Some(Led { on: rgb222(*c, 3), off: rgb222(*c, 1) }));
    }
    let mut full = Override::new("surface-full-white", OverrideKind::Intensity { level: 1.0, color: Some(Color::WHITE) });
    full.priority = Some(70);
    add(note(0x2D), Action::Override { ov: full }, "Full white (hold)", Some(Led { on: WHITE_ON, off: WHITE_DIM }));
    add(note(0x2E), Action::Blackout, "Blackout", Some(Led { on: RED, off: RED_DIM }));
    let mut uv = Override::new("surface-colour", OverrideKind::Color { color: Color { r: 40, g: 0, b: 120, w: 0, a: 0, uv: 255 } });
    uv.latched = true;
    add(note(0x2F), Action::Override { ov: uv }, "UV", Some(Led { on: 0x13, off: 0x01 }));
    // transport-ish buttons → cue stack
    add(note(0x33), Action::StackGo { id: None }, "Stack GO", Some(Led { on: 0x0C, off: 0x04 }));
    add(note(0x35), Action::StackBack, "Stack back", None);
    add(note(0x37), Action::SceneRelease, "Release scene", None);
    add(note(0x36), Action::Build { bars: 0, until_drop: false, params: crate::build::BuildParams::default() }, "Build (tap: to the next phrase; hold: until release) (Tap button)", Some(Led { on: 0x3C, off: 0x14 }));
    // effect buttons
    let mut freeze = Override::new("surface-freeze", OverrideKind::Freeze);
    freeze.latched = true;
    add(note(0x38), Action::Override { ov: freeze }, "Freeze (Movement button)", Some(Led { on: 0x0F, off: 0x05 }));
    let strobe = Override::new("surface-strobe", OverrideKind::Strobe { hz: 0.0, every_beats: 0.0, duty: 0.5, color: None });
    add(note(0x39), Action::Override { ov: strobe }, "Strobe (hold)", Some(Led { on: WHITE_ON, off: WHITE_DIM }));
    let flash = Override::new("surface-hit", OverrideKind::Flash { color: None, decay_ms: 900.0 });
    add(note(0x3A), Action::Override { ov: flash }, "Drop hit (Hue button)", Some(Led { on: 0x3C, off: 0x14 }));
    add(note(0x3B), Action::FogHold, "Fog (hold, Smoke button)", Some(Led { on: 0x2A, off: 0x15 }));
    // knobs and touch strip
    add("cc:1:71".into(), Action::StrobeRate, "Strobe rate (knob A)", None);
    add("cc:1:72".into(), Action::ChaseSpeed, "Chase speed (knob B)", None);
    add("pb:1".into(), Action::Master, "Master dimmer (touch strip)", None);
    ControlMap {
        name: "Control One (default)".into(),
        device: "SoundSwitch Control One".into(),
        bindings: b,
        source: "builtin".into(),
        notes: vec![
            "Decoded from SoundSwitch 2.10.3 (read-only); not yet checked on the device.".into(),
            "Knobs A/B (CC 71/72) are treated as absolute; they may be endless encoders (unverified).".into(),
            "LEDs and the screen are computed but not sent until the supervised device test.".into(),
        ],
    }
}

/// Control One SysEx builders (manufacturer 00 01 3F, model 00 54). Pure functions for the
/// supervised test and the dry-run log; nothing in Summit sends them yet. Never build storage
/// (0x6A-0x6C) or serial-number (0x79) commands.
pub mod sysex {
    const HEAD: [u8; 6] = [0xF0, 0x00, 0x01, 0x3F, 0x00, 0x54];

    fn frame(cmd: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = HEAD.to_vec();
        v.push(cmd);
        v.push(((payload.len() >> 7) & 0x7F) as u8);
        v.push((payload.len() & 0x7F) as u8);
        v.extend_from_slice(payload);
        v.push(0xF7);
        v
    }

    /// Universal device inquiry (read-only).
    pub fn device_inquiry() -> Vec<u8> {
        vec![0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]
    }

    /// Which USB port is active (read-only). Reply `… 05 00 02 <host> <switch> F7`.
    pub fn query_active_usb_port() -> Vec<u8> {
        frame(0x05, &[])
    }

    /// Clear the 128×64 OLED (bytes exactly as SoundSwitch sends them).
    pub fn clear_screen() -> Vec<u8> {
        frame(0x0A, &[0x00, 0x00, 0x07, 0x00, 0x7F, 0x00, 0x00])
    }

    /// One line of text: font 0..7 (0 = 6x8 … 3 = 12x32; +4 = highlighted), align 0 left / 1 centre
    /// / 2 right, page 0..7 (8 px rows). ASCII, up to 20 characters.
    pub fn draw_text(font: u8, align: u8, page: u8, text: &str) -> Vec<u8> {
        let mut p = vec![0x00, font & 7, align.min(2), page & 7];
        let mut t: Vec<u8> = text.bytes().map(|c| if (0x20..0x7F).contains(&c) { c } else { b'?' }).take(20).collect();
        t.resize(20, 0);
        p.extend(t);
        frame(0x08, &p)
    }

    /// Touch-strip LEDs: 10-bit mask, brightness 0..15 (pitch-bend message).
    pub fn touch_strip(mask: u16, brightness: u8) -> Vec<u8> {
        vec![0xE0, (mask & 0x7F) as u8, (((mask >> 7) & 7) as u8) | ((brightness & 0x0F) << 3)]
    }

    /// Parse a device-inquiry reply: (firmware bytes, serial).
    pub fn parse_inquiry_reply(b: &[u8]) -> Option<([u8; 4], String)> {
        if b.len() < 37 || b[..5] != [0xF0, 0x7E, 0x00, 0x06, 0x02] || b[5..8] != [0x00, 0x01, 0x3F] {
            return None;
        }
        let fw = [b[11], b[12], b[13], b[14]];
        let serial = String::from_utf8_lossy(&b[20..36]).trim_end_matches('\0').to_string();
        Some((fw, serial))
    }
}
