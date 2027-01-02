//! Analysis job queue. The queue lives in the database (`analysis_state`), so it survives restarts and the app
//! can show per-track, per-kind status ("why is this track not analysed?").
//!
//! Analyzers plug in through [`Analyzer`]. Workers take one track at a time, decode it once (if any queued
//! analyzer wants PCM), run every queued kind for it, and store the results with the lock rules of
//! [`crate::library::put_grid`] / [`crate::library::put_key`] (a user's grid or key is never replaced).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{now_ms, Db};
use crate::library::{self, Beatgrid, KeyResult};
use crate::media::{self, Pcm};
use crate::Result;

/// What an analyzer gets.
pub enum Input<'a> {
    /// Decoded audio: interleaved stereo f32 at the file's rate.
    Pcm(&'a Pcm),
    /// The file itself (read-only!), for analyzers that decode on their own or call out to a worker.
    Path(&'a Path),
}

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub id: i64,
    pub uid: String,
    pub path: PathBuf,
    pub duration_ms: Option<i64>,
    /// The track's current effective BPM (a hint; may be imported / user-set).
    pub bpm: Option<f64>,
}

pub struct Context<'a> {
    pub track: &'a TrackInfo,
    pub cancel: &'a AtomicBool,
    /// Read access for analyzers that build on stored results (auto cues read the active grid and the
    /// user's cues). Results are still returned as `Output`, never written here.
    pub db: &'a Db,
}

impl Context<'_> {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaveformOut {
    /// overview | detail | hires
    pub resolution: String,
    /// e.g. rgb3band_u8
    pub format: String,
    pub bins_per_second: f64,
    #[serde(skip)]
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentOut {
    /// phrase | section
    pub level: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub energy: Option<f64>,
    pub confidence: Option<f64>,
}

/// What an analyzer returns. `Many` lets one analyzer produce several (e.g. grid + key from one pass).
#[derive(Debug, Clone)]
pub enum Output {
    Beatgrid(Beatgrid),
    Key(KeyResult),
    Loudness {
        integrated_lufs: f64,
        true_peak_db: Option<f64>,
        lra: Option<f64>,
    },
    Waveforms(Vec<WaveformOut>),
    /// Replaces the track's analysed segments (user-edited ones stay).
    Segments(Vec<SegmentOut>),
    /// Most representative moment, ms.
    Preview(f64),
    /// Auto cues (`source = 'analyzed'`): replace the track's previous auto cues; user / imported cues are
    /// never touched (`library::put_auto_cues`).
    Cues(Vec<library::Cue>),
    /// Anything else, stored in analysis_blobs under (track, kind).
    Blob {
        kind: String,
        format: String,
        data: Vec<u8>,
    },
    Many(Vec<Output>),
    Nothing,
}

