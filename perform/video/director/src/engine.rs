//! The director: music + light + venue → EDL.
//!
//! The film is the light show in real time: the lights are always sampled at the audio's time, the
//! room is empty, and the camera's only job is to show the rig and its light from the best angle.
//!
//! 1. Cut points: every section is tiled with long takes (4–16 bars) whose length follows its
//!    kind and energy; all cuts sit on bar lines, and a drop always starts a shot.
//! 2. For each slot, every shot in the vocabulary is built (both mirror images), framed on the
//!    light that is on during the slot, and scored: grammar weight for the section × the style's
//!    taste × light in frame × novelty. Candidates that would jump-cut (30° rule), cross the line
//!    (180° rule) or look at darkness are out.
//! 3. Transitions follow from the music: hard cuts at drops, dissolves in quiet parts.

use crate::edl::*;
use crate::highlight::{self, clock, Seg};
use crate::music::Timeline;
use crate::shots::{self, Ease, ShotCtx, ShotKind};
use crate::stage::{score_shot, LightField, Stage};
use crate::style::Style;
use crate::{hash_str, r3, r3v, v, Rng};
use perform_lighting::analysis::Analysis;
use perform_lighting::{SectionKind, Show, Venue};

pub const GENERATOR: &str = "summit-director";
pub const GENERATOR_VERSION: &str = "2.0";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Full,
    /// About this many seconds, built around the drops.
    Highlight { seconds: f64 },
}

