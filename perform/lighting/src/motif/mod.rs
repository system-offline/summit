//! [motif] One idea per track, every section a variation of it (LIGHTING_SCHEMES.md › Motif).
//!
//! Before: every phrase drew a fresh look from a pool (chase, alternate, run, pulse, sparkle …),
//! so a track got five or six movement ideas tossed together. Now:
//!
//! 1. **Profile** (`profile`): a compact read of the analysis: pulse character (straight / driving
//!    16ths / swung / half-time, from the kick density and where onsets fall inside the beat),
//!    density (onsets per bar), texture (smooth / gritty, spectral flatness), vocal presence
//!    (exposed lead), and which sections repeat which (`traits.motif` / `echo_of`).
//! 2. **Motif** (`choose`): ONE movement family + spatial shape (centre-out pulse, sweeping chase,
//!    scanner run, alternate …), a rhythmic signature (half-time / on the beat / 8ths) and a
//!    palette anchor (the first drop's main colour), scored from the profile, Style, Movement,
//!    the scheme's effect affinity and the seed. Stored in `Show::motif` with a why.
//! 3. **Variation grammar** (`variations`): a section may only transform the motif along a few
//!    axes: intensity, speed (½× / 2×), spread (narrow → full rig), density (bars in / out),
//!    colour within the scheme, inversion (mirror), and building in a build. Intros and
//!    interludes state it sparsely, builds develop it (widen, accelerate), the first drop gives
//!    the full statement, later drops escalate it (2× speed, then a second colour, then mirrored
//!    answers), the breakdown after a drop is its afterimage, the outro resolves it. Repeated
//!    material (`echo_of`) gets the earlier section's variation again.
//! 4. Ideas that bring a second movement language (`MOTION_IDEAS`) are allowed once per track,
//!    confined to one structural peak (`confine`); the others are variations already.
//!
//! The cues use one effect, `Effect::Motif(MotifFx)`, so the renderer draws every variation of
//! the motif from the same code (position map → family → width mask).

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::pixels::Pattern;
use crate::show::{Color, Cue, Effect, SectionKind, Show};

// ------------------------------------------------------------------ effect

/// Movement family of a motif.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Colour steps travelling across the positions.
    #[default]
    Chase,
    /// Intensity pulses, staggered across the positions (a ring / wave on the rhythm).
    Pulse,
    /// One lit position running along, a tail behind.
    Run,
    /// Neighbouring positions swap two colours on the rhythm.
    Alternate,
    /// Still colour (the width mask only).
    Wash,
}

impl Family {
    /// The affinity matrix's effect id (`schemes::affinity`).
    pub fn id(self) -> &'static str {
        match self {
            Family::Chase => "chase",
            Family::Pulse => "pulse",
            Family::Run => "run",
            Family::Alternate => "alternate",
            Family::Wash => "wash",
        }
    }
    fn name(self) -> (&'static str, &'static str) {
        match self {
            Family::Chase => ("chase", "チェイス"),
            Family::Pulse => ("pulse", "パルス"),
            Family::Run => ("run", "ラン"),
            Family::Alternate => ("alternate", "交互"),
            Family::Wash => ("wash", "ウォッシュ"),
        }
    }
}

/// Spatial shape: how fixture index maps to the motif's position.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Left → right along the group.
    #[default]
    Linear,
    /// From the centre out (both halves mirrored).
    CentreOut,
    /// From the edges in.
    EdgesIn,
}

impl Shape {
    fn name(self) -> (&'static str, &'static str) {
        match self {
            Shape::Linear => ("sweeping", "流れる"),
            Shape::CentreOut => ("centre-out", "中心から外への"),
            Shape::EdgesIn => ("edges-in", "外から中心への"),
        }
    }
}

fn one() -> f32 {
    1.0
}

/// `{"type":"motif","family":"pulse","shape":"centre_out","colors":[…],"step_beats":2,…}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MotifFx {
    pub family: Family,
    #[serde(default)]
    pub shape: Shape,
    /// Chase / alternate: the colours stepped through; pulse / run / wash: `colors[0]` (pulse
    /// with two: alternate pulses take the second). Empty = the cue's colour.
    #[serde(default)]
    pub colors: Vec<Color>,
    pub step_beats: f32,
    /// Mirror: the motif travels the other way (centre-out → in, left → right → right → left).
    #[serde(default)]
    pub reverse: bool,
    /// Spread: the lit share of the rig around its centre (1 = full rig, 0.3 = the middle).
    #[serde(default = "one")]
    pub width: f32,
    /// Level between pulses / behind the run.
    #[serde(default)]
    pub floor: f32,
    /// Chase crossfade (0 = hard cuts) / pulse decay share of the period / run tail in steps.
    #[serde(default)]
    pub soft: f32,
    /// Offset between neighbouring positions, in steps (chase / alternate) or periods (pulse).
    #[serde(default = "one")]
    pub stagger: f32,
}

impl MotifFx {
    /// [flash] A pulse lights its fixtures on every step (a chase every other one): not more often than every `hit` beats.
    pub fn within(mut self, hit: f32) -> MotifFx {
        if self.family == Family::Pulse {
            self.step_beats = self.step_beats.max(hit);
        }
        self
    }
}

/// Position of fixture `idx` of `n` under a shape: (position, positions, distance from centre 0..1).
fn position(shape: Shape, reverse: bool, idx: usize, n: usize) -> (usize, usize, f32) {
    let n = n.max(1);
    let c = (n as f32 - 1.0) / 2.0;
    let d = (idx as f32 - c).abs();
    let dn = if c > 0.0 { d / c } else { 0.0 };
    let (u, m) = match shape {
        Shape::Linear => (idx.min(n - 1), n),
        Shape::CentreOut | Shape::EdgesIn => {
            let m = n.div_ceil(2);
            let u = (d.floor() as usize).min(m - 1);
            (if shape == Shape::EdgesIn { m - 1 - u } else { u }, m)
        }
    };
    (if reverse { m - 1 - u } else { u }, m, dn)
}

