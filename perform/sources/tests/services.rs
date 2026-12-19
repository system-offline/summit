//! The service clients against the pretend world (`mock.rs`). No network, no Keychain.

use std::sync::Arc;

use serde_json::json;
use summit_sources::bandcamp::{self, Bandcamp};
use summit_sources::http::{Canned, FixtureHttp, Pace, Polite};
use summit_sources::mock;
use summit_sources::secrets::{self, Credentials, MemoryStore, SecretStore};
use summit_sources::service::{Ctx, Resolved, Source};
use summit_sources::soundcloud::Soundcloud;
use summit_sources::*;

fn ctx(fx: &Arc<FixtureHttp>, store: &Arc<MemoryStore>) -> Ctx {
    Ctx { http: Arc::new(Polite::new(fx.clone(), Pace::none())), secrets: store.clone() }
}

fn secret_text(store: &MemoryStore, s: Service) -> String {
    store.get(s.as_str()).unwrap().unwrap_or_default()
}

#[test]
fn soundcloud_sign_in_with_pkce() {
    let (fx, store) = (mock::fixtures(), Arc::new(MemoryStore::new()));
    let sc = Soundcloud::new(ctx(&fx, &store));
    let a = sc.account(false);
    assert_eq!(a.state, AccountState::NeedsSetup);
    assert!(a.hint.unwrap().contains("soundcloud.com/you/apps"));
    assert!(matches!(sc.begin(), Err(SourceError::NeedsSetup(..))));

    assert_eq!(sc.configure(" my-client ", "my-secret", None).unwrap().state, AccountState::SignedOut);
    let start = sc.begin().unwrap();
    assert!(start.authorize_url.starts_with("https://secure.soundcloud.com/authorize?client_id=my-client&redirect_uri=summit%3A%2F%2Fsoundcloud%2Fcallback&response_type=code&code_challenge="));
    assert!(start.authorize_url.contains("code_challenge_method=S256"));
    assert!(!start.authorize_url.contains("my-secret"), "the secret never goes in a URL");
    assert_eq!(start.callback_scheme, "summit");
    let state = start.authorize_url.split("state=").nth(1).unwrap().to_string();

    // A callback with the wrong state is refused, and the attempt is spent.
    assert!(sc.complete("summit://soundcloud/callback?code=abc&state=forged").is_err());
    assert!(sc.complete(&format!("summit://soundcloud/callback?code=abc&state={state}")).is_err(), "a spent attempt cannot be replayed");

    let start = sc.begin().unwrap();
    let state = start.authorize_url.split("state=").nth(1).unwrap().to_string();
    let acct = sc.complete(&format!("summit://soundcloud/callback?code=the-code&state={state}")).unwrap();
    assert_eq!((acct.state, acct.username.as_deref()), (AccountState::Connected, Some("summit-demo")));
    assert!(acct.expires_at_ms.unwrap() > now_ms());

    let token_req = fx.requests().into_iter().find(|r| r.url.ends_with("/oauth/token")).unwrap();
    let body = String::from_utf8(token_req.body).unwrap();
    for part in ["grant_type=authorization_code", "code=the-code", "client_secret=my-secret", "code_verifier=", "redirect_uri=summit%3A%2F%2Fsoundcloud%2Fcallback"] {
        assert!(body.contains(part), "{part}");
    }
    // The verifier sent matches the challenge shown.
    let verifier = body.split("code_verifier=").nth(1).unwrap().split('&').next().unwrap();
    assert!(start.authorize_url.contains(&format!("code_challenge={}", summit_sources::soundcloud::pkce_challenge(verifier))));

    // Sign out: tells SoundCloud, forgets the tokens, keeps the app registration.
    sc.sign_out().unwrap();
    assert_eq!(fx.count("https://api.soundcloud.com/disconnect"), 1);
    let c = secrets::load(store.as_ref(), Service::Soundcloud).unwrap();
    assert!(c.access_token.is_none() && c.refresh_token.is_none() && c.client_id.is_some());
    assert_eq!(sc.account(false).state, AccountState::SignedOut);
    sc.forget_app().unwrap();
    assert!(store.get("soundcloud").unwrap().is_none());
}

