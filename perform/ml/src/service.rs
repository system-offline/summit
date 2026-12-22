//! The ML service for one core database: the embedding analyzer on the job queue, the in-memory index, map
//! placement of new tracks, pause/resume (Live mode), and the `ml.*` JSON methods (`api`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant};

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use summit_core::db::now_ms;
use summit_core::jobs::{Analyzer, Context, Input, Output, Queue};
use summit_core::Db;

use crate::index::{self, f32_blob, Index};
use crate::{embed, layout, models};

pub const KIND: &str = "embed";
/// Bump when the stored embeddings would change (re-queues every track).
pub const VERSION: u32 = 1;

#[derive(Debug, Default, Clone, Serialize)]
pub struct LastJob {
    pub uid: String,
    pub audio_s: f64,
    pub resample_ms: f64,
    pub clap_prep_ms: f64,
    pub clap_model_ms: f64,
    pub effnet_prep_ms: f64,
    pub effnet_model_ms: f64,
    pub total_ms: f64,
    pub placed: bool,
}

pub struct Service {
    pub db: Arc<Db>,
    index: RwLock<Option<Arc<Index>>>,
    paused: AtomicBool,
    embedded: AtomicU64,
    last: Mutex<Option<LastJob>>,
    last_search_ms: Mutex<Option<f64>>,
}

/// Weak: a closed core (its job queue holds the strong reference through the analyzer) frees its service and with
/// it the database connection. Holding it strongly leaked the import's connection, so the first-run import deleted
/// a live WAL and the real open then failed with "disk I/O error" (retirepy, 2026-12-18).
fn registry() -> &'static Mutex<HashMap<PathBuf, Weak<Service>>> {
    static R: OnceLock<Mutex<HashMap<PathBuf, Weak<Service>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// The service for a database (one per open database; created on first use).
pub fn service(db: &Arc<Db>) -> Arc<Service> {
    let mut r = registry().lock().unwrap();
    let key = db.path().to_path_buf();
    if let Some(s) = r.get(&key).and_then(Weak::upgrade) {
        if Arc::ptr_eq(&s.db, db) {
            return s;
        }
    }
    let s = Arc::new(Service {
        db: db.clone(),
        index: RwLock::new(None),
        paused: AtomicBool::new(false),
        embedded: AtomicU64::new(0),
        last: Mutex::new(None),
        last_search_ms: Mutex::new(None),
    });
    r.insert(key, Arc::downgrade(&s));
    s
}

/// Register the embedding analyzer on the core's job queue. Tracks whose embeddings were imported (the Python
/// era) are marked done at the current version, so they are never re-embedded unless forced.
pub fn register(db: &Arc<Db>, queue: &Queue) -> summit_core::Result<()> {
    let svc = service(db);
    queue.register(Arc::new(EmbedAnalyzer { svc }));
    mark_imported_done(db)?;
    Ok(())
}

fn mark_imported_done(db: &Db) -> summit_core::Result<usize> {
    db.write(|c| {
        Ok(c.execute(
            "INSERT INTO analysis_state (track_id, kind, version, status, queued_at, finished_at)
             SELECT a.track_id, ?1, ?2, 'done', ?3, ?3 FROM embeddings a JOIN embeddings b ON b.track_id = a.track_id AND b.kind = 'effnet'
             WHERE a.kind = 'clap'
             ON CONFLICT (track_id, kind) DO NOTHING",
            params![KIND, VERSION, now_ms()],
        )?)
    })
}

