//! A library's grid: paging, sorting and filters.

use kuragari_core::again::{Passes, noting, said};
use kuragari_core::away;
use kuragari_core::browse::{self, Picks, Watched, sifts};

use super::posters::Grid;
use super::*;
use crate::again::{self, Part};

const PAGE_SIZE: u32 = 60;
/// The most titles one page brings on the way to a letter.
const JUMP_PAGE: u32 = 500;
const LIBRARY_FILTERS_KEY: &str = "filters.library.";

/// `kinds`: item types to list; `None` derives them from the library type,
/// `Some(vec![])` lists the folder's direct children (collections).
pub(super) fn open_library(app: &AppRef, w: &AppWindow, id: String, name: String, kinds: Option<Vec<ItemKind>>) {
    reset_library_state(app, w, id.clone(), name.clone(), kinds);
    app.push(w, Route::Library { id, name });
    load_library_page(app, w, true);
}

/// A library's grid set aside while another one is open.
struct Left {
    state: LibraryState,
    /// Without their posters, which are loaded again. What is marked
    /// elsewhere is marked here too (`library_models`).
    cards: ModelRc<Card>,
    posters: posters::Sources,
    y: f32,
    has_more: bool,
    count: SharedString,
    end_note: SharedString,
}

thread_local! {
    static LEFT: std::cell::RefCell<std::collections::HashMap<String, Left>> = std::cell::RefCell::default();
}

/// Coming back to a library this soon doesn't ask for it again, unless the
/// server is known to have something else (`behind`).
const FRESH_FOR: Duration = Duration::from_secs(5 * 60);

impl LibraryState {
    /// Ready to be set aside. False when what is on screen isn't what the
    /// menu says, or there is nothing yet: it opens from the start then.
    pub(super) fn put_aside(&mut self) -> bool {
        if self.applied.as_ref().is_none_or(|a| !a.same_picks(&self.menu.save())) {
            return false;
        }
        // What is on its way won't come any more: a reload is still due.
        self.behind |= self.loading && self.next_index == 0;
        if let Some((next, total)) = self.shown_paging.take().filter(|_| self.next_index == 0) {
            (self.next_index, self.total) = (next, total);
        }
        self.attempted = None;
        (self.loading, self.jump, self.refresh_len, self.quiet) = (false, None, None, false);
        true
    }

    pub(super) fn is_fresh(&self) -> bool {
        !self.behind && self.read_at.is_some_and(|at| at.elapsed() < FRESH_FOR)
    }
}

/// Chosen in the rail. One that was open before is where it was left; one
/// that is open goes to its top.
pub(super) fn visit_library(app: &AppRef, w: &AppWindow, id: String, name: String) {
    let st = w.global::<AppState>();
    let again = matches!(app.route(), Route::Library { id: open, .. } if open == id);
    let held = LIBRARY.lock().is_ok_and(|l| l.as_ref().is_some_and(|l| l.id == id && (l.loading || st.get_library_items().row_count() > 0)));
    if held {
        app.push(w, Route::Library { id, name });
        if again {
            jump::cancel(w);
            app.to_top(w);
        }
        catch_up(app, w);
    } else if resume_library(app, w, &id, &name) {
        app.push(w, Route::Library { id, name });
        catch_up(app, w);
    } else {
        open_library(app, w, id, name, None);
    }
}

/// The grid shows again: asks for what is new, unless it was just read.
pub(super) fn catch_up(app: &AppRef, w: &AppWindow) {
    let state = LIBRARY.lock().ok().and_then(|l| l.as_ref().map(|l| (l.loading, l.behind, l.is_fresh())));
    let Some((loading, behind, fresh)) = state else { return };
    // An answer on its way may be from before the change.
    if loading && !behind {
        return;
    }
    if fresh {
        drop_unfavourited(app, w);
        drop_watched(app, w);
    } else {
        refresh_quietly(app, w);
    }
}

/// `refresh_library` without dimming the posters.
pub(super) fn refresh_quietly(app: &AppRef, w: &AppWindow) {
    if let Ok(mut lib) = LIBRARY.lock()
        && let Some(lib) = lib.as_mut()
    {
        (lib.quiet, lib.behind) = (true, false);
    }
    refresh_library(app, w);
}

/// Sets the open library's grid aside, to come back to. Only a library's: any
/// number of collections can be opened.
fn leave_library(w: &AppWindow) {
    let st = w.global::<AppState>();
    let items = st.get_library_items();
    let Some(mut state) = LIBRARY.lock().ok().and_then(|mut l| l.take()) else { return };
    let is_library = st.get_libraries().iter().any(|l| l.id == state.id);
    if !is_library || items.row_count() == 0 || !state.put_aside() {
        return;
    }
    let bare = |c: Card| Card { image: Default::default(), image_blurred: Default::default(), has_image: false, kept: true, ..c };
    let left = Left {
        cards: model(items.iter().map(bare).collect()),
        posters: posters::sources(Grid::Library),
        y: st.get_library_y(),
        has_more: state.next_index < state.total,
        count: st.get_library_count(),
        end_note: st.get_library_end_note(),
        state,
    };
    LEFT.with_borrow_mut(|l| l.insert(left.state.id.clone(), left));
}

