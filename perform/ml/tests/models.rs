//! Model parity, speed and "no Python" tests. They need the exported models in ~/summit/models (or
//! $SUMMIT_MODELS); without them they print a note and pass (CI without weights).
//!
//! The library parity test is `#[ignore]`d (it reads ~100 real music files, read-only):
//!   SUMMIT_ML_PARITY_DB=/path/to/copy-of-summit-core.db cargo test --release -p summit_ml --test models -- --ignored

use std::path::Path;
use std::time::Instant;

use rusqlite::params;
use summit_ml::{dsp, embed, models, text};

fn have_models() -> bool {
    let ok = [models::clap_audio_path(), models::clap_text_path(), models::tokenizer_path(), models::effnet_path()]
        .iter()
        .all(|p| p.exists());
    if !ok {
        eprintln!("models missing in {}: skipped (run perform/ml/tools/export_models.py)", models::models_dir().display());
    }
    ok
}

fn cos(a: &[f32], b: &[f32]) -> f64 {
    let d: f64 = a.iter().zip(b).map(|(x, y)| *x as f64 * *y as f64).sum();
    let n = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    d / (n(a) * n(b))
}

fn fixture(name: &str) -> serde_json::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn floats(v: &serde_json::Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

/// The deterministic test signal of tests/fixtures/synth_ref.json (made by the Python pipeline's own code).
fn sig(n: usize, sr: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let gate = if (2.0 * PI * 2.0 * t).sin() > 0.0 { 1.0 } else { 0.0 };
            (0.3 * (2.0 * PI * 220.0 * t).sin() + 0.2 * (2.0 * PI * (1000.0 + 400.0 * t) * t).sin() + 0.1 * (2.0 * PI * 5000.0 * t).sin() * gate) as f32
        })
        .collect()
}

#[test]
fn front_ends_match_python() {
    // no model needed for the features
    let r = fixture("synth_ref.json");
    let x48 = sig(480_000, 48_000.0);
    let mel = dsp::clap_logmel(&x48);
    for (k, row) in [0usize, 100, 500, 1000].iter().enumerate() {
        let want = floats(&r["clap_logmel_rows_0_100_500_1000"][k]);
        let got = &mel[row * 64..(row + 1) * 64];
        let err = want.iter().zip(got).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-3, "CLAP log-mel row {row}: max error {err} dB");
    }
    let x16 = sig(320_000, 16_000.0);
    let m = dsp::effnet_mel(&x16);
    let frames = m.len() / 96;
    assert_eq!(frames as u64, r["effnet_frames"].as_u64().unwrap(), "FrameCutter frame count");
    for (k, row) in [0usize, 50, frames - 1].iter().enumerate() {
        let want = floats(&r["effnet_mel_rows_0_50_last"][k]);
        let got = &m[row * 96..(row + 1) * 96];
        let err = want.iter().zip(got).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-3, "MusiCNN mel row {row}: max error {err}");
    }
}

#[test]
fn audio_embeddings_match_python() {
    if !have_models() {
        return;
    }
    let r = fixture("synth_ref.json");
    let x48 = sig(480_000, 48_000.0);
    let e = models::run_clap_audio(&[dsp::clap_logmel(&x48)]).unwrap();
    let c = cos(&e[0], &floats(&r["clap"]));
    assert!(c > 0.9999, "CLAP audio cosine {c}");
    let x16 = sig(320_000, 16_000.0);
    let (eff, _) = embed::effnet(&x16).unwrap();
    let c = cos(&eff, &floats(&r["effnet"]));
    assert!(c > 0.9999, "EffNet cosine {c}");
}

