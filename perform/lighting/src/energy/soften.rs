//! [energy] The cue-level side of the Low profile.
//!
//! - [`apply`]`(show, en, false)`: the generator's last step for a Low show. The plan was already
//!   emitted turned down (levels, periods, moves); this tames what remains: strobes, white
//!   punctuation, hits, hard cuts, pulse depth, accent count, the ceiling.
//! - [`derive`]: a Low from a High show's cues alone (no analysis): everything above plus the
//!   levels and the periods. For user-edited shows, SoundSwitch imports and autoloops, and the
//!   fallback whenever a generated Low is missing or does not line up with its High.
//!
//! Colours, sections, lanes, the motif and scheme reports are never touched: the theming is the
//! High show's.

use super::{Energy, EnergyInfo};
use crate::accents::fx::Shape as AccentShape;
use crate::show::{Color, Cue, Effect, SectionKind, Show, Timebase};

/// The line a Low (Lounge) show carries in its notes.
pub const NOTE: &str = "low energy (lounge): designed cocktail-hour show (calm architectural moves, lower ceiling, zero strobe or white hits, gentle crossfades, soft swell into each drop)";

fn whiteish(c: Color) -> bool {
    c.r.min(c.g).min(c.b) >= 170 || (c.w >= 170 && c.r.max(c.g).max(c.b) < 90)
}

/// The Low of a High show, from its cues alone. Never fails; a show that is already Low is
/// returned as it is.
pub fn derive(high: &Show) -> Show {
    let mut low = high.clone();
    if low.energy.is_some() {
        return low;
    }
    let en = Energy::LOW;
    breath(&mut low, &en);
    apply(&mut low, &en, true);
    low.energy = Some(EnergyInfo { level: "low".into(), of: String::new(), derived: true });
    low
}

/// A lift instead of a hit: the first cue of each drop on the pattern tracks starts at 55 % of its
/// level and swells to full over `en.bloom` beats (same effect, same phase: a split, not a new look).
pub fn breath(show: &mut Show, en: &Energy) {
    if en.hits || en.bloom <= 0.0 {
        return;
    }
    let unit = if show.timebase == Timebase::Ms { show.ms_per_beat() } else { 1.0 };
    let bloom = en.bloom * unit;
    let drops: Vec<f64> = show.sections.iter().filter(|s| matches!(s.kind, SectionKind::Drop | SectionKind::Chorus)).map(|s| s.start).collect();
    if drops.is_empty() {
        return;
    }
    for tr in show.tracks.iter_mut() {
        if tr.group == "all" || tr.group.starts_with("fixture:") {
            continue;
        }
        let mut out: Vec<Cue> = Vec::with_capacity(tr.cues.len() + drops.len());
        for c in tr.cues.drain(..) {
            let at_drop = drops.iter().any(|d| (c.start - d).abs() < 1e-6 * unit.max(1.0));
            let plain = c.intensity_to.is_none() && c.fade_in == 0.0 && c.strobe.is_none() && c.intensity > 0.0 && !c.effect.as_ref().is_some_and(|e| e.is_mask() || matches!(e, Effect::Build(_) | Effect::Accent(_) | Effect::Hits(_) | Effect::Freeze(_)));
            let span = c.end - c.start;
            let b = bloom.min(span * 0.4);
            if at_drop && plain && span >= 4.0 * unit && b > 0.0 {
                let mut head = c.clone();
                head.end = c.start + b;
                head.fade_out = 0.0;
                head.intensity = c.intensity * 0.5;
                head.intensity_to = Some(c.intensity);
                // a colour fade across the cue stays one fade: the head takes its first part
                if let Some(to) = c.color_to {
                    let f = (b / span) as f32;
                    head.color_to = Some(mix(c.color, to, f));
                }
                let mut rest = c;
                rest.start = head.end;
                if let Some(to) = head.color_to {
                    rest.color = to;
                }
                out.push(head);
                out.push(rest);
            } else {
                out.push(c);
            }
        }
        tr.cues = out;
    }
}

