//! Coarse-beat conditioning: make the neural tracker's beats self-consistent before the fine stage.
//!
//! A port of the Python prototype `perform/beatlab/algo/coarse_fix.py` (function `condition`),
//! which is the specification: same tolerances, same order of arithmetic.
//!
//! The coarse tracker (Beat This!) is right about where the pulse is almost everywhere, but on
//! hard tracks it contradicts itself along the track: it changes metrical level (half / double
//! tempo) for a section, loses lock in intros and breakdowns, or hops by half a beat between
//! sections. This stage finds the regular chains of coarse beats, brings all chains to one
//! metrical level and one beat phase, and replaces the unlocked stretches between two chains that
//! agree in tempo by beats carried across from those chains. Real tempo changes (a chain at an
//! unrelated tempo) and free-time tracks (few chains) are left alone.

use serde::Serialize;

use super::dsp::{butter_sos, sosfiltfilt, Band};
use super::np::{self, rint};
use super::Coarse;

/// The prototype's tolerances (`C`).
mod c {
    /// An interval is regular when within this of the local median interval.
    pub const REG_TOL: f64 = 0.12;
    /// Consecutive intervals further apart than this break a chain.
    pub const STEP_TOL: f64 = 0.25;
    /// Beats.
    pub const MIN_CHAIN: usize = 8;
    /// A chain tempo ratio counts as 1, 2 or 1/2 within this.
    pub const OCT_TOL: f64 = 0.06;
    /// A chain at an unrelated tempo this long is a real tempo change.
    pub const KEEP_FOREIGN: usize = 8;
    /// Chains must cover this share of the coarse beats, else nothing is done.
    pub const MIN_COVER: f64 = 0.5;
    /// Beats: the phase of two chains is only compared across gaps up to this.
    pub const PHASE_GAP: f64 = 24.0;
    /// Beats: a half-beat hop is only believed across a gap this short.
    pub const SHIFT_GAP: f64 = 0.0;
    /// Gap remainder within 0.5 +- this (in beats) = half-beat conflict.
    pub const HALF_TOL: f64 = 0.2;
    /// A bridged interval may differ from the chain period by this.
    pub const FILL_TOL: f64 = 0.10;
}

/// What the conditioning did (the prototype's `info` dict, same JSON field names).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CoarseFixInfo {
    pub changed: bool,
    pub chains: usize,
    pub doubled: usize,
    pub halved: usize,
    pub shifted: usize,
    pub bridged: usize,
    pub dropped: usize,
    /// Share of the coarse beats inside regular chains (3 decimals).
    pub cover: f64,
    /// The reference beat period in seconds (5 decimals); None when nothing was attempted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p_ref: Option<f64>,
}

/// The 30-180 Hz envelope, decimated to about 4 kHz and smoothed over 20 ms; and its rate.
pub(super) fn env_lo(x: &[f32], sr: u32) -> (Vec<f64>, f64) {
    let dec = ((sr / 4000) as usize).max(1);
    let lo: Vec<f64> = sosfiltfilt(&butter_sos(2, Band::Pass(30.0, 180.0), sr as f64), x).iter().step_by(dec).map(|v| v.abs()).collect();
    let srl = sr as f64 / dec as f64;
    let n = (0.02 * srl) as usize | 1;
    let len = lo.len();
    let mut cs = Vec::with_capacity(len + 1);
    let mut acc = 0.0f64;
    cs.push(acc);
    for &v in &lo {
        acc += v;
        cs.push(acc);
    }
    let h = n / 2;
    let env = (0..len)
        .map(|i| {
            let a = i.saturating_sub(h);
            let z = (i + h + 1).min(len);
            (cs[z] - cs[a]) / (z - a) as f64
        })
        .collect();
    (env, srl)
}

