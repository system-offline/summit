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

/// Jog-screen artwork. rekordbox sends a 240x240 baseline JPEG (~19 KB), max `0x4afde` bytes.
pub fn large_art(deck: u8, jpeg: &[u8]) -> Vec<[u8; REPORT_LEN]> {
    if jpeg.is_empty() || jpeg.len() > 0x4afde {
        return fragments(deck, DataId::LargeArt, &[0x00, 0x00, 0x00]);
    }
    let n = jpeg.len();
    let mut p = vec![n as u8, (n >> 8) as u8, ((n >> 16) & 0x3f) as u8];
    p.extend_from_slice(jpeg);
    fragments(deck, DataId::LargeArt, &p)
}

/// Time as the unit encodes it (rekordbox `ControllerDisplay2Builder::setCurrentTime`):
/// `[minutes (0..=255), seconds | (neg << 7), ms_lo, ms_hi]`, clamped to `255:59.999` (`0x00ea5fff`).
pub fn time_bytes(ms: i64) -> [u8; 4] {
    let neg = ms < 0;
    let ms = ms.unsigned_abs().min(15_359_999) as u32;
    let min = (ms / 60_000) as u8;
    let sec = ((ms / 1000) % 60) as u8 | if neg { 0x80 } else { 0 };
    let milli = (ms % 1000) as u16;
    [min, sec, milli as u8, (milli >> 8) as u8]
}

/// Decode a 4-byte `time_bytes` field back to signed milliseconds.
pub fn decode_time_ms(b: [u8; 4]) -> i64 {
    let ms = b[0] as i64 * 60_000 + (b[1] & 0x7f) as i64 * 1000 + u16::from_le_bytes([b[2], b[3]]) as i64;
    if b[1] & 0x80 != 0 { -ms } else { ms }
}

/// BPM as the 0x21 packet encodes it: ([int_lo, (tenths << 4) | int_hi], hundredths).
/// Supports 0.00..=999.99 using the 4-bit `int_hi` nibble.
pub fn bpm_parts(bpm: f32) -> ([u8; 2], u8) {
    let t = (bpm * 100.0).round().clamp(0.0, 99999.0) as u32;
    let int_bpm = t / 100;
    let tenths = (t / 10) % 10;
    let hundredths = t % 10;
    let int_lo = (int_bpm & 0xff) as u8;
    let int_hi = ((int_bpm >> 8) & 0x0f) as u8;
    ([int_lo, ((tenths as u8) << 4) | int_hi], hundredths as u8)
}

/// Decode BPM from `([int_lo, (tenths << 4) | int_hi], hundredths)`.
pub fn decode_bpm(bytes: [u8; 2], hundredths: u8) -> f32 {
    let int_bpm = (bytes[0] as u32) | (((bytes[1] & 0x0f) as u32) << 8);
    let tenths = (bytes[1] >> 4) as u32;
    let hund = (hundredths & 0x0f) as u32;
    int_bpm as f32 + tenths as f32 / 10.0 + hund as f32 / 100.0
}

/// BPM as the 0x21 packet encodes it: [integer BPM, tenths << 4] (132.0 -> 84 00).
pub fn bpm_bytes(bpm: f32) -> [u8; 2] {
    bpm_parts(bpm).0
}

/// Tempo offset as the 0x21 packet encodes it: signed hundredths of a percent, i16 LE.
pub fn tempo_bytes(pct: f32) -> [u8; 2] {
    ((pct * 100.0).round().clamp(-10000.0, 10000.0) as i16).to_le_bytes()
}

/// Encode a millisecond timestamp as 24-bit little-endian (clamped to 0x00ff_ffff).
pub fn u24_le(ms: u32) -> [u8; 3] {
    let v = ms.min(0x00ff_ffff);
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// Decode a 24-bit little-endian integer.
pub fn decode_u24_le(b: [u8; 3]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], 0])
}

const BEAT_LOOP_TABLE: &[(f32, u8)] = &[
    (1.0 / 128.0, 0x03),
    (1.0 / 64.0, 0x04),
    (1.0 / 32.0, 0x05),
    (1.0 / 16.0, 0x06),
    (1.0 / 8.0, 0x07),
    (1.0 / 4.0, 0x08),
    (1.0 / 3.0, 0x09),
    (1.0 / 2.0, 0x0a),
    (3.0 / 4.0, 0x0b),
    (1.0, 0x0c),
    (2.0, 0x0d),
    (4.0, 0x0e),
    (8.0, 0x0f),
    (16.0, 0x10),
    (32.0, 0x11),
    (64.0, 0x12),
    (128.0, 0x13),
    (256.0, 0x14),
    (512.0, 0x15),
    (3.0 / 2.0, 0x17),
    (3.0, 0x18),
    (5.0, 0x19),
    (6.0, 0x1a),
    (7.0, 0x1b),
    (9.0, 0x1c),
];

