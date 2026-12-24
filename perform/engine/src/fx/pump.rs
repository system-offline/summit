//! [fx] Pump and Step gate: the volume moves on the grid.
//!
//! - **Pump** is the sidechain feel without a compressor: on every beat the sound drops and swells back. What makes
//!   it a pump and not a tremolo is the shape: down within 6 ms *after* the beat (a compressor's attack: the click
//!   of the kick still gets through), then back up along a curve that is quick at first and eases into the top, done
//!   some way before the next beat. SHAPE moves that from a short tight dip to a long lazy swell that only just
//!   arrives. Volume-shaping plugins do the same with a drawn curve on the tempo (Cableguys Kickstart: a set of
//!   curves and a band split, https://www.cableguys.com/downloads/Nicky-Romero-Kickstart-2-Manual.pdf; Xfer LFOTool).
//!   Those duck the bass *for* a kick that is somewhere else; here the kick is in the same track, so it is the other
//!   way round: under `KEEP_HZ` the sound goes past the pump and the kick keeps its weight. (With only the LOW range
//!   chosen the bass is what is meant, and it is ducked: the bass of one track under the kick of another.)
//! - **Step gate**: eight steps over the beat value, each open or shut, with Trans' edges (open just before its time,
//!   so a kick on it is whole). LENGTH is how long an open step stays open; all the way up, neighbours join into one
//!   long note (the "tie" of Kilohearts' Trance Gate, https://kilohearts.com/products/trance_gate).
//!
//! Everything a block sets is worked out every `TICK` frames, whatever the block size.

use super::kit::{smoothstep, Ramp};
use super::modulation::Beat;
use super::FxKind;
use crate::dsp::{Smooth, Svf};

/// Under this the pump leaves the music alone.
pub const KEEP_HZ: f32 = 150.0;
const TICK: usize = 16;
/// The pump comes down in this time (s), and never moves faster than that.
const FALL_S: f32 = 0.006;

/// The step gate's patterns worth a name: bit 0 is the first step. All but Offbeat are open on steps 1 and 5, where
/// the kicks are at 2 beats, so a whole track keeps its pulse.
pub const PATTERNS: [(&str, u8); 6] = [
    ("straight", 0b0101_0101),
    ("gallop", 0b1101_1101),
    ("tresillo", 0b0101_1011),
    ("stutter", 0b1111_0101),
    ("half", 0b0000_1111),
    ("offbeat", 0b1010_1010),
];

/// How far down the pump is (0..1), `c` cycles in, a cycle of `frames`; `p` = SHAPE.
fn duck(c: f64, frames: f32, sr: f32, p: f32) -> f32 {
    let t = c.rem_euclid(1.0) as f32 * frames;
    let fall = (FALL_S * sr).min(0.08 * frames);
    if t < fall {
        return smoothstep(t / fall);
    }
    // Back up by a quarter of the cycle (tight) to nearly all of it (lazy).
    let back = (0.25 + 0.72 * p) * frames;
    let u = (t - fall) / (back - fall).max(1.0);
    if u >= 1.0 { 0.0 } else { (1.0 - u).powf(2.2 - 0.9 * p) }
}

pub struct Pulse {
    sr: f32,
    left: usize,
    fresh: bool,
    /// The pump: how far down, and its step a frame.
    a: f32,
    step: f32,
    param: f32,
    param_k: f32,
    // The bass split (LR4).
    x: Svf,
    x_lo: Svf,
    x_hi: Svf,
    /// 1: the bass goes past the pump.
    keep: Ramp,
    /// The gate: how open.
    gate: f32,
    /// The gate's steps (bit 0 first).
    pub steps: u8,
}

impl Pulse {
    pub fn new(sr: f32) -> Pulse {
        let x = Svf::new(KEEP_HZ, std::f32::consts::FRAC_1_SQRT_2, sr);
        let mut keep = Ramp::new(sr, 20.0);
        (keep.v, keep.target) = (1.0, 1.0);
        Pulse {
            sr,
            left: 0,
            fresh: true,
            a: 0.0,
            step: 0.0,
            param: 0.5,
            param_k: 1.0 - (-(TICK as f32) / (0.02 * sr)).exp(),
            x,
            x_lo: x,
            x_hi: x,
            keep,
            gate: 1.0,
            steps: PATTERNS[0].1,
        }
    }

