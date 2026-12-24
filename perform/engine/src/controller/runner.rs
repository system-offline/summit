//! [`Runner`]: runs a [`ControllerMap`] — MIDI bytes → Commands (and app events), LED feedback,
//! soft takeover, 14-bit pairs, shift layers, per-deck routing, relative jogs, MIDI learn and the
//! "press a control to see what it does" monitor. Pure logic (no I/O). It has the same surface as
//! the old hand-written DJControl MIX `midi::Mapper`, which it replaces in the engine; the
//! built-in DJControl map is checked against that Mapper message by message
//! (tests/controller_parity.rs).

use std::collections::{HashMap, VecDeque};

use serde::Serialize;
use serde_json::{json, Value};

use super::map::{
    action_info, hex, key_of, msg_key, parse_hex, ActionKind, Binding, ControllerMap, Encoding, Layer,
};
use crate::command::{Command, EqBand, HeadphoneMode, HotcueAction, JogMode};
use crate::midi::LOG_LEN;
use crate::state::{MidiLogEntry, Snapshot};
use crate::xdjaz_map::CtlEvent;

/// Monitor entries kept for the Controllers screen.
pub const MONITOR_LEN: usize = 200;
/// Engine jog ticks per revolution (deck.rs: 248 ticks = 1.8 s).
const ENGINE_TICKS_PER_REV: f64 = 248.0;
const PITCH_RANGES: [f64; 3] = [8.0, 16.0, 50.0];
/// Most Summit decks a map can address (the engine's snapshot may have fewer).
pub const MAX_DECKS: usize = 4;

/// A trim knob's travel (0..1) in dB: -12 to +12, 0 in the middle.
pub fn trim_from_knob(v: f64) -> f64 {
    (v.clamp(0.0, 1.0) - 0.5) * 24.0
}
pub fn trim_to_knob(db: f64) -> f64 {
    (db / 24.0 + 0.5).clamp(0.0, 1.0)
}

/// [ctlview] FX SELECT on a controller with one button for it (DDJ-FLX4): in this order, the ones a set needs first.
pub const FX_CYCLE: [crate::fx::FxKind; 12] = {
    use crate::fx::FxKind::*;
    [Echo, Reverb, PingPong, Delay, Spiral, Trans, Roll, Flanger, Phaser, Filter, VinylBrake, Mobius]
};
#[derive(Default, Clone, Copy, Debug)]
struct Takeover {
    last_hw: Option<f64>,
    needs_pickup: bool,
}

#[derive(Default, Clone, Copy, Debug)]
struct Fourteen {
    msb: Option<u8>,
    last_was_msb: bool,
    msb_only: bool,
}

/// One message as the monitor shows it.
#[derive(Clone, Debug, Serialize)]
pub struct MonitorEntry {
    pub seq: u64,
    pub bytes: String,
    /// "91 07" (status + data1, note-off folded), the key the map binds.
    pub control: String,
    pub value: u8,
    /// Label of the binding that handled it ("" = none).
    pub label: String,
    pub action: Option<String>,
    pub deck: Option<u8>,
    pub command: Option<Value>,
    pub note: Option<String>,
}

/// What MIDI learn is waiting for.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, Serialize)]
pub struct LearnTarget {
    pub action: String,
    /// Summit deck (0/1) for deck actions.
    #[serde(default)]
    pub deck: Option<u8>,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub layer: Layer,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct LearnResult {
    pub binding: Binding,
    /// Bindings on the same control (and layer) it replaced.
    pub replaced: Vec<Binding>,
    /// Encoding refined after the first message (14-bit pair seen, relative style).
    pub refined: Option<String>,
}

struct Refine {
    index: usize,
    key: u16,
    lsb_key: Option<u16>,
    near_centre: u32,
    near_zero: u32,
}

pub struct Runner {
    map: ControllerMap,
    /// The last LOAD press: twice on one deck = instant double.
    loaded_at: Option<(u8, std::time::Instant)>,
    index: HashMap<u16, Vec<usize>>,
    lsb_index: HashMap<u16, usize>,
    pub shift: bool,
    pub vinyl: bool,
    touch: [bool; MAX_DECKS],
    /// 14-bit pairs per (action, Summit deck): MSB and LSB may arrive on different bindings' channels.
    fourteen: HashMap<String, Fourteen>,
    takeover: HashMap<String, Takeover>,
    running_status: Option<u8>,
    partial: Vec<u8>,
    pub log: VecDeque<MidiLogEntry>,
    leds_sent: HashMap<u16, u8>,
    /// [sampler] The slot each held sampler pad started (by binding).
    sampler_down: HashMap<usize, u8>,
    /// [ctlview] Each controller deck's pad mode, once a mode button or a pad has told it.
    pad_mode: [Option<&'static str>; MAX_DECKS],
    /// [ctlview] LEDs only sent while lit, then cleared once.
    only_on: std::collections::HashSet<u16>,
    monitor: VecDeque<MonitorEntry>,
    seq: u64,
    learn: Option<LearnTarget>,
    learned: Option<LearnResult>,
    refine: Option<Refine>,
    events: Vec<CtlEvent>,
    /// [ctlview] Further commands of the message being mapped (one control, several commands).
    extra: Vec<Command>,
    /// [ctlview] Connected while the music plays: every fader and knob waits until it passes the value in use, so
    /// plugging a controller in (or swapping it) never moves anything by itself.
    pickup_all: bool,
    /// [ctlview] In the app: a control takes over at once where nobody hears it, and waits where it would be heard (its
    /// first move included). Off: only controls moved on the screen wait (the reference mapper's rule).
    pub live: bool,
    /// Controls the app shows as waiting.
    told: Vec<String>,
    /// Both-edge buttons held right now (status, data): let go for them when the controller goes away.
    held: Vec<(u8, u8)>,
    /// Counting the jog's ticks for one turn (nothing is played meanwhile).
    jog_measure: Option<f64>,
    /// The unit's own level knobs are left to the unit.
    pub leave_levels: bool,
    /// The unit's effect was chosen with fewer frequency ranges (LOW CUT ECHO).
    ranged: [bool; crate::fx::FX_UNITS],
    /// [fx] The unit was on already when its X-PAD was touched (letting go leaves it on); the FX tempo's taps.
    xpad_was_on: [Option<bool>; crate::fx::FX_UNITS],
    taps: Vec<std::time::Instant>,
    /// Bumped whenever the map changes (set, learn, edit): the app saves on change.
    pub revision: u64,
}

impl Default for Runner {
    fn default() -> Runner {
        Runner::new()
    }
}

type Out = (Option<Command>, Option<String>);

fn deck_tkey(action: &str, deck: u8) -> String {
    format!("{action}/{deck}")
}

impl Runner {
    /// The engine's default: the Hercules DJControl MIX.
    pub fn new() -> Runner {
        Runner::with_map(super::map::djcontrol_mix())
    }

    pub fn with_map(map: ControllerMap) -> Runner {
        let mut r = Runner {
            vinyl: map.options.vinyl_default,
            map,
            loaded_at: None,
            index: HashMap::new(),
            lsb_index: HashMap::new(),
            shift: false,
            touch: [false; MAX_DECKS],
            fourteen: HashMap::new(),
            takeover: HashMap::new(),
            running_status: None,
            partial: Vec::new(),
            log: VecDeque::new(),
            leds_sent: HashMap::new(),
            only_on: Default::default(),
            sampler_down: HashMap::new(),
            pad_mode: [None; MAX_DECKS],
            monitor: VecDeque::new(),
            seq: 0,
            learn: None,
            learned: None,
            refine: None,
            events: Vec::new(),
            extra: Vec::new(),
            pickup_all: false,
            live: false,
            told: Vec::new(),
            held: Vec::new(),
            jog_measure: None,
            leave_levels: false,
            ranged: [false; crate::fx::FX_UNITS],
            xpad_was_on: Default::default(),
            taps: Vec::with_capacity(8),
            revision: 0,
        };
        r.reindex();
        r
    }

