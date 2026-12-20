//! Sections from the music structure model ("ml"): the model's boundary and function activations, decoded on
//! the track's bar lines and labelled for lighting with the stems' levels. A post-pass over a
//! [`sections::Analysis`]: it replaces `sections` and `boundaries` and leaves the rest (grid, curves, events,
//! Drop 1) as the DSP analysis made them. See perform/ml/SECTIONS_MODELS.md.
//!
//! This crate does not run the model: the app hands in [`ModelFrames`] (made by `summit_ml::allin1` from the
//! track's four stems) through a [`SectionModel`] provider. Without one, or when it fails, the DSP sections
//! stay and the reason is kept ([`Report::fallback`]).
//!
//! Decoding:
//! 1. **Evidence per bar line:** the largest boundary activation within half a bar of it.
//! 2. **Boundaries** by dynamic programming over the bar lines: the sum of (evidence − price) of the chosen
//!    lines plus a small bonus for sections of 4 or 8 bars (so of two neighbouring lines with similar evidence,
//!    the one that keeps the phrase wins: the model often fires on a vocal pick-up one bar early). A line
//!    below the price is never chosen.
//! 3. **Function** of each section: the largest mean probability (intro, outro, break, bridge, inst, solo,
//!    verse, chorus; start / end = silence).
//! 4. **Lighting kind** from the function and what the stems play: a chorus or instrumental with drums and
//!    bass is a peak (`Chorus`, or `Drop` when nobody sings); the same function without drums is a `Break`
//!    (a remix's breakdown under the chorus vocal); a verse without drums or bass is a `Break` too.
//! 5. **Builds:** the model has no "build". Before each peak, the bars where the bass is out (10 dB under the
//!    peak's first bars) are the candidates; the build starts where the drums come in without the bass, or
//!    where the level starts to climb, or it is the 1–2 bar pull-back right before the peak. It always ends on
//!    the peak's bar line.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::sections::{Analysis, Boundary, SectionKind, Segment};

pub const LABELS: [&str; 10] = ["start", "end", "intro", "outro", "break", "bridge", "inst", "solo", "verse", "chorus"];
const NL: usize = LABELS.len();
/// Stem order in [`ModelFrames::stems_db`].
pub const BASS: usize = 0;
pub const DRUMS: usize = 1;
pub const OTHER: usize = 2;
pub const VOCALS: usize = 3;

/// What the structure model says about a track, per frame.
#[derive(Clone, Debug, Default)]
pub struct ModelFrames {
    /// Frames per second (100).
    pub fps: f64,
    /// Section-boundary activation 0..1.
    pub boundary: Vec<f32>,
    /// `frames × 10` probabilities over [`LABELS`], row-major.
    pub function: Vec<f32>,
    /// `frames × 4` stem levels in dB (bass, drums, other, vocals; any common reference).
    pub stems_db: Vec<f32>,
    /// What made it, for the "why" view: e.g. "All-In-One (8 folds)".
    pub model: String,
    /// Where the stems came from ("cache" / "separated") and the time spent, for the "why" view.
    pub stems_source: String,
    pub stems_ms: f64,
    pub model_ms: f64,
}

impl ModelFrames {
    pub fn frames(&self) -> usize {
        self.boundary.len()
    }
}

