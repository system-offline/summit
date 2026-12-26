//! [looks] What the generated shows do on the rig: drops hit, reds stay red, masks never flash, the
//! groove lock plays the track, strobes stay in a safe band.
use std::sync::OnceLock;

use perform_lighting::analysis::{analyse_pcm_v3, Analysis};
use perform_lighting::blocks::{ApertureParams, RevealParams};
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::ideas::IdeaParams;
use perform_lighting::motion::{look, MotionFx, Shape, Slot};
use perform_lighting::schemes::{SchemeParams, LIBRARY};
use perform_lighting::show::{Cue, GroupTrack, SectionKind, ShowMeta, Timebase};
use perform_lighting::soundswitch::venues;
use perform_lighting::strip::render_strip;
use perform_lighting::{Color, Effect, Show, Venue};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm_v3(&pcm, sr, bpm, off)
    })
}

fn rig() -> Venue {
    venues::import(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap(), "MAIN", "looks").unwrap()
}

/// Mean level of the rig per frame.
fn levels(show: &Show, fps: f64) -> Vec<f32> {
    let s = render_strip(show, &rig(), fps);
    let n = s.fixtures.len();
    (0..s.samples).map(|k| (0..n).map(|f| s.rgb[(f * s.samples + k) * 3..][..3].iter().copied().max().unwrap() as f32 / 255.0).sum::<f32>() / n as f32).collect()
}

#[test]
fn every_drop_opens_brighter_than_what_led_into_it() {
    for seed in 1..=6 {
        let mut p = GenParams { seed, movement: 0.9, ideas: IdeaParams::auto(), ..GenParams::preset("club") };
        p.rows = Some(Default::default());
        let show = generate_with(story(), &p);
        let l = levels(&show, 44.0);
        let mean = |a: f64, b: f64| {
            let (i, j) = ((show.to_ms(a) * 0.044) as usize, (show.to_ms(b) * 0.044) as usize);
            l[i..j.min(l.len())].iter().sum::<f32>() / (j - i) as f32
        };
        let mut n = 0;
        for s in show.sections.iter().filter(|s| s.kind == SectionKind::Drop && s.start > 20.0) {
            n += 1;
            let (before, after) = (mean(s.start - 16.0, s.start - 1.0), mean(s.start + 1.0, s.start + 16.0));
            assert!(after > 1.25 * before, "seed {seed}: {} opens at {after:.2} after {before:.2}", s.label);
        }
        assert!(n > 0);
    }
}

#[test]
fn a_mask_over_a_dark_moment_stays_dark() {
    // a build closing in (or a reveal) over a look between two hits: the wedges the look leaves dark flashed
    // the mask's own white
    let mask = |e: Effect| Cue { start: 0.0, end: 32.0, color: Color::WHITE, effect: Some(e), ..Default::default() };
    for e in [Effect::Aperture(ApertureParams::default()), Effect::Reveal(RevealParams::default())] {
        let mut show = Show::new(ShowMeta { bpm: 120.0, duration_ms: 16000.0, ..Default::default() });
        show.timebase = Timebase::Beats;
        let under = Cue { start: 0.0, end: 32.0, color: Color::rgb(255, 0, 0), effect: Some(Effect::Motion(MotionFx::new(Shape::Comet, 4.0))), ..Default::default() };
        show.tracks = vec![GroupTrack { group: "wedges".into(), cues: vec![under] }, GroupTrack { group: "wedges".into(), cues: vec![mask(e.clone())] }];
        let s = render_strip(&show, &rig(), 44.0);
        assert!(s.rgb.iter().any(|v| *v > 100));
        assert!(s.rgb.chunks(3).all(|c| c[1] < 20 && c[2] < 20), "white through the mask: {e:?}");
        // … and on its own (a hand-placed reveal with nothing under it) it still lights
        show.tracks.remove(0);
        assert!(render_strip(&show, &rig(), 44.0).rgb.chunks(3).any(|c| c[1] > 200));
    }
}

