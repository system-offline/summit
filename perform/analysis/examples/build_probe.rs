//! [buildfix] Fine-grained energy around a moment, to find a build's real end by ear-level evidence:
//! RMS (dB) per STEP ms of the full band, the lows (< 150 Hz), the highs (> 6 kHz) and the spectral
//! flux proxy (rise of the full-band RMS). The file is only decoded.
//! cargo run --release -p summit_analysis --example build_probe -- FILE T0_S T1_S [STEP_MS]
use std::path::Path;
use summit_analysis::decode::decode_file;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pcm = decode_file(Path::new(&a[1]), None).expect("decode");
    let (t0, t1): (f64, f64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let step: f64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(62.0) / 1000.0;
    let (sr, ch) = (pcm.sample_rate as f64, pcm.channels as usize);
    let mono: Vec<f32> = pcm.samples.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
    let lp = |fc: f64, x: &[f32]| -> Vec<f32> {
        let k = (1.0 - (-2.0 * std::f64::consts::PI * fc / sr).exp()) as f32;
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        x.iter().map(|v| { y1 += k * (v - y1); y2 += k * (y1 - y2); y2 }).collect()
    };
    let low = lp(150.0, &mono);
    let l6 = lp(6000.0, &mono);
    let high: Vec<f32> = mono.iter().zip(&l6).map(|(m, l)| m - l).collect();
    let db = |x: &[f32], t: f64| -> f64 {
        let (i0, i1) = (((t * sr) as usize).min(x.len()), (((t + step) * sr) as usize).min(x.len()));
        if i1 <= i0 { return -99.0; }
        let e: f64 = x[i0..i1].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (i1 - i0) as f64;
        10.0 * (e + 1e-12).log10()
    };
    let mut t = t0;
    let mut prev = db(&mono, t0 - step);
    while t < t1 {
        let (f, l, h) = (db(&mono, t), db(&low, t), db(&high, t));
        let bar = |v: f64| "#".repeat(((v + 48.0).max(0.0) / 2.0) as usize);
        println!("{:>8.3}s full {:>6.1} low {:>6.1} high {:>6.1} rise {:>+5.1}  {:<24}|{}", t, f, l, h, f - prev, bar(l), bar(h));
        prev = f;
        t += step;
    }
}
