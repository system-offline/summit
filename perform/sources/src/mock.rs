//! A whole pretend world for tests and for the app's mock mode (`SUMMIT_SOURCES_MOCK=1`): the three services
//! answering from canned data shaped like the real answers, and a signed-in secret store. All names are invented.
//!
//! The same service clients run against this as against the network, so the mock exercises the real parsers.

use std::io::Write;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::http::{Canned, FixtureHttp, HttpRequest};
use crate::model::Service;
use crate::secrets::{self, Cookie, Credentials, MemoryStore, SecretStore};

pub const SC_TOKEN: &str = "mock-access-token";
pub const BC_IDENTITY: &str = "mock-identity-cookie";
pub const ALBUM_URL: &str = "https://popplers5.bandcamp.com/download/album?enc=alac&id=4100&sig=MOCKSIG";
pub const TRACK_URL: &str = "https://popplers5.bandcamp.com/download/track?enc=alac&id=4200&sig=MOCKSIG";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A page with a `#pagedata` blob, as Bandcamp writes them.
pub fn page_with_blob(blob: &Value) -> String {
    format!("<!DOCTYPE html><html><head><title>Bandcamp</title></head><body><div id=\"pagedata\" data-blob=\"{}\"></div></body></html>", esc(&blob.to_string()))
}

/// A public track page: `data-tralbum`, `#pagedata` (sellers) and ld+json.
pub fn track_page(tralbum: &Value, band_id: u64, currency: &str, crumbs: &Value) -> String {
    let blob = json!({ "identities": { "fan": null }, "item_sellers": { band_id.to_string(): { "id": band_id, "currency": currency } } });
    format!(
        "<!DOCTYPE html><html><head><title>Track</title>\n<meta id=\"js-crumbs-data\" data-crumbs=\"{}\">\n<script type=\"application/ld+json\">{}</script>\n<script src=\"https://s4.bcbits.com/tralbum_head.js\" data-band=\"{{}}\" data-tralbum=\"{}\" data-cart=\"{}\"></script></head><body><div id=\"pagedata\" data-blob=\"{}\"></div></body></html>",
        esc(&crumbs.to_string()),
        json!({ "@type": "MusicRecording", "name": tralbum["current"]["title"], "duration": "P00H06M12S" }),
        esc(&tralbum.to_string()),
        esc(&json!({ "is_default": true, "currency": currency }).to_string()),
        esc(&blob.to_string())
    )
}

pub fn tralbum(id: u64, title: &str, artist: &str, band_id: u64, duration_s: f64, set_price: Option<f64>, pref: i64) -> Value {
    json!({
        "id": id, "item_type": "track", "artist": artist, "url": format!("https://x.bandcamp.com/track/{id}"),
        "current": { "id": id, "type": "track", "title": title, "artist": artist, "band_id": band_id, "selling_band_id": band_id,
            "download_pref": pref, "is_set_price": if set_price.is_some() { 1 } else { 0 }, "set_price": set_price.unwrap_or(0.0),
            "minimum_price": set_price.unwrap_or(0.0), "require_email": null, "isrc": null },
        "trackinfo": [{ "track_id": id, "title": title, "duration": duration_s, "is_downloadable": true, "has_free_download": null }]
    })
}

