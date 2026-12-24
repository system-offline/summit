//! [fx] One Beat FX unit: effect, beat time, level/depth, ON, channel and stem part.
//!
//! Processing is in place on interleaved stereo. Two families:
//! - **send** effects (echo, ping pong, delay, spiral, reverb, helix): `y = x + wet`. ON/OFF ramps
//!   the *input* to the effect, so the tail keeps ringing after OFF and decays by itself.
//! - **insert** effects (flanger, phaser, filter, roll, trans, pitch, vinyl brake, noise): a
//!   dry/wet crossfade, ramped over `FADE_MS`.
//!
//! Switching the effect while it plays fades the unit out, swaps, and fades back in.

use super::kit::{flush, smoothstep, warm, Wow, Line, OnePole, Ramp, Reverb, Ring, Rng, Shifter, REV_RUN};
use super::time::{Brake, Ctl, Helix, HelixPhase, Roll, RollTime};
use super::{step_in, Clock, FxKind, FxSnap, ALL_BANDS, FX_KINDS, FX_UNITS, MASTER};
use crate::dsp::{Isolator, Smooth, Svf};

/// On/off and effect-switch ramps.
pub const FADE_MS: f32 = 10.0;
/// Delay ring: 2^19 frames (10.9 s at 48 kHz), twice that at 88.2 and 96 kHz: 16 beats down to 88 BPM. Slower still,
/// a time in beats halves until it fits, so it stays on the grid.
pub const RING_FRAMES: usize = 1 << 19;
/// Frames the frequency ranges are split in at a time.
const SPLIT: usize = 256;
/// Mobius: voices an octave apart, from this frequency.
const VOICES: usize = 9;
const LOWEST: f32 = 32.0;
/// A send tail counts as finished below this peak (−100 dBFS) for `QUIET_S`.
const QUIET_PEAK: f32 = 1e-5;
const QUIET_S: f32 = 0.25;

pub struct FxUnit {
    sr: f32,
    pub index: usize,
    pub kind: FxKind,
    next_kind: Option<FxKind>,
    beats_by: [f64; FX_KINDS],
    /// The second knob (the XDJ-AZ's X-PAD parameter), per effect; 0.5 = as the effect is made.
    param_by: [f64; FX_KINDS],
    param_s: Smooth,
    /// FX QUANTIZE: runs on the track's grid; off: from the moment it is switched on.
    pub quantize: bool,
    /// A tapped tempo (0 = the track's).
    pub tempo: f64,
    /// FX FREQUENCY: the ranges the effect works on; the others pass by it.
    bands: u8,
    split: Ramp,
    /// Split into ranges: it is heard (an effect that only records leaves the sound alone).
    heard: Ramp,
    band_s: [Smooth; 3],
    iso: Isolator,
    beside: [f32; 2 * SPLIT],
    dry: [f32; 2 * SPLIT],
    rev_lp: OnePole,
    /// Mobius: its voices' phases (cycles).
    osc: [f32; VOICES],
    pub ms: f64,
    pub depth: f64,
    pub on: bool,
    pub channel: u8,
    pub part: u8,
    /// Set by the core: part selected but no stems on the deck.
    pub needs_stems: bool,
    depth_s: Smooth,
    env: Ramp,
    kfade: Ramp,
    ring: Ring,
    rev: Reverb,
    shifter: Shifter,
    /// Pitch: off its centre.
    shifting: Ramp,
    ap: [Line; 4],
    ap_len: [usize; 2],
    delay_s: f64,
    delay_init: bool,
    fb_lp: OnePole,
    fb_hp: OnePole,
    wow: Wow,
    /// Keeps the bass out of the reverb.
    rev_hp: OnePole,
    /// Beat position the unit runs on (follows the clock; free running without a grid).
    phase: f64,
    phase_ok: bool,
    svf: Svf,
    svf1: Svf,
    nsvf: Svf,
    ph: [[f32; 2]; 6],
    ph_last: [f32; 2],
    fl_last: [f32; 2],
    rng: Rng,
    gate: f32,
    roll: Roll,
    brake: Brake,
    helix: Helix,
    quiet: f32,
    tail: bool,
    /// Last block's clock and effect time (snapshot).
    clock: Clock,
    time_frames: f64,
    /// Processed this block (the core's bookkeeping).
    pub processed: bool,
}

