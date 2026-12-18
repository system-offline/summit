//! Print the MP3 timing facts for files (read-only): `cargo run -p summit_export --example mp3info -- FILE…`
fn main() {
    for p in std::env::args().skip(1) {
        let i = summit_export::mp3::probe(std::path::Path::new(&p)).ok().flatten();
        println!("{}\t{}", serde_json::to_string(&i).unwrap(), p);
    }
}
