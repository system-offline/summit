//! [sw-bugs] The real output thread against fake devices (`FakeRig`): plug, unplug, rate change, default change, a
//! failed enumeration, and a picked device that is listed but won't open. No hardware is opened.
use std::sync::Arc;
use std::time::{Duration, Instant};

use perform_engine::state::OutputState as OutputInfo;
use perform_engine::output_fake::{FakeDevice, FakeEvent, FakeOpen, FakeRig};
use perform_engine::{Command, Engine, OutputConfig, OutputLayout, OutputPick, OutputTestEvent, Track};

const MAC: &str = "BuiltInSpeakerDevice";
const FLX: &str = "AppleUSBAudioEngine:Pioneer:DDJ-FLX10:1";
const IFACE: &str = "iface-1";

fn mac() -> FakeDevice {
    FakeDevice::new(MAC, "MacBook Pro Speakers", 2)
}
fn flx() -> FakeDevice {
    FakeDevice::new(FLX, "DDJ-FLX10", 4)
}
fn flx_pick() -> OutputPick {
    OutputPick { device: Some(FLX.into()), layout: OutputLayout::Split { master: 0, phones: 2 } }
}
fn open(uid: &str) -> FakeEvent {
    FakeEvent::Open(uid.into())
}
fn close(uid: &str) -> FakeEvent {
    FakeEvent::Close(uid.into())
}

