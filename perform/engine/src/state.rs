//! Snapshots from the audio thread (plain data, copied through a triple buffer) and the JSON
//! state the UIs read.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Default)]
pub struct DeckSnap {
    pub gen: u64,
    /// Automatic gain plus trim, and the trim alone, dB.
    pub gain_db: f64,
    pub trim_db: f64,
    /// The part of the automatic gain that leans on the master limiter: the track's own peaks go this far
    /// past the ceiling and the limiter takes them (0 for most tracks; up to 4 for dynamic ones).
    pub lean_db: f64,
    /// Where the track is heard right now (s) and how fast it moves there: `position` as it was one
    /// output latency ago (crate::heard). For pictures and lights; the engine itself uses `position`.
    pub heard: f64,
    pub heard_rate: f64,
    pub loaded: bool,
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
    pub running: bool,
    pub rate: f64,
    pub pitch: f64,
    pub pitch_range: f64,
    pub keylock: bool,
    pub synced: bool,
    pub volume: f64,
    pub eq: [f64; 3],
    /// The EQ knobs cut completely (isolator), not to −26 dB.
    pub isolator: bool,
    pub filter: f64,
    pub pfl: bool,
    pub cue_point: f64,
    pub hotcues: [f64; 8],
    pub loop_start: f64,
    pub loop_end: f64,
    pub loop_beats: f64,
    /// Beats asked for when the loop had to be made shorter to fit before the end of the track (0 = it fits).
    pub loop_asked: f64,
    pub bpm: f64,
    pub beat_offset: f64,
    pub scratch: bool,
    /// Platter speed actually playing (× normal, signed: negative = backwards).
    pub speed: f64,
    pub reverse: bool,
    pub vinyl: crate::deck::Vinyl,
    /// Additive (XDJ-AZ controls): tempo master, key sync, track key (−1 unknown, 0..11 major,
    /// 12..23 minor on C..B), key shift in semitones, quantize.
    pub master: bool,
    pub key_sync: bool,
    pub key: i8,
    pub key_shift: f64,
    pub quantize: bool,
    /// Additive: stems on this deck (engine/src/stems.rs).
    pub stems: crate::stems::StemsSnap,
    /// [fx] Effects in this deck's path, for the fidelity ledger (crate::fx::FxPath).
    pub fx_path: crate::fx::FxPath,
    /// Additive (2026-12-18): slip mode, the shadow playhead while a slip action runs (NaN
    /// otherwise), memory cues (seconds, sorted, NaN-padded), crossfader side (0 A, 1 THRU, 2 B).
    pub slip: bool,
    pub slip_position: f64,
    pub memory: [f64; crate::deck::MEMORY_CUES],
    pub xf_assign: u8,
    /// [sync] Additive: grid the deck uses (0 static, 1 dynamic), whether a dynamic grid is
    /// there to switch to, the beat number at the playhead (fractional, NaN = no grid), its
    /// 1-based place in the bar, the local tempo there (track BPM before `rate`, averaged over a bar), the grid's
    /// confidence (0..1), whether the beat at the playhead is in a low-confidence span, and the
    /// last measured sync phase error (ms of output time, NaN when not phase-locked).
    pub grid_mode: u8,
    pub has_dynamic: bool,
    pub beat: f64,
    pub beat_in_bar: u8,
    pub local_bpm: f64,
    pub grid_confidence: f32,
    pub grid_unsure: bool,
    pub sync_error_ms: f64,
    /// [fidelity] The time-stretcher is in the path (keylock or key shift), and the tempo it runs at.
    pub stretching: bool,
    pub tempo: f64,
    /// Saved active loop flag (auto-engages when playhead enters) and loop-adjust state (0 none, 1 in, 2 out).
    pub active_loop: bool,
    pub loop_adjust: u8,
    pub loop_in_marked: bool,
    /// Single-authority domain rules state (crate::domain).
    pub at_cue: bool,
    pub rules_bits: u8,
    pub master_blocker: i8,
    pub has_last_loop: bool,
    /// Monotonic count of paused-jog CDJ stutter activations (diagnostics only, not in FFI).
    pub stutter_count: u64,
    /// Seconds of audio replaced with silence due to decode damage (0 when clean).
    pub damaged_s: f32,
}

