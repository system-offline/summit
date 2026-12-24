//! [fx] Two ways to move past the ends of a sweep: the flanger's through-zero range (`Jet`) and the endless phaser
//! (`Endless`).
//!
//! **Jet.** Tape flanging is two copies of a song drifting *past* each other; at the crossing the inverted pair cancels
//! and the sound turns inside out (https://www.soundonsound.com/sound-advice/vintage-flanging). The usual digital way
//! holds the dry sound back so that the other copy can overtake it, which makes the deck late. Here nothing waits: the
//! copy that has to be behind is the one delayed, first the one, then the other. One of the two is always the live sound
//! (three frames late, for the interpolation), their *difference* runs from minus to plus through nought, and with the
//! effect off there is no delay at all. The hole stops at about −13 dB and left crosses a frame before right: the floor
//! never drops out, and mono hears the same.
//! The crossings fall on the beat its cycle starts on and half a cycle later.
//!
//! **Endless.** A phaser is `(1 + D) / (1 − g·D)`, D a chain of all-passes. Here D is turned round by a slowly growing
//! angle as well, a frequency shift of a fraction of a hertz, so every notch moves up to where the next one was, for
//! ever (Bode's barber-pole phaser; Esqueda, Välimäki, Parker, "Barberpole phasing and flanging illusions", DAFx-15,
//! the third method). The corners of the all-passes lie evenly over the octaves, so the notches do too. The turning is done
//! inside the feedback loop, on the sound and its 90-degree partner together, so the ringing peaks travel with the notches.
//! The partner comes from two all-pass paths whose coefficients are those of an elliptic half-band filter (Valenzuela and
//! Constantinides, "Digital signal processing schemes for efficient interpolation and decimation", 1983), worked
//! out in `ninety`.

use super::kit::{smoothstep, Ramp, Ring};
use super::modulation::KEEP_HZ;
use crate::dsp::{Smooth, Svf};
use crate::simd::V4;
use std::f64::consts::TAU;

const TICK: usize = 16;
/// The second knob from here on: through zero.
pub const JET_FROM: f32 = 0.75;
/// How much of the crossing copy is taken away: what is left of the hole.
const HOLE: f32 = 0.72;
/// Frames both copies are late.
const BASE: f64 = 3.0;

/// The difference of the two copies over a cycle, 0..1 with 0.5 = none: slow through nought, on the beat.
pub fn cross(c: f64) -> f32 {
    let p = c.rem_euclid(1.0) as f32;
    let tri = if p < 0.25 { 4.0 * p } else if p < 0.75 { 2.0 - 4.0 * p } else { 4.0 * p - 4.0 };
    0.5 + 0.5 * tri * (0.25 + 0.75 * tri.abs())
}

/// The flanger's through-zero range.
pub struct Jet {
    sr: f32,
    line: Ring,
    mix: Ramp,
    now: [f32; 3],
    step: [f32; 3],
}

impl Jet {
    pub fn new(sr: f32) -> Jet {
        Jet { sr, line: Ring::new((0.008 * sr) as usize), mix: Ramp::new(sr, 40.0), now: [0.0; 3], step: [0.0; 3] }
    }
    pub fn reset(&mut self) {
        self.line.reset_valid();
        self.mix.v = 0.0;
    }
    /// The next tick: `at` = the sweep (`cross`), `p` = the knob, `secs` a cycle, `d` LEVEL/DEPTH.
    pub fn tick(&mut self, at: f32, p: f32, secs: f32, d: f32, fresh: bool) {
        self.mix.target = if p >= JET_FROM { 1.0 } else { 0.0 };
        // How far apart the copies drift: up to 1.5 ms where the range starts, 5 ms at its end; less when it goes fast.
        let far = (0.0015 * (5.0f32 / 1.5).powf(((p - JET_FROM) / (1.0 - JET_FROM)).clamp(0.0, 1.0))).min(0.0002 + 0.002 * secs);
        let h = HOLE * d * (2.0 - d);
        let to = [(2.0 * at - 1.0) * far * self.sr, h, 1.0 / (1.0 + h * h).sqrt()];
        if fresh || self.mix.v == 0.0 {
            self.now = to;
        }
        if fresh {
            self.mix.v = self.mix.target;
        }
        self.step = std::array::from_fn(|i| (to[i] - self.now[i]) / TICK as f32);
    }
    /// `hi`: the sound without its bass; gives how much of the jet is on, and the jet.
    #[inline]
    pub fn frame(&mut self, hi: [f32; 2]) -> (f32, [f32; 2]) {
        self.line.write(hi[0], hi[1]);
        for (v, s) in self.now.iter_mut().zip(self.step) {
            *v += s;
        }
        let m = self.mix.next();
        if m == 0.0 {
            return (0.0, hi);
        }
        let [d, h, level] = self.now;
        let w = self.line.w as f64 - 1.0 - BASE;
        let y = std::array::from_fn(|c| {
            let d = d + if c == 0 { -0.5 } else { 0.5 };
            // (Rounded at the corner, so the pitch never jumps.)
            let a = 0.5 * ((d * d + 1.0).sqrt() + d);
            level * (self.line.read_c(w - a as f64, c) - h * self.line.read_c(w - (a - d) as f64, c))
        });
        (smoothstep(m), y)
    }
}

