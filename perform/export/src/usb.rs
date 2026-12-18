//! CDJ/XDJ USB export: a Device Library (export.pdb + exportExt.pdb), a OneLibrary (exportLibrary.db), ANLZ files
//! and the audio, on a mounted volume.
//!
//! Incremental: a manifest on the stick (`PIONEER/SUMMIT/manifest.json`) remembers what Summit wrote: per track the
//! audio path, the source file identity and a digest of everything its ANLZ files depend on. A re-export copies
//! only new or changed audio, rewrites only changed ANLZ files, deletes what left the selection (only files the
//! manifest lists), and rebuilds the two small databases.
//!
//! Safety: only `Contents/` and `PIONEER/` on the target are written; a stick that already holds a rekordbox
//! export Summit didn't write is refused unless `replace_foreign` is set; the source audio is only read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use summit_core::Db;

use crate::model::{self, Library, Track};
use crate::{anlz, onelib, pdb};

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
    pub what: String, // added | updated | audio | removed | unchanged | skipped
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

fn usb_path_for(t: &Track, taken: &HashSet<String>) -> String {
    let artist = sanitize(t.album_artist.as_deref().filter(|s| !s.is_empty()).or(t.artist.as_deref()).unwrap_or("Unknown Artist"), 80);
    let album = sanitize(t.album.as_deref().filter(|s| !s.is_empty()).unwrap_or("Unknown Album"), 80);
    let src = t.path.as_ref().unwrap();
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mp3".into());
    let stem = sanitize(&src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| t.display_title()), 100);
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        let p = format!("/Contents/{artist}/{album}/{name}");
        if !taken.contains(&p.to_lowercase()) {
            return p;
        }
        n += 1;
    }
}

fn on_stick(root: &Path, usb: &str) -> PathBuf {
    root.join(usb.trim_start_matches('/'))
}

fn copy_file(src: &Path, dst: &Path, cancel: &AtomicBool, prog: &Mutex<Progress>) -> std::io::Result<u64> {
    if let Some(d) = dst.parent() {
        fs::create_dir_all(d)?;
    }
    let tmp = dst.with_extension("summit-part");
    let mut r = fs::File::open(src)?; // read-only
    let mut w = fs::File::create(&tmp)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(w);
            let _ = fs::remove_file(&tmp);
            return Err(std::io::Error::other("cancelled"));
        }
        let k = r.read(&mut buf)?;
        if k == 0 {
            break;
        }
        w.write_all(&buf[..k])?;
        n += k as u64;
        prog.lock().unwrap().bytes_done += k as u64;
    }
    w.sync_all()?;
    drop(w);
    fs::rename(&tmp, dst)?;
    Ok(n)
}

fn thumbs(bytes: &[u8], small: &Path, medium: &Path) -> Result<(), String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if let Some(d) = small.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    for (p, s) in [(small, 80u32), (medium, 240u32)] {
        let t = img.resize_to_fill(s, s, image::imageops::FilterType::Triangle).to_rgb8();
        let mut f = fs::File::create(p).map_err(|e| e.to_string())?;
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 85).encode_image(&t).map_err(|e| e.to_string())?;
    }
    Ok(())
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
    let s = fs::read_to_string(root.join(MANIFEST)).ok()?;
    serde_json::from_str(&s).ok()
}

/// Is there a rekordbox export here that Summit didn't write?
pub fn foreign_export(root: &Path) -> bool {
    let rb = root.join("PIONEER/rekordbox");
    (rb.join("export.pdb").exists() || rb.join("exportLibrary.db").exists()) && !root.join(MANIFEST).exists()
}

