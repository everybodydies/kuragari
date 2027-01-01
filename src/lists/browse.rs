//! Browse: AniList's or Simkl's whole catalogue on a screen of its own,
//! reached from the lists' Search button, Discover's links and "See all",
//! and from a genre on a title's page. A search by title, a row of chips and
//! a Filter & sort menu for the rest; the grid reads on as it is scrolled.
//!
//! On AniList the chips are the seasons, with a year (stepped with ‹ and ›).
//! A search starts over all of AniList: it leaves the season it was typed in
//! (one picked after that narrows it) and orders by best match. Clearing it
//! goes back to that season and order. The other filters stay on.
//! The year lives in the menu (it is a filter like the others) and the
//! season beside it, so the two always agree: a season has a year, and
//! clearing the year clears the season.
//!
//! On Simkl the chips are its three catalogs, one of them always picked, and
//! each has its own genres. A search looks in the picked one, by text alone.
//!
//! With both services in use those chips come first on AniList too: anime is
//! AniList's, movies and shows are Simkl's, and what is searched for goes
//! along ([`pick_kind`]).
//!
//! Each service's Browse is kept, so Back returns to either as it was.

use std::collections::HashSet;

use slint::ModelRc;
use kuragari_core::lists::catalogue::{self, KINDS, Picked, Query, SEASONS, years};
use kuragari_core::lists::discover::this_season;
use trackers::anilist::Season;

use super::picks::{Matcher, Pick, cards};
use super::service::Service;
use super::*;
use crate::Card;
use crate::filters::Saved;

/// How long a change rests before the service is asked.
const SETTLE: Duration = Duration::from_millis(250);
/// The same while typing: AniList allows as few as 30 requests a minute.
const TYPING: Duration = Duration::from_millis(500);

/// Bumped by every load, so only the latest answer is shown.
static GEN: AtomicU64 = AtomicU64::new(0);
/// A match was corrected since the titles were read.
static STALE: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
static BROWSE: Mutex<[Option<Browsing>; 2]> = Mutex::new([None, None]);
/// The service the screen shows, an index into [`Service::ALL`].
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// The kind picked last, for My list's Search button.
static LAST_KIND: AtomicUsize = AtomicUsize::new(0);

/// Anime in [`KINDS`].
const ANIME: usize = 2;

struct Browsing {
    service: Service,
    /// On Simkl, an index into [`KINDS`].
    kind: usize,
    /// What is searched for, trimmed; empty when nothing is.
    text: String,
    season: Option<Season>,
    menu: Menu,
    /// The season and the menu's picks from before the search.
    before: Option<(Option<Season>, Saved)>,
    /// What `picks` answer; `None` while there is no answer to show.
    shown: Option<Query>,
    picks: Vec<Pick>,
    /// Pages read so far.
    page: u32,
    has_more: bool,
}

fn simkl_menu(kind: usize, searching: bool) -> Menu {
    filters::simkl_browse_menu(kind, years(Service::Simkl.tracked()), searching)
}

fn menu(searching: bool) -> Menu {
    filters::browse_menu(years(Service::AniList.tracked()), searching)
}

impl Browsing {
    /// What a link opens: see [`Picked::of`].
    fn of(service: Service, key: &str, last: usize) -> Browsing {
        let p = Picked::of(service.tracked(), key, last);
        let mut menu = if service == Service::Simkl { simkl_menu(p.kind, false) } else { menu(false) };
        menu.pick("sort", &p.sort);
        if let Some(year) = p.year {
            menu.pick("year", &year.to_string());
        }
        p.genres.iter().for_each(|g| _ = menu.pick("genre", g));
        p.formats.iter().for_each(|f| _ = menu.pick("format", f));
        Browsing { service, kind: p.kind, text: String::new(), season: p.season, menu, before: None, shown: None, picks: Vec::new(), page: 0, has_more: false }
    }

    /// Another of Simkl's catalogs.
    fn pick_catalog(&mut self, kind: usize) {
        self.kind = kind;
        // A genre the other kinds don't have goes.
        let picks = self.menu.save();
        self.menu = simkl_menu(kind, !self.text.is_empty());
        self.menu.restore(&picks);
    }

    /// Simkl searches by text alone: its other filters come back after.
    fn search_simkl(&mut self, now: bool) {
        let show = self.menu.one("show").to_owned();
        let before = self.menu.save();
        self.menu = simkl_menu(self.kind, now);
        if now {
            self.before = Some((None, before));
        } else if let Some((_, before)) = self.before.take() {
            self.menu.restore(&before);
        }
        self.menu.pick("show", &show);
    }

