//! The lights' deck source with Pro DJ Link chosen: Summit's own decks while no listener runs, a match that ends with
//! its track, shows made later (no sockets, no lighting system).
#![cfg(feature = "lighting")]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use perform_ffi::lighting_link::{Follow, FollowSource, SOURCE_PRODJLINK};
use perform_lighting::show::{Color, Cue, GroupTrack, Show, ShowMeta};
use perform_lighting::{DeckInput, DeckSource, MixInput, DECKS};
use perform_prodjlink::packet::{synth, PORT_BEAT};
use perform_prodjlink::{DeckAssign, Shared};

static ONE: Mutex<()> = Mutex::new(());

fn scratch() -> MutexGuard<'static, ()> {
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("perform_light_link_{}", std::process::id()));
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    g
}

fn save(id: &str) {
    let mut s = Show::new(ShowMeta { track_id: id.into(), bpm: 124.0, generator: "test".into(), ..Default::default() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![Cue { start: 0.0, end: 1000.0, color: Color::WHITE, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }] });
    s.save().unwrap();
}

/// Summit's decks: a track (load 7) on deck A.
struct Decks(Instant);
impl DeckSource for Decks {
    fn read(&mut self) -> MixInput {
        let mut decks = [DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; DECKS];
        decks[0] = DeckInput { loaded: true, load_gen: 7, playing: true, volume: 1.0, rate: 1.0, bpm: 120.0, ..decks[0] };
        MixInput { decks, crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

/// Frames until `f`; the show each deck ended up with.
fn frames(src: &mut FollowSource<Decks>, on: &mut [Option<String>; DECKS], what: &str, f: impl Fn(&MixInput, &[Option<String>; DECKS]) -> bool) {
    let t0 = Instant::now();
    loop {
        let m = src.read();
        while let Some((i, show, _)) = src.take_show() {
            on[i] = show.map(|s| s.meta.track_id);
        }
        if f(&m, on) {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(4), "{what}: {on:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// D171
#[test]
fn without_a_listener_the_lights_follow_summits_decks() {
    let _g = scratch();
    save("mine");
    let f = Follow::default();
    f.mode.store(SOURCE_PRODJLINK, Ordering::Relaxed);
    f.engine_loads.lock().unwrap()[0] = Some(("mine".into(), 7));
    let sh = Arc::new(Shared::new());
    sh.link.lock().unwrap().ingest(PORT_BEAT, &synth::abs_position(1, 300, 1000, 0.0, 124.0), 0.0).unwrap();
    // no listener (none runs in this test): the engine's decks, and the status says so
    let mut on: [Option<String>; DECKS] = Default::default();
    let mut src = FollowSource::new(Decks(Instant::now()), &f);
    frames(&mut src, &mut on, "engine", |m, _| m.decks[0].load_gen == 7 && m.decks[0].playing);
    let st = f.status_json();
    assert_eq!((st["source"].as_str(), st["following"].as_str(), st["link_running"].as_bool()), (Some("prodjlink"), Some("engine"), Some(false)));
    // with one: the players; it stops: Summit's decks again, with the show of the track still on deck A
    let mut src = FollowSource::new(Decks(Instant::now()), &f).with_link(sh.clone());
    frames(&mut src, &mut on, "link", |m, on| m.decks[0].load_gen != 7 && on[0].is_none());
    assert_eq!(f.status_json()["following"], "prodjlink");
    sh.stop.store(true, Ordering::Relaxed);
    frames(&mut src, &mut on, "back", |m, on| m.decks[0].load_gen == 7 && on[0].as_deref() == Some("mine"));
    assert_eq!(f.status_json()["following"], "engine");
}

/// D155, D173
#[test]
fn a_match_ends_with_its_track_and_a_new_show_is_picked_up() {
    let _g = scratch();
    let f = Follow::default();
    f.mode.store(SOURCE_PRODJLINK, Ordering::Relaxed);
    let sh = Arc::new(Shared::new());
    let play = |len: u32| {
        let now = sh.now();
        sh.link.lock().unwrap().ingest(PORT_BEAT, &synth::abs_position(1, len, 1000, 0.0, 124.0), now).unwrap();
    };
    play(300);
    let gen = sh.link.lock().unwrap().players[&1].track_gen;
    sh.decks.lock().unwrap()[0] = DeckAssign { track_id: Some("song".into()), matched: Some((1, gen)), ..Default::default() };
    let mut on: [Option<String>; DECKS] = Default::default();
    let mut src = FollowSource::new(Decks(Instant::now()), &f).with_link(sh.clone());
    let why = || f.status_json()["decks"][0]["why"].as_str().unwrap_or("").to_string();
    frames(&mut src, &mut on, "no show yet", |_, _| why() == "no show for this track");
    save("song"); // made after the match
    frames(&mut src, &mut on, "the new show", |_, on| on[0].as_deref() == Some("song"));
    assert_eq!(why(), "show");
    // the next song on that player
    play(215);
    frames(&mut src, &mut on, "the next song", |_, on| on[0].is_none() && why() == "no match");
}
