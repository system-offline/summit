//! [secml] [fuse] The section model for the analysis queue and the lighting analysis: `summit_ml::allin1` on a
//! track's four stems, behind `summit_analysis::sections_ml`'s provider. See perform/ml/SECTIONS_MODELS.md and
//! perform/SECTIONS_EVAL.md ("auto").
//!
//! Stems: the track's prepared stems when the stems cache has them (vocals / drums / bass FLACs; "other" is
//! the mix minus those, as on the deck). Only a caller that may separate (`sections_ml::Stems::Separate`: a
//! track loaded on a deck, a show being made) gets a separation in memory on this module's own thread (the
//! same htdemucs as Perform's stems; nothing is written to the stems cache). The library queue never
//! separates: a track without prepared stems keeps the fused analysis until it is loaded.
//!
//! `sections.model {}` → status for Settings; `sections.set_algo {algo}` stores the `sections_algo` setting
//! ("auto" | "analysis" | "model") and applies it; `sections.ensure {id | uid}` asks for a track's model pass
//! (deck load): queued here, run one at a time, held while the analysis queue is paused (a deck plays);
//! `sections.why {id | uid}` → the track's fusion report.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::AtomicI32;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use summit_analysis::sections::segment::{self, Algo};
use summit_analysis::sections_ml::{self, ModelFrames, Stems, Unavailable};
use summit_analysis::PcmView;
use summit_ml::allin1;

pub const SETTING: &str = "sections_algo";

enum SepCmd {
    Separate(Vec<f32>, Arc<AtomicI32>, mpsc::Sender<Result<Vec<f32>, String>>),
    Unload,
}

static SEP_TX: Mutex<Option<mpsc::Sender<SepCmd>>> = Mutex::new(None);
static ACTIVE_CANCELS: OnceLock<Mutex<Vec<Arc<AtomicI32>>>> = OnceLock::new();

fn active_cancels() -> &'static Mutex<Vec<Arc<AtomicI32>>> {
    ACTIVE_CANCELS.get_or_init(|| Mutex::new(Vec::new()))
}

struct CancelGuard(Arc<AtomicI32>);
impl CancelGuard {
    fn register() -> Self {
        let flag = Arc::new(AtomicI32::new(0));
        active_cancels().lock().unwrap_or_else(|e| e.into_inner()).push(flag.clone());
        Self(flag)
    }
}
impl Drop for CancelGuard {
    fn drop(&mut self) {
        active_cancels()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|f| !Arc::ptr_eq(f, &self.0));
    }
}

/// Drop the cached HTDemucs model only when idle without cancelling an active separation (ADR-0014).
pub fn unload_if_idle() {
    if let Ok(g) = SEP_TX.lock() {
        if let Some(tx) = g.as_ref() {
            let _ = tx.send(SepCmd::Unload);
        }
    }
    if let Ok(mut r) = recent().lock() {
        r.clear();
    }
}

