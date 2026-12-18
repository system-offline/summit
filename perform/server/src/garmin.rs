//! Garmin watch music sync (port of src/summit/sync/garmin.py + mtp.py), in the app: libmtp and LAME are bundled
//! (see mtp.rs), so no Homebrew and no ffmpeg at run time.
//!
//! Most music Garmins (Forerunner, Fenix, Venu…) talk MTP only; a few older ones mount as a USB drive with a GARMIN/
//! folder. Both sit behind the same small filesystem interface.
//!
//! Garmin's MTP stack remembers every filename that ever existed on the watch: re-sending a deleted name reports
//! success and is silently dropped. So tracks go over as never-reused numbered files (Music/A0001.mp3, …) and the
//! watch reads titles from the tags. The number counter and the track → file map live in a per-watch index in
//! MusicSync's folder, the same file the Python helper kept, so numbers already burned stay burned.
//!
//! Format: MP3 (CBR at `garmin_bitrate`, ID3v2.3 tags), as the helper sent and as was checked on a Forerunner 965.
//! `garmin_format: "aac"` sends AAC .m4a instead (the watches list M4A/AAC as supported; not yet checked on a watch).
//! Music files are only read; conversions go to MusicSync's cache.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::devsync::{human, Rec, SJob, SyncLib};
use crate::mtp;
use crate::{ApiError, Inner};

const MUSIC: &str = "Music";
const AUDIO_EXTS: [&str; 4] = ["mp3", "m4a", "aac", "wav"];
/// Reopen the session every N sends; long sessions drop on some watches.
const MTP_BATCH: usize = 50;

// ------------------------------------------------------------------------------------------------ detection

#[cfg(target_os = "macos")]
mod usb {
    use std::ffi::{c_char, c_void};

    use crate::sys::{cfstr, CFRelease};

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, it: *mut u32) -> i32;
        fn IOIteratorNext(it: u32) -> u32;
        fn IOObjectRelease(o: u32) -> i32;
        fn IORegistryEntryCreateCFProperty(e: u32, key: *const c_void, alloc: *const c_void, opts: u32) -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNumberGetValue(n: *const c_void, kind: i32, out: *mut c_void) -> u8;
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFStringGetTypeID() -> usize;
    }

    fn prop(e: u32, key: &str) -> *const c_void {
        let k = cfstr(key);
        let v = unsafe { IORegistryEntryCreateCFProperty(e, k as *const c_void, std::ptr::null(), 0) };
        unsafe { CFRelease(k as _) };
        v
    }

    /// Product name of a Garmin on USB, or None. Reads the IORegistry only: never opens an MTP session (which would
    /// fight a running sync).
    pub fn garmin() -> Option<String> {
        let mut found = None;
        unsafe {
            for class in [c"IOUSBHostDevice", c"IOUSBDevice"] {
                let mut it = 0u32;
                if IOServiceGetMatchingServices(0, IOServiceMatching(class.as_ptr()), &mut it) != 0 {
                    continue;
                }
                loop {
                    let e = IOIteratorNext(it);
                    if e == 0 {
                        break;
                    }
                    if found.is_none() {
                        let v = prop(e, "idVendor");
                        let mut vid: i32 = 0;
                        if !v.is_null() {
                            if CFGetTypeID(v) == CFNumberGetTypeID() {
                                CFNumberGetValue(v, 3, &mut vid as *mut i32 as *mut c_void);
                            }
                            CFRelease(v as _);
                        }
                        if vid == 0x091E {
                            let mut name = String::from("Garmin");
                            for key in ["USB Product Name", "kUSBProductString"] {
                                let s = prop(e, key);
                                if !s.is_null() {
                                    if CFGetTypeID(s) == CFStringGetTypeID() {
                                        if let Some(n) = crate::sys::cf_string(s as _) {
                                            name = n;
                                        }
                                    }
                                    CFRelease(s as _);
                                    break;
                                }
                            }
                            found = Some(name);
                        }
                    }
                    IOObjectRelease(e);
                }
                IOObjectRelease(it);
                if found.is_some() {
                    break;
                }
            }
        }
        found
    }
}

#[cfg(not(target_os = "macos"))]
mod usb {
    pub fn garmin() -> Option<String> {
        None
    }
}

/// Mount point of a mass-storage Garmin (a volume with GARMIN/ at its root).
fn garmin_volume() -> Option<PathBuf> {
    let rd = std::fs::read_dir("/Volumes").ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.join("GARMIN").is_dir() && crate::devsync::is_mount(&p) {
            return Some(p);
        }
    }
    None
}

pub fn mtp_available() -> bool {
    mtp::available().is_ok()
}

pub fn status() -> Value {
    let vol = garmin_volume();
    let usb = if vol.is_none() { usb::garmin() } else { None };
    let mut out = json!({"id": "garmin", "name": "Garmin", "kind": "Watch", "connected": vol.is_some() || usb.is_some()});
    if let Some(v) = vol {
        let (free, cap) = crate::devsync::free_and_capacity(&v);
        out["mode"] = json!("volume");
        out["detail"] = json!(format!("USB drive at {}", v.display()));
        out["free"] = json!(free);
        out["capacity"] = json!(cap);
    } else if let Some(name) = usb {
        out["mode"] = json!("mtp");
        out["name"] = json!(name);
        out["detail"] = json!("Connected over MTP");
        if let Err(e) = mtp::available() {
            out["warning"] = json!(format!("Summit can't talk to the watch: {e}"));
        }
    } else {
        out["detail"] = json!("Plug the watch in with its USB cable");
    }
    out
}

