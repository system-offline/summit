//! Section segmenter "dsp4": the structure of a track from bar-synchronous features, repetition
//! and vocals, labelled for lighting. A child module of `sections` (it reads that module's frame
//! and beat features), selected with [`set_algo`] / the `sections_algo` setting; `sections` v3
//! stays the default until the coordinator picks one.
//!
//! 1. **Bar features** on the grid's bars ([`Engine::new`]): chroma kept beat by beat (4 × 12, so a
//!    bar's chord movement is part of it), timbre (12 MFCC of the 24-band log spectrum), band
//!    energies, onset density, kick regularity and vocal presence (spans from `vocals`: the stem
//!    detector's when the app has them, else the mix model's).
//! 2. **Structure:** two bar × bar self-similarity matrices (harmony, timbre + energy); checkerboard
//!    novelty at 2, 4 and 8 bars; energy / bass / vocal steps; repetition stripes of the
//!    path-enhanced lag matrix (a repeat that starts or stops marks a boundary on both copies).
//! 3. **Boundaries** on bar lines by dynamic programming: the sum of the evidence on the chosen
//!    bars, a price per section, and a mild bonus for 4- / 8-bar lengths (strong evidence wins).
//!    Then 1–2 bar pull-backs / fills before a lift become their own short section, so a build
//!    ends on the bar the next section starts.
//! 4. **Form:** club form (four-on-the-floor, bass drop-outs, long, little singing) or song form
//!    (verse / chorus), then labels (`label.rs`): intro, verse, pre-chorus, chorus, build, drop,
//!    break, bridge, solo, interlude, outro. They map onto `SectionKind` for the show generator.
//! 5. **Self-check** without labels (`label.rs`): per section, how well the label fits what was
//!    measured (same-label sections alike, vocals where the label needs them, a clear boundary at
//!    each end), and per track whether the form is plausible. Stored as the section's confidence.
//!
//! All of it runs on ≤ ~400 bars: a few ms after the shared STFT (see perform/SECTIONS_EVAL.md).

mod label;

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

use super::{percentile, BeatSync, Boundary, SectionKind, Segment, NBANDS};
use crate::vocals::VocalSpan;

// ------------------------------------------------------------------ the switch

/// Which section segmenter `sections::analyse_*` runs (the `sections_algo` setting).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Algo {
    /// `sections.rs` v3 (novelty peaks on the 8-bar grid, energy labels). Development only.
    V3,
    /// This module alone. Development only.
    Dsp4,
    /// [fuse] The default: v3 and dsp4 fused, with the structure model where the track's stems are at hand
    /// (`sections::fuse`, perform/SECTIONS_EVAL.md "auto").
    #[default]
    Auto,
    /// [fuse] "Analysis": the fusion of v3 and dsp4 only; the structure model is never asked.
    Analysis,
    /// [fuse] "Model": the structure model decides wherever it can run; the fusion of v3 and dsp4 elsewhere.
    Model,
}

impl Algo {
    pub fn as_str(self) -> &'static str {
        match self {
            Algo::V3 => "v3",
            Algo::Dsp4 => "dsp4",
            Algo::Auto => "auto",
            Algo::Analysis => "analysis",
            Algo::Model => "model",
        }
    }
    /// From the `sections_algo` setting / `SUMMIT_SECTIONS_ALGO` ("auto" | "analysis" | "model"; "v3" and
    /// "dsp4" for development; "dsp" and "ml" are the names an earlier build stored).
    pub fn parse(s: &str) -> Option<Algo> {
        match s.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "auto" | "fused" => Some(Algo::Auto),
            "analysis" | "dsp" => Some(Algo::Analysis),
            "model" | "ml" => Some(Algo::Model),
            "v3" | "sections" | "3" => Some(Algo::V3),
            "dsp4" | "segment" | "4" => Some(Algo::Dsp4),
            _ => None,
        }
    }
    /// The fused family (sections come from `sections::fuse`).
    pub fn fused(self) -> bool {
        matches!(self, Algo::Auto | Algo::Analysis | Algo::Model)
    }
    /// Whether the structure model's output is used when the caller can give it.
    pub fn wants_model(self) -> bool {
        matches!(self, Algo::Auto | Algo::Model)
    }
    /// Added to the "structure" analyzer's version, so tracks analysed under another choice are queued again.
    pub fn version_offset(self) -> u32 {
        match self {
            Algo::V3 => 0,
            Algo::Dsp4 => VERSION_OFFSET,
            Algo::Auto => 2 * VERSION_OFFSET,
            Algo::Analysis => 3 * VERSION_OFFSET,
            Algo::Model => 4 * VERSION_OFFSET,
        }
    }
}

/// 0 = not set (then `SUMMIT_SECTIONS_ALGO`, then auto); else 1 + the variant.
static ALGO: AtomicU8 = AtomicU8::new(0);
const ALGOS: [Algo; 5] = [Algo::V3, Algo::Dsp4, Algo::Auto, Algo::Analysis, Algo::Model];