/// Cancel any in-flight sections separation without dropping an idle model (ADR-0014).
pub fn cancel_active() {
    for f in active_cancels().lock().unwrap_or_else(|e| e.into_inner()).iter() {
        f.store(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Signal every active in-flight sections separation to cancel and release the idle HTDemucs model (ADR-0014).
pub fn unload_model() {
    cancel_active();
    unload_if_idle();
}

/// The separation thread: it owns the htdemucs model (MLX streams belong to the thread that made them).
fn separator() -> mpsc::Sender<SepCmd> {
    let mut g = SEP_TX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = g.as_ref() {
        return tx.clone();
    }
    let (tx, rx) = mpsc::channel::<SepCmd>();
    std::thread::Builder::new()
        .name("summit-sections-stems".into())
        .spawn(move || {
            perform_stems::qos::set(perform_stems::qos::UTILITY); // [r35] below the UI, like batch stems
            perform_stems::qos::set_thread_io_throttle();
            let mut model: Option<perform_stems::native::Model> = None;
            for cmd in rx {
                match cmd {
                    SepCmd::Unload => {
                        model = None;
                    }
                    SepCmd::Separate(pcm, cancel, reply) => {
                        let r = (|| {
                            if cancel.load(std::sync::atomic::Ordering::SeqCst) != 0 {
                                return Err("cancelled".into());
                            }
                            if model.is_none() {
                                let w = perform_stems::Config::default().models_dir.join("htdemucs.safetensors");
                                if !w.is_file() {
                                    return Err(format!("the stems model is not downloaded yet ({}): prepare stems for one track in Perform first", w.display()));
                                }
                                model = Some(perform_stems::native::Model::load(&w)?);
                            }
                            model.as_mut().unwrap().separate(&pcm, |_| {}, &cancel)
                        })();
                        let _ = reply.send(r);
                    }
                }
            }
        })
        .expect("thread");
    *g = Some(tx.clone());
    tx
}

/// Interleaved stereo at 44.1 kHz from the analysis' audio.
fn stereo_441(p: PcmView<'_>) -> Result<Vec<f32>, String> {
    let ch = p.channels.max(1) as usize;
    let stereo: Vec<f32> = match ch {
        2 => p.samples.to_vec(),
        1 => p.samples.iter().flat_map(|&x| [x, x]).collect(),
        _ => p.samples.chunks_exact(ch).flat_map(|f| [f[0], f[1]]).collect(),
    };
    perform_engine::track::resample_stereo_parallel(&stereo, p.sample_rate, perform_stems::MODEL_RATE)
}

fn mono_of(interleaved: &[f32]) -> Vec<f32> {
    interleaved.chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect()
}

/// Bass, drums, other, vocals (mono, 44.1 kHz) from the stems cache, when the track has prepared stems that
/// line up with `mix` (interleaved stereo, 44.1 kHz).
pub fn cached(path: &Path, mix: &[f32]) -> Option<[Vec<f32>; 4]> {
    let dir = perform_stems::Config::default().cache_dir.join(perform_stems::cache_key(path).ok()?);
    let meta: perform_stems::Meta = serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok()?;
    if meta.version != perform_stems::META_VERSION {
        return None;
    }
    let inv = (1.0 / meta.scale.max(1e-6)) as f32;
    let load = |name: &str| -> Option<Vec<f32>> {
        let p = summit_analysis::decode_file(&dir.join(format!("{name}.flac")), None).ok()?;
        if p.sample_rate != perform_stems::MODEL_RATE || p.channels != 2 {
            return None;
        }
        Some(p.samples.iter().map(|x| x * inv).collect())
    };
    let (v, d, b) = (load("vocals")?, load("drums")?, load("bass")?);
    let n = mix.len().min(v.len()).min(d.len()).min(b.len());
    // the stems must be this decode's (sample for sample), or "other" would be the mix itself
    if mix.len().abs_diff(v.len()) > 2 * 2048 {
        return None;
    }
    let other: Vec<f32> = (0..n).map(|i| mix[i] - v[i] - d[i] - b[i]).collect();
    Some([mono_of(&b[..n]), mono_of(&d[..n]), mono_of(&other), mono_of(&v[..n])])
}

/// What went wrong last (a GPU failure, a time-out), for Settings: (when, track file name, message).
fn last_error() -> &'static Mutex<Option<(Instant, String, String)>> {
    static E: OnceLock<Mutex<Option<(Instant, String, String)>>> = OnceLock::new();
    E.get_or_init(|| Mutex::new(None))
}

fn weights() -> std::path::PathBuf {
    perform_stems::Config::default().models_dir.join("htdemucs.safetensors")
}

/// How long a separation may take before the track falls back to the analysis (a stuck GPU job).
const SEPARATE_TIMEOUT: Duration = Duration::from_secs(180);

/// The model's frames for a track (the provider `summit_analysis::sections_ml` calls).
pub fn frames(path: &Path, pcm: PcmView<'_>, allow: Stems) -> Result<ModelFrames, Unavailable> {
    let fail = |why: String, later: bool| Unavailable { why, later };
    if !allin1::available() {
        return Err(fail(format!("the section model is not installed ({})", allin1::model_path().display()), false));
    }
    // the last few tracks' frames stay in memory: a deck load and the show made right after run the model once
    let key = (path.to_path_buf(), pcm.samples.len());
    if let Some(m) = recent().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|x| x.0 == key).map(|x| x.1.clone()) {
        return Ok(m);
    }
    // [songform2] a track the model has listened to once keeps its frames on disk: every later show, deck load
    // and library analysis reads them back (no stems, no GPU)
    if let Some(m) = kept(path) {
        remember(key, &m);
        return Ok(m);
    }
    let t = Instant::now();
    let mix = stereo_441(pcm).map_err(|e| fail(e, false))?;
    let (stems, source) = match cached(path, &mix) {
        Some(s) => (s, "prepared stems"),
        None if allow == Stems::Cached => {
            return Err(fail("no prepared stems yet: the model listens when the track is loaded on a deck or a show is made for it".into(), true));
        }
        None => {
            if !weights().is_file() {
                return Err(fail("the stem separator's model is not downloaded yet (prepare stems for one track in Perform)".into(), true));
            }
            let n = mix.len() / 2;
            sections_ml::stage("stems");
            let (tx, rx) = mpsc::channel();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let gpu = |e: String| {
                // any separation failure (Metal time-out under contention, out of memory): the analysis' sections
                // stay, the reason is kept for the "why" and for Settings, and the next load tries again
                *last_error().lock().unwrap_or_else(|x| x.into_inner()) = Some((Instant::now(), name.clone(), e.clone()));
                fail(format!("stem separation failed ({e}); the analysis' sections are used"), true)
            };
            let cancel_guard = CancelGuard::register();
            separator().send(SepCmd::Separate(mix, cancel_guard.0.clone(), tx)).map_err(|_| gpu("the separation thread stopped".into()))?;
            let out = match rx.recv_timeout(SEPARATE_TIMEOUT) {
                Ok(Ok(o)) => o,
                Ok(Err(e)) if e == "cancelled" => {
                    return Err(fail("stem separation cancelled; the analysis' sections are used".into(), true));
                }
                Ok(Err(e)) => return Err(gpu(e)),
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(gpu(format!("no answer from the GPU in {} s", SEPARATE_TIMEOUT.as_secs()))),
                Err(_) => return Err(gpu("the separation thread stopped".into())),
            };
            if out.len() < 8 * n {
                return Err(gpu("the separator returned too little audio".into()));
            }
            // htdemucs' sources are drums, bass, other, vocals (planar stereo); the model wants bass first
            let m = |k: usize| -> Vec<f32> { (0..n).map(|i| 0.5 * (out[k * 2 * n + i] + out[k * 2 * n + n + i])).collect() };
            ([m(1), m(0), m(2), m(3)], "separated for this analysis")
        }
    };
    let stems_ms = t.elapsed().as_secs_f64() * 1000.0;
    sections_ml::stage("model");
    let (spec, n) = allin1::stem_spectrograms([&stems[0], &stems[1], &stems[2], &stems[3]]);
    let stems_db = allin1::stem_levels_db(&spec, n);
    let a = allin1::run_spec(&spec, n).map_err(|e| fail(format!("the section model failed ({e}); the analysis' sections are used"), false))?;
    let m = ModelFrames {
        fps: allin1::FPS,
        boundary: a.section,
        function: a.function,
        stems_db,
        model: format!("All-In-One ({} fold{})", a.folds, if a.folds == 1 { "" } else { "s" }),
        stems_source: source.into(),
        stems_ms,
        model_ms: a.model_ms,
    };
    // the frames as they are kept (rounded to the kept precision): the first show and every later one read
    // from disk get the same sections
    let bytes = m.to_bytes();
    let m = ModelFrames::from_bytes(&bytes).map(|k| ModelFrames { model: m.model.clone(), stems_source: m.stems_source.clone(), stems_ms: m.stems_ms, model_ms: m.model_ms, ..k }).unwrap_or(m);
    keep(path, &bytes);
    remember(key, &m);
    Ok(m)
}

fn remember(key: (std::path::PathBuf, usize), m: &ModelFrames) {
    let mut r = recent().lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|x| x.0 != key);
    r.push_back((key, m.clone()));
    while r.len() > RECENT {
        r.pop_front();
    }
}