// ------------------------------------------------------------------------------------------------ the watch's files

#[derive(Clone, Debug)]
struct Item {
    id: Id,
    name: String,
    /// relative to Music/
    path: String,
    size: u64,
    folder: bool,
}

#[derive(Clone, Debug)]
enum Id {
    Mtp(u32),
    Path(PathBuf),
}

enum Fs {
    Mtp { dev: Option<mtp::Device>, storage: u32, music: Option<u32>, key: String, model: String },
    Vol { root: PathBuf, music: PathBuf, key: String, model: String },
}

fn open_fs() -> Result<Fs, String> {
    if let Some(v) = garmin_volume() {
        let root = std::fs::canonicalize(&v).map_err(|e| e.to_string())?;
        let music = root.join(MUSIC);
        std::fs::create_dir_all(&music).map_err(|e| e.to_string())?;
        let base = root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(Fs::Vol { key: format!("vol-{base}"), model: format!("Garmin ({base})"), root, music });
    }
    if usb::garmin().is_none() {
        return Err("No Garmin connected.".into());
    }
    let mut f = Fs::Mtp { dev: None, storage: 0, music: None, key: String::new(), model: String::new() };
    f.open_mtp()?;
    Ok(f)
}

impl Fs {
    fn open_mtp(&mut self) -> Result<(), String> {
        if let Fs::Mtp { dev, storage, music, key, model } = self {
            *dev = None;
            let d = mtp::Device::open(3)?;
            let (m, name, serial) = d.info();
            *key = format!("mtp-{}", [&serial, &m].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_else(|| "garmin".into()));
            *model = [&name, &m].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_else(|| "Garmin".into());
            *storage = d.primary_storage()?.id;
            *music = d.find_folder(*storage, MUSIC)?;
            *dev = Some(d);
        }
        Ok(())
    }

    fn reopen(&mut self) -> Result<(), String> {
        self.open_mtp()
    }

    fn key(&self) -> &str {
        match self {
            Fs::Mtp { key, .. } | Fs::Vol { key, .. } => key,
        }
    }

    fn model(&self) -> &str {
        match self {
            Fs::Mtp { model, .. } | Fs::Vol { model, .. } => model,
        }
    }

    fn dev(&self) -> Result<&mtp::Device, String> {
        match self {
            Fs::Mtp { dev: Some(d), .. } => Ok(d),
            _ => Err("the watch session closed".into()),
        }
    }

    /// (free, capacity)
    fn space(&self) -> Result<(u64, u64), String> {
        match self {
            Fs::Mtp { .. } => {
                let s = self.dev()?.primary_storage()?;
                Ok((s.free, s.capacity))
            }
            Fs::Vol { root, .. } => {
                let (f, c) = crate::devsync::free_and_capacity(root);
                Ok((f as u64, c as u64))
            }
        }
    }

