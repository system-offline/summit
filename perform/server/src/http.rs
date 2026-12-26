//! The phone sync API over HTTP: the Python service's paths and payloads (perform/NATIVE.md).
//!
//! Two listeners share one handler:
//! - the Wi-Fi listener (`lan = true`): only the allowlisted paths, only for paired devices (`lan.rs`); edits from
//!   it count as a device's;
//! - the localhost listener (`lan = false`): what `tailscale serve` forwards to. Paths that are only for this Mac
//!   (device sync status) refuse relayed requests, as the Python service did.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use summit_core::compat;

use crate::media::Q;
use crate::phone::{self, Ids};
use crate::{lan, vectors, ApiError, Inner};

pub struct Ctx {
    pub inner: Arc<Inner>,
    pub lan: bool,
}

pub enum Resp {
    Json(u16, Value),
    File { path: PathBuf, mime: String, extra: Vec<(&'static str, String)> },
}

fn ok(v: Value) -> Result<Resp, ApiError> {
    Ok(Resp::Json(200, v))
}

/// Bind `addr` and serve on `rt` until the returned sender fires (or is dropped).
pub fn serve(
    rt: &tokio::runtime::Runtime,
    inner: Arc<Inner>,
    addr: SocketAddr,
    lan: bool,
) -> std::io::Result<(SocketAddr, tokio::sync::oneshot::Sender<()>)> {
    let l = std::net::TcpListener::bind(addr)?;
    l.set_nonblocking(true)?;
    let local = l.local_addr()?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = Router::new().fallback(handle).with_state(Arc::new(Ctx { inner, lan }));
    rt.spawn(async move {
        let Ok(l) = tokio::net::TcpListener::from_std(l) else { return };
        let _ = axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Ok((local, tx))
}

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HeaderMap,
    pub body: Value,
    pub lan: bool,
    pub relayed: bool,
    pub token: String,
}

impl Req {
    pub fn q(&self, k: &str) -> Option<&str> {
        self.query.get(k).map(String::as_str)
    }
    /// Only this Mac (not a relay such as `tailscale serve`, not the Wi-Fi listener unless `lan_ok`).
    pub fn local_only(&self, lan_ok: bool) -> Result<(), ApiError> {
        if (self.lan && !lan_ok) || (!self.lan && self.relayed) {
            return Err(ApiError::new(403, "Device sync is only available in the Summit app on this Mac."));
        }
        Ok(())
    }
}

const RELAYED: &[&str] = &["x-forwarded-for", "x-forwarded-host", "forwarded", "tailscale-user-login", "tailscale-funnel-request"];

async fn handle(State(ctx): State<Arc<Ctx>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let method = parts.method.as_str().to_string();
    let path = parts.uri.path().to_string();
    let query: HashMap<String, String> =
        parts.uri.query().and_then(|q| serde_urlencoded::from_str::<Vec<(String, String)>>(q).ok()).unwrap_or_default().into_iter().collect();
    let token = parts
        .headers
        .get("x-summit-token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| query.get("t").cloned())
        .unwrap_or_default();
    let gzip = parts.headers.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("gzip"));
    let range = parts.headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(str::to_string);
    let head = parts.method == Method::HEAD;
    // A web page open on this Mac can send requests to the local port, which has no login. No Summit client is a page.
    let page = parts.headers.contains_key(header::ORIGIN)
        || parts.headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes() != b"none");
    if page && !head && parts.method != Method::GET {
        return json_response(403, &json!({"detail": "not available to web pages"}), false, &path);
    }

    if ctx.lan {
        if !lan::allowed(&method, &path) {
            return json_response(403, &json!({"detail": "not available over Wi-Fi"}), false, &path);
        }
        let open = lan::OPEN.contains(&path.as_str());
        let inner = ctx.inner.clone();
        let t = token.clone();
        let paired = tokio::task::spawn_blocking(move || inner.pairing.check(&t)).await.unwrap_or(false);
        if !open && !paired {
            let detail = if ctx.inner.pairing.enabled() {
                "pair this device in Settings › Wi-Fi sync on the Mac"
            } else {
                "Wi-Fi sync is off on the Mac"
            };
            return json_response(if ctx.inner.pairing.enabled() { 401 } else { 403 }, &json!({"detail": detail}), false, &path);
        }
    }
    let bytes = match axum::body::to_bytes(body, 16 << 20).await {
        Ok(b) => b,
        Err(_) => return json_response(413, &json!({"detail": "request too large"}), false, &path),
    };
    let body: Value = if bytes.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => return json_response(422, &json!({"detail": format!("invalid JSON: {e}")}), false, &path),
        }
    };
    let relayed = !peer.ip().is_loopback() || RELAYED.iter().any(|h| parts.headers.contains_key(*h));
    let r = Req { method: if head { "GET".into() } else { method }, path: path.clone(), query, headers: parts.headers, body, lan: ctx.lan, relayed, token };
    let inner = ctx.inner.clone();
    let res = tokio::task::spawn_blocking(move || route(&inner, &r)).await.unwrap_or_else(|e| Err(ApiError::new(500, e.to_string())));
    match res {
        Ok(Resp::Json(status, v)) => json_response(status, &v, gzip, &path),
        Ok(Resp::File { path: p, mime, extra }) => file_response(&p, &mime, range.as_deref(), head, &extra).await,
        Err(e) => json_response(e.status, &json!({"detail": e.detail}), false, &path),
    }
}

