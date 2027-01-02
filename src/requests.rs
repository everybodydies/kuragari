//! Seerr: sign-in from Settings, search results and requests.
//!
//! What to show and to ask for is `kuragari_core::requests`'s work; this
//! wires it to the window, the toasts, the store and the keychain.
//!
//! The connection itself is `kuragari_core::seerr_link`'s. Every network call
//! runs on tokio through [`App::spawn`]. Generation counters drop answers that
//! arrive after the user moved on (a newer search, or another connection).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering};

use kuragari_core::certificates::Unsent;
use kuragari_core::again::{Again, Passes, said};
use kuragari_core::lists::{EntryId, Sources, Target, Wanted, Wish, page_on_seerr, plain_name};
use kuragari_core::next_season::{self, Next};
use kuragari_core::request_list::{Action, Key};
use kuragari_core::request_window::{self, WindowRow};
use kuragari_core::requests::{
    Held, MIN_QUERY_CHARS, POSTER_WIDTH, Qualities, QualityFor, REQUESTED, Request, SearchRow, hidden_note,
    instead_note, load_error_text, media_type_str, quality_options, search_rows, season_rows_for, status_of,
};
pub use kuragari_core::requests::{problem, request_error_text, seerr_name, still_sending};
use kuragari_core::seerr_link::{self, Host, Link, News, State};
use seerr::{Error, MediaType, Quality, User};
use slint::{ComponentHandle, Image, Model, SharedString};
use store::secrets::Secrets;
use tokio::runtime::Handle;

use crate::again::{self, Part};
use crate::app::{App, AppRef, model, update_rows};
use crate::everywhere::Seasons;
use crate::{AppState, AppWindow, Opt, Screen, SeerrResult, SeerrSeason, ServiceStatus};

/// The connection to Seerr.
static LINK: Link = Link::new();
/// Bumped by every search.
static SEARCH_GEN: AtomicU64 = AtomicU64::new(0);
/// The show or movie the request sheet is open for.
static SHEET: Mutex<Option<Sheet>> = Mutex::new(None);
/// Bumped whenever the request sheet opens or closes.
static SHEET_GEN: AtomicU64 = AtomicU64::new(0);
/// The quality profiles last loaded, for movies and shows, so the sheet
/// opens with them. Forgotten when the connection changes.
static QUALITIES: Mutex<Qualities> = Mutex::new(Qualities::new());

/// A title whose request sheet waits for the open one to close.
struct Waiting {
    tmdb_id: i32,
    media_type: &'static str,
    title: String,
    from: Origin,
}

/// Where a request sheet is opened from.
#[derive(Clone, Default)]
struct Origin {
    /// The entry of AniList's or Simkl's.
    entry: Option<Wanted>,
    /// A movie that is there or asked for: the sheet lists its requests.
    manages: bool,
    /// From a title's own page: a movie's sheet opens with nothing to pick in
    /// it too.
    page: bool,
    /// The season that was clicked, the only one ticked.
    season: Option<u32>,
    /// As the card says it, if that is the title's own.
    year: Option<i32>,
}

impl Origin {
    /// From a cover the sheet shows it, whole name and year with it: two titles
    /// can share a name. The title's own page says all that already.
    fn shows_cover(&self) -> bool {
        !self.page && !self.manages
    }

    /// The year the sheet says, or "".
    fn year(&self) -> String {
        self.year.filter(|_| self.shows_cover()).map(|y| y.to_string()).unwrap_or_default()
    }
}

/// The year in a card's line: "2025 · Movie", "Movie · 2025".
pub fn year_of(line: &str) -> Option<i32> {
    line.split(" · ").find(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())).and_then(|y| y.parse().ok())
}

/// My list looks titles up first, so a second one can be ready while the first
/// is still being answered.
static WAITING: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());
/// Requests made but not in Seerr yet. An offer in it is an Undo toast's
/// generation.
static HELD: Mutex<Held> = Mutex::new(Held::new());

/// Looks something up in the requests Seerr doesn't have yet.
pub fn with_held<R>(f: impl FnOnce(&Held) -> R) -> R {
    f(&held_requests())
}

/// Usable even if a holder of the lock panicked.
fn held_requests() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `None` when the title has no held request, else whether it is being sent.
fn held(tmdb_id: i32, media_type: &str) -> Option<bool> {
    held_requests().sending(tmdb_id, media_type)
}

/// Sends a held request that isn't being sent yet now: marks it as
/// sending, then ends its Undo toast if that is still up (other toasts
/// stay). Marked first, so a quick `send` clearing it isn't undone.
fn send_held_now(app: &AppRef, tmdb_id: i32, media_type: &'static str) {
    let offer = held_requests().send_now(tmdb_id, media_type);
    if let Some(generation) = offer.filter(|g| *g > 0) {
        app.dismiss_toast(generation);
    }
}

/// As [`just_requested`], by the ids My list uses.
pub fn is_held(tmdb_id: i32, media_type: &str) -> bool {
    held_requests().shows_requested(tmdb_id, media_type)
}

/// Whether what a list has as `target` is in such a request.
pub fn is_asked(target: &Target) -> bool {
    held_requests().asks_for(target)
}

/// Requested here, though Seerr may not know it yet.
pub fn just_requested(tmdb_id: u64, media_type: MediaType) -> bool {
    held_requests().has(tmdb_id, media_type)
}

#[derive(Clone)]
struct Sheet {
    generation: u64,
    tmdb_id: i32,
    quality: QualityFor,
    title: String,
    from: Origin,
    /// Which season of the show its entry is.
    wish: Option<Wish>,
}

impl Sheet {
    fn new(generation: u64, tmdb_id: i32, media_type: MediaType, title: String, from: Origin) -> Self {
        let quality = QualityFor { media_type, anime: false, in_sonarr: false, failed: false };
        Sheet { generation, tmdb_id, quality, title, from, wish: None }
    }

    fn media_type(&self) -> MediaType {
        self.quality.media_type
    }
}

/// The connected Seerr client, for the details page.
pub fn seerr_client() -> Option<seerr::Client> {
    LINK.client()
}

/// How many of `requests` wait for an answer from the connected account:
/// "1 waiting", empty for none.
pub fn waiting_label(requests: &[seerr::MediaRequest]) -> String {
    let user = LINK.signed_in().and_then(|(_, user)| user);
    request_window::waiting_label(request_window::waiting(requests, user.as_ref()))
}

/// Whether the connected account may request such titles, as far as is known.
pub fn may_request(movie: bool) -> bool {
    let may = |u: User| if movie { u.can_request_movies() } else { u.can_request_tv() };
    LINK.signed_in().and_then(|(_, user)| user).is_none_or(may)
}

/// Whether the connected account answers other people's requests.
pub fn answers_requests() -> bool {
    LINK.signed_in().and_then(|(_, user)| user).is_some_and(|u| u.can_manage_requests())
}

/// Opens the title of the page `id` on Seerr in the browser, or Seerr's
/// search for its name.
fn open_on_seerr(app: &AppRef, id: String) {
    let Some(w) = app.ui.upgrade() else { return };
    let (Some(c), Some(want)) = (seerr_client(), crate::lists::anime_wanted(&id).or_else(|| crate::titles::wanted(&id))) else { return };
    w.global::<AppState>().set_seerr_opening(id.as_str().into());
    let (app2, app3) = (app.clone(), app.clone());
    let page = async move { page_on_seerr(&Sources::of(&app3, c).await, &want).await };
    app.spawn(page, move |w, url| {
        let st = w.global::<AppState>();
        // Another page that opened since has cleared it.
        if st.get_seerr_opening() != id {
            return;
        }
        st.set_seerr_opening("".into());
        if st.get_screen() == Screen::Details {
            crate::open_url(&app2, &url);
        }
    });
}

