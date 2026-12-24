//! Glue to `summit_core` (feature `core`): conversions between this crate's grid and the
//! database's `Beatgrid`, and the analyzers to register on the core's job queue.
//!
//! ```ignore
//! summit_analysis::core_adapter::register_all(&queue, opts);   // beatgrid (+ structure), key, loudness, waveform
//! summit_analysis::core_adapter::register_all_with_coarse(&queue, opts, tracker);   // the same, beat grids by SBT
//! ```
//!
//! With a [`CoarseTracker`] the beat-grid analyzer runs the Summit Beat Tracker and stores its
//! result as [`sbt_to_core`] maps it (static + dynamic grid, SCHEMA.md); the DSP grid is the
//! fallback.

use std::sync::Arc;

use summit_core::jobs::{Analyzer, Context, Input, Output, SegmentOut, WaveformOut};
use summit_core::library::Cue as CoreCue;
use summit_core::library::{Beatgrid as CoreGrid, KeyResult, StaticGrid as CoreStatic, TempoMarker as CoreMarker, MARKER_ANCHOR, MARKER_UNSURE, MARKER_USER};

use crate::cues::{self, AutoCue, CueKind, CueOptions, ExistingCue};
use crate::sbt::{self, CoarseTracker, SbtResult};
use crate::{sections, AnalysisOptions, BeatGrid, GridSource, PcmView, TempoMarker, ANALYSIS_VERSION, BEATGRID_VERSION};

/// This crate's grid → the database row (source/active are set by `library::put_grid`).
pub fn to_core(g: &BeatGrid) -> CoreGrid {
    let user = g.source == GridSource::User;
    CoreGrid {
        id: 0,
        source: match g.source {
            GridSource::Analyzed => "analyzed",
            GridSource::User => "user",
            GridSource::Imported => "imported",
        }
        .into(),
        imported_from: None,
        analyzer_version: (g.source == GridSource::Analyzed).then_some(ANALYSIS_VERSION as i64),
        is_active: false,
        bpm: g.bpm,
        first_beat_ms: g.first_downbeat * 1000.0,
        beats_per_bar: g.beats_per_bar as i64,
        markers: if g.dynamic {
            g.markers
                .iter()
                .map(|m| CoreMarker {
                    position_ms: m.time * 1000.0,
                    bpm: m.bpm as f32,
                    beat_in_bar: m.beat_in_bar,
                    flags: m.flags | if user { MARKER_USER } else { 0 },
                })
                .collect()
        } else {
            vec![]
        },
        confidence: Some(g.confidence as f64),
        // The DSP analyzer and hand edits have no static grid of their own; SBT results carry one
        // (`sbt_to_core`).
        static_grid: None,
    }
}

/// A database row → this crate's grid (for hand edits: edit, then `to_core` + `put_grid(.., "user", ..)`).
pub fn from_core(c: &CoreGrid, locked: bool) -> BeatGrid {
    let source = match c.source.as_str() {
        "user" => GridSource::User,
        "imported" => GridSource::Imported,
        _ => GridSource::Analyzed,
    };
    // The bar length first: `normalize` moves the first marker back to the first beat ≥ 0 and
    // finds the first downbeat, both in bars of `beats_per_bar`. No merging: the row's markers
    // (per-beat rows of analysed grids, their anchor/unsure flags) stay as stored.
    let mut g = BeatGrid {
        bpm: c.bpm,
        markers: if c.markers.is_empty() {
            vec![TempoMarker { time: c.first_beat_ms / 1000.0, bpm: c.bpm, beat_in_bar: 1, flags: 0 }]
        } else {
            c.markers.iter().map(|m| TempoMarker { time: m.position_ms / 1000.0, bpm: m.bpm as f64, beat_in_bar: m.beat_in_bar, flags: m.flags }).collect()
        },
        dynamic: false,
        first_downbeat: 0.0,
        beats_per_bar: c.beats_per_bar.clamp(1, 16) as u32,
        confidence: 1.0,
        source,
        locked,
    };
    g.normalize_keep_markers();
    g.bpm = c.bpm;
    g.confidence = c.confidence.unwrap_or(1.0) as f32;
    g
}

/// Run `f` on the input's audio (borrowed when the queue decoded it; decoded here otherwise).
fn with_pcm<T>(input: Input<'_>, f: impl FnOnce(PcmView<'_>) -> T) -> Result<T, String> {
    match input {
        Input::Pcm(p) => Ok(f(PcmView { sample_rate: p.sample_rate, channels: p.channels, samples: &p.samples })),
        Input::Path(path) => {
            let p = crate::decode_file(path, None).map_err(|e| e.to_string())?;
            Ok(f(p.view()))
        }
    }
}

// ------------------------------------------------------------------ SBT result → stored grid

/// SBT results with fewer beats than this are not stored (the DSP grid is used instead).
pub const SBT_MIN_BEATS: usize = 8;
/// A dynamic beat counts as "on the static grid" within this (seconds).
pub const STATIC_TOLERANCE_S: f64 = 0.010;
/// A run of beats without a hit of their own is flagged unsure from this length on (the same
/// minimum the tracker's "sparse" confidence sections have).
pub const UNSURE_MIN_RUN: usize = 4;
/// `confidence` of a grid whose class is "unsure" is at most this.
pub const UNSURE_MAX_CONFIDENCE: f64 = 0.3;

/// Per beat: is it on a machine-tight segment's lattice? (`SbtResult::markers` has one tight
/// marker at the start of each such run and one non-tight marker per beat elsewhere.)
fn sbt_tight_beats(r: &SbtResult) -> Vec<bool> {
    let mut j = 0;
    r.beats
        .iter()
        .map(|&t| {
            while j + 1 < r.markers.len() && r.markers[j + 1].time <= t {
                j += 1;
            }
            r.markers.get(j).is_some_and(|m| m.tight && m.time <= t)
        })
        .collect()
}

/// Per beat: no clear hits here. A beat is unsure when it is not on a tight segment and either
/// was bridged (`beat_conf` < 0.5: six or more beats in a row without a hit, an extrapolated end,
/// a repaired slip) or sits in a run of at least [`UNSURE_MIN_RUN`] consecutive beats without a
/// hit of their own (0.5 <= `beat_conf` < 0.9). One to three hitless beats between two hits are
/// not flagged: they are interpolated between sure neighbours. Every flagged beat lies in a
/// `confidence_sections` span of kind "bridged" or "sparse".
fn sbt_unsure_beats(r: &SbtResult, tight: &[bool]) -> Vec<bool> {
    let n = r.beats.len();
    let sparse = |i: usize| !tight[i] && r.beat_conf[i] >= 0.5 && r.beat_conf[i] < 0.9;
    let mut out: Vec<bool> = (0..n).map(|i| !tight[i] && r.beat_conf[i] < 0.5).collect();
    let mut i = 0;
    while i < n {
        if !sparse(i) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && sparse(j) {
            j += 1;
        }
        if j - i >= UNSURE_MIN_RUN {
            out[i..j].iter_mut().for_each(|v| *v = true);
        }
        i = j;
    }
    out
}

