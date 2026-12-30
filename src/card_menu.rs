//! The card actions menu's server side (`ui/card-menu.slint`): Mark watched
//! or unwatched, Remove from Continue Watching and Go to series (favourites
//! are in `favourites.rs`). Play, Open details and Request go straight to
//! their own callbacks.
//!
//! Changes are optimistic: every card for the item (Home, Library, Search,
//! AniList's "In your library") changes at once, and goes back as it was,
//! with an error toast, if the server says no.
//!
//! Jellyfin has no "hide from Continue Watching" call. Its resume list is
//! the items with a resume point that aren't watched, so removing one sets
//! its resume point to 0 (`update_user_data` with PlaybackPositionTicks 0,
//! the watched state left alone), which is what Jellyfin's web client does.

use std::sync::{Mutex, PoisonError};

use kuragari_core::elsewhere;
use kuragari_core::marking::change::{self, Host, MarkedOne, One, Place};
use kuragari_core::marking::{later, marked};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::app::{App, AppRef, ToastKind};
use crate::library::{refresh_current, report};
use crate::versions::ResumePoints;
use crate::{AppState, AppWindow, Card, HomeRow};

/// An Undo that failed is offered again: nobody else knows how it was.
const TRY_AGAIN: &str = "Couldn't put it back. Press Undo to try again";

pub fn init(app: &AppRef, w: &AppWindow) {
    let a = app.clone();
    w.global::<AppState>().on_card_action(move |action, id, kind| {
        let Some(w) = a.ui.upgrade() else { return };
        let (id, kind) = (id.to_string(), kind.to_string());
        match action.as_str() {
            "watched" => set_watched(&a, &w, id, kind, true),
            "unwatched" => set_watched(&a, &w, id, kind, false),
            "favourite" | "unfavourite" => {
                let title = card_title(&w, &id);
                crate::favourites::set(&a, &w, id, action == "favourite", &title);
            }
            "unresume" => remove_from_resume(&a, &w, id),
            "series" => crate::library::open_series_at(&a, &w, id),
            other => log::warn!("unknown card action {other:?}"),
        }
    });
}

/// Every card list a menu can be opened on (the Calendar keeps its own:
/// `calendar::mark`).
pub(crate) fn card_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    let st = w.global::<AppState>();
    let mut models: Vec<ModelRc<Card>> = st.get_home_rows().iter().chain(st.get_discover_rows().iter()).map(|r| r.cards).collect();
    models.extend(st.get_lists_discover().iter().map(|r| r.cards));
    models.extend(st.get_finds().iter().map(|f| f.items));
    models.extend(crate::library::library_models(w));
    models.extend([
        st.get_search_library(),
        st.get_lists_have(),
        st.get_browse_items(),
        st.get_search_own(),
        st.get_person_library(),
        st.get_extra_videos(),
        st.get_collection(),
        st.get_similar(),
    ]);
    models
}

/// Cards as they were before an optimistic change: (list, row, card).
type Snapshot = Vec<(ModelRc<Card>, usize, Card)>;

/// What an optimistic change needs to be taken back. Models aren't `Send`,
/// so it waits here on the UI thread while the request runs, under a key.
enum Pending {
    Cards(Snapshot),
    Removed(Option<Removed>),
}

thread_local! {
    static PENDING: std::cell::RefCell<(u64, std::collections::HashMap<u64, Pending>)> =
        std::cell::RefCell::new((0, std::collections::HashMap::new()));
}

fn park(p: Pending) -> u64 {
    PENDING.with(|cell| {
        let mut cell = cell.borrow_mut();
        cell.0 += 1;
        let key = cell.0;
        cell.1.insert(key, p);
        key
    })
}

fn unpark(key: u64) -> Option<Pending> {
    PENDING.with(|cell| cell.borrow_mut().1.remove(&key))
}

/// Takes back the change parked under `key`.
fn undo_change(w: &AppWindow, key: u64) {
    match unpark(key) {
        Some(Pending::Cards(before)) => restore(before),
        Some(Pending::Removed(Some(r))) => put_back(w, r),
        _ => {}
    }
}

/// Changes every card for `id`, returning what they were.
fn change_cards(w: &AppWindow, id: &str, update: impl Fn(&mut Card)) -> Snapshot {
    let mut before = Vec::new();
    for m in card_models(w) {
        for i in 0..m.row_count() {
            if let Some(mut c) = m.row_data(i)
                && c.id == id
            {
                before.push((m.clone(), i, c.clone()));
                update(&mut c);
                m.set_row_data(i, c);
            }
        }
    }
    before
}

