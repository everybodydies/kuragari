//! Parts of someone's own, besides the four usual ones: a sponsor's message
//! or a title card in the middle of each episode.

use jellyfin::SegmentKind;
use serde::{Deserialize, Serialize};

use super::{Mark, PARTS, SeasonMarks, WasSet, capitalized, part_word};

/// How many a season can have.
pub const MAX_OWN: usize = 10;

/// The longest name in characters: it goes on the skip button.
pub const LONGEST_NAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnPart {
    /// Which one it is, as in [`SegmentKind::Own`].
    pub id: u8,
    /// Empty: it goes by where it is.
    #[serde(default)]
    pub name: String,
    /// What happens there: 0 nothing, 1 a button, 2 it is skipped by itself.
    #[serde(default = "button")]
    pub mode: u8,
    pub mark: Mark,
}

/// Parts skipped together, each named once: "recap, preview and intro".
pub fn in_a_row(names: impl IntoIterator<Item = String>) -> String {
    let mut all: Vec<String> = Vec::new();
    for name in names {
        if !all.contains(&name) {
            all.push(name);
        }
    }
    let last = all.pop().unwrap_or_default();
    if all.is_empty() { last } else { format!("{} and {last}", all.join(", ")) }
}

fn button() -> u8 {
    1
}

/// A name as it is kept: on one line and no longer than fits.
fn tidy(name: &str) -> String {
    let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(LONGEST_NAME).collect::<String>().trim_end().to_owned()
}

impl SeasonMarks {
    pub(super) fn own_part(&self, id: u8) -> Option<&OwnPart> {
        self.own.iter().find(|p| p.id == id)
    }

    /// `None` also for the usual parts.
    pub fn own_of(&self, kind: SegmentKind) -> Option<&OwnPart> {
        let SegmentKind::Own(id) = kind else { return None };
        self.own_part(id)
    }

    /// One more part, there once it has a mark. `None`: there are enough.
    pub fn next_own(&self) -> Option<SegmentKind> {
        (self.own.len() < MAX_OWN).then(|| self.free_id()).flatten().map(SegmentKind::Own)
    }

    fn free_id(&self) -> Option<u8> {
        self.free_ids().next()
    }

    fn free_ids(&self) -> impl Iterator<Item = u8> {
        (0..=u8::MAX).filter(|&id| self.own_part(id).is_none())
    }

    pub(super) fn set_own(&mut self, id: u8, mark: Option<Mark>) {
        let Some(mark) = mark else {
            self.own.retain(|p| p.id != id);
            return;
        };
        match self.own.iter_mut().find(|p| p.id == id) {
            Some(part) => part.mark = mark,
            None => self.own.push(OwnPart { id, name: String::new(), mode: button(), mark }),
        }
    }

    /// Calls a part of one's own something else. Empty: by where it is.
    pub fn rename(&mut self, kind: SegmentKind, name: &str) {
        if let Some(part) = self.own_mut(kind) {
            part.name = tidy(name);
        }
    }

    /// What happens at a part of one's own, as in [`OwnPart::mode`].
    pub fn set_mode(&mut self, kind: SegmentKind, mode: u8) {
        if let Some(part) = self.own_mut(kind) {
            part.mode = mode.min(2);
        }
    }

    fn own_mut(&mut self, kind: SegmentKind) -> Option<&mut OwnPart> {
        let SegmentKind::Own(id) = kind else { return None };
        self.own.iter_mut().find(|p| p.id == id)
    }

    /// Undoes what [`SeasonMarks::set`] did.
    pub fn put_back(&mut self, was: WasSet) {
        let Some(mut part) = was.own else {
            self.set(was.kind, Some(was.mark));
            return;
        };
        // Another one may have been added in its place meanwhile. Then there
        // can be one too many, which is better than losing it. Or one is being
        // added: the first free number is that one's.
        if self.own_part(part.id).is_some() || self.free_id() == Some(part.id) {
            let Some(id) = self.free_ids().nth(1) else { return };
            part.id = id;
        }
        self.own.push(part);
    }
}

