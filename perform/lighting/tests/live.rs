//! Live layer: overrides (priorities, fades, momentary / latched, strobe sync, flash, freeze,
//! colour per group, chase speed), fog (arm, burst, hold cap, cooldown, duty, auto timer, before
//! drop, DMX channel immune to master / blackout), scenes (fade, mix, non-exclusive), cue stacks
//! (GO / back / follow), and the render cost when idle.
use std::sync::Arc;

use perform_lighting::live::*;
use perform_lighting::render::DeckShow;
use perform_lighting::scene::*;
use perform_lighting::show::*;
use perform_lighting::venue::{Channel, ChannelKind, Fixture, Group};
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn red_show() -> Show {
    let mut s = Show::new(ShowMeta { track_id: "red".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 600_000.0, RED)] });
    s
}

fn deck(pos: f64) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

/// 4 wedges (dimmer + RGB @ 1, 11, 21, 31) in groups "left" (0,1) / "right" (2,3), + a fog machine @ 100.
fn venue() -> perform_lighting::Venue {
    let mut v = test_venue(4);
    v.groups.push(Group { name: "left".into(), fixtures: vec![10, 11] });
    v.groups.push(Group { name: "right".into(), fixtures: vec![12, 13] });
    v.fixtures.push(Fixture {
        id: 99,
        name: "Fog".into(),
        kind: "fog".into(),
        profile: "fog".into(),
        maker: String::new(),
        mode: String::new(),
        universe: 0,
        address: 100,
        channels: vec![Channel { offset: 0, kind: ChannelKind::Fog, name: "Fog".into(), cell: 0, default: 0 }],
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
    s: Settings,
    pos: f64,
}

impl Rig {
    fn new() -> Rig {
        let mut r = Renderer::new(venue());
        let ps = Arc::new(r.prepare(red_show()));
        r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
        Rig { r, t: 100.0, s: Settings { autoloop: None, flash_limit: 0, ..Default::default() }, pos: 10.0 }
    }
    /// Advance `dt` seconds (deck plays along) and render; returns universe 0.
    fn step(&mut self, dt: f64) -> [u8; 512] {
        self.t += dt;
        self.pos += dt;
        let inp = MixInput { decks: perform_lighting::render::pad2([deck(self.pos), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
        self.r.render(&inp, self.t, &self.s)[0].1
    }
    fn cmd(&mut self, c: LiveCmd) {
        let t = self.t;
        self.r.command(c, t);
    }
    fn wedge(&mut self, i: usize) -> [u8; 4] {
        let u = self.r.universes[0].1;
        let a = 10 * i;
        [u[a], u[a + 1], u[a + 2], u[a + 3]]
    }
}

#[test]
fn colour_override_per_group_with_fades_and_release() {
    let mut g = Rig::new();
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    let mut ov = Override::new("c", OverrideKind::Color { color: BLUE });
    ov.groups = vec!["right".into()];
    ov.fade_in_ms = 200.0;
    ov.fade_out_ms = 100.0;
    g.cmd(LiveCmd::Press(ov));
    g.step(0.0);
    g.step(0.1); // halfway into the fade
    let w2 = g.wedge(2);
    assert!(w2[1] > 100 && w2[1] < 160 && w2[3] > 100 && w2[3] < 160, "half faded {w2:?}");
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "left group untouched");
    g.step(0.15);
    assert_eq!(g.wedge(2), [255, 0, 0, 255]);
    assert_eq!(g.wedge(3), [255, 0, 0, 255]);
    g.cmd(LiveCmd::Release("c".into()));
    g.step(0.05);
    assert!(g.wedge(2)[1] > 50, "fading out");
    g.step(0.1);
    assert_eq!(g.wedge(2), [255, 255, 0, 0]);
    assert!(g.r.live.idle(), "released overrides are dropped");
}

#[test]
fn priorities_blackout_beats_flash_beats_colour_and_latched_toggle() {
    let mut g = Rig::new();
    g.step(0.02);
    let mut col = Override::new("col", OverrideKind::Color { color: BLUE });
    col.latched = true;
    g.cmd(LiveCmd::Toggle(col.clone()));
    g.cmd(LiveCmd::Press(Override::new("bo", OverrideKind::Blackout)));
    g.step(0.02);
    assert_eq!(g.wedge(0)[0], 0, "blackout (100) over colour (10)");
    g.cmd(LiveCmd::Release("bo".into()));
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 0, 0, 255], "latched colour still on");
    g.cmd(LiveCmd::Toggle(col));
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "second toggle releases");
    // flash: full white at once, decays, ends by itself
    g.cmd(LiveCmd::Press(Override::new("hit", OverrideKind::Flash { color: Some(Color::WHITE), decay_ms: 400.0 })));
    g.step(0.0);
    assert_eq!(g.wedge(0), [255, 255, 255, 255]);
    g.step(0.2);
    let w = g.wedge(0);
    assert!(w[2] > 20 && w[2] < 200, "decaying {w:?}");
    g.step(0.3);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    assert!(g.r.live.idle());
}

#[test]
fn strobe_is_beat_synced_or_hz_and_master_applies_on_top() {
    let mut g = Rig::new();
    g.pos = 0.0;
    g.step(0.0);
    // every 1/4 beat at 120 BPM = 125 ms period, 50 % duty: on for the first 62.5 ms
    g.cmd(LiveCmd::Press(Override::new("s", OverrideKind::Strobe { hz: 0.0, every_beats: 0.25, duty: 0.5, color: None })));
    let mut on = 0;
    let mut n = 0;
    for _ in 0..200 {
        g.step(0.005);
        n += 1;
        let w = g.wedge(0);
        if w[0] == 255 {
            assert_eq!(&w[1..], &[255, 255, 255], "white flashes");
            on += 1;
        } else {
            assert_eq!(w[0], 0);
        }
        // phase follows the deck's beat grid
        let beat = g.pos * 2.0;
        let ph = (beat / 0.25).rem_euclid(1.0);
        if ph > 0.05 && ph < 0.45 {
            assert_eq!(w[0], 255, "on in the first half of each 16th (pos {})", g.pos);
        }
        if ph > 0.55 && ph < 0.95 {
            assert_eq!(w[0], 0, "off in the second half (pos {})", g.pos);
        }
    }
    assert!((on as f64 / n as f64 - 0.5).abs() < 0.08);
    g.s.master = 0.5;
    let mut max = 0;
    for _ in 0..40 {
        g.step(0.005);
        max = max.max(g.wedge(0)[0]);
    }
    assert_eq!(max, 128, "master dimmer after overrides");
}

#[test]
fn a_strobe_in_beats_never_outruns_the_rig() {
    let mut g = Rig::new();
    g.pos = 0.0;
    g.step(0.0);
    // 1/32 beat at 120 = 64 a second; the rig shows 44 frames
    g.cmd(LiveCmd::Press(Override::new("s", OverrideKind::Strobe { hz: 0.0, every_beats: 0.03125, duty: 0.5, color: None })));
    let (mut n, mut was) = (0, false);
    for _ in 0..2000 {
        g.step(0.001);
        let on = g.wedge(0)[0] == 255;
        n += (on && !was) as u32;
        was = on;
    }
    assert!((12..=29).contains(&n), "{n} flashes in 2 s");
}

#[test]
fn freeze_holds_the_look_and_intensity_full_white() {
    let mut g = Rig::new();
    g.step(0.02);
    g.cmd(LiveCmd::Press(Override::new("fz", OverrideKind::Freeze)));
    g.step(0.02);
    // the show changes under the freeze: swap in a blue show
    let mut blue = red_show();
    blue.tracks[0].cues[0].color = BLUE;
    let ps = Arc::new(g.r.prepare(blue));
    g.r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "frozen red");
    g.cmd(LiveCmd::Release("fz".into()));
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 0, 0, 255]);
    g.cmd(LiveCmd::Press(Override::new("fw", OverrideKind::Intensity { level: 1.0, color: Some(Color::WHITE) })));
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 255, 255]);
}

