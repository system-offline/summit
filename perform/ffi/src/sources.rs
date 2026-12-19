//! [sources] Music sources (perform/sources): `sc_call "sources.*"` and the app's HTTP transport.
//!
//! One hub per process, made on the first `sources.*` call (data under `<data dir>/sources`). Secrets live in the
//! Keychain (perform/sources/src/secrets.rs); nothing here logs.
//!
//! Transport: the app may hand over its own HTTP stack (`URLSession`) with `sc_sources_set_transport`. Requests
//! then leave through it (the system's own network stack, which sites treat as a browser's); without one, the
//! crate's built-in client is used. The callback gets one JSON request and returns one JSON response:
//!
//! request  `{"id": n, "method", "url", "headers": [[k, v]…], "body": "utf-8 text", "save_to": "/path"?}`
//! response `{"status": n, "headers": [[k, v]…], "body": "utf-8 text"?, "bytes": n?, "error": "words"?}`
//!
//! Rules for the callback: never follow redirects (return the 3xx); with `save_to`, write the body to that file
//! only for 200 (replace) or 206 (append) and only when it is not `text/html`, and return `bytes` written; poll
//! `sc_sources_cancelled(id)` while streaming and stop when true. The returned string is malloc'd (`strdup`);
//! Rust frees it.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use summit_sources::error::{Result, SourceError};
use summit_sources::http::{host, Fetched, Http, HttpRequest, HttpResponse, UreqHttp};
use summit_sources::Hub;

pub type FetchFn = unsafe extern "C" fn(ctx: *mut c_void, request_json: *const c_char) -> *mut c_char;

#[derive(Clone, Copy)]
struct Transport {
    f: FetchFn,
    ctx: usize,
}

static TRANSPORT: Mutex<Option<Transport>> = Mutex::new(None);
static HUB: OnceLock<Hub> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static CANCELLED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

extern "C" {
    fn free(p: *mut c_void);
}

/// Register (or, with NULL, remove) the app's HTTP transport. `ctx` is passed back on every call and must stay
/// valid until it is removed; the callback is called from background threads and may block.
#[no_mangle]
pub unsafe extern "C" fn sc_sources_set_transport(f: Option<FetchFn>, ctx: *mut c_void) {
    let ctx = ctx as usize;
    crate::guard_val((), || {
        if let Ok(mut t) = TRANSPORT.lock() {
            *t = f.map(|f| Transport { f, ctx });
        }
    })
}

/// For the transport callback: has the transfer with this request id been cancelled?
#[no_mangle]
pub extern "C" fn sc_sources_cancelled(id: u64) -> bool {
    crate::guard_val(false, || CANCELLED.lock().map(|c| c.contains(&id)).unwrap_or(false))
}

/// Stop the sources worker and any transfer (app quit).
#[no_mangle]
pub extern "C" fn sc_sources_shutdown() {
    crate::guard_val((), || {
        if let Some(h) = HUB.get() {
            h.shutdown();
        }
    })
}

/// The app's transport when one is registered, the built-in client otherwise.
struct AppHttp {
    builtin: UreqHttp,
}

impl AppHttp {
    fn roundtrip(&self, t: Transport, req: &HttpRequest, save_to: Option<&Path>, stop: Option<&AtomicBool>) -> Result<Value> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut j = json!({
            "id": id, "method": req.method, "url": req.url,
            "headers": req.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            "body": String::from_utf8_lossy(&req.body),
        });
        if let Some(p) = save_to {
            j["save_to"] = json!(p.to_string_lossy());
        }
        let c = CString::new(j.to_string()).map_err(|_| SourceError::Other("bad request".into()))?;
        // While the app streams a file, pass a cancel on: it polls sc_sources_cancelled(id).
        let done = Arc::new(AtomicBool::new(false));
        let out = std::thread::scope(|sc| {
            if let Some(stop) = stop {
                let done = done.clone();
                sc.spawn(move || {
                    while !done.load(Ordering::Relaxed) {
                        if stop.load(Ordering::Relaxed) {
                            if let Ok(mut c) = CANCELLED.lock() {
                                c.push(id);
                            }
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                });
            }
            let p = unsafe { (t.f)(t.ctx as *mut c_void, c.as_ptr()) };
            done.store(true, Ordering::Relaxed);
            p
        });
        if let Ok(mut c) = CANCELLED.lock() {
            c.retain(|x| *x != id);
        }
        if out.is_null() {
            return Err(SourceError::Network(format!("no answer ({})", host(&req.url))));
        }
        let text = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
        unsafe { free(out as *mut c_void) };
        if stop.map(|s| s.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err(SourceError::Cancelled);
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| SourceError::Network(format!("unreadable answer ({})", host(&req.url))))?;
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            // The app's words (a URLError description without the URL).
            return Err(SourceError::Network(format!("{e} ({})", host(&req.url))));
        }
        Ok(v)
    }
}

