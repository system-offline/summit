//! `pe_light_*`: the lighting subsystem's C ABI (feature `lighting`, Mac only). Contract in
//! perform/LIGHTING.md; header in mac/Sources/CPerformEngine/include/perform_engine.h.
//!
//! Zero cost when off: `LightState::system` is `None` until `pe_light_enable` and is dropped by
//! `pe_light_disable` (render thread joined, output blackout + closed, shows freed). Generation
//! jobs only have a thread while one runs.

use std::ffi::c_char;
use std::sync::Arc;

use perform_engine::state::{host_seconds, host_ticks, DeckStatus};
use perform_engine::Engine;
use perform_lighting::analysis::AnalysisRequest;
use perform_lighting::jobs::Jobs;
use perform_lighting::output::OutputSpec;
use perform_lighting::show::Show;
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, DeckSource, LightingSystem, Look, MixInput, Settings};

use super::{cstr, guard, guard_ptr, into_c_string, result, set_error, PEEngine, PE_ERR_ARG, PE_ERR_ENGINE, PE_ERR_NULL, PE_OK};

#[derive(Default)]
pub struct LightState {
    pub system: Option<LightingSystem>,
    pub jobs: Jobs,
    /// Settings survive disable/enable within a session.
    pub settings: Option<Settings>,
    /// Live lighting: open editors, fog settings, control surface (lighting_live.rs).
    pub live: crate::lighting_live::LiveState,
    /// Deck source: Summit's decks or Pro DJ Link (lighting_link.rs).
    pub follow: crate::lighting_link::Follow,
    /// [energy] the global energy level (High / Low), kept across disable / enable (lighting_energy.rs).
    pub energy: perform_lighting::energy::EnergyLevel,
    /// [colorsets] the night's colour theme (None = no colour set), kept across disable / enable (lighting_colorsets.rs).
    pub theme: Option<perform_lighting::colorsets::live::Active>,
}

/// Decks the lights follow (all of the engine's).
pub const PE_LIGHT_DECKS: usize = perform_lighting::DECKS;

pub const PE_LIGHT_OUTPUT_NONE: i32 = 0;
pub const PE_LIGHT_OUTPUT_ARTNET: i32 = 1;
pub const PE_LIGHT_OUTPUT_ENTTEC: i32 = 2;
pub const PE_LIGHT_OUTPUT_CONTROL_ONE: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightFrame {
    pub enabled: bool,
    pub running: bool,
    pub blackout: bool,
    /// Legacy: follow mode is "loudest".
    pub follow_master: bool,
    /// An output is set and its last send succeeded.
    pub output_ok: bool,
    /// [mixlight] 0 auto (follows the mix), 1 faders, 2 loudest deck.
    pub follow_mode: u8,
    /// [mixlight] Leading deck and the other primary in the blend (−1 = none; Auto only).
    pub lead: i8,
    pub second: i8,
    pub fixture_count: u32,
    /// Measured render rate (target 44).
    pub fps: f32,
    /// Render + send time per frame, µs (smoothed).
    pub render_us: f32,
    /// Master dimmer 0..1.
    pub master: f32,
    pub frames: u64,
    /// Per deck: 0 none, 1 show, 2 autoloop.
    pub deck_light: [i32; PE_LIGHT_DECKS],
    /// Per deck mix weight (0 = not contributing).
    pub weights: [f32; PE_LIGHT_DECKS],
    /// Per deck position (s) the lights were rendered at.
    pub positions: [f64; PE_LIGHT_DECKS],
    pub jobs_running: u32,
    /// [flash] 1 = the flash limit is holding the rig back right now.
    pub flash_limiting: u32,
    /// [mixlight] Per deck: role now (0 off, 1 lead, 2 second primary, 3 layer), kind (1 = layer,
    /// inferred or chosen, audible or not), the user's choice (0 auto, 1 primary, 2 layer, 3 off).
    pub roles: [u8; PE_LIGHT_DECKS],
    pub layer: [u8; PE_LIGHT_DECKS],
    pub role_choice: [u8; PE_LIGHT_DECKS],
    /// [mixlight] Deck the lead is held on (−1 = not held); deck a handover is waiting for a beat for.
    pub hold: i8,
    pub pending: i8,
    pub _pad3: [u8; 2],
    /// [mixlight] Share of the fixtures the second primary's show is on (0..0.5).
    pub share: f32,
    pub _pad4: u32,
}

/// One fixture's current output (venue fixture order), for previews / the visualizer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightFixture {
    pub id: u32,
    /// Emitter colour at full (0..255): r, g, b, white, amber, uv.
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub w: u8,
    pub a: u8,
    pub uv: u8,
    pub _pad: [u8; 2],
    /// 0..1, after mixing, strobe and the master dimmer.
    pub intensity: f32,
    /// Movement, -1..1 (NaN = fixture has no movement / not decoded yet).
    pub pan: f32,
    pub tilt: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PELightJob {
    /// 0..1.
    pub progress: f32,
    pub done: bool,
    pub failed: bool,
    pub _pad: [u8; 2],
    pub elapsed_ms: f64,
}

/// Reads the engine's per-frame state (the same path as `pe_frame`: never waits on the audio thread).
pub(crate) struct EngineSource(pub(crate) Arc<Engine>);

impl DeckSource for EngineSource {
    fn read(&mut self) -> MixInput {
        let f = self.0.frame();
        let s = &f.snap;
        let mut decks = [DeckInput::default(); PE_LIGHT_DECKS];
        // the engine's decks (the lighting follows up to PE_LIGHT_DECKS; the rest stay empty)
        for i in 0..PE_LIGHT_DECKS.min(s.decks.len()).min(f.status.len()) {
            decks[i] = deck_input(&s.decks[i], f.status[i] == DeckStatus::Ready, f.load_gen[i]);
        }
        MixInput { decks, crossfader: s.crossfader, published_at: if s.host_ticks == 0 { 0.0 } else { host_seconds(s.host_ticks) } }
    }
    fn now(&mut self) -> f64 {
        host_seconds(host_ticks())
    }
}