#[test]
fn chase_speed_scales_effects_and_relocks_to_the_grid() {
    let mut cc = perform_lighting::render::ChaseClock::default();
    assert_eq!(cc.map(10.0, 1.0), 10.0);
    let a = cc.map(10.0, 2.0);
    let b = cc.map(11.0, 2.0);
    assert!((b - a - 2.0).abs() < 1e-9, "double speed");
    assert!((cc.map(30.0, 2.0) - (b + 19.0)).abs() < 1e-9, "a seek jumps through");
    assert_eq!(cc.map(31.0, 1.0), 31.0, "factor 1 = grid again");
    // through the renderer: the override's factor is visible
    let mut g = Rig::new();
    g.cmd(LiveCmd::Press(Override::new("ch", OverrideKind::ChaseSpeed { factor: 2.0 })));
    g.step(0.02);
    assert_eq!(g.r.live.chase_factor(), 2.0);
}

fn fog_settings() -> FogSettings {
    FogSettings { armed: true, burst_ms: 1000, max_burst_ms: 3000, min_gap_ms: 2000, max_duty: 0.25, duty_window_s: 60.0, ..Default::default() }
}

fn fog(g: &Rig) -> u8 {
    g.r.universes[0].1[99]
}

#[test]
fn fog_needs_arming_bursts_and_ignores_master_and_blackout() {
    let mut g = Rig::new();
    g.step(0.02);
    g.cmd(LiveCmd::FogBurst { ms: None });
    g.step(0.02);
    assert_eq!(fog(&g), 0, "unarmed: nothing");
    let mut st = LiveStatus::default();
    g.r.live.status_into(&mut st, g.t);
    assert_eq!(st.fog.blocked.as_deref(), Some("fog is not armed"));
    g.cmd(LiveCmd::FogSettings(fog_settings()));
    g.cmd(LiveCmd::FogBurst { ms: None });
    g.s.blackout = true;
    g.step(0.02);
    assert_eq!(fog(&g), 255, "fog runs through blackout");
    assert_eq!(g.wedge(0)[0], 0);
    g.s.blackout = false;
    g.step(1.0);
    assert_eq!(fog(&g), 0, "burst ended after 1 s");
    // cooldown 2 s
    g.cmd(LiveCmd::FogBurst { ms: None });
    g.step(0.02);
    assert_eq!(fog(&g), 0);
    g.r.live.status_into(&mut st, g.t);
    assert!(st.fog.blocked.as_deref().unwrap().starts_with("cooldown"), "{:?}", st.fog.blocked);
    g.step(2.0);
    g.cmd(LiveCmd::FogBurst { ms: None });
    g.step(0.02);
    assert_eq!(fog(&g), 255);
    // disarming stops it at once
    g.cmd(LiveCmd::FogSettings(FogSettings { armed: false, ..fog_settings() }));
    g.step(0.02);
    assert_eq!(fog(&g), 0);
}

