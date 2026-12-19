//! [accents] `accents.kinds` / `accents.get` through sc_call (feature `core`); the analysis itself is tested
//! in summit_analysis (tests/accents.rs, tests/accents_core.rs).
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

#[test]
fn accents_methods_route() {
    let dir = std::env::temp_dir().join(format!("sc-ffi-accents-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("core.db");
    let path = CString::new(db.to_str().unwrap()).unwrap();
    unsafe {
        let h = sc_open(path.as_ptr());
        assert!(!h.is_null());
        // the taxonomy: at least 25 kinds, at least 8 implemented, each with a colour and a light use
        let k = call(h, "accents.kinds", "{}");
        let kinds = k["ok"].as_array().expect("kinds");
        assert!(kinds.len() >= 25, "{}", kinds.len());
        assert!(kinds.iter().filter(|x| x["implemented"] == true).count() >= 8);
        assert!(kinds.iter().all(|x| x["color"].as_str().is_some_and(|c| c.starts_with('#')) && x["use"].as_str().is_some_and(|u| !u.is_empty())));
        // the analyzer is registered, and queueing what's missing does not include it
        let st = call(h, "analysis.status", "{}");
        assert!(st["ok"]["kinds"].as_array().unwrap().iter().any(|x| x == "accents"), "{st}");
        // errors: missing params, unknown track
        assert!(call(h, "accents.get", "{}")["error"].is_string());
        assert!(call(h, "accents.get", r#"{"uid": "nope"}"#)["error"].is_string());
        // a track without a playable file: peeking says missing; computing reports the failure, not a crash
        let side = summit_core::Db::open(&db).unwrap();
        side.write(|c| {
            c.execute("INSERT INTO tracks (id, uid, added_at, updated_at) VALUES (7, 'abc', 1, 1)", ())?;
            Ok(())
        })
        .unwrap();
        drop(side);
        let r = call(h, "accents.get", r#"{"id": 7, "compute": false}"#);
        assert_eq!(r["ok"]["status"], "missing", "{r}");
        assert!(r["ok"]["accents"].is_null());
        let r = call(h, "accents.get", r#"{"id": 7}"#);
        assert!(r["error"].is_string() || r["ok"]["status"] == "failed", "{r}");
        sc_close(h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
