//! C ABI over summit_core (feature `core`): Summit's library database, scanner and analysis queue.
//! Header: perform/ffi/include/summit_core.h. Swift: mac/Sources/PerformEngine/Core.swift.
//!
//! One generic entry point, `sc_call(h, method, params_json)`, carries every library method (see
//! `summit_core::api::METHODS`), so new methods never change the ABI. Bulk binary data (artwork, waveforms) has
//! its own functions. Every function may be called from any thread; `sc_close` must be the last call on a handle.

use std::ffi::c_char;
use std::ptr;

use summit_core::Core;

use super::{cstr, guard_ptr, into_bytes, into_c_string, set_error};

pub const SC_ABI_VERSION: u32 = 1;

/// Opaque handle.
pub struct SCCore {
    core: Core,
    // --- Native services agent: phone sync / device sync, made on the first phone.* / sync.* call.
    services: std::sync::OnceLock<summit_server::Server>,
    /// [beatlab] Which beat-grid tracker `sc_open` registered: "sbt" or "dsp" (see `beatgrid.tracker`).
    beat_tracker: &'static str,
}

// --- [beatlab] Which beat tracker makes the grids, and why a track's grid is what it is.

/// `beatgrid.tracker {}` → `{"tracker": "sbt" | "dsp", "model_path", "model_present", "restart_needed"}`.
/// `tracker` is what this open registered (the analyzer is chosen once, in `sc_open`); `model_present`
/// is the file's state now; `restart_needed` = they disagree (the model arrived or went after the open).
fn beat_tracker_status(registered: &str) -> serde_json::Value {
    #[cfg(feature = "ml")]
    let (path, present) = (summit_ml::beat_this::model_path().to_string_lossy().into_owned(), summit_ml::beat_this::available());
    #[cfg(not(feature = "ml"))]
    let (path, present) = (String::new(), false);
    serde_json::json!({
        "tracker": registered,
        "model_path": path,
        "model_present": present,
        "restart_needed": present != (registered == "sbt"),
    })
}

/// `beatgrid.why {id | uid}` → `{"why": the track's `beatgrid_why` blob (JSON) or null, "analyzer_version",
/// "updated_at"}`. null = the grid was not made by the current beat-grid analyzer (imported, older, or none yet).
fn beatgrid_why(core: &Core, params: &str) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let id = p.get("id").and_then(serde_json::Value::as_i64);
    let uid = p.get("uid").and_then(serde_json::Value::as_str).map(String::from);
    if id.is_none() && uid.is_none() {
        return Err("id or uid: missing".into());
    }
    core.db
        .read(|c| {
            let mut st = c.prepare_cached(
                "SELECT b.data, b.analyzer_version, b.updated_at FROM analysis_blobs b JOIN tracks t ON t.id = b.track_id
                 WHERE b.kind = ?1 AND (t.id = ?2 OR t.uid = ?3)",
            )?;
            let mut rows = st.query((summit_analysis::core_adapter::GRID_WHY_BLOB, id, uid))?;
            Ok(match rows.next()? {
                Some(r) => {
                    let data: Vec<u8> = r.get(0)?;
                    serde_json::json!({
                        "why": serde_json::from_slice::<serde_json::Value>(&data).unwrap_or(serde_json::Value::Null),
                        "analyzer_version": r.get::<_, Option<i64>>(1)?,
                        "updated_at": r.get::<_, Option<i64>>(2)?,
                    })
                }
                None => serde_json::json!({"why": null, "analyzer_version": null, "updated_at": null}),
            })
        })
        .map_err(|e| e.to_string())
}

