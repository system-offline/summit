//! Constant-tempo lattices: the period search, the robust lattice fit, the tightness test, and the
//! piecewise-constant segmentation with its boundary handling.

use serde::Serialize;

use super::np::{self, rint};
use super::Params;

/// `robust_period`: beat period of the coarse beats (their 20 ms frame quantisation averaged out).
pub fn robust_period(cb: &[f64]) -> f64 {
    let n = cb.len();
    let k = 16.min((n / 4).max(1));
    if n <= k {
        return f64::NAN;
    }
    let d: Vec<f64> = (0..n - k).map(|i| (cb[i + k] - cb[i]) / k as f64).collect();
    np::median(&d)
}

fn tukey(r: f64, c: f64) -> f64 {
    let u = (r.abs() / c).clamp(0.0, 1.0);
    let v = 1.0 - u * u;
    v * v
}

/// Weighted least squares t = a + q n. Returns a, q, cov = [var_a, cov_aq, var_q].
pub fn wline(n: &[f64], t: &[f64], w: &[f64]) -> (f64, f64, [f64; 3]) {
    let sw = np::sum(w);
    let wn: Vec<f64> = w.iter().zip(n).map(|(w, n)| w * n).collect();
    let mn = np::sum(&wn) / sw;
    let wt: Vec<f64> = w.iter().zip(t).map(|(w, t)| w * t).collect();
    let mt = np::sum(&wt) / sw;
    let v: Vec<f64> = w.iter().zip(n).map(|(w, n)| w * ((n - mn) * (n - mn))).collect();
    let snn = np::sum(&v);
    let v: Vec<f64> = (0..w.len()).map(|i| w[i] * (n[i] - mn) * (t[i] - mt)).collect();
    let q = np::sum(&v) / snn.max(1e-30);
    let a = mt - q * mn;
    let var_q = 1.0 / snn.max(1e-30);
    let var_a = 1.0 / sw + mn * mn * var_q;
    let cov_aq = -mn * var_q;
    (a, q, [var_a, cov_aq, var_q])
}

/// Period near p0 that puts the hits on a lattice (sum of periodogram magnitudes at harmonics
/// 1, 2 and 4).
pub fn rayleigh_period(tau: &[f64], w: &[f64], p0: f64, span: f64) -> (f64, f64) {
    let tmax = tau.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let tmin = tau.iter().cloned().fold(f64::INFINITY, f64::min);
    let big_t = (tmax - tmin).max(4.0 * p0);
    let (tau, w): (Vec<f64>, Vec<f64>) = if tau.len() > 500 {
        let order = np::argsort(tau);
        let keep: Vec<usize> = np::linspace(0.0, (tau.len() - 1) as f64, 500).iter().map(|&v| order[v as usize]).collect();
        (keep.iter().map(|&i| tau[i]).collect(), keep.iter().map(|&i| w[i]).collect())
    } else {
        (tau.to_vec(), w.to_vec())
    };
    let step = 0.08 * p0 / (big_t / p0) / 4.0; // fraction of a fringe
    let k = ((span * p0 / step).ceil() as usize).min(6000);
    let sw = np::sum(&w);
    let ws: Vec<f64> = w.iter().map(|v| v / sw).collect();
    let tp: Vec<f64> = tau.iter().map(|&t| 2.0 * std::f64::consts::PI * t).collect();
    let lin = np::linspace(-span, span, 2 * k + 1);
    let mut best = (0usize, f64::NEG_INFINITY);
    let mut ps = Vec::with_capacity(lin.len());
    for (i, &l) in lin.iter().enumerate() {
        let pp = p0 * (1.0 + l);
        ps.push(pp);
        let (mut c1, mut s1, mut c2, mut s2, mut c4, mut s4) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (&t, &wi) in tp.iter().zip(&ws) {
            let (s, c) = (t / pp).sin_cos();
            c1 += wi * c;
            s1 += wi * s;
            let (cc, ss) = (c * c - s * s, 2.0 * s * c);
            c2 += wi * cc;
            s2 += wi * ss;
            c4 += wi * (cc * cc - ss * ss);
            s4 += wi * (2.0 * ss * cc);
        }
        let score = (c1.hypot(s1) + c2.hypot(s2) + c4.hypot(s4)) / 3.0;
        if score > best.1 {
            best = (i, score);
        }
    }
    (ps[best.0], best.1)
}

