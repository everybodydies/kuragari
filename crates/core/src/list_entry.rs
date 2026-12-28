//! One title's entry on a list, as the list editors of both apps show and
//! change it: the form, what a picked status fills in, and what to send to
//! get from one form to another. AniList's is here, Simkl's in [`simkl`].

pub mod both;
pub mod simkl;

use serde::{Deserialize, Serialize};
use trackers::anilist::{Entry, EntryEdit, FuzzyDate, ListStatus};

/// The editor's statuses, in the order of its chips.
pub const STATUSES: [ListStatus; 6] = [
    ListStatus::Current,
    ListStatus::Planning,
    ListStatus::Completed,
    ListStatus::Repeating,
    ListStatus::Paused,
    ListStatus::Dropped,
];
pub const WATCHING: i32 = 0;
pub const PLANNING: i32 = 1;
pub const COMPLETED: i32 = 2;
pub const REWATCHING: i32 = 3;
pub const PAUSED: i32 = 4;
pub const DROPPED: i32 = 5;

/// What the fields of an editor say. Text is as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Form {
    /// One of the constants above, -1 for none.
    pub status: i32,
    /// 0 to 100, 0 for none.
    pub score: i32,
    pub progress: String,
    pub repeat: String,
    pub started: String,
    pub finished: String,
    pub notes: String,
}

/// A field a status filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Filled {
    field: Field,
    before: String,
    with: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Field {
    Progress,
    Started,
    Finished,
}

impl Field {
    fn of(self, f: &mut Form) -> &mut String {
        match self {
            Field::Progress => &mut f.progress,
            Field::Started => &mut f.started,
            Field::Finished => &mut f.finished,
        }
    }
}

/// What the user changed in an editor, for sending it later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListChange {
    /// What the editor started from.
    pub was: Form,
    /// What it said when saved; `None` takes the title off the list.
    pub now: Option<Form>,
    /// The entry couldn't be read: `was` has no dates, rewatches or notes,
    /// though the service may.
    pub unread: bool,
    /// When it was saved (unix seconds).
    pub at: i64,
}

impl ListChange {
    /// The new score, if that changed: `Some(None)` clears it.
    pub fn score(&self) -> Option<Option<u8>> {
        let now = self.now.as_ref().filter(|n| n.score != self.was.score)?;
        Some(u8::try_from(now.score).ok().filter(|s| *s > 0))
    }

    /// Nothing is left of it.
    pub fn is_empty(&self) -> bool {
        self.now.as_ref() == Some(&self.was)
    }

    /// More was watched than the editor knew of.
    pub fn watched_since(&self, there: &Form) -> bool {
        parse_count(&there.progress) > parse_count(&self.was.progress)
    }

    /// It was completed without knowing how many episodes there are, so all
    /// of them count as watched.
    pub fn completes_blind(&self) -> bool {
        let Some(now) = &self.now else { return false };
        self.unread && now.status == COMPLETED && self.was.status != COMPLETED && now.progress == self.was.progress
    }

    /// The entry as it should be, where the service has `there` by now: what
    /// the user didn't touch stays, and so does an episode watched since.
    /// `None` when it is to be taken off.
    pub fn onto(&self, there: &Form) -> Option<Form> {
        let now = self.now.as_ref()?;
        let mut to = keep_typed(&self.was, now.clone(), there);
        if self.was.status < 0 && now.status == PLANNING && there.status >= 0 {
            // Added in the meantime, perhaps by watching it.
            to.status = there.status;
        }
        let count = |f: &Form| parse_count(&f.progress).unwrap_or(0);
        let (was, now, there_now) = (count(&self.was), count(now), count(there));
        let progress = match now.cmp(&was) {
            std::cmp::Ordering::Greater => now.max(there_now),
            std::cmp::Ordering::Less if there_now == was => now,
            _ => there_now,
        };
        to.progress = progress.to_string();
        if self.unread {
            // Only filled in by the status picked, which leaves a date alone.
            for (to, there) in [(&mut to.started, &there.started), (&mut to.finished, &there.finished)] {
                if !there.is_empty() {
                    to.clone_from(there);
                }
            }
        }
        Some(to)
    }
}

