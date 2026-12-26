//! [spatial] Spatial families: symmetric sweeps across a row of fixtures (the ten front wedges)
//! and segment effects on pixel bars, as parameterised movement families the generator, the
//! Ideas layer and the Motif can all build from. perform/LIGHTING_SCHEMES.md › "Spatial families".
//!
//! - **Wedge sweeps** ([`SweepFx`], `{"type":"sweep","family":"pairs_in",…}`): mirror pairs
//!   (1 & 10, 2 & 9 … 5 & 6) travelling outside → in, inside → out, in-out-in, a centre burst or
//!   collapse with tails, plus a row chase, a bounce, twin halves, left ↔ right and odd / even.
//!   Every family is a pure function of (cue beat, fixture index), stepped on the beat grid: one
//!   step per 1/8, 1/4, beat …, or the whole sweep over a bar or two (`sweep_beats`), looping or
//!   one-shot on every period's downbeat (`every_beats`), accelerating by halvings across a build
//!   (`accel`). Mirror symmetry is exact: fixture i and n-1-i always get the same light.
//! - **Pixel families** ([`pixel`]): eight more pixel-bar patterns (cascade, rise, bar chase, bar
//!   pairs, centre-out, glitter, VU, scan) that drive the 16 segments of each bar directly (CH2–49),
//!   in the scheme's colours, black between.
//! - **Ideas** ([`ideas`]): "Mirror sweeps" (wedges) and three pixel languages (waterfall & rise,
//!   bar sweeps, glitter & level) that Auto may pick per track from the music; never forced.
//! - **Generation** ([`gen`]): places the picked families as variations of one idea per track:
//!   a sparse statement in the quiet parts, accelerating in builds, on the downbeat in drops, and
//!   escalated (faster, inverted, denser) in later drops.
//! - **Motif API** ([`Variation`], [`sweep`], [`pixel_fx`], [`families`]): the same families with
//!   direction, speed multiplier, spread, density and mirror/invert, for `motif/`.

pub mod gen;
pub mod ideas;
pub mod pixel;

use serde::{Deserialize, Serialize};

use crate::show::{Color, Cue, Effect};

// ------------------------------------------------------------------ wedge sweep families

/// A movement family across a row of fixtures.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Mirror pairs from the outside in: 1 & 10, then 2 & 9 … 5 & 6.
    #[default]
    PairsIn,
    /// Mirror pairs from the inside out: 5 & 6 first … 1 & 10.
    PairsOut,
    /// In, out, in: the pairs bounce between the edges and the centre.
    PingPong,
    /// A ring bursting from the centre to the edges, smooth, with a tail.
    Burst,
    /// A ring collapsing from the edges onto the centre, smooth, with a tail.
    Collapse,
    /// One light running along the row (left → right; `reverse` = right → left).
    Chase,
    /// One light bouncing left → right → left.
    Bounce,
    /// Both halves chase in parallel, the same way (two trains).
    Twin,
    /// The left half answers the right half (left ↔ right).
    Sides,
    /// Odd and even fixtures alternate.
    OddEven,
    /// Mirrored outer side columns framing a pitch-black centre.
    SideColumns,
    /// Booth core: only the centre pair lights while 80% of the stage stays dark.
    BoothCore,
    /// 3-zone symmetric chevron stepping outer / mid / inner.
    Chevron3,
    /// Outer framing pairs alternating cleanly with the inner core.
    FramePulse,
}

