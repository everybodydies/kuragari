//! Where the arrow keys, Page Up / Page Down and Home / End take the ring over
//! a page's posters, for every page that has one (`ui/ring.slint`).

use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc};

use crate::{AppWindow, RingGrid, RingMoves, RingSpot};

pub fn init(w: &AppWindow) {
    let ring = w.global::<RingMoves>();
    ring.on_step(|at, key, grids| {
        let grids = read(&grids);
        key.chars().next().and_then(Arrow::from_key).map_or(at.clone(), |arrow| to_spot(step(from_spot(&at), arrow, &grids)))
    });
    ring.on_page(|at, dir, rows, grids| to_spot(Some(page(from_spot(&at), dir > 0.0, rows, &read(&grids)))));
    ring.on_end(|bottom, grids| to_spot(Some(end(bottom, &read(&grids)))));
}

fn read(grids: &ModelRc<RingGrid>) -> Vec<Grid> {
    let size = |n: i32| usize::try_from(n).unwrap_or_default();
    grids.iter().map(|g| Grid { count: size(g.count), cols: size(g.cols).max(1), row: g.row }).collect()
}

fn from_spot(at: &RingSpot) -> Spot {
    let place = |n: i32| usize::try_from(n).unwrap_or_default();
    Spot { grid: place(at.grid), index: place(at.index) }
}

