//! A Simkl entry in the list editor. Simkl counts single episodes and
//! dates those, not the title, so a number typed becomes the episodes to
//! mark or unmark, and the finished date goes on the last of them.

use crate::dates::{self, Date};
use trackers::Ids;
use trackers::simkl::{EntryEdit, EpisodeState, Episodes, Finished, ListItem, ListName, NO_DATE, NOTE_LENGTH, Progress};

use super::*;
use crate::tracking::{Seasons, SimklTitleRef};

/// What the editor knows of its title.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// In Simkl's film catalog: no episodes.
    pub movie: bool,
    /// A film, which an anime can be too.
    pub film: bool,
    pub seasons: Seasons,
    pub ids: Ids,
    pub progress: Progress,
    /// A save from this editor failed partway, so what Simkl has may be from it.
    pub begun: bool,
}

impl Known {
    pub fn title(&self, simkl: u64) -> SimklTitleRef {
        SimklTitleRef { simkl, film: self.film, seasons: self.seasons, ids: self.ids.clone() }
    }

    pub fn watched(&self) -> usize {
        self.progress.episodes.iter().filter(|e| e.watched).count()
    }

    /// Episodes that can be marked: those that are out, or already are.
    pub fn markable(&self) -> usize {
        self.progress.episodes.iter().filter(|e| e.watched || e.aired).count()
    }

    pub fn last_date(&self) -> Option<Date> {
        day(self.progress.last_watched_at.as_deref())
    }

    /// The day the title was finished if it goes to Completed: today when
    /// that marks something, else when the last of it was watched.
    pub fn finish_day(&self, today: Date) -> Option<Date> {
        if self.movie && self.progress.list != Some(ListName::Completed) || self.watched() < self.markable() {
            return Some(today);
        }
        self.last_date()
    }
}

/// The form's statuses (`Form.status`) Simkl has a list for.
pub fn list_of(status: i32) -> Option<ListName> {
    Some(match status {
        WATCHING => ListName::Watching,
        PLANNING => ListName::PlanToWatch,
        COMPLETED => ListName::Completed,
        PAUSED => ListName::Hold,
        DROPPED => ListName::Dropped,
        _ => return None,
    })
}

pub fn status_of(list: Option<ListName>) -> i32 {
    match list {
        Some(ListName::Watching) => WATCHING,
        Some(ListName::PlanToWatch) => PLANNING,
        Some(ListName::Completed) => COMPLETED,
        Some(ListName::Hold) => PAUSED,
        Some(ListName::Dropped) => DROPPED,
        None => -1,
    }
}

/// The lists to pick from. A movie is watched or it isn't.
pub fn choices(movie: bool) -> Vec<i32> {
    if movie { vec![PLANNING, COMPLETED, DROPPED] } else { vec![WATCHING, PLANNING, COMPLETED, PAUSED, DROPPED] }
}

/// The local day of a time of Simkl's; `None` for "a long time ago" too.
pub fn day(at: Option<&str>) -> Option<Date> {
    dates::day_here(at?).filter(|d| d.year() > 1970)
}

/// Noon that day here, as Simkl takes it.
pub fn at_noon(d: Date) -> Option<String> {
    dates::text(dates::unix_at(d.at(12, 0, 0, 0))?)
}

pub fn day_text(d: Option<Date>) -> String {
    d.map(|d| d.strftime("%Y-%m-%d").to_string()).unwrap_or_default()
}

pub fn form_of(k: &Known, item: Option<&ListItem>) -> Form {
    let status = status_of(k.progress.list);
    Form {
        status,
        score: item.and_then(|i| i.rating).map_or(0, |r| i32::from(r) * 10),
        progress: k.watched().to_string(),
        repeat: "0".into(),
        started: String::new(),
        finished: if status == COMPLETED { day_text(k.last_date()) } else { String::new() },
        notes: item.and_then(|i| i.note.clone()).unwrap_or_default(),
    }
}

pub fn by_season<'a>(episodes: impl IntoIterator<Item = &'a EpisodeState>) -> Episodes {
    let mut out = Episodes::new();
    for e in episodes {
        match out.last_mut().filter(|(season, _)| *season == e.season) {
            Some((_, numbers)) => numbers.push(e.number),
            None => out.push((e.season, vec![e.number])),
        }
    }
    out
}

