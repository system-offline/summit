//! [build] Build: one knob that builds tension on a whole track and lets go on the beat. One per deck, after EQ and
//! filter, before the colour FX and the fader, so it lives beside both and the Beat FX.
//!
//! **The knob** has its centre in the middle, like every colour knob: off. To the right the sound thins out from below, to
//! the left it closes down from above; the flavor does the rest, more of it the further from the centre.
//!
//! **A pad** can play it too, where no knob is to be had (XDJ-AZ): held down, the build goes up by itself over so many beats
//! (`hold`); let go, it lets go.
//!
//! **The flavors** are different ideas, not one chain with other numbers:
//! - **Lift**: into the air. A hall opens behind, an endless phaser climbs through the music (falls, to the left) and a
//!   band of noise rises with it.
//! - **Echo**: the track dissolves into its own repeats, half a beat apart, then a quarter; dry steps back.
//! - **Roll**: a loop that halves as the knob goes: 1, 1/2, 1/4, 1/8, 1/16 beat, each step on the grid.
//! - **Pump**: keeps its bass and gets rough: the rest breathes with the beat, then twice, then four times a beat, driven.
//!
//! **Letting go** is what makes it: at the next beat the track is back in 5 ms, all of it, 6 ms *before* the beat so
//! that the first kick is untouched, bit for bit but for a tail kept well under it. Two ways to let go: turn the knob home (a
//! quick flick keeps what was built until the beat; a slow way back just undoes it), or `release`, for a button: then the
//! knob, still turned, does nothing until it has been home once. Within the first fifth of a beat it is meant for the
//! beat just gone, and lets go at once; so it does without a grid to trust, or when the deck stops.
//!
//! **Loudness**: what comes out is held to the loudness of what went in (measured roughly as BS.1770 does, over 0.3 s),
//! going down by 1 dB as the knob opens: a build must never be louder than its drop. Its peaks are held near the track's own,
//! or the thinned-out sound, all attacks, would lean on the master's limiter. (Closing down to the left it stops at 1.8 kHz and
//! is driven a little: the bass alone can't carry the loudness of the whole under that ceiling.)
//!
//! What it follows: the "one knob, then let go" of Pioneer's Merge FX and the RMX-1000, and Dada Life's Endless Smile
//! (reviewers: each preset soon sounds familiar, hence flavors that share as little as they can). It only ever works on its
//! own channel from its own knob: effects driven by the crossfader over two tracks are patented (US 8,874,245, inMusic).

use serde::{Deserialize, Serialize};

use super::delays::{Ctl as EchoCtl, Delays, Voice};
use super::jet::Endless;
use super::kit::{flush, smoothstep, OnePole, Ramp, Ring, Rng};
use super::modulation::Beat;
use super::pump::Pulse;
use super::reverb::Reverb;
use super::time::{Ctl, Roll, RollTime};
use super::{Clock, FxKind};
use crate::djfilter::{DjFilter, Shape};
use crate::dsp::{Smooth, Svf, FILTER_DEAD};

/// Frames between two steps of the slow controls.
const TICK: usize = 32;
/// The track comes back in this time, done this long before the beat (s).
const BACK_S: f64 = 0.005;
const EARLY_S: f64 = 0.006;
/// Letting go this soon after a beat was meant for that beat.
const LATE: f64 = 0.2;
/// The knob's way home, no faster than this (beats for all of it): a flick keeps the build up until the beat.
const HOME_BEATS: f64 = 2.0;
/// The level at the end of the knob, right and left (dB): closed down it has less to be loud with.
const TRIM_DB: [f32; 2] = [-1.0, -0.4];
/// Loudness is made up by this much at most (dB).
const MOST_DB: f32 = 12.0;

/// Peaks over the track's own: turned down from `GUARD` on, rounded off from `PEAK`, never past `CEIL` (1.8 dB).
const GUARD: f32 = 1.4;
const PEAK: f32 = 1.122;
const CEIL: f32 = 1.23;