#[test]
fn fog_hold_is_capped_and_duty_limit_blocks() {
    let mut g = Rig::new();
    g.cmd(LiveCmd::FogSettings(fog_settings()));
    g.cmd(LiveCmd::FogHold(true));
    let mut on_s = 0.0f64;
    for _ in 0..500 {
        g.step(0.01);
        if fog(&g) > 0 {
            on_s += 0.01;
        }
    }
    assert!((on_s - 3.0).abs() < 0.05, "held 5 s, capped at max burst 3 s: {on_s}");
    g.cmd(LiveCmd::FogHold(false));
    // 3 s + bursts: duty window 60 s at 25 % = 15 s
    let mut total = on_s;
    for _ in 0..40 {
        g.step(2.0);
        g.cmd(LiveCmd::FogBurst { ms: Some(3000) });
        for _ in 0..300 {
            g.step(0.01);
            if fog(&g) > 0 {
                total += 0.01;
            }
        }
    }
    // over the whole run (~ 40 × 5 s = 200 s) the duty never exceeded 25 % per 60 s window
    let mut st = LiveStatus::default();
    g.r.live.status_into(&mut st, g.t);
    assert!(st.fog.duty <= 0.26, "duty {}", st.fog.duty);
    assert!(total < 200.0 * 0.26 + 3.0, "total fog {total} s");
}

