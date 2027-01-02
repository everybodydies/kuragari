//! Working out which title and episode a Jellyfin item is on Simkl and
//! AniList. No network here.

use super::*;

pub(super) fn parse_id<T: std::str::FromStr>(item: &Item, name: &str) -> Option<T> {
    item.provider_id(name)?.trim().parse().ok()
}

pub(super) fn imdb_id(item: &Item) -> Option<String> {
    item.provider_id("Imdb")
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
        .map(str::to_owned)
}

pub(super) fn ids_of(item: &Item) -> Ids {
    Ids {
        simkl: None,
        tmdb: parse_id(item, "Tmdb"),
        tvdb: parse_id(item, "Tvdb"),
        imdb: imdb_id(item),
        anilist: parse_id(item, "AniList").filter(|id| *id > 0),
        mal: None,
    }
}

pub(super) fn year_of(item: &Item) -> Option<u32> {
    item.production_year
        .and_then(|y| u32::try_from(y).ok())
        .filter(|y| *y > 1800)
}

pub(super) fn positive(n: Option<i32>) -> Option<u32> {
    n.and_then(|n| u32::try_from(n).ok())
}

/// Most episodes one file is taken to hold, so a bad `IndexNumberEnd`
/// can't flood the trackers.
const MAX_EPISODES_PER_FILE: u32 = 10;

/// The first and last episode numbers a file holds: a multi-episode file
/// ("S01E11-E12") has an `IndexNumberEnd` past its `IndexNumber`.
pub fn episode_span(item: &Item) -> Option<(u32, u32)> {
    let first = positive(item.index_number).filter(|e| *e > 0)?;
    let last = positive(item.index_number_end)
        .filter(|e| *e > first)
        .map_or(first, |e| e.min(first + MAX_EPISODES_PER_FILE - 1));
    Some((first, last))
}

/// The last episode number a file holds (see [`episode_span`]).
pub(super) fn last_episode(item: &Item) -> Option<u32> {
    episode_span(item).map(|(_, last)| last)
}

/// "Series S1E5" / "Movie".
pub(super) fn label_of(item: &Item) -> String {
    match item.kind {
        ItemKind::Episode => {
            let series = item.series_name.as_deref().unwrap_or(&item.name);
            let episodes = match episode_span(item) {
                Some((first, last)) if last > first => Some(format!("{first}-{last}")),
                Some((first, _)) => Some(first.to_string()),
                None => positive(item.index_number).map(|e| e.to_string()),
            };
            match (positive(item.parent_index_number), episodes) {
                (Some(s), Some(e)) => format!("{series} S{s}E{e}"),
                (None, Some(e)) => format!("{series} E{e}"),
                _ => series.to_owned(),
            }
        }
        _ => item.name.clone(),
    }
}

/// Simkl payload. Episodes need the series item (its provider ids identify
/// the show); returns `None` when there is nothing Simkl can match.
pub(super) fn simkl_media(item: &Item, series: Option<&Item>) -> Option<MediaRef> {
    match item.kind {
        ItemKind::Movie => {
            let mut ids = ids_of(item);
            // The AniList id of a movie is fine for Simkl too.
            if ids.tmdb.is_none()
                && ids.imdb.is_none()
                && ids.tvdb.is_none()
                && ids.anilist.is_none()
            {
                return None;
            }
            ids.mal = None;
            Some(MediaRef::movie(item.name.clone(), year_of(item), ids))
        }
        ItemKind::Episode => {
            let series = series?;
            let episode = positive(item.index_number).filter(|e| *e > 0)?;
            let season = positive(item.parent_index_number).unwrap_or(1);
            let mut ids = ids_of(series);
            // An AniList id on the series is only for its first season.
            if season != 1 {
                ids.anilist = None;
            }
            if ids.is_empty() {
                return None;
            }
            let title = if series.name.is_empty() {
                item.series_name.clone().unwrap_or_default()
            } else {
                series.name.clone()
            };
            Some(MediaRef::episode(
                title,
                year_of(series),
                ids,
                season,
                episode,
            ))
        }
        _ => None,
    }
}

/// [`simkl_media`] for every episode a file holds: one payload for a
/// single episode, one per episode for a multi-episode file.
pub(super) fn simkl_episodes(item: &Item, series: Option<&Item>) -> Vec<MediaRef> {
    let Some(first) = simkl_media(item, series) else {
        return Vec::new();
    };
    let Some((start, end)) = episode_span(item).filter(|_| item.kind == ItemKind::Episode) else {
        return vec![first];
    };
    (start..=end)
        .map(|e| MediaRef {
            episode: Some(e),
            ..first.clone()
        })
        .collect()
}

