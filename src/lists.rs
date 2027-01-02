//! AniList and Simkl lists: what the signed-in user watches, plans and has
//! seen there, matched to the Jellyfin library, with Seerr requests for what
//! the library lacks. The screen has both in one list ([`mine`]);
//! [`service`] keeps apart what each of them loaded.
//!
//! Reading the lists, matching them to the library and what a title's line
//! says are shared with the iPhone app: [`kuragari_core::lists`].
//!
//! The screen shows what it had at once and, unless that was loaded
//! moments ago, refreshes behind it. The
//! library index is kept for a few minutes, so switching back and forth
//! costs one request. A generation counter drops answers that a
//! newer load or a sign-out overtook.
//!
//! What isn't on a list is found in [`discover`] (rows) and [`browse`] (any
//! season, with filters); a title the library lacks opens on its own page
//! ([`page`], or [`crate::titles`] for Simkl's).

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kuragari_core::again::{note, noting, said};
use kuragari_core::away::Trouble;
use kuragari_core::lists::*;
use slint::{ComponentHandle, Model, SharedString};
use trackers::anilist::ListStatus;
use trackers::simkl::Catalog;

use crate::again::{self, Part};
use crate::app::{AppRef, Route, model, update_rows};
use crate::filters::{self, Menu};
use crate::late::{self, About};
use crate::library::posters::{self, Grid};
use crate::library::{CardData, THIS_DEVICE, ToCard, load_card_images};
use crate::{AppState, AppWindow, ListTab};

mod browse;
mod discover;
mod entry;
mod mine;
mod page;
mod picks;
mod scores;
mod search;
mod service;
mod shelf;
mod simkl;

pub(crate) use kuragari_core::lists::{EntryId, bubble};
pub use kuragari_core::lists::anilist_id;
pub use browse::{filter_changed as browse_filter_changed, reload as browse_reload, returned as browse_returned};
pub use search::{beside_changed as search_beside_changed, has as in_services, retry as retry_services, search as search_services, split_changed as search_split_changed};
pub use shelf::{has as on_shelf, returned as shelf_returned, search as search_shelf};
pub(crate) use page::{is_film, part as anime_part, wanted as anime_wanted};
pub use page::{kept as anime_kept, open as open_anime, reload as reload_anime, start as start_anime};
pub(crate) use page::{Loaded as LoadedAnime, read as read_anime, ready as anime_ready, show as show_anime};
pub(crate) use page::{ask_mal, set_mal, set_mal_score};
pub use picks::plan;
pub(crate) use mine::simkl_progress;
pub(crate) use picks::plan_simkl;
pub(crate) use scores::{known as simkl_score, want as want_simkl_scores};
pub use service::Service;
pub(crate) use service::anime_on;

use service::{ANILIST, open_list, services, show_state};

/// How long loaded lists are shown again without asking the service. Changes
/// the app makes, and Refresh, don't wait for it.
const LISTS_FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// How long AniList gets to answer before what was last known shows.
const PATIENCE: Duration = Duration::from_millis(150);
/// Posters to load before the page is opened: about a screen of them.
const POSTERS_AHEAD: usize = 24;

impl From<Service> for crate::tracking::Service {
    fn from(service: Service) -> Self {
        service.tracked()
    }
}

/// What the shared model says in this app's terms.
pub(crate) trait OnService {
    fn service(self) -> Service;
}

impl OnService for EntryId {
    fn service(self) -> Service {
        match self {
            EntryId::AniList(_) => Service::AniList,
            EntryId::Simkl(..) => Service::Simkl,
        }
    }
}

trait Favourite {
    /// A favourite changed here since the library was read wins.
    fn is_favourite(&self) -> bool;
}

impl Favourite for LibHit {
    fn is_favourite(&self) -> bool {
        crate::favourites::shown_as_of(&self.id, self.favourite, self.read)
    }
}

struct Loaded {
    /// User name there, to notice an account switch.
    user: String,
    rows: Vec<Row>,
    /// A matching problem worth a line on the page.
    note: String,
    /// When these lists arrived ("21:04"), for a refresh that fails.
    at: String,
    /// When the service was asked, and its `changes` then. `None`: it has yet
    /// to answer, and this is what was last known.
    asked: Option<Instant>,
    changes: u64,
}

async fn library_index(client: &jellyfin::Client, force: bool) -> Result<LibraryIndex, String> {
    kuragari_core::lists::library_index(client, force, LibHit::is_favourite).await.map_err(|e| lists_library_error(&e, THIS_DEVICE))
}

/// The library, to tell which titles found on Seerr are there.
pub(crate) async fn library_for_search(client: jellyfin::Client) -> Option<LibraryIndex> {
    kuragari_core::lists::library_for_search(client, LibHit::is_favourite).await
}

/// A show on Seerr, with the seasons the library has as there. `series`: its id
/// in the library, where that is known.
pub(crate) async fn tv_with_library(
    c: &seerr::Client,
    tmdb: u64,
    library: Option<jellyfin::Client>,
    series: Option<String>,
) -> Result<seerr::TvDetails, seerr::Error> {
    kuragari_core::requests::tv_with_library(c, tmdb, library, series, LibHit::is_favourite).await
}

/// The library by provider id, for the pages of titles it lacks that don't
/// come from AniList ([`crate::titles`]).
#[derive(Default)]
pub(crate) struct Library {
    index: LibraryIndex,
    /// Which season of its show an anime is, once [`Library::tell_seasons`].
    mapper: Option<animemap::Mapper>,
}

/// A title of the library, for its card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InLibrary {
    pub id: String,
    /// "movie" or "series".
    pub kind: &'static str,
    pub poster: Option<String>,
    pub favourite: bool,
}

/// `None` when the library can't be read.
pub(crate) async fn library(app: &AppRef) -> Option<Library> {
    let index = library_index(&app.jf()?, false).await.map_err(|e| log::warn!("couldn't read the library for a title's page: {e}")).ok()?;
    Some(Library { index, mapper: None })
}

