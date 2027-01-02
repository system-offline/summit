//! JSON method dispatch: what the C ABI (`sc_call`) and any future phone API expose. One function, so adding a
//! method never changes the ABI. Every method takes a JSON object and returns JSON; errors are `Err(String)`.
//!
//! Tracks are addressed by `id` (integer, Mac-local) or `uid` (string, stable everywhere).

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::compat;
use crate::library::{self, ListQuery};
use crate::{Core, Error, Result};

fn arg<T: DeserializeOwned>(p: &Value, k: &str) -> Result<T> {
    serde_json::from_value(p.get(k).cloned().unwrap_or(Value::Null))
        .map_err(|e| Error::Msg(format!("{k}: {e}")))
}

fn opt<T: DeserializeOwned>(p: &Value, k: &str) -> Result<Option<T>> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| Error::Msg(format!("{k}: {e}"))),
    }
}

fn track_id(core: &Core, p: &Value) -> Result<i64> {
    if let Some(id) = p
        .get("id")
        .and_then(Value::as_i64)
        .or_else(|| p.get("track_id").and_then(Value::as_i64))
    {
        return Ok(id);
    }
    let uid: String = arg(p, "uid")?;
    core.db
        .read(|c| library::track_id_by_uid(c, &uid))?
        .ok_or_else(|| Error::Msg(format!("no track {uid}")))
}

/// The methods, for discovery (`methods`).
pub const METHODS: &[&str] = &[
    "status",
    "methods",
    "tracks.list",
    "tracks.get",
    "tracks.update",
    "tracks.hide",
    "tracks.like",
    "grid.list",
    "grid.set",
    "grid.activate",
    "grid.reset",
    "grid.lock",
    "grid.checks", // [onebar] beat1.rs
    "grid.answer",
    "grid.unanswer",
    "grid.truth",
    "key.list",
    "key.set",
    "key.activate",
    "key.reset",
    "key.lock",
    "cues.get",
    "cues.set",
    "cues.auto",
    "cues.accept",
    "cues.clear_auto",
    "segments.list",
    "lighting.sync_refs", // [dropsync]
    "analysis.run_now",
    "playlists.list",
    "playlists.create",
    "playlists.update",
    "playlists.delete",
    "playlists.tracks",
    "playlists.set_tracks",
    "playlists.add",
    "plays.record",
    "sets.save",
    "folders.list",
    "folders.add",
    "folders.remove",
    "scan.start",
    "scan.progress",
    "watch.start",
    "watch.stop",
    "analysis.enqueue",
    "analysis.status",
    "analysis.start",
    "analysis.stop",
    "analysis.pause",
    "shows.list",
    "shows.get",
    "shows.put",
    "shows.activate",
    "venues.get",
    "venues.put",
    "changes.since",
    "legacy.import",
    "db.backup",
    "db.backup.cancel",
    "db.trim_memory",
    "db.report",
    "settings.get",
    "settings.set",
    "analysis.queue_missing",
    "analysis.track",
    "analysis.failures",
    "app.library",
    "app.set_legacy",
    "app.playlists",
    "app.playlist.create",
    "app.playlist.update",
    "app.playlist.delete",
    "app.folders",
    "app.folder.create",
    "app.folder.update",
    "app.folder.delete",
    "app.like",
    "app.play",
    "app.track_info",
    "app.perform_track",
    "app.perform_sync_grid",
    "app.cues.get",
    "app.cues.put",
    "app.genres",
    "app.rename_region",
    "app.search",
    "shift.matches",
    // [library]
    "app.smart.preview",
    "app.smart.explain",
    "app.smart.fields",
    "app.pairs.all",
    "app.pairs.track",
    "app.pairs.put",
    "app.pairs.update",
    "app.pairs.delete",
    "app.pairs.status",
    "app.pairs.scan",
    // [downloads] see downloads::METHODS
    "downloads.delta",
    // [tagui] see tags::METHODS (tags.*)
];