    /// Refuse anything outside the watch's Music/ (and anything reached through a link).
    fn guard(music: &Path, p: &Path) -> Result<PathBuf, String> {
        let parent = p.parent().ok_or("bad path")?;
        let real = std::fs::canonicalize(parent).map_err(|e| e.to_string())?.join(p.file_name().ok_or("bad path")?);
        if !real.starts_with(music) || real == music || std::fs::symlink_metadata(&real).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            return Err(format!("refusing to touch {}: not inside {}", real.display(), music.display()));
        }
        Ok(real)
    }

    /// Files directly in Music/ (where the synced tracks and playlists live), by name.
    fn list_music(&self) -> Result<BTreeMap<String, Item>, String> {
        let mut out = BTreeMap::new();
        match self {
            Fs::Mtp { storage, music, .. } => {
                let Some(m) = music else { return Ok(out) };
                for i in self.dev()?.list(*storage, *m)? {
                    if !i.folder {
                        out.insert(i.name.clone(), Item { id: Id::Mtp(i.id), path: i.name.clone(), name: i.name, size: i.size, folder: false });
                    }
                }
            }
            Fs::Vol { music, .. } => {
                for e in std::fs::read_dir(music).map_err(|e| e.to_string())?.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    let Ok(md) = e.metadata() else { continue };
                    if md.is_file() && !n.starts_with('.') {
                        out.insert(n.clone(), Item { id: Id::Path(e.path()), path: n.clone(), name: n, size: md.len(), folder: false });
                    }
                }
            }
        }
        Ok(out)
    }

    /// Everything under Music/: (files, folders), folders deepest first. Slow over MTP (~30 ms an object).
    fn walk_music(&self, mut progress: impl FnMut(usize) -> Result<(), String>) -> Result<(Vec<Item>, Vec<Item>), String> {
        let (mut files, mut folders) = (vec![], vec![]);
        match self {
            Fs::Mtp { storage, music, .. } => {
                let Some(m) = music else { return Ok((files, folders)) };
                let dev = self.dev()?;
                fn walk(
                    dev: &mtp::Device,
                    sid: u32,
                    pid: u32,
                    prefix: &str,
                    files: &mut Vec<Item>,
                    folders: &mut Vec<Item>,
                    progress: &mut dyn FnMut(usize) -> Result<(), String>,
                ) -> Result<(), String> {
                    for i in dev.list(sid, pid)? {
                        let path = format!("{prefix}{}", i.name);
                        if i.folder {
                            walk(dev, sid, i.id, &format!("{path}/"), files, folders, progress)?;
                            folders.push(Item { id: Id::Mtp(i.id), name: i.name, path, size: 0, folder: true });
                        } else {
                            files.push(Item { id: Id::Mtp(i.id), name: i.name, path, size: i.size, folder: false });
                            if files.len() % 25 == 0 {
                                progress(files.len())?;
                            }
                        }
                    }
                    Ok(())
                }
                walk(dev, *storage, *m, "", &mut files, &mut folders, &mut progress)?;
            }
            Fs::Vol { music, .. } => {
                for e in walkdir::WalkDir::new(music).contents_first(true).follow_links(false).into_iter().flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    let rel = e.path().strip_prefix(music).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
                    if rel.is_empty() || n.starts_with('.') {
                        continue;
                    }
                    if e.file_type().is_dir() {
                        folders.push(Item { id: Id::Path(e.path().into()), name: n, path: rel, size: 0, folder: true });
                    } else if e.file_type().is_file() {
                        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                        files.push(Item { id: Id::Path(e.path().into()), name: n, path: rel, size, folder: false });
                    }
                }
            }
        }
        Ok((files, folders))
    }

    fn send(&mut self, local: &Path, name: &str) -> Result<(), String> {
        match self {
            Fs::Mtp { storage, music, dev, .. } => {
                let d = dev.as_ref().ok_or("the watch session closed")?;
                let m = match music {
                    Some(m) => *m,
                    None => {
                        let id = d.ensure_folder(*storage, MUSIC)?;
                        *music = Some(id);
                        id
                    }
                };
                d.send(local, name, *storage, m)
            }
            Fs::Vol { music, .. } => {
                let dst = Self::guard(music, &music.join(name))?;
                let part = dst.with_file_name(format!("{name}.part"));
                // Bytes only: no extended attributes, so no "._" AppleDouble files on the watch's FAT volume.
                let mut from = std::fs::File::open(local).map_err(|e| e.to_string())?;
                let mut to = std::fs::File::create(&part).map_err(|e| e.to_string())?;
                std::io::copy(&mut from, &mut to).map_err(|e| e.to_string())?;
                to.sync_all().map_err(|e| e.to_string())?;
                std::fs::rename(&part, &dst).map_err(|e| e.to_string())
            }
        }
    }

    fn delete(&self, item: &Item) -> Result<(), String> {
        match (&item.id, self) {
            (Id::Mtp(id), Fs::Mtp { .. }) => self.dev()?.delete(*id),
            (Id::Path(p), Fs::Vol { music, .. }) => {
                let p = Self::guard(music, p)?;
                if item.folder {
                    std::fs::remove_dir(&p).map_err(|e| e.to_string())
                } else {
                    std::fs::remove_file(&p).map_err(|e| e.to_string())
                }
            }
            _ => Err("mismatched item".into()),
        }
    }

    fn read_text(&self, item: &Item) -> Result<String, String> {
        match &item.id {
            Id::Mtp(id) => {
                let d = tempfile_dir()?;
                let p = d.join("x");
                self.dev()?.download(*id, &p)?;
                let t = std::fs::read(&p).map_err(|e| e.to_string());
                let _ = std::fs::remove_dir_all(&d);
                Ok(String::from_utf8_lossy(&t?).into_owned())
            }
            Id::Path(p) => Ok(String::from_utf8_lossy(&std::fs::read(p).map_err(|e| e.to_string())?).into_owned()),
        }
    }
}

fn tempfile_dir() -> Result<PathBuf, String> {
    let d = std::env::temp_dir().join(format!("summit-garmin-{}-{}", std::process::id(), crate::lan::now_s() as u64));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

// ------------------------------------------------------------------------------------------------ index + helpers

fn index_path(dir: &Path, key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    dir.join("garmin").join(format!("{safe}.json"))
}

fn load_index(dir: &Path, key: &str) -> Map<String, Value> {
    let mut idx: Map<String, Value> =
        std::fs::read(index_path(dir, key)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    idx.entry("next").or_insert(json!(1)); // never decremented, never reset
    idx.entry("tracks").or_insert(json!({})); // library rel -> {file, src_size, src_mtime}
    idx.entry("playlists").or_insert(json!({})); // playlist name -> {file, hash}
    idx.entry("pl_versions").or_insert(json!({})); // playlist name -> last version suffix used
    idx
}

fn save_index(dir: &Path, key: &str, idx: &Map<String, Value>) -> Result<(), String> {
    let p = index_path(dir, key);
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(idx.clone())).unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

pub fn ascii_safe(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let a: String = s.nfkd().filter(|c| c.is_ascii()).collect();
    let r: String = a.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let t = r.trim_matches(|c| c == ' ' || c == '.');
    if t.is_empty() {
        "Playlist".into()
    } else {
        t.into()
    }
}

fn ext(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn is_audio(name: &str) -> bool {
    AUDIO_EXTS.contains(&ext(name).as_str())
}

fn is_playlist(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".m3u") || l.ends_with(".m3u8")
}

fn kbps(cfg: &Map<String, Value>) -> u32 {
    let s = cfg.get("garmin_bitrate").and_then(Value::as_str).unwrap_or("320k");
    s.strip_suffix('k').and_then(|n| n.parse().ok()).unwrap_or(320)
}

fn aac(cfg: &Map<String, Value>) -> bool {
    cfg.get("garmin_format").and_then(Value::as_str) == Some("aac")
}

fn src_path(r: &Rec) -> &str {
    r.path.as_deref().unwrap_or("")
}

/// A lossy AAC .m4a (not ALAC): sent as it is in AAC mode.
fn is_lossy_m4a(r: &Rec) -> bool {
    let p = src_path(r).to_lowercase();
    (p.ends_with(".m4a") || p.ends_with(".aac")) && r.secs > 0 && (r.size as f64 * 8.0 / 1000.0 / r.secs as f64) <= 400.0
}

/// Sent without converting.
fn as_is(r: &Rec, cfg: &Map<String, Value>) -> bool {
    src_path(r).to_lowercase().ends_with(".mp3") || (aac(cfg) && is_lossy_m4a(r))
}

fn estimate_size(r: &Rec, cfg: &Map<String, Value>) -> u64 {
    if as_is(r, cfg) {
        return r.size;
    }
    let k = if aac(cfg) { kbps(cfg).min(320) } else { kbps(cfg) };
    (r.secs.max(0) as u64) * k as u64 * 1000 / 8 + 64 * 1024
}

/// MusicSync's cache (shared with the old helper); `SUMMIT_SYNC_CACHE` points tests elsewhere.
fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SUMMIT_SYNC_CACHE") {
        return PathBuf::from(d);
    }
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Library/Caches/MusicSync")
}

