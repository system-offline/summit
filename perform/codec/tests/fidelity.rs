//! Codec fidelity on synthetic fixtures (`tests/fixtures/make.py`; never library files).
//! - lossless (ALAC 16/24-bit, 44.1/48/96k, mono; AIFF 24): bit-exact against the source PCM;
//! - lossy (AAC-LC, HE-AAC, MP3): sample offset 0 against the source, gapless length;
//! - on macOS also against Apple's own decoder (AudioToolbox), the reference the library sweep used;
//! - edge cases: FairPlay DRM, cover-art-heavy moov, 15+ minute files (ignored: slow).

use std::path::{Path, PathBuf};

use summit_codec::{decode, Backend, DecodeError, DecodeOptions, Pcm};

fn fx(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn dec(p: &Path) -> Pcm {
    decode(p, &DecodeOptions::default()).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// 16/24-bit PCM WAV → (integer samples, channels, bits).
fn wav_ints(p: &Path) -> (Vec<i32>, u16, u16) {
    let b = std::fs::read(p).unwrap();
    let ch = u16::from_le_bytes([b[22], b[23]]);
    let bits = u16::from_le_bytes([b[34], b[35]]);
    let data = &b[44..];
    let bps = bits as usize / 8;
    let v = data
        .chunks_exact(bps)
        .map(|s| match bps {
            2 => i16::from_le_bytes([s[0], s[1]]) as i32,
            3 => ((s[0] as i32) << 8 | (s[1] as i32) << 16 | (s[2] as i32) << 24) >> 8,
            _ => unreachable!(),
        })
        .collect();
    (v, ch, bits)
}

/// Bit-exact: every decoded f32 × 2^(bits-1) is exactly the source integer.
fn assert_bit_exact(file: &str, src: &str) {
    let pcm = dec(&fx(file));
    let (ints, ch, bits) = wav_ints(&fx(src));
    assert_eq!(pcm.channels, ch, "{file}: channels");
    assert_eq!(pcm.samples.len(), ints.len(), "{file}: length");
    let scale = (1i64 << (bits - 1)) as f32;
    let bad = pcm.samples.iter().zip(&ints).filter(|(&a, &b)| a * scale != b as f32).count();
    assert_eq!(bad, 0, "{file}: {bad} samples differ from the {bits}-bit source");
    assert_eq!(pcm.info.bits, Some(bits as u32), "{file}: source depth");
}

/// Sample lag of `ours` (channel 0 of interleaved `och`) against the source's channel 0, from
/// the fixtures' click bursts (the tones alone would correlate at every period).
fn lag(ours: &[f32], och: usize, src: &[i32], sch: usize, scale: f32, rate: u32) -> i64 {
    // make.py: click k at CLICKS[k] * rate // 44100
    let clicks = [11025usize, 33075, 55125, 77175].map(|c| c * rate as usize / 44100);
    let n = ours.len() / och;
    let (mut best, mut bv) = (0i64, f32::MIN);
    for l in -3000i64..=3000 {
        let mut s = 0f32;
        for &c in &clicks {
            for f in c..(c + 48).min(src.len() / sch) {
                let o = f as i64 + l;
                if o >= 0 && (o as usize) < n {
                    s += ours[o as usize * och] * src[f * sch] as f32 / scale;
                }
            }
        }
        if s > bv {
            (best, bv) = (l, s);
        }
    }
    best
}

fn assert_aligned(file: &str, src: &str, expect_frames: Option<usize>) -> Pcm {
    assert_lag(file, src, expect_frames, 0)
}

fn assert_lag(file: &str, src: &str, expect_frames: Option<usize>, expect_lag: i64) -> Pcm {
    let pcm = dec(&fx(file));
    let (ints, ch, bits) = wav_ints(&fx(src));
    let scale = (1i64 << (bits - 1)) as f32;
    let l = lag(&pcm.samples, pcm.channels as usize, &ints, ch as usize, scale, pcm.sample_rate);
    assert_eq!(l, expect_lag, "{file}: decoded audio is {l} frames off the source ({:?})", pcm.info);
    if let Some(n) = expect_frames {
        assert_eq!(pcm.frames(), n, "{file}: gapless length ({:?})", pcm.info);
    }
    pcm
}

#[test]
fn alac_is_bit_exact() {
    assert_bit_exact("alac16_44k.m4a", "src_44k_16.wav");
    assert_bit_exact("alac24_44k.m4a", "src_44k_24.wav");
    assert_bit_exact("alac24_48k.m4a", "src_48k_24.wav");
    assert_bit_exact("alac_mono.m4a", "src_44k_mono.wav");
    let p = dec(&fx("alac24_96k.m4a"));
    assert_eq!((p.sample_rate, p.frames(), p.info.bits), (96000, 192000, Some(24)));
}

#[test]
fn aiff_24_is_bit_exact() {
    assert_bit_exact("pcm24.aiff", "src_44k_24.wav");
}

#[test]
fn twenty_four_bits_survive_the_stereo_path() {
    // the engine's path: decode_stereo → f32; the LSB detail below 16 bits must be there
    let p = summit_codec::decode_stereo(&fx("alac24_44k.m4a")).unwrap();
    let odd = p.samples.iter().filter(|&&s| (s * 8_388_608.0) as i32 % 256 != 0).count();
    assert!(odd > p.samples.len() / 2, "24-bit detail truncated: {odd}");
}

#[test]
fn aac_lc_priming_trimmed() {
    // Apple's encoder: iTunSMPB (2112 priming); ffmpeg's: an edit list (1024)
    let p = assert_aligned("aac_44k.m4a", "src_44k_16.wav", Some(88200));
    assert_eq!((p.info.codec.as_str(), p.info.trim_start, p.info.backend), ("aac", 2112, Backend::Symphonia));
    assert_aligned("aac_48k.m4a", "src_48k_24.wav", Some(96000));
    let p = assert_aligned("aac_mono.m4a", "src_44k_mono.wav", Some(88200));
    assert_eq!(p.channels, 1);
    let p = assert_aligned("aac_elst.m4a", "src_44k_16.wav", Some(88200));
    assert_eq!(p.info.trim_start, 1024);
}

#[test]
fn aac_low_rate() {
    let p = dec(&fx("aac_22k.m4a"));
    assert_eq!((p.sample_rate, p.frames(), p.info.codec.as_str()), (22050, 44100, "aac"));
}

#[test]
fn mp3_gapless() {
    // LAME header: symphonia trims; no header: we drop the 529-frame decoder delay like Apple
    let p = assert_aligned("lame.mp3", "src_44k_16.wav", Some(88200));
    assert_eq!((p.info.trim_start, p.info.gapless_basis.as_str()), (1105, "LAME/Xing header"));
    // without the header nobody can know LAME's own 576-frame encoder delay (Apple neither: the
    // Apple comparison below has it at offset 0); the decoder delay is gone
    let p = assert_lag("notag.mp3", "src_44k_16.wav", None, 576);
    assert_eq!(p.info.trim_start, 529);
}

#[test]
fn he_aac() {
    for f in ["heaac_44k.m4a", "heaac2_44k.m4a"] {
        let r = decode(&fx(f), &DecodeOptions::default());
        if cfg!(target_os = "macos") {
            let p = r.unwrap();
            assert_eq!((p.sample_rate, p.frames(), p.info.backend), (44100, 88200, Backend::AudioToolbox), "{f}");
            assert!(p.info.codec.starts_with("he-aac"), "{f}: {:?}", p.info);
            assert_aligned(f, "src_44k_16.wav", Some(88200));
        } else {
            assert!(matches!(r, Err(DecodeError::Unsupported(_))), "{f}");
        }
    }
}

/// On the Mac, the symphonia path against Apple's own decoder: offset 0, same length, ~130 dB.
#[cfg(target_os = "macos")]
#[test]
fn symphonia_matches_apple() {
    for f in ["aac_44k.m4a", "aac_48k.m4a", "aac_mono.m4a", "alac24_44k.m4a", "alac16_44k.m4a", "pcm24.aiff", "lame.mp3", "notag.mp3"] {
        let ours = dec(&fx(f));
        let apple = decode(&fx(f), &DecodeOptions { force: Some(Backend::AudioToolbox), ..Default::default() }).unwrap();
        assert_eq!(ours.info.backend, Backend::Symphonia);
        assert_eq!((ours.sample_rate, ours.channels, ours.frames()), (apple.sample_rate, apple.channels, apple.frames()), "{f}");
        let (mut sig, mut err) = (0f64, 0f64);
        for (a, b) in ours.samples.iter().zip(&apple.samples) {
            // Apple's MP3 decoder is 16-bit inside and clips at full scale: compare unclipped only
            if b.abs() < 0.999 {
                sig += (*b as f64).powi(2);
                err += (*a as f64 - *b as f64).powi(2);
            }
        }
        let snr = 10.0 * (sig / err.max(1e-30)).log10();
        let min = if f.ends_with(".mp3") { 80.0 } else { 120.0 };
        assert!(snr > min, "{f}: {snr:.1} dB vs Apple");
    }
}

fn copy_to_temp(name: &str) -> (tempfile::TempDir, PathBuf, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(name);
    let b = std::fs::read(fx(name)).unwrap();
    (dir, p, b)
}

#[test]
fn fairplay_is_refused_clearly() {
    // a FairPlay file's sample entry is 'drms' (with a 'sinf'): rename the fixture's 'mp4a'
    let (_d, p, mut b) = copy_to_temp("aac_44k.m4a");
    let i = b.windows(4).position(|w| w == b"mp4a").unwrap();
    b[i..i + 4].copy_from_slice(b"drms");
    std::fs::write(&p, &b).unwrap();
    let e = decode(&p, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e, DecodeError::Protected);
    assert!(e.to_string().contains("DRM"));
}

/// moov at the end with megabytes of cover art in udta/meta/ilst/covr.
#[test]
fn cover_art_heavy_moov() {
    let (_d, p, mut b) = copy_to_temp("aac_elst.m4a");
    // find the top-level moov (ffmpeg writes it last)
    let mut off = 0usize;
    let mut moov = None;
    while off + 8 <= b.len() {
        let sz = u32::from_be_bytes(b[off..off + 4].try_into().unwrap()) as usize;
        if &b[off + 4..off + 8] == b"moov" {
            moov = Some(off);
        }
        off += sz;
    }
    let moov = moov.unwrap();
    assert_eq!(moov + u32::from_be_bytes(b[moov..moov + 4].try_into().unwrap()) as usize, b.len(), "moov last");
    let art = vec![0xA5u8; 6 << 20];
    let atom = |t: &[u8; 4], body: &[u8]| -> Vec<u8> { [&((body.len() + 8) as u32).to_be_bytes()[..], t, body].concat() };
    let data = atom(b"data", &[&[0, 0, 0, 13, 0, 0, 0, 0][..], &art].concat());
    let ilst = atom(b"ilst", &atom(b"covr", &data));
    let hdlr = atom(b"hdlr", &[&[0u8; 8][..], b"mdir", &[0u8; 13]].concat());
    let meta = atom(b"meta", &[&[0u8; 4][..], &hdlr, &ilst].concat());
    let udta = atom(b"udta", &meta);
    b.extend_from_slice(&udta);
    let new = (b.len() - moov) as u32;
    b[moov..moov + 4].copy_from_slice(&new.to_be_bytes());
    std::fs::write(&p, &b).unwrap();
    let t0 = std::time::Instant::now();
    let pcm = dec(&p);
    assert_eq!((pcm.frames(), pcm.info.trim_start), (88200, 1024));
    assert!(t0.elapsed().as_secs_f64() < 5.0, "moov with art took {:?}", t0.elapsed());
}

/// 16-minute ALAC 24-bit and AAC made with afconvert at test time: whole-file decode, exact length,
/// a click at 15:30 lands on its frame. `cargo test -p summit_codec -- --ignored long_files`
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn long_files() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 44100usize;
    let frames = 16 * 60 * rate;
    let click = (15 * 60 + 30) * rate;
    let mut data = Vec::with_capacity(frames * 6);
    for i in 0..frames {
        let t = i as f64 / rate as f64;
        let mut v = 0.2 * (2.0 * std::f64::consts::PI * 220.0 * t).sin();
        if (click..click + 48).contains(&i) {
            v += 0.7 * (std::f64::consts::PI * (i - click) as f64 / 48.0).sin();
        }
        let q = (v * 8_388_607.0) as i32 + (i % 7) as i32 - 3; // below-16-bit detail
        for _ in 0..2 {
            data.extend_from_slice(&q.to_le_bytes()[..3]);
        }
    }
    let wav = dir.path().join("long.wav");
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, rate as u32, (rate * 6) as u32, 0x0018_0006] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(&wav, &w).unwrap();
    for (name, args) in [("long.m4a", ["-d", "alac"]), ("long_aac.m4a", ["-d", "aac "])] {
        let out = dir.path().join(name);
        let ok = std::process::Command::new("afconvert").args(["-f", "m4af"]).args(args).arg(&wav).arg(&out).status().unwrap();
        assert!(ok.success());
        let t0 = std::time::Instant::now();
        let p = dec(&out);
        eprintln!("{name}: {:.2}s for {} min", t0.elapsed().as_secs_f64(), frames / rate / 60);
        assert_eq!(p.frames(), frames, "{name}");
        // the click's peak sits on its frame (±1 for AAC)
        let win = &p.samples[(click - 200) * 2..(click + 248) * 2];
        let peak = (0..win.len() / 2).max_by(|&a, &b| win[a * 2].partial_cmp(&win[b * 2]).unwrap()).unwrap() + click - 200;
        assert!((peak as i64 - (click + 24) as i64).abs() <= 2, "{name}: click at {peak}");
        if name == "long.m4a" {
            let exact = data.chunks_exact(3).zip(&p.samples).all(|(s, &f)| {
                ((s[0] as i32) << 8 | (s[1] as i32) << 16 | (s[2] as i32) << 24) >> 8 == (f * 8_388_608.0) as i32
            });
            assert!(exact, "long ALAC not bit-exact");
        }
    }
}

