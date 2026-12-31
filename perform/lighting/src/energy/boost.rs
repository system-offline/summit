//! [energy] Immediate runtime lift for unedited legacy `"1.0"` `summit-autoscript` shows.
//!
//! Existing shows generated before v2.0 were authored with dark intros, ultra-dark monochrome
//! shapes, slow 8-16 beat verse periods, zero floor wash, and crushed non-drop intensities.
//! Lifting them in memory at load time makes them immediately bright and kinetic for high-energy
//! sets without rewriting files on disk or touching SoundSwitch imports or user edits.

use crate::blocks::FreezeMode;
use crate::generate::GENERATOR;
use crate::motion::{BarMode, MotionFx, Shape};
use crate::show::{Color, Cue, Effect, SectionKind, Show, Timebase};

/// True only for unedited, unboosted legacy `"1.0"` shows produced by `summit-autoscript`.
pub fn needs_legacy_lift(show: &Show) -> bool {
    show.meta.generator == GENERATOR
        && show.meta.generator_version == "1.0"
        && show.energy.is_none()
        && show.edit.is_none()
        && show.loop_beats.is_none()
}

fn non_black_color(show: &Show, group: &str) -> Option<Color> {
    show.tracks
        .iter()
        .filter(|t| t.group == group)
        .flat_map(|t| &t.cues)
        .find_map(|c| {
            if c.color != Color::BLACK {
                return Some(c.color);
            }
            if let Some(Effect::Motion(fx)) = &c.effect {
                if let Some(&col) = fx.colors.iter().find(|&&x| x != Color::BLACK) {
                    return Some(col);
                }
            }
            if let Some(Effect::Motif(fx)) = &c.effect {
                if let Some(&col) = fx.colors.iter().find(|&&x| x != Color::BLACK) {
                    return Some(col);
                }
            }
            None
        })
}

fn lift_level(x: f32, in_drop: bool, in_build: bool) -> f32 {
    if x <= 0.01 {
        return x;
    }
    if in_drop {
        (0.65 + 0.35 * x).clamp(0.75, 1.0)
    } else if in_build {
        (0.55 + 0.45 * x).clamp(0.60, 0.90)
    } else {
        (0.50 + 0.50 * x).clamp(0.58, 0.85)
    }
}

fn bright_shape(shape: Shape) -> Shape {
    match shape {
        Shape::BoothCore => Shape::CentreOut,
        Shape::SideColumns => Shape::Chevron3,
        Shape::ScanBeam => Shape::PingPong,
        Shape::PulseBurst => Shape::Diamond,
        Shape::LowFloor => Shape::Wave,
        Shape::UpperWall => Shape::VerticalJets,
        Shape::HalfTimeHammer => Shape::ExpandCut,
        Shape::DoubleTap | Shape::StutterGate | Shape::Shutter => Shape::Quartet,
        Shape::CornerStab => Shape::SplitWall,
        other => other,
    }
}

fn fill_dark_intro(
    show: &mut Show,
    group: &str,
    sec_start: f64,
    sec_end: f64,
    unit: f64,
    color: Color,
    bars: BarMode,
    floor: f32,
    i0: f32,
    i1: f32,
) {
    let Some(tr) = show.tracks.iter_mut().find(|t| t.group == group) else {
        return;
    };
    let first_lit = tr
        .cues
        .iter()
        .filter(|c| c.intensity > 0.01 && !c.effect.as_ref().is_some_and(|e| e.is_mask()))
        .map(|c| c.start)
        .min_by(|a, b| a.total_cmp(b));
    let Some(first_lit) = first_lit else { return };
    let end = first_lit.min(sec_end);
    let start = if sec_start <= 0.5 * unit { 0.0 } else { sec_start.max(0.0) };
    if end - start < 4.0 * unit || end <= 2.0 * unit {
        return;
    }
    // Remove or slice any non-mask cues overlapping [start, end) so an existing 0.0 dark-intro
    // cue at index > 0 cannot shadow the new Wave cue in CompiledShow::active().
    let mut kept = Vec::with_capacity(tr.cues.len() + 1);
    for c in &tr.cues {
        if c.effect.as_ref().is_some_and(|e| e.is_mask()) || c.end <= start || c.start >= end {
            kept.push(c.clone());
            continue;
        }
        if let Some(left) = crate::edit::slice_cue(c, f64::NEG_INFINITY, start) {
            kept.push(left);
        }
        if let Some(right) = crate::edit::slice_cue(c, end, f64::INFINITY) {
            kept.push(right);
        }
    }
    let mut fx = MotionFx::preset(Shape::Wave);
    fx.period = 4.0;
    fx.floor = floor;
    fx.origin = sec_start.max(0.0) / unit;
    fx.colors = vec![color];
    fx.bars = bars;
    kept.push(Cue {
        start,
        end,
        color,
        intensity: i0,
        intensity_to: Some(i1),
        effect: Some(Effect::Motion(fx)),
        ..Default::default()
    });
    kept.sort_by(|a, b| a.start.total_cmp(&b.start));
    tr.cues = kept;
}

