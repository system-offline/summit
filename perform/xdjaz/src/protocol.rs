//! Wire format of the XDJ-AZ vendor HID interface (USB 2B73:004B, interface 2, usage page 0xFFA0).
//!
//! Derived from rekordbox 7 (static analysis) and two logs of rekordbox 7 driving a real XDJ-AZ
//! (idle session, and a track loaded on deck 1). Everything here is generated from Summit data;
//! the only constants taken from the logs are protocol constants (flag bytes, the idle 0x21 block
//! and the empty-cue sentinel). See `perform/XDJAZ_DISPLAY.md`.
//!
//! Session: the unit only renders host data while it receives [`KEEPALIVE_SYSEX`] over MIDI every
//! 200 ms. HID output reports are always 1024 bytes (report ID 0 is not sent):
//!
//! | byte | meaning |
//! |---|---|
//! | 0 | `deck << 4` (1..4; 0 = whole unit) |
//! | 1 | data ID ([`DataId`]) |
//! | 2..3 | fragment index, 1-based, u16 LE (0x21 uses bytes 2..3 differently) |
//! | 4..5 | fragment count, u16 LE |
//! | 6.. | up to 1018 payload bytes, zero padded |

pub const REPORT_LEN: usize = 1024;
pub const HEADER_LEN: usize = 6;
pub const CHUNK: usize = REPORT_LEN - HEADER_LEN; // 1018

/// MIDI SysEx keep-alive that opens and holds the HID display session (rekordbox sends it every 200 ms;
/// the unit answers each with a 256-byte HID input report). Without it the unit stays in "USB - MIDI".
pub const KEEPALIVE_SYSEX: [u8; 12] = [0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x50, 0x02, 0xF7];
pub const KEEPALIVE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);
/// State-dump request: the unit replies with its control state over MIDI (rekordbox sends it at start).
pub const DUMP_SYSEX: [u8; 12] = [0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x03, 0x01, 0xF7];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DataId {
    /// Whole unit: per-deck state, 4 x 80-byte blocks.
    Control = 0x21,
    Title = 0x22,
    Artist = 0x23,
    Album = 0x24,
    /// BPM x 100 as decimal text ("13200").
    BpmText = 0x25,
    /// Whole unit: application name.
    AppName = 0x26,
    /// Key as text ("4A").
    KeyText = 0x27,
    Browse = 0x2a,
    /// Small art (browser): u16 LE length + JPEG.
    AlbumArt = 0x2b,
    /// Whole-track waveform: 0x80 + 600 x 7 bytes.
    Overview = 0x2c,
    /// Memory cues.
    Cues = 0x2d,
    /// Scrolling waveform: u32 LE count + count x u16 LE (150 per second).
    Detail = 0x2e,
    /// Beat grid: u16 LE count + count x [beat-in-bar u8, time ms u24 LE].
    Grid = 0x2f,
    /// Hot cues.
    HotCues = 0x30,
    /// Jog-screen artwork: 3-byte LE length + 240x240 JPEG.
    LargeArt = 0x33,
    DetailedBrowse = 0x3a,
}

pub fn fragments(deck: u8, id: DataId, payload: &[u8]) -> Vec<[u8; REPORT_LEN]> {
    let n = payload.len().div_ceil(CHUNK).max(1);
    assert!(n <= u16::MAX as usize, "payload too large");
    (0..n)
        .map(|i| {
            let mut p = [0u8; REPORT_LEN];
            p[0] = deck << 4;
            p[1] = id as u8;
            p[2..4].copy_from_slice(&((i + 1) as u16).to_le_bytes());
            p[4..6].copy_from_slice(&(n as u16).to_le_bytes());
            let s = (i * CHUNK).min(payload.len());
            let e = (s + CHUNK).min(payload.len());
            p[HEADER_LEN..HEADER_LEN + (e - s)].copy_from_slice(&payload[s..e]);
            p
        })
        .collect()
}

/// Text field (title, artist, album, BPM text, key text, app name): UTF-16LE, at most 256 bytes.
pub fn text(deck: u8, id: DataId, s: &str) -> [u8; REPORT_LEN] {
    let mut bytes: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    bytes.truncate(256);
    fragments(deck, id, &bytes).remove(0)
}

