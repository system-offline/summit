//! The ONNX models, loaded lazily from `~/summit/models` (or `$SUMMIT_MODELS`) into ONNX Runtime sessions.
//!
//! Files (exported once by `perform/ml/tools/export_models.py`, a build-time script; nothing runs Python at run
//! time):
//! - `clap/clap_audio.onnx`, `clap/clap_text.onnx`, `clap/tokenizer.json` (laion/larger_clap_music_and_speech)
//! - `discogs-effnet-bsdynamic-1.onnx` (essentia.upf.edu)
//! - `beat_this_small0.onnx` (Beat This!, CPJKU; `export_models.py beat_this`), see `beat_this`

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;

use crate::dsp::{CLAP_FRAMES, CLAP_MELS, EFFNET_MELS, EFFNET_PATCH};

pub const CLAP_MODEL: &str = "laion/larger_clap_music_and_speech";
pub const EFFNET_MODEL: &str = "discogs-effnet-bsdynamic-1";

pub fn models_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("SUMMIT_MODELS") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("summit").join("models")
}

pub fn clap_audio_path() -> PathBuf {
    models_dir().join("clap").join("clap_audio.onnx")
}
pub fn clap_text_path() -> PathBuf {
    models_dir().join("clap").join("clap_text.onnx")
}
pub fn tokenizer_path() -> PathBuf {
    models_dir().join("clap").join("tokenizer.json")
}
pub fn effnet_path() -> PathBuf {
    models_dir().join(format!("{EFFNET_MODEL}.onnx"))
}

/// Which execution provider runs a model. `SUMMIT_ML_EP=cpu|coreml` overrides the per-model default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ep {
    Cpu,
    CoreMl,
}

fn ep_for(default: Ep) -> Ep {
    match std::env::var("SUMMIT_ML_EP").as_deref() {
        Ok("cpu") => Ep::Cpu,
        Ok("coreml") => Ep::CoreMl,
        _ => default,
    }
}

fn env() -> Result<&'static ort::environment::Environment, String> {
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| ort::init().with_name("summit-ml").build().map_err(|e| e.to_string())).as_ref().map_err(|e| e.clone())
}

fn session(path: &Path, ep: Ep, threads: usize) -> Result<Session, String> {
    session_with(path, ep, threads, ort::ep::coreml::ComputeUnits::CPUAndGPU)
}

/// [perflib] ONNX Runtime's intra-op pool threads, created at a set QoS. Without this they are plain pthreads at
/// QOS_CLASS_DEFAULT (QoS is not inherited on macOS), i.e. 4 threads per model competing with the UI.
struct QosThreads(u32);

impl ort::environment::ThreadManager for QosThreads {
    type Thread = std::thread::JoinHandle<()>;
    fn create(&self, work: impl FnOnce() + Send + 'static) -> ort::Result<Self::Thread> {
        let q = self.0;
        std::thread::Builder::new()
            .name("summit-ml-ort".into())
            .spawn(move || {
                crate::qos::set(q);
                work()
            })
            .map_err(|e| ort::Error::new(e.to_string()))
    }
    fn join(thread: Self::Thread) -> ort::Result<()> {
        let _ = thread.join();
        Ok(())
    }
}

/// The QoS of a model's pool threads: the vibe-search text model answers a person (user-initiated); every analysis
/// model runs at utility (below the UI; the audio threads are real-time and unaffected either way).
fn qos_for(path: &Path) -> u32 {
    if path == clap_text_path() { crate::qos::USER_INITIATED } else { crate::qos::UTILITY }
}