    fn reindex(&mut self) {
        self.index.clear();
        self.lsb_index.clear();
        self.only_on = self.map.outputs.iter().filter(|l| only_on(l)).filter_map(|l| key_of(&l.midi).ok()).collect();
        for (i, b) in self.map.inputs.iter().enumerate() {
            if let Ok(k) = key_of(&b.midi) {
                self.index.entry(k).or_default().push(i);
            }
            if let Some(Ok(k)) = b.lsb.as_deref().map(key_of) {
                self.lsb_index.entry(k).or_insert(i);
            }
        }
    }

    pub fn map(&self) -> &ControllerMap {
        &self.map
    }

    /// Switch to another map (keeps the log; resets per-connection state, LEDs resent).
    pub fn set_map(&mut self, map: ControllerMap) {
        let changed_controller = map.id != self.map.id;
        self.map = map;
        if changed_controller {
            self.vinyl = self.map.options.vinyl_default;
        }
        self.reindex();
        self.reset_connection();
        self.learn = None;
        self.refine = None;
        self.revision += 1;
    }

    /// Bytes to send on connect / disconnect.
    pub fn hello(&self) -> Vec<u8> {
        self.map.hello.iter().filter_map(|h| parse_hex(h).ok()).flatten().collect()
    }
    pub fn goodbye(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.map.goodbye.iter().filter_map(|h| parse_hex(h).ok()).flatten().collect();
        for l in self.map.outputs.iter().filter(|l| only_on(l)) {
            if let Ok(k) = key_of(&l.midi) {
                v.extend_from_slice(&[(k >> 8) as u8, k as u8, l.off.unwrap_or(self.map.options.led_off)]);
            }
        }
        v
    }

    /// Fresh connection: the controller's next position dump is taken as-is.
    pub fn reset_connection(&mut self) {
        self.takeover.clear();
        self.fourteen.clear();
        self.running_status = None;
        self.partial.clear();
        self.leds_sent.clear();
        self.shift = false;
        self.touch = [false; MAX_DECKS];
        self.held.clear();
        self.jog_measure = None;
        for k in std::mem::take(&mut self.told) {
            let mut p = k.split('/');
            let control = p.next().unwrap_or("").to_string();
            let deck = p.next().and_then(|d| d.parse().ok()).unwrap_or(0);
            self.events.push(CtlEvent::Pickup { control, deck, hardware: None, value: 0.0 });
        }
    }

    /// [ctlview] A fresh connection; `playing`: a deck plays, so nothing may jump to where the hardware stands.
    pub fn connected(&mut self, playing: bool) {
        self.reset_connection();
        self.pickup_all = playing;
    }

    /// [ctlview] What is held on the controller, let go: it went away (a hand on the jog would keep the deck stopped).
    pub fn release_held(&mut self, snap: &Snapshot) -> Vec<Command> {
        let mut out = Vec::new();
        for (st, d1) in std::mem::take(&mut self.held) {
            let (c, _, _) = self.map_inner(&[st, d1, 0], snap);
            out.extend(c);
            out.append(&mut self.extra);
        }
        self.jog_measure = None;
        out
    }

    /// [ctlview] Count the jog's ticks for one turn. `false`: stop, and the ticks counted.
    pub fn measure_jog(&mut self, on: bool) -> Option<f64> {
        let was = self.jog_measure;
        self.jog_measure = on.then_some(0.0);
        was.map(f64::abs)
    }
    pub fn jog_measured(&self) -> Option<f64> {
        self.jog_measure.map(f64::abs)
    }
    pub fn set_jog_ticks(&mut self, ticks: f64) {
        self.map.options.jog_ticks_per_rev = ticks;
    }

    /// Something other than the controller changed a value the controller also owns: the control
    /// must pass through the new value before it takes effect again (soft takeover).
    pub fn note_external(&mut self, cmd: &Command) {
        let key = match *cmd {
            Command::Pitch { deck, .. } | Command::Sync { deck } => deck_tkey("deck.pitch", deck),
            Command::Volume { deck, .. } => deck_tkey("deck.volume", deck),
            Command::Eq { deck, band, .. } => deck_tkey(
                match band {
                    EqBand::Low => "deck.eq_low",
                    EqBand::Mid => "deck.eq_mid",
                    EqBand::High => "deck.eq_high",
                },
                deck,
            ),
            Command::Filter { deck, .. } => deck_tkey("deck.filter", deck),
            Command::Trim { deck, .. } => deck_tkey("deck.trim", deck),
            Command::Colour { deck, .. } => deck_tkey("colour.param", deck),
            Command::FxDepth { unit, .. } => format!("fx.depth/{unit}"),
            Command::Crossfader { .. } => "crossfader".into(),
            Command::MasterVolume { .. } => "master_volume".into(),
            Command::HeadphoneVolume { .. } => "headphone_volume".into(),
            Command::CueMix { .. } => "cue_mix".into(),
            Command::SamplerVolume { .. } => "sampler.volume".into(),
            _ => return,
        };
        let t = self.takeover.entry(key).or_default();
        if t.last_hw.is_some() {
            t.needs_pickup = true;
        }
    }

