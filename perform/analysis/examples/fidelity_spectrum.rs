//! [fidelity] Print a file's averaged spectrum (dB per 250 Hz above 12 kHz) to check the cutoff detector. Read-only.
fn main() {
    let p = std::env::args().nth(1).expect("file");
    let pcm = summit_codec::decode(std::path::Path::new(&p), &Default::default()).unwrap();
    let (spec, _) = summit_analysis::fidelity::average_spectrum(&pcm.samples, pcm.channels as usize, 400);
    let hz = pcm.sample_rate as f64 / summit_analysis::fidelity::FFT_N as f64;
    let mut f = 12_000.0;
    while f < pcm.sample_rate as f64 / 2.0 {
        let a = (f / hz) as usize;
        let z = (((f + 250.0) / hz) as usize).min(spec.len() - 1);
        let p: f64 = spec[a..z].iter().map(|d| 10f64.powf(d / 10.0)).sum::<f64>() / (z - a).max(1) as f64;
        println!("{:>6.0} {:>7.1}", f, 10.0 * p.log10());
        f += 250.0;
    }
}
