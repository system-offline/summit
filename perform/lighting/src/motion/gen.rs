//! [motion] The generator's side: which move plays where, and why (LIGHTING_MOTION.md › Direction).
//!
//! One **kit** per track, picked from the motif's shape, the track's pulse and the seed: a move
//! for the grooves, a bigger one for the drops, a second one for answers and later drops, a calm
//! one for the quiet parts. The motif stays the track's home look; the kit plays around it:
//!
//! | section (the motif's variation) | what moves |
//! |---|---|
//! | intro / interlude / breakdown / outro (sparse, afterimage, resolve) | the calm move, slow: a wave drawn in heights on the bars, a fill & drain, a slow ping-pong |
//! | verse / groove | the groove move a bar there and back, the bars lighting as it passes; other phrases: call & response (wedges call, bars answer), a colour sweep, or the motif |
//! | build (develop) | the roll: sweeps closing in, 1 bar → ½ → ¼ → ⅛, the lit width opening with them |
//! | first drop (statement) | the drop move twice as fast on the full rig, its mirror in the next phrase, then the second move |
//! | later drops (escalated) | the second move first, faster, two head colours |
//!
//! Wedges and bars always get the same move from the same origin (one picture); the bars draw it
//! their way (`BarMode`). Every phrase with a move is a lane in the show (`motion_<id>`), named in
//! the section's why. `MotionParams.off` switches single moves off; `mode: "off"` gives the show
//! exactly as it was before this module.

use serde::{Deserialize, Serialize};

use super::{BarMode, MotionFx, Shape, Slot};
use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::motif::{Motif, Profile, Pulse, VarKind, Variation};
use crate::show::{Color, Cue, Effect, SectionKind};

/// `GenParams.motion` (the Generate sheet's Motion row).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MotionParams {
    /// "auto" (default): moves across wedges + bars, placed from the music; "off": none (the
    /// show as generated before the motion vocabulary existed).
    pub mode: String,
    /// Move ids switched off (`Move::id`): the others cover for them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
}

impl Default for MotionParams {
    fn default() -> Self {
        MotionParams { mode: "auto".into(), off: vec![] }
    }
}

impl MotionParams {
    pub fn off() -> MotionParams {
        MotionParams { mode: "off".into(), off: vec![] }
    }
    pub fn is_off(&self) -> bool {
        self.mode == "off"
    }
}

/// A move: what the user sees named in the timeline and can switch off.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    PingPong,
    Bounce,
    Comet,
    CentreOut,
    OutsideIn,
    Wave,
    Mirror,
    Fill,
    Answer,
    Roll,
    ColourSweep,
    Groove,
}

impl Move {
    pub const ALL: [Move; 12] = [Move::PingPong, Move::Bounce, Move::Comet, Move::CentreOut, Move::OutsideIn, Move::Wave, Move::Mirror, Move::Fill, Move::Answer, Move::Roll, Move::ColourSweep, Move::Groove];

    pub fn id(self) -> &'static str {
        match self {
            Move::PingPong => "ping_pong",
            Move::Bounce => "bounce",
            Move::Comet => "comet",
            Move::CentreOut => "centre_out",
            Move::OutsideIn => "outside_in",
            Move::Wave => "wave",
            Move::Mirror => "mirror",
            Move::Fill => "fill",
            Move::Answer => "answer",
            Move::Roll => "roll",
            Move::ColourSweep => "colour_sweep",
            Move::Groove => "groove",
        }
    }

    pub fn from_id(s: &str) -> Option<Move> {
        Move::ALL.iter().copied().find(|m| m.id() == s)
    }

    /// The lane id in `Show::blocks`.
    pub fn lane(self) -> String {
        format!("motion_{}", self.id())
    }

    /// (EN, JA).
    /// [looks] What it looks like from the floor: chevrons, diagonals, blocks of light or alternating halves.
    pub fn picture(self) -> u8 {
        match self {
            Move::CentreOut => 0,
            Move::PingPong | Move::Comet => 1,
            Move::Fill | Move::ColourSweep => 2,
            Move::Bounce => 3,
            Move::Answer => 4,
            Move::Groove => 5,
            Move::Roll => 6,
            Move::Wave => 7,
            Move::OutsideIn => 8,
            Move::Mirror => 9,
        }
    }
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Move::PingPong => ("Ping-pong sweep", "往復スイープ"),
            Move::Bounce => ("Bounce", "バウンド"),
            Move::Comet => ("Comet", "コメット"),
            Move::CentreOut => ("Centre out", "中央から外へ"),
            Move::OutsideIn => ("Outside in", "外から中央へ"),
            Move::Wave => ("Wave", "ウェーブ"),
            Move::Mirror => ("Pincer sweep", "挟み込みスイープ"),
            Move::Fill => ("Fill & drain", "満ち引き"),
            Move::Answer => ("Call & response", "コール＆レスポンス"),
            Move::Roll => ("Roll into the drop", "ドロップへのロール"),
            Move::ColourSweep => ("Colour sweep", "カラースイープ"),
            Move::Groove => ("Groove lock", "グルーヴロック"),
        }
    }

    /// One-liner (EN, JA).
    pub fn about(self) -> (&'static str, &'static str) {
        match self {
            Move::PingPong => ("A light sweeps across the wedges and back, easing into the turns; each bar lights as it passes, bottom to top", "光がウェッジを端から端へ往復し、折り返しで緩む。通過に合わせて各バーが下から上へ点く"),
            Move::Bounce => ("Two balls of light bounce symmetrically from the centre (or in from the edges), landing on the beat, each rebound lower; the bars show their height", "二つの光の玉が中央から左右対称に（または両端から内へ）弾み、拍に着地して次第に低くなる。バーはその高さを描く"),
            Move::Comet => ("A light crosses the stage one way with a fading tail, wedges and bars together", "尾を引く光がステージを一方向に横切る。ウェッジとバーが一緒に"),
            Move::CentreOut => ("Two lights burst from the centre wedges to the edges; every bar opens from its middle, the centre bar first", "中央のウェッジから両端へ光が弾け、各バーは中央から開く（中央のバーから順に）"),
            Move::OutsideIn => ("Two lights close in from the outer wedges onto the centre; the bars close onto their middle", "外側のウェッジから中央へ光が閉じ、バーも中央へ閉じる"),
            Move::Wave => ("A wave of brightness rolls across the wedges; the bars draw it as rising and falling levels", "明るさの波がウェッジを流れ、バーはそれを上下するレベルで描く"),
            Move::Mirror => ("Two mirrored lights sweep from the edges to the centre and back out; the bars follow", "鏡像の 2 つの光が端から中央へ、また外へ。バーが追う"),
            Move::Fill => ("The wedges fill up across the stage and drain again; the bars fill bottom to top with them", "ウェッジがステージを満たしては引き、バーも一緒に下から上へ満ちる"),
            Move::Answer => ("The wedges sweep, then the bars answer with the same sweep", "ウェッジがスイープし、バーが同じ動きで応える"),
            Move::Roll => ("Builds: sweeps close in faster and faster (1 bar → ⅛) while the lit width opens", "ビルド：スイープが次第に速く（1 小節 → ⅛）閉じ、点灯幅が広がる"),
            Move::Groove => ("Plays the track's own kick and bass: the middle wedges hit the beats, the outer ones the notes between, the bars answer in the gaps", "曲自身のキックとベースを光で弾く：中央のウェッジが拍、外側がその間の音、バーは隙間で応える"),
            Move::ColourSweep => ("The next colour wipes across the whole rig, then back", "次の色がリグ全体を拭うように広がり、また戻る"),
        }
    }
}

