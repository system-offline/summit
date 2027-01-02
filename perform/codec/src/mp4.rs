//! Just enough MP4/M4A parsing to decode the way Apple does: the audio track's sample entry (codec,
//! FairPlay protection), its AudioSpecificConfig (HE-AAC / SBR / PS), and the gapless trims (edit
//! list, iTunSMPB). symphonia's isomp4 reader ignores edit lists, so AAC came out 2112 frames late.
//!
//! Reads only the box headers and `moov` (the media data is skipped with seeks). Read-only.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// What the first audio track of an MP4 file says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mp4Audio {
    /// Sample entry fourcc: `mp4a`, `alac`, `drms` (FairPlay), `enca`, `ac-3`, …
    pub entry: [u8; 4],
    /// FairPlay / CENC protected: a `drms`/`drmi`/`enca`/`p…` entry or a `sinf` box in the entry.
    pub protected: bool,
    /// AAC audio object type from the AudioSpecificConfig (2 = LC, 5 = SBR, 29 = PS), if AAC.
    pub aot: Option<u8>,
    /// HE-AAC signalled anywhere (AOT 5/29, or the backward-compatible SBR sync extension).
    pub sbr: bool,
    /// Core (AAC-LC) sampling rate from the AudioSpecificConfig.
    pub asc_rate: Option<u32>,
    pub channels: u16,
    pub entry_rate: u32,
    pub bits: u16,
    pub media_timescale: u32,
    pub movie_timescale: u32,
    /// Total media duration from `stts`, in media timescale units.
    pub media_duration: u64,
    /// First non-empty edit: (media_time in media timescale, segment duration in movie timescale).
    pub edit: Option<(i64, u64)>,
    /// iTunSMPB: (encoder delay, padding, valid frames).
    pub smpb: Option<(u64, u64, u64)>,
}

impl Mp4Audio {
    pub fn is_aac(&self) -> bool {
        self.aot.is_some()
    }

    /// Frames to drop from the start and the valid frame count, at the decoded `rate`, as Apple's
    /// AudioFile computes them: the edit list first, else iTunSMPB, else nothing.
    pub fn trims(&self, rate: u32) -> (u64, Option<u64>) {
        let to_rate = |t: u64, ts: u32| -> u64 {
            if ts == 0 || ts == rate {
                t
            } else {
                ((t as u128 * rate as u128 + ts as u128 / 2) / ts as u128) as u64
            }
        };
        if let Some((media_time, seg)) = self.edit {
            let start = to_rate(media_time.max(0) as u64, self.media_timescale);
            let total = if seg > 0 { Some(to_rate(seg, self.movie_timescale)) } else { None };
            // an edit that covers the whole media from 0 says nothing: fall through to iTunSMPB
            let whole = start == 0
                && total.is_none_or(|t| t >= to_rate(self.media_duration, self.media_timescale));
            if !whole || self.smpb.is_none() {
                return (start, total);
            }
        }
        if let Some((delay, _pad, valid)) = self.smpb {
            return (delay, (valid > 0).then_some(valid));
        }
        (0, None)
    }
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn be64(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[..8].try_into().unwrap())
}

/// Iterate the child boxes of `b`: (type, body).
fn boxes(b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut off = 0usize;
    std::iter::from_fn(move || {
        if off + 8 > b.len() {
            return None;
        }
        let mut size = be32(&b[off..]) as usize;
        let typ: [u8; 4] = b[off + 4..off + 8].try_into().unwrap();
        let mut hdr = 8;
        if size == 1 {
            if off.checked_add(16).is_none_or(|e| e > b.len()) {
                return None;
            }
            size = usize::try_from(be64(&b[off + 8..])).ok()?;
            hdr = 16;
        } else if size == 0 {
            size = b.len() - off;
        }
        let end = off.checked_add(size)?;
        if size < hdr || end > b.len() {
            return None;
        }
        let body = &b[off + hdr..end];
        off = end;
        Some((typ, body))
    })
}

