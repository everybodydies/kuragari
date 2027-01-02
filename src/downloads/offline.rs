//! Playing downloads without the server, and the progress kept on them.

use super::*;

/// The finished download of `id`, if there is one and its file exists. It goes
/// on where its own account stopped; another one starts it from the
/// beginning, unless the server has yet to hear where that one stopped.
pub fn local_playback(app: &AppRef, id: &str) -> Option<LocalPlayback> {
    let entry = with_entry(id, |e| e.clone())?;
    let Some(mut local) = entry.playback(uuid::Uuid::new_v4().simple().to_string()) else {
        if entry.is_here() {
            // Its file is gone, which Downloads then says.
            look_for_files(app, false);
        }
        return None;
    };
    if of_another(&entry, account(app).as_ref()) {
        local.item.user_data = None;
        local.item = with_unsent(app, local.item);
    }
    Some(local)
}

/// The same for the page of a show or season too: the downloaded episode that
/// Play starts there without the server.
pub fn local_playback_at(app: &AppRef, id: &str) -> Option<LocalPlayback> {
    local_playback(app, id).or_else(|| local_playback(app, &next_here(app, id)?.id))
}

/// The downloaded episode of the show or season `id` that Play starts without
/// the server.
pub fn next_here(app: &AppRef, id: &str) -> Option<Item> {
    let named = crate::library::next_named(id);
    let entries = super::screen::visible_entries();
    Some(with_unsent(app, next_in(&entries, id, named.as_deref())?.item_with_progress()))
}

/// Whether `id` was marked watched and the server hasn't been told yet.
pub fn waits_watched(app: &AppRef, id: &str) -> bool {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return false };
    list.marks_waiting(&acct).get(id).is_some_and(|m| m.played)
}

/// Whether the download of `id` was made for another account than the one
/// signed in. That one's progress isn't kept with it: its owner would seem to
/// have watched it.
pub fn is_anothers(app: &AppRef, id: &str) -> bool {
    let acct = account(app);
    with_entry(id, |e| of_another(e, acct.as_ref())) == Some(true)
}

/// The same of a download in a list.
pub(crate) fn is_foreign(e: &Entry) -> bool {
    of_another(e, mgr().and_then(|m| account(&m.app)).as_ref())
}

/// Signed out, nobody else is: the progress stays with the owner.
pub(super) fn of_another(e: &Entry, account: Option<&(String, String)>) -> bool {
    account.is_some_and(|a| !e.belongs_to(a))
}

/// Whether `id` is downloaded and not deleted since. Doesn't look at the disk.
pub fn is_there(id: &str) -> bool {
    with_entry(id, |e| e.is_here()) == Some(true)
}

/// The downloaded episode after `item` in the same show, for offline
/// up-next. What another account watched of its download isn't told.
pub fn next_downloaded(app: &AppRef, item: &Item) -> Option<Item> {
    let viewer = account(app);
    let mut next = with_entries(|es| kuragari_core::downloads::next_downloaded(es, item, viewer.as_ref())).flatten()?;
    if is_anothers(app, &next.id) {
        next.user_data = None;
        next = with_unsent(app, next);
    }
    Some(next)
}

/// The file of the picture saved with the download of `id`: an episode's own.
pub fn saved_picture(id: &str) -> Option<PathBuf> {
    with_entry(id, |e| e.still().map(PathBuf::from))?.filter(|p| has_picture(p))
}

/// The version of `id` that is downloaded (its media source id).
pub fn version_of(id: &str) -> Option<String> {
    with_entry(id, |e| e.copy().media_source.as_ref().filter(|_| e.is_here()).map(|s| s.id.clone())).flatten()
}

/// [`local_playback`] of an item the server just sent, so where to resume and
/// what was watched elsewhere come from there, unless the server hasn't
/// been told yet what this account watched here.
pub fn local_playback_of(app: &AppRef, item: &Item) -> Option<LocalPlayback> {
    let mut local = local_playback(app, &item.id)?;
    let acct = account(app);
    // Unless another device got further meanwhile.
    let untold = |e: &mut Entry| e.pending_sync && !e.is_behind(item, e.position_ticks) && acct.as_ref().is_some_and(|a| e.belongs_to(a));
    if with_entry(&item.id, untold) != Some(true) {
        local.item.user_data = with_unsent(app, item.clone()).user_data;
    }
    Some(local)
}

