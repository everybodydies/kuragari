//! Marking several episodes of a series at once, from its details page: a
//! season or all of them (the Mark watched button and an episode's menu),
//! or everything up to an episode (its menu, or Shift+W).
//!
//! Each episode is marked on its own rather than through its season: what
//! it was before is known, so Undo puts back every watched mark and resume
//! point, and the ones already right are left alone.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use jellyfin::Item;
use kuragari_core::marking::{Scope, in_scope};
use kuragari_core::marking::change::{self, Host, Marked, Outcome};
use kuragari_core::marking::later::{self, Later};
pub use kuragari_core::marking::{is_special, left_to_mark};
use slint::{ComponentHandle, Model, SharedString};

use crate::app::{App, AppRef, sync_model, update_rows};
use crate::downloads::{Downloads, Dropped, Hold};
use crate::library::thousands;
use crate::rewatch::until_exit;
use crate::{AppState, AppWindow, Opt};

/// See [`Host::marking_turn`].
pub(crate) static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A season on the details page.
#[derive(Debug, Clone, PartialEq)]
pub struct SeasonMark {
    id: String,
    name: String,
    /// 0 is Specials.
    number: Option<i32>,
    played: bool,
    unplayed: u32,
    episodes: u32,
}

impl SeasonMark {
    fn special(&self) -> bool {
        self.number == Some(0)
    }
}

/// The seasons that can be marked, Specials last.
pub fn seasons(seasons: &[Item]) -> Vec<SeasonMark> {
    let mut out: Vec<SeasonMark> = seasons
        .iter()
        .filter(|s| s.location_type.as_deref() != Some("Virtual"))
        .map(|s| SeasonMark {
            id: s.id.clone(),
            name: s.name.clone(),
            number: s.index_number,
            played: s.played(),
            unplayed: s.user_data.as_ref().and_then(|u| u.unplayed_item_count).unwrap_or(0),
            episodes: s.child_count.unwrap_or(0),
        })
        .collect();
    out.sort_by_key(SeasonMark::special);
    out
}

thread_local! {
    /// The seasons of the open series (UI thread).
    static SEASONS: RefCell<Vec<SeasonMark>> = const { RefCell::new(Vec::new()) };
}

/// A row of the button's menu.
#[derive(Debug, PartialEq)]
struct Row {
    scope: Scope,
    name: String,
    detail: String,
    /// Nothing to change there.
    done: bool,
}

/// Whether the button marks unwatched: every season is watched (Specials
/// aside, when there are others).
fn all_watched(seasons: &[SeasonMark]) -> bool {
    let only_specials = seasons.iter().all(SeasonMark::special);
    !seasons.is_empty() && seasons.iter().filter(|s| only_specials || !s.special()).all(|s| s.played)
}

/// "All seasons" (Specials aside) when there are two or more, then each.
fn rows(seasons: &[SeasonMark]) -> Vec<Row> {
    let unwatch = all_watched(seasons);
    let row = |scope, name: &str, played: bool, unplayed: u32, episodes: u32| {
        let plural = |n: u32| if n == 1 { "" } else { "s" };
        let detail = match (unwatch, played) {
            (false, true) => "Watched".to_string(),
            (false, false) if unplayed > 0 && unplayed < episodes => format!("{} left", thousands(unplayed)),
            // Specials can still be unwatched when everything else isn't.
            (true, false) if unplayed >= episodes => "Unwatched".to_string(),
            _ if episodes == 0 => String::new(),
            _ => format!("{} episode{}", thousands(episodes), plural(episodes)),
        };
        let done = if unwatch { !played && unplayed >= episodes } else { played };
        Row { scope, name: name.to_string(), detail, done }
    };
    let regular: Vec<&SeasonMark> = seasons.iter().filter(|s| !s.special()).collect();
    let mut out = Vec::new();
    if regular.len() > 1 {
        out.push(row(
            Scope::All,
            "All seasons",
            regular.iter().all(|s| s.played),
            regular.iter().map(|s| s.unplayed).sum(),
            regular.iter().map(|s| s.episodes).sum(),
        ));
    }
    out.extend(seasons.iter().map(|s| row(scope_of(s), &s.name, s.played, s.unplayed, s.episodes)));
    out
}

