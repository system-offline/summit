//! pe_light_call / pe_light_live and the deck source switch (Summit decks ↔ Pro DJ Link, in the
//! listener's simulation mode: no sockets). Art-Net to localhost only; never a real device.
#![cfg(feature = "lighting")]

use std::ffi::{CStr, CString};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use perform_ffi::controllers::pe_controller_call;
use perform_ffi::lighting::*;
use perform_ffi::lighting_live::*;
use perform_ffi::*;
use perform_lighting::show::{Color, Cue, GroupTrack, Show, ShowMeta};
use serde_json::{json, Value};

fn last_error() -> String {
    unsafe { CStr::from_ptr(pe_last_error()).to_string_lossy().into_owned() }
}

fn take(p: *mut std::ffi::c_char) -> Value {
    assert!(!p.is_null(), "{}", last_error());
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { pe_string_free(p) };
    serde_json::from_str(&s).unwrap()
}

fn call(h: *mut PEEngine, m: &str, p: Value) -> Result<Value, String> {
    let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
    let v = take(unsafe { pe_light_call(h, m.as_ptr(), p.as_ptr()) });
    if v["ok"] == json!(true) {
        Ok(v["result"].clone())
    } else {
        Err(v["error"].as_str().unwrap_or("?").to_string())
    }
}

fn ctl(m: &str, p: Value) -> Value {
    let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
    take(unsafe { pe_controller_call(std::ptr::null(), m.as_ptr(), p.as_ptr()) })
}

fn cmd(h: *mut PEEngine, j: Value) -> i32 {
    let c = CString::new(j.to_string()).unwrap();
    unsafe { pe_light_command(h, c.as_ptr()) }
}

fn venue_json() -> CString {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    CString::new(serde_json::to_string(&v).unwrap()).unwrap()
}

fn frame(h: *mut PEEngine) -> PELightFrame {
    let mut f = PELightFrame::default();
    assert_eq!(unsafe { pe_light_frame(h, &mut f) }, PE_OK);
    f
}