/// The constant grid of a non-constant result: the tracker's static lattice (`SbtResult::static`),
/// starting at the lattice beat that is a downbeat nearest the dynamic grid's first downbeat. Which
/// lattice beats are downbeats: the bar phase most of the dynamic downbeats agree on (each votes
/// for its nearest lattice beat when that is within a quarter beat). `confidence` = the share of
/// dynamic beats within [`STATIC_TOLERANCE_S`] of a lattice beat.
fn sbt_static(r: &SbtResult, first_downbeat: f64, bpb: i64) -> Option<CoreStatic> {
    let bpm = r.static_grid.bpm;
    let a = r.static_grid.anchor;
    if !(bpm.is_finite() && bpm > 0.0 && bpm < 1000.0 && a.is_finite()) {
        return None;
    }
    let p = 60.0 / bpm;
    let k_of = |t: f64| ((t - a) / p).round() as i64;
    let on = r.beats.iter().filter(|&&t| (t - (a + k_of(t) as f64 * p)).abs() <= STATIC_TOLERANCE_S).count();
    let mut votes = vec![0usize; bpb as usize];
    for &d in &r.downbeats {
        let k = k_of(d);
        if (d - (a + k as f64 * p)).abs() < 0.25 * p {
            votes[k.rem_euclid(bpb) as usize] += 1;
        }
    }
    let k0 = k_of(first_downbeat);
    let best = (0..bpb as usize).fold(0, |b, i| if votes[i] > votes[b] { i } else { b });
    let phase = if votes[best] > 0 { best as i64 } else { k0.rem_euclid(bpb) };
    // the two lattice downbeats around the dynamic first downbeat; the nearer one, not before 0
    let hi = k0 + (phase - k0).rem_euclid(bpb);
    let lo = hi - bpb;
    let t_of = |k: i64| a + k as f64 * p;
    let mut k = if (t_of(lo) - first_downbeat).abs() < (t_of(hi) - first_downbeat).abs() { lo } else { hi };
    while t_of(k) < -1e-9 {
        k += bpb;
    }
    Some(CoreStatic { bpm, first_beat_ms: t_of(k).max(0.0) * 1000.0, confidence: Some(on as f64 / r.beats.len() as f64) })
}

/// A Summit Beat Tracker result → the database row (SCHEMA.md, "Static and dynamic grids"). None
/// when the result is not usable as a grid: fewer than [`SBT_MIN_BEATS`] beats, beats not strictly
/// increasing, or no valid tempo.
///
/// - **Constant** (class `machine_tight`, one segment, one marker): no markers, `bpm` = the
///   lattice tempo, `first_beat_ms` = the first downbeat, no static columns (the row is static).
/// - **Tempo segments** (class `machine_tight`, several segments): one marker per segment at its
///   first beat with the segment's tempo, flagged [`MARKER_ANCHOR`].
/// - **Otherwise** (`live_drifting`, `unsure`): one marker per beat at the beat's time, with the
///   tempo to the next beat (the last one repeats the previous interval) and the beat's position
///   in its bar; [`MARKER_ANCHOR`] on beats of machine-tight segments, [`MARKER_UNSURE`] on beats
///   without clear hits (see `sbt_unsure_beats`: bridged beats and runs of four or more hitless
///   beats).
///
/// `bpm` = the tracker's representative tempo, `first_beat_ms` = the first downbeat of the dynamic
/// grid, times in milliseconds. `confidence` = the mean of the per-beat confidences (1 for a beat
/// on a tight segment or with a hit of its own, 0.6 for a hitless beat in a short gap, 0.2 for a
/// bridged one), at most [`UNSURE_MAX_CONFIDENCE`] when the class is `unsure`. Every non-constant
/// row also carries the static grid (`sbt_static`).
pub fn sbt_to_core(r: &SbtResult) -> Option<CoreGrid> {
    let n = r.beats.len();
    if n < SBT_MIN_BEATS || r.beat_in_bar.len() != n || r.beat_conf.len() != n {
        return None;
    }
    if !(r.bpm.is_finite() && r.bpm > 0.0 && r.bpm < 1000.0) || !r.beats[0].is_finite() || r.beats.windows(2).any(|w| !(w[1] > w[0] && w[1].is_finite())) {
        return None;
    }
    let bpb = r.beats_per_bar.clamp(1, 16);
    let in_bar = |v: i64| v.clamp(1, bpb) as u8;
    let first_downbeat = r.downbeats.first().copied().unwrap_or(r.beats[0]);
    let machine = r.klass == "machine_tight" && !r.markers.is_empty() && r.markers.iter().all(|m| m.tight && m.bpm.is_finite() && m.bpm > 0.0);
    let constant = machine && r.markers.len() == 1 && r.segments.len() == 1;
    let markers: Vec<CoreMarker> = if constant {
        vec![]
    } else if machine {
        r.markers.iter().map(|m| CoreMarker { position_ms: m.time * 1000.0, bpm: m.bpm as f32, beat_in_bar: in_bar(m.beat_in_bar), flags: MARKER_ANCHOR }).collect()
    } else {
        let tight = sbt_tight_beats(r);
        let unsure = sbt_unsure_beats(r, &tight);
        (0..n)
            .map(|i| {
                let d = if i + 1 < n { r.beats[i + 1] - r.beats[i] } else { r.beats[i] - r.beats[i - 1] };
                CoreMarker {
                    position_ms: r.beats[i] * 1000.0,
                    bpm: (60.0 / d) as f32,
                    beat_in_bar: in_bar(r.beat_in_bar[i]),
                    flags: if tight[i] { MARKER_ANCHOR } else { 0 } | if unsure[i] { MARKER_UNSURE } else { 0 },
                }
            })
            .collect()
    };
    let mut confidence = (r.beat_conf.iter().sum::<f64>() / n as f64).clamp(0.0, 1.0);
    if r.klass == "unsure" {
        confidence = confidence.min(UNSURE_MAX_CONFIDENCE);
    }
    Some(CoreGrid {
        id: 0,
        source: "analyzed".into(),
        imported_from: None,
        analyzer_version: Some(BEATGRID_VERSION as i64),
        is_active: false,
        bpm: r.bpm,
        first_beat_ms: first_downbeat * 1000.0,
        beats_per_bar: bpb,
        markers,
        confidence: Some(confidence),
        static_grid: if constant { None } else { sbt_static(r, first_downbeat, bpb) },
    })
}

/// Why [`sbt_grid`] has no grid.
#[derive(Clone, Debug, PartialEq)]
pub enum SbtSkip {
    /// The job was cancelled.
    Cancelled,
    /// Use the DSP grid; the reason, for the "why" record.
    Fallback(String),
}

/// The Summit Beat Tracker on decoded audio: mono mix at the file's rate → `tracker` →
/// conditioning + fine stage → the database row. `cancelled` is asked between the stages and
/// handed to the tracker, which takes most of the time (the rest is well under a second per track).
pub fn sbt_grid(p: PcmView<'_>, tracker: &dyn CoarseTracker, cancelled: &dyn Fn() -> bool) -> Result<(CoreGrid, SbtResult), SbtSkip> {
    if cancelled() {
        return Err(SbtSkip::Cancelled);
    }
    let mono = crate::dsp::mono(p.samples, p.channels.max(1) as usize);
    let raw = tracker.track_until(&mono, p.sample_rate, cancelled);
    // asked before the error is looked at: a tracker that was called off has not failed
    if cancelled() {
        return Err(SbtSkip::Cancelled);
    }
    let raw = raw.map_err(|e| SbtSkip::Fallback(format!("coarse tracker: {e}")))?;
    if raw.beats.iter().chain(&raw.downbeats).any(|t| !t.is_finite()) || raw.beats.windows(2).any(|w| w[1] <= w[0]) {
        return Err(SbtSkip::Fallback("coarse tracker: beats not finite and increasing".into()));
    }
    let r = sbt::analyze_with_coarse_raw(&mono, p.sample_rate, &raw, &sbt::Params::default());
    if cancelled() {
        return Err(SbtSkip::Cancelled);
    }
    match sbt_to_core(&r) {
        Some(g) => Ok((g, r)),
        None => Err(SbtSkip::Fallback(match &r.reason {
            Some(why) => format!("sbt: {} beats ({why})", r.beats.len()),
            None => format!("sbt: {} beats, no usable grid", r.beats.len()),
        })),
    }
}

/// Kind of the blob the beat-grid analyzer stores next to an SBT (or fallback) grid: JSON
/// `{"path": "sbt" | "dsp", "fallback": reason?, "klass", "reason", "bpm", "beats", "markers",
/// "unsure_markers", "tight_coverage", "coarse_beats", "coarse_fix": {...}, "static": {bpm,
/// first_beat_ms, confidence}, "sections": [{t0, t1, kind, confidence}]}` — the "why" of a grid.
pub const GRID_WHY_BLOB: &str = "beatgrid_why";

