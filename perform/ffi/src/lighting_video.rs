//! [video] Offline show sampler for the show-video renderer (mac/Sources/Summit/Lighting/Video/Render,
//! perform/video/RENDER.md): a show evaluated on a venue at any track time, in memory. No engine, no
//! lighting system, no output: nothing is sent anywhere and nothing is written.
//!
//! Stateless in time: `pe_light_sample_show(t)` depends only on (show, venue, t), so frames can be
//! rendered in any order and re-rendered bit-identically.

use std::ffi::c_char;

use perform_lighting::build::Motion;
use perform_lighting::live::Clock;
use perform_lighting::pixels::render::RenderPx;
use perform_lighting::render::PreparedShow;
use perform_lighting::show::{Look, Show};
use perform_lighting::venue::{ChannelKind, Venue};
use serde_json::json;

use super::{guard, PE_ERR_NULL};

/// One fixture at one instant (40 bytes). Colour 0..1 per emitter; intensity 0..1 with the show's
/// strobes and envelopes applied; pan/tilt/spin -1..1 (NaN = the show doesn't move it).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightSample {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub w: f32,
    pub a: f32,
    pub uv: f32,
    pub intensity: f32,
    pub pan: f32,
    pub tilt: f32,
    pub spin: f32,
}

/// One pixel cell at one instant (16 bytes): colour 0..1, absolute intensity 0..1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightCellF {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub intensity: f32,
}

pub struct ShowSampler {
    venue: Venue,
    show: PreparedShow,
    px: RenderPx,
    moves: Vec<bool>,
    looks: [Vec<Look>; 2],
    motion: Vec<Motion>,
    cells: Vec<Look>,
    ncells: usize,
}

fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        None
    } else {
        unsafe { std::ffi::CStr::from_ptr(p) }.to_str().ok()
    }
}

impl ShowSampler {
    fn new(show: Show, venue: Venue) -> ShowSampler {
        let n = venue.fixtures.len();
        let ncells = venue.fixtures.iter().map(|f| f.cells.max(1) as usize).sum();
        let moves = venue
            .fixtures
            .iter()
            .map(|f| f.kind == "mover" || f.kind == "effect" || f.channels.iter().any(|c| matches!(c.kind, ChannelKind::Pan | ChannelKind::Tilt)))
            .collect();
        ShowSampler {
            show: PreparedShow::new(show, &venue),
            px: RenderPx::new(&venue),
            moves,
            looks: [vec![Look::DARK; n], vec![Look::DARK; n]],
            motion: vec![Motion::NONE; n],
            cells: Vec::with_capacity(ncells),
            ncells,
            venue,
        }
    }

    fn sample(&mut self, t_s: f64) {
        let t_ms = t_s * 1000.0;
        let beat = self.show.compiled.beat_at(t_ms);
        self.looks[0].fill(Look::DARK);
        self.show.eval(t_ms, beat, &mut self.looks[0]);
        // pixel cells exactly as the live renderer mixes one deck at full weight
        self.px.eval_deck(0, &self.show, t_ms, beat, &mut self.looks[0]);
        self.px.deck_idle(1);
        self.px.mix(&[1.0, 0.0], &self.looks);
        self.px.before_live(&self.looks[0]);
        let bpm = if self.show.compiled.show.meta.bpm > 0.0 { self.show.compiled.show.meta.bpm } else { 120.0 };
        self.px.finish(&mut self.looks[0], Clock { beat, bpm, deck: 0 }, t_s, 1.0, None);
        self.px.cells_into(&self.venue, &self.looks[0], &mut self.cells);
        self.motion.fill(Motion::NONE);
        self.show.motion(t_ms, beat, &self.moves, &mut self.motion);
    }
}

