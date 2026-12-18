//! The dynamic grid (robust Whittaker pulse through the hit onsets, drumless spans bridged by
//! tempo carry) and the best single-tempo ("static") grid.

use serde::Serialize;

use super::lattice::{wline, Seg};
use super::np::{self, rint};
use super::Params;

const BW: usize = 3;

/// Lower band (4 diagonals) of A = diag(w) + lam D'D, D = third differences; `band[i][d] = A[i+d][i]`.
fn whittaker_band(w: &[f64], lam: f64) -> Vec<[f64; BW + 1]> {
    let n = w.len();
    let c = [-1.0, 3.0, -3.0, 1.0];
    let mut g = vec![[0.0; BW + 1]; n];
    if n > BW {
        for r in 0..n - BW {
            for a in 0..=BW {
                for b in a..=BW {
                    g[r + a][b - a] += c[a] * c[b];
                }
            }
        }
    }
    for i in 0..n {
        for d in 0..=BW {
            g[i][d] *= lam;
        }
        g[i][0] += w[i];
    }
    g
}

/// In-place banded Cholesky A = L L'; `band[i][d] = L[i+d][i]` afterwards. False if not positive.
fn cholesky_band(band: &mut [[f64; BW + 1]]) -> bool {
    let n = band.len();
    for j in 0..n {
        // column j: subtract the contributions of columns j-BW..j
        let lo = j.saturating_sub(BW);
        for k in lo..j {
            let ljk = band[k][j - k];
            for d in 0..=BW {
                // row i = j + d needs L[i][k], i - k <= BW
                if j + d - k <= BW && j + d < n {
                    band[j][d] -= band[k][j + d - k] * ljk;
                }
            }
        }
        let djj = band[j][0];
        if !(djj > 0.0) {
            return false;
        }
        let l = djj.sqrt();
        band[j][0] = l;
        for d in 1..=BW {
            band[j][d] /= l;
        }
    }
    true
}

fn solve_band(l: &[[f64; BW + 1]], b: &mut [f64]) {
    let n = b.len();
    for i in 0..n {
        let mut v = b[i];
        for k in i.saturating_sub(BW)..i {
            v -= l[k][i - k] * b[k];
        }
        b[i] = v / l[i][0];
    }
    for i in (0..n).rev() {
        let mut v = b[i];
        for d in 1..=BW {
            if i + d < n {
                v -= l[i][d] * b[i + d];
            }
        }
        b[i] = v / l[i][0];
    }
}

/// Penalised smoother on a regular index: minimise sum w (y-z)^2 + lam |D^3 z|^2 (the prototype's
/// dense solve as a banded Cholesky).
pub fn whittaker(y: &[f64], w: &[f64], lam: f64) -> Vec<f64> {
    let mut band = whittaker_band(w, lam);
    let mut z: Vec<f64> = y.iter().zip(w).map(|(y, w)| w * y).collect();
    if cholesky_band(&mut band) {
        solve_band(&band, &mut z);
    } else {
        z = y.to_vec();
    }
    z
}

/// Diagonal of (diag(w) + lam D'D)^-1 (Takahashi recurrence on the banded factor).
pub fn whittaker_inv_diag(w: &[f64], lam: f64) -> Vec<f64> {
    let n = w.len();
    let mut l = whittaker_band(w, lam);
    if !cholesky_band(&mut l) {
        return vec![0.0; n];
    }
    // zb[i][d] = Z[i][i+d]
    let mut zb = vec![[0.0; BW + 1]; n];
    let z = |zb: &Vec<[f64; BW + 1]>, a: usize, b: usize| if a <= b { zb[a][b - a] } else { zb[b][a - b] };
    for i in (0..n).rev() {
        let dii = l[i][0];
        for d in (0..=BW).rev() {
            let j = i + d;
            if j >= n {
                continue;
            }
            let mut v = if d == 0 { 1.0 / (dii * dii) } else { 0.0 };
            for e in 1..=BW {
                let k = i + e;
                if k < n {
                    v -= l[i][e] / dii * z(&zb, k, j);
                }
            }
            zb[i][d] = v;
        }
    }
    zb.iter().map(|r| r[0]).collect()
}

