//! Beat grids in the engine: static (one tempo) and dynamic (tempo markers or one marker per
//! beat), as fast beat-position ↔ frame lookups. Built off the audio thread; immutable after.
//!
//! A grid is a sorted list of beat times (frames at the engine rate) with linear interpolation
//! between beats and the edge tempos extrapolated before the first and after the last beat. A
//! static grid is the degenerate case of one beat and one period. Beat numbers count from the
//! grid's first listed beat (0) and run negative before it. Lookups are a binary search plus one
//! interpolation (no allocation): safe on the audio thread.
//!
//! The stored form is the core database's (`beatgrids`, perform/core/SCHEMA.md): rekordbox-style
//! tempo markers `{time, bpm, beat_in_bar, flags}`, which `GridSpec` carries as JSON. Markers
//! expand to beats exactly as `summit_analysis::BeatGrid::beats` does: marker i's beats run at
//! its tempo until a quarter period before marker i + 1.

use serde::{Deserialize, Serialize};

/// Which of a track's two grids a deck plays to (and syncs, loops, jumps and quantizes with).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridMode {
    /// One tempo for the whole track (the analysed constant grid, or the user's grid).
    #[default]
    Static,
    /// Follows the music: tempo markers or one marker per beat.
    Dynamic,
}

/// Marker flag: placed or moved by the user (SCHEMA.md bit 0).
pub const MARKER_USER: u8 = 1;
/// Marker flag: pinned to a transient (bit 1).
pub const MARKER_ANCHOR: u8 = 2;
/// Marker flag: low confidence from this marker to the next (bit 2; no clear hits, rubato, a
/// bridged drumless span). The UI greys those beats; sync corrects phase more gently there.
pub const MARKER_UNSURE: u8 = 4;

/// A tempo marker as stored (seconds, not ms: the JSON contract to the engine).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// Seconds of track time (decode timeline, DESIGN.md); a beat.
    pub time: f64,
    /// Tempo from this marker to the next.
    pub bpm: f64,
    /// 1-based position in the bar (1 = downbeat).
    #[serde(default = "one")]
    pub beat_in_bar: u8,
    #[serde(default)]
    pub flags: u8,
}
fn one() -> u8 {
    1
}
fn four() -> u8 {
    4
}

/// One grid as the app sends it (`Engine::set_grids`): a constant grid (`markers` empty: `bpm`
/// from the downbeat at `first_beat`) or tempo markers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridSpec {
    pub bpm: f64,
    /// Seconds: a downbeat (beat 1 of a bar) for constant grids.
    #[serde(default)]
    pub first_beat: f64,
    #[serde(default = "four")]
    pub beats_per_bar: u8,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// 0..1, from the analyzer.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// analyzed | analyzed_static | user | imported (for the "why" view only).
    #[serde(default)]
    pub source: Option<String>,
}

/// Both grids of a track and which one the deck starts on (`set_grids` JSON).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GridsSpec {
    #[serde(default, rename = "static")]
    pub static_: Option<GridSpec>,
    #[serde(default)]
    pub dynamic: Option<GridSpec>,
    /// The track's remembered choice, else the app's default. None = keep the deck's mode.
    #[serde(default)]
    pub mode: Option<GridMode>,
}

#[derive(Clone, Debug)]
pub struct Grid {
    /// Beat times, frames, strictly increasing, at least one.
    beats: Vec<f64>,
    /// Per beat: bits 0..3 = marker flags of the segment starting there (empty = all 0).
    flags: Vec<u8>,
    /// Per beat: 0-based position in the bar (empty = counted from `bar0`).
    in_bar: Vec<u8>,
    /// Frames per beat before the first / after the last listed beat.
    head: f64,
    tail: f64,
    bar0: u8,
    bpb: u8,
    sr: f64,
    /// Representative tempo (static: the tempo; dynamic: the median).
    pub bpm: f64,
    pub confidence: f32,
    /// More than one tempo.
    pub dynamic: bool,
    /// Beat-to-beat timing irregular (played music): sync smooths the follower's rate.
    pub live: bool,
}

