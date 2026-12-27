//! P29: a sound driver that doesn't answer while a device is opened (fake devices, no hardware). The engine starts and
//! stops all the same, the decks go on, the state says what is waited for, and what opens too late never plays.
use std::sync::Arc;
use std::time::{Duration, Instant};

use perform_engine::output_fake::{FakeDevice, FakeEvent, FakeOpen, FakeRig};
use perform_engine::state::OutputState as OutputInfo;
use perform_engine::{Command, Engine, OutputConfig, OutputLayout, OutputPick, Track};

const MAC: &str = "BuiltInSpeakerDevice";
const FLX: &str = "AppleUSBAudioEngine:Pioneer:DDJ-FLX10:1";
const IFACE: &str = "iface-1";

fn rig() -> Arc<FakeRig> {
    FakeRig::new(vec![FakeDevice::new(MAC, "MacBook Pro Speakers", 2), FakeDevice::new(FLX, "DDJ-FLX10", 4), FakeDevice::new(IFACE, "Interface", 2)])
}
fn pick(uid: &str) -> OutputPick {
    OutputPick { device: Some(uid.into()), layout: OutputLayout::Stereo }
}
fn engine(rig: &Arc<FakeRig>) -> Engine {
    let t0 = Instant::now();
    let e = Engine::new(OutputConfig { device: perform_engine::engine::OutputDevice::Fake(rig.clone()), sample_rate: None, buffer_frames: Some(256), midi_autoconnect: false }).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(2), "the start took {:?}", t0.elapsed());
    e
}
fn play(e: &Engine) {
    let tone: Vec<f32> = (0..48000 * 2 * 60).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.3).collect();
    e.load_track(0, Track::from_samples(tone, 48000, Some(120.0)), "tone").unwrap();
    e.command(Command::Play { deck: 0 }).unwrap();
    let t0 = Instant::now();
    while e.state().decks[0].position < 0.05 {
        assert!(t0.elapsed() < Duration::from_secs(3), "the deck runs");
        nap(5);
    }
}
fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
#[track_caller]
fn wait(e: &Engine, what: &str, secs: u64, f: impl Fn(&OutputInfo) -> bool) {
    let t0 = Instant::now();
    loop {
        let o = e.state().output;
        if f(&o) {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out: {what}: {o:?}");
        nap(5);
    }
}
fn on(uid: &'static str) -> impl Fn(&OutputInfo) -> bool {
    move |o| o.uid.as_deref() == Some(uid) && o.error.is_none()
}
fn waits(name: &'static str) -> impl Fn(&OutputInfo) -> bool {
    move |o| o.device.is_none() && o.error.as_deref().is_some_and(|e| e.contains(name) && e.contains("taking long to open"))
}
fn sounds(rig: &FakeRig, uid: &str) -> bool {
    rig.take_peak(uid);
    nap(100);
    rig.take_peak(uid) > 0.01
}
fn opened(rig: &FakeRig, uid: &str) -> usize {
    rig.log().iter().filter(|x| **x == FakeEvent::Open(uid.into())).count()
}

#[test]
fn a_device_that_stalls_holds_up_neither_the_start_nor_the_decks() {
    let r = rig();
    r.set_open(MAC, FakeOpen::Stalls);
    let e = engine(&r);
    wait(&e, "it says what it waits for", 1, waits("MacBook Pro Speakers"));
    play(&e); // (silently)
    // It answers after all, and nothing newer is wanted: that is the output.
    r.set_open(MAC, FakeOpen::Works);
    wait(&e, "open", 2, on(MAC));
    assert!(sounds(&r, MAC));
    assert_eq!(opened(&r, MAC), 1);
}

#[test]
fn a_newer_choice_wins_and_the_late_device_never_plays() {
    let r = rig();
    r.set_open(MAC, FakeOpen::Stalls);
    let e = engine(&r);
    play(&e);
    let t0 = Instant::now();
    e.set_output_pick(pick(IFACE));
    wait(&e, "the newer choice", 2, on(IFACE));
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
    r.set_open(MAC, FakeOpen::Works);
    nap(300);
    assert!(sounds(&r, IFACE) && !sounds(&r, MAC));
    assert_eq!((opened(&r, MAC), opened(&r, IFACE)), (0, 1), "{:?}", r.log());
    // The Mac's own default changed while that one stalls: the same.
    r.set_open(MAC, FakeOpen::Stalls);
    e.set_output_pick(OutputPick::default());
    wait(&e, "waits", 2, waits("MacBook"));
    r.set_default(Some(FLX));
    wait(&e, "the new default", 3, on(FLX));
}

#[test]
fn another_output_stands_in_for_a_picked_one_that_stalls_while_reopening() {
    let r = rig();
    let e = engine(&r);
    e.set_output_pick(pick(FLX));
    wait(&e, "on the controller", 3, on(FLX));
    play(&e);
    // Its driver goes away under it, and hangs at the next open.
    r.set_open(FLX, FakeOpen::Stalls);
    e.output_test_event(perform_engine::OutputTestEvent::StreamError);
    wait(&e, "waits", 2, waits("DDJ-FLX10"));
    wait(&e, "stands in", 5, |o| on(MAC)(o) && o.fallback.as_deref().is_some_and(|f| f.contains("won't open")));
    assert!(sounds(&r, MAC));
    // Now the open that hung comes back: it may only be moved to in the regular way, one output at a time.
    r.set_open(FLX, FakeOpen::Works);
    wait(&e, "back on it", 8, on(FLX));
    assert!(sounds(&r, FLX) && !sounds(&r, MAC));
    let (mut open, mut most) = (0i32, 0);
    for x in r.log() {
        match x {
            FakeEvent::Open(_) => open += 1,
            FakeEvent::Close(_) => open -= 1,
            _ => {}
        }
        most = most.max(open);
    }
    assert_eq!(most, 1, "{:?}", r.log());
}

#[test]
fn moving_to_a_device_that_stalls_leaves_the_music_alone_and_says_so() {
    let r = rig();
    let e = engine(&r);
    play(&e);
    r.set_open(FLX, FakeOpen::Stalls);
    e.set_output_pick(pick(FLX));
    wait(&e, "says so", 5, |o| o.fallback.as_deref().is_some_and(|f| f.contains("DDJ-FLX10 won't open")));
    assert!(sounds(&r, MAC));
    e.set_output_pick(pick(IFACE)); // something else then
    wait(&e, "the newer choice", 3, on(IFACE));
    r.set_open(FLX, FakeOpen::Works);
    nap(300);
    assert_eq!(opened(&r, FLX), 0);
    assert!(sounds(&r, IFACE) && !sounds(&r, MAC));
}

/// The whole sound system hangs, from the first question on: start, use, stop, start again. Nothing plays afterwards.
#[test]
fn a_hung_sound_system_holds_up_nobody() {
    let r = rig();
    r.set_hung(true);
    let e = engine(&r);
    play(&e);
    let t0 = Instant::now();
    drop(e);
    assert!(t0.elapsed() < Duration::from_secs(2), "letting go took {:?}", t0.elapsed());
    let e = engine(&r);
    r.set_hung(false);
    wait(&e, "the second engine's output", 3, on(MAC));
    nap(200);
    assert_eq!(opened(&r, MAC), 1, "the first engine's never: {:?}", r.log());
}
