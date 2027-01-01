//! Finds AniList entries in the Jellyfin library.
//!
//! The library's series and movies are loaded once (with their provider ids)
//! and kept, so features that match many AniList entries at a time (the
//! airing row on Home, AniList lists) share one load. After a few minutes the
//! server is asked whether they changed, and only then they are loaded again.
//! What was watched may be older: ask for it where it is shown.
//!
//! A series matches an AniList id when Jellyfin already knows that AniList id
//! (AniList metadata plugin), or through the anime id lists' reverse lookup:
//! AniList -> TVDB (or TMDB) series and season.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jellyfin::{Client, Item, ItemKind, ItemsQuery, LibraryMark};
use trackers::simkl::{Catalog, ListItem};

use crate::library_mark;
use crate::lists::matching::{movie_or_show, replaced_by_hand};
use crate::match_fixes::Fixes;

/// How long a loaded library is used without asking whether it changed.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);
const KINDS: [ItemKind; 2] = [ItemKind::Series, ItemKind::Movie];
/// Items fetched per request.
const PAGE: u32 = 1000;
/// How many titles room is made for at once, whatever the server counts.
const MOST: usize = 200_000;

/// The library's series and movies, with provider ids. Each is found by its
/// ids without a look at the others: a list can have thousands of entries, and
/// so can the library.
#[derive(Debug, Clone, Default)]
pub struct LibraryIndex {
    items: Vec<Item>,
    /// Where each is in `items`, by its own id.
    by_id: HashMap<String, usize>,
    series_by: Ids,
    movies_by: Ids,
}

/// Places in [`LibraryIndex::items`]. Of titles that share an id, the first.
#[derive(Debug, Clone, Default)]
struct Ids {
    anilist: HashMap<u32, usize>,
    tvdb: HashMap<u32, usize>,
    tmdb: HashMap<u32, usize>,
    /// In lower case.
    imdb: HashMap<String, usize>,
}

/// A library series for an AniList entry.
#[derive(Debug, Clone, Copy)]
pub struct SeriesMatch<'a> {
    pub series: &'a Item,
    /// The season the entry starts, when the lists know it.
    pub season: Option<u32>,
}

