//! ANLZ analysis files (`ANLZ0000.DAT/.EXT/.2EX`) from Summit's own analysis, written with `rbox-anlz`.
//!
//! - DAT: path, VBR index, beat grid (PQTZ), mono previews (PWAV 400 columns, PWV2 100), hot and memory cues (PCOB).
//! - EXT: path, mono detail (PWV3, 150/s), cues again plus PCO2 (colours, names), PQT2, colour detail (PWV5) and
//!   preview (PWV4), song structure (PSSI) from Summit's phrases/sections.
//! - 2EX: path, 3-band detail (PWV7, 150/s) and preview (PWV6, 1200 columns), PWVC calibration.
//!
//! Every time is in the Pioneer timeline (`Track::pio`): beats, cues, and the waveforms (shifted by whole bins).
//! Value ranges follow a real rekordbox export (rekordcrate's `demo_tracks` fixture): PWV7 bytes up to ~127,
//! PWV6 ~43, PWV3/PWAV heights 0–31 (5 bits), PWV2 0–15.

use std::path::Path;

use rbox_anlz::*;

use crate::grid;
use crate::model::{Segment, Track};

pub const DETAIL_PER_SEC: f64 = 150.0;

/// Summit 3-band detail resampled to Pioneer's 150 bins/s in Pioneer time: `n` bins of (low, mid, high).
pub fn detail_bins(t: &Track, wf: Option<&(f64, Vec<u8>)>, duration_ms: f64) -> Vec<[u8; 3]> {
    let n = (duration_ms / 1000.0 * DETAIL_PER_SEC).ceil().max(1.0) as usize;
    let mut out = vec![[0u8; 3]; n];
    let Some((bps, data)) = wf else { return out };
    let src = data.len() / 3;
    if src == 0 || *bps <= 0.0 {
        return out;
    }
    let off = t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0);
    let ratio = bps / DETAIL_PER_SEC;
    for (i, o) in out.iter_mut().enumerate() {
        // Pioneer bin i covers [i, i+1)/150 s Pioneer = minus offset in Summit time.
        let t0 = (i as f64 / DETAIL_PER_SEC - off / 1000.0) * bps;
        let t1 = t0 + ratio;
        let a = t0.floor().max(0.0) as usize;
        let b = (t1.ceil() as isize).max(0) as usize;
        if t1 <= 0.0 || a >= src {
            continue;
        }
        for j in a..b.min(src).max(a + 1).min(src) {
            for k in 0..3 {
                o[k] = o[k].max(data[j * 3 + k]);
            }
        }
    }
    out
}

fn pool(bins: &[[u8; 3]], cols: usize) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; cols];
    if bins.is_empty() {
        return out;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let a = c * bins.len() / cols;
        let b = ((c + 1) * bins.len() / cols).max(a + 1).min(bins.len());
        for x in &bins[a.min(bins.len() - 1)..b] {
            for k in 0..3 {
                o[k] = o[k].max(x[k]);
            }
        }
    }
    out
}

fn peak(x: &[u8; 3]) -> u8 {
    x[0].max(x[1]).max(x[2])
}

/// 0..7: how much of the energy is high frequency (Pioneer draws brighter = more treble).
fn whiteness(x: &[u8; 3]) -> u8 {
    let s = x[0] as u32 + x[1] as u32 + x[2] as u32;
    if s == 0 {
        return 0;
    }
    ((x[2] as u32 * 2 + x[1] as u32) * 7 / (2 * s)).min(7) as u8
}

fn mono_col(x: &[u8; 3], max_h: u8) -> WaveformColumn {
    WaveformColumn::new().with_height(((peak(x) as u32 * (max_h as u32 + 1)) / 256) as u8).with_whiteness(whiteness(x))
}

fn rgb_detail(x: &[u8; 3]) -> WaveformColorDetailColumn {
    let m = peak(x).max(1) as u32;
    let c = |v: u8| ((v as u32 * 7 + m / 2) / m).min(7) as u8;
    // Pioneer RGB: lows red, mids green, highs blue.
    WaveformColorDetailColumn::new()
        .with_height((peak(x) as u32 * 32 / 256) as u8)
        .with_red(c(x[0]))
        .with_green(c(x[1]))
        .with_blue(c(x[2]))
}

