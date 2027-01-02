//! The HTTP client.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use reach::Reach;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;
use trust::For;
use url::Url;

use crate::error::{Error, Result};
use crate::memory::{Memory, Titles};
use crate::models::{
    ImageType, Item, ItemKind, ItemsPage, MediaSegment, MediaSegmentPage, PublicSystemInfo, QueryFilters,
    Session, User, UserData,
};
use crate::on_its_way::OnItsWay;
use crate::query::{DEFAULT_FIELDS, ItemsQuery, SortBy, SortOrder};
use crate::written::Written;

/// Identifies this app and device to the server. Sent in every request's
/// `Authorization: MediaBrowser ...` header. `device_id` must be stable per
/// install (generate once, store it), otherwise every launch shows up as a
/// new device on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// App name, e.g. "Kuragari".
    pub client: String,
    /// App version, e.g. "0.1.0".
    pub version: String,
    /// Human-readable device name, e.g. the host name.
    pub device: String,
    /// Stable unique id of this install.
    pub device_id: String,
}

/// Async Jellyfin API client. Cheap to clone; clones share the HTTP
/// connection pool and the signed-in session.
#[derive(Clone)]
pub struct Client {
    pub(crate) http: reqwest::Client,
    /// HTTP/1.1-only client for the websocket handshake (an upgrade can't
    /// go over h2). `None`: built per connect with default settings.
    pub(crate) ws_http: Option<reqwest::Client>,
    /// Normalised base URL without a trailing slash, e.g.
    /// `https://media.example.com/jellyfin`.
    pub(crate) base: Arc<str>,
    pub(crate) device: Arc<DeviceInfo>,
    pub(crate) session: Arc<RwLock<Option<Session>>>,
    changes: Arc<AtomicU64>,
    reach: Reach,
    written: Arc<Written>,
    pub(crate) memory: Arc<Memory>,
    on_its_way: OnItsWay,
    /// It answers from `memory` alone.
    remembers: bool,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("device", &self.device)
            .field("signed_in", &self.session().is_some())
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AuthResult {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    server_id: Option<String>,
    #[serde(default)]
    user: Option<User>,
}

/// A Quick Connect code waiting to be approved in another Jellyfin app.
pub struct QuickConnect {
    /// What the user types there: six digits.
    pub code: String,
    /// Signs in once the code is approved, so it's never shown or logged.
    secret: String,
}

impl QuickConnect {
    /// How long the server keeps a code.
    pub const VALID_FOR: Duration = Duration::from_secs(10 * 60);
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct QuickConnectResult {
    authenticated: bool,
    secret: String,
    code: String,
}

/// How long a request may take, unless it has a limit of its own.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Largest JSON body accepted from the API. Big library pages are a few MB.
const MAX_JSON_BODY: u64 = 64 * 1024 * 1024;
/// Largest body [`Client::get_bytes`] accepts (images, subtitles, tiles).
pub(crate) const MAX_BYTES_BODY: u64 = 64 * 1024 * 1024;
/// Largest body [`Client::get_video_subtitle`] accepts: picture subtitles of
/// a long film can be over 64 MiB.
const MAX_VIDEO_SUBTITLE_BODY: u64 = 512 * 1024 * 1024;
/// How much of an error body is read (only the first 300 chars are kept).
pub(crate) const MAX_ERROR_BODY: u64 = 64 * 1024;

/// Read a response body, failing with [`Error::TooLarge`] past `limit`
/// bytes (checked against `Content-Length` first, then while reading).
pub(crate) async fn read_limited(mut resp: reqwest::Response, limit: u64) -> Result<Vec<u8>> {
    let too_large = |resp: &reqwest::Response| Error::TooLarge { endpoint: resp.url().path().to_owned(), limit };
    if resp.content_length().is_some_and(|n| n > limit) {
        return Err(too_large(&resp));
    }
    let mut body = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
    while let Some(chunk) = resp.chunk().await? {
        if body.len() as u64 + chunk.len() as u64 > limit {
            return Err(too_large(&resp));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Read an error body for the message, best effort.
pub(crate) async fn error_body(resp: reqwest::Response) -> String {
    read_limited(resp, MAX_ERROR_BODY)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// `scheme://host:port` of a URL, with the default port filled in.
fn origin(url: &Url) -> (String, Option<String>, Option<u16>) {
    (url.scheme().to_owned(), url.host_str().map(str::to_ascii_lowercase), url.port_or_known_default())
}

/// The same server: same scheme, host and port, or https where it was http
/// on the same host (a proxy upgrading the connection).
fn same_server(from: &Url, to: &Url) -> bool {
    let (f, t) = (origin(from), origin(to));
    f == t || (f.0 == "http" && t.0 == "https" && f.1 == t.1)
}

const SIGN_IN_PATH: &str = "/Users/AuthenticateByName";
const QUICK_CONNECT_SIGN_IN_PATH: &str = "/Users/AuthenticateWithQuickConnect";
const QUICK_CONNECT_START_PATH: &str = "/QuickConnect/Initiate";
const QUICK_CONNECT_STATE_PATH: &str = "/QuickConnect/Connect";
/// Requests that carry a password or a Quick Connect secret, or get one.
const SIGN_IN_PATHS: [&str; 4] =
    [SIGN_IN_PATH, QUICK_CONNECT_SIGN_IN_PATH, QUICK_CONNECT_START_PATH, QUICK_CONNECT_STATE_PATH];
const PUBLIC_INFO_PATH: &str = "/System/Info/Public";

/// The server address in `url`, a request for `path`: what comes before the
/// path, without a user name or password. If the path is another one, only
/// scheme, host and port.
fn server_address(url: &Url, path: &str) -> String {
    let full = url.path().trim_end_matches('/');
    let prefix = full
        .len()
        .checked_sub(path.len())
        .filter(|&at| full.get(at..).is_some_and(|end| end.eq_ignore_ascii_case(path)))
        .map_or("", |at| &full[..at]);
    format!("{}{prefix}", url.origin().ascii_serialization())
}

/// The address of the server that a request for `path` was to be sent on to. Only a
/// redirect that [`redirect_policy`] stopped at still has this status.
fn stopped_at(resp: &reqwest::Response, path: &str) -> Option<String> {
    let location = resp.headers().get(reqwest::header::LOCATION).filter(|_| resp.status().is_redirection())?;
    Some(server_address(&resp.url().join(location.to_str().ok()?).ok()?, path))
}

/// Like reqwest's default, but a sign-in isn't followed to another server:
/// a 307 or 308 would send it the password or the Quick Connect secret. (The access token is a standard
/// header, which reqwest drops by itself.) Nor is anything to another port where the
/// user's trust in a certificate is for this one.
fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let sign_in = attempt
            .previous()
            .first()
            .is_some_and(|u| SIGN_IN_PATHS.iter().any(|path| u.path().ends_with(path)));
        let leaves = attempt.previous().last().is_some_and(|from| !same_server(from, attempt.url()));
        // Its certificate would be taken for that of the server before it.
        let beside = attempt.previous().last().is_some_and(|from| {
            let probes = attempt.previous()[0].path().ends_with(PUBLIC_INFO_PATH);
            let https = from.scheme() == "https" && attempt.url().scheme() == "https";
            (probes && leaves && https && from.host_str() == attempt.url().host_str())
                || trust::is_beside(from.as_str(), attempt.url().as_str())
        });
        if (sign_in && leaves) || beside {
            attempt.stop()
        } else if attempt.previous().len() > 10 {
            attempt.error("too many redirects")
        } else {
            if let Some(first) = attempt.previous().first().filter(|_| !leaves) {
                trust::sent_on(first.as_str(), attempt.url().as_str());
            }
            attempt.follow()
        }
    })
}

/// What the server's refusals mean for Quick Connect.
fn quick_connect_error(e: Error) -> Error {
    match e {
        Error::Unauthorized => Error::QuickConnectOff,
        Error::NotFound(_) => Error::QuickConnectExpired,
        e => e,
    }
}

/// Normalise a user-typed server address into a base URL string without a
/// trailing slash. Adds `http://` when no scheme is given; callers that
/// want https-first discovery should use [`Client::discover`].
pub fn normalize_url(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(Error::InvalidUrl("empty address".into()));
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let mut url = Url::parse(&with_scheme).map_err(|e| Error::InvalidUrl(format!("{input}: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::InvalidUrl(format!("{input}: only http and https are supported")));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(Error::InvalidUrl(format!("{input}: missing host")));
    }
    url.set_query(None);
    url.set_fragment(None);
    let mut s = url.to_string();
    // Users often paste the web UI address.
    for suffix in ["/web/index.html", "/web/", "/web"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.to_owned();
            break;
        }
    }
    while s.ends_with('/') {
        s.pop();
    }
    Ok(s)
}

/// Percent-encode a value for the MediaBrowser authorization header (the
/// server URL-decodes each value).
fn header_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b' ' | b'-' | b'_' | b'.' | b'~' | b'(' | b')' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Client {
    /// Create a client for `server_url` (normalised with [`normalize_url`]).
    /// Does no network I/O.
    pub fn new(server_url: &str, device: DeviceInfo) -> Result<Self> {
        let base = normalize_url(server_url)?;
        let builder = || {
            reqwest::Client::builder()
                .user_agent(format!("{}/{}", device.client, device.version))
                .connect_timeout(Duration::from_secs(10))
                // After a redirect the next host would be told the address
                // before it, and some carry the access token.
                .referer(false)
        };
        let http = trust::secure(builder(), For::address(&base)).redirect(redirect_policy()).timeout(TIMEOUT).build()?;
        // Same settings, but HTTP/1.1 only and no overall timeout: the
        // websocket stays open for hours.
        let ws_http = trust::secure_http1(builder(), For::address(&base)).redirect(redirect_policy()).build()?;
        Ok(Self::with_http(http, &base, device).with_socket_http(ws_http))
    }

    /// Like [`new`](Self::new) but with a caller-provided reqwest client
    /// (custom TLS roots, proxies...). `base` is used as given (no trailing slash).
    ///
    /// The websocket ([`Client::connect_socket`]) needs an HTTP/1.1-only
    /// client; pass one built with the same TLS and proxy settings (plus
    /// `.http1_only()`) to [`with_socket_http`](Self::with_socket_http).
    /// Without it, the socket uses a default client.
    pub fn with_http(http: reqwest::Client, base: &str, device: DeviceInfo) -> Self {
        Self {
            http,
            ws_http: None,
            base: Arc::from(base.trim_end_matches('/')),
            device: Arc::new(device),
            session: Arc::new(RwLock::new(None)),
            changes: Arc::default(),
            reach: Reach::default(),
            written: Arc::default(),
            memory: Arc::default(),
            on_its_way: OnItsWay::default(),
            remembers: false,
        }
    }

    /// Use `http` for the websocket handshake. It must be built with
    /// `.http1_only()`, and should have no overall `timeout` (that would
    /// cut the open socket); the handshake has its own time limit.
    pub fn with_socket_http(mut self, http: reqwest::Client) -> Self {
        self.ws_http = Some(http);
        self
    }

    /// True when the base URL is plain `http://`: the password and the
    /// access token travel unencrypted. [`discover`](Self::discover) can
    /// pick http for an address typed without a scheme, so check this
    /// before signing in and warn unless the host is on the local network.
    pub fn is_plain_http(&self) -> bool {
        Url::parse(&self.base).is_ok_and(|u| u.scheme() == "http")
    }

    /// Try the address as typed; without a scheme try `https://`, then
    /// `http://`, then `http://...:8096`. Returns a client for the first one
    /// that answers `/System/Info/Public` like a Jellyfin server.
    ///
    /// The next candidate is only tried when the previous one could not be
    /// reached (refused, unreachable, timed out, not speaking TLS) or
    /// answered but not like Jellyfin. After a certificate or other TLS
    /// error on `https://` the same address is not tried over plain http,
    /// so an expired certificate never turns into a silent downgrade; only
    /// the separate `:8096` port is still tried (a NAS admin page with a
    /// self-signed certificate on 443 is common). If that finds nothing the
    /// TLS error is returned as is ([`Error::is_tls`]).
    /// Use [`is_plain_http`](Self::is_plain_http) on the result to warn.
    ///
    /// If the server redirects to https or to a base path, the client uses
    /// that address from the start, so the password never goes to the old
    /// one. A redirect to another host, or from https to http, is
    /// [`Error::Redirected`]: whether to trust that is the user's choice.
    ///
    /// When nothing is found the error is the last real one: a network error
    /// if no candidate could be reached, [`Error::NotJellyfin`] if some
    /// server answered but none like Jellyfin.
    pub async fn discover(input: &str, device: DeviceInfo) -> Result<(Self, PublicSystemInfo)> {
        let input = input.trim();
        let mut candidates = Vec::new();
        if input.contains("://") {
            candidates.push(input.to_owned());
        } else {
            candidates.push(format!("https://{input}"));
            candidates.push(format!("http://{input}"));
            let host_part = input.split('/').next().unwrap_or(input);
            if !host_part.contains(':') {
                let (host, rest) = input.split_at(host_part.len());
                candidates.push(format!("http://{host}:8096{rest}"));
            }
        }
        let mut last_err = None;
        let mut answered = false;
        // The https attempt reached a TLS server and failed (bad
        // certificate...): don't retry the same address over plain http.
        let mut stopped: Option<Error> = None;
        let mut elsewhere: Option<Error> = None;
        for (i, c) in candidates.into_iter().enumerate() {
            if stopped.is_some() && i == 1 {
                continue;
            }
            let client = match Client::new(&c, device.clone()) {
                Ok(c) => c,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };
            match client.probe().await {
                Ok((info, answered_at)) => return Ok((client.moved_to(&answered_at)?, info)),
                Err(Error::Http(e)) if !crate::error::may_fall_back(&e) => {
                    if i > 0 {
                        return Err(elsewhere.unwrap_or(Error::Http(e)));
                    }
                    stopped = Some(Error::Http(e));
                }
                Err(e @ Error::Http(_)) => last_err = Some(e),
                // Maybe not to Jellyfin, such as a NAS's own pages.
                Err(e @ Error::Redirected(_)) => elsewhere = elsewhere.or(Some(e)),
                // Something answered, but not like Jellyfin (404, a web
                // page, an error status...): try the next address.
                Err(e) => {
                    answered = true;
                    last_err = Some(e);
                }
            }
        }
        if let Some(e) = stopped.or(elsewhere) {
            return Err(e);
        }
        Err(match last_err {
            Some(Error::InvalidUrl(e)) => Error::InvalidUrl(e),
            Some(e @ Error::Http(_)) if !answered => e,
            _ => Error::NotJellyfin(input.to_owned()),
        })
    }

    /// This client with the base URL that `/System/Info/Public` was
    /// redirected to, if it was.
    fn moved_to(self, answered_at: &Url) -> Result<Self> {
        let asked = self.url(PUBLIC_INFO_PATH);
        let asked = Url::parse(&asked).map_err(|e| Error::InvalidUrl(e.to_string()))?;
        let address = server_address(answered_at, PUBLIC_INFO_PATH);
        if !same_server(&asked, answered_at) {
            return Err(Error::Redirected(address));
        }
        if address != server_address(&asked, PUBLIC_INFO_PATH) {
            let mut base = Url::parse(&address).map_err(|e| Error::InvalidUrl(e.to_string()))?;
            // Typed for a proxy in front of the server; the answer's URL
            // never has them.
            let _ = base.set_username(asked.username());
            let _ = base.set_password(asked.password());
            // Anew, as each only accepts the certificate of its own server.
            return Self::new(base.as_str(), DeviceInfo::clone(&self.device));
        }
        Ok(self)
    }

    /// The normalised base URL (no trailing slash).
    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn device(&self) -> &DeviceInfo {
        &self.device
    }

    /// A new client for the same server with its own (independent) session.
    pub fn with_session(&self, session: Session) -> Client {
        Client {
            http: self.http.clone(),
            ws_http: self.ws_http.clone(),
            base: self.base.clone(),
            device: self.device.clone(),
            session: Arc::new(RwLock::new(Some(session))),
            changes: Arc::default(),
            reach: self.reach.clone(),
            written: self.written.clone(),
            memory: Arc::default(),
            on_its_way: OnItsWay::default(),
            remembers: false,
        }
    }

    /// The same for the same session, on connections of its own: the ones of
    /// this client stay open after the user stops trusting its certificate.
    pub fn anew(&self) -> Result<Client> {
        let Client { http, ws_http, .. } = Self::new(&self.base, DeviceInfo::clone(&self.device))?;
        Ok(Client { http, ws_http, ..self.clone() })
    }

    /// This client as the server left it: it asks nobody, and answers with what
    /// the server said since the app was started. For pages only, while the
    /// server is away: what was changed elsewhere since isn't in there, so
    /// nothing may be decided or sent by it. What it doesn't know is
    /// [`Error::NotRemembered`].
    pub fn remembered(&self) -> Client {
        Client { remembers: true, ..self.clone() }
    }

    /// Whether it is a [`remembered`](Self::remembered) one.
    pub fn is_remembered(&self) -> bool {
        self.remembers
    }

    /// Whether all of the title `id` is remembered, and not only what lists told.
    pub fn remembers_all_of(&self, id: &str) -> bool {
        self.remembers(self.item_request(id))
    }

    fn remembers(&self, request: Result<RequestBuilder>) -> bool {
        request.ok().and_then(|rb| key_of(&rb)).is_some_and(|key| self.memory.has(&key))
    }

    /// Whether the answer to `query`, one [`for_page`](ItemsQuery::for_page), is remembered.
    pub fn remembers_list(&self, query: &ItemsQuery) -> bool {
        self.remembers(self.items_request(query))
    }

    /// Whether the server didn't answer lately: a request failed to reach it,
    /// or waited for a while, and none was answered since. What can do without
    /// its answer shouldn't wait for one then. It may only be slow, see
    /// [`is_gone`](Self::is_gone).
    pub fn is_silent(&self) -> bool {
        self.reach.is_silent(Instant::now())
    }

    /// Whether the server couldn't be reached lately, and hasn't answered since.
    pub fn is_gone(&self) -> bool {
        self.reach.is_gone(Instant::now())
    }

    /// [`item`](Self::item) for what can do without it: `None` after `wait`.
    /// Then the server is silent until it answers something.
    pub async fn item_within(&self, id: &str, wait: Duration) -> Option<Result<Item>> {
        let since = Instant::now();
        let answer = tokio::time::timeout(wait, self.item(id)).await.ok();
        if answer.is_none() {
            self.reach.gave_up(since, Instant::now());
        }
        answer
    }

    /// [`media_segments`](Self::media_segments), like [`item_within`](Self::item_within).
    pub async fn media_segments_within(&self, item_id: &str, wait: Duration) -> Option<Result<Vec<MediaSegment>>> {
        let since = Instant::now();
        let answer = tokio::time::timeout(wait, self.media_segments(item_id)).await.ok();
        if answer.is_none() {
            self.reach.gave_up(since, Instant::now());
        }
        answer
    }

    /// What the requests of this client and its clones tell of the server.
    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    /// The device is online in another way now, where the server may answer.
    pub fn network_changed(&self) {
        self.reach.network_changed(Instant::now());
    }

    /// Goes up as a request of this client or a clone that may change something
    /// on the server starts, and again as it ends, so what was read before one is told from what
    /// was read after.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    /// Set or clear the session. Affects all clones of this client.
    pub fn set_session(&self, session: Option<Session>) {
        let mut guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        let user = |s: &Option<Session>| s.as_ref().map(|s| (s.server_id.clone(), s.user_id.clone()));
        if user(&guard) != user(&session) {
            self.memory.clear();
        }
        *guard = session;
    }

    /// The current session, if signed in.
    pub fn session(&self) -> Option<Session> {
        self.session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn require_session(&self) -> Result<Session> {
        self.session().ok_or(Error::NotSignedIn)
    }

    /// Value of the `Authorization` header for the current state. Pass it
    /// to mpv (`http-header-fields`) if you prefer headers over `ApiKey`.
    pub fn auth_header(&self) -> String {
        self.auth_header_for(self.session().as_ref().map(|s| s.access_token.as_str()))
    }

    fn auth_header_for(&self, token: Option<&str>) -> String {
        let d = &self.device;
        let mut h = format!(
            "MediaBrowser Client=\"{}\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
            header_value(&d.client),
            header_value(&d.device),
            header_value(&d.device_id),
            header_value(&d.version),
        );
        if let Some(t) = token {
            h.push_str(&format!(", Token=\"{}\"", header_value(t)));
        }
        h
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        if method != Method::GET && !self.remembers {
            self.changes.fetch_add(1, Ordering::Relaxed);
        }
        self.http
            .request(method, self.url(path))
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .header(reqwest::header::ACCEPT, "application/json")
    }

    pub(crate) async fn send(&self, rb: RequestBuilder) -> Result<reqwest::Response> {
        if self.remembers {
            return Err(Error::NotRemembered);
        }
        let (http, request) = rb.build_split();
        let request = request?;
        let writes = request.method() != Method::GET;
        // Its own limit is a longer one.
        let may_take_long = request.timeout().is_some_and(|limit| *limit > TIMEOUT);
        let asked = self.reach.ask(Instant::now(), may_take_long);
        let answer = http.execute(request).await;
        asked.ended(Instant::now(), match &answer {
            Ok(answer) => !reach::is_away_status(answer.status().as_u16()),
            Err(e) => e.is_redirect(),
        });
        // Once more: what was read meanwhile may be from before it.
        if writes {
            self.changes.fetch_add(1, Ordering::Relaxed);
        }
        Ok(answer?)
    }

    /// Send and check the status; returns `(endpoint path, body text)`.
    pub(crate) async fn send_text(&self, rb: RequestBuilder) -> Result<(String, String)> {
        Self::read_text(self.send(rb).await?).await
    }

    async fn read_text(resp: reqwest::Response) -> Result<(String, String)> {
        let status = resp.status();
        let endpoint = resp.url().path().to_owned();
        if !status.is_success() {
            return Err(status_error(status, &endpoint, &error_body(resp).await));
        }
        // A failed read (timeout, reset) stays a network error, so callers
        // that retry transient errors do retry it.
        let body = read_limited(resp, MAX_JSON_BODY).await?;
        let body = String::from_utf8_lossy(&body).into_owned();
        Ok((endpoint, body))
    }

    pub(crate) async fn send_json<T: DeserializeOwned>(&self, rb: RequestBuilder) -> Result<T> {
        Self::read_json(self.send(rb).await?).await
    }

    /// [`send_json`](Self::send_json) for what a page shows: the answer is
    /// remembered.
    async fn send_page<T: DeserializeOwned + Titles>(&self, rb: RequestBuilder) -> Result<T> {
        let key = key_of(&rb);
        if self.remembers {
            let endpoint = || key.clone().unwrap_or_default();
            let read = |body: &str| serde_json::from_str(body).map_err(|source| Error::Decode { endpoint: endpoint(), source });
            return key.as_deref().and_then(|key| self.memory.answer(key, read)).unwrap_or(Err(Error::NotRemembered));
        }
        let asked = self.memory.ask();
        let (endpoint, body) = Self::read_text(self.send(rb).await?).await?;
        let mut answer: T = serde_json::from_str(&body).map_err(|source| Error::Decode { endpoint, source })?;
        self.memory.tell(answer.titles(), asked);
        if let Some(key) = key {
            self.memory.keep(key, body, asked);
        }
        Ok(answer)
    }

    /// [`send_json`](Self::send_json) for a list: only its titles are remembered.
    async fn send_list<T: DeserializeOwned + Titles>(&self, rb: RequestBuilder) -> Result<T> {
        let asked = self.memory.ask();
        let mut answer: T = self.send_json(rb).await?;
        self.memory.tell(answer.titles(), asked);
        Ok(answer)
    }

    async fn read_json<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
        let (endpoint, body) = Self::read_text(resp).await?;
        serde_json::from_str(&body).map_err(|source| Error::Decode { endpoint, source })
    }

    pub(crate) async fn send_empty(&self, rb: RequestBuilder) -> Result<()> {
        self.send_text(rb).await.map(|_| ())
    }

    // ------------------------------------------------------------ system --

    /// `GET /System/Info/Public`. No auth needed; use it to validate a
    /// server address before sign-in.
    pub async fn public_info(&self) -> Result<PublicSystemInfo> {
        Ok(self.probe().await?.0)
    }

    /// [`public_info`](Self::public_info), and the URL that answered after
    /// any redirects.
    async fn probe(&self) -> Result<(PublicSystemInfo, Url)> {
        let resp = self.request(Method::GET, PUBLIC_INFO_PATH).send().await?;
        if let Some(to) = stopped_at(&resp, PUBLIC_INFO_PATH) {
            return Err(Error::Redirected(to));
        }
        let answered_at = resp.url().clone();
        let info: PublicSystemInfo = Self::read_json(resp).await?;
        if info.id.as_deref().is_none_or(str::is_empty) && info.version.is_none() {
            return Err(Error::NotJellyfin(self.base.to_string()));
        }
        Ok((info, answered_at))
    }

    // -------------------------------------------------------------- auth --

    /// `POST /Users/AuthenticateByName`. On success the session is also
    /// stored in this client (as with [`set_session`](Self::set_session)).
    ///
    /// The current session (shared by all clones) stays as it is until the
    /// sign-in succeeds, so a wrong password signs no one out.
    ///
    /// A redirect to another server fails with [`Error::Redirected`].
    pub async fn authenticate_by_name(&self, user: &str, password: &str) -> Result<Session> {
        let body = json!({ "Username": user, "Pw": password });
        let resp = self.send_sign_in(Method::POST, SIGN_IN_PATH, |rb| rb.json(&body)).await?;
        self.start_session(Self::read_json(resp).await?)
    }

    /// Sends one of [`SIGN_IN_PATHS`], failing with [`Error::Redirected`] if
    /// it is redirected to another server.
    async fn send_sign_in(
        &self,
        method: Method,
        path: &str,
        with: impl FnOnce(RequestBuilder) -> RequestBuilder,
    ) -> Result<reqwest::Response> {
        // No token: a stale one must not be sent along.
        let rb = self
            .http
            .request(method, self.url(path))
            .header(reqwest::header::AUTHORIZATION, self.auth_header_for(None))
            .header(reqwest::header::ACCEPT, "application/json");
        let resp = with(rb).send().await?;
        if let Some(to) = stopped_at(&resp, path) {
            return Err(Error::Redirected(to));
        }
        Ok(resp)
    }

    fn start_session(&self, res: AuthResult) -> Result<Session> {
        let u = res.user.unwrap_or_default();
        if res.access_token.is_empty() || u.id.is_empty() {
            return Err(Error::Unauthorized);
        }
        let session = Session {
            access_token: res.access_token,
            server_id: res.server_id.or(u.server_id).unwrap_or_default(),
            user_id: u.id,
            user_name: u.name,
        };
        self.set_session(Some(session.clone()));
        Ok(session)
    }

    /// `POST /QuickConnect/Initiate`: a code to approve in a Jellyfin app
    /// that is signed in. [`Error::QuickConnectOff`] if the server has Quick
    /// Connect turned off.
    pub async fn quick_connect(&self) -> Result<QuickConnect> {
        let resp = self.send_sign_in(Method::POST, QUICK_CONNECT_START_PATH, |rb| rb).await?;
        let res: QuickConnectResult = Self::read_json(resp).await.map_err(|e| match e {
            // There is no code yet: something in front of the server keeps
            // Quick Connect away.
            Error::NotFound(_) => Error::QuickConnectOff,
            e => quick_connect_error(e),
        })?;
        if res.code.is_empty() || res.secret.is_empty() {
            return Err(Error::NotJellyfin(self.base.to_string()));
        }
        Ok(QuickConnect { code: res.code, secret: res.secret })
    }

    /// Asks every `every` whether the code was approved, until it is (`true`)
    /// or `wanted` says to stop (`false`). Sits out network trouble while the
    /// code can still be valid. [`Error::QuickConnectExpired`] once the server
    /// has dropped the code.
    pub async fn quick_connect_approved(
        &self,
        quick: &QuickConnect,
        every: Duration,
        wanted: impl Fn() -> bool,
    ) -> Result<bool> {
        let started = std::time::Instant::now();
        loop {
            tokio::time::sleep(every).await;
            if !wanted() {
                return Ok(false);
            }
            match self.quick_connect_state(quick).await {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(e) if e.is_transient() => {}
                Err(e) => return Err(e),
            }
            if started.elapsed() > QuickConnect::VALID_FOR {
                return Err(Error::QuickConnectExpired);
            }
        }
    }

    async fn quick_connect_state(&self, quick: &QuickConnect) -> Result<bool> {
        let resp = self
            .send_sign_in(Method::GET, QUICK_CONNECT_STATE_PATH, |rb| rb.query(&[("secret", &quick.secret)]))
            .await?;
        let res: QuickConnectResult = Self::read_json(resp).await.map_err(quick_connect_error)?;
        Ok(res.authenticated)
    }

    /// `POST /Users/AuthenticateWithQuickConnect`: signs in with an approved
    /// code, as [`authenticate_by_name`](Self::authenticate_by_name) does with
    /// a password. The code stays good for a while, so network trouble gets
    /// two more tries before the approval is lost.
    pub async fn authenticate_with_quick_connect(&self, quick: &QuickConnect) -> Result<Session> {
        let body = json!({ "Secret": quick.secret });
        let mut tries = 1;
        loop {
            let res = match self.send_sign_in(Method::POST, QUICK_CONNECT_SIGN_IN_PATH, |rb| rb.json(&body)).await {
                Ok(resp) => Self::read_json(resp).await,
                Err(e) => Err(e),
            };
            match res {
                Ok(res) => return self.start_session(res),
                Err(e) if e.is_transient() && tries < 3 => tries += 1,
                Err(e) => return Err(quick_connect_error(e)),
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// `GET /Users/Me`: the signed-in user. Use it to check that a stored
    /// session is still valid (gives [`Error::Unauthorized`] if not).
    pub async fn me(&self) -> Result<User> {
        self.require_session()?;
        self.send_json(self.request(Method::GET, "/Users/Me")).await
    }

    /// `POST /Sessions/Logout` (revokes the token) and clears the session.
    /// The local session is cleared even if the server call fails.
    pub async fn logout(&self) -> Result<()> {
        if self.session().is_none() {
            return Ok(());
        }
        let res = self
            .send_empty(self.request(Method::POST, "/Sessions/Logout"))
            .await;
        self.set_session(None);
        match res {
            Err(Error::Unauthorized) => Ok(()),
            other => other,
        }
    }

    // ----------------------------------------------------------- browsing --

    /// `GET /UserViews`: the user's libraries (Movies, Shows, ...).
    pub async fn user_views(&self) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, "/UserViews")
            .query(&[("userId", s.user_id.as_str())]);
        let page: ItemsPage = self.send_page(rb).await?;
        Ok(page.items)
    }

    /// `GET /Items` with the given query (paged). `userId` is added.
    pub async fn items(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        /// More at once is asked to work something out, not to show it.
        const SHOWN: usize = 100;
        let rb = self.items_request(query)?;
        if query.for_page {
            let key = key_of(&rb).filter(|_| self.remembers);
            return match self.send_page(rb).await {
                Err(Error::NotRemembered) => key.and_then(|key| self.memory.part(&key)).ok_or(Error::NotRemembered),
                answer => answer,
            };
        }
        let asked = self.memory.ask();
        let page: ItemsPage = self.send_json(rb).await?;
        if page.items.len() <= SHOWN {
            self.memory.tell(&page.items, asked);
        } else {
            self.memory.tell_library(&page.items, asked);
        }
        Ok(page)
    }

    /// As [`items`](Self::items), with another time limit than usual: for a
    /// list that takes the server long to put together.
    pub async fn items_within(&self, query: &ItemsQuery, limit: Duration) -> Result<ItemsPage> {
        self.send_json(self.items_request(query)?.timeout(limit)).await
    }

    fn items_request(&self, query: &ItemsQuery) -> Result<RequestBuilder> {
        let s = self.require_session()?;
        let mut pairs = query.to_pairs();
        pairs.push(("userId", s.user_id));
        Ok(self.request(Method::GET, "/Items").query(&pairs))
    }

    /// `GET /Items/Filters`: the genres and years of the items of these
    /// kinds under `parent_id`, for filter menus.
    pub async fn query_filters(&self, parent_id: &str, kinds: &[ItemKind]) -> Result<QueryFilters> {
        let s = self.require_session()?;
        let mut pairs: Vec<(&str, String)> = vec![("userId", s.user_id), ("parentId", parent_id.to_owned())];
        if !kinds.is_empty() {
            pairs.push(("includeItemTypes", kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(",")));
        }
        let rb = self.request(Method::GET, "/Items/Filters").query(&pairs);
        self.send_json(rb).await
    }

    /// `GET /Items/{id}`: full details (all fields, media sources, people).
    pub async fn item(&self, id: &str) -> Result<Item> {
        match self.send_page(self.item_request(id)?).await {
            Err(Error::NotRemembered) => self.memory.title(id).ok_or(Error::NotRemembered),
            Err(e @ Error::NotFound(_)) => {
                self.memory.forget(id);
                Err(e)
            }
            answer => answer,
        }
    }

    fn item_request(&self, id: &str) -> Result<RequestBuilder> {
        let s = self.require_session()?;
        Ok(self
            .request(Method::GET, &format!("/Items/{}", path_seg(id)))
            .query(&[("userId", s.user_id.as_str())]))
    }

    /// `DELETE /Items/{id}`: takes an item out of the library and deletes its
    /// files on the server, for everyone. A show or season goes with all its
    /// episodes, a movie in a folder of its own with that folder. Only where
    /// [`Item::can_delete`]. There is no way back.
    pub async fn delete_item(&self, id: &str) -> Result<()> {
        /// A big show on a slow disk takes a while.
        const LIMIT: Duration = Duration::from_secs(120);
        self.require_session()?;
        // An empty id would be another call: `DELETE /Items`.
        if id.trim().is_empty() {
            return Err(Error::NotFound("an item without an id".into()));
        }
        let endpoint = format!("/Items/{}", path_seg(id));
        let sent = self.send_empty(self.request(Method::DELETE, &endpoint).timeout(LIMIT)).await;
        if sent.is_ok() {
            self.memory.forget(id);
        }
        // Its answer to an account that may not delete, which is still signed in.
        sent.map_err(|e| if matches!(e, Error::Unauthorized) { Error::Forbidden(endpoint) } else { e })
    }

    /// Every movie and series a person is credited on, in no set order.
    /// Guests are credited on episodes only, so the series of those are
    /// looked up too; if only that fails, the other titles are the answer.
    pub async fn titles_with_person(&self, person_id: &str) -> Result<Vec<Item>> {
        /// Ids per request, to keep the address short.
        const IDS: usize = 50;
        let titles = ItemsQuery::new().for_page().person(person_id).types([ItemKind::Movie, ItemKind::Series]).recursive(true);
        let mut episodes = ItemsQuery::new()
            .for_page()
            .person(person_id)
            .types([ItemKind::Episode])
            .recursive(true)
            .fields(Vec::<String>::new());
        episodes.enable_user_data = false;
        episodes.enable_image_types = Vec::new();
        episodes.enable_total_record_count = false;
        let (titles, episodes) = tokio::join!(self.items(&titles), self.items(&episodes));
        let mut titles = titles?.items;
        let episodes = match episodes {
            Ok(page) => page.items,
            // Not "nothing with them", which nobody knows.
            Err(e) if titles.is_empty() => return Err(e),
            Err(_) => return Ok(titles),
        };
        let mut guest: Vec<String> = episodes
            .into_iter()
            .filter_map(|e| e.series_id)
            .filter(|id| !titles.iter().any(|t| t.id == *id))
            .collect();
        guest.sort_unstable();
        guest.dedup();
        for ids in guest.chunks(IDS) {
            match self.items(&ItemsQuery::new().for_page().ids(ids).recursive(true)).await {
                Ok(page) => titles.extend(page.items),
                Err(e) if titles.is_empty() => return Err(e),
                Err(_) => break,
            }
        }
        Ok(titles)
    }

    /// `GET /UserItems/Resume`: partly watched videos, most recent first.
    pub async fn resume_items(&self, limit: u32) -> Result<Vec<Item>> {
        self.resume_items_inner(None, Some(limit)).await
    }

    /// As [`resume_items`](Self::resume_items), only what is under `parent_id`
    /// (a show). Each is the version that was left part-way.
    pub async fn resume_items_in(&self, parent_id: &str) -> Result<Vec<Item>> {
        self.resume_items_inner(Some(parent_id), None).await
    }

    async fn resume_items_inner(&self, parent_id: Option<&str>, limit: Option<u32>) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let mut q = vec![
            ("userId", s.user_id.clone()),
            ("mediaTypes", "Video".into()),
            ("fields", DEFAULT_FIELDS.join(",")),
            ("enableUserData", "true".into()),
            ("imageTypeLimit", "1".into()),
            ("enableImageTypes", "Primary,Backdrop,Thumb,Logo".into()),
            ("enableTotalRecordCount", "false".into()),
        ];
        if let Some(id) = parent_id {
            q.push(("parentId", id.to_owned()));
        }
        if let Some(limit) = limit {
            q.push(("limit", limit.to_string()));
        }
        let rb = self.request(Method::GET, "/UserItems/Resume").query(&q);
        let page: ItemsPage = self.send_page(rb).await?;
        Ok(page.items)
    }

    /// `GET /Shows/NextUp`: the next unwatched episode of each show in
    /// progress.
    pub async fn next_up(&self, limit: u32) -> Result<Vec<Item>> {
        self.next_up_inner(None, limit).await
    }

    /// Next episode to watch for one series (for a "Play" button on a series page).
    pub async fn next_up_for_series(&self, series_id: &str) -> Result<Option<Item>> {
        Ok(self
            .next_up_inner(Some(series_id), 1)
            .await?
            .into_iter()
            .next())
    }

    async fn next_up_inner(&self, series_id: Option<&str>, limit: u32) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let mut q = vec![
            ("userId", s.user_id.clone()),
            ("limit", limit.to_string()),
            ("fields", format!("{},MediaSourceCount", DEFAULT_FIELDS.join(","))),
            ("enableUserData", "true".into()),
            ("imageTypeLimit", "1".into()),
            ("enableImageTypes", "Primary,Backdrop,Thumb,Logo".into()),
            ("enableTotalRecordCount", "false".into()),
        ];
        if let Some(id) = series_id {
            q.push(("seriesId", id.to_owned()));
        }
        let rb = self.request(Method::GET, "/Shows/NextUp").query(&q);
        let page: ItemsPage = self.send_page(rb).await?;
        Ok(page.items)
    }

    /// `GET /Shows/Upcoming`: episodes that haven't aired yet (the server
    /// lists them from metadata, so most have no file), soonest first.
    pub async fn upcoming(&self, limit: u32) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self.request(Method::GET, "/Shows/Upcoming").query(&[
            ("userId", s.user_id.as_str()),
            ("limit", &limit.to_string()),
            ("fields", &DEFAULT_FIELDS.join(",")),
            ("enableUserData", "true"),
            ("imageTypeLimit", "1"),
            ("enableImageTypes", "Primary,Backdrop,Thumb"),
        ]);
        let page: ItemsPage = self.send_json(rb).await?;
        Ok(page.items)
    }

    /// `GET /Items/Latest`: recently added items, optionally in one library.
    /// Episodes are grouped into their series by the server.
    pub async fn latest(&self, parent_id: Option<&str>, limit: u32) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let mut q = vec![
            ("userId", s.user_id.clone()),
            ("limit", limit.to_string()),
            ("fields", DEFAULT_FIELDS.join(",")),
            ("enableUserData", "true".into()),
            ("imageTypeLimit", "1".into()),
            ("enableImageTypes", "Primary,Backdrop,Thumb,Logo".into()),
        ];
        if let Some(p) = parent_id {
            q.push(("parentId", p.to_owned()));
        }
        let rb = self.request(Method::GET, "/Items/Latest").query(&q);
        // This endpoint returns a bare array.
        self.send_list(rb).await
    }