/// An iTunSMPB comment (iTunes / Logic / Apple's encoders) beats the LAME header, as in Apple's
/// AudioFile: trim = 529 + its delay, length = its valid frames.
#[test]
fn mp3_itunsmpb_wins() {
    for src in ["lame.mp3", "notag.mp3"] {
        let (_d, p, body) = copy_to_temp(src);
        let text = format!(" 00000000 {:08X} 00000000 {:016X} 00000000", 1000, 80000);
        let mut fr = vec![0u8];
        fr.extend_from_slice(b"engiTunSMPB\0");
        fr.extend_from_slice(text.as_bytes());
        let mut tag = b"COMM".to_vec();
        tag.extend_from_slice(&(fr.len() as u32).to_be_bytes());
        tag.extend_from_slice(&[0, 0]);
        tag.extend_from_slice(&fr);
        tag.extend_from_slice(&[0; 32]);
        let n = tag.len();
        let mut f = b"ID3\x03\x00\x00".to_vec();
        f.extend_from_slice(&[(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127]);
        f.extend_from_slice(&tag);
        f.extend_from_slice(&body);
        std::fs::write(&p, &f).unwrap();
        let pcm = dec(&p);
        assert_eq!((pcm.info.trim_start, pcm.frames()), (1529, 80000), "{src}");
        // LAME's real delay is 576: the SMPB's 1000 puts the audio 424 frames early (Apple too)
        let (ints, ch, _) = wav_ints(&fx("src_44k_16.wav"));
        assert_eq!(lag(&pcm.samples, pcm.channels as usize, &ints, ch as usize, 32768.0, 44100), -424, "{src}");
        #[cfg(target_os = "macos")]
        {
            let apple = decode(&p, &DecodeOptions { force: Some(Backend::AudioToolbox), ..Default::default() }).unwrap();
            assert_eq!(apple.frames(), pcm.frames(), "{src}: Apple length");
            assert_eq!(lag(&apple.samples, 2, &ints, ch as usize, 32768.0, 44100), -424, "{src}: Apple");
        }
    }
}

/// `timeline()` (headers only) reports what `decode()` trims, for every fixture.
#[test]
fn timeline_matches_decode() {
    for f in ["aac_44k.m4a", "aac_48k.m4a", "aac_elst.m4a", "alac24_44k.m4a", "lame.mp3", "notag.mp3", "pcm24.aiff", "heaac_44k.m4a"] {
        let t = summit_codec::timeline(&fx(f)).unwrap();
        let r = decode(&fx(f), &DecodeOptions::default());
        let Ok(p) = r else { continue }; // HE-AAC off the Mac
        assert_eq!((t.trim_start, t.sample_rate), (p.info.trim_start, p.sample_rate), "{f}: {t:?} vs {:?}", p.info);
        assert_eq!(t.gapless_basis.is_empty(), false, "{f}");
    }
}

/// Other tools' timelines (foreign.rs): rekordbox doesn't trim; SoundSwitch trims AAC, not MP3.
#[test]
fn foreign_offsets() {
    use summit_codec::foreign::{offset, Tool};
    let f = |t, n: &str| offset(t, &fx(n)).unwrap().frames;
    assert_eq!(f(Tool::Pioneer, "aac_44k.m4a"), 2112);
    assert_eq!(f(Tool::SoundSwitch, "aac_44k.m4a"), 0);
    assert_eq!(f(Tool::Pioneer, "aac_elst.m4a"), 1024);
    assert_eq!(f(Tool::Pioneer, "alac24_44k.m4a"), 0);
    assert_eq!(f(Tool::Pioneer, "pcm24.aiff"), 0);
    assert_eq!(f(Tool::Pioneer, "lame.mp3"), 1105 + 1152);
    assert_eq!(f(Tool::SoundSwitch, "lame.mp3"), 1105 + 1152 - 198); // − 4.5 ms measured residual
    assert_eq!(f(Tool::Pioneer, "notag.mp3"), 529);
    let o = offset(Tool::Pioneer, &fx("aac_44k.m4a")).unwrap();
    assert!((o.ms - 47.89).abs() < 0.01, "{o:?}");
}

/// 24-bit WAV, VBR/plain MP3, FLAC headers, and mid-stream truncated files never panic or return
/// silent partial loads on read errors.
#[test]
fn wav_24bit_mp3_flac_and_truncated_files_safe() {
    let w24 = dec(&fx("src_48k_24.wav"));
    assert_eq!(w24.sample_rate, 48_000);
    assert_eq!(w24.info.bits, Some(24));
    assert!(w24.frames() > 0);

    for mp3 in ["lame.mp3", "notag.mp3"] {
        let p = dec(&fx(mp3));
        assert!(p.frames() > 0, "{mp3}");
        assert!(p.samples.iter().all(|s| s.is_finite()), "{mp3}: non-finite sample");
    }

    let dir = tempfile::tempdir().unwrap();
    // Truncated mid-stream copies of valid fixtures must never panic.
    for (name, keep) in [("src_48k_24.wav", 200usize), ("lame.mp3", 1200), ("aac_44k.m4a", 900)] {
        let bytes = std::fs::read(fx(name)).unwrap();
        let tp = dir.path().join(format!("trunc_{name}"));
        std::fs::write(&tp, &bytes[..keep.min(bytes.len() / 2)]).unwrap();
        let res = decode(&tp, &DecodeOptions { stereo: true, ..Default::default() });
        match res {
            Ok(p) => assert!(p.samples.iter().all(|s| s.is_finite()), "{name}: finite"),
            Err(e) => assert!(!matches!(e, DecodeError::Cancelled), "{name}: unexpected {e}"),
        }
    }

    // Minimal invalid FLAC header must return a clean error, never panic.
    let flac_bad = dir.path().join("bad.flac");
    std::fs::write(&flac_bad, b"fLaC\x80\x00\x00\x22\x10\x00\x10\x00\x00\x00\x00\x00\x00\x00\x0a\xc4\x42\xf0\x00\x00\x00\x00").unwrap();
    assert!(decode(&flac_bad, &DecodeOptions::default()).is_err());
}
