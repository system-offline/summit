//! CDJ/XDJ USB export: a Device Library (export.pdb + exportExt.pdb), a OneLibrary (exportLibrary.db), ANLZ files
//! and the audio, on a mounted volume.
//!
//! Incremental: a manifest on the stick (`PIONEER/SUMMIT/manifest.json`) remembers what Summit wrote: per track the
//! audio path, the source file identity and a digest of everything its ANLZ files depend on. A re-export copies
//! only new or changed audio, rewrites only changed ANLZ files, rebuilds the two small databases, and last deletes
//! what left the selection (only files the manifest lists).
//!
//! A stick stays playable whatever stops the export: new files are copied first, then the databases change over, then
//! old files go. Only when the new songs don't fit beside the old ones does the deleting come first, after databases
//! that no longer list what is deleted. A song whose file is missing on the Mac stays on the stick. What an
//! interrupted run left behind is in the manifest (`leftovers`) and is used or deleted by the next one. The songs are
//! on the drive itself (`flush`) before the databases list them, and everything is before the export says it is done.
//!
//! Safety: the target is opened through `keepout::Target` (never the music library or the drive it is on), and every
//! path written or deleted goes through it; only `Contents/` and `PIONEER/` are touched; no file Summit didn't write is
//! replaced or deleted (`own.rs`); a stick whose rekordbox library Summit didn't write, or that rekordbox or a player
//! changed since, is refused unless `replace_foreign` is set, and then a copy of that library's databases is kept in
//! `PIONEER/SUMMIT/replaced`; the source audio is only read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use summit_core::keepout::{self, Protected, Target};
use summit_core::Db;

use crate::model::{self, Library, Track};
use crate::own::{self, Own, ANLZ_FILES};
use crate::{anlz, flush, onelib, pdb};

pub const MANIFEST: &str = "PIONEER/SUMMIT/manifest.json";
/// Bump when the ANLZ writer changes, so every stick gets rewritten ANLZ files on its next export.
pub const ANLZ_FORMAT: u32 = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManifestTrack {
    pub usb_path: String,
    pub anlz_dir: String,
    pub size: u64,
    pub src_size: i64,
    pub src_mtime_ns: i64,
    pub src_hash: Option<String>,
    pub digest: String,
    pub artwork: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub exported_at: i64,
    /// Summit track uid → what's on the stick.
    pub tracks: BTreeMap<String, ManifestTrack>,
    /// Artwork hash (or id) → stick path.
    pub artwork: BTreeMap<String, String>,
    /// Playlist uid → (name, track uids), for "what changed".
    pub playlists: BTreeMap<String, (String, Vec<String>)>,
    /// Files that may be on the stick though its databases don't list them: planned copies of a run that was
    /// stopped, deletes that failed. The next export uses them or deletes them.
    #[serde(default)]
    pub leftovers: Vec<ManifestTrack>,
    /// Every file Summit put on the stick → marks of its content (`own.rs`).
    #[serde(default)]
    pub files: BTreeMap<String, Vec<String>>,
    /// The databases Summit wrote → their marks.
    #[serde(default)]
    pub databases: BTreeMap<String, Vec<String>>,
    /// The stick was first written without marks: until when (seconds), for the files that still have none.
    #[serde(default)]
    pub unmarked_before: Option<i64>,
    /// The run that wrote this: its temporary files start with it.
    #[serde(default)]
    pub run: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsbOptions {
    /// Write the Device Library (export.pdb) for CDJ-3000 and older players.
    pub device_library: bool,
    /// Write OneLibrary (exportLibrary.db) for the XDJ-AZ, CDJ-3000X, OPUS-QUAD.
    pub one_library: bool,
    /// Replace a rekordbox export that Summit didn't write.
    pub replace_foreign: bool,
    /// Replace the XML file that is there (the user agreed, in the save panel or on the sheet).
    pub replace_xml: bool,
    /// Extra ms added to every MP3 position (after the per-file offset), for a hardware check.
    pub mp3_adjust_ms: f64,
    /// A rekordbox.xml whose grids measure each MP3's class (mp3.rs).
    pub reference_xml: Option<String>,
    /// Name shown on the player.
    pub device_name: Option<String>,
    /// Only plan; write nothing.
    pub dry_run: bool,
    /// Read the result back afterwards.
    pub verify: bool,
    /// Tests: the free space to go by instead of the volume's.
    #[serde(skip)]
    pub assume_free: Option<u64>,
}

impl UsbOptions {
    pub fn normalized(mut self) -> Self {
        if !self.device_library && !self.one_library {
            self.device_library = true;
            self.one_library = true;
        }
        self
    }
}

/// Live progress, polled by the UI.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: Option<String>,
    pub finished: bool,
    pub error: Option<String>,
    pub report: Option<Report>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Change {
    pub uid: String,
    pub title: String,
    pub what: String, // added | updated | audio | removed | unchanged | kept | skipped
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub target: String,
    pub dry_run: bool,
    pub tracks: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub skipped: usize,
    /// Missing on the Mac, still on the stick: left there.
    pub kept: usize,
    /// Free on the drive, and what the run writes.
    pub free_bytes: u64,
    pub need_bytes: u64,
    /// "yes" | "after_removing" (what left the selection has to go first) | "no"
    pub room: String,
    /// Playlists that hold a song more than once: the players' databases list it once.
    pub playlists_doubled: Vec<String>,
    /// Databases of a player format that is off now, taken off the stick.
    pub databases_removed: Vec<String>,
    /// No longer wanted, but not provably Summit's as they are now: left on the stick.
    pub left_alone: Vec<String>,
    /// Where the databases of the library that was replaced are kept.
    pub replaced_kept: Option<String>,
    pub copied_bytes: u64,
    pub playlists: usize,
    pub playlists_added: Vec<String>,
    pub playlists_removed: Vec<String>,
    pub playlists_changed: Vec<String>,
    pub changes: Vec<Change>,
    pub written: Vec<String>,
    pub ms: u64,
    pub verify: Option<crate::verify::VerifyReport>,
}

pub struct Planned<'a> {
    pub track: &'a Track,
    pub usb_path: String,
    pub anlz_dir: String,
    pub artwork: Option<String>,
    pub size: u64,
    pub has_structure: bool,
}