struct Cached {
    key: String,
    /// When it was asked for, or whether it had changed.
    at: Instant,
    index: Arc<LibraryIndex>,
    mark: Option<LibraryMark>,
    /// When its favourites were asked for.
    asked: Instant,
    /// The titles whose favourite was changed here since, and when.
    pressed: HashMap<String, Instant>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

pub fn cache_key(client: &Client) -> String {
    let user = client.session().map(|s| s.user_id).unwrap_or_default();
    format!("{}|{user}", client.base_url())
}

/// [`library_now`], or while the server is away the library as it was.
pub async fn library(client: &Client) -> jellyfin::Result<Arc<LibraryIndex>> {
    let key = cache_key(client);
    let known = || CACHE.lock().ok()?.as_ref().filter(|c| c.key == key).map(|c| c.index.clone());
    if client.is_silent()
        && let Some(known) = known()
    {
        crate::again::note(&jellyfin::Error::NotRemembered);
        return Ok(known);
    }
    match library_now(client).await {
        Err(e) if e.is_away() && !e.is_certificate() => {
            crate::again::note(&e);
            known().ok_or(e)
        }
        answer => answer,
    }
}

/// The library index, loading it when there is none or it isn't right any more.
pub async fn library_now(client: &Client) -> jellyfin::Result<Arc<LibraryIndex>> {
    let key = cache_key(client);
    let mut mark = None;
    if let Ok(g) = CACHE.lock()
        && let Some(c) = g.as_ref()
        && c.key == key
    {
        if library_mark::is_fresh(c.at, FRESH_FOR) {
            return Ok(c.index.clone());
        }
        mark = c.mark.clone();
    }
    let asked = Instant::now();
    if let Some(mark) = mark
        && let Some(favourites) = library_mark::favourites_if_same(client, &mark).await
        && let Ok(mut g) = CACHE.lock()
        // Not forgotten or loaded by another meanwhile.
        && let Some(c) = g.as_mut().filter(|c| c.key == key && c.mark.as_ref() == Some(&mark))
    {
        c.note_favourites(&favourites, asked);
        c.at = asked;
        return Ok(c.index.clone());
    }
    let (index, mark) = load(client).await?;
    let index = Arc::new(index);
    if let Ok(mut g) = CACHE.lock() {
        *g = Some(Cached { key, at: asked, index: index.clone(), mark, asked, pressed: HashMap::new() });
    }
    Ok(index)
}

async fn load(client: &Client) -> jellyfin::Result<(LibraryIndex, Option<LibraryMark>)> {
    let mark = library_mark::take(client).await;
    let mut items = Vec::new();
    loop {
        let q = ItemsQuery { no_collections: true, ..ItemsQuery::new() };
        let q = q.types(KINDS).recursive(true).fields(["ProviderIds"]).page(items.len() as u32, PAGE);
        let page = client.items(&q).await?;
        let got = page.items.len();
        // All at once: growing by the page leaves room for thousands more.
        items.reserve_exact((page.total_record_count as usize).min(MOST).saturating_sub(items.len()));
        items.extend(page.items);
        if got < PAGE as usize || items.len() >= page.total_record_count as usize {
            break;
        }
    }
    Ok((LibraryIndex::new(items), mark))
}

impl Cached {
    /// Makes these the favourites, which were `asked` for then: one changed
    /// here since is newer, and so is what was asked for later. A copy that is
    /// in use is only made when there is a difference: the library can be big.
    fn note_favourites(&mut self, now: &HashSet<String>, asked: Instant) {
        if asked < self.asked {
            return;
        }
        self.asked = asked;
        self.pressed.retain(|_, at| *at >= asked);
        let wrong = |i: &&Item| crate::cards::is_favourite(i) != now.contains(&i.id) && !self.pressed.contains_key(&i.id);
        let changed: Vec<String> = self.index.items.iter().filter(wrong).map(|i| i.id.clone()).collect();
        if !changed.is_empty() {
            let index = Arc::make_mut(&mut self.index);
            changed.iter().for_each(|id| index.set_favourite(id, now.contains(id)));
        }
    }
}

/// As if the library was loaded some time ago.
#[cfg(test)]
pub(crate) fn grow_old() {
    if let Some(c) = CACHE.lock().unwrap().as_mut() {
        c.at = c.at.checked_sub(FRESH_FOR).unwrap();
    }
}

/// Loads the library anew next time.
pub fn forget() {
    if let Ok(mut g) = CACHE.lock() {
        *g = None;
    }
}

/// A title was added to the favourites or taken out: kept for the next time
/// cards are built.
pub fn set_favourite(id: &str, on: bool) {
    if let Ok(mut g) = CACHE.lock()
        && let Some(c) = g.as_mut()
        && c.index.get(id).is_some()
    {
        c.pressed.insert(id.to_string(), Instant::now());
        Arc::make_mut(&mut c.index).set_favourite(id, on);
    }
}

/// Whether a film or show is a favourite, as the library was last read. `None`
/// while that isn't known.
pub fn favourite(client: &Client, id: &str) -> Option<bool> {
    let cache = CACHE.lock().ok()?;
    let c = cache.as_ref().filter(|c| c.key == cache_key(client))?;
    c.index.get(id).map(crate::cards::is_favourite)
}

impl Ids {
    fn add(&mut self, item: &Item, at: usize) {
        let number = |name| item.provider_id(name).and_then(|v| v.trim().parse().ok());
        for (map, id) in [(&mut self.anilist, number("AniList")), (&mut self.tvdb, number("Tvdb")), (&mut self.tmdb, number("Tmdb"))] {
            if let Some(id) = id {
                map.entry(id).or_insert(at);
            }
        }
        if let Some(id) = item.provider_id("Imdb") {
            self.imdb.entry(id.trim().to_ascii_lowercase()).or_insert(at);
        }
    }
}

impl LibraryIndex {
    pub fn new(items: Vec<Item>) -> Self {
        let mut index = LibraryIndex::default();
        for (at, item) in items.iter().enumerate() {
            index.by_id.entry(item.id.clone()).or_insert(at);
            match item.kind {
                ItemKind::Series => index.series_by.add(item, at),
                ItemKind::Movie => index.movies_by.add(item, at),
                _ => {}
            }
        }
        index.items = items;
        index
    }

