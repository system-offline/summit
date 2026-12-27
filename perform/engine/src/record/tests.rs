//! Recorder tests: bit-exact against the offline render, every format, crash repair, the engine path.

use super::*;
use crate::command::Command;
use crate::core::{Core, Msg};
use crate::track::Track;

fn scratch(name: &str) -> PathBuf {
    let base = std::env::var_os("SUMMIT_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("summit-rec-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A tone + noise "track" with transients, loud enough to exercise quantisation (but < 0.9 so the
/// headphone soft clip stays transparent).
fn track(sr: u32, secs: f64, f0: f64) -> Track {
    let n = (sr as f64 * secs) as usize;
    let mut s = Vec::with_capacity(2 * n);
    let mut x = 0x1234_5678u64;
    for i in 0..n {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        let noise = ((x >> 40) as f64 / (1u64 << 24) as f64 - 0.5) * 0.1;
        let t = i as f64 / sr as f64;
        let env = if (t * 2.0).fract() < 0.05 { 1.0 } else { 0.5 };
        let l = ((t * f0 * std::f64::consts::TAU).sin() * 0.6 * env + noise) as f32;
        let r = ((t * f0 * 1.5 * std::f64::consts::TAU).sin() * 0.5 * env - noise) as f32;
        s.push(l);
        s.push(r);
    }
    Track::from_samples(s, sr, Some(120.0))
}

/// A core with deck A playing into the master bus and deck B cued (PFL) but faded out of the master.
/// `record_offline` compares the recorded master tap against `Core::render_split`'s master output.
fn core_master_out(sr: u32) -> (Core, crate::core::CoreHandle) {
    let (mut core, mut h) = Core::new(sr);
    core.set_measure(false);
    h.send(Msg::Load { deck: 0, track: Arc::new(track(sr, 8.0, 220.0)), gen: 1 }).unwrap();
    h.send(Msg::Load { deck: 1, track: Arc::new(track(sr, 8.0, 330.0)), gen: 2 }).unwrap();
    for c in [
        Command::HeadphoneVolume { value: 1.0 },
        Command::CueMix { value: 1.0 },
        Command::MasterVolume { value: 0.9 },
        Command::Volume { deck: 1, value: 0.0 },
        Command::Pfl { deck: 1, on: true },
        Command::Play { deck: 0 },
        Command::Play { deck: 1 },
    ] {
        h.command(c).unwrap();
    }
    // settle the smoothers (they snap to their targets)
    let mut warm = vec![0f32; 2 * 48000];
    core.render(&mut warm);
    (core, h)
}

fn read_wav(path: &Path) -> (u16, u16, u32, Vec<u8>) {
    let b = fs::read(path).unwrap();
    assert_eq!(&b[0..4], b"RIFF");
    let riff = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    assert_eq!(riff + 8, b.len(), "RIFF size matches the file");
    let fmt = u16::from_le_bytes([b[20], b[21]]);
    let bits = u16::from_le_bytes([b[34], b[35]]);
    let sr = u32::from_le_bytes(b[24..28].try_into().unwrap());
    let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
    assert_eq!(data + 44, b.len());
    (fmt, bits, sr, b[44..].to_vec())
}

fn decode_flac(path: &Path) -> Vec<i32> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    let mss = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let mut fmt = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).unwrap();
    let t = fmt.default_track(TrackType::Audio).unwrap().clone();
    let params = t.codec_params.as_ref().unwrap().audio().unwrap().clone();
    let mut dec = symphonia::default::get_codecs().make_audio_decoder(&params, &AudioDecoderOptions::default()).unwrap();
    let mut out = Vec::new();
    while let Ok(Some(p)) = fmt.next_packet() {
        let buf = dec.decode(&p).unwrap();
        let mut v = vec![0i32; buf.samples_interleaved()];
        buf.copy_to_slice_interleaved(&mut v[..]);
        out.extend(v);
    }
    out
}

/// Record `secs` of the core's master while rendering it offline in odd-sized blocks; return the
/// offline output (the reference) and the recording's info.
fn record_offline(fmt: Format, cue: bool, dir: &Path) -> (Vec<f32>, RecordingInfo) {
    let sr = 48000;
    let (mut core, h) = core_master_out(sr);
    let opts = RecordOptions { dir: dir.to_path_buf(), name: Some(format!("take {fmt:?}")), format: fmt, cue, source: Source::Master };
    let rec = Recorder::start(h.rec.clone(), Weak::new(), Default::default(), opts).unwrap();
    let mut reference = Vec::new();
    let sizes = [256usize, 100, 1024, 1500, 7, 4096, 333];
    let mut total = 0;
    let mut i = 0;
    while total < 3 * sr as usize {
        let n = sizes[i % sizes.len()];
        i += 1;
        let mut phones = vec![0f32; 2 * n];
        let mut master = vec![0f32; 2 * n];
        core.render_split(&mut phones, &mut master);
        reference.extend_from_slice(&master);
        total += n;
        if i % 50 == 0 {
            std::thread::sleep(Duration::from_millis(3)); // let the writer run concurrently
        }
    }
    let info = rec.stop().unwrap();
    (reference, info)
}

#[test]
fn wav_f32_is_bit_exact_with_the_offline_render() {
    let dir = scratch("f32");
    let (reference, info) = record_offline(Format::WavF32, false, &dir);
    let (fmt, bits, sr, data) = read_wav(Path::new(&info.path));
    assert_eq!((fmt, bits, sr), (3, 32, 48000));
    let got: Vec<f32> = data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(got.len(), reference.len(), "every frame recorded, none extra");
    let first_diff = got.iter().zip(&reference).position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first_diff, None, "bit-exact");
    assert!(reference.iter().any(|x| x.abs() > 0.3), "the test signal is not silence");
    assert_eq!(info.overflow_frames, 0);
    assert!((info.seconds - reference.len() as f64 / 2.0 / 48000.0).abs() < 1e-9);
    assert!(info.complete);
}

