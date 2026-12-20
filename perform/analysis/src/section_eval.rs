//! Section evaluation: scoring a section list (any segmenter's) against the hand-labelled anchor set
//! in `perform/analysis/eval/sections_truth/`, and label-free self-checks (form plausibility, energy
//! order, repetition, vocal evidence, stability under perturbation, agreement across versions of a
//! song and across methods). Spec: `perform/SECTIONS_EVAL.md`. Runner: `examples/section_eval.rs`.
//!
//! Evaluation only: nothing here runs in the app. Times are milliseconds on Summit's decode timeline.

use serde::{Deserialize, Serialize};

// ───────────────────────────── types ─────────────────────────────

/// What the lights should be doing: the classes the lighting cost is counted in.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum LClass {
    /// chorus / drop / a full-energy instrumental hook
    Peak,
    /// rising tension that resolves into a peak (riser, snare roll, a lifting pre-chorus)
    Build,
    /// verse / beat-driven intro or outro / mid-energy instrumental
    Groove,
    /// breakdown / quiet bridge / beatless intro or outro
    Low,
    /// (predictions only) an intro or outro whose energy the segmenter does not state: free against
    /// Groove and Low, counted as Groove against Peak and Build
    Edge,
}

impl LClass {
    pub fn as_str(self) -> &'static str {
        match self {
            LClass::Peak => "peak",
            LClass::Build => "build",
            LClass::Groove => "groove",
            LClass::Low => "low",
            LClass::Edge => "edge",
        }
    }
    /// The lighting class of a section label (truth labels and `segments.kind` values).
    pub fn of_label(label: &str) -> LClass {
        match label {
            "chorus" | "drop" => LClass::Peak,
            "build" | "riser" => LClass::Build,
            "break" | "breakdown" | "bridge" => LClass::Low,
            "intro" | "outro" => LClass::Edge,
            _ => LClass::Groove, // verse, prechorus, instrumental, solo, groove, other
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TruthGrid {
    /// where the grid came from: `analyzed` (the stored analysed grid) or `truth-override`
    pub source: String,
    pub bpm: f64,
    pub first_downbeat_ms: f64,
    /// tempo markers `[ms, bpm, beat_in_bar]` of a tempo-mapped grid (empty = constant)
    #[serde(default)]
    pub markers: Vec<(f64, f64, u8)>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TruthSection {
    pub start_ms: f64,
    /// index into `bars_ms` (bar 0 = the grid's first downbeat at or after 0)
    pub start_bar: i64,
    /// intro | verse | prechorus | build | chorus | drop | breakdown | bridge | instrumental | solo | outro
    pub label: String,
    pub lclass: LClass,
    /// a second lighting class that is just as acceptable here (e.g. a full-energy verse: groove or peak)
    #[serde(default)]
    pub alt: Option<LClass>,
    /// the start of this section is not certain: a segmenter need not have it (not counted in recall),
    /// but a boundary there is not a false one either
    #[serde(default)]
    pub uncertain: bool,
    #[serde(default)]
    pub note: String,
    /// `!` in labels.txt: a "drop-like" entry the lights must hit (a chorus entry, the re-entry after a bridge,
    /// the last chorus). Tracks without any use every certain entry into a peak.
    #[serde(default)]
    pub must_hit: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TruthEvent {
    /// riser | stop | fill | pickup
    pub kind: String,
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TruthTrack {
    pub id: i64,
    pub uid: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub genre: String,
    /// song (country/pop/rock: verse–chorus) | hiphop | rnb | disco | house | edm | bass (dnb, dubstep, trap, future bass) | edit
    pub group: String,
    pub path: String,
    pub duration_ms: f64,
    pub grid: TruthGrid,
    /// every downbeat of the grid, ms
    pub bars_ms: Vec<f64>,
    pub sections: Vec<TruthSection>,
    /// where the last section ends (the music's end), ms
    pub end_ms: f64,
    #[serde(default)]
    pub events: Vec<TruthEvent>,
    /// vocal phrases `[start_ms, end_ms]` from the vocal stem (evidence; label-free vocal check)
    #[serde(default)]
    pub vocal_spans_ms: Vec<(f64, f64)>,
    /// high | medium | low: how sure the labelling is overall
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub evidence: String,
    /// songs with several versions share a name here (version-consistency pairs)
    #[serde(default)]
    pub version_group: String,
    /// `evidence` (labelled from plots and stems, not by ear) or `user` (corrected on the review page)
    #[serde(default)]
    pub labelled_by: String,
}

/// A segmenter's section, as the scorer sees it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PredSection {
    pub start_ms: f64,
    pub end_ms: f64,
    pub label: String,
    pub lclass: LClass,
}

impl PredSection {
    pub fn new(start_ms: f64, end_ms: f64, label: &str) -> PredSection {
        PredSection { start_ms, end_ms, label: label.to_string(), lclass: LClass::of_label(label) }
    }
}

/// The sections of a `sections::Analysis` (v3: intro / verse(groove) / build / drop / break / outro).
pub fn from_analysis(a: &crate::sections::Analysis) -> Vec<PredSection> {
    a.sections.iter().map(|s| PredSection::new(s.start * 1000.0, s.end * 1000.0, s.kind.as_str())).collect()
}

/// The truth as a section list (to run the label-free checks on the truth itself).
pub fn truth_as_pred(t: &TruthTrack) -> Vec<PredSection> {
    (0..t.sections.len())
        .map(|i| {
            let s = &t.sections[i];
            let end = t.sections.get(i + 1).map(|n| n.start_ms).unwrap_or(t.end_ms);
            PredSection { start_ms: s.start_ms, end_ms: end, label: s.label.clone(), lclass: s.lclass }
        })
        .collect()
}

// ───────────────────────────── helpers ─────────────────────────────

/// Beat length (ms) at `t` on the truth grid's bars.
pub fn beat_ms_at(bars: &[f64], t: f64, bpm: f64) -> f64 {
    if bars.len() < 2 {
        return 60_000.0 / bpm.max(1.0);
    }
    let i = bars.partition_point(|&b| b <= t).clamp(1, bars.len() - 1);
    (bars[i] - bars[i - 1]) / 4.0
}

/// Nearest bar index and the distance to it (ms).
pub fn nearest_bar(bars: &[f64], t: f64) -> (usize, f64) {
    if bars.is_empty() {
        return (0, f64::INFINITY);
    }
    let i = bars.partition_point(|&b| b < t);
    let mut best = (0usize, f64::INFINITY);
    for k in i.saturating_sub(1)..(i + 1).min(bars.len()) {
        let d = (bars[k] - t).abs();
        if d < best.1 {
            best = (k, d);
        }
    }
    best
}

fn truth_at(t: &TruthTrack, x: f64) -> (LClass, Option<LClass>) {
    let i = t.sections.partition_point(|s| s.start_ms <= x);
    match i.checked_sub(1).and_then(|i| t.sections.get(i)) {
        Some(s) => (s.lclass, s.alt),
        None => (LClass::Low, None),
    }
}

fn class_at(p: &[PredSection], t: f64) -> Option<LClass> {
    p.iter().find(|s| t >= s.start_ms && t < s.end_ms).map(|s| s.lclass)
}

/// Internal boundaries of a section list (every start but the first), ms.
pub fn boundaries(p: &[PredSection]) -> Vec<f64> {
    p.iter().skip(1).map(|s| s.start_ms).collect()
}

/// Seconds-weight of lighting `lit` while the music is `truth` (0 = right). The two worst: a build
/// lit during a chorus/drop, and a drop lit during a breakdown.
pub fn light_weight(truth: LClass, lit: LClass) -> f64 {
    use LClass::*;
    let lit = match (truth, lit) {
        (Groove, Edge) | (Low, Edge) => return 0.0,
        (_, Edge) => Groove,
        (_, l) => l,
    };
    match (truth, lit) {
        (a, b) if a == b => 0.0,
        (Peak, Build) => 1.0,
        (Peak, Low) => 0.8,
        (Peak, Groove) => 0.5,
        (Low, Peak) => 1.0,
        (Low, Build) => 0.5,
        (Low, Groove) => 0.2,
        (Build, Peak) => 0.8,
        (Build, Groove) => 0.4,
        (Build, Low) => 0.3,
        (Groove, Peak) => 0.6,
        (Groove, Build) => 0.5,
        (Groove, Low) => 0.2,
        _ => 0.0,
    }
}

// ───────────────────────────── labelled score ─────────────────────────────

/// The "± 1 beat" window, in beats: *less than* a beat away, i.e. on the right beat. A boundary on
/// the neighbouring beat (a bar line one beat off) is a miss; it is a hit at ± ½ bar.
pub const ON_BEAT: f64 = 0.95;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct HitRate {
    /// truth boundaries (certain ones) with a predicted boundary inside the tolerance
    pub recall: f64,
    /// predicted boundaries with a truth boundary (certain or not) inside the tolerance
    pub precision: f64,
    pub f1: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TrackScore {
    pub n_truth: usize,
    pub n_pred: usize,
    pub hit_1beat: HitRate,
    pub hit_half_bar: HitRate,
    pub hit_1bar: HitRate,
    /// starts of Peak sections (chorus / drop entries) only: the boundary lighting cares most about
    pub peak_entries: usize,
    pub peak_hit_1beat: f64,
    pub peak_hit_1bar: f64,
    /// predicted − truth, in beats, per truth boundary with a prediction within 2 bars (+ = late)
    pub offsets_beats: Vec<f64>,
    pub peak_offsets_beats: Vec<f64>,
    pub mean_offset_beats: f64,
    pub peak_mean_offset_beats: f64,
    /// share of labelled time with the right lighting class (Peak / Build / Groove / Low; Edge free)
    pub acc4: f64,
    /// … in three classes: peak vs build vs low-energy (Groove + Low)
    pub acc3: f64,
    /// recall per truth class: peak, build, low-energy
    pub recall_peak: f64,
    pub recall_build: f64,
    pub recall_low: f64,
    /// seconds lit with the wrong class (any), and weighted by `light_weight`
    pub wrong_s: f64,
    pub cost_s: f64,
    /// weighted seconds per minute of music: the ranking number
    pub cost_per_min: f64,
    /// a build lit while the music is a chorus / drop, seconds
    pub build_in_peak_s: f64,
    /// a peak (drop) lit while the music is low (breakdown) or still building, seconds
    pub peak_in_low_s: f64,
    pub peak_in_build_s: f64,
    /// truth peak lit as groove / low (a missed chorus), seconds
    pub peak_missed_s: f64,
    /// predicted boundaries with no truth boundary within a bar ÷ predicted (false splits)
    pub over_seg: f64,
    /// truth boundaries with no prediction within a bar ÷ truth (missed changes)
    pub under_seg: f64,
    /// predicted ÷ truth section count
    pub seg_ratio: f64,
    pub labelled_s: f64,
    /// the drop-like entries the lights must hit (`must_hit` sections; without any, the certain peak entries),
    /// and how many of them the prediction *lights as an entry into a peak* (a predicted peak that starts there,
    /// after a non-peak) on the right beat / within a bar. Stricter than `peak_hit_*`, which takes any boundary.
    #[serde(default)]
    pub must_entries: usize,
    #[serde(default)]
    pub must_lit_1beat: usize,
    #[serde(default)]
    pub must_lit_1bar: usize,
    /// … and with any predicted boundary there (as `peak_hit_*`, but over the must-hit entries, as counts)
    #[serde(default)]
    pub must_bound_1beat: usize,
    #[serde(default)]
    pub must_bound_1bar: usize,
    /// predicted peak entry − must-hit entry, beats, where one is within 2 bars
    #[serde(default)]
    pub must_offsets_beats: Vec<f64>,
    /// of the time lit as a peak, the share where the truth (or its alternative) is a peak
    #[serde(default)]
    pub precision_peak: f64,
    /// seconds lit as a peak / of truth peak (after the alternative class is applied)
    #[serde(default)]
    pub lit_peak_s: f64,
    #[serde(default)]
    pub truth_peak_s: f64,
}

fn match_count(a: &[f64], b: &[f64], tol: impl Fn(f64) -> f64) -> usize {
    // greedy one-to-one, in time order
    let mut used = vec![false; b.len()];
    let mut n = 0;
    for &x in a {
        let mut best: Option<(usize, f64)> = None;
        for (j, &y) in b.iter().enumerate() {
            let d = (y - x).abs();
            if !used[j] && d <= tol(x) + 1e-6 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                best = Some((j, d));
            }
        }
        if let Some((j, _)) = best {
            used[j] = true;
            n += 1;
        }
    }
    n
}

fn hit_rate(certain: &[f64], all_truth: &[f64], pred: &[f64], tol: &dyn Fn(f64) -> f64) -> HitRate {
    let r = if certain.is_empty() { 1.0 } else { match_count(certain, pred, tol) as f64 / certain.len() as f64 };
    let p = if pred.is_empty() { if certain.is_empty() { 1.0 } else { 0.0 } } else { match_count(pred, all_truth, tol) as f64 / pred.len() as f64 };
    HitRate { recall: r, precision: p, f1: if r + p > 0.0 { 2.0 * r * p / (r + p) } else { 0.0 } }
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

/// Score a section list against a labelled track.
pub fn score_track(t: &TruthTrack, pred: &[PredSection]) -> TrackScore {
    let beat = |x: f64| beat_ms_at(&t.bars_ms, x, t.grid.bpm);
    let all: Vec<f64> = t.sections.iter().skip(1).map(|s| s.start_ms).collect();
    let certain: Vec<f64> = t.sections.iter().skip(1).filter(|s| !s.uncertain).map(|s| s.start_ms).collect();
    let peaks: Vec<f64> = (1..t.sections.len())
        .filter(|&i| t.sections[i].lclass == LClass::Peak && t.sections[i - 1].lclass != LClass::Peak && !t.sections[i].uncertain)
        .map(|i| t.sections[i].start_ms)
        .collect();
    // a prediction's boundaries inside the labelled span only (silence before / after is not judged)
    let t0 = t.sections.first().map(|s| s.start_ms).unwrap_or(0.0);
    let pb: Vec<f64> = boundaries(pred).into_iter().filter(|&x| x > t0 + beat(t0) && x < t.end_ms - beat(t.end_ms)).collect();
    let mut s = TrackScore { n_truth: all.len(), n_pred: pb.len(), peak_entries: peaks.len(), ..Default::default() };
    s.hit_1beat = hit_rate(&certain, &all, &pb, &|x| ON_BEAT * beat(x));
    s.hit_half_bar = hit_rate(&certain, &all, &pb, &|x| 2.05 * beat(x));
    s.hit_1bar = hit_rate(&certain, &all, &pb, &|x| 4.05 * beat(x));
    let near = |x: f64| pb.iter().map(|&p| p - x).min_by(|a, b| a.abs().total_cmp(&b.abs()));
    for &x in &certain {
        if let Some(d) = near(x) {
            if d.abs() <= 8.05 * beat(x) {
                s.offsets_beats.push(d / beat(x));
            }
        }
    }
    let (mut p1, mut p4) = (0, 0);
    for &x in &peaks {
        if let Some(d) = near(x) {
            let b = d / beat(x);
            if b.abs() <= 8.05 {
                s.peak_offsets_beats.push(b);
            }
            p1 += (b.abs() <= ON_BEAT) as usize;
            p4 += (b.abs() <= 4.05) as usize;
        }
    }
    // the must-hit entries, against the predicted entries into a peak
    let flagged: Vec<f64> = t.sections.iter().skip(1).filter(|x| x.must_hit).map(|x| x.start_ms).collect();
    let must = if flagged.is_empty() { peaks.clone() } else { flagged };
    let entries: Vec<f64> = (0..pred.len()).filter(|&j| pred[j].lclass == LClass::Peak && (j == 0 || pred[j - 1].lclass != LClass::Peak)).map(|j| pred[j].start_ms).collect();
    s.must_entries = must.len();
    for &x in &must {
        if let Some(d) = entries.iter().map(|&p| p - x).min_by(|a, b| a.abs().total_cmp(&b.abs())) {
            let b = d / beat(x);
            if b.abs() <= 8.05 {
                s.must_offsets_beats.push(b);
            }
            s.must_lit_1beat += (b.abs() <= ON_BEAT) as usize;
            s.must_lit_1bar += (b.abs() <= 4.05) as usize;
        }
        if let Some(d) = near(x) {
            let b = d / beat(x);
            s.must_bound_1beat += (b.abs() <= ON_BEAT) as usize;
            s.must_bound_1bar += (b.abs() <= 4.05) as usize;
        }
    }
    s.peak_hit_1beat = if peaks.is_empty() { 1.0 } else { p1 as f64 / peaks.len() as f64 };
    s.peak_hit_1bar = if peaks.is_empty() { 1.0 } else { p4 as f64 / peaks.len() as f64 };
    s.mean_offset_beats = mean(&s.offsets_beats);
    s.peak_mean_offset_beats = mean(&s.peak_offsets_beats);
    s.over_seg = if pb.is_empty() { 0.0 } else { 1.0 - match_count(&pb, &all, |x| 4.05 * beat(x)) as f64 / pb.len() as f64 };
    s.under_seg = 1.0 - s.hit_1bar.recall;
    s.seg_ratio = (pb.len() + 1) as f64 / (all.len() + 1) as f64;

    // frames (50 ms) over the labelled span
    let step = 50.0;
    let (mut n, mut ok4, mut ok3) = (0.0, 0.0, 0.0);
    let mut cls = [[0.0f64; 2]; 3]; // [peak, build, low-energy] × [n, right]
    let mut lit_peak_ok = 0.0;
    let mut x = t0 + step / 2.0;
    while x < t.end_ms {
        let (main, alt) = truth_at(t, x);
        let lit = class_at(pred, x).unwrap_or(LClass::Edge);
        // the acceptable class the lighting is closest to
        let tr = match alt {
            Some(a) if light_weight(a, lit) < light_weight(main, lit) => a,
            _ => main,
        };
        let w = light_weight(tr, lit);
        let three = |c: LClass| match c {
            LClass::Peak => 0,
            LClass::Build => 1,
            _ => 2,
        };
        n += 1.0;
        ok4 += (w == 0.0) as u8 as f64;
        let r3 = three(tr) == three(lit) || alt.map(|a| three(a) == three(lit)).unwrap_or(false);
        ok3 += r3 as u8 as f64;
        cls[three(tr)][0] += 1.0;
        cls[three(tr)][1] += r3 as u8 as f64;
        let sec = step / 1000.0;
        if lit == LClass::Peak {
            s.lit_peak_s += sec;
            lit_peak_ok += (main == LClass::Peak || alt == Some(LClass::Peak)) as u8 as f64 * sec;
        }
        if tr == LClass::Peak {
            s.truth_peak_s += sec;
        }
        if w > 0.0 {
            s.wrong_s += sec;
            s.cost_s += w * sec;
        }
        match (tr, lit) {
            (LClass::Peak, LClass::Build) => s.build_in_peak_s += sec,
            (LClass::Low, LClass::Peak) => s.peak_in_low_s += sec,
            (LClass::Build, LClass::Peak) => s.peak_in_build_s += sec,
            (LClass::Peak, LClass::Groove) | (LClass::Peak, LClass::Low) | (LClass::Peak, LClass::Edge) => s.peak_missed_s += sec,
            _ => {}
        }
        x += step;
    }
    let r = |c: [f64; 2]| if c[0] > 0.0 { c[1] / c[0] } else { 1.0 };
    s.acc4 = if n > 0.0 { ok4 / n } else { 0.0 };
    s.acc3 = if n > 0.0 { ok3 / n } else { 0.0 };
    s.recall_peak = r(cls[0]);
    s.recall_build = r(cls[1]);
    s.recall_low = r(cls[2]);
    s.precision_peak = if s.lit_peak_s > 0.0 { lit_peak_ok / s.lit_peak_s } else { 1.0 };
    s.labelled_s = n * step / 1000.0;
    s.cost_per_min = if s.labelled_s > 0.0 { s.cost_s / (s.labelled_s / 60.0) } else { 0.0 };
    s
}

// ───────────────────────────── per-bar audio features (label-free checks) ─────────────────────────────

/// Per-bar evidence, computed once per track from the audio and the grid's bars.
#[derive(Clone, Debug, Default)]
pub struct BarFeatures {
    pub bars_ms: Vec<f64>,
    /// loudness, dB (relative), per bar
    pub loud_db: Vec<f32>,
    /// energy below ~150 Hz, dB, per bar
    pub low_db: Vec<f32>,
    /// z-scored chroma (4 × 12, per beat) + log-band timbre (4 × 12) per bar, unit length
    pub vec: Vec<Vec<f32>>,
}

/// Bar features of interleaved PCM on the given bar lines (ms).
pub fn bar_features(pcm: &[f32], channels: usize, sample_rate: u32, bars_ms: &[f64]) -> BarFeatures {
    use realfft::RealFftPlanner;
    let ch = channels.max(1);
    let dec = (sample_rate as usize / 11_025).max(1);
    let sr = sample_rate as f64 / dec as f64;
    let frames = pcm.len() / ch;
    let mut mono = Vec::with_capacity(frames / dec + 1);
    let mut i = 0;
    while i + dec <= frames {
        let mut a = 0.0f32;
        for k in 0..dec {
            for c in 0..ch {
                a += pcm[(i + k) * ch + c];
            }
        }
        mono.push(a / (dec * ch) as f32);
        i += dec;
    }
    const N: usize = 1024;
    const HOP: usize = 512;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let win: Vec<f32> = (0..N).map(|k| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * k as f32 / N as f32).cos()).collect();
    let hz = |k: usize| k as f64 * sr / N as f64;
    let nb = N / 2 + 1;
    // band map: 12 log bands 40 Hz – 5 kHz, chroma 65 Hz – 2 kHz
    let band_of: Vec<Option<usize>> = (0..nb)
        .map(|k| {
            let f = hz(k);
            if f < 40.0 || f >= 5000.0 {
                None
            } else {
                Some((((f / 40.0).ln() / (5000.0f64 / 40.0).ln()) * 12.0).floor().clamp(0.0, 11.0) as usize)
            }
        })
        .collect();
    let pc_of: Vec<Option<usize>> = (0..nb)
        .map(|k| {
            let f = hz(k);
            if !(65.0..2000.0).contains(&f) {
                None
            } else {
                Some(((12.0 * (f / 440.0).log2() + 69.0).round() as i64).rem_euclid(12) as usize)
            }
        })
        .collect();
    let nbars = bars_ms.len();
    let nbeats = nbars * 4;
    let mut acc = vec![[0.0f64; 26]; nbeats]; // 12 band, 12 chroma, total, low
    let mut cnt = vec![0.0f64; nbeats];
    let mut buf = vec![0.0f32; N];
    let mut spec = fft.make_output_vec();
    let beat_of = |t_ms: f64| -> Option<usize> {
        let b = bars_ms.partition_point(|&x| x <= t_ms);
        if b == 0 {
            return None;
        }
        let b = b - 1;
        let len = if b + 1 < nbars { bars_ms[b + 1] - bars_ms[b] } else if b > 0 { bars_ms[b] - bars_ms[b - 1] } else { 2000.0 };
        let q = ((t_ms - bars_ms[b]) / len * 4.0).floor();
        if q >= 4.0 {
            None
        } else {
            Some(b * 4 + q as usize)
        }
    };
    let mut pos = 0;
    while pos + N <= mono.len() {
        let t_ms = (pos + N / 2) as f64 / sr * 1000.0;
        if let Some(bi) = beat_of(t_ms) {
            for k in 0..N {
                buf[k] = mono[pos + k] * win[k];
            }
            if fft.process(&mut buf, &mut spec).is_ok() {
                let a = &mut acc[bi];
                for k in 1..nb {
                    let p = spec[k].norm_sqr() as f64;
                    a[24] += p;
                    if hz(k) < 150.0 {
                        a[25] += p;
                    }
                    if let Some(b) = band_of[k] {
                        a[b] += p;
                    }
                    if let Some(c) = pc_of[k] {
                        a[12 + c] += p;
                    }
                }
                cnt[bi] += 1.0;
            }
        }
        pos += HOP;
    }
    let db = |p: f64| (10.0 * (p + 1e-12).log10()) as f32;
    let mut f = BarFeatures { bars_ms: bars_ms.to_vec(), ..Default::default() };
    let mut raw: Vec<Vec<f32>> = Vec::with_capacity(nbars);
    for b in 0..nbars {
        let (mut tot, mut low, mut n) = (0.0, 0.0, 0.0);
        let mut v = Vec::with_capacity(96);
        for q in 0..4 {
            let a = &acc[b * 4 + q];
            let c = cnt[b * 4 + q].max(1.0);
            tot += a[24];
            low += a[25];
            n += cnt[b * 4 + q];
            for k in 0..24 {
                v.push(((a[k] / c) * 1e4).ln_1p() as f32);
            }
        }
        f.loud_db.push(db(tot / n.max(1.0)));
        f.low_db.push(db(low / n.max(1.0)));
        raw.push(v);
    }
    // z-score each dimension over the track, then unit length
    if nbars > 0 {
        let d = raw[0].len();
        for k in 0..d {
            let m = raw.iter().map(|v| v[k]).sum::<f32>() / nbars as f32;
            let sd = (raw.iter().map(|v| (v[k] - m).powi(2)).sum::<f32>() / nbars as f32).sqrt().max(1e-6);
            for v in raw.iter_mut() {
                v[k] = (v[k] - m) / sd;
            }
        }
        for v in raw.iter_mut() {
            let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
            v.iter_mut().for_each(|x| *x /= n);
        }
    }
    f.vec = raw;
    f
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * p).round() as usize]
}

/// The class a section list gives each bar (by the bar's midpoint).
fn bar_classes(p: &[PredSection], bars: &[f64]) -> Vec<Option<LClass>> {
    (0..bars.len())
        .map(|i| {
            let end = if i + 1 < bars.len() { bars[i + 1] } else { bars[i] + if i > 0 { bars[i] - bars[i - 1] } else { 2000.0 } };
            class_at(p, (bars[i] + end) / 2.0)
        })
        .collect()
}

fn boundary_bars(p: &[PredSection], bars: &[f64]) -> Vec<usize> {
    boundaries(p).iter().map(|&t| nearest_bar(bars, t).0).filter(|&b| b > 0).collect()
}

// ───────────────────────────── label-free checks ─────────────────────────────

/// One label-free check: `score` in 0..1 (1 = nothing suspicious), `n` = how many things it looked
/// at (0 = the check had nothing to say about this track), and what it flagged.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Check {
    pub score: f64,
    pub n: usize,
    pub flags: Vec<String>,
}

impl Check {
    fn from(pass: usize, n: usize, flags: Vec<String>) -> Check {
        Check { score: if n > 0 { pass as f64 / n as f64 } else { 1.0 }, n, flags }
    }
}

fn mmss(ms: f64) -> String {
    format!("{}:{:04.1}", (ms / 60000.0) as u32, (ms % 60000.0) / 1000.0)
}

/// **Form plausibility** (no audio): boundaries on bar lines; section lengths in whole 4-bar units;
/// no slivers (< 2 bars) ; every build resolves into a peak within a bar; a track over 2½ minutes has
/// at least two peaks; peaks are 10–70 % of the track; no build longer than 24 bars.
pub fn check_form(p: &[PredSection], bars: &[f64], bpm: f64) -> Check {
    let (mut pass, mut n, mut flags) = (0, 0, Vec::new());
    let mut note = |ok: bool, msg: String, pass: &mut usize, n: &mut usize| {
        *n += 1;
        if ok {
            *pass += 1;
        } else if flags.len() < 12 {
            flags.push(msg);
        }
    };
    for (i, s) in p.iter().enumerate() {
        let beat = beat_ms_at(bars, s.start_ms, bpm);
        if i > 0 {
            let (_, d) = nearest_bar(bars, s.start_ms);
            note(d <= 0.25 * beat, format!("{} {} starts off the bar line", mmss(s.start_ms), s.label), &mut pass, &mut n);
        }
        let len_bars = (s.end_ms - s.start_ms) / (4.0 * beat);
        if i > 0 && i + 1 < p.len() {
            let r = len_bars.round();
            note(r >= 2.0, format!("{} {} is {:.1} bars", mmss(s.start_ms), s.label, len_bars), &mut pass, &mut n);
            if r >= 4.0 {
                note((len_bars - r).abs() < 0.13 && (r as i64) % 4 == 0, format!("{} {} is {:.1} bars (not a multiple of 4)", mmss(s.start_ms), s.label, len_bars), &mut pass, &mut n);
            }
        }
        if s.lclass == LClass::Build {
            let next_peak = p.iter().skip(i + 1).find(|x| x.end_ms - x.start_ms > 1.5 * 4.0 * beat || x.lclass == LClass::Peak).map(|x| x.lclass == LClass::Peak).unwrap_or(false);
            note(next_peak, format!("{} build does not lead into a chorus/drop", mmss(s.start_ms)), &mut pass, &mut n);
            note(len_bars <= 24.5, format!("{} build is {:.0} bars long", mmss(s.start_ms), len_bars), &mut pass, &mut n);
        }
    }
    let total: f64 = p.iter().map(|s| s.end_ms - s.start_ms).sum();
    if total > 150_000.0 {
        let mut peaks = 0;
        let mut prev = false;
        for s in p {
            let is = s.lclass == LClass::Peak;
            peaks += (is && !prev) as usize;
            prev = is;
        }
        note(peaks >= 2, format!("{peaks} chorus/drop passage(s) in a {:.0}-minute track", total / 60000.0), &mut pass, &mut n);
        let share = p.iter().filter(|s| s.lclass == LClass::Peak).map(|s| s.end_ms - s.start_ms).sum::<f64>() / total.max(1.0);
        note((0.10..=0.70).contains(&share), format!("chorus/drop is {:.0} % of the track", share * 100.0), &mut pass, &mut n);
    }
    Check::from(pass, n, flags)
}

/// **Energy order** (audio): a bar lit as a peak should not be quiet, a bar lit as low should not be
/// among the loudest, and a peak should be entered on the bar where the loudness + bass step up most
/// (within ± 2 bars): the label-free form of "the lighting drop is on the music's drop".
pub fn check_energy(p: &[PredSection], f: &BarFeatures) -> Check {
    let cls = bar_classes(p, &f.bars_ms);
    let active: Vec<f32> = f.loud_db.iter().copied().filter(|&d| d > percentile(&f.loud_db, 0.95) - 30.0).collect();
    let (p35, p80) = (percentile(&active, 0.35), percentile(&active, 0.80));
    let (mut pass, mut n, mut flags) = (0, 0, Vec::new());
    let (mut quiet_peak, mut loud_low) = (0usize, 0usize);
    for (i, c) in cls.iter().enumerate() {
        match c {
            Some(LClass::Peak) => {
                n += 1;
                if f.loud_db[i] >= p35 - 1.5 {
                    pass += 1
                } else {
                    quiet_peak += 1
                }
            }
            Some(LClass::Low) => {
                n += 1;
                if f.loud_db[i] <= p80 {
                    pass += 1
                } else {
                    loud_low += 1
                }
            }
            _ => {}
        }
    }
    if quiet_peak > 0 {
        flags.push(format!("{quiet_peak} bar(s) lit as chorus/drop are quieter than most of the track"));
    }
    if loud_low > 0 {
        flags.push(format!("{loud_low} bar(s) lit as breakdown are among the loudest"));
    }
    // peak entries on the step
    let step = |b: usize| -> f32 {
        if b < 2 || b + 2 > f.loud_db.len() {
            return f32::MIN;
        }
        let m = |v: &[f32], a: usize| (v[a] + v[a + 1]) / 2.0;
        (m(&f.loud_db, b) - m(&f.loud_db, b - 2)) + 0.5 * (m(&f.low_db, b) - m(&f.low_db, b - 2)).clamp(-20.0, 20.0)
    };
    for i in 1..p.len() {
        if p[i].lclass == LClass::Peak && p[i - 1].lclass != LClass::Peak {
            let b = nearest_bar(&f.bars_ms, p[i].start_ms).0;
            if b < 2 || b + 2 > f.loud_db.len() {
                continue;
            }
            let best = (b.saturating_sub(2)..=(b + 2).min(f.loud_db.len() - 2)).max_by(|&x, &y| step(x).total_cmp(&step(y))).unwrap_or(b);
            // only when there is a clear step somewhere near (≥ 3 dB): otherwise the check is silent
            if step(best) >= 3.0 {
                n += 4;
                if best == b || step(b) >= step(best) - 1.0 {
                    pass += 4;
                } else {
                    flags.push(format!("{} chorus/drop entry: the energy steps up {:+} bar(s) from here", mmss(p[i].start_ms), best as i64 - b as i64));
                }
            }
        }
    }
    Check::from(pass, n, flags)
}

/// **Repetition** (audio): bars that get the same lighting class in different sections should sound
/// more alike than bars of different classes (chorus repeats match each other), and a boundary should
/// sit on the bar where the self-similarity changes most (± 2 bars).
pub fn check_repetition(p: &[PredSection], f: &BarFeatures) -> Check {
    let n = f.vec.len();
    let cls = bar_classes(p, &f.bars_ms);
    let sec_of: Vec<usize> = (0..n)
        .map(|i| {
            let t = f.bars_ms[i] + 1.0;
            p.iter().position(|s| t >= s.start_ms && t < s.end_ms).unwrap_or(usize::MAX)
        })
        .collect();
    let (mut same, mut ns, mut diff, mut nd) = (0.0f64, 0usize, 0.0f64, 0usize);
    let stride = (n / 120).max(1);
    for i in (0..n).step_by(stride) {
        for j in ((i + 1)..n).step_by(stride) {
            let (Some(a), Some(b)) = (cls[i], cls[j]) else { continue };
            if sec_of[i] == sec_of[j] || a == LClass::Edge || b == LClass::Edge {
                continue;
            }
            let s = cosine(&f.vec[i], &f.vec[j]) as f64;
            if a == b {
                same += s;
                ns += 1;
            } else {
                diff += s;
                nd += 1;
            }
        }
    }
    let mut flags = Vec::new();
    let (mut score_sum, mut parts) = (0.0, 0);
    if ns >= 8 && nd >= 8 {
        let sep = same / ns as f64 - diff / nd as f64; // typically 0 (random) … 0.4 (clean)
        score_sum += (0.5 + sep / 0.5).clamp(0.0, 1.0);
        parts += 1;
        if sep < 0.03 {
            flags.push(format!("sections with the same class sound no more alike than different ones (separation {sep:.2})"));
        }
    }
    // boundary on the novelty peak
    let nov = |b: usize| -> f32 {
        let k = 4usize;
        if b < 2 || b + 2 > n {
            return 0.0;
        }
        let (a0, b1) = (b.saturating_sub(k), (b + k).min(n));
        let blk = |r1: std::ops::Range<usize>, r2: std::ops::Range<usize>| {
            let (mut s, mut c) = (0.0, 0);
            for i in r1 {
                for j in r2.clone() {
                    if i != j {
                        s += cosine(&f.vec[i], &f.vec[j]);
                        c += 1;
                    }
                }
            }
            if c > 0 {
                s / c as f32
            } else {
                0.0
            }
        };
        (blk(a0..b, a0..b) + blk(b..b1, b..b1)) / 2.0 - blk(a0..b, b..b1)
    };
    let bb = boundary_bars(p, &f.bars_ms);
    let (mut on, mut tot) = (0, 0);
    for &b in &bb {
        if b < 4 || b + 4 > n {
            continue;
        }
        let best = (b - 2..=b + 2).max_by(|&x, &y| nov(x).total_cmp(&nov(y))).unwrap_or(b);
        tot += 1;
        if best == b || nov(b) >= 0.9 * nov(best) {
            on += 1;
        } else if flags.len() < 10 {
            flags.push(format!("{} boundary: the sound changes most {:+} bar(s) from here", mmss(f.bars_ms[b]), best as i64 - b as i64));
        }
    }
    if tot > 0 {
        score_sum += on as f64 / tot as f64;
        parts += 1;
    }
    Check { score: if parts > 0 { score_sum / parts as f64 } else { 1.0 }, n: ns.min(1) + tot, flags }
}

/// **Vocal evidence**: verses and choruses start where vocal lines start. A vocal entry after ≥ 4 bars
/// without a voice should have a boundary near it (from ½ bar before to 1 bar after: pickups run
/// ahead of the bar line), and so should the point where the voice stops for ≥ 4 bars (± 1 bar).
/// It does not ask the reverse (a boundary needs no vocal change: sections change under a voice).
pub fn check_vocals(p: &[PredSection], spans_ms: &[(f64, f64)], bars: &[f64], bpm: f64) -> Check {
    let (mut pass, mut n, mut flags) = (0, 0, Vec::new());
    if spans_ms.is_empty() {
        return Check { score: 1.0, n: 0, flags };
    }
    let bs = boundaries(p);
    let (first, last) = (p.first().map(|s| s.start_ms).unwrap_or(0.0), p.last().map(|s| s.end_ms).unwrap_or(f64::MAX));
    for (i, &(s, e)) in spans_ms.iter().enumerate() {
        let beat = beat_ms_at(bars, s, bpm);
        let gap_before = if i == 0 { s - first } else { s - spans_ms[i - 1].1 };
        let gap_after = spans_ms.get(i + 1).map(|n| n.0 - e).unwrap_or(last - e);
        if gap_before >= 16.0 * beat && s > first + 8.0 * beat {
            n += 1;
            if bs.iter().any(|&b| b >= s - 2.0 * beat && b <= s + 4.0 * beat) {
                pass += 1;
            } else if flags.len() < 10 {
                flags.push(format!("{} the vocal comes in after {:.0} bars without one, and no section starts there", mmss(s), gap_before / (4.0 * beat)));
            }
        }
        if gap_after >= 16.0 * beat && e < last - 8.0 * beat {
            n += 1;
            if bs.iter().any(|&b| (b - e).abs() <= 4.0 * beat) {
                pass += 1;
            } else if flags.len() < 10 {
                flags.push(format!("{} the vocal stops for {:.0} bars, and no section starts there", mmss(e), gap_after / (4.0 * beat)));
            }
        }
    }
    Check::from(pass, n, flags)
}

/// How alike two section lists are: boundary F1 at ± 1 beat / ± 1 bar (of `beat_ms`) and the share of
/// time with the same lighting class. For **stability** (the same segmenter on perturbed audio, times
/// mapped back) and for **agreement** between two independent segmenters.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Agreement {
    pub f1_1beat: f64,
    pub f1_1bar: f64,
    pub same_class: f64,
    /// boundaries of `a` with none of `b` within a bar, and the reverse (ms): what to review
    pub only_a_ms: Vec<f64>,
    pub only_b_ms: Vec<f64>,
}

