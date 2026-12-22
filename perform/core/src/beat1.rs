//! [onebar] "Beat 1" checks: the tracks whose tempo or bar line the user should confirm, the two answers to choose
//! from, and what was answered (perform/BEAT1.md). Everything stays in Summit's database: an answer is the user's
//! own grid (it wins everywhere) plus a `beat1_truth` blob, which is also what undo restores from and what the
//! truth export is made of. Nothing is re-analysed and no music file is touched.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::library::{self, Beatgrid, GRID_UNSURE, TEMPO_SAME};
use crate::{Error, Result};

pub const TRUTH_BLOB: &str = "beat1_truth";

/// One answer, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Answer {
    /// this | that | tap | edit
    how: String,
    reason: String,
    /// The grid the user confirmed.
    grid: Beatgrid,
    /// What was offered (scoring: the first is what Summit had).
    this: Option<Beatgrid>,
    that: Option<Beatgrid>,
    at: i64,
    /// What undo puts back: the active source, the lock and the user's earlier grid.
    before: Before,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Before {
    active: Option<String>,
    locked: bool,
    user: Option<Beatgrid>,
}

/// The bar line moved half a bar: the usual way a beat 1 is wrong.
fn half_bar(g: &Beatgrid) -> Beatgrid {
    let bpb = g.beats_per_bar.max(1);
    let by = (bpb / 2).max(1);
    let shift = |first: f64, bpm: f64| {
        let d = by as f64 * 60_000.0 / bpm;
        if first >= d { first - d } else { first + (bpb - by) as f64 * 60_000.0 / bpm }
    };
    let mut o = g.clone();
    o.first_beat_ms = shift(g.first_beat_ms, g.bpm);
    if let Some(s) = &mut o.static_grid {
        s.first_beat_ms = shift(s.first_beat_ms, s.bpm);
    }
    for m in &mut o.markers {
        m.beat_in_bar = ((m.beat_in_bar.max(1) as i64 - 1 + by).rem_euclid(bpb) + 1) as u8;
    }
    o
}

/// The known BPM, counted from the analysed grid's downbeat nearest `at_ms`.
fn at_known_bpm(g: &Beatgrid, bpm: f64, at_ms: f64) -> Beatgrid {
    let anchor = g
        .markers
        .iter()
        .filter(|m| m.beat_in_bar == 1)
        .map(|m| m.position_ms)
        .min_by(|a, b| (a - at_ms).abs().total_cmp(&(b - at_ms).abs()))
        .unwrap_or_else(|| {
            let bar = g.beats_per_bar.max(1) as f64 * 60_000.0 / g.bpm;
            g.first_beat_ms + ((at_ms - g.first_beat_ms) / bar).round() * bar
        });
    let bar = g.beats_per_bar.max(1) as f64 * 60_000.0 / bpm;
    Beatgrid { bpm, first_beat_ms: anchor.rem_euclid(bar), markers: vec![], static_grid: None, ..g.clone() }
}

/// Where the beat is easiest to hear: the first drop, else the strongest section, else a third of the way in.
fn clear_point(c: &Connection, id: i64, duration_ms: f64) -> Result<f64> {
    let t = c
        .prepare_cached(
            "SELECT start_ms FROM segments WHERE track_id = ? AND level = 'section'
             ORDER BY kind = 'drop' DESC, CASE WHEN kind = 'drop' THEN 0 ELSE -COALESCE(energy, 0) END, start_ms LIMIT 1",
        )?
        .query_row([id], |r| r.get(0))
        .optional()?;
    Ok(t.unwrap_or(duration_ms * 0.33))
}