/// Pick the segmenter for the whole process (the app calls this from its `sections_algo` setting).
pub fn set_algo(a: Algo) {
    ALGO.store(1 + ALGOS.iter().position(|x| *x == a).unwrap_or(2) as u8, Ordering::Relaxed);
}

/// The segmenter in force: [`set_algo`], else the `SUMMIT_SECTIONS_ALGO` environment variable, else auto.
pub fn algo() -> Algo {
    match ALGO.load(Ordering::Relaxed) {
        0 => std::env::var("SUMMIT_SECTIONS_ALGO").ok().and_then(|s| Algo::parse(&s)).unwrap_or_default(),
        k => ALGOS[(k - 1) as usize % ALGOS.len()],
    }
}

/// Options for one analysis (`sections::analyse_with`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// None = the process-wide choice ([`algo`]).
    pub algo: Option<Algo>,
    /// Vocal spans the caller already has (the stem detector's are best). None = dsp4 runs the mix
    /// detector on the audio itself.
    pub vocals: Option<&'a [VocalSpan]>,
    /// [fuse] The structure model's frames for this track, when the caller has them (the fused family uses
    /// them when the choice [`Algo::wants_model`]).
    pub model: Option<&'a crate::sections_ml::ModelFrames>,
    /// [fuse] The deck's bar lines (seconds) when they are not the analysis' own (a tempo-mapped grid): the
    /// fused sections start on these.
    pub bars: Option<&'a [f64]>,
}

// ------------------------------------------------------------------ output

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    /// Verse / chorus (country, pop, rock, most vocal music).
    #[default]
    Song,
    /// Intro / build / drop / break (house, techno, EDM, DJ edits).
    Club,
}

/// The lighting function of a section: finer than `SectionKind` (which it maps onto).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Function {
    Intro,
    #[default]
    Verse,
    PreChorus,
    Chorus,
    Build,
    Drop,
    Break,
    Bridge,
    Solo,
    Interlude,
    Outro,
}

impl Function {
    pub fn as_str(self) -> &'static str {
        match self {
            Function::Intro => "intro",
            Function::Verse => "verse",
            Function::PreChorus => "pre_chorus",
            Function::Chorus => "chorus",
            Function::Build => "build",
            Function::Drop => "drop",
            Function::Break => "break",
            Function::Bridge => "bridge",
            Function::Solo => "solo",
            Function::Interlude => "interlude",
            Function::Outro => "outro",
        }
    }
    /// The `segments.kind` the show generator sees.
    pub fn kind(self) -> SectionKind {
        match self {
            Function::Intro => SectionKind::Intro,
            Function::Verse | Function::Interlude => SectionKind::Verse,
            Function::PreChorus | Function::Build => SectionKind::Build,
            Function::Chorus => SectionKind::Chorus,
            Function::Drop => SectionKind::Drop,
            Function::Break => SectionKind::Break,
            Function::Bridge | Function::Solo => SectionKind::Bridge,
            Function::Outro => SectionKind::Outro,
        }
    }
}

/// Per section (same order as `Analysis::sections`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SectionInfo {
    pub function: Function,
    /// 0..1, the label-free self-check: how well the label fits the measurements.
    pub confidence: f32,
    /// What the self-check found ("vocals 82%; like the other choruses 0.71 vs 0.22; …").
    pub checks: String,
    /// Sections with the same letter repeat each other (harmony and timbre). 'A' is the first.
    pub group: char,
    /// Share of the section's bars with a voice, 0..1.
    pub vocal: f32,
    /// Mean similarity (−1..1) to the other sections with this label, and to the rest.
    pub like_same: f32,
    pub like_other: f32,
}

/// What dsp4 adds to `Analysis` (`Analysis::segmenter`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub algo: String,
    pub form: Form,
    /// > 0 = club form; the further from 0 the surer.
    pub form_score: f32,
    pub form_why: String,
    /// What the form decision measured: kick on every beat, bass-out share, voice share, minutes,
    /// bass-less intro/outro (÷ 32 bars), top-energy bars without a voice, level dip, BPM.
    #[serde(default)]
    pub form_features: Vec<f32>,
    pub sections: Vec<SectionInfo>,
    /// 0..1: the track-level self-check (mean section confidence × form plausibility).
    pub self_check: f32,
    /// Form plausibility 0..1 and what was odd ("no chorus found", …).
    pub plausibility: f32,
    pub plausibility_why: String,
    /// "stem" | "mix" | "given" | "none".
    pub vocal_source: String,
    /// Share of the track with a voice.
    pub vocal_coverage: f32,
    /// Time in this module (ms; the vocal detector separately).
    pub elapsed_ms: f64,
    pub vocals_ms: f64,
}

/// A boundary's novelty is measured against "a typical section change of this track" (this
/// percentile of the per-bar novelty: about the 12th strongest bar line of a 4-minute track).
const NOV_PCT: f32 = 0.90;
/// The smallest level step (energy + bass, 0..2) that counts as a full step.
const STEP_LO: f32 = 0.25;
/// What a section start must be worth (evidence units) to be made.
const PRICE: f32 = 0.45;
/// Added to the "structure" analyzer's version when dsp4 makes the sections.
pub const VERSION_OFFSET: u32 = 1000;

