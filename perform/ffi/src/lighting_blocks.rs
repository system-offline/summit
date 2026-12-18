//! [blocks] Lighting building blocks 11–20 (perform/LIGHTING_BLOCKS.md): `blocks.*` and
//! `accretion.*` methods of `pe_light_call`. House Lights and Freeze Frame are ordinary overrides
//! (`override.press` with `{"type":"house"}` / `{"type":"freeze_frame","mode":…}`).
//!
//! - `blocks.catalog` → `{blocks: [BlockInfo], presets: {style: {restraint, blocks}}}`: the Generate
//!   sheet's toggles and parameters, and each style's block defaults (send only changed values in
//!   `GenParams.blocks`; they deep-merge over the style preset).
//! - `accretion.status` → `AccretionStatus` (also in `live.status` as `accretion`).
//! - `accretion.arm {settings?, offset_min?}` / `accretion.disarm`: the Slow Accretion set clock.
//!   Settings are saved (`data/lighting/accretion.json`); arming never survives a restart.

use perform_lighting::blocks::accretion::AccretionSettings;
use perform_lighting::generate::{GenParams, STYLES};
use perform_lighting::live::LiveCmd;
use serde_json::{json, Value};

use super::lighting::LightState;

type R = Result<Value, String>;

fn settings_path() -> std::path::PathBuf {
    perform_lighting::data_dir().join("accretion.json")
}

pub fn load_settings() -> AccretionSettings {
    std::fs::read_to_string(settings_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn call(l: &mut LightState, m: &str, p: &Value) -> R {
    match m {
        "blocks.catalog" => {
            let presets: serde_json::Map<String, Value> = STYLES
                .iter()
                .map(|s| {
                    let g = GenParams::preset(s);
                    (s.to_string(), json!({"restraint": g.restraint, "blocks": g.blocks}))
                })
                .collect();
            Ok(json!({"blocks": perform_lighting::blocks::catalog(), "presets": presets}))
        }
        "accretion.status" => {
            let Some(s) = &l.system else {
                return Ok(json!({"armed": false, "waiting": false, "minutes": 0.0, "layers": [], "settings": load_settings()}));
            };
            Ok(s.with_status(|st| serde_json::to_value(&st.live.accretion).unwrap_or(Value::Null)))
        }
        "accretion.arm" | "accretion.disarm" => {
            let armed = m == "accretion.arm";
            let settings = match p.get("settings") {
                Some(v) if !v.is_null() => {
                    let st: AccretionSettings = serde_json::from_value(v.clone()).map_err(|e| format!("accretion settings: {e}"))?;
                    perform_lighting::write_atomic(&settings_path(), serde_json::to_string_pretty(&st).unwrap().as_bytes())?;
                    Some(st)
                }
                _ if armed => Some(load_settings()),
                _ => None,
            };
            let offset_min = p.get("offset_min").and_then(|v| v.as_f64()).map(|v| v as f32);
            let s = l.system.as_ref().ok_or("lighting is off")?;
            s.send(LiveCmd::Accretion { armed, settings, offset_min });
            Ok(Value::Null)
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}
