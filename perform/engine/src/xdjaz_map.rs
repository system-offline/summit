//! AlphaTheta XDJ-AZ in SOFTWARE CONTROL (HID session) mode: MIDI bytes → Commands and app
//! events, plus LED and jog-ring feedback. Pure logic (no I/O), tested message by message.
//!
//! Every control below was captured from the user's unit during a live Summit session
//! (2026-12-18, keep-alive running); the layout matches rekordbox's `XDJ-AZ.midi.csv`. Deck n
//! (0-based) uses MIDI channel n for its buttons, channel 5+n for pads 1–4 and 9+n for pads 5–8.
//! Global controls (browser, mixer) use channel 4. In session mode the unit sends the jogs over
//! MIDI as well as HID: touch `9n 20`, top `Bn 22`, side `Bn 21`, relative around 0x40.
//! Resolution: rekordbox builds both AZ jog processors with 9720 counts per revolution
//! (`HidMapXDJAZSub::createUnit`, `mov w1, #0x25f8` into `JogProcessor`/`JogValue`), on the HID
//! counter (input block + 0x13, u16). The MIDI jog CCs carry exactly a third of the HID counts
//! (logged side by side: 9765 HID ↔ 3257 MIDI, 9798 ↔ 3266), so 3240 MIDI ticks per revolution.
//!
//! Not sent by the unit in session mode (captured: nothing on MIDI or HID): the browse encoder,
//! its push and BACK, and deck 3/4 buttons after pressing DECK 3 (decks 3/4 are mapped on
//! channels 2/3 per the CSV; unverified). LOAD is sent (`9n 51`).

use std::collections::VecDeque;

use serde::Serialize;

use crate::command::{Command, HotcueAction, JogMode, MemoryAction, XfSide};
use crate::controller::runner::{widen, LoopPads};
use crate::controller::takeover::{self, Move, Takeover};
use crate::domain::{self, ControlId, MasterEligibility};
use crate::xdjaz_hold::HoldLedger;
use crate::xdjaz_spec::PhysSlot;
use crate::xdjaz_surface::{self, RefusalFlash, SurfaceState};

/// The XDJ-AZ's decks (hardware: 4), whatever the engine's deck count.
pub const DECKS: usize = 4;
use crate::midi::LOG_LEN;
use crate::state::{MidiLogEntry, Snapshot};

/// Port name (CoreMIDI) and USB ids.
pub const PORT_MATCH: &str = "XDJ-AZ";
/// HID jog counts per platter revolution (rekordbox's constant for the AZ).
pub const HID_JOG_COUNTS_PER_REV: f64 = 9720.0;
/// MIDI jog ticks per platter revolution (HID counts / 3). Tunable.
pub const JOG_TICKS_PER_REV: f64 = HID_JOG_COUNTS_PER_REV / 3.0;
/// Side-wheel (pitch bend) sensitivity relative to the top plate's nudge. Tunable.
pub const SIDE_BEND_SCALE: f64 = 1.0;
/// Engine jog ticks per revolution (`deck.rs`: 248 ticks = 1.8 s).
const ENGINE_TICKS_PER_REV: f64 = 248.0;
/// Tempo ranges of TEMPO RANGE, in order (±6, ±10, ±16 %, WIDE).
pub const TEMPO_RANGES: [f64; 4] = [6.0, 10.0, 16.0, 100.0];
/// BEAT JUMP button size, beats.
pub const BEAT_JUMP_BEATS: f64 = 4.0;
/// Pads in BEAT JUMP mode: pairs (REV, FWD) of 1, 2, 4, 8 beats (rekordbox REV1/FWD1 …).
pub const PAD_JUMP_BEATS: [f64; 8] = [-1.0, 1.0, -2.0, 2.0, -4.0, 4.0, -8.0, 8.0];
/// Pads in BEAT LOOP mode (CDJ-3000 default sizes).
pub const PAD_LOOP_BEATS: [f64; 8] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
/// Pads in KEY SHIFT mode: top row +1..+4, bottom row −1..−4 semitones.
pub const PAD_KEY_SHIFT: [f64; 8] = [1.0, 2.0, 3.0, 4.0, -1.0, -2.0, -3.0, -4.0];
/// How near the tempo fader comes to the tempo in use to take over (as `controller::map::Options::pitch_takeover`).
const TEMPO_PICKUP: f64 = 0.05;
/// How near a channel fader or crossfader comes to the value in use to take over.
const FADER_PICKUP: f64 = 0.05;
/// Needle search works only while the deck is paused (CDJ needle lock). Tunable.
pub const NEEDLE_WHILE_PLAYING: bool = false;
/// Stems pads (TRACK SEPARATION mode, SHIFT + BEAT LOOP): pad 1 VOCAL, 2 INST, 3 DRUMS (rekordbox's
/// XDJ-AZ CSV: ActivePartVocal/Inst/Drums on pads 1–3; its pad 4 is the MUTE/SOLO switch), pad 6
/// BASS (not in the CSV), as engine stem indices (STEMS.md: 0 vocals, 1 drums, 2 bass, 3 inst).
/// Pad 5 = all stems back (reset). Unverified on the unit (HARDWARE_TODO.md).
pub const PAD_STEMS: [Option<u8>; 8] = [Some(0), Some(3), Some(1), None, None, Some(2), None, None];
/// Stems pad that brings every stem back.
pub const PAD_STEMS_RESET: usize = 4;
/// Stems pad that switches the other pads between mute (toggle) and solo (rekordbox MUTE/SOLO).
pub const PAD_STEMS_MODE: usize = 3;
/// Jog ring: 72 segments; one revolution = 1.8 s of audio (33⅓ rpm).
pub const RING_SEGMENTS: f64 = 72.0;
pub const RING_SECONDS_PER_REV: f64 = 1.8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PadMode {
    #[default]
    HotCue,
    BeatLoop,
    PadFx,
    BeatJump,
    Keyboard,
    Stems,
    KeyShift,
    Sampler,
}

/// Things the app has to do (the engine has no library browser): poll with
/// `Engine::take_controller_events`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CtlEvent {
    /// LOAD on deck: load the browser's selected track there.
    Load { deck: u8 },
    /// Browse encoder turned (± rows). (Not sent by the unit in session mode yet.)
    Browse { delta: i32 },
    BrowsePress,
    Back,
    /// [ctlview] SHIFT + browse: the zoomed waveforms (± steps; + = closer).
    Zoom { delta: i32 },
    /// [ctlview] A deck's pads were put in another mode on the unit (`rekordbox::PAD_MODES`).
    PadMode { deck: u8, mode: String },
    /// [ctlview] A fader or knob waits until it passes the value in use (`value`): where the hardware stands, 0..1.
    /// `hardware` none: it has taken over.
    Pickup { control: String, deck: u8, hardware: Option<f64>, value: f64 },
    /// TRACK SEARCH forward: load the next track of the current list.
    NextTrack { deck: u8 },
    /// SYNC held: instant double. The engine already copied `from`'s track, position and state to
    /// `deck`; the app updates what it shows for `deck` (track id, cues).
    InstantDouble { deck: u8, from: u8 },
}

#[derive(Default)]
pub struct AzMapper {
    pub shift: [bool; DECKS],
    /// Jog mode: VINYL on = top plate scratches; off = the top bends like the side.
    pub vinyl: [bool; DECKS],
    pub touch: [bool; DECKS],
    shift_touch: [bool; DECKS],
    slip_reverse_held: [bool; DECKS],
    reverse_held: [bool; DECKS],
    beat_jump_size: [f64; DECKS],
    paused_jog_acc: [f64; DECKS],
    paused_jog_at: [f64; DECKS],
    pub pad_mode: [PadMode; DECKS],
    pub prev_pad_mode: [PadMode; DECKS],
    pad_fx_bank: [u8; DECKS],
    pad_fx_page: [u8; DECKS],
    jump_shift: [i8; DECKS],
    pub tempo_reset: [bool; DECKS],
    /// Currently selected layer per physical side: `[left (0 or 2), right (1 or 3)]`.
    pub active_layer: [u8; 2],
    /// When true (external hardware mixer active), mixer CCs bypass soft takeover.
    pub external_mixer: bool,
    loaded_at: Option<(u8, f64)>,
    epoch: Option<std::time::Instant>,
    /// Physical pad index that currently owns `PhysSlot::BuildHold(deck)`.
    build_pad: [Option<u8>; DECKS],
    tempo_msb: [Option<u8>; DECKS],
    needle_msb: [Option<u8>; DECKS],
    /// The tempo faders' soft takeover, and those the app shows as waiting.
    takeover: [Option<Takeover>; DECKS],
    vol_takeover: [Option<Takeover>; DECKS],
    xf_takeover: Option<Takeover>,
    told: Vec<String>,
    loops: LoopPads,
    /// Host time of the message being mapped (seconds, 0 = unknown).
    now: f64,
    /// Stems pads solo instead of mute (pad 4 toggles).
    stem_solo: [bool; DECKS],
    running: Option<u8>,
    partial: Vec<u8>,
    pub log: VecDeque<MidiLogEntry>,
    pub events: Vec<CtlEvent>,
    /// Instant doubles asked for and not carried out yet: (deck, from).
    pub doubles: Vec<(u8, u8)>,
    leds_sent: std::collections::HashMap<(u8, u8), u8>,
    ring_sent: [Option<u8>; 2 * DECKS],
    /// Release ledger keyed by physical slot (`JogTouch` separated from `ShiftJogTouch`).
    holds: HoldLedger,
    /// Active 450 ms refusal double-blinks for LED projection.
    refusal: RefusalFlash,
    /// Bitmask of decks (`1 << deck`) that sent `Bn 64 != 0` (Software Control attach/re-init).
    reinit_decks: u8,
    /// Immediate high-priority LED messages (e.g. `9n 22..29` pad mode press re-emit per rekordbox `0x101b43b58`).
    immediate_leds: Vec<[u8; 3]>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

/// Relative jog/encoder value around 0x40 → signed ticks.
pub fn rel40(v: u8) -> f64 {
    v as f64 - 64.0
}

/// Relative rotary encoder value in 7-bit two's complement (0x01 = +1, 0x7F = −1).
pub fn rel_twos(v: u8) -> i32 {
    if v < 0x40 {
        v as i32
    } else {
        v as i32 - 128
    }
}

impl AzMapper {
    pub fn new() -> AzMapper {
        AzMapper {
            vinyl: [true; DECKS],
            active_layer: [0, 1],
            beat_jump_size: [BEAT_JUMP_BEATS; DECKS],
            ..Default::default()
        }
    }

    pub fn reset_connection(&mut self) {
        self.holds.clear();
        self.refusal.clear();
        self.build_pad = [None; DECKS];
        self.takeover = [None; DECKS];
        self.vol_takeover = [None; DECKS];
        self.xf_takeover = None;
        self.loaded_at = None;
        self.jump_shift = [0; DECKS];
        self.pad_fx_bank = [0; DECKS];
        self.pad_fx_page = [0; DECKS];
        self.prev_pad_mode = [PadMode::default(); DECKS];
        self.tempo_reset = [false; DECKS];
        self.active_layer = [0, 1];
        takeover::tell_none(&mut self.events, &mut self.told);
        self.loops = Default::default();
        self.running = None;
        self.partial.clear();
        self.leds_sent.clear();
        self.ring_sent = [None; 2 * DECKS];
        self.shift = [false; DECKS];
        self.touch = [false; DECKS];
        self.shift_touch = [false; DECKS];
        self.slip_reverse_held = [false; DECKS];
        self.reverse_held = [false; DECKS];
        self.beat_jump_size = [BEAT_JUMP_BEATS; DECKS];
        self.paused_jog_acc = [0.0; DECKS];
        self.paused_jog_at = [0.0; DECKS];
        self.tempo_msb = [None; DECKS];
        self.needle_msb = [None; DECKS];
        self.reinit_decks = 0;
        self.immediate_leds.clear();
    }

    /// Take any immediate priority-100 LED messages emitted during input handling.
    pub fn take_immediate_leds(&mut self) -> Vec<[u8; 3]> {
        std::mem::take(&mut self.immediate_leds)
    }

    /// Take and clear the bitmask of decks (`1 << deck`) awaiting Software Control re-init.
    pub fn take_reinit_decks(&mut self) -> u8 {
        std::mem::replace(&mut self.reinit_decks, 0)
    }

    /// Forget cached LED and jog-ring state for a single deck (e.g. after `Bn 64 != 0` attach).
    pub fn invalidate_deck_leds(&mut self, deck: u8) {
        self.leds_sent.retain(|&(st, note), _| {
            !(st == 0x90 + deck || st == 0x95 + deck || st == 0x99 + deck || (st == 0x9D && note == deck))
        });
        let i = deck as usize;
        if i < DECKS {
            self.ring_sent[i] = None;
            self.ring_sent[i + DECKS] = None;
        }
    }

    /// Forget cached pad, pad-mode button, and `LoadedIndicator` LED state for a single deck
    /// (e.g. on track reload or pad mode button press).
    pub fn invalidate_deck_pad_leds(&mut self, deck: u8) {
        self.leds_sent.retain(|&(st, note), _| {
            !(st == 0x95 + deck
                || st == 0x99 + deck
                || (st == 0x90 + deck && (0x22..=0x29).contains(&note))
                || (st == 0x9D && note == deck))
        });
    }

