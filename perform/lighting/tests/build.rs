//! Build effect: the curves (chase acceleration, swell / tension, wash to white, strobe ramp, last
//! beat black / held), the live override (bar-quantised end, phrase end, until the drop, manual +
//! release = drop hit, fog near the end), movement on movers, the show cue with its hit, and the
//! editor (insert, regenerate keeps it).
use std::sync::Arc;

use perform_lighting::build::*;
use perform_lighting::edit::{EditOp, ShowEditor};
use perform_lighting::live::*;
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::venue::{Channel, ChannelKind, Fixture};
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const RED: Color = Color::rgb(255, 0, 0);

#[test]
fn curves() {
    assert_eq!([chase_step(0.1, 0.5), chase_step(0.3, 0.5), chase_step(0.6, 0.5), chase_step(0.9, 0.5)], [1.0, 0.5, 0.25, 0.125]);
    assert_eq!([chase_step(0.6, 1.0), chase_step(0.9, 1.0)], [0.125, 0.125], "sooner at full movement, never a step a DMX frame");
    assert_eq!(end_beat(0.0, 4), 16.0);
    assert_eq!(end_beat(0.5, 4), 16.0, "just after a bar line: ends on the bar line");
    assert_eq!(end_beat(3.0, 4), 20.0, "late in a bar: the next one");
    assert_eq!(end_beat(0.0, 0), 32.0, "next phrase line");
    assert_eq!(end_beat(28.0, 0), 64.0, "at least 2 bars");
    let base = Look { color: RED.to_f(), intensity: 1.0 };
    let bp = BuildParams { strobe: 0.0, movement: 0.0, ..Default::default() };
    let mean = |bp: &BuildParams, p: f32| (0..64).map(|i| build_frame(bp, p, 50.0, i as f64 * 0.0625, 0, 4, base).intensity).sum::<f32>() / 64.0;
    assert!(mean(&bp, 0.9) > mean(&bp, 0.1) + 0.3, "swell");
    let tension = BuildParams { tension: true, ..bp.clone() };
    assert!(mean(&tension, 0.9) < mean(&bp, 0.9), "tension keeps the room darker");
    // colour washes to white
    let l = build_frame(&bp, 1.0, 50.0, 0.0, 0, 4, base);
    assert!(l.color[1] > 200.0, "{:?}", l.color);
    assert!(build_frame(&bp, 0.0, 50.0, 0.0, 0, 4, base).color[1] < 1.0);
    // strobe: none early, hard gating at the end
    let st = BuildParams { strobe: 1.0, ..bp.clone() };
    let lv: Vec<f32> = (0..32).map(|i| build_frame(&st, 0.99, 50.0, i as f64 * 0.03125, 0, 1, base).intensity).collect();
    assert!(lv.iter().any(|x| *x == 0.0) && lv.iter().any(|x| *x > 0.95), "{lv:?}");
    let early: Vec<f32> = (0..32).map(|i| build_frame(&st, 0.2, 50.0, i as f64 * 0.03125, 0, 1, base).intensity).collect();
    assert!(early.iter().all(|x| *x > 0.0));
    // last beat
    let bo = BuildParams { release: BuildRelease::BlackoutHit, ..bp.clone() };
    assert_eq!(build_frame(&bo, 0.99, 0.5, 0.0, 0, 1, base).intensity, 0.0);
    let hold = BuildParams { release: BuildRelease::HoldHit, ..bp.clone() };
    assert_eq!(build_frame(&hold, 0.99, 0.5, 0.0, 0, 1, base), Look { color: [255.0, 255.0, 255.0, 0.0, 0.0, 0.0], intensity: 1.0 });
    // movement widens and speeds up
    let mv = BuildParams { movement: 1.0, ..bp };
    let amp = |p: f32| (0..200).map(|i| build_motion(&mv, p, i as f64 * 0.05, 0, 1).pan.abs()).fold(0.0f32, f32::max);
    assert!(amp(0.9) > amp(0.1) * 2.0);
    assert!(build_motion(&BuildParams { movement: 0.0, ..mv.clone() }, 0.5, 0.0, 0, 1).is_none());
    // JSON shape
    let e: Effect = serde_json::from_str(r#"{"type":"build","strobe":0.8,"release":"blackout_hit"}"#).unwrap();
    assert!(matches!(e, Effect::Build(b) if b.release == BuildRelease::BlackoutHit && b.strobe == 0.8 && b.movement == 0.6));
}

fn red_show() -> Show {
    let mut s = Show::new(ShowMeta { track_id: "red".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 600_000.0, RED)] });
    s
}

