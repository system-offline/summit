//! The one model every service is normalised into. All of it is plain data (serde, snake_case) and none of it is
//! secret: it may be cached on disk, shown in the UI and logged.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Soundcloud,
    Bandcamp,
    Beatport,
}

impl Service {
    pub const ALL: [Service; 3] = [Service::Soundcloud, Service::Bandcamp, Service::Beatport];

    pub fn as_str(self) -> &'static str {
        match self {
            Service::Soundcloud => "soundcloud",
            Service::Bandcamp => "bandcamp",
            Service::Beatport => "beatport",
        }
    }

    pub fn display(self) -> &'static str {
        match self {
            Service::Soundcloud => "SoundCloud",
            Service::Bandcamp => "Bandcamp",
            Service::Beatport => "Beatport",
        }
    }

    pub fn parse(s: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|x| x.as_str() == s)
    }
}

/// How the user signs in to a service (what the app's sign-in sheet has to do).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInKind {
    /// OAuth 2 authorization code + PKCE in the system browser; needs the user's own client id (`auth.configure`).
    Oauth,
    /// The service's own login page in an in-app web view; the session cookies are handed to `auth.set_cookies`.
    WebSession,
    /// Nothing to sign in to (public search only).
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    /// Needs setup first (e.g. no SoundCloud client id yet). `Account::hint` says what.
    NeedsSetup,
    SignedOut,
    Connected,
    /// A session exists but the service rejected it: sign in again.
    Expired,
}

/// "Connected as …" for one service. Never carries a token or cookie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub service: Service,
    pub state: AccountState,
    pub sign_in: SignInKind,
    /// Display name ("connected as …").
    pub username: Option<String>,
    pub profile_url: Option<String>,
    pub avatar_url: Option<String>,
    /// Unix ms the access token expires (OAuth), if known. Refresh is automatic.
    pub expires_at_ms: Option<i64>,
    /// Unix ms the session was last verified against the service.
    pub checked_at_ms: Option<i64>,
    /// What this account can do right now ("read", "download", "search", "cart").
    pub can: Vec<String>,
    /// One plain sentence for the UI when something needs the user (setup, expiry, a degraded mode).
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionKind {
    Likes,
    Playlist,
    /// Bandcamp: everything the fan bought.
    Purchases,
    Wishlist,
    Cart,
}

/// A list on a service the user can choose to follow (SoundCloud likes / a playlist; Bandcamp purchases / wishlist /
/// cart; Beatport cart).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    /// Stable: `soundcloud:likes`, `soundcloud:playlist:<id>`, `bandcamp:purchases`, `bandcamp:wishlist`,
    /// `bandcamp:cart`, `beatport:cart`.
    pub id: String,
    pub service: Service,
    pub kind: CollectionKind,
    pub title: String,
    pub track_count: Option<u32>,
    pub url: Option<String>,
    pub artwork_url: Option<String>,
    /// The user follows this list (`collections.select`); followed lists are the ones `refresh` reads.
    pub selected: bool,
    /// Unix ms of the last successful read, if any.
    pub refreshed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Track,
    /// A whole release (Bandcamp purchases are often albums); `RemoteTrack::album_tracks` lists what is in it.
    Album,
}

/// How (and whether) the user can get the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Availability {
    /// Summit can download it for the user: a Bandcamp purchase.
    Direct,
    /// The uploader offers the file on the track's own page (SoundCloud's Download button). SoundCloud's API terms
    /// forbid apps from saving files, so the user clicks it and the inbox picks the file up.
    OnSite { url: String },
    /// A free download behind a third-party gate (Hypeddit, ToneDen, …) or the artist's own page: needs the user's
    /// clicks. `gate` names the gate when recognised.
    Gated { url: String, gate: Option<String>, label: Option<String> },
    /// The artist links a store. `store`: "bandcamp" | "beatport" | "other".
    Buy { url: String, store: String, label: Option<String> },
    /// In the wishlist or cart: not bought yet.
    NotPurchased { url: String },
    /// A Bandcamp pre-order: bought, not out yet.
    Preorder,
    /// Stream only: no download, no link. `find` searches the stores for it.
    None,
}

impl Availability {
    pub fn is_direct(&self) -> bool {
        matches!(self, Availability::Direct)
    }
}

/// A track inside an album item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AlbumTrack {
    pub remote_id: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub track_number: Option<u32>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<String>,
}

/// One remote item, whatever the service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteTrack {
    /// Stable across refreshes: `soundcloud:track:<id>`, `bandcamp:track:<id>`, `bandcamp:album:<id>`,
    /// `beatport:track:<id>`.
    pub id: String,
    pub service: Service,
    pub kind: ItemKind,
    /// The service's own id (numeric as text).
    pub remote_id: String,
    /// Cleaned title: no "[FREE DL]" decorations, no "Artist - " prefix, the mix name kept in `mix_name` too.
    pub title: String,
    /// The performing artist (for SoundCloud: the metadata artist, else the "Artist - " prefix of the title, else
    /// the uploader).
    pub artist: String,
    /// "Extended Mix", "Someone Remix" …, when the title carries one.
    pub mix_name: Option<String>,
    /// The title exactly as the service has it.
    pub raw_title: String,
    /// SoundCloud uploader / Bandcamp band (may be a label or a channel, not the artist).
    pub uploader: Option<String>,
    pub album: Option<String>,
    pub label: Option<String>,
    pub isrc: Option<String>,
    /// ISO date (YYYY-MM-DD) when known.
    pub release_date: Option<String>,
    pub genre: Option<String>,
    pub duration_ms: Option<u64>,
    pub artwork_url: Option<String>,
    pub permalink_url: String,
    /// When the user liked / bought / added it (ISO 8601), when the service says.
    pub added_at: Option<String>,
    pub availability: Availability,
    /// For `kind: album`.
    #[serde(default)]
    pub album_tracks: Vec<AlbumTrack>,
    /// Ids of the collections it was seen in (filled by the cache, not by the service clients).
    #[serde(default)]
    pub collections: Vec<String>,
}

