//! Developer check of the built-in HTTPS client: `cargo run -p summit_sources --example http_smoke -- <https url>`.
//! Sends one GET without any credentials and prints the status and content type. Not used by the app or tests.

use std::sync::Arc;

use summit_sources::http::{HttpRequest, Pace, Polite, UreqHttp};

fn main() {
    let Some(url) = std::env::args().nth(1) else {
        eprintln!("usage: http_smoke <https url>");
        std::process::exit(2);
    };
    let http = Polite::new(Arc::new(UreqHttp::new()), Pace::default());
    match http.send(&HttpRequest::get(url)) {
        Ok(r) => {
            let (status, ty) = (r.status, r.header("content-type").unwrap_or("-").to_string());
            let n = r.bytes().map(|b| b.len()).unwrap_or(0);
            println!("{status} {ty} {n} bytes");
        }
        Err(e) => println!("error [{}]: {e}", e.code()),
    }
}
