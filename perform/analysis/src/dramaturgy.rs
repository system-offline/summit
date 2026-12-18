//! Section traits and timbre curves for lighting building blocks, batch 2 (perform/LIGHTING_BLOCKS_2.md):
//!
//! - **motif / occurrence** (11 Leitmotif): sections clustered by average linkage on a
//!   section-level similarity of the beat features (chroma weighted ×2, timbre bands, band energy),
//!   aligned from the section starts (both start on bar lines) with 4-bar slides. Music that returns
//!   gets the same motif letter.
//! - **mode / key clarity / tension** (12 Emotional Temperature): mean chroma correlated with the
//!   Krumhansl–Kessler major and minor key profiles (signed −1 minor … +1 major), key clarity from
//!   the best correlation, tension from unclear key + chroma entropy.
//! - **lead_alone** (13 Listening Dark): an exposed lead: kick absent, little bass, harmonic and
//!   tonal mid band, not silent.
//! - **timbre curves** (15 Timbre Light): spectral flatness (noisiness, absolute 0..1) and spectral
//!   centroid (brightness, normalised within the track) at 1/16-beat resolution, stored as bytes.
//!
//! All of it runs on the frames and beat features `sections` already has (no extra FFT): a few ms.

use serde::{Deserialize, Serialize};

use crate::sections::{SectionKind, Segment};

/// Per-section traits, parallel to `Analysis::sections` (same index).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SectionTraits {
    /// Motif number: 0 = A, 1 = B … in order of first appearance.
    pub motif: u8,
    /// 1 = first time this motif is heard, 2 = its first return …
    pub occurrence: u8,
    /// Similarity 0..1 to `echo_of` (1 for a first occurrence).
    pub similarity: f32,
    /// The earlier section (index) this one returns as: the best-matching earlier section of the
    /// same motif, preferring one of the same kind class (a drop echoes a drop, not the intro).
    #[serde(default)]
    pub echo_of: Option<u16>,
    /// −1 = clearly minor … +1 = clearly major (0 = can't tell).
    pub mode: f32,
    /// 0..1: how clearly one key fits (low = drums only, atonal, dense chromatic harmony).
    pub key_clarity: f32,
    /// Best-fitting key's tonic, pitch class 0 = C … 11 = B.
    pub tonic: u8,
    /// 0..1: harmonic tension (unclear key, dense chroma).
    pub tension: f32,
    /// An exposed lead (a-cappella vocal, solo piano): no kick, little bass, tonal mid band.
    pub lead_alone: bool,
    /// 0..1 score behind `lead_alone`.
    pub lead_score: f32,
    /// Analysis beat range [start, end) of the exposed part (merged sections are scored part by
    /// part, at their phrase cuts); equal to the section when it is exposed throughout.
    #[serde(default)]
    pub lead_beats: (usize, usize),
    /// Mean spectral flatness (0 tonal … 1 noise) and its standard deviation across the section.
    pub flatness: f32,
    pub flatness_sd: f32,
    /// Spread (90th − 10th percentile) of the normalised brightness across the section: a filter sweep.
    pub centroid_range: f32,
    /// Kicks per bar.
    pub kick_density: f32,
    /// Onsets per bar (all onsets).
    pub onset_density: f32,
}

/// Flatness and brightness curves at `per_beat` samples per beat, starting at analysis beat 0
/// (`Analysis::beats[0]`): sample `i * per_beat + k` covers beat i + k / per_beat. Bytes 0..255
/// (base64 in JSON).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TimbreCurves {
    pub per_beat: u32,
    #[serde(with = "b64::serde_bytes", default)]
    pub flatness: Vec<u8>,
    #[serde(with = "b64::serde_bytes", default)]
    pub centroid: Vec<u8>,
}

impl TimbreCurves {
    /// Bytes for analysis beats [a, b) (empty if out of range).
    pub fn slice(&self, which: &[u8], a: usize, b: usize) -> Vec<u8> {
        let k = self.per_beat as usize;
        let (s, e) = ((a * k).min(which.len()), (b * k).min(which.len()));
        which[s..e].to_vec()
    }
}

