//! [onebar] rekordbox's beat grids from the collection export the user made (`rekordbox.xml`): preview, apply, undo
//! (perform/BEAT1.md). Only ever started by the user. The file is read, never written, and rekordbox's own files are
//! never opened. A grid lands in the track's `imported` row (BPM only until now) with its tempo markers and beat 1,
//! moved from Pioneer's timeline onto Summit's (`mp3.rs`, the export's offsets in reverse); `played_grid` then uses
//! it. The user's own, locked and chosen grids are left alone. What each track had is kept in a `grid_import` blob:
//! undo restores from it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use summit_core::db::now_ms;
use summit_core::library::{self, Beatgrid, TempoMarker, GRID_UNSURE, TEMPO_SAME};
use summit_core::Db;

use crate::mp3::{self, ANALYZER_MP3_BIAS_MS};
use crate::xml::XTrack;

pub const BLOB: &str = "grid_import";
const LAST: &str = "grid_import.last";
/// Beats closer than this share of a beat are the same beat.
const SAME_BEAT: f64 = 0.15;
/// A grid that moves by less is not counted as a change.
const MOVED_MS: f64 = 10.0;

/// The bar and tempo entries as Summit markers, `offset_ms` (Summit → Pioneer) taken off. None = nothing usable.
pub fn grid_of(t: &XTrack, offset_ms: f64) -> Option<Beatgrid> {
    let bpb = t.meter?;
    let mut ms: Vec<TempoMarker> = vec![];
    for &(start, bpm, beat) in &t.tempos {
        if !(bpm > 0.0 && bpm < 1000.0) || beat < 1 || beat > bpb {
            return None;
        }
        let at = start * 1000.0 - offset_ms;
        // an entry that only carries on the one before says nothing new (the file rounds to 1 ms)
        if let Some(l) = ms.last() {
            let p = 60_000.0 / l.bpm as f64;
            let k = ((at - l.position_ms) / p).round();
            let on = l.position_ms + k * p;
            if (l.bpm as f64 - bpm).abs() < 0.001 && (at - on).abs() <= 1.5 && (l.beat_in_bar as i64 - 1 + k as i64).rem_euclid(bpb) == beat - 1 {
                continue;
            }
        }
        ms.push(TempoMarker { position_ms: at, bpm: bpm as f32, beat_in_bar: beat as u8, flags: 0 });
    }
    let first = ms.first()?;
    let p = 60_000.0 / first.bpm as f64;
    let bar = p * bpb as f64;
    let mut one = (first.position_ms - (first.beat_in_bar as f64 - 1.0) * p).rem_euclid(bar);
    if one < 0.01 {
        one += bar; // 0:00 means "no beat 1 known" in this table
    }
    let single = ms.len() == 1;
    Some(Beatgrid {
        id: 0,
        source: "imported".into(),
        imported_from: Some("rekordbox".into()),
        analyzer_version: None,
        is_active: false,
        // several tempos: the BPM the user sees in rekordbox stays the track's BPM
        bpm: if single || t.bpm <= 0.0 { t.tempos[0].1 } else { t.bpm },
        first_beat_ms: one,
        beats_per_bar: bpb,
        markers: if single { vec![] } else { ms },
        confidence: None,
        static_grid: None,
    })
}

/// How far another grid is from `a`, beat by beat.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Compared {
    /// Share of `a`'s beats that `b` has too.
    pub same: f64,
    pub median_ms: f64,
    /// Share of beats that `b` has with the same number in the bar.
    pub numbered: f64,
    /// Start of the longest stretch where they differ, ms.
    pub differ_at_ms: Option<f64>,
}

