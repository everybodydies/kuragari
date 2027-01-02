//! "Fix match" on the details page (ui/match-sheet.slint): shows what a
//! movie or series goes by on Simkl or AniList, and lets the user search for
//! the right title, go back to the automatic match, or not track it.
//! The rules are [`kuragari_core::matches`]'s, which both apps share.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use jellyfin::{Item, ItemKind};
use slint::{ComponentHandle, Model, SharedString};

use kuragari_core::matches::{Applied, Match, Sheet, service_name};
use kuragari_core::messages::MessageGroup;

use crate::app::{AppRef, model};
use crate::tracking::{self, TrackerTitle};
use crate::{AppState, AppWindow, MatchTitle};

/// The title on the details page.
#[derive(Clone)]
struct Page {
    item: Item,
    next_up: Option<Item>,
    season_id: Option<String>,
}

static PAGE: Mutex<Option<Page>> = Mutex::new(None);
/// The open sheet, and what the page showed when it opened.
static SHEET: Mutex<Option<(Page, Sheet)>> = Mutex::new(None);
/// Bumped when the sheet opens, closes or changes service.
static SHEET_GEN: AtomicU64 = AtomicU64::new(0);
static SEARCH_GEN: AtomicU64 = AtomicU64::new(0);

fn with_sheet<R>(f: impl FnOnce(&mut Sheet) -> R) -> Option<R> {
    SHEET.lock().ok()?.as_mut().map(|(_, s)| f(s))
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    /// Calls `f` with the app and window.
    fn hook(app: &AppRef, f: impl Fn(&AppRef, &AppWindow) + 'static) -> impl Fn() + 'static {
        let app = app.clone();
        move || {
            if let Some(w) = app.ui.upgrade() {
                f(&app, &w);
            }
        }
    }
    st.on_match_open(hook(app, open));
    st.on_match_close(hook(app, |_, w| close(w)));
    st.on_match_retry(hook(app, |app, w| {
        if let Some(anilist) = with_sheet(|s| s.anilist) {
            show_service(app, w, anilist);
        }
    }));
    st.on_match_save(hook(app, save));
    st.on_match_skip(hook(app, |app, w| apply(app, w, |s| s.skip(app).map(Some))));
    st.on_match_reset(hook(app, |app, w| apply(app, w, |s| s.reset(app).map(Some))));
    {
        let app = app.clone();
        st.on_match_set_service(move |i| {
            let Some(w) = app.ui.upgrade() else { return };
            let st = w.global::<AppState>();
            if i != st.get_match_service()
                && let Some(name) = st.get_match_services().row_data(i.max(0) as usize)
            {
                st.set_match_service(i);
                show_service(&app, &w, name != service_name(false));
            }
        });
    }
    {
        let app = app.clone();
        st.on_match_search(move |text| {
            if let Some(w) = app.ui.upgrade() {
                search(&app, &w, text.trim().to_owned());
            }
        });
    }
    {
        let app = app.clone();
        st.on_match_pick(move |i| {
            if let Some(w) = app.ui.upgrade() {
                pick(&w, i);
            }
        });
    }
}

/// Another title is opening.
pub fn clear(w: &AppWindow) {
    if let Ok(mut p) = PAGE.lock() {
        *p = None;
    }
    w.global::<AppState>().set_match_available(false);
    close(w);
}

/// `item` is on the page: `next_up` is the episode Play starts and
/// `season_id` the picked season of a series.
pub fn load(w: &AppWindow, item: &Item, next_up: Option<Item>, season_id: Option<String>) {
    let fits = match item.kind {
        ItemKind::Movie => true,
        ItemKind::Series => season_id.is_some(),
        _ => false,
    };
    w.global::<AppState>().set_match_available(fits && tracking::connected_services().any());
    if let Ok(mut p) = PAGE.lock() {
        *p = fits.then(|| Page { item: item.clone(), next_up, season_id });
    }
}

/// Whether the page's match is the one of this season.
pub fn is_about(season_id: &str) -> bool {
    PAGE.lock().is_ok_and(|p| p.as_ref().is_some_and(|p| p.season_id.as_deref() == Some(season_id)))
}

pub fn season_changed(season_id: &str) {
    if let Ok(mut p) = PAGE.lock()
        && let Some(p) = p.as_mut()
    {
        p.season_id = Some(season_id.to_owned());
    }
}

fn open(app: &AppRef, w: &AppWindow) {
    let Some(page) = PAGE.lock().ok().and_then(|p| p.clone()) else { return };
    let on = tracking::connected_services();
    let simkl = on.simkl;
    // AniList and MyAnimeList go by the same match.
    let services: Vec<SharedString> =
        [(simkl, false), (on.anilist || on.mal, true)].into_iter().filter(|(on, _)| *on).map(|(_, anilist)| service_name(anilist).into()).collect();
    if services.is_empty() {
        return;
    }
    let st = w.global::<AppState>();
    st.set_match_sheet_title(page.item.name.as_str().into());
    st.set_match_services(model(services));
    st.set_match_service(0);
    st.set_match_query(page.item.name.as_str().into());
    if let Ok(mut s) = SHEET.lock() {
        let sheet = Sheet::new(page.item.clone(), !simkl);
        *s = Some((page, sheet));
    }
    show_service(app, w, !simkl);
    st.set_match_sheet_open(true);
}

fn close(w: &AppWindow) {
    SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    SEARCH_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut s) = SHEET.lock() {
        *s = None;
    }
    w.global::<AppState>().set_match_sheet_open(false);
}