/// How the parts are called.
impl SeasonMarks {
    /// The part as a title: "Recap".
    pub fn title(&self, kind: SegmentKind) -> String {
        match self.own_of(kind) {
            Some(part) if !part.name.is_empty() => part.name.clone(),
            _ => capitalized(&self.word(kind)),
        }
    }

    /// The part in a few words: "recap".
    pub fn word(&self, kind: SegmentKind) -> String {
        let SegmentKind::Own(_) = kind else { return part_word(kind).into() };
        let Some(part) = self.own_of(kind) else { return "new part".into() };
        if part.name.is_empty() { self.usual_name(part) } else { part.name.clone() }
    }

    /// The part in a sentence, after "Mark": "the recap".
    pub fn phrase(&self, kind: SegmentKind) -> String {
        match self.own_of(kind) {
            Some(part) if !part.name.is_empty() || matches!(part.mark, Mark::Chapter { .. }) => format!("“{}”", self.word(kind)),
            _ => format!("the {}", self.word(kind)),
        }
    }

    /// The button that skips them: "Skip preview and intro".
    pub fn skip_label(&self, kinds: &[SegmentKind]) -> String {
        format!("Skip {}", in_a_row(kinds.iter().map(|kind| self.word(*kind))))
    }

    /// Said after they were skipped by themselves.
    pub fn skipped_label(&self, kinds: &[SegmentKind]) -> String {
        format!("Skipped {}", in_a_row(kinds.iter().map(|kind| self.word(*kind))))
    }

    /// Where "Go back" leads: "the preview and the intro".
    pub fn phrases(&self, kinds: &[SegmentKind]) -> String {
        in_a_row(kinds.iter().map(|kind| self.phrase(*kind)))
    }

    /// Offers it after all, once its skip ended the video.
    pub fn watch_label(&self, kind: SegmentKind) -> String {
        match kind {
            SegmentKind::Own(_) => "Watch the end".into(),
            _ => format!("Watch {}", self.word(kind)),
        }
    }

    /// The name of one that nobody named.
    fn usual_name(&self, part: &OwnPart) -> String {
        match &part.mark {
            Mark::Chapter { name, .. } => tidy(name),
            Mark::FirstChapter => "first chapter".into(),
            Mark::LastChapter => "last chapter".into(),
            Mark::Time { .. } => {
                let unnamed = |p: &&OwnPart| p.name.is_empty() && matches!(p.mark, Mark::Time { .. });
                match self.own.iter().filter(unnamed).position(|p| p.id == part.id) {
                    Some(before @ 1..) => format!("extra part {}", before + 1),
                    _ => "extra part".into(),
                }
            }
        }
    }

    /// All parts for a list: the usual ones, also when they aren't set, then
    /// one's own.
    pub fn listed(&self) -> impl Iterator<Item = SegmentKind> {
        PARTS.into_iter().chain(self.own.iter().map(|p| SegmentKind::Own(p.id)))
    }
}

#[cfg(test)]
mod tests {
    use jellyfin::{Chapter, MediaSegment};

    use super::super::{jump_target, spans};
    use super::*;
    use crate::skips::Skips;
    use SegmentKind::{Intro, Outro, Own, Preview, Recap};

    const OFF: Skips = Skips { intro: 0, recap: 0, credits: 0, preview: 0 };

    fn chapter(name: &str) -> Option<Mark> {
        Some(Mark::Chapter { name: name.into(), nth: 0 })
    }

    fn time(from: f64, to: f64, moves: bool) -> Option<Mark> {
        Mark::time(Own(0), from, to, 1400.0, moves)
    }

