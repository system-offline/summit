//! [colorsets] Colour sets over the FFI (perform/LIGHTING_COLORSETS.md, `perform_lighting::colorsets`):
//!
//! - `pe_light_command {"type":"colorset","set":"<id>"|"","theme":"<id>"}`: the night's theme
//!   ("" = no colour set: the shows' own colours). Every deck crossfades to that variant of its show
//!   over two bars. Accepted while lighting is off (remembered for the next enable).
//! - `pe_light_call` methods
//!   - `colorsets.list` → `{sets, active: {set, theme}, disk: {bytes, files}}`
//!   - `colorsets.save {sets}` → `{sets}` (ids filled in; the file is `colorsets.json`)
//!   - `colorsets.realise {colors: [[r,g,b]…]}` → per colour its wedge / bar recipe and look
//!   - `colorsets.status` → `{set, theme, decks: [{source, fade}]}`
//!   - `colorsets.variant {track_id, set, theme, show?: bool}` → `{source, why, outside, show?}`

use perform_lighting::colorsets::{self, live::Active, store};
use perform_lighting::Show;
use serde_json::{json, Value};

use super::lighting::LightState;
use super::{set_error, PEEngine, PE_ERR_ARG, PE_OK};

pub fn set_active(p: &PEEngine, set: &str, theme: &str) -> i32 {
    let active = if set.is_empty() {
        None
    } else {
        match store::find(set, theme) {
            Some((s, t)) => Some(Active::new(s, t)),
            None => {
                set_error(format!("no colour theme {set:?} / {theme:?}"));
                return PE_ERR_ARG;
            }
        }
    };
    let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
    l.theme = active.clone();
    if let Some(s) = &l.system {
        s.set_theme(active);
    }
    PE_OK
}

/// A system was just started: it plays the theme last asked for.
pub fn on_enable(l: &LightState) {
    if let (Some(s), Some(a)) = (&l.system, &l.theme) {
        s.set_theme(Some(a.clone()));
    }
}

pub fn call(l: &mut LightState, m: &str, p: &Value) -> Result<Value, String> {
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match m {
        "colorsets.list" => {
            let (bytes, files) = store::disk_use();
            Ok(json!({
                "sets": store::load_sets(),
                "active": l.theme.as_ref().map(|a| json!({"set": a.set.id, "theme": a.theme.id})),
                "disk": {"bytes": bytes, "files": files},
            }))
        }
        "colorsets.save" => {
            let sets: Vec<colorsets::ColorSet> = serde_json::from_value(p.get("sets").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
            let saved = store::save_sets(&sets)?;
            // the theme playing follows its edits (new colours = new variants, made as decks need them)
            if let Some(a) = l.theme.clone() {
                let now = saved.iter().find(|x| x.id == a.set.id).and_then(|x| x.themes.iter().find(|t| t.id == a.theme.id).map(|t| (x.clone(), t.clone())));
                let next = now.map(|(x, t)| Active::new(x, t));
                if next.as_ref() != Some(&a) {
                    l.theme = next.clone();
                    if let Some(sys) = &l.system {
                        sys.set_theme(next);
                    }
                }
            }
            Ok(json!({"sets": saved}))
        }
        "colorsets.realise" => {
            let colors: Vec<[u8; 3]> = serde_json::from_value(p.get("colors").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
            Ok(store::realise(&colors))
        }
        "colorsets.status" => {
            let decks: Vec<Value> = match &l.system {
                Some(sys) => sys.with_status(|st| st.theme.source.iter().zip(&st.theme.fade).map(|(s, f)| json!({"source": s, "fade": f})).collect()),
                None => vec![],
            };
            Ok(json!({"set": l.theme.as_ref().map(|a| a.set.id.clone()).unwrap_or_default(), "theme": l.theme.as_ref().map(|a| a.theme.id.clone()).unwrap_or_default(), "decks": decks}))
        }
        "colorsets.variant" => {
            let id = s("track_id");
            if id.is_empty() {
                return Err("track_id required".into());
            }
            let (set, theme) = store::find(&s("set"), &s("theme")).ok_or("no such colour theme")?;
            let high = Show::load(&id)?;
            let venue = l.system.as_ref().map(|sys| sys.venue());
            let (hi, _lo, src) = store::variants_for(&high, &set, &theme, venue.as_deref());
            let why = hi.theme.as_ref().map(|t| t.why()).unwrap_or_default();
            let outside = colorsets::outside(&hi, &theme).len();
            let mut out = json!({"source": src.id(), "why": why, "outside": outside});
            if p.get("show").and_then(|v| v.as_bool()) == Some(true) {
                out["show"] = serde_json::to_value(&hi).map_err(|e| e.to_string())?;
            }
            Ok(out)
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}
