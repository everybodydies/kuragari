//! "Fix match": what a film or a season goes by on Simkl or AniList, and
//! picking the right title for it. The choices are kept by
//! [`match_fixes`]; the apps show them.

use std::sync::Arc;

use jellyfin::{Item, ItemKind};

use crate::match_fixes::{self, Choice, Pick, SimklChoice};
use crate::tracking::{self, Host, TrackerTitle};

/// Until the season is known there is nothing to save a choice under.
const NO_SEASON_YET: &str = "Still loading the season. Try again in a moment.";

/// The season the sheet is about.
#[derive(Debug, Clone, PartialEq)]
pub struct SeasonInfo {
    pub number: u32,
    /// Its first episode, as the library numbers it.
    pub first: Item,
    first_number: u32,
    /// The first episode's place within the season: 1 when the season goes
    /// on counting from the one before (S2 = E13 to E24).
    place: u32,
    /// The first episode's place in the whole show, when it can be counted.
    absolute: Option<u32>,
    /// Episode numbers the season spans.
    length: u32,
}

/// What a title goes by on a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// Picked by the user.
    Fixed { title: String, note: String },
    /// The user doesn't want it tracked.
    Skipped,
    Automatic { title: String, note: String },
    /// Nothing was found for it.
    Unknown,
}

/// Where a season starts in a title found on a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// "Season 2, episode 13"
    pub first: String,
    /// Which of the title's episodes that most likely is.
    pub episode: u32,
    /// Said when the title is too short for the season, or "".
    pub short: String,
}

/// A film or series whose match is looked at, on one service.
#[derive(Clone)]
pub struct Sheet {
    pub item: Item,
    pub anilist: bool,
    pub season: Option<SeasonInfo>,
    /// The film, or every episode of the show once they are loaded.
    items: Vec<Item>,
    /// What the automatic match is, once looked up.
    automatic: Option<u64>,
    pub results: Vec<TrackerTitle>,
}

/// What [`Sheet::apply`] did.
pub struct Applied {
    /// "Matched to Frieren on AniList"
    pub message: String,
    /// The automatic match wasn't known. [`Sheet::note_automatic`] is to
    /// look it up, so that its AniList entry isn't taken for this title.
    pub automatic_unknown: bool,
}

/// What a correction is for: AniList and MyAnimeList go by the same one.
pub fn service_name(anilist: bool) -> String {
    let on = crate::tracking::connected_services();
    match anilist {
        false => "Simkl".into(),
        true if on.mal => crate::tracking::Services { simkl: false, ..on }.names(),
        true => "AniList".into(),
    }
}

impl Sheet {
    pub fn new(item: Item, anilist: bool) -> Self {
        let items = if item.kind == ItemKind::Movie { vec![item.clone()] } else { Vec::new() };
        Sheet { item, anilist, season: None, items, automatic: None, results: Vec::new() }
    }

    /// The part for the other service, which starts afresh.
    pub fn switch(&mut self, anilist: bool) {
        self.anilist = anilist;
        self.automatic = None;
        self.results.clear();
    }

    pub fn movie(&self) -> bool {
        self.item.kind == ItemKind::Movie
    }

