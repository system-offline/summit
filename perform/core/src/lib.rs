//! summit_core: Summit's own library database and the services around it.
//!
//! - [`db`]: SQLite (WAL) with versioned migrations; one writer, pooled readers. Schema: `perform/core/SCHEMA.md`.
//! - [`library`]: typed queries (tracks, playlists, cues, grids/keys with user overrides, likes, plays, shows, venues).
//! - [`scan`]: watch folders → files/tracks; read-only on music files; FSEvents watcher (`notify`).
//! - [`jobs`]: analysis queue; analyzers plug in through [`jobs::Analyzer`].
//! - [`legacy`]: one-time import of the Python app's `summit.db` (from a copy).
//! - [`api`]: JSON method dispatch used by the C ABI (`perform/ffi`, feature `core`).

pub mod api;
pub mod beat1; // [onebar] which tracks need their beat 1 confirmed, the answers, the truth export
pub mod compat;
pub mod db;
pub mod downloads; // [downloads] remote sources vs the library, staging, hand-off to Apple Music
pub mod dropsync; // [dropsync] lighting.sync_refs: a track's drops + deck grid for the lighting sync check
pub mod jobs;
pub mod keepout; // where Summit may write: never the music library
pub mod legacy;
pub mod library;
pub mod media;
pub mod pairs; // [library] "Mixes well with"
pub mod scan;
pub mod smart; // [library] smart playlist rules
pub mod shift; // [shift-match] pitch-shift key matches
pub mod tags; // [tagui] tags: catalogue, batch add/remove with undo, management

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use db::Db;

#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Msg(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Sql(e) => write!(f, "database: {e}"),
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
            Error::Msg(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sql(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
impl From<String> for Error {
    fn from(e: String) -> Self {
        Error::Msg(e)
    }
}
impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error::Msg(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The core as the app holds it: the database plus the long-running services (scanner, watcher, analysis).
pub struct Core {
    pub db: Arc<Db>,
    /// Where derived files go (caches ...): next to the database, never inside a watch folder.
    pub data_dir: PathBuf,
    pub scanner: Arc<scan::Scanner>,
    pub analysis: Arc<jobs::Queue>,
    watcher: Mutex<Option<scan::Watcher>>,
}

impl Core {
    pub fn open(db_path: impl AsRef<Path>) -> Result<Core> {
        let db = Arc::new(Db::open(db_path.as_ref())?);
        let data_dir = db_path
            .as_ref()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let scanner = Arc::new(scan::Scanner::new(db.clone()));
        let analysis = Arc::new(jobs::Queue::new(db.clone()));
        // Songs found while the app is open are analyzed right away, not at the next launch.
        let (d, q) = (db.clone(), Arc::downgrade(&analysis));
        *scanner.on_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
            let _ = d.write(|c| compat::queue_missing_analysis(c, compat::MISSING_KINDS));
            if let Some(q) = q.upgrade() {
                q.notify();
            }
        }));
        Ok(Core {
            db,
            data_dir,
            scanner,
            analysis,
            watcher: Mutex::new(None),
        })
    }

    /// Start watching every enabled watch folder (FSEvents); changes trigger an incremental rescan.
    pub fn start_watching(&self) -> Result<()> {
        let w = scan::Watcher::start(self.scanner.clone())?;
        *self.watcher.lock().unwrap() = Some(w);
        Ok(())
    }

    pub fn stop_watching(&self) {
        self.watcher.lock().unwrap().take();
    }

    pub fn watching(&self) -> bool {
        self.watcher.lock().unwrap().is_some()
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.stop_watching();
        self.analysis.stop();
    }
}
