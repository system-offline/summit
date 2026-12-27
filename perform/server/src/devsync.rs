//! Device sync (was src/summit/sync: api.py, common.py, library.py, fiio.py, rekordbox_sd.py, wifi.py).
//!
//! What devices get: Summit's library, its playlists and Liked, and the playlists made in the Music app (handed
//! over by the app, read through ITLibrary, read-only). rekordbox's XML export is no longer a source (rekordbox is
//! export-only since 2026-12-18).
//!
//! Every record is keyed by the file's path relative to the music folder ("rel"), which is also how the FiiO
//! card is laid out (`Music/<card_name(rel)>`). The card is written only through `Card`, which refuses any path
//! outside the card's root, and the music library or the drive it is on (`keepout`); the music library is only read.
//!
//! On the card, Summit replaces, renames, restamps and deletes only what it put there itself (`Record`,
//! Summit/wifi_files.json, shared with the player's own Wi-Fi sync, CardSync.kt). Everything else on the drive is the
//! user's: it stays, whatever its name, also in a wipe. `Card` checks this on every call, not its callers. A drive
//! Summit has never synced is only written to after the user has seen which one it is (`Card::drive`), and never wiped.
//!
//! What can't be read on the Mac now (a missing song, an unplugged drive, the Music app) never leaves the card:
//! missing songs stay (`Wanted::missing`), and a sync that doesn't know what was picked doesn't run (`SyncLib::hold`).
//! A sync copies first and deletes last, unless only the deleting makes room. Config is MusicSync's `config.json`, shared with the
//! standalone app as before.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use summit_core::keepout::{self, Protected, Target};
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

/// Summit/wifi_files.json: what Summit put on the card, as the player's Wi-Fi sync writes it too (CardSync.kt `Record`).
/// Paths from the card's root. `kept`: the user's own files, also where one has the name of a synced song.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Record {
    version: u32,
    files: BTreeSet<String>,
    kept: BTreeSet<String>,
    asked: BTreeSet<String>,
}

const RECORD: &str = "wifi_files.json";

/// The only way anything is written to or deleted from a card: every path must resolve inside its root, and a file
/// that is already there must be one that Summit put there.
pub struct Card {
    pub root: PathBuf,
    target: Target,
    /// Summit has synced this drive before.
    pub known: bool,
    /// The record as read, and what is Summit's on the card now (`key`s).
    record: Mutex<(Record, HashSet<String>)>,
}

impl Card {
    pub fn open(mount: &Path, protected: Protected) -> Result<Card, String> {
        let root = realpath(mount);
        if root == Path::new("/") || root.as_os_str().is_empty() {
            return Err(format!("refusing to treat {} as the card root", root.display()));
        }
        if !root.is_dir() {
            return Err(format!("card not mounted: {}", root.display()));
        }
        let dev = std::fs::metadata(&root).map(|m| m.dev()).ok();
        let pdev = root.parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.dev());
        if dev == pdev && !cfg!(test) {
            return Err(format!("not a mount point: {}\nPick the volume itself, e.g. /Volumes/Untitled", root.display()));
        }
        if std::fs::metadata(&root).map(|m| m.permissions().readonly()).unwrap_or(true) {
            return Err(format!("card is not writable: {} (an NTFS card mounts read-only on macOS; reformat as exFAT)", root.display()));
        }
        let target = Target::open(&root, protected)?;
        let app = root.join(APP_DIR);
        let read = |p: PathBuf| -> Result<Option<Vec<u8>>, String> {
            match std::fs::read(&p) {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("Can't read {}: {e}. Nothing was changed.", p.display())),
            }
        };
        let (rec, lib) = (read(app.join(RECORD))?, read(app.join("library.json"))?);
        let known = rec.is_some() || lib.is_some();
        let had_record = rec.is_some();
        // A damaged record claims nothing: too little is Summit's then, never too much.
        let record: Record = rec.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let kept: HashSet<String> = record.kept.iter().map(|f| key(f)).collect();
        let mut ours: HashSet<String> = record.files.iter().map(|f| key(f)).collect();
        // Cards synced before there was a record: their songs are listed in the app's library. Since then that list says
        // so ("recorded") and proves nothing: it also names the user's own songs. With the record lost, all is theirs.
        let lib: Value = lib.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let old = !had_record && !lib["card"]["recorded"].as_bool().unwrap_or(false);
        let listed = lib["card"]["files"].as_object().filter(|_| old).into_iter().flatten().filter_map(|(_, v)| v.as_str());
        ours.extend(listed.map(key).filter(|k| !kept.contains(k)));
        Ok(Card { root, target, known, record: Mutex::new((record, ours)) })
    }

    /// Which drive this is, as shown to the user and handed back with what they agreed to: another one mounted under
    /// the same name is not it.
    pub fn drive(&self) -> String {
        drive_id(&self.root)
    }

    fn rel(&self, p: &Path) -> Result<String, String> {
        Ok(nfc(&p.strip_prefix(&self.root).map_err(|_| format!("REFUSING to touch a path outside the card: {}", p.display()))?.to_string_lossy()))
    }

    /// Did Summit put this file on the card? (Its own folder's files by name, the rest by the record.)
    pub fn ours(&self, p: &Path) -> bool {
        let Ok(rel) = self.rel(p) else { return false };
        if let Some(f) = rel.strip_prefix("Summit/") {
            let f = f.strip_suffix(".part").unwrap_or(f);
            let id = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            return f == "library.json" || f == RECORD || f.strip_prefix("art/").and_then(|a| a.strip_suffix(".jpg")).is_some_and(id);
        }
        self.record.lock().unwrap().1.contains(&key(&rel))
    }

    /// The path for replacing, renaming or deleting what is there: only a file of Summit's own.
    fn own(&self, p: &Path) -> Result<PathBuf, String> {
        let g = self.guard(p)?;
        if std::fs::symlink_metadata(&g).is_ok() && !self.ours(&g) {
            return Err(format!("{} was not put there by Summit, so it stays as it is", p.display()));
        }
        Ok(g)
    }

    /// Take note, on the card, of files Summit is about to put there. Not of one that is there and isn't Summit's.
    fn claim(&self, files: &[PathBuf]) -> Result<(), String> {
        {
            let mut r = self.record.lock().unwrap();
            for f in files {
                let rel = self.rel(f)?;
                if r.1.contains(&key(&rel)) || std::fs::symlink_metadata(f).is_err() {
                    r.0.kept.retain(|k| key(k) != key(&rel));
                    r.1.insert(key(&rel));
                    r.0.files.insert(rel);
                }
            }
        }
        self.save_record()
    }

    /// Songs of the user's that a sync leaves alone though it knows them: never Summit's later either.
    fn keep(&self, files: &[PathBuf]) -> Result<(), String> {
        let mut r = self.record.lock().unwrap();
        for f in files {
            let rel = self.rel(f)?;
            if !r.1.contains(&key(&rel)) {
                r.0.kept.insert(rel);
            }
        }
        Ok(())
    }

    fn disown(&self, p: &Path) {
        if let Ok(k) = self.rel(p).map(|r| key(&r)) {
            let mut r = self.record.lock().unwrap();
            r.1.remove(&k);
            r.0.files.retain(|f| key(f) != k);
        }
    }

    /// Write the record: what is Summit's and still there, or about to be.
    fn save_record(&self) -> Result<(), String> {
        let rec = {
            let mut r = self.record.lock().unwrap();
            r.0.version = 1;
            let have: HashSet<String> = r.0.files.iter().map(|f| key(f)).collect();
            let old: Vec<String> = r.1.iter().filter(|k| !have.contains(*k)).cloned().collect();
            r.0.files.extend(old); // (from library.json, on the first sync with a record)
            r.0.clone()
        };
        self.write_text(&self.root.join(APP_DIR).join(RECORD), &serde_json::to_string(&rec).unwrap())
    }

    /// Forget files that are gone (deleted by the user, or never made it), so that one put there later is theirs.
    fn settle_record(&self) -> Result<(), String> {
        let gone: Vec<PathBuf> = {
            let r = self.record.lock().unwrap();
            r.1.iter().map(|k| self.root.join(k)).filter(|p| std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)).collect()
        };
        // (A card that tells capitals apart has them under their own spelling.)
        let names: HashSet<String> = { self.record.lock().unwrap().0.files.iter().filter(|f| self.root.join(f).exists()).map(|f| key(f)).collect() };
        for p in gone {
            if !self.rel(&p).is_ok_and(|r| names.contains(&key(&r))) {
                self.disown(&p);
            }
        }
        self.save_record()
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
        self.target.path(path)
    }

    /// Delete a file of Summit's, and the folders under Music/ that this leaves empty.
    pub fn unlink(&self, p: &Path) -> Result<(), String> {
        let g = self.own(p)?;
        std::fs::remove_file(&g).map_err(|e| e.to_string())?;
        self.disown(&g);
        // The ._ file macOS made for it, and only that.
        if let Some(n) = g.file_name() {
            let side = g.with_file_name(format!("._{}", n.to_string_lossy()));
            if is_apple_double(&side) {
                let _ = self.guard(&side).map(std::fs::remove_file);
            }
        }
        let music = self.root.join(MUSIC_DIR);
        let mut d = g.parent();
        while let Some(x) = d.filter(|x| x.starts_with(&music) && *x != music) {
            if self.guard(x).map(std::fs::remove_dir).is_ok_and(|r| r.is_ok()) {
                d = x.parent();
            } else {
                break;
            }
        }
        Ok(())
    }

    fn mkdirs(&self, d: &Path) -> Result<(), String> {
        std::fs::create_dir_all(self.guard(d)?).map_err(|e| e.to_string())
    }

    /// Copy src (anywhere, read only) to dst on the card through a .part file, keeping the mtime. A plain byte
    /// copy: no xattrs (they make exFAT grow ._ sidecar files). A file that is there and isn't Summit's stays.
    pub fn copy_in(&self, src: &Path, dst: &Path) -> Result<(), String> {
        self.own(dst)?;
        if !self.ours(dst) {
            return Err(format!("{} has no record", dst.display()));
        }
        self.mkdirs(dst.parent().ok_or("no parent")?)?;
        let tmp = PathBuf::from(format!("{}.part", dst.display()));
        self.guard(&tmp)?;
        let r = (|| -> std::io::Result<()> {
            let mut i = std::fs::File::open(src)?;
            // (left by a copy of Summit's that was cut short: `dst` is Summit's)
            match std::fs::remove_file(&tmp) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut o = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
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
            let _ = self.guard(&tmp).map(std::fs::remove_file);
        }
        r.map_err(|e| e.to_string())
    }

    pub fn rename(&self, src: &Path, dst: &Path) -> Result<(), String> {
        self.own(src)?;
        self.guard(dst)?;
        // Another file there stays; the same one under other capitals is just spelled anew.
        let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        if std::fs::symlink_metadata(dst).is_ok() && id(src) != id(dst) {
            return Err(format!("{} is already there", dst.display()));
        }
        self.mkdirs(dst.parent().ok_or("no parent")?)?;
        std::fs::rename(src, dst).map_err(|e| e.to_string())?;
        self.disown(src);
        let rel = self.rel(dst)?;
        let mut r = self.record.lock().unwrap();
        r.1.insert(key(&rel));
        r.0.files.insert(rel);
        Ok(())
    }

    pub fn restamp(&self, src: &Path, dst: &Path) -> Result<(), String> {
        let m = std::fs::metadata(src).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        let f = std::fs::OpenOptions::new().write(true).open(self.own(dst)?).map_err(|e| e.to_string())?;
        f.set_modified(m).map_err(|e| e.to_string())
    }

    pub fn write_text(&self, p: &Path, text: &str) -> Result<(), String> {
        self.own(p)?;
        if !self.ours(p) {
            return Err(format!("{} has no record", p.display()));
        }
        self.mkdirs(p.parent().ok_or("no parent")?)?;
        // Whole or not at all: the record above all.
        let tmp = PathBuf::from(format!("{}.part", p.display()));
        self.guard(&tmp)?;
        let r = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|_| f.sync_all())).and_then(|_| std::fs::rename(&tmp, p));
        r.map_err(|e| e.to_string())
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

    /// The ._ files macOS made beside Summit's own files (the player lists them as broken songs).
    pub fn sidecars(&self) -> Vec<PathBuf> {
        [MUSIC_DIR, PLAYLIST_DIR, APP_DIR]
            .iter()
            .flat_map(|d| walkdir::WalkDir::new(self.root.join(d)))
            .flatten()
            .filter(|e| e.file_type().is_file())
            .filter(|e| e.file_name().to_string_lossy().strip_prefix("._").is_some_and(|n| self.ours(&e.path().with_file_name(n))))
            .map(|e| e.path().to_path_buf())
            .filter(|p| is_apple_double(p))
            .collect()
    }

    fn clear_sidecars(&self) {
        for p in self.sidecars() {
            let _ = self.guard(&p).map(std::fs::remove_file);
        }
    }
}