    /// Enable/disable external-mixer mode (bypasses soft takeover on mixer CCs `B4 0B` and `B4 11..=14`).
    pub fn set_external_mixer(&mut self, on: bool) {
        self.external_mixer = on;
        if on {
            takeover::tell_none(&mut self.events, &mut self.told);
        }
    }

    /// Update active deck layers (`left`: `0` or `2`, `right`: `1` or `3`), releasing holds on any
    /// deck that just went inactive and arming shared-side tempo fader takeover on the newly active deck.
    pub fn set_active_layers(&mut self, left: u8, right: u8) -> Vec<Command> {
        let mut released = Vec::new();
        for (side, new_deck) in [(0usize, left & 2), (1usize, (right & 2) | 1)] {
            let old = self.active_layer[side];
            if old != new_deck {
                self.active_layer[side] = new_deck;
                released.extend(self.release_deck_holds(old));
                self.takeover[new_deck as usize].get_or_insert_default().needs_pickup = true;
            }
        }
        released
    }

    fn current_now(&self) -> f64 {
        if self.now > 0.0 {
            self.now
        } else {
            self.epoch.map(|e| e.elapsed().as_secs_f64()).unwrap_or(0.0)
        }
    }

    fn host_now(&mut self) -> f64 {
        if self.now > 0.0 {
            self.now
        } else {
            self.epoch.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64()
        }
    }

    fn release_deck_pad_holds(&mut self, deck: u8) -> Vec<Command> {
        let released = self.holds.release_matching(|slot| match *slot {
            PhysSlot::Hotcue { deck: d, .. }
            | PhysSlot::FxPad { deck: d, .. }
            | PhysSlot::BuildHold(d)
            | PhysSlot::SamplerPad { deck: d, .. } => d == deck,
            _ => false,
        });
        self.build_pad[deck as usize] = None;
        released
    }

    fn release_deck_holds(&mut self, deck: u8) -> Vec<Command> {
        let mut released = self.release_deck_pad_holds(deck);
        released.extend(self.holds.release_matching(|slot| match *slot {
            PhysSlot::JogTouch(d) | PhysSlot::ShiftJogTouch(d) | PhysSlot::Cue(d) | PhysSlot::Shift(d) => d == deck,
            _ => false,
        }));
        self.touch[deck as usize] = false;
        self.shift_touch[deck as usize] = false;
        self.shift[deck as usize] = false;
        released
    }

    fn take_pad_hold(&mut self, deck: u8, pad: u8) -> Option<Command> {
        if let Some(c) = self.holds.release(PhysSlot::Hotcue { deck, index: pad }) {
            return Some(c);
        }
        if let Some(c) = self.holds.release(PhysSlot::FxPad { deck, slot: pad }) {
            return Some(c);
        }
        if let Some(c) = self.holds.release(PhysSlot::SamplerPad { deck, slot: pad }) {
            return Some(c);
        }
        if self.build_pad[deck as usize] == Some(pad) {
            self.build_pad[deck as usize] = None;
            return self.holds.release(PhysSlot::BuildHold(deck));
        }
        None
    }

    fn surface_state(&self) -> SurfaceState<'_> {
        SurfaceState {
            vinyl: &self.vinyl,
            tempo_reset: &self.tempo_reset,
            pad_mode: &self.pad_mode,
            prev_pad_mode: &self.prev_pad_mode,
            pad_fx_bank: &self.pad_fx_bank,
            pad_fx_page: &self.pad_fx_page,
            stem_solo: &self.stem_solo,
            slip_reverse: &self.slip_reverse_held,
            refusal: &self.refusal,
        }
    }

    /// Something else set a value one of the unit's own faders sets (`Runner::takeover_keys`): it waits until it passes it.
    pub fn note_other(&mut self, key: &str) {
        if let Some(t) = key.strip_prefix("deck.pitch/").and_then(|d| self.takeover.get_mut(d.parse::<usize>().ok()?)) {
            t.get_or_insert_default().needs_pickup = true;
        } else if let Some(t) = key.strip_prefix("deck.volume/").and_then(|d| self.vol_takeover.get_mut(d.parse::<usize>().ok()?)) {
            t.get_or_insert_default().needs_pickup = true;
        } else if key == "crossfader" {
            self.xf_takeover.get_or_insert_default().needs_pickup = true;
        }
    }

    /// `feed` with the messages' host time (seconds).
    pub fn feed_at(&mut self, bytes: &[u8], snap: &Snapshot, t: f64) -> Vec<Command> {
        self.now = t;
        self.feed(bytes, snap)
    }

    /// The tempo fader stands at `value`: the same rule as every other controller's.
    fn tempo(&mut self, deck: u8, value: f64, snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        let i = deck as usize;
        if self.tempo_reset[i] {
            return (Vec::new(), Some("tempo reset locked at 0%".into()));
        }
        // Shared physical tempo fader across layers 1<->3 and 2<->4 requires pickup after switch.
        let side = (deck & 1) as usize;
        if self.active_layer[side] != deck {
            self.active_layer[side] = deck;
            self.takeover[i].get_or_insert_default().needs_pickup = true;
        }
        let ds = &snap.decks[i];
        let thr = takeover::pitch_window(TEMPO_PICKUP, ds.pitch_range);
        let heard = ds.playing || ds.running || ds.synced;
        let t = self.takeover[i].get_or_insert(Takeover::new(heard || ds.pitch.abs() > thr));
        let follows = takeover::follows(snap, i);
        let m = Move { hw: value, engine: ds.pitch, thr, now: self.now, seen: takeover::seen_at(snap), free: false, ignored: follows, live: true };
        let ok = t.takes(&m);
        takeover::tell(&mut self.events, &mut self.told, &format!("deck.pitch/{deck}"), deck, (!ok).then_some(value), ds.pitch);
        if ok {
            return (vec![Command::Pitch { deck, value }], None);
        }
        if let Some(cmds) = (!follows).then(|| widen(deck, ds, &TEMPO_RANGES)).flatten() {
            return (cmds, Some("the tempo range is widened to hold the tempo".into()));
        }
        (Vec::new(), Some(format!("soft takeover: waiting (control {value:.3}, engine {:.3})", ds.pitch)))
    }

    fn volume(&mut self, deck: u8, value: f64, snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        let i = deck as usize;
        let ds = &snap.decks[i];
        if self.external_mixer {
            takeover::tell(&mut self.events, &mut self.told, &format!("deck.volume/{deck}"), deck, None, ds.volume);
            return (vec![Command::Volume { deck, value }], None);
        }
        let heard = ds.playing || ds.running;
        let t = self.vol_takeover[i].get_or_insert(Takeover::new(heard && (ds.volume - value).abs() > FADER_PICKUP));
        let m = Move { hw: value, engine: ds.volume, thr: FADER_PICKUP, now: self.now, seen: takeover::seen_at(snap), free: false, ignored: false, live: true };
        let ok = t.takes(&m);
        takeover::tell(&mut self.events, &mut self.told, &format!("deck.volume/{deck}"), deck, (!ok).then_some(value), ds.volume);
        if ok {
            (vec![Command::Volume { deck, value }], None)
        } else {
            (Vec::new(), Some(format!("soft takeover: waiting (control {value:.3}, engine {:.3})", ds.volume)))
        }
    }

    fn crossfader(&mut self, value: f64, snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        if self.external_mixer {
            takeover::tell(&mut self.events, &mut self.told, "crossfader", 0, None, snap.crossfader);
            return (vec![Command::Crossfader { value }], None);
        }
        let heard = snap.decks.iter().take(DECKS).any(|d| d.playing || d.running);
        let t = self.xf_takeover.get_or_insert(Takeover::new(heard && (snap.crossfader - value).abs() > FADER_PICKUP));
        let m = Move { hw: value, engine: snap.crossfader, thr: FADER_PICKUP, now: self.now, seen: takeover::seen_at(snap), free: false, ignored: false, live: true };
        let ok = t.takes(&m);
        takeover::tell(&mut self.events, &mut self.told, "crossfader", 0, (!ok).then_some(value), snap.crossfader);
        if ok {
            (vec![Command::Crossfader { value }], None)
        } else {
            (Vec::new(), Some(format!("soft takeover: waiting (control {value:.3}, engine {:.3})", snap.crossfader)))
        }
    }

    fn emit_pad_mode(&mut self, deck: u8, mode: PadMode) -> Vec<Command> {
        let i = deck as usize;
        let released = if self.pad_mode[i] != mode {
            self.prev_pad_mode[i] = self.pad_mode[i];
            self.pad_mode[i] = mode;
            self.release_deck_pad_holds(deck)
        } else {
            Vec::new()
        };
        let name = match mode {
            PadMode::HotCue => "hot_cue",
            PadMode::BeatLoop => "beat_loop",
            PadMode::PadFx if self.pad_fx_bank[i] == 0 => "pad_fx1",
            PadMode::PadFx => "pad_fx2",
            PadMode::BeatJump => "beat_jump",
            PadMode::Stems => "stems",
            PadMode::KeyShift => "key_shift",
            PadMode::Sampler => "sampler",
            PadMode::Keyboard => return released,
        };
        self.events.push(CtlEvent::PadMode { deck, mode: name.into() });
        released
    }

    fn instant_double(&mut self, deck: u8, snap: &Snapshot, reason: &str) -> (Vec<Command>, Option<String>) {
        let ds = &snap.decks[deck as usize];
        // From the master deck, else the paired deck (1↔2, 3↔4).
        let from = match snap.master {
            m if m >= 0 && m as u8 != deck && snap.decks[m as usize].loaded => m as u8,
            _ => deck ^ 1,
        };
        if !snap.decks[from as usize].loaded {
            return (Vec::new(), Some(format!("{reason}: instant double, but the other deck is empty")));
        }
        if ds.playing {
            return (Vec::new(), Some(format!("{reason}: instant double refused, this deck is playing")));
        }
        self.events.push(CtlEvent::InstantDouble { deck, from });
        self.doubles.push((deck, from));
        (Vec::new(), Some(format!("{reason}: instant double from deck {}", from + 1)))
    }

    /// A pad or button for a loop of `beats`: the one that started the loop ends it, however long it is by now.
    fn loop_pad(&mut self, deck: u8, beats: f64, snap: &Snapshot) -> Command {
        let ends = snap.decks[deck as usize].loop_is(beats) || self.loops.started(deck, beats, snap);
        if !ends {
            self.loops.start(deck, beats, self.now);
        }
        Command::Loop { deck, beats: if ends { 0.0 } else { beats } }
    }

    fn resize_loop(deck: u8, ds: &crate::state::DeckSnap, factor: f64) -> Command {
        let cur = if ds.loop_beats > 0.0 {
            ds.loop_beats
        } else if ds.loop_start.is_finite() && ds.loop_end.is_finite() {
            let bpm = if ds.bpm > 0.0 { ds.bpm } else { 120.0 };
            (ds.loop_end - ds.loop_start) * (bpm / 60.0)
        } else {
            4.0
        };
        Command::Loop { deck, beats: (cur * factor).clamp(crate::command::MIN_LOOP_BEATS, 64.0) }
    }

