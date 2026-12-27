//! summit_server: the services the Python helper (`src/summit`, FastAPI) used to run, inside Summit.app.
//!
//! - The phone sync API (`http`): the same paths and JSON the Android app uses (perform/NATIVE.md), on
//!   - the Wi-Fi listener (paired devices only, token + allowlist, Bonjour `_summit._tcp`), and
//!   - optionally the localhost listener that `tailscale serve` forwards to.
//!   Bound only while phone sync is on; off = no sockets, no threads but one idle prefetch thread.
//! - Phone audio (`media`, `transcode`): AAC copies via AudioToolbox, cover art.
//! - Similar tracks (`vectors`) over the stored embeddings.
//! - Device sync (`devsync`): the FiiO card over cable and Wi-Fi.
//!
//! The app reaches all of it through `Server::call(method, params)` (perform_ffi routes `phone.*` / `sync.*`
//! there), so adding a method never changes the C ABI.

pub mod devsync;
pub mod garmin;
pub mod http;
pub mod lan;
pub mod media;
pub mod mtp;
pub mod phone;
pub mod sys;
pub mod transcode;
pub mod vectors;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{json, Value};
use summit_core::Db;

/// An HTTP error in the Python service's shape: `{"detail": "…"}` with a status.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub detail: String,
}

impl ApiError {
    pub fn new(status: u16, detail: impl Into<String>) -> ApiError {
        ApiError { status, detail: detail.into() }
    }
}

impl From<summit_core::Error> for ApiError {
    fn from(e: summit_core::Error) -> Self {
        let m = e.to_string();
        for code in [400u16, 403, 404, 409] {
            if let Some(rest) = m.strip_prefix(&format!("{code}: ")) {
                return ApiError::new(code, rest);
            }
        }
        ApiError::new(500, m)
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        ApiError::new(500, format!("database: {e}"))
    }
}

pub struct Config {
    /// Summit's data folder (`~/summit/data`): `lan.json`, `streaming.json`, `cache/`.
    pub data_dir: PathBuf,
    /// Where the phone copies and art thumbnails go (default `data_dir/cache`).
    pub cache_dir: PathBuf,
    /// The Wi-Fi listener (8767). None: not bound.
    pub lan_port: Option<u16>,
    pub lan_bind: IpAddr,
    /// The localhost listener `tailscale serve` forwards to (8766 once the Python helper is gone). None: not bound.
    pub local_port: Option<u16>,
    /// Advertise the Wi-Fi listener over Bonjour.
    pub advertise: bool,
    /// What `/api/version` and `/api/lan/hello` report.
    pub version: String,
    /// Where the Android builds are (`android/app/build/outputs/apk/{release,debug}`), for phone updates.
    pub apk_dirs: Vec<PathBuf>,
    /// Device sync config (shared with MusicSync): `~/Library/Application Support/MusicSync`.
    pub sync_dir: PathBuf,
}

impl Config {
    pub fn new(data_dir: impl Into<PathBuf>) -> Config {
        let data_dir: PathBuf = data_dir.into();
        let root = data_dir.parent().map(PathBuf::from).unwrap_or_default();
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_default();
        Config {
            cache_dir: data_dir.join("cache"),
            lan_port: Some(lan::PORT),
            lan_bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            local_port: None,
            advertise: true,
            version: format!("Summit {}", env!("CARGO_PKG_VERSION")),
            apk_dirs: ["release", "debug"].iter().map(|v| root.join("android/app/build/outputs/apk").join(v)).collect(),
            sync_dir: home.join("Library/Application Support/MusicSync"),
            data_dir,
        }
    }
}

struct Running {
    rt: tokio::runtime::Runtime,
    stops: Vec<tokio::sync::oneshot::Sender<()>>,
    lan: Option<SocketAddr>,
    local: Option<SocketAddr>,
    errors: Vec<String>,
    _advert: Option<sys::Advert>,
    awake: Option<sys::KeepAwake>,
}

