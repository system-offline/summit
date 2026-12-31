//! Commands: the one vocabulary shared by the UI (JSON) and the controller map.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JogMode {
    Scratch,
    Nudge,
    Seek,
    /// Vinyl-mode paused platter rotation: moves playhead silently without CDJ 75 Hz stutter.
    SilentScrub,
    /// Playing/previewing outer-ring pitch bend only. No-op if the deck is paused when processed
    /// on the audio thread (prevents stale-snapshot ticks after Hot Cue/Cue release from buzzing).
    PitchBend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqBand {
    Low,
    Mid,
    High,
}

impl EqBand {
    pub fn index(self) -> usize {
        match self {
            EqBand::Low => 0,
            EqBand::Mid => 1,
            EqBand::High => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadphoneMode {
    Blend,
    Split,
}

/// XDJ-AZ Vinyl Speed Adjust method (Utility > Deck).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VinylMethod {
    Touch,
    TouchRelease,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotcueAction {
    Set,
    Trigger,
    Clear,
    /// Pad released (used when Hot Cue Gate playback is enabled while paused).
    Release,
}

/// Auto-Cue mode on track load (Pioneer CDJ / rekordbox).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoCueMode {
    /// Cue at 0:00 (headless/test default).
    #[default]
    Off,
    /// Skip leading silence to the first frame at or above −60 dBFS.
    FirstAudio,
    /// Jump to the track's first beat (falls back to FirstAudio when there is no grid).
    FirstBeat,
}

/// Memory cue action (CDJ MEMORY / DELETE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryAction {
    /// Store a memory cue at `seconds`, or (none) at the cue point when paused / here when playing.
    Set,
    /// Delete the memory cue at `seconds`, or (none) the one at the cue point.
    Delete,
    /// Delete every memory cue.
    Clear,
}

/// Which crossfader side a channel is on (mixer's A / THRU / B switch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XfSide {
    A,
    Thru,
    B,
}

/// Crossfader response curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossfaderCurve {
    /// Sharp / scratch cut: opens to unity right past `cut_lag` from the edge (snappy ~2.5 ms smoothing).
    Sharp,
    /// Constant / dipless (default): unity on both sides at center, smooth cosine fade over the far half.
    #[default]
    Constant,
    /// Smooth / gradual blend across the full travel (constant-power cosine/sine).
    Smooth,
}

/// Channel volume fader response curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaderCurve {
    /// Fast / bottom-heavy (`v^0.7`): opens early for quick upfader drops.
    Fast,
    /// Linear (`v`): uniform gain across travel.
    Linear,
    /// Smooth / top-heavy (`v^2`, default): fine control near unity for long blends.
    #[default]
    Smooth,
}

fn default_cut_lag() -> f64 {
    0.02
}

/// Number of decks the engine has (the Mac app shows 2 or 4; Android 2). [perf] 8 = headroom: idle
/// decks (not loaded, not running) cost nothing per block.
pub const DECKS: usize = 8;

/// [crashproof] Shortest loop a command may ask for (beats).
pub const MIN_LOOP_BEATS: f64 = 1.0 / 64.0;

