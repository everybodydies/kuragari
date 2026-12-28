//! Which Jellyfin library a show or movie is in, for settings made per
//! library. Kept in the store, so a download played offline still gets its
//! library's languages.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use jellyfin::Item;
use kuragari_core::item_library::{keep, kept, library_of, subject};
use tokio::sync::Notify;

use crate::app::AppRef;

/// How long playback waits for a lookup, with nothing else left to wait for.
pub const PATIENCE: Duration = Duration::from_secs(1);

/// Shows and movies playback has waited for since the user signed in. It
/// doesn't wait for the same one twice, whatever came of it.
static ASKED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Counts sign-outs, so work begun for an earlier account stops.
static SIGN_IN: AtomicU64 = AtomicU64::new(0);

/// [`learn_downloads`] at work: for which sign-in, and whether it was asked
/// for once more meanwhile.
static LEARNING: Mutex<Option<(u64, bool)>> = Mutex::new(None);
/// Ends its wait when it is asked for again.
static LEARN_NOW: Notify = Notify::const_new();
/// How long it waits after the server was away, doubled each time.
const RETRY: Duration = Duration::from_secs(30);
const RETRIES: u32 = 5;

/// The library `item` was last seen in. `None` when it was never looked up,
/// or when that library is gone (a renamed library gets a new id).
pub fn known(app: &AppRef, item: &Item) -> Option<String> {
    let id = kept(&app.store, item)?;
    crate::prefs::library_may_exist(&id).then_some(id)
}

/// Whether `item` should wait for a lookup before it plays: some library
/// has languages of its own, and this item's isn't known.
pub fn is_wanted(app: &AppRef, item: &Item) -> bool {
    !crate::prefs::get().library_langs.is_empty()
        && known(app, item).is_none()
        && ASKED.lock().is_ok_and(|a| !a.contains(subject(item)))
}

/// Looks `item` up again without anyone waiting, for the next time it
/// plays: it may have moved to another library.
pub fn refresh(app: &AppRef, client: &jellyfin::Client, item: &Item) {
    if crate::prefs::get().library_langs.is_empty() {
        return;
    }
    spawn_look_up(app, client, item);
}

/// [`look_up`] for playback to wait for, at most [`PATIENCE`]. It is a task
/// of its own, so it finishes even when playback stops waiting.
pub fn start_look_up(app: &AppRef, client: &jellyfin::Client, item: &Item) -> tokio::task::JoinHandle<bool> {
    // Until the libraries are loaded the answer may have to be asked again.
    if crate::prefs::libraries_loaded()
        && let Ok(mut asked) = ASKED.lock()
    {
        asked.insert(subject(item).to_string());
    }
    spawn_look_up(app, client, item)
}

fn spawn_look_up(app: &AppRef, client: &jellyfin::Client, item: &Item) -> tokio::task::JoinHandle<bool> {
    let (app2, client, item) = (app.clone(), client.clone(), item.clone());
    app.rt.spawn(async move { look_up(&app2, &client, &item).await })
}

/// Signed out: the next account may see other libraries.
pub fn forget_account() {
    SIGN_IN.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut asked) = ASKED.lock() {
        asked.clear();
    }
}

/// Asks the server which library `item` is in and keeps the answer for
/// [`known`]. A failed lookup leaves the last answer in place. False when
/// the server is away, so asking about other items would fail as well.
pub async fn look_up(app: &AppRef, client: &jellyfin::Client, item: &Item) -> bool {
    let sign_in = SIGN_IN.load(Ordering::Relaxed);
    let answer = client.ancestors(&item.id).await;
    if SIGN_IN.load(Ordering::Relaxed) != sign_in {
        return false;
    }
    match answer {
        Ok(ancestors) => {
            // Without the list of libraries, a group can't be told from its
            // folders.
            let settled = crate::prefs::libraries_loaded();
            let Some(id) = crate::prefs::with_libraries(|all| library_of(item, &ancestors, all)) else { return true };
            if settled || known(app, item).is_none() {
                keep(&app.store, item, &id);
            }
            true
        }
        Err(e) => {
            log::warn!("couldn't look up the library of {}: {e}", item.id);
            !crate::downloads::server_is_away(&e)
        }
    }
}

/// Looks up the downloads whose library isn't known yet, while the server
/// can be asked: they may be played offline later. Does nothing until a
/// library has languages of its own and the libraries are loaded (which
/// calls this again).
pub fn learn_downloads(app: &AppRef) {
    if crate::prefs::get().library_langs.is_empty() || !crate::prefs::libraries_loaded() {
        return;
    }
    // Before the client: a sign-out in between then stops the work.
    let sign_in = SIGN_IN.load(Ordering::Relaxed);
    let Some(client) = app.jf() else { return };
    // One at a time for an account.
    {
        let Ok(mut learning) = LEARNING.lock() else { return };
        match learning.as_mut() {
            Some((s, again)) if *s == sign_in => {
                *again = true;
                LEARN_NOW.notify_one();
                return;
            }
            _ => *learning = Some((sign_in, false)),
        }
    }
    let rt = app.rt.clone();
    let app = app.clone();
    rt.spawn(async move {
        let mut retries = 0;
        loop {
            let done = learn_pass(&app, &client, sign_in).await;
            {
                let Ok(mut learning) = LEARNING.lock() else { return };
                match learning.as_mut() {
                    Some((s, again)) if *s == sign_in => {
                        if !std::mem::take(again) && (done || retries == RETRIES) {
                            *learning = None;
                            return;
                        }
                    }
                    // Signed out, and at work for the next account.
                    _ => return,
                }
            }
            if !done {
                match tokio::time::timeout(RETRY * 2u32.pow(retries), LEARN_NOW.notified()).await {
                    Ok(()) => retries = 0,
                    Err(_) => retries = (retries + 1).min(RETRIES),
                }
            }
        }
    });
}

/// Asks about each download still unknown. False when it stopped early
/// because the server was away.
async fn learn_pass(app: &AppRef, client: &jellyfin::Client, sign_in: u64) -> bool {
    for item in crate::downloads::finished_items(app) {
        // Signed out: nothing left to do here.
        if SIGN_IN.load(Ordering::Relaxed) != sign_in {
            return true;
        }
        // One episode answers for its show; if that one is gone from the
        // server, the next is asked about.
        if known(app, &item).is_none() && !look_up(app, client, &item).await {
            return false;
        }
    }
    true
}
