//! [sources] `sc_call "sources.*"` through the C ABI, in the pretend world (`SUMMIT_SOURCES_MOCK=1`): no network,
//! no Keychain. This binary sets the variable before the first call, which is when the hub is made.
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
fn sources_methods_answer_through_sc_call() {
    std::env::set_var("SUMMIT_SOURCES_MOCK", "1");
    let dir = std::env::temp_dir().join(format!("sc-sources-ffi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = CString::new(dir.join("core.db").to_str().unwrap()).unwrap();
    unsafe {
        let h = sc_open(path.as_ptr());
        assert!(!h.is_null());
        let st = call(h, "sources.status", "{}");
        assert_eq!(st["ok"]["secrets"], "memory", "the mock never touches the Keychain: {st}");
        assert_eq!(st["ok"]["transport"], "fixtures");
        assert_eq!(st["ok"]["accounts"][1]["username"], "summitdemo");
        assert!(st["ok"]["folders"]["staging"].as_str().unwrap().contains("sources-mock"), "the mock has its own folder");
        let lists = call(h, "sources.collections", r#"{"fetch": true}"#);
        assert_eq!(lists["ok"].as_array().unwrap().len(), 5);
        call(h, "sources.collections.select", r#"{"id": "bandcamp:purchases"}"#);
        let r = call(h, "sources.refresh", r#"{"wait": true}"#);
        assert_eq!(r["ok"]["done"], 1);
        assert_eq!(call(h, "sources.tracks", "{}")["ok"].as_array().unwrap().len(), 3);
        let e = call(h, "sources.download", r#"{"ids": ["nope"]}"#);
        assert!(e["error"].as_str().unwrap().starts_with("error: unknown item"));
        // The core's own methods are untouched.
        assert!(call(h, "status", "{}")["ok"]["schema"].is_number());
        sc_close(h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