#[test]
fn fog_auto_timer_and_before_drop() {
    let mut g = Rig::new();
    g.cmd(LiveCmd::FogSettings(FogSettings { auto_every_s: 10.0, auto_burst_ms: 500, ..fog_settings() }));
    let mut bursts = 0;
    let mut was = false;
    for _ in 0..3500 {
        g.step(0.01);
        let on = fog(&g) > 0;
        if on && !was {
            bursts += 1;
        }
        was = on;
    }
    assert_eq!(bursts, 3, "35 s with a 10 s timer (first one 10 s after setting)");

    // before drop: a show with a drop section at 64 beats (32 s at 120 BPM); lead 8 beats = 4 s
    let mut g = Rig::new();
    let mut s = red_show();
    s.timebase = Timebase::Beats;
    s.tracks[0].cues[0].end = 1000.0;
    s.sections = vec![
        Section { start: 0.0, end: 64.0, kind: SectionKind::Build, label: "Build".into(), energy: 0.5, why: String::new() },
        Section { start: 64.0, end: 128.0, kind: SectionKind::Drop, label: "Drop".into(), energy: 1.0, why: String::new() },
    ];
    let ps = Arc::new(g.r.prepare(s));
    g.r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    g.pos = 20.0;
    g.cmd(LiveCmd::FogSettings(FogSettings { before_drop: true, before_drop_beats: 8.0, before_drop_ms: 2000, ..fog_settings() }));
    let mut first_on = None;
    for _ in 0..1500 {
        g.step(0.01);
        if fog(&g) > 0 && first_on.is_none() {
            first_on = Some(g.pos);
        }
    }
    let t = first_on.expect("fogged before the drop");
    assert!((t - 28.0).abs() < 0.05, "fog at {t} s, drop at 32 s, lead 4 s");
    let mut st = LiveStatus::default();
    g.r.live.status_into(&mut st, g.t);
    assert!(st.fog.reason.starts_with("before drop at 0:32"), "{}", st.fog.reason);
}

#[test]
fn scenes_fade_mix_and_release() {
    let mut g = Rig::new();
    g.step(0.02);
    let blue = Scene::solid("b", "Blue", "all", BLUE, 1.0);
    g.cmd(LiveCmd::SceneGo { scene: blue.clone(), fade_ms: 200.0 });
    g.step(0.0);
    g.step(0.1);
    let w = g.wedge(0);
    assert!(w[1] > 60 && w[3] > 60, "crossfading show → scene {w:?}");
    g.step(0.2);
    assert_eq!(g.wedge(0), [255, 0, 0, 255]);
    let mut st = LiveStatus::default();
    g.r.live.status_into(&mut st, g.t);
    assert_eq!(st.mode, LiveMode::Scene);
    assert_eq!(st.scene.as_deref(), Some("b"));
    // scene → scene crossfade
    let green = Scene::solid("g", "Green", "all", Color::rgb(0, 255, 0), 1.0);
    g.cmd(LiveCmd::SceneGo { scene: green, fade_ms: 200.0 });
    g.step(0.0);
    g.step(0.1);
    let w = g.wedge(0);
    assert!(w[1] < 10 && w[2] > 60 && w[3] > 60, "blue → green {w:?}");
    g.step(0.2);
    assert_eq!(g.wedge(0), [255, 0, 255, 0]);
    // mix fader
    g.cmd(LiveCmd::Mix(0.5));
    g.step(0.5);
    assert_eq!(g.wedge(0), [255, 128, 128, 0], "half show red, half scene green");
    g.cmd(LiveCmd::Mode { mode: LiveMode::Scene, fade_ms: 0.0 });
    g.cmd(LiveCmd::SceneRelease { fade_ms: 100.0 });
    g.step(0.0);
    g.step(0.2);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "back to the show");
    g.r.live.status_into(&mut st, g.t);
    assert_eq!(st.mode, LiveMode::Show);
    assert_eq!(st.scene, None);
}

