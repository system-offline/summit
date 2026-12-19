//! Pixel bars (perform/LIGHTING_PIXELS.md): `pixel.*` methods of `pe_light_call`, per-cell output
//! for the visualizer (`pe_light_cells`) and an offline pattern preview for the gallery
//! (`pe_light_pixel_preview_*`: no lighting system, no output, nothing sent anywhere).

use std::ffi::c_char;

use perform_lighting::live::LiveCmd;
use perform_lighting::pixels::effects::{self, Ctx, Frame, Px};
use perform_lighting::pixels::live::{PixelCmd, PxTrigger};
use perform_lighting::pixels::render::{col_x, column_mean};
use perform_lighting::pixels::{catalog, emitted_to_look, venue as pxvenue, Pattern, PixelFx, PixelMap};
use perform_lighting::show::{Color, Look};
use perform_lighting::venue::Venue;
use serde_json::{json, Value};

use super::lighting::LightState;
use super::{guard, PEEngine, PE_ERR_NULL};

type R = Result<Value, String>;

/// One cell's live output (8 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightCell {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub _pad: u8,
    pub intensity: f32,
}

fn cell(l: &Look) -> PELightCell {
    let c = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    PELightCell { r: c(l.color[0]), g: c(l.color[1]), b: c(l.color[2]), _pad: 0, intensity: l.intensity }
}

/// `pixel.*` methods.
pub fn call(l: &mut LightState, m: &str, p: &Value) -> R {
    match m {
        "pixel.catalog" => Ok(serde_json::to_value(catalog()).unwrap_or(Value::Null)),
        "pixel.trigger" => {
            let s = l.system.as_ref().ok_or("lighting is off: turn it on first")?;
            // {"pattern":"shockwave"} (signature defaults) or a full trigger {"id","fx",…}
            let t: PxTrigger = if p.get("fx").is_some() {
                serde_json::from_value(p.clone()).map_err(|e| format!("bad trigger: {e}"))?
            } else {
                let name = p.get("pattern").and_then(|v| v.as_str()).ok_or("pattern or fx required")?;
                let pat = Pattern::from_name(name).ok_or_else(|| format!("unknown pattern {name:?}"))?;
                let mut t = PxTrigger::signature(pat);
                if let Some(h) = p.get("hold").and_then(|v| v.as_bool()) {
                    t.hold = h;
                }
                if let Some(c) = p.get("color").and_then(|v| serde_json::from_value::<Color>(v.clone()).ok()) {
                    t.color = Some(c);
                }
                if let Some(id) = p.get("id").and_then(|v| v.as_str()) {
                    t.id = id.into();
                }
                t
            };
            let id = t.id.clone();
            s.send(LiveCmd::Pixel(PixelCmd::Trigger(t)));
            Ok(json!({"id": id}))
        }
        "pixel.release" => {
            let s = l.system.as_ref().ok_or("lighting is off")?;
            let id = p.get("id").and_then(|v| v.as_str()).ok_or("id required")?;
            s.send(LiveCmd::Pixel(PixelCmd::Release(id.into())));
            Ok(Value::Null)
        }
        "pixel.release_all" => {
            if let Some(s) = l.system.as_ref() {
                s.send(LiveCmd::Pixel(PixelCmd::ReleaseAll));
            }
            Ok(Value::Null)
        }
        "pixel.status" => {
            let Some(s) = l.system.as_ref() else { return Ok(json!({"running": false, "triggers": [], "pixel_fixtures": 0})) };
            let v = s.venue();
            let map = PixelMap::new(&v);
            let n = map.fx.iter().filter(|f| f.cells > 1).count();
            Ok(json!({"running": true, "triggers": s.pixel_status(), "pixel_fixtures": n, "cells": map.ncells, "venue": v.name}))
        }
        // the pixel-bars venue: its address plan, and (create: true) write it from MAIN
        "pixel.venue" => {
            let main = Venue::load("MAIN")?;
            let plan = pxvenue::address_plan(&main);
            let exists = Venue::load(pxvenue::PIXEL_VENUE).is_ok();
            if p.get("create").and_then(|v| v.as_bool()).unwrap_or(false) {
                pxvenue::ensure_pixel_venue()?;
            }
            let names: std::collections::HashMap<u32, String> = main.fixtures.iter().map(|f| (f.id, f.name.clone())).collect();
            // [spatial] per-bar flip (segment 1 at the top) from the saved pixel venue
            let flips: std::collections::HashMap<u32, bool> =
                Venue::load(pxvenue::PIXEL_VENUE).map(|v| v.fixtures.iter().map(|f| (f.id, f.flip)).collect()).unwrap_or_default();
            Ok(json!({
                "name": pxvenue::PIXEL_VENUE,
                "exists": exists || p.get("create").and_then(|v| v.as_bool()).unwrap_or(false),
                "mode": "53CH",
                "cells": pxvenue::BAR_CELLS,
                "plan": plan.iter().map(|(id, u, a, b)| json!({"id": id, "name": names.get(id), "universe": u, "dmx": u + 1, "from": a, "to": b, "changed": a != b, "flip": flips.get(id).copied().unwrap_or(false)})).collect::<Vec<_>>(),
            }))
        }
        // [spatial] {"id": 12, "flip": true}: this bar is mounted with segment 1 at the top (saved in
        // "MAIN (pixel bars)"; a running rig picks it up when lighting restarts).
        "pixel.flip" => {
            let id = p.get("id").and_then(|v| v.as_u64()).ok_or("id required")? as u32;
            let on = p.get("flip").and_then(|v| v.as_bool()).ok_or("flip required")?;
            let mut v = pxvenue::ensure_pixel_venue()?;
            let f = v.fixtures.iter_mut().find(|f| f.id == id).ok_or_else(|| format!("no fixture {id}"))?;
            f.flip = on;
            v.save()?;
            Ok(json!({"id": id, "flip": on}))
        }
        _ => Err(format!("unknown method {m:?}")),
    }
}

