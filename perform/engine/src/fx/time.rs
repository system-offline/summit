//! [fx] The effects that play with time: Roll, Vinyl Brake, Helix and the pitch shifter.
//!
//! **Pitch** (`Shifter`): a live shifter for a whole mix. Two read heads, one below 2.8 kHz and one above, run through a short
//! delay at the wanted speed; near the end of its room a head jumps to the place that looks most like where it is, by
//! normalised correlation: Eventide's "de-glitching" (H949, https://www.eventideaudio.com/?p=102032) and WSOLA. A bass
//! note needs jumps of a whole long period and a hi-hat short ones. (Three ranges were worse: harmonics of one note split
//! at 220 Hz drift apart, 15 dB less clean on a chord.) An
//! attack coming in sends every head to a place just before it, so a drum is heard once, and always as late.
//! The crossfade keeps the power for however alike the two sides are. A phase vocoder is smoother on held chords but
//! needs twice the delay and smears drums, so it isn't used.
//!
//! **Roll**: the seam is where the beat grid says, every time (nothing adds up, the tempo may move), and just before
//! the first attack of the loop, so that a kick a little ahead of its beat is not cut in two.
//!
//! **Helix**: as on the DJM-900NXS2 (its manual: LEVEL/DEPTH is "the ratio of sound overlay", fully right fixes the
//! sound, and "altering the effect time changes the pitch of the sound recorded up to that point"): a tape loop whose
//! speed follows its length, so every halving is an octave up and stays there.
//!
//! **Vinyl Brake**: a platter against a constant brake and its own drag: dw/dt = -(a + b w).

use std::sync::OnceLock;

use super::kit::{smoothstep, OnePole, Ramp, Ring};
use crate::dsp::{Isolator, Smooth};
use crate::simd::V4;

/// The unit's ramps, a step a frame.
pub struct Ctl<'a> {
    pub depth: &'a mut Smooth,
    pub env: &'a mut Ramp,
    pub kfade: &'a mut Ramp,
}

impl Ctl<'_> {
    /// (depth, on/off ramp, effect-change ramp)
    #[inline]
    fn next(&mut self) -> (f32, f32, f32) {
        (self.depth.next(), self.env.next(), self.kfade.next())
    }
}

/// How much of a roll or brake is heard at `m` of the on/off ramp: the live sound is back in the first third of it,
/// so letting go on the beat keeps the kick's attack. (Going on, the two are the same sound.)
#[inline]
fn quick(m: f32) -> f32 {
    1.0 - smoothstep(3.0 * (1.0 - m))
}

/// Crossfade gains (old, new) at `x` 0..1 that keep the level when the sides are `rho` alike (1 = the same sound).
#[inline]
fn fade(x: f32, rho: f32) -> (f32, f32) {
    let b = smoothstep(x);
    let a = 1.0 - b;
    let k = 1.0 / (a * a + b * b + 2.0 * rho * a * b).sqrt();
    (a * k, b * k)
}

// ------------------------------------------------------------------ band-limited reads

const TAPS: usize = 24;
const PHASES: usize = 512;
/// Speeds the read filter is made for: the first at or above the speed is taken.
const SPEEDS: [f64; 9] = [1.0, 1.12, 1.25, 1.42, 1.6, 1.8, 2.0, 2.8, 4.0];

/// Windowed sincs (Kaiser), `[speed][phase][tap]`.
fn kernels() -> &'static [f32] {
    static K: OnceLock<Vec<f32>> = OnceLock::new();
    K.get_or_init(|| {
        let i0 = |x: f64| (1..30).fold((1.0, 1.0), |(s, t), k| { let t: f64 = t * (x / 2.0 / k as f64).powi(2); (s + t, t) }).0;
        let mut v = Vec::with_capacity(SPEEDS.len() * PHASES * TAPS);
        for s in SPEEDS {
            let fc = 0.92 / s;
            for p in 0..PHASES {
                let at = (TAPS / 2 - 1) as f64 + p as f64 / PHASES as f64;
                let row: Vec<f64> = (0..TAPS)
                    .map(|j| {
                        let u = j as f64 - at;
                        let x = std::f64::consts::PI * fc * u;
                        let w = i0(6.0 * (1.0 - (u / (TAPS / 2) as f64).powi(2)).max(0.0).sqrt()) / i0(6.0);
                        w * if x.abs() < 1e-9 { 1.0 } else { x.sin() / x }
                    })
                    .collect();
                let sum: f64 = row.iter().sum();
                v.extend(row.iter().map(|x| (x / sum) as f32));
            }
        }
        v
    })
}

