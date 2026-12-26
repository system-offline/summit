//! What must not happen to the lights in the middle of a set: house lights and builds that react to the deck instead
//! of the music, pads that switch off instead of over, a rig edit that shows, lamps left burning on a universe the new
//! rig doesn't use. Through the renderer and the lighting system (DMX to memory only).
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perform_lighting::build::{build_frame, place, BuildParams, BuildRelease};
use perform_lighting::colorsets::{self, live::Active};
use perform_lighting::control::{control_one_default_map, RecordSink, Shared, Surface};
use perform_lighting::live::*;
use perform_lighting::output::DmxOutput;
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Renderer, Settings, Venue, DECKS};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 255, 0);

/// 120 BPM in beats: verse 0..32, drop 32..64, one colour everywhere.
fn show(id: &str, c: Color) -> Show {
    let mut s = Show::new(ShowMeta { track_id: id.into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    let sec = |start, end, kind| Section { start, end, kind, label: String::new(), energy: 0.5, why: String::new() };
    s.sections = vec![sec(0.0, 32.0, SectionKind::Verse), sec(32.0, 64.0, SectionKind::Drop)];
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 1000.0, c)] });
    s
}

struct Rig {
    r: Renderer,
    t: f64,
    d: [DeckInput; DECKS],
}

impl Rig {
    /// Deck A plays the red show from beat 4, deck B has the green one.
    fn new() -> Rig {
        let mut r = Renderer::new(test_venue(4));
        for (i, s) in [show("a", RED), show("b", GREEN)].into_iter().enumerate() {
            r.decks[i] = Some(DeckShow { show: Arc::new(r.prepare(s)), gen: Some(1) });
        }
        let mut d = [DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; DECKS];
        for x in &mut d[..2] {
            *x = DeckInput { loaded: true, load_gen: 1, playing: false, position: 2.0, rate: 1.0, volume: 1.0, bpm: 120.0, ..*x };
        }
        d[0].playing = true;
        d[1].volume = 0.0;
        Rig { r, t: 100.0, d }
    }
    fn run(&mut self, secs: f64) {
        for _ in 0..(secs * 50.0).round() as i32 {
            self.t += 0.02;
            for d in &mut self.d {
                if d.playing {
                    d.position += 0.02;
                }
            }
            self.r.render(&MixInput { decks: self.d, crossfader: 0.5, published_at: 0.0 }, self.t, &Settings { autoloop: None, flash_limit: 0, ..Default::default() });
        }
    }
    fn cmd(&mut self, c: LiveCmd) {
        let t = self.t;
        self.r.command(c, t);
    }
    fn on(&self, id: &str) -> Option<OverrideStatus> {
        let mut s = LiveStatus::default();
        self.r.live.status_into(&mut s, self.t);
        s.overrides.into_iter().find(|o| o.id == id)
    }
    fn wedge(&self, i: usize) -> [u8; 4] {
        std::array::from_fn(|k| self.r.universes[0].1[10 * i + k])
    }
}

fn build(bars: u32, until_drop: bool) -> LiveCmd {
    LiveCmd::Press(Override::new("b", OverrideKind::Build { bars, until_drop, manual: false, params: BuildParams { release: BuildRelease::Hit, ..Default::default() } }))
}

/// D44
#[test]
fn house_lights_stay_on_when_the_music_stops() {
    let mut g = Rig::new();
    g.run(0.1);
    g.cmd(LiveCmd::Press(Override::new("house", OverrideKind::House { kelvin: 3000.0, level: 0.6 })));
    g.run(1.0);
    assert!(g.on("house").unwrap().beats_left.is_some(), "a drop is coming");
    g.d[0].playing = false;
    g.run(3.0);
    assert!(g.on("house").is_some(), "stopping the music is no drop");
    assert!(g.wedge(0)[0] > 140, "{:?}", g.wedge(0));
    // the other deck still runs, silent: also no drop
    g.d[1].playing = true;
    g.run(2.0);
    assert!(g.on("house").is_some());
    g.d[1].playing = false;
    // it goes on, and the drop (beat 32) releases them as ever
    g.d[0].playing = true;
    g.run(16.0 - g.d[0].position + 0.1);
    assert!(g.on("house").is_none(), "released at the drop");
}