/// Jog-screen artwork. rekordbox sends a 240x240 baseline JPEG (~19 KB).
pub fn large_art(deck: u8, jpeg: &[u8]) -> Vec<[u8; REPORT_LEN]> {
    assert!(jpeg.len() <= 0x4afde, "JPEG too large");
    let n = jpeg.len();
    let mut p = vec![n as u8, (n >> 8) as u8, ((n >> 16) & 0x3f) as u8];
    p.extend_from_slice(jpeg);
    fragments(deck, DataId::LargeArt, &p)
}

/// Time as the unit encodes it: [minutes (bit 7 = negative), seconds, milliseconds u16 LE].
pub fn time_bytes(ms: i64) -> [u8; 4] {
    let neg = ms < 0;
    let ms = ms.unsigned_abs().min(5_999_999) as u32;
    let min = (ms / 60_000) as u8 | if neg { 0x80 } else { 0 };
    let milli = (ms % 1000) as u16;
    [min, ((ms / 1000) % 60) as u8, milli as u8, (milli >> 8) as u8]
}

/// BPM as the 0x21 packet encodes it: [integer BPM, tenths << 4] (132.0 -> 84 00).
pub fn bpm_bytes(bpm: f32) -> [u8; 2] {
    let t = (bpm * 10.0).round().clamp(0.0, 2559.0) as u32;
    [(t / 10) as u8, ((t % 10) << 4) as u8 | ((t / 2560) as u8)]
}

/// Musical key: semitone of the tonic (C = 0 .. B = 11) and minor/major.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}

impl Key {
    /// Key byte in the 0x21 packet. Observed: F minor (4A) = 0x12; hypothesis 1 + tonic + 12*minor.
    pub fn code(self) -> u8 {
        1 + self.tonic % 12 + if self.minor { 12 } else { 0 }
    }
    /// Key byte in the 0x2a browser list (`BrowsingInformation2WithBpmAndKeyBuilder`):
    /// 1..=24 from Camelot wheel (`2 * num - minor`), verified against rekordbox's arm64 tables.
    pub fn browse_code(self) -> u8 {
        const MINOR: [u8; 12] = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10];
        const MAJOR: [u8; 12] = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
        let t = (self.tonic % 12) as usize;
        if self.minor { 2 * MINOR[t] - 1 } else { 2 * MAJOR[t] }
    }
    /// Camelot notation ("4A"), what rekordbox sends as key text.
    pub fn camelot(self) -> String {
        // Camelot number for each tonic: minor keys (A) and major keys (B).
        const MINOR: [u8; 12] = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10];
        const MAJOR: [u8; 12] = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
        let t = (self.tonic % 12) as usize;
        if self.minor { format!("{}A", MINOR[t]) } else { format!("{}B", MAJOR[t]) }
    }
}

/// Maximum rows shown beneath the title bar in the XDJ-AZ 0x2a browser list.
pub const BROWSE_MAX_LINES: usize = 11;

/// Icon IDs used in 0x2a browser rows (`BrowsingInformation2WithBpmAndKeyBuilder`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum BrowseIcon {
    #[default]
    None = 0x00,
    Folder = 0x01,
    Track = 0x04,
}

/// One row of the XDJ-AZ 10.1" browser list (`0x2a`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowseLine {
    pub icon: BrowseIcon,
    pub selected: bool,
    pub bpm: Option<f32>,
    pub key: Option<Key>,
    pub text: String,
}

/// Metadata panel beneath the browser list on the XDJ-AZ (`0x3a`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowseDetail {
    pub title: String,
    pub artist: String,
    pub duration_s: u16,
    pub bpm: Option<f32>,
    pub key_text: String,
    pub genre: String,
    pub rating: u8,
    pub color_id: u8,
    pub album: String,
}

fn push_utf16le_nul(dst: &mut Vec<u8>, s: &str, max_bytes: usize) {
    let mut written = 0usize;
    let limit = max_bytes & !1;
    for unit in s.encode_utf16() {
        if written + 2 > limit {
            break;
        }
        dst.extend_from_slice(&unit.to_le_bytes());
        written += 2;
    }
    dst.extend_from_slice(&[0x00, 0x00]);
}

