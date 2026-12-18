//! The SoundSwitch container: magic `AA AA 09 55`, u32 version (3), two u32 lengths, then a Qt-style
//! little-endian serialisation (u32 counts; strings = u32 UTF-16 unit count incl. NUL + UTF-16LE;
//! GUIDs = 16 raw bytes, `uuid bytes_le`).

pub const MAGIC: [u8; 4] = [0xAA, 0xAA, 0x09, 0x55];

pub fn check(b: &[u8]) -> Result<u32, String> {
    if b.len() < 16 || b[..4] != MAGIC {
        return Err("not a SoundSwitch file (bad magic)".into());
    }
    let v = u32_at(b, 4).unwrap_or(0);
    if v != 3 {
        return Err(format!("unsupported SoundSwitch container version {v} (decoded for v3 / SoundSwitch 2.10.3)"));
    }
    Ok(v)
}

pub fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    b.get(o..o + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap()))
}

/// A string found in the stream: offset of its count, text, offset just past it.
#[derive(Clone, Debug)]
pub struct Str {
    pub off: usize,
    pub text: String,
    pub end: usize,
}

/// Try to read a Qt string at `o`: count (incl. NUL) in 1..max, UTF-16LE, NUL-terminated, printable.
pub fn str_at(b: &[u8], o: usize, max: u32) -> Option<Str> {
    let n = u32_at(b, o)?;
    if n < 1 || n >= max {
        return None;
    }
    let end = o + 4 + 2 * n as usize;
    let raw = b.get(o + 4..end)?;
    let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    if *units.last()? != 0 {
        return None;
    }
    let text = String::from_utf16(&units[..units.len() - 1]).ok()?;
    if text.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(Str { off: o, text, end })
}

/// Every plausible string in the buffer, in order (greedy scan, like research/u16.py).
pub fn scan_strings(b: &[u8]) -> Vec<Str> {
    let mut out = vec![];
    let mut i = 0;
    while i + 8 < b.len() {
        if let Some(s) = str_at(b, i, 200) {
            // a 1-unit string is just NUL: not useful, and causes false positives
            if !s.text.is_empty() {
                i = s.end;
                out.push(s);
                continue;
            }
        }
        i += 1;
    }
    out
}

/// GUID bytes (`bytes_le`) → canonical string.
pub fn guid_string(g: &[u8]) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        d1, d2, d3, g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}
