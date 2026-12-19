//! The shot vocabulary (DIRECTION.md "Shot vocabulary"): each shot is a camera path built from
//! the stage's geometry. Revision 3: every shot stands in front of the rig, on or near the centre
//! line, with a level horizon and a lens between 18 and 35 mm, so the rig (or a clean part of it)
//! is framed whole and the beams and haze read. No close-ups, no top-down, no side or row shots.

use crate::edl::{Key, PathKind, Rig, RigKind};
use crate::stage::Stage;
use crate::{r3, r3v, v, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShotKind {
    /// The whole rig from eye height, dead centre: locked off, or the slowest creep.
    WideHold,
    /// The slow push-in down the centre line that runs through a build and ends on the drop.
    PushIn,
    /// The drop: back out and down, near the floor, looking up into the rig. Held, then a drift.
    LowWide,
    /// The biggest drop of the track: the lowest and widest frame of the film.
    FloorWide,
    /// A lateral truck across the front of the rig.
    Truck,
    /// A slow pull-back from the middle of the rig to the wide.
    PullBack,
    /// A crane move on the centre line, timed to the phrase.
    CraneDown,
    CraneUp,
    /// The middle of the rig, symmetric, one size tighter than the wide.
    Centre,
    /// The same, from near the floor, looking up.
    LowCentre,
}

impl ShotKind {
    pub const ALL: [ShotKind; 10] = [
        ShotKind::WideHold,
        ShotKind::PushIn,
        ShotKind::LowWide,
        ShotKind::FloorWide,
        ShotKind::Truck,
        ShotKind::PullBack,
        ShotKind::CraneDown,
        ShotKind::CraneUp,
        ShotKind::Centre,
        ShotKind::LowCentre,
    ];

    pub fn name(self) -> &'static str {
        use ShotKind::*;
        match self {
            WideHold => "wide_hold",
            PushIn => "push_in",
            LowWide => "low_wide",
            FloorWide => "floor_wide",
            Truck => "truck",
            PullBack => "pull_back",
            CraneDown => "crane_down",
            CraneUp => "crane_up",
            Centre => "centre",
            LowCentre => "low_centre",
        }
    }

    /// "wide": the whole rig is in frame; "medium": a part of it.
    pub fn size(self) -> &'static str {
        use ShotKind::*;
        match self {
            Centre | LowCentre => "medium",
            _ => "wide",
        }
    }

    /// The same frame from either side: only one mirror image is worth building.
    pub fn symmetric(self) -> bool {
        self != ShotKind::Truck
    }

    /// Shots the grammar places itself (the build's push, the drop's frame); never drawn by weight.
    pub fn reserved(self) -> bool {
        matches!(self, ShotKind::PushIn | ShotKind::FloorWide)
    }
}

/// Velocity profiles the timing curve is sampled from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Linear,
    InOutSine,
    OutQuad,
    /// Already moving at the first frame and a little faster at the last: the push through a build.
    Ramp,
    /// Locked off for the first half, then a sine drift: the drop's frame.
    HoldDrift,
    /// No move.
    Hold,
}

impl Ease {
    pub fn name(self) -> &'static str {
        match self {
            Ease::Linear => "linear",
            Ease::InOutSine => "in_out_sine",
            Ease::OutQuad => "out_quad",
            Ease::Ramp => "ramp",
            Ease::HoldDrift => "hold_drift",
            Ease::Hold => "hold",
        }
    }
    /// Velocity at x in 0..1 (integrates to 1).
    pub fn velocity(self, x: f64) -> f64 {
        match self {
            Ease::Linear | Ease::Hold => 1.0,
            Ease::InOutSine => std::f64::consts::FRAC_PI_2 * (std::f64::consts::PI * x).sin(),
            Ease::OutQuad => 2.0 * (1.0 - x),
            Ease::Ramp => 0.65 + 0.7 * x,
            Ease::HoldDrift => {
                if x < 0.5 {
                    0.0
                } else {
                    std::f64::consts::PI * (std::f64::consts::PI * (x - 0.5) / 0.5).sin()
                }
            }
        }
    }
    pub fn rest_at_start(self) -> bool {
        matches!(self, Ease::InOutSine | Ease::HoldDrift)
    }
    pub fn rest_at_end(self) -> bool {
        matches!(self, Ease::InOutSine | Ease::OutQuad | Ease::HoldDrift)
    }
}