/// Every command the engine accepts. JSON form: `{"type": "<snake_case variant>", ...fields}`.
/// Plain-old-data only (no heap), so it can cross the lock-free queue into the audio thread.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Play { deck: u8 },
    Pause { deck: u8 },
    TogglePlay { deck: u8 },
    Cue { deck: u8, down: bool },
    Seek { deck: u8, seconds: f64 },
    Jog { deck: u8, delta: f64, mode: JogMode },
    JogTouch { deck: u8, down: bool },
    Pitch { deck: u8, value: f64 },
    PitchRange { deck: u8, percent: f64 },
    Keylock { deck: u8, on: bool },
    Sync { deck: u8 },
    Volume { deck: u8, value: f64 },
    Eq { deck: u8, band: EqBand, value: f64 },
    Filter { deck: u8, value: f64 },
    Pfl { deck: u8, on: bool },
    Crossfader { value: f64 },
    MasterVolume { value: f64 },
    HeadphoneVolume { value: f64 },
    CueMix { value: f64 },
    HeadphoneMode { mode: HeadphoneMode },
    /// Route pre-Master-Volume master bus into the headphone cue bus (DJM / DDJ-FLX10 MASTER CUE).
    MasterCue { on: bool },
    /// Crossfader curve (sharp / constant / smooth), cut lag (0.01..0.05 for sharp), reverse (hamster), and disable (thru).
    CrossfaderCurve {
        curve: CrossfaderCurve,
        #[serde(default = "default_cut_lag")]
        cut_lag: f64,
        #[serde(default)]
        reverse: bool,
        #[serde(default)]
        disable: bool,
    },
    /// Channel volume fader curve (fast / linear / smooth) for all decks.
    FaderCurve { curve: FaderCurve },
    /// Internal master bus headroom pad in dB (−18..0, e.g. 0 / −3 / −6 / −9 / −12 dB), pre-Master-Volume.
    Headroom { db: f64 },
    Hotcue {
        deck: u8,
        index: u8,
        action: HotcueAction,
        /// Optional, for `set`: put the cue here instead of at the play position (restoring saved cues).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<f64>,
    },
    Loop { deck: u8, beats: f64 },
    Eject { deck: u8 },
    /// Vinyl Speed Adjust as on the XDJ-AZ: `on`, `method`, `time` 1..5 (default 3).
    VinylSpeed { deck: u8, on: bool, method: VinylMethod, time: f64 },
    /// Vinyl platter times in seconds (0..10, 1× ↔ stop), for tuning against captures.
    VinylTimes { deck: u8, touch: f64, release: f64, brake: f64, start: f64 },
    /// Put the cue point exactly there: a saved one comes back with its track. A deck that doesn't play goes to it.
    SetCue { deck: u8, seconds: f64 },
    /// Reverse playback (XDJ-AZ SHIFT + SLIP REV).
    Reverse { deck: u8, on: bool },
    /// [ctlview] SLIP REVERSE held (DDJ-FLX10): backwards while held; let go: on from where the track would have been.
    SlipReverse { deck: u8, on: bool },
    /// Latched beat sync (CDJ BEAT SYNC): match the master deck's tempo and phase now, and keep
    /// following its tempo until turned off (moving this deck's pitch also turns it off).
    SyncMode { deck: u8, on: bool },
    /// [sync] Which grid the deck plays, loops, jumps, quantizes and syncs to: `static` (one
    /// tempo) or `dynamic` (follows the music). A synced deck re-locks on the new grid.
    SyncGrid { deck: u8, mode: crate::grid::GridMode },
    /// Make this deck the tempo master (CDJ MASTER). Without one, the engine picks one: the
    /// playing deck, handing over when the master stops.
    Master { deck: u8 },
    /// Key sync: pitch-shift this deck (with keylock) so its key matches the master deck's.
    KeySync { deck: u8, on: bool },
    /// Track key for key sync and displays: 0..11 = major key on C..B, 12..23 = minor key on
    /// C..B (tonic semitone + 12 × minor), −1 = unknown. Send after `load`.
    Key { deck: u8, key: i8 },
    /// Manual key shift in semitones (−12..12; plays through keylock). Turns key sync off.
    KeyShift { deck: u8, semitones: f64 },
    /// Jump by `beats` (±) on the grid (120 BPM without one).
    BeatJump { deck: u8, beats: f64 },
    /// Manual loop: in point here (snapped to the grid with quantize on).
    LoopIn { deck: u8 },
    /// Manual loop: out point here; starts the loop from the in point.
    LoopOut { deck: u8 },
    /// Exit the active loop, or re-enter the last one (jumping to its start).
    Reloop { deck: u8 },
    /// Quantize: hot cues, cue set, and loop points snap to the nearest beat.
    Quantize { deck: u8, on: bool },
    /// Hot Cue Gate playback while paused (rekordbox Performance mode): pressing a set Hot Cue
    /// plays while held, returning to that Hot Cue on release; pressing PLAY while held latches.
    HotcueGate { on: bool },
    /// Auto-Cue on track load: skip leading silence to first audio (−60 dB), first beat, or off.
    AutoCue { mode: AutoCueMode },
    /// Cycle Auto-Cue mode: Off -> FirstAudio -> FirstBeat -> Off.
    CycleAutoCue,
    /// Active Loop: mark the current/last loop (or explicit start/end seconds) to auto-engage
    /// whenever the playhead enters it; `on: false` clears the active loop flag.
    ActiveLoop {
        deck: u8,
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<f64>,
    },
    /// Stems (perform/STEMS.md): `stem` 0..3 = vocals, drums, bass, inst; `action` toggle | on |
    /// off | solo | reset (all on, full level); optional `level` 0..1 for that stem. Needs stems
    /// attached to the deck (silently kept for later otherwise; reset on every load).
    Stem {
        deck: u8,
        stem: u8,
        action: crate::stems::StemAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<f64>,
    },
    /// Slip mode (CDJ SLIP): while on, scratching, loops, reverse and pause play over a "shadow"
    /// playhead that keeps going at the set tempo; when they end, playback continues from it.
    Slip { deck: u8, on: bool },
    /// Gain on top of the automatic gain, dB (-60..12, <= -60 or -inf = mute). `knob`: from a controller's own knob, so it stays
    /// for the next track; otherwise the next track starts at 0 again.
    Trim {
        deck: u8,
        db: f64,
        #[serde(default)]
        knob: bool,
    },
    /// Bring tracks to one loudness as they load (on by default; a loaded track keeps its gain).
    AutoGain { on: bool },
    /// The sound of every filter knob, each 0..1: resonance, width (1 = open, less = a band around the cutoff), drive.
    FilterShape { resonance: f64, width: f64, drive: f64 },
    /// [sync] What SYNC matches, for every deck: tempo and beat (`on`, the engine's start: the phase lock of
    /// `Core::drive_sync`), or the tempo only (off): a synced deck takes the master's tempo and nothing moves it.
    SyncPhase { on: bool },
    /// The EQ knobs of every deck: isolator (all the way down is silence) or EQ (−26 dB).
    EqIsolator { on: bool },
    /// The master's look-ahead limiter (on by default; off = linear clamp at ±1.0).
    Limiter { on: bool },
    /// Memory cues (up to 32 per deck, kept sorted).
    MemoryCue {
        deck: u8,
        action: MemoryAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<f64>,
    },
    /// CUE/LOOP CALL: go to the next (`direction` > 0) or previous memory cue and make it the cue
    /// point. The deck stops there (cue standby), as on a CDJ.
    CallCue { deck: u8, direction: i8 },
    /// Crossfader assignment of a channel (default: decks 1 and 3 on A, 2 and 4 on B).
    CrossfaderAssign { deck: u8, side: XfSide },
    /// [fx] Stems as a group: `part` bits 1 vocals, 2 drums, 4 bass, 8 inst (DDJ-FLX10 "INST" =
    /// bass + inst = 12). Same actions as `stem`.
    StemPart { deck: u8, part: u8, action: crate::stems::StemAction },
    /// [fx] Beat FX unit `unit` (0 FX1, 1 FX2, 2 PAD FX): choose the effect.
    FxSelect { unit: u8, kind: crate::fx::FxKind },
    /// [fx] Beat time (1/64..64 beats; leaves the free ms mode).
    FxBeats { unit: u8, beats: f64 },
    /// [fx] Beat ◀ (−1) / ▶ (+1) through 1/16 … 16.
    FxBeatStep { unit: u8, dir: i8 },
    /// [fx] Free time in ms (1..4000); 0 = back to beats.
    FxTime { unit: u8, ms: f64 },
    /// [fx] LEVEL/DEPTH 0..1.
    FxDepth { unit: u8, value: f64 },
    FxOn { unit: u8, on: bool },
    /// [fx] Channel select: 0..DECKS-1 = deck, `fx::MASTER` (255) = master (JSON also takes the
    /// legacy 4 for the master while the app shows at most 4 decks).
    FxChannel { unit: u8, channel: u8 },
    /// [fx] Stem part (bits 1 vocals, 2 drums, 4 bass, 8 inst; 0 = the whole channel). Needs
    /// prepared stems on the deck; the unit does nothing without them.
    FxPart { unit: u8, part: u8 },
    /// [fx] Momentary pad FX: `down` sets the unit to `kind`/`beats`/`part` on `deck` and turns it
    /// on; `up` turns it off (if the unit still runs that pad's effect).
    FxPad { unit: u8, deck: u8, kind: crate::fx::FxKind, beats: f64, part: u8, down: bool },
    /// [xdjaz] The unit's second knob (the X-PAD's parameter), 0..1; 0.5 = as the effect is made.
    FxParam { unit: u8, value: f64 },
    /// [xdjaz] FX FREQUENCY: the ranges the effect works on (bits 1 low, 2 mid, 4 high; 7 = all).
    FxBands { unit: u8, bands: u8 },
    /// [xdjaz] FX QUANTIZE for all units: on the track's grid, or from the moment of switching on.
    FxQuantize { on: bool },
    /// [xdjaz] A tapped tempo for all units; 0 = each track's own.
    FxTempo { bpm: f64 },
    /// [full] The step gate's pattern: eight steps, bit 0 the first; a set bit is an open step.
    FxSteps { unit: u8, pattern: u8 },
    /// [full] Hold the reverb's tail as an endless pad (the unit must be on Reverb; anything else: nothing happens).
    FxFreeze { unit: u8, on: bool },
    /// [full] The character of every filter knob (`djfilter::Character`); resonance, width and drive stay as set.
    FilterCharacter { character: crate::djfilter::Character },
    /// [xdjaz] The PARAMETER knob of one colour effect, 0..1; 0.5 = as the effect is made.
    ColourParam { kind: crate::fx::ColourKind, value: f64 },
    /// [fx] Colour FX type for all channels.
    ColourSelect { kind: crate::fx::ColourKind },
    /// [fx] Colour FX knob of a channel: 0..1, 0.5 = off.
    Colour { deck: u8, value: f64 },
    /// [units] Encoder steps, counted in the engine: two clicks inside one audio block are two steps.
    /// The effect `dir` places on in `FxKind::ALL` (wraps).
    FxKindStep { unit: u8, dir: i8 },
    /// [units] The channel `dir` places on: decks 0..`decks`-1, then the master (wraps).
    FxChannelStep { unit: u8, dir: i8, decks: u8 },
    /// [units] Flip these ranges (bits 1 low, 2 mid, 4 high). The last one lit stays on.
    FxBandToggle { unit: u8, bands: u8 },
    /// [units] One of the three `FilterShape` values, the others stay: `knob` 0 resonance, 1 width, 2 drive.
    FilterKnob { knob: u8, value: f64 },
    /// [build] The flavor of the one-knob build, for all decks.
    BuildSelect { kind: crate::fx::BuildKind },
    /// [build] The build knob of a deck: 0..1, 0.5 = off; right thins out, left closes down. Turned home it lets go on
    /// the next beat.
    Build { deck: u8, value: f64 },
    /// [build] Let go on the next beat, wherever the knob is; it builds again once it has been home.
    BuildRelease { deck: u8 },
    /// [build] For a pad: build up by itself over `beats` (1..64; negative = closing down, as the knob to the left).
    /// `build_release` as the pad comes up.
    BuildHold { deck: u8, beats: f64 },
    /// [build] The colour knobs (the app's and a controller's) turn Build instead of the colour effect. Off again: what
    /// is still built lets go on the beat.
    BuildKnobs { on: bool },
    /// [sampler] A sampler pad goes down / up. `slot` 0..63 (16 a bank); `deck`: whose pad (255 = the screen), the
    /// channel it plays on with an external mixer.
    SamplerPad { slot: u8, down: bool, #[serde(default = "no_deck")] deck: u8 },
    /// [sampler] Stop a slot (255 = all).
    SamplerStop { slot: u8 },
    SamplerMode { slot: u8, mode: crate::sampler::SampleMode },
    SamplerLevel { slot: u8, value: f64 },
    SamplerVolume { value: f64 },
    /// [sampler] The sampler in the headphones (before its level).
    SamplerCue { on: bool },
    /// [sampler] The bank the pads play, 0..3.
    SamplerBank { bank: u8 },
}

