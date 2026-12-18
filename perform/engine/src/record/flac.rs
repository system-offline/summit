//! A small streaming FLAC encoder (lossless, 16/24-bit stereo): fixed predictors (orders 0–4),
//! partitioned Rice residuals, and the best of independent / left-side / right-side / mid-side
//! stereo per frame. Compresses a DJ mix to roughly 55–70 % of WAV; a little bigger than
//! `flac -5` (no LPC), in exchange for no dependencies and a few hundred lines.
//!
//! The STREAMINFO total is 0 ("unknown") until `finish`, so a file cut short by a crash still
//! decodes up to its last whole frame.

use std::io::{self, Seek, SeekFrom, Write};

pub const BLOCK: usize = 4096;

pub struct FlacWriter<W: Write + Seek> {
    w: W,
    bps: u32,
    sr: u32,
    frame_no: u64,
    total: u64,
    /// Samples waiting for a full block, per channel.
    pend: [Vec<i32>; 2],
    bits: BitWriter,
}

impl<W: Write + Seek> FlacWriter<W> {
    pub fn new(mut w: W, sample_rate: u32, bps: u32) -> io::Result<Self> {
        assert!(bps == 16 || bps == 24);
        w.write_all(b"fLaC")?;
        // STREAMINFO, last metadata block, 34 bytes
        w.write_all(&[0x80, 0, 0, 34])?;
        let mut si = BitWriter::default();
        si.put(BLOCK as u64, 16);
        si.put(BLOCK as u64, 16);
        si.put(0, 24);
        si.put(0, 24);
        si.put(sample_rate as u64, 20);
        si.put(1, 3); // 2 channels
        si.put((bps - 1) as u64, 5);
        si.put(0, 36); // total samples: unknown until finish
        for _ in 0..16 {
            si.put(0, 8); // MD5 unknown
        }
        w.write_all(&si.bytes)?;
        Ok(FlacWriter {
            w,
            bps,
            sr: sample_rate,
            frame_no: 0,
            total: 0,
            pend: [Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK)],
            bits: BitWriter::default(),
        })
    }

    /// Interleaved stereo integer samples (already quantised to `bps`).
    pub fn write(&mut self, inter: &[i32]) -> io::Result<()> {
        for fr in inter.chunks_exact(2) {
            self.pend[0].push(fr[0]);
            self.pend[1].push(fr[1]);
            if self.pend[0].len() == BLOCK {
                self.flush_block()?;
            }
        }
        Ok(())
    }

    fn flush_block(&mut self) -> io::Result<()> {
        let n = self.pend[0].len();
        if n == 0 {
            return Ok(());
        }
        let (l, r) = (&self.pend[0], &self.pend[1]);
        let mut bw = std::mem::take(&mut self.bits);
        bw.bytes.clear();
        bw.acc = 0;
        bw.nacc = 0;
        // stereo decorrelation: pick the cheapest assignment
        let side: Vec<i32> = l.iter().zip(r).map(|(a, b)| a - b).collect();
        let mid: Vec<i32> = l.iter().zip(r).map(|(a, b)| (a + b) >> 1).collect();
        let (cl, cr, cs, cm) = (cost(l), cost(r), cost(&side), cost(&mid));
        let options = [(cl + cr, 0b0001u64), (cl + cs, 0b1000), (cs + cr, 0b1001), (cm + cs, 0b1010)];
        let (_, assign) = options.iter().copied().min_by_key(|o| o.0).unwrap();
        // frame header
        bw.put(0b11111111111110, 14);
        bw.put(0, 1);
        bw.put(0, 1); // fixed blocksize stream
        let bs_code = if n == BLOCK { 12 } else if n <= 256 { 6 } else { 7 };
        bw.put(bs_code, 4);
        bw.put(0, 4); // sample rate from STREAMINFO
        bw.put(assign, 4);
        bw.put(0, 3); // sample size from STREAMINFO
        bw.put(0, 1);
        utf8(&mut bw, self.frame_no);
        if bs_code == 6 {
            bw.put((n - 1) as u64, 8);
        } else if bs_code == 7 {
            bw.put((n - 1) as u64, 16);
        }
        let crc = crc8(&bw.bytes);
        bw.put(crc as u64, 8);
        let bps = self.bps;
        match assign {
            0b0001 => {
                subframe(&mut bw, l, bps);
                subframe(&mut bw, r, bps);
            }
            0b1000 => {
                subframe(&mut bw, l, bps);
                subframe(&mut bw, &side, bps + 1);
            }
            0b1001 => {
                subframe(&mut bw, &side, bps + 1);
                subframe(&mut bw, r, bps);
            }
            _ => {
                subframe(&mut bw, &mid, bps);
                subframe(&mut bw, &side, bps + 1);
            }
        }
        bw.align();
        let crc = crc16(&bw.bytes);
        bw.put(crc as u64, 16);
        self.w.write_all(&bw.bytes)?;
        self.bits = bw;
        self.frame_no += 1;
        self.total += n as u64;
        self.pend[0].clear();
        self.pend[1].clear();
        Ok(())
    }

    /// Push buffered bytes to the OS (whole frames only; a partial block stays pending).
    pub fn checkpoint(&mut self) -> io::Result<()> {
        self.w.flush()
    }

    /// Write the last (short) block and the total sample count.
    pub fn finish(mut self) -> io::Result<W> {
        self.flush_block()?;
        let mut si = BitWriter::default();
        si.put(self.sr as u64, 20);
        si.put(1, 3);
        si.put((self.bps - 1) as u64, 5);
        si.put(self.total, 36);
        self.w.flush()?;
        let end = self.w.stream_position()?;
        self.w.seek(SeekFrom::Start(18))?;
        self.w.write_all(&si.bytes)?;
        self.w.seek(SeekFrom::Start(end))?;
        self.w.flush()?;
        Ok(self.w)
    }

    pub fn writer(&self) -> &W {
        &self.w
    }

    pub fn frames_written(&self) -> u64 {
        self.total + self.pend[0].len() as u64
    }
}