// ------------------------------------------------------------------ [songform2] the model's frames, kept on disk

/// Where the model's frames are kept: `$SUMMIT_SECTIONS_CACHE`, else `~/summit/data/cache/sections` (derived
/// data, next to the stems cache; about 0.1 MB a track, deflated).
pub fn frames_dir() -> std::path::PathBuf {
    std::env::var_os("SUMMIT_SECTIONS_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default().join("summit/data/cache/sections"))
}

/// The kept file of a track: keyed like its stems (path, size, modification time: a changed file is listened
/// to again), and by the model's fold count (other model files give other frames).
fn kept_file(path: &Path) -> Option<std::path::PathBuf> {
    Some(frames_dir().join(format!("{}-f{}.mf.z", perform_stems::cache_key(path).ok()?, allin1::folds().len())))
}

/// Whether the model has listened to this file before (its frames are on disk).
pub fn is_kept(path: &Path) -> bool {
    kept_file(path).is_some_and(|f| f.is_file())
}

/// The frames kept for a track, when the model has listened to it before.
pub fn kept(path: &Path) -> Option<ModelFrames> {
    use std::io::Read;
    let z = std::fs::read(kept_file(path)?).ok()?;
    let mut b = Vec::new();
    flate2::read::DeflateDecoder::new(&z[..]).read_to_end(&mut b).ok()?;
    let m = ModelFrames::from_bytes(&b)?;
    Some(ModelFrames { model: format!("All-In-One ({} folds)", allin1::folds().len()), stems_source: "kept from an earlier listen".into(), ..m })
}

/// Keep a track's frames (`ModelFrames::to_bytes`). Best effort: a full disk only costs the next listen.
fn keep(path: &Path, bytes: &[u8]) {
    use std::io::Write;
    let Some(f) = kept_file(path) else { return };
    let Some(dir) = f.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    if z.write_all(bytes).is_err() {
        return;
    }
    let Ok(z) = z.finish() else { return };
    let tmp = f.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, z).is_ok() && std::fs::rename(&tmp, &f).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// How many tracks' frames are kept (about 0.6 MB each).
const RECENT: usize = 6;

type Recent = VecDeque<((std::path::PathBuf, usize), ModelFrames)>;

fn recent() -> &'static Mutex<Recent> {
    static R: OnceLock<Mutex<Recent>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// Called once at `sc_open`: hand the provider to the analysis crate and apply the stored setting
/// (absent = "auto").
pub fn register(setting: &serde_json::Value) {
    sections_ml::set_provider(Some(Arc::new(frames)));
    // an explicit SUMMIT_SECTIONS_ALGO wins over the setting (development)
    if std::env::var_os("SUMMIT_SECTIONS_ALGO").is_none() {
        segment::set_algo(setting.as_str().and_then(Algo::parse).unwrap_or_default());
    }
}

// ------------------------------------------------------------------ the lazy model pass (deck load)

struct Lazy {
    queue: VecDeque<i64>,
    running: Option<i64>,
    worker: bool,
    done: usize,
}

fn lazy() -> &'static Mutex<Lazy> {
    static L: OnceLock<Mutex<Lazy>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Lazy { queue: VecDeque::new(), running: None, worker: false, done: 0 }))
}

