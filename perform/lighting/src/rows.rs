//! [rows] The Generate sheet's **Effects** rows (Lighting settings review, 2026-12-20): one
//! Auto / On / Off switch per family of light you *see*, so every light on the rig traces back to
//! exactly one row:
//!
//! | Row | What it covers |
//! |---|---|
//! | Chases | the motif's chase, run and alternate looks (classic chase / run / alternate / sparkle / rainbow) |
//! | Pulses | the motif's pulse looks and the kick pulses |
//! | Sweeps & moves | the 11 Motion moves, Mirror sweeps and the phrase-end fills |
//! | Along the bars | anything that lights part of a bar: pixel patterns, Waterfall / Bar sweeps / Glitter, moves drawn on the bars |
//! | Builds | build drama, Roll, the build strobe ramp, wash to white |
//! | Blackout before drop | the black beat before a drop |
//! | Accents | accent punctuation (opt-in: Off by default) |
//! | Big moments | the signature Ideas (Listening Dark, Zoetrope…) |
//!
//! Plain washes (the colour under everything) belong to no row: Feel and Colours set them; the
//! drop's white hit and impact flashes are **Flash** (`strobe`).
//!
//! `GenParams.rows` is `None` in params saved before the rows existed: those generate exactly as
//! they always did. With rows, [`resolve`] turns them (and **Busy**, stored in `movement`) into the
//! older parameters the passes read, and a few passes read the rows directly (motif families,
//! phrase-end fills, the build strobe ramp).

use serde::{Deserialize, Serialize};

use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect};

/// One row's switch: "auto" (the generator decides per track), "on" (use it wherever it fits,
/// preferred), "off" (never). Big moments also takes "hand": the Expert window's hand-picked ideas.
pub type Switch = String;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EffectRows {
    pub chases: Switch,
    pub pulses: Switch,
    pub moves: Switch,
    pub bars: Switch,
    pub builds: Switch,
    pub blackout: Switch,
    pub accents: Switch,
    pub moments: Switch,
}

impl Default for EffectRows {
    fn default() -> Self {
        let a = || "auto".to_string();
        EffectRows { chases: a(), pulses: a(), moves: a(), bars: a(), builds: a(), blackout: a(), accents: "off".into(), moments: a() }
    }
}

/// The rows, in the sheet's order.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Row {
    Chases,
    Pulses,
    Moves,
    Bars,
    Builds,
    Blackout,
    Accents,
    Moments,
}

impl Row {
    pub const ALL: [Row; 8] = [Row::Chases, Row::Pulses, Row::Moves, Row::Bars, Row::Builds, Row::Blackout, Row::Accents, Row::Moments];

    pub fn id(self) -> &'static str {
        match self {
            Row::Chases => "chases",
            Row::Pulses => "pulses",
            Row::Moves => "moves",
            Row::Bars => "bars",
            Row::Builds => "builds",
            Row::Blackout => "blackout",
            Row::Accents => "accents",
            Row::Moments => "moments",
        }
    }

    pub fn from_id(s: &str) -> Option<Row> {
        Row::ALL.iter().copied().find(|r| r.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Row::Chases => "Chases",
            Row::Pulses => "Pulses",
            Row::Moves => "Sweeps & moves",
            Row::Bars => "Along the bars",
            Row::Builds => "Builds",
            Row::Blackout => "Blackout before drop",
            Row::Accents => "Accents",
            Row::Moments => "Big moments",
        }
    }
}

impl EffectRows {
    pub fn get(&self, r: Row) -> &str {
        match r {
            Row::Chases => &self.chases,
            Row::Pulses => &self.pulses,
            Row::Moves => &self.moves,
            Row::Bars => &self.bars,
            Row::Builds => &self.builds,
            Row::Blackout => &self.blackout,
            Row::Accents => &self.accents,
            Row::Moments => &self.moments,
        }
    }

