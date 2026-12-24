//! [downloads] From a downloaded file to a library track: staging → cleanup → hand-off → import → playlists →
//! analysis.
//!
//! What may be written, and where:
//!
//! - **The staging folder** (`<data dir>/downloads/staging`, or the `downloads.staging_dir` setting) is
//!   Summit's own. Files in it are new downloads nobody else knows yet; the cleanup's title / artist / art are
//!   written into them, and they may be discarded. [`guard_staged`] is the single gate for all of that, and a
//!   staging folder inside a watch folder is refused outright.
//! - **The hand-off folder** (Apple Music's "Automatically Add to Music") only ever receives a file: one
//!   rename of a staged file into it. Nothing in it is read back, changed or removed, and nothing else under
//!   the Music folder is touched. Music moves the file into the library itself; the watch-folder scan then
//!   sees it, and [`reconcile`] recognises it by content hash.
//! - Library files are only read.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

use super::matching::{self, Meta};
use crate::db::now_ms;
use crate::{compat, library, media, Core, Error, Result};

/// Analysis priority for tracks that just arrived (a deck load is higher; the backlog is 0 or below).
pub const NEW_TRACK_PRIORITY: i64 = 50;

fn canon(p: &Path) -> Result<PathBuf> {
    p.canonicalize().map_err(|e| Error::Msg(format!("{}: {e}", p.display())))
}

/// Summit's staging folder (created if needed). Refused when it lies inside a watch folder, or a watch folder
/// lies inside it: staged files must never be library files.
pub fn staging_dir(core: &Core) -> Result<PathBuf> {
    let set = core.db.read(|c| compat::setting(c, "downloads.staging_dir"))?;
    let dir = match set.as_str().filter(|s| !s.trim().is_empty()) {
        Some(s) => PathBuf::from(s),
        None => core.data_dir.join("downloads").join("staging"),
    };
    std::fs::create_dir_all(&dir)?;
    let dir = canon(&dir)?;
    for f in core.db.read(library::watch_folders)? {
        if let Ok(w) = Path::new(&f.path).canonicalize() {
            if dir.starts_with(&w) || w.starts_with(&dir) {
                return Err(Error::Msg(format!(
                    "the staging folder {} overlaps the music folder {}: choose a folder outside the library",
                    dir.display(),
                    w.display()
                )));
            }
        }
    }
    Ok(dir)
}

/// The one gate before Summit writes, moves or deletes a file: it must be a regular file inside the staging
/// folder (after resolving symlinks). Returns the canonical path.
pub fn guard_staged(core: &Core, path: &Path) -> Result<PathBuf> {
    let staging = staging_dir(core)?;
    let meta = std::fs::symlink_metadata(path).map_err(|e| Error::Msg(format!("{}: {e}", path.display())))?;
    if !meta.file_type().is_file() {
        return Err(Error::Msg(format!("{} is not a regular file", path.display())));
    }
    let p = canon(path)?;
    if !p.starts_with(&staging) || p == staging {
        return Err(Error::Msg(format!("{} is not in Summit's staging folder: Summit only changes its own new downloads", p.display())));
    }
    Ok(p)
}

struct Row {
    id: i64,
    title: String,
    artist: String,
    album: Option<String>,
    stage: Option<String>,
    staged_path: Option<String>,
    edit: Value,
}

fn row(c: &Connection, item: i64) -> Result<Row> {
    c.query_row("SELECT id, title, artist, album, duration_ms, stage, staged_path, edit FROM dl_items WHERE id = ?", [item], |r| {
        Ok(Row {
            id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            album: r.get(3)?,
            stage: r.get(5)?,
            staged_path: r.get(6)?,
            edit: r.get::<_, Option<String>>(7)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null),
        })
    })
    .optional()?
    .ok_or_else(|| Error::Msg(format!("404: no item {item}")))
}

fn edit_str<'a>(e: &'a Value, k: &str) -> Option<&'a str> {
    e.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