/// 0x2a browser list: title bar (index 0) plus up to 11 rows (indices 1..=11).
pub fn browse(title: &str, lines: &[BrowseLine]) -> Vec<[u8; REPORT_LEN]> {
    let mut payload = Vec::with_capacity(256);
    // Row 0: title bar.
    payload.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    push_utf16le_nul(&mut payload, title, 254);

    for (i, line) in lines.iter().take(BROWSE_MAX_LINES).enumerate() {
        let line_idx = (i + 1) as u8;
        let icon_byte = (if line.selected { 0x80 } else { 0x00 }) | (line.icon as u8 & 0x7f);
        let bpm = match line.bpm.filter(|b| b.is_finite() && *b > 0.0) {
            Some(b) => {
                let v = (b * 100.0).round() as u32 + 5;
                let int_bpm = v / 100;
                [((v / 10) % 10) as u8, (int_bpm & 0xFF) as u8, (int_bpm >> 8) as u8]
            }
            None => [0, 0, 0],
        };
        let key_code = line.key.map(|k| k.browse_code()).unwrap_or(0);
        payload.extend_from_slice(&[line_idx, icon_byte, 0x00, bpm[0], bpm[1], bpm[2], key_code, 0x00]);
        push_utf16le_nul(&mut payload, &line.text, 254);
    }
    fragments(0, DataId::Browse, &payload)
}

/// 0x3a detailed browser metadata (9 field records 0..=8; color name omitted on XDJ-AZ).
pub fn detailed_browse(d: &BrowseDetail) -> Vec<[u8; REPORT_LEN]> {
    let duration = if d.duration_s > 0 { format!("{:02}:{:02}", d.duration_s / 60, d.duration_s % 60) } else { String::new() };
    let bpm = match d.bpm.filter(|b| b.is_finite() && *b > 0.0) {
        Some(b) => format!("{}", (b * 100.0).round() as u32),
        None => String::new(),
    };
    let rating = format!("{}", d.rating.min(5));
    let color = format!("{}", d.color_id.min(8));
    let fields = [
        d.title.as_str(),
        d.artist.as_str(),
        duration.as_str(),
        bpm.as_str(),
        d.key_text.as_str(),
        d.genre.as_str(),
        rating.as_str(),
        color.as_str(),
        d.album.as_str(),
    ];
    let mut payload = Vec::with_capacity(256);
    for (id, value) in fields.into_iter().enumerate() {
        payload.extend_from_slice(&[id as u8, 0x00, 0x00, 0x00]);
        push_utf16le_nul(&mut payload, value, 254);
    }
    fragments(0, DataId::DetailedBrowse, &payload)
}

/// 0x2b browser thumbnail JPEG: u16 LE length followed by JPEG bytes (`<= 65535`).
/// Oversized or empty art sends `[0x00, 0x00]` to clear the thumbnail safely.
pub fn album_art(jpeg: &[u8]) -> Vec<[u8; REPORT_LEN]> {
    if jpeg.is_empty() || jpeg.len() > u16::MAX as usize {
        return fragments(0, DataId::AlbumArt, &[0x00, 0x00]);
    }
    let mut payload = Vec::with_capacity(2 + jpeg.len());
    payload.extend_from_slice(&(jpeg.len() as u16).to_le_bytes());
    payload.extend_from_slice(jpeg);
    fragments(0, DataId::AlbumArt, &payload)
}

/// One column of the whole-track waveform (600 per track): a front and a back layer, each with an
/// RGB565 colour and a 0..63 height. `kind` is 0..7 (0 for a normal column).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverviewCol {
    pub color1: u16,
    pub color2: u16,
    pub h1: u8,
    pub h2: u8,
    pub kind: u8,
}

pub const OVERVIEW_COLS: usize = 600;

pub fn overview(deck: u8, cols: &[OverviewCol]) -> Vec<[u8; REPORT_LEN]> {
    let mut p = Vec::with_capacity(1 + OVERVIEW_COLS * 7);
    p.push(0x80);
    for i in 0..OVERVIEW_COLS {
        let c = cols.get(i).copied().unwrap_or_default();
        p.extend_from_slice(&c.color1.to_le_bytes());
        p.extend_from_slice(&c.color2.to_le_bytes());
        p.extend_from_slice(&[c.h1 & 0x3f, c.h2 & 0x3f, c.kind & 7]);
    }
    fragments(deck, DataId::Overview, &p)
}