/// Tracks to check: an imported BPM without a beat 1 whose analysis is unsure, a close call on the bar line, or at
/// another tempo; or rekordbox's grid (export/src/rbgrid.rs) where a sure analysis says something else. Tempo
/// disagreements first, then most played, then in playlists.
const WAITING: &str = "FROM tracks t JOIN files f ON f.id = t.file_id
    JOIN beatgrids a ON a.track_id = t.id AND a.source = 'analyzed'
    LEFT JOIN beatgrids i ON i.track_id = t.id AND i.is_active = 1
    LEFT JOIN analysis_blobs w ON w.track_id = t.id AND w.kind = 'beatgrid_why'
    LEFT JOIN analysis_blobs r ON r.track_id = t.id AND r.kind = 'grid_import'
    WHERE t.hidden = 0 AND f.status = 'ok' AND t.grid_locked = 0 AND COALESCE(i.source, '') <> 'user'
      AND CASE WHEN json_extract(CAST(r.data AS TEXT), '$.disagree') IS NOT NULL THEN 1
        WHEN i.source = 'imported' AND (i.first_beat_ms > 0 OR i.markers IS NOT NULL) THEN 0
        ELSE (a.confidence <= ?1 OR (i.source = 'imported' AND ABS(a.bpm / i.bpm - 1) > ?2)
           OR COALESCE(json_extract(CAST(w.data AS TEXT), '$.bar.doubtful'), 0) = 1) END";