/// Registers the Settings and request callbacks and restores a saved Seerr
/// connection.
pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_open_on_seerr(move |id| open_on_seerr(&app, id.to_string()));
    }
    {
        let app = app.clone();
        st.on_seerr_connect(move |url, key| seerr_link::connect(&app, &url, key.to_string()));
    }
    {
        let app = app.clone();
        st.on_seerr_disconnect(move || disconnect(&app));
    }
    {
        let app = app.clone();
        st.on_request(move |tmdb_id, media_type| request(&app, tmdb_id, media_type.to_string()));
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_toggle(move |number| {
            sheet_update(&app, |s| s.requestable && s.number == number, |s| s.selected = !s.selected)
        });
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_select_all(move |all| sheet_update(&app, |s| s.requestable, |s| s.selected = all));
    }
    {
        let app = app.clone();
        st.on_search_show_hidden(move |open| show_hidden(&app, open));
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_submit(move || sheet_submit(&app));
    }
    {
        let app = app.clone();
        // The user closes it: even while a request runs (it carries on,
        // and its result arrives as a toast).
        st.on_seerr_sheet_close(move || {
            if let Some(w) = app.ui.upgrade() {
                close_sheet(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_act(move |id, action| sheet_act(&app, id, &action));
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_retry(move || retry_sheet(&app));
    }
    {
        let app = app.clone();
        st.on_seerr_sheet_search(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()) else { return };
            close_sheet(&app, &w);
            crate::library::search_for(&app, &w, &sheet.title);
        });
    }
    // Already in the first picture of the window.
    let saved = State::saved(&app.store);
    show_link(w, &saved);
    show_address(w, &saved);
    seerr_link::start(app);
}

// ----- Settings ------------------------------------------------------------

impl Host for App {
    fn rt(&self) -> &Handle {
        &self.rt
    }

    fn store(&self) -> &store::Store {
        &self.store
    }

    fn secrets(&self) -> store::Result<Secrets> {
        store::secrets::current()
    }

    fn seerr_link(&self) -> &Link {
        &LINK
    }

    fn seerr_changed(self: &Arc<Self>, now: State, news: News) {
        if news == News::Other {
            crate::calendar::forget();
            *qualities() = Qualities::new();
        }
        if now.away {
            crate::internet::look(self);
        }
        let app = self.clone();
        self.on_ui(move |w| {
            show_link(w, &now);
            crate::certificates::show(&app, w);
            if let Some(server) = &now.refused {
                let st = w.global::<AppState>();
                let (url, key) = (st.get_seerr_url(), st.get_seerr_api_key());
                let again = move |app: &AppRef, _: &AppWindow| seerr_link::connect(app, &url, key.to_string());
                crate::certificates::ask(&app, w, server, Unsent::ApiKey, again, |_, _| {});
            }
            match news {
                News::Looks => {}
                News::Other => {
                    // Until then what was typed stays, to be corrected.
                    if now.connected {
                        show_address(w, &now);
                    }
                    set_enabled(&app, w, now.connected);
                    next_season::clear(&app);
                    next_season::look_at_waiting(&app);
                }
                News::Back => {
                    again::hurry();
                    next_season::look_at_waiting(&app);
                }
            }
        });
    }

    fn seerr_trouble(self: &Arc<Self>, message: String) {
        self.toast(message, true);
    }
}

fn show_link(w: &AppWindow, now: &State) {
    let st = w.global::<AppState>();
    st.set_seerr(ServiceStatus { connected: now.connected, busy: now.busy, label: now.label.as_str().into() });
    st.set_seerr_away(now.away);
}

fn show_address(w: &AppWindow, now: &State) {
    let st = w.global::<AppState>();
    st.set_seerr_url(now.address.as_str().into());
    st.set_seerr_api_key("".into());
}

/// Turns Seerr on or off for search and Home. Off also clears any Seerr
/// results and Home's Seerr rows; on loads those rows.
fn set_enabled(app: &AppRef, w: &AppWindow, enabled: bool) {
    let st = w.global::<AppState>();
    st.set_seerr_enabled(enabled);
    crate::lists::seerr_changed(w);
    crate::titles::expire();
    crate::titles::refresh_requests(w);
    crate::prefs::home_sources_changed(w);
    crate::request_list::connection_changed(app, w, enabled);
    if enabled {
        crate::discover::load(app, w, true);
        // Ready by the first movie request, which needs to know whether
        // there is a quality to ask for. 0 is no sheet's number.
        if let Some(c) = seerr_client() {
            load_qualities(app, c, 0, MediaType::Movie);
        }
    } else {
        *found() = Found::default();
        st.set_search_seerr(model(Vec::new()));
        st.set_search_hidden_note("".into());
        st.set_search_seerr_note("".into());
        // A search still running is ignored when it answers.
        st.set_search_seerr_busy(false);
        crate::discover::clear(w);
    }
    crate::person::follow_settings(app, w);
}

fn disconnect(app: &AppRef) {
    SEARCH_GEN.fetch_add(1, Ordering::SeqCst);
    seerr_link::disconnect(app);
    // A request whose Undo is still up isn't sent (`send` sees there is no
    // connection, and puts its cards back).
    let offers = held_requests().offers();
    for generation in offers {
        app.dismiss_toast(generation);
    }
    if let Some(w) = app.ui.upgrade() {
        if let Ok(mut q) = WAITING.lock() {
            q.clear();
        }
        // Even with a season request in flight: its answer is ignored now.
        close_sheet(app, &w);
        w.global::<AppState>().set_seerr_api_key("".into());
    }
}

/// The window is in front again, or the connection is another one: a Seerr
/// that was away may be back.
pub fn look_again() {
    LINK.look_again();
}

// ----- Search --------------------------------------------------------------

/// Whether Search asks Seerr too: connected, and not turned off in Settings.
pub fn in_search(w: &AppWindow) -> bool {
    w.global::<AppState>().get_seerr_enabled() && crate::prefs::get().seerr_in_search
}

/// Called on the UI thread (already debounced) when the search text
/// changes. Fills `AppState.search-seerr`.
pub fn search(app: &AppRef, query: String) {
    let generation = SEARCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(w) = app.ui.upgrade() else { return };
    let st = w.global::<AppState>();
    let query = query.trim().to_string();
    let scope = crate::library::search_scope();
    let c = match seerr_client() {
        Some(c) if in_search(&w) && scope.requests && query.chars().count() >= MIN_QUERY_CHARS => c,
        _ => {
            *found() = Found::default();
            st.set_search_seerr(model(Vec::new()));
            st.set_search_hidden_note("".into());
            st.set_search_seerr_note("".into());
            crate::lists::search_beside_changed(app, &w);
            st.set_search_seerr_error("".into());
            st.set_search_seerr_busy(false);
            return;
        }
    };
    if !again::begin(app, Part::SeerrSearch) {
        st.set_search_seerr_busy(true);
    }
    let app2 = app.clone();
    let q = query.clone();
    let jf = app.jf();
    let ask = async move {
        let library = async { crate::lists::library_for_search(jf?).await };
        tokio::join!(kuragari_core::requests::search(&c, &q), library)
    };
    app.spawn(ask, move |w, (result, library)| {
        let st = w.global::<AppState>();
        if SEARCH_GEN.load(Ordering::SeqCst) != generation || st.get_search_text().trim() != query {
            return;
        }
        st.set_search_seerr_busy(false);
        let (missed, q) = (result.as_ref().err().and_then(Passes::again), query.clone());
        again::settle(&app2, Part::SeerrSearch, missed, move |app, _| {
            if SEARCH_GEN.load(Ordering::SeqCst) == generation {
                search(app, q.clone());
            }
        });
        let (results, instead) = match result {
            Ok(answer) => {
                st.set_search_seerr_error("".into());
                answer
            }
            Err(e) => {
                // Shown in place of the Request results, with Try again.
                log::warn!("seerr search {query:?}: {e}");
                let message = format!("Couldn't search Seerr: {}.", problem(&e));
                st.set_search_seerr_error(said(&message, missed).into());
                (Vec::new(), None)
            }
        };
        let rows = with_held(|held| search_rows(&results, scope.movies, scope.shows, library.as_ref(), held));
        let note = instead.filter(|_| !rows.is_empty()).map(|name| instead_note(&query, &name)).unwrap_or_default();
        st.set_search_seerr_note(note.into());
        {
            let mut found = found();
            // The same search again stays as it was.
            found.open &= found.query == query;
            (found.query, found.rows) = (query, rows);
        }
        show_results(&app2, w, true);
    });
}

/// What Seerr found, with the titles that are under "On your lists".
#[derive(Default)]
struct Found {
    query: String,
    rows: Vec<SearchRow>,
    /// The titles hidden for being in the library are shown.
    open: bool,
}

static FOUND: Mutex<Found> = Mutex::new(Found { query: String::new(), rows: Vec::new(), open: false });

fn found() -> std::sync::MutexGuard<'static, Found> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shows or hides the titles that are in the library.
fn show_hidden(app: &AppRef, open: bool) {
    let Some(w) = app.ui.upgrade() else { return };
    found().open = open;
    show_results(app, &w, false);
}

/// Shows them, but for the titles under "On your lists", which have their
/// Request button there, and those in a section above this one. The ones the
/// library's results have too are only counted, until asked for; then they
/// come first, right under their line. Not `fresh`: that row changed, and the
/// cards that stay are as they were.
pub fn show_results(app: &AppRef, w: &AppWindow, fresh: bool) {
    let st = w.global::<AppState>();
    let before: Vec<SeerrResult> = if fresh { Vec::new() } else { st.get_search_seerr().iter().collect() };
    let in_library: Vec<SharedString> = st.get_search_library().iter().map(|c| c.id).collect();
    let mut posters = Vec::new();
    let found = found();
    let here = found.rows.iter().filter(|r| !crate::lists::on_shelf(w, r) && !crate::lists::in_services(r));
    let (hidden, listed): (Vec<_>, Vec<_>) = here.partition(|r| r.is_hidden(&in_library));
    let revealed = if found.open { hidden.as_slice() } else { &[] };
    let mut shown = Vec::new();
    for r in revealed.iter().chain(&listed) {
        if let Some(there) = before.iter().find(|b| b.tmdb_id == r.tmdb_id && b.media_type == r.media_type) {
            shown.push(there.clone());
            continue;
        }
        let mut card = to_result(r);
        // Asked for since, from its card on the list.
        if is_held(r.tmdb_id, r.media_type) {
            (card.status, card.status_label) = (REQUESTED.0.into(), REQUESTED.1.into());
        }
        shown.push(card);
        posters.extend(r.poster_url.clone().map(|url| (r.tmdb_id, r.media_type, url)));
    }
    st.set_search_hidden_note(hidden_note(hidden.len(), found.open).into());
    st.set_search_hidden_shown(found.open);
    drop(found);
    let same = shown.len() == before.len() && shown.iter().zip(&before).all(|(a, b)| a.tmdb_id == b.tmdb_id && a.media_type == b.media_type);
    if fresh || !same {
        st.set_search_seerr(model(shown));
        crate::lists::search_beside_changed(app, w);
    }
    let generation = SEARCH_GEN.load(Ordering::SeqCst);
    for (id, media_type, url) in posters {
        load_poster(app, generation, id, media_type, url);
    }
}

fn load_poster(app: &AppRef, generation: u64, tmdb_id: i32, media_type: &'static str, url: String) {
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        if SEARCH_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let Some(w) = ui.upgrade() else { return };
        let rows = w.global::<AppState>().get_search_seerr();
        update_rows(
            &rows,
            |r| r.tmdb_id == tmdb_id && r.media_type == media_type,
            |r| {
                r.poster = img.clone();
                r.has_poster = true;
            },
        );
    });
}

