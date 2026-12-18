//! perform_stems: separate tracks into stems, cache them, and put them on decks. See perform/STEMS.md.
//!
//! - **Separation** runs in process: HTDemucs on MLX / Metal, a C++ port of demucs-mlx
//!   (`native/htdemucs.cpp`, loaded with dlopen on first use, see `native.rs`). The model is
//!   loaded once and kept. This crate decodes the track with the engine's own decoder (so stems
//!   line up sample-for-sample with what the deck plays), resamples to 44.1 kHz (the model's rate),
//!   separates, and writes the FLACs and meta.json itself. No Python is involved.
//! - **Dev fallback only:** `SUMMIT_STEMS_BACKEND=python` runs the old demucs-mlx worker
//!   (`worker/worker.py`, its own uv venv) instead. Never used unless that variable is set.
//! - **Cache:** `~/summit/data/cache/stems/<key>/{vocals,drums,bass}.flac + meta.json`, `key` from the
//!   file's path, size and mtime. Derived data only: music files are opened read-only.
//! - **Jobs:** one queue (on-demand jobs go to the front, batches to the back), one job at a time
//!   (the GPU is the bottleneck), progress and timings for the app's "why" view.
//! - **Decks:** `want_on_deck` attaches a track's stems to a deck as soon as both the deck's load and
//!   the stems are ready (preparing them first if asked).

pub mod native;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use perform_engine::stems::StemSet;
use perform_engine::track::{decode_file, resample_stereo_parallel};
use perform_engine::Engine;
use serde::{Deserialize, Serialize};

/// The model's sample rate; stems are cached at it.
pub const MODEL_RATE: u32 = 44100;
pub const STORED: [&str; 3] = ["vocals", "drums", "bass"];
pub const META_VERSION: u32 = 1;
pub const DEFAULT_MODEL: &str = "htdemucs";

/// The published demucs-mlx conversion of Meta's htdemucs checkpoint (MLX safetensors, MIT),
/// downloaded once into `models_dir` if missing. Size and SHA-256 as pinned by demucs-mlx 1.6.1.
const WEIGHTS_URL: &str = "https://huggingface.co/ssmall256/demucs-mlx/resolve/main";
const WEIGHTS: [(&str, u64, &str); 2] = [
    ("htdemucs.safetensors", 168005865, "339d267a7a6983a11eedbdc00413c602a65e9b9103f695fb5c2b2a481cd9d297"),
    ("htdemucs_config.json", 4215, "23657b19db14771aecf366ceedbf846c1386836c10043c97f4569acf05526b78"),
];
// ------------------------------------------------------------------ paths

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

#[derive(Clone, Debug)]
pub struct Config {
    pub cache_dir: PathBuf,
    /// Only for the opt-in Python dev fallback (`backend = "python"`).
    pub worker_dir: PathBuf,
    pub models_dir: PathBuf,
    pub model: String,
    /// "native" (default: in process, MLX) or "python" (dev fallback, `SUMMIT_STEMS_BACKEND=python`).
    pub backend: String,
}

impl Default for Config {
    fn default() -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        Config {
            cache_dir: env("SUMMIT_STEMS_CACHE").unwrap_or_else(|| home().join("summit/data/cache/stems")),
            worker_dir: env("SUMMIT_STEMS_WORKER")
                .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/worker"))),
            models_dir: env("SUMMIT_STEMS_MODELS").unwrap_or_else(|| home().join("summit/models/stems")),
            model: std::env::var("SUMMIT_STEMS_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into()),
            backend: match std::env::var("SUMMIT_STEMS_BACKEND").as_deref() {
                Ok("python") => "python".into(),
                _ => "native".into(),
            },
        }
    }
}

/// Cache key: FNV-1a 64 of path, size and modification time (a changed file gets new stems).
pub fn cache_key(path: &Path) -> Result<String, String> {
    let md = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    let s = format!("{}|{}|{}", path.display(), md.len(), mtime);
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Ok(format!("{h:016x}"))
}

/// What a finished separation recorded (meta.json): the "why" view's data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Meta {
    pub version: u32,
    pub path: String,
    pub model: String,
    /// Frames at `sample_rate` (44.1 kHz).
    pub frames: u64,
    pub sample_rate: u32,
    pub source_rate: u32,
    pub duration: f64,
    /// Stored samples = stem × scale (≤ 1, keeps 16-bit FLAC from clipping).
    pub scale: f64,
    pub decode_ms: f64,
    pub separate_ms: f64,
    pub encode_ms: f64,
    pub total_ms: f64,
    /// Unix seconds.
    pub created: u64,
    /// Bytes per stored stem file, and in all.
    pub files: std::collections::BTreeMap<String, u64>,
    pub bytes: u64,
    /// Demucs' own sum vs the mix (dB; inst absorbs this, so playback sums exactly).
    pub residual_db: f64,
    /// Stem energy relative to the mix (dB), for the "why" view.
    pub levels_db: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub device: String,
}

// ------------------------------------------------------------------ public status types

