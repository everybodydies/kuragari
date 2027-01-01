//! The Discover tab of the lists screen: rows of titles to find something
//! new in. On AniList the season's and the next season's most popular shows,
//! what is trending, recommendations for the titles the user scored highest
//! ("For you"), and the best rated and most popular of all time; Simkl's
//! rows are in [`simkl`]. A strip of links, and each row's "See all", go on
//! to [`super::browse`].
//!
//! Every title is matched to the library the same way list entries are, so
//! a card plays what the library has and offers Seerr's Request for the
//! rest. Titles on no list also get Add to Planning (see [`super::picks`]).
//!
//! The rows load the first time the tab opens once the lists are in (they
//! pick the "For you" sources and say what is already listed), and are
//! kept for a while (see [`ttl`]) or until Refresh. Each service has its own
//! ([`Place`]); the screen shows those of the one that is open, and on My
//! list a choice of both, in the user's order ([`discover_rows`]).

use std::sync::Arc;

use kuragari_core::lists::discover::{self as rows, Asked, Fetched, links_of, ttl};
use slint::ModelRc;

use super::picks::{Pick, cards};
use super::service::Service;
use super::*;
use crate::{Card, DiscoverLink, DiscoverRow};

/// One service's Discover.
struct Place {
    /// Bumped by every load, Refresh and clear, so late answers are dropped.
    loads: AtomicU64,
    /// The generation of the load in flight, 0 when none. A load overtaken
    /// by Refresh no longer counts, so the next `show` starts a new one.
    inflight: AtomicU64,
    /// That load started by itself: the screen doesn't say that it runs.
    quiet: AtomicBool,
    /// It was time to ask again while another tab showed.
    owed: AtomicBool,
    /// The screen was drawn while its rows were [`on_the_way`].
    promised: AtomicBool,
    rows: Mutex<Option<Discovered>>,
    error: Mutex<String>,
}

impl Place {
    const fn new() -> Place {
        Place {
            loads: AtomicU64::new(0),
            inflight: AtomicU64::new(0),
            quiet: AtomicBool::new(false),
            owed: AtomicBool::new(false),
            promised: AtomicBool::new(false),
            rows: Mutex::new(None),
            error: Mutex::new(String::new()),
        }
    }

    /// Whether the screen says that it loads.
    fn busy(&self) -> bool {
        self.inflight.load(Ordering::SeqCst) != 0 && !self.quiet.load(Ordering::SeqCst)
    }

    fn set_error(&self, error: String) {
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = error;
    }
}

static ON_ANILIST: Place = Place::new();
static ON_SIMKL: Place = Place::new();

fn place(service: Service) -> &'static Place {
    match service {
        Service::AniList => &ON_ANILIST,
        Service::Simkl => &ON_SIMKL,
    }
}

struct Discovered {
    /// User there the rows were picked for.
    user: String,
    /// `None` after Refresh: reload when next shown.
    at: Option<Instant>,
    fetched: Fetched,
    /// Whether Seerr was on when the cards were made.
    seerr: bool,
}

// ----- Presentation --------------------------------------------------------------------

/// Some service loads its first rows: those of the other wait
/// for them, or they would be pushed around.
fn first_load(services: &[Service]) -> bool {
    services.iter().any(|s| {
        let place = place(*s);
        place.busy() && place.rows.lock().is_ok_and(|r| r.is_none())
    })
}

/// What the screen says about the loading.
fn show_loading(w: &AppWindow) {
    let st = w.global::<AppState>();
    let places = || services().into_iter().map(place);
    st.set_lists_discover_loading(places().any(Place::busy));
    let error = places().filter_map(|p| p.error.lock().ok().map(|e| e.clone())).find(|e| !e.is_empty());
    st.set_lists_discover_error(error.unwrap_or_default().into());
}

/// Whether a service's rows are still to come. They need its lists: while
/// those are asked for, the rows come after.
fn on_the_way(service: Service) -> bool {
    again::pending(Part::Discover(service)) || again::pending(Part::MyList(service))
}

