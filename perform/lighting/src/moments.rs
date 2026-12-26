//! [breakdown] What the song breakdown (perform/BREAKDOWN.md) gives a show: builds that climb with the riser itself,
//! the bass going out as dark sides and coming back as a hit, stops as black, fills on the bars, second hits.
//! Made from the analysis in hand (≈ 30 µs), so there is no job to wait for; with no bars or no moments in it the
//! show is what it was. Its low-end moments are a part getting thinner more often than silence, so what they do
//! follows their size, and the small ones do nothing.
use summit_analysis::breakdown::{Breakdown, MomentKind};

use crate::analysis::Analysis;
use crate::blocks::{ApertureParams, ApertureRelease};
use crate::show::{Color, Cue, Effect, GroupTrack, Section, SectionKind, Show};

/// Low-end moments smaller than this are left alone (below it a listener would call it a mix change).
const SMALL: f32 = 0.45;

fn beat(a: &Analysis, t: f64) -> f64 {
    a.beat_at(t) - a.downbeat_phase as f64
}

/// The build's own shape from `st` to `en` (show beats): progress at each bar line, 0 to 1, never falling. Half of
/// it is the clock, half what the riser does (tension, brightness, how dense the hits get). Empty = nothing to
/// follow (the clock alone).
pub fn ramp(a: &Analysis, bd: &Breakdown, st: f64, en: f64) -> Vec<f32> {
    let v: Vec<f32> = bd.bars.iter().filter(|b| { let x = beat(a, b.t).round(); x >= st - 0.5 && x < en - 0.5 }).map(|b| 0.4 * b.tension + 0.3 * b.bright + 0.3 * b.density).collect();
    if v.len() < 3 {
        return vec![];
    }
    let (lo, hi) = (v[0].min(v[1]), v.iter().copied().fold(0.0f32, f32::max));
    if hi - lo < 0.12 {
        return vec![];
    }
    let (n, mut top, mut out) = (v.len() as f32, 0.0f32, vec![0.0]);
    for (i, x) in v.iter().enumerate() {
        top = top.max(((x - lo) / (hi - lo)).clamp(0.0, 1.0));
        let clock = (i + 1) as f32 / n;
        // (never far ahead of the clock: a bright start must not strobe for the whole build)
        out.push((0.5 * clock + 0.5 * top).min(clock + 0.05));
    }
    *out.last_mut().unwrap() = 1.0;
    out
}

/// A steady narrowing of what plays underneath: the lights outside the middle go dark.
fn narrow(s: f64, e: f64, width: f32) -> Cue {
    Cue { start: s, end: e, color: Color::BLACK, intensity: 1.0, effect: Some(Effect::Aperture(ApertureParams { width_from: width, width_to: width, centre: 0.5, edge: 0.15, brighten: false, release: ApertureRelease::Snap })), ..Default::default() }
}

