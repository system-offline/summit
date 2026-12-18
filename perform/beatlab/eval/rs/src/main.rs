//! blprep: the Rust half of the beat-lab evaluation harness.
//!
//!   blprep prep LIST.tsv OUTDIR [--threads N] [--no-summit] [--force]
//!
//! LIST.tsv: `id<TAB>audio path` per line. For every track (files are opened read-only):
//!   OUTDIR/pcm/<id>.wav        mono 16-bit PCM exactly as `summit_codec::decode` gives it (the
//!                              engine's timeline: sample N here is sample N in playback), so
//!                              every Python baseline sees the same samples and no decoder
//!                              priming/delay can leak into the comparison
//!   OUTDIR/pcm/<id>.json       {sample_rate, frames, channels, codec, backend, trim_start, valid_frames}
//!   OUTDIR/pred/summit_{auto,constant,dynamic}/<id>.json   Summit's current grids as beat lists
//!
//! Existing outputs are kept unless --force (the PCM never changes; Summit's grids are redone
//! when the binary is newer than the prediction).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use summit_analysis::{analyze_grid, AnalysisOptions, GridMode, Kinds, PcmView};

fn write_wav_mono16(path: &Path, mono: &[f32], sr: u32) -> std::io::Result<()> {
    let tmp = path.with_extension("wav.tmp");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    let n = (mono.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + n).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&sr.to_le_bytes())?;
    f.write_all(&(sr * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&n.to_le_bytes())?;
    for &s in mono {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()?;
    drop(f);
    std::fs::rename(tmp, path)
}

fn newer(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a).and_then(|m| m.modified()), std::fs::metadata(b).and_then(|m| m.modified())) {
        (Ok(x), Ok(y)) => x > y,
        _ => true,
    }
}

fn one(id: &str, audio: &Path, out: &Path, summit: bool, force: bool, exe: &Path) -> Result<String, String> {
    let wav = out.join("pcm").join(format!("{id}.wav"));
    let info = out.join("pcm").join(format!("{id}.json"));
    let modes = [("summit_auto", GridMode::Auto), ("summit_constant", GridMode::Constant), ("summit_dynamic", GridMode::Dynamic)];
    let need_pcm = force || !wav.exists() || !info.exists();
    let need_summit = summit
        && modes.iter().any(|(n, _)| {
            let p = out.join("pred").join(n).join(format!("{id}.json"));
            force || !p.exists() || newer(exe, &p)
        });
    if !need_pcm && !need_summit {
        return Ok("cached".into());
    }
    let pcm = summit_codec::decode(audio, &summit_codec::DecodeOptions::default()).map_err(|e| e.to_string())?;
    let ch = pcm.channels.max(1) as usize;
    let frames = pcm.frames();
    if need_pcm {
        let mono: Vec<f32> = if ch == 1 { pcm.samples.clone() } else { pcm.samples.chunks_exact(ch).map(|c| (c[0] + c[1]) * 0.5).collect() };
        write_wav_mono16(&wav, &mono, pcm.sample_rate).map_err(|e| e.to_string())?;
        let j = serde_json::json!({
            "id": id, "audio": audio, "sample_rate": pcm.sample_rate, "frames": frames, "channels": pcm.channels,
            "codec": pcm.info.codec, "backend": format!("{:?}", pcm.info.backend),
            "trim_start": pcm.info.trim_start, "valid_frames": pcm.info.valid_frames,
        });
        std::fs::write(&info, j.to_string()).map_err(|e| e.to_string())?;
    }
    if need_summit {
        let dur = frames as f64 / pcm.sample_rate as f64;
        for (name, mode) in modes {
            let t0 = std::time::Instant::now();
            let opts = AnalysisOptions {
                grid_mode: mode,
                kinds: Kinds { grid: true, key: false, waveform: false, loudness: false, structure: false },
                ..Default::default()
            };
            let view = PcmView { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: &pcm.samples };
            let g = analyze_grid(view, &opts);
            let secs = t0.elapsed().as_secs_f64();
            let j = match g {
                Some(g) => {
                    let beats = g.beats(dur);
                    serde_json::json!({
                        "algo": name, "id": id, "sample_rate": pcm.sample_rate, "seconds": secs,
                        "bpm": g.bpm, "dynamic": g.dynamic, "confidence": g.confidence, "markers": g.markers.len(),
                        "beats": beats.iter().map(|b| b.time).collect::<Vec<_>>(),
                        "beat_in_bar": beats.iter().map(|b| b.in_bar).collect::<Vec<_>>(),
                    })
                }
                None => serde_json::json!({"algo": name, "id": id, "sample_rate": pcm.sample_rate, "seconds": secs, "beats": [], "error": "no grid"}),
            };
            let p = out.join("pred").join(name).join(format!("{id}.json"));
            std::fs::write(&p, j.to_string()).map_err(|e| e.to_string())?;
        }
    }
    Ok(format!("{} {} Hz {} frames trim {}", pcm.info.codec, pcm.sample_rate, frames, pcm.info.trim_start))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 || args[0] != "prep" {
        eprintln!("usage: blprep prep LIST.tsv OUTDIR [--threads N] [--no-summit] [--force]");
        std::process::exit(2);
    }
    let list = std::fs::read_to_string(&args[1]).expect("list");
    let out = PathBuf::from(&args[2]);
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let (mut summit, mut force) = (true, false);
    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => {
                threads = args[i + 1].parse().unwrap();
                i += 1;
            }
            "--no-summit" => summit = false,
            "--force" => force = true,
            _ => {}
        }
        i += 1;
    }
    std::fs::create_dir_all(out.join("pcm")).unwrap();
    for n in ["summit_auto", "summit_constant", "summit_dynamic"] {
        std::fs::create_dir_all(out.join("pred").join(n)).unwrap();
    }
    let items: Vec<(String, PathBuf)> = list
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(a, b)| (a.trim().to_string(), PathBuf::from(b.trim())))
        .collect();
    let exe = std::env::current_exe().unwrap();
    let next = AtomicUsize::new(0);
    let fails = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len().max(1)) {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= items.len() {
                    break;
                }
                let (id, audio) = &items[k];
                match one(id, audio, &out, summit, force, &exe) {
                    Ok(m) => {
                        if m != "cached" {
                            eprintln!("prep {id}: {m}")
                        }
                    }
                    Err(e) => {
                        fails.fetch_add(1, Ordering::Relaxed);
                        eprintln!("prep {id}: FAILED {e}");
                    }
                }
            });
        }
    });
    if fails.load(Ordering::Relaxed) > 0 {
        std::process::exit(1);
    }
}
