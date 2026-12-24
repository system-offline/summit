//! Per-track audio embeddings, as `analyze.py` computed them:
//! - **clap**: the mean of the unit-normalised CLAP embeddings of up to 6 ten-second windows (15–85 % of the
//!   track), renormalised; plus each window's vector and offset (`embedding_windows`), and the window closest to
//!   the mean (the audition point).
//! - **effnet**: the mean of Discogs-EffNet's per-patch embeddings (not normalised, like the stored ones).

use crate::dsp;
use crate::models;

pub struct ClapResult {
    pub mean: Vec<f32>,
    /// (offset seconds, unit vector) per window
    pub windows: Vec<(f64, Vec<f32>)>,
    /// offset (s) of the window most like the mean
    pub audition_s: f64,
    pub timings: Timings,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Timings {
    pub prep_ms: f64,
    pub model_ms: f64,
}

/// Mono 48 kHz → CLAP.
pub fn clap(pcm48: &[f32]) -> Result<ClapResult, String> {
    let t0 = std::time::Instant::now();
    let starts = dsp::window_starts(pcm48.len());
    let q = crate::qos::current(); // [r35] not inherited on macOS
    let mels: Vec<Vec<f32>> = std::thread::scope(|s| {
        let hs: Vec<_> = starts
            .iter()
            .map(|&st| {
                s.spawn(move || {
                    crate::qos::set(q);
                    dsp::clap_logmel(&dsp::window(pcm48, st))
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let prep = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = std::time::Instant::now();
    let mut embs = models::run_clap_audio(&mels)?;
    let model_ms = t1.elapsed().as_secs_f64() * 1e3;
    for e in embs.iter_mut() {
        dsp::l2_normalize(e);
    }
    let d = embs[0].len();
    let mut mean = vec![0f32; d];
    for e in &embs {
        for (m, v) in mean.iter_mut().zip(e) {
            *m += v / embs.len() as f32;
        }
    }
    dsp::l2_normalize(&mut mean);
    let best = embs
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e.iter().zip(&mean).map(|(a, b)| a * b).sum::<f32>()))
        .fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a })
        .0;
    let offsets: Vec<f64> = starts.iter().map(|&s| s as f64 / dsp::CLAP_SR as f64).collect();
    Ok(ClapResult {
        audition_s: offsets[best],
        windows: offsets.into_iter().zip(embs).collect(),
        mean,
        timings: Timings { prep_ms: prep, model_ms },
    })
}

/// Mono 16 kHz → EffNet mean embedding (1280).
pub fn effnet(pcm16: &[f32]) -> Result<(Vec<f32>, Timings), String> {
    effnet_until(pcm16, &|| false)
}

fn effnet_until(pcm16: &[f32], cancelled: &(dyn Fn() -> bool + Sync)) -> Result<(Vec<f32>, Timings), String> {
    let t0 = std::time::Instant::now();
    let mel = dsp::effnet_mel(pcm16);
    let (b, patches) = dsp::effnet_patches(&mel);
    let prep = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = std::time::Instant::now();
    // bounded batches (a 12-minute track is ~190 patches)
    let per = dsp::EFFNET_PATCH * dsp::EFFNET_MELS;
    let mut sum: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < b {
        if cancelled() {
            return Err("cancelled".into());
        }
        let n = (b - i).min(64);
        let out = models::run_effnet(&patches[i * per..(i + n) * per], n)?;
        if sum.is_empty() {
            sum = vec![0.0; out[0].len()];
        }
        for e in out {
            for (s, v) in sum.iter_mut().zip(e) {
                *s += v as f64;
            }
        }
        i += n;
    }
    let mean = sum.iter().map(|s| (*s / b as f64) as f32).collect();
    Ok((mean, Timings { prep_ms: prep, model_ms: t1.elapsed().as_secs_f64() * 1e3 }))
}

/// Both, from interleaved PCM at any rate (what the job queue hands an analyzer).
pub struct TrackEmbeddings {
    pub clap: ClapResult,
    pub effnet: Vec<f32>,
    pub decode_ms: f64,
    pub resample_ms: f64,
    pub effnet_timings: Timings,
}

pub fn mono48_16(samples: &[f32], rate: u32, channels: u16) -> Result<(Vec<f32>, Vec<f32>), String> {
    let m = dsp::mono(samples, channels);
    let x48 = dsp::resample(&m, rate, dsp::CLAP_SR)?;
    let x16 = dsp::resample(&x48, dsp::CLAP_SR, dsp::EFFNET_SR)?;
    Ok((x48, x16))
}

pub fn track(samples: &[f32], rate: u32, channels: u16) -> Result<TrackEmbeddings, String> {
    track_until(samples, rate, channels, &|| false)
}

/// [`track`], giving up with an error between its stages and model batches once `cancelled` says so (a deck
/// started playing).
pub fn track_until(samples: &[f32], rate: u32, channels: u16, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<TrackEmbeddings, String> {
    let t0 = std::time::Instant::now();
    let (x48, x16) = mono48_16(samples, rate, channels)?;
    let resample_ms = t0.elapsed().as_secs_f64() * 1e3;
    if cancelled() {
        return Err("cancelled".into());
    }
    let q = crate::qos::current(); // [r35]
    let (c, e) = std::thread::scope(|s| {
        let h = s.spawn(|| {
            crate::qos::set(q);
            effnet_until(&x16, cancelled)
        });
        let c = clap(&x48);
        (c, h.join().unwrap_or_else(|_| Err("effnet panicked".into())))
    });
    let (effnet, effnet_timings) = e?;
    Ok(TrackEmbeddings { clap: c?, effnet, decode_ms: 0.0, resample_ms, effnet_timings })
}