fn session_with(path: &Path, ep: Ep, threads: usize, units: ort::ep::coreml::ComputeUnits) -> Result<Session, String> {
    if !path.exists() {
        return Err(format!(
            "model missing: {} (export it once: perform/ml/tools/export_models.py; see perform/ml/ML.md)",
            path.display()
        ));
    }
    let e = |e: ort::Error<_>| e.to_string();
    let mut b = Session::builder(env()?)
        .map_err(|e| e.to_string())?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(e)?
        .with_intra_threads(threads)
        .map_err(e)?
        .with_thread_manager(QosThreads(qos_for(path)))
        .map_err(e)?
        // no busy-waiting: CLAP and EffNet run side by side, and the app (playback, Perform) comes first
        .with_config_entry("session.intra_op.allow_spinning", "0")
        .map_err(e)?
        .with_config_entry("session.inter_op.allow_spinning", "0")
        .map_err(e)?;
    // [memory] No memory pool: ONNX Runtime's grows in powers of two to fit the longest song and is never given
    // back. The 8 section models alone held 4 GB after a few songs and 16 GB overnight. Now memory goes back
    // to the system as each step of a run finishes.
    b = b
        .with_memory_pattern(false)
        .map_err(e)?
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(e)?;
    if ep == Ep::CoreMl {
        use ort::ep::coreml::{CoreML, ModelFormat};
        let cache = models_dir().join("cache").join("coreml");
        let _ = std::fs::create_dir_all(&cache);
        b = b
            .with_execution_providers([CoreML::default()
                .with_model_format(ModelFormat::MLProgram)
                .with_compute_units(units)
                .with_model_cache_dir(cache.to_string_lossy())
                .build()])
            .map_err(e)?;
    }
    b.commit_from_file(path).map_err(|e| e.to_string())
}

pub struct Model {
    pub ep: Ep,
    session: Mutex<Session>,
}

impl Model {
    fn load(path: PathBuf, ep: Ep, threads: usize) -> Result<Model, String> {
        Ok(Model { ep, session: Mutex::new(session(&path, ep, threads)?) })
    }
}

fn clap_audio_slot() -> &'static Mutex<Option<std::sync::Arc<Model>>> {
    static M: OnceLock<Mutex<Option<std::sync::Arc<Model>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(None))
}

fn clap_text_slot() -> &'static Mutex<Option<std::sync::Arc<Model>>> {
    static M: OnceLock<Mutex<Option<std::sync::Arc<Model>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(None))
}

fn effnet_slot() -> &'static Mutex<Option<std::sync::Arc<Model>>> {
    static M: OnceLock<Mutex<Option<std::sync::Arc<Model>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(None))
}

fn load_slot(
    slot: &Mutex<Option<std::sync::Arc<Model>>>,
    path: PathBuf,
    ep: Ep,
    threads: usize,
) -> Result<std::sync::Arc<Model>, String> {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = guard.as_ref() {
        return Ok(m.clone());
    }
    let m = std::sync::Arc::new(Model::load(path, ep_for(ep), threads)?);
    *guard = Some(m.clone());
    Ok(m)
}

pub fn clap_audio() -> Result<std::sync::Arc<Model>, String> {
    load_slot(clap_audio_slot(), clap_audio_path(), Ep::Cpu, threads(4))
}

pub fn clap_text() -> Result<std::sync::Arc<Model>, String> {
    load_slot(clap_text_slot(), clap_text_path(), Ep::Cpu, threads(4))
}

pub fn effnet() -> Result<std::sync::Arc<Model>, String> {
    load_slot(effnet_slot(), effnet_path(), Ep::Cpu, threads(4))
}

