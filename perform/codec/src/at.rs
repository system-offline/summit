//! macOS AudioToolbox backend (ExtAudioFile): HE-AAC and anything else symphonia can't read.
//! ExtAudioFile applies the file's priming / remainder (edit list, iTunSMPB) itself.
//! The FFI mirrors `summit_server::transcode`'s (the encode side).

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::c_void;
use std::path::Path;

use crate::{push_frames, Backend, DecodeError, DecodeOptions, Info, Pcm};

type OSStatus = i32;
type ExtAudioFileRef = *mut c_void;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
struct ASBD {
    mSampleRate: f64,
    mFormatID: u32,
    mFormatFlags: u32,
    mBytesPerPacket: u32,
    mFramesPerPacket: u32,
    mBytesPerFrame: u32,
    mChannelsPerFrame: u32,
    mBitsPerChannel: u32,
    mReserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    mNumberChannels: u32,
    mDataByteSize: u32,
    mData: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    mNumberBuffers: u32,
    mBuffers: [AudioBuffer; 1],
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn ExtAudioFileOpenURL(url: *const c_void, out: *mut ExtAudioFileRef) -> OSStatus;
    fn ExtAudioFileGetProperty(f: ExtAudioFileRef, id: u32, size: *mut u32, data: *mut c_void) -> OSStatus;
    fn ExtAudioFileSetProperty(f: ExtAudioFileRef, id: u32, size: u32, data: *const c_void) -> OSStatus;
    fn ExtAudioFileRead(f: ExtAudioFileRef, frames: *mut u32, data: *mut AudioBufferList) -> OSStatus;
    fn ExtAudioFileDispose(f: ExtAudioFileRef) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, buf: *const u8, len: isize, dir: u8) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

struct Ext(ExtAudioFileRef);
impl Drop for Ext {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ExtAudioFileDispose(self.0);
            }
        }
    }
}

fn fourcc_str(v: u32) -> String {
    v.to_be_bytes().iter().map(|&c| if c.is_ascii_graphic() || c == b' ' { c as char } else { '?' }).collect()
}

/// A read error with this many frames decoded, of `total`: more than a stub is missing (a file may end in half a packet).
fn stopped_early(frames: usize, total: i64, rate: f64) -> bool {
    total <= 0 || (frames as f64) < total as f64 - rate
}

