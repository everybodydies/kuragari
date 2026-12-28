//! Joined, query-ready indexes and the resolution algorithm.
//!
//! Episode resolution inverts the AniDB -> provider layout of every AniDB
//! entry attached to the queried series, in tiers of decreasing certainty:
//!
//! 1. explicit `;a-b;` pairs that name the queried provider episode,
//! 2. ranged `<mapping start end offset>` rules,
//! 3. the entry's default season + `episodeoffset`; when several entries
//!    share the season, the one with the largest offset below the episode
//!    wins (that is the cour that starts last before the episode). The lists
//!    carry no episode counts, so there is no upper bound here: a missing
//!    later cour maps its episodes past the end of the earlier one (trackers
//!    must not treat such an episode as the last one),
//! 4. absolute numbering (`defaulttvdbseason="a"`) when the caller knows the
//!    absolute episode number.
//!
//! A hit on an AniDB *special* (AniDB season 0) means the episode has no
//! AniList episode of its own, so resolution stops with "no match".

use std::collections::{HashMap, HashSet};

use crate::fribb::FribbEntry;
use crate::xml::{DefaultSeason, Scheme, XmlEntry};
use crate::{AnimeTarget, EpisodeQuery, Numbering, SeriesRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Provider {
    Tvdb,
    Tmdb,
}

#[derive(Debug, Clone, Copy)]
struct MovieCand {
    anilist: u32,
    /// `u32::MAX` when unknown.
    anidb: u32,
    is_movie: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// (anidb id, AniDB regular episode number)
    Found(u32, u32),
    /// The provider episode is an AniDB special or explicitly unmapped.
    NotRegular,
    NoMatch,
}

#[derive(Debug, Default)]
pub(crate) struct Index {
    entries: Vec<XmlEntry>,
    by_tvdb: HashMap<u32, Vec<u32>>,
    by_tmdb_tv: HashMap<u32, Vec<u32>>,
    anidb_to_anilist: HashMap<u32, u32>,
    movies_by_tmdb: HashMap<u32, Vec<MovieCand>>,
    movies_by_imdb: HashMap<u32, Vec<MovieCand>>,
    /// IMDb id of a TV series -> TVDB ids (fallback when Jellyfin only has IMDb).
    tvdb_by_imdb: HashMap<u32, Vec<u32>>,
    /// AniList id of a series -> where it sits on TVDB / TMDB.
    series_by_anilist: HashMap<u32, SeriesRef>,
    /// AniList ids of series that run on into another season there.
    spanning: HashSet<u32>,
    /// AniList ids of series that are only among a show's specials.
    specials: HashSet<u32>,
    /// AniDB ids of films.
    films: HashSet<u32>,
    by_anidb: HashMap<u32, u32>,
    /// AniList id of a series -> its entry, of those in seasons on TMDB.
    on_tmdb: HashMap<u32, u32>,
    /// AniList and MyAnimeList id of the same anime.
    mal: Vec<(u32, u32)>,
}

impl Index {
    pub(crate) fn build(fribb: Vec<FribbEntry>, entries: Vec<XmlEntry>) -> Index {
        let mut idx = Index {
            anidb_to_anilist: HashMap::with_capacity(fribb.len()),
            ..Default::default()
        };

        let mut movie_flag: HashMap<u32, bool> = HashMap::new();
        idx.mal = fribb.iter().filter_map(|f| Some((f.anilist, f.mal?))).collect();
        for f in &fribb {
            if let Some(anidb) = f.anidb {
                idx.anidb_to_anilist.entry(anidb).or_insert(f.anilist);
                movie_flag.insert(anidb, f.is_movie);
            }
            let cand = MovieCand {
                anilist: f.anilist,
                anidb: f.anidb.unwrap_or(u32::MAX),
                is_movie: f.is_movie,
            };
            for &t in &f.tmdb_movies {
                push_unique(idx.movies_by_tmdb.entry(t).or_default(), cand);
            }
            for &i in &f.imdb {
                push_unique(idx.movies_by_imdb.entry(i).or_default(), cand);
                if let (Some(tvdb), false) = (f.tvdb, f.is_movie) {
                    let v = idx.tvdb_by_imdb.entry(i).or_default();
                    if !v.contains(&tvdb) {
                        v.push(tvdb);
                    }
                }
            }
        }

        for (i, e) in entries.iter().enumerate() {
            let i = i as u32;
            if let Some(s) = &e.tvdb {
                idx.by_tvdb.entry(s.id).or_default().push(i);
            }
            if let Some(s) = &e.tmdb {
                idx.by_tmdb_tv.entry(s.id).or_default().push(i);
            }
            if let Some(&anilist) = idx.anidb_to_anilist.get(&e.anidb) {
                let cand = MovieCand {
                    anilist,
                    anidb: e.anidb,
                    is_movie: movie_flag.get(&e.anidb).copied().unwrap_or(false),
                };
                for &t in &e.tmdb_movies {
                    push_unique(idx.movies_by_tmdb.entry(t).or_default(), cand);
                }
                for &m in &e.imdb {
                    push_unique(idx.movies_by_imdb.entry(m).or_default(), cand);
                }
            }
        }
        let spanning = entries.iter().filter(|e| [&e.tvdb, &e.tmdb].into_iter().flatten().any(|s| s.spans_seasons()));
        idx.spanning = spanning.filter_map(|e| idx.anidb_to_anilist.get(&e.anidb).copied()).collect();
        idx.films = movie_flag.iter().filter(|(_, film)| **film).map(|(anidb, _)| *anidb).collect();
        let special = entries.iter().filter(|e| !idx.films.contains(&e.anidb) && e.is_special());
        idx.specials = special.filter_map(|e| idx.anidb_to_anilist.get(&e.anidb).copied()).collect();
        idx.by_anidb = entries.iter().zip(0..).map(|(e, i)| (e.anidb, i)).collect();
        idx.series_by_anilist = series_by_anilist(&idx.anidb_to_anilist, &fribb, &entries);
        let seasonal = |e: &XmlEntry| e.tmdb.as_ref().is_some_and(|s| s.default != DefaultSeason::Absolute) && !idx.films.contains(&e.anidb);
        let on_tmdb = entries.iter().zip(0..).filter(|(e, _)| seasonal(e));
        idx.on_tmdb = on_tmdb.filter_map(|(e, i)| Some((idx.anilist_for_anidb(e.anidb)?, i))).collect();
        idx.entries = entries;
        idx
    }

    pub(crate) fn stats(&self) -> (usize, usize) {
        (self.entries.len(), self.anidb_to_anilist.len())
    }

    pub(crate) fn mal_ids(&self) -> &[(u32, u32)] {
        &self.mal
    }

    pub(crate) fn anilist_for_anidb(&self, anidb: u32) -> Option<u32> {
        self.anidb_to_anilist.get(&anidb).copied()
    }

    pub(crate) fn series_for_anilist(&self, anilist: u32) -> Option<SeriesRef> {
        self.series_by_anilist.get(&anilist).copied()
    }

    /// The show on TMDB, and each season with episodes of the entry and its
    /// first one there.
    pub(crate) fn tmdb_starts(&self, anilist: u32) -> Option<(u32, Vec<(u32, u32)>)> {
        let on_tmdb = self.entries.get(*self.on_tmdb.get(&anilist)? as usize)?.tmdb.as_ref()?;
        let mut starts: Vec<(u32, u32)> = Vec::new();
        for (season, episode) in on_tmdb.starts() {
            match starts.iter_mut().find(|(s, _)| *s == season) {
                Some((_, first)) => *first = episode.min(*first),
                None => starts.push((season, episode)),
            }
        }
        Some((on_tmdb.id, starts))
    }

    pub(crate) fn spans_seasons(&self, anilist: u32) -> bool {
        self.spanning.contains(&anilist)
    }

    pub(crate) fn is_film(&self, anidb: u32) -> bool {
        self.films.contains(&anidb)
    }

    pub(crate) fn is_special(&self, anilist: u32) -> bool {
        self.specials.contains(&anilist)
    }

    pub(crate) fn entry(&self, anidb: u32) -> Option<&XmlEntry> {
        self.entries.get(*self.by_anidb.get(&anidb)? as usize)
    }

    /// Every entry of a show on one of the two.
    pub(crate) fn listed(&self, p: Provider, id: u32) -> impl Iterator<Item = &XmlEntry> {
        let list = match p {
            Provider::Tvdb => self.by_tvdb.get(&id),
            Provider::Tmdb => self.by_tmdb_tv.get(&id),
        };
        list.into_iter().flatten().filter_map(|&i| self.entries.get(i as usize))
    }

    /// The entries of a show that are series of their own, each once.
    pub(crate) fn of_show(&self, tvdb: Option<u32>, tmdb: Option<u32>) -> impl Iterator<Item = &XmlEntry> {
        let on_tvdb = tvdb.into_iter().flat_map(|id| self.listed(Provider::Tvdb, id));
        let on_tmdb = tmdb.into_iter().flat_map(|id| self.listed(Provider::Tmdb, id));
        let mut seen = HashSet::new();
        on_tvdb.chain(on_tmdb).filter(move |e| !self.films.contains(&e.anidb) && !e.is_special() && seen.insert(e.anidb))
    }

    pub(crate) fn resolve_episode(&self, q: &EpisodeQuery) -> Option<AnimeTarget> {
        let order = match q.numbering {
            Numbering::Tvdb => [Provider::Tvdb, Provider::Tmdb],
            Numbering::Tmdb => [Provider::Tmdb, Provider::Tvdb],
        };
        let mut tried_tvdb = false;
        for p in order {
            let id = match p {
                Provider::Tvdb => q.tvdb_id,
                Provider::Tmdb => q.tmdb_id,
            };
            let Some(id) = id else { continue };
            tried_tvdb |= p == Provider::Tvdb;
            match self.resolve_in(p, id, q) {
                Outcome::Found(anidb, ep) => return self.target(anidb, ep),
                Outcome::NotRegular => return None,
                Outcome::NoMatch => {}
            }
        }
        if !tried_tvdb {
            let imdb = q.imdb_id.as_deref().and_then(crate::xml::parse_imdb)?;
            // Only trust the IMDb -> TVDB hop when it is unambiguous.
            if let Some([tvdb]) = self.tvdb_by_imdb.get(&imdb).map(Vec::as_slice)
                && let Outcome::Found(anidb, ep) = self.resolve_in(Provider::Tvdb, *tvdb, q)
            {
                return self.target(anidb, ep);
            }
        }
        None
    }

    fn target(&self, anidb: u32, episode: u32) -> Option<AnimeTarget> {
        Some(AnimeTarget {
            anilist_id: self.anilist_for_anidb(anidb)?,
            episode,
            anidb_id: anidb,
        })
    }

    pub(crate) fn resolve_in(&self, p: Provider, id: u32, q: &EpisodeQuery) -> Outcome {
        let schemes: Vec<(u32, &Scheme)> = self.listed(p, id).filter_map(|e| Some((e.anidb, e.scheme(p)?))).collect();
        resolve_schemes(&schemes, q.season, q.episode, q.absolute_episode)
    }

    pub(crate) fn resolve_movie(&self, tmdb_id: Option<u32>, imdb_id: Option<&str>) -> Option<u32> {
        let by_tmdb: &[MovieCand] = tmdb_id
            .and_then(|t| self.movies_by_tmdb.get(&t))
            .map_or(&[], Vec::as_slice);
        let by_imdb: &[MovieCand] = imdb_id
            .and_then(crate::xml::parse_imdb)
            .and_then(|i| self.movies_by_imdb.get(&i))
            .map_or(&[], Vec::as_slice);

        let mut cands: Vec<MovieCand> = match (by_tmdb.is_empty(), by_imdb.is_empty()) {
            (true, true) => return None,
            (false, true) => by_tmdb.to_vec(),
            (true, false) => by_imdb.to_vec(),
            (false, false) => {
                let both: Vec<MovieCand> = by_tmdb
                    .iter()
                    .copied()
                    .filter(|c| by_imdb.iter().any(|d| d.anilist == c.anilist))
                    .collect();
                if both.is_empty() { by_tmdb.to_vec() } else { both }
            }
        };
        if cands.iter().any(|c| c.is_movie) {
            cands.retain(|c| c.is_movie);
        }
        cands.sort_by_key(|c| (c.anidb, c.anilist));
        cands.first().map(|c| c.anilist)
    }
}

/// Reverse of the episode lookup, per AniList entry: the TVDB / TMDB series
/// and, when the entry starts a season there, that season. The XML lists
/// (which know seasons) win over Fribb's bare TVDB id. Movies are left out.
fn series_by_anilist(
    anidb_to_anilist: &HashMap<u32, u32>,
    fribb: &[FribbEntry],
    entries: &[XmlEntry],
) -> HashMap<u32, SeriesRef> {
    let mut out: HashMap<u32, SeriesRef> = HashMap::new();
    for f in fribb.iter().filter(|f| !f.is_movie) {
        if let Some(tvdb) = f.tvdb {
            out.entry(f.anilist).or_insert(SeriesRef { tvdb: Some(tvdb), ..SeriesRef::default() });
        }
    }
    let season = |s: &Scheme| match s.default {
        DefaultSeason::Season(n) if n > 0 => Some(u32::from(n)),
        _ => None,
    };
    let movies: std::collections::HashSet<u32> =
        fribb.iter().filter(|f| f.is_movie).filter_map(|f| f.anidb).collect();
    for e in entries {
        let Some(&anilist) = anidb_to_anilist.get(&e.anidb) else { continue };
        if (e.tvdb.is_none() && e.tmdb.is_none()) || movies.contains(&e.anidb) {
            continue;
        }
        let r = SeriesRef {
            tvdb: e.tvdb.as_ref().map(|s| s.id),
            tvdb_season: e.tvdb.as_ref().and_then(season),
            tmdb: e.tmdb.as_ref().map(|s| s.id),
            tmdb_season: e.tmdb.as_ref().and_then(season),
            absolute: [&e.tvdb, &e.tmdb].into_iter().flatten().any(|s| s.default == DefaultSeason::Absolute),
        };
        let slot = out.entry(anilist).or_default();
        // Keep Fribb's TVDB id when the XML entry only knows TMDB.
        *slot = SeriesRef { tvdb: r.tvdb.or(slot.tvdb), ..r };
    }
    out
}

fn push_unique(v: &mut Vec<MovieCand>, c: MovieCand) {
    if !v.iter().any(|x| x.anilist == c.anilist) {
        v.push(c);
    }
}

/// Picks one candidate; several *different* AniDB entries claiming the
/// same episode at the same certainty make the answer ambiguous.
fn unique(cands: &[(u32, u32)]) -> Option<(u32, u32)> {
    let (first_anidb, _) = *cands.first()?;
    if cands.iter().any(|&(a, _)| a != first_anidb) {
        return None;
    }
    // Several AniDB episodes in one provider episode: report the last one,
    // so the tracker's progress covers all of them.
    cands.iter().copied().max_by_key(|&(_, ep)| ep)
}

fn resolve_schemes(schemes: &[(u32, &Scheme)], season: u32, episode: u32, absolute: Option<u32>) -> Outcome {
    let Ok(season) = u16::try_from(season) else { return Outcome::NoMatch };
    if episode == 0 {
        return Outcome::NoMatch;
    }

    // Tier 1: explicit pairs naming (season, episode).
    let mut regular = Vec::new();
    let mut special = false;
    for &(anidb, s) in schemes {
        for x in s.explicit.iter().filter(|x| x.season == season && x.ep == episode) {
            match x.anidb_season {
                1 => regular.push((anidb, x.anidb_ep)),
                _ => special = true,
            }
        }
    }
    if !regular.is_empty() {
        return unique(&regular).map_or(Outcome::NoMatch, |(a, e)| Outcome::Found(a, e));
    }
    if special {
        return Outcome::NotRegular;
    }

    // Tier 2: ranged rules.
    let mut best: Option<(u32, u32, u32)> = None; // (start, anidb, ep)
    let mut tie = false;
    for &(anidb, s) in schemes {
        for r in s.ranges.iter().filter(|r| r.season == season) {
            let Some(n) = sub_offset(episode, r.offset) else { continue };
            if !r.covers(n) {
                continue;
            }
            // An explicit pair for this AniDB episode points elsewhere.
            if s.explicit.iter().any(|x| x.anidb_season == r.anidb_season && x.anidb_ep == n) {
                continue;
            }
            if r.anidb_season != 1 {
                special = true;
                continue;
            }
            match best {
                Some((start, a, _)) if start > r.start || (start == r.start && a == anidb) => {}
                Some((start, a, _)) if start == r.start && a != anidb => tie = true,
                _ => {
                    best = Some((r.start, anidb, n));
                    tie = false;
                }
            }
        }
    }
    if let Some((_, anidb, n)) = best {
        return if tie { Outcome::NoMatch } else { Outcome::Found(anidb, n) };
    }
    if special {
        return Outcome::NotRegular;
    }

    // Tier 3: default season + offset, latest-starting entry wins.
    let mut best: Option<(i32, u32, u32)> = None; // (offset, anidb, ep)
    let mut tie = false;
    for &(anidb, s) in schemes {
        if s.default != DefaultSeason::Season(season) {
            continue;
        }
        // Specials seasons hold many one-off entries with offset 0; only
        // trust the default there when the entry has no per-episode rules.
        if season == 0 && s.has_regular_rules() {
            continue;
        }
        let Some(n) = sub_offset(episode, s.offset) else { continue };
        if s.regular_overridden(n) {
            continue;
        }
        match best {
            Some((off, _, _)) if off > s.offset => {}
            Some((off, a, _)) if off == s.offset => tie |= a != anidb,
            _ => {
                best = Some((s.offset, anidb, n));
                tie = false;
            }
        }
    }
    if let Some((_, anidb, n)) = best {
        return if tie { Outcome::NoMatch } else { Outcome::Found(anidb, n) };
    }

    // Tier 4: absolute numbering.
    if let Some(abs) = absolute.filter(|&a| a > 0) {
        let mut best: Option<(i32, u32, u32)> = None;
        let mut tie = false;
        for &(anidb, s) in schemes {
            if s.default != DefaultSeason::Absolute {
                continue;
            }
            let Some(n) = sub_offset(abs, s.offset) else { continue };
            // An explicit pair or a range puts this AniDB episode elsewhere
            // (same rule as tier 3).
            if s.regular_overridden(n) {
                continue;
            }
            match best {
                Some((off, _, _)) if off > s.offset => {}
                Some((off, a, _)) if off == s.offset => tie |= a != anidb,
                _ => {
                    best = Some((s.offset, anidb, n));
                    tie = false;
                }
            }
        }
        if let Some((_, anidb, n)) = best {
            return if tie { Outcome::NoMatch } else { Outcome::Found(anidb, n) };
        }
    }
    Outcome::NoMatch
}

/// `episode - offset`, if that is a valid (>= 1) AniDB episode number.
fn sub_offset(episode: u32, offset: i32) -> Option<u32> {
    let n = i64::from(episode) - i64::from(offset);
    u32::try_from(n).ok().filter(|&n| n >= 1)
}

// ----- Movies by AniList id (AniList lists -> library) ----------------------

impl Index {
    /// TMDB movie and IMDb ids that resolve to `anilist`, smallest first.
    /// A scan of the movie indexes: fine for the few hundred titles of a list.
    pub(crate) fn movie_for_anilist(&self, anilist: u32) -> Option<(Vec<u32>, Vec<u32>)> {
        let ids = |map: &HashMap<u32, Vec<MovieCand>>| {
            let mut v: Vec<u32> = map
                .iter()
                .filter(|(_, cands)| cands.iter().any(|c| c.anilist == anilist))
                .map(|(&id, _)| id)
                .collect();
            v.sort_unstable();
            v
        };
        let (tmdb, imdb) = (ids(&self.movies_by_tmdb), ids(&self.movies_by_imdb));
        (!tmdb.is_empty() || !imdb.is_empty()).then_some((tmdb, imdb))
    }
}
