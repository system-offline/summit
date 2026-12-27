//! Lighting bugs the robot at the light desk saw (ffi/tests/robot_lights.rs), each by the fewest presses that showed it.
use std::sync::Arc;

use perform_lighting::live::*;
use perform_lighting::render::{pad2, ChaseClock, DeckShow};
use perform_lighting::show::*;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

struct Rig {
    r: Renderer,
    s: Settings,
    t: f64,
    pos: f64,
    rate: f64,
}

impl Rig {
    /// Four wedges, one cue each (120 BPM), flash limit as given.
    fn new(cues: Vec<Cue>, limit: u8) -> Rig {
        let mut s = Show::new(ShowMeta { track_id: "x".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
        s.tracks = vec![GroupTrack { group: "all".into(), cues }];
        let mut r = Renderer::new(test_venue(4));
        r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(s)), gen: Some(1) });
        let mut g = Rig { r, s: Settings { autoloop: None, flash_limit: limit, ..Default::default() }, t: 100.0, pos: 10.0, rate: 1.0 };
        g.run(3.0);
        g
    }
    /// Seconds on; every light's level, frame by frame.
    fn run(&mut self, secs: f64) -> Vec<f32> {
        (0..(secs * 44.0).round() as usize)
            .map(|_| {
                self.t += 1.0 / 44.0;
                self.pos += self.rate / 44.0;
                let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: self.pos, rate: self.rate, volume: 1.0, bpm: 120.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
                self.r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, self.t, &self.s);
                let l = &self.r.looks[0];
                l.color.iter().copied().fold(0.0, f32::max) / 255.0 * l.intensity
            })
            .collect()
    }
    fn press(&mut self, id: &str, kind: OverrideKind, fade: f32) {
        let t = self.t;
        self.r.command(LiveCmd::Press(Override { fade_in_ms: fade, fade_out_ms: fade, ..Override::new(id, kind) }), t);
    }
}

/// L1: with the flash limit holding a strobe back, the master fader at 0 left the rig lit, up to full white.
#[test]
fn the_master_at_zero_is_dark_at_once_whatever_the_flash_limit_does() {
    let mut g = Rig::new(vec![cue(0.0, 600_000.0, RED)], 3);
    g.press("s", OverrideKind::Strobe { hz: 0.0, every_beats: 0.25, duty: 0.5, color: None }, 0.0);
    g.run(1.7);
    assert!(g.r.flash.status().limiting);
    g.s.master = 0.0;
    let l = g.run(3.0);
    let lit = l.iter().filter(|x| **x > 0.0).count();
    assert_eq!(lit, 0, "lit for {:.2} s after the master went to 0, up to {:.2}", lit as f64 / 44.0, l.iter().copied().fold(0.0, f32::max));
}

/// L2: a build let go of while a hand holds the platter: its hit is measured in beats of a tempo near 0, and the rig
/// stayed white for as long.
#[test]
fn the_hit_of_a_build_ends_with_the_platter_held() {
    let mut g = Rig::new(vec![cue(0.0, 600_000.0, BLUE)], 0);
    g.press("b", OverrideKind::Build { bars: 4, until_drop: false, manual: false, params: Default::default() }, 0.0);
    g.run(1.0);
    g.rate = 0.001;
    g.run(0.5);
    let t = g.t;
    g.r.command(LiveCmd::Release("b".into()), t);
    g.run(2.0);
    let mut s = LiveStatus::default();
    g.r.live.status_into(&mut s, g.t);
    assert!(s.overrides.is_empty(), "2 s later: {:?} at {:?}", s.overrides[0].id, g.r.looks[0]);
}

