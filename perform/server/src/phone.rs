//! The phone's view of the library: the Python service's JSON shapes, from the core (`summit_core::compat`), with
//! playlist / folder ids the phone already knows.
//!
//! Phone ids: the phone keeps playlist and folder ids (also in edits queued offline), so they must not change when
//! the Mac switches from the Python service to this server. A playlist or folder imported from the Python app
//! keeps its old id (`origin.legacy_playlist` / `legacy_folder`, or the helper bridge's map); anything newer is
//! `PHONE_BASE + core id`, which can never land on an old id.

use std::collections::HashMap;

use rusqlite::Connection;
use serde_json::{json, Value};
use summit_core::compat;

use crate::ApiError;

pub const PHONE_BASE: i64 = 1_000_000;

#[derive(Default, Debug)]
pub struct Ids {
    pl_out: HashMap<i64, i64>,
    pl_in: HashMap<i64, i64>,
    fo_out: HashMap<i64, i64>,
    fo_in: HashMap<i64, i64>,
}

impl Ids {
    pub fn load(c: &Connection) -> summit_core::Result<Ids> {
        let bridge: Value = c
            .query_row("SELECT value FROM settings WHERE key = 'helper_bridge'", [], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null);
        let mut ids = Ids::default();
        let mut st = c.prepare_cached(
            "SELECT id, kind = 'folder', COALESCE(json_extract(origin, '$.legacy_playlist'), json_extract(origin, '$.legacy_folder'))
             FROM playlists ORDER BY id",
        )?;
        let rows: Vec<(i64, bool, Option<i64>)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, folder, legacy) in rows {
            let key = if folder { "folders" } else { "playlists" };
            let legacy = legacy.or_else(|| bridge[key][id.to_string()]["h"].as_i64()).filter(|l| *l > 0 && *l < PHONE_BASE);
            let (out, inn) = if folder { (&mut ids.fo_out, &mut ids.fo_in) } else { (&mut ids.pl_out, &mut ids.pl_in) };
            let phone = match legacy {
                Some(l) if !inn.contains_key(&l) => l,
                _ => PHONE_BASE + id,
            };
            out.insert(id, phone);
            inn.insert(phone, id);
        }
        Ok(ids)
    }

    pub fn playlist_out(&self, core: i64) -> i64 {
        self.pl_out.get(&core).copied().unwrap_or(PHONE_BASE + core)
    }
    pub fn folder_out(&self, core: i64) -> i64 {
        self.fo_out.get(&core).copied().unwrap_or(PHONE_BASE + core)
    }
    pub fn playlist_in(&self, phone: i64) -> Option<i64> {
        self.pl_in.get(&phone).copied()
    }
    /// A folder id from the phone: 0 / null = top level (kept as 0); unknown → 404.
    pub fn folder_in(&self, v: Option<&Value>) -> Result<Value, ApiError> {
        match v.and_then(Value::as_i64) {
            None | Some(0) => Ok(json!(0)),
            Some(p) => self.fo_in.get(&p).map(|c| json!(c)).ok_or_else(|| ApiError::new(404, "no such folder")),
        }
    }
}

/// A compat playlist → the phone's shape.
pub fn playlist(ids: &Ids, p: &Value) -> Value {
    let folder = p["folder"].as_i64().map(|f| json!(ids.folder_out(f))).unwrap_or(Value::Null);
    json!({
        "id": ids.playlist_out(p["id"].as_i64().unwrap_or(0)), "name": p["name"], "kind": p["kind"], "data": p["data"],
        "ids": p["ids"], "version": p["version"], "updated": p["updated"], "folder": folder,
    })
}

pub fn folder(ids: &Ids, f: &Value) -> Value {
    let parent = f["parent"].as_i64().map(|p| json!(ids.folder_out(p))).unwrap_or(Value::Null);
    json!({"id": ids.folder_out(f["id"].as_i64().unwrap_or(0)), "name": f["name"], "parent": parent})
}

pub fn playlists(c: &Connection, ids: &Ids) -> summit_core::Result<Vec<Value>> {
    Ok(compat::playlists(c)?.iter().map(|p| playlist(ids, p)).collect())
}

/// Folders by name, like the Python service (`ORDER BY name COLLATE NOCASE`).
pub fn folders(c: &Connection, ids: &Ids) -> summit_core::Result<Vec<Value>> {
    Ok(compat::folders(c)?.iter().map(|f| folder(ids, f)).collect())
}

