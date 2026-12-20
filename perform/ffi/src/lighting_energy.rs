//! [energy] Energy levels over the FFI (perform/LIGHTING_ENERGY.md, `perform_lighting::energy`):
//!
//! - `pe_light_command {"type":"energy","level":"high"|"low"}`: the global level. Every deck
//!   crossfades to that variant of its show over two beats. Accepted while lighting is off (it is
//!   remembered for the next enable). Off is `pe_light_disable`: nothing runs.
//! - `pe_light_call` methods
//!   - `energy.status` → `{level, decks: [{mix, source}]}` (mix 0 = High … 1 = Low; source = where
//!     the deck's Low came from: stored | generated | derived | pending | "").
//!   - `energy.low {track_id}` → `{source, show}`: the track's Low show (made now if it is not
//!     stored), for the show video and the timeline.
//!   - `energy.measure {track_id}` → `{high, low, source}`: what each variant does (the "why").

use perform_lighting::energy::{measure::measure, store, EnergyLevel};
use perform_lighting::Show;
use serde_json::{json, Value};

use super::lighting::LightState;
use super::{set_error, PEEngine, PE_ERR_ARG, PE_OK};

pub fn set_level(p: &PEEngine, name: &str) -> i32 {
    let Some(level) = EnergyLevel::from_id(name) else {
        set_error(format!("unknown energy level {name:?} (high | low)"));
        return PE_ERR_ARG;
    };
    let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
    l.energy = level;
    if let Some(s) = &l.system {
        s.set_energy(level);
    }
    PE_OK
}

/// A system was just started: it plays the level last asked for.
pub fn on_enable(l: &LightState) {
    if let Some(s) = &l.system {
        s.set_energy(l.energy);
    }
}

fn source_name(s: store::LowSource) -> &'static str {
    match s {
        store::LowSource::Itself | store::LowSource::Stored => "stored",
        store::LowSource::Generated => "generated",
        store::LowSource::Derived => "derived",
    }
}

pub fn call(l: &mut LightState, m: &str, p: &Value) -> Result<Value, String> {
    let id = || p.get("track_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).ok_or_else(|| "track_id required".to_string());
    match m {
        "energy.status" => {
            let decks: Vec<Value> = match &l.system {
                Some(s) => s.with_status(|st| st.energy.mix.iter().zip(&st.energy.source).map(|(m, s)| json!({"mix": m, "source": s})).collect()),
                None => vec![],
            };
            Ok(json!({"level": l.energy.id(), "decks": decks}))
        }
        "energy.low" => {
            let high = Show::load(id()?)?;
            let (low, src) = store::low_for(&high);
            Ok(json!({"source": source_name(src), "show": serde_json::to_value(&low).map_err(|e| e.to_string())?}))
        }
        "energy.measure" => {
            let high = Show::load(id()?)?;
            let (low, src) = store::low_for(&high);
            Ok(json!({"source": source_name(src), "high": measure(&high), "low": measure(&low)}))
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}