#[test]
fn soundcloud_reads_likes_and_playlists() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let sc = Soundcloud::new(ctx(&fx, &store));
    let lists = sc.collections().unwrap();
    assert_eq!(lists.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["soundcloud:likes", "soundcloud:playlist:9001", "soundcloud:playlist:9002"]);
    assert_eq!(lists[1].title, "To play out");

    let likes = sc.tracks("soundcloud:likes").unwrap();
    assert_eq!(likes.len(), 5, "both pages");
    let t = &likes[0];
    assert_eq!((t.id.as_str(), t.artist.as_str(), t.title.as_str(), t.mix_name.as_deref()), ("soundcloud:track:1001", "Kessler Roe", "Ravine", Some("Tam Vire Remix")));
    assert_eq!(t.uploader.as_deref(), Some("Night Signal"));
    assert!(matches!(&t.availability, Availability::OnSite { url } if url.starts_with("https://soundcloud.com/")), "downloadable = the user clicks Download on the page");
    assert_eq!(t.artwork_url.as_deref(), Some("https://i1.sndcdn.com/artworks-1001-t500x500.jpg"));
    assert_eq!(t.added_at.as_deref(), Some("2026-12-12T10:00:00Z"));
    assert!(matches!(&likes[1].availability, Availability::Gated { gate: Some(g), .. } if g == "Hypeddit"));
    assert_eq!((likes[1].artist.as_str(), likes[1].title.as_str()), ("Mira Halden", "Copper"));
    assert_eq!(likes[2].availability, Availability::None);
    assert!(matches!(&likes[3].availability, Availability::Buy { store, .. } if store == "bandcamp"));
    assert_eq!((likes[4].title.as_str(), likes[4].label.as_deref(), likes[4].isrc.as_deref()), ("Under Glass", Some("Deepwell Records"), Some("GBXXX2600005")));

    let pl = sc.tracks("soundcloud:playlist:9001").unwrap();
    assert_eq!(pl.len(), 2);
    assert!(matches!(&pl[1].availability, Availability::Buy { store, .. } if store == "beatport"));
    assert!(sc.tracks("soundcloud:playlist:../../me").is_err());

    // Never a download through the API: every resolvable item is a "needs you" link.
    assert!(matches!(sc.resolve(&likes[0], "original").unwrap(), Resolved::NeedsYou { .. }));
    assert!(matches!(sc.resolve(&likes[2], "original"), Err(SourceError::NotAvailable(_))));
    assert!(!fx.requests().iter().any(|r| r.url.contains("/download") || r.url.contains("/stream")));
}

#[test]
fn soundcloud_refreshes_a_rejected_token_once_and_stores_the_new_one() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let mut c = secrets::load(store.as_ref(), Service::Soundcloud).unwrap();
    c.access_token = Some("stale".into());
    secrets::save(store.as_ref(), Service::Soundcloud, &c).unwrap();
    let sc = Soundcloud::new(ctx(&fx, &store));
    assert_eq!(sc.account(true).state, AccountState::Connected);
    let c = secrets::load(store.as_ref(), Service::Soundcloud).unwrap();
    assert_eq!(c.access_token.as_deref(), Some(mock::SC_TOKEN));
    assert_eq!(c.refresh_token.as_deref(), Some("mock-refresh-2"), "the rotated refresh token is the one kept");
    assert_eq!(fx.count("https://secure.soundcloud.com/oauth/token"), 1);

    // A refresh that is refused = expired, with a plain hint.
    fx.on_first("POST", "https://secure.soundcloud.com/oauth/token", Canned::new(400, "{\"error\":\"invalid_grant\"}"));
    let mut c = secrets::load(store.as_ref(), Service::Soundcloud).unwrap();
    c.access_token = Some("stale-again".into());
    secrets::save(store.as_ref(), Service::Soundcloud, &c).unwrap();
    let a = sc.account(true);
    assert_eq!(a.state, AccountState::Expired);
    assert!(matches!(sc.tracks("soundcloud:likes"), Err(SourceError::AuthExpired(_))));
}

#[test]
fn soundcloud_token_never_follows_a_link_off_the_api_host() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    fx.on_first("GET", "https://api.soundcloud.com/me/likes/tracks", Canned::json(&json!({ "collection": [], "next_href": "https://evil.example/steal?x=1" })));
    let sc = Soundcloud::new(ctx(&fx, &store));
    assert!(matches!(sc.tracks("soundcloud:likes"), Err(SourceError::Parse(_))));
    assert_eq!(fx.count("https://evil.example"), 0);
}