impl Family {
    pub const ALL: [Family; 14] = [
        Family::PairsIn,
        Family::PairsOut,
        Family::PingPong,
        Family::Burst,
        Family::Collapse,
        Family::Chase,
        Family::Bounce,
        Family::Twin,
        Family::Sides,
        Family::OddEven,
        Family::SideColumns,
        Family::BoothCore,
        Family::Chevron3,
        Family::FramePulse,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Family::PairsIn => "pairs_in",
            Family::PairsOut => "pairs_out",
            Family::PingPong => "ping_pong",
            Family::Burst => "burst",
            Family::Collapse => "collapse",
            Family::Chase => "chase",
            Family::Bounce => "bounce",
            Family::Twin => "twin",
            Family::Sides => "sides",
            Family::OddEven => "odd_even",
            Family::SideColumns => "side_columns",
            Family::BoothCore => "booth_core",
            Family::Chevron3 => "chevron_3",
            Family::FramePulse => "frame_pulse",
        }
    }

    pub fn from_id(s: &str) -> Option<Family> {
        Family::ALL.iter().copied().find(|f| f.id() == s)
    }

    /// (EN, JA).
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Family::PairsIn => ("Outside → in", "外から内へ"),
            Family::PairsOut => ("Inside → out", "内から外へ"),
            Family::PingPong => ("In-out-in", "内外往復"),
            Family::Burst => ("Centre burst", "センターバースト"),
            Family::Collapse => ("Collapse", "コラプス"),
            Family::Chase => ("Row chase", "列チェイス"),
            Family::Bounce => ("Bounce", "バウンス"),
            Family::Twin => ("Twin chase", "ツインチェイス"),
            Family::Sides => ("Left ↔ right", "左右交互"),
            Family::OddEven => ("Odd / even", "奇数／偶数"),
            Family::SideColumns => ("Side columns", "サイドコラム"),
            Family::BoothCore => ("Booth core", "ブースコア"),
            Family::Chevron3 => ("3-zone chevron", "3段シェブロン"),
            Family::FramePulse => ("Frame pulse", "フレームパルス"),
        }
    }

    /// One-liner (EN, JA).
    pub fn about(self) -> (&'static str, &'static str) {
        match self {
            Family::PairsIn => ("Mirror pairs light from the outer wedges towards the centre, one pair per step", "鏡像のペアが外側から中央へ 1 ステップずつ点く"),
            Family::PairsOut => ("Mirror pairs light from the centre out to the edges", "鏡像のペアが中央から外側へ点く"),
            Family::PingPong => ("The pairs travel in, then back out, and in again", "ペアが内へ、外へ、また内へ往復する"),
            Family::Burst => ("A ring bursts from the centre pair to the edges, trailing a tail", "中央のペアから外へリングが広がり、尾を引く"),
            Family::Collapse => ("A ring closes from the edges onto the centre pair", "外側から中央のペアへリングが閉じる"),
            Family::Chase => ("One light runs along the row", "1 灯が列を走る"),
            Family::Bounce => ("One light bounces from end to end", "1 灯が端から端へ跳ね返る"),
            Family::Twin => ("Both halves chase in parallel", "左右の半分が並んで同じ向きに走る"),
            Family::Sides => ("The left half and the right half answer each other", "左半分と右半分が交互に応える"),
            Family::OddEven => ("Odd and even fixtures trade places", "奇数と偶数が入れ替わる"),
            Family::SideColumns => ("Outer mirrored columns frame a pitch-black centre", "外側の鏡像コラムが暗い中央を縁取る"),
            Family::BoothCore => ("Only the centre booth pair breathes while the outer stage stays dark", "中央ブースのみが点き周囲は暗転"),
            Family::Chevron3 => ("Three mirrored architectural zones step cleanly outer → mid → centre", "外・中・中央の3ゾーンが鏡像でステップ"),
            Family::FramePulse => ("Outer framing columns alternate cleanly with the inner core", "外枠と中央コアがくっきり交互に"),
        }
    }

    /// Fixture i and n-1-i always look the same.
    pub fn symmetric(self) -> bool {
        matches!(
            self,
            Family::PairsIn | Family::PairsOut | Family::PingPong | Family::Burst | Family::Collapse | Family::SideColumns | Family::BoothCore | Family::Chevron3 | Family::FramePulse
        )
    }

    /// The scheme × effect affinity row it reads as.
    pub fn effect_kind(self) -> crate::schemes::affinity::EffectKind {
        use crate::schemes::affinity::EffectKind as E;
        match self {
            Family::Burst | Family::Collapse | Family::BoothCore | Family::SideColumns => E::Pulse,
            Family::Chase | Family::Bounce | Family::Twin => E::Run,
            Family::Sides | Family::OddEven | Family::FramePulse => E::Alternate,
            _ => E::Chase,
        }
    }

    /// Smooth head (sub-step motion) instead of stepped.
    fn smooth(self) -> bool {
        matches!(self, Family::Burst | Family::Collapse)
    }
}

