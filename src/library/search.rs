//! Search in the library, or among the downloads while offline.

use kuragari_core::again::{Passes, said};
use kuragari_core::recent;

use super::*;
use crate::again::{self, Part};

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);

/// Applies `change` to the recent searches of whoever is signed in, and shows
/// them on the search page.
pub(super) fn update_recent_searches(app: &AppRef, w: &AppWindow, change: impl FnOnce(&mut Vec<String>)) {
    let list = recent::update(&app.store, crate::downloads::account(app).as_ref(), change);
    let items: Vec<SharedString> = list.iter().map(|q| q.as_str().into()).collect();
    w.global::<AppState>().set_search_recent(model(items));
}

/// What the search filters let through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchScope {
    pub library: bool,
    pub requests: bool,
    pub movies: bool,
    pub shows: bool,
}

impl SearchScope {
    fn of(menu: &Menu) -> Self {
        let source = menu.one("source");
        let kind = menu.one("type");
        SearchScope {
            library: source != "request",
            requests: source != "library",
            movies: kind != "show",
            shows: kind != "movie",
        }
    }
}

/// The current search filters (everything before Search first opens).
pub fn search_scope() -> SearchScope {
    SEARCH
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(SearchScope::of))
        .unwrap_or(SearchScope { library: true, requests: true, movies: true, shows: true })
}

/// Search's menu, with "Show" (library or requests) only while
/// Search asks Seerr.
fn search_menu(app: &AppRef, w: &AppWindow) -> Menu {
    search_menu_checked(app, w).0
}

/// The menu, and whether it was just rebuilt (and shown afresh).
pub(super) fn search_menu_checked(app: &AppRef, w: &AppWindow) -> (Menu, bool) {
    let requests = crate::requests::in_search(w);
    let menu = {
        let Ok(mut guard) = SEARCH.lock() else { return (filters::search_menu(requests), false) };
        let current = guard.as_ref().filter(|m| m.groups.iter().any(|g| g.key == "source") == requests);
        if let Some(m) = current {
            return (m.clone(), false);
        }
        // The picks in use, and the saved one of a "Show" they lacked.
        let saved = guard.as_ref().map(Menu::save).unwrap_or_default().or_keep(saved_filters(app, SEARCH_FILTERS_KEY));
        let mut menu = filters::search_menu(requests);
        menu.restore(&saved);
        *guard = Some(menu.clone());
        menu
    };
    show_search_menu(w, &menu, true);
    (menu, true)
}

/// Rebuilds Search's menu and runs the search on it again: Seerr's results
/// were turned on or off in Settings.
pub fn refresh_search(app: &AppRef, w: &AppWindow) {
    search_menu_checked(app, w);
    search(app, w, w.global::<AppState>().get_search_text().to_string());
}

pub(super) fn show_search_menu(w: &AppWindow, menu: &Menu, fresh: bool) {
    let st = w.global::<AppState>();
    if fresh {
        st.set_search_filters(menu.to_ui());
    } else if let Some(m) = menu.update_ui(&st.get_search_filters()) {
        st.set_search_filters(m);
    }
    st.set_search_filter_active(menu.active() as i32);
}

pub(super) fn go_search(app: &AppRef, w: &AppWindow) {
    show_search_menu(w, &search_menu(app, w), true);
    app.choose(w, Route::Search);
    // Then it searches the downloads.
    if w.global::<AppState>().get_offline() {
        crate::downloads::read_all_posters(app, w);
    }
}

/// Opens Search with `text` in the field and searches the library and
/// Seerr for it. Filters that would hide some of it come off (the saved ones
/// stay).
pub fn search_for(app: &AppRef, w: &AppWindow, text: &str) {
    // The toast that leads here also shows over the player.
    if app.route() == Route::Player {
        crate::syncplay::on_local_stop(app);
        crate::player::stop(app, w);
    }
    let mut menu = search_menu(app, w);
    if menu.reset()
        && let Ok(mut current) = SEARCH.lock()
    {
        *current = Some(menu);
    }
    // Before the screen changes: the field puts its cursor after the text.
    w.global::<AppState>().set_search_text(text.into());
    go_search(app, w);
    search(app, w, text.to_string());
}

/// What the library lacks: on the user's lists, then on Seerr.
fn beyond(app: &AppRef, w: &AppWindow, query: String) {
    crate::lists::search_shelf(app, w, &query);
    crate::requests::search(app, query);
}

fn search_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    vec![w.global::<AppState>().get_search_library()]
}

pub(super) fn search(app: &AppRef, w: &AppWindow, text: String) {
    let generation = next_gen(&GEN.search);
    let query = text.trim().to_string();
    // They have a pause of their own, and don't wait for the library.
    crate::lists::search_services(app, w, &query);
    let st = w.global::<AppState>();
    if query.is_empty() {
        st.set_search_library(model(Vec::new()));
        st.set_search_library_error("".into());
        st.set_search_offline(false);
        st.set_search_busy(false);
        beyond(app, w, String::new());
        return;
    }
    let scope = SearchScope::of(&search_menu(app, w));
    if !scope.library {
        st.set_search_library(model(Vec::new()));
        st.set_search_library_error("".into());
        st.set_search_offline(false);
    }
    // Offline, the downloads answer at once, and the server is still asked
    // in case it is back.
    let from_downloads = scope.library && st.get_offline() && crate::downloads::has_downloads();
    if from_downloads {
        show_download_results(app, w, &query, scope);
    }
    st.set_search_busy(!from_downloads);
    let app2 = app.clone();
    app.spawn(async { tokio::time::sleep(SEARCH_DEBOUNCE).await }, move |w, ()| {
        if !is_current(&GEN.search, generation) {
            return;
        }
        if from_downloads {
            // Seerr may answer while Jellyfin can't: don't wait for that.
            beyond(&app2, w, query.clone());
        }
        search_server(&app2, w, generation, query, scope, from_downloads);
    });
}

