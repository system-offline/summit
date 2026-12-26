//! [spatial] The spatial families as Ideas (registered into `ideas::all()`), the Pixel effects
//! toggle, and their compatibility rows.
//!
//! - **Mirror sweeps** (`pair_sweeps`, wedges): builds sweep the mirror pairs in (or out),
//!   accelerating; drops send a ring from the centre (or onto it) on every downbeat; quiet parts
//!   get one sparse sweep every two bars.
//! - **Waterfall & rise** (`pixel_waterfall`), **Bar sweeps** (`pixel_sweeps`), **Glitter & level**
//!   (`pixel_glitter`): three pixel-bar languages. One per track (they're redundant with each other
//!   and with the generic Pixel patterns), each with its own variation per section kind.
//!
//! All four are signatures: they count against the dramatic budget, so Auto uses them on some
//! tracks, not all. The Generate sheet's **Pixel effects** (`spatial.pixel_fx`): "auto" lets Auto
//! decide; "off" keeps the bars whole-bar (no pixel ideas, no pixel patterns); "on" asks for the
//! best-fitting pixel language.

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::ideas::compat::Rel;
use crate::ideas::{Fit, Idea};
use crate::schemes::affinity::EffectKind;
use crate::show::SectionKind;

/// `GenParams.spatial`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SpatialParams {
    /// The Generate sheet's "Pixel effects": "auto" (default) | "on" | "off".
    pub pixel_fx: String,
    /// Manual mode / set by Auto's picks.
    pub pair_sweeps: bool,
    pub pixel_waterfall: bool,
    pub pixel_sweeps: bool,
    pub pixel_glitter: bool,
}

impl Default for SpatialParams {
    fn default() -> Self {
        SpatialParams { pixel_fx: "auto".into(), pair_sweeps: false, pixel_waterfall: false, pixel_sweeps: false, pixel_glitter: false }
    }
}

impl SpatialParams {
    /// The pixel language in use (one per track), if any.
    pub fn pixel_language(&self) -> Option<&'static str> {
        if self.pixel_fx == "off" {
            return None;
        }
        if self.pixel_waterfall {
            Some("pixel_waterfall")
        } else if self.pixel_sweeps {
            Some("pixel_sweeps")
        } else if self.pixel_glitter {
            Some("pixel_glitter")
        } else {
            None
        }
    }
}

const fn idea(id: &'static str, name: &'static str, name_ja: &'static str, intensity: f32, effect: EffectKind) -> Idea {
    Idea { id, name, name_ja, batch: 4, signature: true, intensity, opt_in: false, effect: Some(effect) }
}

pub const PIXEL_IDEAS: [&str; 3] = ["pixel_waterfall", "pixel_sweeps", "pixel_glitter"];

pub const IDEAS: [Idea; 4] = [
    idea("pair_sweeps", "Mirror sweeps", "ミラースイープ", 0.5, EffectKind::Chase),
    idea("pixel_waterfall", "Waterfall & rise", "滝と上昇", 0.35, EffectKind::PixelFlow),
    idea("pixel_sweeps", "Bar sweeps", "バースイープ", 0.45, EffectKind::PixelFlow),
    idea("pixel_glitter", "Glitter & level", "きらめきとレベル", 0.5, EffectKind::PixelReactive),
];

/// Compatibility rows (same shape as `ideas::compat::TABLE`).
pub const TABLE: &[(&str, &str, Rel, &str, &str)] = &[
    ("pair_sweeps", "pixel_sweeps", Rel::Pair, "the bars answer the wedges with the same mirror sweep: one movement across the whole rig", "バーがウェッジと同じミラースイープで応える：リグ全体で一つの動き"),
    ("pair_sweeps", "physics_body", Rel::Conflict, "two motion languages on the same wedges: pick one per track", "同じウェッジに二つの動きの言語：曲ごとにどちらか一つ"),
    ("pair_sweeps", "data_scroll", Rel::Conflict, "two motion languages on the same wedges: pick one per track", "同じウェッジに二つの動きの言語：曲ごとにどちらか一つ"),
    ("pixel_waterfall", "pixel_patterns", Rel::Redundant, "one pixel language per track: the waterfall is it", "ピクセルの言語は曲ごとに一つ：ここでは滝"),
    ("pixel_sweeps", "pixel_patterns", Rel::Redundant, "one pixel language per track: the bar sweeps are it", "ピクセルの言語は曲ごとに一つ：ここではバースイープ"),
    ("pixel_glitter", "pixel_patterns", Rel::Redundant, "one pixel language per track: glitter and level are it", "ピクセルの言語は曲ごとに一つ：ここではきらめきとレベル"),
    ("pixel_waterfall", "pixel_sweeps", Rel::Redundant, "one pixel language per track", "ピクセルの言語は曲ごとに一つ"),
    ("pixel_waterfall", "pixel_glitter", Rel::Redundant, "one pixel language per track", "ピクセルの言語は曲ごとに一つ"),
    ("pixel_sweeps", "pixel_glitter", Rel::Redundant, "one pixel language per track", "ピクセルの言語は曲ごとに一つ"),
];