// ------------------------------------------------------------------ engine

pub(super) struct Input<'a> {
    pub sync: &'a BeatSync,
    pub beats: &'a [f64],
    pub bar_beats: &'a [usize],
    pub duration: f64,
    /// Per beat, 0..1 (`normalise_pct` of the band levels).
    pub low: &'a [f32],
    pub high: &'a [f32],
    pub loud: &'a [f32],
    pub vocals: Option<&'a [VocalSpan]>,
}

const CH: usize = 48;
const TB: usize = 16;

/// Evidence for a boundary on a bar line, by source (all 0..1).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Evidence {
    pub n2: f32,
    pub n4: f32,
    pub n8: f32,
    /// Signed steps (after − before), 4 bars each side (2 for the voice).
    pub dloud: f32,
    pub dlow: f32,
    pub dvoc: f32,
    /// Repeats that start or stop here.
    pub rep: f32,
    /// The sharp level step (energy + bass), 0..1.
    pub step: f32,
    pub total: f32,
}

pub(super) struct Engine {
    pub n: usize,
    pub nb: usize,
    pub duration: f64,
    pub beats: Vec<f64>,
    pub bar_beats: Vec<usize>,
    /// Per bar, 0..1.
    pub e: Vec<f32>,
    pub l: Vec<f32>,
    pub h: Vec<f32>,
    pub flux: Vec<f32>,
    /// How full the arrangement is, dB against the track's usual bar (level, mids, highs): a chorus is
    /// fuller than its verse even where the master is as loud (guitars and backing voices fill the mids,
    /// crashes and open hats the top).
    pub full: Vec<f32>,
    pub voc: Vec<f32>,
    /// Kick on every beat: weakest / strongest low onset of the bar's beats, 0..1.
    pub kick4: Vec<f32>,
    /// Self-similarity, n × n: harmony, timbre + energy.
    pub sc: Vec<f32>,
    pub st: Vec<f32>,
    pub ev: Vec<Evidence>,
    pub has_vocals: bool,
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b.iter()) {
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    ab / (aa.sqrt() * bb.sqrt() + 1e-9)
}

/// Per bar: how full the arrangement is, in dB against the median of the track's body (bars above a
/// quarter of its level range): 0.3 × the level of the whole band range, 0.4 × the mids (about 300 Hz–1.6 kHz:
/// guitars, keys, stacked voices), 0.3 × the top (above about 2.5 kHz: cymbals, distortion). On the labelled
/// songs a chorus sits 1–4 dB over its verse on this, where the loudness differs by a fraction of a dB.
pub(super) fn fullness(bands_db: &[[f32; NBANDS]], bar_beats: &[usize], nb: usize, e: &[f32]) -> Vec<f32> {
    let n = bar_beats.len();
    let mut parts = vec![[0f32; 3]; n];
    for j in 0..n {
        let (a, b) = (bar_beats[j], (bar_beats[j] + 4).min(nb));
        let mut bands = [0f32; NBANDS];
        for i in a..b {
            for k in 0..NBANDS {
                bands[k] += bands_db[i][k].max(-80.0) / (b - a).max(1) as f32;
            }
        }
        let total = 10.0 * bands.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>().max(1e-9).log10();
        let mid = bands[8..16].iter().sum::<f32>() / 8.0;
        let top = bands[18..].iter().sum::<f32>() / (NBANDS - 18) as f32;
        parts[j] = [total, mid, top];
    }
    let body: Vec<usize> = (0..n).filter(|&j| e[j] > 0.25).collect();
    if body.len() < 4 {
        return vec![0.0; n];
    }
    let med = |k: usize| percentile(&body.iter().map(|&j| parts[j][k]).collect::<Vec<_>>(), 0.5);
    let m = [med(0), med(1), med(2)];
    parts.iter().map(|p| (0.3 * (p[0] - m[0]) + 0.4 * (p[1] - m[1]) + 0.3 * (p[2] - m[2])).clamp(-30.0, 12.0)).collect()
}