    /// Searches for `text`; an empty one ends the search.
    fn search(&mut self, text: &str) {
        let text = text.trim();
        let (was, now) = (!self.text.is_empty(), !text.is_empty());
        self.text = text.to_owned();
        if was == now {
            return;
        }
        if self.service == Service::Simkl {
            return self.search_simkl(now);
        }
        let undated = self.year().is_none();
        let mut picks = self.menu.save();
        self.menu = menu(now);
        if now {
            self.menu.restore(&picks);
            self.before = Some((self.season, picks));
            self.menu.pick("sort", "match");
            self.set_year(None);
            return;
        }
        let Some((season, before)) = self.before.take() else { return self.menu.restore(&picks) };
        let by_match = picks.picked.get("sort").is_some_and(|s| s.iter().any(|k| k == "match"));
        let Saved { picked, descending } = before;
        // An order or a year picked during the search stays.
        if by_match {
            picks.picked.extend(picked.get("sort").map(|s| ("sort".to_owned(), s.clone())));
            picks.descending.extend(descending);
        }
        if undated {
            picks.picked.extend(picked.get("year").map(|y| ("year".to_owned(), y.clone())));
            self.season = season;
        }
        self.menu.restore(&picks);
    }

    fn year(&self) -> Option<i32> {
        self.menu.one("year").parse().ok()
    }

    fn set_year(&mut self, year: Option<i32>) {
        let key = year.map_or_else(|| "any".to_owned(), |y| y.to_string());
        self.menu.pick("year", &key);
        if year.is_none() {
            self.season = None;
        }
    }

    /// A season chip: 0 is any season, then Winter to Fall.
    fn pick_season(&mut self, i: i32) {
        self.season = usize::try_from(i - 1).ok().and_then(|i| SEASONS.get(i).copied());
        if self.season.is_some() && self.year().is_none() {
            self.set_year(Some(this_season().1));
        }
    }

    /// ‹ and ›.
    fn step(&mut self, by: i32) {
        if let Some((season, year)) = self.picked().stepped(by) {
            self.season = season;
            self.set_year(Some(year));
        }
    }

    /// From the whole catalogue the bar has nowhere to step from.
    fn can_step(&self, by: i32) -> bool {
        self.year().is_some() && self.picked().stepped(by).is_some()
    }

    /// The menu without the year, which the title already says on AniList.
    fn narrowed(&self) -> Menu {
        let mut m = self.menu.clone();
        if self.service == Service::AniList {
            m.pick("year", "any");
        }
        m
    }

    /// What the bar and the menu say together.
    fn picked(&self) -> Picked {
        let owned = |key: &str| self.menu.picked(key).into_iter().filter(|k| *k != "any").map(str::to_owned).collect();
        let (sort, descending) = self.menu.sort("sort");
        Picked {
            service: self.service.tracked(),
            kind: self.kind,
            search: self.text.clone(),
            season: self.season,
            year: self.year(),
            sort: sort.to_owned(),
            descending,
            genres: owned("genre"),
            formats: owned("format"),
            unlisted: self.menu.has("show", "unlisted"),
        }
    }

    fn title(&self) -> String {
        self.picked().title()
    }

    fn query(&self) -> Query {
        self.picked().query()
    }
}

/// The open service's.
fn with<T>(f: impl FnOnce(&mut Browsing) -> T) -> Option<T> {
    BROWSE.lock().ok()?.get_mut(OPEN.load(Ordering::SeqCst))?.as_mut().map(f)
}

pub(super) fn each(f: &mut dyn FnMut(&mut Pick)) {
    if let Ok(mut all) = BROWSE.lock() {
        all.iter_mut().flatten().flat_map(|b| &mut b.picks).for_each(f);
    }
}

pub(super) fn models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    vec![w.global::<AppState>().get_browse_items()]
}