/// Once per library: the tracks whose auto cues are not on the bars of their own grid are analyzed for cues again (lowest
/// priority). Three kinds: the grid was made again after the cues, before the queue saw to that itself; cue 1 is not on
/// the first bar line of the grid the decks play (cues older than the rule for half-tempo songs); and an intro that
/// is off the steady rest of its track (`summit_analysis::lead`). The user's cues and grids stay as they are.
pub(crate) fn repair_cue_bars(core: &Core) -> Result<usize, String> {
    const KEY: &str = "repair.cue_bars";
    const DONE: &str = "1";
    let ids = core
        .db
        .read(|c| {
            if c.query_row("SELECT value FROM settings WHERE key = ?1", [KEY], |r| r.get::<_, String>(0)).ok().as_deref() == Some(DONE) {
                return Ok(None);
            }
            let mut st = c.prepare(
                "SELECT s.track_id, COALESCE(g.finished_at, 0) > COALESCE(s.finished_at, 0) FROM analysis_state s
                 JOIN analysis_state g ON g.track_id = s.track_id AND g.kind = 'beatgrid' AND g.status = 'done'
                 WHERE s.kind = 'structure' AND s.status = 'done'",
            )?;
            let all = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            let mut ids = vec![];
            for (id, stale) in all {
                let grids = summit_core::library::grids(c, id)?;
                let cue = c
                    .query_row("SELECT start_ms FROM cues WHERE track_id = ?1 AND source = 'analyzed' AND kind = 'hot' AND slot = 0", [id], |r| r.get::<_, f64>(0))
                    .ok();
                let off_bar = cue.zip(summit_core::library::played_grid(&grids)).is_some_and(|(cue, p)| {
                    let first = summit_analysis::core_adapter::from_core(&p.grid, false).beats(cue / 1000.0 + 0.02).into_iter().find(|b| b.in_bar == 1);
                    first.is_none_or(|b| (b.time * 1000.0 - cue).abs() > 15.0)
                });
                if stale || off_bar || grids.iter().any(|g| g.source == "analyzed" && summit_analysis::lead::find(g).is_some()) {
                    ids.push(id);
                }
            }
            Ok(Some(ids))
        })
        .map_err(|e| e.to_string())?;
    let Some(ids) = ids else { return Ok(0) };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    core.db
        .write(|c| {
            for id in &ids {
                c.execute("UPDATE analysis_state SET status = 'queued', priority = -1, queued_at = ?2, error = NULL WHERE track_id = ?1 AND kind = 'structure' AND status = 'done'", (id, now))?;
            }
            c.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", (KEY, DONE))?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    if !ids.is_empty() {
        core.analysis.notify();
    }
    Ok(ids.len())
}

/// Whether an `analysis.queue_missing` call covers `kind` (no `kinds` = all of them).
fn wants_kind(params: &str, kind: &str) -> bool {
    let p: serde_json::Value = serde_json::from_str(params).unwrap_or(serde_json::Value::Null);
    match p.get("kinds").and_then(serde_json::Value::as_array) {
        Some(k) => k.iter().any(|x| x.as_str() == Some(kind)),
        None => true,
    }
}

/// Queue (lowest priority, like `analysis.queue_missing`) every finished beat grid stored by an analyzer older
/// than the Summit Beat Tracker's version. Failed and running jobs are left alone. Returns how many.
/// The analysed row is replaced; a user's or imported grid stays the active one, as with any re-analysis.
#[cfg(feature = "ml")]
fn requeue_older_grids(core: &Core) -> Result<usize, String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let n = core
        .db
        .write(|c| {
            Ok(c.execute(
                "UPDATE analysis_state SET status = 'queued', priority = -1, queued_at = ?1, error = NULL
                 WHERE kind = 'beatgrid' AND status = 'done' AND version < ?2
                   AND track_id IN (SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0)",
                (now, summit_analysis::BEATGRID_VERSION as i64),
            )?)
        })
        .map_err(|e| e.to_string())?;
    if n > 0 {
        core.analysis.notify();
    }
    Ok(n)
}

