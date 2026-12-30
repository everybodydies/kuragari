//! Error type for the Seerr client. Every variant's `Display` text is meant
//! to be shown to the user as-is (e.g. in a toast).

/// Result alias for this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors returned by [`crate::Client`].
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server address the user typed could not be understood.
    #[error("Invalid Seerr address \"{0}\"")]
    InvalidUrl(String),

    /// The API key is empty or contains characters that cannot go in a header.
    #[error("The Seerr API key is missing or malformed")]
    InvalidApiKey,

    /// Could not connect, TLS failure, timeout, etc.
    #[error("Could not reach Seerr: {0}")]
    Network(String),

    /// 401/403 on a normal endpoint: the API key was rejected.
    #[error("Seerr rejected the API key: {0}")]
    Unauthorized(String),

    /// 403 on a request: the user lacks permission (e.g. no REQUEST permission,
    /// or the title is blocklisted).
    #[error("Request not allowed: {0}")]
    Forbidden(String),

    /// 403 on a request because the user's movie/TV quota is used up.
    #[error("Request quota reached: {0}")]
    QuotaExceeded(String),

    /// 409 on a request: this media (or these seasons) were already requested.
    #[error("Already requested: {0}")]
    AlreadyRequested(String),

    /// 202 on a TV request: every season is already requested or available.
    #[error("Nothing to request: {0}")]
    NothingToRequest(String),

    /// 404: unknown TMDB id or wrong path (is the address really a Seerr server?).
    #[error("Not found on Seerr: {0}")]
    NotFound(String),

    /// Any other non-success HTTP status.
    #[error("Seerr error (HTTP {status}): {message}")]
    Api { status: u16, message: String },

    /// The server answered, but not with the JSON we expected.
    #[error("Unexpected response from Seerr: {0}")]
    Decode(String),
}

impl Error {
    /// HTTP status code, when the error came from a server response.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Unauthorized(_) | Error::Forbidden(_) | Error::QuotaExceeded(_) => Some(403),
            Error::AlreadyRequested(_) => Some(409),
            Error::NothingToRequest(_) => Some(202),
            Error::NotFound(_) => Some(404),
            Error::Api { status, .. } => Some(*status),
            Error::InvalidUrl(_) | Error::InvalidApiKey | Error::Network(_) | Error::Decode(_) => None,
        }
    }

    /// True for trouble that may pass by itself: Seerr can't be reached, or
    /// it is busy or had a problem.
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::Api { status, .. } => (*status >= 500 || matches!(status, 408 | 429)) && !self.is_unknown_title(),
            _ => false,
        }
    }

    /// Nobody is there to answer: Seerr can't be reached, or a proxy in front
    /// of it says so.
    pub fn is_away(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::Api { status, .. } => reach::is_away_status(*status),
            _ => false,
        }
    }

    /// The same, but something in front of it answered: the connection is fine.
    pub fn by_proxy(&self) -> bool {
        self.is_away() && matches!(self, Error::Api { .. })
    }

    /// The title is on Seerr's blocklist, so nobody can request it: "This media
    /// is blocklisted.", in older versions "blacklisted".
    pub fn is_blocklisted(&self) -> bool {
        matches!(self, Error::Forbidden(m) if ["blocklisted", "blacklisted"].iter().any(|w| m.contains(w)))
    }

    /// Seerr has no title under the TMDB id asked for: a 404, or a 500 that
    /// passes on TMDB's 404. (Its details pages answer "Unable to retrieve
    /// movie." both for that and for TMDB being down, so that doesn't count.)
    pub fn is_unknown_title(&self) -> bool {
        match self {
            Error::NotFound(_) => true,
            Error::Api { status: 500, message } => {
                message.to_ascii_lowercase().contains("status code 404")
            }
            _ => false,
        }
    }
}

const NO_ANSWER: &str = "no answer in time";

impl Error {
    /// The request arrived, or may have, but no answer came in time. Seerr can
    /// have done what it was asked.
    pub fn may_have_arrived(&self) -> bool {
        match self {
            Error::Network(why) => why.starts_with(NO_ANSWER),
            Error::Api { status, .. } => *status == 504,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.is_decode() {
            return Error::Decode(e.to_string());
        }
        // A connection that isn't made in time is both.
        let kind = if e.is_connect() {
            "connection failed".to_string()
        } else if e.is_timeout() {
            NO_ANSWER.to_string()
        } else {
            e.to_string()
        };
        // Include the innermost cause (e.g. "dns error", "certificate expired").
        let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
        let mut root = None;
        while let Some(s) = src {
            root = Some(s.to_string());
            src = s.source();
        }
        match root {
            Some(r) if !kind.contains(&r) => Error::Network(format!("{kind} ({r})")),
            _ => Error::Network(kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn only_a_request_without_an_answer_may_have_arrived() {
        // Takes the connection and says nothing.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ask = |address: String| reqwest::Client::new().post(address).timeout(Duration::from_millis(200)).send();
        let e: Error = ask(format!("http://{}", silent.local_addr().unwrap())).await.unwrap_err().into();
        assert!(e.may_have_arrived(), "{e}");
        let e: Error = ask("http://127.0.0.1:1".into()).await.unwrap_err().into();
        assert!(matches!(e, Error::Network(_)) && !e.may_have_arrived(), "{e}");
        assert!(!Error::Api { status: 503, message: "no".into() }.may_have_arrived());
    }
}
