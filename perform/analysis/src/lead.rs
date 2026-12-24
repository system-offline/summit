//! The intro's bar line. In an intro without drums the beat tracker can lose count (a half beat, a wrong tempo, a bar
//! that starts one beat late) and be right from the first kick on. Cue 1 and every bar before the kick were then
//! beside the music, though the rest of the track says exactly where they belong. Here the steady part is carried back
//! to the start, but only if the intro's own sound agrees: an edit that really changes tempo or skips beats keeps its
//! tracked beats.
//!
//! The rule, measured on the 273 tracks of a 4,000-track library whose intro disagreed with the rest (independent check: a
//! file that starts on beat 1 has a bar line at 0:00). Carried back when
//! - the attacks sit clearly better on the steady beat (a bar line at 0:00 in 40 % of those, 7 % by chance), or
//! - the tracker was unsure and its beats meet no attacks, or
//! - the steady bar line falls on 0:00 and the sound doesn't speak against it.

use realfft::RealFftPlanner;
use summit_core::library::{Beatgrid, StaticGrid, TempoMarker, MARKER_UNSURE};

/// A beat this close to the steady grid is on it (ms).
const ON_MS: f64 = 40.0;
/// So many of the track's beats must be on one steady grid.
const STEADY: f64 = 0.6;
/// The steady part starts where this many beats in a row (but two) are on it.
const RUN: usize = 32;
/// No more of an intro than this is listened to (s).
const LISTEN_S: f64 = 150.0;

/// An intro that disagrees with the steady rest of its track.
#[derive(Clone, Debug)]
pub struct Lead {
    /// Beats before the steady part (ms), as tracked.
    pub tracked: Vec<f64>,
    /// Where the steady part starts (ms), and that beat's place in the bar (from 0).
    pub until: f64,
    until_in_bar: i64,
    /// The steady grid: ms per beat, and a bar line of it (ms, 0..one bar).
    pub period: f64,
    pub bar_line: f64,
    /// Share of the track's beats on the steady grid.
    pub share: f64,
    /// Share of the tracked intro beats the tracker was unsure of.
    pub unsure: f64,
    bpb: i64,
}

/// The beats of a stored grid: (ms, place in the bar from 0, unsure).
fn beats(g: &Beatgrid) -> Vec<(f64, i64, bool)> {
    let bpb = g.beats_per_bar.max(1);
    let mut out = vec![];
    for (i, m) in g.markers.iter().enumerate() {
        let q = 60_000.0 / m.bpm as f64;
        if !(q.is_finite() && q > 1.0) {
            return vec![];
        }
        // (The last marker's beats go on past what is stored: a few are enough here.)
        let end = g.markers.get(i + 1).map_or(m.position_ms + 0.5 * q, |n| n.position_ms - 0.25 * q);
        let mut k = 0;
        while m.position_ms + k as f64 * q < end && out.len() < 20_000 {
            out.push((m.position_ms + k as f64 * q, (m.beat_in_bar.max(1) as i64 - 1 + k).rem_euclid(bpb), m.flags & MARKER_UNSURE != 0));
            k += 1;
        }
    }
    out
}

/// Distance of `x` from the nearest multiple of `m`.
fn off(x: f64, m: f64) -> f64 {
    (x + m / 2.0).rem_euclid(m) - m / 2.0
}

