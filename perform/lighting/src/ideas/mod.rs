//! [ideas] Auto building blocks ("Ideas"): the generator decides, per track, which of the building
//! blocks (batch 1, batch 2 and the pixel-bar patterns) to use, from the music, instead of a sheet
//! full of checkboxes. perform/LIGHTING_SCHEMES.md › "Ideas".
//!
//! 1. Every idea declares **when it fits** ([`fit`]): a precondition (the passage it needs exists:
//!    an exposed lead after the peak, a stop in the music, a long quiet passage …) and a fit score
//!    with a reason that names the place ("exposed lead after the first peak at 2:14"), plus its
//!    **intensity** (0 subtle … 1 bold) and the effect it shows for the scheme × effect affinity.
//! 2. A per-track **dramatic budget**: 2–4 signature ideas (Boldness 0 → 2 … 1 → 4; bold ideas
//!    need more boldness), chosen greedily by score with the [`compat`] table: pairings get a
//!    bonus, conflicts and redundancies are left out. Foundations (Leitmotif, Emotional
//!    Temperature, pixel patterns) don't count against the budget. Ideas the previous tracks of
//!    the set used (`recent`) score lower, so a set gets different signatures.
//! 3. [`IdeaPlan::params`] turns the picks into ordinary `GenParams` (`blocks.*.on`, `blocks2.*.on`,
//!    `emotion`, `pixels.amount`); the block passes then place themselves as always.
//! 4. [`IdeaPlan::report`] checks which picks actually fired (a block lane or pixel cues), fills
//!    in where, and writes `show.ideas` (the Generate sheet's chips, their whys, and what "+" may
//!    add).
//!
//! `ideas.mode` "manual" (the default for a params JSON without `ideas`, so every older setting
//! and show stays byte for byte) uses `blocks` / `blocks2` as given. The app sends "auto".

pub mod compat;

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::schemes::affinity::{affinity, EffectKind};
use crate::show::{Effect, SectionKind, Show};
use compat::Rel;

// ------------------------------------------------------------------ parameters

/// `GenParams.ideas`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct IdeaParams {
    /// "auto": the generator picks the blocks from the music; "manual": `blocks` / `blocks2` /
    /// `emotion` as given (the default, so older params keep their shows).
    pub mode: String,
    /// 0 = subtle (2 quiet ideas) … 1 = bold (4, the big gestures allowed).
    pub boldness: f32,
    /// Ideas the user dropped for this generation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
    /// Ideas the user asked for (always used, even over a conflict: the user wins).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
    /// Ideas the tracks before this one in the set used (repeats score lower).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
    /// Colour schemes the tracks before this one in the set used (the scheme planner varies them:
    /// 3–4 hue families per set). Read in manual mode too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_schemes: Vec<String>,
    /// [motif] Motifs ("pulse/centre_out") of the tracks before this one (the set varies them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_motifs: Vec<String>,
}

impl Default for IdeaParams {
    fn default() -> Self {
        IdeaParams { mode: "manual".into(), boldness: 0.5, without: vec![], with: vec![], recent: vec![], recent_schemes: vec![], recent_motifs: vec![] }
    }
}

impl IdeaParams {
    pub fn auto() -> IdeaParams {
        IdeaParams { mode: "auto".into(), ..Default::default() }
    }
    pub fn is_auto(&self) -> bool {
        self.mode == "auto"
    }
    /// Signature ideas per track at this boldness (2 … 4).
    pub fn budget(&self) -> usize {
        2 + (2.0 * self.boldness.clamp(0.0, 1.0)).round() as usize
    }
}

// ------------------------------------------------------------------ catalog

#[derive(Clone, Copy, Debug)]
pub struct Idea {
    pub id: &'static str,
    pub name: &'static str,
    pub name_ja: &'static str,
    /// 1 = blocks 11–20, 2 = batch 2, 3 = pixel bars.
    pub batch: u8,
    /// Counts against the dramatic budget (else a foundation: structure, not a gesture).
    pub signature: bool,
    /// 0 subtle … 1 bold: how loud a gesture it is (needs that much boldness).
    pub intensity: f32,
    /// Opt-in only: offered under "+", never picked by Auto (not judged in the room yet).
    pub opt_in: bool,
    /// What it shows, for the scheme × effect affinity.
    pub effect: Option<EffectKind>,
}

const fn idea(id: &'static str, name: &'static str, name_ja: &'static str, batch: u8, signature: bool, intensity: f32, opt_in: bool, effect: Option<EffectKind>) -> Idea {
    Idea { id, name, name_ja, batch, signature, intensity, opt_in, effect }
}