pub struct ShotCtx<'a> {
    pub stage: &'a Stage,
    /// Seconds.
    pub dur: f64,
    pub energy: f64,
    /// Style's travel multiplier.
    pub motion: f64,
    /// +1 = towards the right of the rig (seen from the audience), −1 = left (mirrors the shot).
    pub side: f64,
}

pub struct Proto {
    pub rig: Rig,
    pub path: PathKind,
    pub keys: Vec<Key>,
    pub ease: Ease,
}

fn key(stage: &Stage, u: f64, pos: V3, look: V3, focal: f64) -> Key {
    let pos = stage.clamp(pos);
    // f/4 and a level horizon, always: the whole rig is the subject, and it stays sharp
    Key { u: r3(u), pos: r3v(pos), look_at: r3v(look), focal_mm: r3(focal), aperture: 4.0, focus_m: r3(v::len(v::sub(look, pos)).max(0.3)), roll_deg: 0.0 }
}

fn proto(kind: RigKind, keys: Vec<Key>, ease: Ease) -> Proto {
    let still = keys.len() < 2;
    Proto { rig: Rig { kind: if still { RigKind::Static } else { kind }, fixture: None }, path: PathKind::Linear, keys, ease: if still { Ease::Hold } else { ease } }
}

/// The slowest a push or a pull may look: travel is capped at this speed times the shot's length.
pub const CREEP_M_S: f64 = 0.4;