/// Queue again the grids that are the basic tracker's only because the beat model didn't load in that session, if it
/// loads now. Returns how many.
#[cfg(feature = "ml")]
fn requeue_unloaded_grids(core: &Core) -> Result<usize, String> {
    let like = format!("%\"fallback\":\"coarse tracker: {}%", summit_ml::models::LOAD_FAILED);
    let ids: Vec<i64> = core
        .db
        .read(|c| {
            let mut st = c.prepare(
                "SELECT b.track_id FROM analysis_blobs b JOIN analysis_state a ON a.track_id = b.track_id AND a.kind = 'beatgrid' AND a.status = 'done'
                 WHERE b.kind = ?1 AND CAST(b.data AS TEXT) LIKE ?2",
            )?;
            let v = st.query_map((summit_analysis::core_adapter::GRID_WHY_BLOB, like), |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
            Ok(v)
        })
        .map_err(|e| e.to_string())?;
    if ids.is_empty() {
        return Ok(0);
    }
    summit_ml::beat_this::load()?;
    core.analysis.enqueue(&ids, &["beatgrid".to_string()], -1, true).map_err(|e| e.to_string())
}
// --- end [beatlab]

// --- [fidelity] fidelity.source: a track's source fidelity (codec, bitrate, cutoff, true peak), lazy: measured
// on first ask (decoding the file read-only), stored in analysis_blobs, served from there afterwards.

/// `fidelity.source {id | uid, force?}` → `{"source": SourceFidelity, "cached": bool, "ms": f64}`. The integrated
/// loudness comes from the library's loudness analysis when it has one (`lufs_source: "library"`).
fn fidelity_source(core: &Core, params: &str) -> Result<serde_json::Value, String> {
    use summit_analysis::fidelity::{analyze_file, SourceFidelity, FIDELITY_BLOB, FIDELITY_VERSION};
    let p: serde_json::Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let id = p.get("id").and_then(serde_json::Value::as_i64);
    let uid = p.get("uid").and_then(serde_json::Value::as_str).map(String::from);
    let force = p.get("force").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let cached_only = p.get("cached_only").and_then(serde_json::Value::as_bool).unwrap_or(false);
    if id.is_none() && uid.is_none() {
        return Err("id or uid: missing".into());
    }
    let row = core
        .db
        .read(|c| {
            let mut st = c.prepare_cached(
                "SELECT t.id, f.path, l.integrated_lufs, l.true_peak_db,
                        (SELECT b.data FROM analysis_blobs b WHERE b.track_id = t.id AND b.kind = ?3 AND b.analyzer_version = ?4),
                        (SELECT b.updated_at FROM analysis_blobs b WHERE b.track_id = t.id AND b.kind = ?3 AND b.analyzer_version = ?4)
                 FROM tracks t JOIN files f ON f.id = t.file_id LEFT JOIN loudness l ON l.track_id = t.id
                 WHERE t.id = ?1 OR t.uid = ?2",
            )?;
            let mut rows = st.query((id, uid, FIDELITY_BLOB, FIDELITY_VERSION as i64))?;
            Ok(match rows.next()? {
                Some(r) => Some((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, Option<f64>>(3)?, r.get::<_, Option<Vec<u8>>>(4)?, r.get::<_, Option<i64>>(5)?)),
                None => None,
            })
        })
        .map_err(|e| e.to_string())?;
    let Some((tid, path, lufs, _tp, blob, measured_at)) = row else { return Err("no such track".into()) };
    // Which file was measured: a song file replaced by a better one is measured again.
    let file = std::fs::metadata(&path).ok().map(|m| {
        use std::os::unix::fs::MetadataExt;
        (format!("{}-{}-{}", m.len(), m.mtime(), m.mtime_nsec()), m.mtime() * 1000)
    });
    if !force {
        let v = blob.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let same = match (&file, v.as_ref().and_then(|v| v["file"].as_str())) {
            (Some((now, _)), Some(then)) => now == then,
            // stored before the file was noted: good unless the file changed since
            (Some((_, changed)), None) => measured_at.is_some_and(|t| *changed <= t),
            (None, _) => true, // the file isn't here now: what is known about it
        };
        if let Some(s) = v.filter(|_| same).and_then(|v| serde_json::from_value::<SourceFidelity>(v).ok()) {
            return Ok(serde_json::json!({ "source": s, "cached": true, "ms": 0.0 }));
        }
    }
    if cached_only && !force {
        return Ok(serde_json::json!({ "source": serde_json::Value::Null, "cached": false, "deferred": true, "ms": 0.0 }));
    }
    let t0 = std::time::Instant::now();
    let mut s = analyze_file(std::path::Path::new(&path))?;
    if let Some(l) = lufs {
        s.integrated_lufs = Some(l);
        s.lufs_source = Some("library".into());
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
    v["file"] = serde_json::json!(file.map(|f| f.0));
    let data = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    core.db
        .write(|c| {
            c.execute(
                "INSERT OR REPLACE INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (?1, ?2, 'json', ?3, ?4, ?5)",
                (tid, FIDELITY_BLOB, data, FIDELITY_VERSION as i64, now),
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "source": s, "cached": false, "ms": ms }))
}
// --- end [fidelity]

#[no_mangle]
pub extern "C" fn sc_abi_version() -> u32 {
    SC_ABI_VERSION
}

/// Open (creating and migrating if needed) the database at `db_path`. NULL on failure (`pe_last_error`).
/// [beatlab] The neural coarse beat tracker (Beat This, ONNX in summit_ml) behind summit_analysis's trait.
#[cfg(feature = "ml")]
struct BeatThisCoarse;

#[cfg(feature = "ml")]
impl summit_analysis::sbt::CoarseTracker for BeatThisCoarse {
    fn track(&self, mono: &[f32], sample_rate: u32) -> Result<summit_analysis::sbt::Coarse, String> {
        self.track_until(mono, sample_rate, &|| false)
    }
    fn track_until(&self, mono: &[f32], sample_rate: u32, cancelled: &dyn Fn() -> bool) -> Result<summit_analysis::sbt::Coarse, String> {
        let o = summit_ml::beat_this::track_until(mono, sample_rate, cancelled)?;
        Ok(summit_analysis::sbt::Coarse { beats: o.beats, downbeats: o.downbeats })
    }
}

// --- [accents] A track's prepared stems (vocals / drums / bass FLACs in the stems cache), decoded for the
// accents analyzer. None when the track has no stems: the analysis then works from the mix alone.
#[cfg(feature = "stems")]
fn accent_stems(path: &std::path::Path) -> Option<summit_analysis::core_adapter::AccentStems> {
    // SUMMIT_ACCENTS_STEMS=0 turns this off (timing comparisons)
    if std::env::var("SUMMIT_ACCENTS_STEMS").is_ok_and(|v| v == "0") {
        return None;
    }
    // read the cache directly (no stems service needed: nothing is separated here)
    let dir = perform_stems::Config::default().cache_dir.join(perform_stems::cache_key(path).ok()?);
    let meta: perform_stems::Meta = serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok()?;
    if meta.version != perform_stems::META_VERSION {
        return None;
    }
    // stored samples = stem × scale
    let inv = (1.0 / meta.scale.max(1e-6)) as f32;
    let load = |name: &str| -> Option<summit_analysis::Pcm> {
        let mut p = summit_analysis::decode_file(&dir.join(format!("{name}.flac")), None).ok()?;
        p.samples.iter_mut().for_each(|x| *x *= inv);
        Some(p)
    };
    let q = perform_stems::qos::current(); // [r35] not inherited on macOS
    let (v, (d, b)) = std::thread::scope(|sc| {
        let at = |name: &'static str| {
            perform_stems::qos::set(q);
            load(name)
        };
        let hv = sc.spawn(move || at("vocals"));
        let hd = sc.spawn(move || at("drums"));
        let b = load("bass");
        (hv.join().ok().flatten(), (hd.join().ok().flatten(), b))
    });
    Some(summit_analysis::core_adapter::AccentStems { vocals: v?, drums: d?, bass: b? })
}
// --- end [accents]

#[no_mangle]
pub unsafe extern "C" fn sc_open(db_path: *const c_char) -> *mut SCCore {
    let path = match cstr(db_path, "db_path") {
        Ok(p) => p.to_string(),
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    guard_ptr(|| match Core::open(&path) {
        Ok(core) => {
            // Summit's analyzers (beatgrid + structure, key, loudness, waveform) on the job queue; workers start
            // with the `analysis.start` method.
            // [beatlab] Beat grids by the Summit Beat Tracker when the neural coarse tracker's model is
            // installed (summit_ml::beat_this); otherwise, and per track when it fails, the DSP tracker.
            // Which one is reported by `beatgrid.tracker` (Settings shows it; never a silent fallback).
            #[cfg(feature = "ml")]
            let beat_tracker = if summit_ml::beat_this::available() {
                summit_analysis::core_adapter::register_all_with_coarse(&core.analysis, Default::default(), std::sync::Arc::new(BeatThisCoarse));
                "sbt"
            } else {
                summit_analysis::core_adapter::register_all(&core.analysis, Default::default());
                "dsp"
            };
            #[cfg(not(feature = "ml"))]
            let beat_tracker = {
                summit_analysis::core_adapter::register_all(&core.analysis, Default::default());
                "dsp"
            };
            // --- [accents] accent markers use a track's prepared stems when the stems cache has them.
            #[cfg(feature = "stems")]
            summit_analysis::core_adapter::register_accents(&core.analysis, Default::default(), Some(std::sync::Arc::new(accent_stems)));
            // --- end [accents]
            // --- Native ML agent: the embedding analyzer ("embed": CLAP + EffNet, then map placement).
            #[cfg(feature = "ml")]
            {
                let _ = summit_ml::register(&core.db, &core.analysis);
                // Songs a scan finds get their sound fingerprint queued with the rest.
                let mut on_change = core.scanner.on_change.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(rest) = on_change.take() {
                    let db = core.db.clone();
                    *on_change = Some(Box::new(move || {
                        let _ = summit_ml::queue_missing(&db);
                        rest();
                    }));
                }
            }
            // --- end Native ML agent
            // --- [secml] [fuse] the section choice (`sections_algo`: auto | analysis | model) and the model's provider.
            #[cfg(all(feature = "ml", feature = "stems"))]
            crate::sections_model::register(&core.db.read(|c| summit_core::compat::setting(c, crate::sections_model::SETTING)).unwrap_or(serde_json::Value::Null));
            // --- end [secml]
            // --- [vocals] vocal regions: per track, lazily (vocals.get); from the vocal stem when prepared.
            summit_analysis::vocals_core::register_vocals(&core.analysis, vocal_stem_provider());
            // --- end [vocals]
            Box::into_raw(Box::new(SCCore { core, services: Default::default(), beat_tracker }))
        }
        Err(e) => {
            set_error(e.to_string());
            ptr::null_mut()
        }
    })
}

/// Stop the watcher and analysis workers and close the database. NULL is a no-op.
#[no_mangle]
pub unsafe extern "C" fn sc_close(h: *mut SCCore) {
    if !h.is_null() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(Box::from_raw(h))));
    }
}

