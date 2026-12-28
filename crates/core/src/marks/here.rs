//! The words for the parts of the episode that plays, on the pages where they
//! are set.

use jellyfin::{MediaSegment, SegmentKind};

use super::{Mark, PARTS, SeasonMarks, Span, chapter_words, clock, season_phrase};

/// What is known of the parts of the episode that plays.
#[derive(Debug, Clone, Copy)]
pub struct PartsHere<'a> {
    pub own: &'a SeasonMarks,
    /// A [`super::season_key`].
    pub season: i32,
    /// What the server marked.
    pub marked: &'a [MediaSegment],
    /// That, and what chapter names say.
    pub found: &'a [MediaSegment],
    pub spans: &'a [Span],
    pub duration: f64,
    /// The server hasn't answered yet.
    pub looking: bool,
}

/// "Always the first chapter" or "Always the last chapter".
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub mark: Mark,
    pub label: &'static str,
    /// Where that is in this video: "0:00 to 1:28".
    pub detail: String,
}

impl PartsHere<'_> {
    /// Those that `kind` can be. None in a video without chapters to choose
    /// from, unless it was set elsewhere.
    pub fn edges(&self, kind: SegmentKind) -> Vec<Edge> {
        let all = [(Mark::FirstChapter, "Always the first chapter"), (Mark::LastChapter, "Always the last chapter")];
        let fits = |mark: &Mark| match kind {
            SegmentKind::Recap | SegmentKind::Intro => *mark == Mark::FirstChapter,
            SegmentKind::Outro | SegmentKind::Preview => *mark == Mark::LastChapter,
            _ => true,
        };
        all.into_iter()
            .filter(|(mark, _)| fits(mark) && (self.spans.len() > 1 || self.own.get(kind) == Some(mark)))
            .map(|(mark, label)| {
                let detail = match mark.find(self.spans, self.duration) {
                    Some((from, to)) => format!("{} to {}", clock(from), clock(to)),
                    None => "Not in this episode".into(),
                };
                Edge { mark, label, detail }
            })
            .collect()
    }

    /// Where `kind` is, for its row.
    pub fn note(&self, kind: SegmentKind) -> String {
        if let Some(mark) = self.own.get(kind) {
            let here = mark.moves() || mark.find(self.spans, self.duration).is_some();
            if !here && !self.looking {
                return "Set by you, not in this episode".into();
            }
            return format!("Set by you: {}", mark.text());
        }
        if self.looking {
            return "Looking…".into();
        }
        let Some(s) = self.found.iter().find(|s| s.kind == kind) else { return "Not found".into() };
        let marked = self.marked.iter().any(|m| m.kind == kind);
        match self.spans.iter().find(|c| !marked && c.start == s.start_secs) {
            Some(chapter) => format!("Found: {}", chapter_words(&chapter.name)),
            None => format!("Found: {} to {}", clock(s.start_secs), clock(s.end_secs)),
        }
    }

    /// The value of the row that leads to the parts.
    pub fn summary(&self) -> String {
        let own = self.own.kinds().count();
        match own {
            0 if self.looking => String::new(),
            0 => format!("{} of 4 found", PARTS.iter().filter(|&&kind| self.is_found(kind)).count()),
            n => format!("{n} set by you"),
        }
    }

    pub fn is_found(&self, kind: SegmentKind) -> bool {
        self.found.iter().any(|s| s.kind == kind)
    }

    /// The line under the choices for `kind`.
    pub fn help(&self, kind: SegmentKind) -> String {
        let season = season_phrase(self.season);
        match self.own.get(kind) {
            Some(Mark::Chapter { name, .. }) => {
                format!("Skipped in every episode of {season} with a chapter called “{name}”, wherever it starts.")
            }
            Some(mark @ (Mark::FirstChapter | Mark::LastChapter)) => {
                let which = if *mark == Mark::FirstChapter { "first" } else { "last" };
                format!("Skips the {which} chapter in every episode of {season}. One of 5 minutes or more is left alone.")
            }
            Some(mark) if !mark.moves() => format!("Skipped at this spot in every episode of {season}."),
            Some(_) => "It moves around, so press the button when it starts.".into(),
            None if self.looking => String::new(),
            None if matches!(kind, SegmentKind::Own(_)) => {
                format!("Pick where it is to add it. It then counts for every episode of {season}.")
            }
            None if self.spans.is_empty() => "This video has no chapters, so mark it once by hand.".into(),
            None if kind == SegmentKind::Outro => "Pick the chapter that is the credits.".into(),
            None => format!("Pick the chapter that is the {}.", self.own.word(kind)),
        }
    }

    /// What the marking starts from: where the part is now, or as much of it
    /// as is certain.
    pub fn mark_from(&self, kind: SegmentKind) -> (Option<f64>, Option<f64>) {
        let own = self.own.get(kind).and_then(|m| m.find(self.spans, self.duration));
        let known = own.or_else(|| self.found.iter().find(|s| s.kind == kind).map(|s| (s.start_secs, s.end_secs)));
        match (known, kind) {
            (Some((from, to)), _) => (Some(from), Some(to)),
            (None, SegmentKind::Recap) => (Some(0.0), None),
            (None, SegmentKind::Preview) if self.duration > 0.0 => (None, Some(self.duration)),
            _ => (None, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use jellyfin::Chapter;

    use super::super::spans;
    use super::*;
    use SegmentKind::{Intro, Outro, Preview, Recap};

    #[test]
    fn each_part_says_where_it_is() {
        let chapters = [Chapter::new(0.0, "Prologue"), Chapter::new(88.0, "Opening"), Chapter::new(178.0, "Part A")];
        let spans = spans(&chapters, 1400.0);
        let intro = MediaSegment { kind: Intro, start_secs: 88.0, end_secs: 178.0 };
        let found = [intro];
        let own = SeasonMarks::default();
        let parts = PartsHere { own: &own, season: 2, marked: &[], found: &found, spans: &spans, duration: 1400.0, looking: false };
        assert_eq!([Recap, Intro].map(|k| parts.note(k)), ["Not found", "Found: chapter “Opening”"]);
        assert_eq!(PartsHere { marked: &found, ..parts }.note(Intro), "Found: 1:28 to 2:58");
        assert_eq!(parts.summary(), "1 of 4 found");
        assert_eq!(PartsHere { looking: true, ..parts }.summary(), "");
        assert_eq!(parts.help(Outro), "Pick the chapter that is the credits.");
        assert_eq!([Recap, Intro, Outro, Preview].map(|k| parts.mark_from(k)), [
            (Some(0.0), None),
            (Some(88.0), Some(178.0)),
            (None, None),
            (None, Some(1400.0)),
        ]);
        let mut own = SeasonMarks::default();
        own.set(Recap, Mark::chapter(&spans, 0));
        own.set(Outro, Mark::time(Outro, 1200.0, 1290.0, 1400.0, true));
        let parts = PartsHere { own: &own, ..parts };
        assert_eq!(parts.summary(), "2 set by you");
        assert_eq!(parts.note(Recap), "Set by you: chapter “Prologue”");
        assert_eq!(PartsHere { spans: &[], ..parts }.note(Recap), "Set by you, not in this episode");
        assert!(parts.help(Recap).contains("every episode of Season 2 with a chapter called “Prologue”"));
        assert!(parts.help(Outro).contains("moves around"));
        assert_eq!(parts.mark_from(Outro), (Some(1200.0), Some(1290.0)));
    }

    #[test]
    fn the_first_and_last_chapter_are_offered_where_they_fit() {
        let chapters = [Chapter::new(0.0, "Prologue"), Chapter::new(88.0, "Part A"), Chapter::new(900.0, "Part B")];
        let spans = spans(&chapters, 1400.0);
        let mut own = SeasonMarks::default();
        own.set(Outro, Some(Mark::LastChapter));
        let extra = own.next_own().unwrap();
        let parts = PartsHere { own: &own, season: 2, marked: &[], found: &[], spans: &spans, duration: 1400.0, looking: false };
        let offered = |parts: PartsHere, kind| parts.edges(kind).into_iter().map(|e| (e.label, e.detail)).collect::<Vec<_>>();
        let first = ("Always the first chapter", "0:00 to 1:28".to_owned());
        // Part B is too long to be the credits.
        let last = ("Always the last chapter", "Not in this episode".to_owned());
        assert_eq!([Recap, Intro].map(|k| offered(parts, k)), [vec![first.clone()], vec![first.clone()]]);
        assert_eq!([Outro, Preview].map(|k| offered(parts, k)), [vec![last.clone()], vec![last.clone()]]);
        assert_eq!(offered(parts, extra), [first, last.clone()]);
        assert_eq!(parts.note(Outro), "Set by you, not in this episode");
        assert!(parts.help(Outro).starts_with("Skips the last chapter in every episode of Season 2."));
        assert!(parts.help(extra).starts_with("Pick where it is to add it."));
        assert_eq!(parts.mark_from(extra), (None, None));
        // Without chapters only the one that is set.
        let bare = PartsHere { spans: &[], ..parts };
        assert_eq!([Recap, Outro].map(|k| offered(bare, k)), [vec![], vec![last]]);
    }
}
