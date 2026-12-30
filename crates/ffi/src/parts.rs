//! The parts to skip: where they are in the video that plays, and setting
//! them oneself. The rules and most words are in [`kuragari_core::marks`].

use std::sync::{Arc, Mutex};

use jellyfin::{Chapter, MediaSegment, SegmentKind};
use kuragari_core::marks::{self, LONGEST_NAME, Mark, PartsHere, SHORTEST, SeasonMarks, Span, WasSet};
use kuragari_core::skips::{Skips, save_show_skips, show_skips};

use crate::{Error, Inner, Kuragari, Playback, Result, Segment, SkipMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PartKind {
    Recap,
    Intro,
    Credits,
    Preview,
    /// One that the user added, by its number in the season.
    Own { id: u8 },
}

impl From<PartKind> for SegmentKind {
    fn from(kind: PartKind) -> Self {
        match kind {
            PartKind::Recap => Self::Recap,
            PartKind::Intro => Self::Intro,
            PartKind::Credits => Self::Outro,
            PartKind::Preview => Self::Preview,
            PartKind::Own { id } => Self::Own(id),
        }
    }
}

impl PartKind {
    pub(crate) fn of(kind: SegmentKind) -> Self {
        match kind {
            SegmentKind::Recap => Self::Recap,
            SegmentKind::Outro => Self::Credits,
            SegmentKind::Preview => Self::Preview,
            SegmentKind::Own(id) => Self::Own { id },
            _ => Self::Intro,
        }
    }

    /// Its number in [`ShowSkips::choose`](kuragari_core::skips::ShowSkips::choose).
    /// `None`: one of the user's own, which has its choice with it.
    fn number(self) -> Option<i32> {
        match self {
            Self::Intro => Some(0),
            Self::Recap => Some(1),
            Self::Credits => Some(2),
            Self::Preview => Some(3),
            Self::Own { .. } => None,
        }
    }
}

/// The parts of the season that plays, for the list of them.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Parts {
    /// What is set counts for "Season 2".
    pub scope: String,
    /// "2 of 4 found".
    pub summary: String,
    /// In the order they come, then the user's own.
    pub parts: Vec<Part>,
    /// What one more of the user's own would be. It is there once it has a
    /// place. `None`: there are enough.
    pub next: Option<PartKind>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Part {
    pub kind: PartKind,
    /// "Recap".
    pub title: String,
    /// "Found: chapter “Opening”".
    pub note: String,
    /// The user set it.
    pub own: bool,
    pub mode: SkipMode,
}

/// Where a part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PartPlace {
    /// As the server or a chapter's name has it.
    Automatic,
    /// Whatever they are called: see [`PartPage::edges`].
    FirstChapter,
    LastChapter,
    /// A chapter of this video.
    Chapter { index: u32 },
    /// Marked by its start and end.
    Time,
    /// A chapter that this video doesn't have.
    NotHere,
    /// Nowhere yet: one of the user's own that isn't there so far.
    Nowhere,
}

/// One part, for the page where it is set.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartPage {
    /// "Recap", or "New part".
    pub title: String,
    /// "the recap", to follow "Mark".
    pub phrase: String,
    /// What the user called one of their own. Empty: it goes by its place.
    pub name: String,
    pub place: PartPlace,
    /// It would be found automatically.
    pub found: bool,
    /// The server hasn't said yet.
    pub looking: bool,
    /// "Always the first chapter" and "Always the last chapter", where they fit.
    pub edges: Vec<PartEdge>,
    pub chapters: Vec<PartChapter>,
    /// "0:00 to 1:28", if it was marked.
    pub time: String,
    pub help: String,
    /// The show's own choice. `None`: as in Settings, or for one of the
    /// user's own that it isn't there yet.
    pub mode: Option<SkipMode>,
    /// What marking it starts from, in seconds, where that is known.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// It was marked as one that moves around.
    pub moves: bool,
    /// The length of the video in seconds.
    pub length: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartEdge {
    /// The last chapter, not the first.
    pub last: bool,
    pub label: String,
    /// "0:00 to 1:28", or that this video doesn't have it.
    pub times: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartChapter {
    /// "Chapter “Opening”".
    pub label: String,
    /// "0:00 to 1:28".
    pub times: String,
    pub start: f64,
}

/// A part that someone set, for the show's page.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SetPart {
    pub season: i32,
    pub kind: PartKind,
    /// "Recap, Season 2".
    pub title: String,
    /// "Chapter “Prologue”".
    pub detail: String,
}

