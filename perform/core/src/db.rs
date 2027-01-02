//! Connections and migrations. One writer connection (SQLite allows one writer at a time anyway; serialising
//! writes in-process avoids SQLITE_BUSY), and a small pool of reader connections (WAL: readers never block the
//! writer or each other).

use std::collections::HashMap;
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

struct BackupCancelState {
    cancel_seq: u64,
    next_id: u64,
    handles: HashMap<u64, (u64, rusqlite::InterruptHandle)>,
}

pub struct Db {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    readers_cv: Condvar,
    backup_cancel: Mutex<BackupCancelState>,
}

const READERS: usize = 4;
const BACKUP_PAGES_PER_STEP: std::ffi::c_int = 256;
const BACKUP_STEP_YIELD: std::time::Duration = std::time::Duration::from_millis(15);

/// Best-effort macOS disk I/O throttling for background worker threads (ADR-0014).
#[cfg(target_os = "macos")]
pub fn set_thread_io_throttle() -> Option<i32> {
    const IOPOL_TYPE_DISK: i32 = 0;
    const IOPOL_SCOPE_THREAD: i32 = 1;
    const IOPOL_THROTTLE: i32 = 3;
    extern "C" {
        fn getiopolicy_np(iotype: i32, scope: i32) -> i32;
        fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
    }
    // SAFETY: queries and updates only the calling thread's disk I/O policy.
    unsafe {
        let prev = getiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD);
        if prev >= 0 {
            let _ = setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD, IOPOL_THROTTLE);
            Some(prev)
        } else {
            let _ = setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD, IOPOL_THROTTLE);
            None
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_thread_io_throttle() -> Option<i32> {
    None
}

struct IoThrottleGuard(Option<i32>);

impl IoThrottleGuard {
    fn enter() -> Self {
        Self(set_thread_io_throttle())
    }
}

impl Drop for IoThrottleGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(prev) = self.0 {
            const IOPOL_TYPE_DISK: i32 = 0;
            const IOPOL_SCOPE_THREAD: i32 = 1;
            extern "C" {
                fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
            }
            // SAFETY: restores the calling thread's previous disk I/O policy.
            unsafe {
                let _ = setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD, prev);
            }
        }
    }
}