impl FxUnit {
    pub fn new(index: usize, sample_rate: u32) -> FxUnit {
        let sr = sample_rate as f32;
        let k = sr / 48000.0;
        let ap_len = [(337.0 * k) as usize, (241.0 * k) as usize];
        FxUnit {
            sr,
            index,
            kind: FxKind::Echo,
            next_kind: None,
            beats_by: std::array::from_fn(|i| FxKind::from_index(i).default_beats()),
            param_by: [0.5; FX_KINDS],
            param_s: Smooth::new(0.5, sr, 20.0),
            quantize: true,
            tempo: 0.0,
            bands: ALL_BANDS,
            split: Ramp::new(sr, FADE_MS),
            heard: Ramp::new(sr, FADE_MS),
            band_s: [Smooth::new(1.0, sr, 8.0); 3],
            iso: Isolator::new(sr),
            beside: [0.0; 2 * SPLIT],
            dry: [0.0; 2 * SPLIT],
            rev_lp: OnePole::new(20000.0, sr),
            osc: [0.0; VOICES],
            ms: 0.0,
            depth: 0.5,
            on: false,
            channel: if index == 1 { 1 } else if index < FX_UNITS - 1 { MASTER } else { 0 },
            part: 0,
            needs_stems: false,
            depth_s: Smooth::new(0.5, sr, 20.0),
            env: Ramp::new(sr, FADE_MS),
            kfade: {
                let mut r = Ramp::new(sr, FADE_MS);
                r.v = 1.0;
                r.target = 1.0;
                r
            },
            ring: Ring::new(if sample_rate > 50_000 { 2 * RING_FRAMES } else { RING_FRAMES }),
            rev: Reverb::new(sr),
            shifter: Shifter::new(sr),
            shifting: Ramp::new(sr, FADE_MS),
            ap: [Line::new(ap_len[0] + 2), Line::new(ap_len[1] + 2), Line::new(ap_len[0] + 2), Line::new(ap_len[1] + 2)],
            ap_len,
            delay_s: 0.0,
            delay_init: false,
            fb_lp: OnePole::new(7000.0, sr),
            fb_hp: OnePole::new(120.0, sr),
            wow: Wow::new(0.6, sr),
            rev_hp: OnePole::new(170.0, sr),
            phase: 0.0,
            phase_ok: false,
            svf: Svf::new(1000.0, 0.8, sr),
            svf1: Svf::new(1000.0, 0.54, sr),
            nsvf: Svf::new(1000.0, 1.5, sr),
            ph: [[0.0; 2]; 6],
            ph_last: [0.0; 2],
            fl_last: [0.0; 2],
            rng: Rng::new(0x9E37_79B9 ^ (index as u32 * 7919)),
            gate: 1.0,
            roll: Roll::default(),
            brake: Brake::default(),
            helix: Helix::default(),
            quiet: 0.0,
            tail: false,
            clock: Clock::free(sr as f64),
            time_frames: 0.0,
            processed: false,
        }
    }

    // ------------------------------------------------------------------ controls

    pub fn beats(&self) -> f64 {
        self.beats_by[self.kind.index()]
    }

    pub fn set_kind(&mut self, k: FxKind) {
        let cur = self.next_kind.unwrap_or(self.kind);
        if k == cur {
            return;
        }
        if self.env.v == 0.0 && !self.tail && !self.on {
            self.switch_to(k);
        } else {
            self.next_kind = Some(k);
            self.kfade.target = 0.0;
        }
    }

    fn switch_to(&mut self, k: FxKind) {
        self.kind = k;
        self.next_kind = None;
        self.param_s = Smooth::new(self.param_by[k.index()] as f32, self.sr, 20.0);
        self.rev_lp.reset();
        self.ms = self.ms.min(k.max_ms());
        self.ring.reset_valid();
        self.rev.clear();
        for l in self.ap.iter_mut() {
            l.clear();
        }
        self.shifter.reset();
        self.svf.reset();
        self.svf1.reset();
        self.rev_hp.reset();
        self.nsvf.reset();
        self.ph = [[0.0; 2]; 6];
        self.ph_last = [0.0; 2];
        self.fl_last = [0.0; 2];
        self.fb_lp.reset();
        self.fb_hp.reset();
        self.roll = Roll::default();
        self.brake = Brake::default();
        self.helix = Helix::default();
        self.delay_init = false;
        self.tail = false;
        self.quiet = 0.0;
        self.kfade.target = 1.0;
    }