/// How the record's paths are compared: accents composed, without capitals (as the player does).
fn key(rel: &str) -> String {
    fold(&nfc(rel))
}

/// A ._ file as macOS writes them (AppleDouble), not a song that happens to be named so.
fn is_apple_double(p: &Path) -> bool {
    let mut b = [0u8; 4];
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
        && std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok()
        && b == [0x00, 0x05, 0x16, 0x07]
}

fn drive_id(root: &Path) -> String {
    let m = std::fs::metadata(root).ok();
    let (dev, ino) = m.as_ref().map(|m| (m.dev(), m.ino())).unwrap_or_default();
    format!("{}|{dev}|{ino}|{}", root.display(), free_and_capacity(root).1)
}

fn has_summit(root: &Path) -> bool {
    ["library.json", RECORD].iter().any(|f| root.join(APP_DIR).join(f).is_file())
}

pub fn free_and_capacity(p: &Path) -> (f64, f64) {
    keepout::space(p).map(|s| (s.free as f64, s.capacity as f64)).unwrap_or((0.0, 0.0))
}

/// Where nothing may be written: the watched music folders, `~/Music`, and device sync's own music folder.
pub fn protected(inner: &Inner) -> Result<Protected, String> {
    let root = expand(inner.sync.config()["library_root"].as_str().unwrap_or(""));
    Protected::load(&inner.db, &[root]).map_err(|e| e.to_string())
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
    /// As `step` in a part that has to finish once begun: a cancel waits.
    pub fn tell(&self, msg: impl Into<String>, done: usize, total: usize) {
        let mut s = self.st.lock().unwrap();
        s.message = msg.into();
        s.done = done;
        s.total = total;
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
    /// The file to copy. None: it can't be read on this Mac now.
    pub path: Option<String>,
    /// None: outside the music folder.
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
    /// Why the card / the watch may not be changed: Summit doesn't know what the Music app's playlists hold.
    pub hold: Option<String>,
    pub hold_garmin: Option<String>,
    /// The Music app's playlists couldn't be read this time (the last ones read are used, if any).
    pub music_unread: bool,
    pub sid_by_rel: HashMap<String, String>,
    pub itunes: Value,
}

impl SyncLib {
    pub fn syncable(&self, id: &str) -> Option<&Rec> {
        self.tracks.get(id).filter(|r| r.path.is_some())
    }

    /// As `syncable`, and the songs that are missing on this Mac.
    pub fn known(&self, id: &str) -> Option<&Rec> {
        self.tracks.get(id).filter(|r| r.rel.is_some())
    }

    /// (tracks for the card, the missing ones too, playlists) for the picked names (None: all) and scope "library" | "playlists".
    pub fn selection(&self, names: Option<&HashSet<String>>, scope: &str) -> (BTreeMap<String, Rec>, Vec<(String, Vec<String>)>) {
        let pls: Vec<(String, Vec<String>)> =
            self.meta.iter().filter(|p| names.is_none_or(|n| n.contains(&p.name))).map(|p| (p.name.clone(), p.ids.clone())).collect();
        let mut out = BTreeMap::new();
        if scope != "playlists" {
            for i in &self.mirror {
                if let Some(r) = self.known(i) {
                    out.insert(i.clone(), r.clone());
                }
            }
        }
        for (_, ids) in &pls {
            for i in ids {
                if let Some(r) = self.known(i) {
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
                self.known(i).and_then(|r| r.rel.as_ref()).and_then(|rel| self.sid_by_rel.get(rel).cloned())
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
            "library_root": self.root, "hold": self.hold, "rekordbox": null, "itunes": self.itunes,
            "tracks": self.tracks.values().filter(|r| r.path.is_some()).count(),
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
    let (files, missing, playlists, folders, liked) = inner.db.read(|c| {
        Ok((phone::track_files(c)?, phone::missing_files(c)?, summit_core::compat::playlists(c)?, summit_core::compat::folders(c)?, summit_core::compat::liked(c)?))
    })?;
    let mut index = inner.sync.index(&root_p, force);
    if files.iter().any(|t| nfc(&t.path).strip_prefix(&root).is_some_and(|r| !index.contains_key(&fold(r)))) {
        index = inner.sync.index(&root_p, true);
    }
    let mut tracks: HashMap<String, Rec> = HashMap::new();
    let mut counts = (0usize, 0usize, 0usize);
    let wanted: HashSet<&str> =
        playlists.iter().flat_map(|p| p["ids"].as_array().into_iter().flatten().filter_map(Value::as_str)).chain(liked.iter().map(String::as_str)).collect();
    // A song that can't be read now, by where it belongs.
    let lost = |path: &str, artist: &str, name: &str, secs: i64| -> Rec {
        let rel = nfc(path).strip_prefix(&root).map(str::to_string);
        Rec { artist: artist.into(), name: name.into(), secs, path: None, card: rel.as_deref().map(card_name), rel, size: 0 }
    };
    let mut by_rel: HashMap<String, String> = HashMap::new();
    for t in &missing {
        let r = lost(&t.path, &t.artist, &t.title, t.duration_s as i64);
        if let Some(rel) = &r.rel {
            by_rel.insert(rel.clone(), format!("s:{}", t.uid));
        }
        if wanted.contains(t.uid.as_str()) {
            counts.2 += 1;
        }
        tracks.insert(format!("s:{}", t.uid), r);
    }
    for t in &files {
        match record(&t.path, &t.artist, &t.title, t.duration_s as i64, &root, &index, Some(t.size)) {
            Ok(r) => {
                by_rel.insert(r.rel.clone().unwrap(), format!("s:{}", t.uid));
                tracks.insert(format!("s:{}", t.uid), r);
            }
            Err(why) => {
                if wanted.contains(t.uid.as_str()) {
                    if why == "outside" {
                        counts.1 += 1;
                    } else {
                        counts.2 += 1;
                    }
                }
                let r = lost(&t.path, &t.artist, &t.title, t.duration_s as i64);
                if let Some(rel) = &r.rel {
                    by_rel.insert(rel.clone(), format!("s:{}", t.uid));
                }
                tracks.insert(format!("s:{}", t.uid), r);
            }
        }
    }
    // the Music app's playlists
    let mut music = inner.music.read().unwrap().clone();
    let reported = inner.music_status.read().unwrap().clone();
    let music_unread = reported.is_null() || !reported["error"].is_null();
    let mut never_read = false;
    if music_unread && music.is_empty() {
        match inner.sync.last_music() {
            Some(m) => music = m,
            None => never_read = true,
        }
    }
    let mut it_lists = vec![];
    for (parts, paths) in &music {
        let mut ids = vec![];
        for p in paths {
            let stem = Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let rec = match record(p, "", &stem, 0, &root, &index, None) {
                Ok(r) => r,
                Err("missing") => lost(p, "", &stem, 0),
                Err(_) => continue,
            };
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
    // Picks that can't be looked up: a sync now would take their songs off the device.
    let unknown = |k: &str| cfg[k].as_array().is_some_and(|a| a.iter().filter_map(Value::as_str).any(|n| !meta.iter().any(|m| m.name == n)));
    let why = never_read.then(|| {
        let why = reported["error"].as_str().unwrap_or("they haven't been read yet");
        format!("Summit can't read the Music app's playlists ({why}), so it doesn't know which songs belong on the device. Nothing was changed. Open Sync and press Reload playlists.")
    });
    let hold = why.clone().filter(|_| cfg["fiio_playlists"].is_null() || unknown("fiio_playlists"));
    let hold_garmin = why.filter(|_| unknown("garmin_playlists"));
    let itunes = if !reported.is_null() {
        reported
    } else if music.is_empty() {
        json!({"error": "The Music app's playlists haven't been read yet (Summit reads them when you open Sync).", "playlists": 0, "tracks": 0})
    } else {
        json!({"error": null, "playlists": it_count, "tracks": music.iter().map(|m| m.1.len()).sum::<usize>()})
    };
    Ok(SyncLib { root, tracks, meta, mirror, counts, hold, hold_garmin, music_unread, sid_by_rel, itunes })
}

// ------------------------------------------------------------------------------------------------ FiiO card

impl Sync {
    /// The Music app's playlists as last read: what a sync goes by while the app can't be read.
    pub fn keep_music(&self, lists: &[(Vec<String>, Vec<String>)]) -> Result<(), String> {
        write_json(&self.dir.join("music_playlists.json"), &json!({"at": now_s(), "playlists": lists}))
    }

    fn last_music(&self) -> Option<Vec<(Vec<String>, Vec<String>)>> {
        let mut v: Value = std::fs::read(self.dir.join("music_playlists.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())?;
        serde_json::from_value(v["playlists"].take()).ok()
    }
}

fn mount_point(cfg: &Map<String, Value>) -> PathBuf {
    realpath(&expand(cfg["fiio_mount"].as_str().unwrap_or("/Volumes/Untitled")))
}

pub fn fiio_status(cfg: &Map<String, Value>, protected: &Protected) -> Value {
    let m = mount_point(cfg);
    let there = m.is_dir() && is_mount(&m);
    let connected = there && protected.library_at(&m).is_none();
    let mut out = json!({"id": "fiio", "name": "FiiO MicroSD", "kind": "MicroSD card", "connected": connected,
                         "mount": m, "detail": if connected { m.display().to_string() } else { format!("Insert the card (expects {})", m.display()) }});
    if there && !connected {
        out["detail"] = json!(format!("{} holds your music library. Summit never writes there: pick the card's drive in Settings › Devices.", m.display()));
    }
    if connected {
        let (free, cap) = free_and_capacity(&m);
        out["free"] = json!(free);
        out["capacity"] = json!(cap);
        out["drive"] = json!(drive_id(&m));
        out["known"] = json!(has_summit(&m));
        out["writable"] = json!(!std::fs::metadata(&m).map(|x| x.permissions().readonly()).unwrap_or(true));
    }
    out
}

pub fn is_mount(p: &Path) -> bool {
    let dev = std::fs::metadata(p).map(|m| m.dev()).ok();
    let pdev = p.parent().and_then(|q| std::fs::metadata(q).ok()).map(|m| m.dev());
    dev.is_some() && dev != pdev
}

fn card(inner: &Inner, cfg: &Map<String, Value>) -> Result<Card, String> {
    Card::open(&mount_point(cfg), protected(inner)?)
}

fn count_m3u(p: &Path) -> Option<usize> {
    let s = std::fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&s).lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count())
}

pub fn fiio_contents(inner: &Inner, cfg: &Map<String, Value>, job: &SJob) -> Result<Value, String> {
    let c = card(inner, cfg)?;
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
    /// Picked songs that are missing on this Mac (card paths): what the card has of them stays.
    pub missing: HashSet<String>,
    /// Every picked song's place in the library, missing ones too.
    pub rels: HashSet<String>,
}

/// What the card should hold, cable or Wi-Fi: card path under Music/ → record.
pub fn wanted(lib: &SyncLib, cfg: &Map<String, Value>) -> Result<Wanted, String> {
    if let Some(h) = &lib.hold {
        return Err(h.clone());
    }
    let (picked, playlists) = picked(lib, cfg);
    let mut want = BTreeMap::new();
    let mut origin: HashMap<String, String> = HashMap::new();
    let mut missing = HashSet::new();
    let mut rels = HashSet::new();
    for r in picked.values() {
        let (Some(card), Some(rel)) = (r.card.clone(), r.rel.clone()) else { continue };
        rels.insert(rel.clone());
        if r.path.is_none() {
            missing.insert(card);
            continue;
        }
        let prev = origin.entry(fold(&card)).or_insert_with(|| rel.clone()).clone();
        if prev != rel {
            return Err(format!("Two tracks map to the same card path {card:?}:\n{prev}\n{rel}\nRename one of them in Music.app."));
        }
        want.insert(card, r.clone());
    }
    let bad = exfat_unsafe(want.keys());
    if let Some(b) = bad.first() {
        return Err(format!("{} paths contain characters exFAT cannot store, e.g. {b:?}. Rename them in Music.app.", bad.len()));
    }
    Ok(Wanted { want, playlists, missing, rels })
}

pub struct Plan {
    pub want: BTreeMap<String, String>,
    pub have: BTreeMap<String, PathBuf>,
    pub to_add: Vec<String>,
    pub to_touch: Vec<(String, PathBuf)>,
    pub to_delete: Vec<String>,
    pub to_rename: Vec<(String, String)>,
    pub stale: Vec<String>,
    /// The user's own files that have the name of a picked song or playlist: they stay (paths on the card).
    pub yours: Vec<PathBuf>,
    pub pl_delete: Vec<String>,
    pub playlists: Vec<(String, Vec<String>)>,
    pub rels: HashSet<String>,
    pub android_root: String,
    /// The new songs only fit once the deleted ones are gone.
    pub tight: bool,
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

pub fn fiio_plan(inner: &Inner, lib: &SyncLib, cfg: &Map<String, Value>, job: &SJob) -> Result<Plan, String> {
    let c = card(inner, cfg)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    job.step("Comparing library with card…", None, None)?;
    let w = wanted(lib, cfg)?;
    let want: BTreeMap<String, String> = w.want.iter().map(|(k, r)| (k.clone(), r.path.clone().unwrap())).collect();
    let have = c.audio(&music);
    let have_ci: HashMap<String, String> = have.keys().map(|r| (fold(r), r.clone())).collect();
    let (mut to_add, mut to_touch, mut unchanged, mut yours) = (vec![], vec![], 0usize, vec![]);
    for (rel, src) in &want {
        let Some(dst) = have_ci.get(&fold(rel)).map(|r| &have[r]) else {
            // (also there where the scan doesn't look: a link, a folder)
            if std::fs::symlink_metadata(music.join(rel)).is_ok() {
                yours.push(music.join(rel));
            } else {
                to_add.push(rel.clone());
            }
            continue;
        };
        if !c.ours(dst) {
            yours.push(dst.clone()); // the user's own file of that name
            continue;
        }
        let (s, d) = (std::fs::metadata(src), std::fs::metadata(dst));
        match (s, d) {
            (Ok(s), Ok(d)) if s.len() == d.len() => {
                unchanged += 1;
                if s.mtime() != d.mtime() {
                    to_touch.push((src.clone(), dst.clone()));
                }
            }
            (Err(_), Ok(_)) => unchanged += 1, // gone from the Mac this minute: the card's copy stays
            _ => to_add.push(rel.clone()),
        }
    }
    let orphan_ci: HashSet<String> = w.missing.iter().map(|r| fold(r)).collect();
    let want_ci: HashSet<String> = want.keys().map(|r| fold(r)).collect();
    let keep: HashSet<&String> = have.keys().filter(|r| orphan_ci.contains(&fold(r))).collect();
    let left_selection: Vec<String> = have.keys().filter(|r| !want_ci.contains(&fold(r)) && !keep.contains(r)).cloned().collect();
    // Only what Summit put there goes.
    let (mut to_delete, not_ours): (Vec<String>, Vec<String>) = left_selection.into_iter().partition(|r| c.ours(&have[r]));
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
    let stale: Vec<String> = list_playlist_files(&music).into_iter().filter(|f| c.ours(&music.join(f))).collect();
    let new_names: HashSet<String> = w.playlists.iter().map(|(n, _)| fold(&format!("{n}.m3u8"))).collect();
    let pl_delete: Vec<String> = list_playlist_files(&docs).into_iter().filter(|f| !new_names.contains(&fold(f)) && c.ours(&docs.join(f))).collect();
    for (n, _) in &w.playlists {
        let f = docs.join(format!("{n}.m3u8"));
        if std::fs::symlink_metadata(&f).is_ok() && !c.ours(&f) {
            yours.push(f);
        }
    }
    let (free, block) = keepout::space(&c.root).map(|s| (s.free, s.block)).unwrap_or((0, 4096));
    let copies: Vec<(u64, u64)> = to_add.iter().map(|r| (size(Path::new(&want[r])), have_ci.get(&fold(r)).map(|h| size(&have[h])).unwrap_or(0))).collect();
    // playlists, the app's library and cover art
    let extra = if to_add.is_empty() { 0 } else { 8 * 1024 * 1024 + (want.len() as u64) * 1024 };
    let up = |n: u64| n.div_ceil(block) * block;
    let freed: u64 = to_delete.iter().map(|r| up(size(&have[r]))).sum::<u64>() + junk.iter().map(|p| up(size(p))).sum::<u64>();
    let now = keepout::fits(free, block, copies.iter().copied(), extra);
    let fits = now || keepout::fits(free + freed, block, copies.iter().copied(), extra);
    let net = add_bytes as f64 - del_bytes as f64 - junk_bytes as f64;
    let android_root = cfg["fiio_android_root"].as_str().unwrap_or("/storage/external_sd/Music").trim_end_matches('/').to_string();
    let summary = json!({
        "unchanged": unchanged, "add": to_add.len(), "add_bytes": add_bytes, "delete": to_delete.len(), "delete_bytes": del_bytes,
        "rename": to_rename.len(), "kept_orphans": keep.len(), "tracks": want.len(), "playlists_write": w.playlists.len(),
        "playlists_delete": pl_delete.len() + stale.len(), "sidecars": junk.len(), "sidecar_bytes": junk_bytes,
        "free": free, "net": net, "fits": fits, "delete_first": fits && !now,
        "drive": c.drive(), "drive_path": c.root, "drive_known": c.known, "capacity": free_and_capacity(&c.root).1,
        "yours": yours.len() + not_ours.len(), "yours_sample": yours.iter().filter_map(|p| c.rel(p).ok()).chain(not_ours.iter().map(|r| format!("{MUSIC_DIR}/{r}"))).take(15).collect::<Vec<_>>(),
        "add_sample": to_add.iter().take(15).collect::<Vec<_>>(), "delete_sample": to_delete.iter().take(15).collect::<Vec<_>>(),
        "skipped_streaming": lib.counts.0, "skipped_missing": lib.counts.2, "skipped_outside": lib.counts.1,
    });
    Ok(Plan { want, have, to_add, to_touch, to_delete, to_rename, stale, yours, pl_delete, playlists: w.playlists, rels: w.rels, android_root, tight: fits && !now, summary })
}

/// Refuse a drive that isn't the one the user was shown.
fn same_drive(c: &Card, agreed: Option<&str>) -> Result<(), String> {
    match agreed {
        Some(d) if d == c.drive() => Ok(()),
        Some(_) => Err("The card was changed or put in again since you looked. Nothing was changed: look again.".into()),
        None if c.known => Ok(()),
        None => Err(format!("Summit has never synced {}. Preview the sync first, to see which drive it is. Nothing was changed.", c.root.display())),
    }
}

/// `agreed`: the drive (`Card::drive`) the user saw in the preview.
pub fn fiio_apply(inner: &Inner, lib: &SyncLib, cfg: &Map<String, Value>, agreed: Option<&str>, job: &SJob) -> Result<Value, String> {
    same_drive(&card(inner, cfg)?, agreed)?;
    let p = fiio_plan(inner, lib, cfg, job)?;
    if p.summary["fits"] == json!(false) {
        return Err(format!(
            "Not enough space on the card: need {} more, {} is free. Nothing was changed.",
            human(p.summary["net"].as_f64().unwrap_or(0.0)),
            human(p.summary["free"].as_f64().unwrap_or(0.0))
        ));
    }
    let c = card(inner, cfg)?;
    same_drive(&c, agreed)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    let total = p.to_rename.len() + p.to_add.len() + p.to_delete.len() + p.playlists.len();
    let (mut n, mut errors, mut copied, mut copied_bytes) = (0usize, 0usize, 0usize, 0u64);

    // The record before the files: whatever happens next, Summit knows which are its own.
    c.keep(&p.yours)?;
    let coming = p.to_add.iter().map(|r| music.join(r)).chain(p.playlists.iter().map(|(n, _)| docs.join(format!("{n}.m3u8"))));
    c.claim(&coming.collect::<Vec<_>>())?;
    for f in &p.yours {
        job.note(format!("left alone, not put there by Summit: {}", c.rel(f)?));
    }

    // The playlists and the Summit app's library, listing only songs that are on the card and not in `leaving`. Not
    // cancelled halfway: together they are what the player shows.
    let write_lists = |n: &mut usize, leaving: &HashSet<String>| -> Result<usize, String> {
        let on_card = |card: &str| !leaving.contains(&fold(card)) && music.join(card).is_file();
        for (name, ids) in &p.playlists {
            *n += 1;
            job.tell(format!("Writing playlist {name}"), (*n).min(total), total);
            let entries: Vec<&Rec> = ids.iter().filter_map(|i| lib.known(i)).filter(|r| r.card.as_deref().is_some_and(on_card)).collect();
            let f = docs.join(format!("{name}.m3u8"));
            if c.ours(&f) {
                c.write_text(&f, &render(&entries, &p.android_root))?;
            }
        }
        let rels: HashSet<String> = p.rels.iter().filter(|r| on_card(&card_name(r))).cloned().collect();
        write_app_library(inner, &c, lib, &rels, &p.playlists, job)
    };
    // Songs and playlists that left the selection. Returns how many songs went.
    let remove = |n: &mut usize, errors: &mut usize| -> Result<usize, String> {
        for f in &p.pl_delete {
            match c.unlink(&docs.join(f)) {
                Ok(_) => job.note(format!("- playlist {f}")),
                Err(e) => {
                    *errors += 1;
                    job.note(format!("FAIL delete playlist {f}: {e}"));
                }
            }
        }
        for f in &p.stale {
            let _ = c.unlink(&music.join(f));
        }
        let mut gone = 0;
        for rel in &p.to_delete {
            *n += 1;
            job.step(format!("Deleting {rel}"), Some(*n), Some(total))?;
            match c.unlink(&p.have[rel]) {
                Ok(_) => {
                    gone += 1;
                    job.note(format!("- {rel}"));
                }
                Err(e) => {
                    *errors += 1;
                    job.note(format!("FAIL delete {rel}: {e}"));
                }
            }
        }
        Ok(gone)
    };

    let mut deleted = 0;
    if p.tight {
        job.note("The new songs only fit once the ones that left are gone: those are deleted first.");
        let leaving: HashSet<String> = p.to_delete.iter().map(|r| fold(r)).collect();
        write_lists(&mut 0, &leaving)?;
        c.clear_sidecars();
        deleted = remove(&mut n, &mut errors)?;
    }
    let mut card_failed = 0usize;
    for rel in &p.to_add {
        n += 1;
        job.step(format!("Copying {rel}"), Some(n), Some(total))?;
        let (src, dst) = (Path::new(&p.want[rel]), music.join(rel));
        match c.copy_in(src, &dst) {
            Ok(_) => {
                copied += 1;
                copied_bytes += std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                job.note(format!("+ {rel}"));
            }
            Err(e) => {
                errors += 1;
                if std::fs::File::open(src).is_ok() {
                    card_failed += 1;
                }
                job.note(format!("FAIL copy {rel}: {e}"));
            }
        }
    }
    let mut renamed = 0;
    for (old, new) in &p.to_rename {
        n += 1;
        job.tell(format!("Renaming {new}"), n, total);
        match c.rename(&p.have[old], &music.join(new)) {
            Ok(_) => {
                renamed += 1;
                job.note(format!("renamed  {old} -> {new}"));
            }
            Err(e) => {
                errors += 1;
                job.note(format!("FAIL rename {old}: {e}"));
            }
        }
    }
    for (src, dst) in &p.to_touch {
        let _ = c.restamp(Path::new(src), dst);
    }
    let app_tracks = write_lists(&mut n, &HashSet::new())?;
    let mut held = 0;
    if card_failed > 0 && !p.tight {
        held = p.to_delete.len();
        job.note(format!("{card_failed} songs couldn't be written to the card, so nothing was deleted from it."));
    } else if !p.tight {
        deleted = remove(&mut n, &mut errors)?;
    }
    write_app_art(inner, &c, lib, &p.rels, job)?;
    job.step("Cleaning up sidecar files…", None, None)?;
    c.settle_record()?;
    c.clear_sidecars();
    let (free, _) = free_and_capacity(&c.root);
    Ok(json!({"copied": copied, "copied_bytes": copied_bytes, "deleted": deleted, "held": held, "renamed": renamed,
              "yours": p.summary["yours"], "playlists": p.playlists.len(), "errors": errors, "app_tracks": app_tracks, "free": free}))
}

/// Delete what Summit put on the card, and nothing else. `agreed`: the drive the user saw when they said so.
pub fn fiio_wipe(inner: &Inner, cfg: &Map<String, Value>, agreed: Option<&str>, job: &SJob) -> Result<Value, String> {
    let c = card(inner, cfg)?;
    if !c.known {
        return Err(format!("Summit has never put music on {}, so there is nothing of its own to delete. Nothing was changed.", c.root.display()));
    }
    if agreed.is_none() {
        return Err("Which drive? Nothing was changed.".into());
    }
    same_drive(&c, agreed)?;
    let music = c.root.join(MUSIC_DIR);
    let docs = c.root.join(PLAYLIST_DIR);
    let mut items: Vec<PathBuf> = c.audio(&music).into_values().collect();
    for d in [&docs, &music] {
        items.extend(list_playlist_files(d).into_iter().map(|f| d.join(f)));
    }
    let all = items.len();
    items.retain(|p| c.ours(p));
    let left = all - items.len();
    c.clear_sidecars();
    let total = items.len();
    let mut errors = 0;
    let mut run = || -> Result<(), String> {
        for (i, p) in items.iter().enumerate() {
            job.step(format!("Deleting {}", p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()), Some(i + 1), Some(total))?;
            if let Err(e) = c.unlink(p) {
                errors += 1;
                job.note(format!("FAIL {}: {e}", p.display()));
            }
        }
        Ok(())
    };
    let r = run();
    // The record stays with the card: a song that couldn't go is still Summit's. The player's library last.
    c.settle_record()?;
    r?;
    let lib = c.root.join(APP_DIR).join("library.json");
    if lib.exists() {
        if let Err(e) = c.unlink(&lib) {
            errors += 1;
            job.note(format!("FAIL {}: {e}", lib.display()));
        }
    }
    c.clear_sidecars();
    if left > 0 {
        job.note(format!("{left} songs and playlists that Summit didn't put there were left alone."));
    }
    Ok(json!({"deleted": total.saturating_sub(errors), "errors": errors, "left": left, "free": free_and_capacity(&c.root).0}))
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
pub fn app_payload(inner: &Inner, lib: &SyncLib, on_card: &HashSet<String>, playlists: &[(String, Vec<String>)]) -> Result<Value, String> {
    let mut payload = inner.db.read(|c| phone::library(c, &phone::Ids::load(c)?)).map_err(|e| e.to_string())?;
    let files: BTreeMap<&String, String> =
        lib.sid_by_rel.iter().filter(|(rel, _)| on_card.contains(*rel)).map(|(rel, sid)| (sid, format!("{MUSIC_DIR}/{}", card_name(rel)))).collect();
    payload["card"] = json!({"version": 1, "recorded": true, "synced": now_s() as i64, "files": files, "playlists": other_playlists(lib, playlists),
                             "folders": [{"id": -2, "name": "iTunes"}]});
    Ok(payload)
}

fn write_app_library(inner: &Inner, c: &Card, lib: &SyncLib, on_card: &HashSet<String>, playlists: &[(String, Vec<String>)], job: &SJob) -> Result<usize, String> {
    let payload = app_payload(inner, lib, on_card, playlists)?;
    let n = payload["card"]["files"].as_object().map(|m| m.len()).unwrap_or(0);
    let app = c.root.join(APP_DIR);
    c.write_text(&app.join("library.json"), &serde_json::to_string(&payload).unwrap())?;
    job.note(format!("Summit app: {n} tracks playable from the card"));
    Ok(n)
}

/// The cover thumbnails the Summit app shows for the card's songs.
fn write_app_art(inner: &Inner, c: &Card, lib: &SyncLib, on_card: &HashSet<String>, job: &SJob) -> Result<(), String> {
    let art = c.root.join(APP_DIR).join("art");
    let files: Vec<&String> = lib.sid_by_rel.iter().filter(|(rel, _)| on_card.contains(*rel)).map(|(_, sid)| sid).collect();
    let have: HashSet<String> =
        std::fs::read_dir(&art).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    let todo: Vec<&&String> = files.iter().filter(|s| !have.contains(&format!("{s}.jpg"))).collect();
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
    Ok(())
}

// ------------------------------------------------------------------------------------------------ volumes

/// Mounted volumes the user could pick as the FiiO card (external, physical, without the music library on it).
pub fn external_volumes(protected: &Protected) -> Vec<Value> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir("/Volumes") else { return out };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names {
        let p = Path::new("/Volumes").join(&n);
        if !is_mount(&p) || realpath(&p) == Path::new("/") || protected.library_at(&p).is_some() {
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

/// `sync.*` from the app (only from it: there is no HTTP way in, so no web page can reach a device): devices, library, config, job, contents,
/// plan / sync / wipe / contents / eject.
pub fn call(inner: &Arc<Inner>, m: &str, p: &Value) -> Result<Value, ApiError> {
    let s = &inner.sync;
    Ok(match m {
        "devices" => {
            let cfg = s.config();
            let busy = s.current().filter(|j| j.st.lock().unwrap().status == "running").map(|j| j.device.clone());
            let keepout = protected(inner).map_err(|e| ApiError::new(503, e))?;
            let mut out = vec![crate::garmin::status(&keepout), fiio_status(&cfg, &keepout)];
            for d in &mut out {
                d["busy"] = json!(busy.as_deref() == d["id"].as_str());
            }
            json!({"devices": out})
        }
        "library" => build(inner, p["force"].as_bool().unwrap_or(false))?.summary(),
        "config" => {
            let mut c = s.config();
            c.insert("xml_resolved".into(), Value::Null);
            c.insert("volumes".into(), json!(external_volumes(&protected(inner).map_err(|e| ApiError::new(503, e))?)));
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
                Some(a) => {
                    let known = |n: &str| lib.meta.iter().any(|m| m.name == n);
                    let mut v: Vec<String> = a.iter().filter_map(Value::as_str).filter(|n| known(n)).map(str::to_string).collect();
                    // Picks of playlists that can't be seen now were never unpicked.
                    if lib.music_unread {
                        let cfg = inner.sync.config();
                        for n in cfg["fiio_playlists"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                            if !known(n) && !v.iter().any(|x| x == n) {
                                v.push(n.to_string());
                            }
                        }
                    }
                    json!(v)
                }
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
                let c = fiio_contents(&inn, &inn.sync.config(), j)?;
                inn.sync.contents.lock().unwrap().insert("fiio".into(), c.clone());
                Ok(c)
            })?
        }
        "plan" => {
            let lib = build(inner, false)?;
            save_picks(inner, &lib, body);
            let inn = inner.clone();
            s.start("plan", dev, &format!("Previewing {name} sync"), move |j| Ok(fiio_plan(&inn, &lib, &inn.sync.config(), j)?.summary))?
        }
        "sync" => {
            let lib = build(inner, false)?;
            save_picks(inner, &lib, body);
            let inn = inner.clone();
            let drive = body["drive"].as_str().map(str::to_string);
            s.start("sync", dev, &format!("Syncing {name}"), move |j| fiio_apply(&inn, &lib, &inn.sync.config(), drive.as_deref(), j))?
        }
        "wipe" => {
            if body["confirm"].as_str() != Some("DELETE") {
                return Err(ApiError::new(400, "confirmation missing"));
            }
            let inn = inner.clone();
            let drive = body["drive"].as_str().map(str::to_string);
            s.start("wipe", dev, &format!("Deleting Summit's music on {name}"), move |j| fiio_wipe(&inn, &inn.sync.config(), drive.as_deref(), j))?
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

/// `/api/card/*`: the FiiO card over Wi-Fi (paired players, or this Mac).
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
            let mut art: Vec<&String> = lib.sid_by_rel.iter().filter(|(rel, _)| w.rels.contains(*rel)).map(|(_, s)| s).collect();
            art.sort();
            let mut orphans: Vec<&String> = w.missing.iter().collect();
            orphans.sort();
            ok(json!({
                "version": 1,
                "files": w.want.iter().map(|(k, rec)| json!({"card": k, "size": rec.size})).collect::<Vec<_>>(),
                "keep": orphans,
                "playlists": w.playlists.iter().map(|(n, ids)| {
                    let e: Vec<&Rec> = ids.iter().filter_map(|i| lib.known(i)).collect();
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
            ok(app_payload(inner, &lib, &w.rels, &w.playlists).map_err(|e| ApiError::new(503, e))?)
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
        let c = Card::open(d.path(), Protected::default()).unwrap();
        assert!(c.guard(&d.path().join("Music/a/b.mp3")).is_ok());
        assert!(c.guard(Path::new("/tmp/elsewhere.mp3")).is_err());
        assert!(c.guard(&d.path().join("Music/../../x")).is_err());
        std::os::unix::fs::symlink("/tmp", d.path().join("link")).unwrap();
        assert!(c.guard(&d.path().join("link/x")).is_err());
    }

    // -------------------------------------------------------------------------------- whole syncs, on temp folders

    fn write_wav(path: &Path, secs: f64, hz: f64) {
        let sr = 8000u32;
        let n = (secs * sr as f64) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n * 2).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&sr.to_le_bytes());
        b.extend_from_slice(&(sr * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(n * 2).to_le_bytes());
        for i in 0..n {
            b.extend_from_slice(&(((i as f64 / sr as f64 * hz * std::f64::consts::TAU).sin() * 9000.0) as i16).to_le_bytes());
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b).unwrap();
    }

    struct Fx {
        dir: tempfile::TempDir,
        core: summit_core::Core,
        server: crate::Server,
        music: PathBuf,
        card: PathBuf,
    }

    /// Three songs: One and Two in the playlist Set, Three in the Music app's playlist Run.
    fn fx() -> Fx {
        use summit_core::library;
        let dir = tempfile::tempdir().unwrap();
        let base = realpath(dir.path());
        let (music, card) = (base.join("music"), base.join("card"));
        std::fs::create_dir_all(&card).unwrap();
        for (i, n) in ["One", "Two", "Three"].iter().enumerate() {
            write_wav(&music.join(format!("A/{n}.wav")), 3.0, 300.0 + 100.0 * i as f64);
        }
        let core = summit_core::Core::open(base.join("data/core.db")).unwrap();
        core.scanner.options.lock().unwrap().min_duration_ms = 1000;
        core.db.write(|c| library::add_watch_folder(c, music.to_str().unwrap())).unwrap();
        core.scanner.scan_all_with(false).unwrap();
        core.db
            .write(|c| {
                let id = |n: &str| c.query_row("SELECT id FROM tracks WHERE title = ?", [n], |r| r.get::<_, i64>(0));
                let ids = [id("One")?, id("Two")?];
                let p = library::create_playlist(c, "Set", "playlist", None, None)?;
                library::set_playlist_tracks(c, p, &ids)
            })
            .unwrap();
        let mut cfg = crate::Config::new(base.join("data"));
        cfg.sync_dir = base.join("sync");
        let server = crate::Server::new(core.db.clone(), cfg);
        let set = json!({"library_root": music, "fiio_mount": card, "fiio_scope": "playlists", "fiio_playlists": ["Set", "Run"]});
        server.inner.sync.save_config(set.as_object().unwrap()).unwrap();
        let f = Fx { dir, core, server, music, card };
        f.music_app(None);
        f
    }

    fn tree(d: &Path) -> BTreeMap<String, Vec<u8>> {
        let files = walkdir::WalkDir::new(d).into_iter().flatten().filter(|e| e.file_type().is_file());
        files.map(|e| (e.path().strip_prefix(d).unwrap().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())).collect()
    }

    fn job() -> SJob {
        SJob { id: "t".into(), kind: "sync".into(), device: "fiio".into(), title: String::new(), cancel: AtomicBool::new(false), st: Default::default() }
    }

    impl Fx {
        fn music_app(&self, error: Option<&str>) {
            let lists = if error.is_some() { json!([]) } else { json!([{"parts": ["Run"], "paths": [self.music.join("A/Three.wav")]}]) };
            self.server.call("phone.music_playlists", &json!({"playlists": lists, "error": error, "tracks": 1})).unwrap();
        }
        fn sync(&self) -> Result<Value, String> {
            let i = &self.server.inner;
            i.sync.index.lock().unwrap().1 = None;
            fiio_apply(i, &build(i, false).unwrap(), &i.sync.config(), Some(&drive_id(&self.card)), &job())
        }
        fn wipe(&self) -> Result<Value, String> {
            let i = &self.server.inner;
            fiio_wipe(i, &i.sync.config(), Some(&drive_id(&self.card)), &job())
        }
        /// Every file on the card, with what is in it.
        fn all(&self) -> BTreeMap<String, Vec<u8>> {
            tree(&self.card)
        }
        fn songs(&self) -> Vec<String> {
            let c = Card::open(&self.card, Protected::default()).unwrap();
            c.audio(&self.card.join("Music")).into_keys().collect()
        }
        fn list(&self, name: &str) -> String {
            std::fs::read_to_string(self.card.join(format!("Documents/{name}.m3u8"))).unwrap_or_default()
        }
        fn picks(&self, p: Value) {
            self.server.inner.sync.save_config(json!({"fiio_playlists": p}).as_object().unwrap()).unwrap();
        }
    }

    /// D61: a song missing on the Mac stays on the card and in its playlist, before and after a scan notices.
    #[test]
    fn songs_missing_on_the_mac_stay_on_the_card() {
        let f = fx();
        f.sync().unwrap();
        assert_eq!(f.songs(), ["A/One.wav", "A/Three.wav", "A/Two.wav"]);
        std::fs::remove_file(f.music.join("A/Two.wav")).unwrap();
        std::fs::remove_file(f.music.join("A/Three.wav")).unwrap();
        for scan in [false, true] {
            if scan {
                f.core.scanner.scan_all_with(false).unwrap();
            }
            let r = f.sync().unwrap();
            assert_eq!(r["deleted"], 0, "{r}");
            assert_eq!(f.songs().len(), 3);
            assert!(f.list("Set").contains("Two.wav") && f.list("Run").contains("Three.wav"));
        }
        let app: Value = serde_json::from_slice(&std::fs::read(f.card.join("Summit/library.json")).unwrap()).unwrap();
        assert_eq!(app["card"]["files"].as_object().unwrap().len(), 3);
        // A song that was taken out goes.
        f.picks(json!(["Run"]));
        assert_eq!(f.sync().unwrap()["deleted"], 2);
        assert_eq!(f.songs(), ["A/Three.wav"]);
    }

    /// D93: with the Music app unreadable, its playlists are the ones read last; never read, nothing is touched.
    #[test]
    fn an_unreadable_music_app_deletes_nothing() {
        let f = fx();
        f.sync().unwrap();
        f.music_app(Some("no access"));
        assert_eq!(f.sync().unwrap()["deleted"], 0);
        // The same after a relaunch.
        let mut cfg = crate::Config::new(f.dir.path().join("data"));
        cfg.sync_dir = f.dir.path().join("sync");
        let f = Fx { server: crate::Server::new(f.core.db.clone(), cfg), ..f };
        f.music_app(Some("no access"));
        assert_eq!(f.sync().unwrap()["deleted"], 0);
        assert_eq!(f.songs().len(), 3);
        // Nothing to go by: refuse, and keep the picks when another one is ticked.
        std::fs::remove_file(f.dir.path().join("sync/music_playlists.json")).unwrap();
        let e = f.sync().unwrap_err();
        assert!(e.contains("Nothing was changed"), "{e}");
        let i = &f.server.inner;
        save_picks(i, &build(i, false).unwrap(), &json!({"playlists": ["Set"]}));
        assert_eq!(i.sync.config()["fiio_playlists"], json!(["Set", "Run"]));
        assert_eq!(f.songs().len(), 3);
    }

    /// D62: songs that can't be written to the card hold back every delete.
    #[test]
    fn a_card_that_refuses_songs_loses_none() {
        use std::os::unix::fs::PermissionsExt;
        let f = fx();
        f.picks(json!(["Set"]));
        f.sync().unwrap();
        write_wav(&f.music.join("B/New.wav"), 3.0, 900.0);
        f.server.call("phone.music_playlists", &json!({"playlists": [{"parts": ["Run"], "paths": [f.music.join("B/New.wav")]}]})).unwrap();
        f.picks(json!(["Run"]));
        let b = f.card.join("Music/B");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("cover.txt"), "x").unwrap(); // (an empty folder is tidied away)
        std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = f.sync().unwrap();
        std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((&r["copied"], &r["deleted"], &r["held"]), (&json!(0), &json!(0), &json!(2)), "{r}");
        assert_eq!(f.songs(), ["A/One.wav", "A/Two.wav"]);
        let r = f.sync().unwrap();
        assert_eq!((&r["copied"], &r["deleted"]), (&json!(1), &json!(2)), "{r}");
        assert_eq!(f.songs(), ["B/New.wav"]);
    }

    /// D112: a delete that failed isn't counted as done.
    #[test]
    fn failed_deletes_are_not_counted() {
        use std::os::unix::fs::PermissionsExt;
        let f = fx();
        f.sync().unwrap();
        f.picks(json!(["Run"]));
        let a = f.card.join("Music/A");
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = f.sync().unwrap();
        let w = f.wipe().unwrap();
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((&r["deleted"], &r["errors"]), (&json!(0), &json!(2)), "{r}");
        assert_eq!(w["errors"], 3, "{w}");
    }

    /// D59: a card setting that points at the music, or at a folder with it inside, is refused by every action.
    #[test]
    fn the_music_folder_is_never_a_card() {
        let f = fx();
        let i = &f.server.inner;
        for mount in [f.music.clone(), f.music.join("A"), f.music.parent().unwrap().to_path_buf()] {
            i.sync.save_config(json!({"fiio_mount": mount}).as_object().unwrap()).unwrap();
            assert!(f.sync().unwrap_err().contains("music library"));
            assert!(f.wipe().unwrap_err().contains("music library"));
        }
        for n in ["One", "Two", "Three"] {
            assert!(f.music.join(format!("A/{n}.wav")).exists());
        }
        assert!(crate::garmin::open_vol_for_test(&f.music, &protected(i).unwrap()).unwrap_err().contains("music library"));
    }

    /// Someone's own music on the drive that was picked as the card: songs, playlists, covers, junk files, a song with
    /// the name of a synced one (another size, the same size, other capitals), empty folders.
    fn own_music(f: &Fx) -> BTreeMap<String, Vec<u8>> {
        let one = std::fs::read(f.music.join("A/One.wav")).unwrap();
        let mut two = std::fs::read(f.music.join("A/Two.wav")).unwrap();
        *two.last_mut().unwrap() ^= 0x55; // as long as the synced one, but not it
        for (p, b) in [
            ("Music/a/ONE.WAV", &one[..99]),
            ("Music/A/Two.wav", &two[..]),
            ("Music/Mine/only copy.flac", b"flac"),
            ("Music/Mine/._only copy.flac", b"\0\x05\x16\x07 mine"),
            ("Music/Mine/half.mp3.part", b"part"),
            ("Music/Mine/list.m3u8", b"#EXTM3U"),
            ("Music/Contents/x.mp3", b"x"),
            ("Documents/Set.m3u8", b"my own Set"),
            ("Documents/Old.m3u", b"old"),
            ("Documents/thesis.pdf", b"pdf"),
            ("Contents/Artist/Album/y.aiff", b"y"),
            ("loose.wav", b"loose"),
            ("Summit/art/holiday.jpg", b"jpg"),
            ("Summit/notes.txt", b"txt"),
        ] {
            let p = f.card.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
        std::fs::create_dir_all(f.card.join("Music/Empty/Folder")).unwrap();
        f.all()
    }

    fn untouched(f: &Fx, own: &BTreeMap<String, Vec<u8>>, when: &str) {
        let now = f.all();
        for (p, b) in own {
            assert!(now.get(p) == Some(b), "{when}: {p} was changed or deleted");
        }
        assert!(f.card.join("Music/Empty/Folder").is_dir(), "{when}: an empty folder");
    }

    /// The rule: Summit deletes and replaces only what it put there. Whatever is picked, synced, taken out or wiped.
    #[test]
    fn music_summit_did_not_put_there_is_never_touched() {
        let f = fx();
        let own = own_music(&f);
        let times = |p: &str| std::fs::metadata(f.card.join(p)).unwrap().modified().unwrap();
        let two = times("Music/A/Two.wav");
        let library = tree(&f.music);
        for picks in [json!(["Set", "Run"]), json!(["Run"]), json!([]), json!(["Set"]), json!(["Set", "Run"])] {
            f.picks(picks.clone());
            let r = f.sync().unwrap();
            assert_eq!(r["errors"], 0, "{picks}: {r}");
            untouched(&f, &own, &format!("sync {picks}"));
        }
        assert!(f.card.join("Music/A/Three.wav").exists(), "Summit's own song went on beside them");
        let r = f.wipe().unwrap();
        assert_eq!(r["errors"], 0, "{r}");
        untouched(&f, &own, "wipe");
        assert!(!f.card.join("Music/A/Three.wav").exists());
        assert_eq!(two, times("Music/A/Two.wav"), "its date too");
        // Nothing of Summit's is left but its record.
        let left: Vec<String> = f.all().into_keys().filter(|p| !own.contains_key(p)).collect();
        assert_eq!(left, ["Summit/wifi_files.json"]);
        // And again, with the record damaged or gone.
        for damage in [Some("{ damaged"), None] {
            f.sync().unwrap();
            let rec = f.card.join("Summit/wifi_files.json");
            match damage {
                Some(t) => std::fs::write(&rec, t).unwrap(),
                None => std::fs::remove_file(&rec).unwrap(),
            }
            f.picks(json!(["Set", "Run"]));
            f.sync().unwrap();
            untouched(&f, &own, "without a record");
            f.wipe().unwrap();
            untouched(&f, &own, "wipe without a record");
        }
        assert_eq!(library, tree(&f.music), "the library itself");
    }

    /// A drive Summit never synced: only after the user saw which one it is; never wiped.
    #[test]
    fn a_strange_drive_is_asked_about_first() {
        let f = fx();
        let own = own_music(&f);
        std::fs::remove_dir_all(f.card.join("Summit")).unwrap();
        let before = f.all();
        let i = &f.server.inner;
        let lib = build(i, false).unwrap();
        for agreed in [None, Some("/Volumes/Untitled|1|2|3")] {
            assert!(fiio_apply(i, &lib, &i.sync.config(), agreed, &job()).unwrap_err().contains("Nothing was changed"));
        }
        assert!(f.wipe().unwrap_err().contains("never put music"));
        assert!(fiio_wipe(i, &i.sync.config(), None, &job()).is_err());
        assert_eq!(before, f.all());
        let p = fiio_plan(i, &lib, &i.sync.config(), &job()).unwrap().summary;
        assert_eq!(p["drive_known"], false);
        assert_eq!(p["delete"], 0);
        assert!(p["yours"].as_u64().unwrap() >= 4, "{p}");
        assert_eq!(before, f.all(), "a preview writes nothing");
        fiio_apply(i, &lib, &i.sync.config(), p["drive"].as_str(), &job()).unwrap();
        assert!(own.iter().filter(|(p, _)| !p.starts_with("Summit/")).all(|(p, b)| f.all().get(p) == Some(b)));
        // Known now, but a wipe still says which drive.
        assert!(fiio_wipe(i, &i.sync.config(), None, &job()).is_err());
    }

    /// A card synced before there was a record: its songs are the ones the player's library lists.
    #[test]
    fn a_card_from_before_the_record_still_syncs() {
        let f = fx();
        f.sync().unwrap();
        std::fs::remove_file(f.card.join("Summit/wifi_files.json")).unwrap();
        let lib = f.card.join("Summit/library.json");
        std::fs::write(&lib, std::fs::read_to_string(&lib).unwrap().replace(r#""recorded":true,"#, "")).unwrap();
        f.picks(json!(["Run"]));
        assert_eq!(f.sync().unwrap()["deleted"], 2);
        assert_eq!(f.songs(), ["A/Three.wav"]);
    }

    /// A song the user puts where one of Summit's was deleted by hand is theirs.
    #[test]
    fn a_file_put_in_place_of_a_deleted_one_is_the_users() {
        let f = fx();
        f.sync().unwrap();
        std::fs::remove_file(f.card.join("Music/A/One.wav")).unwrap();
        f.picks(json!(["Run"]));
        f.sync().unwrap();
        std::fs::create_dir_all(f.card.join("Music/A")).unwrap();
        std::fs::write(f.card.join("Music/A/One.wav"), b"mine now").unwrap();
        f.picks(json!(["Set"]));
        f.sync().unwrap();
        f.wipe().unwrap();
        assert_eq!(std::fs::read(f.card.join("Music/A/One.wav")).unwrap(), b"mine now");
    }

    /// L37: a web page can reach the local port, but not the devices, and it can't change anything.
    #[test]
    fn web_pages_cannot_reach_the_devices() {
        use std::io::{Read, Write};
        let f = fx();
        {
            let mut c = f.server.inner.cfg.write().unwrap();
            (c.lan_port, c.local_port, c.advertise) = (None, Some(0), false);
        }
        std::fs::write(f.dir.path().join("data/streaming.json"), r#"{"keep_awake": false}"#).unwrap();
        let st = f.server.start();
        let port = st["local_port"].as_u64().unwrap_or_else(|| panic!("{st}"));
        let post = |path: &str, extra: &str| -> String {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
            let body = r#"{"confirm": "DELETE", "id": "x", "liked": true}"#;
            write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            // (A refusal closes the connection with the body unread, which can come across as a reset after the answer.)
            let mut out = vec![];
            let _ = s.read_to_end(&mut out);
            String::from_utf8_lossy(&out).lines().next().unwrap_or("").to_string()
        };
        assert!(post("/api/sync/wipe/fiio", "").contains("404"));
        assert!(post("/api/likes", "Origin: https://example.com\r\n").contains("403"));
        assert!(!post("/api/likes", "").contains("403"));
        f.server.stop();
        assert!(f.server.inner.sync.current().is_none());
    }
}