impl Row {
    /// What the file will say: the cleanup's values, else the service's. The mix name goes into the title the
    /// way DJ libraries carry it: "Title (Mix)".
    fn final_tags(&self) -> (String, String, Option<String>) {
        let title = edit_str(&self.edit, "title").unwrap_or(&self.title).to_string();
        let artist = edit_str(&self.edit, "artist").unwrap_or(&self.artist).to_string();
        let album = edit_str(&self.edit, "album").map(String::from).or_else(|| self.album.clone());
        let title = match edit_str(&self.edit, "mix") {
            Some(mix) if !matching::fold(&title).contains(&matching::fold(mix)) => format!("{title} ({mix})"),
            _ => title,
        };
        (title, artist, album)
    }
}

/// Move one item along (or back): `stage` = queued | downloading | staged | failed | None. `staged` needs the
/// file's path inside the staging folder.
pub fn set_stage(core: &Core, item: i64, stage: Option<&str>, path: Option<&str>, error: Option<&str>) -> Result<()> {
    match stage {
        None | Some("queued" | "downloading" | "failed") => {
            core.db.write(|c| {
                c.execute(
                    "UPDATE dl_items SET stage = ?, stage_error = ?, staged_path = CASE WHEN ?1 IS NULL THEN NULL ELSE staged_path END WHERE id = ?",
                    params![stage, error, item],
                )?;
                Ok(())
            })
        }
        Some("staged") => {
            let p = guard_staged(core, Path::new(path.ok_or_else(|| Error::Msg("400: path: missing".into()))?))?;
            if !media::is_audio(&p) {
                return Err(Error::Msg(format!("{} is not an audio file", p.display())));
            }
            core.db.write(|c| {
                c.execute("UPDATE dl_items SET stage = 'staged', stage_error = NULL, staged_path = ? WHERE id = ?", params![p.to_string_lossy(), item])?;
                Ok(())
            })
        }
        Some(other) => Err(Error::Msg(format!("400: stage {other} is set by hand-off, not here"))),
    }
}

/// The download queue reports on a job (one track, or a release with several): every item of that job moves.
/// For `staged`, `files` are the service layer's `StagedFile`s; each audio file is tied to its item by track
/// number, then by title. Returns the item ids.
pub fn stage_job(core: &Core, job: &str, stage: Option<&str>, files: &[Value], error: Option<&str>) -> Result<Vec<i64>> {
    let items: Vec<(i64, Option<i64>, String, Option<String>)> = core.db.read(|c| {
        let mut st = c.prepare_cached(
            "SELECT id, json_extract(remote, '$.track_number'), title, stage FROM dl_items WHERE json_extract(remote, '$.job') = ?1 OR ext_id = ?1 ORDER BY id",
        )?;
        let v = st.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    })?;
    // Items already handed on or imported are done: a late report must not pull them back.
    let live: Vec<&(i64, Option<i64>, String, Option<String>)> = items.iter().filter(|i| !matches!(i.3.as_deref(), Some("handed" | "imported"))).collect();
    let ids: Vec<i64> = live.iter().map(|i| i.0).collect();
    if stage != Some("staged") {
        for id in &ids {
            set_stage(core, *id, stage, None, error)?;
        }
        return Ok(ids);
    }
    let audio: Vec<&Value> = files.iter().filter(|f| f.get("role").and_then(Value::as_str).unwrap_or("audio") == "audio").collect();
    let art = files.iter().find(|f| f.get("role").and_then(Value::as_str) == Some("artwork")).and_then(|f| f.get("path")).and_then(Value::as_str);
    let mut used = vec![false; audio.len()];
    for it in &live {
        let pick = if live.len() == 1 && audio.len() == 1 {
            Some(0)
        } else {
            let by_no = it.1.and_then(|n| audio.iter().position(|f| f.get("track_number").and_then(Value::as_i64) == Some(n)));
            by_no.filter(|i| !used[*i]).or_else(|| {
                let want = matching::fold(&it.2);
                audio.iter().enumerate().filter(|(i, _)| !used[*i]).find_map(|(i, f)| {
                    let name = f.get("title").and_then(Value::as_str).map(matching::fold).unwrap_or_else(|| {
                        matching::fold(Path::new(f.get("path").and_then(Value::as_str).unwrap_or("")).file_stem().and_then(|s| s.to_str()).unwrap_or(""))
                    });
                    (!want.is_empty() && (name == want || name.ends_with(&want) || matching::similarity(&name, &want) >= 0.85)).then_some(i)
                })
            })
        };
        match pick.and_then(|i| audio[i].get("path").and_then(Value::as_str).map(|p| (i, p))) {
            Some((i, p)) => {
                used[i] = true;
                match set_stage(core, it.0, Some("staged"), Some(p), None) {
                    Ok(()) => {
                        if let Some(a) = art {
                            core.db.write(|c| {
                                c.execute(
                                    "UPDATE dl_items SET edit = json_set(COALESCE(edit, '{}'), '$.art_path', ?1) WHERE id = ?2 AND json_extract(COALESCE(edit, '{}'), '$.art_path') IS NULL",
                                    params![a, it.0],
                                )?;
                                Ok(())
                            })?;
                        }
                    }
                    Err(e) => set_stage(core, it.0, Some("failed"), None, Some(&e.to_string()))?,
                }
            }
            None => set_stage(core, it.0, Some("failed"), None, Some("this track's file was not in the download"))?,
        }
    }
    Ok(ids)
}

