//! libmtp (Garmin watches over MTP) and LAME (MP3 for the watch), loaded at run time from inside Summit.app
//! (`Contents/Frameworks`, put there by mac/scripts/bundle.sh), so nothing needs Homebrew on the user's Mac.
//! A development build falls back to Homebrew's copies. Port of src/summit/sync/mtp.py: struct layouts as checked
//! there against libmtp 1.1.23 (offsetof). libmtp isn't thread-safe: every call holds `LOCK`.

#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_long, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn free(p: *mut c_void);
    fn strdup(s: *const c_char) -> *mut c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_LOCAL: c_int = 4;

/// Where a bundled library is looked for: `$SUMMIT_LIB_DIR`, the app's Frameworks folder, then Homebrew (dev).
fn candidates(file: &str, brew: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(d) = std::env::var("SUMMIT_LIB_DIR") {
        out.push(Path::new(&d).join(file));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("../Frameworks").join(file));
        }
    }
    for root in ["/opt/homebrew/opt", "/usr/local/opt"] {
        out.push(Path::new(root).join(brew).join("lib").join(file));
    }
    out
}

pub struct Lib {
    h: *mut c_void,
    pub path: PathBuf,
}
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

impl Lib {
    fn open(file: &str, brew: &str) -> Result<Lib, String> {
        let mut last = String::new();
        for p in candidates(file, brew) {
            if !p.exists() {
                continue;
            }
            let c = CString::new(p.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
            if !h.is_null() {
                return Ok(Lib { h, path: p });
            }
            last = unsafe { CStr::from_ptr(dlerror()) }.to_string_lossy().into_owned();
        }
        Err(if last.is_empty() { format!("{file} isn't in the app") } else { last })
    }

    fn sym<T: Copy>(&self, name: &str) -> Result<T, String> {
        let c = CString::new(name).unwrap();
        let p = unsafe { dlsym(self.h, c.as_ptr()) };
        if p.is_null() {
            return Err(format!("{name} missing from {}", self.path.display()));
        }
        Ok(unsafe { std::mem::transmute_copy(&p) })
    }
}

// ------------------------------------------------------------------------------------------------ libmtp

pub const ROOT: u32 = 0xFFFF_FFFF;
const FT_FOLDER: c_int = 0;
const GARMIN_VENDOR: u16 = 0x091E;
/// offsetof(LIBMTP_mtpdevice_t, storage)
const STORAGE_OFFSET: usize = 24;

#[repr(C)]
struct File {
    item_id: u32,
    parent_id: u32,
    storage_id: u32,
    filename: *mut c_char,
    filesize: u64,
    modificationdate: c_long,
    filetype: c_int,
    next: *mut File,
}

#[repr(C)]
struct Storage {
    id: u32,
    StorageType: u16,
    FilesystemType: u16,
    AccessCapability: u16,
    MaxCapacity: u64,
    FreeSpaceInBytes: u64,
    FreeSpaceInObjects: u64,
    StorageDescription: *const c_char,
    VolumeIdentifier: *const c_char,
    next: *mut Storage,
    prev: *mut Storage,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeviceEntry {
    vendor: *const c_char,
    vendor_id: u16,
    product: *const c_char,
    product_id: u16,
    device_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawDevice {
    device_entry: DeviceEntry,
    bus_location: u32,
    devnum: u8,
}

#[repr(C)]
struct ErrorEntry {
    errornumber: c_int,
    error_text: *const c_char,
    next: *mut ErrorEntry,
}

type Dev = *mut c_void;

struct Mtp {
    _lib: Lib,
    detect: unsafe extern "C" fn(*mut *mut RawDevice, *mut c_int) -> c_int,
    open_raw: unsafe extern "C" fn(*mut RawDevice) -> Dev,
    release: unsafe extern "C" fn(Dev),
    get_storage: unsafe extern "C" fn(Dev, c_int) -> c_int,
    modelname: unsafe extern "C" fn(Dev) -> *mut c_char,
    friendlyname: unsafe extern "C" fn(Dev) -> *mut c_char,
    serial: unsafe extern "C" fn(Dev) -> *mut c_char,
    children: unsafe extern "C" fn(Dev, u32, u32, *mut *mut u32) -> c_int,
    filemetadata: unsafe extern "C" fn(Dev, u32) -> *mut File,
    new_file: unsafe extern "C" fn() -> *mut File,
    destroy_file: unsafe extern "C" fn(*mut File),
    send_file: unsafe extern "C" fn(Dev, *const c_char, *mut File, *const c_void, *const c_void) -> c_int,
    get_file: unsafe extern "C" fn(Dev, u32, *const c_char, *const c_void, *const c_void) -> c_int,
    delete: unsafe extern "C" fn(Dev, u32) -> c_int,
    create_folder: unsafe extern "C" fn(Dev, *mut c_char, u32, u32) -> u32,
    errorstack: unsafe extern "C" fn(Dev) -> *mut ErrorEntry,
    clear_errors: unsafe extern "C" fn(Dev),
}

static MTP: OnceLock<Result<Mtp, String>> = OnceLock::new();
/// Every libmtp call (it isn't thread-safe) and every session: one at a time.
pub static LOCK: Mutex<()> = Mutex::new(());

fn mtp() -> Result<&'static Mtp, String> {
    MTP.get_or_init(|| {
        let l = Lib::open("libmtp.9.dylib", "libmtp")?;
        let m = Mtp {
            detect: l.sym("LIBMTP_Detect_Raw_Devices")?,
            open_raw: l.sym("LIBMTP_Open_Raw_Device_Uncached")?,
            release: l.sym("LIBMTP_Release_Device")?,
            get_storage: l.sym("LIBMTP_Get_Storage")?,
            modelname: l.sym("LIBMTP_Get_Modelname")?,
            friendlyname: l.sym("LIBMTP_Get_Friendlyname")?,
            serial: l.sym("LIBMTP_Get_Serialnumber")?,
            children: l.sym("LIBMTP_Get_Children")?,
            filemetadata: l.sym("LIBMTP_Get_Filemetadata")?,
            new_file: l.sym("LIBMTP_new_file_t")?,
            destroy_file: l.sym("LIBMTP_destroy_file_t")?,
            send_file: l.sym("LIBMTP_Send_File_From_File")?,
            get_file: l.sym("LIBMTP_Get_File_To_File")?,
            delete: l.sym("LIBMTP_Delete_Object")?,
            create_folder: l.sym("LIBMTP_Create_Folder")?,
            errorstack: l.sym("LIBMTP_Get_Errorstack")?,
            clear_errors: l.sym("LIBMTP_Clear_Errorstack")?,
            _lib: l,
        };
        let init: unsafe extern "C" fn() = m._lib.sym("LIBMTP_Init")?;
        unsafe { init() };
        Ok(m)
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// libmtp loads (bundled, or Homebrew in a dev build); the error says why not.
pub fn available() -> Result<PathBuf, String> {
    mtp().map(|m| m._lib.path.clone())
}

fn owned(p: *mut c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { free(p as *mut c_void) };
    s
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u32,
    pub name: String,
    pub size: u64,
    pub folder: bool,
}

pub struct StorageInfo {
    pub id: u32,
    pub capacity: u64,
    pub free: u64,
}

/// An open MTP session; released on drop.
pub struct Device {
    m: &'static Mtp,
    dev: Dev,
}
unsafe impl Send for Device {}

fn detect_error(rc: c_int) -> String {
    match rc {
        1 => "general error",
        2 => "PTP layer error",
        3 => "USB error — another app may have the watch open",
        4 => "out of memory",
        5 => "no MTP device found",
        7 => "could not connect — another app may have the watch open",
        _ => return format!("error {rc}"),
    }
    .into()
}

impl Device {
    /// Open the Garmin (or the first MTP device), retrying briefly: a watch can refuse a session for a moment after
    /// it's plugged in or a previous session closed.
    pub fn open(attempts: usize) -> Result<Device, String> {
        let m = mtp()?;
        let mut reason = String::from("unknown error");
        for a in 0..attempts.max(1) {
            if a > 0 {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            match Self::open_once(m) {
                Ok(dev) => {
                    unsafe { (m.get_storage)(dev, 0) };
                    return Ok(Device { m, dev });
                }
                Err(e) => reason = e,
            }
        }
        Err(format!(
            "Could not open the Garmin over MTP ({reason}). If Garmin Express, Android File Transfer or OpenMTP is running, quit it; otherwise unplug and replug the watch."
        ))
    }

    fn open_once(m: &Mtp) -> Result<Dev, String> {
        let mut raw: *mut RawDevice = std::ptr::null_mut();
        let mut n: c_int = 0;
        let rc = unsafe { (m.detect)(&mut raw, &mut n) };
        let r = (|| {
            if rc != 0 || n < 1 {
                return Err(if rc != 0 { detect_error(rc) } else { "no MTP device found".into() });
            }
            let list = unsafe { std::slice::from_raw_parts_mut(raw, n as usize) };
            let pick = list.iter().position(|d| d.device_entry.vendor_id == GARMIN_VENDOR).unwrap_or(0);
            let dev = unsafe { (m.open_raw)(&mut list[pick]) };
            if dev.is_null() {
                Err("the watch refused the connection".into())
            } else {
                Ok(dev)
            }
        })();
        if !raw.is_null() {
            unsafe { free(raw as *mut c_void) };
        }
        r
    }

    fn errors(&self) -> String {
        let mut out = vec![];
        unsafe {
            let mut e = (self.m.errorstack)(self.dev);
            while !e.is_null() {
                if !(*e).error_text.is_null() {
                    out.push(CStr::from_ptr((*e).error_text).to_string_lossy().into_owned());
                }
                e = (*e).next;
            }
            (self.m.clear_errors)(self.dev);
        }
        out.retain(|s| !s.is_empty());
        if out.is_empty() {
            "unknown MTP error".into()
        } else {
            out.join("; ")
        }
    }

    /// (model, friendly name, serial)
    pub fn info(&self) -> (String, String, String) {
        unsafe { (owned((self.m.modelname)(self.dev)), owned((self.m.friendlyname)(self.dev)), owned((self.m.serial)(self.dev))) }
    }

    pub fn storages(&self) -> Vec<StorageInfo> {
        let mut out = vec![];
        unsafe {
            let mut s = *((self.dev as *const u8).add(STORAGE_OFFSET) as *const *mut Storage);
            while !s.is_null() {
                out.push(StorageInfo { id: (*s).id, capacity: (*s).MaxCapacity, free: (*s).FreeSpaceInBytes });
                s = (*s).next;
            }
        }
        out
    }

    pub fn primary_storage(&self) -> Result<StorageInfo, String> {
        unsafe { (self.m.get_storage)(self.dev, 0) };
        self.storages().into_iter().next().ok_or_else(|| "The Garmin reported no storage. Unlock the watch and try again.".to_string())
    }

    /// Direct children of `parent` (raw GetObjectHandles + per-object info: the bulk call hides most objects on
    /// Garmin watches).
    pub fn list(&self, storage: u32, parent: u32) -> Result<Vec<Item>, String> {
        let mut handles: *mut u32 = std::ptr::null_mut();
        let n = unsafe { (self.m.children)(self.dev, storage, parent, &mut handles) };
        if n < 0 {
            return Err(format!("listing failed: {}", self.errors()));
        }
        let mut out = vec![];
        unsafe {
            for i in 0..n as usize {
                let f = (self.m.filemetadata)(self.dev, *handles.add(i));
                if f.is_null() {
                    continue;
                }
                let name = if (*f).filename.is_null() { String::new() } else { CStr::from_ptr((*f).filename).to_string_lossy().into_owned() };
                out.push(Item { id: (*f).item_id, name, size: (*f).filesize, folder: (*f).filetype == FT_FOLDER });
                (self.m.destroy_file)(f);
            }
            if !handles.is_null() {
                free(handles as *mut c_void);
            }
        }
        Ok(out)
    }

    pub fn find_folder(&self, storage: u32, name: &str) -> Result<Option<u32>, String> {
        Ok(self.list(storage, ROOT)?.into_iter().find(|i| i.folder && i.name.eq_ignore_ascii_case(name)).map(|i| i.id))
    }

    pub fn ensure_folder(&self, storage: u32, name: &str) -> Result<u32, String> {
        if let Some(id) = self.find_folder(storage, name)? {
            return Ok(id);
        }
        let c = CString::new(name).map_err(|e| e.to_string())?;
        let id = unsafe { (self.m.create_folder)(self.dev, strdup(c.as_ptr()), 0, storage) };
        if id == 0 {
            return Err(format!("Could not create {name}/ on the watch: {}", self.errors()));
        }
        Ok(id)
    }

    pub fn send(&self, local: &Path, remote: &str, storage: u32, parent: u32) -> Result<(), String> {
        let size = std::fs::metadata(local).map_err(|e| e.to_string())?.len();
        let lp = CString::new(local.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let rn = CString::new(remote).map_err(|e| e.to_string())?;
        let ext = Path::new(remote).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let ft = match ext.as_str() {
            "mp3" => 2,
            "wav" => 1,
            "aac" => 30,
            "m4a" => 34,
            _ => 44,
        };
        unsafe {
            let f = (self.m.new_file)();
            if f.is_null() {
                return Err("out of memory".into());
            }
            (*f).filename = strdup(rn.as_ptr());
            (*f).filesize = size;
            (*f).filetype = ft;
            (*f).parent_id = parent;
            (*f).storage_id = storage;
            let rc = (self.m.send_file)(self.dev, lp.as_ptr(), f, std::ptr::null(), std::ptr::null());
            (self.m.destroy_file)(f);
            if rc != 0 {
                return Err(format!("send {remote} failed: {}", self.errors()));
            }
        }
        Ok(())
    }

    pub fn download(&self, id: u32, local: &Path) -> Result<(), String> {
        let lp = CString::new(local.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        if unsafe { (self.m.get_file)(self.dev, id, lp.as_ptr(), std::ptr::null(), std::ptr::null()) } != 0 {
            return Err(format!("download failed: {}", self.errors()));
        }
        Ok(())
    }

    pub fn delete(&self, id: u32) -> Result<(), String> {
        if unsafe { (self.m.delete)(self.dev, id) } != 0 {
            return Err(format!("delete failed: {}", self.errors()));
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { (self.m.release)(self.dev) };
    }
}

// ------------------------------------------------------------------------------------------------ LAME (MP3)

struct Lame {
    lib: Lib,
    init: unsafe extern "C" fn() -> *mut c_void,
    set_in_rate: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_channels: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_brate: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_quality: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    set_vbr_tag: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    init_params: unsafe extern "C" fn(*mut c_void) -> c_int,
    encode_float: unsafe extern "C" fn(*mut c_void, *const f32, *const f32, c_int, *mut u8, c_int) -> c_int,
    flush: unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
}

static LAME: OnceLock<Result<Lame, String>> = OnceLock::new();

fn lame() -> Result<&'static Lame, String> {
    LAME.get_or_init(|| {
        let l = Lib::open("libmp3lame.0.dylib", "lame")?;
        Ok(Lame {
            init: l.sym("lame_init")?,
            set_in_rate: l.sym("lame_set_in_samplerate")?,
            set_channels: l.sym("lame_set_num_channels")?,
            set_brate: l.sym("lame_set_brate")?,
            set_quality: l.sym("lame_set_quality")?,
            set_vbr_tag: l.sym("lame_set_bWriteVbrTag")?,
            init_params: l.sym("lame_init_params")?,
            encode_float: l.sym("lame_encode_buffer_ieee_float")?,
            flush: l.sym("lame_encode_flush")?,
            close: l.sym("lame_close")?,
            lib: l,
        })
    })
    .as_ref()
    .map_err(|e| e.clone())
}

pub fn lame_available() -> Result<PathBuf, String> {
    lame().map(|l| l.lib.path.clone())
}

/// Encode `src` (anything macOS reads; only read) as a CBR MP3 at `kbps` into `dst` (no tags; see garmin::tag).
pub fn to_mp3(src: &Path, dst: &Path, kbps: u32) -> Result<(), String> {
    use std::io::Write;
    let l = lame()?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(dst).map_err(|e| e.to_string())?);
    let mut gf: *mut c_void = std::ptr::null_mut();
    let mut mp3 = vec![0u8; 0];
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let r = crate::transcode::read_pcm(src, |pcm, ch, rate| {
        if gf.is_null() {
            unsafe {
                gf = (l.init)();
                if gf.is_null() {
                    return Err("LAME didn't start".into());
                }
                (l.set_in_rate)(gf, rate as c_int);
                (l.set_channels)(gf, ch as c_int);
                (l.set_brate)(gf, kbps as c_int);
                (l.set_quality)(gf, 2);
                (l.set_vbr_tag)(gf, 0);
                if (l.init_params)(gf) < 0 {
                    return Err("LAME rejected the settings".into());
                }
            }
        }
        let n = pcm.len() / ch as usize;
        left.clear();
        right.clear();
        for f in 0..n {
            left.push(pcm[f * ch as usize]);
            right.push(pcm[f * ch as usize + (ch as usize - 1)]);
        }
        mp3.resize(n * 5 / 4 + 7200, 0);
        let w = unsafe { (l.encode_float)(gf, left.as_ptr(), right.as_ptr(), n as c_int, mp3.as_mut_ptr(), mp3.len() as c_int) };
        if w < 0 {
            return Err(format!("MP3 encode failed ({w})"));
        }
        out.write_all(&mp3[..w as usize]).map_err(|e| e.to_string())
    });
    let fin = (|| {
        r?;
        if gf.is_null() {
            return Err("no audio in the file".to_string());
        }
        mp3.resize(7200, 0);
        let w = unsafe { (l.flush)(gf, mp3.as_mut_ptr(), mp3.len() as c_int) };
        if w > 0 {
            out.write_all(&mp3[..w as usize]).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())
    })();
    if !gf.is_null() {
        unsafe { (l.close)(gf) };
    }
    fin
}