/// Inputs from `sections::analyse_channels`.
pub struct TraitInput<'a> {
    /// STFT frames per second (frame f is centred at (f + 2) / rate seconds).
    pub rate: f64,
    pub bands: &'a [[f32; 24]],
    pub chroma: &'a [[f32; 12]],
    /// Beat feature vectors (`feature_matrix`: 12 chroma entries first).
    pub feats: &'a [Vec<f32>],
    /// Per beat, 0..1 within the track.
    pub low: &'a [f32],
    pub loud: &'a [f32],
    pub beats: &'a [f64],
    pub period: f64,
    pub kicks: &'a [f64],
    pub onsets: &'a [f64],
}

pub const TIMBRE_PER_BEAT: u32 = 16;

/// Motif similarity needed to call two sections the same music (average linkage).
pub const MOTIF_THRESHOLD: f32 = 0.62;

pub fn analyse(inp: &TraitInput, sections: &[Segment]) -> (Vec<SectionTraits>, TimbreCurves) {
    let n = inp.bands.len().min(inp.chroma.len());
    let (flat, bright) = frame_timbre(inp, n);
    let timbre = timbre_curves(inp, &flat, &bright);
    let mut traits: Vec<SectionTraits> = sections.iter().map(|s| section_traits(inp, s, &flat, &bright)).collect();
    motifs(inp, sections, &mut traits);
    (traits, timbre)
}

// ---------------------------------------------------------------- timbre

/// First band used for flatness / brightness (≈ 150 Hz: kick and bass would make every groove "tonal").
const TIMBRE_BAND0: usize = 8;

/// Per frame: flatness (absolute, 0..1) and brightness (log-frequency centroid, 0..1 within the
/// band range, not yet normalised within the track).
fn frame_timbre(inp: &TraitInput, n: usize) -> (Vec<f32>, Vec<f32>) {
    // log-spaced bands 40 Hz .. 10 kHz: band k spans a width ∝ r^k, so divide by it for a density
    let r = (10000f32 / 40.0).ln() / 24.0;
    let width: Vec<f32> = (0..24).map(|k| (k as f32 * r).exp()).collect();
    let mut flat = Vec::with_capacity(n);
    let mut bright = Vec::with_capacity(n);
    let span = (24 - TIMBRE_BAND0) as f32;
    for f in 0..n {
        let b = &inp.bands[f];
        let (mut lg, mut ar, mut w, mut c) = (0f32, 0f32, 0f32, 0f32);
        for k in TIMBRE_BAND0..24 {
            let d = b[k] / width[k];
            lg += (d + 1e-20).ln();
            ar += d;
            w += b[k];
            c += b[k] * (k - TIMBRE_BAND0) as f32;
        }
        let g = (lg / span).exp();
        flat.push(if ar > 1e-12 { (g / (ar / span)).clamp(0.0, 1.0) } else { 0.0 });
        bright.push(if w > 1e-12 { c / w / (span - 1.0) } else { 0.0 });
    }
    (flat, bright)
}

fn frame_at(inp: &TraitInput, t: f64) -> f64 {
    t * inp.rate - 2.0
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s: Vec<f32> = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * p).round() as usize]
}