/// Evaluate a motif cue for fixture `idx` of `n` at beat `beat`: (colour override, level factor).
pub fn motif_look(fx: &MotifFx, beat: f64, idx: usize, n: usize, base: [f32; 6]) -> ([f32; 6], f32) {
    let (u, m, dn) = position(fx.shape, fx.reverse, idx, n);
    // spread: fixtures outside the lit width stay dark (a narrow statement keeps the edges black)
    let w = fx.width.clamp(0.0, 1.0);
    if w < 0.999 && dn > w + 1e-3 {
        return (base, 0.0);
    }
    let col = |i: i64| -> [f32; 6] {
        if fx.colors.is_empty() {
            base
        } else {
            fx.colors[i.rem_euclid(fx.colors.len() as i64) as usize].to_f()
        }
    };
    let step = fx.step_beats.max(1e-3) as f64;
    let pos = beat / step;
    let u = u as f64;
    let floor = fx.floor.clamp(0.0, 1.0);
    match fx.family {
        Family::Chase => {
            let p = pos - fx.stagger as f64 * u;
            let s = p.floor();
            let frac = (p - s) as f32;
            let a = col(s as i64);
            let soft = fx.soft.clamp(0.0, 1.0);
            if soft > 0.0 && frac > 1.0 - soft {
                let b = col(s as i64 + 1);
                let x = (frac - (1.0 - soft)) / soft;
                let mut o = [0.0; 6];
                for i in 0..6 {
                    o[i] = a[i] + (b[i] - a[i]) * x;
                }
                (o, 1.0)
            } else {
                (a, 1.0)
            }
        }
        Family::Alternate => {
            let s = pos.floor() as i64 + u as i64;
            (col(s), 1.0)
        }
        Family::Pulse => {
            let p = pos - fx.stagger as f64 * u;
            let k = p.floor() as i64;
            let ph = (p - p.floor()) as f32;
            let d = fx.soft.clamp(0.05, 1.0);
            let lv = if ph < d { 1.0 - ph / d } else { 0.0 };
            (col(k), floor + (1.0 - floor) * lv)
        }
        Family::Run => {
            let m = m.max(1) as f64;
            let lit = pos.rem_euclid(m);
            // distance behind the light, in steps
            let back = (lit - u).rem_euclid(m) as f32;
            let tail = fx.soft.max(0.0);
            let lv = if back < 1.0 {
                1.0
            } else if tail > 0.0 {
                (1.0 - (back - 1.0) / tail).max(0.0)
            } else {
                0.0
            };
            (col(0), floor + (1.0 - floor) * lv)
        }
        Family::Wash => {
            if fx.soft > 0.0 {
                // Rhythmic architectural breathing on the beat so peak washes never collapse into a flat 10s solid hold
                let ph = (pos - pos.floor()) as f32;
                let breath = 0.65 + 0.35 * (0.5 + 0.5 * (std::f32::consts::TAU * ph).cos());
                (col(0), breath)
            } else {
                (col(0), 1.0)
            }
        }
    }
}

// ------------------------------------------------------------------ profile

/// Pulse character of the track.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pulse {
    #[default]
    Straight,
    /// 16ths everywhere (rolling hats / basslines on the 16th grid).
    Driving,
    /// Onsets on the triplet 8th (2/3 of the beat) as much as on the straight 8th.
    Swung,
    /// Kick every other beat (or less) in the drops.
    HalfTime,
}

impl Pulse {
    fn name(self) -> (&'static str, &'static str) {
        match self {
            Pulse::Straight => ("straight", "ストレート"),
            Pulse::Driving => ("driving 16ths", "16分で前へ"),
            Pulse::Swung => ("swung", "スウィング"),
            Pulse::HalfTime => ("half-time", "ハーフタイム"),
        }
    }
}

/// The track's "theme" read from the analysis (internal; summarised in the report).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub pulse: Pulse,
    /// Onsets per bar in the drops, / 9 (the 60-track set's median ≈ 1).
    pub density: f32,
    /// Mean spectral flatness of the drops (0 tonal … 1 noise): > 0.36 gritty, < 0.22 smooth.
    pub texture: f32,
    /// 0..1: how much of the track is an exposed lead (vocal / solo).
    pub vocal: f32,
    pub bpm: f32,
    /// Peak (drop) energy over the rest of the track's: big drops after quiet breaks are high.
    pub dynamics: f32,
    /// −1 minor … +1 major (mean `traits.mode`).
    pub mode: f32,
    /// Per section: the earlier section it repeats (`echo_of` with similarity ≥ 0.55), if any.
    pub repeats: Vec<Option<usize>>,
    /// Per section: its material letter (A, B …).
    pub material: Vec<u8>,
}

impl Profile {
    pub fn gritty(&self) -> bool {
        self.texture > 0.36
    }
    pub fn smooth(&self) -> bool {
        self.texture < 0.22
    }
}

pub fn profile(a: &Analysis) -> Profile {
    let ns = a.sections.len();
    let tr = |i: usize| a.traits.get(i);
    let peaks: Vec<usize> = (0..ns).filter(|&i| matches!(a.sections[i].kind, SectionKind::Drop | SectionKind::Chorus)).collect();
    let peaks: Vec<usize> = if peaks.is_empty() { (0..ns).filter(|&i| a.sections[i].energy >= 0.5).collect() } else { peaks };
    let mean = |f: &dyn Fn(&summit_analysis::dramaturgy::SectionTraits) -> f32| -> Option<f32> {
        let v: Vec<f32> = peaks.iter().filter_map(|&i| tr(i)).map(f).collect();
        if v.is_empty() {
            None
        } else {
            Some(v.iter().sum::<f32>() / v.len() as f32)
        }
    };
    let kick = mean(&|t| t.kick_density).unwrap_or(7.5);
    let onsets = mean(&|t| t.onset_density).unwrap_or(9.0);
    let flat = mean(&|t| t.flatness).unwrap_or(0.28);
    // where onsets fall inside the beat (on the refined grid)
    let (mut n50, mut n67, mut n16) = (0usize, 0usize, 0usize);
    let b = &a.beats;
    if b.len() > 2 {
        for &t in &a.onsets {
            let i = b.partition_point(|&x| x <= t);
            if i == 0 || i >= b.len() {
                continue;
            }
            let (b0, b1) = (b[i - 1], b[i]);
            let ph = ((t - b0) / (b1 - b0).max(1e-6)) as f32;
            if (ph - 0.5).abs() < 0.05 {
                n50 += 1;
            } else if (ph - 0.667).abs() < 0.05 {
                n67 += 1;
            }
            if (ph - 0.25).abs() < 0.04 || (ph - 0.75).abs() < 0.04 {
                n16 += 1;
            }
        }
    }
    let pulse = if kick < 5.0 && a.bpm >= 100.0 {
        Pulse::HalfTime
    } else if n67 >= 20 && n67 as f32 >= 0.6 * n50 as f32 && n67 as f32 >= 0.25 * n16 as f32 {
        Pulse::Swung
    } else if n16 as f32 > 1.5 * n50.max(1) as f32 && n16 >= 40 {
        Pulse::Driving
    } else {
        Pulse::Straight
    };
    let vocal = {
        let v: Vec<f32> = (0..ns).filter_map(tr).map(|t| if t.lead_alone { 1.0 } else { t.lead_score * 0.5 }).collect();
        if v.is_empty() {
            0.0
        } else {
            (v.iter().sum::<f32>() / v.len() as f32).clamp(0.0, 1.0)
        }
    };
    let repeats = (0..ns).map(|i| echo(a, i)).collect();
    let material = (0..ns).map(|i| tr(i).map(|t| t.motif).unwrap_or(i as u8)).collect();
    let (mut pe, mut np, mut oe, mut no) = (0.0f32, 0usize, 0.0f32, 0usize);
    for (i, s) in a.sections.iter().enumerate() {
        if peaks.contains(&i) {
            pe += s.energy;
            np += 1;
        } else {
            oe += s.energy;
            no += 1;
        }
    }
    let dynamics = if np > 0 && no > 0 { pe / np as f32 - oe / no as f32 } else { 0.0 };
    let mode = {
        let v: Vec<f32> = (0..ns).filter_map(tr).filter(|t| t.key_clarity > 0.2).map(|t| t.mode).collect();
        if v.is_empty() {
            0.0
        } else {
            v.iter().sum::<f32>() / v.len() as f32
        }
    };
    Profile { pulse, density: onsets / 9.0, texture: flat, vocal, bpm: a.bpm as f32, dynamics, mode, repeats, material }
}

