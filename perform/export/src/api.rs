//! JSON methods for the app (`sc_call "export.*"` through perform_ffi). One export runs at a time, on a background
//! thread; the UI polls `export.progress`.
//!
//! - `export.methods`
//! - `export.playlists` → the tree with counts and the `export` flag (default selection).
//! - `export.volumes` → mounted removable volumes: name, path, Summit stick / foreign rekordbox library, and whether
//!   the music library is on it (`holds_library`: never a target).
//! - `export.targets` → remembered targets (`export_targets`) with their last run.
//! - `export.plan {target, playlists?, options?}` → dry run: what would change, per-track reasons.
//! - `export.start {target, playlists?, options?}` → starts; `export.progress` → Progress; `export.cancel`.
//! - `export.why {playlists? | tracks?}` → per-track issues, grid source, MP3 timing, file state.
//!
//! - `export.grids.*` → rekordbox's beat grids from its collection export (`rbgrid.rs`).
//!
//! `target`: `{"kind": "device_usb", "location": "/Volumes/NAME"}` or `{"kind": "rekordbox_xml", "location":
//! "/path/file.xml"}`. `options`: `usb::UsbOptions` (device_library, one_library, replace_foreign, mp3_adjust_ms,
//! reference_xml, device_name, verify, replace_xml: without it a file that is there is never replaced).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use summit_core::db::now_ms;
use summit_core::keepout::Protected;
use summit_core::Db;

use crate::model::{self, Selection};
use crate::usb::{self, Progress, UsbOptions};

pub const METHODS: &[&str] = &[
    "export.methods",
    "export.playlists",
    "export.volumes",
    "export.targets",
    "export.plan",
    "export.start",
    "export.progress",
    "export.cancel",
    "export.why",
    "export.grids.preview",
    "export.grids.start",
    "export.grids.undo",
    "export.grids.state",
];

struct Job {
    prog: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    target: Value,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

pub fn handles(method: &str) -> bool {
    method.starts_with("export.")
}

fn selection(p: &Value) -> Selection {
    let ids = |k: &str| p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    Selection { playlists: ids("playlists"), tracks: ids("tracks") }
}

fn options(p: &Value) -> Result<UsbOptions, String> {
    match p.get("options") {
        Some(o) => serde_json::from_value(o.clone()).map_err(|e| format!("options: {e}")),
        None => Ok(UsbOptions::default()),
    }
}

fn target(p: &Value) -> Result<(String, PathBuf), String> {
    let t = p.get("target").ok_or("target required")?;
    let kind = t.get("kind").and_then(Value::as_str).ok_or("target.kind required")?.to_string();
    let loc = t.get("location").and_then(Value::as_str).ok_or("target.location required")?;
    if kind != "device_usb" && kind != "rekordbox_xml" {
        return Err(format!("unknown target kind {kind}"));
    }
    Ok((kind, PathBuf::from(loc)))
}

/// A rekordbox XML goes anywhere the user picks, except into rekordbox's own folders or the music library.
pub fn check_xml_path(p: &Path, protected: &Protected) -> Result<(), String> {
    let s = p.to_string_lossy();
    if !s.to_lowercase().ends_with(".xml") {
        return Err("the file name must end in .xml".into());
    }
    let home = std::env::var("HOME").unwrap_or_default();
    for bad in ["Library/Pioneer", "Library/Application Support/Pioneer", "Music/Music", "Music/iTunes"] {
        if !home.is_empty() && p.starts_with(format!("{home}/{bad}")) {
            return Err(format!("refusing to write inside ~/{bad}"));
        }
    }
    if !p.parent().map(Path::is_dir).unwrap_or(false) {
        return Err("the folder does not exist".into());
    }
    if std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("that file is a link: pick the real one".into());
    }
    if is_music_library(p)? {
        return Err("that file is a Music / iTunes library: Summit never writes over it. Pick another name.".into());
    }
    protected.check_file(p)
}

