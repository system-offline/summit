//! Watch folders → files and tracks. Read-only on music files: `stat`, `read`, never write.
//!
//! A scan walks a folder, skips files whose (size, mtime) are unchanged, reads tags + hashes the rest on worker
//! threads, then writes in one transaction. Identity across renames/moves: a new path whose (dev, inode) or
//! (content_hash, size) matches a file that is no longer at its old path takes over that file row — the track
//! (and its playlists, cues, grids, shows) stays the same.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::db::{new_uid, now_ms, Db};
use crate::media::{self, FileInfo};
use crate::{library, Result};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScanOptions {
    /// Shorter files are samples / stingers (kept as `skipped` files, not tracks).
    pub min_duration_ms: i64,
    /// Longer files are DJ mixes / recordings.
    pub max_duration_ms: i64,
    pub threads: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            min_duration_ms: 60_000,
            max_duration_ms: 12 * 60_000,
            threads: 4,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ScanStats {
    pub seen: u64,
    pub unchanged: u64,
    pub new: u64,
    pub updated: u64,
    pub moved: u64,
    pub skipped: u64,
    pub unreadable: u64,
    pub missing: u64,
    pub returned: u64,
    pub ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanProgress {
    pub running: bool,
    pub folder: Option<String>,
    pub done: u64,
    pub total: u64,
    pub last: Option<ScanStats>,
    pub last_error: Option<String>,
}

pub struct Scanner {
    db: Arc<Db>,
    lock: Mutex<()>,
    running: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
    state: Mutex<ScanProgress>,
    pub options: Mutex<ScanOptions>,
    /// What [`Scanner::follow_up`] runs (Core queues the analysis of new songs).
    pub on_change: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

struct Known {
    id: i64,
    track_id: Option<i64>,
    size: i64,
    mtime_ns: i64,
    status: String,
    hash: Option<String>,
}

struct Probe {
    path: String,
    size: i64,
    mtime_ns: i64,
    dev: i64,
    inode: i64,
    hash: Option<String>,
    info: std::result::Result<FileInfo, String>,
}

impl Scanner {
    pub fn new(db: Arc<Db>) -> Scanner {
        Scanner {
            db,
            lock: Mutex::new(()),
            running: AtomicBool::new(false),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            state: Mutex::new(ScanProgress::default()),
            options: Mutex::new(ScanOptions::default()),
            on_change: Mutex::new(None),
        }
    }

    pub fn progress(&self) -> ScanProgress {
        let mut p = self.state.lock().unwrap().clone();
        p.running = self.running.load(Ordering::Relaxed);
        p.done = self.done.load(Ordering::Relaxed);
        p.total = self.total.load(Ordering::Relaxed);
        p
    }

    /// Scan every enabled watch folder.
    pub fn scan_all(&self) -> Result<ScanStats> {
        self.scan_all_with(false)
    }

    pub fn scan_all_with(&self, force: bool) -> Result<ScanStats> {
        let folders = self.db.read(library::watch_folders)?;
        let mut total = ScanStats::default();
        for f in folders.into_iter().filter(|f| f.enabled) {
            let s = self.scan_folder_with(f.id, force)?;
            total.seen += s.seen;
            total.unchanged += s.unchanged;
            total.new += s.new;
            total.updated += s.updated;
            total.moved += s.moved;
            total.skipped += s.skipped;
            total.unreadable += s.unreadable;
            total.missing += s.missing;
            total.returned += s.returned;
            total.ms += s.ms;
        }
        Ok(total)
    }

    /// Scan one watch folder (scans are serialised: a second call waits for the first).
    pub fn scan_folder(&self, folder_id: i64) -> Result<ScanStats> {
        self.scan_folder_with(folder_id, false)
    }

    /// `force`: re-read every file's tags and artwork even if unchanged (after a legacy import, or to pick up
    /// tag reader improvements). User-edited fields still win.
    pub fn scan_folder_with(&self, folder_id: i64, force: bool) -> Result<ScanStats> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let root: String = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT path FROM watch_folders WHERE id = ?",
                [folder_id],
                |r| r.get(0),
            )?)
        })?;
        self.running.store(true, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
        self.state.lock().unwrap().folder = Some(root.clone());
        // A crash on one file must not leave the scan (or the watcher that called it) stuck.
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.scan_inner(folder_id, Path::new(&root), force)))
            .unwrap_or_else(|_| Err(crate::Error::Msg("the scan crashed".into())));
        self.running.store(false, Ordering::Relaxed);
        let mut st = self.state.lock().unwrap();
        match &out {
            Ok(s) => {
                st.last = Some(s.clone());
                st.last_error = None;
            }
            Err(e) => st.last_error = Some(e.to_string()),
        }
        let (status, err) = match &out {
            Ok(_) => ("ok", None),
            Err(e) => (
                if Path::new(&root).exists() {
                    "error"
                } else {
                    "offline"
                },
                Some(e.to_string()),
            ),
        };
        let stats_json = out
            .as_ref()
            .ok()
            .map(|s| serde_json::to_string(s).unwrap_or_default());
        self.db.write(|c| {
            c.execute(
                "UPDATE watch_folders SET status = ?, error = ?, last_scan_at = ?, last_scan_stats = COALESCE(?, last_scan_stats) WHERE id = ?",
                params![status, err, now_ms(), stats_json, folder_id],
            )?;
            Ok(())
        })?;
        out
    }

    /// After a scan nobody follows up on (the watcher's, "Rescan" in the app): queue what it found for analysis.
    pub fn follow_up(&self, s: &ScanStats) {
        if s.new + s.updated + s.moved + s.returned > 0 {
            if let Some(f) = self.on_change.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                f();
            }
        }
    }

    fn scan_inner(&self, folder_id: i64, root: &Path, force: bool) -> Result<ScanStats> {
        let t0 = std::time::Instant::now();
        let opts = *self.options.lock().unwrap();
        let mut stats = ScanStats::default();
        if !root.is_dir() {
            return Err(crate::Error::Msg(format!(
                "{} is not reachable (unplugged drive?)",
                root.display()
            )));
        }
        // What we know under this folder.
        let known: HashMap<String, Known> = self.db.read(|c| {
            let mut st = c.prepare(
                "SELECT path, id, track_id, size, mtime_ns, status, content_hash FROM files WHERE folder_id = ?",
            )?;
            let rows = st
                .query_map([folder_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        Known {
                            id: r.get(1)?,
                            track_id: r.get(2)?,
                            size: r.get(3)?,
                            mtime_ns: r.get(4)?,
                            status: r.get(5)?,
                            hash: r.get(6)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<HashMap<_, _>>>()?;
            Ok(rows)
        })?;

        // Walk.
        let mut todo: Vec<(PathBuf, std::fs::Metadata)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for e in walkdir::WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !e
                        .file_name()
                        .to_str()
                        .map(|n| n.starts_with('.'))
                        .unwrap_or(false)
            })
        {
            let Ok(e) = e else { continue };
            if !e.file_type().is_file() || !media::is_audio(e.path()) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let Some(path) = e.path().to_str().map(str::to_string) else {
                continue;
            };
            stats.seen += 1;
            seen.insert(path.clone());
            if let Some(k) = known.get(&path) {
                // mtime within 2 µs: legacy rows stored float seconds (~240 ns precision at today's epoch).
                if !force
                    && k.size == md.len() as i64
                    && (k.mtime_ns - mtime_ns(&md)).abs() < 2_000
                    && k.status != "missing"
                    && k.status != "unreadable" // a drive or cloud hiccup: look again, the file may be fine
                {
                    stats.unchanged += 1;
                    continue;
                }
            }
            todo.push((e.into_path(), md));
        }
        self.total.store(todo.len() as u64, Ordering::Relaxed);

        // Read tags and hash, in parallel (pure reads).
        let probes = self.probe_all(todo, opts.threads.max(1));

        // Write.
        self.db.write(|c| {
            let now = now_ms();
            let mut gone_cache: HashMap<i64, bool> = HashMap::new();
            for p in &probes {
                let existing = known.get(&p.path);
                let (status, skip): (&str, Option<&str>) = match &p.info {
                    Err(_) => ("unreadable", Some("unreadable")),
                    Ok(i) if i.duration_ms < opts.min_duration_ms => ("skipped", Some("too_short")),
                    Ok(i) if i.duration_ms > opts.max_duration_ms => ("skipped", Some("too_long")),
                    Ok(_) => ("ok", None),
                };
                let info = p.info.as_ref().ok();
                let format = Path::new(&p.path).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
                let tags_json = info.map(|i| serde_json::to_string(i).unwrap_or_default());

                // Which file row is this? Same path, else a moved/renamed file whose old path is gone.
                let mut file_id = existing.map(|k| k.id);
                let mut moved = false;
                if file_id.is_none() && status == "ok" {
                    let cand: Option<(i64, String)> = c
                        .query_row(
                            "SELECT id, path FROM files WHERE ((dev = ?1 AND inode = ?2) OR (content_hash = ?3 AND size = ?4)) AND path <> ?5 \
                             AND track_id IS NOT NULL ORDER BY (dev = ?1 AND inode = ?2) DESC, status = 'missing' DESC LIMIT 1",
                            params![p.dev, p.inode, p.hash, p.size, p.path],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    if let Some((id, old)) = cand {
                        let gone = *gone_cache.entry(id).or_insert_with(|| !Path::new(&old).exists());
                        if gone {
                            file_id = Some(id);
                            moved = true;
                        }
                    }
                }
                let returned = existing.map(|k| k.status == "missing").unwrap_or(false);
                let fid = match file_id {
                    Some(id) => {
                        c.execute(
                            "UPDATE files SET folder_id = ?, path = ?, path_key = ?, size = ?, mtime_ns = ?, dev = ?, inode = ?, content_hash = ?, \
                             format = ?, sample_rate = ?, channels = ?, bit_depth = ?, bitrate = ?, duration_ms = ?, file_tags = ?, status = ?, \
                             skip_reason = ?, last_seen_at = ?, missing_since = NULL WHERE id = ?",
                            params![folder_id, p.path, media::path_key(&p.path), p.size, p.mtime_ns, p.dev, p.inode, p.hash, format,
                                    info.and_then(|i| i.sample_rate), info.and_then(|i| i.channels), info.and_then(|i| i.bit_depth),
                                    info.and_then(|i| i.bitrate), info.map(|i| i.duration_ms), tags_json, status, skip, now, id],
                        )?;
                        id
                    }
                    None => {
                        // A different spelling of a known path (case / normalisation): take that row over.
                        c.execute("DELETE FROM files WHERE path_key = ? AND path <> ? AND track_id IS NULL", params![media::path_key(&p.path), p.path])?;
                        let prev: Option<i64> = c
                            .query_row("SELECT id FROM files WHERE path_key = ?", [media::path_key(&p.path)], |r| r.get(0))
                            .optional()?;
                        if let Some(id) = prev {
                            c.execute(
                                "UPDATE files SET folder_id = ?, path = ?, size = ?, mtime_ns = ?, dev = ?, inode = ?, content_hash = ?, format = ?, \
                                 duration_ms = ?, file_tags = ?, status = ?, skip_reason = ?, last_seen_at = ?, missing_since = NULL WHERE id = ?",
                                params![folder_id, p.path, p.size, p.mtime_ns, p.dev, p.inode, p.hash, format, info.map(|i| i.duration_ms),
                                        tags_json, status, skip, now, id],
                            )?;
                            moved = true;
                            id
                        } else {
                            c.execute(
                                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, dev, inode, content_hash, format, sample_rate, channels, \
                                 bit_depth, bitrate, duration_ms, file_tags, status, skip_reason, first_seen_at, last_seen_at) \
                                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                                params![folder_id, p.path, media::path_key(&p.path), p.size, p.mtime_ns, p.dev, p.inode, p.hash, format,
                                        info.and_then(|i| i.sample_rate), info.and_then(|i| i.channels), info.and_then(|i| i.bit_depth),
                                        info.and_then(|i| i.bitrate), info.map(|i| i.duration_ms), tags_json, status, skip, now, now],
                            )?;
                            c.last_insert_rowid()
                        }
                    }
                };
                match status {
                    "skipped" => stats.skipped += 1,
                    "unreadable" => stats.unreadable += 1,
                    _ => {}
                }
                let Some(info) = info.filter(|_| status == "ok") else { continue };
                let artwork = match &info.picture {
                    Some((bytes, mime)) => Some(store_art(c, fid, bytes, mime)?),
                    None => None,
                };
                let track_id: Option<i64> = c.query_row("SELECT track_id FROM files WHERE id = ?", [fid], |r| r.get(0))?;
                match track_id {
                    Some(t) => {
                        apply_tags(c, t, info, artwork, Path::new(&p.path))?;
                        c.execute("UPDATE tracks SET file_id = COALESCE(file_id, ?) WHERE id = ?", params![fid, t])?;
                        // The audio changed (not just moved): analysis results are stale.
                        if !moved && existing.map(|k| k.size != p.size || (k.hash.is_some() && p.hash.is_some() && k.hash != p.hash)).unwrap_or(false) {
                            c.execute("UPDATE analysis_state SET status = 'queued', queued_at = ? WHERE track_id = ? AND status = 'done'", params![now, t])?;
                        }
                        // What failed on the old file gets another try on this one.
                        if !force {
                            c.execute("UPDATE analysis_state SET status = 'queued', queued_at = ?, error = NULL WHERE track_id = ? AND status = 'failed'", params![now, t])?;
                        }
                        if moved {
                            stats.moved += 1;
                        } else if returned {
                            stats.returned += 1;
                        } else {
                            stats.updated += 1;
                        }
                    }
                    None => {
                        let t = insert_track(c, fid, info, artwork, Path::new(&p.path))?;
                        c.execute("UPDATE files SET track_id = ? WHERE id = ?", params![t, fid])?;
                        stats.new += 1;
                    }
                }
            }
            // Gone from disk: missing (kept, with everything attached, until it comes back or is removed).
            for (path, k) in &known {
                if seen.contains(path) || k.status == "missing" {
                    continue;
                }
                let still_ours: bool = c.query_row("SELECT path = ? FROM files WHERE id = ?", params![path, k.id], |r| r.get(0)).unwrap_or(false);
                if still_ours && !Path::new(path).exists() {
                    if k.track_id.is_some() {
                        c.execute("UPDATE files SET status = 'missing', missing_since = ? WHERE id = ?", params![now, k.id])?;
                        stats.missing += 1;
                    } else {
                        c.execute("DELETE FROM files WHERE id = ?", [k.id])?;
                    }
                }
            }
            Ok(())
        })?;
        stats.ms = t0.elapsed().as_millis() as u64;
        Ok(stats)
    }

    fn probe_all(&self, todo: Vec<(PathBuf, std::fs::Metadata)>, threads: usize) -> Vec<Probe> {
        let queue = Mutex::new(todo.into_iter());
        let out = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| { crate::jobs::utility_priority(); loop {
                    let Some((path, md)) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let p = probe(&path, &md);
                    self.done.fetch_add(1, Ordering::Relaxed);
                    out.lock().unwrap().push(p);
                } });
            }
        });
        let mut v = out.into_inner().unwrap();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }
}

