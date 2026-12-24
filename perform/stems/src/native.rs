//! The in-process separator: HTDemucs on MLX (Metal GPU), compiled from `native/htdemucs.cpp` into
//! `libsummit_htdemucs.dylib` by build.rs and loaded here with dlopen on first use, so the app
//! doesn't load MLX (or touch the GPU) until stems are actually separated.
//!
//! Where the dylib is looked for, in order:
//! 1. `$SUMMIT_STEMS_NATIVE_LIB`;
//! 2. next to the executable: `../Frameworks/` (the .app bundle) or the executable's own folder;
//! 3. the path build.rs produced (dev: cargo test, `swift build`).
//!
//! Its rpath finds `libmlx.dylib` next to it (bundle) or in the fetched MLX runtime (dev); MLX
//! finds `mlx.metallib` next to `libmlx.dylib`.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicI32;
use std::sync::OnceLock;

pub const DYLIB: &str = "libsummit_htdemucs.dylib";
/// Sources in the model's output order.
pub const SOURCES: [&str; 4] = ["drums", "bass", "other", "vocals"];
/// demucs-mlx's shift trick with `seed=0` (what worker.py used): Python's
/// `random.Random(0).randint(0, 22050)`. Fixed so stems are reproducible and match the worker's.
pub const SHIFT: i32 = 12623;
pub const OVERLAP: f64 = 0.25;
/// Segments per forward. [memory] demucs-mlx's auto-tune picks 2 on an M4 Pro: 10 % faster, 0.6 GB more at the peak.
pub const BATCH: i32 = 1;

const ABI: i32 = 1;

type AbiFn = unsafe extern "C" fn() -> i32;
type InfoFn = unsafe extern "C" fn(*mut c_char, usize) -> i32;
type LoadFn = unsafe extern "C" fn(*const c_char, *mut c_char, usize) -> *mut c_void;
type FreeFn = unsafe extern "C" fn(*mut c_void);
type ProgressFn = unsafe extern "C" fn(*mut c_void, f64);
#[allow(clippy::type_complexity)]
type SepFn = unsafe extern "C" fn(
    *mut c_void,
    *const f32,
    i64,
    *mut f32,
    i32,
    f64,
    i32,
    Option<ProgressFn>,
    *mut c_void,
    *const i32,
    *mut c_char,
    usize,
) -> i32;

struct Lib {
    path: PathBuf,
    load: LoadFn,
    free: FreeFn,
    sep: SepFn,
    info: String,
    // Never unloaded: MLX keeps thread-local state and Metal objects alive for the process.
    _lib: &'static libloading::Library,
}

static LIB: OnceLock<Result<Lib, String>> = OnceLock::new();

/// Candidate paths for the dylib (first existing one wins).
pub fn candidates() -> Vec<PathBuf> {
    let mut c = Vec::new();
    if let Some(p) = std::env::var_os("SUMMIT_STEMS_NATIVE_LIB") {
        c.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            c.push(dir.join("../Frameworks").join(DYLIB));
            c.push(dir.join(DYLIB));
        }
    }
    let built = env!("SUMMIT_HTDEMUCS_DYLIB");
    if !built.is_empty() {
        c.push(PathBuf::from(built));
    }
    c
}

