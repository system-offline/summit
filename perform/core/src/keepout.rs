//! Where Summit may write. The music library is read only (CLAUDE.md): every export, device sync and wipe opens its
//! target through [`Target`], and every path it creates, replaces or deletes goes through [`Target::path`].
//!
//! [`Protected`] is the set of folders nothing may ever be written to: the watched music folders (switched off ones
//! too), `~/Music`, and whatever the caller adds (device sync's library folder). Paths are compared by name (symlinks
//! resolved, case and accents folded) and by file identity (device + inode), so another spelling of the same folder
//! is still the same folder.

use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use crate::{library, Db, Result};

/// `p` with symlinks resolved as far as it exists.
pub fn resolve(p: &Path) -> PathBuf {
    let mut cur = p.to_path_buf();
    let mut rest = vec![];
    loop {
        if let Ok(r) = std::fs::canonicalize(&cur) {
            cur = r;
            break;
        }
        match (cur.file_name().map(|n| n.to_os_string()), cur.parent().map(Path::to_path_buf)) {
            (Some(n), Some(d)) => {
                rest.push(n);
                cur = d;
            }
            _ => break,
        }
    }
    for n in rest.into_iter().rev() {
        cur.push(n);
    }
    cur
}

/// The spelling paths are compared in (macOS volumes ignore case and accent composition).
fn key(p: &Path) -> PathBuf {
    PathBuf::from(crate::media::path_key(&p.to_string_lossy()))
}

fn id(p: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
}

/// Is `a` the folder `b`, or a folder above it?
fn holds(a: &Path, b: &Path) -> bool {
    let (ra, rb) = (resolve(a), resolve(b));
    if key(b).starts_with(key(a)) || key(&rb).starts_with(key(&ra)) {
        return true;
    }
    match id(&ra) {
        Some(x) => rb.ancestors().any(|p| id(p) == Some(x)),
        None => false,
    }
}

/// The device `p` is (or would be) on.
fn device(p: &Path) -> Option<u64> {
    resolve(p).ancestors().find_map(|a| std::fs::metadata(a).ok()).map(|m| m.dev())
}

/// Is `p` the top folder of a mounted drive?
pub fn is_drive(p: &Path) -> bool {
    let r = resolve(p);
    let Ok(m) = std::fs::metadata(&r) else { return false };
    match r.parent() {
        None => true,
        Some(d) => std::fs::metadata(d).map(|x| x.dev() != m.dev()).unwrap_or(true),
    }
}

/// The folders nothing may be written to.
#[derive(Debug, Clone, Default)]
pub struct Protected {
    roots: Vec<PathBuf>,
}

impl Protected {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Protected {
        Protected { roots: roots.into_iter().filter(|p| p.is_absolute() && p.parent().is_some()).collect() }
    }

    /// The library's folders: every watched one, `~/Music`, and `extra`. An unreadable database is an error, so that
    /// nothing is written while Summit doesn't know where the music is.
    pub fn load(db: &Db, extra: &[PathBuf]) -> Result<Protected> {
        let mut v: Vec<PathBuf> = db.read(library::watch_folders)?.into_iter().map(|f| PathBuf::from(f.path)).collect();
        if let Some(h) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            v.push(PathBuf::from(h).join("Music"));
        }
        v.extend(extra.iter().cloned());
        Ok(Protected::new(v))
    }

    /// The music folder on the drive or folder `target`, or that `target` is in: the reason not to write there.
    pub fn library_at(&self, target: &Path) -> Option<&Path> {
        let drive = is_drive(target).then(|| device(target)).flatten();
        self.roots
            .iter()
            .find(|r| holds(target, r) || holds(r, target) || (drive.is_some() && r.exists() && device(r) == drive))
            .map(PathBuf::as_path)
    }

    /// Refuse a folder or drive that is, holds or lies inside the music library.
    pub fn check_folder(&self, target: &Path) -> std::result::Result<(), String> {
        match self.library_at(target) {
            Some(r) => Err(format!("{} holds your music library ({}). Summit never writes there: pick another drive or folder.", target.display(), r.display())),
            None => Ok(()),
        }
    }

    /// Refuse a file inside the music library.
    pub fn check_file(&self, p: &Path) -> std::result::Result<(), String> {
        match self.roots.iter().find(|r| holds(r, p)) {
            Some(r) => Err(format!("{} is inside your music library ({}). Summit never writes there.", p.display(), r.display())),
            None => Ok(()),
        }
    }
}

/// A stick, card, watch or folder Summit may write to. The only way to a path on it is [`Target::path`].
#[derive(Debug, Clone)]
pub struct Target {
    root: PathBuf,
    protected: Protected,
}

