//! Connections and migrations. One writer connection (SQLite allows one writer at a time anyway; serialising
//! writes in-process avoids SQLITE_BUSY), and a small pool of reader connections (WAL: readers never block the
//! writer or each other).

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, Transaction};

use crate::Result;

/// Versioned migrations, applied in order, each in its own transaction. Never edit a released one: add a new one.
pub const MIGRATIONS: &[(u32, &str, &str)] =
    &[
        (1, "init", include_str!("../migrations/0001_init.sql")),
        (2, "sync_grids", include_str!("../migrations/0002_sync_grids.sql")), // [sync]
        (3, "pairs_smart", include_str!("../migrations/0003_pairs_smart.sql")), // [library]
        (4, "downloads", include_str!("../migrations/0004_downloads.sql")), // [downloads]
    ];

pub fn schema_version() -> u32 {
    MIGRATIONS.last().map(|m| m.0).unwrap_or(0)
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct Db {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    readers_cv: Condvar,
}

const READERS: usize = 4;

fn configure(c: &Connection) -> Result<()> {
    c.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;
         PRAGMA mmap_size = 268435456;",
    )?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.set_prepared_statement_cache_capacity(64);
    Ok(())
}

impl Db {
    /// Open (creating if needed) and migrate.
    pub fn open(path: impl AsRef<Path>) -> Result<Db> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut w = Connection::open(&path)?;
        w.pragma_update(None, "journal_mode", "WAL")?;
        w.pragma_update(None, "journal_size_limit", 64 * 1024 * 1024)?;
        configure(&w)?;
        migrate(&mut w)?;
        let mut readers = Vec::new();
        for _ in 0..READERS {
            let r = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            configure(&r)?;
            readers.push(r);
        }
        Ok(Db {
            path,
            writer: Mutex::new(w),
            readers: Mutex::new(readers),
            readers_cv: Condvar::new(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Run `f` on a reader connection (waits for one if all are busy).
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = {
            let mut g = self.readers.lock().unwrap();
            loop {
                if let Some(c) = g.pop() {
                    break c;
                }
                g = self.readers_cv.wait(g).unwrap();
            }
        };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&conn)));
        self.readers.lock().unwrap().push(conn);
        self.readers_cv.notify_one();
        match out {
            Ok(r) => r,
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    /// Run `f` in a write transaction (IMMEDIATE); committed when it returns Ok, rolled back otherwise.
    pub fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// The writer connection itself (bulk work that manages its own transactions).
    pub fn with_writer<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut c)
    }

    /// A consistent copy of the database (backup before risky operations).
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        self.read(|c| {
            c.execute("VACUUM INTO ?1", [dest.to_string_lossy()])?;
            Ok(())
        })
    }
}

impl Drop for Db {
    /// Readers close first so the writer is the last connection: only a read-write connection can checkpoint
    /// and remove the -wal file on close.
    fn drop(&mut self) {
        self.readers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if let Ok(c) = self.writer.lock() {
            let _ = c.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
}

pub fn migrate(c: &mut Connection) -> Result<u32> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)",
    )?;
    let current: u32 = c.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |r| r.get(0),
    )?;
    for (v, name, sql) in MIGRATIONS {
        if *v <= current {
            continue;
        }
        let tx = c.transaction()?;
        tx.execute_batch(sql)
            .map_err(|e| crate::Error::Msg(format!("migration {v} ({name}): {e}")))?;
        tx.execute(
            "INSERT INTO schema_migrations VALUES (?1, ?2, ?3)",
            rusqlite::params![v, name, now_ms()],
        )?;
        tx.pragma_update(None, "user_version", v)?;
        tx.commit()?;
    }
    let newest = schema_version();
    if current > newest {
        return Err(crate::Error::Msg(format!(
            "database schema {current} is newer than this build ({newest})"
        )));
    }
    Ok(newest)
}

/// 16 hex chars from the clock and a counter: unique enough for ids that leave the Mac, no rand dependency.
pub fn new_uid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut x = t ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (std::process::id() as u64) << 40;
    // splitmix64 finaliser
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    format!("{x:016x}")
}
