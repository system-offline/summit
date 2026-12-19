//! Bandcamp. There is no fan API, so this uses the site's own endpoints with the user's own session (the cookies
//! from the in-app sign-in sheet), slowly and only for the user's own account. See `perform/SOURCES.md` for the
//! terms notes and for what may break.
//!
//! - who am I: `GET /api/fan/2/collection_summary`
//! - purchases / wishlist: `POST /api/fancollection/1/{collection_items|wishlist_items}`
//! - a purchase's files: the "redownload" page's `#pagedata` blob → `downloads[format].url` (signed, short-lived)
//! - search: `POST /api/bcsearch_public_api/1/autocomplete_elastic` (public), then the track page for length/price
//! - save for purchase: the account's wishlist (`collect_item_cb`). The cart is a browser cookie, not part of the
//!   account, so Summit never touches it.
//!
//! Redownload links are signed, so they are kept in memory only and never written to the cache.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::error::{redact_url, Result, SourceError};
use crate::html;
use crate::http::{origin, pct, HttpRequest, HttpResponse};
use crate::matching::{self, clean_title};
use crate::model::*;
use crate::secrets::{self, Cookie, Credentials};
use crate::service::{unknown_collection, Ctx, Resolved, Source};

const S: Service = Service::Bandcamp;
pub const BASE: &str = "https://bandcamp.com";
/// Formats Bandcamp offers for a purchase, as its download page names them.
pub const FORMATS: [&str; 8] = ["alac", "flac", "aiff-lossless", "wav", "mp3-320", "mp3-v0", "aac-hi", "vorbis"];
/// How many search hits get their page read for length and price.
const DETAIL_TOP: usize = 4;

pub struct Bandcamp {
    cx: Ctx,
    /// item id ("bandcamp:album:123") → redownload page URL. Memory only.
    redownload: Mutex<HashMap<String, String>>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string)
}

fn id_text(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) => Some(n.to_string()),
        Value::String(x) if !x.is_empty() => Some(x.clone()),
        _ => None,
    }
}

pub fn art_url(art_id: &Value) -> Option<String> {
    let n = art_id.as_u64()?;
    Some(format!("https://f4.bcbits.com/img/a{n:010}_10.jpg"))
}

/// "07 Jul 2020 01:34:59 GMT" → "2020-07-07T01:34:59Z".
pub fn parse_date(d: &str) -> Option<String> {
    let p: Vec<&str> = d.split_whitespace().collect();
    if p.len() < 4 {
        return None;
    }
    let month = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| p[1].to_lowercase().starts_with(m))? + 1;
    let day: u32 = p[0].parse().ok()?;
    let year: u32 = p[2].parse().ok()?;
    Some(format!("{year:04}-{month:02}-{day:02}T{}Z", p[3]))
}

impl Bandcamp {
    pub fn new(cx: Ctx) -> Bandcamp {
        Bandcamp { cx, redownload: Mutex::new(HashMap::new()) }
    }

    fn creds(&self) -> Result<Credentials> {
        let c = secrets::load(self.cx.secrets.as_ref(), S)?;
        if c.cookie("identity").is_none() {
            return Err(SourceError::NotConnected(S));
        }
        Ok(c)
    }

    fn with_cookies(&self, req: HttpRequest, c: &Credentials) -> HttpRequest {
        match c.cookie_header(&req.url, crate::now_ms() / 1000) {
            Some(h) => req.header("Cookie", h),
            None => req,
        }
    }

    /// Send, and tell a bot check or a login bounce from data.
    fn fetch(&self, req: HttpRequest) -> Result<HttpResponse> {
        let r = self.cx.http.send(&req)?;
        match r.status {
            200..=299 => Ok(r),
            401 => Err(SourceError::AuthExpired(S)),
            403 => {
                let body = r.text().unwrap_or_default();
                if is_challenge(&body) {
                    Err(SourceError::Challenge(S))
                } else {
                    Err(SourceError::Http { status: 403, at: redact_url(&req.url) })
                }
            }
            429 => Err(SourceError::RateLimited { service: Some(S), retry_after_s: 60 }),
            st => Err(SourceError::Http { status: st, at: redact_url(&req.url) }),
        }
    }