/// D45
#[test]
fn a_build_goes_on_through_a_mix_a_loop_and_a_jump() {
    let mut g = Rig::new();
    g.run(0.1);
    g.cmd(build(4, false)); // 16 beats = 8 s, to beat 20
    g.run(2.0);
    g.d[0].position += 32.0; // a jump far ahead
    g.run(1.0);
    assert!(g.on("b").is_some() && g.on("build-hit").is_none(), "no early hit on a jump");
    g.d[0].position -= 30.0; // and back before where it started
    g.run(1.0);
    let p = g.on("b").unwrap().progress.unwrap();
    assert!((p - 0.5).abs() < 0.03, "half way after 4 of 8 s, not restarted: {p}");
    // the other deck takes over, at another beat
    g.d[1].position = 25.0;
    g.d[1].playing = true;
    g.d[1].volume = 1.0;
    g.d[0].volume = 0.0;
    g.run(3.5);
    let b = g.on("b").expect("still building");
    assert!(b.progress.unwrap() > 0.9 && g.on("build-hit").is_none(), "{b:?}");
    g.run(0.7);
    assert!(g.on("b").is_none() && g.on("build-hit").is_some(), "the hit where it was due");
}

/// D45: a loop before the drop moves the end of a build into it
#[test]
fn a_build_into_the_drop_waits_while_the_deck_loops() {
    let mut g = Rig::new();
    g.d[0].position = 12.0; // 4 s before the drop
    g.run(0.1);
    g.cmd(build(0, true));
    for _ in 0..5 {
        g.run(1.0);
        g.d[0].position -= 1.0;
    }
    assert!(g.on("b").is_some() && g.on("build-hit").is_none(), "5 s of loop: the drop is still ahead");
    g.run(16.0 - g.d[0].position + 0.05);
    assert!(g.on("build-hit").is_some(), "on the drop");
}

/// D46
#[test]
fn releasing_everything_ends_a_build_without_its_hit() {
    let mut g = Rig::new();
    g.run(0.1);
    g.cmd(build(4, false));
    g.run(1.0);
    g.cmd(LiveCmd::ReleaseAll { fade_ms: None });
    g.run(0.1);
    assert!(g.on("b").is_none() && g.on("build-hit").is_none());
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "the show is back");
}

/// D47
#[test]
fn a_second_colour_pad_changes_the_colour() {
    let mut g = Rig::new();
    let sh = Arc::new(Mutex::new(Shared { map: control_one_default_map(), ..Default::default() }));
    let rec = RecordSink::default();
    let mut s = Surface::new(sh, Box::new(rec.clone()));
    let mut st = Settings::default();
    let mut press = |g: &mut Rig, note: u8| {
        let mut out = vec![];
        perform_lighting::system::SurfaceHandler::handle(&mut s, &[0x90, note, 0x7F], &mut st, &mut |c| out.push(c), &Default::default());
        out.into_iter().for_each(|c| g.cmd(c));
        g.run(0.4);
        let mut status = perform_lighting::Status::default();
        g.r.live.status_into(&mut status.live, g.t);
        rec.0.lock().unwrap().clear();
        perform_lighting::system::SurfaceHandler::feedback(&mut s, &status);
        rec.0.lock().unwrap().clone()
    };
    press(&mut g, 0x27); // green
    assert_eq!(g.wedge(0), [255, 0, 255, 0]);
    let leds = press(&mut g, 0x29); // blue
    assert_eq!(g.wedge(0), [255, 0, 0, 255], "changed, not switched off");
    assert!(leds.contains(&vec![0x90, 0x29, 0x03]) && leds.contains(&vec![0x90, 0x27, 0x04]), "only the blue pad is bright: {leds:?}");
    press(&mut g, 0x29);
    assert_eq!(g.wedge(0), [255, 255, 0, 0], "the same pad again: off");
}

