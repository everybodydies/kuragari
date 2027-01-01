//! Going back and forward, refreshing, and opening an item from anywhere.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use super::*;

pub(super) fn go_back(app: &AppRef, w: &AppWindow) {
    if app.route() == Route::Player {
        crate::player::stop(app, w);
        return;
    }
    let top = app.pop(w);
    show_again(app, w, top);
}

/// Returns to the page last left with back.
pub(super) fn go_forward(app: &AppRef, w: &AppWindow) {
    // The page of a downloaded show that was made of its downloads, with nothing left of
    // them to show.
    let away = w.global::<AppState>().get_offline();
    let gone = |r: &Route| {
        matches!(r, Route::Details { id } if away && crate::downloads::starts_from_downloads(id) && crate::downloads::show_gone(id))
    };
    let Some(route) = app.forward(w, gone) else { return };
    let st = w.global::<AppState>();
    match &route {
        // Still held, but a card's menu may have marked it watched since.
        Route::Details { id } | Route::EpisodePage { id }
            if st.get_details().id == id.as_str() && !st.get_details_loading() =>
        {
            refresh_current(app, w);
        }
        _ => show_again(app, w, route),
    }
}

/// `route`, open before, shows again: loads what was replaced or changed
/// since.
fn show_again(app: &AppRef, w: &AppWindow, route: Route) {
    // Details pages share one set of properties, so this one may have been
    // replaced by another.
    match route {
        // Made of what is kept here when it was left: the server may be back.
        // Or its last download went meanwhile, and there is nothing to show.
        Route::Details { id }
            if w.global::<AppState>().get_details_saved() && w.global::<AppState>().get_details().id == id.as_str() =>
        {
            if crate::downloads::show_gone(&id) && w.global::<AppState>().get_offline() {
                go_back(app, w);
            } else {
                load_details(app, w, id, None);
            }
        }
        // Something was watched or marked on another device since.
        Route::Details { id } | Route::EpisodePage { id }
            if DETAILS_BEHIND.swap(false, Ordering::SeqCst)
                && w.global::<AppState>().get_details().id == id.as_str()
                && !w.global::<AppState>().get_details_loading() =>
        {
            let season = w.global::<AppState>().get_selected_season();
            load_details(app, w, id, Some(season));
        }
        // One still loading was for the page just left, even with the same id
        // (an episode's own page and its series at that episode).
        Route::Details { id } | Route::EpisodePage { id }
            if w.global::<AppState>().get_details().id != id.as_str()
                || w.global::<AppState>().get_details_loading() =>
        {
            after_leaving(app, w, move |app, w| start_details(app, w, id, ""));
        }
        // A heart pressed since (its Favourites row), or episodes marked.
        Route::Home if crate::favourites::take_home_behind() => load_home(app, w),
        // The page just left has used up what was there of it.
        Route::Home => super::ahead::load(app, w),
        Route::Person { id, name, via } => crate::person::load(app, w, id, name, via),
        Route::Anime { id }
            if crate::lists::anilist_id(&w.global::<AppState>().get_details().id) != Some(id)
                || !crate::lists::anime_kept(id)
                || w.global::<AppState>().get_details_loading() =>
        {
            after_leaving(app, w, move |app, w| crate::lists::start_anime(app, w, id));
        }
        Route::Title { id }
            if w.global::<AppState>().get_details().id != id.as_str()
                || !crate::titles::kept(&id)
                || w.global::<AppState>().get_details_loading() =>
        {
            after_leaving(app, w, move |app, w| crate::titles::start(app, w, &id));
        }
        Route::Calendar => {
            crate::calendar::returned(app, w);
        }
        Route::Lists => crate::lists::returned(app, w),
        Route::Browse { service } => crate::lists::browse_returned(app, w, service),
        Route::Search => crate::lists::shelf_returned(app, w),
        // The grid may have been replaced by a collection opened from here.
        Route::Library { id, name } => {
            let (current, behind) = LIBRARY
                .lock()
                .ok()
                .and_then(|mut l| l.as_mut().map(|l| (l.id.clone(), l.id == id && std::mem::take(&mut l.behind))))
                .unwrap_or_default();
            if current == id && behind {
                refresh_quietly(app, w);
            } else if current == id {
                drop_unfavourited(app, w);
                drop_watched(app, w);
            } else if resume_library(app, w, &id, &name) {
                catch_up(app, w);
            } else {
                reset_library_state(app, w, id, name, None);
                load_library_page(app, w, true);
            }
        }
        _ => {}
    }
}