fn mtime_s(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Local file to send: the original when it can go as it is, else a cached conversion (the same cache key as the
/// helper's, so its MP3s are reused).
fn prepare(r: &Rec, cfg: &Map<String, Value>) -> Result<PathBuf, String> {
    let src = PathBuf::from(src_path(r));
    if as_is(r, cfg) {
        return Ok(src);
    }
    let md = std::fs::metadata(&src).map_err(|e| e.to_string())?;
    let rate = cfg.get("garmin_bitrate").and_then(Value::as_str).unwrap_or("320k").to_string();
    let a = aac(cfg);
    let key_src = if a { format!("{}|{}|{}|{}|aac", src.display(), md.len(), mtime_s(&md), rate) } else { format!("{}|{}|{}|{}", src.display(), md.len(), mtime_s(&md), rate) };
    let key = hex(&Sha1::digest(key_src.as_bytes()));
    let (sub, extn) = if a { ("m4a", "m4a") } else { ("mp3", "mp3") };
    let out = cache_dir().join(sub).join(format!("{key}.{extn}"));
    if out.exists() {
        return Ok(out);
    }
    std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = out.with_file_name(format!("{key}.part.{extn}"));
    let name = src.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let enc = if a { crate::transcode::to_aac(&src, &tmp, kbps(cfg).min(320)) } else { mtp::to_mp3(&src, &tmp, kbps(cfg)) };
    if let Err(e) = enc.and_then(|_| tag(&src, &tmp, r)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("couldn't convert {name}: {e}"));
    }
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Copy the source's tags (not its pictures) onto the converted file: the watch shows titles from the tags.
/// ID3v2.3 for MP3, as the helper wrote. Title / artist fall back to the library's.
fn tag(src: &Path, dst: &Path, r: &Rec) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::prelude::*;
    use lofty::tag::{ItemKey, Tag, TagType};
    let tt = if ext(&dst.to_string_lossy()) == "mp3" { TagType::Id3v2 } else { TagType::Mp4Ilst };
    let from = lofty::read_from_path(src).ok().and_then(|f| f.primary_tag().or_else(|| f.first_tag()).cloned());
    // Only the text the watch uses (a whole re-mapped tag can carry frames ID3 can't write, like a text rating).
    let mut t = Tag::new(tt);
    if let Some(f) = &from {
        for k in [
            ItemKey::TrackTitle, ItemKey::TrackArtist, ItemKey::AlbumTitle, ItemKey::AlbumArtist, ItemKey::TrackNumber,
            ItemKey::TrackTotal, ItemKey::DiscNumber, ItemKey::DiscTotal, ItemKey::Year, ItemKey::RecordingDate,
            ItemKey::Genre, ItemKey::Composer,
        ] {
            if let Some(v) = f.get_string(&k) {
                t.insert_text(k, v.to_string());
            }
        }
    }
    if t.title().is_none() && !r.name.is_empty() {
        t.set_title(r.name.clone());
    }
    if t.artist().is_none() && !r.artist.is_empty() {
        t.set_artist(r.artist.clone());
    }
    t.save_to_path(dst, WriteOptions::default().use_id3v23(true)).map_err(|e| format!("tags: {e}"))
}

/// One playlist file. Default ("garmin") copies what Garmin Express writes, read off a Forerunner 965: no header,
/// one absolute upper-case path per line, CRLF.
fn render_playlist(entries: &[(&Rec, String)], cfg: &Map<String, Value>) -> String {
    let fmt = cfg.get("garmin_playlist_line").and_then(Value::as_str).unwrap_or("garmin");
    let mut lines = vec![];
    if fmt != "garmin" {
        lines.push("#EXTM3U".to_string());
    }
    for (r, f) in entries {
        if fmt == "garmin" {
            lines.push(format!("0:/{MUSIC}/{f}").to_uppercase());
            continue;
        }
        let label = if r.artist.is_empty() { r.name.clone() } else { format!("{} - {}", r.artist, r.name) };
        lines.push(format!("#EXTINF:{},{}", r.secs, ascii_safe(&label)));
        lines.push(fmt.replace("{file}", f));
    }
    lines.join("\r\n") + "\r\n"
}

fn playlist_tracks<'a>(lib: &'a SyncLib, name: &str) -> Vec<&'a Rec> {
    lib.meta.iter().find(|p| p.name == name).map(|p| p.ids.iter().filter_map(|i| lib.syncable(i)).collect()).unwrap_or_default()
}