    /// Feed raw MIDI bytes (SysEx and realtime skipped). Returns the commands.
    pub fn feed(&mut self, bytes: &[u8], snap: &Snapshot) -> Vec<Command> {
        self.loops.look(snap);
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue;
            }
            if b >= 0xF0 {
                self.running = None;
                self.partial.clear();
                continue;
            }
            if b & 0x80 != 0 {
                self.running = Some(b);
                self.partial.clear();
                self.partial.push(b);
                continue;
            }
            let Some(st) = self.running else { continue };
            if self.partial.is_empty() {
                self.partial.push(st);
            }
            self.partial.push(b);
            let need = if matches!(st & 0xF0, 0xC0 | 0xD0) { 2 } else { 3 };
            if self.partial.len() == need {
                let msg = std::mem::take(&mut self.partial);
                let (cmds, note) = self.map(&msg, snap);
                // Jog ticks are many per second: log only the first of a run.
                let jog = msg[0] & 0xF0 == 0xB0 && matches!(msg[1], 0x21 | 0x22);
                let repeat = jog && self.log.back().is_some_and(|e| e.bytes.get(..5) == Some(&hex(&msg)[..5]));
                if !repeat {
                    self.push_log(&msg, cmds.first(), note);
                }
                out.extend(cmds);
            }
        }
        out
    }

    /// [units] The unit went away: commands that let go of everything it held.
    pub fn let_go(&mut self) -> Vec<Command> {
        self.touch = [false; DECKS];
        self.shift_touch = [false; DECKS];
        self.shift = [false; DECKS];
        self.paused_jog_acc = [0.0; DECKS];
        self.paused_jog_at = [0.0; DECKS];
        self.build_pad = [None; DECKS];
        self.refusal.clear();
        let up = self.holds.release_all();
        takeover::tell_none(&mut self.events, &mut self.told);
        up
    }

    fn push_log(&mut self, msg: &[u8], cmd: Option<&Command>, note: Option<String>) {
        if self.log.len() >= LOG_LEN {
            self.log.pop_front();
        }
        self.log.push_back(MidiLogEntry {
            bytes: hex(msg),
            command: cmd.and_then(|c| serde_json::to_value(c).ok()),
            note,
        });
    }

    /// Map one complete message: commands (usually 0 or 1) and a note for the log.
    pub fn map(&mut self, msg: &[u8], snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        let (kind, ch, d1) = (msg[0] & 0xF0, msg[0] & 0x0F, msg.get(1).copied().unwrap_or(0));
        let pad = (d1 / 0x13) as usize + if ch >= 9 { 4 } else { 0 };
        let press = kind == 0x90 && msg.get(2).is_some_and(|v| *v > 0);
        if matches!(kind, 0x80 | 0x90) && ch < 4 && matches!(d1, 0x01 | 0x20 | 0x48 | 0x3F) {
            return self.map_held(msg, press, snap);
        }
        if !matches!(kind, 0x80 | 0x90) || !(5..=12).contains(&ch) || pad >= 8 {
            return self.map_message(msg, snap);
        }
        // A pad: its press ends when it comes up, whichever message that is by then (SHIFT, another pad mode, the unit's
        // other deck: 1/3, 2/4).
        let deck = (ch - 5) % 4;
        let pad_u8 = pad as u8;
        let up = self.take_pad_hold(deck, pad_u8).or_else(|| self.take_pad_hold(deck ^ 2, pad_u8));
        match (up, press) {
            (Some(c), false) => {
                if let Command::Hotcue { deck: d, .. } = c {
                    self.paused_jog_acc[d as usize] = 0.0;
                    self.paused_jog_at[d as usize] = 0.0;
                }
                (vec![c], Some("pad: let go".into()))
            }
            (up, _) => {
                let (mut v, note) = self.map_message(msg, snap);
                let mut prior = Vec::new();
                for c in &v {
                    let prev = match *c {
                        Command::Hotcue { deck, index, action: HotcueAction::Trigger, .. } => {
                            self.holds.press(
                                PhysSlot::Hotcue { deck, index },
                                Command::Hotcue { deck, index, action: HotcueAction::Release, seconds: None },
                            )
                        }
                        Command::FxPad { unit, deck, kind, beats, part, down: true } => {
                            self.holds.press(
                                PhysSlot::FxPad { deck, slot: pad_u8 },
                                Command::FxPad { unit, deck, kind, beats, part, down: false },
                            )
                        }
                        Command::BuildHold { deck, .. } => {
                            self.build_pad[deck as usize] = Some(pad_u8);
                            self.holds.press(PhysSlot::BuildHold(deck), Command::BuildRelease { deck })
                        }
                        Command::SamplerPad { slot, down: true, deck } => {
                            self.holds.press(
                                PhysSlot::SamplerPad { deck, slot: pad_u8 },
                                Command::SamplerPad { slot, down: false, deck },
                            )
                        }
                        _ => None,
                    };
                    prior.extend(prev);
                }
                v.splice(0..0, up.into_iter().chain(prior));
                (v, note)
            }
        }
    }

    /// CUE, the platter (`0x20` vs `0x48` kept separate), and SHIFT of decks 1/3 and 2/4 are one physical control per side.
    /// Its other deck chosen while one is held: the release is the held one's, and a new press ends the one whose release never came.
    fn map_held(&mut self, msg: &[u8], press: bool, snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        let (deck, d1) = (msg[0] & 0x0F, msg[1]);
        let other = deck ^ 2;
        let holds = |m: &Self, d: u8| match d1 {
            0x01 => m.holds.is_held(PhysSlot::Cue(d)),
            0x3F => m.shift[d as usize],
            0x20 => m.touch[d as usize] || m.holds.is_held(PhysSlot::JogTouch(d)),
            0x48 => m.shift_touch[d as usize] || m.holds.is_held(PhysSlot::ShiftJogTouch(d)),
            _ => false,
        };
        if !holds(self, other) || (!press && holds(self, deck)) {
            return self.map_message(msg, snap);
        }
        let (mut v, note) = self.map_message(&[0x90 | other, d1, 0], snap);
        if !press {
            return (v, note);
        }
        let (down, note) = self.map_message(msg, snap);
        v.extend(down);
        (v, note)
    }

    fn map_message(&mut self, msg: &[u8], snap: &Snapshot) -> (Vec<Command>, Option<String>) {
        let status = msg[0];
        let d1 = msg.get(1).copied().unwrap_or(0);
        let mut d2 = msg.get(2).copied().unwrap_or(0);
        let kind = status & 0xF0;
        let ch = status & 0x0F;
        if kind == 0x80 {
            d2 = 0;
        }
        let press = d2 > 0;
        let one = |c: Command| (vec![c], None);
        let none = |n: &str| (Vec::new(), Some(n.to_string()));
        match (kind, ch) {
            (0x80 | 0x90, 0..=3) => {
                let deck = ch;
                let i = deck as usize;
                let ds = &snap.decks[i];
                match d1 {
                    0x3F => {
                        self.shift[i] = press;
                        (Vec::new(), Some(format!("shift {}", if press { "held" } else { "released" })))
                    }
                    0x20 => {
                        self.touch[i] = press;
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        if press {
                            // Letting go always counts, whatever VINYL says by then: else the deck stays held, silent.
                            if self.vinyl[i] {
                                let prev = self.holds.press(PhysSlot::JogTouch(deck), Command::JogTouch { deck, down: false });
                                let mut out = prev.into_iter().collect::<Vec<_>>();
                                out.push(Command::JogTouch { deck, down: true });
                                (out, None)
                            } else {
                                none("jog touch: vinyl mode off (top plate bends)")
                            }
                        } else {
                            let rel = self.holds.release(PhysSlot::JogTouch(deck)).unwrap_or(Command::JogTouch { deck, down: false });
                            one(rel)
                        }
                    }
                    0x48 => {
                        // Separate SHIFT + JogTouch slot: never emits JogTouch { down: true } while playing (needle lock).
                        self.shift_touch[i] = press;
                        if press {
                            if ds.playing && !NEEDLE_WHILE_PLAYING {
                                none("shift + jog touch: pause first (needle lock)")
                            } else {
                                none("shift + jog touch: search ready")
                            }
                        } else {
                            let rel = self.holds.release(PhysSlot::ShiftJogTouch(deck));
                            (rel.into_iter().collect(), None)
                        }
                    }
                    0x21 => {
                        // Hardcoded in rekordbox 7 MidiMapXDJAZ::getMidiInputData (0x101b42968):
                        // SLIP REVERSE (no shift) / REVERSE (with shift), latched per press so
                        // releasing SHIFT first still clears the right mode.
                        if !press {
                            if self.slip_reverse_held[i] {
                                self.slip_reverse_held[i] = false;
                                self.immediate_leds.push([0x90 + deck, 0x21, 0x00]);
                                return (vec![Command::SlipReverse { deck, on: false }], Some("slip reverse off".into()));
                            }
                            if self.reverse_held[i] {
                                self.reverse_held[i] = false;
                                return (vec![Command::Reverse { deck, on: false }], Some("reverse off".into()));
                            }
                            return (Vec::new(), None);
                        }
                        if self.shift[i] {
                            self.reverse_held[i] = true;
                            return (vec![Command::Reverse { deck, on: true }], Some("reverse on".into()));
                        }
                        self.slip_reverse_held[i] = true;
                        self.immediate_leds.push([0x90 + deck, 0x21, 0x7F]);
                        return (vec![Command::SlipReverse { deck, on: true }], Some("slip reverse on".into()));
                    }
                    0x01 => {
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        if press {
                            let prev = self.holds.press(PhysSlot::Cue(deck), Command::Cue { deck, down: false });
                            let mut out = prev.into_iter().collect::<Vec<_>>();
                            out.push(Command::Cue { deck, down: true });
                            (out, None)
                        } else {
                            let rel = self.holds.release(PhysSlot::Cue(deck)).unwrap_or(Command::Cue { deck, down: false });
                            one(rel)
                        }
                    }
                    _ if !press => (Vec::new(), None),
                    0x00 => {
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        one(Command::TogglePlay { deck })
                    }
                    0x1F => {
                        if ds.synced {
                            self.note_other(&format!("deck.pitch/{deck}"));
                            return one(Command::SyncMode { deck, on: false });
                        }
                        if !ds.loaded || !(ds.bpm > 0.0) {
                            let now_s = self.host_now();
                            self.refusal.trigger_control(deck, ControlId::Sync, now_s);
                            let why = if !ds.loaded { "deck empty" } else { "no BPM / beat grid" };
                            return none(&format!("sync refused: {why}"));
                        }
                        self.tempo_reset[i] = false;
                        self.note_other(&format!("deck.pitch/{deck}"));
                        one(Command::SyncMode { deck, on: true })
                    }
                    0x47 => {
                        self.tempo_reset[i] = false;
                        self.instant_double(deck, snap, "sync held")
                    }
                    0x1E => {
                        let elig = domain::master_eligibility(snap, i);
                        if !matches!(elig, MasterEligibility::Allowed) {
                            let now_s = self.host_now();
                            self.refusal.trigger_control(deck, ControlId::Master, now_s);
                            let note = match elig {
                                MasterEligibility::NoTrack => "master refused: deck empty".to_string(),
                                MasterEligibility::NoBpm => "master refused: no BPM / beat grid".to_string(),
                                MasterEligibility::AnotherDeckPlaying { leader } => {
                                    format!("master refused: deck {} is playing", leader + 1)
                                }
                                MasterEligibility::Allowed => unreachable!(),
                            };
                            return (Vec::new(), Some(note));
                        }
                        one(Command::Master { deck })
                    }
                    0x14 => one(Command::KeySync { deck, on: !ds.key_sync }),
                    0x11 => one(Command::Keylock { deck, on: !ds.keylock }),
                    0x13 => {
                        // Pioneer XDJ-AZ TEMPO RESET: toggle-to-0% lock.
                        self.tempo_reset[i] = !self.tempo_reset[i];
                        self.note_other(&format!("deck.pitch/{deck}"));
                        if self.tempo_reset[i] {
                            let pitch = Command::Pitch { deck, value: 0.0 };
                            let cmds = if ds.synced { vec![Command::SyncMode { deck, on: false }, pitch] } else { vec![pitch] };
                            (cmds, Some("tempo reset: on (locked to 0%)".into()))
                        } else {
                            (Vec::new(), Some("tempo reset: off (fader waits to take over)".into()))
                        }
                    }
                    0x10 => {
                        // The next wider one (a deck starts at 8 %, which the unit doesn't have), then from the start.
                        let next = TEMPO_RANGES.iter().copied().find(|r| *r > ds.pitch_range + 1e-9).unwrap_or(TEMPO_RANGES[0]);
                        one(Command::PitchRange { deck, percent: next })
                    }
                    0x12 => {
                        self.vinyl[i] = !self.vinyl[i];
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        // Turned off under the hand: the platter lets the deck go, it bends from now on.
                        let go = if !self.vinyl[i] && self.touch[i] {
                            let rel = self.holds.release(PhysSlot::JogTouch(deck)).unwrap_or(Command::JogTouch { deck, down: false });
                            vec![rel]
                        } else {
                            Vec::new()
                        };
                        (go, Some(format!("vinyl (jog) mode {}", if self.vinyl[i] { "on" } else { "off" })))
                    }
                    0x1A => one(Command::Quantize { deck, on: !ds.quantize }),
                    0x2C => one(Command::Slip { deck, on: !ds.slip }),
                    0x0A => one(Command::MemoryCue { deck, action: MemoryAction::Set, seconds: None }),
                    0x0D => one(Command::MemoryCue { deck, action: MemoryAction::Delete, seconds: None }),
                    0x0B => {
                        if !ds.loop_start.is_nan() {
                            one(Self::resize_loop(deck, ds, 2.0))
                        } else {
                            one(Command::CallCue { deck, direction: 1 })
                        }
                    }
                    0x0C => {
                        if !ds.loop_start.is_nan() {
                            one(Self::resize_loop(deck, ds, 0.5))
                        } else {
                            one(Command::CallCue { deck, direction: -1 })
                        }
                    }
                    0x36 => none("needle search touch"),
                    0x06 => one(Command::LoopIn { deck }),
                    0x45 => {
                        self.loops.start(deck, 4.0, self.now);
                        one(Command::Loop { deck, beats: 4.0 })
                    }
                    0x07 => one(Command::LoopOut { deck }),
                    0x08 => one(Command::Reloop { deck }),
                    0x43 => {
                        if !ds.loop_start.is_nan() {
                            one(Self::resize_loop(deck, ds, 0.5))
                        } else {
                            self.loops.start(deck, 4.0, self.now);
                            one(Command::Loop { deck, beats: 4.0 })
                        }
                    }
                    0x44 => {
                        if !ds.loop_start.is_nan() {
                            one(Self::resize_loop(deck, ds, 2.0))
                        } else {
                            self.loops.start(deck, 8.0, self.now);
                            one(Command::Loop { deck, beats: 8.0 })
                        }
                    }
                    0x16 => one(Command::BeatJump { deck, beats: self.beat_jump_size[i] }),
                    0x18 => one(Command::BeatJump { deck, beats: -self.beat_jump_size[i] }),
                    0x17 => {
                        self.beat_jump_size[i] = (self.beat_jump_size[i] * 2.0).clamp(0.125, 64.0);
                        none(&format!("beat jump size: {} beats", self.beat_jump_size[i]))
                    }
                    0x19 => {
                        self.beat_jump_size[i] = (self.beat_jump_size[i] * 0.5).clamp(0.125, 64.0);
                        none(&format!("beat jump size: {} beats", self.beat_jump_size[i]))
                    }
                    0x02 => (vec![Command::BeatJump { deck, beats: 1.0 }], Some("search ►: one beat per press".into())),
                    0x03 => (vec![Command::BeatJump { deck, beats: -1.0 }], Some("search ◄: one beat per press".into())),
                    0x05 => (vec![Command::Seek { deck, seconds: 0.0 }], Some("track search ◄: back to the start".into())),
                    0x04 => {
                        self.events.push(CtlEvent::NextTrack { deck });
                        none("track search forward: next track (app)")
                    }
                    0x34 => (vec![Command::CycleAutoCue], Some("auto cue: cycle".into())),
                    0x51 => {
                        let now = if self.now > 0.0 {
                            self.now
                        } else {
                            self.epoch.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64()
                        };
                        let twice = self.loaded_at.replace((deck, now)).is_some_and(|(p, t)| p == deck && (now - t) >= 0.0 && (now - t) < 0.3);
                        if twice && !ds.playing {
                            let from = match snap.master {
                                m if m >= 0 && m as u8 != deck && snap.decks[m as usize].loaded => m as u8,
                                _ => deck ^ 1,
                            };
                            if snap.decks[from as usize].loaded {
                                self.loaded_at = None;
                                return self.instant_double(deck, snap, "load double-click");
                            }
                        }
                        self.events.push(CtlEvent::Load { deck });
                        none("load (app)")
                    }
                    0x22..=0x29 => {
                        let mode = match d1 {
                            0x22 => PadMode::HotCue,
                            0x23 => PadMode::BeatLoop,
                            0x24 => PadMode::PadFx,
                            0x25 => PadMode::BeatJump,
                            0x26 => PadMode::Keyboard,
                            0x27 => PadMode::Stems,
                            0x28 => PadMode::KeyShift,
                            _ => PadMode::Sampler,
                        };
                        let released = self.emit_pad_mode(deck, mode);
                        self.invalidate_deck_pad_leds(deck);
                        // Rekordbox 0x101b43b58: immediately re-emit mode button LED at priority 100.
                        let vel = if d1 <= 0x25 { 0x3B } else { 0x1E };
                        self.immediate_leds.push([0x90 + deck, d1, vel]);
                        (released, Some(format!("pad mode {:?}", self.pad_mode[i])))
                    }
                    0x33 | 0x61 if ch == 0 => {
                        self.events.push(CtlEvent::BrowsePress);
                        none("browse press (app)")
                    }
                    0x32 if ch == 0 => {
                        self.events.push(CtlEvent::Back);
                        none("back (app)")
                    }
                    0x5F if ch == 0 => {
                        self.events.push(CtlEvent::BrowsePress);
                        none("area (back + shift): toggle browser view (app)")
                    }
                    0x30 if ch == 0 => none("tag track (not supported in Summit)"),
                    0x62 if ch == 0 => none("related tracks (not supported in Summit)"),
                    0x31 | 0x5D if ch == 0 => none("track filter (not supported in Summit)"),
                    0x15 => {
                        let released = self.set_active_layers(
                            if deck % 2 == 0 { deck } else { self.active_layer[0] },
                            if deck % 2 == 1 { deck } else { self.active_layer[1] },
                        );
                        (released, Some(format!("deck select: deck {}", deck + 1)))
                    }
                    _ => none("unmapped deck button"),
                }
            }
            (0x80 | 0x90, 5..=12) => {
                let deck = (ch - 5) % 4;
                let i = deck as usize;
                let pad = (d1 / 0x13) as usize + if ch >= 9 { 4 } else { 0 };
                let off = d1 % 0x13;
                // [build] Held in PAD FX, SHIFT + pads 1 to 4 (no function in rekordbox's file) build up over 16 beats, Lift,
                // Echo, Roll, Pump; the pad up lets go on the beat, whichever way SHIFT is by then.
                if off == 0x08 && pad < 4 && press {
                    let kind = crate::fx::BuildKind::ALL[pad];
                    return (vec![Command::BuildSelect { kind }, Command::BuildHold { deck, beats: 16.0 }], Some(format!("build: {}", kind.name())));
                }
                if off == 0x08 && pad >= 4 && press {
                    return match pad {
                        4 => {
                            self.pad_fx_bank[i] = 0;
                            let released = self.emit_pad_mode(deck, PadMode::PadFx);
                            (released, Some("pad FX1 bank".into()))
                        }
                        5 => {
                            self.pad_fx_bank[i] = 1;
                            let released = self.emit_pad_mode(deck, PadMode::PadFx);
                            (released, Some("pad FX2 bank".into()))
                        }
                        6 => {
                            self.pad_fx_page[i] = 0;
                            none("pad FX page 1 (slots 1-8)")
                        }
                        _ => {
                            self.pad_fx_page[i] = 1;
                            none("pad FX page 2 (slots 9-16)")
                        }
                    };
                }
                if (0x04..=0x07).contains(&off) && pad < 8 {
                    // [fx] PAD FX1 / FX2 (slots 1–8, 9–16): the effect plays while the pad is held.
                    let bank_idx = if off <= 0x05 { 0 } else { 1 };
                    let mut out = if press {
                        let page = off % 2;
                        let mode_changed = self.pad_mode[i] != PadMode::PadFx || self.pad_fx_bank[i] != bank_idx;
                        self.pad_fx_bank[i] = bank_idx;
                        self.pad_fx_page[i] = page;
                        if mode_changed {
                            self.emit_pad_mode(deck, PadMode::PadFx)
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                    let bank = if bank_idx == 0 { &crate::controller::rekordbox::PAD_FX1 } else { &crate::controller::rekordbox::PAD_FX2 };
                    let slot = pad + if off % 2 == 1 { 8 } else { 0 };
                    let (name, beats) = bank[slot];
                    let Ok(kind) = serde_json::from_value::<crate::fx::FxKind>(serde_json::Value::String(name.into())) else {
                        return (out, Some("pad FX: unknown effect".to_string()));
                    };
                    out.push(Command::FxPad { unit: crate::fx::PAD_UNIT as u8, deck, kind, beats, part: 0, down: press });
                    return (out, Some(format!("pad FX {name} {beats} beat{}", if press { "" } else { " off" })));
                }
                if (0x11..=0x12).contains(&off) && pad < 8 {
                    // [sampler] SHIFT + pad stops it.
                    let slot = crate::sampler::pad_slot(snap.sampler.bank, deck, pad as u8);
                    return match (off, press) {
                        (0x11, _) => (vec![Command::SamplerPad { slot, down: press, deck }], press.then(|| format!("sampler slot {}", slot + 1))),
                        (_, true) => (vec![Command::SamplerStop { slot }], Some(format!("sampler slot {}: stop", slot + 1))),
                        _ => (Vec::new(), None),
                    };
                }
                if off == 0x00 && pad < 8 && !press {
                    self.paused_jog_acc[i] = 0.0;
                    self.paused_jog_at[i] = 0.0;
                    return one(Command::Hotcue { deck, index: pad as u8, action: HotcueAction::Release, seconds: None });
                }
                if !press {
                    return (Vec::new(), None);
                }
                if pad >= 8 {
                    return none("unmapped pad");
                }
                let ds = &snap.decks[deck as usize];
                match off {
                    0x00 => {
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        let set = !ds.hotcues[pad].is_nan();
                        let action = if set { HotcueAction::Trigger } else { HotcueAction::Set };
                        one(Command::Hotcue { deck, index: pad as u8, action, seconds: None })
                    }
                    0x01 => (
                        vec![Command::Hotcue { deck, index: pad as u8, action: HotcueAction::Clear, seconds: None }],
                        Some("shift + pad: delete hot cue".into()),
                    ),
                    0x02 | 0x03 => one(self.loop_pad(deck, PAD_LOOP_BEATS[pad], snap)),
                    0x09 => {
                        let scale = 2.0_f64.powi(self.jump_shift[i] as i32);
                        one(Command::BeatJump { deck, beats: PAD_JUMP_BEATS[pad] * scale })
                    }
                    0x0A => match pad {
                        6 => {
                            self.jump_shift[i] = (self.jump_shift[i] - 1).max(-4);
                            let lo = 2.0_f64.powi(self.jump_shift[i] as i32);
                            none(&format!("beat jump page: {}..{} beats", lo, 8.0 * lo))
                        }
                        7 => {
                            self.jump_shift[i] = (self.jump_shift[i] + 1).min(3);
                            let lo = 2.0_f64.powi(self.jump_shift[i] as i32);
                            none(&format!("beat jump page: {}..{} beats", lo, 8.0 * lo))
                        }
                        _ => {
                            let scale = 2.0_f64.powi(self.jump_shift[i] as i32);
                            one(Command::BeatJump { deck, beats: PAD_JUMP_BEATS[pad] * scale })
                        }
                    },
                    0x0F => {
                        let s = PAD_KEY_SHIFT[pad];
                        let s = if (ds.key_shift - s).abs() < 1e-6 { 0.0 } else { s };
                        one(Command::KeyShift { deck, semitones: s })
                    }
                    0x10 => match pad {
                        6 => one(Command::KeyShift { deck, semitones: (ds.key_shift - 1.0).clamp(-12.0, 12.0) }),
                        7 => one(Command::KeyShift { deck, semitones: (ds.key_shift + 1.0).clamp(-12.0, 12.0) }),
                        _ => (vec![Command::KeyShift { deck, semitones: 0.0 }], Some("key shift reset".into())),
                    },
                    0x08 => none("pad FX: shift + pad (unmapped)"),
                    0x0B | 0x0C => none("keyboard: not in the engine yet"),
                    0x0D | 0x0E if pad == PAD_STEMS_MODE => {
                        let i = deck as usize;
                        self.stem_solo[i] = !self.stem_solo[i];
                        none(if self.stem_solo[i] { "stems pads: solo" } else { "stems pads: mute" })
                    }
                    0x0D | 0x0E if pad == PAD_STEMS_RESET => (
                        vec![Command::Stem { deck, stem: 0, action: crate::stems::StemAction::Reset, level: None }],
                        Some("stems: all back".into()),
                    ),
                    0x0D | 0x0E => match PAD_STEMS[pad] {
                        Some(stem) => {
                            // SHIFT + pad (0x0E) solos; so does the pad in SOLO mode.
                            let solo = off == 0x0E || self.stem_solo[deck as usize];
                            let action = if solo { crate::stems::StemAction::Solo } else { crate::stems::StemAction::Toggle };
                            one(Command::Stem { deck, stem, action, level: None })
                        }
                        None => none("stems: no stem on this pad"),
                    },
                    _ => none("unmapped pad"),
                }
            }
            (0x80 | 0x90, 4) => {
                if !press {
                    return (Vec::new(), None);
                }
                match d1 {
                    0x33 | 0x61 => {
                        self.events.push(CtlEvent::BrowsePress);
                        none("browse press (app)")
                    }
                    0x32 => {
                        self.events.push(CtlEvent::Back);
                        none("back (app)")
                    }
                    0x5F => {
                        self.events.push(CtlEvent::BrowsePress);
                        none("area (back + shift): toggle browser view (app)")
                    }
                    0x30 => none("tag track (not supported in Summit)"),
                    0x62 => none("related tracks (not supported in Summit)"),
                    0x31 | 0x5D => none("track filter (not supported in Summit)"),
                    _ => none("unmapped browser/mixer button"),
                }
            }
            (0xB0, 0..=3) => {
                let deck = ch;
                let i = deck as usize;
                let scale = ENGINE_TICKS_PER_REV / JOG_TICKS_PER_REV;
                match d1 {
                    0x22 | 0x21 | 0x26 => {
                        let raw = rel40(d2);
                        if raw == 0.0 {
                            return none("jog: zero delta");
                        }
                        if d1 == 0x22 && self.vinyl[i] && self.touch[i] {
                            self.paused_jog_acc[i] = 0.0;
                            self.paused_jog_at[i] = 0.0;
                            return one(Command::Jog { deck, delta: raw * scale, mode: JogMode::Scratch });
                        }
                        let step = if d1 == 0x22 { raw * scale } else { raw * scale * SIDE_BEND_SCALE };
                        if !snap.decks[i].playing && (!self.touch[i] || !self.vinyl[i]) {
                            let now_s = self.host_now();
                            if now_s - self.paused_jog_at[i] > 0.12
                                || (self.paused_jog_acc[i] != 0.0 && raw.signum() != self.paused_jog_acc[i].signum())
                            {
                                self.paused_jog_acc[i] = 0.0;
                            }
                            self.paused_jog_at[i] = now_s;
                            self.paused_jog_acc[i] += raw;
                            if self.paused_jog_acc[i].abs() < 4.0 {
                                return none("jog: paused anti-vibration deadband");
                            }
                            let mode = if self.vinyl[i] { JogMode::SilentScrub } else { JogMode::Nudge };
                            return one(Command::Jog { deck, delta: step, mode });
                        }
                        self.paused_jog_acc[i] = 0.0;
                        self.paused_jog_at[i] = 0.0;
                        one(Command::Jog { deck, delta: step, mode: JogMode::PitchBend })
                    }
                    // By how far it turns, as on every controller, and never on a deck that plays (as the needle search).
                    0x29 if snap.decks[i].playing && !NEEDLE_WHILE_PLAYING => none("shift + jog: pause first to search"),
                    0x29 => (vec![Command::Jog { deck, delta: rel40(d2) * scale, mode: JogMode::Seek }], Some("shift + jog: search".into())),
                    0x00 => {
                        self.tempo_msb[i] = Some(d2);
                        (Vec::new(), Some("tempo MSB (waiting for LSB)".into()))
                    }
                    0x20 => match self.tempo_msb[i] {
                        Some(msb) => {
                            let v14 = ((msb as u16) << 7) | d2 as u16;
                            // Fader away from the DJ (top) = 0 = slower (measured).
                            let value = (v14 as f64 / 16383.0) * 2.0 - 1.0;
                            self.tempo(deck, value, snap)
                        }
                        None => none("tempo LSB before MSB"),
                    },
                    0x1E => {
                        // XDJ-AZ Vinyl Speed Adjust knob: 0..2 = off (instant CDJ), 3..127 = time 1..5 (0.2..1.6 s).
                        if d2 <= 2 {
                            one(Command::VinylSpeed { deck, on: false, method: crate::command::VinylMethod::TouchRelease, time: 1.0 })
                        } else {
                            let time = 1.0 + ((d2 as f64 - 2.0) / 125.0) * 4.0;
                            one(Command::VinylSpeed { deck, on: true, method: crate::command::VinylMethod::TouchRelease, time })
                        }
                    }
                    0x1C => {
                        self.needle_msb[i] = Some(d2);
                        (Vec::new(), Some("needle search MSB (waiting for LSB)".into()))
                    }
                    0x3C => {
                        let Some(msb) = self.needle_msb[i] else { return none("needle search LSB before MSB") };
                        let ds = &snap.decks[i];
                        if !ds.loaded {
                            return none("needle search: deck empty");
                        }
                        if ds.playing && !NEEDLE_WHILE_PLAYING {
                            return none("needle search: pause first (needle lock)");
                        }
                        let v = (((msb as u16) << 7) | d2 as u16) as f64 / 16383.0;
                        (vec![Command::Seek { deck, seconds: v * ds.duration }], Some(format!("needle search {:.0}%", v * 100.0)))
                    }
                    0x4F if ch == 0 => {
                        if d2 == 0 || d2 == 0x40 {
                            return none("browse: no movement");
                        }
                        let delta = rel_twos(d2);
                        self.events.push(CtlEvent::Browse { delta });
                        none(&format!("browse {delta:+} (app)"))
                    }
                    0x60 if ch == 0 => {
                        if d2 == 0 || d2 == 0x40 {
                            return none("zoom: no movement");
                        }
                        let delta = rel_twos(d2);
                        self.events.push(CtlEvent::Zoom { delta });
                        none(&format!("zoom {delta:+} (app)"))
                    }
                    0x64 => {
                        if d2 > 0 {
                            self.reinit_decks |= 1u8 << deck;
                            self.invalidate_deck_leds(deck);
                            none(&format!("deck {} software control attach (reinit)", deck + 1))
                        } else {
                            none(&format!("deck {} software control detach", deck + 1))
                        }
                    }
                    _ => none("unmapped deck CC"),
                }
            }
            (0xB0, 4) => match d1 {
                0x4F => {
                    if d2 == 0 || d2 == 0x40 {
                        return none("browse: no movement");
                    }
                    let delta = rel_twos(d2);
                    self.events.push(CtlEvent::Browse { delta });
                    none(&format!("browse {delta:+} (app)"))
                }
                0x60 => {
                    if d2 == 0 || d2 == 0x40 {
                        return none("zoom: no movement");
                    }
                    let delta = rel_twos(d2);
                    self.events.push(CtlEvent::Zoom { delta });
                    none(&format!("zoom {delta:+} (app)"))
                }
                0x0B => self.crossfader(d2 as f64 / 127.0, snap),
                0x11..=0x14 => self.volume(d1 - 0x11, d2 as f64 / 127.0, snap),
                0x41..=0x44 => {
                    let side = if d2 < 0x20 {
                        XfSide::A
                    } else if d2 >= 0x60 {
                        XfSide::B
                    } else {
                        XfSide::Thru
                    };
                    one(Command::CrossfaderAssign { deck: d1 - 0x41, side })
                }
                _ => none("unmapped mixer CC"),
            },
            _ => none("unmapped message"),
        }
    }

    /// Button LEDs as they should be now: (status, note, value). `blink` toggles ~2 Hz.
    pub fn leds(&self, snap: &Snapshot, blink: bool) -> Vec<(u8, u8, u8)> {
        self.leds_at(snap, blink, self.current_now())
    }

    /// Button LEDs evaluated at explicit host time `now_s` (drives [`RefusalFlash`] deterministically).
    pub fn leds_at(&self, snap: &Snapshot, blink: bool, now_s: f64) -> Vec<(u8, u8, u8)> {
        xdjaz_surface::project(snap, &self.surface_state(), blink, now_s)
    }

    /// Changed LED bytes (all when `force`).
    pub fn led_updates(&mut self, snap: &Snapshot, blink: bool, force: bool) -> Vec<u8> {
        let now_s = self.host_now();
        self.led_updates_at(snap, blink, force, now_s)
    }

    /// Changed LED bytes evaluated at explicit host time `now_s` (all when `force`).
    pub fn led_updates_at(&mut self, snap: &Snapshot, blink: bool, force: bool, now_s: f64) -> Vec<u8> {
        self.loops.look(snap);
        self.refusal.prune(now_s);
        let mut out = Vec::new();
        for (st, note, val) in self.leds_at(snap, blink, now_s) {
            if force || self.leds_sent.get(&(st, note)) != Some(&val) {
                out.extend_from_slice(&[st, note, val]);
                self.leds_sent.insert((st, note), val);
            }
        }
        out
    }

    /// Jog ring (`BD 0n v`, v = 1..72): the platter position of the playhead (1.8 s per turn,
    /// +48° phase offset per rekordbox `UiPlayer::jogPlayPauseIndicatorOnOff`), and the cue marker
    /// (`BD 04+n`). Emits `0x56` (playhead off) and `0x00` (cue off) when a deck unloads.
    pub fn ring_updates(&mut self, snap: &Snapshot, force: bool) -> Vec<u8> {
        let seg = |t: f64| {
            let turns = t / RING_SECONDS_PER_REV + 48.0 / 360.0;
            (1.0 + (turns.rem_euclid(1.0) * RING_SEGMENTS).floor()).clamp(1.0, 72.0) as u8
        };
        let mut out = Vec::new();
        for d in 0..DECKS {
            let s = &snap.decks[d];
            if !s.loaded {
                for (k, off_val, cc) in [(d, 0x56u8, d as u8), (d + DECKS, 0x00u8, 4 + d as u8)] {
                    if force || (self.ring_sent[k].is_some() && self.ring_sent[k] != Some(off_val)) {
                        self.ring_sent[k] = Some(off_val);
                        out.extend_from_slice(&[0xBD, cc, off_val]);
                    }
                }
                continue;
            }
            for (k, t) in [(d, s.position), (d + DECKS, s.cue_point)] {
                let v = seg(t);
                if force || self.ring_sent[k] != Some(v) {
                    self.ring_sent[k] = Some(v);
                    let cc = if k < DECKS { d as u8 } else { 4 + d as u8 };
                    out.extend_from_slice(&[0xBD, cc, v]);
                }
            }
        }
        out
    }
}

/// Track details the engine doesn't decode itself (from Summit's library): shown on the AZ's
/// screens, and the key feeds key sync.
#[derive(Clone, Debug, Default)]
pub struct TrackInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// 0..11 major on C..B, 12..23 minor, −1 unknown.
    pub key: i8,
    /// Artwork as a baseline JPEG, ideally 240×240 (what the jog screens show).
    pub artwork_jpeg: Vec<u8>,
}

