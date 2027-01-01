//! Pages load what they miss by themselves: the desktop's side of
//! `kuragari_core::again`, which says what can pass and how long to wait.
//!
//! A load calls [`begin`] when it starts and [`settle`] when its answer is on
//! the page, with what it missed and how to ask again. That runs while the
//! page is open. For a page that was left it waits until the page shows
//! again; the page's own load, if it has one, comes first. All of this is on
//! the UI thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use kuragari_core::again::Again;
use slint::ComponentHandle;

use crate::{AppWindow, Screen};
use crate::app::{App, AppRef, Route};
use crate::lists::Service;

/// Between two loads that are due together: one that meets the same limit
/// stops the rest from being sent.
const APART: Duration = Duration::from_millis(1500);
/// After a page shows, before what is due for it: the page's own load may
/// take its place.
const SETTLED: Duration = Duration::from_millis(400);
/// How often a hidden window is looked at.
const HIDDEN: Duration = Duration::from_secs(30);

/// What loads on its own, on whichever page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The library list in the sidebar, on every page.
    Libraries,
    Home,
    HomeSeerr,
    Airing,
    Grid,
    GridChoices,
    Details,
    Episodes,
    Similar,
    Trackers,
    /// Simkl's average of the title.
    Average,
    Friends,
    Collection,
    /// The row "Extras".
    Bonus,
    SeriesSeerr,
    /// When a show's season ends.
    SeasonEnd,
    NextEpisode,
    /// The page of a title the library lacks.
    Title,
    Person,
    Credits,
    Search,
    SeerrSearch,
    MyList(Service),
    Discover(Service),
    Browse,
    /// Which of Browse's titles the library has.
    BrowseMatch,
    /// AniList's and Simkl's sections in Search, by their place.
    Find(usize),
    /// Which of its titles the library has.
    FindMatch(usize),
    /// Which of AniList's page's titles the library has.
    TitleMatch,
    /// The same anime on Simkl, for its page's button.
    Hop,
    Calendar,
    CalendarMarks,
    /// The weeks past either end of the timeline.
    CalendarEdge { before: bool },
    /// The request sheet's, over whichever page.
    Qualities,
    Seasons,
    /// The list editor's, over whichever page.
    Entry,
    Requests,
    RequestTitles,
}

impl Part {
    /// The page it is on, also when it loads while another one shows. `None`
    /// for every page.
    fn page(self, app: &App) -> Option<Route> {
        let last = |screen| app.last_as(screen).unwrap_or_else(|| app.route());
        Some(match self {
            Part::Libraries => return None,
            Part::Home | Part::HomeSeerr | Part::Airing => Route::Home,
            Part::Search | Part::SeerrSearch | Part::Find(_) | Part::FindMatch(_) => Route::Search,
            Part::Calendar | Part::CalendarMarks | Part::CalendarEdge { .. } => Route::Calendar,
            Part::Requests | Part::RequestTitles => Route::Downloads,
            Part::Grid | Part::GridChoices => last(Screen::Library),
            Part::Details
            | Part::Episodes
            | Part::Similar
            | Part::Trackers
            | Part::Average
            | Part::Friends
            | Part::Collection
            | Part::Bonus
            | Part::SeriesSeerr
            | Part::SeasonEnd
            | Part::NextEpisode
            | Part::Title
            | Part::TitleMatch
            | Part::Hop => last(Screen::Details),
            Part::Person | Part::Credits => last(Screen::Person),
            // Search has a row of them.
            Part::MyList(_) if app.route() == Route::Search => Route::Search,
            Part::MyList(_) | Part::Discover(_) => last(Screen::Lists),
            Part::Browse | Part::BrowseMatch => last(Screen::Browse),
            Part::Qualities | Part::Seasons | Part::Entry => app.route(),
        })
    }
}

type Run = Rc<dyn Fn(&AppRef, &AppWindow)>;

struct Waiting {
    due: Instant,
    /// The service had too many requests.
    limit: bool,
    run: Run,
}

struct Entry {
    /// The page it is for; `None` for every page.
    page: Option<Route>,
    /// How often it was asked again without the user.
    tries: u32,
    waiting: Option<Waiting>,
}

#[derive(Default)]
struct Waits(HashMap<Part, Entry>);

impl Waits {
    fn begin(&mut self, part: Part, page: Option<Route>, by_itself: bool) {
        let tries = match self.0.get(&part) {
            Some(e) if by_itself => e.tries + 1,
            _ => 0,
        };
        self.0.insert(part, Entry { page, tries, waiting: None });
    }

    /// When to look for what is due, if something was missed.
    fn settle(&mut self, part: Part, missed: Option<Again>, now: Instant, run: Run) -> Option<Duration> {
        let Some(again) = missed else {
            self.0.remove(&part);
            return None;
        };
        // Without a `begin` it was called off meanwhile (signed out).
        let entry = self.0.get_mut(&part)?;
        let pause = again.pause(entry.tries);
        entry.waiting = Some(Waiting { due: now + pause, limit: again.is_limit(), run });
        Some(pause)
    }

