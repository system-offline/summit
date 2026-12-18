//! Wi-Fi sync pairing (was src/summit/lan.py): a six-digit code shown on the Mac; a device that knows it gets a
//! token it sends with every request (`X-Summit-Token`, or `?t=` on a URL). State in `data/lan.json`, the same file
//! and format the Python service used, so phones paired with it stay paired.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

pub const PORT: u16 = 8767;
pub const SERVICE: &str = "_summit._tcp";

/// (method or "*", path). A path ending in "/" matches below it; otherwise exactly. HEAD counts as GET.
pub const ALLOW: &[(&str, &str)] = &[
    ("GET", "/api/version"),
    ("GET", "/api/library"),
    ("GET", "/stream/"),
    ("GET", "/art/"),
    ("*", "/api/playlists"),
    ("*", "/api/playlists/"),
    ("*", "/api/folders"),
    ("*", "/api/folders/"),
    ("POST", "/api/likes"),
    ("POST", "/api/prefetch"),
    ("GET", "/api/offline"),
    ("GET", "/api/neighbors"),
    ("POST", "/api/suggest"),
    ("GET", "/api/search"),
    ("GET", "/api/extplaylists"),
    ("GET", "/api/lan/hello"),
    ("GET", "/api/app/version"),
    ("GET", "/api/app/apk"),
    ("GET", "/api/app/profile"),
    ("GET", "/api/card/"),
    ("POST", "/api/card/report"),
];
/// No token needed.
pub const OPEN: &[&str] = &["/api/lan/pair", "/api/lan/hello"];

pub fn allowed(method: &str, path: &str) -> bool {
    for (m, p) in ALLOW {
        if *m != "*" && *m != method && !(*m == "GET" && method == "HEAD") {
            continue;
        }
        if path == *p || (p.ends_with('/') && path.starts_with(p)) {
            return true;
        }
    }
    OPEN.contains(&path)
}

pub fn now_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("system random");
    b
}

pub fn new_code() -> String {
    let b = random_bytes::<8>();
    format!("{:06}", u64::from_le_bytes(b) % 1_000_000)
}

/// `secrets.token_urlsafe(24)`: 24 random bytes, URL-safe base64 without padding.
pub fn new_token() -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let b = random_bytes::<24>();
    let mut s = String::with_capacity(32);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
        for k in (0..4).rev() {
            s.push(A[((n >> (6 * k)) & 63) as usize] as char);
        }
    }
    s
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

pub struct Pairing {
    path: PathBuf,
    lock: Mutex<Inner>,
}

struct Inner {
    fails: u32,
    until: Option<Instant>,
    seen_at: std::collections::HashMap<String, Instant>,
}

impl Pairing {
    pub fn new(path: impl AsRef<Path>) -> Pairing {
        Pairing { path: path.as_ref().to_path_buf(), lock: Mutex::new(Inner { fails: 0, until: None, seen_at: Default::default() }) }
    }

    /// The state file with defaults filled in (and written the first time, so the first code sticks).
    pub fn load(&self) -> Map<String, Value> {
        let mut s: Map<String, Value> =
            std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let fresh = !self.path.exists();
        s.entry("enabled").or_insert(json!(true));
        s.entry("code").or_insert_with(|| json!(new_code()));
        s.entry("devices").or_insert_with(|| json!({}));
        if fresh {
            let _ = self.save(&s);
        }
        s
    }