/// Low-band attack strength at each time: envelope rise from 40 ms before to 60 ms after.
pub(super) fn rise(env: &[f64], srl: f64, times: &[f64]) -> Vec<f64> {
    let ne = env.len() as i64;
    times
        .iter()
        .map(|&t| {
            let i = (t * srl) as i64;
            let a = (i - (0.04 * srl) as i64).max(0);
            let z = (ne - 1).min(i + (0.06 * srl) as i64);
            if a < i && i < z {
                let hi = env[i as usize..z as usize].iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let lo = env[a as usize..=i as usize].iter().cloned().fold(f64::INFINITY, f64::min);
                (hi - lo).max(0.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// `scipy.ndimage.median_filter(x, size=9, mode="nearest")`: the window is centred (4 values on
/// each side), indices beyond the ends repeat the edge value, the result is the 5th smallest.
pub fn median_filter9_nearest(x: &[f64]) -> Vec<f64> {
    let n = x.len() as i64;
    (0..n)
        .map(|i| {
            let mut w = [0.0f64; 9];
            for (k, v) in w.iter_mut().enumerate() {
                *v = x[(i + k as i64 - 4).clamp(0, n - 1) as usize];
            }
            w.sort_unstable_by(|a, b| a.total_cmp(b));
            w[4]
        })
        .collect()
}

fn diff(b: &[f64]) -> Vec<f64> {
    b.windows(2).map(|p| p[1] - p[0]).collect()
}

fn med_diff(b: &[f64]) -> f64 {
    np::median(&diff(b))
}

fn first8(b: &[f64]) -> &[f64] {
    &b[..b.len().min(8)]
}

fn last8(b: &[f64]) -> &[f64] {
    &b[b.len().saturating_sub(8)..]
}

/// Regular chains of coarse beats: (first, last) beat index, inclusive.
fn chains(cb: &[f64]) -> Vec<(usize, usize)> {
    let ibi = diff(cb);
    let med = median_filter9_nearest(&ibi);
    let reg: Vec<bool> = ibi.iter().zip(&med).map(|(&d, &m)| (d / m - 1.0).abs() < c::REG_TOL).collect();
    let n = ibi.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !reg[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && reg[j + 1] && (ibi[j + 1] / ibi[j] - 1.0).abs() < c::STEP_TOL {
            j += 1;
        }
        if j - i + 2 >= c::MIN_CHAIN {
            out.push((i, j + 1));
        }
        i = j + 1;
    }
    out
}

/// 1, 2 or 0.5 when r is within tolerance of it.
fn ratio_class(r: f64) -> Option<f64> {
    [1.0, 2.0, 0.5].into_iter().find(|&m| (r / m - 1.0).abs() < c::OCT_TOL)
}

/// The same chain half a beat later (midpoints, plus one extrapolated at the end).
pub(super) fn shift_half(b: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut out: Vec<f64> = b.windows(2).map(|p| 0.5 * (p[0] + p[1])).collect();
    out.push(b[n - 1] + 0.5 * (b[n - 1] - b[n - 2]));
    out
}

struct Item {
    b: Vec<f64>,
    fam: bool,
}

/// Conditioned coarse beats and downbeats, and what was done. `mono` is (L+R)/2 at the file's own
/// rate; `coarse` is the neural tracker's output as is.
pub fn condition(mono: &[f32], sample_rate: u32, coarse: &Coarse) -> (Coarse, CoarseFixInfo) {
    let cb = &coarse.beats;
    let cdb = &coarse.downbeats;
    let mut info = CoarseFixInfo::default();
    let unchanged = |info: CoarseFixInfo| (coarse.clone(), info);
    if cb.len() < 2 * c::MIN_CHAIN {
        return unchanged(info);
    }
    let ch = chains(cb);
    info.chains = ch.len();
    let covered: usize = ch.iter().map(|&(a, b)| b - a + 1).sum();
    let cover = covered as f64 / cb.len() as f64;
    info.cover = np::round_to(cover, 3);
    if ch.is_empty() || cover < c::MIN_COVER {
        return unchanged(info);
    }
    let per: Vec<f64> = ch.iter().map(|&(a, b)| med_diff(&cb[a..=b])).collect();
    let dur: Vec<f64> = ch.iter().map(|&(a, b)| cb[b] - cb[a]).collect();
    // reference level: the chain period whose octave family covers the most time; inside the
    // family, the level that itself covers the most time
    let nc = ch.len();
    let fam_w: Vec<f64> = (0..nc)
        .map(|i| {
            let mut s = 0.0;
            for j in 0..nc {
                if ratio_class(per[j] / per[i]).is_some() {
                    s += dur[j];
                }
            }
            s
        })
        .collect();
    let i0 = np::argmax(&fam_w);
    let fam: Vec<usize> = (0..nc).filter(|&j| ratio_class(per[j] / per[i0]).is_some()).collect();
    let mut lvl: Vec<(f64, f64)> = Vec::new(); // (level, time), in order of first appearance
    for &j in &fam {
        let m = ratio_class(per[j] / per[i0]).unwrap();
        match lvl.iter_mut().find(|e| e.0 == m) {
            Some(e) => e.1 += dur[j],
            None => lvl.push((m, 0.0 + dur[j])),
        }
    }
    let mut m_ref = lvl[0];
    for e in &lvl[1..] {
        if e.1 > m_ref.1 {
            m_ref = *e;
        }
    }
    let m_ref = m_ref.0;
    let at_ref: Vec<f64> = fam.iter().filter(|&&j| ratio_class(per[j] / per[i0]) == Some(m_ref)).map(|&j| per[j]).collect();
    let p_ref = np::median(&at_ref);

    let (env, srl) = env_lo(mono, sample_rate);
    let mut dbv = vec![0.0; cb.len()];
    for &d in cdb {
        let dist: Vec<f64> = cb.iter().map(|&b| (b - d).abs()).collect();
        dbv[np::argmin(&dist)] += 1.0;
    }

    // --- every chain to the reference level
    let mut items: Vec<Item> = Vec::new();
    for (j, &(a, z)) in ch.iter().enumerate() {
        let mut b = cb[a..=z].to_vec();
        let Some(m) = ratio_class(per[j] / p_ref) else {
            if z - a + 1 >= c::KEEP_FOREIGN {
                items.push(Item { b, fam: false });
            } else {
                info.dropped += 1;
            }
            continue;
        };
        if m == 2.0 {
            // half tempo: add the midpoints
            let mut nb = Vec::with_capacity(2 * b.len() - 1);
            for i in 0..b.len() {
                nb.push(b[i]);
                if i + 1 < b.len() {
                    nb.push(0.5 * (b[i] + b[i + 1]));
                }
            }
            b = nb;
            info.doubled += 1;
        } else if m == 0.5 {
            // double tempo: keep one parity
            let mut par: Option<usize> = None;
            if let Some(prev) = items.last().filter(|it| it.fam) {
                let pl = prev.b[prev.b.len() - 1];
                let g = (b[0] - pl) / p_ref;
                if g < c::PHASE_GAP {
                    let f0 = (g - rint(g)).abs();
                    let h = (b[1] - pl) / p_ref;
                    let f1 = (h - rint(h)).abs();
                    if (f0 - f1).abs() > 0.2 {
                        par = Some(if f0 < f1 { 0 } else { 1 });
                    }
                }
            }
            let par = par.unwrap_or_else(|| {
                let mut e = rise(&env, srl, &b);
                let pos: Vec<f64> = e.iter().cloned().filter(|&v| v > 0.0).collect();
                if !pos.is_empty() {
                    let m = np::median(&pos) + 1e-12;
                    for v in e.iter_mut() {
                        *v /= m;
                    }
                }
                let sc: Vec<f64> = e.iter().zip(&dbv[a..=z]).map(|(&e, &d)| e + 0.5 * d).collect();
                let odd = np::sum_by(sc.len() / 2, &|i| sc[2 * i + 1]);
                let even = np::sum_by(sc.len().div_ceil(2), &|i| sc[2 * i]);
                (odd > even) as usize
            });
            b = b.into_iter().skip(par).step_by(2).collect();
            info.halved += 1;
        }
        if b.len() >= 4 {
            items.push(Item { b, fam: true });
        }
    }
    if items.is_empty() {
        return unchanged(info);
    }

    // --- one beat phase: chains that sit half a beat apart across a short gap contradict each
    // other; the side whose beats carry the low-band attacks wins
    let ni = items.len();
    let mut lab = vec![0usize; ni];
    let mut grp = vec![0usize; ni];
    for k in 1..ni {
        let (ia, ib) = (&items[k - 1], &items[k]);
        grp[k] = grp[k - 1];
        lab[k] = lab[k - 1];
        if !(ia.fam && ib.fam) {
            grp[k] = grp[k - 1] + 1;
            lab[k] = 0;
            continue;
        }
        let p = 0.5 * (med_diff(last8(&ia.b)) + med_diff(first8(&ib.b)));
        let g = (ib.b[0] - ia.b[ia.b.len() - 1]) / p;
        if g > c::SHIFT_GAP {
            grp[k] = grp[k - 1] + 1;
            lab[k] = 0;
            continue;
        }
        if ((g - rint(g)).abs() - 0.5).abs() < c::HALF_TOL {
            lab[k] = 1 - lab[k - 1];
        }
    }
    for g in 0..=grp[ni - 1] {
        let ks: Vec<usize> = (0..ni).filter(|&k| grp[k] == g).collect();
        if ks.iter().all(|&k| lab[k] == lab[ks[0]]) {
            continue;
        }
        let mut s = [0.0f64; 2];
        for &k in &ks {
            let b = &items[k].b;
            let (r0, r1) = (rise(&env, srl, b), rise(&env, srl, &shift_half(b)));
            s[lab[k]] += np::sum_by(r0.len(), &|i| r0[i] - r1[i]);
        }
        let lose = if s[0] >= s[1] { 1 } else { 0 };
        for &k in &ks {
            if lab[k] == lose {
                items[k].b = shift_half(&items[k].b);
                info.shifted += 1;
            }
        }
    }

    // --- assemble: chains, bridges between chains that agree, the original beats elsewhere
    let mut out: Vec<f64> = Vec::with_capacity(cb.len() + 64);
    let orig = |out: &mut Vec<f64>, lo_t: f64, hi_t: f64| out.extend(cb.iter().cloned().filter(|&t| t > lo_t && t < hi_t));
    let first = &items[0];
    if first.fam {
        let p = med_diff(first8(&first.b));
        let mut t = first.b[0] - p;
        while t > cb[0] - 0.5 * p && t > 0.0 {
            out.push(t);
            t -= p;
        }
    } else {
        orig(&mut out, -1.0, first.b[0] - 1e-6);
    }
    for k in 0..ni {
        let it = &items[k];
        out.extend_from_slice(&it.b);
        if k + 1 == ni {
            break;
        }
        let nx = &items[k + 1];
        let it_last = it.b[it.b.len() - 1];
        let g = nx.b[0] - it_last;
        let pa = med_diff(last8(&it.b));
        let pb = med_diff(first8(&nx.b));
        let p = 0.5 * (pa + pb);
        let n = rint(g / p) as i64;
        let agree = it.fam && nx.fam && (pa / pb - 1.0).abs() < c::OCT_TOL;
        if agree && n >= 1 && (g / n as f64 / p - 1.0).abs() < c::FILL_TOL {
            if n > 1 {
                out.extend((1..n).map(|i| it_last + g * i as f64 / n as f64));
                info.bridged += 1;
            }
        } else if agree {
            // the gap is not a whole number of beats: carry each side to the middle
            let midt = it_last + 0.5 * g;
            out.extend(np::arange(it_last + pa, midt - 0.25 * pa, pa));
            out.extend(np::arange(nx.b[0] - pb, midt + 0.25 * pb, -pb));
            info.bridged += 1;
        } else {
            orig(&mut out, it_last + 0.3 * pa, nx.b[0] - 0.3 * pb);
        }
    }
    let last = &items[ni - 1];
    let last_t = last.b[last.b.len() - 1];
    if last.fam {
        let p = med_diff(last8(&last.b));
        let mut t = last_t + p;
        while t < cb[cb.len() - 1] + 0.5 * p {
            out.push(t);
            t += p;
        }
    } else {
        orig(&mut out, last_t + 1e-6, 1e12);
    }
    out.sort_unstable_by(|a, b| a.total_cmp(b));
    // no two beats closer than 0.6 of the local interval
    let mut keep = vec![true; out.len()];
    for i in 1..out.len() {
        if out[i] - out[i - 1] < 0.6 * p_ref && keep[i - 1] {
            keep[i] = false;
        }
    }
    let nb: Vec<f64> = out.iter().zip(&keep).filter(|(_, &k)| k).map(|(&t, _)| t).collect();
    // downbeats follow their beat
    let mut nd: Vec<f64> = Vec::new();
    for &d in cdb {
        let dist: Vec<f64> = nb.iter().map(|&b| (b - d).abs()).collect();
        let i = np::argmin(&dist);
        if (nb[i] - d).abs() < 0.3 * p_ref {
            nd.push(nb[i]);
        }
    }
    nd.sort_unstable_by(|a, b| a.total_cmp(b));
    nd.dedup();
    info.changed = nb.len() != cb.len() || nb.iter().zip(cb).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) > 1e-9;
    info.p_ref = Some(np::round_to(p_ref, 5));
    (Coarse { beats: nb, downbeats: nd }, info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_filter_matches_scipy() {
        // scipy.ndimage.median_filter(x, size=9, mode="nearest"), scipy 1.16
        let x = [5.0, 1.0, 9.0, 3.0, 7.0, 2.0, 8.0, 4.0, 6.0, 0.0, 10.0, 1.5];
        assert_eq!(median_filter9_nearest(&x), vec![5.0, 5.0, 5.0, 5.0, 5.0, 4.0, 6.0, 4.0, 4.0, 2.0, 1.5, 1.5]);
        let short = [3.0, 1.0, 2.0];
        assert_eq!(median_filter9_nearest(&short), vec![3.0, 2.0, 2.0]);
        assert!(median_filter9_nearest(&[]).is_empty());
    }

    fn silent(secs: f64) -> Vec<f32> {
        vec![0.0; (secs * 8000.0) as usize]
    }

    #[test]
    fn steady_beats_pass_unchanged() {
        let beats: Vec<f64> = (0..64).map(|k| 0.5 + 0.5 * k as f64).collect();
        let coarse = Coarse { downbeats: beats.iter().step_by(4).cloned().collect(), beats };
        let (out, info) = condition(&silent(34.0), 8000, &coarse);
        assert_eq!(info.chains, 1);
        assert!(!info.changed, "{info:?}");
        assert_eq!(out.beats.len(), 64);
        assert_eq!(out.downbeats.len(), 16);
    }

    #[test]
    fn half_tempo_section_is_doubled_and_a_hole_is_bridged() {
        // 32 beats at 0.5 s, 16 beats at 1.0 s (half tempo), then a hole of 4 beats, 32 more
        let mut beats: Vec<f64> = (0..32).map(|k| 1.0 + 0.5 * k as f64).collect();
        let t = 1.0 + 0.5 * 32.0;
        beats.extend((0..16).map(|k| t + 1.0 * k as f64));
        let t = t + 16.0 + 2.0;
        beats.extend((0..32).map(|k| t + 0.5 * k as f64));
        let end = beats[beats.len() - 1];
        let (out, info) = condition(&silent(end + 2.0), 8000, &Coarse { beats, downbeats: vec![] });
        assert_eq!((info.doubled, info.halved), (1, 0), "{info:?}");
        // the same input through coarse_fix.py: chains 3, bridged 2, cover 1.012, 100 beats
        assert_eq!((info.chains, info.bridged, info.cover, out.beats.len()), (3, 2, 1.012, 100), "{info:?}");
        assert!(info.changed);
        let d = diff(&out.beats);
        assert!(d.iter().all(|&v| (v - 0.5).abs() < 1e-9), "{d:?}");
        assert_eq!(info.p_ref, Some(0.5));
    }

    #[test]
    fn too_few_beats_are_returned_as_they_are() {
        let coarse = Coarse { beats: vec![0.5, 1.0, 1.7, 2.0], downbeats: vec![0.5, 0.5] };
        let (out, info) = condition(&silent(3.0), 8000, &coarse);
        assert_eq!(out.beats, coarse.beats);
        assert_eq!(out.downbeats, coarse.downbeats);
        assert_eq!(info, CoarseFixInfo::default());
    }
}
