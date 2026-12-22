//! rekordbox XML (`DJ_PLAYLISTS` 1.0.0): the file a user imports in rekordbox (Preferences › Advanced › Database ›
//! rekordbox xml, or File › Import). Collection tracks with metadata, the grid as `TEMPO` sections, hot/memory
//! cues and loops as `POSITION_MARK`, and the playlist tree. Never writes `Rating` or `Colour`.
//!
//! Also reads a rekordbox-exported XML back: for verification, and for the per-file MP3 class (mp3.rs).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use quick_xml::events::Event;
use serde::Serialize;

use crate::grid;
use crate::keys;
use crate::model::{Library, Node, Track};
use crate::mp3::ReferenceGrid;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

/// `file://localhost/…` with rekordbox's percent-encoding (unreserved characters and `/` kept).
pub fn location(p: &Path) -> String {
    let s = p.to_string_lossy();
    let mut o = String::from("file://localhost");
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => o.push(*b as char),
            x => {
                let _ = write!(o, "%{x:02X}");
            }
        }
    }
    o
}

pub fn unlocation(loc: &str) -> PathBuf {
    let s = loc.strip_prefix("file://localhost").or_else(|| loc.strip_prefix("file://")).unwrap_or(loc);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// Unix ms → "YYYY-MM-DD" (UTC).
pub fn date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn kind(format: Option<&str>, path: Option<&Path>) -> &'static str {
    let f = format
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| path.and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    match f.as_str() {
        "mp3" => "MP3 File",
        "m4a" | "aac" | "mp4" | "alac" => "M4A File",
        "wav" => "WAV File",
        "aif" | "aiff" => "AIFF File",
        "flac" => "FLAC File",
        _ => "MP3 File",
    }
}

