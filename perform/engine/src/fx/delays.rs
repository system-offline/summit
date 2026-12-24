//! [fx] The echoes: Beat FX Echo, Ping Pong, Delay and Spiral, Colour FX Dub Echo.
//!
//! One tape loop, five voices. What goes onto the "tape" is the send plus the fed-back repeat, through
//! low cut → high cut → emphasis → soft saturation → de-emphasis. So the *first* repeat already sounds like tape and sits
//! behind the track, and every later one has been through it once more.
//!
//! - **Never mush.** The loop's filters are two-pole Butterworth, not one-pole: after ten passes two-pole filters still
//!   leave about half the band, one-poles about a quarter (a honk in the middle). No resonance in the loop:
//!   the tape's head bump (a little body at 120 Hz) is put on the output only, where it can't build up.
//! - **Highs saturate first**, as on tape (emphasis before the curve, its exact inverse after): hats and esses soften,
//!   the rest stays clear, and below the curve's knee the pair cancels.
//! - **Wow is not a sine.** Drift is low-passed noise (under about 1 Hz, as measured on a Space Echo: Downing &
//!   Terjesen 2016), a little different left and right, plus two small flutter lines whose depth wanders. Its size is kept
//!   far inside what the ear hears as timing: repeats stay on the grid.
//! - **On the beat.** The filters' delay is taken off the time read, so the repeats don't slip pass by pass.
//! - **Room for the track.** The repeats step back under the dry sound and come forward when it stops: pull the
//!   fader and the tail blooms (the ducking of FabFilter Timeless, Valhalla Delay).
//! - **Time changes.** Echo, Ping Pong and Delay cross over to the new time (two read heads): on the grid at once, no
//!   zip. Spiral and Dub Echo glide like tape, pitch and all, never by more than an octave.
//! - **Never runs away.** Loop gain is always under one, and a limiter holds only the fed-back part.
//!
//! Sources: hajim.rochester.edu/ece/sites/zduan/teaching/ece472/projects/2016/Downing_Terjesen_paper.pdf (RE-201 drift
//! and speed changes), ccrma.stanford.edu/~jatin/chowdsp/Products/ChowTapeManual.pdf (emphasis around the
//! saturation, random wow), strymon.net El Capistan manual (tape age = bandwidth, low end contour),
//! fabfilter.com/help/timeless/using/delaycontrols (tape against clean time changes), Soundtoys EchoBoy manual.

use super::kit::{flush, smoothstep, warm, Line, Ring, Rng};
use crate::dsp::Svf;
use std::f32::consts::{FRAC_1_SQRT_2, PI};

/// Frames between two steps of the slow controls (wow, filters).
const CTL: usize = 16;
/// Crossover from one read head to the other.
const HEADS_MS: f32 = 40.0;
/// Emphasis: the highs above this go this much (+1 = twice) harder into the curve.
const EMPH_HZ: f32 = 2500.0;
const EMPH: f32 = 1.0;
/// The fed-back part never goes above this peak.
const LOOP_MAX: f32 = 0.8;
/// The longest a tail takes to fall 60 dB (s): 16 beats at full depth would ring for ten minutes.
const LONGEST: f32 = 90.0;
/// Spiral's diffusers at 48 kHz, left and right.
const SMEAR: [[usize; 3]; 2] = [[241, 337, 557], [263, 317, 593]];
const SMEAR_G: f32 = 0.5;
/// Echo and Ping Pong: no saturation to hear (the taste test's pick; Dub Echo and Spiral are the dirty ones). Not 0: it is
/// divided by.
const CLEAN: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Echo,
    PingPong,
    Delay,
    Spiral,
    Dub,
}

