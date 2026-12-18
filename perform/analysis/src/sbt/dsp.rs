//! Filters and peak picking equivalent to the scipy calls of the prototype: Butterworth
//! second-order sections (`scipy.signal.butter(..., output="sos")`), `sosfilt`, `sosfiltfilt`
//! (odd padding, steady-state initial conditions), the zero-phase boxcar, `medfilt` and
//! `find_peaks(height=, distance=)`.

use realfft::num_complex::Complex;

type C = Complex<f64>;
pub type Sos = Vec<[f64; 6]>;

#[derive(Clone, Copy, Debug)]
pub enum Band {
    High(f64),
    Pass(f64, f64),
}

/// `scipy.signal.butter(n, f, "hp" | "bp", fs=fs, output="sos")`. `n` must be even (all poles in
/// conjugate pairs), which is all the tracker uses.
pub fn butter_sos(n: usize, band: Band, fs: f64) -> Sos {
    assert!(n >= 2 && n % 2 == 0, "even orders only");
    let pi = std::f64::consts::PI;
    // analog prototype (buttap)
    let proto: Vec<C> = (0..n)
        .map(|i| {
            let m = -(n as f64) + 1.0 + 2.0 * i as f64;
            -(C::new(0.0, pi * m / (2.0 * n as f64))).exp()
        })
        .collect();
    let warp = |f: f64| 4.0 * (pi * (2.0 * f / fs) / 2.0).tan();
    // analog band transform: poles, number of zeros at s = 0, gain
    let (poles, k): (Vec<C>, f64) = match band {
        Band::High(f) => {
            let wo = warp(f);
            let den: C = proto.iter().map(|p| -p).product();
            (proto.iter().map(|p| C::new(wo, 0.0) / p).collect(), (C::new(1.0, 0.0) / den).re)
        }
        Band::Pass(f1, f2) => {
            let (w1, w2) = (warp(f1), warp(f2));
            let bw = w2 - w1;
            let wo2 = w1 * w2;
            let mut out = Vec::with_capacity(2 * n);
            let lp: Vec<C> = proto.iter().map(|p| p * (bw / 2.0)).collect();
            for p in &lp {
                out.push(p + (p * p - wo2).sqrt());
            }
            for p in &lp {
                out.push(p - (p * p - wo2).sqrt());
            }
            (out, bw.powi(n as i32))
        }
    };
    // bilinear transform (fs = 2): the n zeros at s = 0 go to z = +1; the zeros at infinity to -1
    let fs2 = 4.0;
    let pz: Vec<C> = poles.iter().map(|p| (fs2 + p) / (fs2 - p)).collect();
    let n_zero_s0 = n;
    let num: C = (0..n_zero_s0).map(|_| C::new(fs2, 0.0)).product();
    let den: C = poles.iter().map(|p| fs2 - p).product();
    let kz = k * (num / den).re;
    let mut zeros: Vec<f64> = vec![1.0; n_zero_s0];
    zeros.extend(std::iter::repeat(-1.0).take(poles.len() - n_zero_s0));

    // zpk2sos (pairing "nearest"): one pole of each conjugate pair, worst (closest to the unit
    // circle) last; each takes the nearest remaining zero, then the nearest remaining real zero.
    let mut half: Vec<C> = pz.iter().cloned().filter(|p| p.im > 0.0).collect();
    assert_eq!(half.len() * 2, pz.len(), "complex pole pairs only");
    let ns = half.len();
    let mut sos = vec![[0.0; 6]; ns];
    for si in (0..ns).rev() {
        let mut wi = 0;
        for i in 1..half.len() {
            if (1.0 - half[i].norm()).abs() < (1.0 - half[wi].norm()).abs() {
                wi = i;
            }
        }
        let p1 = half.remove(wi);
        let take = |zs: &mut Vec<f64>| -> f64 {
            let mut zi = 0;
            for i in 1..zs.len() {
                if (C::new(zs[i], 0.0) - p1).norm() < (C::new(zs[zi], 0.0) - p1).norm() {
                    zi = i;
                }
            }
            zs.remove(zi)
        };
        let z1 = take(&mut zeros);
        let z2 = take(&mut zeros);
        sos[si] = [1.0, -(z1 + z2), z1 * z2, 1.0, -2.0 * p1.re, p1.re * p1.re + p1.im * p1.im];
    }
    for v in &mut sos[0][..3] {
        *v *= kz;
    }
    sos
}