fn rgb_preview(x: &[u8; 3]) -> WaveformColorPreviewColumn {
    let p = (peak(x) / 2) as i8;
    WaveformColorPreviewColumn {
        mono_max: p,
        mono_min: -p,
        energy_low_wide: x[0] / 2,
        energy_low: (x[0] as u32 * 110 / 255) as u8,
        energy_mid: (x[1] as u32 * 72 / 255) as u8,
        energy_high: (x[2] as u32 * 40 / 255) as u8,
    }
}

fn band3(x: &[u8; 3], scale_num: u32, scale_den: u32) -> Waveform3BandColumn {
    let f = |v: u8| (v as u32 * scale_num / scale_den) as u8;
    Waveform3BandColumn::new().with_low(f(x[0])).with_mid(f(x[1])).with_high(f(x[2]))
}

struct CueOut {
    hot: Option<u32>, // 1..8
    ms: u32,
    end: Option<u32>,
    name: String,
    rgb: Option<(u8, u8, u8)>,
}

fn cue_points(t: &Track) -> (Vec<CueOut>, Vec<CueOut>) {
    let rgb = |c: &Option<String>| -> Option<(u8, u8, u8)> {
        let s = c.as_deref()?.trim_start_matches('#');
        let v = u32::from_str_radix(s, 16).ok()?;
        (s.len() == 6).then_some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
    };
    let mut hot = vec![];
    let mut mem = vec![];
    for c in &t.cues {
        let o = CueOut {
            hot: (c.kind == "hot").then(|| c.slot.unwrap_or(0).clamp(0, 7) as u32 + 1),
            ms: t.pio(c.start_ms).max(0.0).round() as u32,
            end: c.end_ms.map(|e| t.pio(e).max(0.0).round() as u32),
            name: c.name.clone().unwrap_or_default(),
            rgb: rgb(&c.color),
        };
        if o.hot.is_some() {
            hot.push(o);
        } else {
            mem.push(o);
        }
    }
    hot.sort_by_key(|c| c.hot);
    mem.sort_by_key(|c| c.ms);
    (hot, mem)
}

fn pcob(list: &[CueOut], ty: CueListType) -> CueList {
    let n = list.len();
    let cues = list
        .iter()
        .enumerate()
        .map(|(i, c)| Cue {
            header: Header { tag: AnlzTag::Cue, size: 28, total_size: 56 },
            hot_cue: c.hot.unwrap_or(0),
            status: CueStatus::Disabled,
            order_first: if i == 0 { 0xffff } else { (i - 1) as u16 },
            order_last: if i + 1 == n { 0xffff } else { (i + 1) as u16 },
            cue_type: if c.end.is_some() { CueType::Loop } else { CueType::Point },
            time: c.ms,
            loop_time: c.end.unwrap_or(0xffff_ffff),
            u4: 0,
            u5: 0,
            u6: 0,
            u7: 0,
        })
        .collect();
    let mut l = CueList::new(ty, cues);
    if ty_is_memory(&l.list_type) {
        l.memory_count = n as i32;
    }
    l
}

fn ty_is_memory(t: &CueListType) -> bool {
    matches!(t, CueListType::MemoryCues)
}

fn pco2(list: &[CueOut], ty: CueListType) -> ExtendedCueList {
    let cues = list
        .iter()
        .map(|c| ExtendedCue {
            header: Header { tag: AnlzTag::ExtendedCue, size: 16, total_size: 0 },
            hot_cue: c.hot.unwrap_or(0),
            cue_type: if c.end.is_some() { CueType::Loop } else { CueType::Point },
            time: c.ms,
            loop_time: c.end.unwrap_or(0xffff_ffff),
            color: ColorIndex::None,
            u3: 0,
            u4: 0,
            u5: 0,
            loop_numerator: 0,
            loop_denominator: 0,
            comment: AnlzString::with_padding(c.name.clone(), 1),
            hot_cue_color_index: 0,
            hot_cue_color_rgb: if c.hot.is_some() { c.rgb.unwrap_or((0, 0, 0)) } else { (0, 0, 0) },
            trailing_data: vec![0; 20],
        })
        .collect();
    ExtendedCueList::new(ty, cues)
}