pub fn call(core: &Core, method: &str, p: &Value) -> Result<Value> {
    let db = &core.db;
    Ok(match method {
        "methods" => json!(METHODS),
        "status" => {
            let counts = db.read(library::counts)?;
            json!({
                "schema": crate::db::schema_version(),
                "path": db.path().to_string_lossy(),
                "counts": counts,
                "scan": core.scanner.progress(),
                "watching": core.watching(),
                "analysis": core.analysis.status()?,
            })
        }

        // ---------------------------------------------------------------- tracks
        "tracks.list" => {
            let q: ListQuery = serde_json::from_value(p.clone()).unwrap_or_default();
            json!(db.read(|c| library::list_tracks(c, &q))?)
        }
        "tracks.get" => {
            // Unknown id/uid: null, not an error.
            let Ok(id) = track_id(core, p) else {
                return Ok(Value::Null);
            };
            let t = db.read(|c| library::track(c, id))?;
            let mut v = json!(t);
            if v.is_object() {
                v["cues"] = json!(db.read(|c| library::cues(c, id))?);
                let grids = db.read(|c| library::grids(c, id))?;
                v["played"] = json!(library::played_grid(&grids)); // [onebar] the grid decks play, and why
                v["grids"] = json!(grids);
                v["keys"] = json!(db.read(|c| library::keys(c, id))?);
                v["shows"] = json!(db.read(|c| library::shows(c, id))?);
            }
            v
        }
        "tracks.update" => {
            let id = track_id(core, p)?;
            let fields: serde_json::Map<String, Value> = arg(p, "fields")?;
            db.write(|c| library::update_track(c, id, &fields))?;
            json!(true)
        }
        "tracks.hide" => {
            let id = track_id(core, p)?;
            let h: bool = opt(p, "hidden")?.unwrap_or(true);
            db.write(|c| library::set_hidden(c, id, h))?;
            json!(true)
        }
        "tracks.like" => {
            let id = track_id(core, p)?;
            let liked: bool = opt(p, "liked")?.unwrap_or(true);
            db.write(|c| library::set_like(c, id, liked))?;
            json!(true)
        }

        // ---------------------------------------------------------------- grids and keys (manual editing)
        "grid.list" => {
            let id = track_id(core, p)?;
            json!(db.read(|c| library::grids(c, id))?)
        }
        "grid.set" => {
            // {id|uid, grid: {bpm, first_beat_ms, beats_per_bar?, markers?}, source?: "user"}
            let id = track_id(core, p)?;
            let g: library::Beatgrid = arg(p, "grid")?;
            let source: String = opt(p, "source")?.unwrap_or_else(|| "user".into());
            let (gid, active) = db.write(|c| library::put_grid(c, id, &source, &g))?;
            json!({"id": gid, "active": active})
        }
        "grid.activate" => {
            let id = track_id(core, p)?;
            let source: String = arg(p, "source")?;
            db.write(|c| library::activate_grid(c, id, &source))?;
            json!(true)
        }
        "grid.reset" => {
            let id = track_id(core, p)?;
            let discard: bool = opt(p, "discard_user")?.unwrap_or(false);
            db.write(|c| library::reset_grid(c, id, discard))?;
            json!(true)
        }
        "grid.lock" => {
            let id = track_id(core, p)?;
            let locked: bool = opt(p, "locked")?.unwrap_or(true);
            db.write(|c| library::set_grid_locked(c, id, locked))?;
            json!(true)
        }
        // [onebar] the Beat 1 checks (beat1.rs)
        "grid.checks" => db.read(|c| crate::beat1::checks(c, opt(p, "limit").ok().flatten().unwrap_or(50)))?,
        "grid.answer" => {
            let id = track_id(core, p)?;
            db.write(|c| crate::beat1::answer(c, id, p))?
        }
        "grid.unanswer" => {
            let id = track_id(core, p)?;
            db.write(|c| crate::beat1::unanswer(c, id))?
        }
        "grid.truth" => db.read(crate::beat1::truth)?,
        "key.list" => {
            let id = track_id(core, p)?;
            json!(db.read(|c| library::keys(c, id))?)
        }
        "key.set" => {
            let id = track_id(core, p)?;
            let key: String = arg(p, "key")?;
            let key = crate::scan::to_camelot(&key)
                .ok_or_else(|| Error::Msg(format!("not a key: {key}")))?;
            let source: String = opt(p, "source")?.unwrap_or_else(|| "user".into());
            let k = library::KeyResult {
                source: source.clone(),
                key,
                confidence: opt(p, "confidence")?,
                alternatives: None,
                analyzer_version: None,
                is_active: false,
            };
            json!({"active": db.write(|c| library::put_key(c, id, &source, &k))?})
        }
        "key.activate" => {
            let id = track_id(core, p)?;
            let source: String = arg(p, "source")?;
            db.write(|c| library::activate_key(c, id, &source))?;
            json!(true)
        }
        "key.reset" => {
            let id = track_id(core, p)?;
            let discard: bool = opt(p, "discard_user")?.unwrap_or(false);
            db.write(|c| library::reset_key(c, id, discard))?;
            json!(true)
        }
        "key.lock" => {
            let id = track_id(core, p)?;
            let locked: bool = opt(p, "locked")?.unwrap_or(true);
            db.write(|c| library::set_key_locked(c, id, locked))?;
            json!(true)
        }

        // ---------------------------------------------------------------- cues
        "cues.get" => {
            let id = track_id(core, p)?;
            json!(db.read(|c| library::cues(c, id))?)
        }
        "cues.set" => {
            let id = track_id(core, p)?;
            let cues: Vec<library::Cue> = arg(p, "cues")?;
            db.write(|c| library::set_cues(c, id, &cues))?;
            json!(true)
        }
        "cues.auto" => {
            // {id|uid}: (re)generate the track's auto cues now (the "structure" analyzer: sections + cues);
            // user cues are never touched. Returns the track's cues afterwards.
            let id = track_id(core, p)?;
            let ran = core.analysis.run_now(id, &["structure".to_string()])?;
            let failed: Option<String> = db.read(|c| {
                Ok(c.query_row(
                    "SELECT error FROM analysis_state WHERE track_id = ? AND kind = 'structure' AND status = 'failed'",
                    [id],
                    |r| r.get(0),
                )
                .ok())
            })?;
            if let Some(e) = failed {
                return Err(Error::Msg(format!("auto cues: {e}")));
            }
            json!({"ran": ran, "cues": db.read(|c| library::cues(c, id))?})
        }
        "cues.accept" => {
            // {id|uid, ids?: [cue id]}: auto cues become the user's.
            let id = track_id(core, p)?;
            let ids: Option<Vec<i64>> = opt(p, "ids")?;
            json!({"accepted": db.write(|c| library::accept_auto_cues(c, id, ids.as_deref()))?})
        }
        "cues.clear_auto" => {
            let id = track_id(core, p)?;
            let ids: Option<Vec<i64>> = opt(p, "ids")?;
            json!({"cleared": db.write(|c| library::clear_auto_cues(c, id, ids.as_deref()))?})
        }
        // [dropsync] {uids: [uid]} → {uid: {grid, analysis_drops, cues}} (dropsync.rs)
        "lighting.sync_refs" => {
            let uids: Vec<String> = arg(p, "uids")?;
            db.read(|c| crate::dropsync::sync_refs(c, &uids))?
        }
        "segments.list" => {
            let id = track_id(core, p)?;
            json!(db.read(|c| library::segments(c, id))?)
        }

        // ---------------------------------------------------------------- playlists
        "playlists.list" => json!(db.read(library::playlists)?),
        "playlists.create" => {
            let name: String = arg(p, "name")?;
            let kind: String = opt(p, "kind")?.unwrap_or_else(|| "playlist".into());
            let parent: Option<i64> = opt(p, "parent_id")?;
            let smart: Option<Value> = opt(p, "smart")?;
            json!({"id": db.write(|c| library::create_playlist(c, &name, &kind, parent, smart.as_ref()))?})
        }
        "playlists.update" => {
            let id: i64 = arg(p, "id")?;
            let name: Option<String> = opt(p, "name")?;
            let parent: Option<Option<i64>> = if p.get("parent_id").is_some() {
                Some(opt(p, "parent_id")?)
            } else {
                None
            };
            let pos: Option<f64> = opt(p, "position")?;
            let ver: Option<i64> = opt(p, "version")?;
            json!({"version": db.write(|c| library::update_playlist(c, id, name.as_deref(), parent, pos, ver))?})
        }
        "playlists.delete" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| library::delete_playlist(c, id))?;
            json!(true)
        }
        "playlists.tracks" => {
            let q = ListQuery {
                playlist_id: Some(arg(p, "id")?),
                include_missing: true,
                ..Default::default()
            };
            json!(db.read(|c| library::list_tracks(c, &q))?)
        }
        "playlists.set_tracks" => {
            let id: i64 = arg(p, "id")?;
            let tracks: Vec<i64> = arg(p, "tracks")?;
            db.write(|c| library::set_playlist_tracks(c, id, &tracks))?;
            json!(true)
        }
        "playlists.add" => {
            let id: i64 = arg(p, "id")?;
            let tracks: Vec<i64> = arg(p, "tracks")?;
            db.write(|c| library::add_to_playlist(c, id, &tracks))?;
            json!(true)
        }
        // [rec] a recorded set + tracklist: {kind?, name?, started_at, ended_at?, notes?, plays:[{uid, at, secs, deck?}]}
        "sets.save" => {
            let kind: String = opt(p, "kind")?.unwrap_or_else(|| "set".into());
            let name: Option<String> = opt(p, "name")?;
            let notes: Option<String> = opt(p, "notes")?;
            let started: i64 = arg(p, "started_at")?;
            let ended: Option<i64> = opt(p, "ended_at")?;
            let plays: Vec<library::SetPlay> = opt(p, "plays")?.unwrap_or_default();
            let (id, n) = db.write(|c| library::save_set(c, &kind, name.as_deref(), started, ended, notes.as_deref(), &plays))?;
            json!({"id": id, "plays": n})
        }
        "plays.record" => {
            let id = track_id(core, p)?;
            let secs: f64 = opt(p, "secs")?.unwrap_or(0.0);
            let client: String = opt(p, "client")?.unwrap_or_else(|| "mac".into());
            let context: String = opt(p, "context")?.unwrap_or_else(|| "listen".into());
            json!({"id": db.write(|c| library::record_play(c, id, secs, &client, &context, opt(p, "set_id")?, opt(p, "deck")?))?})
        }

        // ---------------------------------------------------------------- library sources
        "folders.list" => json!(db.read(library::watch_folders)?),
        "folders.add" => {
            let path: String = arg(p, "path")?;
            json!({"id": db.write(|c| library::add_watch_folder(c, &path))?})
        }
        "folders.remove" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| library::remove_watch_folder(c, id))?;
            json!(true)
        }
        "scan.start" => {
            // Runs in the background; poll scan.progress. {folder_id?}
            let folder: Option<i64> = opt(p, "folder_id")?;
            let force: bool = opt(p, "force")?.unwrap_or(false);
            let s = core.scanner.clone();
            std::thread::Builder::new()
                .name("summit-core-scan".into())
                .spawn(move || {
                    crate::jobs::utility_priority();
                    let r = match folder {
                        Some(f) => s.scan_folder_with(f, force),
                        None => s.scan_all_with(force),
                    };
                    if let Ok(r) = r {
                        s.follow_up(&r);
                    }
                })
                .map_err(|e| Error::Msg(e.to_string()))?;
            json!(true)
        }
        "scan.progress" => json!(core.scanner.progress()),
        "watch.start" => {
            core.start_watching()?;
            json!(true)
        }
        "watch.stop" => {
            core.stop_watching();
            json!(true)
        }

        // ---------------------------------------------------------------- analysis
        "analysis.enqueue" => {
            let tracks: Vec<i64> = opt(p, "tracks")?.unwrap_or_default();
            let kinds: Vec<String> = opt(p, "kinds")?.unwrap_or_default();
            let prio: i64 = opt(p, "priority")?.unwrap_or(0);
            let force: bool = opt(p, "force")?.unwrap_or(false);
            json!({"queued": core.analysis.enqueue(&tracks, &kinds, prio, force)?})
        }
        "analysis.status" => json!(core.analysis.status()?),
        "analysis.run_now" => {
            // {id|uid, kinds?}: analyse one track now on the calling thread (forced).
            let id = track_id(core, p)?;
            let kinds: Vec<String> = opt(p, "kinds")?.unwrap_or_default();
            json!({"ran": core.analysis.run_now(id, &kinds)?})
        }
        "analysis.start" => {
            let n: usize = opt(p, "workers")?.unwrap_or(2);
            core.analysis.start(n);
            json!(true)
        }
        "analysis.stop" => {
            core.analysis.stop();
            json!(true)
        }
        // [crashproof] {on, reason?}: hold the workers while a deck plays (the app sends it on play / stop)
        "analysis.pause" => {
            let on: bool = opt(p, "on")?.unwrap_or(true);
            let reason: Option<String> = opt(p, "reason")?;
            core.analysis.set_paused(on, reason);
            json!(true)
        }

        // ---------------------------------------------------------------- lighting
        "shows.list" => {
            let id = track_id(core, p)?;
            json!(db.read(|c| library::shows(c, id))?)
        }
        "shows.get" => {
            let id = track_id(core, p)?;
            let sid: Option<i64> = opt(p, "show_id")?;
            db.read(|c| library::show_data(c, id, sid))?
                .unwrap_or(Value::Null)
        }
        "shows.put" => {
            let id = track_id(core, p)?;
            let s: library::NewShow = arg(p, "show")?;
            json!({"id": db.write(|c| library::put_show(c, id, &s))?})
        }
        "shows.activate" => {
            let sid: i64 = arg(p, "show_id")?;
            db.write(|c| library::activate_show(c, sid))?;
            json!(true)
        }
        "venues.get" => json!(db.read(|c| library::venue(c, opt(p, "id")?))?),
        "venues.put" => {
            let v: library::VenueDoc = arg(p, "venue")?;
            json!({"id": db.write(|c| library::put_venue(c, &v))?})
        }

        // ---------------------------------------------------------------- sync
        "changes.since" => {
            let cursor: i64 = opt(p, "cursor")?.unwrap_or(0);
            let limit: i64 = opt(p, "limit")?.unwrap_or(5000);
            let (rows, next) = db.read(|c| library::changes_since(c, cursor, limit))?;
            json!({"changes": rows, "cursor": next})
        }

        // ---------------------------------------------------------------- migration
        "legacy.import" => {
            // {source: path to a COPY of the legacy summit.db, library_root?, shows_dir?}
            let src: String = arg(p, "source")?;
            let opts = crate::legacy::ImportOptions {
                library_root: opt(p, "library_root")?,
                shows_dir: opt::<String>(p, "shows_dir")?.map(Into::into),
            };
            json!(crate::legacy::import(
                db,
                std::path::Path::new(&src),
                &opts
            )?)
        }
        // ---------------------------------------------------------------- database upkeep
        "db.backup" => {
            // {path, seq?}: a consistent copy (VACUUM INTO) at path, which must not exist yet.
            // seq > 0 tags an automatic backup so db.backup.cancel(seq) can abort it race-free.
            let path: String = arg(p, "path")?;
            let seq: u64 = opt(p, "seq")?.unwrap_or(0);
            db.backup_to_seq(std::path::Path::new(&path), seq)?;
            json!(true)
        }
        "db.backup.cancel" => {
            // {seq?}: abort active automatic backup(s) with handle seq <= seq (ADR-0013/0014).
            let seq: u64 = opt(p, "seq")?.unwrap_or(0);
            json!({ "cancelled": db.cancel_backup_up_to(seq) })
        }
        "db.trim_memory" => {
            db.trim_memory()?;
            json!(true)
        }
        "db.report" => db.read(compat::report)?,
        "settings.get" => {
            let k: String = arg(p, "key")?;
            db.read(|c| compat::setting(c, &k))?
        }
        "settings.set" => {
            let k: String = arg(p, "key")?;
            let v = p.get("value").cloned().unwrap_or(Value::Null);
            db.write(|c| compat::set_setting(c, &k, &v))?;
            json!(true)
        }
        "analysis.queue_missing" => {
            // {kinds?}: queue what tracks don't have yet (low priority); loudness only where none was imported.
            let kinds: Vec<String> = opt(p, "kinds")?.unwrap_or_else(|| {
                compat::MISSING_KINDS.iter().map(|s| s.to_string()).collect()
            });
            let k: Vec<&str> = kinds.iter().map(String::as_str).collect();
            let n = db.write(|c| compat::queue_missing_analysis(c, &k))?;
            core.analysis.notify();
            json!({"queued": n})
        }
        "analysis.failures" => {
            let n: i64 = opt(p, "limit")?.unwrap_or(200);
            json!(db.read(|c| compat::analysis_failures(c, n))?)
        }
        "analysis.track" => {
            let uid: String = arg(p, "uid")?;
            db.read(|c| compat::track_analysis(c, &uid))?
        }

        // ---------------------------------------------------------------- the Python service's shapes (compat.rs)
        // [shift-match] tracks that fit the reference key when played at its tempo with keylock off (shift.rs).
        "shift.matches" => db.read(|c| crate::shift::query(c, p))?,
        "app.library" => {
            // {rb_playlists?, rekordbox?}: the helper's rekordbox parts, passed through.
            let rb = p.get("rb_playlists").cloned().unwrap_or(Value::Null);
            let st = p.get("rekordbox").cloned().unwrap_or(Value::Null);
            db.read(|c| compat::library(c, rb, st))?
        }
        "app.set_legacy" => {
            let id: i64 = arg(p, "id")?;
            let legacy: i64 = arg(p, "legacy")?;
            db.write(|c| compat::set_legacy(c, id, legacy))?;
            json!(true)
        }
        "app.playlists" => json!(db.read(compat::playlists)?),
        "app.playlist.create" => db.write(|c| compat::create_playlist(c, p))?,
        "app.playlist.update" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| compat::update_playlist(c, id, p))?
        }
        "app.playlist.delete" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| compat::delete_playlist(c, id))?
        }
        "app.folders" => json!(db.read(compat::folders)?),
        "app.folder.create" => db.write(|c| compat::create_folder(c, p))?,
        "app.folder.update" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| compat::update_folder(c, id, p))?
        }
        "app.folder.delete" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| compat::delete_folder(c, id))?
        }
        "app.like" => db.write(|c| compat::like(c, p))?,
        "app.play" => db.write(|c| compat::play(c, p))?,
        "app.track_info" => {
            let uid: String = arg(p, "id")?;
            db.read(|c| compat::track_info(c, &uid))?
        }
        "app.perform_track" => {
            let uid: String = arg(p, "id")?;
            let mut v = db.read(|c| compat::perform_track_db_only(c, &uid))?;
            let path = v["path"].as_str().unwrap_or_default();
            let exists = !path.is_empty() && std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false);
            v["exists"] = json!(exists);
            v
        }
        "app.perform_sync_grid" => {
            // [sync] {id, mode: "static"|"dynamic"|null}
            let uid: String = arg(p, "id")?;
            let mode = p.get("mode").and_then(Value::as_str).map(String::from);
            db.write(|c| compat::set_perform_sync_grid(c, &uid, mode.as_deref()))?
        }
        "app.cues.get" => {
            let uid: String = arg(p, "id")?;
            db.read(|c| compat::perform_cues(c, &uid))?
        }
        "app.cues.put" => {
            let uid: String = arg(p, "id")?;
            db.write(|c| compat::put_perform_cues(c, &uid, p))?
        }
        "app.genres" => db.read(compat::genres)?,
        "app.rename_region" => db.write(|c| compat::rename_region(c, p))?,
        "app.search" => {
            let q: String = arg(p, "q")?;
            let n: i64 = opt(p, "n")?.unwrap_or(200);
            json!(db.read(|c| compat::search(c, &q, n))?)
        }
        // [library] smart playlist rules and "mixes well with" pairs ---------------------------------------
        "app.smart.preview" => {
            let rules = p.get("rules").cloned().unwrap_or(Value::Null);
            let t = std::time::Instant::now();
            let ids = db.read(|c| crate::smart::evaluate_uids(c, &rules, &crate::smart::Ctx::default()))?;
            json!({"count": ids.len(), "ids": ids, "ms": (t.elapsed().as_secs_f64() * 1e5).round() / 100.0})
        }
        "app.smart.explain" => {
            let rules = p.get("rules").cloned().unwrap_or(Value::Null);
            let id = track_id(core, &json!({"uid": arg::<String>(p, "id")?}))?;
            json!({"hits": db.read(|c| crate::smart::explain(c, &rules, id, &crate::smart::Ctx::default()))?})
        }
        "app.smart.fields" => db.read(crate::smart::fields)?,
        "app.pairs.all" => {
            let (pairs, sug) = db.read(|c| Ok((crate::pairs::confirmed(c)?, crate::pairs::suggestions(c)?)))?;
            json!({"pairs": pairs, "suggestions": sug})
        }
        "app.pairs.track" => {
            let id = track_id(core, &json!({"uid": arg::<String>(p, "id")?}))?;
            json!(db.read(|c| crate::pairs::for_track(c, id))?)
        }
        "app.pairs.put" => {
            let a = track_id(core, &json!({"uid": arg::<String>(p, "from")?}))?;
            let b = track_id(core, &json!({"uid": arg::<String>(p, "to")?}))?;
            let inp: crate::pairs::PairIn = serde_json::from_value(p.clone()).map_err(|e| Error::Msg(format!("400: {e}")))?;
            json!(db.write(|c| crate::pairs::put(c, a, b, &inp))?)
        }
        "app.pairs.update" => {
            let id: i64 = arg(p, "pair")?;
            json!(db.write(|c| crate::pairs::update(c, id, p))?)
        }
        "app.pairs.delete" => {
            let id: i64 = arg(p, "pair")?;
            json!(db.write(|c| crate::pairs::delete(c, id))?)
        }
        "app.pairs.status" => {
            let id: i64 = arg(p, "pair")?;
            let st: String = arg(p, "status")?;
            json!(db.write(|c| crate::pairs::set_status(c, id, &st))?)
        }
        "app.pairs.scan" => {
            let added = db.write(|c| crate::pairs::suggest_from_history(c))?;
            json!({"added": added, "suggestions": db.read(crate::pairs::suggestions)?})
        }
        // [downloads] the Downloads page: lists vs the library, staging, hand-off (downloads/mod.rs)
        m if m.starts_with("downloads.") => crate::downloads::call(core, m, p)?,
        // [tagui] tags (tags.rs)
        m if m.starts_with("tags.") => crate::tags::call(core, m, p)?,
        other => return Err(Error::Msg(format!("unknown method {other}"))),
    })
}

/// `call` with string in / string out: `{"ok": result}` or `{"error": "message"}`.
pub fn call_json(core: &Core, method: &str, params: &str) -> String {
    let p: Value = if params.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(params) {
            Ok(v) => v,
            Err(e) => return json!({"error": format!("params: {e}")}).to_string(),
        }
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(core, method, &p))) {
        Ok(Ok(v)) => json!({"ok": v}).to_string(),
        Ok(Err(e)) => json!({"error": e.to_string()}).to_string(),
        Err(_) => json!({"error": format!("{method}: internal panic")}).to_string(),
    }
}