/// The server has something else now than the pages show, without the user
/// having changed it on one: the page on screen loads again, and Home and the
/// library left open when they show next.
pub fn server_moved(app: &AppRef) {
    let app2 = app.clone();
    app.on_ui(move |w| {
        crate::favourites::mark_home_behind();
        super::ahead::forget();
        DETAILS_BEHIND.store(!matches!(app2.route(), Route::Details { .. } | Route::EpisodePage { .. }), Ordering::SeqCst);
        super::grid::library_moved(&app2, w);
        refresh_current(&app2, w);
    });
}

/// Reloads what the current page shows, e.g. after playback changed resume
/// points.
pub fn refresh_current(app: &AppRef, w: &AppWindow) {
    super::grid::mark_behind(app);
    if app.route() != Route::Calendar {
        crate::calendar::mark_behind();
    }
    match app.route() {
        Route::Home => load_home(app, w),
        Route::Details { id } | Route::EpisodePage { id } => {
            let st = w.global::<AppState>();
            if st.get_details_leaving() {
                // The page before still fades out; this one loads next.
            } else if st.get_details_loading() {
                // Still opening: start over. The selected season is the
                // previous page's.
                let kind = st.get_details().kind.to_string();
                start_details(app, w, id, &kind);
            } else {
                let season = st.get_selected_season();
                load_details(app, w, id, Some(season));
            }
        }
        Route::Person { id, name, via } => crate::person::load(app, w, id, name, via),
        Route::Calendar => crate::calendar::refresh(app),
        // Something was watched or marked on another device while a video played.
        Route::Library { .. } => {
            let behind = LIBRARY.lock().is_ok_and(|mut l| l.as_mut().is_some_and(|l| std::mem::take(&mut l.behind)));
            if behind {
                refresh_library(app, w);
            }
        }
        _ => {}
    }
}

/// F5 on the page of a title, on someone's or in Browse: loads it again under what it shows.
pub(super) fn reload_page(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    // One already on its way will do.
    let loading = match app.route() {
        Route::Person { .. } => st.get_person_loading(),
        Route::Browse { .. } => st.get_browse_loading() || st.get_browse_refreshing(),
        _ => st.get_details_loading(),
    };
    if loading {
        return;
    }
    // Without an answer the page stays as it is, and something says so.
    late::asked(About::Page);
    match app.route() {
        Route::Anime { id } => crate::lists::reload_anime(app, w, id),
        Route::Title { id } => crate::again::quietly(true, || crate::titles::start(app, w, &id)),
        Route::Browse { .. } => crate::lists::browse_reload(app, w),
        _ => refresh_current(app, w),
    }
}

/// When what shows was last asked for because it may be old.
static ASKED_AGAIN: Mutex<Option<Instant>> = Mutex::new(None);
/// The title page that was left may be old.
static DETAILS_BEHIND: AtomicBool = AtomicBool::new(false);
/// How soon coming back to the window asks again.
const FRONT_AGAIN: Duration = Duration::from_secs(60);

/// Something was watched or marked on another device: brings the page that is
/// open up to date, and the others when they are gone back to.
pub(crate) fn changed_elsewhere(app: &AppRef) {
    if let Ok(mut asked) = ASKED_AGAIN.lock() {
        *asked = Some(Instant::now());
    }
    crate::downloads::check_finished_soon();
    server_moved(app);
}

/// The window is in front again. The server says nothing of a video that was
/// only paused on another device, so the page asks.
pub(crate) fn came_to_front(app: &AppRef, w: &AppWindow) {
    let recent = ASKED_AGAIN.lock().is_ok_and(|mut asked| {
        // The first time, the app has only just started.
        asked.get_or_insert_with(Instant::now).elapsed() < FRONT_AGAIN
    });
    if !recent && app.jf().is_some() && !w.global::<AppState>().get_offline() {
        changed_elsewhere(app);
    }
}