pub struct Inner {
    pub db: Arc<Db>,
    pub cfg: RwLock<Config>,
    pub pairing: lan::Pairing,
    pub media: Arc<media::Media>,
    pub spaces: vectors::Spaces,
    pub text: RwLock<Option<Arc<dyn vectors::TextEncoder>>>,
    /// The Music app's playlists ([(folder path + name, [file path])]), handed over by the app (ITLibrary).
    pub music: RwLock<Vec<(Vec<String>, Vec<String>)>>,
    /// The Music app read's status as the app reported it: {"error", "playlists", "tracks"}; null = not read yet.
    pub music_status: RwLock<Value>,
    pub sync: devsync::Sync,
    pub mac_name: String,
}

pub struct Server {
    pub inner: Arc<Inner>,
    running: Mutex<Option<Running>>,
}

impl Server {
    pub fn new(db: Arc<Db>, cfg: Config) -> Server {
        let media = media::Media::new(db.clone(), cfg.cache_dir.clone());
        let pairing = lan::Pairing::new(cfg.data_dir.join("lan.json"));
        let sync = devsync::Sync::new(cfg.sync_dir.clone());
        Server {
            inner: Arc::new(Inner {
                db,
                cfg: RwLock::new(cfg),
                pairing,
                media,
                spaces: Default::default(),
                text: RwLock::new(None),
                music: RwLock::new(vec![]),
                music_status: RwLock::new(Value::Null),
                sync,
                mac_name: sys::computer_name(),
            }),
            running: Mutex::new(None),
        }
    }