impl Library {
    /// For a page of anime: a season is only found where its show has it.
    pub(crate) async fn tell_seasons(&mut self, app: &AppRef) {
        self.mapper = crate::tracking::anime_mapper(app).await;
        if let (Some(mapper), Some(jf)) = (&self.mapper, app.jf()) {
            tell_episodes(&jf, &mut self.index, mapper).await;
        }
    }

    /// The title with one of these ids. `movie`: what it is, `None` when
    /// only its AniList id tells it apart (a special of a show you have
    /// isn't in the library because the show is).
    pub(crate) fn find(&self, movie: Option<bool>, ids: &trackers::Ids) -> Option<InLibrary> {
        let season = ids.anilist.map_or_else(|| SeasonAt::unnamed(self.mapper.as_ref()), |a| SeasonAt::of(self.mapper.as_ref(), a));
        crate::match_fixes::with(|fixes| self.find_with(fixes, movie, ids, &season))
    }

    /// An empty one that nothing is missing from.
    #[cfg(test)]
    pub(crate) fn complete() -> Library {
        let xml = r#"<anime-list><anime anidbid="1" tvdbid="1" defaulttvdbseason="1" episodeoffset=""/></anime-list>"#;
        let mapper = animemap::Mapper::from_slices(br#"[{"type":"TV","anidb_id":1,"anilist_id":1}]"#, xml.as_bytes()).unwrap();
        Library { mapper: Some(mapper), ..Library::default() }
    }

    /// Whether it knows of the seasons, for a page of `anime`.
    pub(crate) fn is_complete(&self, anime: bool) -> bool {
        !anime || !self.index.no_seasons && !self.index.no_episodes && self.mapper.is_some()
    }

    /// The same for a show as a whole, whichever seasons the library has.
    pub(crate) fn find_whole(&self, movie: Option<bool>, ids: &trackers::Ids) -> Option<InLibrary> {
        crate::match_fixes::with(|fixes| self.find_with(fixes, movie, ids, &SeasonAt::default()))
    }

    fn find_with(&self, fixes: &crate::match_fixes::Fixes, movie: Option<bool>, ids: &trackers::Ids, season: &SeasonAt) -> Option<InLibrary> {
        let hit = self.index.find(fixes, movie, ids, season)?;
        Some(InLibrary { favourite: hit.is_favourite(), id: hit.id, kind: hit.kind, poster: hit.poster })
    }
}

// ----- Presentation --------------------------------------------------------------------

/// Shows the menu's state on its button and panel.
fn show_menu(w: &AppWindow, fresh: bool) {
    let st = w.global::<AppState>();
    let (ui, label, show) = service::with_menu(|m| {
        if let Some(t) = m.tokens_ui(&st.get_lists_filter_tokens()) {
            st.set_lists_filter_tokens(t);
        }
        let ui = if fresh { Some(m.to_ui()) } else { m.update_ui(&st.get_lists_filters()) };
        (ui, m.sort_label("sort"), m.one("show").to_string())
    });
    if let Some(ui) = ui {
        st.set_lists_filters(ui);
    }
    st.set_lists_filter_label(label.into());
    st.set_lists_filter(match show.as_str() {
        "have" => 1,
        "missing" => 2,
        _ => 0,
    });
}

/// A pick in the Filter & sort menu (routed from `filter-toggled` and
/// friends with screen "lists").
pub fn filter_changed(app: &AppRef, w: &AppWindow, change: impl FnOnce(&mut Menu) -> bool) {
    if !service::with_menu(change) {
        return;
    }
    if let Err(e) = app.store.set(service::FILTERS_KEY, &service::picks()) {
        log::warn!("saving the filters of My list: {e}");
    }
    show_menu(w, false);
    render(app, w);
}

/// How a title starts out: requested when its request is still held here.
fn first_request(target: &Target) -> Request {
    kuragari_core::lists::first_request(target, crate::requests::is_asked)
}

fn have_card(r: &Row, hit: &LibHit, look: Look) -> CardData {
    CardData {
        id: hit.id.clone(),
        kind: hit.kind,
        title: r.title.clone(),
        subtitle: card_subtitle(r, look, false),
        image_url: hit.poster.clone(),
        progress: if matches!(r.bucket, Bucket::Completed | Bucket::Planning) { 0.0 } else { r.fraction() },
        played: r.bucket == Bucket::Completed,
        favourite: hit.is_favourite(),
        unplayed: 0,
        score: bubble(r.entry.named_on().name(), r.average),
        own_score: bubble(r.entry.named_on().name(), r.score),
        of_hundred: r.entry.named_on() == crate::tracking::Service::AniList,
        ..Default::default()
    }
}

fn missing_card(r: &Row, look: Look) -> CardData {
    CardData {
        id: r.card_id(),
        kind: "request",
        title: r.title.clone(),
        subtitle: card_subtitle(r, look, true),
        image_url: r.cover.clone(),
        progress: 0.0,
        played: false,
        unplayed: 0,
        score: bubble(r.entry.named_on().name(), r.average),
        own_score: bubble(r.entry.named_on().name(), r.score),
        of_hundred: r.entry.named_on() == crate::tracking::Service::AniList,
        ..Default::default()
    }
}

fn request_status(r: &Row, seerr: bool) -> &'static str {
    match r.request {
        Request::Requesting => "requesting",
        Request::Requested => "requested",
        Request::Missing if seerr && !r.unchecked => "missing",
        Request::Missing => "absent",
    }
}

/// What the screen shows of the lists ([`mine::showing`]).
struct Showing {
    rows: Vec<Row>,
    summary: Summary,
    /// What couldn't be read or matched.
    trouble: Trouble,
}

/// What couldn't be read or matched, if anything. `new`: nothing older
/// stands in for what is missing.
fn say_trouble(app: &AppRef, w: &AppWindow, about: About, trouble: &Trouble, new: bool) {
    if *trouble == Trouble::default() {
        return late::over(about);
    }
    if trouble.gone && late::is_asked(about) {
        crate::sign::asked(w);
    }
    if !trouble.says.is_empty() {
        if new {
            late::asked(about);
        }
        late::failed(app, w, about, &trouble.says);
    }
}