/// Finds an intro that is off the track's own steady bar line. From the stored grid alone: fast.
pub fn find(g: &Beatgrid) -> Option<Lead> {
    let b = beats(g);
    let bpb = g.beats_per_bar.max(1);
    if b.len() < 64 {
        return None;
    }
    const BIN: f64 = 20.0;
    let mut best: Option<(usize, f64, f64)> = None; // (beats on it, period, bar line)
    let mut tempos = vec![g.bpm];
    if let Some(s) = g.static_grid.as_ref().filter(|s| (s.bpm / g.bpm - 1.0).abs() < 0.01) {
        tempos.push(s.bpm);
    }
    for t in tempos {
        for d in -4..=4 {
            let q = 60_000.0 / (t + d as f64 * 0.01);
            let bar = bpb as f64 * q;
            if !(bar.is_finite() && bar > 4.0 * BIN) {
                return None;
            }
            let n = (bar / BIN).ceil() as usize;
            let mut h = vec![0usize; n];
            for (x, k, _) in &b {
                h[(((x - *k as f64 * q).rem_euclid(bar) / BIN) as usize).min(n - 1)] += 1;
            }
            for z in 0..n {
                let v = h[z] + h[(z + 1) % n];
                if best.map_or(true, |(w, _, _)| v > w) {
                    best = Some((v, q, (z + 1) as f64 * BIN));
                }
            }
        }
    }
    let (v, mut period, near) = best?;
    let share = v as f64 / b.len() as f64;
    if share < STEADY {
        return None;
    }
    let bar = bpb as f64 * period;
    let err = |line: f64, period: f64, bar: f64| b.iter().map(|(x, k, _)| off(x - *k as f64 * period - line, bar)).collect::<Vec<f64>>();
    let mut on: Vec<f64> = err(near, period, bar).into_iter().filter(|e| e.abs() < ON_MS).collect();
    on.sort_by(f64::total_cmp);
    let mut line = near + on.get(on.len() / 2).copied().unwrap_or(0.0);
    // The vote is good to a few hundredths of a BPM: a straight line through the beats that are on it does the rest.
    for _ in 0..2 {
        let bar = bpb as f64 * period;
        let p: Vec<(f64, f64)> = b
            .iter()
            .filter(|(x, k, _)| off(x - *k as f64 * period - line, bar).abs() < ON_MS)
            .map(|(x, k, _)| (((x - *k as f64 * period - line) / bar).round() * bpb as f64 + *k as f64, *x))
            .collect();
        let n = p.len() as f64;
        let (mk, mx) = (p.iter().map(|q| q.0).sum::<f64>() / n, p.iter().map(|q| q.1).sum::<f64>() / n);
        let var: f64 = p.iter().map(|q| (q.0 - mk).powi(2)).sum();
        if var > 0.0 {
            period = p.iter().map(|q| (q.0 - mk) * (q.1 - mx)).sum::<f64>() / var;
            line = mx - mk * period;
        }
    }
    let bar = bpb as f64 * period;
    let ok: Vec<bool> = err(line, period, bar).iter().map(|e| e.abs() < ON_MS).collect();
    let first = (0..=ok.len() - RUN).find(|&i| ok[i] && ok[i..i + RUN].iter().filter(|o| **o).count() >= RUN - 2)?;
    // A stray beat or two in an intro that is right is no reason.
    if ok[..first].iter().filter(|o| !**o).count() * 4 <= first {
        return None;
    }
    Some(Lead {
        tracked: b[..first].iter().map(|x| x.0).collect(),
        until: b[first].0,
        until_in_bar: b[first].1,
        period,
        bar_line: line.rem_euclid(bar),
        share,
        unsure: b[..first].iter().filter(|x| x.2).count() as f64 / first.max(1) as f64,
        bpb,
    })
}

impl Lead {
    /// The steady beats before the steady part, first to last (ms, place in the bar from 0).
    fn steady(&self) -> Vec<(f64, i64)> {
        let mut v: Vec<(f64, i64)> = (1..)
            .map(|k: i64| (self.until - k as f64 * self.period, (self.until_in_bar - k).rem_euclid(self.bpb)))
            .take_while(|b| b.0 > -5.0)
            .map(|b| (b.0.max(0.0), b.1))
            .collect();
        v.reverse();
        v
    }

    /// Whether the sound of the intro is for the steady beats.
    fn heard(&self, mono: &[f32], rate: u32) -> bool {
        let step = ((rate as f64 / 11_025.0).round() as usize).max(1);
        let end = ((self.until / 1000.0 + 2.0).min(LISTEN_S) * rate as f64) as usize;
        let x = crate::dsp::decimate(&mono[..end.min(mono.len())], rate as f64, step);
        let Some(a) = Attacks::new(&x, rate as f64 / step as f64) else { return false };
        let end = self.until.min((LISTEN_S - 2.0) * 1000.0);
        let steady: Vec<f64> = self.steady().iter().map(|b| b.0).collect();
        let base = a.at((0..).map(|i| 100.0 + 137.0 * i as f64).take_while(|t| *t < end)).max(1e-9);
        let tracked = a.at(self.tracked.iter().copied().filter(|t| *t < end)) / base;
        let steady = a.at(steady.into_iter().filter(|t| *t < end)) / base;
        let bar = self.bpb as f64 * self.period;
        steady >= 1.1 * tracked || (self.unsure >= 0.5 && tracked < 1.25) || (off(self.bar_line, bar).abs() < 60.0 && steady >= 0.9 * tracked)
    }
}