fn scope_of(s: &SeasonMark) -> Scope {
    Scope::Season { id: s.id.clone(), name: s.name.clone(), special: s.special() }
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let on = |f: fn(&AppRef, &AppWindow, i32)| {
        let (app, ui) = (app.clone(), w.as_weak());
        move |n: i32| {
            if let Some(w) = ui.upgrade() {
                f(&app, &w, n);
            }
        }
    };
    st.on_mark_season(on(|app, w, row| {
        let picked = SEASONS.with_borrow(|s| {
            let row = rows(s).into_iter().nth(usize::try_from(row).ok()?).filter(|r| !r.done)?;
            Some((row.scope, !all_watched(s)))
        });
        if let Some((scope, played)) = picked {
            start(app, w, scope, played);
        }
    }));
    let open_season = on(|app, w, _| {
        if let Some(s) = open_season(w) {
            start(app, w, scope_of(&s), !s.played);
        }
    });
    st.on_mark_open_season(move || open_season(0));
    let (app, ui) = (app.clone(), w.as_weak());
    st.on_mark_up_to(move |id| {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        if crate::downloads::is_on_server(&st.get_details().id) {
            start(&app, &w, Scope::UpTo(id.to_string()), true);
        } else if st.get_download_show_episodes().iter().any(|e| e.id == id && !e.played) {
            // Only that one can be named to the server.
            st.invoke_toggle_played(id);
        }
    });
}

/// The season whose episodes the page shows.
fn open_season(w: &AppWindow) -> Option<SeasonMark> {
    let st = w.global::<AppState>();
    let id = st.get_seasons().row_data(usize::try_from(st.get_selected_season()).ok()?)?.id;
    SEASONS.with_borrow(|all| all.iter().find(|s| id == s.id.as_str()).cloned())
}

/// Shows the button for these seasons on the details page (none: no button).
pub fn offer(w: &AppWindow, seasons: Vec<SeasonMark>) {
    let options = rows(&seasons)
        .into_iter()
        .enumerate()
        .map(|(i, r)| Opt { label: r.name.into(), value: i as i32, detail: r.detail.into(), disabled: r.done, ..Opt::default() })
        .collect();
    let st = w.global::<AppState>();
    st.set_mark_unwatches(all_watched(&seasons));
    SEASONS.set(seasons);
    // In place, so an open menu stays.
    if let Some(new) = sync_model(&st.get_mark_options(), options, |o| o.label.clone()) {
        st.set_mark_options(new);
    }
}

/// Whether a season before this one still has something to watch.
pub fn left_before(season: &str) -> bool {
    SEASONS.with_borrow(|all| {
        let number = all.iter().find(|s| s.id == season).and_then(|s| s.number);
        all.iter().any(|s| before(s, number) && !s.played)
    })
}

/// Whether something before a downloaded episode of the open show may still be
/// to watch, as far as the page heard of the show from the server.
pub fn may_be_left_before(w: &AppWindow, item: &Item) -> bool {
    let st = w.global::<AppState>();
    if item.series_id.as_deref() != Some(st.get_details().id.as_str()) {
        return false;
    }
    let season = item.season_id.as_deref().filter(|_| !is_special(item));
    let shown = st.get_episodes();
    if let Some(at) = shown.iter().position(|e| e.id == item.id.as_str()) {
        // Marked since they were loaded, they may all be watched.
        let left = || shown.iter().take(at).any(|e| !e.played) || season.is_some_and(left_before);
        return shown.row_data(at).is_some_and(|e| e.behind) && left();
    }
    let Some(season) = season else { return false };
    // The page has another season's episodes: which of this one's are left
    // isn't known, only that some are.
    let some_here = || SEASONS.with_borrow(|all| all.iter().any(|s| s.id == season && !s.played));
    left_before(season) || (item.index_number.is_some_and(|n| n > 1) && some_here())
}

