//! Typed queries over the library. Functions take a `&Connection` (a reader, or the writer inside
//! `Db::write`, since `Transaction` derefs to `Connection`).

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{new_uid, now_ms};
use crate::{Error, Result};

// =========================================================================================== tracks

/// One row of the library list: everything a table row shows, nothing more.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackRow {
    pub id: i64,
    pub uid: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub duration_ms: Option<i64>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub lufs: Option<f64>,
    pub added_at: i64,
    pub artwork_id: Option<i64>,
    pub path: Option<String>,
    pub missing: bool,
    pub liked: bool,
    pub has_show: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ListQuery {
    /// Full-text search (title, artist, album, remixer, genre, label, comment); prefix-matched per word.
    pub search: Option<String>,
    pub playlist_id: Option<i64>,
    pub liked: bool,
    pub include_missing: bool,
    pub include_hidden: bool,
    /// added_at (default) | title | artist | album | bpm | key | year | duration | genre | label | playlist (position)
    pub sort: Option<String>,
    pub desc: bool,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

const ROW_COLS: &str = "t.id, t.uid, t.title, t.artist, t.album, t.genre, t.label, t.year, t.duration_ms, t.bpm, t.key, \
    t.lufs, t.added_at, t.artwork_id, f.path, COALESCE(f.status <> 'ok', 1), l.track_id IS NOT NULL, \
    EXISTS (SELECT 1 FROM shows s WHERE s.track_id = t.id AND s.is_active = 1)";

fn track_row(r: &Row) -> rusqlite::Result<TrackRow> {
    Ok(TrackRow {
        id: r.get(0)?,
        uid: r.get(1)?,
        title: r.get(2)?,
        artist: r.get(3)?,
        album: r.get(4)?,
        genre: r.get(5)?,
        label: r.get(6)?,
        year: r.get(7)?,
        duration_ms: r.get(8)?,
        bpm: r.get(9)?,
        key: r.get(10)?,
        lufs: r.get(11)?,
        added_at: r.get(12)?,
        artwork_id: r.get(13)?,
        path: r.get(14)?,
        missing: r.get(15)?,
        liked: r.get(16)?,
        has_show: r.get(17)?,
    })
}

/// An FTS5 query from what the user typed: every word must match as a prefix.
pub fn fts_query(s: &str) -> Option<String> {
    let words: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"*", w.replace('"', "")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub fn list_tracks(c: &Connection, q: &ListQuery) -> Result<Vec<TrackRow>> {
    let mut sql = format!("SELECT {ROW_COLS} FROM tracks t LEFT JOIN files f ON f.id = t.file_id LEFT JOIN likes l ON l.track_id = t.id");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    let mut wh: Vec<String> = Vec::new();
    // [library] Smart playlists: their current matches, newest first (a JSON array of ids, joined in order).
    let smart_ids = match q.playlist_id {
        Some(p) => {
            let kind: Option<String> = c.query_row("SELECT kind FROM playlists WHERE id = ?", [p], |r| r.get(0)).optional()?;
            if kind.as_deref() == Some("smart") { Some(playlist_track_ids(c, p)?) } else { None }
        }
        None => None,
    };
    if let Some(ids) = &smart_ids {
        sql.push_str(" JOIN (SELECT CAST(value AS INTEGER) AS track_id, key AS position FROM json_each(?)) pi ON pi.track_id = t.id");
        args.push(serde_json::to_string(ids)?.into());
    } else if let Some(p) = q.playlist_id {
        sql.push_str(" JOIN playlist_items pi ON pi.track_id = t.id AND pi.playlist_id = ?");
        args.push(p.into());
    }
    if let Some(fq) = q.search.as_deref().and_then(fts_query) {
        wh.push("t.id IN (SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?)".into());
        args.push(fq.into());
    }
    if q.liked {
        wh.push("l.track_id IS NOT NULL".into());
    }
    if !q.include_missing {
        wh.push("f.status = 'ok'".into());
    }
    if !q.include_hidden {
        wh.push("t.hidden = 0".into());
    }
    if !wh.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&wh.join(" AND "));
    }
    let col = match q.sort.as_deref().unwrap_or(if q.playlist_id.is_some() {
        "playlist"
    } else {
        "added_at"
    }) {
        "title" => "t.title COLLATE NOCASE",
        "artist" => "t.artist COLLATE NOCASE",
        "album" => "t.album COLLATE NOCASE",
        "genre" => "t.genre COLLATE NOCASE",
        "label" => "t.label COLLATE NOCASE",
        "bpm" => "t.bpm",
        "key" => "t.key",
        "year" => "t.year",
        "duration" => "t.duration_ms",
        "playlist" if q.playlist_id.is_some() => "pi.position",
        _ => "t.added_at",
    };
    sql.push_str(&format!(
        " ORDER BY {col} {}, t.id",
        if q.desc { "DESC" } else { "ASC" }
    ));
    if let Some(l) = q.limit {
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            l.max(0),
            q.offset.unwrap_or(0).max(0)
        ));
    }
    let mut st = c.prepare_cached(&sql)?;
    let rows = st
        .query_map(rusqlite::params_from_iter(args), track_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Fields a user may edit (and the scanner may fill from file tags).
pub const EDITABLE: &[&str] = &[
    "title",
    "artist",
    "album_artist",
    "album",
    "remixer",
    "composer",
    "genre",
    "label",
    "year",
    "track_no",
    "disc_no",
    "grouping",
    "comment",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    #[serde(flatten)]
    pub row: TrackRow,
    pub album_artist: Option<String>,
    pub remixer: Option<String>,
    pub composer: Option<String>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub grouping: Option<String>,
    pub comment: Option<String>,
    pub edited: Vec<String>,
    pub bpm_source: Option<String>,
    pub key_source: Option<String>,
    pub grid_locked: bool,
    pub key_locked: bool,
    pub preview_ms: Option<f64>,
    pub hidden: bool,
    pub updated_at: i64,
    pub file: Option<Value>,
    pub analysis: Vec<Value>,
}

pub fn track_id_by_uid(c: &Connection, uid: &str) -> Result<Option<i64>> {
    Ok(
        c.query_row("SELECT id FROM tracks WHERE uid = ?", [uid], |r| r.get(0))
            .optional()?,
    )
}

pub fn track(c: &Connection, id: i64) -> Result<Option<Track>> {
    let sql = format!(
        "SELECT {ROW_COLS}, t.album_artist, t.remixer, t.composer, t.track_no, t.disc_no, t.grouping, t.comment, t.edited, \
         t.bpm_source, t.key_source, t.grid_locked, t.key_locked, t.preview_ms, t.hidden, t.updated_at, t.file_id \
         FROM tracks t LEFT JOIN files f ON f.id = t.file_id LEFT JOIN likes l ON l.track_id = t.id WHERE t.id = ?"
    );
    let t = c
        .query_row(&sql, [id], |r| {
            let edited: String = r.get(25)?;
            Ok((
                Track {
                    row: track_row(r)?,
                    album_artist: r.get(18)?,
                    remixer: r.get(19)?,
                    composer: r.get(20)?,
                    track_no: r.get(21)?,
                    disc_no: r.get(22)?,
                    grouping: r.get(23)?,
                    comment: r.get(24)?,
                    edited: serde_json::from_str(&edited).unwrap_or_default(),
                    bpm_source: r.get(26)?,
                    key_source: r.get(27)?,
                    grid_locked: r.get(28)?,
                    key_locked: r.get(29)?,
                    preview_ms: r.get(30)?,
                    hidden: r.get(31)?,
                    updated_at: r.get(32)?,
                    file: None,
                    analysis: vec![],
                },
                r.get::<_, Option<i64>>(33)?,
            ))
        })
        .optional()?;
    let Some((mut t, file_id)) = t else {
        return Ok(None);
    };
    if let Some(fid) = file_id {
        t.file = c
            .query_row(
                "SELECT json_object('id', id, 'path', path, 'size', size, 'mtime_ns', mtime_ns, 'content_hash', content_hash, \
                 'format', format, 'sample_rate', sample_rate, 'channels', channels, 'bit_depth', bit_depth, 'bitrate', bitrate, \
                 'duration_ms', duration_ms, 'status', status, 'file_tags', json(file_tags), 'first_seen_at', first_seen_at, \
                 'last_seen_at', last_seen_at, 'missing_since', missing_since) FROM files WHERE id = ?",
                [fid],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|s| serde_json::from_str(&s).ok());
    }
    let mut st = c.prepare_cached(
        "SELECT json_object('kind', kind, 'version', version, 'status', status, 'error', error, 'finished_at', finished_at, 'run_ms', run_ms) \
         FROM analysis_state WHERE track_id = ? ORDER BY kind",
    )?;
    t.analysis = st
        .query_map([id], |r| r.get::<_, String>(0))?
        .filter_map(|s| s.ok().and_then(|s| serde_json::from_str(&s).ok()))
        .collect();
    Ok(Some(t))
}

/// Edit metadata fields (`{"title": "…", "year": 2020, …}`). Edited fields are remembered so rescans keep them;
/// `null` clears a field and also forgets the edit (the file's tag comes back on the next scan).
pub fn update_track(
    c: &Connection,
    id: i64,
    fields: &serde_json::Map<String, Value>,
) -> Result<()> {
    let edited: String =
        c.query_row("SELECT edited FROM tracks WHERE id = ?", [id], |r| r.get(0))?;
    let mut edited: Vec<String> = serde_json::from_str(&edited).unwrap_or_default();
    for (k, v) in fields {
        if !EDITABLE.contains(&k.as_str()) {
            return Err(Error::Msg(format!("field {k} is not editable")));
        }
        let val: rusqlite::types::Value = match v {
            Value::Null => rusqlite::types::Value::Null,
            Value::Number(n) if n.is_i64() => n.as_i64().unwrap().into(),
            Value::Number(n) => n.as_f64().unwrap_or(0.0).into(),
            Value::String(s) => s.clone().into(),
            other => other.to_string().into(),
        };
        c.execute(
            &format!("UPDATE tracks SET {k} = ? WHERE id = ?"),
            params![val, id],
        )?;
        edited.retain(|e| e != k);
        if !v.is_null() {
            edited.push(k.clone());
        }
    }
    c.execute(
        "UPDATE tracks SET edited = ?, updated_at = ? WHERE id = ?",
        params![serde_json::to_string(&edited)?, now_ms(), id],
    )?;
    Ok(())
}

pub fn set_hidden(c: &Connection, id: i64, hidden: bool) -> Result<()> {
    c.execute(
        "UPDATE tracks SET hidden = ?, updated_at = ? WHERE id = ?",
        params![hidden, now_ms(), id],
    )?;
    Ok(())
}

// =========================================================================================== beatgrids and keys

/// A tempo marker of a dynamic grid. Packed in `beatgrids.markers` as 16 bytes little-endian:
/// f64 position_ms, f32 bpm (tempo from here to the next marker), u8 beat_in_bar (1-based), u8 flags, u16 reserved.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct TempoMarker {
    pub position_ms: f64,
    pub bpm: f32,
    pub beat_in_bar: u8,
    /// bit 0: placed or moved by the user; bit 1: anchor (pinned to a transient)
    #[serde(default)]
    pub flags: u8,
}

