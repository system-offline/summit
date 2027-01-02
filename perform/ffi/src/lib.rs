//! perform_ffi: C ABI over the Perform engine, for the native Mac app (Swift links the static
//! library; header: mac/Sources/CPerformEngine/include/perform_engine.h). See perform/DESIGN.md.
//!
//! Thread rules: every function except `pe_destroy` may be called from any thread, concurrently.
//! None of them touch the audio thread (commands go through a lock-free queue, state comes from a
//! triple buffer); they take short engine mutexes that are only held for microseconds.
//! `pe_destroy` must be the last call on a handle. Strings and byte buffers returned by the
//! library are owned by the caller and freed with `pe_string_free` / `pe_bytes_free`.

#![allow(clippy::missing_safety_doc)] // the C contract is documented in the header

use std::cell::RefCell;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use perform_engine::state::{host_seconds, host_ticks, Frame};
use perform_engine::{Command, Engine, EqBand, HeadphoneMode, HotcueAction, JogMode, OutputConfig};

pub const PE_ABI_VERSION: u32 = 11; // 11: PEDeckFrame.rules_bits + master_blocker, PEFrame.auto_cue, pe_surface_profile_json. 10: loop_asked + per-channel levels & clip + master_clip + xf_assign, master_cue. 7: lean_db. [perf] 2: PE_DECKS 8, PE_FX_MASTER 255. [zerocopy] 3: pe_shared (PEShared region). 4: PESharedData.ctl_gen. 5: heard_rate, gain_db, trim_db (sw-audio). 6: two slots in the shared regions

pub const PE_OK: i32 = 0;
pub const PE_ERR_NULL: i32 = -1;
pub const PE_ERR_ARG: i32 = -2;
pub const PE_ERR_ENGINE: i32 = -3;
pub const PE_ERR_PANIC: i32 = -4;

/// Opaque engine handle.
pub struct PEEngine {
    engine: std::sync::Arc<Engine>,
    /// Lighting subsystem (Mac only, feature `lighting`): empty until `pe_light_enable`.
    #[cfg(feature = "lighting")]
    light: std::sync::Mutex<lighting::LightState>,
    /// The running lighting system's settings and live commands (Blackout), reached without `light`.
    #[cfg(feature = "lighting")]
    light_quick: std::sync::Mutex<Option<perform_lighting::system::Quick>>,
    /// [zerocopy] The lighting render thread's lock-free region (`pe_light_shared`).
    #[cfg(feature = "lighting")]
    light_shared: std::sync::Arc<lighting::LightRegion>,
    /// [rec] Mix recording + tracklist (pe_rec_*, record.rs).
    rec: perform_engine::record::RecordHub,
    /// [zerocopy] The shared frame region the audio thread publishes into (`pe_shared`).
    shared: std::sync::Arc<shared::Region>,
}

impl Drop for PEEngine {
    fn drop(&mut self) {
        // lighting first: its render thread holds a reference to the engine
        #[cfg(feature = "lighting")]
        if let Ok(mut q) = self.light_quick.lock() {
            *q = None;
        }
        #[cfg(feature = "lighting")]
        if let Ok(mut l) = self.light.lock() {
            *l = lighting::LightState::default();
        }
    }
}

