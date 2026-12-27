//! [fx] Beat FX, stem FX and Colour FX (perform/DESIGN.md "Beat FX, stem FX and colour FX").
//!
//! - **Beat FX units** (`FX_UNITS`: FX1, FX2 and the PAD FX unit) each run one effect, synced to
//!   a beat clock taken from the sync engine's grids: the deck the unit is on, or the tempo master
//!   for MASTER. A unit sits on a channel (post fader, so an echo keeps ringing after the fader
//!   comes down, as on a DJM), on the master bus, or — with a **part** selected — on one or more
//!   stems of a deck only (inside the deck, before its EQ; needs prepared stems, never falls back
//!   to the whole channel).
//! - **Colour FX** (`colour::ColourFx`): one knob per channel, centre = off, post EQ / pre fader;
//!   the type is global (Pioneer's SOUND COLOR FX buttons).
//! - Real-time rules: everything is preallocated in `Core::new`; the audio thread never allocates,
//!   locks or frees. Parameters are smoothed, every effect fades in and out, echo / reverb tails
//!   ring out after OFF ("spillover"), and an idle unit costs nothing.

pub mod build;
pub mod clean;
pub mod colour;
pub mod crush;
pub mod delays;
pub mod jet;
pub mod kit;
pub mod modulation;
pub mod pump;
pub mod reverb;
pub mod smash;
pub mod stem_tail;
pub mod time;
pub mod unit;

use serde::{Deserialize, Serialize};

pub use build::{Build, BuildKind, BuildSnap, BuildState};
pub use colour::ColourFx;
pub use stem_tail::StemTail;
pub use unit::FxUnit;

/// Beat FX units: 0 = FX1, 1 = FX2, 2 = PAD FX (momentary, from pads).
pub const FX_UNITS: usize = 3;
/// The PAD FX unit (`fx_pad` commands).
pub const PAD_UNIT: usize = 2;
/// Channel select value for the crossfader side A bus (post-fader, post-crossfader sum of A channels).
pub const CF_A: u8 = 252;
/// Channel select value for the crossfader side B bus (post-fader, post-crossfader sum of B channels).
pub const CF_B: u8 = 253;
/// Channel select value for the sampler bus.
pub const SAMPLER: u8 = 254;
/// Channel select value for the master bus (0..DECKS-1 = decks). Its own value, not "the deck
/// after the last": the deck count may grow (FFI `PE_FX_MASTER`, Swift `FXChannel.master`).
pub const MASTER: u8 = 255;
/// The master's channel value before decks could exceed 4. Clients and saved controller maps
/// still send it; boundaries (FFI JSON, controller maps) read it as `MASTER` while the app shows
/// at most 4 decks. Remove the shim when a 5th deck becomes reachable.
pub const LEGACY_MASTER: u8 = 4;

/// Whether `c` is a valid Beat FX channel target (a deck, CF.A, CF.B, SAMPLER, or MASTER).
pub fn is_valid_channel(c: u8) -> bool {
    (c as usize) < crate::command::DECKS || matches!(c, CF_A | CF_B | SAMPLER | MASTER)
}