    #[test]
    fn a_part_is_there_from_its_first_mark_until_it_is_removed() {
        let mut marks = SeasonMarks::default();
        assert_eq!(marks.next_own(), Some(Own(0)));
        // Nothing to name or change yet.
        marks.rename(Own(0), "Sponsor");
        marks.set_mode(Own(0), 2);
        assert!(marks.is_empty());
        assert_eq!(marks.set(Own(0), time(600.0, 660.0, false)), None);
        assert!(!marks.is_empty());
        assert_eq!(marks.next_own(), Some(Own(1)));
        // A button, whatever Settings say about the others.
        assert_eq!(marks.mode(OFF, Own(0)), 1);
        marks.set_mode(Own(0), 2);
        assert_eq!(marks.mode(OFF, Own(0)), 2);
        let found = [MediaSegment { kind: Intro, start_secs: 0.0, end_secs: 90.0 }];
        let all = marks.apply(&found, &[], 1400.0);
        assert_eq!(all[1], MediaSegment { kind: Own(0), start_secs: 600.0, end_secs: 660.0 });
        assert!(marks.set(Own(0), None).is_some());
        assert!(marks.is_empty());
    }

    #[test]
    fn there_is_room_for_only_so_many() {
        let mut marks = SeasonMarks::default();
        while let Some(kind) = marks.next_own() {
            marks.set(kind, time(10.0, 20.0, false));
        }
        assert_eq!(marks.own.len(), MAX_OWN);
        let was = marks.set(Own(3), None).unwrap();
        assert_eq!(marks.next_own(), Some(Own(3)));
        // Another was added before the undo: nothing is lost.
        marks.set(Own(3), chapter("Ad"));
        marks.put_back(was);
        assert_eq!((marks.own.len(), marks.next_own()), (MAX_OWN + 1, None));
        marks.set(Own(5), None);
        assert_eq!(marks.next_own(), None);
    }

    #[test]
    fn removed_and_put_back_as_it_was() {
        let mut marks = SeasonMarks::default();
        marks.set(Own(0), chapter("Ad"));
        marks.rename(Own(0), "Sponsor");
        marks.set_mode(Own(0), 2);
        let before = marks.clone();
        let was = marks.set(Own(0), None).unwrap();
        assert_eq!(was.title, "Sponsor");
        // Its number stays free for one that is being added.
        marks.put_back(was.clone());
        assert_eq!(marks.next_own(), Some(Own(0)));
        assert_eq!(marks.own, [OwnPart { id: 1, ..before.own[0].clone() }]);
        // Another took its number: both stay.
        marks.set(Own(1), None);
        marks.set(Own(0), Some(Mark::FirstChapter));
        marks.put_back(was);
        assert_eq!([Own(0), Own(2)].map(|k| marks.title(k)), ["First chapter", "Sponsor"]);
        assert_eq!(marks.mode(OFF, Own(2)), 2);
        // A usual one.
        marks.set(Intro, chapter("Opening"));
        let was = marks.set(Intro, None).unwrap();
        marks.put_back(was);
        assert_eq!(marks.intro, chapter("Opening"));
    }