#[cfg(feature = "lighting")]
pub mod lighting;
// Live lighting agent: pe_light_call / pe_light_live (overrides, scenes, editors, control surface).
#[cfg(feature = "lighting")]
pub mod lighting_live;
#[cfg(feature = "lighting")]
pub mod lighting_control;
#[cfg(feature = "lighting")]
pub mod lighting_link; // live-lighting agent: follow Summit decks or Pro DJ Link
#[cfg(feature = "lighting")]
pub mod lighting_pixels; // [pixels] pixel bars: pixel.* calls, pe_light_cells, gallery preview
#[cfg(feature = "lighting")]
pub mod lighting_blocks; // [blocks] building blocks 11–20: blocks.catalog, accretion.*
#[cfg(feature = "lighting")]
pub mod lighting_colorsets; // [colorsets] colour sets: {"type":"colorset"} command, colorsets.* calls
pub mod lighting_energy; // [energy] energy levels: {"type":"energy"} command, energy.* calls
#[cfg(feature = "lighting")]
pub mod lighting_dropsync; // [dropsync] show ↔ audio link: dropsync.* calls, pe_light_follow_grid
#[cfg(feature = "lighting")]
pub mod lighting_video; // [video] offline show sampler for the show-video renderer (pe_light_sample_show)
// Controllers agent: pe_controller_call (controller maps, MIDI learn, rekordbox import, Pro DJ Link).
pub mod controllers;
#[cfg(feature = "core")]
pub mod core_db;
#[cfg(feature = "core")]
pub mod sources; // [sources] sc_call "sources.*", sc_sources_set_transport
#[cfg(all(feature = "core", feature = "stems"))]
pub mod sections_model; // [secml] the section model for analysis: sections.model / sections.set_algo / sections.why
pub mod record; // [rec] pe_rec_* / pe_health_*
pub mod fidelity; // [fidelity] pe_fidelity_json / pe_fidelity_set_source (the fidelity ledger)
#[cfg(feature = "stems")]
pub mod stems;
pub mod codec; // [codec] pe_codec_info: decoder / gapless trim per file (why views)
pub mod sampler; // [sampler] pe_sampler_*
pub mod shared; // [zerocopy] the shared frame region (pe_shared): in-place UI reads, no JSON

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PEConfig {
    /// 0 = system default output (follows device changes), 1 = null (no sound card).
    pub output: i32,
    /// 0 = default (device rate; 48000 for null).
    pub sample_rate: u32,
    /// 0 = default (256).
    pub buffer_frames: u32,
    /// Watch for a DJControl CoreMIDI port and keep reconnecting to it.
    pub midi_autoconnect: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PEDeckFrame {
    /// 0 empty, 1 loading, 2 ready, 3 error.
    pub status: i32,
    pub playing: bool,
    pub keylock: bool,
    pub synced: bool,
    pub pfl: bool,
    pub scratching: bool,
    pub loop_active: bool,
    /// Tempo master, slip mode on, quantize on, key sync on, reverse.
    pub master: bool,
    pub slip: bool,
    pub quantize: bool,
    pub key_sync: bool,
    pub reverse: bool,
    /// [sync] Grid bits: 1 = the deck uses its dynamic grid, 2 = a dynamic grid exists,
    /// 4 = the beat at the playhead is in a low-confidence span. (Was padding: same layout.)
    pub grid: u8,
    /// Changes on every load/eject: refetch the waveform when it does.
    pub load_gen: u64,
    pub position: f64,
    pub duration: f64,
    pub rate: f64,
    /// Fader position −1..1 (can sit outside after sync).
    pub pitch: f64,
    /// Percent: 8, 16 or 50.
    pub pitch_range: f64,
    /// 0 = unknown.
    pub bpm: f64,
    /// bpm × rate, 0 = unknown.
    pub effective_bpm: f64,
    pub beat_offset: f64,
    pub cue_point: f64,
    /// Seconds, NaN = empty slot.
    pub hotcues: [f64; 8],
    /// NaN when no loop.
    pub loop_start: f64,
    pub loop_end: f64,
    pub loop_beats: f64,
    pub volume: f64,
    /// low, mid, high.
    pub eq: [f64; 3],
    pub filter: f64,
    /// Last decode + analysis time, ms; NaN = none.
    pub load_ms: f64,
    /// Slip mode's shadow playhead (seconds) while a slip action runs; NaN otherwise.
    pub slip_position: f64,
    /// Key shift, semitones.
    pub key_shift: f64,
    /// Gain on the track, dB: automatic plus trim, and the trim alone.
    pub gain_db: f64,
    pub trim_db: f64,
    /// How fast `position` moves right now (× normal); behind `rate` by the output's latency.
    pub heard_rate: f64,
    /// The part of `gain_db` that leans on the master limiter, dB (0 for most tracks).
    pub lean_db: f64,
    /// Beats asked for when the loop was cut short to fit before the end of the track (0 = it fits).
    pub loop_asked: f64,
    /// [H4] Pre-fader, post-Trim/EQ/Filter/ColorFX stereo peak levels [l, r].
    pub level: [f32; 2],
    /// Crossfader assignment: 0 = A, 1 = THRU, 2 = B.
    pub xf_assign: u8,
    /// [H4] Pre-fader channel clip flag (peak >= 1.0 or true-peak > 0 dBTP).
    pub clip: bool,
    /// Bits 0..=2 = TransportState (0 empty, 1 loading, 2 playing, 3 previewing, 4 pausedAtCue, 5 pausedElsewhere);
    /// bits 3..=4 = MasterEligibility (0 allowed, 1 noTrack, 2 noBpm, 3 anotherDeckPlaying).
    pub rules_bits: u8,
    /// Leader deck index blocking MASTER eligibility, or -1 when none.
    pub master_blocker: i8,
    /// Seconds of audio replaced with silence due to decode damage (0 when clean).
    pub damaged_s: f32,
}

/// Decks in `PEFrame.decks` (the engine has 4; Android shows 2).
pub const PE_DECKS: usize = perform_engine::command::DECKS;
/// [fx] Channel values of crossfader sides, sampler, and master bus in FX commands and `pe_fx_json` (decks are 0..PE_DECKS-1).
pub const PE_FX_CF_A: u8 = perform_engine::fx::CF_A;
pub const PE_FX_CF_B: u8 = perform_engine::fx::CF_B;
pub const PE_FX_SAMPLER: u8 = perform_engine::fx::SAMPLER;
pub const PE_FX_MASTER: u8 = perform_engine::fx::MASTER;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PEFrame {
    pub decks: [PEDeckFrame; PE_DECKS],
    pub crossfader: f64,
    pub master_volume: f64,
    pub headphone_volume: f64,
    pub cue_mix: f64,
    /// Peak levels [l, r].
    pub master_level: [f32; 2],
    pub cue_level: [f32; 2],
    /// Audio callback load (smoothed, recent worst).
    pub load: f32,
    pub load_max: f32,
    /// 0 blend, 1 split.
    pub headphone_mode: i32,
    pub sample_rate: u32,
    /// Engine clock, seconds of audio rendered.
    pub time: f64,
    /// Host time (CACurrentMediaTime base) when the audio thread published this state.
    pub host_time: f64,
    /// Increments on every audio buffer.
    pub seq: u64,
    /// Pre-Master-Volume master bus routed into the headphone cue bus.
    pub master_cue: bool,
    /// [H4] Master clip flag (peak >= 1.0 or true-peak > 0 dBTP).
    pub master_clip: bool,
    /// Auto-Cue mode: 0 = Off, 1 = FirstAudio, 2 = FirstBeat.
    pub auto_cue: u8,
    pub _pad_mix: [u8; 5],
}

/// Command kinds for `pe_command` (the command table in DESIGN.md, in order).
pub mod kind {
    pub const PLAY: i32 = 1;
    pub const PAUSE: i32 = 2;
    pub const TOGGLE_PLAY: i32 = 3;
    pub const CUE: i32 = 4;
    pub const SEEK: i32 = 5;
    pub const JOG: i32 = 6;
    pub const JOG_TOUCH: i32 = 7;
    pub const PITCH: i32 = 8;
    pub const PITCH_RANGE: i32 = 9;
    pub const KEYLOCK: i32 = 10;
    pub const SYNC: i32 = 11;
    pub const VOLUME: i32 = 12;
    pub const EQ: i32 = 13;
    pub const FILTER: i32 = 14;
    pub const PFL: i32 = 15;
    pub const CROSSFADER: i32 = 16;
    pub const MASTER_VOLUME: i32 = 17;
    pub const HEADPHONE_VOLUME: i32 = 18;
    pub const CUE_MIX: i32 = 19;
    pub const HEADPHONE_MODE: i32 = 20;
    pub const HOTCUE: i32 = 21;
    pub const LOOP: i32 = 22;
    pub const EJECT: i32 = 23;
    pub const TRIM: i32 = 24;
    pub const MASTER_CUE: i32 = 25;
}

/// A typed command without JSON. Field use per kind is documented in the header.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PECommand {
    pub kind: i32,
    pub deck: i32,
    /// down/on (0/1), jog mode, eq band, hotcue index, headphone mode.
    pub arg: i32,
    /// hotcue action.
    pub arg2: i32,
    /// value / seconds / delta / percent / beats (NaN = none for hotcue set).
    pub value: f64,
}