/// Per-cell live output, `max(1, cells)` entries per venue fixture in venue order (the layout of
/// the visualizer's frame). Returns the cell count (may exceed cap), 0 when off or when the venue
/// has no pixel fixtures (use pe_light_fixtures), < 0 on error. No allocation for ≤ 256 cells.
#[no_mangle]
pub unsafe extern "C" fn pe_light_cells(h: *const PEEngine, out: *mut PELightCell, cap: usize) -> i32 {
    if h.is_null() {
        return PE_ERR_NULL;
    }
    let p = &*h;
    guard(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = &l.system else { return 0 };
        let mut buf = [Look::DARK; 256];
        let n = s.cells(&mut buf);
        if out.is_null() || cap == 0 || n == 0 {
            return n as i32;
        }
        if n <= 256 {
            for (i, c) in buf[..n.min(cap)].iter().enumerate() {
                *out.add(i) = cell(c);
            }
        } else {
            let mut all = vec![Look::DARK; n];
            s.cells(&mut all);
            for (i, c) in all[..n.min(cap)].iter().enumerate() {
                *out.add(i) = cell(c);
            }
        }
        n as i32
    })
}

/// Offline preview of one pixel pattern on a venue (the gallery): no lighting system, no output.
pub struct PixelPreview {
    venue: Venue,
    map: PixelMap,
    fx: PixelFx,
    group: Vec<usize>,
    frame: Box<Frame>,
    color: Color,
}

impl PixelPreview {
    pub fn new(venue: Venue, fx: PixelFx, group: &str, color: Color) -> PixelPreview {
        let map = PixelMap::new(&venue);
        let mut g = venue.resolve_group(group);
        if g.is_empty() {
            g = venue.resolve_group("all");
        }
        PixelPreview { map, fx, group: g, frame: Box::new(Frame::blank()), color, venue }
    }

    /// Render at beat `b` of a `len`-beat cue into per-cell looks (`max(1, cells)` per fixture).
    pub fn render(&mut self, b: f32, len: f32, out: &mut Vec<Look>) {
        out.clear();
        let n = self.group.len();
        let base = Look { color: self.color.to_f(), intensity: 1.0 };
        let nrow = self.group.iter().map(|&fi| self.map.range(fi).len()).max().unwrap_or(0);
        let nrow = if nrow > 1 { nrow } else { 16 };
        effects::prepare_into(&mut self.frame, &self.fx, &Ctx { b, len, beat: b as f64 }, &base, n, nrow);
        for (fi, f) in self.venue.fixtures.iter().enumerate() {
            let cells = f.cells.max(1) as usize;
            let Some(j) = self.group.iter().position(|&g| g == fi) else {
                out.extend(std::iter::repeat_n(Look::DARK, cells));
                continue;
            };
            let x = col_x(&self.map, fi, j, n);
            let r = self.map.range(fi);
            if r.len() > 1 {
                let nc = r.len();
                for k in 0..nc {
                    let px = Px { x, y: (k as f32 + 0.5) / nc as f32, col: j as u16, ncol: n as u16, row: k as u16, nrow: nc as u16 };
                    out.push(emitted_to_look(effects::sample(&self.fx, &self.frame, &px), &base));
                }
            } else {
                let l = emitted_to_look(column_mean(&self.fx, &self.frame, x, j, n), &base);
                out.extend(std::iter::repeat_n(l, cells));
            }
        }
    }
}

fn pixel_venue() -> Result<Venue, String> {
    Venue::load(pxvenue::PIXEL_VENUE).or_else(|_| pxvenue::pixel_bars_venue(&Venue::load("MAIN")?))
}

fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        None
    } else {
        unsafe { std::ffi::CStr::from_ptr(p) }.to_str().ok()
    }
}

/// Make a preview. venue: name | JSON | NULL = "MAIN (pixel bars)" (derived from MAIN if not saved);
/// fx: a `PixelFx` JSON or a pattern name; group: NULL = "bars". NULL on error (pe_last_error).
#[no_mangle]
pub unsafe extern "C" fn pe_light_pixel_preview_new(venue: *const c_char, fx: *const c_char, group: *const c_char) -> *mut PixelPreview {
    super::guard_ptr(|| {   // [crashproof] never panic across FFI
    let v = match cstr(venue).map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if s.starts_with('{') => Venue::from_json(s),
        // the pixel venue previews even before it's saved (derived from MAIN, not written)
        Some(s) if s == pxvenue::PIXEL_VENUE => pixel_venue(),
        Some(s) => Venue::load(s),
        None => pixel_venue(),
    };
    let v = match v {
        Ok(v) => v,
        Err(e) => {
            super::set_error(e);
            return std::ptr::null_mut();
        }
    };
    let fx = match cstr(fx).map(str::trim) {
        Some(s) if s.starts_with('{') => match serde_json::from_str::<PixelFx>(s) {
            Ok(f) => f,
            Err(e) => {
                super::set_error(format!("bad pixel fx: {e}"));
                return std::ptr::null_mut();
            }
        },
        Some(s) => match Pattern::from_name(s) {
            Some(p) => PixelFx::preset(p),
            None => {
                super::set_error(format!("unknown pattern {s:?}"));
                return std::ptr::null_mut();
            }
        },
        None => PixelFx::default(),
    };
    let g = cstr(group).unwrap_or("bars");
    Box::into_raw(Box::new(PixelPreview::new(v, fx, g, Color::rgb(255, 40, 120))))
    })
}

/// Render a preview frame at beat `beat` of a `len_beats` cue into out[0..cap] (same layout as
/// pe_light_cells); returns the cell count.
#[no_mangle]
pub unsafe extern "C" fn pe_light_pixel_preview_render(p: *mut PixelPreview, beat: f64, len_beats: f64, out: *mut PELightCell, cap: usize) -> i32 {
    if p.is_null() {
        return PE_ERR_NULL;
    }
    let pv = &mut *p;
    guard(|| {
        let mut v = Vec::with_capacity(128);
        pv.render(beat as f32, len_beats as f32, &mut v);
        if !out.is_null() {
            for (i, c) in v.iter().take(cap).enumerate() {
                *out.add(i) = cell(c);
            }
        }
        v.len() as i32
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_pixel_preview_free(p: *mut PixelPreview) {
    if !p.is_null() {
        super::guard_val((), || drop(Box::from_raw(p)));
    }
}

/// Engine-free info for the gallery (works with lighting off): `{"catalog":[…],"venue":{pixel.venue}}`;
/// create = write "MAIN (pixel bars)" from MAIN (a file under ~/summit/data/lighting/venues; no output).
/// NULL on error (pe_last_error); free with pe_string_free.
#[no_mangle]
pub extern "C" fn pe_light_pixel_info_json(create: bool) -> *mut c_char {
    super::guard_ptr(|| {
        let mut l = LightState::default();
        let venue = call(&mut l, "pixel.venue", &json!({"create": create})).unwrap_or_else(|e| json!({"error": e}));
        super::into_c_string(json!({"catalog": catalog(), "venue": venue}).to_string())
    })
}

/// [spatial] Engine-free: mark pixel bar `id` as upside down (segment 1 at the top) in "MAIN (pixel bars)".
/// 0 on success, < 0 on error (pe_last_error).
#[no_mangle]
pub extern "C" fn pe_light_pixel_flip(id: u32, flip: bool) -> i32 {
    super::guard(|| {   // [crashproof] never panic across FFI
    let mut l = LightState::default();
    match call(&mut l, "pixel.flip", &json!({"id": id, "flip": flip})) {
        Ok(_) => 0,
        Err(e) => {
            super::set_error(e);
            -1
        }
    }
    })
}

/// The preview's layout: `[{"id","name","kind","x","cells","on"}]` in venue order (`on` = in the previewed group).
#[no_mangle]
pub unsafe extern "C" fn pe_light_pixel_preview_layout_json(p: *const PixelPreview) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let pv = &*p;
    super::guard_ptr(|| {
        let v: Vec<Value> = pv
            .venue
            .fixtures
            .iter()
            .enumerate()
            .map(|(i, f)| json!({"id": f.id, "name": f.name, "kind": f.kind, "x": f.position.map(|p| p[0]).unwrap_or(0.0), "cells": f.cells.max(1), "on": pv.group.contains(&i)}))
            .collect();
        super::into_c_string(Value::Array(v).to_string())
    })
}
