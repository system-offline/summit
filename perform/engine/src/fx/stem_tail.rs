//! [fx] The tail of an effect on a stem outlives the channel fader.
//!
//! A stem's effect works inside the deck, before the EQ and (under key lock) before the stretcher, so the fader comes
//! after it and used to take its tail along: a vocal echoed out died the moment the fader came down, where an echo on the
//! whole channel rings on. As for the whole channel, the fader now decides what goes INTO the effect. What the effect
//! adds goes on at the level the fader had: the deck still carries the fader's share of it, and the rest comes from here,
//! through a second copy of the channel's EQ and filter (`Deck::side_eq`) straight to the master.
//!
//! Under key lock the effect is ahead of what is heard, and runs at the track's own speed: what it adds waits in a ring,
//! is read back at the deck's tempo, and put back to its pitch.
use super::time::Shifter;
use crate::core::MAX_BLOCK;

/// Longest wait under key lock (frames).
const RING: usize = 1 << 16;
/// Largest piece a lane is worked on at a time (frames).
const PIECE: usize = 1024;
/// What the pitch shifter itself holds back on average (s).
const SHIFTER_S: f64 = 0.015;

pub struct StemTail {
    /// An effect with a tail is heard on a stem of a deck this mixer mixes.
    pub on: bool,
    /// The level the tail goes on at: the highest the fader was while the effect was heard.
    held: f32,
    /// Per frame of this block: how much of the stem still goes in, and what the deck's fader takes from the tail.
    send: Vec<f32>,
    lost: Vec<f32>,
    sending: bool,
    pub losing: bool,
    /// What the effect adds, at the deck's gain: as it comes, and what waits under key lock.
    now: Vec<f32>,
    ring: Vec<f32>,
    w: u64,
    at: f64,
    fed: bool,
    /// How much comes from the ring (0 = all as it comes).
    share: f32,
    step: f32,
    shifter: Shifter,
    sr: f64,
    dry: Vec<f32>,
}

impl StemTail {
    pub fn new(sample_rate: u32) -> StemTail {
        let sr = sample_rate as f32;
        StemTail {
            on: false,
            held: 0.0,
            send: vec![1.0; MAX_BLOCK],
            lost: vec![0.0; MAX_BLOCK],
            sending: false,
            losing: false,
            now: vec![0.0; 2 * MAX_BLOCK],
            ring: vec![0.0; 2 * RING],
            w: 0,
            at: 0.0,
            fed: false,
            share: 0.0,
            step: 1.0 / (0.004 * sr),
            shifter: Shifter::new(sr),
            sr: sr as f64,
            dry: vec![0.0; 2 * PIECE],
        }
    }

    /// A block begins: `g` = the channel's fader and crossfader, per frame.
    pub fn begin(&mut self, on: bool, g: &[f32]) {
        self.on = on;
        (self.sending, self.losing, self.fed) = (false, false, false);
        if !on {
            self.held = 0.0;
            self.share = 0.0;
            return;
        }
        for ((send, lost), &g) in self.send.iter_mut().zip(&mut self.lost).zip(g) {
            self.held = self.held.max(g);
            let down = g < self.held;
            *send = if down { g / self.held } else { 1.0 };
            *lost = self.held - g;
            self.losing |= down;
        }
        self.sending = self.losing;
        self.now[..2 * g.len()].fill(0.0);
    }

    /// Work on `n` frames of a stem in `buf`, `from` frames into the block and `step` of the block's frames each;
    /// `src`: before the stretcher. `run` is the effect. `gain`: the deck's, which comes later.
    pub fn work(&mut self, buf: &mut [f32], n: usize, from: f64, step: f64, src: bool, gain: f32, run: impl FnOnce(&mut [f32])) {
        if !self.on || n > PIECE {
            return run(buf);
        }
        let buf = &mut buf[..2 * n];
        self.dry[..2 * n].copy_from_slice(buf);
        let last = self.send.len() - 1;
        let place = |f: usize| ((from + f as f64 * step) as usize).min(last);
        if self.sending {
            for (f, x) in buf.chunks_exact_mut(2).enumerate() {
                let g = self.send[place(f)];
                x[0] *= g;
                x[1] *= g;
            }
        }
        run(buf);
        for (f, (y, x)) in buf.chunks_exact_mut(2).zip(self.dry.chunks_exact(2)).enumerate() {
            let i = place(f);
            let g = if self.sending { self.send[i] } else { 1.0 };
            let add = [y[0] - x[0] * g, y[1] - x[1] * g];
            if self.sending {
                (y[0], y[1]) = (x[0] + add[0], x[1] + add[1]); // (the deck itself comes to its fader whole)
            }
            let to = if src {
                let to = 2 * (self.w as usize & (RING - 1));
                self.w += 1;
                &mut self.ring[to..to + 2]
            } else {
                &mut self.now[2 * i..2 * i + 2]
            };
            (to[0], to[1]) = (add[0] * gain, add[1] * gain);
        }
        self.fed |= src;
    }

    /// What rings on by itself, its stem gone (at the deck's gain already).
    pub fn ring_on(&mut self, x: &[f32], from: usize, gain: impl Fn(usize) -> f32) {
        if self.on {
            for (f, (t, x)) in self.now[2 * from..].chunks_exact_mut(2).zip(x.chunks_exact(2)).enumerate() {
                let g = gain(f);
                (t[0], t[1]) = (x[0] * g, x[1] * g);
            }
        }
    }

    /// The part of the tail the fader took, added into `out` (`n` frames). `wait`, `speed`: how far the way into the
    /// stretcher is ahead of what is heard, and how many of its frames go by per frame.
    pub fn finish(&mut self, out: &mut [f32], n: usize, wait: f64, speed: f64) {
        if !self.on {
            return;
        }
        let want = self.fed as u8 as f32;
        if self.share == 0.0 && want == 0.0 {
            for ((o, t), g) in out[..2 * n].chunks_exact_mut(2).zip(self.now.chunks_exact(2)).zip(&self.lost) {
                o[0] += t[0] * g;
                o[1] += t[1] * g;
            }
            return;
        }
        let goal = self.w as f64 - (wait - SHIFTER_S * self.sr * speed).clamp(8.0, RING as f64 / 2.0);
        let start = goal - speed * n as f64;
        if self.share == 0.0 || (self.at - start).abs() > 0.02 * self.sr {
            self.at = start;
            if self.share == 0.0 {
                self.shifter.reset();
            }
        }
        // (The stretcher is fed in whole frames: follow it smoothly.)
        let step = speed + 0.02 * (start - self.at) / n as f64;
        let back = 1.0 / speed.clamp(0.4, 4.0);
        for f in 0..n {
            let i = self.at.floor();
            let t = (self.at - i) as f32;
            let get = |k: i64, c: usize| {
                let i = i as i64 + k;
                if i < 0 || i >= self.w as i64 { 0.0 } else { self.ring[2 * (i as usize & (RING - 1)) + c] }
            };
            let y = [0, 1].map(|c| crate::dsp::hermite(get(-1, c), get(0, c), get(1, c), get(2, c), t));
            let y = self.shifter.tick(y[0], y[1], back);
            self.at += step;
            self.share += (want - self.share).clamp(-self.step, self.step);
            let g = self.lost[f];
            for c in 0..2 {
                let now = self.now[2 * f + c];
                out[2 * f + c] += (now + (y[c] - now) * self.share) * g;
            }
        }
    }
}