// ------------------------------------------------------------------ errors

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

fn set_error(msg: impl Into<String>) {
    let s = msg.into().replace('\0', " ");
    LAST_ERROR.with(|e| *e.borrow_mut() = CString::new(s).unwrap_or_default());
}

fn clear_error() {
    LAST_ERROR.with(|e| {
        let mut e = e.borrow_mut();
        if !e.as_bytes().is_empty() {
            *e = CString::default();
        }
    });
}

/// Run `f`, turning panics into PE_ERR_PANIC.
pub(crate) fn guard(f: impl FnOnce() -> i32) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(c) => c,
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".into());
            set_error(format!("engine panic: {msg}"));
            PE_ERR_PANIC
        }
    }
}

pub(crate) fn guard_ptr<T>(f: impl FnOnce() -> *mut T) -> *mut T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(p) => p,
        Err(_) => {
            set_error("engine panic");
            ptr::null_mut()
        }
    }
}

/// [crashproof] Run `f`, returning `fallback` if it panics. A panic must never cross an `extern "C"` boundary:
/// since Rust 1.81 that aborts the whole app (mid-set). Every entry point that does more than read a field
/// goes through `guard`, `guard_ptr` or this.
pub(crate) fn guard_val<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => {
            set_error("engine panic");
            fallback
        }
    }
}

fn result(r: Result<(), String>) -> i32 {
    match r {
        Ok(()) => {
            clear_error();
            PE_OK
        }
        Err(e) => {
            set_error(e);
            PE_ERR_ENGINE
        }
    }
}

unsafe fn engine<'a>(h: *const PEEngine) -> Option<&'a Engine> {
    if h.is_null() {
        set_error("null engine handle");
        None
    } else {
        Some(&*(*h).engine)
    }
}

unsafe fn cstr<'a>(p: *const c_char, what: &str) -> Result<&'a str, String> {
    if p.is_null() {
        return Err(format!("{what} is null"));
    }
    CStr::from_ptr(p).to_str().map_err(|_| format!("{what} is not UTF-8"))
}

fn into_c_string(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).map(|c| c.into_raw()).unwrap_or(ptr::null_mut())
}

fn into_bytes(v: Vec<u8>, out_len: *mut usize) -> *mut u8 {
    let b = v.into_boxed_slice();
    if !out_len.is_null() {
        unsafe { *out_len = b.len() };
    }
    if b.is_empty() {
        return ptr::null_mut();
    }
    Box::into_raw(b) as *mut u8
}

// ------------------------------------------------------------------ lifecycle

/// ABI version of this library (PE_ABI_VERSION in the header).
#[no_mangle]
pub extern "C" fn pe_abi_version() -> u32 {
    PE_ABI_VERSION
}

/// Thread-local message for the last failed call on this thread ("" if none). Valid until the
/// next `pe_` call on the same thread.
#[no_mangle]
pub extern "C" fn pe_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// Host time in seconds (same base as `PEFrame.host_time` and `CACurrentMediaTime()`).
#[no_mangle]
pub extern "C" fn pe_host_time() -> f64 {
    host_seconds(host_ticks())
}

/// Start the engine. `cfg` NULL = default output, 128 frames, MIDI autoconnect. Returns NULL on
/// failure (see `pe_last_error`). Blocks until the output is open (normally a few ms).
#[no_mangle]
pub unsafe extern "C" fn pe_create(cfg: *const PEConfig) -> *mut PEEngine {
    let cfg = if cfg.is_null() { None } else { Some(*cfg) };
    guard_ptr(|| {
        let mut oc = match cfg.map(|c| c.output).unwrap_or(0) {
            0 => OutputConfig::default(),
            1 => OutputConfig::null(48000),
            o => {
                set_error(format!("output must be 0 (default) or 1 (null), got {o}"));
                return ptr::null_mut();
            }
        };
        if let Some(c) = cfg {
            if c.sample_rate > 0 {
                oc.sample_rate = Some(c.sample_rate);
            }
            if c.buffer_frames > 0 {
                oc.buffer_frames = Some(c.buffer_frames);
            }
            oc.midi_autoconnect = c.midi_autoconnect;
        }
        match Engine::new(oc) {
            Ok(engine) => {
                clear_error();
                let engine = std::sync::Arc::new(engine);
                let shared = shared::install(&engine); // [zerocopy]
                Box::into_raw(Box::new(PEEngine {
                    shared,
                    rec: perform_engine::record::RecordHub::new(&engine), // [rec]
                    engine,
                    #[cfg(feature = "lighting")]
                    light: Default::default(),
                    #[cfg(feature = "lighting")]
                    light_quick: Default::default(),
                    #[cfg(feature = "lighting")]
                    light_shared: std::sync::Arc::new(lighting::LightRegion::new(Default::default())),
                }))
            }
            Err(e) => {
                set_error(e);
                ptr::null_mut()
            }
        }
    })
}

/// Stop the engine and free it. Must be the last call on `h` (no concurrent calls). NULL is a no-op.
#[no_mangle]
pub unsafe extern "C" fn pe_destroy(h: *mut PEEngine) {
    if !h.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(h))));
    }
}

#[no_mangle]
pub unsafe extern "C" fn pe_sample_rate(h: *const PEEngine) -> u32 {
    engine(h).map(|e| e.sample_rate()).unwrap_or(0)
}

// ------------------------------------------------------------------ commands

/// Decode `path` (UTF-8) into `deck` on a worker thread. `bpm` NaN or ≤ 0 = unknown.
/// `out_gen` (may be NULL) receives the load generation: the load is finished when
/// `PEFrame.decks[deck].load_gen == gen` and its status is ready (2) or error (3).
#[no_mangle]
pub unsafe extern "C" fn pe_load(h: *const PEEngine, deck: i32, path: *const c_char, bpm: f64, out_gen: *mut u64) -> i32 {
    guard(|| pe_load_levelled(h, deck, path, bpm, f64::NAN, f64::NAN, out_gen))
}

