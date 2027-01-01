//! "On AniList" and "On Simkl" in the app's Search, or both as one section:
//! what the services have for it.
//!
//! They are asked once the typing rests. Each section is a grid of movies,
//! shows and anime, the best matches first; what goes with what is up to
//! [`kuragari_core::title_search`] and [`kuragari_core::lists::search`].
//! There are two places ([`Slot`]) for two sections. As one, the first has
//! both services and the second is empty.

use std::sync::Arc;

use kuragari_core::again::Again;
use kuragari_core::lists::search::{Beside, Half, Known, Read, SKIPPED, Search, ask, at, is_simkl_anime, picks_of};
use kuragari_core::requests::SearchRow;
use kuragari_core::search_sections;
use kuragari_core::title_search::{self, Answering, Match, Said};
use kuragari_core::tracking::Service as Tracked;
use slint::ModelRc;

use super::picks::{Matcher, Pick, cards};
use super::*;
use crate::{Card, FindSection};
use crate::library::search_scope;

/// How long the typing rests before the services are asked: AniList allows as
/// few as 30 requests a minute.
const TYPING: Duration = Duration::from_millis(500);
/// How long the titles before a change take to fade out (Theme.leave).
const LEAVE: Duration = Duration::from_millis(140);
/// Bumped by every load, so only the latest answer is shown.
static GENS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static SEARCHES: [Mutex<Search>; 2] = [Mutex::new(Search::new()), Mutex::new(Search::new())];

/// One of the two sections: its place in `AppState.finds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot(usize);

const SLOTS: [Slot; 2] = [Slot(0), Slot(1)];

impl Slot {
    fn with<T>(self, f: impl FnOnce(&mut Search) -> T) -> T {
        f(&mut SEARCHES[self.0].lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn generation(self) -> u64 {
        GENS[self.0].load(Ordering::SeqCst)
    }

    /// What was on its way is no longer wanted.
    fn next_generation(self) -> u64 {
        GENS[self.0].fetch_add(1, Ordering::SeqCst) + 1
    }

    fn part(self) -> Part {
        Part::Find(self.0)
    }

    fn match_part(self) -> Part {
        Part::FindMatch(self.0)
    }

    /// The services it is of; none when it isn't in use.
    fn services(self, w: &AppWindow) -> Vec<Service> {
        let all = services();
        match (crate::search_choices::sources(w).is_split(), self.0) {
            (true, i) => all.get(i).copied().into_iter().collect(),
            (false, 0) => all,
            (false, _) => Vec::new(),
        }
    }

    /// Its key among Search's sections.
    fn key(self) -> &'static str {
        match (self.with(|s| s.split), self.0) {
            (false, _) => search_sections::SERVICES,
            (true, 0) => search_sections::ANILIST,
            (true, _) => search_sections::SIMKL,
        }
    }

    fn shown(self, w: &AppWindow) -> FindSection {
        w.global::<AppState>().get_finds().row_data(self.0).unwrap_or_default()
    }

    fn change(self, w: &AppWindow, f: impl FnOnce(&mut FindSection)) {
        let finds = w.global::<AppState>().get_finds();
        if let Some(old) = finds.row_data(self.0) {
            let mut new = old.clone();
            f(&mut new);
            if new != old {
                finds.set_row_data(self.0, new);
            }
        }
    }
}

fn tracked(services: &[Service]) -> Vec<Tracked> {
    services.iter().map(|s| s.tracked()).collect()
}

pub(super) fn each(f: &mut dyn FnMut(&mut Pick)) {
    for slot in SLOTS {
        slot.with(|s| s.picks.iter_mut().for_each(&mut *f));
    }
}

pub(super) fn models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    w.global::<AppState>().get_finds().iter().map(|f| f.items).collect()
}

/// A title to request.
fn known(title: &str, year: &str, media_type: &str, tmdb: i32) -> Known {
    Known { title: title_search::fold(title), year: year.parse().ok(), movie: media_type == "movie", tmdb: Some(tmdb) }
}

/// The upper of two sections has the titles that are in both. Whether that is
/// this one, or the one to request.
fn above_request(slot: Slot) -> bool {
    search_sections::is_above(&crate::prefs::get().search_sections, slot.key(), search_sections::REQUEST)
}

