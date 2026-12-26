//! The pixel patterns: `prepare` once per cue per frame (event lookups, small simulations), then
//! `sample` per pixel. Everything is a pure function of the cue's beat position, so seeking and
//! looping work. Output is emitted light (0..1 per channel, may exceed 1; the caller normalises).

use super::{font, Pattern, PixelFx, PxDir, PxEvents};
use crate::show::{Color, Look};

/// Where in the cue we are.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    /// Beats since the cue started (grid beats, unaffected by the chase-speed override).
    pub b: f32,
    /// Cue length in beats (0 = open-ended: live triggers held).
    pub len: f32,
    /// Absolute grid beat (beat 0 = first downbeat) for bar-synced things.
    pub beat: f64,
}

/// One pixel on the canvas.
#[derive(Clone, Copy, Debug, Default)]
pub struct Px {
    /// 0..1 across the rig (real positions; gaps between bars are real).
    pub x: f32,
    /// 0..1 along the bar (0 = bottom cell).
    pub y: f32,
    /// Fixture index in the cue's group and the group size.
    pub col: u16,
    pub ncol: u16,
    pub row: u16,
    pub nrow: u16,
}

const MAXC: usize = 8;
const MAXR: usize = 32;
const MAXP: usize = MAXC * MAXR;

/// Per-frame state of one cue.
pub struct Frame {
    pub pal: [[f32; 3]; 4],
    pub npal: usize,
    pub b: f32,
    pub len: f32,
    pub p: f32,
    pub beat: f64,
    pub ncol: usize,
    pub nrow: usize,
    // recent events, newest first: (age in beats, event index)
    kicks: [(f32, i32); 8],
    nk: usize,
    snares: [(f32, i32); 6],
    ns: usize,
    strikes: [(f32, i32); 2],
    nstrike: usize,
    bands: [f32; 3],
    env_kick: f32,
    env_snare: f32,
    env_hat: f32,
    // bounce: (column position, height, weight) head + trail; landing (col, age)
    ball: [(f32, f32, f32); 4],
    ball_land: (f32, f32),
    // spectrum per column: level, peak
    spec: [(f32, f32); MAXC],
    // stack grid: colour index + 1 (0 = empty), [col][row]; full-row flash level
    grid: [[u8; MAXR]; MAXC],
    clear_flash: f32,
    // particles: (col position, y)
    parts: [(f32, f32); MAXP],
    nparts: usize,
    assembled: f32,
}

fn c01(c: Color) -> [f32; 3] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0]
}

fn hue(h: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = h - h.floor();
    match h as i32 {
        0 => [1.0, f, 0.0],
        1 => [1.0 - f, 1.0, 0.0],
        2 => [0.0, 1.0, f],
        3 => [0.0, 1.0 - f, 1.0],
        4 => [f, 0.0, 1.0],
        _ => [1.0, 0.0, 1.0 - f],
    }
}

fn hue_of(c: [f32; 3]) -> f32 {
    let (r, g, b) = (c[0], c[1], c[2]);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    if d < 1e-4 {
        return 0.0;
    }
    let h = if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h / 6.0
}

/// Deterministic hash → 0..1.
pub fn h3(a: u64, b: u64, c: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ c.wrapping_mul(0x1656_67B1_9E37_79F9);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 32;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn add(a: &mut [f32; 3], c: [f32; 3], k: f32) {
    a[0] += c[0] * k;
    a[1] += c[1] * k;
    a[2] += c[2] * k;
}

fn maxed(a: &mut [f32; 3], c: [f32; 3], k: f32) {
    a[0] = a[0].max(c[0] * k);
    a[1] = a[1].max(c[1] * k);
    a[2] = a[2].max(c[2] * k);
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn tri(x: f32) -> f32 {
    let f = x.rem_euclid(2.0);
    if f < 1.0 {
        f
    } else {
        2.0 - f
    }
}

/// Triangle over integer steps 0..m (ping-pong position after i hops).
fn tri_i(i: i64, m: i64) -> i64 {
    if m <= 0 {
        return 0;
    }
    let p = i.rem_euclid(2 * m);
    if p <= m {
        p
    } else {
        2 * m - p
    }
}

impl Frame {
    /// Palette colour i (cycled).
    pub fn pc(&self, i: usize) -> [f32; 3] {
        self.pal[i % self.npal.max(1)]
    }

    /// Smooth gradient through the palette, t in 0..1 (not cyclic).
    pub fn grad(&self, t: f32) -> [f32; 3] {
        let n = self.npal.max(1);
        if n == 1 {
            return self.pal[0];
        }
        let x = t.clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (x.floor() as usize).min(n - 2);
        lerp3(self.pal[i], self.pal[i + 1], x - i as f32)
    }

    /// Cyclic gradient (plasma).
    fn cyc(&self, t: f32) -> [f32; 3] {
        let n = self.npal.max(1);
        let x = t.rem_euclid(1.0) * n as f32;
        let i = x.floor() as usize % n;
        lerp3(self.pal[i], self.pal[(i + 1) % n], smooth(x - x.floor()))
    }
}

// ------------------------------------------------------------------ events

/// Recent events ≤ b (newest first) from a sorted list; the event index is its position.
fn recent_list(list: &[f32], b: f32, horizon: f32, out: &mut [(f32, i32)]) -> usize {
    let n = list.partition_point(|&t| t <= b);
    let mut k = 0;
    let mut i = n;
    while i > 0 && k < out.len() {
        i -= 1;
        let age = b - list[i];
        if age > horizon {
            break;
        }
        out[k] = (age, i as i32);
        k += 1;
    }
    k
}

/// Recent grid events at `phase + k * every` (k ≥ 0), newest first.
fn recent_grid(b: f32, every: f32, phase: f32, horizon: f32, out: &mut [(f32, i32)]) -> usize {
    if b < phase {
        return 0;
    }
    let last = ((b - phase) / every).floor() as i64;
    let mut k = 0;
    let mut i = last;
    while i >= 0 && k < out.len() {
        let age = b - (phase + i as f32 * every);
        if age > horizon {
            break;
        }
        out[k] = (age, i as i32);
        k += 1;
        i -= 1;
    }
    k
}

fn kicks_of<'a>(fx: &'a PixelFx) -> Option<&'a [f32]> {
    fx.events.as_ref().filter(|e| !e.kicks.is_empty()).map(|e| e.kicks.as_slice())
}
fn snares_of<'a>(fx: &'a PixelFx) -> Option<&'a [f32]> {
    fx.events.as_ref().filter(|e| !e.snares.is_empty()).map(|e| e.snares.as_slice())
}
fn hats_of<'a>(fx: &'a PixelFx) -> Option<&'a [f32]> {
    fx.events.as_ref().filter(|e| !e.hats.is_empty()).map(|e| e.hats.as_slice())
}

