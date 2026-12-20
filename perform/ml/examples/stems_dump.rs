//! Lab only: separate a track's stems into scratch files for offline evidence work (perform/SECTIONS_EVAL.md,
//! "song form"). Music files are only decoded; nothing is written beside them or into the app's stems cache.
//!
//!   cargo run --release -p summit_ml --example stems_dump -- LIST.tsv DIR
//!
//! LIST.tsv as `sections_cache`. Writes DIR/<key>.stems.f32: mono f32le at 22 050 Hz, the four stems one after
//! another (bass, drums, other, vocals), each `n` samples, and DIR/<key>.stems.json `{"n": n, "rate": 22050}`.

use std::path::Path;
use std::sync::atomic::AtomicI32;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: stems_dump LIST.tsv DIR");
        return;
    }
    let dir = Path::new(&args[1]);
    std::fs::create_dir_all(dir).expect("mkdir");
    let weights = summit_ml::models::models_dir().join("stems").join("htdemucs.safetensors");
    let mut stems = perform_stems::native::Model::load(&weights).expect("stems model");
    for line in std::fs::read_to_string(&args[0]).expect("list").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (Some(key), Some(path)) = (f.first(), f.iter().find(|x| x.starts_with('/'))) else { continue };
        let out = dir.join(format!("{key}.stems.f32"));
        if out.exists() {
            continue;
        }
        let r = (|| -> Result<usize, String> {
            let dec = perform_engine::track::decode_file(Path::new(path)).map_err(|e| format!("decode: {e:?}"))?;
            let pcm = perform_engine::track::resample_stereo_parallel(&dec.samples, dec.sample_rate, perform_stems::MODEL_RATE).map_err(|e| format!("resample: {e:?}"))?;
            let n = pcm.len() / 2;
            let o = stems.separate(&pcm, |_| {}, &AtomicI32::new(0))?;
            // htdemucs: drums, bass, other, vocals (planar stereo) -> bass, drums, other, vocals; mono, every 2nd sample
            // of a two-tap average (44.1 -> 22.05 kHz: lab quality)
            let m = n / 2;
            let mut bytes: Vec<u8> = Vec::with_capacity(4 * m * 4);
            for &k in &[1usize, 0, 2, 3] {
                for i in 0..m {
                    let a = 0.5 * (o[k * 2 * n + 2 * i] + o[k * 2 * n + n + 2 * i]);
                    let b = 0.5 * (o[k * 2 * n + 2 * i + 1] + o[k * 2 * n + n + 2 * i + 1]);
                    bytes.extend_from_slice(&(0.5 * (a + b)).to_le_bytes());
                }
            }
            std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{key}.stems.json")), format!("{{\"n\": {m}, \"rate\": {}}}", perform_stems::MODEL_RATE / 2)).map_err(|e| e.to_string())?;
            Ok(m)
        })();
        match r {
            Ok(m) => println!("{key}: {m} samples per stem"),
            Err(e) => eprintln!("{key}: {e}"),
        }
    }
}