/// Whether the track's stored sections already had the model (`sections_why`), and the stored note.
fn stored(core: &summit_core::Core, id: i64) -> Option<serde_json::Value> {
    core.db
        .read(|c| Ok(c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2", (id, sections_ml::WHY_BLOB), |r| r.get::<_, Vec<u8>>(0)).ok()))
        .ok()
        .flatten()
        .and_then(|d| serde_json::from_slice(&d).ok())
}

/// `sections.ensure {id | uid}` → `{"state": "done" | "queued" | "held" | "off" | "unavailable", "note"?}`: ask
/// for the model pass of one track (the app calls it when a track is loaded on a deck). Returns at once; the
/// pass runs on this module's worker, one track at a time, and waits while the analysis queue is paused (a
/// deck is playing, Live mode). Never library-wide: only tracks asked for by id.
pub fn ensure(core: &summit_core::Core, params: &str) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let id = match (p.get("id").and_then(serde_json::Value::as_i64), p.get("uid").and_then(serde_json::Value::as_str)) {
        (Some(id), _) => id,
        (None, Some(uid)) => core.db.read(|c| Ok(c.query_row("SELECT id FROM tracks WHERE uid = ?", [uid], |r| r.get::<_, i64>(0)).ok())).map_err(|e| e.to_string())?.ok_or("no such track")?,
        _ => return Err("id or uid: missing".into()),
    };
    if !segment::algo().wants_model() {
        return Ok(serde_json::json!({"state": "off"}));
    }
    if !allin1::available() {
        return Ok(serde_json::json!({"state": "unavailable", "note": "the section model is not installed"}));
    }
    let why = stored(core, id);
    if why.as_ref().is_some_and(|w| w["model_used"] == true) {
        return Ok(serde_json::json!({"state": "done"}));
    }
    if core.analysis.paused() {
        return Ok(serde_json::json!({"state": "held"}));
    }
    let mut l = lazy().lock().unwrap_or_else(|e| e.into_inner());
    if l.running != Some(id) && !l.queue.contains(&id) {
        l.queue.push_back(id);
    }
    if !l.worker {
        l.worker = true;
        let (db_queue, db) = (core.analysis.clone(), core.db.clone());
        std::thread::Builder::new()
            .name("summit-sections-lazy".into())
            .spawn(move || {
                perform_stems::qos::set(perform_stems::qos::UTILITY); // [r35] new threads start just under the UI
                let _ = db;
                loop {
                    // held while a deck plays (PerformBackgroundHold pauses the queue) or in Live mode
                    while db_queue.paused() {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    let next = {
                        let mut l = lazy().lock().unwrap_or_else(|e| e.into_inner());
                        l.running = l.queue.pop_front();
                        if l.running.is_none() {
                            l.worker = false;
                        }
                        l.running
                    };
                    let Some(id) = next else { break };
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        // (a queue worker can take the job first, with the queue's prepared-stems-only policy:
                        // run_now then did nothing here, so once more)
                        for _ in 0..2 {
                            if matches!(sections_ml::with_stems(Stems::Separate, || db_queue.run_now(id, &["structure".to_string()])), Ok(true) | Err(_)) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(300));
                        }
                    }));
                    let mut l = lazy().lock().unwrap_or_else(|e| e.into_inner());
                    l.running = None;
                    l.done += 1;
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(serde_json::json!({"state": if core.analysis.paused() { "held" } else { "queued" }, "waiting": l.queue.len()}))
}

/// Queue (lowest priority, as `analysis.queue_missing` does) the tracks whose sections were made under another
/// section choice or an older version. The re-analysis is the fused analysis (plus the model where stems are
/// already prepared): it never separates, and the queue holds it while a deck plays.
pub fn requeue_other(core: &summit_core::Core) -> Result<usize, String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let version = (summit_analysis::cues::CUES_VERSION + segment::algo().version_offset()) as i64;
    let n = core
        .db
        .write(|c| {
            Ok(c.execute(
                "UPDATE analysis_state SET status = 'queued', priority = -1, queued_at = ?1, error = NULL
                 WHERE kind = 'structure' AND status = 'done' AND version <> ?2
                   AND track_id IN (SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0)",
                (now, version),
            )?)
        })
        .map_err(|e| e.to_string())?;
    if n > 0 {
        core.analysis.notify();
    }
    Ok(n)
}

/// `sections.model {}` → `{"algo": "auto" | "analysis" | "model", "model_present", "model_path", "folds",
/// "stems_ready", "uses_model", "waiting", "running", "held", "upgraded", "last_error"?}`. `uses_model`: the
/// choice wants the model and its files are there (it then runs wherever a track's stems are at hand).
pub fn status(core: Option<&summit_core::Core>) -> serde_json::Value {
    let algo = segment::algo();
    let present = allin1::available();
    let l = lazy().lock().unwrap_or_else(|e| e.into_inner());
    let err = last_error().lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|e| e.0.elapsed() < Duration::from_secs(600)).map(|e| format!("{}: {}", e.1, e.2));
    // how many tracks' sections the model has decided / are waiting for a deck load
    let counts = core.and_then(|c| {
        c.db.read(|c| {
            let q = |w: &str| c.query_row(&format!("SELECT COUNT(*) FROM analysis_blobs WHERE kind = ?1 AND CAST(data AS TEXT) LIKE '%\"model_used\":{w}%'"), [sections_ml::WHY_BLOB], |r| r.get::<_, i64>(0)).unwrap_or(0);
            Ok((q("true"), q("false")))
        })
        .ok()
    });
    serde_json::json!({
        "algo": algo.as_str(),
        "uses_model": algo.wants_model() && present,
        "model_present": present,
        "model_path": allin1::model_path().parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        "folds": allin1::folds().len(),
        "stems_ready": weights().is_file(),
        "waiting": l.queue.len(),
        "running": l.running.is_some(),
        "held": core.is_some_and(|c| c.analysis.paused()) && (!l.queue.is_empty() || l.running.is_some()),
        "upgraded": l.done,
        "with_model": counts.map(|c| c.0),
        "without_model": counts.map(|c| c.1),
        "last_error": err,
    })
}

