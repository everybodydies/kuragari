//! The song of the opening or ending that plays, by name in the player: which it is
//! ([`heard`]) and when its card shows ([`SongCard`]), for both apps.

use std::sync::Arc;
use std::time::Duration;

use jellyfin::{Item, ItemKind, MediaSegment, SegmentKind};
use trackers::animethemes::{AnimeSongs, ThemeKind};

use super::{Found, LastSeries, NO_MATCH, Of, Song, look_up, merged, song};
use crate::tracking::{Host, known_anime};

/// How long the song shows by itself where no skip button comes and goes with it.
const ALONE: Duration = Duration::from_secs(5);
/// How long it goes on showing with the controls after the part.
const AFTER: Duration = Duration::from_secs(60);

/// The opening and the ending of one episode or movie, where it is sure which they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Heard {
    pub opening: Option<Song>,
    pub ending: Option<Song>,
}

impl Heard {
    /// Where they are heard in the video, for the timeline.
    pub fn parts<'a>(&'a self, marked: &'a [MediaSegment]) -> impl Iterator<Item = (&'a MediaSegment, &'a Song)> {
        marked.iter().filter_map(|part| Some((part, self.of(part.kind)?)))
    }

    pub fn is_empty(&self) -> bool {
        self.opening.is_none() && self.ending.is_none()
    }

    pub fn is_whole(&self) -> bool {
        self.opening.is_some() && self.ending.is_some()
    }

    /// With those of `other` for what is missing.
    pub fn or(self, other: Self) -> Self {
        Self { opening: self.opening.or(other.opening), ending: self.ending.or(other.ending) }
    }

    fn of(&self, kind: SegmentKind) -> Option<&Song> {
        match kind {
            SegmentKind::Intro => self.opening.as_ref(),
            SegmentKind::Outro => self.ending.as_ref(),
            _ => None,
        }
    }
}

/// The songs of `item`, empty if it isn't anime or they aren't known. An error
/// tells nothing: ask again another time. `last`: the same for all that are asked
/// about in one go.
pub async fn heard(app: &Arc<impl Host>, item: &Item, last: &LastSeries, device: &str) -> Result<Heard, String> {
    let anime = match (item.kind, item.series_id.as_deref()) {
        (ItemKind::Movie, _) => known_anime(item),
        (ItemKind::Episode, Some(series)) => {
            let Some(jf) = app.jf() else { return Err("signed out".into()) };
            known_anime(last.item(&jf, series).await.map_err(|e| e.to_string())?.as_ref())
        }
        _ => false,
    };
    if anime { heard_in_anime(app, item, last, device).await } else { Ok(Heard::default()) }
}

/// The same where it is known to be anime.
pub async fn heard_in_anime(app: &Arc<impl Host>, item: &Item, last: &LastSeries, device: &str) -> Result<Heard, String> {
    match look_up(app, &Of::Playing(Box::new(item.clone())), last, device).await {
        Ok(found) => Ok(sure(&found)),
        // Asking again at once wouldn't help.
        Err(why) if why == NO_MATCH => Ok(Heard::default()),
        Err(why) => Err(why),
    }
}

fn sure((found, places, _): &Found) -> Heard {
    let numbers = |a: &AnimeSongs| places.iter().find(|(id, _)| *id == a.anilist_id).map(|(_, n)| n.clone()).unwrap_or_default();
    let one = |kind: ThemeKind| {
        let (mut here, mut maybe) = (Vec::new(), Vec::new());
        for anime in found.iter() {
            let numbers = numbers(anime);
            // Other showings, such as an English one, have songs of their own.
            for (theme, runs) in merged(&anime.themes).into_iter().filter(|(t, _)| t.kind == kind && t.group.is_none()) {
                if numbers.is_empty() || runs.is_empty() {
                    maybe.push(song(theme, &runs, &anime.title));
                } else if numbers.iter().any(|n| runs.iter().any(|r| r.has(*n))) {
                    here.push(song(theme, &runs, &anime.title));
                }
            }
        }
        // A wrong name is worse than none.
        let mut all = if here.is_empty() { maybe } else { here };
        if all.len() == 1 { all.pop() } else { None }
    };
    Heard { opening: one(ThemeKind::Opening), ending: one(ThemeKind::Ending) }
}

