//! Pure multi-buffer audio output scatter helpers (zero heap allocation, CoreAudio-independent).
//!
//! Multi-buffer interleaved devices expose channels across `bufs[0]`, `bufs[1]`, ... ordered by
//! cumulative channel count. Every unmapped or trailing buffer is zeroed cleanly.

use std::sync::atomic::AtomicU64;

use crate::dsp_safety::FiniteF32;

/// Mutable view of one output buffer in an audio buffer list.
pub struct BufDesc<'a> {
    pub channels: usize,
    pub data: &'a mut [f32],
}

impl<'a> BufDesc<'a> {
    pub fn new(channels: usize, data: &'a mut [f32]) -> Self {
        Self { channels, data }
    }
}

/// Zero every buffer in `bufs`.
#[inline]
pub fn zero_all(bufs: &mut [BufDesc<'_>]) {
    for b in bufs.iter_mut() {
        b.data.fill(0.0);
    }
}

/// Total channel count summed across all buffers.
#[inline]
pub fn total_channels(bufs: &[BufDesc<'_>]) -> usize {
    bufs.iter().map(|b| b.channels).sum()
}

/// Sanitize raw `f32` samples into `FiniteF32` (clamped to `[-1.0, 1.0]`, NaN/±Inf -> 0.0).
#[inline]
pub fn sanitize_slice(src: &[f32], dst: &mut [FiniteF32], faults: &AtomicU64) {
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        *d = FiniteF32::clamp_from(s, 1.0, faults);
    }
}

/// Write interleaved multi-channel frames across ALL `bufs` by cumulative channel count.
///
/// Unmapped buffers are explicitly zeroed when `frame_offset == 0`.
fn mono_pair(channel_map: &[Option<usize>], src_channels: usize) -> Option<(usize, usize)> {
    let mut l = None;
    let mut r = None;
    for (s_ch, &dst_opt) in channel_map.iter().take(src_channels).enumerate() {
        match dst_opt {
            Some(0) if l.is_none() => l = Some(s_ch),
            Some(1) if r.is_none() => r = Some(s_ch),
            _ => {}
        }
    }
    match (l, r) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    }
}

pub fn write_interleaved_multi(
    bufs: &mut [BufDesc<'_>],
    src: &[FiniteF32],
    src_channels: usize,
    frames: usize,
    frame_offset: usize,
    channel_map: &[Option<usize>],
) {
    if bufs.is_empty() || src_channels == 0 || frames == 0 {
        if frame_offset == 0 {
            zero_all(bufs);
        }
        return;
    }
    let total_ch = total_channels(bufs);
    if total_ch == 0 {
        return;
    }
    if total_ch == 1 {
        if let Some((l_ch, r_ch)) = mono_pair(channel_map, src_channels) {
            let mut wrote = false;
            for b in bufs.iter_mut() {
                if !wrote && b.channels > 0 {
                    for f in 0..frames {
                        let base = f * src_channels;
                        let dst_idx = frame_offset + f;
                        if base + l_ch < src.len() && base + r_ch < src.len() && dst_idx < b.data.len() {
                            b.data[dst_idx] = 0.5 * (src[base + l_ch].get() + src[base + r_ch].get());
                        }
                    }
                    wrote = true;
                } else if frame_offset == 0 {
                    b.data.fill(0.0);
                }
            }
            return;
        }
    }
    let mut base_ch = 0usize;
    for b in bufs.iter_mut() {
        let ch = b.channels;
        if ch == 0 {
            if frame_offset == 0 {
                b.data.fill(0.0);
            }
            continue;
        }
        let end_ch = base_ch + ch;
        let mut touched = false;
        for (s_ch, &dst_opt) in channel_map.iter().take(src_channels).enumerate() {
            let Some(global_ch) = dst_opt else { continue };
            if global_ch < base_ch || global_ch >= end_ch {
                continue;
            }
            touched = true;
            let local_ch = global_ch - base_ch;
            for f in 0..frames {
                let s_idx = f * src_channels + s_ch;
                let d_idx = (frame_offset + f) * ch + local_ch;
                if s_idx < src.len() && d_idx < b.data.len() {
                    b.data[d_idx] = src[s_idx].get();
                }
            }
        }
        if !touched && frame_offset == 0 {
            b.data.fill(0.0);
        }
        base_ch = end_ch;
    }
}

/// Write non-interleaved (planar) multi-channel frames across `bufs` (one buffer per channel).
///
/// Unmapped buffers are explicitly zeroed when `frame_offset == 0`.
pub fn write_non_interleaved(
    bufs: &mut [BufDesc<'_>],
    src: &[FiniteF32],
    src_channels: usize,
    frames: usize,
    frame_offset: usize,
    channel_map: &[Option<usize>],
) {
    if bufs.is_empty() || src_channels == 0 || frames == 0 {
        if frame_offset == 0 {
            zero_all(bufs);
        }
        return;
    }
    if bufs.len() == 1 {
        if let Some((l_ch, r_ch)) = mono_pair(channel_map, src_channels) {
            let dst = &mut bufs[0].data;
            for f in 0..frames {
                let base = f * src_channels;
                let d_idx = frame_offset + f;
                if base + l_ch < src.len() && base + r_ch < src.len() && d_idx < dst.len() {
                    dst[d_idx] = 0.5 * (src[base + l_ch].get() + src[base + r_ch].get());
                }
            }
            return;
        }
    }
    if frame_offset == 0 {
        for (idx, b) in bufs.iter_mut().enumerate() {
            let mapped = channel_map.iter().take(src_channels).any(|&m| m == Some(idx));
            if !mapped {
                b.data.fill(0.0);
            }
        }
    }
    for (s_ch, &dst_opt) in channel_map.iter().take(src_channels).enumerate() {
        let Some(dst_idx) = dst_opt else { continue };
        let Some(b) = bufs.get_mut(dst_idx) else { continue };
        for f in 0..frames {
            let s_idx = f * src_channels + s_ch;
            let d_idx = frame_offset + f;
            if s_idx < src.len() && d_idx < b.data.len() {
                b.data[d_idx] = src[s_idx].get();
            }
        }
    }
}