fn engine(rig: &Arc<FakeRig>) -> Engine {
    let c = OutputConfig { device: perform_engine::engine::OutputDevice::Fake(rig.clone()), sample_rate: None, buffer_frames: Some(256), midi_autoconnect: false };
    Engine::new(c).unwrap()
}
/// A long tone playing on deck A.
fn play(e: &Engine) {
    let tone: Vec<f32> = (0..48000 * 2 * 60).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.3).collect();
    e.load_track(0, Track::from_samples(tone, 48000, Some(120.0)), "tone").unwrap();
    e.command(Command::Play { deck: 0 }).unwrap();
    let t0 = Instant::now();
    while e.state().decks[0].position < 0.05 {
        assert!(t0.elapsed() < Duration::from_secs(3), "the deck plays");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn wait(e: &Engine, what: &str, secs: u64, f: impl Fn(&OutputInfo) -> bool) -> OutputInfo {
    let t0 = Instant::now();
    loop {
        let o = e.state().output;
        if f(&o) {
            return o;
        }
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out: {what}: {o:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn on(uid: &'static str) -> impl Fn(&OutputInfo) -> bool {
    move |o| o.uid.as_deref() == Some(uid)
}
fn sounds(rig: &FakeRig, uid: &str) -> bool {
    rig.take_peak(uid);
    std::thread::sleep(Duration::from_millis(100));
    rig.take_peak(uid) > 0.01
}
fn probes(rig: &FakeRig, uid: &str) -> usize {
    rig.log().iter().filter(|x| matches!(x, FakeEvent::Probe(u, _) if u == uid)).count()
}

/// Picking a device that won't open never touches the music: it plays on, says so with both names, and moves only
/// once the device opens.
#[test]
fn picking_a_device_that_wont_open_leaves_the_music_alone() {
    let rig = FakeRig::new(vec![mac(), flx()]);
    rig.set_open(FLX, FakeOpen::Refuses);
    let e = engine(&rig);
    wait(&e, "on the Mac", 3, on(MAC));
    play(&e);
    rig.clear_log();
    e.set_output_pick(flx_pick());
    let o = wait(&e, "says it won't open", 5, |o| o.fallback.is_some());
    assert_eq!(o.fallback.as_deref(), Some("DDJ-FLX10 won't open: playing on MacBook Pro Speakers until it does"));
    assert_eq!(probes(&rig, FLX), 3, "three quick tries: {:?}", rig.log());
    std::thread::sleep(Duration::from_millis(3500));
    let more = probes(&rig, FLX) - 3;
    assert!((1..=2).contains(&more), "checked again, not all the time: {more}");
    assert!(!rig.log().contains(&close(MAC)), "a failed try closed the playing stream: {:?}", rig.log());
    assert!(sounds(&rig, MAC));
    rig.set_open(FLX, FakeOpen::Works);
    let o = wait(&e, "moves once it opens", 12, on(FLX));
    assert_eq!(o.fallback, None);
    assert_eq!((o.master_pair, o.phones_pair), (Some(0), Some(2)), "its own layout again");
    let log: Vec<_> = rig.log().into_iter().filter(|x| !matches!(x, FakeEvent::Probe(..))).collect();
    assert_eq!(log, [close(MAC), open(FLX)], "one move, no failed opens of the music's stream");
    assert!(sounds(&rig, FLX));
}

/// The device that plays dies and won't open again: a few quick tries, then the default, in well under two seconds.
#[test]
fn a_playing_device_that_wont_reopen_falls_back_fast() {
    let rig = FakeRig::new(vec![mac(), flx()]);
    let e = engine(&rig);
    e.set_output_pick(flx_pick());
    wait(&e, "on the FLX10", 5, on(FLX));
    play(&e);
    std::thread::sleep(Duration::from_millis(5300)); // settled: it has all three tries (an early death counts as one)
    let at = e.state().decks[0].position;
    rig.clear_log();
    rig.set_open(FLX, FakeOpen::Refuses);
    let t0 = Instant::now();
    e.output_test_event(OutputTestEvent::StreamError);
    let o = wait(&e, "on the Mac", 5, on(MAC));
    let ms = t0.elapsed().as_millis();
    println!("[sw-bugs] fallback after {ms} ms");
    assert!(ms < 1500, "silent for {ms} ms");
    assert_eq!(o.fallback.as_deref(), Some("DDJ-FLX10 won't open: playing on MacBook Pro Speakers until it does"));
    let refused = rig.log().iter().filter(|x| matches!(x, FakeEvent::Refused(_))).count();
    assert_eq!(refused, 3, "{:?}", rig.log());
    assert!(sounds(&rig, MAC));
    assert!(e.state().decks[0].playing && e.state().decks[0].position > at, "the deck kept its place in time");
    // Nothing touches the Mac's stream while the FLX10 still refuses.
    rig.clear_log();
    std::thread::sleep(Duration::from_millis(3500));
    assert!(rig.log().iter().all(|x| matches!(x, FakeEvent::Probe(u, false) if u == FLX)), "{:?}", rig.log());
    assert!(!rig.log().is_empty(), "never checked again");
}

/// One hiccup right after the move (a rate change, say) reopens the device; it isn't given up for that.
#[test]
fn one_early_error_is_not_giving_up() {
    let rig = FakeRig::new(vec![mac(), flx()]);
    let e = engine(&rig);
    e.set_output_pick(flx_pick());
    wait(&e, "on the FLX10", 5, on(FLX));
    rig.clear_log();
    rig.set_rate(FLX, 44_100);
    let o = wait(&e, "reopened", 5, |o| o.device_sample_rate == Some(44_100));
    assert!(o.uid.as_deref() == Some(FLX) && o.fallback.is_none(), "{o:?}");
    assert_eq!(rig.log(), [close(FLX), open(FLX)]);
}

/// Opens but never asks for audio: the watchdog reopened it for ever (silence); now it counts as not opening.
#[test]
fn a_device_that_opens_but_stays_silent_falls_back() {
    let rig = FakeRig::new(vec![mac(), flx()]);
    let e = engine(&rig);
    e.set_output_pick(flx_pick());
    wait(&e, "on the FLX10", 5, on(FLX));
    play(&e);
    rig.set_open(FLX, FakeOpen::Silent);
    e.output_test_event(OutputTestEvent::StreamError);
    let o = wait(&e, "on the Mac", 10, on(MAC));
    assert!(o.fallback.is_some_and(|f| f.contains("won't open")));
    assert!(sounds(&rig, MAC));
}

/// The only other output is the system default itself, and that is the one that won't open.
#[test]
fn a_default_that_wont_open_uses_another_output() {
    let rig = FakeRig::new(vec![flx(), mac()]);
    rig.set_open(FLX, FakeOpen::Refuses);
    let e = engine(&rig);
    e.set_output_pick(flx_pick());
    let o = wait(&e, "on the Mac", 5, on(MAC));
    assert_eq!(o.fallback.as_deref(), Some("DDJ-FLX10 won't open: playing on MacBook Pro Speakers until it does"));
    // It opens again: back on it.
    rig.set_open(FLX, FakeOpen::Works);
    wait(&e, "back on the FLX10", 12, on(FLX));
}

#[test]
fn unplugged_and_plugged_in_again() {
    let rig = FakeRig::new(vec![mac(), flx()]);
    let e = engine(&rig);
    e.set_output_pick(flx_pick());
    wait(&e, "on the FLX10", 5, on(FLX));
    play(&e);
    rig.unplug(FLX);
    let o = wait(&e, "on the Mac", 5, on(MAC));
    assert!(o.fallback.is_some_and(|f| f.contains("isn't connected")));
    assert!(sounds(&rig, MAC));
    // Plugged in but not ready yet: the Mac plays on; then it opens and the music moves.
    rig.clear_log();
    rig.plug(FakeDevice { open: FakeOpen::Refuses, ..flx() });
    std::thread::sleep(Duration::from_millis(2500));
    assert!(probes(&rig, FLX) > 0 && !rig.log().contains(&close(MAC)), "{:?}", rig.log());
    rig.set_open(FLX, FakeOpen::Works);
    let o = wait(&e, "back on the FLX10", 12, on(FLX));
    assert_eq!(o.fallback, None);
    assert!(sounds(&rig, FLX));
}

#[test]
fn rate_change_default_change_and_a_failed_list() {
    let rig = FakeRig::new(vec![mac(), FakeDevice::new(IFACE, "Interface", 2)]);
    let e = engine(&rig);
    wait(&e, "on the Mac", 3, on(MAC));
    play(&e);
    rig.set_rate(MAC, 44_100);
    let o = wait(&e, "reopened at the new rate", 5, |o| o.device_sample_rate == Some(44_100));
    assert!(o.resampling && sounds(&rig, MAC));
    rig.set_default(Some(IFACE));
    wait(&e, "follows the default", 5, on(IFACE));
    // Picked: a new default doesn't move it, nor does an enumeration that fails.
    e.set_output_pick(OutputPick { device: Some(MAC.into()), layout: OutputLayout::Stereo });
    wait(&e, "on the pick", 5, on(MAC));
    rig.clear_log();
    rig.set_default(Some(MAC));
    rig.set_default(Some(IFACE));
    rig.set_list_fails(true);
    std::thread::sleep(Duration::from_millis(6000)); // the pick poll is every 5 s
    assert_eq!(rig.log(), [], "the picked stream was touched");
    assert!(sounds(&rig, MAC));
}

/// [perf]'s stopped output (nothing loaded): a pick, a new default and a failed restart all end in a running stream,
/// and nothing queued is lost.
#[test]
fn changes_while_the_output_is_stopped() {
    let stop = |e: &Engine| {
        e.output_test_event(OutputTestEvent::IdleAfter(Duration::from_millis(200)));
        let t0 = Instant::now();
        while !e.output_suspended() {
            assert!(t0.elapsed() < Duration::from_secs(5), "the output stops");
            std::thread::sleep(Duration::from_millis(5));
        }
        e.output_test_event(OutputTestEvent::IdleAfter(Duration::from_secs(60)));
    };
    // A device picked while stopped.
    let rig = FakeRig::new(vec![mac(), flx()]);
    let e = engine(&rig);
    stop(&e);
    e.set_output_pick(flx_pick());
    e.command(Command::Crossfader { value: 0.9 }).unwrap();
    wait(&e, "on the FLX10", 5, on(FLX));
    assert!(!e.output_suspended());
    play(&e);
    assert!((e.state().crossfader - 0.9).abs() < 1e-9 && sounds(&rig, FLX));
    drop(e);
    // The default changes while stopped: open on the new one, and not marked stopped while it runs.
    let rig = FakeRig::new(vec![mac(), FakeDevice::new(IFACE, "Interface", 2)]);
    let e = engine(&rig);
    stop(&e);
    rig.set_default(Some(IFACE));
    wait(&e, "on the new default", 5, on(IFACE));
    std::thread::sleep(Duration::from_millis(50));
    assert!(!e.output_suspended(), "marked stopped while the stream runs");
    play(&e);
    assert!(sounds(&rig, IFACE));
    drop(e);
    // The stopped stream doesn't start again: reopened.
    let rig = FakeRig::new(vec![mac()]);
    let e = engine(&rig);
    stop(&e);
    rig.set_resume_fails(true);
    rig.clear_log();
    play(&e);
    assert!(rig.log().starts_with(&[close(MAC), open(MAC)]), "{:?}", rig.log());
    assert!(sounds(&rig, MAC));
}

/// Pictures and lights follow what is heard: the device's latency behind the engine, a new latency glided
/// to, no shift while it isn't known; the audio's own position never changes.
#[test]
fn the_picture_follows_the_devices_latency() {
    let rig = FakeRig::new(vec![mac()]);
    let e = engine(&rig);
    wait(&e, "on the Mac", 3, on(MAC));
    play(&e);
    let limiter = 0.0019;
    let behind = |e: &Engine| {
        let d = e.frame().snap.decks[0];
        (d.position - d.heard, d.heard_rate)
    };
    let (b, r) = behind(&e);
    assert!((b - limiter).abs() < 2e-4 && r == 1.0, "unknown latency: only the limiter's delay: {b}");
    rig.set_latency(MAC, Duration::from_millis(180));
    let (t0, mut last, mut steepest) = (Instant::now(), e.frame().snap, 0f64);
    while t0.elapsed() < Duration::from_millis(3000) {
        std::thread::sleep(Duration::from_millis(2));
        let s = e.frame().snap;
        let (dh, dp) = (s.decks[0].heard - last.decks[0].heard, s.decks[0].position - last.decks[0].position);
        assert!(dh >= -1e-9, "never backwards: {dh}");
        steepest = steepest.max((dh - dp).abs() / dp.max(0.005));
        last = s;
    }
    println!("[latency] gliding to 180 ms: at most {:.0} % off the music's speed", 100.0 * steepest);
    assert!(steepest < 0.15, "{steepest}");
    let (b, _) = behind(&e);
    let want = 0.180 + 256.0 / 48000.0 + limiter;
    assert!((b - want).abs() < 1e-3, "{b} against {want}");
    // A jump is seen when it is heard, not before.
    let p = e.frame().snap.decks[0].position;
    e.command(Command::Seek { deck: 0, seconds: 30.0 }).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    let d = e.frame().snap.decks[0];
    assert!(d.position > 29.0 && d.heard < p + 0.2, "{} {}", d.position, d.heard);
    std::thread::sleep(Duration::from_millis(250));
    assert!(e.frame().snap.decks[0].heard > 29.0);
    e.command(Command::Pause { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let d = e.frame().snap.decks[0];
    assert!((d.position - d.heard).abs() < 1e-3 && d.heard_rate == 0.0, "stopped: {} {}", d.position, d.heard);
}

/// [r35] Dropouts that keep coming raise the buffer a step, with a plain note; the user's own pick is a clean start.
#[test]
fn repeated_dropouts_raise_the_buffer_and_say_so() {
    use std::sync::atomic::Ordering::Relaxed;
    let rig = FakeRig::new(vec![mac()]);
    let c = OutputConfig { device: perform_engine::engine::OutputDevice::Fake(rig.clone()), midi_autoconnect: false, ..Default::default() };
    let e = Engine::new(c).unwrap();
    let o = wait(&e, "on the Mac", 3, on(MAC));
    assert_eq!((o.buffer_frames, o.buffer_note), (Some(128), None), "the default");
    play(&e);
    std::thread::sleep(Duration::from_millis(2100));
    let drop_out = |n: usize| {
        for _ in 0..n {
            e.health().dropouts.fetch_add(1, Relaxed);
            std::thread::sleep(Duration::from_millis(130));
        }
    };
    drop_out(2);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.state().output.buffer_frames, Some(128), "two gaps are no reason");
    drop_out(1);
    let o = wait(&e, "a step up", 2, |o| o.buffer_frames == Some(256));
    assert_eq!(o.buffer_note.as_deref(), Some("Audio buffer raised to 256 frames (5.3 ms) after dropouts"));
    assert!(sounds(&rig, MAC), "the deck plays on");
    assert!(e.state().decks[0].playing);
    e.set_output_buffer(64);
    let o = wait(&e, "the user's size", 2, |o| o.buffer_frames == Some(64));
    assert_eq!(o.buffer_note, None);
    e.set_output_buffer(0);
    wait(&e, "the default again", 2, |o| o.buffer_frames == Some(128));
    assert!(sounds(&rig, MAC));
}
