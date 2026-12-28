//! AniList sign-in with the system browser (OAuth implicit grant).
//!
//! Docs: "Implicit Grant" (<https://docs.anilist.co/guide/auth/implicit>).
//! The app opens `https://anilist.co/api/v2/oauth/authorize?client_id={id}&response_type=token`;
//! after approval AniList redirects to the redirect URI registered for the
//! app with the JWT `access_token` in the URL **fragment**. Fragments never
//! reach a server, so the callback page served here runs a few lines of JS
//! that read `location.hash` and send it to `GET /anilist-token?access_token=...`
//! on the same local listener.
//!
//! The user registers `http://localhost:47621/anilist-callback` as the
//! redirect URL of their AniList app.
//!
//! Any web page can send requests to a loopback port, so `/anilist-token`
//! only accepts a request that carries the random per-login nonce embedded
//! in the callback page (other origins cannot read that page), that is not
//! marked cross-site by `Sec-Fetch-Site`, and whose token looks like a JWT.
//! The pages may not be framed.
//!
//! Known limit: the nonce stops other pages from *reading* or posting to
//! the token endpoint, but not from navigating the browser to
//! `/anilist-callback#access_token=<their token>` while a sign-in waits
//! (login CSRF: the app would then sync to their account). This flow uses no
//! OAuth `state` round trip that could tie the callback to this login; the
//! exposure is limited to the caller's timeout, and callers should show which
//! account was signed in.
//!
//! The listener is [`crate::loopback`].

use std::time::Duration;

use crate::loopback::{Loopback, Reply, Request, new_nonce, same_secret};
use crate::{CancelHandle, Error, Result};

/// AniList's authorize endpoint.
pub const AUTHORIZE_ENDPOINT: &str = "https://anilist.co/api/v2/oauth/authorize";
/// Default loopback port (matches the redirect URL the user registers).
pub const DEFAULT_PORT: u16 = crate::loopback::DEFAULT_PORT;
/// Path AniList redirects to.
pub const CALLBACK_PATH: &str = "/anilist-callback";
/// Path the callback page's JS sends the fragment to.
pub const TOKEN_PATH: &str = "/anilist-token";

/// `https://anilist.co/api/v2/oauth/authorize?client_id=..&response_type=token`
pub fn authorize_url(client_id: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("response_type", "token")
        .finish();
    format!("{AUTHORIZE_ENDPOINT}?{query}")
}

/// Accepts a token the user pasted: either the bare token or a whole
/// redirect URL containing `access_token=...` (fragment or query).
pub fn parse_pasted_token(input: &str) -> Result<String> {
    let input = input.trim();
    let token = match input.find("access_token=") {
        Some(_) => {
            let params = input.rsplit_once(['#', '?']).map_or(input, |(_, p)| p);
            url::form_urlencoded::parse(params.as_bytes())
                .find(|(k, _)| k == "access_token")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default()
        }
        None => input.to_owned(),
    };
    if looks_like_jwt(&token) {
        Ok(token)
    } else {
        Err(Error::InvalidInput(
            "that doesn't look like an AniList access token".into(),
        ))
    }
}

/// AniList access tokens are JWTs ("Authenticated Requests → JWT Tokens"):
/// three dot-separated base64url parts.
fn looks_like_jwt(t: &str) -> bool {
    let parts: Vec<&str> = t.split('.').collect();
    parts.len() == 3
        && parts.iter().take(2).all(|p| !p.is_empty())
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'='))
}

/// A local listener waiting for the browser to come back with a token.
///
/// ```no_run
/// # async fn f() -> trackers::Result<()> {
/// use std::time::Duration;
/// let login = trackers::anilist::LoopbackLogin::bind("12345").await?;
/// // open login.authorize_url() in the system browser, keep login.cancel_handle()
/// let token = login.wait_for_token(Duration::from_secs(300)).await?;
/// # Ok(()) }
/// ```
pub struct LoopbackLogin {
    server: Loopback,
    authorize_url: String,
    cancel: CancelHandle,
    /// Per-login secret: embedded in the callback page, required on `/anilist-token`.
    nonce: String,
}