/// Build the camera path for `kind`.
pub fn build(kind: ShotKind, ctx: &ShotCtx) -> Proto {
    use ShotKind::*;
    let st = ctx.stage;
    let c = st.center;
    let s = ctx.side;
    let hw = st.half_width;
    // how far the camera travels: more with energy and with the style's appetite for motion
    let k = (0.35 + 0.9 * ctx.energy * ctx.motion).clamp(0.25, 1.4);
    let k1 = k.min(1.0);
    // distance from the middle of the rig at which its whole width (plus a margin) fills the frame
    let fit = |f: f64| (hw + 1.2) * f / 18.0;
    let at = |x: f64, y: f64, d: f64| [c[0] + x, y, c[2] + d];
    let look = |x: f64, y: f64| [c[0] + x, y, c[2]];
    let wide = fit(24.0) + 1.0;
    // distance at which the middle three quarters of the rig fill the frame: six of ten wedges, cleanly
    let part = |f: f64| 0.76 * hw * f / 18.0;
    // where to look (height above the middle of the rig) from height h, distance d and lens f so
    // that the floor under the front row sits `m` of the way from the frame's centre to its bottom
    // edge: the fixtures stay in frame, and what is cropped on a tighter lens is the top of the beams
    let aim = |h: f64, d: f64, f: f64, m: f64| {
        let tv = 18.0 / f / (16.0 / 9.0);
        let dw = (d - (st.front_z - c[2])).max(0.5);
        h + d * ((m * tv).atan() - (h / dw).atan()).tan()
    };
    // travel of a slow push or pull: never faster than a creep
    let slow = |full: f64| full.min(CREEP_M_S * ctx.dur) * (0.55 + 0.45 * ctx.motion.min(1.0));
    match kind {
        WideHold => {
            let a = key(st, 0.0, at(0.0, 1.5, wide), look(0.0, 1.9), 24.0);
            if ctx.energy * ctx.motion < 0.25 {
                proto(RigKind::Static, vec![a], Ease::Hold)
            } else {
                proto(RigKind::Dolly, vec![a, key(st, 1.0, at(0.0, 1.5, wide - slow(0.9) * k1), look(0.0, 1.9), 24.0)], Ease::InOutSine)
            }
        }
        PushIn => {
            // dolly and zoom together, from the wide to the middle of the rig
            let travel = slow(3.2);
            let f = 24.0 + 6.0 * travel / 3.2;
            proto(RigKind::Dolly, vec![key(st, 0.0, at(0.0, 1.5, wide), look(0.0, 1.9), 24.0), key(st, 1.0, at(0.0, 1.35, wide - travel), look(0.0, aim(1.35, wide - travel, f, 0.6 + 0.2 * travel / 3.2)), f)], Ease::Ramp)
        }
        LowWide => {
            // the drift ends where the whole rig still fits: the outer beams never leave the frame
            let (d, drift) = (fit(20.0) + 0.6, slow(0.8) * k1);
            proto(RigKind::Dolly, vec![key(st, 0.0, at(0.0, 0.45, d + drift), look(0.0, 2.3), 20.0), key(st, 1.0, at(0.0, 0.5, d), look(0.0, 2.3), 20.0)], Ease::HoldDrift)
        }
        FloorWide => {
            let (d, drift) = (fit(18.0) + 0.4, slow(0.8) * k1);
            proto(RigKind::Dolly, vec![key(st, 0.0, at(0.0, 0.22, d + drift), look(0.0, 2.5), 18.0), key(st, 1.0, at(0.0, 0.26, d), look(0.0, 2.5), 18.0)], Ease::HoldDrift)
        }
        Truck => {
            // constant speed, cut in and out on the move; the view follows part of the way, so the
            // rig slides through the frame, its lines stay near level and the two rows shear. Always
            // far enough off centre at both ends to cut against a centred frame
            let d = (2.0 + 0.4 * k1).min(0.45 * ctx.dur);
            let z = fit(24.0) + 0.6;
            proto(RigKind::Dolly, vec![key(st, 0.0, at(-s * d, 1.3, z), look(-s * d * 0.35, 1.9), 24.0), key(st, 1.0, at(s * d, 1.3, z), look(s * d * 0.35, 1.9), 24.0)], Ease::Linear)
        }
        PullBack => {
            let travel = slow(3.8);
            let f = 30.0 - 6.0 * travel / 3.8;
            let d0 = wide - 3.4;
            proto(RigKind::Dolly, vec![key(st, 0.0, at(0.0, 1.4, d0), look(0.0, aim(1.4, d0, 30.0, 0.8)), 30.0), key(st, 1.0, at(0.0, 1.4 + 0.12 * travel, d0 + travel), look(0.0, 1.9), f)], Ease::InOutSine)
        }
        CraneDown => {
            let z = fit(24.0) + 0.8;
            proto(RigKind::Crane, vec![key(st, 0.0, at(0.0, 1.7 + 1.2 * k1, z), look(0.0, 1.8), 24.0), key(st, 1.0, at(0.0, 0.7, z - 0.4), look(0.0, 2.1), 24.0)], Ease::InOutSine)
        }
        CraneUp => {
            let z = fit(24.0) + 0.4;
            proto(RigKind::Crane, vec![key(st, 0.0, at(0.0, 0.6, z), look(0.0, 2.1), 24.0), key(st, 1.0, at(0.0, 1.7 + 1.2 * k1, z + 0.4), look(0.0, 1.7), 24.0)], Ease::InOutSine)
        }
        Centre => {
            let d = part(35.0);
            let a = key(st, 0.0, at(0.0, 1.1, d), look(0.0, aim(1.1, d, 35.0, 0.8)), 35.0);
            if ctx.energy * ctx.motion < 0.25 {
                proto(RigKind::Static, vec![a], Ease::Hold)
            } else {
                proto(RigKind::Dolly, vec![a, key(st, 1.0, at(0.0, 1.1, d - slow(0.7) * k1), look(0.0, aim(1.1, d - slow(0.7) * k1, 35.0, 0.8)), 35.0)], Ease::InOutSine)
            }
        }
        LowCentre => {
            let d = part(28.0);
            proto(RigKind::Crane, vec![key(st, 0.0, at(0.0, 0.35, d), look(0.0, aim(0.35, d, 28.0, 0.82)), 28.0), key(st, 1.0, at(0.0, 0.35 + 0.5 * k1, d), look(0.0, aim(0.35 + 0.5 * k1, d, 28.0, 0.82)), 28.0)], Ease::InOutSine)
        }
    }
}