/// Robust (Huber) Whittaker smoother at one stiffness. y in seconds, sig in ms. Returns the smooth
/// curve (s) and the weights of the last solve (for the posterior sd where it is needed).
pub fn smooth_dynamic(y: &[f64], sig: &[f64], lam: f64) -> (Vec<f64>, Vec<f64>) {
    let n = y.len();
    if n == 0 {
        return (vec![], vec![]);
    }
    let k: Vec<f64> = (0..n).map(|i| i as f64).collect();
    let w0: Vec<f64> = sig.iter().map(|&s| 1.0 / (s.max(0.05) * s.max(0.05))).collect(); // ms^-2
    let yms: Vec<f64> = y.iter().map(|&v| (v - y[0]) * 1000.0).collect();
    // remove the line (numerical conditioning)
    let (a, q, _) = wline(&k, &yms, &w0);
    let res: Vec<f64> = (0..n).map(|i| yms[i] - (a + q * k[i])).collect();
    let n_good = sig.iter().filter(|&&s| s < 5.0).count();
    let mut w = w0.clone();
    let mut used = w.clone();
    let mut z = vec![0.0; n];
    for _ in 0..4 {
        z = whittaker(&res, &w, lam);
        used.copy_from_slice(&w);
        let s = if n_good > 8 {
            let ar: Vec<f64> = (0..n).filter(|&i| sig[i] < 5.0).map(|i| (res[i] - z[i]).abs()).collect();
            1.4826 * np::median(&ar) + 0.02
        } else {
            1.0
        };
        let c = 2.5 * if s > 0.05 { s } else { 0.05 };
        for i in 0..n {
            let ar = (res[i] - z[i]).abs();
            w[i] = w0[i] * if ar <= c { 1.0 } else { c / ar.max(1e-9) };
        }
    }
    ((0..n).map(|i| y[0] + (a + q * k[i] + z[i]) / 1000.0).collect(), used)
}