/// rekordbox `BeatLoopSetting` code for byte 12 (bits 0..=6) of a 0x21 deck block.
pub fn beat_loop_code(active: bool, beats: f32) -> u8 {
    if !active {
        return 0x00;
    }
    for &(target, code) in BEAT_LOOP_TABLE {
        if (beats - target).abs() <= target * 0.01 + 1e-4 {
            return code;
        }
    }
    0x01
}

/// Inverse of [`beat_loop_code`]: returns `0.0` for inactive or manual (`0x01`) loops.
pub fn beat_loop_beats(code: u8) -> f32 {
    for &(beats, target) in BEAT_LOOP_TABLE {
        if target == code {
            return beats;
        }
    }
    0.0
}

/// Tempo fader range reported in byte 6 (bits 4..=6) of a 0x21 deck block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TempoRange {
    #[default]
    Pct6 = 1,
    Pct10 = 2,
    Pct16 = 3,
    Wide = 4,
}

impl TempoRange {
    pub fn from_percent(pct: f64) -> Self {
        if pct <= 8.5 {
            Self::Pct6
        } else if pct <= 12.0 {
            Self::Pct10
        } else if pct <= 25.0 {
            Self::Pct16
        } else {
            Self::Wide
        }
    }

    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Pct6,
            2 => Self::Pct10,
            3 => Self::Pct16,
            4 => Self::Wide,
            _ => Self::Pct6,
        }
    }
}

/// Deck play status encoded in byte 4 (bits 1..=2) of a 0x21 deck block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayStatus {
    #[default]
    Unloaded = 0,
    Playing = 1,
    Paused = 2,
    Cued = 3,
}

/// Beat sync mode encoded in byte 7 (bits 4..=5) of a 0x21 deck block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SyncMode {
    #[default]
    Off = 0,
    On = 1,
    Blink = 2,
}

impl SyncMode {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::On,
            2 => Self::Blink,
            _ => Self::Off,
        }
    }
}

/// Musical key: semitone of the tonic (C = 0 .. B = 11) and minor/major.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}