    #[test]
    fn names() {
        let mut marks = SeasonMarks::default();
        assert_eq!(marks.title(Own(0)), "New part");
        for (id, mark) in [chapter("Sponsor"), Some(Mark::LastChapter), time(10.0, 20.0, false), time(30.0, 50.0, true)].into_iter().enumerate() {
            marks.set(Own(id as u8), mark);
        }
        let ids = [Own(0), Own(1), Own(2), Own(3)];
        assert_eq!(ids.map(|k| marks.title(k)), ["Sponsor", "Last chapter", "Extra part", "Extra part 2"]);
        assert_eq!(marks.skip_label(&[Own(1)]), "Skip last chapter");
        assert_eq!([Own(0), Own(3)].map(|k| marks.phrase(k)), ["“Sponsor”", "the extra part 2"]);
        // Named after another chapter as soon as it is that one.
        marks.set(Own(0), chapter("Title card"));
        assert_eq!(marks.skipped_label(&[Own(0)]), "Skipped Title card");
        assert_eq!(marks.skip_label(&[Preview, Intro]), "Skip preview and intro");
        assert_eq!(marks.skip_label(&[Recap, Own(0), Intro]), "Skip recap, Title card and intro");
        assert_eq!(marks.skip_label(&[Outro, Outro]), "Skip credits", "marked in two pieces");
        assert_eq!(marks.phrases(&[Recap, Intro]), "the recap and the intro");
        marks.rename(Own(0), "  NHK \n news  ");
        assert_eq!((marks.title(Own(0)).as_str(), marks.phrase(Own(0)).as_str()), ("NHK news", "“NHK news”"));
        marks.rename(Own(0), " ");
        assert_eq!(marks.title(Own(0)), "Title card");
        marks.rename(Own(0), &"番".repeat(60));
        assert_eq!(marks.title(Own(0)).chars().count(), LONGEST_NAME);
        assert_eq!([Recap, Outro].map(|k| marks.title(k)), ["Recap", "Credits"]);
        assert_eq!((marks.skip_label(&[Intro]).as_str(), marks.phrase(Intro).as_str()), ("Skip intro", "the intro"));
    }

    #[test]
    fn it_counts_from_the_end_it_is_nearer_to() {
        assert_eq!(time(600.0, 660.0, false).unwrap().find(&[], 1500.0), Some((600.0, 660.0)));
        assert_eq!(time(1000.0, 1060.0, false).unwrap().find(&[], 1500.0), Some((1100.0, 1160.0)));
        // One that moves can be on either side of the middle.
        let mut marks = SeasonMarks::default();
        marks.set(Own(0), time(1000.0, 1060.0, true));
        let offered = |at| marks.moving_at(OFF, &[], &[], 1400.0, at).map(|s| s.kind);
        assert_eq!([300.0, 800.0].map(offered), [Some(Own(0)); 2]);
        assert_eq!(marks.mode(OFF, Own(0)), 1);
    }

    #[test]
    fn an_intro_that_moves_is_offered_in_the_first_half() {
        let mut marks = SeasonMarks::default();
        marks.set(Intro, time(100.0, 160.0, true));
        let offered = |at| marks.moving_at(Skips { intro: 1, ..OFF }, &[], &[], 1400.0, at).map(|s| s.kind);
        assert_eq!([0.0, 690.0, 710.0].map(offered), [Some(Intro), Some(Intro), None]);
    }

    #[test]
    fn jumping_over_goes_on_by_its_length() {
        let part = MediaSegment { kind: Intro, start_secs: 100.0, end_secs: 190.0 };
        let to = |at, length| jump_target(&part, at, length);
        assert_eq!([to(30.0, 1400.0), to(1390.0, 1400.0), to(1390.0, 0.0)], [120.0, 1400.0, 1480.0]);
    }

    #[test]
    fn of_two_that_move_the_nearer_one_is_offered() {
        let mut marks = SeasonMarks::default();
        marks.set(Own(0), time(100.0, 160.0, true));
        marks.set(Own(1), time(300.0, 360.0, true));
        let offered = |at| marks.moving_at(OFF, &[], &[], 1400.0, at).map(|s| s.kind);
        assert_eq!([0.0, 130.0, 220.0].map(offered), [Some(Own(0)); 3]);
        assert_eq!([240.0, 330.0, 650.0].map(offered), [Some(Own(1)); 3]);
    }

    #[test]
    fn a_part_from_a_file_with_only_what_is_needed() {
        let read: SeasonMarks = serde_json::from_str(r#"{"own":[{"id":4,"mark":"last-chapter"}]}"#).unwrap();
        assert_eq!(read.own, [OwnPart { id: 4, name: String::new(), mode: 1, mark: Mark::LastChapter }]);
        let episode = spans(&[Chapter::new(0.0, "A"), Chapter::new(1350.0, "B")], 1400.0);
        assert_eq!(read.apply(&[], &episode, 1400.0).len(), 1);
    }
}