fn recent_kicks(fx: &PixelFx, b: f32, horizon: f32, out: &mut [(f32, i32)]) -> usize {
    match kicks_of(fx) {
        Some(l) => recent_list(l, b, horizon, out),
        None => recent_grid(b, 1.0, 0.0, horizon, out),
    }
}
fn recent_snares(fx: &PixelFx, b: f32, horizon: f32, out: &mut [(f32, i32)]) -> usize {
    match snares_of(fx) {
        Some(l) => recent_list(l, b, horizon, out),
        None => recent_grid(b, 2.0, 1.0, horizon, out),
    }
}
fn last_age(list: Option<&[f32]>, b: f32, every: f32, phase: f32) -> f32 {
    let mut o = [(0.0, 0); 1];
    let n = match list {
        Some(l) => recent_list(l, b, 64.0, &mut o),
        None => recent_grid(b, every, phase, 64.0, &mut o),
    };
    if n == 0 {
        f32::INFINITY
    } else {
        o[0].0
    }
}

/// Band levels (low, mid, high) and the hit envelopes at beat b.
fn levels_at(fx: &PixelFx, b: f32) -> ([f32; 3], f32, f32, f32) {
    let ek = (-last_age(kicks_of(fx), b, 1.0, 0.0) * 5.0).exp();
    let es = (-last_age(snares_of(fx), b, 2.0, 1.0) * 4.0).exp();
    let eh = (-last_age(hats_of(fx), b, 1.0, 0.5) * 8.0).exp();
    let bands = fx.events.as_ref().and_then(|e: &PxEvents| e.bands_at(b)).unwrap_or_else(|| {
        let m = 0.8 + 0.2 * (b * std::f32::consts::PI / 8.0).sin();
        [0.75 * m, 0.55 * m, 0.45 * m]
    });
    (bands, ek, es, eh)
}

fn spectrum_level(fx: &PixelFx, b: f32, u: f32) -> f32 {
    let (bd, ek, es, eh) = levels_at(fx, b);
    let low = bd[0] * (0.55 + 0.45 * ek);
    let mid = bd[1] * (0.6 + 0.4 * es);
    let high = bd[2] * (0.5 + 0.5 * eh);
    let v = if u < 0.5 { low + (mid - low) * (u * 2.0) } else { mid + (high - mid) * ((u - 0.5) * 2.0) };
    (v * 1.1).clamp(0.0, 1.0)
}

// ------------------------------------------------------------------ prepare

/// Per-frame state for one cue over a canvas of `ncol` fixtures × `nrow` rows.
pub fn prepare(fx: &PixelFx, ctx: &Ctx, base: &Look, ncol: usize, nrow: usize) -> Box<Frame> {
    let mut f = Box::new(Frame::blank());
    prepare_into(&mut f, fx, ctx, base, ncol, nrow);
    f
}

impl Frame {
    pub fn blank() -> Frame {
        Frame {
            pal: [[0.0; 3]; 4],
            npal: 1,
            b: 0.0,
            len: 0.0,
            p: 0.0,
            beat: 0.0,
            ncol: 1,
            nrow: 1,
            kicks: [(0.0, 0); 8],
            nk: 0,
            snares: [(0.0, 0); 6],
            ns: 0,
            strikes: [(0.0, 0); 2],
            nstrike: 0,
            bands: [0.0; 3],
            env_kick: 0.0,
            env_snare: 0.0,
            env_hat: 0.0,
            ball: [(0.0, 0.0, 0.0); 4],
            ball_land: (0.0, f32::INFINITY),
            spec: [(0.0, 0.0); MAXC],
            grid: [[0; MAXR]; MAXC],
            clear_flash: 0.0,
            parts: [(0.0, 0.0); MAXP],
            nparts: 0,
            assembled: 0.0,
        }
    }
}