/// A small valid zip: three "tracks" and a cover.
pub fn album_zip() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, fill) in [("Mira Halden - Night Works - 01 Glass.m4a", 1u8), ("Mira Halden - Night Works - 02 Copper (Extended Mix).m4a", 2), ("Mira Halden - Night Works - 03 Salt.m4a", 3), ("cover.jpg", 9)] {
            z.start_file(name, opt).unwrap();
            z.write_all(&fake_audio(fill, 40_000)).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// A real (silent, 62 s, ALAC) .m4a of exactly `12 + len` bytes; `fill` makes each one different.
/// [downloads] Was magic-number-only bytes; the Downloads page tags, hands off and scans what the pretend
/// services deliver, so it has to be audio. The fixture is followed by an MP4 `free` box holding the fill.
pub fn fake_audio(fill: u8, len: usize) -> Vec<u8> {
    const SILENCE: &[u8] = include_bytes!("mock_silence.m4a");
    let total = 12 + len;
    assert!(total >= SILENCE.len() + 8, "mock audio shorter than the fixture");
    let pad = total - SILENCE.len();
    let mut v = SILENCE.to_vec();
    v.extend((pad as u32).to_be_bytes());
    v.extend(b"free");
    v.extend((0..pad - 8).map(|i| fill.wrapping_add((i % 251) as u8)));
    v
}

fn sc_track(id: u64, title: &str, user: &str, extra: Value) -> Value {
    let mut v = json!({
        "urn": format!("soundcloud:tracks:{id}"), "title": title, "duration": 372_000 + id % 7 * 1000,
        "permalink_url": format!("https://soundcloud.com/{}/{id}", user.to_lowercase().replace(' ', "-")),
        "artwork_url": format!("https://i1.sndcdn.com/artworks-{id}-large.jpg"),
        "user": { "urn": "soundcloud:users:77", "username": user }, "downloadable": false, "access": "playable",
        "genre": "Techno", "liked_at": format!("2026/12/{:02} 10:00:00 +0000", 1 + id % 18)
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, x) in e {
            o.insert(k.clone(), x.clone());
        }
    }
    v
}

fn has_cookie(req: &HttpRequest) -> bool {
    req.header_value("cookie").map(|c| c.contains(&format!("identity={BC_IDENTITY}"))).unwrap_or(false)
}

fn has_token(req: &HttpRequest) -> bool {
    req.header_value("authorization") == Some(&format!("OAuth {SC_TOKEN}"))
}

/// Every route of the pretend world.
pub fn fixtures() -> Arc<FixtureHttp> {
    let fx = Arc::new(FixtureHttp::new());

    // ---- SoundCloud -------------------------------------------------------------------------------------------
    fx.on("POST", "https://secure.soundcloud.com/oauth/token", Canned::json(&json!({ "access_token": SC_TOKEN, "refresh_token": "mock-refresh-2", "expires_in": 3600, "token_type": "bearer" })));
    fx.on("POST", "https://api.soundcloud.com/disconnect", Canned::new(204, ""));
    let authed = |body: Value| move |req: &HttpRequest| Some(if has_token(req) { Canned::json(&body) } else { Canned::new(401, "{\"code\":401}") });
    fx.on_fn("GET", "https://api.soundcloud.com/me/likes/tracks?cursor=2", authed(json!({ "collection": [
        sc_track(1004, "Orrin Vale - Low Tide", "Orrin Vale", json!({ "purchase_url": "https://orrinvale.bandcamp.com/track/low-tide", "purchase_title": "Buy" })),
        sc_track(1005, "Sable Fen - Under Glass [ABC012]", "Deepwell Records", json!({ "label_name": "Deepwell Records", "isrc": "GBXXX2600005" })),
    ] })));
    fx.on_fn("GET", "https://api.soundcloud.com/me/likes/tracks", authed(json!({ "collection": [
        sc_track(1001, "PREMIERE: Kessler Roe - Ravine (Tam Vire Remix)", "Night Signal", json!({ "downloadable": true, "download_url": "https://api.soundcloud.com/tracks/1001/download" })),
        sc_track(1002, "Halden - Copper [FREE DL]", "Mira Halden", json!({ "purchase_url": "https://hypeddit.com/track/abc123", "purchase_title": "Free Download", "metadata_artist": "Mira Halden" })),
        sc_track(1003, "Juno Marsh - Slow Engine", "Juno Marsh", json!({})),
    ], "next_href": "https://api.soundcloud.com/me/likes/tracks?cursor=2&limit=200&linked_partitioning=true" })));
    fx.on_fn("GET", "https://api.soundcloud.com/me/playlists", authed(json!({ "collection": [
        { "urn": "soundcloud:playlists:9001", "title": "To play out", "track_count": 2, "permalink_url": "https://soundcloud.com/summit-demo/sets/to-play-out" },
        { "urn": "soundcloud:playlists:9002", "title": "Warm-up", "track_count": 0, "permalink_url": "https://soundcloud.com/summit-demo/sets/warm-up" },
    ] })));
    fx.on_fn("GET", "https://api.soundcloud.com/playlists/soundcloud%3Aplaylists%3A9001/tracks", authed(json!({ "collection": [
        sc_track(1003, "Juno Marsh - Slow Engine", "Juno Marsh", json!({})),
        sc_track(1006, "Ilse Varn - Meridian (Extended Mix)", "Ilse Varn", json!({ "purchase_url": "https://www.beatport.com/track/meridian/555", "purchase_title": "Buy on Beatport" })),
    ] })));
    fx.on_fn("GET", "https://api.soundcloud.com/playlists/soundcloud%3Aplaylists%3A9002/tracks", authed(json!({ "collection": [] })));
    fx.on_fn("GET", "https://api.soundcloud.com/me", authed(json!({ "urn": "soundcloud:users:42", "username": "summit-demo", "permalink_url": "https://soundcloud.com/summit-demo", "avatar_url": "https://i1.sndcdn.com/avatars-42-large.jpg", "public_favorites_count": 5 })));

    // ---- Bandcamp ---------------------------------------------------------------------------------------------
    fx.on_fn("GET", "https://bandcamp.com/api/fan/2/collection_summary", |req| {
        Some(if has_cookie(req) {
            Canned::json(&json!({ "fan_id": 4242, "collection_summary": { "fan_id": 4242, "username": "summitdemo", "url": "https://bandcamp.com/summitdemo" } }))
        } else {
            Canned::json(&json!({ "error": true, "error_message": "must be logged in" }))
        })
    });
    let item = |id: u64, kind: &str, title: &str, band: &str, sale: u64, extra: Value| {
        let mut v = json!({
            "item_id": id, "tralbum_id": id, "item_type": if kind == "a" { "album" } else { "track" }, "tralbum_type": kind, "item_title": title,
            "album_title": if kind == "a" { Value::from(title) } else { Value::Null }, "band_name": band, "band_id": 700 + id % 10,
            "item_url": format!("https://{}.bandcamp.com/{}/{id}", band.to_lowercase().replace(' ', ""), if kind == "a" { "album" } else { "track" }),
            "item_art_id": 33000 + id, "purchased": "07 Dec 2026 01:34:59 GMT", "added": "06 Dec 2026 20:00:00 GMT", "sale_item_id": sale, "sale_item_type": "p",
            "token": format!("1796600000:{id}:{kind}::"), "is_preorder": false, "download_available": true, "has_digital_download": true, "label": null
        });
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            for (k, x) in e {
                o.insert(k.clone(), x.clone());
            }
        }
        v
    };
    let page1 = json!({
        "items": [item(4100, "a", "Night Works", "Mira Halden", 9100, json!({})), item(4200, "t", "Orrin Vale - Low Tide (Dub)", "Deepwell Records", 9200, json!({ "label": "Deepwell Records", "featured_track_duration": 401.5 }))],
        "more_available": true, "last_token": "1796600000:4200:t::",
        "redownload_urls": { "p9100": "https://bandcamp.com/download?from=collection&payment_id=1&sig=MOCKSIG&sitem_id=9100", "p9200": "https://bandcamp.com/download?from=collection&payment_id=2&sig=MOCKSIG&sitem_id=9200" },
        "tracklists": { "a4100": [
            { "id": 4101, "title": "Glass", "artist": "Mira Halden", "track_number": 1, "duration": 312.0 },
            { "id": 4102, "title": "Copper (Extended Mix)", "artist": "Mira Halden", "track_number": 2, "duration": 421.5 },
            { "id": 4103, "title": "Salt", "artist": "Mira Halden", "track_number": 3, "duration": 288.25 }],
          "t4200": [{ "id": 4200, "title": "Orrin Vale - Low Tide (Dub)", "artist": "Orrin Vale", "track_number": 1, "duration": 401.5 }] }
    });
    let page2 = json!({
        "items": [item(4300, "a", "Tomorrow's Rooms", "Sable Fen", 9300, json!({ "is_preorder": true })), item(4400, "a", "Night Works (Vinyl)", "Mira Halden", 9400, json!({ "has_digital_download": false }))],
        "more_available": false, "last_token": "1796500000:4400:a::",
        "redownload_urls": { "p9300": "https://bandcamp.com/download?from=collection&payment_id=3&sig=MOCKSIG&sitem_id=9300" }, "tracklists": {}
    });
    fx.on_fn("POST", "https://bandcamp.com/api/fancollection/1/collection_items", move |req| {
        if !has_cookie(req) {
            return Some(Canned::json(&json!({ "error": true })));
        }
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        let second = body["older_than_token"].as_str().map(|t| t.starts_with("1796600000:4200")).unwrap_or(false);
        Some(Canned::json(if second { &page2 } else { &page1 }))
    });
    let wish = json!({ "items": [item(4500, "t", "Slow Engine", "Juno Marsh", 0, json!({ "purchased": null }))], "more_available": false, "last_token": "1796400000:4500:t::", "tracklists": {} });
    fx.on_fn("POST", "https://bandcamp.com/api/fancollection/1/wishlist_items", move |req| Some(if has_cookie(req) { Canned::json(&wish) } else { Canned::json(&json!({ "error": true })) }));
    let dl_page = |ty: &str, url: &str, size: &str| {
        page_with_blob(&json!({ "identities": { "fan": { "id": 4242 } }, "download_items": [{ "download_type": ty, "title": "x", "downloads": {
            "alac": { "url": url, "size_mb": size, "encoding_name": "alac" }, "flac": { "url": url.replace("enc=alac", "enc=flac"), "size_mb": size, "encoding_name": "flac" },
            "mp3-320": { "url": url.replace("enc=alac", "enc=mp3-320"), "size_mb": "9.1MB", "encoding_name": "mp3-320" } } }] }))
    };
    let (album_page, track_page_dl) = (dl_page("a", ALBUM_URL, "0.2MB"), dl_page("t", TRACK_URL, "0.1MB"));
    fx.on_fn("GET", "https://bandcamp.com/download?from=collection&payment_id=1", move |req| Some(if has_cookie(req) { Canned::new(200, album_page.clone()).header("Content-Type", "text/html") } else { Canned::redirect("https://bandcamp.com/login") }));
    fx.on_fn("GET", "https://bandcamp.com/download?from=collection&payment_id=2", move |req| Some(if has_cookie(req) { Canned::new(200, track_page_dl.clone()).header("Content-Type", "text/html") } else { Canned::redirect("https://bandcamp.com/login") }));
    fx.on("GET", ALBUM_URL, Canned::new(200, album_zip()).header("Content-Type", "application/zip").header("Content-Disposition", "attachment; filename=\"x.zip\"; filename*=UTF-8''Mira%20Halden%20-%20Night%20Works.zip"));
    fx.on("GET", TRACK_URL, Canned::new(200, fake_audio(7, 90_000)).header("Content-Type", "audio/mp4").header("Content-Disposition", "attachment; filename*=UTF-8''Orrin%20Vale%20-%20Low%20Tide%20%28Dub%29.m4a"));

    fx.on_fn("POST", "https://bandcamp.com/api/bcsearch_public_api/1/autocomplete_elastic", |req| {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        let text = body["search_text"].as_str().unwrap_or("").to_lowercase();
        let all = json!([
            { "type": "t", "id": 5001, "name": "Slow Engine", "band_id": 701, "band_name": "Juno Marsh", "album_name": "Engines", "item_url_root": "https://junomarsh.bandcamp.com", "item_url_path": "https://junomarsh.bandcamp.com/track/slow-engine", "img": "https://f4.bcbits.com/img/5001_3.jpg" },
            { "type": "t", "id": 5002, "name": "Juno Marsh - Slow Engine (Ilse Varn Remix)", "band_id": 702, "band_name": "Deepwell Records", "album_name": null, "item_url_root": "https://deepwell.bandcamp.com", "item_url_path": "https://deepwell.bandcamp.com/track/slow-engine-ilse-varn-remix", "img": "https://f4.bcbits.com/img/5002_3.jpg" },
            { "type": "t", "id": 5003, "name": "Slow Engines Of The Sea", "band_id": 703, "band_name": "Other People", "album_name": null, "item_url_root": "https://otherpeople.bandcamp.com", "item_url_path": "https://otherpeople.bandcamp.com/track/slow-engines", "img": null },
            { "type": "b", "id": 701, "name": "Juno Marsh", "item_url_root": "https://junomarsh.bandcamp.com" }
        ]);
        let hits: Vec<Value> = if text.contains("slow engine") { all.as_array().unwrap().clone() } else { Vec::new() };
        Some(Canned::json(&json!({ "auto": { "results": hits, "time_ms": 12 }, "tag": {}, "genre": {} })))
    });
    let crumbs = json!({ "collect_item_cb": "mock-crumb" });
    fx.on("GET", "https://junomarsh.bandcamp.com/track/slow-engine", Canned::new(200, track_page(&tralbum(5001, "Slow Engine", "Juno Marsh", 701, 374.2, Some(1.5), 2), 701, "EUR", &crumbs)));
    fx.on("GET", "https://deepwell.bandcamp.com/track/slow-engine-ilse-varn-remix", Canned::new(200, track_page(&tralbum(5002, "Slow Engine (Ilse Varn Remix)", "Juno Marsh", 702, 412.0, None, 2), 702, "GBP", &crumbs)));
    fx.on("GET", "https://otherpeople.bandcamp.com/track/slow-engines", Canned::new(200, track_page(&tralbum(5003, "Slow Engines Of The Sea", "Other People", 703, 200.0, Some(1.0), 2), 703, "USD", &crumbs)));
    fx.on_fn("POST", "https://junomarsh.bandcamp.com/collect_item_cb", |req| {
        let body = String::from_utf8_lossy(&req.body).into_owned();
        Some(if has_cookie(req) && body.contains("crumb=mock-crumb") && body.contains("item_id=5001") { Canned::json(&json!({ "ok": true })) } else { Canned::json(&json!({ "error": "invalid_crumb" })) })
    });
    fx
}

