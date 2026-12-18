//! [shift-match] Print key + tuning estimate for audio files (read-only): `cargo run --release --example tuning -- <files>`.
fn main() {
    for p in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        match summit_analysis::decode::decode_file(std::path::Path::new(&p), None) {
            Ok(pcm) => {
                let k = summit_analysis::analyze_key(pcm.view());
                println!(
                    "{:>6.0} ms  {:<4} tuning {:>6}  {}",
                    t.elapsed().as_secs_f64() * 1000.0,
                    k.as_ref().map(|k| k.camelot.as_str()).unwrap_or("-"),
                    k.as_ref().and_then(|k| k.tuning_cents).map(|c| format!("{c:+.1} c")).unwrap_or("-".into()),
                    p.rsplit('/').next().unwrap_or(&p)
                );
            }
            Err(e) => println!("error {e:?}  {p}"),
        }
    }
}
