//! [fx] The effects that move: flanger, phaser, filter and triplet filter, trans, noise, mobius; and the colour FX
//! Sweep and Noise. What makes them deep, and where it comes from:
//!
//! - **Even sweeps.** Delay times and corner frequencies move in octaves (an exponential sweep), so the way down takes
//!   the ear as long as the way up. The shape is half triangle, half sine: it moves all the way and bites as it turns
//!   (the Electric Mistress' triangle). Every sweep is at its top on the beat its cycle starts on.
//! - **Flanger and phaser** are `(1 + D) / (1 − g·D)`, D the delay or the all-pass chain (Smith, "Physical Audio Signal
//!   Processing": https://ccrma.stanford.edu/~jos/pasp/Flanging.html, .../Virtual_Analog_Example_Phasing.html). The usual
//!   `x + y` with feedback fills its own notches (−8 dB at g = 0.7); with the wet side at `1 + g` they go all the way
//!   down while the peaks still ring. Its power is `1 + b²/(1−g²)` times the input's, which is divided out: the music
//!   doesn't get quieter, what DJs dislike most in other mixers' flangers
//!   (https://community.enginedj.com/t/denon-dj-flanger-fx-sound/59698).
//! - **The bass stays out of it**: below `KEEP_HZ` a 24 dB/octave crossover hands it past the effect.
//! - **Mobius** is Shepard's scale (JASA 36, 1964).
//!
//! Everything a block sets is worked out every `TICK` frames, whatever the block size, and glides in between.

use super::jet::{cross, Endless, Jet, JET_FROM};
use super::kit::{flush, smoothstep, warm, OnePole, Ramp, Ring, Rng};
use super::FxKind;
use crate::dsp::{Smooth, Svf};

/// Under this the flanger and the phaser leave the music alone.
pub const KEEP_HZ: f32 = 200.0;
const TICK: usize = 16;
/// Phaser stages: four notches.
const STAGES: usize = 8;
/// Mobius: voices an octave apart, the lowest from here.
const VOICES: usize = 8;
const LOWEST: f32 = 55.0;
/// Shortest and longest flanger delay (s).
const D_MIN: f32 = 0.00012;
const D_MAX: f32 = 0.006;

/// What the unit knows of the time, at the first frame of a block.
#[derive(Clone, Copy)]
pub struct Beat {
    pub beat: f64,
    /// Beats a frame.
    pub bpf: f64,
    /// Beats a cycle; negative: falling (Mobius).
    pub period: f64,
}

/// Values worked out once a tick, on a straight line in between.
#[derive(Clone, Copy, Default)]
struct Lines {
    v: [f32; 6],
    step: [f32; 6],
}

impl Lines {
    fn aim(&mut self, to: [f32; 6], snap: bool) {
        if snap {
            self.v = to;
        }
        self.step = std::array::from_fn(|i| (to[i] - self.v[i]) / TICK as f32);
    }
    #[inline(always)]
    fn next(&mut self) -> [f32; 6] {
        for (v, s) in self.v.iter_mut().zip(self.step) {
            *v += s;
        }
        self.v
    }
}

/// Round trip 0 → 1 → 0, at 0 on the beat.
fn swing(c: f64) -> f32 {
    let p = c.rem_euclid(1.0) as f32;
    let tri = 1.0 - (1.0 - 2.0 * p).abs();
    0.5 * (tri + smoothstep(tri))
}

/// Up over three quarters of the cycle, to 1 on the beat, and off again in the first quarter.
fn riser(c: f64) -> f32 {
    let p = c.rem_euclid(1.0) as f32;
    if p < 0.25 { 1.0 - 4.0 * p } else { (p - 0.25) / 0.75 }
}

fn log_mix(a: f32, b: f32, x: f32) -> f32 {
    a * (b / a).powf(x)
}