    /// All that a reader can tell, for comparing two.
    #[cfg(test)]
    pub(crate) fn told(&self) -> Vec<String> {
        let sorted = |ids: &Ids| {
            let mut all: Vec<_> = ids.tmdb.iter().chain(&ids.tvdb).chain(&ids.anilist).collect();
            all.sort();
            format!("{all:?}")
        };
        let title = |i: &Item| format!("{} {} {:?} {}", i.id, i.name, i.provider_ids.get("Tmdb"), crate::cards::is_favourite(i));
        self.items.iter().map(title).chain([sorted(&self.series_by), sorted(&self.movies_by)]).collect()
    }

    fn at(&self, at: Option<&usize>) -> Option<&Item> {
        self.items.get(*at?)
    }

    /// The library item with this id.
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.at(self.by_id.get(id))
    }

    fn set_favourite(&mut self, id: &str, on: bool) {
        for i in self.items.iter_mut().filter(|i| i.id == id) {
            i.user_data.get_or_insert_default().is_favorite = on;
        }
    }

    /// The library movie or series with TMDB id `tmdb`.
    pub fn by_tmdb(&self, kind: ItemKind, tmdb: u64) -> Option<&Item> {
        let ids = match kind {
            ItemKind::Movie => &self.movies_by,
            ItemKind::Series => &self.series_by,
            _ => return None,
        };
        self.at(ids.tmdb.get(&u32::try_from(tmdb).ok()?))
    }

    fn series(&self, id: &str) -> Option<&Item> {
        self.get(id).filter(|i| i.kind == ItemKind::Series)
    }

    /// The first library series that has one of these ids.
    fn same_show(&self, ids: &trackers::Ids) -> Option<&Item> {
        let by = |map: &HashMap<u32, usize>, id: Option<u64>| map.get(&u32::try_from(id?).ok()?).copied();
        let series = &self.series_by;
        let imdb = ids.imdb.as_ref().and_then(|id| series.imdb.get(&id.to_ascii_lowercase())).copied();
        let first = [by(&series.tvdb, ids.tvdb), by(&series.tmdb, ids.tmdb), imdb].into_iter().flatten().min();
        self.at(first.as_ref())
    }

    /// The library series for AniList series `anilist_id`, if any.
    pub fn series_for_anilist(&self, mapper: Option<&animemap::Mapper>, anilist_id: u64) -> Option<SeriesMatch<'_>> {
        crate::match_fixes::with(|fixes| self.series_for_anilist_with(mapper, anilist_id, fixes))
    }

    fn series_for_anilist_with(
        &self,
        mapper: Option<&animemap::Mapper>,
        anilist_id: u64,
        fixes: &Fixes,
    ) -> Option<SeriesMatch<'_>> {
        // Matched by hand (Fix match), then unless ruled out by hand.
        for (item, season) in fixes.titles_for(anilist_id) {
            if let Some(series) = self.series(&item) {
                return Some(SeriesMatch { series, season: Some(season) });
            }
        }
        self.automatic(mapper, anilist_id)
            .filter(|m| !fixes.ruled_out(&m.series.id, m.season, anilist_id))
    }

    /// The library series for a show or anime on the user's Simkl lists, if
    /// any.
    pub fn series_for_simkl(&self, mapper: Option<&animemap::Mapper>, item: &ListItem) -> Option<&Item> {
        crate::match_fixes::with(|fixes| self.series_for_simkl_with(mapper, item, fixes))
    }

    fn series_for_simkl_with(&self, mapper: Option<&animemap::Mapper>, item: &ListItem, fixes: &Fixes) -> Option<&Item> {
        // Matched by hand (Fix match), then unless matched to another by hand.
        let by_hand = fixes.titles_for_simkl(item.id).into_iter().find_map(|(id, _)| self.series(&id));
        if by_hand.is_some() {
            return by_hand;
        }
        let anilist = item.ids.anilist.filter(|_| item.catalog == Catalog::Anime);
        let by_anilist = || self.series_for_anilist_with(mapper, anilist?, fixes).map(|m| m.series);
        // The other ids of a special can be those of its show.
        let is_show = movie_or_show(item.catalog, item.anime_type.as_deref()) == Some(false);
        let by_ids = || self.same_show(&item.ids).filter(|_| is_show).filter(|s| !anilist.is_some_and(|a| fixes.ruled_out(&s.id, None, a)));
        by_anilist().or_else(by_ids).filter(|s| !replaced_by_hand(fixes, &s.id, item.id))
    }

    fn automatic(&self, mapper: Option<&animemap::Mapper>, anilist_id: u64) -> Option<SeriesMatch<'_>> {
        let id = u32::try_from(anilist_id).ok()?;
        // Jellyfin's own AniList id names the series' first season.
        if let Some(series) = self.at(self.series_by.anilist.get(&id)) {
            return Some(SeriesMatch { series, season: None });
        }
        let r = mapper?.series_for_anilist(id)?;
        if let Some(tvdb) = r.tvdb
            && let Some(series) = self.at(self.series_by.tvdb.get(&tvdb))
        {
            return Some(SeriesMatch { series, season: r.tvdb_season });
        }
        if let Some(tmdb) = r.tmdb
            && let Some(series) = self.at(self.series_by.tmdb.get(&tmdb))
        {
            return Some(SeriesMatch { series, season: r.tmdb_season });
        }
        None
    }
}

