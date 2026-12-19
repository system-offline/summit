//! [fidelity] Source fidelity of files (read-only): `cargo run --release -p summit_analysis --example fidelity_scan -- <files…>`
fn main() {
    for p in std::env::args().skip(1) {
        let t0 = std::time::Instant::now();
        match summit_analysis::fidelity::analyze_file(std::path::Path::new(&p)) {
            Ok(s) => println!(
                "{:>6.0} ms  {:<5} {:>6} kbps (label {:?} {:?})  {} Hz/{:?}b  cutoff {:?} drop {:?} bw {:.0}  tp {:.2} overs {} runs {}  lufs {:.1}  {}  | {}",
                t0.elapsed().as_secs_f64() * 1000.0, s.codec, s.bitrate_kbps.map(|k| format!("{k:.0}")).unwrap_or_default(), s.label_kbps, s.bitrate_mode,
                s.sample_rate, s.bits, s.cutoff_hz.map(|c| c.round()), s.cutoff_drop_db.map(|d| d.round()), s.bandwidth_hz, s.true_peak_dbtp, s.overs, s.clipped_runs,
                s.integrated_lufs.unwrap_or(f64::NAN), s.transcode.unwrap_or_default(), p.rsplit('/').next().unwrap_or("")
            ),
            Err(e) => println!("error {e}: {p}"),
        }
    }
}