/// The Slint row of a search result, still without its poster.
fn to_result(r: &SearchRow) -> SeerrResult {
    SeerrResult {
        tmdb_id: r.tmdb_id,
        media_type: r.media_type.into(),
        title: r.title.as_str().into(),
        year: r.year.as_str().into(),
        overview: r.overview.as_str().into(),
        poster: Default::default(),
        has_poster: false,
        status: r.status.into(),
        status_label: r.status_label.into(),
    }
}

// ----- Requests ------------------------------------------------------------

/// A request for this title was answered, sent again or deleted: asks Seerr
/// where the title stands now, and shows that everywhere.
pub fn title_changed(app: &AppRef, media_type: MediaType, tmdb_id: u64) {
    crate::calendar::forget();
    let (Some(c), Ok(id)) = (seerr_client(), i32::try_from(tmdb_id)) else { return };
    let conn = LINK.generation();
    let library = app.jf();
    let ask = async move {
        match media_type {
            MediaType::Movie => c.movie_details(tmdb_id).await.map(|d| (d.status, d.requested, Vec::new())),
            MediaType::Tv => crate::lists::tv_with_library(&c, tmdb_id, library, None).await.map(|d| (d.status, d.requested, d.seasons)),
        }
    };
    let app2 = app.clone();
    app.spawn(ask, move |w, result| {
        // Its cards show a newer request than Seerr has.
        if LINK.generation() != conn || just_requested(tmdb_id, media_type) {
            return;
        }
        match result {
            Ok((status, requested, seasons)) => {
                let (code, label) = status_of(status, requested);
                crate::everywhere::requested(w, id, media_type_str(media_type), code, label, &Seasons::All(&seasons));
                match media_type {
                    MediaType::Tv => crate::extras::refresh_missing_seasons(&app2, id),
                    MediaType::Movie => crate::extras::refresh_movie_requests(&app2, id),
                }
            }
            Err(e) => log::info!("seerr status of {tmdb_id}: {e}"),
        }
    });
}

/// For [`season_rows`]: no season is ticked at first.
const NONE_TICKED: u8 = 3;
const NO_SEASONS: &str = "Seerr has no seasons of this series yet.";

/// How long quitting waits for a request whose Undo offer it ended.
const QUIT_SEND: std::time::Duration = std::time::Duration::from_secs(8);

/// The Request button on a search result.
fn request(app: &AppRef, tmdb_id: i32, media_type: String) {
    let Some(w) = app.ui.upgrade() else { return };
    let rows = w.global::<AppState>().get_search_seerr();
    let Some(row) = rows
        .iter()
        .find(|r| r.tmdb_id == tmdb_id && r.media_type == media_type.as_str())
    else {
        return;
    };
    let cover = row.has_poster.then(|| row.poster.clone());
    open_request(app, tmdb_id, &media_type, row.title.to_string(), row.year.parse().ok(), cover);
}

/// Requests a title by TMDB id through the request sheet: a show's seasons
/// and quality, a movie's quality. A movie goes at once when Settings says
/// not to ask or there is only one quality. Also used by the details page (collection films, missing seasons) and
/// Home's Seerr rows. `year` and `cover`: the title's, as far as they are known.
pub fn open_request(app: &AppRef, tmdb_id: i32, media_type: &str, title: String, year: Option<i32>, cover: Option<Image>) {
    open_for(app, tmdb_id, media_type, title, Origin { year, ..Origin::default() }, cover);
}