    pub fn set(&mut self, r: Row, v: &str) {
        let s = v.to_string();
        match r {
            Row::Chases => self.chases = s,
            Row::Pulses => self.pulses = s,
            Row::Moves => self.moves = s,
            Row::Bars => self.bars = s,
            Row::Builds => self.builds = s,
            Row::Blackout => self.blackout = s,
            Row::Accents => self.accents = s,
            Row::Moments => self.moments = s,
        }
    }

    pub fn off(&self, r: Row) -> bool {
        self.get(r) == "off"
    }

    pub fn on(&self, r: Row) -> bool {
        self.get(r) == "on"
    }
}

/// Is this row switched off in these params? (false without rows: the old params.)
pub fn off(p: &GenParams, r: Row) -> bool {
    p.rows.as_ref().is_some_and(|x| x.off(r))
}

pub fn on(p: &GenParams, r: Row) -> bool {
    p.rows.as_ref().is_some_and(|x| x.on(r))
}

/// The signature ideas that are **Big moments** (the rest of `ideas::IDEAS` are foundations that
/// shape colour, or belong to another row: pixel patterns → Along the bars).
pub fn moment_ideas() -> Vec<&'static str> {
    crate::ideas::IDEAS.iter().filter(|i| i.signature).map(|i| i.id).collect()
}

/// The Effects row an idea or a timeline lane (`Show::blocks[].block`) belongs to.
pub fn row_of_lane(id: &str) -> Option<Row> {
    // colour foundations (a theme per section, warm / cool with the harmony): Colours, not an Effects row
    if matches!(id, "leitmotif" | "emotional_temperature") {
        return None;
    }
    if id == "motion_roll" {
        return Some(Row::Builds);
    }
    if id.starts_with("motion_") || id == "pair_sweeps" {
        return Some(Row::Moves);
    }
    if crate::spatial::ideas::PIXEL_IDEAS.contains(&id) || id == "pixel_patterns" || id.starts_with("pixel") {
        return Some(Row::Bars);
    }
    if id == crate::accents::IDEA_ID || id == "accents" {
        return Some(Row::Accents);
    }
    if id == "build" {
        return Some(Row::Builds);
    }
    if crate::ideas::by_id(id).is_some_and(|i| i.signature) || crate::blocks::catalog().iter().any(|b| b.id == id) || crate::blocks2::gen::catalog().iter().any(|b| b.id == id) {
        return Some(Row::Moments);
    }
    None
}

/// The rows a cue comes from (`group`: the cue's track group; `bars`: the params' secondary
/// group). Empty = a plain wash or a Flash hit (Feel / Colours / Flash, no Effects row).
pub fn rows_of(group: &str, bars: &str, c: &Cue) -> Vec<Row> {
    use crate::motif::Family as F;
    let on_bars = group == bars;
    match &c.effect {
        Some(Effect::Motif(fx)) => match fx.family {
            F::Chase | F::Run | F::Alternate => vec![Row::Chases],
            F::Pulse => vec![Row::Pulses],
            F::Wash => vec![],
        },
        Some(Effect::Chase { .. } | Effect::Run { .. } | Effect::Alternate { .. } | Effect::Sparkle { .. } | Effect::Rainbow { .. }) => vec![Row::Chases],
        Some(Effect::Pulse { .. }) => vec![Row::Pulses],
        Some(Effect::Motion(m)) => {
            let mut v = vec![Row::Moves];
            if on_bars && m.bars != crate::motion::BarMode::Across {
                v.push(Row::Bars);
            }
            v
        }
        Some(Effect::Sweep(_)) => vec![Row::Moves],
        Some(Effect::Pixel(_)) => vec![Row::Bars],
        Some(Effect::Build(_)) => vec![Row::Builds],
        Some(Effect::Accent(fx)) => {
            let mut v = vec![Row::Accents];
            let climbs = fx.shape == crate::accents::Shape::Swell && fx.y0 < fx.y1 - 1e-4;
            let band = fx.shape == crate::accents::Shape::Ping && (fx.y0 > 1e-4 || fx.y1 < 1.0 - 1e-4);
            if on_bars && (climbs || band) {
                v.push(Row::Bars);
            }
            v
        }
        Some(_) => vec![Row::Moments],
        None => {
            if c.strobe.is_some() && c.intensity_to.is_some() {
                vec![Row::Builds] // the strobe ramp at the end of a build
            } else if group == "all" && c.color == Color::BLACK && c.intensity <= 0.0 && c.end - c.start <= 2.0 + 1e-6 {
                // the beat (two in Big room) of black before a drop; longer darkness is no light at all
                vec![Row::Blackout]
            } else {
                vec![]
            }
        }
    }
}