/// Shows what was loaded, keeping the chosen list by name.
fn render(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(Showing { rows: all, summary, trouble }) = mine::showing(app) else { return };

    let count = |b: Bucket| all.iter().filter(|r| r.bucket == b).count();
    // Empty lists get no chip, but Watching always has one so the page has a tab.
    let tabs: Vec<(Bucket, usize)> = BUCKETS.into_iter().map(|b| (b, count(b))).filter(|&(b, n)| n > 0 || b == Bucket::Watching).collect();
    let old_tabs = st.get_list_tabs();
    let tab = open_list(&st)
        .and_then(|name| tabs.iter().position(|(b, _)| b.name() == name))
        .unwrap_or(0);
    let bucket = tabs.get(tab).map_or(Bucket::Watching, |t| t.0);
    let new_tabs: Vec<ListTab> = tabs
        .iter()
        .map(|(b, n)| ListTab { name: b.name().into(), count: i32::try_from(*n).unwrap_or(i32::MAX) })
        .collect();
    if old_tabs.iter().ne(new_tabs.iter().cloned()) {
        st.set_list_tabs(model(new_tabs));
    }
    st.set_lists_tab(i32::try_from(tab).unwrap_or(0));

    let mut rows: Vec<&Row> = all.iter().filter(|r| r.bucket == bucket).collect();
    let total = rows.len();
    let mixed = rows.windows(2).any(|r| r[0].kind != r[1].kind);
    let ((sort, reverse), only) = service::with_menu(|m| {
        let (key, descending) = m.sort("sort");
        (sort_index(key, descending), Kind::picked(m.one("type")))
    });
    rows.retain(|r| only.is_none_or(|k| r.kind == k));
    let look = Look { sort, mixed: mixed && only.is_none() };
    sort_rows(&mut rows, sort, reverse);
    let seerr = st.get_seerr_enabled();
    let have: Vec<CardData> = rows.iter().filter_map(|r| Some(have_card(r, r.hit.as_ref()?, look))).collect();
    let have_ids: Vec<String> = rows.iter().filter(|r| r.hit.is_some()).map(|r| r.card_id()).collect();
    let missing_rows: Vec<&&Row> = rows.iter().filter(|r| r.hit.is_none()).collect();
    let missing: Vec<CardData> = missing_rows.iter().map(|r| missing_card(r, look)).collect();

    st.set_lists_total(i32::try_from(total).unwrap_or(i32::MAX));
    st.set_lists_only(only.map_or("", Kind::plural).into());
    st.set_lists_summary(summary.line(have.len(), rows.len()).into());
    say_trouble(app, w, About::MyList, &trouble, old_tabs.row_count() == 0);
    if !services().into_iter().any(|s| s.lists().loading()) {
        late::heard(About::MyList);
    }
    set_cards(
        &st.get_lists_have(),
        have.iter()
            .zip(&have_ids)
            .map(|(c, id)| {
                let mut card = c.to_card();
                card.list_id = id.into();
                card
            })
            .collect(),
        |c| st.set_lists_have(c),
    );
    set_cards(
        &st.get_lists_missing(),
        missing
            .iter()
            .zip(&missing_rows)
            .map(|(c, r)| {
                let mut card = c.to_card();
                card.status = request_status(r, seerr).into();
                card.list_id = c.id.as_str().into();
                card
            })
            .collect(),
        |c| st.set_lists_missing(c),
    );
    // Not on the page yet: opening it comes by here again for the rest.
    if st.get_screen() != crate::Screen::Lists {
        let first: Vec<CardData> = have.into_iter().chain(missing).take(POSTERS_AHEAD).collect();
        load_card_images(app, &first, |w| {
            let st = w.global::<AppState>();
            vec![st.get_lists_have(), st.get_lists_missing()]
        });
    } else {
        // AniList's lists come with everyone's scores.
        scores::want(app, have_ids.iter().map(String::as_str).chain(missing.iter().map(|c| c.id.as_str())));
        posters::start(app, w, Grid::ListsHave, &have);
        posters::start(app, w, Grid::ListsMissing, &missing);
    }
    if st.get_lists_discovering() {
        discover::show(app, w);
    }
}

/// Settings has other rows show on Discover, or in another order.
pub(crate) fn discover_arranged(app: &AppRef, w: &AppWindow) {
    discover::render(app, w);
}

/// The services whose rows Discover has.
pub(crate) fn discover_services() -> Vec<kuragari_core::tracking::Service> {
    services().into_iter().map(Service::tracked).collect()
}

/// Renders after `service`'s lists changed.
fn refresh(app: &AppRef, w: &AppWindow, service: Service) {
    if service == Service::Simkl {
        page::refresh_open(w);
    }
    render(app, w);
    search::lists_changed(app, w);
    shelf::lists_changed(app, w);
}

/// Shows `cards`. A new list (another chip) gets a new model, so the grid's
/// entrance wave plays; after a refresh, or another order or filter, the
/// posters that stay are kept and only the others arrive.
pub(crate) fn set_cards(current: &slint::ModelRc<crate::Card>, mut cards: Vec<crate::Card>, replace: impl FnOnce(slint::ModelRc<crate::Card>)) {
    // The poster already loaded stays until the new one arrives.
    let loaded: HashMap<_, _> = current.iter().filter(|c| c.has_image).map(|c| (c.id, c.image)).collect();
    for card in &mut cards {
        if let Some(image) = loaded.get(&card.id) {
            card.image = image.clone();
            card.has_image = true;
        }
    }
    if let Some(new) = crate::app::edit_model(current, cards, |c| (c.id.clone(), c.list_id.clone())) {
        replace(new);
    }
}

// ----- Loading -------------------------------------------------------------------------

async fn fetch(app: AppRef, service: Service, force_library: bool) -> Result<Fetched, String> {
    let mut fetched =
        kuragari_core::lists::fetch(&app, service.tracked(), force_library, LibHit::is_favourite).await.map_err(|e| e.text(THIS_DEVICE))?;
    for r in &mut fetched.rows {
        r.request = first_request(&r.target);
        if service == Service::Simkl {
            r.average = scores::known(&app, &r.card_id());
        }
    }
    Ok(fetched)
}

