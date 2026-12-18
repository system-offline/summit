//! The music as the director sees it: a bar grid, sections with energy, drops and builds.
//! Built from the shared section analysis when there is one, else from the show's own sections,
//! else from the light itself (SoundSwitch imports carry neither).

use crate::stage::LightField;
use perform_lighting::analysis::Analysis;
use perform_lighting::{SectionKind, Show};

#[derive(Clone, Debug, PartialEq)]
pub struct Sec {
    pub kind: SectionKind,
    /// Seconds of track time, on bar lines (except the track's two ends).
    pub start: f64,
    pub end: f64,
    pub energy: f32,
}

#[derive(Clone, Debug)]
pub struct Timeline {
    pub track_id: String,
    pub title: String,
    /// Seconds.
    pub duration: f64,
    pub bpm: f64,
    /// Track time (s) of a downbeat; bar `k` starts at `beat0 + k · bar_len` (k may be negative).
    pub beat0: f64,
    pub bpb: u32,
    pub sections: Vec<Sec>,
    /// Energy 0..1 per bar, from bar `first_bar`.
    pub bar_energy: Vec<f32>,
    pub first_bar: i64,
    /// "analysis" | "show-sections" | "light".
    pub source: &'static str,
}

impl Timeline {
    pub fn beat_len(&self) -> f64 {
        60.0 / self.bpm
    }
    pub fn bar_len(&self) -> f64 {
        self.beat_len() * self.bpb as f64
    }
    pub fn bar_time(&self, k: i64) -> f64 {
        self.beat0 + k as f64 * self.bar_len()
    }
    /// Fractional beat index at track time `t`.
    pub fn beat_at(&self, t: f64) -> f64 {
        (t - self.beat0) / self.beat_len()
    }
    /// The nearest bar line, kept inside the track.
    pub fn snap_bar(&self, t: f64) -> f64 {
        let k = ((t - self.beat0) / self.bar_len()).round();
        (self.beat0 + k * self.bar_len()).clamp(0.0, self.duration)
    }
    /// Distance (in beats) from `t` to the nearest bar line.
    pub fn off_bar_beats(&self, t: f64) -> f64 {
        let b = self.beat_at(t) / self.bpb as f64;
        (b - b.round()).abs() * self.bpb as f64
    }
    pub fn energy_between(&self, a: f64, b: f64) -> f32 {
        if self.bar_energy.is_empty() {
            return self.section_at(a).map(|s| s.energy).unwrap_or(0.5);
        }
        let idx = |t: f64| (((t - self.beat0) / self.bar_len()).floor() as i64 - self.first_bar).clamp(0, self.bar_energy.len() as i64 - 1) as usize;
        let (i, j) = (idx(a + 1e-6), idx(b - 1e-6).max(idx(a + 1e-6)));
        self.bar_energy[i..=j].iter().sum::<f32>() / (j - i + 1) as f32
    }
    pub fn section_at(&self, t: f64) -> Option<&Sec> {
        self.sections.iter().find(|s| t >= s.start && t < s.end).or(self.sections.last())
    }

    /// The moments worth building the film around, as track times on bar lines: the drops; without
    /// any, the choruses; without any, the biggest jumps in energy.
    pub fn peaks(&self) -> Vec<f64> {
        for kind in [SectionKind::Drop, SectionKind::Chorus] {
            let v: Vec<f64> = self.sections.iter().filter(|s| s.kind == kind && s.start > 0.0).map(|s| s.start).collect();
            if !v.is_empty() {
                return v;
            }
        }
        let mut jumps: Vec<(f32, f64)> = (1..self.bar_energy.len())
            .map(|i| (self.bar_energy[i] - self.bar_energy[i - 1], self.bar_time(self.first_bar + i as i64)))
            .filter(|(d, _)| *d > 0.15)
            .collect();
        jumps.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
        let mut v: Vec<f64> = jumps.iter().take(3).map(|j| j.1).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v
    }