/// The sheet's part for one service: what it goes by now, and a search.
fn show_service(app: &AppRef, w: &AppWindow, anilist: bool) {
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let Some((page, known)) = SHEET.lock().ok().and_then(|mut s| {
        let (page, sheet) = s.as_mut()?;
        sheet.switch(anilist);
        Some((page.clone(), sheet.season.is_some()))
    }) else {
        return;
    };
    let st = w.global::<AppState>();
    st.set_match_state("loading".into());
    st.set_match_current(SharedString::new());
    st.set_match_current_note(SharedString::new());
    st.set_match_scope(SharedString::new());
    st.set_match_error(SharedString::new());
    search(app, w, st.get_match_query().trim().to_owned());

    let app2 = app.clone();
    app.spawn(
        async move {
            let Some(id) = page.season_id.filter(|_| !known) else { return Ok(None) };
            let jf = app2.jf().ok_or("You're signed out of Jellyfin.")?;
            let eps = jf.episodes(&page.item.id, None).await.map_err(|e| format!("Couldn't load the season from Jellyfin ({e})."))?;
            Ok::<_, String>(Some((eps, id)))
        },
        {
            let app = app.clone();
            move |w, season| {
                if SHEET_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                let read = season.and_then(|season| match season {
                    Some((eps, id)) => with_sheet(|s| s.set_season(eps, &id)).unwrap_or(Ok(())).map_err(str::to_owned),
                    None => Ok(()),
                });
                match read {
                    Ok(()) => {
                        show_current(&app, w, generation);
                        // A title picked before the season was in.
                        pick(w, w.global::<AppState>().get_match_picked());
                    }
                    Err(e) => {
                        let st = w.global::<AppState>();
                        st.set_match_state("error".into());
                        st.set_match_current(e.into());
                    }
                }
            }
        },
    );
}

fn show_current(app: &AppRef, w: &AppWindow, generation: u64) {
    let Some(sheet) = with_sheet(|s| s.clone()) else { return };
    let st = w.global::<AppState>();
    st.set_match_scope(sheet.scope().into());
    st.set_match_skip_tip(sheet.skip_tip().into());
    if let Some(chosen) = sheet.chosen() {
        show_match(w, chosen);
        return;
    }
    let app2 = app.clone();
    app.spawn(
        async move { sheet.automatic(&app2).await },
        move |w, found| {
            if SHEET_GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            match found {
                Ok(found) => {
                    if let Some(m) = with_sheet(|s| s.found_automatic(found)) {
                        show_match(w, m);
                    }
                }
                Err(e) => {
                    let st = w.global::<AppState>();
                    st.set_match_state("error".into());
                    st.set_match_current(e.into());
                }
            }
        },
    );
}

fn show_match(w: &AppWindow, m: Match) {
    let (state, title, note) = match m {
        Match::Fixed { title, note } => ("fixed", title, note),
        Match::Automatic { title, note } => ("auto", title, note),
        Match::Skipped => ("skip", String::new(), String::new()),
        Match::Unknown => ("none", String::new(), String::new()),
    };
    let st = w.global::<AppState>();
    st.set_match_state(state.into());
    st.set_match_current(title.into());
    st.set_match_current_note(note.into());
}

