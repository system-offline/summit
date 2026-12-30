//! A DJ booth without hardware or sound card: one virtual unit ([`super::units`]) wired to
//! Summit's controller code and engine core, played by physical actions and rendered offline.
//!
//! ```ignore
//! let mut b = Booth::new(Model::Flx10, 48_000).unwrap();
//! b.put(0, &song);            // a track on deck 1, as the app loads it
//! b.press("play", 0);         // deck 1: PLAY
//! b.run(4.0);                 // four seconds go by
//! b.mode(0, Pads::HotCue);
//! b.pad(0, 2);                // hot cue pad 3
//! b.move_to("crossfader", 0, 1.0, 0.3);
//! ```
//!
//! Everything the hands do is queued at its time, turned into the unit's bytes at that moment
//! (SHIFT, pad mode and knob places as they are then) and handed over between audio buffers, as in
//! the app: every message in a buffer sees the engine's last published state. No MIDI port and no
//! audio device is ever opened.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use super::units::{Model, Pads, Unit};
use crate::command::Command;
use crate::controller::map::{builtin_maps, ControllerMap};
use crate::controller::{rekordbox, Runner};
use crate::core::{Core, CoreHandle, Msg};
use crate::grid::GridSet;
use crate::state::Snapshot;
use crate::stems::StemSet;
use crate::track::Track;
use crate::xdjaz_map::{AzMapper, CtlEvent};

/// Frames per audio buffer.
pub const BUFFER: usize = 256;
/// Buffers between two light updates (the app: every 15 ms).
const LIGHTS_EVERY: u64 = 3;

/// What the hands do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Button(&'static str, u8, bool),
    Pad(u8, u8, bool),
    Knob(&'static str, u8, f64),
    Jog(&'static str, u8, i32),
    Unplug,
    Plug,
}

/// A track as the app hands it over: audio, grid, stems.
#[derive(Clone)]
pub struct Song {
    pub name: String,
    pub bpm: f64,
    pub key: i8,
    pub track: Arc<Track>,
    pub grid: Arc<GridSet>,
    pub stems: Option<Arc<StemSet>>,
}

/// One message and what came of it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub t: f64,
    pub what: String,
    pub bytes: String,
    pub did: Vec<Command>,
    pub note: String,
}

enum Brain {
    Map(Box<Runner>),
    Az(Box<AzMapper>),
}

/// The controller map Summit uses for a unit: built in, else converted from rekordbox's table.
/// None: neither is there (no rekordbox on this Mac).
pub fn summit_map(model: Model) -> Option<ControllerMap> {
    let name = match model {
        Model::Flx10 => "DDJ-FLX10",
        Model::Flx4 => "DDJ-FLX4",
        Model::Az => return None,
    };
    if let Some(m) = builtin_maps().into_iter().find(|m| m.matches_port(name)) {
        return Some(m);
    }
    let p = std::path::Path::new(rekordbox::DEFAULT_DIR).join(format!("{name}.midi.csv"));
    p.exists().then(|| rekordbox::import_file(&p).ok().map(|r| r.map)).flatten()
}

/// [units] A second controller beside the first, as `units.rs` runs it: its own runner; what one moves, the other's
/// knob waits for.
pub struct Beside {
    pub unit: Unit,
    pub runner: Runner,
    pub plugged: bool,
    since: f64,
}

pub struct Booth {
    pub beside: Option<Beside>,
    pub unit: Unit,
    core: Core,
    h: CoreHandle,
    brain: Brain,
    sr: u32,
    /// Buffers rendered.
    n: u64,
    queue: BTreeMap<(u64, u64), Act>,
    seq: u64,
    plugged: bool,
    plugged_at: f64,
    gen: u64,
    songs: [Option<Song>; crate::command::DECKS],
    /// The browser's highlighted track, and the crate it moves through.
    pub crate_: Vec<Song>,
    pub cursor: usize,
    /// What the room hears.
    pub master: Vec<f32>,
    keep_audio: bool,
    pub log: Vec<Entry>,
    /// What went wrong, each kind once: "place: what" -> first time.
    pub faults: BTreeMap<String, f64>,
    /// Controls that did nothing at all: name → bytes.
    pub dead: BTreeMap<String, String>,
    pub live: BTreeSet<String>,
    /// Render time over buffer length, per buffer.
    pub load: Vec<f32>,
    quiet_s: f64,
    was: Snapshot,
    last_msg: f64,
    lights_checked: bool,
    wrong_since: Option<f64>,
    transport_until: f64,
    stems_buf: Vec<Vec<f32>>,
    phones: Vec<f32>,
    /// The AZ's own mixer: channel gains as they are now.
    az_gain: [f32; 4],
    d2: [[f32; 2]; 2],
    /// Second-difference level that counts as a click (0: not checked).
    pub click_above: f32,
    scratched_until: f64,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

impl Booth {
    pub fn new(model: Model, sr: u32) -> Option<Booth> {
        let map = if model == Model::Az { None } else { Some(summit_map(model)?) };
        Some(Booth::with_map(model, map, sr))
    }

