//! Simkl, AniList and MyAnimeList: signing in and the scrobble queue.
//!
//! Flow:
//! - [`start`] restores the client ids (store settings) and tokens (OS
//!   keychain), validates them in the background and then starts the queue
//!   worker.
//! - [`on_finished`] turns a finished Jellyfin movie/episode into one queue
//!   entry per connected service. The payload holds everything the worker
//!   needs (Simkl: a [`MediaRef`]; AniList and MyAnimeList: the resolved
//!   AniList media id and episode), so the worker never needs Jellyfin or the anime mapper.
//! - The worker drains due entries whenever something is enqueued, otherwise
//!   sleeps until the next retry (at most 15 minutes).
//!
//! The app around it is a [`Host`]: it has the storage and the Jellyfin
//! sign-in, and shows what it is told ([`News`]).
//!
//! Base URLs can be overridden for testing with `KURAGARI_SIMKL_API`,
//! `KURAGARI_ANILIST_API` and `KURAGARI_MAL_API`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, Weak};
use std::time::{Duration, SystemTime};

use jellyfin::{Item, ItemKind};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::time::Instant;
use trackers::anilist::{self, FuzzyDate, ListStatus, RewatchStep, SaveOutcome, WatchedDays};
use trackers::mal;
use trackers::simkl::{self, MarkResult, PinFlow, RateResult, Rewatched};
use trackers::{AppInfo, CancelHandle, Ids, MediaRef};

use crate::away;
use crate::match_fixes::{self, Choice, SimklChoice};
use crate::messages::{About, MessageGroup};
use crate::reuse::Reuse;

mod edits;
mod finished;
mod fix_match;
mod host;
mod jobs;
mod keychain;
mod list_changes;
mod matching;
mod messages;
mod ratings;
mod scrobble;
mod shelf;
mod signed_out;
mod signin;
mod state;
mod status;
mod worker;

pub use edits::*;
pub use finished::*;
pub use fix_match::*;
pub use host::*;
pub use jobs::Service;
pub use list_changes::*;
pub use matching::*;
pub use messages::Told;
pub use ratings::*;
pub use scrobble::*;
pub use signed_out::{SendOffer, has_expired, send_watched_now, undo_watched};
pub use signin::*;
pub use state::*;
pub use status::*;

use jobs::*;
use keychain::*;
use messages::*;
use shelf::StoreShelf;
use signed_out::*;
use worker::*;

const SIMKL_CLIENT_ID_KEY: &str = "simkl.client_id";
const ANILIST_CLIENT_ID_KEY: &str = "anilist.client_id";
const MAL_CLIENT_ID_KEY: &str = "mal.client_id";

/// Kuragari's own app registrations, which make Connect work without
/// registering an app yourself: the client ID fields move behind "Use your own
/// app". Both IDs are public, they say only which app is asking. The secrets
/// shown beside them are never needed and must not be here. There is none for
/// MyAnimeList: everyone uses their own ID there.
///
/// Simkl: registered as "TV, devices & command line", an AUTH V2 app.
const SIMKL_REGISTERED: &str = "";
/// AniList: registered with [`anilist_redirect_url`].
const ANILIST_REGISTERED: &str = "";

/// Another build, such as a fork's, sets its own IDs when it is built with
/// `KURAGARI_SIMKL_CLIENT_ID` and `KURAGARI_ANILIST_CLIENT_ID`. Empty: none.
const SIMKL_APP_CLIENT_ID: &str = match option_env!("KURAGARI_SIMKL_CLIENT_ID") {
    Some(id) => id,
    None => SIMKL_REGISTERED,
};
const ANILIST_APP_CLIENT_ID: &str = match option_env!("KURAGARI_ANILIST_CLIENT_ID") {
    Some(id) => id,
    None => ANILIST_REGISTERED,
};