impl RemoteTrack {
    pub fn make_id(service: Service, kind: ItemKind, remote_id: &str) -> String {
        let k = match kind {
            ItemKind::Track => "track",
            ItemKind::Album => "album",
        };
        format!("{}:{}:{}", service.as_str(), k, remote_id)
    }
}

/// What to search a store for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FindQuery {
    pub artist: String,
    pub title: String,
    #[serde(default)]
    pub mix_name: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub isrc: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

impl FindQuery {
    pub fn from_track(t: &RemoteTrack) -> FindQuery {
        FindQuery {
            artist: t.artist.clone(),
            title: t.title.clone(),
            mix_name: t.mix_name.clone(),
            duration_ms: t.duration_ms,
            isrc: t.isrc.clone(),
            label: t.label.clone(),
        }
    }
}

/// A store's candidate for a track, ranked by `score`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreMatch {
    pub service: Service,
    pub kind: ItemKind,
    pub remote_id: String,
    pub title: String,
    pub artist: String,
    pub mix_name: Option<String>,
    pub album: Option<String>,
    pub label: Option<String>,
    pub isrc: Option<String>,
    pub duration_ms: Option<u64>,
    pub artwork_url: Option<String>,
    pub url: String,
    /// In the store's currency, when known. `Some(0.0)` = free / name your price.
    pub price: Option<f64>,
    pub currency: Option<String>,
    /// 0…1. ≥ 0.85 is a confident match, < 0.5 is probably something else.
    pub score: f32,
    /// Why it scored so, in plain words ("same artist", "title matches", "3 s longer", "different mix").
    pub reasons: Vec<String>,
    /// Opaque, non-secret details the service needs to put this in the cart (band id, item type, price…).
    #[serde(default)]
    pub cart_ref: serde_json::Value,
}

/// What happened when the user asked to put a match in a cart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CartOutcome {
    /// It is in the cart. `cart_url` opens the cart.
    Added { cart_url: Option<String>, cart_count: Option<u32> },
    /// It was already there.
    AlreadyInCart { cart_url: Option<String> },
    /// It is on the user's wishlist on the store (Bandcamp: the cart lives in the browser, the wishlist in the
    /// account). `url` opens the wishlist.
    Wishlisted { url: Option<String> },
    /// Summit could not do it for the user; opening `url` and clicking Buy does. `reason` says why.
    NeedsYou { url: String, reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    /// Waiting for the user (a gated download): open `needs_you.url`, save the file into the inbox.
    NeedsYou,
    /// The files are in the staging folder, checksummed.
    Done,
    /// Handed on by the app (`jobs.mark_imported`): kept as a ledger entry so it is never downloaded again.
    Imported,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeedsYou {
    pub url: String,
    /// Plain words: why Summit cannot do this one alone.
    pub reason: String,
    /// The folder to save the file into (the watched inbox).
    pub save_to: String,
    /// Unix ms the user last opened the link from the app (`jobs.opened`); helps match the file that then arrives.
    pub opened_at_ms: Option<i64>,
}

/// A downloaded file in the staging folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StagedFile {
    /// Absolute path inside the staging folder.
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    /// For album members: the track in the album this file is (by track number / title), when it could be told.
    pub track_number: Option<u32>,
    pub title: Option<String>,
    /// "audio" | "artwork" | "other" (booklets, bonus files).
    pub role: String,
}

/// One item in the download queue. The id is the `RemoteTrack` id, so queueing the same item twice is one job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub track: RemoteTrack,
    /// Requested format ("alac" for Bandcamp; "original" for SoundCloud).
    pub format: String,
    pub state: JobState,
    pub needs_you: Option<NeedsYou>,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    #[serde(default)]
    pub files: Vec<StagedFile>,
    /// Plain-words error for `failed`, with a machine code in `error_code`.
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub attempts: u32,
    /// Unix ms; do not retry before this (rate limits, backoff).
    pub not_before_ms: Option<i64>,
    /// What happened, newest last: the "why" view.
    #[serde(default)]
    pub log: Vec<JobEvent>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobEvent {
    pub at_ms: i64,
    pub what: String,
}

/// An audio file in the inbox that could not be tied to a waiting job with confidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxFile {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub modified_at_ms: i64,
    /// The best guess, if any: (job id, score 0…1).
    pub guess: Option<InboxGuess>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxGuess {
    pub job_id: String,
    pub score: f32,
}

/// Where things go on disk. All Summit-owned; never the music library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folders {
    /// Finished downloads, ready for the app's import step.
    pub staging: String,
    /// The watched inbox: files saved here are claimed (moved into staging).
    pub inbox: String,
    /// Extra folders to watch (e.g. ~/Downloads): matching files are copied, never moved or deleted.
    pub also_watch: Vec<String>,
}
