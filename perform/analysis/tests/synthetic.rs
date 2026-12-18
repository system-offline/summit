//! End-to-end checks on synthetic audio (no music files needed).

use summit_analysis::*;

/// A 4-on-the-floor loop: kick on every beat, clap on 2 and 4, an A-minor pad, a bass that changes
/// every bar; louder from bar 9 (an "intro" of 8 bars).
fn track(sr: u32, bpm: f64, first: f64, secs: f64) -> Pcm {
    let n = (sr as f64 * secs) as usize;
    let mut x = vec![0f32; n * 2];
    let p = 60.0 / bpm;
    let fs = sr as f64;
    let mut k = 0usize;
    let mut t = first;
    while t < secs {
        let i0 = (t * fs) as usize;
        let gain = if k < 32 { 0.4 } else { 1.0 };
        for i in 0..(0.12 * fs) as usize {
            let tt = i as f64 / fs;
            let f = 50.0 + 80.0 * (-tt / 0.02).exp();
            let v = (2.0 * std::f64::consts::PI * f * tt).sin() * (-tt / 0.08).exp() * 0.8 * gain;
            if i0 + i < n {
                x[2 * (i0 + i)] += v as f32;
                x[2 * (i0 + i) + 1] += v as f32;
            }
        }
        if k % 2 == 1 {
            for i in 0..(0.08 * fs) as usize {
                let tt = i as f64 / fs;
                let noise = (((i0 + i) as u64).wrapping_mul(2654435761) % 2001) as f64 / 1000.0 - 1.0;
                let v = noise * (-tt / 0.03).exp() * 0.25 * gain;
                if i0 + i < n {
                    x[2 * (i0 + i)] += v as f32;
                    x[2 * (i0 + i) + 1] += v as f32;
                }
            }
        }
        t += p;
        k += 1;
    }
    // A minor pad: A3 C4 E4 A4, bass A2/E2 by bar
    for i in 0..n {
        let tt = i as f64 / fs;
        let bar = (((tt - first) / (4.0 * p)).floor().max(0.0)) as usize;
        let gain = if tt < first + 32.0 * p { 0.4 } else { 1.0 };
        let mut v = 0.0;
        for m in [57.0, 60.0, 64.0, 69.0] {
            v += (2.0 * std::f64::consts::PI * 440.0 * 2f64.powf((m - 69.0) / 12.0) * tt).sin() * 0.04;
        }
        let bm: f64 = if bar % 2 == 0 { 45.0 } else { 40.0 };
        v += (2.0 * std::f64::consts::PI * 440.0 * 2f64.powf((bm - 69.0) / 12.0) * tt).sin() * 0.08;
        x[2 * i] += (v * gain) as f32;
        x[2 * i + 1] += (v * gain) as f32;
    }
    Pcm { sample_rate: sr, channels: 2, samples: x }
}

#[test]
fn synthetic_track_end_to_end() {
    let pcm = track(44100, 124.0, 0.5, 60.0);
    let a = analyze_pcm(&pcm, &AnalysisOptions::default()).unwrap();
    let g = a.grid.unwrap();
    assert!((g.bpm - 124.0).abs() < 0.05, "bpm {}", g.bpm);
    assert!(!g.dynamic);
    let p = 60.0 / 124.0;
    let err = ((g.markers[0].time - 0.5) / p - ((g.markers[0].time - 0.5) / p).round()) * p;
    assert!(err.abs() < 0.012, "phase error {err}");
    // the downbeat is a kick that starts a bar (bars start at 0.5 + 4k beats)
    let k = ((g.first_downbeat - 0.5) / p).round() as i64;
    assert_eq!(k.rem_euclid(4), 0, "first downbeat {}", g.first_downbeat);
    let key = a.key.unwrap();
    assert!(key.camelot == "8A" || key.camelot == "8B", "key {:?}", key);
    let w = a.waveform.unwrap();
    assert_eq!(w.bins_per_second, 150);
    assert_eq!(w.bins(), (60.0f64 * 150.0).ceil() as usize);
    assert_eq!(w.overview.len(), waveform::OVERVIEW_BINS * 3);
    assert_eq!(&w.to_engine_bytes()[..4], &150u32.to_le_bytes());
    let s = a.structure.unwrap();
    let intro = s.intro_end.expect("intro");
    assert!((intro - (0.5 + 32.0 * p)).abs() < 4.0 * p + 1e-6, "intro end {intro}");
}

#[test]
fn loudness_of_a_reference_sine() {
    // 1 kHz stereo sine at −20 dBFS: −20 LUFS (BS.1770 calibration), true peak −20 dBTP.
    let sr = 48000u32;
    let a = 10f32.powf(-20.0 / 20.0);
    let n = sr as usize * 10;
    let mut s = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = a * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sr as f32).sin();
        s.push(v);
        s.push(v);
    }
    let l = analyze_loudness(Pcm { sample_rate: sr, channels: 2, samples: s }.view());
    assert!((l.integrated_lufs + 20.0).abs() < 0.1, "{l:?}");
    assert!((l.true_peak_db + 20.0).abs() < 0.1, "{l:?}");
    assert!(l.lra < 0.1);
}

#[test]
fn silence_and_tiny_inputs_dont_panic() {
    let opts = AnalysisOptions::default();
    assert!(analyze_pcm(&Pcm { sample_rate: 44100, channels: 2, samples: vec![0.0; 100] }, &opts).is_err());
    let a = analyze_pcm(&Pcm { sample_rate: 44100, channels: 1, samples: vec![0.0; 44100 * 20] }, &opts).unwrap();
    assert!(a.key.is_none() || a.key.is_some());
    assert!(a.loudness.unwrap().integrated_lufs <= -69.0);
}

#[test]
fn batch_reports_missing_files() {
    let paths = vec![std::path::PathBuf::from("/nonexistent/summit-test.mp3")];
    let errs = std::sync::Mutex::new(vec![]);
    analyze_batch(&paths, &AnalysisOptions::default(), 2, None, |i, r| errs.lock().unwrap().push((i, r.is_err())));
    assert_eq!(errs.into_inner().unwrap(), vec![(0, true)]);
}