fn open() -> Result<Lib, String> {
    let why = env!("SUMMIT_HTDEMUCS_BUILD_ERROR");
    let path = candidates().into_iter().find(|p| p.is_file()).ok_or_else(|| {
        if why.is_empty() {
            format!("the native stems separator ({DYLIB}) was not found")
        } else {
            format!("the native stems separator was not built: {why}")
        }
    })?;
    // SAFETY: loading our own library, built by build.rs from native/htdemucs.cpp; its
    // initialisers only set up MLX.
    let lib = unsafe { libloading::Library::new(&path) }.map_err(|e| format!("load {}: {e}", path.display()))?;
    let lib: &'static libloading::Library = Box::leak(Box::new(lib));
    // SAFETY: symbol types match native/htdemucs.h (checked by shd_abi_version).
    unsafe {
        let abi: AbiFn = *lib.get::<AbiFn>(b"shd_abi_version\0").map_err(|e| e.to_string())?;
        if abi() != ABI {
            return Err(format!("{}: ABI {} (expected {ABI}); rebuild perform_stems", path.display(), abi()));
        }
        let info_fn: InfoFn = *lib.get::<InfoFn>(b"shd_runtime_info\0").map_err(|e| e.to_string())?;
        let mut buf = [0 as c_char; 128];
        info_fn(buf.as_mut_ptr(), buf.len());
        let info = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
        Ok(Lib {
            path,
            load: *lib.get::<LoadFn>(b"shd_load\0").map_err(|e| e.to_string())?,
            free: *lib.get::<FreeFn>(b"shd_free\0").map_err(|e| e.to_string())?,
            sep: *lib.get::<SepFn>(b"shd_separate\0").map_err(|e| e.to_string())?,
            info,
            _lib: lib,
        })
    }
}

fn lib() -> Result<&'static Lib, String> {
    LIB.get_or_init(open).as_ref().map_err(|e| e.clone())
}

/// "0.32.5 gpu" (MLX version, device) and the dylib's path, loading it if needed.
pub fn runtime_info() -> Result<(String, PathBuf), String> {
    lib().map(|l| (l.info.clone(), l.path.clone()))
}

/// A loaded model. MLX streams belong to a thread: load and separate on the same thread (the
/// service's job runner).
pub struct Model {
    ptr: *mut c_void,
}

// SAFETY: only ever used from one thread at a time (the job runner owns it).
unsafe impl Send for Model {}

impl Model {
    pub fn load(weights: &Path) -> Result<Model, String> {
        let l = lib()?;
        let c = CString::new(weights.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        let mut err = [0 as c_char; 512];
        // SAFETY: valid C strings and buffer.
        let ptr = unsafe { (l.load)(c.as_ptr(), err.as_mut_ptr(), err.len()) };
        if ptr.is_null() {
            // SAFETY: err is NUL-terminated by the callee (or still zeroed).
            return Err(unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned());
        }
        Ok(Model { ptr })
    }

    /// Interleaved stereo at 44.1 kHz in; planar `[source][channel][frame]` out (SOURCES order).
    pub fn separate(&mut self, interleaved: &[f32], mut progress: impl FnMut(f64), cancel: &AtomicI32) -> Result<Vec<f32>, String> {
        let l = lib()?;
        // [secml] one separation at a time in the process: the section model separates on its own thread
        // (perform_ffi `sections_model`), and two forwards at once would fight over the GPU
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let frames = interleaved.len() / 2;
        if frames == 0 {
            return Err("no audio".into());
        }
        let mut out = vec![0f32; 8 * frames];
        let mut err = [0 as c_char; 512];
        let mut cb: &mut dyn FnMut(f64) = &mut progress;
        unsafe extern "C" fn tramp(user: *mut c_void, p: f64) {
            // SAFETY: `user` is the `&mut &mut dyn FnMut(f64)` passed below, alive for the call.
            let f = &mut *(user as *mut &mut dyn FnMut(f64));
            f(p);
        }
        // SAFETY: buffers sized as the C side expects; `cancel` is a live atomic (i32 layout).
        let rc = unsafe {
            (l.sep)(
                self.ptr,
                interleaved.as_ptr(),
                frames as i64,
                out.as_mut_ptr(),
                SHIFT,
                OVERLAP,
                BATCH,
                Some(tramp),
                &mut cb as *mut &mut dyn FnMut(f64) as *mut c_void,
                cancel.as_ptr() as *const i32,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if rc != 0 {
            // SAFETY: NUL-terminated by the callee.
            return Err(unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned());
        }
        Ok(out)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        if let Ok(l) = lib() {
            // SAFETY: ptr came from shd_load and is freed once.
            unsafe { (l.free)(self.ptr) };
        }
    }
}