    /// Feed raw bytes (any number of messages, running status allowed). Returns the commands.
    pub fn feed(&mut self, bytes: &[u8], snap: &Snapshot) -> Vec<Command> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue; // realtime
            }
            if b >= 0xF0 {
                self.running_status = None;
                self.partial.clear();
                continue;
            }
            if b & 0x80 != 0 {
                self.running_status = Some(b);
                self.partial.clear();
                self.partial.push(b);
                continue;
            }
            let Some(st) = self.running_status else { continue };
            if self.partial.is_empty() {
                self.partial.push(st);
            }
            self.partial.push(b);
            let need = match st & 0xF0 {
                0xC0 | 0xD0 => 1,
                _ => 2,
            };
            if self.partial.len() == 1 + need {
                let msg = std::mem::take(&mut self.partial);
                let (cmd, note, hit) = self.map_inner(&msg, snap);
                self.record(&msg, cmd.as_ref(), note, hit);
                if let Some(c) = cmd {
                    out.push(c);
                }
                out.append(&mut self.extra);
            }
        }
        out
    }

    fn record(&mut self, msg: &[u8], cmd: Option<&Command>, note: Option<String>, hit: Option<usize>) {
        if self.log.len() >= LOG_LEN {
            self.log.pop_front();
        }
        let command = cmd.and_then(|c| serde_json::to_value(c).ok());
        self.log.push_back(MidiLogEntry { bytes: hex(msg), command: command.clone(), note: note.clone() });
        self.seq += 1;
        let b = hit.and_then(|i| self.map.inputs.get(i));
        let value = if msg[0] & 0xF0 == 0x80 { 0 } else { msg.get(2).or(msg.get(1)).copied().unwrap_or(0) };
        let control = {
            let k = msg_key(msg[0], msg.get(1).copied().unwrap_or(0));
            hex(&[(k >> 8) as u8, k as u8])
        };
        if self.monitor.len() >= MONITOR_LEN {
            self.monitor.pop_front();
        }
        self.monitor.push_back(MonitorEntry {
            seq: self.seq,
            bytes: hex(msg),
            control,
            value,
            label: b.map(|b| b.label.clone()).unwrap_or_default(),
            action: b.map(|b| b.action.clone()),
            deck: b.and_then(|b| b.deck).and_then(|d| self.map.route(d)),
            command,
            note,
        });
    }

    /// Monitor entries after `since` (seq).
    pub fn monitor_since(&self, since: u64) -> Vec<MonitorEntry> {
        self.monitor.iter().filter(|e| e.seq > since).cloned().collect()
    }

    /// [zerocopy] Whether `take_events` would return anything (the app polls this, not the JSON).
    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// Controller requests the app carries out (load, browse).
    pub fn take_events(&mut self) -> Vec<CtlEvent> {
        std::mem::take(&mut self.events)
    }

    // ------------------------------------------------------------------ MIDI learn

    pub fn learn_arm(&mut self, target: LearnTarget) -> Result<(), String> {
        let info = action_info(&target.action).ok_or_else(|| format!("unknown action \"{}\"", target.action))?;
        if info.deck && target.deck.is_none() {
            return Err(format!("\"{}\" needs a deck", target.action));
        }
        if !info.param.is_empty() && target.params.get(info.param).is_none() && info.param != "mode" {
            return Err(format!("\"{}\" needs \"{}\"", target.action, info.param));
        }
        self.learn = Some(target);
        self.learned = None;
        self.refine = None;
        Ok(())
    }

    pub fn learn_cancel(&mut self) {
        self.learn = None;
        self.refine = None;
    }

    pub fn learn_state(&self) -> Value {
        json!({"armed": self.learn, "result": self.learned})
    }

    /// Replace the bindings list (an edit from the app: delete, change, undo). Bumps the revision.
    pub fn set_inputs(&mut self, inputs: Vec<Binding>) -> Result<(), String> {
        let mut m = self.map.clone();
        m.inputs = inputs;
        m.validate()?;
        self.map = m;
        self.reindex();
        self.fourteen.clear();
        self.revision += 1;
        Ok(())
    }

    fn controller_deck(&self, summit: u8) -> u8 {
        (0..self.map.decks.max(2)).find(|&c| self.map.route(c) == Some(summit)).unwrap_or(summit)
    }

    /// A message while learn is armed or refining. Some(..) = consumed.
    fn learn_message(&mut self, status: u8, d1: u8, d2: u8) -> Option<Out> {
        let kind = status & 0xF0;
        let key = msg_key(status, d1);
        // Refining the binding just learned?
        if let Some(r) = self.refine.as_mut() {
            if Some(key) == r.lsb_key {
                let i = r.index;
                self.refine = None;
                let b = &mut self.map.inputs[i];
                b.enc = Encoding::Abs14;
                b.lsb = Some(hex(&[status, d1]));
                let b = b.clone();
                if let Some(l) = self.learned.as_mut() {
                    l.binding = b;
                    l.refined = Some("14-bit (MSB + LSB)".into());
                }
                self.reindex();
                self.revision += 1;
                return Some((None, Some("learn: 14-bit pair".into())));
            }
            if key == r.key && self.map.inputs[r.index].enc.is_relative() {
                if (0x30..=0x50).contains(&d2) {
                    r.near_centre += 1;
                } else if d2 < 0x10 || d2 > 0x70 {
                    r.near_zero += 1;
                }
                let enc = if r.near_centre > r.near_zero { Encoding::RelOffset } else { Encoding::RelTwos };
                let i = r.index;
                if self.map.inputs[i].enc != enc {
                    self.map.inputs[i].enc = enc;
                    if let Some(l) = self.learned.as_mut() {
                        l.binding.enc = enc;
                        l.refined = Some(format!("{enc:?}"));
                    }
                    self.revision += 1;
                }
                return None; // and run it
            }
            if key != r.key {
                self.refine = None;
            }
        }
        let target = self.learn.clone()?;
        if !(kind == 0x90 || kind == 0x80 || kind == 0xB0) {
            return None;
        }
        let info = action_info(&target.action)?;
        // Buttons are learned on the press; a release (or a fader at zero) is not a choice.
        if kind == 0x80 || (kind == 0x90 && d2 == 0) {
            return Some((None, Some("learn: waiting for a press".into())));
        }
        let enc = match info.kind {
            ActionKind::Button => Encoding::Button,
            ActionKind::Absolute => {
                if kind == 0xB0 {
                    Encoding::Abs7
                } else {
                    Encoding::Button
                }
            }
            ActionKind::Relative => {
                if (0x30..=0x50).contains(&d2) {
                    Encoding::RelOffset
                } else {
                    Encoding::RelTwos
                }
            }
        };
        let midi = hex(&[(key >> 8) as u8, key as u8]);
        let label = if target.label.is_empty() {
            let d = target.deck.map(|d| format!(" {}", (b'A' + d) as char)).unwrap_or_default();
            format!("{}{d}", info.en)
        } else {
            target.label.clone()
        };
        let binding = Binding {
            midi: midi.clone(),
            lsb: None,
            enc,
            layer: target.layer,
            deck: target.deck.map(|d| self.controller_deck(d)),
            action: target.action.clone(),
            params: target.params.clone(),
            label: label.clone(),
            note: None,
            invert: false,
            takeover: None,
            scale: None,
            press_only: false,
        };
        // Replace what was on this control in the same layer (or any layer, for Any).
        let mut replaced = Vec::new();
        let layer = target.layer;
        self.map.inputs.retain(|b| {
            let same = key_of(&b.midi).ok() == Some(key)
                && (b.layer == layer || b.layer == Layer::Any || layer == Layer::Any);
            if same {
                replaced.push(b.clone());
            }
            !same
        });
        self.map.inputs.push(binding.clone());
        let index = self.map.inputs.len() - 1;
        self.reindex();
        self.learn = None;
        self.revision += 1;
        let lsb_key = (kind == 0xB0 && d1 < 0x20 && info.kind == ActionKind::Absolute).then(|| msg_key(status, d1 + 0x20));
        self.refine = Some(Refine { index, key, lsb_key, near_centre: 0, near_zero: 0 });
        self.learned = Some(LearnResult { binding, replaced, refined: None });
        Some((None, Some(format!("learned: {midi} → {label}"))))
    }

    // ------------------------------------------------------------------ mapping

    /// Map one complete message (also logs nothing: `feed` logs).
    pub fn map_message(&mut self, msg: &[u8], snap: &Snapshot) -> Out {
        let (c, n, _) = self.map_inner(msg, snap);
        (c, n)
    }

    fn map_inner(&mut self, msg: &[u8], snap: &Snapshot) -> (Option<Command>, Option<String>, Option<usize>) {
        let status = msg[0];
        let d1 = msg.get(1).copied().unwrap_or(0);
        let mut d2 = msg.get(2).copied().unwrap_or(0);
        let kind = status & 0xF0;
        if kind == 0x80 {
            d2 = 0;
        }
        if self.learn.is_some() || self.refine.is_some() {
            if let Some((c, n)) = self.learn_message(status, d1, d2) {
                return (c, n, None);
            }
        }
        if matches!(kind, 0x80 | 0x90 | 0xA0 | 0xB0) {
            let key = msg_key(status, d1);
            let want = if self.shift { Layer::Shift } else { Layer::Normal };
            let hit = self.index.get(&key).and_then(|v| {
                v.iter().copied().find(|&i| self.map.inputs[i].layer == want).or_else(|| {
                    v.iter().copied().find(|&i| self.map.inputs[i].layer == Layer::Any)
                })
            });
            if let Some(i) = hit {
                let (c, n) = self.exec(i, d2, snap, false);
                return (c, n, Some(i));
            }
            if kind == 0xB0 {
                if let Some(&i) = self.lsb_index.get(&key) {
                    let (c, n) = self.exec(i, d2, snap, true);
                    return (c, n, Some(i));
                }
            }
        }
        let (c, n) = self.fallback(status, d2);
        (c, n, None)
    }

    fn fallback(&self, status: u8, d2: u8) -> Out {
        let st = if status & 0xF0 == 0x80 { 0x90 | (status & 0x0F) } else { status };
        let s = format!("{st:02X}");
        for f in &self.map.fallbacks {
            let p = f.status.as_bytes();
            let sb = s.as_bytes();
            let ok = p.len() == 2 && (0..2).all(|i| p[i] == b'*' || p[i].eq_ignore_ascii_case(&sb[i]));
            if ok {
                if f.press_only && d2 == 0 {
                    return (None, None);
                }
                return (None, Some(format!("unmapped: {}", f.label)));
            }
        }
        (None, Some(format!("unmapped: {s}")))
    }

    fn absolute(&mut self, key: String, hw: f64, engine: f64, thr: f64, enabled: bool, heard: bool) -> Result<(), String> {
        let live = self.live;
        let first = self.pickup_all || (live && heard);
        let t = self.takeover.entry(key).or_insert(Takeover { last_hw: None, needs_pickup: first });
        let accept = if !enabled || !t.needs_pickup || (live && !heard) {
            true
        } else {
            let near = (hw - engine).abs() <= thr;
            let crossed = t.last_hw.map(|p| (p - engine).signum() != (hw - engine).signum()).unwrap_or(false);
            near || crossed
        };
        t.last_hw = Some(hw);
        if accept {
            t.needs_pickup = false;
            Ok(())
        } else {
            Err(format!("soft takeover: waiting (control {hw:.3}, engine {engine:.3})"))
        }
    }

    /// Run binding `i` with value `d2` (`lsb` = this is the binding's 14-bit LSB message).
    fn exec(&mut self, i: usize, d2: u8, snap: &Snapshot, lsb: bool) -> Out {
        let b = self.map.inputs[i].clone();
        let press = d2 > 0;
        let note = b.note.clone();
        let action = b.action.as_str();
        let Some(info) = action_info(action) else { return (None, Some(format!("unknown action {action}"))) };
        let deck = match b.deck {
            Some(cd) => match self.map.route(cd) {
                Some(sd) if (sd as usize) < snap.decks.len().min(MAX_DECKS) => Some(sd),
                _ => return (None, Some(format!("controller deck {} is not routed to a Summit deck (routing, or the engine has {} decks)", cd + 1, snap.decks.len()))),
            },
            None => None,
        };
        if info.deck && deck.is_none() {
            return (None, Some(format!("{}: no deck", b.label)));
        }
        let d = deck.unwrap_or(0);
        let ds = &snap.decks[d as usize];
        // A pad's own message tells the mode too (chosen before Summit was opened).
        if let (true, Ok(k)) = (press && action != "app.pad_mode", key_of(&b.midi)) {
            if (0x97..=0x9E).contains(&(k >> 8)) && k & 0xFF < 0x80 && self.map.inputs.iter().any(|x| x.action == "app.pad_mode") {
                self.pads(b.deck, d, crate::controller::rekordbox::PAD_MODES[(k as usize >> 4) & 7], false);
            }
        }
        let param = |k: &str| b.params.get(k).and_then(|v| v.as_f64());
        let both_edges = matches!(action, "shift" | "deck.cue" | "deck.jog_touch" | "none" | "ignore" | "fx.on_hold" | "fx.pad" | "fx.xpad_touch" | "deck.slip_reverse" | "sampler.pad");
        if info.kind == ActionKind::Button && !both_edges && !press {
            return (None, None);
        }
        if both_edges {
            if let Ok(k) = key_of(&b.midi) {
                let m = ((k >> 8) as u8, k as u8);
                self.held.retain(|h| *h != m);
                if press {
                    self.held.push(m);
                }
            }
        }
        if self.jog_measure.is_some() && action == "deck.jog_touch" && press {
            return (None, Some("measuring the jog wheel".into()));
        }
        if self.leave_levels && b.params.get("unit_own").is_some() {
            return (None, Some("left to the unit".into()));
        }
        let cmd = |c: Command| (Some(c), note.clone());
        match action {
            "shift" => {
                self.shift = d2 >= 0x40;
                (None, Some(format!("shift {}", if self.shift { "held" } else { "released" })))
            }
            "vinyl_toggle" => {
                self.vinyl = !self.vinyl;
                (None, Some(format!("vinyl (scratch) mode {}", if self.vinyl { "on" } else { "off" })))
            }
            "none" => {
                if b.press_only && !press {
                    (None, None)
                } else {
                    (None, Some(format!("unmapped: {}", b.label)))
                }
            }
            "ignore" => (None, Some(b.label.clone())),
            "fx.select" => {
                let u = fx_unit(&b.params);
                let kind = match fx_kind(&b.params) {
                    Ok(k) => k,
                    Err(n) => return (None, Some(n)),
                };
                self.fx_position(u, &b.params);
                cmd(Command::FxSelect { unit: u, kind })
            }
            "fx.next" | "fx.previous" => {
                let u = fx_unit(&b.params);
                let n = FX_CYCLE.len();
                let at = FX_CYCLE.iter().position(|k| *k == snap.fx[u as usize].kind);
                let i = match (at, action == "fx.next") {
                    (Some(i), true) => (i + 1) % n,
                    (Some(i), false) => (i + n - 1) % n,
                    (None, _) => 0,
                };
                self.fx_position(u, &Value::Null);
                cmd(Command::FxSelect { unit: u, kind: FX_CYCLE[i] })
            }
            "fx.on_toggle" if b.params.get("channel").is_some() => {
                // DDJ-FLX4: its channel switch decides which messages it sends, so the unit goes to that channel.
                let u = fx_unit(&b.params);
                let ch = crate::fx::channel_from_client(param("channel").unwrap_or(0.0) as u64);
                let on = Command::FxOn { unit: u, on: !snap.fx[u as usize].on };
                if snap.fx[u as usize].channel == ch {
                    return cmd(on);
                }
                self.extra.push(on);
                cmd(Command::FxChannel { unit: u, channel: ch })
            }
            "deck.slip_toggle" => cmd(Command::Slip { deck: d, on: !ds.slip }),
            "deck.slip_reverse" => cmd(Command::SlipReverse { deck: d, on: press }),
            "deck.reverse_toggle" => cmd(Command::Reverse { deck: d, on: !ds.reverse }),
            "deck.pitch_reset" => {
                let c = Command::Pitch { deck: d, value: 0.0 };
                self.note_external(&c); // the slider takes over again once it passes 0 %
                cmd(c)
            }
            "deck.memory_set" => cmd(Command::MemoryCue { deck: d, action: crate::command::MemoryAction::Set, seconds: None }),
            "deck.memory_delete" => cmd(Command::MemoryCue { deck: d, action: crate::command::MemoryAction::Delete, seconds: None }),
            "deck.call_cue" => cmd(Command::CallCue { deck: d, direction: if param("direction").unwrap_or(1.0) < 0.0 { -1 } else { 1 } }),
            "deck.xf_assign" => match serde_json::from_value(b.params.get("side").cloned().unwrap_or(Value::Null)) {
                Ok(side) => cmd(Command::CrossfaderAssign { deck: d, side }),
                Err(_) => (None, Some("crossfader assign: bad side".into())),
            },
            "app.zoom" => {
                let delta = self.rel_delta(&b, d2);
                if delta != 0.0 {
                    self.events.push(CtlEvent::Zoom { delta: delta.round() as i32 });
                }
                (None, Some(format!("zoom {delta:+}")))
            }
            "fx.on_toggle" | "fx.on_hold" | "fx.beat_down" | "fx.beat_up" | "fx.channel" | "fx.part_toggle"
            | "fx.pad" | "colour.select" | "deck.stem_toggle" | "deck.stem_solo" | "deck.stem_reset" => {
                match fx_button(action, &b.params, d, press, snap) {
                    Ok(c) => cmd(c),
                    Err(n) => (None, Some(n)),
                }
            }
            "sampler.pad" | "sampler.stop" => {
                let mut slot = crate::sampler::pad_slot(snap.sampler.bank, b.deck.unwrap_or(0), param("index").unwrap_or(0.0) as u8);
                if action == "sampler.pad" {
                    // (Let go in another bank: the slot it was pressed on.)
                    if press {
                        self.sampler_down.insert(i, slot);
                    } else {
                        slot = self.sampler_down.remove(&i).unwrap_or(slot);
                    }
                }
                cmd(if action == "sampler.pad" { Command::SamplerPad { slot, down: press, deck: d } } else { Command::SamplerStop { slot } })
            }
            "sampler.bank" => {
                let n = crate::sampler::BANKS as i32;
                let dir = if param("dir").unwrap_or(1.0) < 0.0 { -1 } else { 1 };
                cmd(Command::SamplerBank { bank: (snap.sampler.bank as i32 + dir).rem_euclid(n) as u8 })
            }
            "sampler.cue_toggle" => cmd(Command::SamplerCue { on: !snap.sampler.cue }),
            "fx.xpad_touch" => {
                let u = fx_unit(&b.params);
                let was = &mut self.xpad_was_on[u as usize];
                if press {
                    was.get_or_insert(snap.fx[u as usize].on);
                    cmd(Command::FxOn { unit: u, on: true })
                } else if was.take() == Some(true) {
                    (None, Some("it was on before: it stays on".into()))
                } else {
                    cmd(Command::FxOn { unit: u, on: false })
                }
            }
            "fx.band_toggle" => {
                let bit = match b.params.get("band").and_then(|v| v.as_str()) {
                    Some("low") => 1,
                    Some("mid") => 2,
                    Some("hi") => 4,
                    _ => return (None, Some("no band".into())),
                };
                let u = fx_unit(&b.params);
                let left = snap.fx[u as usize].bands ^ bit;
                cmd(Command::FxBands { unit: u, bands: if left == 0 { crate::fx::ALL_BANDS } else { left } })
            }
            "fx.quantize_toggle" => cmd(Command::FxQuantize { on: !snap.fx[0].quantize }),
            "fx.tempo_auto" => {
                self.taps.clear();
                cmd(Command::FxTempo { bpm: 0.0 })
            }
            "fx.tap" => {
                let now = std::time::Instant::now();
                if self.taps.last().is_some_and(|t| (now - *t).as_secs_f64() > 2.5) {
                    self.taps.clear();
                }
                if self.taps.len() >= 8 {
                    self.taps.remove(0);
                }
                self.taps.push(now);
                let s = (now - self.taps[0]).as_secs_f64();
                if s <= 0.0 {
                    return (None, Some("tap again".into()));
                }
                cmd(Command::FxTempo { bpm: (60.0 * (self.taps.len() - 1) as f64 / s).clamp(20.0, 400.0) })
            }
            "deck.play_toggle" => cmd(Command::TogglePlay { deck: d }),
            "deck.play" => cmd(Command::Play { deck: d }),
            "deck.pause" => cmd(Command::Pause { deck: d }),
            "deck.cue" => cmd(Command::Cue { deck: d, down: press }),
            "deck.start" => cmd(Command::Seek { deck: d, seconds: 0.0 }),
            "deck.eject" => cmd(Command::Eject { deck: d }),
            "deck.sync" => {
                let c = Command::Sync { deck: d };
                self.note_external(&c);
                cmd(c)
            }
            "deck.sync_toggle" => {
                let c = Command::SyncMode { deck: d, on: !ds.synced };
                self.note_external(&Command::Sync { deck: d });
                cmd(c)
            }
            "deck.master" => cmd(Command::Master { deck: d }),
            "deck.keylock_toggle" => cmd(Command::Keylock { deck: d, on: !ds.keylock }),
            "deck.key_sync_toggle" => cmd(Command::KeySync { deck: d, on: !ds.key_sync }),
            "deck.pitch_range_cycle" => {
                let own: Vec<f64> = b.params.get("ranges").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                let ranges: &[f64] = if own.is_empty() { &PITCH_RANGES } else { &own };
                let next = ranges.iter().copied().find(|&r| r > ds.pitch_range + 1e-9).unwrap_or(ranges[0]);
                cmd(Command::PitchRange { deck: d, percent: next })
            }
            "deck.key_shift" => {
                let s = param("semitones").unwrap_or(0.0);
                // `toggle`: the lit pad again goes back to the track's own key (as the XDJ-AZ's pads).
                let back = b.params.get("toggle").is_some() && (ds.key_shift - s).abs() < 1e-6;
                cmd(Command::KeyShift { deck: d, semitones: if back { 0.0 } else { s } })
            }
            "deck.jog_touch" => {
                self.touch[d as usize] = press;
                if self.vinyl {
                    cmd(Command::JogTouch { deck: d, down: press })
                } else {
                    (None, Some("jog touch ignored: vinyl mode off".into()))
                }
            }
            "deck.hotcue" | "deck.hotcue_clear" => {
                let index = param("index").unwrap_or(0.0) as u8;
                if index > 7 {
                    return (None, Some(format!("hot cue {} out of range", index + 1)));
                }
                let action = if action == "deck.hotcue_clear" {
                    HotcueAction::Clear
                } else if ds.hotcues[index as usize].is_nan() {
                    HotcueAction::Set
                } else {
                    HotcueAction::Trigger
                };
                cmd(Command::Hotcue { deck: d, index, action, seconds: None })
            }
            "deck.loop" => {
                let beats = param("beats").unwrap_or(4.0);
                if ds.loop_beats == beats {
                    (Some(Command::Loop { deck: d, beats: 0.0 }), Some("same loop pad: exit loop".into()))
                } else {
                    cmd(Command::Loop { deck: d, beats })
                }
            }
            "deck.loop_in" => cmd(Command::LoopIn { deck: d }),
            "deck.loop_out" => cmd(Command::LoopOut { deck: d }),
            "deck.reloop" => cmd(Command::Reloop { deck: d }),
            "deck.loop_halve" | "deck.loop_double" => {
                if !(ds.loop_beats > 0.0) {
                    return (None, Some("no beat loop active".into()));
                }
                let beats = if action == "deck.loop_halve" {
                    (ds.loop_beats / 2.0).max(1.0 / 32.0)
                } else {
                    (ds.loop_beats * 2.0).min(64.0)
                };
                cmd(Command::Loop { deck: d, beats })
            }
            "deck.beat_jump" => cmd(Command::BeatJump { deck: d, beats: param("beats").unwrap_or(4.0) }),
            "deck.quantize_toggle" => cmd(Command::Quantize { deck: d, on: !ds.quantize }),
            "deck.pfl_toggle" => cmd(Command::Pfl { deck: d, on: !ds.pfl }),
            "headphone_mode_toggle" => {
                let mode = if snap.split { HeadphoneMode::Blend } else { HeadphoneMode::Split };
                cmd(Command::HeadphoneMode { mode })
            }
            "app.load" => {
                // Twice within half a second: instant double, from the tempo master, else the deck beside it (as the XDJ-AZ).
                let twice = self.loaded_at.replace((d, std::time::Instant::now())).is_some_and(|(p, t)| p == d && t.elapsed().as_millis() < 500);
                if twice && !snap.decks[d as usize].playing {
                    let from = match snap.master {
                        m if m >= 0 && m as u8 != d && snap.decks[m as usize].loaded => m as u8,
                        _ => d ^ 1,
                    };
                    if snap.decks[from as usize].loaded {
                        self.loaded_at = None;
                        self.events.push(CtlEvent::InstantDouble { deck: d, from });
                        return (None, Some(format!("LOAD twice: instant double from deck {}", (b'A' + from) as char)));
                    }
                }
                self.events.push(CtlEvent::Load { deck: d });
                (None, Some(format!("load to deck {}", (b'A' + d) as char)))
            }
            "app.browse_press" => {
                self.events.push(CtlEvent::BrowsePress);
                (None, Some("browse press".into()))
            }
            "app.pad_mode" => {
                let mode = b.params.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                self.pads(b.deck, d, mode, true);
                (None, Some(format!("pads: {}", mode.replace('_', " "))))
            }
            "app.back" => {
                self.events.push(CtlEvent::Back);
                (None, Some("back".into()))
            }
            "app.browse" => {
                let delta = self.rel_delta(&b, d2);
                if delta == 0.0 {
                    return (None, None);
                }
                self.events.push(CtlEvent::Browse { delta: delta.round() as i32 });
                (None, Some(format!("browse {delta:+}")))
            }
            "deck.jog" if self.jog_measure.is_some() => {
                let t = self.rel_delta(&b, d2);
                if let Some(n) = self.jog_measure.as_mut() {
                    *n += t;
                }
                (None, Some("measuring the jog wheel".into()))
            }
            "deck.jog" => {
                let delta = self.rel_delta(&b, d2) * ENGINE_TICKS_PER_REV / self.map.options.jog_ticks_per_rev;
                let mode = match b.params.get("mode").and_then(|v| v.as_str()).unwrap_or("auto") {
                    "seek" => JogMode::Seek,
                    "scratch" => JogMode::Scratch,
                    "nudge" => JogMode::Nudge,
                    _ => {
                        if self.vinyl && self.touch[d as usize] {
                            JogMode::Scratch
                        } else {
                            JogMode::Nudge
                        }
                    }
                };
                cmd(Command::Jog { deck: d, delta, mode })
            }
            _ => self.exec_absolute(&b, d, d2, snap, lsb),
        }
    }

    /// [ctlview] The pads of a controller deck are in `mode`. `pressed`: its button, even when it is that mode already.
    fn pads(&mut self, cd: Option<u8>, deck: u8, mode: &str, pressed: bool) {
        let Some(mode) = crate::controller::rekordbox::PAD_MODES.iter().find(|m| **m == mode) else { return };
        let now = &mut self.pad_mode[(cd.unwrap_or(0) as usize).min(MAX_DECKS - 1)];
        if pressed || *now != Some(*mode) {
            *now = Some(*mode);
            self.events.push(CtlEvent::PadMode { deck, mode: (*mode).into() });
        }
    }

    /// [ctlview] A Beat FX position: its frequency ranges and second knob go with it.
    fn fx_position(&mut self, unit: u8, p: &Value) {
        let bands = p.get("bands").and_then(|v| v.as_u64()).map(|b| b as u8);
        let param = p.get("param").and_then(|v| v.as_f64());
        let u = unit as usize;
        let set = bands.or(self.ranged[u].then_some(7)); // all ranges again after LOW CUT ECHO; else as the user set them
        self.ranged[u] = bands.is_some();
        if let Some(b) = set {
            self.extra.push(Command::FxBands { unit, bands: b });
        }
        if let Some(value) = param {
            self.extra.push(Command::FxParam { unit, value });
        }
    }

    /// A knob whose value belongs to the effect chosen: it takes over where that one stands, never jumping there.
    fn waiting(&mut self, key: String) -> String {
        self.takeover.entry(key.clone()).or_insert(Takeover { last_hw: None, needs_pickup: true });
        key
    }

    fn rel_delta(&self, b: &Binding, v: u8) -> f64 {
        let enc = if b.enc.is_relative() { b.enc } else { Encoding::RelTwos };
        let mut x = enc.delta(v) * b.scale.unwrap_or(1.0);
        if b.invert {
            x = -x;
        }
        x
    }

    fn exec_absolute(&mut self, b: &Binding, d: u8, d2: u8, snap: &Snapshot, lsb: bool) -> Out {
        let action = b.action.as_str();
        let pitch = action == "deck.pitch";
        let short = if pitch { "pitch" } else { action };
        // Raw value 0..1 (14-bit: also returns the "waiting" notes).
        let raw: f64 = match b.enc {
            Encoding::Abs14 => {
                let st = self.fourteen.entry(deck_tkey(action, d)).or_default();
                if lsb {
                    st.last_was_msb = false;
                    st.msb_only = false;
                    match st.msb {
                        Some(msb) => (((msb as u16) << 7) | d2 as u16) as f64 / 16383.0,
                        None => return (None, Some(format!("{short} LSB before any MSB"))),
                    }
                } else {
                    if st.last_was_msb {
                        st.msb_only = true;
                    }
                    st.last_was_msb = true;
                    st.msb = Some(d2);
                    if st.msb_only {
                        ((d2 as u16) << 7) as f64 / 16383.0
                    } else {
                        return (None, Some(format!("{short} MSB (waiting for LSB)")));
                    }
                }
            }
            Encoding::Button => {
                if d2 > 0 {
                    1.0
                } else {
                    0.0
                }
            }
            _ => d2 as f64 / 127.0,
        };
        let raw = if b.invert { 1.0 - raw } else { raw };
        let v = if pitch { raw * 2.0 - 1.0 } else { raw };
        let ds = &snap.decks[d as usize];
        let mut more: Vec<Command> = Vec::new();
        let (c, engine, key) = match action {
            "deck.pitch" => (Command::Pitch { deck: d, value: v }, ds.pitch, deck_tkey(action, d)),
            "deck.volume" => (Command::Volume { deck: d, value: v }, ds.volume, deck_tkey(action, d)),
            // The knob's middle is the automatic gain alone. Wherever the knob stands when it is first
            // touched, it takes over only once it passes the trim in use: loudness never jumps.
            "deck.trim" => {
                self.takeover.entry(deck_tkey(action, d)).or_insert(Takeover { last_hw: None, needs_pickup: true });
                let v = if (v - 0.5).abs() < 0.012 { 0.5 } else { v };
                (Command::Trim { deck: d, db: trim_from_knob(v), knob: true }, trim_to_knob(ds.trim_db), deck_tkey(action, d))
            }
            "deck.eq_low" => (Command::Eq { deck: d, band: EqBand::Low, value: v }, ds.eq[0], deck_tkey(action, d)),
            "deck.eq_mid" => (Command::Eq { deck: d, band: EqBand::Mid, value: v }, ds.eq[1], deck_tkey(action, d)),
            "deck.eq_high" => (Command::Eq { deck: d, band: EqBand::High, value: v }, ds.eq[2], deck_tkey(action, d)),
            "deck.filter" => (Command::Filter { deck: d, value: v }, ds.filter, deck_tkey(action, d)),
            "colour.param" => (Command::Colour { deck: d, value: v }, snap.colour.value[d as usize], deck_tkey(action, d)),
            // [ctlview] PART ISO: the EQ knobs are the parts' levels. The middle and everything above it is the whole
            // part (the detent leaves the track alone), all the way down is silence.
            "deck.part_level" => {
                let part = b.params.get("part").and_then(|v| v.as_u64()).unwrap_or(1) as u8 & 15;
                let level = (v * 2.0).min(1.0);
                let mut it = (0..4u8).filter(|k| part & (1 << k) != 0);
                let first = it.next().unwrap_or(0);
                // Levels only: a part muted with its button stays muted.
                let c = |stem: u8| {
                    let on = ds.stems.on[stem as usize];
                    let action = if on { crate::stems::StemAction::On } else { crate::stems::StemAction::Off };
                    Command::Stem { deck: d, stem, action, level: Some(level) }
                };
                more.extend(it.map(c));
                (c(first), (ds.stems.level[first as usize] as f64) / 2.0, format!("deck.part_level/{d}/{part}"))
            }
            "fx.depth" => {
                let u = fx_unit(&b.params);
                (Command::FxDepth { unit: u, value: v }, snap.fx[u as usize].depth, format!("fx.depth/{u}"))
            }
            "fx.param" => {
                let u = fx_unit(&b.params);
                let f = &snap.fx[u as usize];
                (Command::FxParam { unit: u, value: v }, f.param, self.waiting(format!("fx.param/{u}/{}", f.kind.name())))
            }
            "fx.xpad" => {
                let u = fx_unit(&b.params);
                let f = &snap.fx[u as usize];
                if !f.kind.uses_time() {
                    return (Some(Command::FxDepth { unit: u, value: v }), None);
                }
                let list = f.kind.beat_list();
                let beats = list[((v * list.len() as f64) as usize).min(list.len() - 1)];
                if f.ms == 0.0 && f.beats == beats {
                    return (None, None);
                }
                return (Some(Command::FxBeats { unit: u, beats }), None);
            }
            "colour.parameter" => {
                let k = snap.colour.kind;
                (Command::ColourParam { kind: k, value: v }, snap.colour.param, self.waiting(format!("colour.parameter/{}", k.name())))
            }
            "crossfader" => (Command::Crossfader { value: v }, snap.crossfader, action.into()),
            "master_volume" => (Command::MasterVolume { value: v }, snap.master_volume, action.into()),
            "headphone_volume" => (Command::HeadphoneVolume { value: v }, snap.headphone_volume, action.into()),
            "sampler.volume" => (Command::SamplerVolume { value: v }, snap.sampler.volume, action.into()),
            "cue_mix" => (Command::CueMix { value: v }, snap.cue_mix, action.into()),
            _ => return (None, Some(format!("unhandled action {action}"))),
        };
        let thr = if pitch { self.map.options.pitch_takeover } else { self.map.options.takeover };
        let heard = heard(&c, snap);
        let waiting = |hardware| CtlEvent::Pickup {
            control: key.split('/').next().unwrap_or("").to_string(),
            deck: match c {
                Command::FxDepth { unit, .. } | Command::FxParam { unit, .. } => unit,
                _ => c.deck().unwrap_or(0),
            },
            hardware,
            value: engine,
        };
        let waited = self.told.contains(&key);
        let r = self.absolute(key.clone(), v, engine, thr, b.takeover.unwrap_or(true) || action == "deck.trim", heard);
        if self.live && (r.is_err() || waited) {
            // Only the newest per control: a fast fader must not fill the queue.
            let e = waiting(r.is_err().then_some(v));
            let same = |x: &CtlEvent| matches!((x, &e), (CtlEvent::Pickup { control: a, deck: b, .. }, CtlEvent::Pickup { control: c, deck: d, .. }) if a == c && b == d);
            self.events.retain(|x| !same(x));
            self.events.push(e);
            self.told.retain(|k| *k != key);
            if r.is_err() {
                self.told.push(key);
            }
        }
        match r {
            Ok(()) => {
                self.extra.append(&mut more);
                (Some(c), b.note.clone())
            }
            Err(n) => (None, Some(n)),
        }
    }

    // ------------------------------------------------------------------ LEDs

    /// LEDs as they should be now: (status, data1, value).
    pub fn leds(&self, snap: &Snapshot) -> Vec<(u8, u8, u8)> {
        let o = &self.map.options;
        let mut v = Vec::with_capacity(self.map.outputs.len());
        for l in &self.map.outputs {
            let Ok(k) = key_of(&l.midi) else { continue };
            let deck = match l.deck {
                Some(cd) => match self.map.route(cd) {
                    Some(sd) if (sd as usize) < snap.decks.len().min(MAX_DECKS) => Some(sd as usize),
                    _ => continue,
                },
                None => None,
            };
            let s = &snap.decks[deck.unwrap_or(0)];
            let p = |k: &str| l.params.get(k).and_then(|v| v.as_f64());
            let on = match l.state.as_str() {
                "vinyl" => self.vinyl,
                "sampler.pad" => crate::sampler::pad_light(snap, crate::sampler::pad_slot(snap.sampler.bank, l.deck.unwrap_or(0), p("index").unwrap_or(0.0) as u8)),
                "sampler.cue" => snap.sampler.cue,
                "pad_mode" => match self.pad_mode[(l.deck.unwrap_or(0) as usize).min(MAX_DECKS - 1)] {
                    Some(m) => l.params.get("mode").and_then(|v| v.as_str()) == Some(m),
                    None => continue, // not known yet: the unit's lights stay as they are
                },
                "shift" => self.shift,
                "deck.playing" => s.playing,
                "deck.at_cue" => s.loaded && (s.position - s.cue_point).abs() < 0.02 && !s.playing,
                "deck.synced" => s.synced,
                "deck.pfl" => s.pfl,
                "deck.keylock" => s.keylock,
                "deck.loaded" => s.loaded,
                "deck.master" => s.master,
                "deck.quantize" => s.quantize,
                "deck.key_sync" => s.key_sync,
                "deck.slip" => s.slip,
                "deck.reverse" => s.reverse,
                "deck.pitch_off_zero" => s.loaded && s.pitch.abs() > 1e-6,
                "deck.key_shift" => s.loaded && (s.key_shift - p("semitones").unwrap_or(0.0)).abs() < 1e-6,
                "deck.loop_active" => !s.loop_start.is_nan(),
                "deck.hotcue" => {
                    let i = p("index").unwrap_or(0.0) as usize;
                    i < 8 && !s.hotcues[i].is_nan()
                }
                "deck.loop" => s.loop_beats == p("beats").unwrap_or(-1.0),
                "fx.on" | "fx.band" | "fx.quantize" | "fx.tempo" | "fx.channel" | "fx.part" | "fx.kind" | "fx.pad" | "colour.kind" | "deck.stem_on" => {
                    fx_led(&l.state, &l.params, deck.unwrap_or(0), snap)
                }
                _ => continue,
            };
            let val = if on { l.on.unwrap_or(o.led_on) } else { l.off.unwrap_or(o.led_off) };
            v.push(((k >> 8) as u8, k as u8, val));
        }
        v
    }

    /// Bytes for LEDs that changed since last time (all of them when `force`).
    pub fn led_updates(&mut self, snap: &Snapshot, force: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for (st, n, val) in self.leds(snap) {
            let k = ((st as u16) << 8) | n as u16;
            // A state light: nothing until it is first lit, and its "off" once.
            if self.only_on.contains(&k) && val == self.map.options.led_off && matches!(self.leds_sent.get(&k), None | Some(0)) {
                continue;
            }
            if force || self.leds_sent.get(&k) != Some(&val) {
                out.extend_from_slice(&[st, n, val]);
                self.leds_sent.insert(k, val);
            }
        }
        out
    }
}

