//! [fx] Colour FX (Pioneer SOUND COLOR FX): one knob per channel, centre = off, left and right
//! give two flavours of the effect. Post EQ, pre fader. The type is global (`ColourKind`), the
//! knob per deck. Space and Dub Echo tails ring out after the knob comes back to the centre.
//!
//! Space and Dub Echo leave the fader behind: the mixer runs a second one per channel (`Core::colour_out`), on the sound
//! *after* the channel fader and crossfader. What goes in follows the fader, the tail doesn't. The one before the fader is
//! what the headphone cue and the channel meter get, as ever.

use super::crush::Crush;
use super::delays::{Ctl, Delays, Voice};
use super::kit::{flush, smoothstep, OnePole, Ramp, Ring, Shifter, REV_RUN};
use super::modulation::Hue;
use super::reverb::Reverb;
use super::smash::Smash;
use super::{Clock, ColourKind};
use crate::djfilter::{DjFilter, Shape};
use crate::dsp::{Smooth, EQ_BLOCK};

/// Knob dead zone around the centre (0..0.5 scale).
pub const DEAD: f64 = 0.02;

/// Frames Smash runs unheard after the knob leaves the centre or changes side (its drive ramps to the music).
const SMASH_SETTLE: u32 = 192;

pub struct ColourFx {
    sr: f32,
    kind: ColourKind,
    next: Option<ColourKind>,
    pub value: f64,
    amt: Smooth,
    /// The PARAMETER knob, per effect; 0.5 = as the effect is made.
    param_by: [f64; 9],
    param: Smooth,
    kfade: Ramp,
    /// Sweep and Noise.
    hue: Hue,
    /// The Filter: the same as the deck's.
    dj: DjFilter,
    smash: Smash,
    /// How much of Smash is in (0..1, slewed) and which side runs (-1 dirt, 1 squeeze).
    smash_in: f32,
    smash_side: f32,
    smash_wait: u32,
    crush: Crush,
    /// Keeps the bass out of Space.
    rev_hp: OnePole,
    rev: Reverb,
    rev_out: super::clean::Wet,
    ring: Ring,
    shifter: Shifter,
    tail: bool,
    quiet: f32,
    delays: Delays,
    /// Dub Echo's high cut and low cut (Hz): the tail keeps them when the knob is back at the centre.
    dub_tone: (f32, f32),
    /// Dub Echo's time (frames), kept while nothing goes in: a tail doesn't bend when its deck gets another track.
    dub_t: f64,
    /// How long a silence may be before the tail is over (s).
    gap: f32,
    /// Processed the last block (its filters and delay lines hold what came just before).
    warm: bool,
}

impl ColourFx {
    pub fn new(sample_rate: u32, seed: u32) -> ColourFx {
        let sr = sample_rate as f32;
        let mut kfade = Ramp::new(sr, 10.0);
        kfade.v = 1.0;
        kfade.target = 1.0;
        ColourFx {
            sr,
            kind: ColourKind::Filter,
            next: None,
            value: 0.5,
            amt: Smooth::new(0.0, sr, 15.0),
            param_by: [0.5; 9],
            param: Smooth::new(0.5, sr, 20.0),
            kfade,
            hue: Hue::new(sr, seed),
            dj: DjFilter::new(sr),
            smash: Smash::new(sr),
            smash_in: 0.0,
            smash_side: 1.0,
            smash_wait: 0,
            crush: Crush::new(sr, seed),
            rev_hp: OnePole::new(170.0, sr),
            rev: Reverb::new(sr),
            rev_out: super::clean::Wet::new(sr),
            ring: Ring::new(1 << 17),
            shifter: Shifter::new(sr),
            tail: false,
            quiet: 0.0,
            delays: Delays::new(sr, seed ^ 0x2C1B_3C6D),
            dub_tone: (4500.0, 130.0),
            dub_t: 0.0,
            gap: 0.25,
            warm: false,
        }
    }

    pub fn kind(&self) -> ColourKind {
        self.next.unwrap_or(self.kind)
    }

    /// The effect playing now is one with a tail (`kind` is the one chosen; this one may still be fading out).
    pub fn rings(&self) -> bool {
        self.kind.has_tail()
    }

    /// Something of its tail is still to be heard, or may be (whatever the knob).
    pub fn ringing(&self) -> bool {
        self.rings() && self.warm && self.quiet <= self.gap
    }

    /// The effect chosen or playing has a tail, and it is on: the mixer then takes it after the fader.
    pub fn tail_on(&self) -> bool {
        self.active() && (self.kind.has_tail() || self.next.is_some_and(|k| k.has_tail()))
    }