fn builtin(id: &'static str) -> Option<&'static str> {
    Some(id.trim()).filter(|s| !s.is_empty())
}
pub const SIMKL_TOKEN: &str = "simkl.token";
pub const ANILIST_TOKEN: &str = "anilist.token";
pub const MAL_TOKEN: &str = "mal.token";

/// Entries taken per worker pass: enough for a long show marked watched at
/// once, whose updates then share requests (see [`Shares`]).
const BATCH: usize = 500;

/// What a service's card says before it is signed in.
pub const LABEL_NOT_CONNECTED: &str = "Not connected";
/// The sign-in is kept though it couldn't be checked. Whether the service is
/// away is for [`follow_client`] to say.
const LABEL_UNCHECKED: &str = "Signed in";
const LABEL_SIGNED_OUT: &str = "Signed out, connect again";

fn set_status(app: &Arc<impl Host>, service: Service, connected: bool, busy: bool, label: impl Into<String>) {
    app.tell(News::Status { service, connected, busy, label: label.into() });
}

/// Like [`set_status`], skipped if the service's generation moved on.
fn set_status_if(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    generation: u64,
    s: Service,
    connected: bool,
    busy: bool,
    label: impl Into<String>,
) {
    if t.generation(s) == generation {
        set_status(app, s, connected, busy, label);
    }
}

fn set_pin(app: &Arc<impl Host>, code: &str, url: &str, link: &str, seconds: i32) {
    app.tell(News::Pin { code: code.to_owned(), url: url.to_owned(), link: link.to_owned(), seconds });
}

fn refresh_sync_status(app: &Arc<impl Host>, t: &Tracker) {
    let pending = app.store().pending_count().unwrap_or(0);
    app.tell(News::Sync(sync_status_text(pending, t.last_error().as_deref())));
}

/// The client ID of `s` that the user typed in, "" for Kuragari's own.
pub fn own_client_id(store: &store::Store, s: Service) -> String {
    typed_id(client_id(store, s), app_client_id(s))
}

/// `saved` if it is the user's own, "" if it is `built_in`.
fn typed_id(saved: String, built_in: Option<&str>) -> String {
    if Some(saved.as_str()) == built_in { String::new() } else { saved }
}

/// The client ID last used for `s`, or "".
fn client_id(store: &store::Store, s: Service) -> String {
    let key = match s {
        Service::Simkl => SIMKL_CLIENT_ID_KEY,
        Service::AniList => ANILIST_CLIENT_ID_KEY,
        Service::MyAnimeList => MAL_CLIENT_ID_KEY,
    };
    store.get(key).ok().flatten().unwrap_or_default()
}

/// Kuragari's own app registration at `s`, if this build has one.
pub fn app_client_id(s: Service) -> Option<&'static str> {
    match s {
        Service::Simkl => builtin(SIMKL_APP_CLIENT_ID),
        Service::AniList => builtin(ANILIST_APP_CLIENT_ID),
        Service::MyAnimeList => None,
    }
}

/// The client ID to sign in with: what the user typed, else `built_in`.
fn id_to_use(typed: &str, built_in: Option<&str>) -> String {
    match typed.trim() {
        "" => built_in.unwrap_or_default().to_owned(),
        own => own.to_owned(),
    }
}

/// Where AniList has to send the browser after signing in: the redirect URL
/// for the user's own app there.
pub fn anilist_redirect_url() -> String {
    format!("http://localhost:{}{}", anilist::login::DEFAULT_PORT, anilist::login::CALLBACK_PATH)
}

/// The same for MyAnimeList: the App Redirect URL of the user's own app.
pub fn mal_redirect_url() -> String {
    mal::redirect_uri(mal::DEFAULT_PORT)
}

/// Restores saved sign-ins and starts the background queue worker. Call it
/// once at start-up, before anything else here. `version`: the app's, for the
/// services.
pub fn start(app: &Arc<impl Host>, version: &str) {
    listen(app);
    let t = TRACKER.get_or_init(|| Arc::new(Tracker::from_env(version))).clone();
    t.save_in(app.store());
    load_signed_out(app.store(), &t);
    set_anime_on(app.rules().anime);
    let simkl_cid = client_id(app.store(), Service::Simkl);
    let mal_cid = client_id(app.store(), Service::MyAnimeList);
    let app2 = app.clone();
    app.rt().spawn(async move {
        restore(&app2, &t, simkl_cid, mal_cid).await;
        follow_anime_lists(&app2, &t);
        // Only now: entries of a service still being restored would
        // otherwise be pushed back as "not signed in".
        worker(app2, t).await;
    });
}