/// Fill `f` (reused, no allocation) for this frame.
pub fn prepare_into(f: &mut Frame, fx: &PixelFx, ctx: &Ctx, base: &Look, ncol: usize, nrow: usize) {
    let seed = fx.seed as u64;
    // palette
    if fx.colors.is_empty() {
        let c0 = [base.color[0] / 255.0, base.color[1] / 255.0, base.color[2] / 255.0];
        let m = c0[0].max(c0[1]).max(c0[2]);
        let c0 = if m < 0.05 { [1.0, 1.0, 1.0] } else { [c0[0] / m, c0[1] / m, c0[2] / m] };
        let h = hue_of(c0);
        f.pal = [c0, hue(h + 0.33), [1.0, 1.0, 1.0], hue(h + 0.66)];
        f.npal = 3;
    } else {
        let n = fx.colors.len().min(4);
        for i in 0..4 {
            f.pal[i] = c01(fx.colors[i % n]);
        }
        f.npal = n;
    }
    f.b = ctx.b;
    f.len = ctx.len;
    f.p = if ctx.len > 0.0 { (ctx.b / ctx.len).clamp(0.0, 1.0) } else { 0.0 };
    f.beat = ctx.beat;
    f.ncol = ncol.max(1);
    f.nrow = nrow.max(1);
    let b = ctx.b;
    let (bands, ek, es, eh) = levels_at(fx, b);
    f.bands = bands;
    f.env_kick = ek;
    f.env_snare = es;
    f.env_hat = eh;
    f.nk = 0;
    f.ns = 0;
    f.nstrike = 0;
    let sp = fx.speed_beats.max(0.0625);
    match fx.pattern {
        Pattern::Shockwave => {
            let horizon = sp * 1.6 + fx.decay * 3.0;
            f.nk = recent_kicks(fx, b, horizon, &mut f.kicks);
        }
        Pattern::Sparks => {
            let horizon = fx.decay.max(0.1) * 1.2 + 0.2;
            f.ns = recent_snares(fx, b, horizon, &mut f.snares);
        }
        Pattern::Lightning => {
            // impacts, else snares thinned by density, else every 4 bars-ish on the grid
            let ev = fx.events.as_ref();
            let mut tmp = [(0.0f32, 0i32); 6];
            let n = match ev {
                Some(e) if !e.impacts.is_empty() || !e.snares.is_empty() => {
                    let mut k = 0;
                    if !e.impacts.is_empty() {
                        k = recent_list(&e.impacts, b, 1.2, &mut tmp);
                    }
                    if k == 0 {
                        k = recent_list(&e.snares, b, 1.2, &mut tmp);
                        // thin snares: keep a density share
                        let mut j = 0;
                        for i in 0..k {
                            if h3(seed, tmp[i].1 as u64, 91) < 0.15 + 0.6 * fx.density {
                                tmp[j] = tmp[i];
                                j += 1;
                            }
                        }
                        k = j;
                    }
                    k
                }
                _ => {
                    let k = recent_grid(b, 2.0, 1.0, 1.2, &mut tmp);
                    let mut j = 0;
                    for i in 0..k {
                        if h3(seed, tmp[i].1 as u64, 91) < 0.2 + 0.6 * fx.density {
                            tmp[j] = tmp[i];
                            j += 1;
                        }
                    }
                    j
                }
            };
            for i in 0..n.min(2) {
                f.strikes[i] = tmp[i];
            }
            f.nstrike = n.min(2);
        }
        Pattern::Bounce => prepare_bounce(f, fx, b),
        Pattern::Spectrum => {
            let g = 1.0 + 3.0 * fx.gravity;
            for c in 0..f.ncol.min(MAXC) {
                let u = band_u(c, f.ncol, fx.mirror);
                let lvl = spectrum_level(fx, b, u);
                let mut peak = lvl;
                for k in 1..=8 {
                    let a = k as f32 * 0.125;
                    peak = peak.max(spectrum_level(fx, b - a, u) - g * a * a);
                }
                f.spec[c] = (lvl, peak);
            }
        }
        Pattern::Stack => prepare_stack(f, fx, b, ctx.len),
        Pattern::Particles => prepare_particles(f, fx, b, ctx.len),
        _ => {}
    }
}

fn band_u(col: usize, ncol: usize, mirror: bool) -> f32 {
    if ncol <= 1 {
        return 0.0;
    }
    let u = col as f32 / (ncol - 1) as f32;
    if mirror {
        (2.0 * u - 1.0).abs()
    } else {
        u
    }
}

fn prepare_bounce(f: &mut Frame, fx: &PixelFx, b: f32) {
    let m = (f.ncol as i64 - 1).max(0);
    let height = (0.95 - 0.55 * fx.gravity).clamp(0.2, 1.0);
    // hop i runs from kick i to kick i+1 (≤ 1.5 beats; then the ball rests until the next kick)
    let pos_at = |bb: f32| -> (f32, f32, f32, f32) {
        let (k0, k1, i) = match kicks_of(fx) {
            Some(l) => {
                let n = l.partition_point(|&t| t <= bb);
                if n == 0 {
                    return (0.0, 0.0, 0.0, f32::INFINITY);
                }
                let k0 = l[n - 1];
                let k1 = l.get(n).copied().unwrap_or(k0 + 1.0);
                (k0, k1, n as i64 - 1)
            }
            None => {
                if bb < 0.0 {
                    return (0.0, 0.0, 0.0, f32::INFINITY);
                }
                let i = bb.floor();
                (i, i + 1.0, i as i64)
            }
        };
        let dur = (k1 - k0).clamp(0.25, 1.5);
        let u = ((bb - k0) / dur).clamp(0.0, 1.0);
        let ca = tri_i(i, m) as f32;
        let cb = tri_i(i + 1, m) as f32;
        (ca + (cb - ca) * u, height * 4.0 * u * (1.0 - u), ca, bb - k0)
    };
    let (cx, y, land_col, age) = pos_at(b);
    f.ball[0] = (cx, y, 1.0);
    for k in 1..4 {
        let dt = fx.decay.max(0.02) * 0.33 * k as f32;
        let (tx, ty, _, _) = pos_at(b - dt);
        f.ball[k] = (tx, ty, 0.55f32.powi(k as i32));
    }
    f.ball_land = (land_col, age);
}