/// FAT32/exFAT-safe path component.
pub fn sanitize(s: &str, max: usize) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut o: String = s
        .nfc()
        .map(|c| if c < ' ' || "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    o = o.trim().trim_end_matches(['.', ' ']).to_string();
    if o.is_empty() {
        o = "_".into();
    }
    if o.encode_utf16().count() > max {
        let mut cut = String::new();
        for ch in o.chars() {
            if cut.encode_utf16().count() + ch.len_utf16() > max {
                break;
            }
            cut.push(ch);
        }
        o = cut.trim_end_matches(['.', ' ']).to_string();
    }
    o
}

fn usb_path_for(t: &Track, mut taken: impl FnMut(&str) -> bool) -> String {
    let artist = sanitize(t.album_artist.as_deref().filter(|s| !s.is_empty()).or(t.artist.as_deref()).unwrap_or("Unknown Artist"), 80);
    let album = sanitize(t.album.as_deref().filter(|s| !s.is_empty()).unwrap_or("Unknown Album"), 80);
    let src = t.path.as_ref().unwrap();
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mp3".into());
    let stem = sanitize(&src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| t.display_title()), 100);
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        let p = format!("/Contents/{artist}/{album}/{name}");
        if !taken(&p) {
            return p;
        }
        n += 1;
    }
}

pub(crate) fn on_stick(root: &Path, usb: &str) -> PathBuf {
    root.join(usb.trim_start_matches('/'))
}

fn copy_file(src: &Path, w: &mut fs::File, cancel: &AtomicBool, prog: &Mutex<Progress>) -> std::io::Result<u64> {
    let mut r = fs::File::open(src)?; // read-only
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        let k = r.read(&mut buf)?;
        if k == 0 {
            return Ok(n);
        }
        w.write_all(&buf[..k])?;
        n += k as u64;
        prog.lock().unwrap().bytes_done += k as u64;
    }
}

/// A cover as the players' two JPEGs: 80 and 240 pixels.
fn thumbs(bytes: &[u8]) -> Result<[Vec<u8>; 2], String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let jpeg = |s: u32| -> Result<Vec<u8>, String> {
        let t = img.resize_to_fill(s, s, image::imageops::FilterType::Triangle).to_rgb8();
        let mut out = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&t).map_err(|e| e.to_string())?;
        Ok(out)
    };
    Ok([jpeg(80)?, jpeg(240)?])
}

fn remove_empty_dirs(dir: &Path, stop: &Path) {
    let mut d = dir.to_path_buf();
    while d.starts_with(stop) && d != stop {
        if fs::remove_dir(&d).is_err() {
            break;
        }
        // macOS leaves ._ files and .DS_Store; stop at the first non-empty dir.
        if !d.pop() {
            break;
        }
    }
}