fn anilist_error(e: &trackers::Error) -> String {
    tracker_error(Service::AniList, e)
}

fn tracker_error(service: Service, e: &trackers::Error) -> String {
    kuragari_core::lists::tracker_error(service.tracked(), e, THIS_DEVICE)
}

/// A tracker match was corrected, or a title deleted from the server: the lists
/// are matched to the library again when the screen is next seen.
pub fn match_changed() {
    for service in Service::ALL {
        service.lists().stale.store(true, Ordering::SeqCst);
        mark_stale(service);
    }
    Service::ALL.into_iter().for_each(discover::invalidate);
    browse::invalidate();
    search::invalidate();
    page::invalidate();
    crate::titles::expire();
}

/// A service came or went: the anime pages lead to the others, or no longer.
pub(crate) fn services_changed(app: &AppRef, w: &AppWindow) {
    page::show_hop(app, w);
    page::ask_mal(app, w);
    crate::titles::show_link(w);
    // What is there now wasn't asked of the one that came.
    search::invalidate();
    crate::prefs::refresh_discover_rows(w, false);
    crate::prefs::refresh_search_sections(w, false);
}

/// A service was connected: an anime's page opened before is read again.
pub(crate) fn service_came() {
    page::outdate();
}

/// Back on the screen.
pub fn returned(app: &AppRef, w: &AppWindow) {
    // One of the services may have come or gone since.
    show_menu(w, true);
    show_state(w);
    render(app, w);
    load_missing(app, w);
}

/// Loads the lists before they are opened, if they weren't yet.
pub fn load_ahead(app: &AppRef, w: &AppWindow) {
    for service in services() {
        let lists = service.lists();
        if !lists.loaded() && !lists.loading() && !again::pending(Part::MyList(service)) {
            load(app, w, service, false);
            lists.is_ahead();
        }
    }
}

/// Loads the lists that aren't there or were matched differently.
fn load_missing(app: &AppRef, w: &AppWindow) {
    for service in services() {
        let lists = service.lists();
        // Nothing loaded: it failed, or the service wasn't connected then.
        let missing = !lists.loaded() && !lists.loading() && service.connected();
        if lists.stale.load(Ordering::SeqCst) || missing {
            load(app, w, service, false);
        }
    }
}

/// Loads (or reloads) the lists. `force` also re-reads the library.
fn load(app: &AppRef, w: &AppWindow, service: Service, force: bool) {
    let lists = service.lists();
    let by_itself = again::begin(app, Part::MyList(service));
    lists.stale.store(false, Ordering::SeqCst);
    let generation = lists.loads.fetch_add(1, Ordering::SeqCst) + 1;
    let (asked, changes) = (Instant::now(), lists.changes.load(Ordering::SeqCst));
    if !by_itself {
        service.set_loading(w, true);
        // Try again replaces the error panel with the loading placeholders.
        service.set_error(w, "");
    }
    if service == Service::AniList && !lists.loaded() {
        let app2 = app.clone();
        app.after(PATIENCE, move |_| {
            if lists.loads.load(Ordering::SeqCst) == generation && lists.loading() {
                show_last_known(&app2, generation);
            }
        });
    }
    let app2 = app.clone();
    app.spawn(noting(fetch(app.clone(), service, force)), move |w, (result, missed)| {
        if lists.loads.load(Ordering::SeqCst) != generation {
            return;
        }
        again::settle(&app2, Part::MyList(service), missed, move |app, w| {
            if lists.loads.load(Ordering::SeqCst) == generation && service.connected() {
                // A Refresh that failed is still one.
                load(app, w, service, force);
            }
        });
        service.set_loading(w, false);
        match result {
            Ok(f) => {
                service.set_error(w, "");
                if lists.state.lock().is_ok_and(|s| s.as_ref().is_some_and(|l| l.asked.is_none())) {
                    // Its rows go by what was on the lists before.
                    discover::invalidate(service);
                }
                if let Ok(mut state) = lists.state.lock() {
                    let mut rows = f.rows;
                    // Keep requests made while this load ran.
                    if let Some(old) = state.as_ref().filter(|o| o.user == f.user) {
                        keep_requests(&mut rows, &old.rows);
                    }
                    *state = Some(Loaded { user: f.user, rows, note: f.note, at: kuragari_core::dates::clock(kuragari_core::dates::now()), asked: Some(asked), changes });
                }
                refresh(&app2, w, service);
            }
            Err(e) => {
                let e = said(&e, missed);
                service.set_error(w, &e);
                if lists.state.lock().is_ok_and(|s| s.is_some()) {
                    // The old lists stay up.
                    return refresh(&app2, w, service);
                }
                if service == Service::AniList {
                    // It can fail before they had a chance to show.
                    show_last_known(&app2, generation);
                }
                // The other service's titles waited for these.
                refresh(&app2, w, service);
            }
        }
    });
}

/// Shows AniList's lists as they were last known, until the load
/// `generation` has them from AniList.
fn show_last_known(app: &AppRef, generation: u64) {
    let (service, app2) = (Service::AniList, app.clone());
    let lists = service.lists();
    let changes = lists.changes.load(Ordering::SeqCst);
    let known = async move { kuragari_core::lists::last_known(&app2, LibHit::is_favourite).await };
    let app2 = app.clone();
    app.spawn(known, move |w, known| {
        let Some(mut f) = known else { return };
        if lists.loads.load(Ordering::SeqCst) != generation {
            return;
        }
        for r in &mut f.rows {
            r.request = first_request(&r.target);
        }
        match lists.state.lock() {
            Ok(mut state) if state.is_none() => {
                *state = Some(Loaded { user: f.user, rows: f.rows, note: f.note, at: SAVED_AT.into(), asked: None, changes });
            }
            _ => return,
        }
        show_state(w);
        refresh(&app2, w, service);
    });
}

