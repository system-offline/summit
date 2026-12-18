//! Tempo octave of the coarse beats, and the assembly of the final beat list: junction clean-up,
//! regularity repair, bar positions, tempo markers and confidence sections.

use serde::Serialize;

use super::dsp::{boxcar, butter_sos, medfilt, sosfiltfilt, Band};
use super::lattice::Seg;
use super::np;
use super::Params;

/// x2 / x0.5 when that is inside the BPM range and closer (log) to the library's centre.
pub fn octave_choice(bpm: f64, prm: &Params) -> f64 {
    let centre = 118.0;
    let mut best = 1.0;
    let mut bm: Option<f64> = None;
    for m in [1.0, 2.0, 0.5] {
        let b = bpm * m;
        if !(prm.bpm_min <= b && b <= prm.bpm_max) {
            continue;
        }
        let d = (b / centre).log2().abs();
        if bm.map_or(true, |v| d < v - if m != 1.0 { 0.15 } else { 0.0 }) {
            best = m;
            bm = Some(d);
        }
    }
    best
}

/// The bands of the halving evidence: kick, snare body, mids, highs (`None` = high-pass).
const HALVE_BANDS: [(f64, Option<f64>); 4] = [(30.0, Some(180.0)), (180.0, Some(800.0)), (800.0, Some(3000.0)), (3000.0, None)];

