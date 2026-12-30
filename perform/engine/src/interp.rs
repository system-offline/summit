//! Variable-speed resampling for the decks: a Kaiser-windowed sinc whose cutoff follows the
//! playback speed, so scratching, backspins, brakes and pitch bends don't alias.
//!
//! Why not Hermite (what the deck used before): a 4-point cubic has no anti-alias filter. Played
//! faster than 1×, everything the source has above `Nyquist / speed` folds back down into the
//! audible band, and below 1× the spectral images of the source leak through at −30…−50 dB. On a
//! backspin (speed sweeping from −4× through 0 to +1×) that is the "grainy / metallic" top end
//! that cheap software scratching has and the CDJ/XDJ hardware does not (see perform/FIDELITY.md).
//!
//! The kernel is a band-limited sinc with cutoff `fc = CUTOFF · min(1, 1/|speed|)` (as a fraction
//! of the source Nyquist), windowed by a Kaiser window spanning `ZEROS` zero crossings each side,
//! looked up in a precomputed table (linear interpolation between table points). Faster than 1× the
//! kernel stretches (more taps) so the cutoff stays below the *output* Nyquist. Reverse playback
//! and direction changes need nothing special: position is continuous and the kernel is symmetric.
//! The table is built once off the audio thread; `read` allocates nothing.

use std::sync::{Arc, OnceLock};

use crate::simd::V4;
use crate::stems::StemSet;

/// Zero crossings of the sinc on each side of the centre (kernel length at 1× ≈ 2·ZEROS/CUTOFF).
pub const ZEROS: usize = 24;
/// Zero crossings of the fast sinc table used above `FAST_SPEED` (keeps max taps ~416 at 16×).
pub const ZEROS_FAST: usize = 12;
/// Speed threshold above which `kernel` switches to the fast Kaiser-sinc table (midpoint of crossfade band).
pub const FAST_SPEED: f64 = 4.0;
/// Smooth crossfade band between full (`ZEROS=24`) and fast (`ZEROS_FAST=12`) Kaiser-sinc tables.
pub const FAST_LO: f64 = 3.5;
pub const FAST_HI: f64 = 4.5;
/// Table points per zero crossing.
const OVERSAMPLE: usize = 512;
/// Cutoff at ≤1× as a fraction of Nyquist (half-amplitude point). Passband is flat to 18 kHz at 44.1 kHz, 20 at
/// 48 kHz; the transition band ends just above Nyquist, so what does alias folds into the top 1 kHz.
pub const CUTOFF: f64 = 0.93;
/// Kaiser β: ~80 dB stop-band (|speed| ≤ `FAST_SPEED`).
const BETA: f64 = 7.9;
/// Kaiser β for fast table: >65 dB stop-band (`FAST_SPEED` < |speed| ≤ `MAX_SPEED`).
const BETA_FAST: f64 = 6.5;
/// Largest speed the kernel is sized for (taps grow with speed above 1×).
pub const MAX_SPEED: f64 = 16.0;
/// Most taps one output frame can need (both sides, across both speed regimes).
pub const MAX_TAPS: usize = 2 * ((ZEROS_FAST as f64 * MAX_SPEED / CUTOFF) as usize + 2);

pub struct SincTable {
    /// K(u) for u = k / OVERSAMPLE, u in [0, ZEROS], plus two guard points (|speed| ≤ FAST_SPEED).
    k: Vec<f32>,
    /// K_fast(u) for u = k / OVERSAMPLE, u in [0, ZEROS_FAST], plus two guard points (|speed| > FAST_SPEED).
    k_fast: Vec<f32>,
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

fn build_table(zeros: usize, beta: f64) -> Vec<f32> {
    let n = zeros * OVERSAMPLE;
    let i0b = bessel_i0(beta);
    let mut k = Vec::with_capacity(n + 2);
    for i in 0..=n + 1 {
        let u = i as f64 / OVERSAMPLE as f64;
        let s = if u == 0.0 { 1.0 } else { (std::f64::consts::PI * u).sin() / (std::f64::consts::PI * u) };
        let r = u / zeros as f64;
        let w = if r >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - r * r).sqrt()) / i0b };
        k.push((s * w) as f32);
    }
    k
}

