//! [r37] Smash: three-band dynamics and dirt on one knob (what OTT and per-band distortion do in a studio chain),
//! made for a finished, loud master.
//!
//! - Right ("squeeze"): Ableton's OTT idea (three bands, each squeezed from above and from below;
//!   <https://www.edmprod.com/ott-tutorial/>), with three changes for a whole mix: thresholds follow each band's own
//!   long-term level (so a quiet intro and a loud drop get the same treatment), the hit itself passes untouched (the
//!   lift is gone within a millisecond of a hit and the squeeze comes on with OTT's slow attacks: 48 / 22 / 13 ms), and
//!   the lift ends 30-40 dB under the music (hiss and silence stay where they are).
//! - Left ("dirt"): each band is driven on its own (Ohmicide / Saturn style), by an amount that follows the band's
//!   level. The bass is only rounded, the mids take the filth (a slightly lopsided curve: even harmonics first), the
//!   highs a little. A cubic clipper with first-order antiderivative anti-aliasing (Parker, Zavalishin, Le Bihan,
//!   "Reducing the aliasing of nonlinear waveshaping using continuous-time convolution", DAFx-16); the mids and
//!   highs at twice the sample rate on top of that (23-tap half-band filters; the bass and the untouched sound wait
//!   the same 11 frames), with the treble the anti-aliasing costs given back.
//! - Every band comes out at the level it went in (slowly evened), so the tone and the loudness stay; no peak comes
//!   out taller than the input's recent peaks (a soft ceiling).

use super::kit::{flush, warm, OnePole};
use crate::dsp::Svf;

/// Frames between two looks at the bands' levels.
const STEP: usize = 8;
/// Where the bands part (Hz): the kick's weight alone in the low one.
const CROSS: [f32; 2] = [120.0, 2500.0];
/// Squeeze, per band (low, mid, high): dB taken per dB above the band's own level, given per dB under it, and the most given.
const DOWN: [f32; 3] = [0.7, 0.95, 1.0];
const UP: [f32; 3] = [0.8, 1.0, 1.0];
const MAX_UP: [f32; 3] = [10.0, 18.0, 18.0];
/// The squeeze starts this far above the band's level (dB, soft over 6), the lift this far under.
const OVER: f32 = -6.0;
const UNDER: f32 = 0.0;
/// How fast a band's level is let go (ms): short enough that what lies between two hits comes up before the next
/// one (at 180 / 140 / 100 ms a loud master hardly changed: measured, fidelity/sound_audit.py `smash`).
const RELEASE_MS: [f32; 3] = [90.0, 60.0, 40.0];
/// The knob's law: the first quarter of the travel already does half of it (squeeze), an eighth (dirt).
const SQUEEZE_LAW: f32 = 0.5;
const DIRT_LAW: f32 = 1.4;
/// A little smile at full squeeze (dB).
const TILT: [f32; 3] = [2.0, 0.0, 3.0];
/// Drive at full left: low, mid, high.
const DIRT: [f32; 3] = [1.2, 17.0, 5.0];
/// What makes the mids' curve lopsided.
const BIAS: [f64; 3] = [0.0, 0.22, 0.0];
/// How much each band counts for loudness (about the K curve).
const HEARD: [f32; 3] = [0.8, 1.0, 2.2];
/// A band under this (linear) is not driven any harder.
const FLOOR: f32 = 0.003;
/// Gives back the treble of the anti-aliasing (its two-sample mean, at twice the rate): flat within 0.5 dB to 32 kHz at 48 kHz.
const TREBLE: f32 = 0.7;
/// The half-band filter's taps on one side of its centre, and what it delays (frames, up and down together).
const HALF: usize = 6;
const LATE: usize = 2 * HALF - 1;

/// The odd taps of a 23-tap half-band low-pass (Kaiser window, about 50 dB), outermost first.
fn half_band() -> [f32; 2 * HALF] {
    let i0 = |x: f64| (0..20).fold((1.0, 1.0), |(sum, term): (f64, f64), k| {
        let t = term * (x / 2.0 / (k + 1) as f64).powi(2);
        (sum + t, t)
    }).0;
    let beta = 4.55;
    std::array::from_fn(|i| {
        let n = 2.0 * i as f64 - LATE as f64;
        let w = i0(beta * (1.0 - (n / (LATE as f64 + 1.0)).powi(2)).sqrt()) / i0(beta);
        ((std::f64::consts::FRAC_PI_2 * n).sin() / (std::f64::consts::PI * n) * w) as f32
    })
}

/// The last 16 values of each channel (`at` counts frames).
#[derive(Clone, Copy, Default)]
struct Past([[f32; 16]; 2]);

