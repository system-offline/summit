//! Which files on a stick are Summit's. Summit replaces and deletes only what it wrote itself, and it has to prove that:
//! each file it puts on the stick is noted with a mark of its content (in a journal just before the file takes its
//! place, then in the manifest), and the file on the stick must still have that mark. Anything else (the user's music,
//! what rekordbox or a player wrote, a link) is left exactly as it is, and a new song gets another name beside it.
//!
//! Files are written to `PIONEER/SUMMIT/tmp` first, under names of this run, and move to their place from there; a
//! place that should be empty is taken with a rename that fails when something is there.
//!
//! Sticks written before there were marks (manifest version 1): a song counts as Summit's when it has the size in the
//! manifest and is not newer than the manifest (written last); its analysis files (no size noted) when they are not
//! newer either and not older than the song, and those are only replaced, never deleted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};
use summit_core::keepout::Target;
use unicode_normalization::UnicodeNormalization;

use crate::flush;
use crate::usb::{on_stick, Manifest, MANIFEST};

pub const JOURNAL: &str = "PIONEER/SUMMIT/journal.txt";
const TMP: &str = "PIONEER/SUMMIT/tmp";
pub const ANLZ_FILES: [&str; 3] = ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"];
pub const DATABASES: [&str; 3] = ["export.pdb", "exportExt.pdb", "exportLibrary.db"];

/// Paths compare as FAT and the players do: without case, composed.
pub fn key(usb: &str) -> String {
    usb.nfc().collect::<String>().to_lowercase()
}

/// Size and SHA-1 of a file: of all of it up to 8 MB, else of 16 pieces across it.
pub fn mark(p: &Path) -> io::Result<String> {
    const WHOLE: u64 = 8 << 20;
    const PIECE: u64 = 32 << 10;
    let mut f = fs::File::open(p)?;
    let size = f.metadata()?.len();
    let mut h = Sha1::new();
    if size <= WHOLE {
        io::copy(&mut f, &mut h)?;
    } else {
        for i in 0..16 {
            f.seek(SeekFrom::Start((size - PIECE) / 15 * i))?;
            io::copy(&mut Read::by_ref(&mut f).take(PIECE), &mut h)?;
        }
        f.seek(SeekFrom::End(-(PIECE as i64)))?;
        io::copy(&mut f, &mut h)?;
    }
    Ok(format!("{size}:{:x}", h.finalize()))
}

/// Is there anything at all (a link that leads nowhere too)?
pub fn there(p: &Path) -> bool {
    !matches!(fs::symlink_metadata(p), Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory))
}

/// Move `tmp` to `dst`, where nothing may be.
pub fn rename_new(tmp: &Path, dst: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const RENAME_EXCL: u32 = 4;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (a, b) = (c(tmp)?, c(dst)?);
    // SAFETY: two C strings that live through the call.
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), RENAME_EXCL) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(22 | 45 | 78) => over_a_placeholder(tmp, dst), // EINVAL, ENOTSUP, ENOSYS: FAT and exFAT can't do it
        _ => Err(e),
    }
}