/// The bar: title, season, stepper and menu.
fn show_bar(w: &AppWindow, fresh: bool) {
    let st = w.global::<AppState>();
    with(|b| {
        let ui = if fresh { Some(b.menu.to_ui()) } else { b.menu.update_ui(&st.get_browse_filters()) };
        if let Some(ui) = ui {
            st.set_browse_filters(ui);
        }
        let narrowed = b.narrowed();
        let title = b.title();
        st.set_browse_title_names_service(title.ends_with(b.service.name()));
        st.set_browse_title(title.into());
        st.set_browse_summary(narrowed.summary().into());
        // The direction is only said when it isn't the usual one: the seasons
        // need the room.
        let usual = b.service == Service::Simkl || b.menu.sort("sort").1 != matches!(b.menu.one("sort"), "title" | "match");
        st.set_browse_filter_label(if usual { b.menu.label("sort") } else { b.menu.sort_label("sort") }.into());
        st.set_browse_filter_active(i32::try_from(narrowed.active()).unwrap_or(0));
        if let Some(t) = narrowed.tokens_ui(&st.get_browse_filter_tokens()) {
            st.set_browse_filter_tokens(t);
        }
        st.set_browse_service(b.service.name().into());
        st.set_browse_season(b.season.map_or(0, |s| s as i32 + 1));
        st.set_browse_kind(match b.service {
            Service::AniList => ANIME as i32,
            Service::Simkl => b.kind as i32,
        });
        st.set_browse_query(b.text.as_str().into());
        st.set_browse_dated(b.service == Service::AniList && b.year().is_some());
        st.set_browse_can_earlier(b.can_step(-1));
        st.set_browse_can_later(b.can_step(1));
        let (season, year) = this_season();
        st.set_browse_now(b.season == Some(season) && b.year() == Some(year));
    });
}

pub(super) fn invalidate() {
    STALE.iter().for_each(|s| s.store(true, Ordering::SeqCst));
}

/// Puts a service's Browse on the screen, as it was left.
fn switch(app: &AppRef, w: &AppWindow, service: Service) {
    if OPEN.swap(service as usize, Ordering::SeqCst) == service as usize {
        return;
    }
    // The other one's next page isn't for this grid.
    GEN.fetch_add(1, Ordering::SeqCst);
    let st = w.global::<AppState>();
    show_bar(w, true);
    st.set_browse_loading(false);
    st.set_browse_refreshing(false);
    st.set_browse_error(SharedString::new());
    let seerr = st.get_seerr_enabled();
    let (datas, answered) = with(|b| {
        st.set_browse_text(b.text.as_str().into());
        st.set_browse_has_more(b.has_more);
        let (items, datas) = cards(&b.picks, seerr);
        st.set_browse_items(model(items));
        (datas, b.shown.as_ref() == Some(&b.query()))
    })
    .unwrap_or_default();
    st.set_browse_opened(st.get_browse_opened().wrapping_add(1));
    load_card_images(app, &datas, models);
    // It was left while it loaded.
    if !answered {
        load(app, w, false, Duration::ZERO);
    }
}

/// Back on the screen. After a correction, the titles read so far are
/// matched to the library again where they are.
pub fn returned(app: &AppRef, w: &AppWindow, service: Service) {
    switch(app, w, service);
    // What couldn't be read or matched when they were loaded.
    with(|b| picks::want_pages(app, &b.picks));
    let stale = &STALE[service as usize];
    if !stale.swap(false, Ordering::SeqCst) {
        return;
    }
    match_again(app, service);
}

/// Matches the titles read so far to the library again where they are.
fn match_again(app: &AppRef, service: Service) {
    again::begin(app, Part::BrowseMatch);
    let mut view = picks::lists_view(service);
    let unlisted = service == Service::Simkl && !service.lists().loaded();
    let (app2, app3) = (app.clone(), app.clone());
    let matcher = async move {
        // They couldn't be read with the titles, or changed since.
        if unlisted && let Ok(listed) = simkl::listed(&app2).await.inspect_err(note) {
            (view.0, view.2) = listed;
        }
        picks::matcher(&app2, view).await
    };
    app.spawn(noting(matcher), move |w, (matcher, missed)| {
        if OPEN.load(Ordering::SeqCst) != service as usize {
            // The other one's titles show: these are matched when they do.
            STALE[service as usize].store(true, Ordering::SeqCst);
            return;
        }
        again::settle(&app3, Part::BrowseMatch, missed, move |app, _| match_again(app, service));
        // Until it is done, also when the page is left and come back to.
        STALE[service as usize].store(missed.is_some(), Ordering::SeqCst);
        match matcher {
            Ok(m) => rematch(&app3, w, service, &m),
            Err(e) => {
                log::warn!("couldn't match Browse to the library again: {e}");
                STALE[service as usize].store(true, Ordering::SeqCst);
            }
        }
    });
}