/// The XDJ-AZ controller as the app sees it (`State.xdjaz`).
#[derive(Clone, Debug, Default, Serialize)]
pub struct AzState {
    /// Summit looks for the unit (off: the device is released).
    pub enabled: bool,
    /// HID + MIDI open.
    pub connected: bool,
    /// The unit answers the session keep-alive (its screens show Summit's decks).
    pub live: bool,
    pub sessions: u32,
    pub error: Option<String>,
    /// Audio goes to the AZ's channels (external-mixer mode).
    pub audio: bool,
    pub shift: [bool; DECKS],
    pub vinyl: [bool; DECKS],
    pub pad_mode: [PadMode; DECKS],
    /// Currently selected layer per physical side: `[left (0 or 2), right (1 or 3)]`.
    pub active_layer: [u8; 2],
    /// Deck-state (0x21) send rate and p99 timing deviation, ms (target 125 Hz, as rekordbox).
    pub state_hz: f64,
    pub state_jitter_ms: f64,
    /// Controller check: last ~50 messages from the unit, what they did and why.
    pub recent: Vec<MidiLogEntry>,
}

/// Browser row sent to the XDJ-AZ 10.1" display (`0x2a`).
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct AzBrowserRow {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub bpm: Option<f32>,
    #[serde(default = "unknown_key")]
    pub key: i8,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub folder: bool,
}