/// The same from the title's own page. `asked`: it was requested, and the
/// sheet lists its requests.
pub fn open_from_page(app: &AppRef, tmdb_id: i32, media_type: &str, title: String, asked: bool) {
    open_for(app, tmdb_id, media_type, title, Origin { manages: asked, page: true, ..Origin::default() }, None);
}

/// The same for a season of the show on the page.
pub fn open_season(app: &AppRef, tmdb_id: i32, title: String, season: u32) {
    open_for(app, tmdb_id, "tv", title, Origin { page: true, season: Some(season), ..Origin::default() }, None);
}

/// The same window for a title in the library, for the requests there are.
pub fn open_library_title(app: &AppRef, tmdb_id: i32, media_type: &str, title: String) {
    open_for(app, tmdb_id, media_type, title, Origin { manages: true, ..Origin::default() }, None);
}

/// The same for an entry of AniList's or Simkl's whose title Seerr has: the
/// sheet is about its season. `found`: its name and year on Seerr, so a wrong match shows. `page`:
/// it was opened from the title's own page.
pub fn open_entry(app: &AppRef, entry: Wanted, found: Option<(String, Option<i32>)>, page: bool) {
    if let Target::Tmdb { media_type, id, .. } = entry.target {
        let (title, year) = found.unwrap_or_else(|| (entry.title.clone(), None));
        open_for(app, id, media_type, title, Origin { entry: Some(entry), page, year, ..Origin::default() }, None);
    }
}

/// `cover`: loads from Seerr without it.
fn open_for(app: &AppRef, tmdb_id: i32, media_type: &str, title: String, from: Origin, cover: Option<Image>) {
    let Some(w) = app.ui.upgrade() else { return };
    let Some(c) = seerr_client() else {
        app.toast("Connect Seerr in Settings to request titles", true);
        return;
    };
    let title = if title.is_empty() {
        crate::extras::request_title(&w, tmdb_id, media_type)
            .or_else(|| crate::lists::request_title(tmdb_id, media_type))
            .or_else(|| crate::discover::title_of(&w, tmdb_id, media_type))
            .unwrap_or_default()
    } else {
        title
    };
    let manages = from.manages;
    // A title's own page always shows the sheet first, whatever Settings says.
    let asks_first = from.page || asks_quality();
    // One sheet at a time: the title the user is reading isn't swapped.
    let asks = match media_type {
        "tv" => Some("tv"),
        "movie" if manages || !is_held(tmdb_id, "movie") && asks_first => Some("movie"),
        _ => None,
    };
    let open = SHEET.lock().ok().and_then(|s| s.as_ref().map(|s| (s.tmdb_id, media_type_str(s.media_type()))));
    if let (Some(kind), Some(open)) = (asks, open) {
        if open == (tmdb_id, kind) {
            // Two seasons on AniList can be one show here.
            return;
        }
        if let Ok(mut waiting) = WAITING.lock()
            && !waiting.iter().any(|w| w.tmdb_id == tmdb_id && w.media_type == kind)
        {
            waiting.push_back(Waiting { tmdb_id, media_type: kind, title, from });
        }
        return;
    }
    match media_type {
        "movie" if manages => {
            // One that is still held goes out now, and the sheet waits for it
            // (see `sent`).
            if held(tmdb_id, "movie") == Some(false) {
                send_held_now(app, tmdb_id, "movie");
            }
            open_movie_requests(app, &w, c, tmdb_id, title, from);
        }
        // Asked for already, from a card that didn't know.
        "movie" if is_held(tmdb_id, "movie") => crate::everywhere::requested(&w, tmdb_id, "movie", REQUESTED.0, REQUESTED.1, &Seasons::All(&[])),
        "movie" if asks_first => open_movie_sheet(app, &w, c, tmdb_id, title, from, cover),
        "movie" => {
            if crate::prefs::get().request_ask_quality {
                // Not asked because there was nothing to choose: look
                // again, for the next one. 0 is no sheet's number.
                load_qualities(app, c.clone(), 0, MediaType::Movie);
            }
            hold_request(app, &w, Asked::new(&w, &c, tmdb_id, title, None, None, from.entry.as_ref()));
        }
        "tv" => {
            // More seasons of a show whose request is still held: that one
            // goes out now, and the sheet waits for it (see `send`).
            if held(tmdb_id, "tv") == Some(false) {
                send_held_now(app, tmdb_id, "tv");
            }
            open_sheet(app, &w, c, tmdb_id, title, from, cover);
        }
        other => log::warn!("seerr: unknown media type {other:?}"),
    }
}

/// Requests one season, as its question said (`crate::next_season`).
pub fn request_season(app: &AppRef, w: &AppWindow, next: Next) {
    let Some(c) = seerr_client() else {
        next_season::later(&**app, &next);
        return;
    };
    // Another request for the show is on its way. The sheet waits for that,
    // and then shows what is left to ask for.
    if held(next.tmdb_id, "tv").is_some() {
        if next.asks {
            next_season::not_sent(&**app, next.tmdb_id, &[next.season]);
            open_for(app, next.tmdb_id, "tv", next.show, Origin::default(), None);
        } else {
            next_season::later(&**app, &next);
        }
        return;
    }
    let title = next.title();
    hold_request(app, w, Asked::new(w, &c, next.tmdb_id, title, Some(vec![next.season]), None, None));
}

/// Says Seerr doesn't have `title`, and offers to look for it in Search,
/// where the name can be changed (unless Settings keeps Seerr out of Search).
pub fn not_found(app: &AppRef, title: String) {
    let message = format!("Couldn't find {title} on Seerr");
    if !crate::prefs::get().seerr_in_search {
        app.toast(message, true);
        return;
    }
    app.toast_with_action(
        message,
        crate::app::ToastKind::Error,
        "Search",
        // A season isn't there by its own name.
        move |app, w| crate::library::search_for(app, w, &plain_name(&title).unwrap_or_else(|| title.clone())),
    );
}

/// A request from the click until Seerr has it.
#[derive(Clone)]
struct Asked {
    req: Request,
    /// The search row's status and label before it, to go back to.
    prev: (String, String),
    /// The entry it was made from.
    entry: Option<EntryId>,
}

impl Asked {
    /// `seasons`: `None` for a movie.
    fn new(w: &AppWindow, c: &seerr::Client, tmdb_id: i32, title: String, seasons: Option<Vec<u32>>, quality: Option<Quality>, entry: Option<&Wanted>) -> Self {
        let req = Request { base: c.base_url().to_string(), tmdb_id, title, seasons, quality };
        let rows = w.global::<AppState>().get_search_seerr();
        let prev = rows
            .iter()
            .find(|r| r.tmdb_id == req.tmdb_id && r.media_type == req.media_type())
            .map(|r| (r.status.to_string(), r.status_label.to_string()))
            .unwrap_or_else(|| ("none".into(), String::new()));
        Asked { req, prev, entry: entry.and_then(|e| e.entry) }
    }

    fn show_requested(&self, w: &AppWindow) {
        self.show(w, REQUESTED.0, REQUESTED.1, false);
    }

    fn show_before(&self, w: &AppWindow) {
        self.show(w, &self.prev.0, &self.prev.1, true);
    }

    fn show(&self, w: &AppWindow, status: &str, label: &str, undone: bool) {
        let seasons = Seasons::These { seasons: self.req.seasons.as_deref().unwrap_or_default(), from: self.entry, undone };
        crate::everywhere::requested(w, self.req.tmdb_id, self.req.media_type(), status, label, &seasons);
    }
}