fn prepare_stack(f: &mut Frame, fx: &PixelFx, b: f32, len: f32) {
    let nc = f.ncol.min(MAXC);
    let nr = f.nrow.min(MAXR);
    for c in f.grid.iter_mut() {
        c.fill(0);
    }
    f.clear_flash = 0.0;
    let len = if len > 0.0 { len } else { 32.0 };
    let seed = fx.seed as u64;
    let fall = fx.speed_beats.max(0.125);
    // plan all blocks (deterministic): heights 2–4, column chosen among those with room
    let mut heights = [0usize; MAXC];
    let mut plan: [(u8, u8, u8); 96] = [(0, 0, 0); 96];
    let mut nb = 0;
    let target = (nc * nr) as f32 * 0.9;
    let mut filled = 0usize;
    while nb < plan.len() && (filled as f32) < target {
        let bh = 2 + (h3(seed, nb as u64, 3) * 3.0) as usize;
        let start = (h3(seed, nb as u64, 5) * nc as f32) as usize;
        let mut col = None;
        for k in 0..nc {
            let c = (start + k) % nc;
            if heights[c] + bh.min(nr) <= nr {
                col = Some(c);
                break;
            }
        }
        let Some(c) = col.or_else(|| (0..nc).find(|&c| heights[c] < nr)) else { break };
        let bh = bh.min(nr - heights[c]);
        plan[nb] = (c as u8, heights[c] as u8, bh as u8);
        heights[c] += bh;
        filled += bh;
        nb += 1;
    }
    if nb == 0 {
        return;
    }
    let span = (len - 1.0 - fall).max(1.0);
    let clear_at = len - 1.0;
    for (i, &(c, h0, bh)) in plan[..nb].iter().enumerate() {
        let s = span * i as f32 / nb as f32;
        if b < s {
            break;
        }
        let colour = (i % 3) as u8 + 1;
        let u = ((b - s) / fall).clamp(0.0, 1.0);
        // gravity: bottom falls from the top to h0, accelerating
        let bottom = nr as f32 + (h0 as f32 - nr as f32) * (u * u);
        let r0 = bottom.round().max(0.0) as usize;
        for r in r0..(r0 + bh as usize).min(nr) {
            f.grid[c as usize][r] = colour;
        }
    }
    if b >= clear_at {
        let a = b - clear_at;
        f.clear_flash = if a < 0.5 { 1.0 - a * 2.0 } else { 0.0 };
        if a >= 0.5 {
            for c in f.grid.iter_mut() {
                c.fill(0);
            }
        } else {
            // full rows flash (marked 4), the rest stays
            for r in 0..nr {
                if (0..nc).all(|c| f.grid[c][r] != 0) {
                    for c in 0..nc {
                        f.grid[c][r] = 4;
                    }
                }
            }
        }
    }
}

fn prepare_particles(f: &mut Frame, fx: &PixelFx, b: f32, len: f32) {
    let nc = f.ncol.min(MAXC);
    let nr = f.nrow.min(MAXR);
    let len = if len > 0.0 { len } else { 16.0 };
    let p = (b / (len * 0.85)).clamp(0.0, 1.0);
    let ease = |t: f32| 1.0 - (1.0 - t).powi(3);
    let a = match fx.direction {
        PxDir::Out | PxDir::Down => 1.0 - ease((b / (len * 0.6)).clamp(0.0, 1.0)),
        _ => ease(p),
    };
    f.assembled = a;
    let seed = fx.seed as u64;
    let mut k = 0;
    for c in 0..nc {
        for r in 0..nr {
            let (hx, hy, hp) = (h3(seed, c as u64, r as u64 * 3 + 1), h3(seed, c as u64, r as u64 * 3 + 2), h3(seed, c as u64, r as u64 * 3 + 3));
            let sx = hx * (nc as f32 - 1.0) + 0.7 * (b * 0.6 + hp * 6.3).sin();
            let sy = (hy + 0.12 * (b * 0.8 + hp * 4.1).sin()).rem_euclid(1.0);
            let hy0 = (r as f32 + 0.5) / nr as f32;
            f.parts[k] = (sx + (c as f32 - sx) * a, sy + (hy0 - sy) * a);
            k += 1;
        }
    }
    f.nparts = k;
}

// ------------------------------------------------------------------ sample