/// Straight up to `knee`, then rounded off; never past `top`.
#[inline]
fn round_off(x: f32, knee: f32, top: f32) -> f32 {
    let (a, room) = (x.abs(), top - knee);
    if a <= knee || room <= 0.0 { return x }
    (knee + room * (1.0 - 1.0 / (1.0 + (a - knee) / room))).copysign(x)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildKind {
    #[default]
    Lift,
    Echo,
    Roll,
    Pump,
}

impl BuildKind {
    pub const ALL: [BuildKind; 4] = [BuildKind::Lift, BuildKind::Echo, BuildKind::Roll, BuildKind::Pump];
    pub fn name(self) -> &'static str {
        match self {
            BuildKind::Lift => "lift",
            BuildKind::Echo => "echo",
            BuildKind::Roll => "roll",
            BuildKind::Pump => "pump",
        }
    }
    /// How loud its tail rings over the drop.
    fn tail(self) -> f32 {
        match self {
            BuildKind::Lift => 0.3,
            BuildKind::Echo => 0.22,
            BuildKind::Roll | BuildKind::Pump => 0.0,
        }
    }
}

/// Build as the UI sees it (copied into the snapshot), per deck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildSnap {
    pub kind: BuildKind,
    /// The colour knobs turn Build now.
    pub knobs: bool,
    /// The knob, 0..1 (0.5 = off).
    pub value: [f64; crate::command::DECKS],
    /// How far it is built now, 0..1.
    pub amount: [f32; crate::command::DECKS],
    /// Something of it is to be heard (a tail too).
    pub active: [bool; crate::command::DECKS],
    /// Let go, waiting for the beat.
    pub waiting: [bool; crate::command::DECKS],
    /// Let go with the button: the knob has to come home before it builds again.
    pub spent: [bool; crate::command::DECKS],
}

impl Default for BuildSnap {
    fn default() -> Self {
        const N: usize = crate::command::DECKS;
        BuildSnap { kind: BuildKind::Lift, knobs: false, value: [0.5; N], amount: [0.0; N], active: [false; N], waiting: [false; N], spent: [false; N] }
    }
}

/// JSON for the UI (`fx.build`).
#[derive(Serialize, Clone, Debug)]
pub struct BuildState {
    pub kind: &'static str,
    pub knobs: bool,
    pub value: [f64; crate::command::DECKS],
    pub amount: [f32; crate::command::DECKS],
    pub active: [bool; crate::command::DECKS],
    pub waiting: [bool; crate::command::DECKS],
    pub spent: [bool; crate::command::DECKS],
}

impl From<&BuildSnap> for BuildState {
    fn from(s: &BuildSnap) -> BuildState {
        BuildState { kind: s.kind.name(), knobs: s.knobs, value: s.value, amount: s.amount, active: s.active, waiting: s.waiting, spent: s.spent }
    }
}

/// Loudness, roughly as BS.1770 weighs it: mean square of the K-weighted sound.
struct Loud {
    hp: Svf,
    shelf: OnePole,
    ms: f32,
}

impl Loud {
    fn new(sr: f32) -> Loud {
        Loud { hp: Svf::new(38.0, 0.5, sr), shelf: OnePole::new(1700.0, sr), ms: 0.0 }
    }
    #[inline]
    fn put(&mut self, x: [f32; 2], k: f32) {
        let mut e = 0.0;
        for c in 0..2 {
            let v = self.hp.tick(c, x[c]).high;
            let v = v + 0.58 * self.shelf.hp(c, v);
            e += v * v;
        }
        self.ms += (e - self.ms) * k;
    }
    fn reset(&mut self) {
        self.hp.reset();
        self.shelf.reset();
        self.ms = 0.0;
    }
}

/// Values worked out once a tick, on a straight line in between.
#[derive(Clone, Copy, Default)]
struct Line2 {
    v: f32,
    step: f32,
}

impl Line2 {
    fn aim(&mut self, to: f32) {
        self.step = (to - self.v) / TICK as f32;
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.v += self.step;
        self.v
    }
}

