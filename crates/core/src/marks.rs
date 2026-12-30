//! The parts to skip that someone set for a season themselves: a chapter by
//! its name or place, or a stretch of time. They count before what the server
//! marked and what chapter names say. Besides the four usual ones there can be
//! parts of their own ([`OwnPart`]).

mod here;
mod own;

use std::collections::BTreeMap;

use jellyfin::{Chapter, Item, MediaSegment, SegmentKind};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::skips::Skips;

pub use here::{Edge, PartsHere};
pub use own::{LONGEST_NAME, MAX_OWN, OwnPart, in_a_row};

/// A show's own marks, by series id.
const SHOW_MARKS_KEY_PREFIX: &str = "show-marks.";

/// A shorter part is not worth skipping, and more likely a slip.
pub const SHORTEST: f64 = 3.0;

/// An end this close to the end of the video is the end of the video: the
/// player stops a little before it while a part is being marked.
const END_SLACK: f64 = 2.0;

/// The first or last chapter is that part only if it's shorter than this. In
/// an episode without the part it is the story itself.
const LONGEST_EDGE: f64 = 300.0;

/// The usual parts, in the order they come in an episode.
pub const PARTS: [SegmentKind; 4] = [SegmentKind::Recap, SegmentKind::Intro, SegmentKind::Outro, SegmentKind::Preview];

/// Where one part is in every episode of a season.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// The chapter called this, wherever it starts and however long it is.
    /// `nth`: of several with the same name, counted from 0.
    Chapter {
        name: String,
        #[serde(default)]
        nth: usize,
    },
    /// Whatever they are called, unless too long to be a part.
    FirstChapter,
    LastChapter,
    /// Seconds from the start, or with `from_end` seconds before the end.
    /// `moves`: other episodes have it elsewhere, so only its length counts.
    Time {
        from: f64,
        to: f64,
        #[serde(default)]
        from_end: bool,
        #[serde(default)]
        moves: bool,
        /// Someone closed the question whether it is somewhere else, so it
        /// isn't asked again. Marking the part anew starts over.
        #[serde(default)]
        stays: bool,
    },
}

/// A chapter with the name to show and where it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// `chapters` in order, in a video of `duration` seconds. One without a name
/// goes by its number.
pub fn spans(chapters: &[Chapter], duration: f64) -> Vec<Span> {
    let mut sorted: Vec<&Chapter> = chapters.iter().collect();
    sorted.sort_by_key(|c| c.start_position_ticks);
    let ends = sorted.iter().skip(1).map(|c| c.start_secs()).chain([duration]);
    sorted
        .iter()
        .zip(ends)
        .enumerate()
        .map(|(i, (c, end))| {
            let name = c.name.trim();
            let name = if name.is_empty() { format!("Chapter {}", i + 1) } else { name.to_owned() };
            Span { name, start: c.start_secs(), end: end.max(c.start_secs()) }
        })
        .collect()
}

