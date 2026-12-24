//! [fx] Colour FX (Pioneer SOUND COLOR FX): one knob per channel, centre = off, left and right
//! give two flavours of the effect. Post EQ, pre fader. The type is global (`ColourKind`), the
//! knob per deck. Space and Dub Echo tails ring out after the knob comes back to the centre.

use super::kit::{flush, smoothstep, warm, OnePole, Ramp, Reverb, Ring, Rng, Shifter, REV_RUN};
use super::smash::Smash;
use super::{Clock, ColourKind};
use crate::djfilter::{DjFilter, Shape};
use crate::dsp::{Smooth, Svf, EQ_BLOCK};

/// Knob dead zone around the centre (0..0.5 scale).
pub const DEAD: f64 = 0.02;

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
    lp: Svf,
    hp: Svf,
    bp: Svf,
    /// The Filter: the same as the deck's.
    dj: DjFilter,
    smash: Smash,
    /// Keeps the bass out of Space.
    rev_hp: OnePole,
    rev: Reverb,
    ring: Ring,
    dub_lp: OnePole,
    dub_hp: OnePole,
    shifter: Shifter,
    rng: Rng,
    hold: [f32; 2],
    hold_n: f32,
    tail: bool,
    quiet: f32,
    delay_s: f64,
    /// Dub echo's feedback filter: 0 = low-pass (knob left), 1 = high-pass (right), gliding.
    side: f32,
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
            lp: Svf::new(18000.0, 0.8, sr),
            hp: Svf::new(20.0, 0.8, sr),
            bp: Svf::new(1000.0, 2.0, sr),
            dj: DjFilter::new(sr),
            smash: Smash::new(sr),
            rev_hp: OnePole::new(170.0, sr),
            rev: Reverb::new(sr),
            ring: Ring::new(1 << 17),
            dub_lp: OnePole::new(1200.0, sr),
            dub_hp: OnePole::new(900.0, sr),
            shifter: Shifter::new(sr),
            rng: Rng::new(seed),
            hold: [0.0; 2],
            hold_n: 0.0,
            tail: false,
            quiet: 0.0,
            delay_s: 0.0,
            side: 0.0,
            warm: false,
        }
    }

    pub fn kind(&self) -> ColourKind {
        self.next.unwrap_or(self.kind)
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
        self.lp.reset();
        self.hp.reset();
        self.bp.reset();
        self.dj.reset();
        self.smash.reset();
        self.rev_hp.reset();
        self.rev.clear();
        self.ring.reset_valid();
        self.shifter.reset();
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
        self.dj.set_knob(self.value);
    }

    /// PARAMETER of one effect: Space and Dub Echo feedback, Sweep's centre, Noise's volume, how hard Crush crushes, how
    /// much Smash. (The Filter's is its resonance: `set_filter_shape`.)
    pub fn set_param(&mut self, k: ColourKind, v: f64) {
        self.param_by[k.index()] = v.clamp(0.0, 1.0);
        if k == self.kind {
            self.param.set(v.clamp(0.0, 1.0) as f32);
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

    /// [perf] Space, `REV_RUN` frames at once (the same as frame by frame).
    fn space_run(&mut self, buf: &mut [f32; 2 * REV_RUN], peak: &mut f32) {
        let a = self.amt.value;
        self.rev.set((1.2 + 3.5 * a.abs()) * 2f32.powf(3.0 * self.param.value - 1.5), if a < 0.0 { 0.75 } else { 0.1 });
        let mut wet = [0f32; 2 * REV_RUN];
        let mut fade = [0f32; REV_RUN];
        for ((w, x), kf) in wet.chunks_exact_mut(2).zip(buf.chunks_exact(2)).zip(&mut fade) {
            let x_amt = self.amt.next().abs();
            *kf = self.kfade.next();
            (w[0], w[1]) = (self.rev_hp.hp(0, x[0]) * x_amt * *kf, self.rev_hp.hp(1, x[1]) * x_amt * *kf);
        }
        self.rev.run(&mut wet);
        *peak = peak.max(crate::simd::peak(&wet));
        for ((x, w), kf) in buf.chunks_exact_mut(2).zip(wet.chunks_exact(2)).zip(&fade) {
            x[0] = flush(x[0] + w[0] * 1.2 * kf);
            x[1] = flush(x[1] + w[1] * 1.2 * kf);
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
            self.lp.reset();
            self.hp.reset();
            self.bp.reset();
        self.dj.reset();
        self.smash.reset();
        self.rev_hp.reset();
            self.shifter.reset();
            self.side = if self.amt.target < 0.0 { 0.0 } else { 1.0 };
        }
        if self.kind == ColourKind::Filter {
            self.tail = false;
            return self.filter(buf, n);
        }
        let sr = self.sr;
        // Dub echo: 3/4 beat of this channel's tempo (BPM synced), smoothed.
        let t = (0.75 / clock.bpf.max(1e-9)).clamp(64.0, (self.ring.len() / 2) as f64);
        if self.delay_s == 0.0 {
            self.delay_s = t;
        }
        let mut peak = 0f32;
        let mut a = self.amt.value;
        // [perf] Of the last amount seen: the maths library only while the knob moves.
        let (mut step_of, mut crush_of, mut ratio_of) = ((f32::NAN, 0f32), (f32::NAN, 0f32), (f32::NAN, 0f64));
        for f in 0..n {
            if self.kind == ColourKind::Space && f % REV_RUN == 0 && n - f >= REV_RUN {
                let run = (&mut buf[2 * f..2 * (f + REV_RUN)]).try_into().unwrap();
                self.space_run(run, &mut peak);
                continue;
            }
            if self.kind == ColourKind::Space && f < n / REV_RUN * REV_RUN {
                continue; // (done by the run above)
            }
            if f % 16 == 0 {
                a = self.amt.value;
                let x = a.abs();
                match self.kind {
                    ColourKind::Noise => {
                        let q = 0.75 + 1.4 * x;
                        if a < 0.0 {
                            self.lp.set(18000.0 * (70.0f32 / 18000.0).powf(x), q, sr);
                        } else {
                            self.hp.set(20.0 * (9000.0f32 / 20.0).powf(x), q, sr);
                        }
                    }
                    // Left a notch that widens, right a band that narrows; PARAMETER says where.
                    ColourKind::Sweep => {
                        let q = if a < 0.0 { 6.0 * (0.25f32 / 6.0).powf(x) } else { 0.3 * (8.0f32 / 0.3).powf(x) };
                        self.bp.set(200.0 * (8000.0f32 / 200.0).powf(self.param.value), q, sr);
                    }
                    ColourKind::Crush => self.hp.set(20.0 * (2500.0f32 / 20.0).powf(x), 0.7, sr),
                    ColourKind::Space => self.rev.set((1.2 + 3.5 * x) * 2f32.powf(3.0 * self.param.value - 1.5), if a < 0.0 { 0.75 } else { 0.1 }),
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
                        let s = self.bp.tick(c, x[c]);
                        // Left: notch sweep; right: band-pass sweep.
                        let v = if a < 0.0 { x[c] - s.band } else { s.band * (1.0 + 1.5 * x_amt) };
                        y[c] = x[c] + (v - x[c]) * w;
                    }
                }
                ColourKind::Space => {
                    let r = self.rev.tick(self.rev_hp.hp(0, x[0]) * x_amt * kf, self.rev_hp.hp(1, x[1]) * x_amt * kf);
                    peak = peak.max(r[0].abs()).max(r[1].abs());
                    y = [x[0] + r[0] * 1.2 * kf, x[1] + r[1] * 1.2 * kf];
                }
                ColourKind::DubEcho => {
                    self.delay_s += (t - self.delay_s) * 0.0005;
                    let tap = self.ring.tap(self.delay_s);
                    let fb = (0.35 + 0.5 * x_amt + 0.7 * (p - 0.5)).clamp(0.0, 0.98); // (the warmth in the loop holds it)
                    let mut wv = [0f32; 2];
                    // (At the centre the tail keeps the side it was on.)
                    let to = if a < 0.0 { 0.0 } else if a > 0.0 { 1.0 } else { self.side };
                    let step = 1.0 / (0.010 * sr);
                    self.side += (to - self.side).clamp(-step, step);
                    for c in 0..2 {
                        let (lo, hi) = (self.dub_lp.lp(c, tap[c]), self.dub_hp.hp(c, tap[c]));
                        let v = lo + (hi - lo) * self.side;
                        wv[c] = x[c] * x_amt * kf + warm(1.4 * v) * (fb / 1.4);
                        peak = peak.max(tap[c].abs());
                        y[c] = x[c] + tap[c] * kf;
                    }
                    self.ring.write(wv[0], wv[1]);
                }
                ColourKind::Noise => {
                    for c in 0..2 {
                        let nz = self.rng.next();
                        let v = if a < 0.0 { self.lp.tick(c, nz).low } else { self.hp.tick(c, nz).high };
                        y[c] = x[c] + v * 0.6 * p * w * x_amt.sqrt();
                    }
                }
                ColourKind::Crush => {
                    // Left: fewer bits; right: a lower sample rate (hold) through a high-pass that climbs. PARAMETER: how hard.
                    let hard = x_amt * (0.5 + p);
                    if crush_of.0 != hard {
                        let bits = (16.0 - 12.0 * hard).max(1.5);
                        crush_of = (hard, 2f32.powf(bits - 1.0));
                    }
                    let q = crush_of.1;
                    let hold = 1.0 + 15.0 * hard;
                    self.hold_n += 1.0;
                    if self.hold_n >= hold || a < 0.0 {
                        self.hold_n = 0.0;
                        self.hold = x;
                    }
                    for c in 0..2 {
                        let v = (self.hold[c] * q).round() / q;
                        let v = if a > 0.0 { self.hp.tick(c, v).high } else { v };
                        y[c] = x[c] + (v - x[c]) * w;
                    }
                }
                ColourKind::Smash => {
                    let v = self.smash.tick(x, a_now);
                    for c in 0..2 {
                        y[c] = x[c] + (v[c] - x[c]) * w * (2.0 * p).min(1.0);
                    }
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
        if matches!(self.kind, ColourKind::Space | ColourKind::DubEcho) {
            if self.amt.value != 0.0 {
                self.tail = true;
                self.quiet = 0.0;
            } else if peak < 1e-5 {
                self.quiet += n as f32 / sr;
                if self.quiet > 0.25 {
                    self.tail = false;
                    self.ring.reset_valid();
                    self.delay_s = 0.0;
                }
            } else {
                self.quiet = 0.0;
            }
        } else {
            self.tail = false;
        }
    }
}
