//! [fx] One Beat FX unit: effect, beat time, level/depth, ON, channel and stem part.
//!
//! Processing is in place on interleaved stereo. Two families:
//! - **send** effects (echo, ping pong, delay, spiral, reverb, helix): `y = x + wet`. ON/OFF ramps
//!   the *input* to the effect, so the tail keeps ringing after OFF and decays by itself.
//! - **insert** effects (flanger, phaser, filter, roll, trans, pitch, vinyl brake, noise): a
//!   dry/wet crossfade, ramped over `FADE_MS`.
//!
//! Switching the effect while it plays fades the unit out, swaps, and fades back in.

use super::delays::{Ctl as EchoCtl, Delays, Voice};
use super::kit::{flush, smoothstep, OnePole, Ramp, Ring, Shifter, REV_RUN};
use super::modulation::{Beat, Modulation};
use super::pump::Pulse;
use super::reverb::Reverb;
use super::time::{Brake, Ctl, Helix, HelixPhase, Roll, RollTime};
use super::{step_in, Clock, FxKind, FxSnap, ALL_BANDS, FX_KINDS, FX_UNITS, MASTER};
use crate::dsp::{Isolator, Smooth};

/// On/off and effect-switch ramps.
pub const FADE_MS: f32 = 10.0;
/// Delay ring: 2^19 frames (10.9 s at 48 kHz), twice that at 88.2 and 96 kHz: 16 beats down to 88 BPM. Slower still,
/// a time in beats halves until it fits, so it stays on the grid.
pub const RING_FRAMES: usize = 1 << 19;
/// Frames the frequency ranges are split in at a time.
const SPLIT: usize = 256;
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
    /// Moving to another channel or stem: what rings goes down here and comes up there (other effects, a fader or an EQ
    /// lie between: it was a step).
    place: Ramp,
    band_s: [Smooth; 3],
    iso: Isolator,
    beside: [f32; 2 * SPLIT],
    dry: [f32; 2 * SPLIT],
    rev_lp: OnePole,
    pub ms: f64,
    pub depth: f64,
    pub on: bool,
    pub channel: u8,
    /// The channel it is going to: what goes in fades out first (10 ms), so the move puts no edge into a tail.
    next_channel: Option<u8>,
    /// The same for the stem part.
    next_part: Option<u8>,
    /// Echo out onto the next track: beats per frame of the deck now heard (0 = its own clock). Set by the mixer each
    /// block, only while this unit's own channel has left the mix (`Core::echo_follow`).
    pub follow_bpf: f64,
    /// Reverb: how far the track may step back (0 under a held pad), as of the last frames.
    rev_open: f32,
    pub part: u8,
    /// Set by the core: part selected but no stems on the deck.
    pub needs_stems: bool,
    depth_s: Smooth,
    env: Ramp,
    kfade: Ramp,
    ring: Ring,
    rev: Reverb,
    /// The reverb's way out (`clean.rs`).
    rev_out: super::clean::Wet,
    shifter: Shifter,
    delays: Delays,
    /// Pitch: off its centre.
    shifting: Ramp,
    delay_s: f64,
    delay_init: bool,
    /// Keeps the bass out of the reverb.
    rev_hp: OnePole,
    /// Beat position the unit runs on (follows the clock; free running without a grid).
    phase: f64,
    phase_ok: bool,
    /// Flanger, phaser, filters, trans, noise, mobius.
    modulation: Modulation,
    /// Pump and step gate.
    pulse: Pulse,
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
    /// Last heard on stems inside a deck, before its fader (the core's bookkeeping too).
    pub in_lane: bool,
    /// The deck's gain it was heard at there.
    pub lane_gain: f32,
    /// Coming up again on the deck's channel after a lane before the stretcher.
    pub rise: f32,
}