fn venue_with_mover() -> perform_lighting::Venue {
    let mut v = test_venue(2);
    let ch = |o, k, d| Channel { offset: o, kind: k, name: String::new(), cell: 0, default: d };
    v.fixtures.push(Fixture {
        id: 50,
        name: "Mover".into(),
        kind: "mover".into(),
        profile: String::new(),
        maker: String::new(),
        mode: String::new(),
        universe: 0,
        address: 200,
        channels: vec![ch(0, ChannelKind::Pan, 128), ch(1, ChannelKind::Tilt, 128), ch(2, ChannelKind::Intensity, 0), ch(3, ChannelKind::FunctionSpeed, 0)],
        cells: 1,
        position: None,
        beam_angle: None,
        aim: None,
        mount: None,
        profile_id: None,
        flip: false,
    });
    v
}

struct Rig {
    r: Renderer,
    t: f64,
    pos: f64,
    s: Settings,
}

impl Rig {
    fn new(show: Show) -> Rig {
        let mut r = Renderer::new(venue_with_mover());
        let ps = Arc::new(r.prepare(show));
        r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
        Rig { r, t: 10.0, pos: 0.0, s: Settings { autoloop: None, flash_limit: 0, ..Default::default() } }
    }
    fn step(&mut self, dt: f64) {
        self.t += dt;
        self.pos += dt;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: self.pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        self.r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, self.t, &self.s);
    }
    fn cmd(&mut self, c: LiveCmd) {
        let t = self.t;
        self.r.command(c, t);
    }
    fn status(&self) -> LiveStatus {
        let mut s = LiveStatus::default();
        self.r.live.status_into(&mut s, self.t);
        s
    }
    fn u(&self, a: usize) -> u8 {
        self.r.universes[0].1[a]
    }
}

fn build_ov(bars: u32, until_drop: bool, manual: bool) -> Override {
    Override::new("b", OverrideKind::Build { bars, until_drop, manual, params: BuildParams { release: BuildRelease::Hit, ..Default::default() } })
}

#[test]
fn live_build_ends_on_the_bar_and_fires_the_hit() {
    let mut g = Rig::new(red_show());
    g.step(0.01);
    // 120 BPM: 2 bars = 8 beats = 4 s, pressed at beat ~0.02 → ends at beat 8
    g.cmd(LiveCmd::Press(build_ov(2, false, false)));
    g.step(0.01);
    let st = g.status();
    let o = &st.overrides[0];
    assert_eq!((o.kind.as_str(), o.priority), ("build", 40));
    assert!((o.beats_left.unwrap() - 7.96).abs() < 0.05, "{:?}", o.beats_left);
    // pan moves on the mover during the build, wedges untouched channels stay sane
    let mut pans = vec![];
    for _ in 0..390 {
        g.step(0.01);
        pans.push(g.u(199));
    }
    assert!(pans.iter().any(|p| *p != 128), "mover sweeps");
    assert!(g.status().overrides.iter().any(|o| o.kind == "build" && o.progress.unwrap() > 0.95));
    g.step(0.1); // past beat 8
    g.step(0.01);
    let st = g.status();
    assert!(st.overrides.iter().all(|o| o.kind != "build"), "build done");
    assert!(st.overrides.iter().any(|o| o.id == "build-hit"), "hit fired");
    let w = &g.r.universes[0].1[0..4];
    assert!(w.iter().all(|x| *x >= 240), "white hit {w:?}");
    for _ in 0..200 {
        g.step(0.01);
    }
    assert_eq!(&g.r.universes[0].1[0..4], &[255, 255, 0, 0], "back to the show");
    assert_eq!(g.u(199), 128, "mover back at rest");
    assert!(g.r.live.idle());
}

#[test]
fn manual_build_drops_on_release_and_phrase_build_ends_on_the_line() {
    let mut g = Rig::new(red_show());
    g.step(0.01);
    g.cmd(LiveCmd::Press(build_ov(0, false, true)));
    for _ in 0..2000 {
        g.step(0.01); // 20 s = 40 beats: a manual build never ends by itself
    }
    assert!(g.status().overrides.iter().any(|o| o.kind == "build" && o.progress.is_none()));
    g.cmd(LiveCmd::Release("b".into()));
    g.step(0.01);
    assert!(g.status().overrides.iter().any(|o| o.id == "build-hit"));
    assert!(g.status().overrides.iter().all(|o| o.kind != "build"));

    // phrase: pressed at beat ~44 → ends at 64 (next 32-beat line ≥ 2 bars away)
    let mut g = Rig::new(red_show());
    g.pos = 22.0;
    g.step(0.0);
    g.cmd(LiveCmd::Press(build_ov(0, false, false)));
    g.step(0.01);
    let bl = g.status().overrides[0].beats_left.unwrap();
    assert!((bl - 19.98).abs() < 0.05, "{bl}");
}