pub struct Modulation {
    sr: f32,
    /// Frames to the next tick; nothing has run yet.
    left: usize,
    fresh: bool,
    lines: Lines,
    /// Where the sweeps (left, right) were to be by now, and how far the real ones are off, dying away: a new beat value,
    /// a seek or a turn of SPREAD never jumps.
    due: [f32; 2],
    off: [f32; 2],
    off_k: f32,
    param: f32,
    param_k: f32,
    // The bass split (LR4) of the flanger and the phaser.
    x: Svf,
    x_lo: Svf,
    x_hi: Svf,
    line: Ring,
    fb: [f32; 2],
    fb_lp: OnePole,
    fb_hp: OnePole,
    ap: [[f32; 2]; STAGES],
    // Filter: a gentle two poles, then two that sing.
    soft: Svf,
    s1: [f32; 2],
    s2: [f32; 2],
    band: [f32; 2],
    // Noise.
    rng: Rng,
    n_lp: Svf,
    n_hp: Svf,
    gate: f32,
    /// The flanger's through-zero range, and the endless phaser (`jet.rs`).
    jet: Jet,
    jet_due: f32,
    jet_off: f32,
    endless: Endless,
    // Mobius: phases, loudness and its step, frequency, place in the octave.
    osc: [f32; VOICES],
    amp: [f32; VOICES],
    amp_step: [f32; VOICES],
    hz: [f32; VOICES],
    place: f64,
}

impl Modulation {
    pub fn new(sr: f32, seed: u32) -> Modulation {
        let x = Svf::new(KEEP_HZ, std::f32::consts::FRAC_1_SQRT_2, sr);
        let per_tick = |s: f32| (-(TICK as f32) / (s * sr)).exp();
        Modulation {
            sr,
            left: 0,
            fresh: true,
            lines: Lines::default(),
            due: [0.0; 2],
            off: [0.0; 2],
            off_k: per_tick(0.025),
            param: 0.5,
            param_k: 1.0 - per_tick(0.02),
            x,
            x_lo: x,
            x_hi: x,
            line: Ring::new(((D_MAX * sr) as usize + 8).next_power_of_two()),
            fb: [0.0; 2],
            fb_lp: OnePole::new(9000.0, sr),
            fb_hp: OnePole::new(300.0, sr),
            ap: [[0.0; 2]; STAGES],
            soft: Svf::new(1000.0, 0.54, sr),
            s1: [0.0; 2],
            s2: [0.0; 2],
            band: [0.0; 2],
            rng: Rng::new(seed),
            n_lp: Svf::new(1000.0, 1.6, sr),
            n_hp: Svf::new(250.0, 0.7, sr),
            gate: 1.0,
            jet: Jet::new(sr),
            jet_due: 0.5,
            jet_off: 0.0,
            endless: Endless::new(sr),
            osc: [0.0; VOICES],
            amp: [0.0; VOICES],
            amp_step: [0.0; VOICES],
            hz: [0.0; VOICES],
            place: 0.0,
        }
    }

    /// Forget what came before (another effect, or on again somewhere else in the track).
    pub fn reset(&mut self) {
        self.left = 0;
        self.fresh = true;
        self.off = [0.0; 2];
        for f in [&mut self.x, &mut self.x_lo, &mut self.x_hi, &mut self.soft, &mut self.n_lp, &mut self.n_hp] {
            f.reset();
        }
        self.line.reset_valid();
        self.fb = [0.0; 2];
        self.fb_lp.reset();
        self.fb_hp.reset();
        self.ap = [[0.0; 2]; STAGES];
        (self.s1, self.s2, self.band) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        self.osc = [0.0; VOICES];
        self.jet.reset();
        self.endless.reset();
    }

    /// Both sweeps at the end of the coming tick, from cycle `c` moving `dc` a tick; the right one `side` behind.
    fn sweep(&mut self, shape: fn(f64) -> f32, c: f64, dc: f64, side: f64) -> [f32; 2] {
        std::array::from_fn(|i| {
            let c = c - side * i as f64;
            if self.fresh {
                self.off[i] = 0.0;
            } else {
                self.off[i] += self.due[i] - shape(c);
            }
            self.off[i] *= self.off_k;
            self.due[i] = shape(c + dc);
            (self.due[i] + self.off[i]).clamp(0.0, 1.0)
        })
    }

    /// The same for the through-zero range.
    fn sweep_jet(&mut self, c: f64, dc: f64) -> f32 {
        self.jet_off = if self.fresh { 0.0 } else { (self.jet_off + self.jet_due - cross(c)) * self.off_k };
        self.jet_due = cross(c + dc);
        (self.jet_due + self.jet_off).clamp(0.0, 1.0)
    }