#[derive(Clone, Debug)]
pub struct Fit {
    pub a: f64,
    /// Lattice step (period / 4).
    pub q: f64,
    pub p: f64,
    /// Residual of each hit to the lattice (ms).
    pub r: Vec<f64>,
    /// Robust inlier scatter (ms).
    pub s: f64,
    pub w: Vec<f64>,
    pub cov: [f64; 3],
    pub score: f64,
}

/// Lattice fit: tau_i ~ a + n_i * (p / 4).
pub fn fit_constant(tau: &[f64], sig: &[f64], p0: f64, span: f64, prm: &Params) -> Option<Fit> {
    let sub = 4.0;
    let m = tau.len();
    if m < 8 {
        return None;
    }
    let wcap: Vec<f64> = sig.iter().map(|&s| 1.0 / (s.max(0.1) * s.max(0.1))).collect(); // capped weights for the period search
    let (p, score) = rayleigh_period(tau, &wcap, p0, span);
    let mut q = p / sub;
    let sw = np::sum(&wcap);
    let two_pi = 2.0 * std::f64::consts::PI;
    let re: Vec<f64> = (0..m).map(|i| wcap[i] / sw * (two_pi * tau[i] / q).cos()).collect();
    let im: Vec<f64> = (0..m).map(|i| wcap[i] / sw * (two_pi * tau[i] / q).sin()).collect();
    let mut a = (np::sum(&im).atan2(np::sum(&re)) / two_pi) * q;
    // the phase is the densest residual cluster (swung/syncopated hits form a second one)
    let r: Vec<f64> = tau.iter().map(|&t| ((t - a) / q - rint((t - a) / q)) * q * 1000.0).collect();
    let edges = np::arange(-q * 500.0 - 0.5, q * 500.0 + 1.0, 1.0);
    let hist = histogram(&r, &edges, &wcap);
    let nb = hist.len();
    let sm: Vec<f64> = (0..nb)
        .map(|i| {
            let l = if i > 0 { hist[i - 1] } else { 0.0 };
            let rgt = if i + 1 < nb { hist[i + 1] } else { 0.0 };
            0.5 * l + hist[i] + 0.5 * rgt
        })
        .collect();
    let mut mode = edges[np::argmax(&sm)] + 0.5;
    let near: Vec<f64> = r.iter().cloned().filter(|&v| (v - mode).abs() < 1.5).collect();
    if near.len() >= 3 {
        mode = np::median(&near);
    }
    a += mode / 1000.0;
    let fl = prm.sigma_floor;
    let w0: Vec<f64> = sig.iter().map(|&s| 1.0 / (s.max(fl) * s.max(fl))).collect();
    let mut tol = (8.0f64).min(0.35 * q * 1000.0); // ms
    let mut s = 1.0;
    let mut w = vec![0.0; m];
    let mut cov = [0.0; 3];
    let mut n = vec![0.0; m];
    let mut r = vec![0.0; m];
    for _ in 0..12 {
        for i in 0..m {
            n[i] = rint((tau[i] - a) / q);
            r[i] = (tau[i] - a - n[i] * q) * 1000.0;
        }
        let rok: Vec<f64> = r.iter().cloned().filter(|v| v.abs() < tol).collect();
        if rok.len() < 6 {
            return None;
        }
        let med = np::median(&rok);
        let dev: Vec<f64> = rok.iter().map(|v| (v - med).abs()).collect();
        s = 1.4826 * np::median(&dev) + 1e-3;
        let c = (4.685 * s).max(0.15);
        for i in 0..m {
            w[i] = if r[i].abs() < tol { w0[i] * tukey(r[i] - med, c) } else { 0.0 };
        }
        if w.iter().filter(|&&v| v > 0.0).count() < 6 {
            return None;
        }
        let (a2, q2, c2) = wline(&n, tau, &w);
        a = a2;
        q = q2;
        cov = c2;
        tol = (tol * 0.6).min(8.0).max((6.0 * s).max(1.0));
    }
    for i in 0..m {
        n[i] = rint((tau[i] - a) / q);
        r[i] = (tau[i] - a - n[i] * q) * 1000.0;
    }
    Some(Fit { a, q, p: q * sub, r, s, w, cov, score })
}