/// One of the engine's decks as the lights see it.
pub fn deck_input(d: &perform_engine::state::DeckSnap, loaded: bool, load_gen: u64) -> DeckInput {
    DeckInput {
        loaded,
        load_gen,
        playing: d.playing,
        position: d.heard,
        rate: d.heard_rate,
        volume: d.volume,
        bpm: d.bpm,
        beat_offset: d.beat_offset,
        loop_start: d.loop_start,
        loop_end: d.loop_end,
        mix: deck_mix(d),
    }
}

/// [mixlight] The deck's channel strip as the lights' mix brain reads it.
fn deck_mix(d: &perform_engine::state::DeckSnap) -> perform_lighting::DeckMix {
    use perform_engine::dsp::{eq_gain_in, FILTER_DEAD};
    let f = d.filter.clamp(0.0, 1.0) - 0.5;
    let filter = if f.abs() <= FILTER_DEAD { 0.0 } else { (f.signum() * (f.abs() - FILTER_DEAD) / (0.5 - FILTER_DEAD)) as f32 };
    let st = &d.stems;
    perform_lighting::DeckMix {
        eq: d.eq.map(|v| eq_gain_in(v, d.isolator)),
        filter,
        stems: if st.ready { std::array::from_fn(|k| if st.on[k] { st.level[k] } else { 0.0 }) } else { [1.0; 4] },
        xf_side: match d.xf_assign {
            0 => perform_lighting::XfSide::A,
            1 => perform_lighting::XfSide::Thru,
            _ => perform_lighting::XfSide::B,
        },
        duration: d.duration,
        speed: if d.playing && d.rate > 0.0 { (d.speed / d.rate) as f32 } else { 1.0 },
    }
}

unsafe fn state<'a>(h: *const PEEngine) -> Option<&'a PEEngine> {
    if h.is_null() {
        set_error("null engine handle");
        None
    } else {
        Some(&*h)
    }
}

unsafe fn opt_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        None
    } else {
        std::ffi::CStr::from_ptr(p).to_str().ok()
    }
}

/// The running system's quick handle (None = lighting is off). Never waits for `p.light`.
pub(crate) fn quick(p: &PEEngine) -> Option<perform_lighting::system::Quick> {
    p.light_quick.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_quick(p: &PEEngine, l: &LightState) {
    *p.light_quick.lock().unwrap_or_else(|e| e.into_inner()) = l.system.as_ref().map(|s| s.quick());
}

/// Resolve the `venue` argument of `pe_light_enable`.
pub fn resolve_venue(arg: Option<&str>) -> Result<Venue, String> {
    let a = arg.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("MAIN");
    if a.starts_with('{') {
        return Venue::from_json(a);
    }
    if a.contains('/') {
        let s = std::fs::read_to_string(a).map_err(|e| format!("{a}: {e}"))?;
        return Venue::from_json(&s);
    }
    match Venue::load(a) {
        Ok(v) => Ok(v),
        // [pixels] derived from MAIN on first use
        Err(_) if a == perform_lighting::pixels::venue::PIXEL_VENUE => perform_lighting::pixels::venue::ensure_pixel_venue(),
        Err(_) => import_venue(a),
    }
}

/// Import a venue from the active SoundSwitch project (read-only) and save it.
pub fn import_venue(name: &str) -> Result<Venue, String> {
    let proj = perform_lighting::soundswitch::active_project().ok_or("no SoundSwitch project found")?;
    let bin = proj.join("SoundSwitchVenues.bin");
    let b = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let v = perform_lighting::soundswitch::venues::import(&b, name, &format!("SoundSwitch: {}", bin.display()))?;
    v.save()?;
    Ok(v)
}

fn bad_deck(deck: i32) -> bool {
    if !(0..PE_LIGHT_DECKS as i32).contains(&deck) {
        set_error(format!("deck must be 0..3, got {deck}"));
        return true;
    }
    false
}

// ------------------------------------------------------------------ lifecycle

/// Turn lighting on with a venue: NULL/"" = "MAIN"; a venue name (from
/// ~/summit/data/lighting/venues/, imported from SoundSwitch on first use); a path to a venue JSON
/// file; or venue JSON itself. Re-enabling replaces the running system. Output starts as none.
#[no_mangle]
pub unsafe extern "C" fn pe_light_enable(h: *const PEEngine, venue: *const c_char) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    let arg = opt_str(venue).map(str::to_string);
    guard(|| {
        let v = match resolve_venue(arg.as_deref()) {
            Ok(v) => v,
            Err(e) => {
                set_error(e);
                return PE_ERR_ARG;
            }
        };
        let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = l.system.take() {
            set_quick(p, &l);
            l.settings = Some(old.settings());
            drop(old);
        }
        let settings = l.settings.clone().unwrap_or_default();
        let r = result(LightingSystem::start(v, Box::new(crate::lighting_link::FollowSource::new(EngineSource(p.engine.clone()), &l.follow)), settings).map(|s| {
            s.set_publish_hook(light_hook(p.light_shared.clone())); // [zerocopy]
            l.system = Some(s);
        }));
        set_quick(p, &l);
        if r == PE_OK {
            crate::lighting_energy::on_enable(&l); // [energy]
            crate::lighting_colorsets::on_enable(&l); // [colorsets]
            crate::lighting_live::on_enable(&mut l);
        }
        r
    })
}

/// Turn lighting off: joins the render thread, blacks out and closes the output, frees shows.
#[no_mangle]
pub unsafe extern "C" fn pe_light_disable(h: *const PEEngine) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    guard(|| {
        let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        crate::lighting_control::on_disable(&mut l);
        if let Some(s) = l.system.take() {
            set_quick(p, &l);
            l.settings = Some(s.settings());
            drop(s);
        }
        // [zerocopy] the render thread has stopped (joined): this is the only writer now
        p.light_shared.write(PELightShared::default());
        PE_OK
    })
}