/// Emitted light at one pixel (0..1 per channel, may exceed 1).
pub fn sample(fx: &PixelFx, f: &Frame, px: &Px) -> [f32; 3] {
    if crate::spatial::pixel::is_spatial(fx.pattern) {
        return crate::spatial::pixel::sample(fx, f, px); // [spatial] (floor handled there)
    }
    let mut e = [0.0f32; 3];
    let b = f.b;
    let seed = fx.seed as u64;
    let sp = fx.speed_beats.max(0.0625);
    let cellh = 1.0 / f.nrow as f32;
    let col = px.col as usize;
    let ncol = f.ncol;
    let colf = px.col as f32;
    match fx.pattern {
        Pattern::Waterfall => {
            let y = if fx.direction == PxDir::Up { 1.0 - px.y } else { px.y };
            let t = sp;
            let g = fx.gravity.clamp(0.0, 1.0);
            let v0 = (1.0 - g) / t;
            let acc = 2.0 * g / (t * t);
            let dt = 1.0 / (0.6 + 3.4 * fx.density.clamp(0.0, 1.0));
            let keep = if fx.events.as_ref().is_some_and(|e| !e.bands.is_empty()) { 0.45 + 0.55 * f.bands[2] } else { 0.8 };
            let k1 = (b / dt).floor() as i64;
            let k0 = ((b - t - 0.6 - fx.decay * 2.0) / dt).floor() as i64 - 1;
            for k in k0.max(-1)..=k1 {
                let hk = h3(seed, col as u64 + 101, k as u64);
                if h3(seed, col as u64 + 211, k as u64) > keep {
                    continue;
                }
                let s = (k as f32 + 0.85 * hk) * dt;
                let tau = b - s;
                if tau < 0.0 {
                    continue;
                }
                if tau <= t {
                    let yh = 1.0 - v0 * tau - 0.5 * acc * tau * tau;
                    let v = v0 + acc * tau;
                    let trail = (v * fx.decay.max(0.02)).max(0.08);
                    let d = y - yh;
                    if d.abs() <= cellh * 0.6 {
                        maxed(&mut e, lerp3(f.pc(0), f.pc(2), 0.6), 1.0);
                    } else if d > 0.0 && d <= trail {
                        let k = (1.0 - d / trail).powf(1.5);
                        maxed(&mut e, lerp3(f.pc(0), f.pc(1), d / trail), k);
                    }
                } else {
                    let a = tau - t;
                    if a < 0.6 {
                        let k = (-a * 7.0).exp() * (1.0 - y / 0.22).max(0.0);
                        maxed(&mut e, f.pc(2), k);
                    }
                }
            }
        }
        Pattern::Matrix => {
            let tail = 0.35 + fx.decay.max(0.0);
            let cyc = 1.0 + tail;
            for j in 0..2u64 {
                let v = (0.7 + 0.6 * h3(seed, col as u64, j)) / sp;
                let pos = ((b * v + h3(seed, col as u64, j + 7) * cyc) / cyc).rem_euclid(1.0) * cyc;
                let yh = 1.0 - pos;
                let d = px.y - yh;
                if d.abs() <= cellh * 0.55 {
                    maxed(&mut e, f.pc(2), 1.0);
                } else if d > 0.0 && d <= tail {
                    let fl = 0.55 + 0.45 * h3(seed, (col * 64 + px.row as usize) as u64, (b * 8.0).floor() as u64);
                    maxed(&mut e, lerp3(f.pc(0), f.pc(1), d / tail), (1.0 - d / tail).powi(2) * fl);
                }
            }
        }
        Pattern::Fire => {
            let lvl = if fx.events.is_some() { 0.6 * f.bands[0] + 0.4 * f.env_kick } else { 0.55 + 0.35 * f.env_kick };
            let height = 0.3 + 0.6 * lvl.clamp(0.0, 1.0);
            let rise = 1.6 / sp;
            let n = fbm(px.x * 6.0 + colf * 1.7, px.y * 3.5 - b * rise, b * 0.35 + seed as f32);
            let heat = (n * 1.35 - px.y / height + 0.3).clamp(0.0, 1.0);
            let col3 = if heat < 0.5 { lerp3(f.pc(0), f.pc(1), heat * 2.0) } else { lerp3(f.pc(1), f.pc(2), (heat - 0.5) * 2.0) };
            add(&mut e, col3, smooth(heat * 1.4));
        }
        Pattern::Plasma | Pattern::Kaleido => {
            let (mut x, mut y) = (px.x, px.y);
            if fx.pattern == Pattern::Kaleido {
                x = (x - 0.5).abs() * 2.0;
                y = (y - 0.5).abs() * 2.0;
            } else if fx.mirror {
                x = (x - 0.5).abs() * 2.0;
            }
            let w = std::f32::consts::TAU / sp;
            let (xs, ys) = (x * 4.0, y * 1.5);
            let v = (xs * 3.0 + b * w).sin() + (ys * 4.0 - b * w * 0.7).sin() + ((xs + ys) * 2.2 + b * w * 1.3).sin() + (((xs - 2.0).powi(2) + (ys - 0.75).powi(2) * 4.0).sqrt() * 3.0 - b * w).sin();
            let c = f.cyc(v / 8.0 + 0.5 + b / (4.0 * sp));
            add(&mut e, c, 0.35 + 0.65 * (0.5 + 0.5 * (v * 1.5).sin()));
        }
        Pattern::Scanner => {
            let w = 0.05 + 0.25 * fx.size;
            let vertical = matches!(fx.direction, PxDir::Up | PxDir::Down);
            let off = if fx.mirror || !vertical { 0.0 } else { col as f32 / ncol as f32 * 0.5 };
            let ph = b / sp * 2.0 + off * 2.0;
            let pos = tri(ph);
            let dir = if ph.rem_euclid(2.0) < 1.0 { 1.0 } else { -1.0 };
            let coord = if vertical {
                if fx.direction == PxDir::Down {
                    1.0 - px.y
                } else {
                    px.y
                }
            } else if fx.mirror {
                (px.x - 0.5).abs() * 2.0
            } else if fx.direction == PxDir::Left {
                1.0 - px.x
            } else {
                px.x
            };
            let d = coord - pos;
            if d.abs() <= w {
                maxed(&mut e, f.pc(0), 1.0 - d.abs() / w * 0.6);
            }
            let behind = -d * dir;
            if behind > 0.0 {
                let tl = (fx.decay.max(0.02) * 2.0 / sp).max(0.05);
                maxed(&mut e, f.pc(1), (-behind / tl).exp() * 0.8);
            }
        }
        Pattern::Wipe => {
            let k = (b / sp).floor() as i64;
            let u = (b / sp) - k as f32;
            let coord = dir_coord(fx.direction, px, fx.mirror);
            let soft = 0.01;
            let t = ((u * (1.0 + soft) - coord) / soft).clamp(0.0, 1.0);
            let n = f.npal.max(1) as i64;
            let newc = f.pc(k.rem_euclid(n) as usize);
            let oldc = f.pc((k - 1).rem_euclid(n) as usize);
            add(&mut e, lerp3(oldc, newc, t), 1.0);
            add(&mut e, [1.0, 1.0, 1.0], (-(coord - u).abs() / 0.03).exp() * 0.5);
        }
        Pattern::Barcode => {
            let col = if fx.mirror { col.min(ncol.saturating_sub(1).saturating_sub(col)) } else { col };
            let step = (b / sp).floor() as i64 as u64;
            let mut row = px.row as u64;
            if h3(seed, step, 99) < 0.2 {
                row = (row + (h3(seed, step, 98) * f.nrow as f32) as u64) % f.nrow as u64;
            }
            let seglen = 1 + (h3(seed, step, col as u64 + 50) * 4.0) as u64;
            let seg = row / seglen;
            let dens = (fx.density + 0.3 * f.env_hat).clamp(0.0, 1.0);
            let mut on = h3(seed, step * 131 + seg, col as u64) < dens;
            if h3(seed, step, 77) < 0.12 {
                on = !on;
            }
            if on {
                let ci = (h3(seed, step + seg, col as u64 + 9) * f.npal as f32) as usize;
                add(&mut e, f.pc(ci), 1.0);
            }
        }
        Pattern::Helix => {
            let x = if fx.mirror { (px.x - 0.5).abs() * 2.0 } else { px.x };
            let phi = std::f32::consts::TAU * (x * 1.2 + b / sp);
            let (s, c) = phi.sin_cos();
            let w = 0.07 + 0.1 * fx.size;
            let ya = 0.5 + 0.38 * s;
            let yb = 0.5 - 0.38 * s;
            let ga = (-((px.y - ya) / w).powi(2)).exp() * (0.4 + 0.6 * (0.5 + 0.5 * c));
            let gb = (-((px.y - yb) / w).powi(2)).exp() * (0.4 + 0.6 * (0.5 - 0.5 * c));
            add(&mut e, f.pc(0), ga);
            add(&mut e, f.pc(1), gb);
            if (px.y - 0.5).abs() < 0.38 * s.abs() && col % 2 == 0 {
                add(&mut e, f.pc(2), 0.07);
            }
        }
        Pattern::Sequencer => {
            let nr = f.nrow;
            let cycle = nr as f32 * sp;
            let c = (b / cycle).floor();
            let in_cycle = b - c * cycle;
            let play = (in_cycle / sp).floor() as usize;
            let s = if fx.direction == PxDir::Down { nr - 1 - px.row as usize } else { px.row as usize };
            let ts = c * cycle + s as f32 * sp;
            let lane = if fx.mirror { [2usize, 1, 0, 1, 2][((col as f32 / (ncol.max(2) - 1) as f32) * 4.0).round() as usize] } else { col % 4 };
            let active = lane_hit(fx, lane, ts - sp * 0.5, ts + sp * 0.5);
            let lc = f.pc(lane.min(2));
            if s == play {
                if active {
                    add(&mut e, lerp3(lc, [1.0, 1.0, 1.0], 0.5), 1.0);
                } else {
                    add(&mut e, f.pc(1), 0.12);
                }
            } else if active {
                add(&mut e, lc, if s < play { 0.55 } else { 0.22 });
            }
        }
        Pattern::Text => {
            let text = if fx.text.is_empty() { "SUMMIT" } else { fx.text.as_str() };
            let gx = col as i32 - (ncol as i32 - 5) / 2;
            if (0..5).contains(&gx) {
                let rt = (f.nrow - 1 - px.row as usize) as f32;
                let off = b / sp;
                let q = (rt + off).floor() as i64;
                let chars: usize = text.chars().count();
                let tape = (chars * 8 + 8) as i64;
                let q = q.rem_euclid(tape);
                let gi = (q / 8) as usize;
                let gr = (q % 8) as usize;
                if gi < chars && gr < 7 {
                    let ch = text.chars().nth(gi).unwrap_or(' ');
                    if font::glyph(ch)[gr] >> (4 - gx) & 1 == 1 {
                        add(&mut e, f.pc(gi), 1.0);
                    }
                }
            }
        }
        Pattern::Comet => {
            let n = ncol as f32;
            let tail = fx.decay.max(0.1) / sp;
            let rev = matches!(fx.direction, PxDir::Left | PxDir::Down);
            for k in 0..if fx.mirror { 2 } else { 1 } {
                let c = if k == 1 { ncol - 1 - col } else { col };
                let along = if c % 2 == 0 { px.y } else { 1.0 - px.y };
                let sp_ = c as f32 + along;
                let mut head = (b / sp).rem_euclid(n);
                if rev {
                    head = n - head;
                }
                let mut d = if rev { sp_ - head } else { head - sp_ };
                if d < 0.0 {
                    d += n;
                }
                if d < cellh * 0.7 {
                    maxed(&mut e, f.pc(2), 1.0);
                } else if d <= tail {
                    maxed(&mut e, f.grad(d / tail), (1.0 - d / tail).powi(2));
                }
            }
        }
        Pattern::Bounce => {
            let r = 0.06 + 0.22 * fx.size;
            for k in 0..if fx.mirror { 2 } else { 1 } {
                let c = if k == 1 { (ncol - 1) as f32 - colf } else { colf };
                for (i, &(bx, by, w)) in f.ball.iter().enumerate() {
                    let wc = (1.0 - (c - bx).abs()).max(0.0);
                    let wy = (1.0 - (px.y - by).abs() / r).max(0.0);
                    if wc > 0.0 && wy > 0.0 {
                        maxed(&mut e, if i == 0 { lerp3(f.pc(0), f.pc(2), 0.35) } else { f.pc(1) }, wc * wy * w);
                    }
                }
                let (lc, age) = f.ball_land;
                if age < 0.4 && (c - lc).abs() < 0.5 {
                    maxed(&mut e, f.pc(2), (1.0 - age / 0.4) * (1.0 - px.y / 0.25).max(0.0));
                }
            }
        }
        Pattern::Alternate => {
            let k = (b / sp).floor() as i64;
            let parity = match fx.direction {
                PxDir::Left | PxDir::Right => col % 2,
                PxDir::Up | PxDir::Down => (px.y >= 0.5) as usize,
                _ => (col + (px.y >= 0.5) as usize) % 2,
            };
            let on = (parity as i64 + k).rem_euclid(2) == 0;
            let t = if fx.decay > 0.0 { ((b - k as f32 * sp) / fx.decay).clamp(0.0, 1.0) } else { 1.0 };
            let (now, prev) = if on { (1.0, fx.floor) } else { (fx.floor, 1.0) };
            let lvl = prev + (now - prev) * t;
            add(&mut e, f.pc(parity), lvl);
            return e; // floor already in
        }
        Pattern::Shockwave => {
            let w = 0.03 + 0.12 * fx.size;
            let dx = px.x - 0.5;
            let dy = (px.y - 0.5) * 0.25;
            let dist = (dx * dx + dy * dy).sqrt();
            for i in 0..f.nk {
                let (a, idx) = f.kicks[i];
                let r = if fx.direction == PxDir::In { 0.62 - a / sp * 0.7 } else { a / sp * 0.7 };
                let fade = (-a / fx.decay.max(0.05)).exp();
                let k = (-((dist - r) / w).powi(2)).exp() * fade;
                maxed(&mut e, f.pc(idx.max(0) as usize), k);
                if a < 0.12 && dist < 0.1 && fx.direction != PxDir::In {
                    maxed(&mut e, f.pc(2), 1.0 - a / 0.12);
                }
            }
        }
        Pattern::Spectrum => {
            let (lvl, peak) = f.spec[col.min(MAXC - 1)];
            let y = if fx.direction == PxDir::Down { 1.0 - px.y } else { px.y };
            if y < lvl {
                add(&mut e, f.grad(y), 1.0);
            } else if (y - peak).abs() < cellh * 0.6 && peak > cellh {
                add(&mut e, f.pc(2), 0.9);
            }
        }
        Pattern::Sparks => {
            let life = fx.decay.max(0.1);
            let g = 3.0 + 5.0 * fx.gravity;
            let per = 3 + (fx.density.clamp(0.0, 1.0) * 9.0) as u64;
            for i in 0..f.ns {
                let (a, idx) = f.snares[i];
                if a > life {
                    continue;
                }
                for j in 0..per {
                    let hs = idx as u64 * 64 + j;
                    let x0 = h3(seed, hs, 1) * (ncol as f32 - 1.0);
                    let y0 = 0.35 + 0.55 * h3(seed, hs, 2);
                    let vx = (h3(seed, hs, 3) - 0.5) * 2.5;
                    let vy = 0.5 + 1.3 * h3(seed, hs, 4);
                    let sx = x0 + vx * a;
                    let sy = y0 + vy * a - 0.5 * g * a * a;
                    if sy < -0.05 {
                        continue;
                    }
                    // a spark lights the bar it's nearest and the cell it's in (+ a soft neighbour)
                    let wc = (1.0 - (colf - sx).abs() / 0.5).max(0.0).sqrt();
                    let wy = (1.0 - (px.y - sy).abs() / (1.5 * cellh).max(0.07)).max(0.0);
                    if wc * wy > 0.0 {
                        let k = (1.0 - a / life).sqrt() * wc * wy;
                        add(&mut e, lerp3(f.pc(2), f.pc(0), a / life), k);
                    }
                }
            }
        }
        Pattern::Lightning => {
            for i in 0..f.nstrike {
                let (a, idx) = f.strikes[i];
                let fl = flicker(a);
                if fl <= 0.0 {
                    continue;
                }
                add(&mut e, f.pc(0), 0.22 * fl);
                // the bolt grows down in the first 1/20 beat
                let rt = f.nrow - 1 - px.row as usize;
                if (rt as f32) > f.nrow as f32 * (a / 0.05) {
                    continue;
                }
                let mut c = (h3(seed, idx as u64, 1) * ncol as f32) as i64;
                for r in 1..=rt {
                    if r % 3 == 0 {
                        let h = h3(seed, idx as u64 * 97 + r as u64, 2);
                        if h < 0.2 {
                            c -= 1;
                        } else if h > 0.8 {
                            c += 1;
                        }
                        c = c.clamp(0, ncol as i64 - 1);
                    }
                }
                if c == col as i64 {
                    maxed(&mut e, f.pc(2), fl);
                }
            }
        }
        Pattern::Stack => {
            let r = (px.row as usize).min(MAXR - 1);
            let v = f.grid[col.min(MAXC - 1)][r];
            if v == 4 {
                add(&mut e, f.pc(2), f.clear_flash.max(0.3) * 1.2);
            } else if v > 0 {
                add(&mut e, f.pc(v as usize - 1), 0.9);
            }
        }
        Pattern::Particles => {
            let mut acc = 0.0f32;
            let mut cc = [0.0f32; 3];
            let nr = f.nrow.min(MAXR);
            for (k, &(sx, sy)) in f.parts[..f.nparts].iter().enumerate() {
                let wc = (1.0 - (colf - sx).abs() / 0.5).max(0.0);
                if wc <= 0.0 {
                    continue;
                }
                let wy = (1.0 - (px.y - sy).abs() * nr as f32 / 1.2).max(0.0);
                let w = wc * wy;
                if w > 0.0 {
                    acc += w;
                    add(&mut cc, f.grad((k % nr) as f32 / nr as f32), w);
                }
            }
            if acc > 0.0 {
                let k = acc.min(1.0);
                add(&mut e, [cc[0] / acc, cc[1] / acc, cc[2] / acc], k);
            }
            if f.assembled > 0.98 && fx.direction != PxDir::Out {
                let a = (f.b - f.len * 0.85).max(0.0);
                add(&mut e, f.pc(2), (1.0 - a / 0.75).max(0.0) * 0.6);
            }
        }
        Pattern::Meter => {
            let p = f.p;
            let level = ((p * p * (3.0 - 2.0 * p)) * f.nrow as f32).ceil() / f.nrow as f32;
            let y = match fx.direction {
                PxDir::Down => 1.0 - px.y,
                _ if fx.mirror => 1.0 - (px.y - 0.5).abs() * 2.0,
                _ => px.y,
            };
            let lvl = if fx.mirror { level } else { level };
            let pulse = (-(f.beat.rem_euclid(1.0) as f32) * 5.0).exp();
            if f.len > 0.0 && f.len - f.b < 1.0 {
                let on = ((f.b * 8.0).floor() as i64) % 2 == 0;
                add(&mut e, f.pc(2), if on { 1.0 } else { 0.15 });
            } else if y < lvl - cellh {
                add(&mut e, f.grad(y), 0.65 + 0.2 * pulse);
            } else if y < lvl {
                add(&mut e, lerp3(f.grad(y), [1.0, 1.0, 1.0], 0.5), 0.75 + 0.25 * pulse);
            } else {
                add(&mut e, f.pc(0), 0.05);
            }
        }
        _ => {} // [spatial] sampled in spatial/pixel.rs
    }
    if fx.floor > 0.0 {
        maxed(&mut e, f.pc(0), fx.floor);
    }
    e
}