/// Lay the moments over the show. `pal(si)` = the section's main color; `black`: stops may go black.
pub fn apply(a: &Analysis, bd: &Breakdown, groups: [&str; 2], master: f32, strobe: f32, hit_beats: f32, black: bool, pal: &dyn Fn(usize) -> Color, show: &mut Show) {
    if bd.bars.is_empty() || bd.moments.is_empty() {
        return;
    }
    let secs: Vec<Section> = show.sections.clone();
    let at = |b: f64| secs.iter().position(|s| b >= s.start - 0.01 && b < s.end - 0.01);
    let peak = |si: usize| matches!(secs[si].kind, SectionKind::Drop | SectionKind::Chorus);
    let claimed: Vec<bool> = secs
        .iter()
        .map(|s| {
            show.blocks.iter().any(|b| {
                !matches!(b.block.as_str(), "earned_colour" | "accretion" | "pianissimo")
                    && b.start < s.end - 1e-6
                    && b.end > s.start + 1e-6
            })
        })
        .collect();
    // hits the generator already placed (a drop's, the breath's): nothing within a bar of them
    let mut busy: Vec<f64> = show.tracks.iter().filter(|t| t.group == "all").flat_map(|t| &t.cues).filter(|c| c.effect.is_none()).map(|c| c.start).collect();
    let (mut masks, mut hits, mut fills): (Vec<Cue>, Vec<Cue>, Vec<Cue>) = Default::default();
    let mut whys: Vec<(usize, String)> = vec![];
    let hit = |b: f64, si: usize, size: f32, len: f64| Cue { start: b, end: b + len, color: pal(si), intensity: master * (0.55 + 0.45 * size), intensity_to: Some(0.25 * master), ..Default::default() };
    let mut dark_to = f64::NEG_INFINITY;
    for m in &bd.moments {
        let (b0, b1) = (beat(a, m.t), beat(a, m.end).round());
        let Some(si) = at(b0) else { continue };
        if claimed[si] {
            continue;
        }
        let bar = |b: f64| ((b - secs[si].start) / 4.0).round() as i64 + 1;
        match m.kind {
            MomentKind::Stop if black && b1 - b0 >= 0.4 => {
                hits.push(Cue { start: b0, end: b1, color: Color::BLACK, intensity: 0.0, ..Default::default() });
                whys.push((si, format!("everything stops at bar {}: black until it lands", bar(b0.floor()))));
            }
            MomentKind::LowOut if m.size >= SMALL && !m.on_section && b0 > dark_to && secs[si].kind != SectionKind::Build => {
                let b0 = b0.round();
                // until the low end is back, at most 8 bars and never out of its section
                let back = bd.moments.iter().find(|x| x.kind == MomentKind::LowIn && x.t > m.t + 0.01).map(|x| (beat(a, x.t).round(), x.size));
                let e = back.map(|x| x.0).unwrap_or(f64::INFINITY).min(b0 + 32.0).min(secs[si].end);
                if e - b0 < 8.0 {
                    continue;
                }
                let w = 0.75 - 0.45 * m.size;
                masks.push(narrow(b0, e, w));
                dark_to = e + 8.0;
                let returns = back.filter(|x| x.0 == e && x.1 >= SMALL && strobe > 0.0 && at(e) == Some(si));
                if let Some((e, size)) = returns.filter(|_| !busy.iter().any(|x| (x - e).abs() < 4.0)) {
                    hits.push(hit(e, si, size, 2.0));
                    busy.push(e);
                }
                whys.push((si, format!("the bass goes at bar {}: only the middle {:.0} % stays lit{}", bar(b0), w * 100.0, if returns.is_some() { ", and it hits when the bass is back" } else { "" })));
            }
            MomentKind::PullBack if m.size >= SMALL && b1 - b0 <= 4.5 && b0.round() > dark_to => masks.push(narrow(b0.round(), b1, 0.75 - 0.45 * m.size)),
            MomentKind::Fill if m.size >= SMALL && b1 - b0 >= 0.9 && secs[si].kind != SectionKind::Build => {
                let mut c = Cue { start: b0.round(), end: b1, color: pal(si), intensity: master * (0.5 + 0.4 * m.size), ..Default::default() };
                // [flash] each bar is lit every other step
                c.effect = Some(Effect::Chase { colors: vec![pal(si), Color::BLACK], step_beats: (hit_beats / 2.0).max(0.25), spread: 1.0, direction: crate::show::Direction::Forward, fade: 0.0 });
                fills.push(c);
            }
            MomentKind::SecondHit if strobe > 0.0 && peak(si) && !busy.iter().any(|x| (x - b1).abs() < 4.0) => {
                hits.push(hit(b1, si, m.size, 3.0));
                busy.push(b1);
                whys.push((si, format!("it lands again at bar {}: a second hit", bar(b1))));
            }
            _ => {}
        }
    }
    if !fills.is_empty() {
        whys.extend(fills.first().and_then(|c| at(c.start)).map(|si| (si, format!("{} drum fill{} run along the bars", fills.len(), if fills.len() > 1 { "s" } else { "" }))));
    }
    // masks over the looks, then the fills and the hits over everything
    let below = show.tracks.iter().position(|t| t.group == "all").unwrap_or(show.tracks.len());
    for g in groups.into_iter().rev().filter(|_| !masks.is_empty()) {
        show.tracks.insert(below, GroupTrack { group: g.into(), cues: masks.clone() });
    }
    if !fills.is_empty() {
        for c in &fills {
            show.blocks.push(crate::blocks::BlockSpan {
                block: "moment_fill".into(),
                start: c.start,
                end: c.end,
                why: "drum fill on the bars".into(),
            });
        }
        show.tracks.push(GroupTrack { group: groups[1].into(), cues: fills });
    }
    if !hits.is_empty() {
        hits.sort_by(|x, y| x.start.total_cmp(&y.start));
        show.tracks.push(GroupTrack { group: "all".into(), cues: hits });
    }
    for (si, w) in whys {
        show.sections[si].why.push_str("; ");
        show.sections[si].why.push_str(&w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use summit_analysis::breakdown::{Bar, Moment};

    /// 120 BPM, 2 s a bar.
    fn song(bars: Vec<Bar>, moments: Vec<Moment>) -> (Analysis, Breakdown) {
        let a = Analysis { bpm: 120.0, duration: bars.len() as f64 * 2.0, ..Default::default() };
        (a, Breakdown { version: 1, bpm: 120.0, bars, moments })
    }
    fn bars(n: usize, f: impl Fn(usize) -> f32) -> Vec<Bar> {
        (0..n).map(|i| Bar { t: i as f64 * 2.0, tension: f(i), bright: f(i), density: f(i), low: 1.0, ..Default::default() }).collect()
    }
    fn moment(kind: MomentKind, bar: f64, to: f64, size: f32) -> Moment {
        Moment { kind, t: bar * 2.0, end: to * 2.0, bar: to as usize, size, on_section: false }
    }
    fn show(kind: SectionKind) -> Show {
        let mut s = Show::new(crate::show::ShowMeta { bpm: 120.0, ..Default::default() });
        s.sections = vec![Section { start: 0.0, end: 128.0, kind, label: String::new(), energy: 1.0, why: String::new() }];
        s.tracks = vec![GroupTrack { group: "wedges".into(), cues: vec![] }, GroupTrack { group: "all".into(), cues: vec![] }];
        s
    }
    fn lay(kind: SectionKind, m: Vec<Moment>) -> Show {
        let (a, bd) = song(bars(32, |_| 0.5), m);
        let mut s = show(kind);
        apply(&a, &bd, ["wedges", "bars"], 1.0, 0.6, 1.0, true, &|_| Color::rgb(255, 0, 0), &mut s);
        s
    }

    #[test]
    fn a_build_climbs_with_the_riser() {
        // eight bars whose riser only starts half way
        let late = bars(8, |i| if i < 4 { 0.1 } else { 0.1 + 0.2 * (i - 3) as f32 });
        let (a, bd) = song(late, vec![]);
        let r = ramp(&a, &bd, 0.0, 32.0);
        assert_eq!((r.len(), r[0], r[8]), (9, 0.0, 1.0));
        assert!(r[4] < 0.3, "it waits for the riser: {r:?}");
        assert!(r.windows(2).all(|w| w[1] >= w[0]), "it never falls back: {r:?}");
        // a build that is all there from the start still keeps something for the end
        let (a, bd) = song(bars(8, |i| if i == 0 { 0.1 } else { 0.9 }), vec![]);
        assert!(ramp(&a, &bd, 0.0, 32.0).iter().enumerate().all(|(i, x)| *x <= i as f32 / 8.0 + 0.11));
        // nothing to follow: the clock alone
        let (a, bd) = song(bars(8, |_| 0.5), vec![]);
        assert!(ramp(&a, &bd, 0.0, 32.0).is_empty());
        assert!(ramp(&a, &Breakdown::default(), 0.0, 32.0).is_empty());
    }

    #[test]
    fn the_bass_out_narrows_by_its_size_and_hits_when_it_is_back() {
        let width = |size: f32| {
            let s = lay(SectionKind::Drop, vec![moment(MomentKind::LowOut, 8.0, 8.0, size), moment(MomentKind::LowIn, 12.0, 12.0, 0.9)]);
            let hit = s.tracks.iter().filter(|t| t.group == "all").flat_map(|t| &t.cues).any(|c| c.start == 48.0);
            let m = s.tracks.iter().flat_map(|t| &t.cues).find_map(|c| match &c.effect { Some(Effect::Aperture(a)) => Some((c.start, c.end, a.width_to)), _ => None });
            (m, hit, s.sections[0].why.clone())
        };
        let (big, hit, why) = width(0.9);
        let (b0, b1, w) = big.expect("negative space");
        assert_eq!((b0, b1, hit), (32.0, 48.0, true));
        assert!(why.contains("the bass goes at bar 9"), "{why}");
        assert!(width(0.5).0.unwrap().2 > w, "a smaller change darkens less");
        assert_eq!((width(0.3).0, width(0.3).1), (None, false), "a mix change is left alone");
    }

    #[test]
    fn stops_go_black_and_second_hits_land_and_no_breakdown_changes_nothing() {
        let all = |s: &Show| s.tracks.iter().filter(|t| t.group == "all").flat_map(|t| t.cues.clone()).collect::<Vec<_>>();
        let s = lay(SectionKind::Drop, vec![moment(MomentKind::Stop, 7.75, 8.0, 0.8), moment(MomentKind::SecondHit, 16.0, 16.0, 0.8)]);
        let c = all(&s);
        assert!(c.iter().any(|c| (c.start, c.end, c.intensity) == (31.0, 32.0, 0.0)), "{c:?}");
        assert!(c.iter().any(|c| c.start == 64.0 && c.intensity > 0.8), "{c:?}");
        assert!(all(&lay(SectionKind::Break, vec![moment(MomentKind::SecondHit, 16.0, 16.0, 0.8)])).is_empty(), "second hits are for the peaks");
        let mut t = show(SectionKind::Drop);
        apply(&song(vec![], vec![]).0, &Breakdown::default(), ["wedges", "bars"], 1.0, 0.6, 1.0, true, &|_| Color::WHITE, &mut t);
        assert_eq!(serde_json::to_string(&t).unwrap(), serde_json::to_string(&show(SectionKind::Drop)).unwrap());
    }
}