    fn fetch_text(&self, req: HttpRequest) -> Result<String> {
        let t = self.fetch(req)?.text()?;
        if is_challenge(&t) {
            return Err(SourceError::Challenge(S));
        }
        Ok(t)
    }

    fn fetch_json(&self, req: HttpRequest) -> Result<Value> {
        let t = self.fetch_text(req)?;
        serde_json::from_str(&t).map_err(|_| SourceError::parse("Bandcamp did not answer with JSON"))
    }

    /// (fan id, username, profile url) for the stored session.
    fn whoami(&self, c: &Credentials) -> Result<(String, Option<String>, Option<String>)> {
        let v = self.fetch_json(self.with_cookies(HttpRequest::get(format!("{BASE}/api/fan/2/collection_summary")), c))?;
        if v.get("error").map(|e| e.as_bool().unwrap_or(true)).unwrap_or(false) {
            return Err(SourceError::AuthExpired(S));
        }
        let fan_id = v.get("fan_id").and_then(id_text).ok_or_else(|| SourceError::parse("no fan_id"))?;
        let sum = v.get("collection_summary").cloned().unwrap_or(Value::Null);
        Ok((fan_id, s(&sum, "username"), s(&sum, "url")))
    }

    /// Take the cookies from the sign-in sheet: keep Bandcamp's, check they are a signed-in session, store them
    /// in the Keychain.
    pub fn set_cookies(&self, cookies: Vec<Cookie>) -> Result<Account> {
        let cookies: Vec<Cookie> = cookies
            .into_iter()
            .filter(|c| {
                let d = c.domain.trim_start_matches('.').to_lowercase();
                d == "bandcamp.com" || d.ends_with(".bandcamp.com")
            })
            .collect();
        let mut c = Credentials { cookies, ..Default::default() };
        if c.cookie("identity").is_none() {
            return Err(SourceError::NotConnected(S));
        }
        let (fan_id, username, url) = self.whoami(&c)?;
        c.user_id = Some(fan_id);
        c.username = username;
        c.profile_url = url;
        secrets::save(self.cx.secrets.as_ref(), S, &c)?;
        Ok(self.account(false))
    }

    fn fan_id(&self, c: &Credentials) -> Result<String> {
        match &c.user_id {
            Some(id) => Ok(id.clone()),
            None => Ok(self.whoami(c)?.0),
        }
    }

    fn list(&self, endpoint: &str, purchased: bool) -> Result<Vec<RemoteTrack>> {
        let c = self.creds()?;
        let fan_id = self.fan_id(&c)?;
        let fan_num: Value = fan_id.parse::<u64>().map(Value::from).unwrap_or(Value::from(fan_id.clone()));
        let mut token = format!("{}::a::", crate::now_ms() / 1000 + 86_400);
        let mut out = Vec::new();
        // 100 pages of 100: far past any real collection, and a stop if the service ever loops.
        for _ in 0..100 {
            let body = json!({ "fan_id": fan_num, "older_than_token": token, "count": 100 });
            let v = self.fetch_json(self.with_cookies(HttpRequest::post_json(format!("{BASE}/api/fancollection/1/{endpoint}"), &body), &c))?;
            if v.get("error").and_then(Value::as_bool).unwrap_or(false) {
                return Err(SourceError::AuthExpired(S));
            }
            let items = v.get("items").and_then(Value::as_array).ok_or_else(|| SourceError::parse("no items"))?;
            let redl = v.get("redownload_urls").cloned().unwrap_or(Value::Null);
            let lists = v.get("tracklists").cloned().unwrap_or(Value::Null);
            for it in items {
                if let Some((t, link)) = map_item(it, &redl, &lists, purchased) {
                    if let Some(l) = link {
                        self.redownload.lock().unwrap().insert(t.id.clone(), l);
                    }
                    if !out.iter().any(|x: &RemoteTrack| x.id == t.id) {
                        out.push(t);
                    }
                }
            }
            let next = s(&v, "last_token").or_else(|| items.last().and_then(|i| s(i, "token")));
            let more = v.get("more_available").and_then(Value::as_bool).unwrap_or(false);
            match next {
                Some(n) if more && !items.is_empty() && n != token => token = n,
                _ => break,
            }
        }
        Ok(out)
    }