fn headers_of(v: &Value) -> Vec<(String, String)> {
    v.get("headers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|p| Some((p.get(0)?.as_str()?.to_string(), p.get(1)?.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

impl Http for AppHttp {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        let t = TRANSPORT.lock().map(|t| *t).unwrap_or(None);
        let Some(t) = t else {
            return self.builtin.send(req);
        };
        if !req.url.starts_with("https://") {
            return Err(SourceError::Other("refusing a non-HTTPS request".into()));
        }
        let v = self.roundtrip(t, req, None, None)?;
        let body = v.get("body").and_then(Value::as_str).unwrap_or("").as_bytes().to_vec();
        Ok(HttpResponse { status: v.get("status").and_then(Value::as_u64).unwrap_or(0) as u16, headers: headers_of(&v), body: Box::new(std::io::Cursor::new(body)) })
    }

    fn download(&self, req: &HttpRequest, dest: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Fetched> {
        let t = TRANSPORT.lock().map(|t| *t).unwrap_or(None);
        let Some(t) = t else {
            return self.builtin.download(req, dest, stop, progress);
        };
        if !req.url.starts_with("https://") {
            return Err(SourceError::Other("refusing a non-HTTPS request".into()));
        }
        let v = self.roundtrip(t, req, Some(dest), Some(stop))?;
        let bytes = v.get("bytes").and_then(Value::as_u64).unwrap_or(0);
        Ok(Fetched { status: v.get("status").and_then(Value::as_u64).unwrap_or(0) as u16, headers: headers_of(&v), bytes })
    }

    fn kind(&self) -> &'static str {
        if TRANSPORT.lock().map(|t| t.is_some()).unwrap_or(false) {
            "app"
        } else {
            "direct"
        }
    }
}

/// `sc_call "sources.*"`: `{"ok": …}` / `{"error": "<code>: <words>"}`.
pub fn call(data_dir: &Path, method: &str, params: &str) -> String {
    let hub = HUB.get_or_init(|| {
        let hub = summit_sources::api::hub_for_app(data_dir, Some(Arc::new(AppHttp { builtin: UreqHttp::new() })));
        // Unfinished work from the last run carries on.
        if hub.jobs().iter().any(|j| matches!(j.state, summit_sources::JobState::Queued | summit_sources::JobState::NeedsYou)) {
            hub.ensure_worker();
        }
        hub
    });
    summit_sources::api::call_json(hub, method, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" {
        fn strdup(s: *const c_char) -> *mut c_char;
    }

    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" fn fake(_ctx: *mut c_void, request: *const c_char) -> *mut c_char {
        std::panic::catch_unwind(|| unsafe { fake_reply(request) }).unwrap_or(std::ptr::null_mut())
    }

    unsafe fn fake_reply(request: *const c_char) -> *mut c_char {
        let req: Value = serde_json::from_str(CStr::from_ptr(request).to_str().unwrap()).unwrap();
        SEEN.lock().unwrap().push(req.to_string());
        let reply = if let Some(path) = req.get("save_to").and_then(Value::as_str) {
            std::fs::write(path, b"file-bytes").unwrap();
            json!({ "status": 200, "headers": [["Content-Length", "10"], ["Content-Type", "audio/mp4"]], "bytes": 10 })
        } else if req["url"].as_str().unwrap().contains("/down") {
            json!({ "error": "connection lost" })
        } else {
            json!({ "status": 302, "headers": [["Location", "https://b.example/next"]], "body": "moved" })
        };
        let c = CString::new(reply.to_string()).unwrap();
        strdup(c.as_ptr())
    }

    #[test]
    fn the_app_transport_carries_requests_and_files() {
        unsafe { sc_sources_set_transport(Some(fake), std::ptr::null_mut()) };
        let http = AppHttp { builtin: UreqHttp::new() };
        assert_eq!(http.kind(), "app");
        let r = http.send(&HttpRequest::post("https://a.example/x", "k=v").header("Cookie", "identity=abc")).unwrap();
        assert_eq!((r.status, r.header("location")), (302, Some("https://b.example/next")));
        assert_eq!(r.text().unwrap(), "moved");
        let sent: Value = serde_json::from_str(&SEEN.lock().unwrap()[0]).unwrap();
        assert_eq!((sent["method"].as_str(), sent["body"].as_str()), (Some("POST"), Some("k=v")));
        assert_eq!(sent["headers"][0], json!(["Cookie", "identity=abc"]));

        let dest = std::env::temp_dir().join(format!("sc-sources-transport-{}.part", std::process::id()));
        let got = http.download(&HttpRequest::get("https://a.example/file"), &dest, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((got.status, got.bytes), (200, 10));
        assert_eq!(std::fs::read(&dest).unwrap(), b"file-bytes");
        let _ = std::fs::remove_file(&dest);

        // The app's error words come back as a network error that names the host only.
        match http.send(&HttpRequest::get("https://a.example/down?sig=SECRET")) {
            Err(SourceError::Network(m)) => assert_eq!(m, "connection lost (a.example)"),
            other => panic!("{:?}", other.map(|r| r.status)),
        }
        assert!(matches!(http.send(&HttpRequest::get("http://a.example/plain")), Err(SourceError::Other(_))), "never plain HTTP");
        unsafe { sc_sources_set_transport(None, std::ptr::null_mut()) };
        assert_eq!(http.kind(), "direct");
    }
}