struct Style {
    /// Into the saturation (it is turned down again after).
    drive: f32,
    /// Drift and flutter (ms).
    drift: f32,
    flutter: f32,
    /// How far the repeats step back under the track (0..1).
    duck: f32,
    /// Head bump on the output.
    bump: f32,
    /// Time changes glide (else two heads).
    glide: bool,
    /// The loop's high cut: Butterworth (0.707) keeps its band for many passes; softer (0.5) lets the first repeat through
    /// bright and takes a little more of the top on every pass.
    q: f32,
    /// Width put on the repeats (0 = none): a side signal that is not there in mono, nothing of it under 300 Hz.
    wide: f32,
}

impl Voice {
    fn style(self) -> Style {
        match self {
            Voice::Echo => Style { drive: CLEAN, drift: 0.05, flutter: 0.004, duck: 0.55, bump: 0.26, glide: false, q: FRAC_1_SQRT_2, wide: 0.4 },
            Voice::PingPong => Style { drive: CLEAN, drift: 0.05, flutter: 0.004, duck: 0.5, bump: 0.2, glide: false, q: FRAC_1_SQRT_2, wide: 0.0 },
            Voice::Delay => Style { drive: 0.0, drift: 0.0, flutter: 0.0, duck: 0.0, bump: 0.0, glide: false, q: FRAC_1_SQRT_2, wide: 0.0 },
            Voice::Spiral => Style { drive: 0.9, drift: 0.22, flutter: 0.006, duck: 0.5, bump: 0.0, glide: true, q: FRAC_1_SQRT_2, wide: 0.5 },
            Voice::Dub => Style { drive: 1.6, drift: 0.18, flutter: 0.012, duck: 0.4, bump: 0.3, glide: true, q: FRAC_1_SQRT_2, wide: 0.0 },
        }
    }
    /// Feedback at a depth (0..1): a few repeats low down, a long tail at the top.
    pub fn feedback(self, d: f32) -> f32 {
        match self {
            Voice::Echo | Voice::PingPong => 0.25 + 0.67 * d,
            Voice::Delay => 0.12 * d,
            Voice::Spiral => 0.5 + 0.43 * d,
            Voice::Dub => d,
        }
    }
    /// High cut and low cut of the loop with the TONE knob (0..1): left darker, right thinner.
    pub fn tone(self, p: f32) -> (f32, f32) {
        let p = p - 0.5;
        // (Echo, Ping Pong and Spiral: an open first repeat, darker with every pass. Dub Echo's tone is its knob's.)
        let lp = if self == Voice::Delay { 14000.0 } else { 9500.0 };
        let lp = lp * 2f32.powf(if p < 0.0 { 4.0 * p } else { 2.0 * p });
        let hp = if self == Voice::Delay { 20.0 } else { 130.0 };
        (lp, hp * 2f32.powf(if self == Voice::Delay { 13.0 } else { 8.0 } * p.max(0.0)))
    }
}

/// One frame's controls.
#[derive(Clone, Copy, Debug)]
pub struct Ctl {
    /// Into the loop.
    pub send: f32,
    pub feedback: f32,
    /// Out of it.
    pub level: f32,
}

/// Noise through two one-poles: a wander with no period, about ±1.
#[derive(Clone, Copy, Debug)]
struct Wander {
    a: f32,
    gain: f32,
    z: [f32; 2],
}

impl Wander {
    fn new(hz: f32, rate: f32) -> Wander {
        let a = 1.0 - (-2.0 * PI * hz / rate).exp();
        Wander { a, gain: (12.0 / a).sqrt(), z: [0.0; 2] }
    }
    fn next(&mut self, rng: &mut Rng) -> f32 {
        self.z[0] += self.a * (rng.next() - self.z[0]);
        self.z[1] += self.a * (self.z[0] - self.z[1]);
        (self.z[1] * self.gain).clamp(-2.5, 2.5)
    }
}