/// [rig] Hand the running lighting system of `from` to `to` without a restart: the DMX output stays open and sending,
/// the venue, settings, overrides and holds stay; the lights follow `to`'s decks (shows must be loaded again).
/// `from` is left with lighting off and may be destroyed. PE_ERR_ENGINE when `from` has none; any system `to` had is
/// replaced.
#[no_mangle]
pub unsafe extern "C" fn pe_light_move(from: *const PEEngine, to: *const PEEngine) -> i32 {
    let (Some(a), Some(b)) = (state(from), state(to)) else { return PE_ERR_NULL };
    if std::ptr::eq(a, b) {
        return PE_OK;
    }
    guard(|| {
        let mut moved = {
            let mut l = a.light.lock().unwrap_or_else(|e| e.into_inner());
            if l.system.is_none() {
                set_error("lighting is off");
                return PE_ERR_ENGINE;
            }
            let jobs = std::mem::take(&mut l.jobs); // generation goes on where it runs
            let m = std::mem::take(&mut *l);
            l.jobs = jobs;
            set_quick(a, &l);
            m
        };
        // [r31] A system `to` already runs stops first: two threads publishing to one region could mix a frame.
        let old = {
            let mut l = b.light.lock().unwrap_or_else(|e| e.into_inner());
            let jobs = std::mem::take(&mut l.jobs);
            let old = std::mem::take(&mut *l);
            l.jobs = jobs;
            old
        };
        drop(old); // joins its thread, outside the lock
        *moved.follow.engine_loads.lock().unwrap_or_else(|e| e.into_inner()) = Default::default();
        let src = crate::lighting_link::FollowSource::new(EngineSource(b.engine.clone()), &moved.follow);
        let ok = moved.system.as_ref().is_some_and(|s| s.attach(Box::new(src), light_hook(b.light_shared.clone())));
        a.light_shared.write(PELightShared::default());
        let mut l = b.light.lock().unwrap_or_else(|e| e.into_inner());
        moved.jobs = std::mem::take(&mut l.jobs);
        let old = std::mem::replace(&mut *l, moved);
        set_quick(b, &l);
        drop(l);
        drop(old);
        if ok { PE_OK } else { set_error("the lighting thread didn't answer"); PE_ERR_ENGINE }
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_enabled(h: *const PEEngine) -> bool {
    state(h).map(|p| p.light.lock().map(|l| l.system.is_some()).unwrap_or(false)).unwrap_or(false)
}

// ------------------------------------------------------------------ shows

fn with_system(p: &PEEngine, f: impl FnOnce(&LightingSystem) -> i32) -> i32 {
    let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
    match &l.system {
        Some(s) => f(s),
        None => {
            set_error("lighting is off");
            PE_ERR_ENGINE
        }
    }
}

/// Put a show (JSON, schema in LIGHTING.md) on a deck; NULL = clear (autoloop). The show is bound to
/// the track currently on the deck: loading another track drops it.
#[no_mangle]
pub unsafe extern "C" fn pe_light_load_show(h: *const PEEngine, deck: i32, show_json: *const c_char) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    if bad_deck(deck) {
        return PE_ERR_ARG;
    }
    let json = opt_str(show_json).map(str::to_string);
    guard(|| {
        let show = match json.as_deref().map(Show::from_json).transpose() {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return PE_ERR_ARG;
            }
        };
        let gen = p.engine.frame().load_gen[deck as usize];
        with_system(p, |s| {
            s.load_show(deck as usize, show, Some(gen));
            PE_OK
        })
    })
}

/// Load the saved show for `track_id` (~/summit/data/lighting/shows/<id>.json) onto a deck.
/// Returns 1 if a show was loaded, 0 if there is none (the deck plays the autoloop), < 0 on error.
#[no_mangle]
pub unsafe extern "C" fn pe_light_load_track(h: *const PEEngine, deck: i32, track_id: *const c_char) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    if bad_deck(deck) {
        return PE_ERR_ARG;
    }
    let id = match cstr(track_id, "track_id") {
        Ok(s) => s.to_string(),
        Err(e) => {
            set_error(e);
            return PE_ERR_ARG;
        }
    };
    guard(|| {
        let exists = Show::path_for(&id).exists();
        let show = if exists {
            match Show::load(&id) {
                Ok(s) => Some(s).filter(|s| !s.is_blank()),
                Err(e) => {
                    set_error(e);
                    return PE_ERR_ENGINE;
                }
            }
        } else {
            None
        };
        let gen = p.engine.frame().load_gen[deck as usize];
        let loaded = show.is_some();
        {
            let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
            l.follow.engine_loads.lock().unwrap_or_else(|e| e.into_inner())[deck as usize] = Some((id.clone(), gen));
            // following Pro DJ Link: remembered for when the lights follow Summit's decks again
            if l.follow.following.load(std::sync::atomic::Ordering::Relaxed) == crate::lighting_link::SOURCE_PRODJLINK {
                return if loaded { 1 } else { 0 };
            }
        }
        with_system(p, |s| {
            s.load_show(deck as usize, show, Some(gen));
            if loaded {
                1
            } else {
                0
            }
        })
    })
}

/// Does a saved show exist for this track?
#[no_mangle]
pub unsafe extern "C" fn pe_light_has_show(track_id: *const c_char) -> bool {
    super::guard_val(false, || opt_str(track_id).map(|id| Show::path_for(id).exists()).unwrap_or(false))
}

/// The saved show JSON for a track (timeline + sections for the UI), NULL if none. Free with pe_string_free.
#[no_mangle]
pub unsafe extern "C" fn pe_light_show_json(track_id: *const c_char) -> *mut c_char {
    let Some(id) = opt_str(track_id) else {
        set_error("track_id is null");
        return std::ptr::null_mut();
    };
    guard_ptr(|| match std::fs::read_to_string(Show::path_for(id)) {
        Ok(s) => into_c_string(s),
        Err(e) => {
            set_error(e.to_string());
            std::ptr::null_mut()
        }
    })
}

