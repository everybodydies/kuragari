//! Rules per show, and deleting what has been watched.

use super::*;

pub(super) fn save_rules(app: &AppRef) {
    let Some(m) = mgr() else { return };
    // Snapshot and write under one lock, so writes land in order.
    let Ok(_guard) = m.rules_save.lock() else { return };
    let Some(rules) = m.list.saved_rules() else { return };
    if let Err(e) = app.store.set(RULES_KEY, &rules) {
        log::warn!("couldn't save show download settings: {e}");
    }
}

pub(super) fn rules() -> HashMap<String, ShowRule> {
    downloads().map(Downloads::rules).unwrap_or_default()
}

/// A show's rule, or the default one.
pub fn rule(key: &str) -> ShowRule {
    rules().remove(key).unwrap_or_default()
}

/// Changes a show's rule, drops it once it says nothing, and checks the
/// show for episodes to download.
pub(super) fn set_rule(app: &AppRef, w: &AppWindow, key: &str, title: &str, f: impl FnOnce(&mut ShowRule)) {
    let Some(m) = mgr() else { return };
    if key.is_empty() {
        return;
    }
    m.list.change_rule(key, title, f);
    save_rules(app);
    m.shows_dirty.store(true, Ordering::SeqCst);
    wake_sync();
    refresh_ui(app, w, false);
}

/// The cleanup that applies to a show's episodes.
pub(super) fn effective_cleanup(key: &str) -> Cleanup {
    rule(key).cleanup.unwrap_or_else(|| crate::prefs::get().cleanup())
}

/// [`cleanup_for`] every download, by the current settings. One whose show
/// is just being started again stays: it isn't marked unwatched yet.
fn current_cleanup() -> impl Fn(&Entry) -> Cleanup {
    let global = crate::prefs::get().cleanup();
    let rules = rules();
    let starting = crate::rewatch::starting();
    move |e| if starting.contains(&e.id) { Cleanup::Keep } else { cleanup_for(e, &rules, global) }
}

/// The changes not answered yet, one per setting that changed: how each was
/// before, for Cancel.
const PENDING_KEY: &str = "download_cleanup_pending";
static PENDING: Mutex<Vec<Revert>> = Mutex::new(Vec::new());

/// How many [`KeepWatched`] there are.
pub(super) static KEEPING: AtomicUsize = AtomicUsize::new(0);

/// While it lives, nothing is deleted for having been watched, as when rules
/// for that come with an import that can still be undone.
pub struct KeepWatched(());

pub fn keep_watched() -> KeepWatched {
    KEEPING.fetch_add(1, Ordering::SeqCst);
    KeepWatched(())
}

impl Drop for KeepWatched {
    fn drop(&mut self) {
        KEEPING.fetch_sub(1, Ordering::SeqCst);
        check_finished_soon();
    }
}

/// Whether nothing may be deleted by a rule for now.
pub(super) fn pending() -> bool {
    KEEPING.load(Ordering::SeqCst) > 0 || PENDING.lock().map(|p| !p.is_empty()).unwrap_or(false)
}

/// What the current rules would delete now: (downloads, bytes).
fn cleanup_preview() -> (usize, u64) {
    downloads().map(|d| d.would_clean_up(now_unix(), None, current_cleanup())).unwrap_or_default()
}

/// A cleanup rule changed. If that deletes anything now, ask first: the
/// Settings group or the show's page shows what goes, with Delete and
/// Cancel; until then nothing is deleted.
pub fn cleanup_changed(app: &AppRef, w: &AppWindow, revert: Revert) {
    let scope = match &revert {
        Revert::Settings(_) => "settings".to_string(),
        Revert::Show(key, _) => key.clone(),
    };
    if let Ok(mut p) = PENDING.lock() {
        note_change(&mut p, revert);
    }
    check_finished_soon();
    let (n, bytes) = cleanup_preview();
    let st = w.global::<AppState>();
    if n == 0 {
        // Nothing to delete: the change simply applies.
        if let Ok(mut p) = PENDING.lock() {
            p.clear();
        }
        crate::app::log_failure("clearing the clean-up question", app.store.delete(PENDING_KEY));
        st.set_cleanup_confirm_scope("".into());
        return;
    }
    if let Ok(waiting) = PENDING.lock() {
        crate::app::log_failure("saving the clean-up question", app.store.set(PENDING_KEY, &*waiting));
    }
    st.set_cleanup_confirm_scope(scope.into());
    st.set_cleanup_confirm_count(n as i32);
    st.set_cleanup_confirm_text(cleanup_text(n, bytes).into());
}

