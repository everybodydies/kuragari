//! Whether the library that was read is still right, so that a big one isn't
//! read again for nothing (see [`jellyfin::LibraryMark`]). Without an answer
//! it is read, which also tells whether the server is away.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jellyfin::{Client, Error, LibraryMark};

/// How long an answer is waited for: someone may wait for the library, such as
/// a click on a request for 4 seconds.
const PATIENCE: Duration = Duration::from_millis(1500);

/// How long a server isn't asked again that can't tell, and one that didn't
/// answer in time: that can be the connection.
const NO_USE: Duration = Duration::from_secs(60 * 60);
const TOO_SLOW: Duration = Duration::from_secs(60);

/// The servers not to ask, by address, and until when.
static RESTING: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

fn rests(client: &Client) -> bool {
    let until = RESTING.lock().ok().and_then(|g| g.as_ref()?.get(client.base_url()).copied());
    until.is_some_and(|at| Instant::now() < at)
}

/// What `question` finds out, if the server can tell.
async fn ask<T>(client: &Client, question: impl Future<Output = jellyfin::Result<T>>) -> Option<T> {
    if rests(client) {
        return None;
    }
    let rest = match tokio::time::timeout(PATIENCE, question).await {
        Ok(Ok(answer)) => return Some(answer),
        Ok(Err(e)) => {
            log::info!("the server doesn't say whether the library changed: {e}");
            matches!(e, Error::Status { status: 500, .. }).then_some(NO_USE)
        }
        Err(_) => {
            log::info!("the server takes long to say whether the library changed");
            Some(TOO_SLOW)
        }
    };
    if let Some(until) = rest.and_then(|r| Instant::now().checked_add(r))
        && let Ok(mut g) = RESTING.lock()
    {
        g.get_or_insert_default().insert(client.base_url().to_string(), until);
    }
    None
}

/// Notes how the library is, before it is read.
pub(crate) async fn take(client: &Client) -> Option<LibraryMark> {
    ask(client, client.mark_library()).await
}

/// The favourites now, if what was read after `mark` is sure to be still
/// right. Doesn't wait for one when the other already says no.
pub(crate) async fn favourites_if_same(client: &Client, mark: &LibraryMark) -> Option<HashSet<String>> {
    let same = async {
        let changed = ask(client, client.library_changed(mark)).await.ok_or(())?;
        log::debug!("library: {}", if changed { "changed, reading it again" } else { "still as it was read" });
        if changed { Err(()) } else { Ok(()) }
    };
    let favourites = async {
        let read = crate::lists::library::read_favourites(client);
        tokio::time::timeout(PATIENCE, read).await.ok().flatten().ok_or(())
    };
    tokio::try_join!(same, favourites).ok().map(|(_, favourites)| favourites)
}

/// When something last came to the library or went from it, as far as is known here.
static MOVED: Mutex<Option<Instant>> = Mutex::new(None);

/// Something is known to have come to the library or gone from it: the server is
/// asked before what is kept of it is used again.
pub(crate) fn moved() {
    if let Ok(mut m) = MOVED.lock() {
        *m = Some(Instant::now());
    }
}

/// Whether what the server was asked for `at` that time can be used without
/// asking again. An answer from before something [`moved`] can't, also when it
/// came later.
pub(crate) fn is_fresh(at: Instant, max_age: Duration) -> bool {
    at.elapsed() < max_age && MOVED.lock().is_ok_and(|m| m.is_none_or(|moved| at > moved))
}

#[cfg(test)]
mod tests;