#[test]
fn non_exclusive_scene_leaves_other_fixtures_on_the_show() {
    let mut g = Rig::new();
    let mut sc = Scene::solid("r", "Right blue", "right", BLUE, 1.0);
    sc.exclusive = false;
    g.cmd(LiveCmd::SceneGo { scene: sc.clone(), fade_ms: 0.0 });
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    assert_eq!(g.wedge(3), [255, 0, 0, 255]);
    sc.exclusive = true;
    sc.id = "r2".into();
    g.cmd(LiveCmd::SceneGo { scene: sc, fade_ms: 0.0 });
    g.step(0.02);
    assert_eq!(g.wedge(0)[0], 0, "exclusive scene: uncovered fixtures dark");
}

#[test]
fn cue_stack_go_back_follow_and_loop() {
    let mut g = Rig::new();
    g.pos = 0.0;
    let scenes = vec![
        Some(Scene::solid("a", "A", "all", RED, 1.0)),
        Some(Scene::solid("b", "B", "all", BLUE, 1.0)),
        None, // deleted scene: skipped
        Some(Scene::solid("c", "C", "all", Color::rgb(0, 255, 0), 1.0)),
    ];
    let step = |s: &str, follow| StackStep { scene: s.into(), fade_ms: 0.0, fade_beats: 0.0, follow, label: String::new() };
    let stack = CueStack {
        id: "st".into(),
        name: "Set".into(),
        steps: vec![step("a", Follow::Manual), step("b", Follow::AfterBeats { beats: 4.0 }), step("gone", Follow::Manual), step("c", Follow::NextBar)],
        looped: true,
        created: 0,
        modified: 0,
    };
    g.cmd(LiveCmd::StackLoad { stack, scenes, go: true });
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "step 1");
    g.cmd(LiveCmd::StackGo);
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 0, 0, 255], "step 2");
    let mut st = LiveStatus::default();
    g.r.live.status_into(&mut st, g.t);
    let s = st.stack.clone().unwrap();
    assert_eq!((s.index, s.steps, s.next.as_str()), (Some(1), 4, "(missing scene)"));
    assert!(s.follow_in_s.unwrap() > 1.9 && s.follow_in_s.unwrap() <= 2.0);
    // after 4 beats (2 s) it moves on, skipping the deleted step
    g.step(1.0);
    assert_eq!(g.wedge(0), [255, 0, 0, 255]);
    g.step(1.05);
    assert_eq!(g.wedge(0), [255, 0, 255, 0], "followed to step 4");
    // NextBar: wraps (loop) to step 1 on the next bar line
    for _ in 0..250 {
        g.step(0.01);
    }
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "looped to step 1");
    g.cmd(LiveCmd::StackBack);
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 0, 255, 0], "back wraps to the last step");
    g.cmd(LiveCmd::StackRelease { fade_ms: 0.0 });
    g.step(0.02);
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    assert!(g.r.live.idle());
}

#[test]
fn idle_live_layer_costs_almost_nothing() {
    let mut g = Rig::new();
    for _ in 0..200 {
        g.step(0.0227);
    }
    let t0 = std::time::Instant::now();
    for _ in 0..2000 {
        g.step(0.0227);
    }
    let idle = t0.elapsed().as_secs_f64() / 2000.0;
    g.cmd(LiveCmd::Press(Override::new("s", OverrideKind::Strobe { hz: 10.0, every_beats: 0.0, duty: 0.5, color: None })));
    g.cmd(LiveCmd::Press(Override::new("c", OverrideKind::Color { color: BLUE })));
    g.cmd(LiveCmd::SceneGo { scene: Scene::solid("b", "B", "all", BLUE, 1.0), fade_ms: 0.0 });
    let t0 = std::time::Instant::now();
    for _ in 0..2000 {
        g.step(0.0227);
    }
    let busy = t0.elapsed().as_secs_f64() / 2000.0;
    eprintln!("render per frame: idle {:.2} µs, with 2 overrides + scene {:.2} µs", idle * 1e6, busy * 1e6);
    assert!(busy < 200e-6, "live layer must stay cheap (debug build): {busy}");
}