/// Sends what waits now rather than at its next retry.
pub fn sync_now(app: &Arc<impl Host>) {
    let Some(t) = TRACKER.get() else { return };
    if let Err(e) = app.store().retry_now(None, store::unix_now()) {
        log::warn!("retry_now failed: {e}");
    }
    t.wake.notify_one();
    app.tell(News::Synced { message: "Sending waiting updates".into(), group: Some(MessageGroup::Sync), about: Some(About::synced(Vec::new())) });
}

/// Restores saved tokens and validates them.
async fn restore(app: &Arc<impl Host>, t: &Arc<Tracker>, simkl_cid: String, mal_cid: String) {
    // AniList tokens work without the client id.
    // Generations before the (slow) keychain reads: a Disconnect or a new
    // sign-in meanwhile must not be undone by installing the saved token.
    let simkl_gen = t.generation(Service::Simkl);
    let anilist_gen = t.generation(Service::AniList);
    let mal_gen = t.generation(Service::MyAnimeList);
    let simkl_token = secret_get(SIMKL_TOKEN).await;
    let anilist_token = secret_get(ANILIST_TOKEN).await;
    // Of no use without the user's client ID.
    let mal_token = if mal_cid.trim().is_empty() { None } else { secret_get(MAL_TOKEN).await };

    let mut checks = Vec::new();
    if let Some(grant) = simkl_token.as_deref().and_then(simkl::Grant::from_secret) {
        if simkl_cid.trim().is_empty() {
            log::info!("Simkl token found but no client id; ignoring it");
        } else {
            let v1 = grant.is_legacy();
            let generation = simkl_gen;
            let client = saving_simkl_client(app, t, generation, simkl_cid.trim(), grant);
            if t.set_if(Service::Simkl, generation, |c| c.simkl = Some(client.clone())) {
                    set_simkl_v1(app, t, v1);
                set_status_if(app, t, generation, Service::Simkl, true, true, "Checking sign-in…");
                let (app, t) = (app.clone(), t.clone());
                checks.push(tokio::spawn(async move {
                    let r = client.user().await.map(Who::from);
                    apply_validation(&app, &t, Service::Simkl, generation, r).await;
                    follow(&app, &t, Service::Simkl);
                }));
            } else {
                log::info!("Simkl changed during startup; not restoring the saved sign-in");
            }
        }
    }
    if let Some(token) = anilist_token {
        checks.extend(restore_anime(app, t, Service::AniList, anilist_gen, t.anilist_client(&token)));
    }
    if let Some(grant) = mal_token.as_deref().and_then(mal::Grant::from_secret) {
        checks.extend(restore_anime(app, t, Service::MyAnimeList, mal_gen, saving_mal_client(app, t, mal_gen, mal_cid.trim(), grant)));
    }
    for s in t.expired().iter() {
        set_status_if(app, t, t.generation(s), s, false, false, LABEL_SIGNED_OUT);
    }
    // The clients are in place; checking them can take a while.
    RESTORED.store(true, Ordering::SeqCst);
    app.tell(News::Restored);
    for c in checks {
        let _ = c.await;
    }
    refresh_sync_status(app, t);
}

/// Puts the saved sign-in of `s`, one of [`Service::ANIME`], in place. The task
/// checks it.
fn restore_anime(app: &Arc<impl Host>, t: &Arc<Tracker>, s: Service, generation: u64, client: anilist::Client) -> Option<tokio::task::JoinHandle<()>> {
    if !t.set_if(s, generation, |c| *c.anime_mut(s) = Some(client.clone())) {
        log::info!("{} changed during startup; not restoring the saved sign-in", s.name());
        return None;
    }
    set_status_if(app, t, generation, s, true, true, "Checking sign-in…");
    warm_lists(app, t);
    let (app, t) = (app.clone(), t.clone());
    Some(tokio::spawn(async move {
        let r = client.viewer().await.map(Who::from);
        apply_validation(&app, &t, s, generation, r).await;
        follow(&app, &t, s);
    }))
}

/// Loads the anime lists, so the first finished episode is quick, and what is
/// on MyAnimeList is found by its AniList id.
fn warm_lists(app: &Arc<impl Host>, t: &Arc<Tracker>) {
    let (app, t) = (app.clone(), t.clone());
    tokio::spawn(async move {
        let _ = t.mapper(&anime_lists_dir(&app)).await;
    });
}