/// The moves for the UI: id, lane id, names, about.
#[derive(Serialize, Clone, Debug)]
pub struct MoveInfo {
    pub id: &'static str,
    pub lane: String,
    pub name: &'static str,
    pub name_ja: &'static str,
    pub about: &'static str,
    pub about_ja: &'static str,
}

pub fn catalog() -> Vec<MoveInfo> {
    Move::ALL
        .iter()
        .map(|m| {
            let ((name, name_ja), (about, about_ja)) = (m.name(), m.about());
            MoveInfo { id: m.id(), lane: m.lane(), name, name_ja, about, about_ja }
        })
        .collect()
}

// ------------------------------------------------------------------ the kit

/// One phrase of a section, as the generator sees it.
pub struct PhraseIn<'a> {
    pub si: usize,
    /// Phrase index in the section, of `n`.
    pub ci: usize,
    pub n: usize,
    pub kind: SectionKind,
    pub var: &'a Variation,
    /// Show beats (bar lines).
    pub start: f64,
    pub end: f64,
    /// [main, contrast, accent]; black = that part stays dark.
    pub pal: [Color; 3],
    pub has_kick: bool,
    /// 0..1 loudness of the phrase within the track.
    pub energy: f32,
    /// [looks] The moves of the section before.
    pub before: &'a [Move],
}

/// What a phrase gets: cues for the wedges and the bars (their `intensity` / `intensity_to` are
/// base levels: the generator applies energy following and the master), and the lane.
pub struct Phrase {
    pub mv: Move,
    pub wedges: Vec<Cue>,
    pub bars: Vec<Cue>,
    pub why: String,
    /// The bars are offered to the pixel patterns first: `bars` go in only where none took the
    /// phrase ([`finish`]). (A track whose own look alternates comes home this way: the wedges
    /// keep moving, the bars get their pixel pattern.)
    pub bars_free: bool,
}

/// The track's moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub groove: Option<Move>,
    pub drop: Option<Move>,
    pub second: Option<Move>,
    pub calm: Option<Move>,
}

/// How far the floor under a drop's moving light jumps on each kick.
pub const PUMP: f32 = 0.5;

pub struct Director {
    pub kit: Kit,
    seed: u64,
    /// Share of the phrases that get a move (the rest keep the motif's own look).
    share: f32,
    /// Beats of one groove cycle (a bar; two for half-time and very fast tracks).
    base: f32,
    chase_speed: f32,
    shape: crate::motif::Shape,
    /// The motif's own look alternates two colours across neighbours.
    alternating: bool,
    on: Vec<Move>,
    /// "motion kit: ping-pong sweep in the grooves, bounce on the drops, …" (show notes).
    pub why: String,
    /// [energy] the profile the moves are emitted with (the kit above is the High show's either way).
    en: crate::energy::Energy,
    /// Pixel effects Off: each bar lights as one colour (moves pass across the bars, never along or
    /// graphed on their pixels). The user turned pixel effects off and still saw moves drawn per pixel.
    whole_bars: bool,
    /// The track's low-end strikes and its other onsets, one flag per 16th from show beat 0.
    low: Vec<bool>,
    /// [flash] 16ths between two strikes of one light, so none of them flashes over three times a second.
    gap: i32,
    /// [flash] One hit a beat is all the flash limit lets through at this tempo.
    once: bool,
    high: Vec<bool>,
}

fn h01(seed: u64, a: u64, b: u64) -> f32 {
    (crate::seeds::mix(seed ^ a.wrapping_mul(0x9E37_79B9), b) >> 40) as f32 / (1u64 << 24) as f32
}

fn pick(pool: &[(Move, f32)], on: &[Move], not: &[Option<Move>], seed: u64, salt: u64) -> Option<Move> {
    let usable = |strict: bool| -> Vec<(Move, f32)> { pool.iter().copied().filter(|(m, w)| *w > 0.0 && on.contains(m) && (!strict || !not.contains(&Some(*m)))).collect() };
    let mut v = usable(true);
    if v.is_empty() {
        v = usable(false);
    }
    if v.is_empty() {
        return None;
    }
    let tot: f32 = v.iter().map(|x| x.1).sum();
    let mut r = h01(seed, salt, 1) * tot;
    for (m, w) in &v {
        if r < *w {
            return Some(*m);
        }
        r -= w;
    }
    Some(v[v.len() - 1].0)
}

/// How late the detected kicks sit after the grid's beats (s, 0–60 ms: the detector fires on the body of a
/// kick, not its edge). Unallowed for, a 50 ms lag puts every kick on the next 16th.
fn onset_lag(a: &Analysis) -> f64 {
    let beat = 60.0 / a.bpm.max(1.0);
    let on = |lag: f64| {
        a.kicks.iter().filter(|t| {
            let x = (**t - a.beat_offset_ms / 1000.0 - lag + 0.5 * beat).rem_euclid(beat) - 0.5 * beat;
            x.abs() < 0.02
        }).count()
    };
    (0..=12).map(|k| k as f64 * 0.005).map(|l| (l, on(l))).fold((0.0, 0), |b, x| if x.1 > b.1 { x } else { b }).0
}

/// Onset times (s) on the show's 16ths, from beat 0.
fn sixteenths(a: &Analysis, times: &[f64], lag: f64) -> Vec<bool> {
    let step = 15.0 / a.bpm.max(1.0);
    let mut v = vec![false; ((a.duration - a.beat_offset_ms / 1000.0) / step).clamp(0.0, 200_000.0) as usize + 1];
    for t in times {
        let i = ((t - lag - a.beat_offset_ms / 1000.0) / step).round();
        if i >= 0.0 && (i as usize) < v.len() {
            v[i as usize] = true;
        }
    }
    v
}

