//! Section analysis (phrases, intro/verse/build/drop/break/outro, events) from decoded PCM: the one source
//! for auto cues (`cues`) and the lighting auto-scripter (`perform_lighting::analysis` re-exports this).
//!
//! One pass over the audio (mono, decimated to ~22 kHz, 2048-point STFT, hop 512) gives per-frame
//! band energies, a 24-band log spectrum ("MFCC-lite" timbre), chroma and spectral flux. Everything
//! after that runs at beat resolution:
//!
//! - **grid:** the engine's BPM/offset, refined (±0.2 % tempo, ±40 ms phase, on-beat vs off-beat by
//!   the kick band). Without a usable BPM the tempo is estimated from the onset envelope.
//! - **bars:** the downbeat phase (which of 4 beats starts a bar) from bass onsets, harmonic change
//!   and novelty landing on bar starts.
//! - **novelty:** Foote checkerboard kernels (4 and 8 bars) over a beat-synchronous self-similarity
//!   matrix of chroma + timbre + band energy, plus an energy-step novelty.
//! - **phrases and sections:** boundaries picked on bar starts, favouring the 8-bar phrase grid;
//!   sections labelled intro / groove / build / drop / breakdown / outro from relative energy,
//!   bass presence, trend and position.
//! - **events:** kicks (low-band flux peaks), onsets (broadband flux peaks), risers (sustained
//!   high-band rise into a boundary) and impacts (big broadband jumps).
//!
//! Target: < 2 s for a 6-minute track on one core in release mode (see the timing in LIGHTING.md).

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};

// [segment] the dsp4 segmenter (a child module: it reads this module's frame and beat features)
#[path = "segment/mod.rs"]
pub mod segment;
// [fuse] "auto": the fusion of v3, dsp4 and the structure model (perform/SECTIONS_EVAL.md)
#[path = "fuse.rs"]
pub mod fuse;

/// 3: the phrase grid from sharp per-bar changes, boundaries on the bar of the change, Drop 1.
pub const ANALYSIS_VERSION: u32 = 3;

const FFT: usize = 2048;
const HOP: usize = 512;
const NBANDS: usize = 24;
/// Band edges (Hz) for the three lighting bands.
const LOW_HZ: (f32, f32) = (30.0, 150.0);
const MID_HZ: (f32, f32) = (150.0, 2500.0);
const HIGH_HZ: (f32, f32) = (2500.0, 11000.0);

/// Section labels (stored in `segments.kind`; the lighting Show format uses the same names).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    Intro,
    Verse,
    Chorus,
    Build,
    Drop,
    Break,
    Bridge,
    Outro,
    Other,
}

impl SectionKind {
    /// The `segments.kind` value.
    pub fn as_str(self) -> &'static str {
        match self {
            SectionKind::Intro => "intro",
            SectionKind::Verse => "verse",
            SectionKind::Chorus => "chorus",
            SectionKind::Build => "build",
            SectionKind::Drop => "drop",
            SectionKind::Break => "break",
            SectionKind::Bridge => "bridge",
            SectionKind::Outro => "outro",
            SectionKind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub kind: SectionKind,
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// Beat indices into `Analysis::beats` (end exclusive).
    pub start_beat: usize,
    pub end_beat: usize,
    pub bars: usize,
    /// Mean relative energy 0..1 (loudness), bass presence 0..1, brightness 0..1.
    pub energy: f32,
    pub low: f32,
    pub high: f32,
    /// Energy trend across the section, per 8 bars (relative units, + = rising).
    pub trend: f32,
    /// Why this label (for the UI's "why" view).
    pub reason: String,
    /// Beat indices of phrase cuts inside the section (consecutive same-kind sections merged into
    /// this one): the generator moves the look on there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<usize>,
}

/// Why a section starts where it does (the "why" view and the confidence of the boundary).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Boundary {
    /// Seconds; equals the `start` of the section it opens.
    pub time: f64,
    /// Index into `Analysis::beats` / `Analysis::bars`.
    pub beat: usize,
    pub bar: usize,
    /// 0..1: how clearly the music changes on exactly this bar line (vs the bars around it).
    pub confidence: f32,
    /// Bars the boundary was moved from the smoothed-novelty pick onto the bar where the change
    /// really happens (+ = later).
    pub moved_bars: i32,
    /// On the 8-bar phrase grid.
    pub on_phrase: bool,
    /// This is the track's *Drop 1* (the bar the auto cue D sits on).
    #[serde(default)]
    pub drop1: bool,
    pub why: String,
}