#[test]
fn bandcamp_sign_in_takes_only_its_own_cookies() {
    let (fx, store) = (mock::fixtures(), Arc::new(MemoryStore::new()));
    let bc = Bandcamp::new(ctx(&fx, &store));
    assert_eq!(bc.account(false).state, AccountState::SignedOut);
    assert!(matches!(bc.collections(), Err(SourceError::NotConnected(_))));
    let a = bc.set_cookies(mock::bandcamp_cookies()).unwrap();
    assert_eq!((a.state, a.username.as_deref(), a.profile_url.as_deref()), (AccountState::Connected, Some("summitdemo"), Some("https://bandcamp.com/summitdemo")));
    let stored = secret_text(&store, Service::Bandcamp);
    assert!(stored.contains("identity") && !stored.contains("unrelated"));

    // A dead session: nothing stored, clear error.
    let store2 = Arc::new(MemoryStore::new());
    let bc2 = Bandcamp::new(ctx(&fx, &store2));
    let mut dead = mock::bandcamp_cookies();
    dead[0].value = "expired".into();
    assert!(matches!(bc2.set_cookies(dead), Err(SourceError::AuthExpired(_))));
    assert!(store2.get("bandcamp").unwrap().is_none());

    // Later expiry shows as a state, not an error.
    let mut c = secrets::load(store.as_ref(), Service::Bandcamp).unwrap();
    c.cookies[0].value = "expired".into();
    secrets::save(store.as_ref(), Service::Bandcamp, &c).unwrap();
    assert_eq!(bc.account(true).state, AccountState::Expired);
    bc.sign_out().unwrap();
    assert!(store.get("bandcamp").unwrap().is_none());
}

#[test]
fn bandcamp_reads_purchases_and_wishlist() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let bc = Bandcamp::new(ctx(&fx, &store));
    let p = bc.tracks("bandcamp:purchases").unwrap();
    assert_eq!(p.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["bandcamp:album:4100", "bandcamp:track:4200", "bandcamp:album:4300"], "two pages; the vinyl-only item is left out");
    let album = &p[0];
    assert_eq!((album.kind, album.title.as_str(), album.artist.as_str()), (ItemKind::Album, "Night Works", "Mira Halden"));
    assert_eq!(album.album_tracks.len(), 3);
    assert_eq!((album.album_tracks[1].title.as_str(), album.album_tracks[1].duration_ms), ("Copper (Extended Mix)", Some(421_500)));
    assert_eq!(album.added_at.as_deref(), Some("2026-12-07T01:34:59Z"));
    assert_eq!(album.artwork_url.as_deref(), Some("https://f4.bcbits.com/img/a0000037100_10.jpg"));
    assert_eq!(album.availability, Availability::Direct);
    let track = &p[1];
    assert_eq!((track.artist.as_str(), track.title.as_str(), track.mix_name.as_deref(), track.label.as_deref(), track.duration_ms), ("Orrin Vale", "Low Tide", Some("Dub"), Some("Deepwell Records"), Some(401_500)));
    assert_eq!(p[2].availability, Availability::Preorder);
    // Signed links stay out of what gets cached.
    assert!(!serde_json::to_string(&p).unwrap().contains("MOCKSIG"));

    let w = bc.tracks("bandcamp:wishlist").unwrap();
    assert_eq!(w.len(), 1);
    assert!(matches!(&w[0].availability, Availability::NotPurchased { url } if url.contains("junomarsh")));
}

#[test]
fn bandcamp_resolves_a_purchase_in_the_asked_format() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let bc = Bandcamp::new(ctx(&fx, &store));
    let p = bc.tracks("bandcamp:purchases").unwrap();
    match bc.resolve(&p[0], "alac").unwrap() {
        Resolved::File { request, archive, approx_bytes } => {
            assert_eq!(request.url, mock::ALBUM_URL);
            assert!(archive);
            assert!(request.header_value("cookie").is_none(), "the signed file link gets no cookies");
            assert_eq!(approx_bytes, Some(209_715));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(bc.resolve(&p[1], "flac").unwrap(), Resolved::File { request, archive: false, .. } if request.url.contains("enc=flac")));
    assert!(matches!(bc.resolve(&p[1], "wav"), Err(SourceError::NotAvailable(m)) if m.contains("alac, flac, mp3-320")));
    assert!(matches!(bc.resolve(&p[1], "midi"), Err(SourceError::Unsupported(_))));

    // A fresh client (after a restart) has no links in memory: it re-reads the purchases to find this one.
    let bc2 = Bandcamp::new(ctx(&fx, &store));
    assert!(matches!(bc2.resolve(&p[1], "alac").unwrap(), Resolved::File { .. }));
    // Something that is not a purchase cannot be resolved.
    let w = bc.tracks("bandcamp:wishlist").unwrap();
    assert!(matches!(bc2.resolve(&w[0], "alac"), Err(SourceError::NotAvailable(_))));
}

