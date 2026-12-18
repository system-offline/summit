//! Pro DJ Link packet parsing (pure). Layouts from Deep Symmetry's "DJ Link Ecosystem Analysis"
//! (dysentery); offsets are from the start of the UDP payload, integers big-endian.
//!
//! Only packets that a passive listener can receive are decoded:
//! - UDP 50000 broadcast: keep-alive `06` (device announces itself every ~1.5–2 s).
//! - UDP 50001 broadcast: beat `28`, channels-on-air `03` (mixer), CDJ-3000 absolute position `0b`.
//! - UDP 50002: CDJ status `0a`. Players send it **unicast to announced devices**, so a passive
//!   listener only sees it when something on this Mac announced itself (rekordbox) or the switch
//!   mirrors traffic. Parsed when it arrives, never solicited.

use serde::Serialize;

pub const MAGIC: [u8; 10] = *b"Qspt1WmJOL";
pub const PORT_ANNOUNCE: u16 = 50000;
pub const PORT_BEAT: u16 = 50001;
pub const PORT_STATUS: u16 = 50002;

/// Pitch value that means ±0 % (`0x00100000`).
pub const PITCH_NORMAL: f64 = 1_048_576.0;

fn u16be(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32be(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn name(b: &[u8], from: usize, to: usize) -> String {
    let s = b.get(from..to.min(b.len())).unwrap_or(&[]);
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..end]).trim().to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct KeepAlive {
    pub name: String,
    pub device: u8,
    /// 1 = player, 2 = mixer, 3 = computer (rekordbox), as reported at 0x25 (0 if absent).
    pub device_type: u8,
    pub mac: String,
    pub ip: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Beat {
    pub name: String,
    pub device: u8,
    pub next_beat_ms: u32,
    pub next_bar_ms: u32,
    /// Playback speed multiplier (1.0 = ±0 %).
    pub pitch: f64,
    /// Track BPM (at ±0 %).
    pub bpm: f64,
    /// 1..4.
    pub beat_in_bar: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AbsPosition {
    pub device: u8,
    pub track_length_s: u32,
    pub playhead_ms: u32,
    /// Pitch in percent (signed).
    pub pitch_pct: f64,
    /// Effective BPM (with pitch).
    pub effective_bpm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OnAir {
    pub device: u8,
    /// Channel 1..n on air.
    pub channels: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub name: String,
    pub device: u8,
    /// Player the track was loaded from, slot (3 USB, 2 SD, 4 rekordbox, 7 USB 2), track type.
    pub source_player: u8,
    pub slot: u8,
    pub track_type: u8,
    /// rekordbox database id on that media (0 = none).
    pub rekordbox_id: u32,
    pub playing: bool,
    pub master: bool,
    pub synced: bool,
    pub on_air: bool,
    pub pitch: f64,
    pub bpm: Option<f64>,
    pub beat: Option<u32>,
    pub beat_in_bar: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "packet", rename_all = "snake_case")]
pub enum Packet {
    KeepAlive(KeepAlive),
    Beat(Beat),
    AbsPosition(AbsPosition),
    OnAir(OnAir),
    Status(Status),
    /// A valid Pro DJ Link packet Summit doesn't decode (type byte, port).
    Other { port: u16, kind: u8, len: usize },
}

/// Why a datagram wasn't decoded.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Reject {
    NotProDjLink,
    /// Right port, too short for its type (truncated, or an encrypted/changed layout).
    Short { kind: u8, len: usize },
}

/// Decode one UDP payload received on `port`.
pub fn parse(port: u16, b: &[u8]) -> Result<Packet, Reject> {
    if b.len() < 0x0b || b[..10] != MAGIC {
        return Err(Reject::NotProDjLink);
    }
    let kind = b[0x0a];
    let short = || Reject::Short { kind, len: b.len() };
    match (port, kind) {
        (PORT_ANNOUNCE, 0x06) => {
            if b.len() < 0x30 {
                return Err(short());
            }
            Ok(Packet::KeepAlive(KeepAlive {
                name: name(b, 0x0c, 0x20),
                device: b[0x24],
                device_type: b.get(0x25).copied().unwrap_or(0),
                mac: b[0x26..0x2c].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":"),
                ip: format!("{}.{}.{}.{}", b[0x2c], b[0x2d], b[0x2e], b[0x2f]),
            }))
        }
        (PORT_BEAT, 0x28) => {
            if b.len() < 0x5d {
                return Err(short());
            }
            Ok(Packet::Beat(Beat {
                name: name(b, 0x0b, 0x1f),
                device: b[0x21],
                next_beat_ms: u32be(b, 0x24).unwrap_or(0),
                next_bar_ms: u32be(b, 0x2c).unwrap_or(0),
                pitch: u32be(b, 0x54).unwrap_or(0x0010_0000) as f64 / PITCH_NORMAL,
                bpm: u16be(b, 0x5a).unwrap_or(0) as f64 / 100.0,
                beat_in_bar: b[0x5c],
            }))
        }
        (PORT_BEAT, 0x0b) => {
            if b.len() < 0x3c {
                return Err(short());
            }
            Ok(Packet::AbsPosition(AbsPosition {
                device: b[0x21],
                track_length_s: u32be(b, 0x24).unwrap_or(0),
                playhead_ms: u32be(b, 0x28).unwrap_or(0),
                pitch_pct: u32be(b, 0x2c).unwrap_or(0) as i32 as f64 / 100.0,
                effective_bpm: u32be(b, 0x38).unwrap_or(0) as f64 / 10.0,
            }))
        }
        (PORT_BEAT, 0x03) => {
            if b.len() < 0x28 {
                return Err(short());
            }
            // 4 channels at 0x24..0x27 (6-channel mixers send a longer packet with 2 more).
            let n = if b.len() >= 0x2e { 6 } else { 4 };
            let idx = [0x24usize, 0x25, 0x26, 0x27, 0x2c, 0x2d];
            Ok(Packet::OnAir(OnAir {
                device: b[0x21],
                channels: idx[..n].iter().map(|&o| b.get(o).copied().unwrap_or(0) != 0).collect(),
            }))
        }
        (PORT_STATUS, 0x0a) => {
            if b.len() < 0xa7 {
                return Err(short());
            }
            let flags = b[0x89];
            let bpm = u16be(b, 0x92).filter(|&v| v != 0xffff).map(|v| v as f64 / 100.0);
            let beat = u32be(b, 0xa0).filter(|&v| v != 0xffff_ffff);
            Ok(Packet::Status(Status {
                name: name(b, 0x0b, 0x1f),
                device: b[0x21],
                source_player: b[0x28],
                slot: b[0x29],
                track_type: b[0x2a],
                rekordbox_id: u32be(b, 0x2c).unwrap_or(0),
                playing: flags & 0x40 != 0,
                master: flags & 0x20 != 0,
                synced: flags & 0x10 != 0,
                on_air: flags & 0x08 != 0,
                pitch: u32be(b, 0x8c).unwrap_or(0x0010_0000) as f64 / PITCH_NORMAL,
                bpm,
                beat,
                beat_in_bar: b[0xa6],
            }))
        }
        _ => Ok(Packet::Other { port, kind, len: b.len() }),
    }
}

/// Synthetic packets in the documented layouts, for tests and the app's "simulate" mode.
pub mod synth {
    use super::*;

    fn header(kind: u8, len: usize, name: &str) -> Vec<u8> {
        let mut b = vec![0u8; len];
        b[..10].copy_from_slice(&MAGIC);
        b[0x0a] = kind;
        let n = name.as_bytes();
        b[0x0b..0x0b + n.len().min(20)].copy_from_slice(&n[..n.len().min(20)]);
        b
    }

    pub fn keep_alive(name: &str, device: u8, device_type: u8, ip: [u8; 4]) -> Vec<u8> {
        let mut b = vec![0u8; 0x36];
        b[..10].copy_from_slice(&MAGIC);
        b[0x0a] = 0x06;
        let n = name.as_bytes();
        b[0x0c..0x0c + n.len().min(20)].copy_from_slice(&n[..n.len().min(20)]);
        b[0x20] = 0x01;
        b[0x21] = 0x02;
        b[0x22..0x24].copy_from_slice(&0x36u16.to_be_bytes());
        b[0x24] = device;
        b[0x25] = device_type;
        b[0x26..0x2c].copy_from_slice(&[0xc8, 0x3d, 0xfc, 0x00, 0x00, device]);
        b[0x2c..0x30].copy_from_slice(&ip);
        b
    }

    pub fn beat(name: &str, device: u8, bpm: f64, pitch: f64, beat_in_bar: u8) -> Vec<u8> {
        let mut b = header(0x28, 0x60, name);
        b[0x21] = device;
        let beat_ms = (60_000.0 / (bpm * pitch)) as u32;
        b[0x24..0x28].copy_from_slice(&beat_ms.to_be_bytes());
        b[0x28..0x2c].copy_from_slice(&(2 * beat_ms).to_be_bytes());
        b[0x2c..0x30].copy_from_slice(&(beat_ms * (5 - beat_in_bar as u32)).to_be_bytes());
        b[0x54..0x58].copy_from_slice(&((pitch * PITCH_NORMAL).round() as u32).to_be_bytes());
        b[0x5a..0x5c].copy_from_slice(&((bpm * 100.0).round() as u16).to_be_bytes());
        b[0x5c] = beat_in_bar;
        b[0x5f] = device;
        b
    }

    pub fn abs_position(device: u8, track_length_s: u32, playhead_ms: u32, pitch_pct: f64, effective_bpm: f64) -> Vec<u8> {
        let mut b = header(0x0b, 0x3c, "CDJ-3000");
        b[0x21] = device;
        b[0x24..0x28].copy_from_slice(&track_length_s.to_be_bytes());
        b[0x28..0x2c].copy_from_slice(&playhead_ms.to_be_bytes());
        b[0x2c..0x30].copy_from_slice(&((pitch_pct * 100.0).round() as i32 as u32).to_be_bytes());
        b[0x38..0x3c].copy_from_slice(&((effective_bpm * 10.0).round() as u32).to_be_bytes());
        b
    }

    pub fn on_air(mixer: u8, channels: [bool; 4]) -> Vec<u8> {
        let mut b = header(0x03, 0x2d, "DJM-900NXS2");
        b[0x21] = mixer;
        for (i, on) in channels.iter().enumerate() {
            b[0x24 + i] = *on as u8;
        }
        b
    }

    #[allow(clippy::too_many_arguments)]
    pub fn status(device: u8, rekordbox_id: u32, playing: bool, on_air: bool, bpm: f64, pitch: f64, beat: u32) -> Vec<u8> {
        let mut b = header(0x0a, 0x11c, "CDJ-2000NXS2");
        b[0x21] = device;
        b[0x28] = device;
        b[0x29] = 3;
        b[0x2a] = 1;
        b[0x2c..0x30].copy_from_slice(&rekordbox_id.to_be_bytes());
        b[0x89] = (playing as u8) << 6 | (on_air as u8) << 3;
        b[0x8c..0x90].copy_from_slice(&((pitch * PITCH_NORMAL).round() as u32).to_be_bytes());
        b[0x92..0x94].copy_from_slice(&((bpm * 100.0).round() as u16).to_be_bytes());
        b[0xa0..0xa4].copy_from_slice(&beat.to_be_bytes());
        b[0xa6] = ((beat.max(1) - 1) % 4 + 1) as u8;
        b
    }
}