/// The track's first drop as the cue planner sees it (`drops::candidates`' best bar).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Drop1 {
    /// Seconds: a bar line of the analysis' grid, and the start of a section.
    pub time: f64,
    pub beat: usize,
    pub bar: usize,
    /// 0..1 from the score's lead over the next best bar at least 4 bars away.
    pub confidence: f32,
    /// What happened to the section list to make it start here: "" (a boundary was already here),
    /// "moved" (the nearest boundary, within 2 bars, was moved here) or "added".
    pub section: String,
    pub why: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Phrase {
    pub start_bar: usize,
    pub bars: usize,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Riser {
    pub start: f64,
    pub end: f64,
    /// Rise in dB of the high band across the riser.
    pub rise_db: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BeatCurves {
    /// Per beat, 0..1, normalised within the track (5th..98th percentile of the log energy).
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
    pub loudness: Vec<f32>,
    /// Per beat, absolute loudness in dBFS (mean power of the mono mix).
    pub loudness_db: Vec<f32>,
    /// Per beat combined novelty 0..1 (debug / UI).
    pub novelty: Vec<f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Analysis {
    pub track_id: String,
    pub path: String,
    pub duration_ms: f64,
    /// Track time of the first downbeat on the refined grid, ms (= Show `beat_offset_ms`: beat 0).
    pub beat_offset_ms: f64,
    pub beats_per_bar: u32,
    pub version: u32,
    /// Seconds (all times below are seconds of track time unless named `_ms`).
    pub duration: f64,
    pub bpm: f64,
    /// Refined: seconds to the first beat, in [0, 60/bpm).
    pub beat_offset: f64,
    /// True when `bpm` came from the caller (refined); false when estimated here.
    pub bpm_given: bool,
    /// The BPM the caller passed (0 = none), to show what refinement changed.
    #[serde(default)]
    pub bpm_input: f64,
    /// Beat times in seconds (constant grid from `beat_offset`).
    pub beats: Vec<f64>,
    /// Index into `beats` of the first downbeat (0..4).
    pub downbeat_phase: usize,
    /// Bar start times (every 4 beats from the downbeat phase).
    pub bars: Vec<f64>,
    /// Index into `bars` where the 8-bar phrase grid starts (0..8).
    pub phrase_phase: usize,
    pub phrases: Vec<Phrase>,
    pub sections: Vec<Segment>,
    pub curves: BeatCurves,
    pub kicks: Vec<f64>,
    pub onsets: Vec<f64>,
    pub risers: Vec<Riser>,
    pub impacts: Vec<f64>,
    // [blocks] onset classes, melodic onsets and dead stops (`events.rs`, LIGHTING_BLOCKS.md 15/18/20)
    #[serde(default)]
    pub hits: Vec<crate::events::Hit>,
    #[serde(default)]
    pub rolls: Vec<crate::events::Roll>,
    #[serde(default)]
    pub notes: Vec<crate::events::NoteOnset>,
    #[serde(default)]
    pub gaps: Vec<crate::events::Gap>,
    // [/blocks]
    // [blocks2] per-section traits (motif, mode, exposed lead) + timbre curves (`dramaturgy.rs`, LIGHTING_BLOCKS_2.md 11–15)
    #[serde(default)]
    pub traits: Vec<crate::dramaturgy::SectionTraits>,
    #[serde(default)]
    pub timbre: crate::dramaturgy::TimbreCurves,
    // [/blocks2]
    /// One per section start after the first: where it is, how sure, and why there (`Boundary`).
    #[serde(default)]
    pub boundaries: Vec<Boundary>,
    /// *Drop 1* (`drops.rs`): the bar the auto cue D sits on. A section starts exactly there.
    #[serde(default)]
    pub drop1: Option<Drop1>,
    /// [segment] Set when the dsp4 segmenter made `sections`: form, per-section function and self-check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segmenter: Option<segment::Report>,
    /// [fuse] Set when "auto" made `sections`: which method decided each section, how sure, and what ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fused: Option<fuse::Report>,
    /// [songform2] Set when the analysis ran at twice the BPM it was given (a song stored at half tempo, see
    /// [`analyse_with`]): what was heard. `bpm` is then twice `bpm_input`; the caller's grid is not touched.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tempo_note: String,
    /// The backbeat on this analysis' beats (`backbeat`): per beat-of-four, the share of bars with the kick
    /// there and two beats later and the snare on the other two. Not stored.
    #[serde(skip)]
    pub backbeat: [f32; 4],
    /// Wall time this analysis took (ms).
    pub elapsed_ms: f64,
}

impl Analysis {
    pub fn beat_period(&self) -> f64 {
        60.0 / self.bpm
    }

    /// Beat index (fractional) at time `t`.
    pub fn beat_at(&self, t: f64) -> f64 {
        (t - self.beat_offset) / self.beat_period()
    }

    pub fn section_at(&self, t: f64) -> Option<&Segment> {
        self.sections.iter().find(|s| t >= s.start && t < s.end)
    }
}

/// Frame-level features (one per STFT hop).
struct Frames {
    rate: f64, // frames per second
    n: usize,
    low: Vec<f32>,
    mid: Vec<f32>,
    high: Vec<f32>,
    total: Vec<f32>,
    bands: Vec<[f32; NBANDS]>,
    chroma: Vec<[f32; 12]>,
    flux: Vec<f32>,
    low_flux: Vec<f32>,
}

/// Analyse a track (sections, phrases, events).
///
/// `pcm` is interleaved stereo f32 (the engine's decoded buffer), or mono when `channels == 1`
/// via [`analyse_channels`]. `bpm` ≤ 0 / NaN means unknown (estimated here); `beat_offset` is the
/// engine's grid phase in seconds.
pub fn analyse_pcm(pcm: &[f32], sample_rate: u32, bpm: f64, beat_offset: f64) -> Analysis {
    analyse_channels(pcm, 2, sample_rate, bpm, beat_offset)
}

pub fn analyse_channels(pcm: &[f32], channels: usize, sample_rate: u32, bpm: f64, beat_offset: f64) -> Analysis {
    analyse_impl(pcm, channels, sample_rate, bpm, beat_offset, false, &segment::Options::default())
}

/// [segment] [`analyse_channels`] / [`analyse_on_grid`] (`on_grid`) with an explicit segmenter and vocal spans.
///
/// [songform2] **Tempo octave.** A fast song stored at half its tempo (rock at 170 BPM kept as 85) has bars
/// of eight real beats: a four-bar chorus is two bars long, too short for the form rules, and the whole song
/// can come out as one verse. Off the caller's grid (`!on_grid`: the lighting job), when the given BPM is under
/// [`HALF_TEMPO_BELOW`], the analysis found at most one peak section, its beats carry no backbeat, and the
/// beats at twice the tempo do (kick, snare, kick, snare on them: the given beats are the kicks only), the
/// analysis at twice the tempo is used when it finds at least two peaks. Only then: a slow song with a
/// backbeat on its own beats, or with a form found, stays at its tempo. The caller's grid is never changed:
/// `Analysis::bpm` is the tempo the lights run at, `bpm_input` the one given, `tempo_note` says why.
pub fn analyse_with(pcm: &[f32], channels: usize, sample_rate: u32, bpm: f64, beat_offset: f64, on_grid: bool, opts: &segment::Options<'_>) -> Analysis {
    let a = analyse_impl(pcm, channels, sample_rate, bpm, beat_offset, on_grid, opts);
    if on_grid || !half_tempo_suspect(&a) {
        return a;
    }
    let mut b = analyse_impl(pcm, channels, sample_rate, 2.0 * bpm, beat_offset, false, opts);
    if double_time_found(&b) {
        b.tempo_note = format!(
            "stored at half tempo: {:.1} BPM given, the kick and snare alternate at {:.1} BPM (backbeat in {:.0}% of the bars there, none on the given beats); the sections and the lights run at {:.1} BPM, the beat grid is not changed",
            bpm,
            b.bpm,
            100.0 * b.backbeat.iter().cloned().fold(0f32, f32::max),
            b.bpm
        );
        b.bpm_input = bpm;
        b.elapsed_ms += a.elapsed_ms;
        return b;
    }
    a
}

/// A given tempo under this may be a fast song's half tempo.
pub const HALF_TEMPO_BELOW: f64 = 96.0;

/// Whether an analysis looks like a song analysed at half its tempo: a slow given tempo, no form found (at
/// most one peak section), and no backbeat on its beats.
fn half_tempo_suspect(a: &Analysis) -> bool {
    let peaks = a.sections.iter().filter(|s| matches!(s.kind, SectionKind::Chorus | SectionKind::Drop)).count();
    a.bpm_given && a.bpm_input >= 55.0 && a.bpm_input < HALF_TEMPO_BELOW && a.duration >= 60.0 && peaks <= 1 && backbeat_parity(&a.backbeat).is_none()
}

/// Whether the analysis at twice the tempo is the one to use: the backbeat is there and it found a form.
fn double_time_found(b: &Analysis) -> bool {
    double_time_backbeat(&b.backbeat) && b.sections.iter().filter(|s| matches!(s.kind, SectionKind::Chorus | SectionKind::Drop)).count() >= 2
}

/// A backbeat clear enough to trust the doubled tempo: in at least half of the bars, and at most a quarter as
/// often on the other two beats.
fn double_time_backbeat(back: &[f32; 4]) -> bool {
    let (even, odd) = (0.5 * (back[0] + back[2]), 0.5 * (back[1] + back[3]));
    let (hi, lo) = (even.max(odd), even.min(odd));
    hi >= 0.5 && lo <= hi / BACKBEAT_RATIO
}

/// [segment] [`analyse_for_grid`] with an explicit segmenter and vocal spans.
pub fn analyse_for_grid_with(pcm: &[f32], channels: usize, sample_rate: u32, grid: &crate::grid::BeatGrid, opts: &segment::Options<'_>) -> Analysis {
    let duration = (pcm.len() / channels.max(1)) as f64 / sample_rate.max(1) as f64;
    let on_grid = grid.beats_per_bar == 4 && grid_is_constant(grid, duration);
    analyse_impl(pcm, channels, sample_rate, grid.bpm, grid.first_downbeat, on_grid, opts)
}

/// Analyse on a grid the caller trusts (the grid the deck plays): `bpm` and `first_downbeat` are
/// used as they are — no tempo / phase refinement, and bars are counted from `first_downbeat` — so
/// every section starts on one of the deck's bar lines.
pub fn analyse_on_grid(pcm: &[f32], channels: usize, sample_rate: u32, bpm: f64, first_downbeat: f64) -> Analysis {
    analyse_impl(pcm, channels, sample_rate, bpm, first_downbeat, true, &segment::Options::default())
}

/// True when every beat of `grid` is on one constant-tempo lattice from its first downbeat (within
/// 15 ms over `duration` seconds).
pub fn grid_is_constant(grid: &crate::grid::BeatGrid, duration: f64) -> bool {
    if grid.markers.len() <= 1 {
        return true;
    }
    let period = 60.0 / grid.bpm.max(1.0);
    grid.beats(duration).iter().all(|b| {
        let k = ((b.time - grid.first_downbeat) / period).round();
        (b.time - (grid.first_downbeat + k * period)).abs() < 0.015
    })
}

/// The section analysis for a track on `grid` (a grid with a real phase: the user's or an analysed
/// one): on the grid itself ([`analyse_on_grid`]) when it is one constant tempo in 4/4, so every
/// section starts on a bar line the deck shows. A tempo-mapped or 3/4 grid gets the analysis' own
/// constant grid from its BPM and first downbeat ([`analyse_channels`]); callers then move the
/// section starts onto the grid's bars.
pub fn analyse_for_grid(pcm: &[f32], channels: usize, sample_rate: u32, grid: &crate::grid::BeatGrid) -> Analysis {
    let duration = (pcm.len() / channels.max(1)) as f64 / sample_rate.max(1) as f64;
    if grid.beats_per_bar == 4 && grid_is_constant(grid, duration) {
        analyse_on_grid(pcm, channels, sample_rate, grid.bpm, grid.first_downbeat)
    } else {
        analyse_channels(pcm, channels, sample_rate, grid.bpm, grid.first_downbeat)
    }
}

fn analyse_impl(pcm: &[f32], channels: usize, sample_rate: u32, bpm: f64, beat_offset: f64, on_grid: bool, seg_opts: &segment::Options<'_>) -> Analysis {
    let t0 = std::time::Instant::now();
    let channels = channels.max(1);
    let frames_in = pcm.len() / channels;
    let duration = frames_in as f64 / sample_rate.max(1) as f64;
    let (mono, sr) = downmix(pcm, channels, sample_rate);
    let fr = stft_features(&mono, sr);
    let (grid_env, grid_rate) = grid_envelope(&mono, sr);
    drop(mono);

    // ---- grid (on the fine time-domain onset envelope) ----
    let onset_env = onset_envelope(&fr);
    let bpm_given = bpm.is_finite() && bpm > 30.0 && bpm < 400.0;
    let bpm_in = bpm;
    let mut grid_downbeat: Option<usize> = None;
    let (bpm, offset) = if bpm_given && on_grid && beat_offset.is_finite() {
        // the caller's grid as it is: the first beat at or after 0 on its lattice (a downbeat a few
        // ms before 0 — a rekordbox grid moved onto the gapless timeline — stays the first beat)
        let period = 60.0 / bpm;
        let tol = 0.1f64.min(period / 8.0);
        let k = ((beat_offset + tol) / period).floor();
        grid_downbeat = Some((k as i64).rem_euclid(4) as usize);
        (bpm, beat_offset - k * period)
    } else if bpm_given {
        refine_grid(&grid_env.0, &grid_env.1, grid_rate, bpm, beat_offset)
    } else {
        let b = estimate_tempo(&onset_env, fr.rate);
        let b = refine_tempo(&grid_env.0, grid_rate, b);
        let off = best_offset(&grid_env.0, grid_rate, b, None);
        refine_grid(&grid_env.0, &grid_env.1, grid_rate, b, off)
    };
    let period = 60.0 / bpm;
    let mut beats = Vec::new();
    let mut t = offset;
    while t < duration {
        beats.push(t.max(0.0));
        t += period;
    }
    let nb = beats.len();

    // ---- beat-synchronous features ----
    let sync = beat_sync(&fr, &beats, period);
    let curves_raw = &sync;
    let feats = feature_matrix(&sync);
    let nov_s = foote_novelty(&feats, 16);
    let nov_l = foote_novelty(&feats, 32);
    let nov_e = energy_novelty(&sync.loud_db, 16);
    let mut novelty = vec![0f32; nb];
    for i in 0..nb {
        novelty[i] = 0.35 * nov_s[i] + 0.35 * nov_l[i] + 0.3 * nov_e[i];
    }
    normalise_max(&mut novelty);

    // ---- bars ----
    let downbeat_phase = match grid_downbeat {
        Some(p) if nb >= 8 => p,
        _ => downbeat_phase(&sync, &novelty),
    };
    let bar_beats: Vec<usize> = (downbeat_phase..nb).step_by(4).collect();
    let bars: Vec<f64> = bar_beats.iter().map(|&b| beats[b]).collect();

    // ---- phrases & sections ----
    let bar_nov: Vec<f32> = bar_beats
        .iter()
        .map(|&b| {
            // tolerate a boundary landing one beat early/late
            let lo = b.saturating_sub(1);
            let hi = (b + 1).min(nb - 1);
            let m = novelty[lo..=hi].iter().cloned().fold(0f32, f32::max);
            0.7 * novelty[b] + 0.3 * m
        })
        .collect();
    let (low_n, mid_n, high_n, loud_n) = (
        normalise_pct(&curves_raw.low_db),
        normalise_pct(&curves_raw.mid_db),
        normalise_pct(&curves_raw.high_db),
        normalise_pct(&curves_raw.loud_db),
    );
    // what changes on exactly each bar line (not smoothed): places the phrase grid and the boundaries
    let edges = bar_edges(&feats, &low_n, &loud_n, &bar_beats);
    let start_bar = bar_beats.iter().position(|&b| b + 2 >= first_sound(&sync)).unwrap_or(0);
    let phrase_phase = phrase_phase(&bar_nov, &edges, start_bar);
    let picked = pick_boundaries(&bar_nov, phrase_phase, &sync, &bar_beats);
    let picked = refine_boundaries(picked, &edges, phrase_phase);
    let phrases = make_phrases(&bars, phrase_phase, duration);
    let origin = bar_beats.iter().position(|&b| b >= first_sound(&sync)).unwrap_or(0);
    // [segment] dsp4: its own boundaries and labels (the Drop 1 step is shared)
    let seg_algo = seg_opts.algo.unwrap_or_else(segment::algo);
    let seg_t0 = std::time::Instant::now();
    let mut seg_vocals = (Vec::new(), "none", 0.0);
    let seg_engine = if seg_algo != segment::Algo::V3 && bar_beats.len() >= 8 {
        seg_vocals = segment::vocals_for(pcm, channels, sample_rate, seg_opts.vocals);
        Some(segment::Engine::new(&segment::Input { sync: &sync, beats: &beats, bar_beats: &bar_beats, duration, low: &low_n, high: &high_n, loud: &loud_n, vocals: Some(&seg_vocals.0) }))
    } else {
        None
    };
    // One segmenter's sections, boundaries and Drop 1: v3 (`eng` None) or dsp4.
    let run_segmenter = |eng: Option<&segment::Engine>| -> fuse::Candidate {
        let mut picked = match eng {
            Some(eng) => eng.boundaries().into_iter().map(|bar| Picked { bar, moved: 0, filled: false }).collect(),
            None => picked.clone(),
        };
        let label = |picked: &[Picked], keep: Option<usize>| {
            let bounds: Vec<usize> = picked.iter().map(|p| p.bar).collect();
            if let Some(eng) = eng {
                return segment::label(eng, &bounds, keep).sections; // [segment]
            }
            label_sections(&bounds, &bar_beats, &beats, nb, duration, period, &loud_n, &low_n, &high_n, keep.map(|bar| bar_beats[bar]))
        };
        let mut sections = label(&picked, None);
        // Drop 1 (the bar of the auto cue D) and the section list are one thing: a section starts on it.
        let mut drop1: Option<Drop1> = None;
        {
            let cands = crate::drops::candidates_from(&beats, &low_n, &loud_n, &sections, &bars, origin, duration);
            if let Some(best) = cands.first() {
                let d = best.bar;
                let near = picked.iter().enumerate().filter(|(_, p)| p.bar > 0).min_by_key(|(_, p)| p.bar.abs_diff(d)).map(|(i, p)| (i, p.bar));
                let mut how = "";
                match near {
                    Some((_, b)) if b == d => {}
                    Some((i, b)) if b.abs_diff(d) <= 2 => {
                        picked[i].moved += d as i32 - b as i32;
                        picked[i].bar = d;
                        picked[i].filled = false;
                        how = "moved";
                    }
                    _ => {
                        picked.push(Picked { bar: d, moved: 0, filled: false });
                        picked.sort_by_key(|p| p.bar);
                        how = "added";
                    }
                }
                sections = label(&picked, Some(d));
                let runner = cands.iter().find(|r| r.bar.abs_diff(best.bar) >= 4);
                let margin = runner.map_or(3.0, |r| best.score - r.score);
                drop1 = Some(Drop1 {
                    time: bars[d],
                    beat: bar_beats[d],
                    bar: d,
                    confidence: (1.0 - (-margin / 1.5).exp()).clamp(0.0, 1.0),
                    section: how.into(),
                    why: crate::drops::why(best, runner, origin),
                });
            }
        }
        let mut boundary_info = describe_boundaries(&picked, &edges, phrase_phase, &bar_beats, &beats, &sections);
        // [segment] dsp4's own "why" per boundary, and its report
        let mut segmenter = None;
        if let Some(eng) = eng {
            boundary_info = eng.boundary_info(&sections);
            let bounds: Vec<usize> = picked.iter().map(|p| p.bar).collect();
            let l = segment::label(eng, &bounds, drop1.as_ref().map(|d| d.bar));
            let mean_conf = if l.info.is_empty() { 0.0 } else { l.info.iter().map(|i| i.confidence).sum::<f32>() / l.info.len() as f32 };
            segmenter = Some(segment::Report {
                algo: segment::Algo::Dsp4.as_str().into(),
                form: l.form,
                form_score: l.form_score,
                form_why: l.form_why,
                form_features: l.form_features.to_vec(),
                self_check: mean_conf * (0.5 + 0.5 * l.plausibility),
                plausibility: l.plausibility,
                plausibility_why: l.plausibility_why,
                sections: l.info,
                vocal_source: seg_vocals.1.into(),
                vocal_coverage: l.vocal_coverage,
                elapsed_ms: seg_t0.elapsed().as_secs_f64() * 1000.0 - seg_vocals.2,
                vocals_ms: seg_vocals.2,
            });
        }
        // [/segment]
        if let Some(d) = &drop1 {
            if let Some(b) = boundary_info.iter_mut().find(|b| b.bar == d.bar) {
                b.drop1 = true;
                b.why = format!("{} · {}{}", d.why, b.why, match d.section.as_str() {
                    "moved" => "; the section start was moved onto Drop 1",
                    "added" => "; section start added at Drop 1",
                    _ => "",
                });
            }
        }
        fuse::Candidate { sections, boundaries: boundary_info, drop1, segmenter }
    };
    // [fuse] "auto": v3 and dsp4 (and the structure model's frames when the caller has them), fused
    let mut fused: Option<fuse::Report> = None;
    let cand = match (seg_algo, &seg_engine) {
        (algo, Some(eng)) if algo.fused() => {
            let (v3, dsp4) = (run_segmenter(None), run_segmenter(Some(eng)));
            let (c, rep) = fuse::fuse(&fuse::Input {
                beats: &beats,
                bar_beats: &bar_beats,
                bars: &bars,
                duration,
                low: &low_n,
                high: &high_n,
                loud: &loud_n,
                loud_db: &curves_raw.loud_db,
                low_db: &curves_raw.low_db,
                v3: &v3,
                dsp4: &dsp4,
                model: seg_opts.model.filter(|_| seg_algo.wants_model()),
                model_bars: seg_opts.bars,
                force_model: seg_algo == segment::Algo::Model,
                vocals: &seg_vocals.0,
            });
            fused = Some(rep);
            let mut c = c;
            // Drop 1 and the fused section list are one thing, as in each method: the best-scoring bar; when
            // the fused list starts a section a bar or two from it, that section start (the fusion placed it
            // with more evidence than the score has); when it starts none there (a groove and the drop after
            // it voted one peak), the section is split on Drop 1.
            c.drop1 = None;
            let on_phrase = |bar: usize| (bar + 8 - phrase_phase % 8) % 8 == 0;
            for b in c.boundaries.iter_mut() {
                b.on_phrase = on_phrase(b.bar);
            }
            // (a method's own Drop 1 note on a boundary it gave: the fused list has its own)
            for b in c.boundaries.iter_mut() {
                while let Some(x) = b.why.find("Drop 1 at bar") {
                    let end = b.why[x..].find(" · ").map_or(b.why.len(), |e| x + e + " · ".len());
                    b.why.replace_range(x..end, "");
                }
            }
            let bar_of = |beat: usize| bar_beats.partition_point(|&b| b < beat);
            let peak = |k: SectionKind| matches!(k, SectionKind::Drop | SectionKind::Chorus);
            // split the fused section that runs across `bar` there (nothing when a section starts within 2 bars)
            let split = |c: &mut fuse::Candidate, rep: &mut fuse::Report, bar: usize| -> bool {
                let (beat, time) = (bar_beats[bar], bars[bar]);
                if rep.sections.len() != c.sections.len() || c.sections.iter().skip(1).any(|x| bar_of(x.start_beat).abs_diff(bar) <= 2) {
                    return false;
                }
                let Some(i) = c.sections.iter().position(|x| x.start_beat < beat && beat < x.end_beat) else { return false };
                let whole = c.sections[i].clone();
                let part = |kind: SectionKind, sb: usize, eb: usize, reason: String| {
                    let m = |v: &[f32]| v[sb.min(v.len())..eb.min(v.len())].iter().sum::<f32>() / (eb - sb).max(1) as f32;
                    Segment {
                        kind,
                        start: if sb == whole.start_beat { whole.start } else { time },
                        end: if eb == whole.end_beat { whole.end } else { time },
                        start_beat: sb,
                        end_beat: eb,
                        bars: ((eb - sb) as f32 / 4.0).round() as usize,
                        energy: m(&loud_n),
                        low: m(&low_n),
                        high: m(&high_n),
                        trend: whole.trend,
                        reason,
                        cuts: whole.cuts.iter().copied().filter(|&x| x > sb && x < eb).collect(),
                    }
                };
                // the bars before Drop 1: what the analysis (v3) calls them when the fused label was the peak
                // they lead to
                let v3_kind = v3.sections.iter().filter(|x| x.start_beat < beat && x.end_beat > whole.start_beat).max_by_key(|x| x.end_beat.min(beat) - x.start_beat.max(whole.start_beat)).map(|x| x.kind);
                let before_kind = match v3_kind {
                    Some(k) if peak(whole.kind) && !peak(k) && (i == 0 || !matches!(k, SectionKind::Intro | SectionKind::Outro)) => k,
                    _ => whole.kind,
                };
                let before = part(before_kind, whole.start_beat, beat, if before_kind == whole.kind { whole.reason.clone() } else { format!("{}: before Drop 1, where the track's first drop comes in (v3)", before_kind.as_str()) });
                let after = part(whole.kind, beat, whole.end_beat, whole.reason.clone());
                let v3b = v3.boundaries.iter().find(|b| b.bar == bar);
                let why = v3b.map_or_else(|| "section start added at Drop 1".to_string(), |b| {
                    let w = b.why.find("Drop 1 at bar").and_then(|x| b.why[x..].find(" · ").map(|e| &b.why[x + e + " · ".len()..])).unwrap_or(&b.why);
                    format!("{w}; section start added at Drop 1")
                });
                c.boundaries.insert(i, Boundary { time, beat, bar, confidence: v3b.map_or(0.5, |b| b.confidence), moved_bars: 0, on_phrase: on_phrase(bar), drop1: false, why });
                let mut w = rep.sections[i].clone();
                if before_kind != whole.kind {
                    rep.sections[i].kind = before_kind;
                    rep.sections[i].why = before.reason.clone();
                }
                w.start_bar = bar;
                w.why = format!("{} (starts on Drop 1)", w.why);
                rep.sections.insert(i + 1, w);
                c.sections[i] = before;
                c.sections.insert(i + 1, after);
                true
            };
            let mut added = false;
            //             // where an analysis put its Drop 1 inside a fused peak (a groove and the drop after it voted one
            // peak), the fused list starts a section there too
            // (club form: in a song the model's and the analyses' choruses are not split by a drop score)
            if let Some(rep) = fused.as_mut().filter(|r| r.form == segment::Form::Club) {
                for d in [&v3.drop1, &dsp4.drop1].into_iter().flatten() {
                    if c.sections.iter().any(|x| x.start_beat < d.beat && d.beat < x.end_beat && peak(x.kind)) {
                        added |= split(&mut c, rep, d.bar);
                    }
                }
            }
            let cands = crate::drops::candidates_from(&beats, &low_n, &loud_n, &c.sections, &bars, origin, duration);
            if let Some(first) = cands.first() {
                let starts: Vec<usize> = c.sections.iter().skip(1).map(|s| bar_of(s.start_beat)).collect();
                let near = starts.iter().copied().min_by_key(|b| b.abs_diff(first.bar)).filter(|b| b.abs_diff(first.bar) <= 2);
                let mut best = near.and_then(|b| cands.iter().find(|x| x.bar == b)).unwrap_or(first).clone();
                let mut cands = cands.clone();
                if let Some(rep) = fused.as_mut() {
                    if rep.form == segment::Form::Club && split(&mut c, rep, best.bar) {
                        added = true;
                        // scored again with the section start there
                        cands = crate::drops::candidates_from(&beats, &low_n, &loud_n, &c.sections, &bars, origin, duration);
                        if let Some(x) = cands.iter().find(|x| x.bar == best.bar) {
                            best = x.clone();
                        }
                    }
                }
                let runner = cands.iter().find(|r| r.bar.abs_diff(best.bar) >= 4);
                let margin = runner.map_or(3.0, |r| best.score - r.score);
                let d = Drop1 {
                    time: bars[best.bar],
                    beat: bar_beats[best.bar],
                    bar: best.bar,
                    confidence: (1.0 - (-margin / 1.5).exp()).clamp(0.0, 1.0),
                    section: if added && c.boundaries.iter().any(|b| b.bar == best.bar && b.why.ends_with("added at Drop 1")) { "added".into() } else { String::new() },
                    why: crate::drops::why(&best, runner, origin),
                };
                for b in c.boundaries.iter_mut() {
                    b.drop1 = b.bar == d.bar;
                    if b.drop1 {
                        b.why = format!("{} · {}", d.why, b.why);
                    }
                }
                c.drop1 = Some(d);
            }
            c
        }
        (_, eng) => run_segmenter(eng.as_ref()),
    };
    let fuse::Candidate { sections, boundaries: boundary_info, drop1, segmenter } = cand;

    // ---- events ----
    let kicks = peak_times(&fr.low_flux, fr.rate, 0.12, 1.5);
    let onsets = peak_times(&onset_env, fr.rate, 0.08, 1.3);
    let risers = find_risers(&sections, &sync.high_db, &beats, period);
    let impacts = find_impacts(&sync, &beats, &sections);
    // [blocks] onset classes / notes / gaps from the same frames (events.rs)
    let ev = crate::events::detect(
        &crate::events::FrameInput { rate: fr.rate, lag: env_lag(fr.rate), low: &fr.low, mid: &fr.mid, high: &fr.high, total: &fr.total, bands: &fr.bands, chroma: &fr.chroma },
        &beats,
        period,
    );
    // [/blocks]
    // [blocks2] section traits and timbre curves (dramaturgy.rs)
    let (traits, timbre) = crate::dramaturgy::analyse(
        &crate::dramaturgy::TraitInput { rate: fr.rate, bands: &fr.bands, chroma: &fr.chroma, feats: &feats, low: &low_n, loud: &loud_n, beats: &beats, period, kicks: &kicks, onsets: &onsets },
        &sections,
    );
    // [/blocks2]

    let curves = BeatCurves {
        low: low_n,
        mid: mid_n,
        high: high_n,
        loudness: loud_n,
        loudness_db: curves_raw.loud_db.clone(),
        novelty,
    };
    Analysis {
        track_id: String::new(),
        path: String::new(),
        duration_ms: duration * 1000.0,
        beat_offset_ms: beats.get(downbeat_phase).copied().unwrap_or(offset) * 1000.0,
        beats_per_bar: 4,
        version: ANALYSIS_VERSION,
        duration,
        bpm,
        beat_offset: offset,
        bpm_given,
        bpm_input: if bpm_given { bpm_in } else { 0.0 },
        beats,
        downbeat_phase,
        bars,
        phrase_phase,
        phrases,
        sections,
        curves,
        kicks,
        onsets,
        risers,
        impacts,
        hits: ev.hits,
        rolls: ev.rolls,
        notes: ev.notes,
        gaps: ev.gaps,
        traits,
        timbre,
        boundaries: boundary_info,
        drop1,
        segmenter,
        fused,
        tempo_note: String::new(),
        backbeat: backbeat(&sync),
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
    }
}

// ---------------------------------------------------------------- front end

/// Mono mix, decimated by 2 (pair average, then a one-pole smoother) when the rate is ≥ 32 kHz.
fn downmix(pcm: &[f32], ch: usize, sr: u32) -> (Vec<f32>, f32) {
    let n = pcm.len() / ch;
    let dec = if sr >= 32000 { 2 } else { 1 };
    let mut out = Vec::with_capacity(n / dec + 1);
    let inv = 1.0 / (ch * dec) as f32;
    let mut i = 0;
    while i + dec <= n {
        let mut s = 0f32;
        for f in i..i + dec {
            let base = f * ch;
            for c in 0..ch {
                s += pcm[base + c];
            }
        }
        out.push(s * inv);
        i += dec;
    }
    (out, sr as f32 / dec as f32)
}

fn hz_bin(hz: f32, sr: f32) -> usize {
    ((hz / sr * FFT as f32).round() as usize).min(FFT / 2)
}

fn stft_features(x: &[f32], sr: f32) -> Frames {
    let n = if x.len() >= FFT { (x.len() - FFT) / HOP + 1 } else { 0 };
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(FFT);
    let window: Vec<f32> = (0..FFT)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT as f32).cos())
        .collect();
    let nbin = FFT / 2 + 1;
    let (l0, l1) = (hz_bin(LOW_HZ.0, sr), hz_bin(LOW_HZ.1, sr));
    let (m0, m1) = (l1, hz_bin(MID_HZ.1, sr));
    let (h0, h1) = (m1, hz_bin(HIGH_HZ.1, sr));
    // 24 log-spaced bands 40 Hz .. 10 kHz.
    let mut band_of = vec![usize::MAX; nbin];
    {
        let (f0, f1) = (40f32.ln(), 10000f32.ln());
        for (k, b) in band_of.iter_mut().enumerate() {
            let hz = k as f32 * sr / FFT as f32;
            if hz >= 40.0 && hz < 10000.0 {
                *b = (((hz.ln() - f0) / (f1 - f0)) * NBANDS as f32).floor().min(NBANDS as f32 - 1.0) as usize;
            }
        }
    }
    // Chroma: bins 65 Hz .. 4 kHz → pitch class.
    let mut pc_of = vec![usize::MAX; nbin];
    for (k, p) in pc_of.iter_mut().enumerate() {
        let hz = k as f32 * sr / FFT as f32;
        if (65.0..4000.0).contains(&hz) {
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            *p = (midi.round() as i64).rem_euclid(12) as usize;
        }
    }
    let mut fr = Frames {
        rate: sr as f64 / HOP as f64,
        n,
        low: Vec::with_capacity(n),
        mid: Vec::with_capacity(n),
        high: Vec::with_capacity(n),
        total: Vec::with_capacity(n),
        bands: Vec::with_capacity(n),
        chroma: Vec::with_capacity(n),
        flux: Vec::with_capacity(n),
        low_flux: Vec::with_capacity(n),
    };
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let mut prev_log = vec![0f32; nbin];
    let mut cur_log = vec![0f32; nbin];
    let norm = 1.0 / (FFT as f32 * FFT as f32 / 4.0);
    for f in 0..n {
        let s = &x[f * HOP..f * HOP + FFT];
        for i in 0..FFT {
            buf[i] = s[i] * window[i];
        }
        let _ = fft.process_with_scratch(&mut buf, &mut spec, &mut scratch);
        let (mut lo, mut mi, mut hi, mut tot) = (0f32, 0f32, 0f32, 0f32);
        let mut bands = [0f32; NBANDS];
        let mut chroma = [0f32; 12];
        let (mut flux, mut lflux) = (0f32, 0f32);
        for k in 1..nbin {
            let c = spec[k];
            let p = (c.re * c.re + c.im * c.im) * norm;
            tot += p;
            if k >= l0 && k < l1 {
                lo += p;
            } else if k >= m0 && k < m1 {
                mi += p;
            } else if k >= h0 && k < h1 {
                hi += p;
            }
            let b = band_of[k];
            if b != usize::MAX {
                bands[b] += p;
            }
            let pc = pc_of[k];
            let mag = p.sqrt();
            if pc != usize::MAX {
                chroma[pc] += mag;
            }
            // log-compressed magnitude flux
            let lg = (1.0 + 1000.0 * mag).ln();
            cur_log[k] = lg;
            let d = lg - prev_log[k];
            if d > 0.0 {
                flux += d;
                if k < l1 {
                    lflux += d;
                }
            }
        }
        std::mem::swap(&mut prev_log, &mut cur_log);
        fr.low.push(lo);
        fr.mid.push(mi);
        fr.high.push(hi);
        fr.total.push(tot);
        fr.bands.push(bands);
        fr.chroma.push(chroma);
        fr.flux.push(if f == 0 { 0.0 } else { flux });
        fr.low_flux.push(if f == 0 { 0.0 } else { lflux });
    }
    fr
}

const GRID_HOP: usize = 128;

/// Fine onset envelope for the beat grid (hop 128 at the decimated rate, ~5.8 ms): rise of the
/// log energy, low band (2 × one-pole at 150 Hz) weighted ×2 plus broadband. Returns
/// ((combined, low-only), envelope rate).
fn grid_envelope(x: &[f32], sr: f32) -> ((Vec<f32>, Vec<f32>), f64) {
    let nh = x.len() / GRID_HOP;
    let a = 1.0 - (-2.0 * std::f32::consts::PI * 150.0 / sr).exp();
    let (mut l1, mut l2) = (0f32, 0f32);
    let mut low_e = vec![0f32; nh];
    let mut all_e = vec![0f32; nh];
    for h in 0..nh {
        let (mut el, mut ea) = (0f32, 0f32);
        for &m in &x[h * GRID_HOP..(h + 1) * GRID_HOP] {
            l1 += a * (m - l1);
            l2 += a * (l1 - l2);
            el += l2 * l2;
            ea += m * m;
        }
        low_e[h] = el;
        all_e[h] = ea;
    }
    let mut env = vec![0f32; nh];
    let mut low = vec![0f32; nh];
    // Log-ratio onsets are loudness-free; weight them by loudness (relative to the track's loud
    // parts, over ~0.75 s) so quiet intros full of off-beat hats don't outvote the kicks.
    let ref_e = {
        let mut v: Vec<f32> = all_e.iter().step_by(16).cloned().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() * 9 / 10).cloned().unwrap_or(1.0).max(1e-9)
    };
    let w = 128usize;
    let mut pre = vec![0f64; nh + 1];
    for h in 0..nh {
        pre[h + 1] = pre[h] + all_e[h] as f64;
    }
    for h in 1..nh {
        let dl = ((low_e[h] + 1e-7) / (low_e[h - 1] + 1e-7)).ln().max(0.0);
        let da = ((all_e[h] + 1e-7) / (all_e[h - 1] + 1e-7)).ln().max(0.0);
        let a0 = h.saturating_sub(w / 2);
        let a1 = (h + w / 2).min(nh);
        let loud = ((pre[a1] - pre[a0]) / (a1 - a0) as f64) as f32 / ref_e;
        let lw = loud.min(1.0).sqrt();
        env[h] = (2.0 * dl + da) * lw;
        low[h] = dl * lw;
    }
    // light smoothing so a tooth one hop off still scores
    let sm = |v: &[f32]| -> Vec<f32> {
        (0..v.len())
            .map(|h| {
                let a = if h > 0 { v[h - 1] } else { 0.0 };
                let c = if h + 1 < v.len() { v[h + 1] } else { 0.0 };
                0.25 * a + 0.5 * v[h] + 0.25 * c
            })
            .collect()
    };
    let mut env = sm(&env);
    let mut low = sm(&low);
    normalise_max(&mut env);
    normalise_max(&mut low);
    ((env, low), sr as f64 / GRID_HOP as f64)
}

