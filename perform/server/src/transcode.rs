//! Phone audio: any file macOS can read → AAC in an .m4a, in-process with AudioToolbox (ExtAudioFile), the same
//! Apple AAC encoder the Python service reached through `ffmpeg -c:a aac_at`. The result is rewritten "fast start"
//! (moov before mdat) so a phone can start playing after the first request. Sources are only read.

#![allow(non_upper_case_globals, non_snake_case)]

use std::path::Path;

#[cfg(target_os = "macos")]
mod at {
    use std::ffi::c_void;

    pub type OSStatus = i32;
    pub type ExtAudioFileRef = *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy, Debug)]
    pub struct ASBD {
        pub mSampleRate: f64,
        pub mFormatID: u32,
        pub mFormatFlags: u32,
        pub mBytesPerPacket: u32,
        pub mFramesPerPacket: u32,
        pub mBytesPerFrame: u32,
        pub mChannelsPerFrame: u32,
        pub mBitsPerChannel: u32,
        pub mReserved: u32,
    }

    #[repr(C)]
    pub struct AudioBuffer {
        pub mNumberChannels: u32,
        pub mDataByteSize: u32,
        pub mData: *mut c_void,
    }

    #[repr(C)]
    pub struct AudioBufferList {
        pub mNumberBuffers: u32,
        pub mBuffers: [AudioBuffer; 1],
    }

    pub const fn fourcc(s: &[u8; 4]) -> u32 {
        ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
    }

    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        pub fn ExtAudioFileOpenURL(url: *const c_void, out: *mut ExtAudioFileRef) -> OSStatus;
        pub fn ExtAudioFileCreateWithURL(
            url: *const c_void,
            file_type: u32,
            format: *const ASBD,
            layout: *const c_void,
            flags: u32,
            out: *mut ExtAudioFileRef,
        ) -> OSStatus;
        pub fn ExtAudioFileGetProperty(f: ExtAudioFileRef, id: u32, size: *mut u32, data: *mut c_void) -> OSStatus;
        pub fn ExtAudioFileSetProperty(f: ExtAudioFileRef, id: u32, size: u32, data: *const c_void) -> OSStatus;
        pub fn ExtAudioFileRead(f: ExtAudioFileRef, frames: *mut u32, data: *mut AudioBufferList) -> OSStatus;
        pub fn ExtAudioFileWrite(f: ExtAudioFileRef, frames: u32, data: *const AudioBufferList) -> OSStatus;
        pub fn ExtAudioFileDispose(f: ExtAudioFileRef) -> OSStatus;
        pub fn AudioConverterSetProperty(c: *mut c_void, id: u32, size: u32, data: *const c_void) -> OSStatus;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, buf: *const u8, len: isize, dir: u8) -> *const c_void;
    }
}