    /// The download page's item: `download_items[0]` or `digital_items[0]`.
    fn download_item(&self, page_url: &str, c: &Credentials) -> Result<std::result::Result<Value, String>> {
        let page = self.fetch_text(self.with_cookies(HttpRequest::get(page_url), c))?;
        if page.contains("email-reauth-error") {
            return Ok(Err("Bandcamp wants this download confirmed by email first".into()));
        }
        let blob = html::pagedata(&page).ok_or_else(|| SourceError::parse("download page has no data"))?;
        if blob.pointer("/identities/fan").map(Value::is_null).unwrap_or(false) {
            return Err(SourceError::AuthExpired(S));
        }
        let item = ["download_items", "digital_items"].iter().find_map(|k| blob.get(*k).and_then(|a| a.get(0)).cloned());
        item.map(Ok).ok_or_else(|| SourceError::parse("download page lists no item"))
    }

    fn track_details(&self, m: &mut StoreMatch) -> Result<()> {
        let page = self.fetch_text(HttpRequest::get(&m.url))?;
        let d = parse_track_page(&page).ok_or_else(|| SourceError::parse("track page has no data"))?;
        m.duration_ms = d.duration_ms.or(m.duration_ms);
        m.isrc = d.isrc;
        m.price = d.price;
        m.currency = d.currency;
        if let Some(a) = d.artist {
            // The page knows the track's own artist; search only knows the band (often a label).
            let c = clean_title(&m.title, Some(&m.artist));
            if c.artist.is_none() {
                m.artist = a;
            }
        }
        m.cart_ref = json!({ "item_id": d.item_id, "item_type": d.item_type, "band_id": d.band_id, "purchasable": d.purchasable, "free": d.free });
        Ok(())
    }
}

/// "123.4MB" / "1.2GB" → bytes.
pub fn parse_size(t: &str) -> Option<u64> {
    let t = t.trim().to_uppercase();
    let (num, mul) = if let Some(n) = t.strip_suffix("GB") {
        (n, 1u64 << 30)
    } else if let Some(n) = t.strip_suffix("MB") {
        (n, 1 << 20)
    } else if let Some(n) = t.strip_suffix("KB") {
        (n, 1 << 10)
    } else {
        return None;
    };
    num.trim().parse::<f64>().ok().map(|x| (x * mul as f64) as u64)
}

pub fn is_challenge(body: &str) -> bool {
    let head = &body[..body.len().min(4000)];
    head.contains("<title>Client Challenge</title>") || head.contains("_fs-ch-")
}