fn mtime_ns(md: &std::fs::Metadata) -> i64 {
    md.mtime() * 1_000_000_000 + md.mtime_nsec()
}

fn probe(path: &Path, md: &std::fs::Metadata) -> Probe {
    let info = media::read_file(path, true);
    Probe {
        path: path.to_string_lossy().into_owned(),
        size: md.len() as i64,
        mtime_ns: mtime_ns(md),
        dev: md.dev() as i64,
        inode: md.ino() as i64,
        hash: media::content_hash(path, md.len()).ok(),
        info,
    }
}

fn store_art(c: &rusqlite::Connection, file_id: i64, bytes: &[u8], mime: &str) -> Result<i64> {
    let hash: String = Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if let Some(id) = c
        .query_row("SELECT id FROM artwork WHERE hash = ?", [&hash], |r| {
            r.get(0)
        })
        .optional()?
    {
        c.execute(
            "UPDATE artwork SET file_id = COALESCE(file_id, ?) WHERE id = ?",
            params![file_id, id],
        )?;
        return Ok(id);
    }
    c.execute(
        "INSERT INTO artwork (hash, mime, bytes, file_id) VALUES (?,?,?,?)",
        params![hash, mime, bytes.len() as i64, file_id],
    )?;
    Ok(c.last_insert_rowid())
}

