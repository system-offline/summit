//! HTTP, behind a trait so every service client runs offline against fixtures.
//!
//! - [`Http`]: one request in, one response out (no automatic redirects, no cookie jar, no global state).
//! - [`UreqHttp`]: the real thing (system TLS).
//! - [`Polite`]: wraps any `Http` with per-host pacing, `Retry-After` handling and manual redirects that never
//!   carry `Authorization` / `Cookie` to another site.
//! - [`FixtureHttp`]: canned responses for tests and the mock mode; records what was asked.
//!
//! Nothing here logs. Errors carry host + path only (`error::redact_url`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::error::{redact_url, Result, SourceError};

pub const USER_AGENT: &str = "Summit/1 (Mac; music library manager)";

#[derive(Debug, Clone, Default)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> HttpRequest {
        HttpRequest { method: "GET".into(), url: url.into(), ..Default::default() }
    }

    pub fn post(url: impl Into<String>, body: impl Into<Vec<u8>>) -> HttpRequest {
        HttpRequest { method: "POST".into(), url: url.into(), body: body.into(), ..Default::default() }
    }

    pub fn post_json(url: impl Into<String>, body: &serde_json::Value) -> HttpRequest {
        HttpRequest::post(url, body.to_string().into_bytes()).header("Content-Type", "application/json")
    }

    pub fn post_form(url: impl Into<String>, fields: &[(&str, &str)]) -> HttpRequest {
        HttpRequest::post(url, form_encode(fields).into_bytes()).header("Content-Type", "application/x-www-form-urlencoded")
    }

    pub fn header(mut self, k: &str, v: impl Into<String>) -> HttpRequest {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(k));
        self.headers.push((k.to_string(), v.into()));
        self
    }

    pub fn header_value(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl HttpResponse {
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }

    /// The whole body (capped at 32 MB: API and page responses, not downloads).
    pub fn bytes(mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.body.by_ref().take(32 << 20).read_to_end(&mut out).map_err(|e| SourceError::Network(e.to_string()))?;
        Ok(out)
    }

    pub fn text(self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.bytes()?).into_owned())
    }

    pub fn json(self) -> Result<serde_json::Value> {
        let b = self.bytes()?;
        serde_json::from_slice(&b).map_err(|e| SourceError::parse(format!("not JSON: {e}")))
    }
}

/// What a download answered. The body went to the file only for 200 (file replaced) and 206 (appended).
#[derive(Debug, Clone)]
pub struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Bytes written by this call.
    pub bytes: u64,
}

impl Fetched {
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
}

pub trait Http: Send + Sync {
    /// One request, one response; 3xx and 4xx/5xx come back as responses, not errors.
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse>;

    /// One request whose body goes to `dest`: 200 replaces the file, 206 appends to it (the caller sent `Range`),
    /// anything else (and any `text/html` answer) leaves it alone. `progress` gets the bytes written so far by this
    /// call and the response's `Content-Length`.
    fn download(&self, req: &HttpRequest, dest: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Fetched> {
        let resp = self.send(req)?;
        let (status, headers) = (resp.status, resp.headers.clone());
        // A web page is never the file: leave what is on disk alone and let the caller decide.
        let is_page = resp.header("content-type").map(|c| c.to_lowercase().starts_with("text/html")).unwrap_or(false);
        if (status != 200 && status != 206) || is_page {
            return Ok(Fetched { status, headers, bytes: 0 });
        }
        let length = resp.header("content-length").and_then(|v| v.trim().parse::<u64>().ok());
        progress(0, length);
        let mut f = if status == 206 { std::fs::OpenOptions::new().append(true).create(true).open(dest)? } else { std::fs::File::create(dest)? };
        let bytes = copy_body(resp.body, &mut f, stop, |n| progress(n, length))?;
        f.sync_all().ok();
        Ok(Fetched { status, headers, bytes })
    }

    /// "direct" | "app" | "fixtures": shown in the "why" view.
    fn kind(&self) -> &'static str {
        "direct"
    }
}

pub fn form_encode(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", pct(k), pct(v))).collect::<Vec<_>>().join("&")
}

/// Percent-encode a query / form component.
pub fn pct(s: &str) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    utf8_percent_encode(s, SET).to_string()
}

pub fn pct_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned()
}

/// `scheme://host[:port]` of a URL, lowercased.
pub fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    format!("{}://{}", scheme.to_lowercase(), host.to_lowercase())
}

pub fn host(url: &str) -> String {
    let o = origin(url);
    let h = o.split("://").nth(1).unwrap_or("");
    h.split(':').next().unwrap_or("").to_string()
}

