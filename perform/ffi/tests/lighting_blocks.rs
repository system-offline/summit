//! [blocks] `blocks.*` / `accretion.*` over pe_light_call, and the House pad through
//! `override.press`. Art-Net to localhost only; never a real device.
#![cfg(feature = "lighting")]

use std::ffi::{CStr, CString};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::lighting_live::*;
use perform_ffi::*;
use serde_json::{json, Value};

fn last_error() -> String {
    unsafe { CStr::from_ptr(pe_last_error()).to_string_lossy().into_owned() }
}

fn call(h: *mut PEEngine, m: &str, p: Value) -> Result<Value, String> {
    let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
    let r = unsafe { pe_light_call(h, m.as_ptr(), p.as_ptr()) };
    assert!(!r.is_null(), "{}", last_error());
    let s = unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned();
    unsafe { pe_string_free(r) };
    let v: Value = serde_json::from_str(&s).unwrap();
    if v["ok"] == json!(true) {
        Ok(v["result"].clone())
    } else {
        Err(v["error"].as_str().unwrap_or("?").to_string())
    }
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
fn blocks_catalog_accretion_and_house_pad() {
    let dir = std::env::temp_dir().join(format!("perform_light_blocks_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());

    // catalog works with lighting off; each style's block defaults
    let cat = call(h, "blocks.catalog", json!({})).unwrap();
    assert_eq!(cat["blocks"].as_array().unwrap().len(), 10);
    assert_eq!(cat["presets"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), Some(vec!["club".to_string()]), "club is the only style");
    assert_eq!(cat["presets"]["club"]["blocks"]["earned_colour"]["on"], json!(false));
    assert_eq!(cat["presets"]["club"]["blocks"]["earned_colour"]["on"], json!(false));
    assert!(call(h, "accretion.arm", json!({})).is_err(), "needs lighting on");
    assert_eq!(call(h, "accretion.status", json!({})).unwrap()["armed"], json!(false));

    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let vj = CString::new(serde_json::to_string(&v).unwrap()).unwrap();
    unsafe {
        assert_eq!(pe_light_enable(h, vj.as_ptr()), PE_OK, "{}", last_error());
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = CString::new(format!("127.0.0.1:{}", rx.local_addr().unwrap().port())).unwrap();
        assert_eq!(pe_light_set_output(h, PE_LIGHT_OUTPUT_ARTNET, target.as_ptr(), 0), PE_OK);
    }

    // arm with a schedule (saved), skip ahead, disarm
    let settings = json!({"schedule": [{"layer": "pulse", "at_min": 10.0}, {"layer": "strobe", "at_min": 30.0}], "start_on_play": false});
    call(h, "accretion.arm", json!({"settings": settings, "offset_min": 12.0})).unwrap();
    wait_for("armed", 2.0, || {
        let st = call(h, "accretion.status", json!({})).unwrap();
        st["armed"] == json!(true) && st["layers"].as_array().unwrap().iter().any(|l| l == "pulse") && st["next"] == "strobe"
    });
    assert!(dir.join("accretion.json").exists(), "settings saved");
    let live = call(h, "live.status", json!({})).unwrap();
    assert_eq!(live["accretion"]["armed"], json!(true));
    call(h, "accretion.disarm", json!({})).unwrap();
    wait_for("disarmed", 2.0, || call(h, "accretion.status", json!({})).unwrap()["armed"] == json!(false));
    // re-arm without settings: the saved schedule comes back
    call(h, "accretion.arm", json!({})).unwrap();
    wait_for("re-armed", 2.0, || call(h, "accretion.status", json!({})).unwrap()["settings"]["schedule"][0]["at_min"] == json!(10.0));
    call(h, "accretion.disarm", json!({})).unwrap();

    // House pad + Freeze Frame are plain overrides
    call(h, "override.press", json!({"override": {"id": "house", "kind": {"type": "house"}, "latched": true}})).unwrap();
    wait_for("house", 2.0, || call(h, "live.status", json!({})).unwrap()["overrides"].as_array().unwrap().iter().any(|o| o["kind"] == "house"));
    call(h, "override.press", json!({"override": {"id": "ff", "kind": {"type": "freeze_frame", "mode": "single"}}})).unwrap();
    wait_for("freeze frame", 2.0, || call(h, "live.status", json!({})).unwrap()["overrides"].as_array().unwrap().iter().any(|o| o["kind"] == "freeze_frame"));
    call(h, "override.release_all", json!({})).unwrap();

    unsafe {
        assert_eq!(pe_light_disable(h), PE_OK);
        pe_destroy(h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
