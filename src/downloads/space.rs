//! The space limit from Settings, and saying so when something doesn't fit.

use super::*;

/// Settings' space limit in bytes; `None`: no limit.
pub(super) fn space_limit() -> Option<u64> {
    let gb = crate::prefs::get().download_limit;
    (gb > 0).then(|| u64::from(gb) * GB)
}

/// Why downloads wait for space: the limit or the disk.
pub(super) fn room() -> Option<Room> {
    downloads()?.short_of(&limits())
}

/// Ends a toast about downloads when the space limit or the disk holds `n` back. The
/// notice about the limit itself would be replaced by that toast.
pub(super) fn and_waiting(n: usize) -> String {
    short_of_space_text(n, room(), "computer")
}

/// Says `what`, and that `waiting` have no space. If any have none, that shows
/// also with the messages about downloads turned off.
pub(super) fn said(app: &AppRef, what: String, waiting: usize) {
    match waiting {
        0 => app.toast_about(MessageGroup::Downloads, what),
        n => app.toast(what + &and_waiting(n), false),
    }
}

/// Asks the server how big the downloads are that wait for space.
pub(super) async fn measure_held_back(app: &AppRef) {
    let (Some(client), Some(host)) = (app.jf(), Desk::new(app)) else { return };
    if !measure_waiting(&host, &client, &no_space()).await {
        return;
    }
    save(app);
    pump(app);
    app.on_ui({
        let app = app.clone();
        move |w| refresh_ui(&app, w)
    });
}

/// Downloads the space limit holds back, as last shown.
static NO_SPACE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Shows and movies the user has been told are held back, and their
/// downloads (one can turn out to belong to a show).
static NO_SPACE_TOLD: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub(super) fn no_space() -> HashSet<String> {
    NO_SPACE.lock().ok().and_then(|h| h.clone()).unwrap_or_default()
}

pub(super) fn lacks_space(id: &str) -> bool {
    NO_SPACE.lock().is_ok_and(|h| h.as_ref().is_some_and(|h| h.contains(id)))
}

/// Downloads whose newer file comes by itself, as last shown.
static COMING_NEWER: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub(super) fn coming_newer() -> HashSet<String> {
    COMING_NEWER.lock().ok().and_then(|c| c.clone()).unwrap_or_default()
}

/// Works out again which those are.
pub(super) fn update_coming_newer(app: &AppRef) {
    let on = crate::prefs::get().auto_newer && waiting().is_none();
    let now = downloads().zip(account(app)).filter(|_| on).map(|(d, account)| d.coming_newer(&account, &limits()));
    if let Ok(mut coming) = COMING_NEWER.lock() {
        *coming = now;
    }
}

/// Works out again which downloads the limit holds back.
pub(super) fn update_no_space(app: &AppRef) -> HashSet<String> {
    let acct = account(app);
    let ready = |e: &Entry| acct.as_ref().is_none_or(|a| e.belongs_to(a));
    let now = downloads().map(|d| d.no_room(&limits(), ready)).unwrap_or_default();
    if let Ok(mut h) = NO_SPACE.lock() {
        *h = Some(now.clone());
    }
    now
}

/// Says so (with `toast`) when the limit starts holding back a show or
/// movie, once each time.
pub(super) fn announce_no_space(app: &AppRef, toast: bool) {
    let ids = update_no_space(app);
    // (key, title, ids)
    let groups: Vec<(String, String, Vec<String>)> = with_entries(|es| {
        let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
        for e in es.iter().filter(|e| ids.contains(&e.id)) {
            let key = group_key(&e.item);
            match out.iter_mut().find(|(k, ..)| *k == key) {
                Some((.., ids)) => ids.push(e.id.clone()),
                None => out.push((key, e.item.series_name.clone().unwrap_or_else(|| e.item.name.clone()), vec![e.id.clone()])),
            }
        }
        out
    })
    .unwrap_or_default();
    let new: Vec<&String> = {
        let Ok(mut told) = NO_SPACE_TOLD.lock() else { return };
        let before = told
            .replace(groups.iter().flat_map(|(k, _, ids)| ids.iter().chain([k]).cloned()).collect())
            .unwrap_or_default();
        groups
            .iter()
            .filter(|(k, _, ids)| !before.contains(k) && !ids.iter().any(|id| before.contains(id)))
            .map(|(_, title, _)| title)
            .collect()
    };
    match new.as_slice() {
        _ if !toast => {}
        [] => {}
        [title] => toast_no_space(app, title),
        more => toast_no_space(app, &format!("{} titles", more.len())),
    }
}

/// "No room for Meridian under your 50 GB limit", with a way to change that.
pub(super) fn toast_no_space(app: &AppRef, what: &str) {
    let what = if what.is_empty() { "this download" } else { what };
    let room = room();
    let text = no_room_text(what, room, "computer");
    if room.is_some_and(|r| r.disk) {
        // No setting helps.
        return app.toast(text, false);
    }
    app.toast_with_action(
        text,
        ToastKind::Info,
        "Settings",
        |_, w| {
            w.global::<SettingsSearch>().invoke_open(crate::prefs::settings_index::section::DOWNLOADS as i32, "Space limit".into());
        },
    );
}

/// The space limit or the quality changed in Settings.
pub fn space_changed(app: &AppRef, w: &AppWindow) {
    pump(app);
    refresh_ui(app, w);
    // What is left of a show may be held back from now on.
    announce_finished(app);
}