pub struct Build {
    sr: f32,
    kind: BuildKind,
    next: Option<BuildKind>,
    pub value: f64,
    /// Where the knob is (−1..1), what is built now (0..1) and to which side.
    knob: f32,
    amt: f32,
    side: f32,
    /// Let go: frames it may still wait for the beat.
    waiting: Option<f64>,
    spent: bool,
    /// A held pad turns the knob: this much a frame, for one beat a frame of the clock (0 = no pad).
    auto: f32,
    /// Built against dry, and the change of flavor.
    mix: Ramp,
    k: Ramp,
    /// The effects' own level: 1 while building, the tail's after.
    wet: f32,
    beat: f64,
    bpf: f64,
    locked: bool,
    left: usize,
    tail: bool,
    quiet: f32,
    // The parts.
    dj: DjFilter,
    roll: Roll,
    roll_ring: Ring,
    roll_env: Ramp,
    rolling: bool,
    size: f64,
    pulse: Pulse,
    period: f64,
    endless: Endless,
    delays: Delays,
    echo_ring: Ring,
    rev: Reverb,
    rng: Rng,
    n_lp: Svf,
    n_hp: Svf,
    // How much of each, drawn straight between ticks.
    body: Line2,
    noise: Line2,
    room: Line2,
    send: Line2,
    gain: Line2,
    feedback: f32,
    phaser: Smooth,
    depth: Smooth,
    one: [Ramp; 2],
    full: Smooth,
    dry_l: Loud,
    out_l: Loud,
    loud_k: f32,
    /// Peaks: the track's lately, the build's now.
    top: f32,
    out_top: f32,
    guard: f32,
    guard_k: [f32; 3],
}

fn mix_hz(a: f32, b: f32, x: f32) -> f32 {
    a * (b / a).powf(x.clamp(0.0, 1.0))
}

/// The knob of the DJ filter that puts it at `hz`.
fn thin_to(hz: f32) -> f64 {
    let a = ((hz.max(20.0) / 20.0).ln() / (crate::dsp::HP_MAX_HZ / 20.0).ln()).powf(1.0 / 1.3);
    0.5 + FILTER_DEAD + 1e-6 + a as f64 * (0.5 - FILTER_DEAD)
}
fn close_to(hz: f32) -> f64 {
    let a = (18000.0 / hz.min(18000.0)).ln() / (18000.0f32 / crate::dsp::LP_MIN_HZ).ln();
    0.5 - FILTER_DEAD - 1e-6 - a as f64 * (0.5 - FILTER_DEAD)
}

/// Steps along the knob, with a little play so that a knob resting on an edge doesn't chatter.
fn step_at(a: f32, edges: &[f32], now: usize) -> usize {
    let up = edges.iter().filter(|&&e| a >= e).count();
    let down = edges.iter().filter(|&&e| a >= e - 0.02).count();
    if up > now { up } else if down < now { down } else { now }
}

impl Build {
    pub fn new(sample_rate: u32, seed: u32) -> Build {
        let sr = sample_rate as f32;
        let up = |ms: f32| {
            let mut r = Ramp::new(sr, ms);
            (r.v, r.target) = (1.0, 1.0);
            r
        };
        let ring = if sr > 50000.0 { 1 << 18 } else { 1 << 17 };
        Build {
            sr,
            kind: BuildKind::Lift,
            next: None,
            value: 0.5,
            knob: 0.0,
            amt: 0.0,
            side: 1.0,
            waiting: None,
            spent: false,
            auto: 0.0,
            mix: Ramp::new(sr, BACK_S as f32 * 1000.0),
            k: up(10.0),
            wet: 0.0,
            beat: 0.0,
            bpf: 2.0 / sr as f64,
            locked: false,
            left: 0,
            tail: false,
            quiet: 0.0,
            dj: DjFilter::new(sr),
            roll: Roll::default(),
            roll_ring: Ring::new(ring),
            roll_env: Ramp::new(sr, 10.0),
            rolling: false,
            size: 1.0,
            pulse: Pulse::new(sr),
            period: 1.0,
            endless: Endless::new(sr),
            delays: Delays::new(sr, seed),
            echo_ring: Ring::new(ring),
            rev: Reverb::new(sr),
            rng: Rng::new(seed ^ 0x6C07_8965),
            n_lp: Svf::new(1000.0, 1.2, sr),
            n_hp: Svf::new(300.0, 0.7, sr),
            body: Line2::default(),
            noise: Line2::default(),
            room: Line2::default(),
            send: Line2::default(),
            gain: Line2::default(),
            feedback: 0.0,
            phaser: Smooth::new(0.0, sr, 30.0),
            depth: Smooth::new(0.0, sr, 30.0),
            one: [up(1.0), up(1.0)],
            full: Smooth::new(1.0, sr, 1.0),
            dry_l: Loud::new(sr),
            out_l: Loud::new(sr),
            loud_k: 1.0 - (-1.0 / (0.3 * sr)).exp(),
            top: 0.0,
            out_top: 0.0,
            guard: 1.0,
            guard_k: [2.5, 0.025, 0.0007].map(|s| 1.0 - (-1.0 / (s * sr)).exp()),
        }
    }

