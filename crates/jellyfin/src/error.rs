/// Errors returned by the Jellyfin client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server URL could not be parsed or is not http(s).
    #[error("invalid server URL: {0}")]
    InvalidUrl(String),

    /// None of the candidate URLs answered like a Jellyfin server.
    #[error("no Jellyfin server found at {0}")]
    NotJellyfin(String),

    /// The server sends sign-ins on to another address (given here as
    /// one to type, with its base path), which isn't sent the password. The user can
    /// sign in with that address instead.
    #[error("the server redirects to {0}")]
    Redirected(String),

    /// The server has Quick Connect turned off.
    #[error("Quick Connect is turned off on this server")]
    QuickConnectOff,

    /// The server no longer knows the Quick Connect code: it wasn't approved
    /// in time, or the server restarted.
    #[error("the Quick Connect code has expired")]
    QuickConnectExpired,

    /// An authenticated call was made before signing in.
    #[error("not signed in")]
    NotSignedIn,

    /// The server rejected the credentials or the access token (HTTP 401).
    /// For a stored session this means the user must sign in again.
    #[error("unauthorized: wrong user name or password, or the session has expired")]
    Unauthorized,

    /// HTTP 403.
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// HTTP 404.
    #[error("not found: {0}")]
    NotFound(String),

    /// Any other non-success HTTP status.
    #[error("server returned HTTP {status}: {body}")]
    Status { status: u16, body: String },

    /// Network, TLS or timeout error. The request URL is stripped from the
    /// inner error, but for the server (see the `From<reqwest::Error>` impl), so the text is safe
    /// to log even for URLs that carry the access token.
    #[error("network error: {0}")]
    Http(#[source] reqwest::Error),

    /// The response body was not the JSON we expected.
    #[error("unexpected response from {endpoint}: {source}")]
    Decode {
        endpoint: String,
        #[source]
        source: serde_json::Error,
    },

    /// The websocket handshake or connection failed.
    #[error("websocket error: {0}")]
    Socket(String),

    /// The server returned playback info we cannot use.
    #[error("cannot play this item: {0}")]
    Playback(String),

    /// Asked of what is [remembered](crate::Client::remembered), which has no answer.
    #[error("the server is away, and this wasn't loaded before")]
    NotRemembered,

    /// Something else has to be done first, which says why.
    #[error("{0}")]
    NotYet(String),

    /// The response body was bigger than this client accepts for the call
    /// (a misconfigured server, or a URL that serves a large file).
    #[error("response from {endpoint} is too large (over {limit} bytes)")]
    TooLarge { endpoint: String, limit: u64 },
}

impl From<reqwest::Error> for Error {
    /// Wraps the error without its URL: reqwest's `Display` ends with
    /// `for url (...)`, and download, stream and subtitle URLs carry the
    /// access token (`ApiKey=`), which must not end up in logs. Only the server
    /// stays if its certificate was turned down, for [`Error::refused_by`].
    fn from(e: reqwest::Error) -> Self {
        let server = e.url().and_then(|url| url.join("/").ok()).and_then(|mut url| {
            url.set_username("").ok()?;
            url.set_password(None).ok()?;
            Some(url)
        });
        let e = e.without_url();
        match server {
            Some(server) if is_certificate(&e) => Error::Http(e.with_url(server)),
            _ => Error::Http(e),
        }
    }
}

impl Error {
    /// True for errors where retrying later may succeed (network trouble,
    /// timeouts, 5xx). Useful for queuing progress reports.
    pub fn is_transient(&self) -> bool {
        match self {
            // A body cut off mid-way (reset, timeout) is reported by reqwest
            // as a body or decode error; it is network trouble all the same.
            Error::Http(e) => e.is_timeout() || e.is_connect() || e.is_request() || e.is_body() || e.is_decode(),
            Error::Status { status, .. } => *status >= 500 || *status == 429,
            Error::NotRemembered => true,
            Error::InvalidUrl(_)
            | Error::NotJellyfin(_)
            | Error::Redirected(_)
            | Error::QuickConnectOff
            | Error::QuickConnectExpired
            | Error::NotSignedIn
            | Error::Unauthorized
            | Error::Forbidden(_)
            | Error::NotFound(_)
            | Error::Decode { .. }
            | Error::Socket(_)
            | Error::Playback(_)
            | Error::NotYet(_)
            | Error::TooLarge { .. } => false,
        }
    }