fn hex_rgb(c: &str) -> Option<(u8, u8, u8)> {
    let c = c.trim_start_matches('#');
    if c.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(c, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn attr(o: &mut String, k: &str, v: impl std::fmt::Display) {
    let _ = write!(o, " {k}=\"{}\"", esc(&v.to_string()));
}

fn track_xml(o: &mut String, xid: usize, t: &Track) {
    o.push_str("    <TRACK");
    attr(o, "TrackID", xid);
    attr(o, "Name", t.display_title());
    attr(o, "Artist", t.artist.as_deref().unwrap_or(""));
    attr(o, "Composer", t.composer.as_deref().unwrap_or(""));
    attr(o, "Album", t.album.as_deref().unwrap_or(""));
    attr(o, "Grouping", t.grouping.as_deref().unwrap_or(""));
    attr(o, "Genre", t.genre.as_deref().unwrap_or(""));
    attr(o, "Kind", kind(t.format.as_deref(), t.path.as_deref()));
    attr(o, "Size", t.size);
    attr(o, "TotalTime", (t.duration_ms.unwrap_or(0) as f64 / 1000.0).round() as i64);
    attr(o, "DiscNumber", t.disc_no.unwrap_or(0));
    attr(o, "TrackNumber", t.track_no.unwrap_or(0));
    attr(o, "Year", t.year.unwrap_or(0));
    attr(o, "AverageBpm", format!("{:.2}", t.bpm.unwrap_or(0.0)));
    attr(o, "DateAdded", date(t.added_at));
    attr(o, "BitRate", t.bitrate.unwrap_or(0));
    attr(o, "SampleRate", t.sample_rate.unwrap_or(44100));
    attr(o, "Comments", t.comment.as_deref().unwrap_or(""));
    attr(o, "PlayCount", 0);
    attr(o, "Location", location(t.path.as_deref().unwrap_or(Path::new(""))));
    attr(o, "Remixer", t.remixer.as_deref().unwrap_or(""));
    attr(o, "Tonality", t.key.as_deref().and_then(keys::camelot_to_name).unwrap_or(""));
    attr(o, "Label", t.label.as_deref().unwrap_or(""));
    // No Rating, no Colour (Summit rule).
    o.push_str(">\n");
    if let Some(g) = &t.grid {
        let off = t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0);
        for s in grid::sections(g, off) {
            let _ = writeln!(
                o,
                "      <TEMPO Inizio=\"{:.3}\" Bpm=\"{:.2}\" Metro=\"{}/4\" Battito=\"{}\"/>",
                s.ms / 1000.0,
                s.bpm,
                g.beats_per_bar.clamp(1, 16),
                s.beat_in_bar
            );
        }
    }
    for c in &t.cues {
        let num: i64 = match c.kind.as_str() {
            "hot" => c.slot.unwrap_or(0).clamp(0, 7),
            _ => -1,
        };
        let ty = if c.end_ms.is_some() { 4 } else { 0 };
        let _ = write!(
            o,
            "      <POSITION_MARK Name=\"{}\" Type=\"{ty}\" Start=\"{:.3}\"",
            esc(c.name.as_deref().unwrap_or("")),
            t.pio(c.start_ms).max(0.0) / 1000.0
        );
        if let Some(e) = c.end_ms {
            let _ = write!(o, " End=\"{:.3}\"", t.pio(e).max(0.0) / 1000.0);
        }
        let _ = write!(o, " Num=\"{num}\"");
        if num >= 0 {
            if let Some((r, g, b)) = c.color.as_deref().and_then(hex_rgb) {
                let _ = write!(o, " Red=\"{r}\" Green=\"{g}\" Blue=\"{b}\"");
            }
        }
        o.push_str("/>\n");
    }
    o.push_str("    </TRACK>\n");
}

fn node_xml(o: &mut String, lib: &Library, ids: &HashMap<i64, usize>, node: &Node, depth: usize) {
    let pad = "  ".repeat(depth + 2);
    if node.folder {
        let kids: Vec<&Node> = lib.nodes.iter().filter(|n| n.parent_id == Some(node.id)).collect();
        let _ = writeln!(o, "{pad}<NODE Type=\"0\" Name=\"{}\" Count=\"{}\">", esc(&node.name), kids.len());
        for k in kids {
            node_xml(o, lib, ids, k, depth + 1);
        }
        let _ = writeln!(o, "{pad}</NODE>");
    } else {
        let tr: Vec<usize> = node.tracks.iter().filter_map(|t| ids.get(t).copied()).collect();
        let _ = writeln!(o, "{pad}<NODE Name=\"{}\" Type=\"1\" KeyType=\"0\" Entries=\"{}\">", esc(&node.name), tr.len());
        for x in tr {
            let _ = writeln!(o, "{pad}  <TRACK Key=\"{x}\"/>");
        }
        let _ = writeln!(o, "{pad}</NODE>");
    }
}

/// The whole document. Tracks without a file are left out (rekordbox can't import them).
pub fn write(lib: &Library) -> String {
    let mut o = String::with_capacity(1 << 20);
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<DJ_PLAYLISTS Version=\"1.0.0\">\n");
    o.push_str("  <PRODUCT Name=\"Summit\" Version=\"1.0\" Company=\"Summit\"/>\n");
    let usable: Vec<&Track> = lib.tracks.iter().filter(|t| t.path.is_some()).collect();
    let mut ids = HashMap::new();
    let _ = writeln!(o, "  <COLLECTION Entries=\"{}\">", usable.len());
    for (i, t) in usable.iter().enumerate() {
        ids.insert(t.id, i + 1);
        track_xml(&mut o, i + 1, t);
    }
    o.push_str("  </COLLECTION>\n  <PLAYLISTS>\n");
    let roots: Vec<&Node> = lib.nodes.iter().filter(|n| n.parent_id.is_none()).collect();
    let _ = writeln!(o, "    <NODE Type=\"0\" Name=\"ROOT\" Count=\"{}\">", roots.len());
    for n in roots {
        node_xml(&mut o, lib, &ids, n, 1);
    }
    o.push_str("    </NODE>\n  </PLAYLISTS>\n</DJ_PLAYLISTS>\n");
    o
}

// ------------------------------------------------------------------------------------------- reading

#[derive(Debug, Clone, Default, Serialize)]
pub struct XTrack {
    pub id: String,
    pub name: String,
    pub location: String,
    pub bpm: f64,
    /// Length in whole seconds, 0 = not given.
    pub total_s: f64,
    /// Beats per bar when every TEMPO has the same `Metro` over 4, else None.
    pub meter: Option<i64>,
    pub tonality: String,
    pub has_rating: bool,
    pub has_colour: bool,
    /// (start s, bpm, battito)
    pub tempos: Vec<(f64, f64, i64)>,
    /// (num, type, start s, end s)
    pub marks: Vec<(i64, i64, f64, Option<f64>)>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct XPlaylist {
    pub path: Vec<String>,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct XDoc {
    pub tracks: Vec<XTrack>,
    pub playlists: Vec<XPlaylist>,
}

fn attrs(e: &quick_xml::events::BytesStart) -> HashMap<String, String> {
    e.attributes()
        .filter_map(|a| a.ok())
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                a.unescape_value().map(|v| v.into_owned()).unwrap_or_default(),
            )
        })
        .collect()
}

