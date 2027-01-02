//! The Python service's JSON shapes, served from the core (`app.*` methods).
//!
//! The Mac app's stores (SummitKit) were written against the Python service's HTTP API (`/api/library`,
//! `/api/playlists`, `/api/folders`, `/api/likes`, `/api/perform/*` …). When the app runs on the core, its
//! `CoreBackend` answers those paths in-process with these methods, so the stores and screens keep their models
//! and only the data source changes. Tracks are addressed by `uid` (the legacy track id for imported tracks),
//! playlists and folders by the core's integer ids (folders are `playlists` rows with kind `folder`).

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::db::{new_uid, now_ms};
use crate::{Error, Result};

/// Spaces in the order the Python app lists them (config.SPACES), then any others.
const SPACE_ORDER: &[&str] = &["clap", "effnet", "combined"];
pub const DEFAULT_SPACE: &str = "combined";

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Album order from the file name, as Music.app names files (server.py `track_no`):
/// "01 Title" → 1, "2-03 Title" (disc 2) → 203.
pub fn track_no_from_path(path: &str) -> Option<i64> {
    let name = path.rsplit('/').next().unwrap_or(path).as_bytes();
    let digits = |s: &[u8], at: usize, max: usize| -> usize {
        let mut n = 0;
        while at + n < s.len() && n < max && s[at + n].is_ascii_digit() {
            n += 1;
        }
        n
    };
    let num = |s: &[u8]| -> i64 { std::str::from_utf8(s).ok().and_then(|x| x.parse().ok()).unwrap_or(0) };
    let sep = |b: Option<&u8>| matches!(b, Some(b' ' | b'.' | b'_' | b'-'));
    // With a disc: 1–2 digits, '-', 1–3 digits, separator.
    let d = digits(name, 0, 2);
    if d > 0 && name.get(d) == Some(&b'-') {
        let t = digits(name, d + 1, 3);
        if t > 0 && sep(name.get(d + 1 + t)) {
            return Some(num(&name[..d]) * 100 + num(&name[d + 1..d + 1 + t]));
        }
    }
    let t = digits(name, 0, 3);
    if t > 0 && sep(name.get(t)) {
        return Some(num(&name[..t]));
    }
    None
}