/// Follows whether `s` is there, until its client is another one: says so, and
/// sends what waited once it is back.
fn follow(app: &Arc<impl Host>, t: &Arc<Tracker>, s: Service) {
    let (app, t2) = (app.clone(), t.clone());
    let generation = t.generation(s);
    app.tell(News::Away { service: s, away: false });
    let task = match s {
        Service::Simkl => t.simkl().map(|c| app.rt().clone().spawn(async move {
            let name = || async { c.user().await.map(Who::from) };
            follow_client(&app, &t2, s, generation, &c, name).await;
        })),
        Service::AniList | Service::MyAnimeList => t.anime_client(s).map(|c| app.rt().clone().spawn(async move {
            let name = || async { c.viewer().await.map(Who::from) };
            follow_client(&app, &t2, s, generation, &c, name).await;
        })),
    };
    t.follows(s, task.map(|t| t.abort_handle()));
}

async fn follow_client<F: Future<Output = trackers::Result<Who>> + Send>(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    s: Service,
    generation: u64,
    client: &impl away::Asks,
    name: impl Fn() -> F + Send,
) {
    loop {
        away::gone(client).await;
        if t.generation(s) != generation {
            return;
        }
        log::info!("{} is away", s.name());
        set_status_if(app, t, generation, s, true, false, away::label(s.name()));
        app.tell(News::Away { service: s, away: true });
        away::back(client, &t.look).await;
        log::info!("{} is back", s.name());
        let name = name().await;
        // In a task of its own: a rejected sign-in ends this one.
        let checked = tokio::spawn({
            let (app, t) = (app.clone(), t.clone());
            async move { apply_validation(&app, &t, s, generation, name).await }
        });
        let _ = checked.await;
        app.tell(News::Away { service: s, away: false });
        retry_waiting(app, t, s);
    }
}

/// How often the app looks whether the anime lists are due. While it is
/// suspended it doesn't, so it also looks when it is in front again.
const LISTS_LOOK: Duration = Duration::from_secs(3600);

/// Looks for newer anime lists once a day, for as long as the app is open.
fn follow_anime_lists(app: &Arc<impl Host>, t: &Arc<Tracker>) {
    let (app, t) = (app.clone(), t.clone());
    app.rt().clone().spawn(async move {
        loop {
            tokio::time::sleep(LISTS_LOOK).await;
            look_for_lists(&app, &t).await;
        }
    });
}

async fn look_for_lists(app: &Arc<impl Host>, t: &Tracker) {
    if t.check_lists(&anime_lists_dir(app), &animemap::Sources::default()).await {
        // What was watched without Jellyfin waits for them.
        match_waiting(app);
    }
}

/// The app is in front again: the anime lists may be due.
fn check_anime_lists(app: &Arc<impl Host>) {
    let Some(t) = TRACKER.get().cloned() else { return };
    let app = app.clone();
    app.rt().clone().spawn(async move { look_for_lists(&app, &t).await });
}

/// The app is in front again, or has another connection: a service that was
/// away is asked at once.
pub fn look_again() {
    if let Some(t) = TRACKER.get() {
        t.look.notify_waiters();
    }
}

/// Sends what waits for `s` now rather than at its next retry.
fn retry_waiting(app: &Arc<impl Host>, t: &Tracker, s: Service) {
    // What waits to be matched may have waited for this service too.
    for service in [s.as_str(), SERVICE_LATER] {
        if let Err(e) = app.store().retry_now(Some(service), store::unix_now()) {
            log::warn!("retry_now failed: {e}");
        }
    }
    t.wake.notify_one();
}

/// Shows the result of validating a restored token.
async fn apply_validation(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    s: Service,
    generation: u64,
    r: trackers::Result<Who>,
) {
    match r {
        Ok(who) => {
            if t.generation(s) == generation {
                note_account(app.store(), t, s, &who);
            }
            set_status_if(app, t, generation, s, true, false, format!("Signed in as {}", who.name));
        }
        Err(e) if e.is_unauthorized() => {
            if t.sign_out_if(s, generation) {
                forget_signed_out(app, t, s, generation + 1).await;
            }
        }
        Err(e) => {
            log::info!("{} validation failed: {e}", s.name());
            set_status_if(app, t, generation, s, true, false, LABEL_UNCHECKED);
        }
    }
}

