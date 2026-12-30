//! The posters of the grids that can get long: the library's, and the two of My
//! list. Only those near the view are held (`near.rs`); the others are loaded
//! again, from memory or disk.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use super::near::{Ahead, View, nearest_first};
use super::*;
use crate::images::NotLoaded;

const AHEAD: Ahead = Ahead(120);

thread_local! {
    static POSTERS: RefCell<HashMap<Grid, Posters>> = RefCell::default();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Grid {
    Library,
    /// My list: the titles that are in the library, and the others.
    ListsHave,
    ListsMissing,
}

impl Grid {
    fn cards(self, w: &AppWindow) -> ModelRc<Card> {
        let st = w.global::<AppState>();
        match self {
            Grid::Library => st.get_library_items(),
            Grid::ListsHave => st.get_lists_have(),
            Grid::ListsMissing => st.get_lists_missing(),
        }
    }

    fn with<R>(self, f: impl FnOnce(&mut Posters) -> R) -> R {
        POSTERS.with_borrow_mut(|p| f(p.entry(self).or_default()))
    }
}

#[derive(Default)]
struct Posters {
    sources: Sources,
    /// The cards that show a poster from before theirs changed.
    old: HashSet<String>,
    /// The cards whose poster is asked for and not here yet: place and id,
    /// as a title can be listed twice and another list has other places.
    pending: HashSet<(usize, String)>,
    /// The cards whose poster didn't load. They aren't asked for again with
    /// every row scrolled, only once the view has been away from them.
    failed: HashSet<(usize, String)>,
    view: View,
    /// The cards that may load, for downloads still waiting their turn.
    wanted: Arc<Wanted>,
}

#[derive(Default)]
struct Wanted {
    start: AtomicUsize,
    end: AtomicUsize,
}

impl Wanted {
    fn contains(&self, i: usize) -> bool {
        (self.start.load(Ordering::Relaxed)..self.end.load(Ordering::Relaxed)).contains(&i)
    }
}

/// A new first page: the cards before it are gone, but one that is here again may
/// still have its poster.
pub(crate) fn start(app: &AppRef, w: &AppWindow, grid: Grid, cards: &[CardData]) {
    grid.with(|p| {
        let before = std::mem::take(&mut p.sources);
        let changed = |c: &CardData| before.get(&c.id).is_some_and(|(url, _)| c.image_url.as_ref().is_some_and(|new| new != url));
        p.old = cards.iter().filter(|c| p.old.contains(&c.id) || changed(c)).map(|c| c.id.clone()).collect();
        p.pending.clear();
        p.failed.clear();
    });
    add(app, w, grid, cards);
}

/// Card id -> its poster's address and whether it is a still.
pub(super) type Sources = HashMap<String, (String, bool)>;

/// Where the posters of the grid come from, to put it back later.
pub(super) fn sources(grid: Grid) -> Sources {
    grid.with(|p| p.sources.clone())
}

/// A grid that was left is back, with the cards it had.
pub(super) fn restore(app: &AppRef, w: &AppWindow, grid: Grid, sources: Sources) {
    grid.with(|p| {
        p.sources = sources;
        p.old.clear();
        p.pending.clear();
        p.failed.clear();
    });
    settle(app, w, grid);
}

/// `cards` joined the grid.
pub(super) fn add(app: &AppRef, w: &AppWindow, grid: Grid, cards: &[CardData]) {
    grid.with(|p| {
        p.sources.extend(cards.iter().filter_map(|c| Some((c.id.clone(), (c.image_url.clone()?, c.still)))));
    });
    settle(app, w, grid);
}

/// How many cards are on screen, with those next to it.
pub(super) fn in_view(grid: Grid) -> usize {
    grid.with(|p| p.view.now().len())
}

/// The grid shows the cards from `first` to `last` now.
pub(crate) fn view_changed(app: &AppRef, w: &AppWindow, grid: Grid, first: i32, last: i32) {
    if grid.with(|p| p.view.report(first, last)) {
        settle(app, w, grid);
    }
}

/// Loads the posters near the view and lets go of those far from it.
fn settle(app: &AppRef, w: &AppWindow, grid: Grid) {
    let items = grid.cards(w);
    let (view, load, wanted) = grid.with(|p| {
        let view = p.view.settle();
        let load = AHEAD.load(&view);
        p.wanted.start.store(load.start, Ordering::Relaxed);
        p.wanted.end.store(load.end, Ordering::Relaxed);
        p.failed.retain(|(i, _)| load.contains(i));
        (view, load, p.wanted.clone())
    });
    let count = items.row_count();
    for i in (0..count).filter(|&i| !AHEAD.stays(i, count, &view)) {
        if let Some(mut card) = items.row_data(i).filter(|c| c.has_image) {
            card.image = Default::default();
            card.image_blurred = Default::default();
            card.has_image = false;
            items.set_row_data(i, card);
        }
    }
    for i in nearest_first(load.start..load.end.min(count), &view) {
        let Some(card) = items.row_data(i) else { continue };
        let key = (i, card.id.to_string());
        let source = grid.with(|p| {
            let source = p.sources.get(&key.1)?.clone();
            let wants = !card.has_image || p.old.contains(&key.1);
            (wants && !p.failed.contains(&key) && p.pending.insert(key.clone())).then_some(source)
        });
        let Some((url, still)) = source else { continue };
        let (app2, wanted) = (app.clone(), wanted.clone());
        app.images.load_while(url, move || wanted.contains(i), move |img| {
            grid.with(|p| p.pending.remove(&key));
            let Some(w) = app2.ui.upgrade() else { return };
            match img {
                Ok(img) => show(&w, grid, i, &key.1, img, still),
                // Called off, but the view came back before this got here.
                Err(NotLoaded::CalledOff) if grid.with(|p| p.wanted.contains(i)) => settle(&app2, &w, grid),
                Err(NotLoaded::CalledOff) => {}
                Err(NotLoaded::Failed) => grid.with(|p| _ = p.failed.insert(key)),
            }
        });
    }
}

/// Gives card `id`, which was at `at`, its poster, unless the view has left it.
fn show(w: &AppWindow, grid: Grid, at: usize, id: &str, img: slint::Image, still: bool) {
    let items = grid.cards(w);
    let is_it = |i: &usize| items.row_data(*i).is_some_and(|c| c.id == id);
    let Some(i) = Some(at).filter(is_it).or_else(|| (0..items.row_count()).find(is_it)) else { return };
    if !grid.with(|p| AHEAD.stays(i, items.row_count(), p.view.now())) {
        return;
    }
    grid.with(|p| p.old.remove(id));
    if let Some(mut card) = items.row_data(i) {
        card.image_blurred = if still { crate::images::blurred(&img) } else { Default::default() };
        card.image = img;
        card.has_image = true;
        items.set_row_data(i, card);
    }
}