    pub fn set_beats(&mut self, beats: f64) {
        let k = self.next_kind.unwrap_or(self.kind).index();
        let b = beats.abs().clamp(1.0 / 64.0, 64.0);
        self.beats_by[k] = if beats < 0.0 && FxKind::from_index(k) == FxKind::Mobius { -b } else { b };
        self.ms = 0.0;
    }

    pub fn beat_step(&mut self, dir: i8) {
        let k = self.next_kind.unwrap_or(self.kind);
        let b = step_in(k.beat_list(), self.beats_by[k.index()], dir);
        self.set_beats(b);
    }

    pub fn set_ms(&mut self, ms: f64) {
        self.ms = if ms > 0.0 { ms.clamp(1.0, self.next_kind.unwrap_or(self.kind).max_ms()) } else { 0.0 };
    }

    pub fn set_depth(&mut self, v: f64) {
        self.depth = v.clamp(0.0, 1.0);
        self.depth_s.set(self.depth as f32);
    }

    /// The second knob of the effect chosen.
    pub fn set_param(&mut self, v: f64) {
        let k = self.next_kind.unwrap_or(self.kind);
        self.param_by[k.index()] = v.clamp(0.0, 1.0);
        if k == self.kind {
            self.param_s.set(v.clamp(0.0, 1.0) as f32);
        }
    }

    pub fn set_bands(&mut self, bands: u8) {
        self.bands = if bands & ALL_BANDS == 0 { ALL_BANDS } else { bands & ALL_BANDS };
        for (i, s) in self.band_s.iter_mut().enumerate() {
            s.set((self.bands >> i & 1) as f32);
        }
    }

    pub fn set_on(&mut self, on: bool) {
        // Without a grid to follow (quantize off, a tapped tempo, a track without one) it counts from here.
        if on && !self.on && (!self.quantize || !self.clock.locked) {
            self.phase = 0.0;
        }
        self.on = on;
    }

    /// Wants processing this block: on, fading, a tail ringing, or armed (capture effects keep
    /// recording the dry signal so a roll / brake / helix can start on the last beat).
    pub fn wants_process(&self) -> bool {
        self.on || self.env.v > 0.0 || self.tail || self.kind.captures() || self.next_kind.is_some() || self.split.v > 0.0
    }

    /// Audible right now (on, fading, or a tail ringing).
    pub fn audible(&self) -> bool {
        self.on || self.env.v > 0.0 || self.tail
    }

    pub fn snap(&self) -> FxSnap {
        let kind = self.next_kind.unwrap_or(self.kind);
        FxSnap {
            kind,
            beats: self.beats_by[kind.index()],
            ms: self.ms,
            depth: self.depth,
            on: self.on,
            channel: self.channel,
            part: self.part,
            active: self.audible(),
            needs_stems: self.needs_stems,
            bpm: self.clock.bpm,
            time_ms: self.time_frames / self.sr as f64 * 1000.0 * if self.clock.bpf > 0.0 { 1.0 } else { 0.0 },
            locked: self.clock.locked,
        }
    }

    // ------------------------------------------------------------------ processing