fn one() -> f32 {
    1.0
}
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}
fn is_zero_u8(x: &u8) -> bool {
    *x == 0
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_one(x: &f32) -> bool {
    *x == 1.0
}

/// `{"type":"sweep","family":"pairs_in","step_beats":1,…}`: a spatial family over the cue's group.
/// The cue's colour, intensity, fades and strobe apply as for every effect.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SweepFx {
    pub family: Family,
    /// Beats per step (0.5 = an 8th, 1 = a beat, 4 = a bar). Ignored when `sweep_beats` > 0.
    #[serde(default = "one")]
    pub step_beats: f32,
    /// > 0: one whole sweep (all positions) takes this many beats (4 = over a bar).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sweep_beats: f32,
    /// > 0: one-shot: the sweep runs once from the start of every period of this many beats
    /// (4 = on every downbeat), dark (or `floor`) after it. 0 = loops.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub every_beats: f32,
    /// Invert: the other way (in ↔ out, left ↔ right, odd ↔ even first).
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    /// Steps the light trails behind its head (0 = hard).
    #[serde(default = "one")]
    pub tail: f32,
    /// Spread: the share of the row used, around its centre (1 = all ten, 0.4 = the middle four).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub span: f32,
    /// Density 0..1: 0 = one head; ≥ 0.5 = two heads half a cycle apart (looping families).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub density: f32,
    /// Level between the lit positions (0 = black: the dark rule).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub floor: f32,
    /// Builds: halvings of the step across the cue (1: the last half twice as fast; 2: then the
    /// last quarter four times as fast; up to 3). Boundaries snap to whole steps.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub accel: u8,
    /// `[head]` or `[head, answer]`: the answer colours every other sweep (pairs, chases) or the
    /// second group (odd / even, the right side). Empty = the cue's colour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
}

impl SweepFx {
    pub fn new(family: Family) -> SweepFx {
        SweepFx { family, step_beats: 1.0, sweep_beats: 0.0, every_beats: 0.0, reverse: false, tail: 1.0, span: 1.0, density: 0.0, floor: 0.0, accel: 0, colors: vec![] }
    }

    /// Tasteful defaults (gallery, renders, the motif's starting point).
    pub fn preset(family: Family) -> SweepFx {
        let mut f = SweepFx::new(family);
        match family {
            Family::PairsIn | Family::PairsOut => f.tail = 1.5,
            Family::PingPong => {
                f.step_beats = 0.5;
                f.tail = 1.5;
            }
            Family::Burst | Family::Collapse => {
                f.sweep_beats = 1.0;
                f.every_beats = 4.0;
                f.tail = 2.0;
            }
            Family::Chase | Family::Twin => {
                f.step_beats = 0.5;
                f.tail = 2.0;
            }
            Family::Bounce => {
                f.step_beats = 0.25;
                f.tail = 3.0;
            }
            Family::Sides | Family::OddEven | Family::FramePulse => {
                f.tail = 0.0;
            }
            Family::SideColumns | Family::BoothCore => {
                f.step_beats = 2.0;
                f.tail = 0.25;
            }
            Family::Chevron3 => {
                f.step_beats = 1.0;
                f.tail = 0.25;
            }
        }
        f
    }
}

/// Positions in one sweep of this family over `k` fixtures (the cycle length in steps).
fn cycle_len(f: Family, k: usize) -> usize {
    let k = k.max(1);
    let m = k.div_ceil(2);
    match f {
        Family::PairsIn | Family::PairsOut | Family::Burst | Family::Collapse => m,
        Family::PingPong => (2 * (m - 1)).max(1),
        Family::Chase => k,
        Family::Bounce => (2 * (k - 1)).max(1),
        Family::Twin => m,
        Family::Chevron3 => 3,
        Family::Sides | Family::OddEven | Family::SideColumns | Family::BoothCore | Family::FramePulse => 2,
    }
}

