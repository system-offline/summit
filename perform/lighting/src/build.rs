//! The **Build** effect: a beat-synced, high-suspense ramp into a drop, used three ways:
//! - as a show cue effect (`Effect::Build`, timeline editor `insert_build`, the auto-scripter's builds),
//! - as a live override (`OverrideKind::Build`: bar-quantised, ends on the next phrase line / after N
//!   bars / at the next drop, or held for a manual length; release = the drop),
//! - from a controller pad (control-surface action `build`).
//!
//! Layers, all driven by progress `p` (0 → 1 across the build) and the beat:
//! accelerating chase (1 → ½ → ¼ → ⅛ beat), intensity swell (or "tension": the room dims and only the
//! chase-lit fixtures pulse), colour desaturating to white, a strobe that ramps in rate (½ → 1/16 beat)
//! and depth, faster / wider pan-tilt sweeps and derby spin for fixtures that move, fog near the end
//! (live), an optional black / held-white last beat, and a white hit on the drop.

use serde::{Deserialize, Serialize};

use crate::show::{Color, Look};

/// What happens at the drop.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BuildRelease {
    /// White hit on the drop.
    #[default]
    Hit,
    /// The last beat goes black, then the hit.
    BlackoutHit,
    /// The last beat holds full white, then the hit.
    HoldHit,
    /// No hit: straight into the drop's look.
    Straight,
}

fn one() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BuildParams {
    /// Overall level 0..1.
    pub intensity: f32,
    /// Strobe amount 0..1 (0 = none; 1 = strobe over the last 60 %, down to 1/16 beats, full depth).
    pub strobe: f32,
    /// Movement amount 0..1 (pan/tilt sweep width and speed, derby spin; chase busyness).
    pub movement: f32,
    /// Tension instead of swell: the room dims while only the chase-lit fixtures pulse.
    pub tension: bool,
    /// How far colours wash out to white by the end, 0..1.
    pub desaturate: f32,
    pub release: BuildRelease,
    /// Fog burst near the end (live builds; needs fog armed, safety limits apply).
    pub fog: bool,
    /// Chase colours (empty = the colour underneath / the cue's colour).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    /// Show cues: the last `hit_beats` of the cue are the drop hit (white, decaying), so one cue
    /// holds build + hit. 0 = build only (the hit is elsewhere or none).
    #[serde(skip_serializing_if = "is_zero")]
    pub hit_beats: f32,
    /// [breakdown] Progress at evenly spaced points of the build (0 … 1): it climbs with the riser. Empty = with time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ramp: Vec<f32>,
    /// Inserted by the user in the timeline editor: "regenerate this section" keeps it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
    /// Architectural build pattern (0..6):
    /// 0 = outside-in compression, 1 = centre-out burst, 2 = 3-step symmetric chevron,
    /// 3 = rising floor-to-bar tower stack, 4 = mirrored side-column climb,
    /// 5 = half-stage call-and-response march.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub style: u8,
    /// [restraint] White and the whole rig wait for the drop: the strobe flashes in the build's own colour, on the
    /// inner 60 % of the stage, and the chase runs by stage position (`place`). Generated builds only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held_back: bool,
    /// [flash] Shortest time between two hits of the same light, in beats (`GenParams::hit_beats`; 0 = any): the runs
    /// speed up, the lights don't flash faster than the flash limit lets through. Generated builds only.
    #[serde(skip_serializing_if = "is_zero")]
    pub pace: f32,
}

/// Fixtures across the stage a held-back build is drawn on.
pub(crate) const STAGE: usize = 10;

/// The (index, count) `build_frame` gets for a fixture at `stage` place 0..9, `j` of `n` in its group. A
/// group can list its fixtures in any order ("all" = wedges, then bars from the centre), so a held-back build goes
/// by position and stays mirrored.
pub fn place(bp: &BuildParams, stage: Option<u8>, j: usize, n: usize) -> (usize, usize) {
    match stage {
        Some(s) if bp.held_back => ((s as usize).min(STAGE - 1), STAGE),
        _ => (j, n),
    }
}

fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

fn is_zero_u8(x: &u8) -> bool {
    *x == 0
}

impl Default for BuildParams {
    fn default() -> Self {
        BuildParams { intensity: one(), strobe: 0.6, movement: 0.6, tension: false, desaturate: 0.8, release: BuildRelease::Hit, fog: true, colors: vec![], hit_beats: 0.0, ramp: vec![], user: false, style: 0, held_back: false, pace: 0.0 }
    }
}