    pub fn kind(&self) -> BuildKind {
        self.next.unwrap_or(self.kind)
    }

    pub fn set_kind(&mut self, k: BuildKind) {
        if k == self.kind() {
            return;
        }
        if self.sounding() {
            self.next = Some(k);
            self.k.target = 0.0;
        } else {
            self.kind = k;
        }
    }

    /// The knob: 0..1, 0.5 = off.
    pub fn set_value(&mut self, v: f64) {
        self.value = v.clamp(0.0, 1.0);
        self.knob = super::ColourFx::signed(self.value);
        self.auto = 0.0; // (the hand wins)
        if self.knob == 0.0 {
            self.spent = false;
        }
    }

    /// Go up by itself over `beats` from where it is, to the right (negative: to the left), until `release`.
    pub fn hold(&mut self, beats: f64) {
        self.auto = (1.0 / beats) as f32;
        self.spent = false;
        if self.knob * self.auto <= 0.0 {
            self.knob = 1e-4f32.copysign(self.auto);
        }
    }

    /// Let go now, on the next beat, wherever the knob is.
    pub fn release(&mut self) {
        if self.auto != 0.0 {
            // The pad is up: the real knob counts again, once it has been home.
            (self.auto, self.knob) = (0.0, super::ColourFx::signed(self.value));
            self.spent = self.knob != 0.0;
            self.let_go();
        } else if self.knob != 0.0 || self.mix.v > 0.0 {
            self.spent = self.knob != 0.0;
            self.let_go();
        }
    }

    fn let_go(&mut self) {
        if self.waiting.is_none() {
            // (Never longer than a beat and a bit: the deck may be going nowhere, or backwards.)
            self.waiting = Some(1.1 / self.bpf);
        }
    }

    /// Something of it is to be heard.
    pub fn sounding(&self) -> bool {
        self.mix.v > 0.0 || self.tail || self.next.is_some()
    }
    /// To be processed: the knob is off its centre, or something is still to be heard.
    pub fn active(&self) -> bool {
        self.knob != 0.0 && !self.spent || self.sounding()
    }
    pub fn amount(&self) -> f32 {
        if self.mix.v > 0.0 { self.amt } else { 0.0 }
    }
    pub fn waiting(&self) -> bool {
        self.waiting.is_some() && self.mix.v > 0.0
    }
    pub fn spent(&self) -> bool {
        self.spent
    }

    /// Everything as before the first turn of the knob.
    fn rest(&mut self) {
        self.dj.reset();
        self.dj.set_knob(0.5);
        self.roll = Roll::default();
        self.roll_ring.reset_valid();
        self.roll_env.v = 0.0;
        self.rolling = false;
        self.size = 1.0;
        self.period = 1.0;
        self.pulse.reset();
        self.endless.reset();
        self.delays.reset();
        self.echo_ring.reset_valid();
        self.rev.clear();
        self.n_lp.reset();
        self.n_hp.reset();
        for l in [&mut self.noise, &mut self.room, &mut self.send] {
            *l = Line2::default();
        }
        (self.body, self.gain) = (Line2 { v: 1.0, step: 0.0 }, Line2 { v: 1.0, step: 0.0 });
        (self.phaser.value, self.depth.value) = (0.0, 0.0);
        self.dry_l.reset();
        self.out_l.reset();
        (self.top, self.out_top, self.guard) = (0.0, 0.0, 1.0);
        (self.tail, self.quiet, self.wet) = (false, 0.0, 0.0);
    }