fn speed_row(speed: f64) -> usize {
    SPEEDS.iter().position(|&s| speed <= s + 1e-9).unwrap_or(SPEEDS.len() - 1)
}

/// The kernel for a read at `p`, and the first frame it covers.
#[inline]
fn kernel(k: &'static [f32], row: usize, p: f64) -> (i64, &'static [f32]) {
    let q = (p * PHASES as f64).round() as i64;
    let ph = q.rem_euclid(PHASES as i64) as usize;
    let at = (row * PHASES + ph) * TAPS;
    (q.div_euclid(PHASES as i64) - (TAPS / 2 - 1) as i64, &k[at..at + TAPS])
}

// ------------------------------------------------------------------ pitch

/// A ring written twice over, so any stretch of it lies in one piece. `C` channels.
struct Twin<const C: usize> {
    buf: crate::resident::Pinned,
    n: usize,
}

impl<const C: usize> Twin<C> {
    fn new(n: usize) -> Self {
        let n = n.next_power_of_two();
        Twin { buf: crate::resident::Pinned::zeroed(2 * n * C), n }
    }
    #[inline]
    fn put(&mut self, w: i64, x: [f32; C]) {
        let i = w as usize & (self.n - 1);
        self.buf[C * i..C * (i + 1)].copy_from_slice(&x);
        self.buf[C * (i + self.n)..C * (i + self.n + 1)].copy_from_slice(&x);
    }
    #[inline]
    fn from(&self, a: i64, len: usize) -> &[f32] {
        let i = a as usize & (self.n - 1);
        &self.buf[C * i..C * (i + len.min(self.n))]
    }
}

/// Σ a·b and Σ b² (lengths a multiple of 4).
#[inline]
fn corr(a: &[f32], b: &[f32]) -> (f32, f32) {
    let (mut ab, mut bb) = (V4::splat(0.0), V4::splat(0.0));
    for (x, y) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let (x, y) = (V4::load(x), V4::load(y));
        ab = ab + x * y;
        bb = bb + y * y;
    }
    (ab.array().iter().sum(), bb.array().iter().sum())
}

/// One range's numbers, in ms.
struct Room {
    /// Shortest and longest delay the head runs between.
    lo: f32,
    hi: f32,
    /// Shortest jump, crossfade, length compared.
    hop: f32,
    xf: f32,
    look: f32,
    /// Every how many frames the coarse search looks (at 48 kHz).
    dec: usize,
    /// Attack detector: fall time of its follower.
    hold: f32,
}

const ROOMS: [Room; 2] = [
    Room { lo: 4.0, hi: 34.0, hop: 4.0, xf: 6.0, look: 20.0, dec: 4, hold: 60.0 },
    Room { lo: 1.5, hi: 14.0, hop: 2.0, xf: 2.5, look: 5.0, dec: 2, hold: 20.0 },
];
/// An attack is heard this long after it came in (ms).
const ATTACK_MS: f32 = 12.0;

struct Head {
    ring: Twin<2>,
    /// Left + right, every `dec` frames.
    mono: Twin<1>,
    dec: usize,
    acc: f32,
    lo: f64,
    hi: f64,
    hop: f64,
    xf: f64,
    look: usize,
    /// Read position; the one being left, and how far the crossfade is (1 = done).
    at: f64,
    old: f64,
    x: f32,
    rho: f32,
    /// The last attack (absolute frame) and whether the head has still to go to it.
    hit: i64,
    fast: f32,
    slow: f32,
    k_fast: f32,
    k_up: f32,
    k_down: f32,
    armed: bool,
    /// Its ring holds what it reads (0..1).
    /// An attack has come in, and the head has yet to go to it.
    due: bool,
    there: f32,
}

