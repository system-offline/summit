//! [motion] Motion vocabulary across the whole rig (perform/LIGHTING_MOTION.md).
//!
//! Before: most of what moved was a two-colour chase (which on a row of fixtures IS "every other
//! light on / off") or a pulse. This module draws real motion, and draws it on ONE canvas:
//!
//! - **The canvas.** x = a fixture's plan position across the stage (0 = far left, 1 = far right,
//!   from the venue's fixture positions; the group order when a venue has none), y = the height
//!   along a pixel bar (0 = bottom cell, 1 = top). The wedges are a row of points on it, the pixel
//!   bars are columns of 16 cells. A wedge cue and a bar cue that carry the same [`MotionFx`]
//!   (same `origin`, same `period`) show two views of the same moving thing.
//! - **Shapes** ([`Shape`]): ping-pong (back and forth, eased into the turns), bounce (a ball
//!   under gravity: impacts on the beat, each rebound lower), comet (one way, a fading tail),
//!   centre-out and outside-in (two mirrored heads), wave (a brightness wave with its phase spread
//!   across the stage), fill & drain, colour sweep (a new colour wipes over the old). Every head
//!   leaves an afterglow where it has been (`tail`, in beats), so turns and rebounds look right.
//! - **How a pixel bar draws it** ([`BarMode`]): `across` = the bar lights when the thing passes
//!   its place on the stage, the light climbing the bar (`lag`); `along` = the bar draws the
//!   same motion along its own length (the bounce's height, a sweep running up and down);
//!   `graph` = the bar is a column of a graph of the row's level (a wave drawn in heights).
//! - **Time** is the show's beat grid: `period` beats per cycle from `origin` (a bar line), so
//!   a ping-pong with period 4 touches a wall on beats 1 and 3 of every bar, a bounce lands on
//!   1, 3, 4, 4-and. `accel` halves the period across `span_beats` (a roll into a drop). Pure
//!   function of (beat, x, y): seeking, loops and both decks need nothing special, and a cue cut
//!   in two by the editor keeps its phase.
//! - **Slots** ([`Slot`]): `first` / `second` play every other cycle, so the wedges can call and
//!   the bars answer.
//!
//! [`gen`] is the generator's side (which move where, and why); [`audit`] measures the result.

pub mod audit;
pub mod gen;

use serde::{Deserialize, Serialize};

use crate::show::Color;

/// What moves.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// A head sweeping from one end to the other and back, easing into the turns.
    #[default]
    PingPong,
    /// A ball under gravity: launched from one end, each rebound lower and quicker (impacts at
    /// 0, ½, ¾ and ⅞ of the period).
    Bounce,
    /// A head crossing one way with a fading tail, once per period.
    Comet,
    /// Two mirrored heads from the centre to the edges, once per period (fast, then slowing).
    CentreOut,
    /// Two mirrored heads from the edges onto the centre, once per period.
    OutsideIn,
    /// A brightness wave travelling across (`waves` crests on stage).
    Wave,
    /// The lit stretch grows from one end across the stage, then drains the same way.
    Fill,
    /// Everything lit; each period the next colour wipes over the last (there, then back).
    ColourSweep,
    /// The track's own rhythm: strikes on listed 16ths (`steps`). The wedges play the low end (the beat in
    /// the middle, off-beat notes on the outer pairs, left and right in turn), the bars answer in its gaps.
    Groove,
    // ---- Monolith & Framing (Dog Blood / Justice architectural looks) ----
    /// Centre 2 wedges + centre bar only (80% stage pitch black).
    BoothCore,
    /// Mirrored outer side columns (outer 2 pairs + outer bars pulsing, centre pitch black).
    SideColumns,
    /// Wide floor wedges rhythmic architectural wave (bars 100% dark).
    LowFloor,
    /// Crisp upper vertical bar wall geometry (wedges 100% dark).
    UpperWall,
    /// Hard left-5 vs right-5 stage split snap cut.
    SplitWall,
    /// Outer architectural frame alternating cleanly with inner core.
    FramePulse,
    // ---- Symmetric Geometry ----
    /// Centre expands to mid, contracts to centre, then blasts to outer edges.
    Diamond,
    /// 3-zone mirrored architectural chevron ripple (outer / mid / inner).
    Chevron3,
    /// 4-zone symmetric architectural blocks stepping across the stage.
    Quartet,
    /// 5 exact mirrored wedge pairs climbing strictly 1-2-3-4-5.
    PairLadder,
    /// 5 exact mirrored pairs collapsing strictly 5-4-3-2-1.
    PairDrop,
    /// Wedges sweep left→right while bars sweep right→left in X-motion.
    CrossX,
    /// Hard architectural half-beat gate with deep blackout gaps.
    Shutter,
    // ---- Dog Blood Industrial & Stabs ----
    /// Stage-right→left razor diagonal cone sweep, inverted on the answer cycle.
    DiagonalSlash,
    /// Synchronized bottom-to-top vertical jets on all 5 bars with front wedge hit.
    VerticalJets,
    /// Crisp stepped point-grid dots on the 5 vertical bars over sparse floor points.
    MatrixGrid,
    /// Syncopated 16th double-hit stab followed by deep pitch black.
    DoubleTap,
    /// Rhythmic 3-hit industrial gate on beats 1, 2.5, 4 with blackout gaps.
    StutterGate,
    /// Massive 2-beat dark void followed by a 1-beat architectural smash.
    HalfTimeHammer,
    /// Hard-cut alternating bar/wedge columns with zero feathering.
    OddEvenColumns,
    /// Sharp alternating far-left / far-right corner punches over dark centre.
    CornerStab,
    /// 3-group marching architectural blocks across the rig.
    TriadStep,
    /// Narrow razor beam head sweeping with strictly zero floor.
    ScanBeam,
    /// Short bright expanding burst into long blackout decay.
    PulseBurst,
    /// Floor wedges on beats 1 & 3, vertical bars answering on beats 2 & 4.
    BackbeatSnap,
    /// Outside-in pinch ending in a crisp full-rig snap flash.
    ConvergeFlash,
    /// Centre-out architectural open ending in a hard blackout cut.
    ExpandCut,
}

impl Shape {
    pub const ALL: [Shape; 36] = [
        Shape::PingPong,
        Shape::Bounce,
        Shape::Comet,
        Shape::CentreOut,
        Shape::OutsideIn,
        Shape::Wave,
        Shape::Fill,
        Shape::ColourSweep,
        Shape::Groove,
        Shape::BoothCore,
        Shape::SideColumns,
        Shape::LowFloor,
        Shape::UpperWall,
        Shape::SplitWall,
        Shape::FramePulse,
        Shape::Diamond,
        Shape::Chevron3,
        Shape::Quartet,
        Shape::PairLadder,
        Shape::PairDrop,
        Shape::CrossX,
        Shape::Shutter,
        Shape::DiagonalSlash,
        Shape::VerticalJets,
        Shape::MatrixGrid,
        Shape::DoubleTap,
        Shape::StutterGate,
        Shape::HalfTimeHammer,
        Shape::OddEvenColumns,
        Shape::CornerStab,
        Shape::TriadStep,
        Shape::ScanBeam,
        Shape::PulseBurst,
        Shape::BackbeatSnap,
        Shape::ConvergeFlash,
        Shape::ExpandCut,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Shape::PingPong => "ping_pong",
            Shape::Bounce => "bounce",
            Shape::Comet => "comet",
            Shape::CentreOut => "centre_out",
            Shape::OutsideIn => "outside_in",
            Shape::Wave => "wave",
            Shape::Fill => "fill",
            Shape::ColourSweep => "colour_sweep",
            Shape::Groove => "groove",
            Shape::BoothCore => "booth_core",
            Shape::SideColumns => "side_columns",
            Shape::LowFloor => "low_floor",
            Shape::UpperWall => "upper_wall",
            Shape::SplitWall => "split_wall",
            Shape::FramePulse => "frame_pulse",
            Shape::Diamond => "diamond",
            Shape::Chevron3 => "chevron_3",
            Shape::Quartet => "quartet",
            Shape::PairLadder => "pair_ladder",
            Shape::PairDrop => "pair_drop",
            Shape::CrossX => "cross_x",
            Shape::Shutter => "shutter",
            Shape::DiagonalSlash => "diagonal_slash",
            Shape::VerticalJets => "vertical_jets",
            Shape::MatrixGrid => "matrix_grid",
            Shape::DoubleTap => "double_tap",
            Shape::StutterGate => "stutter_gate",
            Shape::HalfTimeHammer => "half_time_hammer",
            Shape::OddEvenColumns => "odd_even_columns",
            Shape::CornerStab => "corner_stab",
            Shape::TriadStep => "triad_step",
            Shape::ScanBeam => "scan_beam",
            Shape::PulseBurst => "pulse_burst",
            Shape::BackbeatSnap => "backbeat_snap",
            Shape::ConvergeFlash => "converge_flash",
            Shape::ExpandCut => "expand_cut",
        }
    }

    pub fn from_id(s: &str) -> Option<Shape> {
        Shape::ALL.iter().copied().find(|f| f.id() == s)
    }

    /// Always drawn about the centre (symmetric / mirrored geometry).
    pub(crate) fn centred(self) -> bool {
        matches!(
            self,
            Shape::CentreOut
                | Shape::OutsideIn
                | Shape::BoothCore
                | Shape::SideColumns
                | Shape::LowFloor
                | Shape::UpperWall
                | Shape::FramePulse
                | Shape::Diamond
                | Shape::Chevron3
                | Shape::Quartet
                | Shape::PairLadder
                | Shape::PairDrop
                | Shape::Shutter
                | Shape::VerticalJets
                | Shape::MatrixGrid
                | Shape::DoubleTap
                | Shape::StutterGate
                | Shape::HalfTimeHammer
                | Shape::PulseBurst
                | Shape::BackbeatSnap
                | Shape::ConvergeFlash
                | Shape::ExpandCut
        )
    }
}

