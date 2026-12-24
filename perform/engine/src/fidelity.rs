//! [fidelity] The fidelity ledger: per deck and for the master, what is costing audio quality right
//! now, largest first, in engineering numbers (dBTP, LUFS, Hz, %, semitones, algorithm names).
//!
//! Inputs: the audio thread's snapshot (stretch state, key shift, stems, the `meter` true-peak / LUFS /
//! limiter meters), the decks' tracks (file rate), the output (device rate), the recorder (format), and
//! per track the source analysis the app sends (`summit_analysis::fidelity::SourceFidelity`, as JSON:
//! [`SourceFacts`] mirrors its fields). Built off the audio thread, a few times a second.
//!
//! Ranking: each line has a severity 0..1 from its numbers (the functions below) times a weight from
//! [`WEIGHTS`]: one table, documented judgement calls. score ≥ [`RED`] is red, ≥ [`AMBER`] amber,
//! below that the line is shown as information (the dot stays quiet). Scores are quantised to
//! [`SCORE_STEP`] before sorting and ties go by the table order, so the list does not reshuffle
//! when a number wobbles.

use serde::{Deserialize, Serialize};

use crate::state::{DeckSnap, Snapshot};

/// The source analysis of a deck's track (`summit_analysis::fidelity::SourceFidelity` JSON).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SourceFacts {
    pub codec: String,
    pub lossless: bool,
    pub bitrate_kbps: Option<f64>,
    pub label_kbps: Option<u32>,
    pub bitrate_mode: Option<String>,
    pub sample_rate: u32,
    pub bits: Option<u32>,
    pub channels: u16,
    pub cutoff_hz: Option<f64>,
    pub cutoff_drop_db: Option<f64>,
    pub bandwidth_hz: f64,
    pub transcode: Option<String>,
    pub sample_peak_dbfs: f64,
    pub true_peak_dbtp: f64,
    pub overs: u64,
    pub clipped_runs: u64,
    pub integrated_lufs: Option<f64>,
    pub lufs_source: Option<String>,
}

/// What the recorder is writing (from `RecordStatus`).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct RecFacts {
    /// "wav_f32" | "wav24" | "wav16" | "flac24" | "flac16"
    pub format: String,
    pub bits: u32,
    pub float: bool,
    pub ext: &'static str,
    pub sample_rate: u32,
    /// Recording an input device (external mixer) rather than Summit's master.
    pub input: bool,
}

impl RecFacts {
    pub fn from_status(s: &crate::record::RecordStatus) -> Option<RecFacts> {
        if !s.recording {
            return None;
        }
        use crate::record::Format::*;
        let (bits, float) = match s.format {
            WavF32 => (32, true),
            Wav24 | Flac24 => (24, false),
            Wav16 | Flac16 => (16, false),
        };
        let format = serde_json::to_value(s.format).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        Some(RecFacts {
            format,
            bits,
            float,
            ext: s.format.ext(),
            sample_rate: s.sample_rate,
            input: !matches!(s.source, crate::record::Source::Master),
        })
    }
}

/// Every kind of line. The order is the tie-break order (most fundamental first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    RecordClip,
    MasterOvers,
    Limiter,
    MasterHeadroom,
    OutputSrc,
    RecordFormat,
    SourceCutoff,
    SourceLossy,
    Stretch,
    KeyShift,
    Stems,
    Fx,
    SourceRate,
    SourceClip,
    ChannelHot,
    FileSrc,
    Varispeed,
}