/// Broadband onset envelope: flux minus a local mean, half-wave rectified, normalised.
fn onset_envelope(fr: &Frames) -> Vec<f32> {
    let n = fr.n;
    let mut env = vec![0f32; n];
    let w = 8usize;
    let mut acc = 0f32;
    let mut cnt = 0usize;
    // running mean over [i-w, i+w]
    for i in 0..n.min(w) {
        acc += fr.flux[i];
        cnt += 1;
    }
    for i in 0..n {
        if i + w < n {
            acc += fr.flux[i + w];
            cnt += 1;
        }
        if i > w {
            acc -= fr.flux[i - w - 1];
            cnt -= 1;
        }
        env[i] = (fr.flux[i] - acc / cnt as f32).max(0.0);
    }
    normalise_max(&mut env);
    env
}

fn interp(v: &[f32], x: f64) -> f32 {
    if x < 0.0 {
        return 0.0;
    }
    let i = x as usize;
    if i + 1 >= v.len() {
        return 0.0;
    }
    let f = (x - i as f64) as f32;
    v[i] * (1.0 - f) + v[i + 1] * f
}

/// Flux at frame i responds to an attack at about `i / rate + ENV_LAG` seconds (measured on clicks:
/// the attack enters the 93 ms Hann window before its centre).
fn env_lag(rate: f64) -> f64 {
    let frames_per_hop = (FFT / HOP) as f64;
    // STFT-rate envelopes lead by ~0.65 of the window; the fine grid envelope (4× the rate) by
    // about one hop.
    if rate > 2.0 * 22050.0 / HOP as f64 {
        GRID_LAG
    } else {
        0.646 * frames_per_hop / rate
    }
}