/// How a pixel bar draws the motion (single-cell fixtures always light by their x).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BarMode {
    /// By stage position: the whole bar lights as the thing passes, climbing the bar by `lag`.
    #[default]
    Across,
    /// Along the bar's own length (bottom = the start of the path), bar after bar by `lag`.
    Along,
    /// A graph: the bar fills up to the row's level at its place.
    Graph,
}

/// Which cycles this cue plays (call and response between two groups).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    #[default]
    All,
    /// Cycles 0, 2, 4 … (the call).
    First,
    /// Cycles 1, 3, 5 … (the answer).
    Second,
}

fn one() -> f32 {
    1.0
}
fn dflt_width() -> f32 {
    0.12
}
fn dflt_tail() -> f32 {
    0.5
}
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}
fn is_zero_f64(x: &f64) -> bool {
    *x == 0.0
}
fn is_zero_u8(x: &u8) -> bool {
    *x == 0
}
fn is_one(x: &f32) -> bool {
    *x == 1.0
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_default<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

/// `{"type":"motion","shape":"ping_pong","period":4,…}`: one view of a motion on the canvas.
/// The cue's colour, intensity, fades and strobe apply as for every effect.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MotionFx {
    pub shape: Shape,
    /// Beats per cycle (ping-pong: there and back; bounce: launch to rest; comet, centre-out,
    /// outside-in, colour sweep: one crossing and its rest; wave: one crest passing a fixture).
    pub period: f32,
    /// Show beat where cycle 0 starts (a bar line). Cues that share it are in phase.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub origin: f64,
    /// Roll: the period halves `accel` times across `span_beats` from `origin` (≤ 3).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub accel: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub span_beats: f32,
    /// The other way (right → left, the bounce from the far end, top → bottom on a bar).
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    /// About the centre: two mirrored heads / a mirrored wave (centre-out and outside-in always).
    #[serde(default, skip_serializing_if = "is_false")]
    pub mirror: bool,
    /// Head size as a share of the stage (0.12 ≈ one wedge of ten).
    #[serde(default = "dflt_width")]
    pub width: f32,
    /// Afterglow in beats: where the head has been keeps glowing this long.
    #[serde(default = "dflt_tail")]
    pub tail: f32,
    /// Share of the period the crossing takes (comet, centre-out, outside-in, colour sweep):
    /// 1 = continuous, 0.5 = the crossing in the first half, then rest.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub duty: f32,
    /// Crests on stage at once (wave).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub waves: f32,
    /// Level between / under the moving light (0 = black).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub floor: f32,
    /// Share of the stage used, around its centre (1 = all of it; outside stays dark).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub spread: f32,
    /// Head colours, one per cycle in turn (colour sweep: the colours wiped through). Empty = the
    /// cue's colour. With `wash`, the last one is the colour of the floor under the heads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub wash: bool,
    /// Pixel bars: how they draw it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub bars: BarMode,
    /// Pixel bars: beats of lag from the bottom to the top of a bar (`across`: the light climbs),
    /// or from the first bar to the last / the centre bar to the outer ones (`along`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lag: f32,
    /// Beats this cue runs behind (an echo of another group).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay: f32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub slot: Slot,
    /// Groove: one mask per bar from `origin`, bit k = a strike on 16th k (the last bar repeats).
    /// Other shapes: the beats the floor jumps on (`pump`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<u16>,
    /// The floor jumps this much higher on every beat that `steps` lists, and falls back before the next:
    /// the whole rig hits with the kick under the moving light. No kick in the music, no jump.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pump: f32,
    /// [flash] Every light rises once a beat at most: the move walks with the kick (it stands for a beat, falls, and
    /// stands somewhere else on the next), and Groove's notes between the beats go to one side at a time.
    #[serde(default, skip_serializing_if = "is_false")]
    pub walk: bool,
    /// Crisp architectural hard edges: zero feathering and hard binary cutoffs.
    #[serde(default, skip_serializing_if = "is_false")]
    pub snap: bool,
    /// [restraint] The picture stands still for this many beats from `origin` (its moment `hold_at`), then moves.
    /// While it stands it only dips between the kicks in `steps`: no floor pump, no travel.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hold: f32,
    /// The moment of the move (beats from its start) the held picture is taken from.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hold_at: f32,
    /// [glide] Beats a light takes to fade in and out as the move passes over it: neighbours overlap, nothing switches.
    /// 0 = as the shape draws it (hard with `snap`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub glide: f32,
}

/// [glide] Weights of the moments a gliding light is averaged over (a triangle, adding up to 1).
const GLIDE: [f32; 12] = [1.0 / 42.0, 2.0 / 42.0, 3.0 / 42.0, 4.0 / 42.0, 5.0 / 42.0, 6.0 / 42.0, 6.0 / 42.0, 5.0 / 42.0, 4.0 / 42.0, 3.0 / 42.0, 2.0 / 42.0, 1.0 / 42.0];

impl MotionFx {
    pub fn new(shape: Shape, period: f32) -> MotionFx {
        MotionFx {
            shape,
            period,
            origin: 0.0,
            accel: 0,
            span_beats: 0.0,
            reverse: false,
            mirror: false,
            width: 0.12,
            tail: 0.5,
            duty: 1.0,
            waves: 1.0,
            floor: 0.0,
            spread: 1.0,
            colors: vec![],
            wash: false,
            bars: BarMode::Across,
            lag: 0.0,
            delay: 0.0,
            slot: Slot::All,
            steps: vec![],
            pump: 0.0,
            walk: false,
            snap: false,
            hold: 0.0,
            hold_at: 0.0,
            glide: 0.0,
        }
    }

    /// [restraint] Stand still for the first `beats`, in the moment of the move that lights closest to half of its
    /// fixtures (`bars` = as the pixel bars draw it).
    pub fn hold_for(&mut self, beats: f32, bars: bool) {
        let mut probe = self.clone();
        (probe.origin, probe.delay, probe.hold, probe.pump, probe.floor, probe.glide) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let share = |at: f32| -> f32 {
            let (cols, rows) = if bars { (5, 8) } else { (10, 1) };
            let mut sum = 0.0;
            for c in 0..cols {
                for r in 0..rows {
                    let y = bars.then(|| (r as f32 + 0.5) / rows as f32);
                    sum += look(&probe, at as f64, index_x(c, cols), y, [255.0; 6]).1;
                }
            }
            sum / (cols * rows) as f32
        };
        // two cycles: an answering group only plays in the second
        let at = (0..64).map(|k| (k as f32 + 0.5) / 32.0 * self.period).min_by(|a, b| (share(*a) - 0.5).abs().total_cmp(&(share(*b) - 0.5).abs()));
        (self.hold, self.hold_at) = (beats, at.unwrap_or(0.0));
    }

