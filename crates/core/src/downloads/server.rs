//! Telling a server that is away from a download that fails by itself, and
//! carrying on once the server is back.

use super::*;

/// Whether the server answers, as far as downloads know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Server {
    #[default]
    Up,
    /// A download broke off; the app is finding out why.
    Asked,
    Away,
    /// It answers, but no longer takes the sign-in.
    SignedOut,
}

/// What the answer to a check says about the server.
pub fn server_after(answer: Result<(), jellyfin::Error>) -> Server {
    match answer {
        Err(jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn) => Server::SignedOut,
        // Any 5xx: a proxy in front of a server that is off has its own.
        Err(e) if e.is_transient() => Server::Away,
        // It answers. What it says about this account is no reason to wait.
        _ => Server::Up,
    }
}

/// The server answers. `was_away`: it didn't before, so everything it broke
/// off starts again. Otherwise the downloads that broke off have themselves
/// to blame, except those not `asked` about: another account's. Returns
/// (name, why) of those marked failed; see [`shown_name`] for `hide_spoilers`.
pub fn server_answered(es: &mut [Entry], was_away: bool, asked: impl Fn(&Entry) -> bool, now: Instant, hide_spoilers: bool) -> Vec<(String, String)> {
    let mut failed = Vec::new();
    for e in es.iter_mut().filter(|e| !e.removed) {
        match e.state {
            State::Queued if e.retry.why.is_some() && (was_away || !asked(e)) => e.queue_again(),
            State::Failed if was_away && e.server_fault => e.queue_again(),
            // retry_later changes the entry, so it doesn't belong into the condition above.
            #[allow(clippy::collapsible_match)]
            State::Queued if e.retry.why.is_some() && e.retry.at.is_none() => {
                if e.retry_later(now) {
                    failed.push((shown_name(e, hide_spoilers), e.error.clone().unwrap_or_default()));
                }
            }
            _ => {}
        }
    }
    failed
}

/// An error every other request would get too, not just this item's.
pub fn server_is_away(e: &jellyfin::Error) -> bool {
    match e {
        jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn => true,
        jellyfin::Error::Status { status, .. } => matches!(status, 429 | 502..=504),
        e => e.is_transient(),
    }
}

/// Whether `e` says nothing of the item it is about. What stands in front of
/// the server may answer in its place, so the server itself is asked too.
pub(crate) async fn is_away(client: &Client, e: &jellyfin::Error) -> bool {
    server_is_away(e) || client.public_info().await.is_err()
}

/// Why a show's episodes couldn't be checked, while the server is there.
pub fn why_not_checked(e: &jellyfin::Error) -> String {
    match e {
        jellyfin::Error::NotFound(_) => "the server no longer has this series".into(),
        e => e.to_string(),
    }
}

pub const UNREACHABLE: &str = "The server can't be reached";
pub const STALLED: &str = "The download stalled";
pub const SIGNED_OUT: &str = "Signed out of Jellyfin";

/// Why a download failed, for the person.
pub fn describe(e: &jellyfin::Error) -> String {
    match e {
        e if e.is_away() => UNREACHABLE.into(),
        jellyfin::Error::Forbidden(_) => "Your Jellyfin account isn't allowed to download".into(),
        jellyfin::Error::NotFound(_) => "The server no longer has this item".into(),
        jellyfin::Error::Unauthorized => SIGNED_OUT.into(),
        jellyfin::Error::Status { status, .. } => format!("The server answered with an error ({status})"),
        other => other.to_string(),
    }
}