#[test]
fn bandcamp_bot_check_is_named_not_parsed() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    fx.on_first("POST", "https://bandcamp.com/api/fancollection/1/collection_items", Canned::new(200, "<html><head><title>Client Challenge</title></head></html>"));
    let bc = Bandcamp::new(ctx(&fx, &store));
    let e = bc.tracks("bandcamp:purchases").unwrap_err();
    assert_eq!(e.code(), "browser_check");
    assert!(bandcamp::is_challenge("<script src=\"/_fs-ch-abc/script.js\">"));
}

#[test]
fn bandcamp_search_ranks_and_reads_details() {
    let (fx, store) = (mock::fixtures(), Arc::new(MemoryStore::new()));
    let bc = Bandcamp::new(ctx(&fx, &store));
    let q = FindQuery { artist: "Juno Marsh".into(), title: "Slow Engine".into(), duration_ms: Some(373_000), ..Default::default() };
    let found = matching::rank(&q, bc.search(&q).unwrap());
    assert_eq!(found[0].remote_id, "5001");
    assert!(found[0].score > 0.9, "{:?}", found[0]);
    assert_eq!((found[0].duration_ms, found[0].price, found[0].currency.as_deref()), (Some(374_200), Some(1.5), Some("EUR")));
    assert_eq!(found[0].cart_ref["purchasable"], true);
    let remix = found.iter().find(|m| m.remote_id == "5002").unwrap();
    assert_eq!((remix.artist.as_str(), remix.mix_name.as_deref()), ("Juno Marsh", Some("Ilse Varn Remix")));
    assert!(remix.score < 0.7 && remix.reasons.iter().any(|r| r.contains("Ilse Varn Remix")), "{remix:?}");
    assert_eq!(remix.cart_ref["free"], true, "name your price from zero");
    assert!(found.iter().all(|m| m.kind == ItemKind::Track), "bands are not matches");
    // Search is public: no cookie was sent anywhere.
    assert!(fx.requests().iter().all(|r| r.header_value("cookie").is_none()));
    assert_eq!(bc.search_url(&q).unwrap(), "https://bandcamp.com/search?q=Juno%20Marsh%20Slow%20Engine&item_type=t");
}

#[test]
fn bandcamp_saves_to_the_wishlist_or_hands_back_the_link() {
    let (fx, store) = (mock::fixtures(), mock::signed_in());
    let bc = Bandcamp::new(ctx(&fx, &store));
    let q = FindQuery { artist: "Juno Marsh".into(), title: "Slow Engine".into(), ..Default::default() };
    let found = matching::rank(&q, bc.search(&q).unwrap());
    fx.clear_log();
    assert_eq!(bc.save_for_purchase(&found[0]).unwrap(), CartOutcome::Wishlisted { url: Some("https://bandcamp.com/summitdemo/wishlist".into()) });
    let post = fx.requests().into_iter().find(|r| r.method == "POST").unwrap();
    assert_eq!(post.url, "https://junomarsh.bandcamp.com/collect_item_cb");
    assert_eq!(String::from_utf8(post.body).unwrap(), "fan_id=4242&item_id=5001&item_type=track&band_id=701&crumb=mock-crumb");
    assert!(!fx.requests().iter().any(|r| r.url.contains("/cart")), "the cart is never touched");

    // No fixture accepts the remix: the user gets the page link instead of an error.
    let remix = found.iter().find(|m| m.remote_id == "5002").unwrap();
    assert!(matches!(bc.save_for_purchase(remix).unwrap(), CartOutcome::NeedsYou { url, .. } if url == remix.url));
    // Signed out: also a link.
    let anon = Bandcamp::new(ctx(&fx, &Arc::new(MemoryStore::new())));
    assert!(matches!(anon.save_for_purchase(&found[0]).unwrap(), CartOutcome::NeedsYou { .. }));
}

#[test]
fn stored_credentials_roundtrip_only_through_the_store() {
    let store = mock::signed_in();
    let c: Credentials = secrets::load(store.as_ref(), Service::Bandcamp).unwrap();
    assert_eq!(c.cookie("identity"), Some(mock::BC_IDENTITY));
    assert_eq!(store.kind(), "memory");
}