#[derive(Clone, Debug, Serialize)]
pub struct Bridged {
    pub t0: f64,
    pub t1: f64,
    pub beats: i64,
    pub tracker_beats: i64,
    /// The coarse beats shaped this bridge (the tracker stayed locked through the gap).
    pub locked: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DynInfo {
    pub lam: f64,
    pub hit_share: f64,
    pub coarse_bias_ms: f64,
    pub bridged: Vec<Bridged>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microtiming_rms_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microtiming_mad_ms: Option<f64>,
}

pub struct Dynamic {
    pub beats: Vec<f64>,
    pub sd: Vec<f64>,
    /// Observed onset per beat (NaN where there is none).
    pub onsets: Vec<f64>,
    pub conf: Vec<f64>,
    pub pulse: Vec<f64>,
    pub info: DynInfo,
}

fn cummax(z: &mut [f64]) {
    for i in 1..z.len() {
        if z[i - 1] > z[i] || z[i].is_nan() {
            z[i] = z[i - 1];
        }
    }
}

/// Dynamic grid. One observation per coarse beat (the best onset near it); wrong onsets are
/// rejected against a robust smooth pulse; where there is no evidence for a while (drumless,
/// ambient) the coarse tracker is NOT trusted: the tempo of the confident sections on both sides
/// is carried through, the number of beats in the gap is whatever keeps that tempo continuous, and
/// the span is marked low-confidence. Before the first / after the last confident beat the nearest
/// confident tempo is extended.
pub fn beats_dynamic(cb: &[f64], ht: &[f64], hs: &[f64], hpos: &[f64], dur: f64, prm: &Params) -> Dynamic {
    let n = cb.len();
    let k_near: Vec<i64> = hpos.iter().map(|&p| rint(p) as i64).collect();
    let ok: Vec<bool> = (0..ht.len()).map(|i| (hpos[i] - k_near[i] as f64).abs() < 0.15 && k_near[i] >= 0 && (k_near[i] as usize) < n).collect();
    let diffs: Vec<f64> = (0..ht.len()).filter(|&i| ok[i]).map(|i| ht[i] - cb[k_near[i] as usize]).collect();
    let bias = if diffs.len() >= 8 { np::median(&diffs) } else { 0.0 };
    let mut y: Vec<f64> = cb.iter().map(|&c| c + bias).collect();
    let mut sg = vec![prm.sigma_coarse; n];
    let mut have = vec![false; n];
    for i in np::argsort(hs) {
        // best (smallest sigma) first
        if !ok[i] {
            continue;
        }
        let k = k_near[i] as usize;
        if have[k] || (ht[i] - (cb[k] + bias)).abs() > 0.060 {
            continue;
        }
        if hs[i] >= 3.0 {
            continue; // untrusted onset point: not a beat observation
        }
        y[k] = ht[i];
        sg[k] = if hs[i] > 0.3 { hs[i] } else { 0.3 };
        have[k] = true;
    }
    // reject onsets that are not the beat (ghost notes, fills, vocals): against a robust pulse
    let lam = prm.lam_dyn;
    let mut z = vec![];
    let mut used = vec![];
    for _ in 0..2 {
        (z, used) = smooth_dynamic(&y, &sg, lam);
        if have.iter().filter(|&&h| h).count() < 8 {
            break;
        }
        let rh: Vec<f64> = (0..n).filter(|&i| have[i]).map(|i| (y[i] - z[i]) * 1000.0).collect();
        let med = np::median(&rh);
        let dev: Vec<f64> = rh.iter().map(|v| (v - med).abs()).collect();
        let mad = 1.4826 * np::median(&dev);
        let lim = (12.0f64).max(4.0 * mad);
        let bad: Vec<usize> = (0..n).filter(|&i| have[i] && ((y[i] - z[i]) * 1000.0).abs() > lim).collect();
        if bad.is_empty() {
            break;
        }
        for i in bad {
            y[i] = cb[i] + bias;
            sg[i] = prm.sigma_coarse;
            have[i] = false;
        }
    }
    let n_have = have.iter().filter(|&&h| h).count();
    let mut info = DynInfo {
        lam,
        hit_share: if n > 0 { n_have as f64 / n as f64 } else { f64::NAN },
        coarse_bias_ms: bias * 1000.0,
        bridged: vec![],
        microtiming_rms_ms: None,
        microtiming_mad_ms: None,
    };
    if n_have < 8 {
        cummax(&mut z);
        let sd = whittaker_inv_diag(&used, lam).iter().map(|v| v.max(0.0).sqrt()).collect();
        return Dynamic { beats: z.clone(), sd, onsets: vec![f64::NAN; n], conf: vec![0.2; n], pulse: z, info };
    }

    // ---- re-index: confident runs kept, long gaps bridged by tempo carry
    let hk: Vec<usize> = (0..n).filter(|&i| have[i]).collect();
    const GAP: usize = 6;
    let local_p = |k: usize, side: i32| -> f64 {
        let mut idx: Vec<usize> = if side < 0 {
            let v: Vec<usize> = hk.iter().cloned().filter(|&h| h <= k).collect();
            v[v.len().saturating_sub(9)..].to_vec()
        } else {
            hk.iter().cloned().filter(|&h| h >= k).take(9).collect()
        };
        if idx.len() < 3 {
            idx = if side > 0 { hk.iter().cloned().take(9).collect() } else { hk[hk.len().saturating_sub(9)..].to_vec() };
        }
        let (a, b) = (idx[0], idx[idx.len() - 1]);
        (y[b] - y[a]) / (b - a).max(1) as f64
    };
    // new sequence: observation, sigma, has-hit, confidence
    let (mut ys, mut ws, mut hv, mut cf) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for pair in hk.windows(2) {
        let (a_, b_) = (pair[0], pair[1]);
        ys.push(y[a_]);
        ws.push(sg[a_]);
        hv.push(true);
        cf.push(1.0);
        let m = b_ - a_ - 1;
        if m == 0 {
            continue;
        }
        if m < GAP {
            for k in a_ + 1..b_ {
                ys.push(y[k]);
                ws.push(sg[k]);
                hv.push(false);
                cf.push(0.6);
            }
            continue;
        }
        let (pa, pb) = (local_p(a_, -1), local_p(b_, 1));
        let pm = 0.5 * (pa + pb);
        let span = y[b_] - y[a_];
        let mut n_true = rint(span / pm) as i64;
        if n_true < 1 || (span / n_true.max(1) as f64 / pm - 1.0).abs() > 0.04 {
            n_true = (b_ - a_) as i64; // the tempo itself changes across the gap: keep the tracker's count
        }
        // Where the coarse tracker stayed locked through the gap (regular beats, the same count
        // as the tempo carry), its beats shape the bridge: pinned to the hits at both ends (their
        // offsets from the coarse beats interpolated across), loosely weighted. Elsewhere the
        // bridge is free (uniform, tempo-continuous).
        let ibi_g: Vec<f64> = cb[a_..=b_].windows(2).map(|w| w[1] - w[0]).collect();
        let med_g = np::median(&ibi_g);
        let locked = n_true == (b_ - a_) as i64 && ibi_g.iter().map(|d| (d / med_g - 1.0).abs()).fold(0.0, f64::max) < prm.bridge_reg_tol;
        if locked {
            let (oa, ob) = (y[a_] - cb[a_], y[b_] - cb[b_]);
            for k in a_ + 1..b_ {
                ys.push(cb[k] + oa + (ob - oa) * (k - a_) as f64 / (b_ - a_) as f64);
                ws.push(prm.sigma_coarse);
                hv.push(false);
                cf.push(0.2);
            }
        } else {
            for j in 1..n_true {
                ys.push(y[a_] + span * j as f64 / n_true as f64);
                ws.push(400.0);
                hv.push(false);
                cf.push(0.2);
            }
        }
        info.bridged.push(Bridged { t0: y[a_], t1: y[b_], beats: n_true, tracker_beats: (b_ - a_) as i64, locked });
    }
    let last = hk[hk.len() - 1];
    ys.push(y[last]);
    ws.push(sg[last]);
    hv.push(true);
    cf.push(1.0);
    let (mut z, _) = smooth_dynamic(&ys, &ws, lam);
    cummax(&mut z);
    let m = ys.len();
    let mut out: Vec<f64> = (0..m).map(|i| if hv[i] { ys[i] } else { z[i] }).collect();
    // monotonic safety: a followed hit may not cross its neighbours
    for i in 1..m {
        if out[i] <= out[i - 1] + 0.05 {
            out[i] = if out[i - 1] + 0.05 > z[i] { out[i - 1] + 0.05 } else { z[i] };
        }
    }
    let resid: Vec<f64> = (0..m).filter(|&i| hv[i]).map(|i| (ys[i] - z[i]) * 1000.0).collect();
    let sq: Vec<f64> = resid.iter().map(|v| v * v).collect();
    info.microtiming_rms_ms = Some(np::mean(&sq).sqrt());
    let med = np::median(&resid);
    let dev: Vec<f64> = resid.iter().map(|v| (v - med).abs()).collect();
    info.microtiming_mad_ms = Some(1.4826 * np::median(&dev));
    let sd_mid: Vec<f64> = (0..m).map(|i| if hv[i] { ws[i].max(0.3) } else if cf[i] > 0.5 { 5.0 } else { 15.0 }).collect();
    // ---- ends: extend the nearest confident tempo
    let (p_a, p_z) = (local_p(hk[0], 1), local_p(last, -1));
    const CAP: usize = 200_000; // the prototype has no bound (a non-positive period would never end)
    let (mut pb, mut pp, mut psd) = (Vec::new(), Vec::new(), Vec::new());
    let (mut b0, mut u0, mut s0) = (out[0], z[0], sd_mid[0]);
    while p_a > 0.0 && b0 - p_a >= 0.0 && pb.len() < CAP {
        b0 -= p_a;
        u0 -= p_a;
        s0 = (s0 + 2.0).min(50.0);
        pb.push(b0);
        pp.push(u0);
        psd.push(s0);
    }
    let np_ = pb.len();
    let mut d = Dynamic { beats: Vec::new(), sd: Vec::new(), onsets: Vec::new(), conf: Vec::new(), pulse: Vec::new(), info };
    d.beats.extend(pb.iter().rev());
    d.pulse.extend(pp.iter().rev());
    d.sd.extend(psd.iter().rev());
    d.onsets.extend(std::iter::repeat(f64::NAN).take(np_));
    d.conf.extend(std::iter::repeat(0.2).take(np_));
    d.beats.extend(&out);
    d.pulse.extend(&z);
    d.sd.extend(&sd_mid);
    d.onsets.extend((0..m).map(|i| if hv[i] { ys[i] } else { f64::NAN }));
    d.conf.extend(&cf);
    let (mut b1, mut u1, mut s1) = (out[m - 1], z[m - 1], sd_mid[m - 1]);
    let mut added = 0;
    while p_z > 0.0 && b1 + p_z < dur && added < CAP {
        b1 += p_z;
        u1 += p_z;
        s1 = (s1 + 2.0).min(50.0);
        d.beats.push(b1);
        d.pulse.push(u1);
        d.sd.push(s1);
        d.onsets.push(f64::NAN);
        d.conf.push(0.2);
        added += 1;
    }
    d
}

fn tukey(r: f64, c: f64) -> f64 {
    let u = (r.abs() / c).clamp(0.0, 1.0);
    let v = 1.0 - u * u;
    v * v
}

/// The best single-tempo grid: the longest machine-tight segment's lattice when there is one,
/// else a robust line through the confident beats. Returns (bpm, anchor time of a beat, beats).
pub fn static_grid(beats: &[f64], conf: &[f64], src: &[i64], segs: &[Seg], dur: f64, prm: &Params) -> (f64, f64, Vec<f64>) {
    let nb = beats.len();
    let mut best: Option<(usize, f64, f64)> = None;
    for (j, s) in segs.iter().enumerate() {
        let m = src.iter().filter(|&&v| v == j as i64).count();
        if m >= 16 && best.map_or(true, |b| m > b.0) {
            best = Some((m, s.a_beat, s.p_beat));
        }
    }
    let (a, p) = match best {
        Some(b) if b.0 as f64 >= 0.4 * nb as f64 => (b.1, b.2),
        _ => {
            if nb < 2 {
                return (f64::NAN, f64::NAN, vec![]);
            }
            let k: Vec<f64> = (0..nb).map(|i| i as f64).collect();
            let w: Vec<f64> = conf.iter().map(|&c| if c >= 0.9 { 1.0 } else if c >= 0.5 { 0.2 } else { 0.02 }).collect();
            let (mut a, mut p, _) = wline(&k, beats, &w);
            let n_conf = conf.iter().filter(|&&c| c >= 0.5).count();
            for _ in 0..8 {
                let r: Vec<f64> = (0..nb).map(|i| (beats[i] - a - k[i] * p) * 1000.0).collect();
                let sc = if n_conf > 4 {
                    let rc: Vec<f64> = (0..nb).filter(|&i| conf[i] >= 0.5).map(|i| r[i]).collect();
                    let med = np::median(&rc);
                    let dev: Vec<f64> = rc.iter().map(|v| (v - med).abs()).collect();
                    1.4826 * np::median(&dev) + 0.5
                } else {
                    20.0
                };
                let medr = np::median(&r);
                let c = (4.685 * sc).max(5.0);
                let w2: Vec<f64> = (0..nb).map(|i| w[i] * tukey(r[i] - medr, c) + 1e-9).collect();
                let (a2, p2, _) = wline(&k, beats, &w2);
                a = a2;
                p = p2;
            }
            let bs = rint(60.0 / p);
            if (60.0 / bs - p).abs() * nb as f64 / 2.0 < 0.010 {
                // a whole BPM within 10 ms over the track
                let kc = nb as f64 / 2.0;
                a += kc * (p - 60.0 / bs);
                p = 60.0 / bs;
            }
            (a, p)
        }
    };
    if !(p > 0.0) || !a.is_finite() {
        return (f64::NAN, f64::NAN, vec![]);
    }
    let k0 = ((-prm.start_slack - a) / p - 1e-9).ceil() as i64;
    let k1 = ((dur - a) / p).floor() as i64;
    let sb: Vec<f64> = (k0..=k1).map(|k| (a + k as f64 * p).max(0.0)).collect();
    (60.0 / p, sb.first().cloned().unwrap_or(a), sb)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dense reference: A = diag(w) + lam D'D, solved and inverted by Gauss-Jordan.
    fn dense(w: &[f64], lam: f64, y: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let n = w.len();
        let mut a = vec![vec![0.0; 2 * n + 1]; n];
        let c = [-1.0, 3.0, -3.0, 1.0];
        for r in 0..n - 3 {
            for i in 0..4 {
                for j in 0..4 {
                    a[r + i][r + j] += lam * c[i] * c[j];
                }
            }
        }
        for i in 0..n {
            a[i][i] += w[i];
            a[i][n + i] = 1.0;
            a[i][2 * n] = w[i] * y[i];
        }
        for i in 0..n {
            let p = a[i][i];
            for v in a[i].iter_mut() {
                *v /= p;
            }
            for k in 0..n {
                if k != i {
                    let f = a[k][i];
                    let row = a[i].clone();
                    for (v, r) in a[k].iter_mut().zip(&row) {
                        *v -= f * r;
                    }
                }
            }
        }
        ((0..n).map(|i| a[i][2 * n]).collect(), (0..n).map(|i| a[i][n + i]).collect())
    }

    #[test]
    fn banded_whittaker_equals_the_dense_solve() {
        let n = 40;
        let w: Vec<f64> = (0..n).map(|i| 0.0025 + ((i * 7) % 5) as f64 * 2.0).collect();
        let y: Vec<f64> = (0..n).map(|i| ((i * 13) % 11) as f64 - 5.0 + 0.1 * i as f64).collect();
        let (z, d) = dense(&w, 30.0, &y);
        let zb = whittaker(&y, &w, 30.0);
        let db = whittaker_inv_diag(&w, 30.0);
        for i in 0..n {
            assert!((z[i] - zb[i]).abs() < 1e-9, "z[{i}] {} vs {}", z[i], zb[i]);
            assert!((d[i] - db[i]).abs() < 1e-9 * d[i].abs().max(1.0), "diag[{i}] {} vs {}", d[i], db[i]);
        }
    }
}