/// Every idea Auto can use. House Lights (a live override) and Slow Accretion (a set clock) aren't
/// per-track ideas: they stay in Advanced / the live pads.
pub const IDEAS: [Idea; 19] = [
    idea("earned_colour", "Earned Colour", "色は勝ち取るもの", 1, true, 0.6, false, None),
    idea("slow_sheet", "Slow Sheet", "スローシート", 1, true, 0.3, false, Some(EffectKind::Wave)),
    idea("unfurl", "Unfurl", "アンファール", 1, true, 0.4, false, Some(EffectKind::Reveal)),
    idea("compression", "Compression", "コンプレッション", 1, true, 0.5, false, Some(EffectKind::Aperture)),
    idea("zoetrope", "Zoetrope Accents", "ゾートロープ", 1, true, 0.9, false, Some(EffectKind::Zoetrope)),
    idea("single_source", "Single Source", "シングルソース", 1, true, 0.4, false, Some(EffectKind::SingleSource)),
    idea("note_lights", "Note Lights", "ノートライト", 1, true, 0.5, false, Some(EffectKind::Notes)),
    idea("freeze", "Freeze Frame", "フリーズフレーム", 1, true, 0.6, false, Some(EffectKind::Freeze)),
    idea("leitmotif", "Leitmotif", "ライトモチーフ", 2, false, 0.1, false, None),
    idea("emotional_temperature", "Emotional Temperature", "感情の温度", 2, false, 0.2, false, None),
    idea("listening_dark", "Listening Dark", "聴くための暗闇", 2, true, 0.8, false, Some(EffectKind::ListeningDark)),
    idea("pianissimo", "Pianissimo Drop", "ピアニッシモ・ドロップ", 2, true, 0.7, false, None),
    idea("timbre_light", "Timbre Light", "音色の光", 2, true, 0.4, false, Some(EffectKind::TimbreLight)),
    idea("physics_body", "Physics Body", "物理ボディ", 2, true, 0.5, false, Some(EffectKind::PhysicsBody)),
    idea("data_scroll", "Data Scroll", "データスクロール", 2, true, 0.6, false, Some(EffectKind::Scroll)),
    idea("ganzfeld", "Ganzfeld Drift", "ガンツフェルト・ドリフト", 2, true, 0.5, false, Some(EffectKind::Ganzfeld)),
    idea("contrast", "Simultaneous Contrast", "同時対比", 2, true, 0.6, true, Some(EffectKind::Contrast)),
    idea("afterimage", "Afterimage", "残像", 2, true, 0.8, true, Some(EffectKind::Afterimage)),
    idea("pixel_patterns", "Pixel patterns", "ピクセルパターン", 3, false, 0.3, false, Some(EffectKind::PixelReactive)),
];

/// Every idea: this catalog plus the registered spatial families (`spatial::ideas`). [spatial]
pub fn all() -> impl Iterator<Item = &'static Idea> {
    IDEAS.iter().chain(crate::spatial::ideas::IDEAS.iter()).chain(crate::accents::IDEAS.iter()) // [accents]
}

pub fn by_id(id: &str) -> Option<&'static Idea> {
    all().find(|i| i.id == id)
}

/// Ideas a style leans towards (+) and away from (−).
fn style_prior(style: &str, id: &str) -> f32 {
    let (like, dislike): (&[&str], &[&str]) = match style {
        "chill" => (&["listening_dark", "ganzfeld", "slow_sheet", "single_source", "note_lights", "emotional_temperature", "leitmotif", "physics_body"], &["zoetrope", "freeze", "compression"]),
        "party" => (&["zoetrope", "compression", "freeze", "timbre_light", "leitmotif", "pixel_patterns"], &["listening_dark", "ganzfeld", "single_source", "earned_colour", "pianissimo"]),
        "big_room" => (&["zoetrope", "compression", "freeze", "timbre_light", "leitmotif", "pianissimo", "pixel_patterns"], &["ganzfeld", "single_source", "note_lights"]),
        "restraint" => (&["earned_colour", "slow_sheet", "unfurl", "compression", "zoetrope", "single_source", "freeze", "leitmotif", "listening_dark", "pianissimo", "ganzfeld", "emotional_temperature"], &["data_scroll", "pixel_patterns"]),
        _ => (&["physics_body", "data_scroll", "timbre_light", "pianissimo", "compression", "freeze", "unfurl", "leitmotif", "emotional_temperature", "pixel_patterns"], &[]),
    };
    // white-until-the-drop is a restraint signature; elsewhere it makes the rig too white (the
    // reference board: white ≈ 10 % of the light)
    if id == "earned_colour" && style != "restraint" && !dislike.contains(&id) {
        return -0.15;
    }
    if like.contains(&id) {
        0.12
    } else if dislike.contains(&id) {
        -0.25
    } else {
        0.0
    }
}

// ------------------------------------------------------------------ the music, per section

struct Sec {
    kind: SectionKind,
    start: f64,
    end: f64,
    bars: f32,
    energy: f32,
    kick_absent: bool,
    hits_per_bar: f32,
    notes_per_bar: f32,
    notes: usize,
}

fn sections(a: &Analysis) -> Vec<Sec> {
    a.sections
        .iter()
        .map(|s| {
            let bars = s.bars.max(1) as f32;
            let count = |v: &mut dyn Iterator<Item = f64>| v.filter(|t| *t >= s.start && *t < s.end).count();
            let low = {
                let l = &a.curves.low;
                let (x, y) = (s.start_beat.min(l.len()), s.end_beat.min(l.len()));
                if y > x {
                    l[x..y].iter().sum::<f32>() / (y - x) as f32
                } else {
                    0.0
                }
            };
            let kicks = count(&mut a.kicks.iter().copied()) as f32 / bars;
            let notes = count(&mut a.notes.iter().map(|n| n.t));
            Sec {
                kind: s.kind,
                start: s.start,
                end: s.end,
                bars,
                energy: s.energy,
                kick_absent: low < 0.45 && kicks < 1.5,
                hits_per_bar: count(&mut a.hits.iter().map(|h| h.t)) as f32 / bars,
                notes_per_bar: notes as f32 / bars,
                notes,
            }
        })
        .collect()
}

/// "2:14".
pub fn clock(t: f64) -> String {
    let t = t.max(0.0).round() as i64;
    format!("{}:{:02}", t / 60, t % 60)
}

/// Why an idea fits this track: score 0..1, where (track seconds), reason EN / JA. `{at}` in a
/// reason is replaced with where the block actually fired.
#[derive(Clone, Debug)]
pub struct Fit {
    pub score: f32,
    pub at: f64,
    pub why: String,
    pub why_ja: String,
}