/// One entry of the scrolling waveform (150 per second of audio): 3-bit colour channels and a
/// 0..31 height, packed like rekordbox's PWV5 colour detail: r(15..13) g(12..10) b(9..7) h(6..2).
pub fn detail_entry(r: u8, g: u8, b: u8, h: u8) -> u16 {
    ((r as u16 & 7) << 13) | ((g as u16 & 7) << 10) | ((b as u16 & 7) << 7) | ((h as u16 & 31) << 2)
}

pub const DETAIL_PER_SECOND: usize = 150;

pub fn detail(deck: u8, entries: &[u16]) -> Vec<[u8; REPORT_LEN]> {
    let mut p = Vec::with_capacity(4 + entries.len() * 2);
    p.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        p.extend_from_slice(&e.to_le_bytes());
    }
    fragments(deck, DataId::Detail, &p)
}

/// Beat grid: (beat number in bar 1..4, time in ms).
pub fn grid(deck: u8, beats: &[(u8, u32)]) -> Vec<[u8; REPORT_LEN]> {
    let mut p = Vec::with_capacity(2 + beats.len() * 4);
    p.extend_from_slice(&(beats.len() as u16).to_le_bytes());
    for &(b, ms) in beats {
        p.extend_from_slice(&[b, ms as u8, (ms >> 8) as u8, (ms >> 16) as u8]);
    }
    fragments(deck, DataId::Grid, &p)
}

/// Even grid from a constant BPM and first-beat offset, as Summit's analysis provides.
pub fn even_grid(bpm: f32, first_beat_ms: f32, total_ms: u32) -> Vec<(u8, u32)> {
    let step = 60_000.0 / bpm.max(1.0);
    let mut out = Vec::new();
    let mut t = first_beat_ms;
    let mut i = 0u32;
    while t < total_ms as f32 && out.len() < 0xffff {
        out.push(((i % 4) as u8 + 1, t.max(0.0) as u32));
        t += step;
        i += 1;
    }
    out
}

/// Empty memory-cue slot as rekordbox sends it (10 slots).
const EMPTY_CUE: [u8; 6] = [0x00, 0x9e, 0x2f, 0x27, 0x01, 0x00];

/// Memory cues (currently: none; the unit expects the track length and 10 empty slots).
pub fn cues_empty(deck: u8, total_ms: u32) -> [u8; REPORT_LEN] {
    let mut p = time_bytes(total_ms as i64).to_vec();
    p.extend_from_slice(&10u16.to_le_bytes());
    for _ in 0..10 {
        p.extend_from_slice(&EMPTY_CUE);
    }
    fragments(deck, DataId::Cues, &p).remove(0)
}

/// Hot cues (currently: none; track length only).
pub fn hot_cues_empty(deck: u8, total_ms: u32) -> [u8; REPORT_LEN] {
    fragments(deck, DataId::HotCues, &time_bytes(total_ms as i64)).remove(0)
}

/// Per-deck state for the 0x21 packet.
#[derive(Clone, Debug, Default)]
pub struct DeckState {
    pub loaded: bool,
    pub current_ms: i64,
    pub total_ms: u32,
    pub bpm: f32,
    pub key: Option<Key>,
}

/// Idle 0x21 packet as the unit expects it with no track loaded (protocol constant from the log).
pub const CONTROL_TEMPLATE: [u8; 324] = [
    0x00, 0x21, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00, 0x01, 0x02, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x29, 0x01, 0x00, 0x00, 0x80, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0d,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x30, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00,
];

/// Whole-unit 0x21 packet. Deck k's field "byte b" lives at packet offset 80*(k-1) + b.
pub fn control(decks: &[DeckState; 4]) -> [u8; REPORT_LEN] {
    let mut p = [0u8; REPORT_LEN];
    p[..CONTROL_TEMPLATE.len()].copy_from_slice(&CONTROL_TEMPLATE);
    for (k, d) in decks.iter().enumerate() {
        if !d.loaded {
            continue;
        }
        let o = 80 * k;
        p[o + 4] |= 0x04; // track loaded
        p[o + 9] = 0xb2;
        p[o + 11] = 0xb4;
        p[o + 12] = 0x80;
        p[o + 13..o + 17].copy_from_slice(&time_bytes(d.current_ms));
        p[o + 17..o + 21].copy_from_slice(&time_bytes(d.total_ms as i64));
        let bpm = bpm_bytes(d.bpm);
        p[o + 24..o + 26].copy_from_slice(&bpm);
        p[o + 42..o + 44].copy_from_slice(&bpm);
        p[o + 44..o + 48].copy_from_slice(&[0xff; 4]);
        p[o + 48..o + 50].copy_from_slice(&bpm);
        p[o + 50] = 0x21;
        p[o + 59] = 0x01;
        if let Some(k) = d.key {
            p[o + 62] = k.code();
        }
        p[o + 63] = 0x0d;
    }
    p
}

