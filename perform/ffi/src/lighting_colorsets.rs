//! [colorsets] Colour sets over the FFI (perform/LIGHTING_COLORSETS.md, `perform_lighting::colorsets`):
//!
//! - `pe_light_command {"type":"colorset","set":"<id>"|"","theme":"<id>"}`: the night's theme
//!   ("" = no colour set: the shows' own colours). Every deck crossfades to that variant of its show
//!   over two bars. Accepted while lighting is off (remembered for the next enable).
//! - `pe_light_command {"type":"colorset_pair","main":[r,g,b],"secondary":[r,g,b],"name":"..."}`:
//!   builds an ephemeral 2-colour theme and applies it immediately with smooth crossfade so a DJ
//!   can audition freshly sampled pairs live during performance before saving to a palette slot.
//! - `pe_light_call` methods
//!   - `colorsets.list` → `{sets, active: {set, theme, name, colors}, disk: {bytes, files}}`
//!   - `colorsets.save {sets}` → `{sets}` (ids filled in; the file is `colorsets.json`)
//!   - `colorsets.realise {colors: [[r,g,b]…]}` → per colour its wedge / bar recipe and look
//!   - `colorsets.status` → `{set, theme, name, colors, decks: [{source, fade}]}`
//!   - `colorsets.variant {track_id, set, theme, show?: bool}` → `{source, why, outside, show?}`
//!   - `colorsets.pool` → `{colors: [{id, name, rgb: [r,g,b], role_main}]}`
//!   - `colorsets.sample_pair {seed?, avoid_main?, avoid_secondary?}` → `{main, secondary, name, spec}`

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use perform_lighting::colorsets::{self, live::Active, store};
use perform_lighting::schemes::pool;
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

/// Apply an ephemeral 2-colour `[main, secondary]` pair immediately to the running lighting system
/// with smooth crossfade (`set_theme`), without requiring it to be saved in `colorsets.json`.
pub fn set_pair(p: &PEEngine, j: &Value) -> i32 {
    let parse_rgb = |k: &str| -> Option<[u8; 3]> {
        let arr = j.get(k)?.as_array()?;
        if arr.len() != 3 {
            return None;
        }
        Some([
            arr[0].as_u64().filter(|&v| v <= 255)? as u8,
            arr[1].as_u64().filter(|&v| v <= 255)? as u8,
            arr[2].as_u64().filter(|&v| v <= 255)? as u8,
        ])
    };
    let Some(main) = parse_rgb("main") else {
        set_error("colorset_pair: main must be [r, g, b]");
        return PE_ERR_ARG;
    };
    let Some(secondary) = parse_rgb("secondary") else {
        set_error("colorset_pair: secondary must be [r, g, b]");
        return PE_ERR_ARG;
    };
    let raw_name = j.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    let name = if raw_name.is_empty() { "Live Pair".to_string() } else { raw_name.to_string() };
    let theme = colorsets::ColorTheme {
        id: "live_pair".into(),
        name,
        colors: vec![main, secondary],
    };
    let set = colorsets::ColorSet {
        id: "live".into(),
        name: "Live".into(),
        themes: vec![theme.clone()],
    };
    let active = Active::new(set, theme);
    let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
    l.theme = Some(active.clone());
    if let Some(s) = &l.system {
        s.set_theme(Some(active));
    }
    PE_OK
}

fn live_pair_seed() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    t ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn pool_color_json(c: &pool::PoolColor) -> Value {
    json!({
        "id": c.id,
        "name": c.name,
        "rgb": c.rgb(),
        "role_main": c.role_main,
    })
}

/// A system was just started: it plays the theme last asked for.
pub fn on_enable(l: &LightState) {
    if let (Some(s), Some(a)) = (&l.system, &l.theme) {
        s.set_theme(Some(a.clone()));
    }
}

