//! Beatgrids and hand edits.
//!
//! A grid is a list of tempo markers, rekordbox-style: each marker is a beat at `time` with a tempo
//! that holds until the next marker, and its position in the bar (`beat_in_bar`, 1 = downbeat). A
//! constant grid has one marker. This maps 1:1 to rekordbox XML `<TEMPO Inizio Bpm Metro Battito>`.
//!
//! Hand edits are pure functions `(&BeatGrid, …) -> BeatGrid`; every edit marks the result
//! `source = User`. `locked` grids are never replaced by re-analysis (`merge_reanalysis`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GridSource {
    #[default]
    Analyzed,
    /// Edited by hand (any edit below), or imported from rekordbox.
    User,
    Imported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoMarker {
    /// Seconds of track time; a beat.
    pub time: f64,
    pub bpm: f64,
    /// Position of this beat in its bar, 1..=beats_per_bar (1 = downbeat).
    pub beat_in_bar: u8,
    /// Marker flags, the database's bits ([`FLAG_USER`], [`FLAG_ANCHOR`], [`FLAG_UNSURE`]); they
    /// hold from this marker to the next, like the tempo.
    #[serde(default)]
    pub flags: u8,
}

/// Marker flag: placed or moved by the user (`summit_core::library::MARKER_USER`).
pub const FLAG_USER: u8 = 1;
/// Marker flag: pinned to a transient (`MARKER_ANCHOR`).
pub const FLAG_ANCHOR: u8 = 2;
/// Marker flag: low confidence from this marker to the next (`MARKER_UNSURE`).
pub const FLAG_UNSURE: u8 = 4;

/// How far (seconds) a marker may sit from the previous marker's lattice and still be merged into
/// it as redundant (same tempo, same flags, same bar position).
const MERGE_TOLERANCE_S: f64 = 1e-4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    /// Main tempo (constant grid: the tempo; dynamic: the duration-weighted median).
    pub bpm: f64,
    /// At least one, sorted by time.
    pub markers: Vec<TempoMarker>,
    pub dynamic: bool,
    /// Seconds: the first downbeat at or after 0.
    pub first_downbeat: f64,
    pub beats_per_bar: u32,
    /// 0..1 (how clearly the onsets sit on the grid).
    pub confidence: f32,
    pub source: GridSource,
    /// Re-analysis never replaces a locked grid.
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    pub time: f64,
    /// Running beat number from the first beat at/after 0 (0-based).
    pub index: usize,
    /// 1..=beats_per_bar.
    pub in_bar: u8,
    pub bpm: f64,
}

impl BeatGrid {
    /// A constant grid with a beat at `beat_time` that is `beat_in_bar` (1 = downbeat).
    pub fn constant(bpm: f64, beat_time: f64, beat_in_bar: u8) -> BeatGrid {
        let mut g = BeatGrid {
            bpm,
            markers: vec![TempoMarker { time: beat_time, bpm, beat_in_bar: beat_in_bar.clamp(1, 4), flags: 0 }],
            dynamic: false,
            first_downbeat: 0.0,
            beats_per_bar: 4,
            confidence: 1.0,
            source: GridSource::User,
            locked: false,
        };
        g.normalize();
        g
    }

    fn bpb(&self) -> i64 {
        self.beats_per_bar.max(1) as i64
    }

    /// Re-establish the invariants after an edit: sorted markers, first marker moved back to the
    /// earliest beat ≥ 0, merged duplicates, `first_downbeat`, `bpm`, `dynamic`.
    ///
    /// The merge removes markers an edit made redundant (a marker that continues the previous
    /// one: same tempo, same anchor/unsure flags, same bar position, on its lattice within 0.1 ms), so no beat
    /// moves by more than that and no flag is lost.
    pub fn normalize(&mut self) {
        self.normalize_markers(true);
    }