    /// Tasteful defaults per shape (close-ups, the generator's starting point).
    pub fn preset(shape: Shape) -> MotionFx {
        let mut f = MotionFx::new(shape, 4.0);
        match shape {
            Shape::PingPong => {
                f.width = 0.26;
                f.tail = 0.75;
            }
            Shape::Bounce => {
                f.width = 0.24;
                f.tail = 0.35;
            }
            Shape::Comet => {
                f.period = 2.0;
                f.width = 0.26;
                f.tail = 1.0;
            }
            Shape::CentreOut => {
                f.duty = 0.90;
                f.tail = 0.75;
                f.width = 0.26;
            }
            Shape::OutsideIn => {
                f.duty = 0.90;
                f.tail = 0.5;
                f.width = 0.26;
            }
            Shape::Wave => {
                f.period = 4.0;
                f.floor = 0.06;
            }
            Shape::Fill => f.period = 8.0,
            Shape::ColourSweep => {
                f.period = 4.0;
                f.duty = 0.75;
            }
            Shape::Groove => {
                f.tail = 0.75;
                f.steps = vec![0x1111];
            }
            Shape::BoothCore => {
                f.period = 8.0;
                f.duty = 0.65;
                f.tail = 0.25;
            }
            Shape::SideColumns => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.15;
            }
            Shape::LowFloor => {
                f.period = 8.0;
                f.duty = 0.75;
                f.tail = 0.2;
            }
            Shape::UpperWall => {
                f.period = 4.0;
                f.duty = 0.75;
                f.tail = 0.15;
            }
            Shape::SplitWall => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::FramePulse => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::Diamond => {
                f.period = 4.0;
                f.width = 0.18;
                f.tail = 0.2;
            }
            Shape::Chevron3 => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.0;
            }
            Shape::Quartet => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.0;
            }
            Shape::PairLadder | Shape::PairDrop => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.0;
            }
            Shape::CrossX => {
                f.period = 2.0;
                f.width = 0.16;
                f.tail = 0.25;
            }
            Shape::Shutter => {
                f.period = 2.0;
                f.tail = 0.0;
            }
            Shape::DiagonalSlash => {
                f.period = 4.0;
                f.duty = 0.72;
                f.width = 0.22;
                f.tail = 0.15;
            }
            Shape::VerticalJets => {
                f.period = 2.0;
                f.duty = 0.75;
                f.tail = 0.1;
            }
            Shape::MatrixGrid => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.0;
            }
            Shape::DoubleTap => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::StutterGate => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::HalfTimeHammer => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::OddEvenColumns => {
                f.period = 2.0;
                f.tail = 0.0;
            }
            Shape::CornerStab => {
                f.period = 4.0;
                f.tail = 0.0;
            }
            Shape::TriadStep => {
                f.period = 4.0;
                f.duty = 0.85;
                f.tail = 0.0;
            }
            Shape::ScanBeam => {
                f.period = 4.0;
                f.width = 0.08;
                f.tail = 0.15;
                f.floor = 0.0;
            }
            Shape::PulseBurst => {
                f.period = 4.0;
                f.duty = 0.28;
                f.tail = 0.1;
            }
            Shape::BackbeatSnap => {
                f.period = 2.0;
                f.tail = 0.0;
            }
            Shape::ConvergeFlash => {
                f.period = 4.0;
                f.width = 0.18;
                f.tail = 0.15;
            }
            Shape::ExpandCut => {
                f.period = 4.0;
                f.duty = 0.68;
                f.tail = 0.0;
            }
        }
        f
    }

    /// Effect name for lanes / the audit: "ping_pong", "ping_pong_mirror", "comet_answer" …
    pub fn label(&self) -> String {
        let mut s = self.shape.id().to_string();
        if self.mirror && !self.shape.centred() {
            s.push_str("_mirror");
        }
        if self.accel > 0 {
            s.push_str("_roll");
        }
        if self.slot != Slot::All {
            s.push_str("_answer");
        }
        s
    }
}

// ------------------------------------------------------------------ the picture

/// Cycle position (in cycles from `origin`) at `tb` beats after it, with the roll's acceleration.
fn cycles(fx: &MotionFx, tb: f64) -> f64 {
    let period = fx.period.max(0.0625) as f64;
    if fx.accel > 0 && fx.span_beats > 0.0 && tb > 0.0 {
        crate::spatial::steps_at(tb.min(fx.span_beats as f64), fx.span_beats as f64, period, fx.accel) + (tb - fx.span_beats as f64).max(0.0) / (period / (1u32 << fx.accel.min(3)) as f64)
    } else {
        tb / period
    }
}

fn ease(q: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * q.clamp(0.0, 1.0)).cos()
}

/// The bounce: (share of the period, height) per rebound. Impacts at 0, ½, ¾, ⅞.
const BOUNCES: [(f32, f32); 4] = [(0.5, 1.0), (0.25, 0.46), (0.125, 0.2), (0.125, 0.2)];

/// Head position on the path (0 = its start, 1 = its far end; may overshoot by the head's size so
/// it enters and leaves cleanly) at phase `ph` of a cycle. None = no head right now.
fn head(fx: &MotionFx, ph: f32, w: f32) -> Option<f32> {
    let d = fx.duty.clamp(0.05, 1.0);
    match fx.shape {
        Shape::PingPong => Some(ease(if ph < 0.5 { 2.0 * ph } else { 2.0 - 2.0 * ph })),
        Shape::Bounce => {
            let mut t0 = 0.0;
            for (len, h) in BOUNCES {
                if ph < t0 + len {
                    let z = (ph - t0) / len;
                    return Some(h * 4.0 * z * (1.0 - z));
                }
                t0 += len;
            }
            Some(0.0)
        }
        Shape::Comet => (ph < d).then(|| {
            let q = ph / d;
            if fx.snap { q } else { -w + (1.0 + 2.0 * w) * q }
        }),
        Shape::CentreOut => (ph < d).then(|| {
            let q = ph / d;
            if fx.snap { q } else { (1.0 - (1.0 - q) * (1.0 - q)) * (1.0 + w) }
        }),
        Shape::OutsideIn => (ph < d).then(|| {
            let q = ph / d;
            if fx.snap { q } else { -w + (1.0 + w) * q.powf(1.4) }
        }),
        Shape::CrossX | Shape::ScanBeam => (ph < d).then(|| {
            let q = ph / d;
            if fx.snap { q } else { -w + (1.0 + 2.0 * w) * q }
        }),
        Shape::Diamond => (ph < 0.86).then(|| {
            if ph < 0.28 {
                (ph / 0.28) * 0.55
            } else if ph < 0.52 {
                0.55 * (1.0 - (ph - 0.28) / 0.24)
            } else {
                ((ph - 0.52) / 0.34).min(1.0)
            }
        }),
        _ => None,
    }
}

fn plays_slot(slot: Slot, c: i64) -> bool {
    match slot {
        Slot::All => true,
        Slot::First => c.rem_euclid(2) == 0,
        Slot::Second => c.rem_euclid(2) == 1,
    }
}

/// Path coordinate of a canvas point: 0 = where the motion starts, 1 = where it ends.
fn coord(fx: &MotionFx, v: f32) -> f32 {
    let centred = fx.shape.centred() || fx.mirror;
    let s = if centred {
        // Exact bit-symmetric mirror distance from centre (0 = centre, 1 = outer edges)
        let u = (1.0 - 2.0 * v.min(1.0 - v)).clamp(0.0, 1.0);
        if fx.shape == Shape::OutsideIn {
            1.0 - u
        } else {
            u
        }
    } else {
        v
    };
    if fx.reverse {
        1.0 - s
    } else {
        s
    }
}