/// A phrase's rhythm: per bar the 16ths struck. The pattern most bars share stands in for each bar (the
/// detector misses notes), but a bar that drops out keeps its own silence, and every fourth its own fill.
fn bar_masks(v: &[bool], start: f64, end: f64) -> Vec<u16> {
    let s0 = (start * 4.0).round() as i64;
    let nb = (((end - start) / 4.0).round() as usize).clamp(1, 64);
    let own: Vec<u16> = (0..nb).map(|b| (0..16).filter(|k| usize::try_from(s0 + (b * 16 + k) as i64).ok().and_then(|i| v.get(i)).copied().unwrap_or(false)).fold(0, |m, k| m | 1 << k)).collect();
    let mut shared: u16 = (0..16).filter(|k| 2 * own.iter().filter(|m| **m >> k & 1 == 1).count() >= nb).fold(0, |m, k| m | 1 << k);
    if shared.count_ones() > 9 {
        shared &= 0x5555; // running 16ths: the 8ths carry it (faster is a strobe)
    }
    own.iter()
        .enumerate()
        .map(|(b, &m)| {
            if 2 * (m & shared).count_ones() < shared.count_ones() {
                m & 0x5555
            } else if b % 4 == 3 {
                shared | m & 0x5555
            } else {
                shared
            }
        })
        .collect()
}

impl Director {
    /// None = no moves (Motion off, Movement near 0, a wash motif, or every move switched off).
    pub fn new(a: &Analysis, p: &GenParams, m: &Motif, prof: &Profile) -> Option<Director> {
        if p.motion.is_off() || p.movement < 0.15 || m.family == crate::motif::Family::Wash {
            return None;
        }
        let on: Vec<Move> = Move::ALL.iter().copied().filter(|mv| !p.motion.off.iter().any(|o| o == mv.id())).collect();
        if on.is_empty() {
            return None;
        }
        let seed = crate::seeds::stream(p, crate::seeds::MOTION) ^ a.track_id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        use crate::motif::Shape as S;
        let half = prof.pulse == Pulse::HalfTime;
        let driving = prof.pulse == Pulse::Driving;
        // the travelling moves that agree with the motif's shape
        let travel: Vec<(Move, f32)> = match m.shape {
            S::Linear => vec![(Move::PingPong, 1.0 + 0.3 * half as u8 as f32), (Move::Comet, 0.7 + 0.5 * driving as u8 as f32)],
            S::CentreOut => vec![(Move::CentreOut, 1.0), (Move::Mirror, 0.8)],
            S::EdgesIn => vec![(Move::OutsideIn, 1.0), (Move::Mirror, 0.9), (Move::PingPong, 0.4)],
        };
        let big: Vec<(Move, f32)> = match m.shape {
            S::Linear => vec![(Move::PingPong, 0.8), (Move::Comet, 0.6 + 0.4 * driving as u8 as f32), (Move::CentreOut, 0.5)],
            S::CentreOut => vec![(Move::CentreOut, 1.0), (Move::Mirror, 0.6)],
            S::EdgesIn => vec![(Move::OutsideIn, 0.9), (Move::Mirror, 0.8)],
        };
        let calm_pool = [(Move::Wave, 1.0), (Move::Fill, 0.8), (Move::PingPong, 0.5), (Move::Mirror, 0.4)];
        let any: Vec<(Move, f32)> = [Move::PingPong, Move::Mirror, Move::Comet, Move::CentreOut, Move::OutsideIn, Move::Bounce].iter().map(|m| (*m, if *m == Move::Bounce { 0.3 } else { 1.0 })).collect();
        // with the sweeps (and bounce) switched off, the waves carry the grooves and drops
        let soft = [(Move::Wave, 1.0), (Move::Fill, 0.8)];
        let groove = pick(&travel, &on, &[], seed, 1).or_else(|| pick(&any, &on, &[], seed, 1)).or_else(|| pick(&soft, &on, &[], seed, 1));
        let drop = pick(&big, &on, &[groove], seed, 2).or_else(|| pick(&any, &on, &[groove], seed, 2)).or_else(|| pick(&soft, &on, &[groove], seed, 2));
        let mut rest = travel.clone();
        rest.extend(big.iter().copied());
        // widen the answer pool, or a small kit leaves only the bounce for the answer
        rest.extend(any.iter().map(|(m, w)| (*m, 0.5 * w)));
        // the bounce is an accent, not a staple: only as the occasional answer
        rest.push((Move::Bounce, 0.4));
        let second = pick(&rest, &on, &[groove, drop], seed, 3).or_else(|| pick(&any, &on, &[drop], seed, 3));
        let calm = pick(&calm_pool, &on, &[groove], seed, 4);
        let kit = Kit { groove, drop, second, calm };
        if kit.groove.is_none() && kit.drop.is_none() && kit.calm.is_none() && !on.contains(&Move::Roll) && !on.contains(&Move::Answer) && !on.contains(&Move::ColourSweep) {
            return None;
        }
        let mv = p.movement.clamp(0.0, 1.0);
        let alternating = matches!(m.family, crate::motif::Family::Chase | crate::motif::Family::Alternate);
        let nm = |x: Option<Move>| x.map(|m| m.name().0.to_lowercase()).unwrap_or_else(|| "the motif".into());
        let why = format!("motion kit: {} in the grooves, {} on the drops, {} as the answer, {} in the quiet parts", nm(kit.groove), nm(kit.drop), nm(kit.second), nm(kit.calm));
        let en = p.energy.profile(); // [energy] ×1 at High
        let lag = onset_lag(a);
        Some(Director {
            whole_bars: p.spatial.pixel_fx == "off",
            low: sixteenths(a, &a.kicks, lag),
            gap: if p.once_a_beat(a.bpm) { 4 } else { (0.35 * a.bpm.max(1.0) as f32 / 15.0).ceil() as i32 },
            once: p.once_a_beat(a.bpm),
            high: sixteenths(a, &a.onsets, lag),
            en,
            kit,
            seed,
            share: (0.3 + 0.7 * mv + if alternating { 0.15 } else { 0.0 }).clamp(0.0, if alternating { 0.95 } else { 0.85 }) * en.motion_share,
            base: (if half || a.bpm > 150.0 { 8.0 } else { 4.0 }) * en.period,
            chase_speed: p.chase_speed.clamp(0.25, 4.0),
            shape: m.shape,
            alternating,
            on,
            why,
        })
    }

    /// A director without a track (close-ups, the gallery): every move on, a bar per cycle.
    pub fn demo(shape: crate::motif::Shape) -> Director {
        Director { kit: Kit { groove: None, drop: None, second: None, calm: None }, seed: 1, share: 1.0, base: 4.0, chase_speed: 1.0, shape, alternating: false, on: Move::ALL.to_vec(), why: String::new(), en: crate::energy::Energy::HIGH, whole_bars: false, low: vec![], high: vec![], gap: 3, once: false }
    }