/// Lag of the fine grid envelope (measured on clicks; see tests).
const GRID_LAG: f64 = 0.0;

fn comb(env: &[f32], rate: f64, bpm: f64, offset: f64) -> f32 {
    let step = 60.0 / bpm * rate;
    let mut x = (offset - env_lag(rate)) * rate;
    while x < 0.0 {
        x += step;
    }
    let mut s = 0f32;
    let mut k = 0;
    while (x as usize) + 1 < env.len() {
        s += interp(env, x);
        x += step;
        k += 1;
    }
    if k == 0 {
        0.0
    } else {
        s / k as f32
    }
}

fn best_offset(env: &[f32], rate: f64, bpm: f64, around: Option<(f64, f64)>) -> f64 {
    let period = 60.0 / bpm;
    let (lo, hi, step) = match around {
        Some((c, w)) => (c - w, c + w, 0.002),
        None => (0.0, period, 0.004),
    };
    let mut best = (lo, f32::MIN);
    let mut o = lo;
    while o <= hi {
        let s = comb(env, rate, bpm, o.rem_euclid(period));
        if s > best.1 {
            best = (o, s);
        }
        o += step;
    }
    best.0.rem_euclid(period)
}

/// Refine tempo (±0.2 %) and phase (±40 ms); pick on-beat vs off-beat by the kick band.
fn refine_grid(env: &[f32], low_flux: &[f32], rate: f64, bpm: f64, offset: f64) -> (f64, f64) {
    let period = 60.0 / bpm;
    let offset = offset.rem_euclid(period);
    let given = bpm;
    let bpm = refine_tempo(env, rate, bpm);
    // The caller's phase was measured with the caller's tempo: after a tempo correction it is
    // smeared, so only the whole-track search counts then.
    let local = best_offset(env, rate, bpm, Some((offset, 0.04)));
    let global = best_offset(env, rate, bpm, None);
    let global = best_offset(env, rate, bpm, Some((global, 0.006)));
    // Keep the caller's phase unless it is clearly worse than the best phase on the comb.
    let tempo_kept = (bpm / given - 1.0).abs() < 1e-4;
    let pick = if tempo_kept && comb(env, rate, bpm, local) >= 0.85 * comb(env, rate, bpm, global) { local } else { global };
    let (mut b, o) = (bpm, pick);
    let _ = low_flux;
    if !(b.is_finite() && b > 0.0) {
        b = bpm;
    }
    (b, o.rem_euclid(60.0 / b))
}

/// Correct a slightly wrong BPM (Summit's are often 0.1–0.5 % off, which drifts 1–2 beats over a
/// track). The whole-track comb is very tempo-sensitive (a wrong tempo smears it), so search
/// ±0.6 % directly, coarse to fine, with the best phase per tempo; then prefer a round BPM
/// (integer or .5) when it fits as well.
fn refine_tempo(env: &[f32], rate: f64, bpm: f64) -> f64 {
    let dur = env.len() as f64 / rate;
    if dur < 60.0 {
        return bpm;
    }
    let score_at = |b: f64, step: f64| -> f32 {
        let period = 60.0 / b;
        let mut best = f32::MIN;
        let mut o = 0.0;
        while o < period {
            best = best.max(comb(env, rate, b, o));
            o += step;
        }
        best
    };
    let mut best = (bpm, score_at(bpm, 0.003));
    for k in -30..=30 {
        let b = bpm * (1.0 + k as f64 * 0.0002);
        let s = score_at(b, 0.003);
        if s > best.1 {
            best = (b, s);
        }
    }
    let c = best.0;
    for k in -8..=8 {
        let b = c * (1.0 + k as f64 * 0.00003);
        let s = score_at(b, 0.0015);
        if s > best.1 {
            best = (b, s);
        }
    }
    let b = best.0;
    let base = score_at(b, 0.0015);
    let mut out = (b, base);
    for cand in [b.round(), (b * 2.0).round() / 2.0] {
        if cand != b && (cand - b).abs() < 0.12 {
            let s = score_at(cand, 0.0015);
            if s >= 0.97 * base && (out.0 == b || s > out.1) {
                out = (cand, s);
            }
        }
    }
    out.0
}

/// Tempo from the onset envelope's autocorrelation, folded into 85..175 BPM.
fn estimate_tempo(env: &[f32], rate: f64) -> f64 {
    let lag_min = (60.0 / 180.0 * rate) as usize;
    let lag_max = (60.0 / 60.0 * rate) as usize;
    let n = env.len();
    if n < lag_max * 4 {
        return 120.0;
    }
    let mut best = (lag_min, f32::MIN);
    for lag in lag_min..=lag_max {
        let mut s = 0f32;
        for i in 0..n - lag {
            s += env[i] * env[i + lag];
        }
        // mild preference for ~120 BPM
        let bpm = 60.0 * rate / lag as f64;
        let w = (-((bpm / 120.0).log2().powi(2)) / (2.0 * 0.8f64.powi(2))).exp() as f32;
        let s = s / (n - lag) as f32 * w;
        if s > best.1 {
            best = (lag, s);
        }
    }
    // parabolic refinement of the lag
    let ac = |lag: usize| -> f32 { (0..n - lag).map(|i| env[i] * env[i + lag]).sum::<f32>() / (n - lag) as f32 };
    let (l, c, r) = (ac(best.0 - 1), ac(best.0), ac(best.0 + 1));
    let den = l - 2.0 * c + r;
    let d = if den.abs() > 1e-12 { (0.5 * (l - r) / den).clamp(-0.5, 0.5) } else { 0.0 };
    let mut bpm = 60.0 * rate / (best.0 as f64 + d as f64);
    // fine search: the comb over the whole track at ±1.5 % in 0.05 % steps
    let mut fine = (bpm, f32::MIN);
    for k in -30..=30 {
        let b = bpm * (1.0 + k as f64 * 0.0005);
        let o = best_offset(env, rate, b, None);
        let s = comb(env, rate, b, o);
        if s > fine.1 {
            fine = (b, s);
        }
    }
    bpm = fine.0;
    while bpm < 85.0 {
        bpm *= 2.0;
    }
    while bpm > 175.0 {
        bpm /= 2.0;
    }
    bpm
}

// ---------------------------------------------------------------- beat sync

struct BeatSync {
    low_db: Vec<f32>,
    mid_db: Vec<f32>,
    high_db: Vec<f32>,
    loud_db: Vec<f32>,
    bands_db: Vec<[f32; NBANDS]>,
    chroma: Vec<[f32; 12]>,
    flux: Vec<f32>,
    low_flux: Vec<f32>,
    /// Broadband flux at the beat instant (onset strength on the beat).
    beat_onset: Vec<f32>,
    beat_low_onset: Vec<f32>,
}

fn db(p: f32) -> f32 {
    10.0 * (p + 1e-10).log10()
}

fn beat_sync(fr: &Frames, beats: &[f64], period: f64) -> BeatSync {
    let nb = beats.len();
    let mut s = BeatSync {
        low_db: vec![0.0; nb],
        mid_db: vec![0.0; nb],
        high_db: vec![0.0; nb],
        loud_db: vec![0.0; nb],
        bands_db: vec![[0.0; NBANDS]; nb],
        chroma: vec![[0.0; 12]; nb],
        flux: vec![0.0; nb],
        low_flux: vec![0.0; nb],
        beat_onset: vec![0.0; nb],
        beat_low_onset: vec![0.0; nb],
    };
    // frame f covers [f*HOP, f*HOP+FFT) samples: its centre is at (f*HOP + FFT/2)/sr
    let centre = |f: usize| (f as f64 + (FFT / 2) as f64 / HOP as f64) / fr.rate;
    let frame_at = |t: f64| -> f64 { t * fr.rate - (FFT / 2) as f64 / HOP as f64 };
    let _ = centre;
    for i in 0..nb {
        let a = frame_at(beats[i]).max(0.0) as usize;
        let b = (frame_at(beats[i] + period).max(0.0) as usize).min(fr.n);
        let (mut lo, mut mi, mut hi, mut to, mut fl, mut lf) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        let mut bands = [0f32; NBANDS];
        let mut chroma = [0f32; 12];
        let cnt = b.saturating_sub(a).max(1) as f32;
        for f in a..b {
            lo += fr.low[f];
            mi += fr.mid[f];
            hi += fr.high[f];
            to += fr.total[f];
            fl += fr.flux[f];
            lf += fr.low_flux[f];
            for k in 0..NBANDS {
                bands[k] += fr.bands[f][k];
            }
            for k in 0..12 {
                chroma[k] += fr.chroma[f][k];
            }
        }
        s.low_db[i] = db(lo / cnt);
        s.mid_db[i] = db(mi / cnt);
        s.high_db[i] = db(hi / cnt);
        s.loud_db[i] = db(to / cnt);
        for k in 0..NBANDS {
            s.bands_db[i][k] = db(bands[k] / cnt);
        }
        let cs: f32 = chroma.iter().map(|c| c * c).sum::<f32>().sqrt() + 1e-9;
        for k in 0..12 {
            s.chroma[i][k] = chroma[k] / cs;
        }
        s.flux[i] = fl / cnt;
        s.low_flux[i] = lf / cnt;
        // onset strength right at the beat: max over ±2 frames
        let c = ((beats[i] - env_lag(fr.rate)) * fr.rate).round().max(0.0) as usize;
        let (mut ob, mut ol) = (0f32, 0f32);
        for f in c.saturating_sub(2)..(c + 3).min(fr.n) {
            ob = ob.max(fr.flux[f]);
            ol = ol.max(fr.low_flux[f]);
        }
        s.beat_onset[i] = ob;
        s.beat_low_onset[i] = ol;
    }
    s
}

