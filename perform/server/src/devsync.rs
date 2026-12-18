//! Device sync (was src/summit/sync: api.py, common.py, library.py, fiio.py, rekordbox_sd.py, wifi.py).
//!
//! What devices get: Summit's library, its playlists and Liked, and the playlists made in the Music app (handed
//! over by the app, read through ITLibrary, read-only). rekordbox's XML export is no longer a source (rekordbox is
//! export-only since 2026-12-18).
//!
//! Every record is keyed by the file's path relative to the music folder ("rel"), which is also how the FiiO
//! card is laid out (`Music/<card_name(rel)>`). The card is written only through `Card`, which refuses any path
//! outside the card's root; the music library is only read. Config is MusicSync's `config.json`, shared with the
//! standalone app as before.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::http::Req;
use crate::lan::now_s;
use crate::phone;
use crate::{ApiError, Inner};

pub const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "wav", "aiff", "aif", "flac", "ogg", "opus", "aac", "alac"];
pub const SKIP_TOPLEVEL: &[&str] = &["PIONEER", "Contents", ".Spotlight-V100", ".fseventsd", ".TemporaryItems", "LOST.DIR"];
const PLAYLIST_DIR: &str = "Documents";
const MUSIC_DIR: &str = "Music";
const APP_DIR: &str = "Summit";

pub fn nfc(s: &str) -> String {
    s.nfc().collect()
}

fn fold(s: &str) -> String {
    s.to_lowercase()
}

pub fn human(n: f64) -> String {
    let mut n = n;
    for u in ["B", "KB", "MB", "GB", "TB"] {
        if n.abs() < 1024.0 {
            return format!("{n:.1} {u}");
        }
        n /= 1024.0;
    }
    format!("{n:.1} PB")
}

fn is_audio(name: &str) -> bool {
    !name.starts_with("._") && name.rsplit_once('.').is_some_and(|(_, e)| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(p),
    }
}

fn realpath(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

// ------------------------------------------------------------------------------------------------ names on the card

/// The FiiO player can't open playlist paths with non-ASCII punctuation; accented letters are fine.
fn ascii_equiv(c: char) -> Option<&'static str> {
    Some(match c {
        '·' | '•' => ".",
        '°' => "o",
        '×' => "x",
        '…' => "...",
        '♾' => "oo",
        '‘' | '’' | '‚' | '“' | '”' | '„' => "'",
        '‐' | '‑' | '–' | '—' | '−' => "-",
        _ => return None,
    })
}

/// The FiiO-safe spelling of a library-relative path (rekordbox_sd.card_name). Deterministic: both sides of the
/// card ↔ Mac comparison go through it.
pub fn card_name(rel: &str) -> String {
    use unicode_general_category::{get_general_category as cat, GeneralCategory as G};
    let mut out = String::with_capacity(rel.len());
    for ch in rel.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else if let Some(e) = ascii_equiv(ch) {
            out.push_str(e);
        } else {
            let c = cat(ch);
            let compat: String = ch.to_string().nfkc().collect();
            let letterish = matches!(
                c,
                G::UppercaseLetter
                    | G::LowercaseLetter
                    | G::TitlecaseLetter
                    | G::ModifierLetter
                    | G::OtherLetter
                    | G::DecimalNumber
                    | G::LetterNumber
                    | G::OtherNumber
                    | G::NonspacingMark
                    | G::SpacingMark
                    | G::EnclosingMark
            );
            if c == G::Format || ('\u{fe00}'..='\u{fe0f}').contains(&ch) {
            } else if letterish {
                out.push(ch);
            } else if compat.is_ascii() {
                out.push_str(&compat);
            } else if matches!(c, G::SpaceSeparator | G::LineSeparator | G::ParagraphSeparator) {
                out.push(' ');
            } else {
                out.push('_');
            }
        }
    }
    nfc(&out)
}

/// Names exFAT can't store (they'd have to be mangled, which breaks the comparison): refuse instead.
pub fn exfat_unsafe<'a>(rels: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut bad: Vec<String> = rels
        .filter(|r| r.chars().any(|c| ":\\\"*?<>|".contains(c)) || r.split('/').any(|s| s.ends_with('.') || s.ends_with(' ')))
        .cloned()
        .collect();
    bad.sort();
    bad
}

/// ['Gfish', 'GS - Closers / Anthems'] → 'Gfish - GS - Closers _ Anthems'.
pub fn flatten(parts: &[String]) -> String {
    parts.iter().map(|p| p.replace('/', "_")).collect::<Vec<_>>().join(" - ")
}

/// #EXTM3U + #EXTINF/path per track; LF, UTF-8, no BOM.
pub fn render(entries: &[&Rec], android_root: &str) -> String {
    let mut s = String::from("#EXTM3U\n");
    for r in entries {
        let label = if r.artist.is_empty() { r.name.clone() } else { format!("{} - {}", r.artist, r.name) };
        s.push_str(&format!("#EXTINF:{},{label}\n{android_root}/{}\n", r.secs, r.card.as_deref().unwrap_or("")));
    }
    s
}

// ------------------------------------------------------------------------------------------------ the card

/// The only way anything is written to or deleted from a card: every path must resolve inside its root.
pub struct Card {
    pub root: PathBuf,
}