fn rematch(app: &AppRef, w: &AppWindow, service: Service, matcher: &Matcher) {
    let st = w.global::<AppState>();
    let (items, seerr) = (st.get_browse_items(), st.get_seerr_enabled());
    let mut changed = Vec::new();
    with(|b| {
        for (i, p) in b.picks.iter_mut().enumerate() {
            let listed = service == Service::Simkl && matcher.relist(p);
            if matcher.rematch(p) || listed {
                let (card, data) = cards(std::slice::from_ref(p), seerr);
                card.into_iter().for_each(|c| items.set_row_data(i, c));
                changed.extend(data);
            }
        }
    });
    load_card_images(app, &changed, models);
}

/// F5: the first page again, under what shows.
pub fn reload(app: &AppRef, w: &AppWindow) {
    load(app, w, false, Duration::ZERO);
}

/// Reads the first page again (another season, filter or order), or the
/// next one. While a change loads, the titles before it stay, dimmed.
///
/// It is asked for after `wait`, unless something else was picked by then:
/// stepping through the seasons asks once, where it stops.
fn load(app: &AppRef, w: &AppWindow, next: bool, wait: Duration) {
    let st = w.global::<AppState>();
    if next && (st.get_browse_loading() || st.get_browse_refreshing() || with(|b| !b.has_more).unwrap_or(true)) {
        return;
    }
    let Some((service, query, page)) = with(|b| (b.service, b.query(), if next { b.page + 1 } else { 1 })) else { return };
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let by_itself = again::begin(app, Part::Browse);
    if !by_itself {
        st.set_browse_loading(true);
        st.set_browse_refreshing(!next && st.get_browse_items().row_count() > 0);
        st.set_browse_error(SharedString::new());
    }
    // Titles from before that weren't matched still wait for that.
    let matching = !(next && again::waits(Part::BrowseMatch));
    if matching {
        again::begin(app, Part::BrowseMatch);
    }
    let asked = query.clone();
    let view = picks::lists_view(service);
    let loaded = service.lists().state.lock().is_ok_and(|s| s.is_some());
    let app2 = app.clone();
    let app3 = app.clone();
    app.spawn(
        noting(async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
                if GEN.load(Ordering::SeqCst) != generation {
                    return Err(String::new()); // dropped below
                }
            }
            let mut view = view;
            if service == Service::Simkl && !loaded {
                (view.0, view.2) = match simkl::listed(&app2).await {
                    Ok(listed) => listed,
                    // They'd show as not on any list.
                    Err(e) if matches!(query, Query::Simkl { unlisted: true, .. }) => return Err(tracker_error(Service::Simkl, &e)),
                    Err(e) => {
                        log::warn!("couldn't read the Simkl lists for Browse: {e}");
                        note(&e);
                        Default::default()
                    }
                };
            }
            let read = catalogue::read(&query, page, &view.0, THIS_DEVICE);
            let (matcher, found) = tokio::join!(picks::matcher(&app2, view.clone()), read);
            let (matcher, (found, page, has_more)) = (matcher?, found?);
            let picks = found.picks(&app2.store, &matcher);
            Ok::<_, String>((picks, page, has_more))
        }),
        move |w, (result, missed)| {
            if GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            let result = result.map_err(|e| said(&e, missed));
            // The titles are there: what was missed is how they were matched.
            let (unread, unmatched) = if result.is_ok() { (None, missed) } else { (missed, None) };
            again::settle(&app3, Part::Browse, unread, move |app, w| {
                if GEN.load(Ordering::SeqCst) == generation {
                    load(app, w, next, Duration::ZERO);
                }
            });
            if matching {
                STALE[service as usize].store(unmatched.is_some(), Ordering::SeqCst);
                again::settle(&app3, Part::BrowseMatch, unmatched, move |app, _| match_again(app, service));
            }
            let st = w.global::<AppState>();
            st.set_browse_loading(false);
            // None of the titles stays in its place: they fade out before
            // the others arrive (browse.slint).
            let stays = result.as_ref().is_ok_and(|(picks, ..)| {
                with(|b| b.picks.iter().zip(picks).any(|(old, new)| old.entry == new.entry)).unwrap_or(false)
            });
            if st.get_browse_refreshing() && !stays {
                let ui = app3.ui.clone();
                slint::Timer::single_shot(LEAVE, move || {
                    let Some(w) = ui.upgrade() else { return };
                    if GEN.load(Ordering::SeqCst) == generation {
                        show_answer(&app3, &w, asked, result, next, by_itself);
                    }
                });
            } else {
                show_answer(&app3, w, asked, result, next, by_itself);
            }
        },
    );
}