/// Beat feature vectors: chroma, z-scored timbre bands, z-scored band energies.
fn feature_matrix(s: &BeatSync) -> Vec<Vec<f32>> {
    let nb = s.loud_db.len();
    let mut cols: Vec<Vec<f32>> = Vec::new();
    for k in 0..NBANDS {
        cols.push(s.bands_db.iter().map(|b| b[k]).collect());
    }
    cols.push(s.low_db.clone());
    cols.push(s.mid_db.clone());
    cols.push(s.high_db.clone());
    cols.push(s.flux.clone());
    for c in cols.iter_mut() {
        zscore(c);
    }
    let mut out = vec![Vec::with_capacity(12 + cols.len()); nb];
    for i in 0..nb {
        for k in 0..12 {
            out[i].push(1.6 * s.chroma[i][k]);
        }
        for (j, c) in cols.iter().enumerate() {
            let w = if j < NBANDS { 0.25 } else { 0.6 };
            out[i].push(w * c[i]);
        }
    }
    out
}

fn zscore(v: &mut [f32]) {
    let n = v.len().max(1) as f32;
    let m = v.iter().sum::<f32>() / n;
    let sd = (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / n).sqrt().max(1e-3);
    for x in v.iter_mut() {
        *x = ((*x - m) / sd).clamp(-4.0, 4.0);
    }
}

/// Foote checkerboard novelty with a Gaussian taper, half-width `l` beats, on a similarity
/// matrix S = exp(-d²/σ²) of the beat features.
fn foote_novelty(x: &[Vec<f32>], l: usize) -> Vec<f32> {
    let n = x.len();
    let mut nov = vec![0f32; n];
    if n < 4 {
        return nov;
    }
    // squared distances in a band |i-j| ≤ 2l
    let band = 2 * l;
    let mut d2 = vec![0f32; n * (band + 1)];
    let mut sum = 0f64;
    let mut cnt = 0usize;
    for i in 0..n {
        for k in 0..=band {
            let j = i + k;
            if j >= n {
                break;
            }
            let mut d = 0f32;
            for (a, b) in x[i].iter().zip(x[j].iter()) {
                d += (a - b) * (a - b);
            }
            d2[i * (band + 1) + k] = d;
            if k > 0 {
                sum += d as f64;
                cnt += 1;
            }
        }
    }
    let sigma = (sum / cnt.max(1) as f64) as f32 + 1e-6;
    let sim = |i: usize, j: usize| -> f32 {
        let (a, b) = if i <= j { (i, j) } else { (j, i) };
        let k = b - a;
        if k > band {
            return 0.0;
        }
        (-d2[a * (band + 1) + k] / sigma).exp()
    };
    let g: Vec<f32> = (0..l).map(|k| (-0.5 * ((k as f32 + 0.5) / (0.5 * l as f32)).powi(2)).exp()).collect();
    for c in l..n.saturating_sub(l) {
        let mut s = 0f32;
        // past × past and future × future (+), past × future (−)
        for a in 0..l {
            for b in 0..l {
                let w = g[a] * g[b];
                let pa = c - 1 - a;
                let pb = c - 1 - b;
                let fa = c + a;
                let fb = c + b;
                s += w * (sim(pa, pb) + sim(fa, fb) - 2.0 * sim(pa, fb));
            }
        }
        nov[c] = s.max(0.0);
    }
    normalise_max(&mut nov);
    nov
}

/// |mean(next l beats) − mean(previous l beats)| of the loudness in dB.
fn energy_novelty(loud_db: &[f32], l: usize) -> Vec<f32> {
    let n = loud_db.len();
    let mut pre = vec![0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + loud_db[i] as f64;
    }
    let mut out = vec![0f32; n];
    for i in 1..n {
        let a = i.saturating_sub(l);
        let b = (i + l).min(n);
        let m0 = (pre[i] - pre[a]) / (i - a) as f64;
        let m1 = (pre[b] - pre[i]) / (b - i).max(1) as f64;
        out[i] = (m1 - m0).abs() as f32;
    }
    normalise_max(&mut out);
    out
}

fn normalise_max(v: &mut [f32]) {
    let m = v.iter().cloned().fold(0f32, f32::max);
    if m > 0.0 {
        for x in v.iter_mut() {
            *x /= m;
        }
    }
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((s.len() - 1) as f32 * p).round() as usize;
    s[i]
}

/// Map dB values to 0..1 between the track's 5th and 98th percentile.
fn normalise_pct(v: &[f32]) -> Vec<f32> {
    let lo = percentile(v, 0.05);
    let hi = percentile(v, 0.98);
    let r = (hi - lo).max(3.0);
    v.iter().map(|x| ((x - lo) / r).clamp(0.0, 1.0)).collect()
}

// ---------------------------------------------------------------- bars, phrases, sections

/// First beat where the music is really going (loudness within 15 dB of the track's median).
fn music_start(s: &BeatSync) -> usize {
    let med = percentile(&s.loud_db, 0.5);
    s.loud_db.iter().position(|&l| l > med - 15.0).unwrap_or(0)
}

/// Prior weights (tuned on the SoundSwitch/rekordbox evaluation set): DJ edits start on a bar and
/// a phrase, so the beat where the music starts is likely a downbeat and a phrase start.
const DOWNBEAT_PRIOR: f32 = 0.03;
const PHRASE_PRIOR: f32 = 0.03;

fn downbeat_phase(s: &BeatSync, novelty: &[f32]) -> usize {
    let nb = s.loud_db.len();
    if nb < 8 {
        return 0;
    }
    let start = music_start(s);
    let mut lo = s.beat_low_onset.clone();
    normalise_max(&mut lo);
    // harmonic change into beat i
    let mut hc = vec![0f32; nb];
    for i in 1..nb {
        let d: f32 = s.chroma[i].iter().zip(s.chroma[i - 1].iter()).map(|(a, b)| a * b).sum();
        hc[i] = (1.0 - d).max(0.0);
    }
    normalise_max(&mut hc);
    let mut score = [0f32; 4];
    for i in 0..nb {
        score[i % 4] += 0.5 * lo[i] + 1.0 * hc[i] + 1.5 * novelty[i];
    }
    let tot: f32 = score.iter().sum::<f32>().max(1e-6);
    for x in score.iter_mut() {
        *x /= tot;
    }
    score[start % 4] += DOWNBEAT_PRIOR;
    let back = backbeat(s);
    if std::env::var("SUMMIT_PHASE_TRACE").is_ok() {
        eprintln!("phase score {:?} start {} backbeat {:?}", score, start % 4, back);
    }
    // a drum kit's backbeat rules out two of the four beats: the bar starts on a kick, not on the snare
    let parity = backbeat_parity(&back);
    let mut best = parity.unwrap_or(0);
    for p in 0..4 {
        if parity.is_some_and(|q| p % 2 != q) {
            continue;
        }
        if score[p] > score[best] {
            best = p;
        }
    }
    best
}

/// With a clear backbeat (the kick on two beats of the bar and the snare on the other two in ≥ 40 % of the
/// bars one way, and at most a quarter as often the other way): the parity (0 or 1) of the beats a bar can
/// start on. A kick on every beat, a half-time or a broken pattern gives no answer.
/// On the 30 anchors with a constant grid the bar line is right on 25 with it, 21 without, none lost.
fn backbeat_parity(back: &[f32; 4]) -> Option<usize> {
    let (even, odd) = (0.5 * (back[0] + back[2]), 0.5 * (back[1] + back[3]));
    if even >= BACKBEAT_CLEAR && odd <= even / BACKBEAT_RATIO {
        Some(0)
    } else if odd >= BACKBEAT_CLEAR && even <= odd / BACKBEAT_RATIO {
        Some(1)
    } else {
        None
    }
}

const BACKBEAT_CLEAR: f32 = 0.4;
const BACKBEAT_RATIO: f32 = 4.0;

/// The backbeat: per beat-of-four, in how many bars (0..1) that beat and the one two later carry the low hit
/// (kick: beats 1 and 3) while the other two carry the bright one (snare, clap: beats 2 and 4). Counted over the
/// bars that have a beat at all.
fn backbeat(s: &BeatSync) -> [f32; 4] {
    let nb = s.loud_db.len();
    let loud = percentile(&s.loud_db, 0.7);
    let mut out = [0f32; 4];
    for p in 0..4 {
        let (mut hit, mut bars) = (0usize, 0usize);
        let mut i = p;
        while i + 4 <= nb {
            let l = &s.low_db[i..i + 4];
            let h = &s.high_db[i..i + 4];
            let m = &s.mid_db[i..i + 4];
            if s.loud_db[i..i + 4].iter().all(|&x| x > loud - 12.0) {
                bars += 1;
                let low = (l[0] + l[2]) - (l[1] + l[3]);
                let bright = (h[1] + h[3] + m[1] + m[3]) - (h[0] + h[2] + m[0] + m[2]);
                if low > 0.0 && bright > 0.0 {
                    hit += 1;
                }
            }
            i += 4;
        }
        out[p] = if bars >= 8 { hit as f32 / bars as f32 } else { 0.0 };
    }
    out
}

/// First beat above silence (louder than −70 dBFS and than 50 dB under the track's loud level; an
/// intro of hats alone counts): the same "where the music starts" as the cue planner's *Mix in*.
fn first_sound(s: &BeatSync) -> usize {
    let loud = percentile(&s.loud_db, 0.9);
    s.loud_db.iter().position(|&v| v.is_finite() && v > loud - 50.0 && v > -70.0).unwrap_or(0)
}

/// What changes on one bar line: the two bars after it against the two bars before it.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    /// Change strength, 0..1 within the track (1 = among its strongest bar-to-bar changes).
    e: f32,
    /// Signed change of the bass and the loudness (0..1 curves).
    dlow: f32,
    dloud: f32,
}

fn bar_edges(feats: &[Vec<f32>], low: &[f32], loud: &[f32], bar_beats: &[usize]) -> Vec<Edge> {
    let nb = low.len().min(loud.len()).min(feats.len());
    let mut out = vec![Edge::default(); bar_beats.len()];
    let dims = feats.first().map_or(0, |f| f.len());
    let mean_vec = |a: usize, b: usize| -> Vec<f32> {
        let mut m = vec![0f32; dims];
        for f in &feats[a..b] {
            for (x, y) in m.iter_mut().zip(f.iter()) {
                *x += y;
            }
        }
        let n = (b - a).max(1) as f32;
        m.iter_mut().for_each(|x| *x /= n);
        m
    };
    let mean = |v: &[f32], a: usize, b: usize| v[a..b].iter().sum::<f32>() / (b - a).max(1) as f32;
    for (j, &b) in bar_beats.iter().enumerate() {
        if b < 4 || b + 4 > nb {
            continue;
        }
        let (a0, a1) = (b.saturating_sub(8), (b + 8).min(nb));
        let (m0, m1) = (mean_vec(a0, b), mean_vec(b, a1));
        let d: f32 = m0.iter().zip(m1.iter()).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt();
        let dlow = mean(low, b, a1) - mean(low, a0, b);
        let dloud = mean(loud, b, a1) - mean(loud, a0, b);
        let mut e = d + 1.5 * dlow.abs() + 1.5 * dloud.abs();
        // A section start is followed by more of the same. A one-bar stop or fill before a drop also
        // differs from the bars before it, but its own two bars (the fill, then the drop) differ
        // from each other: take that off, so the boundary goes to the bar after the fill.
        let mid = (b + 4).min(a1);
        if a1 > mid {
            let (h0, h1) = (mean_vec(b, mid), mean_vec(mid, a1));
            let dh: f32 = h0.iter().zip(h1.iter()).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt();
            let dl = (mean(low, mid, a1) - mean(low, b, mid)).abs() + (mean(loud, mid, a1) - mean(loud, b, mid)).abs();
            e = (e - 0.5 * (dh + 1.5 * dl)).max(0.0);
        }
        out[j] = Edge { e, dlow, dloud };
    }
    let es: Vec<f32> = out.iter().map(|x| x.e).collect();
    let top = percentile(&es, 0.97).max(1e-3);
    for x in out.iter_mut() {
        x.e = (x.e / top).min(1.0);
    }
    out
}

/// Where the 8-bar phrase grid starts (bar index mod 8): the phase on which the track's real
/// changes fall (sharp per-bar edges, squared so the big ones decide; half credit to the 4-bar
/// sub-grid), with a mild prior that the first bar with sound opens a phrase.
fn phrase_phase(bar_nov: &[f32], edges: &[Edge], start_bar: usize) -> usize {
    let mut score = [0f32; 8];
    // the smoothed novelty keeps a say (it sees slow changes the two-bar edges miss)
    let wn = 2.0;
    for (j, x) in edges.iter().enumerate() {
        let v = x.e * x.e + wn * bar_nov.get(j).copied().unwrap_or(0.0);
        score[j % 8] += v;
        score[(j + 4) % 8] += 0.25 * v;
    }
    let tot: f32 = score.iter().sum::<f32>().max(1e-6);
    for x in score.iter_mut() {
        *x /= tot;
    }
    let prior = PHRASE_PRIOR;
    score[start_bar % 8] += prior;
    score[(start_bar + 4) % 8] += 0.4 * prior;
    let mut best = 0;
    for p in 1..8 {
        if score[p] > score[best] {
            best = p;
        }
    }
    best
}

/// A section boundary as picked (bar index), before labelling.
#[derive(Clone, Copy, Debug, Default)]
struct Picked {
    bar: usize,
    /// Bars moved by [`refine_boundaries`] (+ = later).
    moved: i32,
    /// Not a detected change: a long stretch split on the phrase grid.
    filled: bool,
}