/// Shows the title as requested and offers Undo. Seerr only gets the
/// request once the offer ends (an admin's request is approved at once and
/// goes straight to Radarr or Sonarr, where Undo couldn't reach it).
fn hold_request(app: &AppRef, w: &AppWindow, asked: Asked) {
    let req = &asked.req;
    let (tmdb_id, media_type) = (req.tmdb_id, req.media_type());
    held_requests().hold(req, false);
    asked.show_requested(w);
    let undo = asked.clone();
    let generation = app.toast_undo_beside(
        match req.quality.and_then(|q| quality_name(media_type, q)) {
            Some(quality) => format!("Requested {} in {quality}", req.title),
            None => format!("Requested {}", req.title),
        },
        crate::app::UNDO_WINDOW,
        move |app, w| {
            held_requests().release(tmdb_id, media_type);
            undo.show_before(w);
            next_season::sent(app, tmdb_id, undo.req.seasons.as_deref().unwrap_or_default());
            next_season::look_at_waiting(app);
            app.toast_info(format!("{} won't be requested", undo.req.title));
        },
        // Off the UI thread, or on it at quit: blocks until it's sent, so
        // quitting doesn't lose it.
        move |app| app.rt.block_on(send(app, asked)),
    );
    held_requests().set_offer(tmdb_id, media_type, generation);
}

/// Sends a request to Seerr. If it fails the cards go back, and a toast says
/// why.
async fn send(app: &AppRef, asked: Asked) {
    let req = &asked.req;
    held_requests().hold(req, true);
    // The connection as it is now: Seerr may have been disconnected, or
    // its key changed, since the click.
    let result = match seerr_client().filter(|c| c.base_url() == req.base) {
        Some(c) => {
            let answer = if app.quitting() {
                tokio::time::timeout(QUIT_SEND, req.send(&c))
                    .await
                    .unwrap_or_else(|_| Err(Error::Network("no answer before quitting".into())))
            } else {
                req.send(&c).await
            };
            Some(answer)
        }
        None => None,
    };
    if let Some(Err(e)) = &result {
        log::warn!("seerr request for {}: {e}", req.title);
    }
    held_requests().release(req.tmdb_id, req.media_type());
    let app2 = app.clone();
    app.on_ui(move |w| sent(&app2, w, asked, result));
}

/// Seerr answered a request (`None`: it is no longer connected): the
/// cards, toast and open picker follow.
fn sent(app: &AppRef, w: &AppWindow, asked: Asked, result: Option<Result<(), Error>>) {
    let req = &asked.req;
    let seasons = req.seasons.as_deref().unwrap_or_default();
    if matches!(result, Some(Ok(()) | Err(Error::AlreadyRequested(_) | Error::NothingToRequest(_)))) {
        next_season::sent(app, req.tmdb_id, seasons);
    } else {
        next_season::not_sent(&**app, req.tmdb_id, seasons);
    }
    // One of this show may have waited for it.
    next_season::look_at_waiting(app);
    match result {
        None => {
            asked.show_before(w);
            app.toast_info(format!("{} wasn't requested: Seerr isn't connected", req.title));
        }
        Some(Ok(())) => {
            asked.show_requested(w);
            crate::calendar::changed();
            crate::request_list::changed(app, w);
        }
        Some(Err(e @ (Error::AlreadyRequested(_) | Error::NothingToRequest(_)))) => {
            asked.show_requested(w);
            crate::calendar::changed();
            app.toast_info(request_error_text(&req.title, &e));
        }
        Some(Err(e)) if e.is_unknown_title() => {
            asked.show_before(w);
            not_found(app, req.title.clone());
        }
        // Trying again can't help.
        Some(Err(e)) if e.is_blocklisted() => {
            asked.show_before(w);
            app.toast(request_error_text(&req.title, &e), true);
        }
        Some(Err(e)) => {
            asked.show_before(w);
            let again = asked.clone();
            app.toast_with_action(
                request_error_text(&req.title, &e),
                crate::app::ToastKind::Error,
                "Try again",
                move |app, w| {
                    if held(again.req.tmdb_id, again.req.media_type()).is_some() {
                        // The same film can only be the same request.
                        if again.req.seasons.is_some() {
                            app.toast(still_sending(&again.req.title), true);
                        }
                        return;
                    }
                    send_in_background(app, w, again.clone());
                },
            );
        }
    }
    if req.media_type() == "tv" {
        crate::extras::refresh_missing_seasons(app, req.tmdb_id);
        // That show's picker was opened again meanwhile: its seasons
        // have changed.
        let sheet = SHEET.lock().ok().and_then(|s| s.clone());
        if let Some(sheet) = sheet.filter(|s| s.media_type() == MediaType::Tv && s.tmdb_id == req.tmdb_id)
            && let Some(c) = seerr_client()
        {
            open_sheet(app, w, c, sheet.tmdb_id, sheet.title, sheet.from, None);
        }
    } else {
        // The sheet for its requests waited for this one.
        let sheet = SHEET.lock().ok().and_then(|s| s.clone());
        if let Some(sheet) = sheet.filter(|s| s.from.manages && s.media_type() == MediaType::Movie && s.tmdb_id == req.tmdb_id)
            && let Some(c) = seerr_client()
        {
            open_movie_requests(app, w, c, sheet.tmdb_id, sheet.title, sheet.from);
        }
    }
}

/// Sends a request now, with no Undo.
fn send_in_background(app: &AppRef, w: &AppWindow, asked: Asked) {
    // Marked before the task starts, so a second click can't send it too.
    held_requests().hold(&asked.req, true);
    asked.show_requested(w);
    let app2 = app.clone();
    app.keep_until_exit(app.rt.spawn_blocking(move || app2.rt.block_on(send(&app2, asked))));
}

// ----- Request sheet -------------------------------------------------------

/// Whether a movie request asks for the quality first. Not when Seerr is
/// known to have only one.
fn asks_quality() -> bool {
    crate::prefs::get().request_ask_quality && qualities().movie_has_choice()
}

/// Usable even if a holder of the lock panicked.
fn qualities() -> MutexGuard<'static, Qualities> {
    QUALITIES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Name of a picked quality, while its server's profiles are loaded.
fn quality_name(media_type: &str, quality: Quality) -> Option<String> {
    let media_type = if media_type == "movie" { MediaType::Movie } else { MediaType::Tv };
    qualities().name(media_type, quality).map(str::to_string)
}

/// Clears what the sheet showed before, for a new title.
fn reset_sheet(w: &AppWindow, title: &str, from: &Origin, cover: Option<Image>, movie: bool) {
    let st = w.global::<AppState>();
    st.set_seerr_sheet_title(title.into());
    st.set_seerr_sheet_year(from.year().into());
    st.set_seerr_sheet_shows_cover(from.shows_cover());
    st.set_seerr_sheet_has_cover(cover.is_some());
    st.set_seerr_sheet_cover(cover.unwrap_or_default());
    st.set_seerr_sheet_movie(movie);
    st.set_seerr_sheet_manages(false);
    set_sheet_rows(w, Vec::new());
    st.set_seerr_sheet_busy(false);
    st.set_seerr_sheet_error("".into());
    st.set_seerr_sheet_note("".into());
    st.set_seerr_sheet_load_failed(false);
    st.set_seerr_sheet_loading(false);
}

/// A movie's request sheet: only the quality.
fn open_movie_sheet(app: &AppRef, w: &AppWindow, c: seerr::Client, tmdb_id: i32, title: String, from: Origin, cover: Option<Image>) {
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let asks_cover = from.shows_cover() && cover.is_none();
    reset_sheet(w, &title, &from, cover, true);
    w.global::<AppState>().set_seerr_sheet_quality(0);
    if let Ok(mut s) = SHEET.lock() {
        *s = Some(Sheet::new(generation, tmdb_id, MediaType::Movie, title, from));
    }
    if asks_cover {
        load_movie_cover(app, c.clone(), generation, tmdb_id);
    }
    load_qualities(app, c, generation, MediaType::Movie);
    w.global::<AppState>().set_seerr_sheet_open(true);
}