fn unknown_key() -> i8 {
    -1
}

/// Detailed metadata panel sent to the XDJ-AZ 10.1" display (`0x3a`).
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct AzBrowserDetail {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub duration_s: u16,
    #[serde(default)]
    pub bpm: Option<f32>,
    #[serde(default)]
    pub key_text: String,
    #[serde(default)]
    pub rating: u8,
    #[serde(default)]
    pub color_id: u8,
}

/// Browser snapshot forwarded from the app to the XDJ-AZ thread (`0x2a`/`0x3a`/`0x2b`).
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct AzBrowser {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub rows: Vec<AzBrowserRow>,
    #[serde(default)]
    pub detail: Option<AzBrowserDetail>,
    #[serde(skip)]
    pub art_jpeg: Vec<u8>,
}

/// Shared between the engine and its XDJ-AZ thread.
pub struct AzShared {
    pub enabled: std::sync::atomic::AtomicBool,
    /// Switch audio to the AZ automatically while it is live.
    pub auto_audio: std::sync::atomic::AtomicBool,
    /// Hide BPM values on the XDJ-AZ hardware display (`0x21`, `DataId::BpmText`, and browser).
    pub practice_mode: std::sync::atomic::AtomicBool,
    pub mapper: std::sync::Mutex<AzMapper>,
    pub status: std::sync::Mutex<AzState>,
    /// Latest browser state pushed from the app: (generation, payload).
    pub browser: std::sync::Mutex<(u64, Option<AzBrowser>)>,
}

impl AzShared {
    pub fn new(enabled: bool) -> AzShared {
        AzShared {
            enabled: std::sync::atomic::AtomicBool::new(enabled),
            auto_audio: std::sync::atomic::AtomicBool::new(true),
            practice_mode: std::sync::atomic::AtomicBool::new(false),
            mapper: std::sync::Mutex::new(AzMapper::new()),
            status: std::sync::Mutex::new(AzState { enabled, ..Default::default() }),
            browser: std::sync::Mutex::new((0, None)),
        }
    }

    pub fn state(&self) -> AzState {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        s.enabled = self.enabled.load(std::sync::atomic::Ordering::SeqCst);
        let m = self.mapper.lock().unwrap_or_else(|e| e.into_inner());
        s.shift = m.shift;
        s.vinyl = m.vinyl;
        s.pad_mode = m.pad_mode;
        s.active_layer = m.active_layer;
        s.recent = m.log.iter().cloned().collect();
        s
    }

    /// [zerocopy] Whether `take_events` would return anything (a held lock counts as "maybe": the caller drains).
    pub fn has_events(&self) -> bool {
        self.mapper.try_lock().map(|m| !m.events.is_empty()).unwrap_or(true)
    }

    pub fn take_events(&self) -> Vec<CtlEvent> {
        // The AZ thread acts on instant doubles under the same lock as `feed`, so every event
        // here has been seen.
        let mut m = self.mapper.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut m.events)
    }
}

impl AzMapper {
    /// Forget which LED and jog-ring values were sent so the next update resends them all
    /// (without disturbing shift, vinyl, or pad-mode state).
    pub fn clear_led_cache(&mut self) {
        self.leds_sent.clear();
        self.ring_sent = [None; 2 * DECKS];
    }