pub fn agreement(a: &[PredSection], b: &[PredSection], beat_ms: f64) -> Agreement {
    let (ba, bb) = (boundaries(a), boundaries(b));
    let f1 = |tol: f64| {
        if ba.is_empty() && bb.is_empty() {
            return 1.0;
        }
        let m = match_count(&ba, &bb, |_| tol) as f64;
        let (r, p) = (m / ba.len().max(1) as f64, m / bb.len().max(1) as f64);
        if r + p > 0.0 {
            2.0 * r * p / (r + p)
        } else {
            0.0
        }
    };
    let far = |x: &[f64], y: &[f64]| x.iter().copied().filter(|&t| !y.iter().any(|&u| (u - t).abs() <= 4.05 * beat_ms)).collect::<Vec<_>>();
    let end = a.last().map(|s| s.end_ms).unwrap_or(0.0).min(b.last().map(|s| s.end_ms).unwrap_or(0.0));
    let start = a.first().map(|s| s.start_ms).unwrap_or(0.0).max(b.first().map(|s| s.start_ms).unwrap_or(0.0));
    let (mut n, mut same) = (0.0, 0.0);
    let mut t = start + 25.0;
    while t < end {
        if let (Some(x), Some(y)) = (class_at(a, t), class_at(b, t)) {
            n += 1.0;
            same += (light_weight(x, y) == 0.0 || light_weight(y, x) == 0.0) as u8 as f64;
        }
        t += 50.0;
    }
    Agreement { f1_1beat: f1(ON_BEAT * beat_ms), f1_1bar: f1(4.05 * beat_ms), same_class: if n > 0.0 { same / n } else { 1.0 }, only_a_ms: far(&ba, &bb), only_b_ms: far(&bb, &ba) }
}