    /// With a map of your own (None: the XDJ-AZ's built-in one).
    pub fn with_map(model: Model, map: Option<ControllerMap>, sr: u32) -> Booth {
        let brain = match map {
            None => {
                let mut az = AzMapper::new();
                az.set_external_mixer(model == Model::Az);
                Brain::Az(Box::new(az))
            }
            Some(m) => Brain::Map(Box::new(Runner::with_map(m))),
        };
        let (mut core, h) = Core::new(sr);
        core.set_measure(false);
        core.set_bypass_fx(model == Model::Az); // its own mixer has the EQ and the filter
        let mut b = Booth {
            beside: None,
            unit: Unit::new(model),
            core,
            h,
            brain,
            sr,
            n: 0,
            queue: BTreeMap::new(),
            seq: 0,
            plugged: false,
            plugged_at: 0.0,
            gen: 0,
            songs: std::array::from_fn(|_| None),
            crate_: Vec::new(),
            cursor: 0,
            master: Vec::new(),
            keep_audio: true,
            log: Vec::new(),
            faults: BTreeMap::new(),
            dead: BTreeMap::new(),
            live: BTreeSet::new(),
            load: Vec::new(),
            quiet_s: 0.0,
            was: Snapshot::default(),
            last_msg: 0.0,
            lights_checked: true,
            wrong_since: None,
            transport_until: 0.0,
            stems_buf: vec![vec![0.0; 2 * BUFFER]; crate::command::DECKS],
            phones: vec![0.0; 2 * BUFFER],
            az_gain: [0.0; 4],
            d2: [[0.0; 2]; 2],
            click_above: 0.0,
            scratched_until: 0.0,
        };
        b.plug_now();
        b.run(1.2);
        b
    }

    /// Don't keep the rendered audio (long random runs).
    pub fn forget_audio(&mut self) {
        self.keep_audio = false;
    }

    pub fn now(&self) -> f64 {
        self.n as f64 * BUFFER as f64 / self.sr as f64
    }

    pub fn snap(&mut self) -> Snapshot {
        self.h.snapshot()
    }

    /// A command from the screen (mouse), not from the unit.
    pub fn screen(&mut self, c: Command) {
        if let Brain::Map(r) = &mut self.brain {
            r.note_external(&c);
        }
        self.h.command(c).unwrap();
    }

    /// Load a song as the app does: track, then grid, stems and key.
    pub fn put(&mut self, deck: u8, s: &Song) {
        self.gen += 1;
        let gen = self.gen;
        self.h.send(Msg::Load { deck, track: s.track.clone(), gen }).unwrap();
        self.h.send(Msg::Grids { deck, gen, grids: s.grid.clone() }).unwrap();
        if let Some(set) = &s.stems {
            self.h.send(Msg::Stems { deck, gen, set: set.clone() }).unwrap();
        }
        self.h.command(Command::Key { deck, key: s.key }).unwrap();
        self.songs[deck as usize] = Some(s.clone());
        self.transport_until = self.now() + 0.3;
    }