#[test]
fn no_mood_turns_a_red_pink_or_a_blue_muddy() {
    for s in LIBRARY.iter() {
        for sw in [s.base, s.contrast, s.accent] {
            for t in [-1.0f32, -0.5, 0.5, 1.0] {
                let q = SchemeParams { temperature: t, ..Default::default() };
                for c in [sw.wedge, sw.bar] {
                    let o = q.adjust(c);
                    if c.r > 200 && c.g < 30 && c.b < 30 && c.w == 0 {
                        assert!(o.b <= c.b && o.w == 0, "{} at {t}: {c:?} -> {o:?}", s.id);
                    }
                    if c.b > 200 && c.r < 60 && c.g < 60 && c.w == 0 {
                        assert!(o.a <= c.a && o.g <= c.g, "{} at {t}: {c:?} -> {o:?}", s.id);
                    }
                }
            }
        }
    }
    // red heads over a white wash: one or the other, never the mix
    let mut fx = MotionFx::new(Shape::Comet, 4.0);
    (fx.floor, fx.wash, fx.colors) = (0.3, true, vec![Color::rgb(255, 0, 0), Color::WHITE]);
    for k in 0..400 {
        let (c, _) = look(&fx, k as f64 * 0.01, 0.4, None, [0.0; 6]);
        assert!(c[1] < 1.0 || c[1] > 254.0, "pink at beat {}: {c:?}", k as f64 * 0.01);
    }
}

#[test]
fn groove_lock_plays_the_low_end_and_the_bars_fill_its_gaps() {
    // kick on 1 and 3, a bass note on the "and" of 2; nothing in the second bar
    let mut w = MotionFx::new(Shape::Groove, 4.0);
    (w.tail, w.steps) = (0.4, vec![1 | 1 << 6 | 1 << 8, 0]);
    let lv = |fx: &MotionFx, beat: f64, x: f32| look(fx, beat, x, None, [255.0, 0.0, 0.0, 0.0, 0.0, 0.0]).1;
    assert!(lv(&w, 0.08, 0.45) > 0.9 && lv(&w, 0.08, 0.0) < 0.5, "a beat: the middle");
    assert!(lv(&w, 1.65, 0.45) == 0.0 && lv(&w, 1.65, 0.0).max(lv(&w, 1.65, 1.0)) > 0.9, "between beats: an outer pair");
    assert!(lv(&w, 0.01, 0.1) < 0.01, "and it travels: the edge is still dark");
    assert!((0..40).all(|k| lv(&w, 4.0 + k as f64 * 0.1, 0.45) == 0.0), "the bass stops: dark");
    let mut b = MotionFx::new(Shape::Groove, 4.0);
    (b.tail, b.steps, b.slot) = (0.4, vec![1 << 2 | 1 << 12], Slot::Second);
    assert!([0.0, 0.25, 0.5, 0.75, 1.0].iter().all(|x| lv(&b, 0.02, *x) == 0.0), "the bars wait for the gap");
    assert!([0.0, 0.25, 0.5].iter().any(|x| lv(&b, 0.52, *x) > 0.9));
}

#[test]
fn builds_strobe_no_faster_than_the_rig_can_show() {
    use perform_lighting::build::{build_frame, chase_step, BuildParams};
    use perform_lighting::Look;
    let bp = BuildParams { strobe: 1.0, movement: 1.0, ..Default::default() };
    let base = Look { color: [255.0, 0.0, 0.0, 0.0, 0.0, 0.0], intensity: 1.0 };
    // the last bar of a 16-bar build, finely sampled: flashes per beat
    let on: Vec<bool> = (0..4000).map(|k| { let b = 60.0 + k as f64 * 0.001; build_frame(&bp, (b / 64.0) as f32, 64.0 - b, b, 0, 10, base).intensity > 0.5 }).collect();
    let flashes = on.windows(2).filter(|w| !w[0] && w[1]).count();
    assert!((12..=25).contains(&flashes), "{flashes} flashes in 4 beats");
    assert!(chase_step(0.99, 1.0) >= 0.125);
}

#[test]
fn auto_never_whispers_a_first_drop() {
    for style in ["club"] {
        for seed in 1..=8 {
            let p = GenParams { seed, ideas: IdeaParams { boldness: 1.0, ..IdeaParams::auto() }, ..GenParams::preset(style) };
            let s = generate_with(story(), &p);
            assert!(!s.blocks.iter().any(|b| b.block == "pianissimo"), "{style} {seed}");
        }
    }
}