/// Move each boundary from the smoothed-novelty pick onto the bar where the music really changes:
/// the strongest sharp edge within ±2 bars, when it clearly beats the picked bar's own.
fn refine_boundaries(picked: Vec<Picked>, edges: &[Edge], phase: usize) -> Vec<Picked> {
    // tuned on the user's hot cues (`examples/drop_eval`): ±2 bars, 1.5× the picked bar's own edge,
    // and only onto a clear change
    let (win, ratio, floor) = (2i64, 1.5f32, 0.4f32);
    let nbar = edges.len();
    let mut out: Vec<Picked> = Vec::with_capacity(picked.len());
    for (k, p) in picked.iter().enumerate() {
        let mut q = *p;
        if p.bar > 0 && !p.filled && win > 0 {
            let lo = out.last().map_or(0, |x| x.bar as i64 + 2);
            let hi = picked.get(k + 1).map_or(nbar as i64 - 1, |x| x.bar as i64 - 2);
            let mut best = p.bar;
            for c in (p.bar as i64 - win).max(lo).max(1)..=(p.bar as i64 + win).min(hi) {
                let c = c as usize;
                // equal edges: the phrase grid, then the picked bar
                let bonus = |b: usize| if (b + 8 - phase % 8) % 8 == 0 { 1.1 } else { 1.0 };
                if edges[c].e * bonus(c) > edges[best].e * bonus(best) {
                    best = c;
                }
            }
            if best != p.bar && edges[best].e >= floor && edges[best].e > ratio * edges[p.bar].e {
                q.moved = best as i32 - p.bar as i32;
                q.bar = best;
            }
        }
        if out.last().is_some_and(|x| x.bar >= q.bar) {
            continue;
        }
        out.push(q);
    }
    out
}

/// The "why" and confidence of each section start (after the first).
fn describe_boundaries(picked: &[Picked], edges: &[Edge], phase: usize, bar_beats: &[usize], beats: &[f64], sections: &[Segment]) -> Vec<Boundary> {
    let mut out = vec![];
    for s in sections.iter().skip(1) {
        let Some(bar) = bar_beats.iter().position(|&b| b == s.start_beat) else { continue };
        let p = picked.iter().find(|p| p.bar == bar).copied().unwrap_or(Picked { bar, moved: 0, filled: false });
        let e = edges.get(bar).copied().unwrap_or_default();
        let nb = |k: i64| edges.get((bar as i64 + k).max(0) as usize).map_or(0.0, |x| x.e);
        let around = nb(-1).max(nb(1));
        // an ideal step change reads 1 on its bar and ½ on the bars beside it
        let sharp = if e.e > 1e-6 { (2.0 * (e.e - around) / e.e).clamp(0.0, 1.0) } else { 0.0 };
        let on_phrase = (bar + 8 - phase % 8) % 8 == 0;
        let confidence = if p.filled { 0.1 } else { (0.55 * sharp + 0.35 * e.e + if on_phrase { 0.1 } else { 0.0 }).clamp(0.0, 1.0) };
        let pct = |v: f32| format!("{:+.0}%", v * 100.0);
        let mut why = if p.filled {
            "no clear change here: a long stretch split on the 8-bar phrase grid".to_string()
        } else {
            let what = match (e.dlow, e.dloud) {
                (l, d) if l > 0.25 && d > 0.1 => "the bass and the energy come in on this bar",
                (l, _) if l > 0.25 => "the bass comes in on this bar",
                (l, d) if l < -0.25 && d < -0.1 => "the bass and the energy drop out on this bar",
                (l, _) if l < -0.25 => "the bass drops out on this bar",
                (_, d) if d > 0.15 => "the energy jumps on this bar",
                (_, d) if d < -0.15 => "the energy falls on this bar",
                _ => "the sound changes on this bar",
            };
            format!("{what} (bass {}, energy {} against the two bars before)", pct(e.dlow), pct(e.dloud))
        };
        if p.moved != 0 {
            why += &format!("; moved {} bar{} {} from the smoothed estimate to the bar where the change happens", p.moved.abs(), if p.moved.abs() == 1 { "" } else { "s" }, if p.moved < 0 { "earlier" } else { "later" });
        }
        why += if on_phrase { "; on the 8-bar phrase grid" } else { "; off the 8-bar phrase grid" };
        out.push(Boundary { time: s.start, beat: s.start_beat, bar, confidence, moved_bars: p.moved, on_phrase, drop1: false, why });
        let _ = beats;
    }
    out
}

fn make_phrases(bars: &[f64], phase: usize, duration: f64) -> Vec<Phrase> {
    let mut out = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    if phase > 0 {
        starts.push(0);
    }
    let mut j = phase;
    while j < bars.len() {
        starts.push(j);
        j += 8;
    }
    for (k, &s) in starts.iter().enumerate() {
        let e = starts.get(k + 1).cloned().unwrap_or(bars.len());
        let end = if e < bars.len() { bars[e] } else { duration };
        out.push(Phrase { start_bar: s, bars: e - s, start: bars[s], end });
    }
    out
}

/// Phrase-grid weights for boundary candidates (bar 0 of an 8-bar phrase = 1): tuned on the
/// SoundSwitch evaluation set.
const G4: f32 = 0.6;
const G2: f32 = 0.2;
const G1: f32 = 0.1;

/// Section boundaries as bar indices (always starting with 0).
fn pick_boundaries(bar_nov: &[f32], phase: usize, s: &BeatSync, bar_beats: &[usize]) -> Vec<Picked> {
    let nbar = bar_nov.len();
    if nbar < 4 {
        return vec![Picked::default()];
    }
    // Weighted score: grid alignment matters a lot in dance music.
    let mut w = vec![0f32; nbar];
    for j in 0..nbar {
        let r = (j + 8 - phase % 8) % 8;
        let g = if r == 0 {
            1.0
        } else if r == 4 {
            G4
        } else if r % 2 == 0 {
            G2
        } else {
            G1
        };
        w[j] = bar_nov[j] * g;
    }
    // Loudness step across the bar (strong energy changes are always boundaries).
    let nb = s.loud_db.len();
    let step = |j: usize| -> f32 {
        let b = bar_beats[j];
        let a0 = b.saturating_sub(8);
        let a1 = (b + 8).min(nb);
        if b == 0 || a1 <= b {
            return 0.0;
        }
        let m0: f32 = s.loud_db[a0..b].iter().sum::<f32>() / (b - a0) as f32;
        let m1: f32 = s.loud_db[b..a1].iter().sum::<f32>() / (a1 - b) as f32;
        (m1 - m0).abs()
    };
    let mean = w.iter().sum::<f32>() / nbar as f32;
    let sd = (w.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / nbar as f32).sqrt();
    let thr = mean + 0.6 * sd;
    let mut cand: Vec<(usize, f32)> = (1..nbar)
        .filter(|&j| {
            let l = if j > 0 { w[j - 1] } else { 0.0 };
            let r = if j + 1 < nbar { w[j + 1] } else { 0.0 };
            (w[j] >= l && w[j] >= r && w[j] > thr) || step(j) > 4.0
        })
        .map(|j| (j, w[j] + 0.05 * step(j)))
        .collect();
    cand.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let min_gap = 4usize;
    let mut chosen: Vec<usize> = Vec::new();
    for (j, _) in cand {
        if j < min_gap || nbar - j < 2 {
            continue;
        }
        if chosen.iter().all(|&c| (c as i64 - j as i64).unsigned_abs() as usize >= min_gap) {
            chosen.push(j);
        }
    }
    // Long stretches without a boundary: split on the phrase grid every 16 bars.
    chosen.sort();
    let mut all = vec![0usize];
    all.extend(chosen);
    all.push(nbar);
    let mut filled = vec![Picked::default()];
    for k in 0..all.len() - 1 {
        let (a, b) = (all[k], all[k + 1]);
        let mut j = a;
        while b - j > 32 {
            // next phrase-grid bar ≥ j+16
            let mut g = j + 16;
            while (g + 8 - phase % 8) % 8 != 0 && g < b {
                g += 1;
            }
            if g >= b || b - g < 4 {
                break;
            }
            filled.push(Picked { bar: g, moved: 0, filled: true });
            j = g;
        }
        if b < nbar {
            filled.push(Picked { bar: b, moved: 0, filled: false });
        }
    }
    filled.dedup_by_key(|p| p.bar);
    filled
}

#[allow(clippy::too_many_arguments)]
fn label_sections(
    bounds: &[usize],
    bar_beats: &[usize],
    beats: &[f64],
    nb: usize,
    duration: f64,
    period: f64,
    loud: &[f32],
    low: &[f32],
    high: &[f32],
    keep: Option<usize>,
) -> Vec<Segment> {
    let nbar = bar_beats.len();
    if nb == 0 {
        return vec![];
    }
    struct Raw {
        sb: usize,
        eb: usize,
        e: f32,
        l: f32,
        h: f32,
        trend: f32,
        /// late-minus-early lift (energy, and the highs alone): see `rise`
        rise: f32,
        hrise: f32,
        bars: usize,
    }
    // Late-minus-early lift over a section: the loudest 4-beat stretch of the second half minus the
    // mean of the first half, ignoring near-silent beats (a stop or gap at the start would otherwise
    // read as "rising"; a pull-back in the last bar before a drop doesn't hide the climb before it).
    let rise = |v: &dyn Fn(usize) -> f32, sb: usize, eb: usize| -> f32 {
        let xs: Vec<f32> = (sb..eb).map(v).collect();
        if xs.len() < 4 {
            return 0.0;
        }
        let mut sorted = xs.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let floor = 0.3 * sorted[sorted.len() / 2];
        let n = xs.len();
        let avg = |r: &[f32]| {
            let k: Vec<f32> = r.iter().cloned().filter(|x| *x >= floor).collect();
            if k.is_empty() { 0.0 } else { k.iter().sum::<f32>() / k.len() as f32 }
        };
        let w = 4.min(n / 2).max(1);
        let late = (n / 2..=n - w).map(|i| avg(&xs[i..i + w])).fold(f32::MIN, f32::max);
        late - avg(&xs[..n / 2])
    };
    let mut raws: Vec<Raw> = Vec::new();
    for k in 0..bounds.len() {
        let bar0 = bounds[k];
        let bar1 = bounds.get(k + 1).cloned().unwrap_or(nbar);
        let sb = if k == 0 { 0 } else { bar_beats[bar0] };
        let eb = if bar1 >= nbar { nb } else { bar_beats[bar1] };
        if eb <= sb {
            continue;
        }
        let mean = |v: &[f32]| v[sb..eb].iter().sum::<f32>() / (eb - sb) as f32;
        // trend: least-squares slope of loudness, scaled per 32 beats
        let n = (eb - sb) as f32;
        let mx = (n - 1.0) / 2.0;
        let my = mean(loud);
        let mut num = 0f32;
        let mut den = 0f32;
        for (i, b) in (sb..eb).enumerate() {
            let dx = i as f32 - mx;
            num += dx * (0.5 * loud[b] + 0.5 * high[b] - my);
            den += dx * dx;
        }
        let slope = if den > 0.0 { num / den * 32.0 } else { 0.0 };
        let r_e = rise(&|b| 0.5 * loud[b] + 0.5 * high[b], sb, eb);
        let r_h = rise(&|b| high[b], sb, eb);
        raws.push(Raw { sb, eb, e: mean(loud), l: mean(low), h: mean(high), trend: slope, rise: r_e, hrise: r_h, bars: bar1 - bar0 });
    }
    let n = raws.len();
    let emax = raws.iter().map(|r| r.e).fold(0f32, f32::max).max(1e-3);
    let lmax = raws.iter().map(|r| r.l).fold(0f32, f32::max).max(1e-3);
    let mut kinds = vec![SectionKind::Verse; n];
    let mut reasons = vec![String::new(); n];
    let rel_e: Vec<f32> = raws.iter().map(|r| r.e / emax).collect();
    let rel_l: Vec<f32> = raws.iter().map(|r| r.l / lmax).collect();
    // 1. drops: the top energy tier of *this* track (relative to its own spread), with full bass,
    //    at most ~45 % of the track (pop tracks are loud throughout: only the peaks are drops).
    let inner: Vec<f32> = (0..n).filter(|&i| i > 0 && i + 1 < n).map(|i| rel_e[i]).collect();
    let lo = inner.iter().cloned().fold(1f32, f32::min).min(1.0);
    let span = (1.0 - lo).max(0.0);
    let total_bars: usize = raws.iter().map(|r| r.bars).sum::<usize>().max(1);
    let mut thr = 1.0 - (0.35 * span).max(0.06);
    loop {
        let bars: usize = (0..n).filter(|&i| rel_e[i] >= thr && rel_l[i] >= 0.75).map(|i| raws[i].bars).sum();
        if bars as f32 <= 0.45 * total_bars as f32 || thr >= 0.995 {
            break;
        }
        thr += 0.01;
    }
    for i in 0..n {
        if rel_e[i] >= thr && rel_l[i] >= 0.75 && raws[i].bars >= 2 {
            kinds[i] = SectionKind::Drop;
            reasons[i] = format!(
                "top energy tier ({:.0}% of max, tier from {:.0}%) with full bass ({:.0}%)",
                rel_e[i] * 100.0,
                thr * 100.0,
                rel_l[i] * 100.0
            );
        }
    }
    let first_drop = kinds.iter().position(|k| *k == SectionKind::Drop);
    let last_drop = kinds.iter().rposition(|k| *k == SectionKind::Drop);
    // 2. builds: right before a drop (or a big energy jump), and actually building: the energy or
    //    the highs (filter opening, risers, snare rolls) lift from the first half to the last
    //    quarter. A bass-less pre-drop counts when it doesn't sag. A half-time passage or a quiet
    //    bridge that just sits there and then jumps is not a build (it plays as a verse or break).
    let mut no_lift = vec![String::new(); n];
    for i in 0..n.saturating_sub(1) {
        if kinds[i] == SectionKind::Drop {
            continue;
        }
        let into_drop = kinds[i + 1] == SectionKind::Drop;
        let next_big = into_drop || rel_e[i + 1] - rel_e[i] > 0.15;
        let r = &raws[i];
        let lifts = r.rise >= 0.10 || r.hrise >= 0.14;
        let bassless_pre_drop = into_drop && rel_l[i] < 0.6 && r.rise >= 0.0 && r.hrise >= 0.0;
        if next_big && (lifts || bassless_pre_drop) && r.bars <= 16 && i > 0 {
            kinds[i] = SectionKind::Build;
            reasons[i] = format!(
                "leads into {} and lifts toward it (energy {:+.0}%, highs {:+.0}% over the section, bass {:.0}%)",
                if into_drop { "a drop" } else { "a jump in energy" },
                r.rise * 100.0,
                r.hrise * 100.0,
                rel_l[i] * 100.0
            );
        } else if next_big && i > 0 && r.bars <= 16 {
            no_lift[i] = format!(
                "before {}, but no lift (energy {:+.0}%, highs {:+.0}%): not a build",
                if into_drop { "a drop" } else { "a jump in energy" },
                r.rise * 100.0,
                r.hrise * 100.0
            );
        }
    }
    // 3. intro / outro / breakdown
    for i in 0..n {
        if kinds[i] != SectionKind::Verse {
            continue;
        }
        let before_first = first_drop.map_or(i == 0, |d| i < d);
        let after_last = last_drop.map_or(i + 1 == n, |d| i > d);
        if before_first && (i == 0 || kinds[..i].iter().all(|k| *k == SectionKind::Intro)) && rel_e[i] < 0.85 {
            kinds[i] = SectionKind::Intro;
            reasons[i] = format!("opens the track at {:.0}% energy", rel_e[i] * 100.0);
        } else if after_last && (i + 1 == n || (i + 1..n).all(|j| rel_e[j] <= rel_e[i] + 0.05)) && rel_e[i] < 0.9 {
            kinds[i] = SectionKind::Outro;
            reasons[i] = format!("after the last drop, energy {:.0}% and not rising again", rel_e[i] * 100.0);
        } else if rel_l[i] < 0.6 && rel_e[i] < 0.8 && first_drop.is_some_and(|d| d < i) {
            kinds[i] = SectionKind::Break;
            reasons[i] = format!("bass drops out ({:.0}%) after a drop", rel_l[i] * 100.0);
        } else if rel_l[i] < 0.5 && rel_e[i] < 0.7 && i > 0 {
            kinds[i] = SectionKind::Break;
            reasons[i] = format!("low energy ({:.0}%) and little bass ({:.0}%)", rel_e[i] * 100.0, rel_l[i] * 100.0);
        } else {
            reasons[i] = format!("steady groove at {:.0}% energy, bass {:.0}%", rel_e[i] * 100.0, rel_l[i] * 100.0);
        }
    }
    for i in 0..n {
        if !no_lift[i].is_empty() && kinds[i] != SectionKind::Build {
            reasons[i] = format!("{}; {}", reasons[i], no_lift[i]);
        }
    }
    // An opening section that isn't a drop is the intro (DJ edits open on a full groove too).
    if n > 1 && kinds[0] == SectionKind::Verse {
        kinds[0] = SectionKind::Intro;
        reasons[0] = format!("opens the track ({:.0}% energy, before the first drop)", rel_e[0] * 100.0);
    }
    let mut out: Vec<Segment> = Vec::with_capacity(n);
    for (i, r) in raws.iter().enumerate() {
        let start = if i == 0 { 0.0 } else { beats[r.sb] };
        let end = if r.eb >= nb { duration } else { beats[r.eb] };
        let _ = period;
        // merge consecutive sections of the same kind; the cut stays as a phrase marker
        if let Some(prev) = out.last_mut() {
            // (the boundary at `keep`, Drop 1, stays a section start)
            if prev.kind == kinds[i] && keep != Some(r.sb) {
                let (b0, b1) = (prev.bars as f32, r.bars as f32);
                let w = |a: f32, b: f32| (a * b0 + b * b1) / (b0 + b1).max(1.0);
                prev.energy = w(prev.energy, rel_e[i]);
                prev.low = w(prev.low, rel_l[i]);
                prev.high = w(prev.high, r.h);
                prev.cuts.push(r.sb);
                prev.end = end;
                prev.end_beat = r.eb;
                prev.bars += r.bars;
                continue;
            }
        }
        out.push(Segment {
            kind: kinds[i],
            start,
            end,
            start_beat: r.sb,
            end_beat: r.eb,
            bars: r.bars,
            energy: rel_e[i],
            low: rel_l[i],
            high: r.h,
            trend: r.trend / 4.0,
            reason: reasons[i].clone(),
            cuts: vec![],
        });
    }
    for s in out.iter_mut() {
        if !s.cuts.is_empty() {
            s.reason = format!("{} ({} parts merged, {} bars)", s.reason, s.cuts.len() + 1, s.bars);
        }
    }
    out
}

