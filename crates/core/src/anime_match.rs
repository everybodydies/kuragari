//! Finds AniList entries in the Jellyfin library.
//!
//! The library's series and movies are loaded once (with their provider ids)
//! and kept for a few minutes, so features that match many AniList entries
//! at a time (the airing row on Home, AniList lists) share one load.
//!
//! A series matches an AniList id when Jellyfin already knows that AniList id
//! (AniList metadata plugin), or through the anime id lists' reverse lookup:
//! AniList -> TVDB (or TMDB) series and season.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jellyfin::{Client, Item, ItemKind, ItemsQuery};
use trackers::simkl::{Catalog, ListItem};

use crate::lists::matching::{movie_or_show, replaced_by_hand};
use crate::match_fixes::Fixes;

/// How long a loaded library stays fresh.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);
/// Items fetched per request.
const PAGE: u32 = 1000;

/// The library's series and movies, with provider ids.
#[derive(Debug, Clone, Default)]
pub struct LibraryIndex {
    pub items: Vec<Item>,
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
    at: Instant,
    index: Arc<LibraryIndex>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

pub fn cache_key(client: &Client) -> String {
    let user = client.session().map(|s| s.user_id).unwrap_or_default();
    format!("{}|{user}", client.base_url())
}

/// The library index, loading it when there is none or it is stale.
pub async fn library(client: &Client) -> jellyfin::Result<Arc<LibraryIndex>> {
    let key = cache_key(client);
    if let Ok(g) = CACHE.lock()
        && let Some(c) = g.as_ref()
        && c.key == key
        && c.at.elapsed() < FRESH_FOR
    {
        return Ok(c.index.clone());
    }
    let mut items = Vec::new();
    loop {
        let q = ItemsQuery::new()
            .types([ItemKind::Series, ItemKind::Movie])
            .recursive(true)
            .fields(["ProviderIds"])
            .page(items.len() as u32, PAGE);
        let page = client.items(&q).await?;
        let got = page.items.len();
        items.extend(page.items);
        if got < PAGE as usize || items.len() >= page.total_record_count as usize {
            break;
        }
    }
    let index = Arc::new(LibraryIndex { items });
    if let Ok(mut g) = CACHE.lock() {
        *g = Some(Cached { key, at: Instant::now(), index: index.clone() });
    }
    Ok(index)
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

fn provider_is(item: &Item, name: &str, id: u32) -> bool {
    item.provider_id(name)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .is_some_and(|v| v == id)
}

/// Whether a library series has one of these ids.
fn same_show(series: &Item, ids: &trackers::Ids) -> bool {
    let has = |name, id: Option<u64>| id.and_then(|n| u32::try_from(n).ok()).is_some_and(|n| provider_is(series, name, n));
    let imdb = |id: &String| series.provider_id("Imdb").is_some_and(|v| v.trim().eq_ignore_ascii_case(id));
    has("Tvdb", ids.tvdb) || has("Tmdb", ids.tmdb) || ids.imdb.as_ref().is_some_and(imdb)
}

impl LibraryIndex {
    /// The library item with this id.
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn set_favourite(&mut self, id: &str, on: bool) {
        for i in self.items.iter_mut().filter(|i| i.id == id) {
            i.user_data.get_or_insert_default().is_favorite = on;
        }
    }

    /// The library movie or series with TMDB id `tmdb`.
    pub fn by_tmdb(&self, kind: ItemKind, tmdb: u64) -> Option<&Item> {
        let id = u32::try_from(tmdb).ok()?;
        self.items.iter().find(|i| i.kind == kind && provider_is(i, "Tmdb", id))
    }

    fn series(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.kind == ItemKind::Series)
    }

    /// The library series for AniList series `anilist_id`, if any.
    pub fn series_for_anilist(&self, mapper: Option<&animemap::Mapper>, anilist_id: u64) -> Option<SeriesMatch<'_>> {
        self.series_for_anilist_with(mapper, anilist_id, &crate::match_fixes::with(Clone::clone))
    }

