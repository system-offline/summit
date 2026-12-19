//! [fidelity] The fidelity ledger over the C ABI: `pe_fidelity_json` (per deck + master, ranked; a few
//! times a second at most) and `pe_fidelity_set_source` (the app's source analysis for a deck's load,
//! from `sc_call("fidelity.source")`). Header section "fidelity ledger" in perform_engine.h.

use std::ffi::c_char;
use std::ptr;

use perform_engine::fidelity::RecFacts;

use super::{cstr, guard, guard_ptr, into_c_string, set_error, PEEngine, PE_ERR_ARG, PE_ERR_NULL, PE_OK};

/// The ledger JSON (perform_engine::fidelity::Ledger): {"decks":[{deck, loaded, level, items[], source,
/// file_rate, tp_10s, tp_60s}], "master":{level, items[], tp_10s, tp_60s, overs_60s, lufs_m, lufs_s, ...}}.
#[no_mangle]
pub unsafe extern "C" fn pe_fidelity_json(h: *const PEEngine) -> *mut c_char {
    if h.is_null() {
        set_error("null engine handle");
        return ptr::null_mut();
    }
    let p = &*h;
    guard_ptr(|| {
        let rec = RecFacts::from_status(&p.rec.status());
        into_c_string(serde_json::to_string(&p.engine.fidelity(rec)).unwrap_or_default())
    })
}

/// Source analysis JSON (summit_analysis::fidelity::SourceFidelity) for `deck`'s load `gen`.
#[no_mangle]
pub unsafe extern "C" fn pe_fidelity_set_source(h: *const PEEngine, deck: i32, gen: u64, json: *const c_char) -> i32 {
    if h.is_null() {
        set_error("null engine handle");
        return PE_ERR_NULL;
    }
    let p = &*h;
    guard(|| {
        let s = match cstr(json, "json") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return PE_ERR_ARG;
            }
        };
        match p.engine.set_source_fidelity(deck.clamp(0, 255) as u8, gen, s) {
            Ok(()) => PE_OK,
            Err(e) => {
                set_error(e);
                PE_ERR_ARG
            }
        }
    })
}
