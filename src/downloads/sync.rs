//! The sync worker: sends offline progress to Jellyfin and wakes the passes
//! over synced shows.

use kuragari_core::cut_short::Left;

use super::*;

/// How often offline progress is retried when nothing else wakes the worker.
const SYNC_INTERVAL: Duration = Duration::from_secs(60);

/// Checks synced and finished shows on the next pass, e.g. after a
/// setting that affects them changed.
pub fn check_finished_soon() {
    if let Some(m) = mgr() {
        m.shows_dirty.store(true, Ordering::SeqCst);
        m.sync_wake.notify_one();
    }
}

/// The Watching list's settings changed: shows what applies now and checks
/// the list again.
pub fn watching_changed(app: &AppRef, w: &AppWindow) {
    watching::follow(app);
    refresh_ui(app, w);
    check_finished_soon();
}

/// Tries to send offline progress, and downloads waiting for the server, now
/// (e.g. it answered again).
pub fn wake_sync() {
    if let Some(m) = mgr() {
        m.sync_wake.notify_one();
        m.server_wake.notify_one();
    }
}

/// Counts the title as watched that the app was closed in near its end.
fn count_left(app: &AppRef, left: &mut Left) {
    if let (Some(list), Some(account)) = (downloads(), account(app)) {
        if left.count(&app.store, list, &account).is_some() {
            save(app);
            let app = app.clone();
            app.clone().on_ui(move |w| refresh_ui(&app, w));
        }
        if let Some(title) = left.tell(&app.store, &account) {
            // Whether the show is asked about depends on the services too.
            finished::note(app, &title.item, title.item.played());
            crate::tracking::finished_at(app, title.item, title.at);
        }
    }
}

pub(super) async fn sync_worker(app: AppRef) {
    let Some(m) = mgr().cloned() else { return };
    let mut left = Left::read(&app.store);
    // Let sign-in restore first.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut last_show_sync: Option<Instant> = None;
    // The start looked for every file.
    let mut looked = Instant::now();
    loop {
        let all = looked.elapsed() >= SHOW_SYNC_INTERVAL;
        look_for_files(&app, true);
        if all && look_for_files(&app, false) {
            looked = Instant::now();
        }
        count_left(&app, &mut left);
        if let Some(host) = Desk::new(&app) {
            if look_at_disk(&host).await {
                let app2 = app.clone();
                app.on_ui(move |w| refresh_ui(&app2, w));
            }
        }
        // Queued downloads waiting for the server, e.g. after sign-in, or for room.
        pump(&app);
        measure_held_back(&app).await;
        sync_pass(&app).await;
        crate::download_info::tidy(&app).await;
        take_marks(&app).await;
        if app.jf().is_some()
            && (m.shows_dirty.swap(false, Ordering::SeqCst)
                || last_show_sync.is_none_or(|t| t.elapsed() >= SHOW_SYNC_INTERVAL))
        {
            // First, or a show's next episode under a new id is downloaded twice.
            look_for_newer(&app).await;
            sync_shows(&app).await;
            ask_watched(&app).await;
            finished_pass(&app).await;
            finished::pass(&app).await;
            last_show_sync = Some(Instant::now());
            // On its own, as many downloads take a while.
            let app = app.clone();
            tokio::spawn(async move { fill_in(&app).await });
        }
        // "Delete N days after watching" comes due with time.
        apply_cleanup(&app, true);
        // Those that played when their newer file came.
        let_go(&app);
        replace_next(&app).await;
        tokio::select! {
            _ = m.sync_wake.notified() => {}
            _ = tokio::time::sleep(SYNC_INTERVAL) => {}
        }
    }
}

/// Asks the server which finished downloads have another file there now.
async fn look_for_newer(app: &AppRef) {
    let (Some(client), Some(acct), Some(list)) = (app.jf(), account(app), downloads()) else { return };
    let (changed, looked) = list.look_for_newer(&client, &acct, |e| list.plays(e)).await;
    if let Err(e) = looked {
        log::debug!("newer files on the server: {e}");
    }
    if changed {
        // A show under a new id takes its settings along.
        save_rules(app);
        save(app);
        let app2 = app.clone();
        app.on_ui(move |w| refresh_ui(&app2, w));
    }
}

/// Takes over what was watched on other devices of the downloads that
/// `sync_shows` doesn't look at, films too.
async fn ask_watched(app: &AppRef) {
    let (Some(client), Some(acct), Some(list)) = (app.jf(), account(app), downloads()) else { return };
    let heard = list.ask_watched(&client, &acct, watched_at()).await;
    for item in &heard.watched {
        finished::note(app, item, false);
    }
    if !heard.reached
        && let Some(m) = mgr()
    {
        // Try again on the next pass.
        m.shows_dirty.store(true, Ordering::SeqCst);
    }
    if heard.changed {
        save(app);
        // First, so the question about finished shows isn't about downloads
        // that go anyway.
        apply_cleanup(app, true);
        let app2 = app.clone();
        app.on_ui(move |w| refresh_ui(&app2, w));
        crate::library::server_moved(app);
    }
}

/// Another device was further: says so, and offers the places from here.
fn offer_places(app: &AppRef, kept: Vec<Kept>, acct: Account) {
    let Some((message, label)) = kept_text(&kept, crate::prefs::get().hide_spoilers) else { return };
    app.toast_with_action(message, ToastKind::Info, &label, move |app, w| {
        // Not for somebody who signed in since.
        let Some(list) = downloads().filter(|_| account(app).as_ref() == Some(&acct)) else { return };
        list.use_places_from_here(&kept, &acct);
        save(app);
        refresh_ui(app, w);
        wake_sync();
    });
    // The pages behind it still show the place from here.
    app.on_ui({
        let app = app.clone();
        move |w| {
            crate::library::leave_offline(&app, w);
            refresh_ui(&app, w);
            crate::library::refresh_current(&app, w);
        }
    });
}

async fn sync_pass(app: &AppRef) {
    let (Some(client), Some(acct), Some(list)) = (app.jf(), account(app), downloads()) else { return };
    // First: what was played since comes after them.
    let marked = kuragari_core::marking::later::send(app, &client).await;
    let sent = list.send_progress(&client, &acct).await;
    for there in sent.theirs() {
        server_user_data(app, there);
    }
    if sent.changed {
        save(app);
    }
    offer_places(app, sent.kept, acct);
    let synced = sent.count + marked;
    if synced > 0 {
        // Episodes watched offline can be matched for the trackers now.
        crate::tracking::jellyfin_reachable(app);
        save(app);
        cleanup_removed(app);
        log::info!("synced offline progress for {synced} download(s)");
        app.toast_about(MessageGroup::Sync, format!("Synced what you watched offline ({synced} item{})", plural(synced)));
        app.on_ui({
            let app = app.clone();
            move |w| {
                w.global::<AppState>().set_offline(false);
                crate::library::back_online(&app, w);
                refresh_ui(&app, w);
            }
        });
        crate::library::server_moved(app);
    }
}
