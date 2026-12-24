//! `pe_rec_*` / `pe_health_*`: mix recording, the automatic tracklist, and audio health (watchdog,
//! dropouts) over the C ABI (Recording & Reliability). JSON in and out: these are called a few
//! times a second at most. Header section "recording & reliability" in perform_engine.h.

use std::ffi::c_char;
use std::path::Path;
use std::ptr;

use perform_engine::record::{self, tracklist, RecordOptions};
use perform_engine::OutputTestEvent;

use super::{cstr, guard, guard_ptr, into_c_string, set_error, PEEngine, PE_ERR_ARG, PE_ERR_ENGINE, PE_ERR_NULL, PE_OK};

unsafe fn handle<'a>(h: *const PEEngine) -> Option<&'a PEEngine> {
    if h.is_null() {
        set_error("null engine handle");
        None
    } else {
        Some(&*h)
    }
}

/// Start recording. `opts_json`: {"dir", "name"?, "format"?: "wav_f32"|"wav24"|"wav16"|"flac24"|"flac16",
/// "cue"?: bool, "source"?: {"kind":"master"} | {"kind":"input","device":"XDJ-AZ","left":0}}.
#[no_mangle]
pub unsafe extern "C" fn pe_rec_start(h: *const PEEngine, opts_json: *const c_char) -> i32 {
    let Some(p) = handle(h) else { return PE_ERR_NULL };
    guard(|| {
        let s = match cstr(opts_json, "opts_json") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return PE_ERR_ARG;
            }
        };
        let opts: RecordOptions = match serde_json::from_str(s) {
            Ok(o) => o,
            Err(e) => {
                set_error(format!("bad recording options: {e}"));
                return PE_ERR_ARG;
            }
        };
        match p.rec.start(opts) {
            Ok(_) => PE_OK,
            Err(e) => {
                set_error(e);
                PE_ERR_ENGINE
            }
        }
    })
}

/// Stop: finishes the files and returns the recording's info JSON (NULL + error if not recording).
#[no_mangle]
pub unsafe extern "C" fn pe_rec_stop(h: *const PEEngine) -> *mut c_char {
    let Some(p) = handle(h) else { return ptr::null_mut() };
    guard_ptr(|| match p.rec.stop() {
        Ok(info) => into_c_string(serde_json::to_string(&info).unwrap_or_default()),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    })
}

/// Recorder status JSON (record::RecordStatus): recording, seconds, peak, tracks, last, error…
#[no_mangle]
pub unsafe extern "C" fn pe_rec_status_json(h: *const PEEngine) -> *mut c_char {
    let Some(p) = handle(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&p.rec.status()).unwrap_or_default()))
}

/// Name a file for the tracklist: label_json {"track_id"?, "title"?, "artist"?}.
#[no_mangle]
pub unsafe extern "C" fn pe_rec_label(h: *const PEEngine, path: *const c_char, label_json: *const c_char) -> i32 {
    let Some(p) = handle(h) else { return PE_ERR_NULL };
    guard(|| {
        let (Ok(path), Ok(js)) = (cstr(path, "path"), cstr(label_json, "label_json")) else {
            set_error("path and label_json are required");
            return PE_ERR_ARG;
        };
        match serde_json::from_str::<tracklist::TrackLabel>(js) {
            Ok(l) => {
                p.rec.label(path, l);
                PE_OK
            }
            Err(e) => {
                set_error(format!("bad label: {e}"));
                PE_ERR_ARG
            }
        }
    })
}

/// Recordings in `dir`, newest first (JSON array of RecordingInfo).
#[no_mangle]
pub unsafe extern "C" fn pe_rec_list_json(dir: *const c_char) -> *mut c_char {
    guard_ptr(|| match cstr(dir, "dir") {
        Ok(d) => into_c_string(serde_json::to_string(&record::list_dir(Path::new(d))).unwrap_or_default()),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    })
}

