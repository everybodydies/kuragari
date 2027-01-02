//! Calendar: an endless scroll of what airs or arrives, by week or month.
//! What there is comes from [`kuragari_core::calendar`].
//!
//! Clicking an entry opens its library page, or its AniList / Seerr page
//! when the library doesn't have it.
//!
//! What every week needs is asked for once, with the first weeks
//! ([`Basis`]). Scrolling near an end loads the next four weeks, up to the
//! last (or first) date there is. `timeline` keeps the weeks and their
//! places, `show` puts them on screen.

pub mod show;
pub mod timeline;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kuragari_core::dates::Date;
use kuragari_core::lists::{EntryId, Of, Request, Target, Wanted};
pub(crate) use kuragari_core::calendar::Marks;
use kuragari_core::calendar::{
    self as core, Basis, Entry, Kind, Open, Picks, adopt_marks, ask, basis, end_words, failed_note, found, known, read_marks, Status, unreachable_message, within,
};
use kuragari_core::again::{Passes, noting, said};
use slint::{ComponentHandle, Model, SharedString};

use crate::again::{self, Part};
use crate::app::{AppRef, Route};
use crate::filters::{self, Menu};
use crate::late::{self, About};
use crate::{AppState, AppWindow, CalendarEntry, Screen};
use timeline::{CHUNK, Edge, Fit, Side, Timeline, day_id, monday};

/// Where the menu's picks are saved.
const FILTERS_KEY: &str = "calendar_filters";
/// Where Week / Month is saved.
const MONTH_KEY: &str = "calendar_month";
/// The connect notice the user set aside ("Not now"); it comes back when
/// the set of missing services, and so its wording, changes.
const NOTE_KEY: &str = "calendar_note_dismissed";
/// Opening the Calendar again within this loads nothing.
const FRESH_FOR: Duration = Duration::from_secs(15 * 60);
/// A heart pressed since the server was asked wins.
const HEARTS: core::Hearts = crate::favourites::shown_as_of;
/// Weeks this close to the view have their posters loaded; those further
/// than twice this give them back, or a long scroll would keep them all.
const POSTERS_WITHIN: f32 = 1200.0;

fn today() -> Date {
    kuragari_core::dates::today()
}

// ----- State -------------------------------------------------------------------------------

struct State {
    menu: Menu,
    timeline: Timeline,
    /// What the weeks on the timeline hold, before the filters.
    entries: Vec<Entry>,
    /// What loading further weeks needs, and when it was asked for. `None`
    /// until the first load is in.
    basis: Option<(Arc<Basis>, Instant)>,
    /// Sources that didn't answer for some loaded weeks.
    failed: Vec<&'static str>,
    /// All of it is being loaded: further weeks wait for that.
    opening: bool,
    /// The day that is marked as today on the screen.
    today: i32,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Bumped by each full load, so weeks asked for before it are dropped.
static LOAD_GEN: AtomicU64 = AtomicU64::new(0);
/// For [`forget`], which can be called from anywhere.
static APP: OnceLock<AppRef> = OnceLock::new();
/// A match, a list or a request changed since the entries were loaded.
static STALE: AtomicBool = AtomicBool::new(false);
/// Something was watched since the entries were loaded.
static BEHIND: AtomicBool = AtomicBool::new(false);
/// Counts what is marked here, which a slower answer must not take back.
static MARKED: AtomicU64 = AtomicU64::new(0);
/// Counts the times the marks were read again.
static REREAD: AtomicU64 = AtomicU64::new(0);
thread_local! {
    /// The weeks (their Mondays) whose posters are loaded or on their way.
    static POSTERS: RefCell<HashSet<i32>> = RefCell::new(HashSet::new());
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let mut g = STATE.lock().ok()?;
    g.as_mut().map(f)
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let _ = APP.set(app.clone());
    let mut menu = filters::calendar_menu();
    if let Ok(Some(saved)) = app.store.get::<filters::Saved>(FILTERS_KEY) {
        menu.restore(&saved);
    }
    let month = app.store.get::<bool>(MONTH_KEY).ok().flatten().unwrap_or(false);
    if let Ok(mut g) = STATE.lock() {
        *g = Some(State { menu, timeline: Timeline::new(month), entries: Vec::new(), basis: None, failed: Vec::new(), opening: false, today: today_id() });
    }
    show_menu(w, true);

    let st = w.global::<AppState>();
    macro_rules! on {
        ($setter:ident, |$app:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let a = app.clone();
            st.$setter(move |$($arg),*| {
                let $app = &a;
                let Some($w) = a.ui.upgrade() else { return };
                let $w = &$w;
                $body
            });
        }};
    }
    st.set_calendar_month(month);
    on!(on_go_calendar, |app, w| {
        let again = app.route() == Route::Calendar;
        app.push(w, Route::Calendar);
        with_state(|s| s.timeline.page_opened(again, today_id()));
        if !returned(app, w) {
            // Nothing to ask, but "In 40 min" has moved on.
            fill(app, w, false);
        }
        scroll_view(app, w);
    });
    on!(on_calendar_step, |app, w, by| {
        if by == 2 {
            late::asked(About::Calendar);
            load(app, w);
            return;
        }
        with_state(|s| if by == 0 { s.timeline.go_today(today_id()) } else { s.timeline.step(by) });
        scroll_view(app, w);
    });
    on!(on_calendar_set_month, |app, w, month| {
        if with_state(|s| s.timeline.month) != Some(month) {
            // Today when it's in view; otherwise the week's month, or the
            // month's first week.
            let day = with_state(|s| {
                let at = s.timeline.current().unwrap_or_else(today_id);
                if s.timeline.in_view(today_id()) { today_id() } else if month { at } else { at + 6 }
            });
            set_view(app, w, month, day.unwrap_or_else(today_id));
        }
    });
    on!(on_calendar_open_day, |app, w, day| set_view(app, w, false, day));
    on!(on_calendar_refresh, |_app, w| reload(w));
    on!(on_calendar_fit, |app, w| {
        refit(w);
        place(app, w);
    });
    on!(on_calendar_scrolled, |app, w| {
        let view = -w.global::<AppState>().get_calendar_y();
        with_state(|s| s.timeline.scrolled(view));
        scroll_view(app, w);
    });
    on!(on_calendar_retry, |app, w, before| {
        with_state(|s| s.timeline.set_edge(if before { Side::Before } else { Side::After }, Edge::More));
        place(app, w);
    });
    on!(on_calendar_open, |app, w, key| open(app, w, &key));
    on!(on_calendar_rested, |app, w, key| rested(app, w, &key));
    refit(w);
    let a = app.clone();
    let clock = Box::leak(Box::new(slint::Timer::default()));
    clock.start(slint::TimerMode::Repeated, Duration::from_secs(30), move || {
        let Some(w) = a.ui.upgrade() else { return };
        if w.global::<AppState>().get_screen() == Screen::Calendar {
            tick(&a, &w);
        }
    });
    {
        let a = app.clone();
        st.on_calendar_key(move |what| {
            let Some(w) = a.ui.upgrade() else { return false };
            key(&a, &w, what.as_str())
        });
    }
}

