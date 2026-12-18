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

/// One second-order section, direct form II transposed (the arithmetic of scipy's `_sosfilt`).
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(s: &[f64; 6], zi: [f64; 2]) -> Biquad {
        Biquad { b: [s[0], s[1], s[2]], a: [s[4], s[5]], z: zi }
    }

    #[inline(always)]
    fn step(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// All sections per sample, as scipy does. The section state lives in locals (registers) for the
/// one- and two-section filters the tracker uses.
fn run<'a>(secs: &mut [Biquad], it: impl Iterator<Item = &'a mut f64>) {
    match secs.len() {
        1 => {
            let mut s0 = secs[0];
            for v in it {
                *v = s0.step(*v);
            }
            secs[0] = s0;
        }
        2 => {
            let (mut s0, mut s1) = (secs[0], secs[1]);
            for v in it {
                *v = s1.step(s0.step(*v));
            }
            secs[0] = s0;
            secs[1] = s1;
        }
        _ => {
            for v in it {
                let mut x = *v;
                for s in secs.iter_mut() {
                    x = s.step(x);
                }
                *v = x;
            }
        }
    }
}

fn sections(sos: &[[f64; 6]], zi: Option<(&[[f64; 2]], f64)>) -> Vec<Biquad> {
    sos.iter()
        .enumerate()
        .map(|(i, s)| Biquad::new(s, zi.map_or([0.0; 2], |(z, x0)| [z[i][0] * x0, z[i][1] * x0])))
        .collect()
}

/// `scipy.signal.sosfilt(sos, x)` (zero initial state) of a float32 signal.
pub fn sosfilt(sos: &[[f64; 6]], x: &[f32]) -> Vec<f64> {
    let mut y: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    run(&mut sections(sos, None), y.iter_mut());
    y
}

fn filtfilt_edge(sos: &[[f64; 6]]) -> usize {
    let ntaps = 2 * sos.len() + 1 - sos.iter().filter(|s| s[2] == 0.0).count().min(sos.iter().filter(|s| s[5] == 0.0).count());
    3 * ntaps
}

/// The odd extension of a float32 signal (formed in float32, as scipy does for a float32 input).
fn odd_ext(x: &[f32], edge: usize) -> (Vec<f64>, Vec<f64>) {
    let n = x.len();
    let left = (0..edge).map(|i| (2.0f32 * x[0] - x[edge - i]) as f64).collect();
    let right = (0..edge).map(|i| (2.0f32 * x[n - 1] - x[n - 2 - i]) as f64).collect();
    (left, right)
}

/// `scipy.signal.sosfiltfilt(sos, x)` of a float32 signal: odd padding of 3 * ntaps samples,
/// steady-state initial conditions (`sosfilt_zi`), everything after the padding in float64.
pub fn sosfiltfilt(sos: &[[f64; 6]], x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let edge = filtfilt_edge(sos);
    if n <= edge {
        // scipy raises here; a signal this short never reaches the tracker
        return x.iter().map(|&v| v as f64).collect();
    }
    let (mut left, right) = odd_ext(x, edge);
    let zi = sosfilt_zi(sos);
    // forward: the left padding only sets the state, its output is never used again
    let mut secs = sections(sos, Some((&zi, left[0])));
    run(&mut secs, left.iter_mut());
    let mut y: Vec<f64> = Vec::with_capacity(n + edge);
    y.extend(x.iter().map(|&v| v as f64));
    y.extend_from_slice(&right);
    run(&mut secs, y.iter_mut());
    // backward, from the end of the right padding down to the first real sample
    let mut secs = sections(sos, Some((&zi, y[n + edge - 1])));
    run(&mut secs, y.iter_mut().rev());
    y.truncate(n);
    y
}

/// The tracker's three filters of the raw signal in one pass (their recurrences are independent,
/// so the CPU runs them side by side): `sosfiltfilt(sos_w, x)`, `sosfilt(sos_b, x)` and
/// `sosfilt(sos_h, x)`, each as float32. `sos_w` and `sos_b` have one section, `sos_h` two.
/// Results are identical to the separate calls.
pub fn filter_bank(x: &[f32], sos_w: &[[f64; 6]], sos_b: &[[f64; 6]], sos_h: &[[f64; 6]]) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = x.len();
    let edge = filtfilt_edge(sos_w);
    if sos_w.len() != 1 || sos_b.len() != 1 || sos_h.len() != 2 || n <= edge {
        let f = |v: Vec<f64>| v.into_iter().map(|x| x as f32).collect();
        return (f(sosfiltfilt(sos_w, x)), f(sosfilt(sos_b, x)), f(sosfilt(sos_h, x)));
    }
    let (mut left, right) = odd_ext(x, edge);
    let zi = sosfilt_zi(sos_w);
    let mut secs = sections(sos_w, Some((&zi, left[0])));
    run(&mut secs, left.iter_mut());
    let mut w = secs[0];
    let mut b = Biquad::new(&sos_b[0], [0.0; 2]);
    let (mut h0, mut h1) = (Biquad::new(&sos_h[0], [0.0; 2]), Biquad::new(&sos_h[1], [0.0; 2]));
    let mut yw = vec![0f64; n + edge];
    let mut xb = vec![0f32; n];
    let mut hi = vec![0f32; n];
    for (((&v, yo), bo), ho) in x.iter().zip(yw.iter_mut()).zip(xb.iter_mut()).zip(hi.iter_mut()) {
        let xc = v as f64;
        *yo = w.step(xc);
        *bo = b.step(xc) as f32;
        *ho = h1.step(h0.step(xc)) as f32;
    }
    for (&v, yo) in right.iter().zip(yw[n..].iter_mut()) {
        *yo = w.step(v);
    }
    let mut back = sections(sos_w, Some((&zi, yw[n + edge - 1])))[0];
    for v in yw[n..].iter().rev() {
        back.step(*v);
    }
    let mut xw = vec![0f32; n];
    for (o, v) in xw.iter_mut().zip(&yw[..n]).rev() {
        *o = back.step(*v) as f32;
    }
    (xw, xb, hi)
}

