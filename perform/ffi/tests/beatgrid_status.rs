//! [beatlab] `beatgrid.tracker` / `beatgrid.why` through sc_call (feature `core`). One test: it sets
//! `SUMMIT_MODELS` (process-wide), so nothing else may run in this binary.
#![cfg(feature = "core")]

use std::ffi::{CStr, CString};

use perform_ffi::core_db::*;
use perform_ffi::pe_string_free;

unsafe fn call(h: *const SCCore, m: &str, p: &str) -> serde_json::Value {
    let m = CString::new(m).unwrap();
    let p = CString::new(p).unwrap();
    let s = sc_call(h, m.as_ptr(), p.as_ptr());
    assert!(!s.is_null());
    let v = serde_json::from_str(CStr::from_ptr(s).to_str().unwrap()).unwrap();
    pe_string_free(s);
    v
}

fn state(db: &std::path::Path) -> Vec<(i64, String, i64)> {
    let side = summit_core::Db::open(db).unwrap();
    side.read(|c| {
        let mut st = c.prepare("SELECT track_id, status, version FROM analysis_state WHERE kind = 'beatgrid' ORDER BY track_id")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<_>, _>>()?;
        Ok(v)
    })
    .unwrap()
}

#[test]
fn tracker_status_and_why() {
    let dir = std::env::temp_dir().join(format!("sc-ffi-beatgrid-{}", std::process::id()));
    let models = dir.join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::env::set_var("SUMMIT_MODELS", &models);
    let model = models.join("beat_this_small0.onnx");
    let db = dir.join("core.db");
    let path = CString::new(db.to_str().unwrap()).unwrap();
    unsafe {
        // No model file: the DSP tracker, and the status says so with the path it looked at.
        let h = sc_open(path.as_ptr());
        assert!(!h.is_null());
        let st = call(h, "beatgrid.tracker", "{}");
        assert_eq!(st["ok"]["tracker"], "dsp");
        assert_eq!(st["ok"]["model_present"], false);
        assert_eq!(st["ok"]["restart_needed"], false);
        assert_eq!(st["ok"]["model_path"], model.to_str().unwrap());

        // No blob: null, not an error. Missing params: an error.
        assert!(call(h, "beatgrid.why", r#"{"id": 1}"#)["ok"]["why"].is_null());
        assert!(call(h, "beatgrid.why", "{}")["error"].is_string());

        // A stored blob comes back as JSON, by row id and by uid.
        let side = summit_core::Db::open(&db).unwrap();
        side.write(|c| {
            c.execute("INSERT INTO tracks (id, uid, added_at, updated_at) VALUES (7, 'abc', 1, 1)", ())?;
            c.execute(
                "INSERT INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (7, 'beatgrid_why', 'json', ?, 2, 5)",
                [br#"{"path":"sbt","klass":"machine_tight","static":{"bpm":128.0,"first_beat_ms":10.0,"confidence":0.97}}"#.to_vec()],
            )?;
            Ok(())
        })
        .unwrap();
        drop(side);
        for p in [r#"{"id": 7}"#, r#"{"uid": "abc"}"#] {
            let w = call(h, "beatgrid.why", p);
            assert_eq!(w["ok"]["why"]["path"], "sbt", "{p}");
            assert_eq!(w["ok"]["why"]["static"]["confidence"], 0.97);
            assert_eq!(w["ok"]["analyzer_version"], 2);
        }
        assert!(call(h, "beatgrid.why", r#"{"uid": "other"}"#)["ok"]["why"].is_null());

        // The model arrives while the app is open: still the DSP tracker until the next open, and the status says so.
        std::fs::write(&model, b"not a real model; only its presence is checked here").unwrap();
        let st = call(h, "beatgrid.tracker", "{}");
        assert_eq!(st["ok"]["tracker"], "dsp");
        assert_eq!(st["ok"]["model_present"], true);
        assert_eq!(st["ok"]["restart_needed"], true);
        // A grid the basic tracker finished (version 2) and one that failed, each with a playable file.
        let side = summit_core::Db::open(&db).unwrap();
        side.write(|c| {
            c.execute("INSERT INTO tracks (id, uid, added_at, updated_at) VALUES (8, 'def', 1, 1)", ())?;
            for id in [7, 8] {
                c.execute(
                    "INSERT INTO files (id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (?1, ?2, ?2, 1, 1, 'ok', 1, 1)",
                    (id, format!("/nowhere/{id}.wav")),
                )?;
                c.execute("UPDATE tracks SET file_id = ?1 WHERE id = ?1", [id])?;
            }
            c.execute("INSERT INTO analysis_state (track_id, kind, version, status) VALUES (7, 'beatgrid', 2, 'done'), (8, 'beatgrid', 0, 'failed')", ())?;
            Ok(())
        })
        .unwrap();
        drop(side);
        // The basic tracker is registered: queue_missing leaves finished grids alone.
        call(h, "analysis.queue_missing", "{}");
        assert_eq!(state(&db), vec![(7, "done".to_string(), 2), (8, "failed".to_string(), 0)]);
        sc_close(h);

        // Opened with the model in place: the Summit Beat Tracker.
        let h = sc_open(path.as_ptr());
        let st = call(h, "beatgrid.tracker", "{}");
        assert_eq!(st["ok"]["tracker"], "sbt");
        assert_eq!(st["ok"]["restart_needed"], false);
        // ... and queue_missing now also queues the basic tracker's finished grids: not for another kind's call,
        // and never a failed one.
        call(h, "analysis.queue_missing", r#"{"kinds": ["loudness"]}"#);
        assert_eq!(state(&db)[0], (7, "done".to_string(), 2));
        call(h, "analysis.queue_missing", "{}");
        assert_eq!(state(&db), vec![(7, "queued".to_string(), 2), (8, "failed".to_string(), 0)]);
        sc_close(h);
    }
    let _ = std::fs::remove_dir_all(dir);
}