impl Head {
    fn new(room: &'static Room, sr: f32) -> Head {
        let ms = |m: f32| (m * 0.001 * sr) as f64;
        let dec = ((room.dec as f32 * sr / 48000.0).round() as usize).max(1);
        let n = ms(room.hi + room.look + 14.0) as usize + 256;
        let k = |m: f32| 1.0 - (-1.0 / (m * 0.001 * sr)).exp();
        Head {
            ring: Twin::new(n),
            mono: Twin::new(n / dec + 16),
            dec,
            acc: 0.0,
            lo: ms(room.lo),
            hi: ms(room.hi),
            hop: ms(room.hop),
            xf: ms(room.xf),
            look: (ms(room.look) as usize / dec / 4 * 4).max(16),
            at: 0.0,
            old: 0.0,
            x: 1.0,
            rho: 0.0,
            hit: i64::MIN / 2,
            fast: 0.0,
            slow: 0.0,
            k_fast: k(0.5),
            k_up: k(12.0),
            k_down: k(room.hold),
            armed: true,
            due: false,
            there: 0.0,
        }
    }

    fn reset(&mut self, w: i64) {
        self.at = w as f64 - self.lo - 0.3 * (self.hi - self.lo);
        self.x = 1.0;
        self.there = 0.0;
        self.due = false;
        self.hit = i64::MIN / 2;
        (self.fast, self.slow, self.armed) = (0.0, 0.0, true);
    }

    /// The place in `from..to` (delays behind the write position `w`) most like the one at `self.at`, and how alike.
    fn seek(&self, w: i64, from: f64, to: f64) -> (f64, f32) {
        let dec = self.dec as i64;
        // The stretch compared ends as late as both sides have sound.
        let here = w as f64 - self.at;
        let after = here.min(from).min(self.look as f64 * self.dec as f64 * 0.5);
        let end = self.at + after;
        let m_end = (end as i64).div_euclid(dec);
        let a = self.mono.from(m_end - self.look as i64, self.look);
        let (_, aa) = corr(a, a);
        if aa < 1e-9 {
            return (w as f64 - 0.5 * (from + to), 0.0);
        }
        let shift = |d: f64| (here - d) / dec as f64; // (in coarse steps, later is positive)
        let (s0, s1) = (shift(to).ceil() as i64, shift(from).floor() as i64);
        let mut best = (f32::MIN, 0i64);
        for s in s0..=s1.max(s0) {
            let (ab, bb) = corr(a, self.mono.from(m_end + s - self.look as i64, self.look));
            let r = ab / (aa * bb + 1e-12).sqrt();
            if r > best.0 {
                best = (r, s);
            }
        }
        // Then to the frame, on the sound itself.
        let len = (self.look * self.dec / 2).min(512) & !7;
        let e = end as i64 - len as i64;
        let a = self.ring.from(e, len);
        let (_, aa) = corr(a, a);
        let (mut fine, mid) = ((f32::MIN, best.1 * dec), best.1 * dec);
        let step = (dec / 8).max(1);
        let like = |s: i64| {
            let (ab, bb) = corr(a, self.ring.from(e + s, len));
            ab / (aa * bb + 1e-12).sqrt()
        };
        let mut d = -dec;
        while d <= dec {
            let s = mid + d;
            if (end as i64 + s) < w {
                let r = like(s);
                if r > fine.0 {
                    fine = (r, s);
                }
            }
            d += step;
        }
        // And between frames (a parabola through the best three): an error here is one the next jump makes again,
        // and so a tone out of tune.
        let mut to = fine.1 as f64;
        if (end as i64 + fine.1 + step) < w {
            let (p, q) = (like(fine.1 - step), like(fine.1 + step));
            let bend = p - 2.0 * fine.0 + q;
            if bend < -1e-9 {
                to += ((0.5 * (p - q) / bend) as f64).clamp(-0.5, 0.5) * step as f64;
            }
        }
        (self.at + to, best.0.clamp(0.0, 1.0))
    }

    fn jump(&mut self, to: f64, rho: f32) {
        self.old = self.at;
        self.at = to;
        self.rho = rho;
        self.x = 0.0;
    }

    #[inline]
    fn read(&self, k: &'static [f32], row: usize, p: f64) -> [f32; 2] {
        let (a, k) = kernel(k, row, p);
        crate::interp::dot_stereo(self.ring.from(a, TAPS), k)
    }