/// Puts cards back, where the list still holds the same item there (a
/// reload in between may have replaced it). A favourite changed meanwhile
/// stays: it has a request of its own. So does the poster, which may have
/// loaded since.
fn restore(before: Snapshot) {
    for (m, i, c) in before {
        if let Some(now) = m.row_data(i).filter(|now| now.id == c.id) {
            let Card { favourite, image, image_blurred, has_image, .. } = now;
            m.set_row_data(i, Card { favourite, image, image_blurred, has_image, ..c });
        }
    }
}

/// What a card shows once it is watched or not.
fn mark(c: &mut Card, played: bool) {
    c.played = played;
    if played {
        c.progress = 0.0;
        c.unplayed_count = 0;
    }
}

/// A series' mark was taken back: every card of it says so, with `unplayed`
/// episodes left.
pub(crate) fn show_marked(w: &AppWindow, series: &str, played: bool, unplayed: i32) {
    change_cards(w, series, |c| {
        mark(c, played);
        c.unplayed_count = unplayed;
    });
    crate::person::set_played(series, played);
    let _ = crate::calendar::mark(series, |m| m.set_played(played));
}

/// Only something that plays gets Undo here: for a season Jellyfin marks
/// every episode, and the episodes' earlier states aren't kept. A series
/// goes through [`crate::watched`], which keeps them.
fn plays(kind: &str) -> bool {
    matches!(kind, "movie" | "episode" | "extra" | "other")
}

fn set_watched(app: &AppRef, w: &AppWindow, id: String, kind: String, played: bool) {
    let Some(client) = app.jf() else { return };
    let title = card_title(w, &id);
    let key = park(Pending::Cards(change_cards(w, &id, |c| mark(c, played))));
    let on_calendar = crate::calendar::mark(&id, |m| m.set_played(played));
    // Of a show, `crate::watched` tells them.
    let downloads = if plays(&kind) { crate::downloads::show_marked(w, std::slice::from_ref(&id), played) } else { Vec::new() };
    let ended = {
        let (app, id, on_calendar, downloads) = (app.clone(), id.clone(), on_calendar.clone(), downloads.clone());
        move |w: &AppWindow, stays: bool| {
            if stays {
                unpark(key);
                return;
            }
            undo_change(w, key);
            crate::downloads::show_as_before(w, downloads);
            crate::person::set_played(&id, !played);
            if let Some(was) = on_calendar {
                crate::calendar::put_back(&app, &id, was);
            }
        }
    };
    if kind == "series" {
        // Each episode on its own, so Undo knows what every one of them was.
        crate::person::set_played(&id, played);
        return crate::watched::mark_show(app, id, played, ended);
    }
    let undo = played && plays(&kind);
    let app2 = app.clone();
    app.spawn_change(
        {
            let id = id.clone();
            let place = if undo { Place::IfKnown } else { Place::Goes };
            async move { change::mark_one(&app2, client, id, played, place, 0).await }
        },
        {
            let app = app.clone();
            move |w, result| match result {
                Ok(MarkedOne::Later(kept)) => {
                    crate::person::set_played(&id, played);
                    let message = later::waits(&marked(&title, played));
                    crate::watched::offer_undo_later(&app, w, message, kept, ended);
                }
                Ok(MarkedOne::Now(before)) => {
                    unpark(key);
                    crate::person::set_played(&id, played);
                    if undo {
                        offer_undo_watched(&app, &title, before);
                    } else {
                        app.toast(marked(&title, played), false);
                    }
                    if played {
                        crate::downloads::finished::check_after_undo(&app);
                    } else {
                        crate::downloads::finished::unmark_now();
                    }
                    // Continue Watching and Next Up move on.
                    crate::favourites::mark_home_behind();
                    refresh_current(&app, w);
                }
                Err(e) => {
                    undo_change(w, key);
                    crate::downloads::show_as_before(w, downloads);
                    if let Some(was) = on_calendar {
                        crate::calendar::put_back(&app, &id, was);
                    }
                    crate::library::watched_mark_undone(&app, w);
                    let what = if played { "Couldn't mark it watched" } else { "Couldn't mark it unwatched" };
                    report(&app, w, what, &e);
                }
            }
        },
    );
}

/// "Marked Dune as watched", with Undo back to the resume point it had.
pub(crate) fn offer_undo_watched(app: &AppRef, title: &str, before: One<App>) {
    offer_back(app, marked(title, true), ToastKind::Success, before);
}

