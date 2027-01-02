//! `pe_light_call` / `pe_light_live`: live lighting (overrides, fog, scenes, cue stacks), the show
//! timeline editor, the venue editor and the control surface, as one JSON method call plus a
//! per-frame struct. Method list and shapes: perform/LIGHTING.md, "Live lighting API".
//!
//! Editors exist only while open (`show.open` … `show.close`); nothing here runs when lighting is
//! off except plain file reads/writes the UI asks for.

use std::collections::HashMap;
use std::ffi::c_char;

use perform_lighting::edit::{EditOp, ShowEditor};
use perform_lighting::live::{FogSettings, LiveCmd, LiveMode, Override};
use perform_lighting::profiles::{FixtureProfile, VenueEditor, VenueOp};
use perform_lighting::scene::{self, CueStack, Scene};
use perform_lighting::show::{Color, Look, Show};
use perform_lighting::venue::Venue;
use perform_lighting::LightingSystem;
use serde_json::{json, Value};

use super::lighting::LightState;
use super::{guard_ptr, into_c_string, PEEngine};

/// Editors and live settings kept in `LightState` (empty until used).
#[derive(Default)]
pub struct LiveState {
    pub shows: HashMap<String, ShowEditor>,
    pub venues: HashMap<String, VenueEditor>,
    /// Fog settings survive disable / enable (never `armed`: arming is per session and per enable).
    pub fog: Option<FogSettings>,
    pub control: crate::lighting_control::ControlState,
}

type R = Result<Value, String>;

fn arg<'a>(p: &'a Value, k: &str) -> Result<&'a Value, String> {
    p.get(k).filter(|v| !v.is_null()).ok_or_else(|| format!("missing \"{k}\""))
}

fn s_arg<'a>(p: &'a Value, k: &str) -> Result<&'a str, String> {
    arg(p, k)?.as_str().ok_or_else(|| format!("\"{k}\" must be a string"))
}

fn de<T: serde::de::DeserializeOwned>(v: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("bad {what}: {e}"))
}

fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn sys(l: &LightState) -> Result<&LightingSystem, String> {
    l.system.as_ref().ok_or_else(|| "lighting is off: turn it on first".to_string())
}

fn f32_or(p: &Value, k: &str, d: f32) -> f32 {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(d)
}

fn fog_path() -> std::path::PathBuf {
    perform_lighting::data_dir().join("fog.json")
}

/// Saved fog settings (never armed).
pub fn load_fog() -> FogSettings {
    std::fs::read_to_string(fog_path())
        .ok()
        .and_then(|s| serde_json::from_str::<FogSettings>(&s).ok())
        .map(|mut f| {
            f.armed = false;
            f.sanitized()
        })
        .unwrap_or_default()
}

/// Called by `pe_light_enable` after the system started: restore fog settings (unarmed) and the
/// control surface.
pub fn on_enable(l: &mut LightState) {
    let mut fog = l.live.fog.clone().unwrap_or_else(load_fog);
    fog.armed = false;
    l.live.fog = Some(fog.clone());
    if let Some(s) = &l.system {
        s.send(LiveCmd::FogSettings(fog));
        crate::lighting_control::on_enable(l);
    }
}

/// Built-in colour palette for colour-override pads and the UI.
pub fn palette() -> Vec<(&'static str, Color)> {
    vec![
        ("red", Color::rgb(255, 0, 0)),
        ("orange", Color::rgb(255, 80, 0)),
        ("amber", Color { r: 255, g: 140, b: 0, w: 0, a: 255, uv: 0 }),
        ("yellow", Color::rgb(255, 220, 0)),
        ("green", Color::rgb(0, 255, 0)),
        ("cyan", Color::rgb(0, 255, 255)),
        ("blue", Color::rgb(0, 0, 255)),
        ("purple", Color { r: 120, g: 0, b: 255, w: 0, a: 0, uv: 120 }),
        ("magenta", Color::rgb(255, 0, 255)),
        ("pink", Color::rgb(255, 60, 140)),
        ("white", Color { r: 255, g: 255, b: 255, w: 255, a: 0, uv: 0 }),
        ("uv", Color { r: 40, g: 0, b: 120, w: 0, a: 0, uv: 255 }),
    ]
}

fn ok(v: Value) -> String {
    json!({"ok": true, "result": v}).to_string()
}

fn err(e: String) -> String {
    json!({"ok": false, "error": e}).to_string()
}