pub fn compare(a: &Beatgrid, b: &Beatgrid, duration_ms: f64) -> Compared {
    let (x, y) = (crate::grid::beats(a, 0.0, duration_ms), crate::grid::beats(b, 0.0, duration_ms));
    if x.is_empty() || y.is_empty() {
        return Compared::default();
    }
    let (mut j, mut same, mut numbered) = (0, 0, 0);
    let mut err = Vec::with_capacity(x.len());
    let (mut run, mut best) = (None::<(usize, usize)>, (0, 0));
    for (i, t) in x.iter().enumerate() {
        while j + 1 < y.len() && (y[j + 1].ms - t.ms).abs() <= (y[j].ms - t.ms).abs() {
            j += 1;
        }
        let e = y[j].ms - t.ms;
        err.push(e);
        let ok = e.abs() <= SAME_BEAT * 60_000.0 / t.bpm;
        let num = ok && y[j].beat_in_bar == t.beat_in_bar;
        same += ok as usize;
        numbered += num as usize;
        run = if num { None } else { Some(run.map_or((i, 1), |r| (r.0, r.1 + 1))) };
        if let Some(r) = run.filter(|r| r.1 > best.1) {
            best = r;
        }
    }
    err.sort_by(f64::total_cmp);
    let n = x.len() as f64;
    Compared { same: same as f64 / n, median_ms: err[err.len() / 2], numbered: numbered as f64 / n, differ_at_ms: (best.1 > 0).then(|| x[best.0].ms) }
}

/// Summit → Pioneer offset for a file, and how it was found. Tagged MP3s come in two classes one MPEG frame apart;
/// the analysed beats tell which (also when they sit on the off-beat: only the place within half a beat counts).
fn offset(path: &Path, format: Option<&str>, t: &XTrack, analysed: Option<&Beatgrid>, duration_ms: f64) -> (f64, String) {
    let d = mp3::timing(path, format, None, None, 0.0);
    let (Some(1), Some(info)) = (d.extra_frames, &d.mp3) else { return (d.offset_ms, d.basis) };
    let frame = info.frame_samples as f64 * 1000.0 / info.sample_rate.max(1) as f64;
    let untrimmed = d.offset_ms - frame;
    let measured = analysed.zip(grid_of(t, 0.0)).and_then(|(a, rb)| {
        let (x, y) = (crate::grid::beats(&rb, 0.0, duration_ms), crate::grid::beats(a, 0.0, duration_ms));
        let mut votes = [0usize; 2];
        let mut j = 0;
        for b in &x {
            while j + 1 < y.len() && (y[j + 1].ms - b.ms).abs() <= (y[j].ms - b.ms).abs() {
                j += 1;
            }
            let half = 30_000.0 / b.bpm;
            let raw = b.ms - y.get(j)?.ms + ANALYZER_MP3_BIAS_MS;
            for (k, v) in votes.iter_mut().enumerate() {
                let r = raw - (untrimmed + k as f64 * frame);
                *v += ((r - (r / half).round() * half).abs() < 9.0) as usize;
            }
        }
        let k = (votes[1] > votes[0]) as usize;
        (votes[k] * 2 > x.len()).then_some(k)
    });
    match measured {
        Some(k) => (untrimmed + k as f64 * frame, "mp3_measured".into()),
        None => (d.offset_ms, d.basis),
    }
}

/// The analysed grid as it would be played next to a BPM-only import of this track: at the known BPM's octave.
pub fn ours(gs: &[Beatgrid], known_bpm: f64) -> Option<Beatgrid> {
    library::measured_grid(gs, known_bpm)
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub uid: String,
    pub path: PathBuf,
    pub grid: Beatgrid,
    pub offset_ms: f64,
    pub basis: String,
    /// The beats or the bars the deck counts would move.
    pub changes: bool,
    /// "tempo" | "beats" | "bar": Summit's own analysis is sure of something else.
    pub disagree: Option<&'static str>,
    pub at_ms: Option<f64>,
}

