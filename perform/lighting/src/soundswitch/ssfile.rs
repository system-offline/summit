//! SoundSwitch per-track scripts (`{GUID}.ssfile`) → [`Show`], and `SoundSwitchTrackMap.bin`
//! (GUID → title, artist, path) to find a track's script.
//!
//! Decoded (see research/ssfile.py): per fixture instance a block
//! `u32 fixture_id, 4, 1, 1, 0, u32 n, n × {u32 type ≤ 8, u32 t_ms, u32 t2_ms, u32 value (0..u32::MAX → 0..1), u8 flag}`
//! (intensity keyframes, linear between keys; steps are two keys 1 ms apart), then somewhere before
//! the next block `u32 k, k × {u32 1, u32 2, u32 1, u32 start_ms, u32 end_ms, u8[8] colour A, u8[8] colour B}`
//! (colour clips fading A → B; colour bytes R, G, B, ?, W, Amber, UV, pad).
//!
//! TODO(strobe): `SSStrobeTrackClipData` clips are not decoded; strobes in scripts are dropped.
//! TODO(movement): `SSPositionTrackClipData` (position GUID + f64 params) and gobo/effect/attribute
//! clips are not decoded; movers and effect fixtures stay at their channel defaults.

use std::path::{Path, PathBuf};

use super::container::{check, guid_string, u32_at};
use crate::show::{Color, Cue, GroupTrack, Show, ShowMeta, Timebase};
use crate::venue::Venue;

#[derive(Clone, Debug, Default)]
pub struct FixtureScript {
    pub fixture_id: u32,
    /// (ms, 0..1)
    pub intensity: Vec<(u32, f32)>,
    /// (start ms, end ms, colour A, colour B)
    pub colour: Vec<(u32, u32, [u8; 8], [u8; 8])>,
}

fn block_at(b: &[u8], o: usize, ids: &[u32]) -> Option<(FixtureScript, usize)> {
    let fid = u32_at(b, o)?;
    if !ids.contains(&fid) {
        return None;
    }
    if (u32_at(b, o + 4)?, u32_at(b, o + 8)?, u32_at(b, o + 12)?, u32_at(b, o + 16)?) != (4, 1, 1, 0) {
        return None;
    }
    let n = u32_at(b, o + 20)? as usize;
    if n == 0 || n >= 100_000 {
        return None;
    }
    let mut p = o + 24;
    let mut prev = 0u32;
    let mut keys = Vec::with_capacity(n);
    for _ in 0..n {
        let ty = u32_at(b, p)?;
        let t1 = u32_at(b, p + 4)?;
        let t2 = u32_at(b, p + 8)?;
        let v = u32_at(b, p + 12)?;
        b.get(p + 16)?;
        if ty > 8 || t1 < prev || t2 < t1 {
            return None;
        }
        keys.push((t1, (v as f64 / u32::MAX as f64) as f32));
        prev = t1;
        p += 17;
    }
    Some((FixtureScript { fixture_id: fid, intensity: keys, colour: vec![] }, p))
}

/// Decode the blocks of the given fixture ids (one venue's; scripts hold every venue's fixtures).
pub fn decode(b: &[u8], ids: &[u32]) -> Result<Vec<FixtureScript>, String> {
    check(b)?;
    let mut blocks: Vec<(usize, FixtureScript, usize)> = vec![];
    let mut o = 16;
    while o + 24 < b.len() {
        if let Some((fs, end)) = block_at(b, o, ids) {
            blocks.push((o, fs, end));
            o = end;
            continue;
        }
        o += 1;
    }
    let starts: Vec<usize> = blocks.iter().map(|x| x.0).collect();
    let mut out = vec![];
    for (k, (_, mut fs, end)) in blocks.into_iter().enumerate() {
        let limit = starts.get(k + 1).copied().unwrap_or(b.len());
        let mut p = end;
        while p + 40 < limit {
            let n = u32_at(b, p).unwrap_or(0) as usize;
            if n > 0 && n < 5000 && (u32_at(b, p + 4), u32_at(b, p + 8), u32_at(b, p + 12)) == (Some(1), Some(2), Some(1)) {
                let mut q = p + 4;
                for _ in 0..n {
                    let (Some(x), Some(z), Some(s), Some(e)) = (u32_at(b, q), u32_at(b, q + 8), u32_at(b, q + 12), u32_at(b, q + 16)) else {
                        break;
                    };
                    if (x, z) != (1, 1) || e < s || q + 36 > b.len() {
                        break;
                    }
                    let a: [u8; 8] = b[q + 20..q + 28].try_into().unwrap();
                    let c: [u8; 8] = b[q + 28..q + 36].try_into().unwrap();
                    fs.colour.push((s, e, a, c));
                    q += 36;
                }
                break;
            }
            p += 1;
        }
        out.push(fs);
    }
    // a fixture can appear once per venue in the file; keep the first block per id
    let mut seen = std::collections::HashSet::new();
    out.retain(|f| seen.insert(f.fixture_id));
    Ok(out)
}