/// L3: "dim to 20 %" with a fade flashed lights white that were dark by their colour (black at full).
#[test]
fn a_dim_pad_never_flashes_a_dark_light() {
    for black_at in [1.0, 0.0] {
        let dark = Cue { intensity: black_at, ..cue(0.0, 600_000.0, Color::BLACK) };
        let mut g = Rig::new(vec![dark], 0);
        g.press("dim", OverrideKind::Intensity { level: 0.2, color: None }, 500.0);
        let l = g.run(1.0);
        let top = l.iter().copied().fold(0.0, f32::max);
        assert!(top <= 0.21, "a dark light went to {top:.2} on its way to 0.2");
    }
}

/// L4: a pad's fade showed the colour a dark light has in its show, jumping when that changed.
#[test]
fn a_pad_over_a_dark_light_shows_the_pads_colour_only() {
    let mut cues = vec![];
    for k in 0..200 {
        let t = 10_000.0 + 100.0 * k as f64;
        cues.push(Cue { intensity: 0.0, ..cue(t, t + 100.0, if k % 2 == 0 { RED } else { Color::BLACK }) });
    }
    let mut g = Rig::new(cues, 0);
    g.press("full", OverrideKind::Intensity { level: 1.0, color: Some(BLUE) }, 1000.0);
    let l = g.run(1.0);
    let jump = l.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(jump < 0.05 && g.r.looks[0].color[0] < 1.0, "jumps by {jump:.2} in a one-second fade, {:?}", g.r.looks[0].color);
}

/// L5: letting go of the chase speed threw every move back to the grid in one frame.
#[test]
fn letting_go_of_the_chase_speed_glides_back_onto_the_beat() {
    for factor in [0.5f32, 2.0, 4.0] {
        let mut c = ChaseClock::default();
        let (mut beat, step) = (0.0, 2.0 / 44.0);
        let mut last = c.map(beat, 1.0);
        for k in 0..44 * 60 {
            beat += step;
            let x = c.map(beat, if (44 * 5..44 * 12).contains(&k) { factor } else { 1.0 });
            // (Whole phrases of 32 beats make no difference to a move.)
            let d = (x - last + 16.0).rem_euclid(32.0) - 16.0;
            assert!(d > -1e-9 && d <= 4.001 * step, "x{factor}: the moves jump by {d:.2} beats at beat {beat:.1}");
            last = x;
        }
        assert!((last - beat).rem_euclid(32.0).min((beat - last).rem_euclid(32.0)) < 1e-6, "x{factor}: back on the beat");
    }
}