pub fn decode(path: &Path, opts: &DecodeOptions) -> Result<Pcm, DecodeError> {
    use std::os::unix::ffi::OsStrExt;
    let b = path.as_os_str().as_bytes();
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), b.as_ptr(), b.len() as isize, 0);
        if url.is_null() {
            return Err(DecodeError::Io(format!("{}: bad path", path.display())));
        }
        // ExtAudioFileOpenURL opens for reading only
        let mut f: ExtAudioFileRef = std::ptr::null_mut();
        let s = ExtAudioFileOpenURL(url, &mut f);
        CFRelease(url);
        if s != 0 {
            return Err(DecodeError::Unsupported(format!("Core Audio can't open it ({})", fourcc_str(s as u32))));
        }
        let f = Ext(f);
        let mut ff = ASBD::default();
        let mut size = std::mem::size_of::<ASBD>() as u32;
        if ExtAudioFileGetProperty(f.0, fourcc(b"ffmt"), &mut size, &mut ff as *mut _ as *mut c_void) != 0 {
            return Err(DecodeError::Decode("Core Audio: no file format".into()));
        }
        let src_ch = ff.mChannelsPerFrame.max(1);
        // read as the file's own channels (≤ 2: ExtAudioFile maps wider layouts down), f32 interleaved
        let ch = src_ch.min(2);
        let rate = ff.mSampleRate;
        if !rate.is_finite() || !(8_000.0..=384_000.0).contains(&rate) {
            return Err(DecodeError::Decode(format!("Core Audio: invalid sample rate ({rate})")));
        }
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
        let s = ExtAudioFileSetProperty(f.0, fourcc(b"cfmt"), std::mem::size_of::<ASBD>() as u32, &client as *const _ as *const c_void);
        if s != 0 {
            return Err(DecodeError::Unsupported(format!(
                "Core Audio can't decode '{}' ({})",
                fourcc_str(ff.mFormatID),
                fourcc_str(s as u32)
            )));
        }
        let mut total: i64 = 0;
        let mut size = 8u32;
        let _ = ExtAudioFileGetProperty(f.0, fourcc(b"#frm"), &mut size, &mut total as *mut _ as *mut c_void);
        const MAX_DECODE_SAMPLES: usize = 512 * 1024 * 1024;
        const MAX_PREALLOC_FRAMES: usize = 48_000 * 60 * 15;
        let out_ch = if opts.stereo { 2 } else { ch as usize };
        let pre_frames = (total.max(0) as u64).saturating_add(8192).min(MAX_PREALLOC_FRAMES as u64) as usize;
        let pre_samples = pre_frames
            .checked_mul(out_ch)
            .ok_or_else(|| DecodeError::Decode("audio header exceeds memory limit".into()))?;
        let mut out: Vec<f32> = Vec::new();
        out.try_reserve(pre_samples)
            .map_err(|_| DecodeError::Decode("audio header exceeds memory limit".into()))?;
        const FRAMES: u32 = 16384;
        let mut buf = vec![0f32; (FRAMES * ch) as usize];
        let mut reads = 0usize;
        loop {
            reads += 1;
            if reads % 16 == 0 {
                if opts.cancelled() {
                    return Err(DecodeError::Cancelled);
                }
                if total > 0 {
                    opts.progress((out.len() / out_ch) as f32 / total as f32);
                }
            }
            let mut abl = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer { mNumberChannels: ch, mDataByteSize: FRAMES * 4 * ch, mData: buf.as_mut_ptr() as *mut c_void }],
            };
            let mut n = FRAMES;
            let s = ExtAudioFileRead(f.0, &mut n, &mut abl);
            if s != 0 {
                if out.is_empty() {
                    return Err(DecodeError::Decode(format!("Core Audio read failed ({})", fourcc_str(s as u32))));
                }
                if stopped_early(out.len() / out_ch, total, rate) {
                    return Err(DecodeError::Read(format!("Core Audio: {}", fourcc_str(s as u32))));
                }
                break;
            }
            if n == 0 {
                break;
            }
            let add = (n as usize)
                .checked_mul(out_ch)
                .ok_or_else(|| DecodeError::Decode("audio exceeds memory limit".into()))?;
            if out.len().checked_add(add).is_none_or(|t| t > MAX_DECODE_SAMPLES) {
                return Err(DecodeError::Decode("audio exceeds memory limit".into()));
            }
            push_frames(&mut out, &buf[..(n * ch) as usize], ch as usize, out_ch)?;
        }
        if out.is_empty() {
            return Err(DecodeError::Decode("no audio decoded".into()));
        }
        opts.progress(1.0);
        let codec = match &ff.mFormatID.to_be_bytes() {
            b"aac " => "aac".to_string(),
            b"aach" => "he-aac".into(),
            b"aacp" => "he-aac v2".into(),
            b"alac" => "alac".into(),
            b".mp3" => "mp3".into(),
            b"lpcm" => "pcm".into(),
            other => String::from_utf8_lossy(other).trim().to_string(),
        };
        let frames = (out.len() / out_ch) as u64;
        Ok(Pcm {
            samples: out,
            sample_rate: rate.round() as u32,
            channels: out_ch as u16,
            info: Info {
                codec,
                backend: Backend::AudioToolbox,
                bits: (ff.mBitsPerChannel > 0).then_some(ff.mBitsPerChannel),
                source_channels: src_ch as u16,
                trim_start: 0,
                valid_frames: Some(frames),
                sample_rate: rate.round() as u32,
                damaged_frames: 0,
                gapless_basis: "Core Audio".into(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_read_error_in_the_middle_is_no_short_track() {
        let s = |x: f64| (x * 44_100.0) as usize;
        assert!(super::stopped_early(s(120.0), s(300.0) as i64, 44_100.0));
        assert!(super::stopped_early(s(120.0), 0, 44_100.0), "length unknown");
        assert!(!super::stopped_early(s(299.9), s(300.0) as i64, 44_100.0), "the last packet only");
    }
}