fn why_blob(v: serde_json::Value) -> Output {
    Output::Blob { kind: GRID_WHY_BLOB.into(), format: "json".into(), data: v.to_string().into_bytes() }
}

fn sbt_why(g: &CoreGrid, r: &SbtResult) -> Output {
    why_blob(serde_json::json!({
        "path": "sbt",
        "klass": r.klass,
        "reason": r.reason,
        "bpm": g.bpm,
        "beats": r.beats.len(),
        "markers": g.markers.len(),
        "unsure_markers": g.markers.iter().filter(|m| m.flags & MARKER_UNSURE != 0).count(),
        "tight_coverage": r.tight_coverage,
        "coarse_beats": r.coarse_beats,
        "coarse_fix": r.coarse_fix,
        "static": g.static_grid,
        "sections": r.confidence_sections,
        "bar": r.bar_phase.as_ref().map(|b| serde_json::json!({
            "by": b.by, "doubtful": b.doubtful(), "votes": b.votes, "audio": b.audio,
        })),
    }))
}

/// Kind of the blob with the tracker's raw beats. The neural tracker takes nearly all of a grid's analysis time and
/// always answers the same for the same audio: with its beats kept, a later grid fix (a new [`BEATGRID_VERSION`]) only
/// repeats the rest.
pub const RAW_BEATS_BLOB: &str = "beat_raw";
/// Raise when the neural tracker itself changes: kept beats of another version are not used.
pub const RAW_BEATS_VERSION: u32 = 1;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct RawBeats {
    version: u32,
    /// Which audio they are of: [`audio_mark`].
    audio: String,
    beats: Vec<f64>,
    downbeats: Vec<f64>,
}

/// Identifies decoded audio: rate, length and every 499th sample.
fn audio_mark(mono: &[f32], rate: u32) -> String {
    let mut h = 0xcbf29ce484222325u64 ^ mono.len() as u64;
    for x in mono.iter().step_by(499) {
        h = (h ^ x.to_bits() as u64).wrapping_mul(0x100000001b3);
    }
    format!("{rate}-{}-{h:016x}", mono.len())
}

/// The tracker, or what it said about the same audio before.
struct KeptBeats<'a> {
    tracker: &'a dyn CoarseTracker,
    stored: Option<RawBeats>,
    /// Fresh beats to store (none when the stored ones were used).
    fresh: std::sync::Mutex<Option<RawBeats>>,
}

impl CoarseTracker for KeptBeats<'_> {
    fn track(&self, mono: &[f32], sample_rate: u32) -> Result<sbt::Coarse, String> {
        self.track_until(mono, sample_rate, &|| false)
    }
    fn track_until(&self, mono: &[f32], sample_rate: u32, cancelled: &dyn Fn() -> bool) -> Result<sbt::Coarse, String> {
        let audio = audio_mark(mono, sample_rate);
        if let Some(k) = self.stored.as_ref().filter(|k| k.version == RAW_BEATS_VERSION && k.audio == audio) {
            return Ok(sbt::Coarse { beats: k.beats.clone(), downbeats: k.downbeats.clone() });
        }
        let c = self.tracker.track_until(mono, sample_rate, cancelled)?;
        *self.fresh.lock().unwrap() = Some(RawBeats { version: RAW_BEATS_VERSION, audio, beats: c.beats.clone(), downbeats: c.downbeats.clone() });
        Ok(c)
    }
}

/// The beat-grid analyzer (kind "beatgrid"). With a coarse tracker: the Summit Beat Tracker
/// ([`sbt_grid`]), version [`BEATGRID_VERSION`]; the DSP grid when the tracker fails or the result
/// is not usable. Without one: the DSP grid, version [`ANALYSIS_VERSION`], as before.
pub struct GridAnalyzer {
    pub opts: AnalysisOptions,
    pub coarse: Option<Arc<dyn CoarseTracker>>,
}

impl GridAnalyzer {
    fn dsp_grid(&self, p: PcmView<'_>) -> Result<Option<CoreGrid>, String> {
        let opts = AnalysisOptions { kinds: crate::Kinds { grid: true, structure: true, key: false, waveform: false, loudness: false }, ..self.opts.clone() };
        let a = crate::analyze_view(p, &opts).map_err(|e| e.to_string())?;
        // Phrases and sections (with intro/outro) come from the "structure" analyzer, which also places auto cues.
        let _ = a.structure;
        Ok(a.grid.as_ref().map(to_core))
    }
}

