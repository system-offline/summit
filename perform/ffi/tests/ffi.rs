//! C ABI tests: null output, a generated WAV through `pe_load`, typed and JSON commands, the
//! per-frame snapshot while playing, waveform bytes, errors.
use std::ffi::{CStr, CString};
use std::time::{Duration, Instant};

use perform_ffi::*;

fn null_engine() -> *mut PEEngine {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null(), "create: {}", last_error());
    h
}

fn last_error() -> String {
    unsafe { CStr::from_ptr(pe_last_error()).to_string_lossy().into_owned() }
}

fn frame(h: *mut PEEngine) -> PEFrame {
    let mut f = PEFrame::default();
    assert_eq!(unsafe { pe_frame(h, &mut f) }, PE_OK);
    f
}

fn state(h: *mut PEEngine) -> serde_json::Value {
    unsafe {
        let p = pe_state_json(h);
        assert!(!p.is_null());
        let v = serde_json::from_str(CStr::from_ptr(p).to_str().unwrap()).unwrap();
        pe_string_free(p);
        v
    }
}

/// 16-bit stereo WAV: 440 Hz with a click every beat at 120 BPM.
fn write_wav(path: &std::path::Path, secs: f64, sr: u32) {
    let n = (secs * sr as f64) as usize;
    let mut data = Vec::with_capacity(n * 4);
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let mut s = (2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.3;
        if (t % 0.5) < 0.005 {
            s += 0.5;
        }
        let v = (s * 32767.0).clamp(-32768.0, 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&sr.to_le_bytes());
    w.extend_from_slice(&(sr * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(path, w).unwrap();
}

fn temp_wav(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("perform_ffi_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    write_wav(&p, 8.0, 44100);
    p
}

fn wait_ready(h: *mut PEEngine, deck: usize, gen: u64) -> PEFrame {
    let t0 = Instant::now();
    loop {
        let f = frame(h);
        let d = &f.decks[deck];
        if d.load_gen == gen && (d.status == 2 || d.status == 3) {
            return f;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "load timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn cmd(h: *mut PEEngine, kind: i32, deck: i32, arg: i32, arg2: i32, value: f64) -> i32 {
    let c = PECommand { kind, deck, arg, arg2, value };
    unsafe { pe_command(h, &c) }
}

#[test]
fn layout_matches_header() {
    // perform_engine.h has _Static_assert on these.
    assert_eq!(std::mem::size_of::<PEDeckFrame>(), 248);
    assert_eq!(std::mem::size_of::<PEFrame>(), 2072);
    assert_eq!(std::mem::size_of::<PECommand>(), 24);
    assert_eq!(std::mem::size_of::<PEConfig>(), 16);
}

#[test]
fn create_null_and_empty_frame() {
    let h = null_engine();
    assert_eq!(unsafe { pe_sample_rate(h) }, 48000);
    std::thread::sleep(Duration::from_millis(30));
    let f = frame(h);
    assert_eq!(f.sample_rate, 48000);
    assert!(f.seq > 0, "null clock renders");
    assert!(f.host_time > 0.0);
    let now = pe_host_time();
    // (The time these positions are heard: up to the limiter's 2 ms after they were published.)
    assert!(now + 0.0025 >= f.host_time && now - f.host_time < 0.5, "host clock: now {now}, frame {}", f.host_time);
    for d in &f.decks {
        assert_eq!(d.status, 0);
        assert!(!d.playing);
        assert!(d.hotcues.iter().all(|c| c.is_nan()));
        assert!(!d.loop_active);
    }
    assert!((f.master_volume - 0.8).abs() < 1e-9);
    // no track → no waveform
    let mut len = 99usize;
    let mut bps = 0u32;
    let p = unsafe { pe_waveform(h, 0, &mut bps, &mut len) };
    assert!(p.is_null());
    assert_eq!(len, 0);
    unsafe { pe_destroy(h) };
}

#[test]
fn load_play_and_frame_moves() {
    let h = null_engine();
    let wav = temp_wav("a.wav");
    let path = CString::new(wav.to_str().unwrap()).unwrap();
    let mut gen = 0u64;
    assert_eq!(unsafe { pe_load(h, 0, path.as_ptr(), 120.0, &mut gen) }, PE_OK, "{}", last_error());
    assert!(gen > 0);
    assert_eq!(frame(h).decks[0].status, 1, "loading right after pe_load");
    let f = wait_ready(h, 0, gen);
    let d = f.decks[0];
    assert_eq!(d.status, 2, "{}", last_error());
    assert!((d.duration - 8.0).abs() < 0.01, "duration {}", d.duration);
    assert!((d.bpm - 120.0).abs() < 1e-9);
    assert!(d.load_ms >= 0.0);

    // Waveform: 150 bins/s × 8 s × 3 bytes.
    let mut len = 0usize;
    let mut bps = 0u32;
    let p = unsafe { pe_waveform(h, 0, &mut bps, &mut len) };
    assert!(!p.is_null());
    assert_eq!(bps, 150);
    assert_eq!(len % 3, 0);
    assert!((len / 3) as i64 - 1200 <= 2 && (len / 3) as i64 >= 1198, "bins {}", len / 3);
    let bytes = unsafe { std::slice::from_raw_parts(p, len) };
    assert!(bytes.iter().any(|&b| b > 0));
    unsafe { pe_bytes_free(p, len) };

    // Quiet, then play.
    assert_eq!(cmd(h, kind::MASTER_VOLUME, 0, 0, 0, 0.0), PE_OK);
    assert_eq!(cmd(h, kind::PLAY, 0, 0, 0, 0.0), PE_OK);
    std::thread::sleep(Duration::from_millis(50));
    let a = frame(h);
    std::thread::sleep(Duration::from_millis(100));
    let b = frame(h);
    assert!(a.decks[0].playing && b.decks[0].playing);
    assert!(b.seq > a.seq);
    assert!(b.time > a.time);
    assert!(b.host_time > a.host_time);
    let dp = b.decks[0].position - a.decks[0].position;
    let dt = b.host_time - a.host_time;
    assert!((dp - dt).abs() < 0.02, "position moved {dp} in {dt} s");
    assert!(b.decks[0].position > 0.1);

    // Pitch +8 % → rate 1.08, effective bpm 129.6.
    assert_eq!(cmd(h, kind::PITCH, 0, 0, 0, 1.0), PE_OK);
    std::thread::sleep(Duration::from_millis(30));
    let c = frame(h);
    assert!((c.decks[0].rate - 1.08).abs() < 1e-9, "rate {}", c.decks[0].rate);
    assert!((c.decks[0].effective_bpm - 129.6).abs() < 1e-6);

    // Hot cue + loop + eq through the typed path.
    assert_eq!(cmd(h, kind::HOTCUE, 0, 3, 0, 2.5), PE_OK);
    assert_eq!(cmd(h, kind::LOOP, 0, 0, 0, 4.0), PE_OK);
    assert_eq!(cmd(h, kind::EQ, 0, 2, 0, 0.25), PE_OK);
    assert_eq!(cmd(h, kind::HEADPHONE_MODE, -1, 1, 0, 0.0), PE_OK);
    std::thread::sleep(Duration::from_millis(30));
    let e = frame(h);
    assert!((e.decks[0].hotcues[3] - 2.5).abs() < 1e-3);
    assert!(e.decks[0].loop_active);
    assert!((e.decks[0].loop_beats - 4.0).abs() < 1e-9);
    assert!((e.decks[0].loop_end - e.decks[0].loop_start - 2.0 / 1.0).abs() < 0.01);
    assert!((e.decks[0].eq[2] - 0.25).abs() < 1e-9);
    assert_eq!(e.headphone_mode, 1);

    // Eject → empty, new load gen.
    assert_eq!(cmd(h, kind::EJECT, 0, 0, 0, 0.0), PE_OK);
    std::thread::sleep(Duration::from_millis(30));
    let g = frame(h);
    assert_eq!(g.decks[0].status, 0);
    assert!(g.decks[0].load_gen > gen);
    assert!(!g.decks[0].playing);
    unsafe { pe_destroy(h) };
}

#[test]
fn json_commands_round_trip_through_state() {
    let h = null_engine();
    let send = |j: &str| {
        let c = CString::new(j).unwrap();
        unsafe { pe_command_json(h, c.as_ptr()) }
    };
    assert_eq!(send(r#"{"type":"crossfader","value":0.25}"#), PE_OK);
    assert_eq!(send(r#"{"type":"volume","deck":1,"value":0.6}"#), PE_OK);
    assert_eq!(send(r#"{"type":"pitch_range","deck":1,"percent":16}"#), PE_OK);
    assert_eq!(send(r#"{"type":"keylock","deck":1,"on":true}"#), PE_OK);
    assert_eq!(send(r#"{"type":"cue_mix","value":0.1}"#), PE_OK);
    std::thread::sleep(Duration::from_millis(30));
    let s = state(h);
    assert_eq!(s["crossfader"], 0.25);
    assert_eq!(s["decks"][1]["volume"], 0.6);
    assert_eq!(s["decks"][1]["pitch_range"], 16.0);
    assert_eq!(s["decks"][1]["keylock"], true);
    assert_eq!(s["output"]["device"], "null");
    // The same values in the fast frame.
    let f = frame(h);
    assert_eq!(f.crossfader, 0.25);
    assert_eq!(f.decks[1].volume, 0.6);
    assert_eq!(f.decks[1].pitch_range, 16.0);
    assert!(f.decks[1].keylock);
    assert!((f.cue_mix - 0.1).abs() < 1e-12);

    // Errors: bad JSON, bad deck, bad kind, null handle.
    assert_eq!(send("{nope"), PE_ERR_ARG);
    assert!(last_error().contains("bad command"), "{}", last_error());
    assert_eq!(send(&format!(r#"{{"type":"play","deck":{}}}"#, PE_DECKS)), PE_ERR_ARG);
    assert_eq!(cmd(h, 999, 0, 0, 0, 0.0), PE_ERR_ARG);
    assert!(last_error().contains("unknown command kind"));
    assert_eq!(cmd(h, kind::PITCH, 0, 0, 0, f64::NAN), PE_ERR_ARG);
    assert_eq!(cmd(h, kind::PLAY, 0, 0, 0, 0.0), PE_OK);
    assert_eq!(last_error(), "", "cleared after success");
    let mut f2 = PEFrame::default();
    assert_eq!(unsafe { pe_frame(std::ptr::null(), &mut f2) }, PE_ERR_NULL);
    let bad = CString::new("/nonexistent/x.mp3").unwrap();
    let mut gen = 0;
    assert_eq!(unsafe { pe_load(h, PE_DECKS as i32, bad.as_ptr(), f64::NAN, &mut gen) }, PE_ERR_ARG);
    assert_eq!(unsafe { pe_load(h, 1, bad.as_ptr(), f64::NAN, &mut gen) }, PE_OK);
    let f = wait_ready(h, 1, gen);
    assert_eq!(f.decks[1].status, 3);
    assert!(state(h)["decks"][1]["error"].is_string());
    unsafe { pe_destroy(h) };
}

#[test]
fn midi_in_maps_to_commands() {
    let h = null_engine();
    // Crossfader CC (B0 00 7F) → crossfader 1.0.
    let b = [0xB0u8, 0x00, 0x7F];
    assert_eq!(unsafe { pe_midi_in(h, b.as_ptr(), b.len()) }, PE_OK);
    std::thread::sleep(Duration::from_millis(30));
    assert!((frame(h).crossfader - 1.0).abs() < 1e-9);
    let s = state(h);
    assert_eq!(s["midi"]["recent"][0]["bytes"], "B0 00 7F");
    unsafe {
        let p = pe_midi_ports_json(h);
        let v: serde_json::Value = serde_json::from_str(CStr::from_ptr(p).to_str().unwrap()).unwrap();
        assert!(v.is_array());
        pe_string_free(p);
        pe_destroy(h);
    }
}

#[test]
fn frame_call_is_cheap() {
    let h = null_engine();
    let wav = temp_wav("b.wav");
    let path = CString::new(wav.to_str().unwrap()).unwrap();
    let mut gen = 0;
    unsafe { pe_load(h, 0, path.as_ptr(), 120.0, &mut gen) };
    wait_ready(h, 0, gen);
    cmd(h, kind::PLAY, 0, 0, 0, 0.0);
    let mut f = PEFrame::default();
    let n = 100_000;
    let t0 = Instant::now();
    for _ in 0..n {
        unsafe { pe_frame(h, &mut f) };
    }
    let per = t0.elapsed().as_secs_f64() / n as f64 * 1e6;
    eprintln!("pe_frame: {per:.3} µs per call");
    let t0 = Instant::now();
    for _ in 0..1000 {
        let p = unsafe { pe_state_json(h) };
        unsafe { pe_string_free(p) };
    }
    eprintln!("pe_state_json: {:.1} µs per call", t0.elapsed().as_secs_f64() / 1000.0 * 1e6);
    assert!(per < 20.0, "pe_frame {per} µs");
    unsafe { pe_destroy(h) };
}
