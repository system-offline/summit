//! sc_* C ABI (feature `core`).
#![cfg(feature = "core")]

use std::ffi::{CStr, CString};

use perform_ffi::core_db::*;
use perform_ffi::{pe_last_error, pe_string_free};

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
fn open_call_close() {
    let dir = std::env::temp_dir().join(format!("sc-ffi-{}", std::process::id()));
    let path = CString::new(dir.join("core.db").to_str().unwrap()).unwrap();
    unsafe {
        let h = sc_open(path.as_ptr());
        assert!(!h.is_null());
        let st = call(h, "status", "{}");
        assert_eq!(st["ok"]["schema"], 2); // migrations 0001 + 0002 (sync grids)
        let r = call(h, "playlists.create", r#"{"name": "A"}"#);
        assert_eq!(r["ok"]["id"], 1);
        assert!(call(h, "bogus", "{}")["error"].is_string());
        assert!(call(h, "tracks.get", r#"{"uid": "nope"}"#)["ok"].is_null());
        let mut len = 7usize;
        assert!(sc_artwork(h, 1, &mut len).is_null());
        assert_eq!(len, 0);
        sc_close(h);
        let bad = CString::new("/nonexistent-root-dir/x/core.db").unwrap();
        assert!(sc_open(bad.as_ptr()).is_null());
        assert!(!CStr::from_ptr(pe_last_error()).to_bytes().is_empty());
    }
    let _ = std::fs::remove_dir_all(dir);
}