pub const MARKER_USER: u8 = 1;
pub const MARKER_ANCHOR: u8 = 2;

pub fn pack_markers(m: &[TempoMarker]) -> Vec<u8> {
    let mut out = Vec::with_capacity(m.len() * 16);
    for x in m {
        out.extend_from_slice(&x.position_ms.to_le_bytes());
        out.extend_from_slice(&x.bpm.to_le_bytes());
        out.push(x.beat_in_bar);
        out.push(x.flags);
        out.extend_from_slice(&[0, 0]);
    }
    out
}

pub fn unpack_markers(b: &[u8]) -> Vec<TempoMarker> {
    b.chunks_exact(16)
        .map(|c| TempoMarker {
            position_ms: f64::from_le_bytes(c[0..8].try_into().unwrap()),
            bpm: f32::from_le_bytes(c[8..12].try_into().unwrap()),
            beat_in_bar: c[12],
            flags: c[13],
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Beatgrid {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub imported_from: Option<String>,
    #[serde(default)]
    pub analyzer_version: Option<i64>,
    #[serde(default)]
    pub is_active: bool,
    pub bpm: f64,
    pub first_beat_ms: f64,
    #[serde(default = "four")]
    pub beats_per_bar: i64,
    /// Empty = static grid.
    #[serde(default)]
    pub markers: Vec<TempoMarker>,
    #[serde(default)]
    pub confidence: Option<f64>,
    /// [sync] The static (one-tempo) grid stored next to a dynamic one (analysed rows; NULL
    /// columns = none). Perform's "Sync to: Static" uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_grid: Option<StaticGrid>,
}

/// [sync] A constant grid: `bpm` from the downbeat at `first_beat_ms`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct StaticGrid {
    pub bpm: f64,
    pub first_beat_ms: f64,
    #[serde(default)]
    pub confidence: Option<f64>,
}

/// [sync] Marker flag: low confidence from this marker to the next (no clear hits, rubato).
pub const MARKER_UNSURE: u8 = 4;

fn four() -> i64 {
    4
}

pub const SOURCES: &[&str] = &["analyzed", "user", "imported"];

fn check_source(s: &str) -> Result<()> {
    if SOURCES.contains(&s) {
        Ok(())
    } else {
        Err(Error::Msg(format!(
            "source must be analyzed, user or imported, got {s}"
        )))
    }
}

pub fn grids(c: &Connection, track: i64) -> Result<Vec<Beatgrid>> {
    let mut st = c.prepare_cached(
        "SELECT id, source, imported_from, analyzer_version, is_active, bpm, first_beat_ms, beats_per_bar, markers, confidence, \
         static_bpm, static_first_beat_ms, static_confidence \
         FROM beatgrids WHERE track_id = ? ORDER BY is_active DESC, source",
    )?;
    let v = st
        .query_map([track], |r| {
            Ok(Beatgrid {
                id: r.get(0)?,
                source: r.get(1)?,
                imported_from: r.get(2)?,
                analyzer_version: r.get(3)?,
                is_active: r.get(4)?,
                bpm: r.get(5)?,
                first_beat_ms: r.get(6)?,
                beats_per_bar: r.get(7)?,
                markers: r
                    .get::<_, Option<Vec<u8>>>(8)?
                    .map(|b| unpack_markers(&b))
                    .unwrap_or_default(),
                confidence: r.get(9)?,
                static_grid: r.get::<_, Option<f64>>(10)?.zip(r.get::<_, Option<f64>>(11)?).map(|(bpm, first_beat_ms)| {
                    StaticGrid { bpm, first_beat_ms, confidence: r.get::<_, Option<f64>>(12).ok().flatten() }
                }),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

pub fn active_grid(c: &Connection, track: i64) -> Result<Option<Beatgrid>> {
    Ok(grids(c, track)?.into_iter().find(|g| g.is_active))
}

/// [onebar] An imported tempo without a beat 1: a BPM from a tag or another app stored with first beat 0 and no
/// markers. Its "beats" start at 0:00 whatever the audio does, so nothing may count beats or bars on it.
pub fn phaseless(g: &Beatgrid) -> bool {
    g.source == "imported" && g.first_beat_ms <= 0.0 && g.markers.is_empty()
}

/// [onebar] Analysed grids at or below this confidence are shown as "not checked".
pub const GRID_UNSURE: f64 = 0.3;
/// [onebar] Two tempos further apart than this are different tempos, not the same one measured twice.
pub const TEMPO_SAME: f64 = 0.01;

/// [onebar] The grid the app counts on for a track, and why it is that one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayedGrid {
    pub grid: Beatgrid,
    /// - "user": the user's own grid; "active": the active grid, which has a real first beat;
    /// - "analyzed": the active grid is a BPM without a beat 1, the analysis measured the beats;
    /// - "octave": the same, and the analysis counts at double or half the known BPM: its beats, at the known BPM's
    ///   speed;
    /// - "tempo": the same, and the two tempos disagree: the analysed grid is used (beats measured on the audio);
    /// - "no_beat1": only a BPM is known; its beats start at 0:00.
    pub why: &'static str,
    /// The user should look at it: low confidence, two different tempos, or no beat 1 at all.
    pub check: bool,
    /// The active grid's BPM when `grid` is another one.
    pub known_bpm: Option<f64>,
}

/// [onebar] The one rule for "which beats and bars": the user's grid; else the active grid if it has a real first
/// beat; else the analysed grid. Decks, export, the lighting reference and the editor all use this. Decided when
/// read: no row changes, and the tempo and the beats always come from the same grid.
pub fn played_grid(gs: &[Beatgrid]) -> Option<PlayedGrid> {
    let active = gs.iter().find(|g| g.is_active);
    if let Some(a) = active.filter(|a| !phaseless(a)) {
        let user = a.source == "user";
        let unsure = !user && a.confidence.is_some_and(|c| c <= GRID_UNSURE);
        let grid = if a.source == "analyzed" { steadier(a) } else { None }.unwrap_or_else(|| a.clone());
        return Some(PlayedGrid { grid, why: if user { "user" } else { "active" }, check: unsure, known_bpm: None });
    }
    // a grid the user made and then left is not used again on its own
    let measured = gs.iter().find(|g| g.source == "analyzed").or_else(|| gs.iter().find(|g| !phaseless(g)));
    let steady = measured.and_then(steadier);
    let Some(m) = steady.as_ref().or(measured) else {
        return active.or(gs.first()).map(|a| PlayedGrid { grid: a.clone(), why: "no_beat1", check: true, known_bpm: None });
    };
    let known = active.map(|a| a.bpm).filter(|b| *b > 0.0);
    let unsure = m.confidence.is_some_and(|c| c <= GRID_UNSURE);
    let near = |r: f64| known.is_some_and(|k| (m.bpm * r / k - 1.0).abs() <= TEMPO_SAME);
    let (grid, why, check) = if known.is_none() || near(1.0) {
        (m.clone(), "analyzed", unsure)
    } else if near(2.0) {
        (at_octave(m, true), "octave", true)
    } else if near(0.5) {
        (at_octave(m, false), "octave", true)
    } else {
        (m.clone(), "tempo", true)
    };
    Some(PlayedGrid { grid, why, check, known_bpm: known })
}

/// [onebar] An analysed grid whose stored static version fits badly (one skipped beat throws a plain fit off for the
/// whole song), with the steady one instead when that carries at least half the beats and clearly more. Nothing is
/// stored: STATIC reads right without a re-analysis.
fn steadier(g: &Beatgrid) -> Option<Beatgrid> {
    let was = g.static_grid?.confidence.filter(|c| *c < 0.5)?;
    let s = steady_grid(g, g.markers.last()?.position_ms + 1.0)?;
    let is = s.confidence?;
    (is >= 0.5 && is >= was + 0.2).then(|| Beatgrid { static_grid: Some(s), ..g.clone() })
}

/// [onebar] The one constant tempo that carries the most of a grid's beats (within 25 ms), its beat 1 the one most of
/// those beats agree on; `confidence` is their share. A plain fit through every beat is thrown off everywhere by one
/// skipped or inserted beat; this one keeps the long steady part and misses only the rest. None: no steady part.
pub fn steady_grid(g: &Beatgrid, end_ms: f64) -> Option<StaticGrid> {
    const NEAR_MS: f64 = 25.0;
    let bpb = g.beats_per_bar.max(1);
    let mut b: Vec<(f64, i64)> = vec![]; // (time, number in the bar from 0)
    for (i, m) in g.markers.iter().enumerate() {
        let p = 60_000.0 / m.bpm as f64;
        if !(p > 1.0 && p.is_finite()) {
            return None;
        }
        let end = g.markers.get(i + 1).map_or(end_ms, |n| n.position_ms - 0.25 * p);
        let mut k = 0;
        while m.position_ms + k as f64 * p < end && b.len() < 20_000 {
            b.push((m.position_ms + k as f64 * p, (m.beat_in_bar.max(1) as i64 - 1 + k).rem_euclid(bpb)));
            k += 1;
        }
    }
    if b.len() < 32 {
        return None;
    }
    // least squares of time over beat number; numbers come from the lattice so far, so a slip does not add up
    let fit = |x: &[(f64, f64)]| -> Option<(f64, f64)> {
        let n = x.len() as f64;
        let (mk, mt) = (x.iter().map(|v| v.0).sum::<f64>() / n, x.iter().map(|v| v.1).sum::<f64>() / n);
        let (sxy, sxx) = x.iter().fold((0.0, 0.0), |s, v| (s.0 + (v.0 - mk) * (v.1 - mt), s.1 + (v.0 - mk).powi(2)));
        (sxx > 0.0 && sxy > 0.0).then(|| (sxy / sxx, mt - mk * sxy / sxx))
    };
    let on = |(p, t0): (f64, f64)| -> Vec<(f64, f64)> {
        b.iter().map(|x| (((x.0 - t0) / p).round(), x.0)).filter(|x| (x.1 - t0 - x.0 * p).abs() <= NEAR_MS).collect()
    };
    let mut best: Option<((f64, f64), usize)> = None;
    let win = 32.min(b.len());
    for s in (0..=b.len() - win).step_by(((b.len() - win) / 24).max(1)) {
        let w: Vec<(f64, f64)> = b[s..s + win].iter().enumerate().map(|(i, x)| (i as f64, x.0)).collect();
        let Some(mut l) = fit(&w) else { continue };
        if w.iter().any(|x| (x.1 - l.1 - x.0 * l.0).abs() > NEAR_MS) {
            continue;
        }
        for _ in 0..4 {
            let Some(n) = fit(&on(l)) else { break };
            l = n;
        }
        let n = on(l).len();
        if best.is_none_or(|x| n > x.1) {
            best = Some((l, n));
        }
    }
    let ((p, t0), n) = best?;
    let mut votes = vec![0usize; bpb as usize];
    for x in &b {
        let k = ((x.0 - t0) / p).round();
        if (x.0 - t0 - k * p).abs() <= NEAR_MS {
            votes[(k as i64 - x.1).rem_euclid(bpb) as usize] += 1;
        }
    }
    let one = (0..votes.len()).max_by_key(|&k| votes[k])?;
    let bar = p * bpb as f64;
    let mut first = (t0 + one as f64 * p).rem_euclid(bar);
    if first < 0.01 {
        first += bar;
    }
    Some(StaticGrid { bpm: 60_000.0 / p, first_beat_ms: first, confidence: Some(n as f64 / b.len() as f64) })
}

/// [onebar] The analysed grid at the octave of `known_bpm`, whatever is active: Summit's own word on the beats.
pub fn measured_grid(gs: &[Beatgrid], known_bpm: f64) -> Option<Beatgrid> {
    let m = gs.iter().find(|g| g.source == "analyzed")?;
    let known = Beatgrid { source: "imported".into(), is_active: true, bpm: known_bpm, first_beat_ms: 0.0, markers: vec![], static_grid: None, ..m.clone() };
    played_grid(&[known, Beatgrid { is_active: false, ..m.clone() }]).map(|p| p.grid)
}

/// [onebar] The same beats counted at double (`up`) or half speed; the first beat stays a downbeat. Going to half
/// speed, a marker that falls between two of the slower beats moves on to the next one.
fn at_octave(g: &Beatgrid, up: bool) -> Beatgrid {
    let r = if up { 2.0 } else { 0.5 };
    let bpb = g.beats_per_bar.max(1);
    let mut out = g.clone();
    out.bpm *= r;
    if let Some(s) = &mut out.static_grid {
        s.bpm *= r;
    }
    out.markers.clear();
    let mut beat = 0i64; // the marker's beat number, counted at the grid's own speed from the first marker's bar
    for (i, m) in g.markers.iter().enumerate() {
        if i == 0 {
            // (A pick-up counts back from the first bar line: that one stays a bar line at half speed.)
            beat = m.beat_in_bar.max(1) as i64 - 1;
            if beat > 0 {
                beat -= bpb;
            }
        } else {
            let p = &g.markers[i - 1];
            beat += ((m.position_ms - p.position_ms) * p.bpm as f64 / 60_000.0).round() as i64;
        }
        let mut x = m.clone();
        x.bpm = (m.bpm as f64 * r) as _;
        let n = if up {
            beat * 2
        } else {
            if beat.rem_euclid(2) == 1 {
                x.position_ms += 60_000.0 / m.bpm as f64;
            }
            (beat + 1).div_euclid(2)
        };
        x.beat_in_bar = (n.rem_euclid(bpb) + 1) as u8;
        if out.markers.last().is_none_or(|l: &TempoMarker| x.position_ms - l.position_ms > 1.0) {
            out.markers.push(x);
        }
    }
    out
}

/// Store a grid for `source` (replacing that source's previous one). Activation rules:
/// - `user`: always activated, and the track's grid is locked (re-analysis can't replace it).
/// - `analyzed`: activated unless the track's grid is locked or a user grid is active.
/// - `imported`: activated only when nothing is active yet or the active one is also imported.
///
/// Returns the grid id and whether it became active.
pub fn put_grid(c: &Connection, track: i64, source: &str, g: &Beatgrid) -> Result<(i64, bool)> {
    check_source(source)?;
    if !(g.bpm > 0.0 && g.bpm < 1000.0) {
        return Err(Error::Msg(format!("bpm {} out of range", g.bpm)));
    }
    let now = now_ms();
    let markers = (!g.markers.is_empty()).then(|| pack_markers(&g.markers));
    c.execute(
        "INSERT INTO beatgrids (track_id, source, imported_from, analyzer_version, is_active, bpm, first_beat_ms, beats_per_bar, markers, confidence, created_at, updated_at,
           static_bpm, static_first_beat_ms, static_confidence)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11, ?12, ?13)
         ON CONFLICT (track_id, source) DO UPDATE SET imported_from = excluded.imported_from, analyzer_version = excluded.analyzer_version,
           bpm = excluded.bpm, first_beat_ms = excluded.first_beat_ms, beats_per_bar = excluded.beats_per_bar, markers = excluded.markers,
           confidence = excluded.confidence, updated_at = excluded.updated_at, static_bpm = excluded.static_bpm,
           static_first_beat_ms = excluded.static_first_beat_ms, static_confidence = excluded.static_confidence",
        params![track, source, g.imported_from, g.analyzer_version, g.bpm, g.first_beat_ms, g.beats_per_bar, markers, g.confidence, now,
                g.static_grid.map(|s| s.bpm), g.static_grid.map(|s| s.first_beat_ms), g.static_grid.and_then(|s| s.confidence)],
    )?;
    let id: i64 = c.query_row(
        "SELECT id FROM beatgrids WHERE track_id = ? AND source = ?",
        params![track, source],
        |r| r.get(0),
    )?;
    let (locked, active_src): (bool, Option<String>) = c.query_row(
        "SELECT grid_locked, (SELECT source FROM beatgrids WHERE track_id = t.id AND is_active = 1) FROM tracks t WHERE id = ?",
        [track],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let activate = match source {
        "user" => true,
        // An analysis never displaces a user's or an imported value (rekordbox's BPM the user relies on): it is
        // stored next to it, and the user switches to it with `activate_grid(.., "analyzed")` / `reset_grid`.
        "analyzed" => !locked && matches!(active_src.as_deref(), None | Some("analyzed")),
        _ => !locked && matches!(active_src.as_deref(), None | Some("imported")),
    };
    if activate {
        activate_grid(c, track, source)?;
        if source == "user" {
            c.execute("UPDATE tracks SET grid_locked = 1 WHERE id = ?", [track])?;
        }
    } else if active_src.as_deref() == Some(source) {
        sync_bpm(c, track)?; // the active row itself changed
    }
    crate::jobs::nothing_found(c, Some(track))?;
    Ok((id, activate || active_src.as_deref() == Some(source)))
}

fn sync_bpm(c: &Connection, track: i64) -> Result<()> {
    c.execute(
        "UPDATE tracks SET bpm = (SELECT bpm FROM beatgrids WHERE track_id = ?1 AND is_active = 1),
           bpm_source = (SELECT source FROM beatgrids WHERE track_id = ?1 AND is_active = 1), updated_at = ?2 WHERE id = ?1",
        params![track, now_ms()],
    )?;
    Ok(())
}

/// [sync] Which grid Perform syncs this track to: Some("static"|"dynamic") remembered, None =
/// the app default (setting `perform.sync_grid`).
pub fn sync_grid(c: &Connection, track: i64) -> Result<Option<String>> {
    Ok(c.query_row("SELECT sync_grid FROM tracks WHERE id = ?", [track], |r| r.get(0))?)
}

/// [sync] Remember (or with None forget) the track's Static/Dynamic choice.
pub fn set_sync_grid(c: &Connection, track: i64, mode: Option<&str>) -> Result<()> {
    if let Some(m) = mode {
        if m != "static" && m != "dynamic" {
            return Err(Error::Msg(format!("sync grid must be static or dynamic, got {m}")));
        }
    }
    c.execute("UPDATE tracks SET sync_grid = ?, updated_at = ? WHERE id = ?", params![mode, now_ms(), track])?;
    Ok(())
}

/// Make `source`'s grid the active one ("reset to analyzed" = `activate_grid(t, "analyzed")` + unlock).
pub fn activate_grid(c: &Connection, track: i64, source: &str) -> Result<()> {
    check_source(source)?;
    let exists: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM beatgrids WHERE track_id = ? AND source = ?)",
        params![track, source],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(Error::Msg(format!("track {track} has no {source} grid")));
    }
    c.execute(
        "UPDATE beatgrids SET is_active = 0 WHERE track_id = ? AND is_active = 1",
        [track],
    )?;
    c.execute(
        "UPDATE beatgrids SET is_active = 1 WHERE track_id = ? AND source = ?",
        params![track, source],
    )?;
    sync_bpm(c, track)
}

/// Back to the analyzer's grid: activates it (if there is one), unlocks the track; the user's grid is kept
/// (not active) unless `discard_user`.
pub fn reset_grid(c: &Connection, track: i64, discard_user: bool) -> Result<()> {
    c.execute("UPDATE tracks SET grid_locked = 0 WHERE id = ?", [track])?;
    let has: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM beatgrids WHERE track_id = ? AND source = 'analyzed')",
        [track],
        |r| r.get(0),
    )?;
    if has {
        activate_grid(c, track, "analyzed")?;
    }
    if discard_user {
        c.execute(
            "DELETE FROM beatgrids WHERE track_id = ? AND source = 'user'",
            [track],
        )?;
        sync_bpm(c, track)?;
    }
    Ok(())
}

/// Lock = "this grid is right, keep it". Locking an analyzed or imported grid adopts it as the user's grid (a copy
/// with source `user`), so later re-analysis, which only ever rewrites the `analyzed` row, can't move it.
pub fn set_grid_locked(c: &Connection, track: i64, locked: bool) -> Result<()> {
    if locked {
        // [onebar] what the user sees and calls right is the played grid, not an imported BPM without a beat 1
        if let Some(p) = played_grid(&grids(c, track)?).filter(|p| p.grid.source != "user") {
            c.execute("DELETE FROM beatgrids WHERE track_id = ? AND source = 'user'", [track])?;
            put_grid(c, track, "user", &p.grid)?;
            activate_grid(c, track, "user")?;
        }
    }
    c.execute(
        "UPDATE tracks SET grid_locked = ?, updated_at = ? WHERE id = ?",
        params![locked, now_ms(), track],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyResult {
    #[serde(default)]
    pub source: String,
    pub key: String,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub alternatives: Option<Value>,
    #[serde(default)]
    pub analyzer_version: Option<i64>,
    #[serde(default)]
    pub is_active: bool,
}

pub fn keys(c: &Connection, track: i64) -> Result<Vec<KeyResult>> {
    let mut st = c.prepare_cached(
        "SELECT k.source, k.key, k.confidence, k.alternatives, k.analyzer_version, t.key_source = k.source \
         FROM track_keys k JOIN tracks t ON t.id = k.track_id WHERE k.track_id = ? ORDER BY k.source",
    )?;
    let v = st
        .query_map([track], |r| {
            Ok(KeyResult {
                source: r.get(0)?,
                key: r.get(1)?,
                confidence: r.get(2)?,
                alternatives: r
                    .get::<_, Option<String>>(3)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                analyzer_version: r.get(4)?,
                is_active: r.get::<_, Option<bool>>(5)?.unwrap_or(false),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// Store a key for `source`; activation rules as for grids (user locks; analyzed respects the lock).
pub fn put_key(c: &Connection, track: i64, source: &str, k: &KeyResult) -> Result<bool> {
    check_source(source)?;
    c.execute(
        "INSERT OR REPLACE INTO track_keys (track_id, source, key, confidence, alternatives, analyzer_version, created_at) VALUES (?,?,?,?,?,?,?)",
        params![track, source, k.key, k.confidence, k.alternatives.as_ref().map(|a| a.to_string()), k.analyzer_version, now_ms()],
    )?;
    let (locked, cur): (bool, Option<String>) = c.query_row(
        "SELECT key_locked, key_source FROM tracks WHERE id = ?",
        [track],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let activate = match source {
        "user" => true,
        "analyzed" => !locked && matches!(cur.as_deref(), None | Some("analyzed")),
        _ => !locked && matches!(cur.as_deref(), None | Some("imported")),
    } || cur.as_deref() == Some(source);
    if activate {
        activate_key(c, track, source)?;
        if source == "user" {
            c.execute("UPDATE tracks SET key_locked = 1 WHERE id = ?", [track])?;
        }
    }
    crate::jobs::nothing_found(c, Some(track))?;
    Ok(activate)
}

pub fn activate_key(c: &Connection, track: i64, source: &str) -> Result<()> {
    let n = c.execute(
        "UPDATE tracks SET key = (SELECT key FROM track_keys WHERE track_id = ?1 AND source = ?2), key_source = ?2, updated_at = ?3
         WHERE id = ?1 AND EXISTS (SELECT 1 FROM track_keys WHERE track_id = ?1 AND source = ?2)",
        params![track, source, now_ms()],
    )?;
    if n == 0 {
        return Err(Error::Msg(format!("track {track} has no {source} key")));
    }
    Ok(())
}

pub fn reset_key(c: &Connection, track: i64, discard_user: bool) -> Result<()> {
    c.execute("UPDATE tracks SET key_locked = 0 WHERE id = ?", [track])?;
    let _ = activate_key(c, track, "analyzed");
    if discard_user {
        c.execute(
            "DELETE FROM track_keys WHERE track_id = ? AND source = 'user'",
            [track],
        )?;
        if c.query_row(
            "SELECT key_source = 'user' FROM tracks WHERE id = ?",
            [track],
            |r| r.get::<_, Option<bool>>(0),
        )? == Some(true)
        {
            c.execute(
                "UPDATE tracks SET key = NULL, key_source = NULL WHERE id = ?",
                [track],
            )?;
        }
    }
    Ok(())
}

/// Like `set_grid_locked`: locking adopts the active key as the user's.
pub fn set_key_locked(c: &Connection, track: i64, locked: bool) -> Result<()> {
    if locked {
        let cur: Option<String> =
            c.query_row("SELECT key_source FROM tracks WHERE id = ?", [track], |r| {
                r.get(0)
            })?;
        if let Some(src) = cur.filter(|s| s != "user") {
            c.execute(
                "INSERT OR REPLACE INTO track_keys (track_id, source, key, confidence, alternatives, analyzer_version, created_at)
                 SELECT track_id, 'user', key, confidence, alternatives, analyzer_version, ? FROM track_keys WHERE track_id = ? AND source = ?",
                params![now_ms(), track, src],
            )?;
            activate_key(c, track, "user")?;
        }
    }
    c.execute(
        "UPDATE tracks SET key_locked = ?, updated_at = ? WHERE id = ?",
        params![locked, now_ms(), track],
    )?;
    Ok(())
}

// =========================================================================================== waveforms

pub fn waveform(
    c: &Connection,
    track: i64,
    resolution: &str,
) -> Result<Option<(String, f64, Vec<u8>)>> {
    Ok(c.query_row(
        "SELECT format, bins_per_second, data FROM waveforms WHERE track_id = ? AND resolution = ?",
        params![track, resolution],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()?)
}

// =========================================================================================== cues

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Cue {
    #[serde(default)]
    pub id: i64,
    /// load | memory | hot
    pub kind: String,
    #[serde(default)]
    pub slot: Option<i64>,
    pub start_ms: f64,
    #[serde(default)]
    pub end_ms: Option<f64>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "user")]
    pub source: String,
}
fn user() -> String {
    "user".into()
}

pub fn cues(c: &Connection, track: i64) -> Result<Vec<Cue>> {
    let mut st = c.prepare_cached(
        "SELECT id, kind, slot, start_ms, end_ms, name, color, source FROM cues WHERE track_id = ? ORDER BY kind, slot, start_ms",
    )?;
    let v = st
        .query_map([track], |r| {
            Ok(Cue {
                id: r.get(0)?,
                kind: r.get(1)?,
                slot: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                name: r.get(5)?,
                color: r.get(6)?,
                source: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// Replace all of a track's cues.
pub fn set_cues(c: &Connection, track: i64, cues: &[Cue]) -> Result<()> {
    let now = now_ms();
    c.execute("DELETE FROM cues WHERE track_id = ?", [track])?;
    let mut st = c.prepare_cached(
        "INSERT INTO cues (track_id, kind, slot, start_ms, end_ms, name, color, source, created_at, updated_at) VALUES (?,?,?,?,?,?,?,?,?,?)",
    )?;
    for q in cues {
        st.execute(params![
            track, q.kind, q.slot, q.start_ms, q.end_ms, q.name, q.color, q.source, now, now
        ])?;
    }
    Ok(())
}

/// Store auto cues (`source = 'analyzed'`): the track's previous auto cues go, user and imported cues stay
/// untouched. A cue that would collide with one of them (a taken hot-cue slot, a second load cue) is skipped,
/// as is a memory cue within 20 ms of an existing cue. Returns how many were stored.
pub fn put_auto_cues(c: &Connection, track: i64, cues: &[Cue]) -> Result<usize> {
    let old: Vec<(String, Option<i64>, f64)> = c
        .prepare_cached("SELECT kind, slot, start_ms FROM cues WHERE track_id = ? AND source = 'analyzed' AND end_ms IS NULL")?
        .query_map([track], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute("DELETE FROM cues WHERE track_id = ? AND source = 'analyzed'", [track])?;
    let now = now_ms();
    // A deck loaded before this still shows the old ones: `retired_cues` lets its next save tell them from the user's.
    let retired: Vec<&(String, Option<i64>, f64)> =
        old.iter().filter(|o| !cues.iter().any(|q| q.kind == o.0 && q.slot == o.1 && (q.start_ms - o.2).abs() < 1.0)).collect();
    if !retired.is_empty() {
        c.execute(
            "INSERT OR REPLACE INTO analysis_blobs (track_id, kind, format, data, analyzer_version, updated_at) VALUES (?, 'retired_cues', 'json', ?, 1, ?)",
            params![track, serde_json::to_vec(&retired)?, now],
        )?;
    }
    let mut n = 0;
    for q in cues {
        if q.kind == "memory" {
            let near: i64 = c.query_row(
                "SELECT COUNT(*) FROM cues WHERE track_id = ? AND abs(start_ms - ?) < 20 AND (end_ms IS NULL) = (? IS NULL)",
                params![track, q.start_ms, q.end_ms],
                |r| r.get(0),
            )?;
            if near > 0 {
                continue;
            }
        }
        n += c.execute(
            "INSERT OR IGNORE INTO cues (track_id, kind, slot, start_ms, end_ms, name, color, source, created_at, updated_at)
             VALUES (?,?,?,?,?,?,?,'analyzed',?,?)",
            params![track, q.kind, q.slot, q.start_ms, q.end_ms, q.name, q.color, now, now],
        )?;
    }
    Ok(n)
}

/// The auto cues the last re-analysis replaced: (kind, slot, ms).
pub fn retired_cues(c: &Connection, track: i64) -> Result<Vec<(String, Option<i64>, f64)>> {
    let b: Option<Vec<u8>> =
        c.query_row("SELECT data FROM analysis_blobs WHERE track_id = ? AND kind = 'retired_cues'", [track], |r| r.get(0)).optional()?;
    Ok(b.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
}

/// Accept auto cues: they become the user's (`source = 'user'`), so re-analysis leaves them alone.
/// `ids` = None accepts all of the track's auto cues.
pub fn accept_auto_cues(c: &Connection, track: i64, ids: Option<&[i64]>) -> Result<usize> {
    let now = now_ms();
    Ok(match ids {
        None => c.execute(
            "UPDATE cues SET source = 'user', updated_at = ? WHERE track_id = ? AND source = 'analyzed'",
            params![now, track],
        )?,
        Some(ids) => {
            let mut n = 0;
            for id in ids {
                n += c.execute(
                    "UPDATE cues SET source = 'user', updated_at = ? WHERE track_id = ? AND id = ? AND source = 'analyzed'",
                    params![now, track, id],
                )?;
            }
            n
        }
    })
}

/// Remove auto cues (all of the track's, or `ids`); user and imported cues stay.
pub fn clear_auto_cues(c: &Connection, track: i64, ids: Option<&[i64]>) -> Result<usize> {
    Ok(match ids {
        None => c.execute("DELETE FROM cues WHERE track_id = ? AND source = 'analyzed'", [track])?,
        Some(ids) => {
            let mut n = 0;
            for id in ids {
                n += c.execute(
                    "DELETE FROM cues WHERE track_id = ? AND id = ? AND source = 'analyzed'",
                    params![track, id],
                )?;
            }
            n
        }
    })
}

/// A phrase or section (`segments`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub level: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub energy: Option<f64>,
    pub confidence: Option<f64>,
    pub source: String,
}

pub fn segments(c: &Connection, track: i64) -> Result<Vec<Segment>> {
    let mut st = c.prepare_cached(
        "SELECT level, start_ms, end_ms, kind, label, energy, confidence, source FROM segments WHERE track_id = ? ORDER BY level, start_ms",
    )?;
    let v = st
        .query_map([track], |r| {
            Ok(Segment {
                level: r.get(0)?,
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                kind: r.get(3)?,
                label: r.get(4)?,
                energy: r.get(5)?,
                confidence: r.get(6)?,
                source: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

// =========================================================================================== likes, plays

pub fn set_like(c: &Connection, track: i64, liked: bool) -> Result<()> {
    if liked {
        c.execute(
            "INSERT OR IGNORE INTO likes VALUES (?, ?)",
            params![track, now_ms()],
        )?;
    } else {
        c.execute("DELETE FROM likes WHERE track_id = ?", [track])?;
    }
    Ok(())
}

pub fn record_play(
    c: &Connection,
    track: i64,
    secs: f64,
    client: &str,
    context: &str,
    set_id: Option<i64>,
    deck: Option<i64>,
) -> Result<i64> {
    c.execute(
        "INSERT INTO plays (track_id, at, secs, client, context, set_id, deck) VALUES (?,?,?,?,?,?,?)",
        params![track, now_ms(), secs, client, context, set_id, deck],
    )?;
    Ok(c.last_insert_rowid())
}

// [rec] Recording & Reliability: a recorded DJ set and its tracklist (sets / plays). -----------------

/// One tracklist entry of a recorded set: the track, when it was first heard (unix ms), how long.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SetPlay {
    pub uid: String,
    pub at: i64,
    pub secs: f64,
    #[serde(default)]
    pub deck: Option<i64>,
}

/// Save a set (kind set/practice/listening) with its plays (context `deck`, client `mac`). Plays whose
/// track isn't in the library are skipped. Returns (set id, plays written).
pub fn save_set(
    c: &Connection,
    kind: &str,
    name: Option<&str>,
    started_at: i64,
    ended_at: Option<i64>,
    notes: Option<&str>,
    plays: &[SetPlay],
) -> Result<(i64, usize)> {
    c.execute(
        "INSERT INTO sets (uid, kind, name, started_at, ended_at, notes) VALUES (?,?,?,?,?,?)",
        params![new_uid(), kind, name, started_at, ended_at, notes],
    )?;
    let set = c.last_insert_rowid();
    let mut n = 0;
    for p in plays {
        if let Some(t) = track_id_by_uid(c, &p.uid)? {
            c.execute(
                "INSERT INTO plays (track_id, at, secs, client, context, set_id, deck) VALUES (?,?,?,'mac','deck',?,?)",
                params![t, p.at, p.secs, set, p.deck],
            )?;
            n += 1;
        }
    }
    Ok((set, n))
}
// [/rec] --------------------------------------------------------------------------------------------

// =========================================================================================== playlists

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaylistNode {
    pub id: i64,
    pub uid: String,
    pub parent_id: Option<i64>,
    pub kind: String,
    pub name: String,
    pub position: f64,
    pub count: i64,
    pub smart: Option<Value>,
    pub version: i64,
}

/// The whole tree, flat (parent_id + position give the shape), depth-first order.
pub fn playlists(c: &Connection) -> Result<Vec<PlaylistNode>> {
    let mut st = c.prepare_cached(
        "WITH RECURSIVE tree(id, path) AS (
           SELECT id, printf('%012.3f.%d', position, id) FROM playlists WHERE parent_id IS NULL
           UNION ALL SELECT p.id, tree.path || '/' || printf('%012.3f.%d', p.position, p.id) FROM playlists p JOIN tree ON p.parent_id = tree.id)
         SELECT p.id, p.uid, p.parent_id, p.kind, p.name, p.position, (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id),
                p.smart, p.version
         FROM playlists p JOIN tree ON tree.id = p.id ORDER BY tree.path",
    )?;
    let v = st
        .query_map([], |r| {
            Ok(PlaylistNode {
                id: r.get(0)?,
                uid: r.get(1)?,
                parent_id: r.get(2)?,
                kind: r.get(3)?,
                name: r.get(4)?,
                position: r.get(5)?,
                count: r.get(6)?,
                smart: r
                    .get::<_, Option<String>>(7)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                version: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut v = v;
    // [library] Smart playlists count what their rules match now.
    let ctx = crate::smart::Ctx::default();
    for n in v.iter_mut().filter(|n| n.kind == "smart") {
        n.count = n.smart.as_ref().and_then(|s| crate::smart::evaluate(c, s, &ctx).ok()).map(|v| v.len() as i64).unwrap_or(0);
    }
    Ok(v)
}

pub fn create_playlist(
    c: &Connection,
    name: &str,
    kind: &str,
    parent: Option<i64>,
    smart: Option<&Value>,
) -> Result<i64> {
    create_playlist_as(c, None, name, kind, parent, smart)
}

/// [`create_playlist`] with the id a deleted one had (`was`: Undo brings it back), so what remembers playlists by id
/// still means it. A new playlist may have taken that id since: then this one gets another, and the exports that
/// remembered the old id follow it.
pub fn create_playlist_as(
    c: &Connection,
    was: Option<i64>,
    name: &str,
    kind: &str,
    parent: Option<i64>,
    smart: Option<&Value>,
) -> Result<i64> {
    let was = was.filter(|&id| id > 0);
    let free = match was {
        Some(id) => !c.query_row("SELECT EXISTS (SELECT 1 FROM playlists WHERE id = ?)", [id], |r| r.get::<_, bool>(0))?,
        None => false,
    };
    let now = now_ms();
    if kind == "smart" {
        // [library] Refuse rules that don't compile, at the write.
        crate::smart::validate(c, smart.unwrap_or(&Value::Null))?;
    }
    let pos: f64 = c.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM playlists WHERE parent_id IS ?",
        [parent],
        |r| r.get(0),
    )?;
    c.execute(
        "INSERT INTO playlists (id, uid, parent_id, kind, name, position, smart, created_at, updated_at) VALUES (?,?,?,?,?,?,?,?,?)",
        params![was.filter(|_| free), new_uid(), parent, kind, name, pos, smart.map(|s| s.to_string()), now, now],
    )?;
    let id = c.last_insert_rowid();
    if let Some(was) = was.filter(|_| !free) {
        c.execute(
            "UPDATE export_targets SET settings = json_set(settings, '$.playlists',
               (SELECT json_group_array(CASE value WHEN ?1 THEN ?2 ELSE value END) FROM json_each(settings, '$.playlists')))
             WHERE json_valid(settings) AND EXISTS (SELECT 1 FROM json_each(settings, '$.playlists') WHERE value = ?1)",
            params![was, id],
        )?;
    }
    Ok(id)
}

/// Update name / parent / position. `expect_version` (optimistic concurrency): fails if someone else changed it.
pub fn update_playlist(
    c: &Connection,
    id: i64,
    name: Option<&str>,
    parent: Option<Option<i64>>,
    position: Option<f64>,
    expect_version: Option<i64>,
) -> Result<i64> {
    let v: i64 = c.query_row("SELECT version FROM playlists WHERE id = ?", [id], |r| {
        r.get(0)
    })?;
    if let Some(e) = expect_version {
        if e != v {
            return Err(Error::Msg(format!(
                "playlist {id} changed elsewhere (version {v}, expected {e})"
            )));
        }
    }
    if let Some(n) = name {
        c.execute("UPDATE playlists SET name = ? WHERE id = ?", params![n, id])?;
    }
    if let Some(p) = parent {
        if p == Some(id) {
            return Err("a folder can't contain itself".into());
        }
        c.execute(
            "UPDATE playlists SET parent_id = ? WHERE id = ?",
            params![p, id],
        )?;
    }
    if let Some(p) = position {
        c.execute(
            "UPDATE playlists SET position = ? WHERE id = ?",
            params![p, id],
        )?;
    }
    c.execute(
        "UPDATE playlists SET version = version + 1, updated_at = ? WHERE id = ?",
        params![now_ms(), id],
    )?;
    Ok(v + 1)
}

/// [library] Replace a smart playlist's rules (validated first).
pub fn set_smart_rules(c: &Connection, id: i64, rules: &Value) -> Result<()> {
    let kind: String = c.query_row("SELECT kind FROM playlists WHERE id = ?", [id], |r| r.get(0))?;
    if kind != "smart" {
        return Err(Error::Msg("400: not a smart playlist".into()));
    }
    crate::smart::validate(c, rules)?;
    c.execute(
        "UPDATE playlists SET smart = ?, version = version + 1, updated_at = ? WHERE id = ?",
        params![rules.to_string(), now_ms(), id],
    )?;
    Ok(())
}

pub fn delete_playlist(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM playlists WHERE id = ?", [id])?;
    Ok(())
}

pub fn playlist_track_ids(c: &Connection, id: i64) -> Result<Vec<i64>> {
    // [library] A smart playlist's tracks are what its rules match now (exports take this as a snapshot).
    let (kind, rules): (String, Option<String>) =
        c.query_row("SELECT kind, smart FROM playlists WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default();
    if kind == "smart" {
        let rules: Value = rules.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        return crate::smart::evaluate(c, &rules, &crate::smart::Ctx::default());
    }
    let mut st = c.prepare_cached(
        "SELECT track_id FROM playlist_items WHERE playlist_id = ? ORDER BY position",
    )?;
    let v = st
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(v)
}

/// Replace a playlist's contents (reorder, remove, add: the app sends the new order).
pub fn set_playlist_tracks(c: &Connection, id: i64, tracks: &[i64]) -> Result<()> {
    let now = now_ms();
    let kind: String = c.query_row("SELECT kind FROM playlists WHERE id = ?", [id], |r| {
        r.get(0)
    })?;
    if kind != "playlist" {
        return Err(Error::Msg(format!("{kind}s don't hold tracks")));
    }
    let added: std::collections::HashMap<i64, Option<i64>> = {
        let mut st = c.prepare_cached(
            "SELECT track_id, added_at FROM playlist_items WHERE playlist_id = ?",
        )?;
        let rows = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().collect()
    };
    c.execute("DELETE FROM playlist_items WHERE playlist_id = ?", [id])?;
    let mut st = c.prepare_cached(
        "INSERT INTO playlist_items (playlist_id, position, track_id, added_at) VALUES (?,?,?,?)",
    )?;
    for (i, t) in tracks.iter().enumerate() {
        st.execute(params![
            id,
            i as i64,
            t,
            added.get(t).copied().flatten().unwrap_or(now)
        ])?;
    }
    c.execute(
        "UPDATE playlists SET version = version + 1, updated_at = ? WHERE id = ?",
        params![now, id],
    )?;
    Ok(())
}

pub fn add_to_playlist(c: &Connection, id: i64, tracks: &[i64]) -> Result<()> {
    let mut all = playlist_track_ids(c, id)?;
    all.extend_from_slice(tracks);
    set_playlist_tracks(c, id, &all)
}

// =========================================================================================== watch folders

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchFolder {
    pub id: i64,
    pub path: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub last_scan_at: Option<i64>,
    pub last_scan_stats: Option<Value>,
    pub status: String,
    pub error: Option<String>,
    pub tracks: i64,
}

pub fn watch_folders(c: &Connection) -> Result<Vec<WatchFolder>> {
    let mut st = c.prepare_cached(
        "SELECT w.id, w.path, w.name, w.enabled, w.last_scan_at, w.last_scan_stats, w.status, w.error,
                (SELECT COUNT(*) FROM files f WHERE f.folder_id = w.id AND f.status = 'ok' AND f.track_id IS NOT NULL)
         FROM watch_folders w ORDER BY w.path",
    )?;
    let v = st
        .query_map([], |r| {
            Ok(WatchFolder {
                id: r.get(0)?,
                path: r.get(1)?,
                name: r.get(2)?,
                enabled: r.get(3)?,
                last_scan_at: r.get(4)?,
                last_scan_stats: r
                    .get::<_, Option<String>>(5)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                status: r.get(6)?,
                error: r.get(7)?,
                tracks: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

pub fn add_watch_folder(c: &Connection, path: &str) -> Result<i64> {
    let p = path.trim_end_matches('/');
    if p.is_empty() || !p.starts_with('/') {
        return Err(Error::Msg(format!("not an absolute path: {path}")));
    }
    c.execute(
        "INSERT OR IGNORE INTO watch_folders (path, added_at) VALUES (?, ?)",
        params![p, now_ms()],
    )?;
    Ok(
        c.query_row("SELECT id FROM watch_folders WHERE path = ?", [p], |r| {
            r.get(0)
        })?,
    )
}

/// Stop watching a folder. Its tracks stay (with their playlists, cues, analysis); their files become unowned.
pub fn remove_watch_folder(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM watch_folders WHERE id = ?", [id])?;
    Ok(())
}

// =========================================================================================== lighting: shows

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowInfo {
    pub id: i64,
    pub uid: String,
    pub track_id: i64,
    pub version: i64,
    pub parent_id: Option<i64>,
    pub source: String,
    pub name: Option<String>,
    pub style: Option<String>,
    pub params: Option<Value>,
    pub generator: Option<String>,
    pub generator_version: Option<String>,
    pub seed: Option<i64>,
    pub is_active: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewShow {
    pub source: String,
    pub name: Option<String>,
    pub style: Option<String>,
    pub params: Option<Value>,
    pub generator: Option<String>,
    pub generator_version: Option<String>,
    pub seed: Option<i64>,
    pub parent_id: Option<i64>,
    pub venue_id: Option<i64>,
    pub schema_version: Option<i64>,
    /// The Show JSON (perform/LIGHTING.md).
    pub data: Value,
    /// Make it the track's active show (default true).
    pub activate: Option<bool>,
}

/// Add a new version of a track's show. Returns its id.
pub fn put_show(c: &Connection, track: i64, s: &NewShow) -> Result<i64> {
    let src = if s.source.is_empty() {
        "generated"
    } else {
        s.source.as_str()
    };
    let now = now_ms();
    let version: i64 = c.query_row(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM shows WHERE track_id = ?",
        [track],
        |r| r.get(0),
    )?;
    let grid: Option<i64> = c
        .query_row(
            "SELECT id FROM beatgrids WHERE track_id = ? AND is_active = 1",
            [track],
            |r| r.get(0),
        )
        .optional()?;
    c.execute(
        "INSERT INTO shows (uid, track_id, venue_id, version, parent_id, source, name, style, params, generator, generator_version, seed,
                            schema_version, grid_id, data, is_active, created_at, updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0,?,?)",
        params![
            new_uid(), track, s.venue_id, version, s.parent_id, src, s.name, s.style, s.params.as_ref().map(|p| p.to_string()),
            s.generator, s.generator_version, s.seed, s.schema_version.unwrap_or(1), grid, s.data.to_string(), now, now
        ],
    )?;
    let id = c.last_insert_rowid();
    if s.activate.unwrap_or(true) {
        activate_show(c, id)?;
    }
    Ok(id)
}

pub fn activate_show(c: &Connection, id: i64) -> Result<()> {
    let track: i64 = c.query_row("SELECT track_id FROM shows WHERE id = ?", [id], |r| {
        r.get(0)
    })?;
    c.execute(
        "UPDATE shows SET is_active = 0 WHERE track_id = ? AND is_active = 1",
        [track],
    )?;
    c.execute("UPDATE shows SET is_active = 1 WHERE id = ?", [id])?;
    Ok(())
}

pub fn shows(c: &Connection, track: i64) -> Result<Vec<ShowInfo>> {
    let mut st = c.prepare_cached(
        "SELECT id, uid, track_id, version, parent_id, source, name, style, params, generator, generator_version, seed, is_active, created_at
         FROM shows WHERE track_id = ? ORDER BY version DESC",
    )?;
    let v = st
        .query_map([track], |r| {
            Ok(ShowInfo {
                id: r.get(0)?,
                uid: r.get(1)?,
                track_id: r.get(2)?,
                version: r.get(3)?,
                parent_id: r.get(4)?,
                source: r.get(5)?,
                name: r.get(6)?,
                style: r.get(7)?,
                params: r
                    .get::<_, Option<String>>(8)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                generator: r.get(9)?,
                generator_version: r.get(10)?,
                seed: r.get(11)?,
                is_active: r.get(12)?,
                created_at: r.get(13)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// The show JSON: a given version (`id`), else the track's active one.
pub fn show_data(c: &Connection, track: i64, id: Option<i64>) -> Result<Option<Value>> {
    let s: Option<String> = match id {
        Some(id) => c
            .query_row(
                "SELECT data FROM shows WHERE id = ? AND track_id = ?",
                params![id, track],
                |r| r.get(0),
            )
            .optional()?,
        None => c
            .query_row(
                "SELECT data FROM shows WHERE track_id = ? AND is_active = 1",
                [track],
                |r| r.get(0),
            )
            .optional()?,
    };
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
}

// =========================================================================================== lighting: venues

/// A venue as one document (what the lighting crate and the venue editor exchange). Stored normalised.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VenueDoc {
    pub id: Option<i64>,
    pub uid: Option<String>,
    pub name: String,
    pub source: Option<String>,
    pub is_default: bool,
    pub stage: Option<Value>,
    pub fixtures: Vec<FixtureDoc>,
    /// group name -> fixture names in order
    pub groups: Vec<GroupDoc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FixtureDoc {
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub mode: String,
    pub kind: String,
    pub channels: Value,
    pub physical: Option<Value>,
    pub universe: i64,
    pub address: i64,
    pub position: [Option<f64>; 3],
    pub rotation: [Option<f64>; 3],
    pub invert_pan: bool,
    pub invert_tilt: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GroupDoc {
    pub name: String,
    pub fixtures: Vec<String>,
}

/// Insert or replace a venue (matched by id, else uid, else name). Returns its id.
pub fn put_venue(c: &Connection, v: &VenueDoc) -> Result<i64> {
    let now = now_ms();
    let existing: Option<i64> = match (v.id, &v.uid) {
        (Some(id), _) => Some(id),
        (None, Some(uid)) => c
            .query_row("SELECT id FROM venues WHERE uid = ?", [uid], |r| r.get(0))
            .optional()?,
        _ => c
            .query_row("SELECT id FROM venues WHERE name = ?", [&v.name], |r| {
                r.get(0)
            })
            .optional()?,
    };
    if v.is_default {
        c.execute("UPDATE venues SET is_default = 0 WHERE is_default = 1", [])?;
    }
    let id = match existing {
        Some(id) => {
            c.execute(
                "UPDATE venues SET name = ?, source = COALESCE(?, source), is_default = ?, stage = ?, updated_at = ? WHERE id = ?",
                params![v.name, v.source, v.is_default, v.stage.as_ref().map(|s| s.to_string()), now, id],
            )?;
            c.execute("DELETE FROM fixtures WHERE venue_id = ?", [id])?;
            c.execute("DELETE FROM fixture_groups WHERE venue_id = ?", [id])?;
            id
        }
        None => {
            c.execute(
                "INSERT INTO venues (uid, name, source, is_default, stage, created_at, updated_at) VALUES (?,?,COALESCE(?, 'user'),?,?,?,?)",
                params![v.uid.clone().unwrap_or_else(new_uid), v.name, v.source, v.is_default, v.stage.as_ref().map(|s| s.to_string()), now, now],
            )?;
            c.last_insert_rowid()
        }
    };
    let mut fixture_ids = std::collections::HashMap::new();
    for (i, f) in v.fixtures.iter().enumerate() {
        let kind = if f.kind.is_empty() {
            "other"
        } else {
            f.kind.as_str()
        };
        c.execute(
            "INSERT INTO fixture_profiles (uid, manufacturer, model, mode, kind, channels, physical, source) VALUES (?,?,?,?,?,?,?,?)
             ON CONFLICT (manufacturer, model, mode) DO UPDATE SET kind = excluded.kind, channels = excluded.channels,
               physical = COALESCE(excluded.physical, physical)",
            params![new_uid(), f.manufacturer, f.model, f.mode, kind, f.channels.to_string(), f.physical.as_ref().map(|p| p.to_string()),
                    v.source.as_deref().filter(|s| *s == "soundswitch").unwrap_or("user")],
        )?;
        let profile: i64 = c.query_row(
            "SELECT id FROM fixture_profiles WHERE manufacturer = ? AND model = ? AND mode = ?",
            params![f.manufacturer, f.model, f.mode],
            |r| r.get(0),
        )?;
        c.execute(
            "INSERT INTO fixtures (venue_id, profile_id, name, universe, address, position, pos_x, pos_y, pos_z, rot_x, rot_y, rot_z, invert_pan, invert_tilt)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, profile, f.name, f.universe, f.address, i as i64, f.position[0], f.position[1], f.position[2],
                    f.rotation[0], f.rotation[1], f.rotation[2], f.invert_pan, f.invert_tilt],
        )?;
        fixture_ids.insert(f.name.clone(), c.last_insert_rowid());
    }
    for (gi, g) in v.groups.iter().enumerate() {
        c.execute(
            "INSERT INTO fixture_groups (venue_id, name, position) VALUES (?,?,?)",
            params![id, g.name, gi as i64],
        )?;
        let gid = c.last_insert_rowid();
        for (fi, name) in g.fixtures.iter().enumerate() {
            let fid = fixture_ids
                .get(name)
                .ok_or_else(|| Error::Msg(format!("group {}: no fixture {name}", g.name)))?;
            c.execute(
                "INSERT INTO fixture_group_members VALUES (?,?,?)",
                params![gid, fid, fi as i64],
            )?;
        }
    }
    Ok(id)
}

pub fn venue(c: &Connection, id: Option<i64>) -> Result<Option<VenueDoc>> {
    let row = match id {
        Some(id) => c.query_row("SELECT id, uid, name, source, is_default, stage FROM venues WHERE id = ?", [id], venue_head).optional()?,
        None => c
            .query_row("SELECT id, uid, name, source, is_default, stage FROM venues ORDER BY is_default DESC, id LIMIT 1", [], venue_head)
            .optional()?,
    };
    let Some(mut v) = row else { return Ok(None) };
    let vid = v.id.unwrap();
    let mut st = c.prepare_cached(
        "SELECT f.name, p.manufacturer, p.model, p.mode, p.kind, p.channels, p.physical, f.universe, f.address,
                f.pos_x, f.pos_y, f.pos_z, f.rot_x, f.rot_y, f.rot_z, f.invert_pan, f.invert_tilt
         FROM fixtures f JOIN fixture_profiles p ON p.id = f.profile_id WHERE f.venue_id = ? ORDER BY f.position, f.id",
    )?;
    v.fixtures = st
        .query_map([vid], |r| {
            Ok(FixtureDoc {
                name: r.get(0)?,
                manufacturer: r.get(1)?,
                model: r.get(2)?,
                mode: r.get(3)?,
                kind: r.get(4)?,
                channels: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or(Value::Null),
                physical: r
                    .get::<_, Option<String>>(6)?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                universe: r.get(7)?,
                address: r.get(8)?,
                position: [r.get(9)?, r.get(10)?, r.get(11)?],
                rotation: [r.get(12)?, r.get(13)?, r.get(14)?],
                invert_pan: r.get(15)?,
                invert_tilt: r.get(16)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut st = c.prepare_cached(
        "SELECT g.name, f.name FROM fixture_groups g JOIN fixture_group_members m ON m.group_id = g.id JOIN fixtures f ON f.id = m.fixture_id
         WHERE g.venue_id = ? ORDER BY g.position, m.position",
    )?;
    let pairs = st
        .query_map([vid], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (g, f) in pairs {
        match v.groups.last_mut() {
            Some(last) if last.name == g => last.fixtures.push(f),
            _ => v.groups.push(GroupDoc {
                name: g,
                fixtures: vec![f],
            }),
        }
    }
    Ok(Some(v))
}

fn venue_head(r: &Row) -> rusqlite::Result<VenueDoc> {
    Ok(VenueDoc {
        id: Some(r.get(0)?),
        uid: Some(r.get(1)?),
        name: r.get(2)?,
        source: r.get(3)?,
        is_default: r.get(4)?,
        stage: r
            .get::<_, Option<String>>(5)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        ..Default::default()
    })
}

// =========================================================================================== status

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Counts {
    pub tracks: i64,
    pub missing: i64,
    pub hidden: i64,
    pub playlists: i64,
    pub likes: i64,
    pub shows: i64,
    pub analysis: Value,
}

pub fn counts(c: &Connection) -> Result<Counts> {
    let one = |sql: &str| -> Result<i64> { Ok(c.query_row(sql, [], |r| r.get(0))?) };
    let mut st = c.prepare_cached(
        "SELECT kind, status, COUNT(*) FROM analysis_state GROUP BY kind, status",
    )?;
    let mut analysis = serde_json::Map::new();
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (k, s, n) = row?;
        analysis
            .entry(k)
            .or_insert_with(|| Value::Object(Default::default()))
            .as_object_mut()
            .unwrap()
            .insert(s, n.into());
    }
    Ok(Counts {
        tracks: one("SELECT COUNT(*) FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0")?,
        missing: one("SELECT COUNT(*) FROM tracks t LEFT JOIN files f ON f.id = t.file_id WHERE f.status IS NOT 'ok'")?,
        hidden: one("SELECT COUNT(*) FROM tracks WHERE hidden = 1")?,
        playlists: one("SELECT COUNT(*) FROM playlists WHERE kind <> 'folder'")?,
        likes: one("SELECT COUNT(*) FROM likes")?,
        shows: one("SELECT COUNT(*) FROM shows WHERE is_active = 1")?,
        analysis: Value::Object(analysis),
    })
}

/// Changes after `cursor` (for the phone): the latest op per entity, plus the new cursor.
pub fn changes_since(
    c: &Connection,
    cursor: i64,
    limit: i64,
) -> Result<(Vec<(String, i64, String)>, i64)> {
    let mut st = c.prepare_cached(
        "SELECT entity, entity_id, op, MAX(seq) FROM changes WHERE seq > ? GROUP BY entity, entity_id ORDER BY MAX(seq) LIMIT ?",
    )?;
    let rows = st
        .query_map(params![cursor, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)?))
        })?
        .collect::<rusqlite::Result<Vec<(String, i64, String, i64)>>>()?;
    let next = rows.iter().map(|r| r.3).max().unwrap_or(cursor);
    Ok((
        rows.into_iter().map(|(a, b, c, _)| (a, b, c)).collect(),
        next,
    ))
}

// =========================================================================================== compact row encoding

/// Track rows in a compact binary form for the app (decoding 10k rows of JSON in Swift costs ~100 ms; this
/// costs a few). Little-endian. Layout:
///
/// ```text
/// "SCT1"  u32 row_count
/// per row: i64 id, i64 added_at, i64 duration_ms (-1 = none), i64 artwork_id (-1 = none),
///          f64 bpm (NaN = none), f64 lufs (NaN = none), i32 year (0 = none), u8 flags (1 missing, 2 liked, 4 has_show),
///          then 8 strings: uid, title, artist, album, genre, label, key, path — each u32 byte length
///          (0xFFFF_FFFF = none) + UTF-8 bytes
/// ```
pub fn encode_rows(rows: &[TrackRow]) -> Vec<u8> {
    let mut b = Vec::with_capacity(8 + rows.len() * 260);
    b.extend_from_slice(b"SCT1");
    b.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    let s = |b: &mut Vec<u8>, v: Option<&str>| match v {
        Some(v) => {
            b.extend_from_slice(&(v.len() as u32).to_le_bytes());
            b.extend_from_slice(v.as_bytes());
        }
        None => b.extend_from_slice(&u32::MAX.to_le_bytes()),
    };
    for r in rows {
        b.extend_from_slice(&r.id.to_le_bytes());
        b.extend_from_slice(&r.added_at.to_le_bytes());
        b.extend_from_slice(&r.duration_ms.unwrap_or(-1).to_le_bytes());
        b.extend_from_slice(&r.artwork_id.unwrap_or(-1).to_le_bytes());
        b.extend_from_slice(&r.bpm.unwrap_or(f64::NAN).to_le_bytes());
        b.extend_from_slice(&r.lufs.unwrap_or(f64::NAN).to_le_bytes());
        b.extend_from_slice(&(r.year.unwrap_or(0) as i32).to_le_bytes());
        b.push(r.missing as u8 | (r.liked as u8) << 1 | (r.has_show as u8) << 2);
        s(&mut b, Some(&r.uid));
        s(&mut b, r.title.as_deref());
        s(&mut b, r.artist.as_deref());
        s(&mut b, r.album.as_deref());
        s(&mut b, r.genre.as_deref());
        s(&mut b, r.label.as_deref());
        s(&mut b, r.key.as_deref());
        s(&mut b, r.path.as_deref());
    }
    b
}