fn fits(score: f32, at: f64, why: String, why_ja: String) -> Option<Fit> {
    Some(Fit { score: score.clamp(0.0, 1.0), at, why, why_ja })
}

/// When an idea fits (None = the passage it needs isn't in this track).
pub fn fit(id: &str, a: &Analysis, p: &GenParams) -> Option<Fit> {
    let secs = sections(a);
    fit_in(id, a, p, &secs)
}

fn fit_in(id: &str, a: &Analysis, p: &GenParams, secs: &[Sec]) -> Option<Fit> {
    let n = secs.len();
    if n == 0 {
        return None;
    }
    let traits = (a.traits.len() == n).then_some(&a.traits);
    let drops: Vec<usize> = (0..n).filter(|&i| secs[i].kind == SectionKind::Drop).collect();
    let dur = a.duration.max(secs[n - 1].end).max(1.0);
    match id {
        "earned_colour" => {
            let di = *drops.iter().max_by(|&&x, &&y| secs[x].energy.total_cmp(&secs[y].energy))?;
            let frac = (secs[di].start / dur) as f32;
            if frac < 0.2 {
                return None; // the biggest drop opens the track: nothing to earn
            }
            let at = secs[di].start;
            fits(
                0.45 + 0.35 * (frac / 0.5).min(1.0) + if drops.len() >= 2 { 0.1 } else { 0.0 },
                at,
                format!("whites until the biggest drop at {} ({:.0} % energy), colour arrives there", clock(at), secs[di].energy * 100.0),
                format!("{} の最大のドロップ（エネルギー {:.0} %）まで白だけ、色はそこで現れる", clock(at), secs[di].energy * 100.0),
            )
        }
        "slow_sheet" => {
            let i = (0..n).find(|&i| {
                let s = &secs[i];
                s.bars >= p.blocks.slow_sheet.min_bars
                    && ((matches!(s.kind, SectionKind::Intro | SectionKind::Break) && (s.kick_absent || s.energy < 0.45))
                        || (matches!(s.kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge) && s.energy < 0.55 && p.movement < 0.4 && s.bars >= 16.0))
            })?;
            let s = &secs[i];
            fits(
                0.45 + 0.25 * (s.bars / 32.0).min(1.0),
                s.start,
                format!("a {:.0}-bar quiet {} at {{at}}: a soft warm band drifts across the rig, off the beat", s.bars, s.kind.as_str()),
                format!("{{at}} の {:.0} 小節の静かな{}：柔らかい暖色の帯が拍に関係なくリグを横切る", s.bars, kind_ja(s.kind)),
            )
        }
        "unfurl" => {
            let i = (1..n).find(|&i| !secs[i].kick_absent && (secs[i - 1].kick_absent || secs[i - 1].kind == SectionKind::Intro) && secs[i].kind != SectionKind::Drop)?;
            fits(
                0.5 + if secs[i - 1].bars >= 16.0 { 0.15 } else { 0.0 },
                secs[i].start,
                "the beat enters at {at} after a sparse start: the rig reveals itself pair by pair".into(),
                "{at} にまばらな始まりからビートが入る：リグが一組ずつ現れる".into(),
            )
        }
        "compression" => {
            let builds: Vec<usize> = (0..n.saturating_sub(1)).filter(|&i| secs[i].kind == SectionKind::Build && secs[i + 1].kind == SectionKind::Drop).collect();
            let first = *builds.first()?;
            let k = builds.len();
            fits(
                0.4 + 0.12 * (k.min(3) as f32) + 0.1 * p.build_drama.clamp(0.0, 1.0),
                secs[first].start,
                format!("{k} build{} into drops (first at {{at}}): the light closes to a slit, then opens on the drop", if k == 1 { "" } else { "s" }),
                format!("ドロップへのビルドが {k} 回（最初は {{at}}）：光が細く閉じ、ドロップで開く"),
            )
        }
        "zoetrope" => {
            if p.strobe < 0.6 && p.blocks.zoetrope.hard_only {
                return None; // flashes need the strobe setting (≥ 60 %)
            }
            let i = drops.iter().copied().filter(|&i| secs[i].energy >= 0.75 && secs[i].hits_per_bar >= 2.0).max_by(|&x, &y| secs[x].energy.total_cmp(&secs[y].energy))?;
            let s = &secs[i];
            fits(
                0.4 + 0.3 * ((s.energy - 0.75) / 0.25).clamp(0.0, 1.0) + 0.1 * (s.hits_per_bar / 4.0).min(1.0),
                s.start,
                format!("hard drop at {{at}} with {:.1} snare hits per bar: black, one white flash per hit", s.hits_per_bar),
                format!("{{at}} のハードなドロップ（1 小節に {:.1} 回のスネア）：暗転してヒットごとに白く 1 回光る", s.hits_per_bar),
            )
        }
        "single_source" => {
            let i = (0..n).find(|&i| matches!(secs[i].kind, SectionKind::Intro | SectionKind::Break) && secs[i].kick_absent && secs[i].energy < 0.35)?;
            let s = &secs[i];
            fits(
                0.45 + if s.bars >= 16.0 { 0.15 } else { 0.0 },
                s.start,
                format!("a near-silent {} at {{at}} ({:.0} % energy, no kick): one warm light, breathing", s.kind.as_str(), s.energy * 100.0),
                format!("{{at}} のほぼ無音の{}（エネルギー {:.0} %、キックなし）：暖かい 1 灯が呼吸する", kind_ja(s.kind), s.energy * 100.0),
            )
        }
        "note_lights" => {
            let nl = &p.blocks.note_lights;
            let i = (0..n).find(|&i| {
                let s = &secs[i];
                s.kind != SectionKind::Drop && s.kick_absent && s.notes >= 8 && s.notes_per_bar >= nl.min_per_bar && s.notes_per_bar <= nl.max_per_bar
            })?;
            let s = &secs[i];
            fits(
                0.55 + 0.15 * (s.bars / 16.0).min(1.0),
                s.start,
                format!("a melodic passage at {{at}} ({:.1} notes per bar, no kick): each note lights the wedge its pitch maps to", s.notes_per_bar),
                format!("{{at}} のメロディ（1 小節に {:.1} 音、キックなし）：音ごとに音高のウェッジが光る", s.notes_per_bar),
            )
        }
        "freeze" => {
            let bps = a.bpm.max(1.0) / 60.0;
            let gaps: Vec<f64> = a.gaps.iter().filter(|g| (g.end - g.start) * bps >= 0.25).map(|g| g.start).collect();
            let first = *gaps.first()?;
            let k = gaps.len();
            fits(
                0.45 + 0.1 * (k.min(3) as f32),
                first,
                format!("{k} stop{} in the music (first at {{at}}): the light freezes with it", if k == 1 { "" } else { "s" }),
                format!("音楽が {k} 回止まる（最初は {{at}}）：光も一緒に止まる"),
            )
        }
        "leitmotif" => {
            let t = traits?;
            let mut count = std::collections::BTreeMap::<u8, usize>::new();
            for x in t.iter() {
                *count.entry(x.motif).or_insert(0) += 1;
            }
            let biggest = count.values().copied().max().unwrap_or(0);
            if n >= 4 && biggest * 10 >= n * 7 {
                return None; // one loop throughout: nothing to recall
            }
            let ret = (1..n).find(|&i| t[..i].iter().any(|y| y.motif == t[i].motif))?;
            let returns = (1..n).filter(|&i| t[..i].iter().any(|y| y.motif == t[i].motif)).count();
            let letter = summit_analysis::dramaturgy::motif_letter(t[ret].motif);
            fits(
                0.5 + 0.08 * (returns.min(4) as f32),
                secs[ret].start,
                format!("music returns {returns}× (motif {letter} first comes back at {{at}}): returns keep their look"),
                format!("音楽が {returns} 回戻る（モチーフ {letter} が最初に戻るのは {{at}}）：戻った部分は同じルック"),
            )
        }
        "emotional_temperature" => {
            let t = traits?;
            let clear: Vec<usize> = (0..n).filter(|&i| t[i].key_clarity >= p.blocks2.emotional_temperature.min_clarity).collect();
            if clear.len() * 10 < n * 4 {
                return None; // the key is too unclear to read a mood from
            }
            let vs: Vec<f32> = clear.iter().map(|&i| crate::blocks2::gen::valence(&t[i], a.bpm)).collect();
            let spread = vs.iter().cloned().fold(f32::MIN, f32::max) - vs.iter().cloned().fold(f32::MAX, f32::min);
            let minor = t.iter().filter(|x| x.mode < 0.0).count() * 2 > n;
            fits(
                0.35 + 0.4 * (spread / 0.6).min(1.0) + 0.1 * clear.len() as f32 / n as f32,
                secs[clear[0]].start,
                format!("a clear key in {} of {n} sections, {}: the palette follows the harmony", clear.len(), if spread > 0.3 { "moods that change" } else if minor { "mostly minor" } else { "mostly major" }),
                format!("{n} セクション中 {} で調がはっきり（{}）：パレットが和声に従う", clear.len(), if spread > 0.3 { "気分が変わる" } else if minor { "ほぼ短調" } else { "ほぼ長調" }),
            )
        }
        "listening_dark" => {
            let t = traits?;
            let loudest = |it: &mut dyn Iterator<Item = usize>| {
                it.fold(None::<usize>, |b, i| match b {
                    Some(j) if secs[j].energy >= secs[i].energy - 0.02 => Some(j),
                    _ => Some(i),
                })
            };
            let peak = loudest(&mut drops.iter().copied()).or_else(|| loudest(&mut (0..n)))?;
            let si = (peak + 1..n).filter(|&i| t[i].lead_alone && secs[i].bars >= 4.0 && secs[i].kind != SectionKind::Intro).max_by(|&x, &y| t[x].lead_score.total_cmp(&t[y].lead_score))?;
            let (l0, l1) = t[si].lead_beats;
            if l1 < l0 + 16 {
                return None;
            }
            fits(
                0.5 + 0.35 * t[si].lead_score.clamp(0.0, 1.0),
                secs[si].start,
                format!("exposed lead after the {} peak at {{at}}: the room goes black to listen", if drops.first() == Some(&peak) { "first" } else { "biggest" }),
                format!("{{at}}、ピーク後にリードだけが残る：部屋を暗くして聴かせる"),
            )
        }
        "pianissimo" => {
            if drops.len() < 2 {
                return None;
            }
            // a first drop at 12 % reads as a broken show anywhere but in the hold-back style: elsewhere it is
            // the user's to add (+), never Auto's (it took the first drop of 35 in 112 tracks)
            if p.style != "restraint" && !p.ideas.with.iter().any(|w| w == "pianissimo") {
                return None;
            }
            let (d1, d2) = (drops[0], drops[1]);
            let (e1, e2) = (secs[d1].energy, secs[d2].energy);
            if (e1 - e2).abs() > 0.2 || e1 > e2 + 0.05 {
                return None; // the first drop is the bigger one
            }
            fits(
                0.5 + 0.2 * (1.0 - (e1 - e2).abs() / 0.2),
                secs[d1].start,
                format!("two drops of similar size ({} and {}): the first at {{at}} plays at {:.0} %, the second hits full", clock(secs[d1].start), clock(secs[d2].start), p.blocks2.pianissimo.level * 100.0),
                format!("同じくらいの 2 つのドロップ（{} と {}）：{{at}} の最初は {:.0} %、2 つ目で全開", clock(secs[d1].start), clock(secs[d2].start), p.blocks2.pianissimo.level * 100.0),
            )
        }
        "timbre_light" => {
            let t = traits?;
            if a.timbre.per_beat == 0 || a.timbre.flatness.is_empty() {
                return None;
            }
            let hit: Vec<usize> = (0..n)
                .filter(|&i| {
                    let s = &secs[i];
                    let riser = a.risers.iter().any(|r| r.end > s.start && r.start < s.end);
                    let calm = matches!(s.kind, SectionKind::Verse | SectionKind::Other);
                    riser || (!calm && t[i].flatness_sd > 0.25) || (t[i].flatness > 0.45 && s.kind == SectionKind::Build) || (t[i].centroid_range > 0.5 && matches!(s.kind, SectionKind::Build | SectionKind::Break | SectionKind::Intro | SectionKind::Outro))
                })
                .collect();
            let first = *hit.first()?;
            let k = hit.len();
            fits(
                0.4 + 0.08 * (k.min(4) as f32),
                secs[first].start,
                format!("risers and filter sweeps in {k} section{} (first at {{at}}): noise becomes grain, sweeps move the colour temperature", if k == 1 { "" } else { "s" }),
                format!("{k} セクションにライザーとフィルター（最初は {{at}}）：ノイズは粒子に、スイープは色温度に"),
            )
        }
        "physics_body" | "data_scroll" => {
            let t = traits?;
            let groove = |i: usize| {
                let s = &secs[i];
                matches!(s.kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge | SectionKind::Intro | SectionKind::Outro) && s.bars >= 8.0 && s.energy >= 0.12 && !t[i].lead_alone
            };
            let percussive = |i: usize| t[i].key_clarity < 0.5 || matches!(secs[i].kind, SectionKind::Intro | SectionKind::Outro);
            let hit: Vec<usize> = if id == "data_scroll" {
                (0..n)
                    .filter(|&i| {
                        let density_ok = (3.0..=12.0).contains(&t[i].onset_density) || (3.0..=12.0).contains(&(t[i].kick_density * 2.0));
                        groove(i) && percussive(i) && density_ok && secs[i].energy < 0.8 && t[i].kick_density >= 0.5
                    })
                    .collect()
            } else {
                (0..n).filter(|&i| groove(i) && !percussive(i)).collect()
            };
            let first = *hit.first()?;
            let k = hit.len();
            if id == "data_scroll" {
                fits(
                    0.4 + 0.08 * (k.min(4) as f32),
                    secs[first].start,
                    format!("{k} percussive groove{} without a clear key (first at {{at}}): the drums scroll across the rig as data", if k == 1 { "" } else { "s" }),
                    format!("調のはっきりしないパーカッシブなグルーヴが {k} 個（最初は {{at}}）：ドラムがデータとしてリグを流れる"),
                )
            } else {
                fits(
                    0.4 + 0.08 * (k.min(4) as f32) + 0.1 * p.movement.clamp(0.0, 1.0),
                    secs[first].start,
                    format!("{k} groove{} with harmony (first at {{at}}): a body of light the kick pushes and friction stops", if k == 1 { "" } else { "s" }),
                    format!("和声のあるグルーヴが {k} 個（最初は {{at}}）：キックが押し、摩擦で止まる光の塊"),
                )
            }
        }
        "ganzfeld" => {
            let t = traits?;
            let quiet = |i: usize| {
                let s = &a.sections[i];
                !matches!(s.kind, SectionKind::Drop | SectionKind::Build | SectionKind::Chorus) && s.energy < 0.5 && (s.low < 0.45 || t[i].kick_density < 1.0)
            };
            let mut best: Option<(usize, f32)> = None;
            let mut i = 0;
            while i < n {
                if !quiet(i) {
                    i += 1;
                    continue;
                }
                let mut j = i;
                let mut bars = 0.0;
                while j < n && quiet(j) {
                    bars += secs[j].bars;
                    j += 1;
                }
                if best.is_none_or(|b| bars > b.1) {
                    best = Some((i, bars));
                }
                i = j;
            }
            let (i, bars) = best?;
            if bars < p.blocks2.ganzfeld.min_bars {
                return None;
            }
            fits(
                0.45 + 0.25 * (bars / 48.0).min(1.0),
                secs[i].start,
                format!("a {bars:.0}-bar quiet passage at {{at}}: one colour that drifts too slowly to notice"),
                format!("{{at}} の {bars:.0} 小節の静かな部分：気づかないほどゆっくり漂う一色"),
            )
        }
        "contrast" => {
            let i = (0..n).filter(|&i| matches!(secs[i].kind, SectionKind::Verse | SectionKind::Other | SectionKind::Bridge) && secs[i].bars >= 8.0).min_by(|&x, &y| secs[x].energy.total_cmp(&secs[y].energy))?;
            fits(
                0.5,
                secs[i].start,
                "a calm groove at {at}: grey bars inside a coloured surround look tinted (opt-in: try the Perception test first)".into(),
                "{at} の落ち着いたグルーヴ：色の中のグレーのバーが色づいて見える（オプトイン：先に知覚テストを）".into(),
            )
        }
        "afterimage" => {
            let mpb = 60.0 / a.bpm.max(1.0);
            let i = (0..n.saturating_sub(1)).find(|&i| {
                matches!(secs[i].kind, SectionKind::Build | SectionKind::Break) && secs[i + 1].kind == SectionKind::Drop && secs[i].bars >= 8.0 && secs[i].bars as f64 * 4.0 * mpb >= 20.0
            })?;
            fits(
                0.5,
                secs[i].start,
                "a long build into a drop at {at}: a still colour, then neutral light shows its afterimage (opt-in: try the Perception test first)".into(),
                "{at} のドロップへの長いビルド：静止した色の後、ニュートラルな光に残像が見える（オプトイン：先に知覚テストを）".into(),
            )
        }
        "pixel_patterns" => {
            let (amount, _) = p.pixels.resolved(&p.style);
            if amount <= 0.0 {
                return None;
            }
            let i = (0..n).find(|&i| matches!(secs[i].kind, SectionKind::Drop | SectionKind::Chorus | SectionKind::Build | SectionKind::Break))?;
            fits(
                0.35 + 0.5 * amount,
                secs[i].start,
                "patterns on the pixel bars from {at}, coloured from the scheme (shockwaves on kicks, sparks on snares, slow ones in breaks)".into(),
                "{at} からピクセルバーにパターン、色はスキームから（キックで衝撃波、スネアで火花、ブレイクではゆっくり）".into(),
            )
        }
        _ => crate::spatial::ideas::fit(id, a, p).or_else(|| crate::accents::fit(id, a, p)), // [spatial] [accents]
    }
}