/// The answer to `cleanup_changed`'s question.
pub(super) fn confirm_cleanup(app: &AppRef, w: &AppWindow, yes: bool) {
    let waiting = PENDING.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
    crate::app::log_failure("clearing the clean-up question", app.store.delete(PENDING_KEY));
    w.global::<AppState>().set_cleanup_confirm_scope("".into());
    if yes {
        apply_cleanup(app, true);
    } else {
        // The question counted what all of them delete, wherever it showed.
        if waiting.len() > 1 {
            app.toast_info(format!("Took back all {} changes to After watching", waiting.len()));
        }
        for r in waiting {
            undo_change(app, w, r);
        }
    }
}

/// Undoes changes left unanswered when Kuragari closed, rather than delete
/// without a yes.
pub(super) fn undo_unanswered(app: &AppRef, w: &AppWindow) {
    let waiting = unanswered(&app.store);
    if waiting.is_empty() {
        return;
    }
    log::info!("undoing {} unconfirmed cleanup change(s)", waiting.len());
    for r in waiting {
        undo_change(app, w, r);
    }
    crate::app::log_failure("clearing the clean-up question", app.store.delete(PENDING_KEY));
}

/// The saved changes. Older versions kept only one, not in a list.
pub(super) fn unanswered(store: &store::Store) -> Vec<Revert> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        All(Vec<Revert>),
        One(Revert),
    }
    match store.get::<Saved>(PENDING_KEY) {
        Ok(Some(Saved::All(all))) => all,
        Ok(Some(Saved::One(one))) => vec![one],
        Ok(None) => Vec::new(),
        Err(e) => {
            log::warn!("couldn't read the clean-up question: {e}");
            Vec::new()
        }
    }
}

fn undo_change(app: &AppRef, w: &AppWindow, revert: Revert) {
    match revert {
        Revert::Settings(c) => crate::prefs::set_cleanup(app, w, c),
        Revert::Show(key, c) => {
            if let Some(d) = downloads() {
                d.with_rules(|rules| {
                    if let Some(r) = rules.get_mut(&key) {
                        r.cleanup = c;
                        if r.is_default() {
                            rules.remove(&key);
                        }
                    } else if c.is_some() {
                        rules.insert(key.clone(), ShowRule { cleanup: c, ..ShowRule::default() });
                    }
                });
            }
            save_rules(app);
            refresh_ui(app, w, false);
        }
    }
}

/// Deletes watched downloads that are due. `announce`: say so in a toast
/// (not when it happens as playback ends; the list shows it).
pub fn apply_cleanup(app: &AppRef, announce: bool) {
    let Some(list) = downloads() else { return };
    // A rule change is waiting for a yes: delete nothing meanwhile.
    let (removed, stamped) = list.clean_up(now_unix(), current_cleanup(), pending);
    if removed.is_empty() {
        if stamped {
            save(app);
        }
        return;
    }
    let n = removed.len();
    log::info!("deleted {n} watched download(s)");
    discard_files(app, removed);
    save(app);
    cleanup_removed(app);
    if announce {
        app.toast_about(MessageGroup::Downloads, format!("Deleted {n} watched download{}", plural(n)));
    }
    app.on_ui({
        let app = app.clone();
        move |w| refresh_ui(&app, w, true)
    });
    wake_sync();
}

/// A download was watched to the end: delete what's due and, for a
/// synced show, fetch the next episode.
pub fn after_watched(app: &AppRef, id: &str) {
    apply_cleanup(app, false);
    // Fetch the next synced episode, and see whether the show is done.
    if with_entry(id, |e| e.item.kind == ItemKind::Episode) == Some(true) {
        check_finished_soon();
    }
}