    /// `w`: frames written before this one; `age`: how many of them since the start.
    #[inline]
    fn tick(&mut self, x: [f32; 2], w: i64, age: i64, ratio: f64, sr: f32, k: &'static [f32], row: usize) -> [f32; 2] {
        self.ring.put(w, x);
        self.acc += x[0] + x[1];
        if (w + 1) % self.dec as i64 == 0 {
            self.mono.put(w / self.dec as i64, [self.acc / self.dec as f32]);
            self.acc = 0.0;
        }
        // An attack: the level now against where it was.
        let e = x[0] * x[0] + x[1] * x[1];
        self.fast += (e - self.fast) * self.k_fast;
        let loud = self.fast > 6.0 * self.slow + 1e-6;
        self.slow += (self.fast - self.slow) * if self.fast > self.slow { self.k_up } else { self.k_down };
        let w = w + 1;
        if loud && self.armed && (w - self.hit) as f32 > 0.030 * sr {
            self.armed = false;
            self.hit = w;
        } else if self.fast < 2.0 * self.slow {
            self.armed = true;
        }
        let ms = 0.001 * sr as f64;
        let step = (1.0 / self.xf) as f32;
        let d = w as f64 - self.at;
        // What a crossfade uses up of the delay. Going back by less than that each time (an octave up, on a steady tone)
        // the head crept past the newest frame, and played what the ring held from before: a loud step at every jump.
        let uses = self.xf * (ratio - 1.0).max(0.0);
        let floor = uses + TAPS as f64 / 2.0 + 2.0;
        self.due = (self.due || self.hit == w) && (w - self.hit) as f64 <= self.xf + 1.0;
        if self.due && self.x >= 1.0 && age > (self.hi + self.look as f64 * self.dec as f64) as i64 {
            // To where the attack comes out `ATTACK_MS` after it came in. (One that comes during a crossfade waits for its
            // end: the head is not there yet.)
            self.due = false;
            let want = (ATTACK_MS as f64 * ms * ratio - (w - self.hit) as f64 * (ratio - 1.0)).max(self.lo).max(floor);
            if (want - d).abs() > 1.0 * ms {
                self.jump(w as f64 - want, 0.0);
            }
        } else if self.x >= 1.0 {
            if ratio > 1.0 && d < floor + 2.0 {
                // Back, but if it can be helped not over an attack just played.
                let mut most = self.hi.min((age - 2 * TAPS as i64) as f64);
                let since = w as f64 - self.hit as f64 - 2.5 * ms;
                let least = (d + self.hop).max(floor + uses + 4.0);
                if since > least {
                    most = most.min(since);
                }
                let (to, rho) = self.seek(w, least, most.max(least + self.dec as f64));
                self.jump(to, rho);
            } else if ratio < 1.0 && d > self.hi {
                let (to, rho) = self.seek(w, self.lo, self.hi - self.hop);
                self.jump(to, rho);
            } else if d > self.hi.max(ATTACK_MS as f64 * ms * ratio) + 2.0 * self.xf || d < floor - 2.0 {
                // (After a knob throw.)
                self.jump(w as f64 - 0.5 * (self.lo + self.hi), 0.0);
            }
        }
        let mut y = self.read(k, row, self.at);
        self.at += ratio;
        if self.x < 1.0 {
            self.x += step;
            // The one being left may not run into what isn't there yet.
            let z = self.read(k, row, self.old.min(w as f64 - TAPS as f64 / 2.0 - 1.0));
            self.old += ratio;
            let (a, b) = fade(self.x, self.rho);
            y = [z[0] * a + y[0] * b, z[1] * a + y[1] * b];
        }
        // Just switched on, there is nothing yet where the head reads: the live sound stands in.
        let have = age as f64 > w as f64 - self.at + TAPS as f64;
        self.there = (self.there + if have { 1.0 / 240.0 } else { -1.0 / 240.0 }).clamp(0.0, 1.0);
        if self.there < 1.0 {
            let g = smoothstep(self.there);
            y = [x[0] + (y[0] - x[0]) * g, x[1] + (y[1] - x[1]) * g];
        }
        y
    }
}