/// The earlier section section `i` repeats: `echo_of` (similarity ≥ 0.55), or for analyses saved
/// before `echo_of` existed, the latest earlier section of the same material letter (same kind
/// class preferred).
pub fn echo(a: &Analysis, i: usize) -> Option<usize> {
    let t = a.traits.get(i)?;
    if let Some(j) = t.echo_of {
        return Some(j as usize).filter(|&j| j < i && t.similarity >= 0.55);
    }
    if t.occurrence <= 1 {
        return None;
    }
    let same = |j: &usize| a.traits.get(*j).is_some_and(|u| u.motif == t.motif);
    let kc = summit_analysis::dramaturgy::kind_class(a.sections[i].kind);
    (0..i).rev().filter(same).find(|&j| summit_analysis::dramaturgy::kind_class(a.sections[j].kind) == kc).or_else(|| (0..i).rev().find(same))
}

// ------------------------------------------------------------------ motif

/// The track's one idea.
#[derive(Clone, Debug, PartialEq)]
pub struct Motif {
    pub family: Family,
    /// A registered spatial family (`SPATIAL`) carrying the motif instead of the built-in
    /// renderer; `family` / `shape` then hold its nearest built-in (pixel mapping, metrics).
    pub spatial: Option<&'static SpatialFamily>,
    pub shape: Shape,
    /// Rhythmic signature: one step / pulse every `step_beats` (before Chase speed).
    pub step_beats: f32,
    pub soft: f32,
    pub stagger: f32,
    /// Pulse floor lift: calmer styles (less Movement) keep more of the rig glowing between pulses.
    pub lift: f32,
    /// Palette anchor (the first drop's main colour) and its names.
    pub anchor: Color,
    pub colour: (String, String),
    pub rhythm: (&'static str, &'static str),
    /// Pixel bars: the pattern of the peaks and of the calm sections (same family of movement).
    pub px_peak: Pattern,
    pub px_calm: Pattern,
    pub why: String,
    pub why_ja: String,
}

impl Motif {
    pub fn name(&self) -> (String, String) {
        if let Some(sf) = self.spatial {
            return (format!("{}, {}, {}", sf.name.0, self.colour.0, self.rhythm.0), format!("{}・{}・{}", sf.name.1, self.colour.1, self.rhythm.1));
        }
        let (s, sj) = self.shape.name();
        let (f, fj) = self.family.name();
        let shape = if self.family == Family::Wash { ("", "") } else { (s, sj) };
        (
            format!("{}{f}, {}, {}", if shape.0.is_empty() { String::new() } else { format!("{} ", shape.0) }, self.colour.0, self.rhythm.0),
            format!("{}{fj}・{}・{}", shape.1, self.colour.1, self.rhythm.1),
        )
    }
}

pub fn shape_id(s: Shape) -> &'static str {
    match s {
        Shape::Linear => "linear",
        Shape::CentreOut => "centre_out",
        Shape::EdgesIn => "edges_in",
    }
}

