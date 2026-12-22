//! [flash] The photosensitivity limit at the output: measured on the DMX bytes with a counter of its own.
use std::sync::Arc;

use perform_lighting::flash::FlashLimiter;
use perform_lighting::live::{LiveCmd, Override, OverrideKind};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::{pad2, DeckShow};
use perform_lighting::show::{Cue, GroupTrack, ShowMeta, Strobe, Timebase};
use perform_lighting::soundswitch::venues;
use perform_lighting::venue::ChannelKind;
use perform_lighting::{Color, DeckInput, Effect, MixInput, Renderer, Settings, Show, Venue};

const FPS: f64 = 44.0;
const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn rig(pixels: bool) -> Venue {
    let v = venues::import(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap(), "MAIN", "flash").unwrap();
    if pixels { pixel_bars_venue(&v).unwrap() } else { v }
}

/// One fixture's (brightness, red) from the bytes: strongest emitter × dimmer.
fn read(v: &Venue, u: &[(u16, [u8; 512])]) -> Vec<(f32, f32)> {
    v.fixtures
        .iter()
        .map(|f| {
            let bytes = &u.iter().find(|x| x.0 == f.universe).unwrap().1;
            let at = |c: &perform_lighting::venue::Channel| bytes[f.address as usize - 1 + c.offset as usize] as f32 / 255.0;
            let dim = f.channels.iter().find(|c| c.kind == ChannelKind::Intensity).map(at).unwrap_or(1.0);
            let n = f.cells.max(1) as f32;
            let (mut lum, mut red) = (0.0, 0.0);
            for cell in 0..f.cells.max(1) {
                let e = |k: ChannelKind| f.channels.iter().filter(|c| c.kind == k && c.cell == cell).map(at).fold(0.0, f32::max);
                let c = [e(ChannelKind::Red), e(ChannelKind::Green), e(ChannelKind::Blue), e(ChannelKind::White), e(ChannelKind::Amber), e(ChannelKind::Uv)];
                let m = c.iter().copied().fold(0.0, f32::max);
                lum += m * dim / n;
                if c[0] >= 0.8 * (c[0] + c[1] + c[2] + c[3] + c[4]) { red += c[0] * dim / n; }
            }
            (lum, red)
        })
        .collect()
}

/// Times (s) a signal rises by `th` out of a dip as deep.
fn rises(x: &[f32], th: f32) -> Vec<f64> {
    // (lit in the first frame = it was lit before the look began: no rise seen)
    let (mut ext, mut high, mut out) = (x[0], x[0] >= th, vec![]);
    for (k, &v) in x.iter().enumerate() {
        if high {
            if v > ext { ext = v } else if v <= ext - th { (high, ext) = (false, v) }
        } else if v >= ext + th {
            (high, ext) = (true, v);
            out.push(k as f64 / FPS);
        } else {
            ext = ext.min(v)
        }
    }
    out
}
fn worst(t: &[f64]) -> usize {
    t.iter().map(|a| t.iter().filter(|b| **b >= *a && **b < a + 1.0).count()).max().unwrap_or(0)
}

/// The most flashes in any second: of the rig's mean, and of a quarter of its lights (an eighth in red).
fn flashes(frames: &[Vec<(f32, f32)>]) -> usize {
    let n = frames[0].len();
    let mean = |k: usize| frames.iter().map(|f| f.iter().map(|x| [x.0, x.1][k]).sum::<f32>() / n as f32).collect::<Vec<_>>();
    let area = |k: usize, th: f32, share: f32| {
        let mut w: Vec<usize> = (0..n).map(|i| worst(&rises(&frames.iter().map(|f| [f[i].0, f[i].1][k]).collect::<Vec<_>>(), th))).collect();
        w.sort_unstable_by(|a, b| b.cmp(a));
        w[((n as f32 * share).ceil() as usize - 1).min(n - 1)]
    };
    [worst(&rises(&mean(0), 0.11)), worst(&rises(&mean(1), 0.06)), area(0, 0.12, 0.25), area(1, 0.07, 0.125)].into_iter().max().unwrap()
}

struct Rig {
    v: Venue,
    r: Renderer,
    s: Settings,
    bpm: f64,
}