    /// `GET /Shows/{id}/Seasons`.
    pub async fn seasons(&self, series_id: &str) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, &format!("/Shows/{}/Seasons", path_seg(series_id)))
            .query(&[
                ("userId", s.user_id.as_str()),
                ("fields", &DEFAULT_FIELDS.join(",")),
                ("enableUserData", "true"),
                ("imageTypeLimit", "1"),
            ]);
        let page: ItemsPage = self.send_page(rb).await?;
        Ok(page.items)
    }

    /// `GET /Shows/{id}/Episodes`, for one season or (`None`) the whole series.
    pub async fn episodes(&self, series_id: &str, season_id: Option<&str>) -> Result<Vec<Item>> {
        let rb = self.episodes_request(series_id, season_id)?;
        let asking = key_of(&rb).filter(|_| !self.remembers).map(|key| self.on_its_way.begin(key));
        let page: ItemsPage = self.send_page(rb).await?;
        if let Some(asking) = asking {
            asking.arrived();
        }
        Ok(page.items)
    }

    /// [`episodes`](Self::episodes) for what goes along with a page that lists them:
    /// if the server is being asked for the same ones, its answer to that does.
    pub async fn episodes_along(&self, series_id: &str, season_id: Option<&str>) -> Result<Vec<Item>> {
        if !self.remembers
            && let Some(key) = key_of(&self.episodes_request(series_id, season_id)?)
            && self.on_its_way.arrives(&key).await
            && let Ok(episodes) = self.remembered().episodes(series_id, season_id).await
        {
            return Ok(episodes);
        }
        self.episodes(series_id, season_id).await
    }

    /// Whether [`episodes`](Self::episodes) of these is remembered.
    pub fn remembers_episodes(&self, series_id: &str, season_id: Option<&str>) -> bool {
        self.remembers(self.episodes_request(series_id, season_id))
    }

    fn episodes_request(&self, series_id: &str, season_id: Option<&str>) -> Result<RequestBuilder> {
        let s = self.require_session()?;
        let mut q = vec![
            ("userId", s.user_id.clone()),
            ("fields", format!("{},MediaSourceCount", DEFAULT_FIELDS.join(","))),
            ("enableUserData", "true".into()),
            ("imageTypeLimit", "1".into()),
        ];
        if let Some(id) = season_id {
            q.push(("seasonId", id.to_owned()));
        }
        Ok(self
            .request(Method::GET, &format!("/Shows/{}/Episodes", path_seg(series_id)))
            .query(&q))
    }

    /// `GET /Items/{id}/Similar`: titles like this one (movies or shows).
    pub async fn similar(&self, id: &str, limit: u32) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, &format!("/Items/{}/Similar", path_seg(id)))
            .query(&[
                ("userId", s.user_id.as_str()),
                ("limit", &limit.to_string()),
                ("fields", &DEFAULT_FIELDS.join(",")),
            ]);
        let page: ItemsPage = self.send_page(rb).await?;
        Ok(page.items)
    }

    /// `GET /Items/{id}/LocalTrailers`: the trailers that are files on the
    /// server.
    pub async fn local_trailers(&self, id: &str) -> Result<Vec<Item>> {
        self.belonging_to(id, "LocalTrailers").await
    }

    /// `GET /Items/{id}/SpecialFeatures`: the extras of a movie, show or
    /// season, like deleted scenes. Without trailers and theme videos.
    pub async fn special_features(&self, id: &str) -> Result<Vec<Item>> {
        self.belonging_to(id, "SpecialFeatures").await
    }

    async fn belonging_to(&self, id: &str, what: &str) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, &format!("/Items/{}/{what}", path_seg(id)))
            .query(&[("userId", s.user_id.as_str())]);
        // These endpoints return a bare array.
        self.send_page(rb).await
    }

    /// The collections (box sets) that hold an item.
    ///
    /// Uses `GET /Items/{id}/Collections` where the server has it. Older
    /// servers answer 404 there; then the box sets are listed and matched by
    /// the item's TMDB collection id (what Jellyfin's automatic collections
    /// carry as their `Tmdb` id).
    pub async fn collections_of(&self, item: &Item) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, &format!("/Items/{}/Collections", path_seg(&item.id)))
            .query(&[
                ("userId", s.user_id.as_str()),
                ("fields", &DEFAULT_FIELDS.join(",")),
            ]);
        let known = match self.send_page::<ItemsPage>(rb).await {
            Ok(page) => return Ok(page.items),
            Err(Error::NotFound(_)) => true,
            // Older servers don't have this call: what is remembered is below then.
            Err(Error::NotRemembered) => false,
            Err(e) => return Err(e),
        };
        let Some(collection) = item.provider_id("TmdbCollection").filter(|c| !c.is_empty()) else {
            return if known { Ok(Vec::new()) } else { Err(Error::NotRemembered) };
        };
        let q = ItemsQuery::new()
            .types([ItemKind::BoxSet])
            .recursive(true)
            .for_page()
            .sort([SortBy::SortName], SortOrder::Ascending);
        let sets = self.items(&q).await?.items;
        Ok(sets
            .into_iter()
            .filter(|set| set.provider_id("Tmdb") == Some(collection))
            .collect())
    }

    /// What a collection holds, oldest first.
    pub async fn collection_items(&self, collection_id: &str) -> Result<Vec<Item>> {
        let q = ItemsQuery::new()
            .parent(collection_id)
            .for_page()
            .sort([SortBy::PremiereDate, SortBy::ProductionYear, SortBy::SortName], SortOrder::Ascending);
        Ok(self.items(&q).await?.items)
    }

    /// Search movies, series and episodes by name.
    pub async fn search(&self, term: &str, limit: u32) -> Result<Vec<Item>> {
        self.search_kinds(term, &[ItemKind::Movie, ItemKind::Series, ItemKind::Episode], limit).await
    }

    /// Search items of these kinds by name.
    pub async fn search_kinds(&self, term: &str, kinds: &[ItemKind], limit: u32) -> Result<Vec<Item>> {
        let q = ItemsQuery::new()
            .search(term)
            .for_page()
            .types(kinds.iter().copied())
            .recursive(true)
            .sort([SortBy::SortName], SortOrder::Ascending)
            .limit(limit);
        Ok(self.items(&q).await?.items)
    }

    /// `GET /Items/{id}/Ancestors`: the item's parents, nearest first
    /// (season, series, library folder, ...). Use it to find the library
    /// (`CollectionFolder`) an item belongs to.
    pub async fn ancestors(&self, item_id: &str) -> Result<Vec<Item>> {
        let s = self.require_session()?;
        let rb = self
            .request(Method::GET, &format!("/Items/{}/Ancestors", path_seg(item_id)))
            .query(&[("userId", s.user_id.as_str())]);
        // This endpoint returns a bare array.
        self.send_json(rb).await
    }

    /// `GET /MediaSegments/{id}` (Jellyfin 10.10+): intro, credits, recap...
    /// spans, sorted by start, without empty spans. Older servers answer
    /// 404 for this route; that gives an empty list, the same as an item
    /// without segments.
    pub async fn media_segments(&self, item_id: &str) -> Result<Vec<MediaSegment>> {
        self.require_session()?;
        let rb = self.request(Method::GET, &format!("/MediaSegments/{}", path_seg(item_id)));
        match self.send_json::<MediaSegmentPage>(rb).await {
            Ok(page) => Ok(page.into_segments()),
            Err(Error::NotFound(_)) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    // ---------------------------------------------------------- user data --

    /// `POST /UserPlayedItems/{id}`. Returns the new user data.
    pub async fn mark_played(&self, id: &str) -> Result<UserData> {
        self.mark_played_at(id, None).await
    }

    /// The same for something played at `at` (ISO 8601), not now.
    pub async fn mark_played_at(&self, id: &str, at: Option<&str>) -> Result<UserData> {
        self.user_data_call(Method::POST, PLAYED, id, at).await
    }

    /// `DELETE /UserPlayedItems/{id}`. Returns the new user data.
    pub async fn mark_unplayed(&self, id: &str) -> Result<UserData> {
        self.user_data_call(Method::DELETE, PLAYED, id, None).await
    }

    /// `POST` / `DELETE /UserFavoriteItems/{id}`.
    pub async fn set_favorite(&self, id: &str, favorite: bool) -> Result<UserData> {
        let m = if favorite { Method::POST } else { Method::DELETE };
        self.user_data_call(m, "/UserFavoriteItems", id, None).await
    }

    async fn user_data_call(&self, method: Method, prefix: &str, id: &str, played_at: Option<&str>) -> Result<UserData> {
        let s = self.require_session()?;
        let rb = self
            .request(method, &format!("{prefix}/{}", path_seg(id)))
            .query(&[("userId", s.user_id.as_str())])
            .query(&[("datePlayed", played_at)]);
        let told: UserData = self.writing(id, self.send_json(rb)).await?;
        // A heart on a show says nothing of its episodes.
        if prefix == PLAYED {
            self.memory.mark(id, &told);
        } else {
            self.memory.set(id, &told);
        }
        Ok(told)
    }

    /// Runs `request`, which changes where the user is with `id`. The server's
    /// word of it can come before the answer.
    pub(crate) async fn writing<T>(&self, id: &str, request: impl Future<Output = T>) -> T {
        self.written.note(id, Instant::now());
        let answer = request.await;
        self.written.note(id, Instant::now());
        answer
    }

    /// Whether `id` was marked, played or stopped by this app a moment ago, so
    /// [`UserDataChanged`](crate::SocketMessage::UserDataChanged) says nothing new.
    pub fn wrote_lately(&self, id: &str) -> bool {
        self.written.has(id, Instant::now())
    }

    // ------------------------------------------------------------- images --

    /// URL of an item image, scaled server-side to at most `max_width`
    /// pixels. Pass the tag from the item (`image_tags`, `backdrop_image_tags`)
    /// so caches see a new URL when the image changes. Image URLs need no auth.
    pub fn image_url(
        &self,
        item_id: &str,
        kind: ImageType,
        max_width: Option<u32>,
        tag: Option<&str>,
    ) -> String {
        let mut url = format!(
            "{}/Items/{}/Images/{}",
            self.base,
            path_seg(item_id),
            kind.as_str()
        );
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        if let Some(w) = max_width {
            q.append_pair("maxWidth", &w.to_string());
        }
        if let Some(t) = tag {
            q.append_pair("tag", t);
        }
        q.append_pair("quality", "90");
        url.push('?');
        url.push_str(&q.finish());
        url
    }

    /// Server-relative path of a trickplay tile image
    /// (`/Videos/{id}/Trickplay/{width}/{index}.jpg`), for [`Self::get_bytes`].
    pub fn trickplay_tile_path(&self, item_id: &str, width: u32, index: u32, media_source_id: Option<&str>) -> String {
        let mut path = format!("/Videos/{}/Trickplay/{width}/{index}.jpg", path_seg(item_id));
        if let Some(ms) = media_source_id.filter(|m| !m.is_empty()) {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("mediaSourceId", ms);
            path.push('?');
            path.push_str(&q.finish());
        }
        path
    }

    /// GET a URL (absolute, or server-relative starting with '/') and
    /// return the body bytes. For images and subtitles.
    ///
    /// The auth header is sent only when the URL is on the server itself
    /// (same scheme, host and port as the base URL, under its path). External subtitle URLs
    /// can point at any host, and that host must not get the access token.
    /// Bodies over 64 MiB fail with [`Error::TooLarge`].
    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        self.get_body(url, None, MAX_BYTES_BODY).await
    }

    /// [`get_bytes`](Self::get_bytes) for a subtitle that is inside a video.
    /// The server reads the whole video for it first, so it gets a time limit
    /// of its own.
    pub async fn get_video_subtitle(&self, url: &str, time_limit: Duration) -> Result<Vec<u8>> {
        self.get_body(url, Some(time_limit), MAX_VIDEO_SUBTITLE_BODY).await
    }

    async fn get_body(&self, url: &str, time_limit: Option<Duration>, max_size: u64) -> Result<Vec<u8>> {
        let full = if url.starts_with('/') {
            self.url(url)
        } else {
            url.to_owned()
        };
        if trust::is_beside(&self.base, &full) {
            return Err(Error::Redirected(full));
        }
        let mut rb = self.http.get(&full);
        let own = self.is_same_origin(&full);
        if own {
            rb = rb.header(reqwest::header::AUTHORIZATION, self.auth_header());
        }
        if let Some(limit) = time_limit {
            rb = rb.timeout(limit);
        }
        let resp = if own { self.send(rb).await? } else { rb.send().await? };
        let status = resp.status();
        if !status.is_success() {
            let path = resp.url().path().to_owned();
            return Err(status_error(status, &path, &error_body(resp).await));
        }
        read_limited(resp, max_size).await
    }

    /// True when `url` has the same scheme, host and port as the base URL
    /// and lies under its path (`https://host/jellyfin/...` for a base of
    /// `https://host/jellyfin`; other apps on the same host don't count).
    pub(crate) fn is_same_origin(&self, url: &str) -> bool {
        let (Ok(u), Ok(b)) = (Url::parse(url), Url::parse(&self.base)) else {
            return false;
        };
        if origin(&u) != origin(&b) {
            return false;
        }
        let base_path = b.path().trim_end_matches('/');
        base_path.is_empty()
            || u.path() == base_path
            || u.path().strip_prefix(base_path).is_some_and(|rest| rest.starts_with('/'))
    }
}