/// Finish recordings a crash left open in `dir` (skips the one recording now). JSON array of paths.
#[no_mangle]
pub unsafe extern "C" fn pe_rec_repair_json(h: *const PEEngine, dir: *const c_char) -> *mut c_char {
    guard_ptr(|| {
        let Ok(d) = cstr(dir, "dir") else {
            set_error("dir is null");
            return ptr::null_mut();
        };
        let live = handle(h).and_then(|p| {
            let s = p.rec.status();
            if s.recording { s.path } else { None }
        });
        let fixed = record::repair_dir(Path::new(d), live.as_deref());
        into_c_string(serde_json::to_string(&fixed).unwrap_or_default())
    })
}

/// A recording's tracklist as "txt" | "cue" | "json" text (from its sidecar).
#[no_mangle]
pub unsafe extern "C" fn pe_rec_export(audio_path: *const c_char, kind: *const c_char) -> *mut c_char {
    guard_ptr(|| {
        let (Ok(path), Ok(kind)) = (cstr(audio_path, "audio_path"), cstr(kind, "kind")) else {
            set_error("audio_path and kind are required");
            return ptr::null_mut();
        };
        let Some(info) = record::read_info(Path::new(path)) else {
            set_error(format!("no tracklist for {path}"));
            return ptr::null_mut();
        };
        let ap = Path::new(&info.path);
        let stem = ap.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let file = ap.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let s = match kind {
            "txt" => tracklist::to_text(&info.tracks),
            "cue" => tracklist::to_cue(&info.tracks, &file, &stem, "Summit"),
            "json" => serde_json::to_string_pretty(&info).unwrap_or_default(),
            k => {
                set_error(format!("unknown export kind {k:?}"));
                return ptr::null_mut();
            }
        };
        into_c_string(s)
    })
}

/// Input devices with their channel counts (read-only inspection; nothing is opened).
#[no_mangle]
pub extern "C" fn pe_rec_input_devices_json() -> *mut c_char {
    guard_ptr(|| into_c_string(serde_json::to_string(&record::input_devices()).unwrap_or_default()))
}

/// Audio health JSON (health::HealthState): dropouts, overruns, recoveries, events.
#[no_mangle]
pub unsafe extern "C" fn pe_health_json(h: *const PEEngine) -> *mut c_char {
    let Some(p) = handle(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&p.engine.health().state()).unwrap_or_default()))
}

/// Zero the dropout counters (measurements, the health view's reset).
#[no_mangle]
pub unsafe extern "C" fn pe_health_reset(h: *const PEEngine) -> i32 {
    let Some(p) = handle(h) else { return PE_ERR_NULL };
    guard(|| {
        p.engine.health().reset_counters();
        PE_OK
    })
}

/// Write a plain line to this local file for every dropout, overrun, silent buffer and device loss
/// (engine/src/health.rs `HealthLog`). NULL = stop.
#[no_mangle]
pub unsafe extern "C" fn pe_health_log(h: *const PEEngine, path: *const c_char) -> i32 {
    let Some(p) = handle(h) else { return PE_ERR_NULL };
    guard(|| {
        let path = (!path.is_null()).then(|| std::ffi::CStr::from_ptr(path).to_string_lossy().into_owned().into());
        p.engine.set_health_log(path);
        PE_OK
    })
}

/// Simulate a device problem to exercise the watchdog: 0 = the stream reports the device gone
/// (reopen), 1 = all devices gone, 2 = devices back.
#[no_mangle]
pub unsafe extern "C" fn pe_health_test(h: *const PEEngine, kind: i32) -> i32 {
    let Some(p) = handle(h) else { return PE_ERR_NULL };
    guard(|| {
        let e = match kind {
            0 => OutputTestEvent::StreamError,
            1 => OutputTestEvent::NoDevice(true),
            2 => OutputTestEvent::NoDevice(false),
            k => {
                set_error(format!("unknown health test {k}"));
                return PE_ERR_ARG;
            }
        };
        p.engine.output_test_event(e);
        PE_OK
    })
}
