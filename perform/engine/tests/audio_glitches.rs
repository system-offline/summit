//! Regression tests for audio glitches fixes:
//! - USB multi-channel / external-mixer safe buffer floor
//! - StepUp xrun accounting and watchdog reopen preservation
//! - Health inter-callback gap tracking (`max_gap_us`) and `hal_queries`
//! - Concurrent `list_devices()` alongside null-output engine rendering

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use perform_engine::buffer::{usb_safe_floor, StepUp};
use perform_engine::health::{CallbackClock, Health, HealthLog, LogContext};
use perform_engine::{list_devices, Engine, OutputConfig};

#[test]
fn usb_safe_floor_matches_hardware_margins() {
    assert_eq!(usb_safe_floor(69 + 68, true, false), Some(512));
    assert_eq!(usb_safe_floor(14 + 12, false, false), None);
    assert_eq!(usb_safe_floor(14 + 12, false, true), Some(512));
    assert_eq!(usb_safe_floor(200, false, false), Some(512));
    assert_eq!(usb_safe_floor(300, false, false), Some(1024));
}

#[test]
fn step_up_counts_xruns_and_survives_watchdog_reopen() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut s = StepUp::default();

    // Two xrun/dropout events after settle before a watchdog reopen.
    assert!(!s.look(at(3_000), t0, 1));
    assert!(!s.look(at(4_000), t0, 2));

    // Watchdog reopens the stream at 5 s: events during the 2 s settle window
    // are ignored without clearing prior hits.
    let reopen = at(5_000);
    assert!(!s.look(at(5_500), reopen, 3));
    assert!(!s.look(at(6_500), reopen, 4));

    // Next event after settle completes the 3-hit window and escalates buffer size.
    assert!(s.look(at(7_500), reopen, 5));
}

#[test]
fn health_tracks_max_gap_and_hal_queries() {
    let h = Health::default();
    let mut clk = CallbackClock::new(48_000);

    clk.begin(&h, Some(1_000_000_000), 128);
    clk.end(&h);
    std::thread::sleep(Duration::from_millis(12));
    clk.begin(&h, Some(1_002_666_667), 128);
    clk.end(&h);

    let gap_us = h.max_gap_us.load(Ordering::Relaxed);
    assert!(gap_us >= 8_000, "expected >= 8 ms gap, got {gap_us} us");

    h.hal_queries.fetch_add(7, Ordering::Relaxed);
    h.xruns.fetch_add(1, Ordering::Relaxed);

    let log_path = std::env::temp_dir().join(format!("summit-audio-glitches-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log_path);
    let mut log = HealthLog::new(log_path.clone());
    log.poll(&h, || LogContext {
        decks_playing: 1,
        buffer_frames: Some(512),
        rate: Some(44_100),
        engine_rate: 44_100,
        device: Some("XDJ-AZ AUDIO".into()),
        decks: Default::default(),
    });

    assert_eq!(h.max_gap_us.load(Ordering::Relaxed), 0);
    assert_eq!(h.hal_queries.load(Ordering::Relaxed), 0);

    let text = std::fs::read_to_string(&log_path).expect("health log written");
    let _ = std::fs::remove_file(&log_path);
    assert!(text.contains("worst gap"), "missing worst gap in log: {text}");
    assert!(text.contains("hal_queries 7"), "missing hal_queries in log: {text}");
}

#[test]
fn concurrent_list_devices_during_null_output_render() {
    std::env::set_var("SUMMIT_PERFORM_OUTPUT", "null");
    let engine = Engine::new(OutputConfig::null(48_000)).expect("null engine starts");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_reader = stop.clone();

    let handle = std::thread::spawn(move || {
        while !stop_reader.load(Ordering::Relaxed) {
            let _ = list_devices();
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(200) {
        let _ = engine.state();
        std::thread::sleep(Duration::from_millis(20));
    }

    stop.store(true, Ordering::Relaxed);
    handle.join().expect("list_devices thread did not panic or deadlock");
    drop(engine);
}