/// Whether this is the season of Specials.
pub fn is_specials(season: &str) -> bool {
    SEASONS.with_borrow(|all| specials_in(all, season))
}

/// The same for a show whose page isn't open.
pub fn specials_in(all: &[SeasonMark], season: &str) -> bool {
    all.iter().any(|s| s.id == season && s.special())
}

/// Whether `s` comes before season `number`. Specials come before nothing
/// and after nothing.
fn before(s: &SeasonMark, number: Option<i32>) -> bool {
    !s.special() && matches!((s.number, number), (Some(a), Some(b)) if a < b)
}

impl Host for App {
    type Hold = Hold;

    fn marking_turn(&self) -> &tokio::sync::Mutex<()> {
        &ONE_AT_A_TIME
    }

    fn hold(self: &Arc<Self>, ids: &[String]) -> Hold {
        crate::downloads::hold_marked(self, ids)
    }

    fn release(self: &Arc<Self>, hold: Hold) {
        self.rt.spawn(async move {
            tokio::time::sleep(SETTLE).await;
            drop(hold);
        });
    }

    fn drop_unsent(self: &Arc<Self>, ids: &[String], played: bool) -> Dropped {
        crate::downloads::drop_unsent(self, ids, played)
    }

    fn drop_place(self: &Arc<Self>, id: &str) -> Dropped {
        crate::downloads::drop_place(self, id)
    }

    fn unsent_again(self: &Arc<Self>, dropped: &Dropped, undone: impl Fn(&str) -> bool) {
        crate::downloads::unsent_again(self, dropped, undone);
    }

    /// They are told once their [`Hold`] ends.
    fn downloads_marked(self: &Arc<Self>, _: &[String], _: bool) {}

    /// The next message, which every mark brings, ends the offer before it.
    fn marked_again(&self, _: &[String]) {}

    fn downloads(&self) -> Option<&Downloads> {
        crate::downloads::downloads()
    }

    fn watching_again(self: &Arc<Self>) {
        crate::downloads::finished::watching_again(self);
    }

    fn downloads_changed(self: &Arc<Self>) {
        crate::downloads::save_and_show(self);
    }

    fn send_soon(&self) {
        crate::downloads::wake_sync();
    }

    fn newly_watched(self: &Arc<Self>, items: &[Item]) {
        items.iter().for_each(|item| crate::downloads::finished::note(self, item, false));
    }

    fn look_tells(&self) -> bool {
        crate::elsewhere::looks(self)
    }
}

/// How long downloads are left alone after a mark or its Undo: an answer
/// from before it may still be on its way (requests end after 30 s).
const SETTLE: Duration = Duration::from_secs(35);

/// Offers Undo. Only when that ends do the downloads hear of the marks.
fn offer_undo(app: &AppRef, message: impl Into<String>, m: Marked<App>) {
    // Either Undo is pressed or its offer ends.
    let offered = Arc::new(Mutex::new(Some(m)));
    let left = offered.clone();
    let take = |m: &Mutex<Option<Marked<App>>>| m.lock().unwrap_or_else(PoisonError::into_inner).take();
    app.toast_undo(
        message,
        crate::app::UNDO_DELETE,
        move |app, _| {
            if let Some(m) = take(&offered) {
                undo(app, m);
            }
        },
        move |app| {
            if let Some(m) = take(&left) {
                let app2 = app.clone();
                let changing = crate::elsewhere::changing();
                app.keep_until_exit(app.rt.spawn(async move {
                    let _changing = changing;
                    let turn = ONE_AT_A_TIME.lock().await;
                    change::settle(&app2, m, turn).await;
                }));
            }
        },
    );
}