/// A private scratch folder in the system temp dir (the plain OneLibrary is built there, never on the stick).
pub fn unique_scratch(what: &str) -> PathBuf {
    use std::sync::atomic::AtomicU64;
    static N: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!("summit-export-{what}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::create_dir_all(&p);
    p
}

pub fn read_manifest(root: &Path) -> Option<Manifest> {
    use std::os::unix::fs::MetadataExt;
    let p = root.join(MANIFEST);
    let mut m: Manifest = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
    if m.version < 2 {
        // (FAT keeps times to 2 seconds)
        m.unmarked_before = Some(fs::metadata(&p).ok()?.mtime() + 2);
    }
    Some(m)
}

/// Is there a rekordbox library here that isn't as Summit wrote it: never Summit's, or changed since by rekordbox or a
/// player?
pub fn foreign_export(root: &Path) -> bool {
    !own::foreign_databases(root, read_manifest(root).as_ref()).is_empty()
}

/// Copies of the databases that are about to be replaced and aren't Summit's: `PIONEER/SUMMIT/replaced`, `replaced-2`, …
fn keep_replaced(to: &Target, files: &[PathBuf]) -> Result<Option<String>, String> {
    if files.is_empty() {
        return Ok(None);
    }
    let (rel, dir) = (1..)
        .map(|n| if n == 1 { "PIONEER/SUMMIT/replaced".to_string() } else { format!("PIONEER/SUMMIT/replaced-{n}") })
        .map(|d| (d.clone(), to.root().join(d)))
        .find(|(_, d)| !own::there(d))
        .unwrap();
    let dir = to.path(&dir)?;
    let copy = || -> std::io::Result<()> {
        fs::create_dir_all(&dir)?;
        for f in files {
            let mut w = fs::OpenOptions::new().write(true).create_new(true).open(dir.join(f.file_name().unwrap()))?;
            std::io::copy(&mut fs::File::open(f)?, &mut w)?;
            flush::written(&w, &dir.join(f.file_name().unwrap()))?;
        }
        flush::folders(to.root(), [dir.join("x").as_path()])
    };
    copy().map_err(|e| format!("couldn't keep a copy of the library that is replaced, so nothing was changed: {e}"))?;
    Ok(Some(rel))
}

/// Open the stick (or folder) for writing: never a system folder, the music library, or the drive it is on.
pub fn open_target(root: &Path, protected: &Protected) -> Result<Target, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let real = keepout::resolve(root);
    let home = std::env::var("HOME").unwrap_or_default();
    for bad in ["/", "/System", "/Users", "/Applications", "/Library"] {
        if real == Path::new(bad) {
            return Err(format!("refusing to export into {bad}"));
        }
    }
    if !home.is_empty() && real == keepout::resolve(Path::new(&home)) {
        return Err("refusing to export into the home folder".into());
    }
    Target::open(root, protected.clone())
}

/// The drive didn't take what was written.
fn not_on_drive(e: std::io::Error) -> String {
    format!("the drive didn't confirm that everything is on it ({e}). Don't play from it yet: leave it plugged in and export again")
}

/// The larger picture beside a cover.
fn medium_of(small: &str) -> String {
    format!("{}_m.jpg", small.trim_end_matches(".jpg"))
}

/// Is this a path Summit gives its files (the manifest is on the stick, where anything may have changed it)?
fn ours(usb: &str) -> bool {
    ["/Contents/", "/PIONEER/USBANLZ/", "/PIONEER/Artwork/"].iter().any(|d| usb.starts_with(d))
}

/// Delete the files of `stale` that nothing in `keep` uses, as far as they are Summit's. Returns the entries whose files
/// couldn't be deleted; what isn't Summit's goes on `alone`.
fn clear(to: &Target, own: &mut Own, stale: &[ManifestTrack], keep: &Manifest, alone: &mut Vec<String>, mut step: impl FnMut(usize)) -> Vec<ManifestTrack> {
    let audio: HashSet<String> = keep.tracks.values().map(|m| own::key(&m.usb_path)).collect();
    let anlz: HashSet<String> = keep.tracks.values().map(|m| own::key(&m.anlz_dir)).collect();
    let mut failed = vec![];
    for (k, m) in stale.iter().enumerate() {
        let mut ok = true;
        // The analysis first: without marks, its age is told by the song's.
        if ours(&m.anlz_dir) && !anlz.contains(&own::key(&m.anlz_dir)) {
            let mut stays = false;
            for f in ANLZ_FILES {
                match own.delete(&format!("{}/{f}", m.anlz_dir)) {
                    Ok(gone) => stays |= !gone,
                    Err(_) => ok = false,
                }
            }
            if stays {
                alone.push(m.anlz_dir.clone());
            }
            remove_empty_dirs(&on_stick(to.root(), &m.anlz_dir), &to.root().join("PIONEER/USBANLZ"));
        }
        if ours(&m.usb_path) && !audio.contains(&own::key(&m.usb_path)) {
            match own.delete(&m.usb_path) {
                Ok(true) => {}
                Ok(false) => alone.push(m.usb_path.clone()),
                Err(_) => ok = false,
            }
            if let Some(d) = on_stick(to.root(), &m.usb_path).parent() {
                remove_empty_dirs(d, &to.root().join("Contents"));
            }
        }
        if !ok {
            failed.push(m.clone());
        }
        step(k + 1);
    }
    alone.sort();
    alone.dedup();
    failed
}