/// Puts the grid of `id` back as it was left. False if there is none.
pub(super) fn resume_library(app: &AppRef, w: &AppWindow, id: &str, name: &str) -> bool {
    let Some(left) = LEFT.with_borrow_mut(|l| l.remove(id)) else { return false };
    leave_library(w);
    // What is on its way is for the grid that was open.
    next_gen(&GEN.library);
    let (kinds, folder) = (left.state.kinds.clone(), left.state.shape.folder);
    show_grid(w, left.state, name, left.y);
    let st = w.global::<AppState>();
    st.set_library_loading(false);
    st.set_library_error("".into());
    st.set_library_items(left.cards);
    st.set_library_has_more(left.has_more);
    st.set_library_count(left.count);
    st.set_library_end_note(left.end_note);
    posters::restore(app, w, Grid::Library, left.posters);
    if !folder {
        load_library_choices(app, id.to_owned(), kinds);
    }
    true
}

/// The libraries set aside are asked for again when they show next.
fn left_behind() {
    LEFT.with_borrow_mut(|l| l.values_mut().for_each(|l| l.state.behind = true));
}

/// Something was watched or marked here: a library that isn't on screen is
/// asked for again when it shows next.
pub(super) fn mark_behind(app: &AppRef) {
    left_behind();
    if !matches!(app.route(), Route::Library { .. })
        && let Ok(mut lib) = LIBRARY.lock()
        && let Some(lib) = lib.as_mut()
    {
        lib.behind = true;
    }
}

/// Forgets every grid: the next account may be somebody else's.
pub(super) fn forget_grids(w: &AppWindow) {
    LEFT.with_borrow_mut(|l| l.clear());
    if let Ok(mut lib) = LIBRARY.lock() {
        *lib = None;
    }
    w.global::<AppState>().set_library_items(model(Vec::new()));
}

/// Points the library grid at `id`. `kinds: None` derives the item types
/// from the library type; collections pass `Some(vec![])`.
pub(super) fn reset_library_state(app: &AppRef, w: &AppWindow, id: String, name: String, kinds: Option<Vec<ItemKind>>) {
    leave_library(w);
    // Opened from the start, so what was left of it is of no more use.
    LEFT.with_borrow_mut(|l| l.remove(&id));
    let state = library_state(app, w, &id, kinds);
    let (kinds, shape) = (state.kinds.clone(), state.shape);
    show_grid(w, state, &name, 0.0);
    let st = w.global::<AppState>();
    // A different grid: start from the placeholders, not the old posters.
    st.set_library_items(model(Vec::new()));
    st.set_library_count("".into());
    st.set_library_end_note("".into());
    if !shape.folder {
        load_library_choices(app, id, kinds);
    }
}

/// The screen turns to another grid, `y` down in it. Its cards come next.
fn show_grid(w: &AppWindow, state: LibraryState, name: &str, y: f32) {
    let st = w.global::<AppState>();
    st.set_library_shows_only(state.shape.series_only);
    show_library_menu(w, &state.menu, true, state.last_pick.as_ref());
    if let Ok(mut lib) = LIBRARY.lock() {
        *lib = Some(state);
    }
    jump::cancel(w);
    st.set_library_opens_at(y);
    st.set_library_openings(st.get_library_openings() + 1);
    st.set_library_title(name.into());
    st.set_library_refreshing(false);
    fresh(w);
}

/// The grid of `id` as it opens, with nothing loaded.
fn library_state(app: &AppRef, w: &AppWindow, id: &str, kinds: Option<Vec<ItemKind>>) -> LibraryState {
    let kinds = kinds.unwrap_or_else(|| library_kinds(w, id));
    let shape = LibraryShape {
        series_only: !kinds.is_empty() && kinds.iter().all(|k| matches!(k, ItemKind::Series | ItemKind::BoxSet)),
        folder: kinds.is_empty(),
    };
    let saved = saved_filters(app, &library_filters_key(id));
    // Until the server lists this library's genres and years, offer the
    // saved picks, so a remembered filter applies to the first page.
    let genres: Vec<String> = saved.picked.get("genre").cloned().unwrap_or_default();
    let years: Vec<i32> = saved.picked.get("decade").map(|d| d.iter().filter_map(|k| k.parse().ok()).collect()).unwrap_or_default();
    let mut menu = filters::library_menu(shape, &genres, &years);
    menu.restore(&saved);
    LibraryState { id: id.to_owned(), kinds, menu, shape, ..Default::default() }
}

/// Whether the library `id` opens with titles while the server is away.
pub(super) fn is_known(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    LEFT.with_borrow(|l| l.contains_key(id))
        || shows_library(id) && w.global::<AppState>().get_library_items().row_count() > 0
        || app.jf().zip(PageAsk::first_of(app, w, id)).is_some_and(|(client, ask)| client.remembers_list(&ask.query))
}

/// What a page of a grid is asked for with.
#[derive(Clone, PartialEq)]
pub(super) struct PageAsk {
    query: ItemsQuery,
    /// The whole library's size, for "48 of 312", once per library.
    all: Option<ItemsQuery>,
    sort: String,
}

/// A page of a grid.
pub(super) struct GridPage {
    pub cards: Vec<CardData>,
    scanned: u32,
    total: u32,
    /// The server's total counts every title, not only those that match.
    exact: bool,
    all_total: Option<u32>,
}