#[test]
fn colour_is_not_spent_before_it_is_earned() {
    let mut p = GenParams { movement: 0.9, ..GenParams::preset("club") };
    p.blocks.earned_colour.on = true;
    p.blocks.earned_colour.earn = "last_drop".into();
    p.scheme = "blood_red".into();
    let show = generate_with(story(), &p);
    let until = show.sections.iter().rfind(|s| s.kind == SectionKind::Drop).unwrap().start;
    let s = render_strip(&show, &rig(), 20.0);
    let last = (show.to_ms(until - 1.5) * 0.02) as usize;
    let red = (0..s.fixtures.len()).flat_map(|f| (0..last).map(move |k| (f, k))).filter(|(f, k)| {
        let c = &s.rgb[(f * s.samples + k) * 3..][..3];
        c[0] > 60 && c[1] < c[0] / 4
    });
    assert_eq!(red.count(), 0, "red before the last drop");
    // … and the white build stays under the coloured drop it leads into
    let top = |e: &Effect| if let Effect::Build(b) = e { Some(b.intensity) } else { None };
    let builds: Vec<f32> = show.tracks.iter().flat_map(|t| &t.cues).filter(|c| c.start < until - 8.0 || c.end <= until).filter_map(|c| c.effect.as_ref().and_then(top)).collect();
    assert!(!builds.is_empty() && builds.iter().all(|i| *i <= 0.5), "{builds:?}");
}

/// Intro, break, a 40-bar drop and an outro on the story track's grid, with a kick on every beat, `late` seconds
/// after it (the detector's habit).
fn long_drop(late: f64) -> Analysis {
    use SectionKind::{Break, Drop, Intro, Outro};
    let mut a = story().clone();
    let proto = a.sections[0].clone();
    (a.sections, a.traits) = (vec![], vec![]);
    let at = |b: usize| a.beat_offset_ms / 1000.0 + b as f64 * 60.0 / a.bpm;
    let mut bar = 0;
    for (kind, bars) in [(Intro, 8), (Break, 8), (Drop, 40), (Outro, 8)] {
        let (s, e) = (bar * 4, (bar + bars) * 4);
        let energy = if kind == Drop { 0.95 } else { 0.4 };
        a.sections.push(summit_analysis::sections::Segment { kind, start: at(s), end: at(e), start_beat: s, end_beat: e, bars, energy, reason: String::new(), cuts: vec![], ..proto.clone() });
        bar += bars;
    }
    a.kicks = (64..224).map(|b| at(b) + late).collect();
    a
}

#[test]
fn a_long_drop_hits_breathes_and_hits_again() {
    let a = long_drop(0.0);
    let mut p = GenParams { movement: 0.9, ..GenParams::preset("club") };
    let show = generate_with(&a, &p);
    let d = show.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap().clone();
    assert!(d.why.contains("the whole rig hits in one colour") && d.why.contains("pulls back for a phrase"), "{}", d.why);
    let l = levels(&show, 44.0);
    let mean = |a: f64, b: f64| { let (i, j) = ((show.to_ms(a) * 0.044) as usize, (show.to_ms(b) * 0.044) as usize); l[i..j].iter().sum::<f32>() / (j - i) as f32 };
    let phrases: Vec<f32> = (0..5).map(|k| mean(d.start + 32.0 * k as f64 + 8.0, d.start + 32.0 * k as f64 + 31.0)).collect();
    let low = (1..4).min_by(|a, b| phrases[*a].total_cmp(&phrases[*b])).unwrap();
    let around = phrases[low - 1].min(phrases[low + 1]);
    assert!(phrases[low] < 0.7 * around, "a phrase pulls back: {phrases:?}");
    let back = d.start + 32.0 * (low + 1) as f64;
    assert!(mean(back, back + 1.0) > 2.0 * mean(back - 4.0, back - 0.5), "and it hits again");
    // no flash wanted: no hit
    p.strobe = 0.0;
    assert!(!generate_with(&a, &p).sections.iter().any(|s| s.why.contains("the whole rig hits")));
}

#[test]
fn held_pictures_kick_only_with_a_kick_and_a_late_detector_still_lands_on_the_beat() {
    let moves = |a: &Analysis| -> Vec<MotionFx> {
        let p = GenParams { movement: 0.9, ..GenParams::preset("club") };
        generate_with(a, &p).tracks.into_iter().flat_map(|t| t.cues).filter_map(|c| match c.effect { Some(Effect::Motion(m)) => Some(m), _ => None }).collect()
    };
    for late in [0.0, 0.05] {
        let m = moves(&long_drop(late));
        assert!(m.iter().all(|m| m.pump == 0.0), "[glide] the rig never flashes under a moving light");
        let pumped: Vec<&MotionFx> = m.iter().filter(|m| m.hold > 0.0 && m.shape != Shape::Groove && !m.steps.is_empty()).collect();
        assert!(!pumped.is_empty(), "late {late}");
        for x in pumped {
            assert!(x.steps.iter().all(|s| s & 0x1111 == 0x1111), "late {late}: a kick on every beat, got {:x?}", x.steps);
        }
    }
    let mut quiet = long_drop(0.0);
    quiet.kicks.clear();
    assert!(moves(&quiet).iter().filter(|m| m.shape != Shape::Groove).all(|m| m.steps.is_empty()));
}