/// Direction as a 0..1 coordinate the wavefront travels along.
fn dir_coord(d: PxDir, px: &Px, mirror: bool) -> f32 {
    match d {
        PxDir::Down => 1.0 - px.y,
        PxDir::Up => px.y,
        PxDir::Right if mirror => 1.0 - (px.x - 0.5).abs() * 2.0,
        PxDir::Left if mirror => (px.x - 0.5).abs() * 2.0,
        PxDir::Right => px.x,
        PxDir::Left => 1.0 - px.x,
        PxDir::Out => (px.x - 0.5).abs() * 2.0,
        PxDir::In => 1.0 - (px.x - 0.5).abs() * 2.0,
    }
}

fn flicker(a: f32) -> f32 {
    match a {
        a if a < 0.0 => 0.0,
        a if a < 0.05 => 1.0,
        a if a < 0.1 => 0.15,
        a if a < 0.16 => 1.0,
        a if a < 0.22 => 0.25,
        a if a < 0.3 => 0.9,
        a => (-(a - 0.3) * 6.0).exp() * 0.9,
    }
}

/// Is there an event of drum lane `lane` (0 kick, 1 snare, 2 hat, 3 off-beat hat / stab) in [a, b)?
fn lane_hit(fx: &PixelFx, lane: usize, a: f32, b: f32) -> bool {
    let in_list = |l: &[f32]| {
        let i = l.partition_point(|&t| t < a);
        i < l.len() && l[i] < b
    };
    let grid = |every: f32, phase: f32| {
        let k = ((a - phase) / every).ceil();
        phase + k * every < b
    };
    match lane {
        0 => kicks_of(fx).map(in_list).unwrap_or_else(|| grid(1.0, 0.0)),
        1 => snares_of(fx).map(in_list).unwrap_or_else(|| grid(2.0, 1.0)),
        2 => hats_of(fx).map(in_list).unwrap_or_else(|| grid(0.5, 0.0)),
        _ => hats_of(fx).map(in_list).unwrap_or_else(|| grid(1.0, 0.5)) && !lane_hit(fx, 0, a, b),
    }
}