/// `sections.why {id | uid}` → `{"why": the track's `sections_why` blob or null, "analyzer_version", "updated_at"}`.
pub fn why(core: &summit_core::Core, params: &str) -> Result<serde_json::Value, String> {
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
            let mut rows = st.query((sections_ml::WHY_BLOB, id, uid))?;
            Ok(match rows.next()? {
                Some(r) => {
                    let data: Vec<u8> = r.get(0)?;
                    serde_json::json!({"why": serde_json::from_slice::<serde_json::Value>(&data).unwrap_or(serde_json::Value::Null), "analyzer_version": r.get::<_, i64>(1)?, "updated_at": r.get::<_, i64>(2)?})
                }
                None => serde_json::json!({"why": null}),
            })
        })
        .map_err(|e| e.to_string())
}

/// `sections.set_algo {algo: "auto" | "analysis" | "model"}`: store the setting, apply it now, and queue the
/// tracks made under another choice for re-analysis (lowest priority, no separation). Returns the status.
pub fn set_algo(core: &summit_core::Core, params: &str) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let name = p.get("algo").and_then(serde_json::Value::as_str).ok_or("algo: missing")?;
    let algo = Algo::parse(name).filter(|a| a.fused()).ok_or_else(|| format!("algo: {name:?} (auto | analysis | model)"))?;
    core.db.write(|c| summit_core::compat::set_setting(c, SETTING, &serde_json::json!(algo.as_str()))).map_err(|e| e.to_string())?;
    segment::set_algo(algo);
    let requeued = requeue_other(core)?;
    let mut st = status(Some(core));
    st["requeued"] = serde_json::json!(requeued);
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [songform2] A track the model has listened to keeps its frames on disk; they come back the same, and a
    /// changed file (another size or modification time) is listened to again.
    #[test]
    fn frames_are_kept_per_file() {
        let dir = std::env::temp_dir().join(format!("summit-sections-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("SUMMIT_SECTIONS_CACHE", dir.join("cache"));
        let audio = dir.join("track.wav");
        std::fs::write(&audio, b"not really audio").unwrap();
        assert!(!is_kept(&audio) && kept(&audio).is_none());
        let n = 500;
        let m = ModelFrames {
            fps: 100.0,
            boundary: (0..n).map(|i| (i % 97) as f32 / 97.0).collect(),
            function: (0..n * 10).map(|i| (i % 11) as f32 / 11.0).collect(),
            stems_db: (0..n * 4).map(|i| -(i % 60) as f32).collect(),
            ..Default::default()
        };
        let bytes = m.to_bytes();
        keep(&audio, &bytes);
        assert!(is_kept(&audio));
        let k = kept(&audio).expect("kept frames");
        assert_eq!(k.to_bytes(), bytes);
        assert_eq!(k.stems_source, "kept from an earlier listen");
        // deflated on disk, and nothing left half-written
        let files: Vec<_> = std::fs::read_dir(dir.join("cache")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].to_string_lossy().ends_with(".mf.z") && std::fs::metadata(&files[0]).unwrap().len() < bytes.len() as u64);
        // the file changes: its frames are not the old ones
        std::fs::write(&audio, b"another file under the same name").unwrap();
        assert!(!is_kept(&audio) && kept(&audio).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