/// The same for one that waits for the server, which hears of it only once
/// that ends. `done` hears whether the mark stays.
pub(crate) fn offer_undo_later(app: &AppRef, w: &AppWindow, message: impl Into<String>, kept: Later, done: impl FnOnce(&AppWindow, bool) + Send + 'static) {
    crate::favourites::mark_home_behind();
    crate::library::name_next_here(app, w);
    let offered = Arc::new(Mutex::new(Some((kept, done))));
    let left = offered.clone();
    app.toast_undo(
        message,
        crate::app::UNDO_DELETE,
        move |app, _| {
            let Some((kept, done)) = offered.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
            let app2 = app.clone();
            app.spawn_change(async move { later::undo(&app2, kept).await }, {
                let app = app.clone();
                move |w, undone| {
                    done(w, !undone);
                    if undone {
                        crate::library::watched_mark_undone(&app, w);
                    } else {
                        app.toast("Too late to undo that", true);
                    }
                    crate::favourites::mark_home_behind();
                    crate::library::name_next_here(&app, w);
                    crate::library::refresh_current(&app, w);
                }
            });
        },
        move |app| {
            let Some((kept, done)) = left.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
            drop(kept);
            crate::downloads::wake_sync();
            app.on_ui(move |w| done(w, true));
        },
    );
}

fn start(app: &AppRef, w: &AppWindow, scope: Scope, played: bool) {
    // Before the page changes: signed out, nothing would put it back.
    if app.jf().is_none() {
        return;
    }
    let d = w.global::<AppState>().get_details();
    let shown = show(w, &scope, played);
    run(app, d.id.to_string(), scope, played, move |w, ok| {
        if !ok {
            show_again(w, shown);
        }
    });
}

/// Marks downloaded episodes of the open show that were picked one by one.
pub(crate) fn mark_picked(app: &AppRef, w: &AppWindow, ids: Vec<String>, played: bool) {
    start(app, w, Scope::Picked(ids), played);
}

/// Marks the downloaded episodes `ids` of a show from its card in Downloads.
pub(crate) fn mark_downloads(app: &AppRef, w: &AppWindow, series: String, ids: Vec<String>, played: bool) {
    // As in `start`.
    if app.jf().is_none() {
        return;
    }
    let shown = crate::downloads::show_marked(w, &ids, played);
    run(app, series, Scope::Picked(ids), played, move |w, ok| {
        if !ok {
            crate::downloads::show_as_before(w, shown);
        }
    });
}

/// Marks a whole show from its card. `done` hears whether it
/// worked.
pub(crate) fn mark_show(app: &AppRef, series: String, played: bool, done: impl FnOnce(&AppWindow, bool) + Send + 'static) {
    run(app, series, Scope::Show, played, done);
}

fn run(app: &AppRef, series: String, scope: Scope, played: bool, done: impl FnOnce(&AppWindow, bool) + Send + 'static) {
    let Some(client) = app.jf() else { return };
    let app2 = app.clone();
    let seconds = crate::app::UNDO_DELETE.as_secs() as u32;
    let work = async move {
        let outcome = change::mark(&app2, client, series, scope, played, seconds).await;
        if !played && matches!(outcome, Ok(Outcome::Done(..) | Outcome::Later(_))) {
            crate::downloads::finished::forget_now();
        }
        outcome
    };
    app.spawn(until_exit(app, work), {
        let app = app.clone();
        move |w, result| {
            match result {
                // Nobody to load it from again.
                Ok(Outcome::Later(kept)) => return offer_undo_later(&app, w, kept.message.clone(), kept, done),
                Ok(Outcome::Nothing) => {
                    done(w, true);
                    app.toast("Nothing left to change there", false);
                }
                Ok(Outcome::Done(message, m)) => {
                    done(w, true);
                    offer_undo(&app, message, m);
                }
                Ok(Outcome::Partly(m)) => {
                    done(w, false);
                    offer_undo(&app, format!("{}: press Undo to put them back", change::partly(played)), m);
                }
                Err(e) => {
                    done(w, false);
                    crate::library::watched_mark_undone(&app, w);
                    let what = if played { "Couldn't mark them watched" } else { "Couldn't mark them unwatched" };
                    crate::library::report(&app, w, what, &e);
                }
            }
            // Its Continue Watching and Next Up cards are of single episodes.
            crate::favourites::mark_home_behind();
            crate::library::refresh_current(&app, w);
        }
    });
}