fn tri(c: usize, m: usize) -> usize {
    if m <= 1 {
        return 0;
    }
    let p = 2 * (m - 1);
    let s = c % p;
    if s < m {
        s
    } else {
        p - s
    }
}

/// Is fixture `j` (of `k`) lit at cycle step `c` (0 ≤ c < cycle_len)?
fn lit_at(f: Family, rev: bool, c: usize, j: usize, k: usize) -> bool {
    let m = k.div_ceil(2);
    let u = j.min(k - 1 - j); // 0 = the outer pair
    let l = cycle_len(f, k);
    let c = if rev && !matches!(f, Family::Sides | Family::OddEven) { l - 1 - c % l } else { c % l };
    match f {
        Family::PairsIn | Family::Collapse => u == c,
        Family::PairsOut | Family::Burst => u == m - 1 - c,
        Family::PingPong => u == tri(c, m),
        Family::Chase => j == c,
        Family::Bounce => j == tri(c, k),
        Family::Twin => (if j < m { j } else { j - m }) == c,
        Family::Sides => {
            let c = (c + rev as usize) % 2;
            let left = 2 * j + 1 < k;
            let right = 2 * j + 1 > k;
            (c == 0 && (left || !right)) || (c == 1 && (right || !left))
        }
        Family::OddEven => (j + rev as usize) % 2 == c,
        Family::SideColumns => {
            if c == 0 {
                u == 0
            } else {
                u <= 1.min(m - 1)
            }
        }
        Family::BoothCore => {
            if c == 0 {
                u == m - 1
            } else {
                u >= m.saturating_sub(2)
            }
        }
        Family::Chevron3 => {
            let zone = (u * 3 / m).min(2);
            zone == c
        }
        Family::FramePulse => {
            let outer = u == 0 || (m >= 4 && u == 1);
            if c == 0 {
                outer
            } else {
                u == m - 1
            }
        }
    }
}

/// The cue position in steps: `b` cue beats, `len` cue length, with the build acceleration.
pub fn steps_at(b: f64, len: f64, step: f64, accel: u8) -> f64 {
    let step = step.max(1e-3);
    if accel == 0 || len <= 0.0 {
        return b / step;
    }
    let (mut p, mut t0, mut st) = (0.0, 0.0, step);
    for k in 0..accel.min(3) {
        // segment ends at len·(1 − 2^-(k+1)), on a whole step of the current rate
        let t1 = ((len * (1.0 - 0.5f64.powi(k as i32 + 1)) / st).round() * st).max(t0);
        if b < t1 {
            return p + (b - t0) / st;
        }
        p += (t1 - t0) / st;
        t0 = t1;
        st /= 2.0;
    }
    p + (b - t0) / st
}