/// One collection / wishlist item → (track, redownload link).
fn map_item(it: &Value, redl: &Value, lists: &Value, purchased: bool) -> Option<(RemoteTrack, Option<String>)> {
    let ttype = s(it, "tralbum_type").unwrap_or_else(|| if s(it, "item_type").as_deref() == Some("track") { "t".into() } else { "a".into() });
    // Merch without a download ("package" items that are physical only).
    if purchased && it.get("has_digital_download").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let kind = if ttype == "t" { ItemKind::Track } else { ItemKind::Album };
    let remote_id = it.get("tralbum_id").and_then(id_text).or_else(|| it.get("item_id").and_then(id_text))?;
    let raw_title = s(it, "item_title")?;
    let band = s(it, "band_name").unwrap_or_default();
    let url = s(it, "item_url").unwrap_or_default();
    let key = format!("{ttype}{}", it.get("item_id").and_then(id_text).unwrap_or_default());
    let album_tracks: Vec<AlbumTrack> = lists
        .get(&key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|t| AlbumTrack {
                    remote_id: t.get("id").and_then(id_text),
                    title: s(t, "title").unwrap_or_default(),
                    artist: s(t, "artist"),
                    track_number: t.get("track_number").and_then(Value::as_u64).map(|n| n as u32),
                    duration_ms: t.get("duration").and_then(Value::as_f64).map(|d| (d * 1000.0).round() as u64),
                    isrc: None,
                })
                .collect()
        })
        .unwrap_or_default();
    let (title, artist, mix_name) = if kind == ItemKind::Track {
        let c = clean_title(&raw_title, Some(&band));
        (c.title, c.artist.unwrap_or_else(|| band.clone()), c.mix_name)
    } else {
        (raw_title.clone(), band.clone(), None)
    };
    let duration_ms = if kind == ItemKind::Track {
        album_tracks.first().and_then(|t| t.duration_ms).or_else(|| it.get("featured_track_duration").and_then(Value::as_f64).map(|d| (d * 1000.0).round() as u64))
    } else {
        let sum: u64 = album_tracks.iter().filter_map(|t| t.duration_ms).sum();
        (sum > 0).then_some(sum)
    };
    let link = if purchased {
        let k = format!("{}{}", s(it, "sale_item_type").unwrap_or_else(|| "p".into()), it.get("sale_item_id").and_then(id_text).unwrap_or_default());
        s(redl, &k)
    } else {
        None
    };
    let availability = if !purchased {
        Availability::NotPurchased { url: url.clone() }
    } else if it.get("is_preorder").and_then(Value::as_bool).unwrap_or(false) {
        Availability::Preorder
    } else if link.is_some() && it.get("download_available").and_then(Value::as_bool) != Some(false) {
        Availability::Direct
    } else {
        Availability::None
    };
    let t = RemoteTrack {
        id: RemoteTrack::make_id(S, kind, &remote_id),
        service: S,
        kind,
        remote_id,
        title,
        artist,
        mix_name,
        raw_title,
        uploader: Some(band).filter(|b| !b.is_empty()),
        album: s(it, "album_title"),
        label: s(it, "label"),
        isrc: None,
        release_date: None,
        genre: None,
        duration_ms,
        artwork_url: it.get("item_art_id").and_then(art_url).or_else(|| s(it, "item_art_url")),
        permalink_url: url,
        added_at: s(it, if purchased { "purchased" } else { "added" }).and_then(|d| parse_date(&d)),
        availability,
        album_tracks: if kind == ItemKind::Album { album_tracks } else { Vec::new() },
        collections: Vec::new(),
    };
    let link = link.filter(|_| t.availability.is_direct());
    Some((t, link))
}

#[derive(Debug, Default, PartialEq)]
pub struct TrackPage {
    pub item_id: Option<String>,
    /// "track" | "album"
    pub item_type: String,
    pub band_id: Option<String>,
    pub artist: Option<String>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<String>,
    pub price: Option<f64>,
    pub currency: Option<String>,
    /// Sold on its own (not album-only, not stream-only).
    pub purchasable: bool,
    /// Free or name-your-price from zero.
    pub free: bool,
}

/// Read a public track / album page (`data-tralbum`, ld+json, `#pagedata`).
pub fn parse_track_page(page: &str) -> Option<TrackPage> {
    let t = html::attr_json(page, "data-tralbum")?;
    let cur = t.get("current").cloned().unwrap_or(Value::Null);
    let pref = cur.get("download_pref").and_then(Value::as_i64);
    let set_price = cur.get("is_set_price").and_then(Value::as_i64).unwrap_or(0) != 0 || cur.get("is_set_price").and_then(Value::as_bool).unwrap_or(false);
    let min = cur.get("minimum_price").and_then(Value::as_f64).unwrap_or(0.0);
    let free = pref == Some(1) || (pref == Some(2) && !set_price && min == 0.0);
    let price = if pref == Some(1) {
        Some(0.0)
    } else if set_price {
        cur.get("set_price").and_then(Value::as_f64)
    } else if pref == Some(2) {
        Some(min)
    } else {
        None
    };
    let info0 = t.pointer("/trackinfo/0").cloned().unwrap_or(Value::Null);
    let band_id = cur.get("selling_band_id").and_then(id_text).or_else(|| cur.get("band_id").and_then(id_text));
    let currency = band_id
        .as_ref()
        .and_then(|b| html::pagedata(page).and_then(|p| p.pointer(&format!("/item_sellers/{b}/currency")).and_then(Value::as_str).map(str::to_string)))
        .or_else(|| ld_offer_currency(page));
    let item_type = s(&cur, "type").or_else(|| s(&t, "item_type")).unwrap_or_else(|| "track".into());
    let duration_ms = if item_type == "track" {
        info0.get("duration").and_then(Value::as_f64).filter(|d| *d > 0.0).map(|d| (d * 1000.0).round() as u64).or_else(|| html::ld_json(page).and_then(|l| l.get("duration").and_then(Value::as_str).and_then(html::iso_duration_ms)))
    } else {
        None
    };
    Some(TrackPage {
        item_id: cur.get("id").and_then(id_text).or_else(|| t.get("id").and_then(id_text)),
        purchasable: pref == Some(2) && (item_type != "track" || info0.get("is_downloadable").and_then(Value::as_bool).unwrap_or(true)),
        item_type,
        band_id,
        artist: s(&cur, "artist").or_else(|| s(&t, "artist")),
        duration_ms,
        isrc: s(&cur, "isrc"),
        price,
        currency,
        free,
    })
}

