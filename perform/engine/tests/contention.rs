//! [r35] A controller event must reach the audio queue at once whatever the app is asking the engine: six decks play,
//! the UI polls at 120 Hz (state JSON, controller monitor, events, LEDs) and a jog sends 1000 messages a second.
//! `cargo test --profile fasttest -p perform_engine --test contention -- --nocapture`
mod common;
use common::*;
use perform_engine::{Command, Engine, OutputConfig, Track};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn storm(e: &Arc<Engine>, ui: bool, secs: f64) -> Vec<f64> {
    let stop = Arc::new(AtomicBool::new(false));
    let polls: Vec<_> = (0..if ui { 2 } else { 0 })
        .map(|k| {
            let (e, stop) = (e.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Relaxed) {
                    if k == 0 {
                        std::hint::black_box(e.state_json());
                        std::hint::black_box(e.take_controller_events());
                        std::hint::black_box(e.frame());
                    } else {
                        std::hint::black_box(e.controller_call("monitor", &serde_json::json!({"since": 0})).unwrap());
                        std::hint::black_box(e.take_midi_out());
                        e.command(Command::Volume { deck: 1, value: 0.8 }).unwrap();
                    }
                    std::thread::sleep(Duration::from_micros(8333));
                }
            })
        })
        .collect();
    let mut t = Vec::new();
    let end = Instant::now() + Duration::from_secs_f64(secs);
    let mut next = Instant::now();
    let mut i = 0u32;
    while Instant::now() < end {
        i += 1;
        let t0 = Instant::now();
        e.midi_in(&[0xB1, 0x00, (i * 7 % 128) as u8]); // deck 1's volume fader
        t.push(t0.elapsed().as_secs_f64() * 1e6);
        next += Duration::from_millis(1);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    stop.store(true, Relaxed);
    polls.into_iter().for_each(|p| p.join().unwrap());
    t.sort_by(f64::total_cmp);
    t
}

#[test]
fn a_controller_event_never_waits_for_the_ui() {
    let e = Arc::new(Engine::new(OutputConfig::null(SR)).unwrap());
    for d in 0..6u8 {
        e.load_track(d, Track::from_samples(sine(110.0 * (d + 1) as f64, 30.0, 0.2), SR, Some(126.0)), "t").unwrap();
        e.command(Command::Play { deck: d }).unwrap();
    }
    let q = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p) as usize];
    let secs = std::env::var("CONTENTION_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0);
    for ui in [false, true] {
        let t = storm(&e, ui, secs);
        println!("[contention] UI {}: event to queue p50 {:.1} µs, p99 {:.1}, max {:.1} ({} events)", if ui { "at 120 Hz" } else { "idle     " }, q(&t, 0.5), q(&t, 0.99), q(&t, 1.0), t.len());
        assert!(q(&t, 0.99) < 1000.0, "p99 {} µs", q(&t, 0.99));
    }
}

/// The XDJ-AZ's MIDI reaches the mapper as it arrives, not at the display thread's next round (every 8 ms).
#[cfg(feature = "xdjaz")]
#[test]
fn xdjaz_midi_does_not_wait_for_the_screen_thread() {
    use perform_engine::controller_sim::{MidiPort, VirtualAzPort};
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)));
    let mut t = Vec::new();
    for i in 0..200u32 {
        let v = (i % 100) as u8 + 1;
        std::thread::sleep(Duration::from_micros(3000 + (i as u64 * 977) % 8000));
        let t0 = Instant::now();
        az.send(&[0xB0, 0x13, v]);
        let want = format!("{v:02X}");
        while !e.xdjaz_state().recent.last().is_some_and(|m| m.bytes.to_uppercase().ends_with(&want)) {
            assert!(t0.elapsed() < Duration::from_millis(500), "lost: {:?}", e.xdjaz_state().recent.last());
            std::thread::sleep(Duration::from_micros(50));
        }
        t.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    t.sort_by(f64::total_cmp);
    println!("[contention] XDJ-AZ message to mapper: p50 {:.2} ms, p99 {:.2}, max {:.2}", t[100], t[198], t[199]);
    assert!(t[100] < 1.0, "p50 {:.2} ms", t[100]);
}
