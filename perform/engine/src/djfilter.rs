//! [r37] The DJ filter: one knob, left low-pass, right high-pass, centre off. The deck's FILTER knob and the
//! Colour FX Filter are both this.
//!
//! - Two state-variable stages (24 dB/octave), the second one resonant. The louder what passes the resonance, the more
//!   it is damped (the way the diodes in an analogue filter do it), so a high resonance sings and doesn't shriek.
//!   The damping follows the resonance's level over about a millisecond: in the bass that is fast enough to bend
//!   the wave itself (a little third harmonic: warm), higher up it only turns the peak down, so it makes no
//!   harmonics that could fold back (no oversampling needed). A filter's passband keeps its full level at any
//!   resonance (a state-variable filter, not a ladder, which thins the bass as the resonance comes up).
//! - The resonance comes in over the first part of the knob's travel: just off the centre the filter is plain
//!   (nothing rings at 18 kHz, and no bump below 40 Hz for the amplifiers to waste power on).
//! - WIDTH closes in from the other side (low-pass plus high-pass: a band around the cutoff), with the level made up.
//! - DRIVE warms what goes in, at about the same loudness (`Soft`, anti-aliased).
//! - What is left comes up a little as the rest is swept away (the mids stay loud, as in the Syndicate Filter).
//! - In the centre the sound is untouched, bit for bit.
//!
//! What it follows: the one-knob filter with width and a "clean non-linear" resonance of Cytomic's Syndicate
//! Filter (https://cytomic.com/collab-with-deadmau5-syndicate-filter/), the state-variable form of A. Simper,
//! "Linear trapezoidal integrated SVF" (https://cytomic.com/files/dsp/SvfLinearTrapOptimised2.pdf), and for the
//! drive, antiderivative anti-aliasing (Parker, Zavalishin, Le Bivic, "Reducing the aliasing of nonlinear
//! waveshaping using continuous-time convolution", DAFx-16).

use crate::dsp::{high_pass_hz, low_pass_hz, Smooth, Svf, Svf2, EQ_BLOCK, FILTER_DEAD};
use crate::simd::V4;

/// The three settings every filter knob shares (as the mixer's one PARAMETER knob does), each 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub resonance: f64,
    /// 1 = open: a plain low- or high-pass.
    pub width: f64,
    pub drive: f64,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { resonance: 0.4, width: 1.0, drive: 0.0 }
    }
}

/// A named sound of the filter, under the three knobs (which stay as they are set). What differs inside: how high
/// the resonance can go and how hard it is held back by its own level, how sharp the knee is (the first stage's
/// cutoff set off from the second's), warmth going in, and bite after the resonance.
/// - **Classic**: the filter as it was made.
/// - **Smooth**: a soft knee (about 18 dB/octave) and hardly a peak: it closes like a curtain, nothing sings.
/// - **Warm**: 12 dB/octave, a modest resonance that is held back as it gets loud, and a little drive going in: the
///   gentle filter of an analogue DJ mixer (a hypothesis to hear: the Xone's slope is not published). More of the
///   music stays through the sweep.
/// - **Acid**: a high, free resonance that is then driven (the squelch of a TB-303's filter into its amplifier),
///   so it gets vowels and growl in place of a whistle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Character {
    Smooth,
    #[default]
    Classic,
    Warm,
    Acid,
}

impl Character {
    /// [units] In the order a knob or button row shows them.
    pub const ALL: [Character; 4] = [Character::Smooth, Character::Classic, Character::Warm, Character::Acid];
}

/// What a character is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Voice {
    /// Q of the second stage at resonance 0 and 1.
    q: [f32; 2],
    damp: f32,
    /// Octaves the first stage's cutoff stands outside the second's.
    knee: f32,
    /// Drive added to the knob's.
    heat: f32,
    /// Drive after the resonance.
    bite: f32,
    level: f32,
    /// How much of the level given back through the sweep it gets (a gentle slope loses less).
    body: f32,
}