#[test]
fn a_long_drop_is_not_one_sweep_from_end_to_end() {
    let a = long_drop(0.0);
    let mut seen = 0;
    for seed in 1..=8 {
        let p = GenParams { seed, movement: 0.9, ideas: IdeaParams { with: vec!["pair_sweeps".into()], ..IdeaParams::auto() }, ..GenParams::preset("club") };
        let show = generate_with(&a, &p);
        let d = show.sections.iter().find(|s| s.kind == SectionKind::Drop).unwrap();
        for b in show.blocks.iter().filter(|b| b.block.contains("sweep") && !b.block.starts_with("motion_") && b.start >= d.start && b.start < d.end) {
            seen += 1;
            assert!(show.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Sweep(_)))).all(|c| c.end - c.start <= 33.0), "seed {seed}: {}", b.block);
        }
    }
    assert!(seen > 0, "the drop has sweeps");
}

/// Mean share of the rig the output's flash limit (3 a second) has to change while `show` plays.
fn held_back(show: &Show) -> f32 {
    use perform_lighting::render::{pad2, DeckShow};
    use perform_lighting::{DeckInput, MixInput, Renderer, Settings};
    let mut r = Renderer::new(rig());
    let s = Settings { autoloop: None, flash_limit: 3, ..Default::default() };
    r.decks[0] = Some(DeckShow { show: std::sync::Arc::new(r.prepare(show.clone())), gen: Some(1) });
    let n = (show.meta.duration_ms * 0.044) as usize;
    let mut sum = 0.0;
    for k in 0..n {
        let t = k as f64 / 44.0;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: t }, t, &s);
        sum += r.flash.changed;
    }
    sum / n as f32
}

/// [flash] Shows are written to one hit a beat, so the limit at the output has next to nothing to hold back; with the
/// limit off they may hit faster, and then it would have.
#[test]
fn a_show_stays_inside_the_flash_limit_on_its_own() {
    let mean = |limit: u8| {
        (1..=6).map(|seed| {
            let mut p = GenParams { seed, movement: 0.9, ideas: IdeaParams::auto(), flash_limit: limit, ..GenParams::preset("club") };
            p.rows = Some(Default::default());
            held_back(&generate_with(story(), &p))
        }).sum::<f32>() / 6.0
    };
    let (kept, free) = (mean(3), mean(0));
    println!("[flash] light changed by the limit: {:.1} % (written for 3 a second), {:.1} % (written without a limit)", kept * 100.0, free * 100.0);
    assert!(kept < 0.05, "{kept}");
    // (since [glide] neither flashes much: the gap is small, but it stays on this side)
    assert!(free > kept, "{free} against {kept}");
}

/// [flash] A move that walks with the kick lights no lamp twice within a beat; the same move without it does.
#[test]
fn a_walking_move_rises_once_a_beat() {
    let rises = |fx: &MotionFx, x: f32, a: f64| {
        let l: Vec<f32> = (0..=40).map(|k| look(fx, a + k as f64 / 40.0 * 0.99, x, None, [255.0, 0.0, 0.0, 0.0, 0.0, 0.0]).1).collect();
        l.windows(2).filter(|w| w[1] > w[0] + 0.02).count()
    };
    let mut f = MotionFx::new(Shape::PingPong, 4.0);
    (f.pump, f.floor) = (0.5, 0.1);
    let within = |f: &MotionFx| (0..8).flat_map(|b| (0..10).map(move |i| (b, i))).map(|(b, i)| rises(f, i as f32 / 9.0, b as f64 + 0.001)).sum::<usize>();
    assert!(within(&f) > 0, "gliding, light arrives between the kicks");
    f.walk = true;
    assert_eq!(within(&f), 0, "walking, it only arrives on them");
}