/// Delete a track's saved show. PE_OK also when there was none.
#[no_mangle]
pub unsafe extern "C" fn pe_light_remove_show(track_id: *const c_char) -> i32 {
    guard(|| {   // [crashproof] never panic across FFI
    let id = match cstr(track_id, "track_id") {
        Ok(s) => s,
        Err(e) => {
            set_error(e);
            return PE_ERR_ARG;
        }
    };
    let p = Show::path_for(id);
    perform_lighting::energy::store::remove_low(id); // [energy]
    perform_lighting::colorsets::store::remove_variants(id); // [colorsets]
    match std::fs::remove_file(&p) {
        Ok(()) => {
            perform_lighting::show::note_saved();
            PE_OK
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => PE_OK,
        Err(e) => {
            set_error(format!("{}: {e}", p.display()));
            PE_ERR_ENGINE
        }
    }
    })
}

/// Import a track's SoundSwitch script (found through the active project's TrackMap by path) as
/// its show, for the current venue, and save it. Lighting must be on (the venue maps fixture ids).
#[no_mangle]
pub unsafe extern "C" fn pe_light_import_soundswitch_show(h: *const PEEngine, track_id: *const c_char, track_path: *const c_char, bpm: f64) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    let (id, path) = match (cstr(track_id, "track_id"), cstr(track_path, "track_path")) {
        (Ok(a), Ok(b)) => (a.to_string(), b.to_string()),
        (Err(e), _) | (_, Err(e)) => {
            set_error(e);
            return PE_ERR_ARG;
        }
    };
    guard(|| {
        let venue = {
            let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
            match &l.system {
                Some(s) => s.venue().clone(),
                None => {
                    set_error("lighting is off");
                    return PE_ERR_ENGINE;
                }
            }
        };
        let r = (|| {
            let proj = perform_lighting::soundswitch::active_project().ok_or("no SoundSwitch project found")?;
            let f = perform_lighting::soundswitch::ssfile::find_script(&proj, &path).ok_or("no SoundSwitch script for this track")?;
            let mut show = perform_lighting::soundswitch::ssfile::import_file(&f, &venue, &id, if bpm > 0.0 { bpm } else { 0.0 })?;
            show.meta.track_path = Some(path.clone());
            perform_lighting::soundswitch::ssfile::align_to_summit(&mut show); // [codec] SoundSwitch → Summit timeline
            perform_lighting::edit::save_generated(&show).map(|_| ())
        })();
        result(r.map_err(|e: String| e))
    })
}

// ------------------------------------------------------------------ generation