impl DeckSnap {
    /// The loop running is the one a pad or button of `beats` starts (also when it had to be cut short to fit).
    pub fn loop_is(&self, beats: f64) -> bool {
        beats > 0.0 && [self.loop_beats, self.loop_asked].iter().any(|b| (b - beats).abs() < 1e-9)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    pub decks: [DeckSnap; crate::command::DECKS],
    /// Tempo master deck, −1 = none. Additive.
    pub master: i8,
    pub crossfader: f64,
    pub master_volume: f64,
    pub headphone_volume: f64,
    pub cue_mix: f64,
    pub split: bool,
    pub master_cue: bool,
    pub headroom_db: f64,
    pub xf_curve: crate::command::CrossfaderCurve,
    pub xf_cut_lag: f64,
    pub xf_reverse: bool,
    pub xf_disable: bool,
    pub fader_curve: crate::command::FaderCurve,
    /// Peak levels [l, r], master and cue buses.
    pub master_level: [f32; 2],
    pub cue_level: [f32; 2],
    /// [H4] Pre-fader, post-Trim/EQ/Filter/ColorFX stereo peak levels [l, r] per channel.
    pub channel_levels: [[f32; 2]; crate::command::DECKS],
    /// [H4] Per-channel clip flags (peak >= 1.0 or true-peak > 0 dBTP, short hold so UI/MIDI never miss a transient).
    pub channel_clip: [bool; crate::command::DECKS],
    /// [H4] Master clip flag (peak >= 1.0 or true-peak > 0 dBTP, short hold).
    pub master_clip: bool,
    pub seq: u64,
    /// Engine clock: frames rendered / sample rate.
    pub time: f64,
    /// Audio callback load: render time / buffer duration (smoothed, and worst recent).
    pub load: f32,
    pub load_max: f32,
    /// Host clock when this snapshot was published (`host_ticks()`; mach_absolute_time on Apple),
    /// so a UI can extrapolate positions to its display time. Additive (FFI fast path).
    pub host_ticks: u64,
    /// [fx] Beat FX units and colour FX. Additive.
    pub fx: [crate::fx::FxSnap; crate::fx::FX_UNITS],
    pub colour: crate::fx::ColourSnap,
    /// [build] One-knob builds, per deck. Additive.
    pub build: crate::fx::BuildSnap,
    /// [fidelity] True peak / overs / limiter / LUFS meters (crate::meter).
    pub meters: crate::meter::MeterSnap,
    /// [units] What the controllers' knobs and lights need beyond the above. Additive.
    pub knobs: KnobSnap,
    /// [sampler] Additive.
    pub sampler: crate::sampler::SamplerSnap,
    /// Current Auto-Cue mode across decks.
    pub auto_cue: crate::command::AutoCueMode,
}

/// [units] Settings a hardware knob or light shows and the effects' own snapshots don't have.
#[derive(Clone, Copy, Debug, Default)]
pub struct KnobSnap {
    /// Resonance, width, drive.
    pub filter: [f64; 3],
    pub filter_character: crate::djfilter::Character,
    /// Per unit: the step gate's pattern, and whether the reverb is frozen.
    pub fx_steps: [u8; crate::fx::FX_UNITS],
    pub fx_frozen: [bool; crate::fx::FX_UNITS],
}

// ------------------------------------------------------------------ host clock

#[cfg(target_vendor = "apple")]
mod host_clock {
    #[repr(C)]
    struct MachTimebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut MachTimebase) -> i32;
    }
    /// Real-time safe (a commpage read).
    pub fn ticks() -> u64 {
        unsafe { mach_absolute_time() }
    }
    pub fn seconds(ticks: u64) -> f64 {
        static TB: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        let k = *TB.get_or_init(|| {
            let mut tb = MachTimebase { numer: 0, denom: 0 };
            unsafe { mach_timebase_info(&mut tb) };
            if tb.denom == 0 {
                1e-9
            } else {
                tb.numer as f64 / tb.denom as f64 * 1e-9
            }
        });
        ticks as f64 * k
    }
}