/// Live pitch shifter, stereo, for a whole mix (see the top of the file).
pub struct Shifter {
    sr: f32,
    iso: Isolator,
    heads: [Head; 2],
    w: i64,
    since: i64,
    k: &'static [f32],
    ratio: f64,
    row: usize,
}

impl Shifter {
    pub fn new(sr: f32) -> Shifter {
        let mut s = Shifter {
            sr,
            iso: Isolator::new(sr),
            heads: std::array::from_fn(|b| Head::new(&ROOMS[b], sr)),
            w: 1 << 20,
            since: 0,
            k: kernels(),
            ratio: 1.0,
            row: 0,
        };
        s.reset();
        s
    }
    pub fn reset(&mut self) {
        self.since = self.w;
        self.iso.reset();
        for h in &mut self.heads {
            h.reset(self.w);
        }
    }
    /// Push one frame, return it shifted by `ratio` (2^(semitones/12); half to double).
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, ratio: f64) -> [f32; 2] {
        if ratio != self.ratio {
            self.ratio = ratio;
            self.row = speed_row(ratio);
        }
        let ratio = ratio.clamp(0.25, 2.5);
        let (a, b) = (self.iso.split(0, l), self.iso.split(1, r));
        let bands = [[a.0 + a.1, b.0 + b.1], [a.2, b.2]];
        let mut o = [0f32; 2];
        for (h, x) in self.heads.iter_mut().zip(bands) {
            let y = h.tick(x, self.w, self.w - self.since, ratio, self.sr, self.k, self.row);
            o[0] += y[0];
            o[1] += y[1];
        }
        self.w += 1;
        o
    }
}

// ------------------------------------------------------------------ roll

/// Crossfade at a roll's seam, and when its length changes.
const SEAM_MS: f32 = 5.0;
const CUT_MS: f32 = 2.5;
/// How far ahead of the grid the loop's first attack may lie.
const EARLY_MS: f32 = 14.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Roll {
    pub active: bool,
    /// Ring index of the loop's start, and the read position after it (before it in the seam's crossfade).
    anchor: i64,
    pos: i64,
    /// The seam lies this far before the start.
    early: i64,
    /// Beats, or minus the frames in ms mode, it now loops.
    size: f64,
    /// ms mode: frames into the loop.
    free: f64,
    from: i64,
    left: i64,
    xf: i64,
    rho: f32,
    /// The recording stopped to keep the loop.
    held: bool,
}

/// A block of a roll: frames per loop, its beats (0 = free, in ms), the beat position and beats per frame.
#[derive(Clone, Copy)]
pub struct RollTime {
    pub len: f64,
    pub beats: f64,
    pub phase: f64,
    pub bpf: f64,
}

impl Roll {
    fn go(&mut self, ring: &Ring, to: i64, xf: i64) {
        self.from = self.anchor + self.pos;
        self.pos = to;
        self.xf = xf.max(1);
        self.left = self.xf;
        let (mut ab, mut aa, mut bb) = (0f32, 1e-9f32, 1e-9f32);
        for i in (0..self.xf).step_by(2) {
            let (a, b) = (ring.get(self.from + i), ring.get(self.anchor + to + i));
            ab += a[0] * b[0] + a[1] * b[1];
            aa += a[0] * a[0] + a[1] * a[1];
            bb += b[0] * b[0] + b[1] * b[1];
        }
        self.rho = (ab / (aa * bb).sqrt()).clamp(0.0, 1.0);
    }

    /// On to a loop still being recorded: its head is on the live sound, `to` into a loop from `anchor`.
    fn live(&mut self, ring: &Ring, anchor: i64, to: i64, xf: i64) {
        let (from, now) = (self.anchor + self.pos, anchor + to);
        (self.anchor, self.pos) = (anchor, to);
        if from == now {
            return; // (it is on it already)
        }
        (self.from, self.xf) = (from, xf.max(1));
        self.left = self.xf;
        // (How alike the two are is judged by what came just before: the rest isn't there yet.)
        let (mut ab, mut aa, mut bb) = (0f32, 1e-9f32, 1e-9f32);
        for i in (0..self.xf).step_by(2) {
            let (a, b) = (ring.get(from - i), ring.get(now - i));
            ab += a[0] * b[0] + a[1] * b[1];
            aa += a[0] * a[0] + a[1] * a[1];
            bb += b[0] * b[0] + b[1] * b[1];
        }
        self.rho = (ab / (aa * bb).sqrt()).clamp(0.0, 1.0);
    }

