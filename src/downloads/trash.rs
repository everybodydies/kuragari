//! Deleting with Undo: entries wait here until the toast is gone, then their
//! files go.

use super::*;

//
// A delete from the Downloads screen takes the downloads off the list at
// once and parks them in the trash; their files go when the Undo toast
// ends (time up, closed, another toast, or quitting: `App::flush_undo`).
// Undo puts them back. A batch leaves the trash under its lock exactly
// once, by Undo or by the commit, so neither runs twice. Downloading one
// of them again first finishes its delete, so an id is never on the list
// and in the trash at once.

/// Deletes the downloads `pick` chooses: a show, a season or all of them.
/// With "Stop auto-download when deleting a show" on, a show left without
/// downloads stops auto-downloading too, or the next check would download
/// it again. (Deleting single episodes never does that: the last one may
/// go just because it's watched and the next hasn't aired.)
pub(super) fn trash_shows(app: &AppRef, w: &AppWindow, pick: impl Fn(&Entry) -> bool) {
    trash_stopping(app, w, &pick, |es| emptied_shows(es, &pick));
}

/// Deletes the files picked in select mode. Like a single delete, taking a
/// show's last watched episodes leaves its auto-download on; it stops for a
/// show that loses all its downloads with unwatched ones among several, as
/// those would come straight back.
pub(super) fn trash_files(app: &AppRef, w: &AppWindow, pick: impl Fn(&Entry) -> bool) {
    trash_stopping(app, w, &pick, |es| abandoned_shows(es, &pick));
}

fn trash_stopping(app: &AppRef, w: &AppWindow, pick: impl Fn(&Entry) -> bool, stops: impl Fn(&[Entry]) -> HashSet<String>) {
    let mut stopped = Vec::new();
    if crate::prefs::get().stop_sync_on_delete {
        let keys = with_entries(|es| stops(es)).unwrap_or_default();
        stopped = stop_sync(app, &keys);
        // One that also had its own number is in there already.
        let left = leave_out(app, &keys);
        for (key, was) in left {
            if !stopped.iter().any(|(k, _)| *k == key) {
                stopped.push((key, was));
            }
        }
    }
    // Chosen only now, so episodes a check added until the stop go too.
    let ids: Vec<String> =
        with_entries(|es| es.iter().filter(|e| !e.removed && pick(e)).map(|e| e.id.clone()).collect()).unwrap_or_default();
    trash_ids(app, w, &ids, stopped);
}

/// Deletes downloads with an Undo toast: off the list now, files later.
/// `stopped`: rules whose auto-download went off with them, for the toast
/// and for Undo to turn on again.
pub(super) fn trash_ids(app: &AppRef, w: &AppWindow, ids: &[String], stopped: Vec<(String, ShowRule)>) {
    let Some(list) = downloads() else { return };
    let (batch, taken) = list.trash(ids);
    if taken.is_empty() {
        return;
    }
    let n = taken.len();
    let title = (n == 1).then(|| name_shown(&taken[0])).filter(|t| !t.is_empty());
    save(app);
    refresh_ui(app, w, true);
    pump(app);
    let mut message = match title {
        Some(t) => format!("Deleted {t}"),
        None => format!("Deleted {n} download{}", plural(n)),
    };
    message.push_str(&stopped_text(&stopped));
    app.toast_undo_beside(
        message,
        crate::app::UNDO_DELETE,
        move |app, w| {
            // Before the downloads are back, so the screens show both.
            let resumed = !stopped.is_empty();
            if resumed {
                list.with_rules(|rules| resume_rules(rules, stopped));
                // The number in Settings may be another one by now.
                watching::follow(app);
                save_rules(app);
            }
            restore_trash(app, w, batch);
            if resumed {
                check_finished_soon();
            }
        },
        move |app| commit_trash(app, |b, _| b == batch, true),
    );
}

/// Undo on a delete's toast.
fn restore_trash(app: &AppRef, w: &AppWindow, batch: u64) {
    let Some(list) = downloads() else { return };
    let (n, clash) = list.restore(batch);
    if !clash.is_empty() {
        commit_trash(app, move |b, e| b == batch && clash.contains(&e.id), false);
    }
    save(app);
    refresh_ui(app, w, true);
    pump(app);
    if n == 0 {
        app.toast("Those downloads were already deleted", true);
    }
}

/// Finishes the deletes `pick` chooses ([`Downloads::commit`]): their files go,
/// now on this thread if `inline`, else on a blocking thread.
pub(super) fn commit_trash(app: &AppRef, pick: impl Fn(u64, &Entry) -> bool, inline: bool) {
    let Some(list) = downloads() else { return };
    let Some(done) = list.commit(pick, app.quitting()) else { return };
    if let Some(going) = done.files {
        let app2 = app.clone();
        let work = move || {
            list.delete(&going);
            // Saved once the files are gone.
            save(&app2);
            let app3 = app2.clone();
            app2.on_ui(move |w| {
                pump(&app3);
                // The space it gave back.
                refresh_ui(&app3, w, false);
            });
        };
        if inline {
            work();
        } else {
            let task = app.rt.spawn_blocking(work);
            app.keep_until_exit(app.rt.spawn(async move {
                let _ = task.await;
            }));
        }
    } else {
        save(app);
    }
    if done.waits_for_sync {
        wake_sync();
    }
}

/// Downloading one of `ids` again finishes its delete first (its Undo is
/// gone; the rest of its batch can still be undone), so an id is never on
/// the list and in the trash at once.
pub(super) fn finish_trashed(app: &AppRef, ids: HashSet<String>) {
    if downloads().is_none_or(|d| d.trashed_ids().is_disjoint(&ids)) {
        return;
    }
    commit_trash(app, move |_, e| ids.contains(&e.id), false);
}

/// Deletes the files of downloads taken off the list (or marked removed);
/// see [`Downloads::discard`].
pub(super) fn discard_files(app: &AppRef, gone: Vec<Entry>) {
    let Some(list) = downloads() else { return };
    if let Some(going) = list.discard(gone) {
        delete_files(app, going);
    }
}

/// Deletes files on a blocking thread, then starts what waited for that.
pub(super) fn delete_files(app: &AppRef, going: Going) {
    let Some(list) = downloads() else { return };
    let app = app.clone();
    let rt = app.rt.clone();
    rt.spawn(async move {
        let _ = tokio::task::spawn_blocking(move || list.delete(&going)).await;
        // Downloaded again meanwhile: it can start now.
        let app2 = app.clone();
        app.on_ui(move |w| {
            pump(&app2);
            refresh_ui(&app2, w, false);
        });
    });
}