    pub fn set_kind(&mut self, k: ColourKind) {
        if k == self.kind() {
            return;
        }
        if self.amt.value == 0.0 && !self.tail {
            self.switch(k);
        } else {
            self.next = Some(k);
            self.kfade.target = 0.0;
        }
    }

    fn switch(&mut self, k: ColourKind) {
        self.kind = k;
        self.next = None;
        self.param = Smooth::new(self.param_by[k.index()] as f32, self.sr, 20.0);
        self.hue.reset();
        // (It did not run under the other effects: its knob stood where it was then, and choosing the Filter with the knob
        // home cut the sound to nothing.)
        self.dj.settle();
        if k == ColourKind::Filter && !self.dj.idle() {
            self.kfade.v = 0.0;
        }
        self.smash.reset();
        self.smash_in = 0.0;
        self.crush.reset();
        self.rev_hp.reset();
        self.rev.clear();
        self.rev_out.reset();
        self.ring.reset_valid();
        self.delays.reset();
        self.shifter.reset();
        (self.dub_t, self.quiet) = (0.0, 0.0);
        self.tail = false;
        self.kfade.target = 1.0;
    }

    /// Signed amount −1 (full left) .. 1 (full right), 0 inside the dead zone.
    pub fn signed(v: f64) -> f32 {
        let d = v.clamp(0.0, 1.0) - 0.5;
        if d.abs() <= DEAD {
            0.0
        } else {
            ((d.abs() - DEAD) / (0.5 - DEAD)).copysign(d) as f32
        }
    }

    pub fn set_value(&mut self, v: f64) {
        self.value = v.clamp(0.0, 1.0);
        self.amt.set(Self::signed(self.value));
        if self.kind == ColourKind::Off {
            self.amt.value = self.amt.target; // (not running: nothing to glide)
        }
        self.dj.set_knob(self.value);
    }

    /// PARAMETER of one effect: Space and Dub Echo feedback, Sweep's centre, Noise's volume, how hard Crush crushes, how
    /// much Smash. (The Filter's is its resonance: `set_filter_shape`.)
    pub fn set_param(&mut self, k: ColourKind, v: f64) {
        self.param_by[k.index()] = v.clamp(0.0, 1.0);
        if k == self.kind {
            let t = v.clamp(0.0, 1.0) as f32;
            self.param.set(t);
            if !self.warm && self.amt.value == 0.0 {
                self.param.value = t;
            }
        }
    }

    /// PARAMETER of the type chosen.
    pub fn param_now(&self) -> f64 {
        self.param_by[self.kind().index()]
    }

    /// Resonance, width and drive of the Filter.
    pub fn set_filter_shape(&mut self, s: Shape) {
        self.dj.set_shape(s);
    }
    pub fn set_filter_character(&mut self, c: crate::djfilter::Character) {
        self.dj.set_character(c);
    }

    fn filter(&mut self, buf: &mut [f32], n: usize) {
        for x in buf[..2 * n].chunks_mut(2 * EQ_BLOCK) {
            let mut y = [0f32; 2 * EQ_BLOCK];
            let y = &mut y[..x.len()];
            y.copy_from_slice(x);
            self.dj.process(y);
            for (x, y) in x.chunks_exact_mut(2).zip(y.chunks_exact(2)) {
                self.amt.next();
                let kf = self.kfade.next();
                x[0] = flush(x[0] + (y[0] - x[0]) * kf);
                x[1] = flush(x[1] + (y[1] - x[1]) * kf);
            }
        }
    }

    /// Doing something (knob off centre, still gliding, a tail ringing or a type change).
    pub fn active(&self) -> bool {
        self.kind != ColourKind::Off && (self.amt.value != 0.0 || self.amt.target != 0.0 || self.tail || self.kind == ColourKind::Filter && !self.dj.idle()) || self.next.is_some()
    }

    /// Nothing comes through this channel and nothing rings: every control is where it was sent, and the next track finds
    /// nothing of the last one in the filters.
    pub fn settle(&mut self) {
        if let Some(k) = self.next {
            self.switch(k);
            self.kfade.v = 1.0;
        }
        if self.warm || self.amt.value != self.amt.target {
            self.amt.value = self.amt.target;
            self.param.value = self.param.target;
            (self.warm, self.tail) = (false, false);
            self.dj.settle();
        }
    }