/// Whether the title Seerr found shows here instead.
pub fn has(r: &SearchRow) -> bool {
    let on = crate::prefs::get().anime_on;
    let known = known(&r.title, &r.year, r.media_type, r.tmdb_id);
    SLOTS.into_iter().any(|slot| above_request(slot) && slot.with(|s| s.has(on, &known)))
}

/// What Search shows to request, and what its filters let through.
fn beside(w: &AppWindow, slot: Slot) -> Beside {
    let scope = search_scope();
    let mut titles = Vec::new();
    if !above_request(slot) {
        let request = w.global::<AppState>().get_search_seerr();
        titles.extend(request.iter().map(|r| known(&r.title, &r.year, &r.media_type, r.tmdb_id)));
    }
    Beside { titles, no_library: !scope.library, no_movies: !scope.movies, no_shows: !scope.shows }
}

/// Another section of Search shows other titles, or the sections another order.
pub fn beside_changed(app: &AppRef, w: &AppWindow) {
    for slot in SLOTS {
        if slot.with(|s| !s.shown.is_empty()) {
            render(app, w, slot);
            read_on(app, w, slot);
        }
    }
}

/// Reads the next page when nothing of what is there is to show any more.
fn read_on(app: &AppRef, w: &AppWindow, slot: Slot) {
    let on = crate::prefs::get().anime_on;
    if slot.with(|s| s.wants_more(on)) {
        load(app, w, slot, true, Duration::ZERO);
    }
}

/// Try again for the whole of Search: also for a service that didn't answer.
pub fn retry(app: &AppRef, w: &AppWindow) {
    for slot in SLOTS {
        if slot.with(|s| !s.text.is_empty() && s.halves.iter().any(|h| h.said == Said::Failed)) {
            load(app, w, slot, false, Duration::ZERO);
        }
    }
}

/// The user's lists were read again: the cards say where their titles are.
pub(super) fn lists_changed(app: &AppRef, w: &AppWindow) {
    let mut listed: Option<Vec<picks::ListsView>> = None;
    for slot in SLOTS {
        if slot.with(|s| s.shown.is_empty()) {
            continue;
        }
        let listed = listed.get_or_insert_with(|| services().iter().map(|s| picks::lists_view(*s)).collect());
        slot.with(|s| {
            for p in &mut s.picks {
                if let Some((buckets, _, scores)) = listed.iter().find(|l| l.0.contains_key(&p.entry)) {
                    p.listed = buckets.get(&p.entry).copied();
                    p.own = scores.get(&p.entry).copied();
                    p.plan = None;
                }
            }
        });
        render(app, w, slot);
    }
}

// ----- The services --------------------------------------------------------------------

/// Both lists' titles in one.
fn lists_view() -> picks::ListsView {
    let mut all = picks::ListsView::default();
    for (listed, asked, scores) in Service::ALL.map(picks::lists_view) {
        all.0.extend(listed);
        all.1.extend(asked);
        all.2.extend(scores);
    }
    all
}

/// Searches again, or reads the next page. It is asked for after `wait`,
/// unless something else was typed by then.
fn load(app: &AppRef, w: &AppWindow, slot: Slot, next: bool, wait: Duration) {
    let there = slot.shown(w);
    if next && (there.loading || there.refreshing) {
        return;
    }
    let services = slot.services(w);
    let split = crate::search_choices::sources(w).is_split();
    let (text, pages) = slot.with(|s| {
        s.split = split;
        s.stale &= next;
        let page = |service: Tracked| if next { s.halves[at(service)].page + 1 } else { 1 };
        let pages: Vec<(Tracked, u32)> = tracked(&services).into_iter().filter(|x| !next || s.halves[at(*x)].more).map(|x| (x, page(x))).collect();
        (s.text.clone(), pages)
    });
    if pages.is_empty() {
        slot.next_generation();
        slot.change(w, |f| (f.more, f.loading) = (false, false));
        return;
    }
    slot.change(w, |f| {
        f.loading = true;
        if !next {
            f.refreshing = f.items.row_count() > 0;
            (f.silent, f.trouble) = Default::default();
        }
    });
    fetch(app, slot, Wanted { text, next, pages, by_itself: false }, wait);
}

