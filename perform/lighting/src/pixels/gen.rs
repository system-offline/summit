//! Auto-scripter pass for pixel bars: picks a pixel pattern per phrase from the section kind,
//! energy and drums, fills its audio events from the analysis, and says why. Adds one track on
//! the secondary group (the bars) above the regular bar cues and under the accents.

use serde::{Deserialize, Serialize};

use super::effects::h3;
use super::{Pattern, PixelFx, PxDir, PxEvents};
use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect, GroupTrack, SectionKind, Show};

/// The Generate sheet's pixel knobs (`GenParams.pixels`). Negative = the style's default.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PixelStyle {
    /// How much of the show the bars spend in pixel patterns (0 = never: bars as before, 1 = always).
    pub amount: f32,
    /// How many different patterns (0 = one per section kind, 1 = a new one every phrase, wild ones allowed).
    pub variety: f32,
}

impl Default for PixelStyle {
    fn default() -> Self {
        PixelStyle { amount: -1.0, variety: -1.0 }
    }
}

impl PixelStyle {
    /// (amount, variety) after the style defaults.
    pub fn resolved(&self, style: &str) -> (f32, f32) {
        let _ = style;
        let (a, v) = (0.65, 0.65);
        (if self.amount < 0.0 { a } else { self.amount.clamp(0.0, 1.0) }, if self.variety < 0.0 { v } else { self.variety.clamp(0.0, 1.0) })
    }
}

/// Show beat of a track time (seconds): the show's beat 0 is the analysis' first downbeat.
fn show_beat(a: &Analysis, t: f64) -> f64 {
    a.beat_at(t) - a.downbeat_phase as f64
}

fn events_for(a: &Analysis, start: f64, end: f64) -> PxEvents {
    let rel = |ts: &mut dyn Iterator<Item = f64>| -> Vec<f32> {
        let mut v: Vec<f32> = ts.map(|t| show_beat(a, t)).filter(|b| *b >= start && *b < end).map(|b| ((b - start) * 64.0).round() as f32 / 64.0).collect();
        v.sort_by(|x, y| x.total_cmp(y));
        v.dedup();
        v
    };
    let kicks = rel(&mut a.kicks.iter().copied());
    let snares = rel(&mut a.hits.iter().filter(|h| h.kind == summit_analysis::events::HitKind::Snare).map(|h| h.t));
    // hats: onsets that are neither kicks nor snares (within 40 ms)
    let near = |t: f64, l: &[f64]| {
        let i = l.partition_point(|&x| x < t - 0.04);
        i < l.len() && l[i] <= t + 0.04
    };
    let snare_ts: Vec<f64> = a.hits.iter().map(|h| h.t).collect();
    let hats = rel(&mut a.onsets.iter().copied().filter(|&t| !near(t, &a.kicks) && !near(t, &snare_ts)));
    let impacts = rel(&mut a.impacts.iter().copied());
    // per-beat bands from the cue start
    let i0 = (start + a.downbeat_phase as f64).floor().max(0.0) as usize;
    let n = (end - start).ceil().max(0.0) as usize + 1;
    let c = &a.curves;
    let q = |v: &Vec<f32>, i: usize| (v.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    let trip: Vec<[u8; 3]> = (i0..i0 + n).map(|i| [q(&c.low, i), q(&c.mid, i), q(&c.high, i)]).collect();
    PxEvents { kicks, snares, hats, impacts, bands: PxEvents::encode_bands(&trip) }
}

/// Colours of the cue on `track` active at beat `b` (main, `color_to` / none).
fn colours_at(show: &Show, group: &str, b: f64) -> Option<(Color, Option<Color>)> {
    let t = show.tracks.iter().find(|t| t.group == group)?;
    let c = t.cues.iter().find(|c| c.start <= b && b < c.end && c.intensity > 0.0)?;
    let first = match &c.effect {
        Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) if !colors.is_empty() => colors[0],
        _ => c.color,
    };
    Some((first, c.color_to))
}