impl PageAsk {
    fn new(lib: &LibraryState, first: bool, len: u32) -> Self {
        // Again when coming back, as it may have grown.
        let mut all = (first && lib.menu.active() > 0 && (lib.all_total.is_none() || lib.quiet))
            .then(|| ItemsQuery::new().parent(lib.id.clone()).limit(1));
        if !lib.kinds.is_empty() {
            all = all.map(|a| a.types(lib.kinds.clone()).recursive(true));
        }
        Self { query: library_listing(lib).page(lib.next_index, len), all, sort: lib.menu.one("sort").to_string() }
    }

    /// The first page of the library `id`, as it would open now. `None` for
    /// one that takes reading all of the library.
    pub(super) fn first_of(app: &AppRef, w: &AppWindow, id: &str) -> Option<Self> {
        let ask = Self::new(&library_state(app, w, id, None), true, PAGE_SIZE);
        (!sifts(&ask.query)).then_some(ask)
    }

    /// As long as it is `wanted`.
    pub(super) async fn read(self, client: &Client, wanted: impl Fn() -> bool) -> jellyfin::Result<GridPage> {
        let all_total = match &self.all {
            Some(q) => client.items(q).await.ok().map(|p| p.total_record_count),
            None => None,
        };
        let exact = !sifts(&self.query);
        let found = browse::read(client, self.query, wanted).await?;
        let today = kuragari_core::dates::today();
        let cards = found.items.iter().map(|i| library_card(client, i, &self.sort, today)).collect();
        Ok(GridPage { cards, scanned: found.read, total: found.total, exact, all_total })
    }
}

pub(super) fn library_filters_key(id: &str) -> String {
    format!("{LIBRARY_FILTERS_KEY}{id}")
}

pub(super) fn saved_filters(app: &AppRef, key: &str) -> Saved {
    match app.store.get::<Saved>(key) {
        Ok(saved) => saved.unwrap_or_default(),
        Err(e) => {
            log::warn!("filters {key}: {e}");
            Saved::default()
        }
    }
}

pub(super) fn save_filters(app: &AppRef, key: &str, menu: &Menu) {
    if let Err(e) = app.store.set(key, &menu.save()) {
        log::warn!("saving filters {key}: {e}");
    }
}

/// Saves Search's picks. Without Seerr the menu has no "Show": its pick stays
/// as it was, for when Seerr's results are back.
fn save_search_filters(app: &AppRef, menu: &Menu) {
    let saved = menu.save().or_keep(saved_filters(app, SEARCH_FILTERS_KEY));
    if let Err(e) = app.store.set(SEARCH_FILTERS_KEY, &saved) {
        log::warn!("saving filters {SEARCH_FILTERS_KEY}: {e}");
    }
}

/// Shows the library menu; `fresh` replaces the model (a different
/// library), otherwise an open menu is updated in place.
pub(super) fn show_library_menu(w: &AppWindow, menu: &Menu, fresh: bool, last_pick: Option<&(String, String)>) {
    let st = w.global::<AppState>();
    st.set_library_by_title(menu.sort("sort").0 == "title");
    if fresh {
        st.set_library_filters(menu.to_ui());
    } else if let Some(m) = menu.update_ui(&st.get_library_filters()) {
        st.set_library_filters(m);
    }
    st.set_library_filter_label(menu.sort_label("sort").into());
    st.set_library_filter_active(menu.active() as i32);
    st.set_library_filter_summary(menu.summary().into());
    let tokens = menu.tokens();
    // The button's badge counts picks, one per token in the bar.
    st.set_library_filter_picks(tokens.len() as i32);
    let token = |&(g, c, ref label): &(usize, usize, String)| FilterToken { label: label.as_str().into(), group: g as i32, choice: c as i32 };
    // Only a pick that is its group's only one can be taken back to widen
    // the results: within a group, picks are "any of these".
    let alone: Vec<&(usize, usize, String)> = tokens.iter().filter(|t| tokens.iter().filter(|o| o.0 == t.0).count() == 1).collect();
    // The last pick if it's still on, otherwise the last such filter listed.
    let last = last_pick
        .and_then(|(gk, ck)| alone.iter().copied().find(|t| token_key(menu, t) == (gk.as_str(), ck.as_str())))
        .or(alone.last().copied());
    st.set_library_last_pick(last.map(token).unwrap_or_default());
    if fresh {
        st.set_library_filter_tokens(ModelRc::default());
    }
    if let Some(t) = menu.tokens_ui(&st.get_library_filter_tokens()) {
        st.set_library_filter_tokens(t);
    }
}

/// A token's group and choice keys, which survive the menu being rebuilt.
fn token_key<'a>(menu: &'a Menu, t: &(usize, usize, String)) -> (&'a str, &'a str) {
    let g = &menu.groups[t.0];
    (g.key.as_str(), g.choices[t.1].key.as_str())
}

