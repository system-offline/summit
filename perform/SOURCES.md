# Music sources: SoundCloud, Bandcamp, Beatport

`perform/sources` (crate `summit_sources`) is the service layer behind the Downloads page: accounts, what is in
them, a download queue for what the user owns, a watched inbox for what needs their clicks, and store search.
The app reaches it through `sc_call "sources.*"` (method list and shapes: `sources/src/api.rs`).

Researched 2026-12-19 from each service's own documentation, terms and live public pages. No account was used,
so everything that needs a signed-in session is marked **unverified live** and is on the checklist at the end.

## The short version

| | Read | Get the file | Find / save for purchase |
|---|---|---|---|
| **SoundCloud** | Official API, the user's own registered app, OAuth 2.1 + PKCE: likes, playlists | Never through Summit. The user clicks Download (or the artist's free-download link) in their browser; the inbox picks the file up | – |
| **Bandcamp** | The site's own endpoints with the user's session: purchases, wishlist | Purchases download in ALAC (albums unzipped) | Public search, ranked; "save" puts the track on the account's wishlist |
| **Beatport** | – | – | A search link that opens in the browser |

Three things turned out differently from what the feature was asked to do. Each is a deliberate choice, and each
has a cost the user should know:

1. **Summit does not download from SoundCloud, even when the artist enabled downloads.** SoundCloud's API terms
   forbid it outright (quoted below). Such tracks become "needs you" items with a link to the track page.
2. **Summit does not touch the Bandcamp cart.** The cart belongs to a browser cookie, not to the account, so a
   cart filled by Summit would not be the one the user sees in their browser. The wishlist belongs to the
   account, so that is where "save for purchase" goes.
3. **Summit does not search or sign in to Beatport.** Its API is for approved partners only and its website
   answers scripts with a bot check. Summit builds the search link and the browser does the rest.

## SoundCloud

### What is available

- **API:** `https://api.soundcloud.com`, documented at developers.soundcloud.com. It covers everything needed
  to read: `/me`, `/me/likes/tracks`, `/me/playlists`, `/playlists/{urn}/tracks`.
