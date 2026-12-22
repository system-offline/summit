//! [perf] An engine with nothing to do does (almost) nothing: threads wait instead of polling, and
//! the output stops while every deck is empty and starts again for whatever comes first.
use std::time::{Duration, Instant};

use perform_engine::output::engine_rate;
use perform_engine::{Command, Engine, OutputConfig, OutputTestEvent, Track};

/// One at a time: the switch counter is process-wide.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn switches() -> i64 {
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) };
    (r.ru_nvcsw + r.ru_nivcsw) as i64
}

fn wait_for(what: &str, limit: Duration, f: impl Fn() -> bool) -> Duration {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < limit, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
    t0.elapsed()
}

#[test]
fn an_empty_engine_stops_and_any_use_starts_it() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(48000)).unwrap();
    let c0 = switches();
    std::thread::sleep(Duration::from_secs(1));
    let running = switches() - c0;

    e.output_test_event(OutputTestEvent::IdleAfter(Duration::from_millis(300)));
    wait_for("the output stops", Duration::from_secs(20), || e.output_suspended());
    let seq = e.state().seq;
    let c0 = switches();
    std::thread::sleep(Duration::from_secs(1));
    let stopped = switches() - c0;
    assert_eq!(e.state().seq, seq, "no block is rendered while stopped");
    println!("[perf] context switches per second, empty engine: {running} running, {stopped} stopped");
    assert!(stopped < 60, "{stopped} wake-ups a second with nothing to do");

    // A knob: applied at once.
    e.command(Command::Crossfader { value: 0.9 }).unwrap();
    let t = wait_for("a command starts it", Duration::from_secs(2), || (e.state().crossfader - 0.9).abs() < 1e-9);
    println!("[perf] command to applied, from stopped: {:.1} ms", t.as_secs_f64() * 1e3);
    wait_for("it stops again", Duration::from_secs(20), || e.output_suspended());

    // A track: plays, and the output stays on while it is loaded.
    let tone: Vec<f32> = (0..48000 * 2 * 20).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.2).collect();
    e.load_track(0, Track::from_samples(tone, 48000, Some(120.0)), "tone").unwrap();
    e.command(Command::Play { deck: 0 }).unwrap();
    wait_for("the deck plays", Duration::from_secs(2), || e.state().decks[0].position > 0.05);
    e.command(Command::Pause { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert!(!e.output_suspended(), "a loaded deck keeps the output running");

    // Eject, stop, then a recording starts it, and keeps it running.
    e.command(Command::Eject { deck: 0 }).unwrap();
    wait_for("stops after the eject", Duration::from_secs(20), || e.output_suspended());
    let e = std::sync::Arc::new(e);
    let hub = perform_engine::record::RecordHub::new(&e);
    let dir = std::env::temp_dir().join(format!("summit-idle-rec-{}", std::process::id()));
    hub.start(perform_engine::record::RecordOptions { dir: dir.clone(), name: None, format: Default::default(), cue: false, source: Default::default() }).unwrap();
    wait_for("a recording starts it", Duration::from_secs(2), || !e.output_suspended());
    std::thread::sleep(Duration::from_millis(900));
    assert!(!e.output_suspended(), "still running while recording");
    let info = hub.stop().unwrap();
    assert!(info.seconds > 0.5, "recorded {} s", info.seconds);
    let _ = std::fs::remove_dir_all(&dir);
    wait_for("stops after the recording", Duration::from_secs(20), || e.output_suspended());
    drop(hub);
    let e = std::sync::Arc::into_inner(e).unwrap();
    let t0 = Instant::now();
    drop(e);
    assert!(t0.elapsed() < Duration::from_millis(500), "closing a stopped engine is quick: {:?}", t0.elapsed());
}

/// Stopped output, a track dropped on a deck and PLAY at once (from the app, then from a controller):
/// it plays from its first sample, without a gap.
#[test]
fn a_track_started_from_stopped_loses_nothing() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = std::sync::Arc::new(Engine::new(OutputConfig::null(48000)).unwrap());
    let hub = perform_engine::record::RecordHub::new(&e);
    for midi in [false, true] {
        e.output_test_event(OutputTestEvent::IdleAfter(Duration::from_millis(50)));
        wait_for("the output stops", Duration::from_secs(20), || e.output_suspended());
        let tone: Vec<f32> = (0..48000 * 2 * 20).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.2).collect();
        let t0 = Instant::now();
        e.load_track(0, Track::from_samples(tone, 48000, Some(120.0)), "tone").unwrap();
        if midi {
            e.midi_in(&[0x91, 0x07, 0x7F]); // PLAY on the left deck
        } else {
            e.command(Command::Play { deck: 0 }).unwrap();
        }
        let t = wait_for("the deck plays", Duration::from_secs(2), || e.state().decks[0].position > 0.0);
        let first = e.state().decks[0].position;
        let late = t0.elapsed().as_secs_f64();
        println!("[perf] stopped, load + play (controller: {midi}): playing after {:.1} ms, first seen at {:.1} ms of the track", t.as_secs_f64() * 1e3, first * 1e3);
        assert!(first <= late + 0.02, "started part-way in: {first} s after {late} s");
        std::thread::sleep(Duration::from_millis(500));
        let (p, dt) = (e.state().decks[0].position, t0.elapsed().as_secs_f64());
        assert!(p > dt - 0.25 && p < dt + 0.05, "{p} s played in {dt} s");
        // Eject, and a recording of the next stopped spell has every second in it.
        e.command(Command::Eject { deck: 0 }).unwrap();
        wait_for("it stops again", Duration::from_secs(20), || e.output_suspended());
    }
    let dir = std::env::temp_dir().join(format!("summit-idle-rec2-{}", std::process::id()));
    let t0 = Instant::now();
    hub.start(perform_engine::record::RecordOptions { dir: dir.clone(), name: None, format: Default::default(), cue: false, source: Default::default() }).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    let info = hub.stop().unwrap();
    let dt = t0.elapsed().as_secs_f64();
    let _ = std::fs::remove_dir_all(&dir);
    println!("[perf] stopped, recording: {:.2} s recorded of {dt:.2} s", info.seconds);
    assert!(info.seconds > dt - 0.15, "{} s of {dt} s", info.seconds);
}

/// Commands racing the moment the output stops are never stranded in the queue.
#[test]
fn no_command_is_lost_while_stopping() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(48000)).unwrap();
    e.output_test_event(OutputTestEvent::IdleAfter(Duration::from_millis(1)));
    for k in 0..150 {
        let v = k as f64 / 150.0;
        std::thread::sleep(Duration::from_micros(700 * (k % 23)));
        e.command(Command::CueMix { value: v }).unwrap();
        wait_for("applied", Duration::from_secs(2), || (e.state().cue_mix - v).abs() < 1e-9);
    }
}

#[test]
fn a_passing_low_device_rate_never_becomes_the_engines() {
    assert_eq!(engine_rate(16_000), 48_000); // AirPods in a call
    assert_eq!(engine_rate(24_000), 48_000);
    assert_eq!(engine_rate(44_100), 44_100);
    assert_eq!(engine_rate(48_000), 48_000);
    assert_eq!(engine_rate(88_200), 88_200);
    assert_eq!(engine_rate(96_000), 96_000);
    assert_eq!(engine_rate(176_400), 88_200);
    assert_eq!(engine_rate(192_000), 96_000);
}
