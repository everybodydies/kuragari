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
/// So many saved stills are read on the UI thread, a few milliseconds each.
const AT_ONCE: usize = 6;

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
    let near: Vec<Episode> =
        nearest_first(load.start..load.end.min(count), &view).into_iter().filter_map(|i| rows.row_data(i)).collect();
    let ids: HashSet<String> = near.iter().map(|e| e.id.to_string()).collect();
    let wanted = STILLS.with_borrow_mut(|s| {
        s.failed.retain(|id| ids.contains(id));
        s.wanted.clone()
    });
    if let Ok(mut wanted) = wanted.lock() {
        *wanted = ids;
    }
    for (at, row) in near.into_iter().enumerate() {
        let id = row.id.to_string();
        let source = season::still_of(&id);
        if !row.has_thumb
            && let Some(path) = source.saved
        {
            show_saved(app, w, id.clone(), path, at < AT_ONCE);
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
                Ok(img) => give(&app2, &w, id, url, img),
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

/// Shows the still saved with a download: at once for the first cards on screen. The
/// others are read off the UI thread, as reading many holds up the page.
fn show_saved(app: &AppRef, w: &AppWindow, id: String, path: PathBuf, now: bool) {
    let from = path.to_string_lossy().into_owned();
    if now {
        if let Some(img) = crate::downloads::load_image(&path) {
            give(app, w, id, from, img);
        }
        return;
    }
    let app2 = app.clone();
    crate::images::load_saved(&app.rt, path, move |img| {
        let Some(w) = app2.ui.upgrade() else { return };
        if waits(&w, &id, &from) {
            give(&app2, &w, id, from, img);
        }
    });
}

/// Puts the still `img` on its card. With "Hide spoilers" its blurred copy comes first:
/// making those of a whole season at once would freeze the page, and without one the
/// card would be empty.
fn give(app: &AppRef, w: &AppWindow, id: String, from: String, img: slint::Image) {
    if !crate::prefs::get().hide_spoilers {
        return season::set_still(w, &id, Some((img, slint::Image::default())));
    }
    let ui = app.ui.clone();
    let still = img.clone();
    crate::images::blurred_later(&app.rt, &from.clone(), &img, move |blurred| {
        if let Some(w) = ui.upgrade()
            && waits(&w, &id, &from)
        {
            season::set_still(&w, &id, Some((still, blurred)));
        }
    });
}

/// Whether the card of `id` still waits for the still from `from`: the view may have left
/// it, or it may have another one by now.
fn waits(w: &AppWindow, id: &str, from: &str) -> bool {
    let (asked, wanted) = STILLS.with_borrow(|s| (s.asked.get(id).is_some_and(|url| url == from), is_wanted(&s.wanted, id)));
    asked || (wanted && w.global::<AppState>().get_episodes().iter().any(|e| e.id == id && !e.has_thumb))
}

fn is_wanted(wanted: &Mutex<HashSet<String>>, id: &str) -> bool {
    wanted.lock().is_ok_and(|w| w.contains(id))
}
