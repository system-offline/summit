//! Cheap mix-point hints from the grid and per-bar loudness: where the intro ends (the track is
//! "in"), where the outro starts, and 8-bar phrase starts. Section labels (build/drop/breakdown)
//! live in the lighting auto-scripter (`perform_lighting::analysis`), which can take this grid.

use serde::{Deserialize, Serialize};

use crate::beats::Novelty;
use crate::dsp::percentile;
use crate::grid::BeatGrid;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Structure {
    /// Seconds: first downbeat where the track is at full strength (that bar and the 8 bars ahead
    /// within 3 dB of the loud level), snapped to the 8-bar phrase grid when within a bar.
    pub intro_end: Option<f64>,
    /// Seconds: the downbeat after which the track stays below that level.
    pub outro_start: Option<f64>,
    /// Downbeat times every 8 bars, counted from the first downbeat.
    pub phrases: Vec<f64>,
    /// Per bar: mean loudness (dB, relative to the loud level; 0 = loud part).
    pub bar_db: Vec<f32>,
    /// Bar start times matching `bar_db`.
    pub bars: Vec<f64>,
}

pub fn structure(nov: &Novelty, grid: &BeatGrid, duration: f64) -> Structure {
    let beats = grid.beats(duration);
    let bars: Vec<f64> = beats.iter().filter(|b| b.in_bar == 1).map(|b| b.time).collect();
    if bars.len() < 4 {
        return Structure::default();
    }
    let mut bar_db = Vec::with_capacity(bars.len());
    for (i, &t) in bars.iter().enumerate() {
        let end = bars.get(i + 1).copied().unwrap_or(duration);
        let a = nov.frame(t).max(0.0) as usize;
        let z = (nov.frame(end).max(0.0) as usize).min(nov.bands.len());
        let e = if z > a { nov.bands[a..z].iter().map(|b| b[0] + b[1] + b[2]).sum::<f32>() / (z - a) as f32 } else { 0.0 };
        bar_db.push(10.0 * (e + 1e-10).log10());
    }
    let loud = percentile(&bar_db, 0.8);
    for v in bar_db.iter_mut() {
        *v -= loud;
    }
    let mean = |a: usize, z: usize| -> f32 {
        let z = z.min(bar_db.len());
        if z <= a {
            return f32::MIN;
        }
        bar_db[a..z].iter().sum::<f32>() / (z - a) as f32
    };
    let phrases: Vec<f64> = bars.iter().step_by(8).copied().collect();
    let snap = |i: usize| -> usize {
        let r = (i + 4) / 8 * 8;
        if r.abs_diff(i) <= 1 && r < bars.len() {
            r
        } else {
            i
        }
    };
    let intro = (0..bars.len()).find(|&i| bar_db[i] >= -3.0 && mean(i, i + 8) >= -3.0).map(snap);
    let outro = (0..bars.len()).rev().find(|&i| i >= 8 && bar_db[i - 1] >= -3.0 && mean(i - 8, i) >= -3.0).map(snap);
    Structure {
        intro_end: intro.filter(|&i| i > 0).map(|i| bars[i]),
        outro_start: outro.filter(|&i| i + 1 < bars.len()).map(|i| bars[i]),
        phrases,
        bar_db,
        bars,
    }
}