    /// `trusted`: the grid is one to let go by; `running`: the deck plays.
    pub fn process(&mut self, buf: &mut [f32], n: usize, clock: Clock, trusted: bool, running: bool) {
        if !self.sounding() && (self.knob == 0.0 || self.spent || !running) {
            return;
        }
        self.bpf = if clock.bpf.is_finite() && clock.bpf > 0.0 { clock.bpf } else { 2.0 / self.sr as f64 };
        if clock.locked && clock.beat.is_finite() {
            self.beat = clock.beat;
        }
        self.locked = clock.locked && trusted;
        let mut done = 0;
        while done < n {
            if self.left == 0 {
                self.tick(running);
                self.left = TICK;
            }
            let m = self.left.min(n - done);
            self.run(&mut buf[2 * done..2 * (done + m)], running);
            self.beat += m as f64 * self.bpf;
            self.left -= m;
            done += m;
            if !self.sounding() && (self.knob == 0.0 || self.spent || !running) {
                break;
            }
        }
    }

    /// The slow controls.
    fn tick(&mut self, running: bool) {
        if self.k.v == 0.0 {
            if let Some(to) = self.next.take() {
                let mix = self.mix.v;
                self.rest();
                (self.kind, self.mix.v) = (to, mix);
                self.k.target = 1.0;
            }
        }
        if self.auto != 0.0 && running {
            self.knob = (self.knob + self.auto * (TICK as f64 * self.bpf) as f32).clamp(-1.0, 1.0);
        }
        let want = if self.spent || !running { 0.0 } else { self.knob };
        if want != 0.0 && (self.mix.v == 0.0 || self.waiting.is_none()) && (self.mix.v == 0.0 || want.signum() == self.side) {
            if self.mix.v == 0.0 && self.mix.target == 0.0 {
                if self.tail {
                    // (A tail of the last one may still ring: only what makes the new body starts afresh.)
                    self.dj.reset();
                    self.roll_ring.reset_valid();
                    // What feeds the repeats and the hall opens from nothing again. (Still open from the last one, it let
                    // the new body in with a step, and the repeats played that again and again.)
                    (self.send, self.room) = (Line2::default(), Line2::default());
                }
                if !self.tail {
                    self.rest();
                }
                self.amt = 0.0;
                self.side = want.signum();
                self.waiting = None;
            }
            self.mix.target = 1.0;
        } else if want != 0.0 && want.signum() == self.side && !self.spent {
            // Back on the knob before the beat came: it goes on building.
            self.waiting = None;
        } else if self.mix.v > 0.0 && self.mix.target > 0.0 {
            self.let_go();
        }
        // The knob: up as it goes, home no faster than it takes to be a decision.
        let to = if want != 0.0 && want.signum() == self.side { want.abs() } else if self.waiting.is_some() { self.amt } else { 0.0 };
        let up = 1.0 - (-(TICK as f32) / (0.025 * self.sr)).exp();
        let down = (TICK as f64 * self.bpf / HOME_BEATS) as f32;
        self.amt += ((to - self.amt) * up).max(-down);
        let (a, up, kind) = (self.amt, self.side > 0.0, self.kind);
        let on = self.mix.v > 0.0 || self.mix.target > 0.0;

        // What the flavor makes of it. Drive, resonance; how far it thins out or closes; hall; repeats; dry left.
        let ease = smoothstep(a);
        let mut shape = Shape { resonance: 0.25, width: 1.0, drive: 0.0 };
        let (mut noise, mut room, mut send, mut body) = (0.0, 0.0, 0.0, 1.0);
        let hz = match (kind, up) {
            (BuildKind::Lift, true) => mix_hz(22.0, 620.0, a.powf(1.15)),
            (BuildKind::Lift, false) => mix_hz(16000.0, 1800.0, a.powf(0.9)),
            (BuildKind::Echo, true) => mix_hz(22.0, 260.0, a),
            (BuildKind::Echo, false) => mix_hz(16000.0, 1300.0, a),
            (BuildKind::Roll, true) => mix_hz(22.0, 380.0, a),
            (BuildKind::Roll, false) => mix_hz(16000.0, 700.0, a),
            (BuildKind::Pump, true) => mix_hz(22.0, 110.0, a * a),
            (BuildKind::Pump, false) => mix_hz(16000.0, 2200.0, a),
        };
        let level = (self.dry_l.ms * 0.5).sqrt();
        match kind {
            BuildKind::Lift => {
                shape.resonance = 0.3;
                if !up {
                    shape.drive = 0.7 * a as f64; // (denser: the peaks leave no other room to be loud in)
                }
                room = 0.95 * a.powf(1.4);
                noise = level * mix_hz(0.02, if up { 0.42 } else { 0.6 }, a) * smoothstep(a * 5.0);
                self.phaser.set(0.75 * smoothstep((a - 0.08) / 0.6));
                // From the bottom to the top as it goes up; the other way it sinks.
                let fc = if up { mix_hz(700.0, 9500.0, a) } else { mix_hz(6000.0, 1500.0, a) };
                self.n_lp.set(fc, 1.4, self.sr);
                self.n_hp.set((0.35 * fc).max(200.0), 0.7, self.sr);
                noise *= (self.sr / (3.0 * fc)).sqrt().min(5.0);
                self.rev.set(if on { 2.2 + 3.3 * a } else { 1.6 }, if up { 0.6 } else { -0.6 });
                self.rev.set_input(if up { 350.0 } else { 160.0 }, if up { 20000.0 } else { 5000.0 });
            }
            BuildKind::Echo => {
                send = smoothstep(a * 1.6);
                self.feedback = if on { 0.35 + 0.5 * a } else { 0.45 };
                body = 1.0 - 0.72 * smoothstep((a - 0.25) / 0.75);
                room = 0.3 * a * a;
                self.size = if step_at(a, &[0.62], (self.size < 0.4) as usize) == 0 { 0.5 } else { 0.25 };
                self.rev.set(2.0, 0.0);
                self.rev.set_input(300.0, 9000.0);
            }
            BuildKind::Roll => {
                const SIZES: [f64; 6] = [0.0, 1.0, 0.5, 0.25, 0.125, 0.0625];
                let now = if self.rolling { SIZES.iter().position(|&s| s == self.size).unwrap_or(1) } else { 0 };
                let i = step_at(a, &[0.12, 0.32, 0.52, 0.72, 0.9], now);
                self.rolling = i > 0;
                if i > 0 {
                    self.size = SIZES[i];
                }
                shape.resonance = 0.35;
                room = 0.22 * a * a;
                self.rev.set(1.0, 0.0);
                self.rev.set_input(400.0, 9000.0);
            }
            BuildKind::Pump => {
                shape.drive = 0.7 * ease as f64;
                self.depth.set((0.25 + 0.75 * a.powf(0.7)) * smoothstep(a * 8.0));
                let now = if self.period == 1.0 { 0 } else if self.period == 0.5 { 1 } else { 2 };
                self.period = [1.0, 0.5, 0.25][step_at(a, &[0.5, 0.8], now)];
                noise = level * 0.3 * a * a;
                let fc = mix_hz(1500.0, 7000.0, a);
                self.n_lp.set(fc, 0.8, self.sr);
                self.n_hp.set(0.5 * fc, 0.7, self.sr);
                noise *= (self.sr / (3.0 * fc)).sqrt().min(5.0);
            }
        }
        if on {
            self.dj.set_shape(shape);
            self.dj.set_knob(if up { thin_to(hz) } else { close_to(hz) });
        } else {
            (send, noise) = (0.0, 0.0);
        }
        self.body.aim(body);
        self.noise.aim(noise);
        self.room.aim(room);
        self.send.aim(send);
        // As loud as it was, and a little less at the end. Once let go it stays where it is.
        if on && self.mix.target > 0.0 {
            let most = 10f32.powf(MOST_DB / 20.0);
            let made = ((self.dry_l.ms + 1e-9) / (self.out_l.ms + 1e-9)).sqrt().clamp(0.4, most);
            let to = made * 10f32.powf(TRIM_DB[!up as usize] * a / 20.0);
            let k = 1.0 - (-(TICK as f32) / (0.04 * self.sr)).exp();
            self.gain.aim(self.gain.v + (to - self.gain.v) * k);
        } else {
            self.gain.step = 0.0;
        }
    }