/// The bar's count ("48 of 312") and the line after the last row
/// ("48 of 312 movies"). `matching` is None while unknown (the HDR filter
/// counts as it reads).
pub(super) fn library_counts(lib: &LibraryState, matching: Option<u32>) -> (String, String) {
    let Some(n) = matching else { return (String::new(), String::new()) };
    let filtered = lib.menu.active() > 0;
    let (one, many) = match lib.kinds.as_slice() {
        [ItemKind::Movie] => ("movie", "movies"),
        [ItemKind::Series] => ("series", "series"),
        [ItemKind::BoxSet] => ("collection", "collections"),
        [] => ("item", "items"),
        _ => ("title", "titles"),
    };
    match lib.all_total.filter(|_| filtered) {
        Some(all) => (
            format!("{} of {}", thousands(n), thousands(all)),
            format!("{} of {} {}", thousands(n), thousands(all), if all == 1 { one } else { many }),
        ),
        None => (thousands(n), format!("{} {}", thousands(n), if n == 1 { one } else { many })),
    }
}

pub(crate) use kuragari_core::lists::about::thousands;

/// Asks the server for the library's genres and years, and rebuilds the
/// menu with them, keeping the picks.
fn load_library_choices(app: &AppRef, id: String, kinds: Vec<ItemKind>) {
    let Some(client) = app.jf() else { return };
    again::begin(app, Part::GridChoices);
    let (id2, kinds2) = (id.clone(), kinds.clone());
    let app2 = app.clone();
    app.spawn(async move { client.query_filters(&id2, &kinds2).await }, move |w, result| {
        if !shows_library(&id) {
            return;
        }
        let (missed, id3) = (result.as_ref().err().and_then(Passes::again), id.clone());
        again::settle(&app2, Part::GridChoices, missed, move |app, _| {
            if shows_library(&id3) {
                load_library_choices(app, id3.clone(), kinds.clone());
            }
        });
        let choices = match result {
            Ok(f) => f,
            Err(e) => {
                // The menu still sorts and filters without them.
                log::warn!("library filters for {id}: {e}");
                return;
            }
        };
        let (menu, dropped) = {
            let Ok(mut guard) = LIBRARY.lock() else { return };
            let Some(lib) = guard.as_mut().filter(|l| l.id == id) else { return };
            let saved = lib.menu.save();
            let mut genres = choices.genres;
            genres.sort_by_key(|g| g.to_lowercase());
            let mut menu = filters::library_menu(lib.shape, &genres, &choices.years);
            menu.restore(&saved);
            // A saved genre the library no longer has was dropped: list again.
            let dropped = picks_dropped(&saved, &menu.save());
            lib.menu = menu.clone();
            (menu, dropped)
        };
        let last = LIBRARY.lock().ok().and_then(|l| l.as_ref().and_then(|l| l.last_pick.clone()));
        show_library_menu(w, &menu, false, last.as_ref());
        if dropped {
            reload_library(&app2, w);
        }
    });
}

/// Whether the grid is of this library.
fn shows_library(id: &str) -> bool {
    LIBRARY.lock().is_ok_and(|l| l.as_ref().is_some_and(|l| l.id == id))
}

/// Whether restoring `before` into a rebuilt menu lost any pick. Groups
/// that are new, or had nothing picked, don't count.
pub(super) fn picks_dropped(before: &Saved, after: &Saved) -> bool {
    before.picked.iter().any(|(k, v)| !v.is_empty() && after.picked.get(k) != Some(v))
}

/// A menu changed: apply it to its screen and remember it.
pub(super) fn filter_changed(app: &AppRef, w: &AppWindow, screen: &str, change: impl FnOnce(&mut Menu) -> bool) {
    match screen {
        "library" => {
            let (id, menu, last) = {
                let Ok(mut guard) = LIBRARY.lock() else { return };
                let Some(lib) = guard.as_mut() else { return };
                let keys = |m: &Menu| -> Vec<(String, String)> {
                    m.tokens().iter().map(|t| token_key(m, t)).map(|(g, c)| (g.to_string(), c.to_string())).collect()
                };
                let before = keys(&lib.menu);
                let before_saved = lib.menu.save();
                if !change(&mut lib.menu) {
                    return;
                }
                lib.attempted = None;
                // Several filters came off at once: offer them back.
                if before.len() > 1 && lib.menu.tokens().is_empty() {
                    let id = lib.id.clone();
                    app.toast_with_action("Filters cleared", crate::app::ToastKind::Info, "Undo", move |app, w| {
                        let menu = {
                            let Ok(mut guard) = LIBRARY.lock() else { return };
                            let Some(lib) = guard.as_mut().filter(|l| l.id == id) else { return };
                            lib.menu.restore(&before_saved);
                            lib.attempted = None;
                            (lib.menu.clone(), lib.last_pick.clone())
                        };
                        show_library_menu(w, &menu.0, false, menu.1.as_ref());
                        save_filters(app, &library_filters_key(&id), &menu.0);
                        reload_library(app, w);
                    });
                }
                // A filter that just came on is the one to offer back.
                if let Some(new) = keys(&lib.menu).into_iter().rfind(|k| !before.contains(k)) {
                    lib.last_pick = Some(new);
                }
                (lib.id.clone(), lib.menu.clone(), lib.last_pick.clone())
            };
            show_library_menu(w, &menu, false, last.as_ref());
            save_filters(app, &library_filters_key(&id), &menu);
            reload_library(app, w);
        }
        "search" => {
            let (mut menu, rebuilt) = search_menu_checked(app, w);
            // Seerr came or went since the menu was shown: the click's
            // group index belongs to the old menu, which is now replaced.
            if rebuilt || !change(&mut menu) {
                return;
            }
            if let Ok(mut guard) = SEARCH.lock() {
                *guard = Some(menu.clone());
            }
            save_search_filters(app, &menu);
            show_search_menu(w, &menu, false);
            search(app, w, w.global::<AppState>().get_search_text().to_string());
        }
        "downloads" => crate::downloads::filter_changed(app, w, change),
        "episodes" => season::filter_changed(w, change),
        "calendar" => crate::calendar::filter_changed(app, w, change),
        "lists" => crate::lists::filter_changed(app, w, change),
        "browse" => crate::lists::browse_filter_changed(app, w, change),
        _ => log::warn!("filter menu for unknown screen {screen}"),
    }
}

