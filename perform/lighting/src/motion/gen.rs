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
    // ---- Monolith & Framing ----
    BoothCore,
    SideColumns,
    LowFloor,
    UpperWall,
    SplitWall,
    FramePulse,
    // ---- Symmetric Geometry ----
    Diamond,
    Chevron3,
    Quartet,
    PairLadder,
    PairDrop,
    CrossX,
    Shutter,
    // ---- Dog Blood Industrial & Stabs ----
    DiagonalSlash,
    VerticalJets,
    MatrixGrid,
    DoubleTap,
    StutterGate,
    HalfTimeHammer,
    OddEvenColumns,
    CornerStab,
    TriadStep,
    ScanBeam,
    PulseBurst,
    BackbeatSnap,
    ConvergeFlash,
    ExpandCut,
}

impl Move {
    pub const ALL: [Move; 39] = [
        Move::PingPong,
        Move::Bounce,
        Move::Comet,
        Move::CentreOut,
        Move::OutsideIn,
        Move::Wave,
        Move::Mirror,
        Move::Fill,
        Move::Answer,
        Move::Roll,
        Move::ColourSweep,
        Move::Groove,
        Move::BoothCore,
        Move::SideColumns,
        Move::LowFloor,
        Move::UpperWall,
        Move::SplitWall,
        Move::FramePulse,
        Move::Diamond,
        Move::Chevron3,
        Move::Quartet,
        Move::PairLadder,
        Move::PairDrop,
        Move::CrossX,
        Move::Shutter,
        Move::DiagonalSlash,
        Move::VerticalJets,
        Move::MatrixGrid,
        Move::DoubleTap,
        Move::StutterGate,
        Move::HalfTimeHammer,
        Move::OddEvenColumns,
        Move::CornerStab,
        Move::TriadStep,
        Move::ScanBeam,
        Move::PulseBurst,
        Move::BackbeatSnap,
        Move::ConvergeFlash,
        Move::ExpandCut,
    ];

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
            Move::BoothCore => "booth_core",
            Move::SideColumns => "side_columns",
            Move::LowFloor => "low_floor",
            Move::UpperWall => "upper_wall",
            Move::SplitWall => "split_wall",
            Move::FramePulse => "frame_pulse",
            Move::Diamond => "diamond",
            Move::Chevron3 => "chevron_3",
            Move::Quartet => "quartet",
            Move::PairLadder => "pair_ladder",
            Move::PairDrop => "pair_drop",
            Move::CrossX => "cross_x",
            Move::Shutter => "shutter",
            Move::DiagonalSlash => "diagonal_slash",
            Move::VerticalJets => "vertical_jets",
            Move::MatrixGrid => "matrix_grid",
            Move::DoubleTap => "double_tap",
            Move::StutterGate => "stutter_gate",
            Move::HalfTimeHammer => "half_time_hammer",
            Move::OddEvenColumns => "odd_even_columns",
            Move::CornerStab => "corner_stab",
            Move::TriadStep => "triad_step",
            Move::ScanBeam => "scan_beam",
            Move::PulseBurst => "pulse_burst",
            Move::BackbeatSnap => "backbeat_snap",
            Move::ConvergeFlash => "converge_flash",
            Move::ExpandCut => "expand_cut",
        }
    }

    pub fn from_id(s: &str) -> Option<Move> {
        Move::ALL.iter().copied().find(|m| m.id() == s)
    }

    /// The lane id in `Show::blocks`.
    pub fn lane(self) -> String {
        format!("motion_{}", self.id())
    }

    /// [looks] What it looks like from the floor: chevrons, diagonals, blocks of light or alternating halves.
    pub fn picture(self) -> u8 {
        match self {
            Move::CentreOut | Move::ExpandCut => 0,
            Move::PingPong | Move::Comet | Move::ScanBeam => 1,
            Move::Fill | Move::ColourSweep => 2,
            Move::Bounce => 3,
            Move::Answer | Move::BackbeatSnap => 4,
            Move::Groove => 5,
            Move::Roll => 6,
            Move::Wave | Move::LowFloor => 7,
            Move::OutsideIn | Move::ConvergeFlash => 8,
            Move::Mirror | Move::Diamond => 9,
            Move::BoothCore => 10,
            Move::SideColumns | Move::FramePulse => 11,
            Move::UpperWall | Move::VerticalJets => 12,
            Move::SplitWall | Move::CornerStab => 13,
            Move::Chevron3 | Move::TriadStep => 14,
            Move::Quartet | Move::PairLadder | Move::PairDrop => 15,
            Move::CrossX | Move::DiagonalSlash => 16,
            Move::MatrixGrid => 17,
            Move::Shutter | Move::DoubleTap | Move::StutterGate => 18,
            Move::HalfTimeHammer | Move::PulseBurst | Move::OddEvenColumns => 19,
        }
    }

    /// (EN, JA).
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
            Move::BoothCore => ("Booth core", "ブースコア"),
            Move::SideColumns => ("Side columns", "サイドコラム"),
            Move::LowFloor => ("Low floor wash", "ローフロアウォッシュ"),
            Move::UpperWall => ("Upper bar wall", "アッパーバーウォール"),
            Move::SplitWall => ("Split wall", "スプリットウォール"),
            Move::FramePulse => ("Frame pulse", "フレームパルス"),
            Move::Diamond => ("Diamond burst", "ダイヤモンドバースト"),
            Move::Chevron3 => ("3-zone chevron", "3段シェブロン"),
            Move::Quartet => ("Quartet blocks", "カルテットブロック"),
            Move::PairLadder => ("Pair ladder", "ペア・ラダー"),
            Move::PairDrop => ("Pair drop", "ペア・ドロップ"),
            Move::CrossX => ("Cross-X sweep", "クロスXスイープ"),
            Move::Shutter => ("Architectural shutter", "シャッターゲート"),
            Move::DiagonalSlash => ("Diagonal slash", "ダイアゴナルスラッシュ"),
            Move::VerticalJets => ("Vertical jets", "バーティカルジェット"),
            Move::MatrixGrid => ("Matrix point grid", "マトリックスグリッド"),
            Move::DoubleTap => ("Double tap stab", "ダブルタップスタブ"),
            Move::StutterGate => ("Stutter gate", "スタッターゲート"),
            Move::HalfTimeHammer => ("Half-time hammer", "ハーフタイムハンマー"),
            Move::OddEvenColumns => ("Odd-even columns", "奇数偶数コラム"),
            Move::CornerStab => ("Corner stab", "コーナースタブ"),
            Move::TriadStep => ("Triad march", "トライアドマーチ"),
            Move::ScanBeam => ("Razor scan beam", "レイザースキャン"),
            Move::PulseBurst => ("Pulse burst", "パルスバースト"),
            Move::BackbeatSnap => ("Backbeat snap", "バックビートスナップ"),
            Move::ConvergeFlash => ("Converge flash", "コンバージフラッシュ"),
            Move::ExpandCut => ("Expand cut", "エクスパンドカット"),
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
            Move::BoothCore => ("Only the centre 2 wedges and centre bar glow over an 80% pitch-black stage", "ステージの80%を暗転させ、中央のウェッジ2灯と中央バーだけが光る"),
            Move::SideColumns => ("Mirrored outer wedge pairs and outer bars frame a pitch-black centre", "外側の鏡像ペアと両端のバーが暗い中央を縁取る"),
            Move::LowFloor => ("Wide rhythmic wash across the 10 floor wedges while all 5 vertical bars stay 100% dark", "5本のバーを完全に暗転し、床の10灯ウェッジがワイドに脈打つ"),
            Move::UpperWall => ("Crisp geometric pulses across the 5 vertical bars while the floor wedges stay 100% dark", "床のウェッジを暗転し、上部の5本のバーが幾何学的に脈打つ"),
            Move::SplitWall => ("Hard left-5 vs right-5 stage split with razor-clean architectural cuts", "ステージ左半分と右半分が鋭いハードカットで切り替わる"),
            Move::FramePulse => ("Outer framing columns alternate sharply with the inner core", "外枠のコラムと中央コアがくっきり交互に脈打つ"),
            Move::Diamond => ("Light expands from centre to mid, contracts back, then blasts all the way to the outer edges", "中央から中段へ広がり、一度戻ってから両端へ一気に弾ける"),
            Move::Chevron3 => ("Three mirrored architectural zones step cleanly across the stage", "対称の3ゾーンが建築的にステップする"),
            Move::Quartet => ("Four symmetric fixture blocks march cleanly across the stage", "4つの対称ブロックがステージをステップする"),
            Move::PairLadder => ("Five exact mirrored wedge pairs climb strictly 1-2-3-4-5 from centre to edges", "5組の鏡像ペアが中央から外側へ1-2-3-4-5と駆け上がる"),
            Move::PairDrop => ("Five exact mirrored wedge pairs collapse strictly 5-4-3-2-1 from edges to centre", "5組の鏡像ペアが外側から中央へ5-4-3-2-1と落ち込む"),
            Move::CrossX => ("Wedges sweep left to right while the vertical bars sweep right to left in X-motion", "ウェッジが左→右へ、バーが右→左へX字に交差する"),
            Move::Shutter => ("Hard architectural half-beat gate with deep blackout gaps between slices", "深い暗転の間を挟む鋭い半拍の建築シャッター"),
            Move::DiagonalSlash => ("Razor diagonal cone sweeps stage-right to left, inverting on the answer bar", "ステージ右から左へ斜めに斬り込み、次の小節で反転して応える"),
            Move::VerticalJets => ("All 5 vertical bars shoot bottom-to-top in unison paired with a crisp front-wedge hit", "5本のバーが揃って下から上へ噴き上がり、床のウェッジが呼応する"),
            Move::MatrixGrid => ("Crisp stepped point-grid dots on the 5 vertical bars over sparse floor geometry", "5本のバーに鋭いドットマトリックスが浮かび上がる"),
            Move::DoubleTap => ("Syncopated double-hit stab followed by deep pitch-black space", "シンコペートの2連打のあと深く暗転する"),
            Move::StutterGate => ("Rhythmic 3-hit industrial gate on beats 1, 2.5 and 4 with hard blackouts between", "1拍・2拍半・4拍に刻む3打のインダストリアルゲート"),
            Move::HalfTimeHammer => ("Two beats of pitch black followed by a massive 1-beat architectural smash", "2拍の暗転から1拍の強烈な建築スマッシュ"),
            Move::OddEvenColumns => ("Hard-cut alternating columns across wedges and bars with zero feathering", "にじみのないハードカットで奇数・偶数コラムが切り替わる"),
            Move::CornerStab => ("Sharp alternating far-left and far-right corner punches over a dark centre", "暗い中央を挟み、左右の端が鋭く交互に打つ"),
            Move::TriadStep => ("Three architectural blocks march cleanly across the rig", "3つの建築ブロックがステージを横切って行進する"),
            Move::ScanBeam => ("A narrow razor beam sweeps across the stage with strictly zero floor", "床明かりゼロの細いレーザーのようなビームが横切る"),
            Move::PulseBurst => ("A short bright expanding burst into long blackout decay", "短い閃光のあと長い暗転へ落ちる"),
            Move::BackbeatSnap => ("Floor wedges hit hard on beats 1 & 3 while the vertical bars snap back on 2 & 4", "1・3拍を床のウェッジが打ち、2・4拍を5本のバーが鋭く返す"),
            Move::ConvergeFlash => ("Outside-in pincer closing cleanly onto the centre, ending in a full-rig snap flash", "外から中央へ挟み込み、全灯フラッシュで決める"),
            Move::ExpandCut => ("Centre-out architectural open reaching both edges, ending in a hard blackout cut", "中央から両端へ開ききり、一気に暗転へ落とす"),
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