/// Start generating a light show for a track on a worker thread (analysis + auto-scripter), saved to
/// shows/<track_id>.json when done. Works whether lighting is on or off. bpm ≤ 0 / NaN = unknown;
/// beat_offset in seconds (the grid phase); duration in seconds (0 = unknown); style NULL = default.
#[no_mangle]
pub unsafe extern "C" fn pe_light_generate(
    h: *const PEEngine,
    track_id: *const c_char,
    path: *const c_char,
    bpm: f64,
    beat_offset: f64,
    duration: f64,
    style: *const c_char,
    out_job: *mut u64,
) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    let (id, path) = match (cstr(track_id, "track_id"), cstr(path, "path")) {
        (Ok(a), Ok(b)) => (a.to_string(), b.to_string()),
        (Err(e), _) | (_, Err(e)) => {
            set_error(e);
            return PE_ERR_ARG;
        }
    };
    let style = opt_str(style).unwrap_or(perform_lighting::generate::STYLES[0]).to_string();
    guard(|| {
        let req = AnalysisRequest {
            track_id: id.clone(),
            path: path.clone(),
            bpm: if bpm.is_finite() { bpm } else { 0.0 },
            beat_offset_ms: if beat_offset.is_finite() { beat_offset * 1000.0 } else { 0.0 },
            duration_ms: if duration.is_finite() && duration > 0.0 { duration * 1000.0 } else { 0.0 },
        };
        let job = p.light.lock().unwrap_or_else(|e| e.into_inner()).jobs.start(req, style.clone());
        if !out_job.is_null() {
            *out_job = job;
        }
        PE_OK
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_job(h: *const PEEngine, job: u64, out: *mut PELightJob) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    if out.is_null() {
        set_error("out is null");
        return PE_ERR_NULL;
    }
    guard(|| {
        let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        l.jobs.reap();
        match l.jobs.state(job) {
            Some(s) => {
                *out = PELightJob { progress: s.progress, done: s.done, failed: s.error.is_some(), _pad: [0; 2], elapsed_ms: s.elapsed_ms };
                PE_OK
            }
            None => {
                set_error(format!("no job {job}"));
                PE_ERR_ARG
            }
        }
    })
}

/// Job details as JSON: {"id","track_id","progress","done","error","show_path","elapsed_ms","stage",
/// "model_used","model_pending","model_note"} ([songform2] stage: "analyse" | "stems" | "model" | "show";
/// model_used: null until the analysis is done; model_pending: the section model would listen on a pass that
/// may separate stems).
#[no_mangle]
pub unsafe extern "C" fn pe_light_job_json(h: *const PEEngine, job: u64) -> *mut c_char {
    let Some(p) = state(h) else { return std::ptr::null_mut() };
    guard_ptr(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        match l.jobs.state(job) {
            Some(s) => into_c_string(
                serde_json::json!({"id": s.id, "track_id": s.track_id, "progress": s.progress, "done": s.done,
                    "error": s.error, "show_path": s.show_path, "elapsed_ms": s.elapsed_ms,
                    "stage": s.stage, "model_used": s.model_used, "model_pending": s.model_pending, "model_note": s.model_note, "themes": s.themes})
                .to_string(),
            ),
            None => {
                set_error(format!("no job {job}"));
                std::ptr::null_mut()
            }
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn pe_light_job_cancel(h: *const PEEngine, job: u64) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    guard(|| {
        p.light.lock().unwrap_or_else(|e| e.into_inner()).jobs.cancel(job);
        PE_OK
    })
}

// ------------------------------------------------------------------ output + commands

/// Choose the DMX output: kind 0 none, 1 Art-Net (target "host[:port]", NULL = 127.0.0.1:6454),
/// 2 Enttec DMX USB Pro (target = serial device, e.g. /dev/cu.usbserial-EN123456; `universe` = which
/// venue universe it carries), 3 SoundSwitch Control One / Micro DMX over USB (target = serial number
/// or NULL for the first unit; venue universes 0/1 → DMX 1/2; connects and reconnects on its own
/// thread, errors such as "quit SoundSwitch" show in pe_light_status_json "output_error"). The old
/// output gets a blackout frame and is closed (the USB interface released). An output that doesn't open is
/// an error and changes nothing: the old one goes on (over a running output of another kind a Control One
/// is waited for, at most 1.5 s, so call that off the main thread).
#[no_mangle]
pub unsafe extern "C" fn pe_light_set_output(h: *const PEEngine, kind: i32, target: *const c_char, universe: i32) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    let target = opt_str(target).unwrap_or("").to_string();
    let spec = match kind {
        PE_LIGHT_OUTPUT_NONE => OutputSpec::None,
        PE_LIGHT_OUTPUT_ARTNET => OutputSpec::ArtNet { target },
        PE_LIGHT_OUTPUT_ENTTEC => {
            if target.is_empty() {
                set_error("Enttec needs a serial device path");
                return PE_ERR_ARG;
            }
            OutputSpec::Enttec { port: target, universe: universe.clamp(0, 32767) as u16 }
        }
        // The only path that opens the real Control One (supervised first test: see CONTROL_ONE.md).
        PE_LIGHT_OUTPUT_CONTROL_ONE => OutputSpec::ControlOne { serial: if target.is_empty() { None } else { Some(target) } },
        k => {
            set_error(format!("unknown output kind {k}"));
            return PE_ERR_ARG;
        }
    };
    guard(|| {
        // the port opens before the lock: a slow serial device must not hold up Blackout
        if quick(p).is_none() {
            return with_system(p, |_| PE_OK); // "lighting is off"
        }
        let mut current = String::new();
        with_system(p, |s| {
            s.with_status(|st| current.clone_from(&st.output));
            PE_OK
        });
        // When reopening an Enttec serial device, stop and release the previous writer thread before opening the same path
        // so two writers never overlap on one FTDI device.
        if let OutputSpec::Enttec { port, .. } = &spec {
            if current.contains(port.as_str()) {
                with_system(p, |s| {
                    s.set_output_boxed(None);
                    PE_OK
                });
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
                while std::time::Instant::now() < deadline {
                    let mut still = false;
                    with_system(p, |s| {
                        s.with_status(|st| still = st.output.contains(port.as_str()));
                        PE_OK
                    });
                    if !still {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        }
        match spec.open_beside(&current) {
            Ok(out) => with_system(p, |s| {
                s.set_output_boxed(out);
                PE_OK
            }),
            Err(e) => {
                set_error(e);
                PE_ERR_ENGINE
            }
        }
    })
}

/// JSON array of serial devices that may be DMX interfaces (/dev/cu.usbserial*, /dev/cu.usbmodem*).
#[no_mangle]
pub extern "C" fn pe_light_serial_ports_json() -> *mut c_char {
    guard_ptr(|| into_c_string(serde_json::to_string(&perform_lighting::output::serial_ports()).unwrap_or_else(|_| "[]".into())))
}

/// Commands as JSON: {"type":"blackout","on":bool} | {"type":"master","value":0..1} |
/// {"type":"follow","mode":"auto"|"faders"|"loudest"} | {"type":"hold","deck":0..3|null} |
/// {"type":"role","deck":0..3,"role":"auto"|"primary"|"layer"|"off"} | {"type":"follow_master","on":bool} (legacy) | {"type":"autoloop","name":"dynamic"|"upbeat"|"smooth"|"random"|null} |
/// {"type":"source","name":"engine"|"prodjlink"} (which decks the lights follow; lighting_link.rs) |
/// {"type":"shows_changed"} (the app wrote or removed a show file itself).
#[no_mangle]
pub unsafe extern "C" fn pe_light_command(h: *const PEEngine, json: *const c_char) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    let j = match cstr(json, "json").and_then(|s| serde_json::from_str::<serde_json::Value>(s).map_err(|e| e.to_string())) {
        Ok(j) => j,
        Err(e) => {
            set_error(e);
            return PE_ERR_ARG;
        }
    };
    guard(|| {
        let ty = j["type"].as_str().unwrap_or("");
        if ty == "source" {
            return set_source(p, j["name"].as_str().unwrap_or(""));
        }
        if ty == "shows_changed" {
            perform_lighting::show::note_saved();
            return PE_OK;
        }
        if ty == "colorset" {
            return crate::lighting_colorsets::set_active(p, j["set"].as_str().unwrap_or(""), j["theme"].as_str().unwrap_or("")); // [colorsets]
        }
        if ty == "colorset_pair" {
            return crate::lighting_colorsets::set_pair(p, &j); // [colorsets]
        }
        if ty == "energy" {
            return crate::lighting_energy::set_level(p, j["level"].as_str().unwrap_or("")); // [energy]
        }
        let apply: Box<dyn FnOnce(&mut Settings)> = match ty {
            "blackout" => {
                let on = j["on"].as_bool().unwrap_or(true);
                Box::new(move |s| s.blackout = on)
            }
            "master" => match j["value"].as_f64() {
                Some(v) if (0.0..=1.0).contains(&v) => Box::new(move |s| s.master = v as f32),
                _ => {
                    set_error("master: value must be 0..1");
                    return PE_ERR_ARG;
                }
            },
            // [flash] {"type":"flash_limit","per_s":0|3|5}: 0 = no limit
            "flash_limit" => match j["per_s"].as_u64().map(|v| v as u8).filter(|v| perform_lighting::flash::LIMITS.contains(v)) {
                Some(v) => Box::new(move |s| s.flash_limit = v),
                None => {
                    set_error("flash_limit: per_s must be 0, 3 or 5");
                    return PE_ERR_ARG;
                }
            },
            "follow_master" => {
                let on = j["on"].as_bool().unwrap_or(true);
                // legacy switch: on = loudest deck only, off = blend by the faders
                Box::new(move |s| s.follow = if on { perform_lighting::FollowMode::Loudest } else { perform_lighting::FollowMode::Faders })
            }
            // [mixlight]
            "follow" => match j["mode"].as_str().and_then(perform_lighting::FollowMode::parse) {
                Some(m) => Box::new(move |s| s.follow = m),
                None => {
                    set_error("follow: mode must be auto | faders | loudest");
                    return PE_ERR_ARG;
                }
            },
            "hold" => {
                let deck = j["deck"].as_u64().map(|d| d as usize).filter(|d| *d < PE_LIGHT_DECKS);
                Box::new(move |s| s.hold = deck)
            }
            "role" => {
                let role = match j["role"].as_str().unwrap_or("auto") {
                    "auto" => perform_lighting::RoleChoice::Auto,
                    "primary" => perform_lighting::RoleChoice::Primary,
                    "layer" => perform_lighting::RoleChoice::Layer,
                    "off" => perform_lighting::RoleChoice::Off,
                    r => {
                        set_error(format!("role: unknown role {r:?} (auto | primary | layer | off)"));
                        return PE_ERR_ARG;
                    }
                };
                match j["deck"].as_u64().map(|d| d as usize).filter(|d| *d < PE_LIGHT_DECKS) {
                    Some(d) => Box::new(move |s| s.roles[d] = role),
                    None => {
                        set_error("role: deck must be 0..3");
                        return PE_ERR_ARG;
                    }
                }
            }
            "autoloop" => {
                let name = j["name"].as_str().map(str::to_string);
                if let Some(n) = &name {
                    if !perform_lighting::autoloop::NAMES.contains(&n.as_str()) {
                        set_error(format!("unknown autoloop {n:?}"));
                        return PE_ERR_ARG;
                    }
                }
                Box::new(move |s| s.autoloop = name)
            }
            t => {
                set_error(format!("unknown lighting command {t:?}"));
                return PE_ERR_ARG;
            }
        };
        if let Some(q) = quick(p) {
            q.update_settings(apply);
            return PE_OK;
        }
        let mut l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        match &l.system {
            Some(s) => s.update_settings(apply),
            None => apply(l.settings.get_or_insert_with(Settings::default)),
        }
        PE_OK
    })
}

/// Switch the deck source live (no restart). Back to Summit's decks: the shows last loaded with
/// `pe_light_load_track` come back if those tracks are still on the decks.
fn set_source(p: &PEEngine, name: &str) -> i32 {
    use crate::lighting_link::{SOURCE_ENGINE, SOURCE_PRODJLINK};
    let m = match name {
        "engine" | "summit" => SOURCE_ENGINE,
        "prodjlink" => SOURCE_PRODJLINK,
        n => {
            set_error(format!("unknown lighting source {n:?} (engine | prodjlink)"));
            return PE_ERR_ARG;
        }
    };
    let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
    l.follow.mode.store(m, std::sync::atomic::Ordering::Relaxed); // the source reloads the decks' shows (off this lock)
    PE_OK
}

// ------------------------------------------------------------------ state

/// For tests: run `f` while this thread holds the lighting mutex (`tests/light_shared.rs`).
#[doc(hidden)]
pub unsafe fn with_light_lock<R>(h: *const PEEngine, f: impl FnOnce() -> R) -> R {
    let _l = (*h).light.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

/// Per-frame lighting status (cheap struct copy; zeroed with enabled = false when off).
#[no_mangle]
pub unsafe extern "C" fn pe_light_frame(h: *const PEEngine, out: *mut PELightFrame) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    if out.is_null() {
        set_error("out is null");
        return PE_ERR_NULL;
    }
    guard(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let mut f = PELightFrame { jobs_running: l.jobs.running() as u32, ..Default::default() };
        let settings = match &l.system {
            Some(s) => {
                let st = s.status();
                f.enabled = true;
                f.running = st.running;
                f.output_ok = !st.output.is_empty() && st.output_error.is_none();
                f.fixture_count = s.venue().fixtures.len() as u32;
                f.fps = st.fps;
                f.render_us = st.render_us;
                f.frames = st.frames;
                f.deck_light = st.deck_light.map(|d| d as i32);
                f.lead = st.mix.lead;
                f.second = st.mix.second;
                f.pending = st.mix.pending;
                f.share = st.mix.share;
                f.roles = st.mix.roles.map(|r| r as u8);
                f.layer = st.mix.layer.map(|l| l as u8);
                f.weights = st.weights;
                f.positions = st.positions;
                s.settings()
            }
            None => l.settings.clone().unwrap_or_default(),
        };
        f.blackout = settings.blackout;
        f.follow_master = settings.follow == perform_lighting::FollowMode::Loudest;
        f.follow_mode = settings.follow as u8;
        f.hold = settings.hold.map(|d| d as i8).unwrap_or(-1);
        f.role_choice = settings.roles.map(|r| r as u8);
        if f.follow_mode != 0 || !f.enabled {
            f.lead = -1;
            f.second = -1;
            f.pending = -1;
        }
        f.master = settings.master;
        *out = f;
        PE_OK
    })
}

/// Current per-fixture output into out[0..cap] (venue fixture order, as in pe_light_venue_json).
/// Returns the fixture count (may exceed cap), 0 when lighting is off, < 0 on error. No allocation.
#[no_mangle]
pub unsafe extern "C" fn pe_light_fixtures(h: *const PEEngine, out: *mut PELightFixture, cap: usize) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    guard(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = &l.system else { return 0 };
        let v = s.venue();
        let n = v.fixtures.len();
        if out.is_null() || cap == 0 {
            return n as i32;
        }
        // copy looks without allocating: 64 at a time
        let mut buf = [Look::DARK; 64];
        let mut start = 0;
        let total = n.min(cap);
        // looks() copies from the start; for > 64 fixtures fetch in one go into a stack chunk loop
        if total <= 64 {
            s.looks(&mut buf[..total]);
            fill(out, &buf[..total], &v.fixtures[..total], 0);
            motion(s, out, total);
        } else {
            let mut all = vec![Look::DARK; n];
            s.looks(&mut all);
            while start < total {
                let end = (start + 64).min(total);
                fill(out, &all[start..end], &v.fixtures[start..end], start);
                start = end;
            }
            motion(s, out, total);
        }
        n as i32
    })
}

/// Build movement (live-lighting agent): pan/tilt -1..1 for fixtures that move this frame.
unsafe fn motion(s: &LightingSystem, out: *mut PELightFixture, total: usize) {
    use perform_lighting::build::Motion;
    let mut stack = [Motion::NONE; 64];
    let mut heap;
    let buf: &mut [Motion] = if total <= 64 {
        &mut stack[..total]
    } else {
        heap = vec![Motion::NONE; total];
        &mut heap
    };
    if !s.motion(buf) {
        return; // nothing moves (the common case): pan/tilt stay NaN
    }
    for (i, m) in buf.iter().enumerate() {
        (*out.add(i)).pan = m.pan;
        (*out.add(i)).tilt = m.tilt;
    }
}

unsafe fn fill(out: *mut PELightFixture, looks: &[Look], fx: &[perform_lighting::Fixture], at: usize) {
    for (i, (l, f)) in looks.iter().zip(fx).enumerate() {
        let c = |x: f32| x.round().clamp(0.0, 255.0) as u8;
        *out.add(at + i) = PELightFixture {
            id: f.id,
            r: c(l.color[0]),
            g: c(l.color[1]),
            b: c(l.color[2]),
            w: c(l.color[3]),
            a: c(l.color[4]),
            uv: c(l.color[5]),
            _pad: [0; 2],
            intensity: l.intensity,
            pan: f32::NAN,
            tilt: f32::NAN,
        };
    }
}

/// The 512 DMX slots last rendered for `universe` into out (512 bytes). PE_ERR_ARG if the venue
/// doesn't use that universe or lighting is off.
#[no_mangle]
pub unsafe extern "C" fn pe_light_dmx(h: *const PEEngine, universe: i32, out: *mut u8) -> i32 {
    let Some(p) = state(h) else { return PE_ERR_NULL };
    if out.is_null() {
        set_error("out is null");
        return PE_ERR_NULL;
    }
    guard(|| with_system(p, |s| match s.universes().iter().find(|(u, _)| *u as i32 == universe) {
        Some((_, d)) => {
            std::ptr::copy_nonoverlapping(d.as_ptr(), out, 512);
            PE_OK
        }
        None => {
            set_error(format!("universe {universe} not in the venue"));
            PE_ERR_ARG
        }
    }))
}

/// The running venue as JSON (fixtures with patch, channels, positions; groups). NULL when off.
#[no_mangle]
pub unsafe extern "C" fn pe_light_venue_json(h: *const PEEngine) -> *mut c_char {
    let Some(p) = state(h) else { return std::ptr::null_mut() };
    guard_ptr(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        match &l.system {
            Some(s) => into_c_string(serde_json::to_string(&*s.venue()).unwrap()),
            None => {
                set_error("lighting is off");
                std::ptr::null_mut()
            }
        }
    })
}