// ------------------------------------------------------------------ noise

fn vnoise(x: f32, y: f32, z: f32) -> f32 {
    let (xi, yi, zi) = (x.floor(), y.floor(), z.floor());
    let (xf, yf, zf) = (smooth(x - xi), smooth(y - yi), smooth(z - zi));
    let h = |dx: f32, dy: f32, dz: f32| h3((xi + dx) as i64 as u64, (yi + dy) as i64 as u64, (zi + dz) as i64 as u64);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = l(h(0.0, 0.0, 0.0), h(1.0, 0.0, 0.0), xf);
    let x10 = l(h(0.0, 1.0, 0.0), h(1.0, 1.0, 0.0), xf);
    let x01 = l(h(0.0, 0.0, 1.0), h(1.0, 0.0, 1.0), xf);
    let x11 = l(h(0.0, 1.0, 1.0), h(1.0, 1.0, 1.0), xf);
    l(l(x00, x10, yf), l(x01, x11, yf), zf)
}

fn fbm(x: f32, y: f32, z: f32) -> f32 {
    0.6 * vnoise(x, y, z) + 0.3 * vnoise(x * 2.1, y * 2.1, z * 1.7) + 0.1 * vnoise(x * 4.3, y * 4.3, z * 2.9)
}

// ------------------------------------------------------------------ Build on pixel bars