/// Coefficients of two all-pass paths 90° apart from `edge` (of the sample rate) to as far from its half.
fn ninety(edge: f64) -> [f64; PARTS] {
    let k = ((1.0 - 2.0 * edge) * std::f64::consts::FRAC_PI_4).tan().powi(2);
    let r = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - r) / (1.0 + r);
    let q = e + 2.0 * e.powi(5) + 15.0 * e.powi(9) + 150.0 * e.powi(13);
    let order = (2 * PARTS + 1) as f64;
    std::array::from_fn(|i| {
        let u = (i + 1) as f64 * std::f64::consts::PI / order;
        let sign = |j: i32| if j % 2 == 0 { 1.0 } else { -1.0 };
        let num: f64 = (0..8).map(|j| sign(j) * q.powi(j * (j + 1)) * ((2 * j + 1) as f64 * u).sin()).sum::<f64>() * q.powf(0.25);
        let den: f64 = 0.5 + (1..8).map(|j| sign(j) * q.powi(j * j) * (2.0 * j as f64 * u).cos()).sum::<f64>();
        let w = (num / den).powi(2);
        let x = ((1.0 - w * k) * (1.0 - w / k)).max(0.0).sqrt() / (1.0 + w);
        (1.0 - x) / (1.0 + x)
    })
}

const PARTS: usize = 8;
const STAGES: usize = 8;

pub struct Endless {
    sr: f32,
    /// The 90° pair: both paths side by side, `[L first, R first, L second, R second]`, in and out two frames back.
    co: [V4; PARTS / 2],
    x: [[V4; 2]; PARTS / 2],
    y: [[V4; 2]; PARTS / 2],
    late: [f32; 2],
    split: [Svf; 3],
    split_b: [Svf; 2],
    ap: [V4; STAGES],
    z: [V4; STAGES],
    lp_a: V4,
    lp: V4,
    lp2: V4,
    fb: V4,
    /// Cycles, and the angles (left, right) now with their step.
    at: f64,
    ang: [f64; 2],
    step: [f64; 2],
    g: [f32; 4],
    g_step: [f32; 4],
    left: usize,
    fresh: bool,
    param: f32,
    param_k: f32,
}

impl Endless {
    pub fn new(sr: f32) -> Endless {
        let a = ninety(120.0 / sr as f64);
        let x = Svf::new(KEEP_HZ, std::f32::consts::FRAC_1_SQRT_2, sr);
        let zero = V4::splat(0.0);
        Endless {
            sr,
            co: std::array::from_fn(|i| V4::new([a[2 * i] as f32, a[2 * i] as f32, a[2 * i + 1] as f32, a[2 * i + 1] as f32])),
            x: [[zero; 2]; PARTS / 2],
            y: [[zero; 2]; PARTS / 2],
            late: [0.0; 2],
            split: [x; 3],
            split_b: [x; 2],
            ap: std::array::from_fn(|i| {
                let t = Svf::g_for(240.0 * 2f32.powf(0.75 * i as f32), sr);
                V4::splat((t - 1.0) / (t + 1.0))
            }),
            z: [zero; STAGES],
            lp_a: V4::splat(1.0 - (-std::f32::consts::TAU * 9000.0 / sr).exp()),
            lp: zero,
            lp2: zero,
            fb: zero,
            at: 0.0,
            ang: [0.0; 2],
            step: [0.0; 2],
            g: [0.0; 4],
            g_step: [0.0; 4],
            left: 0,
            fresh: true,
            param: 0.5,
            param_k: 1.0 - (-(TICK as f32) / (0.02 * sr)).exp(),
        }
    }

    pub fn reset(&mut self) {
        let zero = V4::splat(0.0);
        self.x = [[zero; 2]; PARTS / 2];
        self.y = [[zero; 2]; PARTS / 2];
        self.late = [0.0; 2];
        self.split.iter_mut().chain(&mut self.split_b).for_each(|s| s.reset());
        self.z = [zero; STAGES];
        (self.lp, self.lp2, self.fb) = (zero, zero, zero);
        (self.left, self.fresh) = (0, true);
    }

    fn tick(&mut self, turn: f64, d: f32, param: f32) {
        if self.fresh {
            self.param = param;
        }
        self.param += (param - self.param) * self.param_k;
        // SPREAD: how far right is ahead of left, up to half way to the next notch.
        let side = 0.5 * (self.param * self.param) as f64;
        let g = 0.7 * d.max(0.0).powf(1.2);
        let wet = (1.0 + g) * d * (2.0 - d);
        let to = [g, wet, 1.0 / (1.0 + wet * wet / (1.0 - g * g)).sqrt(), smoothstep(d * 20.0)];
        if self.fresh {
            self.ang = [TAU * self.at, TAU * (self.at + side)];
            self.g = to;
            self.fresh = false;
        }
        self.at += turn * TICK as f64;
        let ang = [TAU * self.at, TAU * (self.at + side)];
        self.step = std::array::from_fn(|i| (ang[i] - self.ang[i]) / TICK as f64);
        self.g_step = std::array::from_fn(|i| (to[i] - self.g[i]) / TICK as f32);
        if self.at.abs() > 1000.0 {
            let whole = self.at.trunc();
            self.at -= whole;
            self.ang.iter_mut().for_each(|a| *a -= TAU * whole);
        }
    }