/// The AniList entry of a title by its TMDB id, its first season's for a show.
/// `None` when it isn't anime.
pub fn on_anilist(mapper: &animemap::Mapper, tmdb: u32, movie: bool) -> Option<u64> {
    if movie {
        return mapper.resolve_movie(Some(tmdb), None).map(u64::from);
    }
    let first = animemap::EpisodeQuery {
        tmdb_id: Some(tmdb),
        season: 1,
        episode: 1,
        absolute_episode: Some(1),
        numbering: animemap::Numbering::Tmdb,
        ..Default::default()
    };
    mapper.resolve_episode(&first).map(|t| u64::from(t.anilist_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(id: &str, ids: &[(&str, &str)]) -> Item {
        Item {
            id: id.into(),
            kind: ItemKind::Series,
            provider_ids: ids.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            ..Default::default()
        }
    }

    const XML: &str = r#"<anime-list>
  <anime anidbid="10" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="20" tvdbid="" defaulttvdbseason="" episodeoffset="" tmdbtv="7000" tmdbseason="1" tmdboffset="" tmdbid="" imdbid=""/>
</anime-list>"#;
    const JSON: &str = r#"[{"type":"TV","anidb_id":10,"anilist_id":110},{"type":"TV","anidb_id":20,"anilist_id":120}]"#;

    #[test]
    fn matches_corrected_by_hand_win() {
        use crate::match_fixes::{Choice, Fixes, Pick};
        let mapper = animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap();
        let lib = LibraryIndex::new(vec![series("a", &[]), series("b", &[("Tvdb", "1000")])]);
        let mut fixes = Fixes::default();
        let pick = |id| Some(Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None }));
        fixes.set_anilist("a", 1, pick(110), None);
        let m = lib.series_for_anilist_with(Some(&mapper), 110, &fixes).unwrap();
        assert_eq!((m.series.id.as_str(), m.season), ("a", Some(1)));
        // Season 2 of "b" is another entry now, so 110 isn't in the library.
        let mut fixes = Fixes::default();
        fixes.set_anilist("b", 2, pick(999), Some(110));
        assert!(lib.series_for_anilist_with(Some(&mapper), 110, &fixes).is_none());
        assert_eq!(lib.series_for_anilist_with(Some(&mapper), 999, &fixes).unwrap().series.id, "b");
    }

    fn on_simkl(catalog: Catalog, kind: Option<&str>, ids: serde_json::Value) -> ListItem {
        serde_json::from_value(serde_json::json!({
            "id": 70, "catalog": catalog, "list": "watching", "title": "", "anime_type": kind, "ids": ids, "watched": 0, "total": 0, "not_aired": 0
        }))
        .unwrap()
    }

    #[test]
    fn simkls_titles_by_their_ids() {
        use serde_json::json;
        let mapper = animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap();
        let lib = LibraryIndex::new(vec![series("a", &[("Tvdb", "1000")]), series("b", &[("Tmdb", "5")]), series("c", &[("Imdb", "tt09")])]);
        let find = |catalog, kind, ids| {
            let item = on_simkl(catalog, kind, ids);
            lib.series_for_simkl_with(Some(&mapper), &item, &Fixes::default()).map(|s| s.id.clone())
        };
        assert_eq!(find(Catalog::Tv, None, json!({ "tmdb": 5 })).as_deref(), Some("b"));
        assert_eq!(find(Catalog::Tv, None, json!({ "imdb": "TT09" })).as_deref(), Some("c"));
        assert_eq!(find(Catalog::Tv, None, json!({ "tvdb": 1 })), None);
        assert_eq!(find(Catalog::Anime, Some("tv"), json!({ "anilist": 110 })).as_deref(), Some("a"), "through the lists");
        assert_eq!(find(Catalog::Anime, Some("special"), json!({ "tmdb": 5 })), None, "its show's id");
    }

    #[test]
    fn simkls_titles_corrected_by_hand() {
        use crate::match_fixes::{Choice, Pick, SimklChoice};
        let lib = LibraryIndex::new(vec![series("a", &[]), series("b", &[("Tmdb", "5")])]);
        let item = on_simkl(Catalog::Tv, None, serde_json::json!({ "tmdb": 5 }));
        let find = |fixes: &Fixes| lib.series_for_simkl_with(None, &item, fixes).map(|s| s.id.clone());
        let whole = |id| Some(SimklChoice { choice: Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None }), seasonal: false });
        let mut fixes = Fixes::default();
        fixes.set_simkl("a", 0, whole(70));
        assert_eq!(find(&fixes).as_deref(), Some("a"));
        let mut fixes = Fixes::default();
        fixes.set_simkl("b", 0, whole(71));
        assert_eq!(find(&fixes), None, "that show is another one");
    }

    #[test]
    fn matches_by_anilist_id_then_lists() {
        let mapper = animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap();
        let lib = LibraryIndex::new(vec![
            series("a", &[("AniList", "5")]),
            series("b", &[("Tvdb", "1000")]),
            series("c", &[("tmdb", " 7000 ")]),
            Item { id: "m".into(), kind: ItemKind::Movie, provider_ids: [("AniList".into(), "9".into())].into(), ..Default::default() },
            ]);
        let m = lib.series_for_anilist(Some(&mapper), 5).unwrap();
        assert_eq!((m.series.id.as_str(), m.season), ("a", None));
        let m = lib.series_for_anilist(Some(&mapper), 110).unwrap();
        assert_eq!((m.series.id.as_str(), m.season), ("b", Some(2)));
        let m = lib.series_for_anilist(Some(&mapper), 120).unwrap();
        assert_eq!((m.series.id.as_str(), m.season), ("c", Some(1)));
        // Movies don't match as series; unknown ids and no lists give nothing.
        assert!(lib.series_for_anilist(Some(&mapper), 9).is_none());
        assert!(lib.series_for_anilist(None, 110).is_none());
        assert!(lib.series_for_anilist(Some(&mapper), 999).is_none());
    }

    /// Two copies of a show in two libraries, and a movie with a show's number.
    #[test]
    fn of_titles_that_share_an_id_the_first_counts() {
        let movie = Item { kind: ItemKind::Movie, ..series("m", &[("Tmdb", "5"), ("Tvdb", "6")]) };
        let lib = LibraryIndex::new(vec![movie, series("a", &[("Tmdb", "5")]), series("b", &[("Tmdb", "5"), ("Tvdb", "6")]), series("c", &[("Imdb", "TT09")])]);
        let id = |item: Option<&Item>| item.map(|i| i.id.clone());
        assert_eq!(id(lib.by_tmdb(ItemKind::Movie, 5)).as_deref(), Some("m"));
        assert_eq!(id(lib.by_tmdb(ItemKind::Series, 5)).as_deref(), Some("a"));
        // The first that has any of the ids, not the first of the ids.
        let ids = |v| serde_json::from_value::<trackers::Ids>(v).unwrap();
        assert_eq!(id(lib.same_show(&ids(serde_json::json!({ "tvdb": 6, "tmdb": 5 })))).as_deref(), Some("a"));
        assert_eq!(id(lib.same_show(&ids(serde_json::json!({ "imdb": "tt09" })))).as_deref(), Some("c"));
        assert_eq!(id(lib.same_show(&ids(serde_json::json!({ "tvdb": 7 })))), None);
    }

    #[test]
    fn a_changed_favourite_is_kept() {
        let mut lib = LibraryIndex::new(vec![series("a", &[]), series("b", &[])]);
        lib.set_favourite("a", true);
        let on = |l: &LibraryIndex, id: &str| l.get(id).and_then(|i| i.user_data.as_ref()).is_some_and(|u| u.is_favorite);
        assert!(on(&lib, "a") && !on(&lib, "b"));
        lib.set_favourite("a", false);
        assert!(!on(&lib, "a"));
    }
}
