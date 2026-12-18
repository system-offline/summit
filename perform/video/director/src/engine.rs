//! The director: music + light + venue → EDL.
//!
//! 1. Cut points: every section is tiled with shots whose length follows its kind and energy; all
//!    cuts sit on bar lines (inside a build's last bars, on beats). Builds are laid out backwards
//!    from the drop so the cutting accelerates into it.
//! 2. For each slot, every shot in the vocabulary is built (both mirror images), framed on the
//!    light that is on during the slot, and scored: grammar weight for the section × the style's
//!    taste × light in frame × novelty. Candidates that would jump-cut (30° rule), cross the line
//!    (180° rule) or look at darkness are out.
//! 3. Transitions, speed ramps and overlays follow from the roles (drop → flash, break → dissolve).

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
pub const GENERATOR_VERSION: &str = "1.0";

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
    /// Title card, lower thirds, end card.
    pub overlays: bool,
    /// Width / height.
    pub aspect: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options { style: "festival".into(), seed: 1, cut: Cut::Full, overlays: true, aspect: 16.0 / 9.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Normal,
    Opening,
    DropHero,
    BuildFirst,
    /// i of n in a run of quick match cuts at the top of a build.
    Stutter(usize, usize),
    PreDrop,
    Final,
    Teaser,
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

fn base_seconds(kind: SectionKind) -> f64 {
    match kind {
        SectionKind::Intro | SectionKind::Outro => 10.0,
        SectionKind::Verse | SectionKind::Other => 7.0,
        SectionKind::Chorus => 5.0,
        SectionKind::Drop => 3.6,
        SectionKind::Break => 12.0,
        SectionKind::Bridge => 9.0,
        SectionKind::Build => 6.0,
    }
}

/// Cut points for one section (or the part of it inside a segment): (start, end, role).
fn plan_piece(tl: &Timeline, style: &Style, kind: SectionKind, a: f64, b: f64, energy: f64, next_is_drop: bool, whole_start: bool) -> Vec<(f64, f64, Role)> {
    let (bar, beat) = (tl.bar_len(), tl.beat_len());
    let max_hold = style.max_hold(energy);
    let on_bar = |t: f64| tl.off_bar_beats(t) < 0.02;
    let mut cuts: Vec<f64> = Vec::new();

    if kind == SectionKind::Build && style.accelerate && next_is_drop && on_bar(b) {
        // backwards from the drop: beats, half bars, bars, two bars, then long
        let mut pat: Vec<f64> = Vec::new();
        if style.beat_cuts && beat >= 0.38 {
            pat.extend([1.0, 1.0, 1.0, 1.0]);
        } else if 2.0 * beat >= 0.6 {
            pat.extend([2.0, 2.0]);
        }
        pat.extend([4.0, 4.0, 8.0, 8.0]);
        let long = [16.0, 8.0, 4.0].into_iter().find(|n| n * beat <= max_hold).unwrap_or(4.0);
        cuts.push(b);
        let (mut t, mut i, mut last_len) = (b, 0, 0.0);
        loop {
            let len = pat.get(i).copied().unwrap_or(long) * beat;
            if t - len < a + 0.6 * len.min(bar) {
                break;
            }
            t -= len;
            cuts.push(t);
            last_len = len;
            i += 1;
        }
        if t - a > 1e-6 {
            // what is left opens the build; if it is shorter than the shot after it, the two are one
            // long opening shot (a build never starts with a short shot)
            let rem = t - a;
            if cuts.len() >= 2 && last_len > 2.0 * beat + 1e-6 && rem < last_len && rem + last_len <= max_hold * 1.05 {
                cuts.pop();
            }
            cuts.push(a);
        }
        cuts.reverse();
        let n = cuts.len() - 1;
        let stutters = (0..n).rev().take_while(|&j| cuts[j + 1] - cuts[j] <= 2.0 * beat + 1e-6).count();
        return (0..n)
            .map(|j| {
                let role = if j >= n - stutters {
                    Role::Stutter(j - (n - stutters), stutters)
                } else if j == n - 1 {
                    Role::PreDrop
                } else if j == 0 && whole_start {
                    Role::BuildFirst
                } else {
                    Role::Normal
                };
                (cuts[j], cuts[j + 1], role)
            })
            .collect();
    }

    // regular tiling: a power-of-two number of bars nearest the target length
    let target = base_seconds(kind) * (1.3 - 0.6 * energy) * style.pace;
    let min_l = if 2.0 * beat >= 1.0 { 0.5 } else { 1.0 };
    let mut l = 2f64.powf((target / bar).log2().round()).clamp(min_l, 16.0);
    while l * bar > max_hold && l > min_l {
        l /= 2.0;
    }
    let g0 = tl.beat0 + ((a - tl.beat0) / bar - 1e-6).ceil() * bar;
    cuts.push(a);
    let mut t = g0;
    if g0 - a >= 1.0 && g0 < b - 1e-3 {
        cuts.push(g0); // pickup before the first bar line
    }
    let is_drop = kind == SectionKind::Drop && whole_start;
    let mut j = 0usize;
    loop {
        let mut len = l;
        if is_drop && j == 0 {
            while len * bar < 2.2 {
                len *= 2.0; // the hero frame gets time to land
            }
        } else if is_drop && energy > 0.85 && style.pace <= 1.0 && l / 2.0 >= min_l && l / 2.0 * bar >= 0.9 && j % 3 != 0 {
            len = l / 2.0; // long, short, short
        }
        t += len * bar;
        if t >= b - 1e-3 {
            break;
        }
        cuts.push(t);
        j += 1;
    }
    cuts.push(b);
    let n = cuts.len();
    if n > 2 && cuts[n - 1] - cuts[n - 2] < 0.5 * l * bar {
        cuts.remove(n - 2);
    }
    (0..cuts.len() - 1).map(|j| (cuts[j], cuts[j + 1], if j == 0 && is_drop { Role::DropHero } else { Role::Normal })).collect()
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
        if s.len() > style.max_hold(s.energy) * 1.05 && mid - s.src0 >= 1.5 && s.src1 - mid >= 1.5 {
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
    // slivers (under 0.35 s) join a neighbour in the same segment
    let mut i = 0;
    while i < slots.len() && slots.len() > 1 {
        if slots[i].len() < 0.35 {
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
            Silhouette | SideProfile | RackFocus => 1.0,
            MacroLens => 0.8,
            OrbitArc => 0.8,
            _ => 0.0,
        },
        S::Verse | S::Other => match k {
            OrbitArc | SideProfile | LowBeam => 2.0,
            RackFocus | CrowdPov => 1.5,
            MacroLens => 1.2,
            WideEstablishing | TopDown | Silhouette | BeamRide | CraneRise => 1.0,
            DollyPush => 0.5,
            _ => 0.0,
        },
        S::Chorus => match k {
            OrbitArc => 2.5,
            WideEstablishing | LowBeam | CrowdPov => 2.0,
            CraneRise | SideProfile => 1.5,
            TopDown => 1.2,
            DutchDrop | BeamRide | DroneFlyover => 1.0,
            _ => 0.0,
        },
        S::Build => match k {
            DollyPush => 3.0,
            LowBeam | MacroLens | BeamRide => 2.0,
            RackFocus | CrowdPov => 1.5,
            OrbitArc | SideProfile => 1.0,
            CraneRise => 0.8,
            _ => 0.0,
        },
        S::Drop => match k {
            OrbitArc | LowBeam => 2.5,
            DutchDrop | CrowdPov | TopDown => 2.0,
            CraneRise | SideProfile | DroneFlyover => 1.5,
            BeamRide | WideEstablishing => 1.0,
            MacroLens => 0.7,
            _ => 0.0,
        },
        S::Break | S::Bridge => match k {
            OrbitArc | Silhouette => 2.5,
            CraneRise | TopDown | RackFocus | DroneFlyover => 2.0,
            MacroLens | WideEstablishing => 1.5,
            SideProfile | BeamRide => 1.0,
            _ => 0.0,
        },
        S::Outro => match k {
            WideEstablishing | CraneRise => 2.5,
            OrbitArc | TopDown => 2.0,
            DroneFlyover | SideProfile | Silhouette => 1.5,
            RackFocus => 1.0,
            _ => 0.0,
        },
    }
}

fn reason(k: ShotKind) -> &'static str {
    use ShotKind::*;
    match k {
        WideEstablishing => "the whole rig, wide, so the room reads",
        HeroWide => "the widest frame, dead centre, pushing in",
        CraneRise => "crane rising from floor level to over the rig",
        DollyPush => "push-in down the centre line, accelerating",
        OrbitArc => "arc around the rig so the beams sweep against each other",
        LowBeam => "floor-level track looking up the beams through the haze",
        TopDown => "plan view from the ceiling, slowly rotating",
        DutchDrop => "tilted wide, handheld, punching in",
        RackFocus => "long lens down the row of lenses, focus pulled from the nearest to the farthest",
        Silhouette => "from behind the booth: the desk in silhouette against the light",
        CrowdPov => "from the dance floor at head height, hands in the foreground",
        MacroLens => "macro on one lens",
        BeamRide => "riding up one beam, looking along it",
        Hyperlapse => "locked-off wide, the show at many times speed",
        SideProfile => "from the side wall: the beams as a fan in profile",
        DroneFlyover => "drone descending over the floor towards the rig",
        PullBack => "pulling back and up to the wide",
    }
}

/// Timing keys on the beat grid, sampled from the ease's velocity with a surge on every beat.
fn make_timing(tl: &Timeline, slot: &Slot, ease: Ease, pulse: f64) -> Vec<TimingKey> {
    let (d, out0) = (slot.len(), slot.out0);
    let to_key = |t_src: f64, u: f64, rest: bool| TimingKey { t_ms: r3((out0 + (t_src - slot.src0)) * 1000.0), u: (u * 10000.0).round() / 10000.0, beat: r3(tl.beat_at(t_src)), rest };
    if ease == Ease::Hold {
        return vec![to_key(slot.src0, 0.0, true), to_key(slot.src1, 1.0, true)];
    }
    const N: usize = 480;
    let norm = 4.0 / (1.0 - (-4.0f64).exp());
    let mut cum = vec![0.0f64; N + 1];
    for i in 0..N {
        let x = (i as f64 + 0.5) / N as f64;
        let phase = tl.beat_at(slot.src0 + x * d).rem_euclid(1.0);
        let g = 1.0 + pulse * ((-4.0 * phase).exp() * norm - 1.0);
        cum[i + 1] = cum[i] + ease.velocity(x) * g.max(0.05);
    }
    let u_at = |t_src: f64| {
        let x = ((t_src - slot.src0) / d).clamp(0.0, 1.0) * N as f64;
        let i = (x.floor() as usize).min(N - 1);
        (cum[i] + (cum[i + 1] - cum[i]) * (x - i as f64)) / cum[N]
    };
    let beats = d / tl.beat_len();
    let step = if beats <= 16.0 { 0.5 } else { 1.0 };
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
        Look { haze: r3(l[0] * haze), exposure: r3(l[1] + exposure), crowd: l[2], wet_floor: l[3] }
    }

    fn make(&self, slot: &Slot, idx: usize, kind: ShotKind, side: f64, fixture: Option<usize>) -> Shot {
        let lit = self.field.mean_window(slot.src0, slot.src1);
        let mut rng = Rng::new(self.seed ^ (idx as u64).wrapping_mul(0x9E37_79B9) ^ hash_str(kind.name()));
        let mut cx = ShotCtx {
            stage: self.stage,
            dur: slot.len(),
            energy: slot.energy,
            motion: self.style.motion,
            shake: self.style.shake,
            side,
            lit: &lit,
            centroid_x: self.field.centroid_x(self.stage, &lit),
            fixture,
            rng: &mut rng,
        };
        let proto = shots::build(kind, &mut cx);
        // moves surge on the beat, more when it is loud; lenses and locked-off frames stay smooth
        let pulse = if matches!(kind, ShotKind::MacroLens | ShotKind::RackFocus | ShotKind::TopDown | ShotKind::Hyperlapse) { 0.0 } else { self.style.beat_pulse * slot.energy };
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
            timing: make_timing(self.tl, slot, proto.ease, pulse),
            show_time: vec![],
            transition_in: Transition::cut(),
            transition_out: Transition::cut(),
            look: match kind {
                // thicker air for the beam shots; the silhouette exposes for the light, not the desk
                ShotKind::LowBeam | ShotKind::BeamRide => Some(self.look(1.25, 0.0)),
                ShotKind::Silhouette => Some(self.look(1.1, -0.4)),
                _ => None,
            },
            why: String::new(),
            score: Score::default(),
        };
        fit_speed(&mut shot);
        shot.score = score_shot(&shot, self.field, self.stage, self.aspect);
        shot
    }
}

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
        if highlight && style.hang && program_s >= 45.0 && slots[0].len() >= 1.5 && slots[0].src0 > 5.0 && matches!(slots[0].role, Role::Normal | Role::BuildFirst) {
            slots[0].role = Role::Teaser;
        }
        if n > 1 && slots[n - 1].len() >= 2.0 && slots[n - 1].role == Role::Normal {
            slots[n - 1].role = Role::Final;
        }
    }
    let cx = Ctx { tl, field, stage, style: &style, aspect: opts.aspect, seed };
    let lens_fixtures: Vec<usize> = {
        let mut v: Vec<usize> = (0..stage.fixtures.len()).filter(|&i| stage.fixtures[i].kind != "bar").collect();
        if v.is_empty() {
            v = (0..stage.fixtures.len()).collect();
        }
        v.sort_by(|a, b| stage.fixtures[*a].pos[0].total_cmp(&stage.fixtures[*b].pos[0]).then(a.cmp(b)));
        v
    };

    let mut out: Vec<Shot> = Vec::with_capacity(n);
    let mut recent: Vec<ShotKind> = Vec::new();
    let mut side: Option<bool> = None; // side of the line of the last shot that has one
    let mut prev_neutral = true;
    let mut drops_seen = 0usize;
    let mut relaxed = (0usize, 0usize);
    for (i, slot) in slots.iter().enumerate() {
        let mut rng = Rng::new(seed ^ (i as u64 + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93));
        let forced: Option<Shot> = match slot.role {
            Role::DropHero => {
                drops_seen += 1;
                let k = if style.id == "hype" && drops_seen % 2 == 0 { ShotKind::DutchDrop } else { ShotKind::HeroWide };
                Some(cx.make(slot, i, k, if rng.f() < 0.5 { 1.0 } else { -1.0 }, None))
            }
            Role::Final => Some(cx.make(slot, i, ShotKind::PullBack, 1.0, None)),
            Role::Teaser => Some(cx.make(slot, i, ShotKind::Hyperlapse, 1.0, None)),
            Role::Stutter(j, m) => {
                // a run across the lenses, outside in order, same framing every time
                let first = i - j;
                let (a, b) = (slots[first].src0, slots[first + m - 1].src1);
                let lit = field.mean_window(a, b);
                let mut pool: Vec<usize> = lens_fixtures.iter().copied().filter(|f| lit[*f] > 0.05).collect();
                if pool.len() < m.min(2) {
                    pool = lens_fixtures.clone();
                }
                let rev = Rng::new(seed ^ first as u64).f() < 0.5;
                let pos = if m > 1 { j as f64 / (m - 1) as f64 } else { 0.5 };
                let pick = ((if rev { 1.0 - pos } else { pos }) * (pool.len() - 1) as f64).round() as usize;
                Some(cx.make(slot, i, ShotKind::MacroLens, if rev { -1.0 } else { 1.0 }, Some(pool[pick])))
            }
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
                    c.w *= 0.35 + c.shot.score.interest / top;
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
            if slot.role == Role::DropHero {
                if style.flash {
                    Transition { kind: TransitionKind::FlashWhite, duration_ms: r3(beat_ms.min(400.0)) }
                } else {
                    Transition::cut()
                }
            } else if matches!(slot.role, Role::Stutter(j, _) if j > 0) {
                Transition { kind: TransitionKind::MatchCut, duration_ms: 0.0 }
            } else if slot.splice {
                if style.whips {
                    Transition { kind: TransitionKind::Whip, duration_ms: r3(250f64.min(shortest / 2.0)) }
                } else {
                    Transition { kind: TransitionKind::DipBlack, duration_ms: r3(beat_ms.min(400.0).min(shortest / 2.0)) }
                }
            } else if slot.boundary && calm && shortest >= 3000.0 {
                Transition { kind: TransitionKind::Dissolve, duration_ms: r3(bar_ms.min(1500.0).min(shortest / 2.0)) }
            } else if style.dissolves && shortest >= 4000.0 {
                Transition { kind: TransitionKind::Dissolve, duration_ms: 800.0 }
            } else if style.whips && slot.boundary && slot.kind == SectionKind::Chorus && shortest >= 1000.0 {
                Transition { kind: TransitionKind::Whip, duration_ms: 250.0 }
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

    // speed ramps
    for i in 0..out.len() {
        let slot = &slots[i];
        let next_hero = slots.get(i + 1).map(|s| s.role == Role::DropHero && !s.splice).unwrap_or(false);
        if style.hang && next_hero && slot.len() >= tl.beat_len() - 1e-6 {
            // the hang: the show slows through the last beat and snaps back in time for the downbeat
            let s = &mut out[i];
            let mut keys = Vec::new();
            if s.duration_ms() > beat_ms + 1.0 {
                keys.push(WarpKey { t_ms: s.out_start_ms, show_ms: s.src_start_ms });
            }
            keys.push(WarpKey { t_ms: r3(s.out_end_ms - beat_ms), show_ms: r3(s.src_end_ms - beat_ms) });
            keys.push(WarpKey { t_ms: r3(s.out_end_ms - 0.2 * beat_ms), show_ms: r3(s.src_end_ms - 0.72 * beat_ms) });
            keys.push(WarpKey { t_ms: s.out_end_ms, show_ms: s.src_end_ms });
            s.show_time = keys;
        }
        if slot.role == Role::Teaser {
            let s = &mut out[i];
            let lead = (slot.src0 - 0.5).min(40.0);
            s.show_time = vec![WarpKey { t_ms: s.out_start_ms, show_ms: r3(s.src_start_ms - lead * 1000.0) }, WarpKey { t_ms: s.out_end_ms, show_ms: s.src_end_ms }];
        }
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
            Role::DropHero => format!(
                "Drop on the downbeat of bar {bar_no} ({}): hard cut from the {} shot to {}{}.",
                clock(slot.src0),
                if prev_size.is_empty() { "previous" } else { &prev_size },
                reason(kind),
                if out[i].transition_in.kind == TransitionKind::FlashWhite { ", with a white flash" } else { "" }
            ),
            Role::Stutter(j, m) => format!("Top of the build: cut {} of {m}, {length} each, the same macro framing stepping across the lenses{fixture}. The cutting doubles into the drop.", j + 1),
            Role::PreDrop => format!("Last shot before the drop, {length}: {}{fixture}. Tight, so the cut to the widest frame lands hardest.", reason(kind)),
            Role::BuildFirst => format!("The build starts, {length}: {}.", reason(kind)),
            Role::Final => format!("Last {length}: {}, and fade out.", reason(kind)),
            Role::Teaser => "Teaser: the show leading up to this moment at many times speed, landing in sync with the music.".to_string(),
            Role::Normal => format!("{} (energy {:.2}), {length} from bar {bar_no}: {}{fixture}.", title_case(slot.kind.as_str()), slot.energy, reason(kind)),
        };
        let lit = field.mean_window(slot.src0, slot.src1);
        let on = lit.iter().filter(|x| **x > 0.05).count();
        let act = field.activity_window(slot.src0, slot.src1);
        if on == 0 {
            why.push_str(" The rig is dark here.");
        } else {
            why.push_str(&format!(" {on} of {nf} fixtures lit{}; {:.0}% of the light in frame.", if act > 0.12 { ", strobing" } else { "" }, out[i].score.coverage * 100.0));
        }
        if i > 0 {
            let (c0, c1) = (field.rgb_at(slot.src0 - 0.15), field.rgb_at(slot.src0 + 0.15));
            let dist = ((c0[0] - c1[0]).powi(2) + (c0[1] - c1[1]).powi(2) + (c0[2] - c1[2]).powi(2)).sqrt();
            if dist > 0.45 && c0.iter().sum::<f32>() > 0.1 && c1.iter().sum::<f32>() > 0.1 {
                why.push_str(" The cut lands on a colour change.");
            }
        }
        if !out[i].show_time.is_empty() && slot.role != Role::Teaser {
            why.push_str(" The show hangs through the last beat and snaps back on the downbeat.");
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
        look: Look { haze: style.look[0], exposure: style.look[1], crowd: style.look[2], wet_floor: style.look[3] },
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
            .find(|(s, sl)| s.out_start_ms >= from * p && s.out_start_ms >= title_end + 500.0 && s.out_start_ms + 4500.0 <= p - 4500.0 && matches!(sl.role, Role::Normal | Role::BuildFirst) && s.duration_ms() >= 1500.0)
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