    /// `turn`: cycles a frame (a cycle = every notch where the next one was), negative = falling.
    pub fn run(&mut self, x: &mut [f32], turn: f64, param: f32, depth: &mut Smooth, env: &mut Ramp, kfade: &mut Ramp) {
        let turn = turn.clamp(-20.0 / self.sr as f64, 20.0 / self.sr as f64);
        let mut rest = x;
        while rest.len() >= 2 {
            if self.left == 0 {
                self.tick(turn, depth.value, param);
                self.left = TICK;
            }
            let n = self.left.min(rest.len() / 2);
            let (now, later) = rest.split_at_mut(2 * n);
            self.left -= n;
            rest = later;
            // The angle turns by the same little step every frame.
            let mut rot = self.ang.map(|a| a.sin_cos());
            let by = self.step.map(|a| a.sin_cos());
            for fr in now.chunks_exact_mut(2) {
                depth.next();
                let m = env.next() * kfade.next();
                for (v, s) in self.g.iter_mut().zip(self.g_step) {
                    *v += s;
                }
                let [g, wet, level, engage] = self.g;
                let m = m * engage;
                let mut v = V4::new([fr[0], fr[1], self.late[0], self.late[1]]);
                self.late = [fr[0], fr[1]];
                for i in 0..PARTS / 2 {
                    let o = (self.co[i] * (v + self.y[i][1]) - self.x[i][1]).flush();
                    self.x[i] = [v, self.x[i][0]];
                    self.y[i] = [o, self.y[i][0]];
                    v = o;
                }
                let v = v.array();
                let mut low = [0f32; 2];
                let mut re = [0f32; 2];
                let mut im = [0f32; 2];
                for c in 0..2 {
                    let s = self.split[0].tick(c, v[c]);
                    low[c] = self.split[1].tick(c, s.low).low;
                    re[c] = self.split[2].tick(c, s.high).high;
                    let h = self.split_b[0].tick(c, v[2 + c]).high;
                    im[c] = self.split_b[1].tick(c, h).high;
                }
                let fb = self.fb.array();
                let mut w = [0f32; 4];
                for c in 0..2 {
                    let (s, k) = (rot[c].0 as f32, rot[c].1 as f32);
                    let (a, b) = (re[c] + g * 2.0 * super::kit::warm(0.5 * fb[2 * c]), im[c] + g * 2.0 * super::kit::warm(0.5 * fb[2 * c + 1]));
                    (w[2 * c], w[2 * c + 1]) = (a * k - b * s, a * s + b * k);
                    let (s0, k0) = rot[c];
                    let (s1, k1) = by[c];
                    rot[c] = (s0 * k1 + k0 * s1, k0 * k1 - s0 * s1);
                }
                let mut y = V4::new(w);
                for (a, z) in self.ap.iter().zip(&mut self.z) {
                    let o = *a * y + *z;
                    *z = (y - *a * o).flush();
                    y = o;
                }
                self.lp = (self.lp + self.lp_a * (y - self.lp)).flush();
                self.fb = self.lp;
                let y = self.lp.array();
                for c in 0..2 {
                    fr[c] += (low[c] + level * (re[c] + wet * y[2 * c]) - fr[c]) * m;
                }
            }
            for i in 0..2 {
                self.ang[i] += self.step[i] * n as f64;
            }
        }
        // Something not a number came in: don't keep it going round.
        if !self.fb.array().iter().sum::<f32>().is_finite() || !self.y[PARTS / 2 - 1][0].array().iter().sum::<f32>().is_finite() {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two paths are 90° apart, and which one is ahead.
    #[test]
    fn the_pair_is_ninety_degrees_apart() {
        for sr in [44100.0f64, 48000.0, 96000.0] {
            let a = ninety(120.0 / sr);
            for hz in [200.0, 1000.0, 5000.0, 15000.0] {
                let w = TAU * hz / sr;
                // (a − z⁻²)/(1 − a z⁻²) at e^{jw}
                let phase = |i0: usize| {
                    (i0..PARTS).step_by(2).map(|i| {
                        let (re, im) = ((-2.0 * w).cos(), (-2.0 * w).sin());
                        (-im).atan2(a[i] - re) - (-a[i] * im).atan2(1.0 - a[i] * re)
                    }).sum::<f64>()
                };
                let d = (phase(1) - w - phase(0)).rem_euclid(TAU).to_degrees();
                println!("[ninety] {sr} {hz}: {d:.3}");
                assert!((d - 270.0).abs() < 0.5, "{sr} {hz}: {d}");
            }
        }
    }
}