/// Rail item: opens the screen with what it had, and refreshes it.
fn open(app: &AppRef, w: &AppWindow) {
    // A new account always goes through a sign-out first, which clears the
    // old account's lists (see `signed_out`).
    app.choose(w, Route::Lists);
    show_menu(w, true);
    show_state(w);
    render(app, w);
    for service in services() {
        let coming = service.lists().loading() && service.lists().take_ahead();
        if !coming && !is_fresh(service) {
            load(app, w, service, false);
        }
    }
}

/// The lists shown are recent, complete and unchanged as far as we know.
fn is_fresh(service: Service) -> bool {
    let lists = service.lists();
    lists.error().is_empty()
        && lists.state.lock().is_ok_and(|s| {
            s.as_ref().is_some_and(|l| {
                l.note.is_empty()
                    && l.asked.is_some_and(|t| t.elapsed() < LISTS_FRESH_FOR)
                    && l.changes == lists.changes.load(Ordering::SeqCst)
            })
        })
}

/// A title's entry was changed here or by the sync queue (`None`: taken off
/// the list). Answers asked for before it no longer count.
pub(crate) fn entry_changed(anilist_id: u64, status: Option<ListStatus>) {
    picks::remember(EntryId::AniList(anilist_id), status.map(Bucket::of));
    mark_stale(Service::AniList);
}

/// A title was given another score with the Rate button: its kept page and
/// its covers say so too.
pub(crate) fn scored(app: &AppRef, w: &AppWindow, entry: EntryId, score: Option<u8>) {
    if let EntryId::AniList(id) = entry {
        page::set_score(id, score);
        // A score puts it on the list, as the queue does
        // (`tracking::entry_targets`).
        if score.is_some() && let Some(film) = page::on_no_list(id) {
            picks::now_on(w, entry, Some(if film { Bucket::Completed } else { Bucket::Watching }), Some(score));
            page::refresh_head(w, id);
        }
    }
    picks::scored(app, w, entry, score);
}

/// Where a title is on a service's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OnList {
    pub bucket: Bucket,
    pub rewatching: bool,
    /// Episodes watched.
    pub progress: u32,
}

/// `entry` is there now, `None` when it was taken off: its cards, its page and
/// the lists follow. `score`: the user's new one, if that changed. See
/// [`crate::everywhere::listed`].
pub(crate) fn set_listed(app: &AppRef, w: &AppWindow, entry: EntryId, now: Option<OnList>, score: Option<Option<u8>>) -> bool {
    match entry {
        EntryId::AniList(id) => page::set_entry(id, now.map_or(0, |n| n.progress), score),
        EntryId::Simkl(..) => page::set_simkl(entry, now, score),
    }
    picks::now_on(w, entry, now.map(|n| n.bucket), score);
    let service = entry.service();
    let loaded = match service.lists().state.lock().ok().as_mut().and_then(|s| s.as_mut()) {
        Some(l) => {
            set_row(&mut l.rows, entry, now, score);
            true
        }
        None => false,
    };
    // An open page on Simkl follows too.
    if loaded || service == Service::Simkl {
        refresh(app, w, service);
    }
    loaded
}

/// The lists show a change at once, also when reading them again fails.
fn set_row(rows: &mut Vec<Row>, entry: EntryId, now: Option<OnList>, score: Option<Option<u8>>) {
    let Some(now) = now else {
        rows.retain(|r| r.entry != entry);
        return;
    };
    for r in rows.iter_mut().filter(|r| r.entry == entry) {
        r.bucket = now.bucket;
        r.rewatching = now.rewatching;
        if r.kind != Kind::Movie {
            r.progress = now.progress;
        }
        if let Some(score) = score {
            r.score = score.map(u32::from);
        }
    }
}

/// The lists on `service` changed, or may have: the next visit loads them.
pub(crate) fn mark_stale(service: Service) {
    service.lists().changes.fetch_add(1, Ordering::SeqCst);
}

/// Forgets everything (sign-out of Jellyfin).
pub fn clear(w: &AppWindow) {
    for service in Service::ALL {
        service::forget(w, service);
    }
    forget_library();
    Service::ALL.into_iter().for_each(|service| clear_pages(w, service));
}

/// What was opened from `service`'s lists goes with them.
fn clear_pages(w: &AppWindow, service: Service) {
    discover::clear(w, service);
    browse::clear(w, service);
    search::clear(w);
    shelf::clear(w, service);
    if service == Service::AniList {
        page::clear(w);
    }
    entry::clear(w, service);
    picks::clear(service);
}

/// Seerr was connected or disconnected: the Request buttons of the titles
/// here come or go, wherever they show.
pub fn seerr_changed(w: &AppWindow) {
    crate::prefs::refresh_search_sections(w, false);
    picks::refresh_statuses(w);
    let st = w.global::<AppState>();
    let seerr = st.get_seerr_enabled();
    // One that the library couldn't be asked about can't be requested.
    let status = |id: &str| if seerr && EntryId::parse(id).is_some_and(|e| want_of(e).is_some()) { "missing" } else { "absent" };
    update_rows(&st.get_search_own(), |c| c.status == "missing" || c.status == "absent", |c| c.status = status(&c.id).into());
}

/// `service` was disconnected or ended the sign-in: forget its lists. A
/// screen still open (or reached with Back) goes on with the other service's,
/// or says how to connect again. The anime lists have two behind them: while
/// one is left, they are read anew without the other's.
pub fn signed_out(app: &AppRef, w: &AppWindow, service: Service) {
    let wanted = service.lists().loaded() || service.lists().loading();
    service::forget(w, service);
    if service == Service::Simkl {
        simkl::signed_out();
    }
    // Even with no lists loaded: a page opened from Calendar has read them.
    clear_pages(w, service);
    if !service.connected() {
        service.set_error(w, service.not_connected());
    } else if wanted {
        load(app, w, service, false);
    }
    show_menu(w, true);
    render(app, w);
    if w.global::<AppState>().get_screen() == crate::Screen::Search {
        search::returned(app, w);
    }
    shelf::lists_changed(app, w);
}