pub(crate) fn open_item(app: &AppRef, w: &AppWindow, id: String, kind: String) {
    // Offline, a downloaded movie or episode plays.
    if w.global::<AppState>().get_offline()
        && matches!(kind.as_str(), "movie" | "episode" | "episode-page")
        && crate::downloads::local_playback(app, &id).is_some()
    {
        w.global::<AppState>().invoke_play(id.into(), true);
        return;
    }
    open_page(app, w, id, kind);
}

/// Opens the page of a title, also of a downloaded one offline: what is kept
/// with its download shows then.
pub(crate) fn open_page(app: &AppRef, w: &AppWindow, id: String, kind: String) {
    match kind.as_str() {
        // A show on offline Home or in Downloads: its downloaded episodes.
        "download-show" => {
            w.global::<AppState>().invoke_open_download_show(id.into());
        }
        "collection" | "folder" => {
            let name = find_card_title(w, &id).unwrap_or_default();
            open_library(app, w, id, name, Some(vec![]));
        }
        "episode-page" => {
            app.push(w, Route::EpisodePage { id: id.clone() });
            after_leaving(app, w, move |app, w| {
                start_details(app, w, id, "episode");
                note_opened(w);
            });
        }
        "episode" => open_series_at(app, w, id),
        _ => {
            crate::downloads::start_from_downloads(&id, false);
            open_title(app, w, id, kind);
        }
    }
}

/// Opens the page of a downloaded show, at one of its episodes (its id and the
/// number of its season) if there is one to go on with. What is kept of the show shows at
/// once, and the rest when the server answers.
pub(crate) fn open_downloaded(app: &AppRef, w: &AppWindow, key: String, at: Option<(String, i32)>) {
    let st = w.global::<AppState>();
    // It is open already: only to that episode.
    if matches!(app.route(), Route::Details { id } if id == key) && st.get_details().id == key.as_str() && !st.get_details_loading() {
        let Some((episode, number)) = at else { return };
        let index = season::index_numbered(&st.get_seasons().iter().collect::<Vec<_>>(), number).map(|i| i as i32);
        if let Some(index) = index.filter(|i| *i != st.get_selected_season()) {
            select_season(app, w, index);
        }
        // The filter could hide it.
        season::reset_filter(w);
        st.set_episode_target(episode.into());
        crate::downloads::decorate_details(w);
        return;
    }
    crate::downloads::start_from_downloads(&key, true);
    app.push(w, Route::Details { id: key.clone() });
    after_leaving(app, w, move |app, w| {
        w.global::<AppState>().set_details(Details::default());
        load_details_at(app, w, key, None, at);
        note_opened(w);
    });
}

fn open_title(app: &AppRef, w: &AppWindow, id: String, kind: String) {
    app.push(w, Route::Details { id: id.clone() });
    after_leaving(app, w, move |app, w| {
        forget_target(w);
        if app.jf().is_some() && left_on_another_season(w, &id) {
            start_details(app, w, id, &kind);
        } else {
            load_details(app, w, id.clone(), None);
            keep_loading_kind(w, &id, &kind);
        }
        note_opened(w);
    });
}

/// The episode before or after the one whose page is open takes its place:
/// Back still leads to where the first was opened from.
pub(crate) fn open_neighbour(app: &AppRef, w: &AppWindow, id: String) {
    let Route::EpisodePage { id: from } = app.route() else { return };
    app.settle_episode_page(&from, &id);
    app.swaps_details.store(true, Ordering::SeqCst);
    after_leaving(app, w, move |app, w| {
        start_details(app, w, id, "episode");
        note_opened(w);
    });
}

/// Opens an episode's series, at that episode (load_details finds both).
pub(crate) fn open_series_at(app: &AppRef, w: &AppWindow, episode: String) {
    app.push(w, Route::Details { id: episode.clone() });
    after_leaving(app, w, move |app, w| {
        start_details(app, w, episode, "series");
        note_opened(w);
    });
}

/// How long a page takes to fade out (Theme.fast).
const LEAVE: Duration = Duration::from_millis(110);
/// Counts the pages left this way.
static LEFT: AtomicU64 = AtomicU64::new(0);