/// Puts the loaded rows on screen, without those the user turned off. These
/// are loaded all the same: turned on, they are there.
pub(super) fn render(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let services = services();
    if first_load(&services) {
        return;
    }
    if services.iter().all(|s| place(*s).rows.lock().is_ok_and(|r| r.is_none())) {
        return;
    }
    let seerr = st.get_seerr_enabled();
    let arrangement = crate::prefs::get().discover_rows;
    let mut places: Vec<_> = services.iter().map(|s| (*s, place(*s).rows.lock().unwrap_or_else(|e| e.into_inner()))).collect();
    for (_, d) in &mut places {
        if let Some(d) = d.as_mut() {
            d.seerr = seerr;
        }
    }
    let loaded: Vec<_> = places.iter().map(|(s, d)| (s.tracked(), d.as_ref().map(|d| &d.fetched))).collect();
    for s in &services {
        place(*s).promised.store(on_the_way(*s), Ordering::SeqCst);
    }
    let all = rows::shown(&arrangement, &loaded, |failed| {
        let Some(s) = services.iter().find(|s| s.tracked() == failed) else { return String::new() };
        let own = place(*s).error.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Without its lists, its rows aren't asked for.
        if own.is_empty() && !s.lists().loaded() { s.lists().error() } else { own }
    });
    let mut art = Vec::new();
    let shown = all.rows.iter().map(|r| {
        let (cards, datas) = cards(r.picks.iter().copied(), seerr);
        art.extend(datas);
        DiscoverRow { title: r.title.as_str().into(), more: r.more.into(), service: r.service.name().into(), cards: model(cards) }
    });
    let new = st.get_lists_discover().row_count() == 0;
    st.set_lists_discover(model(shown.collect()));
    st.set_lists_discover_summary(all.summary.into());
    super::say_trouble(app, w, About::Discover, &all.trouble, new);
    if !services.iter().any(|s| place(*s).busy() || on_the_way(*s)) {
        late::heard(About::Discover);
    }
    st.set_lists_discover_for_you(all.for_you.into());
    st.set_lists_discover_none(all.none.into());
    picks::want_pages(app, all.rows.iter().flat_map(|r| r.picks.iter().copied()));
    load_card_images(app, &art, row_models);
}

pub(super) fn row_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    w.global::<AppState>().get_lists_discover().iter().map(|r| r.cards).collect()
}

pub(super) fn each(f: &mut dyn FnMut(&mut Pick)) {
    for service in Service::ALL {
        if let Ok(mut state) = place(service).rows.lock()
            && let Some(d) = state.as_mut()
        {
            d.fetched.rows.iter_mut().flat_map(|r| &mut r.picks).for_each(&mut *f);
        }
    }
}

// ----- Loading -------------------------------------------------------------------------

/// What the lists say: whose they are, what is on them, and the sources.
#[derive(Clone)]
struct ListView {
    user: String,
    lists: picks::ListsView,
    sources: Vec<(EntryId, String)>,
}

fn list_view(service: Service) -> Option<ListView> {
    let (user, sources) = {
        let state = service.lists().state.lock().ok()?;
        let l = state.as_ref()?;
        (l.user.clone(), rows::sources(&l.rows, service.tracked()))
    };
    Some(ListView { user, lists: picks::lists_view(service), sources })
}

async fn matcher(app: &AppRef, view: picks::ListsView) -> Result<Arc<picks::Matcher>, String> {
    picks::matcher(app, view).await.map(Arc::new)
}

async fn fetch(app: AppRef, service: Service, view: ListView, wanted: Asked) -> Result<(Fetched, Asked), String> {
    let fetched = rows::fetch(&app, service.tracked(), view.sources, matcher(&app, view.lists), &wanted, THIS_DEVICE).await?;
    Ok((fetched, wanted))
}