/// A channel value from outside (FFI, controller map) → engine channel: preserves CF.A / CF.B /
/// SAMPLER / MASTER; legacy 4 and anything else past the decks mean the master.
pub fn channel_from_client(c: u64) -> u8 {
    match c {
        x if x == CF_A as u64 => CF_A,
        x if x == CF_B as u64 => CF_B,
        x if x == SAMPLER as u64 => SAMPLER,
        x if x == MASTER as u64 || x == LEGACY_MASTER as u64 || x as usize >= crate::command::DECKS => MASTER,
        x => x as u8,
    }
}
/// Beat fractions the beat ◀ ▶ buttons step through (Pioneer: 1/32 … 16, with 3/4).
pub const BEATS: [f64; 11] = [1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 0.25, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0];
/// Of the effects that move in a cycle.
pub const CYCLES: [f64; 13] = [1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 0.25, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
pub const TRIPLETS: [f64; 7] = [1.0 / 12.0, 1.0 / 6.0, 1.0 / 3.0, 2.0 / 3.0, 4.0 / 3.0, 8.0 / 3.0, 4.0];
/// Pump: how often it ducks.
pub const PUMPS: [f64; 4] = [0.5, 1.0, 2.0, 4.0];
/// Step gate: the length of its eight steps together.
pub const GATES: [f64; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];
/// Mobius: falling (slow to fast), then rising (fast to slow).
pub const MOBIUS: [f64; 22] = [
    -64.0, -32.0, -16.0, -8.0, -4.0, -2.0, -1.0, -0.5, -0.25, -0.125, -0.0625, //
    0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0,
];
pub const FX_KINDS: usize = 20;
/// Longest free time (ms mode).
pub const MAX_MS: f64 = 4000.0;
pub const MAX_CYCLE_MS: f64 = 32000.0;
/// Frequency range bits (`fx_bands`): low, mid, high; all three = the whole sound.
pub const ALL_BANDS: u8 = 7;
/// Stem part bits (`fx_part`): vocals, drums, bass, inst. 0 = the whole channel.
pub const PART_VOCALS: u8 = 1;
pub const PART_DRUMS: u8 = 2;
pub const PART_BASS: u8 = 4;
pub const PART_INST: u8 = 8;
/// "INST" on 3-part controllers (DDJ-FLX10, XDJ-AZ): everything but vocals and drums.
pub const PART_INST3: u8 = PART_BASS | PART_INST;

/// Beat FX types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxKind {
    #[default]
    Echo,
    PingPong,
    Delay,
    Reverb,
    Spiral,
    Flanger,
    Phaser,
    Filter,
    Roll,
    Trans,
    Pitch,
    VinylBrake,
    Helix,
    Noise,
    // [xdjaz] Last: clients know the others by their number.
    TripletFilter,
    TripletRoll,
    /// An endless rising or falling tone (negative beats: falling).
    Mobius,
    /// [full] The sidechain feel: down on every beat and back up.
    Pump,
    /// [full] Eight steps over the beat value, each open or shut (`fx_steps`).
    Gate,
    /// [build] The music itself, endlessly rising or falling (negative beats: falling).
    EndlessPhaser,
}

impl FxKind {
    pub const ALL: [FxKind; FX_KINDS] = [
        FxKind::Echo,
        FxKind::PingPong,
        FxKind::Delay,
        FxKind::Reverb,
        FxKind::Spiral,
        FxKind::Flanger,
        FxKind::Phaser,
        FxKind::Filter,
        FxKind::Roll,
        FxKind::Trans,
        FxKind::Pitch,
        FxKind::VinylBrake,
        FxKind::Helix,
        FxKind::Noise,
        FxKind::TripletFilter,
        FxKind::TripletRoll,
        FxKind::Mobius,
        FxKind::Pump,
        FxKind::Gate,
        FxKind::EndlessPhaser,
    ];
    pub fn index(self) -> usize {
        FxKind::ALL.iter().position(|&k| k == self).unwrap_or(0)
    }
    pub fn from_index(i: usize) -> FxKind {
        FxKind::ALL.get(i).copied().unwrap_or_default()
    }
    pub fn name(self) -> &'static str {
        match self {
            FxKind::Echo => "echo",
            FxKind::PingPong => "ping_pong",
            FxKind::Delay => "delay",
            FxKind::Reverb => "reverb",
            FxKind::Spiral => "spiral",
            FxKind::Flanger => "flanger",
            FxKind::Phaser => "phaser",
            FxKind::Filter => "filter",
            FxKind::Roll => "roll",
            FxKind::Trans => "trans",
            FxKind::Pitch => "pitch",
            FxKind::VinylBrake => "vinyl_brake",
            FxKind::Helix => "helix",
            FxKind::Noise => "noise",
            FxKind::TripletFilter => "triplet_filter",
            FxKind::TripletRoll => "triplet_roll",
            FxKind::Mobius => "mobius",
            FxKind::Pump => "pump",
            FxKind::Gate => "gate",
            FxKind::EndlessPhaser => "endless_phaser",
        }
    }
    /// It goes one way for ever: up, or with negative beats down.
    pub fn endless(self) -> bool {
        matches!(self, FxKind::Mobius | FxKind::EndlessPhaser)
    }
    /// Effects that keep ringing after OFF (the input stops, the tail decays: "spillover").
    pub fn has_tail(self) -> bool {
        matches!(self, FxKind::Echo | FxKind::PingPong | FxKind::Delay | FxKind::Reverb | FxKind::Spiral | FxKind::Helix)
    }
    /// Effects that need the recent dry signal when they start (they record while armed).
    pub fn captures(self) -> bool {
        matches!(self, FxKind::Roll | FxKind::TripletRoll | FxKind::VinylBrake | FxKind::Helix)
    }
    /// The beat selector means something for this effect (Pitch uses only the depth knob).
    pub fn uses_time(self) -> bool {
        !matches!(self, FxKind::Pitch)
    }
    /// Beats chosen when the unit first switches to this effect.
    pub fn default_beats(self) -> f64 {
        match self {
            FxKind::Echo | FxKind::PingPong | FxKind::Delay | FxKind::Spiral | FxKind::Helix => 0.5,
            FxKind::Reverb => 8.0,
            FxKind::Noise => 4.0,
            FxKind::Flanger | FxKind::Phaser | FxKind::Filter => 8.0,
            FxKind::Roll | FxKind::Trans => 0.25,
            FxKind::Pitch | FxKind::VinylBrake => 1.0,
            FxKind::TripletFilter => 4.0,
            FxKind::TripletRoll => 1.0 / 3.0,
            FxKind::Mobius | FxKind::EndlessPhaser => 16.0,
            FxKind::Pump => 1.0,
            FxKind::Gate => 2.0,
        }
    }
    /// The second knob at the start (0.5 = the middle). The reverb: a little to the bright side.
    pub fn default_param(self) -> f64 {
        if self == FxKind::Reverb { 0.6 } else { 0.5 }
    }
    /// It moves in a cycle (so the cycle may be long), instead of holding that much sound.
    pub fn cycles(self) -> bool {
        matches!(self, FxKind::Flanger | FxKind::Phaser | FxKind::Filter | FxKind::TripletFilter | FxKind::Trans | FxKind::Noise | FxKind::Mobius | FxKind::EndlessPhaser | FxKind::Pump | FxKind::Gate)
    }
    pub fn max_ms(self) -> f64 {
        if self.cycles() {
            MAX_CYCLE_MS
        } else {
            MAX_MS
        }
    }
    /// The beat values ◀ ▶ step through.
    pub fn beat_list(self) -> &'static [f64] {
        match self {
            FxKind::TripletFilter | FxKind::TripletRoll => &TRIPLETS,
            FxKind::Mobius | FxKind::EndlessPhaser => &MOBIUS,
            FxKind::Pump => &PUMPS,
            FxKind::Gate => &GATES,
            k if k.cycles() && k != FxKind::Trans => &CYCLES,
            _ => &BEATS,
        }
    }
}