/// What to send to get from `was` to `now`, or why it can't be sent.
pub fn diff(was: &Form, now: &Form, k: &Known, today: Date) -> Result<EntryEdit, String> {
    let mut edit = EntryEdit { new_note: was.notes.is_empty(), ..EntryEdit::default() };
    if now.status != was.status {
        edit.list = list_of(now.status);
    }
    let ten = |score: i32| u8::try_from(score).ok().filter(|s| *s > 0).map_or(0, crate::tracking::to_ten);
    if ten(now.score) != ten(was.score) {
        edit.rating = Some(ten(now.score));
    }
    let all = &k.progress.episodes;
    let watched = k.watched();
    let want = if k.movie { watched } else { parse_count(&now.progress).ok_or("Write the episodes watched as a number.")? as usize };
    if want > watched {
        if want > k.markable() {
            return Err(match k.markable() {
                0 => "None of its episodes are out yet.".into(),
                1 => "Only 1 episode is out.".into(),
                n => format!("Only {} episodes are out.", crate::lists::about::thousands(n)),
            });
        }
        edit.watch = by_season(all.iter().filter(|e| !e.watched && e.aired).take(want - watched));
    } else if want < watched {
        edit.unwatch = by_season(all.iter().filter(|e| e.watched).skip(want));
    }
    if now.status == COMPLETED {
        finish(was, now, k, today, want, &mut edit)?;
    }
    let note = now.notes.trim();
    if note != was.notes.trim() {
        let length = note.chars().count();
        if length > NOTE_LENGTH {
            return Err(format!("Simkl keeps notes of up to {NOTE_LENGTH} characters. This one has {length}."));
        }
        edit.note = Some(note.to_owned());
    }
    Ok(edit)
}