fn ss_color(c: &[u8; 8]) -> Color {
    Color { r: c[0], g: c[1], b: c[2], w: c[4], a: c[5], uv: c[6] }
}

fn intensity_at(keys: &[(u32, f32)], t: f64) -> f32 {
    let i = keys.partition_point(|k| k.0 as f64 <= t);
    if i == 0 {
        return 0.0;
    }
    if i >= keys.len() {
        return keys[keys.len() - 1].1;
    }
    let (t0, v0) = keys[i - 1];
    let (t1, v1) = keys[i];
    if t1 == t0 {
        v0
    } else {
        v0 + (v1 - v0) * ((t - t0 as f64) / (t1 - t0) as f64) as f32
    }
}

/// Convert decoded fixture scripts into a show (timebase ms, one `fixture:<id>` track per fixture).
/// Intensity keys and colour clip bounds become cue boundaries; within each cue intensity and colour
/// are linear, which reproduces the script exactly at every instant.
pub fn to_show(scripts: &[FixtureScript], meta: ShowMeta) -> Show {
    let mut show = Show::new(meta);
    show.timebase = Timebase::Ms;
    let mut max_t = 0.0f64;
    for fs in scripts {
        let mut bps: Vec<u32> = fs.intensity.iter().map(|k| k.0).collect();
        for c in &fs.colour {
            bps.push(c.0);
            bps.push(c.1);
        }
        bps.sort_unstable();
        bps.dedup();
        let mut cues = vec![];
        let mut ci = 0usize; // colour clips are in time order
        let mut clips = fs.colour.clone();
        clips.sort_by_key(|c| c.0);
        for w in bps.windows(2) {
            let (a, b) = (w[0] as f64, w[1] as f64);
            let i0 = intensity_at(&fs.intensity, a);
            let i1 = intensity_at(&fs.intensity, b - 1e-6);
            while ci < clips.len() && (clips[ci].1 as f64) <= a {
                ci += 1;
            }
            let clip = clips.get(ci).filter(|c| (c.0 as f64) <= a && a < c.1 as f64);
            let (c0, c1) = match clip {
                Some(c) => {
                    let len = (c.1 - c.0).max(1) as f64;
                    let ca = ss_color(&c.2).to_f();
                    let cb = ss_color(&c.3).to_f();
                    let at = |t: f64| {
                        let x = ((t - c.0 as f64) / len).clamp(0.0, 1.0) as f32;
                        let mut o = [0u8; 6];
                        for k in 0..6 {
                            o[k] = (ca[k] + (cb[k] - ca[k]) * x).round() as u8;
                        }
                        Color { r: o[0], g: o[1], b: o[2], w: o[3], a: o[4], uv: o[5] }
                    };
                    (at(a), at(b))
                }
                None => (Color::BLACK, Color::BLACK),
            };
            if i0 == 0.0 && i1 == 0.0 {
                continue;
            }
            cues.push(Cue {
                start: a,
                end: b,
                color: c0,
                color_to: if c1 != c0 { Some(c1) } else { None },
                intensity: i0,
                intensity_to: if (i1 - i0).abs() > 1e-6 { Some(i1) } else { None },
                fade_in: 0.0,
                fade_out: 0.0,
                strobe: None,
                effect: None,
                layer: None,
            });
            max_t = max_t.max(b);
        }
        show.tracks.push(GroupTrack { group: format!("fixture:{}", fs.fixture_id), cues });
    }
    if show.meta.duration_ms <= 0.0 {
        show.meta.duration_ms = max_t;
    }
    show.meta.notes.push("imported from SoundSwitch: intensity and colour only; strobe and movement clips not decoded yet".into());
    show
}

/// Import a `.ssfile` for a venue (its fixture ids must be SoundSwitch instance ids).
pub fn import_file(path: &Path, venue: &Venue, track_id: &str, bpm: f64) -> Result<Show, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ids: Vec<u32> = venue.fixtures.iter().map(|f| f.id).collect();
    let scripts = decode(&b, &ids)?;
    if scripts.is_empty() {
        return Err(format!("{}: no fixtures of venue {} in this script", path.display(), venue.name));
    }
    let meta = ShowMeta {
        track_id: track_id.to_string(),
        bpm,
        style: "soundswitch".into(),
        generator: "soundswitch-import".into(),
        generator_version: "1".into(),
        venue: Some(venue.name.clone()),
        created: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        ..Default::default()
    };
    Ok(to_show(&scripts, meta))
}