/// Takes over the window's sizes.
fn refit(w: &AppWindow) {
    let f = w.global::<AppState>().get_calendar_sizes();
    let fit = Fit {
        per_row: usize::try_from(f.per_row).unwrap_or(1).max(1),
        card_h: f.card_h,
        gap: f.gap,
        narrow: f.narrow,
        row_h: f.row_h,
        inset: f.inset,
        view_h: f.view_h,
    };
    with_state(|s| s.timeline.refit(fit));
}

fn today_id() -> i32 {
    day_id(today())
}

/// Week or Month, showing the week or month that holds `day` (today itself,
/// when that is the day).
fn set_view(app: &AppRef, w: &AppWindow, month: bool, day: i32) {
    if let Err(e) = app.store.set(MONTH_KEY, &month) {
        log::warn!("saving the calendar view: {e}");
    }
    with_state(|s| {
        s.timeline.month = month;
        if day == today_id() { s.timeline.go_today(day) } else { s.timeline.go_to(day) }
        // The other view's sizes.
        s.timeline.refit(s.timeline.fit);
    });
    let st = w.global::<AppState>();
    clear_focus(w);
    st.set_calendar_travel(0);
    st.set_calendar_cut(true);
    st.set_calendar_month(month);
    place(app, w);
}

/// The keyboard focus ring over the entries (see `CalendarScreen` keys).
fn key(app: &AppRef, w: &AppWindow, what: &str) -> bool {
    let st = w.global::<AppState>();
    let focused = usize::try_from(st.get_calendar_focus_entry()).ok().map(|e| (st.get_calendar_focus_day(), e));
    let entry = || {
        let (day, entry) = focused?;
        let t = show::weeks();
        let week = t.iter().find(|x| (x.start..x.start + 7).contains(&day))?;
        week.days.iter().find(|d| d.id == day)?.entries.row_data(entry)
    };
    match what {
        "next" | "previous" | "up" | "down" | "left" | "right" => {
            let to = with_state(|s| {
                let to = s.timeline.move_focus(focused, what, today_id());
                if let Some((day, entry)) = to {
                    s.timeline.reveal(day, entry);
                }
                to
            })
            .flatten();
            match to {
                Some((day, entry)) => {
                    st.set_calendar_focus_day(day);
                    st.set_calendar_focus_entry(entry as i32);
                    scroll_view(app, w);
                    true
                }
                // An arrow at an end stays there; Tab goes on to the page.
                None => focused.is_some() && !matches!(what, "next" | "previous"),
            }
        }
        "open" => {
            let Some(e) = entry() else { return false };
            open(app, w, &e.key);
            true
        }
        // Space or P: a library episode that has aired plays; anything
        // else opens, as Enter does.
        "play" => {
            let Some(e) = entry() else { return false };
            let play = with_state(|s| s.entries.iter().find(|x| x.key == e.key.as_str()).and_then(|x| x.play_id.clone())).flatten();
            match play {
                Some(id) => st.invoke_play(id.into(), true),
                None => open(app, w, &e.key),
            }
            true
        }
        "request" | "edit" => {
            let Some(e) = entry().filter(|e| !e.list_id.is_empty()) else { return focused.is_some() };
            if what == "edit" {
                st.invoke_entry_edit(e.list_id, e.title);
            } else if st.get_seerr_enabled() && !st.get_seerr_away() {
                crate::lists::request(app, &e.list_id);
            }
            true
        }
        "dismiss-note" => {
            if let Err(e) = app.store.set(NOTE_KEY, &st.get_calendar_note().to_string()) {
                log::warn!("saving the calendar notice: {e}");
            }
            st.set_calendar_note(SharedString::new());
            true
        }
        "clear" if focused.is_some() => {
            clear_focus(w);
            true
        }
        _ => false,
    }
}