    /// [perf] Space, up to `REV_RUN` frames at once. (The reverb itself: `fx::reverb`.)
    fn space_run(&mut self, buf: &mut [f32], peak: &mut f32) {
        // Left a dark room, right an airy one; PARAMETER how long it rings. Back at the centre the tail keeps the room it had.
        let a = self.amt.target;
        if a != 0.0 {
            self.rev.set((1.2 + 3.5 * a.abs()) * 2f32.powf(3.0 * self.param.value - 1.5), a.signum());
            self.rev.set_input(if a < 0.0 { 110.0 } else { 350.0 }, if a < 0.0 { 3500.0 } else { 20000.0 });
            self.rev_out.set_ceiling(if a < 0.0 { 10000.0 } else { 13000.0 });
        }
        let mut wet = [0f32; 2 * REV_RUN];
        let wet = &mut wet[..buf.len()];
        // (Wet gain, dry gain: far out the room takes over and the track steps back, `reverb::takeover`.)
        let mut fade = [(0f32, 0f32); REV_RUN];
        for ((w, x), g) in wet.chunks_exact_mut(2).zip(buf.chunks_exact(2)).zip(&mut fade) {
            self.param.next();
            let x_amt = self.amt.next().abs();
            let kf = self.kfade.next();
            (w[0], w[1]) = (x[0] * x_amt * kf, x[1] * x_amt * kf);
            // (What goes in already follows the knob: the room's own level only rises over the outer half.)
            let (wet_g, dry_g) = super::reverb::takeover(0.5 + 0.5 * x_amt * x_amt);
            *g = (1.2 * wet_g * kf, 1.0 - (1.0 - dry_g) * kf);
        }
        self.rev.process(wet);
        *peak = peak.max(crate::simd::peak(wet));
        self.rev_out.process(wet, buf, 1.0);
        for ((x, w), (wet_g, dry_g)) in buf.chunks_exact_mut(2).zip(wet.chunks_exact(2)).zip(&fade) {
            x[0] = flush(x[0] * dry_g + w[0] * wet_g);
            x[1] = flush(x[1] * dry_g + w[1] * wet_g);
        }
    }

    /// Dub Echo (`delays.rs`): 3/4 beat of this channel's tempo. The further from the centre, the more goes in and the longer
    /// it rings; left it sinks into the dark, right it thins out.
    fn dub(&mut self, buf: &mut [f32], n: usize, clock: Clock, peak: &mut f32) {
        let t = (0.75 / clock.bpf.max(1e-9)).clamp(64.0, (self.ring.len() / 2) as f64);
        if self.dub_t == 0.0 || crate::simd::peak(&buf[..2 * n]) > 1e-4 {
            self.dub_t = t;
        }
        let t = self.dub_t;
        self.gap = 0.25 + t as f32 / self.sr;
        let a = self.amt.value;
        if a != 0.0 {
            self.dub_tone = if a < 0.0 { (4500.0 * 0.2f32.powf(-a), 110.0) } else { (6500.0, 130.0 * 9f32.powf(a)) };
        }
        let (amt, param, kfade) = (&mut self.amt, &mut self.param, &mut self.kfade);
        self.delays.end_in(8.0 / 0.75);
        self.delays.run(Voice::Dub, &mut buf[..2 * n], &mut self.ring, t, self.dub_tone, 1.0, peak, || {
            let (x, p, kf) = (amt.next().abs(), param.next(), kfade.next());
            Ctl { send: x * (1.6 - 0.6 * x) * kf, feedback: (0.35 + 0.5 * x + 0.7 * (p - 0.5)).clamp(0.0, 0.98), level: 1.15 * kf }
        });
        for v in buf[..2 * n].iter_mut() {
            *v = flush(*v);
        }
    }

