//! Vocal regions: where in a track a voice is present (sung lead, rap, spoken word, backing / chops).
//! See perform/VOCALS.md.
//!
//! Two detectors, same output:
//! - **stem** (gold): the track's prepared vocal stem (HTDemucs, perform/stems). Frame energy against
//!   the mix's level plus voicing (autocorrelation), so stem bleed (hats, synth leakage) stays out.
//! - **mix** (a guess): a small MLP over context features of the mix (band shape, cepstrum, vocal-band
//!   flatness / flux / stability, side-to-mid ratio, voicing, pitch movement), trained offline on the
//!   stem detector's output for 20 of the user's tracks (`examples/vocals_lab.rs train`).
//!
//! Both turn frame activity into phrase spans (gaps under 0.7 s closed, blips dropped) and name a
//! kind per span from its voicing, syllable rate and level. Runs per track, lazily (well under 0.5 s).

pub mod feat;
mod model;

use serde::{Deserialize, Serialize};

/// Analysis blob kind and version (bump when spans change meaningfully).
pub const VOCALS_KIND: &str = "vocals";
pub const VOCALS_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum VocalKind {
    Lead,
    Rap,
    Spoken,
    Backing,
}

impl VocalKind {
    /// How much it matters when two of these overlap in a mix (lead on lead = 1).
    pub fn weight(self) -> f32 {
        match self {
            VocalKind::Lead | VocalKind::Rap => 1.0,
            VocalKind::Spoken => 0.8,
            VocalKind::Backing => 0.45,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VocalSource {
    Stem,
    Mix,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VocalSpan {
    pub start_ms: f64,
    pub end_ms: f64,
    pub kind: VocalKind,
    /// 0..1: how sure the detector is that a voice is there (mix spans never exceed 0.9).
    pub confidence: f32,
    pub source: VocalSource,
}

/// The stored result (`vocals` blob, JSON).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vocals {
    pub version: u32,
    pub source: VocalSource,
    pub duration_ms: f64,
    pub spans: Vec<VocalSpan>,
    /// Share of the track with a voice (0..1).
    pub coverage: f32,
    /// Time spent analysing (ms, decode not included).
    pub elapsed_ms: f64,
    /// The mix model's id (mix source) or "stem-energy-voicing" (stem source).
    pub detector: String,
}

// ------------------------------------------------------------------ frames → spans

/// Turn per-frame scores (0..1) into spans: hysteresis (on above `hi`, off below `lo`), gaps under
/// `close_s` merged, spans under `min_s` dropped. Returns (start frame, end frame) pairs.
pub fn frames_to_runs(score: &[f32], hop_s: f64, hi: f32, lo: f32, close_s: f64, min_s: f64) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut on: Option<usize> = None;
    for (t, &s) in score.iter().enumerate() {
        match on {
            None if s >= hi => on = Some(t),
            Some(a) if s < lo => {
                runs.push((a, t));
                on = None;
            }
            _ => {}
        }
    }
    if let Some(a) = on {
        runs.push((a, score.len()));
    }
    let close = (close_s / hop_s).round() as usize;
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in runs {
        match merged.last_mut() {
            Some(l) if r.0 <= l.1 + close => l.1 = r.1,
            _ => merged.push(r),
        }
    }
    let min = (min_s / hop_s).round() as usize;
    merged.retain(|r| r.1 - r.0 >= min.max(1));
    merged
}

/// Centered moving average over ±`w` frames.
pub fn smooth(x: &[f32], w: usize) -> Vec<f32> {
    let n = x.len();
    let mut ps = vec![0f64; n + 1];
    for i in 0..n {
        ps[i + 1] = ps[i] + x[i] as f64;
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(w);
            let b = (i + w + 1).min(n);
            ((ps[b] - ps[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// Frame activity (true where a span is) at `hop_s`, for `n` frames: the eval's unit.
pub fn span_frames(spans: &[VocalSpan], hop_s: f64, n: usize, min_conf: f32) -> Vec<bool> {
    let mut v = vec![false; n];
    for s in spans.iter().filter(|s| s.confidence >= min_conf) {
        let a = ((s.start_ms / 1000.0) / hop_s).floor().max(0.0) as usize;
        let b = (((s.end_ms / 1000.0) / hop_s).ceil() as usize).min(n);
        for x in v.iter_mut().take(b).skip(a.min(b)) {
            *x = true;
        }
    }
    v
}

// ------------------------------------------------------------------ kinds

/// What a span sounds like, from frame data inside it.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpanStats {
    pub dur_s: f64,
    /// Share of frames with clear voicing (> VOICED).
    pub voiced: f32,
    /// Median length of voiced runs (s): sung notes are long, rap and speech syllables short.
    pub voiced_run_s: f32,
    /// Energy-envelope peaks per second (syllable rate).
    pub syllables_hz: f32,
    /// Median level of the span relative to the track's loudest vocal (dB, ≤ 0).
    pub level_db: f32,
    /// Share of voiced frames whose pitch stays within half a semitone of the frame before (held,
    /// sung notes ≈ high; rap and speech glide and jump).
    pub pitch_hold: f32,
}

/// Voicing (normalised autocorrelation peak) above which a frame counts as voiced.
pub const VOICED: f32 = 0.6;

pub fn span_stats(a: usize, b: usize, hop_s: f64, energy_db: &[f32], voicing: &[f32], f0: &[f32], loud_ref_db: f32) -> SpanStats {
    let b = b.min(energy_db.len()).min(voicing.len());
    if b <= a {
        return SpanStats::default();
    }
    let n = b - a;
    let voiced_mask: Vec<bool> = voicing[a..b].iter().map(|&v| v > VOICED).collect();
    let voiced = voiced_mask.iter().filter(|&&x| x).count() as f32 / n as f32;
    let mut runs = Vec::new();
    let mut r = 0usize;
    for &m in &voiced_mask {
        if m {
            r += 1;
        } else if r > 0 {
            runs.push(r);
            r = 0;
        }
    }
    if r > 0 {
        runs.push(r);
    }
    runs.sort_unstable();
    let voiced_run_s = runs.get(runs.len() / 2).map(|&r| (r as f64 * hop_s) as f32).unwrap_or(0.0);
    // syllables: peaks of the smoothed energy at least 4 dB above the dip before them
    let env = smooth(&energy_db[a..b], 2);
    let (mut peaks, mut dip, mut rising) = (0usize, f32::MAX, false);
    for i in 1..env.len() {
        if env[i] < env[i - 1] {
            if rising && env[i - 1] - dip >= 4.0 {
                peaks += 1;
                dip = env[i];
            }
            rising = false;
            dip = dip.min(env[i]);
        } else {
            rising = true;
        }
    }
    let dur_s = n as f64 * hop_s;
    let mut lv: Vec<f32> = energy_db[a..b].to_vec();
    lv.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let level_db = (lv[lv.len() * 3 / 4] - loud_ref_db).min(0.0);
    // plateaus: voiced frames inside a stretch of ≥ 6 frames (~100 ms) whose pitch stays within
    // ±0.4 semitone of the stretch's first frame (sung notes; speech and rap glide)
    let (mut held, mut vn) = (0usize, 0usize);
    let mut t = a;
    let end = b.min(f0.len());
    while t < end {
        if voicing[t] > VOICED && f0[t] > 0.0 {
            let mut u = t + 1;
            while u < end && voicing[u] > VOICED && f0[u] > 0.0 && (12.0 * (f0[u] / f0[t]).log2()).abs() < 0.4 {
                u += 1;
            }
            vn += u - t;
            if u - t >= 6 {
                held += u - t;
            }
            t = u;
        } else {
            t += 1;
        }
    }
    let pitch_hold = held as f32 / vn.max(1) as f32;
    SpanStats { dur_s, voiced, voiced_run_s, syllables_hz: (peaks as f64 / dur_s.max(0.1)) as f32, level_db, pitch_hold }
}

/// Is this piece rap-like on its own (fast syllables, patchy voicing)?
pub fn rap_like(s: &SpanStats) -> bool {
    s.syllables_hz >= 3.4 || (s.syllables_hz >= 2.75 && s.voiced < 0.8 && s.voiced_run_s < 0.2)
}

/// Name a span. `chops` = a short fragment in a track whose vocals are mostly fragments (house
/// chops); `rap_track` = most of the track's vocal pieces are rap-like (then a borderline piece is
/// rap too; in a sung track it has to be clearly rap).
pub fn classify(s: &SpanStats, chops: bool, rap_track: Option<bool>) -> VocalKind {
    if s.level_db < -9.0 || chops {
        return VocalKind::Backing;
    }
    let rap = match rap_track {
        Some(true) => s.syllables_hz >= 2.3 && s.voiced < 0.9,
        Some(false) => s.syllables_hz >= 3.4 && s.voiced < 0.8,
        None => rap_like(s),
    };
    if rap {
        return VocalKind::Rap;
    }
    if s.voiced < 0.45 && s.syllables_hz < 2.6 {
        return VocalKind::Spoken;
    }
    VocalKind::Lead
}

/// Cut a long run into pieces of 4–8 s at its quietest frame, so a span's kind can change inside a
/// phrase run (a rap verse into a sung hook).
fn chunks(a: usize, b: usize, hop_s: f64, energy_db: &[f32]) -> Vec<(usize, usize)> {
    let (lo, hi) = ((4.0 / hop_s) as usize, (8.0 / hop_s) as usize);
    let mut out = Vec::new();
    let mut s = a;
    while b - s > hi {
        let cut = (s + lo..s + hi).min_by(|&x, &y| energy_db[x].partial_cmp(&energy_db[y]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(s + hi);
        out.push((s, cut));
        s = cut;
    }
    out.push((s, b));
    out
}

fn finish(runs: &[(usize, usize)], hop_s: f64, conf: &[f32], base: &feat::Base, source: VocalSource, loud_ref_db: f32) -> Vec<VocalSpan> {
    let short = runs.iter().filter(|r| (r.1 - r.0) as f64 * hop_s < 2.0).count();
    let chops = runs.len() >= 4 && short * 10 >= runs.len() * 7;
    let debug = std::env::var("VOX_DEBUG").is_ok();
    let mut pieces = Vec::new();
    for &(ra, rb) in runs {
        let rb = rb.min(base.energy_db.len());
        for (a, b) in chunks(ra, rb, hop_s, &base.energy_db) {
            // a chunk of a long run is not a chop
            pieces.push((a, b, chops && rb - ra < (2.5 / hop_s) as usize, span_stats(a, b, hop_s, &base.energy_db, &base.voicing, &base.f0, loud_ref_db)));
        }
    }
    // the track's character: share of rap-like time among its main (not backing) pieces
    let main: Vec<&SpanStats> = pieces.iter().filter(|p| !p.2 && p.3.level_db >= -9.0 && p.3.dur_s >= 2.0).map(|p| &p.3).collect();
    let main_s: f64 = main.iter().map(|s| s.dur_s).sum();
    let rap_track = (main_s >= 20.0).then(|| main.iter().filter(|s| rap_like(s)).map(|s| s.dur_s).sum::<f64>() / main_s > 0.5);
    let mut out: Vec<VocalSpan> = Vec::new();
    {
        for &(a, b, chop, st) in &pieces {
            let kind = classify(&st, chop, rap_track);
            let c = conf[a..b.min(conf.len())].iter().sum::<f32>() / (b - a).max(1) as f32;
            if debug {
                eprintln!("  {:>7.1}-{:>7.1} {:?} {:?}", a as f64 * hop_s, b as f64 * hop_s, kind, st);
            }
            let span = VocalSpan { start_ms: a as f64 * hop_s * 1000.0, end_ms: b as f64 * hop_s * 1000.0, kind, confidence: c, source };
            match out.last_mut() {
                // contiguous piece of the same kind: one span (confidence length-weighted)
                Some(l) if l.kind == kind && (l.end_ms - span.start_ms).abs() < 1.0 => {
                    let (la, lb) = (l.end_ms - l.start_ms, span.end_ms - span.start_ms);
                    l.confidence = ((l.confidence as f64 * la + c as f64 * lb) / (la + lb)) as f32;
                    l.end_ms = span.end_ms;
                }
                _ => out.push(span),
            }
        }
    }
    for s in out.iter_mut() {
        s.confidence = (s.confidence * 100.0).round() / 100.0;
    }
    out
}

fn coverage(spans: &[VocalSpan], dur_ms: f64) -> f32 {
    (spans.iter().map(|s| s.end_ms - s.start_ms).sum::<f64>() / dur_ms.max(1.0)) as f32
}

// ------------------------------------------------------------------ stem detector

/// Per-frame vocal activity from the vocal stem (0..1). `rel_mix_db` = the stem's level against the
/// mix (perform/stems meta `levels_db.vocals`); None = judge against the stem alone.
pub fn stem_activity(b: &feat::Base, rel_mix_db: Option<f32>) -> (Vec<f32>, f32) {
    let e = &b.energy_db;
    let p95 = crate::dsp::percentile(e, 0.95);
    // the mix's loud level, as seen from the stem: a vocal frame is within ~28 dB of it
    let mean_db = {
        let m: f64 = e.iter().map(|&x| 10f64.powf(x as f64 / 10.0)).sum::<f64>() / e.len().max(1) as f64;
        10.0 * (m + 1e-12).log10()
    } as f32;
    let mix_ref = match rel_mix_db {
        Some(r) => mean_db - r,
        None => p95,
    };
    let floor = (mix_ref - 30.0).max(p95 - 30.0);
    let act: Vec<f32> = (0..b.n)
        .map(|t| {
            let lvl = ((e[t] - floor) / 10.0).clamp(0.0, 1.0);
            // voiced frames count fully; unvoiced ones (consonants, breaths, bleed) only when loud
            let v = b.voicing[t];
            let voiced = ((v - 0.45) / 0.3).clamp(0.0, 1.0);
            let loud = ((e[t] - (mix_ref - 12.0)) / 6.0).clamp(0.0, 1.0);
            lvl * voiced.max(0.5 * loud)
        })
        .collect();
    (act, p95)
}

/// Spans from the vocal stem (decoded, any rate; on the track's timeline).
pub fn detect_stem(stem: crate::PcmView<'_>, rel_mix_db: Option<f32>) -> Vocals {
    let t0 = std::time::Instant::now();
    let d = feat::decimate(stem.samples, stem.channels as usize, stem.sample_rate);
    let b = feat::base(&d, false);
    let (act, p95) = stem_activity(&b, rel_mix_db);
    let sm = smooth(&act, 6);
    let runs = frames_to_runs(&sm, b.hop_s, 0.35, 0.2, 0.7, 0.3);
    let conf: Vec<f32> = sm.iter().map(|&x| (0.55 + 0.5 * x).min(1.0)).collect();
    let spans = finish(&runs, b.hop_s, &conf, &b, VocalSource::Stem, p95);
    let dur = stem.duration() * 1000.0;
    Vocals {
        version: VOCALS_VERSION,
        source: VocalSource::Stem,
        duration_ms: dur,
        coverage: coverage(&spans, dur),
        spans,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        detector: "stem-energy-voicing".into(),
    }
}

// ------------------------------------------------------------------ mix detector

/// Per-frame vocal probability from the mix's context features (the trained MLP).
pub fn mix_prob(ctx: &[f32]) -> Vec<f32> {
    let n = ctx.len() / feat::N_IN;
    let m = &model::MODEL;
    let mut out = Vec::with_capacity(n);
    let mut h = [0f32; model::HIDDEN];
    let mut z = [0f32; feat::N_IN];
    for t in 0..n {
        let x = &ctx[t * feat::N_IN..(t + 1) * feat::N_IN];
        for i in 0..feat::N_IN {
            z[i] = (x[i] - m.mean[i]) / m.std[i];
        }
        for (j, hj) in h.iter_mut().enumerate() {
            let w = &m.w1[j * feat::N_IN..(j + 1) * feat::N_IN];
            let mut s = m.b1[j];
            for i in 0..feat::N_IN {
                s += w[i] * z[i];
            }
            *hj = s.max(0.0);
        }
        let mut s = m.b2;
        for j in 0..model::HIDDEN {
            s += m.w2[j] * h[j];
        }
        out.push(1.0 / (1.0 + (-s).exp()));
    }
    out
}

/// Spans guessed from the mix alone. `rap_hint`: the track is tagged rap / hip hop (a mix can't
/// tell rap from singing reliably, so the genre decides; otherwise main vocals are "lead").
pub fn detect_mix(pcm: crate::PcmView<'_>, rap_hint: bool) -> Vocals {
    detect_mix_at(pcm, model::THRESHOLD, rap_hint)
}

/// [`detect_mix`] with another threshold (the lab's sweep).
pub fn detect_mix_at(pcm: crate::PcmView<'_>, threshold: f32, rap_hint: bool) -> Vocals {
    let t0 = std::time::Instant::now();
    let d = feat::decimate(pcm.samples, pcm.channels as usize, pcm.sample_rate);
    let b = feat::base(&d, true);
    let ctx = feat::context(&b);
    let p = mix_prob(&ctx);
    let sm = smooth(&p, 8);
    let runs = frames_to_runs(&sm, b.hop_s, threshold, threshold - 0.15, 0.7, 0.5);
    // confidence: the mean probability, capped at 0.9 (a guess is never certain)
    let conf: Vec<f32> = sm.iter().map(|&x| (0.35 + 0.6 * x).min(0.9)).collect();
    // kinds: voicing and syllables measured on a full mix mostly hear the drums, so only the shape
    // of the runs is used: short fragments in a track of fragments are chops (backing)
    let short = runs.iter().filter(|r| (r.1 - r.0) as f64 * b.hop_s < 2.0).count();
    let chops = runs.len() >= 4 && short * 10 >= runs.len() * 7;
    let spans: Vec<VocalSpan> = runs
        .iter()
        .map(|&(a, e)| {
            let c = conf[a..e.min(conf.len())].iter().sum::<f32>() / (e - a).max(1) as f32;
            let kind = if chops && ((e - a) as f64 * b.hop_s) < 2.5 {
                VocalKind::Backing
            } else if rap_hint {
                VocalKind::Rap
            } else {
                VocalKind::Lead
            };
            VocalSpan { start_ms: a as f64 * b.hop_s * 1000.0, end_ms: e as f64 * b.hop_s * 1000.0, kind, confidence: (c * 100.0).round() / 100.0, source: VocalSource::Mix }
        })
        .collect();
    let dur = pcm.duration() * 1000.0;
    Vocals {
        version: VOCALS_VERSION,
        source: VocalSource::Mix,
        duration_ms: dur,
        coverage: coverage(&spans, dur),
        spans,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        detector: model::ID.into(),
    }
}

/// A genre tag that means rap (the mix detector's kind hint).
pub fn genre_is_rap(genre: &str) -> bool {
    let g = genre.to_lowercase();
    ["rap", "hip hop", "hip-hop", "hiphop", "grime", "drill"].iter().any(|k| g.contains(k))
}

// ------------------------------------------------------------------ collision seam (two decks)

/// One deck as the collision check sees it: its track's spans, where it is now and how fast it plays.
#[derive(Clone, Copy, Debug)]
pub struct DeckVocals<'a> {
    pub spans: &'a [VocalSpan],
    /// Playhead, track seconds.
    pub position_s: f64,
    /// Playback rate (1 = original tempo; the tempo fader's ratio).
    pub rate: f64,
}

/// Two vocals on top of each other in the coming bars.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct VocalCollision {
    /// From now, wall-clock seconds.
    pub start_s: f64,
    pub end_s: f64,
    /// The same moments in each track's own time (s).
    pub a_track_s: (f64, f64),
    pub b_track_s: (f64, f64),
    pub a_kind: VocalKind,
    pub b_kind: VocalKind,
    /// 0..1: kind weights × confidences (lead on lead, both sure = 1).
    pub severity: f32,
}

/// Wall-clock seconds of `bars` bars at `bpm`.
pub fn bars_to_seconds(bars: f64, bpm: f64, beats_per_bar: u32) -> f64 {
    if bpm <= 0.0 {
        return 0.0;
    }
    bars * beats_per_bar.max(1) as f64 * 60.0 / bpm
}

/// Overlapping vocal-on-vocal spans of two decks within the next `horizon_s` wall-clock seconds,
/// given where each deck is and its rate. Spans under `min_conf` are ignored. Sorted by start.
pub fn collisions(a: DeckVocals<'_>, b: DeckVocals<'_>, horizon_s: f64, min_conf: f32) -> Vec<VocalCollision> {
    // a span in wall-clock time from now, clipped to [0, horizon)
    fn wall(d: &DeckVocals<'_>, s: &VocalSpan, horizon: f64) -> Option<(f64, f64)> {
        let r = d.rate.max(1e-6);
        let a = (s.start_ms / 1000.0 - d.position_s) / r;
        let b = (s.end_ms / 1000.0 - d.position_s) / r;
        let (a, b) = (a.max(0.0), b.min(horizon));
        (b > a).then_some((a, b))
    }
    let wa: Vec<(f64, f64, &VocalSpan)> = a.spans.iter().filter(|s| s.confidence >= min_conf).filter_map(|s| wall(&a, s, horizon_s).map(|w| (w.0, w.1, s))).collect();
    let wb: Vec<(f64, f64, &VocalSpan)> = b.spans.iter().filter(|s| s.confidence >= min_conf).filter_map(|s| wall(&b, s, horizon_s).map(|w| (w.0, w.1, s))).collect();
    let mut out = Vec::new();
    for &(a0, a1, sa) in &wa {
        for &(b0, b1, sb) in &wb {
            let (s, e) = (a0.max(b0), a1.min(b1));
            if e > s {
                out.push(VocalCollision {
                    start_s: s,
                    end_s: e,
                    a_track_s: (a.position_s + s * a.rate, a.position_s + e * a.rate),
                    b_track_s: (b.position_s + s * b.rate, b.position_s + e * b.rate),
                    a_kind: sa.kind,
                    b_kind: sb.kind,
                    severity: (sa.kind.weight() * sb.kind.weight() * sa.confidence * sb.confidence).clamp(0.0, 1.0),
                });
            }
        }
    }
    out.sort_by(|x, y| x.start_s.partial_cmp(&y.start_s).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_close_gaps_and_drop_blips() {
        let hop = 0.01;
        let mut s = vec![0f32; 1000];
        s[100..200].iter_mut().for_each(|x| *x = 1.0); // 1 s
        s[250..300].iter_mut().for_each(|x| *x = 1.0); // gap 0.5 s → merged
        s[600..610].iter_mut().for_each(|x| *x = 1.0); // 0.1 s blip → dropped
        let r = frames_to_runs(&s, hop, 0.5, 0.3, 0.7, 0.3);
        assert_eq!(r, vec![(100, 300)]);
    }
}
