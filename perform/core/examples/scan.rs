//! Scan every watch folder of a core database (read-only on music files) and print the stats; run twice to see
//! the unchanged fast path. cargo run --release -p summit_core --example scan -- <db>
fn main() {
    let db = std::env::args().nth(1).expect("db path");
    let core = summit_core::Core::open(&db).expect("open");
    let force = std::env::args().any(|a| a == "--force");
    for pass in 1..=2 {
        let s = core
            .scanner
            .scan_all_with(force && pass == 1)
            .expect("scan");
        println!("pass {pass}: {}", serde_json::to_string(&s).unwrap());
    }
    println!(
        "{}",
        summit_core::api::call_json(&core, "folders.list", "{}")
    );
}