/// The prototype's `boxcar`: zero-phase moving average over `n | 1` samples, shrinking at the
/// ends, computed from a float64 running sum and returned as float32.
pub fn boxcar(x: &[f32], n: usize) -> Vec<f32> {
    let n = n.max(1) | 1;
    if n == 1 {
        return x.to_vec();
    }
    boxcar_of(x.len(), |i| x[i] as f64, n, 0)
}

/// `boxcar(np.abs(x), n)` delayed by `delay` samples (zeros in front, the tail dropped), i.e. the
/// prototype's causal envelope `concatenate([zeros(delay), boxcar(abs(x), n)[:len - delay]])`.
pub fn boxcar_abs_delayed(x: &[f32], n: usize, delay: usize) -> Vec<f32> {
    boxcar_of(x.len(), |i| x[i].abs() as f64, n.max(1) | 1, delay.min(x.len()))
}

/// The running sum is kept in a small ring instead of a whole array; the differences taken are the
/// same ones (`c[z] - c[a]` of the float64 cumulative sum).
fn boxcar_of(len: usize, x: impl Fn(usize) -> f64, n: usize, delay: usize) -> Vec<f32> {
    let h = n / 2;
    let mask = (n + 2).next_power_of_two() - 1;
    let mut ring = vec![0.0f64; mask + 1];
    let mut out = vec![0f32; len];
    let mut acc = 0.0f64;
    let mut k = 0usize; // ring holds c[j] for j <= k
    for i in 0..len - delay {
        let z = (i + h + 1).min(len);
        while k < z {
            acc += x(k);
            k += 1;
            ring[k & mask] = acc;
        }
        let a = i.saturating_sub(h);
        out[i + delay] = ((ring[z & mask] - ring[a & mask]) / (z - a) as f64) as f32;
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values from scipy 1.18 (`scipy.signal.butter(..., output="sos")`, `sosfilt`,
    // `sosfiltfilt`, `sosfilt_zi`, `medfilt`, `find_peaks`).

    fn close(a: &[f64], b: &[f64], tol: f64) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() <= tol, "{x} vs {y} (all: {a:?} vs {b:?})");
        }
    }

    fn signal() -> Vec<f32> {
        (0..96).map(|i| ((i * 37) % 101) as f32 / 64.0 - 0.75).collect()
    }

    #[test]
    fn butterworth_sections_match_scipy() {
        let s = butter_sos(2, Band::High(150.0), 44100.0);
        close(&s[0], &[0.9850017578724192, -1.9700035157448383, 0.9850017578724192, 1.0, -1.96977855582618, 0.9702284756634976], 2e-15);
        let s = butter_sos(4, Band::High(1000.0), 44100.0);
        assert_eq!(s.len(), 2);
        close(&s[0], &[0.8299925814131711, -1.6599851628263422, 0.8299925814131711, 1.0, -1.7501415049742755, 0.7680563844159684], 2e-15);
        close(&s[1], &[1.0, -2.0, 1.0, 1.0, -1.8777026972159967, 0.8969233244352001], 2e-15);
        let s = butter_sos(2, Band::High(30.0), 44100.0);
        close(&s[0], &[0.9969821934042312, -1.9939643868084624, 0.9969821934042312, 1.0, -1.9939552796310775, 0.9939734939858469], 2e-15);
        let s = butter_sos(2, Band::Pass(30.0, 300.0), 44100.0);
        close(&s[0], &[3.6011714897650097e-04, 7.2023429795300194e-04, 3.6011714897650097e-04, 1.0, -1.9510126547119724, 9.5251941973737952e-01], 2e-15);
        close(&s[1], &[1.0, -2.0, 1.0, 1.0, -1.9942371216804633, 9.9425868348415647e-01], 2e-15);
        let s = butter_sos(2, Band::Pass(30.0, 180.0), 48000.0);
        close(&s[0], &[9.5060029449229054e-05, 1.9012005889845811e-04, 9.5060029449229054e-05, 1.0, -1.9768775818376516, 9.7731312643008050e-01], 2e-15);
        close(&s[1], &[1.0, -2.0, 1.0, 1.0, -1.9951723723601777, 9.9519175892563472e-01], 2e-15);
    }

    #[test]
    fn sosfilt_and_sosfiltfilt_match_scipy() {
        let x = signal();
        let pick = |v: &[f64]| [v[0], v[1], v[17], v[50], v[95]];
        let y = sosfiltfilt(&butter_sos(2, Band::High(150.0), 44100.0), &x);
        close(&pick(&y), &[-0.015896142263165353, 0.551468257238121, 0.14849252029879645, -0.16007692915859045, -0.2499663920640788], 1e-12);
        let y = sosfilt(&butter_sos(4, Band::High(1000.0), 44100.0), &x);
        close(&pick(&y), &[-0.6224944360598783, 0.08900993855359204, -0.46305709772904124, -0.4227662777610475, 0.4596140817741549], 1e-12);
        let bp = butter_sos(2, Band::Pass(30.0, 300.0), 44100.0);
        // the low band-pass's steady state is ill-conditioned (poles next to z = 1): looser bound
        let y = sosfiltfilt(&bp, &x);
        close(&pick(&y), &[-0.40043704201698394, -0.38489216037370366, -0.1603930696032554, 0.02481890884568627, -0.0015425604101053647], 1e-9);
        let zi = sosfilt_zi(&bp);
        close(&zi[0], &[0.9556407002424254, -0.910249226701142], 1e-9);
        close(&zi[1], &[-0.9560008173914017, 0.9560008173914017], 1e-9);
    }

    #[test]
    fn filter_bank_equals_the_separate_filters() {
        let x: Vec<f32> = (0..5000).map(|i| ((i * 37) % 101) as f32 / 64.0 - 0.75 + if i % 997 == 0 { 3.0 } else { 0.0 }).collect();
        let (w, b, h) = (butter_sos(2, Band::High(150.0), 44100.0), butter_sos(2, Band::High(30.0), 44100.0), butter_sos(4, Band::High(1000.0), 44100.0));
        let (xw, xb, hi) = filter_bank(&x, &w, &b, &h);
        let f = |v: Vec<f64>| -> Vec<f32> { v.into_iter().map(|x| x as f32).collect() };
        assert_eq!(xw, f(sosfiltfilt(&w, &x)));
        assert_eq!(xb, f(sosfilt(&b, &x)));
        assert_eq!(hi, f(sosfilt(&h, &x)));
    }

    #[test]
    fn boxcar_is_the_prototypes_moving_average() {
        let x = signal();
        let direct = |n: usize| -> Vec<f32> {
            let mut c = vec![0.0f64];
            for &v in &x {
                c.push(c[c.len() - 1] + v as f64);
            }
            let h = n / 2;
            (0..x.len()).map(|i| ((c[(i + h + 1).min(x.len())] - c[i.saturating_sub(h)]) / ((i + h + 1).min(x.len()) - i.saturating_sub(h)) as f64) as f32).collect()
        };
        for n in [3usize, 11, 23, 89] {
            assert_eq!(boxcar(&x, n), direct(n), "n = {n}");
        }
        assert_eq!(boxcar(&x, 4), direct(5)); // n | 1
        assert_eq!(boxcar(&x, 1), x);
        let pos: Vec<f32> = x.iter().map(|v| v.abs()).collect();
        let d = boxcar_abs_delayed(&x, 11, 5);
        assert_eq!(&d[..5], &[0.0; 5]);
        assert_eq!(&d[5..], &boxcar(&pos, 11)[..x.len() - 5]);
    }

    #[test]
    fn medfilt_and_find_peaks_match_scipy() {
        let d: Vec<f64> = (0..20).map(|i| ((i * 29) % 17) as f64 * 0.25).collect();
        assert_eq!(medfilt(&d, 9), vec![0.0, 0.5, 1.0, 1.75, 2.25, 2.25, 1.75, 2.25, 2.25, 2.0, 2.0, 2.5, 2.0, 1.5, 2.0, 2.0, 1.75, 1.25, 1.25, 0.0]);
        let mut y: Vec<f64> = (0..60).map(|i| ((i * 53) % 23) as f64).collect();
        y[10..13].fill(30.0); // a plateau: its middle sample is the peak
        let (pk, h) = find_peaks(&y, 12.0, 4);
        assert_eq!(pk, vec![3, 11, 16, 22, 26, 32, 36, 42, 49, 55]);
        assert_eq!(h, vec![21.0, 30.0, 20.0, 16.0, 21.0, 17.0, 22.0, 18.0, 21.0, 17.0]);
    }
}