/// A part that was removed, to put it back.
#[derive(uniffi::Object)]
pub struct RemovedPart {
    inner: Arc<Inner>,
    series_id: String,
    season: i32,
    title: String,
    was: Mutex<Option<WasSet>>,
}

#[uniffi::export]
impl RemovedPart {
    /// "Recap removed for Season 2".
    pub fn message(&self) -> String {
        format!("{} removed for {}", self.title, marks::season_phrase(self.season))
    }

    pub fn undo(&self) -> Result<()> {
        let Some(was) = self.was.lock().unwrap_or_else(|e| e.into_inner()).take() else { return Ok(()) };
        self.inner.change_parts(&self.series_id, self.season, |marks| marks.put_back(was))
    }
}

/// The shortest part that can be marked, in seconds.
#[uniffi::export]
pub fn shortest_part() -> f64 {
    SHORTEST
}

/// The most characters a part's name keeps.
#[uniffi::export]
pub fn longest_part_name() -> u32 {
    LONGEST_NAME as u32
}

#[uniffi::export]
impl Kuragari {
    /// The parts someone set for a show, by season.
    pub fn set_parts(&self, series_id: String) -> Vec<SetPart> {
        let rows = marks::mark_rows(&marks::show_marks(&self.inner.store, &series_id));
        rows.into_iter().map(|r| SetPart { season: r.season, kind: PartKind::of(r.kind), title: r.title, detail: r.detail }).collect()
    }

    /// Has one found automatically again. `None`: it was already.
    pub fn remove_part(&self, series_id: String, season: i32, kind: PartKind) -> Result<Option<Arc<RemovedPart>>> {
        self.inner.remove_part(&series_id, season, kind)
    }
}

impl Inner {
    fn remove_part(self: &Arc<Self>, series_id: &str, season: i32, kind: PartKind) -> Result<Option<Arc<RemovedPart>>> {
        let was = self.change_parts(series_id, season, |marks| marks.set(kind.into(), None))?;
        let removed = |was: WasSet| RemovedPart {
            inner: self.clone(),
            series_id: series_id.to_owned(),
            season,
            title: was.title.clone(),
            was: Mutex::new(Some(was)),
        };
        Ok(was.map(|was| Arc::new(removed(was))))
    }

    fn change_parts<T>(&self, series_id: &str, season: i32, change: impl FnOnce(&mut SeasonMarks) -> T) -> Result<T> {
        marks::change_marks(&self.store, series_id, season, change).map_err(not_saved)
    }
}

fn not_saved(e: store::Error) -> Error {
    Error::failed(format!("Couldn't save that: {e}"))
}

/// Where the parts of a playback are.
#[derive(Default)]
pub(crate) struct Placed {
    /// What the server marked, `None` until it has said.
    marked: Option<Vec<MediaSegment>>,
    chapters: Vec<Chapter>,
    length: f64,
    /// All of them, also those that aren't skipped.
    segments: Vec<MediaSegment>,
    own: SeasonMarks,
    skips: Option<Skips>,
    /// The parts that move which were jumped over, and from where.
    jumped: Vec<(SegmentKind, f64)>,
}

impl Placed {
    pub(crate) fn new(marked: Vec<MediaSegment>, chapters: Vec<Chapter>, length: f64) -> Self {
        Self { marked: Some(marked), chapters, length, ..Self::default() }
    }

    /// `None` until the server has said where they are.
    pub(crate) fn known(&self) -> Option<&[MediaSegment]> {
        self.marked.is_some().then_some(&self.segments)
    }

    fn spans(&self) -> Vec<Span> {
        marks::spans(&self.chapters, self.length)
    }