pub fn rel(a: &str, b: &str) -> Option<(Rel, &'static str, &'static str)> {
    TABLE.iter().find(|(x, y, ..)| (*x == a && *y == b) || (*x == b && *y == a)).map(|(_, _, r, en, ja)| (*r, *en, *ja))
}

/// `ideas::set_on` for these ids (true = handled).
pub fn set_on(q: &mut GenParams, id: &str) -> bool {
    let s = &mut q.spatial;
    match id {
        "pair_sweeps" => s.pair_sweeps = true,
        "pixel_waterfall" => s.pixel_waterfall = true,
        "pixel_sweeps" => s.pixel_sweeps = true,
        "pixel_glitter" => s.pixel_glitter = true,
        _ => return false,
    }
    true
}

/// `ideas::clear_blocks`.
pub fn clear(q: &mut GenParams) {
    let s = &mut q.spatial;
    s.pair_sweeps = false;
    s.pixel_waterfall = false;
    s.pixel_sweeps = false;
    s.pixel_glitter = false;
}

// ------------------------------------------------------------------ the music

/// Per analysis section: kicks and hats per bar.
pub(crate) struct Drums {
    pub kicks_per_bar: Vec<f32>,
    pub hats_per_bar: Vec<f32>,
}

pub(crate) fn drums(a: &Analysis) -> Drums {
    let near = |t: f64, l: &[f64]| {
        let i = l.partition_point(|&x| x < t - 0.04);
        i < l.len() && l[i] <= t + 0.04
    };
    let hit_ts: Vec<f64> = a.hits.iter().map(|h| h.t).collect();
    let mut kicks_per_bar = vec![];
    let mut hats_per_bar = vec![];
    for s in &a.sections {
        let bars = s.bars.max(1) as f32;
        let k = a.kicks.iter().filter(|&&t| t >= s.start && t < s.end).count() as f32;
        let h = a.onsets.iter().filter(|&&t| t >= s.start && t < s.end && !near(t, &a.kicks) && !near(t, &hit_ts)).count() as f32;
        kicks_per_bar.push(k / bars);
        hats_per_bar.push(h / bars);
    }
    Drums { kicks_per_bar, hats_per_bar }
}

fn fits(score: f32, at: f64, why: String, why_ja: String) -> Option<Fit> {
    Some(Fit { score: score.clamp(0.0, 1.0), at, why, why_ja })
}