    /// One move over [start, end) as (wedge cue, bar cue), the way a section of `kind` plays it.
    pub fn demo_cues(&self, mv: Move, kind: VarKind, pal: [Color; 3], start: f64, end: f64, rev: bool) -> (Vec<Cue>, Vec<Cue>, String) {
        let var = crate::motif::demo_variation(kind);
        let x = PhraseIn { si: 0, ci: 0, n: 1, kind: SectionKind::Drop, var: &var, start, end, pal, has_kick: true, energy: 1.0, before: &[] };
        let ph = self.build(mv, kind == VarKind::Escalated, rev, &x);
        (ph.wedges, ph.bars, ph.why)
    }

    /// The low end of a phrase, and the bars' answer: the other onsets that fall in its gaps (at least an
    /// 8th apart; the off-beat 8ths when there are none).
    fn rhythm(&self, start: f64, end: f64) -> (Vec<u16>, Vec<u16>) {
        if self.low.is_empty() {
            return (vec![0x2491], vec![0x4444 & !0x2491]); // close-ups: 0, 4, 7, 10, 13
        }
        let low = bar_masks(&self.low, start, end);
        let high = bar_masks(&self.high, start, end);
        let answer = low
            .iter()
            .zip(&high)
            .map(|(&l, &h)| {
                let thin = |m: u16| {
                    let mut last = -2i32;
                    (0..16).filter(|k| m >> k & 1 == 1 && *k as i32 - last >= 2 && { last = *k as i32; true }).fold(0u16, |a, k| a | 1 << k)
                };
                let m = thin(h & !l);
                if h == 0 {
                    0
                } else if m.count_ones() >= 2 {
                    m
                } else {
                    0x4444 & !l
                }
            })
            .collect();
        // the wedges: every beat (the middle ones), and between them what the outer ones can play without a flicker
        let mut last = -16i32;
        let low = low
            .iter()
            .enumerate()
            .map(|(b, &m)| (0..16).filter(|k| m >> k & 1 == 1).filter(|k| k % 4 == 0 || { let i = b as i32 * 16 + k; i - last >= self.gap && { last = i; true } }).fold(0u16, |a, k| a | 1 << k))
            .collect();
        (low, answer)
    }

    /// How a phrase's low end moves: None = nothing to play (under two strikes a bar), else the notes per bar
    /// off the beat (four-on-the-floor = 0).
    fn syncopation(&self, x: &PhraseIn) -> Option<f32> {
        if self.low.is_empty() || !x.has_kick {
            return None;
        }
        let m = bar_masks(&self.low, x.start, x.end);
        let n = m.len() as f32;
        let all = m.iter().map(|b| b.count_ones()).sum::<u32>() as f32 / n;
        (all >= 2.0).then(|| m.iter().map(|b| (b & !0x1111).count_ones()).sum::<u32>() as f32 / n)
    }

    fn has(&self, m: Move) -> bool {
        self.on.contains(&m)
    }

