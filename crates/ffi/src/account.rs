//! Signing in and out, and restoring the last session.

use std::sync::Arc;
use std::time::Duration;

use jellyfin::{Client, QuickConnect};
use kuragari_core::address::is_local_address;
use kuragari_core::certificates::{self, Unsent};
use kuragari_core::errors::signin_error_text;
use kuragari_core::tracking::{ANILIST_TOKEN, SIMKL_TOKEN};
use serde::{Deserialize, Serialize};

use kuragari_core::seerr_link::SECRET_KEY;
use crate::{Error, Inner, Kuragari, Result, Session, SignInField};

const ACCOUNT_KEY: &str = "jellyfin.account";
const LAST_SERVER_KEY: &str = "jellyfin.last_server";
const LAST_USER_KEY: &str = "jellyfin.last_user";
const TOKEN_SECRET: &str = "jellyfin.token";

/// The signed-in account. The token isn't in here: it stays in the Keychain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct Account {
    pub server_url: String,
    pub server_name: String,
    pub user_id: String,
    pub user_name: String,
    pub server_id: String,
}

/// A finished sign-in.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SignedIn {
    pub account: Account,
    /// Set when it couldn't be saved: signed in, but only until the app closes.
    pub not_remembered: Option<String>,
}

/// Hears how a Quick Connect sign-in is going, on any thread.
#[uniffi::export(with_foreign)]
pub trait QuickConnectListener: Send + Sync {
    /// The code to enter in a Jellyfin app that is signed in, and how many
    /// seconds it works.
    fn code(&self, code: String, seconds: u32);
    /// It was entered there: the account is being signed in to.
    fn approved(&self);
}

/// How to prove who is signing in.
enum Way {
    Password { username: String, password: String },
    QuickConnect { listener: Arc<dyn QuickConnectListener>, poll: Duration },
}

impl Way {
    /// What a plain http connection would give away.
    fn sent(&self) -> &'static str {
        match self {
            Way::Password { .. } => "password",
            Way::QuickConnect { .. } => "sign-in",
        }
    }

    fn unsent(&self) -> Unsent {
        match self {
            Way::Password { .. } => Unsent::Password,
            Way::QuickConnect { .. } => Unsent::SignIn,
        }
    }
}

const QUICK_CONNECT_POLL: Duration = Duration::from_secs(2);

#[uniffi::export]
impl Kuragari {
    /// The server to offer on the sign-in screen: the last one used.
    pub fn last_server(&self) -> Option<String> {
        self.inner.store.get(LAST_SERVER_KEY).unwrap_or_else(|e| {
            log::warn!("reading the last server: {e}");
            None
        })
    }

    /// The name to offer there: whoever signed in last.
    pub fn last_user(&self) -> Option<String> {
        self.inner.store.get(LAST_USER_KEY).unwrap_or_else(|e| {
            log::warn!("reading the last username: {e}");
            None
        })
    }

    /// Signs back in to the saved account without asking the server, so it
    /// works offline too. `None`: nobody was signed in.
    pub async fn restore(&self) -> Result<Option<Account>> {
        let inner = self.inner.clone();
        let restored = self.run(blocking(move || inner.restore())).await;
        self.inner.listen();
        restored
    }

    /// Signs in and saves the account. Any sign-in still running is cancelled.
    pub async fn sign_in(&self, address: String, username: String, password: String) -> Result<SignedIn> {
        let (address, username) = (address.trim().to_string(), username.trim().to_string());
        if address.is_empty() {
            return Err(Error::sign_in("Enter your server address.", Some(SignInField::Address)));
        }
        if username.is_empty() {
            return Err(Error::sign_in("Enter your username.", Some(SignInField::Username)));
        }
        self.sign_in_by(address, Way::Password { username, password }).await
    }

    /// The same with a code the user enters in a Jellyfin app that is signed
    /// in. Ends in `CodeExpired` when nobody did in time.
    pub async fn quick_connect(&self, address: String, listener: Arc<dyn QuickConnectListener>) -> Result<SignedIn> {
        self.quick_connect_every(QUICK_CONNECT_POLL, address, listener).await
    }

    /// Stops the sign-in under way, whose call then ends in `Cancelled`.
    /// False when it was too late: the account is saved and signed in.
    pub fn cancel_sign_in(&self) -> bool {
        self.inner.session().signing_in.take().is_some()
    }

    /// Signs out here at once, and on the server when it can be reached.
    /// Fails if the token couldn't be deleted from the Keychain; the app is
    /// signed out all the same.
    pub async fn sign_out(&self) -> Result<()> {
        let (inner, out) = (self.inner.clone(), self.inner.clone());
        self.run(async move {
            let (client, forgotten) = blocking(move || {
                let mut session = inner.session();
                session.signing_in = None;
                Ok((session.client.take(), inner.forget_account(&mut session)))
            })
            .await?;
            out.end_group();
            out.hold_downloads();
            kuragari_core::next_season::forget(&out);
            tokio::spawn(async move {
                let left = certificates::unused(&out.store);
                if let Some(client) = client {
                    log_out(client).await;
                }
                certificates::forget(&out.store, left);
            });
            forgotten
        })
        .await
    }
}

