//! The list of downloads as this app keeps it: the shared state and what
//! wakes its workers, and writing it.

use super::*;

pub(super) struct Manager {
    pub(super) app: AppRef,
    pub(super) list: Downloads,
    /// The saved list couldn't be read or backed up: don't overwrite it.
    pub(super) read_only: bool,
    /// Saves asked for so far.
    pub(super) save_requested: AtomicU64,
    /// The save lock: the last request whose changes are written.
    pub(super) save_written: Mutex<u64>,
    pub(super) sync_wake: tokio::sync::Notify,
    pub(super) cellular_wake: tokio::sync::Notify,
    pub(super) server_wake: tokio::sync::Notify,
    /// Held across snapshot and write of the rules.
    pub(super) rules_save: Mutex<()>,
    /// Synced shows should be checked on the next sync pass.
    pub(super) shows_dirty: AtomicBool,
}

pub(super) static MANAGER: OnceLock<Arc<Manager>> = OnceLock::new();

pub(super) fn mgr() -> Option<&'static Arc<Manager>> {
    MANAGER.get()
}

pub(crate) fn downloads() -> Option<&'static Downloads> {
    mgr().map(|m| &m.list)
}

pub(super) fn with_entries<T>(f: impl FnOnce(&mut Vec<Entry>) -> T) -> Option<T> {
    downloads()?.with_entries(f)
}

pub(super) fn with_entry<T>(id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
    downloads()?.with_entry(id, f)
}

/// As [`Downloads::with_played`](kuragari_core::downloads::Downloads::with_played).
pub(super) fn with_played<T>(id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
    downloads()?.with_played(id, f)
}

/// What Settings say about what may start.
pub(super) fn limits() -> Limits {
    let p = crate::prefs::get();
    Limits { space: space_limit(), at_once: p.download_concurrency.clamp(1, 4) as usize, quality: p.download_quality }
}

/// Asks for the list to be saved. The write happens on a blocking thread;
/// saves asked for in quick succession are written once.
pub(super) fn save(app: &AppRef) {
    let Some(m) = mgr() else { return };
    let seq = m.save_requested.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    app.rt.clone().spawn_blocking(move || {
        write_list(&app, seq);
        // Every change is saved, so this is where a show's last waiting
        // episode finishing, failing or going away shows.
        announce_finished(&app);
    });
}

/// Ids of finished downloads the user hasn't been notified of yet.
pub(super) static FINISHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Sends a notification for finished downloads: a movie by itself, a show
/// once none of its episodes are still coming ([`is_coming`]).
pub(super) fn announce_finished(app: &AppRef) {
    let Ok(mut finished) = FINISHED.lock() else { return };
    if finished.is_empty() {
        return;
    }
    let acct = account(app);
    let can_start = may_start() && !matches!(server(), Server::Away | Server::SignedOut);
    // Worked out here: what just finished can have made room.
    let ready = |e: &Entry| acct.as_ref().is_some_and(|a| e.belongs_to(a));
    let no_room = downloads().map(|d| d.no_room(&limits(), ready)).unwrap_or_default();
    let groups = with_entries(|es| take_finished(&mut finished, es, |e| is_coming(e, acct.as_ref(), can_start, &no_room))).unwrap_or_default();
    drop(finished);
    for items in groups {
        crate::notify::downloaded(app, &items);
    }
}

/// Writes the download list now, on this thread. Call as Kuragari quits,
/// after the player has stopped: saves still waiting for a blocking thread
/// are dropped when the runtime shuts down.
/// Writes any pending save of the list now. Called from `main` at quit.
pub fn flush(app: &AppRef) {
    if let Some(m) = mgr() {
        write_list(app, m.save_requested.load(Ordering::SeqCst));
    }
}

/// Writes a snapshot that includes every change saved up to `seq`, unless
/// a newer write already did. The snapshot is taken under the save lock,
/// so an older snapshot is never written after a newer one.
fn write_list(app: &AppRef, seq: u64) {
    let Some(m) = mgr() else { return };
    let Ok(mut written) = m.save_written.lock() else { return };
    if *written >= seq {
        return;
    }
    let upto = m.save_requested.load(Ordering::SeqCst);
    if m.read_only {
        *written = upto;
        return;
    }
    let (list, trash) = match m.list.saved() {
        Ok(v) => v,
        Err(e) => {
            log::warn!("couldn't save the download list: {e}");
            return;
        }
    };
    match app.store.set_all(&[(KEY, &list), (TRASH_KEY, &trash)]) {
        Ok(()) => *written = upto,
        Err(e) => log::warn!("couldn't save the download list: {e}"),
    }
}

/// Looks whether files that were missing are back, their drive connected again,
/// and unless only those are asked for (`lost`), whether others went away. A
/// drive may be slow to answer or not answer at all, so nothing waits for it.
/// `false`: the last look of this kind is still going on.
pub(super) fn look_for_files(app: &AppRef, lost: bool) -> bool {
    // Each its own, so files that are back are found while another drive is slow.
    static LOOKING: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
    let looking = &LOOKING[usize::from(lost)];
    let Some(list) = downloads().filter(|list| list.has_files_to_find(lost)) else { return true };
    if looking.swap(true, Ordering::SeqCst) {
        return false;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let changed = list.look_for_files(lost, file_len);
        looking.store(false, Ordering::SeqCst);
        if changed {
            save(&app);
            app.clone().on_ui(move |w| refresh_ui(&app, w, true));
        }
    });
    true
}

/// The signed-in (server id, user id), if any.
pub fn account(app: &AppRef) -> Option<(String, String)> {
    let s = app.jf()?.session()?;
    Some((s.server_id, s.user_id))
}