/// One JSON method call: returns `{"ok":true,"result":…}` or `{"ok":false,"error":"…"}` (never NULL
/// unless the handle is NULL). `params` may be NULL / "" for none. Free with pe_string_free.
#[no_mangle]
pub unsafe extern "C" fn pe_light_call(h: *const PEEngine, method: *const c_char, params: *const c_char) -> *mut c_char {
    if h.is_null() {
        super::set_error("null engine handle");
        return std::ptr::null_mut();
    }
    let p = &*h;
    let m = if method.is_null() { "" } else { std::ffi::CStr::from_ptr(method).to_str().unwrap_or("") }.to_string();
    let raw = if params.is_null() { "" } else { std::ffi::CStr::from_ptr(params).to_str().unwrap_or("") }.trim().to_string();
    guard_ptr(|| {
        let params: Value = if raw.is_empty() {
            json!({})
        } else {
            match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(e) => return into_c_string(err(format!("params JSON: {e}"))),
            }
        };
        let r = dispatch(p, &m, &params);
        into_c_string(match r {
            Ok(v) => ok(v),
            Err(e) => err(e),
        })
    })
}

fn lock(p: &PEEngine) -> std::sync::MutexGuard<'_, LightState> {
    p.light.lock().unwrap_or_else(|e| e.into_inner())
}

/// The lighting lock is what every screen refresh and most controls wait for, so nothing slow runs under it: methods
/// that read shows, check them or render strips work before it is taken, and overrides (a blackout or strobe pad)
/// don't need it at all.
fn dispatch(p: &PEEngine, m: &str, a: &Value) -> R {
    match m {
        "override.press" | "override.toggle" | "override.release" | "override.release_all" => {
            if let Some(q) = crate::lighting::quick(p) {
                q.send(override_cmd(m, a)?);
                return Ok(Value::Null);
            }
        }
        // files and computing only
        "show.strip" | "show.versions" | "energy.low" | "energy.measure" | "blocks.catalog" | "blocks2.catalog" | "pixel.catalog" | "pixel.venue"
        | "colorsets.realise" | "colorsets.pool" | "colorsets.sample_pair" | "scene.list" | "scene.get" | "scene.save" | "scene.delete" | "stack.list"
        | "stack.get" | "stack.save" | "stack.delete" | "profiles.list" | "profile.save" | "profile.delete" => return call(&mut LightState::default(), m, a),
        _ if ["dropsync.", "accents.", "schemes.", "rows.", "ideas."].iter().any(|x| m.starts_with(x)) => return call(&mut LightState::default(), m, a),
        "colorsets.list" => {
            let mut only = LightState { theme: lock(p).theme.clone(), ..Default::default() };
            return call(&mut only, m, a);
        }
        "colorsets.variant" => {
            let venue = lock(p).system.as_ref().map(|s| s.venue());
            return crate::lighting_colorsets::variant(a, venue.as_deref());
        }
        "control.check" => {
            if lock(p).system.is_none() {
                return Ok(json!(false));
            }
            #[cfg(target_os = "macos")]
            {
                use std::sync::atomic::{AtomicU64, Ordering};
                static LAST_GEN: AtomicU64 = AtomicU64::new(u64::MAX);
                let gen = perform_engine::setup_gen();
                let listeners_ok = perform_engine::midi_listeners_ok();
                if should_skip_control_scan(listeners_ok, LAST_GEN.load(Ordering::Acquire), gen) {
                    return Ok(json!(false));
                }
                LAST_GEN.store(gen, Ordering::Release);
            }
            let Some(ports) = crate::lighting_control::input_ports() else { return Ok(json!(false)) };
            return Ok(json!(crate::lighting_control::check(&mut lock(p), &ports)));
        }
        "show.regenerate_section" => return regenerate_section(p, a),
        "show.restore" | "show.adopt_generated" => {
            let id = s_arg(a, "track_id")?;
            let show = if m == "show.restore" {
                perform_lighting::edit::restore_version(id, s_arg(a, "version")?)?
            } else {
                perform_lighting::edit::adopt_generated(id)?
            };
            let mut l = lock(p);
            l.live.shows.remove(id);
            preview(&l, &show);
            drop(l);
            return Ok(to(&show));
        }
        _ if m.starts_with("show.") && m != "show.close" => open_editor(p, a)?,
        _ => {}
    }
    call(&mut lock(p), m, a)
}

/// Read the show an editor call is about before the lock is taken (nothing to do when it is open).
fn open_editor(p: &PEEngine, a: &Value) -> Result<(), String> {
    let id = s_arg(a, "track_id")?;
    let reload = a.get("reload").and_then(|v| v.as_bool()).unwrap_or(false);
    if !reload && lock(p).live.shows.contains_key(id) {
        return Ok(());
    }
    let e = ShowEditor::open(id)?;
    let mut l = lock(p);
    if reload {
        l.live.shows.insert(id.to_string(), e);
    } else {
        l.live.shows.entry(id.to_string()).or_insert(e);
    }
    Ok(())
}