/// Song structure from Summit's segments: one entry per phrase (sections give intro/outro, kinds give the rest).
/// Mood "High" (Intro / Up / Down / Chorus / Outro) suits the dance music Summit analyses.
pub fn song_structure(beats: &[grid::Beat], segs: &[Segment], t: &Track) -> Option<SongStructure> {
    if beats.is_empty() {
        return None;
    }
    let beat_at = |ms: f64| -> u16 {
        let i = beats.partition_point(|b| b.ms < ms - 1.0);
        (i.min(beats.len() - 1) + 1) as u16
    };
    let sections: Vec<&Segment> = segs.iter().filter(|s| s.level == "section").collect();
    let mut phrases: Vec<&Segment> = segs.iter().filter(|s| s.level == "phrase").collect();
    if phrases.is_empty() {
        phrases = sections.clone();
    }
    if phrases.is_empty() {
        return None;
    }
    let kind_for = |s: &Segment| -> u16 {
        let k = s.kind.clone().or_else(|| {
            let mid = (s.start_ms + s.end_ms) / 2.0;
            sections.iter().find(|x| x.start_ms <= mid && mid < x.end_ms).and_then(|x| x.kind.clone())
        });
        match k.as_deref() {
            Some("intro") => 1,
            Some("build") | Some("verse") | Some("bridge") => 2,
            Some("break") => 3,
            Some("drop") | Some("chorus") => 5,
            Some("outro") => 6,
            _ => 2,
        }
    };
    let mut out: Vec<Phrase> = vec![];
    for s in &phrases {
        let beat = beat_at(t.pio(s.start_ms));
        if out.last().map(|p| p.beat >= beat).unwrap_or(false) {
            continue;
        }
        out.push(Phrase {
            index: out.len() as u16 + 1,
            beat,
            kind: kind_for(s),
            u1: 0,
            k1: 0,
            u2: 0,
            k2: 0,
            u3: 0,
            b: 0,
            beat2: 0,
            beat3: 0,
            beat4: 0,
            u4: 0,
            k3: 0,
            u5: 0,
            fill: 0,
            beat_fill: 0,
        });
    }
    let end_beat = phrases.last().map(|s| beat_at(t.pio(s.end_ms))).unwrap_or(1).max(out.last().map(|p| p.beat).unwrap_or(1));
    let data = SongStructureData { mood: Mood::High, u1: 0, u2: 0, end_beat, u3: 0, bank: Bank::Default, u4: 0, phrases: out };
    Some(SongStructure::new(0, true, data)) // version 0, masked: as the rekordbox 6 fixture
}

