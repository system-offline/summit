//! JSON methods for the app (`sc_call "sources.*"` through perform_ffi). Replies never contain a secret.
//!
//! Accounts
//! - `sources.status` → accounts (stored state, no network), folders, queue counts, refresh status, where secrets
//!   live, which transport is in use.
//! - `sources.accounts {verify?}` → `[Account]`; `verify: true` asks each service (slow).
//! - `sources.auth.configure {service: "soundcloud", client_id, client_secret, redirect_uri?}` → Account
//! - `sources.auth.begin {service}` → soundcloud: `{authorize_url, redirect_uri, callback_scheme}`;
//!   bandcamp: `{login_url, cookie_domain, done_cookie}` (show the page in a web view, then `auth.set_cookies`).
//! - `sources.auth.complete {service: "soundcloud", callback_url}` → Account
//! - `sources.auth.set_cookies {service: "bandcamp", cookies: [{name, value, domain, path, expires?}]}` → Account
//! - `sources.auth.sign_out {service, forget_app?}`
//!
//! Reading
//! - `sources.collections {service?, fetch?}` → `[Collection]` (`fetch: true` asks the services)
//! - `sources.collections.select {id, selected}`
//! - `sources.refresh {collections?, wait?}` → RefreshStatus `{running, current, done, total, errors: [{collection,
//!   code, message}]}` (reads the followed lists; background unless `wait`)
//! - `sources.tracks {collection?, service?, include_hidden?}` → `[TrackRow]` (RemoteTrack + hidden, job_state,
//!   match_key)
//! - `sources.tracks.hide {ids, hidden}`
//!
//! Downloading
//! - `sources.download {ids, force?}` → `[Job]` (idempotent)
//! - `sources.jobs {states?}` → `[Job]`; `sources.jobs.get {id}` → Job
//! - `sources.jobs.cancel {ids}`, `sources.jobs.retry {ids}`, `sources.jobs.opened {id}`,
//!   `sources.jobs.mark_imported {ids}`, `sources.jobs.remove {ids, delete_files?}` → `{removed}`
//! - `sources.inbox` → `{folder, files: [InboxFile]}`; `sources.inbox.scan` → `{claimed}`;
//!   `sources.inbox.assign {path, job_id}` → Job
//! - `sources.folders` → Folders; `sources.folders.set {staging?, inbox?, also_watch?}` → Folders
//! - `sources.settings` → `{bandcamp_format, bandcamp_formats}`; `sources.settings.set {bandcamp_format}`
//!
//! Finding
//! - `sources.find {track_id | query: FindQuery, stores?}` → `{query, matches, links: [{service, url}], errors:
//!   [{service, code, message}]}`
//! - `sources.save_for_purchase {match: StoreMatch}` → CartOutcome (only on the user's click)
//! - `sources.match_key {artist, title, mix_name?}` → `{key}`; `sources.clean_title {title, uploader?}`
//!
//! Errors come back as `"<code>: <plain words>"` (`SourceError::code`): `needs_setup`, `not_connected`,
//! `auth_expired`, `browser_check`, `rate_limited`, `network`, `service_changed`, `not_available`, …

use serde_json::{json, Value};

use crate::error::{Result, SourceError};
use crate::hub::Hub;
use crate::matching;
use crate::model::*;
use crate::secrets::Cookie;

pub const METHODS: &[&str] = &[
    "sources.methods",
    "sources.status",
    "sources.accounts",
    "sources.auth.configure",
    "sources.auth.begin",
    "sources.auth.complete",
    "sources.auth.set_cookies",
    "sources.auth.sign_out",
    "sources.collections",
    "sources.collections.select",
    "sources.refresh",
    "sources.tracks",
    "sources.tracks.hide",
    "sources.download",
    "sources.jobs",
    "sources.jobs.get",
    "sources.jobs.cancel",
    "sources.jobs.retry",
    "sources.jobs.opened",
    "sources.jobs.mark_imported",
    "sources.jobs.remove",
    "sources.inbox",
    "sources.inbox.scan",
    "sources.inbox.assign",
    "sources.folders",
    "sources.folders.set",
    "sources.settings",
    "sources.settings.set",
    "sources.find",
    "sources.save_for_purchase",
    "sources.match_key",
    "sources.clean_title",
];

pub fn handles(method: &str) -> bool {
    method.starts_with("sources.")
}

fn text<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

fn need<'a>(p: &'a Value, k: &str) -> Result<&'a str> {
    text(p, k).ok_or_else(|| SourceError::Other(format!("{k} required")))
}