fn override_cmd(m: &str, p: &Value) -> Result<LiveCmd, String> {
    Ok(match m {
        "override.press" | "override.toggle" => {
            let ov: Override = de(arg(p, "override").unwrap_or(p), "override")?;
            if ov.id.trim().is_empty() {
                return Err("override needs an id".into());
            }
            if m == "override.press" { LiveCmd::Press(ov) } else { LiveCmd::Toggle(ov) }
        }
        "override.release" => LiveCmd::Release(s_arg(p, "id")?.to_string()),
        _ => LiveCmd::ReleaseAll { fade_ms: p.get("fade_ms").and_then(|v| v.as_f64()).map(|v| v as f32) },
    })
}

/// Rust-side entry (tests and pe_light_call).
pub fn call(l: &mut LightState, m: &str, p: &Value) -> R {
    let (ns, _) = m.split_once('.').unwrap_or((m, ""));
    match ns {
        "override" | "fog" | "mode" | "mix" | "live" | "palette" | "source" => live_call(l, m, p),
        "scene" | "stack" => scene_call(l, m, p),
        "show" => show_call(l, m, p),
        "venue" | "profile" | "profiles" => venue_call(l, m, p),
        "control" => crate::lighting_control::call(l, m, p),
        "dropsync" => crate::lighting_dropsync::call(m, p), // [dropsync]
        "energy" => crate::lighting_energy::call(l, m, p), // [energy]
        "colorsets" => crate::lighting_colorsets::call(l, m, p), // [colorsets]
        "pixel" => crate::lighting_pixels::call(l, m, p), // [pixels]
        "blocks" | "accretion" => crate::lighting_blocks::call(l, m, p), // [blocks]
        "perception" | "blocks2" => scene_call(l, m, p), // [blocks2]
        // [schemes] `schemes.catalog` → {schemes: [{id, name, swatches, kind, affinity…}], effects}
        "schemes" => match m {
            "schemes.catalog" => Ok(perform_lighting::schemes::catalog()),
            _ => Err(format!("unknown method {m:?}")),
        },
        // [accents] a track's accent markers for the generator (the app stores the analysis layer's
        // `accents.get` result here before it generates), and the legend for the timeline lane
        "accents" => {
            use perform_lighting::accents::data;
            let id = || p.get("track_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).ok_or_else(|| "track_id required".to_string());
            match m {
                "accents.kinds" => Ok(data::legend()),
                "accents.put" => {
                    let mut set = data::adapt(p.get("accents").ok_or("accents required")?);
                    if set.source.is_empty() {
                        set.source = "analysis".into();
                    }
                    let n = set.accents.len();
                    data::save_sidecar(id()?, &set)?;
                    Ok(json!({"count": n, "groups": set.groups.len()}))
                }
                "accents.get" => Ok(data::load_sidecar(id()?).map(|s| serde_json::to_value(s).unwrap_or(Value::Null)).unwrap_or(Value::Null)),
                "accents.remove" => Ok(json!(data::remove_sidecar(id()?))),
                _ => Err(format!("unknown method {m:?}")),
            }
        }
        // [rows] the Generate sheet's preview: `{params, section, frames}` → frames of the rig (rows.rs `preview`)
        "rows" => match m {
            "rows.preview" => {
                let gp: perform_lighting::generate::GenParams = match p.get("params") {
                    Some(v) => perform_lighting::generate::GenParams::parse(&v.to_string()).0,
                    None => Default::default(),
                };
                let kind = p.get("section").and_then(|v| v.as_str()).unwrap_or("drop");
                let n = p.get("frames").and_then(|v| v.as_u64()).unwrap_or(16) as usize;
                Ok(perform_lighting::rows::preview(&gp, kind, n))
            }
            _ => Err(format!("unknown method {m:?}")),
        },
        // [ideas] auto building blocks: the ideas and their compatibility table (Generate sheet)
        "ideas" => match m {
            "ideas.catalog" => Ok(perform_lighting::ideas::catalog()),
            _ => Err(format!("unknown method {m:?}")),
        },
        _ => Err(format!("unknown method {m:?}")),
    }
}

// ------------------------------------------------------------------ live

fn live_call(l: &mut LightState, m: &str, p: &Value) -> R {
    match m {
        "source.status" => Ok(l.follow.status_json()),
        "palette" => Ok(Value::Array(palette().into_iter().map(|(n, c)| json!({"name": n, "color": c})).collect())),
        "live.status" => {
            let s = sys(l)?;
            Ok(s.with_status(|st| to(&st.live)))
        }
        "override.press" | "override.toggle" | "override.release" | "override.release_all" => {
            sys(l)?.send(override_cmd(m, p)?);
            Ok(Value::Null)
        }
        "fog.settings" => {
            if let Some(v) = p.get("settings") {
                let f: FogSettings = de(v, "fog settings")?;
                let f = f.sanitized();
                let mut saved = f.clone();
                saved.armed = false;
                perform_lighting::write_atomic(&fog_path(), serde_json::to_string_pretty(&saved).unwrap().as_bytes())?;
                l.live.fog = Some(f.clone());
                if let Some(s) = &l.system {
                    s.send(LiveCmd::FogSettings(f.clone()));
                }
                Ok(to(&f))
            } else {
                Ok(to(&l.live.fog.clone().unwrap_or_else(load_fog)))
            }
        }
        "fog.arm" => {
            let on = p.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
            let mut f = l.live.fog.clone().unwrap_or_else(load_fog);
            f.armed = on;
            l.live.fog = Some(f.clone());
            sys(l)?.send(LiveCmd::FogSettings(f));
            Ok(Value::Null)
        }
        "fog.burst" => {
            let ms = p.get("ms").and_then(|v| v.as_u64()).map(|v| v as u32);
            sys(l)?.send(LiveCmd::FogBurst { ms });
            Ok(Value::Null)
        }
        "fog.hold" => {
            let on = p.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
            sys(l)?.send(LiveCmd::FogHold(on));
            Ok(Value::Null)
        }
        "fog.stop" => {
            sys(l)?.send(LiveCmd::FogStop);
            Ok(Value::Null)
        }
        "mode.set" => {
            let mode: LiveMode = de(arg(p, "mode")?, "mode")?;
            sys(l)?.send(LiveCmd::Mode { mode, fade_ms: f32_or(p, "fade_ms", 500.0) });
            Ok(Value::Null)
        }
        "mix.set" => {
            let v = arg(p, "value")?.as_f64().ok_or("value must be a number")? as f32;
            sys(l)?.send(LiveCmd::Mix(v));
            Ok(Value::Null)
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}

// ------------------------------------------------------------------ scenes / stacks

fn scene_call(l: &mut LightState, m: &str, p: &Value) -> R {
    match m {
        "scene.list" => Ok(to(&scene::load_scenes()?)),
        "scene.get" => Ok(to(&scene::get_scene(s_arg(p, "id")?)?)),
        "scene.save" => {
            let sc: Scene = de(arg(p, "scene")?, "scene")?;
            Ok(to(&scene::put_scene(sc)?))
        }
        "scene.delete" => Ok(json!(scene::delete_scene(s_arg(p, "id")?)?)),
        "scene.go" => {
            let sc: Scene = match p.get("scene") {
                Some(v) if !v.is_null() => de(v, "scene")?,
                _ => scene::get_scene(s_arg(p, "id")?)?,
            };
            let fade = f32_or(p, "fade_ms", sc.fade_ms);
            sys(l)?.send(LiveCmd::SceneGo { scene: sc, fade_ms: fade });
            Ok(Value::Null)
        }
        "scene.release" => {
            sys(l)?.send(LiveCmd::SceneRelease { fade_ms: f32_or(p, "fade_ms", 500.0) });
            Ok(Value::Null)
        }
        "scene.record" => {
            // "save what's on stage now" as a static scene
            let s = sys(l)?;
            let v = s.venue();
            let mut looks = vec![Look::DARK; v.fixtures.len()];
            s.looks(&mut looks);
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("Recorded look");
            let sc = Scene::record(p.get("id").and_then(|v| v.as_str()).unwrap_or(""), name, &v, &looks);
            Ok(to(&scene::put_scene(sc)?))
        }
        "stack.list" => Ok(to(&scene::load_stacks()?)),
        "stack.get" => Ok(to(&scene::get_stack(s_arg(p, "id")?)?)),
        "stack.save" => {
            let st: CueStack = de(arg(p, "stack")?, "cue stack")?;
            Ok(to(&scene::put_stack(st)?))
        }
        "stack.delete" => Ok(json!(scene::delete_stack(s_arg(p, "id")?)?)),
        "stack.load" | "stack.go" if p.get("id").map(|v| !v.is_null()).unwrap_or(false) => {
            let st = scene::get_stack(s_arg(p, "id")?)?;
            let scenes = scene::resolve_stack(&st)?;
            let go = m == "stack.go" || p.get("go").and_then(|v| v.as_bool()).unwrap_or(false);
            sys(l)?.send(LiveCmd::StackLoad { stack: st, scenes, go });
            Ok(Value::Null)
        }
        "stack.go" => {
            sys(l)?.send(LiveCmd::StackGo);
            Ok(Value::Null)
        }
        "stack.back" => {
            sys(l)?.send(LiveCmd::StackBack);
            Ok(Value::Null)
        }
        "stack.goto" => {
            let i = arg(p, "index")?.as_u64().ok_or("index must be a number")? as usize;
            sys(l)?.send(LiveCmd::StackGoto(i));
            Ok(Value::Null)
        }
        "stack.release" => {
            sys(l)?.send(LiveCmd::StackRelease { fade_ms: f32_or(p, "fade_ms", 500.0) });
            Ok(Value::Null)
        }
        // [blocks2] Perception test (LIGHTING_BLOCKS_2.md 19–20): a built-in timed stack, not saved.
        "perception.start" => {
            let test = p.get("test").and_then(|v| v.as_str()).unwrap_or("all");
            let (stack, scenes) = perform_lighting::blocks2::perception::stack(test);
            sys(l)?.send(LiveCmd::StackLoad { stack, scenes, go: true });
            Ok(json!({ "duration_ms": perform_lighting::blocks2::perception::duration_ms(test) }))
        }
        // → {blocks: [BlockInfo], presets: {style: {emotion, blocks2}}, suggested: {style: [id]}}
        "blocks2.catalog" => {
            use perform_lighting::generate::{GenParams, STYLES};
            let presets: serde_json::Map<String, Value> = STYLES
                .iter()
                .map(|s| {
                    let g = GenParams::preset(s);
                    (s.to_string(), json!({"emotion": g.emotion, "blocks2": g.blocks2}))
                })
                .collect();
            let suggested: serde_json::Map<String, Value> =
                STYLES.iter().map(|s| (s.to_string(), json!(perform_lighting::blocks2::gen::suggested(s)))).collect();
            Ok(json!({"blocks": perform_lighting::blocks2::gen::catalog(), "presets": presets, "suggested": suggested}))
        }
        // [/blocks2]
        _ => Err(format!("unknown method {m:?}")),
    }
}

// ------------------------------------------------------------------ show editor

fn preview(l: &LightState, show: &Show) {
    if let Some(s) = &l.system {
        s.replace_show(show.clone());
    }
}

fn editor<'a>(l: &'a mut LightState, id: &str) -> Result<&'a mut ShowEditor, String> {
    if !l.live.shows.contains_key(id) {
        let e = ShowEditor::open(id)?;
        l.live.shows.insert(id.to_string(), e);
    }
    Ok(l.live.shows.get_mut(id).unwrap())
}

fn show_call(l: &mut LightState, m: &str, p: &Value) -> R {
    let id = s_arg(p, "track_id")?.to_string();
    let want_show = p.get("return_show").and_then(|v| v.as_bool()).unwrap_or(true);
    match m {
        "show.open" => {
            let e = editor(l, &id)?;
            Ok(json!({"show": e.show, "state": e.result(None)}))
        }
        "show.get" => {
            let e = editor(l, &id)?;
            Ok(json!({"show": e.show, "state": e.result(None)}))
        }
        "show.apply" => {
            let op: EditOp = de(arg(p, "op")?, "edit op")?;
            let e = editor(l, &id)?;
            let r = e.apply(&op)?;
            let show = e.show.clone();
            preview(l, &show);
            Ok(json!({"state": r, "show": if want_show { to(&show) } else { Value::Null }}))
        }
        "show.undo" | "show.redo" => {
            let e = editor(l, &id)?;
            let did = if m == "show.undo" { e.undo() } else { e.redo() };
            let (r, show) = (e.result(None), e.show.clone());
            if did {
                preview(l, &show);
            }
            Ok(json!({"changed": did, "state": r, "show": if want_show { to(&show) } else { Value::Null }}))
        }
        "show.save" => {
            let e = editor(l, &id)?;
            let info = e.save()?;
            let r = e.result(None);
            Ok(json!({"edit": info, "state": r}))
        }
        "show.close" => {
            let discard = p.get("discard").and_then(|v| v.as_bool()).unwrap_or(false);
            if let Some(e) = l.live.shows.get(&id) {
                if e.dirty && !discard {
                    return Err("unsaved edits: save first, or close with discard".into());
                }
            }
            let had = l.live.shows.remove(&id).map(|e| e.dirty).unwrap_or(false);
            if had {
                // discarded: decks go back to the saved show
                if let Ok(s) = Show::load(&id) {
                    preview(l, &s);
                }
            }
            Ok(Value::Null)
        }
        // Lighting UI agent: the saved show as the renderer plays it (timeline lanes). rgb = base64 of
        // fixtures × samples × 3 bytes (colour × intensity).
        "show.strip" => {
            let fps = p.get("fps").and_then(|v| v.as_f64()).unwrap_or(10.0);
            let show = Show::load(&id)?;
            let venue = match p.get("venue").and_then(|v| v.as_str()) {
                Some(n) => perform_lighting::Venue::load(n)?,
                None => perform_lighting::Venue::load("MAIN")?,
            };
            let st = perform_lighting::strip::render_strip(&show, &venue, fps);
            let mut v = to(&st);
            v["rgb"] = Value::String(b64(&st.rgb));
            Ok(v)
        }
        "show.versions" => Ok(to(&perform_lighting::edit::versions(&id))),
        _ => Err(format!("unknown method {m:?}")),
    }
}

/// Generate one section of a show again: analysis and generation outside the lock, the edit under it.
fn regenerate_section(p: &PEEngine, a: &Value) -> R {
    let id = s_arg(a, "track_id")?.to_string();
    let want_show = a.get("return_show").and_then(|v| v.as_bool()).unwrap_or(true);
    // Slow path when the analysis isn't cached (decodes the track): call off the main thread.
    let section = arg(a, "section")?.as_u64().ok_or("section must be a number")? as usize;
    let params = match a.get("params") {
        Some(Value::String(s)) => s.clone(),
        Some(v @ Value::Object(_)) => v.to_string(),
        _ => String::new(),
    };
    open_editor(p, a)?;
    let base = editor(&mut lock(p), &id)?.show.clone();
    let analysis = match perform_lighting::edit::load_analysis(&id) {
        Some(a) => a,
        None => {
            let path = base.meta.track_path.clone().ok_or("the show has no track path to analyse")?;
            let req = perform_lighting::analysis::AnalysisRequest {
                track_id: id.clone(),
                path,
                bpm: base.meta.bpm,
                beat_offset_ms: base.meta.beat_offset_ms,
                duration_ms: base.meta.duration_ms,
            };
            let an = perform_lighting::analysis::analyze(&req, &|_| {}, &std::sync::atomic::AtomicBool::new(false))?;
            let _ = perform_lighting::edit::save_analysis(&an);
            an
        }
    };
    let mut gp = if params.is_empty() {
        perform_lighting::generate::GenParams::preset(if base.meta.style.is_empty() { "club" } else { &base.meta.style })
    } else {
        perform_lighting::generate::GenParams::parse(&params).0
    };
    // a different look than before unless the caller pinned the seed
    if !params.contains("\"seed\"") {
        gp.seed = base.meta.seed.wrapping_add(1 + section as u64);
    }
    let generated = perform_lighting::generate::generate_with(&analysis, &gp);
    let mut l = lock(p);
    let e = editor(&mut l, &id)?;
    if e.show.sections != base.sections {
        return Err("the show's sections changed meanwhile: try again".into());
    }
    let r = e.apply(&EditOp::RegenerateSection { section, from: Box::new(generated) })?;
    let show = e.show.clone();
    preview(&l, &show);
    drop(l);
    Ok(json!({"state": r, "seed": gp.seed, "show": if want_show { to(&show) } else { Value::Null }}))
}

// ------------------------------------------------------------------ venue editor

fn venue_editor<'a>(l: &'a mut LightState, name: &str) -> Result<&'a mut VenueEditor, String> {
    if !l.live.venues.contains_key(name) {
        let e = VenueEditor::open(name)?;
        l.live.venues.insert(name.to_string(), e);
    }
    Ok(l.live.venues.get_mut(name).unwrap())
}