    /// [`normalize`](Self::normalize) without the merge: every marker of a stored row stays where
    /// it is (the per-beat rows of analysed grids, with their flags).
    pub fn normalize_keep_markers(&mut self) {
        self.normalize_markers(false);
    }

    fn normalize_markers(&mut self, merge: bool) {
        let bpb = self.bpb();
        self.markers.retain(|m| m.bpm.is_finite() && m.bpm > 1.0 && m.time.is_finite());
        if self.markers.is_empty() {
            self.markers.push(TempoMarker { time: 0.0, bpm: if self.bpm > 1.0 { self.bpm } else { 120.0 }, beat_in_bar: 1, flags: 0 });
        }
        self.markers.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap());
        self.markers.dedup_by(|b, a| (b.time - a.time).abs() < 1e-4);
        // drop markers before 0 except the last one, then move it to the first beat ≥ 0
        while self.markers.len() > 1 && self.markers[1].time <= 0.0 {
            self.markers.remove(0);
        }
        let m = &mut self.markers[0];
        let p = 60.0 / m.bpm;
        let k = if m.time < 0.0 { (-m.time / p - 1e-9).ceil() } else { -(m.time / p + 1e-9).floor() };
        if k != 0.0 {
            let k = k as i64;
            m.time += k as f64 * p;
            m.beat_in_bar = ((m.beat_in_bar as i64 - 1 + k).rem_euclid(bpb) + 1) as u8;
        }
        // merge markers that continue the previous tempo exactly
        let mut out: Vec<TempoMarker> = Vec::with_capacity(self.markers.len());
        for m in self.markers.drain(..) {
            if let (true, Some(last)) = (merge, out.last()) {
                let k = ((m.time - last.time) * last.bpm / 60.0).round();
                let on = (last.time + k * 60.0 / last.bpm - m.time).abs() < MERGE_TOLERANCE_S;
                let pos = ((last.beat_in_bar as i64 - 1 + k as i64).rem_euclid(bpb) + 1) as u8;
                if (last.bpm - m.bpm).abs() < 1e-6 && on && pos == m.beat_in_bar && (last.flags ^ m.flags) & !FLAG_USER == 0 {
                    continue;
                }
            }
            out.push(m);
        }
        self.markers = out;
        self.dynamic = self.markers.len() > 1;
        if !self.dynamic {
            self.bpm = self.markers[0].bpm;
        }
        self.first_downbeat = self.beats_until(f64::INFINITY, 64).into_iter().find(|b| b.in_bar == 1).map(|b| b.time).unwrap_or(self.markers[0].time);
    }

    /// All beats in [0, duration).
    pub fn beats(&self, duration: f64) -> Vec<Beat> {
        self.beats_until(duration, usize::MAX)
    }

    fn beats_until(&self, duration: f64, max: usize) -> Vec<Beat> {
        let bpb = self.bpb();
        let mut out = vec![];
        for (i, m) in self.markers.iter().enumerate() {
            let p = 60.0 / m.bpm;
            // a beat within a quarter period of the next marker belongs to that marker
            let cut = if i + 1 < self.markers.len() { self.markers[i + 1].time - 0.25 * p } else { f64::INFINITY };
            let mut k = 0i64;
            loop {
                let t = m.time + k as f64 * p;
                if t >= cut || t >= duration || out.len() >= max {
                    break;
                }
                if t >= 0.0 {
                    let in_bar = ((m.beat_in_bar as i64 - 1 + k).rem_euclid(bpb) + 1) as u8;
                    out.push(Beat { time: t, index: out.len(), in_bar, bpm: m.bpm });
                }
                k += 1;
            }
            if out.len() >= max {
                break;
            }
        }
        out
    }

    /// Index of the marker in force at `t`.
    pub fn marker_at(&self, t: f64) -> usize {
        self.markers.iter().rposition(|m| m.time <= t).unwrap_or(0)
    }

    /// Fractional beat position at `t` within its marker's segment, relative to that marker.
    fn local(&self, t: f64) -> (usize, f64) {
        let i = self.marker_at(t);
        let m = &self.markers[i];
        (i, (t - m.time) * m.bpm / 60.0)
    }

    /// Time of the beat nearest to `t`.
    pub fn nearest_beat(&self, t: f64) -> f64 {
        let (i, x) = self.local(t);
        let m = &self.markers[i];
        let t1 = m.time + x.round() * 60.0 / m.bpm;
        // the next marker may be closer
        match self.markers.get(i + 1) {
            Some(n) if (n.time - t).abs() < (t1 - t).abs() => n.time,
            _ => t1,
        }
    }

    /// Snap `t` to the grid at a fraction of a beat (`division` 1 = beat, 2 = half beat, 0.25 = bar).
    pub fn snap(&self, t: f64, division: f64) -> f64 {
        let (i, x) = self.local(t);
        let m = &self.markers[i];
        if division < 1.0 {
            // bars (division 1/bpb) etc.: snap to multiples of 1/division beats from a downbeat
            let span = (1.0 / division).round().max(1.0);
            let off = ((1 - m.beat_in_bar as i64).rem_euclid(self.bpb())) as f64; // beats to the first downbeat
            let k = ((x - off) / span).round();
            return m.time + (off + k * span) * 60.0 / m.bpm;
        }
        m.time + (x * division).round() / division * 60.0 / m.bpm
    }

    /// Local tempo at `t`.
    pub fn bpm_at(&self, t: f64) -> f64 {
        self.markers[self.marker_at(t)].bpm
    }

    fn edited(mut self) -> BeatGrid {
        self.source = GridSource::User;
        self.normalize();
        self
    }
}