/// The cover of a movie whose card had none at hand, and its year.
fn load_movie_cover(app: &AppRef, c: seerr::Client, generation: u64, tmdb_id: i32) {
    let Ok(id) = u64::try_from(tmdb_id) else { return };
    let app2 = app.clone();
    app.spawn(async move { c.movie_details(id).await }, move |w, result| match result {
        Ok(details) if SHEET_GEN.load(Ordering::SeqCst) == generation => {
            if let Some(year) = details.year {
                w.global::<AppState>().set_seerr_sheet_year(year.to_string().into());
            }
            load_cover(&app2, generation, details.poster_path.as_deref());
        }
        Ok(_) => {}
        Err(e) => log::warn!("seerr: the cover of movie {id}: {e}"),
    });
}

/// Puts the cover into sheet number `generation` once it is there.
fn load_cover(app: &AppRef, generation: u64, path: Option<&str>) {
    let Some(path) = path.filter(|p| !p.trim().is_empty()) else { return };
    let ui = app.ui.clone();
    app.images.load(seerr::poster_url(path, POSTER_WIDTH), move |img| {
        if SHEET_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        st.set_seerr_sheet_cover(img);
        st.set_seerr_sheet_has_cover(true);
    });
}

/// The requests of a movie in the library, or one that was asked for.
fn open_movie_requests(app: &AppRef, w: &AppWindow, c: seerr::Client, tmdb_id: i32, title: String, from: Origin) {
    let Ok(id) = u64::try_from(tmdb_id) else { return };
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    reset_sheet(w, &title, &from, None, true);
    let st = w.global::<AppState>();
    st.set_seerr_sheet_manages(true);
    // Nothing to pick.
    st.set_seerr_sheet_qualities(model(Vec::new()));
    st.set_seerr_sheet_loading(true);
    let in_library = !from.page;
    if let Ok(mut s) = SHEET.lock() {
        *s = Some(Sheet::new(generation, tmdb_id, MediaType::Movie, title.clone(), from));
    }
    st.set_seerr_sheet_open(true);
    if held(tmdb_id, "movie").is_some() {
        // They load once the request being sent is in (`sent`).
        return;
    }
    load_movie_requests(app, c, generation, id, title, in_library);
}

fn load_movie_requests(app: &AppRef, c: seerr::Client, generation: u64, id: u64, title: String, in_library: bool) {
    again::begin(app, Part::Seasons);
    let (app2, c2) = (app.clone(), c.clone());
    let load = async move {
        let (details, user) = tokio::join!(c.movie_details(id), account(&c));
        Ok((details?, user))
    };
    app.spawn(load, move |w, result: Result<_, Error>| {
        if SHEET_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let missed = result.as_ref().err().and_then(Passes::again);
        let title2 = title.clone();
        again::settle(&app2, Part::Seasons, missed, move |app, _| {
            if SHEET_GEN.load(Ordering::SeqCst) == generation {
                load_movie_requests(app, c2.clone(), generation, id, title2.clone(), in_library);
            }
        });
        match result {
            Ok((details, user)) => {
                let rows = request_window::movie_rows(&details.requests, user.as_ref());
                let note = if rows.is_empty() { request_window::movie_note(details.status, in_library) } else { "" };
                loaded(w, rows, note.into());
            }
            Err(e) => not_loaded(&app2, w, title, &e, missed),
        }
    });
}

/// Who the key acts as, for what the sheet's requests offer. Asked every time,
/// as in the list of requests: what the account may do can change in Seerr.
async fn account(c: &seerr::Client) -> Option<User> {
    let known = LINK.signed_in().and_then(|(_, user)| user);
    c.me().await.inspect_err(|e| log::warn!("seerr account: {e}")).ok().or(known)
}

/// The open sheet's rows are in.
fn loaded(w: &AppWindow, rows: Vec<WindowRow>, note: String) {
    set_sheet_rows(w, rows.into_iter().map(to_season).collect());
    let st = w.global::<AppState>();
    st.set_seerr_sheet_note(note.into());
    st.set_seerr_sheet_error("".into());
    st.set_seerr_sheet_load_failed(false);
    st.set_seerr_sheet_loading(false);
}

/// The open sheet's rows didn't load: it says why, and offers Try again.
fn not_loaded(app: &AppRef, w: &AppWindow, title: String, e: &Error, missed: Option<Again>) {
    if e.is_unknown_title() {
        close_sheet(app, w);
        not_found(app, title);
        return;
    }
    log::warn!("seerr details of {title}: {e}");
    let st = w.global::<AppState>();
    // Search only helps while it asks Seerr.
    let can_search = matches!(e, Error::Api { .. }) && in_search(w);
    st.set_seerr_sheet_error(said(&load_error_text(e, can_search, crate::library::THIS_DEVICE), missed).into());
    st.set_seerr_sheet_can_search(can_search);
    st.set_seerr_sheet_load_failed(true);
    st.set_seerr_sheet_loading(false);
}

/// A button of one of the sheet's requests.
fn sheet_act(app: &AppRef, id: i32, action: &str) {
    let (Some(w), Ok(request), Some(action)) = (app.ui.upgrade(), u64::try_from(id), Action::parse(action)) else { return };
    let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()) else { return };
    let Ok(tmdb_id) = u64::try_from(sheet.tmdb_id) else { return };
    if crate::request_list::change(app, &w, request, (sheet.media_type(), tmdb_id), sheet.title, action) {
        let rows = w.global::<AppState>().get_seerr_sheet_seasons();
        update_rows(&rows, |r| r.request == id, |r| r.busy = true);
    }
}

/// A request for the title `key` was changed: if its sheet is open, the rows
/// follow. What was ticked stays so.
pub fn reload_sheet(app: &AppRef, w: &AppWindow, key: Key) {
    let is_open = |s: &Sheet| (s.media_type(), u64::try_from(s.tmdb_id)) == (key.0, Ok(key.1));
    let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()).filter(is_open) else { return };
    // One that loads has the change in it, or its Try again will.
    let st = w.global::<AppState>();
    let Some(c) = seerr_client().filter(|_| !st.get_seerr_sheet_loading() && !st.get_seerr_sheet_load_failed()) else { return };
    let app2 = app.clone();
    let library = app.jf();
    let load = async move {
        let user = account(&c).await;
        Ok(match key.0 {
            MediaType::Movie => (Vec::new(), c.movie_details(key.1).await?.requests, user),
            MediaType::Tv => {
                let d = crate::lists::tv_with_library(&c, key.1, library, None).await?;
                (d.seasons, d.requests, user)
            }
        })
    };
    app.spawn(load, move |w, result: Result<_, Error>| {
        if SHEET_GEN.load(Ordering::SeqCst) != sheet.generation {
            return;
        }
        let st = w.global::<AppState>();
        let before = st.get_seerr_sheet_seasons();
        match result {
            Ok((seasons, requests, user)) => {
                let rows = match key.0 {
                    MediaType::Movie => request_window::movie_rows(&requests, user.as_ref()),
                    MediaType::Tv => {
                        let ticked = |n: i32| before.iter().any(|b| b.requestable && b.selected && b.number == n);
                        let (mut seasons_now, note) = season_rows_for(&seasons, NONE_TICKED, "", sheet.wish.as_ref());
                        st.set_seerr_sheet_note(note.into());
                        seasons_now.iter_mut().for_each(|s| s.selected = s.requestable && ticked(s.number));
                        request_window::show_rows(seasons_now, &seasons, &requests, user.as_ref())
                    }
                };
                // The movie's last request is gone.
                if rows.is_empty() && key.0 == MediaType::Movie {
                    close_sheet(&app2, w);
                    return;
                }
                set_sheet_rows(w, rows.into_iter().map(to_season).collect());
            }
            Err(e) => {
                log::warn!("seerr rows of {}: {e}", sheet.title);
                update_rows(&before, |r| r.busy, |r| r.busy = r.request > 0 && crate::request_list::is_changing(r.request as u64));
            }
        }
    });
}

