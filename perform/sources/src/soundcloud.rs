//! SoundCloud, through the official API only (api.soundcloud.com, OAuth 2.1 + PKCE), with the user's own
//! registered app (client id + secret, kept in the Keychain; none ships with Summit).
//!
//! What it does: who am I, liked tracks, the user's playlists and their tracks, and for each track whether a file
//! is offered and how. What it never does: save audio. SoundCloud's API terms (§05) forbid an app from saving any
//! track, even one the uploader made downloadable, so a downloadable track is a "needs you" item: the user clicks
//! Download on the track's page and the inbox picks the file up. See `perform/SOURCES.md`.

use std::sync::Mutex;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{redact_url, Result, SourceError};
use crate::http::{host, pct, pct_decode, HttpRequest};
use crate::matching::clean_title;
use crate::model::*;
use crate::secrets::{self, Credentials};
use crate::service::{unknown_collection, Ctx, Resolved, Source};

const S: Service = Service::Soundcloud;
pub const API: &str = "https://api.soundcloud.com";
pub const AUTHORIZE: &str = "https://secure.soundcloud.com/authorize";
pub const TOKEN: &str = "https://secure.soundcloud.com/oauth/token";
/// The redirect the user registers for their SoundCloud app. The Mac app owns the `summit` URL scheme.
pub const DEFAULT_REDIRECT: &str = "summit://soundcloud/callback";
/// Where the user makes their app.
pub const APPS_URL: &str = "https://soundcloud.com/you/apps";

/// Third-party "free download" gates (follow / repost / e-mail to unlock) seen in `purchase_url`.
const GATES: [(&str, &str); 16] = [
    ("hypeddit.com", "Hypeddit"),
    ("hyperurl.co", "Hypeddit"),
    ("toneden.io", "ToneDen"),
    ("fanlink.to", "ToneDen"),
    ("fanlink.tv", "Fanlink"),
    ("click.dj", "Click.DJ"),
    ("ffm.to", "Feature.fm"),
    ("feature.fm", "Feature.fm"),
    ("theartistunion.com", "The Artist Union"),
    ("the-artist-union.com", "The Artist Union"),
    ("pumpyoursound.com", "PumpYourSound"),
    ("gate.fm", "Gate.fm"),
    ("soundplate.com", "Soundplate"),
    ("edmdisc.com", "EDMDisc"),
    ("followtodownload.com", "Follow to Download"),
    ("download-gate.com", "Download Gate"),
];

const STORES: [(&str, &str); 12] = [
    ("bandcamp.com", "bandcamp"),
    ("beatport.com", "beatport"),
    ("traxsource.com", "other"),
    ("junodownload.com", "other"),
    ("apple.com", "other"),
    ("amazon.", "other"),
    ("spotify.com", "other"),
    ("bleep.com", "other"),
    ("boomkat.com", "other"),
    ("lnk.to", "other"),
    ("smarturl.it", "other"),
    ("linktr.ee", "other"),
];

/// What a track's link (`purchase_url` + `purchase_title`) is.
pub fn classify_link(url: &str, title: Option<&str>) -> Availability {
    let h = host(url);
    let label = title.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    if let Some((_, name)) = GATES.iter().find(|(d, _)| h == *d || h.ends_with(&format!(".{d}"))) {
        return Availability::Gated { url: url.to_string(), gate: Some(name.to_string()), label };
    }
    let t = title.unwrap_or("").to_lowercase();
    let says_free = t.contains("free") || t.contains("download") || t.contains(" dl") || t == "dl" || t.contains("grab");
    let says_buy = t.contains("buy") || t.contains("purchase") || t.contains("pre-order") || t.contains("preorder") || t.contains("stream") || t.contains("out now");
    let store = STORES.iter().find(|(d, _)| h == *d || h.ends_with(&format!(".{d}")) || (d.ends_with('.') && h.contains(d))).map(|(_, s)| *s);
    match store {
        // "Free download" pointing at Bandcamp is a name-your-price page: still the user's clicks.
        Some("bandcamp") if says_free && !says_buy => Availability::Gated { url: url.to_string(), gate: Some("Bandcamp".into()), label },
        Some(s) => Availability::Buy { url: url.to_string(), store: s.to_string(), label },
        None if says_free && !says_buy => Availability::Gated { url: url.to_string(), gate: None, label },
        None => Availability::Buy { url: url.to_string(), store: "other".into(), label },
    }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string)
}

