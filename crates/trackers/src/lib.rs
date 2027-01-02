//! Simkl and AniList clients for Kuragari.
//!
//! Written from the public API documentation only:
//! - Simkl: <https://api.simkl.org> (AUTH V2 device flow, `/sync/history`, `/users/settings`)
//! - AniList: <https://docs.anilist.co> (implicit grant, GraphQL schema, rate limiting)
//! - AnimeThemes: <https://api-docs.animethemes.moe/graphql/> (songs of anime, no account)
//!
//! No client ids or secrets live in this crate: they are constructor arguments.
//! All clients are async, `Clone + Send + Sync`, and accept a base URL so they
//! can be pointed at a mock server.

pub mod anilist;
pub mod animethemes;
mod cancel;
mod error;
mod limit;
mod loopback;
pub mod mal;
mod media;
pub mod simkl;
mod time;

pub use cancel::CancelHandle;
pub use error::{Error, Result};
pub use media::{Ids, MediaKind, MediaRef};
pub use time::iso8601;

/// Identifies this app to the tracker APIs (Simkl requires `app-name`,
/// `app-version` and a `User-Agent`). Not a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

impl AppInfo {
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }

    /// `name/version`, used as the `User-Agent` header.
    pub fn user_agent(&self) -> String {
        format!("{}/{}", self.name, self.version)
    }
}

impl Default for AppInfo {
    fn default() -> Self {
        Self::new("kuragari", env!("CARGO_PKG_VERSION"))
    }
}

/// Shared HTTP client settings.
pub(crate) fn http_builder(app: &AppInfo) -> reqwest::ClientBuilder {
    reqwest::Client::builder().user_agent(app.user_agent()).timeout(std::time::Duration::from_secs(30))
}

pub(crate) fn http_client(app: &AppInfo) -> reqwest::Client {
    http_builder(app)
        .build()
        // Building only fails if the TLS backend can't initialise. The old
        // `unwrap_or_default()` fallback panicked the same way inside
        // `Client::new()`, or silently dropped the timeout and the
        // User-Agent Simkl requires; fail loudly instead.
        .expect("HTTP client (TLS backend) failed to initialise")
}
