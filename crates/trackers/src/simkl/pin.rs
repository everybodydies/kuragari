//! Simkl device sign-in, AUTH V2 (RFC 8628), and its tokens.
//!
//! Docs: "Device flow" (<https://api.simkl.org/api-reference/oauth2-device>):
//! `POST /oauth2/device` for a code, then `POST /oauth2/token` until the user
//! approves it. "Tokens and refresh"
//! (<https://api.simkl.org/api-reference/oauth2-tokens>): access tokens last
//! 7 days and are renewed with a refresh token. No `client_secret` is needed.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Method;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::{Api, DEFAULT_BASE_URL, check};
use crate::{AppInfo, CancelHandle, Error, Result};

/// Asked for explicitly: without it the token can only read. It implies
/// `media:read`.
const SCOPE: &str = "media:write";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// Access token lifetime when the answer doesn't say (documented as 7 days).
const DEFAULT_LIFETIME: u64 = 7 * 24 * 3600;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The code to show the user, from `POST /oauth2/device`. `Debug` does not
/// print the device code, which is the polling secret.
#[derive(Clone, PartialEq, Eq)]
pub struct PinCode {
    /// Sent when polling. Never show or log it.
    pub device_code: String,
    /// The code the user types at `verification_url`, like `BDWP-HQPK`.
    pub user_code: String,
    /// Usually `https://simkl.com/pin`.
    pub verification_url: String,
    /// The same page with the code filled in; the user still has to approve.
    pub verification_url_complete: String,
    /// Lifetime of the code in seconds (documented as 900).
    pub expires_in: u64,
    /// Polling cadence in seconds (documented as 5).
    pub interval: u64,
}

impl std::fmt::Debug for PinCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinCode")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_url", &self.verification_url)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// A sign-in: the access token and what renews it. `Debug` does not print
/// the tokens.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub access_token: String,
    /// `None` for a sign-in made with AUTH V1, which can't be renewed.
    pub refresh_token: Option<String>,
    /// Unix seconds the access token runs out, when known.
    pub expires_at: Option<u64>,
}

impl Grant {
    /// A sign-in from before AUTH V2: one long-lived token.
    pub fn legacy(access_token: impl Into<String>) -> Self {
        Self { access_token: access_token.into(), refresh_token: None, expires_at: None }
    }

    /// Made with AUTH V1, which Simkl expects to stop around April 2027.
    pub fn is_legacy(&self) -> bool {
        self.refresh_token.is_none()
    }

    /// One string for the keychain; [`Grant::from_secret`] reads it back.
    pub fn to_secret(&self) -> String {
        if self.is_legacy() {
            return self.access_token.clone();
        }
        serde_json::to_string(self).unwrap_or_else(|_| self.access_token.clone())
    }

    /// Reads [`Grant::to_secret`]'s string, or a bare AUTH V1 token.
    /// `None` when it is neither.
    pub fn from_secret(secret: &str) -> Option<Self> {
        let secret = secret.trim();
        if secret.starts_with('{') {
            return serde_json::from_str(secret).ok();
        }
        (!secret.is_empty()).then(|| Self::legacy(secret))
    }

    /// The access token runs out within `margin`.
    pub(super) fn expires_within(&self, margin: Duration) -> bool {
        self.expires_at.is_some_and(|at| at <= unix_now().saturating_add(margin.as_secs()))
    }
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grant")
            .field("legacy", &self.is_legacy())
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// `{ "access_token", "token_type", "expires_in", "refresh_token", "scope" }`
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

impl TokenResponse {
    fn into_grant(self, old_refresh: Option<&str>) -> Grant {
        Grant {
            access_token: self.access_token,
            refresh_token: self
                .refresh_token
                .filter(|t| !t.is_empty())
                .or_else(|| old_refresh.map(str::to_owned)),
            expires_at: Some(unix_now().saturating_add(self.expires_in.unwrap_or(DEFAULT_LIFETIME))),
        }
    }
}

/// The OAuth error code in an error from [`check`] ("slow_down: ...").
fn oauth_error(e: &Error) -> Option<&str> {
    match e {
        Error::Http { message, .. } | Error::Unauthorized(message) => message.split(':').next().map(str::trim),
        _ => None,
    }
}

/// Simkl itself turned the refresh token down: a 400 or 401 with an OAuth
/// error code (`invalid_grant`), not a proxy's or captive portal's page.
fn refuses_sign_in(e: &Error) -> bool {
    let status_fits = matches!(e, Error::Unauthorized(_) | Error::Http { status: 400, .. });
    status_fits
        && oauth_error(e).is_some_and(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
}

/// An answer to a renewal that says nothing about the sign-in, as a
/// retryable error.
fn not_from_simkl(what: &str) -> Error {
    Error::Http { status: 502, message: format!("unexpected answer while renewing the sign-in: {what}") }
}

impl Api {
    /// A form-encoded `POST` to one of the `/oauth2` endpoints.
    async fn oauth(&self, path: &str, client_id: &str, form: &[(&str, &str)]) -> Result<reqwest::Response> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", client_id)
            .extend_pairs(form)
            .finish();
        let resp = self
            .request(Method::POST, path, client_id, None)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await?;
        check(resp).await
    }

    /// Swaps the refresh token for a new access token; the old access token
    /// stops working at once. [`Error::Unauthorized`] means the sign-in is
    /// over; anything else is worth trying again.
    pub(super) async fn refresh(&self, client_id: &str, refresh_token: &str) -> Result<Grant> {
        let form = [("grant_type", "refresh_token"), ("refresh_token", refresh_token)];
        let resp = match self.oauth("/oauth2/token", client_id, &form).await {
            Ok(r) => r,
            Err(e) if e.is_retryable() => return Err(e),
            Err(e) if refuses_sign_in(&e) => return Err(Error::Unauthorized(e.to_string())),
            Err(e) => return Err(not_from_simkl(&e.to_string())),
        };
        match resp.json::<TokenResponse>().await {
            Ok(t) => Ok(t.into_grant(Some(refresh_token))),
            Err(e) if e.is_decode() => Err(not_from_simkl("not a token")),
            Err(e) => Err(e.into()),
        }
    }

    /// Ends the sign-in a token belongs to. Simkl answers 200 either way.
    pub(super) async fn revoke(&self, client_id: &str, token: &str) -> Result<()> {
        self.oauth("/oauth2/revoke", client_id, &[("token", token)]).await.map(drop)
    }
}

/// One poll of `POST /oauth2/token`. `Debug` does not print the tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollResult {
    /// `authorization_pending`. Declining looks the same: Simkl doesn't say.
    Pending,
    /// `slow_down`: add 5 seconds to the interval before the next poll.
    SlowDown,
    Authorized(Grant),
    /// `expired_token`: start over with a new code.
    Expired,
}

