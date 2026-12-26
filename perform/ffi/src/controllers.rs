//! Controllers agent: `pe_controller_call` — one JSON entry point for the Controllers screen
//! (controller maps, MIDI learn, monitor, rekordbox import; perform_engine::controller::api) and
//! the passive Pro DJ Link listener (`prodjlink.*`, crate perform_prodjlink).
//!
//! Reply: `{"ok": value}` or `{"error": "…"}` (never NULL except on allocation failure); free
//! with `pe_string_free`. `h` may be NULL for methods that need no engine (`actions`, `builtin`,
//! `rekordbox.*`, `map.validate`, `prodjlink.*`).
//!
//! Pro DJ Link methods:
//! | method | params | reply |
//! |---|---|---|
//! | `prodjlink.start` | `{simulate?: bool}` | state (listens on UDP 50000–50002, receive only) |
//! | `prodjlink.stop` | – | `true` (threads joined, sockets closed) |
//! | `prodjlink.state` | – | devices, players, deck assignment, counters, rejects, errors |
//! | `prodjlink.assign` | `{deck, player?}` | `true` (player null = automatic) |
//! | `prodjlink.match` | `{player, candidates:[{id,title,artist,duration,bpm}], title?, artist?}` | `MatchResult` |
//! | `prodjlink.set_match` | `{deck, track_id?, bpm?, beat_offset?}` | `true` |

use std::ffi::c_char;
use std::sync::{Arc, Mutex};

use perform_prodjlink::matcher::{rank, Candidate, Query};
use perform_prodjlink::{Listener, Shared};
use serde_json::{json, Value};

use crate::{cstr, engine, into_c_string, PEEngine};

static LINK: Mutex<Option<Listener>> = Mutex::new(None);

/// The running listener's shared state (for the lighting deck source), if on.
pub fn prodjlink_shared() -> Option<Arc<Shared>> {
    LINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| l.shared.clone())
}

/// A lighting deck source over the Pro DJ Link players (None while the listener is off). For the
/// lighting owner: `LightingSystem::start(venue, Box::new(src), settings)`.
#[cfg(feature = "lighting")]
pub fn prodjlink_deck_source() -> Option<perform_prodjlink::LinkDeckSource> {
    prodjlink_shared().map(perform_prodjlink::LinkDeckSource::new)
}

fn prodjlink(method: &str, p: &Value) -> Result<Value, String> {
    let mut g = LINK.lock().unwrap_or_else(|e| e.into_inner());
    match method {
        "prodjlink.start" => {
            let simulate = p.get("simulate").and_then(|v| v.as_bool()).unwrap_or(false);
            if g.is_none() {
                let mut l = if simulate { Listener::offline() } else { Listener::start(None)? };
                if simulate {
                    l.start_simulation()?;
                }
                *g = Some(l);
            }
            let l = g.as_ref().unwrap();
            Ok(l.state())
        }
        "prodjlink.stop" => {
            let l = g.take();
            drop(g);
            drop(l);
            Ok(json!(true))
        }
        "prodjlink.state" => Ok(match g.as_ref() {
            Some(l) => l.state(),
            None => json!({"running": false, "players": [], "devices": []}),
        }),
        "prodjlink.assign" | "prodjlink.set_match" => {
            let l = g.as_ref().ok_or("Pro DJ Link is off")?;
            let deck = p.get("deck").and_then(|v| v.as_u64()).filter(|d| *d < perform_prodjlink::DECKS as u64).ok_or("deck must be 0 to 3")? as usize;
            // what is on that player now: the match is for this track only
            let on = l.shared.deck_players()[deck].and_then(|n| {
                let link = l.shared.link.lock().unwrap_or_else(|e| e.into_inner());
                link.players.get(&n).map(|pl| (n, pl.track_gen))
            });
            let mut decks = l.shared.decks.lock().unwrap_or_else(|e| e.into_inner());
            let a = &mut decks[deck];
            if method == "prodjlink.assign" {
                a.player = p.get("player").and_then(|v| v.as_u64()).map(|n| n as u8);
                a.track_id = None;
                a.bpm = None;
                a.beat_offset = None;
                a.matched = None;
            } else {
                a.track_id = p.get("track_id").and_then(|v| v.as_str()).map(String::from);
                a.bpm = p.get("bpm").and_then(|v| v.as_f64());
                a.beat_offset = p.get("beat_offset").and_then(|v| v.as_f64());
                a.matched = on;
            }
            a.gen += 1;
            Ok(json!(true))
        }
        "prodjlink.match" => {
            let l = g.as_ref().ok_or("Pro DJ Link is off")?;
            let n = p.get("player").and_then(|v| v.as_u64()).ok_or("missing player")? as u8;
            let cands: Vec<Candidate> =
                serde_json::from_value(p.get("candidates").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad candidates: {e}"))?;
            let link = l.shared.link.lock().unwrap_or_else(|e| e.into_inner());
            let pl = link.players.get(&n).ok_or_else(|| format!("no player {n}"))?;
            let q = Query {
                duration: pl.track_length,
                bpm: (pl.bpm > 0.0).then_some(pl.bpm),
                title: p.get("title").and_then(|v| v.as_str()).map(String::from),
                artist: p.get("artist").and_then(|v| v.as_str()).map(String::from),
            };
            Ok(json!({"query": q, "result": rank(&q, &cands, 8)}))
        }
        _ => Err(format!("unknown method \"{method}\"")),
    }
}

/// One JSON call (see the module docs). Never blocks on the audio thread.
///
/// # Safety
/// `h` is NULL or a live engine handle; `method` a NUL-terminated string; `params_json` NULL
/// (= `{}`) or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn pe_controller_call(h: *const PEEngine, method: *const c_char, params_json: *const c_char) -> *mut c_char {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Value, String> {
        let method = cstr(method, "method")?;
        let p: Value = if params_json.is_null() {
            json!({})
        } else {
            serde_json::from_str(cstr(params_json, "params")?).map_err(|e| format!("bad params JSON: {e}"))?
        };
        if method.starts_with("prodjlink.") {
            return prodjlink(method, &p);
        }
        if let Some(r) = perform_engine::controller::api::call_static(method, &p) {
            return r;
        }
        let e = engine(h).ok_or("this method needs the Perform engine (start audio first)")?;
        e.controller_call(method, &p)
    }));
    let v = match r {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"error": e}),
        Err(_) => json!({"error": "panic in pe_controller_call"}),
    };
    into_c_string(v.to_string())
}
