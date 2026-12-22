//! Song breakdown: what changes on each bar, how the tension runs, and when the next big moment comes
//! (perform/BREAKDOWN.md). Made from an [`Analysis`] alone: no audio, no FFT, well under a millisecond a track.
//!
//! - **bars**: one row per bar: energy, low end, brightness, rhythm density, tension, bars to the next peak.
//! - **moments**: "what changes here": the low end or the kick coming in or out, a lift or a fall, a pull-back or
//!   a fill into a section, a dead stop, and the *second hit* inside a long drop or chorus.
//!
//! Everything sits on the analysis' own bar lines; `t` is track time in seconds.

use serde::{Deserialize, Serialize};

use crate::sections::{Analysis, SectionKind};

pub const BREAKDOWN_KIND: &str = "breakdown";
/// Bump when results change (stored breakdowns are then made again when next asked for).
pub const BREAKDOWN_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum MomentKind {
    /// The low end (bass line and kick together, as heard in the mix) comes in / drops out, for at least two bars.
    LowIn,
    LowOut,
    /// The kick comes in / drops out, for at least two bars.
    KickIn,
    KickOut,
    /// The level steps up / down with the low end and the kick unchanged (a layer more or less).
    Lift,
    Fall,
    /// The low end is pulled for the last 1–7 beats before it comes back on a bar line.
    PullBack,
    /// A snare roll or a burst of extra hits in the bar before a change.
    Fill,
    /// Everything stops.
    Stop,
    /// Inside a drop or chorus: the full sound hits again after a pull-back, a stop or a fill.
    SecondHit,
}

impl MomentKind {
    pub fn label(self) -> &'static str {
        match self {
            MomentKind::LowIn => "low end in",
            MomentKind::LowOut => "low end out",
            MomentKind::KickIn => "kick in",
            MomentKind::KickOut => "kick out",
            MomentKind::Lift => "lift",
            MomentKind::Fall => "fall",
            MomentKind::PullBack => "pull-back",
            MomentKind::Fill => "fill",
            MomentKind::Stop => "stop",
            MomentKind::SecondHit => "second hit",
        }
    }
}

/// One change. For `pull_back`, `fill` and `stop`, `t`..`end` is the stretch itself and `end` is where the music
/// lands; every other kind happens at `t` (`end == t`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Moment {
    pub kind: MomentKind,
    pub t: f64,
    pub end: f64,
    /// Bar (index into [`Breakdown::bars`]) it lands on: the bar at `end`.
    pub bar: usize,
    /// 0..1: how big the change is within this track.
    pub size: f32,
    /// It lands on a section start.
    pub on_section: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Bar {
    pub t: f64,
    /// 0..1 within the track.
    pub energy: f32,
    /// The low end (bass line and kick together).
    pub low: f32,
    pub bright: f32,
    /// Onsets in the bar against the track's busy bars, 0..1.
    pub density: f32,
    pub kicks: u8,
    /// 0..1: how strongly this bar leans on what comes next. Climbs through a build or a breakdown into a peak,
    /// highest in the last bar before it, and lets go on the peak's first bar.
    pub tension: f32,
    /// Bars until the next drop or chorus starts (0 = it starts on this bar); absent after the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_peak: Option<u16>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Breakdown {
    pub version: u32,
    pub bpm: f64,
    pub bars: Vec<Bar>,
    /// Sorted by the bar they land on, then by `t`.
    pub moments: Vec<Moment>,
}

/// The low end is "there" above this and "gone" below the other (0..1 within the track).
const BASS_ON: f32 = 0.6;
const BASS_OFF: f32 = 0.42;
/// Kicks count only in bars with at least this much bass.
const KICK_BASS: f32 = 0.3;
/// dB between two bars either side of a bar line that count as a layer coming in or going.
const STEP_DB: f32 = 2.0;
/// Tension only leans on a peak this many bars away or nearer.
const HORIZON: usize = 16;

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

fn pct(v: &[f32], p: f32) -> f32 {
    let mut s: Vec<f32> = v.to_vec();
    s.sort_by(f32::total_cmp);
    s.get(((s.len().max(1) - 1) as f32 * p) as usize).copied().unwrap_or(0.0)
}

fn is_peak(k: SectionKind) -> bool {
    matches!(k, SectionKind::Drop | SectionKind::Chorus)
}

/// How many of the sorted `times` fall in each bar.
fn per_bar(times: &[f64], bars: &[f64], period: f64) -> Vec<f32> {
    // an onset a few ms before the bar line belongs to the bar
    let slack = 0.1 * period;
    let mut out = vec![0f32; bars.len()];
    for &t in times {
        let j = bars.partition_point(|&b| b - slack <= t);
        if j > 0 && t < bars[j - 1] + 4.0 * period - slack {
            out[j - 1] += 1.0;
        }
    }
    out
}