/// How long the titles before a change take to fade out (Theme.leave).
const LEAVE: Duration = Duration::from_millis(140);

fn show_answer(app: &AppRef, w: &AppWindow, asked: Query, result: Result<(Vec<Pick>, u32, bool), String>, next: bool, by_itself: bool) {
    let st = w.global::<AppState>();
    st.set_browse_refreshing(false);
    match result {
        Ok((picks, page, has_more)) => {
            st.set_browse_error(SharedString::new());
            if !next {
                with(|b| b.shown = Some(asked));
            }
            show_page(app, w, picks, next, page, has_more);
        }
        // F5 failed: what shows is still the answer to the same question.
        Err(e) if !next && with(|b| b.shown.as_ref() == Some(&asked)).unwrap_or(false) => {
            if !by_itself {
                crate::late::answer(app, w, &format!("Couldn't refresh this page. {e}"));
            }
        }
        Err(e) => {
            // A change that failed: what was there isn't its answer.
            if !next {
                with(|b| {
                    b.picks.clear();
                    b.shown = None;
                });
                st.set_browse_items(model(Vec::new()));
            }
            st.set_browse_error(e.into());
        }
    }
}

fn show_page(app: &AppRef, w: &AppWindow, mut picks: Vec<Pick>, next: bool, page: u32, has_more: bool) {
    // Requests and saves made while it loaded.
    picks::carry_over(&mut picks);
    let st = w.global::<AppState>();
    let seerr = st.get_seerr_enabled();
    let datas = with(|b| {
        b.page = page;
        b.has_more = has_more;
        // The order can move between two pages: a title shows once.
        let seen: HashSet<EntryId> = if next { b.picks.iter().map(|p| p.entry).collect() } else { HashSet::new() };
        picks.retain(|p| !seen.contains(&p.entry));
        let (new, datas) = cards(&picks, seerr);
        if next {
            b.picks.extend(picks);
            let items = st.get_browse_items();
            match items.as_any().downcast_ref::<slint::VecModel<Card>>() {
                Some(items) => items.extend(new),
                None => st.set_browse_items(model(items.iter().chain(new).collect())),
            }
        } else {
            b.picks = picks;
            // Already there in this place: it stays, the others arrive.
            let old = st.get_browse_items();
            let new = new.into_iter().enumerate().map(|(i, c)| {
                let kept = old.row_data(i).is_some_and(|o| o.id == c.id);
                Card { kept, ..c }
            });
            st.set_browse_items(model(new.collect()));
        }
        datas
    });
    st.set_browse_has_more(has_more);
    load_card_images(app, &datas.unwrap_or_default(), models);
    with(|b| picks::want_pages(app, &b.picks));
}

/// Changes what is browsed and reads it, if that changed anything, once it
/// has rested for `wait`.
fn change(app: &AppRef, w: &AppWindow, wait: Duration, f: impl FnOnce(&mut Browsing)) {
    let (changed, on_screen) = with(|b| {
        let before = b.query();
        f(b);
        let now = b.query();
        (now != before, b.shown.as_ref() == Some(&now))
    })
    .unwrap_or_default();
    show_bar(w, false);
    if changed && on_screen {
        // Back to what is still there (a letter typed and taken back).
        GEN.fetch_add(1, Ordering::SeqCst);
        let st = w.global::<AppState>();
        st.set_browse_loading(false);
        st.set_browse_refreshing(false);
    } else if changed {
        load(app, w, false, wait);
    }
}

/// A pick in the Filter & sort menu (screen "browse").
pub fn filter_changed(app: &AppRef, w: &AppWindow, pick: impl FnOnce(&mut Menu) -> bool) {
    change(app, w, SETTLE, |b| menu_change(b, pick));
}

fn menu_change(b: &mut Browsing, pick: impl FnOnce(&mut Menu) -> bool) {
    let (year, narrowed) = (b.year(), b.narrowed());
    pick(&mut b.menu);
    // On Simkl the year is a filter like the others.
    if b.service == Service::AniList && b.year().is_none() && year.is_some() {
        // "Clear filters" clears every group: the season stays, since it is
        // where you are, not a filter. Only "Any year" leaves it.
        let cleared_all = b.narrowed() != narrowed;
        b.set_year(year.filter(|_| cleared_all));
    }
}