fn child<'a>(b: &'a [u8], t: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).find(|(ty, _)| ty == t).map(|(_, body)| body)
}

/// Is this an MP4 family file (by its first box)?
pub fn sniff(head: &[u8]) -> bool {
    head.len() >= 8 && matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip")
}

/// Parse `path`'s moov. `None` if it isn't an MP4 or has no audio track.
pub fn parse(path: &Path) -> std::io::Result<Option<Mp4Audio>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; 16];
    let n = f.read(&mut head)?;
    if !sniff(&head[..n]) {
        return Ok(None);
    }
    let mut off = 0u64;
    while off.checked_add(8).is_some_and(|e| e <= len) {
        f.seek(SeekFrom::Start(off))?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8])?;
        let mut size = be32(&h) as u64;
        let mut hdr = 8u64;
        if size == 1 {
            f.read_exact(&mut h[8..16])?;
            size = be64(&h[8..]);
            hdr = 16;
        } else if size == 0 {
            size = len - off;
        }
        if size < hdr {
            break;
        }
        if &h[4..8] == b"moov" {
            let body_len = (size - hdr).min(len - off - hdr);
            if body_len > 32 << 20 {
                return Ok(None);
            }
            let cap = body_len as usize;
            let mut moov: Vec<u8> = Vec::new();
            if moov.try_reserve_exact(cap).is_err() {
                return Ok(None);
            }
            moov.resize(cap, 0);
            f.read_exact(&mut moov)?;
            return Ok(parse_moov(&moov));
        }
        match off.checked_add(size) {
            Some(next) if next > off && next <= len => off = next,
            _ => break,
        }
    }
    Ok(None)
}

