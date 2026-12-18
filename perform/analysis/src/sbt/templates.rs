//! Normalised cross-correlation of candidate windows against the track's own hit templates
//! (`Segs`), and greedy template discovery (`learn_templates`, `_grow_template`).

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use super::np;

/// Windows of a signal around candidates with a lag margin, with cached FFTs for fast NCC.
pub struct Segs {
    pub pre: usize,
    pub post: usize,
    pub lag: usize,
    /// Template length (pre + post).
    pub lt: usize,
    ls: usize,
    nfft: usize,
    nbin: usize,
    rows: usize,
    seg: Vec<f32>,
    /// First sample of each window (may be negative).
    pub start: Vec<i64>,
    spec: Vec<Complex<f32>>,
    energy: Vec<f64>,
    pearson: bool,
    fwd64: Arc<dyn RealToComplex<f64>>,
    inv32: Arc<dyn ComplexToReal<f32>>,
}

pub struct Ncc {
    /// Best NCC of each row.
    pub rho: Vec<f64>,
    /// Fractional lag (samples, 0..2*lag).
    pub lagf: Vec<f64>,
    pub lagi: Vec<usize>,
}

fn parabolic(y0: f64, y1: f64, y2: f64) -> f64 {
    let d = y0 - 2.0 * y1 + y2;
    if d.abs() > 1e-20 {
        0.5 * (y0 - y2) / d
    } else {
        0.0
    }
}