fn clear_focus(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_calendar_focus_day(-1);
    st.set_calendar_focus_entry(-1);
}

/// A menu pick on the Calendar (see `library::filter_changed`).
pub fn filter_changed(app: &AppRef, w: &AppWindow, change: impl FnOnce(&mut Menu) -> bool) {
    let saved = with_state(|s| change(&mut s.menu).then(|| s.menu.save())).flatten();
    let Some(saved) = saved else { return };
    if let Err(e) = app.store.set(FILTERS_KEY, &saved) {
        log::warn!("saving the calendar filters: {e}");
    }
    show_menu(w, false);
    with_state(|s| s.recount());
    clear_focus(w);
    fill(app, w, false);
}

fn show_menu(w: &AppWindow, fresh: bool) {
    let Some((ui, label, active)) = with_state(|s| {
        let st = w.global::<AppState>();
        let ui = if fresh { Some(s.menu.to_ui()) } else { s.menu.update_ui(&st.get_calendar_filters()) };
        (ui, s.menu.label("sort"), s.menu.active())
    }) else {
        return;
    };
    let st = w.global::<AppState>();
    if let Some(ui) = ui {
        st.set_calendar_filters(ui);
    }
    st.set_calendar_filter_label(label.into());
    st.set_calendar_filter_active(active as i32);
    with_state(|s| {
        if let Some(t) = s.menu.tokens_ui(&st.get_calendar_filter_tokens()) {
            st.set_calendar_filter_tokens(t);
        }
    });
}

/// Forgets what was loaded (signed out, or a service connected or left).
/// The cards on screen point at nothing then, so it loads again now if the
/// Calendar is showing, or else when next seen.
pub fn forget() {
    with_state(|s| {
        s.basis = None;
        s.entries.clear();
        s.failed.clear();
        s.timeline.clear();
        s.opening = false;
    });
    // Weeks still on their way are from before.
    LOAD_GEN.fetch_add(1, Ordering::SeqCst);
    core::forget();
    // What is on screen, or was about to be, has nothing behind it now.
    if let Some(app) = APP.get().cloned() {
        let ui = app.ui.clone();
        let _ = ui.upgrade_in_event_loop(move |w| {
            if w.global::<AppState>().get_screen() == Screen::Calendar {
                load(&app, &w);
            }
        });
    }
}

/// A tracker match was corrected, an anime joined or left the lists, or
/// something was requested: the entries are loaded again, at once on the
/// screen (they keep working meanwhile), else when it is next seen.
pub fn changed() {
    STALE.store(true, Ordering::SeqCst);
    if let Some(app) = APP.get() {
        let a = app.clone();
        app.on_ui(move |w| {
            // Several changes in a row need one load.
            if w.global::<AppState>().get_screen() == Screen::Calendar && STALE.load(Ordering::SeqCst) {
                load(&a, w);
            }
        });
    }
}

/// F5: everything is asked for again; what is on the screen stays until the
/// answers are here.
fn reload(w: &AppWindow) {
    // Held down, or pressed while it loads.
    if w.global::<AppState>().get_calendar_loading() {
        return;
    }
    late::asked(About::Calendar);
    core::forget_all();
    changed();
}

/// How often something was marked or read again. What was asked for before
/// it moved may not know what is watched now.
fn marks_moved() -> (u64, u64) {
    (MARKED.load(Ordering::SeqCst), REREAD.load(Ordering::SeqCst))
}

/// On the screen, again or for the first time: loads only what is missing
/// or old. Says whether it does.
pub fn returned(app: &AppRef, w: &AppWindow) -> bool {
    let fresh = with_state(|s| s.failed.is_empty() && s.basis.as_ref().is_some_and(|(_, at)| at.elapsed() < FRESH_FOR)).unwrap_or(false);
    let stale = STALE.load(Ordering::SeqCst);
    // It may have been asked for before it was opened.
    let coming = w.global::<AppState>().get_calendar_loading() && with_state(|s| s.opening) == Some(true);
    let needed = stale || !fresh;
    if needed && (stale || !coming) {
        load(app, w);
    } else if BEHIND.load(Ordering::SeqCst) {
        refresh(app);
    }
    needed
}

