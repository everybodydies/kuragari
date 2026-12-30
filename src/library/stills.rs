//! The stills of the season on a series' page. Only those near the view are
//! held (`near.rs`): a season can have more than a thousand episodes.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use super::near::{Ahead, View, nearest_first};
use super::*;
use crate::images::NotLoaded;

const AHEAD: Ahead = Ahead(40);

thread_local! {
    static STILLS: RefCell<Stills> = RefCell::new(Stills::default());
}

#[derive(Default)]
struct Stills {
    /// The episodes whose still was asked for, with its address. They aren't
    /// asked for again until the view has been away from them.
    asked: HashMap<String, String>,
    /// The episodes whose still didn't load. They aren't asked for again with
    /// every row scrolled, only once the view has been away from them or the
    /// season was loaded again.
    failed: HashSet<String>,
    view: View,
    /// The episodes that may load, for downloads still waiting their turn.
    wanted: Arc<Mutex<HashSet<String>>>,
}

/// Another page: what is on its way isn't for it.
pub(super) fn forget() {
    STILLS.with_borrow_mut(|s| {
        if let Ok(mut wanted) = s.wanted.lock() {
            wanted.clear();
        }
        // The grid may stay, and only says when its view changes.
        *s = Stills { view: std::mem::take(&mut s.view), ..Default::default() };
        s.view.unsettle();
    });
}

/// The server listed the season again: what didn't load then may load now.
pub(super) fn try_again() {
    STILLS.with_borrow_mut(|s| s.failed.clear());
}

/// The grid shows the cards from `first` to `last` now.
pub(super) fn view_changed(app: &AppRef, w: &AppWindow, first: i32, last: i32) {
    if STILLS.with_borrow_mut(|s| s.view.report(first, last)) {
        settle(app, w);
    }
}

/// The episodes listed have changed.
pub(super) fn follow(w: &AppWindow) {
    let listed: HashSet<SharedString> = w.global::<AppState>().get_episodes().iter().map(|e| e.id).collect();
    let view = STILLS.with_borrow_mut(|s| {
        // Another season: when this one is back, its stills are asked for again.
        s.asked.retain(|id, _| listed.contains(id.as_str()));
        s.view.unsettle();
        s.view.now().clone()
    });
    // Which leads to `view_changed`.
    w.global::<AppState>().invoke_episodes_view(view.start as i32, view.end as i32 - 1);
}

/// Loads the stills near the view and lets go of those far from it.
fn settle(app: &AppRef, w: &AppWindow) {
    let rows = w.global::<AppState>().get_episodes();
    let count = rows.row_count();
    let view = STILLS.with_borrow_mut(|s| s.view.settle());
    for row in (0..count).filter(|&i| !AHEAD.stays(i, count, &view)).filter_map(|i| rows.row_data(i)) {
        if row.has_thumb {
            season::set_still(w, &row.id, None);
        }
        STILLS.with_borrow_mut(|s| s.asked.remove(row.id.as_str()));
    }
    let load = AHEAD.load(&view);
    let near: Vec<(usize, Episode)> =
        nearest_first(load.start..load.end.min(count), &view).into_iter().filter_map(|i| Some((i, rows.row_data(i)?))).collect();
    let ids: HashSet<String> = near.iter().map(|(_, e)| e.id.to_string()).collect();
    let wanted = STILLS.with_borrow_mut(|s| {
        s.failed.retain(|id| ids.contains(id));
        s.wanted.clone()
    });
    if let Ok(mut wanted) = wanted.lock() {
        *wanted = ids;
    }
    for (i, row) in near {
        let id = row.id.to_string();
        let source = season::still_of(&id);
        if !row.has_thumb
            && let Some(path) = source.saved
        {
            show_saved(app, w, id.clone(), path, view.contains(&i));
        }
        let Some(url) = source.url else { continue };
        let ask = STILLS.with_borrow_mut(|s| !s.failed.contains(&id) && s.asked.insert(id.clone(), url.clone()).is_none_or(|before| before != url));
        if !ask {
            continue;
        }
        let (app2, wanted2, waiting) = (app.clone(), wanted.clone(), id.clone());
        app.images.load_while(url.clone(), move || is_wanted(&wanted2, &waiting), move |img| {
            let Some(w) = app2.ui.upgrade() else { return };
            // Another page or address, or the view has left it.
            if STILLS.with_borrow(|s| s.asked.get(&id) != Some(&url)) {
                return;
            }
            match img {
                Ok(img) => season::set_still(&w, &id, Some(img)),
                Err(NotLoaded::Failed) => STILLS.with_borrow_mut(|s| {
                    s.asked.remove(&id);
                    s.failed.insert(id);
                }),
                Err(NotLoaded::CalledOff) => {
                    let back = STILLS.with_borrow_mut(|s| {
                        s.asked.remove(&id);
                        is_wanted(&s.wanted, &id)
                    });
                    // The view came back before this got here.
                    if back {
                        settle(&app2, &w);
                    }
                }
            }
        });
    }
}

/// Shows the still saved with a download: at once for a card on screen. The others
/// are read off the UI thread, as reading many holds up scrolling.
fn show_saved(app: &AppRef, w: &AppWindow, id: String, path: PathBuf, now: bool) {
    if now {
        if let Some(img) = crate::downloads::load_image(&path) {
            season::set_still(w, &id, Some(img));
        }
        return;
    }
    let ui = app.ui.clone();
    crate::images::load_saved(&app.rt, path, move |img| {
        let Some(w) = ui.upgrade() else { return };
        // The view has left it, or it has a still by now.
        let wanted = STILLS.with_borrow(|s| is_wanted(&s.wanted, &id));
        let bare = w.global::<AppState>().get_episodes().iter().any(|e| e.id == id && !e.has_thumb);
        if wanted && bare {
            season::set_still(&w, &id, Some(img));
        }
    });
}

fn is_wanted(wanted: &Mutex<HashSet<String>>, id: &str) -> bool {
    wanted.lock().is_ok_and(|w| w.contains(id))
}