fn undo(app: &AppRef, m: Marked<App>) {
    if crate::downloads::account(app) != m.account() {
        app.toast("Couldn't undo that: it was marked with another account", true);
        return;
    }
    // The show, and how many episodes it had left.
    let whole = m.whole.then(|| (m.series.clone(), m.played, m.left_before as i32));
    let ids = m.ids();
    let app2 = app.clone();
    let seconds = crate::app::UNDO_DELETE.as_secs() as u32;
    let work = async move {
        let turn = ONE_AT_A_TIME.lock().await;
        crate::downloads::finished::forget_now();
        change::undo(&app2, m, seconds, turn).await
    };
    app.spawn(until_exit(app, work), {
        let app = app.clone();
        move |w, result| {
            match result {
                Ok(None) => {
                    crate::downloads::show_unmarked(w, |e| ids.iter().any(|id| e.has_version(id)));
                    if let Some((series, marked, left)) = whole {
                        crate::card_menu::show_marked(w, &series, !marked, if marked { left } else { 0 });
                    }
                    crate::library::watched_mark_undone(&app, w);
                }
                // Offered again: the cleanup would delete for good what the
                // user wants back.
                Ok(Some(m)) => offer_undo(&app, "Couldn't undo all of it. Press Undo to try again", m),
                Err(e) => crate::library::report(&app, w, "Couldn't undo that", &e),
            }
            crate::favourites::mark_home_behind();
            crate::library::refresh_current(&app, w);
        }
    });
}

/// What the page showed before [`show`]: episodes (id, watched, progress)
/// and the seasons of the series.
struct Shown {
    series: SharedString,
    episodes: Vec<(SharedString, bool, f32)>,
    seasons: Vec<SeasonMark>,
    /// The downloads that were marked with them, and their marks from before.
    downloads: Vec<(String, Option<crate::downloads::Mark>)>,
}

/// Changes the page at once; a reload follows when the server has it.
fn show(w: &AppWindow, scope: &Scope, played: bool) -> Shown {
    let st = w.global::<AppState>();
    let open = open_season(w);
    let episodes = st.get_episodes();
    let series = st.get_details().id;
    let mut downloaded: Vec<Item> = crate::downloads::show_entries(&series).into_iter().map(|e| e.item).collect();
    let number = match scope {
        // From the Downloaded side.
        Scope::UpTo(id) if !episodes.iter().any(|e| e.id == id.as_str()) => downloaded.iter().find(|e| e.id == *id).and_then(|e| e.parent_index_number),
        _ => open.as_ref().and_then(|s| s.number),
    };
    if let Scope::Season { id, .. } = scope {
        downloaded.retain(|e| e.season_id.as_ref() == Some(id));
    }
    let ids: Vec<String> = in_scope(downloaded, scope).into_iter().map(|e| e.id).collect();
    let downloads = crate::downloads::show_marked(w, &ids, played);
    let shown = match scope {
        Scope::All if !open.as_ref().is_some_and(SeasonMark::special) => episodes.row_count(),
        Scope::Season { id, .. } if open.as_ref().is_some_and(|s| s.id == *id) => episodes.row_count(),
        Scope::UpTo(id) => episodes.iter().position(|e| e.id == id.as_str()).map_or(0, |i| i + 1),
        _ => 0,
    };
    let picked = |id: &str| matches!(scope, Scope::Picked(ids) if ids.iter().any(|i| i == id));
    let before_change = Shown {
        series,
        episodes: episodes.iter().enumerate().filter(|(i, e)| *i < shown || picked(&e.id)).map(|(_, e)| (e.id, e.played, e.progress)).collect(),
        seasons: SEASONS.with_borrow(Vec::clone),
        downloads,
    };
    for i in 0..episodes.row_count() {
        if let Some(mut e) = episodes.row_data(i)
            && (i < shown || picked(&e.id))
            && e.played != played
        {
            e.played = played;
            e.progress = 0.0;
            episodes.set_row_data(i, e);
        }
    }
    let mut seasons = before_change.seasons.clone();
    for s in &mut seasons {
        let hit = match scope {
            Scope::Show => true,
            Scope::All => !s.special(),
            Scope::Season { id, .. } => s.id == *id,
            Scope::UpTo(_) => before(s, number),
            // The server says what is left of a season then.
            Scope::Picked(_) => false,
        };
        if hit {
            s.played = played;
            s.unplayed = if played { 0 } else { s.episodes };
        }
    }
    show_seasons(w, seasons);
    before_change
}