#[cfg(not(target_vendor = "apple"))]
mod host_clock {
    use std::sync::OnceLock;
    use std::time::Instant;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    /// Nanoseconds since the first call in this process.
    pub fn ticks() -> u64 {
        EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
    }
    pub fn seconds(ticks: u64) -> f64 {
        ticks as f64 * 1e-9
    }
}

/// Host clock ticks. On Apple platforms this is `mach_absolute_time()`, the clock behind
/// `CACurrentMediaTime()` and display-link timestamps.
pub fn host_ticks() -> u64 {
    host_clock::ticks()
}

/// Host ticks → seconds (same base as `CACurrentMediaTime()` on Apple platforms).
pub fn host_seconds(ticks: u64) -> f64 {
    host_clock::seconds(ticks)
}

/// [perf] midir's message time → host seconds (`state::host_seconds` base). On CoreMIDI midir
/// passes the packet's host time in µs (`AudioConvertHostTimeToNanos / 1000`, "now" for
/// unstamped packets), the same clock as `mach_absolute_time`. Elsewhere its origin differs: use
/// the arrival time.
pub fn host_seconds_from_midir(ts_us: u64) -> f64 {
    let now = crate::state::host_seconds(crate::state::host_ticks());
    if cfg!(target_vendor = "apple") {
        let t = ts_us as f64 * 1e-6;
        // Guard against another origin: only trust it within a second of now.
        if (now - t).abs() < 1.0 {
            return t;
        }
    }
    now
}

// ------------------------------------------------------------------ per-frame state

/// Deck load status, as in the JSON state's `status`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckStatus {
    #[default]
    Empty = 0,
    Loading = 1,
    Ready = 2,
    Error = 3,
}

impl DeckStatus {
    pub fn from_name(s: &str) -> DeckStatus {
        match s {
            "loading" => DeckStatus::Loading,
            "ready" => DeckStatus::Ready,
            "error" => DeckStatus::Error,
            _ => DeckStatus::Empty,
        }
    }
}

/// Everything a UI draws every display frame, resolved like `State` (decks that are not live
/// read as empty: position 0, no cues, bpm 0) but without allocation or JSON. Additive (FFI).
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub snap: Snapshot,
    pub status: [DeckStatus; crate::command::DECKS],
    /// Load generation per deck: changes on every load/eject (refetch the waveform when it does).
    pub load_gen: [u64; crate::command::DECKS],
    /// Last decode + analysis time, ms (NaN when none).
    pub load_ms: [f64; crate::command::DECKS],
    pub sample_rate: u32,
}

// ------------------------------------------------------------------ JSON state

#[derive(Serialize, Clone, Copy, Debug)]
pub struct EqState {
    pub low: f64,
    pub mid: f64,
    pub high: f64,
}