/// Attack strength in one band at each time: the 10 ms envelope's rise from 40 ms before to
/// 60 ms after.
fn band_rise(x: &[f32], sr: f64, lo: f64, hi: Option<f64>, times: &[f64]) -> Vec<f64> {
    let dec = if hi.is_some() { ((sr / 8000.0).floor() as usize).max(1) } else { 1 };
    let sos = match hi {
        Some(h) => butter_sos(2, Band::Pass(lo, h), sr),
        None => butter_sos(2, Band::High(lo), sr),
    };
    let srl = sr / dec as f64;
    let band: Vec<f32> = sosfiltfilt(&sos, x).iter().step_by(dec).map(|v| v.abs() as f32).collect();
    let env: Vec<f64> = boxcar(&band, (0.01 * srl) as usize | 1).iter().map(|&v| v as f64).collect();
    let ne = env.len() as i64;
    times
        .iter()
        .map(|&t| {
            let i = (t * srl) as i64;
            let a_ = (i - (0.04 * srl) as i64).max(0);
            let z_ = (ne - 1).min(i + (0.06 * srl) as i64);
            if 0 <= a_ && a_ < i && i < z_ {
                let hi = env[i as usize..z_ as usize].iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let lo = env[a_ as usize..=i as usize].iter().cloned().fold(f64::INFINITY, f64::min);
                (hi - lo).max(0.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// Keep every other coarse beat: ONE parity for the whole track. Which half: the one whose beats
/// carry the attacks, summed over four bands as contrasts (kick, snare body, mids, highs: no
/// single band is the beat on every track - a syncopated kick or bass puts the low band on the
/// off-beat). The beat count only restarts where the coarse beats skip or add one (an interval
/// far from its neighbours'); such a run takes the other parity only when its own evidence
/// clearly says so. `_cdb`: the coarse downbeats, no longer a vote (kept for the call shape).
pub fn halve_beats(x: &[f32], sr: f64, cb: &[f64], _cdb: &[f64], prm: &Params) -> Vec<f64> {
    let n = cb.len();
    let e: Vec<Vec<f64>> = HALVE_BANDS.iter().map(|&(lo, hi)| band_rise(x, sr, lo, hi, cb)).collect();
    // evidence for parity `par` (of the index) over beats [a_, z_): sum over bands of (on - off) / (on + off)
    let contrast = |a_: usize, z_: usize, par: usize| -> f64 {
        let mut c = 0.0;
        for eb in &e {
            let on: Vec<f64> = (a_..z_).filter(|k| k % 2 == par).map(|k| eb[k]).collect();
            let off: Vec<f64> = (a_..z_).filter(|k| k % 2 != par).map(|k| eb[k]).collect();
            let (s1, s0) = (np::sum(&on), np::sum(&off));
            if s1 + s0 > 0.0 {
                c += (s1 - s0) / (s1 + s0);
            }
        }
        c
    };
    let glob = (contrast(0, n, 1) > 0.0) as usize;
    // runs of beats without a skipped or extra beat
    let ibi: Vec<f64> = cb.windows(2).map(|w| w[1] - w[0]).collect();
    let med = if ibi.len() >= 9 { medfilt(&ibi, 9) } else { vec![np::median(&ibi); ibi.len()] };
    let mut cuts = vec![0usize];
    for i in 0..ibi.len() {
        let ratio = ibi[i] / med[i].max(1e-6);
        if ratio < 0.62 || ratio > 1.6 {
            cuts.push(i + 1);
        }
    }
    cuts.push(n);
    let mut out = Vec::with_capacity(n / 2 + 1);
    for w in cuts.windows(2) {
        let (a_, z_) = (w[0], w[1]);
        let mut par = glob;
        if z_ - a_ >= 16 && contrast(a_, z_, 1 - glob) > prm.halve_run_contrast {
            par = 1 - glob;
        }
        out.extend((a_..z_).filter(|k| k % 2 == par).map(|k| cb[k]));
    }
    out
}

/// The assembled beats (parallel arrays). `src` = segment index, or -1 for a dynamic beat.
#[derive(Clone, Debug, Default)]
pub struct Beats {
    pub t: Vec<f64>,
    pub sd: Vec<f64>,
    pub src: Vec<i64>,
    pub onset: Vec<f64>,
    pub conf: Vec<f64>,
    pub pulse: Vec<f64>,
}

impl Beats {
    pub fn push(&mut self, t: f64, sd: f64, src: i64, onset: f64, conf: f64, pulse: f64) {
        self.t.push(t);
        self.sd.push(sd);
        self.src.push(src);
        self.onset.push(onset);
        self.conf.push(conf);
        self.pulse.push(pulse);
    }

    fn select(&self, idx: &[usize]) -> Beats {
        Beats {
            t: idx.iter().map(|&i| self.t[i]).collect(),
            sd: idx.iter().map(|&i| self.sd[i]).collect(),
            src: idx.iter().map(|&i| self.src[i]).collect(),
            onset: idx.iter().map(|&i| self.onset[i]).collect(),
            conf: idx.iter().map(|&i| self.conf[i]).collect(),
            pulse: idx.iter().map(|&i| self.pulse[i]).collect(),
        }
    }

    pub fn sorted(&self) -> Beats {
        self.select(&np::argsort(&self.t))
    }

    /// Junction clean-up: two beats closer than half a local period -> drop the dynamic / earlier one.
    pub fn junction_cleanup(&self) -> Beats {
        let n = self.t.len();
        let mut keep = vec![true; n];
        for i in 1..n {
            if !keep[i - 1] {
                continue;
            }
            let w = &self.t[i.saturating_sub(6)..(i + 6).min(n)];
            let d: Vec<f64> = w.windows(2).map(|p| p[1] - p[0]).collect();
            let loc = np::median(&d);
            if self.t[i] - self.t[i - 1] < 0.5 * loc {
                let drop = if self.src[i] == -1 { i } else { i - 1 };
                keep[drop] = false;
            }
        }
        self.select(&(0..n).filter(|&i| keep[i]).collect::<Vec<_>>())
    }

    /// Regularity repair outside tight segments: an interval far from its neighbours' is a tracker
    /// slip (never a real beat) -> drop the weaker of two crowded beats, fill a double-length hole.
    pub fn regularity_repair(mut self) -> Beats {
        for _ in 0..3 {
            let n = self.t.len();
            let d: Vec<f64> = self.t.windows(2).map(|p| p[1] - p[0]).collect();
            if d.len() < 9 {
                break;
            }
            let med = medfilt(&d, 9);
            let mut drop = vec![false; n];
            let mut ins = Vec::new();
            for i in 0..d.len() {
                let ratio = d[i] / med[i].max(1e-6);
                if !(ratio < 0.62 || (ratio > 1.6 && ratio < 2.5)) {
                    continue;
                }
                if self.src[i] >= 0 && self.src[i + 1] >= 0 {
                    continue; // machine-tight on both sides: a real tempo step or phase jump
                }
                if ratio < 0.62 {
                    let j = if (self.conf[i] < self.conf[i + 1] && self.src[i] < 0) || self.src[i + 1] >= 0 { i } else { i + 1 };
                    if self.src[j] < 0 && !drop[j.saturating_sub(1)] {
                        drop[j] = true;
                    }
                } else {
                    ins.push(i);
                }
            }
            if !drop.iter().any(|&v| v) && ins.is_empty() {
                break;
            }
            let add: Vec<f64> = ins.iter().filter(|&&i| !(drop[i] || drop[i + 1])).map(|&i| 0.5 * (self.t[i] + self.t[i + 1])).collect();
            let mut b = self.select(&(0..n).filter(|&i| !drop[i]).collect::<Vec<_>>());
            for &t in &add {
                b.push(t, 15.0, -1, f64::NAN, 0.2, t);
            }
            self = b.sorted();
        }
        self
    }
}

fn nearest(beats: &[f64], d: f64) -> usize {
    let mut k = 0;
    let mut best = f64::INFINITY;
    for (i, &b) in beats.iter().enumerate() {
        let v = (b - d).abs();
        if v < best {
            best = v;
            k = i;
        }
    }
    k
}

/// Beats per bar and which beat index is a downbeat, by voting the coarse downbeats.
pub fn bar_phase(beats: &[f64], cb: &[f64], cdb: &[f64]) -> (i64, i64) {
    if cdb.len() < 2 || beats.is_empty() {
        return (4, 0);
    }
    let ib: Vec<i64> = cdb.iter().map(|&d| nearest(cb, d) as i64).collect();
    let mut counts = std::collections::BTreeMap::new();
    for g in ib.windows(2).map(|p| p[1] - p[0]).filter(|g| (2..=8).contains(g)) {
        *counts.entry(g).or_insert(0usize) += 1;
    }
    let mut bpb = 4;
    let mut top = 0;
    for (&g, &c) in &counts {
        if c > top {
            top = c;
            bpb = g;
        }
    }
    if !(3..=7).contains(&bpb) {
        bpb = 4;
    }
    let good: Vec<i64> = cdb.iter().map(|&d| (nearest(beats, d), d)).filter(|&(i, d)| (beats[i] - d).abs() < 0.1).map(|(i, _)| i as i64).collect();
    if good.is_empty() {
        return (bpb, 0);
    }
    let mut votes = vec![0.0; bpb as usize];
    for &i in &good {
        votes[(i % bpb) as usize] += 1.0;
    }
    // ties (a tracker that marks every half bar): the earliest regular coarse downbeat decides
    votes[(good[0] % bpb) as usize] *= 1.25;
    (bpb, np::argmax(&votes) as i64)
}

/// A tempo step or a phase jump can move the bar line: each tight segment with enough coarse
/// downbeats (and a clear majority) gets its own bar phase; other runs keep counting.
pub fn bar_phase_runs(beats: &[f64], in_bar: &[i64], src: &[i64], cdb: &[f64], bpb: i64) -> Vec<i64> {
    let mut out = in_bar.to_vec();
    let n = beats.len();
    if cdb.len() < 4 || n < 8 {
        return out;
    }
    let idx: Vec<usize> = cdb.iter().map(|&d| (nearest(beats, d), d)).filter(|&(i, d)| (beats[i] - d).abs() < 0.1).map(|(i, _)| i).collect();
    let mut i = 0;
    let mut shift = 0i64;
    while i < n {
        let mut j = i;
        while j < n && src[j] == src[i] {
            j += 1;
        }
        if src[i] >= 0 {
            let v: Vec<usize> = idx.iter().cloned().filter(|&k| k >= i && k < j).collect();
            if v.len() >= 4 {
                let mut votes = vec![0usize; bpb as usize];
                for &k in &v {
                    votes[(k - i) % bpb as usize] += 1;
                }
                let (mut ph, mut vmax) = (0usize, 0usize);
                for (k, &c) in votes.iter().enumerate() {
                    if c > vmax {
                        vmax = c;
                        ph = k;
                    }
                }
                if vmax as f64 >= 0.6 * v.len() as f64 {
                    for k in i..j {
                        out[k] = np::pymod((k - i) as i64 - ph as i64, bpb) + 1;
                    }
                    shift = np::pymod(out[j - 1] - in_bar[j - 1], bpb);
                    i = j;
                    continue;
                }
            }
        }
        for k in i..j {
            out[k] = np::pymod(in_bar[k] - 1 + shift, bpb) + 1;
        }
        i = j;
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct Marker {
    pub time: f64,
    pub bpm: f64,
    pub beat_in_bar: i64,
    pub tight: bool,
}

/// Summit tempo markers: one at the first beat of each run on a tight segment's lattice, one per
/// beat elsewhere (dynamic).
pub fn markers_from(beats: &[f64], in_bar: &[i64], src: &[i64], segs: &[Seg]) -> Vec<Marker> {
    let n = beats.len();
    let mut out = Vec::new();
    for i in 0..n {
        if src[i] >= 0 {
            if i > 0 && src[i - 1] == src[i] {
                continue;
            }
            out.push(Marker { time: beats[i], bpm: 60.0 / segs[src[i] as usize].p_beat, beat_in_bar: in_bar[i], tight: true });
        } else {
            let d = if i + 1 < n {
                beats[i + 1] - beats[i]
            } else if i > 0 {
                beats[i] - beats[i - 1]
            } else {
                f64::NAN
            };
            out.push(Marker { time: beats[i], bpm: 60.0 / d, beat_in_bar: in_bar[i], tight: false });
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct ConfidenceSection {
    pub t0: f64,
    pub t1: f64,
    /// "tight" | "hits" | "sparse" | "bridged"
    pub kind: &'static str,
    pub confidence: f64,
}

/// Confidence sections for the UI: runs of equal confidence class (tiny runs absorbed).
pub fn confidence_sections(beats: &[f64], src: &[i64], conf: &[f64]) -> Vec<ConfidenceSection> {
    let n = beats.len();
    let cls: Vec<u8> = (0..n).map(|i| if src[i] >= 0 { 3 } else if conf[i] >= 0.9 { 2 } else if conf[i] >= 0.5 { 1 } else { 0 }).collect();
    let names = ["bridged", "sparse", "hits", "tight"];
    let mut secs: Vec<ConfidenceSection> = Vec::new();
    let mut i0 = 0;
    for i in 1..=n {
        if i == n || cls[i] != cls[i0] {
            if !secs.is_empty() && i - i0 < 4 && cls[i0] != 0 {
                secs.last_mut().unwrap().t1 = beats[i - 1]; // absorb tiny runs
            } else {
                secs.push(ConfidenceSection { t0: beats[i0], t1: beats[i - 1], kind: names[cls[i0] as usize], confidence: np::mean(&conf[i0..i]) });
            }
            i0 = i;
        }
    }
    secs
}

/// Share of coarse inter-beat intervals more than 12 % off their running median.
pub fn coarse_unstable(cb: &[f64]) -> f64 {
    let ibi: Vec<f64> = cb.windows(2).map(|p| p[1] - p[0]).collect();
    let medl = if ibi.len() >= 9 { medfilt(&ibi, 9) } else { ibi.clone() };
    let bad = ibi.iter().zip(&medl).filter(|(&d, &m)| (d / m.max(1e-6) - 1.0).abs() > 0.12).count();
    bad as f64 / ibi.len() as f64
}