/// After a sign-out by the server (the generation is now `generation`):
/// deletes the saved token and shows "Signed out", unless the user connected
/// again (or disconnected) meanwhile. Returns whether it did.
async fn forget_signed_out(app: &Arc<impl Host>, t: &Arc<Tracker>, s: Service, generation: u64) -> bool {
    save_signed_out(app.store(), t, s);
    if t.generation(s) != generation {
        return false;
    }
    secret_delete(s.token_key()).await;
    if t.generation(s) != generation {
        return false;
    }
    if s == Service::Simkl {
        forget_v1_app(app, t);
    }
    set_status(app, s, false, false, LABEL_SIGNED_OUT);
    true
}

/// Drops the scores remembered for a service: the account changes.
fn forget_scores(app: &Arc<impl Host>, s: Service) {
    if let Err(e) = app.store().cache_clear(&format!("{SCORE_CACHE}{}:", s.as_str())) {
        log::warn!("couldn't forget {} ratings: {e}", s.name());
    }
    // They describe the entries of the account that was connected.
    if let Err(e) = app.store().delete(rewatches_key(s)) {
        log::warn!("couldn't forget the {} rewatches: {e}", s.name());
    }
    // An offer to rate was about that account too.
    app.tell(News::RatingsForgotten);
}

/// Cancel on a service's card, at any point of its sign-in: it may already
/// be in use, with its token saved.
pub fn cancel_sign_in(app: &Arc<impl Host>, s: Service) {
    let Some(t) = TRACKER.get() else { return };
    t.cancel_flow(s);
    let generation = t.bump(s);
    t.clear_client(s);
    // Once a late code no longer shows.
    if s == Service::Simkl {
        set_pin(app, "", "", "", 0);
    }
    t.sign_in_cancelled(s);
    save_signed_out(app.store(), t, s);
    set_status(app, s, false, false, t.label_without(s));
    let t = t.clone();
    app.rt().spawn(async move { forget_token(s.token_key(), || t.generation(s) == generation).await });
}

/// Signs out of `s` and drops what waits for it.
pub fn disconnect(app: &Arc<impl Host>, s: Service) {
    let Some(t) = TRACKER.get() else { return };
    t.cancel_flow(s);
    t.bump(s);
    let simkl_client = t.clients.read().ok().and_then(|c| c.simkl.clone());
    t.clear_client(s);
    if s == Service::Simkl {
        forget_v1_app(app, t);
        if let Some(c) = simkl_client {
            app.rt().spawn(async move {
                if let Err(e) = c.revoke().await {
                    log::info!("couldn't end the sign-in on Simkl's side: {e}");
                }
            });
        }
        set_pin(app, "", "", "", 0);
    }
    // The user chose to stop syncing: drop what's waiting for this service.
    drop_all_waiting(app.store(), s);
    // Before the status, which says whether the sign-in has expired.
    forget_signed_out_state(app.store(), t, s);
    set_status(app, s, false, false, LABEL_NOT_CONNECTED);
    forget_scores(app, s);
    app.tell(News::Disconnected(s));
    let (app2, t2) = (app.clone(), t.clone());
    app.rt().spawn(async move {
        secret_delete(s.token_key()).await;
        refresh_sync_status(&app2, &t2);
    });
}

/// Common end of a successful sign-in: save the token, retry anything that
/// was waiting and show the "Connected" toast. Returns `false` if the flow
/// was replaced meanwhile.
async fn install(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    s: Service,
    generation: u64,
    token: String,
    label: String,
) -> bool {
    let Some(saved) = save_token(s.token_key(), token, || t.generation(s) == generation).await else {
        return false;
    };
    // It may be another account than last time.
    forget_scores(app, s);
    let (msg, error) = connected_message(s, &saved);
    // Checked where Cancel is clicked, so it can't come in between.
    app.on_main({
        let (app, t) = (app.clone(), t.clone());
        move || {
            if t.generation(s) == generation {
                set_status(&app, s, true, false, label);
                app.toast(msg, error);
            }
        }
    });
    retry_waiting(app, t, s);
    app.tell(News::Connected(s));
    true
}

#[cfg(test)]
pub(crate) mod tests;
