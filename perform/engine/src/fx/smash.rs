//! [r37] Smash: three-band dynamics and dirt on one knob (what OTT and per-band distortion do in a studio chain).
//!
//! - Right: in each band loud parts come down and quiet parts come up, so everything is up front.
//! - Left: each band is driven on its own, so the bass doesn't smear the highs.
//! - Either way it comes out about as loud as it went in: what it adds is density, not level.

use super::kit::{flush, warm};
use crate::djfilter::Drive;
use crate::dsp::Isolator;

/// Frames between two looks at the bands' levels.
const STEP: usize = 8;
/// Above this a band is turned down, below `QUIET` it is turned up (dB).
const LOUD: f32 = -20.0;
const QUIET: f32 = -32.0;
/// How much of the way down and up.
const DOWN: f32 = 0.75;
const UP: f32 = 0.6;
const MAX_UP: f32 = 18.0;
/// Drive at full left: low, mid, high.
const DIRT: [f32; 3] = [4.0, 11.0, 7.0];

pub struct Smash {
    iso: Isolator,
    env: [f32; 3],
    peak: [f32; 3],
    gain: [f32; 3],
    step: [f32; 3],
    n: usize,
    attack: [f32; 3],
    release: [f32; 3],
    dirt: [Drive; 3],
    /// Mean square in and out, and what evens them.
    power: [f32; 2],
    level: f32,
    slow: f32,
    /// The input's peak, falling over 100 ms: no hit comes out taller than it went in.
    tall: f32,
    fall: f32,
}

impl Smash {
    pub fn new(sr: f32) -> Smash {
        let k = |ms: f32| 1.0 - (-(STEP as f32) / (ms * 0.001 * sr)).exp();
        Smash {
            iso: Isolator::new(sr),
            env: [0.0; 3],
            peak: [0.0; 3],
            gain: [1.0; 3],
            step: [0.0; 3],
            n: 0,
            attack: [k(3.0), k(1.0), k(0.6)],
            release: [k(140.0), k(90.0), k(70.0)],
            dirt: [Drive::default(); 3],
            power: [0.0; 2],
            level: 1.0,
            slow: k(250.0),
            tall: 0.0,
            fall: (-1.0 / (0.1 * sr)).exp(),
        }
    }
    pub fn reset(&mut self) {
        self.iso.reset();
        self.dirt.iter_mut().for_each(|d| d.reset());
        (self.env, self.peak, self.gain, self.step, self.n) = ([0.0; 3], [0.0; 3], [1.0; 3], [0.0; 3], 0);
        (self.power, self.level, self.tall) = ([0.0; 2], 1.0, 0.0);
    }

    /// One frame at amount `a` (−1 dirt … 1 dynamics).
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], a: f32) -> [f32; 2] {
        let amt = a.abs();
        let mut b = [[0f32; 2]; 3];
        for c in 0..2 {
            let (l, m, h) = self.iso.split(c, x[c]);
            (b[0][c], b[1][c], b[2][c]) = (l, m, h);
        }
        let mut y = [0f32; 2];
        if a > 0.0 {
            for k in 0..3 {
                self.peak[k] = self.peak[k].max(b[k][0].abs()).max(b[k][1].abs());
                self.gain[k] += self.step[k];
                y[0] += b[k][0] * self.gain[k];
                y[1] += b[k][1] * self.gain[k];
            }
        } else {
            for k in 0..3 {
                let g = 1.0 + DIRT[k] * amt;
                let lvl = Drive::makeup(g);
                for c in 0..2 {
                    y[c] += self.dirt[k].tick(c, b[k][c], g) * lvl;
                }
            }
        }
        self.power[0] += (x[0] * x[0] + x[1] * x[1]) * (1.0 / STEP as f32);
        self.power[1] += (y[0] * y[0] + y[1] * y[1]) * (1.0 / STEP as f32);
        self.tall = (self.tall * self.fall).max(x[0].abs()).max(x[1].abs());
        let top = self.tall.max(0.3);
        let out = y.map(|v| flush(top * warm(v * self.level / top)));
        self.n += 1;
        if self.n == STEP {
            self.look(amt);
        }
        out
    }

    fn look(&mut self, amt: f32) {
        self.n = 0;
        for k in 0..3 {
            let p = std::mem::take(&mut self.peak[k]);
            // (A hit from quiet: the turned-up gain must be gone before it is heard.)
            let c = if p > self.env[k] { self.attack[k] } else { self.release[k] };
            self.env[k] += (p - self.env[k]) * c;
            let db = 20.0 * self.env[k].max(1e-5).log10();
            let to = if db > LOUD {
                (LOUD - db) * DOWN
            } else {
                // (Hiss and silence stay where they are.)
                ((QUIET - db).max(0.0) * UP).min(MAX_UP) * ((db + 72.0) / 14.0).clamp(0.0, 1.0)
            };
            self.step[k] = (10f32.powf(to * amt / 20.0) - self.gain[k]) / STEP as f32;
        }
        // Slow running powers (these two decay by a quarter of a second): the output is brought back to the input's level.
        let [i, o] = &mut self.power;
        self.level += ((((*i + 1e-9) / (*o + 1e-9)).sqrt()).clamp(0.2, 3.0) - self.level) * self.slow;
        *i *= 1.0 - self.slow;
        *o *= 1.0 - self.slow;
    }
}