pub trait Analyzer: Send + Sync {
    /// Stable name: "beatgrid", "key", "loudness", "waveform", "structure", ...
    fn kind(&self) -> &str;
    /// Bump when results change meaningfully: older results are re-queued by `enqueue_outdated`.
    fn version(&self) -> u32;
    /// true: gets `Input::Pcm` (decoded once per track, shared). false: gets `Input::Path`.
    fn wants_pcm(&self) -> bool {
        true
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> std::result::Result<Output, String>;
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct QueueStatus {
    pub running: bool,
    pub workers: usize,
    pub kinds: Vec<String>,
    /// kind -> status -> count
    pub counts: HashMap<String, HashMap<String, i64>>,
    pub current: Vec<String>,
    /// [crashproof] Workers are held (a deck is playing): nothing new starts, the running track is put back.
    pub paused: bool,
    /// Why ("playing", ...), for the app's "why" view.
    pub paused_reason: Option<String>,
}

pub struct Queue {
    db: Arc<Db>,
    analyzers: Mutex<Vec<Arc<dyn Analyzer>>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    stop: Arc<AtomicBool>,
    cancel_current: Arc<AtomicBool>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    current: Arc<Mutex<Vec<String>>>,
    paused: Arc<AtomicBool>,
    pause_owners: Mutex<HashSet<String>>,
}

impl Queue {
    pub fn new(db: Arc<Db>) -> Queue {
        // A crash mid-run leaves rows 'running': put them back.
        let _ = db.write(|c| {
            c.execute(
                "UPDATE analysis_state SET status = 'queued' WHERE status = 'running'",
                [],
            )?;
            nothing_found(c, None)
        });
        Queue {
            db,
            analyzers: Mutex::new(Vec::new()),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
            stop: Arc::new(AtomicBool::new(false)),
            cancel_current: Arc::new(AtomicBool::new(false)),
            threads: Mutex::new(Vec::new()),
            current: Arc::new(Mutex::new(Vec::new())),
            paused: Arc::new(AtomicBool::new(false)),
            pause_owners: Mutex::new(HashSet::new()),
        }
    }

    /// Register an analyzer (replaces one of the same kind).
    pub fn register(&self, a: Arc<dyn Analyzer>) {
        let mut v = self.analyzers.lock().unwrap();
        v.retain(|x| x.kind() != a.kind());
        v.push(a);
    }

    pub fn kinds(&self) -> Vec<String> {
        self.analyzers
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.kind().to_string())
            .collect()
    }

    /// Queue `kinds` (empty = every registered kind) for `tracks` (empty = every track with a playable file).
    /// Without `force`, kinds already done at the analyzer's current version are left alone.
    pub fn enqueue(
        &self,
        tracks: &[i64],
        kinds: &[String],
        priority: i64,
        force: bool,
    ) -> Result<usize> {
        let analyzers = self.analyzers.lock().unwrap().clone();
        let chosen: Vec<(String, u32)> = analyzers
            .iter()
            .filter(|a| kinds.is_empty() || kinds.iter().any(|k| k == a.kind()))
            .map(|a| (a.kind().to_string(), a.version()))
            .collect();
        let n = self.db.write(|c| {
            let ids: Vec<i64> = if tracks.is_empty() {
                let mut st = c.prepare("SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0")?;
                let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
                v
            } else {
                tracks.to_vec()
            };
            let now = now_ms();
            let mut n = 0;
            let mut st = c.prepare_cached(
                "INSERT INTO analysis_state (track_id, kind, version, status, priority, queued_at) VALUES (?1, ?2, 0, 'queued', ?3, ?4)
                 ON CONFLICT (track_id, kind) DO UPDATE SET status = 'queued', priority = MAX(priority, excluded.priority), queued_at = excluded.queued_at,
                   error = NULL
                 WHERE ?5 OR (status <> 'running' AND ((status = 'failed' AND COALESCE(error, '') NOT IN (?7, ?8)) OR version < ?6))",
            )?;
            for id in &ids {
                for (k, v) in &chosen {
                    n += st.execute(params![id, k, priority, now, force, v, NO_BEAT, NO_KEY])?;
                }
            }
            Ok(n)
        })?;
        self.notify();
        Ok(n)
    }

    /// Queue every track whose result is missing or older than the registered analyzer's version.
    pub fn enqueue_outdated(&self) -> Result<usize> {
        self.enqueue(&[], &[], 0, false)
    }

    pub fn notify(&self) {
        let (m, cv) = &*self.wake;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }

    /// Start `n` worker threads (no-op if already running).
    pub fn start(&self, n: usize) {
        let mut threads = self.threads.lock().unwrap();
        threads.retain(|t| !t.is_finished());
        if !threads.is_empty() {
            return;
        }
        self.stop.store(false, Ordering::Relaxed);
        for i in 0..n.max(1) {
            let db = self.db.clone();
            let analyzers = self.analyzers.lock().unwrap().clone();
            let wake = self.wake.clone();
            let stop = self.stop.clone();
            let cancel = self.cancel_current.clone();
            let current = self.current.clone();
            let paused = self.paused.clone();
            threads.push(
                std::thread::Builder::new()
                    .name(format!("summit-analysis-{i}"))
                    .spawn(move || {
                        background_priority();
                        worker(db, analyzers, wake, stop, cancel, current, paused)
                    })
                    .expect("spawn analysis worker"),
            );
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.cancel_current.store(true, Ordering::Relaxed);
        self.notify();
        for t in self.threads.lock().unwrap().drain(..) {
            let _ = t.join();
        }
        self.cancel_current.store(self.paused.load(Ordering::SeqCst), Ordering::Relaxed);
    }

    /// [crashproof] Hold the workers while a deck plays or Live Mode is active.
    /// Uses owner-keyed refcounting (`reason`, defaulting to `"default"`) so distinct callers
    /// such as `"live"` and `"playing"` never clear each other's hold.
    pub fn set_paused(&self, on: bool, reason: Option<String>) {
        let owner = reason.unwrap_or_else(|| "default".to_string());
        let now_paused = {
            let mut owners = self.pause_owners.lock().unwrap_or_else(|e| e.into_inner());
            if on {
                owners.insert(owner);
            } else {
                owners.remove(&owner);
            }
            !owners.is_empty()
        };
        let was = self.paused.swap(now_paused, Ordering::SeqCst);
        if now_paused {
            self.cancel_current.store(true, Ordering::SeqCst);
        } else if was {
            self.cancel_current.store(false, Ordering::SeqCst);
            self.notify();
        }
    }

    fn current_pause_reason(&self) -> Option<String> {
        let owners = self.pause_owners.lock().unwrap_or_else(|e| e.into_inner());
        if owners.is_empty() {
            return None;
        }
        if owners.contains("live") {
            return Some("live".to_string());
        }
        let mut sorted: Vec<&str> = owners.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        Some(sorted.join(","))
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn running(&self) -> bool {
        self.workers() > 0
    }

    /// Workers that are alive.
    fn workers(&self) -> usize {
        self.threads.lock().unwrap().iter().filter(|t| !t.is_finished()).count()
    }

    /// Remove queued work (running jobs finish).
    pub fn clear(&self) -> Result<usize> {
        self.db.write(|c| {
            let n = c.execute(
                "DELETE FROM analysis_state WHERE status = 'queued' AND version = 0",
                [],
            )? + c.execute(
                "UPDATE analysis_state SET status = 'done' WHERE status = 'queued'",
                [],
            )?;
            nothing_found(c, None)?;
            Ok(n)
        })
    }

    pub fn status(&self) -> Result<QueueStatus> {
        let counts = self.db.read(|c| {
            let mut st = c.prepare_cached(
                "SELECT kind, status, COUNT(*) FROM analysis_state GROUP BY kind, status",
            )?;
            let mut m: HashMap<String, HashMap<String, i64>> = HashMap::new();
            for r in st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })? {
                let (k, s, n) = r?;
                m.entry(k).or_default().insert(s, n);
            }
            Ok(m)
        })?;
        Ok(QueueStatus {
            running: self.running(),
            workers: self.workers(),
            kinds: self.kinds(),
            counts,
            current: self.current.lock().unwrap().clone(),
            paused: self.paused.load(Ordering::SeqCst),
            paused_reason: self.current_pause_reason(),
        })
    }

    /// Run `kinds` for one track now, on the calling thread ("Regenerate" in the app): queued with `force` and
    /// processed here, with the same storage rules as the workers. Returns false when paused (Live Mode or
    /// playback hold, ADR-0014) or when a worker had already picked the track up.
    pub fn run_now(&self, track: i64, kinds: &[String]) -> Result<bool> {
        if self.paused.load(Ordering::SeqCst) {
            return Ok(false);
        }
        self.enqueue(&[track], kinds, 1000, true)?;
        let analyzers: Vec<Arc<dyn Analyzer>> = self
            .analyzers
            .lock()
            .unwrap()
            .iter()
            .filter(|a| kinds.is_empty() || kinds.iter().any(|k| k == a.kind()))
            .cloned()
            .collect();
        match claim_where(&self.db, &analyzers, Some(track))? {
            Some((t, k)) => {
                let res = process(&self.db, &analyzers, &t, &k, &self.cancel_current);
                if let Err(e) = &res {
                    if !self.paused.load(Ordering::SeqCst) && !self.cancel_current.load(Ordering::Relaxed) {
                        let _ = give_up(&self.db, t.id, &not_saved(e));
                    }
                }
                res?;
                if self.paused.load(Ordering::SeqCst) {
                    return Ok(false);
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Run everything queued on the calling thread until the queue is empty (tests, CLI).
    pub fn run_until_empty(&self) -> Result<usize> {
        let analyzers = self.analyzers.lock().unwrap().clone();
        let cancel = AtomicBool::new(false);
        let mut n = 0;
        while let Some((t, kinds)) = claim(&self.db, &analyzers)? {
            process(&self.db, &analyzers, &t, &kinds, &cancel).inspect_err(|e| drop(give_up(&self.db, t.id, &not_saved(e))))?;
            n += 1;
        }
        Ok(n)
    }
}

fn worker(
    db: Arc<Db>,
    analyzers: Vec<Arc<dyn Analyzer>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    current: Arc<Mutex<Vec<String>>>,
    paused: Arc<AtomicBool>,
) {
    // Songs whose result the database didn't take, and couldn't be told so either (a full disk, a locked file).
    let mut unsaved: Vec<(i64, String)> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        unsaved.retain(|(t, e)| give_up(&db, *t, e).is_err());
        // [crashproof] held while a deck plays: claim nothing, sleep until resumed (or 1 s, to see `stop`)
        let next = if paused.load(Ordering::SeqCst) { Ok(None) } else { claim(&db, &analyzers) };
        match next {
            Ok(Some((t, kinds))) => {
                current.lock().unwrap_or_else(|e| e.into_inner()).push(t.uid.clone());
                // A song that crashes the analysis fails; the worker goes on with the next one.
                let why = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process(&db, &analyzers, &t, &kinds, &cancel))) {
                    Ok(Ok(())) => None,
                    Ok(Err(e)) => Some(not_saved(&e)),
                    Err(_) => Some("the analysis crashed on this file".to_string()),
                };
                if let Some(why) = why {
                    if give_up(&db, t.id, &why).is_err() {
                        unsaved.push((t.id, why));
                    }
                }
                current.lock().unwrap_or_else(|e| e.into_inner()).retain(|u| u != &t.uid);
            }
            Ok(None) | Err(_) => {
                let (m, cv) = &*wake;
                let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                if !*g {
                    let wait = if paused.load(Ordering::SeqCst) { 1 } else { 5 };
                    g = cv
                        .wait_timeout(g, std::time::Duration::from_secs(wait))
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                *g = false;
            }
        }
    }
}

fn not_saved(e: &crate::Error) -> String {
    format!("the result couldn't be saved: {e}")
}

/// What still says 'running' for a track nobody works on any more has failed.
fn give_up(db: &Db, track: i64, why: &str) -> Result<()> {
    db.write(|c| {
        c.execute(
            "UPDATE analysis_state SET status = 'failed', error = ?3, finished_at = ?2 WHERE track_id = ?1 AND status = 'running'",
            params![track, now_ms(), why],
        )?;
        Ok(())
    })
}

const NO_BEAT: &str = "no steady beat found: set the beat grid by hand if the song has one";
const NO_KEY: &str = "no key found: set it by hand if the song has one";

/// The analysis ran and found no beat / no key: that is a failure to show, unless the track has one from elsewhere
/// (set by hand, imported). It isn't tried again by itself: the same version finds the same. `track`: only that one.
pub(crate) fn nothing_found(c: &rusqlite::Connection, track: Option<i64>) -> Result<()> {
    for (kind, table, why) in [
        ("beatgrid", "beatgrids", NO_BEAT),
        ("key", "track_keys", NO_KEY),
    ] {
        c.execute(
            &format!(
                "UPDATE analysis_state SET status = 'failed', error = ?1 WHERE kind = ?2 AND status = 'done' AND (?3 IS NULL OR track_id = ?3)
                   AND NOT EXISTS (SELECT 1 FROM {table} x WHERE x.track_id = analysis_state.track_id)"
            ),
            params![why, kind, track],
        )?;
        c.execute(
            &format!(
                "UPDATE analysis_state SET status = 'done', error = NULL WHERE kind = ?2 AND status = 'failed' AND error = ?1 AND (?3 IS NULL OR track_id = ?3)
                   AND EXISTS (SELECT 1 FROM {table} x WHERE x.track_id = analysis_state.track_id)"
            ),
            params![why, kind, track],
        )?;
    }
    Ok(())
}

/// Claim the highest-priority queued track and all its queued kinds that have an analyzer.
fn claim(db: &Db, analyzers: &[Arc<dyn Analyzer>]) -> Result<Option<(TrackInfo, Vec<String>)>> {
    claim_where(db, analyzers, None)
}

fn claim_where(db: &Db, analyzers: &[Arc<dyn Analyzer>], only: Option<i64>) -> Result<Option<(TrackInfo, Vec<String>)>> {
    let known: Vec<String> = analyzers.iter().map(|a| a.kind().to_string()).collect();
    if known.is_empty() {
        return Ok(None);
    }
    let kinds_json = serde_json::to_string(&known)?;
    // An idle worker asks every few seconds: a read (the queue's own partial index), so it never takes the write
    // lock from the app when there is nothing to do.
    let waiting: bool = db.read(|c| {
        Ok(c.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM analysis_state a WHERE a.status = 'queued' AND a.kind IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR a.track_id = ?2))",
        )?
        .query_row(params![&kinds_json, only], |r| r.get(0))?)
    })?;
    if !waiting {
        return Ok(None);
    }
    db.write(|c| {
        let row: Option<(i64, String, Option<String>, Option<i64>, Option<f64>, Option<String>)> = c
            .query_row(
                "SELECT t.id, t.uid, f.path, t.duration_ms, t.bpm, f.status FROM analysis_state a JOIN tracks t ON t.id = a.track_id
                 LEFT JOIN files f ON f.id = t.file_id
                 WHERE a.status = 'queued' AND a.kind IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR a.track_id = ?2)
                 ORDER BY a.priority DESC, a.queued_at LIMIT 1",
                params![&kinds_json, only],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let Some((id, uid, path, duration_ms, bpm, fstatus)) = row else { return Ok(None) };
        let now = now_ms();
        let mut st = c.prepare_cached(
            "UPDATE analysis_state SET status = 'running', started_at = ?2, attempts = attempts + 1
             WHERE track_id = ?1 AND status = 'queued' AND kind IN (SELECT value FROM json_each(?3)) RETURNING kind",
        )?;
        let kinds = st.query_map(params![id, now, kinds_json], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        drop(st);
        if path.is_none() || fstatus.as_deref() != Some("ok") {
            c.execute(
                "UPDATE analysis_state SET status = 'failed', error = 'file missing', finished_at = ?2 WHERE track_id = ?1 AND status = 'running'",
                params![id, now],
            )?;
            return Ok(Some((TrackInfo { id, uid, path: PathBuf::new(), duration_ms, bpm }, vec![])));
        }
        Ok(Some((TrackInfo { id, uid, path: PathBuf::from(path.unwrap()), duration_ms, bpm }, kinds)))
    })
}

fn process(
    db: &Db,
    analyzers: &[Arc<dyn Analyzer>],
    t: &TrackInfo,
    kinds: &[String],
    cancel: &AtomicBool,
) -> Result<()> {
    if kinds.is_empty() {
        return Ok(());
    }
    let chosen: Vec<&Arc<dyn Analyzer>> = analyzers
        .iter()
        .filter(|a| kinds.iter().any(|k| k == a.kind()))
        .collect();
    let input_hash: Option<String> = db.read(|c| {
        Ok(c.query_row(
            "SELECT content_hash FROM files f JOIN tracks t ON t.file_id = f.id WHERE t.id = ?",
            [t.id],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
    })?;
    let pcm = if chosen.iter().any(|a| a.wants_pcm()) {
        Some(media::decode(&t.path))
    } else {
        None
    };
    let cx = Context { track: t, cancel, db };
    let mut unsaved = None;
    for a in chosen {
        if cancel.load(Ordering::SeqCst) {
            // [crashproof] paused / stopping: the kinds not run yet go back to the queue
            db.write(|c| {
                c.execute("UPDATE analysis_state SET status = 'queued' WHERE track_id = ?1 AND status = 'running'", [t.id])?;
                Ok(())
            })?;
            break;
        }
        let t0 = std::time::Instant::now();
        let res = if a.wants_pcm() {
            match pcm.as_ref().unwrap() {
                Ok(p) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    a.run(Input::Pcm(p), &cx)
                }))
                .unwrap_or_else(|_| Err("analyzer panicked".into())),
                Err(e) => Err(format!("decode: {e}")),
            }
        } else {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                a.run(Input::Path(&t.path), &cx)
            }))
            .unwrap_or_else(|_| Err("analyzer panicked".into()))
        };
        let ms = t0.elapsed().as_millis() as i64;
        let kind = a.kind().to_string();
        let version = a.version();
        let saved = db.write(|c| {
            match &res {
                Ok(out) => {
                    store(c, t.id, version, out)?;
                    c.execute(
                        "UPDATE analysis_state SET status = 'done', version = ?3, error = NULL, finished_at = ?4, run_ms = ?5, input_hash = ?6
                         WHERE track_id = ?1 AND kind = ?2",
                        params![t.id, kind, version, now_ms(), ms, input_hash],
                    )?;
                    nothing_found(c, Some(t.id))?;
                }
                // [crashproof] cancelled (paused for playback, Live mode, quit): back in the queue, not a failure
                Err(_) if cancel.load(Ordering::SeqCst) => {
                    c.execute(
                        "UPDATE analysis_state SET status = 'queued' WHERE track_id = ?1 AND kind = ?2 AND status = 'running'",
                        params![t.id, kind],
                    )?;
                }
                Err(e) => {
                    c.execute(
                        "UPDATE analysis_state SET status = 'failed', error = ?3, finished_at = ?4, run_ms = ?5 WHERE track_id = ?1 AND kind = ?2",
                        params![t.id, kind, e, now_ms(), ms],
                    )?;
                }
            }
            Ok(())
        });
        // The other kinds may still be saved.
        if let Err(e) = saved {
            unsaved.get_or_insert(e);
        }
    }
    unsaved.map_or(Ok(()), Err)
}