/// D172
#[test]
fn pausing_the_song_the_room_hears_keeps_its_light() {
    let mut g = Rig::new();
    g.d[1].playing = true; // silent
    g.run(1.0);
    assert_eq!(g.wedge(0), [255, 255, 0, 0]);
    g.d[0].playing = false;
    for _ in 0..40 {
        g.run(0.1);
        assert_eq!(g.wedge(0), [255, 255, 0, 0], "stays on the paused song");
    }
    // the silent one comes up: its show takes over
    g.d[1].volume = 1.0;
    g.run(4.0);
    assert_eq!(g.wedge(0), [255, 0, 255, 0]);
    // a fader cut on it must not flash up the deck that waits
    g.d[1].volume = 0.0;
    g.run(0.1);
    assert_eq!(g.wedge(0)[1], 0, "no red from the paused deck");
}

/// D50, L51
#[test]
fn a_rig_edit_keeps_the_theme_and_a_theme_taken_back_never_arrives() {
    let set = colorsets::example();
    let active = |i: usize| Some(Arc::new(Active::new(set.clone(), set.themes[i].clone())));
    let mut g = Rig::new();
    g.r.theme.inline = true;
    g.r.theme.target = active(0);
    g.run(6.0);
    let before = g.wedge(0);
    assert_ne!(before, [255, 255, 0, 0], "in the theme");
    g.r.theme.inline = false; // as in the app: the new variant comes from a worker
    let mut v = test_venue(4);
    v.fixtures[3].address = 101;
    g.r.set_venue(v);
    g.run(0.02);
    assert_eq!(g.wedge(0), before, "no flash of the song's own colors");
    for _ in 0..60 {
        g.run(0.1);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(g.wedge(0), before);
    }
    // chosen, and taken back before it was ready
    g.r.theme.target = active(2);
    g.run(0.02);
    g.r.theme.target = active(0);
    g.run(0.02);
    std::thread::sleep(Duration::from_millis(300));
    g.run(6.0);
    assert_eq!(g.wedge(0), before);
}

/// D145
#[test]
fn a_held_back_build_lights_a_rig_that_only_has_sides() {
    let mut v = test_venue(6);
    let at = |v: &mut Venue, xs: [f32; 6]| {
        for (f, x) in v.fixtures.iter_mut().zip(xs) {
            f.position = Some([x, 0.0, 0.0]);
        }
    };
    let bp = BuildParams { held_back: true, movement: 0.0, strobe: 0.0, ..Default::default() };
    let light = |v: &Venue| -> Vec<f32> {
        let caps = perform_lighting::blocks::Caps::of_rig(v);
        (0..6)
            .map(|i| {
                let (j, n) = place(&bp, caps[i].stage, i, 6);
                (0..32).map(|b| build_frame(&bp, 0.5, 20.0, b as f64 * 0.125, j, n, Look { color: RED.to_f(), intensity: 1.0 }).intensity).fold(0.0, f32::max)
            })
            .collect()
    };
    at(&mut v, [-3.0, -3.0, -3.0, 3.0, 3.0, 3.0]);
    assert!(light(&v).iter().filter(|x| **x > 0.1).count() >= 4, "{:?}", light(&v));
    // with lights inside, the outer ones still wait for the drop
    at(&mut v, [-3.0, -1.0, -0.3, 0.3, 1.0, 3.0]);
    let l = light(&v);
    assert!(l[0] == 0.0 && l[5] == 0.0 && l[1..5].iter().any(|x| *x > 0.1), "{l:?}");
}

