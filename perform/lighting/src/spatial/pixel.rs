//! [spatial] Pixel families: segment effects on the pixel bars (16 RGB segments each, driven
//! directly on CH2–49; the bars' own programs on CH50–53 stay at 0). They are `pixels::Pattern`
//! variants, so the renderer, the gallery, live triggers and the 8-ch fallback all work as for the
//! other patterns; the sampling lives here.
//!
//! Every family is stepped on the beat grid and quantised to whole segments (crisp cells, not
//! blur), uses the cue's palette (the scheme's colours: base, accent, contrast) and keeps
//! everything else black.
//!
//! | pattern | what it does | parameters |
//! |---|---|---|
//! | `cascade` | a segment falls down every bar with a tail, the five bars staggered as a wave | speed_beats = one fall; density = drops per fall; decay = tail (share of the bar); mirror = the wave starts at the centre bar; direction up = rising |
//! | `rise` | the bars fill bottom → top across the cue, one step per beat, meniscus flashing on the beat | mirror = the centre bar leads; direction down = from the top |
//! | `bar_chase` | one whole bar at a time, left → right (left = reverse) | speed_beats = a step; decay = tail (steps / 4); gravity = acceleration |
//! | `bar_pairs` | mirror pairs of bars, outside → in (`in`) or inside → out (`out`), like the wedge sweeps | as bar_chase |
//! | `centre_out` | a ring opens from the middle segment of each bar to both ends (`in`: closes) | speed_beats = one ring; mirror = staggered from the centre bar |
//! | `glitter` | random segments sparkle on each hi-hat and die fast | density = cells per hat; decay = afterglow (beats) |
//! | `vu` | each bar a level meter of the bass with the kick, peak dot falling | mirror = from the middle of the bar both ways |
//! | `scan` | a comet scans across the bars, one row band lower each pass, back and forth | speed_beats = a pass; size = band height; decay = tail; mirror = two comets from the edges |
//!
//! `size` < 1 on cascade / bar_chase / bar_pairs / centre_out / rise = spread: only the bars
//! within that share of the rig around the centre play.

use crate::pixels::effects::{h3, Frame, Px};
use crate::pixels::{CatalogEntry, Pattern, PixelFx, PxDir};
use crate::show::Color;

pub const FAMILIES: [Pattern; 8] = [Pattern::Cascade, Pattern::Rise, Pattern::BarChase, Pattern::BarPairs, Pattern::CentreOut, Pattern::Glitter, Pattern::Vu, Pattern::Scan];

pub fn is_spatial(p: Pattern) -> bool {
    FAMILIES.contains(&p)
}

pub fn name(p: Pattern) -> Option<&'static str> {
    Some(match p {
        Pattern::Cascade => "cascade",
        Pattern::Rise => "rise",
        Pattern::BarChase => "bar_chase",
        Pattern::BarPairs => "bar_pairs",
        Pattern::CentreOut => "centre_out",
        Pattern::Glitter => "glitter",
        Pattern::Vu => "vu",
        Pattern::Scan => "scan",
        _ => return None,
    })
}

/// Mirror-symmetric across the rig (bar i and bar n-1-i alike) at the presets.
pub fn symmetric(id: &str) -> bool {
    matches!(id, "rise" | "bar_pairs" | "centre_out" | "vu")
}

/// The families' tasteful defaults (`PixelFx::preset`).
pub fn preset(f: &mut PixelFx) {
    f.size = 1.0;
    f.gravity = 0.0;
    match f.pattern {
        Pattern::Cascade => {
            f.speed_beats = 2.0;
            f.density = 0.0;
            f.decay = 0.35;
            f.direction = PxDir::Down;
        }
        Pattern::Rise => f.direction = PxDir::Up,
        Pattern::BarChase => {
            f.speed_beats = 0.5;
            f.decay = 0.5;
            f.direction = PxDir::Right;
        }
        Pattern::BarPairs => {
            f.speed_beats = 1.0;
            f.decay = 0.4;
            f.direction = PxDir::In;
        }
        Pattern::CentreOut => {
            f.speed_beats = 1.0;
            f.decay = 0.3;
            f.direction = PxDir::Out;
        }
        Pattern::Glitter => {
            f.density = 0.5;
            f.decay = 0.2;
        }
        Pattern::Vu => f.direction = PxDir::Up,
        Pattern::Scan => {
            f.speed_beats = 2.0;
            f.size = 0.25;
            f.decay = 0.45;
            f.direction = PxDir::Right;
        }
        _ => {}
    }
}

