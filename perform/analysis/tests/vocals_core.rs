//! Vocal regions through the core's job queue and `vocals.get` (perform/VOCALS.md): lazy per track,
//! stored as the `vocals` blob, never queued in bulk, and upgraded from the mix to the stem once the
//! track's stems are prepared.
#![cfg(feature = "core")]

use std::sync::{Arc, Mutex};

use serde_json::json;
use summit_analysis::vocals::{VocalSource, Vocals};
use summit_analysis::vocals_core::{self, VocalStem};
use summit_core::{library, Core};

const SR: u32 = 22050;

fn write_wav_mono(path: &std::path::Path, pcm: &[f32]) {
    let n = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&SR.to_le_bytes());
    b.extend_from_slice(&(SR * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 30000.0) as i16).to_le_bytes());
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

/// A voice-like tone inside `on` (else silence), mono.
fn tone(dur: f64, on: (f64, f64), gain: f32) -> Vec<f32> {
    let mut ph = 0.0;
    (0..(dur * SR as f64) as usize)
        .map(|i| {
            let t = i as f64 / SR as f64;
            let f0 = 200.0 * 2f64.powf(0.5 / 12.0 * (2.0 * std::f64::consts::PI * 5.0 * t).sin());
            ph += f0 / SR as f64;
            if t < on.0 || t >= on.1 {
                return 0.0;
            }
            let s: f64 = (1..=8).map(|h| (2.0 * std::f64::consts::PI * h as f64 * ph).sin() * 0.7f64.powi(h - 1)).sum();
            gain * (0.2 * s) as f32
        })
        .collect()
}

