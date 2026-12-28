//! The list editor for a title on Simkl: saving it. Reading it is in
//! [`kuragari_core::lists::editor`], and what a form means there in [`kuragari_core::list_entry::simkl`].

use kuragari_core::list_entry::simkl::{Known, diff, list_of};
use trackers::Error;
use trackers::simkl::{Catalog, ListName};

use super::*;

pub(super) type Entry = SimklEntry;

/// The title as Simkl has it, or while it is down as it was last known.
pub(super) async fn read(app: &AppRef, catalog: Catalog, id: u64) -> Result<Entry, String> {
    read_simkl(app, catalog, id, THIS_DEVICE).await
}

/// The change that waits while Simkl is down. `out`: how many episodes can
/// have been watched.
fn later(id: EntryId, k: &Known, out: u32, was: Form, now: Option<Form>, source: Source) -> Option<Later> {
    let EntryId::Simkl(catalog, simkl) = id else { return None };
    let score = match &now {
        Some(now) if now.score == was.score => None,
        Some(now) => Some(score_of(now)),
        None => Some(None),
    };
    let standing = now.as_ref().and_then(|n| Some((list_of(n.status)?, parse_count(&n.progress).unwrap_or(0))));
    let (title, k) = (ListTitle::Simkl { catalog, title: k.title(simkl) }, k.clone());
    Some(Later::new(title, was, now, source, move |app, w| show(app, w, id, &k, out, score, standing)))
}

/// Changes `was` to `now` on Simkl. `part`: this may go along with a change
/// on other services.
pub(super) struct Change {
    pub id: EntryId,
    pub known: Known,
    pub episodes: Option<u32>,
    pub source: Source,
    pub was: Form,
    pub now: Form,
    pub part: Part,
}

pub(super) fn save(app: &AppRef, w: &AppWindow, id: EntryId, known: Known, episodes: Option<u32>, source: Source) {
    let st = w.global::<AppState>();
    put(app, w, Change { id, known, episodes, source, was: was(&st), now: form(&st), part: Part::own(&st, both::Rest::default()) });
}

pub(super) fn put(app: &AppRef, w: &AppWindow, change: Change) {
    let Change { id, known: k, episodes, source, was, now, part } = change;
    let EntryId::Simkl(catalog, simkl) = id else { return };
    let out = episodes.unwrap_or(0);
    if source.down {
        if let Err(why) = check_blind(&now, episodes) {
            return part.refused(app, w, Tracked::Simkl, why);
        }
        if was == now {
            take_back(app, w, id, &k, out, &was, source);
            part.next(app, w);
        } else if let Some(later) = later(id, &k, out, was, Some(now), source) {
            later.keep(app, w, Tracked::Simkl, part);
        }
        return;
    }
    let mut edit = match diff(&was, &now, &k, kuragari_core::dates::today()) {
        Ok(e) => e,
        Err(why) => return part.refused(app, w, Tracked::Simkl, why),
    };
    if edit.is_empty() {
        if source.waiting {
            take_back(app, w, id, &k, out, &was, source);
        }
        return part.next(app, w);
    }
    let Some(client) = crate::tracking::simkl_client() else {
        return part.refused(app, w, Tracked::Simkl, CONNECT_SIMKL.into());
    };
    let score = edit.rating.map(|r| Some(r * 10).filter(|r| *r > 0));
    let watched = if k.movie { 0 } else { parse_count(&now.progress).unwrap_or(0) };
    let (asked, listed) = (edit.list, was.status >= 0);
    let (begun, note) = (k.begun, edit.note.clone());
    let Some(later) = later(id, &k, out, was.clone(), Some(now), source) else { return };
    let generation = part.generation();
    let app2 = app.clone();
    let k2 = k.clone();
    let change = async move {
        // As on AniList: watching an episode may have added it since.
        if !listed && !begun && client.progress(catalog, simkl).await?.list.is_some() {
            return Err(Error::InvalidInput(ADDED_SINCE.into()));
        }
        let saved = client.save_entry(catalog, simkl, &mut edit).await;
        if let (Some(note), None) = (note, &edit.note) {
            kuragari_core::lists::simkl::keep_note(&app2.store, catalog, simkl, note).await;
        }
        // If Simkl is down the rest waits, and nothing is to be typed again.
        if saved.as_ref().is_err_and(|e| !e.is_retryable()) {
            half_saved(&app2, id, k2, score.filter(|_| edit.rating.is_none()), generation).await;
        }
        saved
    };
    send(app, w, Tracked::Simkl, later, part, change, move |app, w, list, part| {
        let list = list.or(list_of(was.status)).unwrap_or(ListName::PlanToWatch);
        changed(app, w, id, &k, score, Some((list, watched)));
        let did = Did::saved_on_simkl(part.title(), asked, list, listed);
        part.went(app, w, Tracked::Simkl, did);
    });
}

