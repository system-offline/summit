//! [flash] The photosensitivity limit, at the very end of the render: whatever the decks, live pads, control
//! surface or pixel patterns ask for, no quarter of the rig flashes together more than `limit` times in any second.
//!
//! The rule follows the broadcast / WCAG one (three flashes a second, a quarter of the field), read strictly:
//! - a flash = a light rising by a tenth of its range out of a dip as deep; brightness is the strongest emitter, so
//!   deep red and blue count like white (their luminance would hide them);
//! - saturated red counts by itself (red ↔ blue at one level is a flash), at half the rise and half the area;
//! - the rig's mean level counts too: two halves flashing in turn, with dark between, add up.
//!
//! Over the limit the rig goes to a pulse: every light holds the brightest look it was asked for since the last
//! beat, hits on the beat (or the slowest of ½, 1, 2, 4 … beats that fits the limit) and falls softly to a third.
//! So a strobe becomes a beat pulse in its own colours, and a drop's hit, being on the beat, still lands. Lights
//! that hold steady keep holding, and when only some lights are too fast, only those pulse. It lets go on a beat, once what is asked for has been under the limit.
//!
//! No allocation after `new`; `limit` 0 costs one compare.
use crate::pixels::{PixelMap, RenderPx};
use crate::show::Look;
use crate::venue::{ChannelKind, Venue};

/// A tenth of the range up, out of a dip as deep.
const RISE: f32 = 0.10;
const RED_RISE: f32 = 0.05;
/// Share of the rig that has to flash.
const AREA: f32 = 0.25;
const RED_AREA: f32 = 0.125;
/// The window, a DMX frame longer than a second: what a camera or an eye sees starts and ends mid-frame.
const WINDOW: f64 = 1.025;
/// Lights that rise within this long (s) of each other flash together; a light running along the rig does not.
const TOGETHER: f64 = 0.08;
/// A look asked for within this long (s) is what the next beat plays (a strobe's dark half is shorter).
const HOLD: f64 = 0.35;
/// The pulse falls to this share of its peak.
const FLOOR: f32 = 0.3;
pub const LIMITS: [u8; 3] = [0, 3, 5];

/// Counts one signal's flashes.
#[derive(Clone, Copy, Debug)]
struct Meter {
    ext: f32,
    high: bool,
    at: [f64; 6],
    k: u8,
}

impl Default for Meter {
    fn default() -> Self {
        Meter { ext: 0.0, high: false, at: [f64::NEG_INFINITY; 6], k: 0 }
    }
}