/// `np.histogram(a, bins=edges, weights=w)` (running sums of the sorted weights, as numpy does).
fn histogram(a: &[f64], edges: &[f64], w: &[f64]) -> Vec<f64> {
    let order = np::argsort(a);
    let sa: Vec<f64> = order.iter().map(|&i| a[i]).collect();
    let mut cw = Vec::with_capacity(a.len() + 1);
    let mut acc = 0.0;
    cw.push(0.0);
    for &i in &order {
        acc += w[i];
        cw.push(acc);
    }
    let ne = edges.len();
    let cum: Vec<f64> = (0..ne)
        .map(|i| {
            let k = if i + 1 < ne { np::searchsorted(&sa, edges[i]) } else { np::searchsorted_right(&sa, edges[i]) };
            cw[k]
        })
        .collect();
    cum.windows(2).map(|c| c[1] - c[0]).collect()
}

/// Running median of residuals (ms) over 8 s windows: max |trend|, its rms, and the smallest share
/// of on-lattice hits in a window.
fn trend_stats(t: &[f64], r: &[f64], tol: f64) -> (f64, f64, f64) {
    let (span_s, min_hits) = (8.0, 6usize);
    let o = np::argsort(t);
    let t: Vec<f64> = o.iter().map(|&i| t[i]).collect();
    let r: Vec<f64> = o.iter().map(|&i| r[i]).collect();
    if t.len() < min_hits {
        return (f64::INFINITY, f64::INFINITY, 0.0);
    }
    let centers = np::arange(t[0], t[t.len() - 1] + 1e-9, span_s / 2.0);
    let mut tr = Vec::new();
    let mut share = Vec::new();
    for c in centers {
        let a = np::searchsorted(&t, c - span_s / 2.0);
        let z = np::searchsorted(&t, c + span_s / 2.0);
        if z >= a + min_hits {
            let rr = &r[a..z];
            // the window's own cluster: median of the hits near the lattice, and how many are there
            let nearl: Vec<f64> = rr.iter().cloned().filter(|v| v.abs() < tol).collect();
            share.push(nearl.len() as f64 / rr.len() as f64);
            tr.push(if nearl.len() >= 3 { np::median(&nearl) } else { np::median(rr) });
        }
    }
    if tr.is_empty() {
        return (f64::INFINITY, f64::INFINITY, 0.0);
    }
    let tmax = tr.iter().fold(f64::NEG_INFINITY, |m, v| m.max(v.abs()));
    let sq: Vec<f64> = tr.iter().map(|v| v * v).collect();
    (tmax, np::mean(&sq).sqrt(), share.iter().cloned().fold(f64::INFINITY, f64::min))
}

/// The numbers behind the tightness verdict of a lattice fit (the "why" of the classification).
#[derive(Clone, Debug, Default, Serialize)]
pub struct TightStats {
    pub inlier: f64,
    pub sigma: f64,
    pub trend_max: f64,
    pub trend_rms: f64,
    pub win_inlier_min: f64,
    pub inlier_n: f64,
}

const LOOSE_SIGMA: f64 = 1.5;
const LOOSE_TREND: f64 = 1.5;
const LOOSE_INLIER: f64 = 0.6;
const LOOSE_INLIER_N: f64 = 0.45;
const LOOSE_WMIN: f64 = 0.35;

pub fn is_tight(fit: Option<&Fit>, tau: &[f64], sig: &[f64], loose: bool, prm: &Params) -> (bool, Option<TightStats>) {
    let Some(fit) = fit else { return (false, None) };
    let r = &fit.r;
    let wc: Vec<f64> = sig.iter().map(|&s| 1.0 / (s.max(0.1) * s.max(0.1))).collect();
    let tol = if loose { (2.0f64).max(4.0 * fit.s) } else { (1.0f64).max(4.0 * fit.s) };
    let win: Vec<f64> = wc.iter().zip(r).map(|(&w, v)| if v.abs() < tol { w } else { 0.0 }).collect();
    let inl = np::sum(&win) / np::sum(&wc);
    let inl_n = r.iter().filter(|v| v.abs() < tol).count() as f64 / r.len() as f64; // by count: a small precise cluster must not pass for the track
    let ttol = if loose { (3.0f64).max(5.0 * fit.s) } else { (2.0f64).max(5.0 * fit.s) };
    let (tmax, trms, wmin) = trend_stats(tau, r, ttol);
    let st = TightStats { inlier: inl, sigma: fit.s, trend_max: tmax, trend_rms: trms, win_inlier_min: wmin, inlier_n: inl_n };
    let ok = if loose {
        inl >= LOOSE_INLIER && fit.s <= LOOSE_SIGMA && tmax <= LOOSE_TREND && wmin >= LOOSE_WMIN && inl_n >= LOOSE_INLIER_N
    } else {
        inl >= prm.tight_inlier && fit.s <= prm.tight_sigma_ms && tmax <= prm.tight_trend_ms && wmin >= 0.5 && inl_n >= 0.5
    };
    (ok, Some(st))
}