#[inline]
fn at_in(k: &[f32], zeros: usize, u: f32) -> f32 {
    let x = u * OVERSAMPLE as f32;
    let i = x as usize;
    if i >= zeros * OVERSAMPLE {
        return 0.0;
    }
    let t = x - i as f32;
    // SAFETY of the index: i < zeros·OVERSAMPLE and the table has two more points.
    let a = k[i];
    let b = k[i + 1];
    a + (b - a) * t
}

impl SincTable {
    fn build() -> SincTable {
        SincTable {
            k: build_table(ZEROS, BETA),
            k_fast: build_table(ZEROS_FAST, BETA_FAST),
        }
    }

    /// Shared table (built on first use; call `SincTable::get()` off the audio thread first).
    pub fn get() -> Arc<SincTable> {
        static T: OnceLock<Arc<SincTable>> = OnceLock::new();
        T.get_or_init(|| Arc::new(SincTable::build())).clone()
    }

    /// Kernel value at |u| zero-crossing units (0 outside the window).
    #[inline]
    fn at(&self, u: f32) -> f32 {
        at_in(&self.k, ZEROS, u)
    }
}

/// One band-limited read of interleaved stereo `s` (`frames` long) at fractional frame `pos`,
/// with the anti-alias cutoff set for playback at `speed` (any sign; |speed| ≥ 1 narrows it).
/// Frames outside the track read as silence. `w` is caller-owned scratch (≥ MAX_TAPS long).
#[inline]
pub fn read(table: &SincTable, s: &[f32], frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> [f32; 2] {
    read_with(table, frames, pos, speed, w, |lo, wv| {
        let src = &s[2 * lo..2 * (lo + wv.len())];
        dot_stereo(src, wv)
    })
}

/// [perf] Σ w[j]·(L, R)[j] over interleaved stereo `src` (2·w.len() long). NEON on aarch64:
/// `vld2q` de-interleaves 4 frames per step into L and R lanes, 4 taps per multiply-add (the
/// compiler did not vectorize the scalar loop: "loop not vectorized", interleaved reduction).
/// Sums in a different order than the scalar loop: not bit-exact, within the regression's
/// 0.01 dB (see sound_regression).
#[inline]
pub fn dot_stereo(src: &[f32], w: &[f32]) -> [f32; 2] {
    debug_assert!(src.len() >= 2 * w.len());
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::*;
        let n = w.len();
        let n4 = n & !3;
        let (mut al, mut ar) = (vdupq_n_f32(0.0), vdupq_n_f32(0.0));
        let mut j = 0;
        while j < n4 {
            // SAFETY: j + 4 ≤ n, src holds 2n floats, NEON is baseline on aarch64.
            let fr = vld2q_f32(src.as_ptr().add(2 * j));
            let wj = vld1q_f32(w.as_ptr().add(j));
            al = vfmaq_f32(al, fr.0, wj);
            ar = vfmaq_f32(ar, fr.1, wj);
            j += 4;
        }
        let (mut l, mut r) = (vaddvq_f32(al), vaddvq_f32(ar));
        while j < n {
            l += src[2 * j] * w[j];
            r += src[2 * j + 1] * w[j];
            j += 1;
        }
        [l, r]
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let (mut l, mut r) = (0f32, 0f32);
        for (fr, &wj) in src.chunks_exact(2).zip(w) {
            l += fr[0] * wj;
            r += fr[1] * wj;
        }
        [l, r]
    }
}

/// Kernel values for the taps from `lo` up of a read at `pos`; returns their sum.
#[inline]
pub(crate) fn weights(table: &SincTable, pos: f64, lo: i64, fcf: f32, w: &mut [f32]) -> f32 {
    weights_in(&table.k, ZEROS, pos, lo, fcf, w)
}

