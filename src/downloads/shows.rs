//! Synced shows: keeping the next few episodes of a show downloaded.

use super::*;

/// Deletes downloads (watched or not) and refreshes the screens.
pub(super) fn remove_entries(app: &AppRef, ids: &[String]) {
    let removed = downloads().map(|d| d.remove(ids)).unwrap_or_default();
    if removed.is_empty() {
        return;
    }
    discard_files(app, removed);
    save(app);
    cleanup_removed(app);
    app.on_ui({
        let app = app.clone();
        move |w| refresh_ui(&app, w, true)
    });
    wake_sync();
}

/// Turns auto-download off for these shows. Returns the rules it changed,
/// as they were.
pub(super) fn stop_sync(app: &AppRef, keys: &HashSet<String>) -> Vec<(String, ShowRule)> {
    let stopped = downloads().and_then(|d| d.with_rules(|r| stop_rules(r, keys))).unwrap_or_default();
    if !stopped.is_empty() {
        save_rules(app);
    }
    stopped
}

/// Leaves the shows among `keys` that are on a Watching list out
/// of its auto-download. Returns their rules as they were.
pub(super) fn leave_out(app: &AppRef, keys: &HashSet<String>) -> Vec<(String, ShowRule)> {
    let on_list = watching::shows();
    let keys: Vec<&String> = keys.iter().filter(|k| on_list.contains(*k)).collect();
    if keys.is_empty() {
        return Vec::new();
    }
    let titles: HashMap<String, String> = with_entries(|es| {
        es.iter().filter_map(|e| Some((group_key(&e.item), e.item.series_name.clone()?))).collect()
    })
    .unwrap_or_default();
    let out = downloads().and_then(|d| d.with_rules(|r| leave_out_rules(r, &keys, &titles))).unwrap_or_default();
    if !out.is_empty() {
        save_rules(app);
    }
    out
}

/// Whether a download of this show plays: one can be seen again.
fn plays_one(key: &str) -> bool {
    let Some(list) = downloads() else { return false };
    with_entries(|es| es.iter().any(|e| group_key(&e.item) == key && list.plays(e))) == Some(true)
}

/// Clears out finished shows: with "Keep the last few", a show that has
/// ended and is fully watched; with "Delete when completed and rated", a
/// show (Simkl) or season (AniList) marked Completed and rated.
pub(super) async fn finished_pass(app: &AppRef) {
    let Some(client) = app.jf() else { return };
    // A cleanup change is waiting for a yes: delete nothing meanwhile.
    if pending() {
        return;
    }
    let when_rated = crate::prefs::get().delete_when_rated;
    let Some(acct) = account(app) else { return };
    let shows = with_entries(|es| watched_shows(es, &acct)).unwrap_or_default();
    for (key, title, all, seasons) in shows {
        let keep_last = matches!(effective_cleanup(&key), Cleanup::KeepLast(_));
        if !(when_rated || (keep_last && all)) {
            continue;
        }
        // Rated the first time round, and not done with this one.
        if crate::rewatch::is_active(app, &key) && !crate::rewatch::shown(app, &client, &key).await.label.is_empty() {
            continue;
        }
        let series = match client.item(&key).await {
            Ok(s) => s,
            Err(e) => {
                log::debug!("finished check of {key}: {e}");
                continue;
            }
        };
        // Just marked, and Undo couldn't bring the files back.
        if is_held(&key, &acct) || pending() || plays_one(&key) {
            continue;
        }
        let name = if title.is_empty() { series.name.clone() } else { title };
        // Looked at again: more may have been queued while the server and
        // the trackers answered.
        let all_seen = || with_entries(|es| seen_show(es, &acct, &key)).flatten();
        let ended = series.status.as_deref() == Some("Ended");
        let fully_watched = series.user_data.as_ref().is_some_and(|u| u.played);
        if keep_last
            && ended
            && fully_watched
            && let Some(ids) = all_seen()
        {
            remove_entries(app, &ids);
            stop_sync(app, &HashSet::from([key.clone()]));
            app.toast_about(MessageGroup::Downloads, format!("Deleted {name}: it has ended and you've watched it all"));
            continue;
        }
        if !when_rated {
            continue;
        }
        let done = crate::tracking::finished(app, &series, &seasons).await;
        if is_held(&key, &acct) || pending() || plays_one(&key) {
            continue;
        }
        if let Some(f) = done.iter().find(|f| f.season.is_none())
            && let Some(ids) = all_seen()
        {
            // First: it names the show by its downloads.
            leave_out(app, &HashSet::from([key.clone()]));
            remove_entries(app, &ids);
            stop_sync(app, &HashSet::from([key.clone()]));
            app.toast_about(MessageGroup::Downloads, format!("Deleted {name}: completed and rated on {}", f.service));
            continue;
        }
        let gone: Vec<i32> = done.iter().filter_map(|f| f.season).collect();
        if gone.is_empty() {
            continue;
        }
        let ids: Vec<String> = with_entries(|es| {
            es.iter()
                .filter(|e| !e.removed && e.seen() && e.belongs_to(&acct))
                .filter(|e| group_key(&e.item) == key && gone.contains(&season_of(&e.item)))
                .map(|e| e.id.clone())
                .collect()
        })
        .unwrap_or_default();
        remove_entries(app, &ids);
        let seasons_text = gone.iter().map(|s| format!("season {s}")).collect::<Vec<_>>().join(", ");
        app.toast_about(MessageGroup::Downloads, format!("Deleted {name} {seasons_text}: completed and rated on AniList"));
    }
}