    /// A period in beats under Chase speed, on musical values, not below `min`.
    fn quant(&self, beats: f32, min: f32) -> f32 {
        let x = beats / self.chase_speed;
        let q = [0.5f32, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
        q.iter().copied().filter(|v| *v >= min).min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(min)
    }

    /// The move for a phrase (None = the motif's own look), with (faster, the other way, bars free).
    fn choose(&self, x: &PhraseIn) -> Option<(Move, bool, bool, bool)> {
        let v = x.var;
        // repeated material gets its earlier section's choices again
        let key = v.repeats.unwrap_or(x.si) as u64;
        let r = h01(self.seed, 0x100 + key, x.ci as u64);
        let odd = x.ci % 2 == 1;
        // the motif's own look comes home in some phrases (rarely when it is an alternation); the
        // generic pixel patterns play on the bars there
        let home = |share: f32| !self.alternating && r < share;
        // … an alternating motif comes home on the bars only: the wedges keep a move
        let free = self.alternating;
        let or = |a: Option<Move>, b: Option<Move>| a.or(b);
        let two_colours = x.pal[1] != Color::BLACK && x.pal[1] != x.pal[0] || x.pal[2] != Color::BLACK && x.pal[2] != x.pal[0];
        let k = &self.kit;
        let groove = if self.has(Move::Groove) { self.syncopation(x) } else { None };
        let pickd = match v.kind {
            VarKind::Dark => None,
            VarKind::Sparse | VarKind::Afterimage | VarKind::Resolve => {
                if r > self.share + 0.1 {
                    None
                } else {
                    or(k.calm, k.groove).map(|m| (m, false, odd, false))
                }
            }
            VarKind::Groove => {
                if !x.has_kick && x.energy < 0.45 {
                    return if r > self.share { None } else { or(k.calm, k.groove).map(|m| (m, false, odd, false)) };
                }
                match x.ci % 4 {
                    0 => or(k.groove, k.second).map(|m| (m, false, false, false)),
                    1 => {
                        if home(0.6) {
                            None
                        } else if self.has(Move::Answer) {
                            Some((Move::Answer, false, false, false))
                        } else {
                            or(k.second, k.groove).map(|m| (m, false, true, free))
                        }
                    }
                    2 => or(k.groove, k.second).map(|m| (m, false, true, false)),
                    _ => {
                        if home(0.4) {
                            None
                        } else if self.has(Move::ColourSweep) && two_colours {
                            Some((Move::ColourSweep, false, false, false))
                        } else {
                            or(k.second, k.groove).map(|m| (m, false, false, false))
                        }
                    }
                }
            }
            VarKind::Develop => {
                if self.has(Move::Roll) {
                    Some((Move::Roll, false, false, false))
                } else {
                    or(k.groove, k.second).map(|m| (m, false, false, false))
                }
            }
            // the track's own rhythm: a syncopated bass line opens the drop, a straight one answers the move
            VarKind::Statement if groove.is_some_and(|s| x.ci % 4 == usize::from(s < 1.5)) => Some((Move::Groove, false, false, false)),
            VarKind::Escalated if groove.is_some_and(|s| x.ci % 4 == 2 || s >= 1.5 && x.ci % 4 == 0) => Some((Move::Groove, true, false, false)),
            VarKind::Statement => match x.ci % 4 {
                0 => or(k.drop, k.groove).map(|m| (m, false, false, false)),
                1 => or(k.drop, k.groove).map(|m| (m, false, true, false)),
                2 => {
                    if home(1.0) {
                        None
                    } else {
                        or(k.second, k.drop).map(|m| (m, false, false, free))
                    }
                }
                _ => or(k.second, k.drop).map(|m| (m, false, true, false)),
            },
            VarKind::Escalated => match x.ci % 4 {
                0 => or(k.second, k.drop).map(|m| (m, true, false, false)),
                1 => or(k.drop, k.second).map(|m| (m, true, false, false)),
                2 => {
                    if home(1.0) {
                        None
                    } else {
                        or(k.second, k.drop).map(|m| (m, true, true, free))
                    }
                }
                _ => or(k.drop, k.second).map(|m| (m, true, true, false)),
            },
        };
        // [energy] Low: a peak plays the groove move (not the drop move), never doubled; a build
        // plays it too (no roll), and the swell is in its level
        let pickd = if self.en.calm_peaks {
            match v.kind {
                VarKind::Statement | VarKind::Escalated => {
                    if odd && home(1.0) {
                        None
                    } else {
                        or(k.groove, k.calm).or(k.drop).map(|m| (m, false, x.ci % 4 >= 2, false))
                    }
                }
                VarKind::Develop => or(k.calm, k.groove).map(|m| (m, false, false, false)),
                _ => pickd,
            }
        } else {
            pickd
        };
        // [looks] a section never wears its neighbour's picture: the same family of move gives way to another
        let pickd = pickd.map(|(m, fast, rev, free)| (self.unlike(m, x), fast, rev, free));
        // Movement: fewer phrases move at low settings (a section's first phrase always states its move)
        let (m, fast, rev, free) = pickd?;
        let first = x.ci == 0 && matches!(v.kind, VarKind::Statement | VarKind::Escalated | VarKind::Develop);
        if !first && h01(self.seed, 0x200 + key, x.ci as u64) > self.share {
            return None;
        }
        Some((m, fast, rev, free))
    }

    /// `m`, or, when the section before was full of moves that look like it, one that does not.
    fn unlike(&self, m: Move, x: &PhraseIn) -> Move {
        if matches!(m, Move::Groove | Move::Roll) || !x.before.iter().any(|b| b.picture() == m.picture()) {
            return m;
        }
        let pool: &[Move] = match x.var.kind {
            VarKind::Statement | VarKind::Escalated => &[Move::PingPong, Move::Comet, Move::OutsideIn, Move::CentreOut, Move::Answer],
            _ => &[Move::PingPong, Move::Fill, Move::Wave, Move::Mirror, Move::Answer],
        };
        let key = x.var.repeats.unwrap_or(x.si) as u64;
        pool.iter()
            .copied()
            .filter(|c| self.has(*c) && !x.before.iter().any(|b| b.picture() == c.picture()))
            .max_by(|p, q| h01(self.seed, 0x300 + key, *p as u64).total_cmp(&h01(self.seed, 0x300 + key, *q as u64)))
            .unwrap_or(m)
    }

    /// The cues of a phrase (None = keep the motif's own look).
    pub fn phrase(&self, x: &PhraseIn) -> Option<Phrase> {
        let (mv, fast, rev, free) = self.choose(x)?;
        if x.end - x.start < 4.0 {
            return None;
        }
        let mut ph = self.build(mv, fast, rev, x);
        ph.bars_free = free;
        Some(ph)
    }

    fn build(&self, mv: Move, fast: bool, rev: bool, x: &PhraseIn) -> Phrase {
        let v = x.var;
        let n = x.n.max(1) as f32;
        let lerp = |q: (f32, f32), f: f32| q.0 + (q.1 - q.0) * f.clamp(0.0, 1.0);
        // a build is cut in two (on a bar line) so the roll steps twice per phrase
        let parts: Vec<(f64, f64)> = if mv == Move::Roll && x.end - x.start >= 16.0 {
            let h = x.start + ((x.end - x.start) / 8.0).round() * 4.0;
            vec![(x.start, h), (h, x.end)]
        } else {
            vec![(x.start, x.end)]
        };
        let np = parts.len() as f32;
        let mut wedges = vec![];
        let mut bars = vec![];
        let mut why = String::new();
        for (k, &(a0, a1)) in parts.iter().enumerate() {
            let f0 = (x.ci as f32 + k as f32 / np) / n;
            let f1 = (x.ci as f32 + (k as f32 + 1.0) / np) / n;
            let fm = 0.5 * (f0 + f1);
            let (wfx, bfx, text) = self.realise(mv, x, fast, rev, a0, a1, f0, f1);
            if k == 0 {
                why = text;
            }
            let ramps = matches!(v.kind, VarKind::Develop | VarKind::Resolve);
            let wl = lerp(v.intensity, if ramps { f0 } else { fm });
            let mut w = Cue { start: a0, end: a1, color: x.pal[0], intensity: wl, effect: Some(Effect::Motion(wfx)), ..Default::default() };
            // Peak drops keep the 5 vertical bars participating with the wedges; quiet verses/breaks stay free to silence them.
            let bl = if matches!(v.kind, VarKind::Statement | VarKind::Escalated) { v.bars.max(0.85 * wl) } else { v.bars };
            let bc = bfx.colors.first().copied().unwrap_or(x.pal[0]);
            let mut b = Cue { start: a0, end: a1, color: bc, intensity: bl, effect: Some(Effect::Motion(bfx)), ..Default::default() };
            if ramps {
                w.intensity_to = Some(lerp(v.intensity, f1));
                b.intensity_to = Some(v.bars);
            }
            if matches!(v.kind, VarKind::Afterimage | VarKind::Sparse) && x.ci == 0 && k == 0 {
                w.fade_in = ((a1 - a0) / 4.0).min(8.0);
                b.fade_in = w.fade_in;
            }
            wedges.push(w);
            bars.push(b);
        }
        Phrase { mv, wedges, bars, why, bars_free: false }
    }

    /// (wedge view, bar view, why) of a move over [a0, a1), `f0..f1` = where that sits in its section.
    #[allow(clippy::too_many_arguments)]
    fn realise(&self, mv: Move, x: &PhraseIn, fast: bool, rev: bool, a0: f64, a1: f64, f0: f32, f1: f32) -> (MotionFx, MotionFx, String) {
        use crate::motif::Shape as S;
        let v = x.var;
        let [main, k, acc] = x.pal;
        let peak = matches!(v.kind, VarKind::Statement | VarKind::Escalated) && !self.en.calm_peaks; // [energy]
        let calm = matches!(v.kind, VarKind::Sparse | VarKind::Afterimage | VarKind::Resolve) || (v.kind == VarKind::Groove && !x.has_kick && x.energy < 0.45);
        let slow = matches!(v.kind, VarKind::Afterimage | VarKind::Resolve);
        let centred = self.shape != S::Linear;
        let inward = self.shape == S::EdgesIn;
        let p0 = self.base * if fast { 0.5 } else { 1.0 };
        let mut f;
        let (mode, lagk): (BarMode, f32);
        let text: String;
        let beats = |p: f32| -> String {
            if p >= 8.0 {
                format!("{} bars", (p / 4.0).round())
            } else if p >= 4.0 {
                "a bar".into()
            } else if p >= 2.0 {
                "two beats".into()
            } else if p >= 1.0 {
                "a beat".into()
            } else {
                "half a beat".into()
            }
        };
        // "every bar", "every two beats", "every 2 bars"
        let every = |p: f32| -> String { format!("every {}", beats(p).trim_start_matches("a ")) };
        match mv {
            Move::PingPong | Move::Mirror => {
                f = MotionFx::preset(Shape::PingPong);
                f.period = self.quant(if calm { p0 * if slow { 4.0 } else { 2.0 } } else if peak { p0 / 2.0 } else { p0 }, 2.0);
                f.mirror = mv == Move::Mirror;
                f.reverse = rev ^ (mv == Move::Mirror && self.shape != S::CentreOut); // a mirror sweep starts at the edges (at the centre for a centre-out motif)
                f.tail = if peak { (0.08 * f.period).clamp(0.0, 0.25) } else { (0.18 * f.period).clamp(0.3, 1.5) };
                f.snap = peak;
                f.width = if calm { 0.2 } else { 0.14 };
                (mode, lagk) = (BarMode::Across, 0.125);
                text = if mv == Move::Mirror {
                    format!("pincer sweep: two lights between the edges and the centre, there and back in {}; the bars light as they pass, bottom to top", beats(f.period))
                } else {
                    format!("ping-pong sweep: a light across the wedges and back in {}, easing into the turns; each bar lights as it passes, bottom to top", beats(f.period))
                };
            }
            Move::Comet => {
                f = MotionFx::preset(Shape::Comet);
                f.period = self.quant(if calm { p0 } else if peak { p0 / 4.0 } else { p0 / 2.0 }, 1.0);
                f.reverse = rev;
                f.tail = if peak { (0.12 * f.period).clamp(0.0, 0.25) } else { (0.5 * f.period).clamp(0.3, 1.5) };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.125);
                text = format!("comet: a light with a fading tail crosses {} {}, wedges and bars together", if rev { "right to left" } else { "left to right" }, every(f.period));
            }
            Move::CentreOut | Move::OutsideIn => {
                // the other way round in an answering phrase
                let out = (mv == Move::CentreOut) != rev;
                f = MotionFx::preset(if out { Shape::CentreOut } else { Shape::OutsideIn });
                f.period = self.quant(if calm { p0 * 2.0 } else if peak { p0 / 2.0 } else { p0 }, 1.0);
                f.tail = if peak { (0.1 * f.period).clamp(0.0, 0.25) } else { (0.25 * f.period).clamp(0.25, 1.0) };
                f.snap = peak;
                if peak {
                    f.duty = 0.75; // less dead time between the hits of a drop
                }
                (mode, lagk) = (BarMode::Along, 0.06);
                text = if out {
                    format!("centre out: two lights burst from the centre wedges to the edges {}; the bars open from their middle, the centre bar first", every(f.period))
                } else {
                    format!("outside in: two lights close from the outer wedges onto the centre {}; the bars close onto their middle", every(f.period))
                };
            }
            Move::Bounce => {
                f = MotionFx::preset(Shape::Bounce);
                f.period = self.quant(if calm { p0 * 2.0 } else { p0 }, 2.0);
                // always symmetric: a one-sided bounce looks wrong when the wedges stand in a U or a V
                f.mirror = true;
                f.reverse = rev ^ inward;
                f.tail = if peak { 0.15 } else { 0.25 };
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!(
                    "bounce: {} along the wedges, landing on the beat and rebounding lower ({} per round); the bars show the height",
                    if f.reverse { "two balls of light bounce in from the edges" } else { "two balls of light bounce away from the centre" },
                    beats(f.period)
                );
            }
            Move::Wave => {
                f = MotionFx::preset(Shape::Wave);
                f.period = self.quant(if calm { p0 * 2.0 } else { p0 }, 2.0);
                f.mirror = centred;
                f.reverse = rev ^ inward;
                (mode, lagk) = (BarMode::Graph, 0.0);
                text = format!("wave: brightness rolls across the wedges, a crest {}; the bars draw it as rising and falling levels", every(f.period));
            }
            Move::Fill => {
                f = MotionFx::preset(Shape::Fill);
                f.period = self.quant(if calm { p0 * 4.0 } else { p0 * 2.0 }, 4.0);
                f.mirror = centred;
                f.reverse = rev ^ inward;
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!("fill & drain: the wedges fill {} and drain again over {}; the bars fill bottom to top with them", if centred { "from the centre" } else { "across the stage" }, beats(f.period));
            }
            Move::Answer => {
                f = MotionFx::preset(if !centred { Shape::Comet } else if inward { Shape::OutsideIn } else { Shape::CentreOut });
                f.period = self.quant(p0 / 2.0, 1.0);
                f.duty = if centred { 0.7 } else { 1.0 };
                f.tail = if peak { (0.1 * f.period).clamp(0.0, 0.25) } else { (0.4 * f.period).clamp(0.25, 1.0) };
                f.snap = peak;
                f.reverse = rev && !centred;
                f.slot = Slot::First;
                (mode, lagk) = if centred { (BarMode::Along, 0.06) } else { (BarMode::Across, 0.125) };
                text = format!("call & response: the wedges sweep for {}, the bars answer for {}", beats(f.period), beats(f.period));
            }
            Move::Roll => {
                f = MotionFx::preset(if !centred { Shape::Comet } else if inward { Shape::CentreOut } else { Shape::OutsideIn });
                // 1 bar → ½ → ¼ → ⅛ across the build, each part stepping once more inside itself
                let step = |q: f32| if q < 0.25 { 4.0 } else if q < 0.5 { 2.0 } else if q < 0.75 { 1.0 } else { 0.5 };
                f.period = self.quant(step(f0) * self.base / 4.0, 0.5);
                let next = self.quant(step(0.5 * (f0 + f1)) * self.base / 4.0, 0.5);
                if next < f.period && a1 - a0 >= 8.0 {
                    f.accel = 1;
                    f.span_beats = (a1 - a0) as f32;
                }
                f.duty = if centred { 0.8 } else { 1.0 };
                f.tail = (0.3 * f.period).clamp(0.15, 0.75);
                (mode, lagk) = (BarMode::Across, 0.1);
                text = format!("roll: sweeps {} faster and faster (a bar → ½ → ¼ → ⅛), the lit width opening, wedges and bars together", if !centred { "crossing" } else if inward { "bursting out" } else { "closing in" });
            }
            Move::Groove => {
                f = MotionFx::preset(Shape::Groove);
                f.period = 4.0;
                f.mirror = centred;
                f.tail = if peak { 0.50 } else { 0.9 };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = "groove lock: the track's own low end: the middle wedges hit the beats, the outer ones the notes between, the bars answer in the gaps".into();
            }
            Move::ColourSweep => {
                f = MotionFx::preset(Shape::ColourSweep);
                f.period = self.quant(p0 * 2.0, 4.0);
                f.duty = 0.5;
                f.mirror = centred;
                f.reverse = inward;
                (mode, lagk) = (BarMode::Across, 0.25);
                text = format!("colour sweep: the next colour wipes across the whole rig {}, the bars a moment behind", every(f.period));
            }
        }
        f.origin = a0;
        // width follows the variation (sparse statements stay near the centre, builds open up)
        let lerp = |q: (f32, f32), t: f32| q.0 + (q.1 - q.0) * t.clamp(0.0, 1.0);
        f.spread = match v.kind {
            VarKind::Develop => lerp(v.width, f1).max(0.45),
            VarKind::Resolve => lerp(v.width, f0).max(0.5),
            VarKind::Sparse | VarKind::Afterimage => lerp(v.width, 0.5 * (f0 + f1)).clamp(0.2, 1.0),
            _ => 1.0, // grooves & drops sweep the full stage so centre-out / mirror reach both outer edges
        } * self.en.spread; // [energy] ×1 at High
        // colours: heads in the main colour (and the second one in escalations), over a low wash
        // of the contrast colour where the scheme has one; bars in the contrast colour
        let second = [acc, k].into_iter().find(|c| *c != Color::BLACK && *c != main);
        let two = v.colour || (fast && second.is_some());
        let mut wfx = f.clone();
        let mut bfx = f;
        if mv == Move::ColourSweep {
            let other = second.unwrap_or(main);
            wfx.colors = vec![main, other];
            bfx.colors = vec![other, main];
        } else {
            wfx.colors = match (two, second) {
                (true, Some(s)) => vec![main, s],
                _ => vec![main],
            };
            let bar = if k != Color::BLACK { k } else { main };
            bfx.colors = match (two, second) {
                (true, Some(s)) if s != bar => vec![bar, s],
                (true, _) if main != bar => vec![bar, main],
                _ => vec![bar],
            };
            let floor = if matches!(mv, Move::Wave | Move::Fill) {
                0.06
            } else if peak {
                0.0
            } else if calm {
                0.1
            } else {
                0.0
            };
            wfx.floor = floor + self.en.floor; // [energy] +0 at High
            if mv == Move::Groove {
                (wfx.steps, bfx.steps) = self.rhythm(a0, a1);
                wfx.floor = self.en.floor;
                bfx.slot = Slot::Second;
                if self.once {
                    (wfx.walk, bfx.walk) = (true, true);
                    wfx.floor += 0.16;
                    bfx.floor = 0.25;
                }
                // the notes between the beats take the neighbour hue, never white (white is for the hits)
                wfx.colors = match second.filter(|c| two && *c != Color::WHITE) {
                    Some(s) => vec![main, s],
                    None => vec![main],
                };
            } else if peak && x.has_kick && !self.low.is_empty() {
                // the rig hits with the kick under the moving light (a lone head on ten wedges is a dark drop)
                wfx.steps = self.rhythm(a0, a1).0;
                // later drops hit harder; a chorus that holds back for the last one kicks softer too
                if wfx.steps.iter().any(|m| *m != 0) {
                    wfx.pump = if v.intensity.0 < 1.0 { 0.35 } else { PUMP + if v.level >= 3 { 0.25 } else { 0.05 * v.level as f32 } };
                } else {
                    wfx.steps.clear();
                }
            }
            if k != Color::BLACK && k != main && mv != Move::Groove && !peak {
                wfx.colors.push(k);
                wfx.wash = true;
            }
        }
        // [flash] a kick under a light that also passes between the kicks is two hits a beat. Inside the limit the move
        // walks with the kick in one phrase and glides over a steady floor in the next
        let mut text = text;
        let mut lagk = lagk;
        if self.once && wfx.pump > 0.0 {
            if x.ci % 2 == 0 {
                let p = (wfx.period * 4.0).clamp(4.0, 8.0);
                for f in [&mut wfx, &mut bfx] {
                    (f.walk, f.period, f.tail, f.duty) = (true, p, 1.0, 1.0);
                }
                lagk = 0.0;
                text.push_str(", a step on every kick");
            } else {
                wfx.floor += 0.6 * wfx.pump;
                wfx.pump = 0.0;
                wfx.steps.clear();
                text.push_str(", over a steady floor");
            }
        }
        let (mode, lagk) = if self.whole_bars && mode != BarMode::Across { (BarMode::Across, 0.0) } else { (mode, lagk) };
        bfx.bars = mode;
        bfx.lag = lagk * bfx.period.min(8.0);
        if mv == Move::Answer {
            bfx.slot = Slot::Second;
            if !centred {
                bfx.reverse = !wfx.reverse;
            }
        }
        (wfx, bfx, text)
    }