/// Groove: is the strike on step `i` (16ths from the origin) this point's? The wedges' beats light the
/// middle six of ten, the notes between them the outer pairs, one side then the other; a mirrored picture
/// (and a bar row, `slot` = second: centre, inner pair, outer pair in turn) stays symmetric.
fn groove_zone(fx: &MotionFx, i: i64, x: f32) -> f32 {
    let yes = |b: bool| if b { 1.0 } else { 0.0 };
    let u = (2.0 * x - 1.0).abs();
    if fx.slot == Slot::Second {
        let hop = i.div_euclid(2).rem_euclid(3) as f32 * 0.5; // 0 = the centre bar, ½ = the inner pair, 1 = the outer
        if fx.walk {
            // symmetric bar pairs (centre → inner pair → outer pair) so drops stay architectural instead of 1 lonely bar
            return yes((u - hop).abs() < 0.26);
        }
        return yes((u - hop).abs() < 0.26);
    }
    if i.rem_euclid(4) == 0 {
        if fx.walk {
            // Architectural 3-step symmetric expansion across beats so Groove never degenerates to 2-group alternation
            let reach = match i.div_euclid(4).rem_euclid(3) {
                0 => 0.35,
                1 => 0.67,
                _ => 0.88,
            };
            return if u < reach { 1.0 } else { 0.0 };
        }
        return if u < 0.67 { 1.0 } else { 0.0 };
    }
    if fx.walk {
        // 3-step symmetric outer/inner architectural ripple so drops stay punchy without 2-group alternation
        let zone = match i.div_euclid(4).rem_euclid(3) {
            0 => u >= 0.89,
            1 => u >= 0.67 && u < 0.89,
            _ => u >= 0.44 && u < 0.67,
        };
        return if zone { 0.9 } else { 0.0 };
    }
    yes(u >= 0.67 && (fx.mirror || (x < 0.5) == ((i.div_euclid(2) + i.div_euclid(16)).rem_euclid(2) == 0)))
}

/// Groove: beats a strike takes from the centre to the edge of the stage.
const RIPPLE: f32 = 0.3;

/// Groove: the glow of the last strike that was this point's, and whether it was a beat (0) or between (1).
fn groove(fx: &MotionFx, tb: f64, x: f32) -> (f32, i64) {
    let tail = fx.tail.max(0.05);
    let (Some(&last), now) = (fx.steps.last(), (tb * 4.0).floor() as i64) else { return (0.0, 0) };
    let mut best = (0.0f32, 0);
    // never further back than the tail (≤ 16 steps)
    for i in ((now - ((tail * 4.0).ceil() as i64).min(16)).max(0)..=now).rev() {
        let mask = fx.steps.get((i / 16) as usize).copied().unwrap_or(last);
        let z = if mask >> (i % 16) & 1 == 1 { groove_zone(fx, i, x) } else { 0.0 };
        if z > 0.0 {
            // the strike runs outwards: centre first, the outer fixtures a few frames later (a hit that travels,
            // not two halves of the rig switching)
            let u = (2.0 * x - 1.0).abs();
            let late = RIPPLE * if fx.slot == Slot::Second { 0.0 } else if i % 4 != 0 { (u - 0.67).max(0.0) } else { u };
            let age = tb as f32 - i as f32 * 0.25 - late;
            if age < 0.0 {
                continue; // not here yet: the strike before it still glows
            }
            let q = 1.0 - age / tail;
            let lv = if fx.snap {
                if age < tail { z } else { 0.0 }
            } else {
                // held for an instant (two DMX frames at least), then falls
                z * (1.15 * q).clamp(0.0, 1.0).powi(2)
            };
            if lv > best.0 {
                best = (lv, i64::from(i % 4 != 0));
            }
        }
    }
    best
}