fn json_response(status: u16, v: &Value, gzip: bool, path: &str) -> Response {
    let body = serde_json::to_vec(v).unwrap_or_default();
    let mut b = Response::builder().status(status).header(header::CONTENT_TYPE, "application/json");
    // JSON over /api/ is compressed (the library is ~1.3 MB, for the phone over cellular); audio never is.
    if gzip && path.starts_with("/api/") && body.len() >= 2048 {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
        if e.write_all(&body).is_ok() {
            if let Ok(z) = e.finish() {
                b = b.header(header::CONTENT_ENCODING, "gzip").header(header::VARY, "Accept-Encoding");
                return b.body(Body::from(z)).unwrap();
            }
        }
    }
    b.body(Body::from(body)).unwrap()
}

/// A file with Range support (the phone's player seeks and resumes by range).
async fn file_response(path: &Path, mime: &str, range: Option<&str>, head: bool, extra: &[(&'static str, String)]) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let Ok(mut f) = tokio::fs::File::open(path).await else {
        return json_response(404, &json!({"detail": "Not Found"}), false, "");
    };
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mut start = 0u64;
    let mut end = len.saturating_sub(1);
    let mut status = StatusCode::OK;
    if let Some(r) = range.and_then(|r| r.strip_prefix("bytes=")) {
        let r = r.split(',').next().unwrap_or("").trim();
        let (a, b) = r.split_once('-').unwrap_or((r, ""));
        let parsed = match (a.trim().parse::<u64>().ok(), b.trim().parse::<u64>().ok()) {
            (Some(a), Some(b)) => Some((a, b.min(len.saturating_sub(1)))),
            (Some(a), None) => Some((a, len.saturating_sub(1))),
            (None, Some(n)) => Some((len.saturating_sub(n), len.saturating_sub(1))),
            _ => None,
        };
        match parsed {
            Some((a, b)) if a < len && a <= b => {
                start = a;
                end = b;
                status = StatusCode::PARTIAL_CONTENT;
            }
            _ => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                    .body(Body::empty())
                    .unwrap()
            }
        }
    }
    let n = if len == 0 { 0 } else { end - start + 1 };
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, n);
    if status == StatusCode::PARTIAL_CONTENT {
        b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    for (k, v) in extra {
        if let Ok(v) = HeaderValue::from_str(v) {
            b = b.header(*k, v);
        }
    }
    if head || n == 0 {
        return b.body(Body::empty()).unwrap();
    }
    if f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return json_response(500, &json!({"detail": "seek failed"}), false, "");
    }
    let stream = tokio_util::io::ReaderStream::with_capacity(f.take(n), 256 * 1024);
    b.body(Body::from_stream(stream)).unwrap()
}

// ------------------------------------------------------------------------------------------------ routes

fn id_seg(s: &str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::new(422, "not an id"))
}

fn body_obj(v: &Value) -> serde_json::Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn ids(inner: &Inner) -> Result<Ids, ApiError> {
    Ok(inner.db.read(Ids::load)?)
}