    pub fn running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// Bind the listeners (each one that fails is reported, the others still run), advertise, keep awake.
    pub fn start(&self) -> Value {
        let mut g = self.running.lock().unwrap();
        if g.is_none() {
            let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("summit-sync").enable_all().build() {
                Ok(rt) => rt,
                Err(e) => return json!({"error": format!("couldn't start: {e}")}),
            };
            let (lan_port, lan_bind, local_port, advertise) = {
                let c = self.inner.cfg.read().unwrap();
                (c.lan_port, c.lan_bind, c.local_port, c.advertise)
            };
            let mut r = Running { rt, stops: vec![], lan: None, local: None, errors: vec![], _advert: None, awake: None };
            if let Some(p) = lan_port {
                match http::serve(&r.rt, self.inner.clone(), SocketAddr::new(lan_bind, p), true) {
                    Ok((addr, stop)) => {
                        r.lan = Some(addr);
                        r.stops.push(stop);
                        if advertise {
                            match sys::Advert::register(&format!("Summit on {}", self.inner.mac_name), lan::SERVICE, addr.port()) {
                                Ok(a) => r._advert = Some(a),
                                Err(e) => r.errors.push(e),
                            }
                        }
                    }
                    Err(e) => r.errors.push(format!("Wi-Fi port {p}: {e}")),
                }
            }
            if let Some(p) = local_port {
                match http::serve(&r.rt, self.inner.clone(), SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), p), false) {
                    Ok((addr, stop)) => {
                        r.local = Some(addr);
                        r.stops.push(stop);
                    }
                    Err(e) => r.errors.push(format!("Tailscale port {p}: {e}")),
                }
            }
            if self.keep_awake_setting() {
                r.awake = sys::KeepAwake::hold("Summit: serving music to the phone");
            }
            *g = Some(r);
        }
        drop(g);
        self.status()
    }

    pub fn stop(&self) -> Value {
        if let Some(r) = self.running.lock().unwrap().take() {
            for s in r.stops {
                let _ = s.send(());
            }
            r.rt.shutdown_timeout(std::time::Duration::from_secs(2));
        }
        self.inner.media.stop_copies();
        self.status()
    }

    fn keep_awake_setting(&self) -> bool {
        let p = self.inner.cfg.read().unwrap().data_dir.join("streaming.json");
        std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["keep_awake"].as_bool()).unwrap_or(true)
    }

    fn set_keep_awake(&self, on: bool) -> Value {
        let p = self.inner.cfg.read().unwrap().data_dir.join("streaming.json");
        let mut v: Value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
        if !v.is_object() {
            v = json!({});
        }
        v["keep_awake"] = json!(on);
        let _ = std::fs::write(&p, v.to_string());
        if let Some(r) = self.running.lock().unwrap().as_mut() {
            r.awake = if on { sys::KeepAwake::hold("Summit: serving music to the phone") } else { None };
        }
        self.awake_state()
    }

    fn awake_state(&self) -> Value {
        let active = self.running.lock().unwrap().as_ref().is_some_and(|r| r.awake.is_some());
        self.awake_state_locked(active)
    }

    fn awake_state_locked(&self, active: bool) -> Value {
        json!({"keep_awake": self.keep_awake_setting(), "active": active})
    }

    /// Settings › Phone sync: on/off, where it listens, the pairing code and devices, problems.
    pub fn status(&self) -> Value {
        let g = self.running.lock().unwrap();
        let mut s = self.inner.pairing.info();
        s["running"] = json!(g.is_some());
        s["name"] = json!(self.inner.mac_name);
        s["addresses"] = json!(addresses());
        let cfg_port = self.inner.cfg.read().unwrap().lan_port;
        s["port"] = json!(g.as_ref().and_then(|r| r.lan).map(|a| a.port()).or(cfg_port).unwrap_or(lan::PORT));
        s["apk"] = match http::apk_info(&self.inner.cfg.read().unwrap().apk_dirs) {
            Some(a) => json!({"versionCode": a.code, "versionName": a.name, "bytes": a.bytes, "built": a.built, "profile": a.dm.is_some()}),
            None => Value::Null,
        };
        s["keep_awake"] = self.awake_state_locked(g.as_ref().is_some_and(|r| r.awake.is_some()));
        s["local_port"] = json!(g.as_ref().and_then(|r| r.local).map(|a| a.port()));
        s["bonjour"] = json!(g.as_ref().is_some_and(|r| r._advert.is_some()));
        s["errors"] = json!(g.as_ref().map(|r| r.errors.clone()).unwrap_or_default());
        s["version"] = json!(self.inner.cfg.read().unwrap().version);
        s
    }

    /// Plug in the CLAP text encoder (vibe search).
    pub fn set_text_encoder(&self, enc: Option<Arc<dyn vectors::TextEncoder>>) {
        *self.inner.text.write().unwrap() = enc;
    }

    /// Everything the app calls: `phone.*` (phone sync, streaming, similar tracks), `sync.*` (device sync).
    pub fn call(&self, method: &str, p: &Value) -> Result<Value, ApiError> {
        let inner = &self.inner;
        let b = |k: &str| p.get(k).and_then(Value::as_bool);
        Ok(match method {
            "phone.status" => self.status(),
            "phone.start" => {
                {
                    let mut c = inner.cfg.write().unwrap();
                    if let Some(v) = p.get("lan_port") {
                        c.lan_port = v.as_u64().map(|x| x as u16);
                    }
                    if let Some(v) = p.get("local_port") {
                        c.local_port = v.as_u64().map(|x| x as u16);
                    }
                    if let Some(v) = b("advertise") {
                        c.advertise = v;
                    }
                    if let Some(v) = p.get("version").and_then(Value::as_str) {
                        c.version = v.to_string();
                    }
                }
                self.start()
            }
            "phone.stop" => self.stop(),
            "phone.settings" => {
                inner.pairing.settings(b("enabled"), b("new_code").unwrap_or(false)).map_err(|e| ApiError::new(500, e.to_string()))?;
                self.status()
            }
            "phone.forget" => {
                let id = p.get("id").and_then(Value::as_str).unwrap_or("");
                if id.is_empty() {
                    return Err(ApiError::new(400, "which device?"));
                }
                inner.pairing.forget(id).map_err(|e| ApiError::new(500, e.to_string()))?;
                self.status()
            }
            "phone.stream_info" => {
                let tracks = inner.db.read(phone::track_files)?;
                let off = inner.media.offline_set(&tracks, media::OFFLINE_MB);
                json!({
                    "coverage": inner.media.coverage(&tracks), "job": inner.media.copies.json(), "awake": self.awake_state(),
                    "offline": {"tracks": off["tracks"].as_array().map(|a| a.len()).unwrap_or(0), "bytes": off["bytes"],
                                "budget_mb": off["budget_mb"], "oldest_added": off["oldest_added"]},
                    "tailscale": tailscale(),
                })
            }
            "phone.copies.start" => inner.media.start_copies(2),
            "phone.copies.stop" => inner.media.stop_copies(),
            "phone.awake" => self.set_keep_awake(b("on").unwrap_or(true)),
            "phone.offline" => {
                let tracks = inner.db.read(phone::track_files)?;
                inner.media.offline_set(&tracks, p.get("budget_mb").and_then(Value::as_i64).unwrap_or(media::OFFLINE_MB).clamp(256, 65536))
            }
            "phone.music_playlists" => {
                let lists = p.get("playlists").and_then(Value::as_array).cloned().unwrap_or_default();
                // Where Apple Music keeps its files is the user's music too, watched or not.
                if let Some(f) = p["media_folder"].as_str().filter(|f| !f.is_empty()) {
                    summit_core::keepout::remember(&inner.db, &[f.into()]).map_err(|e| ApiError::new(500, e.to_string()))?;
                }
                // Not read this time: the playlists read before stay.
                let n = if p["error"].is_null() {
                    let n = http::set_music_playlists(inner, &lists)?;
                    let _ = inner.sync.keep_music(&inner.music.read().unwrap().clone());
                    n
                } else {
                    inner.music.read().unwrap().len()
                };
                let st = json!({"error": p["error"], "playlists": n, "tracks": p["tracks"].as_u64().unwrap_or(0)});
                *inner.music_status.write().unwrap() = st.clone();
                st
            }
            "phone.ext_playlists" => http::ext_playlists(inner)?,
            "phone.neighbors" | "phone.suggest" | "phone.discover" | "phone.search" => http::similar(inner, &method[6..], p)?,
            m if m.starts_with("sync.") => devsync::call(inner, &m[5..], p)?,
            _ => return Err(ApiError::new(404, format!("unknown method {method}"))),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
        self.inner.media.close();
    }
}

/// This Mac's address on the local network (the one a phone on the same Wi-Fi uses).
pub fn addresses() -> Vec<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok();
    s.and_then(|s| s.connect("192.0.2.1:9").ok().and_then(|_| s.local_addr().ok()))
        .map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .map(|ip| vec![ip.to_string()])
        .unwrap_or_default()
}