/// Ordered unique syncable tracks across the chosen playlists.
fn desired<'a>(lib: &'a SyncLib, names: &[String]) -> Vec<&'a Rec> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for n in names {
        for r in playlist_tracks(lib, n) {
            if seen.insert(r.rel.clone().unwrap_or_default()) {
                out.push(r);
            }
        }
    }
    out
}

fn label(r: &Rec) -> String {
    if r.artist.is_empty() {
        r.name.clone()
    } else {
        format!("{} - {}", r.artist, r.name)
    }
}

fn src_stamp(r: &Rec) -> Option<(u64, i64)> {
    std::fs::metadata(src_path(r)).ok().map(|m| (m.len(), mtime_s(&m)))
}

// ------------------------------------------------------------------------------------------------ read / plan / apply

fn contents(dir: &Path, job: &SJob) -> Result<Value, String> {
    job.step("Opening the watch…", None, None)?;
    let _g = mtp::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let fs = open_fs()?;
    let idx = load_index(dir, fs.key());
    let (free, cap) = fs.space()?;
    let (files, _) = fs.walk_music(|n| job.step(format!("Reading the watch… {n} files"), None, None))?;
    let managed: HashSet<String> = idx["tracks"].as_object().unwrap().values().filter_map(|e| e["file"].as_str().map(str::to_string)).collect();
    let audio: Vec<&Item> = files.iter().filter(|f| is_audio(&f.name)).collect();
    let pl_by_file: HashMap<String, String> =
        idx["playlists"].as_object().unwrap().iter().filter_map(|(k, v)| v["file"].as_str().map(|f| (f.to_string(), k.clone()))).collect();
    let mut pls: Vec<&Item> = files.iter().filter(|f| is_playlist(&f.name)).collect();
    pls.sort_by_key(|f| f.path.to_lowercase());
    let mut playlists = vec![];
    for f in pls {
        let count = fs.read_text(f).ok().map(|t| t.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count());
        let stem = f.path.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| f.path.clone());
        playlists.push(json!({"name": stem, "tracks": count, "library_name": pl_by_file.get(&f.path)}));
    }
    Ok(json!({
        "model": fs.model(), "tracks": audio.len(), "track_bytes": audio.iter().map(|f| f.size).sum::<u64>(),
        "managed": audio.iter().filter(|f| managed.contains(&f.path)).count(),
        "unmanaged": audio.iter().filter(|f| !managed.contains(&f.path)).count(),
        "playlists": playlists, "free": free, "capacity": cap,
    }))
}

struct Plan<'a> {
    send: Vec<&'a Rec>,
    del_files: Vec<String>,
    gone: Vec<String>,
    pl_remove: Vec<String>,
    summary: Value,
}

fn plan<'a>(dir: &Path, lib: &'a SyncLib, names: &[String], cfg: &Map<String, Value>, fs: &Fs) -> Result<Plan<'a>, String> {
    let idx = load_index(dir, fs.key());
    let files = fs.list_music()?;
    let (free, cap) = fs.space()?;
    let want = desired(lib, names);
    let want_rels: HashSet<&str> = want.iter().filter_map(|r| r.rel.as_deref()).collect();
    let tracks = idx["tracks"].as_object().unwrap();
    let (mut keep, mut send, mut replace) = (0usize, vec![], vec![]);
    for r in &want {
        let e = tracks.get(r.rel.as_deref().unwrap_or(""));
        let file = e.and_then(|e| e["file"].as_str()).unwrap_or("");
        let fresh = e.is_some_and(|e| src_stamp(r).is_some_and(|(s, m)| e["src_size"].as_u64() == Some(s) && e["src_mtime"].as_i64() == Some(m)));
        if fresh && files.contains_key(file) {
            keep += 1;
        } else {
            send.push(*r);
            if e.is_some() && files.contains_key(file) {
                replace.push(file.to_string());
            }
        }
    }
    let mut remove = vec![];
    let mut gone = vec![];
    for (rel, e) in tracks {
        if want_rels.contains(rel.as_str()) {
            continue;
        }
        let f = e["file"].as_str().unwrap_or("");
        if files.contains_key(f) {
            remove.push(f.to_string());
        } else {
            gone.push(rel.clone());
        }
    }
    let names_set: HashSet<&String> = names.iter().collect();
    let pl_remove: Vec<String> = idx["playlists"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, v)| !names_set.contains(k) && v["file"].as_str().is_some_and(|f| files.contains_key(f)))
        .map(|(_, v)| v["file"].as_str().unwrap().to_string())
        .collect();
    let mut del_files = remove.clone();
    del_files.extend(replace.iter().cloned());
    let add_bytes: u64 = send.iter().map(|r| estimate_size(r, cfg)).sum();
    let del_bytes: u64 = del_files.iter().filter_map(|f| files.get(f)).map(|i| i.size).sum();
    let net = add_bytes as i64 - del_bytes as i64;
    let managed: HashSet<&str> = tracks.values().filter_map(|e| e["file"].as_str()).collect();
    let unmanaged = files.keys().filter(|f| is_audio(f) && !managed.contains(f.as_str())).count();
    let transcode = send.iter().filter(|r| !as_is(r, cfg)).count();
    let summary = json!({
        "model": fs.model(), "playlists_selected": names.len(), "tracks_selected": want.len(), "unchanged": keep,
        "add": send.len(), "add_bytes": add_bytes, "transcode": transcode,
        "delete": remove.len(), "replace": replace.len(), "delete_bytes": del_bytes,
        "playlists_delete": pl_remove.len(), "unmanaged": unmanaged,
        "free": free, "capacity": cap, "net": net, "fits": net <= free as i64,
        "add_sample": send.iter().take(15).map(|r| label(r)).collect::<Vec<_>>(),
        "format": if aac(cfg) { "aac" } else { "mp3" },
    });
    Ok(Plan { send, del_files, gone, pl_remove, summary })
}