/// Lift an unedited legacy `"1.0"` `summit-autoscript` show in memory for high-energy playback.
/// Idempotent: stamps `generator_version = "1.0+boost"`. Never touches SoundSwitch imports,
/// user-edited shows, Lounge (`energy.is_some()`), autoloops, or `"2.0"` shows.
pub fn lift_legacy(show: &mut Show) {
    if !needs_legacy_lift(show) {
        return;
    }
    show.meta.generator_version = "1.0+boost".into();

    let unit = if show.timebase == Timebase::Ms { show.ms_per_beat().max(1.0) } else { 1.0 };
    let primary_color = non_black_color(show, "wedges")
        .or_else(|| non_black_color(show, "all"))
        .or_else(|| non_black_color(show, "bars"))
        .unwrap_or(Color::rgb(255, 80, 0));
    let secondary_color = non_black_color(show, "bars")
        .filter(|&c| c != primary_color)
        .unwrap_or(primary_color);

    let drop_starts: Vec<f64> = show
        .sections
        .iter()
        .filter(|s| matches!(s.kind, SectionKind::Drop))
        .map(|s| s.start)
        .collect();
    let sections: Vec<(f64, f64, SectionKind)> = show.sections.iter().map(|s| (s.start, s.end, s.kind)).collect();
    let kind_at = |t: f64| -> Option<SectionKind> {
        sections.iter().find(|&&(a, b, _)| t >= a - 1e-6 && t < b - 1e-6).map(|x| x.2)
    };

    for m in &mut show.marks {
        m.level = m.level.max(0.75);
    }

    // Fill dark intros independently on wedges & bars when section 0 is active and unlit until
    // after beat 2. MotionFx.origin is always in beats even on Timebase::Ms shows.
    if let Some(sec0) = show.sections.first() {
        if sec0.start <= 0.5 * unit && sec0.energy >= 0.06 {
            let (s0, e0) = (sec0.start, sec0.end);
            fill_dark_intro(show, "wedges", s0, e0, unit, primary_color, BarMode::Across, 0.25, 0.62, 0.78);
            fill_dark_intro(show, "bars", s0, e0, unit, secondary_color, BarMode::Graph, 0.16, 0.50, 0.65);
        }
    }

    for tr in &mut show.tracks {
        let is_bars = tr.group == "bars";
        for c in &mut tr.cues {
            let len_beats = (c.end - c.start) / unit;
            let mid = 0.5 * (c.start + c.end);
            let kind = kind_at(mid).or_else(|| kind_at(c.start));
            let in_drop = matches!(kind, Some(SectionKind::Drop | SectionKind::Chorus));
            let in_build = matches!(kind, Some(SectionKind::Build));

            let is_pre_drop_blackout = c.effect.is_none()
                && c.intensity <= 0.01
                && c.intensity_to.unwrap_or(0.0) <= 0.01
                && len_beats <= 4.5
                && drop_starts.iter().any(|&d| (c.end - d).abs() <= 0.5 * unit);
            if is_pre_drop_blackout {
                continue;
            }

            if let Some(eff) = c.effect.as_mut() {
                match eff {
                    Effect::Aperture(ap) => {
                        ap.width_from = ap.width_from.max(0.65);
                        ap.width_to = ap.width_to.max(0.60);
                        continue;
                    }
                    Effect::Freeze(fp) => {
                        if fp.mode == FreezeMode::Cut && len_beats > 2.0 {
                            fp.mode = FreezeMode::Freeze;
                        }
                        continue;
                    }
                    e if e.is_mask() || matches!(e, Effect::Accent(_)) => continue,
                    Effect::Motion(fx) => {
                        fx.shape = bright_shape(fx.shape);
                        if fx.shape != Shape::Groove && fx.accel == 0 {
                            fx.period = fx.period.clamp(2.0, 4.0);
                        }
                        fx.duty = fx.duty.max(0.92);
                        fx.width = fx.width.max(0.32);
                        fx.tail = fx.tail.max(0.50);
                        fx.spread = fx.spread.max(0.85);
                        fx.hold = 0.0;
                        let floor_min = if is_bars {
                            if in_drop { 0.34 } else { 0.26 }
                        } else if in_drop {
                            0.46
                        } else {
                            0.36
                        };
                        fx.floor = fx.floor.max(floor_min);
                        if is_bars {
                            fx.wash = false;
                        }
                        if in_drop && !fx.steps.is_empty() && fx.shape != Shape::Groove {
                            fx.pump = fx.pump.max(0.35);
                        }
                    }
                    Effect::Motif(fx) => {
                        fx.width = fx.width.max(0.80);
                        fx.floor = fx.floor.max(0.25);
                        fx.step_beats = fx.step_beats.min(2.0);
                        if fx.colors.len() >= 2 {
                            for col in &mut fx.colors {
                                if *col == Color::BLACK {
                                    *col = secondary_color;
                                }
                            }
                        }
                    }
                    Effect::Pixel(fx) => {
                        fx.floor = fx.floor.max(0.22);
                        fx.speed_beats = fx.speed_beats.min(2.0);
                    }
                    Effect::Sweep(sw) => {
                        use crate::spatial::Family as SF;
                        sw.family = match sw.family {
                            SF::SideColumns => SF::Chevron3,
                            SF::BoothCore => SF::PairsOut,
                            other => other,
                        };
                        sw.every_beats = 0.0;
                        sw.tail = sw.tail.max(1.5);
                        sw.span = sw.span.max(0.85);
                        sw.floor = sw.floor.max(if in_drop { 0.44 } else { 0.34 });
                    }
                    Effect::Pulse { min, .. } => {
                        *min = min.max(0.30);
                    }
                    Effect::Run { floor, .. } => {
                        *floor = floor.max(0.25);
                    }
                    Effect::Build(bp) => {
                        bp.intensity = bp.intensity.max(0.75).min(0.85);
                        bp.held_back = false;
                    }
                    _ => {}
                }
            }

            if is_bars && c.intensity <= 0.01 && c.intensity_to.unwrap_or(0.0) <= 0.01 && len_beats >= 4.0 {
                c.intensity = if in_drop { 0.80 } else { 0.55 };
                if c.color == Color::BLACK {
                    c.color = secondary_color;
                }
                continue;
            }

            c.intensity = lift_level(c.intensity, in_drop, in_build);
            if let Some(to) = c.intensity_to.as_mut() {
                *to = lift_level(*to, in_drop, in_build);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::measure::measure;
    use crate::show::{GroupTrack, Section, ShowMeta};

    fn legacy_dim_show() -> Show {
        let mut s = Show::new(ShowMeta {
            track_id: "legacy-1".into(),
            bpm: 128.0,
            duration_ms: 60_000.0,
            generator: GENERATOR.into(),
            generator_version: "1.0".into(),
            ..Default::default()
        });
        s.timebase = Timebase::Beats;
        s.sections = vec![
            Section { start: 0.0, end: 32.0, kind: SectionKind::Intro, label: "Intro 1".into(), energy: 0.4, why: String::new() },
            Section { start: 32.0, end: 64.0, kind: SectionKind::Verse, label: "Verse 1".into(), energy: 0.5, why: String::new() },
            Section { start: 64.0, end: 128.0, kind: SectionKind::Drop, label: "Drop 1".into(), energy: 0.95, why: String::new() },
        ];
        let mut side = MotionFx::preset(Shape::SideColumns);
        side.period = 8.0;
        side.duty = 0.45;
        side.floor = 0.0;
        let mut scan = MotionFx::preset(Shape::ScanBeam);
        scan.period = 8.0;
        scan.width = 0.08;
        scan.floor = 0.0;
        let red = Color::rgb(255, 0, 40);
        let cyan = Color::rgb(0, 200, 255);
        s.tracks = vec![
            GroupTrack {
                group: "wedges".into(),
                cues: vec![
                    Cue { start: 32.0, end: 64.0, color: red, intensity: 0.25, effect: Some(Effect::Motion(side)), ..Default::default() },
                    Cue { start: 64.0, end: 128.0, color: red, intensity: 0.70, effect: Some(Effect::Motion(scan)), ..Default::default() },
                ],
            },
            GroupTrack {
                group: "bars".into(),
                cues: vec![
                    Cue { start: 32.0, end: 64.0, color: cyan, intensity: 0.0, ..Default::default() },
                    Cue { start: 64.0, end: 128.0, color: cyan, intensity: 0.40, effect: Some(Effect::Motion(MotionFx::preset(Shape::BoothCore))), ..Default::default() },
                ],
            },
            GroupTrack {
                group: "all".into(),
                cues: vec![Cue { start: 62.0, end: 64.0, color: Color::BLACK, intensity: 0.0, ..Default::default() }],
            },
        ];
        s
    }

    #[test]
    fn legacy_lift_brightens_preserves_blackout_and_is_idempotent() {
        let mut s = legacy_dim_show();
        let before = measure(&s);
        assert!(needs_legacy_lift(&s));
        lift_legacy(&mut s);
        assert!(!needs_legacy_lift(&s));
        assert_eq!(s.meta.generator_version, "1.0+boost");
        let after = measure(&s);
        assert!(after.mean >= before.mean * 2.5, "mean {} -> {}", before.mean, after.mean);
        assert!(after.rest_mean >= before.rest_mean * 3.0, "rest {} -> {}", before.rest_mean, after.rest_mean);
        assert!(after.drop_mean > after.rest_mean, "drop {} > rest {}", after.drop_mean, after.rest_mean);
        // Pre-drop blackout preserved.
        let bo = s.tracks.iter().find(|t| t.group == "all").unwrap().cues[0].clone();
        assert_eq!((bo.start, bo.end, bo.intensity), (62.0, 64.0, 0.0));
        // Dark intro filled.
        assert!(s.tracks.iter().find(|t| t.group == "wedges").unwrap().cues[0].start < 1.0);
        // Idempotent.
        let snap = s.to_json();
        lift_legacy(&mut s);
        assert_eq!(s.to_json(), snap);
    }

    #[test]
    fn legacy_lift_skips_v2_soundswitch_edited_and_low() {
        let mut v2 = legacy_dim_show();
        v2.meta.generator_version = "2.0".into();
        let snap = v2.to_json();
        lift_legacy(&mut v2);
        assert_eq!(v2.to_json(), snap);

        let mut ss = legacy_dim_show();
        ss.meta.generator = "soundswitch-import".into();
        let snap = ss.to_json();
        lift_legacy(&mut ss);
        assert_eq!(ss.to_json(), snap);

        let mut edited = legacy_dim_show();
        edited.edit = Some(crate::show::EditInfo::default());
        let snap = edited.to_json();
        lift_legacy(&mut edited);
        assert_eq!(edited.to_json(), snap);

        let mut low = legacy_dim_show();
        low.energy = Some(crate::energy::EnergyInfo { level: "low".into(), ..Default::default() });
        let snap = low.to_json();
        lift_legacy(&mut low);
        assert_eq!(low.to_json(), snap);
    }

    #[test]
    fn legacy_lift_replaces_zero_intro_uses_beat_origin_and_keeps_4beat_bar_blackout() {
        let mut s = legacy_dim_show();
        let mpb = s.ms_per_beat();
        s.timebase = Timebase::Ms;
        for sec in &mut s.sections {
            sec.start *= mpb;
            sec.end *= mpb;
        }
        s.sections[0].start = mpb * 0.25; // non-zero start to verify start / unit
        let red = Color::rgb(255, 0, 40);
        let cyan = Color::rgb(0, 200, 255);
        for tr in &mut s.tracks {
            for c in &mut tr.cues {
                c.start *= mpb;
                c.end *= mpb;
            }
        }
        // Existing explicit 0.0 dark-intro cues starting at 0.0 must not shadow the inserted Wave.
        s.tracks[0].cues.insert(0, Cue { start: 0.0, end: 32.0 * mpb, color: Color::BLACK, intensity: 0.0, ..Default::default() });
        s.tracks[1].cues.insert(0, Cue { start: 0.0, end: 32.0 * mpb, color: Color::BLACK, intensity: 0.0, ..Default::default() });
        // A 4-beat pre-drop blackout on bars must be preserved.
        s.tracks[1].cues.push(Cue { start: 60.0 * mpb, end: 64.0 * mpb, color: cyan, intensity: 0.0, ..Default::default() });
        s.tracks[1].cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        // Keep a lit wedge/bar hue visible on non-intro cues.
        s.tracks[0].cues.last_mut().unwrap().color = red;

        lift_legacy(&mut s);

        let w0 = &s.tracks[0].cues[0];
        assert!(w0.intensity > 0.5, "wedge dark-intro cue shadowed: {w0:?}");
        assert!(matches!(w0.effect, Some(Effect::Motion(_))), "wedge intro should be Motion wave");
        if let Some(Effect::Motion(fx)) = &w0.effect {
            assert!((fx.origin - 0.25).abs() < 1e-4, "origin must be in beats, got {}", fx.origin);
        }
        // No leftover 0.0 cue shadowing the intro on wedges or bars.
        assert!(!s.tracks[0].cues.iter().any(|c| c.start < 32.0 * mpb && c.intensity <= 0.01));
        assert!(!s.tracks[1].cues.iter().any(|c| c.start < 32.0 * mpb && c.intensity <= 0.01));
        // 4-beat pre-drop blackout on bars preserved.
        let b_bo = s.tracks[1].cues.iter().find(|c| (c.start - 60.0 * mpb).abs() < 1.0 && (c.end - 64.0 * mpb).abs() < 1.0).unwrap();
        assert_eq!(b_bo.intensity, 0.0, "4-beat pre-drop bar blackout must stay 0.0");
    }
}