    /// The last bar of a phrase: quick passes in the accent colour, against the phrase's direction.
    /// None: the fill's move (and every stand-in) is switched off: the motif's own fill plays instead.
    pub fn fill(&self, pal: [Color; 3], a0: f64) -> Option<MotionFx> {
        use crate::motif::Shape as S;
        let c = if pal[2] != Color::BLACK { pal[2] } else { pal[0] };
        // the user switched Comet off and still saw comets on the last bar of each phrase: the fill
        // uses the motif's own move only when it is on, else the next one that is
        let prefs: [(Move, Shape); 3] = match self.shape {
            S::Linear => [(Move::Comet, Shape::Comet), (Move::PingPong, Shape::PingPong), (Move::CentreOut, Shape::CentreOut)],
            S::CentreOut => [(Move::OutsideIn, Shape::OutsideIn), (Move::CentreOut, Shape::CentreOut), (Move::Comet, Shape::Comet)],
            S::EdgesIn => [(Move::CentreOut, Shape::CentreOut), (Move::OutsideIn, Shape::OutsideIn), (Move::Comet, Shape::Comet)],
        };
        let shape = prefs.iter().find(|(m, _)| self.on.contains(m)).map(|x| x.1)?;
        let mut f = MotionFx::preset(shape);
        f.period = self.quant(1.0, if self.once { 1.0 } else { 0.5 });
        f.duty = 1.0;
        f.tail = 0.3;
        f.reverse = self.shape == S::Linear;
        f.origin = a0;
        f.colors = vec![c];
        Some(f)
    }
}

