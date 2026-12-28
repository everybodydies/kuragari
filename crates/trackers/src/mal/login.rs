//! MyAnimeList sign-in with the system browser (OAuth 2.0 authorization code
//! with PKCE), and its tokens.
//!
//! Docs: <https://myanimelist.net/apiconfig/references/authorization>. The app
//! opens the authorize page; after approval MyAnimeList sends the browser to
//! the redirect URL registered for the app with a `code`, which is exchanged
//! for tokens at `/token`. MyAnimeList only takes the `plain` PKCE method, so
//! the challenge is the verifier itself. An app registered with the type
//! "other" has no client secret, and none is used here.
//!
//! The user registers `http://localhost:47621/mal-callback` as the redirect
//! URL of their app there. Only a callback with this sign-in's random `state`
//! is taken, so no other page can hand over its own code.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use super::Hosts;
use crate::error::retry_after_header;
use crate::loopback::{Loopback, Reply, Request, new_nonce, same_secret};
use crate::{AppInfo, CancelHandle, Error, Result};

/// The port in the redirect URL.
pub const DEFAULT_PORT: u16 = crate::loopback::DEFAULT_PORT;
/// Path MyAnimeList redirects to.
pub const CALLBACK_PATH: &str = "/mal-callback";

/// Access token lifetime when the answer doesn't say. The docs name an hour.
const DEFAULT_LIFETIME: u64 = 3600;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A sign-in: the access token and what renews it. `Debug` does not print
/// the tokens.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds the access token runs out.
    pub expires_at: u64,
    /// Seconds it was good for when it was made.
    pub lifetime: u64,
}

impl Grant {
    /// One string for the keychain; [`Grant::from_secret`] reads it back.
    pub fn to_secret(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `None` when it isn't one.
    pub fn from_secret(secret: &str) -> Option<Self> {
        serde_json::from_str(secret.trim()).ok()
    }

    /// Half its time is over. The refresh token lasts about as long as a long
    /// access token, so waiting for the end could be too late for both.
    pub(super) fn is_due(&self) -> bool {
        self.expires_at <= unix_now().saturating_add(self.lifetime / 2)
    }
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grant").field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

/// `{ "token_type": "Bearer", "expires_in", "access_token", "refresh_token" }`
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

/// `{ "error": "invalid_client", "error_description": "...", "message": "..." }`,
/// with either of the last two or both.
#[derive(Default, Deserialize)]
struct TokenError {
    #[serde(default)]
    error: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    error_description: String,
}

/// Sends `form` to `/token`. A refusal is [`Error::Unauthorized`], which
/// starts with the OAuth error code.
async fn token(http: &reqwest::Client, hosts: &Hosts, form: &[(&str, &str)]) -> Result<Grant> {
    let resp = http.post(format!("{}/token", hosts.auth)).form(form).send().await?;
    let status = resp.status();
    if !status.is_success() {
        let retry_after = retry_after_header(resp.headers());
        let text = resp.text().await.unwrap_or_default();
        let e: TokenError = serde_json::from_str(&text).unwrap_or_default();
        let message = if e.message.is_empty() { e.error_description } else { e.message };
        return Err(match status {
            StatusCode::TOO_MANY_REQUESTS => Error::RateLimited { retry_after },
            // The docs: an address that asks too much gets this for a while.
            StatusCode::FORBIDDEN => super::blocked(),
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => Error::Unauthorized(format!("{}: {message}", e.error)),
            _ => Error::Http { status: status.as_u16(), message },
        });
    }
    let t: TokenResponse = resp.json().await?;
    let lifetime = t.expires_in.filter(|s| *s > 0).unwrap_or(DEFAULT_LIFETIME);
    Ok(Grant { access_token: t.access_token, refresh_token: t.refresh_token, expires_at: unix_now().saturating_add(lifetime), lifetime })
}

/// A new sign-in for the refresh token of an old one, whose access token ends.
pub(super) async fn refresh(http: &reqwest::Client, hosts: &Hosts, client_id: &str, refresh_token: &str) -> Result<Grant> {
    token(http, hosts, &[("client_id", client_id), ("grant_type", "refresh_token"), ("refresh_token", refresh_token)]).await
}

/// A local listener waiting for the browser to come back from MyAnimeList.
pub struct Login {
    server: Loopback,
    http: reqwest::Client,
    hosts: Hosts,
    client_id: String,
    redirect_uri: String,
    /// PKCE's secret, which is also its challenge.
    verifier: String,
    /// Ties the callback to this sign-in.
    state: String,
    cancel: CancelHandle,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").field("server", &self.server).field("redirect_uri", &self.redirect_uri).finish_non_exhaustive()
    }
}

impl Login {
    /// Listens on this computer at port 47621. Fails when that is taken.
    pub async fn bind(client_id: &str, hosts: Hosts, app: &AppInfo) -> Result<Self> {
        Self::bind_on(client_id, hosts, app, DEFAULT_PORT).await
    }

    /// Like [`bind`](Self::bind) on another port. Port `0` picks a free one
    /// (tests); the redirect URL registered on MyAnimeList must match.
    pub async fn bind_on(client_id: &str, hosts: Hosts, app: &AppInfo, port: u16) -> Result<Self> {
        let server = Loopback::bind(port).await?;
        let redirect_uri = redirect_uri(server.port());
        Ok(Login {
            server,
            http: crate::http_client(app),
            hosts,
            client_id: client_id.to_owned(),
            redirect_uri,
            // 43 to 128 characters.
            verifier: new_nonce()? + &new_nonce()?,
            state: new_nonce()?,
            cancel: CancelHandle::new(),
        })
    }

    pub fn port(&self) -> u16 {
        self.server.port()
    }

    /// The page to open in the system browser.
    pub fn authorize_url(&self) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("state", &self.state)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("code_challenge", &self.verifier)
            .append_pair("code_challenge_method", "plain")
            .finish();
        format!("{}/authorize?{query}", self.hosts.auth)
    }

    /// Handle to cancel [`wait`](Self::wait) from elsewhere. Dropping the
    /// future also cancels.
    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    /// Waits until the browser comes back, and signs in with what it brings.
    pub async fn wait(self, timeout: Duration) -> Result<Grant> {
        let state = self.state;
        let code = self.server.serve(timeout, &self.cancel, move |r| answer(r, &state)).await?;
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &self.verifier),
            ("redirect_uri", &self.redirect_uri),
        ];
        tokio::select! {
            r = token(&self.http, &self.hosts, &form) => r,
            _ = self.cancel.cancelled() => Err(Error::Cancelled),
        }
    }
}

/// Where MyAnimeList has to send the browser: what the user registers.
pub fn redirect_uri(port: u16) -> String {
    format!("http://localhost:{port}{CALLBACK_PATH}")
}

fn answer(r: &Request, state: &str) -> Reply<String> {
    if r.path() != CALLBACK_PATH {
        return Reply::text("404 Not Found", "Not found");
    }
    if !r.param("state").is_some_and(|s| same_secret(&s, state)) {
        // Another web page, or a tab from an earlier sign-in.
        return Reply::text("403 Forbidden", "This page belongs to another sign-in. Return to Kuragari and try again.");
    }
    match (r.param("code").filter(|c| !c.is_empty()), r.param("error")) {
        (Some(code), None) => Reply::page("Approved on MyAnimeList. You can close this window and return to Kuragari.").ends(Ok(code)),
        (_, error) => {
            let why = r.param("message").or_else(|| r.param("error_description")).or(error).unwrap_or_default();
            Reply::page("Sign-in was not completed. Return to Kuragari and try again.").ends(Err(Error::AccessDenied(why)))
        }
    }
}
