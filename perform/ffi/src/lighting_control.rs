//! `control.*` methods of `pe_light_call`: the lighting control surface (Control One MIDI port or
//! any MIDI controller). Input only: a CoreMIDI input connection (midir) feeds the render thread.
//! **Nothing is sent to the device**: LED feedback goes to a NullSink and is shown in
//! `control.status` ("led_log": what would be sent).

use std::sync::{Arc, Mutex};

use perform_lighting::control::{self, Action, Binding, ControlMap, NullSink, Shared, Surface};
use perform_lighting::scene;
use serde_json::{json, Value};

use super::lighting::LightState;

const MAP_KEY: &str = "control-one";

#[derive(Default)]
pub struct ControlState {
    pub shared: Option<Arc<Mutex<Shared>>>,
    input: Option<midir::MidiInputConnection<()>>,
    /// The port connected last (kept while it is unplugged).
    last: Option<String>,
    /// A mock surface is attached (tests / simulated interface): `control.midi_in` drives it.
    mock: bool,
    /// The user turned the surface off (no auto-connect on enable).
    pub disabled: bool,
}

impl ControlState {
    pub fn connected(&self) -> bool {
        self.input.is_some() || self.mock
    }
}

fn shared(l: &mut LightState) -> Arc<Mutex<Shared>> {
    l.live.control.shared.get_or_insert_with(|| {
        let map = control::load_map(MAP_KEY).unwrap_or_else(control::control_one_default_map);
        Arc::new(Mutex::new(Shared { map, ..Default::default() }))
    })
    .clone()
}

/// Reload the scenes / stacks the bindings refer to (render thread never reads disk).
pub fn refresh_refs(sh: &Arc<Mutex<Shared>>) {
    let scenes = scene::load_scenes().unwrap_or_default();
    let stacks = scene::load_stacks().unwrap_or_default();
    let mut s = sh.lock().unwrap_or_else(|e| e.into_inner());
    s.scenes = scenes.iter().map(|x| (x.id.clone(), x.clone())).collect();
    s.stacks = stacks.iter().map(|st| (st.id.clone(), (st.clone(), scene::resolve_stack(st).unwrap_or_default()))).collect();
    s.scene_slots = scenes;
}

fn install(l: &mut LightState) {
    let sh = shared(l);
    refresh_refs(&sh);
    if let Some(s) = &l.system {
        s.set_surface(Some(Box::new(Surface::new(sh, Box::new(NullSink)))));
    }
}

fn find_port() -> Option<(midir::MidiInput, midir::MidiInputPort, String)> {
    #[cfg(target_os = "macos")]
    perform_engine::ensure_coremidi_runloop();
    let mi = midir::MidiInput::new("Summit Lighting").ok()?;
    let ports = mi.ports();
    let hit = ports.iter().find_map(|p| {
        let n = mi.port_name(p).ok()?;
        is_control_one(&n).then(|| (p.clone(), n))
    })?;
    Some((mi, hit.0, hit.1))
}

fn connect(l: &mut LightState, port: Option<&str>) -> Result<String, String> {
    let s = l.system.as_ref().ok_or("lighting is off")?;
    let inlet = s.midi_inlet();
    let (mi, p, name) = match port {
        Some(want) => {
            let mi = midir::MidiInput::new("Summit Lighting").map_err(|e| e.to_string())?;
            let ports = mi.ports();
            let (p, n) = ports
                .iter()
                .find_map(|p| {
                    let n = mi.port_name(p).ok()?;
                    n.to_lowercase().contains(&want.to_lowercase()).then(|| (p.clone(), n))
                })
                .ok_or_else(|| format!("no MIDI input matching {want:?}"))?;
            (mi, p, n)
        }
        None => find_port().ok_or("no Control One MIDI port (plug it in, or pick a port)")?,
    };
    // input only: opening an input port sends nothing to the device
    let conn = mi
        .connect(
            &p,
            "summit-lighting-in",
            move |_t, msg, _| {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inlet.send(msg)));
            },
            (),
        )
        .map_err(|e| format!("MIDI connect {name}: {e}"))?;
    l.live.control.input = Some(conn);
    l.live.control.disabled = false;
    l.live.control.last = Some(name.clone());
    install(l);
    let sh = shared(l);
    let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
    g.connected = true;
    g.port = Some(name.clone());
    Ok(name)
}

/// After `pe_light_enable`: attach the surface if a Control One port is present (input only).
pub fn on_enable(l: &mut LightState) {
    if l.live.control.disabled {
        return;
    }
    if l.live.control.mock {
        install(l);
    } else if find_port().is_some() {
        let _ = connect(l, None);
    }
}

/// `control.check` (the app calls it every couple of seconds): the Control One was plugged in or out. A port that
/// appears is connected; one that is gone is let go, with everything held down on it. `ports` = the MIDI inputs now
/// (looked up before the lighting lock was taken). True when something changed.
pub fn check(l: &mut LightState, ports: &[String]) -> bool {
    let c = &mut l.live.control;
    if c.input.is_some() {
        let port = c.shared.as_ref().and_then(|s| s.lock().unwrap_or_else(|e| e.into_inner()).port.clone());
        if port.is_none_or(|p| ports.contains(&p)) {
            return false;
        }
        c.input = None;
        if let Some(s) = l.system.as_ref().filter(|_| !l.live.control.mock) {
            s.set_surface(None); // releases what was held
        }
        if let Some(sh) = &l.live.control.shared {
            let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
            g.connected = false;
            g.port = None;
        }
        return true;
    }
    if c.disabled || c.mock || l.system.is_none() {
        return false;
    }
    // the port used last (it may be one the user picked), else a Control One
    if let Some(p) = c.last.clone().filter(|p| ports.contains(p)) {
        return connect(l, Some(&p)).is_ok();
    }
    ports.iter().any(|p| is_control_one(p)) && connect(l, None).is_ok()
}