impl Rig {
    fn new(pixels: bool, limit: u8, bpm: f64) -> Rig {
        let v = rig(pixels);
        Rig { r: Renderer::new(v.clone()), v, s: Settings { autoloop: None, flash_limit: limit, ..Default::default() }, bpm }
    }
    fn load(&mut self, deck: usize, cues: Vec<(&str, Cue)>) {
        let mut show = Show::new(ShowMeta { bpm: self.bpm, duration_ms: 60000.0, ..Default::default() });
        show.timebase = Timebase::Beats;
        show.tracks = cues.into_iter().map(|(g, c)| GroupTrack { group: g.into(), cues: vec![c] }).collect();
        self.r.decks[deck] = Some(DeckShow { show: Arc::new(self.r.prepare(show)), gen: None });
    }
    fn frame(&mut self, t: f64) -> Vec<(f32, f32)> {
        let d = |on: bool| DeckInput { loaded: on, load_gen: 1, playing: on, position: t, rate: 1.0, volume: 1.0, bpm: self.bpm, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        let inp = MixInput { decks: pad2([d(self.r.decks[0].is_some()), d(self.r.decks[1].is_some())]), crossfader: 0.5, published_at: t };
        self.r.render(&inp, t, &self.s);
        read(&self.v, &self.r.universes)
    }
    fn run(&mut self, secs: f64) -> Vec<Vec<(f32, f32)>> {
        (0..(secs * FPS) as usize).map(|k| self.frame(k as f64 / FPS)).collect()
    }
}

fn cue(color: Color) -> Cue {
    Cue { start: 0.0, end: 400.0, color, intensity: 1.0, ..Default::default() }
}
fn strobe(color: Color, every: f32) -> Cue {
    Cue { strobe: Some(Strobe { hz: 0.0, every_beats: every, duty: 0.4 }), ..cue(color) }
}
fn mean(f: &[(f32, f32)]) -> f32 {
    f.iter().map(|x| x.0).sum::<f32>() / f.len() as f32
}

#[test]
fn nothing_gets_past_the_limit() {
    for pixels in [false, true] {
        for bpm in [96.0, 128.0, 174.0] {
            for limit in [3u8, 5] {
                let cases: Vec<(&str, Vec<(&str, Cue)>)> = vec![
                    ("white strobe", vec![("all", strobe(Color::WHITE, 0.25))]),
                    ("deep red strobe", vec![("all", strobe(RED, 0.25))]),
                    ("a dim red strobe", vec![("all", Cue { intensity: 0.2, ..strobe(RED, 0.25) })]),
                    ("wedges against bars", vec![("wedges", strobe(BLUE, 0.5)), ("bars", strobe(RED, 0.33))]),
                    ("red to blue and back", vec![("all", Cue { effect: Some(Effect::Alternate { colors: vec![RED, BLUE], every_beats: 0.25 }), ..cue(RED) })]),
                ];
                for (name, cues) in cases {
                    let mut open = Rig::new(pixels, 0, bpm);
                    open.load(0, cues.clone());
                    let before = flashes(&open.run(12.0));
                    let mut r = Rig::new(pixels, limit, bpm);
                    r.load(0, cues);
                    let f = r.run(12.0);
                    let after = flashes(&f);
                    println!("{name} at {bpm} (pixels {pixels}): {before} -> {after}, limit {limit}");
                    assert!(before.min(4) > 3 && after <= limit as usize, "{name} at {bpm}, limit {limit}: {before} -> {after}");
                    assert!(after >= 1 && f[200..].iter().map(|x| mean(x)).fold(0.0, f32::max) > 0.15, "{name}: a pulse, not dark");
                }
            }
        }
    }
}

#[test]
fn decks_pads_and_a_control_surface_add_up() {
    let mut r = Rig::new(true, 3, 128.0);
    r.load(0, vec![("wedges", strobe(RED, 1.0))]);
    r.load(1, vec![("bars", strobe(BLUE, 0.75))]);
    let mut f = r.run(4.0);
    // a live strobe over both, and a flash pad hammered nine times a second
    let ov = |id: &str, kind| Override { id: id.into(), kind, latched: true, ..serde_json::from_str(&format!(r#"{{"id":"{id}","kind":{{"type":"blackout"}}}}"#)).unwrap() };
    r.r.command(LiveCmd::Press(ov("s", serde_json::from_str::<OverrideKind>(r#"{"type":"strobe","hz":12.0}"#).unwrap())), 4.0);
    for k in 0..(6.0 * FPS) as usize {
        let t = 4.0 + k as f64 / FPS;
        if k % 5 == 0 {
            r.r.command(LiveCmd::Press(ov("f", serde_json::from_str::<OverrideKind>(r#"{"type":"flash"}"#).unwrap())), t);
        }
        f.push(r.frame(t));
    }
    assert!(flashes(&f) <= 3, "{}", flashes(&f));
}

#[test]
fn a_limited_strobe_is_a_pulse_on_the_beat() {
    let mut r = Rig::new(false, 3, 120.0);
    r.load(0, vec![("all", strobe(RED, 0.25))]);
    let f = r.run(16.0);
    let m: Vec<f32> = f.iter().map(|x| mean(x)).collect();
    let hits: Vec<f64> = rises(&m, 0.2).into_iter().filter(|t| *t > 3.0).collect();
    assert!((25..=27).contains(&hits.len()), "every beat of 13 s at 120: {}", hits.len());
    assert!(hits.iter().all(|t| ((t * 2.0).fract() < 0.06) || (t * 2.0).fract() > 0.99), "on the beat: {hits:?}");
    // … in its color, falling softly to a third
    assert!(f[200..].iter().flatten().all(|x| (x.0 - x.1).abs() < 0.01), "red stays red");
    assert!(m[200..].iter().all(|x| *x > 0.2), "never cut to black");
}

#[test]
fn a_drop_after_a_strobing_build_still_hits_on_its_beat() {
    for pixels in [false, true] {
        let mut r = Rig::new(pixels, 3, 128.0);
        let build = Cue { end: 31.0, intensity: 0.5, ..strobe(Color::WHITE, 0.25) };
        let hit = Cue { start: 32.0, end: 34.0, intensity_to: Some(0.3), ..cue(RED) };
        r.load(0, vec![("all", build), ("all", hit)]);
        let f = r.run(18.0);
        let at = |b: f64| mean(&f[(b * 60.0 / 128.0 * FPS) as usize]);
        assert!(at(32.15) > 0.75, "the hit: {}", at(32.15));
        assert!(at(31.9) < 0.1, "the dark beat before it: {}", at(31.9));
        assert!(flashes(&f) <= 3);
    }
}

#[test]
fn what_is_under_the_limit_goes_out_untouched_and_a_blackout_is_instant() {
    let cues = || vec![("wedges", strobe(RED, 1.0)), ("bars", Cue { intensity_to: Some(0.1), end: 40.0, ..cue(BLUE) })];
    let (mut a, mut b) = (Rig::new(true, 0, 128.0), Rig::new(true, 3, 128.0));
    a.load(0, cues());
    b.load(0, cues());
    for k in 0..600 {
        let t = k as f64 / FPS;
        a.frame(t);
        b.frame(t);
        assert_eq!(a.r.universes, b.r.universes, "frame {k}");
    }
    let mut r = Rig::new(true, 3, 128.0);
    r.load(0, vec![("all", strobe(Color::WHITE, 0.25))]);
    r.run(5.02);
    r.s.blackout = true;
    assert!(mean(&r.frame(5.05)) == 0.0);
}

#[test]
fn the_pulse_keeps_to_the_beat_at_any_tempo() {
    for (bpm, limit, want) in [(128.0, 3, 1.0), (174.0, 3, 2.0), (128.0, 5, 0.5), (174.0, 5, 1.0), (80.0, 3, 0.5), (f64::NAN, 3, 1.0)] {
        assert_eq!(FlashLimiter::step_beats(bpm, limit), want, "{bpm} {limit}");
    }
}

#[test]
fn a_held_platter_keeps_the_pulse_and_a_clock_set_back_forgets() {
    let mut r = Rig::new(false, 3, 120.0);
    r.load(0, vec![("all", cue(RED))]);
    r.frame(0.0);
    r.r.command(LiveCmd::Press(Override::new("s", serde_json::from_str::<OverrideKind>(r#"{"type":"strobe","hz":10.0}"#).unwrap())), 0.0);
    // the deck stands still (position 0) while time runs
    let held = |r: &mut Rig, t: f64| {
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: 0.0, rate: 0.0, volume: 1.0, bpm: 120.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: t }, t, &r.s);
        read(&r.v, &r.r.universes)
    };
    for start in [10.0, 0.0] {
        let f: Vec<_> = (0..(8.0 * FPS) as usize).map(|k| held(&mut r, start + k as f64 / FPS)).collect();
        assert!((1..=3).contains(&flashes(&f)), "{}", flashes(&f));
        assert!(f[88..].iter().map(|x| mean(x)).fold(0.0, f32::max) > 0.8, "it still pulses");
    }
}