/// The stable tail of a track / playlist identifier: the URN's last part, or the legacy numeric id.
fn urn_tail(v: &Value) -> Option<String> {
    if let Some(u) = s(v, "urn") {
        return u.rsplit(':').next().map(str::to_string);
    }
    match v.get("id") {
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::String(x)) if !x.is_empty() => Some(x.rsplit(':').next().unwrap_or(x).to_string()),
        _ => None,
    }
}

/// "2024/05/01 12:34:56 +0000" → "2024-05-01T12:34:56Z".
fn sc_date(d: &str) -> Option<String> {
    let p: Vec<&str> = d.split_whitespace().collect();
    if p.len() < 2 || !p[0].contains('/') {
        return Some(d.to_string()).filter(|x| x.contains('T'));
    }
    Some(format!("{}T{}Z", p[0].replace('/', "-"), p[1]))
}

/// One API track object → `RemoteTrack`.
pub fn map_track(v: &Value) -> Option<RemoteTrack> {
    let remote_id = urn_tail(v)?;
    let raw_title = s(v, "title")?;
    let uploader = v.get("user").and_then(|u| s(u, "username"));
    let c = clean_title(&raw_title, uploader.as_deref());
    let artist = s(v, "metadata_artist").or(c.artist).or_else(|| uploader.clone()).unwrap_or_default();
    let permalink_url = s(v, "permalink_url").unwrap_or_default();
    let availability = if v.get("downloadable").and_then(Value::as_bool).unwrap_or(false) {
        Availability::OnSite { url: permalink_url.clone() }
    } else if let Some(u) = s(v, "purchase_url").filter(|u| u.starts_with("http")) {
        classify_link(&u, s(v, "purchase_title").as_deref())
    } else {
        Availability::None
    };
    let release_date = match (v.get("release_year").and_then(Value::as_u64), v.get("release_month").and_then(Value::as_u64), v.get("release_day").and_then(Value::as_u64)) {
        (Some(y), Some(m), Some(d)) if y > 0 && m > 0 && d > 0 => Some(format!("{y:04}-{m:02}-{d:02}")),
        _ => None,
    };
    Some(RemoteTrack {
        id: RemoteTrack::make_id(S, ItemKind::Track, &remote_id),
        service: S,
        kind: ItemKind::Track,
        remote_id,
        title: c.title,
        artist,
        mix_name: c.mix_name,
        raw_title,
        uploader,
        album: None,
        label: s(v, "label_name"),
        isrc: s(v, "isrc"),
        release_date,
        genre: s(v, "genre"),
        duration_ms: v.get("duration").and_then(Value::as_u64).filter(|d| *d > 0),
        // "-large" is 100 px; the same file exists at 500 px.
        artwork_url: s(v, "artwork_url").map(|u| u.replace("-large.", "-t500x500.")),
        permalink_url,
        added_at: s(v, "liked_at").and_then(|d| sc_date(&d)),
        availability,
        album_tracks: Vec::new(),
        collections: Vec::new(),
    })
}

// ---- PKCE ------------------------------------------------------------------------------------------------------

pub fn base64url(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 3);
    for ch in bytes.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        if ch.len() > 1 {
            out.push(T[(n >> 6) as usize & 63] as char);
        }
        if ch.len() > 2 {
            out.push(T[n as usize & 63] as char);
        }
    }
    out
}

fn random_token() -> Result<String> {
    let mut b = [0u8; 48];
    getrandom::fill(&mut b).map_err(|_| SourceError::Other("no random numbers available".into()))?;
    Ok(base64url(&b))
}

pub fn pkce_challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

