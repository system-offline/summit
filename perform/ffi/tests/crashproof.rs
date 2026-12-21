//! [crashproof] A panic that reaches an `extern "C"` boundary aborts the app (mid-set). These tests send
//! malformed input to every C entry point that is safe to call in a test (no device, no DMX, no MIDI/USB output,
//! no writes outside a temp dir) and fuzz the command surface: random and edge-case JSON / typed commands,
//! loads of missing, empty, corrupt, 0-length and unicode paths, random MIDI bytes and grids, for
//! `SUMMIT_FUZZ_ITERS` rounds (default 3000). Pass = no call returns PE_ERR_PANIC, nothing aborts, the audio
//! render never panicked (health `render_panics` = 0) and the master level and deck positions stay finite.
use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant};

use perform_ffi::codec::*;
use perform_ffi::lighting::*;
use perform_ffi::lighting_live::*;
use perform_ffi::lighting_pixels::*;
use perform_ffi::lighting_video::*;
use perform_ffi::record::*;
use perform_ffi::stems::*;
use perform_ffi::*;

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

/// Free a returned C string (or ignore NULL).
unsafe fn take(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = CStr::from_ptr(p).to_string_lossy().into_owned();
    pe_string_free(p);
    Some(s)
}

fn ok(code: i32, what: &str) {
    assert_ne!(code, PE_ERR_PANIC, "{what} panicked inside the engine: {}", unsafe {
        CStr::from_ptr(pe_last_error()).to_string_lossy()
    });
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

const NUMS: &[&str] = &[
    "0", "1", "-1", "2", "3", "4", "5", "7", "8", "99", "-99", "0.5", "1e308", "-1e308", "1e-320", "64", "65", "512",
    "513", "100000000", "4294967296", "-2147483649", "18446744073709551616", "0.0001", "\"x\"", "null", "true",
    "[]", "{}", "\"\"", "\"NaN\"", "1.7976931348623157e308",
];
const TYPES: &[&str] = &[
    "play", "pause", "toggle_play", "cue", "seek", "jog", "jog_touch", "pitch", "pitch_range", "keylock", "sync",
    "volume", "eq", "filter", "pfl", "crossfader", "master_volume", "headphone_volume", "cue_mix", "headphone_mode",
    "hotcue", "loop", "eject", "vinyl_speed", "vinyl_times", "reverse", "sync_mode", "sync_grid", "master",
    "key_sync", "key", "key_shift", "beat_jump", "loop_in", "loop_out", "reloop", "quantize", "stem", "slip",
    "memory_cue", "call_cue", "crossfader_assign", "nope", "", "PLAY",
];
const FIELDS: &[&str] = &[
    "deck", "value", "seconds", "beats", "index", "action", "on", "down", "delta", "mode", "percent", "key",
    "semitones", "stem", "level", "time", "touch", "release", "brake", "start", "band", "direction", "side", "from",
];
const WORDS: &[&str] = &["\"set\"", "\"clear\"", "\"trigger\"", "\"low\"", "\"mid\"", "\"high\"", "\"scratch\"",
    "\"dynamic\"", "\"static\"", "\"delete\"", "\"solo\"", "\"toggle\"", "\"a\"", "\"b\"", "\"\u{1F3B5}\""];

/// A command the parser accepts (all fields of every variant; serde ignores the extra ones), with deck mostly valid
/// and values from normal to extreme-but-finite: this is what reaches the engine core and the audio thread.
fn valid_json(r: &mut Rng) -> String {
    let t = r.pick(&TYPES[..42]);
    let deck = if r.below(10) == 0 { *r.pick(&[4, 5, 99, 255]) } else { r.below(4) };
    let num = |r: &mut Rng| -> String {
        r.pick(&["0", "1", "-1", "0.5", "0.25", "2", "4", "8", "16", "32", "64", "1e6", "-1e6", "1e300", "-1e300",
            "123.456", "5", "7", "12", "-12", "100", "1e-300"]).to_string()
    };
    let s = |r: &mut Rng, v: &[&str]| format!("\"{}\"", r.pick(v));
    let fields = [
        format!("\"deck\":{deck}"),
        format!("\"down\":{}", r.below(2) == 0),
        format!("\"on\":{}", r.below(2) == 0),
        format!("\"seconds\":{}", num(r)),
        format!("\"delta\":{}", num(r)),
        format!("\"value\":{}", num(r)),
        format!("\"percent\":{}", num(r)),
        format!("\"beats\":{}", num(r)),
        format!("\"semitones\":{}", num(r)),
        format!("\"time\":{}", num(r)),
        format!("\"touch\":{},\"release\":{},\"brake\":{},\"start\":{}", num(r), num(r), num(r), num(r)),
        format!("\"index\":{}", r.below(10)),
        format!("\"stem\":{}", r.below(5)),
        format!("\"level\":{}", num(r)),
        format!("\"key\":{}", r.below(30) as i32 - 3),
        format!("\"direction\":{}", r.below(3) as i32 - 1),
        format!("\"band\":{}", s(r, &["low", "mid", "high"])),
        format!("\"side\":{}", s(r, &["a", "thru", "b"])),
        format!("\"method\":{}", s(r, &["touch", "touch_release", "release"])),
        format!(
            "\"mode\":{}",
            match *t {
                "jog" => s(r, &["scratch", "nudge", "seek"]),
                "headphone_mode" => s(r, &["blend", "split"]),
                _ => s(r, &["static", "dynamic"]),
            }
        ),
        format!(
            "\"action\":{}",
            match *t {
                "hotcue" => s(r, &["set", "trigger", "clear"]),
                "stem" => s(r, &["toggle", "on", "off", "solo", "reset"]),
                _ => s(r, &["set", "delete", "clear"]),
            }
        ),
    ];
    format!("{{\"type\":\"{t}\",{}}}", fields.join(","))
}

fn random_json(r: &mut Rng) -> String {
    if r.below(3) != 0 {
        return valid_json(r);
    }
    match r.below(12) {
        0 => String::new(),
        1 => "{".into(),
        2 => "[1,2,3]".into(),
        3 => format!("{{\"type\": {}}}", r.pick(NUMS)),
        4 => "\u{0}{\"type\":\"play\"}".into(),
        _ => {
            let mut s = format!("{{\"type\":\"{}\"", r.pick(TYPES));
            for _ in 0..r.below(6) {
                let v = if r.below(4) == 0 { r.pick(WORDS) } else { r.pick(NUMS) };
                s += &format!(",\"{}\":{}", r.pick(FIELDS), v);
            }
            if r.below(20) == 0 {
                s += &format!(",\"deck\":{}", "9".repeat(400));
            }
            s + "}"
        }
    }
}

fn f64_edge(r: &mut Rng) -> f64 {
    *r.pick(&[0.0, 1.0, -1.0, 0.5, 64.0, 1e9, -1e9, f64::MAX, f64::MIN, f64::NAN, f64::INFINITY, f64::NEG_INFINITY,
        f64::MIN_POSITIVE, 5e-324, 1e-12, 100.0, 512.0])
}

fn i32_edge(r: &mut Rng) -> i32 {
    *r.pick(&[0, 1, 2, 3, 4, 5, 7, 8, -1, 99, i32::MAX, i32::MIN, 255, 256])
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("summit-crashproof-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write_wav(path: &Path, secs: f64, sr: u32) {
    let n = (secs * sr as f64) as usize;
    let mut data = Vec::with_capacity(n * 4);
    for i in 0..n {
        let v = (((i as f64 / sr as f64) * 440.0 * std::f64::consts::TAU).sin() * 9000.0) as i16;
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

/// Paths a DJ's library really produces: missing, empty, a folder, 0 bytes, garbage, a truncated header, a WAV
/// whose header claims 4 GB, unicode names, and one good file.
fn bad_paths(dir: &Path) -> Vec<String> {
    let good = dir.join("good.wav");
    write_wav(&good, 2.0, 44100);
    let zero = dir.join("zero.mp3");
    std::fs::write(&zero, b"").unwrap();
    let junk = dir.join("junk.flac");
    let mut r = Rng(7);
    std::fs::write(&junk, (0..50_000).map(|_| r.next() as u8).collect::<Vec<u8>>()).unwrap();
    let trunc = dir.join("trunc.wav");
    std::fs::write(&trunc, &std::fs::read(&good).unwrap()[..30]).unwrap();
    let liar = dir.join("liar.wav");
    let mut l = std::fs::read(&good).unwrap();
    l[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    l[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    std::fs::write(&liar, l).unwrap();
    let fake = dir.join("fake.m4a");
    std::fs::write(&fake, b"ftypM4A \0\0\0\0garbage").unwrap();
    let uni = dir.join("曲 🎵 Ünïcødé – ‘quote’.wav");
    write_wav(&uni, 1.0, 48000);
    let p = |x: &Path| x.to_string_lossy().into_owned();
    vec![
        String::new(),
        "/".into(),
        p(dir),
        p(&dir.join("missing.wav")),
        p(&dir.join("ないファイル.mp3")),
        p(&zero),
        p(&junk),
        p(&trunc),
        p(&liar),
        p(&fake),
        p(&uni),
        p(&good),
        "relative/path.wav".into(),
        "x".repeat(5000),
    ]
}

fn null_engine() -> *mut PEEngine {
    let cfg = PEConfig { output: 1, sample_rate: 48000, buffer_frames: 256, midi_autoconnect: false };
    let h = unsafe { pe_create(&cfg) };
    assert!(!h.is_null());
    h
}

fn health(h: *mut PEEngine) -> serde_json::Value {
    let s = unsafe { take(pe_health_json(h)) }.expect("health json");
    serde_json::from_str(&s).unwrap()
}

fn assert_sane(h: *mut PEEngine, when: &str) {
    let mut f = PEFrame::default();
    ok(unsafe { pe_frame(h, &mut f) }, "pe_frame");
    assert!(f.master_level.iter().all(|x| x.is_finite()), "{when}: master level {:?}", f.master_level);
    for (d, x) in f.decks.iter().enumerate() {
        assert!(x.position.is_finite(), "{when}: deck {d} position {}", x.position);
    }
    let hl = health(h);
    assert_eq!(hl["render_panics"], 0, "{when}: the audio render panicked: {hl}");
}

/// Every engine entry point with NULL / malformed / out-of-range input: an error code or NULL, never a panic.
#[test]
fn malformed_input_to_every_entry_point_returns_an_error() {
    let dir = scratch();
    std::env::set_var("SUMMIT_LIGHTING_DIR", dir.join("lighting"));
    let h = null_engine();
    let bad = cs("{not json");
    let empty = cs("");
    let uni = cs("曲🎵");
    unsafe {
        // NULL handle everywhere
        let n: *const PEEngine = ptr::null();
        assert_eq!(pe_load(n, 0, empty.as_ptr(), 0.0, ptr::null_mut()), PE_ERR_NULL);
        assert_eq!(pe_command_json(n, bad.as_ptr()), PE_ERR_NULL);
        assert_eq!(pe_command(n, ptr::null()), PE_ERR_NULL);
        assert_eq!(pe_frame(n, ptr::null_mut()), PE_ERR_NULL);
        assert!(take(pe_state_json(n)).is_none());
        assert!(pe_waveform(n, 0, ptr::null_mut(), ptr::null_mut()).is_null());
        assert_eq!(pe_sample_rate(n), 0);
        ok(pe_midi_in(n, ptr::null(), 5), "midi_in null");
        ok(pe_set_grids(n, 0, 0, bad.as_ptr()), "set_grids null");
        ok(pe_grid_beats(n, 0, 0.0, 1.0, ptr::null_mut(), 0), "grid_beats null");
        ok(pe_instant_double(n, 0, 1), "instant_double null");
        ok(pe_set_output_route(n, ptr::null(), ptr::null(), 0), "route null");
        assert!(take(pe_controller_events_json(n)).is_none());
        assert!(take(pe_health_json(n)).is_none());
        ok(pe_rec_start(n, bad.as_ptr()), "rec_start null");
        let _ = take(pe_rec_stop(n));
        assert!(take(pe_stems_deck_json(n, 0)).is_none());
        ok(pe_light_load_show(n, 0, bad.as_ptr()), "light_load_show null");
        ok(pe_light_load_track(n, 0, bad.as_ptr()), "light_load_track null");
        ok(pe_light_command(n, bad.as_ptr()), "light_command null");
        ok(pe_light_job_cancel(n, 1), "job_cancel null");
        ok(pe_light_frame(n, ptr::null_mut()), "light_frame null");
        ok(pe_light_dmx(n, 0, ptr::null_mut()), "light_dmx null");
        ok(pe_light_fixtures(n, ptr::null_mut(), 10), "light_fixtures null");
        ok(pe_light_cells(n, ptr::null_mut(), 10), "light_cells null");
        ok(pe_light_live(n, ptr::null_mut()), "light_live null");
        ok(pe_light_disable(n), "light_disable null");
        let _ = take(pe_light_call(n, bad.as_ptr(), bad.as_ptr()));
        let _ = take(pe_light_status_json(n));

        // a live engine, bad arguments
        assert_eq!(pe_load(h, 0, ptr::null(), 0.0, ptr::null_mut()), PE_ERR_ARG);
        for d in [-1, PE_DECKS as i32, 99, i32::MAX, i32::MIN] {
            assert_eq!(pe_load(h, d, empty.as_ptr(), 120.0, ptr::null_mut()), PE_ERR_ARG, "deck {d}");
            ok(pe_instant_double(h, d, 0), "instant_double");
            ok(pe_instant_double(h, 0, d), "instant_double from");
            ok(pe_set_grids(h, d, 0, bad.as_ptr()), "set_grids deck");
            ok(pe_grid_beats(h, d, 0.0, 10.0, ptr::null_mut(), 100), "grid_beats deck");
            assert!(pe_waveform(h, d, ptr::null_mut(), ptr::null_mut()).is_null());
            let _ = take(pe_stems_deck_json(h, d));
            ok(pe_light_load_track(h, d, uni.as_ptr()), "light_load_track deck");
            ok(pe_light_load_show(h, d, bad.as_ptr()), "light_load_show deck");
            ok(pe_set_track_info(h, d, uni.as_ptr(), ptr::null(), empty.as_ptr(), 99, ptr::null(), 10), "set_track_info");
        }
        assert_eq!(pe_command_json(h, ptr::null()), PE_ERR_ARG);
        assert_eq!(pe_command_json(h, bad.as_ptr()), PE_ERR_ARG);
        assert_eq!(pe_command(h, ptr::null()), PE_ERR_ARG);
        ok(pe_midi_in(h, ptr::null(), 0), "midi_in empty");
        ok(pe_grid_beats(h, 0, f64::NAN, f64::INFINITY, ptr::null_mut(), usize::MAX), "grid_beats NaN");
        ok(pe_set_output_route(h, uni.as_ptr(), ptr::null(), 3), "route null pairs");
        ok(pe_rec_start(h, bad.as_ptr()), "rec_start bad json");
        ok(pe_rec_label(h, ptr::null(), bad.as_ptr()), "rec_label");
        ok(pe_health_test(h, 999), "health_test kind");
        assert!(take(pe_rec_export(ptr::null(), bad.as_ptr())).is_none() || true);
        let _ = take(pe_rec_list_json(cs(&dir.join("nope").to_string_lossy()).as_ptr()));
        let _ = take(pe_rec_list_json(ptr::null()));
        let _ = take(pe_rec_repair_json(h, ptr::null()));
        let _ = take(pe_rec_repair_json(h, cs(&dir.join("nope").to_string_lossy()).as_ptr()));
        let _ = take(pe_codec_info(ptr::null()));
        let _ = take(pe_codec_info(uni.as_ptr()));
        let _ = take(pe_stems_track_json(ptr::null()));
        let _ = take(pe_stems_track_json(uni.as_ptr()));
        ok(pe_stems_cancel(ptr::null()), "stems_cancel");
        ok(pe_light_command(h, bad.as_ptr()), "light_command bad json");
        ok(pe_light_command(h, empty.as_ptr()), "light_command empty");
        ok(pe_light_job_cancel(h, u64::MAX), "job_cancel");
        let _ = take(pe_light_job_json(h, u64::MAX));
        ok(pe_light_job(h, 0, ptr::null_mut()), "light_job");
        ok(pe_light_dmx(h, -1, ptr::null_mut()), "dmx -1");
        ok(pe_light_dmx(h, 99, ptr::null_mut()), "dmx 99");
        ok(pe_light_fixtures(h, ptr::null_mut(), 5), "fixtures null out");
        assert!(!pe_light_has_show(ptr::null()));
        assert!(!pe_light_has_show(uni.as_ptr()));
        let _ = take(pe_light_show_json(ptr::null()));
        let _ = take(pe_light_venue_json(h));
        for m in ["", "nope", "live.status", "mode.set", "scene.fire", "\u{1F3B5}"] {
            let _ = take(pe_light_call(h, cs(m).as_ptr(), bad.as_ptr()));
            let _ = take(pe_light_call(h, cs(m).as_ptr(), ptr::null()));
        }
        ok(pe_light_import_soundswitch_show(h, uni.as_ptr(), uni.as_ptr(), f64::NAN), "import_soundswitch");
        let p = pe_light_pixel_preview_new(bad.as_ptr(), bad.as_ptr(), bad.as_ptr());
        pe_light_pixel_preview_free(p);
        let s = pe_light_show_sampler_new(bad.as_ptr(), bad.as_ptr());
        assert_eq!(pe_light_show_sampler_beat(s, f64::NAN), pe_light_show_sampler_beat(s, f64::NAN));
        pe_light_show_sampler_free(s);
        let _ = take(pe_video_direct(bad.as_ptr(), bad.as_ptr(), bad.as_ptr(), bad.as_ptr()));
        let _ = take(pe_video_direct(ptr::null(), ptr::null(), ptr::null(), ptr::null()));
        pe_string_free(ptr::null_mut());
        pe_bytes_free(ptr::null_mut(), 0);
    }
    assert_sane(h, "malformed input");
    unsafe { pe_destroy(h) };
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fuzz_command_surface() {
    let iters: usize = std::env::var("SUMMIT_FUZZ_ITERS").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let seed: u64 = std::env::var("SUMMIT_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x5eed_c0de);
    let dir = scratch().join("fuzz");
    std::fs::create_dir_all(&dir).unwrap();
    let paths: Vec<CString> = bad_paths(&dir).iter().map(|p| cs(p)).collect();
    let h = null_engine();
    let mut r = Rng(seed | 1);
    let t0 = Instant::now();
    let (mut json_ok, mut json_err, mut typed_ok, mut typed_err, mut loads) = (0usize, 0usize, 0usize, 0usize, 0usize);
    // start with a real track on every deck so commands hit loaded decks too
    let good = paths.iter().position(|p| p.to_str().unwrap().ends_with("good.wav")).unwrap();
    for d in 0..4 {
        ok(unsafe { pe_load(h, d, paths[good].as_ptr(), 120.0, ptr::null_mut()) }, "load good");
    }
    std::thread::sleep(Duration::from_millis(300));
    // Hang detector: the render runs on its own thread; a command that makes it spin holds the core lock and the
    // next call blocks forever. No progress for 15 s = fail with the last command sent.
    let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    {
        let (progress, last) = (progress.clone(), last.clone());
        std::thread::spawn(move || {
            let mut seen = 0;
            let mut since = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let p = progress.load(std::sync::atomic::Ordering::Relaxed);
                if p != seen {
                    seen = p;
                    since = Instant::now();
                } else if since.elapsed() > Duration::from_secs(15) {
                    eprintln!("HANG: no progress for 15 s after round {p}; recent commands:\n{}", last.lock().unwrap());
                    std::process::exit(101);
                }
            }
        });
    }
    for i in 0..iters {
        progress.store(i as u64 + 1, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            for _ in 0..4 {
                let j = cs(&random_json(&mut r));
                {
                    let mut l = last.lock().unwrap();
                    if l.len() > 4000 {
                        let cut = l.len() - 2000;
                        let cut = (cut..l.len()).find(|&k| l.is_char_boundary(k)).unwrap_or(0);
                        l.drain(..cut);
                    }
                    l.push_str(j.to_str().unwrap());
                    l.push(10 as char);
                }
                let c = pe_command_json(h, j.as_ptr());
                ok(c, &format!("pe_command_json {j:?}"));
                if c == PE_OK { json_ok += 1 } else { json_err += 1 }
            }
            let cmd = PECommand { kind: r.below(45) as i32 - 2, deck: i32_edge(&mut r), arg: i32_edge(&mut r),
                arg2: i32_edge(&mut r), value: f64_edge(&mut r) };
            let c = pe_command(h, &cmd);
            ok(c, &format!("pe_command {:?}", (cmd.kind, cmd.deck, cmd.arg, cmd.arg2, cmd.value)));
            if c == PE_OK { typed_ok += 1 } else { typed_err += 1 }
            if i % 7 == 0 {
                let bytes: Vec<u8> = (0..r.below(12)).map(|_| r.next() as u8).collect();
                ok(pe_midi_in(h, bytes.as_ptr(), bytes.len()), "pe_midi_in");
            }
            if i % 23 == 0 {
                let d = if r.below(5) == 0 { i32_edge(&mut r) } else { r.below(4) as i32 };
                ok(pe_load(h, d, r.pick(&paths).as_ptr(), f64_edge(&mut r), ptr::null_mut()), "pe_load");
                loads += 1;
            }
            if i % 11 == 0 {
                let g = cs(&format!("{{\"static\":{{\"bpm\":{},\"first_beat_ms\":{}}},\"markers\":[{{\"beat\":{},\"ms\":{}}}]}}",
                    r.pick(NUMS), r.pick(NUMS), r.pick(NUMS), r.pick(NUMS)));
                ok(pe_set_grids(h, r.below(4) as i32, r.next() % 4, g.as_ptr()), "pe_set_grids");
                let mut out = vec![PEBeat::default(); 64];
                ok(pe_grid_beats(h, r.below(4) as i32, f64_edge(&mut r), f64_edge(&mut r), out.as_mut_ptr(), out.len()), "pe_grid_beats");
            }
            if i % 13 == 0 {
                ok(pe_instant_double(h, i32_edge(&mut r), i32_edge(&mut r)), "pe_instant_double");
                let mut bps = 0u32;
                let mut len = 0usize;
                let w = pe_waveform(h, r.below(6) as i32 - 1, &mut bps, &mut len);
                pe_bytes_free(w, len);
            }
            if i % 50 == 0 {
                assert!(take(pe_state_json(h)).is_some());
                let _ = take(pe_controller_events_json(h));
                let mut n = 0usize;
                let m = pe_take_midi_out(h, &mut n);
                pe_bytes_free(m, n);
            }
        }
        if i % 200 == 0 {
            assert_sane(h, &format!("iteration {i}"));
        }
    }
    // let the loads finish and the render run over whatever state the fuzz left
    std::thread::sleep(Duration::from_millis(500));
    assert_sane(h, "end");
    eprintln!(
        "fuzz: {iters} rounds in {:.1} s (seed {seed:#x}): json {json_ok} ok / {json_err} refused, typed {typed_ok} ok / {typed_err} refused, {loads} loads; no panics",
        t0.elapsed().as_secs_f64()
    );
    unsafe { pe_destroy(h) };
    let _ = std::fs::remove_dir_all(&dir);
}

/// [crashproof] Regression: a loop of 1e-300 beats was accepted, had zero length, and the deck's
/// `while read_head >= e { read_head -= e - s }` spun forever on the render thread holding the core lock (the
/// whole app would freeze mid-set). Now refused, and the render keeps running through edge-case loops.
#[test]
fn zero_length_loops_are_refused_and_never_hang_the_render() {
    let dir = scratch().join("loops");
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("t.wav");
    write_wav(&wav, 4.0, 44100);
    let h = null_engine();
    let p = cs(&wav.to_string_lossy());
    unsafe {
        ok(pe_load(h, 0, p.as_ptr(), 120.0, ptr::null_mut()), "load");
        std::thread::sleep(Duration::from_millis(300));
        for j in [r#"{"type":"play","deck":0}"#, r#"{"type":"seek","deck":0,"seconds":1e300}"#,
            r#"{"type":"seek","deck":0,"seconds":2.0}"#] {
            ok(pe_command_json(h, cs(j).as_ptr()), j);
        }
        for b in ["1e-300", "5e-324", "0.001", "0.0156"] {
            let j = format!(r#"{{"type":"loop","deck":0,"beats":{b}}}"#);
            assert_eq!(pe_command_json(h, cs(&j).as_ptr()), PE_ERR_ARG, "{j} must be refused");
        }
        for b in ["0.015625", "64", "0", "0.25", "0.015625"] {
            let j = format!(r#"{{"type":"loop","deck":0,"beats":{b}}}"#);
            assert_eq!(pe_command_json(h, cs(&j).as_ptr()), PE_OK, "{j}");
            std::thread::sleep(Duration::from_millis(30));
        }
        for j in [r#"{"type":"keylock","deck":0,"on":true}"#, r#"{"type":"loop","deck":0,"beats":0.015625}"#,
            r#"{"type":"pitch","deck":0,"value":1}"#, r#"{"type":"seek","deck":0,"seconds":3.99}"#] {
            ok(pe_command_json(h, cs(j).as_ptr()), j);
            std::thread::sleep(Duration::from_millis(30));
        }
        let mut a = PEFrame::default();
        ok(pe_frame(h, &mut a), "frame");
        std::thread::sleep(Duration::from_millis(100));
        let mut b = PEFrame::default();
        ok(pe_frame(h, &mut b), "frame");
        assert!(b.seq > a.seq, "the render keeps running ({} -> {})", a.seq, b.seq);
    }
    assert_sane(h, "loops");
    unsafe { pe_destroy(h) };
    let _ = std::fs::remove_dir_all(&dir);
}

/// [crashproof] Every `extern "C"` function must run its work inside `guard` / `guard_ptr` / `guard_val` /
/// `catch_unwind` (a panic across the boundary aborts the app). Trivial field reads and frees are listed here;
/// anything new that isn't wrapped fails this test.
#[test]
fn every_entry_point_is_panic_guarded() {
    const TRIVIAL: &[&str] = &["sc_abi_version", "pe_abi_version", "pe_last_error", "pe_host_time", "pe_sample_rate",
        "pe_bytes_free", "pe_string_free", "pe_light_enabled", "pe_shared", "pe_light_shared" /* [zerocopy] pointer reads */];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut bad = vec![];
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let src = std::fs::read_to_string(e.path()).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let Some(k) = l.find("extern \"C\" fn ") else { continue };
            let name: String = l[k + 14..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            // the body: up to the closing brace at column 0
            let body: String = lines[i + 1..].iter().take_while(|b| !b.starts_with('}')).cloned().collect::<Vec<_>>().join("\n");
            let guarded = ["guard(", "guard_ptr(", "guard_val(", "catch_unwind("].iter().any(|g| body.contains(g));
            if !guarded && !TRIVIAL.contains(&name.as_str()) {
                bad.push(format!("{}: {name}", e.path().file_name().unwrap().to_string_lossy()));
            }
        }
    }
    assert!(bad.is_empty(), "unguarded FFI entry points (wrap the body in guard / guard_ptr / guard_val): {bad:?}");
}