/// `pe_load` with the track's measured loudness (LUFS) and true peak (dBTP), NaN = unknown: the deck
/// plays it at the common level (automatic gain, perform/engine/src/limiter.rs).
#[no_mangle]
pub unsafe extern "C" fn pe_load_levelled(h: *const PEEngine, deck: i32, path: *const c_char, bpm: f64,
    lufs: f64,
    true_peak_db: f64, out_gen: *mut u64) -> i32 {
    guard(|| pe_load_levelled_v2(h, deck, path, bpm, lufs, true_peak_db, false, out_gen))
}

#[no_mangle]
pub unsafe extern "C" fn pe_load_levelled_v2(h: *const PEEngine, deck: i32, path: *const c_char, bpm: f64,
    lufs: f64,
    true_peak_db: f64, has_grid: bool, out_gen: *mut u64) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    let path = match cstr(path, "path") {
        Ok(p) => p,
        Err(m) => {
            set_error(m);
            return PE_ERR_ARG;
        }
    };
    if !(0..PE_DECKS as i32).contains(&deck) {
        set_error(format!("deck must be 0..{}, got {deck}", PE_DECKS - 1));
        return PE_ERR_ARG;
    }
    let known = |x: f64| x.is_finite().then_some(x);
    let bpm = if bpm.is_finite() && bpm > 0.0 { Some(bpm) } else { None };
    guard(|| match e.load_levelled_opts(
        deck as u8,
        path,
        bpm,
        perform_engine::limiter::auto_gain_db(known(lufs), known(true_peak_db)),
        perform_engine::limiter::auto_gain_over_db(known(lufs), known(true_peak_db)),
        has_grid,
    ) {
        Ok(gen) => {
            if !out_gen.is_null() {
                *out_gen = gen;
            }
            clear_error();
            PE_OK
        }
        Err(m) => {
            set_error(m);
            PE_ERR_ENGINE
        }
    })
}

/// One command as JSON (DESIGN.md table), e.g. `{"type":"play","deck":0}`. PE_ERR_ARG on bad JSON
/// or values.
#[no_mangle]
pub unsafe extern "C" fn pe_command_json(h: *const PEEngine, json: *const c_char) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    let json = match cstr(json, "json") {
        Ok(j) => j,
        Err(m) => {
            set_error(m);
            return PE_ERR_ARG;
        }
    };
    guard(|| match Command::from_json(json) {
        Ok(c) => result(e.command(c)),
        Err(m) => {
            set_error(m);
            PE_ERR_ARG
        }
    })
}

/// PECommand → engine Command.
pub fn to_command(c: &PECommand) -> Result<Command, String> {
    let deck = c.deck;
    let d = || -> Result<u8, String> {
        if (0..PE_DECKS as i32).contains(&deck) {
            Ok(deck as u8)
        } else {
            Err(format!("deck must be 0..{}, got {deck}", PE_DECKS - 1))
        }
    };
    let on = c.arg != 0;
    let v = c.value;
    use kind::*;
    Ok(match c.kind {
        PLAY => Command::Play { deck: d()? },
        PAUSE => Command::Pause { deck: d()? },
        TOGGLE_PLAY => Command::TogglePlay { deck: d()? },
        CUE => Command::Cue { deck: d()?, down: on },
        SEEK => Command::Seek { deck: d()?, seconds: v },
        JOG => Command::Jog {
            deck: d()?,
            delta: v,
            mode: match c.arg {
                0 => JogMode::Scratch,
                1 => JogMode::Nudge,
                2 => JogMode::Seek,
                m => return Err(format!("jog mode must be 0..2, got {m}")),
            },
        },
        JOG_TOUCH => Command::JogTouch { deck: d()?, down: on },
        PITCH => Command::Pitch { deck: d()?, value: v },
        PITCH_RANGE => Command::PitchRange { deck: d()?, percent: v },
        KEYLOCK => Command::Keylock { deck: d()?, on },
        SYNC => Command::Sync { deck: d()? },
        VOLUME => Command::Volume { deck: d()?, value: v },
        EQ => Command::Eq {
            deck: d()?,
            band: match c.arg {
                0 => EqBand::Low,
                1 => EqBand::Mid,
                2 => EqBand::High,
                b => return Err(format!("eq band must be 0..2, got {b}")),
            },
            value: v,
        },
        FILTER => Command::Filter { deck: d()?, value: v },
        PFL => Command::Pfl { deck: d()?, on },
        CROSSFADER => Command::Crossfader { value: v },
        MASTER_VOLUME => Command::MasterVolume { value: v },
        HEADPHONE_VOLUME => Command::HeadphoneVolume { value: v },
        CUE_MIX => Command::CueMix { value: v },
        HEADPHONE_MODE => Command::HeadphoneMode {
            mode: match c.arg {
                0 => HeadphoneMode::Blend,
                1 => HeadphoneMode::Split,
                m => return Err(format!("headphone mode must be 0 or 1, got {m}")),
            },
        },
        HOTCUE => Command::Hotcue {
            deck: d()?,
            index: if (0..=7).contains(&c.arg) { c.arg as u8 } else { return Err(format!("hotcue index must be 0..7, got {}", c.arg)) },
            action: match c.arg2 {
                0 => HotcueAction::Set,
                1 => HotcueAction::Trigger,
                2 => HotcueAction::Clear,
                3 => HotcueAction::Release,
                a => return Err(format!("hotcue action must be 0..3, got {a}")),
            },
            seconds: if v.is_nan() { None } else { Some(v) },
        },
        LOOP => Command::Loop { deck: d()?, beats: v },
        EJECT => Command::Eject { deck: d()? },
        TRIM => Command::Trim { deck: d()?, db: v, knob: false },
        MASTER_CUE => Command::MasterCue { on },
        k => return Err(format!("unknown command kind {k}")),
    })
}

