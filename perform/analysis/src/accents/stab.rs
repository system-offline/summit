//! Tonal onsets: short pitched hits (synth / chord / piano stabs, bells) found as the sudden,
//! *sustained* appearance of narrow spectral peaks in 150 Hz – 5 kHz.
//!
//! For every bin, `after` = the minimum over the next few frames and `before` = the maximum over
//! the previous few: `rise = after − before` (dB) is positive only where something new starts and
//! stays for ≥ ~60 ms, which a drum's click does not. The rise is then split into the part on
//! spectral peaks of the `after` spectrum (tonal) and the rest (noise: snares, hats, crashes).

use super::feat::Feat;

/// A tonal onset candidate, before classification.
#[derive(Clone, Debug)]
pub struct Tonal {
    /// Attack time, seconds (half-rise of the new partials).
    pub t: f64,
    /// Seconds until the new partials have decayed 10 dB.
    pub dur: f64,
    /// Summed rise on peak bins (dB·bins): the raw size of the event.
    pub tonal: f32,
    /// Share of the rise that sits on spectral peaks, 0..1.
    pub tonality: f32,
    /// Number of distinct new partials.
    pub partials: usize,
    /// Level of the new partials relative to the track (dB above the floor, mean of the top ones).
    pub level_db: f32,
    /// Frames from 10 % to 90 % of the attained level (attack sharpness).
    pub attack_frames: f32,
    /// Power-weighted mean frequency of the new partials, Hz.
    pub centroid_hz: f32,
    /// Pitch class (0 = C) when one class holds a clear share of the new partials.
    pub pc: Option<u8>,
    pub pc_share: f32,
    /// How much the partials drift in frequency over the sound (0 = steady pitch; voices glide).
    pub glide: f32,
    /// Mean height (dB) of the strongest new partials over their spectral neighbourhood.
    pub prominence: f32,
    /// Share of all bins (150 Hz – 5 kHz) that rose > 6 dB: ~1 for a noise burst, small for a few partials.
    pub cover: f32,
    /// Unit-norm semitone-band template of the new sound (for motif grouping).
    pub tmpl: Vec<f32>,
}

const BEFORE: usize = 5; // frames i-6 ..= i-2
const AFTER: usize = 5; // frames i+2 ..= i+6
const GAP: usize = 2;
pub const NTMPL: usize = 61;

/// Semitone index (0 = 150 Hz) of a frequency.
fn semi(hz: f32) -> usize {
    ((12.0 * (hz / 150.0).log2()).round().max(0.0) as usize).min(NTMPL - 1)
}

/// Per-frame tonal and broadband rise.
pub struct Rise {
    pub tonal: Vec<f32>,
    pub broad: Vec<f32>,
}

fn after_before(f: &Feat, i: usize, after: &mut [f32], before: &mut [f32]) {
    let nk = f.nk;
    after.copy_from_slice(f.row(i + GAP));
    for j in i + GAP + 1..i + GAP + AFTER {
        let r = f.row(j);
        for k in 0..nk {
            if r[k] < after[k] {
                after[k] = r[k];
            }
        }
    }
    before.copy_from_slice(f.row(i - GAP));
    for j in i - GAP - BEFORE + 1..i - GAP {
        let r = f.row(j);
        for k in 0..nk {
            if r[k] > before[k] {
                before[k] = r[k];
            }
        }
    }
}

/// Peak mask of a dB spectrum: local maxima (±2 bins) standing ≥ 6 dB over the mean of their
/// neighbourhood (±3..8 bins), widened by one bin each side.
fn peak_mask(s: &[f32], mask: &mut [bool]) {
    let n = s.len();
    for m in mask.iter_mut() {
        *m = false;
    }
    for k in 2..n.saturating_sub(2) {
        let v = s[k];
        if v < 12.0 || v < s[k - 1] || v < s[k - 2] || v <= s[k + 1] || v < s[k + 2] {
            continue;
        }
        let (mut sum, mut cnt) = (0f32, 0f32);
        for d in 3..=8usize {
            if k >= d {
                sum += s[k - d];
                cnt += 1.0;
            }
            if k + d < n {
                sum += s[k + d];
                cnt += 1.0;
            }
        }
        if cnt > 0.0 && v - sum / cnt >= 6.0 {
            mask[k - 1] = true;
            mask[k] = true;
            mask[k + 1] = true;
        }
    }
}