impl Analyzer for GridAnalyzer {
    fn kind(&self) -> &str {
        "beatgrid"
    }
    fn version(&self) -> u32 {
        if self.coarse.is_some() {
            BEATGRID_VERSION
        } else {
            ANALYSIS_VERSION
        }
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        with_pcm(input, |p| {
            let mut fallback = None;
            if let Some(tracker) = &self.coarse {
                let stored: Option<Vec<u8>> = cx
                    .db
                    .read(|c| Ok(c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2", (cx.track.id, RAW_BEATS_BLOB), |r| r.get(0)).ok()))
                    .map_err(|e| e.to_string())?;
                let kept = KeptBeats { tracker: tracker.as_ref(), stored: stored.and_then(|d| serde_json::from_slice(&d).ok()), fresh: Default::default() };
                match sbt_grid(p, &kept, &|| cx.cancelled()) {
                    Ok((g, r)) => {
                        let g = crate::lead::settle(&g, &crate::dsp::mono(p.samples, p.channels.max(1) as usize), p.sample_rate).unwrap_or(g);
                        let mut out = vec![sbt_why(&g, &r), Output::Beatgrid(g)];
                        if let Some(raw) = kept.fresh.into_inner().unwrap() {
                            out.push(Output::Blob { kind: RAW_BEATS_BLOB.into(), format: "json".into(), data: serde_json::to_vec(&raw).map_err(|e| e.to_string())? });
                        }
                        return Ok(Output::Many(out));
                    }
                    Err(SbtSkip::Cancelled) => return Err("cancelled".to_string()),
                    Err(SbtSkip::Fallback(why)) => fallback = Some(why),
                }
            }
            let Some(g) = self.dsp_grid(p)? else { return Ok(Output::Nothing) };
            if cx.cancelled() {
                return Err("cancelled".into());
            }
            let mut out = vec![];
            if let Some(why) = fallback {
                out.push(why_blob(serde_json::json!({"path": "dsp", "fallback": why, "bpm": g.bpm, "markers": g.markers.len()})));
            }
            out.push(Output::Beatgrid(g));
            Ok(Output::Many(out))
        })?
    }
}

pub struct KeyAnalyzer;

impl Analyzer for KeyAnalyzer {
    fn kind(&self) -> &str {
        "key"
    }
    fn version(&self) -> u32 {
        crate::key::KEY_VERSION // [shift-match] 2: + tuning estimate
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        Ok(match with_pcm(input, crate::analyze_key)? {
            Some(k) => Output::Key(KeyResult {
                source: "analyzed".into(),
                key: k.camelot.clone(),
                confidence: Some(k.confidence as f64),
                alternatives: Some(serde_json::json!({"runner_up": k.runner_up, "name": k.name, "open_key": k.open_key,
                                                      "tuning_cents": k.tuning_cents})),
                analyzer_version: Some(crate::key::KEY_VERSION as i64),
                is_active: false,
            }),
            None => Output::Nothing,
        })
    }
}

pub struct LoudnessAnalyzer;

impl Analyzer for LoudnessAnalyzer {
    fn kind(&self) -> &str {
        "loudness"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        let l = with_pcm(input, crate::analyze_loudness)?;
        Ok(Output::Loudness { integrated_lufs: l.integrated_lufs, true_peak_db: Some(l.true_peak_db), lra: Some(l.lra) })
    }
}

pub struct WaveformAnalyzer;

impl Analyzer for WaveformAnalyzer {
    fn kind(&self) -> &str {
        "waveform"
    }
    fn version(&self) -> u32 {
        ANALYSIS_VERSION
    }
    fn run(&self, input: Input<'_>, _cx: &Context<'_>) -> Result<Output, String> {
        let (w, dur) = with_pcm(input, |p| (crate::analyze_waveform(p), p.duration()))?;
        let overview_bps = if dur > 0.0 { crate::waveform::OVERVIEW_BINS as f64 / dur } else { 0.0 };
        Ok(Output::Waveforms(vec![
            WaveformOut { resolution: "detail".into(), format: "rgb3band_u8".into(), bins_per_second: w.bins_per_second as f64, data: w.detail },
            WaveformOut { resolution: "overview".into(), format: "rgb3band_u8".into(), bins_per_second: overview_bps, data: w.overview },
        ]))
    }
}

/// Sections (the analysis shared with lighting), 8-bar phrases and auto cues, kind "structure". Runs after
/// "beatgrid" (registered after it) and snaps to the grid the user sees: their own grid if they made one,
/// else Summit's analysed grid (imported grids only carry a BPM), else one computed here.
pub struct StructureAnalyzer {
    pub opts: AnalysisOptions,
    pub cues: CueOptions,
}

/// The `segments` rows and the auto cues for a track, from its decoded audio and grid.
pub fn structure_outputs(p: PcmView<'_>, grid: &BeatGrid, existing: &[ExistingCue], opts: &CueOptions) -> (Vec<SegmentOut>, Vec<AutoCue>) {
    structure_outputs_with(p, grid, existing, opts, &sections::segment::Options::default())
}

/// [segment] [`structure_outputs`] with an explicit section segmenter (`sections_algo`) and vocal spans.
pub fn structure_outputs_with(p: PcmView<'_>, grid: &BeatGrid, existing: &[ExistingCue], opts: &CueOptions, seg: &sections::segment::Options<'_>) -> (Vec<SegmentOut>, Vec<AutoCue>) {
    let (segs, cues, _) = structure_outputs_for(None, p, grid, existing, opts, seg);
    (segs, cues)
}

/// The section analysis of a track on `grid`, with the structure model's frames when they are kept (see
/// [`structure_outputs_for`]): what the stored sections, the cues and the breakdown are all made from.
fn track_sections(file: Option<&std::path::Path>, p: PcmView<'_>, grid: &BeatGrid, seg: &sections::segment::Options<'_>) -> sections::Analysis {
    let dur = p.duration();
    let algo = seg.algo.unwrap_or_else(sections::segment::algo);
    let fetched = if algo.fused() && seg.model.is_none() { Some(crate::sections_ml::fetch(algo, file, p)) } else { None };
    // the deck's bar lines when the analysis runs on a constant grid of its own (a tempo-mapped or 3/4 grid)
    let own_grid = !(grid.beats_per_bar == 4 && sections::grid_is_constant(grid, dur));
    let downbeats: Vec<f64> = if own_grid && algo.fused() { grid.beats(dur).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect() } else { vec![] };
    let seg = sections::segment::Options { model: seg.model.or(fetched.as_ref().and_then(|f| f.as_ref().ok())), bars: seg.bars.or((downbeats.len() >= 8).then_some(&downbeats[..])), ..*seg };
    let mut a = sections::analyse_for_grid_with(p.samples, p.channels.max(1) as usize, p.sample_rate, grid, &seg);
    if let (Some(rep), Some(Err(u))) = (a.fused.as_mut(), &fetched) {
        rep.without_model(u);
    }
    a
}

/// [fuse] [`structure_outputs`] for a file: under "auto" / "model" the structure model's frames are fetched
/// (`sections_ml::fetch`: prepared stems only, unless this thread may separate) and fused in. The third value
/// is the fusion's report (stored as the `sections_why` blob); None for the development segmenters.
pub fn structure_outputs_for(
    file: Option<&std::path::Path>,
    p: PcmView<'_>,
    grid: &BeatGrid,
    existing: &[ExistingCue],
    opts: &CueOptions,
    seg: &sections::segment::Options<'_>,
) -> (Vec<SegmentOut>, Vec<AutoCue>, Option<sections::fuse::Report>) {
    let dur = p.duration();
    let a = track_sections(file, p, grid, seg);
    let ml_report = a.fused.clone();
    let bars = cues::Bars::new(grid, dur, &a);
    let mut segs: Vec<SegmentOut> = vec![];
    let ph = bars.phrases();
    for (i, &b) in ph.iter().enumerate() {
        let end = ph.get(i + 1).map(|&e| bars.time(e)).unwrap_or(dur);
        segs.push(SegmentOut { level: "phrase".into(), start_ms: bars.time(b) * 1000.0, end_ms: end * 1000.0, kind: None, label: None, energy: None, confidence: None });
    }
    // section starts on the grid's bar lines (they already are when the analysis ran on the grid)
    let on_bar = |t: f64| if t <= 0.0 || bars.downbeats.is_empty() { t.max(0.0) } else { bars.time(bars.bar_at(t)) };
    let starts: Vec<f64> = a.sections.iter().enumerate().map(|(i, s)| if i == 0 { 0.0 } else { on_bar(s.start) }).collect();
    for (i, s) in a.sections.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(dur);
        if end <= starts[i] {
            continue;
        }
        // why the section starts on this bar, and how sure (the Grid & Cue editor's "why")
        let b = a.boundaries.iter().find(|b| b.beat == s.start_beat);
        let mut label = match b {
            Some(b) => format!("{} · {} (boundary confidence {:.0}%)", s.reason, b.why, b.confidence * 100.0),
            None => s.reason.clone(),
        };
        // [segment] dsp4: the section's self-check (how well the label fits what was measured)
        if let Some(info) = a.segmenter.as_ref().and_then(|r| r.sections.get(i)) {
            label += &format!(" · self-check {:.0}%: {}", info.confidence * 100.0, info.checks);
        }
        // [fuse] who decided the section and how sure: "decided by the model (84%): v3 verse · dsp4 chorus · model chorus"
        let fused = a.fused.as_ref().and_then(|r| r.sections.get(i));
        if let Some(w) = fused {
            label = format!("decided by {} ({:.0}%) · {} · {}", w.method.label(), w.confidence * 100.0, w.votes, label);
        }
        segs.push(SegmentOut {
            level: "section".into(),
            start_ms: starts[i] * 1000.0,
            end_ms: end * 1000.0,
            kind: Some(s.kind.as_str().into()),
            label: Some(label),
            energy: Some(s.energy as f64),
            confidence: fused.map(|w| w.confidence as f64).or(b.map(|b| b.confidence as f64)),
        });
    }
    let planned = cues::plan(grid, dur, &a, opts);
    // why Drop 1 sits where it is (the editor shows it on the cue and the section): on the label of
    // the section it falls in, unless that section's boundary already says it
    for c in planned.iter().filter(|c| !c.why.is_empty()) {
        let t = c.start * 1000.0;
        if let Some(sg) = segs.iter_mut().filter(|s| s.level == "section").find(|s| s.start_ms - 1.0 <= t && t < s.end_ms) {
            let l = sg.label.get_or_insert_with(String::new);
            if l.contains(&c.why) {
                continue;
            }
            if !l.is_empty() {
                l.push_str(" · ");
            }
            l.push_str(&c.why);
        }
    }
    (segs, cues::merge(planned, existing), ml_report)
}

pub fn to_core_cue(c: &AutoCue) -> CoreCue {
    CoreCue {
        id: 0,
        kind: c.kind.as_str().into(),
        slot: c.slot.map(|s| s as i64),
        start_ms: c.start * 1000.0,
        end_ms: c.end.map(|e| e * 1000.0),
        name: Some(c.name.clone()),
        color: Some(c.color.clone()),
        source: "analyzed".into(),
    }
}

pub fn existing_from_core(cues: &[CoreCue]) -> Vec<ExistingCue> {
    cues.iter()
        .filter(|c| c.source != "analyzed")
        .map(|c| ExistingCue {
            kind: match c.kind.as_str() {
                "load" => CueKind::Load,
                "hot" => CueKind::Hot,
                _ => CueKind::Memory,
            },
            slot: c.slot.map(|s| s as u8),
            start: c.start_ms / 1000.0,
            end: c.end_ms.map(|e| e / 1000.0),
        })
        .collect()
}

impl Analyzer for StructureAnalyzer {
    fn kind(&self) -> &str {
        "structure"
    }
    fn version(&self) -> u32 {
        // [segment] sections made by dsp4 carry another version, so switching `sections_algo` re-queues them
        cues::CUES_VERSION + sections::segment::algo().version_offset()
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let id = cx.track.id;
        let (stored, locked, existing, seg_algo, seg_vocals) = cx
            .db
            .read(|c| {
                let grids = summit_core::library::grids(c, id)?;
                let locked: bool = c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap_or(false);
                // [segment] the `sections_algo` setting ("auto" | "analysis" | "model"; absent = the process-wide choice) and the
                // track's stored vocal spans (the stem detector's when the app made them)
                let algo: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'sections_algo'", [], |r| r.get(0)).ok();
                let vocals: Option<Vec<u8>> = c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2", (id, crate::vocals::VOCALS_KIND), |r| r.get(0)).ok();
                Ok((grids, locked, summit_core::library::cues(c, id)?, algo, vocals))
            })
            .map_err(|e| e.to_string())?;
        let seg_vocals: Option<crate::vocals::Vocals> = seg_vocals.and_then(|d| serde_json::from_slice(&d).ok());
        let seg = sections::segment::Options { algo: seg_algo.as_deref().and_then(sections::segment::Algo::parse), vocals: seg_vocals.as_ref().map(|v| v.spans.as_slice()), ..Default::default() };
        let existing = existing_from_core(&existing);
        let opts = self.cues.clone();
        let grid_opts = self.opts.clone();
        let file = cx.track.path.clone();
        let mut stored = stored;
        let mut settled = None;
        let (segs, auto, ml_report) = with_pcm(input, |p| {
            // A grid stored before the intro's bar line was looked at: now, so that the cues sit on it.
            // (Not a locked one: the user has settled that.)
            if let Some(g) = stored.iter_mut().find(|g| g.source == "analyzed" && !locked) {
                if crate::lead::find(g).is_some() {
                    if let Some(s) = crate::lead::settle(g, &crate::dsp::mono(p.samples, p.channels.max(1) as usize), p.sample_rate) {
                        *g = s.clone();
                        settled = Some(s);
                    }
                }
            }
            let grid = match accents_grid(&stored) {
                Some(g) => Some(from_core(&g, locked)),
                None => crate::analyze_grid(p, &grid_opts),
            };
            grid.map(|g| structure_outputs_for(Some(std::path::Path::new(&file)), p, &g, &existing, &opts, &seg))
        })?
        .ok_or_else(|| "no beatgrid".to_string())?;
        let mut out = settled.map(Output::Beatgrid).into_iter().collect::<Vec<_>>();
        out.extend([Output::Segments(segs), Output::Cues(auto.iter().map(to_core_cue).collect())]);
        // [fuse] who decided each section, whether the model ran (or why not)
        if let Some(r) = ml_report {
            out.push(Output::Blob { kind: crate::sections_ml::WHY_BLOB.into(), format: "json".into(), data: serde_json::to_vec(&r).map_err(|e| e.to_string())? });
        }
        Ok(Output::Many(out))
    }
}

/// Register all of this crate's analyzers on the core's queue (beat grids by the DSP analyzer).
pub fn register_all(q: &summit_core::jobs::Queue, opts: AnalysisOptions) {
    register(q, opts, None);
}

/// [`register_all`] with the Summit Beat Tracker as the beat-grid analyzer: `tracker` is the
/// coarse stage (the neural model, owned by the app). The "beatgrid" analyzer then has version
/// [`BEATGRID_VERSION`], so `Queue::enqueue_outdated` re-queues the grids analysed before.
pub fn register_all_with_coarse(q: &summit_core::jobs::Queue, opts: AnalysisOptions, tracker: Arc<dyn CoarseTracker>) {
    register(q, opts, Some(tracker));
}

fn register(q: &summit_core::jobs::Queue, opts: AnalysisOptions, coarse: Option<Arc<dyn CoarseTracker>>) {
    q.register(Arc::new(GridAnalyzer { opts: opts.clone(), coarse }));
    q.register(Arc::new(StructureAnalyzer { opts: opts.clone(), cues: CueOptions::default() }));
    q.register(Arc::new(KeyAnalyzer));
    q.register(Arc::new(LoudnessAnalyzer));
    q.register(Arc::new(WaveformAnalyzer));
    // [accents] accent markers: only ever run per track (accents.get / analysis.run_now), never queued in bulk
    q.register(Arc::new(AccentsAnalyzer { opts: opts.clone(), stems: None }));
    // [breakdown] the same: only when a track's breakdown is asked for (breakdown.get)
    q.register(Arc::new(BreakdownAnalyzer { opts }));
}

// ------------------------------------------------------------------ [accents] accent markers (perform/ACCENTS.md)

/// A track's prepared stems, decoded (any rate; on the track's timeline).
pub struct AccentStems {
    pub vocals: crate::Pcm,
    pub drums: crate::Pcm,
    pub bass: crate::Pcm,
}

/// Returns the prepared stems of the file at a path, or None when there are none (the analysis then
/// works from the mix alone). Supplied by the app (`perform_ffi` reads the stems cache).
pub type StemsProvider = Arc<dyn Fn(&std::path::Path) -> Option<AccentStems> + Send + Sync>;

/// Accent markers, kind "accents": stored as the `accents` blob (JSON of `accents::Accents`).
/// Never queued in bulk (`analysis.queue_missing` leaves it out): it runs when a track's accents
/// are first asked for ([`accents_get`]) or with `analysis.run_now`.
pub struct AccentsAnalyzer {
    pub opts: AnalysisOptions,
    pub stems: Option<StemsProvider>,
}

/// The grid everything here counts bars on: the one the decks play (`library::played_grid`). None when only a BPM
/// without a beat 1 is known: then the analysis finds the beats itself.
fn accents_grid(stored: &[CoreGrid]) -> Option<CoreGrid> {
    summit_core::library::played_grid(stored).filter(|p| p.why != "no_beat1").map(|p| p.grid)
}

/// Beat times (s), the index of a downbeat, and the grid's description, for `duration` seconds.
fn accents_beats(grid: Option<&BeatGrid>, duration: f64, source: &str) -> (Vec<f64>, usize, crate::accents::GridInfo) {
    match grid {
        Some(g) => {
            let b = g.beats(duration);
            let down = b.iter().position(|x| x.in_bar == 1).unwrap_or(0);
            let info = crate::accents::GridInfo { bpm: g.bpm, first_beat_ms: g.first_downbeat * 1000.0, beats_per_bar: g.beats_per_bar, source: source.into() };
            (b.iter().map(|x| x.time).collect(), down, info)
        }
        None => (vec![], 0, crate::accents::GridInfo { bpm: 0.0, first_beat_ms: 0.0, beats_per_bar: 4, source: "none".into() }),
    }
}

fn section_spans(segs: &[summit_core::library::Segment]) -> Vec<(f64, f64)> {
    let mut v: Vec<(f64, f64)> = segs.iter().filter(|s| s.level == "section").map(|s| (s.start_ms / 1000.0, s.end_ms / 1000.0)).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    v
}

impl Analyzer for AccentsAnalyzer {
    fn kind(&self) -> &str {
        crate::accents::ACCENTS_KIND
    }
    fn version(&self) -> u32 {
        crate::accents::ACCENTS_VERSION
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let id = cx.track.id;
        let (stored, locked, segs) = cx
            .db
            .read(|c| {
                let grids = summit_core::library::grids(c, id)?;
                let locked: bool = c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap_or(false);
                Ok((grids, locked, summit_core::library::segments(c, id)?))
            })
            .map_err(|e| e.to_string())?;
        let pick = accents_grid(&stored).map(|g| from_core(&g, locked));
        let sections = section_spans(&segs);
        let stems = self.stems.as_ref().and_then(|f| f(&cx.track.path));
        let grid_opts = self.opts.clone();
        let acc = with_pcm(input, |p| {
            let (grid, source) = match pick {
                Some(g) => (Some(g), "active"),
                None => (crate::analyze_grid(p, &grid_opts), "estimated"),
            };
            let (beats, downbeat, info) = accents_beats(grid.as_ref(), p.duration(), source);
            crate::accents::analyse(&crate::accents::Input {
                pcm: p,
                beats: &beats,
                downbeat,
                beats_per_bar: info.beats_per_bar,
                sections: &sections,
                stems: stems.as_ref().map(|s| crate::accents::Stems { vocals: s.vocals.view(), drums: s.drums.view(), bass: s.bass.view() }),
                grid: info,
            })
        })?;
        let data = serde_json::to_vec(&acc).map_err(|e| e.to_string())?;
        Ok(Output::Blob { kind: crate::accents::ACCENTS_KIND.into(), format: "json".into(), data })
    }
}

/// Register the accents analyzer with a stems provider (replaces the one `register_all` put there).
pub fn register_accents(q: &summit_core::jobs::Queue, opts: AnalysisOptions, stems: Option<StemsProvider>) {
    q.register(Arc::new(AccentsAnalyzer { opts, stems }));
}

/// `accents.kinds {}` → the taxonomy: `[{kind, label, label_ja, color, implemented, use}]`.
pub fn accents_kinds() -> serde_json::Value {
    serde_json::Value::Array(
        crate::accents::taxonomy()
            .iter()
            .map(|k| serde_json::json!({"kind": k.kind, "label": k.label, "label_ja": k.label_ja, "color": k.color, "implemented": k.implemented, "use": k.light}))
            .collect(),
    )
}

/// `accents.get {id | uid, compute?: bool = true}` → `{"accents": Accents | null, "status": "done" | "computed" |
/// "missing" | "failed", "analyzer_version", "updated_at", "error"?}`.
///
/// Lazy: with `compute` (the default) a track without accents, or with accents from an older analyzer, is
/// analysed now on the calling thread and stored. The beat phase, off-beat flag, beat number and section index
/// are re-derived on every call against the track's current grid and sections.
pub fn accents_get(db: &summit_core::db::Db, queue: &summit_core::jobs::Queue, p: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let id = match p.get("id").and_then(serde_json::Value::as_i64).or_else(|| p.get("track_id").and_then(serde_json::Value::as_i64)) {
        Some(id) => id,
        None => {
            let uid = p.get("uid").and_then(serde_json::Value::as_str).ok_or("id or uid: missing")?.to_string();
            db.read(|c| summit_core::library::track_id_by_uid(c, &uid)).map_err(|e| e.to_string())?.ok_or_else(|| format!("no track {uid}"))?
        }
    };
    let compute = p.get("compute").and_then(serde_json::Value::as_bool).unwrap_or(true);
    type Row = (Vec<u8>, Option<i64>, Option<i64>);
    let read = || -> Result<Option<Row>, String> {
        db.read(|c| {
            let mut st = c.prepare_cached("SELECT data, analyzer_version, updated_at FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2")?;
            let mut rows = st.query((id, crate::accents::ACCENTS_KIND))?;
            Ok(match rows.next()? {
                Some(r) => Some((r.get(0)?, r.get(1)?, r.get(2)?)),
                None => None,
            })
        })
        .map_err(|e| e.to_string())
    };
    let current = |r: &Option<Row>| r.as_ref().is_some_and(|r| r.1 == Some(crate::accents::ACCENTS_VERSION as i64));
    let mut row = read()?;
    let mut status = "done";
    if !current(&row) {
        if !compute {
            return Ok(json!({"accents": null, "status": "missing", "analyzer_version": null, "updated_at": null}));
        }
        queue.run_now(id, &[crate::accents::ACCENTS_KIND.to_string()]).map_err(|e| e.to_string())?;
        row = read()?;
        status = "computed";
        if !current(&row) {
            let err: Option<String> = db
                .read(|c| Ok(c.query_row("SELECT error FROM analysis_state WHERE track_id = ? AND kind = 'accents' AND status = 'failed'", [id], |r| r.get(0)).ok()))
                .map_err(|e| e.to_string())?;
            return Ok(json!({"accents": null, "status": "failed", "analyzer_version": null, "updated_at": null, "error": err.unwrap_or_else(|| "accents were not produced".into())}));
        }
    }
    let (data, version, updated) = row.unwrap();
    let mut acc: crate::accents::Accents = serde_json::from_slice(&data).map_err(|e| format!("accents blob: {e}"))?;
    // re-derive the grid-dependent fields against the grid and sections as they are now
    let (stored, locked, segs) = db
        .read(|c| {
            let grids = summit_core::library::grids(c, id)?;
            let locked: bool = c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap_or(false);
            Ok((grids, locked, summit_core::library::segments(c, id)?))
        })
        .map_err(|e| e.to_string())?;
    if let Some(g) = accents_grid(&stored).map(|g| from_core(&g, locked)) {
        let (beats, downbeat, info) = accents_beats(Some(&g), acc.duration_ms / 1000.0 + 1.0, "active");
        let b = crate::accents::Beats { t: &beats, downbeat, bpb: info.beats_per_bar.max(1) as usize };
        crate::accents::derive(&mut acc.accents, &b, &section_spans(&segs));
        acc.summary = crate::accents::summarise(&acc.accents, b.bpb);
        acc.grid = info;
    }
    Ok(json!({"accents": acc, "status": status, "analyzer_version": version, "updated_at": updated}))
}
// ------------------------------------------------------------------ end [accents]

// ------------------------------------------------------------------ [breakdown] song breakdown (perform/BREAKDOWN.md)

/// The song breakdown, kind "breakdown": the `breakdown` blob (JSON, [`StoredBreakdown`]). Lazy like the accents:
/// never queued in bulk, made when a track's breakdown is first asked for ([`breakdown_get`]).
pub struct BreakdownAnalyzer {
    pub opts: AnalysisOptions,
}

/// The blob: the breakdown and what it was made from.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredBreakdown {
    /// [`breakdown_basis`] of the grid and the sections it was made on.
    basis: String,
    breakdown: crate::breakdown::Breakdown,
}