/// Rough cost: sum of |order-2 residual| (picks the stereo mode).
fn cost(x: &[i32]) -> u64 {
    let mut s = 0u64;
    for i in 2..x.len() {
        let r = x[i] as i64 - 2 * x[i - 1] as i64 + x[i - 2] as i64;
        s += r.unsigned_abs();
    }
    s
}

fn subframe(bw: &mut BitWriter, x: &[i32], bps: u32) {
    let n = x.len();
    if x.iter().all(|&v| v == x[0]) {
        bw.put(0, 1);
        bw.put(0b000000, 6);
        bw.put(0, 1);
        bw.put_signed(x[0] as i64, bps);
        return;
    }
    // best fixed order by total |residual|
    let mut best: Option<(usize, u64)> = None;
    for order in 0..=4usize.min(n.saturating_sub(1)) {
        let s: u64 = (order..n).map(|i| fixed_residual(x, i, order).unsigned_abs()).sum();
        if best.map_or(true, |(_, b)| s < b) {
            best = Some((order, s));
        }
    }
    let (order, _) = best.unwrap();
    let res: Vec<i64> = (order..n).map(|i| fixed_residual(x, i, order)).collect();
    let (porder, params, rbits, wide) = rice_plan(&res, n, order);
    let fixed_bits = 8 + order as u64 * bps as u64 + 2 + 4 + rbits;
    let verbatim_bits = 8 + n as u64 * bps as u64;
    if fixed_bits >= verbatim_bits {
        bw.put(0, 1);
        bw.put(0b000001, 6);
        bw.put(0, 1);
        for &v in x {
            bw.put_signed(v as i64, bps);
        }
        return;
    }
    bw.put(0, 1);
    bw.put(0b001000 | order as u64, 6);
    bw.put(0, 1);
    for &v in &x[..order] {
        bw.put_signed(v as i64, bps);
    }
    bw.put(if wide { 1 } else { 0 }, 2);
    bw.put(porder as u64, 4);
    let pbits = if wide { 5 } else { 4 };
    let parts = 1usize << porder;
    let plen = n >> porder;
    let mut at = 0;
    for (p, &k) in params.iter().enumerate().take(parts) {
        let len = if p == 0 { plen - order } else { plen };
        bw.put(k as u64, pbits);
        for &r in &res[at..at + len] {
            let u = ((r << 1) ^ (r >> 63)) as u64;
            let q = u >> k;
            bw.put_unary(q);
            if k > 0 {
                bw.put(u & ((1u64 << k) - 1), k);
            }
        }
        at += len;
    }
}