impl ModelFrames {
    /// A compact copy (about 20 bytes a frame: boundary u16, functions u8, stem levels in 0.01 dB): the lab's
    /// cache of model output (`sections_cache`), so decoders can be compared without running the model again.
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = self.frames();
        let mut o = Vec::with_capacity(16 + n * (2 + NL + 8));
        o.extend_from_slice(b"SMF1");
        o.extend_from_slice(&(self.fps as f32).to_le_bytes());
        o.extend_from_slice(&(n as u32).to_le_bytes());
        for f in 0..n {
            o.extend_from_slice(&((self.boundary[f].clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes());
            o.extend(self.function[f * NL..(f + 1) * NL].iter().map(|&x| (x.clamp(0.0, 1.0) * 255.0).round() as u8));
            for k in 0..4 {
                o.extend_from_slice(&((self.stems_db[f * 4 + k] * 100.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
        o
    }

    pub fn from_bytes(b: &[u8]) -> Option<ModelFrames> {
        if b.len() < 12 || &b[..4] != b"SMF1" {
            return None;
        }
        let fps = f32::from_le_bytes(b[4..8].try_into().ok()?) as f64;
        let n = u32::from_le_bytes(b[8..12].try_into().ok()?) as usize;
        let row = 2 + NL + 8;
        if b.len() != 12 + n * row {
            return None;
        }
        let mut m = ModelFrames { fps, model: "All-In-One (cached)".into(), stems_source: "cache".into(), ..Default::default() };
        for r in b[12..].chunks_exact(row) {
            m.boundary.push(u16::from_le_bytes([r[0], r[1]]) as f32 / 65535.0);
            m.function.extend(r[2..2 + NL].iter().map(|&x| x as f32 / 255.0));
            for k in 0..4 {
                m.stems_db.push(i16::from_le_bytes([r[2 + NL + 2 * k], r[3 + NL + 2 * k]]) as f32 / 100.0);
            }
        }
        Some(m)
    }
}

/// What a caller lets the provider do to get a track's stems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stems {
    /// Only the track's prepared stems (the stems cache): the library queue. Never separates.
    Cached,
    /// Prepared stems, else a separation now (seconds of GPU): a track loaded on a deck, a show being made.
    Separate,
}

/// Why the model's output is not there for a track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unavailable {
    pub why: String,
    /// It would run with [`Stems::Separate`]: the track gets the model's sections when it is loaded on a deck
    /// or a show is made for it.
    pub later: bool,
}

/// Gives the model's output for a track: the file (to find cached stems), its decoded audio, and whether it
/// may separate.
pub type SectionModel = Arc<dyn Fn(&Path, crate::PcmView<'_>, Stems) -> Result<ModelFrames, Unavailable> + Send + Sync>;

// ------------------------------------------------------------------ the provider

static PROVIDER: std::sync::RwLock<Option<SectionModel>> = std::sync::RwLock::new(None);

/// The app's model runner (`perform_ffi` registers it). None = no model.
pub fn set_provider(p: Option<SectionModel>) {
    *PROVIDER.write().unwrap() = p;
}

pub fn provider() -> Option<SectionModel> {
    PROVIDER.read().unwrap().clone()
}

thread_local! {
    static ALLOW: std::cell::Cell<Stems> = const { std::cell::Cell::new(Stems::Cached) };
}

/// Run `f` with this thread's analyses allowed to separate stems for the model (`Stems::Separate`): one track
/// the user is about to play or make a show for. Everything else (the library queue) only uses prepared stems.
pub fn with_stems<R>(allow: Stems, f: impl FnOnce() -> R) -> R {
    let was = ALLOW.with(|c| c.replace(allow));
    let r = f();
    ALLOW.with(|c| c.set(was));
    r
}

pub fn allowed() -> Stems {
    ALLOW.with(|c| c.get())
}

thread_local! {
    static STAGE: std::cell::RefCell<Option<Box<dyn Fn(&str)>>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` with `cb` told what the provider is doing on this thread ("stems": separating the track's stems,
/// "model": the structure model is listening), so a job can show it (the show generator's progress line).
pub fn with_stage<R>(cb: impl Fn(&str) + 'static, f: impl FnOnce() -> R) -> R {
    let was = STAGE.with(|c| c.replace(Some(Box::new(cb))));
    let r = f();
    STAGE.with(|c| *c.borrow_mut() = was);
    r
}

/// The provider says what it is doing (no-op without a listener).
pub fn stage(name: &str) {
    STAGE.with(|c| {
        if let Some(cb) = c.borrow().as_ref() {
            cb(name)
        }
    });
}

/// The model's frames for a track when the section choice wants them (`segment::Algo::wants_model`) and the
/// provider can give them under this thread's [`allowed`] policy; else why not.
pub fn fetch(algo: crate::sections::segment::Algo, path: Option<&Path>, pcm: crate::PcmView<'_>) -> Result<ModelFrames, Unavailable> {
    if !algo.wants_model() {
        return Err(Unavailable { why: "Sections is set to Analysis".into(), later: false });
    }
    let Some(path) = path else {
        return Err(Unavailable { why: "no file to find stems for".into(), later: false });
    };
    let Some(run) = provider() else {
        return Err(Unavailable { why: "the section model is not installed".into(), later: false });
    };
    run(path, pcm, allowed())
}

/// The analysis blob (JSON of `sections::fuse::Report`) the "structure" analyzer stores next to the segments:
/// which method decided each section and how sure, whether the model ran, or why not.
pub const WHY_BLOB: &str = "sections_why";

// ------------------------------------------------------------------ decoding

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// The price of a boundary: bar lines with less evidence are never boundaries.
    pub price: f32,
    /// Bonus for a section of a multiple of 8 / of 4 bars.
    pub bonus8: f32,
    pub bonus4: f32,
    /// Penalty for a section shorter than 4 bars.
    pub short: f32,
    /// A stem is "there" in a section when its median level is within this many dB of its 90th percentile.
    pub present_db: f32,
    /// The bass is "out" before a peak when it is this many dB under the peak's first bars.
    pub bass_out_db: f32,
    /// Drums count in a build when within this many dB of their 90th percentile.
    pub build_drums_db: f32,
    /// A beatless build must climb this many dB.
    pub rise_db: f32,
    /// The bass or the drums coming in or going out on a bar line (this many dB, held for two bars on both
    /// sides) is boundary evidence of `stem_evidence` there, whatever the model says: the model was trained on
    /// pop and misses many of a club track's entries and exits.
    pub stem_step_db: f32,
    pub stem_evidence: f32,
    /// A build is at least this many dB under the first bars of its peak (all stems).
    pub build_under_db: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params { price: 0.07, bonus8: 0.04, bonus4: 0.02, short: 0.08, present_db: 12.0, bass_out_db: 10.0, build_drums_db: 15.0, rise_db: 3.0, stem_step_db: 10.0, stem_evidence: 0.2, build_under_db: 2.0 }
    }
}

/// One decoded section, on bars.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MlSection {
    /// Bars `[start_bar, end_bar)` of the grid handed to [`decode`]; the first section also covers what is
    /// before bar 0, the last what is after the last bar line.
    pub start_bar: usize,
    pub end_bar: usize,
    pub kind: SectionKind,
    /// The model's function for the section and its mean probability.
    pub function: String,
    pub function_p: f32,
    /// The runner-up function and its probability.
    pub second: String,
    pub second_p: f32,
    /// Boundary evidence at the section's start (0..1; 1 for the first section; 0 for a build split off by
    /// the stems).
    pub evidence: f32,
    /// 0..1: how sure the start and the label are (evidence against the price, the function's lead).
    pub confidence: f32,
    pub drums: bool,
    pub bass: bool,
    pub vocals: bool,
    pub why: String,
    /// Bar lines inside the section where the model also saw a boundary (same lighting kind on both sides:
    /// a second verse, a double chorus). The show moves its look on there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    /// "ml" when the model made the sections; "dsp" when it could not (then `fallback` says why).
    pub algo: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fallback: String,
    pub sections: Vec<MlSection>,
    /// Mean section confidence.
    pub confidence: f32,
    /// Boundary evidence per bar line (the "why" plot).
    pub evidence: Vec<f32>,
    pub stems_source: String,
    pub stems_ms: f64,
    pub model_ms: f64,
    pub decode_ms: f64,
    /// Set when the model's clear boundaries sit a whole number of beats off the bar lines, most of them by
    /// the same amount: the grid's downbeat is probably that many beats off (+ = the bar lines are early).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar_phase_beats: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bar_phase_note: String,
    /// Where the DSP analysis' Drop 1 sits against the model's sections ("" = on a boundary into a peak).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drop1_note: String,
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * p).round() as usize]
}

fn median(v: &[f32]) -> f32 {
    percentile(v, 0.5)
}

/// Per bar and stem: dB of the mean power over the bar's frames.
fn bar_levels(m: &ModelFrames, bar_frames: &[usize]) -> Vec<[f32; 4]> {
    let t = m.frames();
    (0..bar_frames.len())
        .map(|i| {
            let a = bar_frames[i].min(t.saturating_sub(1));
            let b = bar_frames.get(i + 1).copied().unwrap_or(t).clamp(a + 1, t.max(a + 1));
            let mut o = [0f32; 4];
            for (k, o) in o.iter_mut().enumerate() {
                let mut p = 0f64;
                let mut n = 0;
                for f in a..b.min(t) {
                    p += 10f64.powf(m.stems_db[f * 4 + k] as f64 / 10.0);
                    n += 1;
                }
                *o = if n > 0 { (10.0 * (p / n as f64 + 1e-9).log10()) as f32 } else { -90.0 };
            }
            o
        })
        .collect()
}

/// Boundary evidence per bar line: the largest activation within half a bar.
pub fn bar_evidence(m: &ModelFrames, bars: &[f64]) -> Vec<f32> {
    let t = m.frames();
    let nb = bars.len();
    (0..nb)
        .map(|i| {
            let before = if i > 0 { bars[i] - bars[i - 1] } else if nb > 1 { bars[1] - bars[0] } else { 2.0 };
            let after = if i + 1 < nb { bars[i + 1] - bars[i] } else { before };
            let a = (((bars[i] - before / 2.0) * m.fps).round().max(0.0) as usize).min(t);
            let b = (((bars[i] + after / 2.0) * m.fps).round().max(0.0) as usize).min(t);
            m.boundary[a..b.max(a)].iter().cloned().fold(0.0, f32::max)
        })
        .collect()
}

/// Per bar line: "bass in" / "bass out" / "drums in" / "drums out" when that stem's level steps by
/// `stem_step_db` there and holds for two bars on both sides (the louder side within 20 dB of the stem's usual
/// level, so silence against silence does not count).
fn stem_steps(lv: &[[f32; 4]], reference: &[f32; 4], p: &Params) -> Vec<Option<&'static str>> {
    let nb = lv.len();
    let mut out = vec![None; nb];
    for b in 2..nb.saturating_sub(1) {
        for (k, on, off) in [(BASS, "bass in", "bass out"), (DRUMS, "drums in", "drums out")] {
            let (p0, p1, n0, n1) = (lv[b - 2][k], lv[b - 1][k], lv[b][k], lv[b + 1][k]);
            let loud = reference[k] - 20.0;
            if n0.min(n1) - p0.max(p1) >= p.stem_step_db && n0.min(n1) > loud {
                out[b] = Some(on);
            } else if p0.min(p1) - n0.max(n1) >= p.stem_step_db && p0.min(p1) > loud {
                out[b] = Some(off);
            }
        }
    }
    out
}

/// What the stems do per bar (for `sections::fuse`): levels in dB (bass, drums, other, vocals), each stem's
/// usual level (90th percentile over the bars), and the bass / drums coming in or going out on a bar line.
pub struct StemBars {
    pub levels: Vec<[f32; 4]>,
    pub reference: [f32; 4],
    pub steps: Vec<Option<&'static str>>,
}

impl StemBars {
    /// Whether stem `k` plays over bars `[a, b)`: its median level within `present_db` of its usual level.
    pub fn present(&self, k: usize, a: usize, b: usize, present_db: f32) -> bool {
        let (a, b) = (a.min(self.levels.len()), b.min(self.levels.len()));
        b > a && median(&self.levels[a..b].iter().map(|l| l[k]).collect::<Vec<_>>()) > self.reference[k] - present_db
    }
    /// Level of all four stems together over bars `[a, b)`, dB.
    pub fn level(&self, a: usize, b: usize) -> f32 {
        let (a, b) = (a.min(self.levels.len()), b.min(self.levels.len()));
        if b <= a {
            return -90.0;
        }
        let p: f32 = (a..b).map(|i| (0..4).map(|k| 10f32.powf(self.levels[i][k] / 10.0)).sum::<f32>()).sum::<f32>() / (b - a) as f32;
        10.0 * p.max(1e-9).log10()
    }
}

pub fn stem_bars(m: &ModelFrames, bars: &[f64], p: &Params) -> StemBars {
    let t = m.frames();
    let bar_frames: Vec<usize> = bars.iter().map(|&b| ((b * m.fps).round().max(0.0) as usize).min(t)).collect();
    let levels = bar_levels(m, &bar_frames);
    let reference: [f32; 4] = std::array::from_fn(|k| percentile(&levels.iter().map(|l| l[k]).collect::<Vec<_>>(), 0.9));
    let steps = stem_steps(&levels, &reference, p);
    StemBars { levels, reference, steps }
}

/// The model's clear boundary peaks against the bar lines: `Some(k)` when at least 5 peaks, and 60 % of them,
/// sit `k` beats (1..3) after a bar line instead of on one.
pub fn bar_phase(m: &ModelFrames, bars: &[f64]) -> Option<(i32, usize, usize)> {
    let t = m.frames();
    if bars.len() < 8 {
        return None;
    }
    let w = (0.5 * m.fps) as usize;
    let mut counts = [0usize; 4];
    for f in w..t.saturating_sub(w) {
        let v = m.boundary[f];
        if v < 0.15 || m.boundary[f - w..=f + w].iter().any(|&x| x > v) {
            continue;
        }
        let time = f as f64 / m.fps;
        let i = bars.partition_point(|&b| b <= time);
        if i == 0 || i >= bars.len() {
            continue;
        }
        let beat = (bars[i] - bars[i - 1]) / 4.0;
        let k = ((time - bars[i - 1]) / beat).round() as usize % 4;
        if ((time - bars[i - 1]) / beat - ((time - bars[i - 1]) / beat).round()).abs() < 0.3 {
            counts[k] += 1;
        }
    }
    let n: usize = counts.iter().sum();
    let k = (1..4).max_by_key(|&k| counts[k])?;
    (n >= 5 && counts[k] * 10 >= n * 6).then_some((k as i32, counts[k], n))
}

/// The chosen boundary bars (ascending, never bar 0) for the evidence.
pub fn pick_boundaries(e: &[f32], p: &Params) -> Vec<usize> {
    let nb = e.len();
    if nb < 2 {
        return vec![];
    }
    let bonus = |n: usize| -> f32 {
        if n % 8 == 0 {
            p.bonus8
        } else if n % 4 == 0 {
            p.bonus4
        } else if n >= 4 {
            0.0
        } else {
            -p.short
        }
    };
    // node 0 = the start, nodes 1..nb = bar lines, node nb = the end
    let mut best = vec![f32::MIN; nb + 1];
    let mut prev = vec![0usize; nb + 1];
    best[0] = 0.0;
    for j in 1..=nb {
        let gain = if j < nb { e[j] - p.price } else { 0.0 };
        if j < nb && gain < 0.0 {
            continue;
        }
        for i in 0..j {
            if best[i] == f32::MIN || (j - i < 2 && j < nb) {
                continue;
            }
            // the first and the last section have no length to keep (pick-ups, fades)
            let v = best[i] + gain + if i > 0 && j < nb { bonus(j - i) } else { 0.0 };
            if v > best[j] {
                best[j] = v;
                prev[j] = i;
            }
        }
    }
    let mut out = vec![];
    let mut j = nb;
    while j > 0 {
        j = prev[j];
        if j > 0 {
            out.push(j);
        }
    }
    out.reverse();
    out
}

/// Decode the model's frames on `bars` (bar-line times in seconds, ascending) for a track of `duration` s.
pub fn decode(m: &ModelFrames, bars: &[f64], duration: f64, p: &Params) -> (Vec<MlSection>, Vec<f32>) {
    let t = m.frames();
    let nb = bars.len();
    if t == 0 || nb < 2 || m.function.len() != t * NL || m.stems_db.len() != t * 4 {
        return (vec![], vec![]);
    }
    let frame = |s: f64| ((s * m.fps).round().max(0.0) as usize).min(t);
    let bar_frames: Vec<usize> = bars.iter().map(|&b| frame(b)).collect();
    let mut e = bar_evidence(m, bars);
    let lv = bar_levels(m, &bar_frames);
    let reference: [f32; 4] = std::array::from_fn(|k| percentile(&lv.iter().map(|l| l[k]).collect::<Vec<_>>(), 0.9));
    // the bass or the drums coming in / going out on a bar line
    let steps = stem_steps(&lv, &reference, p);
    for (b, note) in steps.iter().enumerate() {
        if note.is_some() {
            e[b] = e[b].max(p.stem_evidence);
        }
    }
    let mut cuts = vec![0];
    cuts.extend(pick_boundaries(&e, p));
    cuts.push(nb);

    let mut secs: Vec<MlSection> = vec![];
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let fa = if a == 0 { 0 } else { bar_frames[a] };
        let fb = if b >= nb { frame(duration).max(fa + 1).min(t) } else { bar_frames[b] };
        let mut mean = [0f32; NL];
        for f in fa..fb.max(fa + 1).min(t) {
            for (o, v) in mean.iter_mut().zip(&m.function[f * NL..(f + 1) * NL]) {
                *o += v;
            }
        }
        let n = (fb.max(fa + 1).min(t) - fa).max(1) as f32;
        mean.iter_mut().for_each(|x| *x /= n);
        let mut order: Vec<usize> = (0..NL).collect();
        order.sort_by(|&x, &y| mean[y].total_cmp(&mean[x]));
        let (top, second) = (order[0], order[1]);
        let med = |k: usize| median(&lv[a..b].iter().map(|l| l[k]).collect::<Vec<_>>());
        let present = |k: usize| med(k) > reference[k] - p.present_db;
        let (bass, drums, vocals) = (present(BASS), present(DRUMS), present(VOCALS));
        let full = bass && drums;
        let f = LABELS[top];
        let kind = match f {
            "start" | "intro" => SectionKind::Intro,
            "end" | "outro" => SectionKind::Outro,
            // a chorus needs the drums, not the bass stem: a hip-hop hook's 808 or a lead bass line often
            // lands in another stem. Without bass before a peak it becomes a build below.
            "chorus" => {
                if drums {
                    SectionKind::Chorus
                } else {
                    SectionKind::Break
                }
            }
            "inst" | "solo" => {
                if full {
                    if f == "inst" && !vocals {
                        SectionKind::Drop
                    } else {
                        SectionKind::Chorus
                    }
                } else if drums {
                    SectionKind::Verse
                } else {
                    SectionKind::Break
                }
            }
            "verse" => {
                if full && !vocals {
                    // the full beat with nobody singing: in a club track the model calls the drop a verse
                    SectionKind::Drop
                } else if drums || bass {
                    SectionKind::Verse
                } else {
                    SectionKind::Break
                }
            }
            "bridge" => {
                if drums {
                    SectionKind::Bridge
                } else {
                    SectionKind::Break
                }
            }
            _ => SectionKind::Break,
        };
        let playing = match (drums, bass) {
            (true, true) => "drums and bass",
            (true, false) => "drums, no bass",
            (false, true) => "bass, no drums",
            (false, false) => "no drums, no bass",
        };
        let ev = if a == 0 { 1.0 } else { e[a] };
        // evidence twice the price is as sure as a boundary gets to matter; the label by its lead
        let c_b = if a == 0 { 1.0 } else { ((ev - p.price) / (3.0 * p.price)).clamp(0.0, 1.0) };
        let c_l = ((mean[top] - mean[second]) / mean[top].max(1e-6)).clamp(0.0, 1.0);
        secs.push(MlSection {
            start_bar: a,
            end_bar: b,
            kind,
            function: f.into(),
            function_p: mean[top],
            second: LABELS[second].into(),
            second_p: mean[second],
            evidence: ev,
            confidence: 0.5 * c_b + 0.5 * c_l,
            drums,
            bass,
            vocals,
            why: format!("model: {f} {:.0}% (then {} {:.0}%), {playing}", mean[top] * 100.0, LABELS[second], mean[second] * 100.0),
            cuts: vec![],
        });
    }

    for sec in secs.iter_mut() {
        if let Some(note) = steps.get(sec.start_bar).copied().flatten() {
            if sec.start_bar > 0 {
                sec.why = format!("{}; {note} on this bar", sec.why);
            }
        }
    }

    // builds: before each peak, the bars with the bass out
    let mut out: Vec<MlSection> = Vec::with_capacity(secs.len() + 4);
    for i in 0..secs.len() {
        let s = secs[i].clone();
        let peak_next = secs.get(i + 1).map(|n| matches!(n.kind, SectionKind::Chorus | SectionKind::Drop)).unwrap_or(false);
        if !peak_next || matches!(s.kind, SectionKind::Intro if s.start_bar == 0 && s.end_bar - s.start_bar <= 2) {
            out.push(s);
            continue;
        }
        let nx = &secs[i + 1];
        let bar = nx.start_bar;
        let peak_bass = median(&lv[bar..(bar + 4).min(nx.end_bar)].iter().map(|l| l[BASS]).collect::<Vec<_>>());
        let mut r = bar;
        while r > s.start_bar && lv[r - 1][BASS] < peak_bass - p.bass_out_db {
            r -= 1;
        }
        let run = bar - r;
        // a build is quieter than the peak it leads into: bars as loud as the peak with the bass stem empty
        // are a peak whose bass line sits in another stem
        let power = |b: usize| (0..4).map(|k| 10f32.powf(lv[b][k] / 10.0)).sum::<f32>();
        let level = |a: usize, b: usize| 10.0 * ((a..b).map(power).sum::<f32>() / (b - a).max(1) as f32).max(1e-9).log10();
        if run == 0 || level(r, bar) > level(bar, (bar + 4).min(nx.end_bar)) - p.build_under_db {
            out.push(s);
            continue;
        }
        // the level of everything but the bass, per bar of the run
        let tens: Vec<f32> = (r..bar).map(|b| (10.0 * (1..4).map(|k| 10f32.powf(lv[b][k] / 10.0)).sum::<f32>().max(1e-9).log10())).collect();
        let q = (0..run).min_by(|&x, &y| tens[x].total_cmp(&tens[y])).unwrap();
        let drum_on: Vec<bool> = (r..bar).map(|b| lv[b][DRUMS] > reference[DRUMS] - p.build_drums_db).collect();
        // the earliest bar from which the drums are there for 3 bars of 4 up to the peak
        let d = (0..run).find(|&k| drum_on[k] && drum_on[k..].iter().filter(|x| **x).count() * 4 >= (run - k) * 3).map(|k| r + k).unwrap_or(bar);
        let rise = tens[run - 1] - tens[q];
        let was_peak = matches!(s.kind, SectionKind::Chorus | SectionKind::Drop);
        let (start, why) = if run == 1 || (run == 2 && was_peak) {
            // a one-bar pull-back (or a short one inside a peak) is a fill, not a section
            (None, String::new())
        } else if run == 2 {
            (Some(r), "the bass drops out 2 bars before the peak".to_string())
        } else if bar - d >= 2 {
            (Some(d), format!("drums without bass for {} bars into the peak", bar - d))
        } else if rise >= p.rise_db && run - q >= 2 {
            (Some(r + q), format!("no bass, the level climbs {rise:.0} dB over {} bars into the peak", run - q))
        } else {
            (None, String::new())
        };
        let Some(mut start) = start else {
            out.push(s);
            continue;
        };
        let len = bar - start;
        if len > 2 {
            // onto the phrase when it is within a bar of 4, 8 or 16
            if let Some(&n) = [4usize, 8, 16].iter().find(|&&n| len.abs_diff(n) <= 1 && bar >= n && bar - n >= s.start_bar) {
                start = bar - n;
            }
        }
        if start > s.start_bar {
            let mut head = s.clone();
            head.end_bar = start;
            out.push(head);
            let mut b = s.clone();
            b.start_bar = start;
            b.kind = SectionKind::Build;
            b.evidence = 0.0;
            b.confidence = 0.5 * s.confidence;
            b.why = format!("{}; build: {why}", s.why);
            out.push(b);
        } else {
            let mut b = s;
            b.kind = SectionKind::Build;
            b.why = format!("{}; build: {why}", b.why);
            out.push(b);
        }
    }
    (merge_same_kind(out), e)
}

/// Neighbours of the same lighting kind become one section; the bar lines between them are kept as `cuts`.
fn merge_same_kind(secs: Vec<MlSection>) -> Vec<MlSection> {
    let mut out: Vec<MlSection> = Vec::with_capacity(secs.len());
    for s in secs {
        match out.last_mut() {
            Some(l) if l.kind == s.kind => {
                let (la, sa) = ((l.end_bar - l.start_bar) as f32, (s.end_bar - s.start_bar) as f32);
                l.cuts.push(s.start_bar);
                l.cuts.extend(s.cuts.iter().copied());
                l.end_bar = s.end_bar;
                // the longer part names the function; presence is the union
                if sa > la {
                    l.function = s.function;
                    l.function_p = s.function_p;
                    l.second = s.second;
                    l.second_p = s.second_p;
                    l.why = s.why;
                }
                l.confidence = (l.confidence * la + s.confidence * sa) / (la + sa);
                l.drums |= s.drums;
                l.bass |= s.bass;
                l.vocals |= s.vocals;
            }
            _ => out.push(s),
        }
    }
    out
}

// ------------------------------------------------------------------ onto an Analysis

/// Replace `a`'s sections and boundaries with the model's, decoded on `a`'s bars. Returns the report (also
/// what the "why" view shows). When the frames are unusable the analysis is left alone and the report says so.
pub fn apply(a: &mut Analysis, m: &ModelFrames, p: &Params) -> Report {
    let bars = a.bars.clone();
    apply_on_bars(a, m, p, &bars)
}

/// [`apply`] on the given bar lines (seconds): the deck's grid when the analysis ran on a constant grid of
/// its own (a tempo-mapped track), so sections start on the bar lines the deck shows.
pub fn apply_on_bars(a: &mut Analysis, m: &ModelFrames, p: &Params, bars: &[f64]) -> Report {
    let t0 = std::time::Instant::now();
    let mut rep = Report { algo: "ml".into(), model: m.model.clone(), stems_source: m.stems_source.clone(), stems_ms: m.stems_ms, model_ms: m.model_ms, ..Default::default() };
    let nbeats = a.beats.len();
    let (secs, e) = decode(m, bars, a.duration, p);
    if secs.is_empty() || nbeats == 0 {
        rep.algo = "dsp".into();
        rep.fallback = "the model's output does not fit this track (too short, or no bar lines)".into();
        return rep;
    }
    let nbars = bars.len();
    // bar index -> the analysis' beat nearest that bar line
    let beats = a.beats.clone();
    let bar_beat = |bar: usize| -> usize {
        let t = bars[bar.min(nbars - 1)];
        let i = beats.partition_point(|&x| x < t);
        if i > 0 && (i >= nbeats || t - beats[i - 1] <= beats[i] - t) {
            i - 1
        } else {
            i.min(nbeats)
        }
    };
    let c = &a.curves;
    let mean = |v: &[f32], sb: usize, eb: usize| -> f32 {
        let (sb, eb) = (sb.min(v.len()), eb.min(v.len()));
        if eb > sb {
            v[sb..eb].iter().sum::<f32>() / (eb - sb) as f32
        } else {
            0.0
        }
    };
    let mut segments: Vec<Segment> = vec![];
    let mut bounds: Vec<Boundary> = vec![];
    let drop1_bar = a.drop1.as_ref().map(|d| d.bar);
    for s in &secs {
        let sb = if s.start_bar == 0 { 0 } else { bar_beat(s.start_bar) };
        let eb = if s.end_bar >= nbars { nbeats } else { bar_beat(s.end_bar) };
        if eb <= sb {
            continue;
        }
        let start = if s.start_bar == 0 { 0.0 } else { bars[s.start_bar] };
        let end = if s.end_bar >= nbars { a.duration } else { bars[s.end_bar] };
        // trend: least-squares slope of loudness + highs, per 8 bars (as the DSP labeller)
        let n = (eb - sb) as f32;
        let val = |b: usize| 0.5 * c.loudness.get(b).copied().unwrap_or(0.0) + 0.5 * c.high.get(b).copied().unwrap_or(0.0);
        let my = (sb..eb).map(val).sum::<f32>() / n;
        let (mut num, mut den) = (0f32, 0f32);
        for (i, b) in (sb..eb).enumerate() {
            let dx = i as f32 - (n - 1.0) / 2.0;
            num += dx * (val(b) - my);
            den += dx * dx;
        }
        segments.push(Segment {
            kind: s.kind,
            start,
            end,
            start_beat: sb,
            end_beat: eb,
            bars: s.end_bar - s.start_bar,
            energy: mean(&c.loudness, sb, eb),
            low: mean(&c.low, sb, eb),
            high: mean(&c.high, sb, eb),
            trend: if den > 0.0 { num / den * 8.0 } else { 0.0 },
            reason: s.why.clone(),
            cuts: s.cuts.iter().map(|&b| bar_beat(b)).filter(|&b| b > sb && b < eb).collect(),
        });
        if s.start_bar > 0 {
            bounds.push(Boundary {
                time: start,
                beat: sb,
                bar: s.start_bar,
                confidence: s.confidence,
                moved_bars: 0,
                on_phrase: (s.start_bar + 8 - a.phrase_phase % 8) % 8 == 0,
                drop1: drop1_bar == Some(s.start_bar),
                why: if s.evidence > 0.0 { format!("model boundary {:.0}%", s.evidence * 100.0) } else { "start of the build (stems)".into() },
            });
        }
    }
    if let Some(d) = &a.drop1 {
        let at = segments.iter().find(|s| (s.start - d.time).abs() < 0.05);
        rep.drop1_note = match at {
            Some(s) if matches!(s.kind, SectionKind::Chorus | SectionKind::Drop) => String::new(),
            Some(s) => format!("Drop 1 (bar {}) starts a {} section here, not a peak", d.bar, s.kind.as_str()),
            None => {
                let near = segments.iter().filter(|s| matches!(s.kind, SectionKind::Chorus | SectionKind::Drop)).min_by(|x, y| (x.start - d.time).abs().total_cmp(&(y.start - d.time).abs()));
                match near {
                    Some(s) => format!("Drop 1 (bar {}, {:.1} s) is not a model boundary; the nearest peak starts at {:.1} s", d.bar, d.time, s.start),
                    None => format!("Drop 1 (bar {}) is not a model boundary; the model found no peak", d.bar),
                }
            }
        };
    }
    if let Some((k, hits, n)) = bar_phase(m, bars) {
        rep.bar_phase_beats = Some(k);
        rep.bar_phase_note = format!("{hits} of the model's {n} clear boundaries sit {k} beat{} after a bar line: the grid's downbeat is probably off", if k == 1 { "" } else { "s" });
    }
    rep.confidence = secs.iter().map(|s| s.confidence).sum::<f32>() / secs.len() as f32;
    rep.sections = secs;
    rep.evidence = e;
    a.sections = segments;
    a.boundaries = bounds;
    rep.decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 120 BPM, 4/4: a bar is 2 s. `plan`: (bars, function index, [bass, drums, other, vocals] dB).
    fn synth(plan: &[(usize, usize, [f32; 4])], shift_bars: &[(usize, f64)]) -> (ModelFrames, Vec<f64>, f64) {
        let fps = 100.0;
        let total: usize = plan.iter().map(|p| p.0).sum();
        let t = total * 200;
        let mut m = ModelFrames { fps, boundary: vec![0.001; t], function: vec![0.0; t * NL], stems_db: vec![0.0; t * 4], ..Default::default() };
        let mut bar = 0;
        for (k, (bars, f, lv)) in plan.iter().enumerate() {
            for fr in bar * 200..(bar + bars) * 200 {
                m.function[fr * NL + f] = 0.9;
                m.function[fr * NL + (f + 1) % NL] = 0.1;
                m.stems_db[fr * 4..fr * 4 + 4].copy_from_slice(lv);
            }
            if k > 0 {
                let off = shift_bars.iter().find(|s| s.0 == k).map(|s| s.1).unwrap_or(0.0);
                let c = ((bar as f64 + off) * 200.0) as usize;
                for d in 0..20 {
                    let v = 0.5 * (1.0 - d as f32 / 20.0);
                    m.boundary[c + d] = v;
                    m.boundary[c - d] = v;
                }
            }
            bar += bars;
        }
        ((m), (0..total).map(|b| b as f64 * 2.0).collect(), total as f64 * 2.0)
    }

    const FULL: [f32; 4] = [50.0, 50.0, 50.0, 50.0];
    const NO_DRUMS: [f32; 4] = [30.0, 20.0, 48.0, 50.0];
    const NO_BASS: [f32; 4] = [10.0, 46.0, 50.0, 50.0];
    const QUIET: [f32; 4] = [10.0, 10.0, 40.0, 10.0];

    #[test]
    fn song_form_on_bars() {
        // intro 4, verse 16, chorus 8, verse 16, chorus 8, outro 4
        let (m, bars, dur) = synth(&[(4, 2, QUIET), (16, 8, FULL), (8, 9, FULL), (16, 8, FULL), (8, 9, FULL), (4, 3, QUIET)], &[]);
        let (s, _) = decode(&m, &bars, dur, &Params::default());
        let got: Vec<(usize, SectionKind)> = s.iter().map(|x| (x.start_bar, x.kind)).collect();
        use SectionKind::*;
        assert_eq!(got, vec![(0, Intro), (4, Verse), (20, Chorus), (28, Verse), (44, Chorus), (52, Outro)]);
        assert!(s.iter().all(|x| x.confidence > 0.5), "{s:?}");
    }

    #[test]
    fn remix_breakdown_and_build_end_on_the_drop() {
        // the chorus vocal over a breakdown (no drums), then drums without bass, then the drop: the model
        // calls all three "chorus"
        let (m, bars, dur) = synth(&[(8, 2, FULL), (16, 8, FULL), (8, 9, NO_DRUMS), (8, 9, NO_BASS), (16, 9, FULL), (8, 3, FULL)], &[]);
        let (s, _) = decode(&m, &bars, dur, &Params::default());
        let got: Vec<(usize, SectionKind)> = s.iter().map(|x| (x.start_bar, x.kind)).collect();
        use SectionKind::*;
        assert_eq!(got, vec![(0, Intro), (8, Verse), (24, Break), (32, Build), (40, Chorus), (56, Outro)]);
    }

    #[test]
    fn build_split_out_of_a_break() {
        // one model section (break) of 12 bars: 8 beatless, then 4 bars of drums without bass
        let (mut m, bars, dur) = synth(&[(8, 2, FULL), (12, 4, QUIET), (16, 6, [50.0, 50.0, 50.0, 10.0]), (4, 3, QUIET)], &[]);
        for fr in 16 * 200..20 * 200 {
            m.stems_db[fr * 4..fr * 4 + 4].copy_from_slice(&[10.0, 45.0, 45.0, 10.0]);
        }
        let (s, _) = decode(&m, &bars, dur, &Params::default());
        let got: Vec<(usize, SectionKind)> = s.iter().map(|x| (x.start_bar, x.kind)).collect();
        use SectionKind::*;
        assert_eq!(got, vec![(0, Intro), (8, Break), (16, Build), (20, Drop), (36, Outro)]);
        assert!(s[2].why.contains("drums without bass"), "{}", s[2].why);
    }

    #[test]
    fn pick_up_one_bar_early_stays_on_the_phrase() {
        // the model fires one bar before the second verse (a vocal pick-up), a little less on the line itself
        let (mut m, bars, dur) = synth(&[(8, 2, FULL), (16, 9, FULL), (16, 8, FULL), (8, 3, FULL)], &[(2, -1.0)]);
        let c = 24 * 200;
        for d in 0..20 {
            m.boundary[c + d] = 0.45 * (1.0 - d as f32 / 20.0);
            m.boundary[c - d] = 0.45 * (1.0 - d as f32 / 20.0);
        }
        let (s, _) = decode(&m, &bars, dur, &Params::default());
        assert_eq!(s.iter().map(|x| x.start_bar).collect::<Vec<_>>(), vec![0, 8, 24, 40]);
    }

    #[test]
    fn weak_lines_are_never_boundaries() {
        let e = vec![0.0, 0.0, 0.0, 0.0, 0.06, 0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 0.0, 0.05, 0.0, 0.0, 0.0];
        assert_eq!(pick_boundaries(&e, &Params::default()), vec![8]);
    }

    #[test]
    fn unusable_frames_leave_the_analysis() {
        let (pcm, bpm, off) = crate::sections::synth_track(22_050);
        let mut a = crate::sections::analyse_channels(&pcm, 1, 22_050, bpm, off);
        let before = a.sections.clone();
        let rep = apply(&mut a, &ModelFrames::default(), &Params::default());
        assert_eq!(rep.algo, "dsp");
        assert!(!rep.fallback.is_empty());
        assert_eq!(a.sections, before);
    }

    #[test]
    fn apply_puts_sections_on_the_analysis_bars() {
        let (pcm, bpm, off) = crate::sections::synth_track(22_050);
        let mut a = crate::sections::analyse_channels(&pcm, 1, 22_050, bpm, off);
        let nb = a.bars.len();
        assert!(nb > 24, "{nb} bars");
        let t = (a.duration * 100.0) as usize;
        let mut m = ModelFrames { fps: 100.0, boundary: vec![0.0; t], function: vec![0.0; t * NL], stems_db: vec![40.0; t * 4], model: "test".into(), ..Default::default() };
        let cut = (a.bars[16] * 100.0) as usize;
        for f in 0..t {
            m.function[f * NL + if f < cut { 8 } else { 9 }] = 1.0;
        }
        m.boundary[cut] = 0.6;
        let rep = apply(&mut a, &m, &Params::default());
        assert_eq!(rep.algo, "ml");
        assert_eq!(a.sections.len(), 2, "{:?} {:?}", rep.sections, rep.evidence);
        assert_eq!((a.sections[0].kind, a.sections[1].kind), (SectionKind::Verse, SectionKind::Chorus));
        assert!((a.sections[1].start - a.bars[16]).abs() < 1e-9);
        assert!((a.beats[a.sections[1].start_beat] - a.bars[16]).abs() < 1e-6);
        assert_eq!(a.boundaries.len(), 1);
        assert_eq!(a.boundaries[0].bar, 16);
        // contiguous, covering the track
        assert_eq!(a.sections[0].start, 0.0);
        assert_eq!(a.sections[0].end, a.sections[1].start);
        assert!((a.sections[1].end - a.duration).abs() < 1e-9);
    }
}
