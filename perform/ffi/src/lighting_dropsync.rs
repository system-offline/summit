//! [dropsync] The show ↔ audio link over the FFI (perform/DROPSYNC.md, `perform_lighting::dropsync`):
//!
//! - `pe_light_call` methods
//!   - `dropsync.put {track_id, grid?, drops: [{ms, from}]}`: what the generator must know about the
//!     track before it generates (the deck grid, drops to anchor on); `dropsync.get`, `dropsync.remove`.
//!   - `dropsync.check {track_id, ref: {grid?, analysis_drops, cues}}` → the saved show's sync report;
//!     `dropsync.check_many {refs: {<track_id>: ref}}` → `[report]` (shows that don't load are left out).
//! - `pe_light_follow_grid(h, deck, on)`: the show on a deck follows the deck's grid as the engine
//!   has it now (section starts stay on their audio time, beats ride the grid's); off = its own clock.

use std::ffi::c_char;

use perform_lighting::dropsync::{self, SyncHints, SyncRef};
use perform_lighting::Show;
use serde_json::{json, Value};

use super::{guard_ptr, into_c_string, set_error, PEEngine};

pub fn call(m: &str, p: &Value) -> Result<Value, String> {
    let id = || p.get("track_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).ok_or_else(|| "track_id required".to_string());
    let sync_ref = |v: Option<&Value>| -> Result<SyncRef, String> {
        match v {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("ref: {e}")),
            _ => Ok(SyncRef::default()),
        }
    };
    match m {
        "dropsync.put" => {
            let h: SyncHints = serde_json::from_value(p.clone()).map_err(|e| format!("hints: {e}"))?;
            dropsync::save_hints(id()?, &h)?;
            Ok(json!({"drops": h.drops.len(), "grid": h.grid.is_some()}))
        }
        "dropsync.get" => Ok(dropsync::load_hints(id()?).map(|h| serde_json::to_value(h).unwrap_or(Value::Null)).unwrap_or(Value::Null)),
        "dropsync.remove" => Ok(json!(dropsync::remove_hints(id()?))),
        "dropsync.check" => {
            let show = Show::load(id()?)?;
            Ok(serde_json::to_value(dropsync::check(&show, &sync_ref(p.get("ref"))?)).map_err(|e| e.to_string())?)
        }
        "dropsync.check_many" => {
            let refs = p.get("refs").and_then(|v| v.as_object()).ok_or("refs required")?;
            let mut out = Vec::with_capacity(refs.len());
            for (id, r) in refs {
                let Ok(show) = Show::load(id) else { continue };
                out.push(serde_json::to_value(dropsync::check(&show, &sync_ref(Some(r))?)).map_err(|e| e.to_string())?);
            }
            Ok(Value::Array(out))
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}

/// The show on `deck` (0/1) follows the deck's grid as the engine has it now (`on`), or its own
/// clock (`!on`). Call after the deck's grids are set and whenever they change (grid edit,
/// Static/Dynamic). Returns JSON `{"following", "beats", "shift_ms", "track_id"}` (`shift_ms` = how far
/// the grid moves the show at most; 0 when the show already sits on it); NULL on error. Free with
/// pe_string_free. A no-op answer while lighting is off.
#[no_mangle]
pub unsafe extern "C" fn pe_light_follow_grid(h: *const PEEngine, deck: i32, on: bool) -> *mut c_char {
    if h.is_null() {
        set_error("null engine handle");
        return std::ptr::null_mut();
    }
    if !(0..perform_lighting::DECKS as i32).contains(&deck) {
        set_error(format!("deck must be 0..{}, got {deck}", perform_lighting::DECKS - 1));
        return std::ptr::null_mut();
    }
    let p = &*h;
    guard_ptr(|| {
        let d = deck as usize;
        let gen = p.engine.frame().load_gen[d];
        let beats: Vec<f64> = if on { p.engine.grid_beats(d as u8, 0.0, 3599.0).into_iter().map(|b| b.0 * 1000.0).collect() } else { Vec::new() };
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let on_now = l.system.is_some();
        let track = l.follow.engine_loads.lock().unwrap_or_else(|e| e.into_inner())[d].as_ref().filter(|x| x.1 == gen).map(|x| x.0.clone());
        drop(l); // the show is read below: not under the lock Blackout may need
        let following = on && beats.len() >= 8 && on_now;
        let shift = if following {
            track.as_deref().and_then(|id| Show::load(id).ok()).and_then(|s| dropsync::build_warp(&s, &beats)).map(|w| w.max_shift_ms()).unwrap_or(0.0)
        } else {
            0.0
        };
        let n = beats.len();
        if let Some(s) = &p.light.lock().unwrap_or_else(|e| e.into_inner()).system {
            s.set_deck_grid(d, if following { Some((gen, beats)) } else { None });
        }
        into_c_string(json!({"following": following, "beats": n, "shift_ms": shift, "track_id": track}).to_string())
    })
}