/// Takes [`show`] back, if the page still shows that series.
fn show_again(w: &AppWindow, before: Shown) {
    crate::downloads::show_as_before(w, before.downloads);
    let st = w.global::<AppState>();
    if st.get_details().id != before.series {
        return;
    }
    let episodes = st.get_episodes();
    for (id, played, progress) in before.episodes {
        update_rows(
            &episodes,
            |e| e.id == id,
            |e| {
                e.played = played;
                e.progress = progress;
            },
        );
    }
    show_seasons(w, before.seasons);
}

/// The checks on the season chips, and the button.
fn show_seasons(w: &AppWindow, seasons: Vec<SeasonMark>) {
    let chips = w.global::<AppState>().get_seasons();
    for s in &seasons {
        update_rows(
            &chips,
            |c| c.id == s.id.as_str() && c.played != s.played,
            |c| {
                c.played = s.played;
                c.unplayed = s.unplayed as i32;
            },
        );
    }
    offer(w, seasons);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn season(number: i32, unplayed: u32) -> SeasonMark {
        SeasonMark {
            id: format!("s{number}"),
            name: if number == 0 { "Specials".into() } else { format!("Season {number}") },
            number: Some(number),
            played: unplayed == 0,
            unplayed,
            episodes: 10,
        }
    }

    fn shown(seasons: &[SeasonMark]) -> Vec<(String, String, bool)> {
        rows(seasons).into_iter().map(|r| (r.name, r.detail, r.done)).collect()
    }

    fn row(name: &str, detail: &str, done: bool) -> (String, String, bool) {
        (name.into(), detail.into(), done)
    }

    #[test]
    fn the_menu_while_something_is_left() {
        let all = [season(1, 0), season(2, 4), season(3, 10), season(0, 3)];
        assert!(!all_watched(&all));
        assert_eq!(
            shown(&all),
            [
                row("All seasons", "14 left", false),
                row("Season 1", "Watched", true),
                row("Season 2", "4 left", false),
                row("Season 3", "10 episodes", false),
                row("Specials", "3 left", false),
            ]
        );
    }

    #[test]
    fn once_all_are_watched_it_marks_unwatched() {
        // Specials don't hold it back, as for Rewatch.
        let all = [season(1, 0), season(2, 0), season(0, 10)];
        assert!(all_watched(&all));
        assert_eq!(
            shown(&all),
            [
                row("All seasons", "20 episodes", false),
                row("Season 1", "10 episodes", false),
                row("Season 2", "10 episodes", false),
                row("Specials", "Unwatched", true),
            ]
        );
        assert_eq!(shown(&[season(1, 10)]), [row("Season 1", "10 episodes", false)], "one season: nothing to choose");
        assert!(all_watched(&[season(0, 0)]) && !all_watched(&[season(0, 1)]) && !all_watched(&[]));
        let one = SeasonMark { episodes: 1, ..season(1, 1) };
        assert_eq!(shown(&[one]), [row("Season 1", "1 episode", false)]);
    }

    #[test]
    fn earlier_seasons_leave_specials_out() {
        SEASONS.set(vec![season(1, 0), season(2, 4), season(3, 10), season(0, 3)]);
        assert!(!left_before("s1") && !left_before("s2") && left_before("s3"));
        assert!(!left_before("s0"));
    }
}