impl Grid {
    /// Constant grid: `bpm`, a beat at `beat_s` seconds that is `beat_in_bar` (1 = downbeat).
    pub fn constant(bpm: f64, beat_s: f64, beat_in_bar: u8, beats_per_bar: u8, sr: u32) -> Grid {
        let p = 60.0 / bpm * sr as f64;
        let bpb = beats_per_bar.clamp(1, 16);
        Grid {
            beats: vec![beat_s * sr as f64],
            flags: Vec::new(),
            in_bar: Vec::new(),
            head: p,
            tail: p,
            bar0: (beat_in_bar.max(1) - 1) % bpb,
            bpb,
            sr: sr as f64,
            bpm,
            confidence: 1.0,
            dynamic: false,
            live: false,
        }
    }

    /// From explicit beat times (seconds, increasing), e.g. one marker per beat. `in_bar` 1-based
    /// per beat (or empty: the first beat is a downbeat); `flags` per beat (or empty).
    pub fn from_beats(times: &[f64], in_bar: &[u8], flags: &[u8], beats_per_bar: u8, sr: u32) -> Option<Grid> {
        let srf = sr as f64;
        let mut beats = Vec::with_capacity(times.len());
        let mut ib = Vec::with_capacity(times.len());
        let mut fl = Vec::with_capacity(times.len());
        let bpb = beats_per_bar.clamp(1, 16);
        for (i, &t) in times.iter().enumerate() {
            let f = t * srf;
            if !f.is_finite() || beats.last().is_some_and(|&l: &f64| f <= l + 1.0) {
                continue; // unsorted or duplicate beats are dropped
            }
            beats.push(f);
            ib.push(in_bar.get(i).map(|b| (b.max(&1) - 1) % bpb).unwrap_or(((beats.len() - 1) % bpb as usize) as u8));
            fl.push(flags.get(i).copied().unwrap_or(0));
        }
        if beats.is_empty() {
            return None;
        }
        let n = beats.len();
        let period = |i: usize| beats[i + 1] - beats[i];
        let (head, tail) = if n >= 2 { (period(0), period(n - 2)) } else { (0.5 * srf, 0.5 * srf) };
        let mut periods: Vec<f64> = (0..n.saturating_sub(1)).map(period).collect();
        periods.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = periods.get(periods.len() / 2).copied().unwrap_or(head);
        let dynamic = n >= 3 && periods.first().zip(periods.last()).is_some_and(|(a, b)| (b - a) > 1e-6 * med);
        // Live: the median |second difference| of beat times above 0.1 % of a beat (a ramp's
        // second difference is ~0, a tempo step is one spike; a drummer's is every beat).
        let live = n >= 8 && {
            let mut d2: Vec<f64> = (1..n - 1).map(|i| (beats[i + 1] - 2.0 * beats[i] + beats[i - 1]).abs()).collect();
            d2.sort_by(|a, b| a.partial_cmp(b).unwrap());
            d2[d2.len() / 2] > 1e-3 * med
        };
        let any_flags = fl.iter().any(|&f| f != 0);
        Some(Grid {
            beats,
            flags: if any_flags { fl } else { Vec::new() },
            in_bar: ib,
            head,
            tail,
            bar0: 0,
            bpb,
            sr: srf,
            bpm: 60.0 * srf / med,
            confidence: 1.0,
            dynamic,
            live,
        })
    }