    /// Process `n` frames of `buf` (interleaved stereo) in place, on `clock`: the whole sound, or the ranges chosen
    /// with the others passing by.
    pub fn process(&mut self, buf: &mut [f32], n: usize, clock: Clock) {
        self.processed = true;
        let clock = if self.tempo > 0.0 {
            Clock { beat: f64::NAN, bpf: self.tempo / 60.0 / self.sr as f64, bpm: self.tempo, locked: false }
        } else {
            clock
        };
        let part = self.bands != ALL_BANDS && (self.audible() || self.kind.captures());
        self.split.target = part as u8 as f32;
        if self.split.v == 0.0 {
            if !part {
                self.heard.v = if self.audible() { 1.0 } else { 0.0 };
                return self.run(buf, n, clock);
            }
            self.iso.reset();
        }
        let mut done = 0;
        while done < n {
            let m = (n - done).min(SPLIT);
            let x = &mut buf[2 * done..2 * (done + m)];
            self.heard.target = if self.audible() { 1.0 } else { 0.0 };
            let live = self.heard.v < 1.0 || self.heard.target < 1.0;
            if live {
                self.dry[..2 * m].copy_from_slice(x);
            }
            for (fr, by) in x.chunks_exact_mut(2).zip(self.beside.chunks_exact_mut(2)) {
                let s = self.split.next();
                let g = [self.band_s[0].next(), self.band_s[1].next(), self.band_s[2].next()];
                for c in 0..2 {
                    let (l, mid, h) = self.iso.split(c, fr[c]);
                    by[c] = s * (l * (1.0 - g[0]) + mid * (1.0 - g[1]) + h * (1.0 - g[2]));
                    fr[c] = fr[c] * (1.0 - s) + s * (l * g[0] + mid * g[1] + h * g[2]);
                }
            }
            self.run(x, m, Clock { beat: clock.beat + done as f64 * clock.bpf, ..clock });
            crate::simd::add(x, &self.beside[..2 * m]);
            if live {
                for (y, x) in x.chunks_exact_mut(2).zip(self.dry.chunks_exact(2)) {
                    let g = self.heard.next();
                    for c in 0..2 {
                        y[c] = if g == 0.0 { x[c] } else { x[c] + (y[c] - x[c]) * g };
                    }
                }
            }
            done += m;
        }
    }