/// `scipy.signal.sosfilt_zi`: the state of each section for a unit step input.
pub fn sosfilt_zi(sos: &[[f64; 6]]) -> Vec<[f64; 2]> {
    let mut scale = 1.0;
    sos.iter()
        .map(|s| {
            let (b0, b1, b2, a1, a2) = (s[0], s[1], s[2], s[4], s[5]);
            let (bb0, bb1) = (b1 - a1 * b0, b2 - a2 * b0);
            let det = 1.0 + a1 + a2;
            let z0 = (bb0 + bb1) / det;
            let z1 = ((1.0 + a1) * bb1 - a2 * bb0) / det;
            let zi = [scale * z0, scale * z1];
            scale *= (b0 + b1 + b2) / (1.0 + a1 + a2);
            zi
        })
        .collect()
}

/// `scipy.signal.sosfilt` in place (direct form II transposed, all sections per sample).
pub fn sosfilt_in_place(sos: &[[f64; 6]], zi: &mut [[f64; 2]], x: &mut [f64]) {
    match sos.len() {
        1 => {
            let s = sos[0];
            let (mut z0, mut z1) = (zi[0][0], zi[0][1]);
            for v in x.iter_mut() {
                let xc = *v;
                let xn = s[0] * xc + z0;
                z0 = s[1] * xc - s[4] * xn + z1;
                z1 = s[2] * xc - s[5] * xn;
                *v = xn;
            }
            zi[0] = [z0, z1];
        }
        2 => {
            let (s, t) = (sos[0], sos[1]);
            let (mut z0, mut z1, mut y0, mut y1) = (zi[0][0], zi[0][1], zi[1][0], zi[1][1]);
            for v in x.iter_mut() {
                let xc = *v;
                let xn = s[0] * xc + z0;
                z0 = s[1] * xc - s[4] * xn + z1;
                z1 = s[2] * xc - s[5] * xn;
                let yn = t[0] * xn + y0;
                y0 = t[1] * xn - t[4] * yn + y1;
                y1 = t[2] * xn - t[5] * yn;
                *v = yn;
            }
            zi[0] = [z0, z1];
            zi[1] = [y0, y1];
        }
        _ => {
            for v in x.iter_mut() {
                let mut xc = *v;
                for (s, z) in sos.iter().zip(zi.iter_mut()) {
                    let xn = s[0] * xc + z[0];
                    z[0] = s[1] * xc - s[4] * xn + z[1];
                    z[1] = s[2] * xc - s[5] * xn;
                    xc = xn;
                }
                *v = xc;
            }
        }
    }
}

/// `scipy.signal.sosfilt(sos, x)` (zero initial state) of a float32 signal.
pub fn sosfilt(sos: &[[f64; 6]], x: &[f32]) -> Vec<f64> {
    let mut y: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    let mut zi = vec![[0.0; 2]; sos.len()];
    sosfilt_in_place(sos, &mut zi, &mut y);
    y
}

