//! [r37] Crush (the Color FX): a vintage sampler's converter on one knob, made the way the good bit crushers are
//! (D16 Decimort: a filter before the resampler against the muddy fold-down, one after it for how much of the
//! "images" stay, a slightly unsteady clock, <https://d16.pl/decimort2>; Pioneer's CRUSH: right goes through a
//! high-pass that climbs).
//!
//! - Left: fewer bits, with a sample rate that falls a little with them (44 kHz down to 9 kHz): crunchy and warm.
//! - Right: the sample rate dives (44 kHz down to 4 kHz, 1.4 kHz with PARAMETER up) through a climbing high-pass:
//!   thin, glassy, ringing.
//! - The steps are sized against the music's own level, so a quiet intro crunches like a loud drop and a fade-out
//!   closes to silence without sputtering. The resampler's edges fall between the engine's samples (each is shared
//!   out over the frame it falls in), so the grit is the converter's own and the same at every engine rate.
//! - About as loud as what went in, and no peak above the input's recent peaks.

use super::kit::{flush, Rng};
use super::smash::ceiling;
use crate::dsp::Svf;

/// Sample rate (Hz) the knob starts from, and where it ends: left, right, right with PARAMETER full.
const TOP_HZ: f32 = 44_000.0;
const LEFT_HZ: f32 = 9_000.0;
const RIGHT_HZ: f32 = 1_400.0;
/// Bits (against the music's level) at the centre, at full left, and all along the right.
const BITS: (f32, f32, f32) = (14.0, 3.5, 11.0);
/// The right side's high-pass at full (Hz).
const THIN_HZ: f32 = 600.0;
/// How unsteady the clock is.
const JITTER: f32 = 0.03;

pub struct Crush {
    sr: f32,
    pre: [Svf; 2],
    post: Svf,
    hp: Svf,
    rng: Rng,
    /// Samples of the low rate per frame, the clock's place in its period, and this period's length (jittered).
    rate: f32,
    phase: f32,
    period: f32,
    held: [f32; 2],
    /// Size of a step against the level, and the level (peak, falling slowly).
    step: f32,
    level: f32,
    level_fall: f32,
    thin: bool,
    /// Slow powers in and out and the gain that evens them.
    power: [f32; 2],
    even: f32,
    slow: f32,
    seen: u32,
    tall: f32,
    fall: f32,
}

impl Crush {
    pub fn new(sr: f32, seed: u32) -> Crush {
        Crush {
            sr,
            pre: [Svf::new(18_000.0, 0.541, sr), Svf::new(18_000.0, 1.307, sr)],
            post: Svf::new(18_000.0, 0.707, sr),
            hp: Svf::new(20.0, 0.7, sr),
            rng: Rng::new(seed ^ 0x5bd1_e995),
            rate: 1.0,
            phase: 0.0,
            period: 1.0,
            held: [0.0; 2],
            step: 0.0,
            level: 0.0,
            level_fall: (-1.0 / (1.5 * sr)).exp(),
            thin: false,
            power: [0.0; 2],
            even: 1.0,
            slow: 1.0 - (-1.0 / (0.5 * sr)).exp(),
            seen: 0,
            tall: 0.0,
            fall: (-1.0 / sr).exp(),
        }
    }
    pub fn reset(&mut self) {
        self.pre.iter_mut().for_each(|f| f.reset());
        self.post.reset();
        self.hp.reset();
        (self.phase, self.period, self.held, self.level, self.power, self.even, self.seen, self.tall) = (0.0, 1.0, [0.0; 2], 0.0, [0.0; 2], 1.0, 0, 0.0);
    }

    /// Where the knob is (`a`: -1 bits ... 1 rate) and PARAMETER (0..1, 0.5 = as made). Every few frames.
    pub fn set(&mut self, a: f32, param: f32) {
        let hard = a.abs() * (0.5 + param);
        self.thin = a > 0.0;
        let (hz, bits) = if self.thin {
            (TOP_HZ * (RIGHT_HZ / TOP_HZ).powf(hard / 1.5), BITS.0 + (BITS.2 - BITS.0) * (hard * 4.0).min(1.0))
        } else {
            (TOP_HZ * (LEFT_HZ / TOP_HZ).powf(hard), (BITS.0 + (BITS.1 - BITS.0) * hard).max(2.0))
        };
        self.rate = (hz / self.sr).min(1.0);
        self.step = 2f32.powf(1.0 - bits);
        let top = 0.45 * self.sr;
        // Before: nothing above half the low rate gets to fold down (a soft fourth order: a little does, that is the grit).
        self.pre[0].set((0.5 * hz).min(top), 0.541, self.sr);
        self.pre[1].set((0.5 * hz).min(top), 1.307, self.sr);
        // After: the first mirror image stays (the sparkle), the ones above it go.
        self.post.set((1.6 * hz).min(top), 0.707, self.sr);
        if self.thin {
            self.hp.set(20.0 * (THIN_HZ / 20.0).powf(a.abs()), 0.7, self.sr);
        }
    }

    #[inline]
    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let peak = x[0].abs().max(x[1].abs());
        self.level = (self.level * self.level_fall).max(peak);
        self.tall = (self.tall * self.fall).max(peak);
        let f = [0, 1].map(|c| {
            let v = self.pre[0].tick(c, x[c]).low;
            self.pre[1].tick(c, v).low
        });
        // The clock: when a period ends inside this frame, the frame is part old value, part new.
        let mut y = self.held;
        self.phase += self.rate;
        if self.phase >= self.period {
            self.phase -= self.period;
            let new_part = (self.phase / self.rate).clamp(0.0, 1.0);
            let q = self.step * self.level;
            for c in 0..2 {
                let v = if q > 1e-9 { (f[c] / q).round() * q } else { f[c] };
                y[c] = self.held[c] + (v - self.held[c]) * new_part;
                self.held[c] = v;
            }
            self.period = 1.0 + JITTER * self.rng.next() * (1.0 - self.rate);
        }
        let mut out = [0f32; 2];
        let (mut pin, mut pout) = (0f32, 0f32);
        for c in 0..2 {
            let mut v = self.post.tick(c, y[c]).low;
            if self.thin {
                v = self.hp.tick(c, v).high;
            }
            pin += x[c] * x[c];
            pout += v * v;
            out[c] = flush(ceiling(v * self.even, self.tall));
        }
        // As loud as it went in (evened over half a second; from the first frames on: the mean so far).
        self.seen = (self.seen + 1).min(1 << 24);
        let k = self.slow.max(1.0 / self.seen as f32);
        self.power[0] += (pin - self.power[0]) * k;
        self.power[1] += (pout - self.power[1]) * k;
        let to = ((self.power[0] + 1e-10) / (self.power[1] + 1e-10)).sqrt().clamp(0.5, 4.0);
        self.even += (to - self.even) * 0.002;
        out
    }
}