fn to_spot(at: Option<Spot>) -> RingSpot {
    let place = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    at.map_or(RingSpot { grid: -1, index: 0 }, |s| RingSpot { grid: place(s.grid), index: place(s.index) })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Grid {
    count: usize,
    /// At least 1.
    cols: usize,
    /// It scrolls sideways, in one row.
    row: bool,
}

impl Grid {
    /// Cards beside each other: a row has all of its own.
    fn cols(self) -> usize {
        if self.row { self.count.max(1) } else { self.cols }
    }

    fn last_row(self) -> usize {
        self.count.saturating_sub(1) / self.cols()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot {
    grid: usize,
    index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

impl Arrow {
    fn from_key(c: char) -> Option<Arrow> {
        [(Key::LeftArrow, Arrow::Left), (Key::RightArrow, Arrow::Right), (Key::UpArrow, Arrow::Up), (Key::DownArrow, Arrow::Down)]
            .into_iter()
            .find_map(|(key, arrow)| (char::from(key) == c).then_some(arrow))
    }
}

/// Where `arrow` takes the ring; `None` is above all the grids. A ring on a
/// card that is gone counts as on the last one there is.
fn step(at: Spot, arrow: Arrow, grids: &[Grid]) -> Option<Spot> {
    let Some(&grid) = grids.get(at.grid).filter(|g| g.count > 0) else { return Some(at) };
    let (cols, i) = (grid.cols(), at.index.min(grid.count - 1));
    let (row, col) = (i / cols, i % cols);
    let on = |index: usize| Some(Spot { grid: at.grid, index });
    let above = grids[..at.grid].iter().rposition(|g| g.count > 0);
    let below = grids.iter().skip(at.grid + 1).position(|g| g.count > 0).map(|n| at.grid + 1 + n);
    // Sideways from one grid to the next, never into or out of a row.
    let beside = |n: Option<usize>| n.filter(|n| !grid.row && !grids[*n].row);
    match arrow {
        Arrow::Left if i > 0 => on(i - 1),
        Arrow::Left => beside(above).map_or(on(i), |n| Some(Spot { grid: n, index: grids[n].count - 1 })),
        Arrow::Right if i + 1 < grid.count => on(i + 1),
        Arrow::Right => beside(below).map_or(on(i), |n| Some(Spot { grid: n, index: 0 })),
        Arrow::Up if row > 0 => on(i - cols),
        // The same column, in the row that is nearest.
        Arrow::Up => above.map(|n| {
            let g = grids[n];
            let index = (g.last_row() * g.cols() + col.min(g.cols() - 1)).min(g.count - 1);
            Spot { grid: n, index }
        }),
        // Down from the last full row lands on the last card.
        Arrow::Down if row < grid.last_row() => on((i + cols).min(grid.count - 1)),
        Arrow::Down => below.map_or(on(i), |n| {
            let g = grids[n];
            Some(Spot { grid: n, index: col.min(g.cols().min(g.count) - 1) })
        }),
    }
}

/// A page is that many rows, and stops at the first and the last one.
fn page(at: Spot, down: bool, rows: i32, grids: &[Grid]) -> Spot {
    let arrow = if down { Arrow::Down } else { Arrow::Up };
    (0..rows).try_fold(at, |at, _| step(at, arrow, grids).filter(|next| *next != at).ok_or(at)).unwrap_or_else(|stopped| stopped)
}

fn end(bottom: bool, grids: &[Grid]) -> Spot {
    let there = |g: &Grid| g.count > 0;
    let grid = if bottom { grids.iter().rposition(there) } else { grids.iter().position(there) }.unwrap_or_default();
    let index = if bottom { grids.get(grid).map_or(0, |g| g.count.saturating_sub(1)) } else { 0 };
    Spot { grid, index }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ARROWS: [Arrow; 4] = [Arrow::Left, Arrow::Right, Arrow::Up, Arrow::Down];

    fn grid(count: usize, cols: usize) -> Grid {
        Grid { count, cols, row: false }
    }

    fn row(count: usize) -> Grid {
        Grid { count, cols: 1, row: true }
    }

    fn at(grid: usize, index: usize) -> Spot {
        Spot { grid, index }
    }

    #[test]
    fn arrows_walk_one_grid() {
        // 0 1 2 3
        // 4 5 6 7
        // 8 9
        let grids = [grid(10, 4)];
        for (from, arrow, to, why) in [
            (5, Arrow::Left, 4, "one back"),
            (3, Arrow::Right, 4, "on to the next row"),
            (0, Arrow::Left, 0, "nothing before the first"),
            (9, Arrow::Right, 9, "nothing after the last"),
            (6, Arrow::Up, 2, "same column"),
            (1, Arrow::Down, 5, "same column"),
            (7, Arrow::Down, 9, "the row below is shorter"),
            (8, Arrow::Down, 8, "the last row stays put"),
        ] {
            assert_eq!(step(at(0, from), arrow, &grids), Some(at(0, to)), "{from} {arrow:?}: {why}");
        }
        assert_eq!(step(at(0, 3), Arrow::Up, &grids), None, "above the first row");
    }

    #[test]
    fn a_lone_unfilled_row_stays_put() {
        assert_eq!(step(at(0, 1), Arrow::Down, &[grid(3, 6)]), Some(at(0, 1)));
    }

    #[test]
    fn arrows_go_from_one_grid_to_the_next() {
        // 0 1 2 / 3 4, nothing, then 0 1 2 / 3
        let grids = [grid(5, 3), grid(0, 3), grid(4, 3)];
        assert_eq!(step(at(0, 4), Arrow::Down, &grids), Some(at(2, 1)));
        assert_eq!(step(at(0, 2), Arrow::Down, &grids), Some(at(0, 4)), "its own last row comes first");
        assert_eq!(step(at(0, 4), Arrow::Right, &grids), Some(at(2, 0)));
        assert_eq!(step(at(2, 0), Arrow::Left, &grids), Some(at(0, 4)));
        assert_eq!(step(at(2, 2), Arrow::Up, &grids), Some(at(0, 4)));
        assert_eq!(step(at(2, 0), Arrow::Up, &grids), Some(at(0, 3)));
    }

    #[test]
    fn a_row_keeps_left_and_right_to_itself() {
        let grids = [grid(4, 4), row(9), grid(8, 4), row(1)];
        assert_eq!(step(at(0, 3), Arrow::Right, &grids), Some(at(0, 3)));
        assert_eq!(step(at(1, 8), Arrow::Right, &grids), Some(at(1, 8)));
        assert_eq!(step(at(1, 0), Arrow::Left, &grids), Some(at(1, 0)));
        assert_eq!(step(at(1, 7), Arrow::Down, &grids), Some(at(2, 3)), "as far right as the grid goes");
        assert_eq!(step(at(1, 7), Arrow::Up, &grids), Some(at(0, 3)));
        assert_eq!(step(at(2, 6), Arrow::Down, &grids), Some(at(3, 0)));
    }

    #[test]
    fn pages_and_ends() {
        let grids = [grid(5, 3), grid(20, 4)];
        assert_eq!(page(at(0, 1), true, 3, &grids), at(1, 5));
        assert_eq!(page(at(1, 5), false, 3, &grids), at(0, 1));
        assert_eq!(page(at(1, 13), true, 50, &grids), at(1, 17), "stops in the last row");
        assert_eq!(page(at(1, 13), false, 50, &grids), at(0, 1), "stops in the first row");
        assert_eq!((end(false, &grids), end(true, &grids)), (at(0, 0), at(1, 19)));
        assert_eq!((end(false, &[grid(0, 3), grid(2, 3)]), end(true, &[grid(2, 3), grid(0, 3)])), (at(1, 0), at(0, 1)));
    }

    #[test]
    fn only_arrows_move_it() {
        assert_eq!(Arrow::from_key(Key::DownArrow.into()), Some(Arrow::Down));
        assert_eq!(Arrow::from_key(Key::Return.into()), None);
        assert_eq!(Arrow::from_key('d'), None);
    }

    fn grids() -> impl Strategy<Value = Vec<Grid>> {
        let one = (0..30usize, 1..8usize, any::<bool>()).prop_map(|(count, cols, row)| Grid { count, cols, row });
        prop::collection::vec(one, 1..5)
    }

    proptest! {
        #[test]
        fn the_ring_is_always_on_a_card(grids in grids(), keys in prop::collection::vec(0..4usize, 0..40)) {
            prop_assume!(grids.iter().any(|g| g.count > 0));
            let mut now = end(false, &grids);
            for k in keys {
                if let Some(next) = step(now, ARROWS[k], &grids) {
                    now = next;
                }
                prop_assert!(now.index < grids[now.grid].count, "{now:?}");
            }
        }

        #[test]
        fn right_reaches_every_card_of_grids_and_left_goes_back(sizes in prop::collection::vec((0..20usize, 1..8usize), 1..4)) {
            let grids: Vec<Grid> = sizes.into_iter().map(|(count, cols)| grid(count, cols)).collect();
            let total: usize = grids.iter().map(|g| g.count).sum();
            prop_assume!(total > 0);
            let (mut now, last) = (end(false, &grids), end(true, &grids));
            for _ in 1..total {
                let next = step(now, Arrow::Right, &grids).expect("never above");
                prop_assert_eq!(step(next, Arrow::Left, &grids), Some(now));
                now = next;
            }
            prop_assert_eq!(now, last);
        }
    }
}
