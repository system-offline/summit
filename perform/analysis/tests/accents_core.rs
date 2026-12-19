//! Accent markers through the core's job queue and `accents.get` (perform/ACCENTS.md): lazy per
//! track, stored as the `accents` blob, phase re-derived against the grid on every read.
#![cfg(feature = "core")]

use serde_json::json;
use summit_analysis::accents::synth::{synth_accent_track, SYNTH_SR};
use summit_analysis::core_adapter::{self, accents_get, accents_kinds};
use summit_core::{library, Core};

fn write_wav_mono(path: &std::path::Path, pcm: &[f32], sr: u32) {
    let n = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 30000.0) as i16).to_le_bytes());
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

fn states(core: &Core, kind: &str) -> Vec<(i64, String)> {
    core.db
        .read(|c| {
            let mut st = c.prepare("SELECT track_id, status FROM analysis_state WHERE kind = ? ORDER BY track_id")?;
            let v = st.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap()
}

#[test]
fn accents_are_lazy_stored_and_follow_the_grid() {
    let dir = tempfile::tempdir().unwrap();
    let (pcm, truth) = synth_accent_track();
    write_wav_mono(&dir.path().join("m/Synth/Accents.wav"), &pcm, SYNTH_SR);
    write_wav_mono(&dir.path().join("m/Synth/Other.wav"), &pcm[..SYNTH_SR as usize * 30], SYNTH_SR);
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    core_adapter::register_all(&core.analysis, Default::default());
    let ids: Vec<(i64, String)> = core
        .db
        .read(|c| {
            let mut st = c.prepare("SELECT t.id, f.path FROM tracks t JOIN files f ON f.id = t.file_id ORDER BY t.id")?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap();
    let t = ids.iter().find(|x| x.1.ends_with("Accents.wav")).unwrap().0;

    // the taxonomy
    let kinds = accents_kinds();
    let kinds = kinds.as_array().unwrap();
    assert!(kinds.len() >= 25);
    assert!(kinds.iter().any(|k| k["kind"] == "synth_stab" && k["implemented"] == true && k["color"].as_str().unwrap().starts_with('#')));

    // queueing what's missing never queues accents (no bulk run of the library)
    summit_core::api::call(&core, "analysis.queue_missing", &json!({})).unwrap();
    assert!(states(&core, "accents").is_empty());
    core.analysis.run_until_empty().unwrap();
    assert!(states(&core, "accents").is_empty());

    // peeking does not compute
    let r = accents_get(&core.db, &core.analysis, &json!({"id": t, "compute": false})).unwrap();
    assert_eq!(r["status"], "missing");
    assert!(r["accents"].is_null());

    // the first real get analyses this one track and stores the blob
    let r = accents_get(&core.db, &core.analysis, &json!({"id": t})).unwrap();
    assert_eq!(r["status"], "computed", "{r}");
    assert_eq!(r["analyzer_version"], summit_analysis::accents::ACCENTS_VERSION);
    let acc: summit_analysis::accents::Accents = serde_json::from_value(r["accents"].clone()).unwrap();
    assert_eq!(acc.grid.source, "active");
    assert!((acc.grid.bpm - 120.0).abs() < 0.5, "{:?}", acc.grid);
    let stabs: Vec<_> = acc.accents.iter().filter(|a| a.kind == "synth_stab" && a.group.as_deref() == Some("A")).collect();
    assert!(stabs.len() >= truth.stabs.len() - 1, "{} stabs", stabs.len());
    // off the beat on the analysed grid, whichever beat it called the downbeat
    assert!(stabs.iter().all(|s| s.offbeat && (s.beat_phase - 0.75).abs() < 0.06), "{:?}", stabs.iter().map(|s| s.beat_phase).collect::<Vec<_>>());
    assert!(acc.summary.line.starts_with("Signature: off-beat synth stab ×"), "{}", acc.summary.line);
    // sections were stored by the structure analyzer: every accent has one
    assert!(acc.accents.iter().all(|a| a.section_idx >= 0));
    assert_eq!(states(&core, "accents"), vec![(t, "done".to_string())]);

    // a second get reads the stored blob
    let r2 = accents_get(&core.db, &core.analysis, &json!({"id": t})).unwrap();
    assert_eq!(r2["status"], "done");
    assert_eq!(r2["accents"]["accents"], r["accents"]["accents"]);

    // the user moves the grid by a quarter beat: the same accents, now on phase 0.5, with no re-analysis
    let grids = core.db.read(|c| library::grids(c, t)).unwrap();
    let g = grids.iter().find(|g| g.source == "analyzed").unwrap();
    let moved = core_adapter::edit_core_grid(g, false, |b| summit_analysis::grid_shift(b, 0.125));
    core.db.write(|c| library::put_grid(c, t, "user", &moved)).unwrap();
    let r3 = accents_get(&core.db, &core.analysis, &json!({"id": t, "compute": false})).unwrap();
    assert_eq!(r3["status"], "done");
    let acc3: summit_analysis::accents::Accents = serde_json::from_value(r3["accents"].clone()).unwrap();
    let s3 = acc3.accents.iter().find(|a| a.kind == "synth_stab").unwrap();
    assert!((s3.beat_phase - 0.5).abs() < 0.06, "phase {}", s3.beat_phase);
    assert_eq!(acc3.accents.len(), acc.accents.len());
    assert_eq!(acc3.accents[0].t_ms, acc.accents[0].t_ms);

    // by uid, and errors
    let uid: String = core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks WHERE id = ?", [t], |r| r.get(0))?)).unwrap();
    assert_eq!(accents_get(&core.db, &core.analysis, &json!({"uid": uid, "compute": false})).unwrap()["status"], "done");
    assert!(accents_get(&core.db, &core.analysis, &json!({})).is_err());
    assert!(accents_get(&core.db, &core.analysis, &json!({"uid": "nope"})).is_err());
}