#[test]
fn wav_pcm_matches_quantised_reference() {
    for (f, bits) in [(Format::Wav24, 24u32), (Format::Wav16, 16)] {
        let dir = scratch(&format!("pcm{bits}"));
        let (reference, info) = record_offline(f, false, &dir);
        let (fmt, b, _, data) = read_wav(Path::new(&info.path));
        assert_eq!((fmt, b as u32), (1, bits));
        let got: Vec<i32> = if bits == 24 {
            data.chunks_exact(3).map(|c| i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8).collect()
        } else {
            data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).collect()
        };
        // 16 bits: dithered, the same way every time.
        let mut dither = crate::output::Dither::default();
        let want: Vec<i32> = reference.iter().map(|&x| if bits == 16 { dither.step(x, 32_767.0) as i32 } else { quantize(x, bits) }).collect();
        assert_eq!(got.len(), want.len());
        assert!(got == want, "{bits}-bit: first diff at {:?}", got.iter().zip(&want).position(|(a, b)| a != b));
    }
}

#[test]
fn flac_is_lossless_against_the_reference() {
    let dir = scratch("flac");
    let (reference, info) = record_offline(Format::Flac24, false, &dir);
    let dec = decode_flac(Path::new(&info.path));
    let want: Vec<i32> = reference.iter().map(|&x| quantize(x, 24)).collect();
    assert_eq!(dec.len(), want.len());
    let shift = if dec.iter().any(|&x| x.unsigned_abs() > (1 << 23)) { 8 } else { 0 };
    let got: Vec<i32> = dec.iter().map(|&x| x >> shift).collect();
    assert!(got == want, "first diff at {:?}", got.iter().zip(&want).position(|(a, b)| a != b));
    let size = fs::metadata(&info.path).unwrap().len();
    let wav = (want.len() * 3 + 44) as u64;
    eprintln!("flac {size} bytes vs wav24 {wav} ({:.0} %)", 100.0 * size as f64 / wav as f64);
    assert!(size < wav);
}