/// The same where the file system has no such rename: creating the name fails if it exists, and what the rename then
/// replaces is the empty file just made.
fn over_a_placeholder(tmp: &Path, dst: &Path) -> io::Result<()> {
    fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
    fs::rename(tmp, dst).inspect_err(|_| drop(fs::remove_file(dst)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disk {
    /// Nothing is there.
    Free,
    /// Summit wrote it, and it is as Summit left it.
    Mine,
    /// Summit's as far as a manifest without marks can tell: may be replaced by its new version, not deleted.
    Likely,
    /// Not Summit's (any more).
    Foreign,
}

/// What a manifest without marks says.
#[derive(Default)]
struct Unmarked {
    /// Seconds: nothing of Summit's is newer.
    before: i64,
    /// Song → its size.
    audio: HashMap<String, u64>,
    /// Analysis file → its song's path.
    anlz: HashMap<String, String>,
}

pub struct Own<'a> {
    to: &'a Target,
    /// Path ([`key`]) → marks Summit gave it (more than one while a file is being replaced).
    files: BTreeMap<String, Vec<String>>,
    unmarked: Option<Unmarked>,
    /// The library on the stick isn't Summit's (any more): nothing that is there now is touched in this run.
    pub hands_off: bool,
    run: String,
    n: u32,
}

impl<'a> Own<'a> {
    pub fn new(to: &'a Target, old: &Manifest, hands_off: bool) -> Result<Own<'a>, String> {
        let mut files = old.files.clone();
        // Files of a run that was stopped before it could write its manifest.
        if let Ok(j) = fs::read_to_string(to.root().join(JOURNAL)) {
            for (m, p) in j.lines().filter_map(|l| l.split_once('\t')) {
                files.entry(p.to_string()).or_default().push(m.to_string());
            }
        }
        let unmarked = old.unmarked_before.map(|before| Unmarked {
            before,
            audio: old.tracks.values().map(|m| (key(&m.usb_path), m.size)).collect(),
            anlz: old.tracks.values().flat_map(|m| ANLZ_FILES.map(|f| (key(&format!("{}/{f}", m.anlz_dir)), m.usb_path.clone()))).collect(),
        });
        let mut id = [0u8; 8];
        getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
        Ok(Own { to, files, unmarked, hands_off, run: format!("{:016x}", u64::from_ne_bytes(id)), n: 0 })
    }

    /// Does the file at `usb` have a mark Summit gave it?
    pub fn proved(&self, usb: &str) -> bool {
        let p = on_stick(self.to.root(), usb);
        fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) && self.files.get(&key(usb)).is_some_and(|v| mark(&p).is_ok_and(|m| v.contains(&m)))
    }

    pub fn state(&self, usb: &str) -> Disk {
        let p = on_stick(self.to.root(), usb);
        if !there(&p) {
            return Disk::Free;
        }
        let Ok(md) = fs::symlink_metadata(&p) else { return Disk::Foreign };
        if self.hands_off || !md.is_file() {
            return Disk::Foreign;
        }
        if self.proved(usb) {
            return Disk::Mine;
        }
        let Some(u) = self.unmarked.as_ref().filter(|u| md.mtime() <= u.before) else { return Disk::Foreign };
        if u.audio.get(&key(usb)) == Some(&md.len()) {
            return Disk::Mine;
        }
        let song = u.anlz.get(&key(usb)).and_then(|a| fs::symlink_metadata(on_stick(self.to.root(), a)).ok());
        // (FAT keeps times to 2 seconds)
        if song.is_some_and(|s| md.mtime() + 2 >= s.mtime()) { Disk::Likely } else { Disk::Foreign }
    }

    /// May Summit write its file here?
    pub fn may_write(&self, usb: &str) -> bool {
        self.state(usb) != Disk::Foreign
    }

    /// A temporary name only this run uses.
    fn tmp(&mut self) -> Result<PathBuf, String> {
        self.n += 1;
        let p = self.to.path(&Path::new(TMP).join(format!("{}-{}.part", self.run, self.n)))?;
        fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// Write a file to its temporary name, flushed. `write` fills it.
    pub fn draft(&mut self, usb: &str, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> Result<PathBuf, String> {
        let tmp = self.tmp()?;
        let run = || -> io::Result<()> {
            let mut w = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            write(&mut w)?;
            flush::written(&w, &on_stick(self.to.root(), usb))
        };
        if let Err(e) = run() {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        Ok(tmp)
    }

    /// Note these drafts as Summit's (on the stick, before any of them is in its place), then move them there. Fails
    /// when something that isn't Summit's is in the way.
    pub fn place(&mut self, drafts: &[(PathBuf, String)]) -> Result<Vec<PathBuf>, String> {
        let r = self.place_all(drafts);
        if r.is_err() {
            for (tmp, _) in drafts {
                let _ = fs::remove_file(tmp);
            }
        }
        r
    }

    fn place_all(&mut self, drafts: &[(PathBuf, String)]) -> Result<Vec<PathBuf>, String> {
        let mut lines = String::new();
        for (tmp, usb) in drafts {
            let m = mark(tmp).map_err(|e| e.to_string())?;
            lines += &format!("{m}\t{}\n", key(usb));
            self.files.entry(key(usb)).or_default().push(m);
        }
        let j = self.to.path(Path::new(JOURNAL))?;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&j)
            .and_then(|mut f| {
                f.write_all(lines.as_bytes())?;
                flush::written(&f, &j)
            })
            .map_err(|e| format!("journal: {e}"))?;
        let mut placed = vec![];
        for (tmp, usb) in drafts {
            let dst = self.to.path(&on_stick(self.to.root(), usb))?;
            fs::create_dir_all(dst.parent().unwrap()).map_err(|e| e.to_string())?;
            match self.state(usb) {
                Disk::Free => rename_new(tmp, &dst),
                Disk::Mine | Disk::Likely => fs::rename(tmp, &dst),
                Disk::Foreign => Err(io::Error::other("a file that isn't Summit's is in its place")),
            }
            .map_err(|e| format!("{usb}: {e}"))?;
            placed.push(dst);
        }
        Ok(placed)
    }

    /// Delete a file if it is Summit's. Ok(false): it isn't, and stays.
    pub fn delete(&mut self, usb: &str) -> Result<bool, String> {
        match self.state(usb) {
            Disk::Free => {}
            Disk::Mine => {
                let p = self.to.path(&on_stick(self.to.root(), usb))?;
                fs::remove_file(&p).map_err(|e| e.to_string())?;
            }
            Disk::Likely | Disk::Foreign => return Ok(false),
        }
        self.files.remove(&key(usb));
        Ok(true)
    }

    /// Write the manifest `m` with the marks as they are now; the journal is in it then.
    pub fn write_manifest(&mut self, m: &mut Manifest) -> Result<(), String> {
        let e = |e: io::Error| format!("manifest: {e}");
        m.version = 2;
        m.files = self.files.clone();
        m.run = self.run.clone();
        let bytes = serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?;
        let p = self.to.path(Path::new(MANIFEST))?;
        let tmp = self.draft(MANIFEST, |w| w.write_all(&bytes)).map_err(|e| format!("manifest: {e}"))?;
        fs::rename(&tmp, &p).map_err(e)?;
        flush::folders(self.to.root(), [p.as_path()]).map_err(e)?;
        let _ = fs::remove_file(self.to.path(Path::new(JOURNAL))?);
        Ok(())
    }

    /// Every file is in its place: the marks of what was replaced go.
    pub fn settle(&mut self) {
        for v in self.files.values_mut() {
            v.drain(..v.len().saturating_sub(1));
        }
    }

    /// Temporary files of the run `run` that was stopped (names only it used), or of this one.
    pub fn sweep(&self, run: Option<&str>) {
        let run = run.unwrap_or(&self.run);
        let Ok(d) = self.to.path(Path::new(TMP)) else { return };
        if run.len() == 16 {
            for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().strip_prefix(run).is_some_and(|r| r.starts_with('-') && r.ends_with(".part")) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        let _ = fs::remove_dir(&d);
    }
}

/// Names in the stick's folders, for a look without case (a case-sensitive drive has `One.wav` beside `ONE.WAV`; the
/// players don't).
#[derive(Default)]
pub struct Names(HashMap<PathBuf, HashSet<String>>);

impl Names {
    pub fn taken(&mut self, root: &Path, usb: &str) -> bool {
        let p = on_stick(root, usb);
        let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { return true };
        there(&p)
            || self
                .0
                .entry(dir.to_path_buf())
                .or_insert_with(|| fs::read_dir(dir).into_iter().flatten().flatten().map(|e| key(&e.file_name().to_string_lossy())).collect())
                .contains(&key(&name.to_string_lossy()))
    }
}

/// The databases on the stick that aren't as Summit left them (rekordbox or a player wrote them).
pub fn foreign_databases(root: &Path, m: Option<&Manifest>) -> Vec<PathBuf> {
    let rb = root.join("PIONEER/rekordbox");
    let wal = rb.join("exportLibrary.db-wal");
    let mut out: Vec<PathBuf> = DATABASES
        .iter()
        .map(|f| (f, rb.join(f)))
        .filter(|(_, p)| there(p))
        .filter(|(f, p)| match m {
            None => true,
            // No marks yet: Summit writes its manifest after the databases.
            Some(m) if m.databases.is_empty() && m.unmarked_before.is_some() => {
                fs::symlink_metadata(p).map_or(true, |x| x.mtime() > m.unmarked_before.unwrap())
            }
            Some(m) => !m.databases.get(**f).is_some_and(|v| mark(p).is_ok_and(|k| v.contains(&k))),
        })
        .map(|(_, p)| p)
        .collect();
    // Changes that aren't in the database file yet.
    if fs::metadata(&wal).is_ok_and(|x| x.len() > 0) {
        out.push(wal);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_never_replaces_one() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        for f in [rename_new, over_a_placeholder] {
            fs::write(&a, b"new").unwrap();
            fs::write(&b, b"theirs").unwrap();
            assert!(f(&a, &b).is_err());
            assert_eq!(fs::read(&b).unwrap(), b"theirs");
            fs::remove_file(&b).unwrap();
            std::os::unix::fs::symlink(d.path().join("nowhere"), &b).unwrap();
            assert!(f(&a, &b).is_err(), "a link that leads nowhere is something too");
            fs::remove_file(&b).unwrap();
            f(&a, &b).unwrap();
            assert_eq!(fs::read(&b).unwrap(), b"new");
            assert!(!a.exists());
            fs::remove_file(&b).unwrap();
        }
    }

    #[test]
    fn a_mark_sees_a_change_in_a_big_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x");
        let mut b = vec![7u8; 20 << 20];
        fs::write(&p, &b).unwrap();
        let m = mark(&p).unwrap();
        *b.last_mut().unwrap() = 8;
        fs::write(&p, &b).unwrap();
        assert_ne!(mark(&p).unwrap(), m);
    }
}
