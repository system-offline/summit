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
//! In the deck it sits right behind the stretcher (`Deck::render_stretch`), before stem-lane returns, gain,
//! trim, EQ and filter; its delay is part of the latency the deck makes up for by reading ahead.

pub struct PeakShave {
    look: usize,
    /// Delayed sound, interleaved.
    ring: Vec<f32>,
    /// The gains asked for in the window that can still be its minimum: (frame number, gain), rising
    /// (a ring from `dq_at`, `dq_n` long), so the minimum is the first and each frame costs a step or two.
    want: Vec<(u64, f32)>,
    dq_at: usize,
    dq_n: usize,
    t: u64,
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
        PeakShave { look, ring: vec![0.0; 2 * look.max(1)], want: vec![(0, 1.0); n + 1], dq_at: 0, dq_n: 0, t: 0, mins: vec![1.0; n], at: 0, rat: 0, sum: n as f64, quiet: usize::MAX / 2 }
    }

    /// Frames of delay.
    pub fn delay(&self) -> usize {
        self.look
    }

    /// Carry on exactly as `other` (same sample rate). Allocates nothing.
    pub fn copy_from(&mut self, other: &PeakShave) {
        self.ring.copy_from_slice(&other.ring);
        self.want.copy_from_slice(&other.want);
        (self.dq_at, self.dq_n, self.t) = (other.dq_at, other.dq_n, other.t);
        self.mins.copy_from_slice(&other.mins);
        (self.at, self.rat, self.sum, self.quiet) = (other.at, other.rat, other.sum, other.quiet);
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        (self.dq_at, self.dq_n, self.t) = (0, 0, 0);
        self.mins.fill(1.0);
        self.sum = self.mins.len() as f64;
        self.quiet = usize::MAX / 2;
        (self.at, self.rat) = (0, 0);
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
            // The minimum of the last `n` gains asked for.
            let cap = self.want.len();
            self.t += 1;
            while self.dq_n > 0 && self.want[(self.dq_at + self.dq_n - 1) % cap].1 >= g {
                self.dq_n -= 1;
            }
            self.want[(self.dq_at + self.dq_n) % cap] = (self.t, g);
            self.dq_n += 1;
            if self.want[self.dq_at].0 + n as u64 <= self.t {
                self.dq_at = (self.dq_at + 1) % cap;
                self.dq_n -= 1;
            }
            let s = if self.quiet > 2 * n {
                // (Everything in both windows is 1.)
                self.mins[i] = 1.0;
                self.sum = n as f64;
                1.0
            } else {
                let m = self.want[self.dq_at].1;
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