/// [`Downloads::note_watched`], and notes what was watched elsewhere. Returns
/// the episodes watched here or there, and whether anything changed.
pub(super) fn note_watched(app: &AppRef, key: &str, episodes: &[Item]) -> (HashSet<String>, bool) {
    let Some(list) = downloads() else { return Default::default() };
    let watched = list.note_watched(&account(app).unwrap_or_default(), key, episodes, watched_at());
    for ep in watched.elsewhere {
        finished::note(app, ep, false);
    }
    (watched.played, watched.changed)
}

/// Checks every synced show and the Watching lists, and queues the
/// episodes they are missing.
pub(super) async fn sync_shows(app: &AppRef) {
    let (Some(client), Some(acct)) = (app.jf(), account(app)) else { return };
    let synced: Vec<(String, u32, String)> =
        rules().into_iter().filter(|(_, r)| r.sync > 0).map(|(k, r)| (k, r.sync, r.title)).collect();
    let mut added: Vec<(String, Vec<String>)> = Vec::new();
    let mut changed = false;
    let mut dropped = 0;
    let mut reached = true;
    let mut errors: Vec<(String, Option<String>)> = Vec::new();
    for (key, n, title) in synced {
        let episodes = match crate::versions::episodes(&client, &key, None).await {
            Ok(e) => {
                errors.push((key.clone(), None));
                e
            }
            Err(e) if server_is_away(&e) => {
                log::debug!("show sync: {e}");
                // Try again on the next pass.
                if let Some(m) = mgr() {
                    m.shows_dirty.store(true, Ordering::SeqCst);
                }
                reached = false;
                break;
            }
            Err(e) => {
                log::warn!("couldn't sync show {key}: {e}");
                errors.push((key.clone(), Some(why_not_checked(&e))));
                continue;
            }
        };
        // Just marked, with Undo still offered: the end of that asks again.
        // And somebody else may be signed in by now.
        if is_held(&key, &acct) || account(app).as_ref() != Some(&acct) {
            continue;
        }
        let (played_here, watched) = note_watched(app, &key, &episodes);
        changed |= watched;
        // A season watched again comes first: it can sit before watched ones.
        let targets = kuragari_core::rewatch::targets(&**app, &acct.1, &key, &episodes, &played_here, n as usize);
        let sync = |d: &Downloads| d.sync_show(&key, &targets, &account(app).unwrap_or_default(), now_unix());
        // Turned off while the server answered (its show was deleted)?
        let Some((gone, new)) = downloads().and_then(sync) else { continue };
        dropped += gone.len();
        discard_files(app, gone);
        if !new.is_empty() {
            added.push((title, new));
        }
    }
    if reached {
        let list = watching::check(app, &client).await;
        added.extend(list.added);
        dropped += list.dropped;
        changed |= list.watched;
    }
    // Remember failures for Settings; tell once when a show starts failing.
    let (newly_failed, _) = downloads().map(|d| d.note_checks(errors)).unwrap_or_default();
    save_rules(app);
    for title in newly_failed {
        app.toast(format!("Couldn't check {title} for new episodes. See Settings, Auto-download."), true);
    }
    let added_total: usize = added.iter().map(|(_, ids)| ids.len()).sum();
    if changed || added_total + dropped > 0 {
        save(app);
    }
    if changed {
        apply_cleanup(app, true);
        // The page may show it as it was before, too.
        crate::library::server_moved(app);
    }
    if added_total + dropped == 0 {
        // Which shows are on the Watching list may have changed.
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w, false)
        });
        return;
    }
    // Says which ones the space limit holds back.
    pump(app);
    let no_room = no_space();
    let started: Vec<(String, usize)> = added
        .into_iter()
        .map(|(title, ids)| (title, ids.iter().filter(|id| !no_room.contains(*id)).count()))
        .collect();
    let total: usize = started.iter().map(|(_, n)| n).sum();
    log::info!("show sync queued {added_total} episode(s), {total} of them with space to download");
    if let Some(what) = new_episodes_text(&started, held()) {
        if held() {
            // None of them starts, so that shows either way.
            app.toast(what + &and_waiting(added_total - total), false);
        } else {
            said(app, what, added_total - total);
        }
    }
    app.on_ui({
        let app = app.clone();
        move |w| refresh_ui(&app, w, true)
    });
}