impl Past {
    #[inline]
    fn put(&mut self, c: usize, at: usize, x: f32) {
        self.0[c][at & 15] = x;
    }
    #[inline]
    fn ago(&self, c: usize, at: usize, n: usize) -> f32 {
        self.0[c][at.wrapping_sub(n) & 15]
    }
    /// The two samples at twice the rate that follow from `x` (given to `put` just before).
    #[inline]
    fn twice(&self, k: &[f32; 2 * HALF], c: usize, at: usize) -> [f32; 2] {
        let mut a = 0f32;
        for (i, k) in k.iter().enumerate() {
            a += k * self.ago(c, at, i);
        }
        [2.0 * a, self.ago(c, at, HALF - 1)]
    }
}

/// Back to the engine's rate: the last 32 samples at twice the rate, per channel.
#[derive(Clone, Copy, Default)]
struct Halve([[f32; 32]; 2]);

impl Halve {
    #[inline]
    fn tick(&mut self, k: &[f32; 2 * HALF], c: usize, at: usize, y: [f32; 2]) -> f32 {
        let r = &mut self.0[c];
        let p = 2 * at;
        r[p & 31] = y[0];
        let mut a = 0.5 * r[p.wrapping_sub(LATE) & 31];
        for (i, k) in k.iter().enumerate() {
            a += k * r[p.wrapping_sub(2 * i) & 31];
        }
        r[(p + 1) & 31] = y[1];
        a
    }
}

/// No peak above `top`: untouched up to three quarters of it, then bent.
#[inline]
pub(super) fn ceiling(v: f32, top: f32) -> f32 {
    const KNEE: f32 = 0.75;
    let t = top.max(1e-6);
    let a = v.abs() / t;
    if a <= KNEE {
        v
    } else {
        (t * (KNEE + (1.0 - KNEE) * warm((a - KNEE) / (1.0 - KNEE)))).copysign(v)
    }
}

/// Three bands that sum to an all-pass of the input (two Linkwitz-Riley crossovers, 24 dB/octave).
#[derive(Clone, Copy)]
struct Split([Svf; 7]);

impl Split {
    fn new(sr: f32) -> Split {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let (a, b) = (Svf::new(CROSS[0], q, sr), Svf::new(CROSS[1].min(sr * 0.2), q, sr));
        Split([a, a, a, b, b, b, b])
    }
    #[inline]
    fn tick(&mut self, c: usize, x: f32) -> [f32; 3] {
        let f = &mut self.0;
        let s1 = f[0].tick(c, x);
        let low4 = f[1].tick(c, s1.low).low;
        let rest = f[2].tick(c, s1.high).high;
        let low = f[6].tick(c, low4).allpass();
        let s2 = f[3].tick(c, rest);
        [low, f[4].tick(c, s2.low).low, f[5].tick(c, s2.high).high]
    }
}

/// Cubic soft clipper (1.5u - 0.5u^3, flat beyond +-1) with first-order antiderivative anti-aliasing.
#[derive(Clone, Copy, Default)]
struct Clip {
    u: [f64; 2],
    f: [f64; 2],
}

#[inline]
fn curve(u: f64) -> f64 {
    if u.abs() < 1.0 {
        u * (1.5 - 0.5 * u * u)
    } else {
        u.signum()
    }
}
#[inline]
fn area(u: f64) -> f64 {
    let a = u.abs();
    if a < 1.0 {
        a * a * (0.75 - 0.125 * a * a)
    } else {
        a - 0.375
    }
}

impl Clip {
    fn rest(bias: f64) -> Clip {
        Clip { u: [bias; 2], f: [area(bias); 2] }
    }
    #[inline]
    fn tick(&mut self, c: usize, u: f64) -> f64 {
        let f = area(u);
        let du = u - self.u[c];
        let y = if du.abs() > 1e-5 { (f - self.f[c]) / du } else { curve(0.5 * (u + self.u[c])) };
        (self.u[c], self.f[c]) = (u, f);
        y
    }
}

/// The level a band driven by `g` comes out at, against one that is not (measured on music; evened exactly later).
fn driven(g: f32) -> f32 {
    let lin = 0.5 * g;
    lin / (1.0 + (lin / 0.85) * (lin / 0.85)).sqrt()
}

