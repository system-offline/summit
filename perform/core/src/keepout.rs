//! Where Summit may write. The music library is read only (CLAUDE.md): every export, device sync and wipe opens its
//! target through [`Target`], and every path it creates, replaces or deletes goes through [`Target::path`].
//!
//! [`Protected`] is the set of folders nothing may ever be written to: the watched music folders (switched off ones
//! too), `~/Music`, and whatever the caller adds (device sync's library folder). Paths are compared by name (symlinks
//! resolved, case and accents folded) and by file identity (device + inode), so another spelling of the same folder
//! is still the same folder.
//!
//! Every folder that ever held the library is remembered with the drive it is on ([`remember`]), so that the drive is
//! still refused after the folder was taken out of Summit, or when the drive comes back under another name.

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

/// The name a drive keeps wherever it is mounted: its volume UUID.
pub fn volume_id(p: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct AttrList {
        count: u16,
        reserved: u16,
        common: u32,
        vol: u32,
        dir: u32,
        file: u32,
        fork: u32,
    }
    extern "C" {
        fn getattrlist(path: *const std::ffi::c_char, list: *mut AttrList, buf: *mut u8, size: usize, options: u32) -> i32;
    }
    const VOL_INFO: u32 = 0x8000_0000;
    const VOL_UUID: u32 = 0x0004_0000;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut l = AttrList { count: 5, reserved: 0, common: 0, vol: VOL_INFO | VOL_UUID, dir: 0, file: 0, fork: 0 };
    let mut b = [0u8; 20]; // the reply's length, then the UUID
    // SAFETY: `l` and `b` are a macOS `struct attrlist` and a buffer of the size given; the call only fills `b`.
    if unsafe { getattrlist(c.as_ptr(), &mut l, b.as_mut_ptr(), b.len(), 0) } != 0 || u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) < 20 {
        return None;
    }
    let id = &b[4..];
    id.iter().any(|x| *x != 0).then(|| id.iter().map(|x| format!("{x:02x}")).collect())
}

/// The top folder of the drive `p` is on.
fn mount_of(p: &Path) -> Option<PathBuf> {
    resolve(p).ancestors().find(|a| is_drive(a)).map(Path::to_path_buf)
}

/// A folder that holds, or once held, the library, and its drive.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Seen {
    path: String,
    /// `volume_id` of its drive, when that can be told.
    drive: Option<String>,
    /// Where on the drive it is, and the drive's size: for drives without an id.
    rel: String,
    capacity: u64,
}

const SEEN: &str = "library_folders_seen";

fn look(p: &Path) -> Option<Seen> {
    if !p.is_dir() {
        return None;
    }
    let top = mount_of(p)?;
    let rel = resolve(p).strip_prefix(&top).ok()?.to_string_lossy().into_owned();
    Some(Seen { path: p.to_string_lossy().into_owned(), drive: volume_id(&top), rel, capacity: space(&top).map_or(0, |s| s.capacity) })
}

fn seen(db: &Db) -> Result<Vec<Seen>> {
    let v = db.read(|c| crate::compat::setting(c, SEEN))?;
    // Unreadable is an error too: nothing is written while Summit doesn't know where the music is.
    if v.is_null() { Ok(vec![]) } else { serde_json::from_value(v).map_err(|e| crate::Error::Msg(format!("the list of music folders can't be read: {e}"))) }
}

/// Remember `folders` as the library's, for good.
pub fn remember(db: &Db, folders: &[PathBuf]) -> Result<()> {
    let mut all = seen(db)?;
    let mut new = false;
    for f in folders.iter().filter(|p| p.is_absolute() && p.parent().is_some()) {
        let now = look(f).unwrap_or_else(|| Seen { path: f.to_string_lossy().into_owned(), ..Default::default() });
        // (An unplugged drive says nothing new about a folder that is known. The same path on another drive is one more.)
        let known = all.iter().any(|s| key(Path::new(&s.path)) == key(f) && (now.capacity == 0 || (s.drive == now.drive && s.capacity == now.capacity)));
        if !known {
            all.push(now);
            new = true;
        }
    }
    if new {
        let v = serde_json::to_value(&all).map_err(|e| crate::Error::Msg(e.to_string()))?;
        db.write(|c| crate::compat::set_setting(c, SEEN, &v))?;
    }
    Ok(())
}

/// The folders nothing may be written to.
#[derive(Debug, Clone, Default)]
pub struct Protected {
    roots: Vec<PathBuf>,
    drives: Vec<Seen>,
}

impl Protected {
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Protected {
        Protected { roots: roots.into_iter().filter(|p| p.is_absolute() && p.parent().is_some()).collect(), drives: vec![] }
    }