impl Kuragari {
    pub(crate) async fn quick_connect_every(&self, poll: Duration, address: String, listener: Arc<dyn QuickConnectListener>) -> Result<SignedIn> {
        let address = address.trim().to_string();
        if address.is_empty() {
            return Err(Error::sign_in("Enter your server address.", Some(SignInField::Address)));
        }
        self.sign_in_by(address, Way::QuickConnect { listener, poll }).await
    }

    async fn sign_in_by(&self, address: String, way: Way) -> Result<SignedIn> {
        let attempt = self.inner.begin_sign_in();
        let inner = self.inner.clone();
        self.run(async move {
            let result = inner.clone().sign_in(attempt, address, way).await;
            if result.is_err() && !inner.end_sign_in(attempt) {
                return Err(Error::Cancelled);
            }
            result
        })
        .await
    }
}

/// Ends the session on the server.
async fn log_out(client: Client) {
    if let Err(e) = client.logout().await {
        log::debug!("logout: {e}");
    }
}

/// Runs `work`, which may wait for the Keychain, off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| {
        log::error!("a request ended early: {e}");
        Err(Error::failed("Something went wrong."))
    })
}

impl Inner {
    fn restore(&self) -> Result<Option<Account>> {
        // Locked throughout, so signing in or out comes before or after.
        let mut session = self.session();
        let unreadable =
            |why: String| Error::sign_in(format!("Couldn't read your saved sign-in ({why}). Sign in again."), None);
        let Some(account) = self.store.get::<Account>(ACCOUNT_KEY).map_err(|e| unreadable(e.to_string()))? else {
            return Ok(None);
        };
        // Reading one moves it to where it can be read while the iPhone is
        // locked. This one last: the others are read once it is there.
        for name in [SIMKL_TOKEN, ANILIST_TOKEN, SECRET_KEY] {
            let _ = self.secrets.get(name);
        }
        let token = self
            .secrets
            .get(TOKEN_SECRET)
            .map_err(|e| unreadable(e.to_string()))?
            .ok_or_else(|| unreadable("it isn't in the Keychain".into()))?;
        let client = Client::new(&account.server_url, self.device.clone()).map_err(|e| unreadable(e.to_string()))?;
        client.set_session(Some(jellyfin::Session {
            access_token: token,
            user_id: account.user_id.clone(),
            user_name: account.user_name.clone(),
            server_id: account.server_id.clone(),
        }));
        session.client = Some(client);
        self.client_changed.notify_waiters();
        session.server_name = account.server_name.clone();
        Ok(Some(account))
    }

    /// Server and user, also while iOS keeps the sign-in locked.
    pub(crate) fn whose(&self) -> Option<(String, String)> {
        let session = self.session();
        if let Some(client) = &session.client {
            return client.session().map(|s| (s.server_id, s.user_id));
        }
        let saved = self.store.get::<Account>(ACCOUNT_KEY).unwrap_or_else(|e| {
            log::warn!("reading the saved account: {e}");
            None
        });
        saved.map(|a| (a.server_id, a.user_id))
    }

    fn begin_sign_in(&self) -> u64 {
        let mut session = self.session();
        session.sign_ins += 1;
        session.signing_in = Some(session.sign_ins);
        session.sign_ins
    }

    /// Whether `attempt` was still the one under way. It no longer is.
    fn end_sign_in(&self, attempt: u64) -> bool {
        self.session().signing_in.take_if(|current| *current == attempt).is_some()
    }

    /// Whether `attempt` is the one under way: not cancelled, nor replaced.
    fn is_signing_in(&self, attempt: u64) -> bool {
        self.session().signing_in == Some(attempt)
    }