/// `grid.checks {limit}` → `{total, answered, items}`; an item carries both candidates and where to start playing.
pub fn checks(c: &Connection, limit: i64) -> Result<Value> {
    let total: i64 = c.prepare_cached(&format!("SELECT COUNT(*) {WAITING}"))?.query_row(params![GRID_UNSURE, TEMPO_SAME], |r| r.get(0))?;
    let answered: i64 = c.query_row("SELECT COUNT(*) FROM analysis_blobs WHERE kind = ?", [TRUTH_BLOB], |r| r.get(0))?;
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<String>, f64, i64, i64)> = c
        .prepare_cached(&format!(
            "SELECT t.id, t.uid, t.title, t.artist, f.path, COALESCE(t.duration_ms, 0),
               (SELECT COUNT(*) FROM plays p WHERE p.track_id = t.id) AS plays,
               (SELECT COUNT(DISTINCT playlist_id) FROM playlist_items p WHERE p.track_id = t.id) AS lists
             {WAITING}
             ORDER BY (i.source = 'imported' AND ABS(a.bpm / i.bpm - 1) > ?2) DESC, plays DESC, lists DESC, t.id LIMIT ?3"
        ))?
        .query_map(params![GRID_UNSURE, TEMPO_SAME, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get::<_, f64>(5)?, r.get(6)?, r.get(7)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut items = vec![];
    for (id, uid, title, artist, path, dur, plays, lists) in rows {
        let gs = library::grids(c, id)?;
        let Some(p) = library::played_grid(&gs) else { continue };
        let mut start = clear_point(c, id, dur)?;
        let import: Option<Vec<u8>> = c
            .prepare_cached("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = 'grid_import'")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        let import: Value = import.map(|d| serde_json::from_slice(&d)).transpose()?.unwrap_or(Value::Null);
        let offer: Option<Beatgrid> = serde_json::from_value(import["offer"].clone()).unwrap_or(None);
        if !import["disagree"].is_null() {
            start = import["at_ms"].as_f64().unwrap_or(start); // where the two differ, not where the song is loudest
        }
        let (reason, that) = match (p.why, p.known_bpm) {
            _ if offer.is_some() => ("rekordbox", offer),
            ("active", _) if p.grid.source == "imported" => ("rekordbox", library::measured_grid(&gs, p.grid.bpm)),
            ("octave", _) => ("octave", gs.iter().find(|g| g.source == "analyzed").cloned()),
            ("tempo", Some(k)) => ("tempo", Some(at_known_bpm(&p.grid, k, start))),
            _ if p.grid.confidence.is_some_and(|x| x <= GRID_UNSURE) => ("unsure", Some(half_bar(&p.grid))),
            _ => ("bar", Some(half_bar(&p.grid))),
        };
        items.push(json!({"uid": uid, "title": title, "artist": artist, "path": path, "duration_ms": dur, "plays": plays, "playlists": lists,
            "reason": reason, "known_bpm": p.known_bpm, "start_s": start / 1000.0, "this": p.grid, "that": that}));
    }
    Ok(json!({"total": total, "answered": answered, "items": items}))
}

/// `grid.answer {uid, grid, how, reason, this, that}`: the user's grid from now on (locked), and a truth.
pub fn answer(c: &Connection, id: i64, p: &Value) -> Result<Value> {
    let part = |k: &str| p.get(k).filter(|v| !v.is_null()).map(|v| serde_json::from_value::<Beatgrid>(v.clone())).transpose();
    let grid = part("grid")?.ok_or_else(|| Error::Msg("grid: missing".into()))?;
    let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    // answered twice: undo still goes back to before the first answer
    let before = match stored(c, id)? {
        Some(a) => a.before,
        None => Before {
            active: library::active_grid(c, id)?.map(|g| g.source),
            locked: c.query_row("SELECT grid_locked FROM tracks WHERE id = ?", [id], |r| r.get(0))?,
            user: library::grids(c, id)?.into_iter().find(|g| g.source == "user"),
        },
    };
    library::put_grid(c, id, "user", &grid)?;
    let now = crate::db::now_ms();
    let a = Answer { how: text("how"), reason: text("reason"), grid, this: part("this")?, that: part("that")?, at: now, before };
    c.execute(
        "INSERT OR REPLACE INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (?, ?, 'json', ?, 1, ?)",
        params![id, TRUTH_BLOB, serde_json::to_vec(&a)?, now],
    )?;
    Ok(json!({"ok": true}))
}

fn stored(c: &Connection, id: i64) -> Result<Option<Answer>> {
    let d: Option<Vec<u8>> = c
        .query_row("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = ?", params![id, TRUTH_BLOB], |r| r.get(0))
        .optional()?;
    Ok(d.map(|d| serde_json::from_slice(&d)).transpose()?)
}

/// `grid.unanswer {uid}`: undo. The grids, the active one and the lock are as before the answer.
pub fn unanswer(c: &Connection, id: i64) -> Result<Value> {
    let Some(a) = stored(c, id)? else { return Ok(json!({"ok": false})) };
    c.execute("DELETE FROM analysis_blobs WHERE track_id = ? AND kind = ?", params![id, TRUTH_BLOB])?;
    c.execute("UPDATE tracks SET grid_locked = 0 WHERE id = ?", [id])?;
    match &a.before.user {
        Some(u) => {
            library::put_grid(c, id, "user", u)?;
        }
        None => {
            c.execute("DELETE FROM beatgrids WHERE track_id = ? AND source = 'user'", [id])?;
        }
    }
    if let Some(s) = &a.before.active {
        // an import undone since the answer may have taken that row away
        let there = library::grids(c, id)?.iter().any(|g| &g.source == s);
        library::activate_grid(c, id, if there { s } else { "analyzed" })?;
    }
    c.execute("UPDATE tracks SET grid_locked = ? WHERE id = ?", params![a.before.locked, id])?;
    Ok(json!({"ok": true}))
}

/// `grid.truth {}`: every answer whose grid is still the user's, as an independent truth set for scoring
/// (`analysis/examples/beat1_score.rs`). `was` is what Summit had, `now` the analysed grid as it is today.
pub fn truth(c: &Connection) -> Result<Value> {
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<f64>, Vec<u8>)> = c
        .prepare(
            "SELECT t.id, t.uid, t.title, t.artist, t.duration_ms, b.data FROM analysis_blobs b JOIN tracks t ON t.id = b.track_id WHERE b.kind = ? ORDER BY t.id",
        )?
        .query_map([TRUTH_BLOB], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, uid, title, artist, dur, data) in rows {
        let a: Answer = serde_json::from_slice(&data)?;
        let gs = library::grids(c, id)?;
        // edited since in the editor: that grid is the user's word now
        let Some(user) = gs.iter().find(|g| g.source == "user" && g.is_active) else { continue };
        let now = gs.iter().find(|g| g.source == "analyzed");
        out.push(json!({"uid": uid, "title": title, "artist": artist, "duration_ms": dur, "how": a.how, "reason": a.reason, "answered_at": a.at,
            "truth": user, "was": a.this, "now": now}));
    }
    Ok(json!({"format": "summit-beat1-truth", "version": 1, "tracks": out}))
}