impl Voice {
    const N: usize = 8;
    fn of(c: Character) -> Voice {
        match c {
            Character::Classic => Voice { q: [Q2.0, Q2.1], damp: DAMP, knee: 0.0, heat: 0.0, bite: 0.0, level: 1.0, body: 1.0 },
            Character::Smooth => Voice { q: [0.62, 2.2], damp: 1.0, knee: 1.5, heat: 0.0, bite: 0.0, level: 1.02, body: 1.1 },
            // (Three octaves out, the first stage is out of the way: 12 dB/octave where it is heard.)
            Character::Warm => Voice { q: [0.8, 5.0], damp: 1.6, knee: 3.0, heat: 0.3, bite: 0.0, level: 1.0, body: 0.6 },
            Character::Acid => Voice { q: [2.0, 22.0], damp: 0.15, knee: 0.0, heat: 0.0, bite: 0.4, level: 0.82, body: 1.0 },
        }
    }
    fn array(self) -> [f32; Self::N] {
        [self.q[0], self.q[1], self.damp, self.knee, self.heat, self.bite, self.level, self.body]
    }
    fn from(a: [f32; Self::N]) -> Voice {
        Voice { q: [a[0], a[1]], damp: a[2], knee: a[3], heat: a[4], bite: a[5], level: a[6], body: a[7] }
    }
}

/// tanh waveshaper with first-order antiderivative anti-aliasing, stereo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drive {
    u: [f64; 2],
    f: [f64; 2],
}

impl Drive {
    pub fn reset(&mut self) {
        *self = Drive::default();
    }
    /// `x` driven by `g` (≥ 1), turned down again by about what the drive adds.
    #[inline]
    pub fn tick(&mut self, c: usize, x: f32, g: f32) -> f32 {
        let u = (x * g) as f64;
        // ∫ tanh = ln cosh u = |u| + ln(1 + e^(−2|u|)) − ln 2
        let f = u.abs() + (-2.0 * u.abs()).exp().ln_1p() - std::f64::consts::LN_2;
        let du = u - self.u[c];
        let y = if du.abs() > 1e-4 { (f - self.f[c]) / du } else { (0.5 * (u + self.u[c])).tanh() };
        (self.u[c], self.f[c]) = (u, f);
        y as f32
    }
    /// The level to give back after `tick` at drive `g`.
    pub fn makeup(g: f32) -> f32 {
        g.max(1.0).powf(-0.75)
    }
}

/// The filter's drive: x/√(1+x²), a softer knee than tanh (it goes on rounding where tanh is already flat), with
/// first-order antiderivative anti-aliasing. The antiderivative is √(1+x²), and (F₁−F₀)/(x₁−x₀) = (x₁+x₀)/(F₁+F₀):
/// no logarithm, and nothing to go wrong when two samples are alike. What that averaging takes off the top
/// (−8 dB at 18 kHz) is put back by `LIFT`.
#[derive(Clone, Copy, Debug)]
pub struct Soft {
    u: [f32; 2],
    f: [f32; 2],
    y: [f32; 2],
}

impl Default for Soft {
    fn default() -> Self {
        Soft { u: [0.0; 2], f: [1.0; 2], y: [0.0; 2] }
    }
}