pub fn route(inner: &Arc<Inner>, r: &Req) -> Result<Resp, ApiError> {
    let segs: Vec<&str> = r.path.trim_matches('/').split('/').collect();
    let m = r.method.as_str();
    match (m, segs.as_slice()) {
        ("GET", ["api", "version"]) => ok(json!({"version": inner.cfg.read().unwrap().version})),
        ("GET", ["api", "library"]) => {
            let v = inner.db.read(|c| {
                let ids = Ids::load(c)?;
                phone::library(c, &ids)
            })?;
            ok(v)
        }
        ("GET", ["api", "playlists"]) => ok(json!(inner.db.read(|c| phone::playlists(c, &Ids::load(c)?))?)),
        ("POST", ["api", "playlists"]) => {
            let ids0 = ids(inner)?;
            let mut p = body_obj(&r.body);
            if !p.contains_key("name") || !p.contains_key("ids") {
                return Err(ApiError::new(422, "name and ids are required"));
            }
            p.insert("folder".into(), ids0.folder_in(p.get("folder"))?);
            if r.lan && p.get("data").is_some_and(|d| d.get("rekordbox").is_some()) {
                p.remove("data");
            }
            let v = inner.db.write(|c| compat::create_playlist(c, &Value::Object(p)))?;
            let core = v["id"].as_i64().unwrap_or(0);
            let ids1 = ids(inner)?;
            ok(json!({"id": ids1.playlist_out(core), "version": v["version"]}))
        }
        ("PUT", ["api", "playlists", id]) => {
            let ids0 = ids(inner)?;
            let core = ids0.playlist_in(id_seg(id)?).ok_or_else(|| ApiError::new(404, "no such playlist"))?;
            let mut p = body_obj(&r.body);
            if p.get("folder").is_some_and(|f| !f.is_null()) {
                p.insert("folder".into(), ids0.folder_in(p.get("folder"))?);
                if p["folder"] == json!(0) {
                    // the top level: the core takes 0 as "move to the root"
                }
            }
            if r.lan && p.get("data").is_some_and(|d| d.get("rekordbox").is_some()) {
                p.remove("data");
            }
            let v = inner.db.write(|c| compat::update_playlist(c, core, &Value::Object(p)))?;
            if v.get("conflict").and_then(Value::as_bool) == Some(true) {
                return Ok(Resp::Json(409, json!({"conflict": true, "playlist": phone::playlist(&ids0, &v["playlist"])})));
            }
            ok(phone::playlist(&ids0, &v))
        }
        ("DELETE", ["api", "playlists", id]) => {
            let core = ids(inner)?.playlist_in(id_seg(id)?).ok_or_else(|| ApiError::new(404, "no such playlist"))?;
            ok(inner.db.write(|c| compat::delete_playlist(c, core))?)
        }
        ("GET", ["api", "folders"]) => ok(json!(inner.db.read(|c| phone::folders(c, &Ids::load(c)?))?)),
        ("POST", ["api", "folders"]) => {
            let ids0 = ids(inner)?;
            let mut p = body_obj(&r.body);
            if !p.contains_key("name") {
                return Err(ApiError::new(422, "name is required"));
            }
            p.insert("parent".into(), ids0.folder_in(p.get("parent"))?);
            let v = inner.db.write(|c| compat::create_folder(c, &Value::Object(p)))?;
            let ids1 = ids(inner)?;
            ok(phone::folder(&ids1, &v))
        }
        ("PUT", ["api", "folders", id]) => {
            let ids0 = ids(inner)?;
            let core = ids0.folder_in(Some(&json!(id_seg(id)?)))?.as_i64().unwrap_or(0);
            if core == 0 {
                return Err(ApiError::new(404, "no such folder"));
            }
            let mut p = body_obj(&r.body);
            if p.get("parent").is_some_and(|f| !f.is_null()) {
                p.insert("parent".into(), ids0.folder_in(p.get("parent"))?);
            }
            let v = inner.db.write(|c| compat::update_folder(c, core, &Value::Object(p)))?;
            ok(phone::folder(&ids0, &v))
        }
        ("DELETE", ["api", "folders", id]) => {
            let core = ids(inner)?.folder_in(Some(&json!(id_seg(id)?)))?.as_i64().unwrap_or(0);
            if core == 0 {
                return Err(ApiError::new(404, "no such folder"));
            }
            ok(inner.db.write(|c| compat::delete_folder(c, core))?)
        }
        ("POST", ["api", "likes"]) => {
            if r.body.get("id").is_none() || r.body.get("liked").is_none() {
                return Err(ApiError::new(422, "id and liked are required"));
            }
            ok(inner.db.write(|c| compat::like(c, &r.body))?)
        }
        ("POST", ["api", "plays"]) => {
            let mut p = body_obj(&r.body);
            p.entry("client").or_insert(json!("desktop"));
            ok(inner.db.write(|c| compat::play(c, &Value::Object(p)))?)
        }
        ("GET", ["stream", id]) => {
            let t = inner.db.read(|c| phone::track_file(c, id))?.ok_or_else(|| ApiError::new(404, "Not Found"))?;
            let (path, mime) =
                inner.media.stream_file(&t, Q::parse(r.q("q").unwrap_or("high"))).map_err(|e| ApiError::new(500, format!("transcode failed: {e}")))?;
            Ok(Resp::File { path, mime: mime.into(), extra: vec![] })
        }
        ("GET", ["audio", id]) => {
            let t = inner.db.read(|c| phone::track_file(c, id))?.ok_or_else(|| ApiError::new(404, "Not Found"))?;
            Ok(Resp::File { path: PathBuf::from(&t.path), mime: crate::media::mime(&t.format).into(), extra: vec![] })
        }
        ("GET", ["art", id]) => {
            let t = inner.db.read(|c| phone::track_file(c, id))?.ok_or_else(|| ApiError::new(404, "Not Found"))?;
            let s = r.q("s").and_then(|s| s.parse::<i64>().ok()).unwrap_or(256).clamp(16, 1024) as u32;
            let path = inner.media.art_file(&t, s).ok_or_else(|| ApiError::new(404, "Not Found"))?;
            Ok(Resp::File { path, mime: "image/jpeg".into(), extra: vec![("cache-control", "public, max-age=604800".into())] })
        }
        ("POST", ["api", "prefetch"]) => {
            let want: Vec<String> =
                r.body["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).take(20).collect()).unwrap_or_default();
            let q = Q::parse(r.body["q"].as_str().unwrap_or("high"));
            let ts = inner.db.read(|c| Ok(want.iter().filter_map(|u| phone::track_file(c, u).ok().flatten()).collect::<Vec<_>>()))?;
            inner.media.prefetch(ts, q);
            ok(json!({"ok": true}))
        }
        ("GET", ["api", "offline"]) => {
            let budget = r.q("budget_mb").and_then(|s| s.parse::<i64>().ok()).unwrap_or(crate::media::OFFLINE_MB).clamp(256, 65536);
            let tracks = inner.db.read(phone::track_files)?;
            ok(inner.media.offline_set(&tracks, budget))
        }
        ("GET", ["api", "search"]) => {
            let q = r.q("q").ok_or_else(|| ApiError::new(422, "q is required"))?;
            ok(similar(inner, "search", &json!({"q": q, "n": r.q("n").and_then(|s| s.parse::<i64>().ok()), "mode": r.q("mode"), "as": r.q("as")}))?)
        }
        ("GET", ["api", "neighbors"]) => {
            let i = r.q("i").and_then(|s| s.parse::<i64>().ok());
            if i.is_none() && r.q("id").is_none() {
                return Err(ApiError::new(422, "i or id is required"));
            }
            let k = r.q("k").and_then(|s| s.parse::<i64>().ok());
            ok(similar(inner, "neighbors", &json!({"i": i, "id": r.q("id"), "k": k, "space": r.q("space"), "as": r.q("as")}))?)
        }
        ("POST", ["api", "suggest"]) => ok(similar(inner, "suggest", &r.body)?),
        ("POST", ["api", "discover"]) => ok(similar(inner, "discover", &r.body)?),
        ("GET", ["api", "extplaylists"]) => ok(ext_playlists(inner)?),
        ("GET", ["api", "lan", "hello"]) => {
            ok(json!({"summit": true, "name": inner.mac_name, "version": inner.cfg.read().unwrap().version}))
        }
        ("POST", ["api", "lan", "pair"]) => {
            let code = r.body.get("code").and_then(|c| c.as_str().map(str::to_string).or_else(|| c.as_i64().map(|i| i.to_string())));
            let Some(code) = code else { return Err(ApiError::new(422, "code is required")) };
            let name = r.body.get("name").and_then(Value::as_str).unwrap_or("device");
            match inner.pairing.pair(&code, name) {
                Some(token) => ok(json!({"token": token, "name": inner.mac_name})),
                None => Err(ApiError::new(403, "Wrong code (see Settings › Wi-Fi sync on the Mac)")),
            }
        }
        ("GET", ["api", "app", "version"]) => {
            let a = apk_info(&inner.cfg.read().unwrap().apk_dirs);
            ok(match a {
                Some(a) => json!({"versionCode": a.code, "versionName": a.name, "bytes": a.bytes, "built": a.built, "profile": a.dm.is_some()}),
                None => json!({"versionCode": 0}),
            })
        }
        ("GET", ["api", "app", "apk"]) => {
            let a = apk_info(&inner.cfg.read().unwrap().apk_dirs).ok_or_else(|| ApiError::new(404, "no Android build on this Mac"))?;
            Ok(Resp::File {
                path: a.file,
                mime: "application/vnd.android.package-archive".into(),
                extra: vec![("content-disposition", "attachment; filename=\"summit.apk\"".into())],
            })
        }
        ("GET", ["api", "app", "profile"]) => {
            let a = apk_info(&inner.cfg.read().unwrap().apk_dirs).and_then(|a| a.dm).ok_or_else(|| ApiError::new(404, "no compile profile"))?;
            Ok(Resp::File { path: a, mime: "application/octet-stream".into(), extra: vec![("content-disposition", "attachment; filename=\"summit.dm\"".into())] })
        }
        (_, ["api", "card", ..]) => crate::devsync::http(inner, r, &segs),
        _ => Err(ApiError::new(404, "Not Found")),
    }
}

// ------------------------------------------------------------------------------------------------ similar tracks

fn names(c: &rusqlite::Connection) -> summit_core::Result<Vec<String>> {
    Ok(c.prepare_cached(
        "SELECT COALESCE(t.artist, '') || ' ' || COALESCE(t.title, '') FROM tracks t JOIN files f ON f.id = t.file_id
         WHERE t.hidden = 0 AND f.status = 'ok' ORDER BY t.id",
    )?
    .query_map([], |r| r.get::<_, String>(0))?
    .collect::<rusqlite::Result<_>>()?)
}

/// search {q, n, mode}, neighbors {i, k, space}, suggest {ids, k, space}, discover {space, n, exclude}: indices
/// into the library order.
/// A device's library can be older than this one, and its positions then name other tracks: it asks by `id` and, with
/// `as=ids`, gets track ids back instead of positions.
pub fn similar(inner: &Inner, kind: &str, p: &Value) -> Result<Value, ApiError> {
    let by_id = p["as"].as_str() == Some("ids");
    let space = p.get("space").and_then(Value::as_str).unwrap_or(match kind {
        "discover" => vectors::DEFAULT_SPACE,
        _ => "combined",
    });
    inner
        .db
        .read(|c| {
            let order = phone::order(c)?;
            let listed = |rows: Vec<usize>| if by_id { json!(rows.iter().map(|&r| &order[r].1).collect::<Vec<_>>()) } else { json!(rows) };
            let hit = |k: usize, score: f32| if by_id { json!({"i": k, "id": order[k].1, "score": score}) } else { json!({"i": k, "score": score}) };
            Ok(match kind {
                "search" => {
                    let q = p["q"].as_str().unwrap_or("").trim().to_lowercase();
                    let n = p["n"].as_i64().unwrap_or(60).clamp(1, 2000) as usize;
                    let mode = p["mode"].as_str().unwrap_or("both");
                    if q.is_empty() || order.is_empty() {
                        return Ok(json!([]));
                    }
                    let hits: Vec<usize> =
                        names(c)?.iter().enumerate().filter(|(_, s)| s.to_lowercase().contains(&q)).map(|(k, _)| k).collect();
                    let enc = inner.text.read().unwrap().clone();
                    let qv = if mode == "name" { None } else { enc.and_then(|e| e.embed(&q)) };
                    let Some(mut qv) = qv else {
                        return Ok(json!(hits.iter().take(n).map(|&k| hit(k, 1.0)).collect::<Vec<_>>()));
                    };
                    let m = inner.spaces.get(c, &order, "clap")?;
                    if qv.len() != m.dim {
                        return Ok(json!(hits.iter().take(n).map(|&k| hit(k, 1.0)).collect::<Vec<_>>()));
                    }
                    let norm = qv.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
                    qv.iter_mut().for_each(|x| *x /= norm);
                    let mut sims = m.sims(&qv);
                    if mode != "vibe" {
                        for &h in &hits {
                            sims[h] += 1.0;
                        }
                    }
                    let mut idx: Vec<usize> = (0..sims.len()).collect();
                    idx.sort_by(|a, b| sims[*b].partial_cmp(&sims[*a]).unwrap_or(std::cmp::Ordering::Equal));
                    idx.truncate(n);
                    let (hi, lo) = (sims[idx[0]], sims[*idx.last().unwrap()]);
                    json!(idx
                        .iter()
                        .map(|&k| hit(k, (((sims[k] - lo) / (hi - lo).max(1e-6)) * 1000.0).round() / 1000.0))
                        .collect::<Vec<_>>())
                }
                "neighbors" => {
                    let m = inner.spaces.get(c, &order, space)?;
                    let i = match p["id"].as_str() {
                        Some(id) => order.iter().position(|(_, u)| u == id).map_or(-1, |x| x as i64),
                        None => p["i"].as_i64().unwrap_or(-1),
                    };
                    if i < 0 || i as usize >= m.n {
                        return Err(summit_core::Error::Msg("404: no such track".into()));
                    }
                    listed(vectors::neighbors(&m, i as usize, p["k"].as_i64().unwrap_or(10).max(0) as usize))
                }
                "suggest" => {
                    let m = inner.spaces.get(c, &order, space)?;
                    let pos: HashMap<&str, usize> = order.iter().enumerate().map(|(i, (_, u))| (u.as_str(), i)).collect();
                    let rows: Vec<usize> =
                        p["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().and_then(|u| pos.get(u).copied())).collect()).unwrap_or_default();
                    listed(vectors::suggest(&m, &rows, p["k"].as_i64().unwrap_or(20).max(0) as usize))
                }
                "discover" => {
                    let m = inner.spaces.get(c, &order, space)?;
                    let ex: Vec<usize> =
                        p["exclude"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64().map(|x| x as usize)).collect()).unwrap_or_default();
                    vectors::discover(c, &order, &m, space, p["n"].as_u64().unwrap_or(20) as usize, &ex)?
                }
                _ => return Err(summit_core::Error::Msg(format!("404: unknown {kind}"))),
            })
        })
        .map_err(ApiError::from)
}

// ------------------------------------------------------------------------------------------------ other sources

/// The Music app's playlists for the phone (read-only, filed in an "iTunes" folder, negative ids). rekordbox's
/// came here too until rekordbox became export-only (2026-12-18).
pub fn ext_playlists(inner: &Inner) -> Result<Value, ApiError> {
    let music = inner.music.read().unwrap().clone();
    let by_key = uid_by_path_key(inner)?;
    let pls: Vec<Value> = music
        .iter()
        .enumerate()
        .map(|(k, (parts, paths))| {
            let mut ids: Vec<&String> = vec![];
            for p in paths {
                if let Some(u) = by_key.get(&summit_core::media::path_key(p)) {
                    if !ids.contains(&u) {
                        ids.push(u);
                    }
                }
            }
            json!({"id": -(k as i64) - 1, "name": parts.join(" › "), "kind": "card", "ids": ids, "version": 0, "folder": -2, "source": "itunes"})
        })
        .collect();
    Ok(json!({"playlists": pls, "folders": [{"id": -2, "name": "iTunes"}]}))
}

fn uid_by_path_key(inner: &Inner) -> Result<HashMap<String, String>, ApiError> {
    Ok(inner.db.read(|c| {
        Ok(c.prepare("SELECT f.path_key, t.uid FROM files f JOIN tracks t ON t.id = f.track_id WHERE f.status = 'ok' AND t.hidden = 0")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    })?)
}

/// The app hands over the Music app's playlists: [{parts: [folder…, name], paths: [file…]}] (read through
/// ITLibrary, read-only). The phone gets them as Summit track uids (files Summit has); device sync uses the files.
pub fn set_music_playlists(inner: &Inner, lists: &[Value]) -> Result<usize, ApiError> {
    let mut out = vec![];
    for l in lists {
        let parts: Vec<String> = l["parts"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if parts.is_empty() {
            continue;
        }
        let paths: Vec<String> = l["paths"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
        out.push((parts, paths));
    }
    let n = out.len();
    *inner.music.write().unwrap() = out;
    Ok(n)
}

pub struct Apk {
    pub code: i64,
    pub name: String,
    pub bytes: u64,
    pub built: f64,
    pub file: PathBuf,
    pub dm: Option<PathBuf>,
}

/// The newest Android build on this Mac (release or debug, higher versionCode wins), from the build's metadata.
pub fn apk_info(dirs: &[PathBuf]) -> Option<Apk> {
    let mut best: Option<Apk> = None;
    for d in dirs {
        let Ok(meta) = std::fs::read(d.join("output-metadata.json")) else { continue };
        let Ok(meta) = serde_json::from_slice::<Value>(&meta) else { continue };
        let e = &meta["elements"][0];
        let Some(out) = e["outputFile"].as_str() else { continue };
        let f = d.join(out);
        let Ok(md) = std::fs::metadata(&f) else { continue };
        let dm = meta["baselineProfiles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["minApi"].as_i64().unwrap_or(0) >= 31)
            .flat_map(|p| p["baselineProfiles"].as_array().cloned().unwrap_or_default())
            .filter_map(|p| p.as_str().map(|s| d.join(s)))
            .next()
            .filter(|p| p.exists());
        let a = Apk {
            code: e["versionCode"].as_i64().unwrap_or(0),
            name: e["versionName"].as_str().unwrap_or("").to_string(),
            bytes: md.len(),
            built: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0),
            file: f,
            dm,
        };
        if best.as_ref().is_none_or(|b| a.code > b.code) {
            best = Some(a);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three songs a, b, c (b sounds like a), with "gone" hidden before them all: a device with an older library counts
    /// it, so its positions are off by one. Asking and answering by id must not care.
    #[test]
    fn devices_ask_and_are_answered_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = summit_core::Db::open(dir.path().join("core.db")).unwrap();
        db.write(|t| {
            for (i, (uid, hidden, v)) in [("gone", 1, [1f32, 0.0]), ("a", 0, [1.0, 0.0]), ("b", 0, [0.9, 0.1]), ("c", 0, [0.0, 1.0])].iter().enumerate() {
                let id = i as i64 + 1;
                t.execute("INSERT INTO files (id, path, path_key, size, mtime_ns, first_seen_at, last_seen_at) VALUES (?1, ?2, ?2, 1, 0, 0, 0)", (id, format!("/x/{uid}.wav")))?;
                t.execute("INSERT INTO tracks (id, uid, file_id, title, hidden, added_at, updated_at) VALUES (?1, ?2, ?1, ?2, ?3, 0, 0)", (id, uid, hidden))?;
                let vec: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
                t.execute("INSERT INTO embeddings (track_id, kind, dim, vec, updated_at) VALUES (?1, 'clap', 2, ?2, 0)", (id, vec))?;
            }
            Ok(())
        })
        .unwrap();
        let mut cfg = crate::Config::new(dir.path().join("data"));
        cfg.sync_dir = dir.path().join("sync");
        let s = crate::Server::new(Arc::new(db), cfg);
        let ask = |kind: &str, p: Value| similar(&s.inner, kind, &p).unwrap();
        // the position (2 on the device, 1 here) is only there for a Mac that doesn't know `id`
        assert_eq!(ask("neighbors", json!({"i": 2, "id": "b", "k": 2, "space": "clap", "as": "ids"})), json!(["a", "c"]));
        assert_eq!(ask("suggest", json!({"ids": ["b"], "k": 1, "space": "clap", "as": "ids"})), json!(["a"]));
        assert_eq!(ask("search", json!({"q": "c", "n": 5, "mode": "name", "as": "ids"})), json!([{"i": 2, "id": "c", "score": 1.0}]));
        assert!(similar(&s.inner, "neighbors", &json!({"id": "gone", "as": "ids"})).is_err());
        // an app that asks the old way gets the old answer
        assert_eq!(ask("neighbors", json!({"i": 1, "k": 2, "space": "clap"})), json!([0, 2]));
        assert_eq!(ask("suggest", json!({"ids": ["b"], "k": 1, "space": "clap"})), json!([0]));
        assert_eq!(ask("search", json!({"q": "c", "n": 5, "mode": "name"})), json!([{"i": 2, "score": 1.0}]));
    }
}