#[test]
fn build_until_the_drop_and_fog_near_the_end() {
    let mut s = red_show();
    s.timebase = Timebase::Beats;
    s.tracks[0].cues[0].end = 1000.0;
    s.sections = vec![Section { start: 48.0, end: 80.0, kind: SectionKind::Drop, label: "Drop".into(), energy: 1.0, why: String::new() }];
    let mut g = Rig::new(s);
    g.pos = 10.0; // beat 20: the drop is 28 beats away
    g.step(0.0);
    g.cmd(LiveCmd::FogSettings(FogSettings { armed: true, min_gap_ms: 1000, ..Default::default() }));
    g.cmd(LiveCmd::Press(build_ov(0, true, false)));
    g.step(0.01);
    let bl = g.status().overrides[0].beats_left.unwrap();
    assert!((bl - 27.98).abs() < 0.05, "ends at the drop: {bl}");
    let mut fog_at = None;
    let mut hit_at = None;
    for _ in 0..1500 {
        g.step(0.01);
        let st = g.status();
        if st.fog.on && fog_at.is_none() {
            fog_at = Some(g.pos);
            assert_eq!(st.fog.reason, "build");
        }
        if st.overrides.iter().any(|o| o.id == "build-hit") && hit_at.is_none() {
            hit_at = Some(g.pos);
        }
    }
    let (f, h) = (fog_at.expect("fog fired"), hit_at.expect("hit fired"));
    assert!((h - 24.0).abs() < 0.03, "hit on the drop at 24 s: {h}");
    assert!(f > 10.0 + 0.8 * 14.0 - 0.05 && f < h, "fog in the last 20 %: {f}");
}

#[test]
fn show_build_cue_with_hit_and_editor_keeps_user_builds() {
    let mut s = red_show();
    s.timebase = Timebase::Beats;
    s.tracks[0].cues[0].end = 1000.0;
    s.sections = vec![
        Section { start: 0.0, end: 32.0, kind: SectionKind::Build, label: "Build".into(), energy: 0.5, why: String::new() },
        Section { start: 32.0, end: 64.0, kind: SectionKind::Drop, label: "Drop".into(), energy: 1.0, why: String::new() },
    ];
    let mut e = ShowEditor::new(s);
    let params = BuildParams { release: BuildRelease::BlackoutHit, strobe: 0.0, ..Default::default() };
    e.apply(&EditOp::InsertBuild { start: 16.0, end: 32.0, groups: vec![], params, hit_beats: 2.0 }).unwrap();
    let all = e.show.tracks.iter().find(|t| t.group == "all").unwrap();
    assert_eq!(all.cues.len(), 3, "red base split around the build");
    let b = all.cues.iter().find(|c| matches!(c.effect, Some(Effect::Build(_)))).unwrap();
    assert_eq!((b.start, b.end), (16.0, 34.0));
    // rendered: black on the last beat before the drop, white hit at the drop, decayed after
    let mut g = Rig::new(e.show.clone());
    let at = |g: &mut Rig, beat: f64| {
        g.pos = beat / 2.0;
        g.step(0.0);
        [g.u(0), g.u(1), g.u(2), g.u(3)]
    };
    assert_eq!(at(&mut g, 31.5)[0], 0, "blackout beat");
    let hit = at(&mut g, 32.01);
    assert!(hit.iter().all(|x| *x >= 240), "hit {hit:?}");
    let late = at(&mut g, 33.9);
    assert!(late[0] < 20, "hit decays {late:?}");
    assert_eq!(at(&mut g, 40.0), [255, 255, 0, 0]);
    let mid = at(&mut g, 24.0);
    assert!(mid[0] > 0 && mid[0] < 255, "mid build {mid:?}");
    // regenerate the build section from a "generated" show: the user build survives
    let mut gen = e.show.clone();
    gen.tracks = vec![GroupTrack { group: "all".into(), cues: vec![cue(0.0, 1000.0, Color::rgb(0, 0, 255))] }];
    e.apply(&EditOp::RegenerateSection { section: 0, from: Box::new(gen) }).unwrap();
    let all = e.show.tracks.iter().find(|t| t.group == "all").unwrap();
    assert!(all.cues.iter().any(|c| matches!(&c.effect, Some(Effect::Build(b)) if b.user) && c.start == 16.0 && c.end == 34.0));
    assert!(all.cues.iter().any(|c| c.color == Color::rgb(0, 0, 255) && c.start == 0.0 && c.end == 16.0), "{:?}", all.cues);
}

