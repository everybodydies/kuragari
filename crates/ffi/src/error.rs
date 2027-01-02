//! What went wrong, in words the app can show as they are.

use kuragari_core::again;

use crate::TrustQuestion;

pub type Result<T, E = KuragariError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, thiserror::Error, uniffi::Error)]
pub enum KuragariError {
    /// Nobody is signed in, or the server ended the session: show sign-in.
    #[error("signed out")]
    SignedOut,
    /// Signing in failed. `field`: the one to mark, if it's about one.
    #[error("{message}")]
    SignIn { message: String, field: Option<SignInField> },
    /// The server's certificate isn't trusted, so nothing was sent. Once the
    /// user does, sign in again. `message`: for when they don't.
    #[error("{message}")]
    Untrusted { message: String, question: TrustQuestion },
    /// [`crate::Kuragari::cancel_sign_in`] stopped this sign-in.
    #[error("cancelled")]
    Cancelled,
    /// The Quick Connect code ran out before it was approved.
    #[error("The code has expired.")]
    CodeExpired,
    /// `message`: a full sentence. `offline`: the server can't be reached.
    /// `again`: it can pass, so a page may ask again by itself.
    #[error("{message}")]
    Failed { message: String, offline: bool, again: Option<Again> },
}

/// Something failed that can pass by itself: how long to wait before asking
/// again. See `kuragari_core::again`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Again {
    /// In seconds: before the first time, the second and so on. The last one
    /// goes for all that follow. Never empty.
    pub pauses: Vec<u32>,
    /// The service had too many requests. Asking sooner makes it worse.
    pub limit: bool,
}

impl From<again::Again> for Again {
    fn from(missed: again::Again) -> Self {
        let secs = |d: std::time::Duration| u32::try_from(d.as_secs()).unwrap_or(u32::MAX);
        Again { pauses: missed.pauses().into_iter().map(secs).collect(), limit: missed.is_limit() }
    }
}

/// `message` for a page that asks again by itself if `again` says so.
#[uniffi::export]
pub fn keeps_trying(message: String, again: Option<Again>) -> String {
    if again.is_some() { again::goes_on(&message) } else { message }
}

impl KuragariError {
    /// `value`, or if there is none only because something failed that can
    /// pass, an error: the app keeps what it had and may ask again.
    pub(crate) fn unless_later<T>((value, missed): (Option<T>, Option<again::Again>)) -> Result<Option<T>> {
        match (&value, missed) {
            (None, Some(missed)) => Err(Self::Failed { message: "This couldn't be loaded.".into(), offline: false, again: Some(missed.into()) }),
            _ => Ok(value),
        }
    }

    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self::Failed { message: message.into(), offline: false, again: None }
    }

    pub(crate) fn sign_in(message: impl Into<String>, field: Option<SignInField>) -> Self {
        Self::SignIn { message: message.into(), field }
    }
}

/// A field of the sign-in screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SignInField {
    Address,
    Username,
    Password,
}
