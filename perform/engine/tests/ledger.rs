//! [fidelity] The fidelity ledger from engine state: stretch / key shift / SRC reporting, the live
//! meters through the real mixer, and the meters' CPU cost.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use perform_engine::core::Msg;
use perform_engine::fidelity::Kind;
use perform_engine::track::{Decoded, Track};
use perform_engine::{Command, Engine, OutputConfig};

#[test]
fn bs1770_table_matches_the_analysis_crate() {
    assert_eq!(perform_engine::meter::BS1770_TP, summit_analysis::fidelity::BS1770_TP);
}

#[test]
fn analysis_json_reads_as_source_facts() {
    let s = summit_analysis::fidelity::SourceFidelity {
        codec: "mp3".into(),
        label_kbps: Some(320),
        cutoff_hz: Some(16_000.0),
        sample_rate: 44_100,
        ..Default::default()
    };
    let j = serde_json::to_string(&s).unwrap();
    let f: perform_engine::fidelity::SourceFacts = serde_json::from_str(&j).unwrap();
    assert_eq!(f.label_kbps, Some(320));
    assert_eq!(f.cutoff_hz, Some(16_000.0));
}

fn wait_ready(e: &Engine, deck: usize) {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        let l = e.fidelity(None);
        if l.decks[deck].loaded {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("deck {deck} did not load");
}

#[test]
fn stretch_key_and_src_from_engine_state() {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    // a 44.1 kHz "file": converted to 48 kHz at load
    let n = 44_100 * 4;
    let samples: Vec<f32> = (0..n).flat_map(|i| {
        let v = 0.25 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin();
        [v, v]
    }).collect();
    let t = Track::from_decoded(Decoded { samples, sample_rate: 44_100, damaged: 0.0 }, SR, Some(120.0)).unwrap();
    e.load_track(0, t, "a").unwrap();
    e.load_track(1, Track::from_samples(sine(440.0, 4.0, 0.25), SR, Some(120.0)), "b").unwrap();
    wait_ready(&e, 0);
    wait_ready(&e, 1);
    // deck A: keylock, +8 % (range 16), key shift −1.25 st; deck B: varispeed −3 % (default ±6 %)
    for c in [
        Command::PitchRange { deck: 0, percent: 16.0 },
        Command::Keylock { deck: 0, on: true },
        Command::Pitch { deck: 0, value: 0.5 },
        Command::KeyShift { deck: 0, semitones: -1.25 },
        Command::Pitch { deck: 1, value: -0.5 },
        Command::Play { deck: 0 },
        Command::Play { deck: 1 },
    ] {
        e.command(c).unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    let l = e.fidelity(None);
    let a = &l.decks[0];
    assert_eq!(a.file_rate, 44_100);
    let st = a.items.iter().find(|i| i.kind == Kind::Stretch).expect("stretch line");
    assert!((st.value - 8.0).abs() < 0.05, "{st:?}");
    assert_eq!(st.text.as_deref(), Some(perform_engine::fidelity::ALGO_STRETCH));
    let ks = a.items.iter().find(|i| i.kind == Kind::KeyShift).expect("key shift line");
    assert!((ks.value + 1.25).abs() < 1e-9);
    let src = a.items.iter().find(|i| i.kind == Kind::FileSrc).expect("file SRC line");
    assert_eq!((src.value, src.a), (44_100.0, Some(48_000.0)));
    assert_eq!(a.items[0].kind, Kind::Stretch, "largest first: {:?}", a.items);
    assert_eq!(a.level, "red"); // 0.7 × (0.08 + 0.8)
    let b = &l.decks[1];
    let vs = b.items.iter().find(|i| i.kind == Kind::Varispeed).expect("varispeed line");
    assert!((vs.value + 3.0).abs() < 0.05, "{vs:?}");
    assert!((vs.a.unwrap() - 12.0 * 0.97f64.log2()).abs() < 0.01);
    assert_eq!(b.level, "info");
    assert!(b.items.iter().all(|i| i.kind != Kind::FileSrc));
    // null output: no device, so no output SRC line
    assert!(l.master.items.iter().all(|i| i.kind != Kind::OutputSrc));
    assert_eq!(l.master.engine_rate, SR);
    // source facts for this load join the deck's list; a stale gen is ignored
    e.set_source_fidelity(0, 0, r#"{"codec":"mp3","label_kbps":320,"bitrate_kbps":320.0,"sample_rate":44100,"cutoff_hz":16000.0,"cutoff_drop_db":40.0}"#).unwrap();
    assert!(e.fidelity(None).decks[0].source.is_none());
    let gen = e.frame().load_gen[0];
    e.set_source_fidelity(0, gen, r#"{"codec":"mp3","label_kbps":320,"bitrate_kbps":320.0,"sample_rate":44100,"cutoff_hz":16000.0,"cutoff_drop_db":40.0,"transcode":"320 kbps label, content stops at 16.0 kHz"}"#).unwrap();
    let a = e.fidelity(None).decks[0].clone();
    assert_eq!(a.items[0].kind, Kind::SourceCutoff, "{:?}", a.items);
    assert_eq!(a.level, "red");
    // the ledger serialises (the FFI's JSON)
    let j = serde_json::to_value(e.fidelity(None)).unwrap();
    assert_eq!(j["decks"][0]["items"][0]["kind"], "source_cutoff");
}

#[test]
fn master_meters_through_the_mixer() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    // two hot decks summed: +3 dB over each → over 0 dBTP on the master
    for d in 0..2u8 {
        let t = Arc::new(Track::from_samples(sine(1000.0 + d as f64 * 3.0, 10.0, 0.8), SR, None));
        h.send(Msg::Load { deck: d, track: t, gen: 1 }).unwrap();
        h.command(Command::Volume { deck: d, value: 1.0 }).unwrap();
        h.command(Command::Play { deck: d }).unwrap();
    }
    let mut out = vec![0f32; 2 * 512];
    for _ in 0..(SR as usize * 4 / 512) {
        c.render(&mut out);
    }
    let m = h.snapshot().meters;
    assert!(m.on);
    assert!((m.tp_10s[0] - 20.0 * 0.8f32.log10()).abs() < 0.3, "deck A {}", m.tp_10s[0]);
    assert!(m.tp_10s[perform_engine::meter::MASTER] > 0.0, "master {}", m.tp_10s[perform_engine::meter::MASTER]);
    assert!(m.overs_60s[perform_engine::meter::MASTER] > 0);
    assert!(m.limiter_events_60s > 0, "the soft clip engaged");
    assert!(m.lufs_s > -6.0 && m.lufs_s < 6.0, "{}", m.lufs_s);
}

/// CPU cost of the meters: four decks playing, render 20 s offline with meters on and off. Prints ns per
/// frame (run with --nocapture); asserts only that the meters stay under 3 % of a 48 kHz real-time
/// budget on this machine.
#[test]
fn meter_cpu_cost() {
    let run = |meters: bool| -> f64 {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        c.set_meters(meters);
        for d in 0..4u8 {
            let t = Arc::new(Track::from_samples(sine(220.0 * (d + 1) as f64, 30.0, 0.2), SR, None));
            h.send(Msg::Load { deck: d, track: t, gen: 1 }).unwrap();
            h.command(Command::Play { deck: d }).unwrap();
        }
        let mut out = vec![0f32; 2 * 256];
        for _ in 0..50 {
            c.render(&mut out);
        }
        let frames = SR as usize * 20;
        let t0 = Instant::now();
        for _ in 0..frames / 256 {
            c.render(&mut out);
        }
        t0.elapsed().as_secs_f64() * 1e9 / frames as f64
    };
    let mut on = f64::MAX;
    let mut off = f64::MAX;
    for _ in 0..3 {
        off = off.min(run(false));
        on = on.min(run(true));
    }
    let budget_ns = 1e9 / SR as f64;
    let cost = (on - off).max(0.0);
    println!(
        "meters: {:.1} ns/frame with, {:.1} without → {:.1} ns/frame = {:.2} % of one core at 48 kHz (render {:.2} % → {:.2} %)",
        on, off, cost, 100.0 * cost / budget_ns, 100.0 * off / budget_ns, 100.0 * on / budget_ns
    );
    if cfg!(debug_assertions) {
        return; // the timing bound only means something optimised
    }
    assert!(cost / budget_ns < 0.03, "meters cost {:.2} % of real time", 100.0 * cost / budget_ns);
}
