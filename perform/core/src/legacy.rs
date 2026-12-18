//! One-time import of the Python app's database (`~/summit/data/summit.db`, schema in src/summit/db.py).
//!
//! Always reads a **copy**: open it with `immutable=1` so SQLite never writes a -wal/-shm next to it. The caller
//! makes the copy (the app: `VACUUM INTO` / file copy into a temp dir). Brings across: tracks (with their ids
//! as `uid`, so the phone and URLs keep working), files, playlists + folders, likes, play history, tags,
//! embeddings + CLAP windows, map points + region names, loudness, rekordbox collection attributes, cached
//! lookups, similarity judgments, Perform cues (if any), and light shows on disk (if a shows dir is given).
//! Not brought across: things the Python app itself removed or rebuilds (tag classifier evidence, MusicBrainz
//! cache, Discogs style vectors, label snapshots, the rekordbox playlist mirror cache).

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

use crate::db::{new_uid, now_ms, Db};
use crate::{media, Result};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    /// table -> (rows in the source, rows written)
    pub counts: Vec<(String, i64, i64)>,
    pub notes: Vec<String>,
    pub ms: u64,
}

impl ImportReport {
    fn add(&mut self, what: &str, source: i64, written: i64) {
        self.counts.push((what.to_string(), source, written));
    }
}

#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// The library root the legacy app scanned; becomes a watch folder.
    pub library_root: Option<String>,
    /// `data/lighting/shows` (one `<track_id>.json` per show), if any.
    pub shows_dir: Option<std::path::PathBuf>,
}