/// The site a host belongs to, for "may a secret header follow this redirect": the last two labels
/// (`popplers5.bandcamp.com` → `bandcamp.com`). Good enough for the hosts we talk to.
pub fn site(url: &str) -> String {
    let h = host(url);
    let parts: Vec<&str> = h.split('.').collect();
    if parts.len() <= 2 {
        h
    } else {
        parts[parts.len() - 2..].join(".")
    }
}

/// Resolve a `Location` header against the URL it came from.
pub fn resolve_url(base: &str, location: &str) -> String {
    if location.contains("://") {
        location.to_string()
    } else if let Some(rest) = location.strip_prefix("//") {
        format!("{}://{}", base.split("://").next().unwrap_or("https"), rest)
    } else if location.starts_with('/') {
        format!("{}{}", origin(base), location)
    } else {
        let no_q = base.split(['?', '#']).next().unwrap_or(base);
        match no_q.rfind('/') {
            Some(i) if i > no_q.find("://").map(|x| x + 2).unwrap_or(0) => format!("{}/{}", &no_q[..i], location),
            _ => format!("{}/{}", origin(base), location),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The real client.

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> UreqHttp {
        use ureq::tls::{TlsConfig, TlsProvider};
        let agent = ureq::Agent::config_builder()
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            // No global timeout: a large download may take long; a stalled body is caught per read.
            .timeout_recv_body(None)
            .user_agent(USER_AGENT)
            .build()
            .new_agent();
        UreqHttp { agent }
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for UreqHttp {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        if !(req.url.starts_with("https://") || req.url.starts_with("http://127.0.0.1") || req.url.starts_with("http://localhost")) {
            return Err(SourceError::Other(format!("refusing a non-HTTPS request to {}", redact_url(&req.url))));
        }
        let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        for (k, v) in &req.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let request = b.body(req.body.clone()).map_err(|_| SourceError::Other(format!("bad request for {}", redact_url(&req.url))))?;
        let resp = self.agent.run(request).map_err(|e| {
            // ureq's error text can include the URL: keep only its kind.
            let kind = match e {
                ureq::Error::Timeout(_) => "timed out",
                ureq::Error::HostNotFound => "host not found",
                ureq::Error::ConnectionFailed => "connection failed",
                ureq::Error::Io(_) => "connection lost",
                ureq::Error::Tls(_) => "secure connection failed",
                _ => "request failed",
            };
            SourceError::Network(format!("{kind} ({})", host(&req.url)))
        })?;
        let status = resp.status().as_u16();
        let headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect();
        let body = resp.into_body().into_reader();
        Ok(HttpResponse { status, headers, body: Box::new(body) })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Politeness: pacing, retries, redirects.

/// Per-host minimum spacing between requests.
#[derive(Debug, Clone)]
pub struct Pace {
    pub default_gap: Duration,
    pub per_site: HashMap<String, Duration>,
    pub max_retries: u32,
    /// Longest `Retry-After` we wait in-line; longer ones surface as `RateLimited` for the queue to reschedule.
    pub max_inline_wait: Duration,
    pub max_redirects: u32,
}

impl Default for Pace {
    fn default() -> Self {
        let mut per_site = HashMap::new();
        // Web endpoints of a site that offers no API: go slowly.
        per_site.insert("bandcamp.com".to_string(), Duration::from_millis(1200));
        per_site.insert("bcbits.com".to_string(), Duration::from_millis(300));
        per_site.insert("beatport.com".to_string(), Duration::from_millis(1000));
        per_site.insert("soundcloud.com".to_string(), Duration::from_millis(350));
        Pace { default_gap: Duration::from_millis(500), per_site, max_retries: 3, max_inline_wait: Duration::from_secs(8), max_redirects: 6 }
    }
}

impl Pace {
    /// No waiting at all: tests.
    pub fn none() -> Pace {
        Pace { default_gap: Duration::ZERO, per_site: HashMap::new(), max_retries: 3, max_inline_wait: Duration::ZERO, max_redirects: 6 }
    }
}

pub struct Polite {
    inner: Arc<dyn Http>,
    pace: Pace,
    last: Mutex<HashMap<String, Instant>>,
    /// Set to stop waiting (app quit / cancel).
    pub stop: Arc<AtomicBool>,
}

const SECRET_HEADERS: [&str; 3] = ["authorization", "cookie", "x-csrftoken"];

impl Polite {
    pub fn new(inner: Arc<dyn Http>, pace: Pace) -> Polite {
        Polite { inner, pace, last: Mutex::new(HashMap::new()), stop: Arc::new(AtomicBool::new(false)) }
    }

    fn wait_turn(&self, url: &str) {
        let s = site(url);
        let gap = self.pace.per_site.get(&s).copied().unwrap_or(self.pace.default_gap);
        if gap.is_zero() {
            return;
        }
        let wait = {
            let mut last = self.last.lock().unwrap();
            let now = Instant::now();
            let at = match last.get(&s) {
                Some(t) if *t + gap > now => *t + gap,
                _ => now,
            };
            last.insert(s, at);
            at.saturating_duration_since(now)
        };
        self.sleep(wait);
    }

    fn sleep(&self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end && !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50).min(end.saturating_duration_since(Instant::now())));
        }
    }

    /// Send, following redirects (secret headers only within the same site), pacing per host, retrying 429 / 5xx
    /// / network errors a few times. 4xx other than 429 come back as responses for the caller to interpret.
    pub fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        let mut req = req.clone();
        let first_site = site(&req.url);
        let mut redirects = 0;
        let mut attempt = 0;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(SourceError::Cancelled);
            }
            self.wait_turn(&req.url);
            let resp = match self.inner.send(&req) {
                Ok(r) => r,
                Err(e) if e.is_transient() && attempt < self.pace.max_retries => {
                    attempt += 1;
                    self.sleep(self.backoff(attempt));
                    continue;
                }
                Err(e) => return Err(e),
            };
            match resp.status {
                301 | 302 | 303 | 307 | 308 => {
                    let Some(loc) = resp.header("location").map(str::to_string) else {
                        return Ok(resp);
                    };
                    redirects += 1;
                    if redirects > self.pace.max_redirects {
                        return Err(SourceError::Other(format!("too many redirects from {}", redact_url(&req.url))));
                    }
                    let next = resolve_url(&req.url, &loc);
                    if site(&next) != first_site {
                        req.headers.retain(|(k, _)| !SECRET_HEADERS.contains(&k.to_ascii_lowercase().as_str()));
                    }
                    if resp.status == 303 || ((resp.status == 301 || resp.status == 302) && req.method != "GET" && req.method != "HEAD") {
                        req.method = "GET".into();
                        req.body.clear();
                        req.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                    }
                    req.url = next;
                }
                429 | 503 => {
                    let after = resp.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok());
                    let wait = after.map(Duration::from_secs).unwrap_or_else(|| self.backoff(attempt + 1));
                    if attempt >= self.pace.max_retries || wait > self.pace.max_inline_wait {
                        if resp.status == 429 {
                            return Err(SourceError::RateLimited { service: None, retry_after_s: wait.as_secs().max(1) });
                        }
                        return Err(SourceError::Http { status: resp.status, at: redact_url(&req.url) });
                    }
                    attempt += 1;
                    self.sleep(wait);
                }
                500 | 502 | 504 if attempt < self.pace.max_retries => {
                    attempt += 1;
                    self.sleep(self.backoff(attempt));
                }
                _ => return Ok(resp),
            }
        }
    }

    /// `send` for a file: follows redirects the same way, then streams the body into `dest` (see `Http::download`).
    /// Transient failures are left to the caller (the queue resumes with `Range`).
    pub fn download(&self, req: &HttpRequest, dest: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Fetched> {
        let mut req = req.clone();
        let first_site = site(&req.url);
        for _ in 0..=self.pace.max_redirects {
            if self.stop.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) {
                return Err(SourceError::Cancelled);
            }
            self.wait_turn(&req.url);
            let got = self.inner.download(&req, dest, stop, progress)?;
            match got.status {
                301 | 302 | 303 | 307 | 308 => {
                    let Some(loc) = got.header("location").map(str::to_string) else {
                        return Ok(got);
                    };
                    let next = resolve_url(&req.url, &loc);
                    if site(&next) != first_site {
                        req.headers.retain(|(k, _)| !SECRET_HEADERS.contains(&k.to_ascii_lowercase().as_str()));
                    }
                    req.url = next;
                }
                429 => {
                    let after = got.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(60);
                    return Err(SourceError::RateLimited { service: None, retry_after_s: after.max(1) });
                }
                _ => return Ok(got),
            }
        }
        Err(SourceError::Other(format!("too many redirects from {}", redact_url(&req.url))))
    }

    pub fn inner_kind(&self) -> &'static str {
        self.inner.kind()
    }

    fn backoff(&self, attempt: u32) -> Duration {
        if self.pace.max_inline_wait.is_zero() {
            return Duration::ZERO;
        }
        Duration::from_millis(500 * (1u64 << attempt.min(4)))
    }

    /// `send`, then fail on any non-2xx with a redacted error.
    pub fn ok(&self, req: &HttpRequest) -> Result<HttpResponse> {
        let r = self.send(req)?;
        if (200..300).contains(&r.status) {
            Ok(r)
        } else {
            Err(SourceError::Http { status: r.status, at: redact_url(&req.url) })
        }
    }
}