/// Asks again for what didn't load, once it is time.
fn ask_again(app: &AppRef, w: &AppWindow, service: Service) {
    let place = place(service);
    if !services().contains(&service) || !w.global::<AppState>().get_lists_discovering() {
        place.owed.store(true, Ordering::SeqCst);
        return;
    }
    let Some(view) = list_view(service) else { return };
    let wanted = match place.rows.lock() {
        Ok(d) => Asked::missed_by(d.as_ref().filter(|d| d.user == view.user).map(|d| &d.fetched)),
        Err(_) => Asked::default(),
    };
    load(app, w, service, view, wanted);
}

fn load(app: &AppRef, w: &AppWindow, service: Service, view: ListView, wanted: Asked) {
    let place = place(service);
    let by_itself = again::begin(app, Part::Discover(service));
    place.quiet.store(by_itself, Ordering::SeqCst);
    place.owed.store(false, Ordering::SeqCst);
    let generation = place.loads.fetch_add(1, Ordering::SeqCst) + 1;
    place.inflight.store(generation, Ordering::SeqCst);
    if !by_itself {
        place.set_error(String::new());
    }
    show_loading(w);
    let user = view.user.clone();
    let app2 = app.clone();
    let nothing = move || place.rows.lock().is_ok_and(|r| r.is_none());
    if service == Service::AniList && nothing() {
        let (app3, view) = (app.clone(), view.clone());
        app.after(PATIENCE, move |_| {
            if place.inflight.load(Ordering::SeqCst) == generation && nothing() {
                show_last_known(&app3, view, generation);
            }
        });
    }
    app.spawn(noting(fetch(app.clone(), service, view, wanted)), move |w, (result, missed)| {
        if place.loads.load(Ordering::SeqCst) != generation {
            // Outdated (a Refresh): drop the rows, but if no newer load
            // started (the lists' reload failed, say) stop the spinner so
            // Refresh isn't left busy.
            if place.inflight.compare_exchange(generation, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                show_loading(w);
            }
            return;
        }
        place.inflight.store(0, Ordering::SeqCst);
        again::settle(&app2, Part::Discover(service), missed, move |app, w| {
            if place.loads.load(Ordering::SeqCst) == generation {
                ask_again(app, w, service);
            }
        });
        match result {
            Ok((mut fetched, wanted)) => {
                // Keep requests and saves made while this load ran.
                picks::carry_over(fetched.rows.iter_mut().flat_map(|r| &mut r.picks));
                place.set_error(String::new());
                if let Ok(mut state) = place.rows.lock() {
                    // What isn't asked for again by itself is when next shown.
                    let mut at = (fetched.missing.is_empty() || missed.is_some()).then(Instant::now);
                    let old = state.take().filter(|o| o.user == user);
                    if let Some(old) = old.as_ref().filter(|_| !wanted.is_all()) {
                        at = at.and(old.at);
                    }
                    let fetched = fetched.arrived(service.tracked(), &wanted, old.map(|o| o.fetched), missed);
                    *state = Some(Discovered { user, at, fetched, seerr: false });
                }
                render(&app2, w);
            }
            Err(e) => {
                let e = said(&e, missed);
                let had_rows = place.rows.lock().is_ok_and(|r| r.is_some());
                place.set_error(e.clone());
                if had_rows {
                    late::failed(&app2, w, About::Discover, &e);
                } else {
                    // The other service's rows waited for these.
                    render(&app2, w);
                }
            }
        }
        show_loading(w);
    });
}

/// Shows AniList's rows as they were last known, while it is asked.
/// They count as old.
fn show_last_known(app: &AppRef, view: ListView, generation: u64) {
    let (user, app2, app3) = (view.user.clone(), app.clone(), app.clone());
    let known = async move { rows::last_known(view.sources, matcher(&app3, view.lists), THIS_DEVICE).await };
    app.spawn(known, move |w, result| {
        let place = place(Service::AniList);
        if place.loads.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Ok(mut fetched) = result {
            // Before the lock: this looks at the rows that show.
            picks::carry_over(fetched.rows.iter_mut().flat_map(|r| &mut r.picks));
            let Some(mut state) = place.rows.lock().ok().filter(|s| s.is_none()) else { return show_loading(w) };
            fetched.missing.clear();
            *state = Some(Discovered { user, at: None, fetched, seerr: false });
            drop(state);
            render(&app2, w);
        }
        show_loading(w);
    });
}