    pub fn process(&mut self, buf: &mut [f32], n: usize, clock: Clock) {
        if self.next.is_some() && self.kfade.v == 0.0 {
            let k = self.next.unwrap();
            self.switch(k);
        }
        if !self.active() {
            self.warm = false;
            return;
        }
        if !self.warm {
            // Coming on again: what the filters and the shifter held is from another place in the track.
            self.warm = true;
            self.quiet = 0.0;
            self.hue.reset();
        self.dj.reset();
        self.smash.reset();
        self.smash_in = 0.0;
        self.crush.reset();
        self.rev_hp.reset();
            self.shifter.reset();
        }
        if self.kind == ColourKind::Filter {
            self.tail = false;
            return self.filter(buf, n);
        }
        let sr = self.sr;
        let mut peak = 0f32;
        if self.kind == ColourKind::DubEcho {
            self.dub(buf, n, clock, &mut peak);
        }
        let n_all = n;
        let n = if self.kind == ColourKind::DubEcho { 0 } else { n };
        let mut a = self.amt.value;
        // [perf] Of the last amount seen: the maths library only while the knob moves.
        let (mut step_of, mut mix_of, mut ratio_of) = ((f32::NAN, 0f32), (f32::NAN, 0f32), (f32::NAN, 0f64));
        for f in 0..n {
            if self.kind == ColourKind::Space {
                if f % REV_RUN == 0 {
                    let to = (f + REV_RUN).min(n);
                    self.space_run(&mut buf[2 * f..2 * to], &mut peak);
                }
                continue;
            }
            if f % 16 == 0 {
                a = self.amt.value;
                match self.kind {
                    ColourKind::Noise => self.hue.set_noise(a),
                    // Left a notch that widens, right a band that narrows; PARAMETER says where.
                    ColourKind::Sweep => self.hue.set_sweep(a, self.param.value),
                    ColourKind::Crush => self.crush.set(a, self.param.value),
                    _ => {}
                }
            }
            let p = self.param.next();
            let a_now = self.amt.next();
            let x_amt = a_now.abs();
            let kf = self.kfade.next();
            // Fade in over the first few % of travel so leaving the centre is seamless.
            if step_of.0 != x_amt {
                step_of = (x_amt, smoothstep(x_amt * 12.0));
            }
            let w = step_of.1 * kf;
            let x = [buf[2 * f], buf[2 * f + 1]];
            let mut y = x;
            match self.kind {
                ColourKind::Off => {}
                ColourKind::Filter => {} // (done above, a block at a time)
                ColourKind::Sweep => {
                    for c in 0..2 {
                        y[c] = x[c] + (self.hue.sweep(c, x[c]) - x[c]) * w;
                    }
                }
                ColourKind::Space => {} // (done above, a run at a time)
                ColourKind::DubEcho => {} // (done above)
                ColourKind::Noise => {
                    for c in 0..2 {
                        y[c] = x[c] + self.hue.noise(c) * 0.6 * p * w * x_amt.sqrt();
                    }
                }
                // (Both come in within the first few % of travel: what they do to the phase is not to be mixed with the dry.)
                ColourKind::Crush => {
                    let v = self.crush.tick(x);
                    let w = smoothstep(x_amt * 40.0) * kf;
                    y = [x[0] + (v[0] - x[0]) * w, x[1] + (v[1] - x[1]) * w];
                }
                // PARAMETER: how much is mixed in (0.5 = 70 %).
                ColourKind::Smash => {
                    if mix_of.0 != p {
                        mix_of = (p, (p * std::f32::consts::FRAC_PI_2).sin());
                    }
                    // A flick of the knob: it comes in (and goes out) over 8 ms at the least, and the other side
                    // (dirt / squeeze run through different paths) waits until this one is out.
                    let want = if a_now < 0.0 { -1.0 } else { 1.0 };
                    let mut to = smoothstep(x_amt * 40.0);
                    if self.smash_in <= 0.0 {
                        // (Out: the side may change, and Smash gets a moment to settle its drive before it is heard.)
                        if want != self.smash_side || to == 0.0 {
                            self.smash_wait = SMASH_SETTLE;
                        }
                        self.smash_side = want;
                        if self.smash_wait > 0 {
                            self.smash_wait -= 1;
                            to = 0.0;
                        }
                    } else if want != self.smash_side {
                        to = 0.0;
                    }
                    let step = 1.0 / (0.008 * self.sr as f32);
                    self.smash_in += (to - self.smash_in).clamp(-step, step);
                    let v = self.smash.tick(x, if want == self.smash_side { a_now } else { self.smash_side * 1e-6 }, mix_of.1);
                    let w = self.smash_in * kf;
                    y = [x[0] + (v[0] - x[0]) * w, x[1] + (v[1] - x[1]) * w];
                }
                ColourKind::Pitch => {
                    if ratio_of.0 != a_now {
                        ratio_of = (a_now, 2f64.powf(a_now as f64));
                    }
                    let ratio = ratio_of.1;
                    let s = self.shifter.tick(x[0], x[1], ratio);
                    for c in 0..2 {
                        y[c] = x[c] + (s[c] - x[c]) * w;
                    }
                }
            }
            buf[2 * f] = flush(y[0]);
            buf[2 * f + 1] = flush(y[1]);
        }
        if self.kind.has_tail() {
            if self.kind == ColourKind::Space {
                self.gap = 0.25;
            }
            self.quiet = if peak < 1e-5 { (self.quiet + n_all as f32 / sr).min(60.0) } else { 0.0 };
            if self.amt.value != 0.0 {
                self.tail = true;
            } else if self.quiet > self.gap {
                self.tail = false;
                self.ring.reset_valid();
                self.delays.reset();
                self.dub_t = 0.0;
            }
        } else {
            self.tail = false;
        }
    }
}