/// Shows the downloads that match in place of the library's results.
fn show_download_results(app: &AppRef, w: &AppWindow, query: &str, scope: SearchScope) {
    let st = w.global::<AppState>();
    let cards = crate::download_search::cards(app, query, scope);
    if let Some(m) = sync_model(&st.get_search_library(), cards, |c| c.id.clone()) {
        st.set_search_library(m);
    }
    st.set_search_library_error("".into());
    st.set_search_offline(true);
    crate::lists::search_beside_changed(app, w);
}

/// Something else found the server gone: Search lists the downloads instead.
pub(super) fn search_went_offline(app: &AppRef, w: &AppWindow) {
    let text = w.global::<AppState>().get_search_text();
    let scope = SearchScope::of(&search_menu(app, w));
    if !text.trim().is_empty() && scope.library && crate::downloads::has_downloads() {
        show_download_results(app, w, text.trim(), scope);
    }
}

/// The downloads changed: so may Search's results, while it shows those.
pub fn refresh_download_results(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    if st.get_search_offline() {
        show_download_results(app, w, st.get_search_text().trim(), search_scope());
    }
}

/// Asks the server. `from_downloads`: the matching downloads show meanwhile,
/// and stay if it can't be reached.
fn search_server(app: &AppRef, w: &AppWindow, generation: u64, query: String, scope: SearchScope, from_downloads: bool) {
    let mut kinds = Vec::new();
    if scope.movies {
        kinds.push(ItemKind::Movie);
    }
    if scope.shows {
        kinds.extend([ItemKind::Series, ItemKind::Episode]);
    }
    let Some(client) = (if scope.library { app.jf() } else { None }) else {
        // Signed out, or only looking for titles to request.
        let st = w.global::<AppState>();
        st.set_search_busy(false);
        st.set_search_library_error("".into());
        beyond(app, w, query);
        return;
    };
    let by_itself = again::begin(app, Part::Search);
    let app2 = app.clone();
    let q = query.clone();
    app.spawn(
        async move {
            client.search_kinds(&q, &kinds, 40).await.map(|items| {
                items
                    .iter()
                    .map(|i| {
                        let mut card = poster_card(&client, i);
                        card.subtitle = search_subtitle(card.kind, &card.subtitle);
                        card
                    })
                    .collect::<Vec<_>>()
            })
        },
        move |w, result| {
            if !is_current(&GEN.search, generation) {
                return;
            }
            let st = w.global::<AppState>();
            st.set_search_busy(false);
            let missed = result.as_ref().err().and_then(Passes::again);
            let again = query.clone();
            again::settle(&app2, Part::Search, missed, move |app, w| {
                if is_current(&GEN.search, generation) {
                    let offline = w.global::<AppState>().get_search_offline();
                    search_server(app, w, generation, again.clone(), scope, offline);
                }
            });
            let answered = result.is_ok();
            match result {
                Ok(cards) => {
                    st.set_search_library_error("".into());
                    st.set_search_offline(false);
                    // Set the model before loading images: cached images
                    // arrive synchronously and update the current model.
                    st.set_search_library(model(cards.iter().map(CardData::to_card).collect()));
                    load_card_images(&app2, &cards, search_models);
                    leave_offline(&app2, w);
                }
                Err(jellyfin::Error::Unauthorized) => report(&app2, w, "Search failed", &jellyfin::Error::Unauthorized),
                // Still offline; Seerr has been asked.
                Err(e) if e.is_away() && from_downloads => {
                    log::debug!("search while offline: {e}");
                    return;
                }
                Err(e) if e.is_away() && crate::downloads::has_downloads() => {
                    log::debug!("search: {e}; showing downloads");
                    show_download_results(&app2, w, &query, scope);
                    // Not offline yet: that is for the one who follows the
                    // server to say. Back online searches again, which would
                    // never end if only searching fails.
                }
                // Something answered, but not with results. The downloads stay,
                // also when they came up while this search was running.
                Err(e) if st.get_offline() && st.get_search_offline() => {
                    if by_itself {
                        return;
                    }
                    let message = format!("Couldn't search your library: {}", friendly(&e));
                    app2.toast(message, true);
                    if from_downloads {
                        return;
                    }
                }
                // Shown in place of the library results, with Try again.
                Err(e) => {
                    st.set_search_library(model(Vec::new()));
                    st.set_search_offline(false);
                    let reason = match &e {
                        e if e.is_away() => {
                            let server = st.get_server_name();
                            let server = if server.is_empty() { "the server".to_string() } else { server.to_string() };
                            format!("{server} can't be reached")
                        }
                        other => friendly(other),
                    };
                    let message = format!("Couldn't search your library: {reason}.");
                    st.set_search_library_error(said(&message, missed).into());
                }
            }
            crate::lists::search_beside_changed(&app2, w);
            // Seerr's results leave out what the library has, and so does the
            // row of the user's lists. Both ask again by themselves for their own.
            if answered || !by_itself {
                beyond(&app2, w, query);
            }
        },
    );
}

/// Puts an item's title and the line under it in the player.
pub fn show_player_titles(w: &AppWindow, item: &Item) {
    let (title, subtitle) = player_titles(item);
    w.set_media_title(title);
    let st = w.global::<AppState>();
    st.set_player_subtitle(subtitle);
    st.set_player_safe_subtitle(kuragari_core::play::safe_player_line(item).into());
}

/// The player's title and the line under it.
pub fn player_titles(item: &Item) -> (SharedString, SharedString) {
    let (title, subtitle) = kuragari_core::play::player_titles(item);
    (title.into(), subtitle.into())
}