/// Whether these are what a server makes up for a video without chapters: one
/// every few minutes. They say nothing about its parts.
fn evenly_cut(spans: &[Span]) -> bool {
    let Some((_, [first, rest @ ..])) = spans.split_last() else { return false };
    let length = |s: &Span| s.end - s.start;
    let same = |a: f64, b: f64| (a - b).abs() < 0.5;
    // Two alone prove nothing, unless cut at the usual five minutes.
    let enough = !rest.is_empty() || same(length(first), 300.0);
    enough && rest.iter().all(|s| same(length(s), length(first)))
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl Mark {
    /// Chapter `i` of `spans`.
    pub fn chapter(spans: &[Span], i: usize) -> Option<Mark> {
        let name = spans.get(i)?.name.clone();
        let nth = spans[..i].iter().filter(|s| same_name(&s.name, &name)).count();
        Some(Mark::Chapter { name, nth })
    }

    /// `from` to `to` in a video of `duration` seconds. Credits and previews
    /// count from the end, as an episode's length changes more than theirs, and
    /// so does a part of someone's own in the second half.
    pub fn time(kind: SegmentKind, from: f64, to: f64, duration: f64, moves: bool) -> Option<Mark> {
        // The end of the video may be a little before what its length says.
        let to = if duration > 0.0 && to > duration - END_SLACK { duration } else { to };
        if from.is_nan() || to.is_nan() || from < 0.0 || to - from < SHORTEST {
            return None;
        }
        let late = match kind {
            SegmentKind::Own(_) => from + to > duration,
            _ => matches!(kind, SegmentKind::Outro | SegmentKind::Preview),
        };
        let from_end = late && duration > 0.0;
        let (from, to) = if from_end { (duration - from, duration - to) } else { (from, to) };
        Some(Mark::Time { from, to, from_end, moves, stays: false })
    }

    /// Whether to ask where it is after going back from its skip: someone
    /// marked it by its time, not by a chapter, and hasn't closed the question.
    pub fn is_doubtful(&self) -> bool {
        matches!(self, Mark::Time { stays: false, .. })
    }

    pub fn moves(&self) -> bool {
        matches!(self, Mark::Time { moves: true, .. })
    }

    /// Which chapter of `spans` it is.
    pub fn chapter_in(&self, spans: &[Span]) -> Option<usize> {
        let Mark::Chapter { name, nth } = self else { return None };
        spans.iter().enumerate().filter(|(_, s)| same_name(&s.name, name)).map(|(i, _)| i).nth(*nth)
    }

    /// Where it is in this video; for one that moves, where it was marked.
    /// `None`: this video doesn't have it.
    pub fn find(&self, spans: &[Span], duration: f64) -> Option<(f64, f64)> {
        let (from, to) = match *self {
            Mark::Chapter { .. } => {
                let s = &spans[self.chapter_in(spans)?];
                (s.start, s.end)
            }
            Mark::FirstChapter | Mark::LastChapter => {
                let s = if *self == Mark::FirstChapter { spans.first()? } else { spans.last()? };
                // The only one is the whole video.
                if spans.len() < 2 || s.end - s.start >= LONGEST_EDGE || evenly_cut(spans) {
                    return None;
                }
                (s.start, s.end)
            }
            // A video shorter than that doesn't have it.
            Mark::Time { from, from_end: true, .. } if !(duration > 0.0) || from > duration => return None,
            Mark::Time { from, to, from_end: true, .. } => (duration - from, duration - to),
            Mark::Time { from, to, .. } => (from, to),
        };
        let from = from.max(0.0);
        let to = if duration > 0.0 { to.min(duration) } else { to };
        (to - from >= SHORTEST).then_some((from, to))
    }
}

/// What someone set for one season.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeasonMarks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recap: Option<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intro: Option<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<Mark>,
    /// In the order they were added.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<OwnPart>,
}

/// One part as it was set, to put it back.
#[derive(Debug, Clone, PartialEq)]
pub struct WasSet {
    pub kind: SegmentKind,
    pub mark: Mark,
    /// How it was called: "Recap".
    pub title: String,
    /// All of a part of one's own.
    own: Option<OwnPart>,
}

/// By season number.
pub type ShowMarks = BTreeMap<i32, SeasonMarks>;

impl SeasonMarks {
    pub fn get(&self, kind: SegmentKind) -> Option<&Mark> {
        match kind {
            SegmentKind::Recap => self.recap.as_ref(),
            SegmentKind::Intro => self.intro.as_ref(),
            SegmentKind::Outro => self.credits.as_ref(),
            SegmentKind::Preview => self.preview.as_ref(),
            SegmentKind::Own(id) => self.own_part(id).map(|p| &p.mark),
            _ => None,
        }
    }

    /// Returns what was there. A part of one's own is added with its first
    /// mark, and gone without one.
    pub fn set(&mut self, kind: SegmentKind, mark: Option<Mark>) -> Option<WasSet> {
        let was = self.get(kind).cloned().map(|mark| WasSet { kind, mark, title: self.title(kind), own: self.own_of(kind).cloned() });
        let slot = match kind {
            SegmentKind::Recap => &mut self.recap,
            SegmentKind::Intro => &mut self.intro,
            SegmentKind::Outro => &mut self.credits,
            SegmentKind::Preview => &mut self.preview,
            SegmentKind::Own(id) => {
                self.set_own(id, mark);
                return was;
            }
            _ => return None,
        };
        *slot = mark;
        was
    }