impl Card {
    pub fn open(mount: &Path) -> Result<Card, String> {
        let root = realpath(mount);
        if root == Path::new("/") || root.as_os_str().is_empty() {
            return Err(format!("refusing to treat {} as the card root", root.display()));
        }
        if !root.is_dir() {
            return Err(format!("card not mounted: {}", root.display()));
        }
        let dev = std::fs::metadata(&root).map(|m| m.dev()).ok();
        let pdev = root.parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.dev());
        if dev == pdev {
            return Err(format!("not a mount point: {}\nPick the volume itself, e.g. /Volumes/Untitled", root.display()));
        }
        if std::fs::metadata(&root).map(|m| m.permissions().readonly()).unwrap_or(true) {
            return Err(format!("card is not writable: {} (an NTFS card mounts read-only on macOS; reformat as exFAT)", root.display()));
        }
        Ok(Card { root })
    }

    /// `path`, or an error if it isn't inside the card (resolving symlinks of what exists, refusing `..`).
    pub fn guard(&self, path: &Path) -> Result<PathBuf, String> {
        let mut existing = path.to_path_buf();
        let mut rest = vec![];
        while !existing.exists() {
            match (existing.file_name().map(|s| s.to_os_string()), existing.parent()) {
                (Some(n), Some(p)) => {
                    rest.push(n);
                    existing = p.to_path_buf();
                }
                _ => break,
            }
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("REFUSING a path with '..': {}", path.display()));
        }
        let mut real = realpath(&existing);
        for n in rest.into_iter().rev() {
            real.push(n);
        }
        if real != self.root && !real.starts_with(&self.root) {
            return Err(format!("REFUSING to touch a path outside the card:\n  {}\n  card: {}", real.display(), self.root.display()));
        }
        Ok(path.to_path_buf())
    }

    pub fn unlink(&self, p: &Path) -> Result<(), String> {
        std::fs::remove_file(self.guard(p)?).map_err(|e| e.to_string())
    }

    pub fn rmdir(&self, p: &Path) -> Result<(), String> {
        std::fs::remove_dir(self.guard(p)?).map_err(|e| e.to_string())
    }

    fn mkdirs(&self, d: &Path) -> Result<(), String> {
        std::fs::create_dir_all(self.guard(d)?).map_err(|e| e.to_string())
    }

    /// Copy src (anywhere, read only) to dst on the card through a .part file, keeping the mtime. A plain byte
    /// copy: no xattrs (they make exFAT grow ._ sidecar files).
    pub fn copy_in(&self, src: &Path, dst: &Path) -> Result<(), String> {
        self.guard(dst)?;
        self.mkdirs(dst.parent().ok_or("no parent")?)?;
        let tmp = PathBuf::from(format!("{}.part", dst.display()));
        self.guard(&tmp)?;
        let r = (|| -> std::io::Result<()> {
            let mut i = std::fs::File::open(src)?;
            let mut o = std::fs::File::create(&tmp)?;
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = i.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                o.write_all(&buf[..n])?;
            }
            o.flush()?;
            if let Ok(m) = std::fs::metadata(src).and_then(|m| m.modified()) {
                let _ = o.set_modified(m);
            }
            drop(o);
            std::fs::rename(&tmp, dst)
        })();
        if r.is_err() {
            let _ = self.unlink(&tmp);
        }
        r.map_err(|e| e.to_string())
    }

    pub fn rename(&self, src: &Path, dst: &Path) -> Result<(), String> {
        self.guard(src)?;
        self.guard(dst)?;
        self.mkdirs(dst.parent().ok_or("no parent")?)?;
        std::fs::rename(src, dst).map_err(|e| e.to_string())
    }

    pub fn restamp(&self, src: &Path, dst: &Path) -> Result<(), String> {
        let m = std::fs::metadata(src).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        let f = std::fs::OpenOptions::new().write(true).open(self.guard(dst)?).map_err(|e| e.to_string())?;
        f.set_modified(m).map_err(|e| e.to_string())
    }

    pub fn write_text(&self, p: &Path, text: &str) -> Result<(), String> {
        self.guard(p)?;
        self.mkdirs(p.parent().ok_or("no parent")?)?;
        std::fs::write(p, text).map_err(|e| e.to_string())
    }

    /// rel → path for every audio file under `dir` (skipping the CDJ export and volume bookkeeping).
    pub fn audio(&self, dir: &Path) -> BTreeMap<String, PathBuf> {
        let mut out = BTreeMap::new();
        if !dir.is_dir() {
            return out;
        }
        let it = walkdir::WalkDir::new(dir).into_iter().filter_entry(|e| !(e.file_type().is_dir() && SKIP_TOPLEVEL.contains(&e.file_name().to_string_lossy().as_ref())));
        for e in it.flatten() {
            if e.file_type().is_file() && is_audio(&e.file_name().to_string_lossy()) {
                if let Ok(rel) = e.path().strip_prefix(dir) {
                    out.insert(nfc(&rel.to_string_lossy()), e.path().to_path_buf());
                }
            }
        }
        out
    }

    /// Every ._* / .DS_Store on the card.
    pub fn sidecars(&self) -> Vec<PathBuf> {
        walkdir::WalkDir::new(&self.root)
            .into_iter()
            .filter_entry(|e| !(e.file_type().is_dir() && SKIP_TOPLEVEL.contains(&e.file_name().to_string_lossy().as_ref())))
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy();
                e.file_type().is_file() && (n.starts_with("._") || n == ".DS_Store")
            })
            .map(|e| e.path().to_path_buf())
            .collect()
    }

    /// Remove directories left empty, bottom-up.
    pub fn prune_empty(&self, top: &Path) {
        let dirs: Vec<PathBuf> =
            walkdir::WalkDir::new(top).contents_first(true).into_iter().flatten().filter(|e| e.file_type().is_dir() && e.path() != top).map(|e| e.path().to_path_buf()).collect();
        for d in dirs {
            if std::fs::read_dir(&d).map(|mut r| r.next().is_none()).unwrap_or(false) {
                let _ = self.rmdir(&d);
            }
        }
    }
}

pub fn free_and_capacity(p: &Path) -> (f64, f64) {
    #[cfg(unix)]
    unsafe {
        #[repr(C)]
        struct Statfs {
            f_bsize: u32,
            f_iosize: i32,
            f_blocks: u64,
            f_bfree: u64,
            f_bavail: u64,
            f_files: u64,
            f_ffree: u64,
            f_fsid: [i32; 2],
            f_owner: u32,
            f_type: u32,
            f_flags: u32,
            f_fssubtype: u32,
            f_fstypename: [u8; 16],
            f_mntonname: [u8; 1024],
            f_mntfromname: [u8; 1024],
            f_flags_ext: u32,
            f_reserved: [u32; 7],
        }
        extern "C" {
            fn statfs(path: *const std::ffi::c_char, buf: *mut Statfs) -> i32;
        }
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap_or_default();
        let mut s: Statfs = std::mem::zeroed();
        if statfs(c.as_ptr(), &mut s) == 0 {
            return ((s.f_bavail * s.f_bsize as u64) as f64, (s.f_blocks * s.f_bsize as u64) as f64);
        }
    }
    (0.0, 0.0)
}

// ------------------------------------------------------------------------------------------------ config + jobs

fn defaults() -> Map<String, Value> {
    json!({
        "xml_path": null,
        "library_root": "~/Music/Music/Media.localized/Music",
        "fiio_mount": "/Volumes/Untitled",
        "fiio_android_root": "/storage/external_sd/Music",
        "fiio_playlists": null,
        "fiio_scope": "library",
        "garmin_playlists": [],
        "garmin_bitrate": "320k",
        "garmin_playlist_line": "garmin",
    })
    .as_object()
    .unwrap()
    .clone()
}

pub struct SJob {
    pub id: String,
    pub kind: String,
    pub device: String,
    pub title: String,
    pub cancel: AtomicBool,
    pub st: Mutex<JobState>,
}

#[derive(Default)]
pub struct JobState {
    pub status: String,
    pub done: usize,
    pub total: usize,
    pub message: String,
    pub log: Vec<String>,
    pub result: Value,
    pub error: Option<String>,
    pub started: f64,
    pub finished: Option<f64>,
}

pub struct Cancelled;

impl SJob {
    pub fn step(&self, msg: impl Into<String>, done: Option<usize>, total: Option<usize>) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("\u{0}cancelled".into());
        }
        let mut s = self.st.lock().unwrap();
        s.message = msg.into();
        if let Some(d) = done {
            s.done = d;
        }
        if let Some(t) = total {
            s.total = t;
        }
        Ok(())
    }
    pub fn note(&self, line: impl Into<String>) {
        let mut s = self.st.lock().unwrap();
        s.log.push(line.into());
        if s.log.len() > 2000 {
            s.log.drain(..500);
        }
    }
    pub fn json(&self) -> Value {
        let s = self.st.lock().unwrap();
        let log: Vec<&String> = s.log.iter().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
        json!({"id": self.id, "kind": self.kind, "device": self.device, "title": self.title, "status": s.status,
               "done": s.done, "total": s.total, "message": s.message, "log": log, "result": s.result,
               "error": s.error, "started": s.started, "finished": s.finished})
    }
}

pub struct Sync {
    dir: PathBuf,
    cfg_lock: Mutex<()>,
    job: Mutex<Option<Arc<SJob>>>,
    pub(crate) contents: Mutex<HashMap<String, Value>>,
    index: Mutex<(PathBuf, Option<Instant>, Arc<HashMap<String, String>>)>,
    served: Mutex<HashMap<String, String>>,
}