#[derive(Clone, Debug)]
pub struct Options {
    /// A `style::STYLES` id.
    pub style: String,
    pub seed: u64,
    pub cut: Cut,
    /// Title card, lower thirds, end card. Off by default: the film is the show.
    pub overlays: bool,
    /// Width / height.
    pub aspect: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options { style: "showcase".into(), seed: 1, cut: Cut::Full, overlays: false, aspect: 16.0 / 9.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Normal,
    Opening,
    DropHero,
    BuildFirst,
    PreDrop,
    Final,
}

#[derive(Clone, Debug)]
struct Slot {
    src0: f64,
    src1: f64,
    out0: f64,
    kind: SectionKind,
    energy: f64,
    role: Role,
    /// First shot of a section: the line may be crossed here.
    boundary: bool,
    /// First shot after an audio splice (highlight).
    splice: bool,
    /// Position within its build, 0..1 (shots tighten as it rises).
    build_pos: f64,
}

impl Slot {
    fn len(&self) -> f64 {
        self.src1 - self.src0
    }
}

/// Everything from the stored models: the usual entry point.
pub fn direct_show(show: &Show, venue: &Venue, analysis: Option<&Analysis>, opts: &Options) -> Edl {
    let stage = Stage::from_venue(venue);
    let duration = analysis.map(|a| a.duration).filter(|d| *d > 0.0).unwrap_or(show.meta.duration_ms / 1000.0);
    let field = LightField::new(show, venue, duration);
    let tl = match analysis {
        Some(a) => Timeline::from_analysis(a, &crate::music::title_of(show)),
        None => Timeline::from_show(show, &field),
    };
    let mut edl = direct(&tl, &field, &stage, opts);
    edl.venue.summary = stage.summary(venue);
    retitle(&mut edl);
    edl
}

/// Shot length in bars for a section, before the style's pace.
fn base_bars(kind: SectionKind) -> f64 {
    match kind {
        SectionKind::Break => 16.0,
        SectionKind::Chorus | SectionKind::Drop => 4.0,
        _ => 8.0,
    }
}

/// Cut points for one section (or the part of it inside a segment): (start, end, role).
fn plan_piece(tl: &Timeline, style: &Style, kind: SectionKind, a: f64, b: f64, energy: f64, next_is_drop: bool, whole_start: bool) -> Vec<(f64, f64, Role)> {
    let bar = tl.bar_len();
    let max_hold = style.max_hold(energy);
    // long takes: a power-of-two number of bars, inside the style's shortest and longest hold
    let mut l = base_bars(kind) * style.pace;
    while l * bar > max_hold && l > 1.0 {
        l /= 2.0;
    }
    while l * bar < style.min_shot && l < 32.0 && 2.0 * l * bar <= max_hold {
        l *= 2.0;
    }
    let g0 = tl.beat0 + ((a - tl.beat0) / bar - 1e-6).ceil() * bar;
    let mut cuts = vec![a];
    let mut t = g0;
    if g0 - a >= style.min_shot / 2.0 && g0 < b - 1e-3 {
        cuts.push(g0); // a long pickup before the first bar line is its own shot
    }
    loop {
        t += l * bar;
        if t >= b - 1e-3 {
            break;
        }
        cuts.push(t);
    }
    cuts.push(b);
    let n = cuts.len();
    if n > 2 && cuts[n - 1] - cuts[n - 2] < 0.5 * l * bar {
        cuts.remove(n - 2);
    }
    let n = cuts.len() - 1;
    (0..n)
        .map(|j| {
            let role = match kind {
                SectionKind::Drop if j == 0 && whole_start => Role::DropHero,
                SectionKind::Build if j == 0 && whole_start => Role::BuildFirst,
                SectionKind::Build if j == n - 1 && next_is_drop => Role::PreDrop,
                _ => Role::Normal,
            };
            (cuts[j], cuts[j + 1], role)
        })
        .collect()
}

fn plan_slots(tl: &Timeline, style: &Style, segs: &[Seg]) -> Vec<Slot> {
    let mut slots: Vec<Slot> = Vec::new();
    for (si, seg) in segs.iter().enumerate() {
        let mut first_in_seg = true;
        for (i, sec) in tl.sections.iter().enumerate() {
            let (a, b) = (sec.start.max(seg.src0), sec.end.min(seg.src1));
            if b - a < 1e-6 {
                continue;
            }
            let next_is_drop = tl.sections.get(i + 1).map(|n| n.kind == SectionKind::Drop).unwrap_or(false) && (sec.end - b).abs() < 1e-6;
            let whole_start = (a - sec.start).abs() < 1e-6;
            let pieces = plan_piece(tl, style, sec.kind, a, b, sec.energy as f64, next_is_drop, whole_start);
            for (j, (p0, p1, role)) in pieces.iter().enumerate() {
                let energy = (0.5 * sec.energy as f64 + 0.5 * tl.energy_between(*p0, *p1) as f64).clamp(0.0, 1.0);
                slots.push(Slot {
                    src0: *p0,
                    src1: *p1,
                    out0: seg.out0 + (p0 - seg.src0),
                    kind: sec.kind,
                    energy,
                    role: *role,
                    boundary: j == 0,
                    splice: first_in_seg && si > 0,
                    build_pos: if sec.kind == SectionKind::Build { ((p0 - sec.start) / (sec.end - sec.start)).clamp(0.0, 1.0) } else { 0.0 },
                });
                first_in_seg = false;
            }
        }
    }
    // no shot holds longer than its energy allows: split on a bar line
    let mut i = 0;
    while i < slots.len() {
        let s = slots[i].clone();
        let mid = tl.snap_bar((s.src0 + s.src1) / 2.0);
        if s.len() > style.max_hold(s.energy) * 1.05 && mid - s.src0 >= 3.0 && s.src1 - mid >= 3.0 {
            slots[i].src1 = mid;
            let mut second = s.clone();
            second.src0 = mid;
            second.out0 = s.out0 + (mid - s.src0);
            second.role = Role::Normal;
            second.boundary = false;
            second.splice = false;
            slots.insert(i + 1, second);
        } else {
            i += 1;
        }
    }
    // slivers (under 2 s) join a neighbour in the same segment
    let mut i = 0;
    while i < slots.len() && slots.len() > 1 {
        if slots[i].len() < 2.0 {
            if i > 0 && (slots[i - 1].out0 + slots[i - 1].len() - slots[i].out0).abs() < 1e-6 && !slots[i].splice {
                slots[i - 1].src1 = slots[i].src1;
                slots.remove(i);
                continue;
            } else if i + 1 < slots.len() && !slots[i + 1].splice {
                slots[i + 1].src0 = slots[i].src0;
                slots[i + 1].out0 = slots[i].out0;
                slots[i + 1].boundary = true;
                slots[i + 1].splice = slots[i].splice;
                slots.remove(i);
                continue;
            }
        }
        i += 1;
    }
    slots
}

fn grammar(kind: SectionKind, k: ShotKind) -> f64 {
    use SectionKind as S;
    use ShotKind::*;
    match kind {
        S::Intro => match k {
            WideEstablishing => 3.0,
            CraneRise => 2.5,
            DroneFlyover => 2.0,
            TopDown => 1.5,
            SideProfile | RackFocus | OrbitArc => 1.0,
            _ => 0.0,
        },
        S::Verse | S::Other => match k {
            OrbitArc | SideProfile | LowBeam => 2.0,
            RackFocus | BarTrack | FixturePush => 1.5,
            WideEstablishing | TopDown | CraneRise => 1.2,
            MacroLens | BeamRow => 1.0,
            _ => 0.0,
        },
        S::Chorus => match k {
            OrbitArc => 2.5,
            WideEstablishing | LowBeam | TopDown => 2.0,
            CraneRise | SideProfile | BarTrack => 1.5,
            DroneFlyover | BeamRow => 1.0,
            _ => 0.0,
        },
        S::Build => match k {
            DollyPush => 3.0,
            LowBeam | FixturePush | BeamRow => 2.0,
            RackFocus | BarTrack | MacroLens => 1.5,
            OrbitArc | SideProfile => 1.0,
            CraneRise => 0.8,
            _ => 0.0,
        },
        S::Drop => match k {
            OrbitArc | LowBeam => 2.5,
            TopDown | SideProfile | BarTrack => 2.0,
            CraneRise | DroneFlyover => 1.5,
            WideEstablishing | BeamRow => 1.0,
            _ => 0.0,
        },
        S::Break | S::Bridge => match k {
            OrbitArc => 2.5,
            CraneRise | TopDown | RackFocus | DroneFlyover | FixturePush => 2.0,
            MacroLens | WideEstablishing | SideProfile => 1.5,
            BeamRow => 1.0,
            _ => 0.0,
        },
        S::Outro => match k {
            WideEstablishing | CraneRise => 2.5,
            OrbitArc | TopDown => 2.0,
            DroneFlyover | SideProfile => 1.5,
            RackFocus => 1.0,
            _ => 0.0,
        },
    }
}

fn reason(k: ShotKind) -> &'static str {
    use ShotKind::*;
    match k {
        WideEstablishing => "the whole stage, wide",
        HeroWide => "the widest frame, low and dead centre, easing in",
        CraneRise => "crane rising from the floor to over the rig",
        DollyPush => "slow push-in down the centre line",
        OrbitArc => "slow arc around the rig, so the beams slide against each other",
        LowBeam => "floor-level track looking up through the beams",
        TopDown => "from the ceiling: the pattern of the rig and its light on the floor, slowly turning",
        RackFocus => "long lens down the row of lenses, focus pulled from the nearest to the farthest",
        MacroLens => "close on one lens",
        BeamRow => "low dolly along the front row, the cones receding one behind the other",
        FixturePush => "slow push across the floor into one fixture",
        BarTrack => "tracking along the back row as the light runs past",
        SideProfile => "from the side wall: the beams as a fan in profile",
        DroneFlyover => "descending from high at the back of the room towards the rig",
        PullBack => "pulling back and up to the wide",
    }
}