fn apply(dir: &Path, lib: &SyncLib, names: &[String], cfg: &Map<String, Value>, job: &SJob) -> Result<Value, String> {
    job.step("Opening the watch…", None, None)?;
    let _g = mtp::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut fs = open_fs()?;
    let p = plan(dir, lib, names, cfg, &fs)?;
    let s = &p.summary;
    if !s["fits"].as_bool().unwrap_or(false) {
        return Err(format!(
            "Not enough space on the watch: need {} more, have {}",
            human(s["net"].as_f64().unwrap_or(0.0)),
            human(s["free"].as_f64().unwrap_or(0.0))
        ));
    }
    let key = fs.key().to_string();
    let mut idx = load_index(dir, &key);
    let total = p.del_files.len() + p.pl_remove.len() + p.send.len() + names.len();
    let (mut n, mut errors) = (0usize, 0usize);

    // 1. Deletions first, to free space.
    let files = fs.list_music()?;
    for f in p.del_files.iter().chain(&p.pl_remove) {
        n += 1;
        job.step(format!("Removing {f}"), Some(n), Some(total))?;
        if let Some(it) = files.get(f) {
            match fs.delete(it) {
                Ok(()) => job.note(format!("- {f}")),
                Err(e) => {
                    errors += 1;
                    job.note(format!("FAIL delete {f}: {e}"));
                }
            }
        }
    }
    {
        let del: HashSet<&String> = p.del_files.iter().collect();
        let gone: HashSet<&String> = p.gone.iter().collect();
        let t = idx.get_mut("tracks").unwrap().as_object_mut().unwrap();
        t.retain(|rel, e| !(e["file"].as_str().is_some_and(|f| del.contains(&f.to_string())) || gone.contains(rel)));
        let plr: HashSet<&String> = p.pl_remove.iter().collect();
        let pl = idx.get_mut("playlists").unwrap().as_object_mut().unwrap();
        pl.retain(|_, v| !v["file"].as_str().is_some_and(|f| plr.contains(&f.to_string())));
    }
    save_index(dir, &key, &idx)?;

    // 2. Tracks. Numbers are burned before sending, so a crash can never reuse one.
    let mut batch: Vec<(&Rec, String)> = vec![];
    let (mut sent, mut sent_bytes) = (0usize, 0u64);
    let ext_out = if aac(cfg) { "m4a" } else { "mp3" };
    let verify = |fs: &Fs, batch: &mut Vec<(&Rec, String)>, idx: &mut Map<String, Value>, errors: &mut usize| -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        let present = fs.list_music()?;
        for (r, f) in batch.drain(..) {
            if present.contains_key(&f) {
                let (sz, mt) = src_stamp(r).unwrap_or((0, 0));
                idx["tracks"][r.rel.as_deref().unwrap_or("")] = json!({"file": f, "src_size": sz, "src_mtime": mt});
            } else {
                *errors += 1;
                job.note(format!("FAIL {f} ({}): the watch accepted it but it is not there", r.name));
            }
        }
        save_index(dir, &key, idx)
    };
    for r in &p.send {
        n += 1;
        let l = label(r);
        let res = (|| -> Result<(String, u64), String> {
            if !as_is(r, cfg) {
                job.step(format!("Converting {l}"), Some(n), Some(total))?;
            }
            let local = prepare(r, cfg)?;
            let next = idx["next"].as_u64().unwrap_or(1);
            let e = if as_is(r, cfg) { ext(src_path(r)) } else { ext_out.to_string() };
            let fname = format!("A{next:04}.{e}");
            idx["next"] = json!(next + 1);
            save_index(dir, &key, &idx)?;
            job.step(format!("Sending {l}"), Some(n), Some(total))?;
            fs.send(&local, &fname)?;
            Ok((fname, std::fs::metadata(&local).map(|m| m.len()).unwrap_or(0)))
        })();
        match res {
            Ok((fname, size)) => {
                job.note(format!("+ {fname}  {l}"));
                batch.push((r, fname));
                sent += 1;
                sent_bytes += size;
            }
            Err(e) if e.starts_with('\u{0}') => return Err(e),
            Err(e) => {
                errors += 1;
                job.note(format!("FAIL {l}: {e}"));
            }
        }
        if batch.len() >= MTP_BATCH {
            verify(&fs, &mut batch, &mut idx, &mut errors)?;
            fs.reopen()?;
        }
    }
    verify(&fs, &mut batch, &mut idx, &mut errors)?;

    // 3. Playlists, pointing at whatever numbered files the tracks have.
    let mut files = fs.list_music()?;
    let tmpd = tempfile_dir()?;
    for name in names {
        n += 1;
        job.step(format!("Writing playlist {name}"), Some(n), Some(total))?;
        let entries: Vec<(&Rec, String)> = playlist_tracks(lib, name)
            .into_iter()
            .filter_map(|r| idx["tracks"].get(r.rel.as_deref().unwrap_or("")).and_then(|e| e["file"].as_str()).map(|f| (r, f.to_string())))
            .collect();
        let text = render_playlist(&entries, cfg);
        let digest = hex(&Sha1::digest(text.as_bytes()));
        let cur = idx["playlists"].get(name).cloned();
        let cur_file = cur.as_ref().and_then(|c| c["file"].as_str()).map(str::to_string);
        if cur.as_ref().is_some_and(|c| c["hash"].as_str() == Some(&digest)) && cur_file.as_ref().is_some_and(|f| files.contains_key(f)) {
            continue;
        }
        let base = ascii_safe(name);
        let local = tmpd.join("p.m3u8");
        std::fs::write(&local, &text).map_err(|e| e.to_string())?;
        if let Some(f) = cur_file.as_ref().and_then(|f| files.get(f)) {
            if let Err(e) = fs.delete(f) {
                job.note(format!("FAIL removing old {}: {e}", f.name));
            }
        }
        // Same name first; if the watch silently drops it (a remembered name), a versioned one.
        let mut ver = idx["pl_versions"].get(name).and_then(Value::as_u64).unwrap_or(1);
        let mut kept = false;
        for _ in 0..2 {
            let fname = if ver <= 1 { format!("{base}.m3u8") } else { format!("{base} v{ver}.m3u8") };
            if let Err(e) = fs.send(&local, &fname) {
                job.note(format!("FAIL playlist {fname}: {e}"));
            }
            files = fs.list_music()?;
            if files.contains_key(&fname) {
                idx["playlists"][name] = json!({"file": fname, "hash": digest});
                idx["pl_versions"][name] = json!(ver);
                job.note(format!("♪ {fname} ({} tracks)", entries.len()));
                kept = true;
                break;
            }
            ver += 1;
            idx["pl_versions"][name] = json!(ver);
        }
        if !kept {
            errors += 1;
            job.note(format!("FAIL playlist {name}: the watch did not keep it"));
        }
        save_index(dir, &key, &idx)?;
    }
    let _ = std::fs::remove_dir_all(&tmpd);
    let (free, _) = fs.space()?;
    Ok(json!({"sent": sent, "sent_bytes": sent_bytes, "deleted": p.del_files.len(), "playlists": names.len(), "errors": errors, "free": free}))
}