    /// The question whether `kind` is somewhere else was closed: it isn't asked
    /// again for this season, until the part is marked anew.
    pub fn close_question(&mut self, kind: SegmentKind) {
        let mut mark = self.get(kind).cloned();
        if let Some(Mark::Time { stays, .. }) = &mut mark {
            *stays = true;
            self.set(kind, mark);
        }
    }

    /// Those that are set, in the order they are listed.
    pub fn kinds(&self) -> impl Iterator<Item = SegmentKind> {
        let usual = PARTS.into_iter().filter(|&kind| self.get(kind).is_some());
        usual.chain(self.own.iter().map(|p| SegmentKind::Own(p.id)))
    }

    pub fn is_empty(&self) -> bool {
        self.kinds().next().is_none()
    }

    /// `found` with these in the place of what was found of the same kind.
    /// One that this video doesn't have leaves nothing of its kind. One that
    /// moves isn't there either: see [`SeasonMarks::moving`].
    pub fn apply(&self, found: &[MediaSegment], spans: &[Span], duration: f64) -> Vec<MediaSegment> {
        let mut out: Vec<_> = found.iter().filter(|s| self.get(s.kind).is_none()).copied().collect();
        out.extend(self.placed(spans, duration).filter(|(mark, _)| !mark.moves()).map(|(_, s)| s));
        out.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
        out
    }

    /// Those that move, near where they were marked. Their length is what
    /// counts, so a shorter video has them too.
    pub fn moving(&self, duration: f64) -> Vec<MediaSegment> {
        self.kinds()
            .filter_map(|kind| match *self.get(kind)? {
                Mark::Time { from, to, from_end, moves: true, .. } => {
                    let length = (to - from).abs();
                    let marked = if from_end { duration - from } else { from };
                    let start_secs = marked.min(duration - length).max(0.0);
                    Some(MediaSegment { kind, start_secs, end_secs: start_secs + length })
                }
                _ => None,
            })
            .collect()
    }

    fn placed(&self, spans: &[Span], duration: f64) -> impl Iterator<Item = (&Mark, MediaSegment)> {
        self.kinds().filter_map(move |kind| {
            let mark = self.get(kind)?;
            let (start_secs, end_secs) = mark.find(spans, duration)?;
            Some((mark, MediaSegment { kind, start_secs, end_secs }))
        })
    }
}

impl SeasonMarks {
    /// What happens at `kind`: 0 nothing, 1 a button, 2 skipped by itself.
    /// One that moves gets a button.
    /// `skips`: as they apply to the show.
    pub fn mode(&self, skips: Skips, kind: SegmentKind) -> u8 {
        let mode = self.own_of(kind).map_or(skips.mode(kind), |p| p.mode);
        if self.get(kind).is_some_and(Mark::moves) { mode.min(1) } else { mode }
    }

    /// The part that moves around whose button belongs at `position`. The
    /// start of it can't be known, so the button is there all through the
    /// half of the episode the part is in, once. One of someone's own can be
    /// around the middle, so it isn't held to a half. `segments`: the parts that
    /// have a place. `jumped`: the ones that were jumped over, and from where.
    pub fn moving_at(
        &self,
        skips: Skips,
        segments: &[MediaSegment],
        jumped: &[(SegmentKind, f64)],
        duration: f64,
        position: f64,
    ) -> Option<MediaSegment> {
        let away = |s: &MediaSegment| (s.start_secs - position).max(position - s.end_secs).max(0.0);
        self.moving(duration)
            .into_iter()
            .filter(|s| self.mode(skips, s.kind) != 0 && segments.iter().all(|other| other.kind != s.kind))
            .filter(|s| {
                let late = matches!(s.kind, SegmentKind::Outro | SegmentKind::Preview);
                let own = matches!(s.kind, SegmentKind::Own(_));
                duration > 0.0 && (own || late == (position > duration / 2.0))
            })
            // Seeking back to before it was jumped over offers it again.
            .filter(|s| jumped.iter().all(|(kind, from)| *kind != s.kind || position < from - 1.0))
            .min_by(|a, b| away(a).total_cmp(&away(b)))
    }
}