/// Shows the qualities last loaded in the open sheet, and loads them again
/// for sheet number `generation`: Seerr's servers may have changed.
fn load_qualities(app: &AppRef, c: seerr::Client, generation: u64, media_type: MediaType) {
    if let Some(w) = app.ui.upgrade() {
        show_qualities(&w, media_type);
    }
    again::begin(app, Part::Qualities);
    let conn = LINK.generation();
    let (app2, c2) = (app.clone(), c.clone());
    app.spawn(async move { c.quality_choices(media_type).await }, move |w, result| {
        // Connected to another Seerr meanwhile.
        if LINK.generation() != conn {
            return;
        }
        // Only for the sheet that waits for them. Its next opening asks anyway.
        let waited_for = move || SHEET.lock().is_ok_and(|s| s.as_ref().is_some_and(|s| s.generation == generation));
        let missed = result.as_ref().err().and_then(Passes::again).filter(|_| waited_for());
        again::settle(&app2, Part::Qualities, missed, move |app, _| {
            if waited_for() {
                load_qualities(app, c2.clone(), generation, media_type);
            }
        });
        match result {
            Ok(choices) => {
                if let Ok(mut s) = SHEET.lock()
                    && let Some(s) = s.as_mut().filter(|s| s.media_type() == media_type)
                {
                    s.quality.failed = false;
                }
                let moved = qualities().set(media_type, choices);
                // Another server's profiles: the same number means another one.
                let open = SHEET.lock().is_ok_and(|s| s.as_ref().is_some_and(|s| s.media_type() == media_type));
                if moved && open {
                    w.global::<AppState>().set_seerr_sheet_quality(0);
                }
            }
            Err(e) => {
                log::warn!("seerr quality profiles: {e}");
                if let Ok(mut s) = SHEET.lock()
                    && let Some(s) = s.as_mut().filter(|s| s.generation == generation)
                {
                    s.quality.failed = true;
                }
            }
        }
        show_qualities(w, media_type);
    });
}

/// Fills the quality row of the open sheet, if it is for `media_type`.
/// What was picked stays picked while Seerr has it.
fn show_qualities(w: &AppWindow, media_type: MediaType) {
    let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()).filter(|s| s.media_type() == media_type) else {
        return;
    };
    let (options, note) = quality_options(qualities().get(media_type), sheet.quality);
    let options: Vec<Opt> =
        options.into_iter().map(|o| Opt { label: o.label.into(), value: o.value, ..Default::default() }).collect();
    let st = w.global::<AppState>();
    if !options.iter().any(|o| o.value == st.get_seerr_sheet_quality()) {
        st.set_seerr_sheet_quality(0);
    }
    st.set_seerr_sheet_quality_note(note.into());
    st.set_seerr_sheet_quality_kept(sheet.quality.in_sonarr);
    // Left alone when nothing changed: its list may be open.
    if !st.get_seerr_sheet_qualities().iter().eq(options.iter().cloned()) {
        st.set_seerr_sheet_qualities(model(options));
    }
}

/// What the sheet's quality row says to ask for.
fn picked_quality(w: &AppWindow, media_type: MediaType) -> Option<Quality> {
    qualities().picked(media_type, w.global::<AppState>().get_seerr_sheet_quality())
}

fn open_sheet(app: &AppRef, w: &AppWindow, c: seerr::Client, tmdb_id: i32, title: String, from: Origin, cover: Option<Image>) {
    let Ok(id) = u64::try_from(tmdb_id) else { return };
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // Loading the same show again keeps the quality picked for it.
    let mut again = false;
    if let Ok(mut s) = SHEET.lock() {
        again = s.as_ref().is_some_and(|s| s.media_type() == MediaType::Tv && s.tmdb_id == tmdb_id);
        *s = Some(Sheet::new(generation, tmdb_id, MediaType::Tv, title.clone(), from.clone()));
    }
    let st = w.global::<AppState>();
    // And the cover it has.
    let cover = cover.or_else(|| (again && st.get_seerr_sheet_has_cover()).then(|| st.get_seerr_sheet_cover()));
    reset_sheet(w, &title, &from, cover, false);
    if !again {
        st.set_seerr_sheet_quality(0);
    }
    st.set_seerr_sheet_loading(true);
    load_qualities(app, c.clone(), generation, MediaType::Tv);
    st.set_seerr_sheet_open(true);
    if held(tmdb_id, "tv").is_some() {
        // Its seasons load once the request being sent is in (`send`).
        return;
    }
    load_seasons(app, c, generation, id, title, from);
}

/// Fills sheet number `generation` with the show's seasons.
fn load_seasons(app: &AppRef, c: seerr::Client, generation: u64, id: u64, title: String, from: Origin) {
    again::begin(app, Part::Seasons);
    let Origin { entry, season, .. } = from.clone();
    let of = from.clone();
    let (app2, app3, c2) = (app.clone(), app.clone(), c.clone());
    let entry2 = entry.clone();
    let load = async move {
        let (details, user) = tokio::join!(crate::lists::tv_with_library(&c, id, app3.jf(), None), account(&c));
        let details = details?;
        let wish = match &entry {
            Some(entry) => Sources::of(&app3, c).await.wish(entry, &details).await,
            None => None,
        };
        Ok((details, wish, user))
    };
    app.spawn(load, move |w, result: Result<_, Error>| {
        if SHEET_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let st = w.global::<AppState>();
        let missed = result.as_ref().err().and_then(Passes::again);
        let (title2, from) = (title.clone(), from.clone());
        again::settle(&app2, Part::Seasons, missed, move |app, _| {
            if SHEET_GEN.load(Ordering::SeqCst) == generation {
                load_seasons(app, c2.clone(), generation, id, title2.clone(), from.clone());
            }
        });
        match result {
            Ok((details, wish, user)) => {
                // The card may call it something else (AniList's name for
                // one season): from here on it's the show Seerr will get.
                let title = seerr_name(&details.name, title);
                st.set_seerr_sheet_title(title.as_str().into());
                let of = Origin { year: details.year.or(of.year), ..of.clone() };
                st.set_seerr_sheet_year(of.year().into());
                if of.shows_cover() && !st.get_seerr_sheet_has_cover() {
                    load_cover(&app2, generation, details.poster_path.as_deref());
                }
                if let Ok(mut s) = SHEET.lock()
                    && let Some(s) = s.as_mut().filter(|s| s.generation == generation)
                {
                    s.title = title.clone();
                    s.from.year = of.year;
                    s.quality.anime = details.anime;
                    s.quality.in_sonarr = details.in_sonarr;
                    s.wish = wish.clone();
                }
                show_qualities(w, MediaType::Tv);
                let today = kuragari_core::dates::today().to_string();
                let (mut rows, note) = season_rows_for(&details.seasons, crate::prefs::get().request_seasons, &today, wish.as_ref());
                if let Some(season) = season {
                    rows.iter_mut().for_each(|r| r.selected = r.requestable && u32::try_from(r.number) == Ok(season));
                }
                let entry = entry2.as_ref().and_then(|e| e.entry);
                if let (Some(entry), Ok(id)) = (entry, i32::try_from(id)) {
                    let of = wish.as_ref().map(Wish::of);
                    if let Some(of) = of {
                        crate::lists::placed(entry, &Target::tv(id, of));
                    }
                    crate::titles::placed(entry, id, of);
                }
                let note = if rows.is_empty() && note.is_empty() { NO_SEASONS.into() } else { note };
                loaded(w, request_window::show_rows(rows, &details.seasons, &details.requests, user.as_ref()), note);
            }
            Err(e) => not_loaded(&app2, w, title, &e, missed),
        }
    });
}

