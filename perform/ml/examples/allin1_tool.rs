//! Dev harness for the structure model (perform/ml/SECTIONS_MODELS.md). Music files are only read; everything
//! written goes to the directory you name.
//!
//!   cargo run --release -p summit_ml --example allin1_tool -- sep FILE DIR [--wav]
//!       decode FILE (engine decoder, 44.1 kHz), separate it with Summit's htdemucs, write DIR/spec.f32
//!       (the model's input, 4 × frames × 81) and DIR/meta.json (timings); with --wav also the four stems as
//!       16-bit stereo WAV (what `demucs.separate` writes: the reference's input for the parity check)
//!   cargo run --release -p summit_ml --example allin1_tool -- wav DIR
//!       spectrograms + model from DIR/{bass,drums,other,vocals}.wav exactly as the reference reads them
//!       (channels averaged in int16); writes DIR/rs_spec.f32, DIR/rs_act.f32 (frames × 13: beat, downbeat,
//!       section, 10 functions) and DIR/rs_segments.json (the reference decoding)
//!   cargo run --release -p summit_ml --example allin1_tool -- act DIR
//!       the model on DIR/spec.f32; writes DIR/act.f32 and prints the reference decoding and timings

use std::path::Path;
use std::sync::atomic::AtomicI32;
use std::time::Instant;

use summit_ml::allin1::{self, Activations, BANDS, N_LABELS, STEMS, STEM_NAMES};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("sep") => sep(Path::new(&args[1]), Path::new(&args[2]), args.iter().any(|a| a == "--wav")),
        Some("wav") => wav(Path::new(&args[1])),
        Some("act") => act(Path::new(&args[1])),
        _ => eprintln!("usage: allin1_tool sep FILE DIR [--wav] | wav DIR | act DIR"),
    }
}

fn write_f32(p: &Path, v: &[f32]) {
    let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    std::fs::write(p, bytes).expect("write");
}

