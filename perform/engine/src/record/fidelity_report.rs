//! [fidelity] The recording's fidelity report (in `<name>.tracklist.json` as `fidelity`): measured on
//! the recorded audio itself (BS.1770 integrated loudness, true peak, inter-sample overs, samples over
//! full scale) plus the live ledger sampled every second, condensed into the worst moments with
//! timestamps. Built on the recorder's writer thread, never the audio thread.

use serde::{Deserialize, Serialize};

use crate::fidelity::{Kind, Ledger};
use crate::meter::TruePeak;

/// Moments kept in the report.
pub const WORST: usize = 12;
/// Two samples of the same line closer than this (s) are one moment.
const MERGE_GAP_S: f64 = 3.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Moment {
    /// Seconds into the recording: start and end of the span.
    pub t: f64,
    pub end: f64,
    /// The ledger line (snake_case `fidelity::Kind`).
    pub kind: String,
    /// Deck 0..3, or None for the master.
    pub deck: Option<u8>,
    /// Worst score in the span, and the line's numbers there (same meaning as in the live ledger).
    pub score: f64,
    pub level: String,
    pub value: f64,
    #[serde(default)]
    pub a: Option<f64>,
    #[serde(default)]
    pub b: Option<f64>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct FidelityReport {
    /// BS.1770 integrated loudness of the recording, LUFS (gated), and its true peak, dBTP.
    pub integrated_lufs: f64,
    pub true_peak_dbtp: f64,
    pub sample_peak_dbfs: f64,
    /// Inter-sample overs (oversampled > 0 dBTP, rising edges) in the recorded audio.
    pub overs: u64,
    /// Samples over full scale (rising edges): clipped in a 16/24-bit file.
    pub clip_events: u64,
    /// Seconds the ledger was red / amber anywhere.
    pub red_s: f64,
    pub amber_s: f64,
    /// Worst moments, worst first.
    pub worst: Vec<Moment>,
    /// The format written ("wav24", ...), and whether it is integer (clip events are permanent).
    pub format: String,
    pub integer: bool,
}

/// Accumulates while recording.
pub struct ReportBuilder {
    sr: f64,
    tp: TruePeak,
    tp_max: f32,
    sp_max: f32,
    over: bool,
    clip: bool,
    overs: u64,
    clips: u64,
    // loudness: 100 ms sub-blocks of K-weighted energy
    k: crate::meter::KWeight,
    sub_acc: f64,
    sub_n: usize,
    sub_len: usize,
    subs: Vec<f64>,
    frames: u64,
    // per-second audio events (overs / clips this second), flushed into moments
    sec_overs: u32,
    sec_clips: u32,
    sec_tp: f32,
    spans: Vec<Moment>,
    red_s: f64,
    amber_s: f64,
    format: String,
    integer: bool,
}

impl ReportBuilder {
    pub fn new(sample_rate: u32, format: String, integer: bool) -> ReportBuilder {
        ReportBuilder {
            sr: sample_rate.max(1) as f64,
            tp: TruePeak::default(),
            tp_max: 0.0,
            sp_max: 0.0,
            over: false,
            clip: false,
            overs: 0,
            clips: 0,
            k: crate::meter::KWeight::new(sample_rate),
            sub_acc: 0.0,
            sub_n: 0,
            sub_len: (sample_rate / 10).max(1) as usize,
            subs: Vec::new(),
            frames: 0,
            sec_overs: 0,
            sec_clips: 0,
            sec_tp: 0.0,
            spans: Vec::new(),
            red_s: 0.0,
            amber_s: 0.0,
            format,
            integer,
        }
    }

    /// Recorded audio: interleaved, `stride` values per frame, the stereo pair at `off`.
    pub fn audio(&mut self, x: &[f32], stride: usize, off: usize) {
        for f in x.chunks_exact(stride) {
            let (l, r) = (f[off], f[off + 1]);
            let t = self.tp.push(l, r);
            let sp = l.abs().max(r.abs());
            self.sp_max = self.sp_max.max(sp);
            let tpk = t.max(sp);
            self.tp_max = self.tp_max.max(tpk);
            self.sec_tp = self.sec_tp.max(tpk);
            let o = tpk > 1.0;
            if o && !self.over {
                self.overs += 1;
                self.sec_overs += 1;
            }
            self.over = o;
            let c = sp > 1.0;
            if c && !self.clip {
                self.clips += 1;
                self.sec_clips += 1;
            }
            self.clip = c;
            self.sub_acc += self.k.energy(l, r) as f64;
            self.sub_n += 1;
            if self.sub_n == self.sub_len {
                self.subs.push(self.sub_acc / self.sub_n as f64);
                self.sub_acc = 0.0;
                self.sub_n = 0;
            }
            self.frames += 1;
            if self.frames % self.sr as u64 == 0 {
                self.flush_second();
            }
        }
    }

    fn flush_second(&mut self) {
        let t = self.frames as f64 / self.sr - 1.0;
        let tp_db = 20.0 * (self.sec_tp.max(1e-10) as f64).log10();
        if self.sec_clips > 0 && self.integer {
            self.note(t, Kind::RecordClip, None, 1.0, self.sec_clips as f64, None, None);
        }
        if self.sec_overs > 0 {
            let sev = 0.6 + (self.sec_overs as f64 / 20.0).min(0.4);
            self.note(t, Kind::MasterOvers, None, sev * crate::fidelity::weight(Kind::MasterOvers), tp_db, Some(self.sec_overs as f64), None);
        }
        self.sec_overs = 0;
        self.sec_clips = 0;
        self.sec_tp = 0.0;
    }

    /// The live ledger at `t` seconds into the recording (sampled about once a second): amber and red
    /// lines become moments; red/amber seconds are counted. Master overs come from the audio itself.
    pub fn ledger(&mut self, t: f64, l: &Ledger, dt: f64) {
        let mut worst = "info";
        let mut lines: Vec<(Option<u8>, &crate::fidelity::Item)> = Vec::new();
        for d in l.decks.iter().filter(|d| d.loaded) {
            for it in &d.items {
                lines.push((Some(d.deck), it));
            }
        }
        for it in &l.master.items {
            if !matches!(it.kind, Kind::MasterOvers | Kind::RecordClip) {
                lines.push((None, it));
            }
        }
        let mut notes = Vec::new();
        for (deck, it) in lines {
            if it.level == "info" {
                continue;
            }
            if it.level == "red" || worst == "info" {
                worst = it.level;
            }
            notes.push((deck, it.clone()));
        }
        for (deck, it) in notes {
            self.note(t, it.kind, deck, it.score, it.value, it.a, it.text.clone());
            if let Some(m) = self.spans.last_mut() {
                m.b = it.b.or(m.b);
            }
        }
        match worst {
            "red" => self.red_s += dt,
            "amber" => self.amber_s += dt,
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, t: f64, kind: Kind, deck: Option<u8>, score: f64, value: f64, a: Option<f64>, text: Option<String>) {
        let name = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        if let Some(m) = self.spans.iter_mut().rev().find(|m| m.kind == name && m.deck == deck && t - m.end <= MERGE_GAP_S) {
            m.end = m.end.max(t);
            if score > m.score {
                m.score = score;
                m.level = crate::fidelity::level_of(score).into();
                m.value = value;
                m.a = a;
                m.text = text;
            } else if kind == Kind::MasterOvers || kind == Kind::RecordClip {
                // events add up over the span
                m.a = Some(m.a.unwrap_or(0.0) + a.unwrap_or(0.0));
                m.value = m.value.max(value);
            }
            return;
        }
        self.spans.push(Moment { t, end: t, kind: name, deck, score, level: crate::fidelity::level_of(score).into(), value, a, b: None, text });
    }

    pub fn finish(mut self) -> FidelityReport {
        if self.frames % self.sr as u64 != 0 {
            self.flush_second();
        }
        let mut worst = self.spans.clone();
        worst.sort_by(|x, y| y.score.partial_cmp(&x.score).unwrap_or(std::cmp::Ordering::Equal).then(x.t.partial_cmp(&y.t).unwrap_or(std::cmp::Ordering::Equal)));
        worst.truncate(WORST);
        let r2 = |x: f64| (x * 100.0).round() / 100.0; // display precision; JSON round-trips exactly
        let db = |x: f32| r2(20.0 * (x.max(1e-10) as f64).log10());
        for m in worst.iter_mut() {
            m.score = (m.score * 1000.0).round() / 1000.0;
            m.value = r2(m.value);
            m.a = m.a.map(r2);
            m.b = m.b.map(r2);
        }
        FidelityReport {
            integrated_lufs: r2(integrated(&self.subs)),
            true_peak_dbtp: db(self.tp_max),
            sample_peak_dbfs: db(self.sp_max),
            overs: self.overs,
            clip_events: self.clips,
            red_s: r2(self.red_s),
            amber_s: r2(self.amber_s),
            worst,
            format: self.format,
            integer: self.integer,
        }
    }
}

/// BS.1770 integrated loudness from 100 ms sub-block energies (400 ms blocks, 75 % overlap, −70 LUFS
/// absolute and −10 LU relative gates).
pub fn integrated(subs: &[f64]) -> f64 {
    let lufs = |p: f64| -0.691 + 10.0 * p.max(1e-20).log10();
    if subs.len() < 4 {
        return -70.0;
    }
    let blocks: Vec<f64> = (0..=subs.len() - 4).map(|i| subs[i..i + 4].iter().sum::<f64>() / 4.0).collect();
    let abs: Vec<f64> = blocks.into_iter().filter(|&p| lufs(p) > -70.0).collect();
    if abs.is_empty() {
        return -70.0;
    }
    let m = abs.iter().sum::<f64>() / abs.len() as f64;
    let gate = lufs(m) - 10.0;
    let kept: Vec<f64> = abs.into_iter().filter(|&p| lufs(p) > gate).collect();
    if kept.is_empty() {
        return lufs(m);
    }
    lufs(kept.iter().sum::<f64>() / kept.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_finds_overs_and_loudness() {
        let sr = 48_000;
        let mut b = ReportBuilder::new(sr, "wav24".into(), true);
        // 10 s of −20 dBFS 997 Hz, then 1 s at +1 dBTP (fs/4 at 45°), then 5 s quiet again
        let mk = |f: f64, amp: f64, secs: f64, ph: f64| -> Vec<f32> {
            (0..(secs * sr as f64) as usize).flat_map(|i| {
                let v = (amp * (2.0 * std::f64::consts::PI * f * i as f64 / sr as f64 + ph).sin()) as f32;
                [v, v, 0.0, 0.0]
            }).collect()
        };
        b.audio(&mk(997.0, 0.1, 10.0, 0.0), 4, 0);
        b.audio(&mk(12_000.0, 10f64.powf(1.0 / 20.0), 1.0, std::f64::consts::FRAC_PI_4), 4, 0);
        b.audio(&mk(997.0, 0.1, 5.0, 0.0), 4, 0);
        let r = b.finish();
        assert!((r.true_peak_dbtp - 1.0).abs() < 0.25, "{}", r.true_peak_dbtp);
        assert!(r.overs >= 1);
        assert_eq!(r.clip_events, 0, "sample peaks stay under 0 dBFS");
        // the −10 LU relative gate drops the −20 LUFS parts: the loud second decides (+1 dBTP at 12 kHz,
        // +4 dB of K-weighting there, −3 dB for a sine's RMS: ≈ +3 LUFS)
        assert!(r.integrated_lufs > 2.0 && r.integrated_lufs < 4.5, "{}", r.integrated_lufs);
        assert_eq!(r.worst[0].kind, "master_overs");
        assert!((r.worst[0].t - 10.0).abs() <= 1.0, "{:?}", r.worst[0]);
    }

    #[test]
    fn ledger_lines_merge_into_spans() {
        let mut b = ReportBuilder::new(1000, "flac24".into(), true);
        let snap = crate::state::Snapshot::default();
        let mut s = snap;
        s.decks[0].loaded = true;
        s.decks[0].stretching = true;
        s.decks[0].tempo = 1.09;
        let src = Default::default();
        for t in 0..20 {
            let l = crate::fidelity::build(&s, std::array::from_fn(|d| d == 0), &src, [0; crate::command::DECKS], 48_000, None, None);
            b.ledger(t as f64, &l, 1.0);
        }
        s.decks[0].tempo = 1.0;
        s.decks[0].stretching = false;
        for t in 20..30 {
            let l = crate::fidelity::build(&s, std::array::from_fn(|d| d == 0), &src, [0; crate::command::DECKS], 48_000, None, None);
            b.ledger(t as f64, &l, 1.0);
        }
        let r = b.finish();
        assert_eq!(r.worst.len(), 1, "{:?}", r.worst);
        let m = &r.worst[0];
        assert_eq!((m.kind.as_str(), m.deck, m.t, m.end), ("stretch", Some(0), 0.0, 19.0));
        assert!((m.value - 9.0).abs() < 1e-6);
        assert_eq!(r.red_s, 20.0);
    }
}