/// Parse a `moov` body.
pub fn parse_moov(moov: &[u8]) -> Option<Mp4Audio> {
    let mut a = Mp4Audio::default();
    if let Some(mvhd) = child(moov, b"mvhd") {
        a.movie_timescale = if mvhd.first() == Some(&1) { be32(mvhd.get(20..24)?) } else { be32(mvhd.get(12..16)?) };
    }
    let trak = boxes(moov).filter(|(t, _)| t == b"trak").map(|(_, b)| b).find(|trak| {
        child(trak, b"mdia").and_then(|m| child(m, b"hdlr")).and_then(|h| h.get(8..12)) == Some(b"soun")
    })?;
    let mdia = child(trak, b"mdia")?;
    if let Some(mdhd) = child(mdia, b"mdhd") {
        a.media_timescale = if mdhd.first() == Some(&1) { be32(mdhd.get(20..24)?) } else { be32(mdhd.get(12..16)?) };
    }
    if let Some(elst) = child(trak, b"edts").and_then(|e| child(e, b"elst")) {
        let v1 = elst.first() == Some(&1);
        let count = be32(elst.get(4..8)?) as usize;
        let esz = if v1 { 20 } else { 12 };
        for i in 0..count {
            let e = elst.get(8 + i * esz..8 + (i + 1) * esz)?;
            let (dur, mt) = if v1 { (be64(e), be64(&e[8..]) as i64) } else { (be32(e) as u64, be32(&e[4..]) as i32 as i64) };
            if mt >= 0 {
                a.edit = Some((mt, dur));
                break;
            }
        }
    }
    let stbl = child(mdia, b"minf").and_then(|m| child(m, b"stbl"))?;
    if let Some(stts) = child(stbl, b"stts") {
        let n = be32(stts.get(4..8)?) as usize;
        for i in 0..n {
            let e = stts.get(8 + i * 8..16 + i * 8)?;
            let delta = (be32(e) as u64).saturating_mul(be32(&e[4..]) as u64);
            a.media_duration = a.media_duration.saturating_add(delta);
        }
    }
    let stsd = child(stbl, b"stsd")?;
    let entry = boxes(stsd.get(8..)?).next()?;
    a.entry = entry.0;
    let e = entry.1;
    // audio sample entry: 6 reserved + 2 dref, then version (2) … channels @16, bits @18, rate @24 (16.16)
    let version = u16::from_be_bytes(e.get(8..10)?.try_into().ok()?);
    a.channels = u16::from_be_bytes(e.get(16..18)?.try_into().ok()?);
    a.bits = u16::from_be_bytes(e.get(18..20)?.try_into().ok()?);
    a.entry_rate = be32(e.get(24..28)?) >> 16;
    let kids_at = match version {
        1 => 28 + 16,
        2 => 28 + 36,
        _ => 28,
    };
    let kids = e.get(kids_at..).unwrap_or(&[]);
    a.protected = matches!(&a.entry, b"drms" | b"drmi" | b"enca" | b"paac" | b"pac3" | b"pec3")
        || boxes(kids).any(|(t, _)| &t == b"sinf");
    // ALAC's magic cookie: version/flags, frameLength (4), compatibleVersion (1), bitDepth (1)
    if let Some(c) = child(kids, b"alac").and_then(|c| c.get(9)) {
        a.bits = *c as u16;
    }
    let esds = child(kids, b"esds").or_else(|| child(kids, b"wave").and_then(|w| child(w, b"esds")));
    if let Some(esds) = esds {
        if let Some(asc) = esds.get(4..).and_then(asc_from_esds) {
            parse_asc(&asc, &mut a);
        }
    }
    // iTunSMPB: moov/udta/meta/ilst/----(mean com.apple.iTunes, name iTunSMPB, data)
    if let Some(i) = find(moov, b"iTunSMPB") {
        if let Some(d) = find(&moov[i..], b"data") {
            // 'data' + type (4) + locale (4), then the text
            let at = i + d + 4 + 8;
            a.smpb = moov.get(at..(at + 200).min(moov.len())).and_then(parse_smpb);
        }
    }
    Some(a)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// " 00000000 00000840 000002DC 00000000009B10E4 …" → (delay, padding, valid frames).
pub fn parse_smpb(text: &[u8]) -> Option<(u64, u64, u64)> {
    let s: String = text.iter().take_while(|&&c| c == b' ' || c.is_ascii_hexdigit()).map(|&c| c as char).collect();
    let f: Vec<u64> = s.split_whitespace().take(4).filter_map(|w| u64::from_str_radix(w, 16).ok()).collect();
    if f.len() < 4 {
        return None;
    }
    Some((f[1], f[2], f[3]))
}

/// ES_Descriptor → DecoderConfigDescriptor → DecoderSpecificInfo (the AudioSpecificConfig).
fn asc_from_esds(b: &[u8]) -> Option<Vec<u8>> {
    fn desc(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let tag = *b.first()?;
        let mut len = 0usize;
        let mut i = 1;
        loop {
            let c = *b.get(i)?;
            len = (len << 7) | (c & 0x7f) as usize;
            i += 1;
            if c & 0x80 == 0 || i > 4 {
                break;
            }
        }
        let body = b.get(i..i + len)?;
        Some((tag, body, &b[i + len..]))
    }
    let (tag, es, _) = desc(b)?;
    if tag != 3 {
        return None;
    }
    let flags = *es.get(2)?;
    let mut i = 3;
    if flags & 0x80 != 0 {
        i += 2;
    }
    if flags & 0x40 != 0 {
        i += 1 + *es.get(i)? as usize;
    }
    if flags & 0x20 != 0 {
        i += 2;
    }
    let mut rest = es.get(i..)?;
    while !rest.is_empty() {
        let (t, body, next) = desc(rest)?;
        if t == 4 {
            let mut r = body.get(13..)?;
            while !r.is_empty() {
                let (t2, b2, n2) = desc(r)?;
                if t2 == 5 {
                    return Some(b2.to_vec());
                }
                r = n2;
            }
        }
        rest = next;
    }
    None
}

struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}
impl Bits<'_> {
    fn get(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.b.get(self.pos / 8)?;
            v = (v << 1) | ((byte >> (7 - self.pos % 8)) & 1) as u32;
            self.pos += 1;
        }
        Some(v)
    }
    fn left(&self) -> usize {
        (self.b.len() * 8).saturating_sub(self.pos)
    }
}

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

