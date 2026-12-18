//! The ONNX models, loaded lazily from `~/summit/models` (or `$SUMMIT_MODELS`) into ONNX Runtime sessions.
//!
//! Files (exported once by `perform/ml/tools/export_models.py`, a build-time script; nothing runs Python at run
//! time):
//! - `clap/clap_audio.onnx`, `clap/clap_text.onnx`, `clap/tokenizer.json` (laion/larger_clap_music_and_speech)
//! - `discogs-effnet-bsdynamic-1.onnx` (essentia.upf.edu)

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
    if !path.exists() {
        return Err(format!(
            "model missing: {} (run perform/ml/tools/export_models.py once to export it)",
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
        // no busy-waiting: CLAP and EffNet run side by side, and the app (playback, Perform) comes first
        .with_config_entry("session.intra_op.allow_spinning", "0")
        .map_err(e)?
        .with_config_entry("session.inter_op.allow_spinning", "0")
        .map_err(e)?;
    if ep == Ep::CoreMl {
        use ort::ep::coreml::{ComputeUnits, CoreML, ModelFormat};
        let cache = models_dir().join("cache").join("coreml");
        let _ = std::fs::create_dir_all(&cache);
        b = b
            .with_execution_providers([CoreML::default()
                .with_model_format(ModelFormat::MLProgram)
                .with_compute_units(ComputeUnits::CPUAndGPU)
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

macro_rules! lazy_model {
    ($name:ident, $path:expr, $ep:expr, $threads:expr) => {
        pub fn $name() -> Result<&'static Model, String> {
            static M: OnceLock<Result<Model, String>> = OnceLock::new();
            M.get_or_init(|| Model::load($path, ep_for($ep), $threads)).as_ref().map_err(|e| e.clone())
        }
    };
}

fn threads(default: usize) -> usize {
    std::env::var("SUMMIT_ML_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

lazy_model!(clap_audio, clap_audio_path(), Ep::Cpu, threads(4));
lazy_model!(clap_text, clap_text_path(), Ep::Cpu, threads(4));
lazy_model!(effnet, effnet_path(), Ep::Cpu, threads(4));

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
