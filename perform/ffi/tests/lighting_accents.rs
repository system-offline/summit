//! [accents] `accents.*` over pe_light_call: the app hands a track's accent markers (analysis
//! layer schema) to the generator. Lighting stays off; nothing is sent anywhere.
#![cfg(feature = "lighting")]

use std::ffi::{CStr, CString};

use perform_ffi::lighting_live::*;
use perform_ffi::*;
use serde_json::{json, Value};

fn call(h: *mut PEEngine, m: &str, p: Value) -> Result<Value, String> {
    let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
    let r = unsafe { pe_light_call(h, m.as_ptr(), p.as_ptr()) };
    assert!(!r.is_null());
    let s = unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned();
    unsafe { pe_string_free(r) };
    let v: Value = serde_json::from_str(&s).unwrap();
    if v["ok"] == json!(true) {
        Ok(v["result"].clone())
    } else {
        Err(v["error"].as_str().unwrap_or("?").to_string())
    }
}

#[test]
fn accents_put_get_remove_and_legend() {
    let dir = std::env::temp_dir().join(format!("perform_light_accents_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());

    let kinds = call(h, "accents.kinds", json!({})).unwrap();
    assert!(kinds.as_array().map(|a| a.len() >= 12).unwrap_or(false), "{kinds}");

    // the analysis layer's document (perform/ACCENTS.md): letter groups, summary.signature
    let doc = json!({
        "version": 1, "duration_ms": 60000.0,
        "accents": [
            {"t_ms": 1234.5, "dur_ms": 120.0, "kind": "synth_stab", "strength": 0.8, "confidence": 0.9, "beat_phase": 0.75, "offbeat": true, "beat": 2.75, "band": "high", "group": "A", "section_idx": 0},
            {"t_ms": 3123.4, "dur_ms": 120.0, "kind": "synth_stab", "strength": 0.8, "confidence": 0.9, "beat_phase": 0.75, "offbeat": true, "beat": 6.75, "band": "high", "group": "A", "section_idx": 0},
            {"t_ms": 9000.0, "dur_ms": 400.0, "kind": "silence_gap", "strength": 0.6, "confidence": 1.0, "beat_phase": 0.9, "offbeat": true, "beat": 19.0, "band": "mid", "section_idx": 0}
        ],
        "summary": {"signature": [{"group": "A", "kind": "synth_stab", "count": 2, "label": "off-beat synth stab"}], "line": ""}
    });
    assert!(call(h, "accents.put", json!({"accents": doc})).is_err(), "needs a track id");
    let r = call(h, "accents.put", json!({"track_id": "t1", "accents": doc})).unwrap();
    assert_eq!(r["count"], json!(3));
    assert_eq!(r["groups"], json!(1));
    let got = call(h, "accents.get", json!({"track_id": "t1"})).unwrap();
    assert_eq!(got["accents"].as_array().unwrap().len(), 3);
    assert!((got["accents"][0]["t_ms"].as_f64().unwrap() - 1234.5).abs() < 1e-9);
    assert_eq!(call(h, "accents.get", json!({"track_id": "none"})).unwrap(), Value::Null);
    call(h, "accents.remove", json!({"track_id": "t1"})).unwrap();
    assert_eq!(call(h, "accents.get", json!({"track_id": "t1"})).unwrap(), Value::Null);

    unsafe { pe_destroy(h) };
    let _ = std::fs::remove_dir_all(&dir);
}