/// A secret store that is already signed in to the pretend SoundCloud and Bandcamp.
pub fn signed_in() -> Arc<MemoryStore> {
    let store = Arc::new(MemoryStore::new());
    let sc = Credentials {
        client_id: Some("mock-client".into()),
        client_secret: Some("mock-secret".into()),
        redirect_uri: Some(crate::soundcloud::DEFAULT_REDIRECT.into()),
        access_token: Some(SC_TOKEN.into()),
        refresh_token: Some("mock-refresh-1".into()),
        expires_at_ms: Some(crate::now_ms() + 3_600_000),
        username: Some("summit-demo".into()),
        user_id: Some("42".into()),
        profile_url: Some("https://soundcloud.com/summit-demo".into()),
        ..Default::default()
    };
    secrets::save(store.as_ref() as &dyn SecretStore, Service::Soundcloud, &sc).unwrap();
    let bc = Credentials { cookies: bandcamp_cookies(), username: Some("summitdemo".into()), user_id: Some("4242".into()), profile_url: Some("https://bandcamp.com/summitdemo".into()), ..Default::default() };
    secrets::save(store.as_ref() as &dyn SecretStore, Service::Bandcamp, &bc).unwrap();
    store
}

pub fn bandcamp_cookies() -> Vec<Cookie> {
    vec![
        Cookie { name: "identity".into(), value: BC_IDENTITY.into(), domain: ".bandcamp.com".into(), path: "/".into(), expires: None },
        Cookie { name: "js_logged_in".into(), value: "1".into(), domain: ".bandcamp.com".into(), path: "/".into(), expires: None },
        Cookie { name: "unrelated".into(), value: "x".into(), domain: ".example.com".into(), path: "/".into(), expires: None },
    ]
}