#[test]
fn cue_bus_goes_to_its_own_file() {
    let dir = scratch("cue");
    let (reference, info) = record_offline(Format::WavF32, true, &dir);
    let cue_path = info.cue_path.clone().unwrap();
    assert!(cue_path.ends_with("(cue).wav"));
    let (_, _, _, data) = read_wav(Path::new(&cue_path));
    let cue: Vec<f32> = data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(cue.len(), reference.len());
    // deck B is in the headphones only: the cue file has it, the master doesn't
    assert!(cue.iter().any(|x| x.abs() > 0.2));
    assert!(cue.iter().zip(&reference).any(|(a, b)| a != b));
}

#[test]
fn sidecars_cue_and_text_are_written() {
    let dir = scratch("side");
    let (_, info) = record_offline(Format::Wav24, false, &dir);
    let audio = Path::new(&info.path);
    let back = read_info(audio).unwrap();
    assert_eq!(back, info);
    let stem = audio.file_stem().unwrap().to_string_lossy().into_owned();
    let cue = fs::read_to_string(dir.join(format!("{stem}.cue"))).unwrap();
    assert!(cue.contains(&format!("FILE \"{stem}.wav\" WAVE")));
    assert!(dir.join(format!("{stem}.txt")).exists());
    assert_eq!(list_dir(&dir).len(), 1);
    // names are unique
    let (_, again) = record_offline(Format::Wav24, false, &dir);
    assert_ne!(again.path, info.path);
    assert!(again.path.ends_with("take Wav24 2.wav"), "{}", again.path);
}

#[test]
fn crash_leaves_a_repairable_recording() {
    let dir = scratch("crash");
    let path = dir.join("crashed.wav");
    // A recording that checkpointed, kept writing, then the process died before the next header
    // update or the final sidecar.
    let mut w = WavWriter::create(&path, Format::Wav24, 48000).unwrap();
    let quad: Vec<f32> = (0..4 * 4800).map(|i| ((i as f32) * 0.001).sin() * 0.5).collect();
    w.write(&quad, 0).unwrap();
    w.checkpoint().unwrap();
    w.write(&quad, 0).unwrap();
    w.f.flush().unwrap();
    std::mem::forget(w);
    let info = RecordingInfo {
        path: path.to_string_lossy().into_owned(),
        format: Format::Wav24,
        sample_rate: 48000,
        seconds: 0.1,
        started_at: 1,
        tracks: vec![Entry { path: "/m/a.mp3".into(), title: Some("A".into()), start: 0.0, end: 0.2, audible: 0.2, ..Default::default() }],
        complete: false,
        ..Default::default()
    };
    write_sidecar(&path, &info).unwrap();
    // header still says 4800 frames; the file holds 9600
    let b = fs::read(&path).unwrap();
    assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 4800 * 6);
    let fixed = repair_dir(&dir, None);
    assert_eq!(fixed, vec![info.path.clone()]);
    let (_, _, _, data) = read_wav(&path);
    assert_eq!(data.len(), 9600 * 6);
    let after = read_info(&path).unwrap();
    assert!(after.complete && after.recovered);
    assert!((after.seconds - 0.2).abs() < 1e-9);
    assert!(dir.join("crashed.cue").exists());
    assert!(repair_dir(&dir, None).is_empty(), "repair runs once");
}