    /// `param`: the second knob. LEVEL/DEPTH, on/off and the change of effect come as the unit's own ramps.
    #[allow(clippy::too_many_arguments)]
    pub fn process(&mut self, kind: FxKind, buf: &mut [f32], n: usize, b: Beat, param: f32, depth: &mut Smooth, env: &mut Ramp, kfade: &mut Ramp) {
        let mut f = 0;
        while f < n {
            if self.left == 0 {
                if self.fresh {
                    self.param = param;
                }
                self.param += (param - self.param) * self.param_k;
                self.tick(kind, b.beat + f as f64 * b.bpf, b, depth.value);
                self.fresh = false;
                self.left = TICK;
            }
            let m = self.left.min(n - f);
            let x = &mut buf[2 * f..2 * (f + m)];
            let mut on = || (depth.next(), env.next() * kfade.next());
            match kind {
                FxKind::Flanger => self.flanger(x, on),
                FxKind::Phaser => self.phaser(x, on),
                FxKind::EndlessPhaser => {
                    // (The ramps go in by themselves: it runs on angles of its own.)
                    drop(on);
                    self.endless.run(x, b.bpf / b.period, param, depth, env, kfade)
                }
                FxKind::Filter | FxKind::TripletFilter => self.filter(x, on),
                FxKind::Trans => self.trans(x, b, b.beat + f as f64 * b.bpf, on),
                FxKind::Noise => self.noise(x, on),
                FxKind::Mobius => self.mobius(x, on),
                _ => (0..m).for_each(|_| {
                    on();
                }),
            }
            self.left -= m;
            f += m;
        }
    }

    fn tick(&mut self, kind: FxKind, beat: f64, b: Beat, d: f32) {
        let (sr, p) = (self.sr, self.param);
        let (c, dc) = (beat / b.period, TICK as f64 * b.bpf / b.period);
        // SPREAD: how far right runs behind left, from nothing over an eighth of the cycle to half of it.
        // (The flanger's is all the way out by where its through-zero range starts.)
        let q = if kind == FxKind::Flanger && p > 0.5 { 0.5 + 0.5 * ((p - 0.5) / (JET_FROM - 0.5)).min(1.0) } else { p };
        let side = 0.5 * (q * q) as f64;
        // RANGE: up to two octaves lower or higher.
        let oct = 2f32.powf(4.0 * p - 2.0);
        // The first bit of LEVEL/DEPTH brings the effect in, so that 0 is the untouched music.
        let engage = smoothstep(d * 20.0);
        // Flanger, phaser: feedback, how much of the other side, and the level back to where it was.
        let comb = |most: f32| {
            let g = most * d.max(0.0).powf(1.2);
            let wet = (1.0 + g) * d * (2.0 - d);
            (g, wet, 1.0 / (1.0 + wet * wet / (1.0 - g * g)).sqrt())
        };
        let to = match kind {
            FxKind::Flanger => {
                let secs = (b.period.abs() / b.bpf) as f32 / sr;
                let through = self.sweep_jet(c, dc);
                self.jet.tick(through, p, secs, d, self.fresh);
                let l = self.sweep(swing, c, dc, side);
                // Fast ones go less deep, or they would wobble the pitch like a broken tape.
                let longest = D_MAX.min(0.0002 + 0.0075 * secs);
                let (g, wet, level) = comb(0.75);
                let at = |l: f32| (log_mix(D_MIN, longest, l) * sr).max(4.0);
                [at(l[0]), at(l[1]), g, wet, level, engage]
            }
            FxKind::Phaser => {
                let l = self.sweep(swing, c, dc, side);
                let (g, wet, level) = comb(0.7);
                let at = |l: f32| {
                    let t = Svf::g_for(log_mix(5000.0, 300.0, l), sr);
                    (t - 1.0) / (t + 1.0)
                };
                [at(l[0]), at(l[1]), g, wet, level, engage]
            }
            FxKind::Filter | FxKind::TripletFilter => {
                let l = self.sweep(swing, c, dc, 0.0);
                // DEPTH: how far it closes, and how it sings on the way.
                let top = (16000.0 * oct).min(16000.0);
                let floor = (log_mix(16000.0, 130.0, d.max(0.0).powf(0.6)) * oct).clamp(60.0, top);
                [Svf::g_for(log_mix(top, floor, l[0]), sr), 1.0 / (1.3 + 4.2 * d), engage, 0.0, 0.0, 0.0]
            }
            FxKind::Noise => {
                let l = self.sweep(riser, c, dc, 0.0)[0];
                let fc = log_mix(500.0, 11000.0, l) * oct.sqrt();
                self.n_lp.set(fc, 1.6, sr);
                self.n_hp.set((0.3 * fc).max(250.0), 0.7, sr);
                // The same power wherever the band lies, 14 dB quieter at the bottom of the way.
                let level = (sr / (2.0 * fc)).sqrt() * log_mix(0.2, 1.0, l);
                [level.min(4.0), 0.0, 0.0, 0.0, 0.0, 0.0]
            }
            FxKind::Mobius => {
                self.shepard(c, dc);
                [p; 6]
            }
            _ => [p; 6],
        };
        self.lines.aim(to, self.fresh);
    }

