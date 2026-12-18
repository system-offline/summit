//! The highlight cut: pick the track's best moments (its drops, with the end of the build that
//! sets each one up) and splice them on bar lines into a 30 or 60 second reel.

use crate::music::Timeline;
use crate::stage::LightField;

/// A piece of the track in the program. Seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub src0: f64,
    pub src1: f64,
    pub out0: f64,
    pub why: String,
}

/// Peaks ranked best first: (track time, score).
pub fn rank_peaks(tl: &Timeline, field: &LightField) -> Vec<(f64, f64)> {
    let bar = tl.bar_len();
    let mut v: Vec<(f64, f64)> = tl
        .peaks()
        .into_iter()
        .map(|p| {
            let after = (p + 4.0 * bar).min(tl.duration);
            let before = (p - 2.0 * bar).max(0.0);
            let (e1, e0) = (tl.energy_between(p, after) as f64, tl.energy_between(before, p.max(before + 0.1)) as f64);
            let (l1, l0) = (field.total_window(p, after) as f64, field.total_window(before, p) as f64);
            // loud and bright after, and a real step up from what came before
            (p, e1 * (0.6 + 0.4 * l1) + 0.5 * (l1 - l0).max(0.0) + 0.3 * (e1 - e0).max(0.0))
        })
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
    v
}

/// Segments for a highlight of about `target_s` seconds: one moment under 45 s, two from there.
/// Each runs from a quarter of its budget before the peak (the build's last bars) to the rest
/// after it. Every boundary is a bar line, so the splice keeps the pulse.
pub fn pick(tl: &Timeline, field: &LightField, target_s: f64) -> Vec<Seg> {
    let bar = tl.bar_len();
    let total_bars = (target_s / bar).round().max(4.0) as i64;
    let ranked = rank_peaks(tl, field);
    let want = if target_s < 45.0 { 1 } else { 2 };
    // the best peak, then the next best that is far enough away not to overlap it
    let mut chosen: Vec<f64> = Vec::new();
    for (p, _) in &ranked {
        if chosen.len() >= want {
            break;
        }
        if chosen.iter().all(|c| (c - p).abs() >= (total_bars / want as i64) as f64 * bar) {
            chosen.push(*p);
        }
    }
    if chosen.is_empty() {
        // nothing stands out: the loudest stretch of the track
        let n = tl.bar_energy.len() as i64;
        let w = total_bars.min(n).max(1);
        let best = (0..=(n - w).max(0))
            .max_by(|a, b| {
                let s = |i: i64| tl.bar_energy[i as usize..(i + w) as usize].iter().sum::<f32>();
                s(*a).total_cmp(&s(*b)).then(b.cmp(a))
            })
            .unwrap_or(0);
        chosen.push(tl.bar_time(tl.first_bar + best + (w / 4).max(1)).clamp(0.0, tl.duration));
    }
    chosen.sort_by(|a, b| a.total_cmp(b));
    let per = (total_bars / chosen.len() as i64).max(2);
    let pre = (per / 4).clamp(1, 8);
    let first_line = tl.bar_time(((0.0 - tl.beat0) / bar - 1e-6).ceil() as i64);
    let last_line = tl.bar_time(((tl.duration - tl.beat0) / bar + 1e-6).floor() as i64);
    let mut ranges: Vec<(f64, f64, f64)> = Vec::new();
    for p in chosen {
        let p = tl.snap_bar(p);
        let (mut a, mut b) = (p - pre as f64 * bar, p + (per - pre) as f64 * bar);
        if b > last_line + 1e-6 {
            let over = ((b - last_line) / bar).ceil() * bar;
            a -= over;
            b -= over;
        }
        if a < first_line - 1e-6 {
            let under = ((first_line - a) / bar).ceil() * bar;
            a += under;
            b = (b + under).min(last_line);
        }
        match ranges.last_mut() {
            Some(l) if a <= l.1 + 1e-6 => l.1 = b.max(l.1),
            _ => ranges.push((a, b, p)),
        }
    }
    let mut out0 = 0.0;
    ranges
        .into_iter()
        .filter(|r| r.1 - r.0 > 0.5)
        .map(|(a, b, p)| {
            let s = Seg { src0: a, src1: b, out0, why: format!("{} bars into the peak at {}, then {} bars of it", ((p - a) / bar).round(), clock(p), ((b - p) / bar).round()) };
            out0 += b - a;
            s
        })
        .collect()
}

/// m:ss.s
pub fn clock(t: f64) -> String {
    format!("{}:{:04.1}", (t / 60.0).floor() as i64, t - (t / 60.0).floor() * 60.0)
}