/// Evaluate a sweep for fixture `idx` of `n` at `b` beats into a cue of `len` beats:
/// (colour, level 0..1). `base` is the cue's colour.
pub fn sweep_look(fx: &SweepFx, b: f64, len: f64, idx: usize, n: usize, base: [f32; 6]) -> ([f32; 6], f32) {
    let n = n.max(1);
    // spread: the middle k fixtures (same parity as n, so the row stays symmetric)
    let mut k = n;
    if fx.span < 0.999 {
        k = ((n as f32 * fx.span.max(0.0)).round() as usize).clamp(2.min(n), n);
        if (n - k) % 2 == 1 {
            k += 1;
        }
        k = k.min(n);
    }
    let off = (n - k) / 2;
    let col = |i: usize| -> [f32; 6] {
        if fx.colors.is_empty() {
            base
        } else {
            fx.colors[i % fx.colors.len()].to_f()
        }
    };
    let floor = fx.floor.clamp(0.0, 1.0);
    if idx < off || idx >= off + k {
        return (col(0), floor);
    }
    let j = idx - off;
    let l = cycle_len(fx.family, k);
    let step = if fx.sweep_beats > 0.0 { fx.sweep_beats as f64 / l as f64 } else { fx.step_beats.max(1e-3) as f64 };
    let oneshot = fx.every_beats > 0.0;
    let (p, period_idx) = if oneshot {
        let ev = fx.every_beats as f64;
        let k0 = (b / ev).floor();
        ((b - k0 * ev) / step, k0 as i64)
    } else {
        (steps_at(b, len, step, fx.accel), 0)
    };
    let tail = fx.tail.max(0.0) as f64;
    let heads = if fx.density >= 0.5 && !oneshot && l >= 4 { 2 } else { 1 };
    // colour group: odd/even and sides keep their colour on their fixtures; sweeps alternate per cycle
    let group = match fx.family {
        Family::OddEven => j % 2,
        Family::Sides => (2 * j + 1 > k) as usize,
        _ => usize::MAX,
    };
    let mut best = 0.0f64;
    let mut best_cycle = 0i64;
    if fx.family.smooth() {
        // continuous head over the m pair positions
        let m = l as f64;
        let u = j.min(k - 1 - j) as f64;
        let rev = fx.reverse;
        let outward = (fx.family == Family::Burst) != rev;
        let pos = if outward { m - 1.0 - u } else { u };
        let cycles: &[f64] = if oneshot || p < m { &[0.0] } else { &[0.0, 1.0] };
        let (cyc, q) = if oneshot { (0i64, p) } else { ((p / m).floor() as i64, p - (p / m).floor() * m) };
        for &back in cycles {
            let d = q + back * m - pos;
            let lv = if d < -0.5 {
                0.0
            } else if d < 0.0 {
                1.0 + 2.0 * d
            } else if d < 1.0 {
                1.0
            } else if tail > 0.0 {
                (1.0 - (d - 1.0) / tail).max(0.0).powf(1.5)
            } else {
                0.0
            };
            if lv > best {
                best = lv;
                best_cycle = cyc - back as i64;
            }
        }
    } else {
        let s = p.floor() as i64;
        let frac = p - s as f64;
        let kmax = tail.ceil() as i64 + 1;
        'outer: for back in 0..=kmax {
            let st = s - back;
            // nothing before the cue starts (no tail from a sweep that never ran); one-shots run once
            if st < 0 || (oneshot && st >= l as i64) {
                continue;
            }
            for h in 0..heads {
                let sh = st + (h * l / heads) as i64;
                let c = sh.rem_euclid(l as i64) as usize;
                if lit_at(fx.family, fx.reverse, c, j, k) {
                    let lv = if back == 0 {
                        1.0
                    } else if tail > 0.0 {
                        (1.0 - (back as f64 - 1.0 + frac) / tail).max(0.0).powf(1.5)
                    } else {
                        0.0
                    };
                    if lv > best {
                        best = lv;
                        best_cycle = sh.div_euclid(l as i64);
                    }
                    if back == 0 {
                        break 'outer;
                    }
                }
            }
        }
    }
    let ci = if group != usize::MAX { group } else { (best_cycle + period_idx).rem_euclid(2) as usize };
    let lv = best as f32;
    (col(ci), floor + (1.0 - floor) * lv)
}

// ------------------------------------------------------------------ the motif API

/// How a section varies a family (the motif's axes). `Variation::default()` = the plain statement.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Variation {
    /// Speed multiplier (2 = twice as fast: half the step).
    pub speed: f32,
    /// Spread: share of the rig used around the centre (1 = all).
    pub spread: f32,
    /// Density 0..1 (more heads / drops / sparkles).
    pub density: f32,
    /// Mirror / invert the direction.
    pub invert: bool,
    /// Build acceleration (halvings across the cue, 0..3).
    pub accel: u8,
    /// > 0: one-shot every this many beats (4 = on the downbeat of every bar).
    pub every_beats: f32,
    /// Tail in steps (wedges) / trail scale (pixels): 1 = the family's default.
    pub tail: f32,
    /// Level between the lit positions.
    pub floor: f32,
}

