use std::time::Duration;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors from the Simkl and AniList clients.
///
/// Use [`Error::is_retryable`] to decide whether a queued tracker update
/// should be tried again later, and [`Error::retry_after`] for the delay the
/// server asked for.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Connection failed, timed out, or the response body could not be read.
    #[error("network error: {0}")]
    Network(#[source] reqwest::Error),

    /// HTTP 429 (or a GraphQL error with status 429).
    #[error("rate limited{}", .retry_after.map(|d| format!(", retry after {}s", d.as_secs())).unwrap_or_default())]
    RateLimited { retry_after: Option<Duration> },

    /// The token is missing, invalid, expired or was revoked. Sign in again.
    #[error("not authorized: {0}")]
    Unauthorized(String),

    /// The item does not exist on the service.
    #[error("not found: {0}")]
    NotFound(String),

    /// Any other HTTP error status.
    #[error("HTTP {status}: {message}")]
    Http { status: u16, message: String },

    /// A GraphQL error that is not covered by the variants above.
    #[error("AniList error: {0}")]
    GraphQl(String),

    /// The response did not have the documented shape.
    #[error("unexpected response: {0}")]
    Decode(String),

    /// The caller passed something that can't be sent (e.g. no usable ids).
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// The user declined access in the browser.
    #[error("access denied: {0}")]
    AccessDenied(String),

    /// A sign-in flow ran past its deadline (PIN expired, browser login timed out).
    #[error("sign-in timed out")]
    Timeout,

    /// A sign-in flow was cancelled through its [`crate::CancelHandle`].
    #[error("sign-in cancelled")]
    Cancelled,

    /// Local I/O error (loopback listener).
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// `true` for transient failures (network, timeouts, HTTP 5xx / 408, 429)
    /// that are worth retrying later. `false` for permanent ones (401, other
    /// 4xx, not found, bad input) that will fail again unchanged.
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Network(e) => !e.is_builder(),
            Error::RateLimited { .. } => true,
            Error::Http { status, .. } => *status >= 500 || *status == 408,
            Error::Unauthorized(_)
            | Error::NotFound(_)
            | Error::GraphQl(_)
            | Error::Decode(_)
            | Error::InvalidInput(_)
            | Error::AccessDenied(_)
            | Error::Timeout
            | Error::Cancelled
            | Error::Io(_) => false,
        }
    }

    /// Nobody is there to answer: the service can't be reached, or what stands
    /// in front of it says so.
    pub fn is_away(&self) -> bool {
        match self {
            Error::Network(e) => !e.is_builder(),
            Error::Http { status, .. } => reach::is_away_status(*status),
            _ => false,
        }
    }

    /// The same, but something in front of it answered: the connection is fine.
    pub fn by_proxy(&self) -> bool {
        self.is_away() && matches!(self, Error::Http { .. })
    }

    /// Delay requested by the server (`Retry-After`), if any.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Error::RateLimited { retry_after } => *retry_after,
            _ => None,
        }
    }

    /// `true` when the stored token should be discarded and the user asked
    /// to sign in again.
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Error::Unauthorized(_))
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // An answer cut off halfway is a decode error to reqwest as well.
        let parsed = std::error::Error::source(&e).is_some_and(|s| s.is::<serde_json::Error>());
        if e.is_decode() && parsed {
            Error::Decode(e.to_string())
        } else {
            Error::Network(e)
        }
    }
}

/// Parses a `Retry-After` header given in seconds (the form both services
/// document). HTTP-date values are ignored.
pub(crate) fn retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}
