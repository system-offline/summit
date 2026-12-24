//! [sampler] Files on slots with a whole (silent) engine: loaded, kept as they are, a deck's loop cut into a new one.
use perform_engine::sampler::{write_wav, SampleMode};
use perform_engine::{Command, Engine, OutputConfig, SampleSpec};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn until(what: &str, ok: impl Fn() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn spec(mode: SampleMode) -> SampleSpec {
    SampleSpec { bpm: None, beats: None, mode, level: 1.0 }
}

#[test]
fn files_in_loops_out() {
    let dir: PathBuf = std::env::temp_dir().join(format!("summit-sampler-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("song.wav");
    let sr = 48000u32;
    let song: Vec<f32> = (0..sr * 20).flat_map(|i| [(i as f32 * 0.05).sin() * 0.3; 2]).collect();
    if !src.exists() {
        write_wav(&src, &song, sr).unwrap();
    }
    let was = (std::fs::read(&src).unwrap(), std::fs::metadata(&src).unwrap().modified().unwrap());
    let e = Engine::new(OutputConfig::null(sr)).unwrap();

    e.sampler_load(5, src.to_str().unwrap(), spec(SampleMode::OneShot)).unwrap();
    until("loaded", || e.sampler_slots()[5].status == "ready" && e.sampler_now().loaded == 1 << 5);
    assert!((e.sampler_slots()[5].seconds - 20.0).abs() < 1e-6);
    e.command(Command::SamplerPad { slot: 5, down: true, deck: 255 }).unwrap();
    until("plays with no deck loaded", || e.sampler_now().playing == 1 << 5);
    // A file that isn't there, and text: an error on the slot, nothing else.
    e.sampler_load(6, dir.join("gone.wav").to_str().unwrap(), spec(SampleMode::Loop)).unwrap();
    std::fs::write(dir.join("notes.wav"), "not a sound").unwrap();
    e.sampler_load(7, dir.join("notes.wav").to_str().unwrap(), spec(SampleMode::Loop)).unwrap();
    until("errors", || [6, 7].iter().all(|&i| e.sampler_slots()[i].status == "error"));
    assert_eq!(e.sampler_now().loaded, 1 << 5);
    assert!(e.sampler_load(64, src.to_str().unwrap(), spec(SampleMode::Hold)).is_err());
    // Cleared while it plays, and loaded and cleared at once: the last word counts.
    e.sampler_clear(5).unwrap();
    until("gone", || e.sampler_now().playing == 0 && e.sampler_now().loaded == 0);
    e.sampler_load(5, src.to_str().unwrap(), spec(SampleMode::Hold)).unwrap();
    e.sampler_clear(5).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((e.sampler_slots()[5].status, e.sampler_now().loaded), ("empty", 0));

    // A deck's loop.
    let to = dir.join(format!("loop-{:?}.wav", was.1.elapsed().unwrap_or_default().as_nanos()));
    assert!(e.sampler_capture(0, &to).is_err(), "no track");
    e.load(0, src.to_str().unwrap(), Some(120.0)).unwrap();
    until("deck", || e.state().decks[0].duration > 0.0);
    assert!(e.sampler_capture(0, &to).is_err(), "no loop");
    assert!(!to.exists());
    e.command(Command::Play { deck: 0 }).unwrap();
    e.command(Command::Loop { deck: 0, beats: 4.0 }).unwrap();
    until("loop", || e.state().decks[0].loop_.is_some());
    let (beats, secs) = e.sampler_capture(0, &to).unwrap();
    assert!((beats - 4.0).abs() < 0.01 && (secs - 2.0).abs() < 0.001, "{beats} beats, {secs} s");
    let kept = std::fs::read(&to).unwrap();
    assert!(e.sampler_capture(0, &to).is_err(), "never over a file that is there");
    assert_eq!(std::fs::read(&to).unwrap(), kept);
    e.sampler_load(5, to.to_str().unwrap(), SampleSpec { beats: Some(beats), ..spec(SampleMode::Loop) }).unwrap();
    until("the loop on a pad", || e.sampler_slots()[5].status == "ready");

    assert_eq!(std::fs::read(&src).unwrap(), was.0);
    assert_eq!(std::fs::metadata(&src).unwrap().modified().unwrap(), was.1);
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Loop and the level picked while the file is still being read: they count.
#[test]
fn set_while_it_loads() {
    let dir: PathBuf = std::env::temp_dir().join(format!("summit-sampler-set-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("beat.wav");
    write_wav(&src, &vec![0.25f32; 2 * 48000 * 60], 48000).unwrap(); // long: read for a while
    let e = Engine::new(OutputConfig::null(48000)).unwrap();
    e.sampler_load(0, src.to_str().unwrap(), spec(SampleMode::OneShot)).unwrap();
    e.command(Command::SamplerMode { slot: 0, mode: SampleMode::Hold }).unwrap();
    assert_eq!(e.sampler_slots()[0].status, "loading");
    until("loaded", || e.sampler_now().loaded == 1);
    e.command(Command::SamplerPad { slot: 0, down: true, deck: 255 }).unwrap();
    until("plays", || e.sampler_now().playing == 1);
    e.command(Command::SamplerPad { slot: 0, down: false, deck: 255 }).unwrap();
    until("let go", || e.sampler_now().playing == 0);
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}