/// Timing keys on the beat grid, sampled from the ease's velocity: smooth, and locked to the music.
fn make_timing(tl: &Timeline, slot: &Slot, ease: Ease) -> Vec<TimingKey> {
    let (d, out0) = (slot.len(), slot.out0);
    let to_key = |t_src: f64, u: f64, rest: bool| TimingKey { t_ms: r3((out0 + (t_src - slot.src0)) * 1000.0), u: (u * 10000.0).round() / 10000.0, beat: r3(tl.beat_at(t_src)), rest };
    if ease == Ease::Hold {
        return vec![to_key(slot.src0, 0.0, true), to_key(slot.src1, 1.0, true)];
    }
    const N: usize = 480;
    let mut cum = vec![0.0f64; N + 1];
    for i in 0..N {
        cum[i + 1] = cum[i] + ease.velocity((i as f64 + 0.5) / N as f64);
    }
    let u_at = |t_src: f64| {
        let x = ((t_src - slot.src0) / d).clamp(0.0, 1.0) * N as f64;
        let i = (x.floor() as usize).min(N - 1);
        (cum[i] + (cum[i + 1] - cum[i]) * (x - i as f64)) / cum[N]
    };
    let beats = d / tl.beat_len();
    // a key per beat on short moves, per bar on long ones
    let step = if beats <= 16.5 { 1.0 } else { tl.bpb as f64 };
    let mut keys = vec![to_key(slot.src0, 0.0, ease.rest_at_start())];
    let mut b = (tl.beat_at(slot.src0) / step).ceil() * step;
    loop {
        let t = tl.beat0 + b * tl.beat_len();
        if t >= slot.src1 - 0.08 {
            break;
        }
        if t > slot.src0 + 0.08 {
            keys.push(to_key(t, u_at(t), false));
        }
        b += step;
    }
    keys.push(to_key(slot.src1, 1.0, ease.rest_at_end()));
    for i in 1..keys.len() {
        keys[i].u = keys[i].u.max(keys[i - 1].u);
    }
    keys
}

