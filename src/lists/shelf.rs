//! "On your lists" in the app's Search: what matches on the user's AniList and
//! Simkl lists and isn't in the library. It comes from what is loaded of the
//! lists, so Search doesn't wait for it, and shows together with the library's
//! results. Titles in it aren't under "Request" again.

use kuragari_core::requests::{SearchRow, card_status};

use super::search::say_where;
use super::*;
use crate::library::search_scope;

static SHELF: Mutex<Vec<Row>> = Mutex::new(Vec::new());

fn rows() -> std::sync::MutexGuard<'static, Vec<Row>> {
    SHELF.lock().unwrap_or_else(|e| e.into_inner())
}

/// The titles in the row.
pub(super) fn shown() -> Vec<Row> {
    rows().clone()
}

fn own_card(r: &Row, seerr: bool) -> (crate::Card, CardData) {
    let (data, status) = match &r.hit {
        Some(hit) => (have_card(r, hit, Look::default()), "in-library"),
        None => (missing_card(r, Look::default()), request_status(r, seerr)),
    };
    let data = CardData { subtitle: found_line(r), ..data };
    let mut card = data.to_card();
    card.status = status.into();
    card.list_id = r.card_id().into();
    (card, data)
}

/// When a service whose lists couldn't be read was last asked for them.
static ASKED: Mutex<[Option<Instant>; 2]> = Mutex::new([None; 2]);
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// The library answered `query`: the row changes with its results. Lists that
/// weren't read since the app started are read now, for when they arrive.
pub fn search(app: &AppRef, w: &AppWindow, query: &str) {
    fill(app, w, query);
    if query.is_empty() {
        return;
    }
    for service in services() {
        want_lists(app, w, service);
    }
}

/// Reads the lists on `service` if they weren't since the app started.
pub(super) fn want_lists(app: &AppRef, w: &AppWindow, service: Service) {
    let lists = service.lists();
    if !lists.loaded() && !lists.loading() && may_ask(service, &lists.error()) {
        load(app, w, service, false);
    }
}

/// Not with every search while it can't answer.
fn may_ask(service: Service, error: &str) -> bool {
    let Ok(mut asked) = ASKED.lock() else { return false };
    let last = &mut asked[service as usize];
    // It is connected now: the error is from before.
    let failed = !error.is_empty() && error != service.not_connected();
    if failed && last.is_some_and(|t| t.elapsed() < ASK_AGAIN) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

fn fill(app: &AppRef, w: &AppWindow, query: &str) {
    let st = w.global::<AppState>();
    let scope = search_scope();
    let found = if query.is_empty() || !scope.requests { Vec::new() } else { lacking_on_lists(mine::loaded().0, query, scope.movies, scope.shows) };
    let seerr = st.get_seerr_enabled();
    let (cards, datas): (Vec<crate::Card>, Vec<CardData>) = found.iter().map(|r| own_card(r, seerr)).unzip();
    *rows() = found;
    say_where(w);
    scores::want(app, cards.iter().map(|c| c.list_id.as_str()));
    set_cards(&st.get_search_own(), cards, |m| st.set_search_own(m));
    load_card_images(app, &datas, |w| vec![w.global::<AppState>().get_search_own()]);
    super::search::beside_changed(app, w);
}

/// The lists were read again or a service signed out. Before the library has
/// answered it is too early: its results bring the row.
pub(super) fn lists_changed(app: &AppRef, w: &AppWindow) {
    if let Some(query) = shown_query(w) {
        fill(app, w, &query);
        crate::requests::show_results(app, w, false);
    }
}

/// Back on Search: a service, or where anime goes, may have changed since.
pub fn returned(app: &AppRef, w: &AppWindow) {
    super::search::returned(app, w);
    if let Some(query) = shown_query(w) {
        search(app, w, &query);
        crate::requests::show_results(app, w, false);
    }
}

fn shown_query(w: &AppWindow) -> Option<String> {
    let st = w.global::<AppState>();
    let query = st.get_search_text().trim().to_owned();
    (!query.is_empty() && !st.get_search_busy()).then_some(query)
}

/// Whether the row has the title Seerr found. What Seerr says of it goes on
/// its card there: lists don't know what was requested elsewhere. One that is
/// on the server after all stays with Seerr's results, which say so.
pub fn has(w: &AppWindow, r: &SearchRow) -> bool {
    if r.status == "available" {
        return false;
    }
    let year = r.year.parse().ok();
    let Some((entry, known)) = rows().iter().find(|row| is_result(row, r.media_type, r.tmdb_id, &r.title, year)).map(|row| (row.entry, row.target.clone())) else { return false };
    // What was asked for of a show says nothing of one season.
    let of = if r.media_type == "tv" && entry.is_anime() { Of::Unclear } else { Of::Show };
    let mut target = Target::Tmdb { media_type: r.media_type, id: r.tmdb_id, of };
    target.or_known(&known);
    if card_status(r.status) == "requested" && target.of() == Some(Of::Show) {
        set_want(entry, Request::Requested, Some(&target));
        set_card_status(w, entry, "requested");
    }
    true
}

/// `service` was signed out: its titles go.
pub(super) fn clear(w: &AppWindow, service: Service) {
    rows().retain(|r| r.entry.service() != service);
    let st = w.global::<AppState>();
    let left: Vec<crate::Card> = st.get_search_own().iter().filter(|c| EntryId::parse(&c.list_id).is_some_and(|e| e.service() != service)).collect();
    st.set_search_own(model(left));
    say_where(w);
}