/// Colour FX types (one knob per channel; the type is global).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColourKind {
    /// No colour FX: the knobs do nothing.
    Off,
    #[default]
    Filter,
    Space,
    DubEcho,
    Sweep,
    Noise,
    Crush,
    Pitch,
    /// [r37] Three-band dynamics (right) and dirt (left). Last: clients know the others by their number.
    Smash,
}

impl ColourKind {
    /// It rings on by itself (so it runs after the fader).
    pub fn has_tail(self) -> bool {
        matches!(self, ColourKind::Space | ColourKind::DubEcho)
    }
    pub const ALL: [ColourKind; 9] = [
        ColourKind::Off,
        ColourKind::Filter,
        ColourKind::Space,
        ColourKind::DubEcho,
        ColourKind::Sweep,
        ColourKind::Noise,
        ColourKind::Crush,
        ColourKind::Pitch,
        ColourKind::Smash,
    ];
    pub fn index(self) -> usize {
        ColourKind::ALL.iter().position(|&k| k == self).unwrap_or(0)
    }
    pub fn from_index(i: usize) -> ColourKind {
        ColourKind::ALL.get(i).copied().unwrap_or_default()
    }
    pub fn name(self) -> &'static str {
        match self {
            ColourKind::Off => "off",
            ColourKind::Filter => "filter",
            ColourKind::Space => "space",
            ColourKind::DubEcho => "dub_echo",
            ColourKind::Sweep => "sweep",
            ColourKind::Noise => "noise",
            ColourKind::Crush => "crush",
            ColourKind::Pitch => "pitch",
            ColourKind::Smash => "smash",
        }
    }
}

/// The step after `beats` in `list` (dir > 0) or before it; clamps at the ends. Not on the list: from the nearest entry.
pub fn step_in(list: &[f64], beats: f64, dir: i8) -> f64 {
    let far = |b: f64| if (b < 0.0) == (beats < 0.0) { (b.abs().ln() - beats.abs().max(1e-6).ln()).abs() } else { f64::MAX };
    let i = (0..list.len()).fold(0, |best, k| if far(list[k]) < far(list[best]) { k } else { best });
    list[if dir > 0 { (i + 1).min(list.len() - 1) } else if dir < 0 { i.saturating_sub(1) } else { i }]
}

pub fn beat_step(beats: f64, dir: i8) -> f64 {
    step_in(&BEATS, beats, dir)
}