    fn run(&mut self, buf: &mut [f32], n: usize, clock: Clock) {
        let bpf = if clock.bpf.is_finite() && clock.bpf > 0.0 { clock.bpf } else { 2.0 / self.sr as f64 };
        self.clock = Clock { bpf, ..clock };
        // Follow the clock's beat: jump when far (seek, new deck), else pull in over ~50 ms.
        if clock.locked && clock.beat.is_finite() && self.quantize {
            let err = clock.beat - self.phase;
            if !self.phase_ok || err.abs() > 0.25 || (self.env.v == 0.0 && !self.tail) {
                self.phase = clock.beat;
                self.phase_ok = true;
            } else {
                self.phase += err * (n as f64 / (0.05 * self.sr as f64)).min(1.0);
            }
        }
        // (Before the time is read: the new effect's first block used to run at the old one's.)
        if let Some(k) = self.next_kind.filter(|_| self.kfade.v == 0.0) {
            self.switch_to(k);
        }
        let beats = self.beats();
        // What the ring can hold; an effect that only moves in a cycle takes as long as it likes. (Everything used to stop at
        // half the ring, 5.5 s: 16 beats at 128 BPM is 7.5.)
        let max_t = if self.kind.cycles() || self.kind == FxKind::Reverb { f64::MAX } else { (self.ring.len() - 8192) as f64 };
        let mut size = beats.abs();
        while size / bpf > max_t {
            size *= 0.5;
        }
        let t = if self.ms > 0.0 { self.ms * 0.001 * self.sr as f64 } else { size / bpf };
        let t = t.clamp(16.0, max_t);
        self.time_frames = t;
        self.env.target = if self.on && self.next_kind.is_none() { 1.0 } else { 0.0 };
        // Idle capture effect: just record the dry signal (armed).
        if !self.on && self.env.v == 0.0 && !self.tail && self.next_kind.is_none() && !self.roll.active && !self.brake.active {
            if self.kind.captures() && self.helix.phase != HelixPhase::Released {
                for f in 0..n {
                    let g = if self.kind == FxKind::Helix { edge(&self.ring, self.sr) } else { 1.0 };
                    self.ring.write(buf[2 * f] * g, buf[2 * f + 1] * g);
                }
                self.helix = Helix::default();
            }
            self.phase += n as f64 * bpf;
            return;
        }
        // An insert coming on again: what its delay line and filters held is from another place in the track.
        if self.on && self.env.v == 0.0 && !self.kind.captures() && !self.kind.has_tail() {
            self.ring.reset_valid();
            self.shifter.reset();
            self.svf.reset();
            self.svf1.reset();
            self.ph = [[0.0; 2]; 6];
            self.ph_last = [0.0; 2];
            self.fl_last = [0.0; 2];
        }
        (0..n).for_each(|_| {
            self.param_s.next();
        });
        let mut peak = 0f32;
        match self.kind {
            FxKind::Echo | FxKind::Delay | FxKind::Spiral => self.echo(buf, n, t, &mut peak),
            FxKind::PingPong => self.ping_pong(buf, n, t, &mut peak),
            FxKind::Reverb => self.reverb(buf, n, t, &mut peak),
            FxKind::Helix | FxKind::Roll | FxKind::TripletRoll | FxKind::VinylBrake => {
                let ctl = Ctl { depth: &mut self.depth_s, env: &mut self.env, kfade: &mut self.kfade };
                let (buf, on, sr) = (&mut buf[..2 * n], self.on, self.sr);
                let fresh = on && self.next_kind.is_none();
                match self.kind {
                    FxKind::Helix => self.helix.run(buf, &mut self.ring, ctl, t, on, sr, &mut peak),
                    FxKind::VinylBrake => self.brake.run(buf, &mut self.ring, ctl, t, fresh, sr),
                    _ => {
                        let time = RollTime { len: t, beats: if self.ms > 0.0 { 0.0 } else { size }, phase: self.phase, bpf };
                        self.roll.run(buf, &mut self.ring, ctl, time, fresh, sr)
                    }
                }
            }
            FxKind::Mobius => self.mobius(buf, n, t, bpf),
            FxKind::Pitch => self.pitch(buf, n),
            FxKind::Flanger | FxKind::Phaser | FxKind::Filter | FxKind::TripletFilter | FxKind::Trans | FxKind::Noise => {
                self.modulated(buf, n, t, bpf)
            }
        }
        for v in buf[..2 * n].iter_mut() {
            *v = flush(*v);
        }
        self.phase += n as f64 * bpf;
        // Tails: done once quiet for a while after OFF.
        if self.kind.has_tail() {
            if self.on || self.env.v > 0.0 {
                self.tail = true;
                self.quiet = 0.0;
            } else if peak < QUIET_PEAK {
                self.quiet += n as f32 / self.sr;
                if self.quiet > QUIET_S {
                    self.tail = false;
                    self.quiet = 0.0;
                    self.delay_init = false;
                    if self.kind != FxKind::Helix {
                        self.ring.reset_valid();
                    }
                    self.helix = Helix::default();
                }
            } else {
                self.quiet = 0.0;
            }
        } else {
            self.tail = false;
        }
    }

    /// [perf] The per-frame step of a delay time glide (`smooth_delay`), worked out once a block.
    fn delay_step(&self, tau_s: f64) -> f64 {
        1.0 - (-1.0 / (tau_s * self.sr as f64)).exp()
    }

    #[inline]
    fn smooth_delay(&mut self, t: f64, k: f64) {
        if !self.delay_init {
            self.delay_s = t;
            self.delay_init = true;
        }
        self.delay_s += (t - self.delay_s) * k;
    }

    /// The second knob of the echoes: left the repeats darken faster, right they thin out.
    fn tone(&mut self, bright: f32) {
        let p = self.param_s.value - 0.5;
        self.fb_lp.set(bright * 2f32.powf(4.0 * p), self.sr);
        self.fb_hp.set(120.0 * 2f32.powf(8.0 * p.max(0.0)), self.sr);
    }

