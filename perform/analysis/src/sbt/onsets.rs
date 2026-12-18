//! Transient candidates and the per-hit onset rules (`find_candidates`, `cfd_onset`, `foot_onset`).

use super::dsp::find_peaks;
use super::np;
use super::Params;

/// Transient candidates from the attack-band envelope: sample indices and strengths.
pub fn find_candidates(envh: &[f32], sr: f64, prm: &Params) -> (Vec<i64>, Vec<f64>) {
    let ms = sr / 1000.0;
    let n = envh.len();
    let step = (np::rint(0.25 * ms) as i64).max(1);
    let (w3, w12, w1) = ((3.0 * ms) as i64, (12.0 * ms) as i64, (1.0 * ms) as i64);
    let nn = n as i64;
    let eps = 1e-3 * ((np::sum_by(n, &|i| (envh[i] as f64) * (envh[i] as f64)) / n as f64).sqrt() + 1e-9);
    let nt = if n == 0 { 0 } else { (n as i64 + step - 1) / step };
    let mut after = Vec::with_capacity(nt as usize);
    let mut nov = Vec::with_capacity(nt as usize);
    // float64 running sum of the envelope, kept in a ring that spans one step's windows
    let mask = ((w12 + w3 + 2) as usize).next_power_of_two() - 1;
    let mut ring = vec![0.0f64; mask + 1];
    let (mut acc, mut have) = (0.0f64, 0usize); // ring holds c[j] for j <= have
    for k in 0..nt {
        let t = k * step;
        let a1 = t.clamp(0, nn) as usize;
        let z1 = (t + w3).clamp(0, nn) as usize;
        let a0 = (t - w12).clamp(0, nn) as usize;
        let z0 = (t - w1).clamp(0, nn) as usize;
        while have < z1 {
            acc += envh[have] as f64;
            have += 1;
            ring[have & mask] = acc;
        }
        let af = (ring[z1 & mask] - ring[a1 & mask]) / (z1 as i64 - a1 as i64).max(1) as f64;
        let bf = (ring[z0 & mask] - ring[a0 & mask]) / (z0 as i64 - a0 as i64).max(1) as f64;
        after.push(af);
        nov.push(((af + eps) / (bf + eps)).ln());
    }
    let (pk, heights) = find_peaks(&nov, (1.8f64).ln(), (30.0 * ms / step as f64) as usize);
    let p99 = np::percentile(&after, 99.0);
    // A rise this far below the track's loud attacks, and no more than a few times the band's
    // typical level, is not a hit: it is the ripple of sustained tones leaking into the attack
    // band (their beating makes "onsets" at every phase).
    let floor = (prm.cand_floor * p99).min(prm.cand_floor_med * np::median(&after));
    let (mut cands, mut strength) = (Vec::new(), Vec::new());
    for (&p, &h) in pk.iter().zip(&heights) {
        if after[p] >= floor {
            cands.push(p as i64 * step);
            strength.push(h * (after[p] / (p99 + 1e-12)).sqrt().clamp(0.0, 1.0));
        }
    }
    (cands, strength)
}

/// `cfd_onset` on a float64 envelope: baseline = median over 8..2 ms before the hit, peak = max in
/// the first 4 ms of the rise, onset = last upward crossing of b + frac (p - b) before the peak.
/// Returns (fractional sample index, quality = (p - b) / (b + eps)).
pub fn cfd_onset(env: &[f64], sr: f64, i_guess: i64, frac: f64) -> (f64, f64) {
    let ms = sr / 1000.0;
    let n = env.len() as i64;
    let at = |j: i64| env[if j < 0 { (j + n) as usize } else { j as usize }];
    let mut on = i_guess as f64;
    let mut q = 0.0;
    for _ in 0..3 {
        let i0 = np::rint(on) as i64;
        let a = ((i0 as f64 - 8.0 * ms) as i64).max(0);
        let z = ((i0 as f64 - 2.0 * ms) as i64).max(1);
        let b = if z > a { np::median(&env[(a.min(n)) as usize..(z.min(n)) as usize]) } else { 0.0 };
        let pa = (i0 - (1.0 * ms) as i64).max(0);
        let pz = (i0 + (4.0 * ms) as i64 + 1).min(n);
        if pz <= pa + 1 {
            return (on, 0.0);
        }
        let ip = pa + np::argmax(&env[pa as usize..pz as usize]) as i64;
        let p = env[ip as usize];
        if p <= b {
            return (on, 0.0);
        }
        let thr = b + frac * (p - b);
        let mut j = ip;
        let lo = (pa - (3.0 * ms) as i64).max(1);
        while j > lo && at(j - 1) >= thr {
            j -= 1;
        }
        let new = if at(j - 1) < thr {
            let d = at(j) - at(j - 1);
            (j - 1) as f64 + (thr - at(j - 1)) / if 1e-20 > d { 1e-20 } else { d }
        } else {
            j as f64
        };
        q = (p - b) / (b + 1e-9);
        if (new - on).abs() < 0.01 {
            on = new;
            break;
        }
        on = new;
    }
    (on, q)
}