/// The staged file as it is now (tags, format): what the cleanup list starts from.
pub fn staged_file(core: &Core, item: i64) -> Result<Value> {
    let r = core.db.read(|c| row(c, item))?;
    let Some(p) = r.staged_path.as_deref() else { return Ok(Value::Null) };
    let p = guard_staged(core, Path::new(p))?;
    let info = media::read_file(&p, true).map_err(Error::Msg)?;
    let size = std::fs::metadata(&p)?.len();
    Ok(json!({
        "path": p.to_string_lossy(),
        "name": p.file_name().and_then(|n| n.to_str()),
        "format": p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()),
        "size": size,
        "title": info.title, "artist": info.artist, "album": info.album,
        "duration_ms": info.duration_ms, "sample_rate": info.sample_rate, "bit_depth": info.bit_depth, "bitrate": info.bitrate,
        "has_art": info.picture.is_some(),
    }))
}

/// Write the cleanup (title, artist, album, cover) into the item's staged file. Only ever a file inside the
/// staging folder. Returns the title and artist written.
pub fn write_tags(core: &Core, item: i64) -> Result<(String, String)> {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Accessor, Tag, TagExt};

    let r = core.db.read(|c| row(c, item))?;
    let p = guard_staged(core, Path::new(r.staged_path.as_deref().ok_or_else(|| Error::Msg("this item has no downloaded file".into()))?))?;
    let (title, artist, album) = r.final_tags();
    let mut tagged = lofty::read_from_path(&p).map_err(|e| Error::Msg(format!("{}: {e}", p.display())))?;
    if tagged.primary_tag().is_none() {
        let tt = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tt));
    }
    let tag = tagged.primary_tag_mut().ok_or_else(|| Error::Msg("this file type can't carry tags".into()))?;
    let mut changed = false;
    if tag.title().as_deref() != Some(title.as_str()) && !title.is_empty() {
        tag.set_title(title.clone());
        changed = true;
    }
    if tag.artist().as_deref() != Some(artist.as_str()) && !artist.is_empty() {
        tag.set_artist(artist.clone());
        changed = true;
    }
    if let Some(a) = album.filter(|a| !a.is_empty()) {
        if tag.album().as_deref() != Some(a.as_str()) {
            tag.set_album(a);
            changed = true;
        }
    }
    if let Some(art) = edit_str(&r.edit, "art_path") {
        // The cover comes from a file in the staging folder too (the service's artwork, or one the DJ dropped,
        // which the app copies there first).
        let ap = guard_staged(core, Path::new(art))?;
        let data = std::fs::read(&ap)?;
        let same = tag.pictures().first().map(|x| x.data() == data.as_slice()).unwrap_or(false);
        if !same && !data.is_empty() {
            let mime = if data.starts_with(&[0x89, b'P', b'N', b'G']) { MimeType::Png } else { MimeType::Jpeg };
            tag.remove_picture_type(PictureType::CoverFront);
            while !tag.pictures().is_empty() {
                tag.remove_picture(0);
            }
            tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, data));
            changed = true;
        }
    }
    if changed {
        tag.save_to_path(&p, WriteOptions::default()).map_err(|e| Error::Msg(format!("writing tags to {}: {e}", p.display())))?;
    }
    let _ = tagged.properties();
    Ok((title, artist))
}