/// Movement output for fixtures that move (NaN = leave the channel at rest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// -1..1 around the rest position.
    pub pan: f32,
    pub tilt: f32,
    /// 0..1 rotation / effect speed (derby, gobo spin).
    pub spin: f32,
}

impl Motion {
    pub const NONE: Motion = Motion { pan: f32::NAN, tilt: f32::NAN, spin: f32::NAN };
    pub fn is_none(&self) -> bool {
        self.pan.is_nan() && self.tilt.is_nan() && self.spin.is_nan()
    }
}

impl Default for Motion {
    fn default() -> Self {
        Motion::NONE
    }
}

const WHITE: [f32; 6] = [255.0, 255.0, 255.0, 0.0, 0.0, 0.0];

/// Chase step (beats) at progress p: 1, ½, ¼, ⅛ by quarters (busier with movement).
pub fn chase_step(p: f32, movement: f32) -> f32 {
    let q = ((p * 4.0).floor() as i32).clamp(0, 3) + if movement > 0.8 && p > 0.5 { 1 } else { 0 };
    1.0 / (1u32 << q.min(3)) as f32 // 1/16 is one DMX frame a step: it judders, not runs
}

/// Strobe period (beats) at progress p once the strobe runs: ½ → ¼ → ⅙ (13 flashes a second at 128 BPM). Faster
/// falls between the 44 Hz DMX frames (random flicker) and into the band that is hardest on people.
fn strobe_step(x: f32) -> f32 {
    match (x * 4.0).floor() as i32 {
        i32::MIN..=0 => 0.5,
        1 | 2 => 0.25,
        _ => 1.0 / 6.0,
    }
}

/// Steps in one run of a build style over `n` fixtures.
fn run_steps(style: u8, n: usize) -> usize {
    match style % 6 {
        0 | 1 => ((n + 1) / 2).max(1),
        2 => 3,
        _ => 4,
    }
}

/// How bright fixture `idx` of `n` is on step `i` of a build style (0..1).
fn lights(style: u8, i: i64, idx: usize, n: usize) -> f32 {
    let half_n = ((n + 1) / 2).max(1);
    let mirror_idx = idx.min(n - 1 - idx); // 0 = outer edge, half_n-1 = centre
    match style % 6 {
        // 0: outside-in compression toward centre
        0 => (i.rem_euclid(half_n as i64) as usize == mirror_idx) as u8 as f32,
        // 1: centre-out burst from middle to edges
        1 => (i.rem_euclid(half_n as i64) as usize == half_n - 1 - mirror_idx) as u8 as f32,
        2 => {
            // 2: 3-step symmetric chevron sweep (outer / mid / inner)
            let zone = (mirror_idx * 3 / half_n).min(2);
            (zone == i.rem_euclid(3) as usize) as u8 as f32
        }
        3 => {
            // 3: rising floor-to-bar tower stack (4 ascending tiers lock in and climb)
            let tier = (idx * 4 / n).min(3);
            let phase = i.rem_euclid(4) as usize;
            if tier == phase {
                1.0
            } else if tier < phase {
                0.55
            } else {
                0.0
            }
        }
        4 => {
            // 4: mirrored side-column climb (outer framing columns hammer in, then snap to inner core)
            let phase = i.rem_euclid(4) as usize;
            let outer_col = mirror_idx == 0;
            let mid_col = mirror_idx == 1.min(half_n - 1);
            let core = mirror_idx == half_n - 1;
            match phase {
                0 => if outer_col { 1.0 } else { 0.0 },
                1 => if mid_col { 1.0 } else if outer_col { 0.6 } else { 0.0 },
                2 => if mid_col || core { 1.0 } else { 0.0 },
                _ => if core { 1.0 } else if outer_col { 0.35 } else { 0.0 },
            }
        }
        _ => {
            // 5: half-stage call-and-response march (stage-left marches 2 steps, stage-right answers 2 steps)
            let phase = i.rem_euclid(4) as usize;
            let is_right = idx * 2 >= n;
            let right_turn = phase >= 2;
            if is_right == right_turn {
                let sub = phase % 2;
                let outer_half = mirror_idx * 2 < half_n;
                if (sub == 0) == outer_half { 1.0 } else { 0.45 }
            } else {
                0.0
            }
        }
    }
}