fn flag(p: &Value, k: &str) -> bool {
    p.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn strings(p: &Value, k: &str) -> Option<Vec<String>> {
    p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
}

fn ids(p: &Value) -> Result<Vec<String>> {
    strings(p, "ids").or_else(|| text(p, "id").map(|i| vec![i.to_string()])).ok_or_else(|| SourceError::Other("ids required".into()))
}

fn service(p: &Value) -> Result<Service> {
    let s = need(p, "service")?;
    Service::parse(s).ok_or_else(|| SourceError::Other(format!("unknown service {s}")))
}

fn to<T: serde::Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| SourceError::Other(e.to_string()))
}

/// `{"ok": …}` or `{"error": "<code>: <message>"}` as JSON text.
pub fn call_json(hub: &Hub, method: &str, params: &str) -> String {
    let p: Value = serde_json::from_str(params).unwrap_or_else(|_| json!({}));
    match call(hub, method, &p) {
        Ok(v) => json!({ "ok": v }).to_string(),
        Err(e) => json!({ "error": format!("{}: {}", e.code(), e) }).to_string(),
    }
}

pub fn call(hub: &Hub, method: &str, p: &Value) -> Result<Value> {
    match method {
        "sources.methods" => to(METHODS),
        "sources.status" => {
            let jobs = hub.jobs();
            let count = |s: JobState| jobs.iter().filter(|j| j.state == s).count();
            Ok(json!({
                "accounts": hub.accounts(false),
                "folders": hub.folders(),
                "refresh": hub.refresh_status(),
                "jobs": { "queued": count(JobState::Queued), "running": count(JobState::Running), "needs_you": count(JobState::NeedsYou), "done": count(JobState::Done),
                    "imported": count(JobState::Imported), "failed": count(JobState::Failed), "cancelled": count(JobState::Cancelled) },
                "inbox_files": hub.inbox_files().len(),
                "secrets": hub.secrets_kind(),
                "transport": hub.transport_kind(),
                "worker_running": hub.worker_running(),
            }))
        }
        "sources.accounts" => to(hub.accounts(flag(p, "verify"))),
        "sources.auth.configure" => match service(p)? {
            Service::Soundcloud => to(hub.soundcloud().configure(need(p, "client_id")?, need(p, "client_secret")?, text(p, "redirect_uri"))?),
            s => Err(SourceError::Unsupported(format!("{} needs no setup", s.display()))),
        },
        "sources.auth.begin" => match service(p)? {
            Service::Soundcloud => to(hub.soundcloud().begin()?),
            Service::Bandcamp => Ok(json!({ "login_url": "https://bandcamp.com/login", "cookie_domain": "bandcamp.com", "done_cookie": "identity" })),
            Service::Beatport => Err(SourceError::Unsupported("Beatport opens in your browser; there is nothing to sign in to here".into())),
        },
        "sources.auth.complete" => match service(p)? {
            Service::Soundcloud => to(hub.soundcloud().complete(need(p, "callback_url")?)?),
            s => Err(SourceError::Unsupported(format!("{} does not sign in that way", s.display()))),
        },
        "sources.auth.set_cookies" => match service(p)? {
            Service::Bandcamp => {
                let cookies: Vec<Cookie> = serde_json::from_value(p.get("cookies").cloned().unwrap_or(Value::Null)).map_err(|_| SourceError::Other("cookies required".into()))?;
                to(hub.bandcamp().set_cookies(cookies)?)
            }
            s => Err(SourceError::Unsupported(format!("{} does not sign in that way", s.display()))),
        },
        "sources.auth.sign_out" => {
            let s = service(p)?;
            hub.sign_out(s, flag(p, "forget_app"))?;
            to(hub.source(s).account(false))
        }
        "sources.collections" => {
            let s = match text(p, "service") {
                Some(_) => Some(service(p)?),
                None => None,
            };
            to(hub.collections(s, flag(p, "fetch"))?)
        }
        "sources.collections.select" => {
            hub.select(need(p, "id")?, p.get("selected").and_then(Value::as_bool).unwrap_or(true))?;
            to(hub.collections(None, false)?)
        }
        "sources.refresh" => {
            let only = strings(p, "collections");
            if flag(p, "wait") {
                to(hub.refresh(only))
            } else {
                hub.refresh_in_background(only);
                to(hub.refresh_status())
            }
        }
        "sources.tracks" => {
            let s = match text(p, "service") {
                Some(_) => Some(service(p)?),
                None => None,
            };
            to(hub.tracks(text(p, "collection"), s, flag(p, "include_hidden")))
        }
        "sources.tracks.hide" => {
            hub.hide(&ids(p)?, p.get("hidden").and_then(Value::as_bool).unwrap_or(true));
            Ok(Value::Null)
        }
        "sources.download" => to(hub.enqueue(&ids(p)?, flag(p, "force"))?),
        "sources.jobs.retry" => to(hub.enqueue(&ids(p)?, true)?),
        "sources.jobs" => {
            let states = strings(p, "states");
            let jobs: Vec<Job> = hub.jobs().into_iter().filter(|j| states.as_ref().map(|s| s.iter().any(|x| to(j.state).ok().and_then(|v| v.as_str().map(|t| t == x)).unwrap_or(false))).unwrap_or(true)).collect();
            to(jobs)
        }
        "sources.jobs.get" => to(hub.job(need(p, "id")?)),
        "sources.jobs.cancel" => {
            hub.cancel(&ids(p)?);
            Ok(Value::Null)
        }
        "sources.jobs.opened" => {
            hub.opened(need(p, "id")?);
            to(hub.job(need(p, "id")?))
        }
        "sources.jobs.mark_imported" => {
            hub.mark_imported(&ids(p)?);
            Ok(Value::Null)
        }
        "sources.jobs.remove" => Ok(json!({ "removed": hub.remove_jobs(&ids(p)?, flag(p, "delete_files"))? })),
        "sources.inbox" => Ok(json!({ "folder": hub.folders().inbox, "files": hub.inbox_files() })),
        "sources.inbox.scan" => Ok(json!({ "claimed": hub.scan_inbox() })),
        "sources.inbox.assign" => to(hub.assign(need(p, "path")?, need(p, "job_id")?)?),
        "sources.folders" => to(hub.folders()),
        "sources.folders.set" => to(hub.set_folders(text(p, "staging").map(str::to_string), text(p, "inbox").map(str::to_string), strings(p, "also_watch"))?),
        "sources.settings" => Ok(json!({ "bandcamp_format": hub.settings().bandcamp_format, "bandcamp_formats": crate::bandcamp::FORMATS })),
        "sources.settings.set" => {
            if let Some(f) = text(p, "bandcamp_format") {
                hub.set_bandcamp_format(f)?;
            }
            Ok(json!({ "bandcamp_format": hub.settings().bandcamp_format, "bandcamp_formats": crate::bandcamp::FORMATS }))
        }
        "sources.find" => {
            let q: FindQuery = match (text(p, "track_id"), p.get("query")) {
                (Some(id), _) => FindQuery::from_track(&hub.track(id).ok_or_else(|| SourceError::Other(format!("unknown item {id}")))?),
                (None, Some(q)) => serde_json::from_value(q.clone()).map_err(|e| SourceError::Other(format!("query: {e}")))?,
                _ => return Err(SourceError::Other("track_id or query required".into())),
            };
            let stores: Vec<Service> = match strings(p, "stores") {
                Some(v) => v.iter().filter_map(|s| Service::parse(s)).collect(),
                // Bandcamp first: more of the money reaches the artist, and it sells lossless without DRM.
                None => vec![Service::Bandcamp, Service::Beatport],
            };
            to(hub.find(&q, &stores))
        }
        "sources.save_for_purchase" => {
            let m: StoreMatch = serde_json::from_value(p.get("match").cloned().unwrap_or(Value::Null)).map_err(|e| SourceError::Other(format!("match: {e}")))?;
            to(hub.save_for_purchase(&m)?)
        }
        "sources.match_key" => Ok(json!({ "key": matching::key(text(p, "artist").unwrap_or(""), need(p, "title")?, text(p, "mix_name")) })),
        "sources.clean_title" => {
            let c = matching::clean_title(need(p, "title")?, text(p, "uploader"));
            Ok(json!({ "artist": c.artist, "title": c.title, "mix_name": c.mix_name }))
        }
        other => Err(SourceError::Other(format!("unknown method {other}"))),
    }
}