fn kind_ja(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "イントロ",
        SectionKind::Break => "ブレイク",
        SectionKind::Build => "ビルド",
        SectionKind::Drop => "ドロップ",
        SectionKind::Outro => "アウトロ",
        SectionKind::Chorus => "サビ",
        _ => "セクション",
    }
}

fn hash01(a: u64, b: &str) -> f32 {
    let mut h = a ^ 0x9E37_79B9_7F4A_7C15;
    for c in b.bytes() {
        h = (h ^ c as u64).wrapping_mul(0x100_0000_01B3);
    }
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

// ------------------------------------------------------------------ choosing

/// One idea in the plan (a pick, or one "+" may add).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct IdeaPick {
    pub id: String,
    pub name: String,
    pub name_ja: String,
    /// "Listening Dark: exposed lead after the first peak at 2:14; pairs with Pianissimo Drop".
    pub why: String,
    pub why_ja: String,
    /// Where it first acts (track seconds).
    pub at: f64,
    pub score: f32,
    /// Counts against the dramatic budget.
    pub signature: bool,
    /// The user asked for it ("+").
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
}

/// What Auto did for a track (`show.ideas`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct IdeasReport {
    pub boldness: f32,
    /// Signature ideas allowed at this boldness.
    pub budget: usize,
    pub picked: Vec<IdeaPick>,
    /// Ideas "+" may add: they fit the track and conflict with no pick.
    pub offer: Vec<IdeaPick>,
    /// Left out and why ("Data Scroll: conflicts with Physics Body (…)").
    pub notes: Vec<String>,
}