/// A constant-tempo run of hits `[i0, i1)` and, once `segment_lattice` ran, its beat lattice and
/// time range `[r0, r1)`.
#[derive(Clone, Debug)]
pub struct Seg {
    pub fit: Fit,
    pub i0: usize,
    pub i1: usize,
    /// First / last hit time.
    pub h0: f64,
    pub h1: f64,
    pub loose: bool,
    pub r0: f64,
    pub r1: f64,
    pub a_beat: f64,
    pub p_beat: f64,
    pub cov: [f64; 3],
    pub qsub: f64,
    pub n_off: f64,
    pub s_res: f64,
    pub snapped: Option<f64>,
    pub junction_ms: Option<f64>,
}

impl Seg {
    pub fn new(fit: Fit, i0: usize, i1: usize) -> Seg {
        Seg {
            cov: fit.cov,
            s_res: fit.s,
            fit,
            i0,
            i1,
            h0: 0.0,
            h1: 0.0,
            loose: false,
            r0: 0.0,
            r1: 0.0,
            a_beat: 0.0,
            p_beat: 1.0,
            qsub: 4.0,
            n_off: 0.0,
            snapped: None,
            junction_ms: None,
        }
    }
}

/// Greedy: from the first hit, grow the longest run that one constant tempo explains tightly.
/// `t` sorted. Returns segments with hit index ranges [i0, i1).
pub fn grow_segments(t: &[f64], s: &[f64], cb: &[f64], min_hits: usize, loose: bool, prm: &Params) -> Vec<Seg> {
    let n = t.len();
    let mut segs = Vec::new();
    let local_p = |a: usize, z: usize| -> f64 {
        let (lo, hi) = (t[a] - 2.0, t[z.min(n) - 1] + 2.0);
        let m: Vec<f64> = cb.iter().cloned().filter(|&c| c >= lo && c <= hi).collect();
        if m.len() > 6 {
            robust_period(&m)
        } else {
            robust_period(cb)
        }
    };
    let tight_run = |a: usize, z: usize| -> Option<Fit> {
        if z < a + min_hits {
            return None;
        }
        let f = fit_constant(&t[a..z], &s[a..z], local_p(a, z), 0.04, prm);
        let (ok, _) = is_tight(f.as_ref(), &t[a..z], &s[a..z], loose, prm);
        if ok {
            f
        } else {
            None
        }
    };
    let mut i = 0usize;
    let mut guard = 0;
    while i + min_hits < n && guard < 400 {
        guard += 1;
        let mut step = min_hits;
        let mut good: Option<(usize, Fit)> = None;
        let mut z = i + step;
        loop {
            let Some(f) = tight_run(i, z.min(n)) else { break };
            good = Some((z.min(n), f));
            if z >= n {
                break;
            }
            step *= 2;
            z = i + step;
        }
        let Some(mut g) = good else {
            i += min_hits / 3;
            continue;
        };
        let (mut lo, mut hi) = (g.0, z.min(n));
        while hi > lo + 2 {
            let mid = (lo + hi) / 2;
            match tight_run(i, mid) {
                Some(f) => {
                    lo = mid;
                    g = (mid, f);
                }
                None => hi = mid,
            }
        }
        let (z, f) = g;
        segs.push(Seg::new(f, i, z));
        i = z;
    }
    segs
}

/// Join neighbours that one lattice explains (a breakdown between them, or a split by a fill).
pub fn merge_segments(segs: Vec<Seg>, t: &[f64], s: &[f64], loose: bool, prm: &Params) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    for sgm in segs {
        if let Some(a) = out.last() {
            let pa = a.fit.p;
            if (sgm.fit.p / pa - 1.0).abs() < 2e-3 {
                let (i0, i1) = (a.i0, sgm.i1);
                let f = fit_constant(&t[i0..i1], &s[i0..i1], pa, 0.004, prm);
                let (ok, _) = is_tight(f.as_ref(), &t[i0..i1], &s[i0..i1], loose, prm);
                if ok {
                    *out.last_mut().unwrap() = Seg::new(f.unwrap(), i0, i1);
                    continue;
                }
            }
        }
        out.push(sgm);
    }
    out
}