    /// Frames until the track should start coming back; None = now.
    fn togo(&self) -> Option<f64> {
        if !self.locked {
            return None;
        }
        let part = self.beat.rem_euclid(1.0);
        if part < LATE && self.waiting.is_some_and(|w| w > 1.05 / self.bpf) {
            return None;
        }
        let left = (1.0 - part) / self.bpf - (EARLY_S + BACK_S) * self.sr as f64;
        (left > 0.0).then_some(left)
    }

    fn run(&mut self, x: &mut [f32], running: bool) {
        let n = x.len() / 2;
        // Letting go: at which frame of these.
        let mut go = usize::MAX;
        if self.waiting.is_some() && self.mix.target > 0.0 {
            match self.togo().filter(|_| running && self.waiting.is_some_and(|w| w > 0.0)) {
                None => go = 0,
                Some(t) if t < n as f64 => go = t as usize,
                Some(_) => {}
            }
            self.waiting = self.waiting.map(|w| w - n as f64);
        }
        let on = self.mix.v > 0.0 || self.mix.target > 0.0;
        let kind = self.kind;
        let mut body = [0f32; 2 * TICK];
        let body = &mut body[..2 * n];
        // What the repeats are fed with: the sound before it steps back.
        let mut fed = [0f32; 2 * TICK];
        fed[..2 * n].copy_from_slice(x);
        let at = Beat { beat: self.beat, bpf: self.bpf, period: self.period };
        if on {
            body.copy_from_slice(x);
            match kind {
                BuildKind::Lift => {
                    // Slow at first, four times as fast at the end.
                    let turn = self.bpf / 12.0 * 4f64.powf(self.amt as f64) * self.side as f64;
                    let [a, b] = &mut self.one;
                    self.endless.run(body, turn, 0.4, &mut self.phaser, a, b);
                }
                BuildKind::Roll => {
                    let len = (self.size / self.bpf).clamp(16.0, (self.roll_ring.len() / 2) as f64);
                    let time = RollTime { len, beats: self.size, phase: self.beat, bpf: self.bpf };
                    self.roll_env.target = self.rolling as u8 as f32;
                    let ctl = Ctl { depth: &mut self.full, env: &mut self.roll_env, kfade: &mut self.one[0] };
                    self.roll.run(body, &mut self.roll_ring, ctl, time, self.rolling, self.sr);
                }
                _ => {}
            }
            self.dj.process(body);
            fed[..2 * n].copy_from_slice(body);
            for f in body.chunks_exact_mut(2) {
                let (b, a) = (self.body.next(), self.noise.next());
                for (c, v) in f.iter_mut().enumerate() {
                    *v *= b;
                    if a > 0.0 {
                        let w = self.rng.next();
                        *v += a * self.n_hp.tick(c, self.n_lp.tick(c, w).low).high;
                    }
                }
            }
            if kind == BuildKind::Pump {
                let [a, b] = &mut self.one;
                self.pulse.process(FxKind::Pump, body, n, at, 0.4, false, &mut self.depth, a, b);
            }
        }
        // The hall and the repeats: they go on when the body is gone.
        let mut wets = [0f32; 2 * TICK];
        let wets = &mut wets[..2 * n];
        let mut peak = 0f32;
        if kind == BuildKind::Echo {
            wets.copy_from_slice(&fed[..2 * n]);
            let t = (self.size / self.bpf).clamp(64.0, (self.echo_ring.len() / 2) as f64);
            let (send, fb) = (&mut self.send, self.feedback);
            let mix = &self.mix;
            let gate = if mix.target > 0.0 { 1.0 } else { mix.v };
            self.delays.run(Voice::Echo, wets, &mut self.echo_ring, t, (7500.0, 280.0), 1.0, &mut peak, || {
                EchoCtl { send: send.next() * gate, feedback: fb, level: 1.25 }
            });
            for (w, f) in wets.iter_mut().zip(&fed) {
                *w -= f;
            }
        }
        if kind != BuildKind::Pump && (on || self.tail) {
            let mut wash = [0f32; 2 * TICK];
            let wash = &mut wash[..2 * n];
            for ((r, b), w) in wash.chunks_exact_mut(2).zip(body.chunks_exact(2)).zip(wets.chunks_exact(2)) {
                let g = self.room.next();
                (r[0], r[1]) = ((b[0] + 0.5 * w[0]) * g, (b[1] + 0.5 * w[1]) * g);
            }
            self.rev.process(wash);
            peak = peak.max(crate::simd::peak(wash));
            for (w, r) in wets.iter_mut().zip(wash.iter()) {
                *w += 1.4 * r;
            }
        }
        let tail = kind.tail();
        let (rise, fall) = (1.0 / (0.01 * self.sr), 1.0 / (0.008 * self.sr));
        for (f, ((x, b), w)) in x.chunks_exact_mut(2).zip(body.chunks_exact(2)).zip(wets.chunks_exact(2)).enumerate() {
            if f == go {
                self.mix.target = 0.0;
            }
            let m = self.mix.next();
            let k = self.k.next();
            self.wet = if self.mix.target > 0.0 { (self.wet + rise).min(1.0) } else { (self.wet - fall).max(tail) };
            let g = self.gain.next();
            let dry = [x[0], x[1]];
            if m > 0.0 {
                let y = [b[0] + w[0] * self.wet, b[1] + w[1] * self.wet];
                self.dry_l.put(dry, self.loud_k);
                self.out_l.put(y, self.loud_k);
                // Peaks no higher than the track's.
                let (d, o) = (dry[0].abs().max(dry[1].abs()), g * y[0].abs().max(y[1].abs()));
                self.top = d.max(self.top - self.top * self.guard_k[0]);
                self.out_top = o.max(self.out_top - self.out_top * self.guard_k[1]);
                let to = if self.out_top > GUARD * self.top && self.top > 1e-4 { GUARD * self.top / self.out_top } else { 1.0 };
                self.guard += (to - self.guard) * self.guard_k[2];
            }
            let g = g * self.guard;
            let s = smoothstep(m) * k;
            for c in 0..2 {
                // (At nought the track itself, bit for bit, and what still rings.)
                let v = if s == 0.0 { dry[c] } else { dry[c] + (g * b[c] - dry[c]) * s };
                let v = v + g * w[c] * self.wet * k;
                let v = if s > 0.0 && self.top > 1e-4 { v + (round_off(v, PEAK * self.top, CEIL * self.top) - v) * s } else { v };
                x[c] = flush(v);
            }
        }
        if self.mix.v == 0.0 && self.mix.target == 0.0 {
            self.waiting = None;
            self.amt = 0.0;
        }
        if self.mix.v > 0.0 {
            (self.tail, self.quiet) = (true, 0.0);
        } else {
            self.quiet = if peak * tail < 2e-5 { self.quiet + n as f32 / self.sr } else { 0.0 };
            if tail == 0.0 && self.wet == 0.0 || self.quiet > 0.6 {
                self.rest();
            }
        }
        if !(self.gain.v + self.out_l.ms + self.dry_l.ms).is_finite() {
            // Something not a number came in: don't keep it.
            self.rest();
        }
    }
}