impl Segs {
    pub fn new(sig: &[f32], cands: &[i64], pre: usize, post: usize, lag: usize, pearson: bool) -> Segs {
        let lt = pre + post;
        let ls = lt + 2 * lag;
        let nfft = ls.max(2).next_power_of_two();
        let nbin = nfft / 2 + 1;
        let rows = cands.len();
        let nl = 2 * lag + 1;
        let mut seg = vec![0f32; rows * ls];
        let mut spec = vec![Complex::new(0f32, 0f32); rows * nbin];
        let mut energy = vec![0f64; rows * nl];
        let mut start = Vec::with_capacity(rows);
        let fwd32 = RealFftPlanner::<f32>::new().plan_fft_forward(nfft);
        let mut buf = vec![0f32; nfft];
        let mut scratch = fwd32.make_scratch_vec();
        let mut c2 = vec![0f64; ls + 1];
        let mut c1 = vec![0f64; ls + 1];
        let n = sig.len() as i64;
        for (r, &c) in cands.iter().enumerate() {
            let st = c - pre as i64 - lag as i64;
            start.push(st);
            let row = &mut seg[r * ls..(r + 1) * ls];
            for (k, v) in row.iter_mut().enumerate() {
                let idx = st + k as i64;
                *v = if idx >= 0 && idx < n { sig[idx as usize] } else { 0.0 };
            }
            buf[..ls].copy_from_slice(row);
            buf[ls..].fill(0.0);
            let _ = fwd32.process_with_scratch(&mut buf, &mut spec[r * nbin..(r + 1) * nbin], &mut scratch);
            for k in 0..ls {
                let v = row[k] as f64;
                c2[k + 1] = c2[k] + v * v;
                c1[k + 1] = c1[k] + v;
            }
            let e = &mut energy[r * nl..(r + 1) * nl];
            for j in 0..nl {
                e[j] = c2[lt + j] - c2[j];
                if pearson {
                    let m = c1[lt + j] - c1[j];
                    e[j] -= m * m / lt as f64;
                }
            }
        }
        Segs {
            pre,
            post,
            lag,
            lt,
            ls,
            nfft,
            nbin,
            rows,
            seg,
            start,
            spec,
            energy,
            pearson,
            fwd64: RealFftPlanner::<f64>::new().plan_fft_forward(nfft),
            inv32: RealFftPlanner::<f32>::new().plan_fft_inverse(nfft),
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Window of segment `i` at integer lag (0..2*lag).
    pub fn window(&self, i: usize, lag: usize) -> &[f32] {
        &self.seg[i * self.ls + lag..i * self.ls + lag + self.lt]
    }

    pub fn window_f64(&self, i: usize, lag: usize) -> Vec<f64> {
        self.window(i, lag).iter().map(|&v| v as f64).collect()
    }

    /// Best NCC and fractional lag of each segment (all, or `rows`) against `tmpl`.
    pub fn ncc(&self, tmpl: &[f64], rows: Option<&[usize]>) -> Ncc {
        let mut t = vec![0f64; self.nfft];
        t[..self.lt].copy_from_slice(&tmpl[..self.lt]);
        if self.pearson {
            let m = np::mean(&t[..self.lt]);
            for v in &mut t[..self.lt] {
                *v -= m;
            }
        }
        let sq: Vec<f64> = t[..self.lt].iter().map(|v| v * v).collect();
        let tn = np::sum(&sq).sqrt() + 1e-20;
        let mut ft64 = vec![Complex::new(0f64, 0f64); self.nbin];
        let _ = self.fwd64.process(&mut t, &mut ft64);
        let ft: Vec<Complex<f32>> = ft64.iter().map(|c| Complex::new(c.re as f32, -c.im as f32)).collect();
        let count = rows.map_or(self.rows, |r| r.len());
        let nl = 2 * self.lag + 1;
        let scale = 1.0f32 / self.nfft as f32;
        let mut out = Ncc { rho: Vec::with_capacity(count), lagf: Vec::with_capacity(count), lagi: Vec::with_capacity(count) };
        let mut prod = vec![Complex::new(0f32, 0f32); self.nbin];
        let mut cc = vec![0f32; self.nfft];
        let mut scratch = self.inv32.make_scratch_vec();
        let mut rho = vec![0f64; nl];
        for ri in 0..count {
            let r = rows.map_or(ri, |v| v[ri]);
            let f = &self.spec[r * self.nbin..(r + 1) * self.nbin];
            for ((p, a), b) in prod.iter_mut().zip(f).zip(&ft) {
                *p = Complex::new(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re);
            }
            prod[0].im = 0.0;
            prod[self.nbin - 1].im = 0.0;
            let _ = self.inv32.process_with_scratch(&mut prod, &mut cc, &mut scratch);
            let e = &self.energy[r * nl..(r + 1) * nl];
            for j in 0..nl {
                rho[j] = if e[j] > 1e-12 { (cc[j] * scale) as f64 / (e[j].max(1e-20).sqrt() * tn) } else { 0.0 };
            }
            let k = np::argmax(&rho);
            let best = rho[k];
            let d = if k > 0 && k < nl - 1 { parabolic(rho[k - 1], best, rho[k + 1]).clamp(-0.5, 0.5) } else { 0.0 };
            out.rho.push(best);
            out.lagf.push(k as f64 + d);
            out.lagi.push(k);
        }
        out
    }
}

pub struct Template {
    pub tmpl: Vec<f64>,
    /// Members at discovery.
    pub n: usize,
    pub rho_med: f64,
}

/// Greedy template discovery on segments `s` over candidate rows `pool`.
pub fn learn_templates(s: &Segs, pool: &[usize], strength: &[f64], max_classes: usize, rho_min: f64, min_members: usize) -> Vec<Template> {
    let mut out = Vec::new();
    let mut remaining: Vec<usize> = pool.to_vec();
    for _ in 0..max_classes {
        if remaining.len() < min_members {
            break;
        }
        // seed: among the strongest remaining, the one most similar to the others
        let st: Vec<f64> = remaining.iter().map(|&i| strength[i]).collect();
        let top: Vec<usize> = np::argsort_desc(&st).iter().take(48).map(|&j| remaining[j]).collect();
        let mut scored: Vec<(f64, usize)> = top
            .iter()
            .take(24)
            .map(|&seed| (np::percentile(&s.ncc(&s.window_f64(seed, s.lag), Some(&top)).rho, 75.0), seed))
            .collect();
        scored.sort_by(|a, b| (-a.0).partial_cmp(&(-b.0)).unwrap_or(std::cmp::Ordering::Equal));
        let mut got = None;
        for &(_, seed) in scored.iter().take(3) {
            got = grow_template(s, seed, &remaining, rho_min, min_members);
            if got.is_some() {
                break;
            }
        }
        let Some(tmpl) = got else { break };
        let m = s.ncc(&tmpl, Some(&remaining));
        let mem: Vec<f64> = m.rho.iter().cloned().filter(|&r| r >= rho_min).collect();
        if mem.len() < min_members {
            break;
        }
        out.push(Template { tmpl, n: mem.len(), rho_med: np::median(&mem) });
        remaining = remaining.iter().zip(&m.rho).filter(|(_, &r)| !(r >= rho_min)).map(|(&i, _)| i).collect();
    }
    out
}

fn grow_template(s: &Segs, seed: usize, remaining: &[usize], rho_min: f64, min_members: usize) -> Option<Vec<f64>> {
    let mut tmpl = s.window_f64(seed, s.lag);
    let mut ok = false;
    let average = |sel: &[usize], lag_of: &dyn Fn(usize) -> usize| -> Vec<f64> {
        let mut acc = vec![0f64; s.lt];
        let mut sq = vec![0f64; s.lt];
        for &j in sel {
            let w = s.window(remaining[j], lag_of(j));
            for (q, &v) in sq.iter_mut().zip(w) {
                *q = (v as f64) * (v as f64);
            }
            let nrm = np::sum(&sq).sqrt() + 1e-12;
            for (a, &v) in acc.iter_mut().zip(w) {
                *a += v as f64 / nrm;
            }
        }
        let n = sel.len() as f64;
        acc.iter().map(|v| v / n).collect()
    };
    for it in 0..4 {
        let m = s.ncc(&tmpl, Some(remaining));
        let thr = rho_min.max(0.0);
        let sel: Vec<usize> = (0..m.rho.len()).filter(|&j| m.rho[j] >= thr).collect();
        if sel.len() < min_members {
            ok = false;
            break;
        }
        let rs: Vec<f64> = sel.iter().map(|&j| m.rho[j]).collect();
        let sel: Vec<usize> = np::argsort_desc(&rs).iter().take(400).map(|&k| sel[k]).collect();
        // re-centre: keep the template's own position stable (median lag of members -> margin)
        let lags: Vec<f64> = sel.iter().map(|&j| m.lagi[j] as f64).collect();
        let shift = np::rint(np::median(&lags) - s.lag as f64) as i64;
        tmpl = average(&sel, &|j| m.lagi[j]);
        if shift != 0 && it < 3 {
            // rebuild at the centred lag so the search margin stays symmetric
            tmpl = average(&sel, &|j| (m.lagi[j] as i64 - shift).clamp(0, 2 * s.lag as i64) as usize);
        }
        ok = true;
    }
    ok.then_some(tmpl)
}