fn no_deck() -> u8 {
    crate::sampler::NONE
}

impl Command {
    pub fn deck(&self) -> Option<u8> {
        use Command::*;
        match *self {
            SetCue { deck, .. } | Play { deck } | Pause { deck } | TogglePlay { deck } | Cue { deck, .. } | Seek { deck, .. }
            | Jog { deck, .. } | JogTouch { deck, .. } | Pitch { deck, .. } | PitchRange { deck, .. }
            | Keylock { deck, .. } | Sync { deck } | Volume { deck, .. } | Eq { deck, .. }
            | Filter { deck, .. } | Pfl { deck, .. } | Hotcue { deck, .. } | Loop { deck, .. }
            | Eject { deck } | VinylSpeed { deck, .. } | VinylTimes { deck, .. } | Reverse { deck, .. } | SlipReverse { deck, .. }
            | SyncMode { deck, .. } | Master { deck } | KeySync { deck, .. } | Key { deck, .. }
            | KeyShift { deck, .. } | BeatJump { deck, .. } | LoopIn { deck } | LoopOut { deck }
            | Reloop { deck } | Quantize { deck, .. } | ActiveLoop { deck, .. } | Stem { deck, .. } | Slip { deck, .. }
            | MemoryCue { deck, .. } | CallCue { deck, .. } | CrossfaderAssign { deck, .. }
            | SyncGrid { deck, .. } | Colour { deck, .. } | Build { deck, .. } | BuildRelease { deck } | BuildHold { deck, .. } | FxPad { deck, .. } | StemPart { deck, .. } => Some(deck),
            _ => None,
        }
    }