// ------------------------------------------------------------------ [fx]

/// [ctlview] Whether a jump of what `c` sets could be heard (in the room or the headphones).
fn heard(c: &Command, s: &Snapshot) -> bool {
    let runs = |d: usize| s.decks.get(d).is_some_and(|x| x.playing || x.running);
    let through = |d: usize| {
        let x = &s.decks[d];
        x.volume > 0.0 && !(x.xf_assign == 0 && s.crossfader >= 0.999) && !(x.xf_assign == 2 && s.crossfader <= 0.001)
    };
    let any = |f: &dyn Fn(usize) -> bool| (0..s.decks.len()).any(|d| runs(d) && f(d));
    match *c {
        Command::Volume { deck, .. } => {
            let x = &s.decks[deck as usize];
            runs(deck as usize) && !(x.xf_assign == 0 && s.crossfader >= 0.999) && !(x.xf_assign == 2 && s.crossfader <= 0.001)
        }
        Command::Pitch { deck, .. } => runs(deck as usize) || s.decks[deck as usize].synced,
        Command::Crossfader { .. } => any(&|d| s.decks[d].volume > 0.0 && s.decks[d].xf_assign != 1),
        Command::MasterVolume { .. } => any(&through),
        Command::HeadphoneVolume { .. } | Command::CueMix { .. } => any(&|_| true),
        Command::FxDepth { unit, .. } | Command::FxParam { unit, .. } => s.fx[unit as usize].on,
        Command::ColourParam { .. } => s.colour.kind != crate::fx::ColourKind::Off && any(&|_| true),
        _ => match c.deck() {
            Some(d) => runs(d as usize) && (through(d as usize) || s.decks[d as usize].pfl),
            None => true,
        },
    }
}