fn pick(pool: &[(Pattern, f32)], r: f32) -> Pattern {
    let tot: f32 = pool.iter().map(|x| x.1.max(0.0)).sum();
    let mut x = r * tot;
    for p in pool {
        if x < p.1.max(0.0) {
            return p.0;
        }
        x -= p.1.max(0.0);
    }
    pool[pool.len() - 1].0
}

/// Add the pixel track to a generated show (no-op at amount 0).
pub fn apply(a: &Analysis, p: &GenParams, show: &mut Show) {
    // [spatial] wedge sweeps + pixel families first: their lanes keep the patterns below out
    crate::spatial::gen::apply(a, p, show);
    let (amount, variety) = p.pixels.resolved(&p.style);
    // Pixel effects Off means no pixel patterns at all, whatever the style's pixel amount says
    if amount <= 0.0 || show.sections.is_empty() || p.spatial.pixel_fx == "off" {
        return;
    }
    let seed = crate::seeds::stream(p, crate::seeds::PIXELS); // [seeds]
    let master = p.intensity.clamp(0.05, 1.0);
    // [flash] a pass over the bars lights each cell once
    let hit = p.hit_beats(a.bpm).max(0.125);
    let speed = |beats: f32| (beats / p.chase_speed.clamp(0.25, 4.0)).max(hit);
    let has_build_cue = show.tracks.iter().any(|t| t.cues.iter().any(|c| matches!(c.effect, Some(Effect::Build(_)))));
    let mut cues: Vec<Cue> = vec![];
    let mut whys: Vec<(usize, String)> = vec![];
    let mut prev: Option<Pattern> = None;
    // building blocks own their spans (they shape the bars themselves): pixel patterns stay out
    // (level-only marks such as pianissimo scale everything at render time: not a span to avoid)
    // [motion] a move's lane is no block: the patterns stay out only where the bars are part of the move
    let mut spans: Vec<(f64, f64)> = show.blocks.iter().filter(|b| !matches!(b.block.as_str(), "pianissimo") && !b.block.starts_with("motion_")).map(|b| (b.start, b.end)).collect();
    spans.extend(show.tracks.iter().filter(|t| t.group == p.secondary_group).flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Motion(_)))).map(|c| (c.start, c.end)));
    let mut count = 0usize;
    // [motif] the pixel bars play the motif's movement too: one peak and one calm pattern a track
    let motif: Option<(Pattern, Pattern, Vec<crate::motif::VarKind>)> =
        show.motif.as_ref().and_then(|m| Some((m.px_peak?, m.px_calm?, m.sections.iter().map(|v| v.kind).collect())));
    for (si, sec) in show.sections.clone().iter().enumerate() {
        let (s, e) = (sec.start.max(0.0), sec.end);
        if e - s < 4.0 || sec.energy < 0.06 {
            continue;
        }
        // drum content of the section
        let ev_all = events_for(a, s, e);
        let bars = (e - s) / 4.0;
        let kicks_per_bar = ev_all.kicks.len() as f64 / bars;
        let snares_per_bar = ev_all.snares.len() as f64 / bars;
        let has_kick = kicks_per_bar >= 2.0;
        let mut why_sec: Vec<String> = vec![];
        // phrase chunks (8 bars; 4 in drops at high variety)
        let chunk = if sec.kind == SectionKind::Drop && variety > 0.7 { 16.0 } else { 32.0 };
        let mut cs = s;
        let mut ci = 0u64;
        let mut section_pick: Option<Pattern> = None;
        while cs < e - 2.0 {
            let ce = if e - (cs + chunk) < 8.0 { e } else { (cs + chunk).min(e) };
            let r = |k: u64| h3(seed, si as u64 * 1000 + ci, k);
            // does this phrase get a pixel pattern at all?
            let gate = match sec.kind {
                SectionKind::Build | SectionKind::Drop | SectionKind::Chorus => amount,
                SectionKind::Intro => amount * if p.dark_intro { 0.0 } else { 0.6 },
                SectionKind::Outro => amount * 0.6,
                _ => amount,
            };
            if r(1) >= gate || spans.iter().any(|&(a, b)| a < ce && cs < b) {
                cs = ce;
                ci += 1;
                continue;
            }
            let wild = variety > 0.75;
            let mvar = motif.as_ref().map(|(pk, calm, ks)| (*pk, *calm, ks.get(si).copied().unwrap_or_default()));
            let (pattern, reason): (Pattern, String) = match (sec.kind, mvar) {
                (k, Some((pk, calm, vk))) if k != SectionKind::Build => {
                    use crate::motif::VarKind;
                    let peak = matches!(vk, VarKind::Statement | VarKind::Escalated) || (vk == VarKind::Groove && has_kick);
                    let pat = if peak { if pk == Pattern::Shockwave && !has_kick { Pattern::Spectrum } else { pk } } else { calm };
                    (pat, format!("the motif in pixels: {}{}", pat.name(), if vk == VarKind::Escalated { ", mirrored and faster" } else { "" }))
                }
                (k, _) => match k {
                SectionKind::Build => {
                    if has_build_cue {
                        // the Build cue on top already becomes a fill meter on pixel bars
                        cs = ce;
                        ci += 1;
                        continue;
                    }
                    (Pattern::Meter, "build: the bars fill up to the drop".into())
                }
                SectionKind::Drop | SectionKind::Chorus => {
                    if ci == 0 && amount >= 0.6 && has_kick {
                        (Pattern::Shockwave, format!("drop: every kick sends a ring across the rig ({:.0} kicks/bar)", kicks_per_bar))
                    } else {
                        let mut pool = vec![
                            (Pattern::BarPairs, 1.0),
                            (Pattern::CentreOut, 0.9),
                            (Pattern::Wipe, 0.8),
                            (Pattern::Alternate, 0.8),
                            (Pattern::Scan, 0.7),
                            (Pattern::Spectrum, 0.5),
                            (Pattern::Comet, 0.5),
                            (Pattern::Bounce, if has_kick { 0.6 } else { 0.1 }),
                            (Pattern::Shockwave, if has_kick { 0.5 } else { 0.0 }),
                            (Pattern::Barcode, if p.style == "club" { 0.6 } else { 0.25 }),
                            (Pattern::Waterfall, 0.15),
                            (Pattern::Sparks, if snares_per_bar >= 1.5 { 0.15 } else { 0.05 }),
                            (Pattern::Fire, 0.1 + 0.1 * sec.energy),
                            (Pattern::Lightning, if !ev_all.impacts.is_empty() || wild { 0.4 } else { 0.0 }),
                        ];
                        if wild {
                            pool.push((Pattern::Helix, 0.4));
                            pool.push((Pattern::Sequencer, 0.4));
                        }
                        let pat = if variety < 0.35 { *section_pick.get_or_insert_with(|| pick(&pool, r(2))) } else { pick(&pool, r(2)) };
                        let reason = match pat {
                            Pattern::Sparks => format!("drop with a strong backbeat ({:.1} snares/bar): sparks on the snare", snares_per_bar),
                            Pattern::Bounce => "drop on a steady kick: a ball hops bar to bar on each kick".into(),
                            Pattern::Spectrum => "drop: the bars as a spectrum, bass in the middle".into(),
                            Pattern::Fire => format!("hot drop (energy {:.2}): fire, taller on the bass", sec.energy),
                            Pattern::Lightning => "drop with impacts: lightning on the big hits".into(),
                            _ => format!("drop: {}", pat.name()),
                        };
                        (pat, reason)
                    }
                }
                SectionKind::Break => {
                    let mut pool = vec![
                        (Pattern::Scan, 1.0),
                        (Pattern::CentreOut, 0.85),
                        (Pattern::BarPairs, 0.7),
                        (Pattern::Wipe, 0.6),
                        (Pattern::Waterfall, 0.15),
                        (Pattern::Plasma, 0.15),
                        (Pattern::Matrix, 0.1),
                        (Pattern::Helix, 0.3),
                        (Pattern::Kaleido, 0.1),
                    ];
                    if wild {
                        pool.push((Pattern::Particles, 0.3));
                    }
                    let pat = pick(&pool, r(2));
                    (pat, format!("breakdown, bass out: slow {} on the bars", pat.name()))
                }
                SectionKind::Intro | SectionKind::Outro => {
                    let pool = [
                        (Pattern::Scan, 1.0),
                        (Pattern::CentreOut, 0.8),
                        (Pattern::Wipe, 0.6),
                        (Pattern::BarPairs, 0.5),
                        (Pattern::Comet, 0.4),
                        (Pattern::Plasma, 0.15),
                        (Pattern::Matrix, 0.1),
                    ];
                    let pat = pick(&pool, r(2));
                    (pat, format!("{}: a slow {}", if sec.kind == SectionKind::Intro { "intro" } else { "outro" }, pat.name()))
                }
                _ => {
                    // grooves / verses
                    let mut pool = if has_kick {
                        vec![
                            (Pattern::BarPairs, 0.95),
                            (Pattern::Alternate, 0.9),
                            (Pattern::CentreOut, 0.85),
                            (Pattern::Scan, 0.8),
                            (Pattern::Wipe, 0.7),
                            (Pattern::Bounce, 0.6),
                            (Pattern::Sequencer, 0.5),
                            (Pattern::Comet, 0.5),
                            (Pattern::Barcode, 0.4),
                        ]
                    } else {
                        vec![
                            (Pattern::Scan, 0.9),
                            (Pattern::CentreOut, 0.85),
                            (Pattern::BarPairs, 0.7),
                            (Pattern::Wipe, 0.6),
                            (Pattern::Helix, 0.4),
                            (Pattern::Plasma, 0.15),
                            (Pattern::Waterfall, 0.15),
                            (Pattern::Matrix, 0.1),
                        ]
                    };
                    if amount >= 0.6 && ce - cs >= 32.0 {
                        pool.push((Pattern::Stack, 0.35));
                    }
                    let mut pat = pick(&pool, r(2));
                    if Some(pat) == prev && variety >= 0.3 {
                        pat = pick(&pool, r(3));
                    }
                    let reason = match pat {
                        Pattern::Stack => "8-bar groove phrase: blocks stack up and clear on the phrase line".into(),
                        Pattern::Sequencer => format!("groove with a clear drum pattern ({:.0} kicks, {:.1} snares/bar): the bars show it as a step sequencer", kicks_per_bar, snares_per_bar),
                        _ => format!("groove{}: {}", if has_kick { " on the kick" } else { " without kick" }, pat.name()),
                    };
                    (pat, reason)
                }
            },
            };
            prev = Some(pattern);
            // [motif] one direction per track (not per phrase)
            let r = |k: u64| if mvar.is_some() { h3(seed, 7, k) } else { r(k) };
            let mut fx = PixelFx::preset(pattern);
            fx.floor = 0.15;
            fx.seed = (seed as u32).wrapping_mul(31).wrapping_add(count as u32);
            fx.speed_beats = speed(fx.speed_beats);
            if matches!(sec.kind, SectionKind::Verse | SectionKind::Bridge) {
                fx.speed_beats = fx.speed_beats.max(1.0);
            } else if matches!(sec.kind, SectionKind::Break | SectionKind::Intro | SectionKind::Outro) {
                fx.speed_beats = (fx.speed_beats * 2.0).max(2.0);
            }
            match pattern {
                Pattern::Waterfall => {
                    fx.density = if sec.kind == SectionKind::Drop { 0.55 + 0.4 * sec.energy } else { 0.3 };
                    fx.speed_beats = speed(if sec.kind == SectionKind::Drop { 1.0 } else { 2.0 });
                    fx.decay = if sec.kind == SectionKind::Drop { 0.3 } else { 0.6 };
                }
                Pattern::Comet => fx.mirror = sec.kind == SectionKind::Drop && r(4) < 0.5,
                Pattern::Bounce => fx.mirror = sec.kind == SectionKind::Drop && r(4) < 0.4,
                Pattern::Particles => fx.direction = if r(5) < 0.5 { PxDir::In } else { PxDir::Out },
                Pattern::Plasma | Pattern::Kaleido if sec.kind == SectionKind::Break => fx.speed_beats = speed(16.0),
                Pattern::Scanner => fx.direction = if r(6) < 0.5 { PxDir::Up } else { PxDir::Right },
                Pattern::CentreOut | Pattern::Barcode => fx.mirror = true,
                Pattern::Alternate => fx.direction = [PxDir::Left, PxDir::Up, PxDir::Out][(r(7) * 3.0) as usize % 3],
                _ => {}
            }
            if mvar.is_some_and(|m| m.2 == crate::motif::VarKind::Escalated) {
                fx.mirror = true;
                // [flash] twice as fast, but never faster than the eye may be flashed at (three a second)
                fx.speed_beats = (fx.speed_beats / 2.0).max(fx.speed_beats.min(hit.max(0.25)));
            }
            // the show's palette for this phrase (wedges main, bars, white)
            let mid = cs + (ce - cs) / 2.0;
            let wc = colours_at(show, &p.primary_group, mid).map(|c| c.0);
            let bc = colours_at(show, &p.secondary_group, mid).map(|c| c.0);
            // [motif] the motif's patterns take the scheme's colours (no spectrum rainbow)
            if mvar.is_some() || !matches!(pattern, Pattern::Spectrum | Pattern::Meter) || p.palette != "auto" {
                let mut cols: Vec<Color> = vec![];
                for c in [wc, bc].into_iter().flatten() {
                    if !cols.contains(&c) && c != Color::BLACK {
                        cols.push(c);
                    }
                }
                if !cols.is_empty() {
                    if mvar.is_some() || pattern != Pattern::Fire || p.palette != "auto" {
                        fx.colors = cols;
                    }
                }
            }
            let reactive = matches!(pattern, Pattern::Shockwave | Pattern::Bounce | Pattern::Spectrum | Pattern::Sparks | Pattern::Lightning | Pattern::Sequencer | Pattern::Fire | Pattern::Waterfall | Pattern::Barcode);
            if reactive {
                fx.events = Some(events_for(a, cs, ce));
            }
            let level = match sec.kind {
                SectionKind::Drop | SectionKind::Chorus => 1.0,
                SectionKind::Build => 0.9,
                SectionKind::Break => 0.55,
                SectionKind::Intro | SectionKind::Outro => 0.4,
                _ => 0.75,
            } * (0.6 + 0.4 * sec.energy)
                * master;
            let base = wc.or(bc).unwrap_or(Color::WHITE);
            let mut c = Cue { start: cs, end: ce, color: base, intensity: level.min(1.0), ..Default::default() };
            if pattern == Pattern::Meter {
                c.intensity = level * 0.6;
                c.intensity_to = Some(level.min(1.0));
            }
            if sec.kind == SectionKind::Outro && ce >= e {
                c.intensity_to = Some(0.0);
            }
            c.effect = Some(Effect::Pixel(Box::new(fx)));
            cues.push(c);
            count += 1;
            why_sec.push(reason);
            cs = ce;
            ci += 1;
        }
        if !why_sec.is_empty() {
            why_sec.dedup();
            whys.push((si, why_sec.join("; ")));
        }
    }
    if cues.is_empty() {
        return;
    }
    for (si, w) in whys {
        if let Some(s) = show.sections.get_mut(si) {
            s.why.push_str(&format!(" · pixel bars: {w}"));
        }
    }
    show.meta.notes.push(format!("pixel bars: {count} pixel pattern cues (amount {amount:.2}, variety {variety:.2}); on venues without pixel bars they render per bar"));
    // above the regular bar cues, under the accents
    let at = show.tracks.iter().position(|t| t.group == p.secondary_group).map(|i| i + 1).unwrap_or(show.tracks.len());
    show.tracks.insert(at, GroupTrack { group: p.secondary_group.clone(), cues });
}
