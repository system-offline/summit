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
        assert_eq!(st["ok"]["schema"], 4); // migrations 0001-0004 (sync grids, pairs + smart playlists, downloads)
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

/// [fidelity] fidelity.source on a scratch WAV (44.1 kHz, content cut at 16 kHz): measured on the first call,
/// then served from the library.
#[test]
fn fidelity_source_is_measured_once_then_stored() {
    let dir = std::env::temp_dir().join(format!("sc-ffi-fid-{}", std::process::id()));
    let music = dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    // random-phase sines every 25 Hz up to 16 kHz (band-limited noise), 16-bit stereo WAV
    let sr = 44_100u32;
    let n = sr as usize * 6;
    let mut seed = 12345u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let comps: Vec<(f64, f64)> = (4..640).map(|k| (k as f64 * 25.0, rnd() * std::f64::consts::TAU)).collect();
    let mut x = vec![0f64; n];
    for (f, ph) in &comps {
        let w = std::f64::consts::TAU * f / sr as f64;
        let (mut s, mut c) = (ph.sin(), ph.cos());
        let (sw, cw) = (w.sin(), w.cos());
        for v in x.iter_mut() {
            *v += s;
            let s2 = s * cw + c * sw;
            c = c * cw - s * sw;
            s = s2;
        }
    }
    let peak = x.iter().fold(0f64, |m, v| m.max(v.abs()));
    // the scanner skips tracks under 60 s: repeat the 6 s eleven times
    let reps = 11;
    let mut wav = Vec::new();
    let data_len = (n * 4 * reps) as u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for v in x.iter().cycle().take(n * reps) {
        let s = ((v / peak) * 0.5 * 32767.0).round() as i16;
        wav.extend_from_slice(&s.to_le_bytes());
        wav.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(music.join("cut16k.wav"), wav).unwrap();
    let path = CString::new(dir.join("core.db").to_str().unwrap()).unwrap();
    unsafe {
        let h = sc_open(path.as_ptr());
        assert!(!h.is_null());
        let folder = call(h, "folders.add", &serde_json::json!({"path": music.to_str().unwrap()}).to_string());
        let fid = folder["ok"]["id"].as_i64().unwrap();
        call(h, "scan.start", &format!(r#"{{"folder_id": {fid}}}"#));
        let mut tracks = serde_json::Value::Null;
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            tracks = call(h, "tracks.list", "{}");
            if tracks["ok"]["items"].as_array().is_some_and(|a| !a.is_empty()) || tracks["ok"].as_array().is_some_and(|a| !a.is_empty()) {
                break;
            }
        }
        let list = tracks["ok"]["items"].as_array().or(tracks["ok"].as_array()).cloned().unwrap_or_default();
        assert!(!list.is_empty(), "scan found nothing: {tracks} {} {folder}", call(h, "scan.progress", "{}"));
        let uid = list[0]["uid"].as_str().unwrap().to_string();
        let first = call(h, "fidelity.source", &format!(r#"{{"uid": "{uid}"}}"#));
        let s = &first["ok"]["source"];
        assert_eq!(first["ok"]["cached"], false, "{first}");
        assert_eq!(s["codec"], "pcm");
        assert_eq!(s["lossless"], true);
        assert_eq!(s["bits"], 16);
        let cut = s["cutoff_hz"].as_f64().unwrap_or(0.0);
        assert!((cut - 16_000.0).abs() < 150.0, "{s}");
        assert!(s["transcode"].as_str().unwrap_or("").contains("content stops at 16.0 kHz"), "{s}");
        let again = call(h, "fidelity.source", &format!(r#"{{"uid": "{uid}"}}"#));
        assert_eq!(again["ok"]["cached"], true);
        assert_eq!(again["ok"]["source"], *s);
        // D177: the song file was replaced: the stored line describes the old one, so it is measured again
        let wav = std::fs::read_dir(&music).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "wav")).unwrap();
        let mut b = std::fs::read(&wav).unwrap();
        b.truncate(b.len() - 44_100 * 4);
        std::fs::write(&wav, b).unwrap();
        let new = call(h, "fidelity.source", &format!(r#"{{"uid": "{uid}"}}"#));
        assert_eq!(new["ok"]["cached"], false, "{new}");
        assert_eq!(call(h, "fidelity.source", &format!(r#"{{"uid": "{uid}"}}"#))["ok"]["cached"], true);
        sc_close(h);
    }
    let _ = std::fs::remove_dir_all(dir);
}
