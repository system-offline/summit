//! Decode one file of each library format and drive the full Engine with a null output.
//! The files are the short ones in perform/codec/tests/fixtures. With SUMMIT_TEST_LIBRARY=1 (the release train sets
//! it once macOS has granted access) they are real songs from the music library, read-only. Never the library without
//! that: macOS holds the first process that opens it until someone answers a permission popup.
use std::path::PathBuf;
use std::process::Command as Proc;
use std::time::{Duration, Instant};

use perform_engine::track::{decode_file, load_track};
use perform_engine::{Command, Engine, OutputConfig};

fn library() -> Option<PathBuf> {
    if std::env::var("SUMMIT_TEST_LIBRARY").as_deref() != Ok("1") {
        return Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures"));
    }
    let p = PathBuf::from(std::env::var("HOME").ok()?).join("Music/Music/Media.localized");
    p.is_dir().then_some(p)
}

fn find(ext: &str, limit: usize) -> Vec<PathBuf> {
    let Some(lib) = library() else { return vec![] };
    let out = Proc::new("find").arg(&lib).arg("-iname").arg(format!("*.{ext}")).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().take(limit).map(PathBuf::from).collect()
}

/// m4a codec via afinfo (macOS): "aac" or "alac".
fn m4a_codec(p: &PathBuf) -> Option<String> {
    let out = Proc::new("afinfo").arg(p).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let line = s.lines().find(|l| l.contains("Data format:"))?.to_string();
    if line.contains("alac") {
        Some("alac".into())
    } else if line.contains("aac") {
        Some("aac".into())
    } else {
        None
    }
}

fn check(p: &PathBuf, label: &str) {
    let t0 = Instant::now();
    let d = decode_file(p).unwrap_or_else(|e| panic!("{label} {}: {e}", p.display()));
    let secs = d.samples.len() as f64 / 2.0 / d.sample_rate as f64;
    eprintln!("{label}: {:.1} s at {} Hz, decoded in {:?} — {}", secs, d.sample_rate, t0.elapsed(), p.display());
    assert!(secs > 0.0);
    assert!(d.samples.iter().any(|&x| x.abs() > 0.01), "{label}: not silent");
}

#[test]
fn decode_each_library_format() {
    if library().is_none() {
        eprintln!("no music library here; skipping");
        return;
    }
    for ext in ["mp3", "aiff", "aif", "wav"] {
        if let Some(p) = find(ext, 1).first() {
            check(p, ext);
        }
    }
    let m4as = find("m4a", 400);
    let mut seen = std::collections::HashSet::new();
    for p in &m4as {
        if let Some(c) = m4a_codec(p) {
            if seen.insert(c.clone()) {
                check(p, &format!("m4a/{c}"));
            }
        }
        if seen.len() == 2 {
            break;
        }
    }
    assert_eq!(seen.len(), 2, "found both AAC and ALAC m4a files");
}

#[test]
fn resampled_load_has_right_duration() {
    let Some(p) = find("mp3", 1).into_iter().next() else { return };
    let a = decode_file(&p).unwrap();
    let native = a.samples.len() as f64 / 2.0 / a.sample_rate as f64;
    let other = if a.sample_rate == 48000 { 44100 } else { 48000 };
    let t = load_track(&p, other, Some(124.0)).unwrap();
    assert!((t.duration() - native).abs() < 0.05, "{} vs {native}", t.duration());
    assert_eq!(t.waveform.len() % 3, 0);
    let bins = t.waveform.len() / 3;
    assert!((bins as f64 - native * 150.0).abs() < 3.0);
    assert!(t.beat_offset >= 0.0 && t.beat_offset < 60.0 / 124.0);
}

#[test]
fn engine_null_output_end_to_end() {
    let Some(p) = find("mp3", 1).into_iter().next() else { return };
    let e = Engine::new(OutputConfig::null(48000)).unwrap();
    assert_eq!(e.sample_rate(), 48000);
    e.load(0, p.to_str().unwrap(), Some(122.0)).unwrap();
    let st = e.state();
    assert_eq!(st.decks[0].status, "loading");
    let t0 = Instant::now();
    loop {
        let st = e.state();
        if st.decks[0].status == "ready" {
            break;
        }
        assert_ne!(st.decks[0].status, "error", "{:?}", st.decks[0].error);
        assert!(t0.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
    }
    e.command_json(r#"{"type":"play","deck":0}"#).unwrap();
    e.command(Command::Pfl { deck: 0, on: true }).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let st = e.state();
    assert!(st.decks[0].playing);
    assert!(st.decks[0].position > 0.2, "position {}", st.decks[0].position);
    assert!(st.decks[0].duration > 0.0);
    assert_eq!(st.decks[0].bpm, Some(122.0));
    assert!(st.levels.master[0] > 0.0 || st.levels.cue[0] > 0.0);
    let w = e.waveform(0).to_bytes();
    assert_eq!(u32::from_le_bytes([w[0], w[1], w[2], w[3]]), 150);
    assert!(w.len() > 4 + 3 * 150);
    // MIDI through the engine shows up in the log.
    e.midi_in(&[0x91, 0x0C, 0x7F]);
    std::thread::sleep(Duration::from_millis(50));
    let js: serde_json::Value = serde_json::from_str(&e.state_json()).unwrap();
    assert_eq!(js["decks"][0]["pfl"], false);
    assert_eq!(js["midi"]["recent"][0]["bytes"], "91 0C 7F");
    assert_eq!(js["midi"]["recent"][0]["command"]["type"], "pfl");
    assert_eq!(js["decks"][0]["status"], "ready");
    assert!(js["decks"][1]["hotcues"].as_array().unwrap().iter().all(|v| v.is_null()));
    // Bad commands are rejected with a message.
    assert!(e.command_json(&format!(r#"{{"type":"play","deck":{}}}"#, perform_engine::command::DECKS)).is_err());
    assert!(e.command_json(r#"{"type":"warp"}"#).is_err());
    // Load error is reported.
    e.load(1, "/nonexistent/file.mp3", None).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let st = e.state();
    assert_eq!(st.decks[1].status, "error");
    assert!(st.decks[1].error.is_some());
    e.command(Command::Eject { deck: 0 }).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(e.state().decks[0].status, "empty");
}

/// No FLAC in the library: encode a generated tone with ffmpeg (if installed) into the cargo
/// target tmp dir and decode it.
#[test]
fn decode_flac() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let wav = dir.join("tone.wav");
    let flac = dir.join("tone.flac");
    let sr = 44100u32;
    let n = sr as usize * 2;
    let mut f = Vec::new();
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + n as u32 * 4).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&2u16.to_le_bytes());
    f.extend_from_slice(&sr.to_le_bytes());
    f.extend_from_slice(&(sr * 4).to_le_bytes());
    f.extend_from_slice(&4u16.to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&(n as u32 * 4).to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 * 440.0 * std::f64::consts::TAU / sr as f64).sin() * 16000.0) as i16;
        f.extend_from_slice(&s.to_le_bytes());
        f.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(&wav, f).unwrap();
    let ok = Proc::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(&wav)
        .arg(&flac)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("ffmpeg not available; skipping FLAC");
        return;
    }
    for p in [&wav, &flac] {
        let d = decode_file(p).unwrap();
        let secs = d.samples.len() as f64 / 2.0 / d.sample_rate as f64;
        assert!((secs - 2.0).abs() < 0.01, "{}: {secs}", p.display());
    }
}