/// A family under a motif variation (see `spatial::Variation`).
pub fn varied(pattern: Pattern, v: &super::Variation, colors: Vec<Color>) -> PixelFx {
    let mut f = PixelFx::preset(pattern);
    f.speed_beats = (f.speed_beats / v.speed.max(0.0625)).max(0.0625);
    if pattern != Pattern::Scan && pattern != Pattern::Glitter {
        f.size = v.spread.clamp(0.0, 1.0);
    }
    if v.density > 0.0 {
        f.density = v.density.clamp(0.0, 1.0);
    }
    if v.invert {
        f.direction = match f.direction {
            PxDir::Down => PxDir::Up,
            PxDir::Up => PxDir::Down,
            PxDir::Left => PxDir::Right,
            PxDir::Right => PxDir::Left,
            PxDir::In => PxDir::Out,
            PxDir::Out => PxDir::In,
        };
    }
    if v.accel > 0 {
        f.gravity = (v.accel.min(3) as f32) / 3.0;
    }
    f.decay *= v.tail.max(0.0);
    f.floor = v.floor.clamp(0.0, 1.0);
    f.colors = colors;
    f
}

pub fn catalog() -> Vec<CatalogEntry> {
    use Pattern::*;
    let e = |p: Pattern, label, label_ja, group, about, about_ja, reacts| CatalogEntry { pattern: name(p).unwrap_or(""), label, label_ja, group, about, about_ja, reacts, defaults: PixelFx::preset(p) };
    vec![
        e(Cascade, "Cascade", "カスケード", "within", "A segment falls down every bar on the beat, trailing a tail; the bars follow as a wave", "拍に合わせて各バーをセグメントが尾を引いて落ち、バーが波のように続く", "grid"),
        e(Rise, "Rising fill", "上昇フィル", "section", "The bars fill bottom to top across the build, one step a beat", "ビルドでバーが下から上へ 1 拍ずつ満ちていく", "progress"),
        e(BarChase, "Bar chase", "バーチェイス", "across", "One whole bar at a time, running across the rig", "1 本ずつバー全体がリグを走る", "grid"),
        e(BarPairs, "Bar pairs", "バーペア", "across", "Mirror pairs of bars, outside in (or inside out), like the wedge sweeps", "鏡像のバーのペアが外から内へ（内から外へ）、ウェッジのスイープと同じ", "grid"),
        e(CentreOut, "Centre-out", "センターアウト", "within", "A ring opens from the middle of each bar to both ends", "各バーの中央から両端へリングが開く", "grid"),
        e(Glitter, "Glitter", "グリッター", "audio", "Random segments sparkle on every hi-hat", "ハイハットごとにランダムなセグメントがきらめく", "hats"),
        e(Vu, "VU level", "VU レベル", "audio", "Each bar a level meter of the bass, peak dot falling", "各バーが低音のレベルメーター、ピークが落ちる", "bands"),
        e(Scan, "Scan", "スキャン", "across", "A comet scans across the bars, one row lower each pass", "彗星がバーを横切り、1 往復ごとに 1 段下がる", "grid"),
    ]
}