/// When the player shows that it knows the song: beside the skip button or the way
/// back, for a moment by itself where there is neither, and then with the controls.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongCard {
    songs: Heard,
    part: Option<SegmentKind>,
    song: Option<Song>,
    /// How long the song has been up.
    up: Duration,
    /// Since the part ended.
    since: Duration,
    beside: Beside,
    /// There was a button for this part.
    had_button: bool,
}

/// What the player shows about skipping, which has the place beside the song.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Beside {
    #[default]
    Nothing,
    /// The button for the part, or the way back after a skip: the song comes and
    /// goes with it.
    Button,
    /// A skip counts down, and its buttons take the room.
    Countdown,
}

/// What the player shows of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown<'a> {
    pub song: &'a Song,
    /// Also without the controls.
    pub alone: bool,
}

impl SongCard {
    /// For the next video. A song that only just came up stays its time: the
    /// ending was skipped, and that led here.
    pub fn next(self) -> Self {
        let stays = self.song.filter(|_| self.up < ALONE);
        Self { up: self.up, song: stays, ..Self::default() }
    }

    pub fn songs(&self) -> &Heard {
        &self.songs
    }

    /// They can come late, when the opening is over already.
    pub fn set_songs(&mut self, songs: Heard) {
        self.songs = songs;
    }

    /// `at`: the kind of part at the position. `skipped`: what was just skipped by
    /// itself. `passed`: since the last time, without pauses.
    pub fn follow(&mut self, at: impl IntoIterator<Item = SegmentKind>, skipped: &[SegmentKind], beside: Beside, passed: Duration) {
        self.beside = beside;
        if beside == Beside::Countdown {
            // What is left of its time comes after it.
            self.had_button = false;
            return;
        }
        let is_song = |kind: &SegmentKind| matches!(kind, SegmentKind::Intro | SegmentKind::Outro);
        let here = at.into_iter().find(is_song).or_else(|| skipped.iter().copied().rfind(|k| is_song(k)));
        self.up = self.up.saturating_add(passed);
        match here {
            Some(kind) => {
                // Skipped and gone back to, it is the same one.
                if self.part != Some(kind) || self.since > AFTER {
                    (self.part, self.song, self.had_button) = (Some(kind), None, false);
                }
                self.had_button |= beside == Beside::Button;
                self.since = Duration::ZERO;
            }
            None => self.since = self.since.saturating_add(passed),
        }
        if self.song.is_none()
            && self.since <= AFTER
            && let Some(song) = self.part.and_then(|kind| self.songs.of(kind))
        {
            (self.song, self.up) = (Some(song.clone()), Duration::ZERO);
        }
    }