    /// Every LED and ring value this mapper has lit, set to off (on disconnect).
    pub fn all_off(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        for (&(st, note), &v) in self.leds_sent.iter() {
            if v != 0 {
                out.extend_from_slice(&[st, note, 0]);
            }
        }
        self.leds_sent.clear();
        self.ring_sent = [None; 2 * DECKS];
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap() -> Snapshot {
        let mut s = Snapshot::default();
        for d in s.decks.iter_mut() {
            d.hotcues = [f64::NAN; 8];
            d.loop_start = f64::NAN;
            d.loop_end = f64::NAN;
            d.pitch_range = 8.0;
            d.bpm = 128.0;
            d.loaded = true;
        }
        s
    }

    fn cmds(m: &mut AzMapper, s: &Snapshot, b: &[u8]) -> Vec<Command> {
        m.feed(b, s)
    }

    /// Pads 5 to 8 with SHIFT choose the unit's own PAD FX bank: left alone.
    #[test]
    fn shift_and_a_pad_builds_while_held() {
        use crate::fx::BuildKind;
        let s = snap();
        let mut m = AzMapper::new();
        for (pad, kind) in BuildKind::ALL.into_iter().enumerate() {
            let n = 0x08 + pad as u8 * 0x13;
            assert_eq!(cmds(&mut m, &s, &[0x96, n, 0x7F]), vec![Command::BuildSelect { kind }, Command::BuildHold { deck: 1, beats: 16.0 }]);
            assert_eq!(cmds(&mut m, &s, &[0x96, n, 0]), vec![Command::BuildRelease { deck: 1 }]);
            assert_eq!(cmds(&mut m, &s, &[0x96, n, 0]), vec![]);
        }
        // SHIFT up first: the pad comes up as the plain one.
        cmds(&mut m, &s, &[0x95, 0x08, 0x7F]);
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x04, 0]), vec![Command::BuildRelease { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x99, 0x08, 0x7F]), vec![]);
        // The plain pads are the pad effects as before.
        assert!(matches!(cmds(&mut m, &s, &[0x95, 0x04, 0x7F])[..], [Command::FxPad { deck: 0, down: true, .. }]));
    }

    #[test]
    fn transport_and_sync_buttons() {
        let s = snap();
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x00, 0x7F]), vec![Command::TogglePlay { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x00, 0x00]), vec![]);
        assert_eq!(cmds(&mut m, &s, &[0x91, 0x01, 0x7F]), vec![Command::Cue { deck: 1, down: true }]);
        assert_eq!(cmds(&mut m, &s, &[0x91, 0x01, 0x00]), vec![Command::Cue { deck: 1, down: false }]);
        // BEAT SYNC tap (captured: 90 1F 7F then 00 in the same ms)
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x1F, 0x7F, 0x90, 0x1F, 0x00]), vec![Command::SyncMode { deck: 0, on: true }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x1E, 0x7F]), vec![Command::Master { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x14, 0x7F]), vec![Command::KeySync { deck: 0, on: true }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x11, 0x7F]), vec![Command::Keylock { deck: 0, on: true }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x1A, 0x7F]), vec![Command::Quantize { deck: 0, on: true }]);
        // held sync = instant double event
        assert!(cmds(&mut m, &s, &[0x90, 0x47, 0x7F]).is_empty());
        assert_eq!(m.events.pop(), Some(CtlEvent::InstantDouble { deck: 0, from: 1 }));
        assert!(cmds(&mut m, &s, &[0x91, 0x51, 0x7F]).is_empty());
        assert_eq!(m.events.pop(), Some(CtlEvent::Load { deck: 1 }));
        // deck 3
        assert_eq!(cmds(&mut m, &s, &[0x92, 0x00, 0x7F]), vec![Command::TogglePlay { deck: 2 }]);
    }

    #[test]
    fn stems_pads() {
        use crate::stems::StemAction;
        let s = snap();
        let mut m = AzMapper::new();
        let stem = |deck, stem, action| vec![Command::Stem { deck, stem, action, level: None }];
        // pad 1 VOCAL, pad 2 INST, pad 3 DRUMS (deck 1 pads on channel 5), pad 6 BASS (channel 9)
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x0D, 0x7F]), stem(0, 0, StemAction::Toggle));
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x20, 0x7F]), stem(0, 3, StemAction::Toggle));
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x33, 0x7F]), stem(0, 1, StemAction::Toggle));
        assert_eq!(cmds(&mut m, &s, &[0x99, 0x20, 0x7F]), stem(0, 2, StemAction::Toggle));
        // SHIFT + pad solos; pad 5 resets; pad 4 switches the pads to solo
        assert_eq!(cmds(&mut m, &s, &[0x96, 0x0E, 0x7F]), stem(1, 0, StemAction::Solo));
        assert_eq!(cmds(&mut m, &s, &[0x99, 0x0D, 0x7F]), stem(0, 0, StemAction::Reset));
        assert!(cmds(&mut m, &s, &[0x95, 0x46, 0x7F]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x0D, 0x7F]), stem(0, 0, StemAction::Solo));
        // LEDs: dark until stems are ready, then active colour vs STEM_MUTED_DIM (0x40)
        m.pad_mode[0] = PadMode::Stems;
        let vel = |m: &AzMapper, s: &Snapshot| {
            m.leds(s, false).iter().find(|&&(st, n, _)| st == 0x95 && n == 0x0D).map(|&(_, _, v)| v)
        };
        assert_eq!(vel(&m, &s), Some(0x00));
        let mut s2 = snap();
        s2.decks[0].stems.ready = true;
        assert_eq!(vel(&m, &s2), Some(crate::xdjaz_spec::STEM_ACTIVE_COLORS[0]));
        s2.decks[0].stems.on[0] = false;
        assert_eq!(vel(&m, &s2), Some(crate::xdjaz_spec::STEM_MUTED_DIM));
    }

    #[test]
    fn synced_deck_turns_sync_off() {
        let mut s = snap();
        s.decks[0].synced = true;
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x1F, 0x7F]), vec![Command::SyncMode { deck: 0, on: false }]);
    }

    #[test]
    fn tempo_fader_14_bit_top_is_slower() {
        let s = snap();
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x00, 0x00, 0xB0, 0x20, 0x00]), vec![Command::Pitch { deck: 0, value: -1.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x00, 0x7F, 0xB0, 0x20, 0x7F]), vec![Command::Pitch { deck: 0, value: 1.0 }]);
        let c = cmds(&mut m, &s, &[0xB0, 0x00, 0x40, 0xB0, 0x20, 0x00]);
        let Command::Pitch { value, .. } = c[0] else { panic!() };
        assert!(value.abs() < 1e-3);
    }

    #[test]
    fn tempo_fader_waits_until_it_passes_the_tempo_in_use() {
        let mut s = snap();
        let mut m = AzMapper::new();
        let at = |v: f64| {
            let x = ((v + 1.0) / 2.0 * 16383.0).round() as u16;
            [0xB0, 0x00, (x >> 7) as u8, 0xB0, 0x20, (x & 0x7F) as u8]
        };
        // BEAT SYNC took the deck to +60 %; SYNC off again: the fader still stands at -20 %.
        s.decks[0].pitch = 0.6;
        m.note_other("deck.pitch/0");
        assert!(cmds(&mut m, &s, &at(-0.2)).is_empty());
        assert!(cmds(&mut m, &s, &at(0.3)).is_empty());
        assert!(matches!(m.events[..], [CtlEvent::Pickup { deck: 0, hardware: Some(_), .. }]), "the app is told once: {:?}", m.events);
        assert_eq!(cmds(&mut m, &s, &at(0.7)).len(), 1, "passed it");
        assert!(matches!(m.events[..], [CtlEvent::Pickup { hardware: None, .. }]));
        assert_eq!(cmds(&mut m, &s, &at(0.1)).len(), 1, "and leads from then on");
        // Never touched, and the deck's tempo was changed by somebody else before.
        let mut m = AzMapper::new();
        assert!(cmds(&mut m, &s, &at(-0.2)).is_empty());
        // While the deck follows, a touch doesn't use the pickup up: as the master later it still waits.
        s.decks[0].synced = true;
        s.decks[1].loaded = true;
        s.decks[1].bpm = 120.0;
        s.master = 1;
        cmds(&mut m, &s, &at(0.6));
        cmds(&mut m, &s, &at(0.2));
        s.master = 0;
        assert!(cmds(&mut m, &s, &at(0.1)).is_empty());
        // Unplugged: nothing waits on the screen any more.
        m.events.clear();
        m.let_go();
        assert!(matches!(m.events[..], [CtlEvent::Pickup { hardware: None, .. }]), "{:?}", m.events);
    }

    #[test]
    fn tempo_reset_toggles_lock_and_takes_sync_off_first() {
        let mut s = snap();
        s.decks[0].synced = true;
        s.decks[0].pitch = 0.4;
        let mut m = AzMapper::new();
        assert_eq!(
            cmds(&mut m, &s, &[0x90, 0x13, 0x7F]),
            vec![Command::SyncMode { deck: 0, on: false }, Command::Pitch { deck: 0, value: 0.0 }]
        );
        assert!(m.tempo_reset[0]);
        assert!(m.leds(&s, false).contains(&(0x90, 0x13, 0x7F)));
        // While locked, tempo fader moves are ignored.
        assert!(cmds(&mut m, &s, &[0xB0, 0x00, 0x7F, 0xB0, 0x20, 0x7F]).is_empty());
        // Pressing again unlocks and extinguishes 0x13.
        assert!(cmds(&mut m, &s, &[0x90, 0x13, 0x7F]).is_empty());
        assert!(!m.tempo_reset[0]);
        assert!(m.leds(&s, false).contains(&(0x90, 0x13, 0x00)));
    }

    #[test]
    fn a_loop_pad_ends_its_loop_after_it_was_halved() {
        let mut s = snap();
        let mut m = AzMapper::new();
        for (press, up) in [([0x95, 0x02, 0x7F], [0x95, 0x02, 0]), ([0x95, 0x02 + 0x13, 0x7F], [0x95, 0x02 + 0x13, 0])] {
            s.decks[0].loop_start = f64::NAN;
            s.decks[0].loop_beats = 0.0;
            m.led_updates(&s, false, false);
            let c = cmds(&mut m, &s, &press);
            let [Command::Loop { beats, .. }] = c[..] else { panic!("{c:?}") };
            assert!(beats > 0.0);
            cmds(&mut m, &s, &up);
            s.decks[0].loop_start = 10.0;
            s.decks[0].loop_beats = beats / 2.0;
            assert_eq!(cmds(&mut m, &s, &press), vec![Command::Loop { deck: 0, beats: 0.0 }]);
            cmds(&mut m, &s, &up);
        }
    }

    #[test]
    fn loop_buttons_start_and_resize_loops() {
        let s = snap();
        let mut m = AzMapper::new();
        // Idle: 0x43 starts 4-beat loop, 0x44 starts 8-beat loop.
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x43, 0x7F]), vec![Command::Loop { deck: 0, beats: 4.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x44, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
        // Looping with beat count: 0x43 halves, 0x44 doubles.
        let mut s_loop = s;
        s_loop.decks[0].loop_start = 10.0;
        s_loop.decks[0].loop_end = 12.0;
        s_loop.decks[0].loop_beats = 4.0;
        assert_eq!(cmds(&mut m, &s_loop, &[0x90, 0x43, 0x7F]), vec![Command::Loop { deck: 0, beats: 2.0 }]);
        assert_eq!(cmds(&mut m, &s_loop, &[0x90, 0x44, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
        s_loop.decks[0].loop_beats = 8.0;
        assert_eq!(cmds(&mut m, &s_loop, &[0x90, 0x44, 0x7F]), vec![Command::Loop { deck: 0, beats: 16.0 }]);
        // Manual loop (loop_beats == 0): derive beats from (loop_end - loop_start) * bpm / 60.
        let mut s_manual = s;
        s_manual.decks[0].loop_start = 10.0;
        s_manual.decks[0].loop_end = 12.0;
        s_manual.decks[0].loop_beats = 0.0;
        s_manual.decks[0].bpm = 120.0; // 2 s = 4 beats
        assert_eq!(cmds(&mut m, &s_manual, &[0x90, 0x43, 0x7F]), vec![Command::Loop { deck: 0, beats: 2.0 }]);
        assert_eq!(cmds(&mut m, &s_manual, &[0x90, 0x44, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
        // Manual loop with non-finite loop_end falls back to 4 beats.
        let mut s_fallback = s_manual;
        s_fallback.decks[0].loop_end = f64::NAN;
        assert_eq!(cmds(&mut m, &s_fallback, &[0x90, 0x43, 0x7F]), vec![Command::Loop { deck: 0, beats: 2.0 }]);
        assert_eq!(cmds(&mut m, &s_fallback, &[0x90, 0x44, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
    }

    #[test]
    fn call_loop_resize_clamps_to_valid_range() {
        let mut s = snap();
        s.decks[0].loop_start = 4.0;
        s.decks[0].loop_end = 6.0;
        let mut m = AzMapper::new();
        // Very small loop_beats clamps at MIN_LOOP_BEATS.
        s.decks[0].loop_beats = crate::command::MIN_LOOP_BEATS;
        assert_eq!(
            cmds(&mut m, &s, &[0x90, 0x0C, 0x7F]),
            vec![Command::Loop { deck: 0, beats: crate::command::MIN_LOOP_BEATS }]
        );
        // Very large loop_beats clamps at 64.0.
        s.decks[0].loop_beats = 64.0;
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0B, 0x7F]), vec![Command::Loop { deck: 0, beats: 64.0 }]);
        s.decks[0].loop_beats = 48.0;
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0B, 0x7F]), vec![Command::Loop { deck: 0, beats: 64.0 }]);
        // Manual loop (loop_beats == 0) still resizes via CallNext/CallPrev instead of CallCue.
        s.decks[0].loop_beats = 0.0;
        s.decks[0].bpm = 120.0;
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0C, 0x7F]), vec![Command::Loop { deck: 0, beats: 2.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0B, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
    }

    #[test]
    fn loop_leds_follow_in_marked_and_adjust_without_0x45_conflict() {
        let m = AzMapper::new();
        // In point marked while not looping: 0x06 blinks, 0x07/0x08 off, no 0x45 emitted.
        let mut s = snap();
        s.decks[0].loop_in_marked = true;
        let off_phase = m.leds(&s, false);
        let on_phase = m.leds(&s, true);
        assert!(off_phase.contains(&(0x90, 0x06, 0x00)));
        assert!(on_phase.contains(&(0x90, 0x06, 0x7F)));
        assert!(on_phase.contains(&(0x90, 0x07, 0x00)));
        assert!(on_phase.contains(&(0x90, 0x08, 0x00)));
        assert!(!off_phase.iter().any(|&(st, n, _)| st == 0x90 && n == 0x45));
        // loop_adjust == 1: 0x06 blinks, 0x07 stays lit, and 0x08 blinks while looping.
        let mut s_adj1 = snap();
        s_adj1.decks[0].loop_start = 4.0;
        s_adj1.decks[0].loop_end = 6.0;
        s_adj1.decks[0].loop_beats = 2.0;
        s_adj1.decks[0].loop_adjust = 1;
        assert!(m.leds(&s_adj1, false).contains(&(0x90, 0x06, 0x00)));
        assert!(m.leds(&s_adj1, true).contains(&(0x90, 0x06, 0x7F)));
        assert!(m.leds(&s_adj1, false).contains(&(0x90, 0x07, 0x7F)));
        assert!(m.leds(&s_adj1, false).contains(&(0x90, 0x08, 0x00)));
        assert!(m.leds(&s_adj1, true).contains(&(0x90, 0x08, 0x7F)));
        // loop_adjust == 2: 0x07 blinks, 0x06 stays lit, and 0x08 blinks while looping.
        let mut s_adj2 = s_adj1;
        s_adj2.decks[0].loop_adjust = 2;
        assert!(m.leds(&s_adj2, false).contains(&(0x90, 0x06, 0x7F)));
        assert!(m.leds(&s_adj2, false).contains(&(0x90, 0x07, 0x00)));
        assert!(m.leds(&s_adj2, true).contains(&(0x90, 0x07, 0x7F)));
        assert!(m.leds(&s_adj2, false).contains(&(0x90, 0x08, 0x00)));
        assert!(m.leds(&s_adj2, true).contains(&(0x90, 0x08, 0x7F)));
        // Halving a 4-beat loop keeps 0x06 lit (no conflicting 0x45 off write) and blinks 0x08.
        let mut s_half = snap();
        s_half.decks[0].loop_start = 4.0;
        s_half.decks[0].loop_end = 5.0;
        s_half.decks[0].loop_beats = 2.0;
        let leds = m.leds(&s_half, false);
        assert!(leds.contains(&(0x90, 0x06, 0x7F)));
        assert!(leds.contains(&(0x90, 0x07, 0x7F)));
        assert!(leds.contains(&(0x90, 0x08, 0x00)));
        assert!(m.leds(&s_half, true).contains(&(0x90, 0x08, 0x7F)));
        assert!(!leds.iter().any(|&(st, n, _)| st == 0x90 && n == 0x45));
        // Stored last loop while not looping lights 0x08 solid.
        let mut s_reloop = snap();
        s_reloop.decks[0].has_last_loop = true;
        assert!(m.leds(&s_reloop, false).contains(&(0x90, 0x08, 0x7F)));
    }

    #[test]
    fn a_pad_lets_go_whatever_shift_and_the_mode_are_by_then() {
        let s = snap();
        let mut m = AzMapper::new();
        for (down, up) in [
            ([0x95, 0x04, 0x7F], [0x95, 0x05, 0x00]),        // PAD FX, SHIFT pressed meanwhile
            ([0x95, 0x05, 0x7F], [0x95, 0x04, 0x00]),        // SHIFT + PAD FX, SHIFT let go first
            ([0x95, 0x04, 0x7F], [0x95, 0x00, 0x00]),        // another pad mode
            ([0x95, 0x11, 0x7F], [0x95, 0x12, 0x00]),        // sampler, SHIFT
        ] {
            let c = cmds(&mut m, &s, &down);
            let up = cmds(&mut m, &s, &up);
            match (&c[..], &up[..]) {
                ([Command::FxPad { kind: a, beats: x, down: true, .. }], [Command::FxPad { kind: b, beats: y, down: false, .. }]) => assert!(a == b && x == y),
                ([Command::SamplerPad { slot: a, down: true, .. }], [Command::SamplerPad { slot: b, down: false, .. }]) => assert_eq!(a, b),
                x => panic!("{x:?}"),
            }
            assert!(m.let_go().is_empty());
        }
    }

    #[test]
    fn shift_and_jog_searches_by_its_turn_and_only_when_paused() {
        let mut s = snap();
        let mut m = AzMapper::new();
        let c = cmds(&mut m, &s, &[0xB0, 0x29, 0x41]);
        assert!(matches!(c[..], [Command::Jog { mode: JogMode::Seek, delta, .. }] if delta > 0.0 && delta < 0.1), "{c:?}");
        s.decks[0].playing = true;
        assert!(cmds(&mut m, &s, &[0xB0, 0x29, 0x41]).is_empty());
    }

    #[test]
    fn tempo_range_cycles() {
        let mut s = snap();
        let mut m = AzMapper::new();
        // A deck starts at 8 %: the first press goes up, not down.
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x10, 0x7F]), vec![Command::PitchRange { deck: 0, percent: 10.0 }]);
        s.decks[0].pitch_range = 16.0;
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x10, 0x7F]), vec![Command::PitchRange { deck: 0, percent: 100.0 }]);
        s.decks[0].pitch_range = 100.0;
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x10, 0x7F]), vec![Command::PitchRange { deck: 0, percent: 6.0 }]);
    }

    #[test]
    fn jog_touch_scratch_and_side_bend() {
        let mut s = snap();
        s.decks[0].playing = true;
        let mut m = AzMapper::new();
        let k = ENGINE_TICKS_PER_REV / JOG_TICKS_PER_REV;
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x22, 0x41]), vec![Command::Jog { deck: 0, delta: k, mode: JogMode::PitchBend }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x20, 0x7F]), vec![Command::JogTouch { deck: 0, down: true }]);
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x22, 0x3F]), vec![Command::Jog { deck: 0, delta: -k, mode: JogMode::Scratch }]);
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x21, 0x42]), vec![Command::Jog { deck: 0, delta: 2.0 * k, mode: JogMode::PitchBend }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x20, 0x00]), vec![Command::JogTouch { deck: 0, down: false }]);
        // VINYL off: top plate bends, touch ignored
        assert!(cmds(&mut m, &s, &[0x90, 0x12, 0x7F]).is_empty());
        assert!(cmds(&mut m, &s, &[0x90, 0x20, 0x7F]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0xB0, 0x22, 0x41]), vec![Command::Jog { deck: 0, delta: k, mode: JogMode::PitchBend }]);
        // VINYL pressed with the hand on the platter: the deck is let go at once, and again when the hand leaves
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x20, 0x00]), vec![Command::JogTouch { deck: 0, down: false }]);
        assert!(cmds(&mut m, &s, &[0x90, 0x12, 0x7F]).is_empty(), "on again");
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x20, 0x7F]), vec![Command::JogTouch { deck: 0, down: true }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x12, 0x7F]), vec![Command::JogTouch { deck: 0, down: false }]);
        // one revolution of the AZ = one revolution of the engine's platter (1.8 s)
        assert!((3240.0 * k - 248.0).abs() < 1e-9);
    }

    #[test]
    fn paused_jog_deadband_and_silent_scrub() {
        let s = snap();
        let mut m = AzMapper::new();
        let k = ENGINE_TICKS_PER_REV / JOG_TICKS_PER_REV;
        // Zero-delta tick (d2 == 0x40) never emits a command.
        assert!(m.feed_at(&[0xB1, 0x22, 0x40], &s, 1.00).is_empty());
        // Single ±1 tick speaker vibration bursts stay suppressed below 4 accumulated ticks.
        assert!(m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.01).is_empty());
        assert!(m.feed_at(&[0xB1, 0x22, 0x3F], &s, 1.03).is_empty());
        assert!(m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.05).is_empty());
        assert!(m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.07).is_empty());
        assert!(m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.09).is_empty());
        // 4th same-direction tick within 120 ms breaks deadband and emits SilentScrub in Vinyl mode.
        assert_eq!(
            m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.11),
            vec![Command::Jog { deck: 1, delta: k, mode: JogMode::SilentScrub }]
        );
        // After > 120 ms idle, the deadband re-arms.
        assert!(m.feed_at(&[0xB1, 0x22, 0x41], &s, 1.30).is_empty());
        // CUE press resets accumulator immediately.
        assert_eq!(m.feed_at(&[0xB1, 0x22, 0x42], &s, 1.31), Vec::new());
        let _ = m.feed_at(&[0x91, 0x01, 0x7F], &s, 1.32);
        let _ = m.feed_at(&[0x91, 0x01, 0x00], &s, 1.33);
        assert!(m.feed_at(&[0xB1, 0x22, 0x42], &s, 1.34).is_empty());
        // CDJ mode (Vinyl OFF) emits Nudge once deadband is broken.
        assert!(m.feed_at(&[0x91, 0x12, 0x7F], &s, 1.40).is_empty());
        assert_eq!(
            m.feed_at(&[0xB1, 0x22, 0x44], &s, 1.41),
            vec![Command::Jog { deck: 1, delta: 4.0 * k, mode: JogMode::Nudge }]
        );
    }

    #[test]
    fn loops_and_jumps() {
        let s = snap();
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x06, 0x7F]), vec![Command::LoopIn { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x07, 0x7F]), vec![Command::LoopOut { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x08, 0x7F]), vec![Command::Reloop { deck: 0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x43, 0x7F]), vec![Command::Loop { deck: 0, beats: 4.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x16, 0x7F]), vec![Command::BeatJump { deck: 0, beats: 4.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x18, 0x7F]), vec![Command::BeatJump { deck: 0, beats: -4.0 }]);
        // CUE/LOOP CALL ◄ / ► halve / double an active loop, or call memory cues when not looping
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0C, 0x7F]), vec![Command::CallCue { deck: 0, direction: -1 }]);
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x0B, 0x7F]), vec![Command::CallCue { deck: 0, direction: 1 }]);
        let mut s_loop = s;
        s_loop.decks[0].loop_start = 4.0;
        s_loop.decks[0].loop_end = 6.0;
        s_loop.decks[0].loop_beats = 4.0;
        assert_eq!(cmds(&mut m, &s_loop, &[0x90, 0x0C, 0x7F]), vec![Command::Loop { deck: 0, beats: 2.0 }]);
        assert_eq!(cmds(&mut m, &s_loop, &[0x90, 0x0B, 0x7F]), vec![Command::Loop { deck: 0, beats: 8.0 }]);
        // Vinyl Speed Adjust knob CC 0x1E
        assert_eq!(
            cmds(&mut m, &s, &[0xB0, 0x1E, 0x00]),
            vec![Command::VinylSpeed { deck: 0, on: false, method: crate::command::VinylMethod::TouchRelease, time: 1.0 }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0xB0, 0x1E, 0x7F]),
            vec![Command::VinylSpeed { deck: 0, on: true, method: crate::command::VinylMethod::TouchRelease, time: 5.0 }]
        );
    }

    #[test]
    fn pads_captured_notes() {
        let mut s = snap();
        let mut m = AzMapper::new();
        // HOT CUE pad 1 (95 00) and pad 5 (99 00), deck 1
        assert_eq!(
            cmds(&mut m, &s, &[0x95, 0x00, 0x7F]),
            vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: None }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0x99, 0x00, 0x7F]),
            vec![Command::Hotcue { deck: 0, index: 4, action: HotcueAction::Set, seconds: None }]
        );
        s.decks[1].hotcues[1] = 3.0;
        assert_eq!(
            cmds(&mut m, &s, &[0x96, 0x13, 0x7F]),
            vec![Command::Hotcue { deck: 1, index: 1, action: HotcueAction::Trigger, seconds: None }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0x96, 0x13, 0x00]),
            vec![Command::Hotcue { deck: 1, index: 1, action: HotcueAction::Release, seconds: None }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0x96, 0x14, 0x7F]),
            vec![Command::Hotcue { deck: 1, index: 1, action: HotcueAction::Clear, seconds: None }]
        );
        // BEAT LOOP pad 1 (95 02), BEAT JUMP pads 1/2 (95 09, 95 1C)
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x02, 0x7F]), vec![Command::Loop { deck: 0, beats: 0.25 }]);
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x09, 0x7F]), vec![Command::BeatJump { deck: 0, beats: -1.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0x95, 0x1C, 0x7F]), vec![Command::BeatJump { deck: 0, beats: 1.0 }]);
        // pad mode button
        cmds(&mut m, &s, &[0x90, 0x23, 0x7F]);
        assert_eq!(m.pad_mode[0], PadMode::BeatLoop);
    }

    #[test]
    fn leds_and_ring() {
        let mut s = snap();
        s.decks[0].playing = true;
        s.decks[0].synced = true;
        s.decks[0].master = false;
        s.decks[1].master = true;
        s.decks[0].position = 0.9; // half a turn + 48° offset → segment 46
        s.decks[0].hotcues[0] = 1.0;
        let mut m = AzMapper::new();
        let leds = m.leds(&s, false);
        assert!(leds.contains(&(0x90, 0x00, 0x7F)));
        assert!(leds.contains(&(0x90, 0x1F, 0x7F)));
        assert!(leds.contains(&(0x91, 0x1E, 0x7F)));
        assert!(leds.contains(&(0x90, 0x1E, 0x00)));
        assert!(leds.contains(&(0x95, 0x00, crate::xdjaz_spec::HOT_CUE_COLORS[0])));
        assert!(leds.contains(&(0x91, 0x00, crate::xdjaz_spec::UNLOADED_STANDBY))); // deck 2 paused, blink off = dim standby
        assert!(m.leds(&s, true).contains(&(0x91, 0x00, 0x7F)));
        let first = m.led_updates(&s, false, false);
        assert!(!first.is_empty());
        assert!(m.led_updates(&s, false, false).is_empty());
        let r = m.ring_updates(&s, false);
        assert_eq!(&r[..3], &[0xBD, 0x00, 46]);
        assert!(m.ring_updates(&s, false).is_empty());
    }

    #[test]
    fn hold_ledger_releases_hotcue_on_mode_or_layer_switch_and_separates_shift_touch() {
        let mut s = snap();
        s.decks[0].hotcues[0] = 2.0;
        let mut m = AzMapper::new();
        // Hotcue press followed by pad mode switch releases the gate cleanly.
        assert_eq!(
            cmds(&mut m, &s, &[0x95, 0x00, 0x7F]),
            vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0x90, 0x23, 0x7F]),
            vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }]
        );
        // Hotcue press followed by NoteOff on paired layer (deck 3 = ch 7) releases deck 1's hotcue.
        assert_eq!(
            cmds(&mut m, &s, &[0x95, 0x00, 0x7F]),
            vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Trigger, seconds: None }]
        );
        assert_eq!(
            cmds(&mut m, &s, &[0x97, 0x00, 0x00]),
            vec![Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None }]
        );
        // ShiftJogTouch (0x48) never emits JogTouch { down: true } when playing.
        s.decks[0].playing = true;
        assert!(cmds(&mut m, &s, &[0x90, 0x48, 0x7F]).is_empty());
        assert!(m.log.back().unwrap().note.as_deref().unwrap().contains("needle lock"));
        // Normal JogTouch (0x20) on deck 3 is untouched by ShiftJogTouch release on deck 1.
        assert_eq!(cmds(&mut m, &s, &[0x92, 0x20, 0x7F]), vec![Command::JogTouch { deck: 2, down: true }]);
        assert!(cmds(&mut m, &s, &[0x90, 0x48, 0x00]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x92, 0x20, 0x00]), vec![Command::JogTouch { deck: 2, down: false }]);
    }

    #[test]
    fn sync_and_master_refuse_with_flash_when_no_bpm() {
        let mut s = snap();
        s.decks[0].bpm = 0.0;
        let mut m = AzMapper::new();
        assert!(m.feed_at(&[0x90, 0x1F, 0x7F], &s, 1.0).is_empty());
        assert!(m.leds_at(&s, false, 1.02).contains(&(0x90, 0x1F, 0x7F)));
        assert!(m.leds_at(&s, false, 1.12).contains(&(0x90, 0x1F, 0x00)));
        assert!(m.leds_at(&s, false, 1.22).contains(&(0x90, 0x1F, 0x7F)));
        assert!(m.leds_at(&s, false, 1.50).contains(&(0x90, 0x1F, 0x00)));
        assert!(m.feed_at(&[0x90, 0x1E, 0x7F], &s, 2.0).is_empty());
        assert!(m.leds_at(&s, false, 2.02).contains(&(0x90, 0x1E, 0x7F)));
        assert!(m.leds_at(&s, false, 2.12).contains(&(0x90, 0x1E, 0x00)));
    }

    #[test]
    fn autocue_cycles_and_external_mixer_bypasses_takeover() {
        let mut s = snap();
        s.decks[0].playing = true;
        s.decks[0].volume = 0.9;
        s.crossfader = 0.9;
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x34, 0x7F]), vec![Command::CycleAutoCue]);
        m.set_external_mixer(true);
        assert_eq!(cmds(&mut m, &s, &[0xB4, 0x11, 0x00]), vec![Command::Volume { deck: 0, value: 0.0 }]);
        assert_eq!(cmds(&mut m, &s, &[0xB4, 0x0B, 0x00]), vec![Command::Crossfader { value: 0.0 }]);
    }

    #[test]
    fn bn64_attach_flags_reinit_and_invalidates_only_target_deck_leds() {
        let mut s = snap();
        for d in 0..DECKS {
            s.decks[d].hotcues[0] = 1.0 + d as f64;
            s.decks[d].position = 2.0;
            s.decks[d].cue_point = 0.5;
        }
        let mut m = AzMapper::new();
        let _ = m.led_updates_at(&s, false, true, 0.0);
        let _ = m.ring_updates(&s, true);
        assert!(m.led_updates_at(&s, false, false, 0.1).is_empty());
        assert!(m.ring_updates(&s, false).is_empty());

        for deck in 0..DECKS as u8 {
            assert!(cmds(&mut m, &s, &[0xB0 + deck, 0x64, 0x7F]).is_empty());
            assert_eq!(m.take_reinit_decks(), 1u8 << deck);
            assert_eq!(m.take_reinit_decks(), 0);
            let leds = m.led_updates_at(&s, false, false, 0.2 + deck as f64 * 0.1);
            let pairs: Vec<(u8, u8, u8)> = leds.chunks_exact(3).map(|c| (c[0], c[1], c[2])).collect();
            assert!(pairs.contains(&(0x95 + deck, 0x00, crate::xdjaz_spec::HOT_CUE_COLORS[0])), "deck {deck} hot cue A");
            assert!(pairs.contains(&(0x9D, deck, 0x7F)), "deck {deck} LoadedIndicator");
            assert!(pairs.contains(&(0x90 + deck, 0x51, crate::xdjaz_spec::LOAD_DEFAULT)), "deck {deck} LOAD");
            for other in 0..DECKS as u8 {
                if other != deck {
                    assert!(!pairs.iter().any(|&(st, _, _)| st == 0x95 + other), "other deck {other} untouched");
                    assert!(!pairs.iter().any(|&(st, n, _)| st == 0x9D && n == other), "other LoadedIndicator {other} untouched");
                }
            }
            let rings = m.ring_updates(&s, false);
            let ring_ccs: Vec<u8> = rings.chunks_exact(3).map(|c| c[1]).collect();
            assert!(ring_ccs.contains(&deck) && ring_ccs.contains(&(4 + deck)), "deck {deck} rings re-emitted");
            for other in 0..DECKS as u8 {
                if other != deck {
                    assert!(!ring_ccs.contains(&other) && !ring_ccs.contains(&(4 + other)));
                }
            }
        }
    }

    #[test]
    fn pad_mode_repress_reemits_active_pad_and_mode_leds() {
        let mut s = snap();
        s.decks[1].hotcues[0] = 3.0;
        let mut m = AzMapper::new();
        assert_eq!(m.pad_mode[1], PadMode::HotCue);
        let _ = m.led_updates_at(&s, false, true, 0.0);
        assert!(m.led_updates_at(&s, false, false, 0.1).is_empty());

        // Re-press Hot Cue mode button (91 22 7F) while already in HotCue.
        assert!(cmds(&mut m, &s, &[0x91, 0x22, 0x7F]).is_empty());
        let leds = m.led_updates_at(&s, false, false, 0.2);
        let pairs: Vec<(u8, u8, u8)> = leds.chunks_exact(3).map(|c| (c[0], c[1], c[2])).collect();
        assert!(pairs.contains(&(0x91, 0x22, crate::xdjaz_spec::MODE_PRIMARY_ON)), "mode button re-emitted: {pairs:?}");
        assert!(pairs.contains(&(0x96, 0x00, crate::xdjaz_spec::HOT_CUE_COLORS[0])), "hot cue pad A re-emitted: {pairs:?}");
        assert!(!pairs.iter().any(|&(st, _, _)| st == 0x95), "deck 1 pads untouched");
    }

    #[test]
    fn load_buttons_all_four_decks_emit_ctl_events() {
        let s = snap();
        let mut m = AzMapper::new();
        for deck in 0..DECKS as u8 {
            m.events.clear();
            assert!(cmds(&mut m, &s, &[0x90 + deck, 0x51, 0x7F]).is_empty());
            assert_eq!(m.events, vec![CtlEvent::Load { deck }], "deck {deck} LOAD");
        }
    }

    #[test]
    fn slip_reverse_and_shift_reverse_and_led() {
        let s = snap();
        let mut m = AzMapper::new();
        // Plain 9n 21 toggles SlipReverse and emits immediate SlipReverse LED.
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x21, 0x7F]), vec![Command::SlipReverse { deck: 0, on: true }]);
        assert!(m.take_immediate_leds().contains(&[0x90, 0x21, 0x7F]));
        assert!(m.leds(&s, false).contains(&(0x90, 0x21, 0x7F)));
        // Releasing SHIFT before releasing 9n 21 still clears SlipReverse cleanly.
        assert!(cmds(&mut m, &s, &[0x90, 0x3F, 0x7F]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x21, 0x00]), vec![Command::SlipReverse { deck: 0, on: false }]);
        assert!(m.take_immediate_leds().contains(&[0x90, 0x21, 0x00]));
        // SHIFT + 9n 21 activates Reverse and releasing 9n 21 after SHIFT release still clears Reverse.
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x21, 0x7F]), vec![Command::Reverse { deck: 0, on: true }]);
        assert!(cmds(&mut m, &s, &[0x90, 0x3F, 0x00]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x21, 0x00]), vec![Command::Reverse { deck: 0, on: false }]);
    }

    #[test]
    fn beat_jump_double_and_half() {
        let s = snap();
        let mut m = AzMapper::new();
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x16, 0x7F]), vec![Command::BeatJump { deck: 0, beats: 4.0 }]);
        assert!(cmds(&mut m, &s, &[0x90, 0x17, 0x7F]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x16, 0x7F]), vec![Command::BeatJump { deck: 0, beats: 8.0 }]);
        assert!(cmds(&mut m, &s, &[0x90, 0x19, 0x7F]).is_empty());
        assert!(cmds(&mut m, &s, &[0x90, 0x19, 0x7F]).is_empty());
        assert_eq!(cmds(&mut m, &s, &[0x90, 0x18, 0x7F]), vec![Command::BeatJump { deck: 0, beats: -2.0 }]);
    }

    #[test]
    fn load_300ms_double_click_instant_double() {
        let mut s = snap();
        s.decks[0].playing = true;
        s.decks[1].playing = false;
        s.master = 0;
        let mut m = AzMapper::new();

        // Clicks > 0.3 s apart emit two Load events, no instant double.
        let _ = m.feed_at(&[0x91, 0x51, 0x7F], &s, 1.00);
        let _ = m.feed_at(&[0x91, 0x51, 0x7F], &s, 1.35);
        assert!(m.doubles.is_empty(), "clicks 350 ms apart must not instant-double");
        assert_eq!(m.events.len(), 2);

        // Clicks < 0.3 s apart on paused deck 2 instant-double from deck 1.
        m.events.clear();
        let _ = m.feed_at(&[0x91, 0x51, 0x7F], &s, 2.00);
        let _ = m.feed_at(&[0x91, 0x51, 0x7F], &s, 2.20);
        assert_eq!(m.doubles, vec![(1, 0)]);
    }

    #[test]
    fn cdj_paused_top_jog_scrubs() {
        let s = snap(); // paused deck 1
        let mut m = AzMapper::new();
        // Turn VINYL off (CDJ mode).
        assert!(cmds(&mut m, &s, &[0x90, 0x12, 0x7F]).is_empty());
        assert!(!m.vinyl[0]);
        // Break deadband (4 ticks in 120 ms) without touch: CDJ mode emits Nudge (auditioning scrub).
        let mut emitted = Vec::new();
        for i in 0..6 {
            emitted.extend(m.feed_at(&[0xB0, 0x22, 0x41], &s, 1.0 + i as f64 * 0.01));
        }
        assert!(
            emitted.iter().any(|c| matches!(c, Command::Jog { deck: 0, mode: JogMode::Nudge, .. })),
            "CDJ paused top-jog must emit Nudge, got {emitted:?}"
        );
    }

    #[test]
    fn unload_ring_clear_and_48deg_offset() {
        let mut s = snap();
        s.decks[0].position = 0.0; // +48° offset = 48/360 * 72 = 9.6 -> segment 10 (1-based)
        s.decks[0].cue_point = 0.0;
        let mut m = AzMapper::new();
        let r = m.ring_updates(&s, false);
        assert_eq!(&r[..3], &[0xBD, 0x00, 10], "expected +48 deg jog ring offset at pos=0: {r:?}");
        // Unload deck 1: emits BD 00 56 (playhead off) and BD 04 00 (cue off).
        s.decks[0].loaded = false;
        let r2 = m.ring_updates(&s, false);
        assert!(r2.chunks_exact(3).any(|c| c == [0xBD, 0x00, 0x56]), "expected playhead ring clear: {r2:?}");
        assert!(r2.chunks_exact(3).any(|c| c == [0xBD, 0x04, 0x00]), "expected cue ring clear: {r2:?}");
    }
}
