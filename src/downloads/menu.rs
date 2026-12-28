//! Sorting and filtering on the Downloads screen.

use super::*;

/// The Downloads screen's sort and filters.
const FILTERS_KEY: &str = "filters.downloads";

/// The series on the details page, by the key its downloads are filed under,
/// and the season picked among them.
pub(super) static OPEN_SHOW: Mutex<Option<(String, i32)>> = Mutex::new(None);
static MENU: Mutex<Option<Menu>> = Mutex::new(None);

/// The Downloads menu, read from the store the first time.
pub(super) fn menu(app: &AppRef) -> Menu {
    let Ok(mut guard) = MENU.lock() else { return filters::downloads_menu() };
    guard
        .get_or_insert_with(|| {
            let mut m = filters::downloads_menu();
            match app.store.get::<Saved>(FILTERS_KEY) {
                Ok(Some(saved)) => m.restore(&saved),
                Ok(None) => {}
                Err(e) => log::warn!("download filters unreadable: {e}"),
            }
            m
        })
        .clone()
}

/// A pick in the Downloads menu: apply, show and remember it.
pub fn filter_changed(app: &AppRef, w: &AppWindow, change: impl FnOnce(&mut Menu) -> bool) {
    let mut m = menu(app);
    if !change(&mut m) {
        return;
    }
    if let Ok(mut guard) = MENU.lock() {
        *guard = Some(m.clone());
    }
    if let Err(e) = app.store.set(FILTERS_KEY, &m.save()) {
        log::warn!("saving download filters: {e}");
    }
    refresh_ui(app, w, false);
}

fn show_menu(w: &AppWindow, m: &Menu) {
    let st = w.global::<AppState>();
    if let Some(ui) = m.update_ui(&st.get_downloads_filters()) {
        st.set_downloads_filters(ui);
    }
    st.set_downloads_filter_label(m.label("sort").into());
    st.set_downloads_filter_active(m.active() as i32);
    if let Some(t) = m.tokens_ui(&st.get_downloads_filter_tokens()) {
        st.set_downloads_filter_tokens(t);
    }
}

/// What the menu has picked.
fn arrange(m: &Menu) -> Arrange {
    let (sort, descending) = m.sort("sort");
    Arrange {
        sort: match sort {
            "size" => SortBy::Size,
            "title" => SortBy::Title,
            _ => SortBy::Added,
        },
        descending,
        watched: match m.one("watched") {
            "unwatched" => Some(Seen::Unwatched),
            "progress" => Some(Seen::Progress),
            "watched" => Some(Seen::Watched),
            _ => None,
        },
        auto: match m.one("sync") {
            "synced" => Some(true),
            "manual" => Some(false),
            _ => None,
        },
    }
}

/// Sorts the cards, and leaves them all in.
pub(super) fn sort_as_picked(m: &Menu, list: &[Entry], groups: [&mut Vec<DownloadGroup>; 2]) {
    let keys = arranged(list, Arrange { watched: None, auto: None, ..arrange(m) }, |_| false);
    for groups in groups {
        groups.sort_by_key(|g| keys.iter().position(|k| g.id == *k));
    }
}

/// Sorts and filters the cards.
pub(super) fn apply_menu(w: &AppWindow, m: &Menu, list: &[Entry], shows: &mut Vec<DownloadGroup>, movies: &mut Vec<DownloadGroup>) {
    let (rules, on_list) = (rules(), watching::shows());
    let keys = arranged(list, arrange(m), |key| menu_value(rules.get(key), on_list.contains(key)) != 0);
    let rank = |k: &str| keys.iter().position(|x| x == k);
    for groups in [&mut *shows, &mut *movies] {
        groups.retain(|g| rank(&g.id).is_some());
        groups.sort_by_key(|g| rank(&g.id));
    }

    mark_selected(Place::Shows, shows, |g| &g.id, |g| &mut g.selected);
    mark_selected(Place::Movies, movies, |g| &g.id, |g| &mut g.selected);
    show_menu(w, m);
}
