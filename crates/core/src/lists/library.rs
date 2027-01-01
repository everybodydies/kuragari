//! The library's series and movies by provider id.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use jellyfin::{ImageType, Item, ItemKind, ItemsQuery, LibraryMark};
use tokio::sync::watch;

use super::LibHit;
use crate::library_mark;
use crate::marking::{AT_ONCE, join_all};
use crate::match_fixes::Fixes;
use crate::title_search::fold;
use crate::tracking::{Host, anime_mapper, episode_span};

/// How long the library index is used without asking whether it changed.
const LIBRARY_MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// How long a search waits for the library to be read.
const SEARCH_WAIT: Duration = Duration::from_secs(2);

const PAGE: u32 = 500;

const POSTER_W: u32 = 400;

static LIBRARY: Mutex<Option<LibraryCache>> = Mutex::new(None);
/// How many reads of the library run.
static RUNNING: LazyLock<watch::Sender<u32>> = LazyLock::new(watch::Sender::default);

struct Running;

impl Running {
    fn start() -> Self {
        RUNNING.send_modify(|n| *n += 1);
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.send_modify(|n| *n -= 1);
    }
}

struct LibraryCache {
    /// Server and user the index belongs to.
    pub key: String,
    /// When the read started.
    pub at: Instant,
    /// The same, or when it was last found to be still right.
    pub checked: Instant,
    pub index: LibraryIndex,
    /// False if the favourites or seasons couldn't be read: read again next
    /// time.
    pub complete: bool,
    pub mark: Option<LibraryMark>,
}