fn track_hash(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

fn h01(seed: u64, k: u64) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ 0x5bd1_e995;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Is the motif layer on? (`cohesion` ≥ 0.5; 0 keeps the classic per-phrase look pools.)
pub fn active(p: &GenParams) -> bool {
    p.cohesion >= 0.5
}

/// Pick the motif. `weight(family_id)` is the scheme's effect affinity on the home scheme
/// (1 without schemes); `anchor` the first peak's main colour.
pub fn choose(a: &Analysis, p: &GenParams, prof: &Profile, weight: &dyn Fn(&str) -> f32, anchor: Color) -> Motif {
    let mv = p.movement.clamp(0.0, 1.0);
    let style = p.style.as_str();
    let cands: [(Family, Shape); 11] = [
        (Family::Pulse, Shape::CentreOut),
        (Family::Pulse, Shape::Linear),
        (Family::Pulse, Shape::EdgesIn),
        (Family::Chase, Shape::CentreOut),
        (Family::Chase, Shape::Linear),
        (Family::Chase, Shape::EdgesIn),
        (Family::Run, Shape::Linear),
        (Family::Run, Shape::CentreOut),
        (Family::Alternate, Shape::Linear),
        (Family::Alternate, Shape::CentreOut),
        (Family::Wash, Shape::CentreOut),
    ];
    let mut best = (f32::MIN, cands[0], vec![]);
    for (ci, &(f, s)) in cands.iter().enumerate() {
        let mut sc = 0.5f32;
        let mut why: Vec<(&str, &str)> = vec![];
        let fam_pulse = match (prof.pulse, f) {
            (Pulse::HalfTime, Family::Pulse) => 0.35,
            (Pulse::HalfTime, Family::Chase | Family::Run) => -0.1,
            (Pulse::Straight, Family::Chase) => 0.2,
            (Pulse::Straight, Family::Pulse) => 0.12,
            (Pulse::Driving, Family::Run) => 0.3,
            (Pulse::Driving, Family::Chase) => 0.18,
            (Pulse::Swung, Family::Alternate) => 0.35,
            (Pulse::Swung, Family::Run) => 0.1,
            _ => 0.0,
        };
        if fam_pulse > 0.0 {
            why.push(match prof.pulse {
                Pulse::HalfTime => ("half-time kick", "ハーフタイムのキック"),
                Pulse::Straight => ("straight four-on-the-floor", "ストレートな4つ打ち"),
                Pulse::Driving => ("16ths drive the groove", "16分がグルーヴを押す"),
                Pulse::Swung => prof.pulse.name(),
            });
        }
        sc += fam_pulse;
        if prof.density > 1.15 && matches!(f, Family::Run | Family::Chase) {
            sc += 0.1;
            why.push(("busy", "音数が多い"));
        }
        if prof.density < 0.85 && matches!(f, Family::Pulse | Family::Wash) {
            sc += 0.12;
            why.push(("sparse", "音数が少ない"));
        }
        if prof.gritty() && matches!(f, Family::Chase | Family::Alternate) {
            sc += 0.1;
            why.push(("gritty texture: hard cuts", "ざらついた音色：ハードカット"));
        }
        if prof.smooth() && matches!(f, Family::Pulse | Family::Wash) {
            sc += 0.1;
            why.push(("smooth texture", "なめらかな音色"));
        }
        if prof.vocal > 0.3 && s == Shape::CentreOut {
            sc += 0.1;
            why.push(("a voice up front: centred", "前に出る声：中心に"));
        }
        // shape from the arc: big drops out of quiet → bursts from the centre; an even groove → a
        // sweep; a minor, tense track closes in from the edges
        if prof.dynamics > 0.45 && s == Shape::CentreOut {
            sc += 0.12;
            why.push(("big drops out of quiet: bursts from the centre", "静けさからの大きなドロップ：中心から弾ける"));
        }
        if prof.dynamics < 0.3 && s == Shape::Linear {
            sc += 0.12;
            why.push(("an even groove: a sweep", "起伏の少ないグルーヴ：流れ"));
        }
        if prof.mode < -0.25 && s == Shape::EdgesIn {
            sc += 0.12;
            why.push(("minor key: closing in from the edges", "短調：外から中心へ閉じる"));
        }
        // the set moves on: the previous tracks' motifs score lower
        let id = format!("{}/{}", f.id(), shape_id(s));
        let rec = &p.ideas.recent_motifs;
        if rec.contains(&id) {
            sc -= 0.22;
        } else if rec.iter().any(|r| r.split('/').next() == Some(f.id())) {
            sc -= 0.06;
        }
        sc += match (style, f, s) {
            _ => 0.0,
        };
        if f == Family::Wash {
            sc += if mv < 0.15 { 1.0 } else { -0.3 };
        } else if mv < 0.15 {
            sc -= 1.0;
        }
        if mv < 0.35 && f == Family::Pulse {
            sc += 0.15;
        }
        if mv > 0.75 && matches!(f, Family::Run | Family::Chase) {
            sc += 0.08;
        }
        // [rows] Chases / Pulses: Off never picks the family, On prefers it
        let row = match f {
            Family::Chase | Family::Run | Family::Alternate => Some(crate::rows::Row::Chases),
            Family::Pulse => Some(crate::rows::Row::Pulses),
            Family::Wash => None,
        };
        if let Some(r) = row {
            if crate::rows::off(p, r) {
                sc -= 100.0;
            } else if crate::rows::on(p, r) {
                sc += 0.6; // the user asked for it: it beats the music's lean (half-time → pulse is +0.35)
            }
        }
        // the scheme's effect affinity (1 = neutral)
        let w = weight(f.id());
        sc += 0.3 * (w - 1.0);
        if w > 1.1 {
            why.push(("suits the scheme", "配色に合う"));
        }
        // Regenerate: another seed can pick a close runner-up
        sc += 0.22 * h01(crate::seeds::stream(p, crate::seeds::MOTIF) ^ track_hash(&a.track_id), ci as u64);
        if sc > best.0 {
            best = (sc, (f, s), why);
        }
    }
    // [seeds] a locked motif stays (when it's a built-in candidate)
    let locked = p.locks.motif.as_deref();
    if let Some(&c) = cands.iter().find(|&&(f, s)| locked == Some(format!("{}/{}", f.id(), shape_id(s)).as_str())) {
        best = (f32::MAX, c, vec![("kept (locked)", "固定")]);
    }
    let ((family, shape), mut reasons) = (best.1, best.2);
    // [spatial] registered families compete on the same footing (their own fit + the jitter)
    let mut spatial: Option<&'static SpatialFamily> = None;
    let mut top = best.0;
    for (k, sf) in SPATIAL.iter().enumerate() {
        if locked == Some(sf.id) {
            spatial = Some(sf);
            break;
        }
        if best.0 == f32::MAX {
            break;
        }
        let rec = if p.ideas.recent_motifs.iter().any(|r| r == sf.id) { 0.22 } else { 0.0 };
        let sc = 0.5 + (sf.fit)(prof, p) - rec + 0.22 * h01(crate::seeds::stream(p, crate::seeds::MOTIF) ^ track_hash(&a.track_id), 0x5a00 + k as u64);
        if sc > top {
            top = sc;
            spatial = Some(sf);
        }
    }
    let (family, shape) = spatial.map(|sf| (sf.nearest.0, sf.nearest.1)).unwrap_or((family, shape));
    if let Some(sf) = spatial {
        reasons = vec![(sf.why.0, sf.why.1)];
    }
    let (step_beats, rhythm) = match (prof.pulse, family) {
        (_, Family::Wash) => (8.0, ("slow", "ゆっくり")),
        (Pulse::HalfTime, _) => (2.0, ("half-time", "ハーフタイム")),
        (Pulse::Driving, Family::Run) => (0.5, ("on 8ths", "8分")),
        (Pulse::Driving, _) if mv > 0.5 => (0.5, ("on 8ths", "8分")),
        (Pulse::Swung, _) => (1.0, ("swung, on the beat", "スウィング・拍ごと")),
        _ if mv > 0.8 => (0.5, ("on 8ths", "8分")),
        _ => (1.0, ("on the beat", "拍ごと")),
    };
    let soft = match family {
        Family::Chase => {
            if prof.smooth() {
                0.4
            } else {
                0.0
            }
        }
        Family::Pulse => {
            if prof.gritty() {
                0.35
            } else if prof.smooth() {
                0.75
            } else {
                0.55
            }
        }
        Family::Run => 0.75,
        _ => 0.0,
    };
    let stagger = match family {
        Family::Pulse => 0.18,
        _ => 1.0,
    };
    // pixel bars: the same movement, in pixels
    let (px_peak, px_calm) = match (family, shape) {
        (Family::Pulse, Shape::CentreOut) | (Family::Wash, _) => (Pattern::CentreOut, Pattern::Scan),
        (Family::Pulse, _) => (Pattern::BarPairs, Pattern::Scan),
        (Family::Chase, Shape::CentreOut) => (Pattern::BarPairs, Pattern::CentreOut),
        (Family::Chase, _) => (if prof.gritty() { Pattern::Barcode } else { Pattern::Wipe }, Pattern::Scan),
        (Family::Run, _) => (Pattern::BarPairs, Pattern::Scan),
        (Family::Alternate, _) => (Pattern::Alternate, Pattern::CentreOut),
    };
    let colour = colour_names(anchor);
    let lift = 0.3 * (1.0 - mv);
    let mut m = Motif { family, spatial, shape, step_beats, soft, stagger, lift, anchor, colour, rhythm, px_peak, px_calm, why: String::new(), why_ja: String::new() };
    let (n, nj) = m.name();
    let rs: Vec<&str> = reasons.iter().map(|r| r.0).collect();
    let rsj: Vec<&str> = reasons.iter().map(|r| r.1).collect();
    let reps = prof.repeats.iter().filter(|r| r.is_some()).count();
    m.why = format!(
        "Motif: {n} — {}{}; every section varies it{}",
        if rs.is_empty() { "the style's pick".to_string() } else { rs.join(", ") },
        format!(" ({} BPM)", a.bpm.round()),
        if reps > 0 { format!(", {reps} repeated section{} get their earlier look again", if reps > 1 { "s" } else { "" }) } else { String::new() }
    );
    m.why_ja = format!(
        "モチーフ：{nj} — {}（{} BPM）。各セクションはその変奏{}",
        if rsj.is_empty() { "スタイルの選択".to_string() } else { rsj.join("、") },
        a.bpm.round(),
        if reps > 0 { format!("、繰り返す{reps}セクションは前と同じ見た目") } else { String::new() }
    );
    m
}

fn colour_names(c: Color) -> (String, String) {
    if let Some(s) = crate::schemes::swatch_of(c) {
        return (s.name.to_lowercase(), s.name_ja.to_string());
    }
    let en = crate::generate::colour_name(c);
    let ja = match en {
        "red" => "赤",
        "orange" => "オレンジ",
        "amber" => "アンバー",
        "yellow" => "黄",
        "green" => "緑",
        "cyan" => "シアン",
        "blue" => "青",
        "purple" => "紫",
        "magenta" => "マゼンタ",
        "pink" => "ピンク",
        "white" => "白",
        _ => en,
    };
    (en.to_string(), ja.to_string())
}

// ------------------------------------------------------------------ variation grammar

/// Which variation of the motif a section plays.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VarKind {
    /// Silent / dark intro.
    Dark,
    /// Intro / interlude: narrow, half speed, low.
    #[default]
    Sparse,
    /// Verse / groove: most of the rig, at tempo, mid level.
    Groove,
    /// Build: widening and accelerating.
    Develop,
    /// First drop: full rig, full level.
    Statement,
    /// Later drops: the statement escalated (2× speed → second colour → mirrored answers).
    Escalated,
    /// Breakdown after a drop: dim, half speed, half rig.
    Afterimage,
    /// Outro: narrowing to the centre, half speed, fading.
    Resolve,
}