pub struct Smash {
    split: Split,
    /// What a band was at its loudest and its power in this step, in and out.
    peak: [f32; 3],
    acc: [[f32; 2]; 3],
    /// Fast (peak) and slow (power) followers, and the band's long-term power.
    fast: [f32; 3],
    slow: [f32; 3],
    long: [f32; 3],
    /// Slow powers in and out: what evens each band.
    pin: [f32; 3],
    pout: [f32; 3],
    /// Gain (squeeze) or drive in and out (dirt), and the evening gain; each with its step per frame.
    gain: [[f32; 2]; 3],
    pre: [[f32; 2]; 3],
    post: [[f32; 2]; 3],
    make: [[f32; 2]; 3],
    clip: [Clip; 3],
    taps: [f32; 2 * HALF],
    at: usize,
    /// Mids and highs on their way up, their sum on its way down; the bass and the untouched sound, waiting for them.
    up: [Past; 2],
    down: Halve,
    wait: [Past; 2],
    treble: [f32; 2],
    dc: OnePole,
    n: usize,
    looks: u32,
    att_fast: f32,
    attack: [f32; 3],
    release: [f32; 3],
    long_up: f32,
    long_down: f32,
    even: f32,
    /// The input's peak, falling over a second: no hit comes out taller than it went in.
    tall: f32,
    fall: f32,
}

impl Smash {
    pub fn new(sr: f32) -> Smash {
        let k = |ms: f32| 1.0 - (-(STEP as f32) / (ms * 0.001 * sr)).exp();
        let mut s = Smash {
            split: Split::new(sr),
            peak: [0.0; 3],
            acc: [[0.0; 2]; 3],
            fast: [0.0; 3],
            slow: [0.0; 3],
            long: [0.0; 3],
            pin: [0.0; 3],
            pout: [0.0; 3],
            gain: [[1.0, 0.0]; 3],
            pre: [[1.0, 0.0]; 3],
            post: [[1.0, 0.0]; 3],
            make: [[1.0, 0.0]; 3],
            clip: [Clip::default(); 3],
            taps: half_band(),
            at: 0,
            up: [Past::default(); 2],
            down: Halve::default(),
            wait: [Past::default(); 2],
            treble: [0.0; 2],
            dc: OnePole::new(12.0, sr),
            n: 0,
            looks: 0,
            att_fast: k(0.7),
            attack: [k(47.8), k(22.4), k(13.5)],
            release: [k(RELEASE_MS[0]), k(RELEASE_MS[1]), k(RELEASE_MS[2])],
            long_up: k(500.0),
            long_down: k(4000.0),
            even: k(600.0),
            tall: 0.0,
            fall: (-1.0 / sr).exp(),
        };
        s.reset();
        s
    }
    pub fn reset(&mut self) {
        self.split.0.iter_mut().for_each(|f| f.reset());
        for k in 0..3 {
            self.clip[k] = Clip::rest(BIAS[k]);
            (self.gain[k], self.pre[k], self.make[k]) = ([1.0, 0.0], [1.0, 0.0], [1.0, 0.0]);
            self.post[k] = [1.0 / 1.5, 0.0];
        }
        (self.peak, self.acc, self.fast, self.slow, self.long) = ([0.0; 3], [[0.0; 2]; 3], [0.0; 3], [0.0; 3], [0.0; 3]);
        (self.pin, self.pout, self.treble, self.n, self.looks, self.tall) = ([0.0; 3], [0.0; 3], [0.0; 2], 0, 0, 0.0);
        self.dc.reset();
        (self.up, self.down, self.wait, self.at) = ([Past::default(); 2], Halve::default(), [Past::default(); 2], 0);
    }