    /// Expand tempo markers (seconds) the way `summit_analysis::BeatGrid::beats` does.
    pub fn from_markers(markers: &[Marker], beats_per_bar: u8, sr: u32) -> Option<Grid> {
        let mut ms: Vec<Marker> =
            markers.iter().copied().filter(|m| m.time.is_finite() && m.bpm.is_finite() && m.bpm > 1.0).collect();
        ms.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap());
        if ms.is_empty() {
            return None;
        }
        let bpb = beats_per_bar.clamp(1, 16) as i64;
        if ms.len() == 1 {
            let m = ms[0];
            let mut g = Grid::constant(m.bpm, m.time, m.beat_in_bar, bpb as u8, sr);
            if m.flags & MARKER_UNSURE != 0 {
                g.flags = vec![m.flags];
            }
            return Some(g);
        }
        let (mut times, mut in_bar, mut flags) = (Vec::new(), Vec::new(), Vec::new());
        for (i, m) in ms.iter().enumerate() {
            let p = 60.0 / m.bpm;
            let cut = if i + 1 < ms.len() { ms[i + 1].time - 0.25 * p } else { m.time + 0.5 * p };
            let mut k = 0i64;
            loop {
                let t = m.time + k as f64 * p;
                if (t >= cut && k > 0) || k > 1_000_000 {
                    break;
                }
                times.push(t);
                in_bar.push(((m.beat_in_bar.max(1) as i64 - 1 + k).rem_euclid(bpb) + 1) as u8);
                flags.push(m.flags);
                k += 1;
            }
        }
        let mut g = Grid::from_beats(&times, &in_bar, &flags, bpb as u8, sr)?;
        // The edges continue at the edge markers' tempos.
        g.head = 60.0 / ms[0].bpm * g.sr;
        g.tail = 60.0 / ms[ms.len() - 1].bpm * g.sr;
        g.dynamic = g.dynamic || ms.iter().any(|m| (m.bpm - ms[0].bpm).abs() > 1e-9) || (g.head - g.tail).abs() > 1e-6;
        Some(g)
    }

    pub fn from_spec(s: &GridSpec, sr: u32) -> Option<Grid> {
        let mut g = if s.markers.is_empty() {
            if !(s.bpm.is_finite() && s.bpm > 1.0) {
                return None;
            }
            Grid::constant(s.bpm, s.first_beat, 1, s.beats_per_bar, sr)
        } else {
            Grid::from_markers(&s.markers, s.beats_per_bar, sr)?
        };
        if s.bpm.is_finite() && s.bpm > 1.0 {
            g.bpm = s.bpm;
        }
        g.confidence = s.confidence.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        Some(g)
    }

    /// Least-squares constant fit of this grid's beats (a static grid for a dynamic one).
    pub fn constant_fit(&self) -> Grid {
        let n = self.beats.len();
        if n < 2 {
            let mut g = self.clone();
            g.dynamic = false;
            g.live = false;
            return g;
        }
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
        for (i, &b) in self.beats.iter().enumerate() {
            let x = i as f64;
            sx += x;
            sy += b;
            sxx += x * x;
            sxy += x * b;
        }
        let nf = n as f64;
        let slope = (nf * sxy - sx * sy) / (nf * sxx - sx * sx);
        let icpt = (sy - slope * sx) / nf;
        let bar0 = self.in_bar.first().copied().unwrap_or(self.bar0);
        let mut g = Grid::constant(60.0 * self.sr / slope, icpt / self.sr, bar0 + 1, self.bpb, self.sr as u32);
        g.confidence = self.confidence;
        g
    }

    pub fn sample_rate(&self) -> f64 {
        self.sr
    }
    pub fn beats_per_bar(&self) -> u8 {
        self.bpb
    }
    /// Number of listed beats (1 for a constant grid).
    pub fn len(&self) -> usize {
        self.beats.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Index i with beats[i] <= f < beats[i + 1], or None outside the listed span.
    #[inline]
    fn seg(&self, f: f64) -> Option<usize> {
        let n = self.beats.len();
        if n < 2 || f < self.beats[0] || f >= self.beats[n - 1] {
            return None;
        }
        Some(self.beats.partition_point(|&b| b <= f) - 1)
    }

    /// Fractional beat number at frame `f`.
    #[inline]
    pub fn beat_at(&self, f: f64) -> f64 {
        let n = self.beats.len();
        match self.seg(f) {
            Some(i) => i as f64 + (f - self.beats[i]) / (self.beats[i + 1] - self.beats[i]),
            None if f < self.beats[0] => (f - self.beats[0]) / self.head,
            None => (n - 1) as f64 + (f - self.beats[n - 1]) / self.tail,
        }
    }

    /// Frame of fractional beat number `b`.
    #[inline]
    pub fn frame_at(&self, b: f64) -> f64 {
        let n = self.beats.len();
        if b <= 0.0 {
            self.beats[0] + b * self.head
        } else if b >= (n - 1) as f64 {
            self.beats[n - 1] + (b - (n - 1) as f64) * self.tail
        } else {
            let i = b.floor() as usize;
            self.beats[i] + (b - i as f64) * (self.beats[i + 1] - self.beats[i])
        }
    }

    /// Length of the beat containing frame `f`, frames.
    #[inline]
    pub fn period_at(&self, f: f64) -> f64 {
        match self.seg(f) {
            Some(i) => self.beats[i + 1] - self.beats[i],
            None if f < self.beats[0] => self.head,
            None => self.tail,
        }
    }

    /// Local tempo at frame `f` (the beat it is in).
    pub fn bpm_at(&self, f: f64) -> f64 {
        60.0 * self.sr / self.period_at(f)
    }

    /// Tempo for displays: averaged over the bar around `f` (a drummer's per-beat scatter
    /// doesn't make the number flicker; a tempo step shows within a bar).
    pub fn display_bpm_at(&self, f: f64) -> f64 {
        if !self.dynamic {
            return self.bpm;
        }
        let b = self.beat_at(f);
        let half = self.bpb.max(1) as f64 / 2.0;
        60.0 * self.sr * 2.0 * half / (self.frame_at(b + half) - self.frame_at(b - half))
    }

    /// Phase within the beat, [0, 1).
    #[inline]
    pub fn phase(&self, f: f64) -> f64 {
        self.beat_at(f).rem_euclid(1.0)
    }

    /// Frame of the beat nearest to `f`.
    pub fn nearest_beat(&self, f: f64) -> f64 {
        self.frame_at(self.beat_at(f).round())
    }

    /// Frame `beats` (±, fractional) of this grid away from `f`.
    pub fn offset_by(&self, f: f64, beats: f64) -> f64 {
        self.frame_at(self.beat_at(f) + beats)
    }

    /// 1-based position in the bar of whole beat number `k`.
    pub fn in_bar(&self, k: i64) -> u8 {
        let n = self.beats.len() as i64;
        let bpb = self.bpb as i64;
        if self.in_bar.is_empty() {
            return ((self.bar0 as i64 + k).rem_euclid(bpb) + 1) as u8;
        }
        let (base, d) = if k < 0 { (0, k) } else if k >= n { (n - 1, k - (n - 1)) } else { (k, 0) };
        ((self.in_bar[base as usize] as i64 + d).rem_euclid(bpb) + 1) as u8
    }

    /// The beat containing `f` is in a low-confidence span.
    pub fn unsure_at(&self, f: f64) -> bool {
        if self.flags.is_empty() {
            return false;
        }
        let i = match self.seg(f) {
            Some(i) => i,
            None if f < self.beats[0] => 0,
            None => self.beats.len() - 1,
        };
        self.flags[i] & MARKER_UNSURE != 0
    }

    /// Beats in [from, to) seconds as (seconds, beat_in_bar, unsure): for displays.
    pub fn beats_between(&self, from_s: f64, to_s: f64) -> Vec<(f64, u8, bool)> {
        let (a, b) = (self.beat_at(from_s * self.sr).ceil() as i64, self.beat_at(to_s * self.sr).ceil() as i64);
        (a..b)
            .map(|k| {
                let f = self.frame_at(k as f64);
                (f / self.sr, self.in_bar(k), self.unsure_at(f))
            })
            .collect()
    }
}

