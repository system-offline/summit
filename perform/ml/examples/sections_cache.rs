//! Lab cache of the structure model's output, for comparing section decoders without running the separator
//! and the model again (perform/SECTIONS_EVAL.md, "auto"). Music files are only decoded.
//!
//!   cargo run --release -p summit_ml --example sections_cache -- LIST.tsv DIR [--folds2]
//!
//! LIST.tsv: the key in the first column, the file path in the first column that starts with `/`. Writes
//! DIR/<key>.mf (`ModelFrames::to_bytes`, all installed folds), with `--folds2` also DIR/<key>.f2.mf (the first
//! two folds), and appends `key<TAB>seconds<TAB>decode_ms<TAB>separate_ms<TAB>model_ms<TAB>model2_ms` to
//! DIR/timings.tsv. Skips what is there. One process, one stems model: about 10 s a track.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicI32;
use std::time::Instant;

use summit_analysis::sections_ml::ModelFrames;
use summit_ml::allin1;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: sections_cache LIST.tsv DIR [--folds2]");
        return;
    }
    let folds2 = args.iter().any(|a| a == "--folds2");
    let dir = Path::new(&args[1]);
    std::fs::create_dir_all(dir).expect("mkdir");
    let weights = summit_ml::models::models_dir().join("stems").join("htdemucs.safetensors");
    let mut stems = perform_stems::native::Model::load(&weights).expect("stems model");
    let all = allin1::folds();
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("timings.tsv")).expect("timings");
    for line in std::fs::read_to_string(&args[0]).expect("list").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (Some(key), Some(path)) = (f.first(), f.iter().find(|x| x.starts_with('/'))) else { continue };
        let out = dir.join(format!("{key}.mf"));
        if out.exists() {
            continue;
        }
        let t = Instant::now();
        let r = (|| -> Result<(f64, f64, f64, f64, f64), String> {
            let dec = perform_engine::track::decode_file(Path::new(path)).map_err(|e| format!("decode: {e:?}"))?;
            let pcm = perform_engine::track::resample_stereo_parallel(&dec.samples, dec.sample_rate, perform_stems::MODEL_RATE).map_err(|e| format!("resample: {e:?}"))?;
            let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
            let n = pcm.len() / 2;
            let t = Instant::now();
            let o = stems.separate(&pcm, |_| {}, &AtomicI32::new(0))?;
            let sep_ms = t.elapsed().as_secs_f64() * 1000.0;
            // htdemucs: drums, bass, other, vocals (planar stereo) -> bass, drums, other, vocals (mono)
            let m: Vec<Vec<f32>> = [1usize, 0, 2, 3].iter().map(|&k| (0..n).map(|i| 0.5 * (o[k * 2 * n + i] + o[k * 2 * n + n + i])).collect()).collect();
            drop(o);
            let (spec, frames) = allin1::stem_spectrograms([&m[0], &m[1], &m[2], &m[3]]);
            let stems_db = allin1::stem_levels_db(&spec, frames);
            let mut model2_ms = 0.0;
            if folds2 && all.len() > 2 {
                let a = allin1::run_spec_with(&spec, frames, &all[..2], allin1::DEFAULT_PARALLEL)?;
                model2_ms = a.model_ms;
                let mf = ModelFrames { fps: allin1::FPS, boundary: a.section, function: a.function, stems_db: stems_db.clone(), ..Default::default() };
                std::fs::write(dir.join(format!("{key}.f2.mf")), mf.to_bytes()).map_err(|e| e.to_string())?;
            }
            let a = allin1::run_spec_with(&spec, frames, &all, allin1::DEFAULT_PARALLEL)?;
            let mf = ModelFrames { fps: allin1::FPS, boundary: a.section, function: a.function, stems_db, ..Default::default() };
            std::fs::write(&out, mf.to_bytes()).map_err(|e| e.to_string())?;
            Ok((n as f64 / perform_stems::MODEL_RATE as f64, decode_ms, sep_ms, a.model_ms, model2_ms))
        })();
        match r {
            Ok((secs, d, s, m, m2)) => {
                println!("{key}: {secs:.0} s of audio; decode {d:.0} ms, separate {s:.0} ms, model {m:.0} ms{}", if m2 > 0.0 { format!(", 2 folds {m2:.0} ms") } else { String::new() });
                let _ = writeln!(log, "{key}\t{secs:.1}\t{d:.0}\t{s:.0}\t{m:.0}\t{m2:.0}");
            }
            Err(e) => eprintln!("{key}: {e}"),
        }
    }
}