/// Parse a rekordbox XML (ours or rekordbox's own export).
pub fn read(text: &str) -> Result<XDoc, String> {
    let mut r = quick_xml::Reader::from_str(text);
    let mut doc = XDoc::default();
    let mut in_collection = false;
    let mut stack: Vec<(String, bool)> = vec![]; // playlist NODE names; bool = is playlist
    let mut cur: Option<XTrack> = None;
    loop {
        let ev = r.read_event().map_err(|e| format!("xml at {}: {e}", r.buffer_position()))?;
        let (e, empty) = match &ev {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            Event::End(e) => {
                match e.name().as_ref() {
                    b"COLLECTION" => in_collection = false,
                    b"TRACK" if in_collection => {
                        if let Some(t) = cur.take() {
                            doc.tracks.push(t);
                        }
                    }
                    b"NODE" => {
                        stack.pop();
                    }
                    _ => {}
                }
                (None, false)
            }
            Event::Eof => break,
            _ => (None, false),
        };
        let Some(e) = e else { continue };
        let a = attrs(&e);
        let f = |k: &str| a.get(k).cloned().unwrap_or_default();
        let num = |k: &str| a.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        match e.name().as_ref() {
            b"COLLECTION" => in_collection = true,
            b"TRACK" if in_collection => {
                let t = XTrack {
                    id: f("TrackID"),
                    name: f("Name"),
                    location: f("Location"),
                    bpm: num("AverageBpm"),
                    total_s: num("TotalTime"),
                    tonality: f("Tonality"),
                    has_rating: a.contains_key("Rating"),
                    has_colour: a.contains_key("Colour"),
                    ..Default::default()
                };
                if empty {
                    doc.tracks.push(t);
                } else {
                    cur = Some(t);
                }
            }
            b"TEMPO" => {
                if let Some(t) = cur.as_mut() {
                    let m = f("Metro").strip_suffix("/4").and_then(|n| n.parse().ok()).filter(|n| (1..=16).contains(n));
                    t.meter = if t.tempos.is_empty() { m } else { t.meter.filter(|x| Some(*x) == m) };
                    t.tempos.push((num("Inizio"), num("Bpm"), num("Battito") as i64));
                }
            }
            b"POSITION_MARK" => {
                if let Some(t) = cur.as_mut() {
                    t.marks.push((num("Num") as i64, num("Type") as i64, num("Start"), a.get("End").and_then(|v| v.parse().ok())));
                }
            }
            b"NODE" => {
                let is_pl = f("Type") == "1";
                if is_pl {
                    let mut path: Vec<String> = stack.iter().map(|s| s.0.clone()).collect();
                    path.push(f("Name"));
                    doc.playlists.push(XPlaylist { path, keys: vec![] });
                }
                if !empty {
                    stack.push((f("Name"), is_pl));
                }
            }
            b"TRACK" => {
                if stack.last().map(|s| s.1).unwrap_or(false) {
                    if let Some(p) = doc.playlists.last_mut() {
                        p.keys.push(f("Key"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(doc)
}

/// rekordbox grids by `model::path_key`, for the MP3 class (first TEMPO's beat-1 time and tempo).
pub fn reference_grids(doc: &XDoc) -> HashMap<String, ReferenceGrid> {
    let mut m = HashMap::new();
    for t in &doc.tracks {
        let Some(&(start, bpm, _)) = t.tempos.first() else { continue };
        if bpm <= 0.0 || t.tempos.iter().any(|x| (x.1 - bpm).abs() > 0.01) {
            continue; // dynamic in rekordbox: skip
        }
        m.insert(crate::model::path_key(&unlocation(&t.location)), ReferenceGrid { first_beat_ms: start * 1000.0, bpm });
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_and_locations() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_766_016_000_000), "2025-12-18");
        let p = Path::new("/Users/a/Music/Kool & The Gang/01 Down On It (Ext).mp3");
        let l = location(p);
        assert_eq!(l, "file://localhost/Users/a/Music/Kool%20%26%20The%20Gang/01%20Down%20On%20It%20%28Ext%29.mp3");
        assert_eq!(unlocation(&l), p);
        let u = Path::new("/M/Beyoncé/日本.m4a");
        assert_eq!(unlocation(&location(u)), u);
    }
}