/// Throw away staged downloads (Summit's own new files) and put the items back where they were in the delta.
pub fn discard(core: &Core, items: &[i64]) -> Result<usize> {
    let mut n = 0;
    for id in items {
        let r = core.db.read(|c| row(c, *id))?;
        if matches!(r.stage.as_deref(), Some("handed" | "imported")) {
            continue; // already with Apple Music: nothing of ours left to discard
        }
        if let Some(p) = r.staged_path.as_deref() {
            if let Ok(p) = guard_staged(core, Path::new(p)) {
                std::fs::remove_file(&p)?;
            }
        }
        core.db.write(|c| {
            c.execute("UPDATE dl_items SET stage = NULL, stage_error = NULL, staged_path = NULL, staged_hash = NULL, staged_size = NULL WHERE id = ?", [r.id])?;
            Ok(())
        })?;
        n += 1;
    }
    Ok(n)
}

fn file_name_for(artist: &str, title: &str, ext: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars().map(|c| if matches!(c, '/' | ':' | '\\' | '\0' | '\n' | '\r' | '\t') { '_' } else { c }).collect::<String>().trim().trim_start_matches('.').to_string()
    };
    let (a, t) = (clean(artist), clean(title));
    let stem = match (a.is_empty(), t.is_empty()) {
        (false, false) => format!("{a} - {t}"),
        (true, false) => t,
        (false, true) => a,
        (true, true) => "Track".to_string(),
    };
    let stem: String = stem.chars().take(180).collect();
    format!("{stem}.{ext}")
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct HandoffReport {
    pub batch: i64,
    pub handed: Vec<i64>,
    pub failed: Vec<Value>,
    pub folder: String,
}