/// L6: two decks mixed: on the second one's lights the colour snapped from the lead's to the second's (at full
/// brightness) as soon as the second's show was above nothing, and back when it went dark.
#[test]
fn the_second_decks_colour_fades_in_over_the_leads() {
    use perform_lighting::mix::Blend;
    let mut b = Blend { auto: true, lead: 0, second: 1, ..Default::default() };
    (b.w[0], b.w[1]) = (1.0, 1.0);
    for own in [0.5, 1.0] {
        let at = |i: f32| b.mix(own, |d| if d == 0 { Look { color: RED.to_f(), intensity: 0.9 } } else { Look { color: BLUE.to_f(), intensity: i } });
        let steps: Vec<Look> = (0..=100).map(|k| at(k as f32 / 100.0)).collect();
        let jump = steps.windows(2).map(|w| (0..6).map(|c| (w[0].color[c] - w[1].color[c]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max);
        assert!(jump < 30.0, "share {own}: the colour jumps by {jump:.0} of 255 while the second show comes up by a hundredth");
        assert!(own < 1.0 || steps[20].color == BLUE.to_f(), "a lit second show has its lights: {:?}", steps[20]);
        assert!(steps.iter().all(|l| l.intensity >= 0.9 - 1e-6), "never darker than the lead alone");
    }
}

/// L7: a colour or scheme pad lit the lights a show keeps dark by colouring them black (a chase's gaps).
#[test]
fn a_colour_or_scheme_pad_leaves_dark_lights_dark() {
    let kinds = [OverrideKind::Color { color: BLUE }, OverrideKind::Scheme { scheme: "uv_punch".into(), params: None, realised: vec![] }];
    for kind in kinds {
        let mut g = Rig::new(vec![cue(0.0, 600_000.0, Color::BLACK)], 0);
        g.press("c", kind.clone(), 300.0);
        let top = g.run(1.0).iter().copied().fold(0.0, f32::max);
        assert!(top < 0.01, "{}: a dark light at {top:.2}", kind.name());
        // … and a light fading to black through its colour goes out, not off in a frame
        let out = Cue { color_to: Some(Color::BLACK), ..cue(13_000.0, 17_000.0, RED) };
        let mut g = Rig::new(vec![out], 0);
        g.press("c", kind.clone(), 0.0);
        let l = g.run(4.5);
        let jump = l.windows(2).map(|w| w[0] - w[1]).fold(0.0, f32::max);
        assert!(l[0] > 0.9 && *l.last().unwrap() < 0.01 && jump < 0.1, "{}: from {:.2}, falls by {jump:.2} in a frame", kind.name(), l[0]);
    }
}

/// L8: shows asked for more hits a second than the flash limit lets through, so the output pulsed the whole rig over
/// what moved there: on slow tracks (no rule at all below 90 BPM), in motif pulses and drum fills, and wherever Chase
/// speed sped a pattern up again after the rule.
#[test]
fn generated_shows_stay_within_the_flash_limit_at_any_chase_speed() {
    use perform_lighting::generate::{generate_with, GenParams};
    use perform_lighting::motif::Family;
    let p = GenParams::preset("club");
    let beats: Vec<f32> = [70.0, 84.0, 126.0, 174.0, 180.0].iter().map(|b| p.hit_beats(*b)).collect();
    assert_eq!(beats, [0.5, 0.5, 1.0, 1.0, 2.0]);
    assert_eq!(GenParams { flash_limit: 0, ..p.clone() }.hit_beats(126.0), 0.0);

    let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(22050);
    let a = perform_lighting::analysis::analyse_pcm_v3(&pcm, 22050, bpm, off);
    let (mut pulses, mut pixels, mut languages) = (0, 0, 0);
    for seed in 1..=12 {
        // (as the Generate sheet sends it with pixel patterns on)
        let j = format!(r#"{{"style":"club","seed":{seed},"chase_speed":2.0,"movement":0.9,"spatial":{{"pixel_fx":"on","pixel_sweeps":{},"pixel_waterfall":{}}}}}"#, seed % 3 == 0, seed % 3 == 1);
        let mut q = GenParams::parse(&j).0;
        if seed % 3 == 2 {
            q.ideas = perform_lighting::ideas::IdeaParams::auto(); // (it picks its own pixel idea)
        }
        let s = generate_with(&a, &q);
        languages += s.blocks.iter().filter(|b| b.block.starts_with("pixel_sweeps") || b.block.starts_with("pixel_waterfall")).count();
        for c in s.tracks.iter().flat_map(|t| &t.cues) {
            if s.sections.iter().any(|x| x.kind == SectionKind::Build && x.start < c.end && c.start < x.end) {
                continue;
            }
            match &c.effect {
                Some(Effect::Motif(m)) if m.family == Family::Pulse => {
                    pulses += 1;
                    assert!(m.step_beats >= 1.0, "seed {seed}: a pulse every {} beats", m.step_beats);
                }
                Some(Effect::Pixel(x)) => {
                    pixels += 1;
                    assert!(x.speed_beats >= 1.0, "seed {seed}: {} every {} beats", x.pattern.name(), x.speed_beats);
                }
                Some(Effect::Chase { step_beats, colors, .. }) if colors.contains(&Color::BLACK) => assert!(*step_beats >= 0.5, "seed {seed}: a fill at {step_beats}"),
                _ => {}
            }
        }
    }
    assert!(pulses > 0 && pixels > 0 && languages > 0, "{pulses} pulses, {pixels} pixel cues, {languages} of the pixel ideas");
}

/// L9: a generated build strobed its whole stage quicker and quicker, so the flash limit took over and the build ended
/// in a plain beat pulse. Now its runs across the stage speed up, and no light is hit twice within the pace.
#[test]
fn a_generated_build_speeds_up_without_flashing_faster() {
    use perform_lighting::build::{build_frame, BuildParams};
    use perform_lighting::generate::GenParams;
    let base = Look { color: [255.0, 255.0, 255.0, 0.0, 0.0, 0.0], intensity: 1.0 };
    let mut bad: Vec<String> = vec![];
    for style in 0..6u8 {
        for bpm in [70.0, 84.0, 100.0, 126.0, 140.0, 160.0, 168.0, 174.0, 180.0] {
            let pace = GenParams::preset("club").build_pace(bpm);
            let bp = BuildParams { style, held_back: true, pace, strobe: 0.8, movement: 0.9, desaturate: 0.0, ..Default::default() };
            let (beats, fps) = (32.0f64, 44.0f64);
            let frames = (beats * 60.0 / bpm * fps) as usize;
            let mut quickest = [f64::INFINITY; 2]; // first and last quarter: from one light's hit to the next light's
            let mut last_any = f64::NEG_INFINITY;
            let mut last_who = usize::MAX;
            // on a rig of ten, the real limiter has nothing to hold back
            for colors in [vec![], vec![RED, BLUE], vec![RED]] {
                let ms = 60_000.0 / bpm;
                let mut c = cue(0.0, beats * ms, RED);
                c.effect = Some(Effect::Build(BuildParams { colors: colors.clone(), ..bp.clone() }));
                let mut s = Show::new(ShowMeta { track_id: "x".into(), bpm, generator: "t".into(), ..Default::default() });
                s.tracks = vec![GroupTrack { group: "all".into(), cues: vec![c] }];
                let mut r = Renderer::new(test_venue(10));
                r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(s)), gen: Some(1) });
                let set = Settings { autoloop: None, flash_limit: 3, ..Default::default() };
                let (mut held, mut lit) = (0, 0);
                for f in 0..frames {
                    let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: f as f64 / fps, rate: 1.0, volume: 1.0, bpm, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
                    r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, 100.0 + f as f64 / fps, &set);
                    held += r.flash.status().limiting as usize;
                    lit += r.looks.iter().any(|l| l.intensity > 0.1) as usize;
                }
                assert!(lit * 10 > frames * 8, "style {style}: dark for most of the build");
                let share = held as f64 / frames as f64;
                // (5: the halves of the stage answer each other, which counts as two flashes a run where runs are quickest)
                if share >= if style == 5 { 0.15 } else { 0.05 } {
                    bad.push(format!("style {style} at {bpm} in {} colours: {:.0} %", colors.len(), share * 100.0));
                }
            }
            let mut was = [0.0f32; 10];
            let mut armed = [true; 10];
            for f in 0..frames {
                let beat = f as f64 / fps * bpm / 60.0;
                let p = (beat / beats) as f32;
                for idx in 0..10 {
                    let x = build_frame(&bp, p, beats - beat, beat, idx, 10, base).intensity;
                    if x < 0.4 * (0.3 + 0.65 * p) {
                        armed[idx] = true;
                    }
                    if armed[idx] && x > was[idx] && x > 0.8 * (0.3 + 0.65 * p) {
                        armed[idx] = false;
                        if idx != last_who && beat - last_any > 0.01 {
                            let q = if p < 0.25 { 0 } else if p > 0.75 { 1 } else { usize::MAX };
                            if q < 2 {
                                quickest[q] = quickest[q].min(beat - last_any);
                            }
                        }
                        (last_any, last_who) = (beat, idx);
                    }
                    was[idx] = x;
                }
            }
            assert!(quickest[1] < 0.5 * quickest[0], "style {style} at {bpm}: runs from {:.2} to {:.2} beats a step", quickest[0], quickest[1]);
        }
    }
    assert!(bad.is_empty(), "the flash limit held builds back: {bad:#?}");
}