impl Soft {
    const LIFT: f32 = 0.6;
    /// The level the drive is matched at (about what a loud track's body sits at).
    const REF: f32 = 0.4;
    pub fn reset(&mut self) {
        *self = Soft::default();
    }
    /// `u` (the sound times the drive), shaped.
    #[inline]
    pub fn tick(&mut self, c: usize, u: f32) -> f32 {
        let u = u.clamp(-64.0, 64.0);
        let f = (1.0 + u * u).sqrt();
        let w = (u + self.u[c]) / (f + self.f[c]);
        (self.u[c], self.f[c]) = (u, f);
        self.y[c] = (1.0 + Self::LIFT) * w - Self::LIFT * self.y[c];
        self.y[c]
    }
    /// The level to give back at drive `g`: what sits at `REF` stays as loud; quieter comes up, peaks come down.
    #[inline]
    pub fn makeup(g: f32) -> f32 {
        Self::makeup_at(g, Self::REF)
    }
    /// The same for sound that sits at `at`.
    #[inline]
    pub fn makeup_at(g: f32, at: f32) -> f32 {
        (1.0 + g * g * at * at).sqrt() / (g * (1.0 + at * at).sqrt())
    }
    /// Shaped, without the lift (at twice the sample rate the averaging takes next to nothing off the top).
    #[inline]
    pub fn plain(&mut self, c: usize, u: f32) -> f32 {
        let u = u.clamp(-64.0, 64.0);
        let f = (1.0 + u * u).sqrt();
        let w = (u + self.u[c]) / (f + self.f[c]);
        (self.u[c], self.f[c]) = (u, f);
        w
    }
}

/// One branch of a polyphase half-band filter: two all-pass sections `y[n] = a·(x[n] − y[n−1]) + x[n−1]`. Two
/// branches make the 2× up- and downsampler around the drive (the all-pass half-band of Valenzuela & Constantinides,
/// "Digital signal processing schemes for efficient interpolation and decimation", IEE Proc. 1983; these four
/// coefficients: about 70 dB down from 0.6 of the sample rate). No latency to line up: it only turns the phase.
#[derive(Clone, Copy, Debug, Default)]
struct Branch {
    x: [f32; 2],
    y: [f32; 2],
}

impl Branch {
    const A: [f32; 2] = [0.079_866_426, 0.545_353_65];
    const B: [f32; 2] = [0.283_829_35, 0.834_411_9];
    #[inline]
    fn tick(&mut self, k: [f32; 2], mut v: f32) -> f32 {
        for i in 0..2 {
            let y = k[i] * (v - self.y[i]) + self.x[i];
            self.x[i] = v;
            self.y[i] = if y.abs() < 1e-20 { 0.0 } else { y };
            v = y;
        }
        v
    }
}

/// The drive at twice the sample rate, one channel: up, shaped, down.
#[derive(Clone, Copy, Debug, Default)]
struct Twice {
    up: [Branch; 2],
    down: [Branch; 2],
    held: f32,
}

impl Twice {
    /// Blend dry and driven signals inside the 2× oversampled domain (between `up` and `down`
    /// all-pass half-band filters) so both share identical phase and delay with zero comb notch.
    #[inline]
    fn tick(&mut self, soft: &mut Soft, c: usize, x: f32, g: f32, lvl: f32, mix: f32) -> f32 {
        let (a, b) = (self.up[0].tick(Branch::A, x), self.up[1].tick(Branch::B, x));
        let sa = soft.plain(c, a * g) * lvl;
        let sb = soft.plain(c, b * g) * lvl;
        let a = a + (sa - a) * mix;
        let b = b + (sb - b) * mix;
        let y = 0.5 * (self.down[0].tick(Branch::A, a) + self.held);
        self.held = self.down[1].tick(Branch::B, b);
        y
    }
}

/// How much the resonance is damped by its own level, and how fast that level is followed.
const DAMP: f32 = 0.5;
const DAMP_MS: f32 = 1.0;
/// The most drive: 1 + this (12 dB).
const DRIVE: f32 = 3.0;
/// The drive is matched in loudness at the level the music has (followed over this long), counted this much over
/// its RMS (what a soft knee does to music follows its peaks more than its average).
const DRIVE_FOLLOW_S: f32 = 0.3;
const DRIVE_OVER: f32 = 1.6;
/// Never louder than the dry sound by more than this (as BS.1770 weighs it), followed over `LOUD_S`.
const LOUDER: f32 = 1.06;
const LOUD_S: f32 = 0.15;
/// Octaves of travel from the knob's centre over which the resonance comes in: low-pass (from 18 kHz), high-pass
/// (from 20 Hz: there by 50 Hz, so the kick gets its bump as the bass goes).
const RES_IN: (f32, f32) = (1.5, 1.3);
/// The level given back through the sweep: at most this many dB, from this cutoff on, all of it so many octaves further.
const BODY_LP: (f32, f32, f32) = (3.0, 2000.0, 4.5);
const BODY_HP: (f32, f32, f32) = (5.0, 90.0, 4.5);
/// Q of the first stage; of the second at resonance 0 and 1.
const Q1: f32 = 0.54;
const Q2: (f32, f32) = (0.95, 12.0);

