//! Integration drill: load corrupt / huge-header / truncated files and a rapid burst of
//! superseded loads onto deck 3 while decks 1 and 2 play continuously with zero dropouts or aborts.

use std::fs;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use perform_engine::command::Command;
use perform_engine::engine::{Engine, OutputConfig, OutputDevice};
use perform_engine::state::DeckStatus;
use perform_engine::track::Track;

fn sine_track(freq: f32, sr: u32, secs: f32) -> Track {
    let frames = (sr as f32 * secs) as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.4;
        samples.push(s);
        samples.push(s);
    }
    Track::from_samples(samples, sr, Some(124.0))
}

fn write_huge_wav(path: &std::path::Path) {
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    wav.extend_from_slice(&[0u8; 256]);
    fs::write(path, wav).unwrap();
}

#[test]
fn corrupt_and_superseded_loads_on_deck3_never_interrupt_decks_1_and_2() {
    let dir = std::env::temp_dir().join(format!("summit-corrupt-drill-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let huge_wav = dir.join("huge.wav");
    let bad_mp3 = dir.join("garbage.mp3");
    let bad_flac = dir.join("garbage.flac");
    let bad_m4a = dir.join("garbage.m4a");
    write_huge_wav(&huge_wav);
    fs::write(&bad_mp3, b"ID3\x04\x00\x00\x00\x00\x00\x00\xFF\xFB\x90\x00corrupt").unwrap();
    fs::write(&bad_flac, b"fLaC\x00\x00\x00\x22\x10\x00\x10\x00\xFF\xFF\xFF\xFF").unwrap();
    fs::write(&bad_m4a, b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00M4A isomtruncated").unwrap();

    let cfg = OutputConfig { device: OutputDevice::Null, sample_rate: Some(48_000), buffer_frames: Some(256), midi_autoconnect: false };
    let engine = Engine::new(cfg).unwrap();

    engine.load_track(0, sine_track(220.0, 48_000, 6.0), "deck1-sine").unwrap();
    engine.load_track(1, sine_track(330.0, 48_000, 6.0), "deck2-sine").unwrap();
    engine.command(Command::Play { deck: 0 }).unwrap();
    engine.command(Command::Play { deck: 1 }).unwrap();
    engine.command(Command::Volume { deck: 0, value: 1.0 }).unwrap();
    engine.command(Command::Volume { deck: 1, value: 1.0 }).unwrap();
    engine.command(Command::Crossfader { value: 0.0 }).unwrap();

    // Wait until both decks are actively advancing.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        let f = engine.frame();
        if f.snap.decks[0].playing && f.snap.decks[1].playing && f.snap.decks[0].position > 0.05 && f.snap.decks[1].position > 0.05 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let baseline = engine.frame();
    let d0_before = engine.health().dropouts.load(Ordering::Relaxed);

    // Hammer deck 3 with corrupt / truncated files one by one and confirm clean errors.
    for path in [&bad_mp3, &bad_flac, &bad_m4a] {
        engine.load(2, path.to_str().unwrap(), None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let f = engine.frame();
            assert!(f.snap.decks[0].playing && f.snap.decks[1].playing, "decks 1 & 2 stopped during corrupt load");
            if f.status[2] == DeckStatus::Error {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let f = engine.frame();
        assert_eq!(f.status[2], DeckStatus::Error, "expected clean error status for {}", path.display());
    }

    // Load huge-header WAV onto deck 3, then fire a rapid burst of 5 superseded loads.
    engine.load(2, huge_wav.to_str().unwrap(), None).unwrap();
    for i in 0..4 {
        let p = if i % 2 == 0 { &bad_mp3 } else { &bad_m4a };
        engine.load(2, p.to_str().unwrap(), None).unwrap();
    }
    engine.load(2, bad_flac.to_str().unwrap(), None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let f = engine.frame();
        if f.status[2] == DeckStatus::Error {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let after = engine.frame();
    assert_eq!(after.status[2], DeckStatus::Error);
    assert!(after.snap.decks[0].playing && after.snap.decks[1].playing);
    assert!(after.snap.decks[0].position > baseline.snap.decks[0].position, "deck 1 stalled");
    assert!(after.snap.decks[1].position > baseline.snap.decks[1].position, "deck 2 stalled");
    assert_eq!(engine.health().dropouts.load(Ordering::Relaxed), d0_before, "dropouts occurred on live decks during corrupt load drill");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn four_deck_accelerated_soak_has_zero_dropouts_and_panics() {
    let cfg = OutputConfig { device: OutputDevice::Null, sample_rate: Some(48_000), buffer_frames: Some(256), midi_autoconnect: false };
    let engine = Engine::new(cfg).unwrap();
    for d in 0..4u8 {
        let freq = 180.0 + d as f32 * 90.0;
        engine.load_track(d, sine_track(freq, 48_000, 12.0), &format!("soak-{d}")).unwrap();
        engine.command(Command::Volume { deck: d, value: 0.8 }).unwrap();
        engine.command(Command::Play { deck: d }).unwrap();
    }
    engine.command(Command::Crossfader { value: 0.0 }).unwrap();

    let start = Instant::now();
    let mut step = 0usize;
    while start.elapsed() < Duration::from_secs(2) {
        let d = (step % 4) as u8;
        let _ = engine.command(Command::Pitch { deck: d, value: 0.4 + (step % 9) as f64 * 0.025 });
        let _ = engine.command(Command::Eq { deck: d, band: perform_engine::command::EqBand::Low, value: 0.6 });
        let _ = engine.command(Command::Eq { deck: d, band: perform_engine::command::EqBand::Mid, value: 0.5 });
        let _ = engine.command(Command::Eq { deck: d, band: perform_engine::command::EqBand::High, value: 0.55 });
        let _ = engine.command(Command::Filter { deck: d, value: 0.5 });
        let _ = engine.frame();
        step += 1;
        std::thread::sleep(Duration::from_millis(20));
    }

    let f = engine.frame();
    for d in 0..4 {
        assert!(f.snap.decks[d].playing, "deck {d} stopped during soak");
        assert!(f.snap.decks[d].position > 0.5, "deck {d} stalled during soak");
    }
    assert_eq!(engine.health().dropouts.load(Ordering::Relaxed), 0, "dropouts during 4-deck soak");
    assert_eq!(engine.health().render_panics.load(Ordering::Relaxed), 0, "render panics during 4-deck soak");
}