/// The items of the finished downloads made for the account signed in.
pub fn finished_items(app: &AppRef) -> Vec<Item> {
    let acct = account(app);
    with_entries(|es| {
        es.iter()
            .filter(|e| e.is_here() && acct.as_ref().is_some_and(|a| e.belongs_to(a)))
            .map(|e| e.item.clone())
            .collect()
    })
    .unwrap_or_default()
}

/// The poster saved with a download (the show's, for an episode).
#[cfg(not(windows))]
pub fn poster_file(id: &str) -> Option<PathBuf> {
    let e = with_entry(id, |e| e.clone()).filter(|e| !e.removed)?;
    let poster = poster_path(&e)?;
    has_picture(&poster).then_some(poster)
}

/// The download of `id` is being opened: no clean-up takes it while it plays.
/// The opening and ending saved with a download.
pub fn songs_of(id: &str) -> kuragari_core::songs::Heard {
    downloads().map(|list| list.songs_of(id)).unwrap_or_default()
}

pub fn note_playing(id: &str) {
    if let Some(d) = downloads() {
        d.note_playing(id);
    }
}

/// Notes the position of a downloaded item while or after it plays.
/// `local`: played from the download, so the server may not know yet.
/// Another account's download only counts as in use.
pub fn note_progress(app: &AppRef, id: &str, position_ticks: i64, finished: bool, local: bool) {
    if is_anothers(app, id) {
        return note_playing(id);
    }
    let at = trackers::iso8601(SystemTime::now());
    if downloads().is_some_and(|d| d.note_progress(id, position_ticks, finished, local, at)) {
        save(app);
        if finished {
            after_watched(app, id);
        }
    }
}

/// Notes where a stream stopped, until the server has it. False if it can't be
/// kept ([`Downloads::keep_streamed`]).
pub fn keep_streamed(app: &AppRef, item: &Item, source: &jellyfin::MediaSource, position_ticks: i64, finished: bool) -> bool {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return false };
    let at = trackers::iso8601(SystemTime::now());
    let kept = list.keep_streamed(item, source, position_ticks, finished, at, &acct);
    if kept {
        save(app);
    }
    kept
}

/// Playback of `id` was stopped. Shows on its download at once: a server that
/// is away can take most of a minute to say so.
pub fn playback_stopped(app: &AppRef, id: &str) {
    let Some(list) = downloads().filter(|_| !is_anothers(app, id)) else { return };
    if with_entry(id, |_| ()).is_none() {
        return;
    }
    list.note_stopped(id);
    let refresh = |app: &AppRef| {
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w)
        });
    };
    refresh(app);
    let (app, id) = (app.clone(), id.to_owned());
    app.rt.clone().spawn(async move {
        tokio::time::sleep(UNSENT_AFTER).await;
        if list.still_unsent(&id) {
            refresh(&app);
        }
    });
}

/// `items`, which the server just sent, with the marks it hasn't heard of.
pub fn show_kept_marks<'a>(app: &AppRef, items: impl IntoIterator<Item = &'a mut Item>) {
    if let (Some(acct), Some(list)) = (account(app), downloads()) {
        items.into_iter().for_each(|item| list.with_kept_marks(item, &acct));
    }
}

/// `item`, which the server just sent, with where this account stopped if the
/// server hasn't been told yet.
pub fn with_unsent(app: &AppRef, item: Item) -> Item {
    match (account(app), downloads()) {
        (Some(acct), Some(list)) => list.with_unsent(item, &acct),
        _ => item,
    }
}

/// The settings for what counts as watched.
pub(super) fn watched_at() -> WatchedAt {
    let p = crate::prefs::get();
    WatchedAt { rule: p.watched_rule(), by_chapters: p.skip_by_chapters }
}