/// [ctlview] See `Runner::only_on`.
fn only_on(l: &super::map::Led) -> bool {
    l.params.get("only_on").and_then(|v| v.as_bool()).unwrap_or(false)
}

fn fx_unit(p: &Value) -> u8 {
    (p.get("unit").and_then(|v| v.as_u64()).unwrap_or(0) as usize).min(crate::fx::FX_UNITS - 1) as u8
}

fn fx_kind(p: &Value) -> Result<crate::fx::FxKind, String> {
    serde_json::from_value(p.get("kind").cloned().unwrap_or(Value::Null)).map_err(|_| format!("bad fx kind {:?}", p.get("kind")))
}

/// Beat FX / colour FX / stem buttons → a command.
fn fx_button(action: &str, p: &Value, d: u8, press: bool, snap: &Snapshot) -> Result<Command, String> {
    use crate::stems::StemAction;
    let u = fx_unit(p);
    let fx = &snap.fx[u as usize];
    let part = p.get("part").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    Ok(match action {
        "fx.on_toggle" => Command::FxOn { unit: u, on: !fx.on },
        "fx.on_hold" => Command::FxOn { unit: u, on: press },
        "fx.select" => Command::FxSelect { unit: u, kind: fx_kind(p)? },
        "fx.beat_down" => Command::FxBeatStep { unit: u, dir: -1 },
        "fx.beat_up" => Command::FxBeatStep { unit: u, dir: 1 },
        "fx.channel" => Command::FxChannel {
            unit: u,
            channel: crate::fx::channel_from_client(p.get("channel").and_then(|v| v.as_u64()).unwrap_or(crate::fx::MASTER as u64)),
        },
        "fx.part_toggle" => Command::FxPart { unit: u, part: (fx.part ^ part) & 15 },
        "fx.pad" => Command::FxPad {
            unit: p.get("unit").and_then(|v| v.as_u64()).map(|x| x.min(crate::fx::FX_UNITS as u64 - 1) as u8).unwrap_or(crate::fx::PAD_UNIT as u8),
            deck: d,
            kind: fx_kind(p)?,
            beats: p.get("beats").and_then(|v| v.as_f64()).unwrap_or(0.5).clamp(1.0 / 64.0, 64.0),
            part: part & 15,
            down: press,
        },
        "colour.select" => {
            let k: crate::fx::ColourKind =
                serde_json::from_value(p.get("kind").cloned().unwrap_or(Value::Null)).map_err(|_| "bad colour kind".to_string())?;
            // Pressing the lit type turns colour FX off (Pioneer).
            Command::ColourSelect { kind: if snap.colour.kind == k { crate::fx::ColourKind::Off } else { k } }
        }
        "deck.stem_toggle" if part != 0 => Command::StemPart { deck: d, part, action: StemAction::Toggle },
        "deck.stem_solo" if part != 0 => Command::StemPart { deck: d, part, action: StemAction::Solo },
        "deck.stem_reset" => Command::StemPart { deck: d, part: 15, action: StemAction::Reset },
        _ => return Err(format!("{action}: missing part")),
    })
}