struct Idle(Instant);
impl DeckSource for Idle {
    fn read(&mut self) -> MixInput {
        MixInput { decks: [DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; DECKS], crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

/// What a DMX box holds: the last bytes it got per universe, and what the final blackout named.
#[derive(Clone, Default)]
struct Bx(Arc<Mutex<(std::collections::BTreeMap<u16, [u8; 512]>, Vec<u16>)>>);
impl DmxOutput for Bx {
    fn name(&self) -> String {
        "box".into()
    }
    fn send(&mut self, u: &[(u16, [u8; 512])]) -> Result<(), String> {
        self.0.lock().unwrap().0.extend(u.iter().copied());
        Ok(())
    }
    fn blackout(&mut self, u: &[u16]) {
        self.0.lock().unwrap().1 = u.to_vec();
    }
}

/// D51, D137
#[test]
fn a_universe_the_new_rig_does_not_use_goes_dark() {
    let mut two = test_venue(2);
    two.fixtures[1].universe = 1;
    let sys = LightingSystem::start(two.clone(), Box::new(Idle(Instant::now())), Settings { autoloop: None, ..Default::default() }).unwrap();
    let bx = Bx::default();
    sys.set_output_boxed(Some(Box::new(bx.clone())));
    let mut white = Override::new("w", OverrideKind::Intensity { level: 1.0, color: Some(Color::WHITE) });
    white.latched = true;
    sys.send(LiveCmd::Press(white));
    sys.wait_frames(4, Duration::from_secs(2));
    let lit = |u: u16| bx.0.lock().unwrap().0[&u].iter().any(|b| *b != 0);
    assert!(lit(0) && lit(1));
    sys.set_venue(test_venue(2)); // everything on universe 0
    sys.wait_frames(4, Duration::from_secs(2));
    assert!(lit(0) && !lit(1), "the lamps on universe 1 went out");
    let mut none = test_venue(0);
    none.name = "New".into();
    sys.set_venue(none);
    sys.wait_frames(4, Duration::from_secs(2));
    assert!(!lit(0) && !lit(1), "an empty rig leaves nothing burning");
    sys.set_venue(two);
    sys.wait_frames(4, Duration::from_secs(2));
    assert!(lit(0) && lit(1), "and they come back with their rig");
    sys.set_venue(test_venue(2));
    sys.wait_frames(4, Duration::from_secs(2));
    drop(sys);
    let mut ids = bx.0.lock().unwrap().1.clone();
    ids.sort();
    assert_eq!(ids, [0, 1], "the last blackout covers both");
}

/// L18: a surface that goes away lets go of what is held on it (not of what was switched on)
#[test]
fn unplugging_the_surface_releases_what_is_held() {
    let sys = LightingSystem::start(test_venue(2), Box::new(Idle(Instant::now())), Settings { autoloop: None, ..Default::default() }).unwrap();
    let sh = Arc::new(Mutex::new(Shared { map: control_one_default_map(), ..Default::default() }));
    sys.set_surface(Some(Box::new(Surface::new(sh, Box::new(RecordSink::default())))));
    sys.wait_frames(2, Duration::from_secs(2));
    sys.midi_in(&[0x90, 0x39, 0x7F]); // strobe, held
    sys.midi_in(&[0x90, 0x24, 0x7F]); // red, latched
    sys.wait_frames(4, Duration::from_secs(2));
    let ids = || sys.status().live.overrides.iter().filter(|o| !o.releasing).map(|o| o.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids().len(), 2);
    sys.set_surface(None);
    sys.wait_frames(4, Duration::from_secs(2));
    assert_eq!(ids(), ["surface-colour"]);
}

/// L56: a file with no beats gets no show (an empty one plays dark), and an empty one from before counts as none
#[test]
fn a_track_without_beats_gets_no_empty_show() {
    let dir = std::env::temp_dir().join(format!("perform_light_silent_{}", std::process::id()));
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("silent.wav");
    let n = 4410u32; // 50 ms, stereo, 16 bit
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    for x in [1u16, 2] {
        b.extend(x.to_le_bytes());
    }
    b.extend(44100u32.to_le_bytes());
    b.extend((44100u32 * 4).to_le_bytes());
    for x in [4u16, 16] {
        b.extend(x.to_le_bytes());
    }
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    b.extend(vec![0u8; n as usize * 2]);
    std::fs::write(&wav, b).unwrap();
    let mut jobs = perform_lighting::jobs::Jobs::new();
    let req = perform_lighting::analysis::AnalysisRequest { track_id: "silent".into(), path: wav.display().to_string(), bpm: 0.0, beat_offset_ms: 0.0, duration_ms: 50.0 };
    let id = jobs.start(req, "club".into());
    let t0 = Instant::now();
    while !jobs.state(id).unwrap().done {
        assert!(t0.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(jobs.state(id).unwrap().error.is_some_and(|e| e.contains("no beats")), "the job says so");
    assert!(!Show::path_for("silent").exists());
    let empty = Show::new(ShowMeta { track_id: "silent".into(), ..Default::default() });
    assert!(empty.is_blank() && !show("a", RED).is_blank());
    let _ = std::fs::remove_dir_all(&dir);
}