struct Pending {
    state: String,
    verifier: String,
    redirect_uri: String,
    started_ms: i64,
}

/// What the app opens to sign in.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SignInStart {
    pub authorize_url: String,
    /// The app waits for a navigation to this (`ASWebAuthenticationSession` callback scheme = its scheme).
    pub redirect_uri: String,
    pub callback_scheme: String,
}

pub struct Soundcloud {
    cx: Ctx,
    pending: Mutex<Option<Pending>>,
    /// Refresh tokens are single-use: one refresh at a time.
    refreshing: Mutex<()>,
}

impl Soundcloud {
    pub fn new(cx: Ctx) -> Soundcloud {
        Soundcloud { cx, pending: Mutex::new(None), refreshing: Mutex::new(()) }
    }

    fn load(&self) -> Result<Credentials> {
        secrets::load(self.cx.secrets.as_ref(), S)
    }

    /// Store the user's own app registration. Changing it signs out.
    pub fn configure(&self, client_id: &str, client_secret: &str, redirect_uri: Option<&str>) -> Result<Account> {
        let (id, secret) = (client_id.trim(), client_secret.trim());
        if id.is_empty() || secret.is_empty() {
            return Err(SourceError::NeedsSetup(S, "both the client ID and the client secret are needed".into()));
        }
        let redirect = redirect_uri.map(str::trim).filter(|r| !r.is_empty()).unwrap_or(DEFAULT_REDIRECT);
        if !redirect.contains("://") {
            return Err(SourceError::NeedsSetup(S, "the redirect must look like summit://soundcloud/callback".into()));
        }
        let c = Credentials { client_id: Some(id.into()), client_secret: Some(secret.into()), redirect_uri: Some(redirect.into()), ..Default::default() };
        secrets::save(self.cx.secrets.as_ref(), S, &c)?;
        Ok(self.account(false))
    }

    /// Remove the app registration too.
    pub fn forget_app(&self) -> Result<()> {
        let _ = self.sign_out();
        secrets::save(self.cx.secrets.as_ref(), S, &Credentials::default())
    }

    fn app(&self, c: &Credentials) -> Result<(String, String, String)> {
        match (&c.client_id, &c.client_secret) {
            (Some(i), Some(s)) => Ok((i.clone(), s.clone(), c.redirect_uri.clone().unwrap_or_else(|| DEFAULT_REDIRECT.into()))),
            _ => Err(SourceError::NeedsSetup(S, setup_hint())),
        }
    }

    /// Start a sign-in: the URL to open in the system browser sheet.
    pub fn begin(&self) -> Result<SignInStart> {
        let c = self.load()?;
        let (client_id, _, redirect_uri) = self.app(&c)?;
        let verifier = random_token()?;
        let state = random_token()?[..32].to_string();
        let authorize_url = format!(
            "{AUTHORIZE}?client_id={}&redirect_uri={}&response_type=code&code_challenge={}&code_challenge_method=S256&state={}",
            pct(&client_id),
            pct(&redirect_uri),
            pkce_challenge(&verifier),
            pct(&state)
        );
        let callback_scheme = redirect_uri.split("://").next().unwrap_or("summit").to_string();
        *self.pending.lock().unwrap() = Some(Pending { state, verifier, redirect_uri: redirect_uri.clone(), started_ms: crate::now_ms() });
        Ok(SignInStart { authorize_url, redirect_uri, callback_scheme })
    }