fn fx_led(state: &str, p: &Value, d: usize, snap: &Snapshot) -> bool {
    let fx = &snap.fx[fx_unit(p) as usize];
    let pf = |k: &str| p.get(k).and_then(|v| v.as_f64());
    let part = pf("part").unwrap_or(0.0) as u8;
    match state {
        "fx.on" => fx.on,
        "fx.band" => match p.get("band").and_then(|v| v.as_str()) {
            Some("low") => fx.bands & 1 != 0,
            Some("mid") => fx.bands & 2 != 0,
            _ => fx.bands & 4 != 0,
        },
        "fx.quantize" => fx.quantize,
        "fx.tempo" => fx.tempo > 0.0,
        "fx.channel" => fx.channel as f64 == pf("channel").unwrap_or(-1.0),
        "fx.part" => part != 0 && fx.part & part == part,
        "fx.kind" => fx_kind(p).is_ok_and(|k| k == fx.kind),
        "fx.pad" => {
            let u = &snap.fx[p.get("unit").and_then(|v| v.as_u64()).unwrap_or(crate::fx::PAD_UNIT as u64).min(2) as usize];
            u.on && u.channel as usize == d && fx_kind(p).is_ok_and(|k| k == u.kind) && pf("beats").is_none_or(|b| (b - u.beats).abs() < 1e-9)
        }
        "colour.kind" => serde_json::from_value::<crate::fx::ColourKind>(p.get("kind").cloned().unwrap_or(Value::Null)).is_ok_and(|k| k == snap.colour.kind),
        "deck.stem_on" => {
            let s = &snap.decks[d].stems;
            s.ready && part != 0 && (0..4).filter(|k| part & (1 << k) != 0).all(|k| s.on[k])
        }
        _ => false,
    }
}