/// Runs `open`, which puts another title on the Details screen. When that
/// screen already shows one, its page fades out first, as pages do when the
/// screen changes. Dropped if another page was opened or gone back to
/// meanwhile: that one loads by itself.
pub(crate) fn after_leaving(app: &AppRef, w: &AppWindow, open: impl FnOnce(&AppRef, &AppWindow) + 'static) {
    let st = w.global::<AppState>();
    // Over placeholders there is nothing to fade.
    if !app.swaps_details.swap(false, Ordering::SeqCst) || st.get_details_loading() {
        open(app, w);
        return;
    }
    // What is still loading for the page that goes is dropped.
    let generation = next_gen(&GEN.details);
    let turn = next_gen(&LEFT);
    st.set_details_leaving(true);
    let route = app.route();
    let app = app.clone();
    slint::Timer::single_shot(LEAVE, move || {
        let Some(w) = app.ui.upgrade() else { return };
        // Another one is on its way in: it goes on from here.
        if !is_current(&LEFT, turn) {
            return;
        }
        if app.route() == route && is_current(&GEN.details, generation) {
            open(&app, &w);
        } else if let Route::Details { id } | Route::EpisodePage { id } = &route
            && w.global::<AppState>().get_screen() != crate::Screen::Details
        {
            // Left before it opened. What is held is another page, also when
            // it has the same id (an episode's own page, and its series at
            // that episode): come back to, this one has to load.
            let st = w.global::<AppState>();
            let mut held = st.get_details();
            if held.id == id.as_str() {
                held.id = SharedString::new();
                st.set_details(held);
            }
        }
        // Once the page has started over from the top (it does on the next
        // tick), out of sight.
        let ui = w.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1), move || {
            if let Some(w) = ui.upgrade().filter(|_| is_current(&LEFT, turn)) {
                w.global::<AppState>().set_details_leaving(false);
            }
        });
    });
}

/// A title was opened (not reloaded or gone back to): the page starts from
/// the top and arrives, even when it still holds that title.
pub(crate) fn note_opened(w: &AppWindow) {
    season::reset_filter(w);
    let st = w.global::<AppState>();
    st.set_details_opened(st.get_details_opened().wrapping_add(1));
}

/// Details still holds this series, but not at the season it opens at:
/// arriving with those episodes would only swap them a moment later.
fn left_on_another_season(w: &AppWindow, id: &str) -> bool {
    let st = w.global::<AppState>();
    // Offline the page it holds is all there is.
    !st.get_offline() && st.get_details().id == id && st.get_seasons().row_count() > 0 && st.get_selected_season() != OPENS_AT.get()
}

/// Loads a details page from its placeholders, even over a page with the
/// same id. `kind`: what it will be, "" when not known.
pub(super) fn start_details(app: &AppRef, w: &AppWindow, id: String, kind: &str) {
    if app.jf().is_none() && crate::downloads::show_gone(&id) {
        return;
    }
    w.global::<AppState>().set_details(Details::default());
    load_details(app, w, id.clone(), None);
    keep_loading_kind(w, &id, kind);
}

/// The series page is no longer about the episode it was opened at.
pub(crate) fn forget_target(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_episode_target(SharedString::new());
    st.set_episode_mark(-1);
}

/// Known from the card that opened it: while the page loads, a series gets
/// its season and episode placeholders.
fn keep_loading_kind(w: &AppWindow, id: &str, kind: &str) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if st.get_details_loading() && d.id == id && d.kind.is_empty() && !kind.is_empty() {
        d.kind = kind.into();
        st.set_details(d);
    }
}

pub(super) fn library_name(w: &AppWindow, id: &str) -> String {
    let libs = w.global::<AppState>().get_libraries();
    libs.iter()
        .find(|l| l.id == id)
        .map(|l| l.name.to_string())
        .unwrap_or_default()
}

/// Title of a card with this id anywhere on the current screens.
fn find_card_title(w: &AppWindow, id: &str) -> Option<String> {
    let st = w.global::<AppState>();
    let in_model = |m: ModelRc<Card>| m.iter().find(|c| c.id == id).map(|c| c.title.to_string());
    in_model(st.get_library_items())
        .or_else(|| in_model(st.get_search_library()))
        .or_else(|| st.get_home_rows().iter().find_map(|r| in_model(r.cards)))
}