/// Upper bounds for the server-supplied `expires_in` / `interval`, so odd
/// values can't overflow `Instant` or stall polling.
const MAX_EXPIRES_IN: u64 = 3600;
const MAX_INTERVAL: u64 = 60;
/// What `slow_down` adds to the interval.
const SLOW_DOWN: Duration = Duration::from_secs(5);

/// Starts and polls device sign-ins.
#[derive(Debug, Clone)]
pub struct PinFlow {
    api: Api,
}

impl Default for PinFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl PinFlow {
    pub fn new() -> Self {
        Self::with_options(DEFAULT_BASE_URL, AppInfo::default())
    }

    pub fn with_options(base_url: &str, app: AppInfo) -> Self {
        Self {
            api: Api::new(base_url, app),
        }
    }

    /// Requests a code. Response documented as:
    /// `{ "device_code": "...", "user_code": "BDWP-HQPK",
    ///    "verification_uri": "https://simkl.com/pin",
    ///    "verification_uri_complete": "https://simkl.com/pin?user_code=BDWP-HQPK",
    ///    "expires_in": 900, "interval": 5 }`
    pub async fn start(&self, client_id: &str) -> Result<PinCode> {
        #[derive(Deserialize)]
        struct Init {
            device_code: String,
            user_code: String,
            #[serde(default)]
            verification_uri: Option<String>,
            #[serde(default)]
            verification_uri_complete: Option<String>,
            #[serde(default)]
            expires_in: Option<u64>,
            #[serde(default)]
            interval: Option<u64>,
        }

        let resp = self.api.oauth("/oauth2/device", client_id, &[("scope", SCOPE)]).await?;
        let init: Init = resp.json().await?;
        let url = init.verification_uri.unwrap_or_else(|| "https://simkl.com/pin".to_owned());
        Ok(PinCode {
            device_code: init.device_code,
            user_code: init.user_code,
            verification_url_complete: init.verification_uri_complete.unwrap_or_else(|| url.clone()),
            verification_url: url,
            expires_in: init.expires_in.unwrap_or(900).min(MAX_EXPIRES_IN),
            interval: init.interval.unwrap_or(5).clamp(1, MAX_INTERVAL),
        })
    }

    /// Polls once.
    pub async fn poll(&self, client_id: &str, device_code: &str) -> Result<PollResult> {
        let form = [("grant_type", DEVICE_GRANT), ("device_code", device_code)];
        match self.api.oauth("/oauth2/token", client_id, &form).await {
            Ok(resp) => {
                let t: TokenResponse = resp.json().await?;
                Ok(PollResult::Authorized(t.into_grant(None)))
            }
            Err(e) => match oauth_error(&e) {
                Some("authorization_pending") => Ok(PollResult::Pending),
                Some("slow_down") => Ok(PollResult::SlowDown),
                Some("expired_token") => Ok(PollResult::Expired),
                _ => Err(e),
            },
        }
    }

    /// Polls every `code.interval` seconds until the user authorizes, the code
    /// expires ([`Error::Timeout`]), or `cancel` fires ([`Error::Cancelled`]).
    /// Transient errors (network, 5xx, 429) are retried until expiry, waiting
    /// at least the server's `Retry-After`.
    pub async fn wait_for_token(
        &self,
        client_id: &str,
        code: &PinCode,
        cancel: Option<&CancelHandle>,
    ) -> Result<Grant> {
        // `PinCode`'s fields are public, so clamp again here.
        let deadline =
            Instant::now() + Duration::from_secs(code.expires_in.min(MAX_EXPIRES_IN));
        let mut interval = Duration::from_secs(code.interval.clamp(1, MAX_INTERVAL));
        let never = CancelHandle::new();
        let cancel = cancel.unwrap_or(&never);
        loop {
            let mut delay = interval;
            match self.poll(client_id, &code.device_code).await {
                Ok(PollResult::Authorized(grant)) => return Ok(grant),
                Ok(PollResult::Expired) => return Err(Error::Timeout),
                Ok(PollResult::Pending) => {}
                Ok(PollResult::SlowDown) => {
                    interval += SLOW_DOWN;
                    delay = interval;
                }
                Err(e) if e.is_retryable() => {
                    delay = delay.max(e.retry_after().unwrap_or(interval));
                }
                Err(e) => return Err(e),
            }
            if Instant::now()
                .checked_add(delay)
                .is_none_or(|t| t >= deadline)
            {
                return Err(Error::Timeout);
            }
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = cancel.cancelled() => return Err(Error::Cancelled),
            }
        }
    }
}