    /// The bass (left as it is) and the rest.
    #[inline(always)]
    fn split(&mut self, c: usize, x: f32) -> (f32, f32) {
        let s = self.x.tick(c, x);
        (self.x_lo.tick(c, s.low).low, self.x_hi.tick(c, s.high).high)
    }

    fn flanger(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            let [dl, dr, g, wet, level, engage] = self.lines.next();
            let m = on().1 * engage;
            let (l, r) = (self.split(0, x[0]), self.split(1, x[1]));
            let hi = [l.1, r.1];
            let (j, jet) = self.jet.frame(hi);
            if j >= 1.0 {
                // All through zero: the ordinary sweep rests (its line goes on, for the way back).
                self.line.write(hi[0], hi[1]);
                x[0] += (l.0 + jet[0] - x[0]) * m;
                x[1] += (r.0 + jet[1] - x[1]) * m;
                continue;
            }
            // (A line that has just started has the live signal in it: no gap, no step.)
            let tap = [self.line.tap_or(dl as f64, hi)[0], self.line.tap_or(dr as f64, hi)[1]];
            // Round and slightly dark in the loop, like a bucket brigade: the peaks ring without hissing.
            let back = [0, 1].map(|c| 2.0 * warm(0.5 * self.fb_lp.lp(c, tap[c])));
            self.line.write(hi[0] + g * back[0], hi[1] + g * back[1]);
            for (c, low) in [l.0, r.0].into_iter().enumerate() {
                let mut y = level * (hi[c] + wet * tap[c]);
                if j > 0.0 {
                    y += (jet[c] - y) * j;
                }
                x[c] += (low + y - x[c]) * m;
            }
        }
    }

    fn phaser(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            let v = self.lines.next();
            let [_, _, g, wet, level, engage] = v;
            let m = on().1 * engage;
            let (l, r) = (self.split(0, x[0]), self.split(1, x[1]));
            let hi = [l.1, r.1];
            // Both ends of the spectrum are in phase with the dry side: they don't go round again, only the middle rings.
            let mut y = [0, 1].map(|c| hi[c] + g * 2.0 * warm(0.5 * self.fb[c]));
            for z in &mut self.ap {
                for c in 0..2 {
                    let o = v[c] * y[c] + z[c];
                    z[c] = flush(y[c] - v[c] * o);
                    y[c] = o;
                }
            }
            for (c, low) in [l.0, r.0].into_iter().enumerate() {
                self.fb[c] = self.fb_hp.hp(c, self.fb_lp.lp(c, y[c]));
                x[c] += (low + level * (hi[c] + wet * y[c]) - x[c]) * m;
            }
        }
    }

    fn filter(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            let [g, k, engage, ..] = self.lines.next();
            let m = on().1 * engage;
            self.soft.set_g(g);
            for (c, x) in x.iter_mut().enumerate() {
                let v0 = self.soft.tick(c, *x).low;
                // The louder it sings the more it is damped: the edge is clear on quiet music and never screams.
                let k = k + 0.3 * self.band[c] * self.band[c];
                let a1 = 1.0 / (1.0 + g * (g + k));
                let v3 = v0 - self.s2[c];
                let v1 = a1 * (self.s1[c] + g * v3);
                let v2 = self.s2[c] + g * v1;
                self.s1[c] = flush(2.0 * v1 - self.s1[c]);
                self.s2[c] = flush(2.0 * v2 - self.s2[c]);
                self.band[c] = v1.clamp(-4.0, 4.0);
                *x += (v2 - *x) * m;
            }
        }
    }

    fn trans(&mut self, x: &mut [f32], b: Beat, beat: f64, mut on: impl FnMut() -> (f32, f32)) {
        let frames = (b.period / b.bpf) as f32; // a step
        let rise = (0.0025 * self.sr).min(0.05 * frames);
        let fall = (0.005 * self.sr).min(0.1 * frames);
        let slew = 1.0 / (0.0015 * self.sr);
        let c = beat / b.period;
        let at = (c - c.floor()) as f32 * frames;
        for (f, x) in x.chunks_exact_mut(2).enumerate() {
            let open = (0.1 + 0.8 * self.lines.next()[0]) * frames;
            let (d, m) = on();
            let t = (at + f as f32).rem_euclid(frames);
            // It starts to open just before the beat, so the kick on it comes through whole.
            let g = if t < open {
                1.0
            } else {
                (1.0 - (t - open) / fall).max(1.0 - (frames - t) / rise).max(0.0)
            };
            self.gate += (g - self.gate).clamp(-slew, slew);
            let shut = (1.0 - d) * (1.0 - d);
            let g = 1.0 - m * (1.0 - shut) * (1.0 - smoothstep(self.gate));
            x[0] *= g;
            x[1] *= g;
        }
    }

    fn noise(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            let level = self.lines.next()[0];
            let (d, m) = on();
            let g = 0.3 * d * d.max(0.0).sqrt() * level * m;
            for (c, x) in x.iter_mut().enumerate() {
                let v = self.n_lp.tick(c, self.rng.next()).low;
                *x += g * self.n_hp.tick(c, v).high;
            }
        }
    }

    /// Where the voices are: they climb (or fall) an octave a cycle, quiet at both ends of their way.
    fn shepard(&mut self, c: f64, dc: f64) {
        let n = VOICES as f64;
        if self.fresh {
            self.place = c.rem_euclid(n);
        }
        // On the grid; after a new beat value it drifts there, at most a third of an octave a second.
        let err = c - self.place;
        let err = err - err.round();
        let most = 0.33 * TICK as f64 / self.sr as f64;
        self.place = (self.place + dc + (err * 0.01).clamp(-most, most)).rem_euclid(n);
        for v in 0..VOICES {
            let p = (v as f64 + self.place).rem_euclid(n) as f32;
            let x = (p - 3.9) / 1.4;
            let amp = (-0.5 * x * x).exp() * smoothstep(p.min(VOICES as f32 - p).min(1.0));
            if self.fresh {
                self.amp[v] = amp;
            }
            self.amp_step[v] = (amp - self.amp[v]) / TICK as f32;
            self.hz[v] = LOWEST * 2f32.powf(p) / self.sr;
        }
    }

    fn mobius(&mut self, x: &mut [f32], mut on: impl FnMut() -> (f32, f32)) {
        for x in x.chunks_exact_mut(2) {
            // EDGE: from sines to a buzz.
            let edge = self.lines.next()[0].clamp(0.0, 1.0);
            let (d, m) = on();
            let mut y = [0f32; 2];
            for v in 0..VOICES {
                let hz = self.hz[v];
                self.amp[v] += self.amp_step[v];
                let mut o = self.osc[v] + hz;
                o -= (o >= 0.5) as u8 as f32;
                self.osc[v] = o;
                let s = 8.0 * o * (1.0 - 2.0 * o.abs());
                let s = s * (0.775 + 0.225 * s.abs());
                // Pushed until it is nearly square. Only odd harmonics: even ones would be the next voices' own notes,
                // now adding, now cancelling. The top voices stay plain: what they would add folds back.
                let e = edge * edge * (1.0 - 12.0 * hz).max(0.0);
                let y0 = self.amp[v] * warm((1.0 + 5.0 * e) * s) * (1.28 - 0.5 * e);
                // Neighbours lean to opposite sides: wide, and nothing lost in mono.
                let lean = if v % 2 == 0 { 0.3 } else { -0.3 };
                y[0] += y0 * (1.0 + lean);
                y[1] += y0 * (1.0 - lean);
            }
            let g = 0.15 * d * d.max(0.0).sqrt() * m;
            x[0] += g * y[0];
            x[1] += g * y[1];
        }
    }
}