/// HID input (256 bytes, type 0x20), as observed: byte 2 = 0xc0 idle, byte 16 toggles 0x80 per report.
/// Jog/touch layout from rekordbox's input parser (not yet confirmed on hardware).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub left_is_deck3: bool,
    pub right_is_deck4: bool,
    pub deck_flags: u8,
    /// (touched, counter) for left and right jog.
    pub jog: [(bool, u16); 2],
}

pub fn parse_input(r: &[u8]) -> Option<Input> {
    if r.len() < 0x4a || r[1] != 0x20 {
        return None;
    }
    let mut i = Input {
        left_is_deck3: r[2] & 0x08 != 0,
        right_is_deck4: r[2] & 0x04 != 0,
        deck_flags: r[0x12],
        ..Default::default()
    };
    for (j, base) in [0x16usize, 0x35].into_iter().enumerate() {
        i.jog[j] = (r[base + 2] & 0x10 != 0, u16::from_le_bytes([r[base + 0x13], r[base + 0x14]]));
    }
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_header() {
        let f = fragments(1, DataId::LargeArt, &vec![7u8; 2500]);
        assert_eq!(f.len(), 3);
        assert_eq!(&f[0][..6], &[0x10, 0x33, 1, 0, 3, 0]);
        assert_eq!(&f[2][..6], &[0x10, 0x33, 3, 0, 3, 0]);
    }

    #[test]
    fn art_prefix_matches_log() {
        // rekordbox: 19109-byte JPEG -> "a5 4a 00 ff d8"
        let mut j = vec![0u8; 19109];
        j[0] = 0xff;
        j[1] = 0xd8;
        let f = large_art(1, &j);
        assert_eq!(f.len(), 19);
        assert_eq!(&f[0][..11], &[0x10, 0x33, 1, 0, 0x13, 0, 0xa5, 0x4a, 0x00, 0xff, 0xd8]);
    }

    #[test]
    fn times_and_bpm_match_log() {
        assert_eq!(time_bytes(236_400), [0x03, 0x38, 0x90, 0x01]);
        assert_eq!(bpm_bytes(132.0), [0x84, 0x00]);
        assert_eq!(Key { tonic: 5, minor: true }.code(), 0x12);
        assert_eq!(Key { tonic: 5, minor: true }.camelot(), "4A");
    }

    #[test]
    fn overview_size_matches_log() {
        let f = overview(1, &[OverviewCol::default(); 600]);
        assert_eq!(f.len(), 5);
        assert_eq!(f[0][6], 0x80);
    }

    #[test]
    fn detail_and_grid_match_log() {
        let f = detail(1, &vec![0u16; 35460]);
        assert_eq!(f.len(), 70);
        assert_eq!(&f[0][6..10], &[0x84, 0x8a, 0, 0]);
        let g = grid(1, &[(1, 28), (2, 483)]);
        assert_eq!(&g[0][6..16], &[2, 0, 1, 0x1c, 0, 0, 2, 0xe3, 1, 0]);
    }

    #[test]
    fn control_loaded_deck1() {
        let d = DeckState { loaded: true, current_ms: 0, total_ms: 236_400, bpm: 132.0, key: Some(Key { tonic: 5, minor: true }) };
        let p = control(&[d, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(&p[..2], &[0x00, 0x21]);
        assert_eq!(p[4], 0x04);
        assert_eq!(&p[17..21], &[0x03, 0x38, 0x90, 0x01]);
        assert_eq!(&p[48..50], &[0x84, 0x00]);
        assert_eq!(p[62], 0x12);
        assert_eq!(&p[84..90], &CONTROL_TEMPLATE[84..90]);
    }

    #[test]
    fn cues_layout() {
        let c = cues_empty(1, 236_400);
        assert_eq!(&c[6..18], &[0x03, 0x38, 0x90, 0x01, 0x0a, 0x00, 0x00, 0x9e, 0x2f, 0x27, 0x01, 0x00]);
    }

    #[test]
    fn key_browse_code_matches_rekordbox_tables() {
        // Minor: C(5A)=9, C#(12A)=23, D(7A)=13, D#(2A)=3, E(9A)=17, F(4A)=7, F#(11A)=21, G(6A)=11, G#(1A)=1, A(8A)=15, A#(3A)=5, B(10A)=19
        let want_min = [9u8, 23, 13, 3, 17, 7, 21, 11, 1, 15, 5, 19];
        let want_maj = [16u8, 6, 20, 10, 24, 14, 4, 18, 8, 22, 12, 2];
        for t in 0..12u8 {
            assert_eq!(Key { tonic: t, minor: true }.browse_code(), want_min[t as usize]);
            assert_eq!(Key { tonic: t, minor: false }.browse_code(), want_maj[t as usize]);
        }
    }

    #[test]
    fn browse_detailed_and_album_art_layouts() {
        let lines = vec![
            BrowseLine {
                icon: BrowseIcon::Track,
                selected: true,
                bpm: Some(128.4),
                key: Some(Key { tonic: 9, minor: true }), // 8A -> 15
                text: "Hi".into(),
            },
            BrowseLine {
                icon: BrowseIcon::Folder,
                selected: false,
                bpm: None,
                key: None,
                text: "A".into(),
            },
        ];
        let reps = browse("S", &lines);
        assert_eq!(reps[0][0], 0x00);
        assert_eq!(reps[0][1], DataId::Browse as u8);
        let p = &reps[0][6..];
        // Title "S": 8 header + "S" UTF-16LE + NUL
        assert_eq!(&p[..12], &[0, 0, 0, 0, 0, 0, 0, 0, b'S', 0, 0, 0]);
        // Row 1: idx=1, selected|track=0x84, flags=0, bpm=128.4 -> [4, 128, 0], key=15, pad=0, "Hi"
        assert_eq!(
            &p[12..26],
            &[1, 0x84, 0, 4, 128, 0, 15, 0, b'H', 0, b'i', 0, 0, 0]
        );
        // Row 2: idx=2, folder=0x01, bpm=[0,0,0], key=0, "A"
        assert_eq!(&p[26..38], &[2, 0x01, 0, 0, 0, 0, 0, 0, b'A', 0, 0, 0]);

        // Detailed browse: field IDs 0..=8
        let detail = BrowseDetail {
            title: "T".into(),
            artist: "R".into(),
            duration_s: 236, // 03:56
            bpm: Some(128.0),
            key_text: "8A".into(),
            genre: "G".into(),
            rating: 5,
            color_id: 3,
            album: "L".into(),
        };
        let dreps = detailed_browse(&detail);
        assert_eq!(dreps[0][1], DataId::DetailedBrowse as u8);
        let dp = &dreps[0][6..];
        assert_eq!(&dp[..8], &[0, 0, 0, 0, b'T', 0, 0, 0]);
        assert_eq!(&dp[8..16], &[1, 0, 0, 0, b'R', 0, 0, 0]);
        assert_eq!(&dp[16..32], &[2, 0, 0, 0, b'0', 0, b'3', 0, b':', 0, b'5', 0, b'6', 0, 0, 0]);
        assert_eq!(&dp[32..48], &[3, 0, 0, 0, b'1', 0, b'2', 0, b'8', 0, b'0', 0, b'0', 0, 0, 0]);

        // UTF-16LE truncation caps at 254 bytes + NUL
        let long = "x".repeat(300);
        let long_reps = browse(&long, &[]);
        // 8 header + 254 bytes + 2 NUL = 264 bytes
        assert_eq!(long_reps[0][6 + 262], 0);
        assert_eq!(long_reps[0][6 + 263], 0);

        // Album art empty / valid / oversized
        let empty = album_art(&[]);
        assert_eq!(empty[0][1], DataId::AlbumArt as u8);
        assert_eq!(&empty[0][6..8], &[0x00, 0x00]);
        let jpg = [0xff, 0xd8, 0x01, 0x02];
        let art = album_art(&jpg);
        assert_eq!(&art[0][6..12], &[4, 0, 0xff, 0xd8, 0x01, 0x02]);
        let too_big = vec![0u8; 70_000];
        let big = album_art(&too_big);
        assert_eq!(&big[0][6..8], &[0x00, 0x00]);
    }
}