fn mix(a: Color, b: Color, f: f32) -> Color {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round().clamp(0.0, 255.0) as u8;
    Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), w: m(a.w, b.w), a: m(a.a, b.a), uv: m(a.uv, b.uv) }
}

/// Tame a show's cues to the profile. `derive` = the show was made at High (scale its levels
/// and periods too); false = it was generated with the profile (those are done).
pub fn apply(show: &mut Show, en: &Energy, derive: bool) {
    if !en.low {
        return;
    }
    let unit = if show.timebase == Timebase::Ms { show.ms_per_beat() } else { 1.0 };
    let drops: Vec<f64> = show.sections.iter().filter(|s| s.kind == SectionKind::Drop).map(|s| s.start).collect();
    // accents: keep the strongest share
    let mut strengths: Vec<f32> = show.tracks.iter().flat_map(|t| &t.cues).filter_map(accent_strength).collect();
    strengths.sort_by(|a, b| b.total_cmp(a));
    let keep_n = (strengths.len() as f32 * en.accents_kept).ceil() as usize;
    let cut = if strengths.is_empty() || keep_n >= strengths.len() { f32::MIN } else { strengths[keep_n.max(1) - 1] };
    let mut kept = 0usize;
    for tr in show.tracks.iter_mut() {
        let is_bars = tr.group == "bars";
        let mut out: Vec<Cue> = Vec::with_capacity(tr.cues.len());
        for mut c in tr.cues.drain(..) {
            let len = (c.end - c.start) / unit;
            let mask = c.effect.as_ref().is_some_and(|e| e.is_mask());
            // ---- what goes ----
            if en.strobe <= 0.0 && c.strobe.is_some() {
                // a strobe hit / ramp (short, or white, nothing else in it): gone; a strobe laid
                // on a pattern: the pattern stays
                if c.effect.is_none() && (len <= 8.0 || whiteish(c.color)) {
                    continue;
                }
                c.strobe = None;
            }
            if !en.hits {
                // white flash (an impact hit): gone
                if c.effect.is_none() && len <= 2.0 && whiteish(c.color) && c.color_to.is_none() && c.intensity > 0.0 {
                    continue;
                }
                // the black beat before a drop: gone (no hold, no hit)
                if derive && c.effect.is_none() && len <= 2.0 && c.intensity <= 0.0 && drops.iter().any(|d| (c.end - d).abs() < 1e-6 * unit.max(1.0)) {
                    continue;
                }
                if matches!(c.effect, Some(Effect::Hits(_))) {
                    continue;
                }
            }
            if let Some(s) = accent_strength(&c) {
                if s < cut || kept >= keep_n {
                    continue;
                }
                kept += 1;
            }
            // ---- what is turned down ----
            let mut drop_cue = false;
            match c.effect.as_mut() {
                Some(Effect::Build(bp)) => {
                    if en.build <= 0.0 && !bp.user {
                        drop_cue = true; // the look underneath (the motif's own swell) carries the build
                    } else {
                        bp.strobe *= en.strobe;
                        bp.desaturate = bp.desaturate.min(0.1);
                        bp.movement *= 0.5;
                        bp.tension = false;
                        bp.fog = false;
                        if derive {
                            bp.intensity *= en.level;
                        }
                        if bp.hit_beats > 0.0 {
                            c.end -= bp.hit_beats as f64 * unit;
                            bp.hit_beats = 0.0;
                        }
                        bp.release = crate::build::BuildRelease::Straight;
                    }
                }
                Some(Effect::Chase { step_beats, fade, .. }) => {
                    if derive {
                        *step_beats = slow(*step_beats, en, 8.0);
                    }
                    *step_beats = step_beats.max(2.0);
                    *fade = fade.max(en.min_fade);
                }
                Some(Effect::Run { step_beats, tail, floor, .. }) => {
                    if derive {
                        *step_beats = slow(*step_beats, en, 4.0);
                        *floor = (*floor + en.floor).min(0.6);
                    }
                    *step_beats = step_beats.max(1.0);
                    *tail = tail.max(3.0);
                }
                Some(Effect::Pulse { every_beats, decay, min, .. }) => {
                    if derive {
                        *every_beats = slow(*every_beats, en, 8.0);
                    }
                    *every_beats = every_beats.max(2.0);
                    *min = 1.0 - (1.0 - *min) * en.depth;
                    *decay = decay.max(0.8);
                }
                Some(Effect::Alternate { every_beats, .. }) => {
                    if derive {
                        *every_beats = slow(*every_beats, en, 8.0);
                    }
                    *every_beats = every_beats.max(2.0);
                }
                Some(Effect::Rainbow { cycle_beats, .. }) if derive => *cycle_beats *= en.period,
                Some(Effect::Sparkle { every_beats, density }) => {
                    if derive {
                        *every_beats = slow(*every_beats, en, 4.0);
                    }
                    *every_beats = every_beats.max(2.0);
                    *density *= 0.4;
                }
                Some(Effect::Motion(fx)) => {
                    if derive {
                        fx.period = slow(fx.period, en, 32.0);
                        fx.tail *= en.period;
                        fx.lag *= en.period;
                        fx.delay *= en.period;
                        fx.spread *= en.spread;
                        if fx.shape != crate::motion::Shape::ColourSweep && !is_bars {
                            fx.floor = (fx.floor + en.floor).min(0.20);
                        }
                    }
                    if is_bars {
                        fx.floor = 0.0;
                    } else {
                        fx.floor = fx.floor.min(0.20);
                    }
                    let calm = lounge_shape(fx.shape);
                    if calm != fx.shape {
                        if fx.shape.centred() && !calm.centred() {
                            fx.mirror = true;
                        }
                        fx.shape = calm;
                        fx.steps.clear();
                        fx.duty = fx.duty.max(0.65);
                        fx.width = fx.width.max(0.14);
                    }
                    fx.snap = false;
                    fx.pump = 0.0;
                    fx.walk = false;
                    fx.accel = 0; // no roll
                    fx.span_beats = 0.0;
                    fx.period = fx.period.max(8.0);
                    fx.tail = fx.tail.max(0.5);
                }
                Some(Effect::Motif(fx)) => {
                    if derive {
                        fx.step_beats = slow(fx.step_beats, en, 8.0);
                    }
                    fx.step_beats = fx.step_beats.max(2.0);
                    match fx.family {
                        crate::motif::Family::Pulse => {
                            fx.floor = 1.0 - (1.0 - fx.floor) * en.depth;
                            fx.soft = fx.soft.max(0.8);
                        }
                        crate::motif::Family::Chase | crate::motif::Family::Alternate | crate::motif::Family::Run => {
                            fx.soft = fx.soft.max(en.min_fade);
                        }
                        _ => {}
                    }
                }
                Some(Effect::Pixel(fx)) => {
                    if derive {
                        fx.speed_beats = slow(fx.speed_beats, en, 16.0);
                        fx.decay *= en.period;
                    }
                    fx.speed_beats = fx.speed_beats.max(2.0);
                    fx.density *= 0.5;
                    fx.floor = fx.floor.min(0.08);
                }
                Some(Effect::Sweep(fx)) => {
                    if derive {
                        fx.step_beats = slow(fx.step_beats, en, 8.0);
                        fx.sweep_beats *= en.period;
                        fx.every_beats *= en.period;
                    }
                    fx.step_beats = fx.step_beats.max(2.0);
                    fx.floor = fx.floor.min(0.18);
                }
                // masks over a dark look show their own colour at their own level (white, full):
                // with the narrower moves of a Low show that would be the brightest thing in it
                Some(Effect::Aperture(ap)) => {
                    ap.brighten = false;
                    c.intensity = 0.0;
                    c.intensity_to = None;
                }
                Some(Effect::Reveal(_)) => {
                    c.intensity = (c.intensity * en.level * en.white).min(en.ceiling);
                    c.intensity_to = c.intensity_to.map(|x| (x * en.level * en.white).min(en.ceiling));
                }
                Some(Effect::Scroll(sp)) => {
                    sp.floor = (sp.floor + en.floor).min(0.6);
                    sp.decay = sp.decay.max(0.8);
                }
                Some(Effect::Path(pp)) => pp.wave.floor = (pp.wave.floor + en.floor).min(0.6),
                Some(Effect::Accent(fx)) => {
                    fx.peak *= en.accent_peak;
                    fx.attack = fx.attack.max(0.25);
                    fx.duck *= 0.5;
                    if fx.shape == AccentShape::Stutter {
                        fx.shape = AccentShape::Ping; // a stutter gate is a strobe
                    }
                }
                _ => {}
            }
            if drop_cue {
                continue;
            }
            if !mask {
                let accent = matches!(c.effect, Some(Effect::Accent(_)));
                // short white punctuation reads as a hit at any level: pulled down further
                let k = if len <= 4.0 && whiteish(c.color) && c.color_to.is_none() && !accent { en.white } else { 1.0 };
                // (the batch-2 blocks write their own levels, not the master's: scaled here either way)
                let own_level = matches!(c.effect, Some(Effect::Scroll(_)) | Some(Effect::Path(_)) | Some(Effect::Drift(_)));
                let k = k * if (derive || own_level) && !accent { en.level } else { 1.0 };
                let f = |x: f32| if x <= 0.0 { x } else { (x * k).min(en.ceiling) };
                c.intensity = f(c.intensity);
                c.intensity_to = c.intensity_to.map(f);
            }
            let half = (c.end - c.start) / 2.0;
            c.fade_in = (c.fade_in * en.fade).min(half.max(c.fade_in));
            c.fade_out = (c.fade_out * en.fade).min(half.max(c.fade_out));
            out.push(c);
        }
        tr.cues = out;
    }
}

