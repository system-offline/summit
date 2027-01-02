//! perform_stems: separate tracks into stems, cache them, and put them on decks. See perform/STEMS.md.
//!
//! - **Separation** runs in process: HTDemucs on MLX / Metal, a C++ port of demucs-mlx
//!   (`native/htdemucs.cpp`, loaded with dlopen on first use, see `native.rs`). The model is
//!   loaded once and kept. This crate decodes the track with the engine's own decoder (so stems
//!   line up sample-for-sample with what the deck plays), resamples to 44.1 kHz (the model's rate),
//!   separates, and writes the FLACs and meta.json itself. No Python is involved.
//! - **Cache:** `~/summit/data/cache/stems/<key>/{vocals,drums,bass}.flac + meta.json`, `key` from the
//!   file's path, size and mtime. Derived data only: music files are opened read-only.
//! - **Jobs:** one queue (on-demand jobs go to the front, batches to the back), one job at a time
//!   (the GPU is the bottleneck), progress and timings for the app's "why" view.
//! - **Decks:** `want_on_deck` attaches a track's stems to a deck as soon as both the deck's load and
//!   the stems are ready (preparing them first if asked).

pub mod qos; // [perflib]
pub mod native;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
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
    pub models_dir: PathBuf,
    pub model: String,
}

impl Default for Config {
    fn default() -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        Config {
            cache_dir: env("SUMMIT_STEMS_CACHE").unwrap_or_else(|| home().join("summit/data/cache/stems")),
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
    /// "stopped" | "downloading" | "starting" | "ready" | "error"
    pub state: String,
    /// Always "native" (in process, MLX).
    pub runtime: String,
    pub model: String,
    pub device: String,
    pub mlx: String,
    pub load_ms: f64,
    pub error: Option<String>,
    /// The separator library's path (field name kept for the app's decoder).
    pub python: String,
    pub weights_dir: String,
    pub weights_bytes: u64,
    /// Always None (no worker process any more; kept for the app's decoder).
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
    /// [perflib] A deck is playing: background (batch) jobs wait like analysis does; on-demand jobs still run.
    pub held: bool,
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
    running_on_demand: bool,
    unload_requested: bool,
    recent: VecDeque<Finished>,
    errors: std::collections::HashMap<PathBuf, String>,
    worker: WorkerInfo,
    cache: Option<CacheInfo>,
    wants: [Option<Want>; perform_engine::command::DECKS],
    cancel_running: bool,
    /// Tracks whose saved stems turned out damaged: as if not prepared, until they are made again.
    bad: HashSet<PathBuf>,
    /// Queued on demand (front): they run even while paused.
    on_demand: HashSet<PathBuf>,
    paused: bool,
    /// [perflib] Held while a deck plays (PerformBackgroundHold, the same signal as analysis).
    held: bool,
}

pub struct Service {
    cfg: Config,
    st: Mutex<State>,
    cv: Condvar,
    /// Set to stop the running native separation (polled between segment batches).
    cancel_flag: AtomicI32,
    /// Makes the separator (again after a crash).
    make: fn() -> Box<dyn Separator>,
}

/// What a separation holds at its peak, per frame: the mix twice and the four stems twice, in 32-bit stereo.
const JOB_BYTES_PER_FRAME: u64 = 80;

/// The longest track separated on a computer with `ram` bytes: capped at 1/6 of up to 24 GB (≤ 4 GB peak)
/// so a live set playing beside it never starts to swap.
fn longest_frames(ram: u64) -> u64 {
    ram.min(24 << 30) / 6 / JOB_BYTES_PER_FRAME
}

fn ram_bytes() -> u64 {
    // SAFETY: two plain queries.
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    if pages > 0 && size > 0 { pages as u64 * size as u64 } else { 8 << 30 }
}

static GLOBAL: OnceLock<Arc<Service>> = OnceLock::new();

impl Service {
    /// The process-wide service (default config), started on first use.
    pub fn global() -> Arc<Service> {
        GLOBAL.get_or_init(|| Service::start(Config::default())).clone()
    }

    pub fn start(cfg: Config) -> Arc<Service> {
        Service::start_with(cfg, || Box::new(NativeSeparator { model: None }))
    }