pub fn check_target(root: &Path) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let s = root.to_string_lossy();
    for bad in ["/", "/System", "/Users", "/Applications", "/Library"] {
        if s == bad {
            return Err(format!("refusing to export into {bad}"));
        }
    }
    if !home.is_empty() && (s == home || root.starts_with(format!("{home}/Music"))) {
        return Err("refusing to export into the home or Music folder".into());
    }
    Ok(())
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
    check_target(root)?;
    if foreign_export(root) && !opts.replace_foreign && !opts.dry_run {
        return Err("foreign_export: this drive already has a rekordbox library Summit didn't write".into());
    }
    let set = |phase: &str, done: usize, total: usize| {
        let mut p = prog.lock().unwrap();
        p.phase = phase.into();
        p.done = done;
        p.total = total;
    };
    set("reading", 0, 0);
    let mut lib: Library = db.read(|c| model::load(c, sel)).map_err(|e| e.to_string())?;
    let reference = match &opts.reference_xml {
        Some(p) if Path::new(p).is_file() => {
            let text = fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            crate::xml::reference_grids(&crate::xml::read(&text)?)
        }
        _ => HashMap::new(),
    };
    model::prepare(&mut lib, &reference, opts.mp3_adjust_ms);

    let old = read_manifest(root).unwrap_or_default();
    let mut report = Report { target: root.display().to_string(), dry_run: opts.dry_run, ..Default::default() };
    let date = crate::xml::date(summit_core::db::now_ms());

    // ---- plan
    let mut taken: HashSet<String> = HashSet::new();
    let mut new_manifest = Manifest { version: 1, exported_at: summit_core::db::now_ms(), ..Default::default() };
    struct Work {
        idx: usize,
        copy: bool,
        anlz: bool,
        digest: String,
    }
    let mut work: Vec<Work> = vec![];
    let mut plan_paths: Vec<(String, String, Option<String>)> = vec![];
    for (i, t) in lib.tracks.iter().enumerate() {
        let issues = model::issues(t);
        if issues.iter().any(|x| x.blocking) {
            report.skipped += 1;
            report.changes.push(Change {
                uid: t.uid.clone(),
                title: t.display_title(),
                what: "skipped".into(),
                reasons: issues.iter().map(|x| x.code.clone()).collect(),
            });
            continue;
        }
        let prev = old.tracks.get(&t.uid);
        // Same source file: same hash and size (and, without a hash, the same mtime).
        let same_src = prev.map(|m| m.src_hash == t.content_hash && m.src_size == t.size && (t.content_hash.is_some() || m.src_mtime_ns == t.mtime_ns)).unwrap_or(false);
        let usb = match prev {
            Some(m) if !taken.contains(&m.usb_path.to_lowercase()) => m.usb_path.clone(),
            _ => usb_path_for(t, &taken),
        };
        taken.insert(usb.to_lowercase());
        let anlz_dir = format!("/PIONEER/USBANLZ/{}", rbox_core::share::anlz_dir_usb(&usb).trim_start_matches("/PIONEER/USBANLZ/"));
        let digest = format!("{ANLZ_FORMAT}:{}", db.read(|c| Ok(model::digest(c, t))).unwrap_or_default());
        let dst = on_stick(root, &usb);
        let dst_ok = fs::metadata(&dst).map(|m| m.len() == t.size as u64).unwrap_or(false);
        let copy = !(same_src && dst_ok && prev.map(|m| m.usb_path == usb).unwrap_or(false));
        let anlz_ok = on_stick(root, &format!("{anlz_dir}/ANLZ0000.DAT")).exists();
        let anlz = copy || prev.map(|m| m.digest != digest || m.anlz_dir != anlz_dir).unwrap_or(true) || !anlz_ok;
        let what = if prev.is_none() {
            "added"
        } else if copy {
            "audio"
        } else if anlz {
            "updated"
        } else {
            "unchanged"
        };
        match what {
            "added" => report.added += 1,
            "audio" | "updated" => report.updated += 1,
            _ => report.unchanged += 1,
        }
        let reasons = issues.iter().map(|x| x.code.clone()).collect();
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
                    if !used.contains(&p) {
                        break p;
                    }
                    n += 1;
                }
            });
            new_manifest.artwork.insert(key, p.clone());
            p
        });
        plan_paths.push((usb.clone(), anlz_dir.clone(), art.clone()));
        new_manifest.tracks.insert(
            t.uid.clone(),
            ManifestTrack {
                usb_path: usb,
                anlz_dir,
                size: t.size as u64,
                src_size: t.size,
                src_mtime_ns: t.mtime_ns,
                src_hash: t.content_hash.clone(),
                digest: digest.clone(),
                artwork: art,
            },
        );
        work.push(Work { idx: i, copy, anlz, digest });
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
    if opts.dry_run {
        report.ms = t0.elapsed().as_millis() as u64;
        return Ok(report);
    }

    // Mark the drive as Summit's before writing anything, so an interrupted export can be resumed.
    if !root.join(MANIFEST).exists() {
        let m = root.join(MANIFEST);
        fs::create_dir_all(m.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&m, serde_json::to_vec(&Manifest { version: 1, ..Default::default() }).unwrap()).map_err(|e| e.to_string())?;
    }

    // ---- delete what left
    set("removing", 0, removed.len());
    let contents = root.join("Contents");
    for (k, (_, m)) in removed.iter().enumerate() {
        let a = on_stick(root, &m.usb_path);
        if !new_manifest.tracks.values().any(|x| x.usb_path == m.usb_path) {
            let _ = fs::remove_file(&a);
            if let Some(d) = a.parent() {
                remove_empty_dirs(d, &contents);
            }
        }
        if !new_manifest.tracks.values().any(|x| x.anlz_dir == m.anlz_dir) {
            let d = on_stick(root, &m.anlz_dir);
            for f in ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"] {
                let _ = fs::remove_file(d.join(f));
            }
            remove_empty_dirs(&d, &root.join("PIONEER/USBANLZ"));
        }
        set("removing", k + 1, removed.len());
    }
    for (key, p) in &old.artwork {
        if !new_manifest.artwork.contains_key(key) {
            let f = on_stick(root, p);
            let _ = fs::remove_file(&f);
            let _ = fs::remove_file(f.with_file_name(format!("{}_m.jpg", f.file_stem().unwrap_or_default().to_string_lossy())));
        }
    }

    // ---- audio, ANLZ, artwork
    let total = work.len();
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
            let n = copy_file(t.path.as_ref().unwrap(), &on_stick(root, &m.usb_path), &cancel, &prog).map_err(|e| format!("{}: {e}", t.display_title()))?;
            report.copied_bytes += n;
        }
        if w.anlz {
            let dir = on_stick(root, &m.anlz_dir);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let (wf, segs) = db
                .read(|c| Ok((model::waveform_detail(c, t.id)?, model::segments(c, t.id)?)))
                .map_err(|e| e.to_string())?;
            let sr = t.sample_rate.unwrap_or(44100) as f64;
            let samples = (t.duration_ms.unwrap_or(0) as f64 / 1000.0 * sr) as u32;
            anlz::write(&dir, &m.usb_path, t, wf.as_ref(), &segs, samples).map_err(|e| format!("ANLZ {}: {e}", t.display_title()))?;
        }
        if let (Some(a), Some(aid)) = (&m.artwork, t.artwork_id) {
            let small = on_stick(root, a);
            let medium = small.with_file_name(format!("{}_m.jpg", small.file_stem().unwrap_or_default().to_string_lossy()));
            if !small.exists() || !medium.exists() {
                if let Ok(Some((bytes, _))) = summit_core::scan::artwork_bytes(db, aid) {
                    let _ = thumbs(&bytes, &small, &medium);
                }
            }
        }
        let _ = &w.digest;
    }

    // ---- databases
    let plan: Vec<Planned> = work
        .iter()
        .zip(&plan_paths)
        .map(|(w, (usb, anlz_dir, art))| {
            let t = &lib.tracks[w.idx];
            let art = art.clone().filter(|a| on_stick(root, a).exists());
            Planned { track: t, usb_path: usb.clone(), anlz_dir: anlz_dir.clone(), artwork: art, size: t.size as u64, has_structure: true }
        })
        .collect();
    let name = opts.device_name.clone().unwrap_or_else(|| root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or("SUMMIT".into()));
    let rbdir = root.join("PIONEER/rekordbox");
    set("database", 0, 2);
    let ids = if opts.device_library {
        let ids = pdb::write(&rbdir, &date, &name, &plan, &lib.nodes).map_err(|e| format!("export.pdb: {e}"))?;
        report.written.push("PIONEER/rekordbox/export.pdb".into());
        report.written.push("PIONEER/rekordbox/exportExt.pdb".into());
        ids
    } else {
        plan.iter().enumerate().map(|(i, p)| (p.track.id, i as i64 + 1)).collect()
    };
    set("database", 1, 2);
    if opts.one_library {
        let scratch = unique_scratch("build");
        let r = onelib::write(&rbdir, &scratch, &date, &name, &plan, &lib.nodes, &ids);
        let _ = fs::remove_dir_all(&scratch);
        r?;
        report.written.push("PIONEER/rekordbox/exportLibrary.db".into());
    }
    set("database", 2, 2);
    let mpath = root.join(MANIFEST);
    fs::create_dir_all(mpath.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&mpath, serde_json::to_vec_pretty(&new_manifest).unwrap()).map_err(|e| e.to_string())?;
    report.written.push(MANIFEST.into());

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
        let d = tempfile::tempdir().unwrap();
        let img = image::RgbImage::from_fn(500, 300, |x, y| image::Rgb([x as u8, y as u8, 128]));
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (s, m) = (d.path().join("PIONEER/Artwork/00001/a1.jpg"), d.path().join("PIONEER/Artwork/00001/a1_m.jpg"));
        thumbs(png.get_ref(), &s, &m).unwrap();
        for (p, n) in [(s, 80), (m, 240)] {
            let i = image::open(&p).unwrap();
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