fn open(app: &AppRef, w: &AppWindow, service: Service, key: &str) {
    let new = Browsing::of(service, key, LAST_KIND.load(Ordering::SeqCst));
    OPEN.store(service as usize, Ordering::SeqCst);
    if let Ok(mut all) = BROWSE.lock() {
        all[service as usize] = Some(new);
    }
    let st = w.global::<AppState>();
    st.set_browse_items(model(Vec::new()));
    st.set_browse_has_more(false);
    st.set_browse_text(SharedString::new());
    st.set_browse_opened(st.get_browse_opened().wrapping_add(1));
    show_bar(w, true);
    load(app, w, false, Duration::ZERO);
    app.push(w, Route::Browse { service });
    // What the other one was left with is another visit's, unless Back
    // leads there: a kind picked now starts without its filters.
    let other = service.other();
    if !app.is_behind(&Route::Browse { service: other })
        && let Ok(mut all) = BROWSE.lock()
    {
        all[other as usize] = None;
    }
}

/// Whose catalogue has a kind, of the services in use: anime is AniList's
/// where it can be. `or`: when none of them has it.
fn service_of(kind: usize, services: &[Service], or: Service) -> Service {
    let has = |service| services.contains(&service);
    match kind {
        ANIME if has(Service::AniList) => Service::AniList,
        _ if has(Service::Simkl) => Service::Simkl,
        _ => or,
    }
}

/// Movies, shows or anime. When the other service has them, its Browse takes
/// this one's place, as it was left but searching for the same.
fn pick_kind(app: &AppRef, w: &AppWindow, kind: usize) {
    LAST_KIND.store(kind, Ordering::SeqCst);
    let Some((from, text)) = with(|b| (b.service, b.text.clone())) else { return };
    let to = service_of(kind, &services(), from);
    if from == to {
        if to == Service::Simkl {
            change(app, w, SETTLE, |b| b.pick_catalog(kind));
        }
        return;
    }
    if let Ok(mut all) = BROWSE.lock() {
        let b = all[to as usize].get_or_insert_with(|| Browsing::of(to, "all", kind));
        if to == Service::Simkl {
            b.pick_catalog(kind);
        }
        b.search(&text);
    }
    app.replace(w, &Route::Browse { service: from }, Route::Browse { service: to });
    returned(app, w, to);
}

pub(super) fn clear(w: &AppWindow, service: Service) {
    // What is browsed stays, for Try again once signed in.
    if let Ok(mut all) = BROWSE.lock()
        && let Some(b) = &mut all[service as usize]
    {
        b.picks.clear();
        b.shown = None;
    }
    if OPEN.load(Ordering::SeqCst) != service as usize {
        return;
    }
    GEN.fetch_add(1, Ordering::SeqCst);
    [Part::Browse, Part::BrowseMatch].into_iter().for_each(again::done);
    let st = w.global::<AppState>();
    st.set_browse_items(model(Vec::new()));
    st.set_browse_has_more(false);
    st.set_browse_loading(false);
    st.set_browse_refreshing(false);
    st.set_browse_error(service.not_connected().into());
}

pub(super) fn init(app: &AppRef, w: &AppWindow) {
    macro_rules! on {
        ($cb:ident, |$app:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let $app = app.clone();
            w.global::<AppState>().$cb(move |$($arg),*| {
                if let Some($w) = $app.ui.upgrade() {
                    let ($app, $w) = (&$app, &$w);
                    $body
                }
            });
        }};
    }
    on!(on_open_browse, |app, w, service, key| {
        let last = || service_of(LAST_KIND.load(Ordering::SeqCst), &services(), Service::AniList);
        open(app, w, Service::named(&service).unwrap_or_else(last), &key);
    });
    on!(on_browse_pick_season, |app, w, i| change(app, w, SETTLE, |b| b.pick_season(i)));
    on!(on_browse_pick_kind, |app, w, i| {
        if let Some(kind) = usize::try_from(i).ok().filter(|k| *k < KINDS.len()) {
            pick_kind(app, w, kind);
        }
    });
    on!(on_browse_step, |app, w, by| change(app, w, SETTLE, |b| b.step(by)));
    on!(on_browse_this_season, |app, w| change(app, w, SETTLE, |b| {
        let (season, year) = this_season();
        b.set_year(Some(year));
        b.season = Some(season);
    }));
    on!(on_browse_all_years, |app, w| change(app, w, Duration::ZERO, |b| b.set_year(None)));
    // Emptying the field asks at once: there is nothing more to type.
    on!(on_browse_search, |app, w, text| {
        let wait = if text.trim().is_empty() { Duration::ZERO } else { TYPING };
        change(app, w, wait, |b| b.search(&text))
    });
    on!(on_browse_load_more, |app, w| load(app, w, true, Duration::ZERO));
    on!(on_browse_retry, |app, w| {
        // Nothing shown: the first page failed, otherwise the next one.
        let more = w.global::<AppState>().get_browse_items().row_count() > 0;
        load(app, w, more, Duration::ZERO);
    });
}