    fn echo(&mut self, buf: &mut [f32], n: usize, t: f64, peak: &mut f32) {
        let kind = self.kind;
        let step = self.delay_step(if kind == FxKind::Spiral { 0.3 } else { 0.06 });
        // Echo and Spiral are tape: each repeat a little darker, rounder and unsteady. Delay is one clean copy.
        let tape = kind != FxKind::Delay;
        self.tone(if tape { 4500.0 } else { 7000.0 });
        let wow = if tape { 0.00022 * self.sr } else { 0.0 };
        for f in 0..n {
            let d = self.depth_s.next();
            let m = self.env.next();
            let kf = self.kfade.next();
            self.smooth_delay(t, step);
            let (fb, level) = match kind {
                FxKind::Echo => (0.25 + 0.55 * d, d),
                FxKind::Delay => (0.12 * d, d),
                _ => (0.55 + 0.4 * d, d), // spiral
            };
            let tap = self.ring.tap((self.delay_s + (wow * self.wow.next()) as f64).max(4.0));
            let mut w = [0f32; 2];
            for c in 0..2 {
                let mut v = self.fb_hp.hp(c, self.fb_lp.lp(c, tap[c]));
                if kind == FxKind::Spiral {
                    // Two all-pass diffusers in the loop smear the repeats into a swirl.
                    for s in 0..2 {
                        let line = &mut self.ap[2 * c + s];
                        let z = line.read(self.ap_len[s]);
                        let u = v + 0.5 * z;
                        line.push(u);
                        v = z - 0.5 * u;
                    }
                }
                if tape {
                    v = warm(1.4 * v) / 1.4;
                }
                w[c] = buf[2 * f + c] * m * kf + v * fb;
            }
            self.ring.write(w[0], w[1]);
            for c in 0..2 {
                let wet = tap[c] * level * kf;
                *peak = peak.max(tap[c].abs());
                buf[2 * f + c] += wet;
            }
        }
    }

    fn ping_pong(&mut self, buf: &mut [f32], n: usize, t: f64, peak: &mut f32) {
        let step = self.delay_step(0.06);
        self.tone(4500.0);
        let wow = 0.00022 * self.sr;
        for f in 0..n {
            let d = self.depth_s.next();
            let m = self.env.next();
            let kf = self.kfade.next();
            self.smooth_delay(t, step);
            let fb = 0.4 + 0.45 * d;
            let tap = self.ring.tap((self.delay_s + (wow * self.wow.next()) as f64).max(4.0));
            let mono = 0.5 * (buf[2 * f] + buf[2 * f + 1]) * m * kf;
            // Left line feeds the right one and back: L, R, L, R ... (fb per bounce).
            let l = warm(1.4 * self.fb_hp.hp(0, self.fb_lp.lp(0, tap[1]))) / 1.4;
            let r = warm(1.4 * self.fb_hp.hp(1, self.fb_lp.lp(1, tap[0]))) / 1.4;
            self.ring.write(mono + fb * l, fb * r);
            *peak = peak.max(tap[0].abs()).max(tap[1].abs());
            buf[2 * f] += tap[0] * d * kf;
            buf[2 * f + 1] += tap[1] * d * kf;
        }
    }

    fn reverb(&mut self, buf: &mut [f32], n: usize, t: f64, peak: &mut f32) {
        // Beat time sets the decay (RT60), the knob the amount.
        let rt = (t / self.sr as f64).clamp(0.4, 10.0) as f32;
        self.rev.set(rt, 0.35);
        // The second knob filters what goes in: left the highs away, right the lows.
        let p = self.param_s.value - 0.5;
        self.rev_hp.set(170.0 * 2f32.powf(9.0 * p.max(0.0)), self.sr);
        self.rev_lp.set(20000.0 * 2f32.powf(11.0 * p.min(0.0)), self.sr);
        // [perf] The reverb takes its frames sixteen at a time; the controls go along beside them.
        let mut wet = [0f32; 2 * REV_RUN];
        let mut gain = [(0f32, 0f32); REV_RUN];
        for buf in buf[..2 * n].chunks_mut(2 * REV_RUN) {
            for ((x, w), g) in buf.chunks_exact(2).zip(wet.chunks_exact_mut(2)).zip(&mut gain) {
                let d = self.depth_s.next();
                let m = self.env.next();
                let kf = self.kfade.next();
                let (l, r) = (self.rev_lp.lp(0, x[0]), self.rev_lp.lp(1, x[1]));
                (w[0], w[1]) = (self.rev_hp.hp(0, l) * m * kf, self.rev_hp.hp(1, r) * m * kf);
                *g = (d, kf);
            }
            if buf.len() == wet.len() {
                self.rev.run(&mut wet);
            } else {
                for w in wet[..buf.len()].chunks_exact_mut(2) {
                    w.copy_from_slice(&self.rev.tick(w[0], w[1]));
                }
            }
            *peak = peak.max(crate::simd::peak(&wet[..buf.len()]));
            for ((x, w), (d, kf)) in buf.chunks_exact_mut(2).zip(wet.chunks_exact(2)).zip(&gain) {
                x[0] += w[0] * d * 1.4 * kf;
                x[1] += w[1] * d * 1.4 * kf;
            }
        }
    }