/// Item types listed in a library grid, from the library's type.
fn library_kinds(w: &AppWindow, id: &str) -> Vec<ItemKind> {
    let libs = w.global::<AppState>().get_libraries();
    // A collection opened from a grid isn't a library: list its children.
    let Some(lib) = libs.iter().find(|l| l.id == id) else {
        return Vec::new();
    };
    browse::kinds_of(lib.kind.as_str())
}

/// Sort and server-side filters from the library menu.
fn library_query(menu: &Menu, kinds: &[ItemKind]) -> ItemsQuery {
    let (sort, descending) = menu.sort("sort");
    let picks = Picks {
        sort,
        descending,
        watched: match menu.one("watched") {
            "unwatched" => Watched::Unwatched,
            "watched" => Watched::Watched,
            "progress" => Watched::InProgress,
            _ => Watched::Any,
        },
        favourites: menu.one("show") == "favourites",
        genres: menu.picked("genre"),
        decades: menu.picked("decade").into_iter().filter_map(|d| d.parse().ok()).collect(),
        rating: menu.one("rating").parse().ok(),
        uhd: menu.has("quality", "4k"),
        hdr: menu.has("quality", "hdr"),
    };
    picks.query(kinds)
}

/// Everything `lib` lists, in its order and with its filters on.
pub(super) fn library_listing(lib: &LibraryState) -> ItemsQuery {
    let q = library_query(&lib.menu, &lib.kinds).parent(lib.id.clone());
    if lib.kinds.is_empty() { q } else { q.types(lib.kinds.clone()).recursive(true) }
}

/// Loads the grid again: with the picks it shows, as many titles as it has,
/// so the place in it is kept; with changed ones, from the start.
pub(super) fn refresh_library(app: &AppRef, w: &AppWindow) {
    if let Ok(mut lib) = LIBRARY.lock()
        && let Some(lib) = lib.as_mut()
    {
        lib.refresh_len = lib.shown_len();
    }
    reload_library(app, w);
}

pub(super) fn reload_library(app: &AppRef, w: &AppWindow) {
    jump::cancel(w);
    if let Ok(mut lib) = LIBRARY.lock()
        && let Some(lib) = lib.as_mut()
    {
        // Only the first reload's: a retry of a failed one keeps it.
        if lib.next_index > 0 {
            lib.shown_paging = Some((lib.next_index, lib.total));
        }
        lib.next_index = 0;
        lib.loading = false;
    }
    load_library_page(app, w, true);
}

/// What the server has changed: loads the grid again, now if it's on screen,
/// else when it's gone back to.
pub(super) fn library_moved(app: &AppRef, w: &AppWindow) {
    left_behind();
    let here = matches!(app.route(), Route::Library { .. });
    if let Ok(mut lib) = LIBRARY.lock()
        && let Some(lib) = lib.as_mut()
    {
        lib.behind = !here;
    }
    if here {
        refresh_quietly(app, w);
    }
}

/// `id` was added to the favourites or taken out: brings a grid that shows
/// only favourites up to date, now if it's on screen, else when it's gone
/// back to.
pub(crate) fn favourites_changed(app: &AppRef, w: &AppWindow, id: &str, on: bool) {
    let here = matches!(app.route(), Route::Library { .. });
    if on {
        left_behind();
        let listed = w.global::<AppState>().get_library_items().iter().any(|c| c.id == id);
        {
            let Ok(mut guard) = LIBRARY.lock() else { return };
            let Some(lib) = guard.as_mut().filter(|l| l.menu.one("show") == "favourites") else { return };
            // An answer on its way may have been read before it was added.
            if listed && !lib.loading {
                return;
            }
            lib.behind = !here;
        }
        // Where it belongs only the server knows.
        if here {
            refresh_library(app, w);
        }
    } else if here {
        drop_unfavourited(app, w);
    }
}

/// Takes the titles that are no longer favourites out of a grid of
/// favourites, in place: the pages loaded and the scroll position stay.
pub(super) fn drop_unfavourited(app: &AppRef, w: &AppWindow) {
    drop_from_grid(app, w, "show", |pick, c| pick == "favourites" && !c.favourite);
}

/// Takes the titles watched since (or no longer) out of a grid of unwatched
/// (or watched, or started) ones, in place.
pub(super) fn drop_watched(app: &AppRef, w: &AppWindow) {
    drop_from_grid(app, w, "watched", watched_apart);
}