impl Target {
    pub fn open(root: &Path, protected: Protected) -> std::result::Result<Target, String> {
        if !root.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        protected.check_folder(root)?;
        Ok(Target { root: resolve(root), protected })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `p` (inside the target, or relative to it) if it may be written or deleted: it stays inside the target with
    /// links resolved, is not a link itself, and is not in the music library.
    pub fn path(&self, p: &Path) -> std::result::Result<PathBuf, String> {
        if p.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("REFUSING a path with '..': {}", p.display()));
        }
        let p = if p.is_absolute() { p.to_path_buf() } else { self.root.join(p) };
        let real = resolve(&p);
        if !real.starts_with(&self.root) || std::fs::symlink_metadata(&p).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            return Err(format!("REFUSING to touch a path outside {}: {}", self.root.display(), real.display()));
        }
        self.protected.check_file(&real)?;
        Ok(p)
    }
}

/// Free space, size and allocation block of the volume `p` is on.
#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub free: u64,
    pub capacity: u64,
    pub block: u64,
}

pub fn space(p: &Path) -> Option<Space> {
    use std::os::unix::ffi::OsStrExt;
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
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: `s` is a macOS `struct statfs`, all plain integers, filled in by the call.
    let mut s: Statfs = unsafe { std::mem::zeroed() };
    if unsafe { statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let block = u64::from(s.f_bsize).max(1);
    Some(Space { free: s.f_bavail * block, capacity: s.f_blocks * block, block })
}

/// Do these copies fit in `free`, one after the other? Each is (its size, the size of the file it replaces): a copy is
/// written beside the old file before it takes its place. `extra`: other bytes the run writes.
pub fn fits(free: u64, block: u64, copies: impl IntoIterator<Item = (u64, u64)>, extra: u64) -> bool {
    let up = |n: u64| n.div_ceil(block.max(1)) * block.max(1);
    let Some(mut left) = free.checked_sub(extra) else { return false };
    for (new, old) in copies {
        match left.checked_sub(up(new)) {
            Some(l) => left = l + up(old),
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_the_library_and_whatever_holds_it() {
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("Drive/My Music");
        std::fs::create_dir_all(lib.join("Artist")).unwrap();
        std::fs::create_dir_all(d.path().join("Stick/Contents")).unwrap();
        std::fs::create_dir_all(d.path().join("Drive/Export")).unwrap();
        let p = Protected::new([lib.clone()]);
        assert!(p.check_folder(&lib).is_err(), "the library");
        assert!(p.check_folder(&lib.join("Artist")).is_err(), "inside it");
        assert!(p.check_folder(&lib.join("New/Folder")).is_err(), "inside it, not made yet");
        assert!(p.check_folder(&d.path().join("Drive")).is_err(), "around it");
        assert!(p.check_folder(&d.path().join("Drive/MY MUSIC")).is_err(), "another spelling");
        std::os::unix::fs::symlink(&lib, d.path().join("alias")).unwrap();
        assert!(p.check_folder(&d.path().join("alias")).is_err(), "through a link");
        assert!(p.check_folder(&d.path().join("Drive/Export")).is_ok(), "a folder beside it");
        assert!(p.check_folder(&d.path().join("Stick")).is_ok());
        assert!(p.check_file(&lib.join("x.xml")).is_err());
        assert!(p.check_file(&d.path().join("Drive/x.xml")).is_ok());
        // The drive that holds it: the startup disk's top folder, by any name.
        assert!(p.check_folder(Path::new("/")).is_err());
        // An unplugged library drive is still the library.
        let gone = Protected::new([PathBuf::from("/Volumes/summit-test-unplugged/Music")]);
        assert!(gone.check_folder(Path::new("/Volumes/summit-test-unplugged")).is_err());
        assert!(gone.check_folder(&d.path().join("Stick")).is_ok());
    }

    #[test]
    fn a_link_on_the_stick_never_leads_into_the_library() {
        let d = tempfile::tempdir().unwrap();
        let (lib, stick) = (d.path().join("Music"), d.path().join("Stick"));
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&stick).unwrap();
        std::fs::write(lib.join("song.mp3"), b"song").unwrap();
        std::os::unix::fs::symlink(&lib, stick.join("Contents")).unwrap();
        std::os::unix::fs::symlink(lib.join("song.mp3"), stick.join("one.mp3")).unwrap();
        std::os::unix::fs::symlink(lib.join("new.mp3"), stick.join("dangling.mp3")).unwrap();
        let t = Target::open(&stick, Protected::new([lib.clone()])).unwrap();
        for bad in ["Contents/song.mp3", "Contents/new.mp3", "one.mp3", "dangling.mp3", "../Music/song.mp3"] {
            assert!(t.path(Path::new(bad)).is_err(), "{bad}");
        }
        assert!(t.path(Path::new("PIONEER/a/b.dat")).is_ok());
        assert!(Target::open(&lib, Protected::new([lib.clone()])).is_err());
    }

    #[test]
    fn copies_are_counted_one_by_one() {
        assert!(fits(100, 10, [(50, 0), (50, 0)], 0));
        assert!(!fits(100, 10, [(51, 0), (50, 0)], 0), "blocks round up");
        assert!(fits(60, 10, [(50, 50), (60, 0)], 0), "a replaced file gives its space back");
        assert!(!fits(40, 10, [(50, 50)], 0), "the new copy is written beside the old one");
        assert!(!fits(100, 10, [], 101));
    }
}