    fn pitch(&mut self, buf: &mut [f32], n: usize) {
        let mut last = (f32::NAN, 1.0);
        for f in 0..n {
            let d = self.depth_s.next();
            if last.0 != d {
                last = (d, 2f64.powf((d as f64 - 0.5) * 24.0 / 12.0)); // [perf] (only while the knob moves)
            }
            // The centre is the live sound itself, not a delayed one.
            self.shifting.target = if (d - 0.5).abs() < 0.004 { 0.0 } else { 1.0 };
            let m = self.env.next() * self.kfade.next() * self.shifting.next();
            let x = [buf[2 * f], buf[2 * f + 1]];
            let y = self.shifter.tick(x[0], x[1], last.1);
            for c in 0..2 {
                buf[2 * f + c] = x[c] + (y[c] - x[c]) * m;
            }
        }
    }

    /// An endless scale: voices an octave apart climb together (or fall), quiet at both ends of their way, so it never
    /// arrives. One octave per beat value. The second knob goes from a pure tone to a buzzing one.
    fn mobius(&mut self, buf: &mut [f32], n: usize, t: f64, bpf: f64) {
        let period = (t * bpf).max(1e-3) * self.beats().signum();
        let edge = self.param_s.value;
        let (mut amp, mut hz) = ([0f32; VOICES], [0f32; VOICES]);
        for f in 0..n {
            if f % 16 == 0 {
                let c = (self.phase + f as f64 * bpf) / period;
                for v in 0..VOICES {
                    let p = (v as f64 + c).rem_euclid(VOICES as f64) as f32;
                    let x = (p - 0.45 * VOICES as f32) / 1.7;
                    // (To nothing at both ends, where a voice goes from the top back to the bottom.)
                    amp[v] = (-0.5 * x * x).exp() * smoothstep(p.min(VOICES as f32 - p).min(1.0));
                    hz[v] = LOWEST * 2f32.powf(p) / self.sr;
                }
            }
            let d = self.depth_s.next();
            let m = self.env.next() * self.kfade.next();
            let mut y = 0f32;
            for v in 0..VOICES {
                let o = &mut self.osc[v];
                *o += hz[v];
                *o -= (*o >= 0.5) as u8 as f32;
                // A parabola is a sine to within 6 % of its harmonics.
                let s = 8.0 * *o * (1.0 - 2.0 * o.abs());
                // (High voices stay plain: their harmonics would fold back.)
                let e = edge * (1.0 - hz[v] * 8.0).max(0.0);
                y += amp[v] * (s + (warm(3.0 * s) - s + 0.5 * s * s - 0.25) * e);
            }
            let y = y * 0.12 * d * m;
            buf[2 * f] += y;
            buf[2 * f + 1] += y;
        }
    }