/// Shrink the move about its midpoint until the rig's speed limits hold.
fn fit_speed(shot: &mut Shot) {
    for _ in 0..4 {
        let (lin, ang) = shot.peak_speed();
        let lam = (shot.rig.kind.max_speed() * 0.93 / lin.max(1e-9)).min(MAX_PAN_DEG_S * 0.9 / ang.max(1e-9)).min(1.0);
        if lam >= 1.0 || shot.keys.len() < 2 {
            return;
        }
        let m = path_at(&shot.keys, shot.path, 0.5);
        for k in shot.keys.iter_mut() {
            k.pos = r3v(v::add(m.pos, v::mul(v::sub(k.pos, m.pos), lam)));
            k.look_at = r3v(v::add(m.look_at, v::mul(v::sub(k.look_at, m.look_at), lam)));
        }
    }
}

struct Ctx<'a> {
    tl: &'a Timeline,
    field: &'a LightField,
    stage: &'a Stage,
    style: &'a Style,
    aspect: f64,
    seed: u64,
}

impl<'a> Ctx<'a> {
    fn look(&self, haze: f64, exposure: f64) -> Look {
        let l = self.style.look;
        Look { haze: r3(l[0] * haze), exposure: r3(l[1] + exposure), wet_floor: l[2] }
    }

    fn make(&self, slot: &Slot, idx: usize, kind: ShotKind, side: f64, fixture: Option<usize>) -> Shot {
        let lit = self.field.mean_window(slot.src0, slot.src1);
        let mut rng = Rng::new(self.seed ^ (idx as u64).wrapping_mul(0x9E37_79B9) ^ hash_str(kind.name()));
        let mut cx = ShotCtx {
            stage: self.stage,
            dur: slot.len(),
            energy: slot.energy,
            motion: self.style.motion,
            side,
            lit: &lit,
            centroid_x: self.field.centroid_x(self.stage, &lit),
            fixture,
            rng: &mut rng,
        };
        let proto = shots::build(kind, &mut cx);
        let mut shot = Shot {
            id: idx as u32 + 1,
            name: kind.name().into(),
            size: kind.size().into(),
            out_start_ms: r3(slot.out0 * 1000.0),
            out_end_ms: r3((slot.out0 + slot.len()) * 1000.0),
            src_start_ms: r3(slot.src0 * 1000.0),
            src_end_ms: r3(slot.src1 * 1000.0),
            start_beat: r3(self.tl.beat_at(slot.src0)),
            end_beat: r3(self.tl.beat_at(slot.src1)),
            section: slot.kind.as_str().into(),
            energy: r3(slot.energy),
            rig: proto.rig,
            path: proto.path,
            keys: proto.keys,
            ease: proto.ease.name().into(),
            timing: make_timing(self.tl, slot, proto.ease),
            transition_in: Transition::cut(),
            transition_out: Transition::cut(),
            look: {
                // thicker air for the shots that live among the beams
                let haze = if matches!(kind, ShotKind::LowBeam | ShotKind::BeamRow) { 1.25 } else { 1.0 };
                let lift = exposure_lift(self.field.total_window(slot.src0, slot.src1) as f64);
                if haze != 1.0 || lift > 0.0 {
                    Some(self.look(haze, lift))
                } else {
                    None
                }
            },
            why: String::new(),
            score: Score::default(),
        };
        fit_speed(&mut shot);
        shot.score = score_shot(&shot, self.field, self.stage, self.aspect);
        shot
    }
}

/// Exposure lift (stops) for a dim passage of the show, from the rig's mean brightness over the
/// shot (0..1): nothing from 0.3 up, rising to +1.2 as the show gets dimmer, in steps of 0.05. A
/// blackout gets none: black stays black.
pub fn exposure_lift(level: f64) -> f64 {
    if level < 0.01 {
        return 0.0;
    }
    let lift = MAX_EXPOSURE_LIFT * (1.0 - level / 0.3).clamp(0.0, 1.0);
    (lift * 20.0).round() / 20.0
}

/// The most a dim shot is lifted, stops.
pub const MAX_EXPOSURE_LIFT: f64 = 1.2;