/// A track's grids on a deck: the static one (always, when the track has a tempo) and the
/// dynamic one (when analysed). Immutable; replaced as a whole (`Msg::Grids`).
#[derive(Clone, Debug)]
pub struct GridSet {
    pub static_: Option<Grid>,
    pub dynamic: Option<Grid>,
    pub mode: Option<GridMode>,
}

impl GridSet {
    /// Build both grids. Without a static spec, a dynamic grid's least-squares constant fit
    /// stands in (a user's dynamic grid stays the user's in static mode too).
    pub fn from_spec(s: &GridsSpec, sr: u32) -> GridSet {
        let dynamic = s.dynamic.as_ref().and_then(|g| Grid::from_spec(g, sr));
        let static_ = s
            .static_
            .as_ref()
            .and_then(|g| Grid::from_spec(g, sr))
            .map(|g| if g.dynamic { g.constant_fit() } else { g })
            .or_else(|| dynamic.as_ref().map(|d| d.constant_fit()));
        GridSet { static_, dynamic, mode: s.mode }
    }

    pub fn from_json(json: &str, sr: u32) -> Result<GridSet, String> {
        let s: GridsSpec = serde_json::from_str(json).map_err(|e| format!("grids: {e}"))?;
        Ok(GridSet::from_spec(&s, sr))
    }