    fn bars_range(beat0: f64, bar: f64, duration: f64) -> (i64, usize) {
        let first = (-beat0 / bar).ceil() as i64;
        let last = ((duration - beat0) / bar).ceil() as i64;
        (first, (last - first).max(1) as usize)
    }

    /// Snap sections to bar lines, sort, close gaps, cover 0..duration.
    fn tidy(&mut self) {
        let mut s: Vec<Sec> = self.sections.drain(..).collect();
        s.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut out: Vec<Sec> = Vec::new();
        for mut x in s {
            x.start = self.snap_bar(x.start);
            if let Some(p) = out.last_mut() {
                if x.start - p.start < self.bar_len() * 0.5 {
                    continue; // swallowed by the snap
                }
                p.end = x.start;
            } else {
                x.start = 0.0;
            }
            out.push(x);
        }
        if out.is_empty() {
            out.push(Sec { kind: SectionKind::Other, start: 0.0, end: self.duration, energy: 0.5 });
        }
        out.last_mut().unwrap().end = self.duration;
        // a first / last sliver shorter than a second belongs to its neighbour
        if out.len() > 1 && out[1].start < 1.0 {
            out.remove(0);
            out[0].start = 0.0;
        }
        if out.len() > 1 && self.duration - out[out.len() - 1].start < 1.0 {
            out.pop();
            out.last_mut().unwrap().end = self.duration;
        }
        self.sections = out;
    }