/// How large the subject reads: focal length over distance.
fn image_size(c: &Camera) -> f64 {
    c.focal_mm / v::len(v::sub(c.look_at, c.pos)).max(0.1)
}

/// The 30° rule: a cut must change the angle by 30° or the image size by 1.6×.
pub fn thirty_ok(a: &Camera, b: &Camera) -> bool {
    let (da, db) = (v::norm(v::sub(a.look_at, a.pos)), v::norm(v::sub(b.look_at, b.pos)));
    let angle = v::dot(da, db).clamp(-1.0, 1.0).acos().to_degrees();
    let ratio = image_size(a) / image_size(b);
    angle >= 30.0 || ratio >= 1.6 || ratio <= 1.0 / 1.6
}

fn kind_of(shot: &Shot) -> ShotKind {
    ShotKind::ALL.into_iter().find(|k| k.name() == shot.name).unwrap_or(ShotKind::WideEstablishing)
}

/// Which side of the 180° line a shot is on: Some(true) audience, Some(false) behind the rig,
/// None for shots without screen direction.
pub fn line_side(shot: &Shot, line_z: f64) -> Option<bool> {
    if kind_of(shot).neutral() {
        None
    } else {
        Some(shot.keys[0].pos[2] > line_z)
    }
}

/// Direct a film. See the module doc for how.
pub fn direct(tl: &Timeline, field: &LightField, stage: &Stage, opts: &Options) -> Edl {
    let style = Style::preset(&opts.style);
    let seed = opts.seed ^ hash_str(&tl.track_id) ^ hash_str(style.id);
    let mut notes: Vec<String> = vec![format!("structure from {}", tl.source)];
    let segs: Vec<Seg> = match opts.cut {
        Cut::Full => vec![Seg { src0: 0.0, src1: tl.duration, out0: 0.0, why: "the whole track".into() }],
        Cut::Highlight { seconds } => {
            let s = highlight::pick(tl, field, seconds);
            if s.is_empty() {
                vec![Seg { src0: 0.0, src1: tl.duration.min(seconds), out0: 0.0, why: "track shorter than a highlight".into() }]
            } else {
                s
            }
        }
    };
    let program_s: f64 = segs.iter().map(|s| s.src1 - s.src0).sum();
    let highlight = matches!(opts.cut, Cut::Highlight { .. });
    let mut slots = plan_slots(tl, &style, &segs);
    let n = slots.len();
    if n > 0 {
        if !highlight && slots[0].role == Role::Normal {
            slots[0].role = Role::Opening;
        }
        if n > 1 && slots[n - 1].len() >= 2.0 && slots[n - 1].role == Role::Normal {
            slots[n - 1].role = Role::Final;
        }
    }
    let cx = Ctx { tl, field, stage, style: &style, aspect: opts.aspect, seed };
    let mut out: Vec<Shot> = Vec::with_capacity(n);
    let mut recent: Vec<ShotKind> = Vec::new();
    let mut side: Option<bool> = None; // side of the line of the last shot that has one
    let mut prev_neutral = true;
    let mut relaxed = (0usize, 0usize);
    for (i, slot) in slots.iter().enumerate() {
        let mut rng = Rng::new(seed ^ (i as u64 + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93));
        let forced: Option<Shot> = match slot.role {
            Role::DropHero => Some(cx.make(slot, i, ShotKind::HeroWide, 1.0, None)),
            Role::Final => Some(cx.make(slot, i, ShotKind::PullBack, 1.0, None)),
            _ => None,
        };
        let shot = match forced {
            Some(s) => s,
            None => {
                struct Cand {
                    shot: Shot,
                    kind: ShotKind,
                    w: f64,
                    frame: bool,
                    thirty: bool,
                    line: bool,
                }
                let prev_end = out.last().map(|p: &Shot| p.camera_at(p.out_end_ms));
                let mut cands: Vec<Cand> = Vec::new();
                for kind in ShotKind::ALL {
                    let mut w = grammar(slot.kind, kind) * style.taste(kind);
                    match slot.role {
                        Role::BuildFirst if kind == ShotKind::DollyPush => w *= 4.0,
                        Role::PreDrop => w *= if matches!(kind.size(), "close" | "macro") { 3.0 } else { 0.1 },
                        Role::Opening if matches!(kind.size(), "close" | "macro") => w = 0.0,
                        _ => {}
                    }
                    if kind == ShotKind::BarTrack {
                        // a chase or a strobe running along the row is what this shot is for
                        w *= 0.4 + (field.activity_window(slot.src0, slot.src1) as f64 * 12.0).min(2.0);
                    }
                    if slot.kind == SectionKind::Build {
                        // tighter as the build rises
                        let tight = match kind.size() {
                            "wide" => 0.3,
                            "medium" => 1.0,
                            "close" => 1.8,
                            _ => 2.0,
                        };
                        w *= 1.0 + (tight - 1.0) * slot.build_pos;
                    }
                    if w <= 0.0 {
                        continue;
                    }
                    // even out the vocabulary: a shot used less than the others so far is favoured, and
                    // none may take more than a quarter of the film
                    let used = recent.iter().filter(|k| **k == kind).count() as f64;
                    let mean = recent.len() as f64 / 13.0;
                    w *= ((1.0 + mean) / (1.0 + used)).powf(1.5);
                    if used + 1.0 > (0.25 * n as f64).max(2.0) {
                        w *= 0.02;
                    }
                    w *= match recent.iter().rev().position(|k| *k == kind) {
                        Some(0) => 0.05,
                        Some(1) => 0.25,
                        Some(2) => 0.45,
                        Some(3..=4) => 0.7,
                        Some(5..=7) => 0.85,
                        _ => 1.0,
                    };
                    for sd in [1.0, -1.0] {
                        let shot = cx.make(slot, i, kind, sd, None);
                        let start = shot.camera_at(shot.out_start_ms);
                        let thirty = prev_end.as_ref().map(|p| thirty_ok(p, &start)).unwrap_or(true);
                        let ls = line_side(&shot, stage.line_z);
                        let line = match (side, ls) {
                            (Some(a), Some(b)) => a == b || slot.boundary || slot.splice || prev_neutral,
                            _ => true,
                        };
                        let frame = shot.score.lit_seen >= 0.6;
                        cands.push(Cand { shot, kind, w: w * rng.range(0.85, 1.15), frame, thirty, line });
                    }
                }
                let top = cands.iter().map(|c| c.shot.score.interest).fold(1e-6, f64::max);
                for c in cands.iter_mut() {
                    c.w *= 0.7 + c.shot.score.interest / top;
                }
                let tiers: [&dyn Fn(&Cand) -> bool; 4] = [&|c: &Cand| c.frame && c.thirty && c.line, &|c: &Cand| c.frame && c.line, &|c: &Cand| c.frame, &|_: &Cand| true];
                let mut chosen: Option<usize> = None;
                for (t, ok) in tiers.iter().enumerate() {
                    let best = (0..cands.len()).filter(|&j| ok(&cands[j])).max_by(|a, b| cands[*a].w.total_cmp(&cands[*b].w).then(b.cmp(a)));
                    if let Some(b) = best {
                        if t == 1 {
                            relaxed.0 += 1;
                        } else if t >= 2 {
                            relaxed.1 += 1;
                        }
                        chosen = Some(b);
                        break;
                    }
                }
                match chosen {
                    Some(j) => {
                        let c = cands.swap_remove(j);
                        let _ = c.kind;
                        c.shot
                    }
                    // a section kind with an empty grammar row cannot happen; stay safe anyway
                    None => cx.make(slot, i, ShotKind::WideEstablishing, 1.0, None),
                }
            }
        };
        let kind = kind_of(&shot);
        recent.push(kind);
        prev_neutral = kind.neutral();
        if let Some(s) = line_side(&shot, stage.line_z) {
            side = Some(s);
        }
        out.push(shot);
    }
    if relaxed.0 > 0 {
        notes.push(format!("30° rule relaxed on {} cut(s): no other framing held the light", relaxed.0));
    }
    if relaxed.1 > 0 {
        notes.push(format!("180° line crossed on {} cut(s) without a neutral shot", relaxed.1));
    }

    // transitions
    let beat_ms = tl.beat_len() * 1000.0;
    let bar_ms = tl.bar_len() * 1000.0;
    for i in 0..out.len() {
        let slot = &slots[i];
        let tr = if i == 0 {
            Transition { kind: TransitionKind::FadeIn, duration_ms: r3(bar_ms.min(1000.0).min(out[0].duration_ms())) }
        } else {
            let shortest = out[i].duration_ms().min(out[i - 1].duration_ms());
            let calm = matches!(slot.kind, SectionKind::Break | SectionKind::Bridge | SectionKind::Outro);
            let quiet = slot.energy < 0.45 && slots[i - 1].energy < 0.45;
            if slot.role == Role::DropHero {
                Transition::cut() // the drop is a hard cut on the downbeat, always
            } else if slot.splice {
                Transition { kind: TransitionKind::DipBlack, duration_ms: r3(beat_ms.min(400.0).min(shortest / 2.0)) }
            } else if (style.dissolves || quiet || (slot.boundary && calm)) && shortest >= 3000.0 {
                Transition { kind: TransitionKind::Dissolve, duration_ms: r3(bar_ms.min(1500.0).min(shortest / 2.0)) }
            } else {
                Transition::cut()
            }
        };
        out[i].transition_in = tr.clone();
        if i > 0 {
            out[i - 1].transition_out = tr;
        }
    }
    if let Some(l) = out.last_mut() {
        l.transition_out = Transition { kind: TransitionKind::FadeOut, duration_ms: r3((2.0 * bar_ms).min(3000.0).min(l.duration_ms())) };
    }

    // why
    let nf = stage.fixtures.len();
    for i in 0..out.len() {
        let slot = &slots[i];
        let kind = kind_of(&out[i]);
        let bar_no = ((slot.src0 - tl.beat0) / tl.bar_len()).round() as i64 + 1;
        let bars = slot.len() / tl.bar_len();
        let length = if bars >= 0.99 { format!("{} bar{}", bars.round(), if bars.round() == 1.0 { "" } else { "s" }) } else { format!("{} beat{}", (slot.len() / tl.beat_len()).round(), if (slot.len() / tl.beat_len()).round() == 1.0 { "" } else { "s" }) };
        let prev_size = if i > 0 { out[i - 1].size.clone() } else { String::new() };
        let fixture = out[i].rig.fixture.map(|f| format!(" (fixture {f})")).unwrap_or_default();
        let mut why = match slot.role {
            Role::Opening => format!("Opening, {length}: {}. Slow, so the room reads before anything moves.", reason(kind)),
            Role::DropHero => format!("Drop on the downbeat of bar {bar_no} ({}), {length}: hard cut from the {} shot to {}.", clock(slot.src0), if prev_size.is_empty() { "previous" } else { &prev_size }, reason(kind)),
            Role::PreDrop => format!("Last shot before the drop, {length}: {}{fixture}. Tight, so the cut to the widest frame lands hardest.", reason(kind)),
            Role::BuildFirst => format!("The build starts, {length}: {}.", reason(kind)),
            Role::Final => format!("Last {length}: {}, and fade out.", reason(kind)),
            Role::Normal => format!("{} (energy {:.2}), {length} from bar {bar_no}: {}{fixture}.", title_case(slot.kind.as_str()), slot.energy, reason(kind)),
        };
        let lit = field.mean_window(slot.src0, slot.src1);
        let on = lit.iter().filter(|x| **x > 0.05).count();
        let act = field.activity_window(slot.src0, slot.src1);
        if on == 0 {
            why.push_str(" The rig is dark here.");
        } else {
            why.push_str(&format!(" {on} of {nf} fixtures lit{}; {:.0}% of the light in frame.", if act > 0.12 { ", strobing" } else if act > 0.03 { ", moving" } else { "" }, out[i].score.coverage * 100.0));
        }
        if i > 0 {
            let (c0, c1) = (field.rgb_at(slot.src0 - 0.15), field.rgb_at(slot.src0 + 0.15));
            let dist = ((c0[0] - c1[0]).powi(2) + (c0[1] - c1[1]).powi(2) + (c0[2] - c1[2]).powi(2)).sqrt();
            if dist > 0.45 && c0.iter().sum::<f32>() > 0.1 && c1.iter().sum::<f32>() > 0.1 {
                why.push_str(" The cut lands on a colour change.");
            }
        }
        out[i].why = why;
    }

    let overlays = if opts.overlays { make_overlays(tl, stage, &out, &slots, program_s, highlight) } else { vec![] };
    let n_seg = segs.len();
    let audio = segs
        .iter()
        .enumerate()
        .map(|(i, s)| AudioSegment {
            out_start_ms: r3(s.out0 * 1000.0),
            src_start_ms: r3(s.src0 * 1000.0),
            src_end_ms: r3(s.src1 * 1000.0),
            fade_in_ms: if i == 0 && s.src0 > 0.01 { r3(beat_ms / 2.0) } else if i > 0 { 20.0 } else { 0.0 },
            fade_out_ms: if i + 1 == n_seg && s.src1 < tl.duration - 0.01 { r3((2.0 * bar_ms).min(3000.0)) } else if i + 1 < n_seg { 20.0 } else { 0.0 },
            why: s.why.clone(),
        })
        .collect();

    Edl {
        edl_version: EDL_VERSION,
        generator: Generator { name: GENERATOR.into(), version: GENERATOR_VERSION.into(), style: style.id.into(), seed: opts.seed, cut: if highlight { "highlight".into() } else { "full".into() } },
        track: TrackInfo {
            track_id: tl.track_id.clone(),
            title: tl.title.clone(),
            duration_ms: r3(tl.duration * 1000.0),
            bpm: tl.bpm,
            beat_offset_ms: r3(tl.beat0 * 1000.0),
            beats_per_bar: tl.bpb,
            structure_from: tl.source.into(),
        },
        venue: VenueInfo {
            name: stage.name.clone(),
            fixtures: stage.fixtures.len(),
            summary: format!("{} fixtures", stage.fixtures.len()),
            subject: r3v([stage.center[0], 1.9, stage.center[2]]),
            line_z: r3(stage.line_z),
            camera_bounds: stage.camera_bounds(),
        },
        look: Look { haze: style.look[0], exposure: style.look[1], wet_floor: style.look[2] },
        program: Program { duration_ms: r3(program_s * 1000.0), aspect: opts.aspect, audio },
        shots: out,
        overlays,
        notes,
    }
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Put the venue's real fixture summary into the overlays (after `direct_show` knows it).
fn retitle(edl: &mut Edl) {
    let generic = format!("{} fixtures", edl.venue.fixtures);
    let summary = edl.venue.summary.clone();
    for o in edl.overlays.iter_mut() {
        o.text = o.text.replace(&generic, &summary);
        o.subtext = o.subtext.replace(&generic, &summary);
    }
}

fn make_overlays(tl: &Timeline, stage: &Stage, shots: &[Shot], slots: &[Slot], program_s: f64, highlight: bool) -> Vec<Overlay> {
    let p = program_s * 1000.0;
    let summary = format!("{} fixtures", stage.fixtures.len());
    let mut v = Vec::new();
    let title_end = if highlight { 2800.0 } else { shots[0].out_end_ms.clamp(3500.0, 5500.0) }.min(p * 0.4);
    v.push(Overlay { kind: "title".into(), start_ms: 300f64.min(p * 0.05), end_ms: r3(title_end), text: tl.title.clone(), subtext: format!("Light show · {}", stage.name), position: "center".into(), fade_ms: 400.0 });
    // lower thirds start on a cut, in a calm-ish shot, never on a drop's first frame or in a stutter
    let place = |from: f64| -> Option<f64> {
        shots
            .iter()
            .zip(slots)
            .find(|(s, sl)| s.out_start_ms >= from * p && s.out_start_ms >= title_end + 500.0 && s.out_start_ms + 4500.0 <= p - 4500.0 && matches!(sl.role, Role::Normal | Role::BuildFirst | Role::Opening) && s.duration_ms() >= 1500.0)
            .map(|(s, _)| s.out_start_ms + 300.0)
    };
    let lower = |t: f64, text: String, sub: String| Overlay { kind: "lower_third".into(), start_ms: r3(t), end_ms: r3(t + 4000.0), text, subtext: sub, position: "lower_left".into(), fade_ms: 300.0 };
    if highlight {
        if let Some(t) = place(0.3) {
            v.push(lower(t, summary.clone(), format!("{} rig", stage.name)));
        }
    } else {
        let first = place(0.18);
        if let Some(t) = first {
            v.push(lower(t, summary.clone(), format!("{} rig", stage.name)));
        }
        if let Some(t) = place(0.55).filter(|t| first.map(|f| *t > f + 8000.0).unwrap_or(true)) {
            v.push(lower(t, "Auto-generated by Summit".into(), format!("Cut to the music · {:.0} BPM · {} shots", tl.bpm, shots.len())));
        }
    }
    let end_len = 4000f64.min(p * 0.25);
    v.push(Overlay { kind: "end_card".into(), start_ms: r3(p - end_len), end_ms: r3(p), text: "Summit Lighting".into(), subtext: format!("{summary} · auto-generated by Summit"), position: "center".into(), fade_ms: 600.0 });
    v
}