/// Build the three files in `dir` (created by the caller). `usb_path` is the audio path on the stick
/// ("/Contents/…"). `vbr`: PVBR index for MP3s.
pub fn write(
    dir: &Path,
    usb_path: &str,
    t: &Track,
    wf: Option<&(f64, Vec<u8>)>,
    segs: &[Segment],
    total_samples: u32,
) -> Result<()> {
    let dur = t.duration_ms.unwrap_or(0) as f64 + t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0).max(0.0);
    let beats = t
        .grid
        .as_ref()
        .map(|g| grid::beats(g, t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0), dur))
        .unwrap_or_default();
    let pq: Vec<Beat> = beats
        .iter()
        .map(|b| Beat { beat_number: b.beat_in_bar as u16, tempo: (b.bpm * 100.0).round() as u16, time: b.ms.round() as u32 })
        .collect();
    let bins = detail_bins(t, wf, dur);
    let (hot, mem) = cue_points(t);
    let path = rbox_anlz::Path::new(usb_path);

    // ---- DAT
    let mut dat = Anlz::new_dat(dir.join("ANLZ0000.DAT"))?;
    dat.push_section(Section { tag: AnlzTag::Path, content: Content::Path(path.clone()) })?;
    dat.push_section(Section {
        tag: AnlzTag::VBR,
        content: Content::VBR(VBR { u1: 0, index: [0; 400], u2: total_samples }),
    })?;
    if !pq.is_empty() {
        dat.push_section(Section { tag: AnlzTag::BeatGrid, content: Content::BeatGrid(BeatGrid::new(pq.clone())) })?;
    }
    let pwav: Vec<WaveformColumn> = pool(&bins, 400).iter().map(|x| mono_col(x, 31)).collect();
    dat.push_section(Section { tag: AnlzTag::WaveformPreview, content: Content::WaveformPreview(WaveformPreview::new(pwav)) })?;
    let pwv2: Vec<TinyWaveformColumn> =
        pool(&bins, 100).iter().map(|x| TinyWaveformColumn::new().with_height((peak(x) as u32 * 16 / 256) as u8)).collect();
    dat.push_section(Section { tag: AnlzTag::TinyWaveformPreview, content: Content::TinyWaveformPreview(TinyWaveformPreview::new(pwv2)) })?;
    dat.push_section(Section { tag: AnlzTag::CueList, content: Content::CueList(pcob(&hot, CueListType::HotCues)) })?;
    dat.push_section(Section { tag: AnlzTag::CueList, content: Content::CueList(pcob(&mem, CueListType::MemoryCues)) })?;
    dat.dump()?;

    // ---- EXT
    let mut ext = Anlz::new_ext(dir.join("ANLZ0000.EXT"))?;
    ext.push_section(Section { tag: AnlzTag::Path, content: Content::Path(path.clone()) })?;
    let pwv3: Vec<WaveformColumn> = bins.iter().map(|x| mono_col(x, 31)).collect();
    ext.push_section(Section { tag: AnlzTag::WaveformDetail, content: Content::WaveformDetail(WaveformDetail::new(pwv3)) })?;
    ext.push_section(Section { tag: AnlzTag::CueList, content: Content::CueList(pcob(&hot, CueListType::HotCues)) })?;
    ext.push_section(Section { tag: AnlzTag::CueList, content: Content::CueList(pcob(&mem, CueListType::MemoryCues)) })?;
    ext.push_section(Section { tag: AnlzTag::ExtendedCueList, content: Content::ExtendedCueList(pco2(&hot, CueListType::HotCues)) })?;
    ext.push_section(Section { tag: AnlzTag::ExtendedCueList, content: Content::ExtendedCueList(pco2(&mem, CueListType::MemoryCues)) })?;
    if pq.len() >= 2 {
        let checksum = pq.iter().fold(0u32, |a, b| a.wrapping_add(b.beat_number as u32).wrapping_add(b.tempo as u32).wrapping_add(b.time));
        let ext_beats: Vec<ExtBeat> = beats
            .iter()
            .map(|b| ExtBeat { microseconds: (((b.ms - b.ms.round()) * 1000.0).round() as i32).rem_euclid(1000) as u16 })
            .collect();
        let g = ExtendedBeatGrid::new(0x0100_0002, [pq[0].clone(), pq[pq.len() - 1].clone()], ext_beats, checksum);
        ext.push_section(Section { tag: AnlzTag::ExtendedBeatGrid, content: Content::ExtendedBeatGrid(g) })?;
    }
    let pwv5: Vec<WaveformColorDetailColumn> = bins.iter().map(rgb_detail).collect();
    ext.push_section(Section { tag: AnlzTag::WaveformColorDetail, content: Content::WaveformColorDetail(WaveformColorDetail::new(pwv5)) })?;
    let pwv4: Vec<WaveformColorPreviewColumn> = pool(&bins, 1200).iter().map(rgb_preview).collect();
    ext.push_section(Section { tag: AnlzTag::WaveformColorPreview, content: Content::WaveformColorPreview(WaveformColorPreview::new(pwv4)) })?;
    if let Some(ss) = song_structure(&beats, segs, t) {
        ext.push_section(Section { tag: AnlzTag::SongStructure, content: Content::SongStructure(ss) })?;
    }
    ext.dump()?;

    // ---- 2EX
    let mut ex2 = Anlz::new_2ex(dir.join("ANLZ0000.2EX"))?;
    ex2.push_section(Section { tag: AnlzTag::Path, content: Content::Path(path) })?;
    let pwv7: Vec<Waveform3BandColumn> = bins.iter().map(|x| band3(x, 1, 2)).collect();
    ex2.push_section(Section { tag: AnlzTag::Waveform3BandDetail, content: Content::Waveform3BandDetail(Waveform3BandDetail::new(pwv7)) })?;
    let pwv6: Vec<Waveform3BandColumn> = pool(&bins, 1200).iter().map(|x| band3(x, 1, 6)).collect();
    ex2.push_section(Section { tag: AnlzTag::Waveform3BandPreview, content: Content::Waveform3BandPreview(Waveform3BandPreview::new(pwv6)) })?;
    ex2.push_section(Section {
        tag: AnlzTag::Waveform3BandCalibration,
        content: Content::Waveform3BandCalibration(Waveform3BandCalibration { low_gain: 100, mid_gain: 100, high_gain: 100 }),
    })?;
    ex2.dump()?;
    Ok(())
}