// ---------------------------------------------------------------- events

/// Peak picking with an adaptive threshold (`k` × local mean + `floor`), min gap 80 ms.
fn peak_times(v: &[f32], rate: f64, floor: f32, k: f32) -> Vec<f64> {
    let n = v.len();
    let mut m = v.to_vec();
    normalise_max(&mut m);
    let w = (rate * 0.5) as usize; // ±0.5 s window for the local mean
    let mut pre = vec![0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + m[i] as f64;
    }
    let gap = (rate * 0.08).ceil() as usize;
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..n.saturating_sub(1) {
        if m[i] < m[i - 1] || m[i] < m[i + 1] {
            continue;
        }
        let a = i.saturating_sub(w);
        let b = (i + w + 1).min(n);
        let mean = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
        if m[i] > floor && m[i] > k * mean {
            if let Some(l) = last {
                if i - l < gap {
                    continue;
                }
            }
            out.push(i as f64 / rate + env_lag(rate));
            last = Some(i);
        }
    }
    out
}

fn find_risers(sections: &[Segment], high_db: &[f32], beats: &[f64], _period: f64) -> Vec<Riser> {
    let mut out = Vec::new();
    for s in sections.iter().skip(1) {
        let end = s.start_beat;
        if end < 16 {
            continue;
        }
        // try 32 then 16 beats before the boundary
        for &len in &[32usize, 16] {
            if end < len {
                continue;
            }
            let a = end - len;
            let seg = &high_db[a..end];
            let n = seg.len() as f32;
            let mx = (n - 1.0) / 2.0;
            let my = seg.iter().sum::<f32>() / n;
            let (mut sxy, mut sxx, mut syy) = (0f32, 0f32, 0f32);
            for (i, y) in seg.iter().enumerate() {
                let dx = i as f32 - mx;
                sxy += dx * (y - my);
                sxx += dx * dx;
                syy += (y - my) * (y - my);
            }
            let slope = sxy / sxx.max(1e-6);
            let r = sxy / (sxx * syy).sqrt().max(1e-6);
            let rise = slope * (n - 1.0);
            if r > 0.7 && rise > 4.0 {
                out.push(Riser { start: beats[a], end: beats[end.min(beats.len() - 1)], rise_db: rise });
                break;
            }
        }
    }
    out
}

fn find_impacts(s: &BeatSync, beats: &[f64], sections: &[Segment]) -> Vec<f64> {
    let nb = beats.len();
    let mut out = Vec::new();
    if nb < 8 {
        return out;
    }
    let thr = percentile(&s.beat_onset, 0.97);
    for i in 2..nb.saturating_sub(1) {
        let pre = 0.5 * (s.loud_db[i - 1] + s.loud_db[i - 2]);
        let jump = s.loud_db[i] - pre;
        let low_jump = s.low_db[i] - 0.5 * (s.low_db[i - 1] + s.low_db[i - 2]);
        let at_boundary = sections.iter().any(|x| (x.start_beat as i64 - i as i64).abs() <= 1);
        if (s.beat_onset[i] >= thr && jump > 3.0) || (at_boundary && (jump > 4.0 || low_jump > 8.0)) {
            out.push(beats[i]);
        }
    }
    out
}

#[doc(hidden)]
/// Test signal: synthetic 128 BPM track: 16-bar intro (hats only), 16-bar groove (kick + bass), 8-bar build
/// (no kick, rising noise riser), 16-bar drop (kick + bass + loud chords), 8-bar outro.
pub fn synth_track(sr: u32) -> (Vec<f32>, f64, f64) {
    let bpm = 128.0;
    let period = 60.0 / bpm;
    let offset = 0.25;
    let bars = [16usize, 16, 8, 16, 8];
    let total_beats: usize = bars.iter().sum::<usize>() * 4;
    let dur = offset + total_beats as f64 * period + 1.0;
    let n = (dur * sr as f64) as usize;
    let mut out = vec![0f32; n * 2];
    let mut rng = 12345u32;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let section_of = |beat: usize| -> usize {
        let mut b = beat / 4;
        for (k, &l) in bars.iter().enumerate() {
            if b < l {
                return k;
            }
            b -= l;
        }
        bars.len() - 1
    };
    let sec_start_beat = |k: usize| bars[..k].iter().sum::<usize>() * 4;
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let bt = (t - offset) / period;
        if bt < 0.0 {
            continue;
        }
        let beat = bt.floor() as usize;
        if beat >= total_beats {
            continue;
        }
        let ph = (bt - beat as f64) * period; // seconds since beat
        let sec = section_of(beat);
        let mut s = 0f32;
        // hats on the off-beat, all sections
        let off = ((bt + 0.5).fract()) * period;
        if off < 0.03 {
            s += 0.06 * noise() * (1.0 - off as f32 / 0.03);
        }
        let kick = matches!(sec, 1 | 3);
        if kick && ph < 0.15 {
            let f = 50.0 + 100.0 * (-ph * 30.0).exp();
            s += 0.8 * ((2.0 * std::f64::consts::PI * f * ph).sin() as f32) * (-ph as f32 * 15.0).exp();
        }
        if kick {
            // sustained bass, sidechained by the kick (ducks on the beat, recovers in ~120 ms)
            let duck = 0.3 + 0.7 * (ph / 0.12).min(1.0) as f32;
            s += 0.25 * duck * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32;
        }
        if sec == 2 {
            // riser: noise growing over the build
            let p = (beat - sec_start_beat(2)) as f32 / 32.0;
            s += 0.05 * (1.0 + 8.0 * p) * noise();
        }
        if sec == 3 {
            // loud chord (A minor), changing every bar
            let root = if (beat / 4) % 2 == 0 { 220.0 } else { 174.6 };
            for m in [1.0, 1.189, 1.498] {
                s += 0.12 * (2.0 * std::f64::consts::PI * root * m * t).sin() as f32;
            }
        }
        if sec == 1 {
            let root = if (beat / 4) % 2 == 0 { 220.0 } else { 196.0 };
            s += 0.05 * (2.0 * std::f64::consts::PI * root * t).sin() as f32;
        }
        out[2 * i] = s;
        out[2 * i + 1] = s;
    }
    (out, bpm, offset)
}

/// One part of a [`synth_arrangement`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SynthPart {
    /// Off-beat hats only, at this level (1 = as quiet as under the groove; 6 = a loud hat intro).
    Hats(f32),
    /// Kick + bass + a quiet chord.
    Groove,
    /// No kick: hats and a noise riser growing over the part.
    Build,
    /// A full stop.
    Silence,
    /// Kick + bass + loud chords.
    Drop,
}