// ------------------------------------------------------------------ edits (pure)

/// Set the tempo of the segment in force at `anchor` (constant grid: the whole grid), keeping the
/// beat nearest `anchor` where it is. A grid that follows the beats one by one (a live or drifting song: most
/// markers less than a bar apart) has no such segment: the whole song gets the tempo.
pub fn grid_set_bpm(g: &BeatGrid, bpm: f64, anchor: f64) -> BeatGrid {
    if !(bpm.is_finite() && bpm > 1.0) {
        return g.clone();
    }
    let short = g.markers.windows(2).filter(|w| (w[1].time - w[0].time) * w[0].bpm / 60.0 < g.bpb() as f64 - 0.5).count();
    if g.markers.len() > 2 && short * 2 > g.markers.len() - 1 {
        let (i, x) = g.local(anchor);
        let m = &g.markers[i];
        let in_bar = ((m.beat_in_bar as i64 - 1 + x.round() as i64).rem_euclid(g.bpb()) + 1) as u8;
        let mut out = g.clone();
        out.markers = vec![TempoMarker { time: m.time + x.round() * 60.0 / m.bpm, bpm, beat_in_bar: in_bar, flags: 0 }];
        out.bpm = bpm;
        return out.edited();
    }
    let mut out = g.clone();
    let i = g.marker_at(anchor);
    let m = &g.markers[i];
    let p_old = 60.0 / m.bpm;
    let k = ((anchor - m.time) / p_old).round();
    let pivot = m.time + k * p_old;
    let p_new = 60.0 / bpm;
    let om = &mut out.markers[i];
    om.time = pivot - k * p_new;
    om.bpm = bpm;
    if out.markers.len() == 1 {
        out.bpm = bpm;
    }
    out.edited()
}

/// Halve the tempo: keep every other beat, so that the first downbeat stays a downbeat.
pub fn grid_halve(g: &BeatGrid) -> BeatGrid {
    let mut out = g.clone();
    let bpb = g.bpb();
    let beats = g.beats(g.markers.last().map(|m| m.time).unwrap_or(0.0).max(g.first_downbeat) + 1.0);
    let index_of = |t: f64| -> i64 { beats.iter().position(|b| (b.time - t).abs() < 1e-6).unwrap_or(0) as i64 };
    let fd = index_of(g.first_downbeat);
    for m in out.markers.iter_mut() {
        let mut d = index_of(m.time) - fd;
        if d.rem_euclid(2) == 1 {
            m.time += 60.0 / m.bpm;
            d += 1;
        }
        m.bpm /= 2.0;
        m.beat_in_bar = ((d / 2).rem_euclid(bpb) + 1) as u8;
    }
    out.bpm /= 2.0;
    out.edited()
}