fn wait_for(what: &str, secs: f64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while t0.elapsed().as_secs_f64() < secs {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn live_api_build_and_prodjlink_source() {
    let dir = std::env::temp_dir().join(format!("perform_light_live_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    // a show for the "matched" track: red on everything for 10 minutes
    let mut show = Show::new(ShowMeta { track_id: "linked".into(), bpm: 124.0, generator: "test".into(), ..Default::default() });
    show.tracks.push(GroupTrack { group: "all".into(), cues: vec![Cue { start: 0.0, end: 600_000.0, color: Color::rgb(255, 0, 0), color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }] });
    show.save().unwrap();

    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    unsafe {
        assert_eq!(pe_light_enable(h, venue_json().as_ptr()), PE_OK, "{}", last_error());
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = CString::new(format!("127.0.0.1:{}", rx.local_addr().unwrap().port())).unwrap();
        assert_eq!(pe_light_set_output(h, PE_LIGHT_OUTPUT_ARTNET, target.as_ptr(), 0), PE_OK);
    }
    // the live API: palette, unknown method, an override, a build in the editor
    assert_eq!(call(h, "palette", json!({})).unwrap().as_array().unwrap().len(), 12);
    assert!(call(h, "nope.x", json!({})).is_err());
    call(h, "override.press", json!({"override": {"id": "b", "kind": {"type": "build", "bars": 4}}})).unwrap();
    wait_for("build status", 2.0, || {
        let st = call(h, "live.status", json!({})).unwrap();
        st["overrides"].as_array().unwrap().iter().any(|o| o["kind"] == "build" && o["beats_left"].as_f64().is_some())
    });
    let mut lv = PELightLive::default();
    assert_eq!(unsafe { pe_light_live(h, &mut lv) }, PE_OK);
    assert!(lv.override_mask & PE_LIGHT_OV_BUILD != 0 && lv.build_beats_left > 0.0);
    call(h, "override.release_all", json!({})).unwrap();
    call(h, "show.open", json!({"track_id": "linked"})).unwrap();
    let r = call(h, "show.apply", json!({"track_id": "linked", "op": {"op": "insert_build", "start": 16000, "end": 32000, "params": {"strobe": 0.9}}})).unwrap();
    let cues = r["show"]["tracks"][0]["cues"].as_array().unwrap();
    assert!(cues.iter().any(|c| c["effect"]["type"] == "build" && c["effect"]["user"] == true), "{cues:?}");
    call(h, "show.undo", json!({"track_id": "linked"})).unwrap();
    call(h, "show.close", json!({"track_id": "linked", "discard": true})).unwrap();

    // source: unknown name rejected; Pro DJ Link before the listener runs: dark, status says so
    assert_eq!(cmd(h, json!({"type": "source", "name": "rekordbox"})), PE_ERR_ARG);
    assert_eq!(cmd(h, json!({"type": "source", "name": "prodjlink"})), PE_OK);
    let st = call(h, "source.status", json!({})).unwrap();
    assert_eq!((st["source"].as_str(), st["link_running"].as_bool()), (Some("prodjlink"), Some(false)));

    // simulated rig: CDJ-3000 on 1 (absolute position, 124 BPM), CDJ-2000NXS2 on 2 (beats only)
    assert!(ctl("prodjlink.start", json!({"simulate": true})).get("ok").is_some());
    wait_for("players", 3.0, || ctl("prodjlink.state", json!({}))["ok"]["players"].as_array().map(|p| p.len() >= 2).unwrap_or(false));
    // deck 0 = player 1 matched to the Summit track with a show
    assert!(ctl("prodjlink.set_match", json!({"deck": 0, "track_id": "linked", "bpm": 124.0, "beat_offset": 0.0})).get("ok").is_some());
    wait_for("the matched show on deck 0", 4.0, || {
        let st = call(h, "source.status", json!({})).unwrap();
        st["link_running"] == json!(true) && st["decks"][0]["why"] == "show" && frame(h).deck_light[0] == 1
    });
    let st = call(h, "source.status", json!({})).unwrap();
    assert_eq!(st["decks"][0]["player"], json!(1));
    assert_eq!(st["decks"][0]["absolute"], json!(true));
    assert_eq!(st["decks"][1]["player"], json!(2));
    assert_eq!(st["decks"][1]["why"], "no match", "{st}");
    // the red show reaches the fixtures
    wait_for("red light", 2.0, || {
        let mut fx = vec![PELightFixture::default(); 32];
        let n = unsafe { pe_light_fixtures(h, fx.as_mut_ptr(), 32) } as usize;
        fx[..n].iter().any(|f| f.r > 200 && f.g < 20 && f.intensity > 0.5)
    });
    // deck 1 beats only, matched to the same track: still no show (can't be positioned) → autoloop
    ctl("prodjlink.set_match", json!({"deck": 1, "track_id": "linked"}));
    wait_for("beats only", 3.0, || call(h, "source.status", json!({})).unwrap()["decks"][1]["why"] == "beats only");
    assert_ne!(frame(h).deck_light[1], 1);

    // back to Summit's decks (nothing loaded there): the link show is gone
    assert_eq!(cmd(h, json!({"type": "source", "name": "engine"})), PE_OK);
    wait_for("engine decks", 2.0, || frame(h).deck_light == [0; perform_ffi::lighting::PE_LIGHT_DECKS]);
    assert_eq!(call(h, "source.status", json!({})).unwrap()["source"], "engine");
    // the listener stopping while followed: back to dark, no panic
    assert_eq!(cmd(h, json!({"type": "source", "name": "prodjlink"})), PE_OK);
    wait_for("show again", 4.0, || frame(h).deck_light[0] == 1);
    ctl("prodjlink.stop", json!({}));
    wait_for("dark after the listener stops", 3.0, || frame(h).deck_light == [0; perform_ffi::lighting::PE_LIGHT_DECKS]);
    assert_eq!(call(h, "source.status", json!({})).unwrap()["link_running"], json!(false));

    unsafe {
        assert_eq!(pe_light_disable(h), PE_OK);
        pe_destroy(h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