/// Is there a file, and is it a property list (the form of iTunes Library.xml)? A rekordbox XML never is one.
fn is_music_library(p: &Path) -> Result<bool, String> {
    use std::io::Read;
    let mut head = vec![];
    match std::fs::File::open(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        f => f.and_then(|f| f.take(64 << 10).read_to_end(&mut head)).map_err(|e| format!("can't tell what the file there is: {e}"))?,
    };
    head.retain(|b| *b != 0); // UTF-16
    let head = String::from_utf8_lossy(&head).to_lowercase();
    Ok(head.contains("<plist") || head.contains("propertylist") || head.contains("bplist0"))
}

pub fn call_json(db: &Arc<Db>, method: &str, params: &str) -> String {
    let p: Value = if params.trim().is_empty() { json!({}) } else {
        match serde_json::from_str(params) {
            Ok(v) => v,
            Err(e) => return json!({"error": format!("params: {e}")}).to_string(),
        }
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(db, method, &p))) {
        Ok(Ok(v)) => json!({"ok": v}).to_string(),
        Ok(Err(e)) => json!({"error": e}).to_string(),
        Err(_) => json!({"error": format!("{method}: internal panic")}).to_string(),
    }
}

pub fn call(db: &Arc<Db>, method: &str, p: &Value) -> Result<Value, String> {
    Ok(match method {
        "export.methods" => json!(METHODS),
        "export.playlists" => db.read(playlists).map_err(|e| e.to_string())?,
        "export.volumes" => volumes(&protected(db)?),
        "export.targets" => db.read(targets).map_err(|e| e.to_string())?,
        "export.why" => {
            let sel = selection(p);
            let mut lib = db.read(|c| model::load(c, &sel)).map_err(|e| e.to_string())?;
            let o = options(p)?;
            let refs = reference(&o)?;
            model::prepare(&mut lib, &refs, o.mp3_adjust_ms);
            let tracks: Vec<Value> = lib
                .tracks
                .iter()
                .map(|t| {
                    json!({
                        "id": t.id, "uid": t.uid, "title": t.display_title(), "artist": t.artist,
                        "path": t.path, "file_ok": t.file_ok, "format": t.format, "bpm": t.bpm, "key": t.key,
                        "grid": t.grid.as_ref().map(|g| json!({"source": g.source, "imported_from": g.imported_from, "bpm": g.bpm, "first_beat_ms": g.first_beat_ms, "dynamic": !g.markers.is_empty()})),
                        "cues": t.cues.len(),
                        "analysis": t.analysis,
                        "timing": t.timing,
                        "issues": model::issues(t),
                    })
                })
                .collect();
            json!({"tracks": tracks, "playlists": lib.nodes.iter().filter(|n| !n.folder).count()})
        }
        "export.plan" => {
            let (kind, loc) = target(p)?;
            let sel = selection(p);
            if kind == "device_usb" {
                let o = UsbOptions { dry_run: true, ..options(p)? };
                let r = usb::export(db, &sel, &loc, &o, Arc::new(Mutex::new(Progress::default())), Arc::new(AtomicBool::new(false)))?;
                json!({"report": r, "foreign": usb::foreign_export(&loc), "summit_stick": usb::read_manifest(&loc).is_some()})
            } else {
                check_xml_path(&loc, &protected(db)?)?;
                let mut lib = db.read(|c| model::load(c, &sel)).map_err(|e| e.to_string())?;
                let o = options(p)?;
                model::prepare(&mut lib, &reference(&o)?, o.mp3_adjust_ms);
                let changes: Vec<Value> = lib.tracks.iter().map(|t| json!({"uid": t.uid, "title": t.display_title(), "what": if t.path.is_some() && t.file_ok { "added" } else { "skipped" }, "reasons": model::issues(t).iter().map(|i| i.code.clone()).collect::<Vec<_>>()})).collect();
                json!({"report": {"target": loc, "dry_run": true, "tracks": lib.tracks.len(), "playlists": lib.nodes.iter().filter(|n| !n.folder).count(), "changes": changes}, "exists": loc.exists()})
            }
        }
        "export.start" => start(db, p)?,
        "export.progress" => {
            let j = JOB.lock().unwrap();
            match &*j {
                Some(job) => json!({"running": !job.prog.lock().unwrap().finished, "target": job.target, "progress": *job.prog.lock().unwrap()}),
                None => json!({"running": false}),
            }
        }
        "export.cancel" => {
            if let Some(j) = &*JOB.lock().unwrap() {
                j.cancel.store(true, Ordering::Relaxed);
            }
            json!(true)
        }
        m if m.starts_with("export.grids.") => crate::rbgrid::call(db, m, p)?,
        _ => return Err(format!("unknown method {method}")),
    })
}