pub struct DjFilter {
    sr: f32,
    knob: f64,
    shape: Shape,
    lp: [Svf; 2],
    hp: [Svf; 2],
    /// WIDTH: what closes in on the low-pass from below, on the high-pass from above.
    skirt: [Svf; 2],
    wet: [Smooth; 2],
    /// Smooth sub-bass fade to kill in the final ~4% of CCW low-pass travel.
    lp_kill: Smooth,
    fc: [f32; 2],
    /// tan(π·fc/sr) at the start and end of the block: low-pass, high-pass.
    g: [[f32; 2]; 2],
    /// [perf] The knob position the cutoffs have fully reached.
    rest: Option<f64>,
    res: Smooth,
    narrow: Smooth,
    drive: Smooth,
    dist: Soft,
    /// The resonance's level, as its damping follows it (four lanes, as `Svf2`), and how fast.
    env: [f32; 4],
    env_k: f32,
    /// Where the last block left the resonance's damping and the level that goes with it.
    last: Option<(f32, f32)>,
    /// The character: where it is (it glides) and where it is going.
    voice: Voice,
    voice_to: Voice,
    /// tan(π·fc/sr) of the first stage (as `g`; other than `g` only with a knee).
    g1: [[f32; 2]; 2],
    bite: Soft,
    twice: [Twice; 2],
    /// The music's level going into the drive (mean square), and the make-up the last block ended on.
    drive_ms: f32,
    drive_lvl: Option<f32>,
    /// Loudness of what goes in and of what the filter leaves (before its make-up): mean squares after a +4 dB high
    /// shelf and with the rumble under 50 Hz left out, and those filters' states (in left, right; out left, right).
    loud: [f32; 2],
    shelf: [f32; 4],
    shelf_k: f32,
    rumble: [f32; 4],
    rumble_k: f32,
}

