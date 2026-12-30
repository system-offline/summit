//! Real-time DSP safety primitives: guaranteed-finite samples, phase-aligned band splits,
//! and time-stretcher engagement hysteresis.

use std::sync::atomic::{AtomicU64, Ordering};

/// Guaranteed-finite sample value (no NaN, no ±Inf, bounded to `[-limit, limit]`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FiniteF32(f32);

impl FiniteF32 {
    #[inline]
    pub fn get(self) -> f32 {
        self.0
    }

    /// Replace `NaN`/`±Inf` with `0.0` (incrementing `faults` relaxed) and clamp finite values to `[-limit, limit]`.
    #[inline]
    pub fn clamp_from(x: f32, limit: f32, faults: &AtomicU64) -> Self {
        if x.is_finite() {
            FiniteF32(x.clamp(-limit, limit))
        } else {
            faults.fetch_add(1, Ordering::Relaxed);
            FiniteF32(0.0)
        }
    }
}

/// Phase-matched 3-band split buffers returned by `Isolator::split_aligned`.
/// Summing weighted/unweighted selections from `low`, `mid`, `high` avoids parallel
/// dry-vs-allpass comb notches.
pub struct AlignedBands<'a> {
    pub low: &'a [f32],
    pub mid: &'a [f32],
    pub high: &'a [f32],
}

impl<'a> AlignedBands<'a> {
    /// Blend wet (selected bands weighted by `g = [g_lo, g_mid, g_hi]`) and bypassed bands for a
    /// single channel sample using the same all-pass sum `l + m + h` on both sides.
    ///
    /// For every `split` in `[0, 1]`, `wet + bypass == l + m + h` identically (0 dB comb notch).
    #[inline]
    pub fn split_wet_bypass(l: f32, m: f32, h: f32, g: [f32; 3], split: f32) -> (f32, f32) {
        let all = l + m + h;
        let sel = l * g[0] + m * g[1] + h * g[2];
        let unsel = l * (1.0 - g[0]) + m * (1.0 - g[1]) + h * (1.0 - g[2]);
        let wet = all + (sel - all) * split;
        let bypass = unsel * split;
        (wet, bypass)
    }
}

/// Free function alias for convenience at split call sites.
#[inline]
pub fn split_wet_bypass(l: f32, m: f32, h: f32, g: [f32; 3], split: f32) -> (f32, f32) {
    AlignedBands::split_wet_bypass(l, m, h, g, split)
}

/// Schmitt-trigger hysteresis for engaging/disengaging the time-stretcher so tiny pitch jitter
/// around `0.00%` or the minimum tempo threshold never chatters the stretcher on and off.
#[derive(Clone, Copy, Debug)]
pub struct StretchHysteresis {
    pub enter: f64,
    pub exit: f64,
    pub min_tempo_enter: f64,
    pub min_tempo_exit: f64,
    active: bool,
}

impl Default for StretchHysteresis {
    fn default() -> Self {
        Self {
            enter: 2e-4,
            exit: 5e-5,
            min_tempo_enter: 0.06,
            min_tempo_exit: 0.04,
            active: false,
        }
    }
}

impl StretchHysteresis {
    pub fn new(enter: f64, exit: f64, min_tempo_enter: f64, min_tempo_exit: f64) -> Self {
        Self { enter, exit, min_tempo_enter, min_tempo_exit, active: false }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn reset(&mut self) {
        self.active = false;
    }

    /// Evaluate whether the stretcher should be engaged without mutating state.
    pub fn want(&self, keylock: bool, shifted: bool, tempo: f64) -> bool {
        if shifted {
            let min_t = if self.active { self.min_tempo_exit } else { self.min_tempo_enter };
            return tempo >= min_t;
        }
        if !keylock {
            return false;
        }
        let dev = (tempo - 1.0).abs();
        if self.active {
            dev >= self.exit && tempo >= self.min_tempo_exit
        } else {
            dev >= self.enter && tempo >= self.min_tempo_enter
        }
    }

    /// Update internal hysteresis state and return whether the stretcher should be engaged.
    pub fn update(&mut self, keylock: bool, shifted: bool, tempo: f64) -> bool {
        self.active = self.want(keylock, shifted, tempo);
        self.active
    }
}
