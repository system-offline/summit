//! Errors. Messages are plain words for the UI and never contain a token, cookie, or a URL's query string.

use crate::model::Service;

#[derive(Debug, Clone, PartialEq)]
pub enum SourceError {
    /// Setup is missing (e.g. no SoundCloud client id).
    NeedsSetup(Service, String),
    NotConnected(Service),
    /// The service rejected the session / token and it could not be refreshed.
    AuthExpired(Service),
    /// The site answered with a browser check instead of data (bot protection).
    Challenge(Service),
    RateLimited { service: Option<Service>, retry_after_s: u64 },
    /// An HTTP status that is not handled. `at` is host + path only.
    Http { status: u16, at: String },
    /// Network unreachable, TLS, timeout.
    Network(String),
    /// The service answered in a shape we do not understand (it changed).
    Parse(String),
    Io(String),
    /// The user is not entitled to this file, or the service does not offer it.
    NotAvailable(String),
    Unsupported(String),
    Cancelled,
    Other(String),
}

pub type Result<T> = std::result::Result<T, SourceError>;

impl SourceError {
    /// Machine code for the UI to branch on.
    pub fn code(&self) -> &'static str {
        match self {
            SourceError::NeedsSetup(..) => "needs_setup",
            SourceError::NotConnected(_) => "not_connected",
            SourceError::AuthExpired(_) => "auth_expired",
            SourceError::Challenge(_) => "browser_check",
            SourceError::RateLimited { .. } => "rate_limited",
            SourceError::Http { .. } => "http",
            SourceError::Network(_) => "network",
            SourceError::Parse(_) => "service_changed",
            SourceError::Io(_) => "io",
            SourceError::NotAvailable(_) => "not_available",
            SourceError::Unsupported(_) => "unsupported",
            SourceError::Cancelled => "cancelled",
            SourceError::Other(_) => "error",
        }
    }

    /// Worth trying again later without the user doing anything.
    pub fn is_transient(&self) -> bool {
        match self {
            SourceError::RateLimited { .. } | SourceError::Network(_) => true,
            SourceError::Http { status, .. } => *status >= 500 || *status == 408,
            _ => false,
        }
    }

    pub fn parse(what: impl Into<String>) -> SourceError {
        SourceError::Parse(what.into())
    }
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceError::NeedsSetup(s, m) => write!(f, "{} needs setup: {m}", s.display()),
            SourceError::NotConnected(s) => write!(f, "Not signed in to {}", s.display()),
            SourceError::AuthExpired(s) => write!(f, "The {} sign-in has expired. Sign in again", s.display()),
            SourceError::Challenge(s) => write!(f, "{} asked for a browser check. Open the sign-in sheet once, then try again", s.display()),
            SourceError::RateLimited { service, retry_after_s } => match service {
                Some(s) => write!(f, "{} asked us to slow down; trying again in {retry_after_s} s", s.display()),
                None => write!(f, "Asked to slow down; trying again in {retry_after_s} s"),
            },
            SourceError::Http { status, at } => write!(f, "{at} answered {status}"),
            SourceError::Network(m) => write!(f, "Network problem: {m}"),
            SourceError::Parse(m) => write!(f, "Unexpected answer from the service ({m}). It may have changed"),
            SourceError::Io(m) => write!(f, "File problem: {m}"),
            SourceError::NotAvailable(m) => write!(f, "{m}"),
            SourceError::Unsupported(m) => write!(f, "{m}"),
            SourceError::Cancelled => write!(f, "Cancelled"),
            SourceError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for SourceError {}

impl From<std::io::Error> for SourceError {
    fn from(e: std::io::Error) -> Self {
        SourceError::Io(e.to_string())
    }
}

/// Host + path of a URL: what may appear in errors and logs. Queries carry signatures and tokens.
pub fn redact_url(url: &str) -> String {
    let no_frag = url.split('#').next().unwrap_or("");
    let no_query = no_frag.split('?').next().unwrap_or("");
    let rest = no_query.split("://").nth(1).unwrap_or(no_query);
    // user:pass@host
    match rest.split_once('/') {
        Some((host, path)) => format!("{}/{}", host.rsplit('@').next().unwrap_or(host), path),
        None => rest.rsplit('@').next().unwrap_or(rest).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_drops_query_fragment_and_userinfo() {
        assert_eq!(redact_url("https://a.example/x/y?sig=SECRET&t=1#frag"), "a.example/x/y");
        assert_eq!(redact_url("https://user:pw@a.example/x"), "a.example/x");
        assert_eq!(redact_url("https://a.example"), "a.example");
        let e = SourceError::Http { status: 403, at: redact_url("https://p.example/download/album?sig=SECRET") };
        assert!(!e.to_string().contains("SECRET"));
    }
}