/// AniList target from an "AniList" provider id Jellyfin already knows
/// (AniList metadata plugin). The episode's own id wins; the series id is
/// used for season 1 only (libraries organised one AniList entry per series),
/// since later seasons are separate AniList entries.
pub(super) fn anilist_from_provider(item: &Item, series: Option<&Item>) -> Option<AniListJob> {
    let label = label_of(item);
    match item.kind {
        ItemKind::Movie => Some(AniListJob {
            item_id: item.id.clone(),
            label,
            media_id: ids_of(item).anilist?,
            movie: true,
            episode: 0,
            first: true,
            watched_at: None,
            rewatch: None,
        }),
        ItemKind::Episode => {
            // AniList progress: a multi-episode file counts to its last one.
            let episode = last_episode(item)?;
            let season = positive(item.parent_index_number).unwrap_or(1);
            let media_id = ids_of(item).anilist.or_else(|| {
                if season == 1 {
                    series.and_then(|s| ids_of(s).anilist)
                } else {
                    None
                }
            })?;
            Some(AniListJob {
                item_id: item.id.clone(),
                label,
                media_id,
                movie: false,
                episode,
                first: holds_first(item, episode),
                watched_at: None,
                rewatch: None,
            })
        }
        _ => None,
    }
}

/// Which of the two an episode goes by: `provider`, from the AniList id of its
/// series, or `listed`, from the anime lists. Those win where they count
/// anew: the id doesn't know that AniList splits the season in two. Only if
/// that id is where they start the season, though; in a library with a
/// series per entry it is another one.
pub(super) fn lists_or_series_id(
    mapper: &animemap::Mapper,
    item: &Item,
    series: Option<&Item>,
    provider: Option<AniListJob>,
    listed: Option<AniListJob>,
) -> Option<AniListJob> {
    let (Some(p), Some(l)) = (&provider, &listed) else { return provider.or(listed) };
    if l.episode == p.episode {
        return provider;
    }
    let first = Item { index_number: Some(1), index_number_end: None, ..item.clone() };
    let start = anilist_from_mapper(mapper, &first, series, season_one_absolute(&first));
    if start.is_some_and(|s| (s.media_id, s.episode) == (p.media_id, 1)) { listed } else { provider }
}

/// To wait for before the correction of a film is looked up (see
/// [`match_fixes::film_seen`]).
pub(super) async fn film_seen(app: &Arc<impl Host>, item: &Item) {
    if let Some(jf) = app.jf() {
        match_fixes::film_seen(app.store(), &jf, item).await;
    }
}

/// The AniList correction for `item` (a movie or an episode), if any.
pub(super) fn anilist_fix(item: &Item, series: Option<&Item>) -> Option<Choice> {
    let (id, season) = match_fixes::place(item, series)?;
    match_fixes::with(|f| f.anilist(&id, season))
}

pub(crate) fn simkl_fix(item: &Item, series: Option<&Item>) -> Option<SimklChoice> {
    let (id, season) = match_fixes::place(item, series)?;
    match_fixes::with(|f| f.simkl(&id, season))
}

/// The AniList job for a corrected match; `None` when the title isn't
/// tracked or the episode is outside the entry.
pub(super) fn anilist_from_fix(item: &Item, choice: &Choice) -> Option<AniListJob> {
    let Choice::Use(pick) = choice else { return None };
    let movie = item.kind == ItemKind::Movie;
    let mut span = episode_span(item).map(|(first, last)| first..=last).into_iter().flatten();
    Some(AniListJob {
        item_id: item.id.clone(),
        label: label_of(item),
        media_id: pick.id,
        movie,
        episode: if movie {
            0
        } else {
            // A multi-episode file counts to its last one in the entry.
            let (first, last) = episode_span(item)?;
            (first..=last).rev().find_map(|n| pick.episode(n))?
        },
        first: movie || span.any(|n| pick.episode(n) == Some(1)),
        watched_at: None,
        rewatch: None,
    })
}

/// The ids of a corrected Simkl match: Simkl's own only, so nothing else
/// can lead back to the wrong title.
pub(super) fn simkl_only(id: u64) -> Ids {
    Ids { simkl: Some(id), ..Ids::default() }
}

/// [`simkl_episodes`] for a corrected match.
pub(super) fn simkl_from_fix(item: &Item, fix: &SimklChoice) -> Vec<MediaRef> {
    let Choice::Use(pick) = &fix.choice else { return Vec::new() };
    let ids = simkl_only(pick.id);
    if item.kind == ItemKind::Movie {
        return vec![MediaRef::movie("", None, ids)];
    }
    let Some((start, end)) = episode_span(item) else { return Vec::new() };
    let season = positive(item.parent_index_number).unwrap_or(1);
    (start..=end)
        .filter_map(|e| if fix.seasonal { pick.episode(e) } else { Some(e) })
        .map(|e| MediaRef { flat: fix.seasonal, ..MediaRef::episode("", None, ids.clone(), season, e) })
        .collect()
}

/// What a details page asks Simkl about.
pub(super) enum SimklTitle {
    /// The user doesn't track it.
    Off,
    /// The title's own ids: Simkl does the matching.
    Auto(Ids),
    /// Corrected by hand; `season` when the entry stands for one season.
    Fixed { ids: Ids, title: String, season: Option<u32>, catalog: simkl::Catalog },
}