/// Level (0..1, without the floor) and colour index of path coordinate `s` at `tb` beats after
/// the origin.
fn field(fx: &MotionFx, tb: f64, s: f32) -> (f32, i64) {
    let centred = fx.shape.centred() || fx.mirror;
    // a mirrored picture has half the room: the head is twice as wide in path units.
    // Snap mode widens narrow heads so stepped architectural blocks punch cleanly on drops.
    let base_w = if fx.snap { fx.width.max(0.28) } else { fx.width };
    let w = (base_w.clamp(0.02, 1.0) * if centred { 2.0 } else { 1.0 }).min(1.0);
    let cp = cycles(fx, tb);
    let cyc = cp.floor();
    let ph = (cp - cyc) as f32;
    let cyc = cyc as i64;
    let plays = |c: i64| plays_slot(fx.slot, c);
    let d = fx.duty.clamp(0.05, 1.0);
    match fx.shape {
        Shape::Wave => {
            let x = (fx.waves.max(0.1) * s - ph) * std::f32::consts::TAU;
            let v = 0.5 + 0.5 * x.cos();
            (if fx.snap { if v >= 0.5 { 1.0 } else { 0.0 } } else { v.powf(1.6) }, cyc)
        }
        Shape::Fill => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            if fx.snap {
                let b = (2.0 * ph).min(1.0);
                let a = (2.0 * ph - 1.0).max(0.0);
                let bf = tb.rem_euclid(1.0) as f32;
                let pulse = if bf < 0.78 { 1.0 } else { 0.25 };
                return (if s >= a && s <= b { pulse } else { 0.0 }, cyc);
            }
            let soft = 0.07f32;
            let b = -soft + (1.0 + 2.0 * soft) * ease((2.0 * ph).min(1.0));
            let a = -soft + (1.0 + 2.0 * soft) * ease((2.0 * ph - 1.0).max(0.0));
            let lv = ((b - s) / soft + 0.5).clamp(0.0, 1.0) * ((s - a) / soft + 0.5).clamp(0.0, 1.0);
            (lv, cyc)
        }
        Shape::ColourSweep => {
            // there, then back: odd cycles wipe the other way (a mirrored one always opens)
            let s = if !centred && cyc.rem_euclid(2) == 1 { 1.0 - s } else { s };
            // Rhythmic articulation on the beat prevents ColourSweep from collapsing into a static 10s solid hold
            let bf = tb.rem_euclid(1.0) as f32;
            let beat_gate = if fx.snap {
                if bf < 0.72 { 1.0 } else { 0.25 }
            } else {
                0.55 + 0.45 * (1.0 - bf).powf(1.4)
            };
            if fx.snap {
                let front = (ph / d).min(1.0);
                let seam = ph < d && (s - front) > 0.02 && (s - front) < 0.16;
                return (if seam { 0.0 } else { beat_gate }, if s <= front { cyc + 1 } else { cyc });
            }
            let front = -w + (1.0 + 2.0 * w) * ease((ph / d).min(1.0));
            let crest = (1.0 - (s - front).abs() / w.max(0.02)).clamp(0.0, 1.0);
            ((beat_gate * 0.78 + 0.22 * crest).min(1.0), if s <= front { cyc + 1 } else { cyc })
        }
        Shape::BoothCore => {
            if !plays(cyc) || s > 0.18 {
                return (0.0, cyc);
            }
            if ph >= d {
                return (0.0, cyc);
            }
            let q = ph / d;
            let lv = if fx.snap { 1.0 } else { 0.35 + 0.65 * (std::f32::consts::PI * q).sin().max(0.0) };
            (lv, cyc)
        }
        Shape::SideColumns => {
            if !plays(cyc) || s < 0.52 || ph >= d {
                return (0.0, cyc);
            }
            let q = ph / d;
            // 3-step mirrored outer column framing (outer edge -> mid column -> inner pillar) with pitch-black centre
            let band = if s >= 0.85 { 0 } else if s >= 0.68 { 1 } else { 2 };
            let step = ((q * 3.0).floor() as usize).min(2);
            let lv = if band == step {
                1.0
            } else if band == 0 && step == 1 {
                0.65
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::LowFloor => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let q = ph / d;
            let wave = 0.5 + 0.5 * ((s * 1.2 - q) * std::f32::consts::TAU).cos();
            let lv = if fx.snap { if wave >= 0.45 { 1.0 } else { 0.0 } } else { (0.25 + 0.75 * wave) * (std::f32::consts::PI * q).sin().max(0.0).sqrt() };
            (lv, cyc)
        }
        Shape::UpperWall => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let zone = ((s * 2.999).floor() as usize).min(2);
            let step = (((ph / d) * 3.0).floor() as usize).min(2);
            (if zone == step { 1.0 } else { 0.0 }, cyc)
        }
        Shape::SplitWall => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let half_ph = (ph * 2.0).fract();
            if half_ph >= 0.84 {
                return (0.0, cyc);
            }
            let second_half = ph >= 0.5;
            let on = if second_half { s >= 0.5 } else { s < 0.5 };
            (if on { 1.0 } else { 0.0 }, cyc + i64::from(second_half))
        }
        Shape::FramePulse => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let lv = if ph < 0.34 {
                if s >= 0.64 { 1.0 } else { 0.0 }
            } else if ph < 0.42 {
                0.0
            } else if ph < 0.68 {
                if s <= 0.36 { 1.0 } else { 0.0 }
            } else if ph < 0.92 {
                if (0.30..=0.68).contains(&s) { 0.9 } else { 0.0 }
            } else {
                0.0
            };
            (lv, cyc + i64::from(ph >= 0.42))
        }
        Shape::Chevron3 => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let zone = ((s * 2.999).floor() as usize).min(2);
            let step = (((ph / d) * 3.0).floor() as usize).min(2);
            let prev = (step + 2) % 3;
            let lv = if zone == step {
                1.0
            } else if zone == prev && fx.tail > 0.0 {
                0.55
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::Quartet => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let zone = ((s * 3.999).floor() as usize).min(3);
            let step = (((ph / d) * 4.0).floor() as usize).min(3);
            let prev = (step + 3) % 4;
            let lv = if zone == step {
                1.0
            } else if zone == prev && fx.tail > 0.0 {
                0.55
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::PairLadder => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            // Exact 1-to-1 mapping of 5 mirrored wedge pairs (0 = centre 4&5 .. 4 = outer 0&9)
            let pair = ((s * 4.5).floor() as usize).min(4);
            let step = (((ph / d) * 5.0).floor() as usize).min(4);
            let prev = (step + 4) % 5;
            let lv = if pair == step {
                1.0
            } else if pair == prev && fx.tail > 0.0 {
                0.65
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::PairDrop => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let pair = ((s * 4.5).floor() as usize).min(4);
            let step = 4usize.saturating_sub((((ph / d) * 5.0).floor() as usize).min(4));
            let prev = (step + 1) % 5;
            let lv = if pair == step {
                1.0
            } else if pair == prev && fx.tail > 0.0 {
                0.65
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::Shutter => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let idx = ((ph * 4.0).floor() as usize).min(3);
            let sub = (ph * 4.0).fract();
            if sub >= 0.56 {
                return (0.0, cyc);
            }
            let on = match idx {
                0 => true,
                1 => s >= 0.55,
                2 => (0.25..=0.75).contains(&s),
                _ => s <= 0.45,
            };
            (if on { 1.0 } else { 0.0 }, cyc + idx as i64)
        }
        Shape::DiagonalSlash => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            // Stage-right → left razor cone, inverted on odd answer cycles
            let dir_s = if cyc.rem_euclid(2) == 0 { 1.0 - s } else { s };
            let pos = ph / d;
            let dist = (dir_s - pos).abs();
            let half = 0.14;
            let lv = if dist <= half {
                1.0
            } else if !fx.snap && dist <= half * 1.8 {
                1.0 - (dist - half) / (half * 0.8)
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::VerticalJets => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            // Front wedge hit opening from centre in lockstep with the bar jets
            let q = ph / d;
            let head = (0.35 + q * 0.85).min(1.0);
            let lv = if s <= head && s >= (head - 0.45).max(0.0) { 1.0 } else { 0.0 };
            (lv, cyc)
        }
        Shape::MatrixGrid => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let pair = ((s * 4.5).floor() as i64).min(4);
            let step = ((ph / d) * 4.0).floor() as i64;
            let sub = ((ph / d) * 4.0).fract();
            let on = sub < 0.72 && (pair + step).rem_euclid(3) == 0;
            (if on { 1.0 } else { 0.0 }, cyc)
        }
        Shape::DoubleTap => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let lv = if ph < 0.16 {
                if s <= 0.65 { 1.0 } else { 0.0 }
            } else if ph < 0.24 {
                0.0
            } else if ph < 0.42 {
                if s >= 0.35 { 1.0 } else { 0.0 }
            } else {
                0.0
            };
            (lv, cyc + i64::from(ph >= 0.24))
        }
        Shape::StutterGate => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            // 3-hit industrial gate on beats 1, 2.5, 4 with deep blackout gaps
            let lv = if ph < 0.14 {
                if s <= 0.38 { 1.0 } else { 0.0 }
            } else if (0.375..0.52).contains(&ph) {
                if s >= 0.60 { 1.0 } else { 0.0 }
            } else if (0.75..0.89).contains(&ph) {
                if s >= 0.28 { 1.0 } else { 0.0 }
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::HalfTimeHammer => {
            if !plays(cyc) || ph < 0.50 || ph >= 0.78 {
                return (0.0, cyc);
            }
            // 2-beat dark void -> 1-beat expanding architectural smash
            let q = ((ph - 0.50) / 0.28).clamp(0.0, 1.0);
            let reach = (q * 2.2).min(1.0);
            (if s <= reach { 1.0 } else { 0.0 }, cyc)
        }
        Shape::OddEvenColumns => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let step = (ph * 2.0).floor() as i64;
            let sub = (ph * 2.0).fract();
            if sub >= 0.82 {
                return (0.0, cyc);
            }
            let col = if centred { (s * 4.0).round() as i64 } else { (s * 9.0).round() as i64 };
            let on = (col + step).rem_euclid(2) == 0;
            (if on { 1.0 } else { 0.0 }, cyc + step)
        }
        Shape::CornerStab => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            if centred {
                let hit = ph < 0.24 || (0.50..0.74).contains(&ph);
                return (if hit && s >= 0.64 { 1.0 } else { 0.0 }, cyc + i64::from(ph >= 0.50));
            }
            let lv = if ph < 0.24 {
                if s <= 0.24 { 1.0 } else { 0.0 }
            } else if (0.50..0.74).contains(&ph) {
                if s >= 0.76 { 1.0 } else { 0.0 }
            } else {
                0.0
            };
            (lv, cyc + i64::from(ph >= 0.50))
        }
        Shape::TriadStep => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let zone = ((s * 2.999).floor() as usize).min(2);
            let step = (((ph / d) * 3.0).floor() as usize).min(2);
            let prev = (step + 2) % 3;
            let lv = if zone == step {
                1.0
            } else if zone == prev && fx.tail > 0.0 {
                0.55
            } else {
                0.0
            };
            (lv, cyc)
        }
        Shape::PulseBurst => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            let q = ph / d;
            let dist = (s - q).abs();
            let lv = if dist <= 0.24 { 1.0 - (q * 0.35) } else { 0.0 };
            (lv, cyc)
        }
        Shape::BackbeatSnap => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            let sub = (ph * 2.0).fract();
            if sub >= 0.38 {
                return (0.0, cyc);
            }
            let zone = ((s * 2.999).floor() as i64).min(2);
            let hit = (cyc + (ph * 2.0).floor() as i64).rem_euclid(3);
            let lv = if zone == hit || sub < 0.14 { 1.0 } else { 0.0 };
            (lv, cyc)
        }
        Shape::ConvergeFlash => {
            if !plays(cyc) {
                return (0.0, cyc);
            }
            if ph < 0.68 {
                // Outside-in pinch reaching outer edges 1.0 -> centre 0.0
                let head = 1.0 - ph / 0.68;
                let lv = if (s - head).abs() <= 0.16 { 1.0 } else { 0.0 };
                (lv, cyc)
            } else if ph < 0.86 {
                // Full-rig architectural snap flash
                (1.0, cyc + 1)
            } else {
                (0.0, cyc)
            }
        }
        Shape::ExpandCut => {
            if !plays(cyc) || ph >= d {
                return (0.0, cyc);
            }
            // Centre-out open reaching both outer edges 0..1 then hard blackout cut
            let q = ph / d;
            let reach = if fx.snap {
                (0.35 + q * 0.80).min(1.0)
            } else {
                (0.25 + q * 0.90).min(1.0)
            };
            (if s <= reach { 1.0 } else { 0.0 }, cyc)
        }
        _ => {
            // heads: the brightest of "the head is here now" and "it was here τ beats ago"
            let period = fx.period.max(0.0625) as f64;
            let tail = fx.tail.max(0.0) as f64;
            let half = 0.5 * w;
            let soft = if fx.snap { 0.0 } else { half.max(0.03) };
            let core = |p: f32| {
                let d = (s - p).abs();
                if d <= half {
                    1.0
                } else if soft > 0.0 {
                    (1.0 - (d - half) / soft).max(0.0)
                } else {
                    0.0
                }
            };
            let mut best = 0.0f32;
            let mut best_cyc = cyc;
            if plays(cyc) {
                if let Some(p) = head(fx, ph, w) {
                    best = core(p);
                }
            }
            if tail > 0.0 && best < 1.0 {
                // step so the head moves at most half its size between looks back (≤ 24 of them)
                let speed = match fx.shape {
                    Shape::PingPong => std::f64::consts::PI,
                    Shape::Bounce => 8.0,
                    _ => 2.0 / fx.duty.clamp(0.05, 1.0) as f64,
                } / period
                    * (1u32 << fx.accel.min(3)) as f64;
                let n = ((tail * speed / half.max(0.02) as f64).ceil() as usize).clamp(2, 24);
                let dt = tail / n as f64;
                for k in 1..=n {
                    let fade = if fx.snap {
                        1.0
                    } else {
                        (1.0 - k as f32 / n as f32).powf(1.5)
                    };
                    if fade <= best {
                        break;
                    }
                    let cp = cycles(fx, tb - k as f64 * dt);
                    let c = cp.floor();
                    if !plays(c as i64) {
                        continue;
                    }
                    if let Some(p) = head(fx, (cp - c) as f32, w) {
                        let lv = core(p) * fade;
                        if lv > best {
                            best = lv;
                            best_cyc = c as i64;
                        }
                    }
                }
            }
            (best, best_cyc)
        }
    }
}