/// Make a sampler. show: a path to a show JSON, or the JSON itself; venue: a saved venue name, a
/// venue JSON, or NULL/"" (the show's venue if saved, else MAIN). NULL on error (pe_last_error).
#[no_mangle]
pub unsafe extern "C" fn pe_light_show_sampler_new(show: *const c_char, venue: *const c_char) -> *mut ShowSampler {
    super::guard_ptr(|| {
        let Some(s) = cstr(show).map(str::trim).filter(|s| !s.is_empty()) else {
            super::set_error("show required");
            return std::ptr::null_mut();
        };
        let text = if s.starts_with('{') {
            s.to_string()
        } else {
            match std::fs::read_to_string(s) {
                Ok(t) => t,
                Err(e) => {
                    super::set_error(format!("{s}: {e}"));
                    return std::ptr::null_mut();
                }
            }
        };
        let show = match Show::from_json(&text) {
            Ok(s) => s,
            Err(e) => {
                super::set_error(format!("bad show: {e}"));
                return std::ptr::null_mut();
            }
        };
        let v = match cstr(venue).map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) if s.starts_with('{') => Venue::from_json(s),
            Some(s) => Venue::load(s),
            None => show.meta.venue.as_deref().map(Venue::load).unwrap_or_else(|| Venue::load("MAIN")).or_else(|_| Venue::load("MAIN")),
        };
        match v {
            Ok(v) => Box::into_raw(Box::new(ShowSampler::new(show, v))),
            Err(e) => {
                super::set_error(e);
                std::ptr::null_mut()
            }
        }
    })
}

/// Evaluate the show at track time `t_seconds`. Fills out[0..cap] (venue fixture order) and, when
/// `cells` is non-NULL, cells[0..cells_cap] (max(1, cells) entries per fixture, venue order: the
/// pe_light_cells layout). Returns the fixture count.
#[no_mangle]
pub unsafe extern "C" fn pe_light_sample_show(s: *mut ShowSampler, t_seconds: f64, out: *mut PELightSample, cap: usize, cells: *mut PELightCellF, cells_cap: usize) -> i32 {
    if s.is_null() {
        return PE_ERR_NULL;
    }
    let sp = &mut *s;
    guard(|| {
        sp.sample(t_seconds);
        if !out.is_null() {
            for (i, l) in sp.looks[0].iter().take(cap).enumerate() {
                let m = sp.motion[i];
                let c = l.color;
                *out.add(i) = PELightSample {
                    r: c[0] / 255.0,
                    g: c[1] / 255.0,
                    b: c[2] / 255.0,
                    w: c[3] / 255.0,
                    a: c[4] / 255.0,
                    uv: c[5] / 255.0,
                    intensity: l.intensity,
                    pan: m.pan,
                    tilt: m.tilt,
                    spin: m.spin,
                };
            }
        }
        if !cells.is_null() {
            for (i, l) in sp.cells.iter().take(cells_cap).enumerate() {
                *cells.add(i) = PELightCellF { r: l.color[0] / 255.0, g: l.color[1] / 255.0, b: l.color[2] / 255.0, intensity: l.intensity };
            }
        }
        sp.looks[0].len() as i32
    })
}

/// Track-grid beat at a track time (beat 0 = the show's first downbeat).
#[no_mangle]
pub unsafe extern "C" fn pe_light_show_sampler_beat(s: *const ShowSampler, t_seconds: f64) -> f64 {
    if s.is_null() {
        return 0.0;
    }
    super::guard_val(0.0, || (*s).show.compiled.beat_at(t_seconds * 1000.0))
}