    /// A press that is only meant for the moment it is made: seconds later, after the sound has stood still, it would
    /// start, stop or move something nobody asks for any more. Not releases, and nothing that says how a control stands
    /// or a setting is to be. `screen`: only what comes from a hand there (the app itself sends plays, seeks and loops).
    /// (Runs on the audio thread.)
    pub fn goes_stale(&self, screen: bool) -> bool {
        use crate::stems::StemAction;
        use Command::*;
        match *self {
            TogglePlay { .. } | Cue { down: true, .. } | Jog { .. } | BeatJump { .. } | LoopIn { .. } | LoopOut { .. } | Reloop { .. } | CallCue { .. }
            | Hotcue { action: HotcueAction::Trigger, .. } | FxPad { down: true, .. } | SamplerPad { down: true, .. } => true,
            Play { .. } | Seek { .. } | Sync { .. } | Eject { .. } | Reverse { on: true, .. } | SlipReverse { on: true, .. } | FxFreeze { on: true, .. }
            | BuildHold { .. } | FxBeatStep { .. } | FxKindStep { .. } | FxChannelStep { .. } | FxBandToggle { .. }
            | Hotcue { action: HotcueAction::Set, seconds: None, .. } | MemoryCue { seconds: None, .. }
            | Stem { action: StemAction::Toggle, .. } | StemPart { action: StemAction::Toggle, .. } => !screen,
            Loop { beats, .. } => !screen && beats != 0.0,
            _ => false,
        }
    }