/// The level of the row at stage position `x` (what a single-cell fixture there shows).
fn row(fx: &MotionFx, tb: f64, x: f32) -> (f32, i64) {
    if fx.shape == Shape::Groove {
        return groove(fx, tb, x);
    }
    field(fx, tb, coord(fx, x))
}

/// Evaluate at grid beat `beat` for a point of the canvas: `x` across the stage (0..1), `y` up a
/// pixel bar (None = a single-cell fixture, or a whole bar summarised). Returns (colour, level
/// 0..1); `base` is the cue's colour.
pub fn look(fx: &MotionFx, beat: f64, x: f32, y: Option<f32>, base: [f32; 6]) -> ([f32; 6], f32) {
    // the share of the stage in use: outside stays dark
    let sp = fx.spread.clamp(0.05, 1.0);
    let x = if sp < 0.999 {
        let xs = (x - 0.5) / sp + 0.5;
        if !(-0.02..=1.02).contains(&xs) {
            return (base, 0.0);
        }
        xs.clamp(0.0, 1.0)
    } else {
        x.clamp(0.0, 1.0)
    };
    let beats = beat - fx.origin - fx.delay as f64;
    // walking: the picture stands still from kick to kick, and falls with it
    let walks = fx.walk && fx.shape != Shape::Groove;
    let held_at = |b: f64| fx.hold > 0.0 && fx.shape != Shape::Groove && (0.0..fx.hold as f64).contains(&b);
    let held = held_at(beats);
    // the picture at one moment
    let at = |b: f64| -> (f32, i64) {
        let tb = if held_at(b) {
            fx.hold_at as f64
        } else if walks {
            b.floor() + 0.5
        } else {
            b
        };
        match y {
            Some(y) => cell(fx, tb, x, y),
            None if fx.bars == BarMode::Across => row(fx, tb - 0.5 * fx.lag as f64, x),
            None => {
                // a whole bar at once (thumbnails, 8-ch bars): 5 samples including centre y = 0.5
                let (mut sum, mut ci, mut top) = (0.0, 0, -1.0);
                for k in 0..5 {
                    let (l, c) = cell(fx, tb, x, (k as f32 + 0.5) / 5.0);
                    sum += l;
                    if l > top {
                        top = l;
                        ci = c;
                    }
                }
                ((sum / 5.0 * 1.6).min(1.0), ci)
            }
        }
    };
    let g = fx.glide as f64;
    let (lv, ci) = if g <= 0.0 || (held && held_at(beats + 0.5 * g) && held_at(beats - 0.5 * g)) {
        at(beats)
    } else {
        // [glide] the mean of the moments around now, nearer ones counting more: a hard edge becomes a fade and
        // neighbours overlap, on the same beat as before
        let (mut sum, mut ci, mut top) = (0.0, 0, -1.0);
        for (k, w) in GLIDE.iter().enumerate() {
            let q = (k as f64 + 0.5) / GLIDE.len() as f64 - 0.5;
            let (l, c) = at(beats + q * g);
            sum += w * l;
            if w * l > top {
                (top, ci) = (w * l, c);
            }
        }
        (sum.min(1.0), ci)
    };
    let lv = if held {
        if fx.steps.is_empty() { lv } else { lv * (0.72 + 0.28 * kick(fx, beats)) }
    } else if walks {
        lv * (1.0 - 0.8 * (beats - beats.floor()) as f32)
    } else if fx.pump > 0.0 && fx.shape != Shape::Groove {
        // Beat-locked kick pulse rides on the lit moving fixtures themselves (punches up on the beat, ducks slightly between),
        // preserving dark negative space, drop brightness, and spatial travel.
        let p = fx.pump.clamp(0.0, 0.5);
        (lv * ((1.0 - 0.55 * p) + p * kick(fx, beats))).min(1.0)
    } else {
        lv
    };
    let n = fx.colors.len();
    let heads = if fx.wash && n > 1 { n - 1 } else { n };
    let hc = if heads == 0 { base } else { fx.colors[ci.rem_euclid(heads as i64) as usize].to_f() };
    let floor = fx.floor.clamp(0.0, 1.0);
    if floor <= 0.0 {
        return (hc, lv);
    }
    let fc = if fx.wash && n > 1 { fx.colors[n - 1].to_f() } else { hc };
    let (wf, wh) = (floor * (1.0 - lv), lv);
    // white over a hue doesn't mix (red + white is pink): the brighter of the two shows
    if whitish(&fc) != whitish(&hc) {
        return (if wh >= wf { hc } else { fc }, (wf + wh).min(1.0));
    }
    let mut col = [0.0; 6];
    for k in 0..6 {
        col[k] = (fc[k] * wf + hc[k] * wh) / (wf + wh).max(1e-6);
    }
    (col, (wf + wh).min(1.0))
}

/// The kick's envelope at `tb`: 1 on a listed beat, falling to 0 over ¾ of a beat.
fn kick(fx: &MotionFx, tb: f64) -> f32 {
    let b = tb.floor();
    if b < 0.0 {
        return 0.0;
    }
    let b = b as usize;
    let Some(mask) = fx.steps.get(b / 4).or(fx.steps.last()) else { return 0.0 };
    if mask >> (4 * (b % 4)) & 1 == 0 {
        return 0.0;
    }
    (1.0 - (tb.fract() as f32) / 0.75).max(0.0).powi(2)
}

/// White, or a tint close to it (any white in the mix washes a hue out).
fn whitish(c: &[f32; 6]) -> bool {
    let mx = c[0].max(c[1]).max(c[2]).max(c[3]);
    c[0].min(c[1]).min(c[2]) + c[3] > 0.45 * mx && mx > 0.0
}

/// One cell of a pixel bar at stage position `x`, height `y`.
fn cell(fx: &MotionFx, tb: f64, x: f32, y: f32) -> (f32, i64) {
    // Specialized 2D architectural patterns on the 5 vertical pixel bars when per-cell mode is active (zero allocations)
    if fx.bars != BarMode::Across {
        match fx.shape {
            Shape::MatrixGrid => {
                let cp = cycles(fx, tb);
                let cyc = cp.floor() as i64;
                let ph = (cp - cyc as f64) as f32;
                let d = fx.duty.clamp(0.1, 1.0);
                if !plays_slot(fx.slot, cyc) || ph >= d {
                    return (0.0, cyc);
                }
                let row = (y * 16.0).floor() as i64;
                let u = (2.0 * x - 1.0).abs();
                let col_sym = (u * 2.0).round() as i64;
                let step = ((ph / d) * 4.0).floor() as i64;
                let sub = ((ph / d) * 4.0).fract();
                let gate = if fx.snap { sub < 0.72 } else { sub < 0.85 };
                let hit = gate && (row + step * 2 + col_sym).rem_euclid(4) == 0;
                return (if hit { 1.0 } else { 0.0 }, cyc + (row % 2));
            }
            Shape::VerticalJets => {
                let cp = cycles(fx, tb);
                let cyc = cp.floor() as i64;
                let ph = (cp - cyc as f64) as f32;
                let d = fx.duty.clamp(0.1, 1.0);
                if !plays_slot(fx.slot, cyc) || ph >= d {
                    return (0.0, cyc);
                }
                let q = ph / d;
                let yy = if fx.reverse { 1.0 - y } else { y };
                let head = q * 1.15;
                let lv = if yy <= head && yy >= head - 0.35 {
                    if fx.snap { 1.0 } else { (1.0 - (head - yy) / 0.35).max(0.25) }
                } else {
                    0.0
                };
                return (lv, cyc);
            }
            Shape::DiagonalSlash => {
                let cp = cycles(fx, tb);
                let cyc = cp.floor() as i64;
                let ph = (cp - cyc as f64) as f32;
                let d = fx.duty.clamp(0.1, 1.0);
                if !plays_slot(fx.slot, cyc) || ph >= d {
                    return (0.0, cyc);
                }
                let sx = if fx.mirror { (2.0 * x - 1.0).abs() } else if fx.reverse { x } else { 1.0 - x };
                let dir_s = if cyc.rem_euclid(2) == 0 { sx } else { 1.0 - sx };
                let diag = (dir_s * 0.75 + y * 0.25).clamp(0.0, 1.0);
                let pos = ph / d;
                let lv = if (diag - pos).abs() <= 0.14 { 1.0 } else { 0.0 };
                return (lv, cyc);
            }
            Shape::BoothCore => {
                let u = (2.0 * x - 1.0).abs();
                if u > 0.18 {
                    return (0.0, 0);
                }
                // Crisp vertical glyph column on the centre bar only
                let (lv, cyc) = field(fx, tb, u);
                let band = (y - 0.5).abs() <= 0.38;
                return (if band { lv } else { 0.0 }, cyc);
            }
            Shape::SideColumns => {
                let u = (2.0 * x - 1.0).abs();
                if u < 0.52 {
                    return (0.0, 0);
                }
                return row(fx, tb - (fx.lag * y) as f64, x);
            }
            _ => {}
        }
    }
    match fx.bars {
        // the light climbs the bar
        BarMode::Across => row(fx, tb - (fx.lag * y) as f64, x),
        BarMode::Along => {
            // bar after bar: left → right, or from the centre bar out when mirrored
            let across = if fx.mirror || fx.shape.centred() { (2.0 * x - 1.0).abs() } else { x };
            // the bar's own length is the path; a centred shape opens from the middle of the bar
            let s = if fx.shape.centred() {
                coord(fx, y)
            } else if fx.reverse {
                1.0 - y
            } else {
                y
            };
            field(fx, tb - (fx.lag * across) as f64, s)
        }
        BarMode::Graph => {
            let (h, ci) = row(fx, tb, x);
            (((h - y) * 16.0 + 0.5).clamp(0.0, 1.0), ci)
        }
    }
}