pub struct Delays {
    sr: f32,
    /// Where the head reads (frames back), its speed (glides), the head it is leaving and how much of that is left (1..0).
    at: f64,
    vel: f64,
    from: f64,
    fade: f32,
    set: bool,
    lp: Svf,
    hp: Svf,
    bump: Svf,
    /// Cutoffs now (they follow the knob), and the filters' delay at them (frames).
    lp_hz: f32,
    hp_hz: f32,
    lag: f32,
    pre: [f32; 2],
    de: [f32; 2],
    emph: (f32, f32),
    tick: usize,
    rng: Rng,
    drift: [Wander; 2],
    amp: Wander,
    ph: [f32; 2],
    /// Wow now and its step a frame, left and right (frames).
    wow: [f32; 2],
    wow_step: [f32; 2],
    /// Levels: the dry sound now and lately, and the fed-back part.
    dry: f32,
    dry_slow: f32,
    room: f32,
    held: f32,
    smear: [[Line; 3]; 2],
    smear_len: [[usize; 3]; 2],
    /// Something is in the diffusers.
    smeared: bool,
    /// Repeats a tail may take to fall 40 dB once nothing goes in any more (0 = as the feedback says).
    end: f32,
    /// Width: the repeats' middle, 3 ms late and without its lows, goes to the left as it is and to the right turned over.
    side: Line,
    side_len: usize,
    /// (Its two channels one after the other on the one signal: 24 dB an octave.)
    side_hp: Svf,
    side_on: bool,
    /// Freeze: the loop goes round as it is, from the clean buffer (whole frames, feedback exactly one, no filter, no
    /// saturation, nothing new in), for as long as it is held. `hold` = how far that is in (0..1), `loop_len` = the loop
    /// held (frames; 0 = none yet).
    frozen: bool,
    hold: f32,
    loop_len: f64,
    /// Bass in the middle (`clean.rs`): the drift, the sides of a ping pong and the track's own wide bass.
    mono: super::clean::BassMono,
}

impl Delays {
    pub fn new(sr: f32, seed: u32) -> Delays {
        let rate = sr / CTL as f32;
        let smear_len = SMEAR.map(|c| c.map(|l| (l as f32 * sr / 48000.0) as usize));
        let g = (PI * EMPH_HZ / sr).tan();
        let one = |g: f32| g / (1.0 + g);
        Delays {
            sr,
            at: 0.0,
            vel: 0.0,
            from: 0.0,
            fade: 0.0,
            set: false,
            lp: Svf::new(6500.0, FRAC_1_SQRT_2, sr),
            hp: Svf::new(130.0, FRAC_1_SQRT_2, sr),
            bump: Svf::new(120.0, 0.8, sr),
            lp_hz: 0.0,
            hp_hz: 0.0,
            lag: 0.0,
            pre: [0.0; 2],
            de: [0.0; 2],
            emph: (one(g), one(g / (1.0 + EMPH))),
            tick: 0,
            rng: Rng::new(seed | 1),
            drift: [Wander::new(0.7, rate); 2],
            amp: Wander::new(1.7, rate),
            ph: [0.0; 2],
            wow: [0.0; 2],
            wow_step: [0.0; 2],
            dry: 0.0,
            dry_slow: 0.0,
            room: 1.0,
            held: 0.0,
            smear: smear_len.map(|c| c.map(|l| Line::new(l + 2))),
            smear_len,
            smeared: false,
            end: 0.0,
            side: Line::new((0.003 * sr) as usize + 2),
            side_len: (0.003 * sr) as usize,
            side_hp: Svf::new(300.0, FRAC_1_SQRT_2, sr),
            side_on: false,
            mono: super::clean::BassMono::new(sr),
            frozen: false,
            hold: 0.0,
            loop_len: 0.0,
        }
    }

    /// Once nothing goes in any more (OFF, the knob back at the centre) the tail is 40 dB down after `repeats` repeats
    /// at the latest: it rings out musically and comes to an end, however far the feedback was turned up.
    pub fn end_in(&mut self, repeats: f32) {
        self.end = repeats;
    }

