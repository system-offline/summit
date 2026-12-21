//! [dropsync] The live path end to end over the C ABI: a deck with a user grid whose bar line is a
//! beat off the show's (and whose beats sit 30 ms later) → `pe_light_follow_grid` → the drop lights
//! at the grid's beat nearest the drop's audio time, not a beat away. Plus the `dropsync.*` calls
//! (hints sidecar, sync check of a saved show). Lighting has no output: nothing is sent anywhere.
#![cfg(feature = "lighting")]

use std::ffi::{CStr, CString};
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::lighting_dropsync::pe_light_follow_grid;
use perform_ffi::lighting_live::*;
use perform_ffi::*;
use serde_json::{json, Value};

fn last_error() -> String {
    unsafe { CStr::from_ptr(pe_last_error()).to_string_lossy().into_owned() }
}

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

fn write_wav(path: &std::path::Path, secs: f64, sr: u32) {
    let n = (secs * sr as f64) as usize;
    let mut data = Vec::with_capacity(n * 4);
    for i in 0..n {
        let v = (((i as f64 * 0.05).sin() * 0.2) * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for x in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), sr.to_le_bytes().to_vec(), (sr * 4).to_le_bytes().to_vec(), 4u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        w.extend_from_slice(&x);
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(path, w).unwrap();
}

fn venue_json() -> CString {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    CString::new(serde_json::to_string(&v).unwrap()).unwrap()
}

fn follow(h: *mut PEEngine, deck: i32, on: bool) -> Value {
    let r = unsafe { pe_light_follow_grid(h, deck, on) };
    assert!(!r.is_null(), "{}", last_error());
    let s = unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned();
    unsafe { pe_string_free(r) };
    serde_json::from_str(&s).unwrap()
}

/// Park the (paused) deck at `secs` and return whether the rig is lit there.
fn lit_at(h: *mut PEEngine, secs: f64) -> bool {
    let c = CString::new(json!({"type": "seek", "deck": 0, "seconds": secs}).to_string()).unwrap();
    assert_eq!(unsafe { pe_command_json(h, c.as_ptr()) }, PE_OK, "{}", last_error());
    let t0 = Instant::now();
    loop {
        let mut fr = PEFrame::default();
        unsafe { pe_frame(h, &mut fr) };
        if (fr.decks[0].position - secs).abs() < 1e-3 {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "seek to {secs} (at {})", fr.decks[0].position);
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(120)); // a few light frames at 44 fps
    let mut fx = vec![PELightFixture::default(); 32];
    let n = unsafe { pe_light_fixtures(h, fx.as_mut_ptr(), fx.len()) } as usize;
    assert!(n > 0);
    fx[..n].iter().any(|f| f.intensity > 0.5)
}

#[test]
fn follow_grid_keeps_the_drop_on_the_audio_and_dropsync_calls() {
    let dir = std::env::temp_dir().join(format!("perform_light_dropsync_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());

    // ---- the show: 128 BPM, beat 0 at 250 ms, dark intro, white drop on beat 16 (7750 ms)
    let (bpm, off, drop_beat) = (128.0, 250.0, 16.0);
    let mpb = 60000.0 / bpm;
    let drop_ms: f64 = off + drop_beat * mpb;
    let show = json!({"version": 2, "timebase": "beats",
        "meta": {"track_id": "t1", "bpm": bpm, "beat_offset_ms": off, "duration_ms": 20000.0, "generator": "summit-autoscript"},
        "sections": [{"start": 0.0, "end": drop_beat, "kind": "intro", "label": "Intro 1"}, {"start": drop_beat, "end": 40.0, "kind": "drop", "label": "Drop 1"}],
        "tracks": [{"group": "all", "cues": [{"start": drop_beat, "end": 40.0, "color": {"r": 255, "g": 255, "b": 255}}]}]});
    std::fs::create_dir_all(dir.join("shows")).unwrap();
    std::fs::write(dir.join("shows").join("t1.json"), show.to_string()).unwrap();

    // ---- dropsync.* calls (lighting off)
    assert!(call(h, "dropsync.put", json!({"drops": []})).is_err(), "needs a track id");
    let r = call(h, "dropsync.put", json!({"track_id": "t1", "grid": {"source": "user", "bpm": bpm, "first_beat_ms": 280.0, "hash": "abc"}, "drops": [{"ms": 5875.0, "from": "cue"}]})).unwrap();
    assert_eq!(r, json!({"drops": 1, "grid": true}));
    let got = call(h, "dropsync.get", json!({"track_id": "t1"})).unwrap();
    assert_eq!(got["drops"][0]["ms"], json!(5875.0));
    assert_eq!(got["grid"]["source"], json!("user"));
    // the saved show against the analysis layer: its drop is 4 beats after hot cue D
    let cue_ms = drop_ms - 4.0 * mpb;
    let reference = json!({"grid": {"source": "user", "bpm": bpm, "first_beat_ms": 280.0 + mpb, "hash": "abc"},
        "analysis_drops": [drop_ms], "cues": [{"ms": cue_ms, "name": "Drop 1", "slot": 3, "source": "user"}]});
    let rep = call(h, "dropsync.check", json!({"track_id": "t1", "ref": reference})).unwrap();
    assert_eq!(rep["status"], json!("cue_off"), "{rep}");
    assert!((rep["worst_beats"].as_f64().unwrap() - 4.0).abs() < 1e-6);
    assert_eq!(rep["drops"][0]["cue_slot"], json!(3));
    assert_eq!(rep["to_cues"], json!([{"ms": cue_ms, "from": "user"}]));
    assert_eq!(rep["grid"]["bar_beats"], json!(3), "the grid's bar line is a beat after the show's: {rep}");
    let many = call(h, "dropsync.check_many", json!({"refs": {"t1": reference, "missing": {}}})).unwrap();
    assert_eq!(many.as_array().unwrap().len(), 1);
    assert!(call(h, "dropsync.check", json!({"track_id": "missing"})).is_err());
    assert_eq!(call(h, "dropsync.remove", json!({"track_id": "t1"})).unwrap(), json!(true));
    assert_eq!(call(h, "dropsync.get", json!({"track_id": "t1"})).unwrap(), Value::Null);

    // ---- live: lighting on (no output), the track on deck A, paused
    unsafe {
        // off: a no-op answer
        assert_eq!(follow(h, 0, true)["following"], json!(false));
        assert!(pe_light_follow_grid(h, perform_lighting::DECKS as i32, true).is_null(), "only the lighting decks");
        assert_eq!(pe_light_enable(h, venue_json().as_ptr()), PE_OK, "{}", last_error());
        let c = CString::new(r#"{"type":"autoloop","name":null}"#).unwrap();
        let _ = pe_light_command(h, c.as_ptr());
        let wav = dir.join("t.wav");
        write_wav(&wav, 20.0, 44100);
        let p = CString::new(wav.to_str().unwrap()).unwrap();
        let mut gen = 0;
        assert_eq!(pe_load(h, 0, p.as_ptr(), bpm, &mut gen), PE_OK);
        let t0 = Instant::now();
        loop {
            let mut fr = PEFrame::default();
            pe_frame(h, &mut fr);
            if fr.decks[0].load_gen == gen && fr.decks[0].status == 2 {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        // the user's grid: beats 30 ms after the show's, and "1" one beat later
        let grids = json!({"static": {"bpm": bpm, "first_beat": (off + 30.0 + mpb) / 1000.0, "beats_per_bar": 4, "markers": [], "source": "user"}, "mode": "static"});
        let g = CString::new(grids.to_string()).unwrap();
        assert_eq!(pe_set_grids(h, 0, gen, g.as_ptr()), PE_OK, "{}", last_error());
        let id = CString::new("t1").unwrap();
        assert_eq!(pe_light_load_track(h, 0, id.as_ptr()), 1, "{}", last_error());
    }
    // the show's own clock: lit from its own drop time
    assert!(!lit_at(h, (drop_ms - 15.0) / 1000.0));
    assert!(lit_at(h, (drop_ms + 15.0) / 1000.0));
    // following the deck's grid: the drop is on the grid's beat nearest it (+30 ms), not a beat later
    let f = follow(h, 0, true);
    assert_eq!(f["following"], json!(true), "{f}");
    assert_eq!(f["track_id"], json!("t1"));
    assert!(f["beats"].as_u64().unwrap() >= 40, "{f}");
    assert!((f["shift_ms"].as_f64().unwrap() - 30.0).abs() < 0.5, "{f}");
    assert!(!lit_at(h, (drop_ms + 15.0) / 1000.0), "still dark 15 ms before the grid's beat");
    assert!(lit_at(h, (drop_ms + 45.0) / 1000.0), "lit 15 ms after it");
    // off again: back on its own clock
    assert_eq!(follow(h, 0, false)["following"], json!(false));
    assert!(lit_at(h, (drop_ms + 15.0) / 1000.0));

    unsafe {
        assert_eq!(pe_light_disable(h), PE_OK);
        pe_destroy(h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