    /// Reads the season `id` of the show from all of its `episodes`.
    pub fn set_season(&mut self, episodes: Vec<Item>, id: &str) -> Result<(), &'static str> {
        self.season = Some(season_info(&episodes, id).ok_or("This season has no numbered episodes to match.")?);
        self.items = episodes;
        Ok(())
    }

    /// The correction in effect for the title, season and service.
    fn fix(&self) -> Option<Choice> {
        let season = self.season.as_ref().map_or(0, |s| s.number);
        match_fixes::with(|f| {
            if self.anilist {
                f.anilist(&self.item.id, season)
            } else {
                f.simkl(&self.item.id, season).map(|c| c.choice)
            }
        })
    }

    /// What a change covers, or "" for a film.
    pub fn scope(&self) -> String {
        let Some(s) = &self.season else { return String::new() };
        let name = tracking::season_name(s.number);
        if self.anilist {
            format!("{name} only. AniList has an entry for each season.")
        } else {
            format!("An anime entry covers {name} only. A TV series entry covers every season.")
        }
    }

    /// "Send nothing for the whole show to Simkl"
    pub fn skip_tip(&self) -> String {
        let by_season = self.season.is_some() && (self.anilist || match_fixes::with(|f| f.simkl_by_season(&self.item.id)));
        let what = match &self.season {
            Some(s) if by_season => format!("for {} of it", tracking::season_name(s.number)),
            Some(_) => "for the whole series".into(),
            None => "for it".into(),
        };
        format!("Send nothing {what} to {}", service_name(self.anilist))
    }

    /// What the user chose, `None` if it is matched automatically.
    pub fn chosen(&self) -> Option<Match> {
        self.fix().map(|c| match c {
            Choice::Skip => Match::Skipped,
            Choice::Use(p) => Match::Fixed { title: p.title, note: p.note },
        })
    }

    /// Looks up what it is matched to without a choice.
    pub async fn automatic(&self, app: &Arc<impl Host>) -> Result<Option<TrackerTitle>, String> {
        tracking::automatic_match(app, self.anilist, &self.item, self.season.as_ref().map(|s| &s.first)).await
    }

    pub fn found_automatic(&mut self, found: Option<TrackerTitle>) -> Match {
        match found {
            Some(t) => {
                self.automatic = Some(t.id);
                Match::Automatic { title: t.title, note: t.note }
            }
            None => Match::Unknown,
        }
    }

    /// Said when the search for `text` finds nothing.
    pub fn nothing_found(&self, text: &str) -> String {
        format!("Nothing on {} for “{text}”.\nTry its original title, or fewer words.", service_name(self.anilist))
    }

    /// Where the season starts in result `i`. `None` for a film or an entry
    /// of the whole show, where that is no question.
    pub fn start_in(&self, i: usize) -> Option<Start> {
        let t = self.results.get(i).filter(|t| t.seasonal)?;
        let season = self.season.as_ref()?;
        // Simkl's count may be of the episodes out so far.
        let short = t
            .episodes
            .filter(|n| self.anilist && *n < season.length)
            .map(|total| format!("This entry ends at episode {total}. Later episodes of the season aren't sent."));
        // The entry it already goes by keeps its numbers.
        let known = match self.fix() {
            Some(Choice::Use(p)) if p.id == t.id => p.episode(season.first_number),
            _ => None,
        };
        Some(Start {
            first: format!("{}, episode {}", tracking::season_name(season.number), season.first_number),
            episode: known.unwrap_or_else(|| likely_start(season, t.episodes)),
            short: short.unwrap_or_default(),
        })
    }

    /// Goes by result `i` from now on. `start`: which of its episodes the
    /// season starts at, where [`start_in`](Self::start_in) asks. `Ok(None)`:
    /// there is no such result.
    pub fn use_result(&self, app: &Arc<impl Host>, i: usize, start: Option<u32>) -> Result<Option<Applied>, String> {
        let Some(t) = self.results.get(i).cloned() else { return Ok(None) };
        if !self.movie() && self.season.is_none() {
            return Err(NO_SEASON_YET.into());
        }
        let offset = match self.season.as_ref().filter(|_| t.seasonal) {
            Some(season) => match start.filter(|n| (1..=9999).contains(n)) {
                Some(n) => n as i32 - season.first_number as i32,
                None => return Err("Enter an episode number, 1 or higher.".into()),
            },
            None => 0,
        };
        let episodes = t.episodes.filter(|_| t.seasonal && self.anilist);
        let pick = Pick { id: t.id, title: t.title, note: t.note, offset, episodes };
        self.apply(app, Some(Choice::Use(pick)), t.seasonal).map(Some)
    }

    /// Nothing is sent for it any more.
    pub fn skip(&self, app: &Arc<impl Host>) -> Result<Applied, String> {
        self.apply(app, Some(Choice::Skip), false)
    }

    /// Back to the automatic match.
    pub fn reset(&self, app: &Arc<impl Host>) -> Result<Applied, String> {
        self.apply(app, None, false)
    }

    /// Saves the choice (`None`: back to automatic). `seasonal`: a Simkl
    /// entry that covers only this season.
    fn apply(&self, app: &Arc<impl Host>, choice: Option<Choice>, seasonal: bool) -> Result<Applied, String> {
        let number = match &self.season {
            Some(s) => s.number,
            None if self.movie() => 0,
            None => return Err(NO_SEASON_YET.into()),
        };
        let (anilist, was) = (self.anilist, self.fix());
        let mut items = self.items.clone();
        let message = match &choice {
            Some(Choice::Use(p)) => format!("Matched to {} on {}", p.title, service_name(anilist)),
            Some(Choice::Skip) => format!("Not tracked on {} any more", service_name(anilist)),
            None => format!("Back to the automatic {} match", service_name(anilist)),
        };
        let id = &self.item.id;
        let known = self.automatic.or_else(|| match_fixes::with(|f| f.replaced(id, number)).filter(|_| anilist));
        // Not tracking a show whose seasons have their own Simkl entries is
        // about this season; the others keep theirs.
        let seasonal = seasonal || (!anilist && choice == Some(Choice::Skip) && match_fixes::with(|f| f.simkl_by_season(id)));
        let was_seasonal = !anilist && match_fixes::with(|f| f.simkl(id, number)).is_some_and(|c| c.seasonal);
        let server = app.jf().and_then(|c| c.session()).map(|s| s.server_id);
        let saved = match_fixes::change(app.store(), |f| {
            if anilist {
                f.set_anilist(id, number, choice.clone(), self.automatic);
            } else {
                f.set_simkl(id, number, choice.clone().map(|choice| SimklChoice { choice, seasonal }));
            }
            if let Some(server) = &server {
                f.name_film(server, &self.item);
            }
        });
        if let Err(e) = saved {
            return Err(format!("Couldn't save the match: {e}"));
        }
        let one_season = self.season.is_some() && (anilist || seasonal || (choice.is_none() && was_seasonal));
        if one_season {
            items.retain(|e| e.parent_index_number.and_then(|n| u32::try_from(n).ok()).unwrap_or(1) == number);
        }
        let id_of = |c: &Option<Choice>, automatic| match c {
            Some(Choice::Use(p)) => Some(p.id),
            Some(Choice::Skip) => None,
            None => automatic,
        };
        let automatic_id = known.filter(|_| anilist);
        let ratings = if anilist {
            // Left alone when there is no telling where it should go.
            choice.is_some() || automatic_id.is_some()
        } else {
            // One of the whole show stays with the show.
            !one_season || was_seasonal
        };
        tracking::match_changed(
            app,
            &tracking::Corrected {
                title: &self.item,
                items: &items,
                season: self.season.as_ref().map(|s| s.number),
                anilist,
                before: id_of(&was, automatic_id),
                now: id_of(&choice, automatic_id),
                ratings,
            },
        );
        Ok(Applied { message, automatic_unknown: anilist && choice.is_some() && known.is_none() })
    }

    /// Looks up the automatic match after [`apply`](Self::apply) did without
    /// it. Returns whether that is known now.
    pub async fn note_automatic(&self, app: &Arc<impl Host>) -> bool {
        let id = &self.item.id;
        let number = self.season.as_ref().map_or(0, |s| s.number);
        match self.automatic(app).await {
            Ok(Some(t)) => match match_fixes::change(app.store(), |f| f.note_automatic(id, number, t.id)) {
                Ok(_) => true,
                Err(e) => {
                    log::warn!("couldn't save the replaced match of {id}: {e}");
                    false
                }
            },
            Ok(None) => false,
            Err(e) => {
                log::info!("the replaced match of {id} isn't known: {e}");
                false
            }
        }
    }
}