// ------------------------------------------------------------------ sampling

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn scale(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

/// Column distance from the centre of the rig, 0 (centre) … 1 (edge), by group index.
fn dcen(col: usize, ncol: usize) -> f32 {
    if ncol <= 1 {
        return 0.0;
    }
    let c = (ncol as f32 - 1.0) / 2.0;
    (col as f32 - c).abs() / c
}

/// Recent events ≤ b, newest first (age, index), from a sorted list or a grid.
fn recent(list: Option<&[f32]>, every: f32, phase: f32, b: f32, horizon: f32, out: &mut [(f32, i64); 8]) -> usize {
    let mut k = 0;
    match list {
        Some(l) => {
            let mut i = l.partition_point(|&t| t <= b);
            while i > 0 && k < out.len() {
                i -= 1;
                let age = b - l[i];
                if age > horizon {
                    break;
                }
                out[k] = (age, i as i64);
                k += 1;
            }
        }
        None => {
            if b < phase {
                return 0;
            }
            let mut i = ((b - phase) / every).floor() as i64;
            while i >= 0 && k < out.len() {
                let age = b - (phase + i as f32 * every);
                if age > horizon {
                    break;
                }
                out[k] = (age, i);
                k += 1;
                i -= 1;
            }
        }
    }
    k
}

fn bass_level(fx: &PixelFx, b: f32) -> f32 {
    let low = fx.events.as_ref().and_then(|e| e.bands_at(b)).map(|x| x[0]).unwrap_or_else(|| 0.7 + 0.2 * (b * std::f32::consts::PI / 8.0).sin());
    let kicks = fx.events.as_ref().filter(|e| !e.kicks.is_empty()).map(|e| e.kicks.as_slice());
    let mut o = [(0.0, 0); 8];
    let n = recent(kicks, 1.0, 0.0, b, 4.0, &mut o);
    let ek = if n > 0 { (-o[0].0 * 5.0).exp() } else { 0.0 };
    (0.15 + 0.85 * low * (0.55 + 0.45 * ek)).clamp(0.0, 1.0)
}

/// Emitted light at one pixel for the spatial families (`effects::sample` hands them here).
pub fn sample(fx: &PixelFx, f: &Frame, px: &Px) -> [f32; 3] {
    let nrow = f.nrow.max(1);
    let ncol = f.ncol.max(1);
    let col = (px.col as usize).min(ncol - 1);
    let row = ((px.y * nrow as f32).floor() as usize).min(nrow - 1); // 0 = bottom segment
    let b = f.b;
    let sp = fx.speed_beats.max(0.0625);
    let dc = dcen(col, ncol);
    let floor = fx.floor.clamp(0.0, 1.0);
    // the palette: base + accent from the scheme; without colours, the cue's colour alone (one hue,
    // not the generic fallback's hue rotation)
    let (c0, c1) = (f.pc(0), if fx.colors.len() >= 2 { f.pc(1) } else { f.pc(0) });
    let bg = scale(c0, floor);
    let out = |c: [f32; 3], lv: f32| -> [f32; 3] {
        let lv = lv.clamp(0.0, 1.0);
        let e = scale(c, lv);
        [e[0].max(bg[0]), e[1].max(bg[1]), e[2].max(bg[2])]
    };
    // spread: bars outside the share around the centre stay dark
    let spread_ok = !matches!(fx.pattern, Pattern::Glitter | Pattern::Scan | Pattern::Vu) && fx.size < 0.999;
    if spread_ok && dc > fx.size + 1e-3 {
        return bg;
    }
    match fx.pattern {
        Pattern::Cascade => {
            // the wave: bar offsets across one fall (mirror: from the centre bar out)
            let stagger = if fx.mirror { dc * 0.5 } else if ncol > 1 { col as f32 / ncol as f32 } else { 0.0 };
            let heads = 1 + (fx.density.clamp(0.0, 1.0) * 2.0).round() as usize;
            let tail = (fx.decay.max(0.0) * nrow as f32).max(1.0);
            let r = if fx.direction == PxDir::Up { row } else { nrow - 1 - row }; // cells from the start end
            let mut best = 0.0f32;
            for h in 0..heads {
                let t = (b / sp - stagger + h as f32 / heads as f32).rem_euclid(1.0);
                let head = (t * nrow as f32).floor() as i64; // cells travelled this fall
                let d = head - r as i64; // > 0: behind the head (the trail)
                let lv = if d == 0 {
                    1.0
                } else if d > 0 && (d as f32) <= tail {
                    (1.0 - d as f32 / (tail + 1.0)).powf(1.6)
                } else {
                    0.0
                };
                best = best.max(lv);
            }
            out(lerp3(c0, c1, if best < 1.0 { 0.5 * (1.0 - best) } else { 0.0 }), best)
        }
        Pattern::Rise => {
            let len = f.len.max(1.0);
            // one step per beat (beat-locked), accelerating: the top fills fastest
            let pb = (b.floor() / len).clamp(0.0, 1.0);
            let ease = pb.powf(1.4);
            let lead = if fx.mirror { (1.0 - dc) * 1.5 } else { dc * 1.0 };
            let filled = (ease * nrow as f32 + lead).floor().min(nrow as f32) as usize;
            let r = if fx.direction == PxDir::Down { nrow - 1 - row } else { row };
            let pulse = (-(b.rem_euclid(1.0)) * 5.0).exp();
            if len - b < 1.0 {
                // last beat: the whole bar on, flashing on the 16ths
                let on = ((b * 4.0).floor() as i64) % 2 == 0;
                return out(c1, if on { 1.0 } else { 0.25 });
            }
            if r + 1 < filled {
                out(c0, 0.7)
            } else if r + 1 == filled {
                out(lerp3(c0, c1, 0.6), 0.75 + 0.25 * pulse)
            } else {
                bg
            }
        }
        Pattern::BarChase | Pattern::BarPairs => {
            let fam = match (fx.pattern, fx.direction) {
                (Pattern::BarPairs, PxDir::Out) => super::Family::PairsOut,
                (Pattern::BarPairs, _) => super::Family::PairsIn,
                (_, PxDir::In | PxDir::Out) => super::Family::Bounce,
                _ => super::Family::Chase,
            };
            let mut s = super::SweepFx::new(fam);
            s.step_beats = sp;
            s.tail = fx.decay.max(0.0) * 4.0;
            s.reverse = fx.pattern == Pattern::BarChase && fx.direction == PxDir::Left;
            s.accel = (fx.gravity.clamp(0.0, 1.0) * 3.0).round() as u8;
            let (_, lv) = super::sweep_look(&s, b as f64, f.len as f64, col, ncol, [0.0; 6]);
            // the lit bar carries a gentle base → accent gradient up its length
            let y = (row as f32 + 0.5) / nrow as f32;
            out(lerp3(c0, c1, 0.5 * y), lv)
        }
        Pattern::CentreOut => {
            let stagger = if fx.mirror { dc * 0.5 } else { 0.0 };
            let t = (b / sp - stagger).rem_euclid(1.0);
            let half = nrow as f32 / 2.0;
            let ring = (t * half).floor(); // 0 = the middle pair of segments
            let dist = ((row as f32 + 0.5) - half).abs().floor(); // 0 … half-1
            let pos = if fx.direction == PxDir::In { half - 1.0 - dist } else { dist };
            let d = ring - pos;
            let tail = (fx.decay.max(0.0) * half).max(1.0);
            let lv = if d == 0.0 {
                1.0
            } else if d > 0.0 && d <= tail {
                (1.0 - d / (tail + 1.0)).powf(1.6)
            } else {
                0.0
            };
            out(lerp3(c0, c1, (1.0 - lv) * 0.5), lv)
        }
        Pattern::Glitter => {
            let hats = fx.events.as_ref().filter(|e| !e.hats.is_empty()).map(|e| e.hats.as_slice());
            let mut o = [(0.0, 0); 8];
            let dec = fx.decay.max(0.03);
            let n = recent(hats, 0.5, 0.0, b, dec * 4.0, &mut o);
            let seed = fx.seed as u64;
            let cell = (col * nrow + row) as u64;
            let p = 0.06 + 0.3 * fx.density.clamp(0.0, 1.0);
            let mut e = bg;
            for &(age, i) in o.iter().take(n) {
                let hsh = h3(seed, i as u64 + 977, cell);
                if hsh < p {
                    let lv = (-age / dec).exp();
                    let c = if hsh < p * 0.25 { c1 } else { c0 };
                    let x = scale(c, lv);
                    e = [e[0].max(x[0]), e[1].max(x[1]), e[2].max(x[2])];
                }
            }
            e
        }
        Pattern::Vu => {
            let outer = 1.0 - 0.3 * dc;
            let lvl = |t: f32| bass_level(fx, t) * outer;
            let now = lvl(b);
            // peak hold: the max of the last beat, falling half a bar-height per beat
            let mut peak = now;
            for k in 1..=8 {
                let dt = k as f32 / 8.0;
                peak = peak.max(lvl(b - dt) - dt * 0.5);
            }
            let (r, cells) = if fx.mirror {
                let half = nrow as f32 / 2.0;
                (((row as f32 + 0.5) - half).abs().floor() as usize, half as usize)
            } else if fx.direction == PxDir::Down {
                (nrow - 1 - row, nrow)
            } else {
                (row, nrow)
            };
            let lit = (now * cells as f32).round() as usize;
            let pk = ((peak * cells as f32).round() as usize).min(cells.saturating_sub(1));
            if r < lit {
                let top = r + 2 >= lit;
                out(if top { c1 } else { c0 }, if top { 1.0 } else { 0.8 })
            } else if r == pk {
                out(c1, 0.9)
            } else {
                bg
            }
        }
        Pattern::Scan => {
            let pass = (b / sp).floor() as i64;
            let t = b / sp - pass as f32;
            let band = ((fx.size.clamp(0.05, 1.0) * nrow as f32).round() as usize).max(1);
            let nb = nrow.div_ceil(band).max(1);
            let bi = pass.rem_euclid(nb as i64) as usize; // band index from the top
            let top = nrow - 1 - row;
            if top / band != bi {
                return bg;
            }
            let x = if px.x.is_nan() { if ncol > 1 { col as f32 / (ncol - 1) as f32 } else { 0.5 } } else { px.x };
            let back = (pass.rem_euclid(2) == 1) != (fx.direction == PxDir::Left);
            let u = if fx.mirror { 1.0 - (x - 0.5).abs() * 2.0 } else if back { 1.0 - x } else { x };
            let head = t * 1.15; // a little past the end, so the tail clears
            let d = head - u;
            let tail = fx.decay.max(0.05);
            let lv = if (-0.04..0.06).contains(&d) {
                1.0
            } else if d > 0.0 && d < tail {
                (1.0 - d / tail).powi(2)
            } else {
                0.0
            };
            out(lerp3(c0, c1, (1.0 - lv) * 0.6), lv)
        }
        _ => bg,
    }
}
