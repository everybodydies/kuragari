//! AniList airing schedule: the next episode's countdown on an anime's
//! details page ("Episode 8 airs in 3 days · Sat 18:30") and the "Airing
//! this week" row on Home (library shows on your Watching and planning lists,
//! on AniList and Simkl, soonest first).
//!
//! The countdown needs AniList to be connected, the row either service. They
//! stay hidden otherwise, or when nothing matches. A clock keeps the wording
//! current while they show.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jellyfin::{Item, ItemKind};
use kuragari_core::again::noting;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use kuragari_core::airing::{self, Now, ROW_TITLE, Upcoming, card_label};
use trackers::anilist::{MediaListEntry, NextAiring};

use crate::again::{self, Part};
use crate::app::{AppRef, model, update_rows};
use crate::library::{CardData, ToCard, load_card_images, poster_card};
use crate::{Airing, AppState, AppWindow, Card, HomeRow, Screen};


/// Bumped by each Home load and each details page.
static HOME_GEN: AtomicU64 = AtomicU64::new(0);
static DETAILS_GEN: AtomicU64 = AtomicU64::new(0);

/// What the clock updates: the Home row's cards and the open page's pill.
#[derive(Default)]
struct Shown {
    /// (series id, next episode) per card of the Home row.
    home: Vec<(String, Upcoming)>,
    /// (series id, next episode) for the open details page.
    details: Option<(String, NextAiring)>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { home: Vec::new(), details: None });

thread_local! {
    /// The row's cards as last shown (UI thread), put back at once when Home
    /// reloads so the row doesn't pop in late and push the rows below down.
    /// (server|user key, cards)
    static LAST_ROW: RefCell<(String, Vec<Card>)> = const { RefCell::new((String::new(), Vec::new())) };
}

fn shown() -> std::sync::MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// AniList saved `entry`: the kept list and the Calendar follow.
pub(crate) fn entry_saved(entry: &MediaListEntry) {
    if kuragari_core::followed::entry_saved(entry) {
        crate::calendar::changed();
    }
}

/// `media_id` was taken off the list.
pub(crate) fn entry_removed(media_id: u64) {
    kuragari_core::followed::entry_removed(media_id);
    crate::calendar::changed();
}

pub fn init(app: &AppRef) {
    let timer = Box::leak(Box::new(slint::Timer::default()));
    let ui = app.ui.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(30), move || {
        let Some(w) = ui.upgrade() else { return };
        tick(&w);
    });
}

/// Rewrites the countdowns for the current time.
fn tick(w: &AppWindow) {
    let st = w.global::<AppState>();
    let now = Now::current();
    let s = shown();
    match st.get_screen() {
        Screen::Home if !s.home.is_empty() => {
            if let Some(cards) = row_cards(w) {
                for (id, next) in &s.home {
                    let text = card_label(*next, now);
                    update_rows(&cards, |c| c.id == id.as_str() && c.subtitle != text.as_str(), |c| {
                        c.subtitle = text.as_str().into();
                    });
                }
            }
        }
        Screen::Details => {
            if let Some((id, next)) = &s.details
                && st.get_details().id == id.as_str()
            {
                let a = to_airing(*next, now);
                if a != st.get_airing() {
                    st.set_airing(a);
                }
            }
        }
        _ => {}
    }
}

/// The details pill; empty (episode 0) once it aired.
fn to_airing(next: NextAiring, now: Now) -> Airing {
    let Some(a) = airing::countdown(next, now) else { return Airing::default() };
    Airing { episode: i32::try_from(a.episode).unwrap_or(0), when: a.when.into(), at: a.at.into(), soon: a.soon }
}

// ----- Details page -------------------------------------------------------------------

/// Hides the pill (another title is opening).
pub fn clear(w: &AppWindow) {
    DETAILS_GEN.fetch_add(1, Ordering::SeqCst);
    shown().details = None;
    w.global::<AppState>().set_airing(Airing::default());
}

/// Shows `next` on the open details page, which is `id`'s.
pub fn show(w: &AppWindow, id: &str, next: NextAiring) {
    let a = to_airing(next, Now::current());
    if a.episode == 0 {
        return;
    }
    shown().details = Some((id.to_owned(), next));
    w.global::<AppState>().set_airing(a);
}

/// The match of `item`, open on the details page, was corrected: what is
/// showing may be another title's schedule.
pub fn match_changed(app: &AppRef, w: &AppWindow, item: &Item, next_up: Option<Item>) {
    clear(w);
    load_details(app, w, item, next_up);
    if row_cards(w).is_some() {
        load_home(app, w);
    }
}

