//! [sound] Key lock for drums: hits that keep their punch.
//!
//! A spectral stretcher (ours: Signalsmith Stretch, 120 ms blocks) smears a drum hit over its block and
//! lets it land some milliseconds off. A drum stem needs none of what such a stretcher is good at, so it is
//! stretched here in the time domain instead, and the rest of the music goes through the stretcher as before:
//!
//! - hits are found in the drum stem (`onsets`);
//! - from 6 ms before each hit to 40 ms after it the stem is **copied**, sample for sample, with the hit
//!   placed where the tempo puts it (to the sample);
//! - between hits, 10 ms grains are overlapped (WSOLA: each grain is taken where it best continues the
//!   one before, within ±12 ms of where the tempo wants it), never reaching into a hit.
//!
//! Ideas: WSOLA (Verhelst & Roelands 1993, https://doi.org/10.1109/ICASSP.1993.319366); treating hits and
//! tones apart (Driedger, Müller & Ewert 2014,
//! https://sebewert.github.io/publications_pdf/2014_DriedgerEM_TimeScaleModification_IEEE-SPL_AuthorVersion.pdf),
//! with the difference that the split is the real drum stem, not a guess from the spectrum. Own code.
//!
//! This file is the offline form (whole stem in, whole stem out), used by the measurements in
//! `tests/keylock_quality.rs`; the deck does not use it yet.

/// Grain step, seconds (grains are twice this long, Hann, so they sum to one).
const HOP_S: f64 = 0.005;
/// Copied before a hit (one grain step for the fade into it, and 1 ms that is the original exactly).
const PRE_S: f64 = 0.006;
/// Copied after a hit, at most.
const HOLD_S: f64 = 0.040;
/// How far a grain may be taken from where the tempo wants it.
const SEARCH_S: f64 = 0.012;

/// Hits in a drum stem (interleaved stereo): frames where the level jumps by more than 8 dB against the
/// 25 ms before, on the full signal or on its highs (a hat over a kick's tail), at least 50 ms apart.
pub fn onsets(x: &[f32], sr: u32) -> Vec<usize> {
    let n = x.len() / 2;
    let srf = sr as f64;
    let k = (1.0 - (-1.0 / (0.001 * srf)).exp()) as f32;
    let w = (0.025 * srf) as usize;
    let gap = (0.002 * srf) as usize;
    // Two envelopes: the signal, and its first difference (highs).
    let mut env = [vec![0f32; n], vec![0f32; n]];
    let (mut a, mut b, mut last) = (0f32, 0f32, 0f32);
    let mut top = [0f32; 2];
    for i in 0..n {
        let m = 0.5 * (x[2 * i] + x[2 * i + 1]);
        let d = m - last;
        last = m;
        a += k * (m * m - a);
        b += k * (d * d - b);
        env[0][i] = a;
        env[1][i] = b;
        top = [top[0].max(a), top[1].max(b)];
    }
    let min_gap = (0.05 * srf) as usize;
    let back = (0.0015 * srf) as usize;
    let mut out: Vec<usize> = vec![];
    let mut slow = [0f64; 2];
    for i in 0..n {
        for (c, e) in env.iter().enumerate() {
            if i >= gap {
                slow[c] += e[i - gap] as f64;
            }
            if i >= gap + w {
                slow[c] -= e[i - gap - w] as f64;
            }
        }
        if i < gap + w || out.last().is_some_and(|&l| i < l + back + min_gap) {
            continue;
        }
        let hit = (0..2).any(|c| env[c][i] > 1e-4 * top[c] && env[c][i] as f64 > 6.3 * (slow[c] / w as f64).max(1e-7 * top[c] as f64));
        if hit {
            out.push(i - back);
        }
    }
    out
}

/// A drum stem (interleaved stereo) at `tempo` (source frames per output frame): hits copied and put in
/// their place to the sample, the rest overlapped in 10 ms grains. `tempo` 1 gives the input back.
pub fn stretch_offline(x: &[f32], sr: u32, tempo: f64) -> Vec<f32> {
    if tempo == 1.0 {
        return x.to_vec();
    }
    let on = onsets(x, sr);
    stretch_with(x, sr, tempo, &on)
}