/// Colour FX Sweep and Noise. `set` every 16 frames, `sweep` / `noise` every frame; `a` = the knob, −1..1.
pub struct Hue {
    sr: f32,
    f1: Svf,
    f2: Svf,
    k: f32,
    gain: f32,
    left: bool,
    side: bool,
    rng: Rng,
}

impl Hue {
    pub fn new(sr: f32, seed: u32) -> Hue {
        Hue { sr, f1: Svf::new(1000.0, 1.0, sr), f2: Svf::new(1000.0, 1.0, sr), k: 1.0, gain: 1.0, left: false, side: false, rng: Rng::new(seed) }
    }
    pub fn reset(&mut self) {
        self.f1.reset();
        self.f2.reset();
        self.side = false;
    }
    /// Across the centre: the filters change what they are, while the effect is faded out.
    fn turn(&mut self, a: f32) {
        if a != 0.0 {
            let left = a < 0.0;
            if self.side && left != self.left {
                self.f1.reset();
                self.f2.reset();
            }
            (self.left, self.side) = (left, true);
        }
    }

    /// Left: a hole that widens (two notches moving apart). Right: a band that narrows (a high-pass and a low-pass closing
    /// in). `param`: where.
    pub fn set_sweep(&mut self, a: f32, param: f32) {
        self.turn(a);
        let (x, fc) = (a.abs(), log_mix(200.0, 8000.0, param));
        if self.left {
            let q = log_mix(8.0, 0.45, x.sqrt());
            let apart = 2f32.powf(0.5 * x * x);
            self.k = 1.0 / q;
            self.f1.set(fc / apart, q, self.sr);
            self.f2.set(fc * apart, q, self.sr);
        } else {
            let open = (1.0 - x).powf(1.5);
            let q = 0.7 + 0.5 * x * x;
            self.f1.set(log_mix(fc / 1.1, 20.0, open), q, self.sr);
            self.f2.set(log_mix(fc * 1.1, 20000.0, open), q, self.sr);
            self.gain = 1.0 + 0.4 * x * x; // (what is left stays present)
        }
    }
    #[inline]
    pub fn sweep(&mut self, c: usize, x: f32) -> f32 {
        if self.left {
            let y = x - self.k * self.f1.tick(c, x).band;
            y - self.k * self.f2.tick(c, y).band
        } else {
            let y = self.f1.tick(c, x).high;
            self.gain * self.f2.tick(c, y).low
        }
    }

    /// White noise, left through a low-pass that closes, right through a high-pass that climbs; it stays present all the way.
    pub fn set_noise(&mut self, a: f32) {
        self.turn(a);
        let x = a.abs();
        let q = 0.75 + 1.4 * x;
        let half = 0.5 * self.sr;
        // (Counted against 24 kHz, so it is as loud at any sample rate.)
        let share = if self.left {
            let fc = log_mix(18000.0, 220.0, x);
            self.f1.set(fc, q, self.sr);
            self.f2.set(120.0, 0.7, self.sr);
            1.3 * fc
        } else {
            let fc = log_mix(20.0, 9000.0, x);
            self.f1.set(fc, q, self.sr);
            half * (1.0 + x) // (that high it is shrill: less of it)
        };
        self.gain = (half / share).sqrt().min(5.0);
    }
    #[inline]
    pub fn noise(&mut self, c: usize) -> f32 {
        let n = self.rng.next();
        let v = if self.left {
            let v = self.f1.tick(c, n).low;
            self.f2.tick(c, v).high // (nothing under the kick)
        } else {
            self.f1.tick(c, n).high
        };
        self.gain * v
    }
}