    /// The library's folders: every watched one, `~/Music`, and `extra`. An unreadable database is an error, so that
    /// nothing is written while Summit doesn't know where the music is.
    pub fn load(db: &Db, extra: &[PathBuf]) -> Result<Protected> {
        let mut v: Vec<PathBuf> = db.read(library::watch_folders)?.into_iter().map(|f| PathBuf::from(f.path)).collect();
        // Songs Summit knows outside those: a folder taken out of Summit still holds the user's music.
        let known = Protected::new(v.iter().cloned());
        let loose: Vec<String> = db.read(|c| {
            let mut st = c.prepare_cached("SELECT path FROM files WHERE folder_id IS NULL")?;
            let r = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(r)
        })?;
        let dirs: std::collections::BTreeSet<PathBuf> = loose.iter().filter_map(|p| Path::new(p).parent().map(Path::to_path_buf)).collect();
        v.extend(dirs.into_iter().filter(|d| !known.roots.iter().any(|r| key(d).starts_with(key(r)))));
        if let Some(h) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            v.push(PathBuf::from(h).join("Music"));
        }
        v.extend(extra.iter().cloned());
        remember(db, &v)?;
        let drives = seen(db)?;
        v.extend(drives.iter().map(|s| PathBuf::from(&s.path)));
        let mut p = Protected::new(v);
        p.drives = drives;
        Ok(p)
    }

    /// The music folder on the drive or folder `target`, or that `target` is in: the reason not to write there.
    pub fn library_at(&self, target: &Path) -> Option<&Path> {
        let drive = is_drive(target).then(|| device(target)).flatten();
        if drive.is_some() {
            // The library's drive under another name.
            let (id, size) = (volume_id(target), space(target).map_or(0, |s| s.capacity));
            let hit = self.drives.iter().find(|s| match (&s.drive, &id) {
                (Some(a), Some(b)) => a == b,
                _ => s.capacity > 0 && s.capacity == size && resolve(target).join(&s.rel).is_dir(),
            });
            if let Some(s) = hit {
                return Some(Path::new(&s.path));
            }
        }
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
    /// The root as it was when it was checked: another drive that comes up in its place is not it.
    id: Option<(u64, u64)>,
    protected: Protected,
}

impl Target {
    pub fn open(root: &Path, protected: Protected) -> std::result::Result<Target, String> {
        if !root.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        protected.check_folder(root)?;
        let root = resolve(root);
        Ok(Target { id: id(&root), root, protected })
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
        if self.id.is_none() || id(&self.root) != self.id {
            return Err(format!("{} was taken out or changed: nothing more is written there", self.root.display()));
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

    /// The library's drive is refused under any name, and folders that were the library once stay refused.
    #[test]
    fn library_folders_and_their_drives_are_remembered() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(d.path().join("core.db")).unwrap();
        let old = d.path().join("Old Library");
        std::fs::create_dir_all(&old).unwrap();
        remember(&db, &[old.clone()]).unwrap();
        remember(&db, &[old.clone()]).unwrap();
        assert_eq!(seen(&db).unwrap().len(), 1);
        assert!(Protected::load(&db, &[]).unwrap().check_folder(&old).is_err());
        // The startup disk by its id alone, as a drive that is mounted elsewhere would be found.
        let top = mount_of(&old).unwrap();
        assert!(volume_id(&top).is_some());
        let mut p = Protected::default();
        p.drives = vec![Seen { path: "/Volumes/gone/Music".into(), drive: volume_id(&top), ..Default::default() }];
        assert!(p.check_folder(&top).is_err());
        assert!(p.check_folder(&old).is_ok(), "a folder on it, elsewhere, is fine");
        // Without an id: the same size, with the same folder.
        let size = space(&top).unwrap().capacity;
        p.drives = vec![Seen { path: "/Volumes/gone/x".into(), drive: None, rel: resolve(&old).strip_prefix(&top).unwrap().to_string_lossy().into_owned(), capacity: size }];
        assert!(p.check_folder(&top).is_err());
        p.drives[0].capacity = size + 1;
        assert!(p.check_folder(&top).is_ok());
        // A damaged list stops everything.
        db.write(|c| crate::compat::set_setting(c, SEEN, &serde_json::json!("damaged"))).unwrap();
        assert!(Protected::load(&db, &[]).is_err());
    }

    #[test]
    fn another_drive_in_the_same_place_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let stick = d.path().join("Stick");
        std::fs::create_dir_all(&stick).unwrap();
        let t = Target::open(&stick, Protected::default()).unwrap();
        assert!(t.path(Path::new("a.mp3")).is_ok());
        std::fs::rename(&stick, d.path().join("Pulled")).unwrap();
        assert!(t.path(Path::new("a.mp3")).is_err());
        std::fs::create_dir_all(&stick).unwrap();
        assert!(t.path(Path::new("a.mp3")).is_err());
    }

    /// A folder taken out of Summit is still the user's music.
    #[test]
    fn a_folder_taken_out_of_summit_stays_protected() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(d.path().join("core.db")).unwrap();
        let dir = d.path().join("Old Drive/Songs");
        std::fs::create_dir_all(dir.join("A")).unwrap();
        db.write(|c| {
            let id = library::add_watch_folder(c, dir.to_str().unwrap())?;
            c.execute(
                "INSERT INTO files (folder_id, path, path_key, size, mtime_ns, first_seen_at, last_seen_at) VALUES (1, ?1, ?1, 1, 1, 1, 1)",
                [dir.join("A/one.mp3").to_str().unwrap()],
            )?;
            let _ = id;
            library::remove_watch_folder(c, 1)
        })
        .unwrap();
        let p = Protected::load(&db, &[]).unwrap();
        assert!(p.check_folder(&d.path().join("Old Drive")).is_err());
        assert!(p.check_file(&dir.join("A/one.mp3")).is_err());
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
