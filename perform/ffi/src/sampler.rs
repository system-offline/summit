//! [sampler] `pe_sampler_*`: filling the sampler's slots, and what they are doing. Playing goes through commands
//! (`sampler_pad`, `sampler_stop`, `sampler_mode`, `sampler_level`, `sampler_volume`, `sampler_cue`, `sampler_bank`).
use std::ffi::c_char;
use std::path::Path;
use std::ptr;

use perform_engine::sampler::{SampleMode, SLOTS};
use perform_engine::SampleSpec;

use super::{cstr, engine, guard, guard_ptr, into_c_string, set_error, PEEngine, PE_ERR_ARG, PE_ERR_ENGINE, PE_ERR_NULL, PE_OK};

/// `PESampler` in perform_engine.h.
#[repr(C)]
pub struct PESampler {
    pub gen: u64,
    pub loaded: u64,
    pub playing: u64,
    pub waiting: u64,
    pub volume: f64,
    pub bank: i32,
    pub cue: bool,
    pub progress: [f32; SLOTS],
}

fn result(r: Result<(), String>) -> i32 {
    match r {
        Ok(()) => PE_OK,
        Err(e) => {
            set_error(e);
            PE_ERR_ENGINE
        }
    }
}

fn some(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

#[no_mangle]
pub unsafe extern "C" fn pe_sampler_load(h: *const PEEngine, slot: i32, path: *const c_char, bpm: f64, beats: f64, mode: i32, level: f64) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| {
        let path = match cstr(path, "path") {
            Ok(p) => p,
            Err(m) => {
                set_error(m);
                return PE_ERR_ARG;
            }
        };
        let mode = match mode {
            1 => SampleMode::Hold,
            2 => SampleMode::Loop,
            _ => SampleMode::OneShot,
        };
        let level = if level.is_finite() { level } else { 1.0 };
        result(e.sampler_load(u8::try_from(slot).unwrap_or(255), path, SampleSpec { bpm: some(bpm), beats: some(beats), mode, level }))
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_sampler_clear(h: *const PEEngine, slot: i32) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| result(e.sampler_clear(u8::try_from(slot).unwrap_or(255))))
}

#[no_mangle]
pub unsafe extern "C" fn pe_sampler_capture(h: *const PEEngine, deck: i32, path: *const c_char, beats: *mut f64, seconds: *mut f64) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    guard(|| {
        let r = cstr(path, "path").map_err(|m| m.to_string()).and_then(|p| e.sampler_capture(u8::try_from(deck).unwrap_or(255), Path::new(p)));
        if let Ok((b, s)) = &r {
            if !beats.is_null() {
                *beats = *b;
            }
            if !seconds.is_null() {
                *seconds = *s;
            }
        }
        result(r.map(|_| ()))
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_sampler_json(h: *const PEEngine) -> *mut c_char {
    let Some(e) = engine(h) else { return ptr::null_mut() };
    guard_ptr(|| into_c_string(serde_json::to_string(&e.sampler_slots()).unwrap_or_default()))
}

/// No allocation, no lock: a few times a second or per display frame.
#[no_mangle]
pub unsafe extern "C" fn pe_sampler_now(h: *const PEEngine, out: *mut PESampler) -> i32 {
    let Some(e) = engine(h) else { return PE_ERR_NULL };
    if out.is_null() {
        return PE_ERR_NULL;
    }
    guard(|| {
        let s = e.sampler_now();
        let mut progress = [0f32; SLOTS];
        for (o, x) in progress.iter_mut().zip(s.progress.iter().flatten()) {
            *o = *x;
        }
        *out = PESampler { gen: e.sampler_gen(), loaded: s.loaded, playing: s.playing, waiting: s.waiting, volume: s.volume, bank: s.bank as i32, cue: s.cue, progress };
        PE_OK
    })
}