fn running_venue(l: &LightState) -> Option<String> {
    l.system.as_ref().map(|s| s.venue().name.clone())
}

fn venue_call(l: &mut LightState, m: &str, p: &Value) -> R {
    match m {
        "profiles.list" => Ok(to(&perform_lighting::profiles::library())),
        "profile.save" => {
            let pr: FixtureProfile = de(arg(p, "profile")?, "profile")?;
            Ok(to(&perform_lighting::profiles::put_profile(pr)?))
        }
        "profile.delete" => {
            perform_lighting::profiles::delete_profile(s_arg(p, "id")?)?;
            Ok(Value::Null)
        }
        "venue.list" => Ok(json!({"venues": perform_lighting::profiles::venue_names(), "running": running_venue(l)})),
        "venue.get" => {
            let n = s_arg(p, "name")?;
            match l.live.venues.get(n) {
                Some(e) => Ok(json!({"venue": e.venue, "state": e.result(vec![])})),
                None => {
                    let v = Venue::load(n)?;
                    Ok(json!({"venue": v, "state": {"ids": [], "problems": v.check(), "can_undo": 0, "can_redo": 0, "dirty": false}}))
                }
            }
        }
        "venue.create" => {
            let v = perform_lighting::profiles::create_venue(s_arg(p, "name")?, p.get("from").and_then(|v| v.as_str()))?;
            Ok(to(&v))
        }
        "venue.rename" => {
            let (from, t) = (s_arg(p, "from")?.to_string(), s_arg(p, "to")?.to_string());
            if running_venue(l).as_deref() == Some(from.as_str()) {
                return Err("can't rename the venue in use: switch venue or turn lighting off first".into());
            }
            l.live.venues.remove(&from);
            Ok(to(&perform_lighting::profiles::rename_venue(&from, &t)?))
        }
        "venue.delete" => {
            let n = s_arg(p, "name")?.to_string();
            if running_venue(l).as_deref() == Some(n.as_str()) {
                return Err("can't delete the venue in use".into());
            }
            l.live.venues.remove(&n);
            perform_lighting::profiles::delete_venue(&n)?;
            Ok(Value::Null)
        }
        "venue.open" => {
            let n = s_arg(p, "name")?.to_string();
            if p.get("reload").and_then(|v| v.as_bool()).unwrap_or(false) {
                l.live.venues.remove(&n);
            }
            let e = venue_editor(l, &n)?;
            Ok(json!({"venue": e.venue, "state": e.result(vec![])}))
        }
        "venue.apply" => {
            let n = s_arg(p, "name")?.to_string();
            let op: VenueOp = de(arg(p, "op")?, "venue op")?;
            let live = p.get("live").and_then(|v| v.as_bool()).unwrap_or(true);
            let e = venue_editor(l, &n)?;
            let r = e.apply(&op)?;
            let v = e.venue.clone();
            // editing the venue in use: the rig follows at once (not saved until venue.save)
            if live && running_venue(l).as_deref() == Some(n.as_str()) {
                l.system.as_ref().unwrap().set_venue(v.clone());
            }
            Ok(json!({"state": r, "venue": v}))
        }
        "venue.undo" | "venue.redo" => {
            let n = s_arg(p, "name")?.to_string();
            let e = venue_editor(l, &n)?;
            let did = if m == "venue.undo" { e.undo() } else { e.redo() };
            let (r, v) = (e.result(vec![]), e.venue.clone());
            if did && running_venue(l).as_deref() == Some(n.as_str()) {
                l.system.as_ref().unwrap().set_venue(v.clone());
            }
            Ok(json!({"changed": did, "state": r, "venue": v}))
        }
        "venue.save" => {
            let n = s_arg(p, "name")?.to_string();
            let e = venue_editor(l, &n)?;
            let path = e.save()?;
            Ok(json!({"path": path.display().to_string(), "state": e.result(vec![])}))
        }
        "venue.close" => {
            let n = s_arg(p, "name")?.to_string();
            let discard = p.get("discard").and_then(|v| v.as_bool()).unwrap_or(false);
            if let Some(e) = l.live.venues.get(&n) {
                if e.dirty && !discard {
                    return Err("unsaved venue edits: save first, or close with discard".into());
                }
            }
            if let Some(e) = l.live.venues.remove(&n) {
                if e.dirty && running_venue(l).as_deref() == Some(n.as_str()) {
                    if let Ok(v) = Venue::load(&n) {
                        l.system.as_ref().unwrap().set_venue(v);
                    }
                }
            }
            Ok(Value::Null)
        }
        "venue.use" => {
            // switch the running rig to another saved venue without restarting the output
            let n = s_arg(p, "name")?;
            let v = match l.live.venues.get(n) {
                Some(e) => e.venue.clone(),
                None => Venue::load(n)?,
            };
            sys(l)?.set_venue(v);
            Ok(Value::Null)
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}

// ------------------------------------------------------------------ per-frame struct

pub const PE_LIGHT_OV_STROBE: u32 = 1;
pub const PE_LIGHT_OV_BLACKOUT: u32 = 2;
pub const PE_LIGHT_OV_COLOR: u32 = 4;
pub const PE_LIGHT_OV_INTENSITY: u32 = 8;
pub const PE_LIGHT_OV_FLASH: u32 = 16;
pub const PE_LIGHT_OV_FREEZE: u32 = 32;
pub const PE_LIGHT_OV_CHASE: u32 = 64;
pub const PE_LIGHT_OV_BUILD: u32 = 128;

/// Live layer state per display frame (no allocation).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightLive {
    /// 0 show, 1 scene, 2 mix.
    pub mode: i32,
    pub mix: f32,
    /// How much of the output is the scene (animated 0..1), and scene→scene crossfade progress.
    pub scene_level: f32,
    pub crossfade: f32,
    pub override_count: u32,
    /// PE_LIGHT_OV_* bits of active (not fully released) overrides.
    pub override_mask: u32,
    pub chase_factor: f32,
    pub fog_armed: bool,
    pub fog_on: bool,
    /// A fog request was refused (reason in live.status fog.blocked).
    pub fog_blocked: bool,
    /// A control surface is attached (MIDI port open or mock).
    pub control_connected: bool,
    pub fog_level: f32,
    pub fog_remaining_s: f32,
    pub fog_cooldown_s: f32,
    /// Cue stack: current step (-1 none / not started), step count (0 = no stack), auto-follow
    /// countdown (-1 = waits for GO).
    pub stack_index: i32,
    pub stack_steps: i32,
    pub stack_follow_in_s: f32,
    /// Live beat clock: deck (-1 free-running), beat, BPM.
    pub clock_deck: i32,
    pub beat: f64,
    pub bpm: f64,
    /// Running build: progress 0..1 (-1 none / manual) and beats to the drop (-1 unknown).
    pub build_progress: f32,
    pub build_beats_left: f32,
    /// Deck source: 0 Summit's decks, 1 Pro DJ Link.
    pub source: i32,
    pub _pad2: i32,
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_live(h: *const PEEngine, out: *mut PELightLive) -> i32 {
    if h.is_null() || out.is_null() {
        super::set_error("null argument");
        return super::PE_ERR_NULL;
    }
    let p = &*h;
    super::guard(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let mut f = PELightLive { stack_index: -1, stack_follow_in_s: -1.0, clock_deck: -1, chase_factor: 1.0, build_progress: -1.0, build_beats_left: -1.0, ..Default::default() };
        f.source = l.follow.mode.load(std::sync::atomic::Ordering::Relaxed) as i32;
        if let Some(s) = &l.system {
            s.with_status(|st| {
                let lv = &st.live;
                f.mode = match lv.mode {
                    LiveMode::Show => 0,
                    LiveMode::Scene => 1,
                    LiveMode::Mix => 2,
                };
                f.mix = lv.mix;
                f.scene_level = lv.scene_level;
                f.crossfade = lv.crossfade;
                f.override_count = lv.overrides.len() as u32;
                for o in &lv.overrides {
                    f.override_mask |= match o.kind.as_str() {
                        "strobe" => PE_LIGHT_OV_STROBE,
                        "blackout" => PE_LIGHT_OV_BLACKOUT,
                        "color" => PE_LIGHT_OV_COLOR,
                        "intensity" => PE_LIGHT_OV_INTENSITY,
                        "flash" => PE_LIGHT_OV_FLASH,
                        "freeze" => PE_LIGHT_OV_FREEZE,
                        "chase_speed" => PE_LIGHT_OV_CHASE,
                        "build" => PE_LIGHT_OV_BUILD,
                        _ => 0,
                    };
                    if o.kind == "build" && !o.releasing {
                        f.build_progress = o.progress.unwrap_or(-1.0);
                        f.build_beats_left = o.beats_left.unwrap_or(-1.0);
                    }
                }
                f.chase_factor = lv.chase_factor;
                f.fog_armed = lv.fog.armed;
                f.fog_on = lv.fog.on;
                f.fog_blocked = lv.fog.blocked.is_some();
                f.fog_level = lv.fog.level;
                f.fog_remaining_s = lv.fog.remaining_s;
                f.fog_cooldown_s = lv.fog.cooldown_s;
                if let Some(stk) = &lv.stack {
                    f.stack_index = stk.index.map(|i| i as i32).unwrap_or(-1);
                    f.stack_steps = stk.steps as i32;
                    f.stack_follow_in_s = stk.follow_in_s.unwrap_or(-1.0);
                }
                f.clock_deck = lv.clock.deck;
                f.beat = lv.clock.beat;
                f.bpm = lv.clock.bpm;
            });
            f.control_connected = l.live.control.connected();
        }
        *out = f;
        super::PE_OK
    })
}

/// Standard base64 (Lighting UI agent: show.strip).
fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

#[cfg(any(target_os = "macos", test))]
fn should_skip_control_scan(listeners_ok: bool, last_gen: u64, gen: u64) -> bool {
    listeners_ok && last_gen == gen
}

#[cfg(test)]
mod control_scan_tests {
    use super::should_skip_control_scan;

    #[test]
    fn control_check_skips_when_connected_and_setup_gen_unchanged() {
        // CoreMIDI bumps setup_gen on unplug too, so connected state must not force polling.
        assert!(should_skip_control_scan(true, 42, 42));
        assert!(!should_skip_control_scan(true, 42, 43));
        assert!(!should_skip_control_scan(false, 42, 42));
    }
}