fn reference(o: &UsbOptions) -> Result<std::collections::HashMap<String, crate::mp3::ReferenceGrid>, String> {
    match &o.reference_xml {
        Some(p) if Path::new(p).is_file() => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            Ok(crate::xml::reference_grids(&crate::xml::read(&text)?))
        }
        _ => Ok(Default::default()),
    }
}

fn playlists(c: &Connection) -> summit_core::Result<Value> {
    let flagged: std::collections::HashSet<i64> =
        c.prepare("SELECT id FROM playlists WHERE export = 1")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    // (the library's own list: tree order, smart playlists counted by what they match now)
    let v: Vec<Value> = summit_core::library::playlists(c)?
        .iter()
        .map(|n| json!({"id": n.id, "parent_id": n.parent_id, "kind": n.kind, "name": n.name, "export": flagged.contains(&n.id), "count": n.count}))
        .collect();
    Ok(json!(v))
}

fn targets(c: &Connection) -> summit_core::Result<Value> {
    let mut st = c.prepare(
        "SELECT t.id, t.kind, t.name, t.location, t.volume_uuid, t.settings, t.last_export_at,
                (SELECT json_object('status', r.status, 'started_at', r.started_at, 'finished_at', r.finished_at, 'stats', json(r.stats), 'error', r.error)
                   FROM export_runs r WHERE r.target_id = t.id ORDER BY r.id DESC LIMIT 1)
         FROM export_targets t ORDER BY t.last_export_at DESC NULLS LAST",
    )?;
    let v: Vec<Value> = st
        .query_map([], |r| {
            let parse = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Value>(&s).ok());
            Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "location": r.get::<_, Option<String>>(3)?,
                      "volume_uuid": r.get::<_, Option<String>>(4)?, "settings": parse(r.get(5)?), "last_export_at": r.get::<_, Option<i64>>(6)?, "last_run": parse(r.get(7)?)}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!(v))
}

/// `diskutil info` (read-only) for the volume UUID, so a stick is recognised under another mount name.
fn volume_uuid(path: &Path) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/diskutil").arg("info").arg(path).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines().find_map(|l| l.trim().strip_prefix("Volume UUID:").map(|u| u.trim().to_string())).filter(|u| !u.is_empty())
}

/// Where nothing may be written: the music library's folders.
fn protected(db: &Db) -> Result<Protected, String> {
    Protected::load(db, &[]).map_err(|e| e.to_string())
}

fn volumes(protected: &Protected) -> Value {
    use std::os::unix::fs::MetadataExt;
    let root_dev = std::fs::metadata("/").map(|m| m.dev()).ok();
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = std::fs::metadata(&p) else { continue };
            if !md.is_dir() || Some(md.dev()) == root_dev {
                continue; // the startup disk
            }
            let name = e.file_name().to_string_lossy().into_owned();
            v.push(json!({
                "name": name, "path": p,
                "summit_stick": usb::read_manifest(&p).is_some(),
                "foreign_rekordbox": usb::foreign_export(&p),
                "holds_library": protected.library_at(&p).is_some(),
                "uuid": volume_uuid(&p),
            }));
        }
    }
    json!(v)
}

