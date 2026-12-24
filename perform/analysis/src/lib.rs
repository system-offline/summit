//! Summit's own track analysis (replaces rekordbox's): BPM and beatgrid (constant or dynamic, with
//! downbeats), key, 3-band waveforms, loudness, and intro/outro/phrase hints. Hand edits of grids
//! are first-class (`grid` module).
//!
//! ```no_run
//! use summit_analysis::{analyze_file, AnalysisOptions};
//! let a = analyze_file("/path/track.mp3".as_ref(), &AnalysisOptions::default()).unwrap();
//! println!("{} BPM, {}", a.grid.unwrap().bpm, a.key.unwrap().camelot);
//! ```
//!
//! Files are opened read-only and only decoded. One 6-minute track takes well under a second on
//! one core (see `examples/eval.rs --bench`); `analyze_batch` runs a whole library on N threads.

mod qos; // [perflib]
pub mod accents; // [accents] accent markers: off-beat stabs, impacts, gaps, … (perform/ACCENTS.md)
pub mod beats;
pub mod breakdown; // what changes on each bar, tension, moments (perform/BREAKDOWN.md)
pub mod cues;
#[cfg(feature = "core")]
pub mod core_adapter;
#[cfg(feature = "core")]
pub mod lead; // the intro's bar line, carried back from the steady part
pub mod decode;
pub mod dsp;
pub mod drops; // Drop 1 scoring for auto cues
pub mod dramaturgy; // [blocks2] section traits + timbre curves for lighting blocks 11–15
pub mod fidelity; // [fidelity] source fidelity: codec, cutoff, true peak (the fidelity ledger)
pub mod events; // [blocks] onset classes, notes, gaps for lighting blocks
pub mod grid;
pub mod key;
pub mod loudness;
pub mod sbt; // Summit Beat Tracker (port of beatlab/algo/sbt.py + coarse_fix.py); the beat-grid analyzer when the app supplies a coarse tracker
pub mod section_eval; // [sectruth] scoring section lists against the labelled anchor set + label-free checks (perform/SECTIONS_EVAL.md); evaluation only
pub mod sections;
pub use sections::segment; // [segment] the dsp4 section segmenter (perform/SECTIONS_EVAL.md)
pub mod sections_ml; // [secml] sections from the music structure model, decoded on the bar lines (perform/ml/SECTIONS_MODELS.md)
pub mod structure;
pub mod waveform;
pub mod vocals; // [vocals] vocal regions on the waveform (perform/VOCALS.md)
#[cfg(feature = "core")]
pub mod vocals_core; // [vocals] the vocals analyzer + vocals.get / vocals.collisions

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};

pub use beats::GridMode;
pub use decode::decode_file;
pub use grid::{
    grid_add_marker, grid_double, grid_halve, grid_make_constant, grid_move_marker, grid_relabel_downbeat,
    grid_remove_marker, grid_set_bpm, grid_set_downbeat, grid_set_locked, grid_set_marker_bpm, grid_shift,
    merge_reanalysis, snap_bpm, tap_tempo, Beat, BeatGrid, GridSource, TempoMarker,
};
pub use key::Key;
pub use loudness::Loudness;
pub use structure::Structure;
pub use waveform::Waveforms;

/// Bumped whenever results change; stored with each analysis so the library can re-run old ones.
/// 2: the gapless decode (summit_codec, 2026-12): AAC and header-less / iTunSMPB MP3 positions moved 12-48 ms.
pub const ANALYSIS_VERSION: u32 = 2;

/// Version of the beat-grid analyzer when it runs the Summit Beat Tracker (a coarse tracker is
/// registered, `core_adapter::register_all_with_coarse`). Higher than the grids stored so far
/// (`ANALYSIS_VERSION`), so `Queue::enqueue_outdated` re-queues them; key, loudness and waveform
/// keep `ANALYSIS_VERSION`. Must stay above `ANALYSIS_VERSION` (3 since that became 2 with the gapless
/// decode), or DSP grids are never re-queued when the tracker's model arrives.
pub const BEATGRID_VERSION: u32 = 3;
const _: () = assert!(BEATGRID_VERSION > ANALYSIS_VERSION);

/// Rate the beat/structure analysis runs at (approximately: an integer decimation of the file rate).
const ANALYSIS_RATE: f64 = 11025.0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalysisError {
    Io(String),
    Decode(String),
    TooShort,
    Cancelled,
}

impl std::fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnalysisError::Io(m) => write!(f, "can't open: {m}"),
            AnalysisError::Decode(m) => write!(f, "can't decode: {m}"),
            AnalysisError::TooShort => write!(f, "too short to analyse"),
            AnalysisError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for AnalysisError {}

