//! C ABI over summit_core (feature `core`): Summit's library database, scanner and analysis queue.
//! Header: perform/ffi/include/summit_core.h. Swift: mac/Sources/PerformEngine/Core.swift.
//!
//! One generic entry point, `sc_call(h, method, params_json)`, carries every library method (see
//! `summit_core::api::METHODS`), so new methods never change the ABI. Bulk binary data (artwork, waveforms) has
//! its own functions. Every function may be called from any thread; `sc_close` must be the last call on a handle.

use std::ffi::c_char;
use std::ptr;

use summit_core::Core;

use super::{cstr, guard_ptr, into_bytes, into_c_string, set_error};

pub const SC_ABI_VERSION: u32 = 1;

/// Opaque handle.
pub struct SCCore {
    core: Core,
}

#[no_mangle]
pub extern "C" fn sc_abi_version() -> u32 {
    SC_ABI_VERSION
}

/// Open (creating and migrating if needed) the database at `db_path`. NULL on failure (`pe_last_error`).
#[no_mangle]
pub unsafe extern "C" fn sc_open(db_path: *const c_char) -> *mut SCCore {
    let path = match cstr(db_path, "db_path") {
        Ok(p) => p.to_string(),
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    guard_ptr(|| match Core::open(&path) {
        Ok(core) => {
            // Summit's analyzers (beatgrid + structure, key, loudness, waveform) on the job queue; workers start
            // with the `analysis.start` method.
            summit_analysis::core_adapter::register_all(&core.analysis, Default::default());
            Box::into_raw(Box::new(SCCore { core }))
        }
        Err(e) => {
            set_error(e.to_string());
            ptr::null_mut()
        }
    })
}

/// Stop the watcher and analysis workers and close the database. NULL is a no-op.
#[no_mangle]
pub unsafe extern "C" fn sc_close(h: *mut SCCore) {
    if !h.is_null() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(Box::from_raw(h))));
    }
}

/// Call a library method. `params_json` may be NULL (= `{}`). Returns `{"ok": result}` or `{"error": "…"}`;
/// never NULL unless `h` or `method` is. Free with `pe_string_free`.
#[no_mangle]
pub unsafe extern "C" fn sc_call(
    h: *const SCCore,
    method: *const c_char,
    params_json: *const c_char,
) -> *mut c_char {
    if h.is_null() {
        set_error("null core handle");
        return ptr::null_mut();
    }
    let method = match cstr(method, "method") {
        Ok(m) => m,
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    let params = if params_json.is_null() {
        "{}"
    } else {
        cstr(params_json, "params_json").unwrap_or("{}")
    };
    let core = &(*h).core;
    // --- Export agent: "export.*" goes to perform/export (rekordbox XML, CDJ/XDJ USB).
    if summit_export::api::handles(method) {
        return guard_ptr(|| into_c_string(summit_export::api::call_json(&core.db, method, params)));
    }
    // --- end Export agent
    // --- Grid editor agent: grid.edit / grid.tap / cues.plan_info (pure grid math in summit_analysis).
    if summit_analysis::core_adapter::handles(method) {
        return guard_ptr(|| into_c_string(summit_analysis::core_adapter::call_json(method, params)));
    }
    // --- end Grid editor agent
    guard_ptr(|| into_c_string(summit_core::api::call_json(core, method, params)))
}

/// Cover art bytes (JPEG/PNG as embedded in the file) for an artwork id. NULL if none (len 0).
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_artwork(
    h: *const SCCore,
    artwork_id: i64,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        return ptr::null_mut();
    }
    let core = &(*h).core;
    guard_ptr(
        || match summit_core::scan::artwork_bytes(&core.db, artwork_id) {
            Ok(Some((bytes, _mime))) => into_bytes(bytes, out_len),
            Ok(None) => ptr::null_mut(),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        },
    )
}

/// A stored waveform: `resolution` = "overview" | "detail" | "hires". Writes bins per second to
/// `out_bins_per_second`; bytes in the stored format (rgb3band_u8: 3 bytes per bin). NULL if none.
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_waveform(
    h: *const SCCore,
    track_id: i64,
    resolution: *const c_char,
    out_bins_per_second: *mut f64,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        return ptr::null_mut();
    }
    let Ok(res) = cstr(resolution, "resolution") else {
        return ptr::null_mut();
    };
    let core = &(*h).core;
    guard_ptr(|| {
        match core
            .db
            .read(|c| summit_core::library::waveform(c, track_id, res))
        {
            Ok(Some((_fmt, bps, data))) => {
                if !out_bins_per_second.is_null() {
                    *out_bins_per_second = bps;
                }
                into_bytes(data, out_len)
            }
            Ok(None) => ptr::null_mut(),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        }
    })
}

/// The library listing (same query as the `tracks.list` method, `query_json` NULL = all) in the compact binary
/// row format of `summit_core::library::encode_rows` ("SCT1"). NULL on error (`pe_last_error`).
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_tracks(
    h: *const SCCore,
    query_json: *const c_char,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        set_error("null core handle");
        return ptr::null_mut();
    }
    let q: summit_core::library::ListQuery = if query_json.is_null() {
        Default::default()
    } else {
        match cstr(query_json, "query_json").map(|s| serde_json::from_str(s)) {
            Ok(Ok(q)) => q,
            Ok(Err(e)) => {
                set_error(format!("query_json: {e}"));
                return ptr::null_mut();
            }
            Err(e) => {
                set_error(e);
                return ptr::null_mut();
            }
        }
    };
    let core = &(*h).core;
    guard_ptr(
        || match core.db.read(|c| summit_core::library::list_tracks(c, &q)) {
            Ok(rows) => into_bytes(summit_core::library::encode_rows(&rows), out_len),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        },
    )
}