fn states(core: &Core) -> Vec<(i64, String)> {
    core.db
        .read(|c| {
            let mut st = c.prepare("SELECT track_id, status FROM analysis_state WHERE kind = 'vocals' ORDER BY track_id")?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap()
}

#[test]
fn vocals_are_lazy_stored_and_upgrade_to_the_stem() {
    let dir = tempfile::tempdir().unwrap();
    let track = dir.path().join("m/Synth/Voice.wav");
    write_wav_mono(&track, &tone(64.0, (3.0, 9.0), 1.0)); // the scanner skips tracks under 60 s
    // the "prepared stem" (outside the library): the voice alone, stored at half scale like the stems cache does
    let stem_path = dir.path().join("stems/vocals.wav");
    write_wav_mono(&stem_path, &tone(64.0, (3.0, 9.0), 0.5));

    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    // the stems cache, as the app's provider sees it: empty at first
    let cache: Arc<Mutex<Option<VocalStem>>> = Arc::new(Mutex::new(None));
    let c2 = cache.clone();
    let provider: vocals_core::VocalStemProvider = Arc::new(move |_p| c2.lock().unwrap().clone());
    vocals_core::register_vocals(&core.analysis, Some(provider.clone()));
    let id: i64 = core.db.read(|c| Ok(c.query_row("SELECT id FROM tracks", [], |r| r.get(0))?)).unwrap();

    // queueing what's missing never queues vocals (no library-wide pass)
    summit_core::api::call(&core, "analysis.queue_missing", &json!({})).unwrap();
    core.analysis.run_until_empty().unwrap();
    assert!(states(&core).is_empty());

    // peeking does not compute
    let r = vocals_core::vocals_get(&core.db, &core.analysis, Some(&provider), &json!({"id": id, "compute": false})).unwrap();
    assert_eq!(r["status"], "missing");
    assert!(r["vocals"].is_null());
    assert_eq!(r["stems_ready"], false);

    // the first get analyses this one track from the mix and stores the blob
    let r = vocals_core::vocals_get(&core.db, &core.analysis, Some(&provider), &json!({"id": id})).unwrap();
    assert_eq!(r["status"], "computed", "{r}");
    let mix: Vocals = serde_json::from_value(r["vocals"].clone()).unwrap();
    assert_eq!(mix.source, VocalSource::Mix);
    assert!(mix.spans.iter().all(|s| s.source == VocalSource::Mix && s.confidence <= 0.9));
    assert_eq!(states(&core), vec![(id, "done".to_string())]);

    // storage round trip: the blob is exactly what came back, and a second get reads it without analysing
    let blob: Vec<u8> = core.db.read(|c| Ok(c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = 'vocals'", [id], |r| r.get(0))?)).unwrap();
    assert_eq!(serde_json::from_slice::<Vocals>(&blob).unwrap(), mix);
    let r = vocals_core::vocals_get(&core.db, &core.analysis, Some(&provider), &json!({"id": id})).unwrap();
    assert_eq!(r["status"], "done");

    // the stems get prepared: the next get redoes the track from the stem
    *cache.lock().unwrap() = Some(VocalStem { path: stem_path.clone(), scale: 0.5, rel_mix_db: Some(0.0) });
    let r = vocals_core::vocals_get(&core.db, &core.analysis, Some(&provider), &json!({"id": id})).unwrap();
    assert_eq!(r["status"], "upgraded", "{r}");
    assert_eq!(r["stems_ready"], true);
    let stem: Vocals = serde_json::from_value(r["vocals"].clone()).unwrap();
    assert_eq!(stem.source, VocalSource::Stem);
    assert_eq!(stem.spans.len(), 1, "{:?}", stem.spans);
    assert!((stem.spans[0].start_ms - 3000.0).abs() < 400.0 && (stem.spans[0].end_ms - 9000.0).abs() < 500.0, "{:?}", stem.spans);
    // …once: stem spans stay
    let r = vocals_core::vocals_get(&core.db, &core.analysis, Some(&provider), &json!({"uid": core.db.read(|c| Ok(c.query_row("SELECT uid FROM tracks", [], |r| r.get::<_, String>(0))?)).unwrap()})).unwrap();
    assert_eq!(r["status"], "done");

    // the collision seam reads stored spans: the track against itself, offset by 2 s
    let c = vocals_core::vocals_collisions(&core.db, &json!({"a": {"id": id, "position_s": 0.0}, "b": {"id": id, "position_s": 2.0}, "bpm": 120, "bars": 8})).unwrap();
    let c = c.as_array().unwrap();
    assert_eq!(c.len(), 1, "{c:?}");
    assert!((c[0]["start_s"].as_f64().unwrap() - 3.0).abs() < 0.5 && (c[0]["end_s"].as_f64().unwrap() - 7.0).abs() < 0.6, "{c:?}");
}

/// [swcpu] The queue's workers are awake in the app: one of them may take the track between `vocals.get` queueing it and
/// running it. That was answered "no vocal regions were produced", and the deck stayed without its vocal tint.
#[test]
fn a_worker_that_takes_the_track_first_is_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    write_wav_mono(&dir.path().join("m/Synth/Voice.wav"), &tone(64.0, (3.0, 9.0), 1.0));
    let core = Core::open(dir.path().join("core.db")).unwrap();
    let f = core.db.write(|c| library::add_watch_folder(c, dir.path().join("m").to_str().unwrap())).unwrap();
    core.scanner.scan_folder(f).unwrap();
    vocals_core::register_vocals(&core.analysis, None);
    let id: i64 = core.db.read(|c| Ok(c.query_row("SELECT id FROM tracks", [], |r| r.get(0))?)).unwrap();
    core.analysis.start(6);
    let mut failed = 0;
    for _ in 0..25 {
        core.db
            .write(|c| {
                c.execute("DELETE FROM analysis_blobs", [])?;
                c.execute("DELETE FROM analysis_state", [])?;
                Ok(())
            })
            .unwrap();
        // Several takers at once: all but one find the track taken.
        let go = std::sync::Barrier::new(4);
        failed += std::thread::scope(|sc| {
            let asks: Vec<_> = (0..4)
                .map(|_| {
                    sc.spawn(|| {
                        go.wait();
                        let r = vocals_core::vocals_get(&core.db, &core.analysis, None, &json!({"id": id})).unwrap();
                        r["vocals"].is_null() as u32
                    })
                })
                .collect();
            asks.into_iter().map(|a| a.join().unwrap()).sum::<u32>()
        });
    }
    core.analysis.stop();
    assert_eq!(failed, 0, "of 100 asks answered without the vocals");
}
