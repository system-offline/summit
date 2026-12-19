//! [downloads] The Downloads page's core: what the DJ's SoundCloud / Bandcamp / Beatport lists hold that the
//! library doesn't, and the way from a downloaded file into the library.
//!
//! The service layer (`perform/sources`, `sc_call "sources.*"`) signs in, reads the lists, downloads files into
//! a staging folder and searches the stores. This module is everything on the library's side of that:
//!
//! - [`store`]: the followed lists and their items as of the last check (`dl_sources`, `dl_items`), the DJ's
//!   decisions (ignored, "same track" / "different version"), the cleanup edit and the pipeline stage;
//! - [`matching`]: "do I already have this?" with an explanation;
//! - [`delta`]: every item in one of the groups the page shows;
//! - [`pipeline`]: staging → cleanup (tags written to the NEW file only) → hand-off into Apple Music's
//!   "Automatically Add to Music" folder → recognising the imported track → Summit playlists → analysis.
//!
//! Safety: the only files this module ever writes, moves or deletes are files inside Summit's own staging
//! folder ([`pipeline::guard_staged`] refuses everything else, and refuses a staging folder inside a watch
//! folder). Library files are only read. The hand-off folder is always passed in by the caller; tests and
//! snapshots pass a scratch folder.

pub mod delta;
pub mod matching;
pub mod pipeline;
pub mod store;

use serde_json::{json, Value};

use crate::{Core, Error, Result};

fn arg<T: serde::de::DeserializeOwned>(p: &Value, k: &str) -> Result<T> {
    serde_json::from_value(p.get(k).cloned().unwrap_or(Value::Null)).map_err(|e| Error::Msg(format!("{k}: {e}")))
}

fn opt<T: serde::de::DeserializeOwned>(p: &Value, k: &str) -> Result<Option<T>> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| Error::Msg(format!("{k}: {e}"))),
    }
}

pub const METHODS: &[&str] = &[
    "downloads.sources",
    "downloads.source.put",
    "downloads.source.remove",
    "downloads.ingest",
    "downloads.delta",
    "downloads.decide",
    "downloads.stage",
    "downloads.edit",
    "downloads.carted",
    "downloads.folders",
    "downloads.staged_file",
    "downloads.discard",
    "downloads.handoff",
    "downloads.reconcile",
    "downloads.batch",
    "downloads.explain",
];

