//! JSON methods for the Controllers screen (`pe_controller_call` in perform_ffi). Replies are the
//! `ok` value; errors are strings. Methods that need no engine work with `engine = None`.
//!
//! | method | params | reply |
//! |---|---|---|
//! | `actions` | – | every Summit function a control can do ([`ACTIONS`]) |
//! | `builtin` | – | the built-in maps |
//! | `rekordbox.list` | `{dir?}` | rekordbox's CSV maps (`file`, `path`, `name`) |
//! | `rekordbox.import` | `{path}` | `{map, mapped, leds, unmapped}` (read-only) |
//! | `map.validate` | `{map}` | `true` |
//! | `state` | – | ports, connection, active map summary, shift, vinyl, learn, revision |
//! | `map.get` | – | the active map |
//! | `map.set` | `{map}` | `true` (LEDs resent) |
//! | `map.set_inputs` | `{inputs}` | `true` (edit / delete / undo) |
//! | `monitor` | `{since}` | entries newer than `since` |
//! | `learn.arm` | `{action, deck?, params?, layer?, label?}` | `true` |
//! | `learn.cancel` | – | `true` |
//! | `connect` | `{port, map?}` | `true` (map applied first) |
//! | `units.set` | `{dir?, prefs: {port: {auto, jog_ticks?, leave_levels}}}` | `true` (known units connect by themselves from here on) |
//! | `jog.measure` | `{on}` | the ticks counted (one turn of the jog; nothing plays meanwhile) |
//! | `jog.ticks` | – | the count so far (null: not counting) |
//! | `events` | – | controller requests for the app (load, browse) — also merged into `take_controller_events` |

use std::path::Path;

use serde_json::{json, Value};

use super::map::{builtin_maps, ControllerMap, ACTIONS};
use super::rekordbox;
use super::runner::LearnTarget;
use crate::engine::Engine;

fn param<'a>(p: &'a Value, k: &str) -> Result<&'a Value, String> {
    p.get(k).ok_or_else(|| format!("missing \"{k}\""))
}

fn map_param(p: &Value) -> Result<ControllerMap, String> {
    let m = param(p, "map")?;
    let m: ControllerMap = serde_json::from_value(m.clone()).map_err(|e| format!("bad controller map: {e}"))?;
    m.validate()?;
    Ok(m)
}

/// Methods that need no engine.
pub fn call_static(method: &str, p: &Value) -> Option<Result<Value, String>> {
    Some(match method {
        "actions" => Ok(serde_json::to_value(ACTIONS).unwrap_or_default()),
        "builtin" => Ok(serde_json::to_value(builtin_maps()).unwrap_or_default()),
        "rekordbox.list" => {
            let dir = p.get("dir").and_then(|v| v.as_str()).map(Path::new);
            rekordbox::list(dir).map(|v| serde_json::to_value(v).unwrap_or_default())
        }
        "rekordbox.import" => (|| {
            let path = param(p, "path")?.as_str().ok_or("path must be a string")?;
            rekordbox::import_file(Path::new(path)).map(|r| serde_json::to_value(r).unwrap_or_default())
        })(),
        "map.validate" => map_param(p).map(|_| json!(true)),
        _ => return None,
    })
}

impl Engine {
    /// Controllers-screen API over the engine's controller runner (see the module table).
    pub fn controller_call(&self, method: &str, p: &Value) -> Result<Value, String> {
        let r = self.controller_call_inner(method, p);
        // [akdecks] an edit (map, bindings, learn, connect…) moves the Controllers change counter
        if !matches!(method, "state" | "monitor" | "map.get" | "events" | "jog.ticks") {
            self.inner.ctl_changed();
        }
        r
    }