    /// Put a one-second one-shot in a sampler slot, as the app's loader does.
    pub fn sample(&mut self, slot: u8) {
        let sr = self.sr;
        let x: Vec<f32> = (0..sr).flat_map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.2; 2]).collect();
        let audio = Some(Arc::new(crate::sampler::SampleAudio::new(x, sr, None, None)));
        self.h.send(Msg::Sample { slot, audio, mode: Default::default(), level: 1.0 }).unwrap();
    }

    // ---------------------------------------------------------------- hands

    fn at(&mut self, dt: f64, a: Act) {
        let due = self.n + (dt.max(0.0) * self.sr as f64 / BUFFER as f64).round() as u64;
        self.seq += 1;
        self.queue.insert((due, self.seq), a);
    }

    /// A tap of the button (60 ms).
    pub fn press(&mut self, name: &'static str, deck: u8) {
        self.hold(name, deck, 0.06);
    }

    /// Hold a button for `secs` (time doesn't pass here: `run` does that).
    pub fn hold(&mut self, name: &'static str, deck: u8, secs: f64) {
        self.at(0.0, Act::Button(name, deck, true));
        self.at(secs, Act::Button(name, deck, false));
    }

    pub fn down(&mut self, name: &'static str, deck: u8) {
        self.at(0.0, Act::Button(name, deck, true));
    }

    pub fn up(&mut self, name: &'static str, deck: u8) {
        self.at(0.0, Act::Button(name, deck, false));
    }

    /// SHIFT + button. Takes 0.15 s.
    pub fn shift_press(&mut self, name: &'static str, deck: u8) {
        self.down("shift", deck);
        self.run(0.04);
        self.press(name, deck);
        self.run(0.09);
        self.up("shift", deck);
        self.run(0.02);
    }

    /// Choose what the pads of `deck` do, with the unit's own buttons.
    pub fn mode(&mut self, deck: u8, p: Pads) {
        let (n, shift) = self.unit.mode_button(p).unwrap_or_else(|| panic!("the {} has no {p:?} pads", self.unit.name()));
        let name = ["mode_1", "mode_2", "mode_3", "mode_4"][n as usize - 1];
        if shift {
            self.shift_press(name, deck);
        } else {
            self.press(name, deck);
            self.run(0.08);
        }
    }

    pub fn pad(&mut self, deck: u8, pad: u8) {
        self.hold_pad(deck, pad, 0.07);
    }

    pub fn hold_pad(&mut self, deck: u8, pad: u8, secs: f64) {
        self.at(0.0, Act::Pad(deck, pad, true));
        self.at(secs, Act::Pad(deck, pad, false));
    }

    /// Move a knob or fader from where it stands to `to` in `secs`, a message every 8 ms.
    pub fn move_to(&mut self, name: &'static str, deck: u8, to: f64, secs: f64) {
        let from = self.unit.stands(name, deck);
        let n = (secs / 0.008).ceil().max(1.0) as usize;
        for k in 1..=n {
            let u = k as f64 / n as f64;
            self.at(u * secs, Act::Knob(name, deck, from + (to - from) * u));
        }
    }

    /// Turn a jog by `turns(0..1)` over `secs`: a report every 7 ms, as recorded from the AZ.
    fn turn(&mut self, name: &'static str, deck: u8, start: f64, secs: f64, turns: impl Fn(f64) -> f64) {
        let per_rev = self.unit.jog_ticks();
        let n = (secs / 0.007).ceil().max(1.0) as usize;
        let mut sent = 0i32;
        for k in 1..=n {
            let u = k as f64 / n as f64;
            let want = (turns(u) * per_rev).round() as i32;
            if want != sent {
                self.at(start + u * secs, Act::Jog(name, deck, want - sent));
                sent = want;
            }
        }
    }

    /// Nudge the side of the jog.
    pub fn nudge(&mut self, deck: u8, turns: f64, secs: f64) {
        self.turn("jog_side", deck, 0.0, secs, move |u| turns * u);
    }

    /// Hand on the plate, back and forth `times`, let go.
    pub fn scratch(&mut self, deck: u8, turns: f64, period: f64, times: u32) {
        let secs = period * times as f64;
        self.at(0.0, Act::Button("touch", deck, true));
        self.turn("jog_top", deck, 0.02, secs, move |u| {
            turns * 0.5 * (1.0 - (u * times as f64 * std::f64::consts::TAU).cos())
        });
        self.at(secs + 0.03, Act::Button("touch", deck, false));
    }

    /// Throw the plate back and let it run out: the hand leaves after 0.15 s, the plate keeps
    /// turning (and sending) for another `coast` seconds.
    pub fn backspin(&mut self, deck: u8, turns: f64, coast: f64) {
        let throw = 0.15;
        let speed = turns / (throw * 0.5 + coast * 0.5); // turns per second when the hand leaves
        self.at(0.0, Act::Button("touch", deck, true));
        self.turn("jog_top", deck, 0.0, throw, move |u| -speed * throw * 0.5 * u * u);
        self.at(throw, Act::Button("touch", deck, false));
        self.turn("jog_top", deck, throw, coast, move |u| -speed * coast * (u - 0.5 * u * u));
    }

    /// Bytes as they are, now.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.feed(format!("raw {}", hex(bytes)), "", 0, bytes, None);
        self.run(0.02);
    }

    /// Pull the cable now and put it back in `secs` later (time doesn't pass here).
    pub fn cable_out(&mut self, secs: f64) {
        self.at(0.0, Act::Unplug);
        self.at(secs, Act::Plug);
    }

    /// Quiet is wanted for the next `secs` (a cut, an echo out).
    pub fn quiet_ok(&mut self, secs: f64) {
        self.quiet_s = -secs;
    }

    // ---------------------------------------------------------------- time

    /// Let `secs` go by.
    pub fn run(&mut self, secs: f64) {
        let end = self.n + (secs * self.sr as f64 / BUFFER as f64).round().max(1.0) as u64;
        while self.n < end {
            self.buffer();
        }
    }

    /// Let `beats` of deck `d` go by, at the tempo it plays.
    pub fn beats(&mut self, d: u8, beats: f64) {
        let s = self.snap().decks[d as usize];
        let bpm = if s.bpm > 0.0 { s.bpm * s.rate } else { 120.0 };
        self.run(beats * 60.0 / bpm);
    }

    fn fault(&mut self, what: String) {
        let t = self.now();
        self.faults.entry(what).or_insert(t);
    }

    fn plug_now(&mut self) {
        self.plugged = true;
        self.plugged_at = self.now();
        let playing = self.h.snapshot().decks.iter().any(|d| d.playing);
        match &mut self.brain {
            Brain::Map(r) => {
                r.live = true; // as in the app
                r.connected(playing)
            }
            Brain::Az(m) => m.reset_connection(),
        }
        let hello = self.unit.hello();
        for m in hello.chunks(3) {
            self.feed("plugged in".into(), "", 0, m, None);
        }
    }

    /// [units] Plug a second controller in, now.
    pub fn plug_beside(&mut self, model: Model, map: ControllerMap) {
        self.beside = Some(Beside { unit: Unit::new(model), runner: Runner::with_map(map), plugged: false, since: 0.0 });
        self.beside_in();
    }
    pub fn beside_in(&mut self) {
        let (playing, t) = (self.h.snapshot().decks.iter().any(|d| d.playing), self.now());
        let b = self.beside.as_mut().unwrap();
        (b.plugged, b.since, b.runner.live) = (true, t, true);
        b.runner.connected(playing);
        let hello = b.unit.hello();
        for m in hello.chunks(3) {
            let m = m.to_vec();
            self.on_beside("plugged in", |_| m);
        }
    }
    /// Its cable comes out, whatever it holds.
    pub fn beside_out(&mut self) {
        let b = self.beside.as_mut().unwrap();
        b.plugged = false;
        b.unit.unplug();
        for c in b.runner.let_go() {
            self.h.command(c).unwrap();
        }
        self.log.push(Entry { t: self.now(), what: "SECOND CABLE OUT".into(), bytes: String::new(), did: vec![], note: String::new() });
    }
    /// A hand on the second controller: the bytes it sends, through its own runner. What they did.
    pub fn on_beside(&mut self, what: &str, f: impl FnOnce(&mut Unit) -> Vec<u8>) -> Vec<Command> {
        let b = self.beside.as_mut().unwrap();
        let bytes = f(&mut b.unit);
        if !b.plugged || bytes.is_empty() {
            return Vec::new();
        }
        let did = b.runner.feed(&bytes, &self.h.snapshot());
        for c in &did {
            if matches!(c, Command::TogglePlay { .. } | Command::Play { .. } | Command::Pause { .. } | Command::Cue { .. } | Command::CallCue { .. }) {
                self.transport_until = self.n as f64 * BUFFER as f64 / self.sr as f64 + 0.4;
            }
            if let Brain::Map(r) = &mut self.brain {
                Runner::takeover_keys(c).iter().for_each(|k| r.note_other(k));
            }
            self.h.command(*c).unwrap();
        }
        self.log.push(Entry { t: self.now(), what: format!("second: {what}"), bytes: hex(&bytes), did: did.clone(), note: String::new() });
        did
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Unplug => {
                self.plugged = false;
                self.unit.unplug();
                let releases = match &mut self.brain {
                    Brain::Map(r) => r.let_go(),
                    Brain::Az(m) => {
                        let up = m.let_go();
                        m.reset_connection();
                        up
                    }
                };
                for c in releases {
                    self.h.command(c).unwrap();
                }
                self.log.push(Entry { t: self.now(), what: "CABLE OUT".into(), bytes: String::new(), did: vec![], note: String::new() });
            }
            Act::Plug => self.plug_now(),
            Act::Button(name, deck, down) => {
                let b = if self.plugged { self.unit.button(name, deck, down) } else { Vec::new() };
                if name == "touch" {
                    self.scratched_until = self.now() + if down { 1e9 } else { 1.5 };
                }
                self.feed(format!("deck {} {name} {}", deck + 1, if down { "down" } else { "up" }), name, deck, &b, None);
            }
            Act::Pad(deck, pad, down) => {
                let mode = self.unit.pads[deck as usize];
                let b = if self.plugged { self.unit.pad(deck, pad, down) } else { Vec::new() };
                self.feed(format!("deck {} {mode:?} pad {} {}", deck + 1, pad + 1, if down { "down" } else { "up" }), "pad", deck, &b, None);
            }
            Act::Knob(name, deck, to) => {
                let from = self.unit.stands(name, deck);
                let b = self.unit.knob(name, deck, to); // it moves without a cable, too
                if self.plugged {
                    self.feed(format!("deck {} {name} to {to:.2}", deck + 1), name, deck, &b, Some((from, to)));
                }
            }
            Act::Jog(name, deck, ticks) => {
                if self.plugged {
                    let b = self.unit.jog(name, deck, ticks);
                    self.feed(format!("deck {} {name}", deck + 1), name, deck, &b, None);
                }
            }
        }
    }

    /// The unit's bytes → Summit's controller code → the engine.
    fn feed(&mut self, what: String, name: &str, deck: u8, bytes: &[u8], moved: Option<(f64, f64)>) {
        if bytes.is_empty() {
            return;
        }
        let snap = self.h.snapshot();
        let (did, note, events) = match &mut self.brain {
            Brain::Map(r) => {
                let c = r.feed(bytes, &snap);
                (c, r.log.back().and_then(|l| l.note.clone()).unwrap_or_default(), r.take_events())
            }
            Brain::Az(m) => {
                let c = m.feed(bytes, &snap);
                m.doubles.clear(); // (carried out below, from its event)
                (c, m.log.back().and_then(|l| l.note.clone()).unwrap_or_default(), std::mem::take(&mut m.events))
            }
        };
        let t = self.now();
        for c in &did {
            // A knob may move the engine as far as the hand moved it, and no further.
            if let Some((from, to)) = moved {
                let is = |v: f64, now: f64, unit: f64| ((v - now) * unit).abs() > (to - from).abs() * 2.0 + 0.08;
                let jump = match *c {
                    Command::Pitch { deck, value } => is(value, snap.decks[deck as usize].pitch, 0.5),
                    Command::Volume { deck, value } => is(value, snap.decks[deck as usize].volume, 1.0),
                    Command::Filter { deck, value } => is(value, snap.decks[deck as usize].filter, 1.0),
                    Command::Eq { deck, band, value } => is(value, snap.decks[deck as usize].eq[band as usize], 1.0),
                    Command::Colour { deck, value } => is(value, snap.colour.value[deck as usize], 1.0),
                    Command::Crossfader { value } => is(value, snap.crossfader, 1.0),
                    Command::MasterVolume { value } => is(value, snap.master_volume, 1.0),
                    Command::FxDepth { unit, value } => is(value, snap.fx[unit as usize].depth, 1.0),
                    _ => false,
                };
                if jump {
                    self.fault(format!("{name}: jumps to where the knob stands when touched ({} → {c:?})", hex(bytes)));
                }
            }
            if matches!(c, Command::TogglePlay { .. } | Command::Play { .. } | Command::Pause { .. } | Command::Cue { .. } | Command::CallCue { .. }) {
                self.transport_until = t + 0.4;
            }
            self.h.command(*c).unwrap();
            if let Some(b) = &mut self.beside {
                Runner::takeover_keys(c).iter().for_each(|k| b.runner.note_other(k));
            }
        }
        let mut acted = !did.is_empty();
        for e in &events {
            acted = true;
            match *e {
                CtlEvent::Browse { delta } => {
                    let n = self.crate_.len().max(1) as i64;
                    self.cursor = (self.cursor as i64 + delta as i64).clamp(0, n - 1) as usize;
                }
                CtlEvent::Load { deck } => {
                    if let Some(s) = self.crate_.get(self.cursor).cloned() {
                        self.put(deck, &s);
                    }
                }
                CtlEvent::InstantDouble { deck, from } => {
                    if let Some(s) = self.songs[from as usize].clone() {
                        self.gen += 1;
                        self.h.send(Msg::Double { deck, from, track: s.track.clone(), gen: self.gen }).unwrap();
                        self.songs[deck as usize] = Some(s);
                    }
                }
                _ => {}
            }
        }
        if !name.is_empty() {
            let id = if name == "pad" {
                format!("{:?} pads", self.unit.pads[deck as usize])
            } else if self.unit.shift && name != "shift" {
                format!("SHIFT + {name}")
            } else {
                name.to_string()
            };
            let press = moved.is_some() || name.starts_with("jog") || bytes[2] > 0;
            if acted || !note.starts_with("unmapped") && !note.contains("not in the engine") && !note.is_empty() {
                self.live.insert(id);
            } else if press {
                self.dead.entry(id).or_insert_with(|| format!("{} ({note})", hex(&bytes[..3])));
            }
        }
        self.last_msg = t;
        self.lights_checked = false;
        self.wrong_since = None;
        self.log.push(Entry { t, what, bytes: hex(bytes), did, note });
    }

    fn buffer(&mut self) {
        while let Some((&k, _)) = self.queue.iter().next().filter(|(k, _)| k.0 <= self.n) {
            let a = self.queue.remove(&k).unwrap();
            self.act(a);
        }
        let at = self.master.len();
        let mut out = vec![0f32; 2 * BUFFER];
        let t0 = Instant::now();
        if self.unit.model == Model::Az {
            let mut refs: Vec<&mut [f32]> = self.stems_buf.iter_mut().map(|v| &mut v[..]).collect();
            self.core.render_with_stems(&mut self.phones, Some(&mut refs));
        } else {
            self.core.render_split(&mut self.phones, &mut out);
        }
        self.load.push((t0.elapsed().as_secs_f64() * self.sr as f64 / BUFFER as f64) as f32);
        if self.unit.model == Model::Az {
            self.az_mixer(&mut out);
        }
        self.h.collect_garbage();
        self.n += 1;
        self.watch(&out);
        if self.keep_audio {
            debug_assert_eq!(at, self.master.len());
            self.master.extend_from_slice(&out);
        }
        if self.plugged && self.n % LIGHTS_EVERY == 0 {
            let s = self.h.snapshot();
            let blink = (self.now() / 0.3) as u64 % 2 == 0;
            let since = self.now() - self.plugged_at;
            let bytes = match &mut self.brain {
                // The app sends every light again a while after plugging in (`RELIGHT_AFTER`).
                Brain::Map(r) => {
                    let again = crate::engine::RELIGHT_AFTER.iter().any(|a| {
                        let step = (LIGHTS_EVERY as usize * BUFFER) as f64 / self.sr as f64;
                        since >= a.as_secs_f64() && since < a.as_secs_f64() + step
                    });
                    r.led_updates(&s, again)
                }
                Brain::Az(m) => {
                    let mut v = m.led_updates(&s, blink, false);
                    v.extend(m.ring_updates(&s, false));
                    v
                }
            };
            self.unit.receive(&bytes, since);
            if let Some(b) = self.beside.as_mut().filter(|b| b.plugged) {
                let since = self.n as f64 * BUFFER as f64 / self.sr as f64 - b.since;
                let step = (LIGHTS_EVERY as usize * BUFFER) as f64 / self.sr as f64;
                let again = crate::engine::RELIGHT_AFTER.iter().any(|a| since >= a.as_secs_f64() && since < a.as_secs_f64() + step);
                let bytes = b.runner.led_updates(&s, again);
                b.unit.receive(&bytes, since);
            }
        }
    }

    /// The AZ's hardware mixer: faders and crossfader on the decks' own signals.
    fn az_mixer(&mut self, out: &mut [f32]) {
        let x = self.unit.stands("crossfader", 0) as f32;
        for d in 0..4usize {
            let f = self.unit.stands("fader", d as u8) as f32;
            let side = if d % 2 == 0 { ((1.0 - x) * 2.0).min(1.0) } else { (x * 2.0).min(1.0) };
            let (from, to) = (self.az_gain[d], f * f * side);
            for (i, fr) in out.chunks_exact_mut(2).enumerate() {
                let g = from + (to - from) * (i + 1) as f32 / BUFFER as f32;
                fr[0] += 0.5 * g * self.stems_buf[d][2 * i];
                fr[1] += 0.5 * g * self.stems_buf[d][2 * i + 1];
            }
            self.az_gain[d] = to;
        }
    }

    /// Ears and eyes: silence, clicks, decks that stop by themselves, lights that lie.
    fn watch(&mut self, out: &[f32]) {
        let t = self.now();
        let s = self.h.snapshot();
        let mut e = 0f32;
        let mut worst = 0f32;
        for fr in out.chunks_exact(2) {
            for c in 0..2 {
                let x = fr[c];
                if !x.is_finite() || x.abs() > 1.5 {
                    self.fault(format!("wild sample {x}"));
                    return;
                }
                worst = worst.max((x - 2.0 * self.d2[c][0] + self.d2[c][1]).abs());
                self.d2[c] = [x, self.d2[c][0]];
                e += x * x;
            }
        }
        if self.click_above > 0.0 && worst > self.click_above && t > self.scratched_until {
            let last = self.log.last().map(|l| format!("{} [{}]", l.what, l.bytes)).unwrap_or_default();
            self.fault(format!("click ({:.1}x the music's sharpest edge), last action: {last}", worst / self.click_above));
        }
        let x = if self.unit.model == Model::Az { self.unit.stands("crossfader", 0) } else { s.crossfader };
        let open = (0..self.unit.decks() as usize).any(|d| {
            let k = &s.decks[d];
            let v = if self.unit.model == Model::Az { self.unit.stands("fader", d as u8) } else { k.volume };
            let side = match k.xf_assign {
                0 => x < 0.9,
                2 => x > 0.1,
                _ => true,
            };
            k.playing && !k.scratch && v > 0.3 && side && k.position < k.duration - 0.5
        });
        if open && (e / out.len() as f32).sqrt() < 1e-3 {
            self.quiet_s += BUFFER as f64 / self.sr as f64;
            if self.quiet_s > 0.35 {
                let last = self.log.last().map(|l| format!("{} [{}]", l.what, l.bytes)).unwrap_or_default();
                self.fault(format!("silence with a deck playing, last action: {last}"));
            }
        } else if self.quiet_s > 0.0 {
            self.quiet_s = 0.0;
        } else if self.quiet_s < 0.0 {
            self.quiet_s = (self.quiet_s + BUFFER as f64 / self.sr as f64).min(0.0);
        }
        for d in 0..s.decks.len() {
            let (a, b) = (&self.was.decks[d], &s.decks[d]);
            if a.playing && !b.playing && t > self.transport_until && b.position < b.duration - 0.1 {
                if std::env::var("SEED").is_ok() {
                    println!("deck {} stops at {t:.2} s, position {:.2} -> {:.2}, cue {:.2}", d + 1, a.position, b.position, b.cue_point);
                }
                self.fault(format!("deck {} stops by itself", d + 1));
            }
        }
        self.was = s;
        if self.plugged && !self.lights_checked && t - self.last_msg > 0.5 && t - self.plugged_at > 3.5 {
            // (Wrong now and still wrong at the next look: the light just wasn't told yet otherwise.)
            let wrong = self.wrong_lights();
            if wrong.is_empty() || self.wrong_since.is_some_and(|w| t - w > 0.1) {
                self.lights_checked = true;
                self.wrong_since = None;
                for f in wrong {
                    self.fault(f);
                }
            } else if self.wrong_since.is_none() {
                self.wrong_since = Some(t);
            }
        }
    }

    /// Lights that don't tell the engine's state, in the words on the unit.
    pub fn wrong_lights(&mut self) -> Vec<String> {
        let s = self.h.snapshot();
        let mut v = Vec::new();
        let u = &self.unit;
        for row in u.rows().iter().filter(|r| r.led) {
            let decks = if row.per == super::units::Per::One { 1 } else { u.decks() };
            for d in 0..decks {
                let Some(want) = light_truth(u.model, row.name, d as usize, &s) else { continue };
                let is = u.light(row.name, d);
                if is != Some(want) && (want || is.is_some()) {
                    let m = u.place_of(row.name, d);
                    v.push(format!(
                        "light {}: {} but should be {} ({:02X} {:02X})",
                        row.name,
                        match is { None => "never sent", Some(true) => "on", _ => "off" },
                        if want { "on" } else { "off" },
                        m[0], m[1]
                    ));
                }
            }
        }
        for d in 0..u.decks() {
            for p in 0..8u8 {
                let k = &s.decks[d as usize];
                let want = match u.pads[d as usize] {
                    Pads::HotCue => !k.hotcues[p as usize].is_nan() && k.loaded,
                    _ => continue,
                };
                let is = u.pad_light(d, p).unwrap_or(false);
                if is != want {
                    let m = u.pad_message(d, p, false);
                    v.push(format!("light hot cue pad: {is} but should be {want} ({:02X} {:02X})", m[0], m[1]));
                }
            }
        }
        v
    }

    /// Nothing may be left hanging once the hands are off. Returns what is.
    pub fn stuck(&mut self) -> Vec<String> {
        let s = self.h.snapshot();
        let mut v = Vec::new();
        for (i, d) in s.decks.iter().enumerate() {
            if d.scratch {
                v.push(format!("deck {}: the platter is still held", i + 1));
            }
            if d.running && !d.playing && d.speed.abs() > 0.01 {
                v.push(format!("deck {}: still sounding after CUE was let go", i + 1));
            }
        }
        if s.fx[crate::fx::PAD_UNIT].on {
            v.push(format!("pad FX still on: {:?}", s.fx[crate::fx::PAD_UNIT].kind));
        }
        let shift = match &self.brain {
            Brain::Map(r) => r.shift,
            Brain::Az(m) => m.shift.iter().any(|x| *x),
        };
        if shift {
            v.push("SHIFT still held".into());
        }
        v
    }

    /// 99th percentile of render time / buffer length, and how many buffers were late.
    ///
    /// Wall clock: on a busy machine a buffer can be late through no fault of the engine. Play the
    /// same set twice and compare `load` buffer by buffer to tell.
    pub fn load_stats(&self) -> (f32, usize) {
        let mut l = self.load.clone();
        l.sort_by(|a, b| a.total_cmp(b));
        (l[(l.len() * 99 / 100).min(l.len() - 1)], l.iter().filter(|x| **x > 1.0).count())
    }

    /// The log as text, jog and knob runs folded.
    pub fn log_text(&self) -> String {
        let mut o = String::new();
        let mut last = String::new();
        let mut same = 0;
        for e in &self.log {
            let key = e.what.split(" to ").next().unwrap_or("").to_string();
            if key == last && e.bytes.starts_with('B') {
                same += 1;
                continue;
            }
            if same > 0 {
                o += &format!("           … {same} more\n");
                same = 0;
            }
            last = key;
            let did = e.did.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join("; ");
            o += &format!("{:8.2}  {:<34} {:<20} {}{}\n", e.t, e.what, e.bytes, did, if e.note.is_empty() { String::new() } else { format!("  ({})", e.note) });
        }
        o
    }
}