/// This Mac's Tailscale peers that are phones or tablets: online, direct or relayed (`tailscale status --json`).
pub fn tailscale() -> Value {
    let bin = ["/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists());
    let Some(bin) = bin else { return json!({"installed": false, "peers": []}) };
    let out = std::process::Command::new(bin).args(["status", "--json"]).env("TAILSCALE_BE_CLI", "1").output();
    let d: Value = match out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()) {
        Some(d) => d,
        None => return json!({"installed": true, "error": "no reply from tailscale", "peers": []}),
    };
    let peers: Vec<Value> = d["Peer"]
        .as_object()
        .map(|m| {
            m.values()
                .filter(|p| matches!(p["OS"].as_str().unwrap_or("").to_lowercase().as_str(), "android" | "ios"))
                .map(|p| {
                    json!({"name": p["HostName"], "os": p["OS"], "online": p["Online"].as_bool().unwrap_or(false),
                           "direct": p["CurAddr"].as_str().is_some_and(|s| !s.is_empty()),
                           "relay": p["Relay"].as_str().filter(|s| !s.is_empty()), "last_seen": p["LastSeen"]})
                })
                .collect()
        })
        .unwrap_or_default();
    json!({"installed": true, "running": d["BackendState"] == "Running", "peers": peers})
}