fn ld_offer_currency(page: &str) -> Option<String> {
    let l = html::ld_json(page)?;
    let rel = l.pointer("/inAlbum/albumRelease").or_else(|| l.get("albumRelease"))?.as_array()?;
    rel.iter().find_map(|r| r.pointer("/offers/priceCurrency").and_then(Value::as_str).map(str::to_string))
}

/// Map the public search answer. Tracks first; albums only when asked.
pub fn parse_search(v: &Value) -> Vec<StoreMatch> {
    let Some(results) = v.pointer("/auto/results").and_then(Value::as_array) else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|r| {
            let kind = match r.get("type").and_then(Value::as_str)? {
                "t" => ItemKind::Track,
                "a" => ItemKind::Album,
                _ => return None,
            };
            let url = s(r, "item_url_path")?;
            if !url.starts_with("https://") {
                return None;
            }
            let band = s(r, "band_name").unwrap_or_default();
            let raw = s(r, "name")?;
            let c = clean_title(&raw, Some(&band));
            Some(StoreMatch {
                service: S,
                kind,
                remote_id: r.get("id").and_then(id_text)?,
                title: c.title,
                artist: c.artist.unwrap_or_else(|| band.clone()),
                mix_name: c.mix_name,
                album: s(r, "album_name"),
                label: Some(band).filter(|b| !b.is_empty()),
                isrc: None,
                duration_ms: None,
                artwork_url: s(r, "img"),
                url,
                price: None,
                currency: None,
                score: 0.0,
                reasons: Vec::new(),
                cart_ref: json!({ "band_id": r.get("band_id").cloned().unwrap_or(Value::Null) }),
            })
        })
        .collect()
}

impl Source for Bandcamp {
    fn service(&self) -> Service {
        S
    }

    fn account(&self, verify: bool) -> Account {
        let mut a = Account { service: S, state: AccountState::SignedOut, sign_in: SignInKind::WebSession, username: None, profile_url: None, avatar_url: None, expires_at_ms: None, checked_at_ms: None, can: vec!["search".into()], hint: None };
        let Ok(c) = secrets::load(self.cx.secrets.as_ref(), S) else {
            a.hint = Some("The Keychain could not be read".into());
            return a;
        };
        if c.cookie("identity").is_none() {
            return a;
        }
        a.username = c.username.clone();
        a.profile_url = c.profile_url.clone();
        a.state = AccountState::Connected;
        a.can = vec!["read".into(), "download".into(), "search".into(), "wishlist".into()];
        if verify {
            match self.whoami(&c) {
                Ok((fan_id, username, url)) => {
                    a.checked_at_ms = Some(crate::now_ms());
                    if username != c.username || Some(&fan_id) != c.user_id.as_ref() {
                        let mut c2 = c.clone();
                        c2.user_id = Some(fan_id);
                        c2.username = username.clone();
                        c2.profile_url = url.clone();
                        let _ = secrets::save(self.cx.secrets.as_ref(), S, &c2);
                        a.username = username;
                        a.profile_url = url;
                    }
                }
                Err(SourceError::AuthExpired(_)) => {
                    a.state = AccountState::Expired;
                    a.can = vec!["search".into()];
                    a.hint = Some("Bandcamp signed you out. Sign in again".into());
                }
                Err(e) => a.hint = Some(e.to_string()),
            }
        }
        a
    }