fn offer_back(app: &AppRef, message: String, kind: ToastKind, before: One<App>) {
    // Pressed once.
    let before = Mutex::new(Some(before));
    app.toast_with_action(message, kind, "Undo", move |app, w| {
        if let Some(before) = before.lock().unwrap_or_else(PoisonError::into_inner).take() {
            undo_watched(app, w, before);
        }
    });
}

/// Undo for Mark watched: as it was, at the resume point it had.
fn undo_watched(app: &AppRef, w: &AppWindow, mut before: One<App>) {
    if !crate::watched::still_signed_in(app, before.client()) {
        return;
    }
    let id = before.id.clone();
    let app2 = app.clone();
    // Begun again, it was watched before too: only its progress comes back.
    let watched = before.was_watched();
    let key = park(Pending::Cards(change_cards(w, &id, |c| mark(c, watched))));
    // The details page's own check, when it was marked there.
    crate::library::set_played_everywhere(w, &id, watched);
    let undo = async move {
        // Also while it waits: its Undo is no longer offered, which held up a look.
        let _changing = elsewhere::changing();
        let turn = app2.marking_turn().lock().await;
        let undone = change::undo_one(&app2, &mut before, 0, turn).await;
        (undone, before)
    };
    app.spawn_change(undo, {
        let app = app.clone();
        move |w, (undone, before)| match undone {
            Ok(()) => {
                unpark(key);
                crate::person::set_played(&id, watched);
                crate::downloads::finished::unmark_now();
                app.release(before.hold);
                crate::library::watched_mark_undone(&app, w);
                crate::favourites::mark_home_behind();
                refresh_current(&app, w);
            }
            Err(e) => {
                undo_change(w, key);
                crate::library::set_played_everywhere(w, &id, before.is_watched());
                if matches!(e, jellyfin::Error::Unauthorized) {
                    report(&app, w, "Couldn't undo that", &e);
                } else {
                    log::warn!("couldn't undo a watched mark: {e}");
                    offer_back(&app, TRY_AGAIN.into(), ToastKind::Error, before);
                }
                // Its progress on the details page, as the server has it.
                refresh_current(&app, w);
            }
        }
    });
}

fn card_title(w: &AppWindow, id: &str) -> String {
    card_models(w)
        .iter()
        .find_map(|m| m.iter().find(|c| c.id == id).map(|c| c.title.to_string()))
        .or_else(|| crate::calendar::title_of(id))
        .or_else(|| w.global::<AppState>().get_download_movies().iter().find(|g| g.id == id).map(|g| g.title.to_string()))
        .unwrap_or_default()
}

/// Where a card was taken out of Home: the row (and, when the card was the
/// row's last, the row itself) to put back.
struct Removed {
    row_index: usize,
    row: Option<HomeRow>,
    card_index: usize,
    card: Card,
    cards: ModelRc<Card>,
}

const RESUME_ROW: &str = "Continue Watching";

/// Takes the card out of Home's Continue Watching row at once; the row goes
/// too when it was the last card.
fn take_from_resume_row(w: &AppWindow, id: &str) -> Option<Removed> {
    let st = w.global::<AppState>();
    let rows = st.get_home_rows();
    let row_index = (0..rows.row_count()).find(|&i| rows.row_data(i).is_some_and(|r| r.title == RESUME_ROW))?;
    let row = rows.row_data(row_index)?;
    let cards = row.cards.clone();
    let vec = cards.as_any().downcast_ref::<VecModel<Card>>()?;
    let card_index = (0..vec.row_count()).find(|&i| vec.row_data(i).is_some_and(|c| c.id == id))?;
    let card = vec.remove(card_index);
    let mut removed_row = None;
    if vec.row_count() == 0
        && let Some(rv) = rows.as_any().downcast_ref::<VecModel<HomeRow>>()
    {
        removed_row = Some(rv.remove(row_index));
        crate::prefs::arrange_home(w);
    }
    Some(Removed { row_index, row: removed_row, card_index, card, cards })
}

fn put_back(w: &AppWindow, r: Removed) {
    let st = w.global::<AppState>();
    let rows = st.get_home_rows();
    if let Some(row) = r.row {
        // Only if Home hasn't been reloaded in between.
        if let Some(rv) = rows.as_any().downcast_ref::<VecModel<HomeRow>>()
            && !rv.iter().any(|x| x.title == RESUME_ROW)
        {
            rv.insert(r.row_index.min(rv.row_count()), row);
            crate::prefs::arrange_home(w);
        }
    }
    if let Some(vec) = r.cards.as_any().downcast_ref::<VecModel<Card>>()
        && !vec.iter().any(|c| c.id == r.card.id)
    {
        vec.insert(r.card_index.min(vec.row_count()), r.card);
    }
}