/// A watched mark was taken back. A grid with a Watched filter may have let
/// the title go: only the server knows where it belongs in it.
pub(crate) fn watched_mark_undone(app: &AppRef, w: &AppWindow) {
    left_behind();
    let here = matches!(app.route(), Route::Library { .. });
    {
        let Ok(mut guard) = LIBRARY.lock() else { return };
        let Some(lib) = guard.as_mut().filter(|l| matches!(l.menu.one("watched"), "unwatched" | "progress" | "watched")) else { return };
        lib.behind = !here;
    }
    if here {
        refresh_library(app, w);
    }
}

/// Whether a card has no place under this pick of the Watched filter.
fn watched_apart(pick: &str, c: &Card) -> bool {
    match pick {
        "unwatched" | "progress" => c.played,
        "watched" => !c.played,
        _ => false,
    }
}

/// Whether fewer than half of the first posters stay where they are.
fn mostly_new<'a>(shown: impl Iterator<Item = SharedString>, new: impl Iterator<Item = &'a str>) -> bool {
    const FIRST: usize = 12;
    let new: Vec<&str> = new.take(FIRST).collect();
    let stay = shown.zip(&new).filter(|(a, b)| a.as_str() == **b).count();
    new.is_empty() || stay * 2 < new.len()
}

fn drop_from_grid(app: &AppRef, w: &AppWindow, group: &str, apart: impl Fn(&str, &Card) -> bool) {
    let st = w.global::<AppState>();
    let items = st.get_library_items();
    let pick = LIBRARY.lock().ok().and_then(|l| l.as_ref().map(|l| l.menu.one(group).to_string())).unwrap_or_default();
    let gone: Vec<usize> = (0..items.row_count()).filter(|i| items.row_data(*i).is_some_and(|c| apart(&pick, &c))).collect();
    if gone.is_empty() {
        return;
    }
    let mut more = false;
    {
        let Ok(mut guard) = LIBRARY.lock() else { return };
        let Some(lib) = guard.as_mut().filter(|l| l.menu.one(group) == pick) else { return };
        // A page on its way was counted from the old list, and an emptied
        // grid needs the next page or its empty state: load again.
        if let Some(vec) = items.as_any().downcast_ref::<VecModel<Card>>()
            && !lib.loading
            && gone.len() < items.row_count()
        {
            for i in gone.iter().rev() {
                vec.remove(*i);
            }
            let n = gone.len() as u32;
            lib.next_index = lib.next_index.saturating_sub(n);
            lib.total = lib.total.saturating_sub(n);
            let exact = !sifts(&library_query(&lib.menu, &lib.kinds));
            let has_more = lib.next_index < lib.total;
            let matching = if exact { Some(lib.total) } else { (!has_more).then_some(vec.row_count() as u32) };
            let (count, end) = library_counts(lib, matching);
            st.set_library_count(count.into());
            st.set_library_end_note(end.into());
            if !has_more || vec.row_count() as u32 >= PAGE_SIZE / 2 {
                return;
            }
            more = true;
        }
    }
    if more {
        // Too few left to scroll, which is what loads the next page.
        load_library_page(app, w, false);
    } else {
        refresh_library(app, w);
    }
}

/// The cards of the open library, then of those set aside.
pub(crate) fn library_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    let left = LEFT.with_borrow(|l| l.values().map(|l| l.cards.clone()).collect::<Vec<_>>());
    std::iter::once(w.global::<AppState>().get_library_items()).chain(left).collect()
}

/// The grid shows what was asked for.
fn fresh(w: &AppWindow) {
    let st = w.global::<AppState>();
    late::answered(About::Grid);
    st.set_library_stale(false);
    st.set_library_stale_said(false);
    st.set_library_rest("".into());
}

/// What a load of the grid missed, now that it may be there.
fn load_missing(app: &AppRef, w: &AppWindow, generation: u64) {
    if !is_current(&GEN.library, generation) {
        return;
    }
    let st = w.global::<AppState>();
    if st.get_offline() {
        // What is remembered shows already.
        crate::downloads::look_again();
        again::begin(app, Part::Grid);
        again::settle(app, Part::Grid, jellyfin::Error::NotRemembered.again(), move |app, w| load_missing(app, w, generation));
    } else if LIBRARY.lock().is_ok_and(|l| l.as_ref().is_some_and(|l| l.behind)) {
        // What shows may be old too, not only what is missing.
        refresh_quietly(app, w);
    } else {
        st.invoke_library_retry();
    }
}