/// One fixture of a build. `base` is the look underneath (live) or the cue's own colour/intensity
/// (show), `p` progress 0..1, `beats_left` until the drop, `beat` the (chase-scaled) grid beat,
/// `idx`/`n` the fixture's place in its group, `moves` whether it has movement channels.
pub fn build_frame(bp: &BuildParams, p: f32, beats_left: f64, beat: f64, idx: usize, n: usize, base: Look) -> Look {
    let p = p.clamp(0.0, 1.0);
    let n = n.max(1);
    // last beat: black / held white
    if beats_left < 1.0 && beats_left >= 0.0 {
        match bp.release {
            BuildRelease::BlackoutHit => return Look { color: base.color, intensity: 0.0 },
            BuildRelease::HoldHit => return Look { color: WHITE, intensity: bp.intensity.clamp(0.0, 1.0) },
            _ => {}
        }
    }
    // [restraint] the outer fifth on each side stays dark when held_back is set (restraint > 0.3 or build_drama < 0.5)
    let out = if bp.held_back { n / 5 } else { 0 };
    if idx < out || idx + out >= n {
        return Look { color: base.color, intensity: 0.0 };
    }
    let (idx, n) = (idx - out, n - 2 * out);
    // colour: zero-allocation scan over non-black chase colours (never index Color::BLACK as a static odd/even mask)
    let is_lit = |c: &Color| c.r > 0 || c.g > 0 || c.b > 0 || c.w > 0 || c.a > 0 || c.uv > 0;
    let n_active = bp.colors.iter().filter(|c| is_lit(c)).count();
    let step = chase_step(p, bp.movement) as f64;
    // [flash] a run takes 1, 2, 4 … times the pace: it starts on the beat, also where the build speeds up
    let pace = bp.pace.max(0.0) as f64;
    let steps = run_steps(bp.style, n);
    let cycle = if pace > 0.0 { (steps as f64 * step / pace).max(1.0).log2().ceil().exp2() * pace } else { step };
    let mut color = if n_active > 0 {
        // [flash] (every second run: a new colour on lights that still fade is a flash of its own)
        let k = ((beat / if pace > 0.0 { 2.0 * cycle } else { cycle }).floor() as i64).rem_euclid(n_active as i64) as usize;
        bp.colors.iter().filter(|c| is_lit(c)).nth(k).unwrap().to_f()
    } else if base.color.iter().all(|c| *c < 1.0) {
        WHITE
    } else {
        base.color
    };
    let wash = bp.desaturate.clamp(0.0, 1.0) * p.powf(1.5);
    for c in 0..6 {
        color[c] += (WHITE[c] - color[c]) * wash;
    }
    // 6 distinct architectural accelerating build styles so Build 1 and Build 2 never repeat
    let half_n = ((n + 1) / 2).max(1);
    let chase = if pace > 0.0 {
        // [flash] one run across the stage every `cycle` beats, then it waits on its last step: the runs get quicker
        // and quicker, but no light is hit twice in one. Each step fades into the next.
        let pos = (beat.rem_euclid(cycle) / step).min(steps as f64 - 1e-6);
        let (i, frac) = (pos.floor() as i64, (pos - pos.floor()) as f32);
        let x = (frac / 0.6).min(1.0);
        let x = x * x * (3.0 - 2.0 * x);
        // (the side columns' glow on the last step would light them twice a run)
        let on = |i: i64| {
            let l = lights(bp.style, i.rem_euclid(steps as i64), idx, n);
            if bp.style % 6 == 4 && l < 0.5 { 0.0 } else { l }
        };
        let before = on(i - 1);
        before + (on(i) - before) * x
    } else {
        let pos = beat / step;
        let (i, frac) = (pos.floor() as i64, (pos - pos.floor()) as f32);
        match bp.style % 6 {
            s @ (0 | 1) => {
                // (with a tail)
                let mirror_idx = idx.min(n - 1 - idx);
                let at = if s == 0 { mirror_idx } else { half_n - 1 - mirror_idx };
                let behind = (i.rem_euclid(half_n as i64) as usize + half_n - at) % half_n;
                if behind == 0 { 1.0 } else if behind == 1 { (1.0 - frac) * 0.45 } else { 0.0 }
            }
            s => lights(s, i, idx, n),
        }
    };
    let mut level = if bp.tension {
        // tension: non-chasing fixtures stay completely black, only the chase pulses
        chase * (0.35 + 0.65 * p)
    } else {
        // architectural build: low floor at high movement, smooth swell at movement=0
        let swell = 0.30 + 0.65 * p;
        let bg = 0.08 + 0.62 * (1.0 - bp.movement.clamp(0.0, 1.0));
        swell * (bg + (1.0 - bg) * chase)
    };
    // ramping strobe
    let s = bp.strobe.clamp(0.0, 1.0);
    if s > 0.0 {
        let start = 1.0 - 0.6 * s;
        if p > start && pace > 0.0 {
            // [flash] the run itself sharpens into flashes: what it isn't on goes dark, what it hits goes full
            let depth = ((p - start) / (1.0 - start) * s / 0.8).min(1.0);
            level += (chase - level) * depth;
        } else if p > start {
            let x = (p - start) / (1.0 - start);
            let period = strobe_step(x) as f64;
            let on = (beat / period).rem_euclid(1.0) < 0.35;
            let depth = (x * s / 0.8).min(1.0); // full gating over the last fifth at strobe 1
            let gated = if on { 1.0 } else { 0.0 };
            level = level * (1.0 - depth) + gated * depth;
            if on && depth > 0.0 && !bp.held_back {
                // the flash is white, not a blend: a part-white red is pink (the level ramps with depth)
                color = WHITE;
            }
        }
    }
    Look { color, intensity: (level * bp.intensity.clamp(0.0, 1.0)).clamp(0.0, 1.0) }
}