/// The beat clock a unit follows for one block: beat position at the block start and beats per
/// frame (in the domain the unit is processing: output frames, or source frames for a stem lane
/// under keylock). Never stopped: a paused deck still has a tempo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub beat: f64,
    pub bpf: f64,
    /// Beats per minute in output time (display).
    pub bpm: f64,
    /// The beat position comes from a grid (false: free running at 120 BPM / the set tempo).
    pub locked: bool,
}

impl Clock {
    pub fn free(sr: f64) -> Clock {
        Clock { beat: f64::NAN, bpf: 2.0 / sr, bpm: 120.0, locked: false }
    }
}

/// A unit as the UI sees it (copied into the snapshot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxSnap {
    pub kind: FxKind,
    pub beats: f64,
    /// Free time in ms (0 = beat mode).
    pub ms: f64,
    pub depth: f64,
    pub on: bool,
    /// 0..3 = deck, 4 = master.
    pub channel: u8,
    /// Stem part bits (0 = whole channel).
    pub part: u8,
    /// Processing audio now (on, fading, or a tail still ringing).
    pub active: bool,
    /// A part is selected but the deck has no prepared stems: the unit does nothing.
    pub needs_stems: bool,
    /// Tempo it follows (BPM, output time) and the effect time now (ms).
    pub bpm: f64,
    pub time_ms: f64,
    /// Tempo comes from a beat grid (false: 120 BPM, no grid).
    pub locked: bool,
    /// The second knob of this effect, the ranges it works on, FX QUANTIZE and the tapped tempo (0 = the track's).
    pub param: f64,
    pub bands: u8,
    pub quantize: bool,
    pub tempo: f64,
}

impl Default for FxSnap {
    fn default() -> Self {
        FxSnap {
            kind: FxKind::Echo,
            beats: 0.5,
            ms: 0.0,
            depth: 0.5,
            on: false,
            channel: MASTER,
            part: 0,
            active: false,
            needs_stems: false,
            bpm: 120.0,
            time_ms: 0.0,
            locked: false,
            param: 0.5,
            bands: ALL_BANDS,
            quantize: true,
            tempo: 0.0,
        }
    }
}

/// Colour FX as the UI sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColourSnap {
    pub kind: ColourKind,
    pub value: [f64; crate::command::DECKS],
    pub active: [bool; crate::command::DECKS],
    /// PARAMETER of the type chosen (Filter: its resonance).
    pub param: f64,
}

impl Default for ColourSnap {
    fn default() -> Self {
        ColourSnap { kind: ColourKind::Filter, value: [0.5; crate::command::DECKS], active: [false; crate::command::DECKS], param: 0.5 }
    }
}