/// Delete every track and playlist under the watch's Music/ (subfolders too: Garmin Express files music as
/// Artist/Album/). Keeps the index's counter and versions: names stay burned.
fn wipe(dir: &Path, job: &SJob) -> Result<Value, String> {
    job.step("Opening the watch…", None, None)?;
    let _g = mtp::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut fs = open_fs()?;
    let (files, folders) = fs.walk_music(|n| job.step(format!("Reading the watch… {n} files"), None, None))?;
    let targets: Vec<&Item> = files.iter().filter(|f| is_audio(&f.name) || is_playlist(&f.name)).collect();
    let total = targets.len() + folders.len();
    for (i, f) in targets.iter().enumerate() {
        job.step(format!("Deleting {}", f.path), Some(i + 1), Some(total))?;
        if let Err(e) = fs.delete(f) {
            job.note(format!("FAIL {}: {e}", f.path));
        }
        if (i + 1) % MTP_BATCH == 0 {
            if let Fs::Mtp { .. } = fs {
                fs.reopen()?;
            }
        }
    }
    // The emptied folders, deepest first; one still holding a non-music file stays.
    for (j, d) in folders.iter().enumerate() {
        job.step(format!("Removing folder {}", d.path), Some(targets.len() + j + 1), Some(total))?;
        let _ = fs.delete(d);
    }
    let key = fs.key().to_string();
    let mut idx = load_index(dir, &key);
    idx.insert("tracks".into(), json!({}));
    idx.insert("playlists".into(), json!({}));
    save_index(dir, &key, &idx)?;
    let (free, _) = fs.space()?;
    Ok(json!({"deleted": targets.len(), "free": free}))
}

// ------------------------------------------------------------------------------------------------ actions

fn names(inner: &Inner, lib: &SyncLib, body: &Value) -> Result<Vec<String>, ApiError> {
    let names: Vec<String> = match body.get("playlists").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        None => inner.sync.config().get("garmin_playlists").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default(),
    };
    let known: HashSet<&str> = lib.meta.iter().map(|p| p.name.as_str()).collect();
    let missing: Vec<&str> = names.iter().map(String::as_str).filter(|n| !known.contains(n)).collect();
    if !missing.is_empty() {
        return Err(ApiError::new(400, format!("No longer a playlist: {}", missing.join(", "))));
    }
    Ok(names)
}