    fn save(&self, s: &Map<String, Value>) -> std::io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap())?;
        std::fs::rename(tmp, &self.path)
    }

    pub fn enabled(&self) -> bool {
        self.load()["enabled"].as_bool().unwrap_or(true)
    }

    /// The Mac's side (Settings › Phone sync): code, devices (id = first 8 chars of the token).
    pub fn info(&self) -> Value {
        let s = self.load();
        let devices: Vec<Value> = s["devices"]
            .as_object()
            .map(|d| {
                d.iter()
                    .map(|(t, v)| {
                        json!({"id": t.chars().take(8).collect::<String>(), "name": v.get("name").cloned().unwrap_or(json!("device")),
                               "paired": v.get("paired").cloned().unwrap_or(Value::Null), "seen": v.get("seen").cloned().unwrap_or(Value::Null)})
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({"enabled": s["enabled"], "code": s["code"], "devices": devices})
    }

    pub fn settings(&self, enabled: Option<bool>, new: bool) -> std::io::Result<()> {
        let _g = self.lock.lock().unwrap();
        let mut s = self.load();
        if let Some(e) = enabled {
            s.insert("enabled".into(), json!(e));
        }
        if new {
            s.insert("code".into(), json!(new_code()));
        }
        self.save(&s)
    }

    pub fn forget(&self, id: &str) -> std::io::Result<()> {
        let _g = self.lock.lock().unwrap();
        let mut s = self.load();
        if let Some(d) = s.get_mut("devices").and_then(Value::as_object_mut) {
            d.retain(|t, _| !t.starts_with(id) || id.is_empty());
        }
        self.save(&s)
    }

    /// A token for a device that knows the code; None otherwise (8 misses lock pairing for 5 minutes).
    pub fn pair(&self, code: &str, name: &str) -> Option<String> {
        let mut g = self.lock.lock().unwrap();
        if g.until.is_some_and(|u| Instant::now() < u) {
            return None;
        }
        let mut s = self.load();
        let want = s["code"].as_str().unwrap_or("").to_string();
        if !s["enabled"].as_bool().unwrap_or(true) || !ct_eq(code.trim(), &want) {
            g.fails += 1;
            if g.fails >= 8 {
                g.fails = 0;
                g.until = Some(Instant::now() + Duration::from_secs(300));
            }
            return None;
        }
        g.fails = 0;
        let token = new_token();
        let name: String = if name.is_empty() { "device".into() } else { name.chars().take(60).collect() };
        let now = now_s();
        s.get_mut("devices")?.as_object_mut()?.insert(token.clone(), json!({"name": name, "paired": now, "seen": now}));
        self.save(&s).ok()?;
        Some(token)
    }

    /// Is this a paired device's token (and pairing on)? Notes "last seen" at most once a minute.
    pub fn check(&self, token: &str) -> bool {
        if token.is_empty() {
            return false;
        }
        let s = self.load();
        if !s["enabled"].as_bool().unwrap_or(true) || s["devices"].get(token).is_none() {
            return false;
        }
        let mut g = self.lock.lock().unwrap();
        if g.seen_at.get(token).is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            g.seen_at.insert(token.to_string(), Instant::now());
            let mut s = self.load();
            if let Some(d) = s.get_mut("devices").and_then(|d| d.get_mut(token)).and_then(Value::as_object_mut) {
                d.insert("seen".into(), json!(now_s()));
                let _ = self.save(&s);
            }
        }
        true
    }

    pub fn device_name(&self, token: &str) -> Option<String> {
        self.load()["devices"].get(token).and_then(|d| d.get("name")).and_then(Value::as_str).map(str::to_string)
    }

    pub fn device_names(&self) -> Vec<String> {
        self.load()["devices"]
            .as_object()
            .map(|d| d.values().map(|v| v.get("name").and_then(Value::as_str).unwrap_or("device").to_string()).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_matches_python() {
        assert!(allowed("GET", "/api/library"));
        assert!(allowed("HEAD", "/stream/abc"));
        assert!(allowed("PUT", "/api/playlists/3"));
        assert!(allowed("POST", "/api/lan/pair"));
        assert!(!allowed("POST", "/api/library"));
        assert!(!allowed("GET", "/api/sync/devices"));
        assert!(!allowed("GET", "/api/libraryx"));
        assert!(!allowed("POST", "/api/plays"));
    }

    #[test]
    fn pairing() {
        let d = tempfile::tempdir().unwrap();
        let p = Pairing::new(d.path().join("lan.json"));
        let code = p.load()["code"].as_str().unwrap().to_string();
        assert_eq!(code.len(), 6);
        assert!(p.pair("000000x", "x").is_none());
        let t = p.pair(&code, "Pixel").unwrap();
        assert_eq!(t.len(), 32);
        assert!(p.check(&t));
        assert!(!p.check("nope"));
        assert_eq!(p.device_name(&t).as_deref(), Some("Pixel"));
        p.settings(Some(false), false).unwrap();
        assert!(!p.check(&t));
        p.settings(Some(true), true).unwrap();
        assert_ne!(p.load()["code"].as_str().unwrap(), code);
        p.forget(&t[..8]).unwrap();
        assert!(!p.check(&t));
    }

    #[test]
    fn lockout_after_misses() {
        let d = tempfile::tempdir().unwrap();
        let p = Pairing::new(d.path().join("lan.json"));
        let code = p.load()["code"].as_str().unwrap().to_string();
        for _ in 0..8 {
            assert!(p.pair("x", "x").is_none());
        }
        assert!(p.pair(&code, "x").is_none());
    }
}