    fn pending(&self, part: Part) -> bool {
        self.0.contains_key(&part)
    }

    fn due(&self, page: &Route, now: Instant) -> impl Iterator<Item = (Part, &Waiting)> {
        self.0
            .iter()
            .filter(move |(_, e)| *page != Route::Player && e.page.as_ref().is_none_or(|p| p == page))
            .filter_map(|(part, e)| Some((*part, e.waiting.as_ref()?)))
            .filter(move |(_, w)| w.due <= now)
    }

    /// Everything that waits is due now, but for a service that had too many
    /// requests.
    fn hurry(&mut self, now: Instant) {
        for w in self.0.values_mut().filter_map(|e| e.waiting.as_mut()).filter(|w| !w.limit) {
            w.due = w.due.min(now);
        }
    }

    /// The load that has been due longest for `page`, and whether there are more.
    fn take_due(&mut self, page: &Route, now: Instant) -> Option<(Run, bool)> {
        let more = self.due(page, now).nth(1).is_some();
        let part = self.due(page, now).min_by_key(|(_, w)| w.due)?.0;
        let run = self.0.get_mut(&part)?.waiting.take()?.run;
        Some((run, more))
    }

    fn moved(&mut self, from: &Route, to: &Route) {
        for e in self.0.values_mut().filter(|e| e.page.as_ref() == Some(from)) {
            e.page = Some(to.clone());
        }
    }
}

thread_local! {
    static WAITS: RefCell<Waits> = RefCell::default();
    static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
    /// Set while a load that was due is being started.
    static BY_ITSELF: Cell<bool> = const { Cell::new(false) };
}

/// `part` starts loading for its page, in place of what waited for
/// it. True when it does so by itself: the page then keeps what it says and
/// shows, and nothing is announced.
pub fn begin(app: &AppRef, part: Part) -> bool {
    let by_itself = BY_ITSELF.get();
    WAITS.with_borrow_mut(|w| w.begin(part, part.page(app), by_itself));
    by_itself
}

/// The answer for `part` is on the page. `missed`: what failed and can pass;
/// `run` then loads it again when it is time. `None` ends the waiting.
pub fn settle(app: &AppRef, part: Part, missed: Option<Again>, run: impl Fn(&AppRef, &AppWindow) + 'static) {
    APP.with_borrow_mut(|a| *a = Arc::downgrade(app));
    if let Some(pause) = WAITS.with_borrow_mut(|w| w.settle(part, missed, Instant::now(), Rc::new(run))) {
        log::info!("{part:?}: something is missing, asking again in {} s", pause.as_secs());
        look_in(pause);
    }
}

/// Whether `part` is to be asked for again when it is time.
pub fn waits(part: Part) -> bool {
    WAITS.with_borrow(|w| w.0.get(&part).is_some_and(|e| e.waiting.is_some()))
}

/// Whether `part` is loading, or is to be asked for again when it is time.
pub fn pending(part: Part) -> bool {
    WAITS.with_borrow(|w| w.pending(part))
}

/// Nothing waits for `part` any more.
pub fn done(part: Part) {
    WAITS.with_borrow_mut(|w| w.0.remove(&part));
}

/// Signed in or out: what waited was for another account.
pub fn forget() {
    WAITS.with_borrow_mut(|w| w.0.clear());
}

/// The page opened as `from` is `to` from now on.
pub fn moved(from: &Route, to: &Route) {
    WAITS.with_borrow_mut(|w| w.moved(from, to));
}

/// A service that was away is back: what waits is asked for now.
pub fn hurry() {
    WAITS.with_borrow_mut(|w| w.hurry(Instant::now()));
    shown();
}

/// A page shows, new or again.
pub fn shown() {
    look_in(SETTLED);
}

/// Runs `load`, whose loads started by themselves if `by_itself`: for the
/// parts that follow from the answer of one that did.
pub fn quietly(by_itself: bool, load: impl FnOnce()) {
    let before = BY_ITSELF.replace(by_itself);
    load();
    BY_ITSELF.set(before);
}

fn look_in(pause: Duration) {
    // A little late rather than early: early, nothing would be due yet.
    slint::Timer::single_shot(pause + Duration::from_millis(20), look);
}

fn look() {
    let Some(app) = APP.with_borrow(Weak::upgrade) else { return };
    let Some(w) = app.ui.upgrade() else { return };
    let (page, now) = (app.route(), Instant::now());
    if !w.window().is_visible() {
        if WAITS.with_borrow(|waits| waits.due(&page, now).next().is_some()) {
            look_in(HIDDEN);
        }
        return;
    }
    let Some((run, more)) = WAITS.with_borrow_mut(|waits| waits.take_due(&page, now)) else { return };
    quietly(true, || run(&app, &w));
    if more {
        look_in(APART);
    }
}

#[cfg(test)]
mod tests {
    use kuragari_core::again::Passes;

    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn limited(secs: u64) -> Option<Again> {
        trackers::Error::RateLimited { retry_after: Some(Duration::from_secs(secs)) }.again()
    }