pub fn stretch_with(x: &[f32], sr: u32, tempo: f64, on: &[usize]) -> Vec<f32> {
    let n = (x.len() / 2) as i64;
    let srf = sr as f64;
    let hop = (HOP_S * srf) as i64;
    let pre = (PRE_S * srf) as i64;
    let search = (SEARCH_S * srf) as i64;
    let n_out = (n as f64 / tempo) as i64;
    let mono: Vec<f32> = x.chunks_exact(2).map(|f| f[0] + f[1]).collect();
    let at = |i: i64| if i >= 0 && i < n { mono[i as usize] } else { 0.0 };
    let win: Vec<f32> = (0..2 * hop).map(|i| (0.5 - 0.5 * (std::f64::consts::PI * (i as f64 + 0.5) / hop as f64).cos()) as f32).collect();
    let mut y = vec![0f32; 2 * (n_out + 2 * hop) as usize];
    // Anchors: (input frame, output frame, frames copied after it). The start of the stem is one, with nothing copied.
    let mut anchors: Vec<(i64, i64, i64)> = vec![(0, 0, 0)];
    for (j, &o) in on.iter().enumerate() {
        let o = o as i64;
        let next = on.get(j + 1).map(|&v| v as i64).unwrap_or(n);
        let hold = ((HOLD_S * srf) as i64).min((next - o - pre) / 2).max(hop);
        anchors.push((o, (o as f64 / tempo).round() as i64, hold));
    }
    anchors.push((n + pre, n_out + pre, 0));
    let mut a = 0usize; // the anchor at or before this grain
    let mut prev: Option<i64> = None; // the input centre of the grain before
    let mut k = 0i64;
    while k * hop < n_out + hop {
        let t = k * hop;
        while a + 2 < anchors.len() && t >= anchors[a + 1].1 - pre {
            a += 1;
        }
        let (ai, ao, hold) = anchors[a];
        let (bi, bo, _) = anchors[a + 1];
        let c = if a > 0 && t <= ao + hold {
            // Copied: the hit and what follows it.
            ai + (t - ao)
        } else {
            // Between: where the tempo wants it, then where it best continues the grain before.
            let (t0, i0) = if a > 0 { (ao + hold, ai + hold) } else { (0, 0) };
            let (t1, i1) = (bo - pre, bi - pre);
            let p = i0 + ((t - t0) as f64 * (i1 - i0) as f64 / (t1 - t0).max(1) as f64).round() as i64;
            // Never into the next hit, nor back into this one.
            let hi = (p + search).min(bi - pre - hop);
            let lo = (p - search).max(if a > 0 { ai + 2 * hop } else { 0 });
            match prev {
                Some(q) if lo < hi => {
                    let nat = q + hop;
                    if nat >= lo && nat <= hi {
                        nat
                    } else {
                        // (Every 4th sample and place: the match is about the lows.)
                        let mut best = (f32::MIN, p.clamp(lo, hi));
                        let mut cand = lo;
                        while cand <= hi {
                            let (mut xy, mut yy) = (0f32, 1e-9f32);
                            let mut j = -hop;
                            while j < hop {
                                let (u, v) = (at(nat + j), at(cand + j));
                                xy += u * v;
                                yy += v * v;
                                j += 4;
                            }
                            let s = xy / yy.sqrt();
                            if s > best.0 {
                                best = (s, cand);
                            }
                            cand += 4;
                        }
                        best.1
                    }
                }
                _ => p.clamp(lo.min(hi), hi.max(lo)),
            }
        };
        prev = Some(c);
        for j in 0..2 * hop {
            let (src, dst) = (c - hop + j, t - hop + j);
            if src < 0 || src >= n || dst < 0 || dst >= n_out {
                continue;
            }
            let g = win[j as usize];
            y[2 * dst as usize] += g * x[2 * src as usize];
            y[2 * dst as usize + 1] += g * x[2 * src as usize + 1];
        }
        k += 1;
    }
    y.truncate(2 * n_out as usize);
    y
}