/// The tracks the app lists, in a stable order (core id = import order, then new tracks as they arrive):
/// visible (not hidden) tracks whose file is present.
fn library_rows(c: &Connection) -> Result<Vec<(i64, Value)>> {
    let mut st = c.prepare_cached(
        "SELECT t.id, t.uid, t.artist, t.title, t.album, t.duration_ms, COALESCE(f.format, ''), t.bpm, t.key, t.preview_ms,
                l.track_id IS NOT NULL, t.added_at, f.path
         FROM tracks t JOIN files f ON f.id = t.file_id LEFT JOIN likes l ON l.track_id = t.id
         WHERE t.hidden = 0 AND f.status = 'ok' ORDER BY t.id",
    )?;
    let rows = st
        .query_map([], |r| {
            let path: Option<String> = r.get(12)?;
            let mut ext: String = r.get(6)?;
            if ext.is_empty() {
                ext = path
                    .as_deref()
                    .and_then(|p| p.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()))
                    .unwrap_or_default();
            }
            let bpm: Option<f64> = r.get(7)?;
            Ok((
                r.get::<_, i64>(0)?,
                json!({
                    "id": r.get::<_, String>(1)?,
                    "artist": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "title": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    "album": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    "dur": r.get::<_, Option<i64>>(5)?.map(|d| (d as f64 / 1000.0).round() as i64).unwrap_or(0),
                    "ext": ext,
                    "bpm": bpm.filter(|b| *b > 0.0),
                    "key": r.get::<_, Option<String>>(8)?,
                    "audition": r.get::<_, Option<f64>>(9)?.map(|ms| ms / 1000.0).unwrap_or(0.0),
                    "liked": r.get::<_, bool>(10)?,
                    "added": r.get::<_, i64>(11)? / 1000,
                    "no": path.as_deref().and_then(track_no_from_path),
                }),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Link a playlist / folder created here to its copy in the helper's database (the phone bridge), so a later
/// re-import or a reader of `origin` can find it.
pub fn set_legacy(c: &Connection, id: i64, legacy: i64) -> Result<()> {
    let kind: String = c.query_row("SELECT kind FROM playlists WHERE id = ?", [id], |r| r.get(0))?;
    set_origin_field(c, id, if kind == "folder" { "legacy_folder" } else { "legacy_playlist" }, &json!(legacy))
}

/// Map spaces aligned with `order` (track ids). Tracks without a point (added since the last map layout) sit at the
/// centre of the map in no region (cluster/family -1) until the helper lays them out.
fn spaces(c: &Connection, order: &[i64]) -> Result<(Map<String, Value>, Map<String, Value>, Map<String, Value>, Vec<Value>)> {
    let mut names: Vec<(String, Option<String>)> = c
        .prepare("SELECT space, label FROM map_spaces")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    names.sort_by_key(|(s, _)| SPACE_ORDER.iter().position(|x| x == s).unwrap_or(99));
    let (mut spaces, mut clusters, mut families) = (Map::new(), Map::new(), Map::new());
    let mut list = vec![];
    for (space, label) in names {
        type P = (f64, f64, Option<f64>, Option<f64>, Option<f64>, Option<i64>, Option<i64>);
        let pts: HashMap<i64, P> = c
            .prepare_cached("SELECT track_id, x, y, x3, y3, z3, cluster, family FROM map_points WHERE space = ?")?
            .query_map([&space], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))))?
            .collect::<rusqlite::Result<_>>()?;
        let mapped: Vec<&P> = order.iter().filter_map(|t| pts.get(t)).collect();
        if mapped.is_empty() {
            continue;
        }
        let n = mapped.len() as f64;
        let cx = mapped.iter().map(|p| p.0).sum::<f64>() / n;
        let cy = mapped.iter().map(|p| p.1).sum::<f64>() / n;
        let has3 = mapped.iter().all(|p| p.2.is_some() && p.3.is_some() && p.4.is_some());
        let c3 = |f: fn(&P) -> Option<f64>| mapped.iter().filter_map(|p| f(p)).sum::<f64>() / n;
        let (cx3, cy3, cz3) = if has3 { (c3(|p| p.2), c3(|p| p.3), c3(|p| p.4)) } else { (0.0, 0.0, 0.0) };
        let (mut x, mut y, mut cl, mut fa) = (vec![], vec![], vec![], vec![]);
        let (mut x3, mut y3, mut z3) = (vec![], vec![], vec![]);
        for t in order {
            match pts.get(t) {
                Some(p) => {
                    x.push(r3(p.0));
                    y.push(r3(p.1));
                    cl.push(p.5.unwrap_or(-1));
                    fa.push(p.6.unwrap_or(-1));
                    if has3 {
                        x3.push(r3(p.2.unwrap()));
                        y3.push(r3(p.3.unwrap()));
                        z3.push(r3(p.4.unwrap()));
                    }
                }
                None => {
                    x.push(r3(cx));
                    y.push(r3(cy));
                    cl.push(-1);
                    fa.push(-1);
                    if has3 {
                        x3.push(r3(cx3));
                        y3.push(r3(cy3));
                        z3.push(r3(cz3));
                    }
                }
            }
        }
        let mut sp = json!({"x": x, "y": y, "c": cl, "f": fa});
        if has3 {
            sp["xyz"] = json!([x3, y3, z3]);
        }
        spaces.insert(space.clone(), sp);
        // Regions keep only the names the user gave them (as in the Python app).
        let regions = |level: &str| -> Result<Vec<Value>> {
            Ok(c.prepare_cached(
                "SELECT region, CASE WHEN label_source = 'user' THEN label END, parent FROM map_regions WHERE space = ? AND level = ? ORDER BY region",
            )?
            .query_map(params![space, level], |r| {
                let mut v = json!({"id": r.get::<_, i64>(0)?, "label": r.get::<_, Option<String>>(1)?});
                if level == "cluster" {
                    v["family"] = json!(r.get::<_, Option<i64>>(2)?);
                }
                Ok(v)
            })?
            .collect::<rusqlite::Result<_>>()?)
        };
        clusters.insert(space.clone(), json!(regions("cluster")?));
        families.insert(space.clone(), json!(regions("family")?));
        let label = label.unwrap_or_else(|| space.clone());
        list.push(json!({"key": space, "label": label}));
    }
    Ok((spaces, clusters, families, list))
}

fn origin(s: Option<String>) -> Value {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

/// `/api/playlists`: [{id, name, kind, data, ids, version, updated, folder}] (non-folders, tree order).
pub fn playlists(c: &Connection) -> Result<Vec<Value>> {
    let mut items: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut st = c.prepare_cached(
            "SELECT i.playlist_id, t.uid FROM playlist_items i JOIN tracks t ON t.id = i.track_id ORDER BY i.playlist_id, i.position",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            items.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
    }
    let mut out = vec![];
    let ctx = crate::smart::Ctx::default();
    for n in crate::library::playlists(c)? {
        if n.kind == "folder" {
            continue;
        }
        if n.kind == "smart" {
            // [library] Smart: the rules travel in data.rules, ids are what they match now (the phone gets them
            // as a plain list to play).
            let (updated,): (i64,) = c.query_row("SELECT updated_at FROM playlists WHERE id = ?", [n.id], |r| Ok((r.get(0)?,)))?;
            let rules = n.smart.clone().unwrap_or(Value::Null);
            let ids = crate::smart::evaluate_uids(c, &rules, &ctx).unwrap_or_default();
            out.push(json!({
                "id": n.id, "name": n.name, "kind": "smart", "data": {"rules": rules},
                "ids": ids, "version": n.version, "updated": updated as f64 / 1000.0,
                "folder": n.parent_id, "legacy": Value::Null,
            }));
            continue;
        }
        let (o, updated): (Option<String>, i64) =
            c.query_row("SELECT origin, updated_at FROM playlists WHERE id = ?", [n.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let o = origin(o);
        let kind = o.get("kind").and_then(Value::as_str).map(str::to_string).unwrap_or(n.kind.clone());
        out.push(json!({
            "id": n.id, "name": n.name, "kind": kind, "data": o.get("data").cloned().unwrap_or(Value::Null),
            "ids": items.remove(&n.id).unwrap_or_default(), "version": n.version, "updated": updated as f64 / 1000.0,
            "folder": n.parent_id, "legacy": o.get("legacy_playlist").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(out)
}

pub fn playlist(c: &Connection, id: i64) -> Result<Value> {
    playlists(c)?
        .into_iter()
        .find(|p| p["id"] == json!(id))
        .ok_or_else(|| Error::Msg("404: no such playlist".into()))
}

/// `/api/folders`: [{id, name, parent}], by name.
pub fn folders(c: &Connection) -> Result<Vec<Value>> {
    Ok(c.prepare_cached(
        "SELECT id, name, parent_id, json_extract(origin, '$.legacy_folder'), version FROM playlists WHERE kind = 'folder' ORDER BY name COLLATE NOCASE",
    )?
    .query_map([], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "parent": r.get::<_, Option<i64>>(2)?,
                  "legacy": r.get::<_, Option<i64>>(3)?, "version": r.get::<_, i64>(4)?}))
    })?
        .collect::<rusqlite::Result<_>>()?)
}

fn folder(c: &Connection, id: i64) -> Result<Value> {
    folders(c)?
        .into_iter()
        .find(|f| f["id"] == json!(id))
        .ok_or_else(|| Error::Msg("404: no such folder".into()))
}

/// A folder id from a client: 0 / null = the top level; anything else must be a folder.
fn folder_id(c: &Connection, v: Option<&Value>) -> Result<Option<i64>> {
    let id = v.and_then(Value::as_i64).unwrap_or(0);
    if id == 0 {
        return Ok(None);
    }
    let ok: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM playlists WHERE id = ? AND kind = 'folder')", [id], |r| r.get(0))?;
    if !ok {
        return Err(Error::Msg("404: no such folder".into()));
    }
    Ok(Some(id))
}

/// Liked track uids, newest first.
pub fn liked(c: &Connection) -> Result<Vec<String>> {
    Ok(c.prepare_cached(
        "SELECT t.uid FROM likes l JOIN tracks t ON t.id = l.track_id JOIN files f ON f.id = t.file_id
         WHERE t.hidden = 0 AND f.status = 'ok' ORDER BY l.created_at DESC",
    )?
    .query_map([], |r| r.get(0))?
    .collect::<rusqlite::Result<_>>()?)
}

/// `/api/library` without the rekordbox parts (`rbPlaylists`, `rekordbox`: the app adds the helper's).
pub fn library(c: &Connection, rb_playlists: Value, rekordbox: Value) -> Result<Value> {
    let rows = library_rows(c)?;
    let order: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let (spaces, clusters, families, list) = spaces(c, &order)?;
    Ok(json!({
        "tracks": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(),
        "spaces": spaces, "clusters": clusters, "families": families, "spaceList": list,
        "defaultSpace": DEFAULT_SPACE,
        "playlists": playlists(c)?, "folders": folders(c)?, "liked": liked(c)?,
        "rbPlaylists": if rb_playlists.is_array() { rb_playlists } else { json!([]) }, "rekordbox": rekordbox,
    }))
}

fn tid(c: &Connection, uid: &str) -> Result<i64> {
    crate::library::track_id_by_uid(c, uid)?.ok_or_else(|| Error::Msg(format!("404: no track {uid}")))
}

fn uids_to_ids(c: &Connection, uids: &[String]) -> Result<Vec<i64>> {
    let mut out = Vec::with_capacity(uids.len());
    for u in uids {
        if let Some(id) = crate::library::track_id_by_uid(c, u)? {
            out.push(id);
        }
    }
    Ok(out)
}

fn str_list(p: &Value, k: &str) -> Option<Vec<String>> {
    p.get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
}

fn set_origin_field(c: &Connection, id: i64, key: &str, v: &Value) -> Result<()> {
    let o: Option<String> = c.query_row("SELECT origin FROM playlists WHERE id = ?", [id], |r| r.get(0))?;
    let mut o = origin(o);
    if !o.is_object() {
        o = json!({});
    }
    if v.is_null() {
        o.as_object_mut().unwrap().remove(key);
    } else {
        o[key] = v.clone();
    }
    c.execute("UPDATE playlists SET origin = ? WHERE id = ?", params![o.to_string(), id])?;
    Ok(())
}

/// `POST /api/playlists` {name, ids, kind, data, folder, was?} → {id, version}. `was`: the id it had before it was
/// deleted (Undo).
pub fn create_playlist(c: &Connection, p: &Value) -> Result<Value> {
    let name = p.get("name").and_then(Value::as_str).unwrap_or("New Playlist").trim().to_string();
    let parent = folder_id(c, p.get("folder"))?;
    let kind = p.get("kind").and_then(Value::as_str).unwrap_or("playlist");
    let was = p.get("was").and_then(Value::as_i64);
    if kind == "smart" {
        // [library] {kind: "smart", data: {rules}}
        let rules = p.get("data").and_then(|d| d.get("rules")).cloned().unwrap_or(json!({"v": 1, "root": {"op": "and", "rules": []}}));
        let id = crate::library::create_playlist_as(c, was, &name, "smart", parent, Some(&rules))?;
        c.execute("UPDATE playlists SET version = 1 WHERE id = ?", [id])?;
        return Ok(json!({"id": id, "version": 1}));
    }
    let id = crate::library::create_playlist_as(c, was, &name, "playlist", parent, None)?;
    if kind != "playlist" {
        set_origin_field(c, id, "kind", &json!(kind))?;
    }
    if let Some(d) = p.get("data").filter(|d| !d.is_null()) {
        set_origin_field(c, id, "data", d)?;
    }
    let ids = uids_to_ids(c, &str_list(p, "ids").unwrap_or_default())?;
    write_items(c, id, &ids)?;
    c.execute("UPDATE playlists SET version = 1 WHERE id = ?", [id])?;
    Ok(json!({"id": id, "version": 1}))
}

fn write_items(c: &Connection, id: i64, tracks: &[i64]) -> Result<()> {
    let now = now_ms();
    let added: HashMap<i64, Option<i64>> = c
        .prepare_cached("SELECT track_id, added_at FROM playlist_items WHERE playlist_id = ?")?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute("DELETE FROM playlist_items WHERE playlist_id = ?", [id])?;
    let mut st = c.prepare_cached("INSERT INTO playlist_items (playlist_id, position, track_id, added_at) VALUES (?,?,?,?)")?;
    for (i, t) in tracks.iter().enumerate() {
        st.execute(params![id, i as i64, t, added.get(t).copied().flatten().unwrap_or(now)])?;
    }
    Ok(())
}

/// `PUT /api/playlists/{id}` {name?, ids?, data?, folder?, base?} → the playlist, or {conflict: true, playlist}
/// when `base` isn't the current version (changed elsewhere; nothing written). One version bump per edit.
pub fn update_playlist(c: &Connection, id: i64, p: &Value) -> Result<Value> {
    let cur = playlist(c, id)?;
    if let Some(base) = p.get("base").and_then(Value::as_i64) {
        if Some(base) != cur["version"].as_i64() {
            return Ok(json!({"conflict": true, "playlist": cur}));
        }
    }
    if let Some(n) = p.get("name").and_then(Value::as_str) {
        c.execute("UPDATE playlists SET name = ? WHERE id = ?", params![n, id])?;
    }
    if p.get("folder").is_some_and(|f| !f.is_null()) {
        let parent = folder_id(c, p.get("folder"))?;
        let pos: f64 = c.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM playlists WHERE parent_id IS ?", [parent], |r| r.get(0))?;
        let same: bool = c.query_row("SELECT parent_id IS ? FROM playlists WHERE id = ?", params![parent, id], |r| r.get(0))?;
        if !same {
            c.execute("UPDATE playlists SET parent_id = ?, position = ? WHERE id = ?", params![parent, pos, id])?;
        }
    }
    if cur["kind"] == "smart" {
        // [library] Rules change; the tracks follow from them.
        if let Some(r) = p.get("data").and_then(|d| d.get("rules")) {
            crate::smart::validate(c, r)?;
            c.execute("UPDATE playlists SET smart = ? WHERE id = ?", params![r.to_string(), id])?;
        }
        if p.get("ids").is_some() && p.get("ids") != Some(&cur["ids"]) {
            return Err(Error::Msg("400: a smart playlist's tracks come from its rules".into()));
        }
    } else {
        if let Some(d) = p.get("data").filter(|d| !d.is_null()) {
            set_origin_field(c, id, "data", d)?;
        }
        if let Some(ids) = str_list(p, "ids") {
            let ids = uids_to_ids(c, &ids)?;
            write_items(c, id, &ids)?;
        }
    }
    c.execute("UPDATE playlists SET version = version + 1, updated_at = ? WHERE id = ?", params![now_ms(), id])?;
    playlist(c, id)
}

pub fn delete_playlist(c: &Connection, id: i64) -> Result<Value> {
    let kind: Option<String> = c.query_row("SELECT kind FROM playlists WHERE id = ?", [id], |r| r.get(0)).optional()?;
    match kind.as_deref() {
        None => Err(Error::Msg("404: no such playlist".into())),
        Some("folder") => Err(Error::Msg("that's a folder".into())),
        _ => {
            c.execute("DELETE FROM playlists WHERE id = ?", [id])?;
            Ok(json!({"ok": true}))
        }
    }
}

/// `POST /api/folders` {name, parent, was?} → {id, name, parent}.
pub fn create_folder(c: &Connection, p: &Value) -> Result<Value> {
    let name = p.get("name").and_then(Value::as_str).unwrap_or("New Folder").trim().to_string();
    let parent = folder_id(c, p.get("parent"))?;
    let id = crate::library::create_playlist_as(c, p.get("was").and_then(Value::as_i64), &name, "folder", parent, None)?;
    Ok(json!({"id": id, "name": name, "parent": parent}))
}

/// `PUT /api/folders/{id}` {name?, parent?}: rename and/or move (never into itself or its own subfolders).
pub fn update_folder(c: &Connection, id: i64, p: &Value) -> Result<Value> {
    folder(c, id)?;
    if let Some(n) = p.get("name").and_then(Value::as_str) {
        c.execute("UPDATE playlists SET name = ? WHERE id = ?", params![n.trim(), id])?;
    }
    if p.get("parent").is_some_and(|f| !f.is_null()) {
        let parent = folder_id(c, p.get("parent"))?;
        let mut up = parent;
        while let Some(u) = up {
            if u == id {
                return Err(Error::Msg("400: a folder can't go inside itself".into()));
            }
            up = c.query_row("SELECT parent_id FROM playlists WHERE id = ?", [u], |r| r.get(0))?;
        }
        let pos: f64 = c.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM playlists WHERE parent_id IS ?", [parent], |r| r.get(0))?;
        c.execute("UPDATE playlists SET parent_id = ?, position = ? WHERE id = ?", params![parent, pos, id])?;
    }
    c.execute("UPDATE playlists SET version = version + 1, updated_at = ? WHERE id = ?", params![now_ms(), id])?;
    folder(c, id)
}

/// `DELETE /api/folders/{id}`: removes only the folder; its playlists and subfolders move up to its parent.
pub fn delete_folder(c: &Connection, id: i64) -> Result<Value> {
    folder(c, id)?;
    let parent: Option<i64> = c.query_row("SELECT parent_id FROM playlists WHERE id = ?", [id], |r| r.get(0))?;
    c.execute(
        "UPDATE playlists SET parent_id = ?, version = version + 1, updated_at = ? WHERE parent_id = ?",
        params![parent, now_ms(), id],
    )?;
    c.execute("DELETE FROM playlists WHERE id = ?", [id])?;
    Ok(json!({"ok": true}))
}

/// `POST /api/likes` {id, liked, at?}. An unlike answers with `at`, when it had been liked; an undo sends it back, so
/// the song returns to its place in Liked.
pub fn like(c: &Connection, p: &Value) -> Result<Value> {
    let uid = p.get("id").and_then(Value::as_str).unwrap_or_default();
    let liked = p.get("liked").and_then(Value::as_bool).unwrap_or(true);
    let t = tid(c, uid)?;
    if liked {
        match p.get("at").and_then(Value::as_f64) {
            Some(at) => {
                c.execute("INSERT OR IGNORE INTO likes VALUES (?, ?)", params![t, (at as i64).clamp(0, now_ms())])?;
            }
            None => crate::library::set_like(c, t, true)?,
        }
        return Ok(json!({"id": uid, "liked": true}));
    }
    let at: Option<i64> = c.query_row("SELECT created_at FROM likes WHERE track_id = ?", [t], |r| r.get(0)).optional()?;
    crate::library::set_like(c, t, false)?;
    Ok(json!({"id": uid, "liked": false, "at": at}))
}

/// `POST /api/plays` {id, client, secs}.
pub fn play(c: &Connection, p: &Value) -> Result<Value> {
    let uid = p.get("id").and_then(Value::as_str).unwrap_or_default();
    let secs = p.get("secs").and_then(Value::as_f64).unwrap_or(0.0);
    let client = p.get("client").and_then(Value::as_str).unwrap_or("mac");
    crate::library::record_play(c, tid(c, uid)?, (secs * 10.0).round() / 10.0, client, "listen", None, None)?;
    Ok(json!({"ok": true}))
}

/// Median integrated loudness of the library (loudness.py `reference`).
fn loudness_reference(c: &Connection) -> Result<Option<f64>> {
    let mut v: Vec<f64> = c
        .prepare_cached("SELECT integrated_lufs FROM loudness WHERE integrated_lufs IS NOT NULL")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if v.is_empty() {
        return Ok(None);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    let m = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 };
    Ok(Some((m * 10.0).round() / 10.0))
}

/// `/api/track/info`: {track: {album, year, format, file}, loudness: {lufs, peak, lra, error, median, trim} | null}.
pub fn track_info(c: &Connection, uid: &str) -> Result<Value> {
    let id = tid(c, uid)?;
    let (album, year, format, path): (Option<String>, Option<i64>, Option<String>, Option<String>) = c.query_row(
        "SELECT t.album, t.year, f.format, f.path FROM tracks t LEFT JOIN files f ON f.id = t.file_id WHERE t.id = ?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let loud: Option<(f64, Option<f64>, Option<f64>)> = c
        .query_row("SELECT integrated_lufs, true_peak_db, lra FROM loudness WHERE track_id = ?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let loudness = match loud {
        None => Value::Null,
        Some((lufs, peak, lra)) => {
            let reference = loudness_reference(c)?;
            let mut d = json!({"lufs": lufs, "peak": peak, "lra": lra, "error": null, "median": reference});
            if let Some(r) = reference {
                d["trim"] = json!(((r - lufs) * 10.0).round() / 10.0);
            }
            d
        }
    };
    Ok(json!({"track": {"album": album.unwrap_or_default(), "year": year.filter(|y| *y > 0), "format": format, "file": path}, "loudness": loudness}))
}

/// Saved CUE point + hot cues A–H in seconds (the Perform screen's shape).
pub fn perform_cues(c: &Connection, uid: &str) -> Result<Value> {
    let id = tid(c, uid)?;
    let mut hot: Vec<Value> = vec![Value::Null; 8];
    let mut cue = Value::Null;
    let mut st = c.prepare_cached("SELECT kind, slot, start_ms FROM cues WHERE track_id = ? AND end_ms IS NULL AND kind IN ('load','hot')")?;
    let mut rows = st.query([id])?;
    while let Some(r) = rows.next()? {
        let kind: String = r.get(0)?;
        let s = json!(r.get::<_, f64>(2)? / 1000.0);
        if kind == "load" {
            cue = s;
        } else if let Some(slot) = r.get::<_, Option<i64>>(1)?.filter(|s| (0..8).contains(s)) {
            hot[slot as usize] = s;
        }
    }
    // Memory cues (kind 'memory', any source: auto ones show on the deck too), sorted.
    let memory: Vec<f64> = c
        .prepare_cached("SELECT start_ms FROM cues WHERE track_id = ? AND kind = 'memory' AND end_ms IS NULL ORDER BY start_ms")?
        .query_map([id], |r| r.get::<_, f64>(0))?
        .map(|r| r.map(|ms| ms / 1000.0))
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({"cue_point": cue, "hotcues": hot, "memory": memory}))
}

/// Replace the CUE point and the hot cues A–H (loops are kept). With `memory` (seconds), also replace the track's
/// memory cues (memory loops are kept): one within 20 ms of a stored one keeps its source, name and colour (an auto
/// cue stays auto until accepted or moved), new ones are `user`. Without `memory`, memory cues are untouched.
pub fn put_perform_cues(c: &Connection, uid: &str, p: &Value) -> Result<Value> {
    let id = tid(c, uid)?;
    let now = now_ms();
    // A cue the deck sends back unchanged keeps its source (an auto cue stays auto until accepted or moved).
    let prev: Vec<(String, Option<i64>, f64, String, Option<String>, Option<String>)> = c
        .prepare_cached("SELECT kind, slot, start_ms, source, name, color FROM cues WHERE track_id = ? AND end_ms IS NULL AND kind IN ('load','hot')")?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let kept = |kind: &str, slot: Option<i64>, ms: f64| -> (String, Option<String>, Option<String>) {
        prev.iter()
            .find(|q| q.0 == kind && q.1 == slot && (q.2 - ms).abs() < 1.0)
            .map(|q| (q.3.clone(), q.4.clone(), q.5.clone()))
            .unwrap_or_else(|| ("user".into(), None, None))
    };
    // The deck was loaded before a re-analysis replaced the auto cues: the old ones it sends back are not the user's,
    // and the new ones stay.
    let retired = crate::library::retired_cues(c, id)?;
    let gone = |kind: &str, slot: Option<i64>, ms: f64| {
        retired.iter().any(|q| q.0 == kind && q.1 == slot && (q.2 - ms).abs() < 1.0)
            && !prev.iter().any(|q| q.0 == kind && q.1 == slot && (q.2 - ms).abs() < 1.0)
    };
    let fresh = |kind: &str, slot: Option<i64>, ms: f64| -> Option<f64> {
        if gone(kind, slot, ms) { prev.iter().find(|q| q.0 == kind && q.1 == slot && q.3 == "analyzed").map(|q| q.2) } else { Some(ms) }
    };
    c.execute("DELETE FROM cues WHERE track_id = ? AND end_ms IS NULL AND kind IN ('load','hot')", [id])?;
    if let Some(s) = p.get("cue_point").and_then(Value::as_f64).filter(|s| *s >= 0.0).and_then(|s| fresh("load", None, s * 1000.0)).map(|ms| ms / 1000.0) {
        let (src, name, color) = kept("load", None, s * 1000.0);
        c.execute(
            "INSERT INTO cues (track_id, kind, slot, start_ms, name, color, source, created_at, updated_at) VALUES (?, 'load', NULL, ?, ?, ?, ?, ?, ?)",
            params![id, s * 1000.0, name, color, src, now, now],
        )?;
    }
    if let Some(h) = p.get("hotcues").and_then(Value::as_array) {
        for (slot, v) in h.iter().take(8).enumerate() {
            if let Some(s) = v.as_f64().filter(|s| *s >= 0.0).and_then(|s| fresh("hot", Some(slot as i64), s * 1000.0)).map(|ms| ms / 1000.0) {
                // A hot loop may hold this slot: the plain hot cue replaces it.
                c.execute("DELETE FROM cues WHERE track_id = ? AND kind = 'hot' AND slot = ?", params![id, slot as i64])?;
                let (src, name, color) = kept("hot", Some(slot as i64), s * 1000.0);
                c.execute(
                    "INSERT INTO cues (track_id, kind, slot, start_ms, name, color, source, created_at, updated_at) VALUES (?, 'hot', ?, ?, ?, ?, ?, ?, ?)",
                    params![id, slot as i64, s * 1000.0, name, color, src, now, now],
                )?;
            }
        }
    }
    if let Some(m) = p.get("memory").and_then(Value::as_array) {
        let mut want: Vec<f64> = m.iter().filter_map(Value::as_f64).filter(|s| s.is_finite() && *s >= 0.0).map(|s| s * 1000.0).collect();
        want.sort_by(f64::total_cmp);
        want.dedup_by(|a, b| (*a - *b).abs() < 20.0);
        let old: Vec<(f64, String, Option<String>, Option<String>)> = c
            .prepare_cached("SELECT start_ms, source, name, color FROM cues WHERE track_id = ? AND kind = 'memory' AND end_ms IS NULL")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let stale = |ms: f64| retired.iter().any(|q| q.0 == "memory" && (q.2 - ms).abs() < 1.0) && !old.iter().any(|q| (q.0 - ms).abs() < 20.0);
        if want.iter().any(|ms| stale(*ms)) {
            want.retain(|ms| !stale(*ms));
            for q in old.iter().filter(|q| q.1 == "analyzed") {
                if !want.iter().any(|ms| (q.0 - ms).abs() < 20.0) {
                    want.push(q.0);
                }
            }
            want.sort_by(f64::total_cmp);
        }
        c.execute("DELETE FROM cues WHERE track_id = ? AND kind = 'memory' AND end_ms IS NULL", [id])?;
        for ms in want {
            let (start, src, name, color) = old
                .iter()
                .find(|q| (q.0 - ms).abs() < 20.0)
                .map(|q| (q.0, q.1.clone(), q.2.clone(), q.3.clone()))
                .unwrap_or((ms, "user".into(), None, None));
            c.execute(
                "INSERT INTO cues (track_id, kind, slot, start_ms, name, color, source, created_at, updated_at) VALUES (?, 'memory', NULL, ?, ?, ?, ?, ?, ?)",
                params![id, start, name, color, src, now, now],
            )?;
        }
    }
    perform_cues(c, uid)
}

/// What loading a track onto a deck needs: file, exists, BPM (the active value, unrounded), key, cues.
pub fn perform_track(c: &Connection, uid: &str) -> Result<Value> {
    let mut v = perform_track_db_only(c, uid)?;
    let path = v["path"].as_str().unwrap_or_default();
    let exists = !path.is_empty() && std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false);
    v["exists"] = json!(exists);
    Ok(v)
}

/// Same as [`perform_track`] without touching the filesystem (so callers can drop the SQLite
/// reader connection before calling `std::fs::metadata`).
pub fn perform_track_db_only(c: &Connection, uid: &str) -> Result<Value> {
    let id = tid(c, uid)?;
    let (path, bpm, key): (Option<String>, Option<f64>, Option<String>) = c.query_row(
        "SELECT f.path, t.bpm, t.key FROM tracks t LEFT JOIN files f ON f.id = t.file_id WHERE t.id = ?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let path = path.unwrap_or_default();
    let cues = perform_cues(c, uid)?;
    let (grids, mode, remembered) = perform_grids(c, id)?;
    // For the engine's automatic gain (null = not measured yet).
    let (lufs, peak): (Option<f64>, Option<f64>) = c
        .query_row("SELECT integrated_lufs, true_peak_db FROM loudness WHERE track_id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or_default();
    Ok(json!({"id": uid, "path": path, "exists": false, "bpm": bpm.filter(|b| *b > 0.0), "key": key,
              "cue_point": cues["cue_point"], "hotcues": cues["hotcues"], "memory": cues["memory"],
              "lufs": lufs, "true_peak_db": peak,
              "grids": grids, "sync_grid": mode, "sync_grid_remembered": remembered}))
}

/// [sync] The engine's `set_grids` JSON for a track (perform/engine/src/grid.rs `GridsSpec`):
/// - both come from [`crate::library::played_grid`] ("the grid" below), so the two modes count the same bars;
/// - dynamic = the grid when it has markers; else the analysed dynamic grid, unless the grid is the user's (then
///   there is none);
/// - static = the grid when it has no markers; else its stored static grid (analysed rows carry one); else null
///   (the engine fits one to the dynamic grid);
/// - why / check / known_bpm = which grid that is and whether the user should look at it (the engine ignores them);
/// - mode = the track's remembered choice, else setting `perform.sync_grid`, else "static".
///
/// Returns (grids JSON, mode, whether the mode was remembered for this track).
pub fn perform_grids(c: &Connection, track: i64) -> Result<(Value, String, bool)> {
    use crate::library::{grids, Beatgrid};
    let all = grids(c, track)?;
    let played = crate::library::played_grid(&all);
    let active = played.as_ref().map(|p| &p.grid);
    let analyzed = all.iter().find(|g| g.source == "analyzed");
    let spec = |g: &Beatgrid, markers: bool| {
        let ms: Vec<Value> = if markers {
            g.markers
                .iter()
                .map(|m| json!({"time": m.position_ms / 1000.0, "bpm": m.bpm, "beat_in_bar": m.beat_in_bar, "flags": m.flags}))
                .collect()
        } else {
            vec![]
        };
        json!({"bpm": g.bpm, "first_beat": g.first_beat_ms / 1000.0, "beats_per_bar": g.beats_per_bar,
               "markers": ms, "confidence": g.confidence, "source": g.source})
    };
    let dynamic = match active {
        Some(a) if a.markers.len() > 1 => Some(spec(a, true)),
        // rekordbox's grid has one tempo here: the analysis' own beats are not its dynamic version
        Some(a) if a.source == "user" || played.as_ref().is_some_and(|p| p.why == "active" && a.source == "imported") => None,
        _ => analyzed.filter(|g| g.markers.len() > 1).map(|g| spec(g, true)),
    };
    let static_ = match active {
        Some(a) if a.markers.len() <= 1 => Some(spec(a, false)),
        Some(a) => a.static_grid.map(|s| {
            json!({"bpm": s.bpm, "first_beat": s.first_beat_ms / 1000.0, "beats_per_bar": a.beats_per_bar,
                   "markers": [], "confidence": s.confidence, "source": format!("{}_static", a.source)})
        }),
        None => None,
    };
    let remembered = crate::library::sync_grid(c, track)?;
    let mode = remembered
        .clone()
        .or_else(|| setting(c, "perform.sync_grid").ok().and_then(|v| v.as_str().map(String::from)))
        .filter(|m| m == "static" || m == "dynamic")
        .unwrap_or_else(|| "static".into());
    let has_any = dynamic.is_some() || static_.is_some();
    let grids = match &played {
        Some(p) if has_any => json!({"static": static_, "dynamic": dynamic, "mode": mode, "why": p.why, "check": p.check, "known_bpm": p.known_bpm}),
        _ => Value::Null,
    };
    Ok((grids, mode, remembered.is_some()))
}

/// [sync] `app.perform_sync_grid {id, mode}`: remember the track's Static/Dynamic choice
/// (mode null = forget, back to the app default).
pub fn set_perform_sync_grid(c: &Connection, uid: &str, mode: Option<&str>) -> Result<Value> {
    let id = tid(c, uid)?;
    crate::library::set_sync_grid(c, id, mode)?;
    Ok(json!({"ok": true}))
}

/// Genre per track uid: rekordbox's Genre where the imported collection has one, else the file's tag.
pub fn genres(c: &Connection) -> Result<Value> {
    let mut out = Map::new();
    let mut st = c.prepare_cached(
        "SELECT t.uid, COALESCE(NULLIF(TRIM(json_extract(m.data, '$.Genre')), ''), t.genre)
         FROM tracks t LEFT JOIN external_meta m ON m.track_id = t.id AND m.source = 'rekordbox'",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        if let Some(g) = r.get::<_, Option<String>>(1)?.filter(|g| !g.trim().is_empty()) {
            out.insert(r.get(0)?, json!(g));
        }
    }
    Ok(Value::Object(out))
}

/// `POST /api/clusters` {space, cluster, label, level}: the user's name for a map region.
pub fn rename_region(c: &Connection, p: &Value) -> Result<Value> {
    let space = p.get("space").and_then(Value::as_str).unwrap_or(DEFAULT_SPACE);
    let region = p.get("cluster").and_then(Value::as_i64).ok_or("cluster: missing")?;
    let label = p.get("label").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let level = if p.get("level").and_then(Value::as_str) == Some("family") { "family" } else { "cluster" };
    c.execute(
        "INSERT INTO map_regions (space, level, region, label, label_source) VALUES (?,?,?,?, 'user')
         ON CONFLICT (space, level, region) DO UPDATE SET label = excluded.label, label_source = 'user'",
        params![space, level, region, label],
    )?;
    Ok(json!({"ok": true}))
}

/// Text search (FTS): matching uids, best first (title/artist matches of every word as a prefix).
pub fn search(c: &Connection, q: &str, n: i64) -> Result<Vec<String>> {
    let Some(fq) = crate::library::fts_query(q) else { return Ok(vec![]) };
    Ok(c.prepare_cached(
        "SELECT t.uid FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid JOIN files f ON f.id = t.file_id
         WHERE tracks_fts MATCH ? AND t.hidden = 0 AND f.status = 'ok' ORDER BY rank LIMIT ?",
    )?
    .query_map(params![fq, n], |r| r.get(0))?
    .collect::<rusqlite::Result<_>>()?)
}

/// What every song is analyzed for without being asked.
pub const MISSING_KINDS: &[&str] = &["beatgrid", "key", "waveform", "loudness", "structure"];

/// Queue the analysis a track doesn't have yet, at low priority: beatgrid, key and waveform for every present track
/// without a result or a queued job; loudness only where none was imported (the Python app's measurements are
/// kept). Returns how many jobs were queued.
pub fn queue_missing_analysis(c: &Connection, kinds: &[&str]) -> Result<i64> {
    let now = now_ms();
    let mut n = 0;
    for k in kinds {
        let extra = if *k == "loudness" { "AND NOT EXISTS (SELECT 1 FROM loudness l WHERE l.track_id = t.id)" } else { "" };
        n += c.execute(
            &format!(
                "INSERT INTO analysis_state (track_id, kind, version, status, priority, queued_at)
                 SELECT t.id, ?1, 0, 'queued', -1, ?2 FROM tracks t JOIN files f ON f.id = t.file_id
                 WHERE f.status = 'ok' AND t.hidden = 0 {extra}
                   AND NOT EXISTS (SELECT 1 FROM analysis_state a WHERE a.track_id = t.id AND a.kind = ?1)"
            ),
            params![k, now],
        )? as i64;
    }
    Ok(n)
}

/// A key/value setting (JSON) in the `settings` table.
pub fn setting(c: &Connection, key: &str) -> Result<Value> {
    let v: Option<String> = c.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional()?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null))
}

pub fn set_setting(c: &Connection, key: &str, v: &Value) -> Result<()> {
    if v.is_null() {
        c.execute("DELETE FROM settings WHERE key = ?", [key])?;
    } else {
        c.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)", params![key, v.to_string()])?;
    }
    Ok(())
}