/// Slow-path status JSON: {"enabled","venue","output","output_error","show_ids":[a,b],"settings":{…},
/// "styles":[…],"autoloops":[…],"jobs_running"}.
#[no_mangle]
pub unsafe extern "C" fn pe_light_status_json(h: *const PEEngine) -> *mut c_char {
    let Some(p) = state(h) else { return std::ptr::null_mut() };
    guard_ptr(|| {
        let l = p.light.lock().unwrap_or_else(|e| e.into_inner());
        let (st, venue, settings) = match &l.system {
            Some(s) => (Some(s.status()), Some(s.venue().name.clone()), s.settings()),
            None => (None, None, l.settings.clone().unwrap_or_default()),
        };
        let j = serde_json::json!({
            "enabled": st.is_some(),
            "venue": venue,
            "output": st.as_ref().map(|s| s.output.clone()).filter(|s| !s.is_empty()),
            "output_error": st.as_ref().and_then(|s| s.output_error.clone()),
            "show_ids": st.as_ref().map(|s| s.show_ids.to_vec()).unwrap_or_default(),
            // [zerocopy] no "fps" here: it moves every poll (the app reads it from PELightFrame), so the status
            // stays byte-identical while nothing changed and the app decodes it only on a change
            "settings": {"master": settings.master, "blackout": settings.blackout,
                         "follow_master": settings.follow == perform_lighting::FollowMode::Loudest, "follow": settings.follow.name(), "hold": settings.hold, "autoloop": settings.autoloop, "flash_limit": settings.flash_limit},
            "styles": perform_lighting::generate::STYLES,
            "autoloops": perform_lighting::autoloop::NAMES,
            "jobs_running": l.jobs.running(),
        });
        into_c_string(j.to_string())
    })
}