/// One typed command (no JSON; the hot path for faders, jog and pitch). PE_ERR_ARG on bad values.
#[no_mangle]
pub unsafe extern "C" fn pe_command(h: *const PEEngine, cmd: *const PECommand) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if cmd.is_null() {
        set_error("command is null");
        return PE_ERR_ARG;
    }
    let c = *cmd;
    guard(|| match to_command(&c).and_then(|c| c.validate().map(|_| c)) {
        Ok(c) => result(e.command(c)),
        Err(m) => {
            set_error(m);
            PE_ERR_ARG
        }
    })
}

// ------------------------------------------------------------------ state

/// Fill `out` with the per-frame state. Cheap (a struct copy and two short mutexes), never
/// waits on the audio thread, no allocation. Call it every display frame.
#[no_mangle]
pub unsafe extern "C" fn pe_frame(h: *const PEEngine, out: *mut PEFrame) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if out.is_null() {
        set_error("out is null");
        return PE_ERR_ARG;
    }
    guard(|| {
        *out = to_frame(&e.frame());
        PE_OK
    })
}

pub fn to_frame(f: &Frame) -> PEFrame {
    let s = &f.snap;
    let deck = |i: usize| {
        let d = &s.decks[i];
        PEDeckFrame {
            status: f.status[i] as i32,
            playing: d.playing,
            keylock: d.keylock,
            synced: d.synced,
            pfl: d.pfl,
            scratching: d.scratch,
            loop_active: !d.loop_start.is_nan(),
            master: d.master,
            slip: d.slip,
            quantize: d.quantize,
            key_sync: d.key_sync,
            reverse: d.reverse,
            grid: (d.grid_mode == 1) as u8 | (d.has_dynamic as u8) << 1 | (d.grid_unsure as u8) << 2,
            load_gen: f.load_gen[i],
            position: d.heard,
            duration: d.duration,
            rate: d.rate,
            pitch: d.pitch,
            pitch_range: d.pitch_range,
            bpm: d.bpm,
            effective_bpm: d.bpm * d.rate,
            beat_offset: d.beat_offset,
            cue_point: d.cue_point,
            hotcues: d.hotcues,
            loop_start: d.loop_start,
            loop_end: d.loop_end,
            loop_beats: if d.loop_start.is_nan() { 0.0 } else { d.loop_beats },
            volume: d.volume,
            eq: d.eq,
            filter: d.filter,
            load_ms: f.load_ms[i],
            slip_position: d.slip_position,
            key_shift: d.key_shift,
            gain_db: d.gain_db,
            trim_db: d.trim_db,
            heard_rate: d.heard_rate,
            loop_asked: if d.loop_start.is_nan() { 0.0 } else { d.loop_asked },
            lean_db: d.lean_db,
            level: s.channel_levels[i],
            xf_assign: d.xf_assign,
            clip: s.channel_clip[i],
            rules_bits: d.rules_bits,
            master_blocker: d.master_blocker,
            damaged_s: d.damaged_s,
        }
    };
    PEFrame {
        decks: std::array::from_fn(deck),
        crossfader: s.crossfader,
        master_volume: s.master_volume,
        headphone_volume: s.headphone_volume,
        cue_mix: s.cue_mix,
        master_level: s.master_level,
        cue_level: s.cue_level,
        load: s.load,
        load_max: s.load_max,
        headphone_mode: s.split as i32,
        sample_rate: f.sample_rate,
        time: s.time,
        host_time: if s.host_ticks == 0 { 0.0 } else { host_seconds(s.host_ticks) },
        seq: s.seq,
        master_cue: s.master_cue,
        master_clip: s.master_clip,
        auto_cue: match s.auto_cue {
            perform_engine::command::AutoCueMode::Off => 0,
            perform_engine::command::AutoCueMode::FirstAudio => 1,
            perform_engine::command::AutoCueMode::FirstBeat => 2,
        },
        _pad_mix: [0; 5],
    }
}

/// [zerocopy] The shared frame region (`PEShared`): the audio thread publishes `PEFrame` + `PEFxFrame`
/// into it after every buffer; read fields in place between `pe_seq_begin` / `pe_seq_valid` (header).
/// Valid until `pe_destroy`. NULL for a NULL handle.
#[no_mangle]
pub unsafe extern "C" fn pe_shared(h: *const PEEngine) -> *const shared::Region {
    if h.is_null() {
        return ptr::null();
    }
    std::sync::Arc::as_ptr(&(*h).shared)
}

/// [zerocopy] Name of FX kind `i` (`PEFxUnit.kind`), static; NULL when out of range.
#[no_mangle]
pub extern "C" fn pe_fx_kind_name(i: u32) -> *const c_char {
    guard_val(ptr::null(), || shared::fx_kind_name(i as usize).map(|c| c.as_ptr()).unwrap_or(ptr::null()))
}

/// [zerocopy] Name of colour FX kind `i` (`PEFxFrame.colour_kind`), static; NULL when out of range.
#[no_mangle]
pub extern "C" fn pe_fx_colour_name(i: u32) -> *const c_char {
    guard_val(ptr::null(), || shared::colour_name(i as usize).map(|c| c.as_ptr()).unwrap_or(ptr::null()))
}

/// [build] Name of build flavor `i` (`PEFxFrame.build_kind`), static; NULL when out of range.
#[no_mangle]
pub extern "C" fn pe_fx_build_name(i: u32) -> *const c_char {
    guard_val(ptr::null(), || shared::build_name(i as usize).map(|c| c.as_ptr()).unwrap_or(ptr::null()))
}

/// Full state JSON (DESIGN.md): MIDI log, output device, errors, paths. Free with `pe_string_free`.
/// Heavier than `pe_frame` (allocates, serialises); call it a few times a second at most.
#[no_mangle]
pub unsafe extern "C" fn pe_state_json(h: *const PEEngine) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(e.state_json()))
}

/// [fx] Beat FX units and colour FX as JSON (cheap: from the snapshot). Free with `pe_string_free`.
/// `{"units":[{"kind","beats","ms","depth","on","channel","part","active","needs_stems","bpm",
/// "time_ms","locked"}×3],"colour":{"kind","value":[4],"active":[4]},"beats":[10]}`.
#[no_mangle]
pub unsafe extern "C" fn pe_fx_json(h: *const PEEngine) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&e.fx_state()).unwrap_or_default()))
}

