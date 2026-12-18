//! Measurements for summit_ml (reads a COPY of the core database; music files are only read).
//!
//!   cargo run --release -p summit_ml --example ml -- parity DB N [seed]   embed N stored tracks, cosine vs stored
//!   cargo run --release -p summit_ml --example ml -- text "query" …       text embeddings + time
//!   cargo run --release -p summit_ml --example ml -- textref FILE.json    cosine vs Python text embeddings
//!   cargo run --release -p summit_ml --example ml -- file PATH            embed one file, timings

use std::time::Instant;

use rusqlite::Connection;
use summit_ml::{embed, text};

fn blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn cos(a: &[f32], b: &[f32]) -> f64 {
    let (mut d, mut na, mut nb) = (0f64, 0f64, 0f64);
    for (x, y) in a.iter().zip(b) {
        d += (*x as f64) * (*y as f64);
        na += (*x as f64).powi(2);
        nb += (*y as f64).powi(2);
    }
    d / (na.sqrt() * nb.sqrt()).max(1e-12)
}

fn stats(name: &str, v: &mut Vec<f64>) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return;
    }
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    println!(
        "{name}: n={} min={:.4} p5={:.4} median={:.4} mean={:.4} ≥0.99: {}/{}",
        v.len(),
        v[0],
        v[v.len() / 20],
        v[v.len() / 2],
        mean,
        v.iter().filter(|x| **x >= 0.99).count(),
        v.len()
    );
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("parity") => {
            let db = Connection::open_with_flags(&a[1], rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let n: usize = a[2].parse().unwrap();
            let seed: i64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(7);
            let mut st = db
                .prepare(
                    "SELECT t.id, f.path, c.vec, e.vec FROM tracks t JOIN files f ON f.id = t.file_id
                     JOIN embeddings c ON c.track_id = t.id AND c.kind = 'clap'
                     JOIN embeddings e ON e.track_id = t.id AND e.kind = 'effnet'
                     WHERE f.status = 'ok' ORDER BY (t.id * 2654435761 + ?1) % 1000003 LIMIT ?2",
                )
                .unwrap();
            let rows: Vec<(i64, String, Vec<u8>, Vec<u8>)> = st
                .query_map(rusqlite::params![seed, n as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let (mut cc, mut ce, mut worst) = (vec![], vec![], vec![]);
            let (mut t_dec, mut t_emb, mut audio_s) = (0f64, 0f64, 0f64);
            for (id, path, c, e) in rows {
                let t0 = Instant::now();
                let pcm = match summit_core::media::decode(std::path::Path::new(&path)) {
                    Ok(p) => p,
                    Err(err) => {
                        println!("  ! {id} decode: {err}");
                        continue;
                    }
                };
                let dec = t0.elapsed().as_secs_f64();
                let t1 = Instant::now();
                let r = match embed::track(&pcm.samples, pcm.sample_rate, pcm.channels) {
                    Ok(r) => r,
                    Err(err) => {
                        println!("  ! {id} embed: {err}");
                        continue;
                    }
                };
                let emb = t1.elapsed().as_secs_f64();
                t_dec += dec;
                t_emb += emb;
                audio_s += pcm.frames() as f64 / pcm.sample_rate as f64;
                let (x, y) = (cos(&r.clap.mean, &blob(&c)), cos(&r.effnet, &blob(&e)));
                println!(
                    "{id:6} clap {x:.4} effnet {y:.4}  decode {:.0} ms embed {:.0} ms (resample {:.0}, clap prep {:.0} model {:.0}, effnet prep {:.0} model {:.0})  {}",
                    dec * 1e3,
                    emb * 1e3,
                    r.resample_ms,
                    r.clap.timings.prep_ms,
                    r.clap.timings.model_ms,
                    r.effnet_timings.prep_ms,
                    r.effnet_timings.model_ms,
                    path.rsplit('/').next().unwrap_or("")
                );
                if x < 0.99 || y < 0.99 {
                    worst.push((id, x, y, path.clone()));
                }
                cc.push(x);
                ce.push(y);
            }
            stats("clap", &mut cc);
            stats("effnet", &mut ce);
            let k = cc.len().max(1) as f64;
            println!(
                "per track: decode {:.0} ms, embed {:.0} ms; {:.1} min of audio",
                t_dec / k * 1e3,
                t_emb / k * 1e3,
                audio_s / 60.0
            );
            for w in worst {
                println!("below 0.99: {w:?}");
            }
        }
        Some("text") => {
            for q in &a[1..] {
                let t0 = Instant::now();
                let e = text::embed(&[q.as_str()]).unwrap();
                println!("{q:?}: {:.1} ms, {:?}…", t0.elapsed().as_secs_f64() * 1e3, &e[0][..4]);
            }
        }
        Some("textref") => {
            // [{"q": "...", "ids": [...], "vec": [...]}]
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
            let mut cs = vec![];
            let mut times = vec![];
            let _ = text::embed(&["warm up"]);
            for item in v.as_array().unwrap() {
                let q = item["q"].as_str().unwrap();
                let ids: Vec<u32> = item["ids"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
                let r: Vec<f32> = item["vec"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
                assert_eq!(text::token_ids(q).unwrap(), ids, "tokens differ for {q:?}");
                let t0 = Instant::now();
                let e = text::embed(&[q]).unwrap();
                times.push(t0.elapsed().as_secs_f64() * 1e3);
                cs.push(cos(&e[0], &r));
            }
            stats("text", &mut cs);
            stats("text ms", &mut times);
        }
        Some("file") => {
            let t0 = Instant::now();
            let pcm = summit_core::media::decode(std::path::Path::new(&a[1])).unwrap();
            let dec = t0.elapsed();
            let t1 = Instant::now();
            let r = embed::track(&pcm.samples, pcm.sample_rate, pcm.channels).unwrap();
            println!(
                "decode {:?}, embed {:?} (resample {:.0} ms, clap {:?}, effnet {:?}), windows {}",
                dec,
                t1.elapsed(),
                r.resample_ms,
                r.clap.timings,
                r.effnet_timings,
                r.clap.windows.len()
            );
        }
        Some("dump") => {
            // dump PATH|RAW48.f32 OUTDIR: intermediates as raw little-endian f32 (for comparing with Python)
            let (x48, x16) = if a[1].ends_with(".f32") {
                let x48 = blob(&std::fs::read(&a[1]).unwrap());
                let x16 = summit_ml::dsp::resample(&x48, 48_000, 16_000).unwrap();
                (x48, x16)
            } else {
                let pcm = summit_core::media::decode(std::path::Path::new(&a[1])).unwrap();
                embed::mono48_16(&pcm.samples, pcm.sample_rate, pcm.channels).unwrap()
            };
            let out = std::path::Path::new(&a[2]);
            std::fs::create_dir_all(out).unwrap();
            let w = |name: &str, v: &[f32]| {
                std::fs::write(out.join(name), v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()).unwrap()
            };
            w("x48.f32", &x48);
            w("x16.f32", &x16);
            let s0 = summit_ml::dsp::window_starts(x48.len());
            w("clapfeat0.f32", &summit_ml::dsp::clap_logmel(&summit_ml::dsp::window(&x48, s0[0])));
            w("effmel.f32", &summit_ml::dsp::effnet_mel(&x16));
            let c = embed::clap(&x48).unwrap();
            w("clap.f32", &c.mean);
            w("clapwins.f32", &c.windows.iter().flat_map(|(_, v)| v.clone()).collect::<Vec<_>>());
            w("effnet.f32", &embed::effnet(&x16).unwrap().0);
            println!("starts {:?}", s0);
        }
        Some("bench") => {
            let per = summit_ml::dsp::EFFNET_PATCH * summit_ml::dsp::EFFNET_MELS;
            let x: Vec<f32> = (0..64 * per).map(|i| ((i * 7919) % 1000) as f32 / 1000.0).collect();
            for k in 0..4 {
                let t0 = Instant::now();
                summit_ml::models::run_effnet(&x, 64).unwrap();
                println!("effnet b64 #{k}: {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
            }
            let m: Vec<Vec<f32>> = (0..6).map(|_| vec![-40.0f32; 1001 * 64]).collect();
            for k in 0..4 {
                let t0 = Instant::now();
                summit_ml::models::run_clap_audio(&m).unwrap();
                println!("clap b6 #{k}: {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
            }
        }
        Some("api") => {
            // api DB METHOD [PARAMS_JSON]… (DB must be a scratch copy: methods may write)
            let db = std::sync::Arc::new(summit_core::Db::open(&a[1]).unwrap());
            let mut i = 2;
            while i < a.len() {
                let params = a.get(i + 1).filter(|p| p.starts_with('{')).cloned().unwrap_or_else(|| "{}".into());
                let t0 = Instant::now();
                let out = summit_ml::api::call_json(&db, None, &a[i], &params);
                let short: String = out.chars().take(1500).collect();
                println!("{} {} ({:.1} ms): {short}", a[i], params, t0.elapsed().as_secs_f64() * 1e3);
                i += if params == "{}" && a.get(i + 1).is_none_or(|p| !p.starts_with('{')) { 1 } else { 2 };
            }
        }
        _ => eprintln!("usage: parity DB N [seed] | text Q… | textref FILE | file PATH"),
    }
}