impl DjFilter {
    pub fn new(sr: f32) -> DjFilter {
        let s = Shape::default();
        let pair = |fc| [Svf::new(fc, Q1, sr), Svf::new(fc, 1.0, sr)];
        DjFilter {
            sr,
            knob: 0.5,
            shape: s,
            lp: pair(18000.0),
            hp: pair(20.0),
            skirt: [Svf::new(20.0, 0.71, sr), Svf::new(18000.0, 0.71, sr)],
            wet: [Smooth::new(0.0, sr, 10.0); 2],
            lp_kill: Smooth::new(1.0, sr, 10.0),
            fc: [18000.0, 20.0],
            g: [[Svf::g_for(18000.0, sr); 2], [Svf::g_for(20.0, sr); 2]],
            rest: None,
            res: Smooth::new(s.resonance as f32, sr, 15.0),
            narrow: Smooth::new(0.0, sr, 15.0),
            drive: Smooth::new(0.0, sr, 15.0),
            dist: Soft::default(),
            env: [0.0; 4],
            env_k: 1.0 - (-1.0 / (DAMP_MS * 0.001 * sr)).exp(),
            last: None,
            voice: Voice::of(Character::Classic),
            voice_to: Voice::of(Character::Classic),
            g1: [[Svf::g_for(18000.0, sr); 2], [Svf::g_for(20.0, sr); 2]],
            bite: Soft::default(),
            twice: [Twice::default(); 2],
            drive_ms: 0.0,
            drive_lvl: None,
            loud: [0.0; 2],
            shelf: [0.0; 4],
            shelf_k: 1.0 - (-2.0 * std::f32::consts::PI * 1500.0 / sr).exp(),
            rumble: [0.0; 4],
            rumble_k: 1.0 - (-2.0 * std::f32::consts::PI * 50.0 / sr).exp(),
        }
    }
    pub fn set_character(&mut self, c: Character) {
        self.voice_to = Voice::of(c);
    }
    pub fn reset(&mut self) {
        self.lp.iter_mut().chain(&mut self.hp).chain(&mut self.skirt).for_each(|f| f.reset());
        self.dist.reset();
        self.bite.reset();
        self.twice = [Twice::default(); 2];
        (self.drive_ms, self.drive_lvl) = (0.0, None);
        (self.loud, self.shelf, self.rumble) = ([0.0; 2], [0.0; 4], [0.0; 4]);
        self.env = [0.0; 4];
    }
    /// Not in use: the knob is where it was sent, the filters are empty.
    pub fn settle(&mut self) {
        self.reset();
        self.wet.iter_mut().for_each(|w| w.value = w.target);
        self.lp_kill.value = self.lp_kill.target;
    }
    pub fn set_knob(&mut self, v: f64) {
        self.knob = v.clamp(0.0, 1.0);
        let d = self.knob - 0.5;
        self.wet[0].set((d < -FILTER_DEAD) as u8 as f32);
        self.wet[1].set((d > FILTER_DEAD) as u8 as f32);
        let a_lp = ((-d - FILTER_DEAD) / (0.5 - FILTER_DEAD)).clamp(0.0, 1.0) as f32;
        let kill = if a_lp > 0.96 { 1.0 - crate::fx::kit::smoothstep((a_lp - 0.96) / 0.04) } else { 1.0 };
        self.lp_kill.set(kill);
    }
    pub fn set_shape(&mut self, s: Shape) {
        self.shape = s;
        self.res.set(s.resonance.clamp(0.0, 1.0) as f32);
        self.narrow.set(1.0 - s.width.clamp(0.0, 1.0) as f32);
        self.drive.set(s.drive.clamp(0.0, 1.0) as f32);
    }
    /// Off and settled: the sound goes through untouched.
    pub fn idle(&self) -> bool {
        self.wet.iter().all(|w| w.value == 0.0 && w.target == 0.0)
    }