impl Item {
    /// Not used until the user picks it in the Beat 1 Checks: Summit is sure that the beats are somewhere else, and on
    /// such tracks it is right more often (2026-12-22, 119 tracks against their kicks: rekordbox's grid is better on
    /// 39, worse on 57; median 104 ms off against 58). Another beat 1 on the same beats is rekordbox's to say.
    pub fn held(&self) -> bool {
        matches!(self.disagree, Some("beats" | "tempo"))
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Preview {
    pub path: String,
    /// The file's date.
    pub file_ms: i64,
    pub in_file: usize,
    /// Tracks of the library with a usable grid in the file, and how many would count other beats or bars.
    pub matched: usize,
    pub change: usize,
    /// Of the matched: the same beats with another beat 1 than a sure analysis (used, and asked).
    pub bar: usize,
    /// Of the matched: other beats than a sure analysis (asked first, not used until then).
    pub held: usize,
    /// Left alone: the user's own, locked or chosen grid.
    pub yours: usize,
    /// Left alone: another version of the song at this path (length), no grid in the file, the file is gone.
    pub other_version: usize,
    pub no_grid: usize,
    pub file_gone: usize,
    pub not_in_file: usize,
}

fn text(path: &Path) -> Result<(String, i64), String> {
    let low = path.to_string_lossy().to_lowercase();
    if low.contains("/library/pioneer") || low.contains("/application support/pioneer") || !low.ends_with(".xml") {
        return Err("Pick the .xml file rekordbox wrote with File › Export Collection in xml format".into());
    }
    let at = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((s, at.map_or(0, |d| d.as_millis() as i64)))
}

/// What the file would do to the library. Reads the music files' headers (offsets); writes nothing.
pub fn plan(db: &Db, path: &Path) -> Result<(Preview, Vec<Item>), String> {
    let (s, file_ms) = text(path)?;
    let doc = crate::xml::read(&s)?;
    let mut by: HashMap<String, &XTrack> = HashMap::new();
    for t in &doc.tracks {
        by.insert(crate::model::path_key(&crate::xml::unlocation(&t.location)), t);
    }
    let mut p = Preview { path: path.to_string_lossy().into_owned(), file_ms, in_file: doc.tracks.len(), ..Default::default() };
    type Row = (i64, String, String, Option<String>, f64, bool, Vec<Beatgrid>);
    let rows: Vec<Row> = db
        .read(|c| {
            let v: Vec<(i64, String, String, Option<String>, Option<f64>, bool)> = c
                .prepare("SELECT t.id, t.uid, f.path, f.format, t.duration_ms, t.grid_locked FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 ORDER BY t.id")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
                .collect::<rusqlite::Result<_>>()?;
            v.into_iter().map(|(id, uid, path, fmt, dur, lock)| Ok((id, uid, path, fmt, dur.unwrap_or(0.0), lock, library::grids(c, id)?))).collect()
        })
        .map_err(|e| e.to_string())?;
    let mut out = vec![];
    for (id, uid, path, fmt, dur, locked, gs) in rows {
        let path = PathBuf::from(path);
        let Some(t) = by.get(&crate::model::path_key(&path)) else {
            p.not_in_file += 1;
            continue;
        };
        let active = gs.iter().find(|g| g.is_active).map(|g| g.source.as_str());
        // an analysed grid that is active next to an import was picked by the user
        let chosen = active == Some("analyzed") && gs.iter().any(|g| g.source == "imported");
        if locked || active == Some("user") || chosen {
            p.yours += 1;
            continue;
        }
        if t.tempos.is_empty() || grid_of(t, 0.0).is_none() || dur <= 0.0 {
            p.no_grid += 1;
            continue;
        }
        if !path.is_file() {
            p.file_gone += 1;
            continue;
        }
        let analysed = gs.iter().find(|g| g.source == "analyzed");
        let mine = ours(&gs, if t.bpm > 0.0 { t.bpm } else { t.tempos[0].1 });
        let sure = mine.as_ref().is_some_and(|g| g.confidence.is_none_or(|c| c > GRID_UNSURE));
        let tempo_off = mine.as_ref().is_some_and(|g| (g.bpm / t.bpm.max(1.0) - 1.0).abs() > TEMPO_SAME);
        // the export has whole seconds; a small difference counts only when the tempo is another one too
        let len_off = if t.total_s > 0.0 { (t.total_s - dur / 1000.0).abs() } else { 0.0 };
        if len_off > 2.5 || (len_off > 1.5 && tempo_off && sure) {
            p.other_version += 1;
            continue;
        }
        let (off, basis) = offset(&path, fmt.as_deref(), t, analysed, dur);
        let Some(mut grid) = grid_of(t, off) else { continue };
        grid.static_grid = library::steady_grid(&grid, dur);
        let changes = library::played_grid(&gs).is_none_or(|now| {
            let x = compare(&grid, &now.grid, dur);
            x.numbered < 0.95 || x.median_ms.abs() > MOVED_MS
        });
        let vs = mine.as_ref().filter(|_| sure).map(|m| compare(&grid, m, dur));
        let disagree = vs.and_then(|x| if x.same < 0.8 { Some(if tempo_off { "tempo" } else { "beats" }) } else { (x.numbered < 0.8).then_some("bar") });
        p.matched += 1;
        let x = Item { id, uid, path, grid, offset_ms: off, basis, changes, disagree, at_ms: disagree.and(vs).and_then(|x| x.differ_at_ms) };
        p.held += x.held() as usize;
        p.bar += (disagree == Some("bar")) as usize;
        p.change += (changes && !x.held()) as usize;
        out.push(x);
    }
    Ok((p, out))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Before {
    imported: Option<Beatgrid>,
    active: Option<String>,
    bpm: Option<f64>,
    bpm_source: Option<String>,
}

fn stored(c: &Connection, id: i64) -> summit_core::Result<Option<Value>> {
    let d: Option<Vec<u8>> =
        c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = ?", params![id, BLOB], |r| r.get(0)).optional()?;
    Ok(d.map(|d| serde_json::from_slice(&d)).transpose()?)
}

fn put(c: &Connection, x: &Item, file: &str, now: i64) -> summit_core::Result<bool> {
    // the user may have edited since the preview: theirs still wins
    let (locked, active, bpm, bpm_source): (bool, Option<String>, Option<f64>, Option<String>) = c.query_row(
        "SELECT grid_locked, (SELECT source FROM beatgrids WHERE track_id = t.id AND is_active = 1), bpm, bpm_source FROM tracks t WHERE id = ?",
        [x.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if locked || active.as_deref() == Some("user") {
        return Ok(false);
    }
    // imported twice: undo still goes back to before the first one
    let before = match stored(c, x.id)?.and_then(|v| v.get("before").cloned()) {
        Some(b) => b,
        None => {
            let imported = library::grids(c, x.id)?.into_iter().find(|g| g.source == "imported");
            serde_json::to_value(Before { imported, active, bpm, bpm_source })?
        }
    };
    if !x.held() {
        library::put_grid(c, x.id, "imported", &x.grid)?;
        library::activate_grid(c, x.id, "imported")?;
    }
    let v = json!({"offer": x.held().then_some(&x.grid), "at": now, "file": file, "offset_ms": x.offset_ms, "basis": x.basis, "disagree": x.disagree, "at_ms": x.at_ms, "before": before});
    c.execute(
        "INSERT OR REPLACE INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (?, ?, 'json', ?, 1, ?)",
        params![x.id, BLOB, serde_json::to_vec(&v)?, now],
    )?;
    Ok(!x.held())
}

fn put_back(c: &Connection, id: i64) -> summit_core::Result<()> {
    let Some(v) = stored(c, id)? else { return Ok(()) };
    if !v["offer"].is_null() {
        c.execute("DELETE FROM analysis_blobs WHERE track_id = ? AND kind = ?", params![id, BLOB])?;
        return Ok(()); // nothing was changed
    }
    let b: Before = serde_json::from_value(v["before"].clone())?;
    let users: bool =
        c.query_row("SELECT EXISTS (SELECT 1 FROM beatgrids WHERE track_id = ? AND source = 'user' AND is_active = 1)", [id], |r| r.get(0))?;
    match &b.imported {
        Some(g) => {
            library::put_grid(c, id, "imported", g)?;
        }
        None => {
            c.execute("DELETE FROM beatgrids WHERE track_id = ? AND source = 'imported'", [id])?;
        }
    }
    // a grid the user made after the import stays theirs
    if !users {
        c.execute("UPDATE beatgrids SET is_active = 0 WHERE track_id = ? AND is_active = 1", [id])?;
        if let Some(a) = &b.active {
            library::activate_grid(c, id, a)?;
        }
        c.execute("UPDATE tracks SET bpm = ?, bpm_source = ? WHERE id = ?", params![b.bpm, b.bpm_source, id])?;
    }
    c.execute("DELETE FROM analysis_blobs WHERE track_id = ? AND kind = ?", params![id, BLOB])?;
    Ok(())
}

/// Tracks written in one transaction: the app's own writes get in between.
const CHUNK: usize = 100;

pub fn apply(db: &Db, path: &Path, step: impl Fn(&str, usize, usize)) -> Result<Value, String> {
    step("read", 0, 0);
    let (p, items) = plan(db, path)?;
    let now = now_ms();
    let mut done = 0;
    for (i, part) in items.chunks(CHUNK).enumerate() {
        done += db.write(|c| part.iter().try_fold(0, |n, x| Ok(n + put(c, x, &p.path, now)? as usize))).map_err(|e| e.to_string())?;
        if i == 0 {
            // stored with the first part, so Undo is there even if the app quits half way
            db.write(|c| summit_core::compat::set_setting(c, LAST, &json!({"at": now, "file": p.path, "file_ms": p.file_ms}))).map_err(|e| e.to_string())?;
        }
        step("apply", (i * CHUNK + part.len()).min(items.len()), items.len());
    }
    let last = json!({"at": now, "file": p.path, "file_ms": p.file_ms, "tracks": done, "change": p.change, "ask": p.bar + p.held});
    if done > 0 {
        db.write(|c| summit_core::compat::set_setting(c, LAST, &last)).map_err(|e| e.to_string())?;
    }
    Ok(last)
}

/// Every track back to the grid it had before the import.
pub fn undo(db: &Db, step: impl Fn(&str, usize, usize)) -> Result<Value, String> {
    let ids: Vec<i64> = db
        .read(|c| Ok(c.prepare("SELECT track_id FROM analysis_blobs WHERE kind = ? ORDER BY track_id")?.query_map([BLOB], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))
        .map_err(|e| e.to_string())?;
    for (i, part) in ids.chunks(CHUNK).enumerate() {
        db.write(|c| part.iter().try_for_each(|id| put_back(c, *id))).map_err(|e| e.to_string())?;
        step("undo", (i * CHUNK + part.len()).min(ids.len()), ids.len());
    }
    db.write(|c| summit_core::compat::set_setting(c, LAST, &Value::Null)).map_err(|e| e.to_string())?;
    Ok(json!({"undone": ids.len()}))
}

// ------------------------------------------------------------------------------------------- app calls

#[derive(Clone, Default, Serialize)]
struct Job {
    running: bool,
    /// read | apply | undo
    phase: String,
    done: usize,
    total: usize,
    error: Option<String>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

/// The newest export at the places rekordbox's dialog and the old import used.
fn found() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    ["Desktop/rekordbox.xml", "Documents/rekordbox.xml"]
        .iter()
        .map(|p| home.join(p))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max()
        .map(|x| x.1)
}

/// `export.grids.preview {path?}`, `export.grids.start {path}`, `export.grids.undo`, `export.grids.state`.
pub fn call(db: &Arc<Db>, method: &str, p: &Value) -> Result<Value, String> {
    let path = || p.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from);
    match method {
        "export.grids.preview" => match path().or_else(found) {
            Some(f) => Ok(json!({"found": true, "preview": plan(db, &f)?.0})),
            None => Ok(json!({"found": false})),
        },
        "export.grids.start" => {
            let f = path().ok_or("path: missing")?;
            text(&f)?;
            run(db, move |db, s| apply(db, &f, s))
        }
        "export.grids.undo" => run(db, |db, s| undo(db, s)),
        "export.grids.state" => {
            let last = db.read(|c| summit_core::compat::setting(c, LAST)).map_err(|e| e.to_string())?;
            Ok(json!({"job": *JOB.lock().unwrap(), "last": last}))
        }
        _ => Err(format!("unknown method {method}")),
    }
}

fn run(db: &Arc<Db>, f: impl FnOnce(&Db, &dyn Fn(&str, usize, usize)) -> Result<Value, String> + Send + 'static) -> Result<Value, String> {
    let mut g = JOB.lock().unwrap();
    if g.as_ref().is_some_and(|j| j.running) {
        return Err("rekordbox's beat grids are being read already".into());
    }
    *g = Some(Job { running: true, phase: "read".into(), ..Default::default() });
    drop(g);
    let db = db.clone();
    let spawned = std::thread::Builder::new().name("summit-grids".into()).spawn(move || {
        let step = |phase: &str, done: usize, total: usize| {
            *JOB.lock().unwrap() = Some(Job { running: true, phase: phase.into(), done, total, error: None });
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&db, &step))).unwrap_or_else(|_| Err("internal panic".into()));
        let mut g = JOB.lock().unwrap();
        let j = g.get_or_insert_with(Job::default);
        j.running = false;
        j.error = r.err();
    });
    if let Err(e) = spawned {
        *JOB.lock().unwrap() = None;
        return Err(e.to_string());
    }
    Ok(json!({"started": true}))
}