    /// How long before the loop's start its first attack begins.
    fn find_early(&mut self, ring: &Ring, sr: f32) {
        const HOPS: usize = 44;
        let hop = (0.0005 * sr) as i64;
        let ahead = (EARLY_MS * 2.0) as i64; // (hops)
        let mut e = [0f32; HOPS];
        let mut last = ring.get(self.anchor - ahead * hop - 1);
        for (h, e) in e.iter_mut().enumerate() {
            for i in 0..hop {
                let x = ring.get(self.anchor + (h as i64 - ahead) * hop + i);
                *e += (x[0] - last[0]).powi(2) + (x[1] - last[1]).powi(2);
                last = x;
            }
        }
        let top = e.iter().fold(0f32, |a, &b| a.max(b));
        let mut best = (5.0f32, None);
        for h in 4..HOPS {
            let before = e[h - 4..h].iter().sum::<f32>() * 0.25 + 0.02 * top + 1e-12;
            if e[h] / before > best.0 {
                best = (e[h] / before, Some(h as i64));
            }
        }
        self.early = best.1.map_or(0, |h| ((ahead - h + 1) * hop).max(0));
    }

    pub fn run(&mut self, buf: &mut [f32], ring: &mut Ring, mut ctl: Ctl, t: RollTime, on: bool, sr: f32) {
        let whole = t.len.round().max(16.0) as i64;
        let ms = |m: f32| (m * 0.001 * sr) as i64;
        let seam = ms(SEAM_MS).min(whole / 4).max(4);
        let guard = ring.len() as i64 - ms(60.0) - 64;
        let size = if t.beats > 0.0 { t.beats } else { -(whole as f64) };
        for (f, fr) in buf.chunks_exact_mut(2).enumerate() {
            let x = [fr[0], fr[1]];
            if !self.active || (ring.w as i64 - self.anchor) < guard {
                ring.write(x[0], x[1]);
            } else {
                self.held = true;
            }
            let w = ring.w as i64;
            let first = w - ring.valid as i64;
            // Where in the loop the grid is now, and the frames to its next start.
            let part = if t.beats > 0.0 { ((t.phase + f as f64 * t.bpf) / t.beats).rem_euclid(1.0) } else { (self.free / t.len).fract() };
            let here = (part * t.len).round() as i64;
            let togo = ((1.0 - part) * t.len).round() as i64;
            if on && !self.active && ctl.env.v == 0.0 {
                // The loop starts at the last line of the grid: the first time round is the live sound itself.
                let pos = if t.beats > 0.0 { here.min(w - 1 - first).max(0) } else { 0 };
                *self = Roll { active: true, anchor: w - 1 - pos, pos, early: -1, size, ..Roll::default() };
            }
            let (d, m, kf) = ctl.next();
            if !self.active {
                continue;
            }
            if self.left == 0 {
                if self.size != size {
                    let free = size < 0.0;
                    let to = if free { self.pos.rem_euclid(whole) } else if togo <= self.early.max(0) + 2 * seam { -togo } else { here };
                    self.size = size;
                    self.free = to as f64;
                    if self.anchor + to > w - 1 {
                        // Not recorded yet: from the longer loop's own start, or as far back as there is anything (a loop
                        // begun before the recording was silence, over and over).
                        let to = to.min(w - 1 - first).max(0);
                        self.live(ring, w - 1 - to, to, ms(CUT_MS).min(whole / 4));
                        self.early = -1;
                    } else if (to - self.pos).abs() > 1 && self.anchor + to >= first {
                        self.go(ring, to, ms(CUT_MS).min(whole / 4));
                    } else if to < 0 && self.anchor + to < first {
                        self.go(ring, 0, ms(CUT_MS).min(whole / 4));
                    }
                } else if self.pos >= whole / 2 {
                    if self.early < 0 && togo <= ms(EARLY_MS) + seam + 1 {
                        self.early = 0;
                        if self.anchor - ms(EARLY_MS + 1.0) > first {
                            self.find_early(ring, sr);
                        }
                    }
                    let lead = self.early.max(0).min(whole / 4) + seam;
                    let bare = self.anchor - lead <= first;
                    if togo <= if bare { 1 } else { lead } {
                        self.go(ring, if bare { 0 } else { -togo }, seam);
                    } else if self.pos > whole + whole / 2 && togo > 2 * lead {
                        self.go(ring, here.min(w - 1 - self.anchor), seam); // (the track jumped)
                    }
                }
            }
            let mut y = ring.get(self.anchor + self.pos);
            if self.left > 0 {
                let z = ring.get(self.from);
                let (a, b) = fade(1.0 - self.left as f32 / self.xf as f32, self.rho);
                y = [z[0] * a + y[0] * b, z[1] * a + y[1] * b];
                self.from += 1;
                self.left -= 1;
            }
            self.pos += 1;
            self.free += 1.0;
            let mm = quick(m * kf) * (2.0 * d).min(1.0);
            for c in 0..2 {
                fr[c] = x[c] + (y[c] - x[c]) * mm;
            }
            if !on && m == 0.0 {
                self.active = false;
                if std::mem::take(&mut self.held) {
                    ring.reset_valid(); // (what follows doesn't join on)
                }
            }
        }
    }
}