pub fn rise(f: &Feat) -> Rise {
    let (n, nk) = (f.n, f.nk);
    let mut tonal = vec![0f32; n];
    let mut broad = vec![0f32; n];
    let mut after = vec![0f32; nk];
    let mut before = vec![0f32; nk];
    let mut mask = vec![false; nk];
    let lo = GAP + BEFORE;
    let hi = n.saturating_sub(GAP + AFTER);
    for i in lo..hi {
        after_before(f, i, &mut after, &mut before);
        let mut b = 0f32;
        let mut any = false;
        for k in 0..nk {
            let d = after[k] - before[k];
            if d > 3.0 {
                b += d.min(30.0);
                any = true;
            }
        }
        if !any {
            continue;
        }
        broad[i] = b;
        peak_mask(&after, &mut mask);
        let mut t = 0f32;
        for k in 0..nk {
            if mask[k] {
                let d = after[k] - before[k];
                if d > 3.0 {
                    t += d.min(30.0);
                }
            }
        }
        tonal[i] = t;
    }
    Rise { tonal, broad }
}

/// Tonal onset candidates: peaks of the tonal rise, each measured.
pub fn candidates(f: &Feat, r: &Rise) -> Vec<Tonal> {
    let (n, nk) = (f.n, f.nk);
    if n < 40 {
        return vec![];
    }
    let p99 = super::feat::percentile(&r.tonal, 0.995).max(1.0);
    let floor = (0.12 * p99).max(40.0);
    let w = 4usize;
    let mut after = vec![0f32; nk];
    let mut before = vec![0f32; nk];
    let mut mask = vec![false; nk];
    let mut out: Vec<Tonal> = vec![];
    let lo = GAP + BEFORE;
    let hi = n.saturating_sub(GAP + AFTER);
    let mut i = lo.max(w);
    while i + w < hi {
        let v = r.tonal[i];
        let is_peak = v >= floor && (i - w..=i + w).all(|j| r.tonal[j] <= v);
        if !is_peak {
            i += 1;
            continue;
        }
        after_before(f, i, &mut after, &mut before);
        peak_mask(&after, &mut mask);
        // the new partials: peak bins that rose
        let mut bins: Vec<(usize, f32)> = (0..nk).filter(|&k| mask[k] && after[k] - before[k] > 3.0).map(|k| (k, (after[k] - before[k]).min(30.0))).collect();
        if bins.is_empty() {
            i += 1;
            continue;
        }
        let partials = {
            let mut c = 0;
            let mut last = usize::MAX;
            for &(k, _) in &bins {
                if last == usize::MAX || k > last + 1 {
                    c += 1;
                }
                last = k;
            }
            c
        };
        // level: mean dB of the strongest quarter of the new bins
        bins.sort_by(|a, b| after[b.0].partial_cmp(&after[a.0]).unwrap());
        let top = &bins[..(bins.len() / 4).max(1)];
        let level_db = top.iter().map(|&(k, _)| after[k]).sum::<f32>() / top.len() as f32;
        // envelope of the new partials (linear power, relative), from a few frames before to 2.5 s on
        let a0 = i.saturating_sub(GAP + 2);
        let a1 = (i + f.frames(2.5)).min(n);
        let env: Vec<f32> = (a0..a1)
            .map(|j| {
                let row = f.row(j);
                bins.iter().map(|&(k, _)| 10f32.powf(row[k] / 10.0)).sum::<f32>()
            })
            .collect();
        let pk_end = (i + GAP + AFTER + 4 - a0).min(env.len());
        let pk = env[..pk_end].iter().cloned().fold(0f32, f32::max).max(1e-9);
        let base = env[..(i - GAP - a0).max(1)].iter().cloned().fold(f32::MAX, f32::min).min(pk);
        let lvl = |q: f32| base + q * (pk - base);
        let cross = |q: f32| -> f32 {
            let th = lvl(q);
            for j in 1..pk_end {
                if env[j] >= th && env[j - 1] < th {
                    return (j - 1) as f32 + (th - env[j - 1]) / (env[j] - env[j - 1]).max(1e-9);
                }
            }
            (i - a0) as f32
        };
        // amplitude half-rise = power quarter-rise
        let t_half = cross(0.25);
        let attack = (cross(0.81) - cross(0.01)).max(0.0);
        let t = f.t(a0) + t_half as f64 / f.rate;
        // decay: first frame after the peak where the partials are 10 dB under it for 3 frames
        let ipk = (0..pk_end).max_by(|&a, &b| env[a].partial_cmp(&env[b]).unwrap()).unwrap_or(0);
        let mut end = env.len();
        let th = (0.1 * pk).max(base * 1.5);
        let mut run = 0;
        for j in ipk..env.len() {
            if env[j] < th {
                run += 1;
                if run >= 3 {
                    end = j - 2;
                    break;
                }
            } else {
                run = 0;
            }
        }
        let dur = ((end as f32 - t_half) as f64 / f.rate).max(0.0);
        // tonality
        let tonality = (r.tonal[i] / r.broad[i].max(1e-6)).clamp(0.0, 1.0);
        // template, chroma, centroid from the rise on peak bins (weights = linear amplitude rise)
        let mut tmpl = vec![0f32; NTMPL];
        let mut chroma = [0f32; 12];
        let (mut cw, mut cs) = (0f32, 0f32);
        for &(k, _) in &bins {
            let hz = f.bin_hz(k);
            let wgt = 10f32.powf(after[k] / 20.0) - 10f32.powf(before[k] / 20.0);
            if wgt <= 0.0 {
                continue;
            }
            tmpl[semi(hz)] += wgt;
            // pitch class relative to C (A4 = 440 Hz → midi 69)
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            chroma[(midi.round() as i32).rem_euclid(12) as usize] += wgt;
            cw += wgt;
            cs += wgt * hz.ln();
        }
        for v in tmpl.iter_mut() {
            *v = v.sqrt();
        }
        let nrm = tmpl.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        for v in tmpl.iter_mut() {
            *v /= nrm;
        }
        let csum: f32 = chroma.iter().sum::<f32>().max(1e-9);
        let (pci, pcv) = chroma.iter().cloned().enumerate().fold((0, 0f32), |a, (j, v)| if v > a.1 { (j, v) } else { a });
        let pc_share = pcv / csum;
        // glide: how far the strongest partials' bins move between the first and second half of the sound
        let glide = {
            let d = ((dur * f.rate) as usize).clamp(4, 40);
            let j1 = (i + GAP).min(n - 1);
            let j2 = (i + GAP + d * 2 / 3).min(n - 1);
            let (r1, r2) = (f.row(j1), f.row(j2));
            let mut moved = 0f32;
            let mut tot = 0f32;
            for &(k, _) in top {
                if k < 3 || k + 3 >= nk {
                    continue;
                }
                let best = |r: &[f32]| (k - 3..=k + 3).max_by(|&a, &b| r[a].partial_cmp(&r[b]).unwrap()).unwrap() as f32;
                moved += (best(r2) - best(r1)).abs();
                tot += 1.0;
            }
            if tot > 0.0 { moved / tot } else { 0.0 }
        };
        let prom_of = |k: usize| {
            let (mut sum, mut cnt) = (0f32, 0f32);
            for d in 3..=8usize {
                if k >= d {
                    sum += after[k - d];
                    cnt += 1.0;
                }
                if k + d < nk {
                    sum += after[k + d];
                    cnt += 1.0;
                }
            }
            after[k] - sum / cnt.max(1.0)
        };
        let prominence = top.iter().map(|&(k, _)| prom_of(k)).sum::<f32>() / top.len() as f32;
        let cover = (0..nk).filter(|&k| after[k] - before[k] > 6.0).count() as f32 / nk as f32;
        out.push(Tonal {
            prominence,
            cover,
            t,
            dur,
            tonal: v,
            tonality,
            partials,
            level_db,
            attack_frames: attack,
            centroid_hz: if cw > 0.0 { (cs / cw).exp() } else { 0.0 },
            pc: (pc_share >= 0.3).then_some(pci as u8),
            pc_share,
            glide,
            tmpl,
        });
        i += w;
    }
    out
}