/// Venues: {"saved": [names in ~/summit/data/lighting/venues], "soundswitch": [venue names in the
/// active SoundSwitch project], "soundswitch_project": path|null}.
#[no_mangle]
pub extern "C" fn pe_light_venues_json() -> *mut c_char {
    guard_ptr(|| {   // [crashproof] never panic across FFI
    let saved: Vec<String> = std::fs::read_dir(perform_lighting::data_dir().join("venues"))
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string)).collect())
        .unwrap_or_default();
    let proj = perform_lighting::soundswitch::active_project();
    let ss = proj
        .as_ref()
        .and_then(|p| std::fs::read(p.join("SoundSwitchVenues.bin")).ok())
        .and_then(|b| perform_lighting::soundswitch::venues::list(&b).ok())
        .unwrap_or_default();
    into_c_string(serde_json::json!({"saved": saved, "soundswitch": ss, "soundswitch_project": proj.map(|p| p.display().to_string())}).to_string())
    })
}

/// Import (or re-import) a venue from the active SoundSwitch project, save it, return its JSON.
#[no_mangle]
pub unsafe extern "C" fn pe_light_import_venue(name: *const c_char) -> *mut c_char {
    let n = opt_str(name).unwrap_or("MAIN").to_string();
    guard_ptr(|| match import_venue(&n) {
        Ok(v) => into_c_string(serde_json::to_string(&v).unwrap()),
        Err(e) => {
            set_error(e);
            std::ptr::null_mut()
        }
    })
}