#[test]
fn six_distinct_architectural_build_styles_never_repeat_in_a_song() {
    use perform_lighting::analysis::analyse_pcm_v3;
    use perform_lighting::generate::{generate_with, GenParams};
    // 1. All 6 build styles produce pairwise distinct spatial patterns across 15 fixtures
    let base = Look { color: RED.to_f(), intensity: 1.0 };
    let mut sigs: Vec<Vec<u32>> = vec![];
    for style in 0..6u8 {
        let bp = BuildParams { strobe: 0.0, movement: 1.0, tension: true, style, ..Default::default() };
        let sig: Vec<u32> = (0..12)
            .flat_map(|step| (0..15).map(move |idx| (step, idx)))
            .map(|(step, idx)| (build_frame(&bp, 0.3, 16.0, step as f64 * 0.5 + 0.05, idx, 15, base).intensity * 100.0).round() as u32)
            .collect();
        assert!(!sigs.contains(&sig), "build style {style} matches an earlier style");
        sigs.push(sig);
    }
    // 2. Generated shows with 2+ builds assign distinct styles to Build 1 and Build 2
    let sr = 22050;
    let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
    let a = analyse_pcm_v3(&pcm, sr, bpm, off);
    let mut seen_styles = std::collections::BTreeSet::new();
    for seed in 1..=12u64 {
        let mut p = GenParams::preset("club");
        p.seed = seed;
        let show = generate_with(&a, &p);
        let styles: Vec<u8> = show
            .tracks
            .iter()
            .flat_map(|t| &t.cues)
            .filter_map(|c| if let Some(Effect::Build(bp)) = &c.effect { Some(bp.style) } else { None })
            .collect();
        for &st in &styles {
            seen_styles.insert(st);
        }
        assert!(styles.len() >= 2, "seed {seed}: expected >= 2 builds in story track, got {styles:?}");
        assert_ne!(styles[0], styles[1], "seed {seed}: Build 1 and Build 2 must never share the same style: {styles:?}");
    }
    assert_eq!(seen_styles.len(), 6, "all 6 build styles should appear across seeds: {seen_styles:?}");
}

/// [restraint] A generated build keeps white and the outer stage for the drop, mirrored on a rig whose "all" lists the
/// bars after the wedges, centre first.
#[test]
fn generated_builds_keep_white_and_the_full_rig_for_the_drop() {
    use perform_lighting::generate::{generate_with, GenParams};
    use perform_lighting::pixels::venue::pixel_bars_venue;
    use perform_lighting::soundswitch::venues;
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let rig = pixel_bars_venue(&venues::import(&b, "MAIN", "motion").unwrap()).unwrap();
    let sr = 22050;
    let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
    let a = perform_lighting::analysis::analyse_pcm_v3(&pcm, sr, bpm, off);
    let mut p = GenParams::preset("club");
    p.scheme = "blood_red".into();
    p.restraint = 0.5;
    let mut show = generate_with(&a, &p);
    for t in &mut show.tracks {
        t.cues.retain(|c| matches!(&c.effect, Some(Effect::Build(_))));
    }
    let builds: Vec<(f64, f64)> = show.tracks.iter().flat_map(|t| &t.cues).map(|c| (c.start, c.end)).collect();
    assert!(!builds.is_empty());
    let st = perform_lighting::strip::render_strip(&show, &rig, 50.0);
    let px = |f: usize, k: usize| &st.rgb[(f * st.samples + k) * 3..][..3];
    let (mut lit, mut seen) = (0, 0);
    for (s, e) in builds {
        for k in (show.to_ms(s) * 0.05) as usize + 1..(show.to_ms(e) * 0.05) as usize {
            seen += 1;
            for i in 0..5 {
                assert_eq!(px(i, k), px(9 - i, k), "mirrored at sample {k}");
            }
            for f in [0, 1, 8, 9] {
                assert_eq!(px(f, k), [0, 0, 0], "outer wedge {f} dark at sample {k}");
            }
            for f in 0..st.fixtures.len() {
                let c = px(f, k);
                assert!(c[0] < 40 || c[1].min(c[2]) < c[0] / 2, "white in a red build: fixture {f} {c:?}");
            }
            lit += (2..8).any(|f| px(f, k)[0] > 40) as usize;
        }
    }
    assert!(lit * 4 > seen, "the build is lit: {lit} of {seen}");
}