/// Double the tempo (add a beat between every two).
pub fn grid_double(g: &BeatGrid) -> BeatGrid {
    let mut out = g.clone();
    let bpb = g.bpb();
    for m in out.markers.iter_mut() {
        let pos0 = (m.beat_in_bar as i64 - 1).rem_euclid(bpb);
        m.bpm *= 2.0;
        m.beat_in_bar = ((pos0 * 2).rem_euclid(bpb) + 1) as u8;
    }
    out.bpm *= 2.0;
    out.edited()
}

/// Nudge the whole grid by `seconds` (+ = later).
pub fn grid_shift(g: &BeatGrid, seconds: f64) -> BeatGrid {
    let mut out = g.clone();
    for m in out.markers.iter_mut() {
        m.time += seconds;
    }
    out.edited()
}

/// Make `t` a downbeat: the grid (the segment in force at `t`, and everything after it) shifts so
/// the nearest beat lands exactly on `t`, and that beat becomes beat 1 of its bar.
pub fn grid_set_downbeat(g: &BeatGrid, t: f64) -> BeatGrid {
    let mut out = g.clone();
    let i = g.marker_at(t);
    let near = g.nearest_beat(t);
    let shift = t - near;
    let bpb = g.bpb();
    for m in out.markers.iter_mut().skip(i) {
        m.time += shift;
    }
    // relabel bar positions so the beat at `t` is 1, keeping later markers consistent
    let relabel_from = i;
    let beats = out.beats(f64::INFINITY.min(t + 1.0));
    let cur = beats.iter().min_by(|a, b| (a.time - t).abs().partial_cmp(&(b.time - t).abs()).unwrap()).map(|b| b.in_bar).unwrap_or(1);
    let delta = (1 - cur as i64).rem_euclid(bpb);
    for m in out.markers.iter_mut().skip(relabel_from) {
        m.beat_in_bar = ((m.beat_in_bar as i64 - 1 + delta).rem_euclid(bpb) + 1) as u8;
    }
    out.edited()
}

/// Relabel only (no shift): the beat nearest `t` becomes the downbeat.
pub fn grid_relabel_downbeat(g: &BeatGrid, t: f64) -> BeatGrid {
    let beats = g.beats(t + 60.0);
    let Some(b) = beats.iter().min_by(|a, b| (a.time - t).abs().partial_cmp(&(b.time - t).abs()).unwrap()) else {
        return g.clone();
    };
    let delta = (1 - b.in_bar as i64).rem_euclid(g.bpb());
    let mut out = g.clone();
    for m in out.markers.iter_mut() {
        m.beat_in_bar = ((m.beat_in_bar as i64 - 1 + delta).rem_euclid(g.bpb()) + 1) as u8;
    }
    out.edited()
}

/// Add a tempo marker at `t` (snapped to the nearest beat when `snap`), with `bpm` (default: the
/// tempo in force there). Its bar position continues the grid.
pub fn grid_add_marker(g: &BeatGrid, t: f64, bpm: Option<f64>, snap: bool) -> BeatGrid {
    let at = if snap { g.nearest_beat(t) } else { t };
    let i = g.marker_at(at);
    let m = &g.markers[i];
    let k = ((at - m.time) * m.bpm / 60.0).round() as i64;
    let in_bar = ((m.beat_in_bar as i64 - 1 + k).rem_euclid(g.bpb()) + 1) as u8;
    let mut out = g.clone();
    out.markers.push(TempoMarker { time: at, bpm: bpm.filter(|b| b.is_finite() && *b > 1.0).unwrap_or(m.bpm), beat_in_bar: in_bar, flags: FLAG_USER });
    out.dynamic = true;
    out.edited()
}

