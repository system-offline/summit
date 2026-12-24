//! The last step to the device: the rate converter (when the device refuses the engine's rate) and the
//! conversion to 16-bit samples.
use perform_engine::output::{Dither, MultiResampler, OutputResampler};

/// Least-squares fit of a tone at `f` cycles per sample: (amplitude, rms of everything else).
fn tone(x: &[f32], f: f64) -> (f64, f64) {
    let w = 2.0 * std::f64::consts::PI * f;
    let (mut ss, mut sc, mut cc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let (s, c) = (w * i as f64).sin_cos();
        ss += s * s;
        sc += s * c;
        cc += c * c;
        xs += v as f64 * s;
        xc += v as f64 * c;
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let r: f64 = x.iter().enumerate().map(|(i, &v)| (v as f64 - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum();
    (a.hypot(b), (r / x.len() as f64).sqrt())
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-15).log10()
}

#[test]
fn the_rate_converter_adds_nothing_audible() {
    for (from, to) in [(48000u32, 44100u32), (44100, 48000), (96000, 48000), (96000, 44100), (48000, 96000)] {
        let mut line = String::new();
        for hz in [1000.0f64, 5000.0, 10000.0, 15000.0, 17000.0] {
            let mut k = 0usize;
            let mut r = MultiResampler::new(from, to, 256, 4);
            let mut y = vec![0f32; 4 * to as usize];
            for b in y.chunks_mut(4 * 333) {
                r.fill(b, |b| {
                    for f in b.chunks_exact_mut(4) {
                        let s = (0.5 * (2.0 * std::f64::consts::PI * hz * k as f64 / from as f64).sin()) as f32;
                        f.copy_from_slice(&[s, -s, 0.5 * s, 0.0]);
                        k += 1;
                    }
                });
            }
            let ch = |c: usize| y.iter().skip(c).step_by(4).copied().skip(to as usize / 2).collect::<Vec<f32>>();
            let (a, e) = tone(&ch(0), hz / to as f64);
            let (level, floor) = (db(a / 0.5), db(e * 2f64.sqrt() / a));
            line += &format!("  {:.0} kHz {level:+.2} / {floor:.0}", hz / 1000.0);
            assert!(level.abs() < 0.5 && floor < -75.0, "{from} -> {to}, {hz} Hz: {level:+.2} dB, floor {floor:.0} dB");
            assert!(ch(0).iter().zip(ch(1)).all(|(a, b)| (a + b).abs() < 1e-6) && ch(3).iter().all(|&x| x == 0.0), "channels leak");
        }
        println!("[out] {from} -> {to}: level / floor, dB:{line}");
    }
    // What the device can't play must not fold back: 30 kHz at 96 kHz.
    let (mut k, mut r) = (0usize, OutputResampler::new(96000, 48000, 256));
    let mut y = vec![0f32; 48000];
    r.fill(&mut y, |b| {
        for f in b.chunks_exact_mut(2) {
            f.fill((0.5 * (2.0 * std::f64::consts::PI * 30000.0 * k as f64 / 96000.0).sin()) as f32);
            k += 1;
        }
    });
    let p = db(y[4000..].iter().fold(0f32, |m, v| m.max(v.abs())) as f64 / 0.5);
    println!("[out] 30 kHz, 96000 -> 48000: {p:.0} dB");
    assert!(p < -70.0, "aliases at {p:.0} dB");
}

#[test]
fn sixteen_bits_without_distortion() {
    // A fade-out's last seconds: 1 kHz at 1.5 LSB.
    let x: Vec<f32> = (0..96000).map(|i| (1.5 / 32768.0 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin()) as f32).collect();
    let cut = |x: &[f32]| x.iter().map(|&v| <i16 as cpal::FromSample<f32>>::from_sample_(v) as f32 / 32768.0).collect::<Vec<f32>>();
    let mut y = x.clone();
    Dither::default().for_device::<i16>(&mut y);
    assert_eq!(cut(&y), y, "the device's own conversion changes nothing more");
    let worst = |v: &[f32]| {
        let (a, _) = tone(v, 997.0 / 48000.0);
        (db(a * 32768.0 / 1.5), (2..12).map(|n| db(tone(v, n as f64 * 997.0 / 48000.0).0 / a)).fold(-200.0, f64::max))
    };
    let (raw, new) = (worst(&cut(&x)), worst(&y));
    println!("[out] 16 bits, a tone at 1.5 LSB: level {:+.1} dB, loudest harmonic {:.1} dB cut off; {:+.1} dB, {:.1} dB dithered", raw.0, raw.1, new.0, new.1);
    assert!(new.0.abs() < 0.2 && new.1 < -40.0);
    let mut z = vec![0f32; 100];
    Dither::default().for_device::<i16>(&mut z);
    assert!(z.iter().all(|&v| v == 0.0), "silence stays silence");
    let mut f = x.clone();
    Dither::default().for_device::<f32>(&mut f);
    assert_eq!(f, x, "a float device gets the engine's samples");
}