/// Waveform of `deck`: returns 3 bytes per bin (low, mid, high peak), `*out_len` = bins × 3, and
/// `*bins_per_second`. NULL with length 0 when the deck has no track. Free with `pe_bytes_free`.
#[no_mangle]
pub unsafe extern "C" fn pe_waveform(h: *const PEEngine, deck: i32, bins_per_second: *mut u32, out_len: *mut usize) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    let Some(e) = engine(h) else { return ptr::null_mut() };
    if !(0..PE_DECKS as i32).contains(&deck) {
        set_error(format!("deck must be 0..{}, got {deck}", PE_DECKS - 1));
        return ptr::null_mut();
    }
    guard_ptr(|| {
        let w = e.waveform(deck as u8);
        if !bins_per_second.is_null() {
            *bins_per_second = w.bins_per_second;
        }
        into_bytes(w.data, out_len)
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_bytes_free(p: *mut u8, len: usize) {
    if !p.is_null() && len > 0 {
        drop(Box::from_raw(ptr::slice_from_raw_parts_mut(p, len)));
    }
}

#[no_mangle]
pub unsafe extern "C" fn pe_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

// ------------------------------------------------------------------ MIDI

/// [perf] Smallest device buffer (frames) the engine runs at `rate` Hz (128 at 88.2/96 kHz and
/// up, 32 below). Smaller requests are raised to it; the device picker can hide them.
#[no_mangle]
pub extern "C" fn pe_min_buffer_frames(rate: u32) -> u32 {
    guard_val(128, || perform_engine::output::min_buffer_frames(rate))
}

/// Raw MIDI bytes as if from the controller (tests, other transports).
#[no_mangle]
pub unsafe extern "C" fn pe_midi_in(h: *const PEEngine, bytes: *const u8, len: usize) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if len == 0 {
        return PE_OK;
    }
    if bytes.is_null() {
        set_error("bytes is null");
        return PE_ERR_ARG;
    }
    let b = std::slice::from_raw_parts(bytes, len);
    guard(|| {
        e.midi_in(b);
        PE_OK
    })
}

/// [perf] Raw MIDI with the event's host time in seconds (`CACurrentMediaTime()` base, e.g. a
/// CoreMIDI packet's `MIDITimeStamp` converted with the mach timebase): its commands are applied at
/// the matching sample, a constant one buffer later. Non-finite times are taken as "now".
#[no_mangle]
pub unsafe extern "C" fn pe_midi_in_at(h: *const PEEngine, bytes: *const u8, len: usize, host_seconds: f64) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if len == 0 {
        return PE_OK;
    }
    if bytes.is_null() {
        set_error("bytes is null");
        return PE_ERR_ARG;
    }
    let b = std::slice::from_raw_parts(bytes, len);
    guard(|| {
        if host_seconds.is_finite() {
            e.midi_in_at(b, host_seconds);
        } else {
            e.midi_in(b);
        }
        PE_OK
    })
}

/// MIDI input port names, as a JSON array of strings. Free with `pe_string_free`.
#[no_mangle]
pub unsafe extern "C" fn pe_midi_ports_json(h: *const PEEngine) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&e.midi_ports()).unwrap_or_else(|_| "[]".into())))
}

/// Connect to a MIDI port (`name` NULL = first port containing "DJControl"). PE_OK when connected
/// now; otherwise PE_ERR_ENGINE, and the engine keeps reconnecting when the port appears.
#[no_mangle]
pub unsafe extern "C" fn pe_connect_midi(h: *const PEEngine, name: *const c_char) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    let name = if name.is_null() {
        None
    } else {
        match cstr(name, "name") {
            Ok(n) => Some(n),
            Err(m) => {
                set_error(m);
                return PE_ERR_ARG;
            }
        }
    };
    guard(|| result(e.connect_midi(name)))
}

/// An externally owned controller connected/disconnected (only when the app owns the MIDI port).
#[no_mangle]
pub unsafe extern "C" fn pe_midi_external_connected(h: *const PEEngine, connected: bool) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| {
        e.midi_external_connected(connected);
        PE_OK
    })
}

/// LED bytes for an externally owned controller (drains the queue). Free with `pe_bytes_free`.
#[no_mangle]
pub unsafe extern "C" fn pe_take_midi_out(h: *const PEEngine, out_len: *mut usize) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_bytes(e.take_midi_out(), out_len))
}

// ------------------------------------------------------------------ XDJ-AZ controller

/// Optional C string → owned String ("" when NULL).
unsafe fn opt_string(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Track details from Summit's library for `deck` (shown on the XDJ-AZ screens; `key` feeds key
/// sync): strings may be NULL; key = tonic semitone (C = 0) + 12 if minor, -1 unknown; artwork is
/// a baseline JPEG (240x240 is what the jog screens show), NULL/0 for none. Call after pe_load.
#[no_mangle]
pub unsafe extern "C" fn pe_set_track_info(
    h: *const PEEngine,
    deck: i32,
    title: *const c_char,
    artist: *const c_char,
    album: *const c_char,
    key: i32,
    artwork_jpeg: *const u8,
    artwork_len: usize,
) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if !(0..PE_DECKS as i32).contains(&deck) {
        set_error(format!("deck must be 0..{}, got {deck}", PE_DECKS - 1));
        return PE_ERR_ARG;
    }
    let art = if artwork_jpeg.is_null() || artwork_len == 0 {
        Vec::new()
    } else {
        std::slice::from_raw_parts(artwork_jpeg, artwork_len).to_vec()
    };
    let info = perform_engine::TrackInfo {
        title: opt_string(title),
        artist: opt_string(artist),
        album: opt_string(album),
        key: key.clamp(-1, 23) as i8,
        artwork_jpeg: art,
    };
    guard(|| result(e.set_track_info(deck as u8, info)))
}

