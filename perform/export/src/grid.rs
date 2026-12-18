//! Beat grids in Pioneer time: every beat (for ANLZ `PQTZ`) and tempo sections (for XML `TEMPO`).

use summit_core::library::Beatgrid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// Pioneer time, ms.
    pub ms: f64,
    /// 1-based position in the bar.
    pub beat_in_bar: u8,
    pub bpm: f64,
}

/// A run of beats at one tempo (`TEMPO` in rekordbox XML): starts on a beat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    pub ms: f64,
    pub bpm: f64,
    pub beat_in_bar: u8,
}

fn bib(k: i64, bpb: i64) -> u8 {
    (k.rem_euclid(bpb) + 1) as u8
}

/// Tempo sections of a grid, shifted by `offset_ms` (Summit → Pioneer), starting at the earliest beat ≥ 0.
pub fn sections(g: &Beatgrid, offset_ms: f64) -> Vec<Section> {
    let bpb = g.beats_per_bar.clamp(1, 16);
    if g.markers.is_empty() {
        if g.bpm <= 0.0 {
            return vec![];
        }
        let p = 60_000.0 / g.bpm;
        let first = g.first_beat_ms + offset_ms;
        // Beats before the first downbeat still belong to the grid; start at the earliest one at or after 0.
        let k = (first / p).floor() as i64;
        let t = first - k as f64 * p;
        return vec![Section { ms: t, bpm: g.bpm, beat_in_bar: bib(-k, bpb) }];
    }
    let mut m = g.markers.clone();
    m.sort_by(|a, b| a.position_ms.total_cmp(&b.position_ms));
    let mut out = vec![];
    for (i, x) in m.iter().enumerate() {
        let bpm = x.bpm as f64;
        if bpm <= 0.0 {
            continue;
        }
        let mut ms = x.position_ms + offset_ms;
        let mut b = x.beat_in_bar.max(1) as i64 - 1;
        if i == 0 {
            // Extend the first tempo back to the track start.
            let p = 60_000.0 / bpm;
            let k = (ms / p).floor() as i64;
            ms -= k as f64 * p;
            b -= k;
        }
        out.push(Section { ms, bpm, beat_in_bar: bib(b, bpb) });
    }
    out
}

/// Every beat from the start to `duration_ms` (Pioneer time).
pub fn beats(g: &Beatgrid, offset_ms: f64, duration_ms: f64) -> Vec<Beat> {
    let bpb = g.beats_per_bar.clamp(1, 16);
    let secs = sections(g, offset_ms);
    let mut out = vec![];
    for (i, s) in secs.iter().enumerate() {
        let end = secs.get(i + 1).map(|n| n.ms - 1.0).unwrap_or(duration_ms);
        let p = 60_000.0 / s.bpm;
        let mut k = 0i64;
        loop {
            let t = s.ms + k as f64 * p;
            if t > end + 1e-6 || out.len() > 200_000 {
                break;
            }
            if t >= 0.0 {
                out.push(Beat { ms: t, beat_in_bar: bib(s.beat_in_bar as i64 - 1 + k, bpb), bpm: s.bpm });
            }
            k += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use summit_core::library::TempoMarker;

    fn grid(bpm: f64, first: f64) -> Beatgrid {
        Beatgrid {
            id: 0,
            source: "analyzed".into(),
            imported_from: None,
            analyzer_version: None,
            is_active: true,
            bpm,
            first_beat_ms: first,
            beats_per_bar: 4,
            markers: vec![],
            confidence: None,
            static_grid: None,
        }
    }

    #[test]
    fn static_grid_starts_at_earliest_beat() {
        // 120 BPM (500 ms), downbeat at 1200 ms: beats at 200 (bar beat 3), 700 (4), 1200 (1).
        let s = sections(&grid(120.0, 1200.0), 0.0);
        assert_eq!(s.len(), 1);
        assert!((s[0].ms - 200.0).abs() < 1e-9);
        assert_eq!(s[0].beat_in_bar, 3);
        let b = beats(&grid(120.0, 1200.0), 25.0, 3000.0);
        assert!((b[0].ms - 225.0).abs() < 1e-9);
        assert_eq!(b[2].beat_in_bar, 1);
        assert!((b[2].ms - 1225.0).abs() < 1e-9);
    }

    #[test]
    fn dynamic_grid_follows_markers() {
        let mut g = grid(120.0, 0.0);
        g.markers = vec![
            TempoMarker { position_ms: 1000.0, bpm: 120.0, beat_in_bar: 1, flags: 0 },
            TempoMarker { position_ms: 3000.0, bpm: 60.0, beat_in_bar: 1, flags: 0 },
        ];
        let s = sections(&g, 0.0);
        assert_eq!(s.len(), 2);
        assert!((s[0].ms - 0.0).abs() < 1e-9);
        assert_eq!(s[0].beat_in_bar, 3); // two beats before the downbeat at 1000
        let b = beats(&g, 0.0, 5000.0);
        let times: Vec<i64> = b.iter().map(|x| x.ms.round() as i64).collect();
        assert_eq!(times, vec![0, 500, 1000, 1500, 2000, 2500, 3000, 4000, 5000]);
        assert_eq!(b[6].beat_in_bar, 1);
        assert_eq!(b[6].bpm, 60.0);
    }
}