    /// One frame at amount `a` (-1 dirt ... 1 squeeze), `mix` of it against the untouched bands.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], a: f32, mix: f32) -> [f32; 2] {
        let b = [self.split.tick(0, x[0]), self.split.tick(1, x[1])];
        let (mut y, mut dry) = ([0f32; 2], [0f32; 2]);
        let dirt = a < 0.0;
        let at = self.at;
        self.at = at.wrapping_add(1);
        // (Mids and highs at twice the rate, summed there.)
        let mut fine = [[0f32; 2]; 2];
        for k in 0..3 {
            let v = [b[0][k], b[1][k]];
            self.peak[k] = self.peak[k].max(v[0].abs()).max(v[1].abs());
            self.acc[k][0] += v[0] * v[0] + v[1] * v[1];
            self.make[k][0] += self.make[k][1];
            let make = self.make[k][0];
            dry[0] += v[0];
            dry[1] += v[1];
            if !dirt {
                self.gain[k][0] += self.gain[k][1];
                let p = [v[0] * self.gain[k][0], v[1] * self.gain[k][0]];
                self.acc[k][1] += p[0] * p[0] + p[1] * p[1];
                y = [y[0] + p[0] * make, y[1] + p[1] * make];
                continue;
            }
            self.pre[k][0] += self.pre[k][1];
            self.post[k][0] += self.post[k][1];
            let (g, back, bias) = (self.pre[k][0] as f64, self.post[k][0], BIAS[k]);
            let rest = curve(bias);
            for c in 0..2 {
                if k == 0 {
                    let p = (self.clip[0].tick(c, v[c] as f64 * g) as f32) * back;
                    self.acc[0][1] += p * p;
                    self.wait[0].put(c, at, p * make);
                    y[c] = self.wait[0].ago(c, at, LATE);
                } else {
                    self.up[k - 1].put(c, at, v[c]);
                    let two = self.up[k - 1].twice(&self.taps, c, at);
                    for (i, u) in two.into_iter().enumerate() {
                        let p = (self.clip[k].tick(c, u as f64 * g + bias) - rest) as f32 * back;
                        self.acc[k][1] += 0.5 * p * p;
                        fine[c][i] += p * make;
                    }
                }
            }
        }
        if dirt {
            for c in 0..2 {
                for v in &mut fine[c] {
                    self.treble[c] = flush((1.0 + TREBLE) * *v - TREBLE * self.treble[c]);
                    *v = self.treble[c];
                }
                y[c] = self.dc.hp(c, y[c] + self.down.tick(&self.taps, c, at, fine[c]));
                self.wait[1].put(c, at, dry[c]);
                dry[c] = self.wait[1].ago(c, at, LATE);
            }
        }
        self.tall = (self.tall * self.fall).max(x[0].abs()).max(x[1].abs());
        let out = [0, 1].map(|c| flush(ceiling(dry[c] + (y[c] - dry[c]) * mix, self.tall)));
        self.n += 1;
        if self.n == STEP {
            self.look(a);
        }
        out
    }

    fn look(&mut self, a: f32) {
        self.n = 0;
        let amt = a.abs().min(1.0);
        self.looks = (self.looks + 1).min(1 << 24);
        // (Just switched on: the plain mean of what has been heard so far, until the slow followers take over.)
        let first = 1.0 / self.looks as f32;
        let per = 1.0 / STEP as f32;
        let (mut heard, mut tilted) = (1e-12f32, 1e-12f32);
        let mut tilt = [1f32; 3];
        // (What lies far under the band's level, hiss and silence after the music, gets neither the smile nor the evening gain.)
        let mut awake = [1f32; 3];
        for k in 0..3 {
            let [pw, po] = std::mem::take(&mut self.acc[k]).map(|v| v * 0.5 * per);
            let pk = std::mem::take(&mut self.peak[k]);
            let c = if pw > self.long[k] { self.long_up } else { self.long_down };
            self.long[k] += (pw - self.long[k]) * c.max(first);
            self.pin[k] += (pw - self.pin[k]) * self.even.max(first);
            self.pout[k] += (po - self.pout[k]) * self.even.max(first);
            self.fast[k] += (pk - self.fast[k]) * if pk > self.fast[k] { self.att_fast } else { self.release[k] };
            self.slow[k] += (pw - self.slow[k]) * if pw > self.slow[k] { self.attack[k] } else { self.release[k] };
            if a >= 0.0 {
                let long = 10.0 * self.long[k].max(1e-12).log10();
                let over = 10.0 * self.slow[k].max(1e-12).log10() - long - OVER;
                // (A sine's peak is 3 dB over its level, music's more.)
                let level = 20.0 * self.fast[k].max(1e-6).log10() - long - 4.0;
                let cut = if over <= -3.0 { 0.0 } else if over < 3.0 { (over + 3.0) * (over + 3.0) / 12.0 } else { over };
                // (Hiss and silence stay where they are.)
                awake[k] = ((level + 42.0) / 12.0).clamp(0.0, 1.0);
                let lift = ((UNDER - level).max(0.0) * UP[k]).min(MAX_UP[k]) * awake[k] * ((long + 70.0) / 10.0).clamp(0.0, 1.0);
                let amt = amt.powf(SQUEEZE_LAW);
                let to = 10f32.powf((lift - cut * DOWN[k]) * amt / 20.0);
                self.gain[k][1] = (to - self.gain[k][0]) * per;
                tilt[k] = 10f32.powf(TILT[k] * amt / 20.0);
            } else {
                let g = 1.0 + DIRT[k] * amt.powf(DIRT_LAW);
                let r = self.long[k].sqrt().max(FLOOR);
                let pre = g / (3.0 * r);
                self.pre[k][1] = (pre - self.pre[k][0]) * per;
                self.post[k][1] = (r / (driven(g) * 1.0) - self.post[k][0]) * per;
            }
            heard += HEARD[k] * self.pin[k];
            tilted += HEARD[k] * self.pin[k] * tilt[k] * tilt[k];
        }
        let all = (heard / tilted).sqrt();
        for k in 0..3 {
            let to = (((self.pin[k] + 1e-10) / (self.pout[k] + 1e-10)).sqrt().clamp(0.4, 2.5) * tilt[k] * all).powf(awake[k]);
            self.make[k][1] = (to - self.make[k][0]) * per;
        }
    }
}