#[test]
fn input_push_takes_the_channel_pair() {
    let (mut prod, mut cons) = RingBuffer::new(64);
    let overflow = AtomicU64::new(0);
    // 6-channel device (the XDJ-AZ shape): frames [0,1,2,3,4,5] + 10*f
    let data: Vec<f32> = (0..3).flat_map(|f| (0..6).map(move |c| (c + 10 * f) as f32)).collect();
    push_input(&mut prod, &data, 6, 4, 5, &overflow, |x| x);
    let got: Vec<f32> = (0..12).map(|_| cons.pop().unwrap()).collect();
    assert_eq!(got, [4.0, 5.0, 0.0, 0.0, 14.0, 15.0, 0.0, 0.0, 24.0, 25.0, 0.0, 0.0]);
    // a full ring drops whole callbacks and counts them
    let big: Vec<f32> = vec![0.0; 6 * 20];
    push_input(&mut prod, &big, 6, 0, 1, &overflow, |x| x);
    assert_eq!(overflow.load(Ordering::Relaxed), 20);
}

#[test]
fn tap_costs_nothing_when_idle_and_counts_overflow() {
    let mut tap = Tap::new(8000);
    let sh = tap.shared();
    for _ in 0..10 {
        tap.begin();
        for f in 0..MAX_BLOCK {
            tap.put(f, [1.0, 1.0], [0.0, 0.0]);
        }
        tap.end(MAX_BLOCK);
    }
    let mut cons = sh.consumer.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap();
    assert_eq!(cons.slots(), 0, "nothing is queued while not armed");
    sh.armed.store(true, Ordering::SeqCst);
    // ring = 8 s at 8 kHz = 64000 frames: 70 blocks of 1024 overflow the last few
    for _ in 0..70 {
        tap.begin();
        tap.end(MAX_BLOCK);
    }
    assert_eq!(sh.start_frame.load(Ordering::SeqCst), 10 * MAX_BLOCK as u64);
    assert_eq!(cons.slots(), 62 * MAX_BLOCK * TAP_CH);
    assert_eq!(sh.overflow.load(Ordering::SeqCst), 8 * MAX_BLOCK as u64);
    let c = cons.read_chunk(cons.slots()).unwrap();
    c.commit_all();
}

/// Through the public engine (null output, real time): the hub records, labels reach the tracklist
/// sampler, and stop hands the ring back for the next take.
#[test]
fn engine_hub_records_twice() {
    let dir = scratch("engine");
    let e = Arc::new(crate::Engine::new(crate::OutputConfig::null(48000)).unwrap());
    e.load_track(0, track(48000, 4.0, 200.0), "tone").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    e.command(Command::Play { deck: 0 }).unwrap();
    let hub = RecordHub::new(&e);
    hub.label("tone", TrackLabel { title: Some("Tone".into()), ..Default::default() });
    for take in 0..2 {
        let p = hub.start(RecordOptions {
            dir: dir.clone(),
            name: Some("live".into()),
            format: Format::Flac16,
            cue: false,
            source: Source::Master,
        });
        let p = p.unwrap();
        assert!(hub.start(RecordOptions { dir: dir.clone(), name: None, format: Format::Wav16, cue: false, source: Source::Master }).is_err());
        std::thread::sleep(Duration::from_millis(600));
        let st = hub.status();
        assert!(st.recording && st.seconds > 0.3, "{st:?}");
        assert!(st.peak[0] > 0.05, "level meter moves: {:?}", st.peak);
        let info = hub.stop().unwrap();
        assert_eq!(info.path, p);
        assert!(info.seconds > 0.5, "take {take}: {}", info.seconds);
        let n = decode_flac(Path::new(&info.path)).len();
        assert_eq!(n as f64 / 2.0, (info.seconds * 48000.0).round());
    }
    assert_eq!(list_dir(&dir).len(), 2);
    assert!(hub.status().last.is_some());
}