fn has_table(c: &Connection, t: &str) -> bool {
    c.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?",
        [t],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn has_col(c: &Connection, t: &str, col: &str) -> bool {
    c.prepare(&format!("SELECT * FROM {t} LIMIT 0"))
        .map(|s| s.column_names().iter().any(|n| *n == col))
        .unwrap_or(false)
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap_or(0)
}

fn ms(secs: Option<f64>) -> Option<i64> {
    secs.map(|s| (s * 1000.0).round() as i64)
}

/// Import from `src` (a copy of the legacy summit.db) into `db`, which must be empty of tracks.
pub fn import(db: &Db, src: &Path, opts: &ImportOptions) -> Result<ImportReport> {
    let t0 = std::time::Instant::now();
    let uri = format!("file:{}?immutable=1", src.display());
    let s = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    let mut rep = ImportReport::default();
    db.with_writer(|w| {
        let tx = w.transaction()?;
        let existing: i64 = tx.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?;
        if existing > 0 {
            return Err(crate::Error::Msg(format!("target already has {existing} tracks; import into a fresh database")));
        }
        let now = now_ms();

        // ---- watch folder
        let folder_id: Option<i64> = match &opts.library_root {
            Some(root) => {
                tx.execute("INSERT OR IGNORE INTO watch_folders (path, name, added_at) VALUES (?, 'Music', ?)", params![root.trim_end_matches('/'), now])?;
                Some(tx.query_row("SELECT id FROM watch_folders WHERE path = ?", [root.trim_end_matches('/')], |r| r.get(0))?)
            }
            None => None,
        };
        let root = opts.library_root.clone().unwrap_or_default();

        // ---- tracks + files
        let has_year = has_col(&s, "tracks", "year");
        let mut ids: HashMap<String, i64> = HashMap::new();
        {
            let mut q = s.prepare(&format!(
                "SELECT id, path, hash, artist, title, album, genre, duration, format, size, mtime, bpm, key, audition, added_at, missing, {} FROM tracks",
                if has_year { "year" } else { "NULL" }
            ))?;
            let mut ins_file = tx.prepare(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, content_hash, format, duration_ms, status, first_seen_at, last_seen_at, missing_since)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
            )?;
            let mut ins_track = tx.prepare(
                "INSERT INTO tracks (uid, file_id, title, artist, album, genre, year, duration_ms, preview_ms, added_at, updated_at)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            )?;
            let mut rows = q.query([])?;
            let mut seen_keys = std::collections::HashSet::new();
            while let Some(r) = rows.next()? {
                let uid: String = r.get(0)?;
                let path: String = r.get(1)?;
                let key = media::path_key(&path);
                if !seen_keys.insert(key.clone()) {
                    rep.notes.push(format!("duplicate path (case/normalisation) skipped: {path}"));
                    continue;
                }
                let added = ms(r.get::<_, Option<f64>>(14)?).unwrap_or(now);
                let missing: bool = r.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0;
                let in_root = !root.is_empty() && path.starts_with(&root);
                ins_file.execute(params![
                    if in_root { folder_id } else { None },
                    path,
                    key,
                    r.get::<_, Option<i64>>(9)?.unwrap_or(0),
                    r.get::<_, Option<f64>>(10)?.map(|m| (m * 1e9).round() as i64).unwrap_or(0),
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(8)?,
                    ms(r.get::<_, Option<f64>>(7)?),
                    if missing { "missing" } else { "ok" },
                    added,
                    now,
                    if missing { Some(now) } else { None },
                ])?;
                let fid = tx.last_insert_rowid();
                let year: Option<i64> = r.get::<_, Option<i64>>(16)?.filter(|y| *y > 0);
                ins_track.execute(params![
                    uid,
                    fid,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    year,
                    ms(r.get::<_, Option<f64>>(7)?),
                    r.get::<_, Option<f64>>(13)?.map(|a| a * 1000.0),
                    added,
                    now,
                ])?;
                let tid = tx.last_insert_rowid();
                tx.execute("UPDATE files SET track_id = ? WHERE id = ?", params![tid, fid])?;
                ids.insert(uid, tid);
                // Legacy BPM / key: imported (an analyzed value replaces them unless the user locks them).
                if let Some(bpm) = r.get::<_, Option<f64>>(11)?.filter(|b| *b > 0.0) {
                    tx.execute(
                        "INSERT INTO beatgrids (track_id, source, imported_from, is_active, bpm, first_beat_ms, created_at, updated_at, confidence)
                         VALUES (?, 'imported', 'legacy', 1, ?, 0, ?, ?, 0)",
                        params![tid, bpm, now, now],
                    )?;
                    tx.execute("UPDATE tracks SET bpm = ?, bpm_source = 'imported' WHERE id = ?", params![bpm, tid])?;
                }
                if let Some(k) = r.get::<_, Option<String>>(12)?.and_then(|k| crate::scan::to_camelot(&k)) {
                    tx.execute("INSERT INTO track_keys (track_id, source, key, created_at) VALUES (?, 'imported', ?, ?)", params![tid, k, now])?;
                    tx.execute("UPDATE tracks SET key = ?, key_source = 'imported' WHERE id = ?", params![k, tid])?;
                }
            }
        }
        rep.add("tracks", count(&s, "SELECT COUNT(*) FROM tracks"), ids.len() as i64);
        rep.add("tracks with bpm", count(&s, "SELECT COUNT(*) FROM tracks WHERE bpm > 0"), tx.query_row("SELECT COUNT(*) FROM tracks WHERE bpm IS NOT NULL", [], |r| r.get(0))?);
        rep.add("tracks with key", count(&s, "SELECT COUNT(*) FROM tracks WHERE key IS NOT NULL AND key <> ''"), tx.query_row("SELECT COUNT(*) FROM tracks WHERE key IS NOT NULL", [], |r| r.get(0))?);
        rep.add("missing tracks", count(&s, "SELECT COUNT(*) FROM tracks WHERE missing = 1"), tx.query_row("SELECT COUNT(*) FROM files WHERE status = 'missing'", [], |r| r.get(0))?);
        let tid = |uid: &str| ids.get(uid).copied();

        // ---- skipped files (samples, mixes): remembered so a scan doesn't re-read them
        if has_table(&s, "skipped") {
            let mut q = s.prepare("SELECT path, size, mtime FROM skipped")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let path: String = r.get(0)?;
                n += tx.execute(
                    "INSERT OR IGNORE INTO files (folder_id, path, path_key, size, mtime_ns, status, skip_reason, first_seen_at, last_seen_at)
                     VALUES (?,?,?,?,?, 'skipped', 'legacy', ?, ?)",
                    params![if !root.is_empty() && path.starts_with(&root) { folder_id } else { None }, path, media::path_key(&path),
                            r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get::<_, Option<f64>>(2)?.map(|m| (m * 1e9).round() as i64).unwrap_or(0), now, now],
                )? as i64;
            }
            rep.add("skipped files", count(&s, "SELECT COUNT(*) FROM skipped"), n);
        }

        // ---- loudness
        if has_table(&s, "loudness") {
            let mut q = s.prepare("SELECT track_id, lufs, peak, lra, at FROM loudness WHERE error IS NULL AND lufs IS NOT NULL")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                let lufs: f64 = r.get(1)?;
                tx.execute(
                    "INSERT INTO loudness (track_id, integrated_lufs, true_peak_db, lra, analyzer_version, measured_at) VALUES (?,?,?,?,0,?)",
                    params![t, lufs, r.get::<_, Option<f64>>(2)?, r.get::<_, Option<f64>>(3)?, ms(r.get::<_, Option<f64>>(4)?).unwrap_or(now)],
                )?;
                tx.execute("UPDATE tracks SET lufs = ? WHERE id = ?", params![lufs, t])?;
                n += 1;
            }
            rep.add("loudness", count(&s, "SELECT COUNT(*) FROM loudness WHERE error IS NULL AND lufs IS NOT NULL"), n);
        }

        // ---- rekordbox collection attributes: label / remixer fill gaps; the rest kept as external_meta
        if has_table(&s, "rb_tracks") {
            let mut q = s.prepare("SELECT track_id, attrs FROM rb_tracks")?;
            let mut n = 0;
            let (mut rb_bpm, mut rb_key) = (0i64, 0i64);
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                let attrs: String = r.get(1)?;
                tx.execute("INSERT OR REPLACE INTO external_meta VALUES (?, 'rekordbox', ?, ?)", params![t, attrs, now])?;
                if let Ok(Value::Object(a)) = serde_json::from_str::<Value>(&attrs) {
                    let get = |k: &str| a.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
                    tx.execute(
                        "UPDATE tracks SET label = COALESCE(label, ?), remixer = COALESCE(remixer, ?), comment = COALESCE(comment, ?) WHERE id = ?",
                        params![get("Label"), get("Remixer"), get("Comments"), t],
                    )?;
                    // rekordbox's BPM and key are what the user mixes with (the Python app showed them first):
                    // they become the imported values (Summit's own analysis is stored next to them, not over them).
                    if let Some(bpm) = get("AverageBpm").and_then(|b| b.parse::<f64>().ok()).filter(|b| *b > 0.0 && *b < 1000.0) {
                        let up = tx.execute(
                            "UPDATE beatgrids SET bpm = ?, imported_from = 'rekordbox', updated_at = ? WHERE track_id = ? AND source = 'imported'",
                            params![bpm, now, t],
                        )?;
                        if up == 0 {
                            tx.execute(
                                "INSERT INTO beatgrids (track_id, source, imported_from, is_active, bpm, first_beat_ms, created_at, updated_at, confidence)
                                 VALUES (?, 'imported', 'rekordbox', 1, ?, 0, ?, ?, 0)",
                                params![t, bpm, now, now],
                            )?;
                        }
                        tx.execute("UPDATE tracks SET bpm = ?, bpm_source = 'imported' WHERE id = ?", params![bpm, t])?;
                        rb_bpm += 1;
                    }
                    if let Some(k) = get("Tonality").and_then(|k| crate::scan::to_camelot(&k)) {
                        tx.execute(
                            "INSERT OR REPLACE INTO track_keys (track_id, source, key, created_at) VALUES (?, 'imported', ?, ?)",
                            params![t, k, now],
                        )?;
                        tx.execute("UPDATE tracks SET key = ?, key_source = 'imported' WHERE id = ?", params![k, t])?;
                        rb_key += 1;
                    }
                }
                n += 1;
            }
            rep.add("rekordbox attributes", count(&s, "SELECT COUNT(*) FROM rb_tracks"), n);
            rep.add("rekordbox BPM used", count(&s, "SELECT COUNT(*) FROM rb_tracks WHERE CAST(json_extract(attrs, '$.AverageBpm') AS REAL) > 0"), rb_bpm);
            rep.add("rekordbox key used", count(&s, "SELECT COUNT(*) FROM rb_tracks WHERE COALESCE(json_extract(attrs, '$.Tonality'), '') <> ''"), rb_key);
        }

        // ---- external lookups (Discogs, Last.fm, MusicBrainz, rhythm features)
        if has_table(&s, "ext_meta") {
            let mut q = s.prepare("SELECT track_id, source, data, fetched_at FROM ext_meta")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                n += tx.execute(
                    "INSERT OR REPLACE INTO external_meta VALUES (?,?,?,?)",
                    params![t, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "null".into()),
                            ms(r.get::<_, Option<f64>>(3)?).unwrap_or(now)],
                )? as i64;
            }
            rep.add("external lookups", count(&s, "SELECT COUNT(*) FROM ext_meta"), n);
        }

        // ---- embeddings (clap, effnet, rhythm; not the removed Discogs 'styles')
        if has_table(&s, "vectors") {
            let mut q = s.prepare("SELECT track_id, kind, vec FROM vectors WHERE kind <> 'styles'")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                let v: Vec<u8> = r.get(2)?;
                n += tx.execute(
                    "INSERT INTO embeddings (track_id, kind, model, dim, vec, updated_at) VALUES (?,?,NULL,?,?,?)",
                    params![t, r.get::<_, String>(1)?, (v.len() / 4) as i64, v, now],
                )? as i64;
            }
            rep.add("embeddings", count(&s, "SELECT COUNT(*) FROM vectors WHERE kind <> 'styles'"), n);
            let styles = count(&s, "SELECT COUNT(*) FROM vectors WHERE kind = 'styles'");
            if styles > 0 {
                rep.notes.push(format!("{styles} Discogs 'styles' vectors left behind (removed from the Python app)"));
            }
        }
        if has_table(&s, "clap_windows") {
            let mut q = s.prepare("SELECT track_id, idx, offset, vec FROM clap_windows")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                n += tx.execute(
                    "INSERT INTO embedding_windows (track_id, kind, idx, offset_ms, vec) VALUES (?, 'clap', ?, ?, ?)",
                    params![t, r.get::<_, i64>(1)?, r.get::<_, f64>(2)? * 1000.0, r.get::<_, Vec<u8>>(3)?],
                )? as i64;
            }
            rep.add("embedding windows", count(&s, "SELECT COUNT(*) FROM clap_windows"), n);
        }

        // ---- map
        if has_table(&s, "layouts") {
            let spaces: Vec<String> = {
                let mut q = s.prepare("SELECT DISTINCT space FROM layouts")?;
                let v = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
                v
            };
            for sp in &spaces {
                let kinds = match sp.as_str() {
                    "combined" => r#"["clap","effnet"]"#.to_string(),
                    other => format!("[\"{other}\"]"),
                };
                let label = match sp.as_str() {
                    "clap" => "CLAP",
                    "effnet" => "EffNet",
                    "combined" => "Combined",
                    o => o,
                };
                tx.execute("INSERT OR IGNORE INTO map_spaces (space, label, kinds, computed_at) VALUES (?,?,?,?)", params![sp, label, kinds, now])?;
            }
            let has3d = has_table(&s, "layouts3d");
            let has_family = has_col(&s, "layouts", "family");
            let mut q = s.prepare(&format!(
                "SELECT l.space, l.track_id, l.x, l.y, {}, {}, l.cluster, {} FROM layouts l {}",
                if has3d { "d.x" } else { "NULL" },
                if has3d { "d.y, d.z" } else { "NULL, NULL" },
                if has_family { "l.family" } else { "NULL" },
                if has3d { "LEFT JOIN layouts3d d ON d.space = l.space AND d.track_id = l.track_id" } else { "" }
            ))?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(1)?) else { continue };
                n += tx.execute(
                    "INSERT INTO map_points (space, track_id, x, y, x3, y3, z3, cluster, family) VALUES (?,?,?,?,?,?,?,?,?)",
                    params![r.get::<_, String>(0)?, t, r.get::<_, f64>(2)?, r.get::<_, f64>(3)?, r.get::<_, Option<f64>>(4)?,
                            r.get::<_, Option<f64>>(5)?, r.get::<_, Option<f64>>(6)?, r.get::<_, Option<i64>>(7)?, r.get::<_, Option<i64>>(8)?],
                )? as i64;
            }
            rep.add("map points", count(&s, "SELECT COUNT(*) FROM layouts"), n);
            for (table, level) in [("clusters", "cluster"), ("families", "family")] {
                if !has_table(&s, table) {
                    continue;
                }
                let parent = if level == "cluster" && has_col(&s, "clusters", "family") { "family" } else { "NULL" };
                let mut q = s.prepare(&format!(
                    "SELECT space, {level}, {parent}, CASE WHEN label_source = 'user' THEN label END, CASE WHEN label_source = 'user' THEN 'user' ELSE 'auto' END FROM {table}"
                ))?;
                let mut n = 0;
                let mut rows = q.query([])?;
                while let Some(r) = rows.next()? {
                    let sp: String = r.get(0)?;
                    tx.execute("INSERT OR IGNORE INTO map_spaces (space, kinds) VALUES (?, '[]')", [&sp])?;
                    n += tx.execute(
                        "INSERT OR REPLACE INTO map_regions (space, level, region, parent, label, label_source) VALUES (?,?,?,?,?,?)",
                        params![sp, level, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?],
                    )? as i64;
                }
                rep.add(&format!("map regions ({level})"), count(&s, &format!("SELECT COUNT(*) FROM {table}")), n);
            }
        }

        // ---- playlists and folders → one tree
        let mut folder_map: HashMap<i64, i64> = HashMap::new();
        if has_table(&s, "folders") {
            // Parents first: iterate until every folder is placed (the tree is shallow).
            let rows: Vec<(i64, String, Option<i64>, Option<f64>, Option<f64>)> = {
                let mut q = s.prepare("SELECT id, name, parent_id, created_at, updated_at FROM folders ORDER BY id")?;
                let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                v
            };
            let mut pending = rows;
            for _ in 0..32 {
                let mut rest = Vec::new();
                for (id, name, parent, ca, ua) in pending {
                    let p = match parent {
                        None => None,
                        Some(p) => match folder_map.get(&p) {
                            Some(np) => Some(*np),
                            None => {
                                rest.push((id, name, parent, ca, ua));
                                continue;
                            }
                        },
                    };
                    tx.execute(
                        "INSERT INTO playlists (uid, parent_id, kind, name, position, origin, created_at, updated_at) VALUES (?,?, 'folder', ?, ?, ?, ?, ?)",
                        params![new_uid(), p, name, id as f64, format!("{{\"legacy_folder\":{id}}}"), ms(ca).unwrap_or(now), ms(ua).unwrap_or(now)],
                    )?;
                    folder_map.insert(id, tx.last_insert_rowid());
                }
                pending = rest;
                if pending.is_empty() {
                    break;
                }
            }
            if !pending.is_empty() {
                rep.notes.push(format!("{} folders with a missing parent left out", pending.len()));
            }
            rep.add("playlist folders", count(&s, "SELECT COUNT(*) FROM folders"), folder_map.len() as i64);
        }
        if has_table(&s, "playlists") {
            let has_folder = has_col(&s, "playlists", "folder_id");
            let has_version = has_col(&s, "playlists", "version");
            let mut q = s.prepare(&format!(
                "SELECT id, name, kind, data, created_at, updated_at, {}, {} FROM playlists ORDER BY id",
                if has_folder { "folder_id" } else { "NULL" },
                if has_version { "version" } else { "0" }
            ))?;
            let mut items = s.prepare("SELECT position, track_id FROM playlist_tracks WHERE playlist_id = ? ORDER BY position")?;
            let mut n = 0;
            let mut n_items = 0;
            let mut dropped = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let kind: String = r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "playlist".into());
                let data: Option<String> = r.get(3)?;
                let smart = kind == "smart";
                let mut origin = serde_json::json!({ "legacy_playlist": id });
                if let Some(d) = data.as_deref().and_then(|d| serde_json::from_str::<Value>(d).ok()).filter(|d| !d.is_null()) {
                    origin["data"] = d;
                }
                tx.execute(
                    "INSERT INTO playlists (uid, parent_id, kind, name, position, smart, origin, version, created_at, updated_at) VALUES (?,?,?,?,?,?,?,?,?,?)",
                    params![
                        new_uid(),
                        r.get::<_, Option<i64>>(6)?.and_then(|f| folder_map.get(&f).copied()),
                        if smart { "smart" } else { "playlist" },
                        r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        id as f64,
                        if smart { data.clone() } else { None },
                        origin.to_string(),
                        r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                        ms(r.get::<_, Option<f64>>(4)?).unwrap_or(now),
                        ms(r.get::<_, Option<f64>>(5)?).unwrap_or(now),
                    ],
                )?;
                let pid = tx.last_insert_rowid();
                n += 1;
                let mut pos = 0i64;
                let mut irows = items.query([id])?;
                while let Some(ir) = irows.next()? {
                    match tid(&ir.get::<_, String>(1)?) {
                        Some(t) => {
                            tx.execute("INSERT INTO playlist_items (playlist_id, position, track_id) VALUES (?,?,?)", params![pid, pos, t])?;
                            pos += 1;
                            n_items += 1;
                        }
                        None => dropped += 1,
                    }
                }
            }
            rep.add("playlists", count(&s, "SELECT COUNT(*) FROM playlists"), n);
            rep.add("playlist entries", count(&s, "SELECT COUNT(*) FROM playlist_tracks"), n_items);
            if dropped > 0 {
                rep.notes.push(format!("{dropped} playlist entries pointed at tracks that no longer exist"));
            }
        }

        // ---- likes, plays, judgments
        if has_table(&s, "likes") {
            let mut q = s.prepare("SELECT track_id, created_at FROM likes")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                n += tx.execute("INSERT OR IGNORE INTO likes VALUES (?,?)", params![t, ms(r.get::<_, Option<f64>>(1)?).unwrap_or(now)])? as i64;
            }
            rep.add("likes", count(&s, "SELECT COUNT(*) FROM likes"), n);
        }
        if has_table(&s, "plays") {
            let mut q = s.prepare("SELECT track_id, at, client, secs FROM plays")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                n += tx.execute(
                    "INSERT INTO plays (track_id, at, secs, client, context) VALUES (?,?,?,?, 'listen')",
                    params![t, ms(r.get::<_, Option<f64>>(1)?).unwrap_or(now), r.get::<_, Option<f64>>(3)?, r.get::<_, Option<String>>(2)?],
                )? as i64;
            }
            rep.add("plays", count(&s, "SELECT COUNT(*) FROM plays"), n);
        }
        if has_table(&s, "triplets") {
            let mut q = s.prepare("SELECT a, b, odd, at FROM triplets")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let (Some(a), Some(b), Some(o)) = (tid(&r.get::<_, String>(0)?), tid(&r.get::<_, String>(1)?), tid(&r.get::<_, String>(2)?)) else { continue };
                n += tx.execute(
                    "INSERT INTO similarity_judgments (a, b, odd, at) VALUES (?,?,?,?)",
                    params![a, b, o, ms(r.get::<_, Option<f64>>(3)?).unwrap_or(now)],
                )? as i64;
            }
            rep.add("similarity judgments", count(&s, "SELECT COUNT(*) FROM triplets"), n);
        }

        // ---- tags (Genre / Beat / Sound / Components)
        if has_table(&s, "tags") {
            let column = |cat: &str| match cat {
                "Genre" => "Genre",
                "Beat" | "Feel" => "Beat",
                "Vocals" | "Lead" | "Components" => "Components",
                _ => "Sound",
            };
            let cats: Vec<String> = {
                let mut q = s.prepare("SELECT category FROM tags GROUP BY category ORDER BY MIN(id)")?;
                let v = q.query_map([], |r| r.get::<_, Option<String>>(0))?.filter_map(|r| r.ok().flatten()).collect();
                v
            };
            let mut cat_ids = HashMap::new();
            for (i, cat) in cats.iter().enumerate() {
                let excl = matches!(cat.as_str(), "Era" | "Edit");
                tx.execute(
                    "INSERT INTO tag_categories (name, rb_column, position, exclusive) VALUES (?,?,?,?)",
                    params![cat, column(cat), i as i64, excl],
                )?;
                cat_ids.insert(cat.clone(), tx.last_insert_rowid());
            }
            let mut tag_ids: HashMap<i64, i64> = HashMap::new();
            let mut names: HashMap<String, i64> = HashMap::new();
            let parents: Vec<(i64, String)>;
            {
                let has_parent = has_col(&s, "tags", "parent");
                let mut q = s.prepare(&format!("SELECT id, category, name, prompt, {} FROM tags ORDER BY id", if has_parent { "parent" } else { "NULL" }))?;
                let rows = q
                    .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut ps = Vec::new();
                for (i, (id, cat, name, prompt, parent)) in rows.into_iter().enumerate() {
                    let Some(cid) = cat.as_ref().and_then(|c| cat_ids.get(c)) else { continue };
                    tx.execute("INSERT INTO tags (category_id, name, prompt, position) VALUES (?,?,?,?)", params![cid, name, prompt, i as i64])?;
                    let nid = tx.last_insert_rowid();
                    tag_ids.insert(id, nid);
                    names.insert(name.clone(), nid);
                    if let Some(p) = parent.filter(|p| !p.is_empty()) {
                        ps.push((nid, p));
                    }
                }
                parents = ps;
            }
            for (nid, p) in parents {
                if let Some(pid) = names.get(&p) {
                    tx.execute("UPDATE tags SET parent_id = ? WHERE id = ?", params![pid, nid])?;
                }
            }
            rep.add("tags", count(&s, "SELECT COUNT(*) FROM tags"), tag_ids.len() as i64);
            if has_table(&s, "track_tags") {
                let mut q = s.prepare("SELECT track_id, tag_id, status, source, updated_at FROM track_tags")?;
                let mut n = 0;
                let mut rows = q.query([])?;
                while let Some(r) = rows.next()? {
                    let (Some(t), Some(g)) = (tid(&r.get::<_, String>(0)?), tag_ids.get(&r.get::<_, i64>(1)?)) else { continue };
                    let status: String = r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "confirmed".into());
                    let source = match r.get::<_, Option<String>>(3)?.as_deref() {
                        Some("user") => "user",
                        Some("known") => "known",
                        Some("rule") => "rule",
                        Some("model") | Some("trained") => "model",
                        _ => "imported",
                    };
                    let status = if matches!(status.as_str(), "confirmed" | "rejected" | "suggested") { status } else { "suggested".into() };
                    n += tx.execute(
                        "INSERT OR REPLACE INTO track_tags VALUES (?,?,?,?,NULL,?)",
                        params![t, g, status, source, ms(r.get::<_, Option<f64>>(4)?).unwrap_or(now)],
                    )? as i64;
                }
                rep.add("track tags", count(&s, "SELECT COUNT(*) FROM track_tags"), n);
            }
        } else {
            rep.notes.push("no tag tables in the source (the Python app dropped them); none imported".into());
        }

        // ---- Perform cues (perform.py: perform_cues), if present
        if has_table(&s, "perform_cues") {
            let mut q = s.prepare("SELECT track_id, cue_point, hotcues, updated_at FROM perform_cues")?;
            let mut n = 0;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(t) = tid(&r.get::<_, String>(0)?) else { continue };
                let at = ms(r.get::<_, Option<f64>>(3)?).unwrap_or(now);
                if let Some(cp) = r.get::<_, Option<f64>>(1)? {
                    n += tx.execute(
                        "INSERT INTO cues (track_id, kind, start_ms, source, created_at, updated_at) VALUES (?, 'load', ?, 'user', ?, ?)",
                        params![t, cp * 1000.0, at, at],
                    )? as i64;
                }
                let hot: Vec<Option<f64>> = r.get::<_, Option<String>>(2)?.and_then(|h| serde_json::from_str(&h).ok()).unwrap_or_default();
                for (slot, h) in hot.iter().enumerate() {
                    if let Some(h) = h {
                        n += tx.execute(
                            "INSERT INTO cues (track_id, kind, slot, start_ms, source, created_at, updated_at) VALUES (?, 'hot', ?, ?, 'user', ?, ?)",
                            params![t, slot as i64, h * 1000.0, at, at],
                        )? as i64;
                    }
                }
            }
            rep.add("cues (perform_cues rows → cues)", count(&s, "SELECT COUNT(*) FROM perform_cues"), n);
        } else {
            rep.notes.push("no perform_cues table in the source: no cues to import".into());
        }

        // ---- light shows on disk
        if let Some(dir) = &opts.shows_dir {
            let mut n = 0;
            let mut total = 0;
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("json") {
                        continue;
                    }
                    total += 1;
                    let Some(t) = p.file_stem().and_then(|s| s.to_str()).and_then(tid) else { continue };
                    let Ok(data) = std::fs::read_to_string(&p).map_err(|_| ()).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|_| ())) else { continue };
                    let meta = data.get("meta").cloned().unwrap_or(Value::Null);
                    let show = crate::library::NewShow {
                        source: "generated".into(),
                        style: meta.get("style").and_then(|v| v.as_str()).map(str::to_string),
                        generator: meta.get("generator").and_then(|v| v.as_str()).map(str::to_string),
                        generator_version: meta.get("generator_version").and_then(|v| v.as_str()).map(str::to_string),
                        seed: meta.get("seed").and_then(|v| v.as_i64()),
                        schema_version: data.get("version").and_then(|v| v.as_i64()),
                        data,
                        ..Default::default()
                    };
                    crate::library::put_show(&tx, t, &show)?;
                    n += 1;
                }
            }
            rep.add("light shows (files)", total, n);
        }

        tx.commit()?;
        Ok(())
    })?;
    db.with_writer(|w| {
        w.execute_batch(
            "INSERT INTO tracks_fts(tracks_fts) VALUES ('optimize'); ANALYZE; PRAGMA optimize;",
        )?;
        Ok(())
    })?;
    rep.ms = t0.elapsed().as_millis() as u64;
    Ok(rep)
}
