//! Secrets: OAuth tokens, client secrets and session cookies. They live only in the macOS Keychain (one generic
//! password item per service, service name [`KEYCHAIN_SERVICE`]), never in a file, the database, a log, an error
//! message or a method reply. `Debug` for everything here is redacted.
//!
//! Tests and the mock mode use [`MemoryStore`]; nothing in the test suite touches the real Keychain.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{Result, SourceError};
use crate::model::Service;

pub const KEYCHAIN_SERVICE: &str = "com.summit.sources";

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, value: &str) -> Result<()>;
    fn delete(&self, key: &str) -> Result<()>;
    /// "keychain" | "memory": shown in the UI's "why" view.
    fn kind(&self) -> &'static str;
}

#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.map.lock().unwrap().get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.map.lock().unwrap().insert(key.to_string(), value.to_string());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<()> {
        self.map.lock().unwrap().remove(key);
        Ok(())
    }
    fn kind(&self) -> &'static str {
        "memory"
    }
}

/// The login Keychain. Items are generic passwords: service [`KEYCHAIN_SERVICE`], account = the key.
#[cfg(target_os = "macos")]
pub struct KeychainStore;

#[cfg(target_os = "macos")]
impl SecretStore for KeychainStore {
    fn get(&self, key: &str) -> Result<Option<String>> {
        match security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, key) {
            Ok(b) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
            // errSecItemNotFound
            Err(e) if e.code() == -25300 => Ok(None),
            Err(e) => Err(SourceError::Other(format!("Keychain read failed ({})", e.code()))),
        }
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        security_framework::passwords::set_generic_password(KEYCHAIN_SERVICE, key, value.as_bytes())
            .map_err(|e| SourceError::Other(format!("Keychain write failed ({})", e.code())))
    }
    fn delete(&self, key: &str) -> Result<()> {
        match security_framework::passwords::delete_generic_password(KEYCHAIN_SERVICE, key) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()),
            Err(e) => Err(SourceError::Other(format!("Keychain delete failed ({})", e.code()))),
        }
    }
    fn kind(&self) -> &'static str {
        "keychain"
    }
}

/// A browser cookie handed over by the app's sign-in sheet.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub path: String,
    /// Unix seconds; None = session cookie.
    #[serde(default)]
    pub expires: Option<i64>,
}

impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cookie({}=<redacted>)", self.name)
    }
}

/// Everything secret about one service's account. Serialised only into the Keychain.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Credentials {
    /// OAuth app credentials the user supplied (SoundCloud).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cookies: Vec<Cookie>,
    // Not secret, kept with the secrets so "connected as" survives a restart without another round trip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Credentials(client_id: {}, token: {}, cookies: {}, user: {:?})",
            if self.client_id.is_some() { "set" } else { "none" },
            if self.access_token.is_some() { "set" } else { "none" },
            self.cookies.len(),
            self.username
        )
    }
}

impl Credentials {
    pub fn has_session(&self) -> bool {
        self.access_token.is_some() || !self.cookies.is_empty()
    }

    /// A `Cookie:` header for `url`'s host from the stored cookies (domain-suffix match, expired ones dropped).
    pub fn cookie_header(&self, url: &str, now_s: i64) -> Option<String> {
        let h = crate::http::host(url);
        let parts: Vec<String> = self
            .cookies
            .iter()
            .filter(|c| c.expires.map(|e| e > now_s).unwrap_or(true))
            .filter(|c| {
                let d = c.domain.trim_start_matches('.').to_lowercase();
                d.is_empty() || h == d || h.ends_with(&format!(".{d}"))
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("; "))
        }
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.iter().find(|c| c.name == name).map(|c| c.value.as_str())
    }

    /// Forget the session but keep the app registration (client id / secret / redirect).
    pub fn signed_out(&self) -> Credentials {
        Credentials { client_id: self.client_id.clone(), client_secret: self.client_secret.clone(), redirect_uri: self.redirect_uri.clone(), ..Default::default() }
    }
}

pub fn load(store: &dyn SecretStore, service: Service) -> Result<Credentials> {
    match store.get(service.as_str())? {
        Some(s) => Ok(serde_json::from_str(&s).unwrap_or_default()),
        None => Ok(Credentials::default()),
    }
}

pub fn save(store: &dyn SecretStore, service: Service, c: &Credentials) -> Result<()> {
    if *c == Credentials::default() {
        return store.delete(service.as_str());
    }
    store.set(service.as_str(), &serde_json::to_string(c).map_err(|e| SourceError::Other(e.to_string()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_is_redacted() {
        let c = Credentials {
            access_token: Some("TOKEN-SECRET".into()),
            client_secret: Some("CLIENT-SECRET".into()),
            cookies: vec![Cookie { name: "identity".into(), value: "COOKIE-SECRET".into(), domain: ".bandcamp.com".into(), path: "/".into(), expires: None }],
            ..Default::default()
        };
        let d = format!("{c:?} {:?}", c.cookies);
        assert!(!d.contains("SECRET"), "{d}");
    }

    #[test]
    fn cookie_header_respects_domain_and_expiry() {
        let c = Credentials {
            cookies: vec![
                Cookie { name: "identity".into(), value: "a".into(), domain: ".bandcamp.com".into(), path: "/".into(), expires: Some(2_000) },
                Cookie { name: "old".into(), value: "b".into(), domain: ".bandcamp.com".into(), path: "/".into(), expires: Some(500) },
                Cookie { name: "other".into(), value: "c".into(), domain: "example.com".into(), path: "/".into(), expires: None },
            ],
            ..Default::default()
        };
        assert_eq!(c.cookie_header("https://artist.bandcamp.com/track/x", 1_000).as_deref(), Some("identity=a"));
        assert_eq!(c.cookie_header("https://notbandcamp.com/", 1_000), None);
        assert_eq!(c.cookie_header("https://evilbandcamp.com/", 1_000), None);
    }

    #[test]
    fn roundtrip_and_sign_out_keeps_app_registration() {
        let s = MemoryStore::new();
        let c = Credentials { client_id: Some("id".into()), access_token: Some("t".into()), username: Some("me".into()), ..Default::default() };
        save(&s, Service::Soundcloud, &c).unwrap();
        assert_eq!(load(&s, Service::Soundcloud).unwrap(), c);
        let out = c.signed_out();
        assert!(out.client_id.is_some() && out.access_token.is_none() && out.username.is_none());
        save(&s, Service::Soundcloud, &Credentials::default()).unwrap();
        assert!(s.get("soundcloud").unwrap().is_none());
    }
}
