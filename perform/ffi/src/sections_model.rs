//! [secml] The section model for the analysis queue and the lighting analysis: `summit_ml::allin1` on a
//! track's four stems, behind `summit_analysis::sections_ml`'s provider. See perform/ml/SECTIONS_MODELS.md.
//!
//! Stems: the track's prepared stems when the stems cache has them (vocals / drums / bass FLACs; "other" is
//! the mix minus those, as on the deck), else a separation in memory on this module's own thread (the same
//! htdemucs as Perform's stems; nothing is written to the stems cache).
//!
//! `sections.model {}` → status for Settings; the `sections_algo` setting ("ml" | anything else) turns the
//! model pass on (`sections.set_algo {algo}` stores it and applies it at once).

use std::path::Path;
use std::sync::atomic::AtomicI32;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use summit_analysis::sections_ml::{self, ModelFrames};
use summit_analysis::PcmView;
use summit_ml::allin1;

pub const SETTING: &str = "sections_algo";

type Job = (Vec<f32>, mpsc::Sender<Result<Vec<f32>, String>>);

/// The separation thread: it owns the htdemucs model (MLX streams belong to the thread that made them).
fn separator() -> &'static Mutex<mpsc::Sender<Job>> {
    static TX: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("summit-sections-stems".into())
            .spawn(move || {
                let mut model: Option<perform_stems::native::Model> = None;
                for (pcm, reply) in rx {
                    let r = (|| {
                        if model.is_none() {
                            let w = perform_stems::Config::default().models_dir.join("htdemucs.safetensors");
                            if !w.is_file() {
                                return Err(format!("the stems model is not downloaded yet ({}): prepare stems for one track in Perform first", w.display()));
                            }
                            model = Some(perform_stems::native::Model::load(&w)?);
                        }
                        model.as_mut().unwrap().separate(&pcm, |_| {}, &AtomicI32::new(0))
                    })();
                    let _ = reply.send(r);
                }
            })
            .expect("thread");
        Mutex::new(tx)
    })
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
fn cached(path: &Path, mix: &[f32]) -> Option<[Vec<f32>; 4]> {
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

/// The model's frames for a track (the provider `summit_analysis::sections_ml` calls).
pub fn frames(path: &Path, pcm: PcmView<'_>) -> Result<ModelFrames, String> {
    if !allin1::available() {
        return Err(format!("the section model is not installed ({})", allin1::model_path().display()));
    }
    let t = Instant::now();
    let mix = stereo_441(pcm)?;
    let (stems, source) = match cached(path, &mix) {
        Some(s) => (s, "prepared stems"),
        None => {
            let n = mix.len() / 2;
            let (tx, rx) = mpsc::channel();
            separator().lock().unwrap().send((mix, tx)).map_err(|_| "the separation thread stopped".to_string())?;
            let out = rx.recv().map_err(|_| "the separation thread stopped".to_string())??;
            // htdemucs' sources are drums, bass, other, vocals (planar stereo); the model wants bass first
            let m = |k: usize| -> Vec<f32> { (0..n).map(|i| 0.5 * (out[k * 2 * n + i] + out[k * 2 * n + n + i])).collect() };
            ([m(1), m(0), m(2), m(3)], "separated for this analysis")
        }
    };
    let stems_ms = t.elapsed().as_secs_f64() * 1000.0;
    let (spec, n) = allin1::stem_spectrograms([&stems[0], &stems[1], &stems[2], &stems[3]]);
    let stems_db = allin1::stem_levels_db(&spec, n);
    let a = allin1::run_spec(&spec, n)?;
    Ok(ModelFrames {
        fps: allin1::FPS,
        boundary: a.section,
        function: a.function,
        stems_db,
        model: format!("All-In-One ({} fold{})", a.folds, if a.folds == 1 { "" } else { "s" }),
        stems_source: source.into(),
        stems_ms,
        model_ms: a.model_ms,
    })
}

/// Called once at `sc_open`: hand the provider to the analysis crate and apply the stored setting.
pub fn register(setting: &serde_json::Value) {
    sections_ml::set_provider(Some(Arc::new(frames)));
    // an explicit SUMMIT_SECTIONS_ALGO wins over the setting (development)
    if std::env::var_os("SUMMIT_SECTIONS_ALGO").is_none() {
        sections_ml::set_enabled(setting.as_str() == Some("ml"));
    }
}

/// `sections.model {}` → `{"algo": "ml" | "dsp", "active": "ml" | "dsp", "model_present", "model_path",
/// "folds", "stems_ready", "note"}`. `algo` is the setting; `active` is what a track analysed now gets (the
/// model only when it is on, installed, and the separator's weights are there).
pub fn status() -> serde_json::Value {
    let on = sections_ml::enabled();
    let present = allin1::available();
    let weights = perform_stems::Config::default().models_dir.join("htdemucs.safetensors").is_file();
    serde_json::json!({
        "algo": if on { "ml" } else { "dsp" },
        "active": if on && present && weights { "ml" } else { "dsp" },
        "model_present": present,
        "model_path": allin1::model_path().parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        "folds": allin1::folds().len(),
        "stems_ready": weights,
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

/// `sections.set_algo {algo: "ml" | "dsp"}`: store the setting and apply it now (tracks analysed from here on).
pub fn set_algo(core: &summit_core::Core, params: &str) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let algo = p.get("algo").and_then(serde_json::Value::as_str).ok_or("algo: missing")?;
    if algo != "ml" && algo != "dsp" {
        return Err(format!("algo: {algo:?} (ml | dsp)"));
    }
    core.db.write(|c| summit_core::compat::set_setting(c, SETTING, &serde_json::json!(algo))).map_err(|e| e.to_string())?;
    sections_ml::set_enabled(algo == "ml");
    Ok(status())
}