/// Test signal: a 128 BPM stereo track made of `parts` (each a number of **beats**, so a part can
/// start off the bar line), first beat at 0.25 s. Returns (pcm, bpm, offset of the first beat).
#[doc(hidden)]
pub fn synth_arrangement(sr: u32, parts: &[(SynthPart, usize)]) -> (Vec<f32>, f64, f64) {
    let bpm = 128.0;
    let period = 60.0 / bpm;
    let offset = 0.25;
    let total_beats: usize = parts.iter().map(|p| p.1).sum();
    let n = ((offset + total_beats as f64 * period + 1.0) * sr as f64) as usize;
    let mut starts = vec![0usize];
    for p in parts {
        starts.push(starts.last().unwrap() + p.1);
    }
    let mut out = vec![0f32; n * 2];
    let mut rng = 12345u32;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let tau = 2.0 * std::f64::consts::PI;
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let bt = (t - offset) / period;
        if bt < 0.0 || bt >= total_beats as f64 {
            continue;
        }
        let beat = bt.floor() as usize;
        let k = starts.partition_point(|&s| s <= beat) - 1;
        let (part, len) = parts[k];
        let x = ((bt - starts[k] as f64) / len.max(1) as f64) as f32; // 0..1 through the part
        let ph = (bt - beat as f64) * period;
        let mut s = 0f32;
        let hat = |lvl: f32, noise: &mut dyn FnMut() -> f32| {
            let off = (bt + 0.5).fract() * period;
            if off < 0.03 { lvl * 0.06 * noise() * (1.0 - off as f32 / 0.03) } else { 0.0 }
        };
        let kick_bass = || {
            let mut v = 0f32;
            if ph < 0.15 {
                let f = 50.0 + 100.0 * (-ph * 30.0).exp();
                v += 0.8 * ((tau * f * ph).sin() as f32) * (-ph as f32 * 15.0).exp();
            }
            let duck = 0.3 + 0.7 * (ph / 0.12).min(1.0) as f32;
            v + 0.25 * duck * (tau * 55.0 * t).sin() as f32
        };
        match part {
            SynthPart::Silence => {}
            SynthPart::Hats(level) => s += hat(level, &mut noise),
            SynthPart::Groove => {
                s += hat(1.0, &mut noise) + kick_bass();
                let root = if (beat / 4) % 2 == 0 { 220.0 } else { 196.0 };
                s += 0.05 * (tau * root * t).sin() as f32;
            }
            SynthPart::Build => {
                s += hat(1.0, &mut noise) + 0.05 * (1.0 + 8.0 * x) * noise();
            }
            SynthPart::Drop => {
                s += hat(1.0, &mut noise) + kick_bass();
                let root = if (beat / 4) % 2 == 0 { 220.0 } else { 174.6 };
                for m in [1.0, 1.189, 1.498] {
                    s += 0.12 * (tau * root * m * t).sin() as f32;
                }
            }
        }
        out[2 * i] = s;
        out[2 * i + 1] = s;
    }
    (out, bpm, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [songform2] The tempo octave: only a slow given tempo with no form and no backbeat is tried at twice the
    /// tempo, and that is only used with a clear backbeat and a form there.
    #[test]
    fn half_tempo_is_only_corrected_on_evidence() {
        let sec = |kind: SectionKind| Segment { kind, start: 0.0, end: 1.0, start_beat: 0, end_beat: 4, bars: 8, energy: 0.5, low: 0.5, high: 0.5, trend: 0.0, reason: String::new(), cuts: vec![] };
        let an = |bpm: f64, kinds: &[SectionKind], backbeat: [f32; 4]| Analysis { bpm, bpm_input: bpm, bpm_given: true, duration: 240.0, sections: kinds.iter().map(|&k| sec(k)).collect(), backbeat, ..Default::default() };
        use SectionKind::{Chorus, Drop, Intro, Verse};
        // Runnin' Down a Dream as stored (84.95): one long verse, the kick on every given beat
        let stored = an(84.95, &[Intro, Verse, Drop, Verse], [0.19, 0.42, 0.20, 0.44]);
        assert!(half_tempo_suspect(&stored));
        // … at twice the tempo: kick, snare, kick, snare in 90 % of the bars and four choruses
        assert!(double_time_found(&an(169.9, &[Intro, Verse, Chorus, Verse, Chorus, Verse, Chorus, Verse, Chorus], [0.0, 0.91, 0.0, 0.91])));
        // a slow song whose form was found, or with its backbeat on the given beats, is not tried
        assert!(!half_tempo_suspect(&an(84.4, &[Intro, Verse, Chorus, Verse, Chorus, Verse, Chorus], [0.52, 0.12, 0.54, 0.06])));
        assert!(!half_tempo_suspect(&an(82.0, &[Intro, Verse], [0.77, 0.06, 0.80, 0.0])));
        // nor a track at an ordinary tempo, or without a given tempo
        assert!(!half_tempo_suspect(&an(128.0, &[Intro, Verse], [0.2, 0.2, 0.2, 0.2])));
        assert!(!half_tempo_suspect(&Analysis { bpm_given: false, ..an(85.0, &[Intro, Verse], [0.2; 4]) }));
        // twice the tempo without a clear backbeat (busy percussion: 22–28 %), or with one and still no form, is not used
        assert!(!double_time_found(&an(177.2, &[Intro, Chorus, Verse, Chorus], [0.22, 0.24, 0.28, 0.21])));
        assert!(!double_time_found(&an(178.9, &[Intro, Verse, Chorus], [0.01, 0.6, 0.01, 0.6])));
        assert!(!double_time_backbeat(&[0.14, 0.50, 0.16, 0.58]) && double_time_backbeat(&[0.02, 0.73, 0.02, 0.72]));
        // on the caller's grid nothing is ever doubled, and the synthetic track (128 BPM) is left alone off it
        let sr = 22050;
        let (pcm, bpm, offset) = synth_track(sr);
        let a = analyse_with(&pcm, 2, sr, bpm, offset, false, &segment::Options::default());
        assert!(a.tempo_note.is_empty() && (a.bpm - bpm).abs() < 0.5);
        let h = analyse_with(&pcm, 2, sr, bpm / 2.0, offset, true, &segment::Options::default());
        assert!(h.tempo_note.is_empty() && (h.bpm - bpm / 2.0).abs() < 0.01);
    }

    #[test]
    fn synthetic_build_and_drop() {
        let sr = 44100;
        let (pcm, bpm, offset) = synth_track(sr);
        let a = analyse_pcm(&pcm, sr, bpm, offset + 0.01);
        let period = 60.0 / bpm;
        assert!((a.bpm - bpm).abs() < 0.1, "bpm {}", a.bpm);
        let d = (a.beat_offset - offset).rem_euclid(period);
        let d = d.min(period - d);
        assert!(d < 0.03, "offset {} vs {}", a.beat_offset, offset);
        // bar phase: offset is a downbeat
        assert_eq!(a.downbeat_phase, 0, "downbeat phase");
        // boundaries at bars 16, 32, 40, 56
        let want = [16usize, 32, 40, 56];
        let got: Vec<usize> = a.sections.iter().skip(1).map(|s| (s.start_beat - a.downbeat_phase) / 4).collect();
        for w in want {
            assert!(got.iter().any(|&g| (g as i64 - w as i64).abs() <= 1), "missing boundary at bar {w}: {got:?}");
        }
        let kind_at = |bar: f64| a.section_at(offset + (bar * 4.0 + 1.0) * period).map(|s| s.kind);
        assert_eq!(kind_at(48.0), Some(SectionKind::Drop), "{:?}", a.sections);
        assert_eq!(kind_at(36.0), Some(SectionKind::Build), "{:?}", a.sections);
        assert_eq!(kind_at(4.0), Some(SectionKind::Intro), "{:?}", a.sections);
        assert!(!a.risers.is_empty(), "riser not found");
        assert!(a.kicks.len() > 100, "kicks {}", a.kicks.len());
        // impacts at the drop
        let drop_t = offset + 40.0 * 4.0 * period;
        assert!(a.impacts.iter().any(|t| (t - drop_t).abs() < 2.0 * period), "impacts {:?}", a.impacts);
    }

    /// 6 minutes of 44.1 kHz stereo: < 2 s in release on one core (the budget); the debug build
    /// (tests) gets 5× slack. Measured on an M4 Pro: ~0.25 s release.
    #[test]
    fn speed_six_minutes() {
        let sr = 44100;
        let (one, bpm, off) = synth_track(sr);
        let want = 6 * 60 * sr as usize * 2;
        let mut pcm = Vec::with_capacity(want);
        while pcm.len() < want {
            pcm.extend_from_slice(&one[..(want - pcm.len()).min(one.len())]);
        }
        let t = std::time::Instant::now();
        let a = analyse_pcm(&pcm, sr, bpm, off);
        let secs = t.elapsed().as_secs_f64();
        eprintln!("6-minute analysis: {:.0} ms ({} beats, {} sections)", secs * 1000.0, a.beats.len(), a.sections.len());
        let budget = if cfg!(debug_assertions) { 10.0 } else { 2.0 };
        assert!(secs < budget, "analysis took {secs:.2} s");
    }

    #[test]
    fn tempo_estimated_without_bpm() {
        let sr = 44100;
        let (pcm, bpm, _) = synth_track(sr);
        let a = analyse_pcm(&pcm, sr, f64::NAN, 0.0);
        assert!(!a.bpm_given);
        assert!((a.bpm - bpm).abs() < 1.0, "estimated {}", a.bpm);
    }

    /// Per-beat curves for sections given as (bars, loud, low, high) with an optional per-beat shape.
    fn label(parts: &[(usize, &dyn Fn(f32) -> (f32, f32, f32))]) -> Vec<Segment> {
        let (mut loud, mut low, mut high, mut bounds) = (vec![], vec![], vec![], vec![]);
        let mut bar = 0;
        for (bars, f) in parts {
            bounds.push(bar);
            for b in 0..bars * 4 {
                let (l, lo, h) = f(b as f32 / (bars * 4) as f32);
                loud.push(l);
                low.push(lo);
                high.push(h);
            }
            bar += bars;
        }
        let nb = loud.len();
        let beats: Vec<f64> = (0..nb).map(|i| i as f64 * 0.5).collect();
        let bar_beats: Vec<usize> = (0..bar).map(|b| b * 4).collect();
        label_sections(&bounds, &bar_beats, &beats, nb, nb as f64 * 0.5, 0.5, &loud, &low, &high, None)
    }

    /// Sabotage: a half-time bridge that stops dead, then sits at a steady level before the band
    /// comes back in. Before the fix the stop read as rising energy and the bridge became a "build".
    #[test]
    fn half_time_bridge_is_not_a_build() {
        let full = |_: f32| (0.95f32, 0.95f32, 0.92f32);
        let bridge = |x: f32| if x < 0.2 { (0.05f32, 0.0f32, 0.0f32) } else { (0.5, 0.45, 0.8) };
        let s = label(&[(16, &|_| (0.6, 0.7, 0.6)), (8, &full), (6, &bridge), (16, &full), (2, &|_| (0.0, 0.0, 0.0))]);
        let b = s.iter().find(|s| s.start_beat == 96).expect("bridge");
        assert_ne!(b.kind, SectionKind::Build, "{s:#?}");
        assert!(b.reason.contains("no lift"), "{}", b.reason);
    }

    /// Real builds still count: rising energy into a drop, a filter (highs) opening with the bass
    /// out, and a climb that pulls back in its last beat.
    #[test]
    fn rising_sections_into_drops_are_builds() {
        let drop = |_: f32| (1.0f32, 1.0f32, 0.9f32);
        let groove = |_: f32| (0.6f32, 0.8f32, 0.5f32);
        let ramp = |x: f32| (0.3 + 0.4 * x, 0.7f32, 0.3 + 0.5 * x);
        let filter = |x: f32| (0.4f32, 0.2f32, 0.2 + 0.7 * x);
        let pull = |x: f32| if x > 0.94 { (0.1f32, 0.0f32, 0.1f32) } else { (0.3 + 0.5 * x, 0.3, 0.3 + 0.5 * x) };
        for (name, f) in [("ramp", &ramp as &dyn Fn(f32) -> (f32, f32, f32)), ("filter", &filter), ("pull-back", &pull)] {
            let s = label(&[(16, &groove), (8, f), (16, &drop), (16, &groove), (2, &|_| (0.0, 0.0, 0.0))]);
            let b = s.iter().find(|s| s.start_beat == 64).expect("build");
            assert_eq!(b.kind, SectionKind::Build, "{name}: {s:#?}");
        }
    }

    #[test]
    fn analysis_is_deterministic() {
        let sr = 22050;
        let (pcm, bpm, offset) = synth_track(sr);
        let a = analyse_pcm(&pcm, sr, bpm, offset);
        let b = analyse_pcm(&pcm, sr, bpm, offset);
        assert_eq!(a.beats, b.beats);
        assert_eq!(a.sections.len(), b.sections.len());
        assert_eq!(a.kicks, b.kicks);
    }

    #[test]
    fn silence_and_tiny_inputs_dont_panic() {
        let a = analyse_pcm(&[], 44100, 120.0, 0.0);
        assert!(a.beats.is_empty());
        let a = analyse_pcm(&vec![0.0; 44100 * 2 * 3], 44100, 120.0, 0.0);
        assert!(!a.sections.is_empty());
        let a = analyse_pcm(&vec![0.0; 44100 * 2 * 3], 44100, f64::NAN, 0.0);
        assert!(a.bpm.is_finite());
    }
    fn kit(nb: usize, phase: usize, four_on_floor: bool) -> BeatSync {
        // a drum kit per beat: kick on beats 1 and 3 of the bar that starts at `phase`, snare on 2 and 4
        let mut s = BeatSync { low_db: vec![-30.0; nb], mid_db: vec![-30.0; nb], high_db: vec![-30.0; nb], loud_db: vec![-20.0; nb], bands_db: vec![[-30.0; NBANDS]; nb], chroma: vec![[0.29; 12]; nb], flux: vec![0.1; nb], low_flux: vec![0.1; nb], beat_onset: vec![0.5; nb], beat_low_onset: vec![0.5; nb] };
        for i in 0..nb {
            let in_bar = (i + 4 - phase) % 4;
            if four_on_floor || in_bar % 2 == 0 {
                s.low_db[i] = -18.0;
            }
            if in_bar % 2 == 1 {
                s.mid_db[i] = -22.0;
                s.high_db[i] = -24.0;
            }
        }
        s
    }

    /// The backbeat: a bar starts on a kick, not on the snare, even when the track opens with a one-beat
    /// pick-up and every other cue votes for the first beat (Paramore, Miracle).
    #[test]
    fn backbeat_keeps_the_bar_line_off_the_snare() {
        let s = kit(128, 1, false);
        let back = backbeat(&s);
        assert_eq!(backbeat_parity(&back), Some(1), "{back:?}");
        // novelty on beat 0 of every four (the wrong beat), a little on beat 1
        let mut nov = vec![0f32; 128];
        for i in (0..128).step_by(4) {
            nov[i] = 1.0;
            nov[i + 1] = 0.4;
        }
        assert_eq!(downbeat_phase(&s, &nov), 1);
        // a kick on every beat says nothing: the other cues decide as before
        let f = kit(128, 1, true);
        assert_eq!(backbeat_parity(&backbeat(&f)), None);
        assert_eq!(downbeat_phase(&f, &nov), 0);
        // weak evidence (a third of the bars one way, a fifth the other) is no answer either
        assert_eq!(backbeat_parity(&[0.33, 0.2, 0.3, 0.22]), None);
        assert_eq!(backbeat_parity(&[0.45, 0.1, 0.5, 0.05]), Some(0));
    }

}