    /// Both say where the same fader or knob stands: only the newer one counts.
    pub fn same_level(&self, o: &Command) -> bool {
        use Command::*;
        match (*self, *o) {
            (Volume { deck: a, .. }, Volume { deck: b, .. })
            | (Pitch { deck: a, .. }, Pitch { deck: b, .. })
            | (Filter { deck: a, .. }, Filter { deck: b, .. })
            | (Trim { deck: a, .. }, Trim { deck: b, .. })
            | (Colour { deck: a, .. }, Colour { deck: b, .. })
            | (Build { deck: a, .. }, Build { deck: b, .. })
            | (FxDepth { unit: a, .. }, FxDepth { unit: b, .. })
            | (FxParam { unit: a, .. }, FxParam { unit: b, .. })
            | (FilterKnob { knob: a, .. }, FilterKnob { knob: b, .. })
            | (SamplerLevel { slot: a, .. }, SamplerLevel { slot: b, .. }) => a == b,
            (Eq { deck: a, band: x, .. }, Eq { deck: b, band: y, .. }) => a == b && x == y,
            (ColourParam { kind: a, .. }, ColourParam { kind: b, .. }) => a == b,
            (Crossfader { .. }, Crossfader { .. })
            | (MasterVolume { .. }, MasterVolume { .. })
            | (HeadphoneVolume { .. }, HeadphoneVolume { .. })
            | (CueMix { .. }, CueMix { .. })
            | (SamplerVolume { .. }, SamplerVolume { .. }) => true,
            _ => false,
        }
    }