    /// One control block (interleaved stereo, at most `EQ_BLOCK` frames). It also runs while off, so that its
    /// filters are warm when the knob moves.
    pub fn process(&mut self, x: &mut [f32]) {
        let m = x.len() / 2;
        debug_assert!(m <= EQ_BLOCK);
        // The character glides over (30 ms), then sits exactly on what it is.
        let was = self.voice;
        if self.voice != self.voice_to {
            let k = 1.0 - (-(m as f32) / (0.03 * self.sr)).exp();
            let (mut v, to) = (self.voice.array(), self.voice_to.array());
            let mut far = 0f32;
            for (v, to) in v.iter_mut().zip(to) {
                *v += (to - *v) * k;
                far = far.max((to - *v).abs());
            }
            self.voice = if far < 1e-3 { self.voice_to } else { Voice::from(v) };
            self.rest = None;
        }
        let voice = self.voice;
        self.glide(m);
        let off = self.idle();
        let sweeping = self.g.iter().chain(&self.g1).any(|g| g[0] != g[1]);
        // [uifix] Silence through filters at rest is silence: skip the work.
        if !sweeping
            && self.wet.iter().all(|w| w.settled())
            && self.lp_kill.settled()
            && x.iter().all(|&v| v == 0.0)
            && self.lp.iter_mut().chain(&mut self.hp).chain(&mut self.skirt).all(|f| f.settle_quiet())
        {
            return;
        }
        // The settings glide too, one step a block (between the steps they are drawn straight).
        let step = |s: &mut Smooth| {
            let was = s.value;
            (0..m).for_each(|_| {
                s.next();
            });
            (was, s.value - was)
        };
        let (res, narrow, drive) = (step(&mut self.res), step(&mut self.narrow), step(&mut self.drive));
        // The resonance comes in with the knob's travel (by where the cutoff is now, so it glides with it).
        let near = |oct: f32, span: f32| crate::fx::kit::smoothstep((oct / span).clamp(0.0, 1.0));
        let come = near((18000.0 / self.fc[0]).log2(), RES_IN.0).max(near((self.fc[1] / 20.0).log2(), RES_IN.1));
        let r = (res.0 + res.1) * come;
        // (A high resonance is turned down a little, so the sweep doesn't jump out.)
        let now = (1.0 / (voice.q[0] * (voice.q[1] / voice.q[0]).powf(r)), voice.level / (1.0 + 0.3 * (r - 0.4).max(0.0)));
        // Loudness through the sweep: what is left comes up as the rest goes, so it doesn't get thin and small.
        // Taper makeup smoothly back to 0 dB near the sub-bass (<120 Hz) and top (>5 kHz) extremes so full sweeps clear cleanly.
        let lp_taper = crate::fx::kit::smoothstep(((self.fc[0] / 35.0).log2() / (120.0f32 / 35.0).log2()).clamp(0.0, 1.0));
        let hp_taper = crate::fx::kit::smoothstep(((crate::dsp::HP_MAX_HZ / self.fc[1]).log2() / (crate::dsp::HP_MAX_HZ / 5000.0).log2()).clamp(0.0, 1.0));
        let up = BODY_LP.0 * near((BODY_LP.1 / self.fc[0]).log2(), BODY_LP.2) * lp_taper
            + BODY_HP.0 * near((self.fc[1] / BODY_HP.1).log2(), BODY_HP.2) * hp_taper;
        let mut now = (now.0, now.1 * 10f32.powf(up * voice.body / 20.0));
        // Never louder than the dry sound, whatever the music is (a resonance on its bass, a make-up on its treble).
        if off {
            (self.loud, self.shelf, self.rumble) = ([0.0; 2], [0.0; 4], [0.0; 4]);
        } else if self.loud[1] > 1e-9 {
            now.1 = now.1.min(LOUDER * (self.loud[0] / self.loud[1]).sqrt());
        }
        let ((k0, lvl0), (k1, lvl1)) = (self.last.unwrap_or(now), now);
        self.last = Some(now);
        let mut wet = [[0f32; 2]; EQ_BLOCK];
        for w in &mut wet[..m] {
            *w = [self.wet[0].next(), self.wet[1].next()];
        }
        if !off && (drive.0 > 0.0 || drive.1 != 0.0 || voice.heat > 0.0 || was.heat > 0.0) {
            let follow = 1.0 - (-1.0 / (DRIVE_FOLLOW_S * self.sr)).exp();
            if self.drive_ms == 0.0 {
                self.drive_ms = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
            }
            let at = |ms: f32| (DRIVE_OVER * ms.sqrt()).clamp(0.03, 1.0);
            let end = |d: f32| (d + voice.heat).min(1.0);
            let lvl1 = Soft::makeup_at(1.0 + DRIVE * end(drive.0 + drive.1), at(self.drive_ms));
            let lvl0 = self.drive_lvl.unwrap_or(lvl1);
            for (f, fr) in x.chunks_exact_mut(2).enumerate() {
                let t = f as f32 / m as f32;
                let d = (drive.0 + drive.1 * t + was.heat + (voice.heat - was.heat) * t).min(1.0);
                let g = 1.0 + DRIVE * d;
                let mix = (d * 20.0).min(1.0) * (wet[f][0] + wet[f][1]).min(1.0);
                let lvl = lvl0 + (lvl1 - lvl0) * t;
                self.drive_ms += (0.5 * (fr[0] * fr[0] + fr[1] * fr[1]) - self.drive_ms) * follow;
                for c in 0..2 {
                    fr[c] = self.twice[c].tick(&mut self.dist, c, fr[c], g, lvl, mix);
                }
            }
            self.drive_lvl = Some(Soft::makeup_at(1.0 + DRIVE * end(drive.0 + drive.1), at(self.drive_ms)));
        } else {
            self.twice = [Twice::default(); 2];
            (self.drive_ms, self.drive_lvl) = (0.0, None);
        }
        let mut s1 = Svf2::load(&self.lp[0], &self.hp[0]);
        let mut s2 = Svf2::load(&self.lp[1], &self.hp[1]);
        let four = |a: f32, b: f32| V4::new([a, a, b, b]);
        let (g0, g1) = (four(self.g[0][0], self.g[1][0]), four(self.g[0][1], self.g[1][1]));
        let (h0, h1) = (four(self.g1[0][0], self.g1[1][0]), four(self.g1[0][1], self.g1[1][1]));
        s1.set_g(h1);
        s2.k = V4::splat(k1);
        s2.set_g(g1);
        let (mut env, env_k, damp0, damp1) = (V4::new(self.env), V4::splat(self.env_k), V4::splat(was.damp), V4::splat(voice.damp - was.damp));
        if off {
            env = V4::splat(0.0);
        }
        let mut loud = [0f32; 2];
        for (f, fr) in x.chunks_exact_mut(2).enumerate() {
            let t = (f + 1) as f32 / m as f32;
            let mut g = g1;
            if sweeping {
                g = g0 + (g1 - g0) * V4::splat(t);
                s1.set_g(h0 + (h1 - h0) * V4::splat(t));
            }
            if off {
                if sweeping {
                    s2.set_g(g);
                }
            } else {
                // The resonance, damped by how loud it is.
                env = env + (s2.band * s2.band - env) * env_k;
                s2.k = V4::splat(k0 + (k1 - k0) * t) + env * (damp0 + damp1 * V4::splat(t));
                s2.set_g(g);
            }
            let v = V4::pair([fr[0], fr[1]]);
            let dry = [fr[0], fr[1]];
            let (low, band) = s1.tick(v);
            let first = low.lo_hi(s1.high(v, low, band));
            let (low, band) = s2.tick(first);
            s2.band = band;
            let [wl, wh] = wet[f];
            let lk = self.lp_kill.next();
            if wl != 0.0 || wh != 0.0 {
                let high = s2.high(first, low, band);
                let lvl = lvl0 + (lvl1 - lvl0) * t;
                let left = low * V4::splat(wl * lk) + high.hi_hi(high) * V4::splat(wh);
                let y = v * V4::splat(1.0 - wl - wh) + left * V4::splat(lvl);
                fr.copy_from_slice(&y.low2());
                // How loud what went in is, and what is left of it.
                let left = left.low2();
                for (i, v) in [dry[0], dry[1], left[0], left[1]].into_iter().enumerate() {
                    self.shelf[i] += self.shelf_k * (v - self.shelf[i]);
                    let w = v + 0.585 * (v - self.shelf[i]);
                    self.rumble[i] += self.rumble_k * (w - self.rumble[i]);
                    let w = w - self.rumble[i];
                    loud[i / 2] += w * w;
                }
            }
        }
        self.env = env.flush().array();
        if !off {
            let k = 1.0 - (-(m as f32) / (LOUD_S * self.sr)).exp();
            for i in 0..2 {
                let now = loud[i] / (2 * m) as f32;
                self.loud[i] = if self.loud[i] == 0.0 { now } else { self.loud[i] + (now - self.loud[i]) * k };
            }
            self.shelf.iter_mut().chain(&mut self.rumble).for_each(|z| *z = if z.abs() < 1e-20 { 0.0 } else { *z });
        }
        let (a, b) = (s1.state(), s2.state());
        (self.lp[0].ic1, self.lp[0].ic2) = a[0];
        (self.hp[0].ic1, self.hp[0].ic2) = a[1];
        (self.lp[1].ic1, self.lp[1].ic2) = b[0];
        (self.hp[1].ic1, self.hp[1].ic2) = b[1];
        let poisoned = self.env.iter().any(|z| !z.is_finite())
            || self.lp.iter().chain(&self.hp).any(|f| !f.ic1.iter().chain(&f.ic2).all(|z| z.is_finite()));
        if poisoned {
            self.settle();
        }
        // Bite: what the resonance made is driven (the peak rounds off into harmonics and never gets past the drive).
        if !off && (voice.bite > 0.0 || was.bite > 0.0) {
            for (f, (fr, w)) in x.chunks_exact_mut(2).zip(&wet).enumerate() {
                let bite = was.bite + (voice.bite - was.bite) * f as f32 / m as f32;
                let g = 1.0 + 3.0 * bite;
                let lvl = Soft::makeup(g);
                let mix = (bite * 6.0).min(1.0) * (w[0] + w[1]).min(1.0);
                for c in 0..2 {
                    fr[c] += (self.bite.tick(c, fr[c] * g) * lvl - fr[c]) * mix;
                }
            }
        }
        if !off && (narrow.0 > 0.0 || narrow.1 != 0.0) {
            self.narrow_in(x, &wet, narrow);
        } else {
            self.skirt.iter_mut().for_each(|s| s.reset());
        }
    }