/// What the app shows about the database: counts per table that the import filled, sources of BPM / key.
pub fn report(c: &Connection) -> Result<Value> {
    let q = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
    Ok(json!({
        "tracks": q("SELECT COUNT(*) FROM tracks"),
        "present": q("SELECT COUNT(*) FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0"),
        "missing": q("SELECT COUNT(*) FROM files WHERE status = 'missing'"),
        "skipped": q("SELECT COUNT(*) FROM files WHERE status IN ('skipped','unreadable')"),
        "playlists": q("SELECT COUNT(*) FROM playlists WHERE kind <> 'folder'"),
        "folders": q("SELECT COUNT(*) FROM playlists WHERE kind = 'folder'"),
        "playlist_entries": q("SELECT COUNT(*) FROM playlist_items"),
        "likes": q("SELECT COUNT(*) FROM likes"),
        "plays": q("SELECT COUNT(*) FROM plays"),
        "tags": q("SELECT COUNT(*) FROM tags"),
        "track_tags": q("SELECT COUNT(*) FROM track_tags"),
        "embeddings": q("SELECT COUNT(*) FROM embeddings"),
        "map_points": q("SELECT COUNT(*) FROM map_points"),
        "map_regions": q("SELECT COUNT(*) FROM map_regions"),
        "rekordbox_attributes": q("SELECT COUNT(*) FROM external_meta WHERE source = 'rekordbox'"),
        "cues": q("SELECT COUNT(*) FROM cues"),
        "bpm_sources": {
            "imported_rekordbox": q("SELECT COUNT(*) FROM beatgrids WHERE is_active = 1 AND source = 'imported' AND imported_from = 'rekordbox'"),
            "imported_other": q("SELECT COUNT(*) FROM beatgrids WHERE is_active = 1 AND source = 'imported' AND COALESCE(imported_from, '') <> 'rekordbox'"),
            "analyzed": q("SELECT COUNT(*) FROM beatgrids WHERE is_active = 1 AND source = 'analyzed'"),
            "user": q("SELECT COUNT(*) FROM beatgrids WHERE is_active = 1 AND source = 'user'"),
            "analysis_stored": q("SELECT COUNT(*) FROM beatgrids WHERE source = 'analyzed'"),
        },
        "key_sources": {
            "imported": q("SELECT COUNT(*) FROM tracks WHERE key_source = 'imported'"),
            "analyzed": q("SELECT COUNT(*) FROM tracks WHERE key_source = 'analyzed'"),
            "user": q("SELECT COUNT(*) FROM tracks WHERE key_source = 'user'"),
            "analysis_stored": q("SELECT COUNT(*) FROM track_keys WHERE source = 'analyzed'"),
        },
    }))
}