/// The date of a title on Completed.
pub fn finish(was: &Form, now: &Form, k: &Known, today: Date, want: usize, edit: &mut EntryEdit) -> Result<(), String> {
    let date = match parse_date(&now.finished).ok_or("Write the date as 2026-10-03.")? {
        d if d == FuzzyDate::default() => None,
        FuzzyDate { year: Some(y), month: Some(m), day: Some(d) } => crate::dates::date(y, m, d),
        _ => return Err("Simkl needs the whole date, as 2026-10-03.".into()),
    };
    // Not touched: what is marked now was watched now.
    if was.status == COMPLETED && was.finished == now.finished {
        return Ok(());
    }
    let marks = !edit.watch.is_empty() || (k.movie && edit.list.is_some());
    // The date it gets anyway, or has.
    let given = if marks { Some(today) } else { k.last_date() };
    if date == given {
        return Ok(());
    }
    let at = match date {
        Some(d) => at_noon(d).ok_or("Write the date as 2026-10-03.")?,
        None if k.movie || marks => NO_DATE.to_owned(),
        None => return Err("Simkl keeps a date for every series that was watched. Pick one.".into()),
    };
    if marks {
        edit.watched_at = Some(at.clone());
    }
    if k.movie {
        if !marks {
            edit.finished = Some(Finished { at, episodes: Vec::new() });
        }
        return Ok(());
    }
    // Finished that day: nothing was watched later.
    let kept: Vec<&EpisodeState> = k.progress.episodes.iter().filter(|e| e.watched).take(want).collect();
    let last = kept.last().copied().filter(|_| !marks);
    let later = |e: &EpisodeState| date.is_some_and(|d| day(e.watched_at.as_deref()).is_some_and(|w| w > d));
    let episodes = by_season(kept.iter().copied().filter(|e| later(e) || Some(*e) == last));
    if !episodes.is_empty() {
        edit.finished = Some(Finished { at, episodes });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn noon(s: &str) -> String {
        at_noon(date(s)).unwrap()
    }

    /// Two seasons of three; the last episode isn't out.
    fn show(watched: usize, list: Option<ListName>) -> Known {
        let episodes: Vec<_> = (0..6u32)
            .map(|i| EpisodeState {
                season: i / 3 + 1,
                number: i % 3 + 1,
                watched: (i as usize) < watched,
                aired: i < 5,
                watched_at: ((i as usize) < watched).then(|| noon(&format!("2026-11-0{}", i + 1))),
            })
            .collect();
        let last_watched_at = episodes.iter().rev().find_map(|e| e.watched_at.clone());
        Known { progress: Progress { list, last_watched_at, total: 6, episodes }, ..Default::default() }
    }

    fn movie(list: Option<ListName>, seen: Option<&str>) -> Known {
        Known { movie: true, progress: Progress { list, last_watched_at: seen.map(noon), ..Default::default() }, ..Default::default() }
    }

    const TODAY: &str = "2026-12-23";

    /// The edit after `change` to what the editor shows of `k`.
    fn edit(k: &Known, change: impl FnOnce(&mut Form)) -> Result<EntryEdit, String> {
        let was = form_of(k, None);
        let mut now = was.clone();
        change(&mut now);
        diff(&was, &now, k, date(TODAY))
    }

    #[test]
    fn a_number_becomes_the_episodes_to_mark() {
        let k = show(2, Some(ListName::Watching));
        assert!(edit(&k, |_| {}).unwrap().is_empty());
        let up = edit(&k, |f| f.progress = "4".into()).unwrap();
        assert_eq!((up.watch, up.unwatch, up.list), (vec![(1, vec![3]), (2, vec![1])], vec![], None));
        let down = edit(&k, |f| f.progress = "".into()).unwrap();
        assert_eq!((down.watch, down.unwatch), (vec![], vec![(1, vec![1, 2])]), "nothing typed is none");
        assert_eq!(edit(&k, |f| f.progress = "6".into()).unwrap_err(), "Only 5 episodes are out.");
        assert!(edit(&k, |f| f.progress = "x".into()).is_err());
    }

    #[test]
    fn episodes_skipped_on_the_way_are_marked_first() {
        let mut k = show(4, Some(ListName::Watching));
        k.progress.episodes[1].watched = false;
        assert_eq!(edit(&k, |f| f.progress = "4".into()).unwrap().watch, vec![(1, vec![2])]);
        assert_eq!(edit(&k, |f| f.progress = "2".into()).unwrap().unwatch, vec![(2, vec![1])]);
    }

    #[test]
    fn scores_are_whole_on_simkl() {
        let k = show(0, None);
        assert_eq!(edit(&k, |f| f.score = 83).unwrap().rating, Some(8));
        let was = Form { score: 80, progress: "0".into(), ..Default::default() };
        let to = |score| diff(&was, &Form { score, ..was.clone() }, &k, date(TODAY)).unwrap().rating;
        assert_eq!((to(82), to(0), to(100)), (None, Some(0), Some(10)));
    }

    #[test]
    fn finishing_today_needs_no_date() {
        let k = show(2, Some(ListName::Watching));
        assert_eq!(k.finish_day(date(TODAY)), Some(date(TODAY)));
        let done = |finished: &str| {
            edit(&k, |f| (f.status, f.progress, f.finished) = (COMPLETED, "5".into(), finished.into())).unwrap()
        };
        let e = done(TODAY);
        assert_eq!((e.list, e.watched_at, e.finished), (Some(ListName::Completed), None, None));
        // Earlier than what was watched so far: that moves along.
        let e = done("2026-11-01");
        assert_eq!(e.watched_at, Some(noon("2026-11-01")));
        assert_eq!(e.finished, Some(Finished { at: noon("2026-11-01"), episodes: vec![(1, vec![2])] }));
    }

    #[test]
    fn a_show_watched_to_the_end_keeps_its_date() {
        let k = show(5, Some(ListName::Hold));
        assert_eq!(k.finish_day(date(TODAY)), Some(date("2026-11-05")));
        let e = edit(&k, |f| (f.status, f.finished) = (COMPLETED, "2026-11-05".into())).unwrap();
        assert_eq!((e.list, e.watched_at, e.finished), (Some(ListName::Completed), None, None));
        let k = show(5, Some(ListName::Completed));
        // Later: only the last one. Earlier: all that came after.
        let on = |d: &str| edit(&k, |f| f.finished = d.into()).map(|e| e.finished.unwrap().episodes);
        assert_eq!(on("2026-12-01").unwrap(), vec![(2, vec![2])]);
        assert_eq!(on("2026-11-03").unwrap(), vec![(2, vec![1, 2])]);
        assert!(on("").is_err() && on("2026-11").is_err());
        // One more, watched today: the old date isn't its.
        let k = show(4, Some(ListName::Completed));
        let e = edit(&k, |f| f.progress = "5".into()).unwrap();
        assert_eq!((e.watch, e.watched_at, e.finished), (vec![(2, vec![2])], None, None));
    }

    #[test]
    fn a_movie_is_dated_itself() {
        let k = movie(None, None);
        let e = edit(&k, |f| (f.status, f.finished) = (COMPLETED, "2026-11-01".into())).unwrap();
        assert_eq!((e.list, e.watched_at, e.finished), (Some(ListName::Completed), Some(noon("2026-11-01")), None));
        let k = movie(Some(ListName::Completed), Some("2026-11-01"));
        let e = edit(&k, |f| f.finished = "".into()).unwrap();
        assert_eq!((e.list, e.finished), (None, Some(Finished { at: NO_DATE.into(), episodes: vec![] })));
        assert!(edit(&k, |_| {}).unwrap().is_empty());
        assert_eq!(day(Some(NO_DATE)), None);
    }

    #[test]
    fn notes_fit_or_say_why() {
        let k = show(0, Some(ListName::Watching));
        let e = edit(&k, |f| f.notes = " Good \n".into()).unwrap();
        assert_eq!((e.note.as_deref(), e.new_note), (Some("Good"), true));
        assert!(edit(&k, |f| f.notes = "é".repeat(140).into()).is_ok());
        assert_eq!(edit(&k, |f| f.notes = "é".repeat(141).into()).unwrap_err(), "Simkl keeps notes of up to 140 characters. This one has 141.");
    }

    #[test]
    fn statuses_go_there_and_back() {
        for s in choices(false) {
            assert_eq!(status_of(list_of(s)), s);
        }
        assert_eq!(list_of(REWATCHING), None);
        assert!(choices(true).iter().all(|s| choices(false).contains(s)));
    }
}
