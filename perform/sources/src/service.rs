//! What every service client offers. Sign-in differs per service and lives on the concrete types.

use std::sync::Arc;

use crate::error::{Result, SourceError};
use crate::http::{HttpRequest, Polite};
use crate::model::*;
use crate::secrets::SecretStore;

/// Shared plumbing handed to each client.
#[derive(Clone)]
pub struct Ctx {
    pub http: Arc<Polite>,
    pub secrets: Arc<dyn SecretStore>,
}

/// How to get one item's file.
#[derive(Debug, Clone)]
pub enum Resolved {
    /// Fetch this. `archive`: expect a .zip of the release.
    /// `approx_bytes`: the size the service announces, when it does (for progress before the first byte).
    File { request: HttpRequest, archive: bool, approx_bytes: Option<u64> },
    /// Summit cannot fetch it; the user can, at `url`.
    NeedsYou { url: String, reason: String },
}

pub trait Source: Send + Sync {
    fn service(&self) -> Service;

    /// "Connected as …". Never fails: problems are states. `verify` asks the service (one request); otherwise the
    /// answer comes from what is stored.
    fn account(&self, verify: bool) -> Account;

    /// Forget the session (and tell the service, where it has a way).
    fn sign_out(&self) -> Result<()>;

    /// The lists the user could follow.
    fn collections(&self) -> Result<Vec<Collection>>;

    /// Everything in one list, newest first where the service orders it so.
    fn tracks(&self, collection_id: &str) -> Result<Vec<RemoteTrack>>;

    /// Where the file for an item comes from, right now (links are short-lived: resolve just before fetching).
    fn resolve(&self, track: &RemoteTrack, format: &str) -> Result<Resolved>;

    /// When a resolved file answered with a web page instead of audio: another request to try, if the service has
    /// a "preparing your download" step.
    fn retry_download(&self, _request: &HttpRequest) -> Result<Option<HttpRequest>> {
        Ok(None)
    }

    /// Store search (unranked; `matching::rank` orders it). Services that are not stores return nothing.
    fn search(&self, _q: &FindQuery) -> Result<Vec<StoreMatch>> {
        Ok(Vec::new())
    }

    /// A link that runs this search on the service's own site, for the user's browser.
    fn search_url(&self, _q: &FindQuery) -> Option<String> {
        None
    }

    /// Put a match where the user buys from (cart / wishlist). Only ever called on the user's click.
    fn save_for_purchase(&self, m: &StoreMatch) -> Result<CartOutcome> {
        Ok(CartOutcome::NeedsYou { url: m.url.clone(), reason: format!("Open the page to buy it on {}", self.service().display()) })
    }
}

pub(crate) fn unknown_collection(id: &str) -> SourceError {
    SourceError::Other(format!("unknown list {id}"))
}