/// The hub the app uses: real network + Keychain, or the pretend world when `SUMMIT_SOURCES_MOCK=1` (UI work,
/// screenshots). `transport`: the app's own HTTP stack (`URLSession`), when it registered one.
pub fn hub_for_app(data_dir: &std::path::Path, transport: Option<std::sync::Arc<dyn crate::http::Http>>) -> Hub {
    use std::sync::Arc;
    if std::env::var("SUMMIT_SOURCES_MOCK").map(|v| v == "1").unwrap_or(false) {
        let dir = data_dir.join("sources-mock");
        let cfg = crate::hub::Config { background: true, bandcamp_automatic: false, ..crate::hub::Config::in_dir(&dir) };
        return Hub::new(cfg, crate::mock::fixtures(), crate::mock::signed_in());
    }
    let http: Arc<dyn crate::http::Http> = transport.unwrap_or_else(|| Arc::new(crate::http::UreqHttp::new()));
    #[cfg(target_os = "macos")]
    let secrets: Arc<dyn crate::secrets::SecretStore> = Arc::new(crate::secrets::KeychainStore);
    #[cfg(not(target_os = "macos"))]
    let secrets: Arc<dyn crate::secrets::SecretStore> = Arc::new(crate::secrets::MemoryStore::new());
    Hub::new(crate::hub::Config::for_app(data_dir), http, secrets)
}
