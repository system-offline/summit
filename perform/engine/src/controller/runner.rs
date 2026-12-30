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
use super::takeover::{self, Move, Takeover};
use crate::command::{Command, EqBand, HeadphoneMode, HotcueAction, JogMode};
use crate::midi::LOG_LEN;
use crate::state::{MidiLogEntry, Snapshot};
use crate::xdjaz_map::CtlEvent;

/// Monitor entries kept for the Controllers screen.
pub const MONITOR_LEN: usize = 200;
/// Engine jog ticks per revolution (deck.rs: 248 ticks = 1.8 s).
const ENGINE_TICKS_PER_REV: f64 = 248.0;
/// Most Summit decks a map can address: A to F (the engine's snapshot may have fewer).
pub const MAX_DECKS: usize = 6;
/// Most steps one message of an endless knob makes.
const MAX_STEPS: f64 = 8.0;

/// MIDI learn: how far a slider or knob that has a job must move to be taken (of 127), and an endless one in steps.
const LEARN_TRAVEL: u8 = 24;
const LEARN_TICKS: u32 = 6;

/// A trim knob's travel (0..1) in dB: −∞ (<= −60 dB) to +9 dB, 0 dB in the middle (DJM / FLX10).
pub fn trim_from_knob(v: f64) -> f64 {
    crate::dsp::trim_from_knob(v)
}
pub fn trim_to_knob(db: f64) -> f64 {
    crate::dsp::trim_to_knob(db)
}

/// [ctlview] FX SELECT on a controller with one button for it (DDJ-FLX4): in this order, the ones a set needs first.
pub const FX_CYCLE: [crate::fx::FxKind; 12] = {
    use crate::fx::FxKind::*;
    [Echo, Reverb, PingPong, Delay, Spiral, Trans, Roll, Flanger, Phaser, Filter, VinylBrake, Mobius]
};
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
    /// Learning: controls with a job that have moved: where each one started, and how many messages it sent.
    learn_seen: HashMap<u16, (u8, u32)>,
    events: Vec<CtlEvent>,
    /// Instant doubles asked for and not carried out yet: (deck, from).
    pub(crate) doubles: Vec<(u8, u8)>,
    /// [units] Buttons held down that must come up again: the control, its binding, the command that lets go.
    held: Vec<(u16, usize, Command)>,
    /// Commands that go before the one `exec` returns.
    before: Vec<Command>,
    /// Event time of the message being mapped (host seconds), steps not yet whole, picks by position.
    now: f64,
    steps: HashMap<String, f64>,
    picks: HashMap<String, usize>,
    /// X-PAD per effect unit: finger down (None: no touch seen yet), beat waiting for the finger.
    pad_touch: [Option<bool>; crate::fx::FX_UNITS],
    pad_beat: [Option<f64>; crate::fx::FX_UNITS],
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
    /// Counting the jog's ticks for one turn (nothing is played meanwhile).
    jog_measure: Option<f64>,
    /// The unit's own level knobs are left to the unit.
    pub leave_levels: bool,
    taps: Vec<f64>,
    /// The unit's effect was chosen with fewer frequency ranges (LOW CUT ECHO).
    ranged: [bool; crate::fx::FX_UNITS],
    epoch: std::time::Instant,
    /// [fx] The unit was on already when its X-PAD was touched (letting go leaves it on).
    xpad_was_on: [Option<bool>; crate::fx::FX_UNITS],
    /// The loops this controller's pads started.
    loops: LoopPads,
    /// Buttons down now (a release without its press belongs to a button pressed in another layer).
    down: std::collections::HashSet<u16>,
    /// Bumped whenever the map changes (set, learn, edit): the app saves on change.
    pub revision: u64,
}

impl Default for Runner {
    fn default() -> Runner {
        Runner::new()
    }
}

type Out = (Option<Command>, Option<String>);

/// The loop each deck's pad started: the same pad ends it, however long it has become since.
#[derive(Default, Debug)]
pub(crate) struct LoopPads([Option<LoopPad>; MAX_DECKS]);

#[derive(Clone, Copy, Debug)]
struct LoopPad {
    beats: f64,
    /// When it was pressed (host seconds, 0 = unknown), and whether its loop has been seen running.
    at: f64,
    ran: bool,
}

impl LoopPads {
    pub fn start(&mut self, deck: u8, beats: f64, now: f64) {
        self.0[deck as usize] = Some(LoopPad { beats, at: now, ran: false });
    }

    /// The loop that runs on `deck` is the one the pad of `beats` started.
    pub fn started(&self, deck: u8, beats: f64, snap: &Snapshot) -> bool {
        !snap.decks[deck as usize].loop_start.is_nan() && self.0[deck as usize].is_some_and(|p| p.beats == beats)
    }