fn search(app: &AppRef, w: &AppWindow, text: String) {
    let generation = SEARCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let Some((anilist, movie)) = with_sheet(|s| {
        s.results.clear();
        (s.anilist, s.movie())
    }) else {
        return;
    };
    let st = w.global::<AppState>();
    pick(w, -1);
    st.set_match_results(model(Vec::new()));
    st.set_match_failed(false);
    st.set_match_searching(!text.is_empty());
    st.set_match_message(if text.is_empty() { "Type a title to search for.".into() } else { SharedString::new() });
    if text.is_empty() {
        return;
    }
    let query = text.clone();
    let app2 = app.clone();
    app.spawn(
        async move { tracking::search_titles(anilist, movie, &query).await },
        move |w, found| {
            if SEARCH_GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            let st = w.global::<AppState>();
            st.set_match_searching(false);
            match found {
                Ok(found) if found.is_empty() => {
                    st.set_match_message(with_sheet(|s| s.nothing_found(&text)).unwrap_or_default().into());
                }
                Ok(found) => show_results(&app2, w, found, generation),
                Err(e) => {
                    st.set_match_failed(true);
                    st.set_match_message(e.into());
                }
            }
        },
    );
}

fn show_results(app: &AppRef, w: &AppWindow, found: Vec<TrackerTitle>, generation: u64) {
    let rows = found
        .iter()
        .map(|t| MatchTitle { title: t.title.as_str().into(), note: t.note.as_str().into(), ..Default::default() })
        .collect();
    w.global::<AppState>().set_match_results(model(rows));
    for (i, url) in found.iter().enumerate().filter_map(|(i, t)| Some((i, t.poster.clone()?))) {
        let ui = app.ui.clone();
        app.images.load(url, move |img| {
            let Some(w) = ui.upgrade() else { return };
            let rows = w.global::<AppState>().get_match_results();
            if SEARCH_GEN.load(Ordering::SeqCst) == generation
                && let Some(mut r) = rows.row_data(i)
            {
                r.image = img;
                r.has_image = true;
                rows.set_row_data(i, r);
            }
        });
    }
    with_sheet(|s| s.results = found);
}

/// Picks result `i` (-1 for none) and asks where the season starts in it.
fn pick(w: &AppWindow, i: i32) {
    let st = w.global::<AppState>();
    st.set_match_picked(i);
    st.set_match_error(SharedString::new());
    let start = usize::try_from(i).ok().and_then(|i| with_sheet(|s| s.start_in(i))).flatten();
    let (first, start, short) = start.map(|s| (s.first, s.episode.to_string(), s.short)).unwrap_or_default();
    st.set_match_short(short.into());
    st.set_match_first(first.into());
    st.set_match_start(start.into());
}

fn save(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Ok(picked) = usize::try_from(st.get_match_picked()) else { return };
    let start = st.get_match_start().trim().parse().ok();
    apply(app, w, |s| s.use_result(app, picked, start));
}

/// Saves a choice and refreshes the page.
fn apply(app: &AppRef, w: &AppWindow, choose: impl FnOnce(&Sheet) -> Result<Option<Applied>, String>) {
    let Some((page, sheet)) = SHEET.lock().ok().and_then(|s| s.clone()) else { return };
    let applied = match choose(&sheet) {
        Ok(Some(applied)) => applied,
        Ok(None) => return,
        Err(e) => {
            w.global::<AppState>().set_match_error(e.into());
            return;
        }
    };
    crate::calendar::changed();
    crate::lists::match_changed();
    if applied.automatic_unknown {
        note_automatic(app, &page, sheet);
    }
    close(w);
    app.toast_about(MessageGroup::Lists, applied.message);
    crate::extras::reload_trackers(app, w, &page.item, page.next_up.clone());
    crate::airing::match_changed(app, w, &page.item, page.next_up);
    crate::library::filler_match_changed(app, &page.item.id);
    // Never offer the old entry while the new one is looked up.
    crate::ratings::match_changed(w, &page.item.id);
    crate::ratings::load(app, w, crate::ratings::Page::Details, &page.item, page.season_id, None);
}

/// Saved before the automatic match was looked up: remembers it once it is,
/// so its AniList entry isn't taken for this title.
fn note_automatic(app: &AppRef, page: &Page, sheet: Sheet) {
    let (app2, app3) = (app.clone(), app.clone());
    let Page { item, next_up, .. } = page.clone();
    app.spawn(
        async move { sheet.note_automatic(&app2).await },
        move |w, known| {
            if !known {
                return;
            }
            // What loaded meanwhile may have taken that entry for this title.
            crate::calendar::changed();
            crate::lists::match_changed();
            if w.global::<AppState>().get_details().id == item.id.as_str() {
                crate::airing::match_changed(&app3, w, &item, next_up);
            }
        },
    );
}