impl Engine {
    pub fn new(inp: &Input<'_>) -> Engine {
        let nb = inp.beats.len().min(inp.loud.len());
        let bar_beats: Vec<usize> = inp.bar_beats.iter().cloned().filter(|&b| b < nb).collect();
        let n = bar_beats.len();
        let span = |j: usize| (bar_beats[j], (bar_beats[j] + 4).min(nb));
        let bar_mean = |v: &[f32]| -> Vec<f32> { (0..n).map(|j| mean(&v[span(j).0..span(j).1])).collect() };
        let (e, l, h) = (bar_mean(inp.loud), bar_mean(inp.low), bar_mean(inp.high));
        let mut flux = bar_mean(&inp.sync.flux);
        let top = percentile(&flux, 0.95).max(1e-9);
        flux.iter_mut().for_each(|x| *x = (*x / top).min(1.5));
        let kick4: Vec<f32> = (0..n)
            .map(|j| {
                let (a, b) = span(j);
                if b - a < 4 {
                    return 0.0;
                }
                let o = &inp.sync.beat_low_onset[a..b];
                let (mn, mx) = o.iter().fold((f32::MAX, 0f32), |(mn, mx), &x| (mn.min(x), mx.max(x)));
                if mx > 1e-9 { mn / mx } else { 0.0 }
            })
            .collect();
        // vocals per bar: the share of the bar a span covers, weighted by its kind and confidence
        let mut voc = vec![0f32; n];
        if let Some(spans) = inp.vocals {
            for j in 0..n {
                let t0 = inp.beats[bar_beats[j]];
                let t1 = bar_beats.get(j + 1).map(|&b| inp.beats[b]).unwrap_or(inp.duration).max(t0 + 1e-3);
                let mut c = 0f64;
                for s in spans {
                    let (a, b) = (s.start_ms / 1000.0, s.end_ms / 1000.0);
                    let ov = (b.min(t1) - a.max(t0)).max(0.0);
                    c += ov * (s.kind.weight() as f64) * (0.5 + 0.5 * s.confidence as f64);
                }
                voc[j] = (c / (t1 - t0)).min(1.0) as f32;
            }
        }
        // harmony: the bar's four beat chromas in order, minus the track's mean chroma
        let mut mean_ch = [0f32; 12];
        for c in inp.sync.chroma.iter().take(nb) {
            for k in 0..12 {
                mean_ch[k] += c[k] / nb.max(1) as f32;
            }
        }
        let mut chroma = vec![[0f32; CH]; n];
        for j in 0..n {
            let (a, b) = span(j);
            for (q, i) in (a..b).enumerate() {
                for k in 0..12 {
                    chroma[j][q * 12 + k] = inp.sync.chroma[i][k] - mean_ch[k];
                }
            }
        }
        // timbre: 12 MFCC (DCT-II of the bar's mean log band spectrum, c1..c12) + 4 levels, z-scored
        let mut timb = vec![[0f32; TB]; n];
        for j in 0..n {
            let (a, b) = span(j);
            let mut bands = [0f32; NBANDS];
            for i in a..b {
                for k in 0..NBANDS {
                    bands[k] += inp.sync.bands_db[i][k].max(-80.0) / (b - a).max(1) as f32;
                }
            }
            for c in 0..12 {
                let mut s = 0f32;
                for (k, v) in bands.iter().enumerate() {
                    s += v * (std::f32::consts::PI * (c + 1) as f32 * (k as f32 + 0.5) / NBANDS as f32).cos();
                }
                timb[j][c] = s;
            }
            timb[j][12] = e[j];
            timb[j][13] = l[j];
            timb[j][14] = h[j];
            timb[j][15] = flux[j];
        }
        for c in 0..TB {
            let col: Vec<f32> = timb.iter().map(|t| t[c]).collect();
            // robust: the median and the spread of the middle of the track, so a silent tail or a
            // quiet intro doesn't squeeze everything else together; clamped at ±3
            let m = percentile(&col, 0.5);
            let sd = ((percentile(&col, 0.9) - percentile(&col, 0.1)) / 2.56).max(1e-4);
            // the four levels count double: a section is first of all a change of energy
            let w = if c >= 12 { 2.0 } else { 1.0 };
            for t in timb.iter_mut() {
                t[c] = w * ((t[c] - m) / sd).clamp(-3.0, 3.0);
            }
        }
        let mut sc = vec![0f32; n * n];
        let mut st = vec![0f32; n * n];
        // timbre distances, then a similarity whose scale follows the track: the closest quarter of
        // all bar pairs count as "the same sound" (within limits, so a track that never changes
        // doesn't get structure invented, and one with a silent half isn't all "different")
        let mut d2s = vec![0f32; n * n];
        let mut sample: Vec<f32> = Vec::with_capacity(n * n / 6 + 1);
        for i in 0..n {
            for j in (i + 1)..n {
                let d2: f32 = timb[i].iter().zip(timb[j].iter()).map(|(x, y)| (x - y) * (x - y)).sum();
                d2s[i * n + j] = d2;
                if (i + j) % 3 == 0 {
                    sample.push(d2);
                }
            }
        }
        let scale = percentile(&sample, 0.25).clamp(6.0, 2.0 * TB as f32);
        for i in 0..n {
            for j in i..n {
                let c = cosine(&chroma[i], &chroma[j]);
                let t = 2.0 * (-0.5 * d2s[i * n + j] / scale).exp() - 1.0;
                sc[i * n + j] = c;
                sc[j * n + i] = c;
                st[i * n + j] = t;
                st[j * n + i] = t;
            }
        }
        let full = fullness(&inp.sync.bands_db, &bar_beats, nb, &e);
        let mut eng = Engine { n, nb, duration: inp.duration, beats: inp.beats.to_vec(), bar_beats, e, l, h, flux, full, voc, kick4, sc, st, ev: vec![], has_vocals: inp.vocals.is_some() };
        eng.ev = eng.evidence();
        if DEBUG.load(Ordering::Relaxed) {
            let d = Debug {
                bars: eng.bar_beats.iter().map(|&b| eng.beats[b]).collect(),
                e: eng.e.clone(),
                l: eng.l.clone(),
                h: eng.h.clone(),
                voc: eng.voc.clone(),
                kick4: eng.kick4.clone(),
                evidence: eng.ev.iter().map(|x| [x.total, x.n2, x.n4, x.n8, x.dloud, x.dlow, x.dvoc, x.rep]).collect(),
                sc: eng.sc.clone(),
                st: eng.st.clone(),
                chroma: chroma.iter().map(|c| c.to_vec()).collect(),
                flux: eng.flux.clone(),
                bands: (0..n)
                    .map(|j| {
                        let (a, b) = (eng.bar_beats[j], (eng.bar_beats[j] + 4).min(nb));
                        (0..NBANDS).map(|k| (a..b).map(|i| inp.sync.bands_db[i][k].max(-80.0)).sum::<f32>() / (b - a).max(1) as f32).collect()
                    })
                    .collect(),
            };
            LAST.with(|l| *l.borrow_mut() = Some(d));
        }
        eng
    }