#[inline]
fn fixed_residual(x: &[i32], i: usize, order: usize) -> i64 {
    let v = |j: usize| x[i - j] as i64;
    match order {
        0 => v(0),
        1 => v(0) - v(1),
        2 => v(0) - 2 * v(1) + v(2),
        3 => v(0) - 3 * v(1) + 3 * v(2) - v(3),
        _ => v(0) - 4 * v(1) + 6 * v(2) - 4 * v(3) + v(4),
    }
}

/// Choose the partition order and per-partition Rice parameters: (order, params, bits, rice2?).
fn rice_plan(res: &[i64], n: usize, order: usize) -> (usize, Vec<u32>, u64, bool) {
    let mut best: Option<(usize, Vec<u32>, u64)> = None;
    for porder in 0..=8usize {
        let parts = 1usize << porder;
        if n % parts != 0 || (n >> porder) <= order {
            break;
        }
        let plen = n >> porder;
        let mut params = Vec::with_capacity(parts);
        let mut total = 0u64;
        let mut at = 0;
        for p in 0..parts {
            let len = if p == 0 { plen - order } else { plen };
            let slice = &res[at..at + len];
            at += len;
            let (k, bits) = best_k(slice);
            params.push(k);
            total += bits + 5;
        }
        if best.as_ref().map_or(true, |b| total < b.2) {
            best = Some((porder, params, total));
        }
    }
    let (porder, params, total) = best.unwrap();
    let wide = params.iter().any(|&k| k > 14);
    (porder, params, total, wide)
}

fn best_k(r: &[i64]) -> (u32, u64) {
    if r.is_empty() {
        return (0, 0);
    }
    let sum: u64 = r.iter().map(|&v| ((v << 1) ^ (v >> 63)) as u64).sum();
    let mean = sum / r.len() as u64;
    let guess = if mean == 0 { 0 } else { 63 - mean.leading_zeros() };
    let mut best = (0u32, u64::MAX);
    for k in guess.saturating_sub(1)..=(guess + 1).min(30) {
        let bits: u64 = r.iter().map(|&v| (((v << 1) ^ (v >> 63)) as u64 >> k) + 1 + k as u64).sum();
        if bits < best.1 {
            best = (k, bits);
        }
    }
    best
}

fn utf8(bw: &mut BitWriter, v: u64) {
    if v < 0x80 {
        bw.put(v, 8);
        return;
    }
    let mut n = 2;
    while n < 7 && v >= 1u64 << (5 * n + 1) {
        n += 1;
    }
    let lead = (0xFF00u64 >> n) & 0xFF;
    bw.put(lead | (v >> (6 * (n - 1))), 8);
    for i in (0..n - 1).rev() {
        bw.put(0x80 | ((v >> (6 * i)) & 0x3F), 8);
    }
}

fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn crc16(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for &x in b {
        c ^= (x as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
        }
    }
    c
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    acc: u64,
    nacc: u32,
}

