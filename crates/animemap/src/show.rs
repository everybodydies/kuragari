//! Which AniList series the files of a show belong to.
//!
//! A show on TVDB / TMDB can hold several AniList series. Often each has a
//! season of its own there, and the seasons tell which are present. Where
//! they don't (two parts of one season, or all seasons as one long one on
//! TMDB), only the episodes do.

use std::collections::HashSet;

use crate::index::{Index, Outcome, Provider};
use crate::xml::{DefaultSeason, Scheme, XmlEntry};
use crate::{EpisodeQuery, Mapper};

/// What some episodes of a show say of its AniList series. One that is in
/// neither set can't be told by them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// Some of the episodes are of these.
    pub there: HashSet<u32>,
    /// None of the episodes is of these.
    pub missing: HashSet<u32>,
    /// Regular seasons with an episode the lists can't place.
    pub unclear: HashSet<u32>,
}

impl Mapper {
    /// The AniList series of a show, by its TVDB and TMDB ids. Films and what
    /// is only among its specials are left out.
    pub fn series_of_show(&self, tvdb: Option<u32>, tmdb: Option<u32>) -> Vec<u32> {
        let mut all: Vec<u32> = self.index.of_show(tvdb, tmdb).filter_map(|e| self.anilist_for_anidb(e.anidb)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Whether it takes the episodes of a show to tell which of its AniList
    /// series are there: its seasons alone don't.
    pub fn needs_episodes(&self, tvdb: Option<u32>, tmdb: Option<u32>) -> bool {
        let of_each: Vec<_> = self.index.of_show(tvdb, tmdb).filter(|e| self.anilist_for_anidb(e.anidb).is_some()).map(own_seasons).collect();
        let shared = |i: usize, seasons: &[u16]| of_each[..i].iter().flatten().flatten().any(|n| seasons.contains(n));
        of_each.len() > 1 && of_each.iter().enumerate().any(|(i, own)| own.as_ref().is_none_or(|own| shared(i, own)))
    }

    /// Which AniList series of a show `episodes` (season and number) are of.
    /// The library may number them as TVDB or as TMDB does, whichever ids it
    /// has: the one that explains more of them counts.
    pub fn held(&self, tvdb: Option<u32>, tmdb: Option<u32>, episodes: &[(u32, u32)]) -> Held {
        let mut best: Option<(usize, Provider, u32, Held)> = None;
        let mut or_these: HashSet<u32> = HashSet::new();
        for (provider, id) in [(Provider::Tvdb, tvdb), (Provider::Tmdb, tmdb)] {
            let Some(id) = id else { continue };
            let (mut placed, mut held) = (0, Held::default());
            for &(season, episode) in episodes {
                match self.index.place(provider, id, season, episode) {
                    Outcome::Found(anidb, _) => {
                        placed += 1;
                        held.there.extend(self.anilist_for_anidb(anidb));
                    }
                    Outcome::NoMatch if season > 0 => _ = held.unclear.insert(season),
                    Outcome::NotRegular | Outcome::NoMatch => {}
                }
            }
            match &mut best {
                // Both explain them as well: it can be either's.
                Some((most, _, _, first)) if placed == *most => or_these.extend(held.there.difference(&first.there)),
                Some((most, ..)) if placed < *most => {}
                _ => best = Some((placed, provider, id, held)),
            }
        }
        let Some((placed, provider, id, mut held)) = best else { return Held::default() };
        // Episodes that fit neither say nothing.
        if placed > 0 {
            // Without its id there the other may be what they are numbered by.
            let by: Vec<Provider> = [(Provider::Tvdb, tvdb), (Provider::Tmdb, tmdb)].into_iter().filter(|(p, id)| *p == provider || id.is_none()).map(|(p, _)| p).collect();
            let ruled_out = self.index.listed(provider, id).filter(|e| !self.index.is_film(e.anidb) && self.index.would_show(provider, &by, e, &held.unclear));
            let ids = ruled_out.filter_map(|e| self.anilist_for_anidb(e.anidb));
            held.missing = ids.filter(|a| !held.there.contains(a) && !or_these.contains(a)).collect();
        }
        held
    }

    /// Whether an AniList series is only among the specials of its show.
    pub fn is_special(&self, anilist_id: u32) -> bool {
        self.index.is_special(anilist_id)
    }
}

/// The seasons an entry goes by on TVDB and TMDB. `None` when that isn't one
/// on each: it is numbered absolutely, or runs on into the next.
fn own_seasons(e: &XmlEntry) -> Option<Vec<u16>> {
    let mut own = Vec::new();
    for s in e.schemes() {
        match s.default {
            DefaultSeason::Season(n) if !s.spans_seasons() => own.extend((n > 0).then_some(n)),
            DefaultSeason::None => {}
            _ => return None,
        }
    }
    (!own.is_empty()).then_some(own)
}

impl Index {
    /// Where an episode belongs, unless the entry ends before it.
    fn place(&self, provider: Provider, id: u32, season: u32, episode: u32) -> Outcome {
        // In season 1 the absolute number is the episode's own.
        let absolute_episode = (season == 1).then_some(episode);
        match self.resolve_in(provider, id, &EpisodeQuery { season, episode, absolute_episode, ..EpisodeQuery::default() }) {
            Outcome::Found(anidb, n) if self.most_episodes(anidb).is_some_and(|most| n > most) => Outcome::NoMatch,
            found => found,
        }
    }

    /// Whether an entry's episodes would have been placed on it, had there
    /// been any: no episode of its seasons is `unclear`, and no other entry
    /// claims where it starts, on TVDB or on TMDB. `by`: whose seasons the
    /// unclear ones can be.
    fn would_show(&self, provider: Provider, by: &[Provider], e: &XmlEntry, unclear: &HashSet<u32>) -> bool {
        if e.scheme(provider).is_none() {
            return false;
        }
        let may_be_unclear = |s: &Scheme| match s.default {
            DefaultSeason::Absolute => !unclear.is_empty(),
            _ => s.starts().iter().any(|(season, _)| unclear.contains(season)),
        };
        !by.iter().filter_map(|p| e.scheme(*p)).any(may_be_unclear)
            && [Provider::Tvdb, Provider::Tmdb].into_iter().filter_map(|p| Some((p, e.scheme(p)?))).all(|(p, s)| {
                let starts = s.starts();
                !starts.is_empty() && starts.iter().all(|&(season, n)| matches!(self.place(p, s.id, season, n), Outcome::Found(anidb, _) if anidb == e.anidb))
            })
    }

    /// The most episodes an entry can have: the next one in its season starts
    /// after them, on TVDB or on TMDB.
    fn most_episodes(&self, anidb: u32) -> Option<u32> {
        let entry = self.entry(anidb)?;
        let one_season = |s: &Scheme| matches!(s.default, DefaultSeason::Season(1..)) && !s.has_regular_rules();
        let next = |provider, own: &Scheme| {
            let others = self.listed(provider, own.id).filter_map(move |e| e.scheme(provider));
            others.filter(|s| s.default == own.default && s.offset > own.offset).map(|s| s.offset - own.offset).min()
        };
        [Provider::Tvdb, Provider::Tmdb]
            .into_iter()
            .filter_map(|p| next(p, entry.scheme(p).filter(|s| one_season(s))?))
            .filter_map(|n| u32::try_from(n).ok())
            .min()
    }
}