/// When a spatial idea fits (None = not this track, or not this id).
pub fn fit(id: &str, a: &Analysis, p: &GenParams) -> Option<Fit> {
    if !IDEAS.iter().any(|i| i.id == id) {
        return None;
    }
    if PIXEL_IDEAS.contains(&id) && p.spatial.pixel_fx == "off" {
        return None;
    }
    let secs = &a.sections;
    let n = secs.len();
    if n == 0 {
        return None;
    }
    let d = drums(a);
    let drops: Vec<usize> = (0..n).filter(|&i| matches!(secs[i].kind, SectionKind::Drop | SectionKind::Chorus)).collect();
    let build_into_drop = (0..n.saturating_sub(1)).find(|&i| secs[i].kind == SectionKind::Build && secs[i].bars >= 4 && drops.contains(&(i + 1)));
    let quiet = (0..n).find(|&i| matches!(secs[i].kind, SectionKind::Break | SectionKind::Intro) && secs[i].bars >= 8 && secs[i].energy < 0.55);
    let clock = crate::ideas::clock;
    match id {
        "pair_sweeps" => {
            let di = *drops.iter().find(|&&i| d.kicks_per_bar[i] >= 2.0)?;
            let at = build_into_drop.map(|i| secs[i].start).unwrap_or(secs[di].start);
            let score = 0.42 + if build_into_drop.is_some() { 0.18 } else { 0.0 } + 0.06 * (drops.len().min(3) as f32 - 1.0) + 0.12 * (p.movement - 0.5);
            fits(
                score,
                at,
                format!("{} into the drop at {}: mirror pairs sweep between the edges and the centre, accelerating; on the drop a ring on every downbeat ({:.0} kicks/bar)", if build_into_drop.is_some() { "a build from {at}" } else { "from {at}" }, clock(secs[di].start), d.kicks_per_bar[di]),
                format!("{} {} のドロップへ：鏡像のペアが外側と中央の間を加速しながらスイープし、ドロップでは小節頭ごとにリング（1 小節 {:.0} キック）", if build_into_drop.is_some() { "{at} からのビルドで" } else { "{at} から" }, clock(secs[di].start), d.kicks_per_bar[di]),
            )
        }
        "pixel_waterfall" => {
            let i = quiet.or(build_into_drop)?;
            let mean_e = secs.iter().map(|s| s.energy).sum::<f32>() / n as f32;
            let score = 0.38 + if quiet.is_some() { 0.18 } else { 0.0 } + if build_into_drop.is_some() { 0.12 } else { 0.0 } - 0.25 * (mean_e - 0.6).max(0.0);
            fits(
                score,
                secs[i].start,
                "segments cascade down the bars from {at} (a wave across the five), the bars fill up through the build, faster on the drop".into(),
                "{at} からセグメントがバーを流れ落ち（5 本に波）、ビルドで満ち、ドロップで速く".into(),
            )
        }
        "pixel_sweeps" => {
            let di = *drops.iter().max_by(|&&x, &&y| d.kicks_per_bar[x].total_cmp(&d.kicks_per_bar[y]))?;
            if d.kicks_per_bar[di] < 3.0 {
                return None;
            }
            let score = 0.4 + 0.15 * ((d.kicks_per_bar[di] - 3.0) / 1.0).clamp(0.0, 1.0) + 0.1 * (p.movement - 0.5);
            fits(
                score,
                secs[di].start,
                format!("a four-on-the-floor drop at {{at}} ({:.0} kicks/bar): the bars sweep in mirror pairs, rings open from the middle of each bar", d.kicks_per_bar[di]),
                format!("{{at}} の四つ打ちのドロップ（1 小節 {:.0} キック）：バーが鏡像のペアでスイープし、各バーの中央からリングが開く", d.kicks_per_bar[di]),
            )
        }
        "pixel_glitter" => {
            let i = (0..n).filter(|&i| secs[i].bars >= 4).max_by(|&x, &y| d.hats_per_bar[x].total_cmp(&d.hats_per_bar[y]))?;
            let hats = d.hats_per_bar[i];
            if hats < 4.5 {
                return None;
            }
            let bass = drops.iter().map(|&i| secs[i].low).fold(0.0f32, f32::max);
            let score = 0.25 + 0.15 * ((hats - 4.5) / 5.0).clamp(0.0, 1.0) + 0.05 * bass.clamp(0.0, 1.0);
            fits(
                score,
                secs[i].start,
                format!("busy hats at {{at}} ({hats:.0} a bar): segments glitter on every hat; on the drops the bars meter the bass"),
                format!("{{at}} の細かいハイハット（1 小節 {hats:.0}）：ハットごとにセグメントがきらめき、ドロップではバーが低音を表示"),
            )
        }
        _ => None,
    }
}

/// The Pixel effects toggle applied before Auto chooses (None = nothing to change).
pub fn prepare(a: &Analysis, p: &GenParams) -> Option<GenParams> {
    match p.spatial.pixel_fx.as_str() {
        "off" => {
            let mut q = p.clone();
            for id in PIXEL_IDEAS.iter().chain(["pixel_patterns"].iter()) {
                if !q.ideas.without.iter().any(|w| w == id) {
                    q.ideas.without.push((*id).into());
                }
                q.ideas.with.retain(|w| w != id);
            }
            q.pixels.amount = 0.0;
            q.spatial.pixel_waterfall = false;
            q.spatial.pixel_sweeps = false;
            q.spatial.pixel_glitter = false;
            Some(q)
        }
        "on" => {
            let have = |q: &GenParams| q.spatial.pixel_language().is_some() || PIXEL_IDEAS.iter().any(|id| q.ideas.with.iter().any(|w| w == id));
            if have(p) {
                return None;
            }
            let best = PIXEL_IDEAS.iter().filter(|id| !p.ideas.without.iter().any(|w| w == *id)).filter_map(|id| fit(id, a, p).map(|f| (*id, f.score))).max_by(|x, y| x.1.total_cmp(&y.1));
            let id = best.map(|b| b.0).unwrap_or("pixel_waterfall");
            let mut q = p.clone();
            if q.ideas.is_auto() {
                q.ideas.with.push(id.into());
            } else {
                set_on(&mut q, id);
            }
            Some(q)
        }
        _ => None,
    }
}