#[cfg(test)]
mod tests {
    use trackers::anilist::{Browse, BrowseSort};
    use trackers::simkl as simkl_api;

    use super::*;

    fn on_anilist(key: &str) -> Browsing {
        Browsing::of(Service::AniList, key, 0)
    }

    fn on_simkl(key: &str, last: usize) -> Browsing {
        Browsing::of(Service::Simkl, key, last)
    }

    impl Browsing {
        fn anilist_query(&self) -> Browse {
            let Query::AniList(q) = self.query() else { panic!("it is on Simkl") };
            q
        }

        fn simkl_query(&self) -> simkl_api::Browse {
            let Query::Simkl { browse, .. } = self.query() else { panic!("it is on AniList") };
            browse
        }
    }

    #[test]
    fn simkl_links_open_what_they_say() {
        let open = |key: &str| {
            let b = on_simkl(key, 1);
            (b.title(), b.simkl_query())
        };
        let (title, q) = open("movies:top");
        assert_eq!((title.as_str(), q.catalog, q.order), ("Top rated movies", Catalog::Movie, simkl_api::Order::Score));
        assert_eq!(open("anime:trending").0, "Trending anime on Simkl");
        let (title, q) = open("anime:genre:isekai");
        assert_eq!((title.as_str(), q.genre.as_deref()), ("Popular anime", Some("isekai")));
        // The Search button: the kind picked last.
        assert_eq!((open("all").0.as_str(), open("all").1.genre), ("Trending series on Simkl", None));
    }

    #[test]
    fn another_kind_keeps_what_it_has_too() {
        let mut b = on_simkl("anime:popular", 0);
        b.menu.pick("genre", "isekai");
        b.menu.pick("year", "2020");
        b.pick_catalog(0);
        let q = b.simkl_query();
        assert_eq!((q.catalog, q.genre, q.year, q.order), (Catalog::Movie, None, Some(2020), simkl_api::Order::Popular));
        assert_eq!((b.narrowed().active(), b.narrowed().summary().as_str()), (1, "2020"));
    }

    #[test]
    fn anime_is_anilists_where_it_can_be() {
        use Service::{AniList, Simkl};
        let of = |services: &[Service]| [0, 1, ANIME].map(|kind| service_of(kind, services, AniList));
        assert_eq!(of(&[AniList, Simkl]), [Simkl, Simkl, AniList]);
        assert_eq!(of(&[Simkl]), [Simkl; 3], "also when Settings has anime on Simkl only");
        assert_eq!(of(&[AniList]), [AniList; 3], "it has nothing else");
        // Simkl's Browse is still open after signing out of it.
        assert_eq!([0, ANIME].map(|kind| service_of(kind, &[AniList], Simkl)), [Simkl, AniList]);
        assert_eq!(service_of(ANIME, &[], Simkl), Simkl);
    }

    #[test]
    fn a_year_on_simkl_comes_off_again() {
        let mut b = on_simkl("movies:popular", 0);
        b.menu.pick("year", "1930");
        menu_change(&mut b, |m| m.pick("year", "any"));
        assert_eq!(b.simkl_query().year, None, "Any year");
        b.menu.pick("year", "1930");
        b.menu.pick("genre", "drama");
        menu_change(&mut b, |m| {
            m.reset();
            true
        });
        assert_eq!((b.simkl_query().year, b.simkl_query().genre), (None, None), "Clear filters");
    }

    #[test]
    fn a_simkl_search_goes_by_text_and_comes_back() {
        let mut b = on_simkl("shows:top", 0);
        b.menu.pick("genre", "drama");
        b.search("harbour");
        let q = b.simkl_query();
        assert_eq!((q.search.as_str(), q.genre, b.title().as_str()), ("harbour", None, "Series"));
        b.pick_catalog(0);
        b.menu.pick("show", "unlisted");
        b.search("");
        assert_eq!(b.title(), "Top rated movies");
        assert_eq!(b.simkl_query().genre.as_deref(), Some("drama"));
        assert_eq!(b.query(), Query::Simkl { browse: b.simkl_query(), unlisted: true });
    }

