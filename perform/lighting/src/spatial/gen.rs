//! [spatial] Generator pass: places the picked spatial families (Mirror sweeps on the wedges, one
//! pixel language on the bars) as variations of one idea per track. Runs right before the generic
//! pixel patterns (`pixels::gen::apply`), after the building blocks, and skips their spans; its own
//! lanes keep the generic patterns out of its sections.
//!
//! Per track: one direction (in or out) for both the wedges and the bars. Per section:
//!
//! | section | wedges (Mirror sweeps) | bars (the pixel language) |
//! |---|---|---|
//! | intro / break / outro | sparse statement: one stepped sweep over a bar, every 2 bars | the calm form (slow cascade / scan / glitter) |
//! | build | pairs sweep on the beat, accelerating (½ then ¼ of a beat) | rising fill (bar pairs accelerating for Bar sweeps) |
//! | drop 1 | a ring bursts from the centre (or collapses onto it) on every downbeat | the full form (cascade on the beat / bar pairs on 8ths / VU) |
//! | later drops | escalated: every half bar, the other way, the answer colour alternating | mirrored and faster |
//! | grooves (Movement ≥ 0.55) | left ↔ right or odd / even on the beat | the groove form |

use crate::analysis::Analysis;
use crate::blocks::BlockSpan;
use crate::generate::GenParams;
use crate::pixels::{Pattern, PixelFx, PxDir, PxEvents};
use crate::show::{Color, Cue, Effect, GroupTrack, SectionKind, Show};

use super::{Family, SweepFx};

fn h(seed: u64, k: u64) -> f32 {
    crate::pixels::effects::h3(seed, 0x5EA7 ^ k, 3)
}

fn track_of(show: &Show, group: &str) -> Option<usize> {
    show.tracks.iter().position(|t| t.group == group)
}

/// Main colour and level of the look on `group` at beat `b`.
fn look_at(show: &Show, group: &str, b: f64) -> Option<(Color, f32)> {
    let t = &show.tracks[track_of(show, group)?];
    let c = t.cues.iter().find(|c| c.start <= b && b < c.end && c.intensity > 0.0)?;
    let col = match &c.effect {
        Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) if !colors.is_empty() => colors[0],
        _ => c.color,
    };
    Some((col, c.intensity.max(c.intensity_to.unwrap_or(0.0))))
}

/// Distinct non-black colours used on `group` in [a, b), in order of time.
fn colours_in(show: &Show, group: &str, a: f64, b: f64) -> Vec<Color> {
    let mut out: Vec<Color> = vec![];
    let Some(ti) = track_of(show, group) else { return out };
    for c in show.tracks[ti].cues.iter().filter(|c| c.start < b && a < c.end && c.intensity > 0.0) {
        let mut push = |x: Color| {
            if x != Color::BLACK && !out.contains(&x) {
                out.push(x);
            }
        };
        match &c.effect {
            Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) => colors.iter().for_each(|x| push(*x)),
            _ => push(c.color),
        }
    }
    out
}

/// Replace [a, b) on the group's (first) track with `cues`.
fn replace(show: &mut Show, group: &str, a: f64, b: f64, cues: Vec<Cue>) {
    let ti = match track_of(show, group) {
        Some(i) => i,
        None => {
            show.tracks.push(GroupTrack { group: group.into(), cues: vec![] });
            show.tracks.len() - 1
        }
    };
    let tr = &mut show.tracks[ti];
    let mut out = Vec::with_capacity(tr.cues.len() + cues.len());
    for c in &tr.cues {
        if c.end <= a || c.start >= b {
            out.push(c.clone());
            continue;
        }
        if let Some(l) = crate::edit::slice_cue(c, f64::NEG_INFINITY, a) {
            out.push(l);
        }
        if let Some(r) = crate::edit::slice_cue(c, b, f64::INFINITY) {
            out.push(r);
        }
    }
    out.extend(cues);
    out.sort_by(|x, y| x.start.total_cmp(&y.start));
    tr.cues = out;
}

