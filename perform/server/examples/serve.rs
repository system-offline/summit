//! A test server on a copy of the database: `cargo run -p summit_server --example serve -- <core.db> <data dir> <lan port> [local port]`.
//! The Wi-Fi listener binds 127.0.0.1 and nothing is advertised (tests never show up on the real network).
use std::sync::Arc;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Arc::new(summit_core::Db::open(&a[1]).expect("open db"));
    let mut cfg = summit_server::Config::new(&a[2]);
    cfg.lan_port = a.get(3).and_then(|p| p.parse().ok());
    cfg.local_port = a.get(4).and_then(|p| p.parse().ok());
    cfg.lan_bind = "127.0.0.1".parse().unwrap();
    cfg.advertise = false;
    cfg.sync_dir = std::path::PathBuf::from(&a[2]).join("musicsync");
    if let Ok(v) = std::env::var("SUMMIT_APK_DIR") {
        cfg.apk_dirs = vec![v.into()];
    }
    let s = summit_server::Server::new(db, cfg);
    if let Ok(m) = std::env::var("SUMMIT_MUSIC_JSON") {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(m).unwrap()).unwrap();
        println!("{:?}", s.call("phone.music_playlists", &serde_json::json!({"playlists": v})));
    }
    println!("{}", s.start());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
