//! pe_light_* over a null-output engine: enable → Art-Net to a local UDP port → autoloop on a playing
//! deck → a show → disable (thread joined, blackout sent). Never touches a real DMX device.
#![cfg(feature = "lighting")]

use std::ffi::{CStr, CString};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use perform_ffi::lighting::*;
use perform_ffi::*;

fn last_error() -> String {
    unsafe { CStr::from_ptr(pe_last_error()).to_string_lossy().into_owned() }
}

fn write_wav(path: &std::path::Path, secs: f64, sr: u32) {
    let n = (secs * sr as f64) as usize;
    let mut data = Vec::with_capacity(n * 4);
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let v = (((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.3) * 32767.0) as i16;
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

/// Latest ArtDMX payload per universe received within `wait`.
fn recv_latest(sock: &UdpSocket, wait: Duration) -> [Option<Vec<u8>>; 2] {
    let mut out = [None, None];
    let t0 = Instant::now();
    let mut buf = [0u8; 600];
    while t0.elapsed() < wait {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            if n == 530 && &buf[..8] == b"Art-Net\0" {
                let u = buf[14] as usize;
                if u < 2 {
                    out[u] = Some(buf[18..530].to_vec());
                }
            }
        }
    }
    out
}

fn light_frame(h: *mut PEEngine) -> PELightFrame {
    let mut f = PELightFrame::default();
    assert_eq!(unsafe { pe_light_frame(h, &mut f) }, PE_OK);
    f
}

#[test]
fn layout_matches_header() {
    // perform_engine.h _Static_asserts the same sizes.
    assert_eq!(std::mem::size_of::<PELightFrame>(), 128);   // [mixlight] four decks + the mix state
    assert_eq!(std::mem::size_of::<PELightFixture>(), 24);
    assert_eq!(std::mem::size_of::<PELightJob>(), 16);
}

#[test]
fn enable_output_autoloop_show_disable() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    unsafe {
        // off: nothing running, frame says so, commands still accepted (kept for the next enable)
        assert!(!pe_light_enabled(h));
        assert!(!light_frame(h).enabled);
        assert_eq!(pe_light_fixtures(h, std::ptr::null_mut(), 0), 0);
        let c = CString::new(r#"{"type":"master","value":0.5}"#).unwrap();
        assert_eq!(pe_light_command(h, c.as_ptr()), PE_OK);

        assert_eq!(pe_light_enable(h, venue_json().as_ptr()), PE_OK, "{}", last_error());
        assert!(pe_light_enabled(h));
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        let target = CString::new(format!("127.0.0.1:{}", rx.local_addr().unwrap().port())).unwrap();
        assert_eq!(pe_light_set_output(h, PE_LIGHT_OUTPUT_ARTNET, target.as_ptr(), 0), PE_OK, "{}", last_error());
        assert_eq!(pe_light_set_output(h, 99, std::ptr::null(), 0), PE_ERR_ARG); // (never kind 3 in tests: real USB)

        // no track: dark
        let u = recv_latest(&rx, Duration::from_millis(300));
        assert!(u[0].as_ref().unwrap().iter().all(|b| *b == 0));
        assert!(u[1].as_ref().unwrap().iter().all(|b| *b == 0));
        let f = light_frame(h);
        assert!(f.running && f.output_ok && f.fixture_count == 15);
        assert!((f.master - 0.5).abs() < 1e-6, "settings made while off carry over");
        let c = CString::new(r#"{"type":"master","value":1}"#).unwrap();
        assert_eq!(pe_light_command(h, c.as_ptr()), PE_OK);

        // a playing deck without a show → autoloop lights something
        let dir = std::env::temp_dir().join(format!("perform_light_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("t.wav");
        write_wav(&wav, 20.0, 44100);
        let p = CString::new(wav.to_str().unwrap()).unwrap();
        let mut gen = 0;
        assert_eq!(pe_load(h, 0, p.as_ptr(), 120.0, &mut gen), PE_OK);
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
        let play = PECommand { kind: 1, deck: 0, arg: 0, arg2: 0, value: 0.0 };
        assert_eq!(pe_command(h, &play), PE_OK);
        let u = recv_latest(&rx, Duration::from_millis(400));
        let f = light_frame(h);
        assert_eq!(f.deck_light[0], 2, "autoloop");
        assert!(f.positions[0] > 0.0);
        assert!(u[1].as_ref().unwrap().iter().any(|b| *b > 0) || u[0].as_ref().unwrap().iter().any(|b| *b > 0));

        // a show: everything red
        let show = r#"{"version":1,"meta":{"track_id":"t","bpm":120,"generator":"test"},
            "tracks":[{"group":"all","cues":[{"start":0,"end":600000,"color":{"r":255,"g":0,"b":0}}]}]}"#;
        let s = CString::new(show).unwrap();
        assert_eq!(pe_light_load_show(h, 0, s.as_ptr()), PE_OK, "{}", last_error());
        std::thread::sleep(Duration::from_millis(60));
        let u = recv_latest(&rx, Duration::from_millis(200));
        let u1 = u[1].as_ref().unwrap();
        let u0 = u[0].as_ref().unwrap();
        assert_eq!(&u1[0..7], &[255, 255, 0, 0, 0, 0, 0], "wedge 1: dimmer, R, G, B, W, A, UV");
        assert_eq!(&u1[90..94], &[255, 255, 0, 0], "wedge 10 @91");
        assert_eq!(&u0[100..108], &[255, 255, 0, 0, 0, 0, 0, 0], "bar @101");
        assert_eq!(&u0[267..271], &[255, 255, 0, 0], "bar @268");
        assert_eq!(light_frame(h).deck_light[0], 1);
        // per-fixture output for the visualizer
        let mut fx = vec![PELightFixture::default(); 32];
        assert_eq!(pe_light_fixtures(h, fx.as_mut_ptr(), fx.len()), 15);
        assert!(fx[..15].iter().all(|f| f.r == 255 && f.g == 0 && f.intensity == 1.0 && f.pan.is_nan()));
        assert_eq!(fx[0].id, 1246);
        let mut dmx = [0u8; 512];
        assert_eq!(pe_light_dmx(h, 1, dmx.as_mut_ptr()), PE_OK);
        assert_eq!(dmx[1], 255);
        assert_eq!(pe_light_dmx(h, 7, dmx.as_mut_ptr()), PE_ERR_ARG);
        // blackout
        let c = CString::new(r#"{"type":"blackout","on":true}"#).unwrap();
        assert_eq!(pe_light_command(h, c.as_ptr()), PE_OK);
        std::thread::sleep(Duration::from_millis(60));
        let u = recv_latest(&rx, Duration::from_millis(150));
        assert_eq!(u[1].as_ref().unwrap()[0], 0);
        let c = CString::new(r#"{"type":"blackout","on":false}"#).unwrap();
        pe_light_command(h, c.as_ptr());
        // status JSON
        let sj = pe_light_status_json(h);
        let st: serde_json::Value = serde_json::from_str(CStr::from_ptr(sj).to_str().unwrap()).unwrap();
        pe_string_free(sj);
        assert_eq!(st["venue"], "MAIN");
        assert_eq!(st["show_ids"][0], "t");

        // off: joined, blackout sent, nothing left
        let t0 = Instant::now();
        assert_eq!(pe_light_disable(h), PE_OK);
        assert!(t0.elapsed() < Duration::from_millis(100));
        assert!(!pe_light_enabled(h));
        let mut last = None;
        let mut buf = [0u8; 600];
        while let Ok((n, _)) = rx.recv_from(&mut buf) {
            if n == 530 && buf[14] == 1 {
                last = Some(buf[18..530].to_vec());
            }
        }
        assert!(last.unwrap().iter().all(|b| *b == 0), "last frame is a blackout");
        assert!(rx.recv_from(&mut buf).is_err(), "nothing sent after disable");
        assert_eq!(pe_light_load_show(h, 0, s.as_ptr()), PE_ERR_ENGINE);
        pe_destroy(h);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn destroy_with_lighting_on_is_clean() {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    unsafe {
        let h = pe_create(&cfg);
        assert_eq!(pe_light_enable(h, venue_json().as_ptr()), PE_OK);
        std::thread::sleep(Duration::from_millis(50));
        pe_destroy(h);
    }
}
