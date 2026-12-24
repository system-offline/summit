//! Output device following. The resampler is tested offline; the switch/recovery paths run
//! against the real default device with the test hooks standing in for unplugging (master and
//! headphone volume 0). Opt-in (SUMMIT_REAL_AUDIO_TEST=1): opening the real device can pop on the user's speakers.
mod common;
use std::time::{Duration, Instant};

use common::*;
use perform_engine::output::OutputResampler;
use perform_engine::{Command, Engine, OutputConfig, OutputTestEvent, Track};

#[test]
fn output_resampler_keeps_frequency_and_is_smooth() {
    for (from, to) in [(44100u32, 48000u32), (48000, 44100)] {
        let mut rs = OutputResampler::new(from, to, 256);
        let mut n = 0usize;
        let src = |buf: &mut [f32]| {
            for f in 0..buf.len() / 2 {
                let s = (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / from as f64).sin() as f32 * 0.5;
                buf[2 * f] = s;
                buf[2 * f + 1] = s;
                n += 1;
            }
        };
        let mut src = src;
        let mut out = vec![0f32; 2 * to as usize];
        // fill in odd-sized pieces, like device callbacks
        let mut i = 0;
        while i < out.len() {
            let end = (i + 2 * 333).min(out.len());
            rs.fill(&mut out[i..end], &mut src);
            i = end;
        }
        let l: Vec<f32> = left(&out)[4800..].to_vec();
        // dominant_freq assumes SR = 48000: rescale.
        let f = dominant_freq(&l, 500.0, 1500.0, 1.0) * to as f64 / SR as f64;
        assert!((f - 1000.0).abs() < 3.0, "{from}->{to}: {f} Hz");
        let bound = 2.0 * std::f32::consts::PI * 1000.0 / to as f32 * 0.5 * 1.05;
        assert!(max_delta(&l) < bound, "{from}->{to}: step {}", max_delta(&l));
    }
}

