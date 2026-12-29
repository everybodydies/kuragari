//! The Calendar's endless scroll, without the UI: which weeks are loaded,
//! where each one sits, what the view shows and which weeks to load next.
//!
//! Weeks have a place on one long line (`y`, any sign) that never moves
//! while they stay as tall as they were: later weeks are added below the
//! last one and earlier weeks above the first, so nothing on screen jumps.
//! When heights do change (a filter, a resize), the first day in view stays
//! where it is and the rest moves around it.
//!
//! Days are numbers (`day_id`), weeks the number of
//! their Monday. ui-preview uses this module too.

use std::ops::Range;

use kuragari_core::dates;

/// Weeks asked for at a time.
pub const CHUNK: i32 = 4;
/// Between two days, also from one week to the next.
const DAY_GAP: f32 = 36.0;
/// A week with nothing in it: one line.
const EMPTY_WEEK: f32 = 24.0;
/// Between the month grid's rows.
pub const ROW_GAP: f32 = 6.0;
/// Room over the first block and under the last one.
const PAD_TOP: f32 = 20.0;
const PAD_BOTTOM: f32 = 48.0;
/// How far from the view weeks start to load: more ahead than behind, as
/// the page opens near its loaded start.
const AHEAD: f32 = 900.0;
const BEHIND: f32 = 400.0;

pub use kuragari_core::calendar::{date, day_id, monday, month_title, week_title};

/// The Monday of the week that holds the first of `id`'s month, `by` months on.
fn month_row(id: i32, by: i32) -> i32 {
    let d = date(id);
    let (year, month, _) = dates::parts(d);
    let months = year * 12 + month as i32 - 1 + by;
    let first = dates::date(months.div_euclid(12), months.rem_euclid(12) as u32 + 1, 1);
    monday(day_id(first.unwrap_or(d)))
}

/// Sizes that depend on the window (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Posters in a row, and one's height with its text.
    pub per_row: usize,
    pub card_h: f32,
    pub gap: f32,
    /// The date sits above its posters instead of beside them.
    pub narrow: bool,
    /// A month row's height.
    pub row_h: f32,
    /// The bar over the top of the view, and the view with it.
    pub inset: f32,
    pub view_h: f32,
}

impl Default for Fit {
    fn default() -> Self {
        Fit { per_row: 6, card_h: 260.0, gap: 16.0, narrow: false, row_h: 128.0, inset: 72.0, view_h: 800.0 }
    }
}

impl Fit {
    fn day_top(&self) -> f32 {
        if self.narrow { 40.0 } else { 0.0 }
    }

