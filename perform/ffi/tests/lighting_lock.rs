//! L50: Blackout (and the override pads) answer while anything else holds the lighting lock, and the calls that read
//! shows, check them or render strips don't take it. Art-Net / hardware never opened.
#![cfg(feature = "lighting")]
use std::ffi::CString;
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::lighting_live::*;
use perform_ffi::*;
use perform_lighting::show::{Color, Cue, GroupTrack, Show, ShowMeta};
use serde_json::{json, Value};

struct H(*mut PEEngine);
unsafe impl Send for H {}
unsafe impl Sync for H {}

/// Run `f` on another thread; None = it didn't come back in time.
fn within<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(5)).ok()
}

fn call(h: &H, m: &str, p: Value) -> Value {
    let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
    unsafe {
        let s = pe_light_call(h.0, m.as_ptr(), p.as_ptr());
        let v = serde_json::from_str(std::ffi::CStr::from_ptr(s).to_str().unwrap()).unwrap();
        pe_string_free(s);
        v
    }
}

#[test]
fn blackout_answers_while_the_lighting_lock_is_held() {
    let dir = std::env::temp_dir().join(format!("perform_light_lock_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    v.save().unwrap();
    let mut show = Show::new(ShowMeta { track_id: "s".into(), bpm: 124.0, generator: "test".into(), duration_ms: 20_000.0, ..Default::default() });
    show.tracks.push(GroupTrack { group: "all".into(), cues: vec![Cue { start: 0.0, end: 20_000.0, color: Color::WHITE, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }] });
    show.save().unwrap();
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h: &'static H = Box::leak(Box::new(H(unsafe { pe_create(&cfg) })));
    let vj = CString::new(serde_json::to_string(&v).unwrap()).unwrap();
    assert_eq!(unsafe { pe_light_enable(h.0, vj.as_ptr()) }, PE_OK);
    unsafe {
        with_light_lock(h.0, || {
            let on = within(|| {
                let c = CString::new(r#"{"type":"blackout","on":true}"#).unwrap();
                pe_light_command(h.0, c.as_ptr())
            });
            assert_eq!(on, Some(PE_OK), "Blackout waited for the lock");
            let ov = within(|| call(h, "override.press", json!({"override": {"id": "x", "kind": {"type": "blackout"}}})));
            assert_eq!(ov.expect("an override waited for the lock")["ok"], true);
            for (m, p) in [
                ("show.strip", json!({"track_id": "s", "fps": 5})),
                ("show.versions", json!({"track_id": "s"})),
                ("dropsync.check_many", json!({"refs": {"s": {}}})),
                ("energy.measure", json!({"track_id": "s"})),
                ("colorsets.realise", json!({"colors": [[255, 0, 0]]})),
            ] {
                let r = within(move || call(h, m, p));
                assert_eq!(r.unwrap_or_else(|| panic!("{m} takes the lighting lock"))["ok"], true, "{m}");
            }
        });
        let t0 = Instant::now();
        let mut f = PELightFrame::default();
        while !f.blackout {
            pe_light_frame(h.0, &mut f);
            assert!(t0.elapsed() < Duration::from_secs(2));
        }
        // off and on again: the command reaches the new system
        assert_eq!(pe_light_disable(h.0), PE_OK);
        assert_eq!(pe_light_enable(h.0, vj.as_ptr()), PE_OK);
        pe_light_frame(h.0, &mut f);
        assert!(f.blackout, "kept");
        let c = CString::new(r#"{"type":"blackout","on":false}"#).unwrap();
        assert_eq!(pe_light_command(h.0, c.as_ptr()), PE_OK);
        pe_light_frame(h.0, &mut f);
        assert!(!f.blackout);
        assert_eq!(pe_light_disable(h.0), PE_OK);
        pe_destroy(h.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