/// Hand staged downloads to Apple Music: write the cleanup into each file, then move it (one rename) into
/// `folder`, Music's "Automatically Add to Music" folder (tests: a scratch folder). `folder` must exist and
/// be on the staging folder's disk; nothing already in it is touched and an existing name is never replaced.
pub fn handoff(core: &Core, items: &[i64], folder: &Path) -> Result<HandoffReport> {
    let meta = std::fs::metadata(folder).map_err(|_| Error::Msg(format!("the hand-off folder {} doesn't exist. Open Music once, or choose the folder in Settings › Downloads.", folder.display())))?;
    if !meta.is_dir() {
        return Err(Error::Msg(format!("{} is not a folder", folder.display())));
    }
    let folder = canon(folder)?;
    let staging = staging_dir(core)?;
    if folder.starts_with(&staging) {
        return Err(Error::Msg("the hand-off folder can't be inside the staging folder".into()));
    }
    let batch: i64 = core.db.read(|c| Ok(c.query_row("SELECT COALESCE(MAX(batch), 0) + 1 FROM dl_items", [], |r| r.get(0))?))?;
    let mut rep = HandoffReport { batch, folder: folder.to_string_lossy().into_owned(), ..Default::default() };
    for id in items {
        let one = (|| -> Result<()> {
            let r = core.db.read(|c| row(c, *id))?;
            if r.stage.as_deref() != Some("staged") {
                return Err(Error::Msg("not downloaded yet".into()));
            }
            let src = guard_staged(core, Path::new(r.staged_path.as_deref().unwrap_or("")))?;
            let (title, artist) = write_tags(core, *id)?;
            let size = std::fs::metadata(&src)?.len();
            let hash = media::content_hash(&src, size)?;
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("m4a").to_ascii_lowercase();
            let name = file_name_for(&artist, &title, &ext);
            let mut dest = folder.join(&name);
            let mut n = 2;
            while dest.exists() {
                let stem = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or("Track");
                dest = folder.join(format!("{stem} {n}.{ext}"));
                n += 1;
            }
            // One atomic rename: Music never sees half a file. Across disks a rename fails; copying into the
            // watched folder would show Music a partial file, so that is refused with what to do instead.
            std::fs::rename(&src, &dest).map_err(|e| {
                if e.raw_os_error() == Some(18) {
                    Error::Msg("the staging folder and the Music folder are on different disks: move Summit's staging folder to the Music disk (Settings › Downloads)".into())
                } else {
                    Error::Msg(format!("moving {} to {}: {e}", src.display(), dest.display()))
                }
            })?;
            core.db.write(|c| {
                c.execute(
                    "UPDATE dl_items SET stage = 'handed', stage_error = NULL, staged_hash = ?, staged_size = ?, handed_at = ?, handed_path = ?, batch = ?, track_id = NULL, imported_at = NULL WHERE id = ?",
                    params![hash, size as i64, now_ms(), dest.to_string_lossy(), batch, id],
                )?;
                Ok(())
            })
        })();
        match one {
            Ok(()) => rep.handed.push(*id),
            Err(e) => rep.failed.push(json!({"item": id, "error": e.to_string()})),
        }
    }
    Ok(rep)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct BatchStatus {
    pub batch: Option<i64>,
    pub total: usize,
    /// Still in the hand-off folder, or gone from it but not seen in the library yet.
    pub waiting: usize,
    /// Of `waiting`: the file is still sitting in the hand-off folder (Music isn't running?).
    pub in_folder: usize,
    pub imported: usize,
    pub failed: usize,
    /// Imported tracks with no analysis left queued or running.
    pub analysed: usize,
    pub tracks: Vec<String>,
    pub playlists: Vec<String>,
    pub handed_at: Option<i64>,
}

/// The progress line of a hand-off batch ("12 added · analysing 4/12"). Default: the latest batch.
pub fn batch_status(c: &Connection, batch: Option<i64>) -> Result<BatchStatus> {
    let batch = match batch {
        Some(b) => Some(b),
        None => c.query_row("SELECT MAX(batch) FROM dl_items", [], |r| r.get::<_, Option<i64>>(0))?,
    };
    let Some(b) = batch else { return Ok(BatchStatus::default()) };
    let mut out = BatchStatus { batch: Some(b), ..Default::default() };
    let mut st = c.prepare_cached(
        "SELECT i.stage, i.handed_path, t.uid, i.handed_at, i.edit,
                (SELECT COUNT(*) FROM analysis_state a WHERE a.track_id = i.track_id AND a.status IN ('queued','running'))
         FROM dl_items i LEFT JOIN tracks t ON t.id = i.track_id WHERE i.batch = ?",
    )?;
    let mut rows = st.query([b])?;
    let mut playlists: Vec<String> = Vec::new();
    while let Some(r) = rows.next()? {
        out.total += 1;
        let stage: Option<String> = r.get(0)?;
        out.handed_at = out.handed_at.max(r.get(3)?);
        match stage.as_deref() {
            Some("handed") => {
                out.waiting += 1;
                if r.get::<_, Option<String>>(1)?.map(|p| Path::new(&p).exists()).unwrap_or(false) {
                    out.in_folder += 1;
                }
            }
            Some("imported") => {
                out.imported += 1;
                if let Some(uid) = r.get::<_, Option<String>>(2)? {
                    out.tracks.push(uid);
                }
                if r.get::<_, i64>(5)? == 0 {
                    out.analysed += 1;
                }
                if let Some(e) = r.get::<_, Option<String>>(4)?.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
                    for p in e.get("added_to").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                        if !playlists.iter().any(|x| x == p) {
                            playlists.push(p.to_string());
                        }
                    }
                }
            }
            _ => out.failed += 1,
        }
    }
    out.playlists = playlists;
    Ok(out)
}