/// Closes the season picker. The rows stay until the next open so the
/// panel keeps its content while it fades out. The next title waiting for
/// it opens a moment later.
fn close_sheet(app: &AppRef, w: &AppWindow) {
    SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut s) = SHEET.lock() {
        *s = None;
    }
    w.global::<AppState>().set_seerr_sheet_open(false);
    open_next(app);
}

/// Opens the sheet of the next waiting title, a moment from now.
fn open_next(app: &AppRef) {
    if WAITING.lock().is_ok_and(|q| q.is_empty()) {
        return;
    }
    let app = app.clone();
    slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
        // Another sheet opened meanwhile: its closing goes on with these.
        if SHEET.lock().is_ok_and(|s| s.is_some()) {
            return;
        }
        let next = WAITING.lock().ok().and_then(|mut q| q.pop_front());
        if let Some(Waiting { tmdb_id, media_type, title, from }) = next {
            open_for(&app, tmdb_id, media_type, title, from, None);
            // It may need no sheet after all; then the next one is up.
            if SHEET.lock().is_ok_and(|s| s.is_none()) {
                open_next(&app);
            }
        }
    });
}

/// Loads the seasons again after a failed load.
fn retry_sheet(app: &AppRef) {
    let Some(w) = app.ui.upgrade() else { return };
    if !w.global::<AppState>().get_seerr_sheet_load_failed() {
        return;
    }
    let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()) else { return };
    let Some(c) = seerr_client() else {
        close_sheet(app, &w);
        app.toast("Connect Seerr in Settings to request titles", true);
        return;
    };
    if sheet.from.manages && sheet.media_type() == MediaType::Movie {
        open_movie_requests(app, &w, c, sheet.tmdb_id, sheet.title, sheet.from);
    } else {
        open_sheet(app, &w, c, sheet.tmdb_id, sheet.title, sheet.from, None);
    }
}

/// Fills the picker's rows, the counts, and the indexes the arrow keys step
/// through.
fn set_sheet_rows(w: &AppWindow, rows: Vec<SeerrSeason>) {
    let (live, rank) = live_indexes(&rows);
    let requestable = live.len() as i32;
    let st = w.global::<AppState>();
    st.set_seerr_sheet_live(model(live));
    st.set_seerr_sheet_live_rank(model(rank));
    st.set_seerr_sheet_selected(rows.iter().filter(|r| r.requestable && r.selected).count() as i32);
    st.set_seerr_sheet_requestable(requestable);
    st.set_seerr_sheet_has_requests(rows.iter().any(|r| r.request > 0));
    st.set_seerr_sheet_seasons(model(rows));
}

/// The rows that can be ticked, and for each row how many such rows come
/// before it.
fn live_indexes(rows: &[SeerrSeason]) -> (Vec<i32>, Vec<i32>) {
    let mut live = Vec::new();
    let mut rank = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        rank.push(live.len() as i32);
        if r.requestable {
            live.push(i as i32);
        }
    }
    (live, rank)
}

/// Changes the matching season rows and recounts the ticked ones.
fn sheet_update(app: &AppRef, matches: impl Fn(&SeerrSeason) -> bool, update: impl Fn(&mut SeerrSeason)) {
    let Some(w) = app.ui.upgrade() else { return };
    let st = w.global::<AppState>();
    if st.get_seerr_sheet_busy() {
        return;
    }
    let rows = st.get_seerr_sheet_seasons();
    update_rows(&rows, matches, update);
    st.set_seerr_sheet_selected(rows.iter().filter(|r| r.requestable && r.selected).count() as i32);
}

fn sheet_submit(app: &AppRef) {
    let Some(w) = app.ui.upgrade() else { return };
    let st = w.global::<AppState>();
    if st.get_seerr_sheet_busy() || st.get_seerr_sheet_loading() {
        return;
    }
    let Some(sheet) = SHEET.lock().ok().and_then(|s| s.clone()) else { return };
    if sheet.generation != SHEET_GEN.load(Ordering::SeqCst) {
        return;
    }
    if sheet.media_type() == MediaType::Movie {
        let Some(c) = seerr_client() else { return };
        let quality = picked_quality(&w, MediaType::Movie);
        close_sheet(app, &w);
        // A failed request for it may be being tried again.
        if !is_held(sheet.tmdb_id, "movie") {
            hold_request(app, &w, Asked::new(&w, &c, sheet.tmdb_id, sheet.title, None, quality, sheet.from.entry.as_ref()));
        }
        return;
    }
    if held(sheet.tmdb_id, "tv").is_some() {
        // A failed request for it is being tried again: the seasons load
        // once that is in (`sent`).
        st.set_seerr_sheet_loading(true);
        return;
    }
    let seasons: Vec<u32> = st
        .get_seerr_sheet_seasons()
        .iter()
        .filter(|r| r.requestable && r.selected)
        .filter_map(|r| u32::try_from(r.number).ok())
        .collect();
    if seasons.is_empty() {
        return;
    }
    let Some(c) = seerr_client() else {
        app.toast("Connect Seerr in Settings to request titles", true);
        return;
    };
    let quality = picked_quality(&w, MediaType::Tv);
    let asked = Asked::new(&w, &c, sheet.tmdb_id, sheet.title, Some(seasons), quality, sheet.from.entry.as_ref());
    close_sheet(app, &w);
    hold_request(app, &w, asked);
}

/// The Slint row of a season or request.
fn to_season(s: WindowRow) -> SeerrSeason {
    let request = s.request.as_ref();
    let id = request.map(|r| r.id).unwrap_or_default();
    SeerrSeason {
        number: s.number,
        name: s.name.into(),
        detail: s.detail.into(),
        status: s.status.into(),
        status_label: s.status_label.into(),
        requestable: s.requestable,
        selected: s.selected,
        request: i32::try_from(id).unwrap_or_default(),
        can_answer: request.is_some_and(|r| r.can_answer),
        can_retry: request.is_some_and(|r| r.can_retry),
        can_delete: request.is_some_and(|r| r.can_delete),
        delete_note: request.map(|r| r.delete_note.as_str()).unwrap_or_default().into(),
        busy: id > 0 && crate::request_list::is_changing(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_says_the_year_from_a_cover_only() {
        let card = Origin { year: year_of("2021 · Movie"), ..Origin::default() };
        assert_eq!(card.year(), "2021");
        assert_eq!(Origin { page: true, ..card.clone() }.year(), "");
        assert_eq!(Origin { manages: true, ..card }.year(), "");
        assert_eq!(Origin::default().year(), "");
        assert_eq!(year_of("Movie · 2021"), Some(2021));
        for line in ["Movie", "24 Dec · Movie", "", "1 Feb 2027 · Movie"] {
            assert_eq!(year_of(line), None, "{line}");
        }
    }

    #[test]
    fn live_indexes_skip_locked_runs() {
        let row = |requestable| SeerrSeason { requestable, ..Default::default() };
        let rows: Vec<SeerrSeason> = (0..12).map(|i| row(i >= 10)).collect();
        let (live, rank) = live_indexes(&rows);
        assert_eq!(live, vec![10, 11]);
        assert_eq!(rank[10], 0);
        assert_eq!(rank[11], 1);
        assert_eq!(rank[0], 0);
    }
}