    fn start_with(cfg: Config, make: fn() -> Box<dyn Separator>) -> Arc<Service> {
        let s = Arc::new(Service { cfg, st: Mutex::new(State::default()), cv: Condvar::new(), cancel_flag: AtomicI32::new(0), make });
        {
            let mut st = s.lock();
            st.worker.state = "stopped".into();
            st.worker.runtime = "native".into();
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

    /// The state, also after a panic somewhere with it in hand.
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn track_dir(&self, path: &Path) -> Result<PathBuf, String> {
        Ok(self.cfg.cache_dir.join(cache_key(path)?))
    }

    /// Meta of a track whose stems are all in the cache (and not known to be damaged).
    pub fn cached(&self, path: &Path) -> Option<Meta> {
        if self.lock().bad.contains(path) {
            return None;
        }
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
        let mut st = self.lock();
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

    /// The tracks that are on a deck now, waiting for their stems.
    fn awaited(&self) -> HashSet<PathBuf> {
        let waiting: Vec<_> = self.lock().wants.iter().flatten().filter(|w| w.info.state == "waiting")
            .map(|w| (w.engine.clone(), w.info.deck, w.gen, PathBuf::from(&w.info.path))).collect();
        waiting.into_iter().filter(|(e, d, gen, _)| e.upgrade().is_some_and(|e| e.deck_load_info(*d).2 == *gen)).map(|w| w.3).collect()
    }

    /// Cancel one track, or (None) everything but what a deck is waiting for: queued ones, and the running job (it
    /// stops at the next segment batch; the model stays loaded).
    pub fn cancel(&self, path: Option<&Path>) {
        let awaited = if path.is_none() { self.awaited() } else { HashSet::new() };
        let goes = |q: &PathBuf| path.map_or(!awaited.contains(q), |p| q == p);
        let mut st = self.lock();
        st.queue.retain(|q| !goes(q));
        st.on_demand.retain(|q| !goes(q));
        if st.running.as_ref().is_some_and(|r| goes(&r.0)) {
            st.cancel_running = true;
            self.cancel_flag.store(1, Ordering::SeqCst);
        }
        self.cv.notify_all();
    }

    /// Live mode: while paused, background (batch) jobs stay queued and don't start; running batch jobs cancel
    /// immediately (ADR-0014). On-demand jobs still wait/run only when explicitly requested.
    pub fn set_paused(&self, paused: bool) {
        let mut st = self.lock();
        st.paused = paused;
        if paused && st.running.is_some() && !st.running_on_demand {
            st.cancel_running = true;
            self.cancel_flag.store(1, Ordering::SeqCst);
        }
        self.cv.notify_all();
    }

    /// [perflib] While any deck plays, background (batch) jobs wait and any running batch job cancels immediately (ADR-0014).
    pub fn set_held(&self, held: bool) {
        let mut st = self.lock();
        st.held = held;
        if held && st.running.is_some() && !st.running_on_demand {
            st.cancel_running = true;
            self.cancel_flag.store(1, Ordering::SeqCst);
        }
        self.cv.notify_all();
    }

    /// Request unloading the cached native HTDemucs model only when idle (never cancels an active job, ADR-0014).
    pub fn unload_if_idle(&self) {
        let mut st = self.lock();
        if st.running.is_none() {
            st.unload_requested = true;
            self.cv.notify_all();
        }
    }

    /// Request unloading the cached native HTDemucs model once idle (ADR-0014).
    pub fn unload_model(&self) {
        let mut st = self.lock();
        st.unload_requested = true;
        self.cv.notify_all();
    }

    pub fn held(&self) -> bool {
        self.lock().held
    }

    pub fn paused(&self) -> bool {
        self.lock().paused
    }

    /// Delete a track's cached stems.
    pub fn remove(&self, path: &Path) -> Result<(), String> {
        let dir = self.track_dir(path)?;
        if dir.starts_with(&self.cfg.cache_dir) && dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        let mut st = self.lock();
        st.cache = None;
        st.bad.remove(path);
        Ok(())
    }

    pub fn track_status(&self, path: &Path) -> TrackStatus {
        let st = self.lock();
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
        let need_scan = self.lock().cache.is_none();
        if need_scan {
            let c = scan_cache(&self.cfg.cache_dir);
            self.lock().cache = Some(c);
        }
        let mut st = self.lock();
        if st.worker.weights_bytes == 0 {
            st.worker.weights_bytes = dir_bytes(&self.cfg.models_dir);
        }
        Status {
            worker: st.worker.clone(),
            paused: st.paused,
            held: st.held,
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
            let mut st = self.lock();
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
                let st = self.lock();
                st.wants[d].as_ref().is_some_and(|w| Path::new(&w.info.path) == path && w.info.state == "waiting")
            };
            if hit {
                self.start_attach(d);
            }
        }
    }

    fn set_want(&self, d: usize, gen: u64, f: impl FnOnce(&mut DeckWant)) {
        let mut st = self.lock();
        if let Some(w) = st.wants[d].as_mut() {
            if w.gen == gen {
                f(&mut w.info);
            }
        }
    }

    fn start_attach(self: &Arc<Self>, d: usize) {
        let (engine, gen, path) = {
            let mut st = self.lock();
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
        load_set_from_dir(&dir, &meta, sample_rate).map_err(|e| {
            let e = format!("the saved stems are damaged, prepare them again ({e})");
            let mut st = self.lock();
            st.bad.insert(path.to_path_buf());
            st.errors.insert(path.to_path_buf(), e.clone());
            e
        })
    }

    // -------------------------------------------------------------- the job runner

    fn set_progress(&self, stage: &str, p: f64) {
        let mut st = self.lock();
        if let Some(r) = st.running.as_mut() {
            r.1 = stage.into();
            r.2 = p;
        }
    }

    fn run_job(&self, sep: &mut dyn Separator, path: &Path, id: u64) -> Result<Meta, String> {
        let t0 = Instant::now();
        let dir = self.track_dir(path)?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("cache dir: {e}"))?;
        self.set_progress("decode", 0.0);
        // Same decoder as the deck: the stems line up with what it plays.
        let dec = decode_file(path)?;
        let minutes = |frames: u64, rate: u32| frames / rate.max(1) as u64 / 60;
        let (long, longest) = (minutes(dec.samples.len() as u64 / 2, dec.sample_rate), minutes(longest_frames(ram_bytes()), MODEL_RATE));
        if long > longest {
            return Err(format!("too long for stems on this computer: {long} minutes, and its memory is enough for {longest}"));
        }
        let source_rate = dec.sample_rate;
        let pcm = resample_stereo_parallel(&dec.samples, source_rate, MODEL_RATE)?;
        drop(dec);
        let frames = pcm.len() / 2;
        let decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.set_progress("separate", 0.05);
        if let Err(e) = sep.ensure(self) {
            // A runtime problem (weights, library, GPU), not this track's: show it on the service.
            let mut st = self.lock();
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
        let device = self.lock().worker.device.clone();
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
        self.lock().worker.state = "downloading".into();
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
            let mut st = svc.lock();
            st.worker.state = "starting".into();
        }
        let t0 = Instant::now();
        let (info, lib) = native::runtime_info()?;
        let model = native::Model::load(&weights)?;
        let mut st = svc.lock();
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
        let q = qos::current(); // [perflib] helper threads at the job's QoS (not inherited on macOS)
        let written: Vec<Result<(), String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = STORED
                .iter()
                .map(|k| {
                    let (l, r) = (stem(idx(k), 0), stem(idx(k), 1));
                    sc.spawn(move || {
                        qos::set(q);
                        write_flac(&dir.join(format!("{k}.flac")), l, r, scale as f32)
                    })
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

fn runner(weak: Weak<Service>) {
    qos::set_thread_io_throttle();
    let mut sep: Option<Box<dyn Separator>> = None;
    let mut id = 0u64;
    loop {
        let Some(s) = weak.upgrade() else { break };
        let path = {
            let mut st = s.lock();
            loop {
                // While paused (live mode), only on-demand jobs start.
                let pick = if st.paused || st.held {
                    st.queue.iter().position(|p| st.on_demand.contains(p))
                } else if st.queue.is_empty() {
                    None
                } else {
                    Some(0)
                };
                if let Some(i) = pick {
                    let p = st.queue.remove(i).unwrap();
                    let on_demand = st.on_demand.remove(&p);
                    // [perflib] A job a deck waits for runs at user-initiated, batch work at utility (both below the UI).
                    qos::set(if on_demand { qos::USER_INITIATED } else { qos::UTILITY });
                    st.running = Some((p.clone(), "decode".into(), 0.0, Instant::now()));
                    st.running_on_demand = on_demand;
                    st.cancel_running = false;
                    s.cancel_flag.store(0, Ordering::SeqCst);
                    break Some(p);
                }
                if st.unload_requested {
                    st.unload_requested = false;
                    if st.worker.state == "ready" {
                        st.worker.state = "stopped".into();
                        st.worker.pid = None;
                    }
                    drop(st);
                    if let Some(mut sp) = sep.take() {
                        sp.shutdown();
                    }
                    st = s.lock();
                    continue;
                }
                let (g, _) = s.cv.wait_timeout(st, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner());
                st = g;
                if Arc::strong_count(&s) <= 1 {
                    break None;
                }
            }
        };
        let Some(path) = path else { break };
        id += 1;
        let sp = sep.get_or_insert_with(|| (s.make)());
        let t0 = Instant::now();
        // A crash in one job is that track's error; the next job gets a new separator.
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run_job(sp.as_mut(), &path, id)));
        let crashed = res.is_err();
        let res = res.unwrap_or_else(|_| Err("the separation crashed on this track".into()));
        let loaded = !crashed && sp.loaded();
        if crashed {
            sep = None;
        }
        {
            let mut st = s.lock();
            st.running = None;
            st.running_on_demand = false;
            if st.unload_requested {
                st.unload_requested = false;
                if let Some(mut sp) = sep.take() {
                    drop(st);
                    sp.shutdown();
                    st = s.lock();
                }
                st.worker.state = "stopped".into();
                st.worker.pid = None;
            } else if !loaded && st.worker.state == "ready" {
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
                    st.bad.remove(&path);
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
    let q = qos::current(); // [perflib] decode at the caller's QoS (not inherited on macOS)
    let stems: Vec<Result<Vec<f32>, String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = STORED
            .iter()
            .map(|k| {
                let p = dir.join(format!("{k}.flac"));
                sc.spawn(move || -> Result<Vec<f32>, String> {
                    qos::set(q);
                    let d = decode_file(&p)?;
                    if d.damaged > 0.0 || d.sample_rate == meta.sample_rate && d.samples.len() as u64 / 2 != meta.frames {
                        return Err(format!("{k}.flac"));
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use perform_engine::OutputConfig;

    /// No model: silent stems; crashes on a track called "crash", and waits at one called "slow" until cancelled.
    struct Fake;
    impl Separator for Fake {
        fn ensure(&mut self, _: &Service) -> Result<(), String> {
            Ok(())
        }
        fn separate(&mut self, svc: &Service, pcm: Vec<f32>, dir: &Path, _: u64) -> Result<Separated, String> {
            let name = svc.lock().running.as_ref().unwrap().0.file_name().unwrap().to_string_lossy().into_owned();
            if name.contains("crash") {
                panic!("a crash in the separator");
            }
            let t0 = Instant::now();
            while name.contains("slow") && t0.elapsed() < Duration::from_millis(1500) {
                if svc.cancel_flag.load(Ordering::SeqCst) != 0 {
                    return Err("cancelled".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let quiet = vec![0.1f32; pcm.len() / 2];
            for k in STORED {
                write_flac(&dir.join(format!("{k}.flac")), &quiet, &quiet, 1.0)?;
            }
            Ok(Separated { model: "fake".into(), separate_ms: 0.0, encode_ms: 0.0, scale: 1.0, residual_db: 0.0, levels_db: BTreeMap::new() })
        }
        fn loaded(&self) -> bool {
            true
        }
    }

    struct Rig {
        dir: PathBuf,
        svc: Arc<Service>,
    }
    impl Rig {
        fn new(name: &str) -> Rig {
            let dir = std::env::temp_dir().join(format!("summit-stems-unit-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let cfg = Config { cache_dir: dir.join("cache"), models_dir: dir.join("models"), model: "fake".into() };
            Rig { svc: Service::start_with(cfg, || Box::new(Fake)), dir }
        }
        /// A second of a quiet tone.
        fn song(&self, name: &str) -> PathBuf {
            let p = self.dir.join(format!("{name}.flac"));
            let l: Vec<f32> = (0..44100).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
            write_flac(&p, &l, &l, 1.0).unwrap();
            p
        }
        fn until(&self, p: &Path, state: &str) -> TrackStatus {
            let t0 = Instant::now();
            loop {
                let s = self.svc.track_status(p);
                if s.state == state {
                    return s;
                }
                assert!(t0.elapsed() < Duration::from_secs(20), "still {} ({:?}), not {state}", s.state, s.error);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_crash_in_one_job_leaves_the_others_running() {
        let r = Rig::new("crash");
        let (bad, good) = (r.song("crash"), r.song("good"));
        r.svc.prepare(&bad, true).unwrap();
        assert!(r.until(&bad, "error").error.unwrap().contains("crashed"));
        r.svc.prepare(&good, true).unwrap();
        r.until(&good, "ready");
    }

    #[test]
    fn damaged_saved_stems_can_be_prepared_again() {
        let r = Rig::new("damaged");
        let song = r.song("song");
        r.svc.prepare(&song, true).unwrap();
        r.until(&song, "ready");
        r.svc.load_set(&song, 44100).unwrap();
        // Cut short on the disk.
        let f = r.svc.track_dir(&song).unwrap().join("drums.flac");
        let b = std::fs::read(&f).unwrap();
        std::fs::write(&f, &b[..b.len() / 2]).unwrap();
        assert!(r.svc.load_set(&song, 44100).is_err());
        assert!(r.until(&song, "error").error.unwrap().contains("damaged"));
        r.svc.prepare(&song, true).unwrap();
        r.until(&song, "ready");
        r.svc.load_set(&song, 44100).unwrap();
    }

    #[test]
    fn cancel_all_keeps_what_a_deck_waits_for() {
        let r = Rig::new("cancel");
        let e = Arc::new(Engine::new(OutputConfig::null(44100)).unwrap());
        let (busy, deck, batch) = (r.song("slow batch"), r.song("deck"), r.song("batch"));
        r.svc.prepare(&busy, false).unwrap();
        r.until(&busy, "running");
        r.svc.prepare(&batch, false).unwrap();
        let gen = e.load_with_gen(0, deck.to_str().unwrap(), None).unwrap();
        r.svc.want_on_deck(&e, 0, &deck, gen, true);
        assert_eq!(r.svc.track_status(&deck).state, "queued");
        r.svc.cancel(None);
        assert_eq!(r.until(&busy, "error").error.as_deref(), Some("cancelled"));
        assert_eq!(r.svc.track_status(&batch).state, "none");
        r.until(&deck, "ready");
        // One track by name is stopped even while it runs.
        r.svc.prepare(&busy, true).unwrap();
        r.until(&busy, "running");
        r.svc.cancel(Some(&busy));
        assert_eq!(r.until(&busy, "error").error.as_deref(), Some("cancelled"));
    }

    #[test]
    fn the_longest_track_follows_the_memory() {
        let minutes = |gb: u64| longest_frames(gb << 30) / MODEL_RATE as u64 / 60;
        assert_eq!((minutes(8), minutes(16), minutes(64)), (6, 13, 20));
        assert!(ram_bytes() > 1 << 30);
    }

    #[test]
    fn pause_and_hold_cancel_running_batch_job() {
        let r = Rig::new("hold-cancel");
        let batch = r.song("slow batch");
        r.svc.prepare(&batch, false).unwrap();
        r.until(&batch, "running");
        r.svc.set_held(true);
        assert_eq!(r.until(&batch, "error").error.as_deref(), Some("cancelled"));
        r.svc.set_held(false);
    }
}