impl Default for Variation {
    fn default() -> Self {
        Variation { speed: 1.0, spread: 1.0, density: 0.0, invert: false, accel: 0, every_beats: 0.0, tail: 1.0, floor: 0.0 }
    }
}

/// A wedge sweep family under a variation (`step_beats` before the speed multiplier).
pub fn sweep(family: Family, step_beats: f32, v: &Variation, colors: Vec<Color>) -> SweepFx {
    let mut f = SweepFx::preset(family);
    let sp = v.speed.max(0.0625);
    if f.sweep_beats > 0.0 {
        f.sweep_beats = (f.sweep_beats * step_beats / sp).max(0.125);
    } else {
        f.step_beats = (step_beats / sp).max(0.0625);
    }
    f.reverse = v.invert;
    f.span = v.spread.clamp(0.0, 1.0);
    f.density = v.density.clamp(0.0, 1.0);
    f.accel = v.accel.min(3);
    if v.every_beats > 0.0 {
        f.every_beats = v.every_beats;
    }
    f.tail *= v.tail.max(0.0);
    f.floor = v.floor.clamp(0.0, 1.0);
    f.colors = colors;
    f
}

/// A cue carrying a sweep (colour = the cue colour when `fx.colors` is empty).
pub fn sweep_cue(start: f64, end: f64, color: Color, intensity: f32, fx: SweepFx) -> Cue {
    Cue { start, end, color, intensity: intensity.clamp(0.0, 1.0), effect: Some(Effect::Sweep(fx)), ..Default::default() }
}

/// A pixel family (one of [`pixel::FAMILIES`] or any pixel pattern) under a variation.
pub fn pixel_fx(pattern: crate::pixels::Pattern, v: &Variation, colors: Vec<Color>) -> crate::pixels::PixelFx {
    pixel::varied(pattern, v, colors)
}

/// Every spatial family for the UI / the motif: id, kind ("wedges" | "pixels"), names, about,
/// whether it is mirror-symmetric.
#[derive(Serialize, Clone, Debug)]
pub struct FamilyInfo {
    pub id: &'static str,
    pub kind: &'static str,
    pub name: &'static str,
    pub name_ja: &'static str,
    pub about: &'static str,
    pub about_ja: &'static str,
    pub symmetric: bool,
}

pub fn families() -> Vec<FamilyInfo> {
    let mut v: Vec<FamilyInfo> = Family::ALL
        .iter()
        .map(|f| {
            let (name, name_ja) = f.name();
            let (about, about_ja) = f.about();
            FamilyInfo { id: f.id(), kind: "wedges", name, name_ja, about, about_ja, symmetric: f.symmetric() }
        })
        .collect();
    for e in pixel::catalog() {
        v.push(FamilyInfo { id: e.pattern, kind: "pixels", name: e.label, name_ja: e.label_ja, about: e.about, about_ja: e.about_ja, symmetric: pixel::symmetric(e.pattern) });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(fx: &SweepFx, b: f64, len: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| sweep_look(fx, b, len, i, n, [255.0, 0.0, 0.0, 0.0, 0.0, 0.0]).1).collect()
    }

    #[test]
    fn pairs_in_steps_from_the_edges_on_the_beat() {
        let mut fx = SweepFx::new(Family::PairsIn);
        fx.tail = 0.0;
        for s in 0..5 {
            let l = levels(&fx, s as f64 + 0.5, 32.0, 10);
            for (i, v) in l.iter().enumerate() {
                let u = i.min(9 - i);
                assert_eq!(*v > 0.5, u == s, "step {s}: {l:?}");
            }
        }
    }

    #[test]
    fn acceleration_halves_on_whole_steps() {
        // 32 beats, accel 2: 16 at 1 beat, 8 at ½, 8 at ¼ → 16 + 16 + 32 steps
        assert_eq!(steps_at(16.0, 32.0, 1.0, 2), 16.0);
        assert_eq!(steps_at(24.0, 32.0, 1.0, 2), 32.0);
        assert_eq!(steps_at(32.0, 32.0, 1.0, 2), 64.0);
    }
}