    /// WIDTH: from open (seven octaves away) to a third of an octave from the cutoff, up to 6 dB made up.
    fn narrow_in(&mut self, x: &mut [f32], wet: &[[f32; 2]; EQ_BLOCK], narrow: (f32, f32)) {
        let m = x.len() / 2;
        let w = 1.0 - (narrow.0 + narrow.1);
        let ratio = 2f32.powf(0.3 + 6.7 * w * w);
        self.skirt[0].set(self.fc[0] / ratio, 0.71, self.sr);
        self.skirt[1].set(self.fc[1] * ratio, 0.71, self.sr);
        for (f, fr) in x.chunks_exact_mut(2).enumerate() {
            let n = narrow.0 + narrow.1 * f as f32 / m as f32;
            let on = crate::fx::kit::smoothstep((n * 8.0).min(1.0));
            let [wl, wh] = wet[f];
            let lvl = 1.0 + n * (wl + wh).min(1.0);
            for c in 0..2 {
                let y = fr[c];
                let y = y + (self.skirt[0].tick(c, y).high - y) * on * wl;
                let y = y + (self.skirt[1].tick(c, y).low - y) * on * wh;
                fr[c] = y * lvl;
            }
        }
    }

    /// The cutoffs glide to where the knob is (~12 ms, by pitch, not by hertz).
    fn glide(&mut self, m: usize) {
        if self.rest == Some(self.knob) {
            return;
        }
        let knee = 2f32.powf(self.voice.knee);
        let d = self.knob - 0.5;
        let a = ((d.abs() - FILTER_DEAD) / (0.5 - FILTER_DEAD)).max(0.0) as f32;
        let to = if d < 0.0 { [low_pass_hz(a), 20.0] } else { [18000.0, high_pass_hz(a)] };
        let k = 1.0 - (-(m as f32) / (0.012 * self.sr)).exp();
        let was = self.fc;
        for i in 0..2 {
            self.fc[i] = (self.fc[i].ln() + (to[i].ln() - self.fc[i].ln()) * k).exp();
            self.g[i] = [self.g[i][1], Svf::g_for(self.fc[i], self.sr)];
            // (The low-pass' first stage above its cutoff, the high-pass' below.)
            let fc1 = if i == 0 { (self.fc[0] * knee).min(0.45 * self.sr) } else { self.fc[1] / knee };
            self.g1[i] = [self.g1[i][1], if knee == 1.0 { self.g[i][1] } else { Svf::g_for(fc1, self.sr) }];
        }
        let still = was == self.fc && self.g.iter().chain(&self.g1).all(|g| g[0] == g[1]);
        self.rest = still.then_some(self.knob);
    }
}