impl Form {
    /// With no more episodes watched than there are.
    pub fn at_most(mut self, episodes: Option<u32>) -> Form {
        if let (Some(total), Some(n)) = (episodes, parse_count(&self.progress))
            && n > total
        {
            self.progress = total.to_string();
        }
        self
    }
}

// ----- The form ------------------------------------------------------------------------

/// "2026-10-03", "2026-10", "2026" or "". A date without a year can't be
/// written that way and shows as none; it stays as it is unless changed.
pub fn date_text(d: Option<FuzzyDate>) -> String {
    d.map(FuzzyDate::text).unwrap_or_default()
}

/// The date typed; "" is no date. `None` when it isn't one.
pub fn parse_date(text: &str) -> Option<FuzzyDate> {
    let text = text.trim();
    if text.is_empty() {
        return Some(FuzzyDate::default());
    }
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() > 3 || parts[0].len() != 4 || parts[1..].iter().any(|p| p.is_empty() || p.len() > 2) {
        return None;
    }
    let mut numbers = Vec::new();
    for p in parts {
        if !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        numbers.push(p.parse::<u32>().ok()?);
    }
    let (year, month, day) = (numbers[0] as i32, numbers.get(1).copied(), numbers.get(2).copied());
    if year < 1900 {
        return None;
    }
    crate::dates::date(year, month.unwrap_or(1), day.unwrap_or(1))?;
    Some(FuzzyDate { year: Some(year), month, day })
}

/// A count typed; an empty field is 0.
pub fn parse_count(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() { Some(0) } else { text.parse().ok() }
}

/// What AniList has, as the fields show it.
pub fn form_of(entry: Option<&Entry>) -> Form {
    let Some(e) = entry else {
        return Form { status: -1, progress: "0".into(), repeat: "0".into(), ..Default::default() };
    };
    Form {
        status: e.status.and_then(|s| STATUSES.iter().position(|x| *x == s)).map_or(-1, |i| i as i32),
        score: e.score.unwrap_or(0) as i32,
        progress: e.progress.unwrap_or(0).to_string(),
        repeat: e.repeat.unwrap_or(0).to_string(),
        started: date_text(e.started_at),
        finished: date_text(e.completed_at),
        notes: e.notes.clone().unwrap_or_default(),
    }
}

/// What to send to get from `was` to `now`, or why it can't be sent.
pub fn diff(was: &Form, now: &Form, episodes: Option<u32>) -> Result<EntryEdit, String> {
    let mut edit = EntryEdit::default();
    if now.status != was.status {
        edit.status = usize::try_from(now.status).ok().and_then(|i| STATUSES.get(i).copied());
    }
    if now.score != was.score {
        edit.score = Some(now.score.clamp(0, 100) as u8);
    }
    let progress = parse_count(&now.progress).ok_or("Write the episodes watched as a number.")?;
    if parse_count(&was.progress) != Some(progress) {
        if let Some(total) = episodes.filter(|t| *t > 0 && progress > *t) {
            return Err(match total {
                1 => "It has only 1 episode.".into(),
                _ => format!("It has only {} episodes.", crate::lists::about::thousands(total)),
            });
        }
        edit.progress = Some(progress);
    }
    let repeat = parse_count(&now.repeat).ok_or("Write the times rewatched as a number.")?;
    if parse_count(&was.repeat) != Some(repeat) {
        edit.repeat = Some(repeat);
    }
    let bad_date = "Write a date as 2026-10-03, or only 2026-10 or 2026.";
    if now.started != was.started {
        edit.started_at = Some(parse_date(&now.started).ok_or(bad_date)?);
    }
    if now.finished != was.finished {
        edit.completed_at = Some(parse_date(&now.finished).ok_or(bad_date)?);
    }
    if now.notes != was.notes {
        edit.notes = Some(now.notes.trim_end().to_owned());
    }
    Ok(edit)
}

