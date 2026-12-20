//! Summit's music sources: SoundCloud, Bandcamp and Beatport accounts, what is in them, an entitled-only download
//! queue with a watched inbox, and store search + cart. Design, findings and terms notes: `perform/SOURCES.md`.
//!
//! The app talks to this through `sc_call "sources.*"` (`api.rs`). Everything runs offline against fixtures
//! (`http::FixtureHttp`, `mock.rs`); no test touches the network or the Keychain.

pub mod api;
pub mod bandcamp;
pub mod beatport;
pub mod error;
pub mod files;
pub mod html;
pub mod http;
pub mod hub;
pub mod matching;
pub mod mock;
pub mod model;
pub mod secrets;
pub mod service;
pub mod soundcloud;

pub use error::{Result, SourceError};
pub use hub::{Config, Hub};
pub use model::*;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