    /// Nobody is there to answer: the server can't be reached, or a proxy in
    /// front of it says so.
    pub fn is_away(&self) -> bool {
        match self {
            Error::Http(_) | Error::NotRemembered => true,
            Error::Status { status, .. } => reach::is_away_status(*status),
            _ => false,
        }
    }

    /// The same, but something in front of it answered: the connection is fine.
    pub fn by_proxy(&self) -> bool {
        self.is_away() && matches!(self, Error::Status { .. })
    }

    /// True when a TLS problem caused the error: a certificate the system
    /// does not trust (expired, self-signed, wrong host name...) or a failed
    /// handshake. The app can show the error text instead of a generic
    /// "can't reach the server", since retrying or another address won't help.
    pub fn is_tls(&self) -> bool {
        matches!(self, Error::Http(e) if tls_error(e).is_some())
    }

    /// True when the TLS problem is the server's certificate (untrusted,
    /// expired, wrong host name), as opposed to a handshake that failed for
    /// another reason, such as a server that only speaks plain http.
    pub fn is_certificate(&self) -> bool {
        matches!(self, Error::Http(e) if is_certificate(e))
    }

    /// The server whose certificate was turned down: [`trust::refused`] has it.
    pub fn refused_by(&self) -> Option<trust::Server> {
        match self {
            Error::Http(e) if self.is_certificate() => trust::behind(e.url()?.as_str()),
            _ => None,
        }
    }
}

fn is_certificate(e: &reqwest::Error) -> bool {
    matches!(tls_error(e), Some(rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented))
}

/// The next error in the chain. `io::Error::source` skips the error it
/// wraps (it returns that error's source), so look inside with `get_ref`.
fn next_error<'a>(err: &'a (dyn std::error::Error + 'static)) -> Option<&'a (dyn std::error::Error + 'static)> {
    match err.downcast_ref::<std::io::Error>().and_then(|io| io.get_ref()) {
        Some(inner) => Some(inner as &(dyn std::error::Error + 'static)),
        None => err.source(),
    }
}

/// The rustls error somewhere in `e`'s source chain, if any.
pub(crate) fn tls_error<'a>(e: &'a (dyn std::error::Error + 'static)) -> Option<&'a rustls::Error> {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(t) = err.downcast_ref::<rustls::Error>() {
            return Some(t);
        }
        cur = next_error(err);
    }
    None
}

/// For https discovery: may the next candidate (plain http) be tried after
/// this error? Only when the https attempt never reached a TLS server:
/// refused, unreachable, reset or timed-out connections, and a peer that
/// does not speak TLS at all (a plain-http Jellyfin on the typed port). Not
/// after certificate or other handshake errors from a server that does
/// speak TLS: falling back then would be a silent downgrade.
pub(crate) fn may_fall_back(e: &reqwest::Error) -> bool {
    if let Some(t) = tls_error(e) {
        return matches!(t, rustls::Error::InvalidMessage(_) | rustls::Error::PeerSentOversizedRecord);
    }
    if e.is_timeout() {
        return true;
    }
    use std::io::ErrorKind::*;
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                ConnectionRefused
                    | ConnectionReset
                    | ConnectionAborted
                    | TimedOut
                    | HostUnreachable
                    | NetworkUnreachable
                    | UnexpectedEof
                    | BrokenPipe
            );
        }
        cur = next_error(err);
    }
    false
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