fn parse_asc(asc: &[u8], a: &mut Mp4Audio) {
    let mut r = Bits { b: asc, pos: 0 };
    let mut aot = || -> Option<u8> {
        let v = r.get(5)?;
        Some(if v == 31 { 32 + r.get(6)? as u8 } else { v as u8 })
    };
    let Some(t) = aot() else { return };
    let mut rate = || -> Option<u32> {
        let i = r.get(4)?;
        Some(if i == 15 { r.get(24)? } else { *RATES.get(i as usize).unwrap_or(&0) })
    };
    let Some(core_rate) = rate() else { return };
    a.asc_rate = Some(core_rate);
    let Some(_chan) = r.get(4) else { return };
    if t == 5 || t == 29 {
        // explicit hierarchical signalling: the extension rate and core AOT follow; the AOT we
        // report is the signalled one (5 = HE-AAC, 29 = HE-AAC v2)
        a.sbr = true;
        a.aot = Some(t);
        return;
    }
    a.aot = Some(t);
    // GASpecificConfig for LC: frameLengthFlag, dependsOnCoreCoder (+14), extensionFlag
    if t == 2 {
        let _ = r.get(1);
        if r.get(1) == Some(1) {
            let _ = r.get(14);
        }
        let _ = r.get(1);
        // backward-compatible explicit signalling: syncExtensionType 0x2b7
        if r.left() >= 16 && r.get(11) == Some(0x2b7) {
            let ext = r.get(5);
            if ext == Some(5) && r.get(1) == Some(1) {
                a.sbr = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smpb() {
        let t = b" 00000000 00000840 000002DC 00000000009B10E4 00000000 00000000";
        assert_eq!(parse_smpb(t), Some((0x840, 0x2dc, 0x9b10e4)));
    }

    #[test]
    fn asc_lc_and_he() {
        let mut a = Mp4Audio::default();
        parse_asc(&[0x12, 0x10], &mut a); // LC 44.1k stereo
        assert_eq!((a.aot, a.sbr, a.asc_rate), (Some(2), false, Some(44100)));
        let mut a = Mp4Audio::default();
        parse_asc(&[0x2b, 0x92, 0x08, 0x00], &mut a); // SBR, core 22.05k, ext 44.1k
        assert!(a.sbr);
        let mut a = Mp4Audio::default();
        // LC 22.05k + sync extension 0x2b7, SBR, present, 44.1k
        parse_asc(&[0x13, 0x90, 0x56, 0xe5, 0xa0], &mut a);
        assert!(a.sbr, "{a:?}");
    }

    #[test]
    fn esds_descriptors() {
        // the library's FairPlay file's esds body (after version/flags)
        let hex = "0380808022000000048080801440140018000004d2000003e80005808080021210068080800102";
        let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        assert_eq!(asc_from_esds(&b), Some(vec![0x12, 0x10]));
    }

    #[test]
    fn extended_size_overflow_terminates_cleanly() {
        // Extended box (size == 1) with 64-bit length u64::MAX must never wrap into an infinite loop or panic.
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u32.to_be_bytes());
        raw.extend_from_slice(b"ftyp");
        raw.extend_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(boxes(&raw).count(), 0);

        let dir = std::env::temp_dir().join(format!("summit-mp4-overflow-{}", std::process::id()));
        std::fs::write(&dir, &raw).unwrap();
        let res = parse(&dir);
        let _ = std::fs::remove_file(&dir);
        assert!(matches!(res, Ok(None)));
    }
}