    /// The grid a deck in `mode` uses (falls back to the other one when missing).
    pub fn get(&self, mode: GridMode) -> Option<&Grid> {
        match mode {
            GridMode::Static => self.static_.as_ref().or(self.dynamic.as_ref()),
            GridMode::Dynamic => self.dynamic.as_ref().or(self.static_.as_ref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SR: u32 = 48000;

    #[test]
    fn constant_lookups() {
        let g = Grid::constant(120.0, 0.25, 1, 4, SR);
        assert!((g.beat_at(0.25 * 48000.0)).abs() < 1e-12);
        assert!((g.beat_at(0.75 * 48000.0) - 1.0).abs() < 1e-12);
        assert!((g.beat_at(0.0) + 0.5).abs() < 1e-12);
        assert!((g.frame_at(4.0) - 2.25 * 48000.0).abs() < 1e-9);
        assert_eq!(g.in_bar(0), 1);
        assert_eq!(g.in_bar(5), 2);
        assert_eq!(g.in_bar(-1), 4);
        assert!((g.bpm_at(1e6) - 120.0).abs() < 1e-9);
    }

    #[test]
    fn markers_expand_like_the_analyzer() {
        // 120 BPM from 0, a marker at 2.0 s to 130 BPM (beat 1 again), then ends.
        let m = [
            Marker { time: 0.0, bpm: 120.0, beat_in_bar: 1, flags: 0 },
            Marker { time: 2.0, bpm: 130.0, beat_in_bar: 1, flags: MARKER_UNSURE },
        ];
        let g = Grid::from_markers(&m, 4, SR).unwrap();
        assert!(g.dynamic);
        // 0, .5, 1, 1.5, then 2.0 (marker), then extrapolated at 130.
        assert!((g.frame_at(4.0) - 2.0 * 48000.0).abs() < 1e-6);
        assert!((g.frame_at(5.0) - (2.0 + 60.0 / 130.0) * 48000.0).abs() < 1e-6);
        assert!((g.beat_at(1.75 * 48000.0) - 3.5).abs() < 1e-9);
        assert_eq!(g.in_bar(4), 1);
        assert_eq!(g.in_bar(3), 4);
        assert!(g.unsure_at(2.1 * 48000.0) && !g.unsure_at(1.0 * 48000.0));
        // Round trip.
        for k in 0..200 {
            let b = k as f64 * 0.137 - 3.0;
            assert!((g.beat_at(g.frame_at(b)) - b).abs() < 1e-9, "{b}");
        }
    }

    #[test]
    fn per_beat_grid_and_fit() {
        let times: Vec<f64> = (0..64).map(|i| 0.1 + i as f64 * 0.5 + if i % 2 == 0 { 0.004 } else { -0.004 }).collect();
        let g = Grid::from_beats(&times, &[], &[], 4, SR).unwrap();
        assert!(g.dynamic && g.live);
        for (i, t) in times.iter().enumerate() {
            assert!((g.frame_at(i as f64) - t * 48000.0).abs() < 1e-6);
        }
        let s = g.constant_fit();
        assert!(!s.dynamic && (s.bpm - 120.0).abs() < 0.01, "{}", s.bpm);
        let ramp: Vec<f64> = {
            let mut t = 0.0;
            (0..64).map(|i| { let x = t; t += 60.0 / (120.0 + i as f64 * 0.1); x }).collect()
        };
        let r = Grid::from_beats(&ramp, &[], &[], 4, SR).unwrap();
        assert!(r.dynamic && !r.live);
    }

    #[test]
    fn spec_json() {
        let j = r#"{"static":{"bpm":128,"first_beat":0.1},"dynamic":{"bpm":128,"markers":[{"time":0.1,"bpm":128},{"time":10.1,"bpm":129}]},"mode":"dynamic"}"#;
        let s = GridSet::from_json(j, SR).unwrap();
        assert_eq!(s.mode, Some(GridMode::Dynamic));
        assert!(!s.get(GridMode::Static).unwrap().dynamic);
        assert!(s.get(GridMode::Dynamic).unwrap().dynamic);
    }
}