/// [codec] Move a SoundSwitch import onto Summit's timeline: SoundSwitch's MP3 timeline is the
/// untrimmed decode plus the Info frame (measured on 40+ library scripts, perform/DESIGN.md › Codecs);
/// AAC / ALAC / PCM agree. Uses `meta.track_path`; does nothing if the show isn't a SoundSwitch import,
/// was already moved, or the file can't be read. Returns the shift applied (ms).
pub fn align_to_summit(show: &mut Show) -> f64 {
    if show.meta.generator != "soundswitch-import" || show.timeline.is_some() {
        return 0.0;
    }
    let Some(path) = show.meta.track_path.clone() else { return 0.0 };
    let Ok(o) = summit_codec::foreign::offset(summit_codec::foreign::Tool::SoundSwitch, Path::new(&path)) else { return 0.0 };
    show.shift_earlier(o.ms);
    show.timeline = Some(crate::show::TimelineShift { from: "soundswitch".into(), shift_ms: o.ms, basis: o.basis });
    o.ms
}

// ------------------------------------------------------------------ track map

#[derive(Clone, Debug)]
pub struct TrackMapEntry {
    /// Upper-case GUID without braces.
    pub guid: String,
    pub title: String,
    pub artist: String,
    pub path: String,
}

fn rd(b: &[u8], o: usize) -> Option<(String, usize)> {
    let f = u32_at(b, o)?;
    let n = u32_at(b, o + 4)? as usize;
    if f != 1 || n > 2000 {
        return None;
    }
    let raw = b.get(o + 8..o + 8 + 2 * n)?;
    let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let s = String::from_utf16(&units).ok()?;
    Some((s.trim_end_matches('\0').to_string(), o + 8 + 2 * n))
}

/// `SoundSwitchTrackMap.bin`: records of GUID, then (u32 1, u32 n, n UTF-16 units) × title, artist, path.
pub fn read_track_map(b: &[u8]) -> Vec<TrackMapEntry> {
    let mut out = vec![];
    let mut i = 0;
    while i + 60 < b.len() {
        if let Some((title, e1)) = rd(b, i + 16) {
            if let Some((artist, e2)) = rd(b, e1) {
                if let Some((path, e3)) = rd(b, e2) {
                    if path.starts_with('/') {
                        out.push(TrackMapEntry { guid: guid_string(&b[i..i + 16]).to_uppercase(), title, artist, path });
                        i = e3;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Find a track's script in a SoundSwitch project by its file path (through the TrackMap).
/// NFC form (macOS hands out NFD file names; SoundSwitch may have stored either).
fn nfc(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc().collect()
}

fn file_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// The track map entry for a path: exact, then Unicode-normalised path, then normalised file name.
pub fn find_entry<'a>(map: &'a [TrackMapEntry], track_path: &str) -> Option<&'a TrackMapEntry> {
    if let Some(e) = map.iter().find(|e| e.path == track_path) {
        return Some(e);
    }
    let want = nfc(track_path);
    if let Some(e) = map.iter().find(|e| nfc(&e.path) == want) {
        return Some(e);
    }
    let fname = file_name(&want);
    (!fname.is_empty()).then(|| map.iter().find(|e| nfc(file_name(&e.path)) == fname)).flatten()
}

pub fn find_script(project: &Path, track_path: &str) -> Option<PathBuf> {
    let b = std::fs::read(project.join("SoundSwitchTrackMap.bin")).ok()?;
    let map = read_track_map(&b);
    let e = find_entry(&map, track_path)?;
    let p = project.join(format!("{{{}}}.ssfile", e.guid));
    p.exists().then_some(p)
}

#[cfg(test)]
mod timeline_tests {
    use super::*;

    fn cue(start: f64, end: f64) -> Cue {
        Cue { start, end, color: Color::rgb(255, 0, 0), color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }
    }

    fn show(path: &str) -> Show {
        let mut s = Show::new(ShowMeta { track_id: "t".into(), generator: "soundswitch-import".into(), track_path: Some(path.into()), ..Default::default() });
        s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(1000.0, 1500.0), cue(10.0, 20.0)] });
        s
    }

    #[test]
    fn soundswitch_mp3_moves_onto_summit_timeline_once() {
        let fx = concat!(env!("CARGO_MANIFEST_DIR"), "/../codec/tests/fixtures/");
        let mut s = show(&format!("{fx}lame.mp3"));
        let ms = align_to_summit(&mut s);
        assert!((ms - (1105.0 + 1152.0 - 198.0) / 44.1).abs() < 1e-6, "{ms}");
        assert!((s.tracks[0].cues[0].start - (1000.0 - ms)).abs() < 1e-9);
        assert_eq!(s.tracks[0].cues.len(), 1, "a cue wholly before 0 is dropped");
        assert_eq!(align_to_summit(&mut s), 0.0, "never twice");
        let j = s.to_json();
        assert!(j.contains("\"timeline\""));
        // AAC: SoundSwitch decodes with Apple's frameworks: same timeline
        let mut a = show(&format!("{fx}aac_44k.m4a"));
        assert_eq!(align_to_summit(&mut a), 0.0);
        assert_eq!(a.tracks[0].cues[0].start, 1000.0);
        assert_eq!(a.timeline.as_ref().unwrap().from, "soundswitch");
    }
}