impl FxUnit {
    pub fn new(index: usize, sample_rate: u32) -> FxUnit {
        let sr = sample_rate as f32;
        FxUnit {
            sr,
            index,
            kind: FxKind::Echo,
            next_kind: None,
            beats_by: std::array::from_fn(|i| FxKind::from_index(i).default_beats()),
            param_by: std::array::from_fn(|i| FxKind::from_index(i).default_param()),
            param_s: Smooth::new(0.5, sr, 20.0),
            quantize: true,
            tempo: 0.0,
            bands: ALL_BANDS,
            split: Ramp::new(sr, FADE_MS),
            heard: Ramp::new(sr, FADE_MS),
            place: {
                let mut r = Ramp::new(sr, FADE_MS);
                (r.v, r.target) = (1.0, 1.0);
                r
            },
            band_s: [Smooth::new(1.0, sr, 8.0); 3],
            iso: Isolator::new(sr),
            beside: [0.0; 2 * SPLIT],
            dry: [0.0; 2 * SPLIT],
            rev_lp: OnePole::new(20000.0, sr),
            ms: 0.0,
            depth: 0.5,
            on: false,
            channel: if index == 1 { 1 } else if index < FX_UNITS - 1 { MASTER } else { 0 },
            next_channel: None,
            next_part: None,
            rev_open: 1.0,
            follow_bpf: 0.0,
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
            ring: Ring::new(if sr > 50000.0 { 2 * RING_FRAMES } else { RING_FRAMES }),
            rev: Reverb::new(sr),
            rev_out: super::clean::Wet::new(sr),
            shifter: Shifter::new(sr),
            delays: Delays::new(sr, 0x51ED_270B ^ (index as u32 * 104_729)),
            shifting: Ramp::new(sr, FADE_MS),
            delay_s: 0.0,
            delay_init: false,
            rev_hp: OnePole::new(170.0, sr),
            phase: 0.0,
            phase_ok: false,
            modulation: Modulation::new(sr, 0x9E37_79B9 ^ (index as u32 * 7919)),
            pulse: Pulse::new(sr),
            roll: Roll::default(),
            brake: Brake::default(),
            helix: Helix::default(),
            quiet: 0.0,
            tail: false,
            clock: Clock::free(sr as f64),
            time_frames: 0.0,
            processed: false,
            in_lane: false,
            lane_gain: 1.0,
            rise: 1.0,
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
        self.rev_out.reset();
        self.delays.reset();
        self.shifter.reset();
        self.modulation.reset();
        self.pulse.reset();
        self.rev_hp.reset();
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
        self.beats_by[k] = if beats < 0.0 && FxKind::from_index(k).endless() { -b } else { b };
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

    /// [units]
    pub fn bands(&self) -> u8 {
        self.bands
    }
    pub fn steps(&self) -> u8 {
        self.pulse.steps
    }

    /// The step gate's pattern (bit 0 = the first of its eight steps).
    pub fn set_steps(&mut self, pattern: u8) {
        self.pulse.steps = pattern;
    }

    /// Freeze. Reverb: hold the tail that is ringing now as an endless pad. Echo, Ping Pong, Delay: hold the loop as it
    /// is, repeating unchanged. LEVEL/DEPTH stays its volume. Only with something to hold; on any other effect nothing
    /// happens. Letting go always lets go.
    pub fn set_freeze(&mut self, on: bool) {
        let can = self.next_kind.is_none() && self.audible();
        self.rev.set_freeze(on && can && self.kind == FxKind::Reverb);
        self.delays.set_freeze(on && can && matches!(self.kind, FxKind::Echo | FxKind::PingPong | FxKind::Delay));
    }
    pub fn frozen(&self) -> bool {
        self.rev.frozen() || self.delays.frozen()
    }

    pub fn set_bands(&mut self, bands: u8) {
        self.bands = if bands & ALL_BANDS == 0 { ALL_BANDS } else { bands & ALL_BANDS };
        for (i, s) in self.band_s.iter_mut().enumerate() {
            s.set((self.bands >> i & 1) as f32);
        }
    }

    /// Move to another channel. A tail goes along and rings on there; what goes in changes over a short fade.
    pub fn set_channel(&mut self, channel: u8) {
        if channel == self.channel {
            self.next_channel = None;
        } else if self.may_move() {
            (self.channel, self.next_channel) = (channel, None);
            self.moved();
        } else {
            self.next_channel = Some(channel);
        }
    }

    /// Choose the stem part, the same way.
    pub fn set_part(&mut self, part: u8) {
        if part == self.part {
            self.next_part = None;
        } else if self.may_move() {
            (self.part, self.next_part) = (part, None);
            self.moved();
        } else {
            self.next_part = Some(part);
        }
    }

    /// Nothing of the sound it is on goes through it: neither into the effect nor through the frequency ranges.
    fn may_move(&self) -> bool {
        self.env.v == 0.0 && (self.split.v == 0.0 || self.heard.v == 0.0) && (!self.tail || self.place.v == 0.0)
    }

    /// On another sound now: what a roll, a brake or a helix has recorded belongs to the one before. (A roll pad on deck 2
    /// right after one on deck 1 repeated a piece of deck 1.)
    fn moved(&mut self) {
        self.in_lane = false;
        self.iso.reset();
        // (A helix let go and ringing takes nothing in: it rings on.)
        if self.kind.captures() && (self.kind != FxKind::Helix || self.on || !self.audible()) {
            self.ring.reset_valid();
            self.helix = Helix::default();
            self.roll = Roll::default();
            self.brake = Brake::default();
        }
    }

    /// Before a block is routed: a channel move whose fade is done happens here (never in the middle of a block: the
    /// unit would run twice in it).
    pub fn begin_block(&mut self) {
        self.processed = false;
        if let Some(ch) = self.next_channel.filter(|_| self.may_move()) {
            (self.channel, self.next_channel) = (ch, None);
            self.moved();
        }
        if let Some(part) = self.next_part.filter(|_| self.may_move()) {
            (self.part, self.next_part) = (part, None);
            self.moved();
        }
    }

    /// What it works on has only now begun: from nothing, as when it is switched on.
    pub fn fade_in(&mut self) {
        self.env.v = 0.0;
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
        self.on || self.env.v > 0.0 || self.tail || self.kind.captures() || self.next_kind.is_some() || self.next_channel.is_some() || self.next_part.is_some() || self.split.v > 0.0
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
            channel: self.next_channel.unwrap_or(self.channel),
            part: self.next_part.unwrap_or(self.part),
            active: self.audible(),
            needs_stems: self.needs_stems,
            bpm: self.clock.bpm,
            time_ms: self.time_frames / self.sr as f64 * 1000.0 * if self.clock.bpf > 0.0 { 1.0 } else { 0.0 },
            locked: self.clock.locked,
            param: self.param_by[kind.index()],
            bands: self.bands,
            quantize: self.quantize,
            tempo: self.tempo,
        }
    }

    // ------------------------------------------------------------------ processing

    /// Process `n` frames of `buf` (interleaved stereo) in place, on `clock`: the whole sound, or the ranges chosen
    /// with the others passing by.
    pub fn process(&mut self, buf: &mut [f32], n: usize, clock: Clock) {
        if !self.tail {
            self.place.v = 1.0;
        }
        let moving = self.next_channel.is_some() || self.next_part.is_some();
        self.place.target = if moving && self.tail { 0.0 } else { 1.0 };
        if self.place.v == 1.0 && self.place.target == 1.0 {
            return self.work(buf, n, clock);
        }
        let mut done = 0;
        while done < n {
            let m = (n - done).min(SPLIT);
            let mut dry = [0f32; 2 * SPLIT];
            let x = &mut buf[2 * done..2 * (done + m)];
            dry[..2 * m].copy_from_slice(x);
            self.work(x, m, Clock { beat: clock.beat + done as f64 * clock.bpf, ..clock });
            for (y, x) in x.chunks_exact_mut(2).zip(dry.chunks_exact(2)) {
                let g = self.place.next();
                y[0] = x[0] + (y[0] - x[0]) * g;
                y[1] = x[1] + (y[1] - x[1]) * g;
            }
            done += m;
        }
    }

    fn work(&mut self, buf: &mut [f32], n: usize, clock: Clock) {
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
            let moving = self.next_channel.is_some() || self.next_part.is_some();
            self.heard.target = if self.audible() && !moving { 1.0 } else { 0.0 };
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
        let mut t = if self.ms > 0.0 { self.ms * 0.001 * self.sr as f64 } else { size / bpf };
        // Echoing out onto another track: the repeats take that track's beat, at the half or double nearest to what they
        // had (120 onto 90 goes to 90's; 140 onto 70 stays as it is). The echoes cross over to it on two heads: no pitch.
        if self.follow_bpf > 0.0 && self.ms == 0.0 && self.tempo == 0.0 && matches!(self.kind, FxKind::Echo | FxKind::PingPong | FxKind::Delay) {
            let k = (self.follow_bpf / bpf).log2().round();
            let to = size / self.follow_bpf * 2f64.powf(k);
            if to.is_finite() && to <= max_t {
                t = to;
            }
        }
        let t = t.clamp(16.0, max_t);
        self.time_frames = t;
        self.env.target = if self.on && self.next_kind.is_none() && self.next_channel.is_none() && self.next_part.is_none() { 1.0 } else { 0.0 };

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
            self.modulation.reset();
            self.pulse.reset();
        }
        (0..n).for_each(|_| {
            self.param_s.next();
        });
        let mut peak = 0f32;
        match self.kind {
            FxKind::Echo => self.echo(Voice::Echo, buf, n, t, &mut peak),
            FxKind::Delay => self.echo(Voice::Delay, buf, n, t, &mut peak),
            FxKind::Spiral => self.echo(Voice::Spiral, buf, n, t, &mut peak),
            FxKind::PingPong => self.echo(Voice::PingPong, buf, n, t, &mut peak),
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
            FxKind::Pitch => self.pitch(buf, n),
            FxKind::Pump | FxKind::Gate => {
                let at = Beat { beat: self.phase, bpf, period: (t * bpf).max(1e-3) };
                let bass = self.bands == 1;
                self.pulse.process(self.kind, &mut buf[..2 * n], n, at, self.param_s.target, bass, &mut self.depth_s, &mut self.env, &mut self.kfade)
            }
            FxKind::Flanger | FxKind::Phaser | FxKind::Filter | FxKind::TripletFilter | FxKind::Trans | FxKind::Noise | FxKind::Mobius | FxKind::EndlessPhaser => {
                let period = (t * bpf).max(1e-3).copysign(if self.kind.endless() { beats } else { 1.0 });
                let at = Beat { beat: self.phase, bpf, period };
                self.modulation.process(self.kind, buf, n, at, self.param_s.target, &mut self.depth_s, &mut self.env, &mut self.kfade)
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
                if self.quiet > QUIET_S + if matches!(self.kind, FxKind::Reverb) { 0.0 } else { (t / self.sr as f64) as f32 } {
                    self.tail = false;
                    self.quiet = 0.0;
                    self.delay_init = false;
                    self.delays.reset();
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

    /// Echo, Ping Pong, Delay, Spiral: `delays.rs`.
    fn echo(&mut self, voice: Voice, buf: &mut [f32], n: usize, t: f64, peak: &mut f32) {
        let p = self.param_s.value;
        let (depth, env, kfade) = (&mut self.depth_s, &mut self.env, &mut self.kfade);
        // Natural spillover on FX OFF: stop feeding new dry input and let the delay loop decay at
        // its current LEVEL/DEPTH feedback setting (still bounded by LONGEST = 90s in delays.rs).
        // Spiral's smeared feedback can ring past 15s at high depth; keep a gentle cap only if needed.
        self.delays.end_in(0.0);
        self.delays.run(voice, &mut buf[..2 * n], &mut self.ring, t, voice.tone(p), smoothstep(((p - 0.5).abs() * 20.0).min(1.0)), peak, || {
            let (d, m, kf) = (depth.next(), env.next(), kfade.next());
            // (Delay's knob is its level as it reads; the others come up quicker and cap at unity wet at depth = 1.0.)
            let level = if voice == Voice::Delay { d } else { d * (1.8 - 0.8 * d) };
            EchoCtl { send: m * kf, feedback: voice.feedback(d), level: level * kf }
        });
    }

    fn reverb(&mut self, buf: &mut [f32], n: usize, t: f64, peak: &mut f32) {
        // Beat time sets the decay (RT60), the knob the amount. (The reverb itself: `fx::reverb`.)
        let rt = (t / self.sr as f64).clamp(0.3, 12.0) as f32;
        // The second knob filters what goes in and the room with it: left dark, right thin and airy.
        let p = self.param_s.value - 0.5;
        self.rev.set(rt, 2.0 * p);
        self.rev.set_input(200.0 * 2f32.powf(8.0 * p.max(0.0)), 20000.0 * 2f32.powf(10.0 * p.min(0.0)));
        // The ceiling: 10 kHz as made, opening to 17 kHz with the knob to the airy side.
        self.rev_out.set_ceiling(10000.0 * 2f32.powf(1.6 * p.max(0.0)));
        // [perf] The reverb takes its frames sixteen at a time; the controls go along beside them.
        let mut wet = [0f32; 2 * REV_RUN];
        let mut gain = [(0f32, 0f32); REV_RUN];
        for buf in buf[..2 * n].chunks_mut(2 * REV_RUN) {
            // (A held pad lies over the track as it is: the track only steps back for a room that is taking it in.)
            let open_step = (1.0 - self.rev.held() - self.rev_open) / REV_RUN as f32;
            for ((x, w), g) in buf.chunks_exact(2).zip(wet.chunks_exact_mut(2)).zip(&mut gain) {
                self.rev_open += open_step;
                let open = self.rev_open;
                let d = self.depth_s.next();
                let m = self.env.next();
                let kf = self.kfade.next();
                (w[0], w[1]) = (x[0] * m * kf, x[1] * m * kf);
                // LEVEL/DEPTH: up to the middle the room comes in under the track; from there the track steps back
                // (9 dB at the top) while the room goes on rising, so at full the space has taken over and the whole
                // is no louder. Only while it is on: a tail after OFF rings under the whole track.
                let (wet_g, dry_g) = super::reverb::takeover(d);
                *g = (wet_g * kf, 1.0 - (1.0 - dry_g) * m * kf * open);
            }
            self.rev.process(&mut wet[..buf.len()]);
            *peak = peak.max(crate::simd::peak(&wet[..buf.len()]));
            // (A held pad doesn't step back: it lies over the track as it is.)
            self.rev_out.process(&mut wet[..buf.len()], buf, self.rev_open);
            for ((x, w), (wet_g, dry_g)) in buf.chunks_exact_mut(2).zip(wet.chunks_exact(2)).zip(&gain) {
                x[0] = x[0] * dry_g + w[0] * wet_g;
                x[1] = x[1] * dry_g + w[1] * wet_g;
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
}

/// A recording that starts fades in over 10 ms: played back whole, its edge would click.
#[inline]
pub(super) fn edge(ring: &Ring, sr: f32) -> f32 {
    smoothstep(ring.valid as f32 / (0.010 * sr))
}
