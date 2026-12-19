//! [secml] The structure-model pass end to end the way the app runs it (the provider `sc_open` registers:
//! stems from the cache or separated in memory, All-In-One, decode onto the bar lines), and the fallback when
//! the model is not installed.
//!
//! The end-to-end test needs a track, the model and the stem separator, so it is `#[ignore]`d:
//!   SUMMIT_SECTIONS_TEST_FILE=/path/to/track SUMMIT_SECTIONS_TEST_BPM=120 \
//!     cargo test --release -p perform_ffi --features core --test sections_model -- --ignored --nocapture
#![cfg(all(feature = "core", feature = "stems"))]

use std::path::Path;

use summit_analysis::sections::segment::{Algo, Options};
use summit_analysis::{decode_file, sections, sections_ml, PcmView};

#[test]
fn a_missing_model_falls_back_to_the_analysis() {
    // a models folder with nothing in it
    let dir = std::env::temp_dir().join(format!("summit-secml-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_MODELS", &dir);
    std::env::set_var("SUMMIT_STEMS_NO_DOWNLOAD", "1");
    std::env::set_var("SUMMIT_SECTIONS_ALGO", "auto");
    perform_ffi::sections_model::register(&serde_json::Value::Null);
    let st = perform_ffi::sections_model::status(None);
    assert_eq!(st["algo"], "auto", "{st}");
    assert_eq!(st["uses_model"], false, "{st}");
    assert_eq!(st["model_present"], false, "{st}");

    // the lighting analysis' path: the fused analysis runs, the report says why the model did not
    let (pcm, bpm, off) = sections::synth_track(22_050);
    let view = PcmView { sample_rate: 22_050, channels: 1, samples: &pcm };
    let fetched = sections_ml::fetch(Algo::Auto, Some(Path::new("/nonexistent.flac")), view);
    let why = fetched.as_ref().err().expect("no model, no frames");
    assert!(why.why.contains("not installed"), "{}", why.why);
    assert!(!why.later);
    let mut a = sections::analyse_with(&pcm, 1, 22_050, bpm, off, false, &Options { algo: Some(Algo::Auto), model: fetched.as_ref().ok(), ..Default::default() });
    let rep = a.fused.as_mut().expect("the fusion's report");
    rep.without_model(why);
    assert!(!rep.model_used);
    assert_eq!(rep.algo, "analysis");
    assert!(rep.model_note.contains("not installed"));
    assert!(a.sections.len() >= 3, "{:?}", a.sections);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn end_to_end_on_a_track() {
    let Some(file) = std::env::var_os("SUMMIT_SECTIONS_TEST_FILE") else { return };
    let bpm: f64 = std::env::var("SUMMIT_SECTIONS_TEST_BPM").ok().and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let off: f64 = std::env::var("SUMMIT_SECTIONS_TEST_OFFSET").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    std::env::set_var("SUMMIT_SECTIONS_ALGO", "auto");
    perform_ffi::sections_model::register(&serde_json::Value::Null);
    eprintln!("status: {}", perform_ffi::sections_model::status(None));
    let pcm = decode_file(Path::new(&file), None).expect("decode");
    let view = PcmView { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: &pcm.samples };
    // the library queue's policy: prepared stems only
    let cached = sections_ml::fetch(Algo::Auto, Some(Path::new(&file)), view);
    eprintln!("prepared stems only: {}", cached.as_ref().map(|m| m.stems_source.clone()).unwrap_or_else(|u| format!("{} (later: {})", u.why, u.later)));
    // a deck load / a show: may separate
    let t = std::time::Instant::now();
    let m = sections_ml::with_stems(sections_ml::Stems::Separate, || sections_ml::fetch(Algo::Auto, Some(Path::new(&file)), view)).unwrap_or_else(|u| panic!("{}", u.why));
    let a = sections::analyse_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, bpm, off, false, &Options { algo: Some(Algo::Auto), model: Some(&m), ..Default::default() });
    let rep = a.fused.as_ref().expect("report");
    eprintln!("{:.1} s: {} ({}), stems {} {:.1} s, model {:.1} s, form {:?}, confidence {:.2}, agreement {:.2}", t.elapsed().as_secs_f64(), rep.algo, rep.model, rep.stems_source, rep.stems_ms / 1e3, rep.model_ms / 1e3, rep.form, rep.confidence, rep.agreement);
    for (s, w) in a.sections.iter().zip(&rep.sections) {
        eprintln!("  {:7.2} s  {:8} by {:8} {:3.0}%  [{}]  {}", s.start, s.kind.as_str(), w.method.as_str(), w.confidence * 100.0, w.votes, s.reason);
    }
    assert!(rep.model_used, "{}", rep.model_note);
    assert_eq!(a.sections.len(), rep.sections.len());
    assert!(a.sections.len() >= 3);
}