/// One section's variation.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Variation {
    pub kind: VarKind,
    /// Escalation steps (later drops: 1 = 2× speed, 2 = + second colour, 3 = + mirrored answers).
    #[serde(default)]
    pub level: u8,
    /// Speed multiplier at the start / end of the section (½, 1, 2 …).
    pub speed: (f32, f32),
    /// Spread at the start / end (lit share of the rig).
    pub width: (f32, f32),
    /// Base level at the start / end (before energy following and master).
    pub intensity: (f32, f32),
    /// Mirrored (inversion).
    #[serde(default)]
    pub reverse: bool,
    /// Odd phrases answer the even ones mirrored.
    #[serde(default)]
    pub answer: bool,
    /// Second colour of the scheme (the third palette slot) joins.
    #[serde(default)]
    pub colour: bool,
    /// Bars (secondary group) level; 0 = they sit out.
    pub bars: f32,
    /// The earlier section this one repeats (same variation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeats: Option<usize>,
    /// "Motif escalated: full rig, 2× speed" (the UI shows "Drop 2 · …").
    pub label: String,
    pub label_ja: String,
}

fn var(kind: VarKind) -> Variation {
    let mut v = Variation { kind, ..Default::default() };
    match kind {
        VarKind::Dark => {
            v.speed = (1.0, 1.0);
            v.width = (0.0, 0.0);
            v.intensity = (0.0, 0.0);
        }
        VarKind::Sparse => {
            v.speed = (1.0, 1.0);
            v.width = (0.8, 0.95);
            v.intensity = (0.72, 0.82);
            v.bars = 0.60;
        }
        VarKind::Groove => {
            v.speed = (1.0, 1.0);
            v.width = (0.9, 1.0);
            v.intensity = (0.88, 0.90);
            v.bars = 0.80;
        }
        VarKind::Develop => {
            v.speed = (1.0, 2.0);
            v.width = (0.75, 1.0);
            v.intensity = (0.72, 0.95);
            v.bars = 0.78;
        }
        VarKind::Statement => {
            v.speed = (1.0, 1.0);
            v.width = (1.0, 1.0);
            v.intensity = (1.0, 1.0);
            v.answer = true;
            v.bars = 0.95;
        }
        VarKind::Escalated => {
            v.speed = (2.0, 2.0);
            v.width = (1.0, 1.0);
            v.intensity = (1.0, 1.0);
            v.answer = true;
            v.bars = 1.0;
        }
        VarKind::Afterimage => {
            v.speed = (1.0, 1.0);
            v.width = (0.85, 0.85);
            v.intensity = (0.72, 0.68);
            v.bars = 0.68;
        }
        VarKind::Resolve => {
            v.speed = (1.0, 1.0);
            v.width = (1.0, 0.75);
            v.intensity = (0.80, 0.68);
            v.bars = 0.62;
        }
    }
    v
}

/// [motion] The plain variation of a kind (close-ups of a move outside a track).
pub fn demo_variation(kind: VarKind) -> Variation {
    var(kind)
}

fn label(v: &mut Variation) {
    let (en, ja): (String, String) = match v.kind {
        VarKind::Dark => ("dark: the motif waits".into(), "暗転：モチーフは待機".into()),
        VarKind::Sparse => ("Motif stated sparsely: the centre, ½ speed".into(), "モチーフを控えめに提示：中央だけ、½速".into()),
        VarKind::Groove => ("Motif in the groove: most of the rig, at tempo".into(), "グルーヴの中のモチーフ：リグの大部分、原速".into()),
        VarKind::Develop => ("Motif developing: widening, ½× → 2× speed".into(), "モチーフが展開：広がり、½×→2×に加速".into()),
        VarKind::Statement => ("Motif in full: full rig, phrases answer mirrored".into(), "モチーフ全開：リグ全体、フレーズごとに鏡像で応答".into()),
        VarKind::Escalated => {
            let mut a = vec![("full rig", "リグ全体"), ("2× speed", "2倍速")];
            if v.colour {
                a.push(("+ second colour", "+ 第2色"));
            }
            if v.level >= 3 {
                a.push(("bars double", "バーも倍"));
            }
            (
                format!("Motif escalated: {}", a.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")),
                format!("モチーフをエスカレート：{}", a.iter().map(|x| x.1).collect::<Vec<_>>().join("、")),
            )
        }
        VarKind::Afterimage => ("Motif afterimage: dim, half rig, ½ speed".into(), "モチーフの残像：暗く、リグ半分、½速".into()),
        VarKind::Resolve => ("Motif resolving: narrowing to the centre, ½ speed".into(), "モチーフが解決：中心へ狭まる、½速".into()),
    };
    v.label = en;
    v.label_ja = ja;
}

/// [songform2] Song form: the level the choruses before the last one are held at (the last one is 1.0).
pub const CHORUS_HOLD: f32 = 0.88;

/// [songform2] The song's biggest peak in song form: the last chorus of at least 8 bars (the re-entry after the
/// bridge; a short tag after it is not it), else the last chorus. None in club form (the peaks are drops: they
/// escalate drop on drop as before) and with a single chorus.
pub fn song_climax(a: &Analysis) -> Option<usize> {
    let ch: Vec<usize> = a.sections.iter().enumerate().filter(|(_, s)| s.kind == SectionKind::Chorus).map(|(i, _)| i).collect();
    let drops = a.sections.iter().filter(|s| s.kind == SectionKind::Drop).count();
    if ch.len() < 2 || drops > ch.len() {
        return None;
    }
    ch.iter().rev().find(|&&i| a.sections[i].bars >= 8).or(ch.last()).copied()
}

/// One variation per analysis section (the variation grammar).
pub fn variations(a: &Analysis, p: &GenParams, prof: &Profile) -> Vec<Variation> {
    let ns = a.sections.len();
    let mut out: Vec<Variation> = Vec::with_capacity(ns);
    let mut drops = 0u8;
    let n_drops = a.sections.iter().filter(|s| matches!(s.kind, SectionKind::Drop | SectionKind::Chorus)).count();
    let mut seen_drop = false;
    let climax = song_climax(a);
    for (i, s) in a.sections.iter().enumerate() {
        let after_drop = i > 0 && matches!(a.sections[i - 1].kind, SectionKind::Drop | SectionKind::Chorus);
        let mut v = match s.kind {
            SectionKind::Drop | SectionKind::Chorus => {
                drops += 1;
                seen_drop = true;
                if drops == 1 {
                    var(VarKind::Statement)
                } else {
                    let mut v = var(VarKind::Escalated);
                    // escalation builds drop on drop; the last drop of three or more is the climax
                    let lvl = ((drops - 1) as usize + usize::from(drops as usize == n_drops && n_drops >= 3)).min(3) as u8;
                    v.level = lvl;
                    v.colour = lvl >= 2;
                    if lvl >= 3 {
                        v.bars = 0.85;
                    }
                    v
                }
            }
            SectionKind::Build => var(VarKind::Develop),
            SectionKind::Intro => {
                if s.energy >= 0.6 {
                    let mut v = var(VarKind::Groove);
                    v.intensity = (0.45, 0.45);
                    v
                } else {
                    var(VarKind::Sparse)
                }
            }
            SectionKind::Outro => var(VarKind::Resolve),
            SectionKind::Break => {
                if seen_drop && (after_drop || i >= 2 && matches!(a.sections[i - 2].kind, SectionKind::Drop | SectionKind::Chorus)) {
                    var(VarKind::Afterimage)
                } else {
                    var(VarKind::Sparse)
                }
            }
            _ => {
                if after_drop && s.energy < 0.55 {
                    var(VarKind::Afterimage)
                } else {
                    var(VarKind::Groove)
                }
            }
        };
        // repeated material (not drops: they escalate) gets the earlier section's variation
        if !matches!(s.kind, SectionKind::Drop | SectionKind::Chorus) {
            if let Some(j) = prof.repeats.get(i).copied().flatten() {
                if j < out.len() && summit_analysis::dramaturgy::kind_class(a.sections[j].kind) == summit_analysis::dramaturgy::kind_class(s.kind) && out[j].kind != VarKind::Dark {
                    v = Variation { repeats: Some(j), label: String::new(), label_ja: String::new(), ..out[j].clone() };
                }
            }
        }
        // [songform2] song form: the last chorus is the song's biggest peak. The choruses before it (and a short
        // tag after it) hold a little back and stop one escalation step under it; it gets the top step and the
        // full level, however many peaks came before.
        let is_climax = climax == Some(i);
        if let Some(c) = climax.filter(|_| matches!(s.kind, SectionKind::Chorus | SectionKind::Drop)) {
            if i == c {
                if n_drops >= 3 && v.kind == VarKind::Escalated {
                    v.level = 3;
                    v.colour = true;
                    v.bars = 0.85;
                }
            } else {
                v.intensity = (v.intensity.0 * CHORUS_HOLD, v.intensity.1 * CHORUS_HOLD);
                if v.level >= 3 {
                    v.level = 2;
                    v.bars = 0.7;
                }
            }
        }
        if p.movement < 0.15 {
            v.answer = false;
        }
        label(&mut v);
        if is_climax {
            v.label = format!("{} (the last chorus: the song's biggest peak)", v.label);
        }
        if let Some(j) = v.repeats {
            v.label = format!("{} (as {} {})", v.label, kind_word(a.sections[j].kind), occurrence(a, j));
            v.label_ja = format!("{}（{} {}と同じ）", v.label_ja, kind_word_ja(a.sections[j].kind), occurrence(a, j));
        }
        out.push(v);
    }
    out
}

fn occurrence(a: &Analysis, j: usize) -> usize {
    a.sections[..=j].iter().filter(|s| s.kind == a.sections[j].kind).count()
}

fn kind_word(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "Intro",
        SectionKind::Verse => "Verse",
        SectionKind::Chorus => "Chorus",
        SectionKind::Build => "Build",
        SectionKind::Drop => "Drop",
        SectionKind::Break => "Break",
        SectionKind::Bridge => "Bridge",
        SectionKind::Outro => "Outro",
        SectionKind::Other => "Section",
    }
}