/// Copy a body to `out`, reporting progress and honouring `stop`. Returns bytes written.
pub fn copy_body(mut body: Box<dyn Read + Send>, out: &mut dyn Write, stop: &AtomicBool, mut progress: impl FnMut(u64)) -> Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(SourceError::Cancelled);
        }
        let k = body.read(&mut buf).map_err(|e| SourceError::Network(format!("download interrupted ({})", e.kind())))?;
        if k == 0 {
            return Ok(n);
        }
        out.write_all(&buf[..k])?;
        n += k as u64;
        progress(n);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fixtures.

#[derive(Clone)]
pub struct Canned {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Arc<Vec<u8>>,
}

impl Canned {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Canned {
        Canned { status, headers: Vec::new(), body: Arc::new(body.into()) }
    }

    pub fn json(v: &serde_json::Value) -> Canned {
        Canned::new(200, v.to_string().into_bytes()).header("Content-Type", "application/json")
    }

    pub fn redirect(to: &str) -> Canned {
        Canned::new(302, Vec::new()).header("Location", to)
    }

    pub fn header(mut self, k: &str, v: &str) -> Canned {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }
}

type Responder = Box<dyn Fn(&HttpRequest) -> Option<Canned> + Send + Sync>;

/// Canned responses. A route matches on method + a URL prefix (query included when the prefix has one); the first
/// matching route wins, so add specific ones first. Unmatched requests answer 599 so a test notices.
/// Byte ranges (`Range: bytes=N-`) are honoured for canned bodies, like a real file server.
#[derive(Default)]
pub struct FixtureHttp {
    routes: Mutex<Vec<(String, String, Responder)>>,
    log: Mutex<Vec<HttpRequest>>,
    /// Fail the body of matching downloads after this many bytes (to test resume), once.
    cut_after: Mutex<Option<(String, usize)>>,
}