/// `downloads.*` (called from `api::call`).
pub fn call(core: &Core, method: &str, p: &Value) -> Result<Value> {
    let db = &core.db;
    Ok(match method {
        "downloads.sources" => json!(db.read(store::sources)?),
        // {service, kind, ext_id, name, url?, enabled?, playlist_name?, remote_count?} → {id}
        "downloads.source.put" => {
            let s: store::SourceIn = serde_json::from_value(p.clone()).map_err(|e| Error::Msg(format!("source: {e}")))?;
            json!({"id": db.write(|c| store::put_source(c, &s))?})
        }
        "downloads.source.remove" => {
            let id: i64 = arg(p, "id")?;
            db.write(|c| store::remove_source(c, id))?;
            json!(true)
        }
        // {source: id, tracks: [RemoteTrack as the service layer gives it] | items: [ItemIn], error?} → stats
        "downloads.ingest" => {
            let id: i64 = arg(p, "source")?;
            let err: Option<String> = opt(p, "error")?;
            let mut items: Vec<store::ItemIn> = opt(p, "items")?.unwrap_or_default();
            if let Some(tracks) = p.get("tracks").and_then(Value::as_array) {
                for t in tracks {
                    items.extend(store::ItemIn::from_remote(t));
                }
            }
            json!(db.write(|c| store::ingest(c, id, &items, err.as_deref()))?)
        }
        "downloads.delta" => json!(db.read(delta::delta)?),
        // {item, action: ignore | unignore | same | different | forget, track?: uid}
        "downloads.decide" => {
            let item: i64 = arg(p, "item")?;
            let action: String = arg(p, "action")?;
            let track: Option<String> = opt(p, "track")?;
            db.write(|c| store::decide(c, item, &action, track.as_deref()))?;
            json!(true)
        }
        // {item | job, stage: queued | downloading | staged | failed | null, path?, error?, files?: [StagedFile]}
        "downloads.stage" => {
            let stage: Option<String> = opt(p, "stage")?;
            let path: Option<String> = opt(p, "path")?;
            let err: Option<String> = opt(p, "error")?;
            if let Some(job) = opt::<String>(p, "job")? {
                let files: Vec<Value> = opt(p, "files")?.unwrap_or_default();
                json!({"items": pipeline::stage_job(core, &job, stage.as_deref(), &files, err.as_deref())?})
            } else {
                let item: i64 = arg(p, "item")?;
                pipeline::set_stage(core, item, stage.as_deref(), path.as_deref(), err.as_deref())?;
                json!({"items": [item]})
            }
        }
        // {item, edit: {title?, artist?, mix?, album?, playlists?: [name], art_path?}}: remembered; written into
        // the staged file at hand-off (or now with write: true)
        "downloads.edit" => {
            let item: i64 = arg(p, "item")?;
            let edit = p.get("edit").cloned().unwrap_or(Value::Null);
            db.write(|c| store::set_edit(c, item, &edit))?;
            if opt::<bool>(p, "write")?.unwrap_or(false) {
                pipeline::write_tags(core, item)?;
            }
            json!(true)
        }
        "downloads.carted" => {
            let item: i64 = arg(p, "item")?;
            let v = p.get("carted").cloned().unwrap_or(Value::Null);
            db.write(|c| store::set_carted(c, item, &v))?;
            json!(true)
        }
        "downloads.folders" => {
            let st = pipeline::staging_dir(core)?;
            json!({"staging": st.to_string_lossy(), "inbox": core.data_dir.join("downloads/inbox").to_string_lossy()})
        }
        // {item}: what the staged file's tags say now (the cleanup list's starting point)
        "downloads.staged_file" => {
            let item: i64 = arg(p, "item")?;
            pipeline::staged_file(core, item)?
        }
        // {items}: delete the staged files (Summit's own new files) and put the items back where they were
        "downloads.discard" => {
            let items: Vec<i64> = arg(p, "items")?;
            json!({"discarded": pipeline::discard(core, &items)?})
        }
        // {items, folder}: write the cleanup into each staged file, then move it into `folder`
        "downloads.handoff" => {
            let items: Vec<i64> = arg(p, "items")?;
            let folder: String = arg(p, "folder")?;
            json!(pipeline::handoff(core, &items, std::path::Path::new(&folder))?)
        }
        // {scan?: bool}: look for handed-off files that became library tracks; playlists + analysis for the new ones
        "downloads.reconcile" => {
            let scan: bool = opt(p, "scan")?.unwrap_or(true);
            json!(pipeline::reconcile(core, scan)?)
        }
        // {batch?}: the progress line of a hand-off batch (default: the latest)
        "downloads.batch" => {
            let b: Option<i64> = opt(p, "batch")?;
            json!(db.read(|c| pipeline::batch_status(c, b))?)
        }
        // {title, artist, duration_ms?, isrc?}: the library tracks this would match, with why (debugging view)
        "downloads.explain" => {
            let m = matching::Meta {
                title: opt(p, "title")?.unwrap_or_default(),
                artist: opt(p, "artist")?.unwrap_or_default(),
                remixer: None,
                duration_ms: opt(p, "duration_ms")?,
                isrc: opt(p, "isrc")?,
            };
            let idx = db.read(delta::library_index)?;
            json!(idx.find(&m).into_iter().take(8).collect::<Vec<_>>())
        }
        other => return Err(Error::Msg(format!("unknown method {other}"))),
    })
}