    /// Finish a sign-in with the URL SoundCloud redirected to.
    pub fn complete(&self, callback_url: &str) -> Result<Account> {
        let pending = self.pending.lock().unwrap().take().ok_or_else(|| SourceError::Other("No sign-in is in progress. Start again".into()))?;
        if crate::now_ms() - pending.started_ms > 15 * 60_000 {
            return Err(SourceError::Other("That sign-in took too long. Start again".into()));
        }
        let query = callback_url.split_once('?').map(|x| x.1).unwrap_or("").split('#').next().unwrap_or("");
        let get = |k: &str| query.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| pct_decode(v));
        if let Some(e) = get("error") {
            return Err(SourceError::Other(if e == "access_denied" { "Sign-in was cancelled on SoundCloud".into() } else { format!("SoundCloud refused the sign-in ({e})") }));
        }
        if get("state").as_deref() != Some(pending.state.as_str()) {
            return Err(SourceError::Other("The sign-in answer did not match the request. Start again".into()));
        }
        let code = get("code").ok_or_else(|| SourceError::Other("SoundCloud sent no sign-in code".into()))?;
        let mut c = self.load()?;
        let (client_id, client_secret, _) = self.app(&c)?;
        let req = HttpRequest::post_form(
            TOKEN,
            &[("grant_type", "authorization_code"), ("client_id", &client_id), ("client_secret", &client_secret), ("redirect_uri", &pending.redirect_uri), ("code_verifier", &pending.verifier), ("code", &code)],
        )
        .header("Accept", "application/json; charset=utf-8");
        let r = self.cx.http.send(&req)?;
        if r.status != 200 {
            return Err(if r.status == 400 || r.status == 401 {
                SourceError::NeedsSetup(S, "SoundCloud rejected the client ID, secret or redirect. Check them against your app on SoundCloud".into())
            } else {
                SourceError::Http { status: r.status, at: redact_url(TOKEN) }
            });
        }
        apply_token(&mut c, &r.json()?)?;
        secrets::save(self.cx.secrets.as_ref(), S, &c)?;
        // Who is it?
        let me = self.get_json(&format!("{API}/me"))?;
        let mut c = self.load()?;
        c.username = s(&me, "username");
        c.user_id = urn_tail(&me);
        c.profile_url = s(&me, "permalink_url");
        c.avatar_url = s(&me, "avatar_url");
        secrets::save(self.cx.secrets.as_ref(), S, &c)?;
        Ok(self.account(false))
    }

    /// A fresh access token, refreshing when it is about to run out (or `force`).
    fn token(&self, force: bool) -> Result<String> {
        let _one = self.refreshing.lock().unwrap();
        let mut c = self.load()?;
        self.app(&c)?;
        let Some(tok) = c.access_token.clone() else {
            return Err(SourceError::NotConnected(S));
        };
        let stale = c.expires_at_ms.map(|e| e - crate::now_ms() < 60_000).unwrap_or(false);
        if !force && !stale {
            return Ok(tok);
        }
        let Some(refresh) = c.refresh_token.clone() else {
            return if force { Err(SourceError::AuthExpired(S)) } else { Ok(tok) };
        };
        let (client_id, client_secret, _) = self.app(&c)?;
        let req = HttpRequest::post_form(TOKEN, &[("grant_type", "refresh_token"), ("client_id", &client_id), ("client_secret", &client_secret), ("refresh_token", &refresh)])
            .header("Accept", "application/json; charset=utf-8");
        let r = self.cx.http.send(&req)?;
        match r.status {
            200 => {
                apply_token(&mut c, &r.json()?)?;
                // The old refresh token is dead now: store the new one before anything else can fail.
                secrets::save(self.cx.secrets.as_ref(), S, &c)?;
                Ok(c.access_token.clone().unwrap_or_default())
            }
            400 | 401 => Err(SourceError::AuthExpired(S)),
            st => Err(SourceError::Http { status: st, at: redact_url(TOKEN) }),
        }
    }

    /// GET an API URL with the user's token. Only ever api.soundcloud.com (a `next_href` is checked too).
    fn get_json(&self, url: &str) -> Result<Value> {
        if !(url.starts_with("https://") && host(url) == "api.soundcloud.com") {
            return Err(SourceError::parse("unexpected address in SoundCloud's answer"));
        }
        let mut forced = false;
        loop {
            let tok = self.token(forced)?;
            let req = HttpRequest::get(url).header("Authorization", format!("OAuth {tok}")).header("Accept", "application/json; charset=utf-8");
            let r = match self.cx.http.send(&req) {
                Err(SourceError::RateLimited { retry_after_s, .. }) => return Err(SourceError::RateLimited { service: Some(S), retry_after_s }),
                other => other?,
            };
            match r.status {
                200..=299 => return r.json(),
                401 if !forced => forced = true,
                401 => return Err(SourceError::AuthExpired(S)),
                st => return Err(SourceError::Http { status: st, at: redact_url(url) }),
            }
        }
    }

    /// Follow `next_href` to the end of a paged list.
    fn paged(&self, first: &str, mut each: impl FnMut(&Value)) -> Result<()> {
        let mut url = first.to_string();
        // 250 pages of 200 = 50 000 items: a stop in case the service ever loops.
        for _ in 0..250 {
            let v = self.get_json(&url)?;
            match v.get("collection").and_then(Value::as_array) {
                Some(items) => items.iter().for_each(&mut each),
                None => return Err(SourceError::parse("no collection in SoundCloud's answer")),
            }
            match s(&v, "next_href") {
                Some(n) if n != url => url = n,
                _ => return Ok(()),
            }
        }
        Ok(())
    }
}