/// Whether a place in `source` (a media source id) holds for the download of
/// `id`, which may be another cut.
pub fn same_cut(id: &str, source: &str) -> bool {
    with_entry(id, |e| e.same_cut(source)).unwrap_or(true)
}

/// Whether a downloaded item is watched, as last known. `None`: this account
/// hasn't downloaded it.
pub fn is_played(app: &AppRef, id: &str) -> Option<bool> {
    let acct = account(app);
    with_entry(id, |e| (!of_another(e, acct.as_ref())).then_some(e.played)).flatten()
}

/// Whether the server may hear that the download `id` plays at `ticks`
/// ([`Downloads::may_report`]).
pub async fn may_report(client: &jellyfin::Client, account: Option<&Account>, id: &str, ticks: i64) -> jellyfin::Result<bool> {
    match (account, downloads()) {
        (Some(acct), Some(list)) => list.may_report(client, acct, id, ticks).await,
        _ => Ok(true),
    }
}

/// The server took a progress report of a local playback: `ticks` isn't
/// offline progress. `real`: that is where it plays, rather than an earlier
/// position, with which the real one stays pending.
pub fn mark_reported(app: &AppRef, id: &str, ticks: i64, real: bool) {
    if !is_anothers(app, id) {
        let covered = with_played(id, |e| e.take_report(ticks)) == Some(true);
        if real && !covered {
            return;
        }
        if covered {
            save(app);
        }
    }
    app.on_ui({
        let app = app.clone();
        move |w| {
            let st = w.global::<AppState>();
            // Playback began offline and the server is back.
            if st.get_offline() {
                st.set_offline(false);
                crate::library::back_online(&app, w);
                crate::tracking::jellyfin_reachable(&app);
                crate::library::refresh_current(&app, w);
                // Home behind the player may still show only downloads.
                if st.get_home_offline() && app.route() != Route::Home {
                    crate::library::load_home(&app, w);
                }
                wake_sync();
            }
        }
    });
}

/// The last report of a playback by `account` ended, see
/// [`Downloads::stop_reported`].
pub fn stop_reported(app: &AppRef, id: &str, account: Option<&Account>, position_ticks: i64, finished: bool, told: bool) {
    let Some(list) = downloads() else { return };
    if list.stop_reported(id, account, position_ticks, finished, told) {
        if told {
            save(app);
            cleanup_removed(app);
        } else {
            wake_sync();
        }
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w)
        });
    }
}

pub(super) fn cleanup_removed(app: &AppRef) {
    if with_entries(drop_removed) == Some(true) {
        save(app);
    }
}

/// The server's view of an item, e.g. from a details page: keeps the
/// download's resume point current unless offline progress is waiting.
/// Also notices when the server has another file of it now.
pub fn server_user_data(app: &AppRef, item: &Item) {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return };
    if list.compare(item, &acct) {
        save(app);
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w)
        });
    }
    let Some(ud) = &item.user_data else { return };
    let mut newly = false;
    let changed = with_entry(&item.id, |e| {
        let (changed, watched) = if e.belongs_to(&acct) { list.take_watch(e, ud, watched_at()) } else { (false, false) };
        newly = watched;
        changed
    });
    if changed == Some(true) {
        save(app);
        // The page that asked has it, but Home and Downloads don't.
        app.on_ui({
            let app = app.clone();
            move |w| {
                crate::favourites::mark_home_behind();
                refresh_ui(&app, w);
            }
        });
        if newly {
            finished::note(app, item, false);
        }
        if ud.played {
            apply_cleanup(app, true);
        }
    }
}

/// The chapters in the file of a download made before they were kept with it.
pub fn note_chapters(app: &AppRef, id: &str, chapters: Vec<jellyfin::Chapter>) {
    let noted = with_entry(id, |e| {
        let missing = e.item.chapters.is_empty();
        if missing {
            e.item.chapters = chapters;
        }
        missing
    });
    if noted == Some(true) {
        save(app);
    }
}