fn kind_word_ja(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "イントロ",
        SectionKind::Verse => "ヴァース",
        SectionKind::Chorus => "コーラス",
        SectionKind::Build => "ビルド",
        SectionKind::Drop => "ドロップ",
        SectionKind::Break => "ブレイク",
        SectionKind::Bridge => "ブリッジ",
        SectionKind::Outro => "アウトロ",
        SectionKind::Other => "セクション",
    }
}

/// Motif cues for a stretch of a section: (primary fx, primary level, bars fx, bars level).
/// `f0..f1` = where the stretch sits in the section (0..1), `odd` = an odd phrase (answers),
/// `quant` = the generator's speed quantiser (Chase speed), `pal` = [main, contrast, accent].
#[allow(clippy::too_many_arguments)]
pub fn looks(m: &Motif, v: &Variation, pal: [Color; 3], f: f32, odd: bool, quant: &dyn Fn(f32) -> f32) -> (MotifFx, f32, MotifFx, f32) {
    let lerp = |x: (f32, f32)| x.0 + (x.1 - x.0) * f.clamp(0.0, 1.0);
    let [main, k, x] = pal;
    // a building motif accelerates in steps (½ → 1 → 2), it doesn't slide
    let sp = if v.kind == VarKind::Develop {
        if f < 0.4 {
            v.speed.0
        } else if f < 0.75 {
            1.0
        } else {
            v.speed.1
        }
    } else {
        lerp(v.speed)
    };
    let step = quant(m.step_beats / sp.max(0.125));
    let reverse = v.reverse ^ (v.answer && odd);
    let second = if x != Color::BLACK && x != main { x } else { k };
    let colors = match m.family {
        Family::Chase | Family::Alternate => {
            if v.colour && second != k {
                vec![main, k, second, k]
            } else {
                vec![main, k]
            }
        }
        _ => {
            if v.colour && second != Color::BLACK {
                vec![main, second]
            } else {
                vec![main]
            }
        }
    };
    let floor = match m.family {
        Family::Pulse => {
            if matches!(v.kind, VarKind::Statement | VarKind::Escalated) {
                0.0
            } else {
                (if matches!(v.kind, VarKind::Afterimage | VarKind::Sparse | VarKind::Resolve) { 0.25 } else { 0.08 } + m.lift).min(0.6)
            }
        }
        Family::Run => {
            if matches!(v.kind, VarKind::Statement | VarKind::Escalated) {
                0.0
            } else if matches!(v.kind, VarKind::Groove | VarKind::Develop) {
                0.08 + 0.5 * m.lift
            } else {
                0.2 // the afterimage glows: the running light over a lit half rig
            }
        }
        _ => 0.0,
    };
    // afterimages and sparse statements are softer (the same shape, its edges blurred);
    // peak washes breathe rhythmically so they never collapse into a static 10-second hold
    let soft = match (m.family, v.kind) {
        (Family::Chase, VarKind::Afterimage | VarKind::Sparse | VarKind::Resolve) => (m.soft + 0.4).min(0.8),
        (Family::Pulse, VarKind::Afterimage | VarKind::Sparse | VarKind::Resolve) => (m.soft + 0.2).min(0.9),
        (Family::Wash, VarKind::Statement | VarKind::Escalated) => 0.35,
        _ => m.soft,
    };
    let prim = MotifFx { family: m.family, shape: m.shape, colors, step_beats: step, reverse, width: lerp(v.width), floor, soft, stagger: m.stagger };
    // bars: the same motif at half speed (the rhythm under it), mirrored against the wedges;
    // in the top escalation they double instead; bars never carry a muddy dim floor wash
    let bar_step = if v.level >= 3 { step } else { quant(m.step_beats * 2.0 / sp.max(0.125)) };
    let bar_col = if k != Color::BLACK { k } else { main };
    let bars = MotifFx {
        family: if m.family == Family::Alternate { Family::Pulse } else { m.family },
        shape: m.shape,
        colors: if m.family == Family::Chase || m.family == Family::Alternate { vec![bar_col, Color::BLACK] } else { vec![bar_col] },
        step_beats: bar_step,
        reverse: !reverse,
        width: lerp(v.width),
        floor: 0.0,
        soft: if m.family == Family::Alternate { 0.5 } else { soft },
        stagger: if m.family == Family::Alternate { 0.18 } else { m.stagger },
    };
    // On odd peak phrases below climax level, cleanly silence the bars (0%) instead of letting them sit at a muddy 15% wash
    let bar_lvl = if matches!(v.kind, VarKind::Statement | VarKind::Escalated) && odd && v.level < 3 {
        0.0
    } else {
        v.bars
    };
    (prim, lerp(v.intensity), bars, bar_lvl)
}