/// The players' databases for `plan`: built off the stick, copied beside the old ones, then swapped in. The database
/// of a format that is off goes, or its players would go on showing the old library.
#[allow(clippy::too_many_arguments)]
fn write_databases(to: &Target, own: &mut Own, state: &mut Manifest, date: &str, name: &str, plan: &[Planned], nodes: &[model::Node], opts: &UsbOptions, report: &mut Report) -> Result<(), String> {
    let rbdir = to.path(Path::new("PIONEER/rekordbox"))?;
    fs::create_dir_all(&rbdir).map_err(|e| e.to_string())?;
    let scratch = unique_scratch("build");
    let r = (|| -> Result<(), String> {
        let ids = if opts.device_library {
            pdb::write(&scratch, date, name, plan, nodes).map_err(|e| format!("export.pdb: {e}"))?
        } else {
            plan.iter().enumerate().map(|(i, p)| (p.track.id, i as i64 + 1)).collect()
        };
        if opts.one_library {
            onelib::write(&scratch, &scratch, date, name, plan, nodes, &ids)?;
        }
        let (mut on, mut off) = (vec![], vec![]);
        for (f, wanted) in [("export.pdb", opts.device_library), ("exportExt.pdb", opts.device_library), ("exportLibrary.db", opts.one_library)] {
            if wanted { on.push(f) } else { off.push(f) }
        }
        let mut parts = vec![];
        for f in &on {
            let dst = to.path(&rbdir.join(f))?;
            let r = fs::read(scratch.join(f)).map_err(|e| e.to_string()).and_then(|b| own.draft(&format!("/PIONEER/rekordbox/{f}"), |w| w.write_all(&b)));
            match r {
                Ok(tmp) => parts.push((*f, tmp, dst)),
                Err(e) => {
                    for (_, t, _) in &parts {
                        let _ = fs::remove_file(t);
                    }
                    return Err(format!("{f}: {e}"));
                }
            }
        }
        // The manifest knows both the old and the new ones while they change over.
        for (f, tmp, _) in &parts {
            state.databases.entry(f.to_string()).or_default().push(own::mark(tmp).map_err(|e| format!("{f}: {e}"))?);
        }
        own.write_manifest(state)?;
        for (_, tmp, dst) in &parts {
            fs::rename(tmp, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
        report.written = on.iter().map(|f| format!("PIONEER/rekordbox/{f}")).collect();
        for f in off {
            let p = to.path(&rbdir.join(f))?;
            if p.exists() {
                fs::remove_file(&p).map_err(|e| format!("{f}: {e}"))?;
                report.databases_removed.push(format!("PIONEER/rekordbox/{f}"));
            }
        }
        // rekordbox's own journal files belong to the database that was replaced or removed
        for f in ["exportLibrary.db-wal", "exportLibrary.db-shm"] {
            let _ = fs::remove_file(to.path(&rbdir.join(f))?);
        }
        flush::folders(to.root(), [rbdir.join("export.pdb").as_path()]).map_err(not_on_drive)
    })();
    let _ = fs::remove_dir_all(&scratch);
    r
}

/// Run a USB export into `root`. Progress goes to `prog`; `cancel` stops between files.
pub fn export(
    db: &Db,
    sel: &model::Selection,
    root: &Path,
    opts: &UsbOptions,
    prog: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
) -> Result<Report, String> {
    let t0 = Instant::now();
    let opts = opts.clone().normalized();
    let protected = Protected::load(db, &[]).map_err(|e| e.to_string())?;
    let to = open_target(root, &protected)?;
    let old = read_manifest(root).unwrap_or_default();
    let theirs = own::foreign_databases(root, Some(&old).filter(|m| m.version > 0));
    if !theirs.is_empty() && !opts.replace_foreign && !opts.dry_run {
        return Err("foreign_export: this drive has a rekordbox library Summit didn't write, or one that rekordbox or a player changed since".into());
    }
    let mut own = Own::new(&to, &old, !theirs.is_empty())?;
    let set = |phase: &str, done: usize, total: usize| {
        let mut p = prog.lock().unwrap();
        p.phase = phase.into();
        p.done = done;
        p.total = total;
    };
    set("reading", 0, 0);
    let mut lib: Library = db.read(|c| model::load(c, sel)).map_err(|e| e.to_string())?;
    if let Some(t) = lib.tracks.iter().find(|t| t.path.as_ref().is_some_and(|p| keepout::resolve(p).starts_with(to.root()))) {
        return Err(format!("{} is a song of your library on this drive. Summit never writes there: pick another drive.", t.display_title()));
    }
    let reference = match &opts.reference_xml {
        Some(p) if Path::new(p).is_file() => {
            let text = fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            crate::xml::reference_grids(&crate::xml::read(&text)?)
        }
        _ => HashMap::new(),
    };
    model::prepare(&mut lib, &reference, opts.mp3_adjust_ms);

    let mut report = Report { target: root.display().to_string(), dry_run: opts.dry_run, ..Default::default() };
    let date = crate::xml::date(summit_core::db::now_ms());

    // A song that is missing on the Mac but on the stick stays, from the stick's own copy.
    let mut kept: HashSet<i64> = HashSet::new();
    for t in &mut lib.tracks {
        if t.path.is_some() && t.file_ok {
            continue;
        }
        let Some(m) = old.tracks.get(&t.uid) else { continue };
        let copy = on_stick(root, &m.usb_path);
        if fs::metadata(&copy).is_ok_and(|x| x.is_file() && x.len() == m.size) {
            model::time_from(t, &copy, &reference, opts.mp3_adjust_ms);
            kept.insert(t.id);
        }
    }

    // ---- plan
    let mut taken: HashSet<String> = HashSet::new();
    // Paths the stick's databases list for other songs: not reused while those may still be there.
    let owner: HashMap<String, &str> = old.tracks.iter().map(|(u, m)| (m.usb_path.to_lowercase(), u.as_str())).collect();
    let mut names = own::Names::default();
    let mut new_manifest = Manifest { exported_at: summit_core::db::now_ms(), unmarked_before: old.unmarked_before, ..Default::default() };
    struct Work {
        idx: usize,
        copy: bool,
        anlz: bool,
        /// Size of the file on the stick this copy replaces.
        replaces: u64,
    }
    let mut work: Vec<Work> = vec![];
    let mut plan_paths: Vec<(String, String, Option<String>)> = vec![];
    for (i, t) in lib.tracks.iter().enumerate() {
        let issues = model::issues(t);
        let reasons: Vec<String> = issues.iter().map(|x| x.code.clone()).collect();
        let keep = kept.contains(&t.id);
        if issues.iter().any(|x| x.blocking) && !keep {
            report.skipped += 1;
            report.changes.push(Change { uid: t.uid.clone(), title: t.display_title(), what: "skipped".into(), reasons });
            continue;
        }
        let prev = old.tracks.get(&t.uid);
        // Same source file: same hash and size (and, without a hash, the same mtime).
        let same = |m: &ManifestTrack| m.src_hash == t.content_hash && m.src_size == t.size && (t.content_hash.is_some() || m.src_mtime_ns == t.mtime_ns);
        let same_src = keep || prev.map(same).unwrap_or(false);
        // The complete copy a stopped run made of this file.
        let left = old.leftovers.iter().find(|m| {
            prev.is_none()
                && same(m)
                && ours(&m.usb_path)
                && !taken.contains(&m.usb_path.to_lowercase())
                && !owner.contains_key(&m.usb_path.to_lowercase())
                && fs::metadata(on_stick(root, &m.usb_path)).is_ok_and(|x| x.len() == m.size)
                && own.proved(&m.usb_path)
        });
        let anlz_dir_for = |usb: &str| format!("/PIONEER/USBANLZ/{}", rbox_core::share::anlz_dir_usb(usb).trim_start_matches("/PIONEER/USBANLZ/"));
        // A name nothing on the stick has, whoever wrote it, and whose analysis has a free place too.
        let mut fresh = |taken: &HashSet<String>| {
            usb_path_for(t, |p| {
                let k = p.to_lowercase();
                taken.contains(&k) || owner.contains_key(&k) || names.taken(root, p) || ANLZ_FILES.iter().any(|f| own::there(&on_stick(root, &format!("{}/{f}", anlz_dir_for(p)))))
            })
        };
        let mut usb = match prev.or(left) {
            Some(m) if !taken.contains(&m.usb_path.to_lowercase()) => m.usb_path.clone(),
            _ => fresh(&taken),
        };
        let mut anlz_dir = anlz_dir_for(&usb);
        let digest = format!("{ANLZ_FORMAT}:{}", db.read(|c| Ok(model::digest(c, t))).unwrap_or_default());
        let mut there = fs::metadata(on_stick(root, &usb)).map(|m| m.len()).ok();
        let mut copy = !keep && left.is_none() && !(same_src && there == Some(t.size as u64) && prev.map(|m| m.usb_path == usb).unwrap_or(false));
        let anlz_ok = on_stick(root, &format!("{anlz_dir}/ANLZ0000.DAT")).exists();
        let mut anlz = copy || prev.map(|m| m.digest != digest || m.anlz_dir != anlz_dir).unwrap_or(true) || !anlz_ok;
        if let (true, Some(m)) = (keep, prev) {
            // The stick has an older file than the library knew last: its own analysis fits it better.
            anlz = anlz && (same(m) || !anlz_ok);
        }
        // What is in the way isn't Summit's: it stays, and the song goes beside it.
        let blocked = copy && !own.may_write(&usb) || anlz && !ANLZ_FILES.iter().all(|f| own.may_write(&format!("{anlz_dir}/{f}")));
        if blocked && keep {
            anlz = false;
        } else if blocked {
            usb = fresh(&taken);
            anlz_dir = anlz_dir_for(&usb);
            (there, copy, anlz) = (None, true, true);
        }
        taken.insert(usb.to_lowercase());
        let what = if keep {
            "kept"
        } else if prev.is_none() {
            "added"
        } else if copy {
            "audio"
        } else if anlz {
            "updated"
        } else {
            "unchanged"
        };
        match what {
            "kept" => report.kept += 1,
            "added" => report.added += 1,
            "audio" | "updated" => report.updated += 1,
            _ => report.unchanged += 1,
        }
        report.changes.push(Change { uid: t.uid.clone(), title: t.display_title(), what: what.into(), reasons });
        if copy {
            prog.lock().unwrap().bytes_total += t.size as u64;
        }
        // Artwork: one pair of thumbnails per artwork id.
        let art = t.artwork_id.map(|a| {
            let key = format!("art{a}");
            let p = old.artwork.get(&key).cloned().or_else(|| new_manifest.artwork.get(&key).cloned()).unwrap_or_else(|| {
                let used: HashSet<&String> = old.artwork.values().chain(new_manifest.artwork.values()).collect();
                let mut n = old.artwork.len() + new_manifest.artwork.len() + 1;
                loop {
                    let p = format!("{}/a{n}.jpg", rbox_core::share::artwork_dir_usb(n as u32));
                    if !used.contains(&p) && !names.taken(root, &p) && !names.taken(root, &medium_of(&p)) {
                        break p;
                    }
                    n += 1;
                }
            });
            new_manifest.artwork.insert(key, p.clone());
            p
        });
        plan_paths.push((usb.clone(), anlz_dir.clone(), art.clone()));
        let entry = match prev {
            // Still the file the stick has: when the song is back, a different one is copied.
            Some(m) if keep => ManifestTrack { anlz_dir, digest: if anlz || same(m) { digest } else { m.digest.clone() }, artwork: art, ..m.clone() },
            _ => ManifestTrack {
                usb_path: usb,
                anlz_dir,
                size: t.size as u64,
                src_size: t.size,
                src_mtime_ns: t.mtime_ns,
                src_hash: t.content_hash.clone(),
                digest,
                artwork: art,
            },
        };
        new_manifest.tracks.insert(t.uid.clone(), entry);
        work.push(Work { idx: i, copy, anlz, replaces: there.unwrap_or(0) });
    }
    let removed: Vec<(&String, &ManifestTrack)> = old.tracks.iter().filter(|(u, _)| !new_manifest.tracks.contains_key(*u)).collect();
    report.removed = removed.len();
    for (u, m) in &removed {
        report.changes.push(Change { uid: (*u).clone(), title: m.usb_path.rsplit('/').next().unwrap_or("").into(), what: "removed".into(), reasons: vec![] });
    }
    // Playlists: what changed.
    let uid_of: HashMap<i64, &str> = lib.tracks.iter().map(|t| (t.id, t.uid.as_str())).collect();
    for n in &lib.nodes {
        if n.folder {
            continue;
        }
        let uids: Vec<String> = n.tracks.iter().filter_map(|t| uid_of.get(t).map(|s| s.to_string())).collect();
        if uids.iter().collect::<HashSet<_>>().len() < uids.len() {
            report.playlists_doubled.push(n.name.clone());
        }
        match old.playlists.get(&n.uid) {
            None => report.playlists_added.push(n.name.clone()),
            Some((name, old_uids)) if name != &n.name || old_uids != &uids => report.playlists_changed.push(n.name.clone()),
            _ => {}
        }
        new_manifest.playlists.insert(n.uid.clone(), (n.name.clone(), uids));
    }
    for (u, (name, _)) in &old.playlists {
        if !new_manifest.playlists.contains_key(u) {
            report.playlists_removed.push(name.clone());
        }
    }
    report.playlists = lib.nodes.iter().filter(|n| !n.folder).count();
    report.tracks = work.len();

    // ---- room: the new files beside the old ones, else after what left is deleted
    let stale: Vec<ManifestTrack> = old.tracks.values().chain(&old.leftovers).cloned().collect();
    let space = keepout::space(to.root());
    let block = space.map(|s| s.block).unwrap_or(4096);
    let up = |n: u64| n.div_ceil(block) * block;
    let copies: Vec<(u64, u64)> = work.iter().filter(|w| w.copy).map(|w| (lib.tracks[w.idx].size as u64, w.replaces)).collect();
    // ANLZ files (~900 bytes a second of song), cover thumbnails, and both databases beside the old ones.
    let extra: u64 = work.iter().filter(|w| w.anlz).map(|w| up((lib.tracks[w.idx].duration_s() * 1000.0) as u64 + 64 * 1024) + 5 * block).sum::<u64>()
        + 2 * 1024 * 1024
        + work.len() as u64 * 4096;
    report.need_bytes = copies.iter().map(|c| up(c.0)).sum::<u64>() + extra;
    let nothing_to_write = copies.is_empty() && !work.iter().any(|w| w.anlz);
    report.room = match opts.assume_free.or(space.map(|s| s.free)) {
        None => "yes",
        Some(free) => {
            report.free_bytes = free;
            let used: HashSet<String> = new_manifest.tracks.values().map(|m| m.usb_path.to_lowercase()).collect();
            let freed = || -> u64 {
                let mut seen = HashSet::new();
                stale
                    .iter()
                    .filter(|_| !own.hands_off)
                    .filter(|m| ours(&m.usb_path) && !used.contains(&m.usb_path.to_lowercase()) && seen.insert(m.usb_path.to_lowercase()))
                    .filter(|m| own.state(&m.usb_path) == own::Disk::Mine)
                    .filter_map(|m| fs::metadata(on_stick(root, &m.usb_path)).ok())
                    .map(|m| up(m.len()))
                    .sum()
            };
            if keepout::fits(free, block, copies.iter().copied(), if nothing_to_write { 0 } else { extra }) {
                "yes"
            } else if keepout::fits(free + freed(), block, copies.iter().copied(), extra) {
                "after_removing"
            } else {
                "no"
            }
        }
    }
    .into();
    if opts.dry_run {
        report.ms = t0.elapsed().as_millis() as u64;
        return Ok(report);
    }
    if report.room == "no" {
        return Err(format!("not enough space on the drive: the export needs about {} MB and {} MB is free. Nothing was changed.", report.need_bytes.div_ceil(1_000_000), report.free_bytes / 1_000_000));
    }

    if !old.run.is_empty() {
        own.sweep(Some(&old.run));
    }
    report.replaced_kept = keep_replaced(&to, &theirs)?;

    // Say in the manifest what may be on the stick from here on, before writing anything (this also marks the drive as
    // Summit's): an export that is stopped, even by pulling the stick, can be resumed or cleaned up.
    let mut state = old.clone();
    state.artwork.extend(new_manifest.artwork.clone());
    for w in &work {
        let uid = &lib.tracks[w.idx].uid;
        let m = &new_manifest.tracks[uid];
        if w.copy {
            state.leftovers.push(m.clone());
        }
        if let Some(e) = state.tracks.get_mut(uid).filter(|_| w.copy || w.anlz) {
            e.digest = String::new();
            if w.copy && e.usb_path == m.usb_path {
                e.src_size = -1;
            }
        }
    }
    own.write_manifest(&mut state)?;

    let name = opts.device_name.clone().unwrap_or_else(|| root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or("SUMMIT".into()));
    let planned = |only: &dyn Fn(&Track) -> bool| -> Vec<Planned> {
        work.iter()
            .zip(&plan_paths)
            .filter(|(w, _)| only(&lib.tracks[w.idx]))
            .map(|(w, (usb, anlz_dir, art))| {
                let t = &lib.tracks[w.idx];
                let art = art.clone().filter(|a| on_stick(root, a).exists());
                Planned { track: t, usb_path: usb.clone(), anlz_dir: anlz_dir.clone(), artwork: art, size: new_manifest.tracks[&t.uid].size, has_structure: true }
            })
            .collect()
    };

    // ---- the tight case: databases of the songs that stay, then delete what left, then copy
    if report.room == "after_removing" {
        let stays = |t: &Track| old.tracks.get(&t.uid).is_some_and(|m| m.usb_path == new_manifest.tracks[&t.uid].usb_path && on_stick(root, &m.usb_path).is_file());
        write_databases(&to, &mut own, &mut state, &date, &name, &planned(&stays), &lib.nodes, &opts, &mut report)?;
        let uids: HashSet<&str> = lib.tracks.iter().filter(|t| new_manifest.tracks.contains_key(&t.uid) && stays(t)).map(|t| t.uid.as_str()).collect();
        state.tracks.retain(|u, _| uids.contains(u.as_str()));
        state.playlists = new_manifest.playlists.clone();
        let copies = std::mem::take(&mut state.leftovers);
        state.leftovers = copies.iter().chain(&stale).cloned().collect();
        own.write_manifest(&mut state)?;
        set("removing", 0, stale.len());
        let failed = clear(&to, &mut own, &stale, &new_manifest, &mut report.left_alone, |k| set("removing", k, stale.len()));
        state.leftovers = copies.into_iter().chain(failed).collect();
        own.write_manifest(&mut state)?;
    }

    // ---- audio, ANLZ, artwork
    let total = work.len();
    let mut written: Vec<PathBuf> = vec![];
    let scratch = unique_scratch("anlz");
    let mut copy_all = || -> Result<(), String> {
        for (k, w) in work.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let t = &lib.tracks[w.idx];
            let m = &new_manifest.tracks[&t.uid];
            {
                let mut p = prog.lock().unwrap();
                p.phase = "tracks".into();
                p.done = k;
                p.total = total;
                p.current = Some(t.display_title());
            }
            if w.copy {
                let mut n = 0;
                let src = t.path.as_ref().unwrap();
                let tmp = own
                    .draft(&m.usb_path, |w| copy_file(src, w, &cancel, &prog).map(|k| n = k))
                    .map_err(|e| if cancel.load(Ordering::Relaxed) { "cancelled".to_string() } else { format!("{}: {e}", t.display_title()) })?;
                written.extend(own.place(&[(tmp, m.usb_path.clone())])?);
                report.copied_bytes += n;
            }
            if w.anlz {
                let (wf, segs) = db
                    .read(|c| Ok((model::waveform_detail(c, t.id)?, model::segments(c, t.id)?)))
                    .map_err(|e| e.to_string())?;
                let sr = t.sample_rate.unwrap_or(44100) as f64;
                let samples = (t.duration_ms.unwrap_or(0) as f64 / 1000.0 * sr) as u32;
                let e = |e: String| format!("ANLZ {}: {e}", t.display_title());
                anlz::write(&scratch, &m.usb_path, t, wf.as_ref(), &segs, samples).map_err(|x| e(x.to_string()))?;
                let mut drafts = vec![];
                for f in ANLZ_FILES {
                    let usb = format!("{}/{f}", m.anlz_dir);
                    let b = fs::read(scratch.join(f)).map_err(|x| e(x.to_string()))?;
                    drafts.push((own.draft(&usb, |w| w.write_all(&b)).map_err(e)?, usb));
                }
                written.extend(own.place(&drafts).map_err(e)?);
            }
            if let (Some(a), Some(aid)) = (m.artwork.as_ref().filter(|a| ours(a)), t.artwork_id) {
                let both = [a.clone(), medium_of(a)];
                if both.iter().any(|f| !on_stick(root, f).exists()) && both.iter().all(|f| own.may_write(f)) {
                    let pics = summit_core::scan::artwork_bytes(db, aid).ok().flatten().and_then(|(bytes, _)| thumbs(&bytes).ok());
                    if let Some(pics) = pics {
                        let mut drafts = vec![];
                        for (f, b) in both.iter().zip(&pics) {
                            drafts.push((own.draft(f, |w| w.write_all(b)).map_err(|e| format!("cover of {}: {e}", t.display_title()))?, f.clone()));
                        }
                        written.extend(own.place(&drafts)?);
                    }
                }
            }
            // (a new song stays among the leftovers: the databases don't list it yet)
            if let Some(e) = state.tracks.get_mut(&t.uid) {
                *e = m.clone();
            }
        }
        Ok(())
    };
    let copied = copy_all();
    let _ = fs::remove_dir_all(&scratch);
    let copied = copied.and_then(|()| {
        // Before the databases list them.
        if written.is_empty() {
            return Ok(());
        }
        set("flushing", 0, 0);
        flush::folders(to.root(), written.iter().map(PathBuf::as_path)).and_then(|()| flush::volume(to.root())).map_err(not_on_drive)
    });
    // The databases on the stick are still the old ones, and so is every file they list: a stopped run changes nothing
    // for the player, and the next one goes on from here.
    if let Err(e) = copied {
        let _ = own.write_manifest(&mut state);
        own.sweep(None);
        return Err(e);
    }

    // ---- databases, then delete what left
    set("database", 0, 2);
    if let Err(e) = write_databases(&to, &mut own, &mut state, &date, &name, &planned(&|_| true), &lib.nodes, &opts, &mut report) {
        let _ = own.write_manifest(&mut state);
        own.sweep(None);
        return Err(e);
    }
    set("database", 2, 2);
    own.settle();
    new_manifest.databases = state.databases.iter().filter(|(f, _)| to.root().join("PIONEER/rekordbox").join(f).exists()).map(|(f, v)| (f.clone(), v[v.len() - 1..].to_vec())).collect();
    new_manifest.leftovers = stale.clone();
    own.write_manifest(&mut new_manifest)?;
    set("removing", 0, stale.len());
    // (In a library that wasn't Summit's any more nothing goes; what is provably Summit's is still known next time.)
    new_manifest.leftovers = if own.hands_off {
        let used: HashSet<String> = new_manifest.tracks.values().map(|m| own::key(&m.usb_path)).collect();
        let left: Vec<ManifestTrack> = stale.iter().filter(|m| !used.contains(&own::key(&m.usb_path)) && own::there(&on_stick(root, &m.usb_path))).cloned().collect();
        report.left_alone = left.iter().map(|m| m.usb_path.clone()).collect();
        left
    } else {
        clear(&to, &mut own, &stale, &new_manifest, &mut report.left_alone, |k| set("removing", k, stale.len()))
    };
    for (key, p) in &old.artwork {
        if !new_manifest.artwork.contains_key(key) && ours(p) {
            for f in [medium_of(p), p.clone()] {
                let _ = own.delete(&f);
            }
        }
    }
    own.write_manifest(&mut new_manifest)?;
    own.sweep(None);
    report.written.push(MANIFEST.into());
    // Only now is it done: what is still in the Mac's memory would be lost with a stick that is pulled out.
    set("flushing", 0, 0);
    flush::folders(to.root(), [to.root().join("Contents/x"), to.root().join("PIONEER/USBANLZ/x")].iter().map(PathBuf::as_path))
        .and_then(|()| flush::volume(to.root()))
        .map_err(not_on_drive)?;

    if opts.verify {
        set("verifying", 0, 1);
        report.verify = Some(crate::verify::verify_usb(root, &lib, &new_manifest, &opts));
    }
    report.ms = t0.elapsed().as_millis() as u64;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn artwork_thumbnails_are_80_and_240_jpegs() {
        let img = image::RgbImage::from_fn(500, 300, |x, y| image::Rgb([x as u8, y as u8, 128]));
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        for (b, n) in thumbs(png.get_ref()).unwrap().iter().zip([80, 240]) {
            let i = image::load_from_memory(b).unwrap();
            assert_eq!((i.width(), i.height()), (n, n));
        }
    }

    #[test]
    fn sanitizes_for_fat() {
        assert_eq!(sanitize("AC/DC: Live?", 80), "AC_DC_ Live_");
        assert_eq!(sanitize("  trailing. ", 80), "trailing");
        assert_eq!(sanitize("", 80), "_");
        assert_eq!(sanitize(&"x".repeat(300), 100).len(), 100);
    }
}