fn threads(default: usize) -> usize {
    std::env::var("SUMMIT_ML_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// Drops all cached ONNX model sessions so memory pressure trims can reclaim gigabytes of weights.
/// Models reload lazily on next inference call.
pub fn unload_all() {
    *clap_audio_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    *clap_text_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    *effnet_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    beat_this_map().lock().unwrap_or_else(|e| e.into_inner()).clear();
    allin1_map().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
pub fn loaded_counts() -> (usize, usize, usize, usize, usize) {
    (
        usize::from(clap_audio_slot().lock().unwrap_or_else(|e| e.into_inner()).is_some()),
        usize::from(clap_text_slot().lock().unwrap_or_else(|e| e.into_inner()).is_some()),
        usize::from(effnet_slot().lock().unwrap_or_else(|e| e.into_inner()).is_some()),
        beat_this_map().lock().unwrap_or_else(|e| e.into_inner()).len(),
        allin1_map().lock().unwrap_or_else(|e| e.into_inner()).len(),
    )
}

/// Unnormalised CLAP audio embeddings (B × 512) for B log-mel windows (each 1001 × 64).
pub fn run_clap_audio(mels: &[Vec<f32>]) -> Result<Vec<Vec<f32>>, String> {
    let m = clap_audio()?;
    let b = mels.len();
    let mut data = Vec::with_capacity(b * CLAP_FRAMES * CLAP_MELS);
    for x in mels {
        data.extend_from_slice(x);
    }
    let t = Tensor::from_array(([b, 1, CLAP_FRAMES, CLAP_MELS], data)).map_err(|e| e.to_string())?;
    let mut s = m.session.lock().unwrap();
    let out = s.run(ort::inputs!["input_features" => t]).map_err(|e| e.to_string())?;
    let (shape, v) = out["embeds"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    let d = shape[1] as usize;
    Ok(v.chunks_exact(d).map(|c| c.to_vec()).collect())
}

/// Unnormalised CLAP text embeddings (B × 512) for tokenised texts (ids, attention mask), padded to one length.
pub fn run_clap_text(ids: &[i64], mask: &[i64], b: usize, l: usize) -> Result<Vec<Vec<f32>>, String> {
    let m = clap_text()?;
    let ti = Tensor::from_array(([b, l], ids.to_vec())).map_err(|e| e.to_string())?;
    let tm = Tensor::from_array(([b, l], mask.to_vec())).map_err(|e| e.to_string())?;
    let mut s = m.session.lock().unwrap();
    let out = s.run(ort::inputs!["input_ids" => ti, "attention_mask" => tm]).map_err(|e| e.to_string())?;
    let (shape, v) = out["embeds"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    let d = shape[1] as usize;
    Ok(v.chunks_exact(d).map(|c| c.to_vec()).collect())
}

/// Discogs-EffNet embeddings per patch (B × 1280) for B patches of 128 × 96.
pub fn run_effnet(patches: &[f32], b: usize) -> Result<Vec<Vec<f32>>, String> {
    let m = effnet()?;
    let t = Tensor::from_array(([b, EFFNET_PATCH, EFFNET_MELS], patches.to_vec())).map_err(|e| e.to_string())?;
    let mut s = m.session.lock().unwrap();
    let out = s.run(ort::inputs!["melspectrogram" => t]).map_err(|e| e.to_string())?;
    // outputs: activations (styles, unused) and embeddings
    let (shape, v) = out["embeddings"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    let d = shape[shape.len() - 1] as usize;
    Ok(v.chunks_exact(d).map(|c| c.to_vec()).collect())
}

// ---------------------------------------------------------------------------------------------- Beat This!

pub const BEAT_THIS_MODEL: &str = "beat_this_small0";
/// The exported graph has a fixed input of [1, 1500, 128] (30 s of log-mel at 50 fps).
pub const BEAT_THIS_FRAMES: usize = 1500;
pub const BEAT_THIS_MELS: usize = 128;

pub fn beat_this_path() -> PathBuf {
    models_dir().join(format!("{BEAT_THIS_MODEL}.onnx"))
}

/// CoreML compute units for Beat This when nothing is said (cache code, units); see ML.md for the measurement.
const BEAT_THIS_COREML_UNITS: (u8, ort::ep::coreml::ComputeUnits) = (4, ort::ep::coreml::ComputeUnits::CPUAndGPU);

fn beat_this_map() -> &'static Mutex<std::collections::HashMap<(u8, usize), std::sync::Arc<Model>>> {
    static M: OnceLock<Mutex<std::collections::HashMap<(u8, usize), std::sync::Arc<Model>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The Beat This session for an execution provider and intra-op thread count (loaded once per combination;
/// the app only ever asks for one). `SUMMIT_BT_COREML_UNITS=all|ane|gpu|cpu` picks CoreML's compute units
/// (read at each call, so a measurement can compare them in one process).
pub fn beat_this(ep: Ep, threads: usize) -> Result<std::sync::Arc<Model>, String> {
    use std::sync::Arc;
    use ort::ep::coreml::ComputeUnits;
    let (code, units) = match (ep, std::env::var("SUMMIT_BT_COREML_UNITS").as_deref()) {
        (Ep::Cpu, _) => (0, ComputeUnits::CPUOnly),
        (_, Ok("all")) => (1, ComputeUnits::All),
        (_, Ok("ane")) => (2, ComputeUnits::CPUAndNeuralEngine),
        (_, Ok("cpu")) => (3, ComputeUnits::CPUOnly),
        (_, Ok("gpu")) => (4, ComputeUnits::CPUAndGPU),
        _ => BEAT_THIS_COREML_UNITS,
    };
    load_once(beat_this_map(), (code, threads), || {
        let s = session_with(&beat_this_path(), ep, threads, units).map_err(|e| format!("{LOAD_FAILED}{e}"))?;
        Ok(Arc::new(Model { ep, session: Mutex::new(s) }))
    })
}

/// How [`beat_this`]'s error starts when the model itself didn't load (as opposed to a song it failed on).
pub const LOAD_FAILED: &str = "load: ";

/// The value kept under `key`, made by `load` the first time. A failure is not kept: the next call tries again, so
/// one bad moment (a busy GPU, a disk hiccup) doesn't last until the app is restarted.
fn load_once<K: Eq + std::hash::Hash, T: Clone>(map: &Mutex<std::collections::HashMap<K, T>>, key: K, load: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = map.get(&key) {
        return Ok(m.clone());
    }
    let m = load()?;
    map.insert(key, m.clone());
    Ok(m)
}

/// Beat and downbeat logits (1500 each) for one log-mel chunk of 1500 × 128.
pub fn run_beat_this(m: &Model, spect: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
    if spect.len() != BEAT_THIS_FRAMES * BEAT_THIS_MELS {
        return Err(format!("beat_this: chunk of {} values, expected {}", spect.len(), BEAT_THIS_FRAMES * BEAT_THIS_MELS));
    }
    let t = Tensor::from_array(([1, BEAT_THIS_FRAMES, BEAT_THIS_MELS], spect.to_vec())).map_err(|e| e.to_string())?;
    let mut s = m.session.lock().unwrap();
    let out = s.run(ort::inputs!["spect" => t]).map_err(|e| e.to_string())?;
    let (_, b) = out["beat"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    let (_, d) = out["downbeat"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    Ok((b.to_vec(), d.to_vec()))
}

// ---------------------------------------------------------------------------------------------- All-In-One

pub const ALLIN1_FOLDS: usize = 8;

/// `<models>/allin1`: one graph per fold, `harmonix-fold<N>.onnx`.
pub fn allin1_dir() -> PathBuf {
    models_dir().join("allin1")
}

pub fn allin1_fold_path(fold: usize) -> PathBuf {
    allin1_dir().join(format!("harmonix-fold{fold}.onnx"))
}

/// The folds whose files are installed.
pub fn allin1_folds_present() -> Vec<usize> {
    (0..ALLIN1_FOLDS).filter(|&i| allin1_fold_path(i).exists()).collect()
}

/// Raw logits of the structure model: beat, downbeat, section (`frames` each) and function (`frames × 10`).
#[derive(Clone, Debug, Default)]
pub struct Allin1Logits {
    pub beat: Vec<f32>,
    pub downbeat: Vec<f32>,
    pub section: Vec<f32>,
    pub function: Vec<f32>,
}

fn allin1_map() -> &'static Mutex<std::collections::HashMap<(usize, usize), std::sync::Arc<Model>>> {
    static M: OnceLock<Mutex<std::collections::HashMap<(usize, usize), std::sync::Arc<Model>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// One fold's session (loaded once per fold and thread count).
fn allin1_fold(fold: usize, threads: usize) -> Result<std::sync::Arc<Model>, String> {
    use std::sync::Arc;
    load_once(allin1_map(), (fold, threads), || {
        let s = session(&allin1_fold_path(fold), Ep::Cpu, threads)?;
        Ok(Arc::new(Model { ep: Ep::Cpu, session: Mutex::new(s) }))
    })
}

fn run_allin1_fold(fold: usize, threads: usize, spec: &[f32], frames: usize) -> Result<Allin1Logits, String> {
    let m = allin1_fold(fold, threads)?;
    let t = Tensor::from_array(([1usize, 4, frames, 81], spec.to_vec())).map_err(|e| e.to_string())?;
    let mut s = m.session.lock().unwrap();
    let out = s.run(ort::inputs!["spec" => t]).map_err(|e| e.to_string())?;
    let get = |name: &str| -> Result<Vec<f32>, String> { Ok(out[name].try_extract_tensor::<f32>().map_err(|e| e.to_string())?.1.to_vec()) };
    Ok(Allin1Logits { beat: get("beat")?, downbeat: get("downbeat")?, section: get("section")?, function: get("function")? })
}

/// The structure model on `4 × frames × 81` log-filtered stem spectrograms (bass, drums, other, vocals): the
/// mean logits of `folds`, run side by side (`parallel` at a time, each with `threads` intra-op threads).
pub fn run_allin1(folds: &[usize], parallel: usize, threads: usize, spec: &[f32], frames: usize) -> Result<Allin1Logits, String> {
    if spec.len() != 4 * frames * 81 {
        return Err(format!("allin1: {} values for {frames} frames", spec.len()));
    }
    if folds.is_empty() {
        return Err(format!("model missing: {} (export it once: perform/ml/tools/sections/export_allin1.py)", allin1_fold_path(0).display()));
    }
    let mut sum = Allin1Logits::default();
    for group in folds.chunks(parallel.max(1)) {
        let q = crate::qos::current(); // [r35] not inherited on macOS
        let outs: Vec<Result<Allin1Logits, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = group
                .iter()
                .map(|&f| {
                    sc.spawn(move || {
                        crate::qos::set(q);
                        run_allin1_fold(f, threads, spec, frames)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("allin1: fold panicked".into()))).collect()
        });
        for o in outs {
            let o = o?;
            let add = |a: &mut Vec<f32>, b: &[f32]| {
                if a.is_empty() {
                    a.extend_from_slice(b);
                } else {
                    a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
                }
            };
            add(&mut sum.beat, &o.beat);
            add(&mut sum.downbeat, &o.downbeat);
            add(&mut sum.section, &o.section);
            add(&mut sum.function, &o.function);
        }
    }
    let k = 1.0 / folds.len() as f32;
    for v in [&mut sum.beat, &mut sum.downbeat, &mut sum.section, &mut sum.function] {
        v.iter_mut().for_each(|x| *x *= k);
    }
    Ok(sum)
}

/// `SUMMIT_ML_EP` / `SUMMIT_ML_THREADS` applied to a model's defaults (for modules with their own session cache).
pub fn resolve(default_ep: Ep, default_threads: usize) -> (Ep, usize) {
    (ep_for(default_ep), threads(default_threads))
}

#[cfg(test)]
mod load_tests {
    #[test]
    fn a_model_that_failed_once_is_tried_again() {
        let map = std::sync::Mutex::new(std::collections::HashMap::new());
        assert!(super::load_once::<u8, u8>(&map, 1, || Err("busy".into())).is_err());
        assert_eq!(super::load_once(&map, 1, || Ok(7u8)), Ok(7));
        assert_eq!(super::load_once(&map, 1, || Err("not asked again".into())), Ok(7));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod qos_tests {
    use ort::environment::ThreadManager;

    /// [perflib] ONNX Runtime pool threads come up at the QoS asked for, not at DEFAULT.
    #[test]
    fn ort_pool_threads_get_their_qos() {
        for q in [crate::qos::UTILITY, crate::qos::USER_INITIATED] {
            let (tx, rx) = std::sync::mpsc::channel();
            let t = super::QosThreads(q).create(move || tx.send(crate::qos::current()).unwrap()).unwrap();
            <super::QosThreads as ThreadManager>::join(t).unwrap();
            assert_eq!(rx.recv().unwrap(), q);
        }
        assert_eq!(super::qos_for(&super::clap_text_path()), crate::qos::USER_INITIATED);
        assert_eq!(super::qos_for(&super::effnet_path()), crate::qos::UTILITY);
    }

    #[test]
    fn unload_all_clears_all_model_caches() {
        super::unload_all();
        assert_eq!(super::loaded_counts(), (0, 0, 0, 0, 0));
    }
}