/// [sync] The static and dynamic grids of the track loaded with `gen` (from `pe_load`), as JSON:
/// `{"static": {"bpm", "first_beat" (s, a downbeat), "beats_per_bar", "markers": [{"time" (s),
/// "bpm", "beat_in_bar", "flags"}], "confidence"}, "dynamic": {…}, "mode": "static"|"dynamic"}`
/// (perform/engine/src/grid.rs). May be called while the load is still decoding.
#[no_mangle]
pub unsafe extern "C" fn pe_set_grids(h: *const PEEngine, deck: i32, gen: u64, json: *const c_char) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if !(0..PE_DECKS as i32).contains(&deck) || json.is_null() {
        set_error(format!("deck must be 0..{} and json non-null, got {deck}", PE_DECKS - 1));
        return PE_ERR_ARG;
    }
    let j = CStr::from_ptr(json).to_string_lossy().into_owned();
    guard(|| result(e.set_grids(deck as u8, gen, &j)))
}

/// [sync] One beat of a deck's selected grid (`pe_grid_beats`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PEBeat {
    /// Seconds of track time.
    pub time: f64,
    /// 1-based place in the bar (1 = downbeat).
    pub beat_in_bar: u8,
    /// In a low-confidence span of the grid.
    pub unsure: bool,
    pub _pad: [u8; 6],
}

/// [sync] Beats of the deck's selected grid (static or dynamic) in [from, to) seconds into `out`
/// (up to `cap`); returns how many (≤ cap), or a negative error. For waveform beat lines.
#[no_mangle]
pub unsafe extern "C" fn pe_grid_beats(h: *const PEEngine, deck: i32, from: f64, to: f64, out: *mut PEBeat, cap: usize) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if !(0..PE_DECKS as i32).contains(&deck) || (out.is_null() && cap > 0) {
        set_error("pe_grid_beats: bad deck or buffer");
        return PE_ERR_ARG;
    }
    guard(|| {
        let beats = e.grid_beats(deck as u8, from, to);
        let n = beats.len().min(cap).min(i32::MAX as usize);
        for (i, (t, b, u)) in beats.into_iter().take(n).enumerate() {
            *out.add(i) = PEBeat { time: t, beat_in_bar: b, unsure: u, _pad: [0; 6] };
        }
        n as i32
    })
}

/// The signal in each deck's channel now, before its fader (sample peak, falling back within a few tens of ms), 0..1+:
/// up to `cap` decks into `out`; returns how many. For a channel meter.
#[no_mangle]
pub unsafe extern "C" fn pe_deck_levels(h: *const PEEngine, out: *mut f32, cap: usize) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if out.is_null() {
        set_error("out is null");
        return PE_ERR_ARG;
    }
    guard(|| {
        let l = e.channel_levels();
        let n = PE_DECKS.min(cap);
        for (i, v) in l.iter().take(n).enumerate() {
            *out.add(i) = *v;
        }
        n as i32
    })
}

/// Controller requests for the app, drained: JSON array of
/// {"type":"load","deck"} | {"type":"next_track","deck"} | {"type":"instant_double","deck"}
/// | {"type":"browse","delta"} | {"type":"browse_press"} | {"type":"back"}. Free with pe_string_free.
#[no_mangle]
pub unsafe extern "C" fn pe_controller_events_json(h: *const PEEngine) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&e.take_controller_events()).unwrap_or_else(|_| "[]".into())))
}

/// Look for an XDJ-AZ and hold its session (on by default when MIDI autoconnect is on), or
/// release it. `auto_audio`: send each deck to the AZ's own channels while it is live.
#[no_mangle]
pub unsafe extern "C" fn pe_xdjaz_enable(h: *const PEEngine, on: bool, auto_audio: bool) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| {
        e.set_xdjaz_auto_audio(auto_audio);
        e.set_xdjaz_enabled(on);
        PE_OK
    })
}

/// Hide BPM values on the XDJ-AZ hardware display (`0x21`, `DataId::BpmText`, and browser).
#[no_mangle]
pub unsafe extern "C" fn pe_xdjaz_set_practice_mode(h: *const PEEngine, on: bool) {
    let Some(e) = engine(h) else { return };
    let _ = guard(|| {
        e.set_xdjaz_practice_mode(on);
        PE_OK
    });
}

/// JSON profile for a hardware control surface (e.g. `"xdjaz"`). Free with `pe_string_free`.
/// Returns NULL for null, invalid UTF-8, or unknown surface names.
#[no_mangle]
pub unsafe extern "C" fn pe_surface_profile_json(name: *const c_char) -> *mut c_char {
    guard_ptr(|| {
        let Ok(name) = cstr(name, "surface") else {
            return ptr::null_mut();
        };
        match name {
            "xdjaz" => into_c_string(r#"{"tempo_ranges_pct":[6,10,16,100]}"#.to_string()),
            _ => ptr::null_mut(),
        }
    })
}

/// {"enabled","connected","live","sessions","error","audio","shift":[..],"vinyl":[..],
/// "pad_mode":[..],"recent":[{"bytes","command","note"}]}: the controller-check view's data.
#[no_mangle]
pub unsafe extern "C" fn pe_xdjaz_state_json(h: *const PEEngine) -> *mut c_char {
    guard_ptr(|| pe_xdjaz_state_json_v2(h, true))
}

#[no_mangle]
pub unsafe extern "C" fn pe_xdjaz_state_json_v2(h: *const PEEngine, include_telemetry: bool) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&e.xdjaz_state_filtered(include_telemetry)).unwrap_or_default()))
}

/// Push browser list, detail metadata, and optional thumbnail JPEG (`<= 65535` bytes) to the
/// XDJ-AZ 10.1" Software Control display.
#[no_mangle]
pub unsafe extern "C" fn pe_xdjaz_set_browser(
    h: *const PEEngine,
    json: *const c_char,
    art_jpeg: *const u8,
    art_len: usize,
) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if json.is_null() {
        set_error("browser json is null");
        return PE_ERR_ARG;
    }
    let raw = opt_string(json);
    guard(|| {
        let mut b: perform_engine::xdjaz_map::AzBrowser = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(err) => {
                set_error(format!("invalid browser json: {err}"));
                return PE_ERR_ARG;
            }
        };
        if !art_jpeg.is_null() && art_len > 0 && art_len <= u16::MAX as usize {
            b.art_jpeg = std::slice::from_raw_parts(art_jpeg, art_len).to_vec();
        }
        e.set_xdjaz_browser(b);
        PE_OK
    })
}