/// Identifies the grid and the section list a breakdown belongs to: a grid edit or new sections (a re-analysis,
/// the structure model's listen) give another one, and the breakdown is made again when next asked for.
fn breakdown_basis(grid: Option<&CoreGrid>, segs: &[summit_core::library::Segment]) -> String {
    let mut h = 0xcbf29ce484222325u64; // FNV-1a
    let mut eat = |b: &[u8]| b.iter().for_each(|&x| h = (h ^ x as u64).wrapping_mul(0x100000001b3));
    if let Some(g) = grid {
        eat(&g.bpm.to_le_bytes());
        eat(&g.first_beat_ms.to_le_bytes());
        eat(&g.beats_per_bar.to_le_bytes());
        for m in &g.markers {
            eat(&m.position_ms.to_le_bytes());
            eat(&[m.beat_in_bar]);
        }
    }
    let mut v: Vec<_> = segs.iter().filter(|s| s.level == "section").collect();
    v.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    for s in v {
        eat(&s.start_ms.to_le_bytes());
        eat(s.kind.as_deref().unwrap_or("").as_bytes());
    }
    format!("{h:016x}")
}

/// A track's active grid (as [`accents_grid`] picks it), lock flag and stored segments.
fn grid_and_segments(db: &summit_core::db::Db, id: i64) -> Result<(Option<CoreGrid>, bool, Vec<summit_core::library::Segment>), String> {
    db.read(|c| {
        let grids = summit_core::library::grids(c, id)?;
        let locked: bool = c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0)).unwrap_or(false);
        Ok((accents_grid(&grids), locked, summit_core::library::segments(c, id)?))
    })
    .map_err(|e| e.to_string())
}