/// Picks a status and fills in what follows from it, as AniList's own
/// editor does. What the last pick filled in goes back first, unless it was
/// changed by hand since.
/// `started`: there is a date for that. `finished`: the date for Completed.
pub fn pick_status(form: &mut Form, was: i32, status: i32, episodes: Option<u32>, started: Option<&str>, finished: &str, filled: &mut Vec<Filled>) {
    if status == form.status {
        return;
    }
    for f in filled.drain(..) {
        let field = f.field.of(form);
        if *field == f.with {
            *field = f.before;
        }
    }
    form.status = status;
    // Back to what it was: nothing follows from that.
    if status == was {
        return;
    }
    let (started_empty, finished_empty) = (form.started.is_empty(), form.finished.is_empty());
    let mut fill = |field: Field, with: &str| {
        let slot = field.of(form);
        if *slot != with {
            filled.push(Filled { field, before: std::mem::replace(slot, with.into()), with: with.into() });
        }
    };
    match status {
        WATCHING if started_empty => {
            if let Some(today) = started {
                fill(Field::Started, today);
            }
        }
        COMPLETED => {
            if let Some(n) = episodes.filter(|n| *n > 0) {
                fill(Field::Progress, &n.to_string());
            }
            if finished_empty {
                fill(Field::Finished, finished);
            }
        }
        REWATCHING if was == COMPLETED => fill(Field::Progress, "0"),
        _ => {}
    }
}

/// `text` changed by `by`, from 0 to `max` (0: no end).
pub fn step(text: &str, by: i32, max: i32) -> String {
    let n = parse_count(text).and_then(|n| i32::try_from(n).ok()).unwrap_or(0).saturating_add(by).max(0);
    // One already past the end only comes down.
    let n = if max > 0 && by > 0 { n.min(max) } else { n };
    n.to_string()
}

