//! Blocks live (LIGHTING_BLOCKS.md 16, 19, 20): the House pad releasing itself at the next drop,
//! Freeze Frame cut / single, and the Slow Accretion set clock gating a show — through the
//! renderer, as the app drives it (DMX to memory only).
use std::sync::Arc;

use perform_lighting::blocks::accretion::{AccretionSettings, Step};
use perform_lighting::blocks::{FreezeMode, Layer};
use perform_lighting::live::*;
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const RED: Color = Color::rgb(255, 0, 0);

/// 120 BPM, beats timebase: verse 0..32, drop 32..64 (beat 32 = 16 s); red everywhere, or a
/// 1-beat pulse when `pulse`.
fn show(pulse: bool) -> Show {
    let mut s = Show::new(ShowMeta { track_id: "t".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.sections = vec![
        Section { start: 0.0, end: 32.0, kind: SectionKind::Verse, label: "Verse 1".into(), energy: 0.5, why: String::new() },
        Section { start: 32.0, end: 64.0, kind: SectionKind::Drop, label: "Drop 1".into(), energy: 1.0, why: String::new() },
    ];
    let mut c = cue(0.0, 64.0, RED);
    if pulse {
        c.effect = Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.0, spread: 0.0 });
    }
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![c] });
    s
}

struct Rig {
    r: Renderer,
    t: f64,
    pos: f64,
}

impl Rig {
    fn new(s: Show) -> Rig {
        let mut r = Renderer::new(test_venue(4));
        let ps = Arc::new(r.prepare(s));
        r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
        Rig { r, t: 100.0, pos: 2.0 }
    }
    fn step(&mut self, dt: f64) {
        self.t += dt;
        self.pos += dt;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: self.pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
        self.r.render(&inp, self.t, &Settings { autoloop: None, ..Default::default() });
    }
    fn cmd(&mut self, c: LiveCmd) {
        let t = self.t;
        self.r.command(c, t);
    }
    fn wedge(&self, i: usize) -> [u8; 4] {
        let u = self.r.universes[0].1;
        let a = 10 * i;
        [u[a], u[a + 1], u[a + 2], u[a + 3]]
    }
    fn status(&self) -> LiveStatus {
        let mut s = LiveStatus::default();
        self.r.live.status_into(&mut s, self.t);
        s
    }
}

#[test]
fn b16_house_pad_lights_the_room_warm_and_releases_at_the_drop() {
    let mut g = Rig::new(show(false));
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    g.cmd(LiveCmd::Press(Override::new("house", OverrideKind::House { kelvin: 3000.0, level: 0.6 })));
    g.step(0.02);
    let w = g.wedge(0);
    assert!((150..=155).contains(&w[0]), "60 % flat: {w:?}");
    assert!(w[1] == 255 && w[2] > 150 && w[3] < 150, "warm white (RGB-only fixture: black-body approximation): {w:?}");
    let st = g.status();
    let h = st.overrides.iter().find(|o| o.kind == "house").expect("house in the status");
    let left = h.beats_left.expect("beats to the drop");
    assert!((left - (32.0 - 2.04 * 2.0) as f32).abs() < 0.5, "{left}");
    // just before the drop: still house
    g.step(15.9 - g.pos);
    assert!((150..=155).contains(&g.wedge(0)[0]));
    // the drop: house is gone at once, the show's red is back
    g.step(0.15);
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "released at the drop");
    assert!(g.r.live.idle(), "and dropped from the live layer");
}

#[test]
fn b16_house_without_a_known_drop_holds_until_released() {
    let mut s = show(false);
    s.sections.clear();
    let mut g = Rig::new(s);
    g.cmd(LiveCmd::Press(Override::new("house", OverrideKind::House { kelvin: 3000.0, level: 0.6 })));
    for _ in 0..50 {
        g.step(0.5);
    }
    assert!((150..=155).contains(&g.wedge(0)[0]), "holds");
    g.cmd(LiveCmd::Release("house".into()));
    g.step(0.02);
    g.step(0.02);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
}

#[test]
fn b20_freeze_frame_live_cut_and_single() {
    let mut g = Rig::new(show(true));
    g.step(0.02);
    g.cmd(LiveCmd::Press(Override::new("ff", OverrideKind::FreezeFrame { mode: FreezeMode::Cut })));
    g.step(0.02);
    assert!((0..4).all(|i| g.wedge(i)[0] == 0), "cut = black");
    g.cmd(LiveCmd::Release("ff".into()));
    g.step(0.02);
    g.cmd(LiveCmd::Press(Override::new("ff2", OverrideKind::FreezeFrame { mode: FreezeMode::Single })));
    // freeze at a pulse peak, then let time run: the centre fixture holds, the rest are black
    g.step(0.5 - (g.pos % 0.5) + 0.01);
    let held = g.wedge(2);
    g.step(0.2);
    g.step(0.13);
    let lit: Vec<usize> = (0..4).filter(|&i| g.wedge(i)[0] > 0).collect();
    assert_eq!(lit, vec![2], "only the centre: {:?}", (0..4).map(|i| g.wedge(i)).collect::<Vec<_>>());
    assert_eq!(g.wedge(2), held, "held where it was");
}

#[test]
fn b19_set_clock_grows_the_vocabulary() {
    let mut g = Rig::new(show(true));
    let settings = AccretionSettings { schedule: vec![Step { layer: Layer::Pulse, at_min: 30.0 }], start_on_play: true };
    g.cmd(LiveCmd::Accretion { armed: true, settings: Some(settings), offset_min: None });
    // wash only: the pulse holds steady
    let mut levels = vec![];
    for _ in 0..20 {
        g.step(0.05);
        levels.push(g.wedge(0)[0]);
    }
    assert!(levels.iter().all(|&l| l == levels[0] && l > 0), "steady while pulse isn't allowed: {levels:?}");
    let st = g.status().accretion;
    assert!(st.armed && !st.waiting && st.layers == vec!["wash"] && st.next.as_deref() == Some("pulse"), "{st:?}");
    // skip ahead 31 minutes: pulses come in
    g.cmd(LiveCmd::Accretion { armed: true, settings: None, offset_min: Some(31.0) });
    let mut levels = vec![];
    for _ in 0..20 {
        g.step(0.05);
        levels.push(g.wedge(0)[0]);
    }
    assert!(levels.iter().max() > levels.iter().min(), "pulsing: {levels:?}");
    assert!(g.status().accretion.layers.contains(&"pulse".to_string()));
    // disarm: everything again, no gating
    g.cmd(LiveCmd::Accretion { armed: false, settings: None, offset_min: None });
    g.step(0.02);
    assert!(!g.status().accretion.armed);
}