    fn sign_out(&self) -> Result<()> {
        self.redownload.lock().unwrap().clear();
        secrets::save(self.cx.secrets.as_ref(), S, &Credentials::default())
    }

    fn collections(&self) -> Result<Vec<Collection>> {
        let c = self.creds()?;
        let mk = |id: &str, kind, title: &str, url: Option<String>| Collection { id: id.into(), service: S, kind, title: title.into(), track_count: None, url, artwork_url: None, selected: false, refreshed_at_ms: None };
        Ok(vec![
            mk("bandcamp:purchases", CollectionKind::Purchases, "Purchases", c.profile_url.clone()),
            mk("bandcamp:wishlist", CollectionKind::Wishlist, "Wishlist", c.profile_url.as_ref().map(|u| format!("{u}/wishlist"))),
        ])
    }

    fn tracks(&self, collection_id: &str) -> Result<Vec<RemoteTrack>> {
        match collection_id {
            "bandcamp:purchases" => self.list("collection_items", true),
            "bandcamp:wishlist" => self.list("wishlist_items", false),
            other => Err(unknown_collection(other)),
        }
    }

    fn resolve(&self, track: &RemoteTrack, format: &str) -> Result<Resolved> {
        if !FORMATS.contains(&format) {
            return Err(SourceError::Unsupported(format!("Bandcamp has no format called {format}")));
        }
        let c = self.creds()?;
        let known = self.redownload.lock().unwrap().get(&track.id).cloned();
        let page_url = match known {
            Some(u) => u,
            None => {
                // Links are not cached on disk: read the purchases again to get this one.
                self.list("collection_items", true)?;
                self.redownload.lock().unwrap().get(&track.id).cloned().ok_or_else(|| SourceError::NotAvailable("This item is not among your Bandcamp purchases (any more)".into()))?
            }
        };
        if !page_url.starts_with("https://bandcamp.com/") {
            return Err(SourceError::parse("unexpected download page address"));
        }
        let item = match self.download_item(&page_url, &c)? {
            Ok(i) => i,
            Err(reason) => return Ok(Resolved::NeedsYou { url: track.permalink_url.clone(), reason }),
        };
        let Some(dl) = item.get("downloads").filter(|d| d.is_object()) else {
            return Err(SourceError::NotAvailable("Bandcamp has no download for this purchase (physical only, or still being prepared)".into()));
        };
        let Some(url) = dl.get(format).and_then(|f| s(f, "url")) else {
            let have: Vec<&str> = FORMATS.iter().copied().filter(|f| dl.get(*f).is_some()).collect();
            return Err(SourceError::NotAvailable(format!("Bandcamp does not offer this purchase as {format} (it offers: {})", have.join(", "))));
        };
        if !(url.starts_with("https://") && crate::http::site(&url) == "bandcamp.com") {
            return Err(SourceError::parse("unexpected download address"));
        }
        let archive = s(&item, "download_type").or_else(|| s(&item, "type")).map(|t| t != "t" && t != "track").unwrap_or(track.kind == ItemKind::Album);
        // The file link is signed: no cookies go with it.
        let approx_bytes = dl.get(format).and_then(|f| s(f, "size_mb")).and_then(|t| parse_size(&t));
        Ok(Resolved::File { request: HttpRequest::get(url), archive, approx_bytes })
    }

    fn retry_download(&self, request: &HttpRequest) -> Result<Option<HttpRequest>> {
        // "Preparing your download": the stat endpoint says where the file is once it is ready.
        if !request.url.contains("/download/") {
            return Ok(None);
        }
        let stat = format!("{}&.rand={}&.vrs=1", request.url.replacen("/download/", "/statdownload/", 1), crate::now_ms() % 1_000_000);
        let text = self.fetch_text(HttpRequest::get(stat))?;
        // The answer is JavaScript around one JSON object: `var _statDL_result = {…};` or `Downloads.statResult ( {…} )`.
        let opens: Vec<usize> = text.match_indices('{').map(|x| x.0).collect();
        let closes: Vec<usize> = text.match_indices('}').map(|x| x.0).collect();
        let found = opens.iter().find_map(|a| closes.iter().rev().filter(|b| *b > a).find_map(|b| serde_json::from_str::<Value>(&text[*a..=*b]).ok().filter(|v| v.get("result").is_some() || v.get("download_url").is_some())));
        let Some(v) = found else {
            return Ok(None);
        };
        let next = s(&v, "download_url").or_else(|| s(&v, "retry_url"));
        Ok(next.filter(|u| u.starts_with("https://") && crate::http::site(u) == "bandcamp.com" && *u != request.url).map(HttpRequest::get))
    }