/// The Build effect on a pixel bar: a fill meter. `base` is the Build look for this fixture,
/// `p` the build progress; cells below the level carry it, the meniscus pulses white on the
/// beat, above stays at a glow.
pub fn build_meter(base: &Look, p: f32, beat: f64, y: f32, cellh: f32) -> Look {
    let level = (p.clamp(0.0, 1.0) * (1.0 + cellh)).min(1.0);
    let pulse = (-(beat.rem_euclid(1.0) as f32) * 5.0).exp();
    if y < level - cellh {
        *base
    } else if y < level {
        let mut c = base.color;
        for v in c.iter_mut().take(3) {
            *v += (255.0 - *v) * 0.6 * pulse;
        }
        Look { color: c, intensity: (base.intensity * (0.85 + 0.3 * pulse)).min(1.0) }
    } else {
        Look { color: base.color, intensity: base.intensity * 0.08 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barcode_respects_mirror() {
        let mut fx = PixelFx::preset(Pattern::Barcode);
        fx.mirror = true;
        let base = Look { color: [255.0, 0.0, 80.0, 0.0, 0.0, 0.0], intensity: 1.0 };
        let (ncol, nrow) = (5usize, 16usize);
        for k in 0..20 {
            let b = k as f32 * 0.5;
            let f = prepare(&fx, &Ctx { b, len: 32.0, beat: b as f64 }, &base, ncol, nrow);
            for r in 0..nrow {
                for c in 0..ncol {
                    let px_l = Px { x: c as f32 / (ncol - 1) as f32, y: (r as f32 + 0.5) / nrow as f32, col: c as u16, ncol: ncol as u16, row: r as u16, nrow: nrow as u16 };
                    let cr = ncol - 1 - c;
                    let px_r = Px { x: cr as f32 / (ncol - 1) as f32, y: px_l.y, col: cr as u16, ncol: ncol as u16, row: r as u16, nrow: nrow as u16 };
                    assert_eq!(sample(&fx, &f, &px_l), sample(&fx, &f, &px_r), "b={b} r={r} c={c}");
                }
            }
        }
    }
}