/// Movement for a moving fixture during a build: sweeps widen and speed up, spin ramps.
pub fn build_motion(bp: &BuildParams, p: f32, beat: f64, idx: usize, n: usize) -> Motion {
    let m = bp.movement.clamp(0.0, 1.0);
    if m <= 0.0 {
        return Motion::NONE;
    }
    let p = p.clamp(0.0, 1.0);
    let amp = m * (0.2 + 0.8 * p);
    // cycles per beat: ¼ → 1 (→ 2 at full movement)
    let speed = 0.25 + (0.75 + m) * p;
    let ph = beat * speed as f64 * std::f64::consts::TAU + idx as f64 * std::f64::consts::PI / n.max(1) as f64;
    Motion { pan: amp * ph.sin() as f32, tilt: amp * 0.6 * (ph * 0.5).cos() as f32, spin: (m * (0.2 + 0.8 * p)).min(1.0) }
}

/// The drop hit: white flash decay (ms) for a tempo (that of a held platter is near 0: the hit still ends).
pub fn hit_decay_ms(bpm: f64) -> f32 {
    (1.5 * crate::show::ms_per_beat(bpm)).clamp(600.0, 1500.0) as f32
}

/// End beat for a live build pressed at `b0`: `bars` > 0 = that many bars, ending on a bar line;
/// 0 = the next 8-bar phrase line at least 2 bars away.
pub fn end_beat(b0: f64, bars: u32) -> f64 {
    if bars > 0 {
        ((b0 + bars as f64 * 4.0 - 2.0) / 4.0).ceil() * 4.0
    } else {
        ((b0 + 8.0) / 32.0).ceil() * 32.0
    }
}

/// Where a Build cue is at track time `t_ms`: progress, beats left to the drop, or the hit phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CuePhase {
    Build { p: f32, beats_left: f64 },
    /// 0..1 through the drop hit.
    Hit(f32),
}

/// Progress `x` (time) read off the build's ramp.
fn along(ramp: &[f32], x: f32) -> f32 {
    if ramp.len() < 2 {
        return x;
    }
    let k = x * (ramp.len() - 1) as f32;
    let i = (k as usize).min(ramp.len() - 2);
    ramp[i] + (ramp[i + 1] - ramp[i]) * (k - i as f32)
}

pub fn cue_phase(bp: &BuildParams, start_ms: f64, end_ms: f64, t_ms: f64, mpb: f64) -> CuePhase {
    let hit_ms = (bp.hit_beats.max(0.0) as f64 * mpb).min((end_ms - start_ms) * 0.5);
    let build_end = end_ms - hit_ms;
    if hit_ms > 0.0 && t_ms >= build_end {
        return CuePhase::Hit((((t_ms - build_end) / hit_ms) as f32).clamp(0.0, 1.0));
    }
    let len = (build_end - start_ms).max(1e-9);
    CuePhase::Build { p: along(&bp.ramp, (((t_ms - start_ms) / len) as f32).clamp(0.0, 1.0)), beats_left: (build_end - t_ms) / mpb.max(1.0) }
}

/// The drop hit look (x = 0..1 through it).
pub fn hit_look(bp: &BuildParams, x: f32, base: Look) -> Look {
    if bp.release == BuildRelease::Straight {
        return base;
    }
    Look { color: WHITE, intensity: bp.intensity.clamp(0.0, 1.0) * (1.0 - x).powi(2) }
}