#[cfg(target_os = "macos")]
struct Ext(at::ExtAudioFileRef);
#[cfg(target_os = "macos")]
impl Drop for Ext {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                at::ExtAudioFileDispose(self.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn url(p: &Path) -> *const std::ffi::c_void {
    use std::os::unix::ffi::OsStrExt;
    let b = p.as_os_str().as_bytes();
    unsafe { at::CFURLCreateFromFileSystemRepresentation(std::ptr::null(), b.as_ptr(), b.len() as isize, 0) }
}

/// Encode `src` as AAC at `kbps` into `dst` (an .m4a, replaced if it exists), then make it fast-start.
#[cfg(target_os = "macos")]
pub fn to_aac(src: &Path, dst: &Path, kbps: u32) -> Result<(), String> {
    use at::*;
    use std::ffi::c_void;
    let chk = |s: OSStatus, what: &str| if s == 0 { Ok(()) } else { Err(format!("{what} failed ({s})")) };
    unsafe {
        let su = url(src);
        if su.is_null() {
            return Err("bad source path".into());
        }
        let mut inf: ExtAudioFileRef = std::ptr::null_mut();
        let s = ExtAudioFileOpenURL(su, &mut inf);
        crate::sys::CFRelease(su);
        chk(s, "open")?;
        let inf = Ext(inf);
        let mut ff = ASBD::default();
        let mut size = std::mem::size_of::<ASBD>() as u32;
        chk(ExtAudioFileGetProperty(inf.0, fourcc(b"ffmt"), &mut size, &mut ff as *mut _ as *mut c_void), "read format")?;
        let ch = ff.mChannelsPerFrame.clamp(1, 2);
        let rate = if ff.mSampleRate > 48000.0 || ff.mSampleRate < 8000.0 { 48000.0 } else { ff.mSampleRate };
        // What we read and write: interleaved f32 at the output's rate and channel count (ExtAudioFile converts).
        let client = ASBD {
            mSampleRate: rate,
            mFormatID: fourcc(b"lpcm"),
            mFormatFlags: 1 | 8, // float, packed
            mBytesPerPacket: 4 * ch,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4 * ch,
            mChannelsPerFrame: ch,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        chk(
            ExtAudioFileSetProperty(inf.0, fourcc(b"cfmt"), std::mem::size_of::<ASBD>() as u32, &client as *const _ as *const c_void),
            "set read format",
        )?;
        let aac = ASBD { mSampleRate: rate, mFormatID: fourcc(b"aac "), mChannelsPerFrame: ch, ..Default::default() };
        let du = url(dst);
        if du.is_null() {
            return Err("bad output path".into());
        }
        let mut outf: ExtAudioFileRef = std::ptr::null_mut();
        let s = ExtAudioFileCreateWithURL(du, fourcc(b"m4af"), &aac, std::ptr::null(), 1, &mut outf);
        crate::sys::CFRelease(du);
        chk(s, "create output")?;
        let outf = Ext(outf);
        chk(
            ExtAudioFileSetProperty(outf.0, fourcc(b"cfmt"), std::mem::size_of::<ASBD>() as u32, &client as *const _ as *const c_void),
            "set write format",
        )?;
        let mut conv: *mut c_void = std::ptr::null_mut();
        let mut size = std::mem::size_of::<*mut c_void>() as u32;
        if ExtAudioFileGetProperty(outf.0, fourcc(b"acnv"), &mut size, &mut conv as *mut _ as *mut c_void) == 0 && !conv.is_null() {
            let br: u32 = kbps * 1000;
            let _ = AudioConverterSetProperty(conv, fourcc(b"brat"), 4, &br as *const _ as *const c_void);
            let cfg: *const c_void = std::ptr::null();
            let _ = ExtAudioFileSetProperty(outf.0, fourcc(b"acfg"), std::mem::size_of::<*const c_void>() as u32, &cfg as *const _ as *const c_void);
        }
        const FRAMES: u32 = 8192;
        let mut buf = vec![0f32; (FRAMES * ch) as usize];
        loop {
            let mut abl = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer { mNumberChannels: ch, mDataByteSize: FRAMES * 4 * ch, mData: buf.as_mut_ptr() as *mut c_void }],
            };
            let mut n = FRAMES;
            chk(ExtAudioFileRead(inf.0, &mut n, &mut abl), "read")?;
            if n == 0 {
                break;
            }
            abl.mBuffers[0].mDataByteSize = n * 4 * ch;
            chk(ExtAudioFileWrite(outf.0, n, &abl), "encode")?;
        }
        drop(outf); // finalises the file (writes moov)
    }
    faststart(dst).map_err(|e| format!("fast start: {e}"))
}

/// Decode `src` (anything macOS reads) to interleaved f32 at its own rate (capped to 8–48 kHz) and at most two
/// channels, handing `f(samples, channels, rate)` one chunk at a time. Returns (channels, rate).
#[cfg(target_os = "macos")]
pub fn read_pcm(src: &Path, mut f: impl FnMut(&[f32], u32, f64) -> Result<(), String>) -> Result<(u32, f64), String> {
    use at::*;
    use std::ffi::c_void;
    let chk = |s: OSStatus, what: &str| if s == 0 { Ok(()) } else { Err(format!("{what} failed ({s})")) };
    unsafe {
        let su = url(src);
        if su.is_null() {
            return Err("bad source path".into());
        }
        let mut inf: ExtAudioFileRef = std::ptr::null_mut();
        let s = ExtAudioFileOpenURL(su, &mut inf);
        crate::sys::CFRelease(su);
        chk(s, "open")?;
        let inf = Ext(inf);
        let mut ff = ASBD::default();
        let mut size = std::mem::size_of::<ASBD>() as u32;
        chk(ExtAudioFileGetProperty(inf.0, fourcc(b"ffmt"), &mut size, &mut ff as *mut _ as *mut c_void), "read format")?;
        let ch = ff.mChannelsPerFrame.clamp(1, 2);
        let rate = if ff.mSampleRate > 48000.0 || ff.mSampleRate < 8000.0 { 48000.0 } else { ff.mSampleRate };
        let client = ASBD {
            mSampleRate: rate,
            mFormatID: fourcc(b"lpcm"),
            mFormatFlags: 1 | 8,
            mBytesPerPacket: 4 * ch,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4 * ch,
            mChannelsPerFrame: ch,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        chk(
            ExtAudioFileSetProperty(inf.0, fourcc(b"cfmt"), std::mem::size_of::<ASBD>() as u32, &client as *const _ as *const c_void),
            "set read format",
        )?;
        const FRAMES: u32 = 8192;
        let mut buf = vec![0f32; (FRAMES * ch) as usize];
        loop {
            let mut abl = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer { mNumberChannels: ch, mDataByteSize: FRAMES * 4 * ch, mData: buf.as_mut_ptr() as *mut c_void }],
            };
            let mut n = FRAMES;
            chk(ExtAudioFileRead(inf.0, &mut n, &mut abl), "read")?;
            if n == 0 {
                break;
            }
            f(&buf[..(n * ch) as usize], ch, rate)?;
        }
        Ok((ch, rate))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn read_pcm(_src: &Path, _f: impl FnMut(&[f32], u32, f64) -> Result<(), String>) -> Result<(u32, f64), String> {
    Err("decoding needs macOS (AudioToolbox)".into())
}

#[cfg(not(target_os = "macos"))]
pub fn to_aac(_src: &Path, _dst: &Path, _kbps: u32) -> Result<(), String> {
    Err("AAC encoding needs macOS (AudioToolbox)".into())
}

// ------------------------------------------------------------------------------------------------ fast start

fn boxes(b: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut out = vec![];
    let mut at = 0usize;
    while at + 8 <= b.len() {
        let mut size = u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let ty: [u8; 4] = b[at + 4..at + 8].try_into().unwrap();
        if size == 1 && at + 16 <= b.len() {
            size = u64::from_be_bytes(b[at + 8..at + 16].try_into().unwrap()) as usize;
        } else if size == 0 {
            size = b.len() - at;
        }
        if size < 8 || at + size > b.len() {
            break;
        }
        out.push((at, size, ty));
        at += size;
    }
    out
}

/// Add `delta` to every chunk offset (stco / co64) inside a moov box (in place).
fn shift_offsets(moov: &mut [u8], delta: u64) -> Result<(), String> {
    fn walk(b: &mut [u8], delta: u64) -> Result<(), String> {
        for (at, size, ty) in boxes(b) {
            let body = &mut b[at + 8..at + size];
            match &ty {
                b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => walk(body, delta)?,
                b"stco" => {
                    let n = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
                    for i in 0..n {
                        let p = 8 + i * 4;
                        let v = u32::from_be_bytes(body[p..p + 4].try_into().unwrap()) as u64 + delta;
                        let v: u32 = v.try_into().map_err(|_| "offset overflow (needs co64)")?;
                        body[p..p + 4].copy_from_slice(&v.to_be_bytes());
                    }
                }
                b"co64" => {
                    let n = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
                    for i in 0..n {
                        let p = 8 + i * 8;
                        let v = u64::from_be_bytes(body[p..p + 8].try_into().unwrap()) + delta;
                        body[p..p + 8].copy_from_slice(&v.to_be_bytes());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    walk(moov, delta)
}

/// Move `moov` in front of the first `mdat` (qt-faststart). No-op when it already is.
pub fn faststart(path: &Path) -> std::io::Result<()> {
    let b = std::fs::read(path)?;
    let top = boxes(&b);
    let Some(m) = top.iter().position(|x| &x.2 == b"moov") else { return Ok(()) };
    let Some(d) = top.iter().position(|x| &x.2 == b"mdat") else { return Ok(()) };
    if m < d {
        return Ok(());
    }
    let (ma, ms, _) = top[m];
    let mut moov = b[ma..ma + ms].to_vec();
    shift_offsets(&mut moov, ms as u64).map_err(std::io::Error::other)?;
    let ins = top[d].0;
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&b[..ins]);
    out.extend_from_slice(&moov);
    out.extend_from_slice(&b[ins..ma]);
    out.extend_from_slice(&b[ma + ms..]);
    let tmp = path.with_extension("fs.tmp");
    std::fs::write(&tmp, &out)?;
    std::fs::rename(&tmp, path)
}

/// Is the file's moov ahead of its mdat (or no mdat)?
pub fn is_faststart(b: &[u8]) -> bool {
    let top = boxes(b);
    let m = top.iter().position(|x| &x.2 == b"moov");
    let d = top.iter().position(|x| &x.2 == b"mdat");
    matches!((m, d), (Some(m), Some(d)) if m < d) || d.is_none()
}