/// The Summit playlist called `name` (made at the top level if there is none), with `track` appended unless
/// it is already in it.
fn add_to_named_playlist(c: &Connection, name: &str, track: i64) -> Result<()> {
    let id: Option<i64> = c.query_row("SELECT id FROM playlists WHERE kind = 'playlist' AND name = ? ORDER BY id LIMIT 1", [name], |r| r.get(0)).optional()?;
    let id = match id {
        Some(id) => id,
        None => library::create_playlist(c, name, "playlist", None, None)?,
    };
    if !library::playlist_track_ids(c, id)?.contains(&track) {
        library::add_to_playlist(c, id, &[track])?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Imported {
    pub item: i64,
    pub track_id: i64,
    pub track_uid: String,
    /// Where Music put the file (for the Apple Music playlist step).
    pub path: String,
    pub title: String,
    pub artist: String,
    pub playlists: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reconcile {
    /// Items that became library tracks in this call.
    pub imported: Vec<Imported>,
    pub status: BatchStatus,
    pub scanning: bool,
}

/// Look at every handed-off item: has Apple Music imported it? A file is recognised in the library by its
/// content hash + size (Music moves the file, it doesn't rewrite the audio); if Music did change the file, by
/// a strong title / artist / length match among tracks that appeared after the hand-off. New tracks go into
/// their Summit playlists and to the front of the analysis queue.
pub fn reconcile(core: &Core, scan: bool) -> Result<Reconcile> {
    struct Handed {
        id: i64,
        title: String,
        artist: String,
        duration_ms: Option<i64>,
        hash: Option<String>,
        size: Option<i64>,
        handed_at: i64,
        handed_path: String,
        edit: Value,
        default_playlists: Vec<String>,
    }
    let handed: Vec<Handed> = core.db.read(|c| {
        let mut st = c.prepare_cached(
            "SELECT id, title, artist, duration_ms, staged_hash, staged_size, COALESCE(handed_at, 0), COALESCE(handed_path, ''), edit FROM dl_items WHERE stage = 'handed'",
        )?;
        let mut v = st
            .query_map([], |r| {
                Ok(Handed {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    duration_ms: r.get(3)?,
                    hash: r.get(4)?,
                    size: r.get(5)?,
                    handed_at: r.get(6)?,
                    handed_path: r.get(7)?,
                    edit: r.get::<_, Option<String>>(8)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null),
                    default_playlists: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for h in &mut v {
            let mut st = c.prepare_cached(
                "SELECT s.service, s.name, s.playlist_name FROM dl_item_sources m JOIN dl_sources s ON s.id = m.source_id WHERE m.item_id = ? AND s.enabled = 1 ORDER BY s.id",
            )?;
            let names = st
                .query_map([h.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (service, name, pl) in names {
                let n = pl.unwrap_or_else(|| super::store::default_playlist_name(&service, &name));
                if !n.is_empty() && !h.default_playlists.contains(&n) {
                    h.default_playlists.push(n);
                }
            }
        }
        Ok(v)
    })?;

    let mut imported: Vec<Imported> = Vec::new();
    let mut unseen = false;
    for h in &handed {
        let folder = Path::new(&h.handed_path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        // "in the hand-off folder" is asked of the resolved path: the scan may spell the folder differently
        // (a symlinked volume, /var vs /private/var) than the hand-off did.
        let folder_c = Path::new(&folder).canonicalize().unwrap_or_else(|_| PathBuf::from(&folder));
        let waiting_there = |p: &str| Path::new(p).canonicalize().unwrap_or_else(|_| PathBuf::from(p)).starts_with(&folder_c);
        // 1. the same bytes, somewhere in the library that isn't the hand-off folder
        let mut hit: Option<(i64, String, String)> = match (&h.hash, h.size) {
            (Some(hash), Some(size)) => core.db.read(|c| {
                let mut st = c.prepare_cached(
                    "SELECT t.id, t.uid, f.path FROM files f JOIN tracks t ON t.id = f.track_id
                     WHERE f.content_hash = ?1 AND f.size = ?2 AND f.status = 'ok' ORDER BY f.first_seen_at DESC",
                )?;
                let rows = st.query_map(params![hash, size], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows.into_iter().find(|x| !waiting_there(&x.2)))
            })?,
            _ => None,
        };
        let gone = !Path::new(&h.handed_path).exists();
        // 2. Music changed the file on the way in: a track that appeared since, with the same name and length
        if hit.is_none() && gone {
            let (title, artist) = {
                let r = Row { id: h.id, title: h.title.clone(), artist: h.artist.clone(), album: None, stage: None, staged_path: None, edit: h.edit.clone() };
                let (t, a, _) = r.final_tags();
                (t, a)
            };
            let want = Meta { title, artist, remixer: None, duration_ms: h.duration_ms, isrc: None };
            hit = core.db.read(|c| {
                let mut st = c.prepare_cached(
                    "SELECT t.id, t.uid, f.path, COALESCE(t.title, ''), COALESCE(t.artist, ''), COALESCE(t.duration_ms, f.duration_ms) FROM files f JOIN tracks t ON t.id = f.track_id
                     WHERE f.status = 'ok' AND f.first_seen_at >= ?1
                       AND NOT EXISTS (SELECT 1 FROM dl_items i WHERE i.track_id = t.id)",
                )?;
                let mut rows = st.query(params![h.handed_at - 60_000])?;
                let mut best: Option<(f64, (i64, String, String))> = None;
                while let Some(r) = rows.next()? {
                    if waiting_there(&r.get::<_, String>(2)?) {
                        continue;
                    }
                    let local = Meta { title: r.get(3)?, artist: r.get(4)?, remixer: None, duration_ms: r.get(5)?, isrc: None };
                    if let Some(w) = matching::compare(&want, &local) {
                        if w.strong && best.as_ref().map(|b| w.confidence > b.0).unwrap_or(true) {
                            best = Some((w.confidence, (r.get(0)?, r.get(1)?, r.get(2)?)));
                        }
                    }
                }
                Ok(best.map(|b| b.1))
            })?;
        }
        // 3. Music refused it: the file is in "Not Added" next to where it was put
        if hit.is_none() && gone {
            let name = Path::new(&h.handed_path).file_name().map(|n| n.to_os_string());
            let refused = name.is_some()
                && walkdir::WalkDir::new(&folder).min_depth(2).max_depth(4).into_iter().filter_map(|e| e.ok()).any(|e| {
                    Some(e.file_name().to_os_string()) == name && e.path().components().any(|c| c.as_os_str().to_string_lossy().starts_with("Not Added"))
                });
            if refused {
                core.db.write(|c| {
                    c.execute(
                        "UPDATE dl_items SET stage = 'failed', stage_error = 'Apple Music could not add this file: it is in the “Not Added” folder inside “Automatically Add to Music”' WHERE id = ?",
                        [h.id],
                    )?;
                    Ok(())
                })?;
                continue;
            }
        }
        let Some((track_id, track_uid, path)) = hit else {
            unseen |= gone;
            continue;
        };
        let playlists: Vec<String> = match h.edit.get("playlists").and_then(Value::as_array) {
            Some(a) => a.iter().filter_map(Value::as_str).map(String::from).filter(|s| !s.trim().is_empty()).collect(),
            None => h.default_playlists.clone(),
        };
        let (title, artist) = core.db.write(|c| {
            for p in &playlists {
                add_to_named_playlist(c, p, track_id)?;
            }
            let mut edit = if h.edit.is_object() { h.edit.clone() } else { json!({}) };
            edit["added_to"] = json!(playlists);
            c.execute(
                "UPDATE dl_items SET stage = 'imported', stage_error = NULL, track_id = ?, imported_at = ?, edit = ? WHERE id = ?",
                params![track_id, now_ms(), edit.to_string(), h.id],
            )?;
            Ok(c.query_row("SELECT COALESCE(title, ''), COALESCE(artist, '') FROM tracks WHERE id = ?", [track_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?)
        })?;
        imported.push(Imported { item: h.id, track_id, track_uid, path, title, artist, playlists });
    }
    if !imported.is_empty() {
        let ids: Vec<i64> = imported.iter().map(|i| i.track_id).collect();
        core.analysis.enqueue(&ids, &[], NEW_TRACK_PRIORITY, false)?;
    }
    // A file left the hand-off folder but the library doesn't show it yet: look now rather than wait for the
    // folder watcher (in the background; the next call sees the result).
    let mut scanning = core.scanner.progress().running;
    if scan && unseen && !scanning {
        let s = core.scanner.clone();
        scanning = std::thread::Builder::new().name("summit-dl-scan".into()).spawn(move || {
            crate::jobs::utility_priority();
            drop(s.scan_all())
        }).is_ok();
    }
    let status = core.db.read(|c| batch_status(c, None))?;
    Ok(Reconcile { imported, status, scanning })
}