struct Cand {
    idea: &'static Idea,
    fit: Fit,
    score: f32,
    forced: bool,
}

/// The picks for one track and how to apply them.
pub struct IdeaPlan {
    picks: Vec<Cand>,
    offer: Vec<Cand>,
    notes: Vec<String>,
    boldness: f32,
    budget: usize,
}

/// The track's home scheme under these params (the most used one), for the affinity term.
fn home_scheme(a: &Analysis, p: &GenParams) -> Option<&'static crate::schemes::Scheme> {
    let mut q = p.clone();
    q.ideas.mode = "manual".into();
    let sp = crate::schemes::plan::plan(a, &q)?;
    let mut best: Option<(&'static crate::schemes::Scheme, usize)> = None;
    for c in &sp.sections {
        let k = sp.sections.iter().filter(|x| x.scheme.id == c.scheme.id).count();
        if best.is_none_or(|b| k > b.1) {
            best = Some((c.scheme, k));
        }
    }
    best.map(|b| b.0)
}

/// Auto's choice for this track; None when `ideas.mode` isn't "auto".
pub fn choose(a: &Analysis, p: &GenParams) -> Option<IdeaPlan> {
    let ip = &p.ideas;
    if !ip.is_auto() || a.sections.is_empty() {
        return None;
    }
    let b = ip.boldness.clamp(0.0, 1.0);
    let budget = ip.budget();
    let secs = sections(a);
    // the scheme the track will most likely wear, with no blocks on yet
    let mut base = p.clone();
    clear_blocks(&mut base);
    let scheme = home_scheme(a, &base);
    let mut cands: Vec<Cand> = vec![];
    let mut notes = vec![];
    for idea in all() {
        if ip.without.iter().any(|w| w == idea.id) {
            continue;
        }
        let forced = ip.with.iter().any(|w| w == idea.id);
        let Some(mut fit) = fit_in(idea.id, a, p, &secs) else {
            if forced {
                let f = Fit { score: 0.0, at: 0.0, why: "asked for, though the track has no obvious place for it".into(), why_ja: "指定されたが、この曲には明確な場所がない".into() };
                cands.push(Cand { idea, fit: f, score: 1.0, forced });
            }
            continue;
        };
        let mut s = fit.score + style_prior(&p.style, idea.id);
        // boldness: loud gestures need it; bold settings favour them a little
        s -= (idea.intensity - (0.35 + 0.65 * b)).max(0.0) * 1.2;
        s += 0.1 * (b - 0.5) * idea.intensity;
        // the scheme × effect affinity (LIGHTING_SCHEMES.md)
        if let (Some(sc), Some(e)) = (scheme, idea.effect) {
            let (aff, _) = affinity(sc, e);
            s += 0.15 * (aff - 0.5);
            if aff >= 0.75 {
                fit.why = format!("{}; suits {}", fit.why, sc.name);
                fit.why_ja = format!("{}；{}に合う", fit.why_ja, sc.name_ja);
            }
        }
        // a set gets different signatures
        let repeats = ip.recent.iter().filter(|r| *r == idea.id).count() as f32;
        if idea.signature {
            s -= 0.15 * repeats;
        }
        s += 0.04 * (hash01(crate::seeds::stream(p, crate::seeds::IDEAS), idea.id) - 0.5);
        cands.push(Cand { idea, fit, score: s, forced });
    }
    // forced first, then greedily by score (+ a bonus for pairing with what's picked)
    let mut picks: Vec<Cand> = vec![];
    let mut rest: Vec<Cand> = vec![];
    for c in cands {
        if c.forced {
            picks.push(c);
        } else {
            rest.push(c);
        }
    }
    let conflicts = |picks: &[Cand], id: &str| picks.iter().find_map(|q| compat::rel(q.idea.id, id).filter(|r| r.0 != Rel::Pair).map(|r| (q.idea, r)));
    // a forced idea removes nothing forced, but its conflicts never get picked
    let mut sigs = picks.iter().filter(|c| c.idea.signature).count();
    // signatures first (the gestures), then the foundations around them
    let mut foundations = false;
    loop {
        let bonus = |c: &Cand| picks.iter().filter(|q| matches!(compat::rel(q.idea.id, c.idea.id), Some((Rel::Pair, ..)))).count() as f32 * 0.08;
        let mut best: Option<(usize, f32)> = None;
        for (k, c) in rest.iter().enumerate() {
            if c.idea.opt_in || c.idea.signature == foundations || (c.idea.signature && sigs >= budget) {
                continue;
            }
            let s = c.score + bonus(c);
            if s >= 0.45 && best.is_none_or(|b| s > b.1) {
                best = Some((k, s));
            }
        }
        let Some((k, s)) = best else {
            if foundations {
                break;
            }
            foundations = true;
            continue;
        };
        let c = rest.remove(k);
        if let Some((other, (rel, why, _))) = conflicts(&picks, c.idea.id) {
            notes.push(format!("{}: {} {} ({why})", c.idea.name, if rel == Rel::Conflict { "conflicts with" } else { "says the same as" }, other.name));
            rest.push(Cand { score: f32::MIN, ..c }); // stays out of the picks, but "+" knows it fits
            continue;
        }
        // [motif] one motif per track: a second movement language only once (its one moment)
        if crate::motif::active(p) && crate::motif::MOTION_IDEAS.contains(&c.idea.id) {
            if let Some(q) = picks.iter().find(|q| crate::motif::MOTION_IDEAS.contains(&q.idea.id)) {
                notes.push(format!("{}: a second movement language next to {} (the motif keeps one contrasting moment)", c.idea.name, q.idea.name));
                rest.push(Cand { score: f32::MIN, ..c });
                continue;
            }
        }
        if c.idea.signature {
            sigs += 1;
        }
        picks.push(Cand { score: s, ..c });
    }
    for c in rest.iter().filter(|c| c.score > f32::MIN && !c.idea.opt_in && c.score >= 0.45 && c.idea.signature && sigs >= budget) {
        notes.push(format!("{}: fits ({:.2}) but the track's budget is {budget} signature ideas", c.idea.name, c.score));
    }
    // "+": everything that fits and doesn't conflict with a pick
    let offer: Vec<Cand> = rest.into_iter().filter(|c| conflicts(&picks, c.idea.id).is_none_or(|(_, r)| r.0 == Rel::Redundant)).collect();
    let mut offer = offer;
    offer.sort_by(|x, y| y.fit.score.total_cmp(&x.fit.score));
    Some(IdeaPlan { picks, offer, notes, boldness: b, budget })
}