    #[inline]
    pub fn s_c(&self, i: usize, j: usize) -> f32 {
        self.sc[i * self.n + j]
    }
    #[inline]
    pub fn s_t(&self, i: usize, j: usize) -> f32 {
        self.st[i * self.n + j]
    }

    /// Checkerboard novelty on bar line `b` with `w` bars each side: the two sides are each alike
    /// and unlike each other. A one-bar fill before a change scores low on its own bar (the bars
    /// after it are not alike), so the peak is the bar the new section starts.
    fn checker(&self, m: &[f32], b: usize, w: usize) -> f32 {
        let n = self.n;
        if b < 2 || b + 2 > n {
            return 0.0;
        }
        let (a0, a1) = (b.saturating_sub(w), (b + w).min(n));
        let (mut wi, mut nwi, mut cr, mut ncr) = (0f32, 0f32, 0f32, 0f32);
        for i in a0..a1 {
            for j in (i + 1)..a1 {
                let v = m[i * n + j];
                if (i < b) == (j < b) {
                    wi += v;
                    nwi += 1.0;
                } else {
                    cr += v;
                    ncr += 1.0;
                }
            }
        }
        // short sides (near the ends of the track) count for less
        let full = ((b - a0).min(a1 - b) as f32 / w as f32).sqrt();
        (wi / nwi.max(1.0) - cr / ncr.max(1.0)).max(0.0) * full
    }

    /// Path-enhanced harmony similarity of bars `i..i+4` and `i+lag..i+lag+4`.
    pub fn repeat_at(&self, i: usize, lag: usize) -> f32 {
        if i + lag + 4 > self.n {
            return -1.0;
        }
        (0..4).map(|k| self.s_c(i + k, i + lag + k)).sum::<f32>() / 4.0
    }

    fn evidence(&self) -> Vec<Evidence> {
        let n = self.n;
        let mut ev = vec![Evidence::default(); n + 1];
        if n < 8 {
            return ev;
        }
        // harmony and timbre each get their own novelty (a chorus may differ from its verse in
        // only one of them); the stronger one counts, normalised within the track with a floor so
        // a track without structure in one of them doesn't get its noise scaled up
        let nov = |w: usize| -> Vec<f32> {
            let mut c: Vec<f32> = (0..n).map(|b| self.checker(&self.sc, b, w)).collect();
            let mut t: Vec<f32> = (0..n).map(|b| self.checker(&self.st, b, w)).collect();
            for (v, floor) in [(&mut c, 0.12f32), (&mut t, 0.30f32)] {
                // "a typical section change of this track": about its 12th strongest bar line, not its
                // strongest (an intro or a breakdown would dwarf every verse → chorus change)
                let top = percentile(v, NOV_PCT).max(floor);
                v.iter_mut().for_each(|x| *x = (*x / top).min(1.0));
            }
            (0..n).map(|b| c[b].max(t[b]) * 0.8 + c[b].min(t[b]) * 0.2).collect()
        };
        let (n2, n4, n8) = (nov(2), nov(4), nov(8));
        // repetition: stripes of the lag matrix (≥ 4 consecutive starts, so ≥ 8 bars alike); their
        // ends are boundaries on both copies
        let mut rep = vec![0f32; n + 1];
        const THR: f32 = 0.55;
        for lag in 4..n.saturating_sub(4) {
            let mut run = 0usize;
            for i in 0..=(n - lag - 4) {
                let hit = self.repeat_at(i, lag) >= THR;
                if hit {
                    run += 1;
                }
                let last = i == n - lag - 4;
                if (!hit || last) && run > 0 {
                    let end = if hit { i + 1 } else { i }; // one past the last start
                    let start = end - run;
                    if run >= 4 {
                        for b in [start, start + lag, end + 3, end + 3 + lag] {
                            if b <= n {
                                rep[b] += 1.0;
                            }
                        }
                    }
                    run = 0;
                }
            }
        }
        // a loop-based track repeats at every lag: count relative to the track's own level
        let top = percentile(&rep, 0.97).max(3.0);
        rep.iter_mut().for_each(|x| *x = (*x / top).min(1.0));
        let side = |v: &[f32], b: usize, w: usize| -> f32 {
            let (a0, a1) = (b.saturating_sub(w), (b + w).min(n));
            if a0 == b || a1 == b {
                return 0.0;
            }
            mean(&v[b..a1]) - mean(&v[a0..b])
        };
        let twos: Vec<f32> = (1..n).map(|b| (side(&self.e, b, 2) + side(&self.l, b, 2)).abs()).collect();
        let step_top = percentile(&twos, 0.95).clamp(STEP_LO, 0.5);
        for b in 1..n {
            let x = &mut ev[b];
            x.n2 = n2[b];
            x.n4 = n4[b];
            x.n8 = n8[b];
            x.dloud = side(&self.e, b, 4);
            x.dlow = side(&self.l, b, 4);
            x.dvoc = side(&self.voc, b, 2);
            x.rep = rep[b];
            // the level step, sharp: two bars each side, and this bar against the one before (when
            // they agree), so the evidence peaks on the bar of the change and not beside it
            let two = side(&self.e, b, 2) + side(&self.l, b, 2);
            let one = self.e[b] + self.l[b] - self.e[b - 1] - self.l[b - 1];
            x.step = ((0.6 * two.abs() + if one * two > 0.0 { 0.4 * one.abs() } else { 0.0 }) / step_top).min(1.0);
            let v1 = self.voc[b] - self.voc[b - 1];
            let voice = 0.5 * x.dvoc.abs() + if v1 * x.dvoc > 0.0 { 0.5 * v1.abs() } else { 0.0 };
            x.total = 0.25 * x.n2 + 0.25 * x.n4 + 0.15 * x.n8 + 0.45 * x.step + 0.30 * voice.min(1.0) + 0.20 * x.rep;
        }
        ev
    }

