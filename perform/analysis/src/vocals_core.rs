//! [vocals] The vocal-regions analyzer on summit_core's job queue, and its methods
//! (`vocals.get`, `vocals.collisions`). See perform/VOCALS.md.
//!
//! Never queued in bulk: `analysis.queue_missing` leaves the kind out, and it only runs when a track's
//! vocals are asked for (`vocals.get`, on deck load / in the Grid & Cue editor) or with
//! `analysis.run_now`. A track whose stored spans came from the mix is analysed again, from the stem,
//! as soon as its stems are prepared (checked on every `vocals.get`: one stat of meta.json).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use summit_core::jobs::{Analyzer, Context, Input, Output};

use crate::vocals::{self, VocalSource, Vocals, VOCALS_KIND, VOCALS_VERSION};

/// A prepared vocal stem: the FLAC, the factor its samples were scaled by (stored = stem × scale) and
/// the stem's level against the mix (dB), when known.
#[derive(Clone, Debug)]
pub struct VocalStem {
    pub path: PathBuf,
    pub scale: f32,
    pub rel_mix_db: Option<f32>,
}

/// Finds a track's prepared vocal stem (None = no stems: the mix detector runs). Supplied by the app
/// (`perform_ffi` reads the stems cache; cheap: no decoding).
pub type VocalStemProvider = Arc<dyn Fn(&Path) -> Option<VocalStem> + Send + Sync>;

pub struct VocalsAnalyzer {
    pub stems: Option<VocalStemProvider>,
}

impl Analyzer for VocalsAnalyzer {
    fn kind(&self) -> &str {
        VOCALS_KIND
    }
    fn version(&self) -> u32 {
        VOCALS_VERSION
    }
    /// Decodes on its own: the vocal stem when there is one (the mix isn't needed), else the mix.
    fn wants_pcm(&self) -> bool {
        false
    }
    fn run(&self, input: Input<'_>, cx: &Context<'_>) -> Result<Output, String> {
        if cx.cancelled() {
            return Err("cancelled".into());
        }
        let path = match input {
            Input::Path(p) => p.to_path_buf(),
            Input::Pcm(_) => cx.track.path.clone(),
        };
        let genre: Option<String> = cx
            .db
            .read(|c| Ok(c.query_row("SELECT genre FROM tracks WHERE id = ?", [cx.track.id], |r| r.get(0)).ok().flatten()))
            .map_err(|e| e.to_string())?;
        let stem = self.stems.as_ref().and_then(|f| f(&path));
        let v = analyse(&path, stem.as_ref(), genre.as_deref().is_some_and(vocals::genre_is_rap), Some(cx.cancel))?;
        let data = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
        Ok(Output::Blob { kind: VOCALS_KIND.into(), format: "json".into(), data })
    }
}

/// Decode and detect: from the stem when given (falls back to the mix if the stem won't decode).
pub fn analyse(path: &Path, stem: Option<&VocalStem>, rap_hint: bool, cancel: Option<&std::sync::atomic::AtomicBool>) -> Result<Vocals, String> {
    if let Some(s) = stem {
        if let Ok(mut p) = crate::decode_file(&s.path, cancel) {
            let inv = 1.0 / s.scale.max(1e-6);
            p.samples.iter_mut().for_each(|x| *x *= inv);
            return Ok(vocals::detect_stem(p.view(), s.rel_mix_db));
        }
    }
    let p = crate::decode_file(path, cancel).map_err(|e| e.to_string())?;
    Ok(vocals::detect_mix(p.view(), rap_hint))
}

/// Register the analyzer (call once the queue exists; replaces an earlier registration).
pub fn register_vocals(q: &summit_core::jobs::Queue, stems: Option<VocalStemProvider>) {
    q.register(Arc::new(VocalsAnalyzer { stems }));
}

fn track_id(db: &summit_core::db::Db, p: &Value) -> Result<i64, String> {
    if let Some(id) = p.get("id").and_then(Value::as_i64) {
        return Ok(id);
    }
    let uid = p.get("uid").and_then(Value::as_str).ok_or("id or uid: missing")?.to_string();
    db.read(|c| summit_core::library::track_id_by_uid(c, &uid)).map_err(|e| e.to_string())?.ok_or_else(|| format!("no track {uid}"))
}

type Row = (Vec<u8>, Option<i64>, Option<i64>);

fn read_blob(db: &summit_core::db::Db, id: i64) -> Result<Option<Row>, String> {
    db.read(|c| {
        let mut st = c.prepare_cached("SELECT data, analyzer_version, updated_at FROM analysis_blobs WHERE track_id = ?1 AND kind = ?2")?;
        let mut rows = st.query((id, VOCALS_KIND))?;
        Ok(match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?, r.get(2)?)),
            None => None,
        })
    })
    .map_err(|e| e.to_string())
}

fn state(db: &summit_core::db::Db, id: i64) -> Result<Option<String>, String> {
    db.read(|c| Ok(c.query_row("SELECT status FROM analysis_state WHERE track_id = ?1 AND kind = ?2", (id, VOCALS_KIND), |r| r.get(0)).ok()))
        .map_err(|e| e.to_string())
}

fn track_path(db: &summit_core::db::Db, id: i64) -> Result<Option<PathBuf>, String> {
    db.read(|c| {
        Ok(c.query_row("SELECT f.path FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.id = ?", [id], |r| r.get::<_, String>(0))
            .ok()
            .map(PathBuf::from))
    })
    .map_err(|e| e.to_string())
}