    fn search(&self, q: &FindQuery) -> Result<Vec<StoreMatch>> {
        let text = matching::search_text(q);
        let body = json!({ "search_text": text, "search_filter": "t", "full_page": false, "fan_id": Value::Null });
        let v = self.fetch_json(HttpRequest::post_json(format!("{BASE}/api/bcsearch_public_api/1/autocomplete_elastic"), &body))?;
        // Rank on text alone, then read the pages of the best few for length, price and the track's own artist.
        let mut ranked = matching::rank(&FindQuery { duration_ms: None, ..q.clone() }, parse_search(&v));
        ranked.truncate(12);
        for m in ranked.iter_mut().take(DETAIL_TOP) {
            // A page that fails to load leaves the hit without details; it is still a hit.
            match self.track_details(m) {
                Ok(()) | Err(SourceError::Parse(_)) | Err(SourceError::Http { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(ranked)
    }

    fn search_url(&self, q: &FindQuery) -> Option<String> {
        Some(format!("{BASE}/search?q={}&item_type=t", pct(&matching::search_text(q))))
    }

    fn save_for_purchase(&self, m: &StoreMatch) -> Result<CartOutcome> {
        let needs = |reason: &str| Ok(CartOutcome::NeedsYou { url: m.url.clone(), reason: reason.to_string() });
        let Ok(c) = self.creds() else {
            return needs("Sign in to Bandcamp to wishlist from Summit, or open the page to buy it");
        };
        if !(m.url.starts_with("https://") && m.url.contains("bandcamp.com/")) {
            // Artists on their own domain: the account's cookies do not go there.
            return needs("This artist's shop is on its own site. Open the page to buy it");
        }
        let fan_id = self.fan_id(&c)?;
        let page = match self.fetch_text(self.with_cookies(HttpRequest::get(&m.url), &c)) {
            Ok(p) => p,
            Err(SourceError::AuthExpired(_)) => return Err(SourceError::AuthExpired(S)),
            Err(_) => return needs("Bandcamp's page could not be read. Open it to buy or wishlist"),
        };
        let Some(d) = parse_track_page(&page) else {
            return needs("Bandcamp's page looks different from what Summit knows. Open it to buy or wishlist");
        };
        let (Some(item_id), Some(band_id)) = (d.item_id.clone(), d.band_id.clone()) else {
            return needs("Bandcamp's page looks different from what Summit knows. Open it to buy or wishlist");
        };
        let mut crumb = html::attr_json(&page, "data-crumbs").and_then(|j| j.as_object().and_then(|o| o.iter().find(|(k, _)| k.contains("collect_item_cb") && !k.contains("uncollect")).and_then(|(_, v)| v.as_str().map(str::to_string)))).unwrap_or_default();
        let endpoint = format!("{}/collect_item_cb", origin(&m.url));
        for _ in 0..2 {
            let req = HttpRequest::post_form(&endpoint, &[("fan_id", &fan_id), ("item_id", &item_id), ("item_type", &d.item_type), ("band_id", &band_id), ("crumb", &crumb)]);
            let r = self.cx.http.send(&self.with_cookies(req, &c))?;
            let v: Value = serde_json::from_str(&r.text().unwrap_or_default()).unwrap_or(Value::Null);
            if v.get("ok").and_then(Value::as_bool) == Some(true) {
                return Ok(CartOutcome::Wishlisted { url: c.profile_url.as_ref().map(|u| format!("{u}/wishlist")) });
            }
            match (s(&v, "error").as_deref(), s(&v, "crumb")) {
                (Some("invalid_crumb"), Some(fresh)) if fresh != crumb => crumb = fresh,
                _ => break,
            }
        }
        needs("Bandcamp did not accept the wishlist request. Open the page to buy or wishlist")
    }
}