/// How suddenly the sound gets louder, over time.
struct Attacks {
    flux: Vec<f32>,
    /// ms between two values, and the time of the first.
    hop: f64,
    t0: f64,
}

impl Attacks {
    fn new(x: &[f32], rate: f64) -> Option<Attacks> {
        const N: usize = 512;
        const HOP: usize = 64;
        if x.len() < 4 * N {
            return None;
        }
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        let win: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (N - 1) as f32).cos()).collect();
        let (mut buf, mut spec) = (fft.make_input_vec(), fft.make_output_vec());
        let mut last = vec![0f32; N / 2 + 1];
        let mut flux = vec![];
        for (f, s) in x.windows(N).step_by(HOP).enumerate() {
            buf.iter_mut().zip(s).zip(&win).for_each(|((b, s), w)| *b = s * w);
            fft.process(&mut buf, &mut spec).ok()?;
            let mut sum = 0.0;
            for (c, l) in spec.iter().zip(&mut last) {
                let v = (1000.0 * c.norm()).ln_1p();
                sum += (v - *l).max(0.0);
                *l = v;
            }
            if f > 0 {
                flux.push(sum);
            }
        }
        let mut s = flux.clone();
        s.sort_by(f32::total_cmp);
        let mid = s[s.len() / 2];
        flux.iter_mut().for_each(|v| *v = (*v - mid).max(0.0));
        Some(Attacks { flux, hop: 1000.0 * HOP as f64 / rate, t0: 1000.0 * (HOP + N / 2) as f64 / rate })
    }

    /// The mean of the strongest attack around each time.
    fn at(&self, times: impl Iterator<Item = f64>) -> f64 {
        let (mut sum, mut n) = (0.0, 0);
        for t in times {
            let i = |ms: f64| (((ms - self.t0) / self.hop).ceil().max(0.0) as usize).min(self.flux.len());
            sum += self.flux[i(t - 25.0)..i(t + 45.0)].iter().fold(0f32, |m, v| m.max(*v)) as f64;
            n += 1;
        }
        sum / n.max(1) as f64
    }
}