impl std::fmt::Debug for LoopbackLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoopbackLogin")
            .field("server", &self.server)
            .field("authorize_url", &self.authorize_url)
            .field("nonce", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl LoopbackLogin {
    /// Listens on this computer at port 47621. Fails when that is taken.
    pub async fn bind(client_id: &str) -> Result<Self> {
        Self::bind_on(client_id, DEFAULT_PORT).await
    }

    /// Like [`bind`](Self::bind) on another port. Port `0` picks a free one
    /// (tests); the redirect URL registered on AniList must match.
    pub async fn bind_on(client_id: &str, port: u16) -> Result<Self> {
        Ok(Self {
            server: Loopback::bind(port).await?,
            authorize_url: authorize_url(client_id),
            cancel: CancelHandle::new(),
            nonce: new_nonce()?,
        })
    }

    /// URL to open in the system browser.
    pub fn authorize_url(&self) -> &str {
        &self.authorize_url
    }

    /// `http://localhost:{port}/anilist-callback`, the redirect URL the
    /// AniList app must be registered with.
    pub fn redirect_uri(&self) -> String {
        format!("http://localhost:{}{CALLBACK_PATH}", self.port())
    }

    pub fn port(&self) -> u16 {
        self.server.port()
    }

    /// Handle to cancel [`wait_for_token`](Self::wait_for_token) from elsewhere
    /// (e.g. a Cancel button). Dropping the future also cancels.
    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    /// Serves the callback until a token (or an error) arrives, `timeout`
    /// passes ([`Error::Timeout`]) or the login is cancelled
    /// ([`Error::Cancelled`]). The listener closes when this returns.
    pub async fn wait_for_token(self, timeout: Duration) -> Result<String> {
        let nonce = self.nonce;
        self.server.serve(timeout, &self.cancel, move |r| answer(r, &nonce)).await
    }
}

fn answer(r: &Request, nonce: &str) -> Reply<String> {
    match r.path() {
        // The callback is a cross-site navigation from anilist.co, so it
        // carries no secret. It only serves the page; any OAuth error in its
        // query is forwarded by that page's JS with the nonce.
        CALLBACK_PATH if r.header("sec-fetch-dest").is_some_and(|d| d != "document") => Reply::text("403 Forbidden", "Forbidden"),
        CALLBACK_PATH => Reply::html(CALLBACK_HTML.replace("__NONCE__", nonce)),
        TOKEN_PATH
            if r.header("sec-fetch-site").is_some_and(|s| s != "same-origin")
                || !r.param("nonce").is_some_and(|n| same_secret(&n, nonce)) =>
        {
            // Another web page (or a stale tab) talking to our port.
            Reply::text("403 Forbidden", "Forbidden")
        }
        TOKEN_PATH if r.param("error").is_some() => {
            // OAuth error response (e.g. the user pressed Deny).
            let desc = r.param("error_description").or_else(|| r.param("error")).unwrap_or_default();
            Reply::page("Sign-in was not completed. Return to Kuragari and try again.").ends(Err(Error::AccessDenied(desc)))
        }
        TOKEN_PATH => match r.param("access_token").map(|t| t.trim().to_owned()).filter(|t| looks_like_jwt(t)) {
            Some(token) => Reply::page("Signed in to AniList. You can close this window.").ends(Ok(token)),
            None => Reply::text("400 Bad Request", "No access token received. Return to Kuragari and try again."),
        },
        _ => Reply::text("404 Not Found", "Not found"),
    }
}

/// Reads the fragment (or an OAuth error in the query), strips it from the
/// address bar, and forwards it with the nonce (`__NONCE__` is replaced).
const CALLBACK_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>Kuragari - AniList sign-in</title></head>
<body style="font-family:system-ui,sans-serif;text-align:center;padding-top:4em">
<p id="msg">Finishing sign-in&hellip;</p>
<noscript><p>JavaScript is needed to finish signing in. You can paste the address of this page into Kuragari instead.</p></noscript>
<script>
(function () {
  var msg = document.getElementById('msg');
  var nonce = '__NONCE__';
  var params = location.hash.replace(/^#/, '') || location.search.replace(/^\?/, '');
  if (!params) { msg.textContent = 'No token received. Return to Kuragari and try again.'; return; }
  history.replaceState(null, '', location.pathname);
  fetch('/anilist-token?nonce=' + nonce + '&' + params, { cache: 'no-store' })
    .then(function (r) {
      msg.textContent = r.ok ? 'Signed in to AniList. You can close this window.'
                             : 'Sign-in was not completed. Return to Kuragari and try again.';
    })
    .catch(function () { msg.textContent = 'Could not reach Kuragari. Return to the app and try again.'; });
})();
</script>
</body></html>"#;