/// Weights: how much a fully severe line of each kind costs (0..1). Judgement calls, in one place:
/// - `RecordClip` 1.0: samples over full scale in a 16/24-bit recording are flat-topped for good.
/// - `MasterOvers` 1.0: inter-sample overs on the master clip in every DAC, encoder and recording.
/// - `Limiter` 0.9: gain reduction by the look-ahead limiter; with it off, the soft clip (above −0.9
///   dBFS), a waveshaper: harmonic distortion.
/// - `MasterHeadroom` 0.5: master within 1 dB of 0 dBTP: one hot transition from overs.
/// - `OutputSrc` 0.8: the output resampler (device refuses the engine rate) is a
///   band-limited sinc: images and aliases below −80 dB, the last octave's top edge rounded off.
/// - `RecordFormat` 0.6: a 16-bit recording (dithered: steady hiss at −96 dBFS).
/// - `SourceCutoff` 0.8: a missing top octave can't be put back; most audible on hats and air.
/// - `SourceLossy` 0.6: lossy coding (pre-echo, swirl); small at 256–320 kbps.
/// - `Stretch` 0.7: phase-vocoder time-stretch (Signalsmith): smeared transients, phasey pads; grows
///   with the ratio.
/// - `KeyShift` 0.6: pitch shift through the same stretcher; formants move.
/// - `Stems` 0.6: separated audio (htdemucs): bleed and watery highs while any stem is off.
/// - `Fx` 0.5: effects in the path (the FX module reports its own severity).
/// - `SourceRate` 0.6: below 44.1 kHz or 16-bit.
/// - `SourceClip` 0.4: clipped / over-0-dBTP masters: already in the file, only gain can help.
/// - `ChannelHot` 0.4: a channel peaking over 0 dBTP before its fader.
/// - `FileSrc` 0.5: the file is converted to the engine rate at load (rubato FFT, offline): tiny.
/// - `Varispeed` 0.3: keylock off: the windowed-sinc resampler is clean; the key moves with tempo.
pub const WEIGHTS: &[(Kind, f64)] = &[
    (Kind::RecordClip, 1.0),
    (Kind::MasterOvers, 1.0),
    (Kind::Limiter, 0.9),
    (Kind::MasterHeadroom, 0.5),
    (Kind::OutputSrc, 0.8),
    (Kind::RecordFormat, 0.6),
    (Kind::SourceCutoff, 0.8),
    (Kind::SourceLossy, 0.6),
    (Kind::Stretch, 0.7),
    (Kind::KeyShift, 0.6),
    (Kind::Stems, 0.6),
    (Kind::Fx, 0.5),
    (Kind::SourceRate, 0.6),
    (Kind::SourceClip, 0.4),
    (Kind::ChannelHot, 0.4),
    (Kind::FileSrc, 0.5),
    (Kind::Varispeed, 0.3),
];
pub const AMBER: f64 = 0.20;
pub const RED: f64 = 0.55;
pub const SCORE_STEP: f64 = 0.05;

pub fn weight(k: Kind) -> f64 {
    WEIGHTS.iter().find(|(x, _)| *x == k).map(|(_, w)| *w).unwrap_or(0.5)
}

fn order(k: Kind) -> usize {
    WEIGHTS.iter().position(|(x, _)| *x == k).unwrap_or(usize::MAX)
}

/// Names of what runs (shown verbatim in the "why" popover).
pub const ALGO_STRETCH: &str = if cfg!(target_os = "android") { "Signalsmith Stretch, cheaper preset" } else { "Signalsmith Stretch, default preset: 120 ms block, 30 ms hop" };
pub const ALGO_VARISPEED: &str = "Kaiser-windowed sinc, 16 zero crossings";
pub const ALGO_OUTPUT_SRC: &str = "band-limited sinc";
pub const ALGO_FILE_SRC: &str = "rubato FFT resampler, offline at load";
pub const ALGO_STEMS: &str = "htdemucs (44.1 kHz)";

/// One line. Numbers per kind (the app formats them, EN/JA):
/// - `stretch`: value = signed stretch %, a = tempo ratio, text = algorithm
/// - `key_shift`: value = semitones (signed, fractional: the app shows st + cents)
/// - `varispeed`: value = signed tempo %, a = resulting pitch change in semitones, text = algorithm
/// - `stems`: value = stems muted (0..4), a = lowest stem level (0..1), text = model
/// - `fx`: value = severity, text = effect name
/// - `source_cutoff`: value = cutoff Hz, a = drop dB, text = transcode note (or null)
/// - `source_lossy`: value = kbps (avg), a = label kbps, text = codec, b = 1 for VBR
/// - `source_rate`: value = sample rate, a = bits
/// - `source_clip`: value = true peak dBTP, a = overs, b = clipped runs
/// - `channel_hot`: value = channel true peak dBTP (10 s)
/// - `file_src`: value = file rate, a = engine rate, text = algorithm
/// - `output_src`: value = engine rate, a = device rate, text = algorithm
/// - `master_overs`: value = master true peak dBTP (60 s), a = overs in the last 60 s, b = seconds since the last
/// - `master_headroom`: value = master true peak dBTP (60 s)
/// - `limiter`: value = soft-clip events in 60 s, a = ms limited
/// - `record_clip`: value = clip events in 60 s, a = bits
/// - `record_format`: value = bits, a = sample rate, text = "wav" | "flac", b = 1 for float
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub score: f64,
    /// "info" | "amber" | "red"
    pub level: &'static str,
    pub value: f64,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub text: Option<String>,
}

