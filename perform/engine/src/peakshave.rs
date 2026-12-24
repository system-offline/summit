//! [sound] A peak stage for behind the key-lock stretcher.
//!
//! A loud master is limited: its peaks sit at full scale because the phases of its partials were left
//! exactly as the mastering limiter made them. Any stretcher changes those phases, and the peaks grow
//! back: +2.5 to +5 dB measured on real tracks (`tests/keylock_quality.rs`, `real_tracks`), with drums
//! stretched apart or not, so it is not a fault of smeared drum hits that could be repaired there.
//! The master limiter then holds the whole mix down for them.
//!
//! This takes back only what grew: a gain that dips for the 1 to 3 ms around a sample above the ceiling
//! (the level the track itself peaked at) and is exactly 1 otherwise. Look-ahead 1.5 ms (the sound is
//! delayed by that), both channels alike, no release tail, so nothing pumps.
//! The method is the usual look-ahead limiter gain (minimum over a window, then a moving average of the
//! same length, which can't overshoot); own code.
//!
//! NOT in the deck yet: it delays the deck by `delay()` frames, which the deck's position has to know.

pub struct PeakShave {
    look: usize,
    /// Delayed sound, interleaved, and the gain each frame asked for.
    ring: Vec<f32>,
    want: Vec<f32>,
    /// The minimum over the window ending at each frame.
    mins: Vec<f32>,
    at: usize,
    rat: usize,
    sum: f64,
    /// Frames since one was above the ceiling (beyond two windows everything is 1: nothing to compute).
    quiet: usize,
}

impl PeakShave {
    pub fn new(sample_rate: u32) -> PeakShave {
        let look = (0.0015 * sample_rate as f64) as usize;
        let n = look + 1;
        PeakShave { look, ring: vec![0.0; 2 * look.max(1)], want: vec![1.0; n], mins: vec![1.0; n], at: 0, rat: 0, sum: n as f64, quiet: usize::MAX / 2 }
    }

    /// Frames of delay.
    pub fn delay(&self) -> usize {
        self.look
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.want.fill(1.0);
        self.mins.fill(1.0);
        self.sum = self.mins.len() as f64;
        self.quiet = usize::MAX / 2;
    }

    /// In place, interleaved stereo; `ceiling`: the largest sample value let through. Returns the frames it acted on.
    pub fn process(&mut self, x: &mut [f32], ceiling: f32) -> usize {
        let n = self.look + 1;
        let mut acted = 0;
        for f in x.chunks_exact_mut(2) {
            let pk = f[0].abs().max(f[1].abs());
            let g = if pk > ceiling { ceiling / pk } else { 1.0 };
            self.quiet = if g < 1.0 { 0 } else { self.quiet.saturating_add(1) };
            let i = self.at;
            let j = self.rat;
            let (l, r) = (self.ring[2 * j], self.ring[2 * j + 1]);
            self.ring[2 * j] = f[0];
            self.ring[2 * j + 1] = f[1];
            self.rat = (j + 1) % self.look.max(1);
            self.want[i] = g;
            let s = if self.quiet > 2 * n {
                // (Everything in both windows is 1.)
                self.mins[i] = 1.0;
                self.sum = n as f64;
                1.0
            } else {
                let m = self.want.iter().fold(1f32, |m, &v| m.min(v));
                self.sum += (m - self.mins[i]) as f64;
                self.mins[i] = m;
                acted += 1;
                (self.sum / n as f64).min(1.0) as f32
            };
            self.at = (i + 1) % n;
            f[0] = l * s;
            f[1] = r * s;
        }
        acted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn below_the_ceiling_is_untouched_and_above_never_passes() {
        let mut p = PeakShave::new(48000);
        let d = p.delay();
        let mut seed = 1u32;
        let x: Vec<f32> = (0..96000)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0;
                // Quiet for the first half, then with peaks to 1.8.
                if i < 48000 { 0.5 * v } else { 1.8 * v * v * v }
            })
            .collect();
        let mut y = x.clone();
        for c in y.chunks_mut(2 * 97) {
            p.process(c, 0.9);
        }
        for i in 2 * d..40000 {
            assert_eq!(y[i], x[i - 2 * d], "bit exact below the ceiling");
        }
        assert!(y.iter().all(|v| v.abs() <= 0.9 + 1e-6 && v.is_finite()));
    }
}