/// Where jumping over a part that moves goes from `position`.
pub fn jump_target(part: &MediaSegment, position: f64, duration: f64) -> f64 {
    let to = position + part.end_secs - part.start_secs;
    if duration > 0.0 { to.min(duration) } else { to }
}

/// What this series has set, by season.
pub fn show_marks(store: &Store, series_id: &str) -> ShowMarks {
    store.get(&format!("{SHOW_MARKS_KEY_PREFIX}{series_id}")).map(Option::unwrap_or_default).unwrap_or_else(|e| {
        log::warn!("couldn't read the parts set for {series_id}: {e}");
        ShowMarks::new()
    })
}

/// What was set for the season of `item`.
pub fn marks_of(store: &Store, series_id: &str, item: &Item) -> SeasonMarks {
    show_marks(store, series_id).remove(&season_key(item.parent_index_number)).unwrap_or_default()
}

/// Changes what is set for a season, and returns what `change` does.
pub fn change_marks<T>(
    store: &Store,
    series_id: &str,
    season: i32,
    change: impl FnOnce(&mut SeasonMarks) -> T,
) -> store::Result<T> {
    let key = format!("{SHOW_MARKS_KEY_PREFIX}{series_id}");
    // Not through `show_marks`: what can't be read mustn't be written over.
    let mut show = store.get::<ShowMarks>(&key)?.unwrap_or_default();
    let done = change(show.entry(season).or_default());
    show.retain(|_, marks| !marks.is_empty());
    if show.is_empty() {
        store.delete(&key)?;
    } else {
        store.set(&key, &show)?;
    }
    Ok(done)
}

/// Sets (or clears) one part of a season. Returns what it was before.
pub fn save_mark(
    store: &Store,
    series_id: &str,
    season: i32,
    kind: SegmentKind,
    mark: Option<Mark>,
) -> store::Result<Option<WasSet>> {
    change_marks(store, series_id, season, |marks| marks.set(kind, mark))
}

/// A part someone set, for the show's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkRow {
    pub season: i32,
    pub kind: SegmentKind,
    /// "Recap, Season 2".
    pub title: String,
    /// "Chapter “Prologue”".
    pub detail: String,
}

pub fn mark_rows(show: &ShowMarks) -> Vec<MarkRow> {
    let rows = show.iter().flat_map(|(&season, marks)| {
        marks.kinds().filter_map(move |kind| {
            let detail = capitalized(&marks.get(kind)?.text());
            Some(MarkRow { season, kind, title: format!("{}, {}", marks.title(kind), season_title(season)), detail })
        })
    });
    rows.collect()
}

fn capitalized(text: &str) -> String {
    let mut rest = text.chars();
    rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect()
}

/// A chapter in a list: "Chapter “Opening”", or only "Chapter 5" when that is
/// its whole name.
pub fn chapter_label(name: &str) -> String {
    if says_chapter(name) { name.to_owned() } else { format!("Chapter “{name}”") }
}

/// The same in a sentence: "chapter “Opening”".
pub fn chapter_words(name: &str) -> String {
    if says_chapter(name) { format!("“{name}”") } else { format!("chapter “{name}”") }
}

fn says_chapter(name: &str) -> bool {
    name.to_lowercase().starts_with("chapter ")
}

/// The times of a mark, as it was made: "0:00 to 1:28".
pub fn time_text(from: f64, to: f64, from_end: bool) -> String {
    match from_end {
        true if to < 1.0 => format!("the last {}", clock(from)),
        true => format!("{} to {} before the end", clock(from), clock(to)),
        false => format!("{} to {}", clock(from), clock(to)),
    }
}

impl Mark {
    /// What it is, to follow "Set by you: ".
    pub fn text(&self) -> String {
        match self {
            Mark::Chapter { name, .. } => chapter_words(name),
            Mark::FirstChapter => "always the first chapter".into(),
            Mark::LastChapter => "always the last chapter".into(),
            Mark::Time { from, to, moves: true, .. } => format!("{} long, moves around", clock((to - from).abs())),
            Mark::Time { from, to, from_end, .. } => time_text(*from, *to, *from_end),
        }
    }
}