impl BitWriter {
    #[inline]
    fn put(&mut self, v: u64, n: u32) {
        if n == 0 {
            return;
        }
        if n > 32 {
            self.put(v >> 32, n - 32);
            self.put(v & 0xFFFF_FFFF, 32);
            return;
        }
        let v = if n == 64 { v } else { v & ((1u64 << n) - 1) };
        self.acc = (self.acc << n) | v;
        self.nacc += n;
        while self.nacc >= 8 {
            self.nacc -= 8;
            self.bytes.push((self.acc >> self.nacc) as u8);
        }
        self.acc &= (1u64 << self.nacc) - 1;
    }
    fn put_signed(&mut self, v: i64, n: u32) {
        self.put(v as u64, n);
    }
    fn put_unary(&mut self, mut q: u64) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q as u32 + 1);
    }
    fn align(&mut self) {
        if self.nacc > 0 {
            let pad = 8 - self.nacc;
            self.put(0, pad);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Decode with symphonia (independent implementation) and compare sample for sample.
    fn decode(bytes: Vec<u8>) -> (Vec<i32>, u32, u64) {
        use symphonia::core::codecs::audio::AudioDecoderOptions;
        use symphonia::core::formats::probe::Hint;
        use symphonia::core::formats::{FormatOptions, TrackType};
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("flac");
        let mut fmt = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .unwrap();
        let track = fmt.default_track(TrackType::Audio).unwrap().clone();
        let params = track.codec_params.as_ref().unwrap().audio().unwrap().clone();
        let total = track.num_frames.unwrap_or(0);
        let sr = params.sample_rate.unwrap();
        let mut dec = symphonia::default::get_codecs().make_audio_decoder(&params, &AudioDecoderOptions::default()).unwrap();
        let mut out = Vec::new();
        while let Ok(Some(p)) = fmt.next_packet() {
            let buf = dec.decode(&p).unwrap();
            let mut v = vec![0i32; buf.samples_interleaved()];
            buf.copy_to_slice_interleaved(&mut v[..]);
            out.extend(v);
        }
        (out, sr, total)
    }

    fn signal(n: usize, bps: u32) -> Vec<i32> {
        let amp = ((1i64 << (bps - 1)) - 1) as f64;
        let mut s = 12345u64;
        let mut v = Vec::with_capacity(2 * n);
        for i in 0..n {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let noise = ((s >> 40) as f64 / (1u64 << 24) as f64 - 0.5) * 0.02;
            let t = i as f64 / 48000.0;
            let l = (t * 440.0 * std::f64::consts::TAU).sin() * 0.6 + noise;
            let r = if i > n / 2 { l } else { (t * 97.0 * std::f64::consts::TAU).sin() * 0.9 };
            v.push((l * amp).round() as i32);
            v.push((r.clamp(-1.0, 1.0) * amp).round() as i32);
        }
        // full-scale extremes and a constant stretch
        v[100] = amp as i32;
        v[101] = -(amp as i32) - 1;
        for x in v[20000..30000].iter_mut() {
            *x = 7;
        }
        v
    }

    #[test]
    fn round_trips_bit_exact() {
        for bps in [16, 24] {
            let n = 3 * BLOCK + 1234;
            let src = signal(n, bps);
            let mut w = FlacWriter::new(Cursor::new(Vec::new()), 48000, bps).unwrap();
            for c in src.chunks(2 * 777) {
                w.write(c).unwrap();
            }
            let bytes = w.finish().unwrap().into_inner();
            assert!(bytes.len() < src.len() * bps as usize / 8, "compressed: {} vs {}", bytes.len(), src.len() * 3);
            let (dec, sr, total) = decode(bytes);
            assert_eq!(sr, 48000);
            assert_eq!(total, n as u64);
            assert_eq!(dec.len(), src.len());
            // symphonia may scale to the full i32 range: shift back if so
            let shift = if dec.iter().any(|&x| x.unsigned_abs() > (1u32 << (bps - 1))) { 32 - bps } else { 0 };
            let back: Vec<i32> = dec.iter().map(|&x| x >> shift).collect();
            assert!(back == src, "bps {bps}: first diff at {:?}", back.iter().zip(&src).position(|(a, b)| a != b));
        }
    }

    #[test]
    fn utf8_frame_numbers() {
        for v in [0u64, 0x7F, 0x80, 0x7FF, 0x800, 0xFFFF, 0x10000, 1 << 30] {
            let mut bw = BitWriter::default();
            utf8(&mut bw, v);
            let b = &bw.bytes;
            let n = if b[0] < 0x80 { 1 } else { b[0].leading_ones() as usize };
            assert_eq!(b.len(), n);
            let mut x = if n == 1 { b[0] as u64 } else { (b[0] & (0x7F >> n)) as u64 };
            for c in &b[1..] {
                x = (x << 6) | (c & 0x3F) as u64;
            }
            assert_eq!(x, v);
        }
    }
}
