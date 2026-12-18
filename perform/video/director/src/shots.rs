//! The shot vocabulary (DIRECTION.md "Shot vocabulary"): each shot is a camera path built from
//! the stage's geometry and from where the light is during the shot.

use crate::edl::{Key, PathKind, Rig, RigKind};
use crate::stage::Stage;
use crate::{r3, r3v, v, Rng, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShotKind {
    WideEstablishing,
    HeroWide,
    CraneRise,
    DollyPush,
    OrbitArc,
    LowBeam,
    TopDown,
    RackFocus,
    MacroLens,
    BeamRide,
    FixturePush,
    BarTrack,
    SideProfile,
    DroneFlyover,
    PullBack,
}

impl ShotKind {
    pub const ALL: [ShotKind; 15] = [
        ShotKind::WideEstablishing,
        ShotKind::HeroWide,
        ShotKind::CraneRise,
        ShotKind::DollyPush,
        ShotKind::OrbitArc,
        ShotKind::LowBeam,
        ShotKind::TopDown,
        ShotKind::RackFocus,
        ShotKind::MacroLens,
        ShotKind::BeamRide,
        ShotKind::FixturePush,
        ShotKind::BarTrack,
        ShotKind::SideProfile,
        ShotKind::DroneFlyover,
        ShotKind::PullBack,
    ];

    pub fn name(self) -> &'static str {
        use ShotKind::*;
        match self {
            WideEstablishing => "wide_establishing",
            HeroWide => "hero_wide",
            CraneRise => "crane_rise",
            DollyPush => "dolly_push",
            OrbitArc => "orbit_arc",
            LowBeam => "low_beam",
            TopDown => "top_down",
            RackFocus => "rack_focus",
            MacroLens => "macro_lens",
            BeamRide => "beam_ride",
            FixturePush => "fixture_push",
            BarTrack => "bar_track",
            SideProfile => "side_profile",
            DroneFlyover => "drone_flyover",
            PullBack => "pull_back",
        }
    }

    pub fn size(self) -> &'static str {
        use ShotKind::*;
        match self {
            WideEstablishing | HeroWide | CraneRise | TopDown | DroneFlyover | PullBack | DollyPush => "wide",
            OrbitArc | LowBeam | SideProfile | BarTrack => "medium",
            RackFocus | BeamRide | FixturePush => "close",
            MacroLens => "macro",
        }
    }

    /// No screen direction (straight down, or so tight there is no left and right): a cut through
    /// one of these may cross the 180° line.
    pub fn neutral(self) -> bool {
        matches!(self, ShotKind::TopDown | ShotKind::BeamRide | ShotKind::MacroLens)
    }

    /// About one fixture: the director picks a lit one.
    pub fn targeted(self) -> bool {
        matches!(self, ShotKind::MacroLens | ShotKind::BeamRide | ShotKind::FixturePush)
    }
}

/// Velocity profiles the timing curve is sampled from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Linear,
    InOutSine,
    /// Accelerating: push-ins that arrive on the drop.
    InQuad,
    OutQuad,
    /// No move.
    Hold,
}

impl Ease {
    pub fn name(self) -> &'static str {
        match self {
            Ease::Linear => "linear",
            Ease::InOutSine => "in_out_sine",
            Ease::InQuad => "in_quad",
            Ease::OutQuad => "out_quad",
            Ease::Hold => "hold",
        }
    }
    /// Velocity at x in 0..1 (integrates to 1).
    pub fn velocity(self, x: f64) -> f64 {
        match self {
            Ease::Linear | Ease::Hold => 1.0,
            Ease::InOutSine => std::f64::consts::FRAC_PI_2 * (std::f64::consts::PI * x).sin(),
            Ease::InQuad => 2.0 * x,
            Ease::OutQuad => 2.0 * (1.0 - x),
        }
    }
    pub fn rest_at_start(self) -> bool {
        matches!(self, Ease::InOutSine | Ease::InQuad)
    }
    pub fn rest_at_end(self) -> bool {
        matches!(self, Ease::InOutSine | Ease::OutQuad)
    }
}

pub struct ShotCtx<'a> {
    pub stage: &'a Stage,
    /// Seconds.
    pub dur: f64,
    pub energy: f64,
    /// Style's travel multiplier.
    pub motion: f64,
    /// +1 = camera right of centre, −1 = left (mirrors the shot).
    pub side: f64,
    /// Mean brightness per fixture over the shot, and the x of the light's centre.
    pub lit: &'a [f32],
    pub centroid_x: f64,
    /// Force the subject of a targeted shot (match-cut runs).
    pub fixture: Option<usize>,
    pub rng: &'a mut Rng,
}