    fn series_for_anilist_with(
        &self,
        mapper: Option<&animemap::Mapper>,
        anilist_id: u64,
        fixes: &Fixes,
    ) -> Option<SeriesMatch<'_>> {
        // Matched by hand (Fix match), then unless ruled out by hand.
        for (item, season) in fixes.titles_for(anilist_id) {
            if let Some(series) = self.series().find(|s| s.id == item) {
                return Some(SeriesMatch { series, season: Some(season) });
            }
        }
        self.automatic(mapper, anilist_id)
            .filter(|m| !fixes.ruled_out(&m.series.id, m.season, anilist_id))
    }

    /// The library series for a show or anime on the user's Simkl lists, if
    /// any.
    pub fn series_for_simkl(&self, mapper: Option<&animemap::Mapper>, item: &ListItem) -> Option<&Item> {
        self.series_for_simkl_with(mapper, item, &crate::match_fixes::with(Clone::clone))
    }

    fn series_for_simkl_with(&self, mapper: Option<&animemap::Mapper>, item: &ListItem, fixes: &Fixes) -> Option<&Item> {
        // Matched by hand (Fix match), then unless matched to another by hand.
        let by_hand = fixes.titles_for_simkl(item.id).into_iter().find_map(|(id, _)| self.series().find(|s| s.id == id));
        if by_hand.is_some() {
            return by_hand;
        }
        let anilist = item.ids.anilist.filter(|_| item.catalog == Catalog::Anime);
        let by_anilist = || self.series_for_anilist_with(mapper, anilist?, fixes).map(|m| m.series);
        // The other ids of a special can be those of its show.
        let is_show = movie_or_show(item.catalog, item.anime_type.as_deref()) == Some(false);
        let by_ids = || self.series().find(|s| is_show && same_show(s, &item.ids)).filter(|s| !anilist.is_some_and(|a| fixes.ruled_out(&s.id, None, a)));
        by_anilist().or_else(by_ids).filter(|s| !replaced_by_hand(fixes, &s.id, item.id))
    }

    fn automatic(&self, mapper: Option<&animemap::Mapper>, anilist_id: u64) -> Option<SeriesMatch<'_>> {
        let id = u32::try_from(anilist_id).ok()?;
        // Jellyfin's own AniList id names the series' first season.
        if let Some(series) = self.series().find(|s| provider_is(s, "AniList", id)) {
            return Some(SeriesMatch { series, season: None });
        }
        let r = mapper?.series_for_anilist(id)?;
        if let Some(tvdb) = r.tvdb
            && let Some(series) = self.series().find(|s| provider_is(s, "Tvdb", tvdb))
        {
            return Some(SeriesMatch { series, season: r.tvdb_season });
        }
        if let Some(tmdb) = r.tmdb
            && let Some(series) = self.series().find(|s| provider_is(s, "Tmdb", tmdb))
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
        let lib = LibraryIndex { items: vec![series("a", &[]), series("b", &[("Tvdb", "1000")])] };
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
        let lib = LibraryIndex { items: vec![series("a", &[("Tvdb", "1000")]), series("b", &[("Tmdb", "5")]), series("c", &[("Imdb", "tt09")])] };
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
        let lib = LibraryIndex { items: vec![series("a", &[]), series("b", &[("Tmdb", "5")])] };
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
        let lib = LibraryIndex {
            items: vec![
                series("a", &[("AniList", "5")]),
                series("b", &[("Tvdb", "1000")]),
                series("c", &[("tmdb", " 7000 ")]),
                Item { id: "m".into(), kind: ItemKind::Movie, provider_ids: [("AniList".into(), "9".into())].into(), ..Default::default() },
            ],
        };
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

    #[test]
    fn a_changed_favourite_is_kept() {
        let mut lib = LibraryIndex { items: vec![series("a", &[]), series("b", &[])] };
        lib.set_favourite("a", true);
        let on = |l: &LibraryIndex, id: &str| l.get(id).and_then(|i| i.user_data.as_ref()).is_some_and(|u| u.is_favorite);
        assert!(on(&lib, "a") && !on(&lib, "b"));
        lib.set_favourite("a", false);
        assert!(!on(&lib, "a"));
    }
}
