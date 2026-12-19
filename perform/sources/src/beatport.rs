//! Beatport: links only.
//!
//! Beatport's API is for approved partners (its terms: "All calls to the Beatport API must reference the API Key
//! issued to you as an approved licensee"), and its website answers scripts with a browser check. So Summit does
//! not sign in to Beatport, does not read its search results and does not touch its cart: `find` hands the app a
//! search link that opens in the user's browser, where they are signed in and one click from the cart.
//! See `perform/SOURCES.md` for the options if that ever changes.

use crate::error::Result;
use crate::http::pct;
use crate::matching;
use crate::model::*;
use crate::service::{unknown_collection, Resolved, Source};

const S: Service = Service::Beatport;

#[derive(Default)]
pub struct Beatport;

impl Beatport {
    pub fn new() -> Beatport {
        Beatport
    }
}

/// Beatport's search refuses queries with more than one pair of brackets; `search_text` has none.
pub fn search_link(q: &FindQuery) -> String {
    let text: String = matching::search_text(q).chars().filter(|c| !matches!(c, '(' | ')' | '[' | ']')).collect();
    format!("https://www.beatport.com/search/tracks?q={}", pct(&text))
}

impl Source for Beatport {
    fn service(&self) -> Service {
        S
    }

    fn account(&self, _verify: bool) -> Account {
        Account {
            service: S,
            state: AccountState::Connected,
            sign_in: SignInKind::None,
            username: None,
            profile_url: None,
            avatar_url: None,
            expires_at_ms: None,
            checked_at_ms: None,
            can: vec!["search_link".into()],
            hint: Some("Beatport searches open in your browser: its API is for approved partners only".into()),
        }
    }

    fn sign_out(&self) -> Result<()> {
        Ok(())
    }

    fn collections(&self) -> Result<Vec<Collection>> {
        Ok(Vec::new())
    }

    fn tracks(&self, collection_id: &str) -> Result<Vec<RemoteTrack>> {
        Err(unknown_collection(collection_id))
    }

    fn resolve(&self, track: &RemoteTrack, _format: &str) -> Result<Resolved> {
        Ok(Resolved::NeedsYou { url: track.permalink_url.clone(), reason: "Buy it on Beatport, then save the file".into() })
    }

    fn search_url(&self, q: &FindQuery) -> Option<String> {
        Some(search_link(q))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_link_is_plain_text() {
        let q = FindQuery { artist: "Kessler".into(), title: "Ravine (Tom VR Remix) [FREE DL]".into(), ..Default::default() };
        assert_eq!(search_link(&q), "https://www.beatport.com/search/tracks?q=Kessler%20Ravine%20Tom%20VR%20Remix");
    }
}