/// The grid with its steady bar line carried back through the intro, if the intro is off it and its sound agrees.
pub fn settle(g: &Beatgrid, mono: &[f32], rate: u32) -> Option<Beatgrid> {
    let l = find(g)?;
    if !l.heard(mono, rate) {
        return None;
    }
    let bpm = (60_000.0 / l.period) as f32;
    let mut markers: Vec<TempoMarker> =
        l.steady().iter().map(|b| TempoMarker { position_ms: b.0, bpm, beat_in_bar: (b.1 + 1) as u8, flags: 0 }).collect();
    let rest = g.markers.iter().filter(|m| m.position_ms >= l.until - 1.0);
    if !g.markers.iter().any(|m| (m.position_ms - l.until).abs() < 1.0) {
        let m = g.markers.iter().rev().find(|m| m.position_ms < l.until)?;
        markers.push(TempoMarker { position_ms: l.until, beat_in_bar: (l.until_in_bar + 1) as u8, ..m.clone() });
    }
    markers.extend(rest.cloned());
    let first_beat_ms = markers.iter().find(|m| m.beat_in_bar == 1).map_or(l.bar_line, |m| m.position_ms);
    let bar = l.bpb as f64 * l.period;
    // (Within 5 ms before 0:00 is 0:00.)
    let line = if l.bar_line > bar - 5.0 { 0.0 } else { l.bar_line };
    Some(Beatgrid {
        first_beat_ms,
        markers,
        static_grid: Some(StaticGrid { bpm: 60_000.0 / l.period, first_beat_ms: line, confidence: Some(l.share) }),
        ..g.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 11_025;

    /// `lead` = tracked intro beats (ms, place in the bar 1..4); then 200 steady beats of 500 ms, bar line at 0.
    fn grid(lead: &[(f64, u8)], from: usize, unsure: bool) -> Beatgrid {
        let mut markers: Vec<TempoMarker> = vec![];
        for (i, (t, b)) in lead.iter().enumerate() {
            let next = lead.get(i + 1).map_or(from as f64 * 500.0, |n| n.0);
            markers.push(TempoMarker { position_ms: *t, bpm: (60_000.0 / (next - t)) as f32, beat_in_bar: *b, flags: if unsure { MARKER_UNSURE } else { 0 } });
        }
        for k in from..from + 200 {
            markers.push(TempoMarker { position_ms: k as f64 * 500.0, bpm: 120.0, beat_in_bar: (k % 4 + 1) as u8, flags: 0 });
        }
        Beatgrid { id: 1, source: "analyzed".into(), imported_from: None, analyzer_version: Some(3), is_active: true, bpm: 120.0, first_beat_ms: lead[0].0, beats_per_bar: 4, markers, confidence: Some(0.9), static_grid: None }
    }

    /// Clicks at these times (ms).
    fn clicks(at: impl Iterator<Item = f64>, secs: usize) -> Vec<f32> {
        let mut x = vec![0f32; secs * RATE as usize];
        for t in at {
            let i = (t / 1000.0 * RATE as f64) as usize;
            for k in 0..300.min(x.len().saturating_sub(i)) {
                x[i + k] = (k as f32 * 1.3).sin() * (-(k as f32) / 60.0).exp();
            }
        }
        x
    }

    /// 15 tracked beats that start a half beat late and count one beat late.
    fn slipped() -> Vec<(f64, u8)> {
        (0..15).map(|k| (250.0 + 500.0 * k as f64, (k % 4 + 1) as u8)).collect()
    }

    #[test]
    fn a_slipped_intro_follows_the_steady_part() {
        let g = grid(&slipped(), 16, false);
        let x = clicks((0..60).map(|k| k as f64 * 500.0), 30);
        let s = settle(&g, &x, RATE).expect("carried back");
        assert!(s.first_beat_ms.abs() < 1.0, "{}", s.first_beat_ms);
        for (k, m) in s.markers.iter().enumerate() {
            assert!((m.position_ms - k as f64 * 500.0).abs() < 2.0 && m.beat_in_bar as usize == k % 4 + 1, "beat {k}: {m:?}");
        }
        assert_eq!(s.markers.len(), 216);
        assert!(find(&s).is_none(), "nothing left to do");
    }

    #[test]
    fn a_silent_unsure_intro_follows_too() {
        let g = grid(&slipped(), 16, true);
        let x = clicks((16..60).map(|k| k as f64 * 500.0), 30);
        assert!(settle(&g, &x, RATE).is_some());
    }

    #[test]
    fn an_intro_that_really_is_elsewhere_stays() {
        // An edit: the drums of the intro are where the tracker heard them.
        let g = grid(&slipped(), 16, false);
        let x = clicks(slipped().into_iter().map(|b| b.0).chain((16..60).map(|k| k as f64 * 500.0)), 30);
        assert!(settle(&g, &x, RATE).is_none());
        // 90 to 120 BPM: the same.
        let slow: Vec<(f64, u8)> = (0..12).map(|k| (100.0 + 660.0 * k as f64, (k % 4 + 1) as u8)).collect();
        let g = grid(&slow, 16, false);
        let x = clicks(slow.iter().map(|b| b.0).chain((16..60).map(|k| k as f64 * 500.0)), 30);
        assert!(settle(&g, &x, RATE).is_none());
    }

    #[test]
    fn a_grid_that_is_right_is_left_alone() {
        let ok: Vec<(f64, u8)> = (0..16).map(|k| (500.0 * k as f64, (k % 4 + 1) as u8)).collect();
        assert!(find(&grid(&ok, 16, false)).is_none());
    }
}