/// Output route: device NULL = system default (headphone mix); otherwise external-mixer mode on
/// the first output device whose name contains `device`, deck d on channels pairs[d], pairs[d]+1
/// (0-based) for d < n (n ≤ 4; decks whose pair doesn't fit the device are left out).
#[no_mangle]
pub unsafe extern "C" fn pe_set_output_route(h: *const PEEngine, device: *const c_char, pairs: *const i32, n: usize) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    let p: Vec<i32> = if pairs.is_null() { Vec::new() } else { std::slice::from_raw_parts(pairs, n.min(PE_DECKS)).to_vec() };
    if !device.is_null() && (p.is_empty() || p.iter().any(|&x| x < 0)) {
        set_error("channel pairs must be >= 0, at least one");
        return PE_ERR_ARG;
    }
    let r = if device.is_null() {
        perform_engine::Route::Default
    } else {
        perform_engine::Route::External { device: opt_string(device), pairs: p.iter().map(|&x| x as usize).collect() }
    };
    guard(|| {
        e.set_output_route(r);
        PE_OK
    })
}

/// [audioout] Output device + layout for the default route. `device` NULL or "" = the system
/// default; else a CoreAudio UID or device name. `master` < 0 = stereo headphone mix on 1–2;
/// else master on channels master, master+1 and phones on phones, phones+1 (0-based).
/// Returns at once: the output thread reopens the stream.
#[no_mangle]
pub unsafe extern "C" fn pe_set_output_pick(h: *const PEEngine, device: *const c_char, master: i32, phones: i32) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    let d = opt_string(device);
    let layout = if master < 0 || phones < 0 {
        perform_engine::OutputLayout::Stereo
    } else {
        perform_engine::OutputLayout::Split { master: master as usize, phones: phones as usize }
    };
    let pick = perform_engine::OutputPick { device: (!d.is_empty()).then_some(d), layout };
    guard(|| {
        e.set_output_pick(pick);
        PE_OK
    })
}

/// [r35] Device buffer in frames; 0 = Summit's default (128). Returns at once: the output thread reopens the
/// stream if that changes it. Pass a saved size to `pe_create` (`PEConfig.buffer_frames`).
#[no_mangle]
pub unsafe extern "C" fn pe_set_output_buffer(h: *const PEEngine, frames: u32) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| {
        e.set_output_buffer(frames);
        PE_OK
    })
}

/// [audioout] As `pe_set_output_pick`, for the next engine `pe_create` makes (its first open is
/// then already on that device).
#[no_mangle]
pub unsafe extern "C" fn pe_set_initial_output_pick(device: *const c_char, master: i32, phones: i32) {
    let d = opt_string(device);
    let layout = if master < 0 || phones < 0 {
        perform_engine::OutputLayout::Stereo
    } else {
        perform_engine::OutputLayout::Split { master: master as usize, phones: phones as usize }
    };
    let _ = guard(|| {
        perform_engine::output::set_initial_pick(perform_engine::OutputPick { device: (!d.is_empty()).then_some(d), layout });
        PE_OK
    });
}

/// [audit] The rate (Hz) the device of `pe_set_initial_output_pick` had when it was last live; 0 = unknown.
/// Call after `pe_set_initial_output_pick`, before `pe_create`: when that device isn't connected, the engine
/// starts at this rate, so plugging it in later needs no second conversion.
#[no_mangle]
pub extern "C" fn pe_set_initial_output_rate(rate: u32) {
    let _ = guard(|| {
        perform_engine::output::set_initial_pick_rate(rate);
        PE_OK
    });
}

/// [audioout] Output devices, read-only (nothing is opened): JSON array of
/// {"uid","name","channels","is_default","controller":{"master","phones"}|null}. Free with pe_string_free.
#[no_mangle]
pub extern "C" fn pe_output_devices_json() -> *mut c_char {
    guard_ptr(|| {
        let v: Vec<serde_json::Value> = perform_engine::list_devices()
            .into_iter()
            .map(|d| {
                let c = perform_engine::known_controller(&d.name).map(|(m, p)| serde_json::json!({"master": m, "phones": p}));
                serde_json::json!({"uid": d.uid, "name": d.name, "channels": d.channels, "is_default": d.is_default, "controller": c})
            })
            .collect();
        into_c_string(serde_json::to_string(&v).unwrap_or_else(|_| "[]".into()))
    })
}

/// Instant double: `deck` takes `from`'s track, position, play state, tempo, cues and loop at once
/// (shared audio, no decode). PE_ERR_ENGINE when `deck` is playing or `from` is empty.
#[no_mangle]
pub unsafe extern "C" fn pe_instant_double(h: *const PEEngine, deck: i32, from: i32) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if !(0..PE_DECKS as i32).contains(&deck) || !(0..PE_DECKS as i32).contains(&from) {
        set_error(format!("decks must be 0..{}, got {deck} and {from}", PE_DECKS - 1));
        return PE_ERR_ARG;
    }
    guard(|| result(e.instant_double(deck as u8, from as u8)))
}

// ------------------------------------------------------------------ [zerocopy] slim status for the 4 Hz poll

/// What the app's 4 Hz status poll reads, and nothing that moves while decks play: output (device, rates, buffer,
/// switches, errors; `load` / `load_max` are 0 here: read them from the frame), MIDI flags (+ the recent log when
/// `recent`), per deck status / error / memory cues / crossfader side. Same keys as `pe_state_json`. Identical bytes while nothing
/// changed, so the app decodes it only on a change. Free with `pe_string_free`.
#[no_mangle]
pub unsafe extern "C" fn pe_status_json(h: *const PEEngine, recent: bool) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(e.slim_status_json(recent).to_string()))
}

/// [zerocopy] Whether `pe_controller_events_json` has anything to return (no allocation, no JSON): poll this at
/// frame rate and drain only when it says so.
#[no_mangle]
pub unsafe extern "C" fn pe_controller_events_pending(h: *const PEEngine) -> bool {
    let Some(e) = engine(h) else { return false };
    guard_val(true, || e.controller_events_pending())
}
