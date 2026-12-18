//! perform_stems: separate tracks into stems, cache them, and put them on decks. See perform/STEMS.md.
//!
//! - **Separation** runs in a Python worker (`worker/worker.py`: HTDemucs on MLX / Metal), started on
//!   first use and kept alive so the model stays loaded. This crate decodes the track with the
//!   engine's own decoder (so stems line up sample-for-sample with what the deck plays), resamples to
//!   44.1 kHz (the model's rate), hands the PCM to the worker and records the result.
//! - **Cache:** `~/summit/data/cache/stems/<key>/{vocals,drums,bass}.flac + meta.json`, `key` from the
//!   file's path, size and mtime. Derived data only: music files are opened read-only.
//! - **Jobs:** one queue (on-demand jobs go to the front, batches to the back), one job at a time
//!   (the GPU is the bottleneck), progress and timings for the app's "why" view.
//! - **Decks:** `want_on_deck` attaches a track's stems to a deck as soon as both the deck's load and
//!   the stems are ready (preparing them first if asked).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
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

// ------------------------------------------------------------------ paths

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

#[derive(Clone, Debug)]
pub struct Config {
    pub cache_dir: PathBuf,
    pub worker_dir: PathBuf,
    pub models_dir: PathBuf,
    pub model: String,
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
    /// "stopped" | "installing" | "starting" | "ready" | "error"
    pub state: String,
    pub model: String,
    pub device: String,
    pub mlx: String,
    pub load_ms: f64,
    pub error: Option<String>,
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
}

pub struct Service {
    cfg: Config,
    st: Mutex<State>,
    cv: Condvar,
}

static GLOBAL: OnceLock<Arc<Service>> = OnceLock::new();

impl Service {
    /// The process-wide service (default config), started on first use.
    pub fn global() -> Arc<Service> {
        GLOBAL.get_or_init(|| Service::start(Config::default())).clone()
    }