    pub fn from_json(s: &str) -> Result<Command, String> {
        let mut c: Command = serde_json::from_str(s).map_err(|e| format!("bad command: {e}"))?;
        // [perf] JSON clients (the app, Android, saved scripts) may send the legacy master 4.
        if let Command::FxChannel { channel, .. } = &mut c {
            *channel = crate::fx::channel_from_client(*channel as u64);
        }
        c.validate()?;
        Ok(c)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Allocation-free check for the audio thread (same rules as `validate`).
    pub fn is_valid(&self) -> bool {
        if self.deck().is_some_and(|d| d as usize >= DECKS) {
            return false;
        }
        match *self {
            Command::Hotcue { index, seconds, .. } => index <= 7 && seconds.is_none_or(|s| s.is_finite()),
            Command::Trim { db, .. } => db == f64::NEG_INFINITY || (db.is_finite() && (-60.0..=12.0).contains(&db)),
            Command::CrossfaderCurve { cut_lag, .. } => cut_lag.is_finite() && (0.0..=0.25).contains(&cut_lag),
            Command::Headroom { db } => db.is_finite() && (-18.0..=0.0).contains(&db),
            Command::PitchRange { percent, .. } => percent > 0.0 && percent <= 100.0,
            Command::Seek { seconds, .. } | Command::SetCue { seconds, .. } => seconds.is_finite(),
            Command::Jog { delta, .. } => delta.is_finite(),
            Command::VinylSpeed { time, .. } => time.is_finite() && (1.0..=5.0).contains(&time),
            Command::VinylTimes { touch, release, brake, start, .. } => {
                [touch, release, brake, start].iter().all(|t| t.is_finite() && (0.0..=10.0).contains(t))
            }
            // [crashproof] 0 = off, else at least 1/64 beat: a 1e-300-beat loop has zero length and hung the render
            Command::Loop { beats, .. } => beats.is_finite() && (beats == 0.0 || (MIN_LOOP_BEATS..=64.0).contains(&beats)),
            Command::ActiveLoop { start, end, .. } => {
                start.is_none_or(|s| s.is_finite() && s >= 0.0)
                    && end.is_none_or(|e| e.is_finite() && e >= 0.0)
                    && match (start, end) {
                        (Some(s), Some(e)) => e > s,
                        (None, None) => true,
                        _ => false,
                    }
            }
            Command::Key { key, .. } => (-1..=23).contains(&key),
            Command::KeyShift { semitones, .. } => semitones.is_finite() && (-12.0..=12.0).contains(&semitones),
            Command::BeatJump { beats, .. } => beats.is_finite() && beats.abs() <= 512.0,
            Command::Stem { stem, level, .. } => stem <= 3 && level.is_none_or(|l| l.is_finite()),
            Command::FxSelect { unit, .. }
            | Command::FxOn { unit, .. }
            | Command::FxBeatStep { unit, .. }
            | Command::FxSteps { unit, .. }
            | Command::FxFreeze { unit, .. } => {
                (unit as usize) < crate::fx::FX_UNITS
            }
            Command::FxBeats { unit, beats } => (unit as usize) < crate::fx::FX_UNITS && beats.is_finite() && (1.0 / 64.0..=64.0).contains(&beats.abs()),
            Command::FxTime { unit, ms } => (unit as usize) < crate::fx::FX_UNITS && ms.is_finite() && (0.0..=crate::fx::MAX_CYCLE_MS).contains(&ms),
            Command::FxParam { unit, value } => (unit as usize) < crate::fx::FX_UNITS && value.is_finite(),
            Command::FxBands { unit, bands } => (unit as usize) < crate::fx::FX_UNITS && bands <= 7,
            Command::FxTempo { bpm } => bpm == 0.0 || (20.0..=400.0).contains(&bpm),
            Command::ColourParam { value, .. } => value.is_finite(),
            Command::FxKindStep { unit, .. } => (unit as usize) < crate::fx::FX_UNITS,
            Command::FxChannelStep { unit, decks, .. } => (unit as usize) < crate::fx::FX_UNITS && (1..=DECKS as u8).contains(&decks),
            Command::FxBandToggle { unit, bands } => (unit as usize) < crate::fx::FX_UNITS && (1..=7).contains(&bands),
            Command::FilterKnob { knob, value } => knob <= 2 && value.is_finite(),
            Command::FxDepth { unit, value } => (unit as usize) < crate::fx::FX_UNITS && value.is_finite(),
            Command::FxChannel { unit, channel } => {
                (unit as usize) < crate::fx::FX_UNITS && crate::fx::is_valid_channel(channel)
            }
            Command::FxPart { unit, part } => (unit as usize) < crate::fx::FX_UNITS && part <= 15,
            Command::FxPad { unit, beats, part, .. } => {
                (unit as usize) < crate::fx::FX_UNITS && part <= 15 && beats.is_finite() && (1.0 / 64.0..=64.0).contains(&beats)
            }
            Command::Colour { value, .. } | Command::Build { value, .. } => value.is_finite(),
            Command::BuildHold { beats, .. } => beats.is_finite() && (1.0..=64.0).contains(&beats.abs()),
            Command::SamplerPad { slot, .. } | Command::SamplerMode { slot, .. } => (slot as usize) < crate::sampler::SLOTS,
            Command::SamplerStop { slot } => (slot as usize) < crate::sampler::SLOTS || slot == crate::sampler::NONE,
            Command::SamplerLevel { slot, value } => (slot as usize) < crate::sampler::SLOTS && value.is_finite(),
            Command::SamplerVolume { value } => value.is_finite(),
            Command::SamplerBank { bank } => (bank as usize) < crate::sampler::BANKS,
            Command::FilterShape { resonance, width, drive } => [resonance, width, drive].iter().all(|v| v.is_finite()),
            Command::StemPart { part, .. } => (1..=15).contains(&part),
            Command::MemoryCue { seconds, .. } => seconds.is_none_or(|s| s.is_finite() && s >= 0.0),
            Command::Pitch { value, .. }
            | Command::Volume { value, .. }
            | Command::Eq { value, .. }
            | Command::Filter { value, .. }
            | Command::Crossfader { value }
            | Command::MasterVolume { value }
            | Command::HeadphoneVolume { value }
            | Command::CueMix { value } => value.is_finite(),
            _ => true,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(d) = self.deck() {
            if d as usize >= DECKS {
                return Err(format!("deck must be 0..{}, got {d}", DECKS - 1));
            }
        }
        let finite = |x: f64, what: &str| {
            if x.is_finite() {
                Ok(())
            } else {
                Err(format!("{what} must be a finite number"))
            }
        };
        match *self {
            Command::Hotcue { index, seconds, .. } => {
                if index > 7 {
                    return Err(format!("hotcue index must be 0..7, got {index}"));
                }
                if let Some(s) = seconds {
                    finite(s, "seconds")?;
                }
            }
            Command::Trim { db, .. } => {
                if !(db == f64::NEG_INFINITY || (db.is_finite() && (-60.0..=12.0).contains(&db))) {
                    return Err(format!("trim must be -60..12 dB (or -inf), got {db}"));
                }
            }
            Command::CrossfaderCurve { cut_lag, .. } => {
                if !(cut_lag.is_finite() && (0.0..=0.25).contains(&cut_lag)) {
                    return Err(format!("crossfader cut_lag must be 0..0.25, got {cut_lag}"));
                }
            }
            Command::Headroom { db } => {
                if !(db.is_finite() && (-18.0..=0.0).contains(&db)) {
                    return Err(format!("headroom must be -18..0 dB, got {db}"));
                }
            }
            Command::PitchRange { percent, .. } => {
                if !(percent > 0.0 && percent <= 100.0) {
                    return Err(format!("pitch range must be in (0, 100] (e.g. 6, 10, 16 or 100), got {percent}"));
                }
            }
            Command::Seek { seconds, .. } | Command::SetCue { seconds, .. } => finite(seconds, "seconds")?,
            Command::Jog { delta, .. } => finite(delta, "delta")?,
            Command::VinylSpeed { time, .. } => {
                if !(time.is_finite() && (1.0..=5.0).contains(&time)) {
                    return Err(format!("vinyl speed time must be 1..5, got {time}"));
                }
            }
            Command::VinylTimes { .. } => {
                if !self.is_valid() {
                    return Err("vinyl times must be finite seconds in 0..10".into());
                }
            }
            Command::Loop { beats, .. } => {
                finite(beats, "beats")?;
                if beats < 0.0 || beats > 64.0 || (beats > 0.0 && beats < MIN_LOOP_BEATS) {
                    return Err(format!("loop beats must be 0 (off) or 1/64..64, got {beats}"));
                }
            }
            Command::ActiveLoop { .. } => {
                if !self.is_valid() {
                    return Err("active loop start/end must be both omitted or finite seconds with end > start >= 0".into());
                }
            }
            Command::Key { key, .. } => {
                if !(-1..=23).contains(&key) {
                    return Err(format!("key must be -1..23, got {key}"));
                }
            }
            Command::KeyShift { semitones, .. } => {
                if !self.is_valid() {
                    return Err(format!("key shift must be -12..12 semitones, got {semitones}"));
                }
            }
            Command::BeatJump { beats, .. } => {
                if !self.is_valid() {
                    return Err(format!("beat jump must be a finite number of beats (|beats| <= 512), got {beats}"));
                }
            }
            Command::MemoryCue { .. } => {
                if !self.is_valid() {
                    return Err("memory cue seconds must be a finite time >= 0".into());
                }
            }
            Command::Stem { stem, .. } => {
                if !self.is_valid() {
                    return Err(format!("stem must be 0..3 (vocals, drums, bass, inst) with a finite level, got {stem}"));
                }
            }
            Command::SamplerPad { .. }
            | Command::SamplerStop { .. }
            | Command::SamplerMode { .. }
            | Command::SamplerLevel { .. }
            | Command::SamplerVolume { .. }
            | Command::SamplerBank { .. } => {
                if !self.is_valid() {
                    return Err(format!("bad sampler command (slot 0..63, bank 0..3, finite values): {}", self.to_json()));
                }
            }
            Command::FxSelect { .. }
            | Command::FxOn { .. }
            | Command::FxBeatStep { .. }
            | Command::FxSteps { .. }
            | Command::FxFreeze { .. }
            | Command::FxBeats { .. }
            | Command::FxTime { .. }
            | Command::FxDepth { .. }
            | Command::FxChannel { .. }
            | Command::FxPart { .. }
            | Command::FxPad { .. }
            | Command::Colour { .. }
            | Command::Build { .. }
            | Command::BuildHold { .. }
            | Command::FxParam { .. }
            | Command::FxBands { .. }
            | Command::FxTempo { .. }
            | Command::ColourParam { .. }
            | Command::FxKindStep { .. }
            | Command::FxChannelStep { .. }
            | Command::FxBandToggle { .. }
            | Command::FilterKnob { .. }
            | Command::StemPart { .. } => {
                if !self.is_valid() {
                    return Err(format!(
                        "bad fx command (unit 0..{}, beats 1/64..64, ms 0..{}, channel 0..4, part 0..15 (stem_part 1..15), finite values): {}",
                        crate::fx::FX_UNITS - 1,
                        crate::fx::MAX_MS,
                        self.to_json()
                    ));
                }
            }
            Command::Pitch { value, .. }
            | Command::Volume { value, .. }
            | Command::Eq { value, .. }
            | Command::Filter { value, .. }
            | Command::Crossfader { value }
            | Command::MasterVolume { value }
            | Command::HeadphoneVolume { value }
            | Command::CueMix { value } => finite(value, "value")?,
            _ => {}
        }
        Ok(())
    }
}
