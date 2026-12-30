//! Which cards of a long grid hold their picture: with all of them, a big
//! library or a long season would fill the memory. Only those within a few
//! screens of the view do, with the first and last few. The others get theirs
//! again before the view is there. For the library's posters and a season's
//! stills.

use std::ops::Range;

/// Loaded this many cards ahead of the view and behind it, or two screens of
/// them if that is more.
#[derive(Clone, Copy)]
pub(super) struct Ahead(pub usize);

impl Ahead {
    /// The cards to load around `view`.
    pub fn load(self, view: &Range<usize>) -> Range<usize> {
        let ahead = self.0.max(2 * view.len());
        view.start.saturating_sub(ahead)..view.end + ahead
    }

    /// The cards that keep a picture they have: more than are loaded, so
    /// scrolling to and fro doesn't load the same ones over and over.
    fn keep(self, view: &Range<usize>) -> Range<usize> {
        let load = self.load(view);
        let more = self.0.max(view.len()) / 2;
        load.start.saturating_sub(more)..load.end + more
    }

    /// Whether card `i` of `count` keeps its picture: near the view, or near
    /// either end, where Home and End glide in from anywhere in a quarter of a
    /// second.
    pub fn stays(self, i: usize, count: usize, view: &Range<usize>) -> bool {
        let ends = self.0.max(view.len());
        i < ends || i + ends >= count || self.keep(view).contains(&i)
    }
}

/// The cards on screen, and which of them the pictures were last brought in line
/// with.
#[derive(Default)]
pub(super) struct View {
    now: Range<usize>,
    settled: Range<usize>,
}

impl View {
    /// The grid shows the cards from `first` to `last` now. Whether that is far
    /// enough from before for the pictures to follow.
    pub fn report(&mut self, first: i32, last: i32) -> bool {
        self.now = view_of(first, last);
        moved(&self.settled, &self.now)
    }

    /// The view to bring the pictures in line with.
    pub fn settle(&mut self) -> Range<usize> {
        self.settled = self.now.clone();
        self.now.clone()
    }

    pub fn now(&self) -> &Range<usize> {
        &self.now
    }

    /// The view shows other cards: their pictures follow with the next report.
    pub fn unsettle(&mut self) {
        self.settled = usize::MAX..usize::MAX;
    }
}

/// The view a grid reports: the first and last card on or next to the screen.
fn view_of(first: i32, last: i32) -> Range<usize> {
    let first = usize::try_from(first).unwrap_or(0);
    first..usize::try_from(last + 1).unwrap_or(0).max(first)
}

/// Whether the view moved enough for the pictures to follow: half a screen.
fn moved(settled: &Range<usize>, view: &Range<usize>) -> bool {
    let step = (view.len() / 2).max(1);
    settled.start.abs_diff(view.start) >= step || settled.end.abs_diff(view.end) >= step
}

/// The cards of `load`, the ones in view first, then outwards.
pub(super) fn nearest_first(load: Range<usize>, view: &Range<usize>) -> Vec<usize> {
    let away = |i: usize| if i < view.start { view.start - i } else { (i + 1).saturating_sub(view.end) };
    let mut order: Vec<usize> = load.collect();
    order.sort_by_key(|&i| away(i));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: Ahead = Ahead(120);

    #[test]
    fn a_few_screens_around_the_view_are_loaded() {
        assert_eq!(AHEAD.load(&(0..40)), 0..160);
        assert_eq!(AHEAD.load(&(500..540)), 380..660);
        // A big window with small cards: two screens each way.
        assert_eq!(AHEAD.load(&(1000..1100)), 800..1300);
    }

    #[test]
    fn what_is_loaded_is_kept_until_the_pictures_follow_the_view() {
        for ahead in [AHEAD, Ahead(40)] {
            for shown in [1, 6, 40, 160, 400] {
                for start in [0, 7, 1000] {
                    let settled = start..start + shown;
                    let load = ahead.load(&settled);
                    // Anything short of `moved` still leaves the view well inside.
                    for by in 0..=shown {
                        let view = start + by..start + by + shown;
                        if !moved(&settled, &view) {
                            assert!(load.start <= view.start && view.end + ahead.0 / 2 <= load.end, "{settled:?} {view:?}");
                            assert!(ahead.keep(&view).start <= load.start && load.end <= ahead.keep(&view).end);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_ends_of_the_grid_stay() {
        let kept: Vec<usize> = (0..2000).filter(|&i| AHEAD.stays(i, 2000, &(1000..1040))).collect();
        assert_eq!(kept, (0..120).chain(820..1220).chain(1880..2000).collect::<Vec<_>>());
        assert!((0..30).all(|i| AHEAD.stays(i, 30, &(0..40))));
    }

    #[test]
    fn the_cards_in_view_load_first() {
        assert_eq!(nearest_first(2..9, &(4..6)), [4, 5, 3, 6, 2, 7, 8]);
        assert_eq!(nearest_first(0..0, &(0..5)), Vec::<usize>::new());
    }

    #[test]
    fn a_grid_without_a_place_yet_has_no_view() {
        assert_eq!(view_of(7, 20), 7..21);
        assert_eq!(view_of(0, -1), 0..0);
        assert_eq!(view_of(-3, -1), 0..0);
    }
}