fn setup_hint() -> String {
    format!("SoundCloud only lets a registered app read your likes. Make one at {APPS_URL} (needs an Artist Pro plan), set its redirect to {DEFAULT_REDIRECT}, and paste its client ID and secret here")
}

fn apply_token(c: &mut Credentials, v: &Value) -> Result<()> {
    let access = s(v, "access_token").ok_or_else(|| SourceError::parse("no access token in SoundCloud's answer"))?;
    c.access_token = Some(access);
    if let Some(r) = s(v, "refresh_token") {
        c.refresh_token = Some(r);
    }
    c.expires_at_ms = v.get("expires_in").and_then(Value::as_i64).map(|sec| crate::now_ms() + sec * 1000);
    Ok(())
}

const ACCESS: &str = "access=playable,preview,blocked";

impl Source for Soundcloud {
    fn service(&self) -> Service {
        S
    }

    fn account(&self, verify: bool) -> Account {
        let mut a = Account { service: S, state: AccountState::NeedsSetup, sign_in: SignInKind::Oauth, username: None, profile_url: None, avatar_url: None, expires_at_ms: None, checked_at_ms: None, can: Vec::new(), hint: None };
        let c = match self.load() {
            Ok(c) => c,
            Err(_) => {
                a.hint = Some("The Keychain could not be read".into());
                return a;
            }
        };
        if c.client_id.is_none() || c.client_secret.is_none() {
            a.hint = Some(setup_hint());
            return a;
        }
        if c.access_token.is_none() {
            a.state = AccountState::SignedOut;
            return a;
        }
        a.state = AccountState::Connected;
        a.username = c.username.clone();
        a.profile_url = c.profile_url.clone();
        a.avatar_url = c.avatar_url.clone();
        a.expires_at_ms = c.expires_at_ms;
        a.can = vec!["read".into()];
        if verify {
            match self.get_json(&format!("{API}/me")) {
                Ok(_) => a.checked_at_ms = Some(crate::now_ms()),
                Err(SourceError::AuthExpired(_)) => {
                    a.state = AccountState::Expired;
                    a.can.clear();
                    a.hint = Some("SoundCloud signed you out. Sign in again".into());
                }
                Err(e) => a.hint = Some(e.to_string()),
            }
            a.expires_at_ms = self.load().ok().and_then(|c| c.expires_at_ms);
        }
        a
    }

    fn sign_out(&self) -> Result<()> {
        let c = self.load()?;
        if let Some(tok) = &c.access_token {
            // Tell SoundCloud to revoke this app's tokens for the user. Best effort: signing out locally must
            // work offline too.
            let _ = self.cx.http.send(&HttpRequest::post(format!("{API}/disconnect"), Vec::new()).header("Authorization", format!("OAuth {tok}")));
        }
        *self.pending.lock().unwrap() = None;
        secrets::save(self.cx.secrets.as_ref(), S, &c.signed_out())
    }