struct Wanted {
    text: String,
    /// What comes goes after what shows.
    next: bool,
    pages: Vec<(Tracked, u32)>,
    /// The user didn't ask: nothing on the page says that it loads.
    by_itself: bool,
}

fn fetch(app: &AppRef, slot: Slot, wanted: Wanted, wait: Duration) {
    let generation = slot.next_generation();
    let view = lists_view();
    let (app2, app3, text, pages) = (app.clone(), app.clone(), wanted.text.clone(), wanted.pages.clone());
    app.spawn(
        async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
                if slot.generation() != generation {
                    return None;
                }
            }
            let (((matcher, _), unmatched), (here, late)) = tokio::join!(noting(picks::matcher_or_bare(&app2, view)), ask(&text, &pages, THIS_DEVICE));
            Some((Arc::new(matcher), unmatched, here, late))
        },
        move |w, answer| {
            let Some((matcher, unmatched, here, late)) = answer.filter(|_| slot.generation() == generation) else { return };
            let answers = Arrived { slot, wanted, here, late, matcher, unmatched, generation };
            // None of the titles before is an answer: they fade out before the
            // others arrive (search.slint).
            if slot.shown(w).refreshing {
                slot.change(w, |f| f.loading = false);
                let ui = app3.ui.clone();
                slint::Timer::single_shot(LEAVE, move || {
                    if let Some(w) = ui.upgrade()
                        && slot.generation() == generation
                    {
                        show(&app3, &w, answers);
                    }
                });
            } else {
                show(&app3, w, answers);
            }
        },
    );
}

struct Arrived {
    slot: Slot,
    wanted: Wanted,
    here: Vec<(Tracked, Read)>,
    late: Option<(Tracked, Answering<Read>)>,
    matcher: Arc<Matcher>,
    unmatched: Option<Again>,
    generation: u64,
}

/// One service's answer: the search is told, and its titles returned.
fn take(app: &AppRef, slot: Slot, matcher: &Matcher, text: &str, page: u32, service: Tracked, read: Read) -> Vec<(Option<Match>, Pick)> {
    let (titles, answer) = match read {
        Ok((titles, more)) => {
            let picks = picks_of(&app.store, matcher, titles, text);
            let found = picks.len();
            (picks, Ok((found, more)))
        }
        Err(e) => (Vec::new(), Err(e)),
    };
    slot.with(|s| s.take(service, page, answer));
    titles
}

fn show(app: &AppRef, w: &AppWindow, a: Arrived) {
    let Arrived { slot, wanted, here, late, matcher, unmatched, generation } = a;
    let Wanted { text, next, pages, by_itself } = wanted;
    let page_of = |service: Tracked| pages.iter().find(|p| p.0 == service).map_or(1, |p| p.1);
    if !next {
        slot.with(|s| {
            s.halves = [Tracked::AniList, Tracked::Simkl].map(|x| Half::new(if pages.iter().any(|p| p.0 == x) { Said::NotYet } else { Said::NotAsked }));
            s.picks.clear();
            s.shown.clone_from(&text);
            s.skipped = 0;
        });
        slot.change(w, |f| f.items = model(Vec::new()));
    }
    let titles: Vec<_> = here.into_iter().map(|(service, read)| take(app, slot, &matcher, &text, page_of(service), service, read)).collect();
    append(slot, title_search::joined(titles));
    if !next {
        slot.with(|s| s.unmatched = None);
        again::done(slot.match_part());
    }
    again::quietly(by_itself, || unmatched_too(app, slot, unmatched));
    slot.change(w, |f| (f.refreshing, f.loading) = (false, late.is_some() && !by_itself));
    arrived(app, w, slot, late.is_some(), by_itself);
    if let Some((service, rest)) = late {
        let page = page_of(service);
        let app2 = app.clone();
        app.spawn(rest, move |w, read| {
            if slot.generation() != generation {
                return;
            }
            // Simkl's anime waited for AniList. They go after what shows.
            slot.with(|s| s.picks.sort_by_key(|p| is_simkl_anime(p.entry)));
            let titles = take(&app2, slot, &matcher, &text, page, service, read);
            append(slot, title_search::joined([titles]));
            // The others may have been looked up meanwhile.
            again::quietly(by_itself, || unmatched_too(&app2, slot, unmatched));
            slot.change(w, |f| f.loading = false);
            arrived(&app2, w, slot, false, by_itself);
        });
    }
}