/// Call a library method. `params_json` may be NULL (= `{}`). Returns `{"ok": result}` or `{"error": "…"}`;
/// never NULL unless `h` or `method` is. Free with `pe_string_free`.
#[no_mangle]
pub unsafe extern "C" fn sc_call(
    h: *const SCCore,
    method: *const c_char,
    params_json: *const c_char,
) -> *mut c_char {
    if h.is_null() {
        set_error("null core handle");
        return ptr::null_mut();
    }
    let method = match cstr(method, "method") {
        Ok(m) => m,
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    let params = if params_json.is_null() {
        "{}"
    } else {
        cstr(params_json, "params_json").unwrap_or("{}")
    };
    // Wrap the entire dispatch body in `catch_unwind` via `guard_ptr` so no panic can unwind across C ABI.
    guard_ptr(|| {
        let core = &(*h).core;
        if method.starts_with("phone.") || method.starts_with("sync.") {
            let hh = &*h;
            let s = hh.services.get_or_init(|| {
                let s = summit_server::Server::new(hh.core.db.clone(), summit_server::Config::new(&hh.core.data_dir));
                #[cfg(feature = "ml")]
                s.set_text_encoder(Some(std::sync::Arc::new(MlText)));
                s
            });
            let p: serde_json::Value = serde_json::from_str(params).unwrap_or_else(|_| serde_json::json!({}));
            let r = match s.call(method, &p) {
                Ok(v) => serde_json::json!({ "ok": v }),
                Err(e) => serde_json::json!({ "error": format!("{}: {}", e.status, e.detail) }),
            };
            return into_c_string(r.to_string());
        }
        sc_call_inner(h, core, method, params)
    })
}

unsafe fn sc_call_inner(
    h: *const SCCore,
    core: &summit_core::Core,
    method: &str,
    params: &str,
) -> *mut c_char {
    // --- [sources] "sources.*" goes to perform/sources (SoundCloud / Bandcamp / Beatport).
    if summit_sources::api::handles(method) {
        return into_c_string(crate::sources::call(&core.data_dir, method, params));
    }
    // --- end [sources]
    // --- Export agent: "export.*" goes to perform/export (rekordbox XML, CDJ/XDJ USB).
    if summit_export::api::handles(method) {
        return into_c_string(summit_export::api::call_json(&core.db, method, params));
    }
    // --- end Export agent
    // --- Native ML agent: "ml.*" goes to perform/ml; queueing missing analysis also queues missing embeddings.
    #[cfg(feature = "ml")]
    {
        if summit_ml::api::handles(method) {
            return into_c_string(summit_ml::api::call_json(&core.db, Some(&core.analysis), method, params));
        }
        if method == "analysis.queue_missing" {
            let _ = summit_ml::queue_missing(&core.db);
        }
        // [beatlab] ... and, when the Summit Beat Tracker is registered, the grids an older analyzer made (the
        // basic tracker's): `analysis.queue_missing` alone only queues tracks with no result at all.
        if method == "analysis.queue_missing" && (*h).beat_tracker == "sbt" && wants_kind(params, "beatgrid") {
            let _ = requeue_older_grids(core);
            let _ = requeue_unloaded_grids(core);
        }
    }
    // --- end Native ML agent
    // --- [beatlab] beatgrid.tracker (which tracker makes the grids) / beatgrid.why (a track's grid, explained).
    if method == "beatgrid.tracker" || method == "beatgrid.why" {
        let registered = (*h).beat_tracker;
        return guard_ptr(|| {
            let r = if method == "beatgrid.tracker" { Ok(beat_tracker_status(registered)) } else { beatgrid_why(core, params) };
            into_c_string(match r {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    // --- end [beatlab]
    if method == "analysis.queue_missing" && wants_kind(params, "structure") {
        let _ = repair_cue_bars(core);
    }
    // --- [secml] sections.model (which segmenter, model status) / sections.set_algo / sections.why
    #[cfg(all(feature = "ml", feature = "stems"))]
    if method == "analysis.queue_missing" && wants_kind(params, "structure") {
        // [fuse] … and the sections made under another section choice / an older version (no separation)
        let _ = crate::sections_model::requeue_other(core);
    }
    #[cfg(all(feature = "ml", feature = "stems"))]
    if method == "sections.model" || method == "sections.set_algo" || method == "sections.why" || method == "sections.ensure" {
        return guard_ptr(|| {
            let r = match method {
                "sections.model" => Ok(crate::sections_model::status(Some(core))),
                "sections.set_algo" => crate::sections_model::set_algo(core, params),
                "sections.ensure" => crate::sections_model::ensure(core, params),
                _ => crate::sections_model::why(core, params),
            };
            into_c_string(match r {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    if method == "analysis.pause" {
        let on = serde_json::from_str::<serde_json::Value>(params)
            .ok()
            .and_then(|v| v.get("on").and_then(serde_json::Value::as_bool))
            .unwrap_or(true);
        if on {
            #[cfg(all(feature = "ml", feature = "stems"))]
            crate::sections_model::cancel_active();
        }
    }
    if method == "db.trim_memory" {
        #[cfg(feature = "ml")]
        summit_ml::models::unload_all();
        #[cfg(all(feature = "ml", feature = "stems"))]
        crate::sections_model::unload_if_idle();
        #[cfg(feature = "stems")]
        perform_stems::Service::global().unload_if_idle();
    }
    // --- end [secml]
    // --- [fidelity] fidelity.source (lazy source analysis, stored per track)
    if method == "fidelity.source" {
        return guard_ptr(|| {
            into_c_string(match fidelity_source(core, params) {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    // --- end [fidelity]
    // --- [accents] accents.get (lazy: analyses the track if it has none yet) / accents.kinds (perform/ACCENTS.md).
    if method == "accents.get" || method == "accents.kinds" {
        return guard_ptr(|| {
            let r = if method == "accents.kinds" {
                Ok(summit_analysis::core_adapter::accents_kinds())
            } else {
                serde_json::from_str::<serde_json::Value>(params)
                    .map_err(|e| format!("params: {e}"))
                    .and_then(|p| summit_analysis::core_adapter::accents_get(&core.db, &core.analysis, &p))
            };
            into_c_string(match r {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    // --- end [accents]
    // --- [breakdown] breakdown.get (lazy, stored per track; perform/BREAKDOWN.md)
    if method == "breakdown.get" {
        return guard_ptr(|| {
            let r = serde_json::from_str::<serde_json::Value>(params)
                .map_err(|e| format!("params: {e}"))
                .and_then(|p| summit_analysis::core_adapter::breakdown_get(&core.db, &core.analysis, &p));
            into_c_string(match r {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    // --- end [breakdown]
    // --- Grid editor agent: grid.edit / grid.tap / cues.plan_info (pure grid math in summit_analysis).
    if summit_analysis::core_adapter::handles(method) {
        return guard_ptr(|| into_c_string(summit_analysis::core_adapter::call_json(method, params)));
    }
    // --- end Grid editor agent
    // --- [vocals] vocals.get (lazy; upgrades mix spans to the stem once stems are prepared) / vocals.collisions.
    if summit_analysis::vocals_core::handles(method) {
        return guard_ptr(|| {
            let r = serde_json::from_str::<serde_json::Value>(params).map_err(|e| format!("params: {e}")).and_then(|p| {
                if method == "vocals.get" {
                    summit_analysis::vocals_core::vocals_get(&core.db, &core.analysis, vocal_stem_provider().as_ref(), &p)
                } else {
                    summit_analysis::vocals_core::vocals_collisions(&core.db, &p)
                }
            });
            into_c_string(match r {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            })
        });
    }
    // --- end [vocals]
    guard_ptr(|| into_c_string(summit_core::api::call_json(core, method, params)))
}

/// Cover art bytes (JPEG/PNG as embedded in the file) for an artwork id. NULL if none (len 0).
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_artwork(
    h: *const SCCore,
    artwork_id: i64,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        return ptr::null_mut();
    }
    let core = &(*h).core;
    guard_ptr(
        || match summit_core::scan::artwork_bytes(&core.db, artwork_id) {
            Ok(Some((bytes, _mime))) => into_bytes(bytes, out_len),
            Ok(None) => ptr::null_mut(),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        },
    )
}

/// A stored waveform: `resolution` = "overview" | "detail" | "hires". Writes bins per second to
/// `out_bins_per_second`; bytes in the stored format (rgb3band_u8: 3 bytes per bin). NULL if none.
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_waveform(
    h: *const SCCore,
    track_id: i64,
    resolution: *const c_char,
    out_bins_per_second: *mut f64,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        return ptr::null_mut();
    }
    let Ok(res) = cstr(resolution, "resolution") else {
        return ptr::null_mut();
    };
    let core = &(*h).core;
    guard_ptr(|| {
        match core
            .db
            .read(|c| summit_core::library::waveform(c, track_id, res))
        {
            Ok(Some((_fmt, bps, data))) => {
                if !out_bins_per_second.is_null() {
                    *out_bins_per_second = bps;
                }
                into_bytes(data, out_len)
            }
            Ok(None) => ptr::null_mut(),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        }
    })
}

/// The library listing (same query as the `tracks.list` method, `query_json` NULL = all) in the compact binary
/// row format of `summit_core::library::encode_rows` ("SCT1"). NULL on error (`pe_last_error`).
/// Free with `pe_bytes_free(p, len)`.
#[no_mangle]
pub unsafe extern "C" fn sc_tracks(
    h: *const SCCore,
    query_json: *const c_char,
    out_len: *mut usize,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if h.is_null() {
        set_error("null core handle");
        return ptr::null_mut();
    }
    let q: summit_core::library::ListQuery = if query_json.is_null() {
        Default::default()
    } else {
        match cstr(query_json, "query_json").map(|s| serde_json::from_str(s)) {
            Ok(Ok(q)) => q,
            Ok(Err(e)) => {
                set_error(format!("query_json: {e}"));
                return ptr::null_mut();
            }
            Err(e) => {
                set_error(e);
                return ptr::null_mut();
            }
        }
    };
    let core = &(*h).core;
    guard_ptr(
        || match core.db.read(|c| summit_core::library::list_tracks(c, &q)) {
            Ok(rows) => into_bytes(summit_core::library::encode_rows(&rows), out_len),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        },
    )
}

// --- Native ML agent: CLAP text tower for perform/server's vibe search.
#[cfg(feature = "ml")]
struct MlText;
#[cfg(feature = "ml")]
impl summit_server::vectors::TextEncoder for MlText {
    fn embed(&self, text: &str) -> Option<Vec<f32>> {
        summit_ml::text::embed(&[text]).ok().and_then(|mut v| v.pop())
    }
}
// --- end Native ML agent

// --- [vocals] A track's prepared vocal stem in the stems cache (read only; nothing is separated here).
#[cfg(feature = "stems")]
fn vocal_stem(path: &std::path::Path) -> Option<summit_analysis::vocals_core::VocalStem> {
    let dir = perform_stems::Config::default().cache_dir.join(perform_stems::cache_key(path).ok()?);
    let meta: perform_stems::Meta = serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok()?;
    let flac = dir.join("vocals.flac");
    if meta.version != perform_stems::META_VERSION || !flac.is_file() {
        return None;
    }
    Some(summit_analysis::vocals_core::VocalStem { path: flac, scale: meta.scale as f32, rel_mix_db: meta.levels_db.get("vocals").map(|&v| v as f32) })
}

fn vocal_stem_provider() -> Option<summit_analysis::vocals_core::VocalStemProvider> {
    #[cfg(feature = "stems")]
    return Some(std::sync::Arc::new(vocal_stem));
    #[cfg(not(feature = "stems"))]
    None
}
// --- end [vocals]