pub fn level_of(score: f64) -> &'static str {
    if score >= RED {
        "red"
    } else if score >= AMBER {
        "amber"
    } else {
        "info"
    }
}

fn item(kind: Kind, severity: f64, value: f64) -> Item {
    let score = (weight(kind) * severity.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    Item { kind, score, level: level_of(score), value, a: None, b: None, text: None }
}

impl Item {
    fn a(mut self, v: f64) -> Self {
        self.a = Some(v);
        self
    }
    fn b(mut self, v: f64) -> Self {
        self.b = Some(v);
        self
    }
    fn text(mut self, t: impl Into<String>) -> Self {
        self.text = Some(t.into());
        self
    }
}

/// Largest first: quantised score, then the table order (stable).
pub fn rank(items: &mut [Item]) {
    let q = |s: f64| (s / SCORE_STEP).round() as i64;
    items.sort_by(|x, y| q(y.score).cmp(&q(x.score)).then(order(x.kind).cmp(&order(y.kind))));
}

fn worst(items: &[Item]) -> &'static str {
    items.iter().map(|i| i.level).max_by_key(|l| match *l {
        "red" => 2,
        "amber" => 1,
        _ => 0,
    }).unwrap_or("info")
}

/// FX hook: the FX module (agent/fx) registers a function that lists the effects in deck `d`'s path,
/// each as (name, severity 0..1). Unset = no effects.
pub type FxHook = fn(&DeckSnap, usize) -> Vec<(String, f64)>;
pub static FX_HOOK: std::sync::OnceLock<FxHook> = std::sync::OnceLock::new();

// ------------------------------------------------------------------ severities

/// Source lines (also used by the library "why" view).
pub fn source_items(s: &SourceFacts, engine_rate: u32) -> Vec<Item> {
    let mut v = Vec::new();
    if let Some(c) = s.cutoff_hz {
        let mut sev = ((19_500.0 - c) / 5_000.0).clamp(0.0, 1.0);
        if s.transcode.is_some() {
            sev = sev.max(0.8);
        }
        if sev > 0.0 || s.transcode.is_some() {
            let mut it = item(Kind::SourceCutoff, sev, c).a(s.cutoff_drop_db.unwrap_or(0.0));
            it.text = s.transcode.clone();
            v.push(it);
        }
    }
    if !s.lossless && !s.codec.is_empty() {
        let k = s.bitrate_kbps.or(s.label_kbps.map(|x| x as f64)).unwrap_or(0.0);
        let sev = if k >= 250.0 {
            0.15
        } else if k >= 185.0 {
            0.35
        } else if k >= 125.0 {
            0.6
        } else if k > 0.0 {
            0.85
        } else {
            0.4
        };
        let mut it = item(Kind::SourceLossy, sev, k).text(s.codec.clone());
        it.a = s.label_kbps.map(|x| x as f64);
        if s.bitrate_mode.as_deref() == Some("vbr") {
            it.b = Some(1.0);
        }
        v.push(it);
    }
    if s.sample_rate > 0 && (s.sample_rate < 44_100 || s.bits.is_some_and(|b| b < 16)) {
        v.push(item(Kind::SourceRate, 0.6, s.sample_rate as f64).a(s.bits.unwrap_or(0) as f64));
    }
    if s.true_peak_dbtp > 0.0 || s.clipped_runs > 0 {
        let sev = (0.2 + s.clipped_runs as f64 / 500.0 + s.overs as f64 / 2_000.0).min(1.0);
        v.push(item(Kind::SourceClip, sev, s.true_peak_dbtp).a(s.overs as f64).b(s.clipped_runs as f64));
    }
    if s.sample_rate > 0 && s.sample_rate != engine_rate {
        v.push(item(Kind::FileSrc, 0.05, s.sample_rate as f64).a(engine_rate as f64).text(ALGO_FILE_SRC));
    }
    v
}