/// Store an analyzer's output (within a write transaction).
pub fn store(c: &rusqlite::Connection, track: i64, version: u32, out: &Output) -> Result<()> {
    let now = now_ms();
    match out {
        Output::Beatgrid(g) => {
            let mut g = g.clone();
            // (A stored row that comes back corrected, from the cue analyzer, stays the version it was made by.)
            if g.id == 0 {
                g.analyzer_version = Some(version as i64);
            }
            let old: Option<(f64, f64)> = c
                .query_row("SELECT bpm, first_beat_ms FROM beatgrids WHERE track_id = ? AND source = 'analyzed'", [track], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            library::put_grid(c, track, "analyzed", &g)?;
            // Sections and cues sit on the grid's bar lines: when those move, finished ones are made again
            // (last in the queue). In a run that has "structure" too it is 'running' here and comes next anyway.
            let moved = old.is_some_and(|(bpm, first)| {
                let bar = 60_000.0 * g.beats_per_bar.max(1) as f64 / g.bpm.max(1.0);
                let d = (g.first_beat_ms - first).rem_euclid(bar);
                (g.bpm / bpm - 1.0).abs() > 0.002 || d.min(bar - d) > 0.1 * bar
            });
            if moved {
                c.execute(
                    "UPDATE analysis_state SET status = 'queued', priority = -1, queued_at = ?2 WHERE track_id = ?1 AND kind = 'structure' AND status = 'done'",
                    params![track, now],
                )?;
            }
        }
        Output::Key(k) => {
            let mut k = k.clone();
            k.analyzer_version = Some(version as i64);
            library::put_key(c, track, "analyzed", &k)?;
        }
        Output::Loudness {
            integrated_lufs,
            true_peak_db,
            lra,
        } => {
            c.execute(
                "INSERT OR REPLACE INTO loudness (track_id, integrated_lufs, true_peak_db, lra, analyzer_version, measured_at) VALUES (?,?,?,?,?,?)",
                params![track, integrated_lufs, true_peak_db, lra, version, now],
            )?;
            c.execute(
                "UPDATE tracks SET lufs = ? WHERE id = ?",
                params![integrated_lufs, track],
            )?;
        }
        Output::Waveforms(ws) => {
            for w in ws {
                c.execute(
                    "INSERT INTO waveforms (track_id, resolution, format, bins_per_second, data, analyzer_version) VALUES (?,?,?,?,?,?)
                     ON CONFLICT (track_id, resolution) DO UPDATE SET format = excluded.format, bins_per_second = excluded.bins_per_second,
                       data = excluded.data, analyzer_version = excluded.analyzer_version",
                    params![track, w.resolution, w.format, w.bins_per_second, w.data, version],
                )?;
            }
        }
        Output::Segments(segs) => {
            c.execute(
                "DELETE FROM segments WHERE track_id = ? AND source = 'analyzed'",
                [track],
            )?;
            for s in segs {
                c.execute(
                    "INSERT INTO segments (track_id, level, start_ms, end_ms, kind, label, energy, confidence, source, analyzer_version)
                     VALUES (?,?,?,?,?,?,?,?,'analyzed',?)",
                    params![track, s.level, s.start_ms, s.end_ms, s.kind, s.label, s.energy, s.confidence, version],
                )?;
            }
        }
        Output::Cues(cues) => {
            library::put_auto_cues(c, track, cues)?;
        }
        Output::Preview(ms) => {
            c.execute(
                "UPDATE tracks SET preview_ms = ? WHERE id = ?",
                params![ms, track],
            )?;
        }
        Output::Blob { kind, format, data } => {
            c.execute(
                "INSERT OR REPLACE INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (?,?,?,?,?,?)",
                params![track, kind, format, data, version, now],
            )?;
        }
        Output::Many(v) => {
            for o in v {
                store(c, track, version, o)?;
            }
        }
        Output::Nothing => {}
    }
    Ok(())
}

/// Analysis runs in the background: on macOS the worker threads take the "background" scheduling band (lowest
/// CPU priority, throttled disk reads), so playback, Perform and the UI always come first.
fn background_priority() {
    let _ = crate::db::set_thread_io_throttle();
    #[cfg(target_os = "macos")]
    {
        // [perfwave] The QoS class FIRST: once darwin-bg is set (setpriority) the thread is opted out of QoS and
        // pthread_set_qos_class_self_np fails with EPERM, so the class read back as 0 ("unspecified") and the threads
        // a worker starts (Beat This!, analyze_batch copy it) ran at QOS_CLASS_DEFAULT beside the UI.
        // Background QoS already brings darwin-bg's lowest CPU band and throttled disk reads.
        extern "C" {
            fn pthread_set_qos_class_self_np(qos: u32, rel: i32) -> i32;
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        const PRIO_DARWIN_THREAD: i32 = 3;
        const PRIO_DARWIN_BG: i32 = 0x1000;
        // SAFETY: change only the calling thread's scheduling class.
        unsafe {
            if pthread_set_qos_class_self_np(0x09, 0) != 0 {
                // QOS_CLASS_BACKGROUND refused: at least the darwin background band
                setpriority(PRIO_DARWIN_THREAD, 0, PRIO_DARWIN_BG);
            }
        }
    }
}

/// [r35] A library scan (every changed file is read and hashed, on several threads) runs below the UI and the decks:
/// new threads start at the default class, right under the UI, and don't inherit their parent's.
pub(crate) fn utility_priority() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos: u32, rel: i32) -> i32;
        }
        // SAFETY: changes only the calling thread's scheduling class (QOS_CLASS_UTILITY).
        unsafe {
            pthread_set_qos_class_self_np(0x11, 0);
        }
    }
}

#[cfg(test)]
mod live_pause_tests {
    use super::*;

    #[test]
    fn paused_queue_blocks_run_now() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::open(dir.path().join("core.db")).unwrap());
        let q = Queue::new(db);
        q.set_paused(true, Some("live".into()));
        assert!(!q.run_now(1, &["structure".into()]).unwrap());
    }

    #[test]
    fn live_and_playing_pause_owners_do_not_clobber_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Db::open(dir.path().join("core.db")).unwrap());
        let q = Queue::new(db);
        assert!(!q.paused());
        assert_eq!(q.current_pause_reason(), None);

        q.set_paused(true, Some("live".into()));
        assert!(q.paused());
        assert_eq!(q.current_pause_reason().as_deref(), Some("live"));

        q.set_paused(true, Some("playing".into()));
        assert!(q.paused());
        assert_eq!(q.current_pause_reason().as_deref(), Some("live"));

        q.set_paused(false, Some("playing".into()));
        assert!(q.paused(), "releasing playing must not clear live hold");
        assert_eq!(q.current_pause_reason().as_deref(), Some("live"));

        q.set_paused(false, Some("live".into()));
        assert!(!q.paused());
        assert_eq!(q.current_pause_reason(), None);
    }
}