    fn day_height(&self, entries: usize) -> f32 {
        if entries == 0 {
            return if self.narrow { 72.0 } else { 64.0 };
        }
        let rows = entries.div_ceil(self.per_row.max(1)) as f32;
        self.day_top() + rows * self.card_h + (rows - 1.0) * self.gap
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Week {
    /// Its Monday.
    pub start: i32,
    pub y: f32,
    pub height: f32,
    /// Entries shown on each day.
    pub counts: [usize; 7],
    /// Each day's place in the week, and its height.
    pub day_y: [f32; 7],
    pub day_h: [f32; 7],
}

impl Week {
    fn new(start: i32, counts: [usize; 7]) -> Week {
        Week { start, y: 0.0, height: 0.0, counts, day_y: [0.0; 7], day_h: [0.0; 7] }
    }

    pub fn total(&self) -> usize {
        self.counts.iter().sum()
    }

    fn measure(&mut self, fit: &Fit, month: bool) {
        if month {
            self.day_y = [0.0; 7];
            self.day_h = [fit.row_h; 7];
            self.height = fit.row_h;
        } else if self.total() == 0 {
            self.day_y = [0.0; 7];
            self.day_h = [EMPTY_WEEK; 7];
            self.height = EMPTY_WEEK;
        } else {
            let mut y = 0.0;
            for d in 0..7 {
                self.day_y[d] = y;
                self.day_h[d] = fit.day_height(self.counts[d]);
                y += self.day_h[d] + DAY_GAP;
            }
            self.height = y - DAY_GAP;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

/// What follows the loaded weeks on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// More weeks, asked for when the view comes near.
    More,
    Loading,
    Failed,
    /// Nothing has a date beyond this.
    End,
}

/// Where the view is meant to be, until the user scrolls: weeks that still
/// have to load, or a window that changes size, don't lose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aim {
    /// This day, with the end of the one before it still in view; in the
    /// month grid its month, with the day in it.
    Day(i32),
    /// The top of the week that starts on this day.
    Week(i32),
}

#[derive(Debug, Clone)]
pub struct Timeline {
    pub fit: Fit,
    pub month: bool,
    pub weeks: Vec<Week>,
    /// The top of the view on the line.
    pub view: f32,
    before: Edge,
    after: Edge,
    /// The first and last week with anything in it.
    known: (i32, i32),
    aim: Option<Aim>,
}

impl Timeline {
    pub fn new(month: bool) -> Timeline {
        Timeline {
            fit: Fit::default(),
            month,
            weeks: Vec::new(),
            view: 0.0,
            before: Edge::End,
            after: Edge::End,
            known: (0, 0),
            aim: None,
        }
    }

    pub fn edge(&self, side: Side) -> Edge {
        match side {
            Side::Before => self.before,
            Side::After => self.after,
        }
    }

    pub fn set_edge(&mut self, side: Side, edge: Edge) {
        match side {
            Side::Before => self.before = edge,
            Side::After => self.after = edge,
        }
        self.settle();
    }

    fn gap(&self) -> f32 {
        if self.month { ROW_GAP } else { DAY_GAP }
    }

    /// An edge block's place: its top and height.
    pub fn edge_place(&self, side: Side) -> (f32, f32) {
        let h = match self.edge(side) {
            Edge::More | Edge::Loading if self.month => 2.0 * self.fit.row_h + ROW_GAP,
            Edge::More | Edge::Loading => self.fit.day_height(1),
            Edge::Failed => 132.0,
            Edge::End => 76.0,
        };
        let gap = self.gap().max(28.0 * f32::from(u8::from(matches!(self.edge(side), Edge::Failed | Edge::End))));
        match side {
            Side::Before => (self.weeks.first().map_or(0.0, |w| w.y) - gap - h, h),
            Side::After => (self.weeks.last().map_or(0.0, |w| w.y + w.height) + gap, h),
        }
    }

    /// Where the scrolled content starts and ends.
    pub fn bounds(&self) -> (f32, f32) {
        let (after, h) = self.edge_place(Side::After);
        (self.edge_place(Side::Before).0 - PAD_TOP - self.fit.inset, after + h + PAD_BOTTOM)
    }

    fn clamp(&self, view: f32) -> f32 {
        let (top, bottom) = self.bounds();
        view.min(bottom - self.fit.view_h).max(top)
    }

    /// Starts over with `counts` for the weeks from `start`. `known` are the
    /// first and last day with anything on them. The view stays at the day it
    /// showed when that is among them.
    pub fn open(&mut self, start: i32, counts: Vec<[usize; 7]>, known: (i32, i32)) {
        let anchor = self.anchor();
        self.known = (monday(known.0), monday(known.1));
        self.weeks = counts.into_iter().enumerate().map(|(i, c)| Week::new(start + 7 * i as i32, c)).collect();
        self.before = Edge::More;
        self.after = Edge::More;
        self.mark_ends();
        self.place(anchor);
        if let (None, Some((day, _))) = (self.aim, anchor)
            && self.week_of(day).is_none()
        {
            // Scrolled away while these were on their way: load up to there.
            self.go_to(day);
        }
        self.settle();
    }

    /// Forgets the weeks; the next ones open at today.
    pub fn clear(&mut self) {
        self.weeks.clear();
        self.aim = None;
        self.before = Edge::End;
        self.after = Edge::End;
    }

    fn mark_ends(&mut self) {
        if self.weeks.first().is_none_or(|w| w.start <= self.known.0) {
            self.before = Edge::End;
        }
        if self.weeks.last().is_none_or(|w| w.start >= self.known.1) {
            self.after = Edge::End;
        }
    }

    /// The week the view is meant to start with.
    fn aim_week(&self) -> Option<i32> {
        self.aim.map(|aim| match aim {
            Aim::Day(d) if self.month => month_row(d, 0),
            Aim::Day(d) | Aim::Week(d) => monday(d),
        })
    }

    /// The days to load next on a side the view is near, end exclusive. A
    /// week further off is reached in several goes, as the sources only
    /// answer so much at once.
    pub fn wanted(&self, side: Side) -> Option<Range<i32>> {
        let (first, last) = (self.weeks.first()?, self.weeks.last()?);
        if self.edge(side) != Edge::More {
            return None;
        }
        let aim = self.aim_week();
        match side {
            Side::Before => {
                let near = self.view + self.fit.inset - first.y < BEHIND;
                (near || aim.is_some_and(|a| a < first.start)).then(|| (first.start - 7 * CHUNK).max(self.known.0)..first.start)
            }
            Side::After => {
                let near = last.y + last.height - self.view - self.fit.view_h < AHEAD;
                let from = last.start + 7;
                (near || aim.is_some_and(|a| a > last.start)).then(|| from..(from + 7 * CHUNK).min(self.known.1 + 7))
            }
        }
    }

    /// The weeks asked for on `side` are here.
    pub fn add(&mut self, side: Side, counts: Vec<[usize; 7]>) {
        let n = counts.len() as i32;
        match side {
            Side::Before => {
                let Some(first) = self.weeks.first().map(|w| w.start) else { return };
                let new = counts.into_iter().enumerate().map(|(i, c)| Week::new(first - 7 * (n - i as i32), c));
                self.weeks.splice(0..0, new);
                self.before = Edge::More;
            }
            Side::After => {
                let Some(last) = self.weeks.last().map(|w| w.start) else { return };
                self.weeks.extend(counts.into_iter().enumerate().map(|(i, c)| Week::new(last + 7 * (i as i32 + 1), c)));
                self.after = Edge::More;
            }
        }
        self.mark_ends();
        // A week that was there keeps its place, so they all do.
        let keep = match side {
            Side::Before => n as usize,
            Side::After => 0,
        };
        let anchor = self.weeks.get(keep).map(|w| (w.start, w.y + w.day_y[0]));
        self.place(anchor);
        self.settle();
    }

    /// The filters changed what the weeks show.
    pub fn recount(&mut self, counts: Vec<[usize; 7]>) {
        let anchor = self.anchor();
        for (w, c) in self.weeks.iter_mut().zip(counts) {
            w.counts = c;
        }
        self.place(anchor);
        self.settle();
    }

    /// The window or the bar changed size.
    pub fn refit(&mut self, fit: Fit) {
        let anchor = self.anchor();
        // The content moves down with the bar.
        self.view -= fit.inset - self.fit.inset;
        self.fit = fit;
        self.place(anchor);
        self.settle();
    }

    /// The first day in view under the bar, and its place.
    fn anchor(&self) -> Option<(i32, f32)> {
        let line = self.view + self.fit.inset;
        let w = self.weeks.iter().find(|w| w.y + w.height > line)?;
        let d = (0..7).find(|&d| w.y + w.day_y[d] + w.day_h[d] > line)?;
        Some((w.start + d as i32, w.y + w.day_y[d]))
    }

    /// Lines the weeks up around a day that keeps its place.
    fn place(&mut self, anchor: Option<(i32, f32)>) {
        for w in &mut self.weeks {
            w.measure(&self.fit, self.month);
        }
        let at = anchor.and_then(|(day, y)| Some((self.week_of(day)?, day, y)));
        let from = match at {
            Some((i, day, y)) => {
                let w = &mut self.weeks[i];
                w.y = y - w.day_y[(day - w.start) as usize];
                i
            }
            None => match self.weeks.first_mut() {
                Some(w) => {
                    w.y = 0.0;
                    0
                }
                None => return,
            },
        };
        let gap = self.gap();
        for i in from + 1..self.weeks.len() {
            self.weeks[i].y = self.weeks[i - 1].y + self.weeks[i - 1].height + gap;
        }
        for i in (0..from).rev() {
            self.weeks[i].y = self.weeks[i + 1].y - gap - self.weeks[i].height;
        }
    }

    /// Back to where the view is meant to be, or at least on the content.
    fn settle(&mut self) {
        let to = self.aim.and_then(|a| self.target(a)).unwrap_or(self.view);
        self.view = self.clamp(to);
    }

    fn target(&self, aim: Aim) -> Option<f32> {
        let day = match aim {
            Aim::Day(d) if !self.month => d,
            _ => self.aim_week()?,
        };
        let (first, last) = (self.weeks.first()?, self.weeks.last()?);
        if day < first.start {
            return Some(f32::MIN);
        }
        if day >= last.start + 7 {
            return Some(f32::MAX);
        }
        let w = &self.weeks[self.week_of(day)?];
        let under_bar = self.fit.inset + if self.month { 8.0 } else { 32.0 };
        Some(match aim {
            Aim::Day(_) if !self.month => {
                w.y + w.day_y[(day - w.start) as usize] - self.fit.inset - 72.0
            }
            // A month can have more rows than fit.
            Aim::Day(today) if self.month => {
                let row = self.week_of(today).map(|i| self.weeks[i].y + self.weeks[i].height);
                (w.y - under_bar).max(row.map_or(f32::MIN, |end| end + 8.0 - self.fit.view_h))
            }
            _ => w.y - under_bar,
        })
    }

    pub fn week_of(&self, day: i32) -> Option<usize> {
        let first = self.weeks.first()?.start;
        let i = usize::try_from(day - first).ok()? / 7;
        (i < self.weeks.len()).then_some(i)
    }

    /// The user scrolled to `view`.
    pub fn scrolled(&mut self, view: f32) {
        // Following what was set here isn't the user.
        if (view - self.view).abs() > 0.5 {
            self.aim = None;
        }
        self.view = view;
    }

    /// The Monday of the week the view is at.
    pub fn current(&self) -> Option<i32> {
        if let Some(week) = self.aim_week() {
            return Some(week);
        }
        let line = self.view + self.fit.inset + 40.0;
        let at = self.weeks.iter().find(|w| w.y + w.height > line).or(self.weeks.last());
        at.map(|w| w.start)
    }

    pub fn go_today(&mut self, today: i32) {
        self.aim = Some(Aim::Day(today));
        self.settle();
    }

    /// The page was opened from the navigation. `again`, while it was already
    /// open, goes to today. Else the view stays where it was left, and one
    /// left at today is at today on a later day too.
    pub fn page_opened(&mut self, again: bool, today: i32) {
        if again || matches!(self.aim, Some(Aim::Day(_))) {
            self.go_today(today);
        }
    }

    /// To the week (or in the month grid, the month) that holds `day`.
    pub fn go_to(&mut self, day: i32) {
        // Nothing to go through yet; the first weeks open at today.
        if self.weeks.is_empty() {
            return;
        }
        let to = if self.month { month_row(day, 0) } else { monday(day) };
        self.aim = Some(Aim::Week(to.clamp(self.known.0, self.known.1)));
        self.settle();
    }

    /// `by` weeks (or months) on from the one in view.
    pub fn step(&mut self, by: i32) {
        let Some(at) = self.current() else { return };
        // A row belongs to the month its Sunday is in.
        self.go_to(if self.month { month_row(at + 6, by) + 6 } else { at + 7 * by });
    }

    /// Whether most of `day` shows under the bar.
    pub fn in_view(&self, day: i32) -> bool {
        self.week_of(day).is_some_and(|i| {
            let w = &self.weeks[i];
            let d = (day - w.start) as usize;
            let top = w.y + w.day_y[d];
            let (from, to) = (self.view + self.fit.inset, self.view + self.fit.view_h);
            // Half of it, or of the view when it is taller.
            (top + w.day_h[d]).min(to) - top.max(from) >= w.day_h[d].min(to - from) / 2.0
        })
    }

    /// The loaded weeks within `margin` of the view.
    pub fn near(&self, margin: f32) -> impl Iterator<Item = &Week> {
        let (top, bottom) = (self.view - margin, self.view + self.fit.view_h + margin);
        self.weeks.iter().filter(move |w| w.y < bottom && w.y + w.height > top)
    }

    /// Scrolls just enough to show an entry of a day.
    pub fn reveal(&mut self, day: i32, entry: usize) {
        let Some(i) = self.week_of(day) else { return };
        let w = &self.weeks[i];
        let (mut top, mut h) = (w.y, w.height);
        if !self.month {
            let row = (entry / self.fit.per_row.max(1)) as f32;
            top += w.day_y[(day - w.start) as usize] + self.fit.day_top() + row * (self.fit.card_h + self.fit.gap);
            h = self.fit.card_h;
        }
        let (min, max) = (top + h + 12.0 - self.fit.view_h, top - self.fit.inset - 12.0);
        let to = self.clamp(self.view.max(min).min(max));
        if to != self.view {
            self.aim = None;
            self.view = to;
        }
    }

    /// Moves the keyboard ring from `focus` (day, entry): "next",
    /// "previous", "up", "down", "left" or "right". The first press starts
    /// at today, or at the top of the view when today isn't in it. `None`
    /// when there is nothing that way; for "next" and "previous" (Tab), which
    /// have to get to the page's buttons some time, also past the week (or
    /// month) they are in.
    pub fn move_focus(&self, focus: Option<(i32, usize)>, dir: &str, today: i32) -> Option<(i32, usize)> {
        let first = self.weeks.first()?.start;
        let counts: Vec<usize> = self.weeks.iter().flat_map(|w| w.counts).collect();
        let from = focus.and_then(|(d, e)| Some((usize::try_from(d - first).ok()?, e)));
        let start = if self.in_view(today) { today } else { self.anchor().map_or(first, |(d, _)| d) };
        let start = (start - first).max(0) as usize;
        let to = match (dir, from) {
            ("next" | "previous", _) => step_focus(&counts, from, dir == "next", start),
            (_, None) => step_focus(&counts, None, true, start),
            (_, Some(from)) => arrow_focus(&counts, from, dir, self.fit.per_row.max(1), self.month),
        };
        let to = to.map(|(d, e)| (first + d as i32, e));
        let stretch = |day: i32| if self.month { month_row(monday(day) + 6, 0) } else { monday(day) };
        to.filter(|(day, _)| !matches!(dir, "next" | "previous") || focus.is_none_or(|(from, _)| stretch(from) == stretch(*day)))
    }
}

/// The entry after (or before) `from`, over days in order. With nothing
/// focused it starts at day `start`: forward takes the first entry on or
/// after it, backward the last one before it, falling back to either end.
/// `None` past either end.
fn step_focus(counts: &[usize], from: Option<(usize, usize)>, forward: bool, start: usize) -> Option<(usize, usize)> {
    let flat: Vec<(usize, usize)> = counts.iter().enumerate().flat_map(|(d, &n)| (0..n).map(move |e| (d, e))).collect();
    let at = from.and_then(|f| flat.iter().position(|&p| p == f));
    let first_from_start = flat.iter().position(|&(d, _)| d >= start);
    let next = match (at, forward) {
        (None, true) => first_from_start.unwrap_or(0),
        (None, false) => match first_from_start {
            Some(i) if i > 0 => i - 1,
            _ => flat.len().checked_sub(1)?,
        },
        (Some(i), true) => i + 1,
        (Some(i), false) => i.checked_sub(1)?,
    };
    flat.get(next).copied()
}

/// Arrow keys over the entries, laid out as on screen. Week: Left and Right
/// walk the posters in reading order; Up and Down move a row, and past a
/// band's first or last row reach the nearest day with something, in the
/// same column. Month: each cell's lines stack, so Up and Down walk them
/// and then move a week (seven days); Left and Right move to the nearest
/// day with something. `None` at an edge.
fn arrow_focus(counts: &[usize], (day, entry): (usize, usize), dir: &str, per_row: usize, month: bool) -> Option<(usize, usize)> {
    let n = *counts.get(day)?;
    let filled = |d: &usize| counts.get(*d).is_some_and(|&c| c > 0);
    if !month {
        let (row, col, last) = (entry / per_row, entry % per_row, (n.max(1) - 1) / per_row);
        return match dir {
            "left" | "right" => step_focus(counts, Some((day, entry)), dir == "right", 0),
            "down" if row < last => Some((day, (entry + per_row).min(n - 1))),
            "up" if row > 0 => Some((day, entry - per_row)),
            "down" => {
                let d = (day + 1..counts.len()).find(filled)?;
                Some((d, col.min(counts[d] - 1)))
            }
            _ => {
                let d = (0..day).rev().find(filled)?;
                let start = (counts[d] - 1) / per_row * per_row;
                Some((d, (start + col).min(counts[d] - 1)))
            }
        };
    }
    match dir {
        "down" if entry + 1 < n => Some((day, entry + 1)),
        "up" if entry > 0 => Some((day, entry - 1)),
        "down" => (day + 7..counts.len()).step_by(7).find(filled).map(|d| (d, 0)),
        "up" => (0..=day.checked_sub(7)?).rev().step_by(7).find(filled).map(|d| (d, counts[d] - 1)),
        "right" => (day + 1..counts.len()).find(filled).map(|d| (d, entry.min(counts[d] - 1))),
        _ => (0..day).rev().find(filled).map(|d| (d, entry.min(counts[d] - 1))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> i32 {
        day_id(dates::date(y, m, day).unwrap())
    }

    const BUSY: [usize; 7] = [2, 0, 9, 1, 0, 3, 1];
    const NONE: [usize; 7] = [0; 7];

    /// Opened on Wednesday 23 December 2026, with dates from 1999 to April 2027.
    fn opened(month: bool) -> Timeline {
        let mut t = Timeline::new(month);
        t.open(d(2026, 12, 14), vec![BUSY; 5], (d(1999, 4, 7), d(2027, 4, 1)));
        t.go_today(d(2026, 12, 23));
        t
    }

    /// Where a day is drawn, from the top of the window.
    fn on_screen(t: &Timeline, day: i32) -> f32 {
        let w = &t.weeks[t.week_of(day).unwrap()];
        w.y + w.day_y[(day - w.start) as usize] - t.view
    }

    fn load(t: &mut Timeline, side: Side) -> Range<i32> {
        let r = t.wanted(side).expect("wants more");
        t.set_edge(side, Edge::Loading);
        assert_eq!(t.wanted(side), None, "asks once");
        t.add(side, vec![BUSY; ((r.end - r.start) / 7) as usize]);
        r
    }

    fn assert_stacked(t: &Timeline) {
        for p in t.weeks.windows(2) {
            assert_eq!(p[1].start, p[0].start + 7);
            assert!((p[0].y + p[0].height + t.gap() - p[1].y).abs() < 0.1);
        }
    }

    #[test]
    fn weeks_start_on_monday() {
        for (day, start) in [(d(2026, 12, 21), d(2026, 12, 21)), (d(2026, 12, 27), d(2026, 12, 21)), (d(2027, 1, 1), d(2026, 12, 28))] {
            assert_eq!(monday(day), start);
        }
    }

    #[test]
    fn titles() {
        assert_eq!(week_title(d(2026, 12, 21)), "21 to 27 Dec 2026");
        assert_eq!(week_title(d(2026, 12, 28)), "28 Dec 2026 to 3 Jan 2027");
        assert_eq!(week_title(d(2027, 3, 29)), "29 Mar to 4 Apr 2027");
        assert_eq!(month_title(d(2026, 12, 28)), "January 2027");
    }

    #[test]
    fn opens_at_today_under_the_end_of_yesterday() {
        let t = opened(false);
        assert_eq!(on_screen(&t, d(2026, 12, 23)), t.fit.inset + 72.0);
        assert!(t.in_view(d(2026, 12, 23)));
        assert_eq!(t.current(), Some(d(2026, 12, 21)));
    }

    #[test]
    fn a_week_runs_into_the_next() {
        let mut t = opened(false);
        let below = |t: &Timeline, day: i32| {
            let w = &t.weeks[t.week_of(day).unwrap()];
            on_screen(t, day + 1) - on_screen(t, day) - w.day_h[(day - w.start) as usize]
        };
        // Sunday to Monday is the same step as Monday to Tuesday.
        assert_eq!(below(&t, d(2026, 12, 27)), below(&t, d(2026, 12, 28)));
        // Today on a Monday has the end of Sunday above it too.
        t.go_today(d(2026, 12, 28));
        assert_eq!(on_screen(&t, d(2026, 12, 28)), t.fit.inset + 72.0);
        assert_eq!(t.current(), Some(d(2026, 12, 28)));
        t.scrolled(t.view + 1.0);
        assert_eq!(t.current(), Some(d(2026, 12, 28)), "not the week that ends above it");
    }

    #[test]
    fn coming_back_keeps_the_place_and_only_again_goes_to_today() {
        for month in [false, true] {
            let today = d(2026, 12, 23);
            let mut t = opened(month);
            let at_today = t.view;
            t.scrolled(at_today + 700.0);
            t.page_opened(false, today);
            assert_eq!(t.view, at_today + 700.0);
            t.page_opened(false, today + 1);
            assert_eq!(t.view, at_today + 700.0, "on a later day too");
            t.page_opened(true, today);
            assert_eq!(t.view, at_today);

            // Weeks gone to with the arrows are a place as well.
            t.step(1);
            let on = t.view;
            t.page_opened(false, today);
            assert_eq!(t.view, on);
        }
    }

    #[test]
    fn left_at_today_it_comes_back_at_the_new_today() {
        let mut t = opened(false);
        t.page_opened(false, d(2026, 12, 29));
        assert_eq!(on_screen(&t, d(2026, 12, 29)), t.fit.inset + 72.0);
    }

    #[test]
    fn an_empty_week_is_one_line() {
        let mut t = opened(false);
        t.recount(vec![BUSY, NONE, NONE, BUSY, BUSY]);
        assert_eq!(t.weeks[1].height, EMPTY_WEEK);
        assert_stacked(&t);
        t.go_today(d(2026, 12, 23));
        assert!(t.in_view(d(2026, 12, 23)));
        assert_eq!(t.current(), Some(d(2026, 12, 21)));
    }

    #[test]
    fn earlier_weeks_load_without_moving_anything() {
        let mut t = opened(false);
        t.scrolled(t.weeks[0].y);
        let (view, seen) = (t.view, on_screen(&t, d(2026, 12, 16)));
        assert_eq!(load(&mut t, Side::Before), d(2026, 11, 16)..d(2026, 12, 14));
        assert_eq!((t.view, on_screen(&t, d(2026, 12, 16))), (view, seen));
        assert_stacked(&t);
        assert_eq!(t.edge(Side::Before), Edge::More);
    }

    #[test]
    fn later_weeks_load_up_to_the_last_date() {
        let mut t = opened(false);
        assert_eq!(t.wanted(Side::After), None, "far from the end");
        let mut asked = Vec::new();
        while t.edge(Side::After) == Edge::More {
            t.scrolled(t.clamp(f32::MAX));
            asked.push(load(&mut t, Side::After));
        }
        assert_eq!(asked[0], d(2027, 1, 18)..d(2027, 2, 15));
        // 1 April 2027 is a Thursday.
        assert_eq!(asked.last().unwrap().end, d(2027, 4, 5));
        assert_eq!(t.edge(Side::After), Edge::End);
        assert_eq!(t.wanted(Side::After), None);
        assert_stacked(&t);
    }

    #[test]
    fn failed_weeks_wait_for_a_retry() {
        let mut t = opened(false);
        t.scrolled(t.clamp(f32::MAX));
        t.set_edge(Side::After, Edge::Failed);
        t.scrolled(t.clamp(f32::MAX) - 1.0);
        assert_eq!(t.wanted(Side::After), None);
        t.set_edge(Side::After, Edge::More);
        assert!(t.wanted(Side::After).is_some());
    }

    #[test]
    fn steps_past_what_is_loaded_land_once_it_is() {
        let mut t = opened(false);
        for _ in 0..12 {
            t.step(1);
        }
        assert_eq!(t.current(), Some(d(2027, 3, 15)));
        assert_eq!(load(&mut t, Side::After), d(2027, 1, 18)..d(2027, 2, 15), "never too much at once");
        while t.wanted(Side::After).is_some() {
            load(&mut t, Side::After);
        }
        let w = &t.weeks[t.week_of(d(2027, 3, 15)).unwrap()];
        assert_eq!(w.y - t.view, t.fit.inset + 32.0);
        t.step(-1);
        assert_eq!(t.current(), Some(d(2027, 3, 8)));
        // Not past the last date.
        for _ in 0..9 {
            t.step(1);
        }
        assert_eq!(t.current(), Some(d(2027, 3, 29)));
    }

    #[test]
    fn a_filter_or_a_resize_keeps_the_day_in_view() {
        let mut t = opened(false);
        let day = d(2027, 1, 6);
        let i = t.week_of(day).unwrap();
        t.scrolled(t.weeks[i].y + t.weeks[i].day_y[2] - t.fit.inset);
        let seen = on_screen(&t, day);
        t.recount(vec![[1; 7]; 5]);
        assert!((on_screen(&t, day) - seen).abs() < 0.1);
        t.refit(Fit { per_row: 2, view_h: 600.0, ..t.fit });
        assert!((on_screen(&t, day) - seen).abs() < 0.1);
        assert_stacked(&t);
        // A notice in the bar pushes the content down.
        t.refit(Fit { inset: t.fit.inset + 36.0, ..t.fit });
        assert!((on_screen(&t, day) - seen - 36.0).abs() < 0.1);
    }

    #[test]
    fn a_reload_keeps_the_day_in_view() {
        let mut t = opened(false);
        t.scrolled(t.view + 900.0);
        let (day, _) = t.anchor().unwrap();
        let seen = on_screen(&t, day);
        t.open(d(2026, 12, 21), vec![[3; 7]; 5], (d(1999, 4, 7), d(2027, 4, 1)));
        assert!((on_screen(&t, day) - seen).abs() < 0.1);
    }

    #[test]
    fn a_reload_finds_the_way_back_to_weeks_it_didnt_bring() {
        let mut t = opened(false);
        t.scrolled(t.clamp(f32::MAX));
        load(&mut t, Side::After);
        t.scrolled(t.clamp(f32::MAX));
        let (day, _) = t.anchor().unwrap();
        t.open(d(2026, 12, 14), vec![BUSY; 5], (d(1999, 4, 7), d(2027, 4, 1)));
        assert_eq!(t.current(), Some(monday(day)));
        assert!(load(&mut t, Side::After).contains(&day));
        assert!(t.in_view(monday(day)));
    }

    #[test]
    fn keys_before_the_first_weeks_do_nothing() {
        let mut t = Timeline::new(false);
        t.go_today(d(2026, 12, 23));
        t.step(1);
        assert_eq!(t.current(), Some(d(2026, 12, 21)));
        assert_eq!(t.move_focus(None, "down", d(2026, 12, 23)), None);
        // Cleared (another account): the same again.
        let mut t = opened(false);
        t.clear();
        t.step(1);
        assert_eq!(t.current(), None);
    }

    #[test]
    fn months_step_by_the_row_with_their_first_day() {
        let mut t = opened(true);
        assert_eq!(month_title(t.current().unwrap()), "December 2026");
        // 1 December 2026 is a Tuesday, in a week that isn't loaded yet.
        assert_eq!(load(&mut t, Side::Before).start, d(2026, 11, 16));
        assert_eq!(on_screen(&t, d(2026, 12, 1)), t.fit.inset + 8.0);
        t.step(1);
        assert_eq!(t.current(), Some(d(2026, 12, 28)));
        assert_eq!(month_title(t.current().unwrap()), "January 2027");
        assert!(!t.in_view(d(2026, 12, 23)), "only the end of its row shows");
        t.step(1);
        assert_eq!(month_title(t.current().unwrap()), "February 2027");
        t.step(-2);
        assert_eq!(month_title(t.current().unwrap()), "December 2026");
    }

    #[test]
    fn today_shows_in_a_month_of_six_rows() {
        // August 2026 starts on a Saturday; the 31st is in its sixth row.
        let today = d(2026, 8, 31);
        let mut t = Timeline::new(true);
        t.open(d(2026, 7, 20), vec![BUSY; 9], (d(1999, 4, 7), d(2027, 4, 1)));
        t.refit(Fit { row_h: 140.0, ..t.fit });
        t.go_today(today);
        assert!(t.in_view(today));
        assert_eq!(on_screen(&t, today) + 140.0 + 8.0, t.fit.view_h);
        assert_eq!(month_title(t.current().unwrap()), "August 2026");
        t.go_today(d(2026, 8, 4));
        assert_eq!(on_screen(&t, d(2026, 8, 1)), t.fit.inset + 8.0);
    }

    #[test]
    fn slow_scrolling_adds_up() {
        let mut t = opened(false);
        let from = t.view;
        for _ in 0..10 {
            t.scrolled(t.view + 0.4);
        }
        assert!((t.view - from - 4.0).abs() < 0.1);
    }

    #[test]
    fn a_calendar_with_one_week_has_two_ends() {
        let mut t = Timeline::new(false);
        let today = d(2026, 12, 23);
        t.open(monday(today), vec![NONE], (today, today));
        t.go_today(today);
        assert_eq!((t.edge(Side::Before), t.edge(Side::After)), (Edge::End, Edge::End));
        t.step(1);
        t.step(-1);
        assert_eq!(t.current(), Some(monday(today)));
    }

    #[test]
    fn the_ring_starts_where_the_view_is() {
        let mut t = opened(false);
        assert_eq!(t.move_focus(None, "down", d(2026, 12, 23)), Some((d(2026, 12, 23), 0)));
        t.go_to(d(2027, 1, 11));
        let to = t.move_focus(None, "next", d(2026, 12, 23)).unwrap();
        assert_eq!(to, (d(2027, 1, 11), 0));
        assert_eq!(t.move_focus(Some(to), "left", 0), Some((d(2027, 1, 10), 0)));
        // Tab leaves for the page's buttons at the end of the week.
        assert_eq!(t.move_focus(Some(to), "previous", 0), None);
        assert_eq!(t.move_focus(Some((d(2027, 1, 16), 2)), "next", 0), Some((d(2027, 1, 17), 0)));
        assert_eq!(t.move_focus(Some((d(2027, 1, 17), 0)), "next", 0), None);
    }

    #[test]
    fn the_ringed_entry_is_scrolled_into_view() {
        let mut t = opened(false);
        let day = d(2027, 1, 13);
        t.reveal(day, 8);
        let row = on_screen(&t, day) + t.fit.card_h + t.fit.gap;
        assert!((row + t.fit.card_h + 12.0 - t.fit.view_h).abs() < 0.1);
        t.reveal(day, 0);
        let view = t.view;
        t.reveal(day, 1);
        assert_eq!(t.view, view, "already in view");
    }

    #[test]
    fn focus_walks_entries_across_days() {
        let counts = [2, 0, 1];
        assert_eq!(step_focus(&counts, None, true, 0), Some((0, 0)));
        assert_eq!(step_focus(&counts, None, false, 0), Some((2, 0)));
        assert_eq!(step_focus(&counts, Some((0, 1)), true, 0), Some((2, 0)));
        assert_eq!(step_focus(&counts, Some((2, 0)), true, 0), None);
        assert_eq!(step_focus(&counts, Some((0, 0)), false, 0), None);
        assert_eq!(step_focus(&[0, 0], None, true, 0), None);
        // Starting from day 1, which is empty: forward lands on the next day
        // with something, backward on the last entry before it.
        assert_eq!(step_focus(&counts, None, true, 1), Some((2, 0)));
        assert_eq!(step_focus(&counts, None, false, 1), Some((0, 1)));
        // Nothing on or after it: forward falls back to the first entry.
        assert_eq!(step_focus(&[1, 0], None, true, 1), Some((0, 0)));
    }

    #[test]
    fn arrows_follow_the_layout() {
        // Week, 3 posters a row: day 0 has 5 (two rows), day 1 none, day 2 has 2.
        let counts = [5, 0, 2];
        assert_eq!(arrow_focus(&counts, (0, 1), "down", 3, false), Some((0, 4)));
        assert_eq!(arrow_focus(&counts, (0, 2), "down", 3, false), Some((0, 4)));
        assert_eq!(arrow_focus(&counts, (0, 4), "down", 3, false), Some((2, 1)));
        assert_eq!(arrow_focus(&counts, (2, 1), "up", 3, false), Some((0, 4)));
        assert_eq!(arrow_focus(&counts, (2, 0), "up", 3, false), Some((0, 3)));
        assert_eq!(arrow_focus(&counts, (0, 1), "up", 3, false), None);
        assert_eq!(arrow_focus(&counts, (2, 1), "down", 3, false), None);
        assert_eq!(arrow_focus(&counts, (0, 4), "right", 3, false), Some((2, 0)));
        // Month: lines stack in a cell, then a week up or down.
        let mut month = [0; 14];
        month[2] = 2;
        month[9] = 1;
        month[10] = 1;
        assert_eq!(arrow_focus(&month, (2, 0), "down", 7, true), Some((2, 1)));
        assert_eq!(arrow_focus(&month, (2, 1), "down", 7, true), Some((9, 0)));
        assert_eq!(arrow_focus(&month, (9, 0), "up", 7, true), Some((2, 1)));
        assert_eq!(arrow_focus(&month, (9, 0), "right", 7, true), Some((10, 0)));
        assert_eq!(arrow_focus(&month, (2, 1), "left", 7, true), None);
        assert_eq!(arrow_focus(&month, (10, 0), "down", 7, true), None);
    }
}