/// Map a section list's times (`t → t * scale + shift_ms`): to bring the analysis of perturbed audio
/// (trimmed, sped up) back onto the original timeline.
pub fn map_times(p: &[PredSection], scale: f64, shift_ms: f64) -> Vec<PredSection> {
    p.iter().map(|s| PredSection { start_ms: s.start_ms * scale + shift_ms, end_ms: s.end_ms * scale + shift_ms, label: s.label.clone(), lclass: s.lclass }).collect()
}

// ───────────────────────────── versions of one song ─────────────────────────────

/// Which bar of version B each bar of version A matches (the same music: original vs extended vs
/// edit vs instrumental), from the bar features of both: for every bar of A, the offset `d` (in bars)
/// for which bars `i-2..=i+2` of A are most like bars `i+d-2..=i+d+2` of B; `None` below `min_sim`.
/// Needs the two versions at the same tempo (bar for bar); edits and extensions change `d`.
pub fn align_versions(a: &BarFeatures, b: &BarFeatures, min_sim: f32) -> Vec<Option<(usize, f32)>> {
    let (na, nb) = (a.vec.len(), b.vec.len());
    let sim = |i: usize, j: usize| cosine(&a.vec[i], &b.vec[j]);
    let mut prev: Option<usize> = None;
    (0..na)
        .map(|i| {
            let mut best: Option<(usize, f32)> = None;
            for j in 0..nb {
                let (mut s, mut c) = (0.0, 0);
                for k in -2i64..=2 {
                    let (ii, jj) = (i as i64 + k, j as i64 + k);
                    if ii >= 0 && jj >= 0 && (ii as usize) < na && (jj as usize) < nb {
                        s += sim(ii as usize, jj as usize);
                        c += 1;
                    }
                }
                if c >= 3 {
                    let m = s / c as f32;
                    if best.map(|(_, bs)| m > bs).unwrap_or(true) {
                        best = Some((j, m));
                    }
                }
            }
            // repeats (chorus 1 / chorus 2) match equally well: stay on the previous bar's diagonal
            // when it is as good as the best (within 0.03)
            if let (Some(pj), Some((_, bs))) = (prev, best) {
                let j = pj + 1;
                if j < nb {
                    let (mut s, mut c) = (0.0, 0);
                    for k in -2i64..=2 {
                        let (ii, jj) = (i as i64 + k, j as i64 + k);
                        if ii >= 0 && jj >= 0 && (ii as usize) < na && (jj as usize) < nb {
                            s += sim(ii as usize, jj as usize);
                            c += 1;
                        }
                    }
                    if c >= 3 && s / c as f32 >= bs - 0.03 {
                        best = Some((j, s / c as f32));
                    }
                }
            }
            let m = best.filter(|&(_, s)| s >= min_sim);
            prev = m.map(|x| x.0);
            m
        })
        .collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct VersionCheck {
    /// share of A's bars with a confident match in B
    pub coverage: f64,
    /// mean similarity of the matched bars: how far to trust this pair
    pub confidence: f64,
    /// boundaries of A inside a matched stretch that B also has within one bar, and the reverse
    pub boundary_agree: f64,
    pub n_boundaries: usize,
    /// matched bars with the same lighting class in both
    pub class_agree: f64,
    pub flags: Vec<String>,
}

/// **Version consistency**: the same music in two versions should get the same boundaries and classes.
pub fn check_versions(pa: &[PredSection], fa: &BarFeatures, pb: &[PredSection], fb: &BarFeatures, min_sim: f32) -> VersionCheck {
    let map = align_versions(fa, fb, min_sim);
    let matched: Vec<(usize, usize, f32)> = map.iter().enumerate().filter_map(|(i, m)| m.map(|(j, s)| (i, j, s))).collect();
    let mut v = VersionCheck { coverage: matched.len() as f64 / map.len().max(1) as f64, ..Default::default() };
    if matched.is_empty() {
        return v;
    }
    v.confidence = matched.iter().map(|m| m.2 as f64).sum::<f64>() / matched.len() as f64;
    let (ca, cb) = (bar_classes(pa, &fa.bars_ms), bar_classes(pb, &fb.bars_ms));
    let (mut same, mut n) = (0, 0);
    for &(i, j, _) in &matched {
        if let (Some(x), Some(y)) = (ca[i], cb[j]) {
            n += 1;
            same += (light_weight(x, y) == 0.0 || light_weight(y, x) == 0.0) as usize;
        }
    }
    v.class_agree = if n > 0 { same as f64 / n as f64 } else { 1.0 };
    let (ba, bb) = (boundary_bars(pa, &fa.bars_ms), boundary_bars(pb, &fb.bars_ms));
    let (mut agree, mut tot) = (0, 0);
    // A → B: a boundary at bar i where bars i-1 and i map with the same offset (inside a shared stretch)
    for &i in &ba {
        if i == 0 || i >= map.len() {
            continue;
        }
        if let (Some((j0, _)), Some((j1, _))) = (map[i - 1], map[i]) {
            if j1 == j0 + 1 {
                tot += 1;
                if bb.iter().any(|&j| (j as i64 - j1 as i64).abs() <= 1) {
                    agree += 1;
                } else if v.flags.len() < 8 {
                    v.flags.push(format!("A has a boundary at {} (bar {i}); B has none at the same music ({}, bar {j1})", mmss(fa.bars_ms[i]), mmss(fb.bars_ms[j1])));
                }
            }
        }
    }
    // B → A through the inverse of the matched stretches
    for &j in &bb {
        if let Some(&(i, _, _)) = matched.iter().find(|m| m.1 == j) {
            if i > 0 && map[i - 1].map(|m| m.0 + 1 == j).unwrap_or(false) {
                tot += 1;
                if ba.iter().any(|&x| (x as i64 - i as i64).abs() <= 1) {
                    agree += 1;
                } else if v.flags.len() < 8 {
                    v.flags.push(format!("B has a boundary at {} (bar {j}); A has none at the same music ({}, bar {i})", mmss(fb.bars_ms[j]), mmss(fa.bars_ms[i])));
                }
            }
        }
    }
    v.n_boundaries = tot;
    v.boundary_agree = if tot > 0 { agree as f64 / tot as f64 } else { 1.0 };
    v
}

// ───────────────────────────── perturbations (stability) ─────────────────────────────

/// Audio perturbations a segmenter's boundaries should survive. Each returns the new PCM, and
/// `(scale, shift_ms)` to map the perturbed analysis back (`t_orig = t * scale + shift_ms`), and the
/// factor on the BPM and the new first downbeat (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Perturb {
    /// −6 dB
    Gain,
    /// a tilt EQ: about +4 dB above 2 kHz
    Eq,
    /// the first bar cut off (the grid moves with it)
    TrimBar,
    /// 2 % faster by resampling (tempo and pitch)
    Speed,
}