/// Kicks, hats and per-beat bands for a pixel cue over show beats [s, e) (cue-relative beats).
fn events(a: &Analysis, s: f64, e: f64) -> PxEvents {
    let sb = |t: f64| a.beat_at(t) - a.downbeat_phase as f64;
    let rel = |it: &mut dyn Iterator<Item = f64>| -> Vec<f32> {
        let mut v: Vec<f32> = it.map(sb).filter(|b| *b >= s && *b < e).map(|b| ((b - s) * 64.0).round() as f32 / 64.0).collect();
        v.dedup();
        v
    };
    let near = |t: f64, l: &[f64]| {
        let i = l.partition_point(|&x| x < t - 0.04);
        i < l.len() && l[i] <= t + 0.04
    };
    let hit_ts: Vec<f64> = a.hits.iter().map(|h| h.t).collect();
    let kicks = rel(&mut a.kicks.iter().copied());
    let hats = rel(&mut a.onsets.iter().copied().filter(|&t| !near(t, &a.kicks) && !near(t, &hit_ts)));
    let i0 = (s + a.downbeat_phase as f64).floor().max(0.0) as usize;
    let n = (e - s).ceil().max(0.0) as usize + 1;
    let q = |v: &Vec<f32>, i: usize| (v.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    let c = &a.curves;
    let trip: Vec<[u8; 3]> = (i0..i0 + n).map(|i| [q(&c.low, i), q(&c.mid, i), q(&c.high, i)]).collect();
    PxEvents { kicks, hats, bands: PxEvents::encode_bands(&trip), ..Default::default() }
}

#[derive(Clone, Copy, PartialEq)]
enum Var {
    Statement,
    Build,
    Drop,
    Escalated,
    Groove,
}

fn pixel_for(lang: &str, v: Var, inward: bool) -> (PixelFx, &'static str) {
    let mut f;
    let why: &'static str;
    match (lang, v) {
        ("pixel_waterfall", Var::Build) | ("pixel_glitter", Var::Build) => {
            f = PixelFx::preset(Pattern::Rise);
            f.mirror = !inward;
            why = "the bars fill bottom to top, one step a beat";
        }
        ("pixel_waterfall", Var::Statement) => {
            f = PixelFx::preset(Pattern::Cascade);
            f.speed_beats = 4.0;
            f.decay = 0.6;
            why = "a slow cascade, one fall a bar, the bars as a wave";
        }
        ("pixel_waterfall", Var::Drop) => {
            f = PixelFx::preset(Pattern::Cascade);
            f.speed_beats = 1.0;
            f.density = 0.5;
            f.decay = 0.35;
            why = "segments fall on every beat, two drops a beat, the five bars a wave";
        }
        ("pixel_waterfall", Var::Escalated) => {
            f = PixelFx::preset(Pattern::Cascade);
            f.speed_beats = 0.5;
            f.density = 0.5;
            f.decay = 0.3;
            f.mirror = true;
            why = "escalated: twice as fast, the wave from the centre bar out";
        }
        ("pixel_waterfall", Var::Groove) => {
            f = PixelFx::preset(Pattern::Cascade);
            f.speed_beats = 4.0;
            why = "a calm cascade every bar";
        }
        ("pixel_sweeps", Var::Statement) => {
            f = PixelFx::preset(Pattern::Scan);
            f.speed_beats = 4.0;
            why = "a comet scans the bars once a bar";
        }
        ("pixel_sweeps", Var::Build) => {
            f = PixelFx::preset(Pattern::BarPairs);
            f.direction = if inward { PxDir::In } else { PxDir::Out };
            f.gravity = 2.0 / 3.0;
            why = "bar pairs sweep on the beat, accelerating";
        }
        ("pixel_sweeps", Var::Drop) => {
            f = PixelFx::preset(Pattern::BarPairs);
            f.direction = if inward { PxDir::In } else { PxDir::Out };
            f.speed_beats = 0.5;
            why = "bar pairs sweep on the 8ths with the wedges";
        }
        ("pixel_sweeps", Var::Escalated) => {
            f = PixelFx::preset(Pattern::CentreOut);
            f.speed_beats = 1.0;
            f.mirror = true;
            f.direction = if inward { PxDir::In } else { PxDir::Out };
            why = "escalated: rings open in every bar on the beat, staggered from the centre";
        }
        ("pixel_sweeps", Var::Groove) => {
            f = PixelFx::preset(Pattern::CentreOut);
            f.speed_beats = 4.0;
            why = "a calm ring from the middle of each bar every bar";
        }
        ("pixel_glitter", Var::Drop) => {
            f = PixelFx::preset(Pattern::Vu);
            why = "each bar meters the bass with the kick";
        }
        ("pixel_glitter", Var::Escalated) => {
            f = PixelFx::preset(Pattern::Vu);
            f.mirror = true;
            why = "escalated: the meters open from the middle of the bars both ways";
        }
        ("pixel_glitter", Var::Statement) => {
            f = PixelFx::preset(Pattern::Scan);
            f.speed_beats = 4.0;
            why = "a sparse scan across the bars once a bar";
        }
        _ => {
            f = PixelFx::preset(Pattern::BarPairs);
            f.direction = if inward { PxDir::In } else { PxDir::Out };
            f.speed_beats = 1.0;
            why = "bar pairs sweep on the beat";
        }
    }
    (f, why)
}

/// [flash] The same picture with no segment lit more than once every `hit` beats (the flash limit's pace).
fn within(f: &mut PixelFx, hit: f32) {
    let heads = if f.pattern == Pattern::Cascade { 1.0 + (2.0 * f.density.clamp(0.0, 1.0)).round() } else { 1.0 };
    f.speed_beats = f.speed_beats.max(heads * hit);
    f.gravity = 0.0;
}

fn idea_name(id: &str) -> &'static str {
    match id {
        "pixel_waterfall" => "waterfall & rise",
        "pixel_sweeps" => "bar sweeps",
        _ => "glitter & level",
    }
}