#[derive(Serialize, Clone, Copy, Debug)]
pub struct LoopState {
    pub start: f64,
    pub end: f64,
    pub beats: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct DeckState {
    pub path: Option<String>,
    pub status: &'static str,
    pub error: Option<String>,
    /// The file on this deck is damaged: this many seconds of it are silence or missing at the end.
    pub damaged: Option<f64>,
    pub duration: f64,
    pub position: f64,
    pub playing: bool,
    pub bpm: Option<f64>,
    pub rate: f64,
    pub effective_bpm: Option<f64>,
    pub keylock: bool,
    pub pitch_range: f64,
    pub volume: f64,
    pub eq: EqState,
    pub filter: f64,
    pub pfl: bool,
    pub cue_point: f64,
    pub hotcues: [Option<f64>; 8],
    #[serde(rename = "loop")]
    pub loop_: Option<LoopState>,
    pub beat_offset: f64,
    // Extras beyond the original contract (additive).
    pub pitch: f64,
    pub synced: bool,
    pub scratching: bool,
    pub load_ms: Option<f64>,
    /// Platter speed (× normal, signed), reverse playback, and the vinyl ramp times in seconds
    /// (`touch`, `release`, `brake`, `start`; all 0 = Vinyl Speed Adjust off). Additive.
    pub speed: f64,
    pub reverse: bool,
    pub vinyl: crate::deck::Vinyl,
    /// Additive: tempo master, key sync on, track key (−1 unknown, 0..11 major, 12..23 minor
    /// on C..B), key shift in semitones, quantize.
    pub master: bool,
    pub key_sync: bool,
    pub key: i8,
    pub key_shift: f64,
    pub quantize: bool,
    /// Additive (2026-12-18): slip mode; the shadow playhead (seconds) while a slip action runs;
    /// memory cues (seconds, sorted); crossfader side "a" | "thru" | "b".
    pub slip: bool,
    pub slip_position: Option<f64>,
    pub memory_cues: Vec<f64>,
    pub crossfader_assign: &'static str,
    /// [sync] Additive: "static" | "dynamic" (the grid this deck uses), a dynamic grid exists,
    /// beat number at the playhead (fractional), its place in the bar, the local tempo (track
    /// BPM, bar-averaged), grid confidence 0..1, low-confidence span here, and the sync loop's
    /// last phase error in ms (null when not phase-locked).
    pub grid_mode: &'static str,
    pub grid_dynamic: bool,
    pub beat: Option<f64>,
    pub beat_in_bar: u8,
    pub local_bpm: Option<f64>,
    pub grid_confidence: f32,
    pub grid_unsure: bool,
    pub sync_error_ms: Option<f64>,
    pub active_loop: bool,
    pub loop_adjust: u8,
}

#[derive(Serialize, Clone, Copy, Debug)]
pub struct Levels {
    pub master: [f32; 2],
    pub cue: [f32; 2],
}

#[derive(Serialize, Clone, Debug)]
pub struct MidiLogEntry {
    /// Raw message, hex ("B1 0A 01").
    pub bytes: String,
    /// The command it produced (same JSON as `command()` takes), or null.
    pub command: Option<serde_json::Value>,
    /// Why, when it is not obvious: "shift layer", "soft takeover: waiting", "unmapped", ...
    pub note: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct MidiState {
    pub connected: bool,
    pub port: Option<String>,
    pub shift: bool,
    pub vinyl: bool,
    /// Last ~50 messages, oldest first.
    pub recent: Vec<MidiLogEntry>,
}

#[derive(Serialize, Clone, Debug)]
pub struct OutputState {
    /// Current output device name; null while there is none (decks keep running silently).
    pub device: Option<String>,
    pub buffer_frames: Option<u32>,
    pub device_sample_rate: Option<u32>,
    /// The device runs at another rate than the engine; converted at the output.
    pub resampling: bool,
    /// How many times the stream was reopened (device switches and recoveries).
    pub switches: u64,
    /// Why the last switch happened ("default output device changed", "stream error: ...").
    pub last_event: Option<String>,
    /// Why there is no device right now.
    pub error: Option<String>,
    /// [perf] Set when the requested buffer was raised to the rate's minimum (show it by the
    /// buffer picker), e.g. "At 96 kHz Summit needs at least 128 frames (1.3 ms) ...".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer_note: Option<String>,
    /// [audioout] CoreAudio UID of the device in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// [audioout] The picked device is missing; the system default plays (plain English).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// [audioout] Master / phones pairs (0-based first channel); phones only = stereo headphone mix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master_pair: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phones_pair: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<u16>,
    /// Audio callback CPU load (render time / buffer duration), smoothed and recent worst.
    pub load: f32,
    pub load_max: f32,
}

#[derive(Serialize, Clone, Debug)]
pub struct State {
    pub sample_rate: u32,
    /// Four decks (additive: was two). The Mac app shows 2 or 4; Android shows the first two.
    pub decks: Vec<DeckState>,
    pub crossfader: f64,
    pub master_volume: f64,
    pub headphone_volume: f64,
    pub cue_mix: f64,
    pub headphone_mode: &'static str,
    pub master_cue: bool,
    pub levels: Levels,
    pub midi: MidiState,
    pub output: OutputState,
    pub seq: u64,
    pub time: f64,
    /// Tempo master deck (null = none). Additive.
    pub master: Option<u8>,
    /// The XDJ-AZ controller: connection, session, audio routing, and the controller-check log.
    pub xdjaz: crate::xdjaz_map::AzState,
    /// [fx] Beat FX units (FX1, FX2, PAD FX) and colour FX. Additive.
    pub fx: crate::fx::FxState,
}