impl Key {
    /// Pioneer key code (1..=24) used identically in both `0x21` byte 62 and `0x2a` byte 6.
    /// Verified from rekordbox 7 arm64 tables `0x102f2191c` and `0x102ed33bc`.
    pub const fn code(self) -> u8 {
        let t = self.tonic % 12;
        if self.minor { 2 * ((t + 3) % 12) + 2 } else { 2 * t + 1 }
    }
    /// Inverse of [`Key::code`].
    pub const fn from_code(code: u8) -> Option<Self> {
        if code < 1 || code > 24 {
            return None;
        }
        if code % 2 == 1 {
            Some(Self { tonic: (code - 1) / 2, minor: false })
        } else {
            Some(Self { tonic: ((code / 2 - 1) + 9) % 12, minor: true })
        }
    }
    /// Key byte in the 0x2a browser list (identical Pioneer 1..=24 table as [`Key::code`]).
    pub const fn browse_code(self) -> u8 {
        self.code()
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
    pub loaded: bool,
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
        let icon = if line.loaded { 0x0f } else { line.icon as u8 & 0x7f };
        let icon_byte = (if line.selected { 0x80 } else { 0x00 }) | icon;
        let flags = if line.loaded { 0x02 } else { 0x00 };
        let bpm = match line.bpm.filter(|b| b.is_finite() && *b > 0.0) {
            Some(b) => {
                let v = (b * 100.0).round() as u32 + 5;
                let int_bpm = v / 100;
                [((v / 10) % 10) as u8, (int_bpm & 0xFF) as u8, (int_bpm >> 8) as u8]
            }
            None => [0, 0, 0],
        };
        let key_code = line.key.map(|k| k.browse_code()).unwrap_or(0);
        payload.extend_from_slice(&[line_idx, icon_byte, flags, bpm[0], bpm[1], bpm[2], key_code, 0x00]);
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

/// Maximum beats in a `0x2f` grid packet (`HidMapXDJAZSub` ctor `0x1014aecf8`).
pub const MAX_GRID_BEATS: usize = 0x8c28; // 35,880

/// Beat grid: (beat number in bar 1..4, time in ms).
pub fn grid(deck: u8, beats: &[(u8, u32)]) -> Vec<[u8; REPORT_LEN]> {
    let n = beats.len().min(MAX_GRID_BEATS);
    let mut p = Vec::with_capacity(2 + n * 4);
    p.extend_from_slice(&(n as u16).to_le_bytes());
    for &(b, ms) in &beats[..n] {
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
    while t < total_ms as f32 && out.len() < MAX_GRID_BEATS {
        out.push(((i % 4) as u8 + 1, t.max(0.0) as u32));
        t += step;
        i += 1;
    }
    out
}

/// Maximum memory-cue slots in a `0x2d` packet (`CuePoint2Builder`).
pub const MAX_MEMORY_CUES: usize = 10;

/// Empty memory-cue slot as rekordbox `CuePoint2Builder` encodes it:
/// `[kind=0, color=0, min=0x9e, sec=0x2f, ms_lo=0x27, ms_hi=0x01]`.
const EMPTY_CUE: [u8; 6] = [0x00, 0x00, 0x9e, 0x2f, 0x27, 0x01];

/// One memory cue or memory loop slot in the `0x2d` (`DataId::Cues`) packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryCue {
    /// `0` empty, `1` cue point, `2` loop, `3` active loop.
    pub kind: u8,
    /// Pioneer memory cue color ID `0..=8`.
    pub color: u8,
    pub pos_ms: u32,
}

impl MemoryCue {
    pub const fn empty() -> Self {
        Self { kind: 0, color: 0, pos_ms: 0 }
    }
    pub const fn point(pos_ms: u32, color: u8) -> Self {
        Self { kind: 1, color, pos_ms }
    }
    pub const fn loop_cue(pos_ms: u32, color: u8, active: bool) -> Self {
        Self { kind: if active { 3 } else { 2 }, color, pos_ms }
    }
}

/// Memory cues (`0x2d`): 4-byte total track time + single `u8` count (`10`) + 10 fixed 6-byte
/// slots `[kind, color, min, sec, ms_lo, ms_hi]`. Empty slots use [`EMPTY_CUE`].
pub fn memory_cues(deck: u8, total_ms: u32, cues: &[MemoryCue]) -> [u8; REPORT_LEN] {
    let mut p = Vec::with_capacity(4 + 1 + MAX_MEMORY_CUES * 6);
    p.extend_from_slice(&time_bytes(total_ms as i64));
    p.push(MAX_MEMORY_CUES as u8);
    for i in 0..MAX_MEMORY_CUES {
        match cues.get(i).copied() {
            Some(c) if c.kind != 0 => {
                let kind = c.kind.min(3);
                let color = c.color.min(8);
                let t = time_bytes(c.pos_ms as i64);
                p.extend_from_slice(&[kind, color, t[0], t[1], t[2], t[3]]);
            }
            _ => p.extend_from_slice(&EMPTY_CUE),
        }
    }
    fragments(deck, DataId::Cues, &p).remove(0)
}

/// Memory cues (none; track length, count byte 10, and 10 empty slots).
pub fn cues_empty(deck: u8, total_ms: u32) -> [u8; REPORT_LEN] {
    memory_cues(deck, total_ms, &[])
}

/// One Hot Cue slot (A..H) in the `0x30` (`DataId::HotCues`) packet, derived from static
/// disassembly of rekordbox 7 `HotCuePointBuilder::setData` (`kind`: 0 empty, 1 cue, 2 loop,
/// 3 active loop; `color`: Pioneer pad color index `0x00..=0x40`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotCue {
    pub kind: u8,
    pub color: u8,
    pub pos_ms: u32,
}

impl HotCue {
    pub const fn empty() -> Self {
        Self { kind: 0, color: 0, pos_ms: 0 }
    }
    pub const fn point(pos_ms: u32, color: u8) -> Self {
        Self { kind: 1, color, pos_ms }
    }
}

/// Hot cues (`0x30`): 4-byte total track time followed by 8 fixed 6-byte slots
/// `[kind, color, min, sec, ms_lo, ms_hi]`. Empty slots are all zeros.
pub fn hot_cues(deck: u8, total_ms: u32, slots: &[HotCue; 8]) -> [u8; REPORT_LEN] {
    let mut p = Vec::with_capacity(4 + 8 * 6);
    p.extend_from_slice(&time_bytes(total_ms as i64));
    for slot in slots {
        if slot.kind == 0 {
            p.extend_from_slice(&[0; 6]);
        } else {
            let kind = slot.kind.min(3);
            let color = if slot.color <= 0x40 { slot.color } else { 0 };
            let t = time_bytes(slot.pos_ms as i64);
            p.extend_from_slice(&[kind, color, t[0], t[1], t[2], t[3]]);
        }
    }
    fragments(deck, DataId::HotCues, &p).remove(0)
}

/// Hot cues (none; track length plus 8 zeroed slots).
pub fn hot_cues_empty(deck: u8, total_ms: u32) -> [u8; REPORT_LEN] {
    hot_cues(deck, total_ms, &[HotCue::empty(); 8])
}

/// Per-deck state for the 0x21 packet.
#[derive(Clone, Debug, Default)]
pub struct DeckState {
    pub loaded: bool,
    pub play_status: PlayStatus,
    pub tempo_range: TempoRange,
    pub tempo_pct: f32,
    pub current_ms: i64,
    pub total_ms: u32,
    pub bpm: f32,
    pub original_bpm: f32,
    pub master_tempo: bool,
    pub master: bool,
    pub sync_mode: SyncMode,
    pub quantize: bool,
    pub key_sync: bool,
    pub key: Option<Key>,
    pub key_shift: i8,
    pub slip: bool,
    pub slip_active: bool,
    pub slip_ms: Option<u32>,
    pub cue_ms: Option<u32>,
    pub cue_kind: u8,
    pub cue_color: u8,
    pub jog_touch: bool,
    pub auto_cue: bool,
    pub loop_active: bool,
    pub loop_in_ms: Option<u32>,
    pub loop_out_ms: Option<u32>,
    pub loop_beats: f32,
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

pub use crate::control_codec::{decode_control_deck, decode_control_loop_code};

/// Whole-unit 0x21 packet with echoed `deck_flags` (input `0x20` byte `0x12`) in wire byte 2.
/// Deck k's field "byte b" lives at packet offset 80*(k-1) + b.
pub fn control_with_flags(decks: &[DeckState; 4], deck_flags: u8) -> [u8; REPORT_LEN] {
    let mut p = [0u8; REPORT_LEN];
    p[..CONTROL_TEMPLATE.len()].copy_from_slice(&CONTROL_TEMPLATE);
    p[2] = deck_flags & 0x0f;
    for (k, d) in decks.iter().enumerate() {
        let o = 80 * k;
        let blk: &mut [u8; crate::control_codec::DECK_BLOCK_LEN] = (&mut p[o..o + 80]).try_into().unwrap();
        crate::control_codec::encode_deck(blk, d);
    }
    p
}

/// Whole-unit 0x21 packet. Deck k's field "byte b" lives at packet offset 80*(k-1) + b.
pub fn control(decks: &[DeckState; 4]) -> [u8; REPORT_LEN] {
    control_with_flags(decks, 0)
}

/// Build rekordbox `@PlayStatusNotify` (`0x31`, 25 bytes) SysEx for XDJ-AZ mixer Beat FX sync.
pub fn play_status_sysex(ch: u8, play_status_djm: u8, tempo_pct_raw: f64, orig_bpm_x100: u32) -> [u8; 25] {
    let mut out = [0u8; 25];
    out[..10].copy_from_slice(&[0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x31]);
    out[10] = ch & 0x03;
    out[11] = play_status_djm;
    let tempo = (tempo_pct_raw * 104.8576).round().clamp(0.0, 0x00ff_ffff as f64) as u32;
    for i in 0..6 {
        out[12 + i] = ((tempo >> (20 - 4 * i)) & 0x0f) as u8;
    }
    if orig_bpm_x100 == 0 {
        out[18..24].fill(0x0f);
    } else {
        let bpm = orig_bpm_x100.min(0x00ff_ffff);
        for i in 0..6 {
            out[18 + i] = ((bpm >> (20 - 4 * i)) & 0x0f) as u8;
        }
    }
    out[24] = 0xF7;
    out
}

/// Build rekordbox `@BeatNotifyDJM` (`0x32`, 36 bytes) SysEx for XDJ-AZ mixer beat/phase sync.
pub fn beat_notify_sysex(ch: u8, beat_field0: i32, beat_field1: i32, orig_bpm_x100: u32, f2: u8, f3: u8) -> [u8; 36] {
    let mut out = [0u8; 36];
    out[..10].copy_from_slice(&[0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x32]);
    out[10] = ch & 0x03;
    if beat_field0 < 0 {
        out[11..19].fill(0x0f);
    } else {
        let v = beat_field0 as u32;
        for i in 0..8 {
            out[11 + i] = ((v >> (28 - 4 * i)) & 0x0f) as u8;
        }
    }
    if beat_field1 < 0 {
        out[19..27].fill(0x0f);
    } else {
        let v = beat_field1 as u32;
        for i in 0..8 {
            out[19 + i] = ((v >> (28 - 4 * i)) & 0x0f) as u8;
        }
    }
    if orig_bpm_x100 == 0 {
        out[27..33].fill(0x0f);
    } else {
        let bpm = orig_bpm_x100.min(0x00ff_ffff);
        for i in 0..6 {
            out[27 + i] = ((bpm >> (20 - 4 * i)) & 0x0f) as u8;
        }
    }
    out[33] = f2 & 0x7f;
    out[34] = f3 & 0x7f;
    out[35] = 0xF7;
    out
}

/// Signed jog counter delta matching rekordbox `HidMapXDJAZSub::inputUnitForDeckSection`.
pub const fn jog_delta_u16(prev: u16, cur: u16, cw: bool) -> i32 {
    if cw {
        cur.wrapping_sub(prev) as i32
    } else {
        -(prev.wrapping_sub(cur) as i32)
    }
}

/// HID input (256 bytes, type 0x20), matching rekordbox 7 `HidMapXDJAZ::inputUnit`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub deck_enabled: [bool; 4],
    pub left_is_deck3: bool,
    pub right_is_deck4: bool,
    pub time_mode: [bool; 4],
    pub auto_cue: [bool; 4],
    pub screen_info: bool,
    pub screen_filter: bool,
    pub deck_flags: u8,
    pub deck_memory: [bool; 2],
    pub deck_delete: [bool; 2],
    /// (touched, counter) for left and right jog.
    pub jog: [(bool, u16); 2],
    pub jog_cw: [bool; 2],
    pub jog_moving: [bool; 2],
}

pub fn parse_input(r: &[u8]) -> Option<Input> {
    if r.len() < 0x4a || r[1] != 0x20 {
        return None;
    }
    let gate = r[0x10] & 0x80 != 0;
    let mut i = Input {
        deck_enabled: [
            r[2] & 0x80 != 0,
            r[2] & 0x40 != 0,
            r[2] & 0x20 != 0,
            r[2] & 0x10 != 0,
        ],
        left_is_deck3: r[2] & 0x08 != 0,
        right_is_deck4: r[2] & 0x04 != 0,
        time_mode: [
            r[4] & 0x80 != 0,
            r[4] & 0x40 != 0,
            r[4] & 0x20 != 0,
            r[4] & 0x10 != 0,
        ],
        auto_cue: [
            r[4] & 0x08 != 0,
            r[4] & 0x04 != 0,
            r[4] & 0x02 != 0,
            r[4] & 0x01 != 0,
        ],
        screen_info: gate && r[0x11] & 0x10 != 0,
        screen_filter: gate && r[0x11] & 0x08 != 0,
        deck_flags: r[0x12],
        ..Default::default()
    };
    for (j, base) in [0x16usize, 0x35].into_iter().enumerate() {
        i.deck_memory[j] = r[base + 1] & 0x02 != 0;
        i.deck_delete[j] = r[base + 1] & 0x01 != 0;
        i.jog[j] = (r[base + 2] & 0x10 != 0, u16::from_le_bytes([r[base + 0x13], r[base + 0x14]]));
        i.jog_cw[j] = r[base + 2] & 0x20 != 0;
        i.jog_moving[j] = r[base + 2] & 0x40 != 0;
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
        let d = DeckState {
            loaded: true,
            current_ms: 0,
            total_ms: 236_400,
            bpm: 132.0,
            key: Some(Key { tonic: 5, minor: true }),
            ..Default::default()
        };
        let p = control(&[d, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(&p[..2], &[0x00, 0x21]);
        assert_eq!(p[4], 0x04);
        assert_eq!(p[11], 0xb4);
        assert_eq!(p[12], 0x80);
        assert_eq!(&p[17..21], &[0x03, 0x38, 0x90, 0x01]);
        assert_eq!(&p[48..50], &[0x84, 0x00]);
        assert_eq!(p[62], 0x12);
        assert_eq!(p[63], 0x0d);
        assert_eq!(&p[84..90], &CONTROL_TEMPLATE[84..90]);
    }

    #[test]
    fn control_deck_controls_and_bpm_parts() {
        assert_eq!(TempoRange::from_percent(6.0), TempoRange::Pct6);
        assert_eq!(TempoRange::from_percent(10.0), TempoRange::Pct10);
        assert_eq!(TempoRange::from_percent(16.0), TempoRange::Pct16);
        assert_eq!(TempoRange::from_percent(100.0), TempoRange::Wide);
        assert_eq!(tempo_bytes(3.20), 320i16.to_le_bytes());
        assert_eq!(tempo_bytes(-6.05), (-605i16).to_le_bytes());
        assert_eq!(bpm_parts(132.57), ([0x84, 0x50], 7));
        assert_eq!(bpm_parts(256.0), ([0x00, 0x01], 0));
        assert_eq!(bpm_parts(999.99), ([0xe7, 0x93], 9));

        // Unloaded deck 1 clears stale template bits (tempo range/MT/tempo pct).
        let u = control(&[DeckState::default(), DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(u[6], 0x10);
        assert_eq!(u[11], 0x00);
        assert_eq!(u[12], 0x80);
        assert_eq!(&u[26..28], &[0, 0]);
        assert_eq!(&u[28..34], &[0, 0, 0x80, 0, 0, 0]);
        assert_eq!(u[63], 0x0d);

        let d = DeckState {
            loaded: true,
            play_status: PlayStatus::Playing,
            tempo_range: TempoRange::Pct16,
            tempo_pct: -2.50,
            current_ms: 15_000,
            total_ms: 200_000,
            bpm: 124.83,
            original_bpm: 128.04,
            master_tempo: true,
            master: true,
            sync_mode: SyncMode::Blink,
            quantize: true,
            key_sync: true,
            key: Some(Key { tonic: 9, minor: true }),
            key_shift: -3,
            slip: true,
            slip_active: true,
            slip_ms: Some(16_000),
            cue_ms: Some(1_250),
            loop_active: false,
            ..Default::default()
        };
        let p = control(&[d, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(p[4], 0x01); // Playing + slip
        assert_eq!(p[6], (3 << 4) | 0x04); // Pct16 + MasterTempo
        assert_eq!(p[7], 0x80 | (2 << 4)); // Master + SyncMode::Blink
        assert_eq!(p[8], 0x08 | 0x04 | 0x01); // Quantize + KeySync + 0x01
        assert_eq!(p[10], 0x04); // Slip active
        assert_eq!(p[11], 0xb4); // Loop inactive
        assert_eq!(p[12], 0x80);
        assert_eq!(i16::from_le_bytes([p[26], p[27]]), -250);
        assert_eq!(&p[24..26], &[124, 0x80]);
        assert_eq!(&p[42..44], &[124, 0x80]);
        assert_eq!(&p[48..50], &[128, 0x00]);
        assert_eq!(p[50], 0x33);
        assert_eq!(p[51], 0x40);
        assert_eq!(&p[28..34], &[0, 0, 0x80, 0, 0, 0]);
        assert_eq!(&p[34..37], &u24_le(1_250));
        assert_eq!(&p[37..41], &time_bytes(16_000));
        assert_eq!(p[63], 10); // 13 - 3

        let paused = DeckState {
            loaded: true,
            play_status: PlayStatus::Paused,
            slip: false,
            ..Default::default()
        };
        let pp = control(&[paused, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(pp[4], 0x02);
    }

    #[test]
    fn control_loop_overlay() {
        assert_eq!(beat_loop_code(false, 4.0), 0x00);
        assert_eq!(beat_loop_code(true, 1.0 / 128.0), 0x03);
        assert_eq!(beat_loop_code(true, 1.0 / 3.0), 0x09);
        assert_eq!(beat_loop_code(true, 3.0 / 4.0), 0x0b);
        assert_eq!(beat_loop_code(true, 4.0), 0x0e);
        assert_eq!(beat_loop_code(true, 1.5), 0x17);
        assert_eq!(beat_loop_code(true, 9.0), 0x1c);
        assert_eq!(beat_loop_code(true, 512.0), 0x15);
        assert_eq!(beat_loop_code(true, 0.0), 0x01); // manual loop

        let beat_loop = DeckState {
            loaded: true,
            loop_active: true,
            loop_in_ms: Some(10_000),
            loop_out_ms: Some(12_000),
            loop_beats: 4.0,
            ..Default::default()
        };
        let p = control(&[beat_loop, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(p[11], 0xbc);
        assert_eq!(p[12], 0x0e); // active bit cleared + 4-beat code
        assert_eq!(u32::from_le_bytes([p[28], p[29], p[30], 0]), 10_000);
        assert_eq!(u32::from_le_bytes([p[31], p[32], p[33], 0]), 12_000);

        let manual = DeckState {
            loaded: true,
            loop_active: true,
            loop_in_ms: Some(5_000),
            loop_out_ms: Some(6_789),
            loop_beats: 0.0,
            ..Default::default()
        };
        let mp = control(&[manual, DeckState::default(), DeckState::default(), DeckState::default()]);
        assert_eq!(mp[11], 0xbc);
        assert_eq!(mp[12], 0x01);
        assert_eq!(u32::from_le_bytes([mp[28], mp[29], mp[30], 0]), 5_000);
        assert_eq!(u32::from_le_bytes([mp[31], mp[32], mp[33], 0]), 6_789);
    }

    #[test]
    fn cues_layout() {
        let c = cues_empty(1, 236_400);
        assert_eq!(&c[6..18], &[0x03, 0x38, 0x90, 0x01, 0x0a, 0x00, 0x00, 0x9e, 0x2f, 0x27, 0x01, 0x00]);
    }

    #[test]
    fn hot_cues_layout() {
        let mut slots = [HotCue::empty(); 8];
        slots[0] = HotCue::point(2_500, 0x2E);
        slots[3] = HotCue { kind: 5, color: 0x7F, pos_ms: 65_123 }; // clamps kind->3, color->0
        let p = hot_cues(2, 236_400, &slots);
        assert_eq!(&p[..6], &[0x20, DataId::HotCues as u8, 1, 0, 1, 0]);
        assert_eq!(&p[6..10], &[0x03, 0x38, 0x90, 0x01]);
        assert_eq!(&p[10..16], &[1, 0x2E, 0, 2, 0xf4, 0x01]);
        assert_eq!(&p[16..28], &[0; 12]);
        assert_eq!(&p[28..34], &[3, 0, 1, 5, 123, 0]);
        assert_eq!(&p[34..58], &[0; 24]);

        let empty = hot_cues_empty(1, 236_400);
        assert_eq!(&empty[6..10], &[0x03, 0x38, 0x90, 0x01]);
        assert_eq!(&empty[10..58], &[0; 48]);
    }

    #[test]
    fn key_browse_code_matches_rekordbox_tables() {
        // Exact Pioneer 1..=24 table from rekordbox 7 arm64 0x102f2191c and 0x102ed33bc:
        // Major C..B = 1,3,5,7,9,11,13,15,17,19,21,23
        // Minor C..B = 8,10,12,14,16,18,20,22,24,2,4,6
        let want_maj = [1u8, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23];
        let want_min = [8u8, 10, 12, 14, 16, 18, 20, 22, 24, 2, 4, 6];
        for t in 0..12u8 {
            let maj = Key { tonic: t, minor: false };
            let min = Key { tonic: t, minor: true };
            assert_eq!(maj.code(), want_maj[t as usize]);
            assert_eq!(maj.browse_code(), want_maj[t as usize]);
            assert_eq!(Key::from_code(want_maj[t as usize]), Some(maj));
            assert_eq!(min.code(), want_min[t as usize]);
            assert_eq!(min.browse_code(), want_min[t as usize]);
            assert_eq!(Key::from_code(want_min[t as usize]), Some(min));
        }
        assert_eq!(Key::from_code(0), None);
        assert_eq!(Key::from_code(25), None);
    }

    #[test]
    fn time_bytes_negative_and_max_clamp() {
        assert_eq!(time_bytes(0), [0, 0, 0, 0]);
        assert_eq!(decode_time_ms([0, 0, 0, 0]), 0);
        // Negative sign bit lives on byte 1 (seconds), not byte 0 (minutes).
        let neg = time_bytes(-65_432);
        assert_eq!(neg, [1, 0x80 | 5, 0xb0, 0x01]);
        assert_eq!(decode_time_ms(neg), -65_432);
        // Clamps to 255:59.999 (15,359,999 ms = 0x00ea5fff).
        let max = time_bytes(20_000_000);
        assert_eq!(max, [255, 59, 0xe7, 0x03]);
        assert_eq!(decode_time_ms(max), 15_359_999);
    }

    #[test]
    fn memory_cues_and_parse_input_and_sysex() {
        let cues = [
            MemoryCue::point(2_500, 3),
            MemoryCue::loop_cue(10_000, 5, true),
        ];
        let mc = memory_cues(1, 236_400, &cues);
        assert_eq!(&mc[6..11], &[0x03, 0x38, 0x90, 0x01, 10]);
        assert_eq!(&mc[11..17], &[1, 3, 0, 2, 0xf4, 0x01]);
        assert_eq!(&mc[17..23], &[3, 5, 0, 10, 0, 0]);
        assert_eq!(&mc[23..29], &EMPTY_CUE);

        let mut r = vec![0u8; 256];
        r[1] = 0x20;
        r[2] = 0b1100_1001; // d1/d2 enabled, left_is_deck3, right modifier
        r[4] = 0b1010_0101;
        r[0x10] = 0x80;
        r[0x11] = 0x18; // info + filter
        r[0x12] = 0x05;
        r[0x17] = 0x03; // memory + delete
        r[0x18] = 0x70; // moving + cw + touch
        r[0x29..0x2b].copy_from_slice(&1000u16.to_le_bytes());
        r[0x37] = 0x40; // moving, ccw, no touch
        r[0x48..0x4a].copy_from_slice(&20u16.to_le_bytes());
        let inp = parse_input(&r).unwrap();
        assert_eq!(inp.deck_enabled, [true, true, false, false]);
        assert!(inp.left_is_deck3 && !inp.right_is_deck4);
        assert_eq!(inp.time_mode, [true, false, true, false]);
        assert_eq!(inp.auto_cue, [false, true, false, true]);
        assert!(inp.screen_info && inp.screen_filter);
        assert_eq!(inp.deck_flags, 0x05);
        assert_eq!(inp.deck_memory, [true, false]);
        assert_eq!(inp.deck_delete, [true, false]);
        assert_eq!(inp.jog, [(true, 1000), (false, 20)]);
        assert_eq!(inp.jog_cw, [true, false]);
        assert_eq!(inp.jog_moving, [true, true]);
        assert_eq!(jog_delta_u16(65530, 5, true), 11);
        assert_eq!(jog_delta_u16(5, 65530, false), -11);

        let ps = play_status_sysex(1, 1, 10_000.0, 12800);
        assert_eq!(&ps[..12], &[0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x31, 1, 1]);
        assert_eq!(&ps[12..18], &[0x01, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(ps[24], 0xF7);
        let bn = beat_notify_sysex(0, 1, -1, 0, 0, 0);
        assert_eq!(&bn[..11], &[0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B, 0x00, 0x32, 0]);
        assert_eq!(&bn[19..27], &[0x0f; 8]);
        assert_eq!(&bn[27..33], &[0x0f; 6]);
        assert_eq!(bn[35], 0xF7);

        let p_flags = control_with_flags(&[DeckState::default(), DeckState::default(), DeckState::default(), DeckState::default()], 0x0A);
        assert_eq!(p_flags[2], 0x0A);
    }

    #[test]
    fn browse_detailed_and_album_art_layouts() {
        let lines = vec![
            BrowseLine {
                icon: BrowseIcon::Track,
                selected: true,
                loaded: false,
                bpm: Some(128.4),
                key: Some(Key { tonic: 9, minor: true }), // Am = 8A -> Pioneer code 2
                text: "Hi".into(),
            },
            BrowseLine {
                icon: BrowseIcon::Folder,
                selected: false,
                loaded: false,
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
        // Row 1: idx=1, selected|track=0x84, flags=0, bpm=128.4 -> [4, 128, 0], key=2, pad=0, "Hi"
        assert_eq!(
            &p[12..26],
            &[1, 0x84, 0, 4, 128, 0, 2, 0, b'H', 0, b'i', 0, 0, 0]
        );
        // Row 2: idx=2, folder=0x01, bpm=[0,0,0], key=0, "A"
        assert_eq!(&p[26..38], &[2, 0x01, 0, 0, 0, 0, 0, 0, b'A', 0, 0, 0]);

        // Loaded track highlight sets icon=0x0f, flags=0x02.
        let loaded_line = vec![BrowseLine { icon: BrowseIcon::Track, loaded: true, text: "L".into(), ..Default::default() }];
        let lreps = browse("S", &loaded_line);
        assert_eq!(&lreps[0][6 + 12..6 + 15], &[1, 0x0f, 0x02]);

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