impl Meter {
    #[inline]
    fn rises(&self, x: f32, th: f32) -> bool {
        !self.high && x >= self.ext + th
    }
    #[inline]
    fn push(&mut self, x: f32, th: f32, now: f64) -> bool {
        if self.high {
            if x > self.ext {
                self.ext = x;
            } else if x <= self.ext - th {
                (self.high, self.ext) = (false, x);
            }
        } else if x >= self.ext + th {
            (self.high, self.ext) = (true, x);
            self.at[self.k as usize] = now;
            self.k = (self.k + 1) % 6;
            return true;
        } else if x < self.ext {
            self.ext = x;
        }
        false
    }
    #[inline]
    fn count(&self, now: f64) -> u8 {
        self.at.iter().filter(|t| now - **t < WINDOW).count() as u8
    }
    /// It has just risen: flashes together with whatever else did.
    #[inline]
    fn fresh(&self, now: f64) -> bool {
        now - self.at[(self.k as usize + 5) % 6] < TOGETHER
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Pair {
    lum: Meter,
    red: Meter,
}

impl Pair {
    fn rises(&self, v: (f32, f32)) -> (bool, bool) {
        (self.lum.rises(v.0, RISE), self.red.rises(v.1, RED_RISE))
    }
    fn push(&mut self, v: (f32, f32), now: f64) {
        self.lum.push(v.0, RISE, now);
        self.red.push(v.1, RED_RISE, now);
    }
    fn count(&self, now: f64) -> (u8, u8) {
        (self.lum.count(now), self.red.count(now))
    }
}

/// One light: a fixture, or a cell of a pixel bar.
#[derive(Clone, Copy, Debug)]
struct Unit {
    /// Its share of the rig (all add up to 1).
    w: f32,
    raw: Pair,
    out: Pair,
    /// The brightest look asked for lately, its level, when.
    peak: Look,
    peak_l: f32,
    peak_t: f64,
    /// What the pulse plays, and how far it has fallen.
    held: Look,
    e: f32,
    last: Look,
}

/// Brightness 0..1 (the strongest emitter) and how much of it is saturated red.
#[inline]
fn level(l: &Look) -> (f32, f32) {
    let c = &l.color;
    let i = l.intensity / 255.0;
    let m = c.iter().copied().fold(0.0f32, f32::max);
    let sum = c[0] + c[1] + c[2] + c[3] + c[4];
    (m * i, if c[0] >= 0.8 * sum { c[0] * i } else { 0.0 })
}

/// What the limit is and whether it is holding the rig back right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlashStatus {
    pub limit: u8,
    pub limiting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FlashLimiter {
    units: Vec<Unit>,
    /// Per fixture: first unit, number of units.
    fixtures: Vec<(u32, u32)>,
    raw_mean: Pair,
    out_mean: Pair,
    limiting: bool,
    slot: f64,
    gate_t: f64,
    /// When the rig as a whole was last over (its mean level, not just some lights).
    whole_t: f64,
    /// Share of the rig (0..1) sent darker or brighter than asked for in this frame.
    pub changed: f32,
    calm_since: f64,
    last_now: f64,
    limit: u8,
}

impl FlashLimiter {
    pub fn new(map: &PixelMap, venue: &Venue) -> FlashLimiter {
        let mut s = FlashLimiter::default();
        // (a fog machine is no part of the rig's area)
        let lit = |f: &crate::venue::Fixture| f.channels.iter().any(|c| matches!(c.kind, ChannelKind::Intensity | ChannelKind::Red | ChannelKind::Green | ChannelKind::Blue | ChannelKind::White | ChannelKind::Amber | ChannelKind::Uv));
        let lights = venue.fixtures.iter().filter(|f| lit(f)).count().max(1);
        for (fi, f) in venue.fixtures.iter().enumerate() {
            let n = map.fx.get(fi).map(|f| f.cells.max(1)).unwrap_or(1) as u32;
            s.fixtures.push((s.units.len() as u32, n));
            let w = if lit(f) { 1.0 / (n as f32 * lights as f32) } else { 0.0 };
            s.units.extend((0..n).map(|_| Unit { w, raw: Pair::default(), out: Pair::default(), peak: Look::DARK, peak_l: 0.0, peak_t: f64::NEG_INFINITY, held: Look::DARK, e: 0.0, last: Look::DARK }));
        }
        s
    }

    pub fn status(&self) -> FlashStatus {
        FlashStatus { limit: self.limit, limiting: self.limiting }
    }

    /// Beats between the pulse's hits: the fastest that stays under the limit at this tempo.
    pub fn step_beats(bpm: f64, limit: u8) -> f64 {
        let hz = if bpm.is_finite() && bpm > 1.0 { bpm / 60.0 } else { 2.0 };
        [0.5, 1.0, 2.0, 4.0, 8.0].into_iter().find(|p| hz / p <= 0.95 * limit as f64).unwrap_or(16.0)
    }

    /// `cut`: a blackout: dark at once.
    pub fn apply(&mut self, looks: &mut [Look], px: &mut RenderPx, beat: f64, bpm: f64, now: f64, limit: u8, cut: bool) {
        if limit == 0 || self.fixtures.len() != looks.len() {
            if self.limit != 0 {
                self.limit = 0;
                self.limiting = false;
            }
            return;
        }
        self.limit = limit;
        if now < self.last_now {
            // the clock was set back: what was counted belongs to another time line
            for u in &mut self.units {
                for m in [&mut u.raw.lum, &mut u.raw.red, &mut u.out.lum, &mut u.out.red] {
                    m.at = [f64::NEG_INFINITY; 6];
                }
                u.peak_t = f64::NEG_INFINITY;
            }
            for m in [&mut self.raw_mean, &mut self.out_mean] {
                (m.lum.at, m.red.at) = ([f64::NEG_INFINITY; 6], [f64::NEG_INFINITY; 6]);
            }
            (self.calm_since, self.gate_t, self.whole_t) = (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        }
        let dt = (now - self.last_now).clamp(0.0, 0.25) as f32;
        self.last_now = now;
        // what is asked for, and whether passing it on would be one flash too many
        let (mut mean, mut over, mut asked) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), (0.0f32, 0.0f32));
        for (fi, &(u0, n)) in self.fixtures.iter().enumerate() {
            for k in 0..n {
                let u = &mut self.units[(u0 + k) as usize];
                let l = if n > 1 && !px.uniform { px.cells[px.map.fx[fi].cell0 as usize + k as usize] } else { looks[fi] };
                let v = level(&l);
                mean = (mean.0 + u.w * v.0, mean.1 + u.w * v.1);
                u.raw.push(v, now);
                if cut {
                    (u.peak_l, u.peak) = (0.0, Look::DARK);
                } else if v.0 >= u.peak_l || now - u.peak_t > HOLD {
                    (u.peak_l, u.peak, u.peak_t) = (v.0, l, now);
                }
                let r = u.raw.count(now);
                asked = (asked.0 + u.w * (r.0 > limit && u.raw.lum.fresh(now)) as u8 as f32, asked.1 + u.w * (r.1 > limit && u.raw.red.fresh(now)) as u8 as f32);
                let (up, o) = (u.out.rises(v), u.out.count(now));
                let new = (up.0 || u.out.lum.fresh(now), up.1 || u.out.red.fresh(now));
                over = (over.0 + u.w * (o.0 + up.0 as u8 > limit && new.0) as u8 as f32, over.1 + u.w * (o.1 + up.1 as u8 > limit && new.1) as u8 as f32);
            }
        }
        self.raw_mean.push(mean, now);
        let r = self.raw_mean.count(now);
        let calm = asked.0 < AREA && asked.1 < RED_AREA && r.0 <= limit && r.1 <= limit;
        if !calm {
            self.calm_since = now;
        }
        let o = self.out_mean.count(now);
        let up = self.out_mean.rises(mean);
        let too_much = over.0 >= AREA || over.1 >= RED_AREA || o.0 + up.0 as u8 > limit || o.1 + up.1 as u8 > limit;

        if r.0 > limit || r.1 > limit || o.0 + up.0 as u8 > limit || o.1 + up.1 as u8 > limit {
            self.whole_t = now;
        }
        self.changed = 0.0;
        // only some lights are too fast: the others play on as asked
        let some = now - self.whole_t > 0.5 && o.0 < limit && o.1 < limit;

        let p = Self::step_beats(bpm, limit);
        let secs = p * 60.0 / if bpm.is_finite() && bpm > 1.0 { bpm } else { 120.0 };
        let slot = (beat / p).floor();
        // (a held platter stops the beat, not the strobe over it: time keeps the pulse going)
        let gate = slot != self.slot || now - self.gate_t > 1.5 * secs;
        self.slot = slot;
        if gate {
            self.gate_t = now;
        }
        if !self.limiting {
            if !too_much {
                for (fi, &(u0, n)) in self.fixtures.iter().enumerate() {
                    for k in 0..n {
                        let l = if n > 1 && !px.uniform { px.cells[px.map.fx[fi].cell0 as usize + k as usize] } else { looks[fi] };
                        let u = &mut self.units[(u0 + k) as usize];
                        u.last = l;
                        u.out.push(level(&l), now);
                    }
                }
                self.out_mean.push(mean, now);
                return;
            }
            self.limiting = true;
            for u in &mut self.units {
                (u.held, u.e) = (u.last, 1.0);
            }
        } else if gate && !too_much && now - self.calm_since > 0.5 {
            self.limiting = false;
        }

        let phase = ((now - self.gate_t) / secs).clamp(0.0, 1.0) as f32;
        let fall = FLOOR + (1.0 - FLOOR) * (1.0 - phase).powi(2);
        // a hit only where the count has room for it
        let open = gate && o.0 < limit && o.1 < limit;
        let free = !self.limiting; // let go this frame: what is asked for goes out as it is
        let mut sent = (0.0f32, 0.0f32);
        for (fi, &(u0, n)) in self.fixtures.iter().enumerate() {
            let cell0 = if n > 1 { px.map.fx[fi].cell0 as usize } else { 0 };
            for k in 0..n {
                let u = &mut self.units[(u0 + k) as usize];
                let l = if n > 1 && !px.uniform { px.cells[cell0 + k as usize] } else { looks[fi] };
                let c = u.out.count(now);
                let r = u.raw.count(now);
                let was = level(&u.last).0;
                let out = if free {
                    l
                } else if cut {
                    Look { color: l.color, intensity: 0.0 }
                } else if some && r.0 <= limit && r.1 <= limit && {
                    let up = u.out.rises(level(&l));
                    c.0 + up.0 as u8 <= limit && c.1 + up.1 as u8 <= limit
                } {
                    (u.held, u.e) = (l, 1.0);
                    l
                } else if open && c.0 < limit && c.1 < limit {
                    (u.held, u.e) = (u.peak, 1.0);
                    u.peak
                } else if r.0 == 0 && r.1 == 0 {
                    // steady for a second: it just holds (or drifts)
                    let v = level(&l).0;
                    let top = was + if c.0 < limit && c.1 < limit { 0.5 * dt } else { 0.0 };
                    u.held = Look { color: l.color, intensity: if v > top { l.intensity * top / v } else { l.intensity } };
                    u.e = 1.0;
                    u.held
                } else {
                    // falling from its hit, never under what it is asked to hold nor over what it was last asked for
                    let h = level(&u.held).0;
                    let ask = if h > 0.0 { (u.peak_l / h).min(1.0) } else { 0.0 };
                    u.e = u.e.min(fall).min(ask);
                    Look { color: u.held.color, intensity: u.held.intensity * u.e }
                };
                u.last = out;
                self.changed += u.w * ((level(&out).0 - level(&l).0).abs() > 0.05) as u8 as f32;
                let v = level(&out);
                u.out.push(v, now);
                sent = (sent.0 + u.w * v.0, sent.1 + u.w * v.1);
                if n > 1 {
                    px.cells[cell0 + k as usize] = out;
                } else {
                    looks[fi] = out;
                }
            }
            if n > 1 {
                looks[fi] = crate::pixels::summarize(&px.cells[cell0..cell0 + n as usize]);
            }
        }
        if self.fixtures.iter().any(|f| f.1 > 1) {
            px.uniform = false;
        }
        self.out_mean.push(sent, now);
    }
}