fn configure(c: &Connection) -> Result<()> {
    c.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -8000;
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
            backup_cancel: Mutex::new(BackupCancelState {
                cancel_seq: 0,
                next_id: 1,
                handles: HashMap::new(),
            }),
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

    /// A consistent incremental copy of the database (backup before risky operations).
    /// Uses SQLite's online backup API in 256-page (~1 MB) steps with a 15 ms yield and
    /// `IOPOL_THROTTLE` for 1.0x write amplification instead of unthrottled `VACUUM INTO` (ADR-0014).
    /// `seq == 0` is a manual backup that automatic live-set cancellation never interrupts.
    /// `seq > 0` checks and registers a `rusqlite::InterruptHandle` atomically against
    /// `cancel_backup_up_to(seq)` so cancellations that arrive before or during backup are never lost.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        self.backup_to_seq(dest, 0)
    }

    #[cfg(target_os = "macos")]
    fn try_apfs_clone_backup(&self, dest: &Path, seq: u64) -> Option<Result<()>> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        extern "C" {
            fn clonefile(
                src: *const std::ffi::c_char,
                dst: *const std::ffi::c_char,
                flags: u32,
            ) -> std::ffi::c_int;
        }
        struct BusyGuard<'a>(&'a Connection);
        impl Drop for BusyGuard<'_> {
            fn drop(&mut self) {
                let _ = self.0.busy_timeout(std::time::Duration::from_secs(10));
            }
        }
        let src_c = CString::new(self.path.as_os_str().as_bytes()).ok()?;
        let dst_c = CString::new(dest.as_os_str().as_bytes()).ok()?;
        let w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let _busy = BusyGuard(&w);
        let _ = w.busy_timeout(std::time::Duration::ZERO);
        if seq > 0 {
            let st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
            if st.cancel_seq >= seq {
                return Some(Err(crate::Error::Msg("backup cancelled".into())));
            }
        }
        let (busy, log, checkpointed): (i64, i64, i64) = w
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .ok()?;
        if busy != 0 || log != 0 || checkpointed != 0 {
            return None; // active reader holds an older WAL snapshot (or non-WAL/error); use online backup fallback
        }
        // Hold BEGIN IMMEDIATE so external processes cannot append to -wal between truncation and clonefile.
        if w.execute_batch("BEGIN IMMEDIATE;").is_err() {
            return None;
        }
        struct RollbackGuard<'a>(&'a Connection);
        impl Drop for RollbackGuard<'_> {
            fn drop(&mut self) {
                let _ = self.0.execute_batch("ROLLBACK;");
            }
        }
        let _rb = RollbackGuard(&w);
        let mut wal_os = self.path.as_os_str().to_os_string();
        wal_os.push("-wal");
        match std::fs::metadata(wal_os) {
            Ok(meta) if meta.len() == 0 => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
        if seq > 0 {
            let st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
            if st.cancel_seq >= seq {
                return Some(Err(crate::Error::Msg("backup cancelled".into())));
            }
        }
        // SAFETY: both paths are NUL-terminated C strings; `writer` mutex + BEGIN IMMEDIATE prevent concurrent writes.
        let rc = unsafe { clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0) };
        drop(_rb);
        if rc == 0 {
            // Switch the cloned copy's header from WAL to DELETE so opening/restoring it never creates -wal/-shm sidecars.
            // On APFS this touches only a single 4 KiB CoW page (~0.5 ms).
            if let Ok(dst_conn) = Connection::open(dest) {
                let _ = dst_conn.execute_batch("PRAGMA journal_mode = DELETE;");
            }
            Some(Ok(()))
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(17) {
                // EEXIST: atomic clonefile refused to overwrite a pre-existing file/symlink; do NOT delete it.
                return Some(Err(crate::Error::Msg(format!(
                    "backup destination already exists: {}",
                    dest.display()
                ))));
            }
            None // cross-volume / non-APFS / unsupported: fall back to online backup without touching dest
        }
    }

    pub fn backup_to_seq(&self, dest: &Path, seq: u64) -> Result<()> {
        struct RemoveGuard<'a> {
            state: &'a Mutex<BackupCancelState>,
            id: u64,
        }
        impl Drop for RemoveGuard<'_> {
            fn drop(&mut self) {
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .handles
                    .remove(&self.id);
            }
        }
        let _io_guard = IoThrottleGuard::enter();
        if dest.exists() {
            return Err(crate::Error::Msg(format!(
                "backup destination already exists: {}",
                dest.display()
            )));
        }
        if seq > 0 {
            let st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
            if st.cancel_seq >= seq {
                return Err(crate::Error::Msg("backup cancelled".into()));
            }
        }
        // Fast path on macOS APFS: checkpoint+truncate WAL while holding `writer`, then O(1) clonefile(2)
        // (~0.2 ms, 0 bytes written to flash). Falls back seamlessly to online backup if a reader blocks WAL truncation.
        #[cfg(target_os = "macos")]
        if let Some(res) = self.try_apfs_clone_backup(dest, seq) {
            return res;
        }
        let res = self.read(|c| {
            let _guard = if seq > 0 {
                let mut st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
                if st.cancel_seq >= seq {
                    return Err(crate::Error::Msg("backup cancelled".into()));
                }
                let id = st.next_id;
                st.next_id = st.next_id.wrapping_add(1).max(1);
                let handle = c.get_interrupt_handle();
                st.handles.insert(id, (seq, handle));
                Some(RemoveGuard {
                    state: &self.backup_cancel,
                    id,
                })
            } else {
                None
            };
            let mut dst_conn = Connection::open(dest)?;
            {
                let backup = rusqlite::backup::Backup::new(c, &mut dst_conn)?;
                loop {
                    if seq > 0 {
                        let st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
                        if st.cancel_seq >= seq {
                            return Err(crate::Error::Msg("backup cancelled".into()));
                        }
                    }
                    match backup.step(BACKUP_PAGES_PER_STEP)? {
                        rusqlite::backup::StepResult::Done => break,
                        rusqlite::backup::StepResult::More
                        | rusqlite::backup::StepResult::Busy
                        | rusqlite::backup::StepResult::Locked => {
                            std::thread::sleep(BACKUP_STEP_YIELD);
                        }
                        _ => std::thread::sleep(BACKUP_STEP_YIELD),
                    }
                }
            }
            dst_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")?;
            drop(dst_conn);
            Ok(())
        });
        if res.is_err() {
            let p = dest.to_string_lossy();
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{p}{suffix}"));
            }
        }
        res
    }

    /// Release idle SQLite page-cache memory on writer and reader connections (ADR-0014).
    pub fn trim_memory(&self) -> Result<()> {
        if let Ok(c) = self.writer.lock() {
            let _ = c.execute_batch("PRAGMA shrink_memory;");
        }
        if let Ok(readers) = self.readers.lock() {
            for r in readers.iter() {
                let _ = r.execute_batch("PRAGMA shrink_memory;");
            }
        }
        Ok(())
    }

    /// Abort any active automatic backup whose sequence is `<= seq` (or all automatic backups if `seq == 0`),
    /// and record `cancel_seq` so an in-flight start with `seq <= cancel_seq` exits before `VACUUM INTO`.
    pub fn cancel_backup(&self) -> bool {
        self.cancel_backup_up_to(0)
    }

    pub fn cancel_backup_up_to(&self, seq: u64) -> bool {
        let mut st = self.backup_cancel.lock().unwrap_or_else(|e| e.into_inner());
        if seq > st.cancel_seq {
            st.cancel_seq = seq;
        }
        let mut cancelled = false;
        for (hseq, handle) in st.handles.values() {
            if seq == 0 || *hseq <= seq {
                handle.interrupt();
                cancelled = true;
            }
        }
        cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_backup_pre_start_race_and_manual_isolation() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("core.db")).unwrap();
        assert!(!db.cancel_backup());

        // Pre-start cancel for seq=5 must prevent backup_to_seq(..., 5) from even creating dest.
        assert!(!db.cancel_backup_up_to(5));
        let skipped = dir.path().join("skipped.db");
        let err = db.backup_to_seq(&skipped, 5).unwrap_err();
        assert!(err.to_string().contains("cancelled"));
        assert!(!skipped.exists());

        // A newer automatic backup (seq=6) and manual backup (seq=0) still succeed.
        let ok_auto = dir.path().join("auto6.db");
        db.backup_to_seq(&ok_auto, 6).unwrap();
        assert!(ok_auto.exists());

        let ok_manual = dir.path().join("manual.db");
        db.backup_to_seq(&ok_manual, 0).unwrap();
        assert!(ok_manual.exists());

        // Pre-existing dest must NOT be deleted when backup fails on existing path.
        let err_existing = db.backup_to(&ok_manual);
        assert!(err_existing.is_err());
        assert!(ok_manual.exists());

        // Incremental backup produces a readable SQLite copy and trim_memory succeeds.
        let copy = Connection::open(&ok_auto).unwrap();
        let v: u32 = copy.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, schema_version());
        db.trim_memory().unwrap();
    }

    #[test]
    fn backup_includes_latest_wal_writes_and_falls_back_under_open_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wal-clone.db");
        let db = Db::open(&path).unwrap();
        db.with_writer(|c| {
            c.execute_batch("CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);")?;
            c.execute("INSERT INTO kv VALUES ('a', '1')", [])?;
            Ok(())
        })
        .unwrap();

        // Fast path: APFS clonefile after WAL checkpoint must capture 'a' = '1' cleanly.
        let fast_dst = dir.path().join("fast.db");
        db.backup_to_seq(&fast_dst, 1).unwrap();
        {
            let check = Connection::open(&fast_dst).unwrap();
            let ok: String = check.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            assert_eq!(ok, "ok");
            let v: String = check.query_row("SELECT v FROM kv WHERE k = 'a'", [], |r| r.get(0)).unwrap();
            assert_eq!(v, "1");
        }

        // Hold an open reader snapshot so WAL cannot truncate, write 'b' = '2', and verify fallback backup succeeds.
        let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        reader.execute_batch("BEGIN;").unwrap();
        let _: String = reader.query_row("SELECT v FROM kv WHERE k = 'a'", [], |r| r.get(0)).unwrap();
        db.with_writer(|c| {
            c.execute("INSERT INTO kv VALUES ('b', '2')", [])?;
            Ok(())
        })
        .unwrap();
        let fb_dst = dir.path().join("fallback.db");
        db.backup_to_seq(&fb_dst, 2).unwrap();
        reader.execute_batch("COMMIT;").unwrap();
        {
            let check = Connection::open(&fb_dst).unwrap();
            let ok: String = check.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            assert_eq!(ok, "ok");
            let cnt: i64 = check.query_row("SELECT COUNT(*) FROM kv", [], |r| r.get(0)).unwrap();
            assert_eq!(cnt, 2);
        }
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