/// After every pass:
/// - `pending` (the bar views of phrases whose bars were offered to the pixel patterns) go onto
///   the bars where no pixel pattern took the phrase and the motif's own bar cue is still there;
/// - lanes whose motion cues were replaced since (a block, an idea) are trimmed to where the
///   wedges still move; the kit goes in the notes.
pub fn finish(p: &GenParams, show: &mut crate::show::Show, d: Option<&Director>, pending: Vec<Cue>) {
    let Some(d) = d else { return };
    let bar_tracks: Vec<usize> = (0..show.tracks.len()).filter(|&i| show.tracks[i].group == p.secondary_group).collect();
    if let Some(&base) = bar_tracks.first() {
        for c in pending {
            let (a, b) = (c.start, c.end);
            let pixel: f64 = bar_tracks
                .iter()
                .flat_map(|&i| &show.tracks[i].cues)
                .filter(|x| matches!(x.effect, Some(Effect::Pixel(_))) && x.start < b && a < x.end)
                .map(|x| x.end.min(b) - x.start.max(a))
                .sum();
            let own = show.tracks[base].cues.iter().filter(|x| x.start < b - 1e-6 && a < x.end - 1e-6).all(|x| matches!(x.effect, Some(Effect::Motif(_))) || x.intensity <= 0.0);
            if pixel > 0.25 * (b - a) || !own {
                continue;
            }
            let tr = &mut show.tracks[base];
            let mut out = Vec::with_capacity(tr.cues.len() + 1);
            for x in &tr.cues {
                if x.end <= a + 1e-6 || x.start >= b - 1e-6 {
                    out.push(x.clone());
                    continue;
                }
                // the phrase-end fill's black bar cue stays (the bars sit the fill out)
                if x.intensity <= 0.0 {
                    out.push(x.clone());
                    continue;
                }
                if let Some(l) = crate::edit::slice_cue(x, f64::NEG_INFINITY, a) {
                    out.push(l);
                }
                if let Some(r) = crate::edit::slice_cue(x, b, f64::INFINITY) {
                    out.push(r);
                }
            }
            out.push(c);
            out.sort_by(|x, y| x.start.total_cmp(&y.start));
            tr.cues = out;
        }
    }
    let moving: Vec<(f64, f64)> = show
        .tracks
        .iter()
        .filter(|t| t.group == p.primary_group)
        .flat_map(|t| &t.cues)
        .filter(|c| matches!(c.effect, Some(Effect::Motion(_))) && c.intensity.max(c.intensity_to.unwrap_or(0.0)) > 0.0)
        .map(|c| (c.start, c.end))
        .collect();
    let mut kept = vec![];
    for b in std::mem::take(&mut show.blocks) {
        if !b.block.starts_with("motion_") {
            kept.push(b);
            continue;
        }
        // the stretch of the lane the wedges still move in
        let (mut s, mut e) = (f64::MAX, f64::MIN);
        for &(a0, a1) in &moving {
            if a0 < b.end - 1e-6 && b.start < a1 - 1e-6 {
                s = s.min(a0.max(b.start));
                e = e.max(a1.min(b.end));
            }
        }
        if e - s >= 4.0 {
            kept.push(crate::blocks::BlockSpan { start: s, end: e, ..b });
        }
    }
    show.blocks = kept;
    if show.blocks.iter().any(|b| b.block.starts_with("motion_")) {
        show.meta.notes.push(d.why.clone());
    }
}