/// Decoded audio: interleaved f32, 1 or 2 channels.
#[derive(Clone, Debug, Default)]
pub struct Pcm {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

/// Borrowed decoded audio (what the core's job queue lends).
#[derive(Clone, Copy, Debug)]
pub struct PcmView<'a> {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: &'a [f32],
}

impl PcmView<'_> {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }
}

impl Pcm {
    pub fn view(&self) -> PcmView<'_> {
        PcmView { sample_rate: self.sample_rate, channels: self.channels, samples: &self.samples }
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }
}

/// Which analyses to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kinds {
    pub grid: bool,
    pub key: bool,
    pub waveform: bool,
    pub loudness: bool,
    pub structure: bool,
}

impl Default for Kinds {
    fn default() -> Self {
        Kinds { grid: true, key: true, waveform: true, loudness: true, structure: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalysisOptions {
    /// Allowed tempo range (octave errors fold into it). rekordbox's default is 70–180 here.
    pub bpm_min: f64,
    pub bpm_max: f64,
    pub grid_mode: GridMode,
    pub kinds: Kinds,
    /// Keep intermediate features (`TrackAnalysis::debug`) for the "why" view and tuning.
    pub debug: bool,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        AnalysisOptions { bpm_min: 70.0, bpm_max: 180.0, grid_mode: GridMode::Auto, kinds: Kinds::default(), debug: false }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Timings {
    pub decode_ms: f64,
    pub prepare_ms: f64,
    pub grid_ms: f64,
    pub key_ms: f64,
    pub waveform_ms: f64,
    pub loudness_ms: f64,
    pub total_ms: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Debug {
    pub grid: Option<beats::GridDebug>,
    /// Whole-track pitch profile, 60 semitones from C2.
    pub pitch: Vec<f32>,
    pub chroma: [f32; 12],
    /// Correlation per key: 0..12 major (tonic C..B), 12..24 minor.
    pub key_scores: Vec<f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TrackAnalysis {
    pub version: u32,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub grid: Option<BeatGrid>,
    pub key: Option<Key>,
    pub waveform: Option<Waveforms>,
    pub loudness: Option<Loudness>,
    pub structure: Option<Structure>,
    pub timings: Timings,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub debug: Option<Debug>,
}

/// The analysis behind `summit_core`'s job queue. `summit_core` defines its own trait; this one is
/// what this crate implements, and the core adapts it (one call).
pub trait Analyzer: Send + Sync {
    fn version(&self) -> u32;
    fn analyze_path(&self, path: &Path, opts: &AnalysisOptions, cancel: Option<&AtomicBool>) -> Result<TrackAnalysis, AnalysisError>;
}

/// The default analyzer.
#[derive(Clone, Copy, Debug, Default)]
pub struct SummitAnalyzer;

impl Analyzer for SummitAnalyzer {
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn analyze_path(&self, path: &Path, opts: &AnalysisOptions, cancel: Option<&AtomicBool>) -> Result<TrackAnalysis, AnalysisError> {
        analyze_file_cancellable(path, opts, cancel)
    }
}

pub fn analyze_file(path: &Path, opts: &AnalysisOptions) -> Result<TrackAnalysis, AnalysisError> {
    analyze_file_cancellable(path, opts, None)
}

pub fn analyze_file_cancellable(path: &Path, opts: &AnalysisOptions, cancel: Option<&AtomicBool>) -> Result<TrackAnalysis, AnalysisError> {
    let t0 = Instant::now();
    let pcm = decode_file(path, cancel)?;
    let decode_ms = ms(t0);
    let mut a = analyze_pcm(&pcm, opts)?;
    a.timings.decode_ms = decode_ms;
    a.timings.total_ms += decode_ms;
    Ok(a)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Mono, and the mono decimated to ~11 kHz (beats) and ~5.5 kHz (key).
struct Prepared {
    mono: Vec<f32>,
    beat: Vec<f32>,
    beat_rate: f64,
    key: Vec<f32>,
    key_rate: f64,
}

fn prepare(pcm: PcmView<'_>) -> Prepared {
    let fs = pcm.sample_rate as f64;
    let mono = dsp::mono(pcm.samples, pcm.channels.max(1) as usize);
    let d = (fs / ANALYSIS_RATE).round().max(1.0) as usize;
    let beat = dsp::decimate(&mono, fs, d);
    let beat_rate = fs / d as f64;
    let key = dsp::decimate(&beat, beat_rate, 2);
    Prepared { mono, beat, beat_rate, key, key_rate: beat_rate / 2.0 }
}

/// Analyse decoded audio.
pub fn analyze_pcm(pcm: &Pcm, opts: &AnalysisOptions) -> Result<TrackAnalysis, AnalysisError> {
    analyze_view(pcm.view(), opts)
}

/// Analyse borrowed decoded audio.
pub fn analyze_view(pcm: PcmView<'_>, opts: &AnalysisOptions) -> Result<TrackAnalysis, AnalysisError> {
    let t0 = Instant::now();
    let duration = pcm.duration();
    if pcm.frames() < 1024 || pcm.sample_rate < 8000 {
        return Err(AnalysisError::TooShort);
    }
    let mut out = TrackAnalysis {
        version: ANALYSIS_VERSION,
        duration,
        sample_rate: pcm.sample_rate,
        channels: pcm.channels,
        ..Default::default()
    };
    let mut dbg = Debug::default();
    let k = opts.kinds;
    let t = Instant::now();
    let p = prepare(pcm);
    out.timings.prepare_ms = ms(t);

    if k.grid || k.structure {
        let t = Instant::now();
        let nov = beats::novelty(&p.beat, p.beat_rate);
        if let Some(r) = beats::estimate_grid(&nov, duration, opts.bpm_min, opts.bpm_max, opts.grid_mode) {
            if k.structure {
                out.structure = Some(structure::structure(&nov, &r.grid, duration));
            }
            if opts.debug {
                dbg.grid = Some(r.debug);
            }
            if k.grid {
                out.grid = Some(r.grid);
            }
        }
        out.timings.grid_ms = ms(t);
    }
    if k.key {
        let t = Instant::now();
        let prof = key::pitch_profile(&p.key, p.key_rate);
        out.key = key::key_from_profile(&prof);
        if let Some(k) = out.key.as_mut() {
            k.tuning_cents = key::tuning_cents(&p.key, p.key_rate); // [shift-match]
        }
        if opts.debug {
            dbg.key_scores = key::key_scores(&prof).to_vec();
            dbg.chroma = key::chroma(&prof);
            dbg.pitch = prof;
        }
        out.timings.key_ms = ms(t);
    }
    if k.waveform {
        let t = Instant::now();
        out.waveform = Some(waveform::waveforms(&p.mono, pcm.sample_rate));
        out.timings.waveform_ms = ms(t);
    }
    if k.loudness {
        let t = Instant::now();
        out.loudness = Some(loudness::loudness(pcm.samples, pcm.channels.max(1) as usize, pcm.sample_rate));
        out.timings.loudness_ms = ms(t);
    }
    if opts.debug {
        out.debug = Some(dbg);
    }
    out.timings.total_ms = ms(t0);
    Ok(out)
}

// Per-kind entry points on decoded audio (`pcm.view()` for an owned `Pcm`).

pub fn analyze_grid(pcm: PcmView<'_>, opts: &AnalysisOptions) -> Option<BeatGrid> {
    let p = prepare(pcm);
    let nov = beats::novelty(&p.beat, p.beat_rate);
    beats::estimate_grid(&nov, pcm.duration(), opts.bpm_min, opts.bpm_max, opts.grid_mode).map(|r| r.grid)
}

pub fn analyze_key(pcm: PcmView<'_>) -> Option<Key> {
    let p = prepare(pcm);
    let mut k = key::key_from_profile(&key::pitch_profile(&p.key, p.key_rate))?;
    k.tuning_cents = key::tuning_cents(&p.key, p.key_rate); // [shift-match]
    Some(k)
}

pub fn analyze_waveform(pcm: PcmView<'_>) -> Waveforms {
    waveform::waveforms(&dsp::mono(pcm.samples, pcm.channels.max(1) as usize), pcm.sample_rate)
}

pub fn analyze_loudness(pcm: PcmView<'_>) -> Loudness {
    loudness::loudness(pcm.samples, pcm.channels.max(1) as usize, pcm.sample_rate)
}

/// Analyse many files on `threads` worker threads (0 = all cores). `on_result(index, result)` is
/// called from the workers as each file finishes; `cancel` stops picking up new files.
pub fn analyze_batch<F>(paths: &[PathBuf], opts: &AnalysisOptions, threads: usize, cancel: Option<&AtomicBool>, on_result: F)
where
    F: Fn(usize, Result<TrackAnalysis, AnalysisError>) + Sync,
{
    let threads = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) } else { threads };
    let next = AtomicUsize::new(0);
    let q = qos::current(); // [perflib] workers at the caller's QoS (new threads don't inherit it on macOS)
    std::thread::scope(|s| {
        for _ in 0..threads.min(paths.len().max(1)) {
            s.spawn(|| loop {
                qos::set(q);
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= paths.len() {
                    break;
                }
                on_result(i, analyze_file_cancellable(&paths[i], opts, cancel));
            });
        }
    });
}