/// Loads it before it is opened, if it wasn't yet.
pub fn load_ahead(app: &AppRef, w: &AppWindow) {
    let untouched = with_state(|s| s.basis.is_none() && !s.opening) == Some(true);
    if untouched && !again::pending(Part::Calendar) {
        load(app, w);
    }
}

/// Something was watched on another screen: what is watched is read again
/// when the Calendar is next seen.
pub fn mark_behind() {
    BEHIND.store(true, Ordering::SeqCst);
}

/// Something was watched: reads that again for the episodes and films that
/// are loaded, and changes them where they are.
pub fn refresh(app: &AppRef) {
    let ids = with_state(|s| {
        let mut ids: Vec<String> = s.entries.iter().filter_map(|e| e.play_id.clone()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    });
    let (Some(ids), Some(jf)) = (ids, app.jf()) else { return };
    BEHIND.store(false, Ordering::SeqCst);
    again::begin(app, Part::CalendarMarks);
    REREAD.fetch_add(1, Ordering::SeqCst);
    let marked = MARKED.load(Ordering::SeqCst);
    let app2 = app.clone();
    app.spawn(async move { read_marks(&jf, ids, HEARTS).await }, move |w, marks| {
        let missed = marks.as_ref().err().and_then(Passes::again);
        again::settle(&app2, Part::CalendarMarks, missed, |app, _| refresh(app));
        match marks {
            Ok(marks) if MARKED.load(Ordering::SeqCst) == marked => {
                with_state(|s| adopt_marks(&mut s.entries, &marks));
                show_marks(|id| marks.contains_key(id));
            }
            // Something was marked meanwhile: ask once more.
            Ok(_) if w.global::<AppState>().get_screen() == Screen::Calendar => refresh(&app2),
            Ok(_) => mark_behind(),
            Err(e) => {
                log::info!("calendar: what is watched: {e}");
                mark_behind();
            }
        }
    });
}

// ----- Loading -----------------------------------------------------------------------------

/// Loads the weeks around the view and starts the scroll over from them.
/// What is on screen stays until they are here.
fn load(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let jf = app.jf();
    let anilist = crate::tracking::anilist_client();
    let seerr = crate::requests::seerr_client();
    let by_itself = again::begin(app, Part::Calendar);
    STALE.store(false, Ordering::SeqCst);
    BEHIND.store(false, Ordering::SeqCst);
    let generation = LOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // One week before the one in view, so there's something above it.
    let today = today_id();
    let (from, have) = with_state(|s| {
        s.opening = true;
        let have = !s.timeline.weeks.is_empty();
        let at = if have { s.timeline.current() } else { None };
        (monday(at.unwrap_or(today)) - 7, have)
    })
    .unwrap_or((monday(today) - 7, false));
    let days = from..from + 7 * (CHUNK + 1);
    if !by_itself {
        st.set_calendar_error("".into());
        st.set_calendar_loading(true);
    }
    if !have && !by_itself {
        show::clear();
        st.set_calendar_empty(false);
        late::over(About::Calendar);
        st.set_calendar_failed("".into());
        with_state(|s| s.timeline.go_today(today));
        show_view(w);
    }

    let mut missing = Vec::new();
    if anilist.is_none() {
        missing.push("AniList");
    }
    if seerr.is_none() {
        missing.push("Seerr");
    }
    let app2 = app.clone();
    let asked = days.clone();
    let marks = marks_moved();
    let before = with_state(|s| s.basis.as_ref().map(|(b, _)| b.clone())).flatten();
    app.spawn(
        noting(async move {
            let (basis, raw) = tokio::join!(basis(&app2, &jf, &anilist, &seerr, before), ask(&jf, &anilist, &asked));
            let found = found(&basis, raw, jf.as_ref(), &asked, HEARTS).await;
            // Here Seerr alone is enough: its requests came with the rest.
            let any = found.any && (jf.is_some() || anilist.is_some()) || basis.has_seerr(&seerr);
            let mut failed = basis.failed.clone();
            failed.extend(found.failed);
            failed.sort_unstable();
            failed.dedup();
            // Nothing connected at all still shows an (empty) calendar.
            let entries = (any || failed.is_empty()).then_some(found.entries);
            (basis, entries, failed, found.behind)
        }),
        {
            let app = app.clone();
            move |w, ((basis, entries, failed, found_behind), missed)| {
                if LOAD_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                again::settle(&app, Part::Calendar, missed, load);
                let st = w.global::<AppState>();
                st.set_calendar_loading(false);
                with_state(|s| s.opening = false);
                show_note(&app, w, &missing);
                if (!failed.is_empty() || missed.is_some()) && late::is_asked(About::Calendar) {
                    crate::sign::asked(w);
                }
                let same = |s: &mut State| {
                    let Some(new) = &entries else { return true };
                    let (new, old) = (within(new.clone(), &days), within(s.entries.clone(), &days));
                    new.len() == old.len() && new.iter().all(|e| old.contains(e))
                };
                if by_itself && have && missed.is_some() && with_state(|s| s.failed == failed && same(s)) == Some(true) {
                    // Nothing new: what shows stays as it is. The weeks that
                    // were on their way are asked for again.
                    with_state(|s| {
                        for side in [Side::Before, Side::After] {
                            if s.timeline.edge(side) == Edge::Loading {
                                s.timeline.set_edge(side, Edge::More);
                            }
                        }
                    });
                    place(&app, w);
                    return;
                }
                let Some(entries) = entries else {
                    if have {
                        // Keep what was shown before, but the weeks that were
                        // on their way won't come any more.
                        with_state(|s| {
                            for side in [Side::Before, Side::After] {
                                if s.timeline.edge(side) == Edge::Loading {
                                    s.timeline.set_edge(side, Edge::Failed);
                                }
                            }
                        });
                        // What was watched wasn't read either.
                        mark_behind();
                        with_state(|s| show_failed(w, s));
                        late::heard(About::Calendar);
                        place(&app, w);
                    } else {
                        st.set_calendar_error(said(&unreachable_message(&failed, "computer"), missed).into());
                    }
                    return;
                };
                st.set_calendar_error("".into());
                let behind = found_behind || marks_moved() != marks;
                with_state(|s| {
                    // The week in view stays even if nothing has a date there now.
                    let at = days.start + 7;
                    let (first_day, last_day) = known(&basis, today);
                    let known = (first_day.min(at), last_day.max(at));
                    // Only weeks there is something to know about.
                    let days = days.start.max(monday(known.0))..days.end.min(monday(known.1) + 7);
                    s.entries = within(entries, &days);
                    s.failed = failed;
                    s.basis = Some((basis, Instant::now()));
                    let counts = s.counts(&days);
                    let first = s.timeline.weeks.is_empty();
                    if first {
                        s.timeline.go_today(today);
                    }
                    s.timeline.open(days.start, counts, known);
                });
                clear_focus(w);
                if !have {
                    // What is missing was never there.
                    late::asked(About::Calendar);
                }
                fill(&app, w, false);
                late::heard(About::Calendar);
                if behind {
                    refresh(&app);
                }
            }
        },
    );
}

/// Loads the weeks that come next on the sides the view is near.
fn load_more(app: &AppRef) {
    for side in [Side::Before, Side::After] {
        let wanted = with_state(|s| {
            // Those weeks may not follow the ones that are about to come.
            let days = s.timeline.wanted(side).filter(|_| !s.opening)?;
            let basis = s.basis.as_ref()?.0.clone();
            s.timeline.set_edge(side, Edge::Loading);
            Some((days, basis))
        })
        .flatten();
        let Some((days, basis)) = wanted else { continue };
        let edge = Part::CalendarEdge { before: side == Side::Before };
        again::begin(app, edge);
        let generation = LOAD_GEN.load(Ordering::SeqCst);
        let jf = app.jf();
        let anilist = crate::tracking::anilist_client();
        let asked = days.clone();
        let app2 = app.clone();
        let marks = marks_moved();
        app.spawn(
            noting(async move {
                let raw = ask(&jf, &anilist, &asked).await;
                found(&basis, raw, jf.as_ref(), &asked, HEARTS).await
            }),
            move |w, (found, missed)| {
                if LOAD_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                let none = !found.any && !found.failed.is_empty();
                again::settle(&app2, edge, missed.filter(|_| none), move |app, w| {
                    let failed = with_state(|s| {
                        let failed = LOAD_GEN.load(Ordering::SeqCst) == generation && s.timeline.edge(side) == Edge::Failed;
                        if failed {
                            s.timeline.set_edge(side, Edge::More);
                        }
                        failed
                    });
                    if failed == Some(true) {
                        place(app, w);
                    }
                });
                if missed.is_some() && !none {
                    // Weeks with one source missing are on the timeline now:
                    // the whole of it is asked for again.
                    again::begin(&app2, Part::Calendar);
                    again::settle(&app2, Part::Calendar, missed, load);
                }
                let behind = found.behind || marks_moved() != marks;
                with_state(|s| {
                    if none {
                        s.timeline.set_edge(side, Edge::Failed);
                        return;
                    }
                    for f in found.failed {
                        if !s.failed.contains(&f) {
                            s.failed.push(f);
                        }
                    }
                    s.entries.extend(within(found.entries, &days));
                    let counts = s.counts(&days);
                    s.timeline.add(side, counts);
                });
                fill(&app2, w, true);
                if behind {
                    refresh(&app2);
                }
            },
        );
    }
}

/// The line about services that aren't connected.
fn show_note(app: &AppRef, w: &AppWindow, missing: &[&str]) {
    let mut note = String::new();
    if !missing.is_empty() {
        note = match missing {
            ["AniList"] => "Connect AniList or MyAnimeList in Settings > Tracking to see the airing anime you follow.",
            ["Seerr"] => "Connect Seerr in Settings > Seerr to see your requests.",
            _ => "Connect AniList or MyAnimeList (Settings > Tracking) and Seerr (Settings > Seerr) to see the airing anime you follow and your requests.",
        }
        .to_string();
    }
    // Hidden while it says what it said when set aside; once
    // what's missing changes, the old choice is forgotten.
    match app.store.get::<String>(NOTE_KEY).ok().flatten() {
        Some(d) if same_services(&d, missing) => note.clear(),
        Some(_) => {
            if let Err(e) = app.store.set(NOTE_KEY, &String::new()) {
                log::warn!("clearing the calendar notice: {e}");
            }
        }
        None => {}
    }
    let st = w.global::<AppState>();
    st.set_calendar_note(note.into());
    st.set_calendar_note_service(missing.first().copied().unwrap_or_default().into());
}

/// Whether a notice set aside was about the services in `missing`. It is kept
/// as the sentence it was, so the names count: the wording can change.
fn same_services(dismissed: &str, missing: &[&str]) -> bool {
    ["AniList", "Seerr"].iter().all(|s| dismissed.contains(s) == missing.contains(s))
}

// ----- Showing -------------------------------------------------------------------------------

fn picks(menu: &Menu) -> Picks<&str> {
    Picks { sources: menu.picked("source"), kinds: menu.picked("type"), statuses: menu.picked("status") }
}

impl State {
    /// How many entries the filters leave on each day of the weeks in `days`.
    fn counts(&self, days: &Range<i32>) -> Vec<[usize; 7]> {
        let mut counts = vec![[0; 7]; ((days.end - days.start) / 7).max(0) as usize];
        let picks = picks(&self.menu);
        for e in &self.entries {
            let id = day_id(e.date);
            if days.contains(&id) && picks.pass(e) {
                let i = (id - days.start) as usize;
                counts[i / 7][i % 7] += 1;
            }
        }
        counts
    }

    /// The filters changed.
    fn recount(&mut self) {
        let Some(start) = self.timeline.weeks.first().map(|w| w.start) else { return };
        let counts = self.counts(&(start..start + 7 * self.timeline.weeks.len() as i32));
        self.timeline.recount(counts);
    }

    /// The entries the filters leave, by day and in the menu's order.
    fn shown(&self) -> HashMap<i32, Vec<&Entry>> {
        let (sort, descending) = self.menu.sort("sort");
        let mut days: HashMap<i32, Vec<&Entry>> = HashMap::new();
        let picks = picks(&self.menu);
        for e in self.entries.iter().filter(|e| picks.pass(e)) {
            days.entry(day_id(e.date)).or_default().push(e);
        }
        for day in days.values_mut() {
            day.sort_by(|a, b| {
                let o = core::order(a, b, sort == "title");
                if descending { o.reverse() } else { o }
            });
        }
        days
    }
}

/// Puts the loaded weeks on screen with the menu's filters and order; with
/// `keep`, those already there stay as they are.
fn fill(app: &AppRef, w: &AppWindow, keep: bool) {
    let now = store::unix_now();
    if !keep {
        POSTERS.with(|p| p.borrow_mut().clear());
    }
    with_state(|s| {
        // The weeks that are kept still have the day before marked.
        if !keep {
            s.today = today_id();
        }
        let days = s.shown();
        let row = |e: &&Entry| {
            let (card_id, card_kind) = e.card();
            let when = show::When::of(e, now);
            CalendarEntry {
                key: e.key.as_str().into(),
                time: e.time().into(),
                title: e.title.as_str().into(),
                detail: e.detail.as_str().into(),
                safe_detail: e.shown_safely().into(),
                status: e.status.key().into(),
                status_label: when.status_label,
                source: e.source_label().into(),
                kind: e.kind.key().into(),
                soon: when.soon,
                finale: e.ends_season(),
                image: Default::default(),
                has_image: false,
                air_label: when.air_label,
                card_id: card_id.as_ref().into(),
                card_kind: card_kind.into(),
                list_id: if let Open::Anime(id) = e.open { format!("al:{id}").into() } else { SharedString::new() },
                played: e.marks.played,
                progress: e.marks.progress,
                favourite: e.marks.favourite,
            }
        };
        show::fill(w, &s.timeline, today_id(), keep, |day| days.get(&day).map(|d| d.iter().map(row).collect()).unwrap_or_default());
        let shown: usize = days.values().map(Vec::len).sum();
        let whole = s.timeline.edge(Side::Before) == Edge::End && s.timeline.edge(Side::After) == Edge::End;
        let st = w.global::<AppState>();
        st.set_calendar_empty(shown == 0 && whole);
        st.set_calendar_hiding(shown < s.entries.len());
        st.set_calendar_lacking(!s.failed.is_empty());
        show_failed(w, s);
    });
    place(app, w);
}

/// The line about the sources that didn't answer.
fn show_failed(w: &AppWindow, s: &State) {
    let text = failed_note(&s.failed).trim_end_matches('.').to_owned();
    late::text(w, About::Calendar, text, |w, text| w.global::<AppState>().set_calendar_failed(text.into()));
}

/// Time has passed with the page open: "In 40 min" moves on, and at midnight
/// so does today.
fn tick(app: &AppRef, w: &AppWindow) {
    if with_state(|s| s.today != today_id()) == Some(true) {
        fill(app, w, false);
        return;
    }
    let now = store::unix_now();
    // What has no time never changes.
    let labels: HashMap<String, show::When> = with_state(|s| {
        let timed = s.entries.iter().filter(|e| e.at.is_some());
        timed.map(|e| (e.key.clone(), show::When::of(e, now))).collect()
    })
    .unwrap_or_default();
    show::retime(&labels);
}

/// Gives every week its place, and the view its own.
fn place(app: &AppRef, w: &AppWindow) {
    with_state(|s| {
        let basis = s.basis.as_ref().map(|(b, _)| b.clone());
        show::place(w, &s.timeline, today_id(), |side| match &basis {
            Some(b) => end_words(side == Side::After, &b.spans, &b.failed, today()),
            None => Default::default(),
        });
    });
    scroll_view(app, w);
}

/// The view moved: the bar, the posters near it, and the weeks it needs next.
fn scroll_view(app: &AppRef, w: &AppWindow) {
    show_view(w);
    load_more(app);
    posters(app);
}

fn show_view(w: &AppWindow) {
    with_state(|s| show::show_view(w, &s.timeline, today_id()));
}

/// Loads the posters of the weeks near the view, and gives back those of
/// weeks far from it. The month grid shows none.
fn posters(app: &AppRef) {
    let Some((near, kept)) = with_state(|s| {
        if s.timeline.month {
            return (Vec::new(), HashSet::new());
        }
        let near = s.timeline.near(POSTERS_WITHIN).map(|w| w.start).collect::<Vec<_>>();
        (near, s.timeline.near(2.0 * POSTERS_WITHIN).map(|w| w.start).collect::<HashSet<_>>())
    }) else {
        return;
    };
    let (new, gone) = POSTERS.with(|p| {
        let mut p = p.borrow_mut();
        // Not only those in `p`: a reload starts that over and keeps pictures.
        let gone: Vec<i32> = show::weeks().iter().map(|w| w.start).filter(|w| !kept.contains(w)).collect();
        p.retain(|w| kept.contains(w));
        let new: Vec<i32> = near.into_iter().filter(|w| p.insert(*w)).collect();
        (new, gone)
    });
    for week in gone {
        show::each_entry(week, |e| {
            let had = e.has_image;
            e.image = Default::default();
            e.has_image = false;
            had
        });
    }
    for week in new {
        // Each arrives into its cards in place.
        let days = week..week + 7;
        let mut urls: HashMap<String, HashSet<String>> = HashMap::new();
        with_state(|s| {
            for e in s.entries.iter().filter(|e| days.contains(&day_id(e.date))) {
                if let Some(url) = &e.image {
                    urls.entry(url.clone()).or_default().insert(e.key.clone());
                }
            }
        });
        for (url, keys) in urls {
            app.images.load(url, move |img| {
                // Scrolled far away meanwhile.
                if !POSTERS.with(|p| p.borrow().contains(&week)) {
                    return;
                }
                show::each_entry(week, |e| {
                    // Also over the one it had: it can have changed.
                    let mine = keys.contains(e.key.as_str());
                    if mine {
                        e.image = img.clone();
                        e.has_image = true;
                    }
                    mine
                });
            });
        }
    }
}

/// The marks of the cards `about` names (by id) changed: shows them.
fn show_marks(about: impl Fn(&str) -> bool) {
    let now: HashMap<String, (Marks, SharedString)> = with_state(|s| {
        let of = s.entries.iter().filter(|e| about(&e.card().0));
        of.map(|e| (e.key.clone(), (e.marks, e.shown_safely().into()))).collect()
    })
    .unwrap_or_default();
    if now.is_empty() {
        return;
    }
    for week in show::weeks().iter() {
        show::each_entry(week.start, |e| {
            let Some((m, line)) = now.get(e.key.as_str()) else { return false };
            if (m.played, m.progress, m.favourite) == (e.played, e.progress, e.favourite) {
                return false;
            }
            (e.played, e.progress, e.favourite) = (m.played, m.progress, m.favourite);
            e.safe_detail = line.clone();
            true
        });
    }
}

/// A title was marked somewhere (its card's menu, Details, Undo): changes
/// it here too, on screen and in what is kept. Returns what it was, if it
/// is here.
pub(crate) fn mark(id: &str, change: impl Fn(&mut Marks)) -> Option<Marks> {
    MARKED.fetch_add(1, Ordering::SeqCst);
    let mut was = None;
    with_state(|s| {
        for e in &mut s.entries {
            let (card, kind) = e.card();
            if card != id {
                continue;
            }
            let show = kind == "series";
            let before = *was.get_or_insert(e.marks);
            change(&mut e.marks);
            if show {
                // Its card here is one episode (`Marks::of_show`): only the
                // heart is the show's.
                e.marks = Marks { favourite: e.marks.favourite, ..before };
            }
        }
    });
    if was.is_some() {
        show_marks(|card| card == id);
    }
    was
}

/// Takes back a watched mark the server refused. What it was may itself
/// have been a press that failed, so the server is asked too.
pub(crate) fn put_back(app: &AppRef, id: &str, was: Marks) {
    mark(id, |m| *m = Marks { favourite: m.favourite, ..was });
    refresh(app);
}

/// What Seerr is asked for an anime that is on the Calendar and not in the library.
pub(crate) fn want_of(entry: EntryId) -> Option<(Wanted, Request)> {
    let id = entry.anilist()?;
    with_state(|s| s.entries.iter().find(|e| e.library_id.is_none() && e.open == Open::Anime(id)).map(wish_for)).flatten()
}

fn wish_for(e: &Entry) -> (Wanted, Request) {
    let anilist = if let Open::Anime(id) = e.open { Some(id) } else { None };
    let film = e.kind == Kind::Movie;
    let place = e.on_seerr.iter().find(|p| p.movie == film).and_then(|p| Some((i32::try_from(p.tmdb).ok()?, p.season)));
    let target = match place {
        Some((tmdb, _)) if film => Target::movie(tmdb),
        Some((tmdb, season)) => Target::tv(tmdb, season.map_or(Of::Unclear, Of::Season)),
        None => Target::Search,
    };
    let wanted = Wanted { entry: anilist.map(EntryId::AniList), anilist, target, title: e.title.clone(), also: Vec::new(), year: None, movie: film };
    (wanted, if e.status == Status::Requested { Request::Requested } else { Request::Missing })
}

/// What the Calendar calls the card `id`, for a toast.
pub(crate) fn title_of(id: &str) -> Option<String> {
    with_state(|s| s.entries.iter().find(|e| e.card().0 == id).map(|e| e.title.clone())).flatten()
}

/// The poster that the page of the library's title `id` has. Cards here can show
/// another (AniList's or Seerr's), which turns into it on the way to the page.
/// Asked for along with the page, it is there in time.
fn library_poster(app: &AppRef, id: &str) -> Option<String> {
    let client = app.jf()?;
    let lib = with_state(|s| s.basis.as_ref()?.0.lib.clone()).flatten()?;
    kuragari_core::cards::page_poster(&client, lib.get(id)?)
}

/// The pointer rests on an entry: the poster of its page is loaded already, if
/// the card shows another one. It is kept, so each is only asked for once.
fn rested(app: &AppRef, w: &AppWindow, key: &str) {
    let shows = with_state(|s| {
        let e = s.entries.iter().find(|e| e.key == key)?;
        let Open::Item { id, .. } = &e.open else { return None };
        Some((id.clone(), e.image.clone()))
    });
    let Some((id, image)) = shows.flatten() else { return };
    let Some(client) = app.jf().filter(|_| !w.global::<AppState>().get_offline()) else { return };
    if image.is_some_and(|i| i.starts_with(client.base_url())) {
        return;
    }
    let Some(poster) = library_poster(app, &id) else { return };
    let images = app.images.clone();
    app.spawn(crate::downloads::link(), move |_, link| {
        // Not over cellular, like what Home loads ahead.
        if !matches!(link, Some(netcost::Link::Cellular | netcost::Link::Offline)) {
            images.load(poster, |_| {});
        }
    });
}

fn open(app: &AppRef, w: &AppWindow, key: &SharedString) {
    let target = with_state(|s| s.entries.iter().find(|e| e.key == key.as_str()).map(|e| e.open.clone())).flatten();
    match target {
        Some(Open::Item { id, kind }) => {
            let poster = library_poster(app, &id);
            w.global::<AppState>().invoke_open_item(id.as_str().into(), kind.into());
            crate::library::load_poster_early(app, id, poster);
        }
        Some(Open::Anime(id)) => crate::lists::open_anime(app, w, id),
        Some(Open::Title(id)) => crate::titles::open(app, w, &id),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_stays_set_aside_when_its_words_change() {
        let old = "Connect Seerr in Settings > Accounts to see your requests.";
        assert!(same_services(old, &["Seerr"]));
        assert!(!same_services(old, &["AniList"]));
        assert!(!same_services(old, &["AniList", "Seerr"]));
        assert!(!same_services("", &["Seerr"]));
    }
}