    /// LFO-driven inserts: flanger, phaser, filter sweep, trans gate, noise sweep.
    fn modulated(&mut self, buf: &mut [f32], n: usize, t: f64, bpf: f64) {
        let sr = self.sr;
        let period = (t * bpf).max(1e-3); // beats per LFO cycle
        let gate_k = 1.0 - (-1.0 / (0.0012 * sr)).exp();
        let p = self.param_s.value;
        let side = 0.5 * p as f64; // flanger, phaser: how far right runs behind left (0 = mono, half a turn = widest)
        let oct = 2f32.powf(4.0 * p - 2.0); // filter, noise: where the sweep lies
        let mut lfo = [0f32; 2]; // (right a quarter turn behind left: flanger and phaser turn in the stereo field)
        let mut lfo_step = [0f32; 2]; // (flanger: its delay glides between the LFO's points)
        let mut ap_a = [0f32; 2];
        let wave = |ph: f64| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * ph).cos()) as f32;
        for f in 0..n {
            let d = self.depth_s.next();
            let m = self.env.next() * self.kfade.next();
            let ph = ((self.phase + f as f64 * bpf) / period).rem_euclid(1.0);
            if f % 16 == 0 {
                lfo = [wave(ph), wave(ph - side)];
                match self.kind {
                    FxKind::Flanger => {
                        let next = ph + 16.0 * bpf / period;
                        lfo_step = [(wave(next) - lfo[0]) / 16.0, (wave(next - side) - lfo[1]) / 16.0];
                    }
                    FxKind::Phaser => {
                        ap_a = lfo.map(|l| {
                            let tn = (std::f32::consts::PI * 200.0 * (4000.0f32 / 200.0).powf(l) / sr).tan();
                            (tn - 1.0) / (tn + 1.0)
                        });
                    }
                    FxKind::Filter | FxKind::TripletFilter => {
                        let low = 200.0 * oct;
                        let fc = low * (14000.0 / low).powf(lfo[0]);
                        self.svf.set(fc, 1.3 + 5.0 * d, sr);
                        self.svf1.set(fc, 0.54, sr);
                    }
                    FxKind::Noise => {
                        let fc = 400.0 * oct.sqrt() * (9000.0f32 / 400.0).powf(lfo[0]);
                        self.nsvf.set(fc, 1.5, sr);
                    }
                    _ => {}
                }
            }
            match self.kind {
                FxKind::Flanger => {
                    let dl = |c: usize| ((0.0003 + 0.0045 * (lfo[c] + lfo_step[c] * (f % 16) as f32)) as f64 * sr as f64).max(1.0);
                    let fb = 0.8 * d;
                    let x = [buf[2 * f], buf[2 * f + 1]];
                    let tap = [self.ring.tap_or(dl(0), x)[0], self.ring.tap_or(dl(1), x)[1]];
                    self.ring.write(x[0] + fb * warm(self.fl_last[0]), x[1] + fb * warm(self.fl_last[1]));
                    self.fl_last = [flush(tap[0]), flush(tap[1])];
                    let mm = m * (0.5 + 0.5 * d);
                    for c in 0..2 {
                        let wet = 0.5 * (x[c] + tap[c]);
                        buf[2 * f + c] = x[c] + (wet - x[c]) * mm;
                    }
                }
                FxKind::Phaser => {
                    let fb = 0.75 * d;
                    for c in 0..2 {
                        let ap_a = ap_a[c];
                        let x = buf[2 * f + c];
                        let mut v = x + fb * warm(self.ph_last[c]);
                        for s in 0..6 {
                            let z = self.ph[s][c];
                            let y = ap_a * v + z;
                            self.ph[s][c] = flush(v - ap_a * y);
                            v = y;
                        }
                        self.ph_last[c] = flush(v);
                        let wet = 0.5 * (x + v);
                        buf[2 * f + c] = x + (wet - x) * m * (0.5 + 0.5 * d);
                    }
                }
                FxKind::Filter | FxKind::TripletFilter => {
                    for c in 0..2 {
                        let x = buf[2 * f + c];
                        let first = self.svf1.tick(c, x).low;
                        let lp = warm(self.svf.tick(c, first).low);
                        buf[2 * f + c] = x + (lp - x) * m;
                    }
                }
                FxKind::Trans => {
                    let open = ph < 0.1 + 0.8 * p as f64; // (the second knob: how long it stays open)
                    let tg = if open { 1.0 } else { 1.0 - d };
                    self.gate += (tg - self.gate) * gate_k;
                    let g = 1.0 - m + m * self.gate;
                    buf[2 * f] *= g;
                    buf[2 * f + 1] *= g;
                }
                FxKind::Noise => {
                    let a = self.rng.next();
                    let b = self.rng.next();
                    let nl = self.nsvf.tick(0, a).band;
                    let nr = self.nsvf.tick(1, b).band;
                    let lvl = 0.35 * d * m;
                    buf[2 * f] += nl * lvl;
                    buf[2 * f + 1] += nr * lvl;
                }
                _ => {}
            }
        }
    }
}

/// A recording that starts fades in over 10 ms: played back whole, its edge would click.
#[inline]
pub(super) fn edge(ring: &Ring, sr: f32) -> f32 {
    smoothstep(ring.valid as f32 / (0.010 * sr))
}