    pub fn reset(&mut self) {
        self.left = 0;
        self.fresh = true;
        self.gate = 1.0;
        for f in [&mut self.x, &mut self.x_lo, &mut self.x_hi] {
            f.reset();
        }
    }

    /// `param`: the second knob; `bass`: duck the bass too (only the LOW range is chosen).
    #[allow(clippy::too_many_arguments)]
    pub fn process(&mut self, kind: FxKind, buf: &mut [f32], n: usize, b: Beat, param: f32, bass: bool, depth: &mut Smooth, env: &mut Ramp, kfade: &mut Ramp) {
        self.keep.target = if bass { 0.0 } else { 1.0 };
        let frames = (b.period / b.bpf) as f32;
        let mut f = 0;
        while f < n {
            let beat = b.beat + f as f64 * b.bpf;
            if self.left == 0 {
                if self.fresh {
                    self.param = param;
                    self.keep.v = self.keep.target;
                }
                self.param += (param - self.param) * self.param_k;
                if kind == FxKind::Pump {
                    let to = duck((beat + TICK as f64 * b.bpf) / b.period, frames, self.sr, self.param);
                    if self.fresh {
                        self.a = duck(beat / b.period, frames, self.sr, self.param);
                    }
                    // (A seek, a new beat value, a throw of SHAPE: never faster than the fall itself.)
                    let most = 1.5 * TICK as f32 / (FALL_S * self.sr);
                    self.step = (to - self.a).clamp(-most, most) / TICK as f32;
                }
                self.fresh = false;
                self.left = TICK;
            }
            let m = self.left.min(n - f);
            let x = &mut buf[2 * f..2 * (f + m)];
            let on = || (depth.next(), env.next() * kfade.next());
            match kind {
                FxKind::Pump => self.pump(x, on),
                _ => self.gate(x, frames / 8.0, beat / b.period, on),
            }
            self.left -= m;
            f += m;
        }
    }

    fn pump(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            self.a = (self.a + self.step).clamp(0.0, 1.0);
            let (d, m) = on();
            let keep = self.keep.next();
            // LEVEL/DEPTH: how deep; all the way up it goes to silence.
            let g = 1.0 - (1.0 - (1.0 - d) * (1.0 - d)) * self.a;
            let g_lo = g + (1.0 - g) * keep;
            // (The first bit of the knob brings it in: at 0 the music is untouched.)
            let e = (d * 20.0).clamp(0.0, 1.0);
            let m = m * e * e * (3.0 - 2.0 * e);
            for (c, x) in x.iter_mut().enumerate() {
                let s = self.x.tick(c, *x);
                let (lo, hi) = (self.x_lo.tick(c, s.low).low, self.x_hi.tick(c, s.high).high);
                *x += (g_lo * lo + g * hi - *x) * m;
            }
        }
    }

    /// `frames`: a step; `c`: cycles in.
    fn gate(&mut self, x: &mut [f32], frames: f32, c: f64, mut on: impl FnMut() -> (f32, f32)) {
        let rise = (0.0025 * self.sr).min(0.05 * frames);
        let fall = (0.005 * self.sr).min(0.1 * frames);
        let slew = 1.0 / (0.0015 * self.sr);
        let at = (c - c.floor()) as f32 * 8.0 * frames;
        // LENGTH: a tenth of the step to all of it (then two open steps side by side are one).
        let open = (0.1 + 0.9 * self.param) * frames;
        for (f, x) in x.chunks_exact_mut(2).enumerate() {
            let (d, m) = on();
            let t = (at + f as f32).rem_euclid(8.0 * frames);
            let i = ((t / frames) as usize).min(7);
            let t = t - i as f32 * frames;
            let (this, next) = (self.steps >> i & 1 != 0, self.steps >> ((i + 1) & 7) & 1 != 0);
            let mut g = 0f32;
            if this {
                g = if t < open { 1.0 } else { (1.0 - (t - open) / fall).max(0.0) };
            }
            if next {
                g = g.max(1.0 - (frames - t) / rise);
            }
            self.gate += (g - self.gate).clamp(-slew, slew);
            let shut = (1.0 - d) * (1.0 - d);
            let g = 1.0 - m * (1.0 - shut) * (1.0 - smoothstep(self.gate));
            x[0] *= g;
            x[1] *= g;
        }
    }
}