fn remember_target(c: &Connection, kind: &str, loc: &Path, uuid: Option<&str>, settings: &Value) -> summit_core::Result<i64> {
    let loc_s = loc.to_string_lossy();
    let existing: Option<i64> = match uuid {
        Some(u) => c.query_row("SELECT id FROM export_targets WHERE kind = ? AND volume_uuid = ?", params![kind, u], |r| r.get(0)).optional()?,
        None => c.query_row("SELECT id FROM export_targets WHERE kind = ? AND location = ?", params![kind, loc_s], |r| r.get(0)).optional()?,
    };
    let name = loc.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| loc_s.to_string());
    Ok(match existing {
        Some(id) => {
            c.execute("UPDATE export_targets SET name = ?, location = ?, settings = ? WHERE id = ?", params![name, loc_s, settings.to_string(), id])?;
            id
        }
        None => {
            c.execute("INSERT INTO export_targets (kind, name, location, volume_uuid, settings) VALUES (?,?,?,?,?)", params![kind, name, loc_s, uuid, settings.to_string()])?;
            c.last_insert_rowid()
        }
    })
}

const XML_THERE: &str = "xml_exists: there is a file with this name already, and nobody said to replace it";

fn start(db: &Arc<Db>, p: &Value) -> Result<Value, String> {
    let (kind, loc) = target(p)?;
    let sel = selection(p);
    let opts = UsbOptions { dry_run: false, ..options(p)? };
    if kind == "rekordbox_xml" {
        check_xml_path(&loc, &protected(db)?)?;
        if crate::own::there(&loc) && !opts.replace_xml {
            return Err(XML_THERE.into());
        }
    } else {
        usb::open_target(&loc, &protected(db)?)?;
    }
    let mut guard = JOB.lock().unwrap();
    if let Some(j) = &*guard {
        if !j.prog.lock().unwrap().finished {
            return Err("an export is already running".into());
        }
    }
    let uuid = if kind == "device_usb" { volume_uuid(&loc) } else { None };
    let settings = json!({"playlists": sel.playlists, "tracks": sel.tracks, "options": opts});
    let (target_id, run_id) = db
        .write(|c| {
            let t = remember_target(c, &kind, &loc, uuid.as_deref(), &settings)?;
            c.execute("INSERT INTO export_runs (target_id, started_at, status) VALUES (?, ?, 'running')", params![t, now_ms()])?;
            Ok((t, c.last_insert_rowid()))
        })
        .map_err(|e| e.to_string())?;
    let prog = Arc::new(Mutex::new(Progress { phase: "starting".into(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    *guard = Some(Job { prog: prog.clone(), cancel: cancel.clone(), target: json!({"kind": kind, "location": loc, "id": target_id}) });
    drop(guard);
    let db = db.clone();
    std::thread::Builder::new()
        .name("summit-export".into())
        .spawn(move || {
            let res: Result<(usb::Report, Vec<(i64, String, String)>), String> = if kind == "device_usb" {
                usb::export(&db, &sel, &loc, &opts, prog.clone(), cancel).map(|r| {
                    let m = usb::read_manifest(&loc).unwrap_or_default();
                    let items = db
                        .read(|c| {
                            let mut v = vec![];
                            for (uid, mt) in &m.tracks {
                                if let Some(id) = c.query_row("SELECT id FROM tracks WHERE uid = ?", [uid], |r| r.get::<_, i64>(0)).optional()? {
                                    v.push((id, mt.usb_path.clone(), mt.digest.clone()));
                                }
                            }
                            Ok(v)
                        })
                        .unwrap_or_default();
                    (r, items)
                })
            } else {
                xml_export(&db, &sel, &loc, &opts, &prog)
            };
            let now = now_ms();
            let _ = db.write(|c| {
                match &res {
                    Ok((r, items)) => {
                        let mut stats = serde_json::to_value(r).unwrap_or(json!({}));
                        if let Some(o) = stats.as_object_mut() {
                            o.remove("changes"); // the run history keeps counts; the UI has the full list from progress
                        }
                        c.execute("UPDATE export_runs SET finished_at = ?, status = 'done', stats = ? WHERE id = ?", params![now, stats.to_string(), run_id])?;
                        c.execute("UPDATE export_targets SET last_export_at = ? WHERE id = ?", params![now, target_id])?;
                        c.execute("DELETE FROM export_items WHERE target_id = ?", [target_id])?;
                        for (tid, path, hash) in items {
                            c.execute(
                                "INSERT OR REPLACE INTO export_items (target_id, track_id, remote_path, exported_hash, exported_at) VALUES (?,?,?,?,?)",
                                params![target_id, tid, path, hash, now],
                            )?;
                        }
                    }
                    Err(e) => {
                        c.execute("UPDATE export_runs SET finished_at = ?, status = 'failed', error = ? WHERE id = ?", params![now, e, run_id])?;
                    }
                }
                Ok(())
            });
            let mut pg = prog.lock().unwrap();
            pg.finished = true;
            pg.phase = if res.is_ok() { "done".into() } else { "failed".into() };
            match res {
                Ok((r, _)) => pg.report = Some(r),
                Err(e) => pg.error = Some(e),
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(json!({"run_id": run_id, "target_id": target_id}))
}

fn xml_export(db: &Db, sel: &Selection, loc: &Path, opts: &UsbOptions, prog: &Mutex<Progress>) -> Result<(usb::Report, Vec<(i64, String, String)>), String> {
    let t0 = std::time::Instant::now();
    prog.lock().unwrap().phase = "reading".into();
    let mut lib = db.read(|c| model::load(c, sel)).map_err(|e| e.to_string())?;
    model::prepare(&mut lib, &reference(opts)?, opts.mp3_adjust_ms);
    prog.lock().unwrap().phase = "writing".into();
    let text = crate::xml::write(&lib);
    let mut id = [0u8; 8];
    getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
    let tmp = loc.with_file_name(format!(".summit-{:016x}.part", u64::from_ne_bytes(id)));
    let write = || -> Result<(), String> {
        use std::io::Write;
        let e = |e: std::io::Error| e.to_string();
        let mut w = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(e)?;
        w.write_all(text.as_bytes()).and_then(|()| crate::flush::written(&w, loc)).map_err(e)?;
        // What is there may have changed while the library was read.
        if opts.replace_xml && crate::own::there(loc) {
            check_xml_path(loc, &protected(db)?)?;
            std::fs::rename(&tmp, loc).map_err(e)
        } else {
            crate::own::rename_new(&tmp, loc).map_err(|x| if x.kind() == std::io::ErrorKind::AlreadyExists { XML_THERE.into() } else { e(x) })
        }
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let mut r = usb::Report { target: loc.display().to_string(), ..Default::default() };
    for t in &lib.tracks {
        let issues = model::issues(t);
        let blocked = issues.iter().any(|i| i.blocking) || t.path.is_none();
        if blocked { r.skipped += 1 } else { r.added += 1 }
        r.changes.push(usb::Change { uid: t.uid.clone(), title: t.display_title(), what: if blocked { "skipped" } else { "added" }.into(), reasons: issues.iter().map(|i| i.code.clone()).collect() });
    }
    r.tracks = r.added;
    r.playlists = lib.nodes.iter().filter(|n| !n.folder).count();
    r.written.push(loc.display().to_string());
    if opts.verify {
        prog.lock().unwrap().phase = "verifying".into();
        r.verify = Some(crate::verify::verify_xml(&text, &lib));
    }
    r.ms = t0.elapsed().as_millis() as u64;
    let items = lib
        .tracks
        .iter()
        .filter_map(|t| t.path.as_ref().map(|p| (t.id, crate::xml::location(p), String::new())))
        .collect();
    Ok((r, items))
}