#[cfg(test)]
mod kind_switch_tests {
    use super::*;

    #[test]
    fn switching_build_fx_kind_while_active_completes_and_restores_gain() {
        let mut fx = Build::new(48_000, 1);
        fx.set_kind(BuildKind::Lift);
        fx.set_value(0.9);
        let clock = Clock { bpm: 120.0, beat: 0.0, bpf: 120.0 / 60.0 / 48_000.0, locked: true };
        let mut buf = vec![0.1f32; 2 * 256];
        // Pump until active and k.v == 1.0.
        for _ in 0..40 {
            fx.process(&mut buf, 256, clock, true, true);
        }
        assert!(fx.k.v > 0.5, "Build FX never ramped up");
        // Switch flavor while active (k.v > 0). Regression guard: must not drop `self.next` early.
        fx.set_kind(BuildKind::Echo);
        assert_eq!(fx.next, Some(BuildKind::Echo));
        for _ in 0..200 {
            fx.process(&mut buf, 256, clock, true, true);
        }
        assert_eq!(fx.kind, BuildKind::Echo, "Build FX kind switch was dropped while k.v > 0");
        assert!(fx.next.is_none());
        assert!((fx.k.v - 1.0).abs() < 0.01, "Build FX gain k.v did not return to 1.0 (got {})", fx.k.v);
    }
}