/// Settings has anime go somewhere else: My list shows other titles, and an
/// anime's page has Simkl's line or not.
pub(crate) fn anime_switched(w: &AppWindow) {
    discover::blank(w);
    search::invalidate();
    page::outdate();
    page::refresh_open(w);
    crate::prefs::refresh_discover_rows(w, false);
    crate::prefs::refresh_search_sections(w, false);
}

/// Simkl was disconnected for good: what was saved of its lists goes too.
pub(crate) fn forget_simkl(app: &AppRef) {
    simkl::forget_account(app);
}

/// The service whose sign-in in Settings puts `error` right, if that is what
/// it says to do. The page's button goes there.
fn settings_fix(error: &str) -> &'static str {
    // The section is named after both: only the rest says which one it is.
    let rest = error.replace("Settings > Tracking", "");
    if rest != error {
        // "MyAnimeList" isn't AniList, though the button for either of them
        // goes to AniList's.
        let others = rest.replace("MyAnimeList", "");
        if others.contains("AniList") {
            "AniList"
        } else if others != rest {
            "MyAnimeList"
        } else {
            "Simkl"
        }
    } else if error.contains("Settings > Seerr") {
        "Seerr"
    } else {
        ""
    }
}

/// Shows why a title's page couldn't load.
pub(crate) fn show_details_error(st: &AppState, error: &str) {
    st.set_details_error_fix(settings_fix(error).into());
    st.set_details_error(error.into());
}

/// Someone signed in to Simkl.
pub(crate) async fn simkl_signed_in(app: &AppRef) {
    kuragari_core::lists::simkl::signed_in(&app.store).await;
}

/// A note reached Simkl from the queue: what is kept of the lists has it too.
pub(crate) async fn simkl_note_saved(app: &AppRef, catalog: Catalog, id: u64, note: String) {
    kuragari_core::lists::simkl::keep_note(&app.store, catalog, id, note).await;
}