    /// Freeze (FabFilter Timeless: "ignore new input and only feedback to itself at 100%"; here not through the tape, which
    /// can't hold at 100 %, but from the buffer itself): what the loop holds now repeats unchanged until let go, then
    /// rings out as any tail. In and out over 30 ms.
    pub fn set_freeze(&mut self, on: bool) {
        self.frozen = on;
    }
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    /// Forget everything that was playing (the ring is the caller's).
    pub fn reset(&mut self) {
        (self.frozen, self.hold, self.loop_len) = (false, 0.0, 0.0);
        self.mono.reset();
        if std::mem::take(&mut self.side_on) {
            self.side.clear();
            self.side_hp.reset();
        }
        self.set = false;
        self.fade = 0.0;
        self.vel = 0.0;
        for f in [&mut self.lp, &mut self.hp, &mut self.bump] {
            f.reset();
        }
        (self.lp_hz, self.hp_hz) = (0.0, 0.0);
        (self.pre, self.de) = ([0.0; 2], [0.0; 2]);
        (self.dry, self.dry_slow, self.room, self.held) = (0.0, 0.0, 1.0, 0.0);
        if std::mem::take(&mut self.smeared) {
            self.smear.iter_mut().flatten().for_each(|l| l.clear());
        }
    }

    /// The slow controls, every `CTL` frames.
    fn control(&mut self, s: &Style, tone: (f32, f32)) {
        if self.lp_hz == 0.0 {
            (self.lp_hz, self.hp_hz) = (tone.0 * 1.0001, tone.1);
        }
        if self.lp_hz != tone.0 || self.hp_hz != tone.1 {
            let k = 1.0 - (-(CTL as f32) / (0.015 * self.sr)).exp();
            let to = |x: f32, t: f32| if (x / t - 1.0).abs() < 1e-3 { t } else { x + (t - x) * k };
            (self.lp_hz, self.hp_hz) = (to(self.lp_hz, tone.0), to(self.hp_hz, tone.1));
            self.lp.set(self.lp_hz, s.q, self.sr);
            self.hp.set(self.hp_hz, FRAC_1_SQRT_2, self.sr);
            self.lag = 1.0 / (s.q * 2.0 * PI * self.lp_hz.min(0.45 * self.sr)) * self.sr;
        }
        if s.drift > 0.0 {
            let (both, apart, amp) = (self.drift[0].next(&mut self.rng), self.drift[1].next(&mut self.rng), self.amp.next(&mut self.rng));
            let rate = self.sr / CTL as f32;
            for (p, hz) in self.ph.iter_mut().zip([5.3, 9.7]) {
                *p = (*p + hz / rate).fract();
            }
            let fl = s.flutter * (1.0 + 0.4 * amp) * ((2.0 * PI * self.ph[0]).sin() + 0.6 * (2.0 * PI * self.ph[1]).sin());
            // (Not more than a very short time can take.)
            let ms = 0.001 * self.sr * (self.at as f32 / (0.02 * self.sr)).min(1.0);
            // (Left and right part by 10 µs a pass: wider as it rings, still whole in mono.)
            for (c, side) in [0.01, -0.01].into_iter().enumerate() {
                let to = ms * (s.drift * both + side * apart + fl);
                self.wow_step[c] = (to - self.wow[c]) / CTL as f32;
            }
        } else {
            (self.wow, self.wow_step) = ([0.0; 2], [0.0; 2]);
        }
    }

    /// Move the read head towards `to`.
    #[inline]
    fn head(&mut self, to: f64, glide: bool, k: f64, kv: f64) {
        if self.fade > 0.0 {
            self.fade = (self.fade - 1.0 / (HEADS_MS * 0.001 * self.sr)).max(0.0);
        }
        let gap = to - self.at;
        if gap == 0.0 && self.vel == 0.0 {
            return;
        }
        let far = if glide { self.sr as f64 } else { (0.025 * self.at).max(0.001 * self.sr as f64) };
        if gap.abs() > far {
            if self.fade == 0.0 {
                (self.from, self.at, self.vel, self.fade) = (self.at, to, 0.0, 1.0);
            }
            return;
        }
        if gap.abs() < 1e-3 && self.vel.abs() < 1e-5 {
            (self.at, self.vel) = (to, 0.0);
        } else if glide {
            // Twice the speed at most (time getting shorter), half at least: an octave either way.
            self.vel += ((gap * k).clamp(-1.0, 0.5) - self.vel) * kv;
            self.at += self.vel;
        } else {
            // A tempo being bent: follow it, by a quarter of a semitone at most.
            self.at += (gap * k).clamp(-0.015, 0.015);
        }
    }