#[inline]
fn weights_in(table_k: &[f32], zeros: usize, pos: f64, lo: i64, fcf: f32, w: &mut [f32]) -> f32 {
    let mut sum = 0f32;
    let mut done = 0;
    // [perf] Four taps at a time, the same arithmetic as `at_in`: positions and table steps in
    // NEON, the table's (value, next value) pairs loaded one by one.
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is baseline; the index is held to the table's last pair (both zero, as `at_in` gives
    // past the window), and `w` is walked in whole fours.
    unsafe {
        use std::arch::aarch64::*;
        let last = zeros * OVERSAMPLE;
        assert!(table_k.len() >= last + 2);
        let k = table_k.as_ptr();
        let p = vdupq_n_f64(pos);
        let first = lo as f64;
        let mut i01 = vaddq_f64(vdupq_n_f64(first), vld1q_f64([0.0, 1.0].as_ptr()));
        let mut i23 = vaddq_f64(i01, vdupq_n_f64(2.0));
        let four = vdupq_n_f64(4.0);
        let (fcf, over) = (vdupq_n_f32(fcf), vdupq_n_f32(OVERSAMPLE as f32));
        for wj in w.chunks_exact_mut(4) {
            let d = vcvt_high_f32_f64(vcvt_f32_f64(vsubq_f64(p, i01)), vsubq_f64(p, i23));
            i01 = vaddq_f64(i01, four);
            i23 = vaddq_f64(i23, four);
            let x = vmulq_f32(vabsq_f32(vmulq_f32(d, fcf)), over);
            let i = vminq_u32(vcvtq_u32_f32(x), vdupq_n_u32(last as u32));
            let t = vsubq_f32(x, vcvtq_f32_u32(i));
            let (lo2, hi2) = (vgetq_lane_u64::<0>(vreinterpretq_u64_u32(i)), vgetq_lane_u64::<1>(vreinterpretq_u64_u32(i)));
            let at = |i: u64| vld1_f32(k.add(i as usize));
            let q0 = vcombine_f32(at(lo2 & 0xffff_ffff), at(lo2 >> 32));
            let q1 = vcombine_f32(at(hi2 & 0xffff_ffff), at(hi2 >> 32));
            let (a, b) = (vuzp1q_f32(q0, q1), vuzp2q_f32(q0, q1));
            let v = vaddq_f32(a, vmulq_f32(vsubq_f32(b, a), t));
            vst1q_f32(wj.as_mut_ptr(), v);
            sum += vgetq_lane_f32::<0>(v);
            sum += vgetq_lane_f32::<1>(v);
            sum += vgetq_lane_f32::<2>(v);
            sum += vgetq_lane_f32::<3>(v);
        }
        done = w.len() & !3;
    }
    for (j, wj) in w.iter_mut().enumerate().skip(done) {
        let d = (pos - (lo + j as i64) as f64) as f32;
        let v = at_in(table_k, zeros, (d * fcf).abs());
        *wj = v;
        sum += v;
    }
    sum
}

/// [perf] Σ w[j]·frame j of the mix and the three stems at once (`[mix, vocals, drums, bass]`), added up
/// in frame order, as `stems::read` and `stems::read_raw` do one by one.
#[inline]
fn dot_sources(mix: &[f32], d: [&[i16]; 3], w: &[f32]) -> [[f32; 2]; 4] {
    let n = w.len();
    let mix = &mix[..2 * n];
    let d = d.map(|d| &d[..2 * n]);
    let (mut a, mut b) = (V4::splat(0.0), V4::splat(0.0));
    let mut done = 0;
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is baseline; every slice holds 2n values and j + 4 ≤ n.
    unsafe {
        use std::arch::aarch64::*;
        let wide = |s: &[i16], j: usize| {
            let v = vld1q_s16(s.as_ptr().add(2 * j));
            [V4(vcvtq_f32_s32(vmovl_s16(vget_low_s16(v)))), V4(vcvtq_f32_s32(vmovl_high_s16(v)))]
        };
        while done + 4 <= n {
            let j = done;
            let m = [V4(vld1q_f32(mix.as_ptr().add(2 * j))), V4(vld1q_f32(mix.as_ptr().add(2 * j + 4)))];
            let (v, r, s) = (wide(d[0], j), wide(d[1], j), wide(d[2], j));
            for h in 0..2 {
                let (w0, w1) = (V4(vld1q_dup_f32(w.as_ptr().add(j + 2 * h))), V4(vld1q_dup_f32(w.as_ptr().add(j + 2 * h + 1))));
                a = a + m[h].lo_lo(v[h]) * w0 + m[h].hi_hi(v[h]) * w1;
                b = b + r[h].lo_lo(s[h]) * w0 + r[h].hi_hi(s[h]) * w1;
            }
            done += 4;
        }
    }
    for j in done..n {
        let wj = V4::splat(w[j]);
        let at = |k: usize| [d[k][2 * j] as f32, d[k][2 * j + 1] as f32];
        let ([vl, vr], [rl, rr], [sl, sr]) = (at(0), at(1), at(2));
        a = a + V4::new([mix[2 * j], mix[2 * j + 1], vl, vr]) * wj;
        b = b + V4::new([rl, rr, sl, sr]) * wj;
    }
    let (a, b) = (a.array(), b.array());
    [[a[0], a[1]], [a[2], a[3]], [b[0], b[1]], [b[2], b[3]]]
}