/// Queue (low priority) every library track without both embeddings.
pub fn queue_missing(db: &Db) -> summit_core::Result<usize> {
    db.write(|c| {
        Ok(c.execute(
            "INSERT INTO analysis_state (track_id, kind, version, status, priority, queued_at)
             SELECT t.id, ?1, 0, 'queued', -1, ?2 FROM tracks t JOIN files f ON f.id = t.file_id
             WHERE f.status = 'ok' AND t.hidden = 0
               AND (t.duration_ms IS NULL OR t.duration_ms BETWEEN ?3 AND ?4)
               AND NOT (EXISTS (SELECT 1 FROM embeddings e WHERE e.track_id = t.id AND e.kind = 'clap')
                    AND EXISTS (SELECT 1 FROM embeddings e WHERE e.track_id = t.id AND e.kind = 'effnet'))
             ON CONFLICT (track_id, kind) DO UPDATE SET status = 'queued', error = NULL, queued_at = excluded.queued_at
               WHERE analysis_state.status = 'failed'",
            params![KIND, now_ms(), index::MIN_DURATION_MS, index::MAX_DURATION_MS],
        )?)
    })
}

impl Service {
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    pub fn set_paused(&self, p: bool) {
        self.paused.store(p, Ordering::Relaxed);
    }

    /// The index, rebuilt if the embeddings changed since it was built.
    pub fn index(&self) -> summit_core::Result<Arc<Index>> {
        let stamp = self.db.read(|c| Ok(index::stamp(c)?))?;
        if let Some(ix) = self.index.read().unwrap().as_ref() {
            if ix.stamp == stamp {
                return Ok(ix.clone());
            }
        }
        let ix = Arc::new(self.db.read(|c| Ok(Index::build(c)?))?);
        *self.index.write().unwrap() = Some(ix.clone());
        Ok(ix)
    }

    pub fn note_search_ms(&self, ms: f64) {
        *self.last_search_ms.lock().unwrap() = Some(ms);
    }

    /// Embed one decoded track and store it (embeddings, CLAP windows, preview point if none), then place it on the
    /// map. Called by the analyzer; also usable directly.
    pub fn embed_and_store(&self, track_id: i64, uid: &str, samples: &[f32], rate: u32, channels: u16) -> Result<LastJob, String> {
        self.embed_and_store_until(track_id, uid, samples, rate, channels, &|| false)
    }