#[derive(Clone, Debug, Serialize, Default)]
pub struct WorkerInfo {
    /// "stopped" | "downloading" | "starting" | "ready" | "error" (python fallback: also "installing")
    pub state: String,
    /// "native" (in process, MLX) | "python" (dev fallback)
    pub runtime: String,
    pub model: String,
    pub device: String,
    pub mlx: String,
    pub load_ms: f64,
    pub error: Option<String>,
    /// Python fallback: the interpreter. Native: the separator library's path.
    pub python: String,
    pub weights_dir: String,
    pub weights_bytes: u64,
    pub pid: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Running {
    pub path: String,
    /// "decode" | "separate" | "encode"
    pub stage: String,
    pub progress: f64,
    pub elapsed_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finished {
    pub path: String,
    pub ok: bool,
    pub error: Option<String>,
    pub total_ms: f64,
    pub separate_ms: f64,
    pub bytes: u64,
    pub finished: u64,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct CacheInfo {
    pub dir: String,
    pub tracks: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub worker: WorkerInfo,
    /// Live mode: background (batch) jobs wait; on-demand jobs still run.
    pub paused: bool,
    pub running: Option<Running>,
    pub queue: Vec<String>,
    pub recent: Vec<Finished>,
    pub cache: CacheInfo,
    /// Stem sets in memory on decks: count, bytes.
    pub memory: (usize, usize),
    pub decks: Vec<DeckWant>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrackStatus {
    /// "none" | "queued" | "running" | "ready" | "error"
    pub state: String,
    pub progress: f64,
    pub stage: Option<String>,
    pub error: Option<String>,
    pub meta: Option<Meta>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeckWant {
    pub deck: u8,
    pub path: String,
    /// "waiting" (for stems) | "loading" (decoding stems) | "attached" | "error"
    pub state: String,
    pub error: Option<String>,
    pub load_ms: Option<f64>,
}

// ------------------------------------------------------------------ service

struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// What a separation produced; the FLACs are already in the track's cache dir.
struct Separated {
    model: String,
    separate_ms: f64,
    encode_ms: f64,
    scale: f64,
    residual_db: f64,
    /// Per Demucs source ("drums", "bass", "other", "vocals"), dB vs the mix.
    levels_db: BTreeMap<String, f64>,
}

/// A separation backend, owned by the job runner thread (one job at a time).
trait Separator: Send {
    /// Load the model / start the worker if needed. Fills in `st.worker`.
    fn ensure(&mut self, svc: &Service) -> Result<(), String>;
    /// Separate `pcm` (interleaved stereo at MODEL_RATE) and write vocals/drums/bass.flac into `dir`.
    fn separate(&mut self, svc: &Service, pcm: Vec<f32>, dir: &Path, id: u64) -> Result<Separated, String>;
    /// Whether it holds a loaded model / live worker.
    fn loaded(&self) -> bool;
    /// The service is going away: release the model / quit the worker.
    fn shutdown(&mut self) {}
}

struct Want {
    engine: Weak<Engine>,
    gen: u64,
    info: DeckWant,
}

#[derive(Default)]
struct State {
    queue: VecDeque<PathBuf>,
    running: Option<(PathBuf, String, f64, Instant)>,
    recent: VecDeque<Finished>,
    errors: std::collections::HashMap<PathBuf, String>,
    worker: WorkerInfo,
    cache: Option<CacheInfo>,
    wants: [Option<Want>; perform_engine::command::DECKS],
    cancel_running: bool,
    /// Queued on demand (front): they run even while paused.
    on_demand: HashSet<PathBuf>,
    paused: bool,
}

pub struct Service {
    cfg: Config,
    st: Mutex<State>,
    cv: Condvar,
    /// Set to stop the running native separation (polled between segment batches).
    cancel_flag: AtomicI32,
}

static GLOBAL: OnceLock<Arc<Service>> = OnceLock::new();

impl Service {
    /// The process-wide service (default config), started on first use.
    pub fn global() -> Arc<Service> {
        GLOBAL.get_or_init(|| Service::start(Config::default())).clone()
    }

    pub fn start(cfg: Config) -> Arc<Service> {
        let s = Arc::new(Service { cfg, st: Mutex::new(State::default()), cv: Condvar::new(), cancel_flag: AtomicI32::new(0) });
        {
            let mut st = s.st.lock().unwrap();
            st.worker.state = "stopped".into();
            st.worker.runtime = s.cfg.backend.clone();
            st.worker.model = s.cfg.model.clone();
            st.worker.weights_dir = s.cfg.models_dir.display().to_string();
        }
        let weak = Arc::downgrade(&s);
        std::thread::Builder::new()
            .name("stems-jobs".into())
            .spawn(move || runner(weak))
            .expect("spawn stems runner");
        s
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn track_dir(&self, path: &Path) -> Result<PathBuf, String> {
        Ok(self.cfg.cache_dir.join(cache_key(path)?))
    }

    /// Meta of a track whose stems are all in the cache.
    pub fn cached(&self, path: &Path) -> Option<Meta> {
        let dir = self.track_dir(path).ok()?;
        let meta: Meta = serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok()?;
        if meta.version != META_VERSION || !STORED.iter().all(|k| dir.join(format!("{k}.flac")).is_file()) {
            return None;
        }
        Some(meta)
    }

    /// Queue a track. `front`: on demand (next up); otherwise batch order. No-op if cached,
    /// queued or running.
    pub fn prepare(&self, path: &Path, front: bool) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("not a file: {}", path.display()));
        }
        if self.cached(path).is_some() {
            return Ok(());
        }
        let mut st = self.st.lock().unwrap();
        st.errors.remove(path);
        if st.running.as_ref().is_some_and(|r| r.0 == path) {
            return Ok(());
        }
        if front {
            st.on_demand.insert(path.to_path_buf());
        }
        if let Some(i) = st.queue.iter().position(|p| p == path) {
            if front && i > 0 {
                let p = st.queue.remove(i).unwrap();
                st.queue.push_front(p);
            }
        } else if front {
            st.queue.push_front(path.to_path_buf());
        } else {
            st.queue.push_back(path.to_path_buf());
        }
        self.cv.notify_all();
        Ok(())
    }

    /// Queue many (batch, background). Returns how many were queued (not already cached).
    pub fn prepare_batch(&self, paths: &[PathBuf]) -> usize {
        paths.iter().filter(|p| self.cached(p).is_none() && self.prepare(p, false).is_ok()).count()
    }

    /// Cancel one queued track, or (None) everything: the queue, and the running job (it stops
    /// at the next segment batch; the model stays loaded).
    pub fn cancel(&self, path: Option<&Path>) {
        let mut st = self.st.lock().unwrap();
        match path {
            Some(p) => {
                st.queue.retain(|q| q != p);
                st.on_demand.remove(p);
            }
            None => {
                st.queue.clear();
                st.on_demand.clear();
                if st.running.is_some() {
                    st.cancel_running = true;
                    self.cancel_flag.store(1, Ordering::SeqCst);
                }
            }
        }
        self.cv.notify_all();
    }

    /// Live mode: while paused, background (batch) jobs stay queued and don't start; jobs asked
    /// for on demand (Prepare stems, auto-prepare on load) still run. A job already running
    /// finishes. Resuming starts the queue again.
    pub fn set_paused(&self, paused: bool) {
        self.st.lock().unwrap().paused = paused;
        self.cv.notify_all();
    }

    pub fn paused(&self) -> bool {
        self.st.lock().unwrap().paused
    }

    /// Delete a track's cached stems.
    pub fn remove(&self, path: &Path) -> Result<(), String> {
        let dir = self.track_dir(path)?;
        if dir.starts_with(&self.cfg.cache_dir) && dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        self.st.lock().unwrap().cache = None;
        Ok(())
    }

    pub fn track_status(&self, path: &Path) -> TrackStatus {
        let st = self.st.lock().unwrap();
        if let Some((p, stage, prog, _)) = &st.running {
            if p == path {
                return TrackStatus { state: "running".into(), progress: *prog, stage: Some(stage.clone()), error: None, meta: None };
            }
        }
        if st.queue.iter().any(|p| p == path) {
            return TrackStatus { state: "queued".into(), progress: 0.0, stage: None, error: None, meta: None };
        }
        let err = st.errors.get(path).cloned();
        drop(st);
        if let Some(m) = self.cached(path) {
            return TrackStatus { state: "ready".into(), progress: 1.0, stage: None, error: None, meta: Some(m) };
        }
        match err {
            Some(e) => TrackStatus { state: "error".into(), progress: 0.0, stage: None, error: Some(e), meta: None },
            None => TrackStatus { state: "none".into(), progress: 0.0, stage: None, error: None, meta: None },
        }
    }

    pub fn status(&self) -> Status {
        let need_scan = self.st.lock().unwrap().cache.is_none();
        if need_scan {
            let c = scan_cache(&self.cfg.cache_dir);
            self.st.lock().unwrap().cache = Some(c);
        }
        let mut st = self.st.lock().unwrap();
        if st.worker.weights_bytes == 0 {
            st.worker.weights_bytes = dir_bytes(&self.cfg.models_dir);
        }
        Status {
            worker: st.worker.clone(),
            paused: st.paused,
            running: st.running.as_ref().map(|(p, stage, prog, t0)| Running {
                path: p.display().to_string(),
                stage: stage.clone(),
                progress: *prog,
                elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
            }),
            queue: st.queue.iter().map(|p| p.display().to_string()).collect(),
            recent: st.recent.iter().cloned().collect(),
            cache: st.cache.clone().unwrap_or_default(),
            memory: perform_engine::stems::kept(),
            decks: st.wants.iter().flatten().map(|w| w.info.clone()).collect(),
        }
    }

    /// A deck just started loading `path` (load generation `gen`). Attach its stems as soon as
    /// both are ready; with `auto_prepare`, separate them first if they aren't cached.
    pub fn want_on_deck(self: &Arc<Self>, engine: &Arc<Engine>, deck: u8, path: &Path, gen: u64, auto_prepare: bool) {
        let d = (deck as usize).min(perform_engine::command::DECKS - 1);
        {
            let mut st = self.st.lock().unwrap();
            st.wants[d] = Some(Want {
                engine: Arc::downgrade(engine),
                gen,
                info: DeckWant { deck, path: path.display().to_string(), state: "waiting".into(), error: None, load_ms: None },
            });
        }
        if self.cached(path).is_some() {
            self.start_attach(d);
        } else if auto_prepare {
            let _ = self.prepare(path, true);
        }
    }

    /// Stems for a deck's current track (e.g. after "Prepare stems" finishes for it).
    pub fn attach_if_wanted(self: &Arc<Self>, path: &Path) {
        for d in 0..perform_engine::command::DECKS {
            let hit = {
                let st = self.st.lock().unwrap();
                st.wants[d].as_ref().is_some_and(|w| Path::new(&w.info.path) == path && w.info.state == "waiting")
            };
            if hit {
                self.start_attach(d);
            }
        }
    }

    fn set_want(&self, d: usize, gen: u64, f: impl FnOnce(&mut DeckWant)) {
        let mut st = self.st.lock().unwrap();
        if let Some(w) = st.wants[d].as_mut() {
            if w.gen == gen {
                f(&mut w.info);
            }
        }
    }

    fn start_attach(self: &Arc<Self>, d: usize) {
        let (engine, gen, path) = {
            let mut st = self.st.lock().unwrap();
            let Some(w) = st.wants[d].as_mut() else { return };
            if w.info.state != "waiting" {
                return;
            }
            w.info.state = "loading".into();
            (w.engine.clone(), w.gen, PathBuf::from(&w.info.path))
        };
        let me = self.clone();
        let _ = std::thread::Builder::new().name("stems-attach".into()).spawn(move || {
            let t0 = Instant::now();
            let res = (|| -> Result<(), String> {
                let e = engine.upgrade().ok_or("engine gone")?;
                // Wait for the deck's own load to finish (stems must follow the Load message).
                let deadline = Instant::now() + Duration::from_secs(120);
                loop {
                    let (_, status, g) = e.deck_load_info(d as u8);
                    if g != gen {
                        return Err("deck loaded another track".into());
                    }
                    match status {
                        "ready" => break,
                        "error" => return Err("track failed to load".into()),
                        _ => {}
                    }
                    if Instant::now() > deadline {
                        return Err("timed out waiting for the deck".into());
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                let set = me.load_set(&path, e.sample_rate())?;
                e.attach_stems(d as u8, gen, Arc::new(set))
            })();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            me.set_want(d, gen, |w| match res {
                Ok(()) => {
                    w.state = "attached".into();
                    w.load_ms = Some(ms);
                }
                Err(e) => {
                    w.state = "error".into();
                    w.error = Some(e);
                }
            });
        });
    }

    /// Decode a track's cached stems at `sample_rate` (three files in parallel).
    pub fn load_set(&self, path: &Path, sample_rate: u32) -> Result<StemSet, String> {
        let meta = self.cached(path).ok_or("stems are not prepared")?;
        let dir = self.track_dir(path)?;
        load_set_from_dir(&dir, &meta, sample_rate)
    }

    // -------------------------------------------------------------- the job runner

    fn set_progress(&self, stage: &str, p: f64) {
        let mut st = self.st.lock().unwrap();
        if let Some(r) = st.running.as_mut() {
            r.1 = stage.into();
            r.2 = p;
        }
    }

    fn separator(&self) -> Box<dyn Separator> {
        if self.cfg.backend == "python" {
            Box::new(PythonWorker { w: None })
        } else {
            Box::new(NativeSeparator { model: None })
        }
    }

    fn run_job(&self, sep: &mut dyn Separator, path: &Path, id: u64) -> Result<Meta, String> {
        let t0 = Instant::now();
        let dir = self.track_dir(path)?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("cache dir: {e}"))?;
        self.set_progress("decode", 0.0);
        // Same decoder as the deck: the stems line up with what it plays.
        let dec = decode_file(path)?;
        let source_rate = dec.sample_rate;
        let pcm = resample_stereo_parallel(&dec.samples, source_rate, MODEL_RATE)?;
        drop(dec);
        let frames = pcm.len() / 2;
        let decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.set_progress("separate", 0.05);
        if let Err(e) = sep.ensure(self) {
            // A runtime problem (weights, library, GPU), not this track's: show it on the service.
            let mut st = self.st.lock().unwrap();
            st.worker.state = "error".into();
            st.worker.error = Some(e.clone());
            return Err(e);
        }
        let done = sep.separate(self, pcm, &dir, id)?;
        let files: BTreeMap<String, u64> = STORED
            .iter()
            .map(|k| (k.to_string(), std::fs::metadata(dir.join(format!("{k}.flac"))).map(|m| m.len()).unwrap_or(0)))
            .collect();
        let levels_db = done
            .levels_db
            .iter()
            .map(|(k, v)| (if k == "other" { "inst".to_string() } else { k.clone() }, *v))
            .collect();
        let device = self.st.lock().unwrap().worker.device.clone();
        let meta = Meta {
            version: META_VERSION,
            path: path.display().to_string(),
            model: done.model,
            frames: frames as u64,
            sample_rate: MODEL_RATE,
            source_rate,
            duration: frames as f64 / MODEL_RATE as f64,
            scale: done.scale,
            decode_ms,
            separate_ms: done.separate_ms,
            encode_ms: done.encode_ms,
            total_ms: t0.elapsed().as_secs_f64() * 1000.0,
            created: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            bytes: files.values().sum(),
            files,
            residual_db: done.residual_db,
            levels_db,
            device,
        };
        let tmp = dir.join(".meta.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&meta).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join("meta.json")).map_err(|e| e.to_string())?;
        Ok(meta)
    }

    /// Make sure the htdemucs weights are in `models_dir`, downloading them once (curl, size and
    /// SHA-256 checked) if not. Returns the safetensors path.
    fn ensure_weights(&self) -> Result<PathBuf, String> {
        let dir = &self.cfg.models_dir;
        let ok = |name: &str, size: u64| std::fs::metadata(dir.join(name)).map(|m| m.len() == size).unwrap_or(false);
        if WEIGHTS.iter().all(|(n, sz, _)| ok(n, *sz)) {
            return Ok(dir.join(WEIGHTS[0].0));
        }
        if std::env::var_os("SUMMIT_STEMS_NO_DOWNLOAD").is_some() {
            return Err(format!("model weights missing in {} (downloads are off)", dir.display()));
        }
        self.st.lock().unwrap().worker.state = "downloading".into();
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (name, size, sha) in WEIGHTS {
            if ok(name, size) {
                continue;
            }
            let part = dir.join(format!(".{name}.part"));
            let out = Command::new("/usr/bin/curl")
                .args(["-fsSL", "--retry", "3", "-o"])
                .arg(&part)
                .arg(format!("{WEIGHTS_URL}/{name}"))
                .output()
                .map_err(|e| format!("curl: {e}"))?;
            if !out.status.success() {
                let _ = std::fs::remove_file(&part);
                return Err(format!("model download failed ({name}): {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            let sum = Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&part).output().map_err(|e| format!("shasum: {e}"))?;
            let got = String::from_utf8_lossy(&sum.stdout).split_whitespace().next().unwrap_or("").to_string();
            let len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if got != sha || len != size {
                let _ = std::fs::remove_file(&part);
                return Err(format!("model download of {name} did not match its pinned SHA-256"));
            }
            std::fs::rename(&part, dir.join(name)).map_err(|e| e.to_string())?;
        }
        Ok(dir.join(WEIGHTS[0].0))
    }
}

// ------------------------------------------------------------------ native separator

struct NativeSeparator {
    model: Option<native::Model>,
}

impl Separator for NativeSeparator {
    fn ensure(&mut self, svc: &Service) -> Result<(), String> {
        if self.model.is_some() {
            return Ok(());
        }
        if svc.cfg.model != DEFAULT_MODEL {
            return Err(format!("model {:?} is not supported by the native separator (only {DEFAULT_MODEL})", svc.cfg.model));
        }
        let weights = svc.ensure_weights()?;
        // The config must be the architecture native/htdemucs.cpp implements.
        let cfg_path = svc.cfg.models_dir.join(WEIGHTS[1].0);
        let cfg: serde_json::Value = serde_json::from_slice(&std::fs::read(&cfg_path).map_err(|e| format!("{}: {e}", cfg_path.display()))?)
            .map_err(|e| format!("{}: {e}", cfg_path.display()))?;
        let kw = &cfg["kwargs"];
        let want = serde_json::json!({"sources": ["drums", "bass", "other", "vocals"], "channels": 48, "depth": 4, "nfft": 4096,
            "t_layers": 5, "bottom_channels": 512, "samplerate": 44100, "cac": true, "norm_starts": 4, "dconv_mode": 3});
        for (k, v) in want.as_object().unwrap() {
            if &kw[k] != v {
                return Err(format!("model weights: {k} = {} (the native separator implements htdemucs with {k} = {v})", kw[k]));
            }
        }
        {
            let mut st = svc.st.lock().unwrap();
            st.worker.state = "starting".into();
        }
        let t0 = Instant::now();
        let (info, lib) = native::runtime_info()?;
        let model = native::Model::load(&weights)?;
        let mut st = svc.st.lock().unwrap();
        st.worker.state = "ready".into();
        st.worker.error = None;
        st.worker.model = DEFAULT_MODEL.into();
        let mut it = info.split_whitespace();
        st.worker.mlx = it.next().unwrap_or("").to_string();
        st.worker.device = it.next().unwrap_or("").to_string();
        st.worker.load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        st.worker.python = lib.display().to_string();
        st.worker.pid = None;
        st.worker.weights_bytes = dir_bytes(&svc.cfg.models_dir);
        drop(st);
        self.model = Some(model);
        Ok(())
    }

    fn separate(&mut self, svc: &Service, pcm: Vec<f32>, dir: &Path, _id: u64) -> Result<Separated, String> {
        let model = self.model.as_mut().ok_or("model not loaded")?;
        let frames = pcm.len() / 2;
        let ts = Instant::now();
        let planar = model.separate(&pcm, |p| svc.set_progress(if p >= 1.0 { "encode" } else { "separate" }, 0.05 + 0.85 * p), &svc.cancel_flag);
        let planar = match planar {
            Ok(p) => p,
            Err(e) if e == "cancelled" => return Err("cancelled".into()),
            Err(e) => return Err(format!("separation failed: {e}")),
        };
        let separate_ms = ts.elapsed().as_secs_f64() * 1000.0;
        let te = Instant::now();
        // planar[source][channel][frame], sources drums, bass, other, vocals.
        let stem = |s: usize, c: usize| &planar[(s * 2 + c) * frames..(s * 2 + c + 1) * frames];
        let idx = |name: &str| native::SOURCES.iter().position(|k| *k == name).unwrap();
        let peak = STORED
            .iter()
            .flat_map(|k| [stem(idx(k), 0), stem(idx(k), 1)])
            .flat_map(|ch| ch.iter())
            .fold(0f32, |m, &x| m.max(x.abs())) as f64;
        let scale = if peak <= 0.999 { 1.0 } else { 0.999 / peak };
        let written: Vec<Result<(), String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = STORED
                .iter()
                .map(|k| {
                    let (l, r) = (stem(idx(k), 0), stem(idx(k), 1));
                    sc.spawn(move || write_flac(&dir.join(format!("{k}.flac")), l, r, scale as f32))
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("FLAC encoder panicked".into()))).collect()
        });
        for w in written {
            w?;
        }
        let encode_ms = te.elapsed().as_secs_f64() * 1000.0;
        // Levels and Demucs' residual (sum of the four vs the mix), as worker.py reported them.
        let n = (2 * frames) as f64;
        let mut mix_e = 0f64;
        let mut res_e = 0f64;
        let mut e = [0f64; 4];
        for c in 0..2 {
            let ch: [&[f32]; 4] = [stem(0, c), stem(1, c), stem(2, c), stem(3, c)];
            for i in 0..frames {
                let x = pcm[2 * i + c] as f64;
                mix_e += x * x;
                let mut sum = 0f64;
                for (s, v) in ch.iter().enumerate() {
                    let y = v[i] as f64;
                    e[s] += y * y;
                    sum += y;
                }
                res_e += (sum - x) * (sum - x);
            }
        }
        let mix_e = mix_e / n + 1e-20;
        let round1 = |x: f64| (x * 10.0).round() / 10.0;
        let levels_db = native::SOURCES
            .iter()
            .enumerate()
            .map(|(s, k)| (k.to_string(), round1(10.0 * (e[s] / n / mix_e + 1e-20).log10())))
            .collect();
        Ok(Separated {
            model: DEFAULT_MODEL.into(),
            separate_ms,
            encode_ms,
            scale,
            residual_db: round1(10.0 * ((res_e / n + 1e-20) / mix_e).log10()),
            levels_db,
        })
    }

    fn loaded(&self) -> bool {
        self.model.is_some()
    }
}

/// 16-bit stereo FLAC at MODEL_RATE of `l`/`r` × `scale` (written to a temp file, then renamed).
fn write_flac(dst: &Path, l: &[f32], r: &[f32], scale: f32) -> Result<(), String> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let mut samples = Vec::with_capacity(2 * l.len());
    let q = |x: f32| ((x * scale * 32767.0).round() as i32).clamp(-32768, 32767);
    for (a, b) in l.iter().zip(r) {
        samples.push(q(*a));
        samples.push(q(*b));
    }
    // Fixed predictors only (no LPC search): ~2.3x less CPU than flacenc's default for ~8 % more
    // bytes (measured on a real drum stem: 0.30 s vs 0.69 s, 44.1 vs 40.8 MB). Encoding is on the
    // critical path of every separation; disk is cheap.
    let mut cfg = flacenc::config::Encoder::default();
    cfg.subframe_coding.use_lpc = false;
    let config = cfg.into_verified().map_err(|e| format!("flac config: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&samples, 2, 16, MODEL_RATE as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size).map_err(|e| format!("flac: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| format!("flac: {e:?}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // STREAMINFO: flacenc records the (short) last block as the minimum block size, which makes
    // symphonia (the engine's decoder) treat the stream as variable-blocksize and fail. The spec
    // excludes the last block from the minimum: set min = max (all other blocks are fixed-size).
    if bytes.len() > 12 && &bytes[0..4] == b"fLaC" && bytes[4] & 0x7f == 0 {
        let (a, b) = (bytes[10], bytes[11]);
        bytes[8] = a;
        bytes[9] = b;
    }
    let name = dst.file_name().and_then(|n| n.to_str()).unwrap_or("stem.flac");
    let tmp = dst.with_file_name(format!(".{name}.tmp"));
    std::fs::write(&tmp, &bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dst).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ Python worker (dev fallback)

/// The old demucs-mlx worker (worker/worker.py in its own uv venv). Only with
/// SUMMIT_STEMS_BACKEND=python; never started otherwise.
struct PythonWorker {
    w: Option<Worker>,
}

impl Separator for PythonWorker {
    fn ensure(&mut self, svc: &Service) -> Result<(), String> {
        let w = &mut self.w;
        if let Some(wk) = w.as_mut() {
            if wk.child.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
            *w = None;
        }
        let py = svc.cfg.worker_dir.join(".venv/bin/python");
        if !py.is_file() {
            svc.st.lock().unwrap().worker.state = "installing".into();
            let uv = find_uv().ok_or("the stems worker needs uv (https://docs.astral.sh/uv/) to install its Python environment")?;
            let out = Command::new(uv)
                .arg("sync")
                .arg("--project")
                .arg(&svc.cfg.worker_dir)
                .output()
                .map_err(|e| format!("uv sync: {e}"))?;
            if !out.status.success() {
                return Err(format!("uv sync failed: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
            }
        }
        {
            let mut st = svc.st.lock().unwrap();
            st.worker.state = "starting".into();
            st.worker.python = py.display().to_string();
        }
        std::fs::create_dir_all(&svc.cfg.models_dir).ok();
        let mut child = Command::new(&py)
            .arg("-I")
            .arg(svc.cfg.worker_dir.join("worker.py"))
            .env("DEMUCS_MLX_CACHE_DIR", &svc.cfg.models_dir)
            .env("SUMMIT_STEMS_MODEL", &svc.cfg.model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("start worker: {e}"))?;
        let stdin = child.stdin.take().ok_or("worker stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or("worker stdout")?);
        let pid = child.id();
        let mut line = String::new();
        loop {
            line.clear();
            if stdout.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the stems worker exited while starting".into());
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
            match v["event"].as_str() {
                Some("ready") => {
                    let mut st = svc.st.lock().unwrap();
                    st.worker.state = "ready".into();
                    st.worker.error = None;
                    st.worker.model = v["model"].as_str().unwrap_or("").into();
                    st.worker.device = v["device"].as_str().unwrap_or("").into();
                    st.worker.mlx = v["mlx"].as_str().unwrap_or("").into();
                    st.worker.load_ms = v["load_ms"].as_f64().unwrap_or(0.0);
                    st.worker.pid = Some(pid);
                    st.worker.weights_bytes = dir_bytes(&svc.cfg.models_dir);
                    break;
                }
                Some("fatal") => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(v["error"].as_str().unwrap_or("worker failed").into());
                }
                _ => {}
            }
        }
        *w = Some(Worker { child, stdin, stdout });
        Ok(())
    }

    fn separate(&mut self, svc: &Service, pcm: Vec<f32>, dir: &Path, id: u64) -> Result<Separated, String> {
        let pcm_path = dir.join(".mix.f32");
        {
            let mut bytes = Vec::with_capacity(pcm.len() * 4);
            for x in &pcm {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            std::fs::write(&pcm_path, bytes).map_err(|e| format!("write pcm: {e}"))?;
        }
        drop(pcm);
        let w = &mut self.w;
        let wk = w.as_mut().ok_or("worker not started")?;
        let req = serde_json::json!({
            "id": id, "pcm": pcm_path, "rate": MODEL_RATE, "out": dir, "model": svc.cfg.model,
        });
        let send = writeln!(wk.stdin, "{req}").and_then(|_| wk.stdin.flush());
        if let Err(e) = send {
            *w = None;
            return Err(format!("worker: {e}"));
        }
        let mut line = String::new();
        let done = loop {
            line.clear();
            match wk.stdout.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    let _ = std::fs::remove_file(&pcm_path);
                    let cancelled = svc.st.lock().unwrap().cancel_running;
                    *w = None;
                    return Err(if cancelled { "cancelled".into() } else { "the stems worker stopped".into() });
                }
                Ok(_) => {}
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
            if v["id"].as_u64() != Some(id) {
                continue;
            }
            match v["event"].as_str() {
                Some("progress") => {
                    let p = v["p"].as_f64().unwrap_or(0.0);
                    svc.set_progress(if p >= 1.0 { "encode" } else { "separate" }, 0.05 + 0.85 * p);
                }
                Some("done") => break v,
                Some("error") => {
                    let _ = std::fs::remove_file(&pcm_path);
                    return Err(v["error"].as_str().unwrap_or("separation failed").into());
                }
                _ => {}
            }
        };
        let _ = std::fs::remove_file(&pcm_path);
        Ok(Separated {
            model: done["model"].as_str().unwrap_or(&svc.cfg.model).into(),
            separate_ms: done["separate_ms"].as_f64().unwrap_or(0.0),
            encode_ms: done["encode_ms"].as_f64().unwrap_or(0.0),
            scale: done["scale"].as_f64().unwrap_or(1.0),
            residual_db: done["residual_db"].as_f64().unwrap_or(0.0),
            levels_db: done["levels_db"]
                .as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0))).collect())
                .unwrap_or_default(),
        })
    }

    fn loaded(&self) -> bool {
        self.w.is_some()
    }

    fn shutdown(&mut self) {
        if let Some(mut w) = self.w.take() {
            let _ = writeln!(w.stdin, "{{\"cmd\":\"quit\"}}");
            let _ = w.child.wait();
        }
    }
}

fn runner(weak: Weak<Service>) {
    let mut sep: Option<Box<dyn Separator>> = None;
    let mut id = 0u64;
    loop {
        let Some(s) = weak.upgrade() else { break };
        let path = {
            let mut st = s.st.lock().unwrap();
            loop {
                // While paused (live mode), only on-demand jobs start.
                let pick = if st.paused {
                    st.queue.iter().position(|p| st.on_demand.contains(p))
                } else if st.queue.is_empty() {
                    None
                } else {
                    Some(0)
                };
                if let Some(i) = pick {
                    let p = st.queue.remove(i).unwrap();
                    st.on_demand.remove(&p);
                    st.running = Some((p.clone(), "decode".into(), 0.0, Instant::now()));
                    st.cancel_running = false;
                    s.cancel_flag.store(0, Ordering::SeqCst);
                    break Some(p);
                }
                let (g, _) = s.cv.wait_timeout(st, Duration::from_millis(500)).unwrap();
                st = g;
                if Arc::strong_count(&s) <= 1 {
                    break None;
                }
            }
        };
        let Some(path) = path else { break };
        id += 1;
        let sp = sep.get_or_insert_with(|| s.separator());
        // Cancel-all: the native separator polls `cancel_flag`; the Python worker is killed from a
        // watcher so a long separation stops at once.
        let watch = {
            let ws = Arc::downgrade(&s);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(100));
                let Some(s) = ws.upgrade() else { return };
                let st = s.st.lock().unwrap();
                if st.running.is_none() {
                    return;
                }
                if st.cancel_running {
                    let pid = st.worker.pid;
                    drop(st);
                    if let Some(pid) = pid {
                        let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
                    }
                    return;
                }
            })
        };
        let t0 = Instant::now();
        let res = s.run_job(sp.as_mut(), &path, id);
        let loaded = sp.loaded();
        {
            let mut st = s.st.lock().unwrap();
            st.running = None;
            if !loaded && st.worker.state == "ready" {
                st.worker.state = "stopped".into();
                st.worker.pid = None;
            }
            let fin = Finished {
                path: path.display().to_string(),
                ok: res.is_ok(),
                error: res.as_ref().err().cloned(),
                total_ms: t0.elapsed().as_secs_f64() * 1000.0,
                separate_ms: res.as_ref().map(|m| m.separate_ms).unwrap_or(0.0),
                bytes: res.as_ref().map(|m| m.bytes).unwrap_or(0),
                finished: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            };
            match &res {
                Ok(m) => {
                    if let Some(c) = st.cache.as_mut() {
                        c.tracks += 1;
                        c.bytes += m.bytes;
                    }
                }
                Err(e) => {
                    st.errors.insert(path.clone(), e.clone());
                }
            }
            st.recent.push_front(fin);
            st.recent.truncate(20);
        }
        let _ = watch.join();
        if res.is_ok() {
            s.attach_if_wanted(&path);
        }
    }
    if let Some(mut sp) = sep {
        sp.shutdown();
    }
}

/// Decode the three cached FLACs at `sample_rate` into a `StemSet`.
pub fn load_set_from_dir(dir: &Path, meta: &Meta, sample_rate: u32) -> Result<StemSet, String> {
    let inv = (1.0 / meta.scale.max(1e-6)) as f32;
    let stems: Vec<Result<Vec<f32>, String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = STORED
            .iter()
            .map(|k| {
                let p = dir.join(format!("{k}.flac"));
                sc.spawn(move || -> Result<Vec<f32>, String> {
                    let d = decode_file(&p)?;
                    let mut s = if d.sample_rate == sample_rate {
                        d.samples
                    } else {
                        perform_engine::track::resample(d.samples, d.sample_rate, sample_rate)?
                    };
                    for x in s.iter_mut() {
                        *x *= inv;
                    }
                    Ok(s)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("stem decode panicked".into()))).collect()
    });
    let mut v = Vec::with_capacity(3);
    for s in stems {
        v.push(s?);
    }
    Ok(StemSet::from_f32([&v[0], &v[1], &v[2]], sample_rate, &meta.path))
}

fn find_uv() -> Option<PathBuf> {
    let mut c = vec![
        PathBuf::from("/opt/homebrew/bin/uv"),
        PathBuf::from("/usr/local/bin/uv"),
        home().join(".local/bin/uv"),
        home().join(".cargo/bin/uv"),
    ];
    if let Some(p) = std::env::var_os("PATH") {
        c.extend(std::env::split_paths(&p).map(|d| d.join("uv")));
    }
    c.into_iter().find(|p| p.is_file())
}

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

fn scan_cache(dir: &Path) -> CacheInfo {
    let mut c = CacheInfo { dir: dir.display().to_string(), tracks: 0, bytes: 0 };
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.join("meta.json").is_file() {
                c.tracks += 1;
            }
            c.bytes += dir_bytes(&p);
        }
    }
    c
}