fn read_f32(p: &Path) -> Vec<f32> {
    std::fs::read(p).expect("read").chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// htdemucs' sources are drums, bass, other, vocals; the model wants bass, drums, other, vocals.
const FROM_NATIVE: [usize; STEMS] = [1, 0, 2, 3];

/// Decode + separate: the four stems as planar stereo `[stem][channel][frame]` in the model's order, and
/// (decode ms, separate ms).
pub fn separate(file: &Path) -> Result<(Vec<Vec<f32>>, usize, f64, f64), String> {
    let t = Instant::now();
    let dec = perform_engine::track::decode_file(file).map_err(|e| format!("decode: {e:?}"))?;
    let pcm = perform_engine::track::resample_stereo_parallel(&dec.samples, dec.sample_rate, perform_stems::MODEL_RATE).map_err(|e| format!("resample: {e:?}"))?;
    let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
    let frames = pcm.len() / 2;
    let t = Instant::now();
    let weights = summit_ml::models::models_dir().join("stems").join("htdemucs.safetensors");
    let mut model = perform_stems::native::Model::load(&weights)?;
    let out = model.separate(&pcm, |_| {}, &AtomicI32::new(0))?;
    let sep_ms = t.elapsed().as_secs_f64() * 1000.0;
    let stems = FROM_NATIVE.iter().map(|&k| out[k * 2 * frames..(k + 1) * 2 * frames].to_vec()).collect();
    Ok((stems, frames, decode_ms, sep_ms))
}

fn mono(planar: &[f32], frames: usize) -> Vec<f32> {
    (0..frames).map(|i| 0.5 * (planar[i] + planar[frames + i])).collect()
}

fn write_wav(p: &Path, planar: &[f32], frames: usize) {
    let mut b = Vec::with_capacity(44 + frames * 4);
    let data = (frames * 4) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&44_100u32.to_le_bytes());
    b.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for i in 0..frames {
        for c in 0..2 {
            let v = (planar[c * frames + i] * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(p, b).expect("write wav");
}

/// 16-bit stereo WAV → mono as madmom's `Signal(num_channels=1)`: the channels' mean, truncated to int16,
/// here scaled to ±1 (madmom scales the window by 1/32768 instead).
fn read_wav_mono(p: &Path) -> Vec<f32> {
    let b = std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let mut i = 12;
    let (mut channels, mut data) = (2usize, &b[0..0]);
    while i + 8 <= b.len() {
        let n = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let body = &b[i + 8..(i + 8 + n).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " => {
                channels = u16::from_le_bytes([body[2], body[3]]) as usize;
                assert_eq!(u16::from_le_bytes([body[14], body[15]]), 16, "16-bit WAV expected");
            }
            b"data" => data = body,
            _ => {}
        }
        i += 8 + n + (n & 1);
    }
    data.chunks_exact(2 * channels)
        .map(|f| {
            let sum: f64 = (0..channels).map(|c| i16::from_le_bytes([f[2 * c], f[2 * c + 1]]) as f64).sum();
            ((sum / channels as f64) as i16) as f32 / 32768.0
        })
        .collect()
}

fn sep(file: &Path, dir: &Path, wavs: bool) {
    std::fs::create_dir_all(dir).expect("mkdir");
    let (stems, frames, decode_ms, sep_ms) = separate(file).expect("separate");
    let t = Instant::now();
    let monos: Vec<Vec<f32>> = stems.iter().map(|s| mono(s, frames)).collect();
    let (spec, n) = allin1::stem_spectrograms([&monos[0], &monos[1], &monos[2], &monos[3]]);
    let spec_ms = t.elapsed().as_secs_f64() * 1000.0;
    write_f32(&dir.join("spec.f32"), &spec);
    if wavs {
        for (k, name) in STEM_NAMES.iter().enumerate() {
            write_wav(&dir.join(format!("{name}.wav")), &stems[k], frames);
        }
    }
    let meta = serde_json::json!({"file": file, "frames": n, "samples": frames, "decode_ms": decode_ms, "separate_ms": sep_ms, "spec_ms": spec_ms});
    std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(&meta).unwrap()).expect("meta");
    println!("{}: {n} frames; decode {:.2} s, separate {:.2} s, spectrograms {:.2} s", file.display(), decode_ms / 1e3, sep_ms / 1e3, spec_ms / 1e3);
}

fn dump(dir: &Path, prefix: &str, a: &Activations) {
    let mut v = Vec::with_capacity(a.frames * (3 + N_LABELS));
    for f in 0..a.frames {
        v.extend_from_slice(&[a.beat[f], a.downbeat[f], a.section[f]]);
        v.extend_from_slice(a.function_at(f));
    }
    write_f32(&dir.join(format!("{prefix}act.f32")), &v);
    let segs: Vec<_> = allin1::reference_segments(a).iter().map(|s| serde_json::json!({"start": s.start, "end": s.end, "label": s.label})).collect();
    std::fs::write(dir.join(format!("{prefix}segments.json")), serde_json::to_string_pretty(&segs).unwrap()).expect("write");
    for s in allin1::reference_segments(a) {
        println!("  {:7.2} – {:7.2}  {}", s.start, s.end, s.label);
    }
    println!("{} frames ({:.1} s): spectrograms {:.2} s, model {:.2} s ({} folds)", a.frames, a.frames as f64 / 100.0, a.front_ms / 1e3, a.model_ms / 1e3, a.folds);
}

fn wav(dir: &Path) {
    let monos: Vec<Vec<f32>> = STEM_NAMES.iter().map(|n| read_wav_mono(&dir.join(format!("{n}.wav")))).collect();
    let t = Instant::now();
    let (spec, frames) = allin1::stem_spectrograms([&monos[0], &monos[1], &monos[2], &monos[3]]);
    let front = t.elapsed().as_secs_f64() * 1000.0;
    write_f32(&dir.join("rs_spec.f32"), &spec);
    let mut a = allin1::run_spec(&spec, frames).expect("model");
    a.front_ms = front;
    dump(dir, "rs_", &a);
}

fn act(dir: &Path) {
    let spec = read_f32(&dir.join("spec.f32"));
    let frames = spec.len() / (STEMS * BANDS);
    let a = allin1::run_spec(&spec, frames).expect("model");
    dump(dir, "", &a);
    // warm timing
    let t = Instant::now();
    allin1::run_spec(&spec, frames).expect("model");
    println!("warm model run: {:.2} s", t.elapsed().as_secs_f64());
}