/// [crashproof] A FLAC recording the process died in the middle of: STREAMINFO still says 0 samples and the last
/// frame is torn. Recovery sets the total to every whole frame that decodes, and the file plays to there.
#[test]
fn crashed_flac_gets_its_length_on_recovery() {
    let dir = scratch("crashflac");
    let path = dir.join("crashed.flac");
    let mut w = flac::FlacWriter::new(File::create(&path).unwrap(), 48000, 16).unwrap();
    let blocks = 5usize;
    let inter: Vec<i32> = (0..2 * flac::BLOCK * blocks).map(|i| (((i / 2) as f64 * 0.01).sin() * 8000.0) as i32).collect();
    w.write(&inter).unwrap();
    w.checkpoint().unwrap();
    std::mem::forget(w);
    // the torn start of a sixth frame
    let mut f = OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(&[0xFF, 0xF8, 0x69, 0x08, 0x00, 0x12, 0x34]).unwrap();
    drop(f);
    let b = fs::read(&path).unwrap();
    assert_eq!(u64::from_be_bytes(b[18..26].try_into().unwrap()) & ((1 << 36) - 1), 0, "unknown length before");
    let info = RecordingInfo {
        path: path.to_string_lossy().into_owned(),
        format: Format::Flac16,
        sample_rate: 48000,
        seconds: 0.0,
        started_at: 1,
        complete: false,
        ..Default::default()
    };
    write_sidecar(&path, &info).unwrap();
    assert_eq!(repair_dir(&dir, None), vec![info.path.clone()]);
    let b = fs::read(&path).unwrap();
    let total = u64::from_be_bytes(b[18..26].try_into().unwrap()) & ((1 << 36) - 1);
    // the decoder needs the next frame's sync to close a frame, so the whole frame right before a torn tail may be
    // dropped too (≤ 85 ms): never more, never a sample that isn't in the file
    assert!(total == (flac::BLOCK * blocks) as u64 || total == (flac::BLOCK * (blocks - 1)) as u64, "total {total}");
    let after = read_info(&path).unwrap();
    assert!(after.complete && after.recovered);
    assert!((after.seconds - total as f64 / 48000.0).abs() < 1e-6, "seconds {}", after.seconds);
    // a file that isn't Summit's is left alone
    let other = dir.join("other.flac");
    fs::write(&other, b"fLaC\x00\x00\x00\x22garbage").unwrap();
    assert!(fix_flac(&other).is_err());
}

/// A disk that is full after half a second of audio, for a recording called "full disk".
pub(super) fn full_disk(base: &Path, written: u64) -> io::Result<()> {
    if base.to_string_lossy().contains("full disk") && written > 24_000 * 6 {
        return Err(io::Error::from(io::ErrorKind::StorageFull));
    }
    Ok(())
}

/// Inputs without hardware: "fake unplugged" plays for 0.4 s, then its stream reports an error; "fake quiet" just stops.
pub(super) fn fake_input(want: &str) -> Option<InputOpen> {
    let reports = match want {
        "fake unplugged" => true,
        "fake quiet" => false,
        _ => return None,
    };
    let (mut prod, cons) = RingBuffer::new(TAP_CH * 48_000 * RING_SECONDS);
    let lost = Arc::new(AtomicBool::new(false));
    let l = lost.clone();
    std::thread::spawn(move || {
        for _ in 0..40 {
            (0..480 * TAP_CH).for_each(|_| prod.push(0.25).unwrap());
            std::thread::sleep(Duration::from_millis(10));
        }
        l.store(reports, Ordering::SeqCst);
    });
    Some((InputStream { _stream: None }, cons, 48_000, want.into(), Default::default(), lost))
}

fn ends_by_itself(hub: &RecordHub, secs: u64) -> RecordStatus {
    let t0 = Instant::now();
    while hub.status().recording {
        assert!(t0.elapsed() < Duration::from_secs(secs), "still says it records: {:?}", hub.status());
        std::thread::sleep(Duration::from_millis(10));
    }
    hub.status()
}

