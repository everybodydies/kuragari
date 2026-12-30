//! Puts the [`Timeline`] on screen: one model row per loaded week, kept while
//! it stays loaded, so what is on screen isn't built again when other weeks
//! arrive. ui-preview uses this module too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kuragari_core::calendar::Entry;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::timeline::{self, Edge, Side, Timeline, Week, date};
use crate::{AppState, AppWindow, CalendarDay, CalendarEdge, CalendarEntry, CalendarWeek};

thread_local! {
    static WEEKS: RefCell<Rc<VecModel<CalendarWeek>>> = RefCell::default();
}

/// The weeks on screen, one row each.
pub fn weeks() -> Rc<VecModel<CalendarWeek>> {
    WEEKS.with(|w| w.borrow().clone())
}

/// Takes every week off the screen.
pub fn clear() {
    weeks().set_vec(Vec::new());
}

fn day_row(week: &Week, i: usize, today: i32, entries: ModelRc<CalendarEntry>) -> CalendarDay {
    let id = week.start + i as i32;
    let d = date(id);
    let number = d.strftime("%-d").to_string();
    CalendarDay {
        id,
        y: week.day_y[i],
        month: if number == "1" { d.strftime("%b").to_string().into() } else { SharedString::new() },
        number: number.into(),
        weekday: d.strftime("%a").to_string().into(),
        label: d.strftime("%A %-d %B").to_string().into(),
        today: id == today,
        past: id < today,
        height: week.day_h[i],
        entries,
    }
}

fn week_row(week: &Week, today: i32, days: ModelRc<CalendarDay>) -> CalendarWeek {
    CalendarWeek {
        start: week.start,
        y: week.y,
        height: week.height,
        dates: timeline::week_title(week.start).into(),
        past: week.start + 6 < today,
        count: week.total() as i32,
        days,
    }
}

/// Changes a week's days in place. A day that still has the same titles keeps
/// its posters, so they don't arrive again.
fn settle_days(old: &ModelRc<CalendarDay>, new: &ModelRc<CalendarDay>) {
    for (i, day) in new.iter().enumerate() {
        let entries = old.row_data(i).map(|d| d.entries).filter(|had| {
            had.row_count() == day.entries.row_count() && had.iter().zip(day.entries.iter()).all(|(a, b)| a.key == b.key)
        });
        let Some(entries) = entries else {
            old.set_row_data(i, day);
            continue;
        };
        for (j, e) in day.entries.iter().enumerate() {
            if let Some(had) = entries.row_data(j) {
                entries.set_row_data(j, CalendarEntry { image: had.image, has_image: had.has_image, ..e });
            }
        }
        old.set_row_data(i, CalendarDay { entries, ..day });
    }
}

/// Fills the weeks: all of them, or with `keep` only those that aren't on
/// screen yet. `entries` gives a day's, in order.
pub fn fill(w: &AppWindow, t: &Timeline, today: i32, keep: bool, entries: impl Fn(i32) -> Vec<CalendarEntry>) {
    let st = w.global::<AppState>();
    let model = weeks();
    if model.row_count() == 0 {
        // The first weeks open at their place; nothing to glide from.
        st.set_calendar_travel(0);
        st.set_calendar_cut(true);
    }
    let fresh = |week: &Week| {
        let days: Vec<CalendarDay> = (0..7).map(|i| day_row(week, i, today, ModelRc::new(VecModel::from(entries(week.start + i as i32))))).collect();
        week_row(week, today, ModelRc::new(VecModel::from(days)))
    };
    let same = keep && model.iter().next().is_some_and(|first| t.week_of(first.start).is_some());
    if same {
        while let (Some(old), Some(new)) = (model.row_data(0), t.weeks.first()) {
            let Some(i) = t.week_of(old.start).filter(|_| old.start > new.start) else { break };
            model.insert(0, fresh(&t.weeks[i - 1]));
        }
        for week in t.weeks.iter().skip(model.row_count()) {
            model.push(fresh(week));
        }
    } else if model.row_count() == t.weeks.len() && model.iter().zip(&t.weeks).all(|(a, b)| a.start == b.start) {
        for (i, week) in t.weeks.iter().enumerate() {
            let row = fresh(week);
            match model.row_data(i) {
                Some(old) => {
                    settle_days(&old.days, &row.days);
                    model.set_row_data(i, CalendarWeek { days: old.days, ..row });
                }
                None => model.set_row_data(i, row),
            }
        }
    } else {
        model.set_vec(t.weeks.iter().map(fresh).collect::<Vec<_>>());
    }
    // Not set again when it's the same: nothing on screen is built anew.
    let model: ModelRc<CalendarWeek> = model.into();
    if st.get_calendar_weeks() != model {
        st.set_calendar_weeks(model);
    }
}

/// Changes a week's entries on screen in place; `f` says which it changed.
pub fn each_entry(week: i32, f: impl Fn(&mut CalendarEntry) -> bool) {
    let Some(week) = weeks().iter().find(|w| w.start == week) else { return };
    for day in week.days.iter() {
        for i in 0..day.entries.row_count() {
            if let Some(mut e) = day.entries.row_data(i)
                && f(&mut e)
            {
                day.entries.set_row_data(i, e);
            }
        }
    }
}

/// What a card says about when its title airs, as of now.
#[derive(Debug, Clone, PartialEq)]
pub struct When {
    pub status_label: SharedString,
    pub air_label: SharedString,
    pub soon: bool,
}

