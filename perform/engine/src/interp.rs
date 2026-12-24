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

/// Zero crossings of the sinc on each side of the centre (kernel length at 1× ≈ 2·ZEROS/CUTOFF).
pub const ZEROS: usize = 24;
/// Table points per zero crossing.
const OVERSAMPLE: usize = 512;
/// Cutoff at ≤1× as a fraction of Nyquist (half-amplitude point). Passband is flat to 18 kHz at 44.1 kHz, 20 at
/// 48 kHz; the transition band ends just above Nyquist, so what does alias folds into the top 1 kHz.
pub const CUTOFF: f64 = 0.93;
/// Kaiser β: ~80 dB stop-band.
const BETA: f64 = 7.9;
/// Largest speed the kernel is sized for (taps grow with speed above 1×).
pub const MAX_SPEED: f64 = 8.0;
/// Most taps one output frame can need (both sides, at `MAX_SPEED`).
pub const MAX_TAPS: usize = 2 * ((ZEROS as f64 * MAX_SPEED / CUTOFF) as usize + 2);

pub struct SincTable {
    /// K(u) for u = k / OVERSAMPLE, u in [0, ZEROS], plus one guard point.
    k: Vec<f32>,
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

impl SincTable {
    fn build() -> SincTable {
        let n = ZEROS * OVERSAMPLE;
        let i0b = bessel_i0(BETA);
        let mut k = Vec::with_capacity(n + 2);
        for i in 0..=n + 1 {
            let u = i as f64 / OVERSAMPLE as f64;
            let s = if u == 0.0 { 1.0 } else { (std::f64::consts::PI * u).sin() / (std::f64::consts::PI * u) };
            let r = u / ZEROS as f64;
            let w = if r >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - r * r).sqrt()) / i0b };
            k.push((s * w) as f32);
        }
        SincTable { k }
    }

    /// Shared table (built on first use; call `SincTable::get()` off the audio thread first).
    pub fn get() -> Arc<SincTable> {
        static T: OnceLock<Arc<SincTable>> = OnceLock::new();
        T.get_or_init(|| Arc::new(SincTable::build())).clone()
    }

    /// Kernel value at |u| zero-crossing units (0 outside the window).
    #[inline]
    fn at(&self, u: f32) -> f32 {
        let x = u * OVERSAMPLE as f32;
        let i = x as usize;
        if i >= ZEROS * OVERSAMPLE {
            return 0.0;
        }
        let t = x - i as f32;
        // SAFETY of the index: i < ZEROS·OVERSAMPLE and the table has two more points.
        let a = self.k[i];
        let b = self.k[i + 1];
        a + (b - a) * t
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
    let half = ZEROS as f64 / fc; // kernel half-width in source frames
    let base = pos.floor();
    let frac = pos - base;
    let base = base as i64;
    // Taps i with |pos − i| < half.
    let lo_off = -((half - frac).floor() as i64); // relative to base, ≤ 0
    let hi_off = (half + frac).ceil() as i64 - 1; // ≥ 0
    let mut lo = base + lo_off;
    let mut hi = base + hi_off;
    let n_all = (hi - lo + 1) as usize;
    debug_assert!(n_all <= w.len());
    // Weights over the full window (normalised over it, so DC gain is exactly 1 at every phase).
    let fcf = fc as f32;
    let mut sum = 0f32;
    for (j, wj) in w[..n_all].iter_mut().enumerate() {
        let d = (pos - (lo + j as i64) as f64) as f32;
        let v = table.at((d * fcf).abs());
        *wj = v;
        sum += v;
    }
    let norm = if sum.abs() > 1e-6 { 1.0 / sum } else { 0.0 };
    // Clip the window to the track (outside reads as zero).
    let skip = if lo < 0 { (-lo) as usize } else { 0 };
    lo = lo.max(0);
    hi = hi.min(frames as i64 - 1);
    if hi < lo {
        return None;
    }
    Some((lo as usize, skip, (hi - lo + 1) as usize, norm))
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

    #[test]
    fn taps_fit_scratch() {
        let t = SincTable::get();
        let s = tone(100.0, 48000.0, 8000);
        let mut w = vec![0f32; MAX_TAPS];
        for sp in [-MAX_SPEED, -2.7, -1.0, 0.0, 0.5, 3.3, MAX_SPEED, 9.0] {
            for k in 0..50 {
                let _ = read(&t, &s, 8000, 4000.0 + k as f64 * 0.731, sp, &mut w);
            }
        }
        // Edges read silence outside the track.
        let y = read(&t, &s, 8000, -500.0, 1.0, &mut w);
        assert_eq!(y, [0.0, 0.0]);
    }
}