/// Place the spatial families (no-op unless Mirror sweeps or a pixel language is on).
pub fn apply(a: &Analysis, p: &GenParams, show: &mut Show) {
    let sp = &p.spatial;
    let lang = sp.pixel_language();
    if (!sp.pair_sweeps && lang.is_none()) || show.sections.is_empty() {
        return;
    }
    // level / palette rules (pianissimo, earned colour's whites, emotional temperature's tint) render over whatever is
    // underneath: not spans to avoid. Leitmotif's returns get the track's sweep too (escalated on later drops), so the
    // one idea carries through the repeats instead of the repeat freezing the old look.
    let taken: Vec<(f64, f64)> =
        show.blocks.iter().filter(|b| !matches!(b.block.as_str(), "pianissimo" | "earned_colour" | "emotional_temperature" | "leitmotif") && !b.block.starts_with("motion_")).map(|b| (b.start, b.end)).collect();
    let seed = p.seed;
    let inward = h(seed, 1) < 0.5;
    let master = p.intensity.clamp(0.05, 1.0);
    let drums = (a.sections.len() == show.sections.len()).then(|| super::ideas::drums(a));
    let (wg, bg) = (p.primary_group.clone(), p.secondary_group.clone());
    let mut drop_n = 0;
    let mut lanes: Vec<BlockSpan> = vec![];
    let mut count = (0usize, 0usize);
    let nsec = show.sections.len();
    for si in 0..nsec {
        let sec = show.sections[si].clone();
        let (s, e) = (sec.start.max(0.0), sec.end);
        if e - s < 8.0 {
            continue;
        }
        if matches!(sec.kind, SectionKind::Drop | SectionKind::Chorus) {
            drop_n += 1;
        }
        if taken.iter().any(|&(x, y)| x < e && s < y) {
            continue;
        }
        let kicks = drums.as_ref().map(|d| d.kicks_per_bar[si]).unwrap_or(4.0);
        let var = match sec.kind {
            SectionKind::Build => Var::Build,
            SectionKind::Drop | SectionKind::Chorus => {
                if drop_n >= 2 {
                    Var::Escalated
                } else {
                    Var::Drop
                }
            }
            SectionKind::Intro | SectionKind::Break | SectionKind::Outro => Var::Statement,
            _ => Var::Groove,
        };
        if sec.kind == SectionKind::Intro && p.dark_intro && sec.energy < 0.15 {
            continue;
        }
        let mid = s + 0.5 * (e - s);
        let wl = look_at(show, &wg, mid);
        let cols = colours_in(show, &wg, s, e);
        let c0 = wl.map(|x| x.0).or(cols.first().copied()).unwrap_or(Color::WHITE);
        let c1 = cols.iter().copied().find(|c| *c != c0);
        let answer: Vec<Color> = match c1 {
            Some(c1) => vec![c0, c1],
            None => vec![],
        };
        let last = si + 1 == nsec;
        // [looks] a peak of two phrases or more trades: the sweeps and the pixel language take every second
        // phrase, the track's own moves the others (one look for 40 bars is wallpaper); a phrase the peak pulls
        // back in stays pulled back
        let spans: Vec<(f64, f64)> = if matches!(var, Var::Drop | Var::Escalated) && e - s >= 64.0 && show.motif.is_some() {
            let top = wl.map(|x| x.1).unwrap_or(0.0).max(look_at(show, &wg, s + 2.0).map(|x| x.1).unwrap_or(0.0));
            let n = ((e - s) / 32.0).round() as usize;
            (0..n)
                .filter(|k| k % 2 == 1)
                .map(|k| (s + 32.0 * k as f64, if k + 1 == n { e } else { s + 32.0 * (k + 1) as f64 }))
                .filter(|x| look_at(show, &wg, x.0 + 2.0).is_none_or(|l| l.1 > 0.6 * top))
                .collect()
        } else {
            vec![(s, e)]
        };
        let mut whys: Vec<String> = vec![];
        // ---- wedges
        if sp.pair_sweeps {
            let level = wl.map(|x| x.1).unwrap_or(0.8).max(0.35);
            let stepped = if inward { Family::PairsIn } else { Family::PairsOut };
            let cue = match var {
                Var::Build => {
                    let mut f = SweepFx::preset(stepped);
                    f.step_beats = if e - s >= 16.0 { 1.0 } else { 0.5 };
                    f.accel = if e - s >= 32.0 { 2 } else { 1 };
                    f.tail = 1.5;
                    f.colors = answer.clone();
                    let mut c = super::sweep_cue(s, e, c0, level.max(0.55) * 0.8, f);
                    c.intensity_to = Some(level.max(0.85).min(1.0));
                    whys.push(format!("mirror sweeps: pairs {} on the beat, {}", if inward { "outside → in" } else { "inside → out" }, if e - s >= 32.0 { "twice as fast for the last half, four times for the last quarter" } else { "twice as fast for the last half" }));
                    Some(c)
                }
                Var::Drop | Var::Escalated if kicks >= 2.0 => {
                    let esc = var == Var::Escalated;
                    let fam = if esc {
                        let pool = [
                            Family::Chevron3,
                            Family::FramePulse,
                            if inward { Family::PairsOut } else { Family::PairsIn },
                            Family::SideColumns,
                            Family::Sides,
                            Family::OddEven,
                        ];
                        pool[(drop_n + (h(seed, 20 + si as u64) * 3.0) as usize) % pool.len()]
                    } else {
                        stepped
                    };
                    let mut f = SweepFx::preset(fam);
                    f.step_beats = if esc { 0.5 } else { 1.0 };
                    f.tail = if matches!(fam, Family::Sides | Family::OddEven | Family::FramePulse) { 0.0 } else if esc { 0.25 } else { 0.5 };
                    f.floor = 0.0;
                    f.colors = answer.clone();
                    whys.push(if esc {
                        format!("mirror sweeps, escalated: stepped {} on 8ths", fam.name().0.to_lowercase())
                    } else {
                        format!("mirror sweeps: stepped {} on the beat", fam.name().0.to_lowercase())
                    });
                    Some(super::sweep_cue(s, e, c0, level.max(0.8), f))
                }
                Var::Statement if e - s >= 16.0 => {
                    let mut f = SweepFx::preset(stepped);
                    f.sweep_beats = 4.0;
                    f.every_beats = 8.0;
                    f.tail = 2.5;
                    f.colors = answer.clone();
                    let mut c = super::sweep_cue(s, e, c0, (level * 0.8).max(0.35), f);
                    if last {
                        c.intensity_to = Some(0.0);
                    }
                    whys.push(format!("mirror sweeps: one sparse sweep {} over a bar, every two bars", if inward { "outside → in" } else { "inside → out" }));
                    Some(c)
                }
                Var::Groove if p.movement >= 0.55 && kicks >= 2.0 && e - s >= 32.0 => {
                    let dir_roll = h(seed, 30 + si as u64);
                    let fam = if dir_roll < 0.25 {
                        Family::Chase
                    } else if dir_roll < 0.50 {
                        Family::Bounce
                    } else if inward {
                        Family::SideColumns
                    } else {
                        Family::Chevron3
                    };
                    let mut f = SweepFx::preset(fam);
                    f.step_beats = if p.movement >= 0.75 { 2.0 } else { 4.0 };
                    f.tail = if matches!(fam, Family::Chase | Family::Bounce) { 0.5 } else { 0.0 };
                    f.floor = 0.0;
                    f.colors = if answer.is_empty() { vec![] } else { answer.clone() };
                    whys.push(format!("groove sweep: {} every {} beats", fam.name().0.to_lowercase(), f.step_beats));
                    Some(super::sweep_cue(s, e, c0, level, f))
                }
                _ => None,
            };
            if let Some(c) = cue {
                for &(s, e) in &spans {
                    replace(show, &wg, s, e, vec![Cue { start: s, end: e, ..c.clone() }]);
                    lanes.push(BlockSpan { block: "pair_sweeps".into(), start: s, end: e, why: whys.last().cloned().unwrap_or_default() });
                }
                count.0 += 1;
            }
        }
        // ---- bars
        if let Some(lang) = lang {
            let (mut fx, why) = pixel_for(lang, var, inward);
            // (after Chase speed: it used to double what the limit had set)
            fx.speed_beats = (fx.speed_beats / p.chase_speed.clamp(0.25, 4.0)).max(0.125);
            let hit = p.hit_beats(a.bpm);
            if var != Var::Build && hit > 0.0 {
                within(&mut fx, hit);
            }
            let bcols = colours_in(show, &bg, s, e);
            let mut pal: Vec<Color> = vec![];
            for c in [Some(c0), c1, bcols.first().copied()].into_iter().flatten() {
                if !pal.contains(&c) && c != Color::BLACK && pal.len() < 3 {
                    pal.push(c);
                }
            }
            fx.colors = pal;
            fx.floor = 0.0;
            fx.seed = (seed as u32).wrapping_mul(97).wrapping_add(si as u32);
            let level = match var {
                Var::Drop | Var::Escalated => 1.0,
                Var::Build => 0.9,
                Var::Groove => 0.75,
                Var::Statement => 0.55,
            } * (0.6 + 0.4 * sec.energy)
                * master;
            let text = format!("pixel bars ({}): {why}", idea_name(lang));
            for &(s, e) in &spans {
                let fx = PixelFx { events: Some(events(a, s, e)), ..fx.clone() };
                let mut c = Cue { start: s, end: e, color: c0, intensity: level.min(1.0), effect: Some(Effect::Pixel(Box::new(fx))), ..Default::default() };
                if last && var == Var::Statement {
                    c.intensity_to = Some(0.0);
                }
                replace(show, &bg, s, e, vec![c]);
                lanes.push(BlockSpan { block: lang.into(), start: s, end: e, why: text.clone() });
            }
            whys.push(text);
            count.1 += 1;
        }
        if !whys.is_empty() {
            let w = &mut show.sections[si].why;
            for x in whys {
                w.push_str(" · ");
                w.push_str(&x);
            }
        }
    }
    if count.0 + count.1 == 0 {
        return;
    }
    show.blocks.extend(lanes);
    show.blocks.sort_by(|x, y| x.start.total_cmp(&y.start));
    show.meta.notes.push(format!(
        "spatial: {} wedge sweep sections ({}), {} pixel sections{}",
        count.0,
        if inward { "inward" } else { "outward" },
        count.1,
        lang.map(|l| format!(" ({})", idea_name(l))).unwrap_or_default()
    ));
}