pub fn action(inner: &Arc<Inner>, action: &str, body: &Value) -> Result<Value, ApiError> {
    let s = &inner.sync;
    let dir = s.dir().to_path_buf();
    let j = match action {
        "contents" => {
            let inn = inner.clone();
            s.start("contents", "garmin", "Reading Garmin", move |j| {
                let c = contents(&dir, j)?;
                inn.sync.contents.lock().unwrap().insert("garmin".into(), c.clone());
                Ok(c)
            })?
        }
        "plan" => {
            let lib = crate::devsync::build(inner, false)?;
            let names = names(inner, &lib, body)?;
            let cfg = s.config();
            s.start("plan", "garmin", "Previewing Garmin sync", move |j| {
                j.step("Opening the watch…", None, None)?;
                let _g = mtp::LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let fs = open_fs()?;
                Ok(plan(&dir, &lib, &names, &cfg, &fs)?.summary)
            })?
        }
        "sync" => {
            let lib = crate::devsync::build(inner, false)?;
            let names = names(inner, &lib, body)?;
            let mut upd = Map::new();
            upd.insert("garmin_playlists".into(), json!(names));
            let _ = s.save_config(&upd);
            let cfg = s.config();
            s.start("sync", "garmin", "Syncing Garmin", move |j| apply(&dir, &lib, &names, &cfg, j))?
        }
        "wipe" => {
            if body["confirm"].as_str() != Some("DELETE") {
                return Err(ApiError::new(400, "confirmation missing"));
            }
            s.start("wipe", "garmin", "Deleting all music on Garmin", move |j| wipe(&dir, j))?
        }
        _ => return Err(ApiError::new(404, "unknown action")),
    };
    Ok(json!({"job": j.json()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(path: &str, secs: i64, size: u64) -> Rec {
        Rec { artist: "Ärtist".into(), name: "Song: One".into(), secs, path: Some(path.into()), rel: Some(path.into()), card: None, size }
    }

    #[test]
    fn names_and_playlists() {
        assert_eq!(ascii_safe("Café / Nuit?"), "Cafe _ Nuit_");
        assert_eq!(ascii_safe("..."), "Playlist");
        let cfg: Map<String, Value> = json!({"garmin_playlist_line": "garmin"}).as_object().unwrap().clone();
        let r = rec("/x/a.flac", 200, 1);
        assert_eq!(render_playlist(&[(&r, "A0001.mp3".into())], &cfg), "0:/MUSIC/A0001.MP3\r\n");
        let cfg2: Map<String, Value> = json!({"garmin_playlist_line": "{file}"}).as_object().unwrap().clone();
        assert_eq!(render_playlist(&[(&r, "A0001.mp3".into())], &cfg2), "#EXTM3U\r\n#EXTINF:200,Artist - Song_ One\r\nA0001.mp3\r\n");
    }

    #[test]
    fn formats_and_sizes() {
        let mp3: Map<String, Value> = json!({"garmin_bitrate": "320k"}).as_object().unwrap().clone();
        let aacc: Map<String, Value> = json!({"garmin_bitrate": "256k", "garmin_format": "aac"}).as_object().unwrap().clone();
        let alac = rec("/x/a.m4a", 100, 100 * 1000 * 1000 / 8); // 1000 kbps
        let lossy = rec("/x/b.m4a", 100, 256 * 1000 * 100 / 8);
        assert!(as_is(&rec("/x/c.MP3", 1, 5), &mp3));
        assert!(!as_is(&lossy, &mp3));
        assert!(as_is(&lossy, &aacc));
        assert!(!as_is(&alac, &aacc));
        assert_eq!(estimate_size(&alac, &mp3), 100 * 320 * 1000 / 8 + 65536);
        assert_eq!(kbps(&aacc), 256);
    }

    #[test]
    fn index_defaults_and_volume_guard() {
        let d = tempfile::tempdir().unwrap();
        let idx = load_index(d.path(), "mtp-123/x");
        assert_eq!(idx["next"], json!(1));
        save_index(d.path(), "mtp-123/x", &idx).unwrap();
        assert!(d.path().join("garmin/mtp-123_x.json").exists());
        let music = std::fs::canonicalize(d.path()).unwrap().join("Music");
        std::fs::create_dir_all(&music).unwrap();
        assert!(Fs::guard(&music, &music.join("A0001.mp3")).is_ok());
        assert!(Fs::guard(&music, &music.join("../x.mp3")).is_err());
    }

    /// Encode a real file when one is given (SUMMIT_TEST_AUDIO): MP3 with ID3v2.3 tags, AAC m4a.
    /// With SUMMIT_LIB_DIR (a bundled Frameworks folder), both libraries load from there.
    #[test]
    fn bundled_libraries_load() {
        let Ok(dir) = std::env::var("SUMMIT_LIB_DIR") else { return };
        assert!(mtp::available().unwrap().starts_with(&dir));
        assert!(mtp::lame_available().unwrap().starts_with(&dir));
    }

    #[test]
    fn convert_sample() {
        let Ok(src) = std::env::var("SUMMIT_TEST_AUDIO") else { return };
        if mtp::lame_available().is_err() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("t.mp3");
        mtp::to_mp3(Path::new(&src), &out, 320).unwrap();
        tag(Path::new(&src), &out, &rec(&src, 1, 1)).unwrap();
        let b = std::fs::read(&out).unwrap();
        assert_eq!(&b[..3], b"ID3");
        assert_eq!(b[3], 3, "ID3v2.3");
        if let Ok(keep) = std::env::var("SUMMIT_TEST_OUT") {
            std::fs::copy(&out, keep).unwrap();
        }
    }
}