impl Sync {
    pub fn new(dir: PathBuf) -> Sync {
        Sync {
            dir,
            cfg_lock: Mutex::new(()),
            job: Mutex::new(None),
            contents: Mutex::new(HashMap::new()),
            index: Mutex::new((PathBuf::new(), None, Arc::new(HashMap::new()))),
            served: Mutex::new(HashMap::new()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn read_cfg(&self) -> Map<String, Value> {
        let mut c = defaults();
        if let Some(Value::Object(m)) = std::fs::read(self.dir.join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            c.extend(m);
        }
        c
    }

    pub fn config(&self) -> Map<String, Value> {
        let _g = self.cfg_lock.lock().unwrap();
        self.read_cfg()
    }

    pub fn save_config(&self, upd: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        let _g = self.cfg_lock.lock().unwrap();
        let mut c = self.read_cfg();
        let d = defaults();
        for (k, v) in upd {
            if d.contains_key(k) {
                c.insert(k.clone(), v.clone());
            }
        }
        write_json(&self.dir.join("config.json"), &Value::Object(c.clone()))?;
        Ok(c)
    }

    pub fn current(&self) -> Option<Arc<SJob>> {
        self.job.lock().unwrap().clone()
    }

    /// Run `f` in a thread; one job at a time (every job touches a device).
    pub fn start<F>(&self, kind: &str, device: &str, title: &str, f: F) -> Result<Arc<SJob>, ApiError>
    where
        F: FnOnce(&SJob) -> Result<Value, String> + Send + 'static,
    {
        let mut g = self.job.lock().unwrap();
        if let Some(j) = g.as_ref() {
            if j.st.lock().unwrap().status == "running" {
                return Err(ApiError::new(409, format!("Busy: {}", j.title)));
            }
        }
        let j = Arc::new(SJob {
            id: format!("{}", (now_s() * 1000.0) as i64),
            kind: kind.into(),
            device: device.into(),
            title: title.into(),
            cancel: AtomicBool::new(false),
            st: Mutex::new(JobState { status: "running".into(), message: "Starting…".into(), started: now_s(), ..Default::default() }),
        });
        *g = Some(j.clone());
        let jj = j.clone();
        std::thread::Builder::new()
            .name(format!("summit-sync-{kind}"))
            .spawn(move || {
                let r = f(&jj);
                let mut s = jj.st.lock().unwrap();
                match r {
                    Ok(v) => {
                        s.result = v;
                        s.status = "done".into();
                        s.message = "Done".into();
                    }
                    Err(e) if e == "\u{0}cancelled" => {
                        s.status = "cancelled".into();
                        s.message = "Cancelled".into();
                    }
                    Err(e) => {
                        s.status = "error".into();
                        s.error = Some(e);
                    }
                }
                s.finished = Some(now_s());
            })
            .map_err(|e| ApiError::new(500, e.to_string()))?;
        Ok(j)
    }

    /// casefolded rel → on-disk rel for every audio file in the music folder; re-walked at most every 10 min, or
    /// after 30 s when a Summit track isn't in it (a file added since).
    fn index(&self, root: &Path, want_fresh: bool) -> Arc<HashMap<String, String>> {
        let mut g = self.index.lock().unwrap();
        let age = g.1.map(|t| t.elapsed()).unwrap_or(Duration::MAX);
        if g.0 != root || age > Duration::from_secs(600) || (want_fresh && age > Duration::from_secs(30)) {
            let mut m = HashMap::new();
            for e in walkdir::WalkDir::new(root).into_iter().flatten() {
                if e.file_type().is_file() && is_audio(&e.file_name().to_string_lossy()) {
                    if let Ok(rel) = e.path().strip_prefix(root) {
                        let rel = nfc(&rel.to_string_lossy());
                        m.insert(fold(&rel), rel);
                    }
                }
            }
            *g = (root.to_path_buf(), Some(Instant::now()), Arc::new(m));
        }
        g.2.clone()
    }
}

fn write_json(p: &Path, v: &Value) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------------------------------------ what can go to devices

#[derive(Clone, Debug)]
pub struct Rec {
    pub artist: String,
    pub name: String,
    pub secs: i64,
    pub path: Option<String>,
    pub rel: Option<String>,
    pub card: Option<String>,
    pub size: u64,
}

pub struct PlMeta {
    pub name: String,
    pub label: String,
    pub source: &'static str,
    pub id: Value,
    pub ids: Vec<String>,
    /// Music app playlists: the folder path + name.
    pub parts: Vec<String>,
}

pub struct SyncLib {
    pub root: String,
    pub tracks: HashMap<String, Rec>,
    pub meta: Vec<PlMeta>,
    pub mirror: Vec<String>,
    pub counts: (usize, usize, usize),
    pub missing_rels: Vec<String>,
    pub sid_by_rel: HashMap<String, String>,
    pub itunes: Value,
}

impl SyncLib {
    pub fn syncable(&self, id: &str) -> Option<&Rec> {
        self.tracks.get(id).filter(|r| r.rel.is_some())
    }

    /// (tracks for the card, playlists) for the picked names (None: all) and scope "library" | "playlists".
    pub fn selection(&self, names: Option<&HashSet<String>>, scope: &str) -> (BTreeMap<String, Rec>, Vec<(String, Vec<String>)>) {
        let pls: Vec<(String, Vec<String>)> =
            self.meta.iter().filter(|p| names.is_none_or(|n| n.contains(&p.name))).map(|p| (p.name.clone(), p.ids.clone())).collect();
        let mut out = BTreeMap::new();
        if scope != "playlists" {
            for i in &self.mirror {
                if let Some(r) = self.syncable(i) {
                    out.insert(i.clone(), r.clone());
                }
            }
        }
        for (_, ids) in &pls {
            for i in ids {
                if let Some(r) = self.syncable(i) {
                    out.insert(i.clone(), r.clone());
                }
            }
        }
        (out, pls)
    }

    /// A playlist's tracks as Summit uids (the phone app's ids), in order; others drop.
    pub fn summit_ids(&self, ids: &[String]) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for i in ids {
            let sid = if let Some(s) = i.strip_prefix("s:") {
                Some(s.to_string())
            } else {
                self.syncable(i).and_then(|r| r.rel.as_ref()).and_then(|rel| self.sid_by_rel.get(rel).cloned())
            };
            if let Some(s) = sid {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }

    pub fn summary(&self) -> Value {
        let pls: Vec<Value> = self
            .meta
            .iter()
            .map(|p| {
                let ok: Vec<&Rec> = p.ids.iter().filter_map(|i| self.syncable(i)).collect();
                json!({"name": p.name, "source": p.source, "id": p.id, "label": p.label, "count": p.ids.len(),
                       "syncable": ok.len(), "bytes": ok.iter().map(|r| r.size).sum::<u64>()})
            })
            .collect();
        let mirror: Vec<&Rec> = self.mirror.iter().filter_map(|i| self.syncable(i)).collect();
        json!({
            "library_root": self.root, "rekordbox": null, "itunes": self.itunes,
            "tracks": self.tracks.values().filter(|r| r.rel.is_some()).count(),
            "mirror": mirror.len(), "mirror_bytes": mirror.iter().map(|r| r.size).sum::<u64>(),
            "streaming": self.counts.0, "outside": self.counts.1, "missing": self.counts.2,
            "playlists": pls,
        })
    }
}

fn record(path: &str, artist: &str, name: &str, secs: i64, root: &str, index: &HashMap<String, String>, size: Option<u64>) -> Result<Rec, &'static str> {
    let path = nfc(path);
    let Some(rest) = path.strip_prefix(root) else { return Err("outside") };
    let Some(real) = index.get(&fold(rest)) else { return Err("missing") };
    let full = format!("{root}{real}");
    let size = match size.filter(|s| *s > 0) {
        Some(s) => s,
        None => std::fs::metadata(&full).map(|m| m.len()).map_err(|_| "missing")?,
    };
    Ok(Rec { artist: artist.into(), name: name.into(), secs, path: Some(full), rel: Some(real.clone()), card: Some(card_name(real)), size })
}

/// Everything devices can get: Summit's tracks, playlists (with their folder path) and Liked, and the Music
/// app's playlists (a file Summit has is Summit's track; any other gets its own record).
pub fn build(inner: &Inner, force: bool) -> Result<SyncLib, ApiError> {
    let cfg = inner.sync.config();
    let root_p = realpath(&expand(cfg["library_root"].as_str().unwrap_or("")));
    let root = format!("{}/", root_p.to_string_lossy().trim_end_matches('/'));
    if !root_p.is_dir() {
        return Err(ApiError::new(404, format!("Music library folder not found: {root} (change it in Settings › Devices)")));
    }
    let (files, playlists, folders, liked) = inner.db.read(|c| {
        Ok((phone::track_files(c)?, summit_core::compat::playlists(c)?, summit_core::compat::folders(c)?, summit_core::compat::liked(c)?))
    })?;
    let mut index = inner.sync.index(&root_p, force);
    if files.iter().any(|t| nfc(&t.path).strip_prefix(&root).is_some_and(|r| !index.contains_key(&fold(r)))) {
        index = inner.sync.index(&root_p, true);
    }
    let mut tracks: HashMap<String, Rec> = HashMap::new();
    let mut counts = (0usize, 0usize, 0usize);
    let wanted: HashSet<&str> =
        playlists.iter().flat_map(|p| p["ids"].as_array().into_iter().flatten().filter_map(Value::as_str)).chain(liked.iter().map(String::as_str)).collect();
    let mut by_rel: HashMap<String, String> = HashMap::new();
    for t in &files {
        match record(&t.path, &t.artist, &t.title, t.duration_s as i64, &root, &index, Some(t.size)) {
            Ok(r) => {
                by_rel.insert(r.rel.clone().unwrap(), format!("s:{}", t.uid));
                tracks.insert(format!("s:{}", t.uid), r);
            }
            Err(why) => {
                if !wanted.contains(t.uid.as_str()) {
                    continue;
                }
                if why == "outside" {
                    counts.1 += 1;
                } else {
                    counts.2 += 1;
                }
                tracks.insert(
                    format!("s:{}", t.uid),
                    Rec { artist: t.artist.clone(), name: t.title.clone(), secs: 0, path: None, rel: None, card: None, size: 0 },
                );
            }
        }
    }
    // the Music app's playlists
    let music = inner.music.read().unwrap().clone();
    let mut it_lists = vec![];
    for (parts, paths) in &music {
        let mut ids = vec![];
        for p in paths {
            let stem = Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let Ok(rec) = record(p, "", &stem, 0, &root, &index, None) else { continue };
            let rel = rec.rel.clone().unwrap();
            let tid = by_rel.get(&rel).cloned().unwrap_or_else(|| format!("it:{rel}"));
            tracks.entry(tid.clone()).or_insert(rec);
            ids.push(tid);
        }
        it_lists.push((parts.clone(), ids));
    }
    // playlists: Liked, Summit's (they keep their names on a clash), then the Music app's
    let folder_of: HashMap<i64, (String, Option<i64>)> =
        folders.iter().filter_map(|f| Some((f["id"].as_i64()?, (f["name"].as_str()?.to_string(), f["parent"].as_i64())))).collect();
    let path_of = |mut fid: Option<i64>| -> Vec<String> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        while let Some(f) = fid {
            if !seen.insert(f) {
                break;
            }
            let Some((n, p)) = folder_of.get(&f) else { break };
            out.insert(0, n.clone());
            fid = *p;
        }
        out
    };
    let mut taken: HashSet<String> = HashSet::new();
    let mut unique = |name: &str, suffix: &str| -> String {
        let mut out = name.to_string();
        let mut n = 2;
        while taken.contains(&fold(&out)) {
            out = if n == 2 && !suffix.is_empty() { format!("{name} ({suffix})") } else { format!("{name} ({n})") };
            n += 1;
        }
        taken.insert(fold(&out));
        out
    };
    let mut meta = vec![];
    if !liked.is_empty() {
        meta.push(PlMeta {
            name: unique("Liked", ""),
            label: "Liked".into(),
            source: "summit",
            id: json!("liked"),
            ids: liked.iter().map(|i| format!("s:{i}")).collect(),
            parts: vec![],
        });
    }
    let ids = inner.db.read(phone::Ids::load)?;
    // Summit's own playlists first (they keep their names on a clash), then the ones mirrored from rekordbox: those
    // keep rekordbox's path as their device name ("<name> (rekordbox)" on a clash), so the card's .m3u8 files keep
    // their names now that rekordbox no longer feeds them.
    let rb_path = |p: &Value| -> Option<Vec<String>> {
        p["data"]["rekordbox"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>())
            .filter(|v| !v.is_empty())
    };
    for mirrored in [false, true] {
        for p in playlists.iter().filter(|p| rb_path(p).is_some() == mirrored) {
            let parts = rb_path(p).unwrap_or_else(|| {
                let mut parts = path_of(p["folder"].as_i64());
                parts.push(p["name"].as_str().unwrap_or("").to_string());
                parts
            });
            meta.push(PlMeta {
                name: unique(&flatten(&parts), if mirrored { "rekordbox" } else { "" }),
                label: parts.join(" › "),
                source: "summit",
                id: json!(ids.playlist_out(p["id"].as_i64().unwrap_or(0))),
                ids: p["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|i| format!("s:{i}")).collect(),
                parts: vec![],
            });
        }
    }
    let it_count = it_lists.len();
    for (parts, ids) in it_lists {
        meta.push(PlMeta { name: unique(&flatten(&parts), "iTunes"), label: parts.join(" › "), source: "itunes", id: Value::Null, ids, parts });
    }
    let mut mirror: Vec<String> = tracks.keys().filter(|i| i.starts_with("s:")).cloned().collect();
    mirror.sort();
    let sid_by_rel: HashMap<String, String> = tracks
        .iter()
        .filter(|(i, r)| i.starts_with("s:") && r.rel.is_some())
        .map(|(i, r)| (r.rel.clone().unwrap(), i[2..].to_string()))
        .collect();
    let reported = inner.music_status.read().unwrap().clone();
    let itunes = if !reported.is_null() {
        reported
    } else if music.is_empty() {
        json!({"error": "The Music app's playlists haven't been read yet (Summit reads them when you open Sync).", "playlists": 0, "tracks": 0})
    } else {
        json!({"error": null, "playlists": it_count, "tracks": music.iter().map(|m| m.1.len()).sum::<usize>()})
    };
    Ok(SyncLib { root, tracks, meta, mirror, counts, missing_rels: vec![], sid_by_rel, itunes })
}

// ------------------------------------------------------------------------------------------------ FiiO card

fn mount_point(cfg: &Map<String, Value>) -> PathBuf {
    realpath(&expand(cfg["fiio_mount"].as_str().unwrap_or("/Volumes/Untitled")))
}

pub fn fiio_status(cfg: &Map<String, Value>) -> Value {
    let m = mount_point(cfg);
    let connected = m.is_dir() && is_mount(&m);
    let mut out = json!({"id": "fiio", "name": "FiiO MicroSD", "kind": "MicroSD card", "connected": connected,
                         "mount": m, "detail": if connected { m.display().to_string() } else { format!("Insert the card (expects {})", m.display()) }});
    if connected {
        let (free, cap) = free_and_capacity(&m);
        out["free"] = json!(free);
        out["capacity"] = json!(cap);
        out["writable"] = json!(!std::fs::metadata(&m).map(|x| x.permissions().readonly()).unwrap_or(true));
    }
    out
}

pub fn is_mount(p: &Path) -> bool {
    let dev = std::fs::metadata(p).map(|m| m.dev()).ok();
    let pdev = p.parent().and_then(|q| std::fs::metadata(q).ok()).map(|m| m.dev());
    dev.is_some() && dev != pdev
}

fn card(cfg: &Map<String, Value>) -> Result<Card, String> {
    Card::open(&mount_point(cfg))
}

fn count_m3u(p: &Path) -> Option<usize> {
    let s = std::fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&s).lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count())
}

pub fn fiio_contents(cfg: &Map<String, Value>, job: &SJob) -> Result<Value, String> {
    let c = card(cfg)?;
    job.step("Scanning card…", None, None)?;
    let have = c.audio(&c.root.join(MUSIC_DIR));
    let total: u64 = have.values().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
    let mut pls = vec![];
    let docs = c.root.join(PLAYLIST_DIR);
    if let Ok(rd) = std::fs::read_dir(&docs) {
        let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort_by_key(|n| fold(n));
        for n in names {
            let l = n.to_lowercase();
            if (l.ends_with(".m3u") || l.ends_with(".m3u8")) && !n.starts_with("._") {
                pls.push(json!({"name": n.rsplit_once('.').map(|x| x.0).unwrap_or(&n), "tracks": count_m3u(&docs.join(&n))}));
            }
        }
    }
    let (free, cap) = free_and_capacity(&c.root);
    Ok(json!({"tracks": have.len(), "track_bytes": total, "playlists": pls, "free": free, "capacity": cap}))
}

/// The picks: (tracks for the card, playlists) from the config.
fn picked(lib: &SyncLib, cfg: &Map<String, Value>) -> (BTreeMap<String, Rec>, Vec<(String, Vec<String>)>) {
    let names: Option<HashSet<String>> = cfg["fiio_playlists"].as_array().map(|a| {
        a.iter().filter_map(|v| v.as_str().map(str::to_string)).filter(|n| lib.meta.iter().any(|m| &m.name == n)).collect()
    });
    lib.selection(names.as_ref(), cfg["fiio_scope"].as_str().unwrap_or("library"))
}

pub struct Wanted {
    pub want: BTreeMap<String, Rec>,
    pub playlists: Vec<(String, Vec<String>)>,
    pub orphans: HashSet<String>,
    pub mirror: BTreeMap<String, Rec>,
}

/// What the card should hold, cable or Wi-Fi: card path under Music/ → record.
pub fn wanted(lib: &SyncLib, cfg: &Map<String, Value>) -> Result<Wanted, String> {
    let (mirror, playlists) = picked(lib, cfg);
    let mut want = BTreeMap::new();
    let mut origin: HashMap<String, String> = HashMap::new();
    for r in mirror.values() {
        let card = r.card.clone().unwrap();
        let rel = r.rel.clone().unwrap();
        let prev = origin.entry(fold(&card)).or_insert_with(|| rel.clone()).clone();
        if prev != rel {
            return Err(format!("Two tracks map to the same card path {card:?}:\n{prev}\n{rel}\nRename one of them in Music.app."));
        }
        want.insert(card, r.clone());
    }
    let orphans: HashSet<String> = lib.missing_rels.iter().map(|m| card_name(&nfc(m))).collect();
    let bad = exfat_unsafe(want.keys());
    if let Some(b) = bad.first() {
        return Err(format!("{} paths contain characters exFAT cannot store, e.g. {b:?}. Rename them in Music.app.", bad.len()));
    }
    Ok(Wanted { want, playlists, orphans, mirror })
}

pub struct Plan {
    pub want: BTreeMap<String, String>,
    pub have: BTreeMap<String, PathBuf>,
    pub to_add: Vec<String>,
    pub to_touch: Vec<(String, PathBuf)>,
    pub to_delete: Vec<String>,
    pub to_rename: Vec<(String, String)>,
    pub stale: Vec<String>,
    pub pl_delete: Vec<String>,
    pub playlists: Vec<(String, Vec<String>)>,
    pub mirror: BTreeMap<String, Rec>,
    pub android_root: String,
    pub summary: Value,
}

fn list_playlist_files(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|f| {
                    let l = f.to_lowercase();
                    (l.ends_with(".m3u") || l.ends_with(".m3u8")) && !f.starts_with("._")
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

pub fn fiio_plan(lib: &SyncLib, cfg: &Map<String, Value>, job: &SJob) -> Result<Plan, String> {
    let c = card(cfg)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    job.step("Comparing library with card…", None, None)?;
    let w = wanted(lib, cfg)?;
    let want: BTreeMap<String, String> = w.want.iter().map(|(k, r)| (k.clone(), r.path.clone().unwrap())).collect();
    let have = c.audio(&music);
    let have_ci: HashMap<String, String> = have.keys().map(|r| (fold(r), r.clone())).collect();
    let (mut to_add, mut to_touch, mut unchanged) = (vec![], vec![], 0usize);
    for (rel, src) in &want {
        let Some(dst) = have_ci.get(&fold(rel)).map(|r| &have[r]) else {
            to_add.push(rel.clone());
            continue;
        };
        let (s, d) = (std::fs::metadata(src), std::fs::metadata(dst));
        match (s, d) {
            (Ok(s), Ok(d)) if s.len() == d.len() => {
                unchanged += 1;
                if s.mtime() != d.mtime() {
                    to_touch.push((src.clone(), dst.clone()));
                }
            }
            _ => to_add.push(rel.clone()),
        }
    }
    let orphan_ci: HashSet<String> = w.orphans.iter().map(|r| fold(r)).collect();
    let want_ci: HashSet<String> = want.keys().map(|r| fold(r)).collect();
    let keep: HashSet<&String> = have.keys().filter(|r| orphan_ci.contains(&fold(r))).collect();
    let mut to_delete: Vec<String> = have.keys().filter(|r| !want_ci.contains(&fold(r)) && !keep.contains(r)).cloned().collect();
    let mut add_ci: HashMap<String, String> = to_add.iter().map(|r| (fold(r), r.clone())).collect();
    let mut to_rename = vec![];
    for old in &to_delete {
        if let Some(new) = add_ci.get(&fold(&card_name(old))).cloned() {
            let same = std::fs::metadata(&have[old]).map(|m| m.len()).ok() == std::fs::metadata(&want[&new]).map(|m| m.len()).ok();
            if same {
                to_rename.push((old.clone(), new.clone()));
                add_ci.remove(&fold(&new));
            }
        }
    }
    let ro: HashSet<&String> = to_rename.iter().map(|x| &x.0).collect();
    let rn: HashSet<&String> = to_rename.iter().map(|x| &x.1).collect();
    to_delete.retain(|r| !ro.contains(r));
    to_add.retain(|r| !rn.contains(r));
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let add_bytes: u64 = to_add.iter().map(|r| size(Path::new(&want[r]))).sum();
    let del_bytes: u64 = to_delete.iter().map(|r| size(&have[r])).sum();
    let junk = c.sidecars();
    let junk_bytes: u64 = junk.iter().map(|p| size(p)).sum();
    let stale = list_playlist_files(&music);
    let new_names: HashSet<String> = w.playlists.iter().map(|(n, _)| format!("{n}.m3u8")).collect();
    let pl_delete: Vec<String> = list_playlist_files(&docs).into_iter().filter(|f| !new_names.contains(f)).collect();
    let (free, _) = free_and_capacity(&c.root);
    let net = add_bytes as f64 - del_bytes as f64 - junk_bytes as f64;
    let android_root = cfg["fiio_android_root"].as_str().unwrap_or("/storage/external_sd/Music").trim_end_matches('/').to_string();
    let summary = json!({
        "unchanged": unchanged, "add": to_add.len(), "add_bytes": add_bytes, "delete": to_delete.len(), "delete_bytes": del_bytes,
        "rename": to_rename.len(), "kept_orphans": keep.len(), "tracks": want.len(), "playlists_write": w.playlists.len(),
        "playlists_delete": pl_delete.len() + stale.len(), "sidecars": junk.len(), "sidecar_bytes": junk_bytes,
        "free": free, "net": net, "fits": net <= free,
        "add_sample": to_add.iter().take(15).collect::<Vec<_>>(), "delete_sample": to_delete.iter().take(15).collect::<Vec<_>>(),
        "skipped_streaming": lib.counts.0, "skipped_missing": lib.counts.2, "skipped_outside": lib.counts.1,
    });
    Ok(Plan { want, have, to_add, to_touch, to_delete, to_rename, stale, pl_delete, playlists: w.playlists, mirror: w.mirror, android_root, summary })
}

pub fn fiio_apply(inner: &Inner, lib: &SyncLib, cfg: &Map<String, Value>, job: &SJob) -> Result<Value, String> {
    let p = fiio_plan(lib, cfg, job)?;
    if p.summary["fits"] == json!(false) {
        return Err(format!(
            "Not enough space on the card: need {}, have {}",
            human(p.summary["net"].as_f64().unwrap_or(0.0)),
            human(p.summary["free"].as_f64().unwrap_or(0.0))
        ));
    }
    let c = card(cfg)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    let total = p.to_rename.len() + p.to_add.len() + p.to_delete.len() + p.playlists.len();
    let (mut n, mut errors, mut copied_bytes) = (0usize, 0usize, 0u64);
    for (old, new) in &p.to_rename {
        n += 1;
        job.step(format!("Renaming {new}"), Some(n), Some(total))?;
        match c.rename(&p.have[old], &music.join(new)) {
            Ok(_) => job.note(format!("renamed  {old} -> {new}")),
            Err(e) => {
                errors += 1;
                job.note(format!("FAIL rename {old}: {e}"));
            }
        }
    }
    for rel in &p.to_add {
        n += 1;
        job.step(format!("Copying {rel}"), Some(n), Some(total))?;
        let dst = music.join(rel);
        match c.copy_in(Path::new(&p.want[rel]), &dst) {
            Ok(_) => {
                copied_bytes += std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                job.note(format!("+ {rel}"));
            }
            Err(e) => {
                errors += 1;
                job.note(format!("FAIL copy {rel}: {e}"));
            }
        }
    }
    for (src, dst) in &p.to_touch {
        let _ = c.restamp(Path::new(src), dst);
    }
    for rel in &p.to_delete {
        n += 1;
        job.step(format!("Deleting {rel}"), Some(n), Some(total))?;
        match c.unlink(&p.have[rel]) {
            Ok(_) => job.note(format!("- {rel}")),
            Err(e) => {
                errors += 1;
                job.note(format!("FAIL delete {rel}: {e}"));
            }
        }
    }
    for (name, ids) in &p.playlists {
        n += 1;
        job.step(format!("Writing playlist {name}"), Some(n), Some(total))?;
        let entries: Vec<&Rec> = ids.iter().filter_map(|i| lib.syncable(i)).collect();
        c.write_text(&docs.join(format!("{name}.m3u8")), &render(&entries, &p.android_root))?;
    }
    for f in &p.pl_delete {
        match c.unlink(&docs.join(f)) {
            Ok(_) => job.note(format!("- playlist {f}")),
            Err(e) => job.note(format!("FAIL delete playlist {f}: {e}")),
        }
    }
    for f in &p.stale {
        let _ = c.unlink(&music.join(f));
    }
    job.step("Cleaning up sidecar files…", None, None)?;
    for s in c.sidecars() {
        let _ = c.unlink(&s);
    }
    c.prune_empty(&music);
    let app_tracks = write_app_library(inner, &c, lib, &p.mirror, &p.playlists, job)?;
    let (free, _) = free_and_capacity(&c.root);
    Ok(json!({"copied": p.to_add.len(), "copied_bytes": copied_bytes, "deleted": p.to_delete.len(), "renamed": p.to_rename.len(),
              "playlists": p.playlists.len(), "errors": errors, "app_tracks": app_tracks, "free": free}))
}

pub fn fiio_wipe(cfg: &Map<String, Value>, job: &SJob) -> Result<Value, String> {
    let c = card(cfg)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    let mut items: Vec<PathBuf> = c.audio(&music).into_values().collect();
    for d in [&docs, &music] {
        items.extend(list_playlist_files(d).into_iter().map(|f| d.join(f)));
    }
    let lib = c.root.join(APP_DIR).join("library.json");
    if lib.exists() {
        items.push(lib);
    }
    let total = items.len();
    for (i, p) in items.iter().enumerate() {
        job.step(format!("Deleting {}", p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()), Some(i + 1), Some(total))?;
        if let Err(e) = c.unlink(p) {
            job.note(format!("FAIL {}: {e}", p.display()));
        }
    }
    for s in c.sidecars() {
        let _ = c.unlink(&s);
    }
    c.prune_empty(&music);
    Ok(json!({"deleted": total, "free": free_and_capacity(&c.root).0}))
}

/// The rekordbox / Music app playlists as the phone app shows them: read-only, negative ids, filed in a folder.
pub fn other_playlists(lib: &SyncLib, playlists: &[(String, Vec<String>)]) -> Vec<Value> {
    let mut out = vec![];
    let mut k = 0i64;
    for (name, ids) in playlists {
        let Some(m) = lib.meta.iter().find(|m| &m.name == name) else { continue };
        if m.source != "itunes" {
            continue;
        }
        k += 1;
        out.push(json!({"id": -k, "name": m.label, "kind": "card", "ids": lib.summit_ids(ids), "version": 0, "folder": -2, "source": "itunes"}));
    }
    out
}

/// Summit/library.json: the phone app's library plus a "card" section (where each Summit track's file is on the
/// card, the Music app playlists picked).
pub fn app_payload(inner: &Inner, lib: &SyncLib, mirror: &BTreeMap<String, Rec>, playlists: &[(String, Vec<String>)]) -> Result<Value, String> {
    let mut payload = inner.db.read(|c| phone::library(c, &phone::Ids::load(c)?)).map_err(|e| e.to_string())?;
    let on_card: HashSet<&String> = mirror.values().filter_map(|r| r.rel.as_ref()).collect();
    let files: BTreeMap<&String, String> =
        lib.sid_by_rel.iter().filter(|(rel, _)| on_card.contains(rel)).map(|(rel, sid)| (sid, format!("{MUSIC_DIR}/{}", card_name(rel)))).collect();
    payload["card"] = json!({"version": 1, "synced": now_s() as i64, "files": files, "playlists": other_playlists(lib, playlists),
                             "folders": [{"id": -2, "name": "iTunes"}]});
    Ok(payload)
}

fn write_app_library(inner: &Inner, c: &Card, lib: &SyncLib, mirror: &BTreeMap<String, Rec>, playlists: &[(String, Vec<String>)], job: &SJob) -> Result<usize, String> {
    let payload = app_payload(inner, lib, mirror, playlists)?;
    job.step("Writing the Summit app's library…", None, None)?;
    let files: Vec<String> = payload["card"]["files"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    let app = c.root.join(APP_DIR);
    let tmp = app.join("library.json.part");
    c.write_text(&tmp, &serde_json::to_string(&payload).unwrap())?;
    std::fs::rename(c.guard(&tmp)?, c.guard(&app.join("library.json"))?).map_err(|e| e.to_string())?;
    let art = app.join("art");
    let have: HashSet<String> =
        std::fs::read_dir(&art).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    let todo: Vec<&String> = files.iter().filter(|s| !have.contains(&format!("{s}.jpg"))).collect();
    for (i, sid) in todo.iter().enumerate() {
        job.step("Writing cover art for the Summit app", Some(i + 1), Some(todo.len()))?;
        let t = inner.db.read(|c| phone::track_file(c, sid)).ok().flatten();
        if let Some(src) = t.and_then(|t| inner.media.art_file(&t, 256)) {
            if let Err(e) = c.copy_in(&src, &art.join(format!("{sid}.jpg"))) {
                job.note(format!("FAIL art {sid}: {e}"));
            }
        }
    }
    let keep: HashSet<String> = files.iter().map(|s| format!("{s}.jpg")).collect();
    for f in have {
        if f.ends_with(".jpg") && !keep.contains(&f) {
            let _ = c.unlink(&art.join(&f));
        }
    }
    job.note(format!("Summit app: {} tracks playable from the card", files.len()));
    Ok(files.len())
}

// ------------------------------------------------------------------------------------------------ volumes

/// Mounted volumes the user could pick as the FiiO card (external, physical).
pub fn external_volumes() -> Vec<Value> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir("/Volumes") else { return out };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names {
        let p = Path::new("/Volumes").join(&n);
        if !is_mount(&p) || realpath(&p) == Path::new("/") {
            continue;
        }
        let d: plist::Dictionary = std::process::Command::new("/usr/sbin/diskutil")
            .args(["info", "-plist"])
            .arg(&p)
            .output()
            .ok()
            .and_then(|o| plist::from_bytes(&o.stdout).ok())
            .unwrap_or_default();
        let b = |k: &str| d.get(k).and_then(|v| v.as_boolean()).unwrap_or(false);
        let s = |k: &str| d.get(k).and_then(|v| v.as_string()).unwrap_or("").to_string();
        if b("Internal") && !b("RemovableMedia") {
            continue;
        }
        if s("BusProtocol") == "Disk Image" || s("VirtualOrPhysical") == "Virtual" {
            continue;
        }
        out.push(json!({"path": p, "name": n, "fs": s("FilesystemName"), "size": d.get("TotalSize").and_then(|v| v.as_unsigned_integer())}));
    }
    out
}

// ------------------------------------------------------------------------------------------------ the app's calls

fn job_reply(j: Arc<SJob>) -> Value {
    json!({"job": j.json()})
}

/// `sync.*` from the app (and `/api/sync/*` on the localhost listener): devices, library, config, job, contents,
/// plan / sync / wipe / contents / eject.
pub fn call(inner: &Arc<Inner>, m: &str, p: &Value) -> Result<Value, ApiError> {
    let s = &inner.sync;
    Ok(match m {
        "devices" => {
            let cfg = s.config();
            let busy = s.current().filter(|j| j.st.lock().unwrap().status == "running").map(|j| j.device.clone());
            let mut out = vec![crate::garmin::status(), fiio_status(&cfg)];
            for d in &mut out {
                d["busy"] = json!(busy.as_deref() == d["id"].as_str());
            }
            json!({"devices": out})
        }
        "library" => build(inner, p["force"].as_bool().unwrap_or(false))?.summary(),
        "config" => {
            let mut c = s.config();
            c.insert("xml_resolved".into(), Value::Null);
            c.insert("volumes".into(), json!(external_volumes()));
            c.insert("libmtp".into(), json!(crate::garmin::mtp_available()));
            c.insert("ffmpeg".into(), json!(true));
            Value::Object(c)
        }
        "config.set" => Value::Object(s.save_config(p.as_object().unwrap_or(&Map::new())).map_err(|e| ApiError::new(500, e))?),
        "job" => json!({"job": s.current().map(|j| j.json())}),
        "job.cancel" => {
            if let Some(j) = s.current() {
                j.cancel.store(true, Ordering::Relaxed);
            }
            json!({"ok": true})
        }
        "contents.cached" => json!({"contents": s.contents.lock().unwrap().get(p["dev"].as_str().unwrap_or("")).cloned()}),
        "wifi" => {
            let last: Value = std::fs::read(s.dir.join("fiio_wifi.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
            json!({"last": last, "paired": inner.pairing.device_names()})
        }
        "action" => action(inner, p["action"].as_str().unwrap_or(""), p["dev"].as_str().unwrap_or(""), &p["body"])?,
        _ => return Err(ApiError::new(404, format!("unknown sync method {m}"))),
    })
}

fn save_picks(inner: &Inner, lib: &SyncLib, body: &Value) {
    let Some(b) = body.as_object() else { return };
    if !b.contains_key("playlists") && !b.contains_key("scope") {
        return;
    }
    let mut upd = Map::new();
    if let Some(v) = b.get("playlists") {
        upd.insert(
            "fiio_playlists".into(),
            match v.as_array() {
                Some(a) => json!(a.iter().filter_map(Value::as_str).filter(|n| lib.meta.iter().any(|m| m.name == *n)).collect::<Vec<_>>()),
                None => Value::Null,
            },
        );
    }
    if let Some(sc) = b.get("scope").and_then(Value::as_str).filter(|s| *s == "library" || *s == "playlists") {
        upd.insert("fiio_scope".into(), json!(sc));
    }
    let _ = inner.sync.save_config(&upd);
}

fn action(inner: &Arc<Inner>, action: &str, dev: &str, body: &Value) -> Result<Value, ApiError> {
    if dev != "garmin" && dev != "fiio" {
        return Err(ApiError::new(404, "unknown device"));
    }
    if dev == "garmin" {
        return crate::garmin::action(inner, action, body);
    }
    let name = "FiiO card";
    let s = &inner.sync;
    let j = match action {
        "contents" => {
            let inn = inner.clone();
            s.start("contents", dev, &format!("Reading {name}"), move |j| {
                let c = fiio_contents(&inn.sync.config(), j)?;
                inn.sync.contents.lock().unwrap().insert("fiio".into(), c.clone());
                Ok(c)
            })?
        }
        "plan" => {
            let lib = build(inner, false)?;
            save_picks(inner, &lib, body);
            let inn = inner.clone();
            s.start("plan", dev, &format!("Previewing {name} sync"), move |j| Ok(fiio_plan(&lib, &inn.sync.config(), j)?.summary))?
        }
        "sync" => {
            let lib = build(inner, false)?;
            save_picks(inner, &lib, body);
            let inn = inner.clone();
            s.start("sync", dev, &format!("Syncing {name}"), move |j| fiio_apply(&inn, &lib, &inn.sync.config(), j))?
        }
        "wipe" => {
            if body["confirm"].as_str() != Some("DELETE") {
                return Err(ApiError::new(400, "confirmation missing"));
            }
            let inn = inner.clone();
            s.start("wipe", dev, &format!("Deleting all music on {name}"), move |j| fiio_wipe(&inn.sync.config(), j))?
        }
        "eject" => {
            let m = mount_point(&s.config());
            let o = std::process::Command::new("/usr/sbin/diskutil").arg("eject").arg(&m).output().map_err(|e| ApiError::new(500, e.to_string()))?;
            if !o.status.success() {
                let msg = String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).trim().to_string();
                return Err(ApiError::new(500, msg));
            }
            return Ok(json!({"ok": true}));
        }
        _ => return Err(ApiError::new(404, "unknown action")),
    };
    Ok(job_reply(j))
}

// ------------------------------------------------------------------------------------------------ HTTP

/// `/api/card/*` (the FiiO card over Wi-Fi: paired players, or this Mac) and `/api/sync/*` (this Mac only).
pub fn http(inner: &Arc<Inner>, r: &Req, segs: &[&str]) -> Result<crate::http::Resp, ApiError> {
    use crate::http::Resp;
    let ok = |v: Value| Ok(Resp::Json(200, v));
    match (r.method.as_str(), segs) {
        ("GET", ["api", "card", "manifest"]) => {
            r.local_only(true)?;
            let lib = build(inner, false)?;
            let cfg = inner.sync.config();
            let w = wanted(&lib, &cfg).map_err(|e| ApiError::new(409, e))?;
            let root = r.q("music").filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| cfg["fiio_android_root"].as_str().unwrap_or("").to_string());
            let root = root.trim_end_matches('/').to_string();
            {
                let mut sv = inner.sync.served.lock().unwrap();
                sv.clear();
                sv.extend(w.want.iter().map(|(k, rec)| (k.clone(), rec.path.clone().unwrap())));
            }
            let on_card: HashSet<&String> = w.mirror.values().filter_map(|x| x.rel.as_ref()).collect();
            let mut art: Vec<&String> = lib.sid_by_rel.iter().filter(|(rel, _)| on_card.contains(rel)).map(|(_, s)| s).collect();
            art.sort();
            let mut orphans: Vec<&String> = w.orphans.iter().collect();
            orphans.sort();
            ok(json!({
                "version": 1,
                "files": w.want.iter().map(|(k, rec)| json!({"card": k, "size": rec.size})).collect::<Vec<_>>(),
                "keep": orphans,
                "playlists": w.playlists.iter().map(|(n, ids)| {
                    let e: Vec<&Rec> = ids.iter().filter_map(|i| lib.syncable(i)).collect();
                    json!({"file": format!("{n}.m3u8"), "text": render(&e, &root)})
                }).collect::<Vec<_>>(),
                "art": art,
                "bytes": w.want.values().map(|x| x.size).sum::<u64>(),
                "scope": cfg["fiio_scope"].as_str().unwrap_or("library"),
            }))
        }
        ("GET", ["api", "card", "file"]) => {
            r.local_only(true)?;
            let k = r.q("k").unwrap_or("").to_string();
            let mut path = inner.sync.served.lock().unwrap().get(&k).cloned();
            if path.is_none() {
                // the app restarted since the player asked: work the selection out again
                if let Ok(lib) = build(inner, false) {
                    if let Ok(w) = wanted(&lib, &inner.sync.config()) {
                        let mut sv = inner.sync.served.lock().unwrap();
                        sv.extend(w.want.iter().map(|(k, rec)| (k.clone(), rec.path.clone().unwrap())));
                        path = sv.get(&k).cloned();
                    }
                }
            }
            match path.filter(|p| Path::new(p).is_file()) {
                Some(p) => Ok(Resp::File { path: PathBuf::from(p), mime: "application/octet-stream".into(), extra: vec![] }),
                None => Err(ApiError::new(404, "not in the card's selection any more: sync again")),
            }
        }
        ("GET", ["api", "card", "library"]) => {
            r.local_only(true)?;
            let lib = build(inner, false)?;
            let w = wanted(&lib, &inner.sync.config()).map_err(|e| ApiError::new(409, e))?;
            ok(app_payload(inner, &lib, &w.mirror, &w.playlists).map_err(|e| ApiError::new(503, e))?)
        }
        ("POST", ["api", "card", "report"]) => {
            r.local_only(true)?;
            let name = inner.pairing.device_name(&r.token).or_else(|| r.body["device"].as_str().map(str::to_string)).unwrap_or_else(|| "player".into());
            let mut rec = json!({"device": name.chars().take(60).collect::<String>(), "at": now_s()});
            for k in ["status", "note", "added", "added_bytes", "deleted", "playlists", "errors", "tracks", "free", "capacity", "pending_delete"] {
                if let Some(v) = r.body.get(k) {
                    rec[k] = v.clone();
                }
            }
            write_json(&inner.sync.dir.join("fiio_wifi.json"), &rec).map_err(|e| ApiError::new(500, e))?;
            ok(json!({"ok": true}))
        }
        (_, ["api", "sync", rest @ ..]) => {
            r.local_only(false)?;
            let v = match (r.method.as_str(), rest) {
                ("GET", ["wifi"]) => call(inner, "wifi", &json!({}))?,
                ("GET", ["devices"]) => call(inner, "devices", &json!({}))?,
                ("GET", ["library"]) => call(inner, "library", &json!({}))?,
                ("POST", ["library", "reload"]) => call(inner, "library", &json!({"force": true}))?,
                ("GET", ["config"]) => call(inner, "config", &json!({}))?,
                ("POST", ["config"]) => call(inner, "config.set", &r.body)?,
                ("GET", ["job"]) => call(inner, "job", &json!({}))?,
                ("POST", ["job", "cancel"]) => call(inner, "job.cancel", &json!({}))?,
                ("GET", ["contents", dev]) => call(inner, "contents.cached", &json!({"dev": dev}))?,
                ("POST", [action, dev]) => call(inner, "action", &json!({"action": action, "dev": dev, "body": r.body}))?,
                _ => return Err(ApiError::new(404, "Not Found")),
            };
            ok(v)
        }
        _ => Err(ApiError::new(404, "Not Found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_names() {
        assert_eq!(card_name("LOVE·LY/02 HOPE.aiff"), "LOVE.LY/02 HOPE.aiff");
        assert_eq!(card_name("Beyoncé/x.mp3"), "Beyoncé/x.mp3");
        assert_eq!(card_name("A – B/x.mp3"), "A - B/x.mp3");
        assert_eq!(card_name("a\u{2060}b"), "ab");
        assert_eq!(card_name("（x）"), "(x)");
        assert_eq!(card_name("a\u{00a0}b"), "a b");
        assert_eq!(card_name("a★b"), "a_b");
    }

    #[test]
    fn exfat() {
        let v = vec!["ok/x.mp3".to_string(), "bad:/x.mp3".to_string(), "dot./x.mp3".to_string()];
        assert_eq!(exfat_unsafe(v.iter()), vec!["bad:/x.mp3".to_string(), "dot./x.mp3".to_string()]);
    }

    #[test]
    fn m3u() {
        let r = Rec { artist: "A".into(), name: "T".into(), secs: 61, path: None, rel: None, card: Some("A/x.mp3".into()), size: 0 };
        assert_eq!(render(&[&r], "/sd/Music"), "#EXTM3U\n#EXTINF:61,A - T\n/sd/Music/A/x.mp3\n");
        assert_eq!(flatten(&["Gig".into(), "Warm/up".into()]), "Gig - Warm_up");
    }

    #[test]
    fn guard_refuses_outside() {
        let d = tempfile::tempdir().unwrap();
        let c = Card { root: realpath(d.path()) };
        assert!(c.guard(&d.path().join("Music/a/b.mp3")).is_ok());
        assert!(c.guard(Path::new("/tmp/elsewhere.mp3")).is_err());
        assert!(c.guard(&d.path().join("Music/../../x")).is_err());
        std::os::unix::fs::symlink("/tmp", d.path().join("link")).unwrap();
        assert!(c.guard(&d.path().join("link/x")).is_err());
    }
}