    /// Forget the loops that have ended.
    pub fn look(&mut self, snap: &Snapshot) {
        let seen = takeover::seen_at(snap);
        for (p, s) in self.0.iter_mut().zip(&snap.decks) {
            if let Some(l) = p {
                let runs = !s.loop_start.is_nan();
                l.ran |= runs;
                if !runs && (l.ran || (l.at > 0.0 && seen > l.at + 1.0)) {
                    *p = None;
                }
            }
        }
    }
}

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
            learn_seen: HashMap::new(),
            events: Vec::new(),
            doubles: Vec::new(),
            held: Vec::new(),
            before: Vec::new(),
            now: 0.0,
            steps: HashMap::new(),
            picks: HashMap::new(),
            pad_touch: Default::default(),
            pad_beat: Default::default(),
            extra: Vec::new(),
            pickup_all: false,
            live: false,
            told: Vec::new(),
            jog_measure: None,
            leave_levels: false,
            taps: Vec::new(),
            ranged: [false; crate::fx::FX_UNITS],
            epoch: std::time::Instant::now(),
            xpad_was_on: Default::default(),
            loops: Default::default(),
            down: Default::default(),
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
        self.held.clear();
        self.fourteen.clear();
        self.running_status = None;
        self.partial.clear();
        self.leds_sent.clear();
        self.shift = false;
        self.touch = [false; MAX_DECKS];
        self.pad_mode = [None; MAX_DECKS];
        self.taps.clear();
        self.steps.clear();
        self.picks.clear();
        self.pad_touch = Default::default();
        self.pad_beat = Default::default();
        self.xpad_was_on = Default::default();
        self.jog_measure = None;
        self.down.clear();
        self.loops = Default::default();
        takeover::tell_none(&mut self.events, &mut self.told);
    }

    /// [units] The controller went away (unplugged, switched off, another map): whatever its buttons held is let go.
    /// Send these commands; nothing else changes.
    pub fn let_go(&mut self) -> Vec<Command> {
        self.shift = false;
        self.touch = [false; MAX_DECKS];
        self.pad_mode = [None; MAX_DECKS];
        self.pad_touch = Default::default();
        self.pad_beat = Default::default();
        self.xpad_was_on = Default::default();
        self.jog_measure = None;
        self.down.clear();
        takeover::tell_none(&mut self.events, &mut self.told);
        self.held.drain(..).map(|(_, _, c)| c).collect()
    }

    /// [units] Another controller moved something: this one's knob for it must pass the new value first, also when it
    /// has not been touched yet.
    pub fn note_other(&mut self, key: &str) {
        self.takeover.entry(key.into()).or_default().needs_pickup = true;
    }

    /// `feed` with the event's host time (taps are timed by it).
    pub fn feed_at(&mut self, bytes: &[u8], snap: &Snapshot, t: f64) -> Vec<Command> {
        self.now = t;
        self.feed(bytes, snap)
    }

    /// [ctlview] A fresh connection; `playing`: a deck plays, so nothing may jump to where the hardware stands.
    pub fn connected(&mut self, playing: bool) {
        self.reset_connection();
        self.pickup_all = playing;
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
    /// must pass through the new value before it takes effect again (soft takeover), also when it has not been touched yet.
    pub fn note_external(&mut self, cmd: &Command) {
        for key in Self::takeover_keys(cmd) {
            let t = self.takeover.entry(key).or_default();
            if self.live || t.last_hw.is_some() {
                t.needs_pickup = true;
            }
        }
    }

    /// The controls that own what `cmd` sets (soft takeover's names for them).
    pub fn takeover_keys(cmd: &Command) -> Vec<String> {
        vec![match *cmd {
            Command::Pitch { deck, .. } | Command::Sync { deck } | Command::SyncMode { deck, .. } => deck_tkey("deck.pitch", deck),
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
            Command::Build { deck, .. } => deck_tkey("build", deck),
            // The knobs stand where the other job left them.
            Command::BuildKnobs { .. } => {
                return (0..MAX_DECKS as u8).flat_map(|d| ["colour.param", "deck.filter", "build"].map(|a| deck_tkey(a, d))).collect();
            }
            Command::FxDepth { unit, .. } => format!("fx.depth/{unit}"),
            Command::Crossfader { .. } => "crossfader".into(),
            Command::MasterVolume { .. } => "master_volume".into(),
            Command::HeadphoneVolume { .. } => "headphone_volume".into(),
            Command::CueMix { .. } => "cue_mix".into(),
            // [units] A second knob belongs to the effect: another effect brings its own value.
            Command::FxParam { unit, .. } | Command::FxPad { unit, .. } | Command::FxSelect { unit, .. } | Command::FxKindStep { unit, .. } => format!("fx.param/{unit}"),
            Command::ColourParam { kind: crate::fx::ColourKind::Filter, .. } => return vec![FILTER_KNOBS[0].into(), "colour.parameter".into()],
            Command::ColourParam { .. } | Command::ColourSelect { .. } => "colour.parameter".into(),
            // (the resonance is also the color Filter's PARAM)
            Command::FilterKnob { knob: 0, .. } => return vec![FILTER_KNOBS[0].into(), "colour.parameter".into()],
            Command::FilterKnob { knob, .. } => FILTER_KNOBS[(knob as usize).min(2)].into(),
            Command::FilterShape { .. } => return FILTER_KNOBS.into_iter().chain(["colour.parameter"]).map(String::from).collect(),
            Command::SamplerVolume { .. } => "sampler.volume".into(),
            _ => return Vec::new(),
        }]
    }

    /// Feed raw bytes (any number of messages, running status allowed). Returns the commands.
    pub fn feed(&mut self, bytes: &[u8], snap: &Snapshot) -> Vec<Command> {
        self.loops.look(snap);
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
                out.append(&mut self.before);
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

    /// The last events of a controller that is taken away (its pad modes were never shown).
    pub(crate) fn events_from(&mut self, left: Vec<CtlEvent>) {
        self.events.extend(left.into_iter().filter(|e| !matches!(e, CtlEvent::PadMode { .. })));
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
        self.learn_seen.clear();
        self.learned = None;
        self.refine = None;
        Ok(())
    }

    pub fn learn_cancel(&mut self) {
        self.learn = None;
        self.refine = None;
    }

    pub fn learning(&self) -> bool {
        self.learn.is_some()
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

    /// The map's own deck that plays Summit deck `summit`; one is added if the map's routing has none.
    fn route_to(&mut self, summit: u8) -> u8 {
        if self.map.routing.is_empty() {
            return summit;
        }
        if let Some(c) = (0..self.map.routing.len()).find(|&c| self.map.route(c as u8) == Some(summit)) {
            return c as u8;
        }
        self.map.routing.push(Some(summit));
        (self.map.routing.len() - 1) as u8
    }

    /// Learning: a slider or knob without a job is taken at its first move. One that has a job is only taken when it is
    /// clearly moved, so a brush against the crossfader doesn't take the crossfader away.
    fn meant(&mut self, key: u16, v: u8) -> bool {
        if self.lsb_index.contains_key(&key) {
            return false; // the fine half of a slider: its other half decides
        }
        let Some(b) = self.index.get(&key).and_then(|i| self.map.inputs.get(*i.first()?)) else { return true };
        let relative = b.enc.is_relative();
        let (first, n) = self.learn_seen.entry(key).or_insert((v, 0));
        *n += 1;
        if relative { *n >= LEARN_TICKS } else { v.abs_diff(*first) >= LEARN_TRAVEL }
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
        if kind == 0xB0 && !self.meant(key, d2) {
            return None; // and it does its own job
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
            deck: target.deck.map(|d| self.route_to(d)),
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
        // [units] A button let go lets go of what its press did, whatever layer, map or learn state it is in by now.
        let key = msg_key(status, d1);
        if d2 == 0 && matches!(kind, 0x80 | 0x90 | 0xB0) {
            let pressed = self.down.remove(&key);
            let exact = self.held.iter().position(|h| h.0 == key);
            if let Some(h) = exact.or_else(|| if pressed || kind == 0xB0 || !self.live { None } else { self.same_button(key) }) {
                let (k, i, c) = self.held.remove(h);
                self.down.remove(&k);
                self.released(&c);
                let b = self.map.inputs.get(i).filter(|b| key_of(&b.midi) == Ok(key));
                return (Some(c), b.and_then(|b| b.note.clone()), b.map(|_| i));
            }
        } else if kind == 0x90 {
            self.down.insert(key);
            // The pad's last release never came (its mode changed under the finger): that press ends here.
            // The same for a button of a deck the unit has switched away from (DECK 1/3, 2/4).
            if let Some(h) = self.same_pad(key).or_else(|| self.under_layer(key)).filter(|&h| self.held[h].0 != key) {
                let (k, _, c) = self.held.remove(h);
                self.down.remove(&k);
                self.released(&c);
                self.before.push(c);
            }
        }
        if self.learn.is_some() || self.refine.is_some() {
            if let Some((c, n)) = self.learn_message(status, d1, d2) {
                return (c, n, None);
            }
        }
        if matches!(kind, 0x80 | 0x90 | 0xA0 | 0xB0) {
            let want = if self.shift { Layer::Shift } else { Layer::Normal };
            let hit = self.index.get(&key).and_then(|v| {
                v.iter().copied().find(|&i| self.map.inputs[i].layer == want).or_else(|| {
                    v.iter().copied().find(|&i| self.map.inputs[i].layer == Layer::Any)
                })
            });
            if let Some(i) = hit {
                let (c, n) = self.exec(i, d2, snap, false);
                let stays = matches!(c, Some(Command::FxOn { unit, .. }) if self.xpad_was_on[unit as usize] == Some(true));
                if let Some(up) = c.as_ref().filter(|_| d2 > 0 && !stays).and_then(|c| release_of(c, &self.map.inputs[i].action)) {
                    self.held.retain(|h| h.0 != key);
                    self.held.push((key, i, up));
                } else if d2 == 0 {
                    self.held.retain(|h| Some(h.2) != c);
                }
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

    /// The held press of the same pad as `key`: Pioneer units send another message for a pad with SHIFT and in every pad
    /// mode, the pad's own place in it stays. And with DECK 1/3 or 2/4 pressed meanwhile, the other deck's channels.
    fn same_pad(&self, key: u16) -> Option<usize> {
        let pad = |k: u16, mask: u16| ((0x97..=0x9E).contains(&(k >> 8)) && k & 0xFF < 0x80).then(|| ((k >> 8) - 0x97) / 2 * 16 + (k & mask));
        const LAYER: u16 = 2 * 16;
        if self.held.is_empty() || pad(key, 0).is_none() || !self.map.inputs.iter().any(|b| b.action == "app.pad_mode") {
            return None;
        }
        [(0x0F, 0), (0x07, 0), (0x0F, LAYER), (0x07, LAYER)].iter().find_map(|&(m, l)| self.held.iter().position(|h| pad(h.0, m) == pad(key, m).map(|p| p ^ l)))
    }

    /// A press of `key` while the same button is held on the deck it shares its place with (1 and 3, 2 and 4): there is
    /// one such button on the unit, so that press is over and its release never came. Only for a Pioneer unit's own map:
    /// on another controller the two may be two buttons.
    fn under_layer(&self, key: u16) -> Option<usize> {
        if self.held.is_empty() || !self.live || !self.map.id.starts_with("rekordbox-") {
            return None;
        }
        let downs = self.index.get(&key)?;
        self.held.iter().position(|h| {
            let was = self.map.inputs.get(h.1).filter(|b| key_of(&b.midi) == Ok(h.0));
            h.0 & 0xFF == key & 0xFF && was.is_some_and(|w| downs.iter().map(|&i| &self.map.inputs[i]).any(|b| b.action == w.action && layered(b.deck, w.deck)))
        })
    }

    /// `key` came up without having gone down: SHIFT moved, or the unit went to its other deck (1/3, 2/4), while the button
    /// was held, so its press came as another message. The held press it belongs to.
    fn same_button(&self, key: u16) -> Option<usize> {
        if self.held.is_empty() {
            return None;
        }
        self.same_pad(key).or_else(|| {
            let twins = |a: &Binding, b: &Binding, layer: bool| {
                let both = |x: &str, y: &str| (a.action == x && b.action == y) || (a.action == y && b.action == x);
                (if layer { layered(a.deck, b.deck) } else { a.deck == b.deck })
                    && ((a.action == b.action && a.params == b.params) || both("deck.cue", "deck.start") || both("deck.slip_reverse", "deck.reverse_toggle"))
            };
            let ups = self.index.get(&key)?;
            [false, true].into_iter().find_map(|layer| {
                self.held.iter().position(|h| {
                    let down = self.map.inputs.get(h.1).filter(|b| key_of(&b.midi) == Ok(h.0));
                    down.is_some_and(|d| ups.iter().any(|&u| twins(d, &self.map.inputs[u], layer)))
                })
            })
        })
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

    /// A held button's release command goes out: forget the finger.
    fn released(&mut self, c: &Command) {
        match *c {
            Command::JogTouch { deck, .. } if (deck as usize) < MAX_DECKS => self.touch[deck as usize] = false,
            Command::FxOn { unit, .. } => {
                self.xpad_was_on[unit as usize] = None;
                if let Some(t) = &mut self.pad_touch[unit as usize] {
                    *t = false;
                }
            }
            _ => {}
        }
    }

    /// Whether the control `key` takes over with this move. Its first move ever waits if a jump would be heard.
    fn absolute(&mut self, key: &str, m: &Move, wait_first: bool) -> Result<(), String> {
        let first = self.pickup_all || (self.live && wait_first);
        let t = self.takeover.entry(key.into()).or_insert(Takeover::new(first));
        if t.takes(m) {
            Ok(())
        } else {
            Err(format!("soft takeover: waiting (control {:.3}, engine {:.3})", m.hw, m.engine))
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
        let both_edges = matches!(action, "shift" | "deck.cue" | "deck.jog_touch" | "deck.hotcue" | "none" | "ignore" | "fx.on_hold" | "fx.pad" | "fx.xpad_touch" | "fx.freeze_hold" | "deck.slip_reverse" | "sampler.pad");
        if info.kind == ActionKind::Button && !both_edges && !press {
            return (None, None);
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
                self.note_external(&Command::FxSelect { unit: u, kind }); // the second knob now has this effect's value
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
            "fx.tap" => {
                // [units] By the time the taps happened, not when they were read.
                let now = if self.now > 0.0 { self.now } else { self.epoch.elapsed().as_secs_f64() };
                match self.tap_at(now) {
                    Some(bpm) => cmd(Command::FxTempo { bpm }),
                    None => (None, Some("tap: once more".into())),
                }
            }
            "fx.tempo_auto" => {
                self.taps.clear();
                cmd(Command::FxTempo { bpm: 0.0 })
            }
            "deck.slip_toggle" => cmd(Command::Slip { deck: d, on: !ds.slip }),
            "deck.slip_reverse" => cmd(Command::SlipReverse { deck: d, on: press }),
            "deck.reverse_toggle" => cmd(Command::Reverse { deck: d, on: !ds.reverse }),
            "deck.pitch_reset" => {
                let pitch = Command::Pitch { deck: d, value: 0.0 };
                self.note_external(&pitch); // the slider takes over again once it passes 0 %
                if ds.synced {
                    self.extra.push(pitch);
                    cmd(Command::SyncMode { deck: d, on: false })
                } else {
                    cmd(pitch)
                }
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
            // [build] The colour knobs' other job.
            "build.select" | "build.toggle" | "build.next" => {
                use crate::fx::BuildKind;
                let k = snap.build.kind;
                let kind = match action {
                    "build.select" => match serde_json::from_value(b.params.get("kind").cloned().unwrap_or(Value::Null)) {
                        Ok(k) => k,
                        Err(_) => return (None, Some("bad build flavor".into())),
                    },
                    "build.next" => BuildKind::ALL[(k as usize + 1) % BuildKind::ALL.len()],
                    _ => k,
                };
                let on = Command::BuildKnobs { on: action != "build.toggle" || !snap.build.knobs };
                if action == "build.next" {
                    return cmd(Command::BuildSelect { kind }); // (chosen ahead, or while it is on)
                }
                self.note_external(&on);
                if kind != k {
                    self.extra.push(on);
                    return cmd(Command::BuildSelect { kind });
                }
                cmd(on)
            }
            "build.release" => {
                let mut up = (0..snap.decks.len()).filter(|&d| snap.build.value[d] != 0.5 && !snap.build.spent[d]).map(|d| Command::BuildRelease { deck: d as u8 });
                let Some(first) = up.next() else { return (None, Some("nothing is being built".into())) };
                self.extra.extend(up);
                cmd(first)
            }
            "colour.select" if snap.build.knobs => {
                // Out of Build with the effect pressed, never off.
                let Ok(kind) = serde_json::from_value(b.params.get("kind").cloned().unwrap_or(Value::Null)) else {
                    return (None, Some("bad colour kind".into()));
                };
                let off = Command::BuildKnobs { on: false };
                self.note_external(&off);
                self.extra.push(off);
                cmd(Command::ColourSelect { kind })
            }
            "fx.on_toggle" | "fx.on_hold" | "fx.beat_down" | "fx.beat_up" | "fx.channel" | "fx.part_toggle"
            | "fx.pad" | "colour.select" | "deck.stem_toggle" | "deck.stem_solo" | "deck.stem_reset" => {
                match fx_button(action, &b.params, d, press, snap) {
                    Ok(c) => {
                        if matches!(c, Command::ColourSelect { .. }) {
                            self.note_external(&c); // the second knob now has the new effect's value
                        }
                        cmd(c)
                    }
                    Err(n) => (None, Some(n)),
                }
            }
            // [units]
            "fx.band_toggle" => {
                let bands = band_bit(&b.params);
                if bands == 0 {
                    return (None, Some("range button without a range".into()));
                }
                cmd(Command::FxBandToggle { unit: fx_unit(&b.params), bands })
            }
            "fx.quantize_toggle" => cmd(Command::FxQuantize { on: !snap.fx[0].quantize }),
            // One button for one effect: on with it, off again; a unit busy with another effect changes to this one.
            "fx.kind_toggle" => {
                let u = fx_unit(&b.params);
                let kind = match fx_kind(&b.params) {
                    Ok(k) => k,
                    Err(n) => return (None, Some(n)),
                };
                let fx = &snap.fx[u as usize];
                if fx.on && fx.kind == kind {
                    return cmd(Command::FxOn { unit: u, on: false });
                }
                if let Some(channel) = fx_channel(&b.params) {
                    self.before.push(Command::FxChannel { unit: u, channel });
                    self.before.push(Command::FxPart { unit: u, part: 0 });
                }
                let c = Command::FxSelect { unit: u, kind };
                self.note_external(&c);
                self.before.push(c);
                cmd(Command::FxOn { unit: u, on: true })
            }
            "fx.freeze_hold" => cmd(Command::FxFreeze { unit: fx_unit(&b.params), on: press }),
            "fx.steps" => cmd(Command::FxSteps { unit: fx_unit(&b.params), pattern: param("pattern").unwrap_or(255.0) as u8 }),
            "filter.character" => match character(&b.params) {
                Some(character) => cmd(Command::FilterCharacter { character }),
                None => (None, Some("filter type: unknown name".into())),
            },
            "eq.isolator_toggle" => cmd(Command::EqIsolator { on: !snap.decks[0].isolator }),
            "fx.kind_step" | "fx.beat_step" | "fx.channel_step" => {
                let u = fx_unit(&b.params);
                let n = self.whole_steps(&b, d2);
                if n == 0 {
                    return (None, None);
                }
                match action {
                    "fx.kind_step" => {
                        let c = Command::FxKindStep { unit: u, dir: n };
                        self.note_external(&c);
                        cmd(c)
                    }
                    "fx.channel_step" => cmd(Command::FxChannelStep { unit: u, dir: n, decks: shown_decks(&b.params) }),
                    _ => {
                        let c = Command::FxBeatStep { unit: u, dir: n.signum() };
                        self.before.extend((1..n.unsigned_abs()).map(|_| c));
                        cmd(c)
                    }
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
                self.pad_touch[u as usize] = Some(press);
                if let Some(beats) = self.pad_beat[u as usize].take().filter(|_| press) {
                    self.before.push(Command::FxBeats { unit: u, beats });
                }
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
                let next = if own.is_empty() {
                    crate::domain::TempoRange::from_percent_nearest(ds.pitch_range)
                        .next_in(crate::domain::TempoRange::AZ_CYCLE)
                        .percent()
                } else {
                    own.iter().copied().find(|&r| r > ds.pitch_range + 1e-9).unwrap_or(own[0])
                };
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
                if !press {
                    return if action == "deck.hotcue" {
                        cmd(Command::Hotcue { deck: d, index, action: HotcueAction::Release, seconds: None })
                    } else {
                        (None, None)
                    };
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
                if ds.loop_is(beats) || self.loops.started(d, beats, snap) {
                    (Some(Command::Loop { deck: d, beats: 0.0 }), Some("same loop pad: exit loop".into()))
                } else {
                    self.loops.start(d, beats, self.now);
                    cmd(Command::Loop { deck: d, beats })
                }
            }
            "deck.loop_in" => cmd(Command::LoopIn { deck: d }),
            "deck.loop_out" => cmd(Command::LoopOut { deck: d }),
            "deck.reloop" => cmd(Command::Reloop { deck: d }),
            "deck.active_loop_toggle" => cmd(Command::ActiveLoop { deck: d, on: !ds.active_loop, start: None, end: None }),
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
            "master_cue_toggle" => cmd(Command::MasterCue { on: !snap.master_cue }),
            "crossfader.curve" => match serde_json::from_value(b.params.get("curve").cloned().unwrap_or(Value::Null)) {
                Ok(curve) => cmd(Command::CrossfaderCurve {
                    curve,
                    cut_lag: snap.xf_cut_lag,
                    reverse: snap.xf_reverse,
                    disable: false,
                }),
                Err(_) => (None, Some("crossfader.curve needs params.curve: sharp | constant | smooth".into())),
            },
            "crossfader.reverse_toggle" => cmd(Command::CrossfaderCurve {
                curve: snap.xf_curve,
                cut_lag: snap.xf_cut_lag,
                reverse: !snap.xf_reverse,
                disable: snap.xf_disable,
            }),
            "crossfader.disable_toggle" => cmd(Command::CrossfaderCurve {
                curve: snap.xf_curve,
                cut_lag: snap.xf_cut_lag,
                reverse: snap.xf_reverse,
                disable: !snap.xf_disable,
            }),
            "fader.curve" => match serde_json::from_value(b.params.get("curve").cloned().unwrap_or(Value::Null)) {
                Ok(curve) => cmd(Command::FaderCurve { curve }),
                Err(_) => (None, Some("fader.curve needs params.curve: fast | linear | smooth".into())),
            },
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
                        self.doubles.push((d, from));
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

    /// Taps (seconds on any clock) → BPM from the second on; a pause of 2.5 s starts over.
    pub fn tap_at(&mut self, now: f64) -> Option<f64> {
        if self.taps.last().is_some_and(|l| now - l > 2.5) {
            self.taps.clear();
        }
        if self.taps.len() >= 8 {
            self.taps.remove(0);
        }
        self.taps.push(now);
        let n = self.taps.len();
        let span = now - self.taps[0];
        (n > 1 && span > 0.0).then(|| (60.0 * (n - 1) as f64 / span).clamp(20.0, 400.0))
    }

    /// A knob whose value belongs to the effect chosen: it takes over where that one stands, never jumping there.
    /// `kind` = that effect now: another one than last time, whoever chose it, waits again.
    fn waiting(&mut self, key: String, kind: usize) -> String {
        if self.picks.insert(key.clone(), kind) != Some(kind) {
            self.takeover.entry(key.clone()).or_default().needs_pickup = true;
        }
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

    /// [units] Whole steps of an endless knob (`scale` below 1 needs several clicks for one).
    fn whole_steps(&mut self, b: &Binding, v: u8) -> i8 {
        let x = match b.enc {
            // A button as an arrow: one step (`scale` −1 = back).
            Encoding::Button if v > 0 => b.scale.unwrap_or(1.0),
            Encoding::Button => return 0,
            _ => self.rel_delta(b, v),
        };
        let acc = self.steps.entry(b.midi.clone()).or_default();
        if *acc * x < 0.0 {
            *acc = 0.0; // turned back: no left-over from the other way
        }
        *acc += x;
        let n = (*acc + 1e-9 * acc.signum()).trunc();
        *acc -= n;
        n.clamp(-MAX_STEPS, MAX_STEPS) as i8
    }

    /// A list chosen by a knob's position, or by the X-PAD. The first position seen only says where the knob stands
    /// (a unit plugged in never changes the effect); at a border it stays until the knob is clearly past it.
    fn pick(&mut self, b: &Binding, v: f64, snap: &Snapshot) -> Out {
        let u = fx_unit(&b.params);
        let fx = &snap.fx[u as usize];
        if b.action == "fx.xpad" && !fx.kind.uses_time() {
            // Nothing to time in this effect: the strip is its depth.
            let on = self.pad_touch[u as usize] != Some(false);
            return (on.then_some(Command::FxDepth { unit: u, value: v }), None);
        }
        let beats = fx.kind.beat_list();
        let n = match b.action.as_str() {
            "fx.kind_pick" => crate::fx::FX_KINDS,
            "fx.channel_pick" => shown_decks(&b.params) as usize + 1,
            "fx.steps_pick" => crate::fx::pump::PATTERNS.len(),
            "filter.character_pick" => crate::djfilter::Character::ALL.len(),
            _ => beats.len(),
        };
        let x = v * n as f64;
        let key = format!("{}/{u}/{n}", b.action);
        let last = self.picks.get(&key).copied();
        if last.is_some_and(|l| x > l as f64 - 0.15 && x < l as f64 + 1.15) {
            return (None, None);
        }
        let i = (x as usize).min(n - 1);
        self.picks.insert(key, i);
        let pad = b.action == "fx.xpad";
        if pad && fx.ms == 0.0 && fx.beats == beats[i] {
            self.pad_beat[u as usize] = None;
            return (None, None);
        }
        if last.is_none() && !pad {
            return (None, Some("knob position noted".into()));
        }
        let c = match b.action.as_str() {
            "fx.kind_pick" => Command::FxSelect { unit: u, kind: crate::fx::FxKind::from_index(i) },
            "fx.channel_pick" => Command::FxChannel { unit: u, channel: if i + 1 == n { crate::fx::MASTER } else { i as u8 } },
            "fx.steps_pick" => Command::FxSteps { unit: u, pattern: crate::fx::pump::PATTERNS[i].1 },
            "filter.character_pick" => Command::FilterCharacter { character: crate::djfilter::Character::ALL[i] },
            _ => Command::FxBeats { unit: u, beats: beats[i] },
        };
        if pad && self.pad_touch[u as usize] == Some(false) {
            // The finger is off: the beat waits for the next touch (a strip still reports while the finger lifts).
            self.pad_beat[u as usize] = Some(beats[i]);
            return (None, Some("X-PAD: waits for the touch".into()));
        }
        self.note_external(&c);
        (Some(c), b.note.clone())
    }

    fn exec_absolute(&mut self, b: &Binding, d: u8, d2: u8, snap: &Snapshot, lsb: bool) -> Out {
        let action = b.action.as_str();
        let pitch = action == "deck.pitch";
        let short = if pitch { "pitch" } else { action };
        // Raw value 0..1 (14-bit: also returns the "waiting" notes).
        let raw: f64 = match b.enc {
            Encoding::Abs14 => {
                let st = self.fourteen.entry(format!("{action}/{d}/{}", fx_unit(&b.params))).or_default();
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
        if matches!(action, "fx.kind_pick" | "fx.beat_pick" | "fx.channel_pick" | "fx.xpad" | "fx.steps_pick" | "filter.character_pick") {
            return self.pick(b, raw, snap);
        }
        let zone = self.map.options.center_zone;
        let centred = matches!(action, "deck.trim" | "deck.eq_low" | "deck.eq_mid" | "deck.eq_high" | "deck.filter" | "colour.param" | "fx.param" | "colour.parameter");
        let raw = if centred && (raw - 0.5).abs() < zone { 0.5 } else { raw };
        let v = if pitch { raw * 2.0 - 1.0 } else { raw };
        let ds = &snap.decks[d as usize];
        let mut more: Vec<Command> = Vec::new();
        // Where the control stands on the scale of the engine's value.
        let mut stands = v;
        // [build] A knob with two jobs: the one it isn't doing now knows where it stands, and waits for it there.
        let two_jobs = b.params.get("build").and_then(|v| v.as_bool()) == Some(true);
        if two_jobs {
            let other = if snap.build.knobs { deck_tkey(action, d) } else { deck_tkey("build", d) };
            let t = self.takeover.entry(other).or_insert(Takeover::new(true));
            (t.last_hw, t.needs_pickup) = (Some(v), true);
        }
        let (c, engine, key) = match action {
            _ if snap.build.knobs && two_jobs => {
                // (The detent is home, whatever the knob says to the last bit.)
                let v = if (v - 0.5).abs() < 0.012 { 0.5 } else { v };
                (Command::Build { deck: d, value: v }, snap.build.value[d as usize], self.waiting(deck_tkey("build", d), 0))
            }
            "deck.pitch" => (Command::Pitch { deck: d, value: v }, ds.pitch, deck_tkey(action, d)),
            "deck.volume" => (Command::Volume { deck: d, value: v }, ds.volume, deck_tkey(action, d)),
            // The knob's middle is the automatic gain alone. Wherever the knob stands when it is first
            // touched, it takes over only once it passes the trim in use: loudness never jumps.
            "deck.trim" => {
                self.takeover.entry(deck_tkey(action, d)).or_insert(Takeover::new(true));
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
                stands = v.min(0.5);
                (c(first), (ds.stems.level[first as usize] as f64) / 2.0, format!("deck.part_level/{d}/{part}"))
            }
            "fx.depth" => {
                let u = fx_unit(&b.params);
                (Command::FxDepth { unit: u, value: v }, snap.fx[u as usize].depth, format!("fx.depth/{u}"))
            }
            "fx.param" => {
                let u = fx_unit(&b.params);
                (Command::FxParam { unit: u, value: v }, snap.fx[u as usize].param, self.waiting(format!("fx.param/{u}"), snap.fx[u as usize].kind.index()))
            }
            "colour.parameter" if snap.colour.kind == crate::fx::ColourKind::Off => return (None, Some("no color effect chosen".into())),
            "colour.parameter" => {
                (Command::ColourParam { kind: snap.colour.kind, value: v }, snap.colour.param, self.waiting("colour.parameter".into(), snap.colour.kind.index()))
            }
            "filter.resonance" => (Command::FilterKnob { knob: 0, value: v }, snap.knobs.filter[0], action.into()),
            "filter.width" => (Command::FilterKnob { knob: 1, value: v }, snap.knobs.filter[1], action.into()),
            "filter.drive" => (Command::FilterKnob { knob: 2, value: v }, snap.knobs.filter[2], action.into()),
            "crossfader" => (Command::Crossfader { value: v }, snap.crossfader, action.into()),
            "master_volume" => (Command::MasterVolume { value: v }, snap.master_volume, action.into()),
            "headphone_volume" => (Command::HeadphoneVolume { value: v }, snap.headphone_volume, action.into()),
            "sampler.volume" => (Command::SamplerVolume { value: v }, snap.sampler.volume, action.into()),
            "cue_mix" => (Command::CueMix { value: v }, snap.cue_mix, action.into()),
            _ => return (None, Some(format!("unhandled action {action}"))),
        };
        let heard = heard(&c, snap);
        let follows = pitch && self.live && takeover::follows(snap, d as usize);
        let thr = if pitch { takeover::pitch_window(self.map.options.pitch_takeover, ds.pitch_range) } else { self.map.options.takeover };
        let always = !b.takeover.unwrap_or(true) && action != "deck.trim";
        let m = Move {
            hw: stands,
            engine,
            thr,
            now: self.now,
            seen: takeover::seen_at(snap),
            // Tempo is never set by surprise, heard or not: it stays with the track until PLAY.
            free: always || (self.live && !heard && !pitch),
            ignored: follows,
            live: self.live,
        };
        let r = self.absolute(&key, &m, heard || (pitch && engine.abs() > thr));
        if self.live {
            let deck = match c {
                Command::FxDepth { unit, .. } | Command::FxParam { unit, .. } => unit,
                _ => c.deck().unwrap_or(0),
            };
            takeover::tell(&mut self.events, &mut self.told, &key, deck, r.is_err().then_some(v), engine);
        }
        if let (true, true, false) = (pitch && self.live, r.is_err(), follows) {
            if let Some(cmds) = widen(d, ds, &self.pitch_ranges(d)) {
                let first = cmds[0];
                self.extra.extend_from_slice(&cmds[1..]);
                return (Some(first), Some("the tempo range is widened to hold the tempo".into()));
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

    /// The tempo ranges this controller offers for `deck`.
    fn pitch_ranges(&self, deck: u8) -> Vec<f64> {
        let own = self.map.inputs.iter().filter(|b| b.action == "deck.pitch_range_cycle" && b.deck.and_then(|d| self.map.route(d)) == Some(deck));
        let mut v: Vec<f64> = own
            .filter_map(|b| serde_json::from_value(b.params.get("ranges")?.clone()).ok())
            .next()
            .unwrap_or_else(|| crate::domain::TempoRange::AZ_CYCLE.iter().map(|r| r.percent()).collect());
        v.push(100.0);
        v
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
            let is_meter = matches!(
                l.state.as_str(),
                "deck.level" | "deck.level_l" | "deck.level_r" | "master.level" | "master.level_l" | "master.level_r"
            );
            if let Some((lo, hi)) = p("lo").zip(p("hi")).or(is_meter.then_some((0.0, 127.0))) {
                if let Some(x) = level(&l.state, &l.params, deck.unwrap_or(0), snap) {
                    let v7 = (lo + x.clamp(0.0, 1.0) * (hi - lo)).round().clamp(0.0, 127.0) as u8;
                    v.push(((k >> 8) as u8, k as u8, v7));
                    continue;
                }
            }
            let on = match l.state.as_str() {
                "vinyl" => self.vinyl,
                "sampler.pad" => crate::sampler::pad_light(snap, crate::sampler::pad_slot(snap.sampler.bank, l.deck.unwrap_or(0), p("index").unwrap_or(0.0) as u8)),
                "sampler.cue" => snap.sampler.cue,
                "master_cue" => snap.master_cue,
                "crossfader.reverse" => snap.xf_reverse,
                "crossfader.disable" => snap.xf_disable,
                "pad_mode" => match self.pad_mode[(l.deck.unwrap_or(0) as usize).min(MAX_DECKS - 1)] {
                    Some(m) => l.params.get("mode").and_then(|v| v.as_str()) == Some(m),
                    None => continue, // not known yet: the unit's lights stay as they are
                },
                "shift" => self.shift,
                "deck.playing" => s.playing,
                "deck.at_cue" => crate::domain::is_at_cue(s.loaded, s.position, s.cue_point) && !s.playing,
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
                "deck.loop" => s.loop_is(p("beats").unwrap_or(-1.0)),
                "fx.on" | "fx.band" | "fx.quantize" | "fx.tempo" | "fx.channel" | "fx.part" | "fx.kind" | "fx.pad" | "colour.kind" | "build.on" | "deck.stem_on" => {
                    fx_led(&l.state, &l.params, deck.unwrap_or(0), snap)
                }
                "eq.isolator" => snap.decks[0].isolator,
                "fx.kind_on" => {
                    let fx = &snap.fx[fx_unit(&l.params) as usize];
                    fx.on && fx_kind(&l.params) == Ok(fx.kind)
                }
                "fx.frozen" => snap.knobs.fx_frozen[fx_unit(&l.params) as usize],
                "fx.steps" => p("pattern") == Some(snap.knobs.fx_steps[fx_unit(&l.params) as usize] as f64),
                "filter.character" => character(&l.params) == Some(snap.knobs.filter_character),
                _ => continue,
            };
            let val = if on { l.on.unwrap_or(o.led_on) } else { l.off.unwrap_or(o.led_off) };
            v.push(((k >> 8) as u8, k as u8, val));
        }
        v
    }

    /// Bytes for LEDs that changed since last time (all of them when `force`).
    pub fn led_updates(&mut self, snap: &Snapshot, force: bool) -> Vec<u8> {
        self.loops.look(snap);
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

// ------------------------------------------------------------------ [units]

const FILTER_KNOBS: [&str; 3] = ["filter.resonance", "filter.width", "filter.drive"];

/// The slider can't reach the tempo in use (SYNC took it outside the range): the range that holds it, the tempo unchanged.
pub(crate) fn widen(deck: u8, ds: &crate::state::DeckSnap, ranges: &[f64]) -> Option<Vec<Command>> {
    let (percent, value) = takeover::reachable(ds.pitch, ds.pitch_range, ranges)?;
    let mut v = vec![Command::PitchRange { deck, percent }, Command::Pitch { deck, value }];
    if ds.synced {
        v.push(Command::SyncMode { deck, on: true }); // (the tempo master's SYNC stays lit; a new range takes it off)
    }
    Some(v)
}

/// Two of the unit's decks that share one set of controls: 1 and 3, 2 and 4.
fn layered(a: Option<u8>, b: Option<u8>) -> bool {
    a.zip(b).is_some_and(|(a, b)| a ^ 2 == b)
}

/// What lets go of a press that holds something.
fn release_of(c: &Command, action: &str) -> Option<Command> {
    Some(match *c {
        Command::Cue { deck, down: true } => Command::Cue { deck, down: false },
        Command::JogTouch { deck, down: true } => Command::JogTouch { deck, down: false },
        Command::Hotcue { deck, index, action: HotcueAction::Trigger, .. } => {
            Command::Hotcue { deck, index, action: HotcueAction::Release, seconds: None }
        }
        Command::FxFreeze { unit, on: true } => Command::FxFreeze { unit, on: false },
        Command::SamplerPad { slot, down: true, deck } => Command::SamplerPad { slot, down: false, deck },
        Command::SlipReverse { deck, on: true } => Command::SlipReverse { deck, on: false },
        Command::BuildHold { deck, .. } => Command::BuildRelease { deck },
        Command::FxPad { unit, deck, kind, beats, part, down: true } => Command::FxPad { unit, deck, kind, beats, part, down: false },
        Command::FxOn { unit, on: true } if matches!(action, "fx.on_hold" | "fx.xpad_touch") => Command::FxOn { unit, on: false },
        _ => return None,
    })
}

/// The range a button names: `band` low / mid / hi (0 = none).
fn band_bit(p: &Value) -> u8 {
    match p.get("band").and_then(|v| v.as_str()) {
        Some("low") => 1,
        Some("mid") => 2,
        Some("hi") => 4,
        _ => 0,
    }
}

fn character(p: &Value) -> Option<crate::djfilter::Character> {
    serde_json::from_value(p.get("character")?.clone()).ok()
}

/// The channel an action or light names: `deck` 0..5, or `channel` (number or "cf_a"/"cf_b"/"sampler"/"master").
fn fx_channel(p: &Value) -> Option<u8> {
    let n = |k: &str| p.get(k).and_then(|v| v.as_u64());
    if let Some(d) = n("deck").filter(|d| *d < MAX_DECKS as u64) {
        return Some(d as u8);
    }
    if let Some(s) = p.get("channel").and_then(|v| v.as_str()) {
        return match s {
            "cf_a" | "cfa" => Some(crate::fx::CF_A),
            "cf_b" | "cfb" => Some(crate::fx::CF_B),
            "sampler" | "smp" => Some(crate::fx::SAMPLER),
            "master" => Some(crate::fx::MASTER),
            _ => None,
        };
    }
    n("channel").map(crate::fx::channel_from_client)
}

/// Decks a channel knob goes through before the master (`decks`, default all six).
fn shown_decks(p: &Value) -> u8 {
    p.get("decks").and_then(|v| v.as_u64()).unwrap_or(MAX_DECKS as u64).clamp(1, MAX_DECKS as u64) as u8
}

/// [H4] Linear audio peak (0..1+) → normalized meter level (0..1) on a calibrated −42..0 dBFS scale
/// for hardware LED ladders (0 = dark on silence, 1.0 = full/clip at 0 dBFS).
fn meter_norm(peak: f32) -> f64 {
    if !(peak > 1e-4) || !peak.is_finite() {
        return 0.0;
    }
    let db = 20.0 * (peak as f64).log10();
    ((db + 42.0) / 42.0).clamp(0.0, 1.0)
}

/// The value a ring or meter light shows, 0..1.
fn level(state: &str, p: &Value, d: usize, snap: &Snapshot) -> Option<f64> {
    let u = fx_unit(p) as usize;
    let (fx, s) = (&snap.fx[u], &snap.decks[d]);
    let place = |i: usize, n: usize| i as f64 / (n - 1).max(1) as f64;
    Some(match state {
        "deck.level" => meter_norm(snap.channel_levels[d][0].max(snap.channel_levels[d][1])),
        "deck.level_l" => meter_norm(snap.channel_levels[d][0]),
        "deck.level_r" => meter_norm(snap.channel_levels[d][1]),
        "master.level" => meter_norm(snap.master_level[0].max(snap.master_level[1])),
        "master.level_l" => meter_norm(snap.master_level[0]),
        "master.level_r" => meter_norm(snap.master_level[1]),
        "fx.depth" => fx.depth,
        "fx.param" => fx.param,
        "fx.beat" => {
            let l = fx.kind.beat_list();
            place(l.iter().position(|b| (b - fx.beats).abs() < 1e-9).unwrap_or(0), l.len())
        }
        "fx.kind_at" => place(fx.kind.index(), crate::fx::FX_KINDS),
        "fx.channel_at" => {
            let n = shown_decks(p) as usize;
            place(if fx.channel == crate::fx::MASTER { n } else { fx.channel as usize }, n + 1)
        }
        "colour.parameter" => snap.colour.param,
        "filter.resonance" => snap.knobs.filter[0],
        "filter.width" => snap.knobs.filter[1],
        "filter.drive" => snap.knobs.filter[2],
        "deck.volume" => s.volume,
        "deck.trim" => trim_to_knob(s.trim_db),
        "deck.eq_low" => s.eq[0],
        "deck.eq_mid" => s.eq[1],
        "deck.eq_high" => s.eq[2],
        "deck.filter" => s.filter,
        "colour.param" => snap.colour.value[d],
        "crossfader" => snap.crossfader,
        "master_volume" => snap.master_volume,
        "headphone_volume" => snap.headphone_volume,
        "cue_mix" => snap.cue_mix,
        _ => return None,
    })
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
            channel: fx_channel(p).unwrap_or(crate::fx::MASTER),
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
        "fx.channel" => fx_channel(p) == Some(fx.channel),
        "fx.band" => {
            let bit = band_bit(p);
            bit != 0 && fx.bands & bit != 0
        }
        "fx.quantize" => fx.quantize,
        "fx.tempo" => fx.tempo > 0.0,
        "fx.part" => part != 0 && fx.part & part == part,
        "fx.kind" => fx_kind(p).is_ok_and(|k| k == fx.kind),
        "fx.pad" => {
            let u = &snap.fx[p.get("unit").and_then(|v| v.as_u64()).unwrap_or(crate::fx::PAD_UNIT as u64).min(2) as usize];
            u.on && u.channel as usize == d && fx_kind(p).is_ok_and(|k| k == u.kind) && pf("beats").is_none_or(|b| (b - u.beats).abs() < 1e-9)
        }
        "build.on" => snap.build.knobs,
        "colour.kind" if snap.build.knobs => p.get("build").and_then(|v| v.as_str()) == Some(snap.build.kind.name()),
        "colour.kind" => serde_json::from_value::<crate::fx::ColourKind>(p.get("kind").cloned().unwrap_or(Value::Null)).is_ok_and(|k| k == snap.colour.kind),
        "deck.stem_on" => {
            let s = &snap.decks[d].stems;
            s.ready && part != 0 && (0..4).filter(|k| part & (1 << k) != 0).all(|k| s.on[k])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitch_test_runner() -> Runner {
        let map: ControllerMap = serde_json::from_value(json!({
            "id": "pitch-test",
            "name": "Pitch Test",
            "inputs": [
                { "midi": "B0 00", "enc": "abs7", "deck": 0, "action": "deck.pitch", "label": "Pitch A" },
                { "midi": "90 01", "enc": "button", "deck": 0, "action": "deck.pitch_reset", "label": "Tempo Reset A" }
            ]
        }))
        .unwrap();
        let mut r = Runner::with_map(map);
        r.live = true;
        r
    }

    #[test]
    fn sync_mode_arms_pitch_takeover_when_paused() {
        let mut r = pitch_test_runner();
        let mut snap = Snapshot::default();
        assert!(!heard(&Command::Pitch { deck: 0, value: 0.0 }, &snap));

        // Initial touch on a paused deck without prior note_external is accepted.
        let cmds = r.feed(&[0xB0, 0x00, 127], &snap);
        assert_eq!(cmds, vec![Command::Pitch { deck: 0, value: 1.0 }]);
        snap.decks[0].pitch = 1.0;

        // Toggling SyncMode arms soft takeover on deck.pitch even while paused (!heard).
        r.note_external(&Command::SyncMode { deck: 0, on: true });
        snap.decks[0].pitch = 0.0;
        assert!(!heard(&Command::Pitch { deck: 0, value: 0.0 }, &snap));

        assert!(r.feed(&[0xB0, 0x00, 120], &snap).is_empty(), "fader above 0 must wait for pickup");
        assert!(r.feed(&[0xB0, 0x00, 90], &snap).is_empty(), "still above pickup window");

        // Crossing 0.0 picks up and emits Pitch.
        let picked = r.feed(&[0xB0, 0x00, 40], &snap);
        assert_eq!(picked.len(), 1);
        assert!(matches!(picked[0], Command::Pitch { deck: 0, value } if value < 0.0));

        // Once picked up, subsequent fader moves pass through immediately.
        let next = r.feed(&[0xB0, 0x00, 30], &snap);
        assert_eq!(next.len(), 1);
        assert!(matches!(next[0], Command::Pitch { deck: 0, .. }));
    }

    #[test]
    fn pitch_reset_arms_takeover_when_paused() {
        let mut r = pitch_test_runner();
        let mut snap = Snapshot::default();

        // Establish hardware fader at +1.0.
        assert_eq!(r.feed(&[0xB0, 0x00, 127], &snap), vec![Command::Pitch { deck: 0, value: 1.0 }]);
        snap.decks[0].pitch = 1.0;

        // Tempo reset while paused and unsynced emits Pitch(0.0) and arms pickup.
        assert_eq!(r.feed(&[0x90, 0x01, 0x7F], &snap), vec![Command::Pitch { deck: 0, value: 0.0 }]);
        snap.decks[0].pitch = 0.0;
        assert!(!heard(&Command::Pitch { deck: 0, value: 0.0 }, &snap));

        assert!(r.feed(&[0xB0, 0x00, 120], &snap).is_empty(), "fader must not snap back to +0.89");
        assert!(r.feed(&[0xB0, 0x00, 90], &snap).is_empty(), "still waiting for pickup");

        // Crossing 0.0 picks up.
        let picked = r.feed(&[0xB0, 0x00, 40], &snap);
        assert_eq!(picked.len(), 1);
        assert!(matches!(picked[0], Command::Pitch { deck: 0, value } if value < 0.0));
    }

    #[test]
    fn pitch_reset_while_synced_turns_off_sync_first() {
        let mut r = pitch_test_runner();
        let mut snap = Snapshot::default();
        snap.decks[0].synced = true;
        snap.decks[0].pitch = 0.25;

        let cmds = r.feed(&[0x90, 0x01, 0x7F], &snap);
        assert_eq!(
            cmds,
            vec![
                Command::SyncMode { deck: 0, on: false },
                Command::Pitch { deck: 0, value: 0.0 },
            ]
        );
    }
}