/// Live deck lines from the snapshot (no source lines). `file_rate`: the track's own rate (0 unknown).
pub fn deck_items(d: &DeckSnap, deck: usize, meters: &crate::meter::MeterSnap) -> Vec<Item> {
    let mut v = Vec::new();
    if !d.loaded {
        return v;
    }
    let pct = (d.tempo - 1.0) * 100.0;
    if d.stretching {
        // even at 0 % the stretcher is in the path (keylock on): a small cost
        let sev = 0.08 + pct.abs() / 10.0;
        v.push(item(Kind::Stretch, sev, pct).a(d.tempo).text(ALGO_STRETCH));
    } else if pct.abs() >= 0.05 {
        let st = 12.0 * d.tempo.max(1e-6).log2();
        v.push(item(Kind::Varispeed, 0.03 + pct.abs() / 100.0, pct).a(st).text(ALGO_VARISPEED));
    }
    if d.key_shift.abs() > 1e-6 {
        v.push(item(Kind::KeyShift, d.key_shift.abs() / 3.0, d.key_shift));
    }
    if d.stems.active {
        let muted = d.stems.on.iter().filter(|o| !**o).count();
        let low = d.stems.level.iter().zip(d.stems.on.iter()).map(|(l, o)| if *o { *l } else { 0.0 }).fold(1.0f32, f32::min);
        v.push(item(Kind::Stems, 0.6, muted as f64).a(low as f64).text(ALGO_STEMS));
    }
    if let Some(h) = FX_HOOK.get() {
        for (name, sev) in h(d, deck) {
            v.push(item(Kind::Fx, sev, sev).text(name));
        }
    }
    let tp = meters.tp_10s[deck] as f64;
    if meters.on && tp > 0.0 {
        v.push(item(Kind::ChannelHot, 0.3 + tp / 6.0, tp));
    }
    v
}

/// Master lines.
pub fn master_items(m: &crate::meter::MeterSnap, engine_rate: u32, device_rate: Option<u32>, rec: Option<&RecFacts>) -> Vec<Item> {
    let mut v = Vec::new();
    let mi = crate::meter::MASTER;
    if m.on {
        let tp = m.tp_60s[mi] as f64;
        let overs = m.overs_60s[mi];
        if overs > 0 {
            let sev = 0.6 + (overs as f64 / 20.0).min(0.4);
            let mut it = item(Kind::MasterOvers, sev, tp).a(overs as f64);
            if m.master_last_over_s.is_finite() {
                it.b = Some(m.master_last_over_s as f64);
            }
            v.push(it);
        } else if tp > -1.0 {
            v.push(item(Kind::MasterHeadroom, 0.5 + (tp + 1.0) / 2.0, tp));
        }
        if m.limiter_events_60s > 0 {
            // b = dB of gain reduction (the look-ahead limiter); 0 = the bare soft clip, which distorts.
            let gr = m.gr_db_60s as f64;
            let sev = if gr > 0.0 { (gr / 10.0).min(0.7) } else { 0.3 + (m.limited_ms_60s as f64 / 500.0).min(0.7) };
            v.push(item(Kind::Limiter, sev, m.limiter_events_60s as f64).a(m.limited_ms_60s as f64).b(gr));
        }
        if let Some(r) = rec {
            if !r.float && !r.input && m.clip_events_60s > 0 {
                v.push(item(Kind::RecordClip, 1.0, m.clip_events_60s as f64).a(r.bits as f64));
            }
        }
    }
    if let Some(dev) = device_rate {
        if dev != engine_rate {
            v.push(item(Kind::OutputSrc, 0.1, engine_rate as f64).a(dev as f64).text(ALGO_OUTPUT_SRC));
        }
    }
    if let Some(r) = rec {
        let sev = if r.bits <= 16 { 0.35 } else { 0.0 };
        let mut it = item(Kind::RecordFormat, sev, r.bits as f64).a(r.sample_rate as f64).text(r.ext);
        if r.float {
            it.b = Some(1.0);
        }
        v.push(it);
    }
    v
}