/// `colorsets.variant`: reads the show and may make the variant, so it runs without the lighting lock.
pub fn variant(p: &Value, venue: Option<&perform_lighting::Venue>) -> Result<Value, String> {
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let id = s("track_id");
    if id.is_empty() {
        return Err("track_id required".into());
    }
    let (set, theme) = store::find(&s("set"), &s("theme")).ok_or("no such colour theme")?;
    let high = Show::load(&id)?;
    let (hi, _lo, src) = store::variants_for(&high, &set, &theme, venue);
    let why = hi.theme.as_ref().map(|t| t.why()).unwrap_or_default();
    let outside = colorsets::outside(&hi, &theme).len();
    let mut out = json!({"source": src.id(), "why": why, "outside": outside});
    if p.get("show").and_then(|v| v.as_bool()) == Some(true) {
        out["show"] = serde_json::to_value(&hi).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

pub fn call(l: &mut LightState, m: &str, p: &Value) -> Result<Value, String> {
    match m {
        "colorsets.list" => {
            let (bytes, files) = store::disk_use();
            Ok(json!({
                "sets": store::load_sets(),
                "damaged": store::sets_damage(),
                "active": l.theme.as_ref().map(|a| json!({
                    "set": a.set.id,
                    "theme": a.theme.id,
                    "name": a.theme.name,
                    "colors": a.theme.colors,
                })),
                "disk": {"bytes": bytes, "files": files},
            }))
        }
        "colorsets.save" => {
            let sets: Vec<colorsets::ColorSet> = serde_json::from_value(p.get("sets").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
            let saved = store::save_sets(&sets)?;
            // the theme playing follows its edits (ephemeral live pairs stay active until switched)
            if let Some(a) = l.theme.clone().filter(|a| a.set.id != "live") {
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
            Ok(json!({
                "set": l.theme.as_ref().map(|a| a.set.id.clone()).unwrap_or_default(),
                "theme": l.theme.as_ref().map(|a| a.theme.id.clone()).unwrap_or_default(),
                "name": l.theme.as_ref().map(|a| a.theme.name.clone()).unwrap_or_default(),
                "colors": l.theme.as_ref().map(|a| a.theme.colors.clone()).unwrap_or_default(),
                "decks": decks,
            }))
        }
        "colorsets.pool" => {
            let colors: Vec<Value> = pool::POOL.iter().map(pool_color_json).collect();
            Ok(json!({"colors": colors}))
        }
        "colorsets.sample_pair" => {
            let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or_else(live_pair_seed);
            let avoid_main = p.get("avoid_main").and_then(|v| v.as_str()).unwrap_or("");
            let avoid_sec = p.get("avoid_secondary").and_then(|v| v.as_str()).unwrap_or("");
            let avoid = if !avoid_main.is_empty() || !avoid_sec.is_empty() {
                Some((avoid_main, avoid_sec))
            } else {
                None
            };
            let pair = pool::sample_pair(seed, avoid);
            Ok(json!({
                "main": pool_color_json(pair.main),
                "secondary": pool_color_json(pair.secondary),
                "name": pair.display_name(),
                "spec": pair.spec(),
            }))
        }
        "colorsets.variant" => variant(p, l.system.as_ref().map(|sys| sys.venue()).as_deref()),
        _ => Err(format!("unknown method {m:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_and_sample_pair_rpcs_return_valid_club_pairs() {
        let mut l = LightState::default();
        let pool_res = call(&mut l, "colorsets.pool", &json!({})).unwrap();
        let colors = pool_res["colors"].as_array().expect("colors array");
        assert_eq!(colors.len(), pool::POOL.len());
        assert_eq!(colors[0]["rgb"].as_array().unwrap().len(), 3);

        let a = call(&mut l, "colorsets.sample_pair", &json!({"seed": 77})).unwrap();
        let b = call(&mut l, "colorsets.sample_pair", &json!({"seed": 77})).unwrap();
        assert_eq!(a, b, "same seed must be deterministic");
        let main_id = a["main"]["id"].as_str().unwrap();
        let sec_id = a["secondary"]["id"].as_str().unwrap();
        assert!(a["name"].as_str().unwrap().contains(" + "));
        assert_eq!(a["spec"].as_str().unwrap(), format!("pair:{main_id}+{sec_id}"));

        let c = call(&mut l, "colorsets.sample_pair", &json!({"seed": 77, "avoid_main": main_id, "avoid_secondary": sec_id})).unwrap();
        assert_ne!(c["main"]["id"].as_str().unwrap(), main_id, "avoid_main should produce a fresh main colour");
    }
}
