//! Parity and speed of the Rust Beat This! port against the Python reference.
//!
//!   cargo run --release -p summit_ml --example beat_this_parity -- DIR [ID-SUBSTRING ...] [--runs cpu1,cpu4,coreml,coreml-ane,...] [--repeat N]
//!
//! For every DIR/<id>.wav (read only) with a DIR/<id>.rawcoarse.json (`{"beats": [...], "downbeats": [...]}`, the
//! output of `beat_this.inference.Audio2Beats("small0", dbn=False)`) it runs `summit_ml::beat_this` once per
//! entry of `--runs` (default `cpu4,coreml`; `cpuN` = CPU provider with N threads), writes
//! DIR/<id>.rscoarse.json from the first run, and prints beat counts, the share of Python beats with a Rust beat
//! within 10.5 ms and 20.5 ms, the largest difference, the same for downbeats, and the timings.
//! `--repeat N` keeps the fastest of N runs (the first call of a run also loads the model: reported apart).
//!
//! If DIR/<id>.logmel.f32 exists (the Python log-mel, float32 [T, 128]) the Rust log-mel is compared with it;
//! with DIR/<id>.soxr22k.f32 (the Python's resampled signal) also the mel front end alone.

use std::path::Path;
use std::time::Instant;

use summit_ml::beat_this::{self, BeatThisOut};
use summit_ml::models::Ep;

/// Minimal RIFF/WAVE reader: PCM 16/24/32-bit or IEEE float 32/64, any channel count, averaged to mono in
/// float32 (as the prototype's `x.mean(axis=1)` on float32 samples).
fn read_wav_mono(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let d = std::fs::read(path).map_err(|e| e.to_string())?;
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let u16_at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let (mut fmt, mut ch, mut sr, mut bits) = (0u16, 0usize, 0u32, 0usize);
    let mut data: Option<&[u8]> = None;
    let mut o = 12;
    while o + 8 <= d.len() {
        let id = &d[o..o + 4];
        let len = u32_at(o + 4) as usize;
        let body = o + 8;
        let end = (body + len).min(d.len());
        if id == b"fmt " && len >= 16 {
            fmt = u16_at(body);
            ch = u16_at(body + 2) as usize;
            sr = u32_at(body + 4);
            bits = u16_at(body + 14) as usize;
            if fmt == 0xFFFE && len >= 26 {
                fmt = u16_at(body + 24); // sub-format of WAVE_FORMAT_EXTENSIBLE
            }
        } else if id == b"data" {
            data = Some(&d[body..end]);
            break;
        }
        o = body + len + (len & 1);
    }
    let data = data.ok_or("no data chunk")?;
    if ch == 0 || sr == 0 {
        return Err("no fmt chunk".into());
    }
    let bps = bits / 8;
    let sample: Box<dyn Fn(&[u8]) -> f32> = match (fmt, bits) {
        (1, 16) => Box::new(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0),
        (1, 24) => Box::new(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8388608.0),
        (1, 32) => Box::new(|b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / 2147483648.0) as f32),
        (3, 32) => Box::new(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        (3, 64) => Box::new(|b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32),
        _ => return Err(format!("unsupported WAV format {fmt} / {bits} bit")),
    };
    let frames = data.len() / (bps * ch);
    let mut mono = Vec::with_capacity(frames);
    for f in 0..frames {
        let fr = &data[f * bps * ch..(f + 1) * bps * ch];
        if ch == 1 {
            mono.push(sample(fr));
        } else {
            let mut acc = 0f32;
            for c in 0..ch {
                acc += sample(&fr[c * bps..]);
            }
            mono.push(acc / ch as f32);
        }
    }
    Ok((mono, sr))
}

fn floats(v: &serde_json::Value, key: &str) -> Vec<f64> {
    v[key].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default()
}