/// Steady on / off runs of a per-bar signal: above `on` = on, under `off` = off, between = as before; runs
/// shorter than two bars join the run before them.
fn runs(v: &[f32], on: f32, off: f32) -> Vec<bool> {
    let mut out = Vec::with_capacity(v.len());
    let mut s = v.first().is_some_and(|&x| x >= 0.5 * (on + off));
    for &x in v {
        s = if x >= on {
            true
        } else if x <= off {
            false
        } else {
            s
        };
        out.push(s);
    }
    let n = out.len();
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && out[j] == out[i] {
            j += 1;
        }
        if i > 0 && j < n && j - i < 2 {
            let p = out[i - 1];
            out[i..j].iter_mut().for_each(|x| *x = p);
            i = j;
            continue;
        }
        i = j;
    }
    out
}

/// The breakdown of an analysed track. Empty when the track has fewer than four bars.
pub fn breakdown(a: &Analysis) -> Breakdown {
    let mut out = Breakdown { version: BREAKDOWN_VERSION, bpm: a.bpm, ..Default::default() };
    let c = &a.curves;
    let nb = a.beats.len().min(c.low.len()).min(c.high.len()).min(c.loudness.len()).min(c.loudness_db.len());
    let n = a.bars.len().min(nb.saturating_sub(a.downbeat_phase).div_ceil(4));
    if n < 4 || !(a.bpm > 0.0) {
        return out;
    }
    let period = a.beat_period();
    let bars = &a.bars[..n];
    let b0 = |j: usize| a.downbeat_phase + 4 * j;
    let over = |v: &[f32], j: usize| mean(&v[b0(j).min(nb)..(b0(j) + 4).min(nb)]);
    let row = |v: &[f32]| -> Vec<f32> { (0..n).map(|j| over(v, j)).collect() };
    let (bass, bright, energy, level) = (row(&c.low), row(&c.high), row(&c.loudness), row(&c.loudness_db));
    // noise sweeps and rolls in a build read as kicks: without low end there is none
    let kicks: Vec<f32> = per_bar(&a.kicks, bars, period).into_iter().zip(&bass).map(|(k, &b)| if b < KICK_BASS { 0.0 } else { k }).collect();
    // nothing "goes out" in the cut-off last bar
    let full = (nb - a.downbeat_phase) / 4;
    let onsets = per_bar(&a.onsets, bars, period);
    let busy = pct(&onsets, 0.9).max(1.0);
    let bar_of = |beat: usize| ((beat + 2).saturating_sub(a.downbeat_phase) / 4).min(n - 1);
    let starts: Vec<(usize, SectionKind)> = a.sections.iter().map(|s| (bar_of(s.start_beat), s.kind)).collect();
    let is_start = |j: usize| starts.iter().skip(1).any(|s| s.0 == j);
    let section_at = |j: usize| starts.iter().rev().find(|s| s.0 <= j).copied().unwrap_or((0, SectionKind::Other));
    // a peak that follows a peak (a chorus and its tag) is one arrival
    let peaks: Vec<usize> = starts.iter().enumerate().filter(|(i, s)| is_peak(s.1) && (*i == 0 || !is_peak(starts[i - 1].1))).map(|(_, s)| s.0).collect();

    // ---- moments
    let mut m: Vec<Moment> = vec![];
    let at = |kind, j: usize, size: f32| Moment { kind, t: bars[j], end: bars[j], bar: j, size: size.clamp(0.0, 1.0), on_section: is_start(j) };
    let bass_on = runs(&bass, BASS_ON, BASS_OFF);
    let kick_full = pct(&kicks, 0.75).max(2.0);
    let kick_on = runs(&kicks, 0.6 * kick_full, 0.3 * kick_full);
    for j in 1..full {
        if bass_on[j] != bass_on[j - 1] {
            let d = mean(&bass[j..(j + 2).min(n)]) - mean(&bass[j.saturating_sub(2)..j]);
            m.push(at(if bass_on[j] { MomentKind::LowIn } else { MomentKind::LowOut }, j, d.abs()));
        }
        if kick_on[j] != kick_on[j - 1] {
            let d = (kicks[j] - kicks[j - 1]).abs() / kick_full;
            m.push(at(if kick_on[j] { MomentKind::KickIn } else { MomentKind::KickOut }, j, d));
        }
    }
    // a step in level that holds for two bars, the biggest within two bars either side, with no bass or kick change
    let step: Vec<f32> = (0..n).map(|j| if j < 2 || j + 2 > full { 0.0 } else { mean(&level[j..j + 2]) - mean(&level[j - 2..j]) }).collect();
    for j in 2..full.saturating_sub(1) {
        let near = |k: usize| step[k].abs();
        if step[j].abs() < STEP_DB || (j.saturating_sub(2)..=(j + 2).min(n - 1)).any(|k| near(k) > near(j) || (near(k) == near(j) && k < j)) {
            continue;
        }
        if m.iter().any(|x| x.bar.abs_diff(j) <= 1) {
            continue;
        }
        m.push(at(if step[j] > 0.0 { MomentKind::Lift } else { MomentKind::Fall }, j, step[j].abs() / 8.0));
    }
    // the bass pulled in the last beats before a bar where it is back (it was there before the pull)
    for j in 2..n {
        let b = b0(j);
        if b + 4 > nb || over(&c.low, j) < BASS_ON {
            continue;
        }
        let full = mean(&c.low[b..b + 4]);
        let mut k = 0;
        while k < 8 && b > k + 8 && c.low[b - 1 - k] < full - 0.35 {
            k += 1;
        }
        if (1..8).contains(&k) && mean(&c.low[b - k - 4..b - k]) > BASS_ON {
            let depth = full - mean(&c.low[b - k..b]);
            m.push(Moment { kind: MomentKind::PullBack, t: a.beats[b - k], end: bars[j], bar: j, size: depth.clamp(0.0, 1.0), on_section: is_start(j) });
        }
    }
    for g in &a.gaps {
        let j = (bars.partition_point(|&b| b < g.end - 0.5 * period)).min(n - 1);
        m.push(Moment { kind: MomentKind::Stop, t: g.start, end: g.end, bar: j, size: (g.depth_db / 40.0).clamp(0.0, 1.0), on_section: is_start(j) });
    }
    // fills: a roll that ends on a bar line, or clearly more hits than the four bars before
    let hits: Vec<f64> = a.hits.iter().map(|h| h.t).collect();
    let hit_n = per_bar(&hits, bars, period);
    for j in 5..n {
        let roll = a.rolls.iter().filter(|r| (r.end - bars[j]).abs() < period && r.start < bars[j] - period).max_by_key(|r| r.count);
        let usual = mean(&hit_n[j - 5..j - 1]);
        let burst = hit_n[j - 1] >= usual + 3.0 && hit_n[j - 1] >= 1.6 * usual && hit_n[j] <= hit_n[j - 1] - 2.0;
        if roll.is_none() && !burst {
            continue;
        }
        // a roll into every bar is the groove
        let start = roll.map_or(bars[j - 1], |r| r.start.max(bars[j] - 32.0 * period));
        let size = roll.map_or(0.0, |r| r.count as f32 / 16.0).max((hit_n[j - 1] - usual) / 8.0);
        m.push(Moment { kind: MomentKind::Fill, t: start, end: bars[j], bar: j, size: size.clamp(0.0, 1.0), on_section: is_start(j) });
    }
    // what comes round every bar or two is the groove, not a moment
    for kind in [MomentKind::Fill, MomentKind::PullBack, MomentKind::Stop] {
        let at: Vec<usize> = m.iter().filter(|x| x.kind == kind).map(|x| x.bar).collect();
        m.retain(|x| x.kind != kind || at.iter().filter(|&&b| b != x.bar && b.abs_diff(x.bar) <= 6).count() < 3);
    }
    // the second hit: well inside a peak, the full sound lands on a 4-bar line after one of those
    let landings: Vec<(usize, f32)> = m.iter().filter(|x| matches!(x.kind, MomentKind::PullBack | MomentKind::Stop | MomentKind::Fill)).map(|x| (x.bar, x.size)).collect();
    let peak_level = |s: usize| mean(&energy[s..(s + 4).min(n)]);
    for (j, size) in landings {
        let (s, k) = section_at(j);
        if is_peak(k) && j >= s + 4 && (j - s) % 4 == 0 && bass_on[j] && energy[j] >= peak_level(s) - 0.1 && !m.iter().any(|x| x.kind == MomentKind::SecondHit && x.bar == j) {
            m.push(at(MomentKind::SecondHit, j, size));
        }
    }
    m.sort_by(|x, y| x.bar.cmp(&y.bar).then(x.t.total_cmp(&y.t)));
    out.moments = m;

    // ---- bars and tension
    let bass_ref = pct(&bass, 0.75).max(1e-3);
    for j in 0..n {
        let next = peaks.iter().copied().find(|&p| p >= j);
        let (s, k) = section_at(j);
        let mut tension = 0.0;
        if let Some(p) = next.filter(|&p| p > j && !is_peak(k)) {
            // the climb starts where the last peak ended, or a phrase out
            let i = starts.iter().position(|x| x.0 == p).unwrap_or(0);
            let from = starts[..i].iter().rev().take_while(|x| !is_peak(x.1)).last().map_or(s, |x| x.0);
            let len = p.saturating_sub(from).clamp(4, HORIZON) as f32;
            let near = (1.0 - (p - j) as f32 / (len + 1.0)).clamp(0.0, 1.0);
            let held = (1.0 - bass[j] / bass_ref).clamp(0.0, 1.0);
            let a0 = j.saturating_sub(4);
            let rise = if j >= 2 { (2.5 * (bright[j] - mean(&bright[a0..j]))).clamp(0.0, 1.0) } else { 0.0 };
            let dense = (onsets[j] / busy).min(1.0);
            tension = if p - j > HORIZON { 0.0 } else { near * (0.55 + 0.2 * held + 0.15 * rise + 0.1 * dense) + 0.1 * held };
            if k == SectionKind::Build {
                tension += 0.1;
            }
        }
        out.bars.push(Bar {
            t: bars[j],
            energy: energy[j],
            low: bass[j],
            bright: bright[j],
            density: (onsets[j] / busy).min(1.0),
            kicks: kicks[j].min(255.0) as u8,
            tension: tension.clamp(0.0, 1.0),
            to_peak: next.map(|p| (p - j) as u16),
        });
    }
    out
}
