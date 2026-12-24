//! What went wrong with the sound can be read afterwards: one plain line per event in a local file.
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use perform_engine::output::OutputTestEvent;
use perform_engine::{Command, Engine, OutputConfig, Track};

#[test]
fn dropouts_and_device_losses_become_lines() {
    let path = std::env::temp_dir().join(format!("summit-health-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let read = || std::fs::read_to_string(&path).unwrap_or_default();
    let until = |what: &str| {
        let t = Instant::now();
        while !read().contains(what) {
            assert!(t.elapsed() < Duration::from_secs(6), "no \"{what}\" in:\n{}", read());
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let e = Engine::new(OutputConfig::null(48000)).unwrap();
    e.set_health_log(Some(path.clone()));
    e.load_track(0, Track::from_samples(vec![0.1; 2 * 48000 * 20], 48000, None), "a").unwrap();
    e.command(Command::Play { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(read(), "", "nothing wrong, nothing written");
    let h = e.health();
    h.dropouts.fetch_add(2, SeqCst);
    h.overruns.fetch_add(1, SeqCst);
    until("audio: 2 dropouts, 1 overrun, worst load");
    assert!(read().contains("1 deck playing, 256 frames at 48000 Hz"), "{}", read());
    // A storm: added up, not a line each.
    for _ in 0..100 {
        h.starved.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_millis(5));
    }
    until("silent buffers (engine busy)");
    assert!(read().lines().count() <= 3, "{}", read());
    e.output_test_event(OutputTestEvent::StreamError);
    until("lost: stream error");
    println!("{}", read());
    drop(e);
    let _ = std::fs::remove_file(&path);
}