/// The MIDI inputs plugged in now (None = CoreMIDI didn't answer).
pub fn input_ports() -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    perform_engine::ensure_coremidi_runloop();
    let mi = midir::MidiInput::new("Summit Lighting").ok()?;
    Some(mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect())
}

fn is_control_one(name: &str) -> bool {
    control::CONTROL_ONE_PORTS.iter().any(|c| name.to_lowercase().contains(&c.to_lowercase()))
}

/// Before `pe_light_disable`: close the MIDI input.
pub fn on_disable(l: &mut LightState) {
    l.live.control.input = None;
    if let Some(sh) = &l.live.control.shared {
        let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
        g.connected = false;
    }
}

fn save_learned(sh: &Arc<Mutex<Shared>>) -> Option<Binding> {
    let (b, map_snapshot) = {
        let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
        let b = g.learned.take()?;
        (b, g.map.clone())
    };
    let _ = control::save_map(MAP_KEY, &map_snapshot);
    Some(b)
}

pub fn call(l: &mut LightState, m: &str, p: &Value) -> Result<Value, String> {
    match m {
        "control.status" => {
            let sh = shared(l);
            let learned = save_learned(&sh);
            let g = sh.lock().unwrap_or_else(|e| e.into_inner());
            Ok(json!({
                "connected": l.live.control.connected(),
                "mock": l.live.control.mock,
                "port": g.port,
                "map_name": g.map.name,
                "map_source": g.map.source,
                "bindings": g.map.bindings.len(),
                "conflicts": control::conflicts(&g.map),
                "learning": g.learn,
                "learned": learned,
                "input_log": g.input_log,
                "led_log": g.led_log.iter().map(|m| m.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(),
                "leds_computed": g.leds_sent,
                "output": "none (nothing is sent to the device until the supervised test)",
            }))
        }
        "control.ports" => {
            let mi = midir::MidiInput::new("Summit Lighting").map_err(|e| e.to_string())?;
            let names: Vec<String> = mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect();
            Ok(json!({"inputs": names, "control_one": find_port().map(|x| x.2)}))
        }
        "control.connect" => {
            let port = p.get("port").and_then(|v| v.as_str());
            Ok(json!({"port": connect(l, port)?}))
        }
        "control.mock" => {
            // simulated interface: a surface without a MIDI port; drive it with control.midi_in
            let on = p.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
            l.live.control.mock = on;
            if on {
                if l.system.is_none() {
                    return Err("lighting is off".into());
                }
                install(l);
            } else if l.live.control.input.is_none() {
                if let Some(s) = &l.system {
                    s.set_surface(None);
                }
            }
            Ok(Value::Null)
        }
        "control.disconnect" => {
            l.live.control.input = None;
            l.live.control.mock = false;
            l.live.control.disabled = true;
            if let Some(s) = &l.system {
                s.set_surface(None);
            }
            if let Some(sh) = &l.live.control.shared {
                let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
                g.connected = false;
                g.port = None;
            }
            Ok(Value::Null)
        }
        "control.midi_in" => {
            // inject MIDI as if it came from the device (simulated interface / UI monitor test)
            let bytes: Vec<u8> = serde_json::from_value(p.get("bytes").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bytes: {e}"))?;
            let s = l.system.as_ref().ok_or("lighting is off")?;
            s.midi_in(&bytes);
            Ok(Value::Null)
        }
        "control.map" => {
            let sh = shared(l);
            let g = sh.lock().unwrap_or_else(|e| e.into_inner());
            Ok(serde_json::to_value(&g.map).unwrap())
        }
        "control.map.set" => {
            let map: ControlMap = serde_json::from_value(p.get("map").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bad map: {e}"))?;
            control::save_map(MAP_KEY, &map)?;
            let sh = shared(l);
            sh.lock().unwrap_or_else(|e| e.into_inner()).map = map;
            refresh_refs(&sh);
            Ok(Value::Null)
        }
        "control.map.reset" => {
            let map = control::control_one_default_map();
            let _ = std::fs::remove_file(control::maps_dir().join(format!("{MAP_KEY}.json")));
            let sh = shared(l);
            sh.lock().unwrap_or_else(|e| e.into_inner()).map = map.clone();
            Ok(serde_json::to_value(&map).unwrap())
        }
        "control.binding.delete" => {
            let input = p.get("input").and_then(|v| v.as_str()).ok_or("missing \"input\"")?.to_string();
            let sh = shared(l);
            let map_snapshot = {
                let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
                g.map.bindings.retain(|b| b.input != input);
                g.map.source = "user".into();
                g.map.clone()
            };
            control::save_map(MAP_KEY, &map_snapshot)?;
            Ok(Value::Null)
        }
        "control.learn" => {
            let action: Action = serde_json::from_value(p.get("action").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bad action: {e}"))?;
            let sh = shared(l);
            sh.lock().unwrap_or_else(|e| e.into_inner()).learn = Some(action);
            if l.system.is_some() {
                // make sure a handler is there to catch the next control
                if !l.live.control.connected() {
                    return Err("no control surface connected: connect one (or turn on the simulated one) first".into());
                }
            }
            Ok(Value::Null)
        }
        "control.learn.cancel" => {
            let sh = shared(l);
            sh.lock().unwrap_or_else(|e| e.into_inner()).learn = None;
            Ok(Value::Null)
        }
        "control.refresh" => {
            let sh = shared(l);
            refresh_refs(&sh);
            Ok(Value::Null)
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}
