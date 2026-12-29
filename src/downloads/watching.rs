//! Auto-download for the Watching lists on AniList, MyAnimeList and Simkl, each with its own
//! switch (Settings, Auto-download).
//!
//! Every show on them that is in the library keeps its next few
//! episodes downloaded, up to a total for all of them together. A show with
//! its own auto-download number goes by that instead and doesn't count
//! toward the total; one left out by hand (`ShowRule::left_out`) gets none.
//!
//! Only the seasons on the list count, and with "Continue with next season"
//! the one after them once they run out. AniList has an entry per season, so
//! each library episode is placed in its entry (Fix match first), and what
//! AniList says was watched counts as watched even when Jellyfin has no
//! record of it. Simkl has a TV show in one piece, with all its seasons. The
//! lists are the copies in `kuragari_core::followed`, which Home and the
//! Calendar share, so this adds few requests to the services.
//!
//! Reading the lists, the sharing out and the total are in
//! [`kuragari_core::downloads`].

use super::*;

use crate::tracking::Service;

/// What the last check found.
static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// The shows whose episodes it read from Jellyfin.
static READ: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn found() -> Found {
    FOUND.lock().ok().and_then(|g| g.clone()).unwrap_or_default()
}

/// Notes how a check went, and keeps it for the next start.
fn change_found(app: &AppRef, change: impl FnOnce(&mut Found)) {
    let Ok(mut g) = FOUND.lock() else { return };
    let now = g.get_or_insert_default();
    let before = now.clone();
    change(now);
    now.save(&before, &app.store);
    drop(g);
    follow(app);
}

/// Brings the shows set to "as in Settings" in line with the number there and
/// with what the lists have.
pub(super) fn follow(app: &AppRef) {
    let (next, listed) = (crate::prefs::get().auto_watching_per_show, shows());
    if downloads().and_then(|d| d.with_rules(|r| follow_settings(r, next, &listed))) == Some(true) {
        save_rules(app);
    }
}

fn set_read(shows: HashSet<String>) {
    if let Ok(mut g) = READ.lock() {
        *g = Some(shows);
    }
}

/// Reads what the last run found, before this run's first check.
pub(super) fn init(app: &AppRef) {
    if let Ok(mut g) = FOUND.lock() {
        *g = Some(Found::read(&app.store));
    }
}

/// The lists that are switched on.
fn which() -> Which {
    let prefs = crate::prefs::get();
    Which { anilist: prefs.auto_watching, mal: prefs.auto_watching_mal, simkl: prefs.auto_watching_simkl }
}

/// The library shows on the lists that are switched on, as of the last check.
pub(super) fn shows() -> HashSet<String> {
    found().shows(which())
}

/// The shows whose watched state the last check brought up to date.
pub(super) fn just_read() -> HashSet<String> {
    READ.lock().ok().and_then(|g| g.clone()).unwrap_or_default()
}

/// Settings' line under a list's switch.
pub(super) fn status(service: Service) -> String {
    found().status(service)
}

/// Settings' line about the total.
pub(super) fn total_status() -> String {
    let rules = rules();
    let used = with_entries(|es| es.iter().filter(|e| counts(e, &rules)).count()).unwrap_or(0);
    total_text(used, crate::prefs::get().auto_watching_total)
}

/// What a check added and took away.
#[derive(Default)]
pub(super) struct Checked {
    /// (show, ids of its new episodes)
    pub added: Vec<(String, Vec<String>)>,
    pub dropped: usize,
    /// Something was watched on another device, on AniList or on Simkl.
    pub watched: bool,
}

/// Checks the Watching lists and queues what is missing. `client` is the
/// signed-in Jellyfin.
pub(super) async fn check(app: &AppRef, client: &jellyfin::Client) -> Checked {
    let mut out = Checked::default();
    set_read(HashSet::new());
    let (Some(downloads), Some(acct)) = (downloads(), account(app)) else { return out };
    let next_season = crate::prefs::get().auto_watching_next_season;
    let Ok(lists) = read_lists(app, client, &acct, which(), next_season, &found().seasons).await else { return out };
    change_found(app, |f| lists.note(f));
    if lists.silent() {
        return out;
    }
    // Off, or signed out: what is on disk stays.
    let Some(mapper) = &lists.mapper else {
        out.dropped = apply(app, &Looked::default()).dropped;
        return out;
    };
    let (shows, keep) = lists.shows(&found());
    let n = crate::prefs::get().auto_watching_per_show as usize;
    let again = |key: &str, episodes: &[Item], played: &HashSet<String>| {
        kuragari_core::rewatch::going_on(&**app, &acct.1, key, episodes, played, n)
    };
    let mut looked = downloads.look_watching(client, &acct, &shows, mapper, n, next_season, watched_at(), again).await;
    looked.keep.extend(keep);
    if !looked.away {
        let answers = lists.asker.clone().ask(looked.asks()).await;
        downloads.go_on(&mut looked, &answers);
    }
    for ep in &looked.elsewhere {
        finished::note(app, ep, false);
    }
    out.watched = looked.changed;
    set_read(looked.read.clone());
    if looked.away {
        // Try again on the next pass.
        if let Some(m) = mgr() {
            m.shows_dirty.store(true, Ordering::SeqCst);
        }
        return out;
    }
    if account(app).as_ref() == Some(&acct) {
        change_found(app, |f| lists.finish(&looked, next_season, f));
    }
    let done = apply(app, &looked);
    (out.added, out.dropped) = (done.added, done.dropped);
    out.watched |= done.watched;
    out
}

/// Brings the download list in line with what was looked up.
fn apply(app: &AppRef, looked: &Looked) -> Checked {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return Default::default() };
    let total = || which().any().then_some(crate::prefs::get().auto_watching_total as usize);
    let Some(done) = list.apply_watching(looked, &acct, total) else { return Default::default() };
    let dropped = done.gone.len();
    // Not while the rules are locked: this takes `running`, which comes first.
    discard_files(app, done.gone);
    Checked { added: done.added, dropped, watched: done.marked }
}