#[test]
fn a_full_disk_ends_the_recording_and_says_so() {
    let dir = scratch("full");
    let e = Arc::new(crate::Engine::new(crate::OutputConfig::null(48000)).unwrap());
    let hub = RecordHub::new(&e);
    let opts = |name: &str| RecordOptions { dir: dir.clone(), name: Some(name.into()), format: Format::Wav24, cue: false, source: Source::Master };
    hub.start(opts("before")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    hub.stop().unwrap();
    hub.start(opts("full disk")).unwrap();
    let st = ends_by_itself(&hub, 5);
    assert_eq!(st.error.as_deref(), Some("the disk is full"));
    let last = st.last.unwrap();
    assert!(last.path.contains("full disk"), "the one that just ended: {}", last.path);
    // The file says what it holds, and so does the list.
    let (_, _, _, data) = read_wav(Path::new(&last.path));
    assert_eq!(data.len() as f64 / 6.0 / 48_000.0, last.seconds);
    assert!(last.seconds > 0.4 && last.seconds < 1.0, "{}", last.seconds);
    // And the next one starts.
    hub.start(opts("after")).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(hub.status().recording && hub.status().error.is_none());
    hub.stop().unwrap();
}

#[test]
fn an_input_that_goes_away_ends_the_recording_and_says_so() {
    let dir = scratch("input");
    let e = Arc::new(crate::Engine::new(crate::OutputConfig::null(48000)).unwrap());
    let hub = RecordHub::new(&e);
    for device in ["fake unplugged", "fake quiet"] {
        hub.start(RecordOptions { dir: dir.clone(), name: None, format: Format::Wav16, cue: false, source: Source::Input { device: device.into(), left: 0 } }).unwrap();
        let st = ends_by_itself(&hub, 6);
        assert_eq!(st.error, Some(format!("{device} was disconnected")));
        assert!((st.last.unwrap().seconds - 0.4).abs() < 0.01);
    }
}

/// Every file a recording makes stays off the files that are there: other takes, notes, and names in other capitals.
#[test]
fn a_recording_never_writes_over_a_file() {
    let taken = ["take Wav24 (cue).wav", "Take WAV24 2.txt", "take Wav24 3.cue", "take Wav24 4 (part 2).wav", "take Wav24 5.WAV"];
    let dir = scratch("theirs");
    for f in taken {
        fs::write(dir.join(f), b"theirs").unwrap();
    }
    std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("take Wav24 6.wav")).unwrap();
    let (_, info) = record_offline(Format::Wav24, true, &dir);
    for f in taken {
        assert_eq!(fs::read(dir.join(f)).unwrap(), b"theirs", "{f}");
    }
    assert!(!dir.join("elsewhere").exists(), "not through a link either");
    assert!(info.path.ends_with("take Wav24 7.wav"), "{}", info.path);
    assert!(info.cue_path.as_ref().is_some_and(|c| Path::new(c).exists()));
}

/// The same for names that are taken while it records.
#[test]
fn names_taken_during_a_recording_are_left_alone() {
    let dir = scratch("meanwhile");
    let path = dir.join("set.wav");
    let mut w = WavWriter::create(&path, Format::Wav16, 48000).unwrap();
    w.part_bytes = 1000;
    for f in ["set (part 2).wav", "set.cue", "set.txt"] {
        fs::write(dir.join(f), b"theirs").unwrap();
    }
    w.write(&[0.1; 4 * 200], 0).unwrap();
    w.write(&[0.2; 4 * 200], 0).unwrap();
    assert_eq!(w.parts, [path.clone(), dir.join("set (part 3).wav")]);
    w.finish().unwrap();
    let info = RecordingInfo { path: path.to_string_lossy().into_owned(), ..Default::default() };
    write_exports(&path, &info).unwrap();
    write_exports(&path, &info).unwrap();
    for f in ["set (part 2).wav", "set.cue", "set.txt"] {
        assert_eq!(fs::read(dir.join(f)).unwrap(), b"theirs", "{f}");
    }
    assert!(dir.join("set 2.cue").exists() && dir.join("set 2.txt").exists() && !dir.join("set 3.txt").exists());
    assert!(WavWriter::create(&path, Format::Wav16, 48000).is_err(), "nor the recording itself");
}