/// `/api/library`: tracks (BPM as a whole number, as the phone's model expects), the map, playlists, folders, likes.
pub fn library(c: &Connection, ids: &Ids) -> summit_core::Result<Value> {
    let mut v = compat::library(c, json!([]), Value::Null)?;
    // Whole numbers rounded the way Python's round() does (half to even), from the exact values.
    let exact: HashMap<String, (i64, Option<i64>)> = c
        .prepare_cached("SELECT uid, added_at, duration_ms FROM tracks")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some(ts) = v["tracks"].as_array_mut() {
        for t in ts {
            if let Some(b) = t["bpm"].as_f64() {
                t["bpm"] = json!(b.round_ties_even() as i64);
            }
            if let Some((added, dur)) = t["id"].as_str().and_then(|u| exact.get(u)) {
                t["added"] = json!((*added as f64 / 1000.0).round_ties_even() as i64);
                if let Some(d) = dur {
                    t["dur"] = json!((*d as f64 / 1000.0).round_ties_even() as i64);
                }
            }
        }
    }
    v["playlists"] = json!(playlists(c, ids)?);
    v["folders"] = json!(folders(c, ids)?);
    Ok(v)
}

/// Library order: (core track id, uid) of the tracks `/api/library` lists, in its order. Indices (`i`) in search,
/// neighbors and suggest index this list.
pub fn order(c: &Connection) -> summit_core::Result<Vec<(i64, String)>> {
    Ok(c.prepare_cached(
        "SELECT t.id, t.uid FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 AND f.status = 'ok' ORDER BY t.id",
    )?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect::<rusqlite::Result<_>>()?)
}

/// What a track needs for files: its file and audio facts.
#[derive(Debug, Clone)]
pub struct TrackFile {
    pub id: i64,
    pub uid: String,
    pub path: String,
    pub format: String,
    pub size: u64,
    pub duration_s: f64,
    pub mtime_s: f64,
    pub artwork_id: Option<i64>,
    pub added_s: f64,
    pub artist: String,
    pub title: String,
    pub present: bool,
}

const FILE_COLS: &str = "t.id, t.uid, f.path, COALESCE(f.format, ''), f.size, COALESCE(t.duration_ms, f.duration_ms, 0), f.mtime_ns,
     t.artwork_id, t.added_at, COALESCE(t.artist, ''), COALESCE(t.title, ''), f.status = 'ok'";

fn row(r: &rusqlite::Row) -> rusqlite::Result<TrackFile> {
    let path: String = r.get(2)?;
    let mut format: String = r.get(3)?;
    if format.is_empty() {
        format = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    }
    Ok(TrackFile {
        id: r.get(0)?,
        uid: r.get(1)?,
        path,
        format,
        size: r.get::<_, i64>(4)?.max(0) as u64,
        duration_s: r.get::<_, i64>(5)? as f64 / 1000.0,
        mtime_s: r.get::<_, i64>(6)? as f64 / 1e9,
        artwork_id: r.get(7)?,
        added_s: r.get::<_, i64>(8)? as f64 / 1000.0,
        artist: r.get(9)?,
        title: r.get(10)?,
        present: r.get(11)?,
    })
}

pub fn track_file(c: &Connection, uid: &str) -> summit_core::Result<Option<TrackFile>> {
    use rusqlite::OptionalExtension;
    Ok(c.prepare_cached(&format!("SELECT {FILE_COLS} FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.uid = ?"))?
        .query_row([uid], row)
        .optional()?)
}

/// Tracks of the library whose file can't be read right now (deleted, or its drive isn't connected).
pub fn missing_files(c: &Connection) -> summit_core::Result<Vec<TrackFile>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {FILE_COLS} FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 AND f.status IN ('missing', 'unreadable') ORDER BY t.id"
    ))?
    .query_map([], row)?
    .collect::<rusqlite::Result<_>>()?)
}

/// Every listed (present, visible) track, library order.
pub fn track_files(c: &Connection) -> summit_core::Result<Vec<TrackFile>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {FILE_COLS} FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 AND f.status = 'ok' ORDER BY t.id"
    ))?
    .query_map([], row)?
    .collect::<rusqlite::Result<_>>()?)
}