/// The params the passes read: the rows and Busy laid onto the older parameters. Params without
/// rows come back unchanged.
pub fn resolve(p: &GenParams) -> GenParams {
    let Some(r) = p.rows.clone() else { return p.clone() };
    let mut q = p.clone();
    let preset = GenParams::preset(&p.style);
    // Busy (stored in `movement`) also sets what Boldness and the pixel amount did, as the same
    // step away from the feel's own values (so a feel's preset plays exactly as it always has)
    let d = p.movement - preset.movement;
    q.ideas.boldness = (0.5 + d).clamp(0.0, 1.0);
    if q.pixels.amount < 0.0 {
        let (amount, _) = preset.pixels.resolved(&p.style);
        q.pixels.amount = (amount + d).clamp(0.0, 1.0);
    }
    // Sweeps & moves
    let without = |q: &mut GenParams, id: &str| {
        if !q.ideas.without.iter().any(|w| w == id) {
            q.ideas.without.push(id.to_string());
        }
        q.ideas.with.retain(|w| w != id);
    };
    match r.moves.as_str() {
        "off" => {
            q.motion.mode = "off".into();
            q.spatial.pair_sweeps = false;
            without(&mut q, "pair_sweeps");
        }
        _ => q.motion.mode = "auto".into(),
    }
    // Along the bars: the Pixel effects switch (off = every bar one colour; `motion::gen`, `pixels::gen`)
    q.spatial.pixel_fx = match r.bars.as_str() {
        "off" => "off",
        "on" => "on",
        _ => "auto",
    }
    .into();
    if r.bars == "off" {
        without(&mut q, "pixel_patterns");
    }
    // Builds: drama, Roll and the strobe ramp (the ramp is gated in `generate`)
    match r.builds.as_str() {
        "off" => {
            q.build_drama = 0.0;
            if !q.motion.off.iter().any(|m| m == "roll") {
                q.motion.off.push("roll".into());
            }
        }
        "on" => q.build_drama = q.build_drama.max(0.6),
        _ => {}
    }
    q.blackout_before_drop = match r.blackout.as_str() {
        "on" => true,
        "off" => false,
        _ => preset.blackout_before_drop,
    };
    q.accents.mode = match r.accents.as_str() {
        "on" => "on",
        "off" => "off",
        _ => "auto",
    }
    .into();
    // Big moments: Auto picks from the music; Off drops every signature idea (pixel ideas, mirror
    // sweeps and accents keep their own rows); "hand" = the Expert window's blocks as given
    match r.moments.as_str() {
        "hand" => q.ideas.mode = "manual".into(),
        m => {
            q.ideas.mode = "auto".into();
            if m == "off" {
                for id in moment_ideas() {
                    without(&mut q, id);
                }
            } else if m == "on" {
                q.ideas.boldness = q.ideas.boldness.max(0.85);
            }
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_round_trip_and_default_accents_off() {
        let r = EffectRows::default();
        assert_eq!(r.accents, "off");
        assert_eq!(r.chases, "auto");
        let j = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<EffectRows>(&j).unwrap(), r);
        for row in Row::ALL {
            assert_eq!(Row::from_id(row.id()), Some(row));
        }
    }

    #[test]
    fn params_without_rows_resolve_unchanged() {
        let p = GenParams::preset("party");
        assert_eq!(resolve(&p), p);
    }

    #[test]
    fn lanes_map_to_one_row() {
        assert_eq!(row_of_lane("motion_comet"), Some(Row::Moves));
        assert_eq!(row_of_lane("motion_roll"), Some(Row::Builds));
        assert_eq!(row_of_lane("pixel_waterfall"), Some(Row::Bars));
        assert_eq!(row_of_lane("pair_sweeps"), Some(Row::Moves));
        assert_eq!(row_of_lane("zoetrope"), Some(Row::Moments));
        assert_eq!(row_of_lane("listening_dark"), Some(Row::Moments));
    }
}

// ------------------------------------------------------------------ preview

/// The synthetic story track (intro, grooves, builds, drops, a break) the sheet's preview plays.
fn story() -> &'static crate::analysis::Analysis {
    static A: std::sync::OnceLock<crate::analysis::Analysis> = std::sync::OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        crate::analysis::analyse_pcm_v3(&pcm, sr, bpm, off)
    })
}

