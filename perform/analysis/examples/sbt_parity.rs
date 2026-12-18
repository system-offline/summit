//! Parity harness for the SBT port: for every DIR/<id>.wav + DIR/<id>.coarse.json run
//! `summit_analysis::sbt::analyze` and write DIR/<id>.rs.json (same field names as the Python
//! prototype's result), to be compared with `perform/beatlab/algo/dump_coarse.py compare`.
//!
//! cargo run --release -p summit_analysis --example sbt_parity -- DIR [ID-SUBSTRING ...] [--repeat N]
//!
//! `--repeat N` analyses each track N times and reports the fastest run's stage timings.
//!
//! `--raw` starts from DIR/<id>.rawcoarse.json (the neural tracker's beats as they are): writes
//! the conditioned beats and the conditioning info to DIR/<id>.rscoarse_fixed.json
//! (`{"beats", "downbeats", "info"}`) and the result of `analyze_with_coarse_raw` to
//! DIR/<id>.rsraw.json. Check with `perform/analysis/examples/sbt_parity_check.py DIR`.

use std::path::Path;

use summit_analysis::sbt::{analyze, analyze_with_coarse_raw, coarse_fix, Coarse, Params};

/// Minimal RIFF/WAVE reader: PCM 16/24/32-bit or IEEE float 32/64, any channel count, averaged to
/// mono in float32 (as the prototype's `x.mean(axis=1)` on float32 samples).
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

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut repeat = 1usize;
    if let Some(i) = args.iter().position(|a| a == "--repeat") {
        repeat = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
        args.drain(i..(i + 2).min(args.len()));
    }
    let raw = args.iter().any(|a| a == "--raw");
    args.retain(|a| a != "--raw");
    // `--dbfeat`: also write DIR/<id>.dbfeat.json, the per-beat bar-line evidence on the result's
    // beats (`sbt::downbeats::evidence`), for `perform/beatlab/algo/dbfuse_eval.py`.
    let dbfeat = args.iter().any(|a| a == "--dbfeat");
    let no_fuse = args.iter().any(|a| a == "--no-fuse");
    args.retain(|a| a != "--dbfeat" && a != "--no-fuse");
    let Some(dir) = args.first().cloned() else {
        eprintln!("usage: sbt_parity DIR [ID-SUBSTRING ...] [--repeat N] [--raw] [--no-fuse] [--dbfeat]");
        std::process::exit(2);
    };
    let filters = &args[1..];
    let mut ids: Vec<String> = std::fs::read_dir(&dir)
        .expect("read DIR")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".coarse.json")).map(String::from))
        .filter(|id| filters.is_empty() || filters.iter().any(|f| id.contains(f.as_str())))
        .collect();
    ids.sort();
    // `--no-fuse`: the prototype's neural-only bar phase also with `--raw` (what the Python
    // prototype computes; beat times are the same either way).
    let prm = Params { fuse_downbeats: if no_fuse { Some(false) } else { None }, ..Params::default() };
    for id in ids {
        let wav = Path::new(&dir).join(format!("{id}.wav"));
        let (mono, sr) = match read_wav_mono(&wav) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{id}: {e}");
                continue;
            }
        };
        let cname = if raw { "rawcoarse" } else { "coarse" };
        let Ok(ctext) = std::fs::read_to_string(Path::new(&dir).join(format!("{id}.{cname}.json"))) else {
            eprintln!("{id}: no {cname}.json");
            continue;
        };
        let cj: serde_json::Value = serde_json::from_str(&ctext).expect("coarse json");
        let coarse = Coarse { beats: floats(&cj, "beats"), downbeats: floats(&cj, "downbeats") };
        if raw {
            let t = std::time::Instant::now();
            let (fixed, info) = coarse_fix::condition(&mono, sr, &coarse);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            println!("{id:22} condition {ms:6.1} ms beats {} -> {} downbeats {} -> {} {info:?}", coarse.beats.len(), fixed.beats.len(), coarse.downbeats.len(), fixed.downbeats.len());
            let j = serde_json::json!({"beats": fixed.beats, "downbeats": fixed.downbeats, "info": info});
            std::fs::write(Path::new(&dir).join(format!("{id}.rscoarse_fixed.json")), j.to_string()).expect("write rscoarse_fixed.json");
        }
        let cdb = if raw { coarse_fix::condition(&mono, sr, &coarse).0.downbeats } else { coarse.downbeats.clone() };
        let run = |c: &Coarse| if raw { analyze_with_coarse_raw(&mono, sr, c, &prm) } else { analyze(&mono, sr, c, &prm) };
        let mut best = run(&coarse);
        for _ in 1..repeat {
            let r = run(&coarse);
            if r.timings.total < best.timings.total {
                best = r;
            }
        }
        let t = &best.timings;
        println!(
            "{id:22} {:14} {:6.1}s beats {:5} markers {:4} cand {:5} hits {:5} | total {:6.1} ms: oct {:.1} filt {:.1} cand {:.1} tw {:.1} te {:.1} match {:.1} low {:.1} fitc {:.1} fitd {:.1} asm {:.1}",
            best.klass,
            best.duration,
            best.beats.len(),
            best.markers.len(),
            best.n_candidates,
            best.n_hits,
            t.total * 1e3,
            t.octave * 1e3,
            t.filters * 1e3,
            t.candidates * 1e3,
            t.templates_w * 1e3,
            t.templates_e * 1e3,
            t.match_ * 1e3,
            t.lowband * 1e3,
            t.fit_const * 1e3,
            t.fit_dyn * 1e3,
            t.assemble * 1e3
        );
        if dbfeat {
            let ev = summit_analysis::sbt::downbeats::evidence(&mono, sr, &best.beats, &cdb);
            let j = serde_json::json!({"beats": best.beats, "src_tight": best.markers.iter().map(|m| (m.time, m.tight)).collect::<Vec<_>>(), "beats_per_bar": best.beats_per_bar, "ev": ev});
            std::fs::write(Path::new(&dir).join(format!("{id}.dbfeat.json")), j.to_string()).expect("write dbfeat.json");
        }
        std::fs::write(Path::new(&dir).join(format!("{id}.{}.json", if raw { "rsraw" } else { "rs" })), serde_json::to_string(&best).expect("json")).expect("write rs.json");
    }
}