/// `scipy.signal.sosfiltfilt(sos, x)` of a float32 signal (the odd extension is formed in float32,
/// as scipy does for a float32 input; everything after it in float64).
pub fn sosfiltfilt(sos: &[[f64; 6]], x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let ntaps = 2 * sos.len() + 1
        - sos.iter().filter(|s| s[2] == 0.0).count().min(sos.iter().filter(|s| s[5] == 0.0).count());
    let edge = 3 * ntaps;
    if n <= edge {
        // scipy raises here; a signal this short never reaches the tracker
        return x.iter().map(|&v| v as f64).collect();
    }
    let mut ext: Vec<f64> = Vec::with_capacity(n + 2 * edge);
    for i in 0..edge {
        ext.push((2.0f32 * x[0] - x[edge - i]) as f64);
    }
    ext.extend(x.iter().map(|&v| v as f64));
    for i in 0..edge {
        ext.push((2.0f32 * x[n - 1] - x[n - 2 - i]) as f64);
    }
    let zi0 = sosfilt_zi(sos);
    let x0 = ext[0];
    let mut zi: Vec<[f64; 2]> = zi0.iter().map(|z| [z[0] * x0, z[1] * x0]).collect();
    sosfilt_in_place(sos, &mut zi, &mut ext);
    let y0 = ext[ext.len() - 1];
    ext.reverse();
    let mut zi: Vec<[f64; 2]> = zi0.iter().map(|z| [z[0] * y0, z[1] * y0]).collect();
    sosfilt_in_place(sos, &mut zi, &mut ext);
    ext.reverse();
    ext.drain(..edge);
    ext.truncate(n);
    ext
}

/// The prototype's `boxcar`: zero-phase moving average over `n | 1` samples, shrinking at the
/// ends, computed from a float64 running sum and returned as float32.
pub fn boxcar(x: &[f32], n: usize) -> Vec<f32> {
    let n = n.max(1) | 1;
    if n == 1 {
        return x.to_vec();
    }
    let len = x.len();
    let mut c = Vec::with_capacity(len + 1);
    let mut acc = 0.0f64;
    c.push(0.0);
    for &v in x {
        acc += v as f64;
        c.push(acc);
    }
    let h = n / 2;
    (0..len)
        .map(|i| {
            let a = i.saturating_sub(h);
            let z = (i + h + 1).min(len);
            ((c[z] - c[a]) / (z - a) as f64) as f32
        })
        .collect()
}

/// `scipy.signal.medfilt(x, k)` (zero padded at the ends; k odd).
pub fn medfilt(x: &[f64], k: usize) -> Vec<f64> {
    let h = k / 2;
    let n = x.len();
    let mut w = vec![0.0; k];
    (0..n)
        .map(|i| {
            for (j, slot) in w.iter_mut().enumerate() {
                let idx = i as isize + j as isize - h as isize;
                *slot = if idx >= 0 && (idx as usize) < n { x[idx as usize] } else { 0.0 };
            }
            w.sort_unstable_by(|a, b| a.total_cmp(b));
            w[h]
        })
        .collect()
}

/// `scipy.signal.find_peaks(x, height=height, distance=distance)`: indices and heights.
pub fn find_peaks(x: &[f64], height: f64, distance: usize) -> (Vec<usize>, Vec<f64>) {
    let n = x.len();
    // local maxima (a plateau counts once, at its middle)
    let mut peaks = Vec::new();
    let mut i = 1;
    while i + 1 < n {
        if x[i - 1] < x[i] {
            let mut ahead = i + 1;
            while ahead < n - 1 && x[ahead] == x[i] {
                ahead += 1;
            }
            if x[ahead] < x[i] {
                peaks.push((i + ahead - 1) / 2);
                i = ahead;
            }
        }
        i += 1;
    }
    peaks.retain(|&p| x[p] >= height);
    let m = peaks.len();
    let mut keep = vec![true; m];
    if distance >= 1 && m > 0 {
        let pr: Vec<f64> = peaks.iter().map(|&p| x[p]).collect();
        let order = super::np::argsort(&pr);
        for &j in order.iter().rev() {
            if !keep[j] {
                continue;
            }
            let mut k = j;
            while k > 0 && peaks[j] - peaks[k - 1] < distance {
                k -= 1;
                keep[k] = false;
            }
            let mut k = j + 1;
            while k < m && peaks[k] - peaks[j] < distance {
                keep[k] = false;
                k += 1;
            }
        }
    }
    let idx: Vec<usize> = peaks.iter().zip(&keep).filter(|(_, &k)| k).map(|(&p, _)| p).collect();
    let h = idx.iter().map(|&p| x[p]).collect();
    (idx, h)
}
