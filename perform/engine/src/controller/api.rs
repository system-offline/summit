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
//! | `units` | – | every controller: `unit`, port, connected, on, map summary, revision, learning |
//! | `unit.add` | `{port, map, virtual?}` | the new unit's number (0 is the main controller) |
//! | `unit.remove` | `{unit}` | `true` |
//! | `unit.on` | `{unit, on}` | `true` (off: lights out, port closed, nothing stays held) |
//! | `unit.midi` | `{unit, bytes}` | `true` (simulated units only: a message from it) |
//! | `unit.plug` | `{unit, on}` | `true` (simulated units only: plugged in or pulled out) |
//! | `units.set` | `{dir?, prefs: {port: {auto, jog_ticks?, leave_levels}}}` | `true` (known units connect by themselves from here on) |
//! | `jog.measure` | `{on}` | the ticks counted (one turn of the jog; nothing plays meanwhile) |
//! | `pads.table` | – | what the pads do in each mode |
//! | `jog.ticks` | – | the count so far (null: not counting) |
//! | `events` | – | controller requests for the app (load, browse) — also merged into `take_controller_events` |
//!
//! `state`, `map.*`, `monitor` and `learn.*` take `unit` (default 0): each controller has its own.

use std::path::Path;
use std::sync::atomic::Ordering;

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
    /// [units] The methods for several controllers.
    fn units_call(&self, method: &str, id: u32, p: &Value) -> Option<Result<Value, String>> {
        Some(match method {
            "units" => Ok(Value::Array(
                self.inner
                    .units()
                    .iter()
                    .map(|u| {
                        let (connected, port) = if u.id == 0 { self.midi_connection() } else { u.connection() };
                        // Switched off, its port is closed: the name it had, so it can be switched on again.
                        let port = port.or_else(|| u.last_port());
                        let r = u.runner();
                        let m = r.map();
                        json!({
                            "unit": u.id,
                            "port": port.or_else(|| (!u.port.is_empty()).then(|| u.port.clone())),
                            "connected": connected,
                            "on": u.on.load(Ordering::SeqCst),
                            "map": {"id": m.id, "name": m.name, "source": m.source, "ports": m.ports, "jogs": m.inputs.iter().any(|b| b.action.starts_with("deck.jog")),
                                    "decks": m.decks, "inputs": m.inputs.len(), "outputs": m.outputs.len()},
                            "revision": r.revision,
                            "learning": r.learning(),
                        })
                    })
                    .collect(),
            )),
            "unit.add" => (|| {
                let port = param(p, "port")?.as_str().ok_or("port must be a string")?;
                let virt = p.get("virtual").and_then(|v| v.as_bool()).unwrap_or(false);
                let id = self.unit_add(port, map_param(p)?, virt)?;
                if virt {
                    self.unit_plug(id, true)?;
                }
                Ok(json!(id))
            })(),
            "unit.remove" => self.unit_remove(id).map(|_| json!(true)),
            "unit.on" => (|| {
                let on = param(p, "on")?.as_bool().ok_or("on must be true or false")?;
                self.unit_switch(id, on).map(|_| json!(true))
            })(),
            "unit.midi" => (|| {
                let b = param(p, "bytes")?.as_array().ok_or("bytes must be a list")?;
                let b: Vec<u8> = b.iter().filter_map(|v| v.as_u64()).map(|v| v as u8).collect();
                self.unit_midi_in(id, &b, None).map(|_| json!(true))
            })(),
            "unit.plug" => (|| {
                let on = param(p, "on")?.as_bool().ok_or("on must be true or false")?;
                self.unit_plug(id, on).map(|_| json!(true))
            })(),
            _ => return None,
        })
    }

    /// Controllers-screen API over the engine's controller runner (see the module table).
    pub fn controller_call(&self, method: &str, p: &Value) -> Result<Value, String> {
        let r = self.controller_call_inner(method, p);
        // [akdecks] an edit (map, bindings, learn, connect…) moves the Controllers change counter
        if !matches!(method, "state" | "units" | "monitor" | "map.get" | "events" | "jog.ticks" | "pads.table") {
            self.inner.ctl_changed();
        }
        r
    }

    fn controller_call_inner(&self, method: &str, p: &Value) -> Result<Value, String> {
        if let Some(r) = call_static(method, p) {
            return r;
        }
        let inner = &self.inner;
        // [units] Which controller: 0 (the main one) unless `unit` says otherwise.
        let id = p.get("unit").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if let Some(r) = self.units_call(method, id, p) {
            return r;
        }
        let unit = inner.unit(id)?;
        match method {
            "state" => {
                let ports = self.midi_ports();
                let (connected, port) = if id == 0 { self.midi_connection() } else { unit.connection() };
                let r = unit.runner();
                let m = r.map();
                Ok(json!({
                    "ports": ports,
                    "unit": id,
                    "on": unit.on.load(Ordering::SeqCst),
                    "connected": connected,
                    "port": port,
                    "map": {"id": m.id, "name": m.name, "source": m.source, "ports": m.ports, "jogs": m.inputs.iter().any(|b| b.action.starts_with("deck.jog")),
                            "decks": m.decks, "inputs": m.inputs.len(), "outputs": m.outputs.len()},
                    "revision": r.revision,
                    "shift": r.shift,
                    "vinyl": r.vinyl,
                    "learn": r.learn_state(),
                    "jog_measure": r.jog_measured(),
                    "jog_ticks": m.options.jog_ticks_per_rev,
                }))
            }
            "map.get" => Ok(serde_json::to_value(unit.runner().map()).unwrap_or_default()),
            "map.set" => {
                let m = map_param(p)?;
                inner.unit_gone(&unit); // nothing stays held under a button that means something else now
                unit.runner().set_map(m);
                unit.force_leds.store(true, Ordering::SeqCst);
                Ok(json!(true))
            }
            "map.set_inputs" => {
                let inputs = serde_json::from_value(param(p, "inputs")?.clone()).map_err(|e| format!("bad inputs: {e}"))?;
                unit.runner().set_inputs(inputs)?;
                Ok(json!(true))
            }
            "monitor" => {
                let since = p.get("since").and_then(|v| v.as_u64()).unwrap_or(0);
                Ok(serde_json::to_value(unit.runner().monitor_since(since)).unwrap_or_default())
            }
            "learn.arm" => {
                let t: LearnTarget = serde_json::from_value(p.clone()).map_err(|e| format!("bad learn target: {e}"))?;
                unit.runner().learn_arm(t)?;
                Ok(json!(true))
            }
            "learn.cancel" => {
                unit.runner().learn_cancel();
                Ok(json!(true))
            }
            "units.set" => {
                let prefs: std::collections::HashMap<String, super::known::UnitPrefs> =
                    serde_json::from_value(p.get("prefs").cloned().unwrap_or(json!({}))).map_err(|e| format!("bad unit settings: {e}"))?;
                let had = {
                    let mut u = inner.known.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(d) = p.get("dir").and_then(|v| v.as_str()) {
                        u.dir = Some(d.into());
                    }
                    u.ready = true;
                    std::mem::replace(&mut u.prefs, prefs.clone())
                };
                // The units in use follow at once.
                for u in inner.units() {
                    let Some(port) = u.mapped.lock().unwrap_or_else(|e| e.into_inner()).clone().or_else(|| u.port_now()) else { continue };
                    let x = prefs.get(&port).cloned();
                    // The measured jog was taken back: the map's own size again.
                    let back = had.get(&port).is_some_and(|h| h.jog_ticks.is_some()) && x.as_ref().is_none_or(|x| x.jog_ticks.is_none());
                    let standard = if back { inner.known.lock().unwrap_or_else(|e| e.into_inner()).map_for(&port).map(|m| m.options.jog_ticks_per_rev) } else { None };
                    let mut r = u.runner();
                    if let Some(t) = standard {
                        r.set_jog_ticks(t);
                    }
                    let Some(x) = x else { continue };
                    r.leave_levels = x.leave_levels;
                    if let Some(t) = x.jog_ticks.filter(|t| super::known::JOG_TICKS.contains(t)) {
                        r.set_jog_ticks(t);
                    }
                }
                Ok(json!(true))
            }
            "jog.measure" => {
                let on = param(p, "on")?.as_bool().ok_or("on must be true or false")?;
                Ok(json!(unit.mapper.lock().unwrap_or_else(|e| e.into_inner()).measure_jog(on)))
            }
            "pads.table" => {
                use super::rekordbox::*;
                use crate::xdjaz_map as az;
                Ok(json!({"modes": PAD_MODES, "pad_fx1": PAD_FX1, "pad_fx2": PAD_FX2, "beat_jump": az::PAD_JUMP_BEATS, "beat_loop": az::PAD_LOOP_BEATS,
                          "key_shift": az::PAD_KEY_SHIFT, "az_stems": az::PAD_STEMS, "ranges": az::TEMPO_RANGES}))
            }
            "jog.ticks" => Ok(json!(unit.mapper.lock().unwrap_or_else(|e| e.into_inner()).jog_measured())),
            "connect" => {
                if id != 0 {
                    return Err("only the main controller changes its port; add another with unit.add".into());
                }
                if p.get("map").is_some_and(|m| !m.is_null()) {
                    let m = map_param(p)?;
                    inner.unit_gone(&unit);
                    unit.runner().set_map(m);
                }
                let port = p.get("port").and_then(|v| v.as_str());
                self.connect_midi(port)?;
                Ok(json!(true))
            }
            "events" => Ok(serde_json::to_value(unit.runner().take_events()).unwrap_or_default()),
            _ => Err(format!("unknown controller method \"{method}\"")),
        }
    }
}