    pub fn start(cfg: Config) -> Arc<Service> {
        let s = Arc::new(Service { cfg, st: Mutex::new(State::default()), cv: Condvar::new() });
        {
            let mut st = s.st.lock().unwrap();
            st.worker.state = "stopped".into();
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

    /// Cancel one queued track, or (None) everything: the queue, and the running job (the worker
    /// is stopped and restarts on the next job).
    pub fn cancel(&self, path: Option<&Path>) {
        let mut st = self.st.lock().unwrap();
        match path {
            Some(p) => st.queue.retain(|q| q != p),
            None => {
                st.queue.clear();
                if st.running.is_some() {
                    st.cancel_running = true;
                }
            }
        }
        self.cv.notify_all();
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

    fn ensure_worker(&self, w: &mut Option<Worker>) -> Result<(), String> {
        if let Some(wk) = w.as_mut() {
            if wk.child.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
            *w = None;
        }
        let py = self.cfg.worker_dir.join(".venv/bin/python");
        if !py.is_file() {
            self.st.lock().unwrap().worker.state = "installing".into();
            let uv = find_uv().ok_or("the stems worker needs uv (https://docs.astral.sh/uv/) to install its Python environment")?;
            let out = Command::new(uv)
                .arg("sync")
                .arg("--project")
                .arg(&self.cfg.worker_dir)
                .output()
                .map_err(|e| format!("uv sync: {e}"))?;
            if !out.status.success() {
                return Err(format!("uv sync failed: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
            }
        }
        {
            let mut st = self.st.lock().unwrap();
            st.worker.state = "starting".into();
            st.worker.python = py.display().to_string();
        }
        std::fs::create_dir_all(&self.cfg.models_dir).ok();
        let mut child = Command::new(&py)
            .arg("-I")
            .arg(self.cfg.worker_dir.join("worker.py"))
            .env("DEMUCS_MLX_CACHE_DIR", &self.cfg.models_dir)
            .env("SUMMIT_STEMS_MODEL", &self.cfg.model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("start worker: {e}"))?;
        let stdin = child.stdin.take().ok_or("worker stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or("worker stdout")?);
        let pid = child.id();
        // Wait for "ready" (the first start downloads the weights: 160 MB).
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
                    let mut st = self.st.lock().unwrap();
                    st.worker.state = "ready".into();
                    st.worker.error = None;
                    st.worker.model = v["model"].as_str().unwrap_or("").into();
                    st.worker.device = v["device"].as_str().unwrap_or("").into();
                    st.worker.mlx = v["mlx"].as_str().unwrap_or("").into();
                    st.worker.load_ms = v["load_ms"].as_f64().unwrap_or(0.0);
                    st.worker.pid = Some(pid);
                    st.worker.weights_bytes = dir_bytes(&self.cfg.models_dir);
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

    fn run_job(&self, w: &mut Option<Worker>, path: &Path, id: u64) -> Result<Meta, String> {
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
        let pcm_path = dir.join(".mix.f32");
        {
            let mut bytes = Vec::with_capacity(pcm.len() * 4);
            for x in &pcm {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            std::fs::write(&pcm_path, bytes).map_err(|e| format!("write pcm: {e}"))?;
        }
        drop(pcm);
        let decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.set_progress("separate", 0.05);
        self.ensure_worker(w)?;
        let wk = w.as_mut().unwrap();
        let req = serde_json::json!({
            "id": id, "pcm": pcm_path, "rate": MODEL_RATE, "out": dir, "model": self.cfg.model,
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
                    let cancelled = self.st.lock().unwrap().cancel_running;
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
                    self.set_progress(if p >= 1.0 { "encode" } else { "separate" }, 0.05 + 0.85 * p);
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
        let files: std::collections::BTreeMap<String, u64> = STORED
            .iter()
            .map(|k| (k.to_string(), std::fs::metadata(dir.join(format!("{k}.flac"))).map(|m| m.len()).unwrap_or(0)))
            .collect();
        let levels_db = done["levels_db"]
            .as_object()
            .map(|o| o.iter().map(|(k, v)| (if k == "other" { "inst".to_string() } else { k.clone() }, v.as_f64().unwrap_or(0.0))).collect())
            .unwrap_or_default();
        let device = self.st.lock().unwrap().worker.device.clone();
        let meta = Meta {
            version: META_VERSION,
            path: path.display().to_string(),
            model: done["model"].as_str().unwrap_or(&self.cfg.model).into(),
            frames: frames as u64,
            sample_rate: MODEL_RATE,
            source_rate,
            duration: frames as f64 / MODEL_RATE as f64,
            scale: done["scale"].as_f64().unwrap_or(1.0),
            decode_ms,
            separate_ms: done["separate_ms"].as_f64().unwrap_or(0.0),
            encode_ms: done["encode_ms"].as_f64().unwrap_or(0.0),
            total_ms: t0.elapsed().as_secs_f64() * 1000.0,
            created: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            bytes: files.values().sum(),
            files,
            residual_db: done["residual_db"].as_f64().unwrap_or(0.0),
            levels_db,
            device,
        };
        let tmp = dir.join(".meta.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&meta).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join("meta.json")).map_err(|e| e.to_string())?;
        Ok(meta)
    }
}

fn runner(weak: Weak<Service>) {
    let mut worker: Option<Worker> = None;
    let mut id = 0u64;
    loop {
        let Some(s) = weak.upgrade() else { break };
        let path = {
            let mut st = s.st.lock().unwrap();
            loop {
                if let Some(p) = st.queue.pop_front() {
                    st.running = Some((p.clone(), "decode".into(), 0.0, Instant::now()));
                    st.cancel_running = false;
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
        // Cancel-all kills the worker from a watcher so a long separation stops at once.
        let watch = {
            let pid = worker.as_ref().map(|w| w.child.id());
            let ws = Arc::downgrade(&s);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(100));
                let Some(s) = ws.upgrade() else { return };
                let st = s.st.lock().unwrap();
                if st.running.is_none() {
                    return;
                }
                if st.cancel_running {
                    let pid = st.worker.pid.or(pid);
                    drop(st);
                    if let Some(pid) = pid {
                        let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
                    }
                    return;
                }
            })
        };
        let t0 = Instant::now();
        let res = s.run_job(&mut worker, &path, id);
        {
            let mut st = s.st.lock().unwrap();
            st.running = None;
            if worker.is_none() && st.worker.state == "ready" {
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
                    if e.contains("worker") || e.contains("uv") || e.contains("model") {
                        st.worker.state = "error".into();
                        st.worker.error = Some(e.clone());
                    }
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
    if let Some(mut w) = worker {
        let _ = writeln!(w.stdin, "{{\"cmd\":\"quit\"}}");
        let _ = w.child.wait();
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