/// A fill (last bar of a phrase): the motif's own fragment at double speed, mirrored.
pub fn fill(m: &Motif, pal: [Color; 3], quant: &dyn Fn(f32) -> f32) -> MotifFx {
    let c = if pal[2] != Color::BLACK { pal[2] } else { pal[0] };
    MotifFx {
        family: if m.family == Family::Wash { Family::Pulse } else { m.family },
        shape: m.shape,
        colors: if m.family == Family::Chase || m.family == Family::Alternate { vec![c, Color::BLACK] } else { vec![c] },
        step_beats: quant((m.step_beats / 4.0).max(0.25)),
        reverse: true,
        width: 1.0,
        floor: 0.0,
        soft: if m.family == Family::Run { 1.5 } else { m.soft.min(0.4) },
        stagger: m.stagger,
    }
}

// ------------------------------------------------------------------ [spatial] registration hook

/// One variation of the motif, in the axes every spatial family takes (LIGHTING_SCHEMES.md ›
/// Spatial families): direction (`shape` + `mirror`), speed (`step_beats`), spread (`width`),
/// density (`floor` / the bars level), colour (`colors`: scheme roles, black = dark half).
#[derive(Clone, Debug)]
pub struct SpatialCall<'a> {
    pub shape: Shape,
    pub mirror: bool,
    pub colors: &'a [Color],
    pub step_beats: f32,
    pub width: f32,
    pub floor: f32,
    pub soft: f32,
    /// The secondary group (bars, pixel bars) rather than the wedges.
    pub secondary: bool,
}

/// A movement family another module registers for the motif (`// [spatial]` below).
pub struct SpatialFamily {
    /// Stable id, stored as the motif id ("pair_sweep_in").
    pub id: &'static str,
    /// (EN, JA) name in the why line: "pair sweep in".
    pub name: (&'static str, &'static str),
    /// (EN, JA) reason when picked.
    pub why: (&'static str, &'static str),
    /// Nearest built-in (family, shape): the pixel patterns and the cohesion metric use it.
    pub nearest: (Family, Shape),
    /// Fit to the track, about −0.5 … +0.5 (built-ins score 0 … +0.6 above the 0.5 base).
    pub fit: fn(&Profile, &GenParams) -> f32,
    /// The cue effect for one variation (None = fall back to the built-in renderer).
    pub cue: fn(&SpatialCall) -> Option<Effect>,
}

impl std::fmt::Debug for SpatialFamily {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpatialFamily({})", self.id)
    }
}

impl PartialEq for SpatialFamily {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}

fn sweep_call(fam: crate::spatial::Family, call: &SpatialCall, tail: f32) -> Option<Effect> {
    let mut f = crate::spatial::SweepFx::new(fam);
    f.step_beats = call.step_beats.max(0.0625);
    f.reverse = call.mirror;
    f.span = call.width.clamp(0.0, 1.0);
    f.floor = 0.0;
    f.tail = tail;
    f.colors = call.colors.to_vec();
    Some(Effect::Sweep(f))
}

fn spatial_gate(p: &GenParams) -> Option<f32> {
    if p.movement < 0.15 || crate::rows::off(p, crate::rows::Row::Chases) {
        Some(-100.0)
    } else {
        None
    }
}

/// Registered spatial families. `// [spatial]`: add `SpatialFamily { … }` entries here (the
/// spatial module owns their renderers; this list is the only shared line).
pub static SPATIAL: &[SpatialFamily] = &[
    SpatialFamily {
        id: "pairs_in",
        name: ("mirror pairs in", "鏡像ペア（外→内）"),
        why: ("mirror pairs stepping in from the edges", "外から中央へ鏡像ペアがステップ"),
        nearest: (Family::Run, Shape::EdgesIn),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.05;
            if prof.mode < -0.25 {
                sc += 0.15;
            }
            if prof.gritty() {
                sc += 0.1;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::PairsIn, call, if call.soft > 0.3 { 0.5 } else { 0.25 }),
    },
    SpatialFamily {
        id: "pairs_out",
        name: ("mirror pairs out", "鏡像ペア（内→外）"),
        why: ("mirror pairs stepping out from the centre", "中央から外へ鏡像ペアがステップ"),
        nearest: (Family::Run, Shape::CentreOut),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.06;
            if prof.dynamics > 0.45 {
                sc += 0.15;
            }
            if prof.vocal > 0.3 {
                sc += 0.08;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::PairsOut, call, if call.soft > 0.3 { 0.5 } else { 0.25 }),
    },
    SpatialFamily {
        id: "sides",
        name: ("left-right sides", "左右交互"),
        why: ("left and right halves alternating cleanly", "左右の半分がくっきり交互に"),
        nearest: (Family::Alternate, Shape::CentreOut),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.05;
            if matches!(prof.pulse, Pulse::Straight | Pulse::Swung) {
                sc += 0.15;
            }
            if prof.gritty() {
                sc += 0.1;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::Sides, call, if call.soft > 0.3 { 0.25 } else { 0.0 }),
    },
    SpatialFamily {
        id: "odd_even",
        name: ("odd-even architecture", "奇数・偶数交互"),
        why: ("odd and even fixtures alternating with hard cuts", "奇数と偶数がハードカットで交互に"),
        nearest: (Family::Alternate, Shape::Linear),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.05;
            if matches!(prof.pulse, Pulse::Swung | Pulse::Driving) {
                sc += 0.15;
            }
            if prof.gritty() {
                sc += 0.1;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::OddEven, call, if call.soft > 0.3 { 0.25 } else { 0.0 }),
    },
    SpatialFamily {
        id: "side_columns",
        name: ("side columns", "サイドコラム"),
        why: ("mirrored outer columns framing a pitch-black centre", "外側の鏡像コラムが暗い中央を縁取る"),
        nearest: (Family::Pulse, Shape::EdgesIn),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.05;
            if prof.mode < -0.2 {
                sc += 0.14;
            }
            if prof.gritty() {
                sc += 0.1;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::SideColumns, call, 0.0),
    },
    SpatialFamily {
        id: "chevron_3",
        name: ("3-zone chevron", "3段シェブロン"),
        why: ("three symmetric architectural zones stepping cleanly", "対称の3ゾーンが建築的にステップ"),
        nearest: (Family::Run, Shape::CentreOut),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.06;
            if matches!(prof.pulse, Pulse::Straight | Pulse::Driving) {
                sc += 0.14;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::Chevron3, call, 0.2),
    },
    SpatialFamily {
        id: "frame_pulse",
        name: ("frame pulse", "フレームパルス"),
        why: ("outer frame alternating sharply with inner core", "外枠と中央コアが鋭く交互に"),
        nearest: (Family::Alternate, Shape::CentreOut),
        fit: |prof, p| {
            if let Some(v) = spatial_gate(p) {
                return v;
            }
            let mut sc = 0.05;
            if prof.dynamics > 0.4 {
                sc += 0.14;
            }
            if crate::rows::on(p, crate::rows::Row::Chases) {
                sc += 0.6;
            }
            sc
        },
        cue: |call| sweep_call(crate::spatial::Family::FramePulse, call, 0.0),
    },
];