/// A usual part in a sentence: "recap".
fn part_word(kind: SegmentKind) -> &'static str {
    match kind {
        SegmentKind::Recap => "recap",
        SegmentKind::Outro => "credits",
        SegmentKind::Preview => "preview",
        _ => "intro",
    }
}

/// The key of a season in [`ShowMarks`]; an episode may not say its season.
pub fn season_key(number: Option<i32>) -> i32 {
    number.unwrap_or(-1)
}

/// A [`season_key`] in a list: "Season 2".
pub fn season_title(key: i32) -> String {
    match key {
        ..0 => "No season".into(),
        0 => "Specials".into(),
        n => format!("Season {n}"),
    }
}

/// A [`season_key`] in a sentence: "Recap saved for Season 2".
pub fn season_phrase(key: i32) -> String {
    match key {
        ..0 => "this series".into(),
        0 => "the specials".into(),
        n => format!("Season {n}"),
    }
}

/// 0:00, 12:34 or 1:02:03.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SegmentKind::{Intro, Outro, Preview, Recap};

    fn chapters(list: &[(f64, &str)]) -> Vec<Chapter> {
        list.iter().map(|(at, name)| Chapter::new(*at, name)).collect()
    }

    fn seg(kind: SegmentKind, start_secs: f64, end_secs: f64) -> MediaSegment {
        MediaSegment { kind, start_secs, end_secs }
    }

    #[test]
    fn a_chapter_is_found_by_name_wherever_it_is() {
        let here = spans(&chapters(&[(0.0, "Prologue"), (88.0, "Part A"), (700.0, "Part B")]), 1400.0);
        let mark = Mark::chapter(&here, 0).unwrap();
        assert_eq!(mark, Mark::Chapter { name: "Prologue".into(), nth: 0 });
        assert_eq!(mark.find(&here, 1400.0), Some((0.0, 88.0)));
        // Later and longer in the next one, in another spelling and order.
        let next = spans(&chapters(&[(160.0, "Part A"), (40.0, " PROLOGUE "), (0.0, "Cold open")]), 1400.0);
        assert_eq!(mark.find(&next, 1400.0), Some((40.0, 160.0)));
        // Not there, or too short to skip.
        assert_eq!(mark.find(&spans(&chapters(&[(0.0, "Part A")]), 1400.0), 1400.0), None);
        assert_eq!(mark.find(&spans(&chapters(&[(0.0, "Prologue"), (2.0, "Part A")]), 1400.0), 1400.0), None);
        assert_eq!(Mark::chapter(&here, 3), None);
    }

    #[test]
    fn the_first_and_last_chapter_whatever_they_are_called() {
        let here = spans(&chapters(&[(0.0, "Prologue"), (88.0, "Part A"), (1310.0, "Preview")]), 1400.0);
        assert_eq!(Mark::FirstChapter.find(&here, 1400.0), Some((0.0, 88.0)));
        assert_eq!(Mark::LastChapter.find(&here, 1400.0), Some((1310.0, 1400.0)));
        // Longer than any such part, so it is the story.
        let story = spans(&chapters(&[(0.0, "Part A"), (700.0, "Part B")]), 1400.0);
        assert_eq!([Mark::FirstChapter, Mark::LastChapter].map(|m| m.find(&story, 1400.0)), [None, None]);
        // Right at the limit.
        let long = spans(&chapters(&[(0.0, "1"), (299.0, "2"), (1100.0, "3")]), 1400.0);
        assert_eq!(Mark::FirstChapter.find(&long, 1400.0), Some((0.0, 299.0)));
        assert_eq!(Mark::LastChapter.find(&long, 1400.0), None);
        // Made up by the server, one every so often.
        for step in [120.0, 300.0] {
            let marks: Vec<Chapter> = (0..).map(|i| f64::from(i) * step).take_while(|at| *at < 1420.0).map(|at| Chapter::new(at, "")).collect();
            let made_up = spans(&marks, 1420.0);
            assert_eq!([Mark::FirstChapter, Mark::LastChapter].map(|m| m.find(&made_up, 1420.0)), [None, None]);
        }
        let short = spans(&chapters(&[(0.0, ""), (300.0, "")]), 420.0);
        assert_eq!(Mark::LastChapter.find(&short, 420.0), None);
        // Two of any other length are chapters.
        let two = spans(&chapters(&[(0.0, "Story"), (700.0, "Credits")]), 760.0);
        assert_eq!(Mark::LastChapter.find(&two, 760.0), Some((700.0, 760.0)));
        // The only chapter is the whole video, and one may have none.
        let only = spans(&chapters(&[(0.0, "1")]), 200.0);
        assert_eq!([Mark::FirstChapter, Mark::LastChapter].map(|m| m.find(&only, 200.0)), [None, None]);
        assert_eq!(Mark::FirstChapter.find(&[], 1400.0), None);
        // Without a length the last one has no end.
        assert_eq!(Mark::LastChapter.find(&spans(&chapters(&[(0.0, "1"), (90.0, "2")]), 0.0), 0.0), None);
    }

    #[test]
    fn chapters_with_the_same_name_or_none() {
        let same = spans(&chapters(&[(0.0, "Part"), (100.0, "part"), (200.0, "Part")]), 300.0);
        let second = Mark::chapter(&same, 1).unwrap();
        assert_eq!(second.chapter_in(&same), Some(1));
        // An episode with one of them has no second.
        assert_eq!(second.find(&same[..1], 300.0), None);
        let unnamed = spans(&chapters(&[(0.0, ""), (90.0, " "), (200.0, "End")]), 300.0);
        assert_eq!(unnamed.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Chapter 1", "Chapter 2", "End"]);
        assert_eq!(Mark::chapter(&unnamed, 1).unwrap().find(&unnamed, 300.0), Some((90.0, 200.0)));
        // Without a length the last one has no end.
        assert_eq!(spans(&chapters(&[(90.0, "A")]), 0.0)[0].end, 90.0);
        assert!(spans(&[], 300.0).is_empty());
    }

    #[test]
    fn times_count_from_the_end_that_moves_least() {
        let recap = Mark::time(Recap, 0.0, 88.0, 1400.0, false).unwrap();
        assert_eq!(recap.find(&[], 1500.0), Some((0.0, 88.0)));
        assert_eq!(recap.find(&[], 0.0), Some((0.0, 88.0)));
        // The credits a hundred seconds later in an episode that much longer.
        let credits = Mark::time(Outro, 1270.0, 1360.0, 1400.0, false).unwrap();
        assert_eq!(credits.find(&[], 1500.0), Some((1370.0, 1460.0)));
        assert_eq!(credits.find(&[], 0.0), None);
        // To the very end stays to the very end.
        let preview = Mark::time(Preview, 1370.0, 1399.4, 1400.0, false).unwrap();
        assert_eq!(preview.find(&[], 1500.0), Some((1470.0, 1500.0)));
        // A video shorter than where the part was.
        assert_eq!(credits.find(&[], 60.0), None);
        assert_eq!(Mark::time(Intro, 60.0, 150.0, 1400.0, false).unwrap().find(&[], 100.0), Some((60.0, 100.0)));
        assert_eq!(Mark::time(Intro, 98.0, 150.0, 1400.0, false).unwrap().find(&[], 100.0), None);
    }

    #[test]
    fn times_that_make_no_part() {
        assert_eq!(Mark::time(Intro, 10.0, 12.9, 1400.0, false), None);
        assert_eq!(Mark::time(Intro, 90.0, 10.0, 1400.0, false), None);
        assert_eq!(Mark::time(Intro, -5.0, 10.0, 1400.0, false), None);
        assert_eq!(Mark::time(Intro, f64::NAN, 10.0, 1400.0, false), None);
        assert_eq!(Mark::time(Intro, 0.0, f64::NAN, 1400.0, false), None);
        assert!(Mark::time(Intro, 10.0, 13.0, 1400.0, false).is_some());
        // Unknown length: from the start, whatever it is.
        assert_eq!(
            Mark::time(Outro, 10.0, 20.0, 0.0, false),
            Some(Mark::Time { from: 10.0, to: 20.0, from_end: false, moves: false, stays: false })
        );
    }

    #[test]
    fn a_closed_question_stays_closed_until_the_part_is_marked_again() {
        let mark = || Mark::time(Intro, 60.0, 150.0, 1400.0, false);
        let asks = |marks: &SeasonMarks, kind| marks.get(kind).is_some_and(Mark::is_doubtful);
        let store = Store::open_in_memory().unwrap();
        for season in [1, 2] {
            save_mark(&store, "show", season, Intro, mark()).unwrap();
        }
        save_mark(&store, "show", 1, Recap, Mark::time(Recap, 0.0, 50.0, 1400.0, false)).unwrap();
        change_marks(&store, "show", 1, |marks| marks.close_question(Intro)).unwrap();
        let show = show_marks(&store, "show");
        assert_eq!([(1, Intro), (1, Recap), (2, Intro)].map(|(n, kind)| asks(&show[&n], kind)), [false, true, true]);
        // It is skipped as before.
        assert_eq!(show[&1].apply(&[], &[], 1400.0), [seg(Recap, 0.0, 50.0), seg(Intro, 60.0, 150.0)]);
        // At the same place too.
        save_mark(&store, "show", 1, Intro, mark()).unwrap();
        assert!(asks(&show_marks(&store, "show")[&1], Intro));
        // From before there was such an answer.
        let old: Mark = serde_json::from_str(r#"{"time":{"from":60.0,"to":150.0}}"#).unwrap();
        assert!(old.is_doubtful());
        // Nothing to close for a chapter, or a part that isn't set.
        let mut marks = SeasonMarks { recap: Some(Mark::FirstChapter), ..SeasonMarks::default() };
        let before = marks.clone();
        marks.close_question(Recap);
        marks.close_question(Intro);
        assert_eq!(marks, before);
    }

    #[test]
    fn own_marks_replace_what_was_found() {
        let found = [seg(Intro, 90.0, 180.0), seg(Outro, 1300.0, 1390.0)];
        let episode = spans(&chapters(&[(0.0, "Prologue"), (88.0, "Part A")]), 1400.0);
        let mut marks = SeasonMarks::default();
        assert!(marks.is_empty());
        assert_eq!(marks.apply(&found, &episode, 1400.0), found);
        marks.set(Recap, Mark::chapter(&episode, 0));
        marks.set(Intro, Mark::time(Intro, 100.0, 190.0, 1400.0, false));
        let all = marks.apply(&found, &episode, 1400.0);
        assert_eq!(all, [seg(Recap, 0.0, 88.0), seg(Intro, 100.0, 190.0), seg(Outro, 1300.0, 1390.0)]);
        // An episode without that chapter: no recap, not even one that was found.
        let found = [seg(Recap, 5.0, 60.0)];
        assert_eq!(marks.apply(&found, &[], 1400.0), [seg(Intro, 100.0, 190.0)]);
        assert_eq!(marks.set(Intro, None).map(|was| was.mark), Mark::time(Intro, 100.0, 190.0, 1400.0, false));
        assert_eq!(marks.set(SegmentKind::Commercial, Some(Mark::Chapter { name: "Ad".into(), nth: 0 })), None);
    }

    #[test]
    fn a_part_that_moves_has_no_spot() {
        let mut marks = SeasonMarks::default();
        marks.set(Intro, Mark::time(Intro, 60.0, 150.0, 1400.0, true));
        let found = [seg(Intro, 90.0, 180.0)];
        assert_eq!(marks.apply(&found, &[], 1400.0), []);
        assert_eq!(marks.moving(1400.0), [seg(Intro, 60.0, 150.0)]);
        marks.set(Intro, Mark::time(Intro, 60.0, 150.0, 1400.0, false));
        assert_eq!(marks.moving(1400.0), []);
    }

    #[test]
    fn saved_and_read_again() {
        let mut show = ShowMarks::new();
        let season = show.entry(2).or_default();
        season.set(Recap, Some(Mark::Chapter { name: "Prologue".into(), nth: 1 }));
        season.set(Outro, Mark::time(Outro, 1270.0, 1360.0, 1400.0, true));
        season.set(Intro, Some(Mark::FirstChapter));
        season.set(SegmentKind::Own(0), Some(Mark::LastChapter));
        let json = serde_json::to_string(&show).unwrap();
        assert_eq!(serde_json::from_str::<ShowMarks>(&json).unwrap(), show);
        // Fields that a later version adds are passed over.
        let later = r#"{"2":{"recap":{"chapter":{"name":"Prologue","new":1}},"other":3}}"#;
        let read: ShowMarks = serde_json::from_str(later).unwrap();
        assert_eq!(read[&2].recap, Some(Mark::Chapter { name: "Prologue".into(), nth: 0 }));
    }

    #[test]
    fn wording() {
        let text = |kind, from, to, moves| Mark::time(kind, from, to, 1400.0, moves).unwrap().text();
        assert_eq!(text(Recap, 0.0, 88.0, false), "0:00 to 1:28");
        assert_eq!(text(Outro, 1270.0, 1360.0, false), "2:10 to 0:40 before the end");
        assert_eq!(text(Preview, 1370.0, 1400.0, false), "the last 0:30");
        assert_eq!(text(Outro, 1270.0, 1360.0, true), "1:30 long, moves around");
        assert_eq!(Mark::Chapter { name: "Prologue".into(), nth: 0 }.text(), "chapter “Prologue”");
        assert_eq!(["Opening", "Chapter 5"].map(chapter_label), ["Chapter “Opening”", "Chapter 5"]);
        assert_eq!(chapter_words("Chapter 5"), "“Chapter 5”");
        assert_eq!([-1, 0, 2].map(season_title), ["No season", "Specials", "Season 2"]);
        assert_eq!([-1, 0, 2].map(season_phrase), ["this series", "the specials", "Season 2"]);
        assert_eq!([-1.0, 88.9, 3723.0].map(clock), ["0:00", "1:28", "1:02:03"]);
    }

    #[test]
    fn marks_are_kept_per_season_and_show() {
        let store = Store::open_in_memory().unwrap();
        let recap = Mark::Chapter { name: "Prologue".into(), nth: 0 };
        let intro = Mark::time(Intro, 60.0, 150.0, 1400.0, false).unwrap();
        assert_eq!(save_mark(&store, "show", 2, Recap, Some(recap.clone())).unwrap(), None);
        save_mark(&store, "show", 1, Intro, Some(intro.clone())).unwrap();
        let item = |season| Item { parent_index_number: season, ..Item::default() };
        assert_eq!(marks_of(&store, "show", &item(Some(2))).recap, Some(recap.clone()));
        assert_eq!(marks_of(&store, "show", &item(Some(1))).recap, None);
        assert_eq!(marks_of(&store, "show", &item(None)), SeasonMarks::default());
        assert_eq!(marks_of(&store, "other", &item(Some(2))), SeasonMarks::default());
        // For the show's page, by season.
        let rows = |store: &Store| {
            mark_rows(&show_marks(store, "show")).iter().map(|r| format!("{} | {}", r.title, r.detail)).collect::<Vec<_>>()
        };
        assert_eq!(rows(&store), ["Intro, Season 1 | 1:00 to 2:30", "Recap, Season 2 | Chapter “Prologue”"]);
        // Removing the last one leaves nothing behind, and says what it was.
        let removed = |season, kind| save_mark(&store, "show", season, kind, None).unwrap().map(|was| was.mark);
        assert_eq!(removed(2, Recap), Some(recap));
        assert_eq!(removed(1, Intro), Some(intro));
        assert_eq!(store.get::<ShowMarks>("show-marks.show").unwrap(), None);
        // What can't be read isn't written over.
        store.set("show-marks.show", &"from a later version").unwrap();
        assert!(show_marks(&store, "show").is_empty());
        assert!(save_mark(&store, "show", 1, Intro, None).is_err());
    }
}