impl Analyzer for BreakdownAnalyzer {
    fn kind(&self) -> &str {
        crate::breakdown::BREAKDOWN_KIND
    }
    fn version(&self) -> u32 {
        crate::breakdown::BREAKDOWN_VERSION
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let id = cx.track.id;
        let (stored, locked, segs) = grid_and_segments(cx.db, id)?;
        let (algo, vocals): (Option<String>, Option<Vec<u8>>) = cx
            .db
            .read(|c| {
                Ok((
                    c.query_row("SELECT value FROM settings WHERE key = 'sections_algo'", [], |r| r.get(0)).ok(),
                    c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2", (id, crate::vocals::VOCALS_KIND), |r| r.get(0)).ok(),
                ))
            })
            .map_err(|e| e.to_string())?;
        let vocals: Option<crate::vocals::Vocals> = vocals.and_then(|d| serde_json::from_slice(&d).ok());
        let seg = sections::segment::Options { algo: algo.as_deref().and_then(sections::segment::Algo::parse), vocals: vocals.as_ref().map(|v| v.spans.as_slice()), ..Default::default() };
        let basis = breakdown_basis(stored.as_ref(), &segs);
        let b = with_pcm(input, |p| {
            let grid = stored.as_ref().map(|g| from_core(g, locked)).or_else(|| crate::analyze_grid(p, &self.opts))?;
            Some(crate::breakdown::breakdown(&track_sections(Some(&cx.track.path), p, &grid, &seg)))
        })?
        .ok_or("no beatgrid")?;
        let data = serde_json::to_vec(&StoredBreakdown { basis, breakdown: b }).map_err(|e| e.to_string())?;
        Ok(Output::Blob { kind: crate::breakdown::BREAKDOWN_KIND.into(), format: "json".into(), data })
    }
}