    /// Section starts (bars, without bar 0), by dynamic programming, plus the short pull-backs.
    pub fn boundaries(&self) -> Vec<usize> {
        let n = self.n;
        if n < 8 {
            return vec![];
        }
        const MIN: usize = 4;
        const PHASE_SHARE: f32 = 0.5;
        const PHASE_BONUS: f32 = 0.12;
        let prior = |len: usize| -> f32 {
            if len % 8 == 0 {
                0.07
            } else if len % 4 == 0 {
                0.04
            } else if len % 2 == 0 {
                0.0
            } else {
                -0.05
            }
        };
        // a boundary must be the best bar of its neighbourhood: evidence minus what the bars beside it have
        let score: Vec<f32> = (0..=n)
            .map(|b| {
                if b == 0 || b >= n {
                    return 0.0;
                }
                let around = self.ev[b - 1].total.max(self.ev.get(b + 1).map_or(0.0, |x| x.total));
                self.ev[b].total - 0.35 * (around - self.ev[b].total).max(0.0)
            })
            .collect();
        let dp = |score: &[f32]| -> Vec<usize> {
        let mut best = vec![f32::MIN; n + 1];
            let mut from = vec![0usize; n + 1];
            best[0] = 0.0;
            for b in 1..=n {
                for a in 0..b {
                    let len = b - a;
                    // the first and the last section may be short (a pickup, a tail)
                    if len < MIN && a != 0 && b != n {
                        continue;
                    }
                    if len < 2 && b != n {
                        continue;
                    }
                    if best[a] == f32::MIN {
                        continue;
                    }
                    let v = best[a] + if b < n { score[b] - PRICE } else { 0.0 } + if a == 0 || b == n { 0.0 } else { prior(len) };
                    if v > best[b] {
                        best[b] = v;
                        from[b] = a;
                    }
                }
            }
            let mut out = vec![];
            let mut b = n;
            while b > 0 {
                b = from[b];
                if b > 0 {
                    out.push(b);
                }
            }
            out.reverse();
            out
        };
        let mut out = dp(&score);
        // The 4-bar phase most of the evidence sits on (sections of a song start every 4 or 8 bars
        // from the same origin): a second pass prefers it, and a bar next to an on-phase bar with
        // comparable evidence loses to it (the fill or pick-up bar before a chorus is not its start).
        // Strong evidence off the phase still wins.
        let mut w = [0f32; 4];
        for &b in &out {
            w[b % 4] += self.ev[b].total;
        }
        let total: f32 = w.iter().sum();
        let phase = (0..4).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap_or(0);
        let mut on_phase: Option<usize> = None;
        if total > 0.0 && w[phase] >= PHASE_SHARE * total && out.len() >= 4 {
            on_phase = Some(phase);
            let score2: Vec<f32> = (0..=n)
                .map(|b| {
                    if b == 0 || b >= n {
                        0.0
                    } else if b % 4 == phase {
                        score[b] + PHASE_BONUS
                    } else {
                        let near = [b - 1, b + 1].into_iter().filter(|x| x % 4 == phase && *x < n).map(|x| self.ev[x].total).fold(0f32, f32::max);
                        score[b] - if near >= 0.6 * self.ev[b].total { PHASE_BONUS } else { 0.0 }
                    }
                })
                .collect();
            out = dp(&score2);
        }
        // pull-backs: 1–2 bars where the bass or the level is taken out before a lift. Both ends are
        // section starts (the pull-back is its own short section and ends on the bar of the lift),
        // whichever of them the pass above picked.
        for b in 6..n.saturating_sub(1) {
            let Some(k) = self.pullback(b) else { continue };
            // (with a 4-bar phase established, a lift one bar off it is left to the pass above)
            if on_phase.is_some_and(|p| b % 4 != p && ((b + 1) % 4 == p || (b + 3) % 4 == p)) {
                continue;
            }
            if self.ev[b].total < PRICE && !out.iter().any(|&x| x + k + 1 >= b && x <= b + 1) {
                continue;
            }
            out.retain(|&x| x + k + 1 < b || x > b + 1 || x == b || x + k == b);
            out.push(b);
            out.push(b - k);
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Bars (1 or 2) right before bar `b` that pull back (bass or level out) before a section
    /// that comes in at least as strong as the bars before the pull-back.
    pub fn pullback(&self, b: usize) -> Option<usize> {
        if b < 6 || b + 2 > self.n {
            return None;
        }
        let after = (mean(&self.l[b..(b + 2).min(self.n)]), mean(&self.e[b..(b + 2).min(self.n)]));
        for k in [2usize, 1] {
            let s = b - k;
            let gap = (mean(&self.l[s..b]), mean(&self.e[s..b]));
            let before = (mean(&self.l[s - 4..s]), mean(&self.e[s - 4..s]));
            let bass_out = gap.0 < before.0 - 0.30 && gap.0 < after.0 - 0.30;
            let level_out = gap.1 < before.1 - 0.22 && gap.1 < after.1 - 0.22;
            // every bar of the pull-back is pulled back (else it's the shorter one)
            let each = (s..b).all(|j| self.l[j] < before.0 - 0.2 || self.e[j] < before.1 - 0.15);
            if (bass_out || level_out) && each && after.1 >= before.1 - 0.1 && self.changes_across(s, b) {
                return Some(k);
            }
        }
        None
    }

    /// The 4 bars before `s` and the 4 bars from `b` are different music (level, bass, voice or
    /// sound): a fill at the end of a phrase, with the same groove on both sides, is not a section.
    fn changes_across(&self, s: usize, b: usize) -> bool {
        let (a0, b1) = (s.saturating_sub(4), (b + 4).min(self.n));
        if a0 == s || b == b1 {
            return false;
        }
        let d = |v: &[f32]| (mean(&v[b..b1]) - mean(&v[a0..s])).abs();
        if d(&self.e) > 0.12 || d(&self.l) > 0.15 || d(&self.voc) > 0.5 {
            return true;
        }
        let (mut cross, mut nc, mut within, mut nw) = (0f32, 0f32, 0f32, 0f32);
        for i in a0..s {
            for j in b..b1 {
                cross += self.s_t(i, j);
                nc += 1.0;
            }
            for j in (i + 1)..s {
                within += self.s_t(i, j);
                nw += 1.0;
            }
        }
        within / nw.max(1.0) - cross / nc.max(1.0) > 0.3
    }

    /// Why a section starts on bar `b`, and how sure (0..1).
    pub fn describe(&self, b: usize) -> (f32, String) {
        let Some(x) = self.ev.get(b).copied() else { return (0.0, String::new()) };
        if b == 0 || b >= self.n {
            return (0.0, String::new());
        }
        let around = self.ev[b - 1].total.max(self.ev.get(b + 1).map_or(0.0, |y| y.total));
        let sharp = if x.total > 1e-6 { ((x.total - around) / x.total).clamp(0.0, 1.0) } else { 0.0 };
        let strength = (x.total / 0.9).min(1.0);
        let mut conf = 0.6 * strength + 0.4 * sharp;
        let mut why: Vec<String> = vec![];
        let scale = [(x.n2, "2"), (x.n4, "4"), (x.n8, "8")].into_iter().fold((0f32, ""), |a, b| if b.0 > a.0 { b } else { a });
        if scale.0 >= 0.35 {
            why.push(format!("harmony and timbre change here ({:.0}% at the {}-bar scale)", scale.0 * 100.0, scale.1));
        }
        let pct = |v: f32| format!("{:+.0}%", v * 100.0);
        match (x.dlow, x.dloud) {
            (l, d) if l > 0.25 && d > 0.1 => why.push(format!("the bass and the energy come in (bass {}, energy {})", pct(l), pct(d))),
            (l, _) if l > 0.25 => why.push(format!("the bass comes in ({})", pct(l))),
            (l, d) if l < -0.25 && d < -0.1 => why.push(format!("the bass and the energy drop out (bass {}, energy {})", pct(l), pct(d))),
            (l, _) if l < -0.25 => why.push(format!("the bass drops out ({})", pct(l))),
            (_, d) if d > 0.12 => why.push(format!("the energy jumps ({})", pct(d))),
            (_, d) if d < -0.12 => why.push(format!("the energy falls ({})", pct(d))),
            _ => {}
        }
        if x.dvoc > 0.35 {
            why.push("the voice comes in".into());
        } else if x.dvoc < -0.35 {
            why.push("the voice stops".into());
        }
        if x.rep >= 0.34 {
            why.push("a repeated passage starts or ends here".into());
        }
        if let Some(k) = self.pullback(b) {
            why.push(format!("after a {k}-bar pull-back"));
            conf = conf.max(0.7);
        }
        if b + 2 < self.n && self.pullback(b + 1).is_some() || self.pullback(b + 2).is_some_and(|k| k == 2) {
            why.push("start of the pull-back before the next section".into());
            conf = conf.max(0.6);
        }
        if why.is_empty() {
            why.push("weak change: placed by the 4- / 8-bar length prior".into());
            conf = conf.min(0.3);
        }
        (conf.clamp(0.0, 1.0), why.join("; "))
    }

    pub fn boundary_info(&self, sections: &[Segment]) -> Vec<Boundary> {
        let mut out = vec![];
        for (i, s) in sections.iter().enumerate().skip(1) {
            let Some(bar) = self.bar_beats.iter().position(|&b| b == s.start_beat) else { continue };
            let (confidence, mut why) = self.describe(bar);
            let prev_bar = self.bar_beats.iter().position(|&b| b == sections[i - 1].start_beat).unwrap_or(0);
            let len = bar - prev_bar;
            let on_phrase = len % 8 == 0;
            why += &format!("; {len} bars after the last section start");
            out.push(Boundary { time: s.start, beat: s.start_beat, bar, confidence, moved_bars: 0, on_phrase, drop1: false, why });
        }
        out
    }
}

/// Run the mix vocal detector (when the caller has no spans), returning (spans, source, ms).
pub(super) fn vocals_for(pcm: &[f32], channels: usize, sample_rate: u32, given: Option<&[VocalSpan]>) -> (Vec<VocalSpan>, &'static str, f64) {
    if let Some(v) = given {
        let src = if v.iter().any(|s| s.source == crate::vocals::VocalSource::Stem) { "stem" } else { "given" };
        return (v.to_vec(), src, 0.0);
    }
    let t0 = std::time::Instant::now();
    let v = crate::vocals::detect_mix(crate::PcmView { sample_rate, channels: channels as u16, samples: pcm }, false);
    (v.spans, "mix", t0.elapsed().as_secs_f64() * 1000.0)
}

pub(super) use label::label;

// ------------------------------------------------------------------ debug (the lab's plots)

/// Bar-level internals of the last dsp4 run on this thread (when [`set_debug`] is on).
#[derive(Clone, Debug, Default)]
pub struct Debug {
    /// Bar start times (s).
    pub bars: Vec<f64>,
    pub e: Vec<f32>,
    pub l: Vec<f32>,
    pub h: Vec<f32>,
    pub voc: Vec<f32>,
    pub kick4: Vec<f32>,
    /// Per bar line: total, n2, n4, n8, dloud, dlow, dvoc, rep.
    pub evidence: Vec<[f32; 8]>,
    /// n × n similarity: harmony, timbre.
    pub sc: Vec<f32>,
    pub st: Vec<f32>,
    /// Per bar: 4 beats × 12 pitch classes, minus the track's mean chroma (to compare two versions of a song).
    pub chroma: Vec<Vec<f32>>,
    /// Per bar: onset density (0..1.5) and the mean level of the 24 log bands, dB.
    pub flux: Vec<f32>,
    pub bands: Vec<Vec<f32>>,
}

static DEBUG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! {
    static LAST: std::cell::RefCell<Option<Debug>> = const { std::cell::RefCell::new(None) };
}

pub fn set_debug(on: bool) {
    DEBUG.store(on, Ordering::Relaxed);
}

pub fn take_debug() -> Option<Debug> {
    LAST.with(|l| l.borrow_mut().take())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fullness: at the same overall level, bars with the mids and the top filled in (guitars, cymbals) are
    /// fuller than bars that are all bass.
    #[test]
    fn fullness_tells_a_full_arrangement_at_equal_level() {
        let nb = 64;
        let mut bands = vec![[-40.0f32; NBANDS]; nb];
        for (i, b) in bands.iter_mut().enumerate() {
            let chorus = (i / 4) % 4 >= 2; // bars 2 and 3 of every four
            for (k, x) in b.iter_mut().enumerate() {
                *x = match (chorus, k) {
                    (false, 0..=5) => -10.0,
                    (false, _) => -34.0,
                    // (a little less bass, so the total level is the same within half a dB)
                    (true, 0..=5) => -10.4,
                    (true, 8..=15) => -29.0,
                    (true, _) => -31.0,
                };
            }
        }
        let total = |i: usize| 10.0 * bands[i].iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>().log10();
        assert!((total(0) - total(8)).abs() < 0.5, "{} vs {}", total(0), total(8));
        let bar_beats: Vec<usize> = (0..nb / 4).map(|j| j * 4).collect();
        let f = fullness(&bands, &bar_beats, nb, &vec![0.8; nb / 4]);
        assert!(f[2] - f[0] > 2.0 && f[3] - f[1] > 2.0, "{f:?}");
        // too little music to say: zeros
        assert!(fullness(&bands, &bar_beats[..2], nb, &[0.8, 0.8]).iter().all(|x| *x == 0.0));
    }
}