/// Where titles are marked watched.
const PLAYED: &str = "/UserPlayedItems";

/// By what an answer is remembered: path and query, without a sign-in.
fn key_of(rb: &RequestBuilder) -> Option<String> {
    let request = rb.try_clone()?.build().ok()?;
    Some(format!("{}?{}", request.url().path(), request.url().query().unwrap_or_default()))
}

/// Percent-encode one path segment (ids are hex, but be safe).
pub(crate) fn path_seg(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

pub(crate) fn status_error(status: StatusCode, endpoint: &str, body: &str) -> Error {
    match status {
        StatusCode::UNAUTHORIZED => Error::Unauthorized,
        StatusCode::FORBIDDEN => Error::Forbidden(endpoint.to_owned()),
        StatusCode::NOT_FOUND => Error::NotFound(endpoint.to_owned()),
        _ => Error::Status {
            status: status.as_u16(),
            body: body.chars().take(300).collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize() {
        assert_eq!(normalize_url("host:8096").ok().as_deref(), Some("http://host:8096"));
        assert_eq!(
            normalize_url(" https://x.org/jellyfin/ ").ok().as_deref(),
            Some("https://x.org/jellyfin")
        );
        assert_eq!(
            normalize_url("https://x.org/web/index.html#!/home").ok().as_deref(),
            Some("https://x.org")
        );
        assert!(normalize_url("ftp://x").is_err());
        assert!(normalize_url("").is_err());
    }

    #[test]
    fn same_server_allows_only_an_upgrade() {
        let same = |a: &str, b: &str| same_server(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(same("https://x.org/a", "https://X.org:443/b"));
        assert!(same("http://x.org", "https://x.org"));
        assert!(same("http://x.org:8096", "https://x.org:8920"));
        assert!(!same("https://x.org", "http://x.org"));
        assert!(!same("https://x.org", "https://x.org:8920"));
        assert!(!same("http://x.org", "https://www.x.org"));
    }

    #[test]
    fn discovery_moves_to_https() {
        let device = DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
        let base = |to: &str| {
            let client = Client::new("http://x.org", device.clone()).unwrap();
            client.moved_to(&Url::parse(to).unwrap()).map(|c| c.base_url().to_owned())
        };
        assert_eq!(base("http://x.org/System/Info/Public").unwrap(), "http://x.org");
        assert_eq!(base("https://x.org/System/Info/Public").unwrap(), "https://x.org");
        assert_eq!(base("https://x.org/jf/System/Info/Public?a=b").unwrap(), "https://x.org/jf");
        assert_eq!(base("https://x.org/jf/system/info/public/").unwrap(), "https://x.org/jf");
        // An unknown path still never leaves the password on plain http.
        assert_eq!(base("https://x.org/info").unwrap(), "https://x.org");
        let other = |to: &str| match base(to) {
            Err(Error::Redirected(to)) => to,
            r => panic!("{r:?}"),
        };
        assert_eq!(other("https://y.org/jf/System/Info/Public"), "https://y.org/jf");
        assert_eq!(other("https://y.org/é"), "https://y.org");
    }

    #[test]
    fn discovery_keeps_a_proxy_login() {
        let device = DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
        let base = |to: &str| {
            let client = Client::new("http://bob:pw@x.org/jf", device.clone()).unwrap();
            client.moved_to(&Url::parse(to).unwrap()).unwrap().base_url().to_owned()
        };
        assert_eq!(base("http://x.org/jf/System/Info/Public"), "http://bob:pw@x.org/jf");
        assert_eq!(base("https://x.org/jf/System/Info/Public"), "https://bob:pw@x.org/jf");
    }

    #[test]
    fn header_escaping() {
        assert_eq!(header_value("Kim's \"PC\", 2"), "Kim%27s %22PC%22%2C 2");
    }
}