impl FixtureHttp {
    pub fn new() -> FixtureHttp {
        FixtureHttp::default()
    }

    pub fn on(&self, method: &str, url_prefix: &str, canned: Canned) -> &Self {
        self.on_fn(method, url_prefix, move |_| Some(canned.clone()))
    }

    pub fn on_fn(&self, method: &str, url_prefix: &str, f: impl Fn(&HttpRequest) -> Option<Canned> + Send + Sync + 'static) -> &Self {
        self.routes.lock().unwrap().push((method.to_string(), url_prefix.to_string(), Box::new(f)));
        self
    }

    /// Put a route in front of the existing ones.
    pub fn on_first(&self, method: &str, url_prefix: &str, canned: Canned) -> &Self {
        self.routes.lock().unwrap().insert(0, (method.to_string(), url_prefix.to_string(), Box::new(move |_| Some(canned.clone()))));
        self
    }

    /// The next response body for a URL starting with `url_prefix` breaks after `bytes` bytes.
    pub fn cut_once(&self, url_prefix: &str, bytes: usize) {
        *self.cut_after.lock().unwrap() = Some((url_prefix.to_string(), bytes));
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
    }

    pub fn count(&self, url_prefix: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|r| r.url.starts_with(url_prefix)).count()
    }

    pub fn clear_log(&self) {
        self.log.lock().unwrap().clear();
    }
}

struct CutReader {
    data: std::io::Cursor<Vec<u8>>,
    left: usize,
}

impl Read for CutReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "cut"));
        }
        let n = buf.len().min(self.left);
        let k = self.data.read(&mut buf[..n])?;
        self.left -= k;
        if k == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "cut"));
        }
        Ok(k)
    }
}