    #[test]
    fn links_open_what_they_say() {
        let b = on_anilist("season:FALL:2024");
        assert_eq!((b.season, b.year(), b.title().as_str()), (Some(Season::Fall), Some(2024), "Fall 2024"));
        assert_eq!(b.narrowed().active(), 0, "the year isn't counted as a filter");
        let b = on_anilist("top");
        assert_eq!((b.anilist_query().sort, b.anilist_query().descending, b.title().as_str()), (BrowseSort::Score, true, "Top rated"));
        assert_eq!(on_anilist("trending").title(), "Trending");
        let b = on_anilist("genre:Slice of Life");
        assert_eq!((b.anilist_query().genres, b.title().as_str()), (vec!["Slice of Life".to_string()], "All anime"));
        assert_eq!(on_anilist("movies").anilist_query().formats, ["MOVIE"]);
        assert_eq!(on_anilist("season:FALL:1200").season, None);
        assert_eq!(on_anilist("all").anilist_query(), Browse { descending: true, ..Browse::default() });
    }

    #[test]
    fn stepping_by_season_and_by_year() {
        let mut b = on_anilist("season:FALL:2024");
        b.step(1);
        assert_eq!(b.title(), "Winter 2025");
        b.step(-2);
        assert_eq!(b.title(), "Summer 2024");
        b.pick_season(0);
        b.step(-1);
        assert_eq!(b.title(), "2023");
        b.set_year(Some(1960));
        assert!(!b.can_step(-1) && b.can_step(1));
        b.step(-1);
        assert_eq!(b.year(), Some(1960));
        // The whole catalogue starts at this season.
        let mut b = on_anilist("all");
        b.step(1);
        assert_eq!((b.season, b.year()), (Some(this_season().0), Some(this_season().1)));
    }

    #[test]
    fn a_menu_pick_keeps_the_season() {
        let mut b = on_anilist("season:FALL:2024");
        b.menu.pick("genre", "Drama");
        let cleared = |b: &mut Browsing| menu_change(b, |m| m.reset());
        cleared(&mut b);
        assert_eq!((b.title().as_str(), b.narrowed().active()), ("Fall 2024", 0));
        // "Any year" on its own does leave it.
        menu_change(&mut b, |m| m.pick("year", "any"));
        assert_eq!((b.season, b.year()), (None, None));
    }

    #[test]
    fn a_search_covers_everything_and_goes_back() {
        let mut b = on_anilist("season:FALL:2024");
        b.menu.pick("sort", "title");
        b.menu.pick("genre", "Drama");
        let start = b.anilist_query();
        b.search("  frieren ");
        let q = b.anilist_query();
        assert_eq!((q.search.as_str(), q.season, q.year, q.sort), ("frieren", None, None, BrowseSort::Match));
        assert_eq!((q.genres, b.title().as_str()), (vec!["Drama".to_string()], "All anime"));
        // More letters, and clearing it.
        b.search("frieren 2");
        assert_eq!(b.anilist_query().sort, BrowseSort::Match);
        b.search(" ");
        assert_eq!(b.anilist_query(), start);
        // A turned-around order comes back as it was.
        b.menu.set_direction(0, 1);
        let start = b.anilist_query();
        b.search("x");
        b.search("");
        assert_eq!(b.anilist_query(), start);
    }

    #[test]
    fn what_is_picked_during_a_search_stays() {
        let mut b = on_anilist("season:FALL:2024");
        b.search("sword");
        b.pick_season(1);
        b.set_year(Some(2012));
        b.menu.pick("sort", "score");
        let q = b.anilist_query();
        assert_eq!((q.search.as_str(), q.season, q.year, q.sort), ("sword", Some(Season::Winter), Some(2012), BrowseSort::Score));
        b.search("");
        assert_eq!((b.title().as_str(), b.anilist_query().sort, b.anilist_query().descending), ("Winter 2012", BrowseSort::Score, true));
        assert!(!b.menu.pick("sort", "match"), "only while searching");
    }

    #[test]
    fn a_season_always_has_a_year() {
        let mut b = on_anilist("all");
        b.pick_season(2);
        assert_eq!((b.season, b.year()), (Some(Season::Spring), Some(this_season().1)));
        b.set_year(None);
        assert_eq!((b.season, b.title().as_str()), (None, "All anime"));
    }
}