fn timbre_curves(inp: &TraitInput, flat: &[f32], bright: &[f32]) -> TimbreCurves {
    let n = flat.len();
    let k = TIMBRE_PER_BEAT as usize;
    let nb = inp.beats.len();
    let mut out = TimbreCurves { per_beat: TIMBRE_PER_BEAT, flatness: Vec::with_capacity(nb * k), centroid: Vec::with_capacity(nb * k) };
    if n == 0 || nb == 0 {
        return out;
    }
    // brightness normalised within the track (audible frames only)
    let loud: Vec<f32> = inp.bands.iter().take(n).map(|b| b[TIMBRE_BAND0..].iter().sum::<f32>()).collect();
    let top = percentile(&loud.iter().step_by(4).cloned().collect::<Vec<_>>(), 0.98);
    let audible: Vec<f32> = (0..n).step_by(2).filter(|&f| loud[f] > top * 1e-4).map(|f| bright[f]).collect();
    let (lo, hi) = (percentile(&audible, 0.05), percentile(&audible, 0.95));
    let span = (hi - lo).max(1e-3);
    let step = inp.period / k as f64;
    for i in 0..nb * k {
        let t = inp.beats[0] + i as f64 * step;
        let a = frame_at(inp, t).max(0.0);
        let b = frame_at(inp, t + step).max(a + 1.0);
        let (fa, fb) = (a.floor() as usize, (b.ceil() as usize).min(n));
        if fa >= n {
            out.flatness.push(0);
            out.centroid.push(0);
            continue;
        }
        let cnt = fb.saturating_sub(fa).max(1) as f32;
        let (mut fl, mut br, mut w) = (0f32, 0f32, 0f32);
        for f in fa..fb.max(fa + 1).min(n) {
            fl += flat[f];
            br += bright[f] * loud[f].max(1e-12);
            w += loud[f].max(1e-12);
        }
        let silent = w / cnt < top * 1e-4;
        out.flatness.push(if silent { 0 } else { (fl / cnt * 255.0).round().clamp(0.0, 255.0) as u8 });
        let bn = ((br / w - lo) / span).clamp(0.0, 1.0);
        out.centroid.push(if silent { 0 } else { (bn * 255.0).round() as u8 });
    }
    out
}

// ---------------------------------------------------------------- per section

/// Krumhansl–Kessler key profiles (C major / C minor).
const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn corr(a: &[f32; 12], b: &[f32; 12], rot: usize) -> f32 {
    let ma = a.iter().sum::<f32>() / 12.0;
    let mb = b.iter().sum::<f32>() / 12.0;
    let (mut num, mut da, mut db) = (0f32, 0f32, 0f32);
    for i in 0..12 {
        let x = a[(i + rot) % 12] - ma;
        let y = b[i] - mb;
        num += x * y;
        da += x * x;
        db += y * y;
    }
    num / (da.sqrt() * db.sqrt() + 1e-9)
}