pub struct Proto {
    pub rig: Rig,
    pub path: PathKind,
    pub keys: Vec<Key>,
    pub ease: Ease,
}

fn key(stage: &Stage, u: f64, pos: V3, look: V3, focal: f64, aperture: f64, roll: f64) -> Key {
    let pos = stage.clamp(pos);
    Key { u: r3(u), pos: r3v(pos), look_at: r3v(look), focal_mm: r3(focal), aperture, focus_m: r3(v::len(v::sub(look, pos)).max(0.3)), roll_deg: r3(roll) }
}

fn rig(kind: RigKind) -> Rig {
    Rig { kind, fixture: None }
}

/// The brightest fixture with a lens (bars are lines of light, not a lens to ride).
pub fn brightest(stage: &Stage, lit: &[f32]) -> Option<usize> {
    let best = |bars: bool| {
        stage
            .fixtures
            .iter()
            .enumerate()
            .filter(|(_, f)| bars || f.kind != "bar")
            .max_by(|a, b| lit.get(a.0).unwrap_or(&0.0).total_cmp(lit.get(b.0).unwrap_or(&0.0)).then(b.0.cmp(&a.0)))
            .map(|x| x.0)
    };
    best(false).or_else(|| best(true))
}

/// Build the camera path for `kind`.
pub fn build(kind: ShotKind, ctx: &mut ShotCtx) -> Proto {
    use ShotKind::*;
    let st = ctx.stage;
    let c = st.center;
    let s = ctx.side;
    let hw = st.half_width;
    let top = st.room.ceiling;
    // how far the camera travels: more with energy and with the style's appetite for motion
    let k = (0.35 + 0.9 * ctx.energy * ctx.motion).clamp(0.25, 1.4);
    // distance at which the whole rig (plus a margin) fills the frame width at a focal length
    let fit = |f: f64| (hw + 1.2) * f / 18.0;
    let heart = [c[0], 1.9, c[2]]; // the middle of the beams
    let lx = ctx.centroid_x;
    match kind {
        WideEstablishing => {
            let z = c[2] + fit(24.0) + 1.2;
            let a = [c[0] + s * 0.7, 1.5, z];
            if ctx.energy * ctx.motion < 0.25 {
                Proto { rig: rig(RigKind::Static), path: PathKind::Linear, keys: vec![key(st, 0.0, a, heart, 24.0, 4.0, 0.0)], ease: Ease::Hold }
            } else {
                let b = [c[0] - s * 0.5 * k, 1.6, z - 0.9 * k];
                Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, heart, 24.0, 4.0, 0.0), key(st, 1.0, b, heart, 24.0, 4.0, 0.0)], ease: Ease::InOutSine }
            }
        }
        HeroWide => {
            let z = c[2] + fit(18.0) + 0.6;
            let a = [c[0], 1.0, z];
            let b = [c[0], 1.05, z - 1.0 * k];
            let look = [c[0], 2.1, c[2]];
            Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, look, 18.0, 4.0, 0.0), key(st, 1.0, b, look, 18.0, 4.0, 0.0)], ease: Ease::OutQuad }
        }
        CraneRise => {
            let a = [c[0] + s * 2.6, 0.45, c[2] + 7.2];
            let b = [c[0] + s * 1.2, 0.45 + 3.5 * k.min(1.0), c[2] + 9.4];
            Proto {
                rig: rig(RigKind::Crane),
                path: PathKind::Linear,
                keys: vec![key(st, 0.0, a, [c[0], 1.9, c[2]], 24.0, 4.0, 0.0), key(st, 1.0, b, [c[0], 1.3, c[2]], 28.0, 4.0, 0.0)],
                ease: Ease::InOutSine,
            }
        }
        DollyPush => {
            let z0 = c[2] + 11.0;
            let a = [c[0], 1.4, z0];
            let b = [c[0], 1.5, z0 - 6.5 * k.min(1.0)];
            Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, heart, 28.0, 2.8, 0.0), key(st, 1.0, b, heart, 35.0, 2.8, 0.0)], ease: Ease::InQuad }
        }
        OrbitArc => {
            let radius = 8.0;
            let (y0, y1) = (s * 18f64.to_radians(), s * (18.0 + 25.0 + 38.0 * k.min(1.2)).to_radians());
            let keys = (0..5)
                .map(|i| {
                    let u = i as f64 / 4.0;
                    let yaw = y0 + (y1 - y0) * u;
                    let p = [c[0] + radius * yaw.sin(), 1.2 + 1.2 * u, c[2] + radius * yaw.cos()];
                    key(st, u, p, heart, 32.0, 2.8, 0.0)
                })
                .collect();
            Proto { rig: rig(RigKind::Orbit), path: PathKind::Spline, keys, ease: Ease::InOutSine }
        }
        LowBeam => {
            let z = st.front_z + 2.4;
            let a = [lx - s * 1.7 * k, 0.22, z];
            let b = [lx + s * 1.7 * k, 0.22, z - 0.1];
            let look = [lx, 3.0, st.front_z - 0.7];
            // the one tilted frame in the vocabulary, and rare: a loud moment, one time in four
            let roll = if ctx.energy > 0.85 && ctx.rng.f() < 0.25 { s * 8.0 } else { 0.0 };
            Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, look, 18.0, 2.8, roll), key(st, 1.0, b, look, 18.0, 2.8, roll)], ease: Ease::InOutSine }
        }
        TopDown => {
            // not exactly vertical (the view keeps a stable up); the roll is the slow plan rotation
            let a = [c[0], top - 0.25, c[2] + 0.7];
            let b = [c[0], top - 0.25 - 0.5 * k.min(1.0), c[2] + 0.7];
            let look = [c[0], 0.0, c[2] + 0.2];
            Proto {
                rig: rig(RigKind::Drone),
                path: PathKind::Linear,
                keys: vec![key(st, 0.0, a, look, 14.0, 4.0, -s * 7.0 * k), key(st, 1.0, b, look, 14.0, 4.0, s * 7.0 * k)],
                ease: Ease::InOutSine,
            }
        }
        RackFocus => {
            // down the front row, long lens, wide open: focus travels from the nearest lens to the farthest
            let pos = [c[0] - s * (hw + 1.3), 0.45, st.front_z + 0.4];
            let near = [c[0] - s * hw, 0.3, st.front_z];
            let far = [c[0] + s * hw, 0.3, st.front_z];
            let look = [c[0] + s * hw * 0.2, 0.45, st.front_z];
            let mut a = key(st, 0.0, pos, look, 85.0, 1.8, 0.0);
            let mut b = key(st, 1.0, v::add(pos, [0.0, 0.08, 0.1 * k]), look, 85.0, 1.8, 0.0);
            a.focus_m = r3(v::len(v::sub(near, pos)));
            b.focus_m = r3(v::len(v::sub(far, pos)));
            let mut r = rig(RigKind::Static);
            r.fixture = st.fixtures.iter().min_by(|x, y| v::len(v::sub(x.pos, near)).total_cmp(&v::len(v::sub(y.pos, near)))).map(|f| f.id);
            b.pos = a.pos; // locked off: only the focus moves
            Proto { rig: r, path: PathKind::Linear, keys: vec![a, b], ease: Ease::InOutSine }
        }
        MacroLens => {
            let fi = ctx.fixture.or_else(|| brightest(st, ctx.lit)).unwrap_or(0);
            let f = &st.fixtures[fi.min(st.fixtures.len().saturating_sub(1))];
            let lens = v::add(f.pos, [0.0, 0.2, 0.0]);
            let a = v::add(lens, [s * 0.55, 0.3, 0.95]);
            let b = v::add(lens, [s * (0.55 - 0.3 * k.min(1.0)), 0.36, 0.9]);
            let mut r = rig(RigKind::BeamFollow);
            r.fixture = Some(f.id);
            Proto { rig: r, path: PathKind::Linear, keys: vec![key(st, 0.0, a, lens, 100.0, 2.0, 0.0), key(st, 1.0, b, lens, 100.0, 2.0, 0.0)], ease: Ease::OutQuad }
        }
        BeamRide => {
            let fi = ctx.fixture.or_else(|| brightest(st, ctx.lit)).unwrap_or(0);
            let f = &st.fixtures[fi.min(st.fixtures.len().saturating_sub(1))];
            let lens = v::add(f.pos, [0.0, 0.2, 0.0]);
            // travel up the beam just outside the cone's edge, looking along it: the edge of the
            // light and the haze inside it both read (from inside a wash there is only even fog)
            let side = v::norm(v::sub([s, 0.0, 0.0], v::mul(f.aim, f.aim[0] * s)));
            let reach = ((top - 0.7 - lens[1]) / f.aim[1].abs().max(0.2)).clamp(0.8, 6.0);
            let at = |d: f64| v::add(v::add(lens, v::mul(f.aim, d)), v::mul(side, d * f.half_angle.tan() + 0.35));
            // stay in the lower half, so most of the cone is always ahead of the lens
            let (d0, d1) = (0.5, 0.5 + (reach - 0.5) * (0.2 + 0.3 * k.min(1.0)));
            // aimed a little back into the cone, so its near edge cuts across the frame
            let look = |d: f64| v::add(lens, v::mul(f.aim, d + 3.5));
            let mut r = rig(RigKind::BeamFollow);
            r.fixture = Some(f.id);
            Proto { rig: r, path: PathKind::Linear, keys: vec![key(st, 0.0, at(d0), look(d0), 20.0, 2.8, 0.0), key(st, 1.0, at(d1), look(d1), 20.0, 2.8, 0.0)], ease: Ease::InOutSine }
        }
        FixturePush => {
            // a slow push from across the floor into one working fixture
            let fi = ctx.fixture.or_else(|| brightest(st, ctx.lit)).unwrap_or(0);
            let f = &st.fixtures[fi.min(st.fixtures.len().saturating_sub(1))];
            let lens = v::add(f.pos, [0.0, 0.35, 0.0]);
            let a = v::add(lens, [s * 1.6, 0.9, 4.4]);
            let b = v::add(lens, [s * 0.8, 0.5, 4.4 - 2.6 * k.min(1.0)]);
            let mut r = rig(RigKind::Dolly);
            r.fixture = Some(f.id);
            Proto { rig: r, path: PathKind::Linear, keys: vec![key(st, 0.0, a, lens, 50.0, 2.0, 0.0), key(st, 1.0, b, lens, 50.0, 2.0, 0.0)], ease: Ease::InOutSine }
        }
        BarTrack => {
            // along the back row (the bars), close and low, so a chase runs past the lens
            let zs: Vec<f64> = st.fixtures.iter().filter(|f| f.kind == "bar").map(|f| f.pos[2]).collect();
            let row_z = if zs.is_empty() { st.front_z } else { zs.iter().sum::<f64>() / zs.len() as f64 };
            let z = row_z + 1.1;
            let a = [c[0] - s * hw * 0.9, 0.5, z];
            let b = [c[0] - s * hw * 0.9 + s * hw * 1.3 * k.min(1.0), 0.5, z];
            let look = |p: V3| [p[0] + s * 2.6, 0.25, row_z];
            Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, look(a), 28.0, 2.8, 0.0), key(st, 1.0, b, look(b), 28.0, 2.8, 0.0)], ease: Ease::InOutSine }
        }
        SideProfile => {
            let x = c[0] + s * (st.room.half_width - 1.4);
            let a = [x, 1.3, c[2] + 3.8];
            let b = [x, 1.4, c[2] + 3.8 - 2.6 * k];
            let look = [c[0] - s * 1.0, 1.9, c[2]];
            Proto { rig: rig(RigKind::Dolly), path: PathKind::Linear, keys: vec![key(st, 0.0, a, look, 35.0, 2.8, 0.0), key(st, 1.0, b, look, 35.0, 2.8, 0.0)], ease: Ease::InOutSine }
        }
        DroneFlyover => {
            let a = [c[0] + s * 3.0 * k, top - 0.5, c[2] + 12.0];
            let m = [c[0] + s * 1.2 * k, 3.6, c[2] + 8.8];
            let b = [c[0], 2.6, c[2] + 5.8];
            let look = [c[0], 1.3, c[2]];
            Proto {
                rig: rig(RigKind::Drone),
                path: PathKind::Spline,
                keys: vec![key(st, 0.0, a, look, 20.0, 4.0, s * 3.0), key(st, 0.5, m, look, 20.0, 4.0, 0.0), key(st, 1.0, b, look, 20.0, 4.0, 0.0)],
                ease: Ease::InOutSine,
            }
        }
        PullBack => {
            let a = [c[0], 1.3, c[2] + 4.6];
            let b = [c[0], 1.3 + 2.2 * k.min(1.0), c[2] + 4.6 + 8.5 * k.min(1.0)];
            Proto { rig: rig(RigKind::Crane), path: PathKind::Linear, keys: vec![key(st, 0.0, a, heart, 28.0, 4.0, 0.0), key(st, 1.0, b, heart, 24.0, 4.0, 0.0)], ease: Ease::InOutSine }
        }
    }
}