impl Http for FixtureHttp {
    fn kind(&self) -> &'static str {
        "fixtures"
    }

    fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        self.log.lock().unwrap().push(req.clone());
        let canned = {
            let routes = self.routes.lock().unwrap();
            routes.iter().filter(|(m, p, _)| m == &req.method && req.url.starts_with(p.as_str())).find_map(|(_, _, f)| f(req))
        };
        let Some(c) = canned else {
            return Ok(HttpResponse { status: 599, headers: vec![], body: Box::new(std::io::Cursor::new(format!("no fixture for {} {}", req.method, redact_url(&req.url)).into_bytes())) });
        };
        let mut status = c.status;
        let mut headers = c.headers.clone();
        let mut body: Vec<u8> = c.body.as_ref().clone();
        if status == 200 {
            if let Some(from) = req.header_value("range").and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok()) {
                if from >= body.len() && from > 0 {
                    status = 416;
                    body.clear();
                } else {
                    let total = body.len();
                    body = body[from..].to_vec();
                    status = 206;
                    headers.push(("Content-Range".into(), format!("bytes {}-{}/{}", from, total - 1, total)));
                }
            }
            headers.push(("Accept-Ranges".into(), "bytes".into()));
        }
        headers.push(("Content-Length".into(), body.len().to_string()));
        let cut = {
            let mut c = self.cut_after.lock().unwrap();
            match c.as_ref() {
                Some((p, _)) if req.url.starts_with(p.as_str()) && status < 300 => c.take().map(|x| x.1),
                _ => None,
            }
        };
        let reader: Box<dyn Read + Send> = match cut {
            Some(n) => Box::new(CutReader { data: std::io::Cursor::new(body), left: n }),
            None => Box::new(std::io::Cursor::new(body)),
        };
        Ok(HttpResponse { status, headers, body: reader })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(origin("https://Popplers5.Bandcamp.com/download/x?y=1"), "https://popplers5.bandcamp.com");
        assert_eq!(site("https://popplers5.bandcamp.com/x"), "bandcamp.com");
        assert_eq!(site("https://bandcamp.com"), "bandcamp.com");
        assert_eq!(resolve_url("https://a.example/x/y?q=1", "/z"), "https://a.example/z");
        assert_eq!(resolve_url("https://a.example/x/y?q=1", "z"), "https://a.example/x/z");
        assert_eq!(resolve_url("https://a.example/x", "https://b.example/"), "https://b.example/");
        assert_eq!(resolve_url("https://a.example/x", "//c.example/p"), "https://c.example/p");
        assert_eq!(form_encode(&[("a b", "c&d"), ("e", "é")]), "a%20b=c%26d&e=%C3%A9");
        assert_eq!(pct_decode("a%20b+c"), "a b c");
    }

    #[test]
    fn redirects_drop_secrets_when_leaving_the_site() {
        let fx = Arc::new(FixtureHttp::new());
        fx.on("GET", "https://api.one.example/a", Canned::redirect("https://cdn.one.example/b"));
        fx.on("GET", "https://cdn.one.example/b", Canned::redirect("https://files.other.example/c"));
        fx.on("GET", "https://files.other.example/c", Canned::new(200, "ok"));
        let p = Polite::new(fx.clone(), Pace::none());
        let r = p.ok(&HttpRequest::get("https://api.one.example/a").header("Authorization", "OAuth SECRET").header("Cookie", "identity=SECRET")).unwrap();
        assert_eq!(r.text().unwrap(), "ok");
        let reqs = fx.requests();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[1].header_value("authorization").is_some(), "same site keeps the header");
        assert!(reqs[2].header_value("authorization").is_none());
        assert!(reqs[2].header_value("cookie").is_none());
    }

    #[test]
    fn rate_limit_is_retried_then_reported() {
        let fx = Arc::new(FixtureHttp::new());
        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n2 = n.clone();
        fx.on_fn("GET", "https://x.example/once", move |_| {
            if n2.fetch_add(1, Ordering::SeqCst) == 0 {
                Some(Canned::new(429, "").header("Retry-After", "0"))
            } else {
                Some(Canned::new(200, "fine"))
            }
        });
        fx.on("GET", "https://x.example/always", Canned::new(429, "").header("Retry-After", "120"));
        let p = Polite::new(fx.clone(), Pace::none());
        assert_eq!(p.ok(&HttpRequest::get("https://x.example/once")).unwrap().text().unwrap(), "fine");
        match p.ok(&HttpRequest::get("https://x.example/always")) {
            Err(SourceError::RateLimited { retry_after_s: 120, .. }) => {}
            other => panic!("expected rate limit, got {:?}", other.map(|r| r.status)),
        }
        assert_eq!(fx.count("https://x.example/always"), 1, "a long Retry-After is not hammered");
    }

    #[test]
    fn fixture_ranges() {
        let fx = FixtureHttp::new();
        fx.on("GET", "https://f.example/file", Canned::new(200, "0123456789"));
        let r = fx.send(&HttpRequest::get("https://f.example/file").header("Range", "bytes=4-")).unwrap();
        assert_eq!(r.status, 206);
        assert_eq!(r.text().unwrap(), "456789");
    }
}