impl When {
    pub fn of(e: &Entry, now: i64) -> When {
        When { status_label: e.status_label(now).into(), air_label: e.air_label(now).into(), soon: e.soon(now) }
    }
}

/// Changes what the cards, by their keys, say about when they air.
pub fn retime(labels: &HashMap<String, When>) {
    for week in weeks().iter() {
        each_entry(week.start, |e| {
            let Some(when) = labels.get(e.key.as_str()) else { return false };
            if (&e.status_label, &e.air_label, e.soon) == (&when.status_label, &when.air_label, when.soon) {
                return false;
            }
            (e.status_label, e.air_label, e.soon) = (when.status_label.clone(), when.air_label.clone(), when.soon);
            true
        });
    }
}

/// Moves everything to its place on the timeline and the view with it.
/// `end` says what stands at an end: a title and a line under it.
pub fn place(w: &AppWindow, t: &Timeline, today: i32, end: impl Fn(Side) -> (String, String)) {
    let st = w.global::<AppState>();
    let model = weeks();
    for (i, week) in t.weeks.iter().enumerate() {
        let Some(old) = model.row_data(i) else { break };
        for d in 0..7 {
            if let Some(mut day) = old.days.row_data(d)
                && (day.y, day.height) != (week.day_y[d], week.day_h[d])
            {
                (day.y, day.height) = (week.day_y[d], week.day_h[d]);
                old.days.set_row_data(d, day);
            }
        }
        if (old.y, old.height) != (week.y, week.height) {
            model.set_row_data(i, CalendarWeek { y: week.y, height: week.height, ..old });
        }
    }
    let edge = |side| {
        let (y, height) = t.edge_place(side);
        let (state, (title, text)) = match t.edge(side) {
            Edge::More | Edge::Loading => ("loading", Default::default()),
            Edge::Failed => ("failed", (
                if side == Side::Before { "Couldn't load earlier weeks" } else { "Couldn't load later weeks" }.to_owned(),
                "Check that your server is running and this computer is online.".to_owned(),
            )),
            Edge::End => ("end", end(side)),
        };
        CalendarEdge { state: state.into(), y, height, title: title.into(), text: text.into() }
    };
    st.set_calendar_before(edge(Side::Before));
    st.set_calendar_after(edge(Side::After));
    let (top, bottom) = t.bounds();
    st.set_calendar_top(top);
    st.set_calendar_height(bottom - top);
    show_view(w, t, today);
}

/// The bar's title and Today, and the scroll position when Rust moved it.
/// A move of more than a few screens glides only the last one.
pub fn show_view(w: &AppWindow, t: &Timeline, today: i32) {
    let st = w.global::<AppState>();
    if let Some(at) = t.current() {
        st.set_calendar_title(if t.month { timeline::month_title(at) } else { timeline::week_title(at) }.into());
    }
    st.set_calendar_current(t.in_view(today));
    let from = -st.get_calendar_y();
    if (from - t.view).abs() > 0.01 {
        if (from - t.view).abs() > 2.5 * t.fit.view_h {
            // The first weeks and Week / Month have no direction: they fade in.
            if !st.get_calendar_cut() {
                st.set_calendar_travel(if t.view > from { 1 } else { -1 });
            }
            st.set_calendar_cut(true);
        }
        st.set_calendar_y(-t.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_with_the_same_titles_keeps_its_posters() {
        let entry = |key: &str, time: &str, has_image| CalendarEntry { key: key.into(), time: time.into(), has_image, ..Default::default() };
        let day = |entries: Vec<CalendarEntry>| CalendarDay { entries: ModelRc::new(VecModel::from(entries)), ..Default::default() };
        let days = |d: Vec<CalendarDay>| ModelRc::new(VecModel::from(d));
        let old = days(vec![day(vec![entry("a", "18:00", true)]), day(vec![entry("b", "", true)])]);
        let first = old.row_data(0).unwrap().entries;
        settle_days(&old, &days(vec![day(vec![entry("a", "19:00", false)]), day(vec![entry("c", "", false)])]));
        let now = old.row_data(0).unwrap().entries;
        assert_eq!(now, first);
        let a = now.row_data(0).unwrap();
        assert!(a.has_image && a.time == "19:00");
        let c = old.row_data(1).unwrap().entries.row_data(0).unwrap();
        assert!(c.key == "c" && !c.has_image);
    }

    #[test]
    fn time_moves_on_what_the_cards_say() {
        let card = |key: &str, air: &str| CalendarEntry { key: key.into(), air_label: air.into(), soon: true, has_image: true, ..Default::default() };
        let day = CalendarDay { entries: ModelRc::new(VecModel::from(vec![card("a", "In 40 min"), card("b", "18:30")])), ..Default::default() };
        weeks().set_vec(vec![CalendarWeek { start: 7, days: ModelRc::new(VecModel::from(vec![day])), ..Default::default() }]);
        let aired = When { status_label: "Aired".into(), air_label: "Aired".into(), soon: false };
        retime(&HashMap::from([("a".to_owned(), aired)]));
        let entries = weeks().row_data(0).unwrap().days.row_data(0).unwrap().entries;
        let says: Vec<_> = entries.iter().map(|e| (e.air_label.to_string(), e.soon, e.has_image)).collect();
        assert_eq!(says, [("Aired".to_owned(), false, true), ("18:30".to_owned(), true, true)]);
    }
}