impl LibraryCache {
    /// The library hasn't changed, and these are the favourites now (`at`).
    fn still_right(&mut self, at: Instant, favourites: &HashSet<String>) {
        self.checked = at;
        for hit in &mut self.index.hits {
            hit.favourite = favourites.contains(&hit.id);
            hit.read = at;
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct LibraryIndex {
    pub hits: Vec<LibHit>,
    pub by_anilist: HashMap<u64, usize>,
    pub by_tvdb: HashMap<u32, usize>,
    pub by_tmdb_tv: HashMap<u32, usize>,
    pub by_tmdb_movie: HashMap<u32, usize>,
    pub by_imdb: HashMap<String, usize>,
    /// The seasons each series has files of, by its id. Not there for a
    /// series they can't be told of: its season is matched by the show alone.
    pub seasons: HashMap<String, HashSet<u32>>,
    /// The TVDB and TMDB ids of each series, by its own.
    pub shows: HashMap<String, (Option<u32>, Option<u32>)>,
    /// What the episodes of a series are on AniList, by its id, for those
    /// whose seasons don't tell ([`tell_episodes`]).
    pub held: HashMap<String, animemap::Held>,
    /// The anime lists that said so.
    pub(super) held_by: Option<animemap::Mapper>,
    /// The AniList id Jellyfin has a title under, by its own.
    pub named: HashMap<String, u64>,
    /// Name and year of the titles without a TMDB id.
    pub unnumbered: Vec<(String, Option<i32>, usize)>,
    /// Further copies of a title in other libraries, by the first one.
    pub copies: HashMap<usize, Vec<usize>>,
    /// The seasons couldn't be read, now or before.
    pub no_seasons: bool,
    /// Some episodes couldn't be read that `held` needs.
    pub no_episodes: bool,
}

/// Which season of its show an anime is.
#[derive(Default, Clone)]
pub struct SeasonAt<'a> {
    anilist: u64,
    /// TVDB's number and TMDB's, since a library goes by either. Neither when
    /// it is no season of its own, or it isn't known which.
    numbers: [Option<u32>; 2],
    /// It is only among the specials of its show.
    special: bool,
    /// The lists don't have it, so nothing says which season it is.
    unlisted: bool,
    mapper: Option<&'a animemap::Mapper>,
}

impl<'a> SeasonAt<'a> {
    pub fn of(mapper: Option<&'a animemap::Mapper>, anilist: u64) -> SeasonAt<'a> {
        let numbers = || {
            let id = u32::try_from(anilist).ok()?;
            // One that runs on into the next season is there with either.
            let series = mapper?.series_for_anilist(id).filter(|s| !s.absolute && !mapper.is_some_and(|m| m.spans_seasons(id)))?;
            Some([series.tvdb_season, series.tmdb_season])
        };
        let small = u32::try_from(anilist).ok();
        let special = small.zip(mapper).is_some_and(|(id, m)| m.is_special(id));
        let listed = small.zip(mapper).is_some_and(|(id, m)| m.series_for_anilist(id).is_some() || m.movie_for_anilist(id).is_some());
        SeasonAt { anilist, numbers: numbers().unwrap_or_default(), special, unlisted: mapper.is_some() && !listed, mapper }
    }

    /// Of an anime whose AniList id isn't known.
    pub fn unnamed(mapper: Option<&'a animemap::Mapper>) -> SeasonAt<'a> {
        SeasonAt { unlisted: mapper.is_some(), mapper, ..SeasonAt::default() }
    }

    fn known(&self) -> impl Iterator<Item = u32> {
        self.numbers.into_iter().flatten()
    }

    /// Whether neither service has the two in different seasons.
    fn agrees(&self, other: &SeasonAt) -> bool {
        self.numbers.iter().zip(&other.numbers).all(|(a, b)| a.is_none() || b.is_none() || a == b)
    }

    /// Whether the title `id` of `library` is it, going by the AniList id
    /// Jellyfin has it under and the seasons and episodes it has files of.
    fn is_in(&self, library: &LibraryIndex, id: &str) -> bool {
        let named = library.named.get(id).copied();
        let (seasons, held) = (library.seasons.get(id), library.held.get(id));
        let is_named = named.is_some_and(|n| n == self.anilist);
        if self.unlisted {
            return is_named || self.can_be_new(library.shows.get(id).copied().unwrap_or_default(), seasons, held);
        }
        let just_one = seasons.is_some_and(|s| s.iter().all(|n| *n <= 1));
        let small = |id: u64| u32::try_from(id).ok();
        if let Some(held) = held.filter(|_| self.mapper.is_some()) {
            // A later season that is a show of its own there counts from 1,
            // so its files look like the first one's.
            let first = |m: &animemap::Mapper| library.shows.get(id).is_some_and(|(tvdb, tmdb)| !m.held(*tvdb, *tmdb, &[(1, 1)]).there.is_disjoint(&held.there));
            if just_one && named.and_then(small).is_some_and(|n| held.missing.contains(&n)) && self.mapper.is_some_and(first) {
                return is_named;
            }
            match small(self.anilist) {
                Some(id) if held.there.contains(&id) => return true,
                Some(id) if held.missing.contains(&id) => return false,
                _ => {}
            }
        }
        if self.special {
            return is_named || seasons.is_none_or(|s| s.contains(&0));
        }
        let Some(there) = seasons.filter(|_| self.known().next().is_some()) else { return true };
        // The same, going by the seasons.
        let alone = named.filter(|_| just_one).map(|id| SeasonAt::of(self.mapper, id)).filter(|s| s.known().next().is_some() && s.known().all(|n| n != 1));
        match alone {
            Some(own) => own.anilist == self.anilist || own.agrees(self),
            None => self.known().any(|n| there.contains(&n)),
        }
    }

    /// Whether a show can have an anime the lists lack: it has files of a
    /// season that none of those they have is, or they have no other.
    fn can_be_new(&self, (tvdb, tmdb): (Option<u32>, Option<u32>), seasons: Option<&HashSet<u32>>, held: Option<&animemap::Held>) -> bool {
        let listed = self.mapper.map(|m| m.series_of_show(tvdb, tmdb)).unwrap_or_default();
        // Without its AniList id it may be the only one they have.
        if listed.len() <= usize::from(self.anilist == 0) {
            return true;
        }
        let taken: HashSet<u32> = listed.iter().flat_map(|id| SeasonAt::of(self.mapper, u64::from(*id)).numbers).flatten().collect();
        let new = |s: &HashSet<u32>| s.iter().any(|n| *n > 0 && !taken.contains(n));
        match (held, seasons) {
            (Some(held), _) if !held.there.is_empty() => new(&held.unclear),
            (_, Some(seasons)) => new(seasons),
            _ => true,
        }
    }
}

fn id_of(item: &Item, name: &str) -> Option<u32> {
    item.provider_id(name)?.trim().parse().ok().filter(|n| *n > 0)
}

impl LibraryIndex {
    pub fn build(items: &[Item], poster: impl Fn(&Item) -> Option<String>) -> LibraryIndex {
        let read = Instant::now();
        let mut idx = LibraryIndex::default();
        for item in items {
            let movie = item.kind == ItemKind::Movie;
            if !movie && item.kind != ItemKind::Series {
                continue;
            }
            let i = idx.hits.len();
            idx.hits.push(LibHit {
                id: item.id.clone(),
                kind: if movie { "movie" } else { "series" },
                poster: poster(item),
                favourite: false,
                read,
            });
            if !movie {
                idx.shows.insert(item.id.clone(), (id_of(item, "Tvdb"), id_of(item, "Tmdb")));
            }
            // The first item with an id keeps it (duplicates across libraries).
            let mut firsts = Vec::new();
            if let Some(a) = id_of(item, "AniList") {
                idx.named.insert(item.id.clone(), u64::from(a));
                firsts.push(*idx.by_anilist.entry(u64::from(a)).or_insert(i));
            }
            if let Some(t) = id_of(item, "Tmdb") {
                let map = if movie { &mut idx.by_tmdb_movie } else { &mut idx.by_tmdb_tv };
                firsts.push(*map.entry(t).or_insert(i));
            } else {
                idx.unnumbered.push((fold(&item.name), item.production_year, i));
            }
            if !movie && let Some(t) = id_of(item, "Tvdb") {
                firsts.push(*idx.by_tvdb.entry(t).or_insert(i));
            }
            if let Some(imdb) = item.provider_id("Imdb").map(str::trim).filter(|s| !s.is_empty()) {
                firsts.push(*idx.by_imdb.entry(imdb.to_ascii_lowercase()).or_insert(i));
            }
            // Nor is a film a copy of a show that shares an id with it.
            for first in firsts.into_iter().filter(|f| *f != i && idx.hits[*f].kind == idx.hits[i].kind) {
                let copies = idx.copies.entry(first).or_default();
                if !copies.contains(&i) {
                    copies.push(i);
                }
            }
        }
        idx
    }

    /// Notes which seasons the series have, from all that have files.
    /// `items`: what the index was built from.
    pub fn note_seasons(&mut self, items: &[Item], seasons: &[Item]) {
        let mut unclear = HashSet::new();
        for (series, s) in seasons.iter().filter_map(|s| Some((s.series_id.as_ref()?, s))) {
            match s.index_number.and_then(|n| u32::try_from(n).ok()) {
                Some(n) => _ = self.seasons.entry(series.clone()).or_default().insert(n),
                // "Season Unknown" may be any of them.
                None => _ = unclear.insert(series),
            }
        }
        // The server can show a series from several folders as one: the
        // seasons of the others name a series that isn't listed.
        let shown: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        let hidden = seasons.iter().filter(|s| s.series_id.as_deref().is_some_and(|id| !shown.contains(id)));
        let split: HashSet<&str> = hidden.filter_map(|s| s.series_name.as_deref()).collect();
        unclear.extend(items.iter().filter(|i| split.contains(i.name.as_str())).map(|i| &i.id));
        self.seasons.retain(|series, _| !unclear.contains(series));
    }

    /// All that a reader can tell, for comparing two.
    #[cfg(test)]
    pub(crate) fn told(&self) -> Vec<String> {
        use std::collections::{BTreeMap, BTreeSet};
        let hits = self.hits.iter().map(|h| format!("{} {} {:?} {}", h.id, h.kind, h.poster, h.favourite));
        let ids: Vec<BTreeMap<_, _>> = [&self.by_tvdb, &self.by_tmdb_tv, &self.by_tmdb_movie].map(|m| m.iter().collect()).into();
        let seasons: BTreeMap<_, BTreeSet<_>> = self.seasons.iter().map(|(id, all)| (id, all.iter().collect())).collect();
        let copies: BTreeMap<_, _> = self.copies.iter().collect();
        hits.chain([format!("{ids:?} {seasons:?} {copies:?} {:?} {}", self.unnumbered, self.no_seasons)]).collect()
    }

    /// The ids of what Seerr found: by its TMDB id, and the titles without one
    /// by name and year.
    pub fn copies_of(&self, r: &seerr::SearchResult) -> Vec<String> {
        let movie = r.media_type == seerr::MediaType::Movie;
        let map = if movie { &self.by_tmdb_movie } else { &self.by_tmdb_tv };
        let numbered = u32::try_from(r.tmdb_id).ok().and_then(|t| map.get(&t)).copied();
        let copies = numbered.and_then(|i| self.copies.get(&i)).into_iter().flatten().copied();
        let name = fold(&r.title);
        let same = |(n, year, _): &&(String, Option<i32>, usize)| *n == name && !name.is_empty() && year.is_some() && *year == r.year;
        let named = self.unnumbered.iter().filter(same).map(|(.., i)| *i);
        let mut all: Vec<usize> = numbered.into_iter().chain(copies).chain(named).collect();
        all.sort_unstable();
        all.dedup();
        let of_kind = all.into_iter().filter_map(|i| self.hits.get(i)).filter(|h| (h.kind == "movie") == movie);
        of_kind.map(|h| h.id.clone()).collect()
    }

    /// The ids of the show with this TMDB id and of its copies. A copy can share
    /// only its TVDB id, and be another show on TMDB.
    pub fn ids_of_show(&self, tmdb: u64) -> Vec<String> {
        let Ok(tmdb) = u32::try_from(tmdb) else { return Vec::new() };
        let Some(first) = self.by_tmdb_tv.get(&tmdb) else { return Vec::new() };
        // It can be a copy itself, of one that was listed before it.
        let before = self.copies.iter().filter(|(_, copies)| copies.contains(first)).map(|(i, _)| i);
        let of_all = std::iter::once(first).chain(before).flat_map(|i| std::iter::once(i).chain(self.copies.get(i).into_iter().flatten()));
        let all: BTreeSet<&usize> = of_all.collect();
        let ids = all.into_iter().filter_map(|i| self.hits.get(*i)).map(|h| &h.id);
        ids.filter(|id| self.shows.get(*id).is_none_or(|(_, t)| t.is_none_or(|t| t == tmdb))).cloned().collect()
    }

    pub fn hit(&self, i: Option<&usize>) -> Option<LibHit> {
        i.and_then(|&i| self.hits.get(i)).cloned()
    }

    /// The title at `i`, or the copy of it that has the season of `at`.
    /// `None` when the library has the show without that season, or without
    /// the part of it that `at` is.
    pub(super) fn with_season(&self, i: Option<&usize>, at: &SeasonAt) -> Option<LibHit> {
        let first = i?;
        let mut all = std::iter::once(first).chain(self.copies.get(first).into_iter().flatten());
        self.hit(all.find(|i| self.hits.get(**i).is_some_and(|h| at.is_in(self, &h.id))))
    }

    /// The show `id`, or the copy of it that has the season of `at`. `Err`
    /// when the library has neither. A show that isn't known here counts as
    /// having it (`Ok(None)`).
    pub(crate) fn show_with(&self, id: &str, at: &SeasonAt) -> Result<Option<LibHit>, ()> {
        let Some(own) = self.hits.iter().position(|h| h.id == id) else { return Ok(None) };
        if at.is_in(self, id) {
            return Ok(self.hit(Some(&own)));
        }
        let first = self.copies.iter().find(|(_, all)| all.contains(&own)).map_or(own, |(first, _)| *first);
        self.with_season(Some(&first), at).map(Some).ok_or(())
    }

    /// The title with one of these ids. `movie`: what it is, `None` when
    /// only its AniList id tells it apart (a special of a show you have
    /// isn't in the library because the show is). `season`: of an anime,
    /// which the show has to have.
    pub fn find(&self, fixes: &Fixes, movie: Option<bool>, ids: &trackers::Ids, season: &SeasonAt) -> Option<LibHit> {
        let small = |id: Option<u64>| id.and_then(|n| u32::try_from(n).ok());
        let by = |map: &HashMap<u32, usize>, id: Option<u64>| self.with_season(small(id).and_then(|t| map.get(&t)), season);
        let found = self.with_season(ids.anilist.and_then(|a| self.by_anilist.get(&a)), season).or_else(|| {
            let of_kind = if movie? { by(&self.by_tmdb_movie, ids.tmdb) } else { by(&self.by_tvdb, ids.tvdb).or_else(|| by(&self.by_tmdb_tv, ids.tmdb)) };
            of_kind.or_else(|| self.with_season(ids.imdb.as_ref().and_then(|i| self.by_imdb.get(&i.to_ascii_lowercase())), season))
        });
        // Matched by hand (Fix match on the details page), then unless ruled
        // out by hand, as in `match_media`.
        let mut fixed = ids.anilist.map(|a| fixes.titles_for(a)).unwrap_or_default();
        fixed.extend(ids.simkl.map(|s| fixes.titles_for_simkl(s)).unwrap_or_default());
        let by_hand = fixed.iter().find_map(|(id, _)| self.hits.iter().find(|h| h.id == *id)).cloned();
        by_hand.or_else(|| {
            found.filter(|h| {
                let season = (h.kind == "movie").then_some(0);
                !ids.anilist.is_some_and(|a| fixes.ruled_out(&h.id, season, a))
            })
        })
    }
}

/// Every series and movie the user can see, with provider ids and posters.
async fn read_library(client: &jellyfin::Client) -> Result<Vec<Item>, jellyfin::Error> {
    read_all(client, ItemsQuery {
        include_item_types: vec![ItemKind::Series, ItemKind::Movie],
        no_collections: true,
        fields: Some(vec!["ProviderIds".into()]),
        enable_image_types: vec![ImageType::Primary],
        ..ItemsQuery::default()
    })
    .await
}

/// Every season there are files of. None if that failed: then a season
/// counts as there when its show is.
async fn read_seasons(client: &jellyfin::Client) -> Option<Vec<Item>> {
    let q = ItemsQuery {
        include_item_types: vec![ItemKind::Season],
        without_missing: true,
        fields: Some(Vec::new()),
        enable_image_types: Vec::new(),
        ..ItemsQuery::default()
    };
    read_all(client, q)
        .await
        .map_err(|e| {
            log::warn!("seasons for the lists: {e}");
            crate::again::note(&e);
        })
        .ok()
}

/// All that `query` finds in every library, page by page.
async fn read_all(client: &jellyfin::Client, query: ItemsQuery) -> Result<Vec<Item>, jellyfin::Error> {
    let mut items = Vec::new();
    let mut start = 0;
    loop {
        let q = ItemsQuery { recursive: Some(true), enable_user_data: false, start_index: Some(start), limit: Some(PAGE), ..query.clone() };
        let page = client.items(&q).await?;
        let got = page.items.len() as u32;
        items.extend(page.items);
        start += got;
        if got < PAGE || start >= page.total_record_count {
            return Ok(items);
        }
    }
}

/// The ids of the favourites. Asked for on their own: user data for the whole
/// library makes the server count every show's unwatched episodes. None if
/// that failed.
pub(crate) async fn read_favourites(client: &jellyfin::Client) -> Option<HashSet<String>> {
    let q = ItemsQuery {
        include_item_types: vec![ItemKind::Series, ItemKind::Movie],
        recursive: Some(true),
        filters: vec![jellyfin::ItemFilter::IsFavorite],
        no_collections: true,
        fields: Some(Vec::new()),
        enable_user_data: false,
        enable_image_types: Vec::new(),
        ..ItemsQuery::default()
    };
    match client.items(&q).await {
        Ok(page) => Some(page.items.into_iter().map(|i| i.id).collect()),
        Err(e) => {
            log::warn!("favourites for the lists: {e}");
            crate::again::note(&e);
            None
        }
    }
}

/// The library, and the lists that tell which season an anime is. Reads the
/// episodes of the shows whose seasons don't tell their anime apart.
/// `force` and `favourite`: see [`library_index`].
pub async fn library_by_season(
    app: &Arc<impl Host>,
    client: &jellyfin::Client,
    force: bool,
    favourite: impl Fn(&LibHit) -> bool,
) -> Result<(LibraryIndex, Option<animemap::Mapper>), jellyfin::Error> {
    let (index, mapper) = tokio::join!(library_index(client, force, favourite), anime_mapper(app));
    let mut index = index?;
    if let Some(mapper) = &mapper {
        tell_episodes(client, &mut index, mapper).await;
    }
    Ok((index, mapper))
}

/// Notes what the episodes are on AniList, of each series where it takes
/// them to know (such as one the server puts together from several folders)
/// and that isn't noted yet. One that can't be read goes by its seasons.
pub async fn tell_episodes(client: &jellyfin::Client, index: &mut LibraryIndex, mapper: &animemap::Mapper) {
    /// One at a time: a second one finds what the first noted.
    static TELLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = TELLING.lock().await;
    let key = library_key(client);
    // What is noted is kept with the library it was read for.
    let read = index.hits.first().map(|h| h.read);
    let same = |c: &LibraryCache| c.key == key && c.index.hits.first().map(|h| h.read) == read;
    if let Some(c) = LIBRARY.lock().ok().as_ref().and_then(|c| c.as_ref()).filter(|c| same(c)) {
        index.held.clone_from(&c.index.held);
        index.held_by.clone_from(&c.index.held_by);
    }
    // Newer lists may say something else of the same episodes.
    if !index.held_by.as_ref().is_some_and(|by| by.is(mapper)) {
        index.held.clear();
        index.held_by = Some(mapper.clone());
    }
    let needed = |id: &String, tvdb, tmdb| {
        // Without its seasons the episodes also tell those.
        let no_seasons = !index.no_seasons && !index.seasons.contains_key(id);
        !index.held.contains_key(id) && (mapper.needs_episodes(tvdb, tmdb) || no_seasons && mapper.series_of_show(tvdb, tmdb).len() > 1)
    };
    let wanted: Vec<_> = index.shows.iter().filter(|(id, (tvdb, tmdb))| needed(id, *tvdb, *tmdb)).map(|(id, ids)| (id.clone(), *ids)).collect();
    index.no_episodes = false;
    let mut gone = false;
    for some in wanted.chunks(AT_ONCE) {
        // Each more would wait as long for a server that doesn't answer.
        if gone {
            break;
        }
        let reads = some.iter().map(|(id, _)| read_episodes(client.clone(), id.clone())).collect();
        for ((id, (tvdb, tmdb)), read) in some.iter().zip(join_all(reads).await) {
            match read {
                Ok(episodes) => {
                    let held = numbers_of(&episodes).map(|n| mapper.held(*tvdb, *tmdb, &n));
                    index.held.insert(id.clone(), held.unwrap_or_default());
                }
                Err(e) => {
                    log::warn!("episodes for the lists: {e}");
                    crate::again::note(&e);
                    index.no_episodes = true;
                    gone |= e.is_away();
                }
            }
        }
    }
    if let Ok(mut cache) = LIBRARY.lock()
        && let Some(c) = cache.as_mut().filter(|c| same(c))
    {
        c.index.held.clone_from(&index.held);
        c.index.held_by.clone_from(&index.held_by);
    }
}

/// Season and number of each episode. `None` if one lacks them: it could be
/// any.
pub(super) fn numbers_of(episodes: &[Item]) -> Option<Vec<(u32, u32)>> {
    let mut all = Vec::with_capacity(episodes.len());
    for e in episodes {
        let season = u32::try_from(e.parent_index_number?).ok()?;
        let Some((first, last)) = episode_span(e) else {
            // An extra without a number says nothing of the seasons.
            if season == 0 { continue } else { return None };
        };
        all.extend((first..=last).map(|n| (season, n)));
    }
    Some(all)
}

/// The episodes of a series there are files of.
pub(super) async fn read_episodes(client: jellyfin::Client, series: String) -> Result<Vec<Item>, jellyfin::Error> {
    read_all(&client, ItemsQuery {
        parent_id: Some(series),
        include_item_types: vec![ItemKind::Episode],
        without_missing: true,
        fields: Some(Vec::new()),
        enable_image_types: Vec::new(),
        ..ItemsQuery::default()
    })
    .await
}

/// The numbers of the seasons of a series there are files of, as the server has
/// them now.
pub(crate) async fn seasons_there(client: &jellyfin::Client, series: String) -> Result<HashSet<u32>, jellyfin::Error> {
    let seasons = read_all(client, ItemsQuery {
        parent_id: Some(series),
        include_item_types: vec![ItemKind::Season],
        without_missing: true,
        fields: Some(Vec::new()),
        enable_image_types: Vec::new(),
        ..ItemsQuery::default()
    })
    .await?;
    Ok(seasons.iter().filter_map(|s| u32::try_from(s.index_number?).ok()).collect())
}

fn library_key(client: &jellyfin::Client) -> String {
    let user = client.session().map(|s| s.user_id).unwrap_or_default();
    format!("{}|{user}", client.base_url())
}

/// The cached index, or a fresh one when the library changed since or it is
/// for someone else. `force`: reads it in any case.
///
/// `favourite`: whether a title that was read before is one now, for when the
/// favourites can't be read.
pub async fn library_index(client: &jellyfin::Client, force: bool, favourite: impl Fn(&LibHit) -> bool) -> Result<LibraryIndex, jellyfin::Error> {
    let key = library_key(client);
    let mut mark = None;
    if !force
        && let Ok(cache) = LIBRARY.lock()
        && let Some(c) = cache.as_ref()
        && c.key == key
        && c.complete
    {
        if library_mark::is_fresh(c.checked, LIBRARY_MAX_AGE) {
            return Ok(c.index.clone());
        }
        mark = c.mark.clone();
    }
    // While the server is away, the lists go by the library as it was.
    let known = || LIBRARY.lock().ok()?.as_ref().filter(|c| c.key == key).map(|c| c.index.clone());
    // Who asks for a fresh one waits for a server that is only slow.
    if (if force { client.is_gone() } else { client.is_silent() })
        && let Some(known) = known()
    {
        crate::again::note(&jellyfin::Error::NotRemembered);
        return Ok(known);
    }
    let (_running, started) = (Running::start(), Instant::now());
    if let Some(mark) = mark
        && let Some(favourites) = library_mark::favourites_if_same(client, &mark).await
        && let Ok(mut cache) = LIBRARY.lock()
        // Not forgotten or read by another meanwhile.
        && let Some(c) = cache.as_mut().filter(|c| c.key == key && c.mark.as_ref() == Some(&mark))
    {
        c.still_right(started, &favourites);
        return Ok(c.index.clone());
    }
    let mark = library_mark::take(client).await;
    let (items, favourites, seasons) = tokio::join!(read_library(client), read_favourites(client), read_seasons(client));
    let items = match items {
        Ok(items) => items,
        Err(e) if e.is_away() && !e.is_certificate() => {
            crate::again::note(&e);
            return known().ok_or(e);
        }
        Err(e) => return Err(e),
    };
    let mut index = LibraryIndex::build(&items, |i| {
        i.poster()
            .map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(POSTER_W), Some(tag)))
    });
    if let Some(seasons) = &seasons {
        index.note_seasons(&items, seasons);
    }
    let complete = favourites.is_some() && seasons.is_some();
    if let Ok(mut cache) = LIBRARY.lock() {
        // A read that started later knows more.
        if let Some(c) = cache.as_ref().filter(|c| c.key == key && c.at > started) {
            return Ok(c.index.clone());
        }
        // Without an answer, what was known before.
        let before = cache.as_ref().filter(|c| c.key == key).map(|c| &c.index);
        if seasons.is_none() {
            index.no_seasons = before.is_none_or(|b| b.no_seasons);
            index.seasons = before.map(|b| b.seasons.clone()).unwrap_or_default();
        }
        let favourites = favourites.unwrap_or_else(|| {
            before.map(|b| b.hits.as_slice()).unwrap_or_default().iter().filter(|h| favourite(h)).map(|h| h.id.clone()).collect()
        });
        for hit in &mut index.hits {
            hit.favourite = favourites.contains(&hit.id);
        }
        *cache = Some(LibraryCache { key, at: started, checked: started, index: index.clone(), complete, mark });
    }
    Ok(index)
}

/// The index as it is known, however old, or as a read that runs brings it.
/// Without either the library is read.
pub async fn known_library(client: &jellyfin::Client, favourite: impl Fn(&LibHit) -> bool) -> Option<LibraryIndex> {
    let key = library_key(client);
    let known = || LIBRARY.lock().ok()?.as_ref().filter(|c| c.key == key).map(|c| c.index.clone());
    let runs = *RUNNING.borrow() > 0;
    if runs && known().is_none() {
        RUNNING.subscribe().wait_for(|n| *n == 0).await.ok()?;
    }
    match known() {
        None if !runs => library_index(client, false, favourite).await.ok(),
        known => known,
    }
}

/// The library for a search, which doesn't wait long for it: a read that takes
/// longer goes on, for the next one, and what is known has to do until then.
pub async fn library_for_search(client: jellyfin::Client, favourite: impl Fn(&LibHit) -> bool + Send + 'static) -> Option<LibraryIndex> {
    let key = library_key(&client);
    let read = tokio::spawn(async move {
        // It keeps what it reads, so one at a time is enough.
        RUNNING.subscribe().wait_for(|n| *n == 0).await.ok()?;
        library_index(&client, false, favourite).await.ok()
    });
    let new = tokio::time::timeout(SEARCH_WAIT, read).await.ok().and_then(Result::ok).flatten();
    new.or_else(|| LIBRARY.lock().ok()?.as_ref().filter(|c| c.key == key).map(|c| c.index.clone()))
}

/// As if the library was read some time ago.
#[cfg(test)]
pub(crate) fn grow_old() {
    if let Some(c) = LIBRARY.lock().unwrap().as_mut() {
        c.checked = c.checked.checked_sub(LIBRARY_MAX_AGE).unwrap();
    }
}

/// Reads the library anew next time. Until it answers, it stays as it was.
pub fn doubt_library() {
    if let Some(c) = LIBRARY.lock().ok().as_mut().and_then(|l| l.as_mut()) {
        c.complete = false;
    }
}

/// Reads the library anew next time, and knows nothing of it until then.
pub fn forget_library() {
    if let Ok(mut l) = LIBRARY.lock() {
        *l = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: ItemKind, id: &str, ids: &[(&str, &str)]) -> Item {
        Item {
            id: id.into(),
            kind,
            provider_ids: ids.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn library_index_by_provider() {
        let items = [
            item(ItemKind::Series, "s1", &[("Tvdb", "1000"), ("Tmdb", "5000"), ("AniList", "110")]),
            item(ItemKind::Movie, "m1", &[("Tmdb", "900"), ("Imdb", "tt0000900")]),
            item(ItemKind::Episode, "e1", &[("Tvdb", "77")]),
            // A second copy of the series in another library: the first wins.
            item(ItemKind::Series, "s2", &[("Tvdb", "1000")]),
        ];
        let idx = LibraryIndex::build(&items, |_| None);
        assert_eq!(idx.hits.len(), 3, "episodes are skipped");
        assert_eq!(idx.hit(idx.by_tvdb.get(&1000)).map(|h| h.id), Some("s1".into()));
        assert_eq!(idx.hit(idx.by_tmdb_tv.get(&5000)).map(|h| h.kind), Some("series"));
        assert_eq!(idx.hit(idx.by_tmdb_movie.get(&900)).map(|h| h.id), Some("m1".into()));
        assert!(!idx.by_tmdb_tv.contains_key(&900), "movie and TV TMDB ids are kept apart");
        assert_eq!(idx.hit(idx.by_imdb.get("tt0000900")).map(|h| h.kind), Some("movie"));
        assert_eq!(idx.hit(idx.by_anilist.get(&110)).map(|h| h.id), Some("s1".into()));
    }

    #[test]
    fn a_copy_that_is_another_show_on_tmdb_is_not_that_show() {
        let items = [
            item(ItemKind::Series, "s1", &[("Tvdb", "1000"), ("Tmdb", "5000")]),
            item(ItemKind::Series, "s2", &[("Tvdb", "1000")]),
            item(ItemKind::Series, "sequel", &[("Tvdb", "1000"), ("Tmdb", "6000")]),
            item(ItemKind::Series, "s3", &[("Tmdb", "5000")]),
        ];
        let idx = LibraryIndex::build(&items, |_| None);
        assert_eq!(idx.ids_of_show(5000), ["s1", "s2", "s3"]);
        assert_eq!(idx.ids_of_show(6000), ["s2", "sequel"]);
        assert_eq!(idx.ids_of_show(7), [""; 0]);
        let first_without = [items[1].clone(), items[0].clone(), items[3].clone()];
        assert_eq!(LibraryIndex::build(&first_without, |_| None).ids_of_show(5000), ["s2", "s1", "s3"]);
    }
}