fn remove_from_resume(app: &AppRef, w: &AppWindow, id: String) {
    let Some(client) = app.jf() else { return };
    let key = park(Pending::Removed(take_from_resume_row(w, &id)));
    let unsent = std::sync::Arc::new(crate::downloads::drop_place(app, &id));
    let undoes = unsent.clone();
    app.spawn_change(
        {
            let (id, client) = (id.clone(), client.clone());
            async move {
                let _turn = crate::watched::ONE_AT_A_TIME.lock().await;
                // For Undo.
                let left_at = match client.item(&id).await {
                    Ok(item) => ResumePoints::of(&client, &item).await,
                    Err(_) => ResumePoints::default(),
                };
                if left_at.is_empty() {
                    client.update_user_data(&id, 0, None, None).await?;
                } else {
                    left_at.clear(&client).await?;
                }
                Ok(left_at)
            }
        },
        {
            let app = app.clone();
            move |w, result: jellyfin::Result<ResumePoints>| match result {
                Ok(left_at) => {
                    unpark(key);
                    if !left_at.is_empty() || !undoes.is_empty() {
                        let taken = Taken { client, left_at, unsent: undoes };
                        offer_resume(&app, "Removed from Continue Watching", ToastKind::Success, taken);
                    } else {
                        app.toast("Removed from Continue Watching", false);
                    }
                    refresh_current(&app, w);
                }
                Err(e) => {
                    undo_change(w, key);
                    crate::downloads::unsent_again(&app, &unsent, |_| true);
                    report(&app, w, "Couldn't remove it from Continue Watching", &e);
                }
            }
        },
    );
}

/// What Remove from Continue Watching took, for its Undo.
struct Taken {
    /// Who removed it.
    client: jellyfin::Client,
    left_at: ResumePoints,
    unsent: std::sync::Arc<crate::downloads::Dropped>,
}

fn offer_resume(app: &AppRef, message: &str, kind: ToastKind, taken: Taken) {
    // Pressed once.
    let taken = Mutex::new(Some(taken));
    app.toast_with_action(message, kind, "Undo", move |app, _| {
        if let Some(taken) = taken.lock().unwrap_or_else(PoisonError::into_inner).take() {
            restore_resume(app, taken);
        }
    });
}

/// Undo for Remove from Continue Watching: the resume point comes back.
fn restore_resume(app: &AppRef, taken: Taken) {
    if !crate::watched::still_signed_in(app, &taken.client) {
        return;
    }
    // Where it stopped on this computer needs no server.
    crate::downloads::unsent_again(app, &taken.unsent, |_| true);
    let work = async move {
        let _turn = crate::watched::ONE_AT_A_TIME.lock().await;
        (taken.left_at.restore(&taken.client).await, taken)
    };
    app.spawn_change(work, {
        let app = app.clone();
        move |w, (result, taken)| match result {
            Ok(()) => {
                crate::favourites::mark_home_behind();
                refresh_current(&app, w);
            }
            Err(e @ jellyfin::Error::Unauthorized) => report(&app, w, "Couldn't undo that", &e),
            Err(e) => {
                log::warn!("couldn't put back a resume point: {e}");
                offer_resume(&app, TRY_AGAIN, ToastKind::Error, taken);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marking_watched_clears_progress_and_count() {
        let mut c = Card { progress: 0.4, unplayed_count: 3, ..Default::default() };
        mark(&mut c, true);
        assert!(c.played);
        assert_eq!(c.progress, 0.0);
        assert_eq!(c.unplayed_count, 0);
        let mut c = Card { played: true, progress: 0.0, ..Default::default() };
        mark(&mut c, false);
        assert!(!c.played);
    }

    #[test]
    fn taking_back_watched_keeps_a_new_favourite() {
        let cards: ModelRc<Card> = ModelRc::new(VecModel::from(vec![Card { id: "a".into(), played: true, favourite: true, ..Default::default() }]));
        restore(vec![(cards.clone(), 0, Card { id: "a".into(), progress: 0.4, ..Default::default() })]);
        let c = cards.row_data(0).unwrap();
        assert_eq!((c.played, c.progress, c.favourite), (false, 0.4, true));
    }

    #[test]
    fn undo_only_for_what_plays() {
        assert!(plays("episode") && plays("movie") && plays("other"));
        assert!(!plays("series") && !plays("season"));
    }
}