/// A track's analysis, for the "why" view: per kind its state, plus the BPM/key rows side by side.
pub fn track_analysis(c: &Connection, uid: &str) -> Result<Value> {
    let id = tid(c, uid)?;
    let states: Vec<Value> = c
        .prepare_cached("SELECT kind, status, version, error, attempts, finished_at FROM analysis_state WHERE track_id = ? ORDER BY kind")?
        .query_map([id], |r| {
            Ok(json!({"kind": r.get::<_, String>(0)?, "status": r.get::<_, String>(1)?, "version": r.get::<_, i64>(2)?,
                      "error": r.get::<_, Option<String>>(3)?, "attempts": r.get::<_, Option<i64>>(4)?, "finished_at": r.get::<_, Option<i64>>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({"states": states, "grids": crate::library::grids(c, id)?, "keys": crate::library::keys(c, id)?}))
}

/// Analysis that failed, newest first (the "why" view): track, kind, error, attempts.
pub fn analysis_failures(c: &Connection, limit: i64) -> Result<Vec<Value>> {
    Ok(c.prepare_cached(
        "SELECT t.uid, COALESCE(t.artist, ''), COALESCE(t.title, ''), a.kind, a.error, a.attempts, f.path
         FROM analysis_state a JOIN tracks t ON t.id = a.track_id LEFT JOIN files f ON f.id = t.file_id
         WHERE a.status = 'failed' ORDER BY a.finished_at DESC LIMIT ?",
    )?
    .query_map([limit], |r| {
        Ok(json!({"id": r.get::<_, String>(0)?, "artist": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
                  "kind": r.get::<_, String>(3)?, "error": r.get::<_, Option<String>>(4)?, "attempts": r.get::<_, i64>(5)?,
                  "path": r.get::<_, Option<String>>(6)?}))
    })?
    .collect::<rusqlite::Result<_>>()?)
}

/// New uid (exposed for the bridge's tests).
pub fn uid() -> String {
    new_uid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_numbers_from_file_names() {
        assert_eq!(track_no_from_path("/a/b/01 Title.mp3"), Some(1));
        assert_eq!(track_no_from_path("/a/b/2-03 Title.mp3"), Some(203));
        assert_eq!(track_no_from_path("/a/b/123-Title.mp3"), Some(123));
        assert_eq!(track_no_from_path("/a/b/Title.mp3"), None);
        assert_eq!(track_no_from_path("/a/b/1999.mp3"), None);
    }
}