/// Every Auto-managed block off (House Lights and Slow Accretion are left as they are).
fn clear_blocks(q: &mut GenParams) {
    let b = &mut q.blocks;
    b.earned_colour.on = false;
    b.slow_sheet.on = false;
    b.unfurl.on = false;
    b.compression.on = false;
    b.zoetrope.on = false;
    b.single_source.on = false;
    b.note_lights.on = false;
    b.freeze.on = false;
    for x in ["leitmotif", "listening_dark", "pianissimo", "timbre_light", "physics_body", "data_scroll", "ganzfeld", "contrast", "afterimage"] {
        q.blocks2.set(x, false);
    }
    q.emotion = 0.0;
    crate::spatial::ideas::clear(q); // [spatial]
    crate::accents::clear(q); // [accents]
}

fn set_on(q: &mut GenParams, id: &str, p: &GenParams) {
    if crate::spatial::ideas::set_on(q, id) || crate::accents::set_on(q, id) {
        return; // [spatial] [accents]
    }
    let b = &mut q.blocks;
    match id {
        "earned_colour" => b.earned_colour.on = true,
        "slow_sheet" => b.slow_sheet.on = true,
        "unfurl" => b.unfurl.on = true,
        "compression" => b.compression.on = true,
        "zoetrope" => b.zoetrope.on = true,
        "single_source" => b.single_source.on = true,
        "note_lights" => b.note_lights.on = true,
        "freeze" => b.freeze.on = true,
        "emotional_temperature" => q.emotion = if p.emotion > 0.0 { p.emotion } else { crate::blocks2::gen::RESTRAINT_EMOTION },
        "pixel_patterns" => {}
        x => q.blocks2.set(x, true),
    }
}