/// What the light under a label has to say. None: no opinion (blinking, or not in Summit).
fn light_truth(model: Model, name: &str, d: usize, s: &Snapshot) -> Option<bool> {
    use crate::fx::ColourKind as C;
    let k = &s.decks[d];
    let fx = &s.fx[0];
    Some(match name {
        "play" if k.playing => true,
        "play" if model != Model::Az => false,
        "sync" => k.synced,
        "master" => k.master,
        "key_sync" => k.key_sync,
        "keylock" => k.keylock,
        "quantize" => k.quantize,
        "slip" => k.slip,
        "pfl" => k.pfl,
        "loop_in" | "loop_out" => !k.loop_start.is_nan(),
        "part_vocal" if k.stems.ready => k.stems.on[0],
        "part_drums" if k.stems.ready => k.stems.on[1],
        "part_inst" if k.stems.ready => k.stems.on[2] && k.stems.on[3],
        // (The same buttons and lights choose the build effect while the knobs turn that.)
        n if n.starts_with("colour_") && s.build.knobs => return None,
        "colour_space" => s.colour.kind == C::Space,
        "colour_echo" => s.colour.kind == C::DubEcho,
        "colour_crush" => s.colour.kind == C::Crush,
        "colour_pitch" => s.colour.kind == C::Pitch,
        "colour_noise" => s.colour.kind == C::Noise,
        "colour_filter" => s.colour.kind == C::Filter,
        "fx_on" if model == Model::Flx10 => fx.on,
        "fx_vocal" => fx.part & 1 != 0,
        "fx_drums" => fx.part & 2 != 0,
        "fx_inst" => fx.part & 12 == 12,
        _ => return None,
    })
}