    pub fn shown(&self) -> Option<Shown<'_>> {
        let alone = self.beside == Beside::Button || self.up < ALONE && !self.had_button;
        self.song.as_ref().filter(|_| self.beside != Beside::Countdown && (alone || self.since <= AFTER)).map(|song| Shown { song, alone })
    }

    /// The last one, for the key: also when its card is gone.
    pub fn last(&self) -> Option<&Song> {
        self.song.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Split;
    use super::*;
    use trackers::animethemes::Theme;

    const SECOND: Duration = Duration::from_secs(1);
    const INTRO: [SegmentKind; 1] = [SegmentKind::Intro];

    fn theme(kind: ThemeKind, title: &str, episodes: &str) -> Theme {
        let episodes = if episodes.is_empty() { Vec::new() } else { vec![episodes.into()] };
        Theme { kind, number: None, group: None, episodes, title: title.into(), artists: Vec::new() }
    }

    fn names(themes: Vec<Theme>, numbers: Vec<u32>) -> (Option<String>, Option<String>) {
        let found = vec![AnimeSongs { anilist_id: 1, title: "A".into(), themes }];
        let heard = sure(&(Arc::new(found), vec![(1, numbers)], Split::Episode));
        (heard.opening.map(|s| s.title), heard.ending.map(|s| s.title))
    }

    #[test]
    fn a_song_is_only_named_when_it_is_sure() {
        use ThemeKind::{Ending, Insert, Opening};
        let some = |t: &str| Some(t.to_owned());
        let two = || vec![theme(Opening, "O1", "1-12"), theme(Opening, "O2", "13-"), theme(Ending, "E", ""), theme(Insert, "I", "3")];
        assert_eq!(names(two(), vec![3]), (some("O1"), some("E")));
        assert_eq!(names(two(), vec![20]), (some("O2"), some("E")));
        // It isn't known which episode it is.
        assert_eq!(names(two(), Vec::new()), (None, some("E")));
        // Two at once, or two that may be it.
        assert_eq!(names(vec![theme(Opening, "O1", "1-3"), theme(Opening, "O2", "3-9")], vec![3]).0, None);
        assert_eq!(names(vec![theme(Ending, "E1", ""), theme(Ending, "E2", "")], vec![3]).1, None);
        // The one that is known to be heard comes before one that may be.
        assert_eq!(names(vec![theme(Ending, "E1", ""), theme(Ending, "E2", "1-3")], vec![3]).1, some("E2"));
        let english = Theme { group: Some("English Version".into()), ..theme(Opening, "Other", "1-12") };
        assert_eq!(names(vec![theme(Opening, "O1", "1-12"), english], vec![3]).0, some("O1"));
    }

    fn songs() -> Heard {
        let song = |t: &str| Some(Song { title: t.into(), ..Song::default() });
        Heard { opening: song("O"), ending: song("E") }
    }

    fn said(card: &SongCard) -> Option<(&str, bool)> {
        card.shown().map(|s| (s.song.title.as_str(), s.alone))
    }

    #[test]
    fn the_card_comes_by_itself_and_then_with_the_controls() {
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), None);
        card.follow(INTRO, &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
        for _ in 0..5 {
            card.follow(INTRO, &[], Beside::Nothing, SECOND);
        }
        assert_eq!(said(&card), Some(("O", false)));
        for _ in 0..60 {
            card.follow([], &[], Beside::Nothing, SECOND);
        }
        assert_eq!(said(&card), Some(("O", false)));
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), None);
        assert_eq!(card.last().unwrap().title, "O");
        card.follow([SegmentKind::Outro], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("E", true)));
    }

    #[test]
    fn a_part_skipped_at_once_still_says_its_song() {
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        // Together with the recap before it, so it never played.
        card.follow([], &[SegmentKind::Recap, SegmentKind::Intro], Beside::Nothing, SECOND);
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
        // Going back to it doesn't bring it up again.
        for _ in 0..6 {
            card.follow([], &[], Beside::Nothing, SECOND);
        }
        card.follow(INTRO, &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", false)));
    }

    #[test]
    fn it_comes_and_goes_with_the_skip_button() {
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        for _ in 0..20 {
            card.follow(INTRO, &[], Beside::Button, SECOND);
            assert_eq!(said(&card), Some(("O", true)));
        }
        card.follow(INTRO, &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", false)));
        // Skipped by hand right after it began.
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        card.follow(INTRO, &[], Beside::Button, SECOND);
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", false)));
    }

    #[test]
    fn it_waits_for_the_countdown_to_a_skip() {
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        for _ in 0..10 {
            card.follow(INTRO, &[], Beside::Countdown, SECOND);
            assert_eq!(said(&card), None);
        }
        card.follow([], &INTRO, Beside::Button, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
        // Another part counts down right after it.
        card.follow([], &INTRO, Beside::Countdown, SECOND);
        assert_eq!(said(&card), None);
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
    }

    #[test]
    fn a_name_that_comes_late_still_gets_its_time() {
        let mut card = SongCard::default();
        card.follow(INTRO, &[], Beside::Nothing, SECOND);
        for _ in 0..10 {
            card.follow([], &[], Beside::Nothing, SECOND);
        }
        assert_eq!(said(&card), None);
        card.set_songs(songs());
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
    }

    #[test]
    fn a_skipped_ending_stays_its_time_in_the_next_episode() {
        let mut card = SongCard { songs: songs(), ..SongCard::default() };
        card.follow([], &[SegmentKind::Outro], Beside::Nothing, SECOND);
        let mut card = card.next();
        card.follow([], &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("E", true)));
        for _ in 0..4 {
            card.follow([], &[], Beside::Nothing, SECOND);
        }
        assert_eq!(said(&card.clone().next()), None);
        // The next one's opening takes its place.
        card.set_songs(songs());
        card.follow(INTRO, &[], Beside::Nothing, SECOND);
        assert_eq!(said(&card), Some(("O", true)));
    }
}