fn wait<F: Fn(&perform_engine::State) -> bool>(e: &Engine, what: &str, f: F) -> perform_engine::State {
    let t0 = Instant::now();
    loop {
        let s = e.state();
        if f(&s) {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "timed out waiting for {what}: {:?}", s.output);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn follows_device_loss_and_recovery_without_losing_decks() {
    // Opens, reopens and closes the REAL default output several times: each open/close can click or pop on the
    // speakers of whoever runs the suite (agents run it on the user's Mac). Opt-in only.
    if std::env::var("SUMMIT_REAL_AUDIO_TEST").as_deref() != Ok("1") {
        eprintln!("real-device test skipped (set SUMMIT_REAL_AUDIO_TEST=1 to run it on purpose)");
        return;
    }
    let mut cfg = OutputConfig::default();
    cfg.midi_autoconnect = false;
    let e = Engine::new(cfg).unwrap();
    let s = e.state();
    if s.output.device.is_none() {
        eprintln!("no output device on this machine ({:?}); skipping", s.output.error);
        return;
    }
    eprintln!("start: {:?}", s.output);
    let sr = e.sample_rate();
    let n = sr as usize * 60;
    let mut v = Vec::with_capacity(2 * n);
    for i in 0..n {
        let x = (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.3;
        v.push(x);
        v.push(x);
    }
    e.command(Command::HeadphoneVolume { value: 0.0 }).unwrap();
    e.command(Command::MasterVolume { value: 0.0 }).unwrap();   // never audible, even when run on purpose
    e.load_track(0, Track::from_samples(v, sr, Some(120.0)), "tone").unwrap();
    e.command(Command::Seek { deck: 0, seconds: 10.0 }).unwrap();
    e.command(Command::Hotcue { deck: 0, index: 1, action: perform_engine::HotcueAction::Set, seconds: Some(5.0) }).unwrap();
    e.command(Command::Keylock { deck: 0, on: true }).unwrap();
    e.command(Command::Play { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let p0 = e.state().decks[0].position;
    assert!(p0 > 10.1, "playing on the real device: {p0}");

    // 1. The stream errors (device went away / AAudio disconnect): reopened on the default device.
    e.output_test_event(OutputTestEvent::StreamError);
    let s = wait(&e, "reopen", |s| s.output.switches >= 1 && s.output.device.is_some());
    assert!(s.output.error.is_none());
    assert!(s.output.last_event.as_deref().unwrap().contains("stream error"));
    std::thread::sleep(Duration::from_millis(300));
    let s = e.state();
    assert!(s.decks[0].playing, "still playing after the switch");
    assert!(s.decks[0].keylock);
    assert_eq!(s.decks[0].hotcues[1], Some(5.0));
    assert!(s.decks[0].position > p0 + 0.3, "kept going: {} -> {}", p0, s.decks[0].position);

    // 1b. The system default changes (AirPods connect): picked up by the poll, deck keeps going.
    let before = e.state().output.switches;
    let p_before = e.state().decks[0].position;
    e.output_test_event(OutputTestEvent::FakeDefault("airpods-test"));
    let s = wait(&e, "default change", |s| s.output.switches > before);
    assert_eq!(s.output.last_event.as_deref(), Some("default output device changed"));
    std::thread::sleep(Duration::from_millis(1200));
    let s = e.state();
    assert_eq!(s.output.switches, before + 1, "no reopen loop once on the new default");
    assert!(s.decks[0].playing && s.decks[0].position > p_before + 1.0);

    // 2. No device at all: state says so, the decks keep time silently.
    e.output_test_event(OutputTestEvent::NoDevice(true));
    let s = wait(&e, "no device", |s| s.output.device.is_none());
    assert!(s.output.error.is_some());
    let p1 = s.decks[0].position;
    std::thread::sleep(Duration::from_millis(500));
    let s = e.state();
    assert!(s.decks[0].playing);
    assert!((s.decks[0].position - p1 - 0.5).abs() < 0.15, "silent clock: {} -> {}", p1, s.decks[0].position);

    // A paused deck stays paused across a switch.
    e.command(Command::Pause { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let paused_at = e.state().decks[0].position;

    // 3. A device comes back: reopened automatically.
    let before = e.state().output.switches;
    e.output_test_event(OutputTestEvent::NoDevice(false));
    let s = wait(&e, "device back", |s| s.output.device.is_some() && s.output.switches > before);
    assert!(s.output.error.is_none());
    std::thread::sleep(Duration::from_millis(200));
    let s = e.state();
    assert!(!s.decks[0].playing);
    assert!((s.decks[0].position - paused_at).abs() < 1e-9);
    e.command(Command::Play { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(e.state().decks[0].position > paused_at + 0.2, "plays on the new stream");
    eprintln!("end: {:?}", e.state().output);
}

/// [latency] With the resampler in the path a small device buffer asks for a small amount of work each time.
#[test]
fn output_resampler_spreads_the_work() {
    for (from, to) in [(48000u32, 44100u32), (44100, 48000), (48000, 96000), (96000, 48000)] {
        let (mut rs, mut multi) = (OutputResampler::new(from, to, 256), perform_engine::output::MultiResampler::new(from, to, 256, 4));
        let mut out = vec![0f32; 128];
        let mut wide = vec![0f32; 256];
        let (mut worst, mut total) = ([0usize; 2], 0);
        // The first callback also fetches what the filter looks ahead (once per opened device, under a buffer's worth).
        let mut first = [0usize; 2];
        rs.fill(&mut out, |b| first[0] += b.len() / 2);
        multi.fill(&mut wide, |b| first[1] += b.len() / 4);
        for _ in 0..2000 {
            let mut n = [0; 2];
            rs.fill(&mut out, |b| n[0] += b.len() / 2);
            multi.fill(&mut wide, |b| n[1] += b.len() / 4);
            total += n[0];
            worst = [worst[0].max(n[0]), worst[1].max(n[1])];
        }
        let due = (64.0 * from as f64 / to as f64).ceil() as usize + 1;
        println!("[latency] {from} -> {to} Hz, 64 frames: at most {worst:?} engine frames per callback (due {due})");
        assert!(first.iter().all(|&n| n <= due + 64), "{first:?} engine frames in the first callback, due {due}");
        assert!(worst[0] <= due && worst[1] <= due, "{worst:?} engine frames in one 64-frame callback, due {due}");
        assert!((total as f64 - 2000.0 * 64.0 * from as f64 / to as f64).abs() < 4.0);
    }
}