/// `season`: the season the page is about, on a series.
pub(super) fn simkl_title(item: &Item, season: Option<u32>) -> SimklTitle {
    let show = item.kind == ItemKind::Series;
    let season = if show { season.unwrap_or(1) } else { 0 };
    match match_fixes::with(|f| f.simkl(&item.id, season)) {
        Some(SimklChoice { choice: Choice::Skip, .. }) => SimklTitle::Off,
        Some(SimklChoice { choice: Choice::Use(p), seasonal }) => SimklTitle::Fixed {
            ids: simkl_only(p.id),
            catalog: noted_catalog(&p.note, show),
            title: p.title,
            season: seasonal.then_some(season),
        },
        None => {
            let mut ids = ids_of(item);
            if show {
                // A series' AniList id names its first season only.
                ids.anilist = None;
            }
            SimklTitle::Auto(ids)
        }
    }
}

/// Mapper query for an episode, from the series' provider ids.
pub(super) fn episode_query(
    item: &Item,
    series: &Item,
    absolute: Option<u32>,
) -> Option<animemap::EpisodeQuery> {
    // A multi-episode file is matched (and counted) by its last episode.
    let episode = last_episode(item)?;
    let season = positive(item.parent_index_number).unwrap_or(1);
    let tvdb_id: Option<u32> = parse_id(series, "Tvdb");
    let tmdb_id: Option<u32> = parse_id(series, "Tmdb");
    let imdb = imdb_id(series);
    if tvdb_id.is_none() && tmdb_id.is_none() && imdb.is_none() {
        return None;
    }
    Some(animemap::EpisodeQuery {
        tvdb_id,
        tmdb_id,
        imdb_id: imdb,
        season,
        episode,
        absolute_episode: absolute,
        numbering: if tvdb_id.is_some() {
            animemap::Numbering::Tvdb
        } else {
            animemap::Numbering::Tmdb
        },
    })
}

/// Absolute episode number: the episodes of earlier regular seasons plus
/// this one's number. An earlier season counts the span of its episode
/// numbers (lowest to highest, a multi-episode file reaching to its last
/// one) or the episodes its files hold, whichever is more, so missing
/// files, double episodes and seasons that keep counting (S2 = E13-E24)
/// don't shift the count. `None` for specials or when the numbers are
/// missing.
pub fn absolute_episode(episodes: &[Item], season: u32, episode: u32) -> Option<u32> {
    #[derive(Default)]
    struct Season {
        lowest: Option<u32>,
        highest: u32,
        held: u32,
    }
    if season == 0 || episode == 0 {
        return None;
    }
    let mut seasons: std::collections::BTreeMap<u32, Season> = std::collections::BTreeMap::new();
    for e in episodes.iter().filter(|e| e.kind == ItemKind::Episode) {
        let Some(s) = positive(e.parent_index_number).filter(|s| *s >= 1 && *s < season) else {
            continue;
        };
        let entry = seasons.entry(s).or_default();
        match episode_span(e) {
            Some((first, last)) => {
                entry.lowest = Some(entry.lowest.map_or(first, |l| l.min(first)));
                entry.highest = entry.highest.max(last);
                entry.held += last - first + 1;
            }
            // A file without a number still holds an episode.
            None => entry.held += 1,
        }
    }
    seasons.values().try_fold(episode, |sum, s| {
        let span = s.lowest.map_or(0, |l| s.highest - l + 1);
        // A span far past the episodes held is a stray number (an extra
        // filed as E50), not missing files: count the files then.
        let count = if span <= s.held + s.held / 2 + 2 { span.max(s.held) } else { s.held };
        sum.checked_add(count)
    })
}

/// In season 1 the absolute episode number is the episode number, so shows
/// the lists map with absolute numbering match without listing episodes.
pub(super) fn season_one_absolute(item: &Item) -> Option<u32> {
    if item.kind != ItemKind::Episode || positive(item.parent_index_number).unwrap_or(1) != 1 {
        return None;
    }
    last_episode(item)
}

/// AniList target via the anime-id lists.
pub(super) fn anilist_from_mapper(
    mapper: &animemap::Mapper,
    item: &Item,
    series: Option<&Item>,
    absolute: Option<u32>,
) -> Option<AniListJob> {
    let label = label_of(item);
    match item.kind {
        ItemKind::Movie => {
            let tmdb: Option<u32> = parse_id(item, "Tmdb");
            let imdb = imdb_id(item);
            let id = mapper.resolve_movie(tmdb, imdb.as_deref())?;
            Some(AniListJob {
                item_id: item.id.clone(),
                label,
                media_id: u64::from(id),
                movie: true,
                episode: 0,
                first: true,
                watched_at: None,
                rewatch: None,
            })
        }
        ItemKind::Episode => {
            let q = episode_query(item, series?, absolute)?;
            let t = mapper.resolve_episode(&q)?;
            if t.episode == 0 {
                return None;
            }
            Some(AniListJob {
                item_id: item.id.clone(),
                label,
                media_id: u64::from(t.anilist_id),
                movie: false,
                episode: t.episode,
                first: holds_first(item, t.episode),
                watched_at: None,
                rewatch: None,
            })
        }
        _ => None,
    }
}