/// `cfd_onset` on the float32 envelope of the whole track, returning the onset in SECONDS.
///
/// The prototype runs on numpy 2 scalars: with a float32 envelope the crossing threshold is
/// compared in float32 and the interpolated sample position `(j - 1) + ...` is itself a float32
/// (so is `on / sr`), i.e. late in a track the result is quantised to 0.5..2 samples. That is
/// reproduced here bit for bit, because these onsets are observations of the dynamic grid.
pub fn cfd_onset_f32_seconds(env: &[f32], sr: u32, i_guess: i64, frac: f64) -> (f64, f64) {
    let ms = sr as f64 / 1000.0;
    let n = env.len() as i64;
    let at = |j: i64| env[if j < 0 { (j + n) as usize } else { j as usize }];
    // `on` is a Python float until the first interpolated estimate, then a numpy float32
    let mut on = i_guess as f64;
    let mut on_is_f32 = false;
    let mut q = 0.0;
    for _ in 0..3 {
        let i0 = np::rint(on) as i64;
        let a = ((i0 as f64 - 8.0 * ms) as i64).max(0);
        let z = ((i0 as f64 - 2.0 * ms) as i64).max(1);
        let b = if z > a { np::median_f32(&env[(a.min(n)) as usize..(z.min(n)) as usize]) as f64 } else { 0.0 };
        let pa = (i0 - (1.0 * ms) as i64).max(0);
        let pz = (i0 + (4.0 * ms) as i64 + 1).min(n);
        if pz <= pa + 1 {
            return (finish(on, on_is_f32, sr), 0.0);
        }
        let ip = pa + np::argmax_f32(&env[pa as usize..pz as usize]) as i64;
        let p = env[ip as usize] as f64;
        if p <= b {
            return (finish(on, on_is_f32, sr), 0.0);
        }
        let thr = b + frac * (p - b);
        let thr32 = thr as f32;
        let mut j = ip;
        let lo = (pa - (3.0 * ms) as i64).max(1);
        while j > lo && at(j - 1) >= thr32 {
            j -= 1;
        }
        let (new, new_is_f32) = if at(j - 1) < thr32 {
            let d = at(j) - at(j - 1);
            let den = if 1e-20f32 > d { 1e-20f32 } else { d };
            (((j - 1) as f32 + (thr32 - at(j - 1)) / den) as f64, true)
        } else {
            (j as f64, false)
        };
        q = (p - b) / (b + 1e-9);
        let close = if new_is_f32 || on_is_f32 {
            ((new as f32) - (on as f32)).abs() < 0.01f32
        } else {
            (new - on).abs() < 0.01
        };
        on = new;
        on_is_f32 = new_is_f32;
        if close {
            break;
        }
    }
    (finish(on, on_is_f32, sr), q)
}

fn finish(on: f64, is_f32: bool, sr: u32) -> f64 {
    if is_f32 {
        ((on as f32) / (sr as f32)) as f64
    } else {
        on / sr as f64
    }
}

/// Start of a soft attack in an averaged (clean) waveform: the first sample after `i_from` where
/// |w| leaves the pre-hit noise (4 sigma, at least 3 % of the early peak), walked back along the
/// rising edge to its extrapolated zero.
pub fn foot_onset(w: &[f64], sr: f64, i_from: i64) -> Option<f64> {
    let ms = sr / 1000.0;
    let a: Vec<f64> = w.iter().map(|v| v.abs()).collect();
    let len = a.len() as i64;
    let i_from_u = i_from.clamp(0, len) as usize;
    let pre = &a[(i_from - (6.0 * ms) as i64).clamp(0, len) as usize..i_from_u];
    let noise = if pre.is_empty() {
        0.0
    } else {
        let sq: Vec<f64> = pre.iter().map(|v| v * v).collect();
        np::mean(&sq).sqrt()
    };
    let z = len.min(i_from + (14.0 * ms) as i64);
    if z <= i_from + 2 {
        return None;
    }
    let win = &a[i_from_u..z as usize];
    let p = win.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let thr = if 0.03 * p > 4.0 * noise { 0.03 * p } else { 4.0 * noise };
    if p <= thr {
        return None;
    }
    let k = i_from + win.iter().position(|&v| v > thr).unwrap_or(0) as i64;
    if k <= 0 {
        return None;
    }
    let ku = k as usize;
    let pmax = |d: f64| if 1e-20 > d { 1e-20 } else { d };
    let t1 = if a[ku - 1] < thr { (k - 1) as f64 + (thr - a[ku - 1]) / pmax(a[ku] - a[ku - 1]) } else { k as f64 };
    // second crossing at 3x the threshold -> extrapolate the edge back to zero (linear)
    let thr3 = if 0.5 * p < 3.0 * thr { 0.5 * p } else { 3.0 * thr };
    let k3 = k + a[ku..z as usize].iter().position(|&v| v > thr3).unwrap_or(0) as i64;
    if k3 > k {
        let k3u = k3 as usize;
        let t3 = (k3 - 1) as f64 + (thr3 - a[k3u - 1]) / pmax(a[k3u] - a[k3u - 1]);
        let t0 = t1 - (t3 - t1) * thr / pmax(thr3 - thr);
        let floor = t1 - 2.0 * ms;
        return Some(if floor > t0 { floor } else { t0 });
    }
    Some(t1)
}