/// The sums `stems::read` / `read_raw` need for the kernel window at `lo`, or None near the end of a set
/// shorter than its track.
#[inline]
pub(crate) fn stem_sums(mix: &[f32], set: &StemSet, lo: usize, wv: &[f32]) -> Option<[[f32; 2]; 4]> {
    let n = wv.len();
    let at = |k: usize| &set.data[k][2 * lo..2 * (lo + n)];
    (lo + n <= set.frames).then(|| dot_sources(&mix[2 * lo..2 * (lo + n)], [at(0), at(1), at(2)], wv))
}

/// [perf] `stems::read`, all sources in one pass (the same result, bit for bit).
#[allow(clippy::too_many_arguments)]
pub fn read_stems(table: &SincTable, mix: &[f32], set: &StemSet, co: &[f32; 4], frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> [f32; 2] {
    let Some((lo, skip, n, norm)) = kernel(table, frames, pos, speed, w) else { return [0.0, 0.0] };
    let Some(s) = stem_sums(mix, set, lo, &w[skip..skip + n]) else {
        return crate::stems::read(table, mix, set, co, frames, pos, speed, w);
    };
    mix_sums(&s, norm, co, set.unit)
}

/// The last step of `read_stems`: the four sums mixed with `co`.
#[inline]
pub fn mix_sums(s: &[[f32; 2]; 4], norm: f32, co: &[f32; 4], unit: f32) -> [f32; 2] {
    let (mut l, mut r) = (s[0][0] * co[0], s[0][1] * co[0]);
    for k in 1..4 {
        if co[k] != 0.0 {
            let cu = co[k] * unit;
            l += s[k][0] * cu;
            r += s[k][1] * cu;
        }
    }
    [l * norm, r * norm]
}

/// [perf] The first step of `read_stems`, for a caller that mixes later (`mix_sums`): the four sums and the
/// normalisation. Some(zeros) outside the track; None where `read_stems` takes its slow way (the end of a set
/// shorter than its track).
pub fn read_stems_sums(table: &SincTable, mix: &[f32], set: &StemSet, frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> Option<([[f32; 2]; 4], f32)> {
    let Some((lo, skip, n, norm)) = kernel(table, frames, pos, speed, w) else { return Some(([[0.0; 2]; 4], 0.0)) };
    stem_sums(mix, set, lo, &w[skip..skip + n]).map(|s| (s, norm))
}

/// [perf] `stems::read_raw`, all sources in one pass (the same result, bit for bit).
pub fn read_stems_raw(table: &SincTable, mix: &[f32], set: &StemSet, frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> [[f32; 2]; 4] {
    let Some((lo, skip, n, norm)) = kernel(table, frames, pos, speed, w) else { return [[0.0; 2]; 4] };
    let Some(s) = stem_sums(mix, set, lo, &w[skip..skip + n]) else {
        return crate::stems::read_raw(table, mix, set, frames, pos, speed, w);
    };
    let k2 = set.unit * norm;
    let g = [norm, k2, k2, k2];
    std::array::from_fn(|k| [s[k][0] * g[k], s[k][1] * g[k]])
}

/// `read` with the source behind a closure: `dot(lo, weights)` returns Σ weights[j] · frame(lo + j)
/// for frames `lo..lo + weights.len()` (all inside the track). Stems mix several buffers here
/// (engine/src/stems.rs).
#[inline]
pub fn read_with(
    table: &SincTable,
    frames: usize,
    pos: f64,
    speed: f64,
    w: &mut [f32],
    dot: impl FnOnce(usize, &[f32]) -> [f32; 2],
) -> [f32; 2] {
    match kernel(table, frames, pos, speed, w) {
        None => [0.0, 0.0],
        Some((lo, skip, n, norm)) => {
            let y = dot(lo, &w[skip..skip + n]);
            [y[0] * norm, y[1] * norm]
        }
    }
}

/// The band-limited kernel for a read at `pos`: fills `w` and returns (first frame, weights to
/// skip, frames, normalisation), or None when the window misses the track. `read_with` applies
/// `norm` to the dot product; [fx] stem lanes use it for several sources at once.
#[inline]
pub fn kernel(table: &SincTable, frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> Option<(usize, usize, usize, f32)> {
    let a = speed.abs().clamp(1.0, MAX_SPEED);
    let fc = CUTOFF / a; // cutoff, fraction of source Nyquist
    if a <= FAST_LO {
        let half = ZEROS as f64 / fc;
        let base = pos.floor();
        let frac = pos - base;
        let base = base as i64;
        let lo_off = -((half - frac).floor() as i64);
        let hi_off = (half + frac).ceil() as i64 - 1;
        let mut lo = base + lo_off;
        let mut hi = base + hi_off;
        let n_all = (hi - lo + 1) as usize;
        debug_assert!(n_all <= w.len());
        let sum = weights_in(&table.k, ZEROS, pos, lo, fc as f32, &mut w[..n_all]);
        let norm = if sum.abs() > 1e-6 { 1.0 / sum } else { 0.0 };
        let skip = if lo < 0 { (-lo) as usize } else { 0 };
        lo = lo.max(0);
        hi = hi.min(frames as i64 - 1);
        if hi < lo {
            return None;
        }
        Some((lo as usize, skip, (hi - lo + 1) as usize, norm))
    } else if a >= FAST_HI {
        let half = ZEROS_FAST as f64 / fc;
        let base = pos.floor();
        let frac = pos - base;
        let base = base as i64;
        let lo_off = -((half - frac).floor() as i64);
        let hi_off = (half + frac).ceil() as i64 - 1;
        let mut lo = base + lo_off;
        let mut hi = base + hi_off;
        let n_all = (hi - lo + 1) as usize;
        debug_assert!(n_all <= w.len());
        let sum = weights_in(&table.k_fast, ZEROS_FAST, pos, lo, fc as f32, &mut w[..n_all]);
        let norm = if sum.abs() > 1e-6 { 1.0 / sum } else { 0.0 };
        let skip = if lo < 0 { (-lo) as usize } else { 0 };
        lo = lo.max(0);
        hi = hi.min(frames as i64 - 1);
        if hi < lo {
            return None;
        }
        Some((lo as usize, skip, (hi - lo + 1) as usize, norm))
    } else {
        // Continuous smoothstep crossfade across FAST_LO..FAST_HI between normalized ZEROS and ZEROS_FAST kernels.
        let t = ((a - FAST_LO) / (FAST_HI - FAST_LO)).clamp(0.0, 1.0);
        let mix = (t * t * (3.0 - 2.0 * t)) as f32;
        let half = ZEROS as f64 / fc;
        let base = pos.floor();
        let frac = pos - base;
        let base = base as i64;
        let lo_off = -((half - frac).floor() as i64);
        let hi_off = (half + frac).ceil() as i64 - 1;
        let mut lo = base + lo_off;
        let mut hi = base + hi_off;
        let n_all = (hi - lo + 1) as usize;
        debug_assert!(n_all <= w.len());
        let mut w_fast = [0f32; 256];
        debug_assert!(n_all <= w_fast.len());
        let fcf = fc as f32;
        let sum_slow = weights_in(&table.k, ZEROS, pos, lo, fcf, &mut w[..n_all]);
        let sum_fast = weights_in(&table.k_fast, ZEROS_FAST, pos, lo, fcf, &mut w_fast[..n_all]);
        let inv_s = if sum_slow.abs() > 1e-6 { 1.0 / sum_slow } else { 0.0 };
        let inv_f = if sum_fast.abs() > 1e-6 { 1.0 / sum_fast } else { 0.0 };
        let mut sum = 0f32;
        for j in 0..n_all {
            let blended = w[j] * inv_s * (1.0 - mix) + w_fast[j] * inv_f * mix;
            w[j] = blended;
            sum += blended;
        }
        let norm = if sum.abs() > 1e-6 { 1.0 / sum } else { 0.0 };
        let skip = if lo < 0 { (-lo) as usize } else { 0 };
        lo = lo.max(0);
        hi = hi.min(frames as i64 - 1);
        if hi < lo {
            return None;
        }
        Some((lo as usize, skip, (hi - lo + 1) as usize, norm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f64, sr: f64, n: usize) -> Vec<f32> {
        let mut v = Vec::with_capacity(2 * n);
        for i in 0..n {
            let x = (2.0 * std::f64::consts::PI * f * i as f64 / sr).sin() as f32;
            v.push(x);
            v.push(x);
        }
        v
    }

    #[test]
    fn integer_positions_pass_through_at_1x() {
        let t = SincTable::get();
        let s = tone(1000.0, 48000.0, 4000);
        let mut w = vec![0f32; MAX_TAPS];
        for i in 100..200 {
            let y = read(&t, &s, 4000, i as f64, 1.0, &mut w);
            // Not an identity (cutoff 0.9 Nyquist), but transparent at 1 kHz.
            assert!((y[0] - s[2 * i]).abs() < 2e-4, "{} vs {}", y[0], s[2 * i]);
        }
    }

    #[test]
    fn fractional_reads_are_accurate() {
        let t = SincTable::get();
        let sr = 48000.0;
        let f = 5000.0;
        let s = tone(f, sr, 4000);
        let mut w = vec![0f32; MAX_TAPS];
        let mut worst = 0f32;
        for k in 0..500 {
            let p = 1000.0 + k as f64 * 0.37;
            let want = (2.0 * std::f64::consts::PI * f * p / sr).sin() as f32;
            let y = read(&t, &s, 4000, p, 1.0, &mut w)[0];
            worst = worst.max((y - want).abs());
        }
        assert!(worst < 1e-3, "worst error {worst}"); // < −60 dB at 5 kHz
    }

    #[test]
    fn fast_playback_removes_what_would_alias() {
        // A 15 kHz tone played at 2× would land at 30 kHz (above Nyquist): it must vanish.
        let t = SincTable::get();
        let s = tone(15000.0, 48000.0, 8000);
        let mut w = vec![0f32; MAX_TAPS];
        let mut peak = 0f32;
        for k in 0..1000 {
            let y = read(&t, &s, 8000, 2000.0 + 2.0 * k as f64 + 0.3, 2.0, &mut w)[0];
            peak = peak.max(y.abs());
        }
        assert!(peak < 1e-3, "15 kHz at 2× leaked {peak}");
    }

    /// The one-pass stem reads give what the plain ones give, bit for bit, edges included.
    #[test]
    fn stem_reads_are_identical() {
        let t = SincTable::get();
        let noise = |seed: u32| {
            let mut x = seed;
            (0..4000).map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                x as i32 as f32 / i32::MAX as f32 * 0.9
            }).collect::<Vec<f32>>()
        };
        let mix = noise(1);
        // (a set a little shorter than the track)
        let set = StemSet::from_f32([&noise(2)[..3900], &noise(3)[..3900], &noise(4)[..3900]], 48000, "t");
        let (mut w, mut v) = (vec![0f32; MAX_TAPS], vec![0f32; MAX_TAPS]);
        for i in 0..3000 {
            let (pos, speed) = (-60.0 + i as f64 * 0.7093, [1.0, 1.03, 0.5, -2.7, 6.1][i % 5]);
            let co = [[1.0, -0.4, 0.0, 0.25], [0.0, 1.0, 1.0, 1.0], [0.3, 0.0, 0.0, 0.0]][i % 3];
            let a = read_stems(&t, &mix, &set, &co, 2000, pos, speed, &mut w);
            let b = crate::stems::read(&t, &mix, &set, &co, 2000, pos, speed, &mut v);
            assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "at {pos} × {speed}");
            let a = read_stems_raw(&t, &mix, &set, 2000, pos, speed, &mut w);
            let b = crate::stems::read_raw(&t, &mix, &set, 2000, pos, speed, &mut v);
            assert_eq!(a.as_flattened().iter().map(|x| x.to_bits()).collect::<Vec<_>>(), b.as_flattened().iter().map(|x| x.to_bits()).collect::<Vec<_>>());
            // the weights against the table read one by one
            let fc = (CUTOFF / f64::clamp(f64::abs(speed), 1.0, MAX_SPEED)) as f32;
            let lo = pos.floor() as i64 - 20;
            let sum = weights(&t, pos, lo, fc, &mut w[..43]);
            let mut want = 0f32;
            for (j, x) in w[..43].iter().enumerate() {
                let y = t.at((((pos - (lo + j as i64) as f64) as f32) * fc).abs());
                assert_eq!(x.to_bits() << 1, y.to_bits() << 1);
                want += y;
            }
            assert_eq!(sum.to_bits(), want.to_bits());
        }
    }

    #[test]
    fn taps_fit_scratch() {
        let t = SincTable::get();
        let s = tone(100.0, 48000.0, 8000);
        let mut w = vec![0f32; MAX_TAPS];
        assert!(MAX_TAPS <= 416, "MAX_TAPS {MAX_TAPS}");
        for sp in [-MAX_SPEED, -4.01, -4.0, -2.7, -1.0, 0.0, 0.5, 3.3, 4.0, 4.01, MAX_SPEED, 20.0] {
            for k in 0..50 {
                let _ = read(&t, &s, 8000, 4000.0 + k as f64 * 0.731, sp, &mut w);
            }
        }
        // Edges read silence outside the track.
        let y = read(&t, &s, 8000, -500.0, 1.0, &mut w);
        assert_eq!(y, [0.0, 0.0]);
    }

    #[test]
    fn reverse_16x_anti_aliases_with_bounded_taps() {
        let t = SincTable::get();
        let mut w = vec![0f32; MAX_TAPS];
        assert_eq!(MAX_TAPS, 416);
        // Verify tap count stays bounded across the fast-table boundary and at ±16×.
        for sp in [-16.0, -10.0, -4.01, -4.0, 4.0, 4.01, 16.0] {
            let (_lo, _skip, n, _norm) = kernel(&t, 40000, 20000.37, sp, &mut w).unwrap();
            assert!(n <= MAX_TAPS, "speed {sp}: {n} taps > {MAX_TAPS}");
        }
        // 10 kHz tone played backwards at -16× would alias unless attenuated >65 dB.
        let high = tone(10000.0, 48000.0, 40000);
        let mut peak = 0f32;
        for k in 0..1000 {
            let y = read(&t, &high, 40000, 30000.0 - 16.0 * k as f64 + 0.3, -16.0, &mut w)[0];
            peak = peak.max(y.abs());
        }
        assert!(peak < 2e-3, "10 kHz at -16× leaked {peak}");
        // 513 Hz tone played backwards at -16× (maps to ~8.2 kHz; non-divisor of 48 kHz so peak hits 1.0).
        let low = tone(513.0, 48000.0, 40000);
        let mut low_peak = 0f32;
        for k in 0..1000 {
            let y = read(&t, &low, 40000, 30000.0 - 16.0 * k as f64 + 0.3, -16.0, &mut w)[0];
            low_peak = low_peak.max(y.abs());
        }
        assert!(low_peak > 0.99, "513 Hz at -16× dropped to {low_peak}");
    }
}