    fn controller_call_inner(&self, method: &str, p: &Value) -> Result<Value, String> {
        if let Some(r) = call_static(method, p) {
            return r;
        }
        let inner = &self.inner;
        match method {
            "state" => {
                let ports = self.midi_ports();
                let (connected, port) = self.midi_connection();
                let r = inner.mapper.lock().unwrap_or_else(|e| e.into_inner());
                let m = r.map();
                Ok(json!({
                    "ports": ports,
                    "connected": connected,
                    "port": port,
                    "map": {"id": m.id, "name": m.name, "source": m.source, "ports": m.ports,
                            "decks": m.decks, "inputs": m.inputs.len(), "outputs": m.outputs.len()},
                    "revision": r.revision,
                    "shift": r.shift,
                    "vinyl": r.vinyl,
                    "learn": r.learn_state(),
                    "jog_measure": r.jog_measured(),
                    "jog_ticks": m.options.jog_ticks_per_rev,
                }))
            }
            "map.get" => Ok(serde_json::to_value(inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).map()).unwrap_or_default()),
            "map.set" => {
                let m = map_param(p)?;
                inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).set_map(m);
                inner.force_leds.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(json!(true))
            }
            "map.set_inputs" => {
                let inputs = serde_json::from_value(param(p, "inputs")?.clone()).map_err(|e| format!("bad inputs: {e}"))?;
                inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).set_inputs(inputs)?;
                Ok(json!(true))
            }
            "monitor" => {
                let since = p.get("since").and_then(|v| v.as_u64()).unwrap_or(0);
                Ok(serde_json::to_value(inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).monitor_since(since)).unwrap_or_default())
            }
            "learn.arm" => {
                let t: LearnTarget = serde_json::from_value(p.clone()).map_err(|e| format!("bad learn target: {e}"))?;
                inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).learn_arm(t)?;
                Ok(json!(true))
            }
            "learn.cancel" => {
                inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).learn_cancel();
                Ok(json!(true))
            }
            "units.set" => {
                let prefs: std::collections::HashMap<String, super::units::UnitPrefs> =
                    serde_json::from_value(p.get("prefs").cloned().unwrap_or(json!({}))).map_err(|e| format!("bad unit settings: {e}"))?;
                let port = inner.mapped_port.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let now = port.as_ref().and_then(|p| prefs.get(p).cloned());
                let standard = {
                    let mut u = inner.units.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(d) = p.get("dir").and_then(|v| v.as_str()) {
                        u.dir = Some(d.into());
                    }
                    let had = port.as_ref().is_some_and(|p| u.prefs(p).jog_ticks.is_some());
                    u.prefs = prefs;
                    u.ready = true;
                    // The measured jog was taken back: the map's own size again.
                    let none = now.as_ref().is_none_or(|x| x.jog_ticks.is_none());
                    port.filter(|_| had && none).and_then(|p| u.map_for(&p)).map(|m| m.options.jog_ticks_per_rev)
                };
                if let Some(t) = standard {
                    inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).set_jog_ticks(t);
                }
                // The unit in use follows at once.
                if let Some(x) = now {
                    let mut r = inner.mapper.lock().unwrap_or_else(|e| e.into_inner());
                    r.leave_levels = x.leave_levels;
                    if let Some(t) = x.jog_ticks.filter(|t| super::units::JOG_TICKS.contains(t)) {
                        r.set_jog_ticks(t);
                    }
                }
                Ok(json!(true))
            }
            "jog.measure" => {
                let on = param(p, "on")?.as_bool().ok_or("on must be true or false")?;
                Ok(json!(inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).measure_jog(on)))
            }
            "jog.ticks" => Ok(json!(inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).jog_measured())),
            "connect" => {
                if p.get("map").is_some_and(|m| !m.is_null()) {
                    let m = map_param(p)?;
                    inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).set_map(m);
                }
                let port = p.get("port").and_then(|v| v.as_str());
                self.connect_midi(port)?;
                Ok(json!(true))
            }
            "events" => Ok(serde_json::to_value(inner.mapper.lock().unwrap_or_else(|e| e.into_inner()).take_events()).unwrap_or_default()),
            _ => Err(format!("unknown controller method \"{method}\"")),
        }
    }
}