/// Move marker `idx` to `t` (it can't pass its neighbours).
pub fn grid_move_marker(g: &BeatGrid, idx: usize, t: f64) -> BeatGrid {
    if idx >= g.markers.len() {
        return g.clone();
    }
    let lo = if idx > 0 { g.markers[idx - 1].time + 1e-3 } else { f64::NEG_INFINITY };
    let hi = g.markers.get(idx + 1).map(|m| m.time - 1e-3).unwrap_or(f64::INFINITY);
    let mut out = g.clone();
    out.markers[idx].time = t.clamp(lo, hi);
    // a moved marker is the user's: no longer pinned to a transient or unsure
    out.markers[idx].flags = FLAG_USER;
    out.edited()
}

/// Set marker `idx`'s tempo.
pub fn grid_set_marker_bpm(g: &BeatGrid, idx: usize, bpm: f64) -> BeatGrid {
    if idx >= g.markers.len() || !(bpm.is_finite() && bpm > 1.0) {
        return g.clone();
    }
    let mut out = g.clone();
    out.markers[idx].bpm = bpm;
    out.edited()
}

/// Remove marker `idx` (the previous marker's tempo carries on). The last remaining marker stays.
pub fn grid_remove_marker(g: &BeatGrid, idx: usize) -> BeatGrid {
    if idx >= g.markers.len() || g.markers.len() == 1 {
        return g.clone();
    }
    let mut out = g.clone();
    out.markers.remove(idx);
    out.edited()
}

/// Turn a dynamic grid into a constant one at its main tempo, anchored on its first downbeat.
pub fn grid_make_constant(g: &BeatGrid) -> BeatGrid {
    BeatGrid { locked: g.locked, ..BeatGrid::constant(g.bpm, g.first_downbeat, 1) }
}

pub fn grid_set_locked(g: &BeatGrid, locked: bool) -> BeatGrid {
    BeatGrid { locked, ..g.clone() }
}

/// Tempo from tap times (seconds, ≥ 3 taps): least-squares slope over the taps, after dropping
/// taps that miss their slot by more than a third of a beat. `None` when too few or too irregular.
pub fn tap_tempo(times: &[f64]) -> Option<f64> {
    let mut t: Vec<f64> = times.iter().copied().filter(|x| x.is_finite()).collect();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if t.len() < 3 {
        return None;
    }
    // keep the most recent run (a gap > 2 s starts a new run)
    if let Some(cut) = t.windows(2).rposition(|w| w[1] - w[0] > 2.0) {
        t.drain(..=cut);
    }
    if t.len() < 3 {
        return None;
    }
    let mut d: Vec<f64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = d[d.len() / 2];
    if med <= 0.0 {
        return None;
    }
    // beat numbers by rounding to the median interval (tolerates a skipped tap)
    let pts: Vec<(f64, f64)> = t.iter().map(|&x| (((x - t[0]) / med).round(), x)).collect();
    let fit = |p: &[(f64, f64)]| -> (f64, f64) {
        let n = p.len() as f64;
        let mx = p.iter().map(|q| q.0).sum::<f64>() / n;
        let my = p.iter().map(|q| q.1).sum::<f64>() / n;
        let sxy: f64 = p.iter().map(|q| (q.0 - mx) * (q.1 - my)).sum();
        let sxx: f64 = p.iter().map(|q| (q.0 - mx).powi(2)).sum();
        let s = if sxx > 0.0 { sxy / sxx } else { med };
        (my - s * mx, s)
    };
    let (a, s) = fit(&pts);
    let kept: Vec<(f64, f64)> = pts.iter().copied().filter(|q| (a + s * q.0 - q.1).abs() < s / 3.0).collect();
    if kept.len() < 3 {
        return None;
    }
    let (_, s) = fit(&kept);
    let bpm = 60.0 / s;
    (bpm.is_finite() && bpm > 20.0 && bpm < 400.0).then_some(bpm)
}