    pub fn from_analysis(a: &Analysis, title: &str) -> Timeline {
        let bpm = if a.bpm > 0.0 { a.bpm } else { 120.0 };
        let bpb = a.beats_per_bar.max(1);
        let duration = if a.duration > 0.0 { a.duration } else { a.duration_ms / 1000.0 };
        let beat0 = a.beat_offset_ms / 1000.0;
        let mut tl = Timeline { track_id: a.track_id.clone(), title: title.to_string(), duration, bpm, beat0, bpb, sections: vec![], bar_energy: vec![], first_bar: 0, source: "analysis" };
        let (first, n) = Self::bars_range(beat0, tl.bar_len(), duration);
        tl.first_bar = first;
        let b0 = a.beats.first().copied().unwrap_or(a.beat_offset);
        tl.bar_energy = (0..n)
            .map(|i| {
                let t = tl.bar_time(first + i as i64);
                let j0 = ((t - b0) / tl.beat_len()).round() as i64;
                let (mut sum, mut cnt) = (0.0f32, 0);
                for j in j0..j0 + bpb as i64 {
                    if j >= 0 && (j as usize) < a.curves.loudness.len() {
                        sum += a.curves.loudness[j as usize];
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    sum / cnt as f32
                } else {
                    0.0
                }
            })
            .collect();
        tl.sections = a.sections.iter().map(|s| Sec { kind: s.kind, start: s.start, end: s.end, energy: s.energy.clamp(0.0, 1.0) }).collect();
        tl.tidy();
        tl
    }

    /// No analysis: the show's sections if it has them, else structure read off the light.
    pub fn from_show(show: &Show, field: &LightField) -> Timeline {
        let m = &show.meta;
        let bpm = if m.bpm > 0.0 { m.bpm } else { 120.0 };
        let duration = if m.duration_ms > 0.0 { m.duration_ms / 1000.0 } else { field.duration() };
        let mut tl = Timeline {
            track_id: m.track_id.clone(),
            title: title_of(show),
            duration,
            bpm,
            beat0: m.beat_offset_ms / 1000.0,
            bpb: m.beats_per_bar.max(1),
            sections: vec![],
            bar_energy: vec![],
            first_bar: 0,
            source: "light",
        };
        // fold beat0 into the first bar so bar 0 is the first full bar
        let bar = tl.bar_len();
        tl.beat0 = tl.beat0.rem_euclid(bar);
        let (first, n) = Self::bars_range(tl.beat0, bar, duration);
        tl.first_bar = first;
        // light energy per bar: level and movement (strobes, chases), normalised to the track
        let raw: Vec<f32> = (0..n)
            .map(|i| {
                let t = tl.bar_time(first + i as i64);
                let (a, b) = (t.max(0.0), (t + bar).min(duration));
                0.6 * field.total_window(a, b) + 0.4 * (field.activity_window(a, b) * 4.0).min(1.0)
            })
            .collect();
        let mut sorted = raw.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let (lo, hi) = (sorted[sorted.len() / 20], sorted[(sorted.len() * 19 / 20).min(sorted.len() - 1)]);
        tl.bar_energy = raw.iter().map(|x| if hi - lo > 1e-4 { ((x - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.5 }).collect();

        if !show.sections.is_empty() && show.loop_beats.is_none() {
            tl.source = "show-sections";
            tl.sections = show.sections.iter().map(|s| Sec { kind: s.kind, start: show.to_ms(s.start) / 1000.0, end: show.to_ms(s.end) / 1000.0, energy: s.energy.clamp(0.0, 1.0) }).collect();
        } else {
            tl.sections = Self::sections_from_light(&tl);
        }
        tl.tidy();
        tl
    }

    /// 8-bar phrases labelled by the light's energy: the first is the intro, the last the outro, a
    /// jump up of a quarter is a drop, the phrase before it a build, low is a break.
    fn sections_from_light(tl: &Timeline) -> Vec<Sec> {
        let n = tl.bar_energy.len();
        let phrase = 8usize;
        let mean = |i: usize| {
            let j = (i + phrase).min(n);
            tl.bar_energy[i..j].iter().sum::<f32>() / (j - i).max(1) as f32
        };
        let starts: Vec<usize> = (0..n).step_by(phrase).collect();
        let e: Vec<f32> = starts.iter().map(|&i| mean(i)).collect();
        let mut kinds: Vec<SectionKind> = e
            .iter()
            .enumerate()
            .map(|(p, &x)| {
                let prev = if p > 0 { e[p - 1] } else { x };
                if x >= 0.6 && (x - prev >= 0.2 || (p > 0 && prev >= 0.6)) {
                    SectionKind::Drop
                } else if x < 0.3 {
                    SectionKind::Break
                } else {
                    SectionKind::Verse
                }
            })
            .collect();
        for p in 0..kinds.len() {
            if p + 1 < kinds.len() && kinds[p + 1] == SectionKind::Drop && kinds[p] != SectionKind::Drop && p > 0 {
                kinds[p] = SectionKind::Build;
            }
        }
        if let Some(k) = kinds.first_mut() {
            if *k != SectionKind::Drop {
                *k = SectionKind::Intro;
            }
        }
        if kinds.len() > 2 {
            let l = kinds.len() - 1;
            if kinds[l] != SectionKind::Drop {
                kinds[l] = SectionKind::Outro;
            }
        }
        let mut out: Vec<Sec> = Vec::new();
        for (p, &i) in starts.iter().enumerate() {
            let start = tl.bar_time(tl.first_bar + i as i64).max(0.0);
            match out.last_mut() {
                Some(l) if l.kind == kinds[p] => l.energy = l.energy.max(e[p]),
                _ => out.push(Sec { kind: kinds[p], start, end: start, energy: e[p] }),
            }
        }
        out
    }
}

/// The show's title, else the file name without extension and leading track number.
pub fn title_of(show: &Show) -> String {
    if let Some(t) = show.meta.title.as_deref().filter(|t| !t.trim().is_empty()) {
        return t.trim().to_string();
    }
    let stem = show
        .meta
        .track_path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_stem())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let t = stem.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', '-', ' ']).trim();
    if t.is_empty() {
        if stem.is_empty() {
            "Light show".into()
        } else {
            stem
        }
    } else {
        t.to_string()
    }
}