// ------------------------------------------------------------------ the ledger

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DeckLedger {
    pub deck: u8,
    pub loaded: bool,
    /// "info" (quiet dot) | "amber" | "red"
    pub level: &'static str,
    pub items: Vec<Item>,
    /// The deck's source analysis, when the app has sent it for this load.
    pub source: Option<SourceFacts>,
    /// File rate → engine rate (0 = unknown).
    pub file_rate: u32,
    /// Channel true peak (pre-fader), dBTP, last 10 s / 60 s.
    pub tp_10s: f32,
    pub tp_60s: f32,
    /// Automatic gain plus trim, dB.
    pub gain_db: f64,
    /// The part of it that leans on the master limiter (the track's peaks go this far past the ceiling), dB.
    pub lean_db: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MasterLedger {
    pub level: &'static str,
    pub items: Vec<Item>,
    pub tp_10s: f32,
    pub tp_60s: f32,
    pub overs_60s: u32,
    pub lufs_m: f32,
    pub lufs_s: f32,
    pub limiter_events_60s: u32,
    /// The limiter's gain reduction (dB), now and the most in 60 s.
    pub gr_db: f32,
    pub gr_db_60s: f32,
    pub engine_rate: u32,
    pub device_rate: Option<u32>,
    pub recording: Option<RecFacts>,
    pub meters_on: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Ledger {
    pub decks: Vec<DeckLedger>,
    pub master: MasterLedger,
}

/// Build the whole ledger. `sources[d]` = the source facts for deck d's current load; `file_rates[d]` its
/// decoded rate (0 unknown).
pub fn build(
    snap: &Snapshot,
    live: [bool; crate::command::DECKS],
    sources: &[Option<SourceFacts>; crate::command::DECKS],
    file_rates: [u32; crate::command::DECKS],
    engine_rate: u32,
    device_rate: Option<u32>,
    rec: Option<RecFacts>,
) -> Ledger {
    let m = &snap.meters;
    let decks = (0..crate::command::DECKS)
        .map(|d| {
            let s = &snap.decks[d];
            let loaded = live[d] && s.loaded;
            let mut items = if loaded { deck_items(s, d, m) } else { vec![] };
            let source = if loaded { sources[d].clone() } else { None };
            if let Some(src) = &source {
                items.extend(source_items(src, engine_rate));
            } else if loaded && file_rates[d] > 0 && file_rates[d] != engine_rate {
                items.push(item(Kind::FileSrc, 0.05, file_rates[d] as f64).a(engine_rate as f64).text(ALGO_FILE_SRC));
            }
            rank(&mut items);
            DeckLedger {
                deck: d as u8,
                loaded,
                level: worst(&items),
                items,
                source,
                file_rate: if loaded { file_rates[d] } else { 0 },
                tp_10s: m.tp_10s[d],
                tp_60s: m.tp_60s[d],
                gain_db: s.gain_db,
                lean_db: if loaded { s.lean_db } else { 0.0 },
            }
        })
        .collect();
    let mut items = master_items(m, engine_rate, device_rate, rec.as_ref());
    rank(&mut items);
    let mi = crate::meter::MASTER;
    Ledger {
        decks,
        master: MasterLedger {
            level: worst(&items),
            items,
            tp_10s: m.tp_10s[mi],
            tp_60s: m.tp_60s[mi],
            overs_60s: m.overs_60s[mi],
            lufs_m: m.lufs_m,
            lufs_s: m.lufs_s,
            limiter_events_60s: m.limiter_events_60s,
            gr_db: m.gr_db,
            gr_db_60s: m.gr_db_60s,
            engine_rate,
            device_rate,
            recording: rec,
            meters_on: m.on,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_cover_every_kind_once() {
        let all = [
            Kind::RecordClip, Kind::MasterOvers, Kind::Limiter, Kind::MasterHeadroom, Kind::OutputSrc, Kind::RecordFormat,
            Kind::SourceCutoff, Kind::SourceLossy, Kind::Stretch, Kind::KeyShift, Kind::Stems, Kind::Fx, Kind::SourceRate,
            Kind::SourceClip, Kind::ChannelHot, Kind::FileSrc, Kind::Varispeed,
        ];
        assert_eq!(WEIGHTS.len(), all.len());
        for k in all {
            assert_eq!(WEIGHTS.iter().filter(|(x, _)| *x == k).count(), 1, "{k:?}");
        }
    }

    fn deck(tempo: f64, keylock: bool) -> DeckSnap {
        DeckSnap { loaded: true, tempo, rate: tempo, stretching: keylock, keylock, ..Default::default() }
    }

    #[test]
    fn stretch_and_varispeed_lines() {
        let m = crate::meter::MeterSnap::default();
        let v = deck_items(&deck(1.092, true), 0, &m);
        assert_eq!(v[0].kind, Kind::Stretch);
        assert!((v[0].value - 9.2).abs() < 1e-9);
        assert_eq!(v[0].level, "red");
        assert_eq!(v[0].text.as_deref(), Some(ALGO_STRETCH));
        let v = deck_items(&deck(1.04, false), 0, &m);
        assert_eq!(v[0].kind, Kind::Varispeed);
        assert!((v[0].a.unwrap() - 12.0 * 1.04f64.log2()).abs() < 1e-9);
        assert_eq!(v[0].level, "info");
        // keylock at 0 %: the stretcher is still in the path, as information
        let v = deck_items(&deck(1.0, true), 0, &m);
        assert_eq!((v[0].kind, v[0].level), (Kind::Stretch, "info"));
    }

    #[test]
    fn ranking_is_stable() {
        let src = SourceFacts { codec: "mp3".into(), label_kbps: Some(320), bitrate_kbps: Some(320.0), sample_rate: 44_100, cutoff_hz: Some(16_000.0), cutoff_drop_db: Some(40.0), transcode: Some("320 kbps label…".into()), ..Default::default() };
        let m = crate::meter::MeterSnap::default();
        let mut base: Option<Vec<Kind>> = None;
        // stretch wobbling between 6.0 and 6.04 % with a key shift: the order never changes
        for k in 0..50 {
            let mut d = deck(1.06 + 0.0004 * (k % 3) as f64, true);
            d.key_shift = 1.0;
            let mut v = deck_items(&d, 0, &m);
            v.extend(source_items(&src, 48_000));
            rank(&mut v);
            let kinds: Vec<Kind> = v.iter().map(|i| i.kind).collect();
            match &base {
                None => base = Some(kinds),
                Some(b) => assert_eq!(b, &kinds),
            }
        }
        let b = base.unwrap();
        assert_eq!(b[0], Kind::SourceCutoff, "{b:?}"); // 0.8 × 0.8 = 0.64 (transcode)
        assert_eq!(b[1], Kind::Stretch); // 0.7 × 0.68 = 0.476
        assert_eq!(*b.last().unwrap(), Kind::FileSrc);
        // equal scores: the table order decides
        let mut v = vec![item(Kind::Stems, 0.5, 0.0), item(Kind::SourceLossy, 0.5, 0.0)];
        rank(&mut v);
        assert_eq!(v[0].kind, Kind::SourceLossy);
    }

    #[test]
    fn master_lines() {
        let mut m = crate::meter::MeterSnap { on: true, ..Default::default() };
        m.tp_60s[crate::meter::MASTER] = -0.3;
        let v = master_items(&m, 48_000, Some(48_000), None);
        assert_eq!((v[0].kind, v[0].level), (Kind::MasterHeadroom, "amber"));
        m.overs_60s[crate::meter::MASTER] = 4;
        m.tp_60s[crate::meter::MASTER] = 0.4;
        m.master_last_over_s = 3.0;
        let rec = RecFacts { format: "wav24".into(), bits: 24, float: false, ext: "wav", sample_rate: 48_000, input: false };
        m.clip_events_60s = 2;
        let mut v = master_items(&m, 48_000, Some(44_100), Some(&rec));
        rank(&mut v);
        let kinds: Vec<Kind> = v.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [Kind::RecordClip, Kind::MasterOvers, Kind::OutputSrc, Kind::RecordFormat]);
        assert_eq!(v[1].a, Some(4.0));
        assert_eq!(v[2].a, Some(44_100.0));
        assert_eq!(v[3].level, "info");
    }
}