/// The track's curated song kit drawn from the 39-move pool.
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub groove: Option<Move>,
    pub groove_2: Option<Move>,
    pub drop: Option<Move>,
    pub drop_2: Option<Move>,
    pub drop_3: Option<Move>,
    pub second: Option<Move>,
    pub answer: Option<Move>,
    pub calm: Option<Move>,
}

pub struct Director {
    pub kit: Kit,
    seed: u64,
    /// Share of the phrases that get a move (the rest keep the motif's own look).
    share: f32,
    /// Beats of one groove cycle (a bar; two for half-time and very fast tracks).
    base: f32,
    chase_speed: f32,
    restraint: f32,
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
    /// Zero-alloc drop history `(section_index, primary_move)` so Drop 2 ALWAYS differs from Drop 1
    /// and Drop 3 differs from Drop 2.
    drop_history: std::cell::Cell<[(usize, Option<Move>); 6]>,
    drop_count: std::cell::Cell<usize>,
    /// Track character from `motif::Profile` used to weight and shape directional L↔R sweeps.
    smooth: bool,
    gritty: bool,
    bpm: f32,
}

/// True for moves that produce genuine horizontal L↔R / R↔L stage traversal when unmirrored.
fn is_directional(mv: Move) -> bool {
    matches!(
        mv,
        Move::PingPong
            | Move::Comet
            | Move::Wave
            | Move::Fill
            | Move::ScanBeam
            | Move::DiagonalSlash
            | Move::TriadStep
            | Move::CrossX
            | Move::ColourSweep
    )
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
        let smooth_track = prof.smooth() || matches!(prof.pulse, Pulse::HalfTime | Pulse::Swung);
        let gritty_track = prof.gritty() || driving;
        let slow_bpm = a.bpm < 115.0;
        let w_smooth = if smooth_track || slow_bpm { 1.35 } else { 0.85 };
        let w_sharp = if gritty_track && !slow_bpm { 1.35 } else if slow_bpm { 0.45 } else { 0.85 };
        // Curated groove/travel pools: every motif shape includes ~35-45% true directional L↔R sweeps
        // weighted toward smooth rolling waves on smooth/slow tracks and sharp cuts on gritty/driving tracks.
        let travel: Vec<(Move, f32)> = match m.shape {
            S::Linear => vec![
                (Move::PingPong, 1.0 * w_smooth + 0.3 * half as u8 as f32),
                (Move::Comet, 0.85 + 0.4 * driving as u8 as f32),
                (Move::Wave, 0.9 * w_smooth),
                (Move::Fill, 0.7 * w_smooth),
                (Move::DiagonalSlash, 0.95 * w_sharp),
                (Move::TriadStep, 0.8 * w_sharp),
                (Move::CrossX, 0.65 * w_sharp),
                (Move::Chevron3, 0.65),
                (Move::ColourSweep, 0.6),
            ],
            S::CentreOut => vec![
                (Move::CentreOut, 0.95),
                (Move::PairLadder, 0.9),
                (Move::Chevron3, 0.85),
                (Move::Mirror, 0.65),
                (Move::VerticalJets, 0.7),
                (Move::ExpandCut, 0.65),
                (Move::PingPong, 0.95 * w_smooth),
                (Move::Comet, 0.85),
                (Move::Wave, 0.8 * w_smooth),
                (Move::Fill, 0.6 * w_smooth),
                (Move::DiagonalSlash, 0.75 * w_sharp),
                (Move::TriadStep, 0.6 * w_sharp),
                (Move::CrossX, 0.6 * w_sharp),
            ],
            S::EdgesIn => vec![
                (Move::OutsideIn, 0.95),
                (Move::PairDrop, 0.9),
                (Move::Mirror, 0.75),
                (Move::Chevron3, 0.8),
                (Move::ConvergeFlash, 0.7),
                (Move::PingPong, 0.95 * w_smooth),
                (Move::Comet, 0.85),
                (Move::Wave, 0.8 * w_smooth),
                (Move::Fill, 0.6 * w_smooth),
                (Move::DiagonalSlash, 0.75 * w_sharp),
                (Move::TriadStep, 0.6 * w_sharp),
                (Move::CrossX, 0.6 * w_sharp),
            ],
        };
        // High-impact drop opening pools (always bright & energetic on phrase 0, never ultra-dark)
        let big: Vec<(Move, f32)> = match m.shape {
            S::Linear => vec![
                (Move::CrossX, 1.1),
                (Move::DiagonalSlash, 1.1),
                (Move::VerticalJets, 1.0),
                (Move::TriadStep, 0.95),
                (Move::Quartet, 0.95),
                (Move::PingPong, 0.8),
                (Move::Comet, 0.7 + 0.3 * driving as u8 as f32),
                (Move::CentreOut, 0.7),
                (Move::PairLadder, 0.85),
                (Move::Diamond, 0.85),
                (Move::Chevron3, 0.8),
                (Move::ExpandCut, 0.8),
            ],
            S::CentreOut => vec![
                (Move::CentreOut, 1.0),
                (Move::PairLadder, 1.1),
                (Move::Diamond, 1.05),
                (Move::VerticalJets, 1.0),
                (Move::Chevron3, 1.0),
                (Move::ExpandCut, 0.95),
                (Move::Quartet, 0.9),
                (Move::CrossX, 0.85),
                (Move::Mirror, 0.7),
                (Move::Fill, 0.65),
            ],
            S::EdgesIn => vec![
                (Move::OutsideIn, 1.0),
                (Move::PairDrop, 1.1),
                (Move::ConvergeFlash, 1.05),
                (Move::Mirror, 0.9),
                (Move::Chevron3, 0.95),
                (Move::DiagonalSlash, 0.95),
                (Move::Quartet, 0.9),
                (Move::VerticalJets, 0.9),
                (Move::Diamond, 0.85),
                (Move::CrossX, 0.75),
            ],
        };
        // Drop 2 & Drop 3 escalation pools: crisp full-stage kinetic & geometric patterns
        let drop_esc: Vec<(Move, f32)> = vec![
            (Move::DiagonalSlash, 1.1),
            (Move::VerticalJets, 1.1),
            (Move::CrossX, 1.05),
            (Move::Diamond, 1.0),
            (Move::Quartet, 1.0),
            (Move::PairLadder, 1.0),
            (Move::PairDrop, 1.0),
            (Move::Chevron3, 0.95),
            (Move::ConvergeFlash, 0.95),
            (Move::ExpandCut, 0.95),
            (Move::TriadStep, 0.9),
            (Move::CentreOut, 0.8),
            (Move::OutsideIn, 0.8),
            (Move::Mirror, 0.75),
            (Move::PingPong, 0.75),
            (Move::Comet, 0.75),
            (Move::Fill, 0.65),
        ];
        // Bright full-stage intro/break/outro pool (no dark-stage monoliths in high-energy sets)
        let calm_pool: [(Move, f32); 10] = [
            (Move::Wave, 1.0),
            (Move::Fill, 0.95),
            (Move::PingPong, 0.9),
            (Move::Mirror, 0.85),
            (Move::CentreOut, 0.8),
            (Move::OutsideIn, 0.8),
            (Move::Chevron3, 0.7),
            (Move::Quartet, 0.65),
            (Move::Diamond, 0.65),
            (Move::ColourSweep, 0.8),
        ];
        let any: Vec<(Move, f32)> = [
            Move::PingPong,
            Move::Mirror,
            Move::Comet,
            Move::CentreOut,
            Move::OutsideIn,
            Move::PairLadder,
            Move::PairDrop,
            Move::Chevron3,
            Move::Diamond,
            Move::Quartet,
            Move::CrossX,
            Move::DiagonalSlash,
            Move::VerticalJets,
            Move::MatrixGrid,
            Move::TriadStep,
            Move::ScanBeam,
            Move::ConvergeFlash,
            Move::ExpandCut,
            Move::SideColumns,
            Move::LowFloor,
            Move::Bounce,
        ]
        .iter()
        .map(|m| (*m, if *m == Move::Bounce { 0.12 } else { 1.0 }))
        .collect();
        // with the sweeps (and bounce) switched off, the waves carry the grooves and drops
        let soft = [(Move::Wave, 1.0), (Move::Fill, 0.8)];
        let groove = pick(&travel, &on, &[], seed, 1).or_else(|| pick(&any, &on, &[], seed, 1)).or_else(|| pick(&soft, &on, &[], seed, 1));
        // Contrast groove_2 against groove: if groove is centered, prefer a directional L↔R sweep for groove_2.
        let groove_2 = {
            let contrast_pool: Vec<(Move, f32)> = if groove.is_some_and(|g| !is_directional(g)) {
                travel.iter().copied().filter(|(mv, _)| is_directional(*mv)).collect()
            } else {
                travel.iter().copied().filter(|(mv, _)| groove.is_none_or(|g| mv.picture() != g.picture())).collect()
            };
            pick(&contrast_pool, &on, &[groove], seed, 11)
                .or_else(|| pick(&travel, &on, &[groove], seed, 11))
                .or_else(|| pick(&calm_pool, &on, &[groove], seed, 11))
                .or(groove)
        };
        let drop = pick(&big, &on, &[groove], seed, 2).or_else(|| pick(&any, &on, &[groove], seed, 2)).or_else(|| pick(&soft, &on, &[groove], seed, 2));
        // Drop 2 MUST differ from Drop 1 (preferring a different visual picture as well)
        let drop_2 = {
            let not_d1_pic: Vec<(Move, f32)> = drop_esc.iter().copied().filter(|(m, _)| drop.is_none_or(|d1| *m != d1 && m.picture() != d1.picture())).collect();
            pick(&not_d1_pic, &on, &[drop], seed, 5)
                .or_else(|| pick(&drop_esc, &on, &[drop], seed, 5))
                .or_else(|| pick(&any, &on, &[drop], seed, 5))
                .or_else(|| pick(&soft, &on, &[drop], seed, 5))
        };
        // Drop 3 MUST differ from BOTH Drop 2 and Drop 1
        let drop_3 = {
            let not_d12_pic: Vec<(Move, f32)> = drop_esc
                .iter()
                .copied()
                .filter(|(m, _)| drop_2.is_none_or(|d2| *m != d2 && m.picture() != d2.picture()) && drop.is_none_or(|d1| *m != d1))
                .collect();
            pick(&not_d12_pic, &on, &[drop, drop_2], seed, 6)
                .or_else(|| pick(&drop_esc, &on, &[drop, drop_2], seed, 6))
                .or_else(|| pick(&any, &on, &[drop_2, drop], seed, 6))
                .or_else(|| pick(&soft, &on, &[drop_2], seed, 6))
        };
        let alternating = matches!(m.family, crate::motif::Family::Chase | crate::motif::Family::Alternate);
        let mut rest = travel.clone();
        rest.extend(big.iter().copied());
        rest.extend(drop_esc.iter().map(|(m, w)| (*m, 0.7 * w)));
        rest.push((Move::FramePulse, 0.5));
        rest.push((Move::BackbeatSnap, 0.5));
        rest.push((Move::ColourSweep, 0.5));
        if !alternating {
            rest.push((Move::SplitWall, 0.08));
            rest.push((Move::OddEvenColumns, 0.06));
        }
        // the bounce is an accent, not a staple: only as the occasional answer
        rest.push((Move::Bounce, 0.15));
        let second = pick(&rest, &on, &[groove, drop, drop_2], seed, 3).or_else(|| pick(&any, &on, &[drop], seed, 3)).or_else(|| pick(&soft, &on, &[drop], seed, 3));
        let answer = pick(&rest, &on, &[groove, drop, drop_2, second], seed, 7).or_else(|| pick(&any, &on, &[drop_2, second], seed, 7)).or(second);
        let calm = pick(&calm_pool, &on, &[groove], seed, 4).or_else(|| pick(&soft, &on, &[], seed, 4));
        let kit = Kit { groove, groove_2, drop, drop_2, drop_3, second, answer, calm };
        if kit.groove.is_none() && kit.drop.is_none() && kit.calm.is_none() && !on.contains(&Move::Roll) && !on.contains(&Move::Answer) && !on.contains(&Move::ColourSweep) {
            return None;
        }
        let mv = p.movement.clamp(0.0, 1.0);
        let nm = |x: Option<Move>| x.map(|m| m.name().0.to_lowercase()).unwrap_or_else(|| "the motif".into());
        let why = format!(
            "motion kit: {} in the grooves, {} on drop 1, {} on drop 2, {} as the answer, {} in the quiet parts",
            nm(kit.groove),
            nm(kit.drop),
            nm(kit.drop_2),
            nm(kit.second),
            nm(kit.calm)
        );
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
            restraint: p.restraint.clamp(0.0, 1.0),
            shape: m.shape,
            alternating,
            on,
            why,
            drop_history: std::cell::Cell::new([(usize::MAX, None); 6]),
            drop_count: std::cell::Cell::new(0),
            smooth: smooth_track,
            gritty: gritty_track,
            bpm: a.bpm as f32,
        })
    }

    /// A director without a track (close-ups, the gallery): every move on, a bar per cycle.
    pub fn demo(shape: crate::motif::Shape) -> Director {
        Director {
            kit: Kit { groove: None, groove_2: None, drop: None, drop_2: None, drop_3: None, second: None, answer: None, calm: None },
            seed: 1,
            share: 1.0,
            base: 4.0,
            chase_speed: 1.0,
            restraint: 0.0,
            shape,
            alternating: false,
            on: Move::ALL.to_vec(),
            why: String::new(),
            en: crate::energy::Energy::HIGH,
            whole_bars: false,
            low: vec![],
            high: vec![],
            gap: 3,
            once: false,
            drop_history: std::cell::Cell::new([(usize::MAX, None); 6]),
            drop_count: std::cell::Cell::new(0),
            smooth: false,
            gritty: false,
            bpm: 128.0,
        }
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

    /// Look up or assign the drop slot & primary move for drop/chorus section `si` so Drop 2 ALWAYS
    /// selects a different primary move from Drop 1, and Drop 3 ALWAYS differs from Drop 2.
    fn drop_slot(&self, si: usize) -> (usize, Option<Move>) {
        let mut hist = self.drop_history.get();
        let count = self.drop_count.get();
        let used = count.min(hist.len());
        for (slot, &(recorded_si, mv)) in hist[..used].iter().enumerate() {
            if recorded_si == si {
                return (slot, mv);
            }
        }
        let slot = count;
        let prev = if count > 0 { hist[(count - 1) % hist.len()].1 } else { None };
        let prev2 = if count > 1 { hist[(count - 2) % hist.len()].1 } else { None };
        let k = &self.kit;
        let preferred = match slot % 4 {
            0 => k.drop.or(k.groove),
            1 => k.drop_2.or(k.second).or(k.drop),
            2 => k.drop_3.or(k.answer).or(k.second).or(k.drop),
            _ => k.second.or(k.drop_2).or(k.drop_3).or(k.drop),
        };
        let mut chosen = preferred;
        if chosen.is_some() && chosen == prev {
            let candidates = [
                k.drop_2,
                k.drop_3,
                k.drop,
                k.second,
                k.answer,
                k.groove,
                Some(Move::DiagonalSlash),
                Some(Move::VerticalJets),
                Some(Move::CrossX),
                Some(Move::PairLadder),
                Some(Move::PairDrop),
                Some(Move::Diamond),
                Some(Move::Chevron3),
                Some(Move::Quartet),
                Some(Move::MatrixGrid),
                Some(Move::ConvergeFlash),
                Some(Move::ExpandCut),
                Some(Move::CentreOut),
                Some(Move::OutsideIn),
                Some(Move::PingPong),
                Some(Move::Wave),
                Some(Move::Fill),
            ];
            if let Some(alt) = candidates
                .into_iter()
                .flatten()
                .find(|&m| self.has(m) && Some(m) != prev && Some(m) != prev2 && prev.is_none_or(|p| m.picture() != p.picture()))
                .or_else(|| candidates.into_iter().flatten().find(|&m| self.has(m) && Some(m) != prev))
            {
                chosen = Some(alt);
            }
        }
        hist[slot % hist.len()] = (si, chosen);
        self.drop_history.set(hist);
        self.drop_count.set(count + 1);
        (slot, chosen)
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
                if !(self.alternating && self.share >= 0.7) && r > self.share + 0.1 {
                    None
                } else {
                    or(k.calm, k.groove).map(|m| (m, false, odd, false))
                }
            }
            VarKind::Groove => {
                if !x.has_kick && x.energy < 0.45 {
                    return if !self.alternating && r > self.share { None } else { or(k.calm, k.groove).map(|m| (m, false, odd, false)) };
                }
                match x.ci % 4 {
                    0 => or(k.groove, k.second).map(|m| (m, false, false, false)),
                    1 => {
                        if home(0.55) {
                            None
                        } else if self.has(Move::Answer) {
                            Some((Move::Answer, false, false, false))
                        } else {
                            or(k.groove_2, k.calm).or(k.groove).map(|m| (m, false, true, free))
                        }
                    }
                    2 => or(k.groove_2, k.groove).map(|m| (m, false, true, false)),
                    _ => {
                        if home(0.4) {
                            None
                        } else if self.has(Move::ColourSweep) && two_colours {
                            Some((Move::ColourSweep, false, false, false))
                        } else {
                            or(k.calm, k.groove).map(|m| (m, false, false, false))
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
            VarKind::Statement | VarKind::Escalated => {
                let (slot, primary) = self.drop_slot(x.si);
                let fast = v.kind == VarKind::Escalated;
                let contrast = match slot % 3 {
                    0 => or(k.second, k.answer).or(primary),
                    1 => or(k.answer, k.second).or(primary),
                    _ => or(k.second, k.drop_2).or(primary),
                };
                // Syncopated bass lock only answers on phrase 1 of Drop 1 or phrase 2 of Drop 3 —
                // never hijacking phrase 0 of both Drop 1 and Drop 2 into identical Groove moves!
                let groove_slot = groove.is_some()
                    && ((slot == 0 && x.ci % 4 == 1 && (self.alternating || x.n != 2)) || (slot >= 2 && x.ci % 4 == 2));
                if groove_slot {
                    Some((Move::Groove, fast, false, false))
                } else {
                    match x.ci % 4 {
                        0 => primary.map(|m| (m, fast, false, false)),
                        1 if !self.alternating && x.n == 2 => None,
                        1 => primary.map(|m| (m, fast, true, false)),
                        2 => {
                            if home(0.75) {
                                None
                            } else {
                                contrast.map(|m| (m, fast, false, free))
                            }
                        }
                        _ => contrast.map(|m| (m, fast, true, false)),
                    }
                }
            }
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
        // Movement: fewer phrases move at low settings (a section's first phrase always states its move,
        // and an alternating motif always opens sections with real motion instead of falling back to 2-colour alternation)
        let (m, fast, rev, free) = pickd?;
        let first = x.ci == 0 && matches!(v.kind, VarKind::Statement | VarKind::Escalated | VarKind::Develop);
        if !first && !(self.alternating && self.share >= 0.7) && h01(self.seed, 0x200 + key, x.ci as u64) > self.share {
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
            VarKind::Statement | VarKind::Escalated => &[
                Move::PingPong,
                Move::Comet,
                Move::OutsideIn,
                Move::CentreOut,
                Move::Answer,
                Move::DiagonalSlash,
                Move::VerticalJets,
                Move::CrossX,
                Move::Diamond,
                Move::Chevron3,
                Move::PairLadder,
                Move::PairDrop,
                Move::Quartet,
            ],
            _ => &[
                Move::PingPong,
                Move::Comet,
                Move::Fill,
                Move::Wave,
                Move::DiagonalSlash,
                Move::TriadStep,
                Move::Mirror,
                Move::Answer,
                Move::Chevron3,
                Move::Diamond,
                Move::Quartet,
                Move::ColourSweep,
            ],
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
            let wl_base = lerp(v.intensity, if ramps { f0 } else { fm });
            // At Peak, keep both wedges and bars lit (never silence half the rig).
            let wl = if mv == Move::UpperWall && self.en.low {
                0.0
            } else if mv == Move::UpperWall {
                (0.55 * wl_base).max(0.45)
            } else {
                wl_base
            };
            let mut w = Cue { start: a0, end: a1, color: x.pal[0], intensity: wl, effect: Some(Effect::Motion(wfx)), ..Default::default() };
            let bl = if mv == Move::LowFloor && self.en.low {
                0.0
            } else if mv == Move::LowFloor {
                (0.55 * wl_base).max(0.45)
            } else if mv == Move::UpperWall {
                wl_base.max(0.85)
            } else if matches!(v.kind, VarKind::Statement | VarKind::Escalated) {
                v.bars.max(0.90 * wl_base)
            } else if v.bars > 0.0 {
                v.bars.max(0.65 * wl_base)
            } else {
                0.55 * wl_base
            };
            let bc = bfx.colors.first().copied().unwrap_or(x.pal[0]);
            let mut b = Cue { start: a0, end: a1, color: bc, intensity: bl, effect: Some(Effect::Motion(bfx)), ..Default::default() };
            if ramps {
                w.intensity_to = Some(if mv == Move::UpperWall { 0.0 } else { lerp(v.intensity, f1) });
                b.intensity_to = Some(if mv == Move::LowFloor { 0.0 } else { v.bars.max(0.6) });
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
        let is_drop = x.kind == SectionKind::Drop;
        let calm = matches!(v.kind, VarKind::Sparse | VarKind::Afterimage | VarKind::Resolve) || (v.kind == VarKind::Groove && !x.has_kick && x.energy < 0.45);
        let slow = matches!(v.kind, VarKind::Afterimage | VarKind::Resolve);
        let centred = self.shape != S::Linear;
        let sym_lock = is_drop && centred;
        let inward = self.shape == S::EdgesIn;
        let p0 = self.base * if fast { 0.5 } else { 1.0 };
        // Lounge keeps slow 8-16 beat cycles; Peak runs briskly at 1-bar cycles in verses.
        let verse_p = if self.en.low {
            self.base * if slow { 4.0 } else { 2.0 }
        } else if slow {
            self.base * 1.5
        } else {
            self.base
        };
        let min_verse = if self.en.low { 8.0 } else { 4.0 };
        let high_duty = if self.en.low { 0.55 } else { 0.90 };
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
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.mirror = mv == Move::Mirror;
                f.reverse = rev ^ (mv == Move::Mirror && self.shape != S::CentreOut);
                f.tail = if self.en.low { (0.14 * f.period).clamp(0.25, 1.0) } else { (0.45 * f.period).clamp(0.5, 2.0) };
                f.snap = peak;
                f.width = if self.en.low { 0.16 } else { 0.34 };
                (mode, lagk) = (BarMode::Across, 0.125);
                text = if mv == Move::Mirror {
                    format!("pincer sweep: two lights between the edges and the centre, there and back in {}; the bars light as they pass, bottom to top", beats(f.period))
                } else {
                    format!("ping-pong sweep: a light across the wedges and back in {}, easing into the turns; each bar lights as it passes, bottom to top", beats(f.period))
                };
            }
            Move::Comet => {
                f = MotionFx::preset(Shape::Comet);
                f.period = self.quant(if peak { p0 / 4.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak || !self.en.low { 1.0 } else { 0.5 };
                f.tail = if self.en.low { (0.3 * f.period).clamp(0.25, 1.0) } else { (0.48 * f.period).clamp(0.5, 2.0) };
                f.width = if self.en.low { 0.12 } else { 0.34 };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.125);
                text = format!("comet: a light with a fading tail crosses {} {}, wedges and bars together", if rev { "right to left" } else { "left to right" }, every(f.period));
            }
            Move::CentreOut | Move::OutsideIn => {
                let out = (mv == Move::CentreOut) != rev;
                f = MotionFx::preset(if out { Shape::CentreOut } else { Shape::OutsideIn });
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.tail = if self.en.low { (0.2 * f.period).clamp(0.2, 0.8) } else { (0.45 * f.period).clamp(0.5, 1.6) };
                f.width = if self.en.low { 0.16 } else { 0.34 };
                f.snap = peak;
                f.duty = if peak || !self.en.low { 1.0 } else { 0.5 };
                (mode, lagk) = (BarMode::Along, 0.06);
                text = if out {
                    format!("centre out: two lights burst from the centre wedges to the edges {}; the bars open from their middle, the centre bar first", every(f.period))
                } else {
                    format!("outside in: two lights close from the outer wedges onto the centre {}; the bars close onto their middle", every(f.period))
                };
            }
            Move::Bounce => {
                f = MotionFx::preset(Shape::Bounce);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.mirror = true;
                f.reverse = rev ^ inward;
                f.tail = if peak { 0.25 } else { 0.35 };
                f.width = if self.en.low { 0.12 } else { 0.24 };
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!(
                    "bounce: {} along the wedges, landing on the beat and rebounding lower ({} per round); the bars show the height",
                    if f.reverse { "two balls of light bounce in from the edges" } else { "two balls of light bounce away from the centre" },
                    beats(f.period)
                );
            }
            Move::Wave => {
                f = MotionFx::preset(Shape::Wave);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.mirror = sym_lock;
                f.reverse = rev ^ inward;
                (mode, lagk) = (BarMode::Graph, 0.0);
                text = format!("wave: brightness rolls across the wedges, a crest {}; the bars draw it as rising and falling levels", every(f.period));
            }
            Move::Fill => {
                f = MotionFx::preset(Shape::Fill);
                f.period = self.quant(if peak { p0 } else { verse_p * if self.en.low { 2.0 } else { 1.0 } }, if peak { 4.0 } else { min_verse });
                f.mirror = sym_lock;
                f.reverse = rev ^ inward;
                f.snap = peak;
                (mode, lagk) = if f.mirror { (BarMode::Along, 0.0) } else { (BarMode::Across, 0.08) };
                text = format!("fill & drain: the wedges fill {} and drain again over {}; the bars fill bottom to top with them", if f.mirror { "from the centre" } else { "across the stage" }, beats(f.period));
            }
            Move::Answer => {
                f = MotionFx::preset(if !sym_lock { Shape::Comet } else if inward { Shape::OutsideIn } else { Shape::CentreOut });
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.duty = if peak || !self.en.low { 0.95 } else { 0.5 };
                f.tail = if self.en.low { (0.25 * f.period).clamp(0.25, 0.8) } else { (0.35 * f.period).clamp(0.4, 1.2) };
                f.width = if self.en.low { 0.14 } else { 0.26 };
                f.snap = peak;
                f.reverse = rev && !sym_lock;
                f.slot = Slot::First;
                (mode, lagk) = if sym_lock { (BarMode::Along, 0.06) } else { (BarMode::Across, 0.125) };
                text = format!("call & response: the wedges sweep for {}, the bars answer for {}", beats(f.period), beats(f.period));
            }
            Move::Roll => {
                // 6 distinct architectural roll shapes varied by (seed + section_index) so Build 1 & Build 2 differ
                let roll_shapes = [
                    Shape::OutsideIn,
                    Shape::CentreOut,
                    Shape::Chevron3,
                    Shape::PairLadder,
                    Shape::SideColumns,
                    Shape::ConvergeFlash,
                ];
                let rshape = roll_shapes[(self.seed as usize).wrapping_add(x.si) % roll_shapes.len()];
                f = MotionFx::preset(rshape);
                let step = |q: f32| if q < 0.25 { 4.0 } else if q < 0.5 { 2.0 } else if q < 0.75 { 1.0 } else { 0.5 };
                f.period = self.quant(step(f0) * self.base / 4.0, 0.5);
                let next = self.quant(step(0.5 * (f0 + f1)) * self.base / 4.0, 0.5);
                if next < f.period && a1 - a0 >= 8.0 {
                    f.accel = 1;
                    f.span_beats = (a1 - a0) as f32;
                }
                f.duty = 0.8;
                f.tail = (0.25 * f.period).clamp(0.1, 0.6);
                (mode, lagk) = (BarMode::Across, 0.1);
                text = format!("roll ({}): sweeps accelerate (a bar → ½ → ¼ → ⅛), wedges and bars together", rshape.id());
            }
            Move::Groove => {
                f = MotionFx::preset(Shape::Groove);
                f.period = 4.0;
                f.mirror = centred;
                f.tail = if peak { 1.0 } else { 1.25 }; // [glide] every note swells and falls into the next one
                f.glide = 0.7;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = format!("groove lock: the track's own low end: the middle wedges hit the beats, {}the bars answer in the gaps", if peak { "" } else { "the outer ones the notes between, " });
            }
            Move::ColourSweep => {
                f = MotionFx::preset(Shape::ColourSweep);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.duty = if self.en.low { 0.75 } else { 0.90 };
                f.mirror = sym_lock;
                f.reverse = inward;
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.25);
                text = format!("colour sweep: the next colour wipes across the whole rig {} with crisp beat articulation", every(f.period));
            }
            Move::BoothCore => {
                f = MotionFx::preset(Shape::BoothCore);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!("booth core: only the centre 2 wedges and centre bar breathe {} (80% stage pitch black)", every(f.period));
            }
            Move::SideColumns => {
                f = MotionFx::preset(Shape::SideColumns);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.08);
                text = format!("side columns: outer mirrored columns frame a pitch-black centre {}", every(f.period));
            }
            Move::LowFloor => {
                f = MotionFx::preset(Shape::LowFloor);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = format!("low floor: wide rhythmic wash across the 10 wedges {} while all 5 bars stay pitch black", every(f.period));
            }
            Move::UpperWall => {
                f = MotionFx::preset(Shape::UpperWall);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.06);
                text = format!("upper bar wall: crisp geometric bar columns {} while the floor wedges stay pitch black", every(f.period));
            }
            Move::SplitWall => {
                f = MotionFx::preset(Shape::SplitWall);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.reverse = rev;
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = format!("split wall: hard left-5 vs right-5 stage split {}", every(f.period));
            }
            Move::FramePulse => {
                f = MotionFx::preset(Shape::FramePulse);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.06);
                text = format!("frame pulse: outer framing columns alternate cleanly with the inner core {}", every(f.period));
            }
            Move::Diamond => {
                f = MotionFx::preset(Shape::Diamond);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.snap = peak;
                f.width = if self.en.low { 0.18 } else { 0.28 };
                f.tail = if self.en.low { 0.2 } else { 0.35 };
                (mode, lagk) = (BarMode::Along, 0.06);
                text = format!("diamond burst: centre expands to mid, contracts, then blasts out to the edges {}", every(f.period));
            }
            Move::Chevron3 => {
                f = MotionFx::preset(Shape::Chevron3);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.tail = if self.en.low { 0.0 } else { 0.35 };
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("3-zone chevron: three mirrored architectural zones step cleanly {}", every(f.period));
            }
            Move::Quartet => {
                f = MotionFx::preset(Shape::Quartet);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.tail = if self.en.low { 0.0 } else { 0.35 };
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("quartet blocks: four symmetric fixture blocks march across the rig {}", every(f.period));
            }
            Move::PairLadder => {
                f = MotionFx::preset(Shape::PairLadder);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.tail = if self.en.low { 0.0 } else { 0.35 };
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("pair ladder: five exact mirrored pairs climb 1-2-3-4-5 {}", every(f.period));
            }
            Move::PairDrop => {
                f = MotionFx::preset(Shape::PairDrop);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.tail = if self.en.low { 0.0 } else { 0.35 };
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("pair drop: five exact mirrored pairs collapse 5-4-3-2-1 {}", every(f.period));
            }
            Move::CrossX => {
                f = MotionFx::preset(Shape::CrossX);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.width = if self.en.low { 0.16 } else { 0.28 };
                f.tail = if self.en.low { 0.25 } else { 0.38 };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.1);
                text = format!("cross-X sweep: wedges cross one way while bars cross the other {}", every(f.period));
            }
            Move::Shutter => {
                f = MotionFx::preset(Shape::Shutter);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.05);
                text = format!("architectural shutter: crisp rhythmic gate with deep blackout gaps {}", every(f.period));
            }
            Move::DiagonalSlash => {
                f = MotionFx::preset(Shape::DiagonalSlash);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.width = if self.en.low { 0.22 } else { 0.28 };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!("diagonal slash: razor stage-right to left cone sweep, mirrored on the answer bar {}", every(f.period));
            }
            Move::VerticalJets => {
                f = MotionFx::preset(Shape::VerticalJets);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!("vertical jets: all 5 bars shoot bottom-to-top in unison with front wedge punch {}", every(f.period));
            }
            Move::MatrixGrid => {
                f = MotionFx::preset(Shape::MatrixGrid);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.duty = if peak { 0.90 } else { high_duty };
                f.snap = true;
                (mode, lagk) = (BarMode::Along, 0.0);
                text = format!("matrix point grid: crisp stepped dot grid across the 5 vertical bars {}", every(f.period));
            }
            Move::DoubleTap => {
                f = MotionFx::preset(Shape::DoubleTap);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.05);
                text = format!("double tap stab: syncopated double-hit stab then pitch black {}", every(f.period));
            }
            Move::StutterGate => {
                f = MotionFx::preset(Shape::StutterGate);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.06);
                text = format!("stutter gate: rhythmic 3-hit industrial gate on beats 1, 2.5 and 4 {}", every(f.period));
            }
            Move::HalfTimeHammer => {
                f = MotionFx::preset(Shape::HalfTimeHammer);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Along, 0.06);
                text = format!("half-time hammer: two beats of pitch black into a massive architectural smash {}", every(f.period));
            }
            Move::OddEvenColumns => {
                f = MotionFx::preset(Shape::OddEvenColumns);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = format!("odd-even columns: hard-cut alternating columns across wedges and bars {}", every(f.period));
            }
            Move::CornerStab => {
                f = MotionFx::preset(Shape::CornerStab);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.reverse = rev;
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.0);
                text = format!("corner stab: alternating far-left and far-right punches over a pitch-black centre {}", every(f.period));
            }
            Move::TriadStep => {
                f = MotionFx::preset(Shape::TriadStep);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 1.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.tail = if self.en.low { 0.0 } else { 0.35 };
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("triad march: three architectural blocks marching cleanly across the stage {}", every(f.period));
            }
            Move::ScanBeam => {
                f = MotionFx::preset(Shape::ScanBeam);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.reverse = rev;
                f.duty = if peak { 0.90 } else { high_duty };
                f.width = if self.en.low { 0.08 } else { 0.24 };
                f.tail = if self.en.low { 0.2 } else { 0.35 };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("razor scan beam: narrow zero-floor beam sweeping across the stage {}", every(f.period));
            }
            Move::PulseBurst => {
                f = MotionFx::preset(Shape::PulseBurst);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.duty = if peak { 0.65 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Along, 0.05);
                text = format!("pulse burst: short bright expanding burst into long blackout decay {}", every(f.period));
            }
            Move::BackbeatSnap => {
                f = MotionFx::preset(Shape::BackbeatSnap);
                f.period = self.quant(if peak { p0 / 2.0 } else { verse_p }, if peak { 2.0 } else { min_verse });
                f.slot = Slot::First;
                f.snap = true;
                (mode, lagk) = (BarMode::Across, 0.05);
                text = format!("backbeat snap: wedges hit on 1 & 3, vertical bars snap back on 2 & 4 {}", every(f.period));
            }
            Move::ConvergeFlash => {
                f = MotionFx::preset(Shape::ConvergeFlash);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("converge flash: outside-in pinch ending in a full-rig snap flash {}", every(f.period));
            }
            Move::ExpandCut => {
                f = MotionFx::preset(Shape::ExpandCut);
                f.period = self.quant(if peak { p0 } else { verse_p }, if peak { 4.0 } else { min_verse });
                f.duty = if peak { 0.85 } else { high_duty };
                f.snap = peak;
                (mode, lagk) = (BarMode::Across, 0.08);
                text = format!("expand cut: centre-out architectural open ending in a hard blackout cut {}", every(f.period));
            }
        }
        f.origin = a0;
        // [restraint] drops stay bilaterally symmetric (sym >= 0.9); grooves, verses, and non-drop choruses
        // are free to sweep directionally L↔R. Lounge (`calm_peaks`) mirrors drop substitutions too so
        // Lounge drop travel never exceeds Peak drop travel (`tests/energy.rs`).
        let one_way = x.n >= 3 && x.ci + 1 == x.n;
        let mut text = text;
        let mirror_drop = is_drop && (peak || self.en.calm_peaks);
        if mirror_drop && !one_way && !f.mirror && !f.shape.centred() {
            f.mirror = true;
            text.push_str("; mirrored, both halves of the stage together");
        }
        // Track-character shaping for directional L↔R sweeps: smooth/half-time/swung tracks
        // flow as eased waves with longer tails, while gritty/driving tracks cut sharply side-to-side.
        if is_directional(mv) && !f.mirror && !mirror_drop {
            if self.smooth && !self.gritty {
                f.snap = false;
                f.tail = (0.35 * f.period).clamp(0.25, 1.5);
                if self.bpm < 115.0 && matches!(mv, Move::Comet | Move::ScanBeam) {
                    f.duty = f.duty.max(0.75);
                }
            } else if self.gritty && !self.smooth {
                f.snap = true;
                f.tail = (0.12 * f.period).clamp(0.0, 0.25);
            } else if self.bpm < 115.0 && matches!(mv, Move::Comet | Move::ScanBeam) {
                f.duty = f.duty.max(0.7);
            }
        }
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
            if self.en.low {
                let floor = if matches!(mv, Move::Wave | Move::Fill) && !peak {
                    0.04
                } else if calm && !matches!(mv, Move::BoothCore | Move::SideColumns | Move::LowFloor | Move::UpperWall | Move::ScanBeam | Move::PulseBurst) {
                    0.06
                } else {
                    0.0
                };
                wfx.floor = (floor + self.en.floor).min(0.20);
                bfx.floor = 0.0;
            } else {
                // Rich saturated colour floor so the rig stays luminous between wide sweeping heads
                wfx.floor = if peak { 0.46 } else if calm { 0.32 } else { 0.38 };
                bfx.floor = if peak { 0.34 } else if calm { 0.22 } else { 0.28 };
            }
            if mv == Move::Groove {
                (wfx.steps, bfx.steps) = self.rhythm(a0, a1);
                if peak {
                    // [glide] in a drop the wedges swell on the beats only; hopping to the outer pairs on every note
                    // between them reads as flutter. The bars still answer in the gaps
                    wfx.steps.iter_mut().for_each(|m| *m &= 0x1111);
                }
                if self.en.low {
                    wfx.floor = self.en.floor.min(0.20);
                    bfx.floor = 0.0;
                } else {
                    wfx.floor = 0.42;
                    bfx.floor = 0.30;
                }
                bfx.slot = Slot::Second;
                if self.once {
                    (wfx.walk, bfx.walk) = (true, true);
                }
                // the notes between the beats take the neighbour hue, never white (white is for the hits)
                wfx.colors = match second.filter(|c| two && *c != Color::WHITE) {
                    Some(s) => vec![main, s],
                    None => vec![main],
                };
            } else if peak && x.has_kick && !self.low.is_empty() && mv != Move::UpperWall {
                wfx.steps = self.rhythm(a0, a1).0;
                if wfx.steps.iter().all(|m| *m == 0) {
                    wfx.steps.clear();
                }
            }
            if k != Color::BLACK && k != main && mv != Move::Groove && !peak && wfx.floor > 0.0 {
                wfx.colors.push(k);
                wfx.wash = true;
            }
        }
        // Peak drops open immediately into motion (ci == 0 never freezes); mid-drop holds are capped at 1 bar
        // and only fire when restraint > 0 (or in Lounge where hits are off).
        let hold = (((a1 - a0) / 8.0).floor() * 4.0).min(4.0) as f32;
        let holds = peak && x.ci > 0 && x.ci % 2 == 0 && hold >= 4.0 && (self.restraint > 0.0 || !self.en.hits) && !matches!(mv, Move::Groove | Move::ColourSweep);
        // [flash] Under the flash limit, reserve the 4-beat floor for whole-rig simultaneous flash shapes;
        // continuous travelling sweeps don't flash >= 25% of the rig simultaneously, so Peak drops can run at 2 beats.
        if self.once && mv != Move::Roll && mv != Move::Groove {
            let whole_rig_flash = matches!(
                mv,
                Move::Shutter
                    | Move::DoubleTap
                    | Move::StutterGate
                    | Move::BackbeatSnap
                    | Move::OddEvenColumns
                    | Move::FramePulse
                    | Move::MatrixGrid
                    | Move::CornerStab
                    | Move::SplitWall
                    | Move::ConvergeFlash
            );
            let min_p = if whole_rig_flash { 4.0 } else { 2.0 };
            if wfx.period < min_p {
                wfx.period = min_p;
                bfx.period = min_p;
            }
        }
        if !holds && mv != Move::Groove {
            if peak && self.en.hits && !wfx.steps.is_empty() {
                // Quarter-note kick pump on Peak flowing drop cues (<= 3 Hz at 145-150 BPM).
                wfx.steps.iter_mut().for_each(|m| *m &= 0x1111);
                if wfx.steps.iter().any(|m| *m != 0) {
                    wfx.pump = 0.35;
                } else {
                    wfx.steps.clear();
                }
            } else {
                wfx.steps.clear();
            }
        }
        // [glide] moves flow from light to light: a fifth of a pass, so each fade meets the next one, and long enough
        // to take several DMX frames (gritty/driving directional sweeps stay razor-sharp without glide blur)
        if wfx.snap && !(self.gritty && !self.smooth && is_directional(mv) && !wfx.mirror) {
            let g = (0.2 * wfx.period).clamp(0.7, 1.6).min(0.35 * wfx.period);
            (wfx.glide, bfx.glide) = (g, g);
        }
        // In Lounge, keep bars strictly without a floor wash; Peak keeps saturated colour floor.
        if self.en.low {
            bfx.floor = 0.0;
        }
        let (mode, lagk) = if self.whole_bars && mode != BarMode::Across { (BarMode::Across, 0.0) } else { (mode, lagk) };
        bfx.bars = mode;
        bfx.lag = lagk * bfx.period.min(8.0);
        if mv == Move::Answer || mv == Move::BackbeatSnap {
            bfx.slot = Slot::Second;
            if mv == Move::Answer && !sym_lock {
                bfx.reverse = !wfx.reverse;
            }
        }
        if mv == Move::CrossX {
            // True X-motion: wedges sweep one direction while bars sweep the opposite
            bfx.reverse = !wfx.reverse;
        }
        if holds {
            wfx.hold_for(hold, false);
            bfx.hold_for(hold, true);
            text.push_str(&format!("; stands still for the first {} bars, then moves", hold / 4.0));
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
        f.mirror = self.shape != S::Linear;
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
    // Diversify auto-generated Build cues across all 6 architectural build styles (seeded by seed + section index)
    // so Build 1 and Build 2 in the same song are NEVER identical.
    {
        let mut build_order: Vec<(usize, usize, f64, usize)> = vec![];
        for (ti, tr) in show.tracks.iter().enumerate() {
            for (ci, c) in tr.cues.iter().enumerate() {
                if let Some(Effect::Build(bp)) = &c.effect {
                    if !bp.user {
                        let mid = 0.5 * (c.start + c.end);
                        let si = show.sections.iter().position(|s| s.start <= mid && mid < s.end).unwrap_or(ci);
                        build_order.push((ti, ci, c.start, si));
                    }
                }
            }
        }
        if !build_order.is_empty() {
            build_order.sort_by(|a, b| a.2.total_cmp(&b.2));
            let first_si = build_order[0].3 as u64;
            let mut perm: [u8; 6] = [0, 1, 2, 3, 4, 5];
            let salt = p.seed ^ first_si.wrapping_mul(0x9E37_79B9) ^ 0xB01D_571E;
            for i in (1..6).rev() {
                let j = (crate::seeds::mix(salt, i as u64) as usize) % (i + 1);
                perm.swap(i, j);
            }
            for (occ, (ti, ci, _, _)) in build_order.into_iter().enumerate() {
                if let Some(Effect::Build(bp)) = &mut show.tracks[ti].cues[ci].effect {
                    bp.style = perm[occ % 6];
                }
            }
        }
    }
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
        .filter(|t| t.group == p.primary_group || t.group == p.secondary_group)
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