/// `breakdown.get {id | uid, compute?: bool = true}` → `{"breakdown": Breakdown | null, "status": "done" |
/// "computed" | "missing" | "failed", "error"?}`. With `compute` a track without a breakdown, or with one made on
/// another grid or other sections, is analysed now on the calling thread (decode + ~0.3 s) and stored.
pub fn breakdown_get(db: &summit_core::db::Db, queue: &summit_core::jobs::Queue, p: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let kind = crate::breakdown::BREAKDOWN_KIND;
    let id = match p.get("id").and_then(serde_json::Value::as_i64) {
        Some(id) => id,
        None => {
            let uid = p.get("uid").and_then(serde_json::Value::as_str).ok_or("id or uid: missing")?.to_string();
            db.read(|c| summit_core::library::track_id_by_uid(c, &uid)).map_err(|e| e.to_string())?.ok_or_else(|| format!("no track {uid}"))?
        }
    };
    let (grid, _, segs) = grid_and_segments(db, id)?;
    let basis = breakdown_basis(grid.as_ref(), &segs);
    let current = || -> Result<Option<crate::breakdown::Breakdown>, String> {
        let row: Option<Vec<u8>> = db
            .read(|c| Ok(c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2 AND analyzer_version = ?3", (id, kind, crate::breakdown::BREAKDOWN_VERSION), |r| r.get(0)).ok()))
            .map_err(|e| e.to_string())?;
        Ok(row.and_then(|d| serde_json::from_slice::<StoredBreakdown>(&d).ok()).filter(|s| s.basis == basis).map(|s| s.breakdown))
    };
    if let Some(b) = current()? {
        return Ok(json!({"breakdown": b, "status": "done"}));
    }
    if !p.get("compute").and_then(serde_json::Value::as_bool).unwrap_or(true) {
        return Ok(json!({"breakdown": null, "status": "missing"}));
    }
    queue.run_now(id, &[kind.to_string()]).map_err(|e| e.to_string())?;
    if let Some(b) = current()? {
        return Ok(json!({"breakdown": b, "status": "computed"}));
    }
    let err: Option<String> = db
        .read(|c| Ok(c.query_row("SELECT error FROM analysis_state WHERE track_id = ?1 AND kind = ?2 AND status = 'failed'", (id, kind), |r| r.get(0)).ok()))
        .map_err(|e| e.to_string())?;
    Ok(json!({"breakdown": null, "status": "failed", "error": err.unwrap_or_else(|| "no breakdown was made".into())}))
}
// ------------------------------------------------------------------ end [breakdown]

/// Apply a hand edit to a stored grid: `edit` gets this crate's grid and returns the edited one,
/// which comes back as a `user` row for `library::put_grid(track, "user", …)`.
pub fn edit_core_grid(stored: &CoreGrid, locked: bool, edit: impl FnOnce(&BeatGrid) -> BeatGrid) -> CoreGrid {
    let mut g = edit(&from_core(stored, locked));
    g.source = GridSource::User;
    to_core(&g)
}


// ------------------------------------------------------------------ grid editor methods (via `sc_call`)

/// Methods this crate answers for the app's grid editor (`perform_ffi` routes them here): pure
/// computations, nothing is saved — the editor saves with `grid.set` and keeps its own undo stack.
///
/// - `grid.edit {grid, op, …}` → `{grid, beats}`: `op` = `shift {seconds}`, `set_bpm {bpm, anchor_s}`,
///   `halve`, `double`, `set_downbeat {at_s}`, `relabel_downbeat {at_s}`, `add_marker {at_s, bpm?}`,
///   `move_marker {index, at_s}`, `remove_marker {index}`, `set_marker_bpm {index, bpm}`, `make_constant`,
///   `none` (just the beats). `grid` is a database row (`grid.list`); the result is a `user` row.
/// - `grid.tap {taps: [seconds]}` → BPM or null.
/// - `cues.plan_info` → the auto-cue roles, names and colours (for the editor's legend).
pub fn handles(method: &str) -> bool {
    matches!(method, "grid.edit" | "grid.tap" | "cues.plan_info")
}

#[derive(serde::Serialize)]
struct BeatOut {
    t: f64,
    b: u8,
}

pub fn call(method: &str, p: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let f = |k: &str| p.get(k).and_then(|v| v.as_f64());
    match method {
        "grid.edit" => {
            let row: CoreGrid = serde_json::from_value(p.get("grid").cloned().unwrap_or_default()).map_err(|e| format!("grid: {e}"))?;
            let duration = f("duration_s").unwrap_or(600.0);
            let g = from_core(&row, false);
            let op = p.get("op").and_then(|v| v.as_str()).unwrap_or("none");
            let idx = p.get("index").and_then(|v| v.as_u64()).map(|i| i as usize);
            let need = |k: &str| f(k).ok_or_else(|| format!("{op}: missing {k}"));
            let e = match op {
                "none" => g.clone(),
                "shift" => crate::grid_shift(&g, need("seconds")?),
                "set_bpm" => crate::grid_set_bpm(&g, need("bpm")?, f("anchor_s").unwrap_or(g.first_downbeat)),
                "halve" => crate::grid_halve(&g),
                "double" => crate::grid_double(&g),
                "set_downbeat" => crate::grid_set_downbeat(&g, need("at_s")?),
                "relabel_downbeat" => crate::grid_relabel_downbeat(&g, need("at_s")?),
                "add_marker" => crate::grid_add_marker(&g, need("at_s")?, f("bpm"), true),
                "move_marker" => crate::grid_move_marker(&g, idx.ok_or("move_marker: index")?, need("at_s")?),
                "remove_marker" => crate::grid_remove_marker(&g, idx.ok_or("remove_marker: index")?),
                "set_marker_bpm" => crate::grid_set_marker_bpm(&g, idx.ok_or("set_marker_bpm: index")?, need("bpm")?),
                "make_constant" => crate::grid_make_constant(&g),
                other => return Err(format!("grid.edit: unknown op {other}")),
            };
            let out = if op == "none" { row.clone() } else { to_core(&BeatGrid { source: GridSource::User, ..e.clone() }) };
            let beats: Vec<BeatOut> = e.beats(duration).iter().map(|b| BeatOut { t: b.time, b: b.in_bar }).collect();
            let markers: Vec<serde_json::Value> = e.markers.iter().map(|m| json!({"t": m.time, "bpm": m.bpm, "beat_in_bar": m.beat_in_bar})).collect();
            Ok(json!({"grid": out, "beats": beats, "markers": markers, "bpm": e.bpm, "first_downbeat_s": e.first_downbeat}))
        }
        "grid.tap" => {
            let taps: Vec<f64> = serde_json::from_value(p.get("taps").cloned().unwrap_or_default()).map_err(|e| format!("taps: {e}"))?;
            Ok(json!(crate::tap_tempo(&taps)))
        }
        "cues.plan_info" => Ok(json!([
            {"role": "mix_in", "slot": 0, "name": "Mix in", "color": cues::GREEN},
            {"role": "phrase", "slot": 1, "name": "Lead-in", "color": cues::PURPLE},
            {"role": "build", "slot": 2, "name": "Build", "color": cues::YELLOW},
            {"role": "drop1", "slot": 3, "name": "Drop 1", "color": cues::RED},
            {"role": "mix_out", "slot": 4, "name": "Mix out", "color": cues::ORANGE},
            {"role": "break", "slot": 5, "name": "Break", "color": cues::BLUE},
            {"role": "drop2", "slot": 6, "name": "Drop 2", "color": cues::RED},
        ])),
        other => Err(format!("unknown method {other}")),
    }
}

/// `call` with JSON text in / out: `{"ok": …}` or `{"error": "…"}` (the `sc_call` envelope).
pub fn call_json(method: &str, params: &str) -> String {
    let p: serde_json::Value = if params.trim().is_empty() { serde_json::json!({}) } else {
        match serde_json::from_str(params) {
            Ok(v) => v,
            Err(e) => return serde_json::json!({"error": format!("params: {e}")}).to_string(),
        }
    };
    match call(method, &p) {
        Ok(v) => serde_json::json!({"ok": v}).to_string(),
        Err(e) => serde_json::json!({"error": e}).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::*;

    #[test]
    fn grid_round_trips_through_the_database_row() {
        let g = BeatGrid { source: GridSource::Analyzed, ..BeatGrid::constant(128.0, 0.31, 3) };
        let c = to_core(&g);
        assert!(c.markers.is_empty());
        assert!((c.first_beat_ms - g.first_downbeat * 1000.0).abs() < 1e-6);
        let back = from_core(&c, false);
        assert!((back.first_downbeat - g.first_downbeat).abs() < 1e-6);
        assert_eq!(back.bpm, 128.0);

        let d = grid_add_marker(&g, 30.0, Some(130.0), true);
        let c = to_core(&d);
        assert_eq!(c.source, "user");
        assert_eq!(c.markers.len(), 2);
        assert!(c.markers.iter().all(|m| m.flags & MARKER_USER != 0));
        let back = from_core(&c, true);
        assert!(back.dynamic && back.locked);
        assert_eq!(back.markers.len(), 2);
        assert!((back.markers[1].bpm - 130.0).abs() < 1e-3);

        let e = edit_core_grid(&to_core(&g), false, |x| grid_shift(x, 0.01));
        assert_eq!(e.source, "user");
        assert!((e.first_beat_ms - (g.first_downbeat + 0.01) * 1000.0).abs() < 1e-6);
    }

    #[test]
    fn marker_flags_are_the_database_bits() {
        assert_eq!((FLAG_USER, FLAG_ANCHOR, FLAG_UNSURE), (MARKER_USER, MARKER_ANCHOR, MARKER_UNSURE));
    }

    /// An analysed per-beat row in 3/4 as `sbt_to_core` writes it: beats every 0.5 s exactly (so
    /// consecutive markers continue each other's tempo), a tight stretch, an unsure stretch.
    fn per_beat_row() -> CoreGrid {
        let markers: Vec<CoreMarker> = (0..48)
            .map(|i| CoreMarker {
                // the row starts on beat 2 of a bar, within one beat of 0
                position_ms: 250.0 + 500.0 * i as f64 + if (30..34).contains(&i) { 0.4 } else { 0.0 },
                bpm: 120.0,
                beat_in_bar: ((i + 1) % 3 + 1) as u8,
                flags: if i < 12 { MARKER_ANCHOR } else if (20..28).contains(&i) { MARKER_UNSURE } else { 0 },
            })
            .collect();
        CoreGrid {
            id: 0,
            source: "analyzed".into(),
            imported_from: None,
            analyzer_version: Some(BEATGRID_VERSION as i64),
            is_active: false,
            bpm: 120.0,
            first_beat_ms: 1250.0,
            beats_per_bar: 3,
            markers,
            confidence: Some(0.8),
            static_grid: None,
        }
    }

    #[test]
    fn per_beat_row_keeps_its_markers_flags_and_bar() {
        let row = per_beat_row();
        let g = from_core(&row, false);
        assert_eq!(g.beats_per_bar, 3);
        assert_eq!(g.source, GridSource::Analyzed);
        // every marker survives where it was (0.4 ms offsets included), with its flags
        assert_eq!(g.markers.len(), row.markers.len());
        for (m, c) in g.markers.iter().zip(&row.markers) {
            assert_eq!((m.time * 1000.0, m.beat_in_bar, m.flags), (c.position_ms, c.beat_in_bar, c.flags));
        }
        // the first downbeat is found in bars of three
        assert!((g.first_downbeat - 1.25).abs() < 1e-9, "{}", g.first_downbeat);
        let beats = g.beats(24.0);
        assert_eq!(beats.len(), 48);
        assert!(beats.iter().enumerate().all(|(i, b)| b.in_bar as usize == (i + 1) % 3 + 1));
        // and the row comes back the same
        let back = to_core(&g);
        assert_eq!(back.markers, row.markers);
        assert_eq!((back.beats_per_bar, back.bpm, back.first_beat_ms), (3, 120.0, 1250.0));
        assert_eq!(back.markers.iter().filter(|m| m.flags & MARKER_UNSURE != 0).count(), 8);
        assert_eq!(back.markers.iter().filter(|m| m.flags & MARKER_ANCHOR != 0).count(), 12);
    }

    #[test]
    fn a_three_four_row_starting_late_moves_back_in_bars_of_three() {
        // constant 3/4 row whose first downbeat is 4 beats in: the first beat ≥ 0 is beat 3
        let row = CoreGrid { markers: vec![], first_beat_ms: 2000.0, ..per_beat_row() };
        let g = from_core(&row, false);
        assert!((g.markers[0].time - 0.0).abs() < 1e-9);
        assert_eq!(g.markers[0].beat_in_bar, 3);
        assert!((g.first_downbeat - 0.5).abs() < 1e-9, "{}", g.first_downbeat);
        assert!((to_core(&g).first_beat_ms - 500.0).abs() < 1e-6);
    }

    #[test]
    fn an_edit_of_a_per_beat_row_merges_only_what_is_redundant() {
        let row = per_beat_row();
        let e = edit_core_grid(&row, false, |x| grid_shift(x, 0.01));
        assert_eq!(e.source, "user");
        assert!(e.markers.iter().all(|m| m.flags & MARKER_USER != 0));
        // the unsure span and the anchored span are still there, and no beat moved by the merge
        let g = from_core(&e, false);
        let beats = g.beats(24.2);
        assert_eq!(beats.len(), 48);
        for (b, c) in beats.iter().zip(&row.markers) {
            assert!((b.time - (c.position_ms / 1000.0 + 0.01)).abs() < 1e-4 + 1e-9, "beat at {} vs {}", b.time, c.position_ms);
            let f = g.markers[g.marker_at(b.time + 1e-6)].flags;
            assert_eq!(f & (MARKER_ANCHOR | MARKER_UNSURE), c.flags, "flags at {}", b.time);
        }
        assert!(e.markers.len() < row.markers.len());
    }
}
