//! Auto cues through the core's job queue: placed on first analysis, stored as `analyzed`, never
//! replacing the user's cues, and accepted / cleared / regenerated through the JSON methods.
#![cfg(feature = "core")]

use serde_json::json;
use summit_analysis::sections::synth_track;
use summit_core::library::{self, Cue};
use summit_core::{api, Core};

fn write_wav(path: &std::path::Path, pcm: &[f32], sr: u32) {
    let n = pcm.len() as u32; // interleaved stereo samples
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 30000.0) as i16).to_le_bytes());
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

fn setup() -> (tempfile::TempDir, Core, i64, f64, f64) {
    let dir = tempfile::tempdir().unwrap();
    let sr = 22050;
    let (pcm, bpm, offset) = synth_track(sr);
    write_wav(&dir.path().join("m/Synth/Build.wav"), &pcm, sr);
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    summit_analysis::core_adapter::register_all(&core.analysis, Default::default());
    (dir, core, 1, bpm, offset)
}

fn cues(core: &Core, t: i64) -> Vec<Cue> {
    core.db.read(|c| library::cues(c, t)).unwrap()
}

#[test]
fn first_analysis_places_auto_cues_and_sections() {
    let (_d, core, t, bpm, offset) = setup();
    core.analysis.enqueue(&[], &[], 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    let cs = cues(&core, t);
    assert!(!cs.is_empty());
    assert!(cs.iter().all(|c| c.source == "analyzed" && c.name.is_some() && c.color.is_some()), "{cs:#?}");
    let bar = 4.0 * 60.0 / bpm;
    let load = cs.iter().find(|c| c.kind == "load").expect("load cue");
    // the analysed grid's first downbeat may sit a beat or two off on a synthetic track; it's a beat
    let beat = 60.0 / bpm;
    let k = ((load.start_ms / 1000.0 - offset) / beat).round();
    assert!((load.start_ms / 1000.0 - offset - k * beat).abs() < 0.03, "load {}", load.start_ms);
    let drop = cs.iter().find(|c| c.kind == "hot" && c.name.as_deref() == Some("Drop 1")).expect("drop 1");
    // Drop 1 where the kick and bass enter (bar 16, see cues.rs's synthetic test); the drop after the build is Drop 2
    let segs = core.db.read(|c| library::segments(c, t)).unwrap();
    let why: Vec<&str> = segs.iter().filter_map(|s| s.label.as_deref()).filter(|l| l.contains("Drop 1 at bar")).collect();
    let grids = core.db.read(|c| library::grids(c, t)).unwrap();
    assert!(
        ((drop.start_ms / 1000.0 - offset) / bar - 16.0).abs() <= 1.1,
        "drop at bar {} (scorer: {why:?}; no reason = the scorer had no candidates and the fallback placed it; grids {grids:?})",
        (drop.start_ms / 1000.0 - offset) / bar
    );
    let d2 = cs.iter().find(|c| c.kind == "hot" && c.name.as_deref() == Some("Drop 2")).expect("drop 2");
    assert!(((d2.start_ms / 1000.0 - offset) / bar - 40.0).abs() <= 1.1, "drop 2 at bar {}", (d2.start_ms / 1000.0 - offset) / bar);
    let segs = core.db.read(|c| library::segments(c, t)).unwrap();
    // the "why" of Drop 1 for the editor: on the label of the section it falls in
    let why = segs.iter().find(|s| s.level == "section" && s.label.as_deref().is_some_and(|l| l.contains("Drop 1 at bar "))).expect("drop 1 why");
    assert!(why.start_ms <= drop.start_ms + 1.0 && drop.start_ms < why.end_ms, "{why:?}");
    assert!(segs.iter().any(|s| s.level == "section" && s.kind.as_deref() == Some("drop")));
    assert!(segs.iter().any(|s| s.level == "phrase"));
}

#[test]
fn user_cues_survive_regeneration_and_accept_clear_work() {
    let (_d, core, t, _bpm, _offset) = setup();
    core.analysis.enqueue(&[], &[], 0, false).unwrap();
    core.analysis.run_until_empty().unwrap();
    // the user moves hot cue B and sets their own load cue (as the deck does)
    let mut all = cues(&core, t);
    for c in all.iter_mut() {
        if c.kind == "hot" && c.slot == Some(3) {
            c.start_ms = 12_345.0;
            c.source = "user".into();
            c.name = Some("my D".into());
        }
        if c.kind == "load" {
            c.start_ms = 2_000.0;
            c.source = "user".into();
        }
    }
    core.db.write(|c| library::set_cues(c, t, &all)).unwrap();
    let before_user: Vec<Cue> = cues(&core, t).into_iter().filter(|c| c.source == "user").collect();
    assert_eq!(before_user.len(), 2);

    // regenerate
    let r = api::call(&core, "cues.auto", &json!({"id": t})).unwrap();
    assert_eq!(r["ran"], true);
    let after = cues(&core, t);
    let after_user: Vec<&Cue> = after.iter().filter(|c| c.source == "user").collect();
    assert_eq!(after_user.len(), 2, "user cues kept");
    for u in &before_user {
        assert!(after_user.iter().any(|a| a.kind == u.kind && a.slot == u.slot && a.start_ms == u.start_ms && a.name == u.name));
    }
    assert_eq!(after.iter().filter(|c| c.kind == "load").count(), 1, "no second load cue");
    // auto drop 1 moved to a free slot (F: the synthetic track has no break)
    let d1 = after.iter().find(|c| c.source == "analyzed" && c.name.as_deref() == Some("Drop 1")).unwrap();
    assert_eq!(d1.slot, Some(5));

    // deck round trip: sending the same hot cues back keeps auto cues auto
    let uid: String = core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks WHERE id = ?", [t], |r| r.get(0))?)).unwrap();
    let pc = api::call(&core, "app.cues.get", &json!({"id": uid})).unwrap();
    api::call(&core, "app.cues.put", &json!({"id": uid, "cue_point": pc["cue_point"], "hotcues": pc["hotcues"]})).unwrap();
    let rt = cues(&core, t);
    assert_eq!(rt.iter().filter(|c| c.source == "analyzed").count(), after.iter().filter(|c| c.source == "analyzed").count());

    // accept one (ids change on the deck round trip), clear the rest
    let d1 = rt.iter().find(|c| c.source == "analyzed" && c.name.as_deref() == Some("Drop 1")).unwrap();
    assert_eq!(d1.slot, Some(5));
    let r = api::call(&core, "cues.accept", &json!({"id": t, "ids": [d1.id]})).unwrap();
    assert_eq!(r["accepted"], 1);
    api::call(&core, "cues.clear_auto", &json!({"id": t})).unwrap();
    let left = cues(&core, t);
    assert!(left.iter().all(|c| c.source == "user"));
    assert_eq!(left.len(), 3);

    // re-analysis (forced, all kinds) never touches them
    core.analysis.enqueue(&[], &[], 0, true).unwrap();
    core.analysis.run_until_empty().unwrap();
    let again = cues(&core, t);
    for l in &left {
        assert!(again.iter().any(|a| a.source == "user" && a.kind == l.kind && a.slot == l.slot && a.start_ms == l.start_ms));
    }
}

#[test]
fn grid_edit_methods() {
    use summit_analysis::core_adapter::call;
    let g = json!({"bpm": 120.0, "first_beat_ms": 500.0, "beats_per_bar": 4, "source": "analyzed"});
    let r = call("grid.edit", &json!({"grid": g, "op": "shift", "seconds": 0.01, "duration_s": 10.0})).unwrap();
    assert_eq!(r["grid"]["source"], "user");
    assert!((r["grid"]["first_beat_ms"].as_f64().unwrap() - 510.0).abs() < 1e-6);
    assert!(r["beats"].as_array().unwrap().len() >= 19);
    let r = call("grid.edit", &json!({"grid": g, "op": "double", "duration_s": 10.0})).unwrap();
    assert_eq!(r["grid"]["bpm"], 240.0);
    let r = call("grid.edit", &json!({"grid": g, "op": "add_marker", "at_s": 5.02, "bpm": 125.0, "duration_s": 10.0})).unwrap();
    assert_eq!(r["grid"]["markers"].as_array().unwrap().len(), 2);
    let r2 = call("grid.edit", &json!({"grid": r["grid"], "op": "remove_marker", "index": 1, "duration_s": 10.0})).unwrap();
    assert!(r2["grid"]["markers"].as_array().unwrap().is_empty());
    let bpm = call("grid.tap", &json!({"taps": [0.0, 0.5, 1.0, 1.5, 2.0]})).unwrap();
    assert!((bpm.as_f64().unwrap() - 120.0).abs() < 0.1);
    assert!(call("grid.edit", &json!({"grid": g, "op": "nope"})).is_err());
}