fn append(slot: Slot, mut picks: Vec<Pick>) {
    // Requests and saves made while they loaded.
    picks::carry_over(&mut picks);
    slot.with(|s| s.picks.extend(picks));
}

/// Shows what came, and reads on when none of it is to show. `waiting`: one
/// of the services is still to answer.
fn arrived(app: &AppRef, w: &AppWindow, slot: Slot, waiting: bool, by_itself: bool) {
    if !waiting {
        again::quietly(by_itself, || ask_later(app, slot));
    }
    let before = slot.shown(w).items.row_count();
    render(app, w, slot);
    let has_more = || slot.with(|s| s.halves.iter().any(|h| h.more));
    if by_itself && slot.with(|s| s.missed().1.is_some()) {
        // Asked for in vain, which says nothing of the pages after it.
        return slot.change(w, |f| f.more = has_more());
    }
    let nothing_new = slot.shown(w).items.row_count() == before;
    let more = slot.with(|s| {
        s.skipped = if nothing_new { s.skipped + 1 } else { 0 };
        let more = s.halves.iter().any(|h| h.more);
        // Nothing after that many pages: that is the end of it.
        if s.skipped >= SKIPPED {
            s.halves.iter_mut().for_each(|h| h.more = false);
            return false;
        }
        more && nothing_new
    });
    slot.change(w, |f| f.more = has_more());
    if more && !waiting {
        load(app, w, slot, true, Duration::ZERO);
    }
}

/// What a service couldn't say is asked for again when it is time.
fn ask_later(app: &AppRef, slot: Slot) {
    let generation = slot.generation();
    again::begin(app, slot.part());
    again::settle(app, slot.part(), slot.with(|s| s.missed().1), move |app, _| {
        // Another search, or a next page, sees to it when it is there.
        if slot.generation() == generation {
            let (text, pages) = slot.with(|s| (s.shown.clone(), s.missed().0));
            fetch(app, slot, Wanted { text, next: true, pages, by_itself: true }, Duration::ZERO);
        }
    });
}

/// Titles came that couldn't be looked up in the library if `unmatched`.
fn unmatched_too(app: &AppRef, slot: Slot, unmatched: Option<Again>) {
    if unmatched.is_some() {
        slot.with(|s| s.unmatched = s.unmatched.or(unmatched));
        if !again::waits(slot.match_part()) {
            match_later(app, slot);
        }
    }
}

/// The titles that couldn't be looked up in the library are when it is time.
fn match_later(app: &AppRef, slot: Slot) {
    again::begin(app, slot.match_part());
    again::settle(app, slot.match_part(), slot.with(|s| s.unmatched), move |app, _| {
        let (app2, app3) = (app.clone(), app.clone());
        app.spawn(noting(async move { picks::matcher(&app2, lists_view()).await }), move |w, (matcher, unmatched)| {
            // Whatever shows by now is looked up.
            slot.with(|s| {
                s.unmatched = unmatched;
                if let Ok(m) = &matcher {
                    s.picks.iter_mut().for_each(|p| m.again(p));
                }
            });
            if let Err(e) = matcher {
                log::warn!("couldn't match the search to the library again: {e}");
            }
            again::quietly(true, || match_later(&app3, slot));
            render(&app3, w, slot);
        });
    });
}

/// "AniList,Simkl", as `crate::sign::search_lacks` reads it.
fn names(services: &[Tracked]) -> String {
    services.iter().map(|s| s.name()).collect::<Vec<_>>().join(",")
}

/// Puts the titles and what went wrong on the screen.
fn render(app: &AppRef, w: &AppWindow, slot: Slot) {
    let on = crate::prefs::get().anime_on;
    let (own, beside) = (shelf::shown(), beside(w, slot));
    let seerr = w.global::<AppState>().get_seerr_enabled();
    let (items, datas, visible, (silent, trouble)) = slot.with(|s| {
        (s.own, s.beside) = (own, beside);
        let visible: Vec<Pick> = s.visible(on).cloned().collect();
        let (items, datas) = cards(&visible, seerr);
        (items, datas, visible, if s.shown.is_empty() { Default::default() } else { (names(&s.silent()), s.trouble()) })
    });
    set_cards(&slot.shown(w).items, items, |m| slot.change(w, |f| f.items = m));
    slot.change(w, |f| {
        // While a first page is on its way they are about the search before.
        let first = f.refreshing || (f.loading && f.items.row_count() == 0);
        let (silent, trouble) = if first { Default::default() } else { (silent, trouble) };
        (f.silent, f.trouble) = (silent.into(), trouble.into());
    });
    load_card_images(app, &datas, models);
    picks::want_pages(app, &visible);
    if above_request(slot) {
        crate::requests::show_results(app, w, false);
    }
}