/// The change that waited isn't wanted after all.
fn take_back(app: &AppRef, w: &AppWindow, id: EntryId, k: &Known, out: u32, was: &Form, source: Source) {
    let EntryId::Simkl(catalog, simkl) = id else { return };
    let waiting = crate::tracking::waiting_simkl_change(&app.store, catalog, simkl);
    crate::tracking::drop_simkl_change(app, catalog, simkl);
    let standing = list_of(was.status).map(|l| (l, parse_count(&was.progress).unwrap_or(0)));
    show(app, w, id, k, out, waiting.filter(rescored).map(|_| score_of(was)), standing);
    if !source.down {
        // A row taken off comes back with the lists.
        follow(app, w, id);
    }
}

pub(super) fn remove(app: &AppRef, w: &AppWindow, id: EntryId, k: Known, source: Source) {
    let st = w.global::<AppState>();
    take_off(app, w, id, k, source, was(&st), Part::own(&st, both::Rest::default()));
}

pub(super) fn take_off(app: &AppRef, w: &AppWindow, id: EntryId, k: Known, source: Source, was: Form, part: Part) {
    let EntryId::Simkl(catalog, simkl) = id else { return };
    if source.waiting && was.status < 0 {
        // It never got there.
        take_back(app, w, id, &k, k.markable() as u32, &was, source);
        return part.next(app, w);
    }
    let Some(later) = later(id, &k, k.markable() as u32, was, None, source) else { return };
    if source.down {
        later.keep(app, w, Tracked::Simkl, part);
        return;
    }
    let Some(client) = crate::tracking::simkl_client() else {
        return part.refused(app, w, Tracked::Simkl, CONNECT_SIMKL.into());
    };
    send(app, w, Tracked::Simkl, later, part, async move { client.remove_entry(catalog, simkl).await }, move |app, w, (), part| {
        changed(app, w, id, &k, Some(None), None);
        let did = Did::removed(part.title());
        part.went(app, w, Tracked::Simkl, did);
    });
}

/// A save stopped partway. What Simkl has now becomes what the editor goes
/// by, so saving again sends the rest, and everything else asks again.
/// `score` is the one that went out, `generation` the editor that saved.
async fn half_saved(app: &AppRef, id: EntryId, k: Known, score: Option<Option<u8>>, generation: Option<u64>) {
    let EntryId::Simkl(catalog, simkl) = id else { return };
    let title = k.title(simkl);
    crate::tracking::simkl_edited(app, &title, score.is_some(), false);
    let entry = read(app, catalog, simkl).await;
    let app = app.clone();
    let _ = app.ui.clone().upgrade_in_event_loop(move |w| {
        if let Some(score) = score {
            crate::ratings::simkl_scored(&app, &w, &title, score);
            picks::scored(&app, &w, id, score);
        }
        if generation == Some(GEN.load(Ordering::SeqCst)) {
            let entry = entry.ok().filter(|e| !e.down);
            if both::open() {
                both::now_known(&app, &w, entry);
            } else {
                now_known(&w, entry);
            }
        }
        follow(&app, &w, id);
    });
}

/// Shown pages ask Simkl again, and so do the lists if they were loaded.
fn follow(app: &AppRef, w: &AppWindow, id: EntryId) {
    crate::titles::ask_standing(app, id);
    crate::extras::trackers_changed(app, w);
    if Service::Simkl.lists().state.lock().is_ok_and(|s| s.is_some()) {
        crate::lists::load(app, w, Service::Simkl, false);
    }
}

/// Everything showing the title follows, and asks Simkl again. `now`: its
/// list and episodes watched, `None` when it was taken off.
fn changed(app: &AppRef, w: &AppWindow, id: EntryId, k: &Known, score: Option<Option<u8>>, now: Option<(ListName, u32)>) {
    let EntryId::Simkl(catalog, simkl) = id else { return };
    crate::tracking::drop_simkl_change(app, catalog, simkl);
    crate::tracking::simkl_edited(app, &k.title(simkl), score.is_some(), now.is_none());
    show(app, w, id, k, k.markable() as u32, score, now);
    follow(app, w, id);
}

/// Shows a change everywhere the title is.
fn show(app: &AppRef, w: &AppWindow, id: EntryId, k: &Known, out: u32, score: Option<Option<u8>>, now: Option<(ListName, u32)>) {
    let EntryId::Simkl(catalog, simkl) = id else { return };
    if let Some(score) = score {
        crate::ratings::simkl_scored(app, w, &k.title(simkl), score);
    }
    let line = crate::tracking::simkl_line_for(catalog, simkl, now.map(|n| n.0), now.map(|n| n.1), Some(out), score);
    let now = now.map(|(list, progress)| OnList { bucket: list.into(), rewatching: false, progress });
    crate::everywhere::listed(app, w, id, now, &line);
}