#[cfg(test)]
mod fill_tests {
    use super::*;

    #[test]
    fn phrase_end_fills_use_only_moves_that_are_on() {
        // the user switched Comet off and still saw a comet on the last bar of each phrase
        let pal = [Color::rgb(255, 0, 0), Color::rgb(0, 0, 255), Color::WHITE];
        let mut d = Director::demo(crate::motif::Shape::Linear);
        assert_eq!(d.fill(pal, 0.0).unwrap().shape, Shape::Comet);
        d.on.retain(|m| *m != Move::Comet);
        assert_eq!(d.fill(pal, 0.0).unwrap().shape, Shape::PingPong);
        d.on.retain(|m| !matches!(m, Move::PingPong | Move::CentreOut));
        assert!(d.fill(pal, 0.0).is_none(), "no stand-in left: the motif's own fill plays");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [looks] Whatever the section before played, the next one looks different (Groove lock and a build's roll are
    /// the track's own, they stay).
    #[test]
    fn a_section_never_wears_its_neighbours_picture() {
        let mut d = Director::demo(crate::motif::Shape::CentreOut);
        for kind in [VarKind::Statement, VarKind::Groove, VarKind::Sparse] {
            let var = crate::motif::demo_variation(kind);
            for before in Move::ALL {
                let b = [before];
                for m in Move::ALL.into_iter().filter(|m| !matches!(m, Move::Groove | Move::Roll)) {
                    let x = PhraseIn { si: 3, ci: 0, n: 1, kind: SectionKind::Drop, var: &var, start: 0.0, end: 32.0, pal: [Color::WHITE; 3], has_kick: true, energy: 1.0, before: &b };
                    let got = d.unlike(m, &x);
                    assert_ne!(got.picture(), before.picture(), "{kind:?}: {m:?} after {before:?} became {got:?}");
                    if m.picture() != before.picture() {
                        assert_eq!(got, m, "a different one is left alone");
                    }
                }
            }
        }
        // only one move switched on: it is played, alike or not
        d.on = vec![Move::Mirror];
        let var = crate::motif::demo_variation(VarKind::Groove);
        let x = PhraseIn { si: 3, ci: 0, n: 1, kind: SectionKind::Drop, var: &var, start: 0.0, end: 32.0, pal: [Color::WHITE; 3], has_kick: true, energy: 1.0, before: &[Move::Mirror] };
        assert_eq!(d.unlike(Move::Mirror, &x), Move::Mirror);
    }

    /// [flash] However busy the low end, no light of Groove lock strikes over three times a second.
    #[test]
    fn groove_lock_never_flickers() {
        let mut d = Director::demo(crate::motif::Shape::CentreOut);
        (d.low, d.high, d.gap) = (vec![true; 128], vec![false; 128], 3); // every 16th, 126 BPM
        let (low, _) = d.rhythm(0.0, 32.0);
        let off: Vec<i32> = (0..128).filter(|k| k % 4 != 0 && low[*k as usize / 16] >> (k % 16) & 1 == 1).collect();
        assert!(off.len() > 16 && off.windows(2).all(|w| w[1] - w[0] >= 3), "{off:?}");
        assert!(low.iter().all(|m| m & 0x1111 == 0x1111), "every beat stays");
    }
}