// ----- The screen ----------------------------------------------------------------------

/// What is searched for, once the typing rests. Again with the same text when
/// the filters or the services may have changed since.
pub fn search(app: &AppRef, w: &AppWindow, text: &str) {
    say_where(w);
    // Titles in the library are the only ones wanted.
    let text = if search_scope().requests { text.trim() } else { "" };
    SLOTS.into_iter().for_each(|slot| search_in(app, w, slot, text));
}

fn search_in(app: &AppRef, w: &AppWindow, slot: Slot, text: &str) {
    let same = slot.with(|s| std::mem::replace(&mut s.text, text.to_owned())) == text;
    if text.is_empty() || slot.services(w).is_empty() {
        return blank(w, slot);
    }
    if slot.with(|s| s.answered()) {
        // Also back to what is still there (a letter typed and taken back).
        if !same {
            slot.next_generation();
            slot.change(w, |f| (f.loading, f.refreshing) = (false, false));
            ask_later(app, slot);
        }
        render(app, w, slot);
        return read_on(app, w, slot);
    }
    if !same || !slot.shown(w).loading || slot.with(|s| s.stale) {
        load(app, w, slot, false, TYPING);
    }
}

/// No titles, and none on their way.
fn blank(w: &AppWindow, slot: Slot) {
    [slot.part(), slot.match_part()].into_iter().for_each(again::done);
    slot.next_generation();
    slot.with(|s| {
        s.picks.clear();
        s.shown.clear();
        s.unmatched = None;
        s.halves = [Half::new(Said::NotAsked), Half::new(Said::NotAsked)];
    });
    slot.change(w, |f| *f = FindSection { items: if f.items.row_count() == 0 { f.items.clone() } else { model(Vec::new()) }, place: f.place.clone(), ..Default::default() });
}

/// Names the sections after the services they are of.
pub(super) fn say_where(w: &AppWindow) {
    for slot in SLOTS {
        let names: Vec<&str> = slot.services(w).into_iter().map(Service::name).collect();
        slot.change(w, |f| f.place = names.join(" and ").into());
    }
}

/// What is shown was matched or picked in another way than it would be now:
/// it is searched for again when it is next seen.
pub(super) fn invalidate() {
    SLOTS.into_iter().for_each(|slot| slot.with(|s| s.stale = true));
}

/// The user has the services together now, or apart.
pub fn split_changed(w: &AppWindow) {
    SLOTS.into_iter().for_each(|slot| blank(w, slot));
    say_where(w);
}

/// Back on Search, or a service was signed out while it shows: it goes on
/// with what there is now.
pub(super) fn returned(app: &AppRef, w: &AppWindow) {
    say_where(w);
    for slot in SLOTS {
        if slot.with(|s| s.text.is_empty()) {
            continue;
        }
        if slot.services(w).is_empty() {
            blank(w, slot);
            continue;
        }
        // One on its way comes here too.
        let loading = slot.shown(w).loading;
        if slot.with(|s| s.answered() || (loading && !s.stale)) {
            // They may have changed on the page this comes back from.
            lists_changed(app, w);
            slot.with(|s| picks::want_pages(app, &s.picks));
        } else {
            load(app, w, slot, false, Duration::ZERO);
        }
    }
}

/// A service was signed out: its titles go. The rest is searched for again
/// when it is next seen.
pub(super) fn clear(w: &AppWindow) {
    split_changed(w);
}

pub(super) fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let app = app.clone();
    st.on_find_load_more(move |slot| {
        let slot = SLOTS.into_iter().find(|s| i32::try_from(s.0) == Ok(slot));
        if let (Some(w), Some(slot)) = (app.ui.upgrade(), slot) {
            load(&app, &w, slot, true, Duration::ZERO);
        }
    });
}