// ------------------------------------------------------------------ vinyl brake

#[derive(Clone, Copy, Debug, Default)]
pub struct Brake {
    pub active: bool,
    read: f64,
    speed: f64,
    low: OnePole,
}

/// The platter's own drag against the brake's pull.
const DRAG: f64 = 0.8;

impl Brake {
    pub fn run(&mut self, buf: &mut [f32], ring: &mut Ring, mut ctl: Ctl, t: f64, on: bool, sr: f32) {
        // w(u) = (1 + 1/DRAG) e^(-c u) - 1/DRAG, 1 at the start and 0 at u = 1: a step a frame.
        let c = (1.0 + DRAG).ln() / t.max(1.0);
        let (k, base) = ((-c).exp(), 1.0 / DRAG);
        for fr in buf.chunks_exact_mut(2) {
            let x = [fr[0], fr[1]];
            ring.write(x[0], x[1]);
            if on && !self.active && ctl.env.v == 0.0 {
                *self = Brake { active: true, read: ring.w as f64 - 1.0, speed: 1.0, low: OnePole::new(22.0, sr) };
            }
            let (d, m, kf) = ctl.next();
            if !self.active {
                continue;
            }
            // The needle leaves the sound over the last few percent, so the stop itself is no click.
            let g = smoothstep((self.speed * 14.0) as f32);
            let y = if g > 0.0 { ring.read_abs(self.read) } else { [0.0; 2] };
            self.read += self.speed;
            self.speed = ((self.speed + base) * k - base).max(0.0);
            if ring.w as f64 - self.read > ring.len() as f64 - 8.0 {
                self.speed = 0.0;
            }
            let mm = quick(m * kf) * (2.0 * d).min(1.0);
            // A slowed kick is a swing below hearing that only moves the speakers.
            let rumble = (4.0 * (1.0 - self.speed) as f32).min(1.0);
            for c in 0..2 {
                let y = (y[c] - rumble * self.low.lp(c, y[c])) * g;
                fr[c] = x[c] + (y - x[c]) * mm;
            }
            if !on && m == 0.0 {
                self.active = false;
            }
        }
    }
}

// ------------------------------------------------------------------ helix

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HelixPhase {
    #[default]
    Armed,
    Engaged,
    Released,
}

#[derive(Clone, Copy, Debug)]
pub struct Helix {
    pub phase: HelixPhase,
    /// It loops the live signal (not the tail of the last time, still ringing).
    live: bool,
    /// The loop's length now, where it goes, and the tape's speed on the way.
    d: f64,
    to: f64,
    v: f64,
    /// Frames until it is there, of how many; the speed goes in and out over `ease` of them.
    left: i64,
    whole: i64,
    ease: f64,
    wet: f32,
    out: f32,
}

impl Default for Helix {
    fn default() -> Self {
        Helix { phase: HelixPhase::Armed, live: true, d: 0.0, to: 0.0, v: 1.0, left: 0, whole: 0, ease: 1.0, wet: 0.0, out: 1.0 }
    }
}