fn accent_strength(c: &Cue) -> Option<f32> {
    match &c.effect {
        // structural shapes (black gaps, tape stops, swells) are the music's own: always kept
        Some(Effect::Accent(fx)) if matches!(fx.shape, AccentShape::Ping | AccentShape::Stutter | AccentShape::Fall) => Some(fx.peak * c.intensity),
        _ => None,
    }
}

/// A period at the profile's speed, on the same musical grid (× a power of two), up to `cap`.
fn slow(beats: f32, en: &Energy, cap: f32) -> f32 {
    if beats <= 0.0 {
        return beats;
    }
    (beats * en.period).min(cap.max(beats))
}

/// Map harsh Peak-only industrial / shutter / stepped motion shapes onto smooth architectural
/// Lounge shapes so Lounge never plays strobe-like shutter or stutter cuts.
pub fn lounge_shape(shape: crate::motion::Shape) -> crate::motion::Shape {
    use crate::motion::Shape;
    match shape {
        Shape::BoothCore
        | Shape::LowFloor
        | Shape::Wave
        | Shape::Fill
        | Shape::PingPong
        | Shape::CentreOut
        | Shape::OutsideIn
        | Shape::Comet
        | Shape::ColourSweep => shape,
        Shape::Shutter
        | Shape::StutterGate
        | Shape::DoubleTap
        | Shape::HalfTimeHammer
        | Shape::BackbeatSnap
        | Shape::PulseBurst => Shape::LowFloor,
        Shape::OddEvenColumns
        | Shape::SplitWall
        | Shape::FramePulse
        | Shape::MatrixGrid
        | Shape::SideColumns
        | Shape::UpperWall
        | Shape::CornerStab
        | Shape::Groove => Shape::Wave,
        Shape::ConvergeFlash | Shape::PairDrop => Shape::OutsideIn,
        Shape::ExpandCut | Shape::PairLadder | Shape::Diamond | Shape::VerticalJets => Shape::CentreOut,
        Shape::DiagonalSlash | Shape::CrossX | Shape::ScanBeam | Shape::Bounce => Shape::PingPong,
        Shape::Chevron3 | Shape::Quartet | Shape::TriadStep => Shape::Fill,
    }
}