/// `vocals.get {id | uid, compute?: bool = true}` → `{"vocals": Vocals | null, "status": "done" | "computed" |
/// "upgraded" | "missing" | "failed", "stems_ready": bool, "analyzer_version", "updated_at", "error"?}`.
///
/// Lazy: with `compute` (the default) a track with no spans, spans from an older analyzer, or spans from
/// the mix while its stems are now prepared ("upgraded"), is analysed now on the calling thread and stored.
pub fn vocals_get(db: &summit_core::db::Db, queue: &summit_core::jobs::Queue, stems: Option<&VocalStemProvider>, p: &Value) -> Result<Value, String> {
    let id = track_id(db, p)?;
    let compute = p.get("compute").and_then(Value::as_bool).unwrap_or(true);
    let mut row = read_blob(db, id)?;
    let parse = |r: &Option<Row>| r.as_ref().and_then(|r| serde_json::from_slice::<Vocals>(&r.0).ok());
    let stems_ready = match (stems, track_path(db, id)?) {
        (Some(f), Some(path)) => f(&path).is_some(),
        _ => false,
    };
    let current = |r: &Option<Row>| r.as_ref().is_some_and(|r| r.1 == Some(VOCALS_VERSION as i64));
    let from_mix = parse(&row).is_some_and(|v| v.source == VocalSource::Mix);
    let mut status = "done";
    if !current(&row) || (stems_ready && from_mix) {
        if !compute {
            return Ok(json!({"vocals": parse(&row).filter(|_| current(&row)), "status": "missing", "stems_ready": stems_ready, "analyzer_version": null, "updated_at": null}));
        }
        status = if current(&row) { "upgraded" } else { "computed" };
        let kinds = [VOCALS_KIND.to_string()];
        let mut mine = queue.run_now(id, &kinds).map_err(|e| e.to_string())?;
        // [swcpu] Queueing wakes the background workers, and one of them may take the track first: its result is as good,
        // so wait for it (it used to be answered "failed", and the app didn't ask again until the next launch).
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !mine && std::time::Instant::now() < until {
            match state(db, id)?.as_deref() {
                Some("running") => std::thread::sleep(std::time::Duration::from_millis(20)),
                // put back (the workers were paused because a deck plays): done here after all
                Some("queued") => mine = queue.run_now(id, &kinds).map_err(|e| e.to_string())?,
                _ => break,
            }
        }
        row = read_blob(db, id)?;
        if !current(&row) {
            let err: Option<String> = db
                .read(|c| Ok(c.query_row("SELECT error FROM analysis_state WHERE track_id = ?1 AND kind = ?2 AND status = 'failed'", (id, VOCALS_KIND), |r| r.get(0)).ok()))
                .map_err(|e| e.to_string())?;
            return Ok(json!({"vocals": null, "status": "failed", "stems_ready": stems_ready, "analyzer_version": null, "updated_at": null,
                             "error": err.unwrap_or_else(|| "no vocal regions were produced".into())}));
        }
    }
    let (_, version, updated) = row.as_ref().cloned().unwrap();
    Ok(json!({"vocals": parse(&row), "status": status, "stems_ready": stems_ready, "analyzer_version": version, "updated_at": updated}))
}

/// `vocals.collisions {a: {id|uid, position_s, rate?}, b: {…}, bars?: 16, bpm, beats_per_bar?: 4, min_confidence?: 0.5}`
/// → `[VocalCollision]`: where the two decks' vocals will sit on top of each other in the next `bars` bars
/// (wall-clock seconds from now, and each track's own time). Reads stored spans only (never analyses).
/// The seam for the future collision lane; nothing draws it yet.
pub fn vocals_collisions(db: &summit_core::db::Db, p: &Value) -> Result<Value, String> {
    let deck = |k: &str| -> Result<(Vec<vocals::VocalSpan>, f64, f64), String> {
        let d = p.get(k).ok_or_else(|| format!("{k}: missing"))?;
        let id = track_id(db, d)?;
        let spans = read_blob(db, id)?.and_then(|r| serde_json::from_slice::<Vocals>(&r.0).ok()).map(|v| v.spans).unwrap_or_default();
        let pos = d.get("position_s").and_then(Value::as_f64).ok_or_else(|| format!("{k}.position_s: missing"))?;
        Ok((spans, pos, d.get("rate").and_then(Value::as_f64).unwrap_or(1.0)))
    };
    let (sa, pa, ra) = deck("a")?;
    let (sb, pb, rb) = deck("b")?;
    let bpm = p.get("bpm").and_then(Value::as_f64).ok_or("bpm: missing")?;
    let bars = p.get("bars").and_then(Value::as_f64).unwrap_or(16.0);
    let bpb = p.get("beats_per_bar").and_then(Value::as_u64).unwrap_or(4) as u32;
    let min = p.get("min_confidence").and_then(Value::as_f64).unwrap_or(0.5) as f32;
    let c = vocals::collisions(
        vocals::DeckVocals { spans: &sa, position_s: pa, rate: ra },
        vocals::DeckVocals { spans: &sb, position_s: pb, rate: rb },
        vocals::bars_to_seconds(bars, bpm, bpb),
        min,
    );
    serde_json::to_value(c).map_err(|e| e.to_string())
}

/// The methods this module answers (`perform_ffi` routes them here).
pub fn handles(method: &str) -> bool {
    method == "vocals.get" || method == "vocals.collisions"
}