    fn found(&self, by_chapters: bool) -> Vec<MediaSegment> {
        let named: &[_] = if by_chapters { &self.chapters } else { &[] };
        jellyfin::fill_segments(self.marked.as_deref().unwrap_or_default(), named, self.length)
    }

    fn moving_at(&self, position: f64) -> Option<MediaSegment> {
        self.own.moving_at(self.skips?, &self.segments, &self.jumped, self.length, position)
    }
}

#[uniffi::export]
impl Playback {
    /// `None` for a film: only a season has parts to set.
    pub fn parts(&self) -> Option<Parts> {
        self.series()?;
        Some(self.with_here(|here, skips| Parts {
            scope: marks::season_phrase(here.season),
            summary: here.summary(),
            parts: here
                .own
                .listed()
                .map(|kind| Part {
                    kind: PartKind::of(kind),
                    title: here.own.title(kind),
                    note: here.note(kind),
                    own: here.own.get(kind).is_some(),
                    mode: SkipMode::from_number(here.own.mode(skips, kind)),
                })
                .collect(),
            next: here.own.next_own().map(PartKind::of),
        }))
    }

    pub fn part(&self, kind: PartKind) -> PartPage {
        let mode = self.series().map(|id| show_skips(&self.inner.store, id).own_mode(kind.into()));
        let kind = kind.into();
        self.with_here(|here, _| {
            let own = here.own.own_of(kind);
            let mark = here.own.get(kind);
            let time = mark.filter(|m| matches!(m, Mark::Time { .. }));
            let (start, end) = here.mark_from(kind);
            let place = match mark {
                None if matches!(kind, SegmentKind::Own(_)) => PartPlace::Nowhere,
                None => PartPlace::Automatic,
                Some(Mark::FirstChapter) => PartPlace::FirstChapter,
                Some(Mark::LastChapter) => PartPlace::LastChapter,
                Some(Mark::Time { .. }) => PartPlace::Time,
                Some(mark) => mark.chapter_in(here.spans).map_or(PartPlace::NotHere, |i| PartPlace::Chapter { index: i as u32 }),
            };
            let chapter = |c: &Span| PartChapter {
                label: marks::chapter_label(&c.name),
                times: format!("{} to {}", marks::clock(c.start), marks::clock(c.end)),
                start: c.start,
            };
            let edge = |e: marks::Edge| PartEdge { last: e.mark == Mark::LastChapter, label: e.label.into(), times: e.detail };
            PartPage {
                title: here.own.title(kind),
                phrase: here.own.phrase(kind),
                name: own.map(|p| p.name.clone()).unwrap_or_default(),
                place,
                found: here.is_found(kind),
                looking: here.looking,
                edges: here.edges(kind).into_iter().map(edge).collect(),
                chapters: here.spans.iter().map(chapter).collect(),
                time: time.map(Mark::text).unwrap_or_default(),
                help: here.help(kind),
                mode: match kind {
                    SegmentKind::Own(_) => own.map(|p| SkipMode::from_number(p.mode)),
                    _ => mode.and_then(|m| u8::try_from(m).ok()).map(SkipMode::from_number),
                },
                start,
                end,
                moves: mark.is_some_and(Mark::moves),
                length: here.duration,
            }
        })
    }

    /// Has the season's `kind` found automatically again. This and the other
    /// changes return what is skipped in this video from now on.
    pub fn find_part(&self, kind: PartKind) -> Result<Vec<Segment>> {
        self.set_part(kind, None)
    }

    /// Chapter `index` of [`PartPage::chapters`] is the season's `kind`.
    pub fn use_chapter(&self, kind: PartKind, index: u32) -> Result<Vec<Segment>> {
        let mark = Mark::chapter(&self.state().placed.spans(), index as usize);
        self.set_part(kind, Some(mark.ok_or_else(|| Error::failed("This video doesn't have that chapter."))?))
    }

    /// Takes one of the user's own parts away. Ask for
    /// [`skipped_parts`](Self::skipped_parts) afterwards, and after its undo.
    pub fn remove_part(&self, kind: PartKind) -> Result<Option<Arc<RemovedPart>>> {
        let Some(series) = self.series() else { return Ok(None) };
        self.inner.remove_part(series, self.season(), kind)
    }