    fn embed_and_store_until(&self, track_id: i64, uid: &str, samples: &[f32], rate: u32, channels: u16, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<LastJob, String> {
        let t0 = Instant::now();
        let r = embed::track_until(samples, rate, channels, cancelled)?;
        let now = now_ms();
        self.db
            .write(|c| {
                let mut st = c.prepare_cached(
                    "INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (?,?,?,?,?,?)
                     ON CONFLICT (track_id, kind) DO UPDATE SET model = excluded.model, dim = excluded.dim, vec = excluded.vec,
                       updated_at = excluded.updated_at",
                )?;
                st.execute(params![track_id, "clap", models::CLAP_MODEL, r.clap.mean.len() as i64, f32_blob(&r.clap.mean), now])?;
                st.execute(params![track_id, "effnet", models::EFFNET_MODEL, r.effnet.len() as i64, f32_blob(&r.effnet), now])?;
                c.execute("DELETE FROM embedding_windows WHERE track_id = ? AND kind = 'clap'", [track_id])?;
                for (i, (off, v)) in r.clap.windows.iter().enumerate() {
                    c.execute(
                        "INSERT INTO embedding_windows (track_id, kind, idx, offset_ms, vec) VALUES (?, 'clap', ?, ?, ?)",
                        params![track_id, i as i64, off * 1000.0, f32_blob(v)],
                    )?;
                }
                c.execute("UPDATE tracks SET preview_ms = ? WHERE id = ? AND preview_ms IS NULL", params![r.clap.audition_s * 1000.0, track_id])?;
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        self.embedded.fetch_add(1, Ordering::Relaxed);
        let placed = self.place(&[track_id]).map(|rep| rep.placed.values().sum::<usize>() > 0).unwrap_or(false);
        let frames = samples.len() / channels.max(1) as usize;
        let job = LastJob {
            uid: uid.to_string(),
            audio_s: frames as f64 / rate.max(1) as f64,
            resample_ms: r.resample_ms,
            clap_prep_ms: r.clap.timings.prep_ms,
            clap_model_ms: r.clap.timings.model_ms,
            effnet_prep_ms: r.effnet_timings.prep_ms,
            effnet_model_ms: r.effnet_timings.model_ms,
            total_ms: t0.elapsed().as_secs_f64() * 1e3,
            placed,
        };
        *self.last.lock().unwrap() = Some(job.clone());
        Ok(job)
    }

    /// Place tracks without a map point (all, or just `only`).
    pub fn place(&self, only: &[i64]) -> summit_core::Result<layout::LayoutReport> {
        let ix = self.index()?;
        let only = (!only.is_empty()).then_some(only);
        self.db.write(|c| Ok(layout::place_unplaced(c, &ix, only)?))
    }

    pub fn status(&self, queue: Option<&Queue>) -> summit_core::Result<serde_json::Value> {
        let file = |p: PathBuf| {
            let size = std::fs::metadata(&p).map(|m| m.len()).ok();
            serde_json::json!({"path": p.to_string_lossy(), "present": size.is_some(), "mb": size.map(|s| (s as f64 / 1e6 * 10.0).round() / 10.0)})
        };
        const LIB: &str = "t.hidden = 0 AND EXISTS (SELECT 1 FROM files f WHERE f.id = t.file_id AND f.status = 'ok')";
        let counts = self.db.read(|c| {
            let q = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
            Ok(serde_json::json!({
                // Every count is over the library (tracks whose file is present and not hidden), so the numbers add
                // up against "library": a missing file's old fingerprint is neither "embedded" nor "unplaced" (it
                // showed as "1 to analyze" in the top bar while Settings said everything was done).
                "library": q(&format!("SELECT COUNT(*) FROM tracks t WHERE {LIB}")),
                "embedded": q(&format!("SELECT COUNT(*) FROM embeddings e JOIN tracks t ON t.id = e.track_id WHERE e.kind = 'clap' AND {LIB}")),
                "queued": q(&format!("SELECT COUNT(*) FROM analysis_state a JOIN tracks t ON t.id = a.track_id WHERE a.kind = 'embed' AND a.status IN ('queued','running') AND {LIB}")),
                "failed": q(&format!("SELECT COUNT(*) FROM analysis_state a JOIN tracks t ON t.id = a.track_id WHERE a.kind = 'embed' AND a.status = 'failed' AND {LIB}")),
                "unplaced": q(&format!("SELECT COUNT(*) FROM embeddings e JOIN tracks t ON t.id = e.track_id WHERE e.kind = 'clap' AND {LIB} AND NOT EXISTS (SELECT 1 FROM map_points p WHERE p.track_id = e.track_id)")),
            }))
        })?;
        let ix = self.index.read().unwrap().clone();
        let registered = queue.map(|q| q.kinds().iter().any(|k| k == KIND));
        Ok(serde_json::json!({
            "runtime": "ONNX Runtime (in-process, CPU)",
            "python": false,
            "paused": self.paused(),
            "registered": registered,
            "models": {
                "clap_audio": file(models::clap_audio_path()),
                "clap_text": file(models::clap_text_path()),
                "tokenizer": file(models::tokenizer_path()),
                "effnet": file(models::effnet_path()),
                "dir": models::models_dir().to_string_lossy(),
                "clap": models::CLAP_MODEL,
                "effnet_name": models::EFFNET_MODEL,
            },
            "counts": counts,
            "index": ix.map(|ix| serde_json::json!({"tracks": ix.ids.len(), "spaces": ix.spaces.keys().collect::<Vec<_>>(), "build_ms": ix.build_ms})),
            "embedded_this_session": self.embedded.load(Ordering::Relaxed),
            "last_job": serde_json::to_value(&*self.last.lock().unwrap())?,
            "last_search_ms": *self.last_search_ms.lock().unwrap(),
        }))
    }

    /// The "why" view for one track: its embeddings, windows, map point and the neighbours that placed it.
    pub fn track(&self, uid: &str) -> summit_core::Result<serde_json::Value> {
        let ix = self.index()?;
        let id: Option<i64> = self.db.read(|c| Ok(c.query_row("SELECT id FROM tracks WHERE uid = ?", [uid], |r| r.get(0)).optional()?))?;
        let Some(id) = id else { return Err("no such track".into()) };
        self.db.read(|c| {
            let mut st = c.prepare("SELECT kind, model, dim, updated_at FROM embeddings WHERE track_id = ?")?;
            let embs: Vec<serde_json::Value> = st
                .query_map([id], |r| {
                    Ok(serde_json::json!({"kind": r.get::<_, String>(0)?, "model": r.get::<_, Option<String>>(1)?, "dim": r.get::<_, i64>(2)?, "updated_at": r.get::<_, i64>(3)?}))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut st = c.prepare("SELECT offset_ms FROM embedding_windows WHERE track_id = ? AND kind = 'clap' ORDER BY idx")?;
            let wins: Vec<f64> = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let state = c
                .query_row(
                    "SELECT status, version, error, run_ms, finished_at FROM analysis_state WHERE track_id = ? AND kind = ?",
                    params![id, KIND],
                    |r| {
                        Ok(serde_json::json!({"status": r.get::<_, String>(0)?, "version": r.get::<_, i64>(1)?, "error": r.get::<_, Option<String>>(2)?,
                            "run_ms": r.get::<_, Option<i64>>(3)?, "finished_at": r.get::<_, Option<i64>>(4)?}))
                    },
                )
                .optional()?;
            let mut map = serde_json::Map::new();
            for space in ix.spaces.keys() {
                let pts = layout::points(c, space)?;
                let Some(&i) = ix.pos.get(&id) else { continue };
                let p = pts.get(&id).copied();
                // the neighbours that would place it (and did, if it was placed natively)
                let placed: Vec<Option<layout::Point>> = ix.ids.iter().map(|t| if *t == id { None } else { pts.get(t).copied() }).collect();
                let why = layout::place(&ix, space, i, &placed, &HashMap::new());
                map.insert(
                    space.clone(),
                    serde_json::json!({
                        "point": p.map(|p| serde_json::json!({"x": p.x, "y": p.y, "cluster": p.cluster, "family": p.family})),
                        "neighbours": why.map(|w| w.neighbours.into_iter().take(8).map(|(u, s, w)| serde_json::json!({"uid": u, "cos": s, "weight": w})).collect::<Vec<_>>()),
                    }),
                );
            }
            Ok(serde_json::json!({
                "in_index": ix.pos.contains_key(&id),
                "embeddings": embs,
                "windows_ms": wins,
                "state": state,
                "map": map,
            }))
        })
    }
}

pub struct EmbedAnalyzer {
    svc: Arc<Service>,
}

impl Analyzer for EmbedAnalyzer {
    fn kind(&self) -> &str {
        KIND
    }
    fn version(&self) -> u32 {
        VERSION
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        // Live mode: hold the job (the queue's cancel still ends it)
        while self.svc.paused() {
            if cx.cancelled() {
                return Err("cancelled".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let Input::Pcm(p) = input else { return Err("needs PCM".into()) };
        let dur_ms = (p.frames() as f64 / p.sample_rate.max(1) as f64 * 1000.0) as i64;
        if !(index::MIN_DURATION_MS..=index::MAX_DURATION_MS).contains(&dur_ms) {
            // samples / stingers and DJ mixes stay off the map (as in the Python app)
            return Ok(Output::Nothing);
        }
        self.svc.embed_and_store_until(cx.track.id, &cx.track.uid, &p.samples, p.sample_rate, p.channels, &|| cx.cancelled())?;
        Ok(Output::Nothing)
    }
}