pub(super) fn load_library_page(app: &AppRef, w: &AppWindow, first: bool) {
    let Some(client) = app.jf() else { return };
    let st = w.global::<AppState>();
    let (ask, id, quiet) = {
        let Ok(mut guard) = LIBRARY.lock() else { return };
        let Some(lib) = guard.as_mut() else { return };
        if lib.loading || (!first && lib.next_index >= lib.total) {
            return;
        }
        lib.loading = true;
        let refreshed = lib.refresh_len.take().filter(|_| first).unwrap_or(0);
        // Up to where it is on its way to, and a page more.
        let to_there = lib.jump.as_ref().map_or(0, |j| (j.before + PAGE_SIZE).saturating_sub(lib.next_index).min(JUMP_PAGE));
        let len = refreshed.max(to_there).max(PAGE_SIZE);
        let ask = PageAsk::new(lib, first, len);
        (ask, lib.id.clone(), first && std::mem::take(&mut lib.quiet))
    };
    // More of the earlier results under a change that failed: its banner
    // (and Try again) stays until a first page loads, and so does what
    // waits to try the change again.
    let stale = !first && st.get_library_stale();
    let by_itself = !stale && again::begin(app, Part::Grid);
    let generation = if first {
        next_gen(&GEN.library)
    } else {
        GEN.library.load(Ordering::SeqCst)
    };
    // A new order or filter on a grid already showing: keep the posters
    // (dimmed) until the new ones arrive, rather than dropping to
    // placeholders.
    let refresh = first && st.get_library_items().row_count() > 0;
    st.set_library_refreshing(refresh && !by_itself && !quiet);
    // Offline it would pass for the server's answer: it is remembered anyway.
    let ahead = if first && !refresh && !st.get_offline() { super::ahead::take_grid(&client, &id, &ask) } else { None };
    // One that runs by itself leaves what the page says until it knows more.
    if !by_itself {
        if !stale {
            st.set_library_error("".into());
        }
        // One that is there needs no placeholders on its way to the page, and
        // a quiet one doesn't say "Loading more" under the last row.
        st.set_library_loading(ahead.is_none() && !(quiet && refresh));
    }
    let away = st.get_offline();
    if away {
        // It may be back by now.
        crate::downloads::look_again();
    }
    app.spawn(
        noting(async move {
            // A newer load replaces this one.
            let read = |client: Client| {
                let ask = ask.clone();
                async move { ask.read(&client, || is_current(&GEN.library, generation)).await }
            };
            match ahead {
                Some(page) => (Ok(page), false),
                // More of the list says that it waits, rather than waiting itself.
                None if away && !first => (read(client.remembered()).await, true),
                None => away::or_remembered(&client, away, read).await,
            }
        }),
        {
            let app = app.clone();
            move |w, ((result, remembered), missed)| {
                if !is_current(&GEN.library, generation) {
                    return;
                }
                let missed = if remembered { missed.or(jellyfin::Error::NotRemembered.again()) } else { missed };
                // As its Try again would, which knows what to load.
                if !stale {
                    again::settle(&app, Part::Grid, missed, move |app, w| load_missing(app, w, generation));
                }
                let apply = move |w: &AppWindow, result: jellyfin::Result<GridPage>| {
                    let st = w.global::<AppState>();
                    st.set_library_loading(false);
                    st.set_library_refreshing(false);
                    let mut guard = LIBRARY.lock().ok();
                    let lib = guard.as_mut().and_then(|g| g.as_mut());
                    match result {
                        Ok(GridPage { cards, scanned, total, exact, all_total }) => {
                            if !stale {
                                fresh(w);
                                st.set_library_error("".into());
                            }
                            let items = st.get_library_items();
                            // One deleted since moves the others up: some may show already.
                            let cards: Vec<CardData> = if first {
                                cards
                            } else {
                                let there: std::collections::HashSet<SharedString> = items.iter().map(|c| c.id).collect();
                                cards.into_iter().filter(|c| !there.contains(c.id.as_str())).collect()
                            };
                            if first {
                                // Swap in the new page whole, so it arrives as
                                // one wave. Posters already shown keep their
                                // artwork instead of blinking to placeholders.
                                let old: std::collections::HashMap<SharedString, Option<(slint::Image, slint::Image)>> = items
                                    .iter()
                                    .map(|c| (c.id.clone(), c.has_image.then(|| (c.image.clone(), c.image_blurred.clone()))))
                                    .collect();
                                let mut fresh = Vec::with_capacity(cards.len());
                                for (i, c) in cards.iter().enumerate() {
                                    let mut card = c.to_card();
                                    let shown = old.get(c.id.as_str());
                                    // Already on screen in this place: it
                                    // stays, rather than fading in again with
                                    // the new ones.
                                    card.kept = refresh && (quiet && shown.is_some() || items.row_data(i).is_some_and(|o| o.id == card.id));
                                    if let Some(Some((img, blurred))) = shown {
                                        card.image = img.clone();
                                        card.image_blurred = blurred.clone();
                                        card.has_image = true;
                                    }
                                    fresh.push(card);
                                }
                                st.set_library_items(model(fresh));
                                posters::start(&app, w, Grid::Library, &cards);
                            } else {
                                if let Some(vec) = items.as_any().downcast_ref::<VecModel<Card>>() {
                                    // On the way to a letter they come with
                                    // the landing's own fade, not in a wave.
                                    let kept = lib.as_ref().is_some_and(|l| l.jump.is_some());
                                    vec.extend(cards.iter().map(|c| Card { kept, ..c.to_card() }));
                                }
                                posters::add(&app, w, Grid::Library, &cards);
                            }
                            if let Some(lib) = lib {
                                lib.loading = false;
                                if first {
                                    lib.applied = Some(lib.menu.save());
                                    lib.attempted = None;
                                    lib.shown_paging = None;
                                    lib.read_at = Some(Instant::now());
                                    lib.behind |= remembered;
                                }
                                lib.next_index += scanned;
                                lib.total = total;
                                if let Some(a) = all_total {
                                    lib.all_total = Some(a);
                                }
                                if lib.menu.active() == 0 && exact {
                                    lib.all_total = Some(total);
                                }
                                let has_more = lib.next_index < total && scanned > 0;
                                st.set_library_has_more(has_more);
                                // HDR is counted as it's read: known once it's all read.
                                let shown = st.get_library_items().row_count() as u32;
                                let matching = if exact { Some(total) } else { (!has_more).then_some(shown) };
                                let (count, end) = library_counts(lib, matching);
                                st.set_library_count(count.into());
                                st.set_library_end_note(end.into());
                            }
                            drop(guard);
                            if remembered {
                                go_offline(w);
                            } else {
                                leave_offline(&app, w);
                            }
                            jump::go_on(&app, w, scanned > 0);
                        }
                        Err(e) => {
                            // A change that couldn't load: the bar goes back to
                            // the picks the grid still shows, and Try again
                            // applies the change again.
                            let mut reverted = None;
                            // The earlier results stay: so does their paging.
                            let mut has_more = false;
                            let mut jump = None;
                            let mut changed = false;
                            if let Some(lib) = lib {
                                lib.loading = false;
                                lib.behind |= first;
                                jump = lib.jump.take();
                                changed = lib.applied.as_ref() != Some(&lib.menu.save());
                                st.set_library_stale_title(if changed { "Couldn't apply that change" } else { "Couldn't refresh this library" }.into());
                                if refresh && let Some(applied) = lib.applied.clone() {
                                    lib.attempted = Some(lib.menu.save());
                                    lib.menu.restore(&applied);
                                    reverted = Some((lib.id.clone(), lib.menu.clone(), lib.last_pick.clone()));
                                }
                                if first && refresh && let Some((next, total)) = lib.shown_paging {
                                    lib.next_index = next;
                                    lib.total = total;
                                    has_more = next < total;
                                }
                            }
                            drop(guard);
                            if let Some((id, menu, last)) = reverted {
                                show_library_menu(w, &menu, false, last.as_ref());
                                save_filters(&app, &library_filters_key(&id), &menu);
                            }
                            if matches!(e, jellyfin::Error::Unauthorized) {
                                return report(&app, w, "Couldn't load the library", &e);
                            }
                            if let Some(jump) = jump {
                                jump::failed(&app, w, &jump, &e);
                            } else if first {
                                // One still being looked up was for the change
                                // that was taken back.
                                jump::cancel(w);
                            }
                            // The titles that are there stay, and the rest waits.
                            if e.is_away() && !e.is_certificate() && !stale && !changed && st.get_library_items().row_count() > 0 {
                                go_offline(w);
                                if let Some(lib) = LIBRARY.lock().ok().as_mut().and_then(|l| l.as_mut()) {
                                    lib.behind = true;
                                }
                                if first {
                                    st.set_library_has_more(has_more);
                                } else {
                                    st.set_library_has_more(false);
                                    st.set_library_rest(away::MORE.into());
                                }
                                return;
                            }
                            went_offline(w, &e);
                            // A first page that failed shows the error in place
                            // of the grid; a later page keeps what's shown and
                            // offers to try again under it. A new order or filter
                            // that failed keeps the earlier results, marked stale.
                            if stale {
                                // A later page of the earlier results failed
                                // under the change's banner: the banner (and
                                // its Try again, which applies the change
                                // from the start) stays as it is; paging
                                // stops there.
                                st.set_library_has_more(false);
                            } else {
                                st.set_library_stale(refresh);
                                if refresh {
                                    if changed {
                                        late::asked(About::Grid);
                                    }
                                    late::fails(w, About::Grid, |w| w.global::<AppState>().set_library_stale_said(true));
                                }
                                let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                                // It isn't away any more, or nothing is there to say it under.
                                st.set_library_rest("".into());
                                st.set_library_error(said(&message, missed).into());
                                st.set_library_has_more(has_more);
                            }
                        }
                    }
                };
                // A change that leaves nothing, or other posters: the dimmed
                // ones fade out first (loading off while still refreshing,
                // see the grid's handoff in library.slint).
                let shown = w.global::<AppState>().get_library_items();
                let stays = quiet && matches!(&result, Ok(GridPage { cards, .. }) if !cards.is_empty());
                if refresh
                    && !stays
                    && matches!(&result, Ok(GridPage { cards, .. }) if mostly_new(shown.iter().map(|c| c.id), cards.iter().map(|c| c.id.as_str())))
                {
                    w.global::<AppState>().set_library_refreshing(true);
                    w.global::<AppState>().set_library_loading(false);
                    let weak = w.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(140), move || {
                        if let Some(w) = weak.upgrade()
                            && is_current(&GEN.library, generation)
                        {
                            apply(&w, result);
                        }
                    });
                } else {
                    apply(w, result);
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_with_mostly_other_posters() {
        let new = |a: &[&str], b: &[&str]| mostly_new(a.iter().map(|s| SharedString::from(*s)), b.iter().copied());
        assert!(!new(&["a", "b", "c"], &["a", "b", "c"]));
        assert!(!new(&["a", "b", "c"], &["a", "b"]));
        assert!(new(&["a", "b", "c"], &["c", "b", "a", "d"]));
        assert!(new(&["a"], &[]));
    }

    #[test]
    fn watched_titles_leave_an_unwatched_grid() {
        let seen = Card { played: true, ..Default::default() };
        assert!(watched_apart("unwatched", &seen) && watched_apart("progress", &seen));
        assert!(!watched_apart("watched", &seen) && !watched_apart("all", &seen) && !watched_apart("", &seen));
        assert!(watched_apart("watched", &Card::default()));
    }
}