/// Looks up the next episode for a series page. `next_up` is the episode
/// Play starts: its AniList entry is asked first, then (for a show you are
/// caught up on, whose page maps to an older season) your Watching and
/// Planning lists.
pub fn load_details(app: &AppRef, w: &AppWindow, item: &Item, next_up: Option<Item>) {
    // The same page refreshing (back from the player) keeps its pill until
    // the new answer is in; another title starts empty.
    let same = shown().details.as_ref().is_some_and(|(id, _)| *id == item.id);
    if same {
        DETAILS_GEN.fetch_add(1, Ordering::SeqCst);
    } else {
        clear(w);
    }
    if item.kind != ItemKind::Series {
        return;
    }
    if crate::tracking::anilist_client().is_none() {
        return;
    }
    again::begin(app, Part::NextEpisode);
    let generation = DETAILS_GEN.load(Ordering::SeqCst);
    let id = item.id.clone();
    let (app2, app3) = (app.clone(), app.clone());
    let item = item.clone();
    let (item2, next_up2) = (item.clone(), next_up.clone());
    app.spawn(
        noting(async move {
            let next = airing::next_of(&app2, &item, next_up.as_ref()).await;
            next.unwrap_or_else(|e| {
                log::info!("next episode of {}: {e}", item.name);
                None
            })
        }),
        move |w, (next, missed)| {
            let st = w.global::<AppState>();
            if DETAILS_GEN.load(Ordering::SeqCst) != generation || st.get_details().id != id.as_str() {
                return;
            }
            again::settle(&app3, Part::NextEpisode, missed, move |app, w| {
                if DETAILS_GEN.load(Ordering::SeqCst) == generation {
                    load_details(app, w, &item2, next_up2.clone());
                }
            });
            if let Some(next) = next {
                show(w, &id, next);
            }
        },
    );
}

// ----- Home row -----------------------------------------------------------------------

/// The cards of the Home row, if it is showing.
fn row_cards(w: &AppWindow) -> Option<ModelRc<Card>> {
    w.global::<AppState>()
        .get_home_rows()
        .iter()
        .find(|r| r.title == ROW_TITLE)
        .map(|r| r.cards)
}

fn home_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    row_cards(w).into_iter().collect()
}

/// Adds the row to Home once Home's own rows are in (called after each Home
/// load). It goes after the wide rows (Continue Watching, Next Up).
pub fn load_home(app: &AppRef, w: &AppWindow) {
    let by_itself = again::begin(app, Part::Airing);
    let generation = HOME_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let on = crate::prefs::get().home_rows.shows(crate::home_rows::AIRING);
    let connected = crate::tracking::anilist_client().is_some() || crate::tracking::simkl_client().is_some();
    let (true, true, Some(jf)) = (on, connected, app.jf()) else {
        w.global::<AppState>().set_airing_loading(false);
        set_row(w, String::new(), Vec::new(), Vec::new(), false);
        return;
    };
    // Home's rows were just replaced: put the last row back while it
    // refreshes (only for the same server and user).
    let key = crate::anime_match::cache_key(&jf);
    let last = LAST_ROW.with(|r| {
        let r = r.borrow();
        if r.0 == key { r.1.clone() } else { Vec::new() }
    });
    if !last.is_empty() && !by_itself {
        let airing = shown().home.clone();
        set_row(w, key.clone(), last, airing, false);
        tick(w);
    }
    if !by_itself {
        w.global::<AppState>().set_airing_loading(true);
    }
    let app2 = app.clone();
    app.spawn(
        noting(async move {
            let found = airing::this_week(&app2, &jf).await?;
            Some(found.into_iter().map(|(series, next)| (poster_card(&jf, &series), next)).collect::<Vec<_>>())
        }),
        {
            let app = app.clone();
            move |w, (result, missed)| {
                if HOME_GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                again::settle(&app, Part::Airing, missed, load_home);
                w.global::<AppState>().set_airing_loading(false);
                // A failed lookup keeps whatever the row showed before.
                let Some(found) = result else { return };
                let now = Now::current();
                let (cards, next): (Vec<CardData>, Vec<Upcoming>) = found.into_iter().unzip();
                // Keep posters already loaded, so they don't blink.
                let old: Vec<Card> = row_cards(w).map(|m| m.iter().collect()).unwrap_or_default();
                let rows: Vec<Card> = cards
                    .iter()
                    .zip(&next)
                    .map(|(c, n)| {
                        let mut card = c.to_card();
                        card.subtitle = card_label(*n, now).into();
                        card.finale = n.last;
                        if let Some(o) = old.iter().find(|o| o.id == card.id && o.has_image) {
                            card.image = o.image.clone();
                            card.has_image = true;
                        }
                        card
                    })
                    .collect();
                set_row(w, key, rows, cards.iter().map(|c| c.id.clone()).zip(next).collect(), true);
                load_card_images(&app, &cards, home_models);
            }
        },
    );
}

/// Puts the row in place (or takes it out when `cards` is empty). `arrive`:
/// a row that wasn't there settles in with Home's row entrance; the cached
/// row put back right after a reload doesn't (it was only just replaced).
fn set_row(w: &AppWindow, key: String, cards: Vec<Card>, airing: Vec<(String, Upcoming)>, arrive: bool) {
    shown().home = airing;
    LAST_ROW.with(|r| *r.borrow_mut() = (key, cards.clone()));
    let rows = w.global::<AppState>().get_home_rows();
    let Some(vec) = rows.as_any().downcast_ref::<VecModel<HomeRow>>() else { return };
    let old = (0..vec.row_count()).find(|&i| vec.row_data(i).is_some_and(|r| r.title == ROW_TITLE));
    if cards.is_empty() {
        if let Some(i) = old {
            vec.remove(i);
            crate::prefs::arrange_home(w);
        }
        return;
    }
    let row = HomeRow {
        key: crate::home_rows::AIRING.into(),
        title: SharedString::from(ROW_TITLE),
        cards: model(cards),
        ..Default::default()
    };
    match old {
        Some(i) => vec.set_row_data(i, row),
        None => {
            let at = (0..vec.row_count()).take_while(|&i| vec.row_data(i).is_some_and(|r| r.wide)).count();
            if arrive {
                w.global::<AppState>().set_home_enter(true);
            }
            vec.insert(at, row);
        }
    }
    crate::prefs::arrange_home(w);
}