/// `{"track_id","title","bpm","beat_offset_ms","beats_per_bar","duration_ms","style","fixtures","cells",
/// "sections":[{"kind","label","start_ms","end_ms","energy","why"}],"venue":{…venue JSON…}}`.
/// Free with pe_string_free.
#[no_mangle]
pub unsafe extern "C" fn pe_light_show_sampler_info_json(s: *const ShowSampler) -> *mut c_char {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    let sp = &*s;
    super::guard_ptr(|| {
        let show = &sp.show.compiled.show;
        let sections: Vec<_> = show
            .sections
            .iter()
            .map(|x| json!({"kind": x.kind, "label": x.label, "start_ms": show.to_ms(x.start), "end_ms": show.to_ms(x.end), "energy": x.energy, "why": x.why}))
            .collect();
        let venue: serde_json::Value = serde_json::from_str(&sp.venue.to_json_pretty()).unwrap_or(serde_json::Value::Null);
        super::into_c_string(
            json!({"track_id": show.meta.track_id, "title": show.meta.title, "bpm": show.meta.bpm, "beat_offset_ms": show.meta.beat_offset_ms,
                "beats_per_bar": show.meta.beats_per_bar, "duration_ms": show.meta.duration_ms, "style": show.meta.style,
                "fixtures": sp.venue.fixtures.len(), "cells": sp.ncells, "sections": sections, "venue": venue})
            .to_string(),
        )
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_show_sampler_free(s: *mut ShowSampler) {
    super::guard_val((), || {   // [crashproof] never panic across FFI
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
    })
}

/// [video] Direct a film: show + venue + music analysis -> the edit decision list (perform/video/EDL.md) as JSON.
/// Pure and deterministic (same inputs, style and seed = the same bytes); reads files only.
///
/// show: path to a show JSON or the JSON. venue: saved name | JSON | NULL (the show's venue, else MAIN).
/// analysis: path | JSON | NULL (NULL = `analysis/<track_id>.json` in the lighting data dir if present; without one
/// the structure comes from the show's sections or its light).
/// options: NULL or JSON `{"style":"showcase"|"minimal","seed":1,"cut":"full"|<seconds>,
/// "overlays":false,"aspect":1.7777}`. Returns NULL on error (pe_last_error); free with pe_string_free.
#[no_mangle]
pub unsafe extern "C" fn pe_video_direct(show: *const c_char, venue: *const c_char, analysis: *const c_char, options: *const c_char) -> *mut c_char {
    super::guard_ptr(|| {
        let fail = |e: String| {
            super::set_error(e);
            std::ptr::null_mut()
        };
        let read = |s: &str| -> Result<String, String> {
            if s.starts_with('{') {
                Ok(s.to_string())
            } else {
                std::fs::read_to_string(s).map_err(|e| format!("{s}: {e}"))
            }
        };
        let Some(s) = cstr(show).map(str::trim).filter(|s| !s.is_empty()) else { return fail("show required".into()) };
        let show = match read(s).and_then(|t| Show::from_json(&t).map_err(|e| format!("bad show: {e}"))) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let v = match cstr(venue).map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) if s.starts_with('{') => Venue::from_json(s),
            Some(s) => Venue::load(s),
            None => show.meta.venue.as_deref().map(Venue::load).unwrap_or_else(|| Venue::load("MAIN")).or_else(|_| Venue::load("MAIN")),
        };
        let venue = match v {
            Ok(v) => v,
            Err(e) => return fail(e),
        };
        let analysis: Option<perform_lighting::analysis::Analysis> = match cstr(analysis).map(str::trim).filter(|s| !s.is_empty()) {
            Some(a) => match read(a).and_then(|t| serde_json::from_str(&t).map_err(|e| format!("bad analysis: {e}"))) {
                Ok(a) => Some(a),
                Err(e) => return fail(e),
            },
            None => {
                let p = perform_lighting::data_dir().join("analysis").join(format!("{}.json", show.meta.track_id));
                std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok())
            }
        };
        let mut opts = summit_director::Options::default();
        if let Some(o) = cstr(options).map(str::trim).filter(|s| !s.is_empty()) {
            let j: serde_json::Value = match serde_json::from_str(o) {
                Ok(j) => j,
                Err(e) => return fail(format!("bad options: {e}")),
            };
            if let Some(s) = j.get("style").and_then(|v| v.as_str()) {
                if !summit_director::STYLES.iter().any(|(id, _)| *id == s) {
                    return fail(format!("unknown style {s:?}"));
                }
                opts.style = s.to_string();
            }
            if let Some(n) = j.get("seed").and_then(|v| v.as_u64()) {
                opts.seed = n;
            }
            match j.get("cut") {
                Some(c) if c.as_f64().is_some_and(|x| x > 0.0) => opts.cut = summit_director::Cut::Highlight { seconds: c.as_f64().unwrap_or(30.0) },
                _ => {}
            }
            if let Some(b) = j.get("overlays").and_then(|v| v.as_bool()) {
                opts.overlays = b;
            }
            if let Some(a) = j.get("aspect").and_then(|v| v.as_f64()).filter(|a| *a > 0.2 && *a < 5.0) {
                opts.aspect = a;
            }
        }
        let edl = summit_director::direct_show(&show, &venue, analysis.as_ref(), &opts);
        let problems = edl.validate();
        if !problems.is_empty() {
            return fail(format!("the director produced an invalid EDL: {}", problems.join("; ")));
        }
        super::into_c_string(edl.to_json())
    })
}