/// (mode −1..1, key clarity 0..1, tonic, tension 0..1) from a mean chroma vector.
pub fn key_mode(chroma: &[f32; 12]) -> (f32, f32, u8, f32) {
    let tot: f32 = chroma.iter().sum();
    if tot <= 1e-9 {
        return (0.0, 0.0, 0, 1.0);
    }
    let (mut bmaj, mut tmaj, mut bmin, mut tmin) = (-1f32, 0usize, -1f32, 0usize);
    for rot in 0..12 {
        let a = corr(chroma, &MAJOR, rot);
        if a > bmaj {
            bmaj = a;
            tmaj = rot;
        }
        let b = corr(chroma, &MINOR, rot);
        if b > bmin {
            bmin = b;
            tmin = rot;
        }
    }
    let best = bmaj.max(bmin);
    // correlations of real music sit around 0.4 (vague) … 0.9 (clear)
    let clarity = ((best - 0.35) / 0.5).clamp(0.0, 1.0);
    // relative major/minor share their notes, so the difference is small: scale it up
    let mode = ((bmaj - bmin) * 8.0).clamp(-1.0, 1.0) * clarity.sqrt();
    let tonic = if bmaj >= bmin { tmaj } else { tmin } as u8;
    // entropy of the chroma distribution, 0 (one pitch class) .. 1 (all equal)
    let mut h = 0f32;
    for &c in chroma {
        let p = c / tot;
        if p > 1e-9 {
            h -= p * p.ln();
        }
    }
    let ent = h / 12f32.ln();
    let tension = (0.6 * (1.0 - clarity) + 0.4 * ((ent - 0.8) / 0.2).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    (mode, clarity, tonic, tension)
}

fn count_in(ts: &[f64], a: f64, b: f64) -> usize {
    let i = ts.partition_point(|&t| t < a);
    let j = ts.partition_point(|&t| t < b);
    j - i
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

/// Exposed-lead score of analysis beats [b0, b1): each factor 0..1. Kick onsets are unreliable
/// here (risers and melodies trigger the low-flux picker), so "no kick" comes from the bass band;
/// a single line (one pitch class dominating the chroma) tells a lead from a pad.
fn lead_part(inp: &TraitInput, b0: usize, b1: usize, flat: &[f32]) -> f32 {
    let nb = inp.beats.len().min(inp.low.len()).min(inp.loud.len());
    let (b0, b1) = (b0.min(nb), b1.min(nb));
    if b1 <= b0 + 3 {
        return 0.0;
    }
    let n = flat.len();
    let t1 = inp.beats.get(b1).copied().unwrap_or(inp.beats[b1 - 1] + inp.period);
    let fa = (frame_at(inp, inp.beats[b0]).max(0.0) as usize).min(n);
    let fb = (frame_at(inp, t1).max(0.0) as usize).min(n);
    let (mut peak, mut cnt) = (0f32, 0f32);
    for f in fa..fb {
        let c = &inp.chroma[f];
        let sum: f32 = c.iter().sum();
        if sum > 1e-9 {
            peak += c.iter().cloned().fold(0f32, f32::max) / sum;
            cnt += 1.0;
        }
    }
    let peak = if cnt > 0.0 { peak / cnt } else { 0.0 };
    let flatness = mean(&flat[fa..fb.max(fa)]);
    let low = mean(&inp.low[b0..b1]);
    let loud = mean(&inp.loud[b0..b1]);
    let no_bass = ((0.65 - low) / 0.3).clamp(0.0, 1.0);
    let tonal = ((0.45 - flatness) / 0.3).clamp(0.0, 1.0);
    let single_line = ((peak - 0.25) / 0.3).clamp(0.0, 1.0);
    let audible = ((loud - 0.08) / 0.12).clamp(0.0, 1.0);
    (no_bass * audible).sqrt() * (0.4 * tonal + 0.6 * single_line)
}

fn section_traits(inp: &TraitInput, s: &Segment, flat: &[f32], bright: &[f32]) -> SectionTraits {
    let n = flat.len();
    let fa = (frame_at(inp, s.start).max(0.0) as usize).min(n);
    let fb = (frame_at(inp, s.end).max(0.0) as usize).min(n);
    let mut chroma = [0f32; 12];
    let mut cnt = 0f32;
    for f in fa..fb {
        let c = &inp.chroma[f];
        let sum: f32 = c.iter().sum();
        if sum <= 1e-9 {
            continue;
        }
        for k in 0..12 {
            chroma[k] += c[k] / sum;
        }
        cnt += 1.0;
    }
    let _ = cnt;
    let (mode, key_clarity, tonic, tension) = key_mode(&chroma);
    let fl: Vec<f32> = flat[fa..fb.max(fa)].to_vec();
    let flatness = mean(&fl);
    let flatness_sd = (fl.iter().map(|x| (x - flatness) * (x - flatness)).sum::<f32>() / fl.len().max(1) as f32).sqrt();
    let br: Vec<f32> = bright[fa..fb.max(fa)].iter().step_by(2).cloned().collect();
    let centroid_range = percentile(&br, 0.9) - percentile(&br, 0.1);
    let bars = (s.bars.max(1)) as f32;
    let kick_density = count_in(inp.kicks, s.start, s.end) as f32 / bars;
    let onset_density = count_in(inp.onsets, s.start, s.end) as f32 / bars;
    // exposed lead, part by part (a merged break + build can hide an 8-bar a-cappella)
    let mut edges = vec![s.start_beat];
    edges.extend(s.cuts.iter().cloned());
    edges.push(s.end_beat);
    let (mut lead_score, mut lead_beats) = (0f32, (s.start_beat, s.end_beat));
    for w in edges.windows(2) {
        let sc = lead_part(inp, w[0], w[1], flat);
        if sc > lead_score {
            lead_score = sc;
            lead_beats = (w[0], w[1]);
        }
    }
    let lead_bars = (lead_beats.1.saturating_sub(lead_beats.0)) / 4;
    SectionTraits {
        motif: 0,
        occurrence: 1,
        similarity: 1.0,
        echo_of: None,
        mode,
        key_clarity,
        tonic,
        tension,
        lead_alone: lead_score > 0.45 && lead_bars >= 4,
        lead_score,
        lead_beats,
        flatness,
        flatness_sd,
        centroid_range,
        kick_density,
        onset_density,
    }
}

// ---------------------------------------------------------------- motifs

fn d2(a: &[f32], b: &[f32]) -> f32 {
    let mut s = 0f32;
    for (k, (x, y)) in a.iter().zip(b).enumerate() {
        let d = x - y;
        // chroma (first 12) weighted ×2: four-on-the-floor timbre is similar everywhere
        s += if k < 12 { 2.0 * d * d } else { d * d };
    }
    s
}

/// Cosine of the chroma parts (first 12 entries) of two beat feature vectors.
fn cos12(a: &[f32], b: &[f32]) -> f32 {
    let (mut d, mut na, mut nb) = (0f32, 0f32, 0f32);
    for k in 0..12.min(a.len()).min(b.len()) {
        d += a[k] * b[k];
        na += a[k] * a[k];
        nb += b[k] * b[k];
    }
    d / (na.sqrt() * nb.sqrt() + 1e-9)
}

/// Section-level similarity 0..1 of beat ranges [a0, a1) and [b0, b1): mean aligned distance
/// (bar-aligned from the starts, best of 4-bar slides of the shorter over the longer), mapped
/// through the track's typical beat distance.
fn section_sim(f: &[Vec<f32>], (a0, a1): (usize, usize), (b0, b1): (usize, usize), scale: f32) -> f32 {
    let (la, lb) = (a1.saturating_sub(a0), b1.saturating_sub(b0));
    if la < 4 || lb < 4 {
        return 0.0;
    }
    let ((s0, sl), (l0, ll)) = if la <= lb { ((a0, la), (b0, lb)) } else { ((b0, lb), (a0, la)) };
    let len = sl.min(64);
    let mut best = 0f32;
    let mut off = 0;
    while off + len <= ll && off <= 64 {
        let (mut s, mut cs) = (0f32, 0f32);
        for k in 0..len {
            let (x, y) = (&f[s0 + k], &f[l0 + off + k]);
            s += d2(x, y);
            cs += cos12(x, y);
        }
        // a pair at the track's median beat distance → 0.5; then the harmony must agree beat by
        // beat (same instruments playing other chords is new music)
        let timbre = (-(s / len as f32 / scale.max(1e-6)) * std::f32::consts::LN_2).exp();
        let harmony = ((cs / len as f32 - 0.55) / 0.35).clamp(0.0, 1.0);
        best = best.max(timbre.sqrt() * harmony);
        off += 16;
    }
    best
}

fn motifs(inp: &TraitInput, sections: &[Segment], traits: &mut [SectionTraits]) {
    let ns = sections.len();
    let f = inp.feats;
    let nb = f.len();
    if ns == 0 || nb < 8 {
        return;
    }
    // scale: median distance between beats a phrase apart or more (sampled)
    let mut ds = vec![];
    let mut i = 0;
    while i < nb {
        let mut j = i + 32;
        while j < nb {
            ds.push(d2(&f[i], &f[j]));
            j += 37;
        }
        i += 7;
    }
    let scale = percentile(&ds, 0.5).max(1e-3);
    let rng = |s: &Segment| (s.start_beat.min(nb), s.end_beat.min(nb));
    let mut sim = vec![vec![0f32; ns]; ns];
    for a in 0..ns {
        sim[a][a] = 1.0;
        for b in a + 1..ns {
            let (sa, sb) = (&sections[a], &sections[b]);
            let mut s = section_sim(f, rng(sa), rng(sb), scale);
            // energy and bass must roughly agree too (a quiet quote of the hook isn't the hook)
            s *= 1.0 - ((sa.energy - sb.energy).abs() - 0.15).max(0.0) * 1.5;
            s *= 1.0 - ((sa.low - sb.low).abs() - 0.25).max(0.0);
            // a build is never a return of a drop, whatever its chords
            if (sa.kind == SectionKind::Build) != (sb.kind == SectionKind::Build) {
                s *= 0.5;
            }
            sim[a][b] = s.max(0.0);
            sim[b][a] = sim[a][b];
        }
    }
    // average-linkage agglomerative clustering
    let mut clusters: Vec<Vec<usize>> = (0..ns).map(|i| vec![i]).collect();
    loop {
        let mut best = (MOTIF_THRESHOLD, usize::MAX, usize::MAX);
        for x in 0..clusters.len() {
            for y in x + 1..clusters.len() {
                let mut s = 0f32;
                for &p in &clusters[x] {
                    for &q in &clusters[y] {
                        s += sim[p][q];
                    }
                }
                let s = s / (clusters[x].len() * clusters[y].len()) as f32;
                if s > best.0 {
                    best = (s, x, y);
                }
            }
        }
        if best.1 == usize::MAX {
            break;
        }
        let y = clusters.remove(best.2);
        clusters[best.1].extend(y);
    }
    for c in clusters.iter_mut() {
        c.sort_unstable();
    }
    clusters.sort_by_key(|c| c[0]);
    for (m, c) in clusters.iter().enumerate() {
        for (k, &s) in c.iter().enumerate() {
            traits[s].motif = m.min(255) as u8;
            traits[s].occurrence = (k + 1).min(255) as u8;
            if k == 0 {
                traits[s].similarity = 1.0;
                continue;
            }
            let class = kind_class(sections[s].kind);
            let best = c[..k].iter().copied().max_by(|&x, &y| sim[x][s].total_cmp(&sim[y][s])).unwrap();
            let same = c[..k].iter().copied().filter(|&x| kind_class(sections[x].kind) == class).max_by(|&x, &y| sim[x][s].total_cmp(&sim[y][s]));
            let echo = match same {
                Some(x) if sim[x][s] >= 0.9 * sim[best][s] => x,
                _ => best,
            };
            traits[s].echo_of = Some(echo as u16);
            traits[s].similarity = sim[echo][s];
        }
    }
}

/// Kinds that play the same role (a return copies a look only within its class).
pub fn kind_class(k: SectionKind) -> u8 {
    match k {
        SectionKind::Drop | SectionKind::Chorus => 0,
        SectionKind::Verse | SectionKind::Bridge | SectionKind::Other => 1,
        SectionKind::Build => 2,
        SectionKind::Break => 3,
        SectionKind::Intro | SectionKind::Outro => 4,
    }
}

/// Motif letter for the UI ("A", "B", … "Z", then "A2" …).
pub fn motif_letter(m: u8) -> String {
    let l = (b'A' + m % 26) as char;
    if m < 26 {
        l.to_string()
    } else {
        format!("{l}{}", m / 26 + 1)
    }
}

// ---------------------------------------------------------------- base64

/// Minimal standard base64 (with padding) for compact byte curves in JSON.
pub mod b64 {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for ch in data.chunks(3) {
            let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
            let v = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
            for i in 0..4 {
                if i <= ch.len() {
                    out.push(ALPHA[(v >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    pub fn decode(s: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(s.len() / 4 * 3);
        let mut acc = 0u32;
        let mut bits = 0;
        for c in s.bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                b'=' | b'\n' | b'\r' | b' ' => continue,
                _ => return Err(format!("bad base64 byte {c}")),
            } as u32;
            acc = acc << 6 | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits & 0xFF) as u8);
            }
        }
        Ok(out)
    }

    /// `#[serde(with = "b64::serde_bytes")]` for `Vec<u8>` fields.
    pub mod serde_bytes {
        use serde::{Deserialize, Deserializer, Serializer};

        pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(&super::encode(v))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
            let s = String::deserialize(d)?;
            super::decode(&s).map_err(serde::de::Error::custom)
        }
    }
}

// ---------------------------------------------------------------- test signal

#[doc(hidden)]
/// Test signal with a story, 124 BPM, 100 bars: intro (hats, C-major pad) 8 · groove A (kick, bass,
/// C / F major chords) 16 · break (quiet A minor pad) 8 · build (noise riser) 8 · drop B (kick,
/// bass, loud A minor / D minor chords) 16 · lead alone (sine melody, nothing else) 8 · build 12 ·
/// drop B again (identical) 16 · outro (kick, hats) 8. Returns (pcm stereo, bpm, offset s, section
/// start bars).
pub fn synth_story_track(sr: u32) -> (Vec<f32>, f64, f64, Vec<usize>) {
    use std::f64::consts::PI;
    let bpm = 124.0;
    let period = 60.0 / bpm;
    let offset = 0.2;
    let bars = [8usize, 16, 8, 8, 16, 8, 12, 16, 8];
    let starts: Vec<usize> = bars.iter().scan(0, |a, &b| {
        let s = *a;
        *a += b;
        Some(s)
    }).collect();
    let total_beats: usize = bars.iter().sum::<usize>() * 4;
    let dur = offset + total_beats as f64 * period + 1.0;
    let n = (dur * sr as f64) as usize;
    let mut out = vec![0f32; n * 2];
    let mut rng = 987654u32;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let sec_of = |bar: usize| starts.iter().rposition(|&s| s <= bar).unwrap_or(0);
    let chord = |t: f64, notes: &[f64], amp: f32| -> f32 {
        let mut s = 0f32;
        for &f in notes {
            // a few harmonics so the chroma sees real notes
            for (h, a) in [(1.0, 1.0f32), (2.0, 0.4), (3.0, 0.2)] {
                s += a * (2.0 * PI * f * h * t).sin() as f32;
            }
        }
        amp * s
    };
    // melody for the lead-alone section (A minor pentatonic, one note per beat)
    let melody = [440.0, 523.25, 587.33, 659.26, 587.33, 523.25, 440.0, 392.0];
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
        let bar = beat / 4;
        let sec = sec_of(bar);
        let ph = (bt - beat as f64) * period;
        let alt = (bar - starts[sec]) % 2 == 1;
        let mut s = 0f32;
        let hats = matches!(sec, 0 | 1 | 4 | 7 | 8);
        if hats {
            let off = ((bt + 0.5).fract()) * period;
            if off < 0.03 {
                s += 0.06 * noise() * (1.0 - off as f32 / 0.03);
            }
        }
        let kick = matches!(sec, 1 | 4 | 7 | 8);
        if kick && ph < 0.15 {
            let f = 50.0 + 100.0 * (-ph * 30.0).exp();
            s += 0.8 * ((2.0 * PI * f * ph).sin() as f32) * (-ph as f32 * 15.0).exp();
        }
        let duck = 0.3 + 0.7 * (ph / 0.12).min(1.0) as f32;
        match sec {
            0 => s += chord(t, &[261.63, 329.63, 392.0], 0.06),
            1 => {
                s += 0.25 * duck * (2.0 * PI * if alt { 87.31 } else { 65.41 } * t).sin() as f32;
                s += chord(t, if alt { &[349.23, 440.0, 523.25] } else { &[261.63, 329.63, 392.0] }, 0.05);
            }
            5 => {
                let f = melody[beat % melody.len()];
                let env = (1.0 - (ph / period) as f32 * 0.5).max(0.0);
                s += 0.18 * env * ((2.0 * PI * f * t).sin() as f32 + 0.3 * (2.0 * PI * 2.0 * f * t).sin() as f32);
            }
            3 | 6 => {
                let p = (beat - starts[sec] * 4) as f32 / 32.0;
                s += 0.05 * (1.0 + 8.0 * p) * noise();
            }
            4 | 7 => {
                s += 0.25 * duck * (2.0 * PI * if alt { 73.42 } else { 110.0 } * t).sin() as f32;
                s += chord(t, if alt { &[293.66, 349.23, 440.0] } else { &[220.0, 261.63, 329.63] }, 0.07);
            }
            2 => s += chord(t, &[220.0, 261.63, 329.63], 0.03),
            _ => {}
        }
        out[2 * i] = s;
        out[2 * i + 1] = s;
    }
    (out, bpm, offset, starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_roundtrip() {
        for n in 0..10 {
            let v: Vec<u8> = (0..n).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(b64::decode(&b64::encode(&v)).unwrap(), v);
        }
        assert_eq!(b64::encode(b"Man"), "TWFu");
        assert_eq!(b64::encode(b"Ma"), "TWE=");
    }

    #[test]
    fn key_profiles() {
        // C major triad + scale weight → major, tonic C
        let mut c = [0f32; 12];
        for (k, w) in [(0, 1.0), (4, 0.8), (7, 0.9), (2, 0.3), (5, 0.3), (9, 0.3), (11, 0.2)] {
            c[k] = w;
        }
        let (mode, clarity, tonic, _) = key_mode(&c);
        assert!(mode > 0.3 && clarity > 0.5 && tonic == 0, "{mode} {clarity} {tonic}");
        // A minor
        let mut m = [0f32; 12];
        for (k, w) in [(9, 1.0), (0, 0.8), (4, 0.9), (11, 0.3), (2, 0.3), (5, 0.3), (7, 0.2)] {
            m[k] = w;
        }
        let (mode, clarity, tonic, _) = key_mode(&m);
        assert!(mode < -0.3 && clarity > 0.5 && tonic == 9, "{mode} {clarity} {tonic}");
        // flat chroma: no key, tense
        let (mode, clarity, _, tension) = key_mode(&[1.0; 12]);
        assert!(mode.abs() < 0.05 && clarity < 0.05 && tension > 0.9);
    }

    #[test]
    fn story_track_traits() {
        let sr = 22050;
        let (pcm, bpm, off, starts) = synth_story_track(sr);
        let a = crate::sections::analyse_pcm(&pcm, sr, bpm, off);
        assert_eq!(a.traits.len(), a.sections.len());
        let period = 60.0 / bpm;
        let at = |bar: usize| {
            let t = off + (bar as f64 * 4.0 + 2.0) * period;
            a.sections.iter().position(|s| t >= s.start && t < s.end).unwrap()
        };
        let desc: Vec<String> = a
            .sections
            .iter()
            .zip(&a.traits)
            .map(|(s, t)| {
                format!(
                    "{:?} bars {}..{} motif {}{} mode {:.2} clar {:.2} lead {:.2} flat {:.2} kick {:.1}",
                    s.kind,
                    (s.start_beat - a.downbeat_phase) / 4,
                    (s.end_beat - a.downbeat_phase) / 4,
                    motif_letter(t.motif),
                    t.occurrence,
                    t.mode,
                    t.key_clarity,
                    t.lead_score,
                    t.flatness,
                    t.kick_density
                )
            })
            .collect();
        let d = desc.join("\n");
        let (groove, lead, drop1, drop2) = (at(starts[1] + 4), at(starts[5] + 2), at(starts[4] + 4), at(starts[7] + 4));
        // the second drop returns as the first drop's motif; the groove is different music
        assert_eq!(a.traits[drop1].motif, a.traits[drop2].motif, "{d}");
        assert!(a.traits[drop2].occurrence >= 2, "{d}");
        assert_ne!(a.traits[groove].motif, a.traits[drop1].motif, "{d}");
        // major groove, minor drops
        assert!(a.traits[groove].mode > 0.1, "{d}");
        assert!(a.traits[drop1].mode < -0.1, "{d}");
        // the melody alone is an exposed lead; the drops aren't
        assert!(a.traits[lead].lead_alone, "{d}");
        let lb = a.traits[lead].lead_beats;
        assert!(lb.0 <= a.downbeat_phase + starts[5] * 4 + 4 && lb.1 >= a.downbeat_phase + starts[6] * 4 - 4, "lead part {lb:?}");
        assert!(!a.traits[drop1].lead_alone && !a.traits[groove].lead_alone, "{d}");
        // timbre curves cover the track at 16 per beat
        assert_eq!(a.timbre.flatness.len(), a.beats.len() * 16);
        let bi = |bar: usize| (a.downbeat_phase + bar * 4) * 16;
        let fl = |bar: usize| a.timbre.flatness[bi(bar)..bi(bar) + 64].iter().map(|&x| x as f32).sum::<f32>() / 64.0;
        assert!(fl(starts[3] + 6) > fl(starts[5] + 4) + 20.0, "riser {} vs lead {}", fl(starts[3] + 6), fl(starts[5] + 4));
        // JSON roundtrip with the base64 curves
        let j = serde_json::to_string(&a.timbre).unwrap();
        assert!(j.len() < a.timbre.flatness.len() * 3, "compact");
        let back: TimbreCurves = serde_json::from_str(&j).unwrap();
        assert_eq!(back, a.timbre);
    }
}