    /// `buf` (interleaved stereo) gets the repeats added; `t` = the time in frames, `tone` = high cut, low cut (Hz),
    /// `colour` = how much of them a clean Delay takes, `ctl` = the controls, once a frame.
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, voice: Voice, buf: &mut [f32], ring: &mut Ring, t: f64, tone: (f32, f32), colour: f32, peak: &mut f32, mut ctl: impl FnMut() -> Ctl) {
        let s = voice.style();
        let sr = self.sr;
        let clean = voice == Voice::Delay;
        let k = 1.0 / (if s.glide { 0.12 } else { 0.06 } * sr as f64);
        let kv = 1.0 / (0.03 * sr as f64);
        let pole = |ms: f32| 1.0 - (-1.0 / (ms * 0.001 * sr)).exp();
        let (up, down, slow, step, free) = (pole(5.0), pole(90.0), pole(1500.0), pole(10.0), pole(150.0));
        let most = 10f32.powf(-3.0 * t as f32 / (LONGEST * sr));
        let hold_step = 1.0 / (0.03 * sr);
        let end = if self.end > 0.0 { 10f32.powf(-2.0 / self.end) } else { 1.0 };
        let smear: usize = if voice == Voice::Spiral { self.smear_len[0].iter().sum() } else { 0 };
        let mut tap = [0f32; 2];
        for x in buf.chunks_exact_mut(2) {
            if self.tick == 0 {
                self.control(&s, tone);
            }
            self.tick = (self.tick + 1) % CTL;
            let to = if clean {
                t.round() // (whole frames: the repeat is the very same samples)
            } else {
                t - (self.lag as f64 + smear as f64).min(0.5 * t)
            };
            if !self.set {
                (self.at, self.set) = (to, true);
            }
            self.head(to, s.glide, k, kv);
            let c = ctl();
            // (With the send open the feedback is the knob's; closed, the tail has an end.)
            let fb = c.feedback.min(most).min(end + (1.0 - end) * c.send.min(1.0));

            if clean {
                tap = ring.tap(self.at);
            } else {
                for ch in 0..2 {
                    self.wow[ch] += self.wow_step[ch];
                    tap[ch] = ring.read_c(ring.w as f64 - (self.at + self.wow[ch] as f64).max(4.0), ch);
                }
            }
            if self.fade > 0.0 {
                let old = ring.tap((self.from + self.wow[0] as f64).max(4.0));
                let g = smoothstep(self.fade) * 0.5 * PI;
                let (a, b) = (g.cos(), g.sin());
                tap = [tap[0] * a + old[0] * b, tap[1] * a + old[1] * b];
            }
            // Held: the head goes over to the loop's own whole length.
            let mut hold = 0.0;
            if self.frozen || self.hold > 0.0 {
                if self.hold == 0.0 {
                    self.loop_len = t.round().clamp(16.0, (ring.len() - 8) as f64);
                }
                self.hold = (self.hold + if self.frozen { hold_step } else { -hold_step }).clamp(0.0, 1.0);
                hold = self.hold * self.hold * (3.0 - 2.0 * self.hold);
                let z = ring.tap(self.loop_len);
                tap = if hold >= 1.0 { z } else { [tap[0] + (z[0] - tap[0]) * hold, tap[1] + (z[1] - tap[1]) * hold] };
            }
            let loud = tap[0].abs().max(tap[1].abs());
            *peak = peak.max(loud);

            // The fed-back part is held under a ceiling; the send is not.
            let f = fb * loud;
            self.held += (f - self.held) * if f > self.held { up } else { free };
            let fb = if self.held > LOOP_MAX { fb * LOOP_MAX / self.held } else { fb };
            let mut w = match voice {
                // Left feeds right and back: L, R, L, R ...
                Voice::PingPong => [0.5 * (x[0] + x[1]) * c.send + fb * tap[1], fb * tap[0]],
                _ => [x[0] * c.send + fb * tap[0], x[1] * c.send + fb * tap[1]],
            };
            for (ch, w) in w.iter_mut().enumerate() {
                let raw = *w;
                let low_cut = self.hp.tick(ch, raw).high;
                let mut v = self.lp.tick(ch, low_cut).low;
                if clean {
                    *w = raw + (v - raw) * colour;
                    continue;
                }
                if smear > 0 {
                    for (line, len) in self.smear[ch].iter_mut().zip(self.smear_len[ch]) {
                        let z = line.read(len);
                        let u = v + SMEAR_G * z;
                        line.push(u);
                        v = z - SMEAR_G * u;
                    }
                }
                let d = (v - self.pre[ch]) * self.emph.0;
                let lo = self.pre[ch] + d;
                self.pre[ch] = flush(lo + d);
                let v = v + EMPH * (v - lo);
                let v = warm(s.drive * v) / s.drive;
                let d = (v - self.de[ch]) * self.emph.1;
                let lo = self.de[ch] + d;
                self.de[ch] = flush(lo + d);
                *w = lo + (v - lo) * (1.0 / (1.0 + EMPH));
            }
            if hold > 0.0 {
                // (Round and round as it is; a ping pong keeps changing sides.)
                let z = if voice == Voice::PingPong { [tap[1], tap[0]] } else { tap };
                w = if hold >= 1.0 { z } else { [w[0] + (z[0] - w[0]) * hold, w[1] + (z[1] - w[1]) * hold] };
            }
            ring.write(w[0], w[1]);
            self.smeared |= smear > 0;

            // Room for the track: by how loud it is now against lately, so quiet and loud tracks are treated alike.
            let mut wet = tap;
            if s.duck > 0.0 {
                let dry = x[0].abs().max(x[1].abs());
                self.dry += (dry - self.dry) * if dry > self.dry { up } else { down };
                self.dry_slow += (self.dry - self.dry_slow) * slow;
                // (A held loop doesn't step back: it lies over the track as it is.)
                let g = 1.0 - s.duck * (1.0 - hold) * self.dry / (self.dry + 0.5 * self.dry_slow + 1e-4);
                self.room += (g - self.room) * step;
                for (ch, w) in wet.iter_mut().enumerate() {
                    *w = (*w + s.bump * 1.25 * self.bump.tick(ch, *w).band) * self.room;
                }
            }
            if s.wide > 0.0 {
                let z = self.side.read(self.side_len);
                let m = self.side_hp.tick(0, 0.5 * (wet[0] + wet[1])).high;
                self.side.push(self.side_hp.tick(1, m).high);
                wet = [wet[0] + s.wide * z, wet[1] - s.wide * z];
                self.side_on = true;
            }
            if voice == Voice::PingPong {
                // Not hard to the sides: half the room would miss every other repeat.
                wet = [0.97 * wet[0] + 0.24 * wet[1], 0.97 * wet[1] + 0.24 * wet[0]];
            }
            if !clean {
                wet = self.mono.tick(wet);
            }
            x[0] += wet[0] * c.level;
            x[1] += wet[1] * c.level;
        }
        self.mono.settle();
        self.dry = flush(self.dry);
        self.dry_slow = flush(self.dry_slow);
        self.held = flush(self.held);
        // Something not a number came in: don't keep it going round.
        if !(self.lp.ic2[0] + self.lp.ic2[1] + self.de[0] + self.de[1] + self.dry + self.held).is_finite() {
            self.reset();
            ring.reset_valid();
        }
    }
}