pub struct Perturbed {
    pub samples: Vec<f32>,
    pub bpm: f64,
    pub first_downbeat_ms: f64,
    pub scale: f64,
    pub shift_ms: f64,
}

pub fn perturb(kind: Perturb, pcm: &[f32], channels: usize, sample_rate: u32, bpm: f64, first_downbeat_ms: f64) -> Perturbed {
    let ch = channels.max(1);
    match kind {
        Perturb::Gain => Perturbed { samples: pcm.iter().map(|x| x * 0.5).collect(), bpm, first_downbeat_ms, scale: 1.0, shift_ms: 0.0 },
        Perturb::Eq => {
            // y = x + g * highpass(x), one-pole at 2 kHz, g = 0.6 (≈ +4 dB up high)
            let a = (-2.0 * std::f64::consts::PI * 2000.0 / sample_rate as f64).exp() as f32;
            let mut lp = vec![0.0f32; ch];
            let mut out = Vec::with_capacity(pcm.len());
            for (i, &x) in pcm.iter().enumerate() {
                let c = i % ch;
                lp[c] = a * lp[c] + (1.0 - a) * x;
                out.push((x + 0.6 * (x - lp[c])) * 0.7);
            }
            Perturbed { samples: out, bpm, first_downbeat_ms, scale: 1.0, shift_ms: 0.0 }
        }
        Perturb::TrimBar => {
            let bar_ms = 4.0 * 60_000.0 / bpm.max(1.0);
            let cut_ms = first_downbeat_ms + bar_ms;
            let cut = ((cut_ms / 1000.0 * sample_rate as f64).round() as usize).min(pcm.len() / ch) * ch;
            let real_ms = (cut / ch) as f64 / sample_rate as f64 * 1000.0;
            Perturbed { samples: pcm[cut..].to_vec(), bpm, first_downbeat_ms: cut_ms - real_ms, scale: 1.0, shift_ms: real_ms }
        }
        Perturb::Speed => {
            let r = 1.02f64;
            let frames = pcm.len() / ch;
            let n = (frames as f64 / r) as usize;
            let mut out = Vec::with_capacity(n * ch);
            for i in 0..n {
                let x = i as f64 * r;
                let (i0, fr) = (x as usize, (x - x.floor()) as f32);
                let i1 = (i0 + 1).min(frames - 1);
                for c in 0..ch {
                    out.push(pcm[i0 * ch + c] * (1.0 - fr) + pcm[i1 * ch + c] * fr);
                }
            }
            Perturbed { samples: out, bpm: bpm * r, first_downbeat_ms: first_downbeat_ms / r, scale: r, shift_ms: 0.0 }
        }
    }
}
