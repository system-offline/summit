//! `pe_controller_call`: maps, MIDI learn and the monitor through a null-output engine, the
//! engine-free methods, and the Pro DJ Link simulation (no sockets).
use std::ffi::{CStr, CString};
use std::time::{Duration, Instant};

use perform_ffi::controllers::pe_controller_call;
use perform_ffi::*;
use serde_json::{json, Value};

fn call(h: *const PEEngine, method: &str, params: Value) -> Result<Value, String> {
    let m = CString::new(method).unwrap();
    let p = CString::new(params.to_string()).unwrap();
    unsafe {
        let r = pe_controller_call(h, m.as_ptr(), p.as_ptr());
        assert!(!r.is_null());
        let v: Value = serde_json::from_str(CStr::from_ptr(r).to_str().unwrap()).unwrap();
        pe_string_free(r);
        match v.get("error") {
            Some(e) => Err(e.as_str().unwrap().to_string()),
            None => Ok(v["ok"].clone()),
        }
    }
}

#[test]
fn engine_free_methods() {
    let n = std::ptr::null();
    let actions = call(n, "actions", json!({})).unwrap();
    assert!(actions.as_array().unwrap().iter().any(|a| a["id"] == "deck.hotcue" && a["param"] == "index"));
    let b = call(n, "builtin", json!({})).unwrap();
    assert_eq!(b[0]["id"], "djcontrol-mix");
    assert!(call(n, "map.validate", json!({"map": b[0]})).is_ok());
    let bad = json!({"map": {"id": "x", "name": "x", "inputs": [{"midi": "91 07", "action": "deck.fly"}]}});
    assert!(call(n, "map.validate", bad).unwrap_err().contains("unknown action"));
    assert!(call(n, "state", json!({})).unwrap_err().contains("engine"));
    assert!(call(n, "nope", json!({})).is_err());
}

#[test]
fn learn_and_monitor_through_the_engine() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    let st = call(h, "state", json!({})).unwrap();
    assert_eq!(st["map"]["id"], "djcontrol-mix");
    // A user map, learned from scratch.
    let m = json!({"id": "user-test", "name": "Test", "source": "user", "ports": ["Test"], "inputs": []});
    call(h, "map.set", json!({"map": m})).unwrap();
    call(h, "learn.arm", json!({"action": "deck.play_toggle", "deck": 0})).unwrap();
    assert_eq!(call(h, "state", json!({})).unwrap()["learn"]["armed"]["action"], "deck.play_toggle");
    let bytes = [0x9Bu8, 0x10, 0x7F];
    unsafe { pe_midi_in(h, bytes.as_ptr(), bytes.len()) };
    let st = call(h, "state", json!({})).unwrap();
    assert!(st["learn"]["armed"].is_null());
    assert_eq!(st["learn"]["result"]["binding"]["midi"], "9B 10");
    let map = call(h, "map.get", json!({})).unwrap();
    assert_eq!(map["inputs"][0]["action"], "deck.play_toggle");
    // Pressing it now plays (empty deck: the command still goes through) and the monitor says so.
    unsafe { pe_midi_in(h, bytes.as_ptr(), bytes.len()) };
    let mon = call(h, "monitor", json!({"since": 0})).unwrap();
    let last = mon.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["action"], "deck.play_toggle");
    assert_eq!(last["command"]["type"], "toggle_play");
    // Edit (delete) and undo through set_inputs.
    call(h, "map.set_inputs", json!({"inputs": []})).unwrap();
    assert_eq!(call(h, "map.get", json!({})).unwrap()["inputs"].as_array().unwrap().len(), 0);
    call(h, "map.set_inputs", json!({"inputs": map["inputs"]})).unwrap();
    assert_eq!(call(h, "map.get", json!({})).unwrap()["inputs"].as_array().unwrap().len(), 1);
    unsafe { pe_destroy(h) };
}

#[test]
fn prodjlink_simulation() {
    let n = std::ptr::null();
    call(n, "prodjlink.stop", json!({})).unwrap();
    call(n, "prodjlink.start", json!({"simulate": true})).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let st = loop {
        let st = call(n, "prodjlink.state", json!({})).unwrap();
        if st["players"].as_array().unwrap().len() == 2 && st["devices"].as_array().unwrap().len() == 3 {
            break st;
        }
        assert!(Instant::now() < deadline, "{st}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(st["bound"].as_array().unwrap().is_empty(), "simulation binds no sockets");
    assert_eq!(st["players"][0]["track_length"], 312.0);
    // Match player 1 (5:12, 124 BPM) against a small library.
    let cands = json!([
        {"id": "x", "title": "Other", "duration": 200.0, "bpm": 124.0},
        {"id": "y", "title": "This one", "duration": 312.4, "bpm": 124.0}
    ]);
    let r = call(n, "prodjlink.match", json!({"player": 1, "candidates": cands})).unwrap();
    assert_eq!(r["result"]["best"]["id"], "y");
    assert_eq!(r["result"]["confident"], true);
    call(n, "prodjlink.assign", json!({"deck": 1, "player": 2})).unwrap();
    call(n, "prodjlink.set_match", json!({"deck": 0, "track_id": "y", "bpm": 124.0})).unwrap();
    // the third and fourth players' decks take a match too
    for d in [2, 3] {
        call(n, "prodjlink.set_match", json!({"deck": d, "track_id": "z"})).unwrap();
    }
    assert!(call(n, "prodjlink.set_match", json!({"deck": 4, "track_id": "z"})).is_err());
    let st = call(n, "prodjlink.state", json!({})).unwrap();
    assert_eq!(st["deck_players"], json!([1, 2, null, null]));   // [mixlight] four decks, no reserved ones
    assert_eq!(st["decks"][0]["track_id"], "y");
    // The lighting deck source reads the same state.
    #[cfg(feature = "lighting")]
    {
        use perform_lighting::DeckSource;
        let mut src = perform_ffi::controllers::prodjlink_deck_source().unwrap();
        let mix = src.read();
        assert!(mix.decks[0].loaded && mix.decks[1].loaded);
        assert_eq!(mix.decks[1].bpm, 128.0);
    }
    call(n, "prodjlink.stop", json!({})).unwrap();
    assert_eq!(call(n, "prodjlink.state", json!({})).unwrap()["running"], false);
}
