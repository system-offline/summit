//! [downloads] Followed lists, their items as of the last check, and the DJ's decisions.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::now_ms;
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: i64,
    pub service: String,
    pub kind: String,
    pub ext_id: String,
    pub name: String,
    pub url: Option<String>,
    pub enabled: bool,
    /// The Summit playlist new tracks from this list go to ("" = none).
    pub playlist_name: String,
    pub remote_count: Option<i64>,
    pub last_checked_at: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceIn {
    pub service: String,
    pub kind: String,
    #[serde(default)]
    pub ext_id: String,
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// None = keep (or the default for a new list); Some("") = no playlist.
    #[serde(default)]
    pub playlist_name: Option<String>,
    #[serde(default)]
    pub remote_count: Option<i64>,
}

/// "SC · Deep Cuts": the playlist that mirrors a list, by default.
pub fn default_playlist_name(service: &str, name: &str) -> String {
    let tag = match service {
        "soundcloud" => "SC",
        "bandcamp" => "BC",
        "beatport" => "BP",
        other => other,
    };
    format!("{tag} · {}", name.trim())
}

pub fn sources(c: &Connection) -> Result<Vec<Source>> {
    let mut st = c.prepare_cached(
        "SELECT id, service, kind, ext_id, name, url, enabled, playlist_name, remote_count, last_checked_at, last_error
         FROM dl_sources ORDER BY CASE service WHEN 'soundcloud' THEN 0 WHEN 'bandcamp' THEN 1 ELSE 2 END,
           CASE kind WHEN 'likes' THEN 0 WHEN 'purchases' THEN 0 WHEN 'collection' THEN 0 WHEN 'playlist' THEN 1 WHEN 'wishlist' THEN 2 ELSE 3 END, name COLLATE NOCASE",
    )?;
    let v = st
        .query_map([], |r| {
            let service: String = r.get(1)?;
            let name: String = r.get(4)?;
            let pl: Option<String> = r.get(7)?;
            Ok(Source {
                id: r.get(0)?,
                playlist_name: pl.unwrap_or_else(|| default_playlist_name(&service, &name)),
                service,
                kind: r.get(2)?,
                ext_id: r.get(3)?,
                name,
                url: r.get(5)?,
                enabled: r.get(6)?,
                remote_count: r.get(8)?,
                last_checked_at: r.get(9)?,
                last_error: r.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// Follow a list (or update it). Returns its id.
pub fn put_source(c: &Connection, s: &SourceIn) -> Result<i64> {
    if s.service.trim().is_empty() || s.kind.trim().is_empty() {
        return Err(Error::Msg("400: source needs a service and a kind".into()));
    }
    c.execute(
        "INSERT INTO dl_sources (service, kind, ext_id, name, url, enabled, playlist_name, remote_count, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, 1), ?7, ?8, ?9)
         ON CONFLICT (service, kind, ext_id) DO UPDATE SET name = excluded.name, url = COALESCE(excluded.url, url),
           enabled = COALESCE(?6, enabled), playlist_name = COALESCE(?7, playlist_name), remote_count = COALESCE(excluded.remote_count, remote_count)",
        params![s.service, s.kind, s.ext_id, s.name, s.url, s.enabled, s.playlist_name, s.remote_count, now_ms()],
    )?;
    Ok(c.query_row("SELECT id FROM dl_sources WHERE service = ? AND kind = ? AND ext_id = ?", params![s.service, s.kind, s.ext_id], |r| r.get(0))?)
}

/// Stop following a list. Its items go with it unless another list has them or they are in the pipeline.
pub fn remove_source(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM dl_sources WHERE id = ?", [id])?;
    prune(c)
}

fn prune(c: &Connection) -> Result<()> {
    // Decisions (ignored, verdicts) on an item that left every list are kept for 0 lists only while it is in
    // the pipeline or was imported; otherwise the row goes (a re-like starts clean).
    c.execute(
        "DELETE FROM dl_items WHERE stage IS NULL AND ignored = 0
           AND NOT EXISTS (SELECT 1 FROM dl_item_sources s WHERE s.item_id = dl_items.id)
           AND NOT EXISTS (SELECT 1 FROM dl_verdicts v WHERE v.item_id = dl_items.id)",
        [],
    )?;
    Ok(())
}

/// One track as the service layer lists it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ItemIn {
    pub service: String,
    /// Stable id: `soundcloud:track:<id>`, or `bandcamp:album:<id>#<n>` for a track of a bought album.
    pub ext_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub isrc: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub art_url: Option<String>,
    /// ready | needs_you | unavailable | to_buy
    #[serde(default)]
    pub availability: String,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub remote: Value,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(String::from)
}

impl ItemIn {
    /// From the service layer's `RemoteTrack` JSON (perform/sources `model.rs`). An album becomes one item per
    /// track (a DJ has, or lacks, tracks); `remote.job` keeps the id the download queue knows the release by.
    pub fn from_remote(t: &Value) -> Vec<ItemIn> {
        let Some(id) = s(t, "id") else { return Vec::new() };
        let service = s(t, "service").unwrap_or_else(|| id.split(':').next().unwrap_or("").to_string());
        let how = t.get("availability").and_then(|a| a.get("how")).and_then(Value::as_str).unwrap_or("none");
        let availability = match how {
            "direct" => "ready",
            "on_site" | "gated" => "needs_you",
            "not_purchased" | "preorder" => "to_buy",
            _ => "unavailable",
        }
        .to_string();
        let title = match (s(t, "title"), s(t, "mix_name")) {
            (Some(title), Some(mix)) if !crate::downloads::matching::fold(&title).contains(&crate::downloads::matching::fold(&mix)) => format!("{title} ({mix})"),
            (Some(title), _) => title,
            (None, _) => s(t, "raw_title").unwrap_or_default(),
        };
        let base = ItemIn {
            service: service.clone(),
            ext_id: id.clone(),
            title,
            artist: s(t, "artist").or_else(|| s(t, "uploader")).unwrap_or_default(),
            album: s(t, "album"),
            label: s(t, "label"),
            duration_ms: t.get("duration_ms").and_then(Value::as_i64),
            isrc: s(t, "isrc"),
            url: s(t, "permalink_url"),
            art_url: s(t, "artwork_url"),
            availability,
            format: (service == "bandcamp").then(|| "alac".to_string()),
            remote: json!({"job": id, "track": t}),
        };
        let album_tracks = t.get("album_tracks").and_then(Value::as_array).cloned().unwrap_or_default();
        if t.get("kind").and_then(Value::as_str) != Some("album") || album_tracks.is_empty() {
            return vec![base];
        }
        let album_title = s(t, "title");
        album_tracks
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let n = a.get("track_number").and_then(Value::as_i64).unwrap_or(i as i64 + 1);
                ItemIn {
                    ext_id: format!("{id}#{n}"),
                    title: s(a, "title").unwrap_or_default(),
                    artist: s(a, "artist").unwrap_or_else(|| base.artist.clone()),
                    album: album_title.clone(),
                    duration_ms: a.get("duration_ms").and_then(Value::as_i64),
                    isrc: s(a, "isrc"),
                    // the release's whole RemoteTrack is kept once per track row; small, and the queue needs it
                    remote: json!({"job": id, "track_number": n, "track": t}),
                    ..base.clone()
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct IngestStats {
    pub seen: usize,
    pub new: usize,
    pub gone: usize,
}

/// Replace what a list holds with `items` (its content as of now). Decisions and pipeline state on items that
/// are still there are kept. With `error` set nothing is replaced: the list keeps its last good content and
/// the error is shown.
pub fn ingest(c: &Connection, source: i64, items: &[ItemIn], error: Option<&str>) -> Result<IngestStats> {
    let now = now_ms();
    if let Some(e) = error {
        c.execute("UPDATE dl_sources SET last_error = ? WHERE id = ?", params![e, source])?;
        return Ok(IngestStats::default());
    }
    let mut old: std::collections::HashSet<i64> = c
        .prepare_cached("SELECT item_id FROM dl_item_sources WHERE source_id = ?")?
        .query_map([source], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute("DELETE FROM dl_item_sources WHERE source_id = ?", [source])?;
    let mut stats = IngestStats { seen: items.len(), ..Default::default() };
    let mut kept = 0i64;
    for (pos, it) in items.iter().enumerate() {
        if it.ext_id.is_empty() {
            continue;
        }
        let avail = match it.availability.as_str() {
            "ready" | "needs_you" | "unavailable" | "to_buy" => it.availability.as_str(),
            _ => "unavailable",
        };
        let existing: Option<i64> = c.query_row("SELECT id FROM dl_items WHERE service = ? AND ext_id = ?", params![it.service, it.ext_id], |r| r.get(0)).optional()?;
        let remote = if it.remote.is_null() { None } else { Some(it.remote.to_string()) };
        let id = match existing {
            Some(id) => {
                c.execute(
                    "UPDATE dl_items SET title = ?, artist = ?, album = ?, label = ?, duration_ms = ?, isrc = ?, url = ?, art_url = ?, availability = ?,
                       format = ?, remote = ?, last_seen_at = ? WHERE id = ?",
                    params![it.title, it.artist, it.album, it.label, it.duration_ms, it.isrc, it.url, it.art_url, avail, it.format, remote, now, id],
                )?;
                id
            }
            None => {
                c.execute(
                    "INSERT INTO dl_items (service, ext_id, title, artist, album, label, duration_ms, isrc, url, art_url, availability, format, remote, first_seen_at, last_seen_at)
                     VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                    params![it.service, it.ext_id, it.title, it.artist, it.album, it.label, it.duration_ms, it.isrc, it.url, it.art_url, avail, it.format, remote, now, now],
                )?;
                stats.new += 1;
                c.last_insert_rowid()
            }
        };
        old.remove(&id);
        kept += c.execute("INSERT OR IGNORE INTO dl_item_sources (source_id, item_id, position) VALUES (?,?,?)", params![source, id, pos as i64])? as i64;
    }
    stats.gone = old.len();
    c.execute("UPDATE dl_sources SET last_checked_at = ?, last_error = NULL, remote_count = ? WHERE id = ?", params![now, kept, source])?;
    prune(c)?;
    Ok(stats)
}

/// The DJ's call on one item. `same` / `different` need the library track's uid.
pub fn decide(c: &Connection, item: i64, action: &str, track_uid: Option<&str>) -> Result<()> {
    let need = || track_uid.ok_or_else(|| Error::Msg("400: track: missing".into()));
    match action {
        "ignore" => c.execute("UPDATE dl_items SET ignored = 1 WHERE id = ?", [item])?,
        "unignore" => c.execute("UPDATE dl_items SET ignored = 0 WHERE id = ?", [item])?,
        "same" => {
            // one "same" per item: it is that track and no other
            c.execute("DELETE FROM dl_verdicts WHERE item_id = ? AND verdict = 'same'", [item])?;
            c.execute("INSERT OR REPLACE INTO dl_verdicts (item_id, track_uid, verdict, at) VALUES (?,?,'same',?)", params![item, need()?, now_ms()])?
        }
        "different" => c.execute("INSERT OR REPLACE INTO dl_verdicts (item_id, track_uid, verdict, at) VALUES (?,?,'different',?)", params![item, need()?, now_ms()])?,
        // undo one verdict (with a track) or all of them
        "forget" => match track_uid {
            Some(u) => c.execute("DELETE FROM dl_verdicts WHERE item_id = ? AND track_uid = ?", params![item, u])?,
            None => c.execute("DELETE FROM dl_verdicts WHERE item_id = ?", [item])?,
        },
        other => return Err(Error::Msg(format!("400: unknown action {other}"))),
    };
    Ok(())
}

pub fn set_edit(c: &Connection, item: i64, edit: &Value) -> Result<()> {
    let v = if edit.is_null() { None } else { Some(edit.to_string()) };
    let n = c.execute("UPDATE dl_items SET edit = ? WHERE id = ?", params![v, item])?;
    if n == 0 {
        return Err(Error::Msg(format!("404: no item {item}")));
    }
    Ok(())
}

pub fn set_carted(c: &Connection, item: i64, carted: &Value) -> Result<()> {
    let v = if carted.is_null() { None } else { Some(carted.to_string()) };
    c.execute("UPDATE dl_items SET carted = ? WHERE id = ?", params![v, item])?;
    Ok(())
}