/// Loops fade within about this long once let go.
const RELEASE_S: f32 = 3.0;

/// Straight through up to full scale, round above it.
#[inline]
fn roof(x: f32) -> f32 {
    if x.abs() <= 1.0 {
        x
    } else {
        (1.0 + 0.5 * super::kit::warm(2.0 * (x.abs() - 1.0))).copysign(x)
    }
}

impl Helix {
    pub fn run(&mut self, buf: &mut [f32], ring: &mut Ring, mut ctl: Ctl, t: f64, on: bool, sr: f32, peak: &mut f32) {
        let t = t.round();
        if on && self.phase != HelixPhase::Engaged {
            self.live = self.phase == HelixPhase::Armed;
            self.phase = HelixPhase::Engaged;
            if self.live {
                (self.d, self.to, self.left) = (t, t, 0);
            }
            if self.live {
                self.out = 1.0;
            }
        } else if !on && self.phase == HelixPhase::Engaged {
            self.phase = HelixPhase::Released;
        }
        if t != self.to {
            // At this speed the loop is its new length exactly when all of the old one has passed.
            self.to = t;
            let v = (self.d / t).clamp(0.25, 4.0);
            self.left = if (v - 1.0).abs() < 1e-9 { 1 } else { ((self.d - t) / (v - 1.0)).round().max(1.0) as i64 };
            self.v = 1.0 + (self.d - t) / self.left as f64;
            // (Easing in and out makes it that much longer, at the same speed: the octave is a true one.)
            self.ease = (0.004 * sr as f64).min(self.left as f64 / 4.0).floor().max(1.0);
            self.left += self.ease as i64;
            self.whole = self.left;
        }
        let step = 1.0 / (super::unit::FADE_MS * 0.001 * sr);
        let fall = (-6.9 / (RELEASE_S * sr)).exp();
        let rise = 1.0 / t.max(16.0) as f32;
        let k = kernels();
        let row = speed_row(self.v);
        for fr in buf.chunks_exact_mut(2) {
            let (dep, m, kf) = ctl.next();
            let tap = if self.left == 0 {
                ring.get(ring.w as i64 - self.d as i64)
            } else {
                let (a, k) = kernel(k, row, ring.w as f64 - self.d);
                let mut s = [0f32; 2 * TAPS];
                for (i, s) in s.chunks_exact_mut(2).enumerate() {
                    s.copy_from_slice(&ring.get(a + i as i64));
                }
                let y = crate::interp::dot_stereo(&s, k);
                self.left -= 1;
                self.d = if self.left == 0 {
                    self.to
                } else {
                    let i = (self.whole - self.left) as f64 - 0.5;
                    self.d + (1.0 - self.v) * (i / self.ease).min((self.whole as f64 - i) / self.ease).min(1.0)
                };
                y
            };
            let x = [fr[0], fr[1]];
            // Overlay: the further right, the longer each layer stays; all the way, nothing new comes in.
            let hold = (0.7 + 0.3 * dep / 0.98).min(1.0);
            let rec = 1.0 - hold;
            // The ring goes over from the live signal to its own loop under the on/off ramp.
            let (inp, fb) = if self.phase == HelixPhase::Engaged && self.live {
                (1.0 - m + rec * m, hold * m)
            } else {
                (rec * m, 0.55 + (hold - 0.55) * m)
            };
            let inp = inp * super::unit::edge(ring, sr);
            ring.write(roof(x[0] * inp + tap[0] * fb), roof(x[1] * inp + tap[1] * fb));
            let want = if self.phase == HelixPhase::Released { 1.0 } else { m };
            self.wet += (want - self.wet).clamp(-step, step);
            if self.phase == HelixPhase::Released {
                self.out *= fall;
            } else {
                // (Taken up again while it faded: back to full within a pass, no jump.)
                self.out = (self.out + rise).min(1.0);
            }
            let g = self.wet * self.out * kf * smoothstep(2.0 * dep);
            for c in 0..2 {
                *peak = peak.max((tap[c] * self.out).abs());
                fr[c] = x[c] * (1.0 - m * kf * dep * 0.9) + tap[c] * g;
            }
        }
    }
}