#[test]
fn text_embeddings_match_python_and_are_fast() {
    if !have_models() {
        return;
    }
    let r = fixture("clap_text_ref.json");
    text::embed(&["warm the model"]).unwrap();
    let mut worst = 1.0f64;
    let mut times = vec![];
    for item in r.as_array().unwrap() {
        let q = item["q"].as_str().unwrap();
        let ids: Vec<u32> = item["ids"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
        assert_eq!(text::token_ids(q).unwrap(), ids, "tokens for {q:?}");
        let t0 = Instant::now();
        let v = text::embed(&[q]).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        worst = worst.min(cos(&v[0], &floats(&item["vec"])));
    }
    assert!(worst > 0.9999, "text cosine {worst}");
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    eprintln!("text: median {median:.1} ms, max {:.1} ms", times.last().unwrap());
    if !cfg!(debug_assertions) {
        assert!(median < 50.0, "text query median {median} ms");
    }
}

/// A 16-bit stereo WAV with the test signal (in a temp dir; music files are never written).
fn write_wav(path: &Path, secs: usize) {
    let sr = 44_100u32;
    let mono = sig(sr as usize * secs, sr as f64);
    let mut data = Vec::with_capacity(mono.len() * 4);
    for s in mono {
        let v = (s * 30_000.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&sr.to_le_bytes());
    h.extend_from_slice(&(sr * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(data.len() as u32).to_le_bytes());
    h.extend_from_slice(&data);
    std::fs::write(path, h).unwrap();
}

/// Python on PATH is a trap: every name writes a marker and fails. The analyzer (through the core's job queue),
/// map placement and vibe search must all work without ever touching it.
#[test]
fn works_with_python_absent() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let marker = dir.path().join("python-was-run");
    for name in ["python", "python3", "python3.11", "uv", "pip", "pip3"] {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\necho \"$0 $@\" >> '{}'\nexit 1\n", marker.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    std::env::remove_var("VIRTUAL_ENV");
    std::env::remove_var("PYTHONPATH");

    let core = summit_core::Core::open(dir.path().join("core.db")).unwrap();
    summit_ml::register(&core.db, &core.analysis).unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    // one placed neighbour library: 3 tracks with a map, then a new one
    for i in 0..4 {
        write_wav(&music.join(format!("t{i}.wav")), 70 + i * 5);
    }
    let have = have_models();
    core.db
        .write(|c| {
            c.execute("INSERT INTO watch_folders (path, added_at) VALUES (?, 0)", [music.to_string_lossy()])?;
            for i in 0..4i64 {
                let p = music.join(format!("t{i}.wav")).to_string_lossy().to_string();
                c.execute(
                    "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, status, first_seen_at, last_seen_at) VALUES (1, ?, ?, 1, 1, 'ok', 0, 0)",
                    params![p, p],
                )?;
                let f = c.last_insert_rowid();
                c.execute(
                    "INSERT INTO tracks (uid, file_id, title, artist, duration_ms, added_at, updated_at) VALUES (?, ?, ?, 'A', ?, 0, 0)",
                    params![format!("w{i}"), f, format!("Wave {i}"), (70 + i * 5) * 1000],
                )?;
                c.execute("UPDATE files SET track_id = ? WHERE id = ?", params![c.last_insert_rowid(), f])?;
            }
            c.execute("INSERT OR REPLACE INTO map_spaces (space, label, kinds) VALUES ('combined', 'Combined', '[\"clap\",\"effnet\"]')", [])?;
            Ok(())
        })
        .unwrap();
    let n = summit_ml::queue_missing(&core.db).unwrap();
    assert_eq!(n, 4);
    if have {
        // embed the first three, give them map points, then let the fourth be placed by the analyzer
        core.analysis.run_until_empty().unwrap();
        let embedded: i64 = core.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))?)).unwrap();
        assert_eq!(embedded, 8, "clap + effnet for 4 tracks");
        let wins: i64 = core.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM embedding_windows", [], |r| r.get(0))?)).unwrap();
        assert!(wins >= 4);
        let st: String = core
            .db
            .read(|c| Ok(c.query_row("SELECT status FROM analysis_state WHERE track_id = 1 AND kind = 'embed'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(st, "done");
        core.db
            .write(|c| {
                c.execute("DELETE FROM map_points", [])?;
                for id in 1..=3i64 {
                    c.execute(
                        "INSERT INTO map_points (space, track_id, x, y, cluster, family) VALUES ('combined', ?, ?, 0, 0, 0)",
                        params![id, id as f64],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let r: serde_json::Value =
            serde_json::from_str(&summit_ml::api::call_json(&core.db, Some(&core.analysis), "ml.layout_new", "{}")).unwrap();
        assert_eq!(r["ok"]["placed"]["combined"], 1, "{r}");
        let r: serde_json::Value =
            serde_json::from_str(&summit_ml::api::call_json(&core.db, None, "ml.search", r#"{"q":"a pure sine tone","n":2}"#)).unwrap();
        assert_eq!(r["ok"]["hits"].as_array().unwrap().len(), 2, "{r}");
    } else {
        // without models the job fails with a clear message, still without Python
        core.analysis.run_until_empty().unwrap();
        let err: Option<String> = core
            .db
            .read(|c| Ok(c.query_row("SELECT error FROM analysis_state WHERE track_id = 1 AND kind = 'embed'", [], |r| r.get(0))?))
            .unwrap();
        assert!(err.unwrap_or_default().contains("model missing"));
    }
    assert!(!marker.exists(), "something ran python: {}", std::fs::read_to_string(&marker).unwrap_or_default());
}

#[test]
#[ignore]
fn library_parity_100_tracks() {
    let Ok(db) = std::env::var("SUMMIT_ML_PARITY_DB") else {
        eprintln!("set SUMMIT_ML_PARITY_DB to a COPY of summit-core.db");
        return;
    };
    assert!(have_models());
    let c = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut st = c
        .prepare(
            "SELECT f.path, a.vec, b.vec FROM tracks t JOIN files f ON f.id = t.file_id
             JOIN embeddings a ON a.track_id = t.id AND a.kind = 'clap' JOIN embeddings b ON b.track_id = t.id AND b.kind = 'effnet'
             WHERE f.status = 'ok' ORDER BY (t.id * 2654435761) % 1000003 LIMIT 100",
        )
        .unwrap();
    let rows: Vec<(String, Vec<u8>, Vec<u8>)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
    let (mut n, mut worst_c, mut worst_e) = (0, 1.0f64, 1.0f64);
    for (path, a, b) in rows {
        let Ok(p) = summit_core::media::decode(Path::new(&path)) else { continue };
        let r = embed::track(&p.samples, p.sample_rate, p.channels).unwrap();
        worst_c = worst_c.min(cos(&r.clap.mean, &summit_ml::index::blob_f32(&a)));
        worst_e = worst_e.min(cos(&r.effnet, &summit_ml::index::blob_f32(&b)));
        n += 1;
    }
    eprintln!("{n} tracks: worst clap {worst_c:.4}, worst effnet {worst_e:.4}");
    assert!(n >= 90);
    assert!(worst_c >= 0.99 && worst_e >= 0.99);
}
