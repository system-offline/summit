//! Getting what an export wrote onto the drive itself. A write only reaches the Mac's memory at first: a stick that is
//! full of errors, or pulled out, fails later, when nobody looks. So files, folders and at last the whole drive are
//! flushed, and every one of these can fail the export.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

extern "C" {
    fn fsync(fd: i32) -> i32;
    #[cfg(target_os = "macos")]
    fn fsync_volume_np(fd: i32, flags: i32) -> i32;
}

type Watch = Box<dyn FnMut(&Path) -> io::Result<()>>;
thread_local!(static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) });

/// Tests: `f` sees every flush this thread does, and its error is the drive's.
#[doc(hidden)]
pub fn watch(f: Option<Watch>) {
    WATCH.with(|w| *w.borrow_mut() = f);
}

fn seen(p: &Path) -> io::Result<()> {
    WATCH.with(|w| w.borrow_mut().as_mut().map_or(Ok(()), |f| f(p)))
}

fn check(r: i32) -> io::Result<()> {
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The drive's file system has no such call (EINVAL, ENOTTY, ENOTSUP): not a failed write.
fn unsupported(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(22 | 25 | 45))
}

fn plain(f: &File) -> io::Result<()> {
    // SAFETY: an open file descriptor.
    check(unsafe { fsync(f.as_raw_fd()) })
}

/// A finished file, to the drive (`p`: the place it is for). The drive's cache is emptied once, by [`volume`]: that is
/// slow on a stick.
pub fn written(f: &File, p: &Path) -> io::Result<()> {
    seen(p)?;
    plain(f)
}

/// The folders of `paths` up to `root`: a new file's name is in its folder.
pub fn folders<'a>(root: &Path, paths: impl IntoIterator<Item = &'a Path>) -> io::Result<()> {
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for p in paths {
        dirs.extend(p.ancestors().skip(1).take_while(|a| a.starts_with(root)).map(Path::to_path_buf));
    }
    // The deepest first; one whose last file was deleted is gone.
    for d in dirs.iter().rev().filter(|d| d.is_dir()) {
        seen(d)?;
        plain(&File::open(d)?).or_else(|e| if unsupported(&e) { Ok(()) } else { Err(e) })?;
    }
    Ok(())
}

/// Everything on the drive `root` is on, through its cache; returns when it is there.
pub fn volume(root: &Path) -> io::Result<()> {
    seen(root)?;
    let f = File::open(root)?;
    #[cfg(target_os = "macos")]
    {
        const FULL_AND_WAIT: i32 = 0x01 | 0x02;
        // SAFETY: an open file descriptor.
        match check(unsafe { fsync_volume_np(f.as_raw_fd(), FULL_AND_WAIT) }) {
            Err(e) if unsupported(&e) => {}
            r => return r,
        }
    }
    f.sync_all().or_else(|e| if unsupported(&e) { plain(&f) } else { Err(e) })
}
