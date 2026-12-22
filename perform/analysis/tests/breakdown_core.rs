//! The song breakdown through the core's job queue and `breakdown.get` (perform/BREAKDOWN.md): lazy, stored, and
//! made again when the grid or the sections it stands on have changed.
#![cfg(feature = "core")]

use serde_json::json;
use summit_analysis::breakdown::Breakdown;
use summit_analysis::core_adapter::{self, breakdown_get};
use summit_analysis::sections::{synth_arrangement, SynthPart::*};
use summit_core::{library, Core};

const SR: u32 = 22050;

fn write_wav(path: &std::path::Path, pcm: &[f32]) {
    let n = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&SR.to_le_bytes());
    b.extend_from_slice(&(SR * 4).to_le_bytes());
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

#[test]
fn breakdowns_are_lazy_stored_and_follow_the_grid() {
    let dir = tempfile::tempdir().unwrap();
    let (pcm, _, _) = synth_arrangement(SR, &[(Hats(1.0), 32), (Groove, 64), (Build, 32), (Drop, 64), (Hats(1.0), 32)]);
    write_wav(&dir.path().join("m/Synth/Club.wav"), &pcm);
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    core_adapter::register_all(&core.analysis, Default::default());
    let get = |p: serde_json::Value| breakdown_get(&core.db, &core.analysis, &p).unwrap();

    // never made in bulk
    summit_core::api::call(&core, "analysis.queue_missing", &json!({})).unwrap();
    core.analysis.run_until_empty().unwrap();
    assert_eq!(get(json!({"id": 1, "compute": false}))["status"], "missing");

    // made when asked for, then served from the database
    let r = get(json!({"id": 1}));
    assert_eq!(r["status"], "computed", "{r}");
    let b: Breakdown = serde_json::from_value(r["breakdown"].clone()).unwrap();
    assert!(b.bars.len() >= 55 && !b.moments.is_empty(), "{b:?}");
    let again = get(json!({"id": 1, "compute": false}));
    assert_eq!((again["status"].as_str(), &again["breakdown"]), (Some("done"), &r["breakdown"]));

    // the user moves the grid by a beat: the stored one no longer fits, and the next one sits on the new bar lines
    let grids = core.db.read(|c| library::grids(c, 1)).unwrap();
    let g = grids.iter().find(|g| g.source == "analyzed").unwrap();
    let moved = core_adapter::edit_core_grid(g, false, |b| summit_analysis::grid_shift(b, 0.2));
    core.db.write(|c| library::put_grid(c, 1, "user", &moved)).unwrap();
    assert_eq!(get(json!({"id": 1, "compute": false}))["status"], "missing");
    let m = get(json!({"id": 1}));
    assert_eq!(m["status"], "computed", "{m}");
    let m: Breakdown = serde_json::from_value(m["breakdown"].clone()).unwrap();
    let period = 240.0 / b.bpm;
    let d = (m.bars[2].t - b.bars[2].t).rem_euclid(period);
    assert!((d - 0.2).abs() < 0.03, "bars moved by {d}");

    assert!(breakdown_get(&core.db, &core.analysis, &json!({})).is_err());
    assert!(breakdown_get(&core.db, &core.analysis, &json!({"uid": "nope"})).is_err());
}