/// The cue effect for a motif variation: the registered family's, else the built-in renderer's.
pub fn effect(m: &Motif, fx: MotifFx, secondary: bool) -> Effect {
    if let Some(sf) = m.spatial {
        let call = SpatialCall { shape: fx.shape, mirror: fx.reverse, colors: &fx.colors, step_beats: fx.step_beats, width: fx.width, floor: fx.floor, soft: fx.soft, secondary };
        if let Some(e) = (sf.cue)(&call) {
            return e;
        }
    }
    Effect::Motif(fx)
}

// ------------------------------------------------------------------ report + confinement

/// Ideas that bring a second movement language: at most one per track, at one structural peak.
pub const MOTION_IDEAS: &[&str] = &["slow_sheet", "zoetrope", "note_lights", "physics_body", "data_scroll"];

/// The motif as stored in the show (`Show::motif`) for the timeline's why line.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct MotifReport {
    /// "pulse/centre_out" (set memory: `IdeaParams::recent_motifs`).
    #[serde(default)]
    pub id: String,
    /// "centre-out pulse, red, half-time".
    pub name: String,
    pub name_ja: String,
    pub family: Family,
    pub shape: Shape,
    pub step_beats: f32,
    pub why: String,
    pub why_ja: String,
    pub profile: Profile,
    /// One per show section.
    pub sections: Vec<Variation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px_peak: Option<Pattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px_calm: Option<Pattern>,
    /// The one contrasting moment (a second movement language), if any: "physics_body at Drop 3".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast_ja: Option<String>,
}

pub fn report(m: &Motif, prof: &Profile, vars: &[Variation]) -> MotifReport {
    let (name, name_ja) = m.name();
    MotifReport {
        id: m.spatial.map(|sf| sf.id.to_string()).unwrap_or_else(|| format!("{}/{}", m.family.id(), shape_id(m.shape))),
        name,
        name_ja,
        family: m.family,
        shape: m.shape,
        step_beats: m.step_beats,
        why: m.why.clone(),
        why_ja: m.why_ja.clone(),
        profile: prof.clone(),
        sections: vars.to_vec(),
        px_peak: Some(m.px_peak),
        px_calm: Some(m.px_calm),
        contrast: None,
        contrast_ja: None,
    }
}

/// After the block passes: a second movement language (`MOTION_IDEAS`) may stay at one structural
/// peak only — the span overlapping the strongest drop (or the longest breakdown) — elsewhere the
/// motif's own cues (`before`: the generator's tracks) come back. Returns the kept span's label.
pub fn confine(show: &mut Show, before: &[crate::show::GroupTrack]) -> Option<(String, String)> {
    let motion: Vec<usize> = (0..show.blocks.len()).filter(|&i| MOTION_IDEAS.contains(&show.blocks[i].block.as_str())).collect();
    if motion.is_empty() {
        return None;
    }
    let secs = show.sections.clone();
    let peak_score = |s: f64, e: f64| -> f32 {
        let mut best = 0.0f32;
        for x in &secs {
            if x.start < e && s < x.end {
                let ov = (e.min(x.end) - s.max(x.start)).max(0.0) as f32;
                let w = match x.kind {
                    SectionKind::Drop | SectionKind::Chorus => 1.0 + x.energy,
                    SectionKind::Break => 0.8 + 0.01 * ((x.end - x.start) as f32 / 4.0).min(32.0),
                    _ => 0.3,
                };
                best = best.max(w * ov.min(64.0) / 64.0 + 0.001 * ov);
            }
        }
        best
    };
    // keep one block (the best-scored span's) and only that span
    let keep = *motion.iter().max_by(|&&i, &&j| peak_score(show.blocks[i].start, show.blocks[i].end).total_cmp(&peak_score(show.blocks[j].start, show.blocks[j].end))).unwrap();
    let kept = show.blocks[keep].clone();
    let drop: Vec<(f64, f64)> = motion.iter().filter(|&&i| i != keep).map(|&i| (show.blocks[i].start, show.blocks[i].end)).collect();
    for &(s, e) in &drop {
        for tr in show.tracks.iter_mut() {
            let Some(orig) = before.iter().find(|t| t.group == tr.group) else {
                // a track the blocks added: drop its cues there
                tr.cues.retain(|c| c.end <= s || c.start >= e);
                continue;
            };
            restore(&mut tr.cues, &orig.cues, s, e);
        }
    }
    show.blocks.retain(|b| !(MOTION_IDEAS.contains(&b.block.as_str()) && !(b.block == kept.block && b.start == kept.start && b.end == kept.end)));
    let at = secs.iter().find(|x| x.start < kept.end && kept.start < x.end).map(|x| x.label.clone()).unwrap_or_default();
    let name = crate::ideas::IDEAS.iter().find(|d| d.id == kept.block).map(|d| (d.name, d.name_ja)).unwrap_or((kept.block.as_str(), kept.block.as_str()));
    Some((
        format!("{} at {at}: the one contrasting moment{}", name.0, if drop.is_empty() { String::new() } else { format!(" ({} other span{} back to the motif)", drop.len(), if drop.len() > 1 { "s" } else { "" }) }),
        format!("{}（{at}）：唯一の対比の瞬間", name.1),
    ))
}

/// Put the original cues of [s, e) back on a track (cues crossing the edges are cut there).
fn restore(cues: &mut Vec<Cue>, orig: &[Cue], s: f64, e: f64) {
    let mut out: Vec<Cue> = Vec::with_capacity(cues.len() + 4);
    for c in cues.iter() {
        if c.end <= s || c.start >= e {
            out.push(c.clone());
            continue;
        }
        if c.start < s {
            let mut a = c.clone();
            a.end = s;
            a.intensity_to = None;
            out.push(a);
        }
        if c.end > e {
            let mut b = c.clone();
            b.start = e;
            b.fade_in = 0.0;
            out.push(b);
        }
    }
    for c in orig {
        if c.end <= s || c.start >= e {
            continue;
        }
        let mut x = c.clone();
        x.start = x.start.max(s);
        x.end = x.end.min(e);
        if x.end - x.start > 1e-6 {
            out.push(x);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    *cues = out;
}

/// Effect colours of a motif cue (for the passes that recolour: schemes, earned colour …).
pub fn colours_mut(e: &mut Effect) -> Option<&mut Vec<Color>> {
    match e {
        Effect::Motif(fx) => Some(&mut fx.colors),
        _ => None,
    }
}