/// The form with what the user changed since `was`, and the rest as `now`.
pub fn keep_typed(was: &Form, typed: Form, now: &Form) -> Form {
    fn pick<T: PartialEq + Clone>(was: &T, typed: T, now: &T) -> T {
        if typed == *was { now.clone() } else { typed }
    }
    Form {
        status: pick(&was.status, typed.status, &now.status),
        score: pick(&was.score, typed.score, &now.score),
        progress: pick(&was.progress, typed.progress, &now.progress),
        repeat: pick(&was.repeat, typed.repeat, &now.repeat),
        started: pick(&was.started, typed.started, &now.started),
        finished: pick(&was.finished, typed.finished, &now.finished),
        notes: pick(&was.notes, typed.notes, &now.notes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After a save that stopped partway, what the user didn't touch follows
    /// the service, so the next save doesn't send it back.
    #[test]
    fn a_half_saved_form_keeps_only_what_was_typed() {
        let was = Form { status: PLANNING, progress: "0".into(), ..Default::default() };
        let typed = Form { progress: "3".into(), notes: "x".into(), ..was.clone() };
        let now = Form { status: WATCHING, progress: "3".into(), ..Default::default() };
        let kept = keep_typed(&was, typed, &now);
        assert_eq!((kept.status, kept.progress.as_str(), kept.notes.as_str()), (WATCHING, "3", "x"));
    }

    fn entry() -> Entry {
        Entry {
            id: 7,
            status: Some(ListStatus::Current),
            progress: Some(5),
            repeat: None,
            score: Some(85),
            notes: Some("Good".into()),
            started_at: Some(FuzzyDate { year: Some(2026), month: Some(4), day: None }),
            completed_at: Some(FuzzyDate { year: None, month: None, day: None }),
        }
    }

    #[test]
    fn dates() {
        let d = |y, m, day| Some(FuzzyDate { year: Some(y), month: m, day });
        assert_eq!(parse_date(" 2026-10-03 "), d(2026, Some(10), Some(3)));
        assert_eq!(parse_date("2026-1"), d(2026, Some(1), None));
        assert_eq!(parse_date("2026"), d(2026, None, None));
        assert_eq!(parse_date(""), Some(FuzzyDate::default()));
        for bad in ["2026-02-30", "2026-13", "26-10-03", "2026-", "2026-10-03-1", "yesterday", "+026", "0000"] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
        for text in ["2026-10-03", "2026-10", "2026", ""] {
            assert_eq!(date_text(parse_date(text)), text);
        }
    }

    #[test]
    fn only_changes_are_sent() {
        let was = form_of(Some(&entry()));
        assert_eq!((was.status, was.progress.as_str(), was.started.as_str(), was.finished.as_str()), (WATCHING, "5", "2026-04", ""));
        assert_eq!(diff(&was, &was, Some(12)), Ok(EntryEdit::default()));
        let mut now = was.clone();
        now.progress = "6".into();
        now.score = 0;
        now.started = "".into();
        let want = EntryEdit { progress: Some(6), score: Some(0), started_at: Some(FuzzyDate::default()), ..Default::default() };
        assert_eq!(diff(&was, &now, Some(12)), Ok(want));
        now.progress = "13".into();
        assert_eq!(diff(&was, &now, Some(12)), Err("It has only 12 episodes.".into()));
        assert!(diff(&was, &now, None).is_ok());
        now.progress = "-1".into();
        assert!(diff(&was, &now, None).is_err());
        // An emptied count is 0, which is what no rewatches already are.
        now = was.clone();
        now.repeat = "".into();
        assert_eq!(diff(&was, &now, None), Ok(EntryEdit::default()));
    }

    #[test]
    fn a_new_entry_has_a_status() {
        let was = form_of(None);
        let now = Form { status: PLANNING, ..was.clone() };
        assert_eq!(diff(&was, &now, None), Ok(EntryEdit { status: Some(ListStatus::Planning), ..Default::default() }));
    }

    #[test]
    fn a_status_fills_in_and_takes_back() {
        let was = form_of(Some(&entry()));
        let mut f = was.clone();
        let mut filled = Vec::new();
        pick_status(&mut f, WATCHING, COMPLETED, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!((f.progress.as_str(), f.finished.as_str(), f.started.as_str()), ("12", "2026-12-22", "2026-04"));
        // Picked by mistake: all as before, but what was typed since stays.
        f.finished = "2026-12-01".into();
        pick_status(&mut f, WATCHING, WATCHING, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!((f.status, f.progress.as_str(), f.finished.as_str()), (WATCHING, "5", "2026-12-01"));
        assert!(filled.is_empty());
        // Picked again: what was typed stays.
        f.status = WATCHING;
        pick_status(&mut f, WATCHING, COMPLETED, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        f.progress = "10".into();
        pick_status(&mut f, WATCHING, COMPLETED, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!(f.progress, "10");
        filled.clear();
        // Rewatching something finished starts at the first episode.
        let mut done = Form { status: COMPLETED, progress: "12".into(), ..Default::default() };
        pick_status(&mut done, COMPLETED, REWATCHING, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!((done.progress.as_str(), done.started.as_str()), ("0", ""));
        pick_status(&mut done, COMPLETED, COMPLETED, Some(12), Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!((done.progress.as_str(), done.finished.as_str()), ("12", ""));
        // A new title being watched starts today.
        let mut new = form_of(None);
        pick_status(&mut new, -1, WATCHING, None, Some("2026-12-22"), "2026-12-22", &mut filled);
        assert_eq!(new.started, "2026-12-22");
    }

    #[test]
    fn steps() {
        assert_eq!(step("5", 1, 12), "6");
        assert_eq!(step("12", 1, 12), "12");
        assert_eq!(step("0", -1, 12), "0");
        assert_eq!(step("", 1, 0), "1");
        assert_eq!(step("14", -1, 12), "13");
    }
}