/// JSON for the UI (`Engine::fx_state`, `pe_fx_json`).
#[derive(Serialize, Clone, Debug)]
pub struct FxUnitState {
    pub kind: &'static str,
    pub beats: f64,
    pub ms: f64,
    pub depth: f64,
    pub on: bool,
    /// 0..3 = deck, 4 = master.
    pub channel: u8,
    pub part: u8,
    pub active: bool,
    pub needs_stems: bool,
    pub bpm: f64,
    pub time_ms: f64,
    pub locked: bool,
    pub param: f64,
    pub bands: u8,
    pub quantize: bool,
    pub tempo: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct ColourState {
    pub kind: &'static str,
    pub value: [f64; crate::command::DECKS],
    pub active: [bool; crate::command::DECKS],
    pub param: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct FxState {
    pub units: Vec<FxUnitState>,
    pub colour: ColourState,
    pub beats: [f64; 11],
    /// [build] One-knob builds, per deck. Additive.
    pub build: BuildState,
}

impl FxState {
    pub fn from_snap(units: &[FxSnap; FX_UNITS], colour: &ColourSnap, build: &BuildSnap) -> FxState {
        FxState {
            units: units
                .iter()
                .map(|u| FxUnitState {
                    kind: u.kind.name(),
                    beats: u.beats,
                    ms: u.ms,
                    depth: u.depth,
                    on: u.on,
                    channel: u.channel,
                    part: u.part,
                    active: u.active,
                    needs_stems: u.needs_stems,
                    bpm: u.bpm,
                    time_ms: u.time_ms,
                    locked: u.locked,
                    param: u.param,
                    bands: u.bands,
                    quantize: u.quantize,
                    tempo: u.tempo,
                })
                .collect(),
            colour: ColourState { kind: colour.kind.name(), value: colour.value, active: colour.active, param: colour.param },
            beats: BEATS,
            build: build.into(),
        }
    }
}

/// Stem lanes a deck renders separately for stem FX: one per unit.
pub const LANES: usize = FX_UNITS;

/// Called by a deck for each stem lane it renders: process `buf` (interleaved stereo, `n`
/// frames) in place through the unit that owns lane `lane`. `src` = the frames are source frames
/// (keylock: the lane is processed before the time-stretcher, so the clock is the track's grid).
pub trait LaneFx {
    /// The deck's gain (automatic and trim) that lane is heard at, and how far it is up (0..1: it goes down while the
    /// deck's way through the stretcher changes).
    fn level(&mut self, _lane: usize, _gain: f32, _up: f32) {}
    /// `lane` has no stem to work on (any more) in these `n` frames: what it still rings with, into `buf`, before the
    /// deck's gain (`gain` now).
    fn rest(&mut self, _deck: usize, _lane: usize, _buf: &mut [f32], _n: usize, _gain: f32) {}
    fn lane(&mut self, deck: usize, lane: usize, buf: &mut [f32], n: usize, src: bool);
}

/// No stem lanes (plain `Deck::render`).
pub struct NoLanes;
impl LaneFx for NoLanes {
    fn lane(&mut self, _: usize, _: usize, _: &mut [f32], _: usize, _: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_steps() {
        assert_eq!(beat_step(0.5, 1), 0.75);
        assert_eq!(beat_step(0.5, -1), 0.25);
        assert_eq!(beat_step(16.0, 1), 16.0);
        assert_eq!(beat_step(1.0 / 16.0, -1), 1.0 / 32.0);
        assert_eq!(beat_step(1.0 / 32.0, -1), 1.0 / 32.0);
        assert_eq!(beat_step(0.3, 1), 0.5); // nearest is 1/4
    }

    #[test]
    fn kinds_round_trip() {
        for k in FxKind::ALL {
            assert_eq!(FxKind::from_index(k.index()), k);
            let j = serde_json::to_string(&k).unwrap();
            assert_eq!(j, format!("\"{}\"", k.name()));
        }
        for k in ColourKind::ALL {
            assert_eq!(ColourKind::from_index(k.index()), k);
            assert_eq!(serde_json::to_string(&k).unwrap(), format!("\"{}\"", k.name()));
        }
    }
}

// ------------------------------------------------------------------ [fx] fidelity ledger

/// Effects in one deck's path (Copy, in `DeckSnap`): per unit (kind, stem part, on the master),
/// and the colour FX type while its knob is off centre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxPath {
    pub units: [Option<(FxKind, u8, bool)>; FX_UNITS],
    pub colour: Option<ColourKind>,
    /// [build] Its flavor while it builds.
    pub build: Option<BuildKind>,
}

/// Registered into `crate::fidelity::FX_HOOK`: the ledger lists each effect with a severity.
/// Effects are the DJ's choice, so they are small, informational costs; ones that change the
/// sound's quality itself (crush, pitch shifting, vinyl brake) rank higher.
pub fn fidelity_items(d: &crate::state::DeckSnap, _deck: usize) -> Vec<(String, f64)> {
    let mut v = Vec::new();
    for (u, x) in d.fx_path.units.iter().enumerate() {
        let Some((kind, part, master)) = *x else { continue };
        let unit = match u {
            0 => "FX1",
            1 => "FX2",
            _ => "PAD FX",
        };
        let sev = match kind {
            FxKind::Pitch | FxKind::VinylBrake | FxKind::Helix => 0.3,
            FxKind::Roll | FxKind::TripletRoll | FxKind::Trans | FxKind::Noise | FxKind::Mobius | FxKind::Gate => 0.2,
            _ => 0.1,
        };
        let mut name = format!("{unit} {}", kind.name().replace('_', " ").to_uppercase());
        if master {
            name.push_str(" (master)");
        } else if part != 0 {
            let parts: Vec<&str> = [(PART_VOCALS, "vocals"), (PART_DRUMS, "drums"), (PART_BASS, "bass"), (PART_INST, "inst")]
                .iter()
                .filter(|(b, _)| part & b != 0)
                .map(|(_, n)| *n)
                .collect();
            name.push_str(&format!(" (stem FX: {})", parts.join("+")));
        }
        v.push((name, sev));
    }
    if let Some(b) = d.fx_path.build {
        v.push((format!("Build {}", b.name().to_uppercase()), 0.2));
    }
    if let Some(c) = d.fx_path.colour {
        let sev = match c {
            ColourKind::Crush | ColourKind::Pitch | ColourKind::Smash => 0.3,
            _ => 0.1,
        };
        v.push((format!("Colour FX {}", c.name().replace('_', " ").to_uppercase()), sev));
    }
    v
}
