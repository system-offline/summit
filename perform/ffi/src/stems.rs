//! C ABI for stems (feature `stems`, perform/STEMS.md): separation jobs and the cache (crate
//! perform_stems), and attaching stems to decks. Per-stem mute/solo/level are ordinary engine
//! commands through `pe_command_json`: `{"type":"stem","deck":0,"stem":0..3,"action":"toggle"}`
//! (stems: 0 vocals, 1 drums, 2 bass, 3 inst; actions toggle | on | off | solo | reset).
//! Every function may be called from any thread.

use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::ptr;

use perform_stems::Service;

use super::{cstr, engine, guard, guard_ptr, into_c_string, set_error, PEEngine, PE_ERR_ARG, PE_ERR_NULL, PE_OK};

unsafe fn path_arg(p: *const c_char) -> Result<PathBuf, i32> {
    match cstr(p, "path") {
        Ok(s) => Ok(PathBuf::from(s)),
        Err(m) => {
            set_error(m);
            Err(PE_ERR_ARG)
        }
    }
}

/// Worker, running job, queue, recent jobs, cache size, stems in memory, per-deck attach state:
/// {"worker":{"state","runtime","model","device","mlx","load_ms","error","python","weights_dir",
/// "weights_bytes","pid"},"paused":bool,"running":{"path","stage","progress","elapsed_ms"}|null,"queue":[paths],
/// "recent":[{"path","ok","error","total_ms","separate_ms","bytes","finished"}],
/// "cache":{"dir","tracks","bytes"},"memory":[sets,bytes],"decks":[{"deck","path","state","error","load_ms"}]}.
/// Free with pe_string_free.
#[no_mangle]
pub extern "C" fn pe_stems_status_json() -> *mut c_char {
    guard_ptr(|| into_c_string(serde_json::to_string(&Service::global().status()).unwrap_or_default()))
}

/// One track: {"state":"none|queued|running|ready|error","progress","stage","error","meta":{model,
/// duration, decode_ms, separate_ms, encode_ms, total_ms, bytes, files, residual_db, levels_db, ...}|null}.
#[no_mangle]
pub unsafe extern "C" fn pe_stems_track_json(path: *const c_char) -> *mut c_char {
    let Ok(p) = path_arg(path) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&Service::global().track_status(&p)).unwrap_or_default()))
}

/// Queue a track for separation. `front`: next up (on demand); else behind the queue (batch).
#[no_mangle]
pub unsafe extern "C" fn pe_stems_prepare(path: *const c_char, front: bool) -> i32 {
    let p = match path_arg(path) {
        Ok(p) => p,
        Err(e) => return e,
    };
    guard(|| match Service::global().prepare(&p, front) {
        Ok(()) => PE_OK,
        Err(m) => {
            set_error(m);
            PE_ERR_ARG
        }
    })
}

/// Queue many tracks (JSON array of paths) in the background. Returns how many were queued.
#[no_mangle]
pub unsafe extern "C" fn pe_stems_prepare_batch(paths_json: *const c_char) -> i32 {
    let s = match cstr(paths_json, "paths_json") {
        Ok(s) => s,
        Err(m) => {
            set_error(m);
            return PE_ERR_ARG;
        }
    };
    let paths: Vec<PathBuf> = match serde_json::from_str::<Vec<String>>(s) {
        Ok(v) => v.into_iter().map(PathBuf::from).collect(),
        Err(e) => {
            set_error(format!("paths_json: {e}"));
            return PE_ERR_ARG;
        }
    };
    guard(|| Service::global().prepare_batch(&paths) as i32)
}

/// Cancel one track (queued or running), or everything but what a deck waits for (path NULL).
#[no_mangle]
pub unsafe extern "C" fn pe_stems_cancel(path: *const c_char) -> i32 {
    let p = if path.is_null() {
        None
    } else {
        match path_arg(path) {
            Ok(p) => Some(p),
            Err(e) => return e,
        }
    };
    guard(|| {
        Service::global().cancel(p.as_deref());
        PE_OK
    })
}

/// Live mode: while paused, background (batch) separation jobs stay queued and don't start; jobs
/// asked for on demand (`pe_stems_prepare` with `front`, auto-prepare on load) still run. A job that
/// is already running finishes. `"paused"` in `pe_stems_status_json` reflects it.
#[no_mangle]
pub extern "C" fn pe_stems_set_paused(paused: bool) -> i32 {
    guard(|| {
        Service::global().set_paused(paused);
        PE_OK
    })
}

/// [perflib] Held while a deck plays (the same signal as analysis): batch separation waits, the running track
/// finishes, on-demand jobs still run. `"held"` in `pe_stems_status_json` reflects it.
#[no_mangle]
pub extern "C" fn pe_stems_set_held(held: bool) -> i32 {
    guard(|| {
        Service::global().set_held(held);
        PE_OK
    })
}

/// Delete a track's cached stems.
#[no_mangle]
pub unsafe extern "C" fn pe_stems_remove(path: *const c_char) -> i32 {
    let p = match path_arg(path) {
        Ok(p) => p,
        Err(e) => return e,
    };
    guard(|| match Service::global().remove(&p) {
        Ok(()) => PE_OK,
        Err(m) => {
            set_error(m);
            PE_ERR_ARG
        }
    })
}

/// Call right after `pe_load` (same path, the `gen` it returned): attaches the track's stems to the
/// deck as soon as the load and the stems are both ready. `auto_prepare`: separate them now
/// (front of the queue) if they aren't cached. Also call it after "Prepare stems" on a loaded
/// track to attach when done.
#[no_mangle]
pub unsafe extern "C" fn pe_stems_deck_loaded(h: *const PEEngine, deck: i32, path: *const c_char, gen: u64, auto_prepare: bool) -> i32 {
    if engine(h).is_none() {
        return PE_ERR_NULL;
    }
    let p = match path_arg(path) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if !(0..perform_engine::command::DECKS as i32).contains(&deck) {
        set_error(format!("no deck {deck}"));
        return PE_ERR_ARG;
    }
    let e = (*h).engine.clone();
    guard(|| {
        Service::global().want_on_deck(&e, deck as u8, Path::new(&p), gen, auto_prepare);
        PE_OK
    })
}

/// A deck's stems: {"ready","active","on":[4 bools],"level":[4]} (order vocals, drums, bass, inst).
#[no_mangle]
pub unsafe extern "C" fn pe_stems_deck_json(h: *const PEEngine, deck: i32) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    if !(0..perform_engine::command::DECKS as i32).contains(&deck) {
        set_error(format!("no deck {deck}"));
        return ptr::null_mut();
    }
    guard_ptr(|| {
        let s = e.stems_snap(deck as u8);
        into_c_string(
            serde_json::json!({"ready": s.ready, "active": s.active, "on": s.on, "level": s.level}).to_string(),
        )
    })
}