    async fn sign_in(self: Arc<Self>, attempt: u64, address: String, way: Way) -> Result<SignedIn> {
        let (sent, unsent) = (way.sent(), way.unsent());
        let failed = |e: jellyfin::Error| match e {
            jellyfin::Error::Unauthorized => {
                Error::sign_in("Wrong username or password.", Some(SignInField::Password))
            }
            jellyfin::Error::QuickConnectExpired => Error::CodeExpired,
            e => {
                // Nothing is wrong with the address when Quick Connect is off.
                let field = (!matches!(e, jellyfin::Error::QuickConnectOff)).then_some(SignInField::Address);
                let message = signin_error_text(&e, &address, &self.this_device, sent);
                match e.refused_by().and_then(|server| self.trust_question(&server, unsent)) {
                    Some(question) => Error::Untrusted { message, question },
                    None => Error::sign_in(message, field),
                }
            }
        };
        let typed_http = address.to_ascii_lowercase().starts_with("http://");
        let (client, info) = Client::discover(&address, self.device.clone()).await.map_err(failed)?;
        // Without a scheme, discovery may land on plain http. On the local
        // network that's normal; elsewhere the password would go out
        // unencrypted, so only do that when http:// was typed.
        if client.is_plain_http() && !typed_http && !is_local_address(client.base_url()) {
            return Err(Error::sign_in(
                format!(
                    "{} only answers over plain http, which would send your {sent} unencrypted. \
                     Type http:// in front of the address to sign in anyway.",
                    client.base_url()
                ),
                Some(SignInField::Address),
            ));
        }
        // Cancelled meanwhile: don't send the password any more.
        if !self.is_signing_in(attempt) {
            return Err(Error::Cancelled);
        }
        let session = match way {
            Way::Password { username, password } => client.authenticate_by_name(&username, &password).await.map_err(failed)?,
            Way::QuickConnect { listener, poll } => {
                let quick = client.quick_connect().await.map_err(failed)?;
                if !self.is_signing_in(attempt) {
                    return Err(Error::Cancelled);
                }
                listener.code(quick.code.clone(), QuickConnect::VALID_FOR.as_secs() as u32);
                if !client.quick_connect_approved(&quick, poll, || self.is_signing_in(attempt)).await.map_err(failed)? {
                    return Err(Error::Cancelled);
                }
                listener.approved();
                client.authenticate_with_quick_connect(&quick).await.map_err(failed)?
            }
        };
        let account = Account {
            server_url: client.base_url().to_string(),
            server_name: info.server_name.unwrap_or_default(),
            user_id: session.user_id,
            user_name: session.user_name,
            server_id: session.server_id,
        };
        let token = session.access_token;
        let inner = self.clone();
        let kept = client.clone();
        let result = blocking(move || inner.keep(attempt, kept, account, &token)).await;
        if result.is_err() {
            // Nobody will use this session.
            tokio::spawn(log_out(client));
        } else {
            self.listen();
        }
        result
    }

    /// Saves a sign-in and starts using it, unless it was cancelled. The
    /// session stays locked meanwhile, so a cancel comes either before all
    /// of it or after.
    fn keep(&self, attempt: u64, client: Client, account: Account, token: &str) -> Result<SignedIn> {
        let mut session = self.session();
        if session.signing_in.take_if(|current| *current == attempt).is_none() {
            return Err(Error::Cancelled);
        }
        let saved =
            self.secrets.set(TOKEN_SECRET, token).and_then(|()| self.store.set(ACCOUNT_KEY, &account));
        if saved.is_err()
            && let Err(e) = self.forget_account(&mut session)
        {
            // The account before this one could come back at the next launch.
            log::warn!("forgetting the last account: {e}");
        }
        if saved.is_ok() {
            // Of the server before this one.
            certificates::tidy(&self.store);
        }
        // The older copy's account doesn't go with this token.
        store::rescue::copy_anew(&self.store);
        if let Err(e) = self.store.set(LAST_SERVER_KEY, &account.server_url) {
            log::warn!("saving the server address: {e}");
        }
        if let Err(e) = self.store.set(LAST_USER_KEY, &account.user_name) {
            log::warn!("saving the username: {e}");
        }
        session.client = Some(client);
        self.client_changed.notify_waiters();
        session.server_name = account.server_name.clone();
        let not_remembered =
            saved.err().map(|e| format!("Signed in, but this sign-in won't be remembered: {e}"));
        Ok(SignedIn { account, not_remembered })
    }

    /// The server no longer takes `client`'s token: signs out, unless another
    /// sign-in has replaced it.
    pub(crate) async fn expired(self: &Arc<Self>, client: &Client) {
        let token = |c: &Client| c.session().map(|s| s.access_token);
        let (inner, client) = (self.clone(), client.clone());
        let forgotten = blocking(move || {
            let mut session = inner.session();
            if session.client.as_ref().is_none_or(|current| token(current) != token(&client)) {
                return Ok(None);
            }
            session.client = None;
            inner.client_changed.notify_waiters();
            Ok(Some(inner.forget_account(&mut session)))
        })
        .await;
        let Ok(Some(forgotten)) = forgotten else { return };
        self.end_group();
        self.hold_downloads();
        kuragari_core::next_season::forget(self);
        if let Err(e) = forgotten {
            log::warn!("forgetting an expired session: {e}");
        }
        certificates::tidy(&self.store);
    }

    /// Deletes the saved account and its token. `_session`: locked, so no
    /// sign-in saves its own meanwhile.
    fn forget_account(&self, _session: &mut Session) -> Result<()> {
        self.drop_offer();
        self.drop_deletes();
        self.set_libraries(Vec::new());
        self.forget_home();
        if let Err(e) = self.store.delete(ACCOUNT_KEY) {
            log::warn!("deleting the saved account: {e}");
        }
        self.secrets.delete(TOKEN_SECRET).map(drop).map_err(|e| {
            Error::failed(format!("Signed out, but the saved sign-in couldn't be removed from the Keychain: {e}"))
        })
    }
}