fn lattice_ok(f: &Fit, t: f64) -> bool {
    let q = f.q;
    let r = ((t - f.a) / q - rint((t - f.a) / q)) * q * 1000.0;
    r.abs() < (1.0f64).max(5.0 * f.s)
}

/// Greedy growth lets a segment swallow a few hits of the next one: put each boundary where the
/// hits switch lattice, and trim hits at the ends that are not on the segment's lattice.
pub fn refine_boundaries(mut segs: Vec<Seg>, t: &[f64]) -> Vec<Seg> {
    for j in 0..segs.len().saturating_sub(1) {
        let (ai0, ai1, bi0, bi1) = (segs[j].i0 as i64, segs[j].i1 as i64, segs[j + 1].i0 as i64, segs[j + 1].i1 as i64);
        if bi0 - ai1 > 4 {
            continue;
        }
        let (lo, hi) = ((ai0 + 8).max(ai1 - 64), (bi1 - 8).min(bi0 + 24));
        if hi <= lo {
            continue;
        }
        // split k: hits [lo, k) to A, [k, hi) to B
        let mut sc = 0.0;
        let (mut best, mut best_k) = (0.0, 0i64);
        for (k, &tt) in t[lo as usize..hi as usize].iter().enumerate() {
            let oa = if lattice_ok(&segs[j].fit, tt) { 1.0 } else { 0.0 };
            let ob = if lattice_ok(&segs[j + 1].fit, tt) { 1.0 } else { 0.0 };
            sc += oa - ob;
            if sc > best {
                best = sc;
                best_k = k as i64 + 1;
            }
        }
        let k = (lo + best_k) as usize;
        segs[j].i1 = k;
        segs[j + 1].i0 = k;
    }
    for sgm in segs.iter_mut() {
        let ok: Vec<usize> = (sgm.i0..sgm.i1).filter(|&i| lattice_ok(&sgm.fit, t[i])).collect();
        if let (Some(&a), Some(&z)) = (ok.first(), ok.last()) {
            sgm.i0 = a;
            sgm.i1 = z + 1;
        }
    }
    segs.into_iter().filter(|s| s.i1 >= s.i0 + 8).collect()
}