- **Registration:** self-service at `soundcloud.com/you/apps` since May 2026, but only for accounts with an
  **Artist Pro** subscription. Staff have confirmed in the `soundcloud/api` issue tracker that there is no
  exemption for personal apps (#612, #628). The registration page reportedly says DJ applications need explicit
  approval (#629); a read-only tool that compares a DJ's library with their playlists was called "all legit"
  (#634). That is the closest precedent for what Summit does.
- **OAuth:** 2.1, authorization code with PKCE (S256, mandatory). Authorize at
  `https://secure.soundcloud.com/authorize`, token at `https://secure.soundcloud.com/oauth/token`. The client
  secret is required even with PKCE. The redirect must equal the registered one exactly; a custom scheme is
  documented for desktop apps. Access tokens last about an hour; refresh tokens are single-use and rotate.
  The header is `Authorization: OAuth <token>`. `POST /disconnect` revokes the app's tokens for the user.
- **Identifiers:** string URNs (`soundcloud:tracks:123`); numeric ids are deprecated. Summit keeps the URN's
  last part and accepts either form.
- **Track fields used:** `title`, `metadata_artist`, `user.username`, `duration`, `artwork_url`,
  `permalink_url`, `downloadable`, `purchase_url`, `purchase_title`, `label_name`, `isrc`, `genre`,
  `release_year/month/day`, `liked_at`.
- **Rate limits** (per client id): about 100 requests a minute; listing likes counts against 500 requests per
  24 hours. A 5,000-like library is 25 pages, so Summit reads on demand and caches. 429 answers carry
  `Retry-After`.

### Terms

API Terms of Use, effective 30 March 2024, §05:

> Your app must not include file-save functionality, or otherwise designed to cache, download or persistently
> store any User Content.

> … your app must not offer offline access to any User Content including, in the case of audio User Content,
> as permanent downloads or temporary downloads for offline listening, regardless of whether Uploaders have set
> that User Content as allowed to be downloaded on the SoundCloud platform.

§10 also bans "stream ripping, stream capture or similar applications designed to make permanent copies".

So an app may read what the user liked and tell them which tracks offer a download. It may not fetch the file.

### What Summit does

- The user registers their own app and pastes its client ID and secret into Summit once; both go to the
  Keychain. Redirect to register: `summit://soundcloud/callback`. No client id ships in the repo.
- Sign-in runs in the system browser sheet (`ASWebAuthenticationSession`), so the user is usually already signed
  in and Summit never sees the password.
- Each track is classified (`Availability`):
  - `on_site`: the uploader enabled downloads. The user clicks Download on the track page.
  - `gated`: `purchase_url` points at a known gate (Hypeddit, ToneDen, Fanlink, Click.DJ, Feature.fm, The Artist
    Union, …) or its title says "free download". The gate list is a starting list, not from SoundCloud.
  - `buy`: a store link (`store`: bandcamp, beatport, other).
  - `none`: stream only. `find` looks for it in the stores.
- Queueing any of these makes a **"needs you"** job: a link, a plain reason, and the inbox folder. Summit never
  requests a gate, a download or a stream URL (a test asserts this).
- Signing out calls `/disconnect` and removes what was read from SoundCloud from the cache, as the terms ask.

### What may break, and how it degrades

- **No Artist Pro, or the app is refused:** SoundCloud stays at "needs setup" with the reason shown. Nothing
  else is affected. There is no terms-respecting way around this.
- **`api-v2.soundcloud.com`** (the website's internal API) would work without registration. It is not used:
  the terms forbid scraping and using another client's id, and it changes without notice.
- **A token is revoked:** the account shows "expired" and asks to sign in again.

## Bandcamp

### What is available

There is no fan API (bandcamp.com/developer covers labels and merchants). The website's own endpoints, with the
session cookie of a signed-in fan:

| Purpose | Endpoint | Source |
|---|---|---|
| Who am I | `GET bandcamp.com/api/fan/2/collection_summary` (logged out: 200 with `{"error":true}`) | live (logged out), open-source clients |
| Purchases / wishlist | `POST bandcamp.com/api/fancollection/1/collection_items` / `wishlist_items`, body `{fan_id, older_than_token, count}` | open-source clients and their fixtures |
| A purchase's files | the "redownload" page (`bandcamp.com/download?…&sig=…`): `#pagedata` blob → `download_items[0].downloads[format].url` | open-source clients |
| "Preparing" step | same URL with `/statdownload/` | open-source clients |
| Search | `POST bandcamp.com/api/bcsearch_public_api/1/autocomplete_elastic` (no session needed) | live |
| Track details | the public track page: `data-tralbum`, ld+json, `#pagedata.item_sellers` | live |
| Wishlist add | `POST <band>.bandcamp.com/collect_item_cb` with a page crumb | the site's own JavaScript |

Formats offered for a purchase: `alac`, `flac`, `aiff-lossless`, `wav`, `mp3-320`, `mp3-v0`, `aac-hi`,
`vorbis`. An album arrives as a zip, a single track as one file. The final file link is signed and needs no
cookies. Bandcamp exposes no checksum, only `Content-Length`.

The session is the `identity` cookie on `.bandcamp.com`. The cart is keyed to a separate browser cookie
(`cart_client_id`), not to the account.

### Terms

- Terms of Use (7 May 2026): "A user that has a user account ('Fan Account') will also be permitted to
  redownload any previously purchased Content from an Artist", and "we encourage you to promptly download any
  Content you purchase through the Site to your own devices".
- Acceptable Use policy (10 June 2026), which the terms incorporate: "Not to scrape any text, media, or other
  data or content from the site, including through the use of scripts, robots, bots, spiders, scrapers,
  crawlers, or other automated means".
- `robots.txt` disallows `/api/`, `/cart/`, `/search` and `/*_cb$` for crawlers.
- Since about August 2026 some non-browser clients get a Fastly "Client Challenge" page instead of data.

**This is a grey area and the user should decide with that in view.** Redownloading one's own purchases is an
explicit right. Doing it with a program rather than by clicking is against the letter of the Acceptable Use
policy, and the endpoints are ones crawlers are asked to avoid. The realistic risk is that Bandcamp blocks the
requests, or acts on the account.

### What Summit does, and how it keeps the footprint small

- Sign-in is Bandcamp's own login page in an in-memory web view; the cookies it ends with go to the Keychain.
- Only the signed-in user's own account is read, only when they ask (refresh, download), one request at a
  time, at most about one per second, with `Retry-After` honoured.
- Requests leave through the system's network stack (`URLSession`), not a scripted client.
- Only purchases are downloaded. Wishlist items and pre-orders are listed, never fetched.
- Signed redownload links are held in memory only: never in the cache, the log or an error.
- A bot-check page is recognised and reported as `browser_check`; nothing tries to get past it.
- Search uses the public endpoint without any cookie; the best four hits have their public page read for
  length, price and ISRC.
- "Save for purchase" adds the track to the account's wishlist, on the user's click only. If Bandcamp does not
  accept it, the user gets the page link instead. The cart is never touched.

### What may break, and how it degrades

- **Bandcamp changes a page or blocks scripted access:** the job fails with `service_changed` or
  `browser_check`. The fully manual route always works: download the purchase in the browser and save the zip
  into the inbox; Summit unzips and stages it like its own download.
- **A redownload link wants e-mail confirmation:** the job becomes "needs you" with the reason.
- **Free and name-your-price items** are classified only (`cart_ref.free`); nothing automates them.

## Beatport

### What is available

- **API v4** exists (`api.beatport.com/v4`), but the terms say: "The Beatport API is a service that allows
  pre-approved licensees…", "You must apply for access", and "All calls to the Beatport API must reference the
  API Key issued to you as an approved licensee". There is no self-service registration.
- Open-source tools borrow the client id of Beatport's own documentation page, or have the user paste a token
  copied from the browser. Both use a client not issued to the user, so both fall outside those terms.
- Cart endpoints exist (`/v4/my/carts/` answers 401 without a token) but are not in the public specification;
  no public client documents the request.
- The website search (`beatport.com/search/tracks?q=…`) answered a plain request with a Cloudflare challenge
  (HTTP 403). Its `robots.txt` disallows automated agents.

### What Summit does

`find` returns a Beatport search link for the track (artist, title, mix name, no brackets: Beatport refuses
queries with several bracket pairs). It opens in the user's browser, where they are signed in and one click from
the cart. Summit sends Beatport nothing.

### If this should ever do more

Either option is the user's call, and neither is built:

- **Ask Beatport for partner access.** The only sanctioned route to search and cart from an app.
- **Paste a token from the documentation page.** Gives ranked matches by ISRC and title. Outside Beatport's
  API terms; tokens last about ten minutes; add-to-cart would still be unverified.

## Accounts and secrets

- One Keychain item per service: generic password, service `com.summit.sources`, account `soundcloud` /
  `bandcamp`. It holds the client id and secret, tokens, cookies, and the display name.
- Secrets exist nowhere else. Tests assert that no file under the data folder and no method reply contains a
  token, cookie, client secret or signed link; `Debug` output of credentials is redacted; errors carry host and
  path only, never a query string.
- Redirects are followed by hand, and `Authorization` / `Cookie` are dropped when a redirect leaves the site.
  A SoundCloud `next_href` that points anywhere but `api.soundcloud.com` is refused.
- Refresh tokens rotate: the new one is stored before anything else can fail, and one refresh runs at a time.
- The app's builds are ad-hoc signed, so macOS may ask once per new build whether Summit may read its own
  Keychain items ("Always Allow" stops it for that build).
- Mock mode (`SUMMIT_SOURCES_MOCK=1`): a pretend world with invented artists, an in-memory secret store and its
  own data folder (`<data>/sources-mock`). For UI work and screenshots; it never touches the Keychain or the
  network.

## The model

Everything is normalised into `RemoteTrack` (`sources/src/model.rs`): a stable id
(`soundcloud:track:<id>`, `bandcamp:album:<id>`), cleaned `title` / `artist` / `mix_name` plus the `raw_title`,
`uploader`, `album`, `label`, `isrc`, `release_date`, `duration_ms`, `artwork_url`, `permalink_url`, `added_at`,
`availability`, and for albums the `album_tracks`. `sources.tracks` adds `match_key` (folded
"artist|title|mix") for comparing with the library; `sources.match_key` makes the same key for a library track.

Title clean-up and match scoring live in `sources/src/matching.rs`: promotion in brackets is dropped
("[FREE DL]", "PREMIERE:", catalogue numbers), "Artist - Title" is split, the mix name is pulled out.
A score weighs title, artist, mix and length; a different mix or a length off by more than a few seconds pulls
a textual match well below a confident one, and each score comes with its reasons in plain words.

## Downloads

**In the app, Bandcamp purchases are "manual zip" (user decision, 2026-12-19).** `Config::bandcamp_automatic` is
false for the app (`Config::for_app`, and the app's mock mode): queueing a purchase makes a "needs you" job that
points at the item's own page, nothing is requested from Bandcamp, and the zip or file the user saves is picked up
from the inbox, unpacked and staged (`tests/manual_zip.rs`). The automatic downloader described below still exists
and is exercised by this crate's tests (`Config::in_dir`), but no app path reaches it and no method turns it on.

State is one JSON file, `<data>/sources/state.json`, written atomically. A job's id is the item's id.

- **Idempotent:** queueing twice is one job. A finished job is left alone; one the app marked imported stays as
  a ledger entry and is never fetched again, even after its files moved on. Unzipping or re-fetching the same
  content lands on the same files; different content with the same name gets " (2)".
- **Resumable:** a partial file is continued with `Range` when the total length is known and still matches;
  otherwise it starts over. A job interrupted by quitting the app goes back in line.
- **Checked:** the size must equal `Content-Length`; zip members are CRC-checked while unpacking; every staged
  file gets a SHA-256. A web page arriving instead of a file is never saved as music.
- **Polite:** one transfer at a time; rate limits wait as long as the service asked; network errors back off
  and retry up to five times; everything else fails with a plain reason and a machine code.
- **Staging:** `<data>/sources/staging/<service>/…` by default: `Artist - Album/NN Title.m4a` for albums (the
  names Bandcamp gives, with artwork), the server's file name for single tracks. Tags and embedded artwork are
  untouched: files are never rewritten.
- **Needs you:** the job carries the link, the reason and the inbox folder. `sources.jobs.opened` records that
  the user opened the link.
- **Inbox:** `~/Downloads/Summit Inbox` by default. Audio and zip files there are matched to waiting jobs by
  name; a clear, unambiguous match is moved into staging and finishes the job. Anything else is listed with a
  best guess for the user to assign.
- **Also watched:** `~/Downloads` by default, more carefully. Only files that arrived after the user opened a
  link from Summit are considered, the match must be stronger, and the file is copied, never moved or deleted.
- **Guard:** any folder under `~/Music`, anything named "Automatically Add to…", and rekordbox's folders are
  refused as staging or inbox. Clean-up deletes only files inside the staging folder.

The hand-off to Apple Music is not done here: the Downloads page does that on the user's click and then calls
`sources.jobs.mark_imported`.

## Checklist: what needs the user's sign-in to verify

None of this could be exercised without an account. Each line is one thing to try in the app.

**SoundCloud** (needs an Artist Pro plan to register an app)

1. Register an app at soundcloud.com/you/apps with redirect `summit://soundcloud/callback`; paste its ID and
   secret. Expect "signed out", then sign in. Unknown: whether the registration form accepts a custom scheme,
   and whether it asks about DJ applications.
2. After sign-in: "connected as <name>". Unknown: that the browser sheet returns to Summit on the redirect.
3. Follow Likes and one playlist; refresh. Compare the count with the website, and check a track you know is
   downloadable shows as such.
4. Leave it an hour and refresh again (token refresh).

**Bandcamp**

5. Sign in through the sheet. Expect "connected as <name>". Unknown: that the `identity` cookie alone is
   accepted, and that no bot check appears.
6. Follow Purchases; refresh. Compare the count with the collection page.
7. Download one single track and one album in ALAC. Check the files play and carry tags and artwork.
8. Follow Wishlist; refresh.
9. Find a SoundCloud track and "save" a Bandcamp match. Check it appears on the wishlist. This request shape
   was read from the site's JavaScript and has never been sent.

**Inbox**

10. Queue a SoundCloud track with a free download, open its link from the app, save the file. Expect it to be
    picked up within a few seconds. macOS will ask once whether Summit may read the Downloads folder.