/// The season `season_id` of the show with these `episodes`.
fn season_info(episodes: &[Item], season_id: &str) -> Option<SeasonInfo> {
    let numbered = |e: &&Item| e.index_number.is_some_and(|n| n > 0);
    let own: Vec<&Item> = episodes.iter().filter(|e| e.season_id.as_deref() == Some(season_id)).filter(numbered).collect();
    let first = (*own.iter().min_by_key(|e| e.index_number)?).clone();
    let number = first.parent_index_number.and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
    let (first_number, _) = tracking::episode_span(&first)?;
    let last = own.iter().filter_map(|e| tracking::episode_span(e)).map(|(_, last)| last).max()?;
    // The highest number of the season before.
    let before = episodes
        .iter()
        .filter(|e| number > 1 && e.parent_index_number.and_then(|n| u32::try_from(n).ok()) == Some(number - 1))
        .filter_map(tracking::episode_span)
        .map(|(_, last)| last)
        .max();
    let (place, absolute) = match before {
        Some(b) if first_number > b => (first_number - b, Some(first_number)),
        _ => (first_number, tracking::absolute_episode(episodes, number, first_number)),
    };
    Some(SeasonInfo { number, first, first_number, place, absolute, length: last - first_number + 1 })
}

/// Which episode of an entry with `total` episodes the season most likely
/// starts at: an entry long enough for the seasons before too counts them.
fn likely_start(season: &SeasonInfo, total: Option<u32>) -> u32 {
    match (total, season.absolute) {
        (Some(total), Some(abs)) if abs > season.place && total >= abs + season.length - 1 => abs,
        // Missing files before it can make the place look later than it is:
        // the whole season has to fit.
        (Some(total), _) if total >= season.length => season.place.min(total - season.length + 1),
        _ => season.place,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eps(season: i32, numbers: std::ops::RangeInclusive<i32>) -> Vec<Item> {
        numbers
            .map(|n| Item {
                kind: ItemKind::Episode,
                id: format!("{season}x{n}"),
                season_id: Some(format!("s{season}")),
                parent_index_number: Some(season),
                index_number: Some(n),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn season_starts() {
        let all = [eps(0, 1..=2), eps(1, 1..=12), eps(2, 1..=12)].concat();
        let s = season_info(&all, "s2").unwrap();
        assert_eq!((s.number, s.first_number, s.place, s.absolute, s.length), (2, 1, 1, Some(13), 12));
        // An entry of its own, one still airing, one holding both seasons.
        assert_eq!(likely_start(&s, Some(12)), 1);
        assert_eq!(likely_start(&s, None), 1);
        assert_eq!(likely_start(&s, Some(24)), 13);
        assert_eq!(season_info(&all, "s0").unwrap().number, 0);
        assert!(season_info(&all, "s9").is_none());
    }

    #[test]
    fn season_that_keeps_counting() {
        let all = [eps(1, 1..=12), eps(2, 13..=24)].concat();
        let s = season_info(&all, "s2").unwrap();
        assert_eq!((s.first_number, s.place, s.absolute, s.length), (13, 1, Some(13), 12));
        assert_eq!(likely_start(&s, Some(12)), 1);
        assert_eq!(likely_start(&s, Some(24)), 13);
    }

    #[test]
    fn missing_first_episodes_keep_their_numbers() {
        let all = [eps(1, 1..=12), eps(2, 3..=12)].concat();
        let s = season_info(&all, "s2").unwrap();
        assert_eq!((s.first_number, s.place, s.absolute), (3, 3, Some(15)));
        assert_eq!(likely_start(&s, Some(12)), 3);
        // Season 1's last two are missing, not season 2's first two.
        let all = [eps(1, 1..=10), eps(2, 13..=24)].concat();
        let s = season_info(&all, "s2").unwrap();
        assert_eq!((s.place, likely_start(&s, Some(12))), (3, 1));
        // No season 1 at all.
        assert_eq!(likely_start(&season_info(&eps(2, 13..=24), "s2").unwrap(), Some(12)), 1);
    }
}