impl IdeaPlan {
    pub fn ids(&self) -> Vec<&'static str> {
        self.picks.iter().map(|c| c.idea.id).collect()
    }

    /// The params the generator runs with: the picks as ordinary block settings.
    pub fn params(&self, p: &GenParams) -> GenParams {
        let mut q = p.clone();
        clear_blocks(&mut q);
        for c in &self.picks {
            set_on(&mut q, c.idea.id, p);
        }
        if !self.picks.iter().any(|c| c.idea.id == "pixel_patterns") {
            q.pixels.amount = 0.0;
        } else if p.pixels.amount < 0.0 {
            let (amount, _) = p.pixels.resolved(&p.style);
            q.pixels.amount = (amount * (0.7 + 0.6 * self.boldness)).clamp(0.0, 1.0);
        }
        q
    }

    /// After generation: which picks fired, where, and the why; writes `show.ideas`.
    pub fn report(&self, a: &Analysis, show: &mut Show) {
        let secs_of = |b: f64| a.beat_offset + (b + a.downbeat_phase as f64) * a.beat_period();
        let fired = |id: &str| -> Option<f64> {
            if id == "pixel_patterns" {
                let mut first: Option<f64> = None;
                for tr in &show.tracks {
                    for c in tr.cues.iter().filter(|c| matches!(c.effect, Some(Effect::Pixel(_)))) {
                        first = Some(first.map_or(c.start, |f: f64| f.min(c.start)));
                    }
                }
                return first.map(secs_of);
            }
            show.blocks.iter().filter(|s| s.block == id).map(|s| s.start).reduce(f64::min).map(secs_of)
        };
        let mut rep = IdeasReport { boldness: self.boldness, budget: self.budget, notes: self.notes.clone(), ..Default::default() };
        let mut live: Vec<(&Cand, f64)> = vec![];
        for c in &self.picks {
            match fired(c.idea.id) {
                Some(t) => live.push((c, t)),
                None => rep.notes.push(format!("{}: picked, but found no place once the other ideas had theirs", c.idea.name)),
            }
        }
        for (c, t) in &live {
            let pairs: Vec<&Idea> = live.iter().filter(|(q, _)| q.idea.id != c.idea.id && matches!(compat::rel(q.idea.id, c.idea.id), Some((Rel::Pair, ..)))).map(|(q, _)| q.idea).collect();
            let at = clock(*t);
            let mut why = format!("{}: {}", c.idea.name, c.fit.why.replace("{at}", &at));
            let mut why_ja = format!("{}：{}", c.idea.name_ja, c.fit.why_ja.replace("{at}", &at));
            if !pairs.is_empty() {
                why.push_str(&format!("; pairs with {}", pairs.iter().map(|i| i.name).collect::<Vec<_>>().join(" and ")));
                why_ja.push_str(&format!("；{}と組む", pairs.iter().map(|i| i.name_ja).collect::<Vec<_>>().join("・")));
            }
            if c.forced {
                why.push_str(" (asked for)");
                why_ja.push_str("（指定）");
            }
            rep.picked.push(IdeaPick { id: c.idea.id.into(), name: c.idea.name.into(), name_ja: c.idea.name_ja.into(), why, why_ja, at: *t, score: c.score.max(0.0), signature: c.idea.signature, forced: c.forced });
        }
        for c in &self.offer {
            let at = clock(c.fit.at);
            rep.offer.push(IdeaPick {
                id: c.idea.id.into(),
                name: c.idea.name.into(),
                name_ja: c.idea.name_ja.into(),
                why: format!("{}: {}", c.idea.name, c.fit.why.replace("{at}", &at)),
                why_ja: format!("{}：{}", c.idea.name_ja, c.fit.why_ja.replace("{at}", &at)),
                at: c.fit.at,
                score: c.fit.score,
                signature: c.idea.signature,
                forced: false,
            });
        }
        let names: Vec<&str> = rep.picked.iter().map(|x| x.name.as_str()).collect();
        show.meta.notes.push(format!("ideas (auto, boldness {:.0} %): {}", self.boldness * 100.0, if names.is_empty() { "none fit".to_string() } else { names.join(" · ") }));
        show.ideas = Some(rep);
    }
}

/// The catalog for the UI: ideas, their names, and the compatibility table.
pub fn catalog() -> serde_json::Value {
    serde_json::json!({
        "ideas": all().map(|i| serde_json::json!({ "id": i.id, "name": i.name, "name_ja": i.name_ja, "batch": i.batch, "signature": i.signature, "intensity": i.intensity, "opt_in": i.opt_in })).collect::<Vec<_>>(),
        "compat": compat::rows(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_symmetric_and_known() {
        for (a, b, ..) in compat::TABLE {
            assert!(by_id(a).is_some() && by_id(b).is_some(), "{a} / {b}");
            assert!(compat::rel(b, a).is_some());
        }
        assert_eq!(compat::rel("data_scroll", "physics_body").unwrap().0, Rel::Conflict);
        assert_eq!(compat::rel("pianissimo", "listening_dark").unwrap().0, Rel::Pair);
    }

    #[test]
    fn budget_scales_with_boldness() {
        let mut p = IdeaParams::auto();
        p.boldness = 0.0;
        assert_eq!(p.budget(), 2);
        p.boldness = 1.0;
        assert_eq!(p.budget(), 4);
    }
}
