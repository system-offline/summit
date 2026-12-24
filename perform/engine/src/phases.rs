//! [perf] The band-limited reader (`interp`) for a head that keeps one speed for long: key shift.
//!
//! `interp::kernel` works out every weight from the sinc's table for every frame, 52 to 104 of them, and that was most
//! of what a key-shifted deck cost. At one speed the weights depend only on where between two frames the head is, so
//! here they are kept: `PHASES` + 1 ready-made rows, drawn straight between two of them (a polyphase filter bank; J. O.
//! Smith, "Digital Audio Resampling", ccrma.stanford.edu/~jos/resample). A row is worked out the first time it is needed,
//! two a frame at most, so a new key costs no burst. The error against the direct reader is measured below.

use std::sync::Arc;

use crate::interp::{self, SincTable, CUTOFF, MAX_TAPS, ZEROS};
use crate::simd::V4;
use crate::stems::StemSet;

const PHASES: usize = 256;
/// Largest speed rows are kept for (an octave up); taps at that speed, in whole vectors.
const FASTEST: f64 = 2.0;
const STRIDE: usize = (2 * ((ZEROS as f64 * FASTEST / CUTOFF) as usize + 2) + 3) & !3;

pub struct Phases {
    table: Arc<SincTable>,
    /// Weights of a read the direct way, or between two rows.
    w: Vec<f32>,
    rows: Vec<f32>,
    ready: [u64; PHASES / 64 + 1],
    /// The speed the rows are for (0 = none), their taps, and the frames before the head in them.
    speed: f64,
    taps: usize,
    before: usize,
    /// A/B only: off = the direct reader for every frame.
    pub on: bool,
}

impl Phases {
    pub fn new() -> Phases {
        Phases { table: SincTable::get(), w: vec![0.0; MAX_TAPS + 4], rows: vec![0.0; (PHASES + 1) * STRIDE], ready: [0; PHASES / 64 + 1], speed: 0.0, taps: 0, before: 0, on: true }
    }

    /// The speed that will stay (reads at any other go the direct way).
    pub fn tune(&mut self, speed: f64) {
        if speed == self.speed || !(speed > 0.0 && speed <= FASTEST) {
            return;
        }
        self.speed = speed;
        self.ready = [0; PHASES / 64 + 1];
        self.before = (ZEROS as f64 * speed.max(1.0) / CUTOFF).ceil() as usize;
        self.taps = (2 * self.before + 1).next_multiple_of(4);
    }

    /// Row `p`: the weights for a head `p / PHASES` past a frame, adding up to 1.
    fn row(&mut self, p: usize) {
        if self.ready[p / 64] >> (p % 64) & 1 == 0 {
            self.ready[p / 64] |= 1 << (p % 64);
            let row = &mut self.rows[p * STRIDE..][..self.taps];
            let fc = (CUTOFF / self.speed.max(1.0)) as f32;
            let sum = interp::weights(&self.table, p as f64 / PHASES as f64, -(self.before as i64), fc, row);
            row.iter_mut().for_each(|w| *w /= sum);
        }
    }

    /// `interp::kernel`, from the rows when they are for this speed.
    #[inline]
    fn kernel(&mut self, frames: usize, pos: f64, speed: f64) -> Option<(usize, usize, usize, f32)> {
        if speed != self.speed || !self.on {
            return interp::kernel(&self.table, frames, pos, speed, &mut self.w);
        }
        let base = pos.floor();
        let at = (pos - base) * PHASES as f64;
        let p = (at as usize).min(PHASES - 1);
        let t = (at - p as f64) as f32;
        self.row(p);
        self.row(p + 1);
        let n = self.taps;
        let (a, b) = self.rows[p * STRIDE..][..2 * STRIDE].split_at(STRIDE);
        let t = V4::splat(t);
        for ((w, a), b) in self.w[..n].chunks_exact_mut(4).zip(a[..n].chunks_exact(4)).zip(b[..n].chunks_exact(4)) {
            let a = V4::load(a);
            (a + (V4::load(b) - a) * t).store(w);
        }
        // Outside the track: silence.
        let lo = base as i64 - self.before as i64;
        let skip = (-lo).max(0) as usize;
        let hi = (lo + n as i64).min(frames as i64);
        let lo = lo.max(0);
        (hi > lo).then(|| (lo as usize, skip, (hi - lo) as usize, 1.0))
    }

    pub fn read(&mut self, s: &[f32], frames: usize, pos: f64, speed: f64) -> [f32; 2] {
        let Some((lo, skip, n, norm)) = self.kernel(frames, pos, speed) else { return [0.0; 2] };
        let y = interp::dot_stereo(&s[2 * lo..2 * (lo + n)], &self.w[skip..skip + n]);
        [y[0] * norm, y[1] * norm]
    }

    /// `interp::read_stems_sums`.
    pub fn read_stems_sums(&mut self, mix: &[f32], set: &StemSet, frames: usize, pos: f64, speed: f64) -> Option<([[f32; 2]; 4], f32)> {
        let Some((lo, skip, n, norm)) = self.kernel(frames, pos, speed) else { return Some(([[0.0; 2]; 4], 0.0)) };
        interp::stem_sums(mix, set, lo, &self.w[skip..skip + n]).map(|s| (s, norm))
    }

    pub fn read_stems(&mut self, mix: &[f32], set: &StemSet, co: &[f32; 4], frames: usize, pos: f64, speed: f64) -> [f32; 2] {
        match self.read_stems_sums(mix, set, frames, pos, speed) {
            Some((s, norm)) => interp::mix_sums(&s, norm, co, set.unit),
            None => crate::stems::read(&self.table, mix, set, co, frames, pos, speed, &mut self.w),
        }
    }

    pub fn read_stems_raw(&mut self, mix: &[f32], set: &StemSet, frames: usize, pos: f64, speed: f64) -> [[f32; 2]; 4] {
        match self.read_stems_sums(mix, set, frames, pos, speed) {
            Some((s, norm)) => {
                let k2 = set.unit * norm;
                let g = [norm, k2, k2, k2];
                std::array::from_fn(|k| [s[k][0] * g[k], s[k][1] * g[k]])
            }
            None => crate::stems::read_raw(&self.table, mix, set, frames, pos, speed, &mut self.w),
        }
    }
}

impl Default for Phases {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White noise (every frequency at once) read at the speeds of a key shift: what differs from the direct reader.
    #[test]
    fn rows_read_what_the_table_reads() {
        let mut x = 1u32;
        let s: Vec<f32> = (0..40000)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                x as i32 as f32 / i32::MAX as f32
            })
            .collect();
        let (mut a, mut b) = (Phases::new(), Phases::new());
        b.on = false;
        for semitones in [-12.0, -5.0, -0.37, 1.0, 3.0, 12.0] {
            let speed = 2f64.powf(semitones / 12.0);
            a.tune(speed);
            let (mut err, mut sum, mut worst) = (0f64, 0f64, 0f32);
            let mut pos = -80.3;
            while pos < 20080.0 {
                let (u, v) = (a.read(&s, 20000, pos, speed)[0], b.read(&s, 20000, pos, speed)[0]);
                err += ((u - v) as f64).powi(2);
                sum += (v as f64).powi(2);
                worst = worst.max((u - v).abs());
                pos += speed;
            }
            let db = 10.0 * (err / sum).log10();
            println!("{semitones:+} semitones: {db:.1} dB, worst sample {worst:.1e}");
            assert!(db < -96.0 && worst < 1e-4, "{semitones}: {db:.1} dB, worst {worst}");
        }
    }
}