/// Stage position of fixture `idx` of `n` in its group when the venue gives none.
pub fn index_x(idx: usize, n: usize) -> f32 {
    if n > 1 {
        idx as f32 / (n - 1) as f32
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 6] = [255.0, 0.0, 0.0, 0.0, 0.0, 0.0];

    fn levels(fx: &MotionFx, beat: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| look(fx, beat, index_x(i, n), None, RED).1).collect()
    }

    fn peak(l: &[f32]) -> usize {
        (0..l.len()).max_by(|&a, &b| l[a].total_cmp(&l[b])).unwrap()
    }

    #[test]
    fn ping_pong_touches_the_walls_on_the_beat() {
        let fx = MotionFx::new(Shape::PingPong, 4.0);
        assert_eq!(peak(&levels(&fx, 0.0, 10)), 0);
        assert_eq!(peak(&levels(&fx, 2.0, 10)), 9);
        assert_eq!(peak(&levels(&fx, 4.0, 10)), 0);
        // eased: slower near the walls than in the middle
        let mid = peak(&levels(&fx, 1.0, 10));
        assert!((4..=5).contains(&mid), "{mid}");
        assert!(peak(&levels(&fx, 0.25, 10)) <= 1);
    }

    #[test]
    fn bounce_lands_on_the_beat_and_rebounds_lower() {
        let mut fx = MotionFx::new(Shape::Bounce, 4.0);
        fx.tail = 0.0;
        for b in [0.0, 2.0, 3.0, 3.5, 4.0] {
            assert_eq!(peak(&levels(&fx, b, 10)), 0, "beat {b}");
        }
        assert_eq!(peak(&levels(&fx, 1.0, 10)), 9);
        let second = peak(&levels(&fx, 2.5, 10));
        assert!((3..=5).contains(&second), "{second}");
        assert!(peak(&levels(&fx, 3.25, 10)) <= 2);
    }

    #[test]
    fn mirrored_shapes_are_symmetric() {
        for shape in Shape::ALL {
            let mut fx = MotionFx::preset(shape);
            fx.mirror = true;
            for k in 0..40 {
                let l = levels(&fx, k as f64 * 0.23, 10);
                for i in 0..5 {
                    assert!((l[i] - l[9 - i]).abs() < 1e-4, "{shape:?} beat {}: {l:?}", k as f64 * 0.23);
                }
            }
        }
    }

    #[test]
    fn a_held_picture_stands_still_then_moves() {
        for shape in Shape::ALL.into_iter().filter(|s| !matches!(s, Shape::Groove | Shape::ColourSweep)) {
            let mut fx = MotionFx::preset(shape);
            (fx.mirror, fx.snap, fx.period) = (true, true, 4.0);
            fx.hold_for(16.0, false);
            let first = levels(&fx, 0.0, 10);
            assert!(first.iter().any(|l| *l > 0.3), "{shape:?} holds a lit picture: {first:?}");
            assert!((1..64).all(|k| levels(&fx, k as f64 * 0.25, 10) == first), "{shape:?} stands still");
            assert!((64..96).any(|k| levels(&fx, k as f64 * 0.25, 10) != first), "{shape:?} moves again");
        }
    }

    #[test]
    fn the_tail_fades_behind_the_head() {
        let mut fx = MotionFx::new(Shape::Comet, 4.0);
        fx.tail = 1.0;
        let l = levels(&fx, 2.0, 10);
        assert!(l[4] > 0.99 && l[3] > 0.2 && l[3] < 1.0 && l[2] < l[3] && l[1] < l[2], "{l:?}");
        assert!(l[7] < 0.01, "nothing ahead of the head: {l:?}");
    }

    #[test]
    fn call_and_answer_take_turns() {
        let mut call = MotionFx::new(Shape::Comet, 4.0);
        call.tail = 0.25;
        call.slot = Slot::First;
        let mut answer = call.clone();
        answer.slot = Slot::Second;
        let lit = |fx: &MotionFx, b: f64| levels(fx, b, 10).iter().cloned().fold(0.0, f32::max) > 0.5;
        assert!(lit(&call, 1.0) && !lit(&answer, 1.0));
        assert!(!lit(&call, 5.5) && lit(&answer, 5.5));
        assert!(lit(&call, 9.0) && !lit(&answer, 9.0));
    }

    #[test]
    fn a_bar_traces_the_bounce_along_its_length() {
        let mut fx = MotionFx::new(Shape::Bounce, 4.0);
        fx.bars = BarMode::Along;
        fx.tail = 0.0;
        let cell = |beat: f64| (0..16).max_by(|&a, &b| look(&fx, beat, 0.5, Some((a as f32 + 0.5) / 16.0), RED).1.total_cmp(&look(&fx, beat, 0.5, Some((b as f32 + 0.5) / 16.0), RED).1)).unwrap();
        assert_eq!(cell(0.0), 0);
        assert!(cell(1.0) >= 14);
        assert!((5..=9).contains(&cell(2.5)), "{}", cell(2.5));
    }

    #[test]
    fn a_roll_accelerates_by_halvings() {
        let mut fx = MotionFx::new(Shape::OutsideIn, 4.0);
        fx.accel = 2;
        fx.span_beats = 32.0;
        assert_eq!(cycles(&fx, 16.0), 4.0);
        assert_eq!(cycles(&fx, 24.0), 8.0);
        assert_eq!(cycles(&fx, 32.0), 16.0);
    }

    #[test]
    fn serde_round_trip_and_short_json() {
        let fx = MotionFx::new(Shape::PingPong, 4.0);
        let j = serde_json::to_string(&crate::show::Effect::Motion(fx.clone())).unwrap();
        assert_eq!(j, r#"{"type":"motion","shape":"ping_pong","period":4.0,"width":0.12,"tail":0.5}"#);
        assert_eq!(serde_json::from_str::<crate::show::Effect>(&j).unwrap(), crate::show::Effect::Motion(fx));
    }

    #[test]
    fn groove_outer_wedges_go_fully_dark() {
        for walk in [false, true] {
            let mut fx = MotionFx::preset(Shape::Groove);
            fx.steps = vec![0x1111]; // beats only, no offbeats
            fx.walk = walk;
            fx.floor = 0.0;
            for k in 0..16 {
                let l = levels(&fx, k as f64 * 0.25, 10);
                assert_eq!(l[0], 0.0, "walk={walk} beat {} leftmost wedge must stay dark: {l:?}", k as f64 * 0.25);
                assert_eq!(l[9], 0.0, "walk={walk} beat {} rightmost wedge must stay dark: {l:?}", k as f64 * 0.25);
            }
        }
    }

    #[test]
    fn snap_mode_has_hard_cutoffs_and_zero_feathering() {
        let mut fx = MotionFx::new(Shape::CentreOut, 2.0);
        fx.snap = true;
        fx.tail = 0.2;
        fx.floor = 0.0;
        for k in 0..32 {
            let l = levels(&fx, k as f64 * 0.125, 10);
            for (i, &v) in l.iter().enumerate() {
                assert!(v == 0.0 || v == 1.0, "snap must hard-gate fixture {i} at beat {}: {l:?}", k as f64 * 0.125);
            }
        }
        let j = serde_json::to_string(&crate::show::Effect::Motion(fx.clone())).unwrap();
        assert!(j.contains("\"snap\":true"), "{j}");
        assert_eq!(serde_json::from_str::<crate::show::Effect>(&j).unwrap(), crate::show::Effect::Motion(fx));
    }

    #[test]
    fn thirty_plus_shapes_round_trip_and_reach_edges() {
        assert!(Shape::ALL.len() >= 30, "got {} shapes", Shape::ALL.len());
        for shape in Shape::ALL {
            let fx = MotionFx::preset(shape);
            assert_eq!(Shape::from_id(shape.id()), Some(shape));
            let j = serde_json::to_string(&crate::show::Effect::Motion(fx.clone())).unwrap();
            assert_eq!(serde_json::from_str::<crate::show::Effect>(&j).unwrap(), crate::show::Effect::Motion(fx));
        }
        // CentreOut, OutsideIn, Comet, CrossX, ScanBeam, PairLadder, PairDrop, ConvergeFlash, ExpandCut
        // all reach outer edges (0 & 9) and never leave outer wedges stuck on across a full cycle.
        for shape in [
            Shape::CentreOut,
            Shape::OutsideIn,
            Shape::Comet,
            Shape::CrossX,
            Shape::ScanBeam,
            Shape::PairLadder,
            Shape::PairDrop,
            Shape::ConvergeFlash,
            Shape::ExpandCut,
        ] {
            for snap in [false, true] {
                let mut fx = MotionFx::preset(shape);
                fx.snap = snap;
                fx.period = 4.0;
                fx.floor = 0.0;
                let samples: Vec<Vec<f32>> = (0..64).map(|k| levels(&fx, k as f64 * 0.0625, 10)).collect();
                let left_peak = samples.iter().map(|l| l[0]).fold(0.0f32, f32::max);
                let right_peak = samples.iter().map(|l| l[9]).fold(0.0f32, f32::max);
                let left_min = samples.iter().map(|l| l[0]).fold(1.0f32, f32::min);
                let right_min = samples.iter().map(|l| l[9]).fold(1.0f32, f32::min);
                assert!(left_peak > 0.8 && right_peak > 0.8, "{shape:?} snap={snap}: edges never lit ({left_peak}, {right_peak})");
                assert!(left_min < 0.05 && right_min < 0.05, "{shape:?} snap={snap}: outer edges stuck on ({left_min}, {right_min})");
            }
        }
    }

    #[test]
    fn snap_continuous_chases_advance_smoothly_at_44hz() {
        let dt_beats = (126.0 / 60.0) / 44.0;
        let transitions = |frames: &[Vec<f32>]| {
            frames
                .windows(2)
                .filter(|w| w[0].iter().zip(&w[1]).any(|(a, b)| (a - b).abs() > 1e-3))
                .count()
        };

        // Unmirrored continuous sweeps on 10 wedges: leading & trailing hard edges sweep smoothly
        // across all 10 wedges (never quantized to 4-5 frozen steps).
        for shape in [
            Shape::PingPong,
            Shape::Comet,
            Shape::CrossX,
            Shape::ScanBeam,
            Shape::DiagonalSlash,
            Shape::Wave,
            Shape::Fill,
        ] {
            let mut fx = MotionFx::preset(shape);
            fx.snap = true;
            fx.period = 4.0;
            fx.floor = 0.0;
            let n = (fx.period as f64 / dt_beats).ceil() as usize;
            let frames: Vec<Vec<f32>> = (0..n).map(|k| levels(&fx, k as f64 * dt_beats, 10)).collect();
            let changes = transitions(&frames);
            assert!(changes >= 10, "{shape:?} snap=true on 10 wedges had only {changes} transitions in 4 beats");
        }

        // Mirrored continuous sweeps on 16-cell pixel bars (BarMode::Along): smooth sub-beat progression
        // across all 16 vertical cells instead of freezing into 4-5 discrete jumps.
        for shape in [
            Shape::CentreOut,
            Shape::OutsideIn,
            Shape::DiagonalSlash,
            Shape::Diamond,
            Shape::ExpandCut,
            Shape::ConvergeFlash,
            Shape::PingPong,
            Shape::Comet,
        ] {
            let mut fx = MotionFx::preset(shape);
            fx.snap = true;
            fx.period = 4.0;
            fx.floor = 0.0;
            fx.bars = BarMode::Along;
            let n = (fx.period as f64 / dt_beats).ceil() as usize;
            let frames: Vec<Vec<f32>> = (0..n)
                .map(|k| {
                    let b = k as f64 * dt_beats;
                    (0..16).map(|c| look(&fx, b, 0.5, Some((c as f32 + 0.5) / 16.0), RED).1).collect()
                })
                .collect();
            let changes = transitions(&frames);
            // ExpandCut is a monotonic mirrored fill starting at reach 0.35 (5 remaining mirrored
            // cell pairs + blackout cut = 6 distinct transitions vs 4 quantized jumps before).
            let min_changes = if shape == Shape::ExpandCut { 6 } else { 10 };
            assert!(
                changes >= min_changes,
                "{shape:?} snap=true on 16-cell bar had only {changes} transitions in 4 beats (need >= {min_changes})"
            );
        }
    }

    /// [glide] Whatever the shape, a gliding move changes no light by more than a fifth of its range in a DMX frame, and
    /// still lights and darkens the stage.
    #[test]
    fn a_gliding_move_never_jumps() {
        let dt = (126.0 / 60.0) / 44.0;
        for shape in Shape::ALL.into_iter().filter(|s| *s != Shape::Groove) {
            for mirror in [false, true] {
                let mut fx = MotionFx::preset(shape);
                (fx.snap, fx.mirror, fx.period, fx.glide) = (true, mirror, 4.0, 0.8);
                let f: Vec<Vec<f32>> = (0..170).map(|k| levels(&fx, k as f64 * dt, 10)).collect();
                let top = f.windows(2).flat_map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (a - b).abs()).collect::<Vec<_>>()).fold(0.0f32, f32::max);
                assert!(top < 0.2, "{shape:?} mirror {mirror} jumps by {top}");
                assert!(f.iter().flatten().any(|l| *l > 0.6), "{shape:?} still lights up");
            }
        }
    }

    /// [glide] Groove lock on a busy bass line swells from note to note: no light jumps.
    #[test]
    fn groove_lock_swells() {
        let dt = (126.0 / 60.0) / 44.0;
        let mut fx = MotionFx::new(Shape::Groove, 4.0);
        (fx.mirror, fx.walk, fx.tail, fx.glide, fx.steps) = (true, true, 1.0, 0.7, vec![5397, 21781]);
        let f: Vec<Vec<f32>> = (0..340).map(|k| levels(&fx, 1.0 + k as f64 * dt, 10)).collect();
        let top = f.windows(2).flat_map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (a - b).abs()).collect::<Vec<_>>()).fold(0.0f32, f32::max);
        assert!(top < 0.2, "jumps by {top}");
        assert!(f.iter().flatten().any(|l| *l > 0.6) && f.iter().flatten().any(|l| *l < 0.1), "and still has a pulse");
    }

    #[test]
    fn colour_sweep_maintains_rhythmic_articulation() {
        let mut fx = MotionFx::preset(Shape::ColourSweep);
        fx.snap = true;
        fx.period = 8.0;
        let lvs: Vec<f32> = (0..64).map(|k| look(&fx, k as f64 * 0.125, 0.5, None, RED).1).collect();
        let mn = lvs.iter().copied().fold(1.0f32, f32::min);
        let mx = lvs.iter().copied().fold(0.0f32, f32::max);
        assert!(mx - mn > 0.4, "ColourSweep must articulate rhythmically, not hold flat ({mn}..{mx})");
    }
}