    /// What is skipped in this video, as the parts are set now.
    pub fn skipped_parts(&self) -> Vec<Segment> {
        self.settle(&mut self.state().placed)
    }

    /// The first or last chapter is the season's `kind`, whatever it's called.
    pub fn use_edge(&self, kind: PartKind, last: bool) -> Result<Vec<Segment>> {
        self.set_part(kind, Some(if last { Mark::LastChapter } else { Mark::FirstChapter }))
    }

    /// Calls one of the user's own parts something else. Empty: by its place.
    /// Nothing happens to one that has no place yet.
    pub fn rename_part(&self, kind: PartKind, name: String) -> Result<Vec<Segment>> {
        self.change_own(|marks| marks.rename(kind.into(), &name))
    }

    /// The season's `kind` is from `start` to `end`, or with `moves` as long
    /// as that but elsewhere in each episode.
    pub fn mark_part(&self, kind: PartKind, start: f64, end: f64, moves: bool) -> Result<Vec<Segment>> {
        let length = self.known_length(&self.state().placed);
        let mark = Mark::time(kind.into(), start, end, length, moves);
        let short = || Error::failed(format!("The end has to be at least {SHORTEST} seconds after the start."));
        self.set_part(kind, Some(mark.ok_or_else(short)?))
    }

    /// The part that was marked by its time is elsewhere in other episodes.
    pub fn part_moves(&self, kind: PartKind) -> Result<Vec<Segment>> {
        let mut mark = self.own_marks().get(kind.into()).cloned();
        if let Some(Mark::Time { moves, .. }) = &mut mark {
            *moves = true;
        }
        self.set_part(kind, mark)
    }

    /// The question whether the part is somewhere else was closed, so it isn't
    /// asked again until the part is marked anew. Nothing is skipped otherwise.
    pub fn close_question(&self, kind: PartKind) -> Result<()> {
        let Some(series) = self.series() else { return Ok(()) };
        self.inner.change_parts(series, self.season(), |marks| marks.close_question(kind.into()))?;
        self.state().placed.own = self.own_marks();
        Ok(())
    }

    /// The times of a part that was marked: "0:00 to 1:28".
    pub fn part_times(&self, kind: PartKind) -> String {
        match self.own_marks().get(kind.into()) {
            Some(Mark::Time { from, to, from_end, .. }) => marks::time_text(*from, *to, *from_end),
            _ => String::new(),
        }
    }

    /// The show's own choice for `kind`. `None`: as in Settings.
    pub fn set_part_mode(&self, kind: PartKind, mode: Option<SkipMode>) -> Result<Vec<Segment>> {
        let Some(number) = kind.number() else {
            let Some(mode) = mode else { return Err(Error::failed("Pick what to do at this part.")) };
            return self.change_own(|marks| marks.set_mode(kind.into(), mode.number()));
        };
        if let Some(series) = self.series() {
            let mut own = show_skips(&self.inner.store, series);
            own.choose(number, mode.map_or(-1, |m| m.number().into()));
            save_show_skips(&self.inner.store, series, own).map_err(not_saved)?;
        }
        Ok(self.settle(&mut self.state().placed))
    }

    /// The button for a part that moves, if one may be at `position`:
    /// "Skip intro · 1:30 ahead".
    pub fn part_ahead(&self, position: f64) -> Option<String> {
        let state = self.state();
        let part = state.placed.moving_at(position)?;
        let label = state.placed.own.skip_label(&[part.kind]);
        Some(format!("{label} · {} ahead", marks::clock(part.end_secs - part.start_secs)))
    }

    /// Jumps over that part: a segment from `position` to where it goes.
    pub fn jump_ahead(&self, position: f64) -> Option<Segment> {
        let mut state = self.state();
        let placed = &mut state.placed;
        let part = placed.moving_at(position)?;
        placed.jumped.retain(|(kind, _)| *kind != part.kind);
        placed.jumped.push((part.kind, position));
        let end_secs = marks::jump_target(&part, position, placed.length);
        // Where it is isn't known, so there is nothing to ask about.
        Some(Segment { timed: false, ..placed.shown(&MediaSegment { start_secs: position, end_secs, ..part }, false) })
    }