/// The Generate sheet's preview: these params on a stand-in track, one bar of one section
/// (`kind`: "intro" | "groove" | "build" | "drop"), `frames` samples of the 10 wedges and 5 bars
/// (RGB 0..1 × level), whether the bars light along their length there, and a line saying what
/// plays. JSON: `{section, frames: [{wedges: [[r,g,b]…], bars: [[r,g,b]…]}], along, line}`.
pub fn preview(p: &GenParams, kind: &str, frames: usize) -> serde_json::Value {
    use crate::show::SectionKind as K;
    let a = story();
    let show = crate::generate::generate_with(a, p);
    let want = |k: K| match kind {
        "intro" => k == K::Intro,
        "build" => k == K::Build,
        "groove" => matches!(k, K::Verse | K::Chorus | K::Other | K::Bridge),
        _ => k == K::Drop,
    };
    let Some(sec) = show.sections.iter().find(|s| want(s.kind)).or(show.sections.first()).cloned() else {
        return serde_json::json!({"frames": [], "line": "", "along": false});
    };
    // a bar near the middle of the section (a build: its last stretch)
    let len = sec.end - sec.start;
    let at = if sec.kind == K::Build { (sec.end - 8.0).max(sec.start) } else { sec.start + ((len / 2.0) / 4.0).floor() * 4.0 };
    let bars_group = p.secondary_group.clone();
    let along = show.tracks.iter().filter(|t| t.group == bars_group).flat_map(|t| &t.cues).any(|c| {
        c.start <= at + 2.0 && at + 2.0 < c.end && rows_of(&bars_group, &bars_group, c).contains(&Row::Bars)
    });
    let lanes: Vec<String> = show.blocks.iter().filter(|b| b.start <= at + 2.0 && at + 2.0 < b.end).map(|b| b.block.clone()).collect();
    let motif = show.motif.as_ref().map(|m| m.name.clone()).unwrap_or_default();
    let label = sec.label.clone();
    let compiled = crate::show::CompiledShow::new(show);
    let rgb = |l: &crate::show::Look| {
        let c = l.color;
        let k = l.intensity.clamp(0.0, 1.0);
        let r = (c[0] + c[3] + c[4]).min(1.0) * k;
        let g = (c[1] + c[3] + 0.6 * c[4]).min(1.0) * k;
        let b = (c[2] + c[3]).min(1.0) * k;
        [r, g, b]
    };
    let n = frames.clamp(1, 64);
    let fr: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            let beat = at + 4.0 * i as f64 / n as f64;
            let ms = compiled.show.to_ms(beat);
            let looks = crate::generate::sample_rig(&compiled, p, 10, 5, ms);
            let w: Vec<[f32; 3]> = looks[..10].iter().map(rgb).collect();
            let b: Vec<[f32; 3]> = looks[10..].iter().map(rgb).collect();
            serde_json::json!({"wedges": w, "bars": b})
        })
        .collect();
    serde_json::json!({"section": label, "motif": motif, "lanes": lanes, "along": along, "frames": fr})
}
