//! The library grid's posters. A big library would fill the memory if every
//! poster stayed: only those within a few screens of the view are held, with
//! the first and last few. The others are loaded again (from memory or
//! disk) before the view gets there.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::images::NotLoaded;

/// Loaded this many cards ahead of the view and behind it, or two screens of
/// them if that is more.
const AHEAD: usize = 120;

thread_local! {
    static POSTERS: RefCell<Posters> = RefCell::new(Posters::default());
}

#[derive(Default)]
struct Posters {
    sources: Sources,
    /// The cards whose poster is asked for and not here yet: place and id,
    /// as a title can be listed twice and another list has other places.
    pending: HashSet<(usize, String)>,
    /// The cards whose poster didn't load. They aren't asked for again with
    /// every row scrolled, only once the view has been away from them.
    failed: HashSet<(usize, String)>,
    /// The cards on screen, as the grid last said.
    view: Range<usize>,
    /// The view the posters were last brought in line with.
    settled: Range<usize>,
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

/// The cards to load around `view`.
fn load_range(view: &Range<usize>) -> Range<usize> {
    let ahead = AHEAD.max(2 * view.len());
    view.start.saturating_sub(ahead)..view.end + ahead
}

/// The cards that keep a poster they have: more than are loaded, so scrolling
/// to and fro doesn't load the same ones over and over.
fn keep_range(view: &Range<usize>) -> Range<usize> {
    let load = load_range(view);
    let more = AHEAD.max(view.len()) / 2;
    load.start.saturating_sub(more)..load.end + more
}

/// Whether card `i` of `count` keeps its poster: near the view, or near
/// either end, where Home and End glide in from anywhere in a quarter of a
/// second.
fn stays(i: usize, count: usize, view: &Range<usize>) -> bool {
    let ends = AHEAD.max(view.len());
    i < ends || i + ends >= count || keep_range(view).contains(&i)
}

/// Whether the view moved enough for the posters to follow: half a screen.
fn moved(settled: &Range<usize>, view: &Range<usize>) -> bool {
    let step = (view.len() / 2).max(1);
    settled.start.abs_diff(view.start) >= step || settled.end.abs_diff(view.end) >= step
}

/// The cards of `load`, the ones in view first, then outwards.
fn nearest_first(load: Range<usize>, view: &Range<usize>) -> Vec<usize> {
    let away = |i: usize| if i < view.start { view.start - i } else { (i + 1).saturating_sub(view.end) };
    let mut order: Vec<usize> = load.collect();
    order.sort_by_key(|&i| away(i));
    order
}

/// A new first page: the cards before it are gone.
pub(super) fn start(app: &AppRef, w: &AppWindow, cards: &[CardData]) {
    POSTERS.with_borrow_mut(|p| {
        p.sources.clear();
        p.pending.clear();
        p.failed.clear();
    });
    add(app, w, cards);
}

/// Card id -> its poster's address and whether it is a still.
pub(super) type Sources = HashMap<String, (String, bool)>;

/// Where the posters of the grid come from, to put it back later.
pub(super) fn sources() -> Sources {
    POSTERS.with_borrow(|p| p.sources.clone())
}

/// A grid that was left is back, with the cards it had.
pub(super) fn restore(app: &AppRef, w: &AppWindow, sources: Sources) {
    POSTERS.with_borrow_mut(|p| {
        p.sources = sources;
        p.pending.clear();
        p.failed.clear();
    });
    settle(app, w);
}

/// `cards` joined the grid.
pub(super) fn add(app: &AppRef, w: &AppWindow, cards: &[CardData]) {
    POSTERS.with_borrow_mut(|p| {
        p.sources.extend(cards.iter().filter_map(|c| Some((c.id.clone(), (c.image_url.clone()?, c.still)))));
    });
    settle(app, w);
}

/// How many cards are on screen, with those next to it.
pub(super) fn in_view() -> usize {
    POSTERS.with_borrow(|p| p.view.len())
}

/// The grid shows the cards from `first` to `last` now.
pub(super) fn view_changed(app: &AppRef, w: &AppWindow, first: i32, last: i32) {
    let first = usize::try_from(first).unwrap_or(0);
    let view = first..usize::try_from(last + 1).unwrap_or(0).max(first);
    let follow = POSTERS.with_borrow_mut(|p| {
        let follow = moved(&p.settled, &view);
        p.view = view;
        follow
    });
    if follow {
        settle(app, w);
    }
}

/// Loads the posters near the view and lets go of those far from it.
fn settle(app: &AppRef, w: &AppWindow) {
    let items = w.global::<AppState>().get_library_items();
    let (view, wanted) = POSTERS.with_borrow_mut(|p| {
        p.settled = p.view.clone();
        let load = load_range(&p.view);
        p.wanted.start.store(load.start, Ordering::Relaxed);
        p.wanted.end.store(load.end, Ordering::Relaxed);
        p.failed.retain(|(i, _)| load.contains(i));
        (p.view.clone(), p.wanted.clone())
    });
    let count = items.row_count();
    for i in (0..count).filter(|&i| !stays(i, count, &view)) {
        if let Some(mut card) = items.row_data(i).filter(|c| c.has_image) {
            card.image = Default::default();
            card.image_blurred = Default::default();
            card.has_image = false;
            items.set_row_data(i, card);
        }
    }
    let load = load_range(&view);
    for i in nearest_first(load.start..load.end.min(count), &view) {
        let Some(card) = items.row_data(i).filter(|c| !c.has_image) else { continue };
        let key = (i, card.id.to_string());
        let source = POSTERS.with_borrow_mut(|p| {
            let source = p.sources.get(&key.1)?.clone();
            (!p.failed.contains(&key) && p.pending.insert(key.clone())).then_some(source)
        });
        let Some((url, still)) = source else { continue };
        let (app2, wanted) = (app.clone(), wanted.clone());
        app.images.load_while(url, move || wanted.contains(i), move |img| {
            POSTERS.with_borrow_mut(|p| p.pending.remove(&key));
            let Some(w) = app2.ui.upgrade() else { return };
            match img {
                Ok(img) => show(&w, i, &key.1, img, still),
                // Called off, but the view came back before this got here.
                Err(NotLoaded::CalledOff) if POSTERS.with_borrow(|p| p.wanted.contains(i)) => settle(&app2, &w),
                Err(NotLoaded::CalledOff) => {}
                Err(NotLoaded::Failed) => POSTERS.with_borrow_mut(|p| _ = p.failed.insert(key)),
            }
        });
    }
}

/// Gives card `id`, which was at `at`, its poster, unless the view has left it.
fn show(w: &AppWindow, at: usize, id: &str, img: slint::Image, still: bool) {
    let items = w.global::<AppState>().get_library_items();
    let is_it = |i: &usize| items.row_data(*i).is_some_and(|c| c.id == id);
    let Some(i) = Some(at).filter(is_it).or_else(|| (0..items.row_count()).find(is_it)) else { return };
    if !POSTERS.with_borrow(|p| stays(i, items.row_count(), &p.view)) {
        return;
    }
    if let Some(mut card) = items.row_data(i) {
        card.image_blurred = if still { crate::images::blurred(&img) } else { Default::default() };
        card.image = img;
        card.has_image = true;
        items.set_row_data(i, card);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_screens_around_the_view_are_loaded() {
        assert_eq!(load_range(&(0..40)), 0..160);
        assert_eq!(load_range(&(500..540)), 380..660);
        // A big window with small cards: two screens each way.
        assert_eq!(load_range(&(1000..1100)), 800..1300);
    }

    #[test]
    fn what_is_loaded_is_kept_until_the_posters_follow_the_view() {
        for shown in [1, 6, 40, 160, 400] {
            for start in [0, 7, 1000] {
                let settled = start..start + shown;
                let ahead = load_range(&settled);
                // Anything short of `moved` still leaves the view well inside.
                for by in 0..=shown {
                    let view = start + by..start + by + shown;
                    if !moved(&settled, &view) {
                        assert!(ahead.start <= view.start && view.end + AHEAD / 2 <= ahead.end, "{settled:?} {view:?}");
                        assert!(keep_range(&view).start <= ahead.start && ahead.end <= keep_range(&view).end);
                    }
                }
            }
        }
    }

    #[test]
    fn the_ends_of_the_grid_stay() {
        let kept: Vec<usize> = (0..2000).filter(|&i| stays(i, 2000, &(1000..1040))).collect();
        assert_eq!(kept, (0..120).chain(820..1220).chain(1880..2000).collect::<Vec<_>>());
        assert!((0..30).all(|i| stays(i, 30, &(0..40))));
    }

    #[test]
    fn the_cards_in_view_load_first() {
        assert_eq!(nearest_first(2..9, &(4..6)), [4, 5, 3, 6, 2, 7, 8]);
        assert_eq!(nearest_first(0..0, &(0..5)), Vec::<usize>::new());
    }
}