    /// Playback went back to `position`: a jump from after it may have been
    /// too early, so its button comes back.
    pub fn went_back(&self, position: f64) {
        self.state().placed.jumped.retain(|(_, from)| *from < position);
    }
}

impl Placed {
    fn shown(&self, s: &MediaSegment, automatic: bool) -> Segment {
        Segment {
            kind: PartKind::of(s.kind),
            label: self.own.skip_label(&[s.kind]),
            name: self.own.word(s.kind),
            watch: self.own.watch_label(s.kind),
            start: s.start_secs,
            end: s.end_secs,
            automatic,
            timed: self.own.get(s.kind).is_some_and(Mark::is_doubtful),
        }
    }
}

impl Playback {
    fn series(&self) -> Option<&str> {
        self.item.series_id.as_deref().filter(|id| !id.is_empty())
    }

    fn season(&self) -> i32 {
        marks::season_key(self.item.parent_index_number)
    }

    /// Also before the server has said where the parts are.
    fn known_length(&self, placed: &Placed) -> f64 {
        if placed.length > 0.0 { placed.length } else { self.length(0.0) }
    }

    fn own_marks(&self) -> SeasonMarks {
        self.series().map(|id| marks::marks_of(&self.inner.store, id, &self.item)).unwrap_or_default()
    }

    /// What Settings and the show's own choices say.
    fn skips(&self) -> Skips {
        let own = self.series().map(|id| show_skips(&self.inner.store, id)).unwrap_or_default();
        own.over(self.inner.player_settings().skips())
    }

    fn with_here<T>(&self, f: impl FnOnce(PartsHere<'_>, Skips) -> T) -> T {
        let state = self.state();
        let placed = &state.placed;
        let own = self.own_marks();
        let (found, spans) = (placed.found(self.inner.player_settings().skip_by_chapters), placed.spans());
        let here = PartsHere {
            own: &own,
            season: self.season(),
            marked: placed.marked.as_deref().unwrap_or_default(),
            found: &found,
            spans: &spans,
            duration: self.known_length(placed),
            looking: placed.marked.is_none(),
        };
        f(here, self.skips())
    }

    /// One that was left alone gets a button, or setting it would do nothing.
    fn set_part(&self, kind: PartKind, mark: Option<Mark>) -> Result<Vec<Segment>> {
        let Some(series) = self.series() else { return Err(Error::failed("Only a series has parts to set.")) };
        let turn_on = mark.is_some() && self.own_marks().mode(self.skips(), kind.into()) == 0;
        self.inner.change_parts(series, self.season(), |marks| marks.set(kind.into(), mark))?;
        let mut state = self.state();
        state.placed.jumped.retain(|(jumped, _)| *jumped != kind.into());
        if turn_on {
            drop(state);
            return self.set_part_mode(kind, Some(SkipMode::Button));
        }
        Ok(self.settle(&mut state.placed))
    }

    /// Changes a part of the user's own without moving it.
    fn change_own(&self, change: impl FnOnce(&mut SeasonMarks)) -> Result<Vec<Segment>> {
        let Some(series) = self.series() else { return Err(Error::failed("Only a series has parts to set.")) };
        self.inner.change_parts(series, self.season(), change)?;
        Ok(self.settle(&mut self.state().placed))
    }

    /// Works out where the parts are, and which of them are skipped.
    pub(crate) fn settle(&self, placed: &mut Placed) -> Vec<Segment> {
        let skips = self.skips();
        placed.own = self.own_marks();
        placed.skips = Some(skips);
        let found = placed.found(self.inner.player_settings().skip_by_chapters);
        placed.segments = placed.own.apply(&found, &placed.spans(), placed.length);
        let mode = |s: &MediaSegment| placed.own.mode(skips, s.kind);
        placed.segments.iter().filter(|s| mode(s) != 0).map(|s| placed.shown(s, mode(s) == 2)).collect()
    }
}