    fn collections(&self) -> Result<Vec<Collection>> {
        let me = self.get_json(&format!("{API}/me"))?;
        let mut out = vec![Collection {
            id: "soundcloud:likes".into(),
            service: S,
            kind: CollectionKind::Likes,
            title: "Likes".into(),
            track_count: me.get("public_favorites_count").or_else(|| me.get("likes_count")).and_then(Value::as_u64).map(|n| n as u32),
            url: s(&me, "permalink_url").map(|u| format!("{u}/likes")),
            artwork_url: None,
            selected: false,
            refreshed_at_ms: None,
        }];
        self.paged(&format!("{API}/me/playlists?show_tracks=false&linked_partitioning=true&limit=200"), |p| {
            if let (Some(tail), Some(title)) = (urn_tail(p), s(p, "title")) {
                out.push(Collection {
                    id: format!("soundcloud:playlist:{tail}"),
                    service: S,
                    kind: CollectionKind::Playlist,
                    title,
                    track_count: p.get("track_count").and_then(Value::as_u64).map(|n| n as u32),
                    url: s(p, "permalink_url"),
                    artwork_url: s(p, "artwork_url"),
                    selected: false,
                    refreshed_at_ms: None,
                });
            }
        })?;
        Ok(out)
    }

    fn tracks(&self, collection_id: &str) -> Result<Vec<RemoteTrack>> {
        let first = if collection_id == "soundcloud:likes" {
            format!("{API}/me/likes/tracks?limit=200&linked_partitioning=true&{ACCESS}")
        } else if let Some(tail) = collection_id.strip_prefix("soundcloud:playlist:").filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
            format!("{API}/playlists/{}/tracks?limit=200&linked_partitioning=true&{ACCESS}", pct(&format!("soundcloud:playlists:{tail}")))
        } else {
            return Err(unknown_collection(collection_id));
        };
        let mut out: Vec<RemoteTrack> = Vec::new();
        self.paged(&first, |v| {
            if let Some(t) = map_track(v) {
                if !out.iter().any(|x| x.id == t.id) {
                    out.push(t);
                }
            }
        })?;
        Ok(out)
    }

    fn resolve(&self, track: &RemoteTrack, _format: &str) -> Result<Resolved> {
        Ok(match &track.availability {
            Availability::OnSite { url } => Resolved::NeedsYou { url: url.clone(), reason: "The artist offers this file. Click Download under the track on SoundCloud (in the ⋯ More menu)".into() },
            Availability::Gated { url, gate, .. } => Resolved::NeedsYou {
                url: url.clone(),
                reason: match gate {
                    Some(g) => format!("A free download behind {g}. Follow its steps, then save the file"),
                    None => "A free download on the artist's page. Save the file from there".into(),
                },
            },
            Availability::Buy { url, .. } => Resolved::NeedsYou { url: url.clone(), reason: "The artist sells this one. Buy it, then save the file".into() },
            _ => return Err(SourceError::NotAvailable("SoundCloud only streams this track. Use Find to look for it in a store".into())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_appendix_b() {
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(base64url(b"\xfb\xff"), "-_8");
    }

    #[test]
    fn links_are_classified() {
        let gate = |u, t| matches!(classify_link(u, t), Availability::Gated { .. });
        assert!(gate("https://hypeddit.com/track/abc", None));
        assert!(gate("https://www.toneden.io/x/y", Some("Buy")));
        assert!(gate("https://artist.example/free", Some("FREE DOWNLOAD")));
        assert!(gate("https://artist.bandcamp.com/track/x", Some("Free DL")));
        assert!(matches!(classify_link("https://artist.bandcamp.com/track/x", Some("Buy")), Availability::Buy { store, .. } if store == "bandcamp"));
        assert!(matches!(classify_link("https://www.beatport.com/track/x/1", None), Availability::Buy { store, .. } if store == "beatport"));
        assert!(matches!(classify_link("https://label.example/shop", None), Availability::Buy { store, .. } if store == "other"));
        assert!(matches!(classify_link("https://nothypeddit.com.evil.example/", None), Availability::Buy { .. }));
    }
}