/// Control One / Micro DMX units on the bus, read-only (nothing is opened):
/// [{"model","vendor_id","product_id","serial","location_id","device_version"}].
#[no_mangle]
pub extern "C" fn pe_light_usb_devices_json() -> *mut c_char {
    guard_ptr(|| {   // [crashproof] never panic across FFI
    let list: Vec<serde_json::Value> = perform_lighting::output::control_one::discover()
        .into_iter()
        .map(|d| serde_json::json!({"model": d.model.name(), "vendor_id": d.vendor_id, "product_id": d.product_id,
            "serial": d.serial, "location_id": d.location_id, "device_version": d.device_version}))
        .collect();
    into_c_string(serde_json::Value::Array(list).to_string())
    })
}

// ------------------------------------------------------------------ [zerocopy] the lighting region

/// Fixtures the region carries (venue order); `pe_light_fixtures` still serves bigger venues.
pub const PE_LIGHT_SHARED_FIXTURES: usize = 512;

/// What the lighting render thread publishes after every frame (44 Hz) into its own seqlock region
/// (`pe_light_shared`): the per-frame status, the per-fixture output and the output's name / error.
/// Readers never take the lighting mutex (`p.light`) nor the render thread's publish lock.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PELightShared {
    pub frame: PELightFrame,
    /// Fixtures in the venue (may exceed PE_LIGHT_SHARED_FIXTURES; only that many are in `fixtures`).
    pub fixture_count: u32,
    /// Bumps when `output` / `output_error` change.
    pub output_rev: u32,
    /// NUL-terminated (cut to fit).
    pub output: [u8; 64],
    pub output_error: [u8; 192],
    pub fixtures: [PELightFixture; PE_LIGHT_SHARED_FIXTURES],
}

impl Default for PELightShared {
    fn default() -> Self {
        PELightShared {
            frame: PELightFrame { lead: -1, second: -1, pending: -1, hold: -1, ..Default::default() },
            fixture_count: 0,
            output_rev: 0,
            output: [0; 64],
            output_error: [0; 192],
            fixtures: [PELightFixture::default(); PE_LIGHT_SHARED_FIXTURES],
        }
    }
}

pub type LightRegion = perform_engine::seqlock::SeqLock<PELightShared>;

fn put_str(dst: &mut [u8], s: &str) {
    let n = s.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
    dst[n..].fill(0);
}

/// PELightFrame from a render-thread status (`settings` = the render thread's copy). No allocation.
fn frame_from(st: &perform_lighting::system::Status, fixtures: usize, jobs: u32) -> PELightFrame {
    let settings = &st.settings;
    let mut f = PELightFrame {
        jobs_running: jobs,
        enabled: true,
        running: st.running,
        output_ok: !st.output.is_empty() && st.output_error.is_none(),
        fixture_count: fixtures as u32,
        fps: st.fps,
        render_us: st.render_us,
        frames: st.frames,
        deck_light: st.deck_light.map(|d| d as i32),
        lead: st.mix.lead,
        second: st.mix.second,
        pending: st.mix.pending,
        share: st.mix.share,
        roles: st.mix.roles.map(|r| r as u8),
        layer: st.mix.layer.map(|l| l as u8),
        weights: st.weights,
        positions: st.positions,
        flash_limiting: st.flash.limiting as u32,
        ..Default::default()
    };
    f.blackout = settings.blackout;
    f.follow_master = settings.follow == perform_lighting::FollowMode::Loudest;
    f.follow_mode = settings.follow as u8;
    f.hold = settings.hold.map(|d| d as i8).unwrap_or(-1);
    f.role_choice = settings.roles.map(|r| r as u8);
    if f.follow_mode != 0 {
        f.lead = -1;
        f.second = -1;
        f.pending = -1;
    }
    f.master = settings.master;
    f
}

/// The render thread's publisher: one writer (the render thread), a boxed copy target kept across
/// frames (no allocation per frame).
pub fn light_hook(region: std::sync::Arc<LightRegion>) -> perform_lighting::system::PublishHook {
    let scratch = std::sync::Mutex::new(Box::new(PELightShared::default()));
    Box::new(move |st, venue, looks, motion| {
        // only the render thread calls this: the mutex is never contended (it just makes the closure Sync)
        let Ok(mut s) = scratch.try_lock() else { return };
        let n = venue.fixtures.len().min(looks.len());
        s.frame = frame_from(st, venue.fixtures.len(), perform_lighting::jobs::RUNNING.load(std::sync::atomic::Ordering::Relaxed));
        s.fixture_count = venue.fixtures.len() as u32;
        let out_now = (st.output.as_str(), st.output_error.as_deref().unwrap_or(""));
        let cur_err_len = s.output_error.iter().position(|&b| b == 0).unwrap_or(0);
        let cur_out_len = s.output.iter().position(|&b| b == 0).unwrap_or(0);
        if &s.output[..cur_out_len] != out_now.0.as_bytes() || &s.output_error[..cur_err_len] != out_now.1.as_bytes() {
            put_str(&mut s.output, out_now.0);
            put_str(&mut s.output_error, out_now.1);
            s.output_rev = s.output_rev.wrapping_add(1);
        }
        let m = n.min(PE_LIGHT_SHARED_FIXTURES);
        unsafe { fill(s.fixtures.as_mut_ptr(), &looks[..m], &venue.fixtures[..m], 0) };
        for i in 0..m {
            if let Some(mv) = motion.get(i).filter(|mv| !mv.is_none()) {
                s.fixtures[i].pan = mv.pan;
                s.fixtures[i].tilt = mv.tilt;
            }
        }
        region.write(**s);
    })
}

/// [zerocopy] The lighting region (`PELightShared`), valid until `pe_destroy`. `frame.enabled` is false while
/// lighting is off (then read `pe_light_frame` for the remembered settings). Read with `pe_seq_begin` / `pe_seq_valid`.
#[no_mangle]
pub unsafe extern "C" fn pe_light_shared(h: *const PEEngine) -> *const LightRegion {
    match state(h) {
        Some(p) => std::sync::Arc::as_ptr(&p.light_shared),
        None => std::ptr::null(),
    }
}