    fn down() -> Option<Again> {
        seerr::Error::Network("connection failed".into()).again()
    }

    fn title(id: &str) -> Route {
        Route::Details { id: id.into() }
    }

    fn nothing() -> Run {
        Rc::new(|_, _| {})
    }

    #[test]
    fn asks_when_the_wait_is_over_and_the_page_is_open() {
        let (mut w, now) = (Waits::default(), Instant::now());
        w.begin(Part::Trackers, Some(title("a")), false);
        assert_eq!(w.settle(Part::Trackers, limited(30), now, nothing()), Some(31 * SEC));
        assert!(w.take_due(&title("a"), now + 30 * SEC).is_none(), "too early");
        assert!(w.take_due(&title("b"), now + 40 * SEC).is_none(), "another page");
        assert!(w.take_due(&Route::Player, now + 40 * SEC).is_none());
        // Back on the page: still missing, so asked now, once.
        assert!(w.take_due(&title("a"), now + 40 * SEC).is_some());
        assert!(w.take_due(&title("a"), now + 40 * SEC).is_none());
    }

    #[test]
    fn pauses_grow_until_the_user_asks() {
        let (mut w, now) = (Waits::default(), Instant::now());
        let mut pause = |by_itself| {
            w.begin(Part::Home, Some(Route::Home), by_itself);
            w.settle(Part::Home, down(), now, nothing()).unwrap().as_secs()
        };
        assert_eq!([pause(false), pause(true), pause(true), pause(false)], [5, 10, 20, 5]);
    }

    #[test]
    fn pending_until_it_is_there_or_cannot_pass() {
        let (mut w, now) = (Waits::default(), Instant::now());
        let part = Part::MyList(Service::AniList);
        assert!(!w.pending(part));
        w.begin(part, Some(Route::Home), false);
        w.settle(part, down(), now, nothing());
        assert!(w.pending(part), "waits");
        w.take_due(&Route::Home, now + 60 * SEC).unwrap();
        w.begin(part, Some(Route::Home), true);
        assert!(w.pending(part), "asks again");
        w.settle(part, None, now, nothing());
        assert!(!w.pending(part));
    }

    #[test]
    fn a_new_load_takes_the_place_of_what_waited() {
        let (mut w, now) = (Waits::default(), Instant::now());
        w.begin(Part::Similar, Some(title("a")), false);
        w.settle(Part::Similar, down(), now, nothing());
        w.begin(Part::Similar, Some(title("b")), false);
        assert!(w.take_due(&title("a"), now + 60 * SEC).is_none());
        w.settle(Part::Similar, None, now, nothing());
        assert!(w.0.is_empty());
    }

    #[test]
    fn what_is_due_together_goes_one_at_a_time() {
        let (mut w, now) = (Waits::default(), Instant::now());
        for (part, secs) in [(Part::Friends, 20), (Part::Trackers, 10)] {
            w.begin(part, Some(title("a")), false);
            w.settle(part, limited(secs), now, nothing());
        }
        assert!(w.take_due(&title("a"), now + 60 * SEC).unwrap().1);
        assert!(w.0[&Part::Friends].waiting.is_some(), "the one due first went");
        assert!(!w.take_due(&title("a"), now + 60 * SEC).unwrap().1);
    }

    #[test]
    fn a_service_that_is_back_is_asked_at_once_but_not_one_that_asked_to_wait() {
        let (mut w, now) = (Waits::default(), Instant::now());
        for (part, missed) in [(Part::Friends, limited(60)), (Part::Trackers, down())] {
            w.begin(part, Some(title("a")), false);
            w.settle(part, missed, now, nothing());
        }
        assert!(w.take_due(&title("a"), now).is_none());
        w.hurry(now);
        assert!(w.take_due(&title("a"), now).is_some());
        assert!(w.take_due(&title("a"), now).is_none());
        assert!(w.0[&Part::Friends].waiting.is_some());
    }

    #[test]
    fn signed_out_while_loading_nothing_waits() {
        let (mut w, now) = (Waits::default(), Instant::now());
        w.begin(Part::Home, Some(Route::Home), false);
        w.0.clear();
        assert_eq!(w.settle(Part::Home, down(), now, nothing()), None);
    }

    #[test]
    fn follows_the_page_to_its_new_name() {
        let (mut w, now) = (Waits::default(), Instant::now());
        w.begin(Part::Details, Some(title("episode")), false);
        w.settle(Part::Details, down(), now, nothing());
        w.moved(&title("episode"), &title("series"));
        assert!(w.take_due(&title("series"), now + 60 * SEC).is_some());
    }

    #[test]
    fn the_sidebar_is_on_every_page() {
        let (mut w, now) = (Waits::default(), Instant::now());
        w.begin(Part::Libraries, None, false);
        w.settle(Part::Libraries, down(), now, nothing());
        assert!(w.take_due(&Route::Settings, now + 60 * SEC).is_some());
    }
}