pub fn init(app: &AppRef, w: &AppWindow) {
    if let Ok(Some(saved)) = app.store.get::<filters::Saved>(service::FILTERS_KEY) {
        service::restore(saved);
    }
    show_menu(w, true);
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_go_lists(move || {
            if let Some(w) = app.ui.upgrade() {
                open(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_lists_changed(move || {
            if let Some(w) = app.ui.upgrade() {
                render(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_lists_show_all(move || {
            if let Some(w) = app.ui.upgrade() {
                // The order stays.
                filter_changed(&app, &w, |m| {
                    let show = m.pick("show", "all");
                    let kind = m.pick("type", "all");
                    let from = m.pick("from", "both");
                    show || kind || from
                });
            }
        });
    }
    let follow = |grid: Grid| {
        let app = app.clone();
        move |first, last| {
            if let Some(w) = app.ui.upgrade() {
                posters::view_changed(&app, &w, grid, first, last);
            }
        }
    };
    st.on_lists_have_view(follow(Grid::ListsHave));
    st.on_lists_missing_view(follow(Grid::ListsMissing));
    {
        let app = app.clone();
        st.on_lists_refresh(move || {
            if let Some(w) = app.ui.upgrade() {
                late::asked(About::MyList);
                late::asked(About::Discover);
                for service in services() {
                    if service == Service::AniList {
                        crate::tracking::refresh_anilist(trackers::anilist::Refresh::Discover);
                    }
                    // Discover reloads once the lists have.
                    discover::invalidate(service);
                    load(&app, &w, service, true);
                }
            }
        });
    }
    {
        let app = app.clone();
        st.on_lists_plan(move |id| plan(&app, &id));
    }
    {
        // A title the library lacks opens on a page of its own.
        let app = app.clone();
        st.on_lists_open(move |id| {
            if let Some(w) = app.ui.upgrade() {
                crate::titles::open(&app, &w, &id);
            }
        });
    }
    browse::init(app, w);
    search::init(app, w);
    entry::init(app, w);
}

// ----- Requests ------------------------------------------------------------------------

/// What a Request button needs to know about a title the library lacks, from
/// the lists, Discover, Browse or its page, and how its request stands.
fn want_of(entry: EntryId) -> Option<(Wanted, Request)> {
    let from_list = entry.service().lists().state.lock().ok().and_then(|state| {
        let r = state.as_ref()?.rows.iter().find(|r| r.entry == entry && r.hit.is_none() && !r.unchecked)?;
        Some((Wanted::from(r), r.request))
    });
    from_list.or_else(|| picks::want_of(entry)).or_else(|| crate::calendar::want_of(entry))
}

/// It turned out which title and season `entry` is on Seerr.
pub(crate) fn placed(entry: EntryId, target: &Target) {
    if let Some((_, request)) = want_of(entry) {
        set_want(entry, request, Some(target));
    }
}

/// Updates the request state (and the target, once known) of `entry`
/// everywhere it shows: its list row, its cards and its page.
fn set_want(entry: EntryId, request: Request, target: Option<&Target>) {
    if let Ok(mut state) = entry.service().lists().state.lock()
        && let Some(l) = state.as_mut()
    {
        for r in l.rows.iter_mut().filter(|r| r.entry == entry) {
            r.request = request;
            if let Some(t) = target {
                r.target = t.clone();
            }
        }
    }
    picks::set_want(entry, request, target);
}

fn set_card_status(w: &AppWindow, entry: EntryId, status: &str) {
    let id = entry.card_id();
    let st = w.global::<AppState>();
    for cards in [st.get_lists_missing(), st.get_search_own()] {
        update_rows(&cards, |c| c.id == id.as_str(), |c| c.status = status.into());
    }
    picks::update_cards(w, &id, |c| c.status = status.into());
    if let EntryId::AniList(anilist_id) = entry {
        page::set_status(w, anilist_id, status);
    }
}

/// The titles being looked up on Seerr for a request: one look for each.
static LOOKING: LazyLock<Mutex<HashSet<EntryId>>> = LazyLock::new(Mutex::default);

/// The Request button on a missing card or page (an [`EntryId`]).
pub fn request(app: &AppRef, card_id: &str) {
    let Some(entry) = EntryId::parse(card_id) else { return };
    let Some(w) = app.ui.upgrade() else { return };
    let Some((wanted, request)) = want_of(entry) else { return };
    // On its own page it says what was asked for, where that can be changed.
    let page = crate::lists::page::shown(&w).map(EntryId::AniList) == Some(entry) && w.global::<AppState>().get_screen() == crate::Screen::Details;
    if request != Request::Missing {
        if page && request == Request::Requested {
            match wanted.target {
                Target::Tmdb { media_type: "movie", id, .. } => crate::requests::open_from_page(app, id, "movie", wanted.title, true),
                Target::Tmdb { .. } => crate::requests::open_entry(app, wanted, None, true),
                Target::Search => {}
            }
        }
        return;
    }
    // The season picker names the show itself.
    if matches!(wanted.target, Target::Tmdb { media_type: "tv", .. }) {
        crate::requests::open_entry(app, wanted, None, page);
        return;
    }
    let Some(c) = crate::requests::seerr_client() else {
        app.toast("Connect Seerr in Settings to request titles", true);
        return;
    };
    // The Calendar's titles may be on no list that could say so.
    if !LOOKING.lock().is_ok_and(|mut l| l.insert(entry)) {
        return;
    }
    set_want(entry, Request::Requesting, None);
    set_card_status(&w, entry, "requesting");
    let (app2, app3) = (app.clone(), app.clone());
    let card_id = card_id.to_string();
    let look = async move {
        let found = find_on_seerr(&Sources::of(&app3, c).await, &wanted).await;
        (wanted, found)
    };
    app.spawn(look, move |w, (mut wanted, found)| {
        if let Ok(mut l) = LOOKING.lock() {
            l.remove(&entry);
        }
        // Requested from another screen meanwhile.
        if want_of(entry).is_some_and(|(_, r)| r == Request::Requested) {
            return;
        }
        set_want(entry, Request::Missing, None);
        set_card_status(w, entry, "missing");
        let title = wanted.title.clone();
        match found {
            Ok(Some(found)) => {
                wanted.target = found.target();
                set_want(entry, Request::Missing, Some(&wanted.target));
                // Named as Seerr has it, so a wrong match shows while it
                // can still be undone.
                let name = crate::requests::seerr_name(&found.name, title);
                crate::requests::open_entry(&app2, wanted, Some((name, found.year)), page);
            }
            Ok(None) => {
                crate::requests::not_found(&app2, title);
            }
            Err(e) => {
                log::warn!("seerr: looking up {title}: {e}");
                app2.toast_with_action(
                    crate::requests::request_error_text(&title, &e),
                    crate::app::ToastKind::Error,
                    "Try again",
                    move |app, _| self::request(app, &card_id),
                );
            }
        }
    });
}

/// Mirrors a Seerr request's progress on the cards it was made for.
/// `status`: of a card, "requested" or "missing", or `None` when it stays.
pub fn set_request_state(w: &AppWindow, tmdb_id: i32, media_type: &str, status: impl Fn(EntryId, Of) -> Option<&'static str>) {
    let mut now: Vec<(EntryId, &'static str)> = Vec::new();
    let mut note = |entry: EntryId, target: &Target| {
        if target.is(media_type, tmdb_id)
            && !now.iter().any(|(e, _)| *e == entry)
            && let Some(status) = target.of().and_then(|of| status(entry, of))
        {
            now.push((entry, status));
        }
    };
    for service in Service::ALL {
        if let Ok(state) = service.lists().state.lock()
            && let Some(l) = state.as_ref()
        {
            l.rows.iter().filter(|r| r.hit.is_none()).for_each(|r| note(r.entry, &r.target));
        }
    }
    picks::each_missing(&mut note);
    for &(entry, status) in &now {
        set_want(entry, if status == "requested" { Request::Requested } else { Request::Missing }, None);
    }
    for (entry, status) in now {
        set_card_status(w, entry, status);
    }
}

/// A list title by TMDB id, for request toasts.
pub fn request_title(tmdb_id: i32, media_type: &str) -> Option<String> {
    let is_it = |t: &Target| t.is(media_type, tmdb_id);
    let from_list = |service: Service| {
        let state = service.lists().state.lock().ok()?;
        state.as_ref()?.rows.iter().find(|r| is_it(&r.target)).map(|r| r.title.clone())
    };
    Service::ALL.into_iter().find_map(from_list).or_else(|| picks::title_of(is_it))
}

#[cfg(test)]
mod tests {
    use jellyfin::{Item, ItemKind};

    use super::*;

    #[test]
    fn an_error_names_the_sign_in_that_fixes_it() {
        assert_eq!(settings_fix(ANILIST_NOT_CONNECTED), "AniList");
        assert_eq!(settings_fix(SIMKL_NOT_CONNECTED), "Simkl");
        assert_eq!(settings_fix("Connect MyAnimeList in Settings > Tracking first."), "MyAnimeList");
        assert_eq!(settings_fix("Connect Simkl (Settings > Tracking) or Seerr (Settings > Seerr) to see this page."), "Simkl");
        assert_eq!(settings_fix("Seerr rejected the API key. Reconnect it in Settings > Seerr."), "Seerr");
        assert_eq!(settings_fix("AniList can't be reached. Check that this computer is online."), "");
    }

    #[test]
    fn a_change_shows_in_the_loaded_list() {
        let mut rows = vec![Row { progress: 3, score: Some(70), ..row(Bucket::Watching) }, Row { entry: EntryId::AniList(2), ..row(Bucket::Watching) }];
        let other = rows[1].clone();
        let paused = OnList { bucket: Bucket::Paused, rewatching: false, progress: 5 };
        set_row(&mut rows, EntryId::AniList(1), Some(paused), None);
        assert_eq!((rows[0].bucket, rows[0].progress, rows[0].score), (Bucket::Paused, 5, Some(70)));
        set_row(&mut rows, EntryId::AniList(1), Some(paused), Some(None));
        assert_eq!(rows[0].score, None, "the score was taken off");
        assert_eq!((rows[1].bucket, rows[1].progress), (other.bucket, other.progress));
        // A film has no episodes to count.
        rows[0].kind = Kind::Movie;
        set_row(&mut rows, EntryId::AniList(1), Some(OnList { progress: 9, ..paused }), None);
        assert_eq!(rows[0].progress, 5);
        set_row(&mut rows, EntryId::AniList(1), None, None);
        assert_eq!(rows.iter().map(|r| r.entry).collect::<Vec<_>>(), [EntryId::AniList(2)]);
    }

    pub(super) fn row(bucket: Bucket) -> Row {
        Row {
            entry: EntryId::AniList(1),
            anilist: None,
            simkl: None,
            kind: Kind::Anime,
            bucket,
            rewatching: false,
            title: "Frieren".into(),
            also: Vec::new(),
            year: Some(2023),
            airing: Some("FINISHED".into()),
            movie: false,
            progress: 5,
            episodes: Some(28),
            score: Some(85),
            average: Some(84),
            updated_at: 10,
            season: None,
            cover: None,
            hit: None,
            target: Target::Search,
            request: Request::Missing,
            unchecked: false,
        }
    }

    #[test]
    fn the_menu_has_every_kind() {
        // Only with Simkl does it have them.
        let mut menu = filters::lists_menu(true, false);
        for (key, kind) in [("movie", Kind::Movie), ("show", Kind::Show), ("anime", Kind::Anime)] {
            assert!(menu.pick("type", key));
            assert_eq!(Kind::picked(menu.one("type")), Some(kind));
        }
        assert!(menu.pick("type", "all"));
        assert_eq!(Kind::picked(menu.one("type")), None);
        assert_eq!(Kind::picked(filters::lists_menu(false, false).one("type")), None);
    }

    #[test]
    fn bubbles_show_the_average_and_the_users_own() {
        let both = |s| (bubble("AniList", Some(s)), bubble("Simkl", Some(s)));
        assert_eq!(both(84), ("84".into(), "8.4".into()));
        assert_eq!(both(100), ("100".into(), "10".into()));
        assert_eq!(both(5), ("5".into(), "0.5".into()));
        assert_eq!(both(0), Default::default());
        assert_eq!(bubble("AniList", None), "");
        let mut r = row(Bucket::Completed);
        let missing = missing_card(&r, Look::default());
        assert_eq!((missing.score.as_str(), missing.own_score.as_str(), missing.of_hundred), ("84", "85", true));
        let hit = LibHit { id: "x".into(), kind: "series", poster: None, favourite: false, read: Instant::now() };
        let have = have_card(&r, &hit, Look::default()).to_card();
        assert_eq!((have.score.as_str(), have.own_score.as_str(), have.of_hundred), ("84", "85", true));
        let simkl = missing_card(&Row { entry: EntryId::Simkl(Catalog::Tv, 5), ..r.clone() }, Look::default());
        assert_eq!((simkl.score.as_str(), simkl.own_score.as_str(), simkl.of_hundred), ("8.4", "8.5", false));
        (r.average, r.score) = (None, None);
        let missing = missing_card(&r, Look::default());
        assert_eq!((missing.score.as_str(), missing.own_score.as_str()), ("", ""));
    }

    #[test]
    fn sort_directions() {
        assert_eq!(sort_index("updated", true), (0, false));
        assert_eq!(sort_index("updated", false), (0, true));
        assert_eq!(sort_index("title", false), (1, false));
        assert_eq!(sort_index("title", true), (1, true));
        assert_eq!(sort_index("score", true), (SORT_SCORE, false));
        assert_eq!(sort_index("average", true), (SORT_AVERAGE, false));
        assert_eq!(sort_index("progress", false), (3, true));
        // Every menu order maps to its own index.
        let menu = filters::lists_menu(false, false);
        let keys: Vec<i32> = menu.groups[0].choices.iter().map(|c| sort_index(&c.key, true).0).collect();
        assert_eq!(keys, [0, 1, SORT_SCORE, SORT_AVERAGE, 3]);
    }

    fn item(kind: ItemKind, id: &str, ids: &[(&str, &str)]) -> Item {
        Item {
            id: id.into(),
            kind,
            provider_ids: ids.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_title_page_finds_what_the_library_has() {
        use crate::match_fixes::{Choice, Fixes, Pick, SimklChoice};
        let items = [
            item(ItemKind::Series, "s1", &[("Tvdb", "1000"), ("Tmdb", "5000"), ("AniList", "110")]),
            item(ItemKind::Movie, "m1", &[("Tmdb", "5000")]),
            item(ItemKind::Series, "bare", &[]),
        ];
        let lib = Library { index: LibraryIndex::build(&items, |_| None), mapper: None };
        let ids = |tmdb, anilist, simkl| trackers::Ids { tmdb, anilist, simkl, ..Default::default() };
        let mut fixes = Fixes::default();
        let find = |f: &Fixes, movie, ids: trackers::Ids| lib.find_with(f, movie, &ids, &SeasonAt::default()).map(|h| h.id);
        assert_eq!(find(&fixes, Some(false), ids(Some(5000), None, None)).as_deref(), Some("s1"));
        assert_eq!(find(&fixes, Some(true), ids(Some(5000), None, None)).as_deref(), Some("m1"));
        // A special shares its show's TMDB id, and isn't there with it.
        assert_eq!(find(&fixes, None, ids(Some(5000), None, None)), None);
        assert_eq!(find(&fixes, None, ids(None, Some(110), None)).as_deref(), Some("s1"));

        // Corrected by hand: "bare" is AniList's 7 and Simkl's 8, and "s1"
        // isn't 110.
        let pick = |id| Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None });
        fixes.set_anilist("bare", 1, Some(pick(7)), None);
        fixes.set_simkl("bare", 1, Some(SimklChoice { choice: pick(8), seasonal: false }));
        fixes.set_anilist("s1", 1, Some(Choice::Skip), Some(110));
        assert_eq!(find(&fixes, Some(false), ids(None, Some(7), None)).as_deref(), Some("bare"));
        assert_eq!(find(&fixes, Some(false), ids(None, None, Some(8))).as_deref(), Some("bare"));
        assert_eq!(find(&fixes, Some(false), ids(Some(5000), Some(110), None)), None);
    }

}