/// Round a BPM to a step (0.01 for display/export, 1.0 / 0.5 for "snap to whole").
pub fn snap_bpm(bpm: f64, step: f64) -> f64 {
    if step <= 0.0 {
        bpm
    } else {
        (bpm / step).round() * step
    }
}

/// What to store after re-analysing a track: a locked grid, or one edited by hand/imported, wins
/// over the fresh analysis (the fresh one is still returned for "revert to analysed").
pub fn merge_reanalysis(stored: Option<&BeatGrid>, fresh: BeatGrid) -> BeatGrid {
    match stored {
        Some(s) if s.locked || s.source != GridSource::Analyzed => s.clone(),
        _ => fresh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(g: &BeatGrid, d: f64) -> Vec<f64> {
        g.beats(d).iter().map(|b| b.time).collect()
    }

    #[test]
    fn constant_grid_normalizes_to_first_beat() {
        let g = BeatGrid::constant(120.0, 10.25, 3);
        assert!((g.markers[0].time - 0.25).abs() < 1e-9);
        // 10.25 is beat 3; 20 beats earlier (0.25) is also beat 3 (20 % 4 == 0)
        assert_eq!(g.markers[0].beat_in_bar, 3);
        assert!((g.first_downbeat - 1.25).abs() < 1e-9);
        let b = g.beats(3.0);
        assert_eq!(b.len(), 6);
        assert_eq!(b[2].in_bar, 1);
    }

    #[test]
    fn set_bpm_keeps_anchor_beat() {
        let g = BeatGrid::constant(120.0, 0.1, 1);
        let h = grid_set_bpm(&g, 125.0, 30.1);
        assert_eq!(h.source, GridSource::User);
        assert!(times(&h, 60.0).iter().any(|t| (t - 30.1).abs() < 1e-6));
        assert_eq!(h.bpm, 125.0);
    }

    /// A grid with a marker on every beat (a live song): a typed BPM is the song's, not one beat's.
    #[test]
    fn set_bpm_on_a_drifting_grid_sets_the_whole_song() {
        let mut g = BeatGrid::constant(120.0, 0.0, 1);
        let mut t = 0.0;
        g.markers = (0..64)
            .map(|k| {
                let bpm = 120.0 + (k % 5) as f64 * 0.3;
                let m = TempoMarker { time: t, bpm, beat_in_bar: (k % 4 + 1) as u8, flags: 0 };
                t += 60.0 / bpm;
                m
            })
            .collect();
        g.normalize();
        let at = g.markers[17].time;
        let h = grid_set_bpm(&g, 121.0, at + 0.01);
        assert_eq!((h.markers.len(), h.dynamic, h.bpm), (1, false, 121.0));
        let b = h.beats(60.0);
        let near = b.iter().find(|b| (b.time - at).abs() < 1e-6).expect("the beat at the playhead stays");
        assert_eq!(near.in_bar, 2);
        // Sections of many bars keep their own tempo.
        let s = grid_add_marker(&grid_add_marker(&BeatGrid::constant(120.0, 0.0, 1), 20.0, Some(125.0), true), 60.0, Some(130.0), true);
        let h = grid_set_bpm(&s, 126.0, 40.0);
        assert_eq!(h.markers.iter().map(|m| m.bpm).collect::<Vec<_>>(), vec![120.0, 126.0, 130.0]);
    }

    #[test]
    fn halve_and_double_round_trip() {
        let g = BeatGrid::constant(128.0, 0.2, 2);
        let h = grid_halve(&g);
        assert_eq!(h.bpm, 64.0);
        // downbeats are kept
        assert!((h.first_downbeat - g.first_downbeat).abs() < 1e-9);
        let d = grid_double(&h);
        assert_eq!(d.bpm, 128.0);
        // every downbeat of the halved grid is still a downbeat
        let db: Vec<f64> = d.beats(30.0).iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
        for b in h.beats(30.0).iter().filter(|b| b.in_bar == 1) {
            assert!(db.iter().any(|t| (t - b.time).abs() < 1e-6));
        }
    }

    #[test]
    fn shift_and_downbeat() {
        let g = BeatGrid::constant(120.0, 0.0, 1);
        let s = grid_shift(&g, 0.01);
        assert!((s.markers[0].time - 0.01).abs() < 1e-9);
        let d = grid_set_downbeat(&g, 2.52);
        assert!(times(&d, 10.0).iter().any(|t| (t - 2.52).abs() < 1e-9));
        let b = d.beats(10.0);
        let at = b.iter().find(|b| (b.time - 2.52).abs() < 1e-9).unwrap();
        assert_eq!(at.in_bar, 1);
        let r = grid_relabel_downbeat(&g, 1.5);
        assert!((r.first_downbeat - 1.5).abs() < 1e-9);
    }

    #[test]
    fn markers_add_move_remove() {
        let g = BeatGrid::constant(120.0, 0.0, 1);
        let a = grid_add_marker(&g, 10.02, Some(122.0), true);
        assert!(a.dynamic);
        assert_eq!(a.markers.len(), 2);
        assert!((a.markers[1].time - 10.0).abs() < 1e-9);
        assert_eq!(a.markers[1].beat_in_bar, 1); // beat 20
        let bs = a.beats(12.0);
        assert!(bs.iter().any(|b| (b.time - (10.0 + 60.0 / 122.0)).abs() < 1e-9));
        let m = grid_move_marker(&a, 1, 11.0);
        assert!((m.markers[1].time - 11.0).abs() < 1e-9);
        let r = grid_remove_marker(&a, 1);
        assert!(!r.dynamic);
        assert_eq!(r.markers.len(), 1);
        assert_eq!(grid_remove_marker(&r, 0).markers.len(), 1);
    }

    #[test]
    fn tap_tempo_works() {
        let taps: Vec<f64> = (0..8).map(|i| 1.0 + i as f64 * 0.5 + if i % 2 == 0 { 0.01 } else { -0.01 }).collect();
        let b = tap_tempo(&taps).unwrap();
        assert!((b - 120.0).abs() < 1.0, "{b}");
        assert!(tap_tempo(&[1.0, 1.5]).is_none());
        // a skipped tap is tolerated
        let b = tap_tempo(&[0.0, 0.5, 1.0, 2.0, 2.5]).unwrap();
        assert!((b - 120.0).abs() < 0.01);
    }

    #[test]
    fn lock_survives_reanalysis() {
        let user = grid_set_locked(&BeatGrid::constant(100.0, 0.0, 1), true);
        let fresh = BeatGrid { source: GridSource::Analyzed, ..BeatGrid::constant(128.0, 0.0, 1) };
        assert_eq!(merge_reanalysis(Some(&user), fresh.clone()).bpm, 100.0);
        let analysed = BeatGrid { source: GridSource::Analyzed, ..BeatGrid::constant(90.0, 0.0, 1) };
        assert_eq!(merge_reanalysis(Some(&analysed), fresh.clone()).bpm, 128.0);
        assert_eq!(merge_reanalysis(None, fresh).bpm, 128.0);
    }

    #[test]
    fn snapping() {
        let g = BeatGrid::constant(120.0, 0.0, 1);
        assert!((g.snap(1.1, 1.0) - 1.0).abs() < 1e-9);
        assert!((g.snap(1.2, 2.0) - 1.25).abs() < 1e-9);
        assert!((g.snap(1.4, 0.25) - 2.0).abs() < 1e-9);
        assert_eq!(snap_bpm(127.996, 0.01), 128.0);
    }
}