/// The beat lattice of a tight segment: the beat sub-position (which quarter of the lattice is
/// the beat) from the coarse beats; final line fit on on-beat hits only; whole/half/0.1/0.01 BPM
/// snap when the data cannot tell the difference.
pub fn segment_lattice(sgm: &mut Seg, cb: &[f64], ht: &[f64], hs: &[f64], prm: &Params) {
    let f = &sgm.fit;
    let (p, a) = (f.p, f.a);
    let (t_lo, t_hi) = (sgm.h0 - 0.5 * p, sgm.h1 + 0.5 * p);
    let mut c: Vec<f64> = cb.iter().cloned().filter(|&v| v >= t_lo && v < t_hi).collect();
    if c.len() < 4 {
        c = cb.to_vec();
    }
    let two_pi = 2.0 * std::f64::consts::PI;
    let d: Vec<f64> = c.iter().map(|&v| ((v - a) / p).rem_euclid(1.0)).collect();
    let re: Vec<f64> = d.iter().map(|&v| (two_pi * v).cos()).collect();
    let im: Vec<f64> = d.iter().map(|&v| (two_pi * v).sin()).collect();
    let ang = np::mean(&im).atan2(np::mean(&re)) / two_pi;
    let sub = np::pymod(rint(ang * 4.0) as i64, 4);
    let a_b = a + sub as f64 * p / 4.0;
    let lim = (1.0f64).max(5.0 * f.s);
    let mut on_t = Vec::new();
    let mut on_s = Vec::new();
    let mut on_n = Vec::new();
    let mut on_r = Vec::new();
    for (i, &t) in ht.iter().enumerate() {
        let n4 = rint((t - a_b) / (p / 4.0));
        let r = (t - a_b - n4 * p / 4.0) * 1000.0;
        let inseg = t >= sgm.h0 - 1e-6 && t <= sgm.h1 + 1e-6;
        let n4i = n4 as i64;
        if inseg && np::pymod(n4i, 4) == 0 && r.abs() < lim {
            on_t.push(t);
            on_s.push(hs[i]);
            on_n.push(n4i.div_euclid(4) as f64);
            on_r.push(r);
        }
    }
    let (mut cov, mut qsub, mut aa, mut pp, mut s_res) = (f.cov, 4.0, a_b, p, f.s);
    let mut n_off = sub as f64; // lattice index offset of the beat phase
    if on_t.len() >= 24 {
        let med = np::median(&on_r);
        let dev: Vec<f64> = on_r.iter().map(|v| (v - med).abs()).collect();
        let c = (4.685 * (1.4826 * np::median(&dev) + 1e-3)).max(0.15);
        let fl = prm.sigma_floor;
        let w: Vec<f64> = (0..on_t.len()).map(|i| 1.0 / (on_s[i].max(fl) * on_s[i].max(fl)) * tukey(on_r[i] - med, c)).collect();
        if w.iter().filter(|&&v| v > 0.0).count() >= 12 {
            let (a2, p2, cov2) = wline(&on_n, &on_t, &w);
            let r2: Vec<f64> = (0..on_t.len()).filter(|&i| w[i] > 0.0).map(|i| (on_t[i] - a2 - on_n[i] * p2) * 1000.0).collect();
            let m2 = np::median(&r2);
            let dev: Vec<f64> = r2.iter().map(|v| (v - m2).abs()).collect();
            let s2 = 1.4826 * np::median(&dev) + 1e-3;
            aa = a2;
            pp = p2;
            cov = cov2;
            qsub = 1.0;
            s_res = s2;
            n_off = 0.0;
        }
    }
    // snap the tempo when the snapped lattice stays within the fit's own uncertainty over the segment
    let nbeats = ((sgm.h1 - sgm.h0) / pp).max(1.0);
    let se_p = cov[2].max(0.0).sqrt() * (1.0f64).max(s_res / 0.1) * qsub / 1000.0; // s per beat
    let centre = 0.5 * (sgm.h0 + sgm.h1);
    let kc = (centre - aa) / pp;
    for step in [1.0, 0.5, 0.1, 0.01] {
        let bs = rint(60.0 / pp / step) * step;
        if bs <= 0.0 {
            continue;
        }
        let ps = 60.0 / bs;
        let slip = (ps - pp).abs() * nbeats / 2.0;
        if slip < (0.15e-3f64).max(3.0 * se_p * nbeats / 2.0) && slip < 0.4e-3 {
            aa += kc * (pp - ps); // pivot at the segment centre
            pp = ps;
            sgm.snapped = Some(step);
            break;
        }
    }
    sgm.a_beat = aa;
    sgm.p_beat = pp;
    sgm.cov = cov;
    sgm.qsub = qsub;
    sgm.n_off = n_off;
    sgm.s_res = s_res;
}

/// Beats of a tight segment inside its range, with the 1-sigma of the fitted line at each.
pub fn segment_beats(sgm: &Seg, dur: f64, prm: &Params) -> (Vec<f64>, Vec<f64>) {
    let (aa, pp) = (sgm.a_beat, sgm.p_beat);
    // a beat the fit puts a hair before the start of the file (a track that starts on its first
    // beat) is the beat at 0
    let lo = sgm.r0.max(-prm.start_slack);
    let k0 = ((lo - aa) / pp - 1e-9).ceil() as i64;
    let k1 = ((sgm.r1.min(dur) - aa) / pp - 1e-9).ceil() as i64 - 1;
    let chi = (1.0f64).max(sgm.s_res / 0.1); // inflate when the scatter exceeds the nominal per-hit sigma
    let mut bt = Vec::new();
    let mut sd = Vec::new();
    let mut k = k0;
    while k <= k1 {
        bt.push((aa + k as f64 * pp).max(0.0));
        // 1-sigma of the fitted line at each beat (weights in ms^-2, abscissa in lattice steps)
        let nn = k as f64 * sgm.qsub + sgm.n_off;
        let var = sgm.cov[0] + 2.0 * nn * sgm.cov[1] + nn * nn * sgm.cov[2];
        sd.push(var.max(0.0).sqrt() * chi);
        k += 1;
    }
    (bt, sd)
}