/// The image bytes of an artwork row, read from a file that embeds it (any file whose art hashes the same).
pub fn artwork_bytes(db: &Db, id: i64) -> Result<Option<(Vec<u8>, String)>> {
    let row: Option<(String, Option<String>)> = db.read(|c| {
        Ok(c.query_row(
            "SELECT a.hash, f.path FROM artwork a LEFT JOIN files f ON f.id = a.file_id AND f.status = 'ok' WHERE a.id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    let Some((hash, path)) = row else {
        return Ok(None);
    };
    let mut candidates: Vec<String> = path.into_iter().collect();
    candidates.extend(db.read(|c| {
        let mut st = c.prepare_cached(
            "SELECT f.path FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.artwork_id = ? AND f.status = 'ok' LIMIT 5",
        )?;
        let v = st.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    })?);
    for p in candidates {
        if let Ok(info) = media::read_file(Path::new(&p), true) {
            if let Some((bytes, mime)) = info.picture {
                let h: String = Sha1::digest(&bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                if h == hash {
                    return Ok(Some((bytes, mime)));
                }
            }
        }
    }
    Ok(None)
}

/// Defaults for tags a file doesn't have, like the legacy scanner: artist = grandparent folder, album = folder,
/// title = file stem (iTunes-style Artist/Album/Track layout).
fn fallback(info: &FileInfo, path: &Path) -> FileInfo {
    let mut i = info.clone();
    let dir = path.parent();
    if i.title.is_none() {
        i.title = path.file_stem().map(|s| s.to_string_lossy().into_owned());
    }
    if i.album.is_none() {
        i.album = dir
            .and_then(|d| d.file_name())
            .map(|s| s.to_string_lossy().into_owned());
    }
    if i.artist.is_none() {
        i.artist = dir
            .and_then(|d| d.parent())
            .and_then(|d| d.file_name())
            .map(|s| s.to_string_lossy().into_owned());
    }
    i
}

fn insert_track(
    c: &rusqlite::Connection,
    file_id: i64,
    info: &FileInfo,
    artwork: Option<i64>,
    path: &Path,
) -> Result<i64> {
    let i = fallback(info, path);
    let now = now_ms();
    c.execute(
        "INSERT INTO tracks (uid, file_id, title, artist, album_artist, album, remixer, composer, genre, label, year, track_no, disc_no,
                             grouping, comment, artwork_id, duration_ms, added_at, updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![new_uid(), file_id, i.title, i.artist, i.album_artist, i.album, i.remixer, i.composer, i.genre, i.label, i.year,
                i.track_no, i.disc_no, i.grouping, i.comment, artwork, i.duration_ms, now, now],
    )?;
    let t = c.last_insert_rowid();
    // A BPM / key written into the file by other software: kept as "imported" until Summit's analysis runs.
    if let Some(bpm) = i.bpm.filter(|b| (40.0..400.0).contains(b)) {
        library::put_grid(
            c,
            t,
            "imported",
            &library::Beatgrid {
                id: 0,
                source: "imported".into(),
                imported_from: Some("file_tags".into()),
                analyzer_version: None,
                is_active: false,
                bpm,
                first_beat_ms: 0.0,
                beats_per_bar: 4,
                markers: vec![],
                confidence: Some(0.0),
                static_grid: None,
            },
        )?;
    }
    if let Some(k) = i.key.as_deref().and_then(to_camelot) {
        library::put_key(
            c,
            t,
            "imported",
            &library::KeyResult {
                source: "imported".into(),
                key: k,
                confidence: None,
                alternatives: None,
                analyzer_version: None,
                is_active: false,
            },
        )?;
    }
    Ok(t)
}

/// File tags changed: update every field the user hasn't edited.
fn apply_tags(
    c: &rusqlite::Connection,
    t: i64,
    info: &FileInfo,
    artwork: Option<i64>,
    path: &Path,
) -> Result<()> {
    let i = fallback(info, path);
    let edited: String =
        c.query_row("SELECT edited FROM tracks WHERE id = ?", [t], |r| r.get(0))?;
    let edited: Vec<String> = serde_json::from_str(&edited).unwrap_or_default();
    let vals: Vec<(&str, rusqlite::types::Value)> = vec![
        ("title", i.title.clone().into()),
        ("artist", i.artist.clone().into()),
        ("album_artist", i.album_artist.clone().into()),
        ("album", i.album.clone().into()),
        ("remixer", i.remixer.clone().into()),
        ("composer", i.composer.clone().into()),
        ("genre", i.genre.clone().into()),
        ("label", i.label.clone().into()),
        ("year", i.year.into()),
        ("track_no", i.track_no.into()),
        ("disc_no", i.disc_no.into()),
        ("grouping", i.grouping.clone().into()),
        ("comment", i.comment.clone().into()),
    ];
    // Only touch rows whose values actually differ (keeps the change log quiet on a re-touched file).
    let mut sets = Vec::new();
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    for (k, v) in vals {
        if edited.iter().any(|e| e == k) {
            continue;
        }
        sets.push(format!("{k} = ?"));
        args.push(v);
    }
    sets.push("duration_ms = ?".into());
    args.push(i.duration_ms.into());
    sets.push("artwork_id = COALESCE(?, artwork_id)".into());
    args.push(artwork.into());
    let cond: Vec<String> = sets
        .iter()
        .map(|s| {
            format!(
                "{} IS NOT {}",
                s.split(" = ").next().unwrap(),
                s.split(" = ").nth(1).unwrap()
            )
        })
        .collect();
    let sql = format!(
        "UPDATE tracks SET {}, updated_at = ? WHERE id = ? AND ({})",
        sets.join(", "),
        cond.join(" OR ")
    );
    let mut all = args.clone();
    all.push(now_ms().into());
    all.push(t.into());
    all.extend(args);
    c.execute(&sql, rusqlite::params_from_iter(all))?;
    Ok(())
}

/// Camelot from what files carry ("8A", "Am", "A minor", "Abm", Open Key "1m").
pub fn to_camelot(k: &str) -> Option<String> {
    let s = k.trim();
    let up = s.to_ascii_uppercase();
    if let Some(n) = up
        .strip_suffix('A')
        .or(up.strip_suffix('B'))
        .and_then(|n| n.parse::<u8>().ok())
    {
        if (1..=12).contains(&n) {
            return Some(format!("{n}{}", &up[up.len() - 1..]));
        }
    }
    let lower = s
        .to_lowercase()
        .replace("minor", "m")
        .replace("major", "")
        .replace("min", "m")
        .replace("maj", "")
        .replace(' ', "");
    let (root, minor) = match lower.strip_suffix('m') {
        Some(r) => (r.to_string(), true),
        None => (lower.clone(), false),
    };
    let pc = match root.as_str() {
        "c" | "b#" => 0,
        "c#" | "db" => 1,
        "d" => 2,
        "d#" | "eb" => 3,
        "e" | "fb" => 4,
        "f" | "e#" => 5,
        "f#" | "gb" => 6,
        "g" => 7,
        "g#" | "ab" => 8,
        "a" => 9,
        "a#" | "bb" => 10,
        "b" | "cb" => 11,
        _ => return None,
    };
    // Camelot: major C = 8B, minor A = 8A; each step of a fifth = +1.
    let base = if minor { (pc + 3) % 12 } else { pc }; // relative major
    let n = ((base * 7) % 12 + 8 - 1) % 12 + 1;
    Some(format!("{n}{}", if minor { 'A' } else { 'B' }))
}

// ============================================================================================ watcher

/// FSEvents watcher on every enabled watch folder; debounces bursts, then rescans the touched folders.
pub struct Watcher {
    _w: notify::RecommendedWatcher,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watcher {
    pub fn start(scanner: Arc<Scanner>) -> Result<Watcher> {
        use notify::{RecursiveMode, Watcher as _};
        let folders = scanner.db.read(library::watch_folders)?;
        let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
        let mut w = notify::recommended_watcher(tx)
            .map_err(|e| crate::Error::Msg(format!("watcher: {e}")))?;
        let mut roots = Vec::new();
        for f in folders.iter().filter(|f| f.enabled) {
            if w.watch(Path::new(&f.path), RecursiveMode::Recursive)
                .is_ok()
            {
                // FSEvents reports real paths (/private/var/..., not /var/...): match against both spellings.
                roots.push((f.id, PathBuf::from(&f.path)));
                if let Ok(real) = std::fs::canonicalize(&f.path) {
                    roots.push((f.id, real));
                }
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("summit-core-watch".into())
            .spawn(move || {
                crate::jobs::utility_priority();
                let mut dirty: HashSet<i64> = HashSet::new();
                while !stop2.load(Ordering::Relaxed) {
                    match rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(Ok(ev)) => {
                            for p in ev.paths {
                                let relevant =
                                    media::is_audio(&p) || p.is_dir() || p.extension().is_none();
                                if !relevant {
                                    continue;
                                }
                                if let Some((id, _)) = roots.iter().find(|(_, r)| p.starts_with(r))
                                {
                                    dirty.insert(*id);
                                }
                            }
                        }
                        Ok(Err(_)) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            // Quiet for 1.5 s: rescan what changed.
                            for id in dirty.drain() {
                                if let Ok(s) = scanner.scan_folder(id) {
                                    scanner.follow_up(&s);
                                }
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| crate::Error::Msg(e.to_string()))?;
        Ok(Watcher {
            _w: w,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::to_camelot;
    #[test]
    fn camelot() {
        assert_eq!(to_camelot("8A").as_deref(), Some("8A"));
        assert_eq!(to_camelot("Am").as_deref(), Some("8A"));
        assert_eq!(to_camelot("C").as_deref(), Some("8B"));
        assert_eq!(to_camelot("G").as_deref(), Some("9B"));
        assert_eq!(to_camelot("Em").as_deref(), Some("9A"));
        assert_eq!(to_camelot("F#m").as_deref(), Some("11A"));
        assert_eq!(to_camelot("Bb").as_deref(), Some("6B"));
        assert_eq!(to_camelot("zz"), None);
    }
}