/// How far the rows of a service are.
struct Known {
    loaded: bool,
    fresh: bool,
    same_seerr: bool,
}

/// The tab is open: shows the rows, loading them when there are none yet
/// (or they are old, or were picked for another account).
pub(super) fn show(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let services = services();
    let shared: Vec<_> = services.iter().map(|s| s.tracked()).collect();
    let links = links_of(&shared).into_iter().map(|(service, text, key)| DiscoverLink { text: text.into(), key: key.into(), service: service.name().into() });
    let links: Vec<DiscoverLink> = links.collect();
    // The season can turn while the app runs.
    if st.get_lists_discover_links().iter().ne(links.iter().cloned()) {
        st.set_lists_discover_links(model(links));
    }
    let (mut current, mut any) = (true, false);
    for &service in &services {
        let place = place(service);
        let Some(view) = list_view(service) else {
            // The note says whether its rows are still to come.
            current &= place.promised.load(Ordering::SeqCst) == on_the_way(service);
            continue;
        };
        let rows = place.rows.lock();
        let known = rows.ok().and_then(|d| {
            let d = d.as_ref()?;
            let fresh = d.user == view.user && d.at.is_some_and(|t| t.elapsed() < ttl(service.tracked()));
            Some(Known { loaded: true, fresh, same_seerr: d.seerr == st.get_seerr_enabled() })
        });
        let Known { loaded, fresh, same_seerr } = known.unwrap_or(Known { loaded: false, fresh: false, same_seerr: true });
        any |= loaded;
        // Seerr connected or went away since: the Request buttons change.
        current &= fresh && same_seerr;
        let running = place.inflight.load(Ordering::SeqCst);
        let idle = running == 0 || running != place.loads.load(Ordering::SeqCst);
        // What failed is asked for again when it is time, not whenever the
        // lists change.
        if idle && !again::waits(Part::Discover(service)) {
            if !fresh {
                load(app, w, service, view, Asked::default());
            } else if place.owed.load(Ordering::SeqCst) {
                ask_again(app, w, service);
            }
        }
    }
    // Old rows stay up while new ones load.
    if any && (!current || st.get_lists_discover().row_count() == 0) {
        render(app, w);
    } else {
        // What couldn't be read or matched when they were loaded.
        for &service in &services {
            if let Ok(Some(d)) = place(service).rows.lock().as_deref() {
                picks::want_pages(app, d.fetched.rows.iter().flat_map(|r| &r.picks));
            }
        }
    }
}

/// Refresh: reload the rows next time they are shown.
pub(super) fn invalidate(service: Service) {
    let place = place(service);
    if let Ok(mut d) = place.rows.lock()
        && let Some(d) = d.as_mut()
    {
        d.at = None;
    }
    again::done(Part::Discover(service));
    // A load still running would mark them fresh again.
    place.loads.fetch_add(1, Ordering::SeqCst);
}

/// Forgets a service's rows.
pub(super) fn clear(w: &AppWindow, service: Service) {
    let place = place(service);
    place.loads.fetch_add(1, Ordering::SeqCst);
    place.inflight.store(0, Ordering::SeqCst);
    place.set_error(String::new());
    again::done(Part::Discover(service));
    if let Ok(mut d) = place.rows.lock() {
        *d = None;
    }
    blank(w);
}

/// Empties the screen, for the rows to come ([`show`]).
pub(super) fn blank(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_lists_discover(model(Vec::new()));
    st.set_lists_discover_links(model(Vec::new()));
    st.set_lists_discover_summary(SharedString::new());
    late::over(About::Discover);
    st.set_lists_discover_for_you(SharedString::new());
    st.set_lists_discover_none(SharedString::new());
    show_loading(w);
}