fn on_lattice(sgm: &Seg, t: f64, tol_ms: f64) -> f64 {
    let q = sgm.p_beat / 4.0;
    let r = ((t - sgm.a_beat) / q - rint((t - sgm.a_beat) / q)) * q * 1000.0;
    if r.abs() < tol_ms {
        1.0
    } else {
        0.0
    }
}

/// Between two tight segments the hits may be too few or too odd for a segment of their own (a
/// fill, a break with only hats). Raw transient candidates still say which lattice runs there: put
/// the boundary where they switch from A's 16th lattice to B's; extend only where they agree.
pub fn bridge_gaps(segs: &mut [Seg], ct: &[f64]) {
    let tol_ms = 3.0;
    for j in 0..segs.len().saturating_sub(1) {
        let (ar1, br0) = (segs[j].r1, segs[j + 1].r0);
        let g: Vec<f64> = ct.iter().cloned().filter(|&c| c > ar1 && c < br0).collect();
        if g.len() < 4 {
            segs[j].r1 = br0;
            continue;
        }
        let oa: Vec<f64> = g.iter().map(|&t| on_lattice(&segs[j], t, tol_ms)).collect();
        let ob: Vec<f64> = g.iter().map(|&t| on_lattice(&segs[j + 1], t, tol_ms)).collect();
        let mut sc = vec![0.0];
        for i in 0..g.len() {
            sc.push(sc[i] + (oa[i] - ob[i]));
        }
        let k = np::argmax(&sc);
        let ra = if k > 0 { np::mean(&oa[..k]) } else { 1.0 };
        let rb = if k < g.len() { np::mean(&ob[k..]) } else { 1.0 };
        let split = if k >= g.len() {
            br0
        } else if k == 0 {
            ar1
        } else {
            0.5 * (g[k - 1] + g[k])
        };
        if ra >= 0.3 && rb >= 0.3 {
            segs[j].r1 = split;
            segs[j + 1].r0 = split;
        } else {
            if ra >= 0.3 && k > 0 {
                segs[j].r1 = g[k - 1] + 0.25 * segs[j].p_beat;
            }
            if rb >= 0.3 && k < g.len() {
                segs[j + 1].r0 = g[k] - 0.25 * segs[j + 1].p_beat;
            }
        }
    }
    // the ends of the track
    if let Some(a) = segs.first_mut() {
        let on: Vec<f64> = ct.iter().filter(|&&c| c < a.r0).map(|&t| on_lattice(a, t, tol_ms)).collect();
        if on.len() < 4 || np::mean(&on) >= 0.3 {
            a.r0 = f64::NEG_INFINITY;
        }
    }
    if let Some(b) = segs.last_mut() {
        let on: Vec<f64> = ct.iter().filter(|&&c| c > b.r1).map(|&t| on_lattice(b, t, tol_ms)).collect();
        if on.len() < 4 || np::mean(&on) >= 0.3 {
            b.r1 = f64::INFINITY;
        }
    }
}

/// A tempo-mapped production changes tempo ON a beat: where two adjacent segments' lattices
/// share a beat near their boundary, the boundary goes exactly there.
pub fn snap_junctions(segs: &mut [Seg]) {
    let (tol, reach) = (0.7e-3, 8i64);
    for j in 0..segs.len().saturating_sub(1) {
        let (a, b) = (segs[j].clone_lattice(), segs[j + 1].clone_lattice());
        if segs[j].r1 != segs[j + 1].r0 || !segs[j].r1.is_finite() {
            continue;
        }
        let tb = segs[j].r1;
        let k0 = rint((tb - a.0) / a.1) as i64;
        let mut best = (f64::INFINITY, 0.0, 0.0);
        for k in k0 - reach..=k0 + reach {
            let ta = a.0 + k as f64 * a.1;
            let d = (ta - b.0) / b.1;
            let d = (d - rint(d)).abs() * b.1;
            let cost = d + 1e-6 * (ta - tb).abs();
            if cost < best.0 {
                best = (cost, d, ta);
            }
        }
        if best.1 < tol {
            let r = best.2 - 0.25 * a.1.min(b.1);
            segs[j].r1 = r;
            segs[j + 1].r0 = r;
            segs[j].junction_ms = Some(best.1 * 1000.0);
        }
    }
}

impl Seg {
    fn clone_lattice(&self) -> (f64, f64) {
        (self.a_beat, self.p_beat)
    }
}
