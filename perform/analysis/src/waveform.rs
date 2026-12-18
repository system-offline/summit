//! 3-band waveforms in Perform's format: per bin the peak of the low / mid / high band (LR4
//! crossovers at 220 Hz and 2.8 kHz, as the engine's EQ), 0..255.
//!
//! - **detail**: 150 bins per second (the engine's `WAVEFORM_BINS_PER_SECOND`); `to_engine_bytes`
//!   gives the contract bytes (u32 LE bins/second, then 3 × u8 per bin).
//! - **levels**: `mip(k)` max-pools the detail by 2^k for zoomed-out views (computed on demand).
//! - **overview**: a fixed 1200 bins over the whole track (library rows, deck overview strips).

use serde::{Deserialize, Serialize};

use crate::dsp::BandSplit;

pub const BINS_PER_SECOND: u32 = 150;
pub const OVERVIEW_BINS: usize = 1200;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Waveforms {
    pub bins_per_second: u32,
    /// Interleaved low, mid, high per bin (150 bins/s).
    pub detail: Vec<u8>,
    /// Interleaved low, mid, high, `OVERVIEW_BINS` bins over the whole track.
    pub overview: Vec<u8>,
}

impl Waveforms {
    pub fn bins(&self) -> usize {
        self.detail.len() / 3
    }

    /// Engine/Swift contract bytes: u32 LE bins_per_second, then the detail bins.
    pub fn to_engine_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.detail.len());
        out.extend_from_slice(&self.bins_per_second.to_le_bytes());
        out.extend_from_slice(&self.detail);
        out
    }

    /// Level `k`: the detail max-pooled by 2^k (bins per second = 150 / 2^k).
    pub fn mip(&self, k: u32) -> Vec<u8> {
        pool(&self.detail, 1usize << k)
    }
}

fn pool(bins: &[u8], f: usize) -> Vec<u8> {
    if f <= 1 {
        return bins.to_vec();
    }
    let n = bins.len() / 3;
    let m = n.div_ceil(f);
    let mut out = vec![0u8; m * 3];
    for i in 0..n {
        let o = (i / f) * 3;
        for b in 0..3 {
            out[o + b] = out[o + b].max(bins[i * 3 + b]);
        }
    }
    out
}

/// Waveforms from mono audio at `fs`.
pub fn waveforms(mono: &[f32], fs: u32) -> Waveforms {
    let frames = mono.len();
    let bin = (fs as f64 / BINS_PER_SECOND as f64).max(1.0);
    let nbins = ((frames as f64) / bin).ceil() as usize;
    let mut peaks_all: Vec<[f32; 3]> = Vec::with_capacity(nbins);
    let mut split = BandSplit::new(fs as f64);
    let mut peaks = [0f32; 3];
    let mut next_edge = bin;
    let mut b = 0usize;
    for (f, &m) in mono.iter().enumerate() {
        let (l, mi, h) = split.split(m);
        peaks[0] = peaks[0].max(l.abs());
        peaks[1] = peaks[1].max(mi.abs());
        peaks[2] = peaks[2].max(h.abs());
        if (f + 1) as f64 >= next_edge || f + 1 == frames {
            peaks_all.push(peaks);
            peaks = [0.0; 3];
            b += 1;
            next_edge = bin * (b + 1) as f64;
        }
    }
    let q = |p: f32| (p.min(1.0) * 255.0).round() as u8;
    let detail: Vec<u8> = peaks_all.iter().flat_map(|p| [q(p[0]), q(p[1]), q(p[2])]).collect();
    let n = peaks_all.len();
    let mut overview = vec![0u8; OVERVIEW_BINS * 3];
    if n > 0 {
        for o in 0..OVERVIEW_BINS {
            let a = o * n / OVERVIEW_BINS;
            let z = ((o + 1) * n / OVERVIEW_BINS).max(a + 1).min(n);
            for c in 0..3 {
                overview[o * 3 + c] = (a..z).map(|i| detail[i * 3 + c]).max().unwrap_or(0);
            }
        }
    }
    Waveforms { bins_per_second: BINS_PER_SECOND, detail, overview }
}
