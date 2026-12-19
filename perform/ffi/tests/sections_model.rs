//! [secml] The structure-model pass end to end the way the app runs it (the provider `sc_open` registers:
//! stems from the cache or separated in memory, All-In-One, decode onto the bar lines), and the fallback when
//! the model is not installed.
//!
//! The end-to-end test needs a track, the model and the stem separator, so it is `#[ignore]`d:
//!   SUMMIT_SECTIONS_TEST_FILE=/path/to/track SUMMIT_SECTIONS_TEST_BPM=120 \
//!     cargo test --release -p perform_ffi --features core --test sections_model -- --ignored --nocapture
#![cfg(all(feature = "core", feature = "stems"))]

use std::path::Path;

use summit_analysis::{decode_file, sections, sections_ml, PcmView};

#[test]
fn a_missing_model_falls_back_to_the_analysis() {
    // a models folder with nothing in it
    let dir = std::env::temp_dir().join(format!("summit-secml-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_MODELS", &dir);
    std::env::set_var("SUMMIT_STEMS_NO_DOWNLOAD", "1");
    std::env::set_var("SUMMIT_SECTIONS_ALGO", "ml");
    perform_ffi::sections_model::register(&serde_json::Value::Null);
    let st = perform_ffi::sections_model::status();
    assert_eq!(st["active"], "dsp", "{st}");
    assert_eq!(st["model_present"], false, "{st}");

    let (pcm, bpm, off) = sections::synth_track(22_050);
    let mut a = sections::analyse_channels(&pcm, 1, 22_050, bpm, off);
    let before = a.sections.clone();
    let rep = sections_ml::refine(&mut a, Path::new("/nonexistent.flac"), PcmView { sample_rate: 22_050, channels: 1, samples: &pcm }).expect("a report when the model is chosen");
    assert_eq!(rep.algo, "dsp");
    assert!(!rep.fallback.is_empty());
    assert_eq!(a.sections, before, "the analysis' own sections stay");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn end_to_end_on_a_track() {
    let Some(file) = std::env::var_os("SUMMIT_SECTIONS_TEST_FILE") else { return };
    let bpm: f64 = std::env::var("SUMMIT_SECTIONS_TEST_BPM").ok().and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let off: f64 = std::env::var("SUMMIT_SECTIONS_TEST_OFFSET").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    std::env::set_var("SUMMIT_SECTIONS_ALGO", "ml");
    perform_ffi::sections_model::register(&serde_json::Value::Null);
    eprintln!("status: {}", perform_ffi::sections_model::status());
    let pcm = decode_file(Path::new(&file), None).expect("decode");
    let mut a = sections::analyse_channels(&pcm.samples, pcm.channels as usize, pcm.sample_rate, bpm, off);
    let t = std::time::Instant::now();
    let rep = sections_ml::refine(&mut a, Path::new(&file), PcmView { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: &pcm.samples }).expect("report");
    eprintln!("{:.1} s: algo {} ({}), stems {} {:.1} s, model {:.1} s, confidence {:.2} {}", t.elapsed().as_secs_f64(), rep.algo, rep.model, rep.stems_source, rep.stems_ms / 1e3, rep.model_ms / 1e3, rep.confidence, rep.fallback);
    for s in &a.sections {
        eprintln!("  {:7.2} s  {:8} {}", s.start, s.kind.as_str(), s.reason);
    }
    assert_eq!(rep.algo, "ml", "{}", rep.fallback);
    assert!(a.sections.len() >= 3);
}