fn read_f32(path: &Path) -> Option<Vec<f32>> {
    let b = std::fs::read(path).ok()?;
    Some(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

/// For each reference time the distance to the nearest of `got`: (within 10.5 ms, within 20.5 ms, max in ms).
#[derive(Default, Clone, Copy)]
struct Match {
    n: usize,
    w10: usize,
    w20: usize,
    max_ms: f64,
}

fn compare(reference: &[f64], got: &[f64]) -> Match {
    let mut m = Match { n: reference.len(), ..Default::default() };
    for &r in reference {
        let j = got.partition_point(|&g| g < r);
        let mut d = f64::INFINITY;
        if j < got.len() {
            d = d.min((got[j] - r).abs());
        }
        if j > 0 {
            d = d.min((r - got[j - 1]).abs());
        }
        let ms = d * 1e3;
        if ms <= 10.5 {
            m.w10 += 1;
        }
        if ms <= 20.5 {
            m.w20 += 1;
        }
        m.max_ms = m.max_ms.max(ms);
    }
    m
}

fn pct(a: usize, b: usize) -> f64 {
    if b == 0 {
        100.0
    } else {
        100.0 * a as f64 / b as f64
    }
}

fn mel_diff(name: &str, a: &[f32], b: &[f32]) {
    let n = a.len().min(b.len());
    let (mut max, mut sum) = (0f64, 0f64);
    for i in 0..n {
        let d = (a[i] - b[i]).abs() as f64;
        max = max.max(d);
        sum += d;
    }
    // per band: where the residual sits
    let mut band = vec![0f64; 128];
    for i in 0..n {
        band[i % 128] += (a[i] - b[i]).abs() as f64;
    }
    let rows = (n / 128).max(1) as f64;
    let worst = (0..128).max_by(|&x, &y| band[x].partial_cmp(&band[y]).unwrap()).unwrap();
    let low: f64 = band[..118].iter().sum::<f64>() / (118.0 * rows);
    println!(
        "    log-mel {name}: frames {} / {} | abs diff max {max:.4} mean {:.6} | bands 0–117 mean {low:.6}, worst band {worst} mean {:.5}",
        a.len() / 128,
        b.len() / 128,
        sum / n.max(1) as f64,
        band[worst] / rows
    );
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let repeat: usize = take("--repeat").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let runs: Vec<(String, Ep, usize)> = take("--runs")
        .unwrap_or_else(|| "cpu4,coreml".into())
        .split(',')
        .map(|r| match r.strip_prefix("cpu") {
            Some(n) => (r.to_string(), Ep::Cpu, n.parse().unwrap_or(4)),
            None => (r.to_string(), Ep::CoreMl, 1),
        })
        .collect();
    // `coreml` = the crate's default compute units; `coreml-all|ane|gpu|cpu` = SUMMIT_BT_COREML_UNITS for that run
    let track_with = |x: &[f32], sr: u32, name: &str, ep: Ep, threads: usize| {
        match name.strip_prefix("coreml-") {
            Some(u) => unsafe { std::env::set_var("SUMMIT_BT_COREML_UNITS", u) },
            None => unsafe { std::env::remove_var("SUMMIT_BT_COREML_UNITS") },
        }
        beat_this::track_with(x, sr, ep, threads)
    };
    let Some(dir) = args.first().cloned() else {
        eprintln!("usage: beat_this_parity DIR [ID-SUBSTRING ...] [--runs cpu1,cpu4,coreml] [--repeat N]");
        std::process::exit(2);
    };
    if !beat_this::available() {
        eprintln!("model missing: {} (see perform/ml/ML.md)", beat_this::model_path().display());
        std::process::exit(1);
    }
    let filters = &args[1..];
    let mut ids: Vec<String> = std::fs::read_dir(&dir)
        .expect("read DIR")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".rawcoarse.json")).map(String::from))
        .filter(|id| filters.is_empty() || filters.iter().any(|f| id.contains(f.as_str())))
        .collect();
    ids.sort();

    // load every session first, so per-track times are steady-state
    let warm = vec![0f32; 22_050 * 2];
    let mut live = Vec::new();
    for (name, ep, threads) in &runs {
        let t = Instant::now();
        match track_with(&warm, 22_050, name, *ep, *threads) {
            Ok(_) => {
                println!("{name}: model loaded and first run in {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
                live.push((name.clone(), *ep, *threads));
            }
            Err(e) => println!("{name}: FAILED to load: {e}"),
        }
    }
    if live.is_empty() {
        std::process::exit(1);
    }

    struct Tot {
        beats: Match,
        downs: Match,
        secs: f64,
        front: f64,
        model: f64,
        total: f64,
        per4: Vec<f64>,
        count_diff: Vec<String>,
    }
    let mut tot: Vec<Tot> = live
        .iter()
        .map(|_| Tot { beats: Match::default(), downs: Match::default(), secs: 0.0, front: 0.0, model: 0.0, total: 0.0, per4: Vec::new(), count_diff: Vec::new() })
        .collect();
    let add = |a: &mut Match, b: Match| {
        a.n += b.n;
        a.w10 += b.w10;
        a.w20 += b.w20;
        a.max_ms = a.max_ms.max(b.max_ms);
    };

    for id in &ids {
        let (mono, sr) = match read_wav_mono(&Path::new(&dir).join(format!("{id}.wav"))) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{id}: {e}");
                continue;
            }
        };
        let dur = mono.len() as f64 / sr as f64;
        let rj: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(Path::new(&dir).join(format!("{id}.rawcoarse.json"))).expect("rawcoarse")).expect("json");
        let (pb, pd) = (floats(&rj, "beats"), floats(&rj, "downbeats"));
        println!("{id} ({dur:.1} s, {sr} Hz)");
        for (i, (name, ep, threads)) in live.iter().enumerate() {
            let mut best: Option<BeatThisOut> = None;
            for _ in 0..repeat {
                match track_with(&mono, sr, name, *ep, *threads) {
                    Ok(r) => {
                        if best.as_ref().map_or(true, |b| r.total_ms < b.total_ms) {
                            best = Some(r);
                        }
                    }
                    Err(e) => {
                        println!("  {name}: error {e}");
                        break;
                    }
                }
            }
            let Some(r) = best else { continue };
            if i == 0 {
                let j = serde_json::json!({"beats": r.beats, "downbeats": r.downbeats});
                std::fs::write(Path::new(&dir).join(format!("{id}.rscoarse.json")), j.to_string()).expect("write rscoarse.json");
            }
            let (mb, md) = (compare(&pb, &r.beats), compare(&pd, &r.downbeats));
            println!(
                "  {name:7} beats rs {:5} / py {:5}{} | ≤10.5 ms {:6.2} % ≤20.5 ms {:6.2} % max {:7.1} ms | downbeats rs {:4} / py {:4} ≤10.5 ms {:6.2} % max {:7.1} ms | front {:6.1} ms model {:7.1} ms total {:7.1} ms",
                r.beats.len(),
                pb.len(),
                if r.beats.len() != pb.len() { " *" } else { "  " },
                pct(mb.w10, mb.n),
                pct(mb.w20, mb.n),
                mb.max_ms,
                r.downbeats.len(),
                pd.len(),
                pct(md.w10, md.n),
                md.max_ms,
                r.front_ms,
                r.model_ms,
                r.total_ms
            );
            let t = &mut tot[i];
            add(&mut t.beats, mb);
            add(&mut t.downs, md);
            t.secs += dur;
            t.front += r.front_ms;
            t.model += r.model_ms;
            t.total += r.total_ms;
            t.per4.push(r.total_ms * 240.0 / dur.max(1.0));
            if r.beats.len() != pb.len() {
                t.count_diff.push(format!("{id} ({} / {})", r.beats.len(), pb.len()));
            }
        }
        // front-end parity, when the Python dumps are there
        if let Some(py_mel) = read_f32(&Path::new(&dir).join(format!("{id}.logmel.f32"))) {
            let x22 = beat_this::resample(&mono, sr, beat_this::SAMPLE_RATE);
            mel_diff("Rust resampler + Rust mel vs Python", &beat_this::log_mel(&x22), &py_mel);
            if let Some(py22) = read_f32(&Path::new(&dir).join(format!("{id}.soxr22k.f32"))) {
                mel_diff("Python (soxr) signal + Rust mel vs Python", &beat_this::log_mel(&py22), &py_mel);
                let n = py22.len().min(x22.len());
                let (mut max, mut sq, mut ref_sq) = (0f64, 0f64, 0f64);
                for k in 0..n {
                    let d = (py22[k] - x22[k]) as f64;
                    max = max.max(d.abs());
                    sq += d * d;
                    ref_sq += (py22[k] as f64).powi(2);
                }
                println!("    resampler vs soxr: samples {} / {} | max abs diff {max:.5} | error {:.1} dB below the signal", x22.len(), py22.len(), 10.0 * (ref_sq / sq.max(1e-30)).log10());
            }
        }
    }

    println!("\n== summary ({} tracks) ==", ids.len());
    for (i, (name, _, threads)) in live.iter().enumerate() {
        let t = &mut tot[i];
        t.per4.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = t.per4.get(t.per4.len() / 2).copied().unwrap_or(0.0);
        println!(
            "{name} ({threads} thr): beats ≤10.5 ms {:.3} % ({} / {}), ≤20.5 ms {:.3} % ({}), max {:.1} ms | downbeats ≤10.5 ms {:.3} % ({} / {}), ≤20.5 ms {:.3} %",
            pct(t.beats.w10, t.beats.n),
            t.beats.w10,
            t.beats.n,
            pct(t.beats.w20, t.beats.n),
            t.beats.w20,
            t.beats.max_ms,
            pct(t.downs.w10, t.downs.n),
            t.downs.w10,
            t.downs.n,
            pct(t.downs.w20, t.downs.n)
        );
        println!(
            "    time per 4 minutes of audio: mean {:.0} ms (front {:.0} + model {:.0}), median {:.0} ms, worst {:.0} ms",
            t.total * 240.0 / t.secs.max(1.0),
            t.front * 240.0 / t.secs.max(1.0),
            t.model * 240.0 / t.secs.max(1.0),
            med,
            t.per4.last().copied().unwrap_or(0.0)
        );
        if t.count_diff.is_empty() {
            println!("    beat count equal on every track");
        } else {
            println!("    beat count differs (rs / py): {}", t.count_diff.join(", "));
        }
    }
}
