//! Where a list's titles are in the library.

use trackers::Ids;
use trackers::anilist::{ListEntry, ListMedia, ListStatus};
use trackers::simkl::{Catalog, ListItem};

use super::library::SeasonAt;
use super::season_of::of_anime;
use super::{Bucket, EntryId, Kind, LibHit, LibraryIndex, Of, Request, Row, Target, names};
use crate::match_fixes::{self, Choice, Fixes};

/// Whether a title of Simkl's is a movie, also an anime one.
pub fn is_movie(catalog: Catalog, anime_type: Option<&str>) -> bool {
    catalog == Catalog::Movie || anime_type == Some("movie")
}

/// Whether a title of Simkl's is a movie (true) or a show; `None` for an OVA
/// or special, which is neither.
pub fn movie_or_show(catalog: Catalog, anime_type: Option<&str>) -> Option<bool> {
    match (catalog, anime_type) {
        (c, t) if is_movie(c, t) => Some(true),
        (Catalog::Tv, _) | (Catalog::Anime, None | Some("tv" | "ona")) => Some(false),
        _ => None,
    }
}

/// How Seerr knows a title of Simkl's: "movie" or "tv", and the TMDB id. An
/// OVA or special has the TMDB id of neither a show nor a film for sure, so it
/// can't be requested.
pub fn request_target(catalog: Catalog, anime_type: Option<&str>, ids: &Ids) -> Option<(&'static str, i32)> {
    let media = if movie_or_show(catalog, anime_type)? { "movie" } else { "tv" };
    Some((media, ids.tmdb.and_then(|t| i32::try_from(t).ok())?))
}

/// TVDB / TMDB ids and provider season of a series entry, from the lists.
fn series_ids(mapper: &animemap::Mapper, anilist: u32) -> Option<(Option<u32>, Option<u32>, Option<u32>)> {
    let s = mapper.series_for_anilist(anilist)?;
    Some((s.tvdb, s.tmdb, s.tvdb_season.or(s.tmdb_season)))
}

/// Where an entry is in the library, and how to request it if it isn't.
fn match_entry(entry: &ListEntry, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> (Option<LibHit>, Target, Option<u32>) {
    match_media(&entry.media, library, mapper)
}

/// Where an anime is in the library, how to request it, and its season.
pub fn match_media(media: &ListMedia, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> (Option<LibHit>, Target, Option<u32>) {
    let (hit, target, season) = match_automatic(media, library, mapper);
    match_fixes::with(|fixes| {
        // Matched by hand (Fix match on the details page), then unless ruled
        // out by hand.
        for (id, n) in fixes.titles_for(media.id) {
            if let Some(h) = library.hits.iter().find(|h| h.id == id) {
                return (Some(h.clone()), target.clone(), Some(n).filter(|n| *n > 1));
            }
        }
        let hit = hit.filter(|h| {
            let n = if h.kind == "movie" { Some(0) } else { season };
            !fixes.ruled_out(&h.id, n, media.id)
        });
        (hit, target, season)
    })
}

fn match_automatic(media: &ListMedia, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> (Option<LibHit>, Target, Option<u32>) {
    let at = SeasonAt::of(mapper, media.id);
    let direct = library.with_season(library.by_anilist.get(&media.id), &at);
    let Some(mapper) = mapper else {
        return (direct, Target::Search, None);
    };
    let Ok(anilist) = u32::try_from(media.id) else {
        return (direct, Target::Search, None);
    };
    let movie = mapper.movie_for_anilist(anilist);
    let series = series_ids(mapper, anilist);
    let season = series.and_then(|s| s.2).filter(|s| *s > 1);

    let by_movie = || {
        let m = movie.as_ref()?;
        m.tmdb
            .iter()
            .find_map(|t| library.hit(library.by_tmdb_movie.get(t)))
            // The lists give a later season and a special the IMDb id of their
            // show.
            .or_else(|| m.imdb.iter().find_map(|i| library.with_season(library.by_imdb.get(&i.to_ascii_lowercase()), &at)))
    };
    let by_series = || {
        let (tvdb, tmdb, _) = series?;
        tvdb.and_then(|t| library.with_season(library.by_tvdb.get(&t), &at))
            .or_else(|| tmdb.and_then(|t| library.with_season(library.by_tmdb_tv.get(&t), &at)))
    };
    // A franchise's series stands in only for its TV-like entries: an OVA,
    // special or film of a show you have is not in the library because the
    // show is (the lists give those no season of their own).
    let series_like = !matches!(media.format.as_deref(), Some("MOVIE" | "OVA" | "SPECIAL" | "MUSIC"));
    let hit = if media.is_movie() {
        direct.or_else(by_movie)
    } else if series_like {
        direct.or_else(by_series).or_else(by_movie)
    } else {
        direct.or_else(by_movie)
    };

    let movie_tmdb = movie.as_ref().and_then(|m| m.tmdb.first()).and_then(|t| i32::try_from(*t).ok());
    let tv_tmdb = series.and_then(|s| s.1).and_then(|t| i32::try_from(t).ok());
    let target = match (media.is_movie(), movie_tmdb, tv_tmdb) {
        (true, Some(id), _) | (false, Some(id), None) => Target::movie(id),
        (_, _, Some(id)) => Target::tv(id, of_anime(Some(mapper), Some(media.id), id.unsigned_abs())),
        _ => Target::Search,
    };
    (hit, target, season)
}

pub fn rows_of(entries: Vec<ListEntry>, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> Vec<Row> {
    entries
        .into_iter()
        .filter_map(|e| {
            let status = e.status?;
            let (hit, target, season) = match_entry(&e, library, mapper);
            let media = e.media;
            Some(Row {
                entry: EntryId::AniList(media.id),
                anilist: None,
                simkl: None,
                kind: Kind::Anime,
                bucket: Bucket::of(status),
                rewatching: status == ListStatus::Repeating,
                title: media.title.display().unwrap_or("Untitled").to_string(),
                also: names(&media.title).map(str::to_owned).collect(),
                year: media.year(),
                movie: media.is_movie(),
                cover: media.cover_url().map(str::to_owned),
                airing: media.status.clone(),
                episodes: media.episodes.filter(|n| *n > 0),
                progress: e.progress.unwrap_or(0),
                score: e.score.filter(|s| *s > 0),
                average: media.average_score,
                updated_at: e.updated_at.unwrap_or(0),
                season,
                hit,
                target,
                request: Request::Missing,
                unchecked: false,
            })
        })
        .collect()
}

/// An anime's format as AniList names it, which the matching goes by.
pub fn format_of(anime_type: Option<&str>) -> Option<String> {
    Some(match anime_type? {
        "music video" => "MUSIC".to_owned(),
        t => t.to_uppercase(),
    })
}

/// Where a title is in the library, how to request it, and its season.
fn match_item(item: &ListItem, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> (Option<LibHit>, Target, Option<u32>) {
    match_title(item.catalog, item.id, item.anime_type.as_deref(), &item.ids, library, mapper)
}

/// The same for any title of Simkl's. `kind`: its `anime_type`.
pub fn match_title(
    catalog: Catalog,
    simkl: u64,
    kind: Option<&str>,
    ids: &Ids,
    library: &LibraryIndex,
    mapper: Option<&animemap::Mapper>,
) -> (Option<LibHit>, Target, Option<u32>) {
    // An anime's AniList id places it by season, as in the AniList lists.
    let (hit, target, season) = match ids.anilist.filter(|_| catalog == Catalog::Anime) {
        Some(id) => {
            let media = ListMedia { id, format: format_of(kind), ..Default::default() };
            match_media(&media, library, mapper)
        }
        None => (None, Target::Search, None),
    };
    let own = request_target(catalog, kind, ids).map(|(media_type, id)| match media_type {
        "movie" => Target::movie(id),
        _ if catalog == Catalog::Anime => Target::tv(id, of_anime(mapper, ids.anilist, id.unsigned_abs())),
        _ => Target::tv(id, Of::Show),
    });
    let target = match target {
        Target::Search => own.unwrap_or(Target::Search),
        known => known,
    };
    match_fixes::with(|fixes| {
        // Matched by hand on Simkl's side goes before everything else.
        let by_hand = fixes.titles_for_simkl(simkl).into_iter().find_map(|(id, n)| {
            let hit = library.hits.iter().find(|h| h.id == id)?;
            Some((hit.clone(), Some(n).filter(|n| *n > 1)))
        });
        if let Some((hit, season)) = by_hand {
            return (Some(hit), target, season);
        }
        let hit = hit.or_else(|| {
            let at = match (catalog, ids.anilist) {
                (Catalog::Anime, Some(id)) => SeasonAt::of(mapper, id),
                (Catalog::Anime, None) => SeasonAt::unnamed(mapper),
                _ => SeasonAt::default(),
            };
            library.find(fixes, movie_or_show(catalog, kind), ids, &at)
        });
        (hit.filter(|h| !replaced_by_hand(fixes, &h.id, simkl)), target, season)
    })
}

/// The user matched all of `title` to another entry than `simkl`, or to none.
/// A match for one season says nothing about the entries of the others, or of
/// that season's second half.
pub(crate) fn replaced_by_hand(fixes: &Fixes, title: &str, simkl: u64) -> bool {
    fixes.simkl(title, 0).is_some_and(|c| !c.seasonal && !matches!(c.choice, Choice::Use(p) if p.id == simkl))
}

/// "2026-11-20T20:00:00Z" in Unix seconds.
fn seconds(at: Option<&str>) -> Option<i64> {
    crate::dates::unix(at?)
}

pub fn row_of(item: ListItem, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> Row {
    let (hit, target, season) = match_item(&item, library, mapper);
    let updated_at = [&item.added_at, &item.last_watched_at, &item.rated_at].into_iter().filter_map(|t| seconds(t.as_deref())).max();
    let airing = match (item.total, item.not_aired) {
        (_, 0) => None,
        (total, left) if left >= total => Some("NOT_YET_RELEASED".to_owned()),
        _ => Some("RELEASING".to_owned()),
    };
    Row {
        entry: EntryId::Simkl(item.catalog, item.id),
        anilist: item.ids.anilist.filter(|_| item.catalog == Catalog::Anime),
        simkl: None,
        kind: match item.catalog {
            Catalog::Movie => Kind::Movie,
            Catalog::Tv => Kind::Show,
            Catalog::Anime => Kind::Anime,
        },
        bucket: item.list.into(),
        rewatching: false,
        year: item.year.and_then(|y| i32::try_from(y).ok()),
        airing,
        movie: movie_or_show(item.catalog, item.anime_type.as_deref()) == Some(true),
        progress: item.watched,
        episodes: Some(item.total).filter(|n| *n > 0),
        // The lists come without it: `scores` has it.
        average: None,
        score: item.rating.map(|r| u32::from(r) * 10),
        updated_at: updated_at.unwrap_or(0),
        season,
        cover: item.poster_url(),
        title: item.title,
        also: Vec::new(),
        hit,
        target,
        request: Request::Missing,
        unchecked: false,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Instant;
    use jellyfin::{Item, ItemKind};
    use trackers::simkl::ListName;
    use super::*;

    fn in_library(kind: ItemKind, id: &str, (service, there): (&str, &str)) -> Item {
        Item { id: id.into(), kind, provider_ids: [(service.to_owned(), there.to_owned())].into(), ..Default::default() }
    }

    fn entry(id: u64, format: &str) -> ListEntry {
        serde_json::from_value(serde_json::json!({
            "id": id, "status": "PLANNING", "progress": 0, "updatedAt": 1,
            "media": { "id": id, "episodes": 12, "format": format, "title": { "romaji": "X" } }
        }))
        .unwrap()
    }

    #[test]
    fn matching_by_series_and_movie() {
        let xml = r#"<anime-list>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="5000" tmdbseason="2" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="13" tvdbid="1000" defaulttvdbseason="0" episodeoffset="4" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="14" tvdbid="2000" defaulttvdbseason="1" episodeoffset="" tmdbtv="6000" tmdbseason="1" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="60" tvdbid="movie" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="900" imdbid=""/>
</anime-list>"#;
        let json = r#"[
  {"type":"TV","anidb_id":12,"anilist_id":112},
  {"type":"OVA","anidb_id":13,"anilist_id":113},
  {"type":"TV","anidb_id":14,"anilist_id":114},
  {"type":"MOVIE","anidb_id":60,"anilist_id":160}
]"#;
        let mapper = animemap::Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap();
        let items = [in_library(ItemKind::Series, "s1", ("Tvdb", "1000")), in_library(ItemKind::Movie, "m1", ("Tmdb", "900"))];
        let lib = LibraryIndex::build(&items, |_| None);
        let m = Some(&mapper);

        let (hit, target, season) = match_entry(&entry(112, "TV"), &lib, m);
        assert_eq!(hit.map(|h| h.id), Some("s1".into()), "second season of a show you have");
        assert_eq!(season, Some(2));
        assert_eq!(target, Target::tv(5000, Of::Season(2)));

        let (hit, _, _) = match_entry(&entry(113, "OVA"), &lib, m);
        assert_eq!(hit, None, "an OVA isn't owned because its show is");

        let (hit, target, _) = match_entry(&entry(114, "TV"), &lib, m);
        assert_eq!(hit, None);
        assert_eq!(target, Target::tv(6000, Of::Season(1)));

        let (hit, target, _) = match_entry(&entry(160, "MOVIE"), &lib, m);
        assert_eq!(hit.map(|h| h.kind), Some("movie"));
        assert_eq!(target, Target::movie(900));

        // Unknown to the lists, and no mapper at all: only Search is left.
        assert_eq!(match_entry(&entry(999, "TV"), &lib, m).1, Target::Search);
        assert_eq!(match_entry(&entry(112, "TV"), &lib, None).0, None);
    }

    #[test]
    fn a_season_that_is_not_there_is_not_another_one() {
        // One show whose seasons are AniList's 111, 112 and 113; Simkl knows
        // them by the same TVDB id.
        let xml = r#"<anime-list>
  <anime anidbid="11" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="5000" tmdbseason="2" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="13" tvdbid="1000" defaulttvdbseason="3" episodeoffset="12" tmdbtv="5000" tmdbseason="2" tmdboffset="12" tmdbid="" imdbid=""/>
</anime-list>"#;
        let json = r#"[{"type":"TV","anidb_id":11,"anilist_id":111},{"type":"TV","anidb_id":12,"anilist_id":112},{"type":"TV","anidb_id":13,"anilist_id":113}]"#;
        let mapper = animemap::Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap();
        let show = |id: &str, more: &[(&str, &str)]| {
            let mut show = in_library(ItemKind::Series, id, ("Tvdb", "1000"));
            show.provider_ids.extend(more.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            show
        };
        let season = |of: &str, n: Option<i32>| Item { kind: ItemKind::Season, series_id: Some(of.into()), index_number: n, ..Default::default() };
        let there = |shows: &[Item], seasons: &[Item]| {
            let mut lib = LibraryIndex::build(shows, |_| None);
            lib.note_seasons(shows, seasons);
            let on = |id: u64| {
                let anilist = match_entry(&entry(id, "TV"), &lib, Some(&mapper)).0.map(|h| h.id);
                let ids = Ids { anilist: Some(id), tvdb: Some(1000), ..Ids::default() };
                let simkl = match_title(Catalog::Anime, 7, Some("tv"), &ids, &lib, Some(&mapper)).0.map(|h| h.id);
                assert_eq!(anilist, simkl, "both services agree on {id}");
                anilist.unwrap_or_default()
            };
            [on(111), on(112), on(113)]
        };
        let one = [show("s", &[])];
        assert_eq!(there(&one, &[season("s", Some(2))]), ["", "s", "s"], "only the second, which TMDB has the third in");
        assert_eq!(there(&one, &[season("s", Some(1)), season("s", Some(0))]), ["s", "", ""], "only the first");
        assert_eq!(there(&one, &[]), ["s", "s", "s"], "the seasons couldn't be read");
        assert_eq!(there(&one, &[season("s", Some(2)), season("s", None)]), ["s", "s", "s"], "one that could be any");

        // Its second season is in another folder, which the server shows as
        // part of the first.
        let named = |mut i: Item| {
            (i.name, i.series_name) = ("X".into(), Some("X".into()));
            i
        };
        assert_eq!(there(&[named(show("s", &[]))], &[named(season("s", Some(1))), named(season("hidden", Some(2)))]), ["s", "s", "s"]);
        // A film that shares an id with the show isn't one of its seasons.
        let mut film = in_library(ItemKind::Movie, "film", ("Imdb", "tt1"));
        film.provider_ids.insert("AniList".into(), "112".into());
        assert_eq!(there(&[show("s", &[("Imdb", "tt1")]), film], &[season("s", Some(2))])[0], "");

        // Jellyfin has the show under its first season's AniList id.
        assert_eq!(there(&[show("s", &[("AniList", "111")])], &[season("s", Some(2))]), ["", "s", "s"]);
        // Each season is a show of its own there, and counts from 1.
        let own = [show("a", &[("AniList", "111")]), show("b", &[("AniList", "112")])];
        assert_eq!(there(&own, &[season("a", Some(1)), season("b", Some(1))]), ["a", "b", ""]);
        assert_eq!(there(&own[1..], &[season("b", Some(1))]), ["", "b", ""], "its first season isn't the show's");
        assert_eq!(there(&own[1..], &[season("b", Some(1)), season("b", Some(2))]), ["b", "b", "b"], "all of it, under a later one's id");
        // The seasons are in two libraries.
        let two = [show("a", &[]), show("b", &[])];
        assert_eq!(there(&two, &[season("a", Some(1)), season("b", Some(2))]), ["a", "b", "b"]);
    }

    /// IMDb has one id for a show, and the lists give it to each season and
    /// special (Black Clover).
    #[test]
    fn a_shared_imdb_id_is_not_another_season() {
        let xml = r#"<anime-list>
  <anime anidbid="10" tvdbid="1000" defaulttvdbseason="0" tmdbtv="5000" tmdbseason="0"/>
  <anime anidbid="11" tvdbid="1000" defaulttvdbseason="1" tmdbtv="5000" tmdbseason="1"/>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" tmdbtv="5000" tmdbseason="2"/>
  <anime anidbid="13" tvdbid="movie" tmdbid="900" imdbid="tt0000013"/>
</anime-list>"#;
        let json = r#"[{"type":"OVA","anidb_id":10,"anilist_id":110,"imdb_id":["tt7441658"]},{"type":"TV","anidb_id":11,"anilist_id":111,"imdb_id":["tt7441658"]},
            {"type":"TV","anidb_id":12,"anilist_id":112,"imdb_id":["tt7441658"]},{"type":"MOVIE","anidb_id":13,"anilist_id":113,"imdb_id":["tt0000013"]}]"#;
        let mapper = animemap::Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap();
        let there = |ids: &[(&str, &str)], seasons: &[i32]| {
            let mut show = in_library(ItemKind::Series, "s", ("Imdb", "tt7441658"));
            show.provider_ids.extend(ids.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            let items = [show, in_library(ItemKind::Movie, "film", ("Imdb", "tt0000013"))];
            let mut lib = LibraryIndex::build(&items, |_| None);
            let seasons: Vec<Item> = seasons.iter().map(|n| Item { kind: ItemKind::Season, series_id: Some("s".into()), index_number: Some(*n), ..Default::default() }).collect();
            lib.note_seasons(&items, &seasons);
            let has = |(id, format, kind): &(u64, &str, &str)| {
                let anilist = match_entry(&entry(*id, format), &lib, Some(&mapper)).0.is_some();
                let ids = Ids { anilist: Some(*id), imdb: Some(if *id == 113 { "tt0000013" } else { "tt7441658" }.into()), ..Ids::default() };
                let simkl = match_title(Catalog::Anime, 7, Some(kind), &ids, &lib, Some(&mapper)).0.is_some();
                assert_eq!(anilist, simkl, "both services agree on {id}");
                anilist
            };
            [(110, "SPECIAL", "special"), (111, "TV", "tv"), (112, "TV", "tv"), (113, "MOVIE", "movie")].iter().filter(|e| has(e)).map(|e| e.0).collect::<Vec<_>>()
        };
        for ids in [&[("Tvdb", "1000"), ("Tmdb", "5000")][..], &[]] {
            assert_eq!(there(ids, &[1]), [111, 113]);
            assert_eq!(there(ids, &[1, 2]), [111, 112, 113]);
            assert_eq!(there(ids, &[0, 2]), [110, 112, 113]);
        }
    }

    /// One show in three seasons on TVDB, the last in two parts, that is one
    /// long season on TMDB; AniList's 211 to 214. 215 is a web special.
    fn long_season() -> animemap::Mapper {
        let xml = r#"<anime-list>
  <anime anidbid="21" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset=""/>
  <anime anidbid="22" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="25"/>
  <anime anidbid="23" tvdbid="1000" defaulttvdbseason="3" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="50"/>
  <anime anidbid="24" tvdbid="1000" defaulttvdbseason="3" episodeoffset="12" tmdbtv="5000" tmdbseason="1" tmdboffset="62"/>
  <anime anidbid="25" tvdbid="1000" defaulttvdbseason="0" episodeoffset="3" tmdbtv="5000" tmdbseason="0" tmdboffset="3"/>
</anime-list>"#;
        let json: Vec<_> = (21..=25).map(|n| serde_json::json!({ "type": "TV", "anidb_id": n, "anilist_id": 190 + n })).collect();
        animemap::Mapper::from_slices(&serde_json::to_vec(&json).unwrap(), xml.as_bytes()).unwrap()
    }

    /// Which of `ids` both services find in a library with one such show.
    fn found(lib: &LibraryIndex, mapper: &animemap::Mapper, ids: &[u64]) -> Vec<u64> {
        let there = |id: &u64| {
            let anilist = match_entry(&entry(*id, "ONA"), lib, Some(mapper)).0.is_some();
            let ids = Ids { anilist: Some(*id), tvdb: Some(1000), tmdb: Some(5000), ..Ids::default() };
            let simkl = match_title(Catalog::Anime, 7, Some("tv"), &ids, lib, Some(mapper)).0.is_some();
            assert_eq!(anilist, simkl, "both services agree on {id}");
            anilist
        };
        ids.iter().copied().filter(there).collect()
    }

    fn the_show() -> Item {
        let mut show = in_library(ItemKind::Series, "s", ("Tvdb", "1000"));
        show.provider_ids.insert("Tmdb".into(), "5000".into());
        show
    }

    fn json_of(kind: &str, of: &str, season: i32, number: i32) -> serde_json::Value {
        serde_json::json!({ "Id": format!("{of}{season}-{number}"), "Name": "X", "Type": kind, "SeriesId": of, "SeriesName": "X", "ParentIndexNumber": season, "IndexNumber": number })
    }

    #[tokio::test]
    async fn the_episodes_tell_what_the_seasons_do_not() {
        use wiremock::matchers::{method, path, query_param};
        let mapper = long_season();
        let all = [211, 212, 213, 214, 215];
        // Season of the files, their numbers, and what is there then.
        let cases: [(i32, std::ops::RangeInclusive<i32>, &[u64]); 5] =
            [(1, 51..=62, &[213]), (1, 1..=50, &[211, 212]), (3, 13..=24, &[214]), (2, 1..=25, &[212]), (0, 4..=4, &[215])];
        for (season, numbers, expected) in cases {
            let server = wiremock::MockServer::start().await;
            let episodes: Vec<_> = numbers.map(|n| json_of("Episode", "s", season, n)).collect();
            wiremock::Mock::given(method("GET"))
                .and(path("/Items"))
                .and(query_param("parentId", "s"))
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Items": episodes, "TotalRecordCount": episodes.len() })))
                .expect(1)
                .mount(&server)
                .await;
            let client = client(&server);
            let shows = [the_show()];
            let mut lib = LibraryIndex::build(&shows, |_| None);
            lib.note_seasons(&shows, &[Item { kind: ItemKind::Season, series_id: Some("s".into()), index_number: Some(season), ..Default::default() }]);
            crate::lists::tell_episodes(&client, &mut lib, &mapper).await;
            assert_eq!(found(&lib, &mapper, &all), expected, "season {season}");
            // It isn't asked again.
            crate::lists::tell_episodes(&client, &mut lib, &mapper).await;
        }
    }

    #[tokio::test]
    async fn seasons_in_folders_of_their_own_are_told_apart() {
        let mapper = long_season();
        let server = wiremock::MockServer::start().await;
        let answer = |episodes: Vec<serde_json::Value>| wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({ "TotalRecordCount": episodes.len(), "Items": episodes }));
        let both = [json_of("Episode", "s", 2, 1), json_of("Episode", "hidden", 3, 1)];
        wiremock::Mock::given(wiremock::matchers::path("/Items")).respond_with(answer(both.to_vec())).up_to_n_times(1).mount(&server).await;
        let mut show = the_show();
        show.name = "X".into();
        let shows = [show];
        let season = |of: &str, n| Item { kind: ItemKind::Season, series_id: Some(of.into()), series_name: Some("X".into()), index_number: Some(n), ..Default::default() };
        let fresh = || {
            let mut lib = LibraryIndex::build(&shows, |_| None);
            lib.note_seasons(&shows, &[season("s", 2), season("hidden", 3)]);
            lib
        };
        let mut lib = fresh();
        crate::lists::tell_episodes(&client(&server), &mut lib, &mapper).await;
        assert_eq!(found(&lib, &mapper, &[211, 212, 213, 214]), [212, 213]);
        // The server fails now: what can't be told counts as there.
        let mut lib = fresh();
        crate::lists::tell_episodes(&client(&server), &mut lib, &mapper).await;
        assert_eq!(found(&lib, &mapper, &[211, 212, 213, 214]), [211, 212, 213, 214]);
    }

    #[tokio::test]
    async fn newer_anime_lists_are_asked_about_the_same_episodes() {
        let server = wiremock::MockServer::start().await;
        let episodes = [json_of("Episode", "s", 2, 1)];
        let answer = wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({ "TotalRecordCount": 1, "Items": episodes }));
        wiremock::Mock::given(wiremock::matchers::path("/Items")).respond_with(answer).expect(2).mount(&server).await;
        let mut lib = LibraryIndex::build(&[the_show()], |_| None);
        for lists in [long_season(), long_season()] {
            for _ in 0..2 {
                crate::lists::tell_episodes(&client(&server), &mut lib, &lists).await;
                assert_eq!(lib.held.len(), 1);
            }
        }
    }

    #[tokio::test]
    async fn a_server_that_is_gone_is_not_asked_for_every_show() {
        use tokio::io::AsyncReadExt;
        let mapper = long_season();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        let heard = asked.clone();
        // It takes each request and hangs up.
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut start = vec![0; 2048];
                let read = stream.read(&mut start).await.unwrap_or(0);
                heard.lock().unwrap().insert(String::from_utf8_lossy(&start[..read]).lines().next().unwrap_or_default().to_string());
            }
        });
        let shows: Vec<Item> = (0..crate::marking::AT_ONCE * 3).map(|n| Item { id: format!("s{n}"), ..the_show() }).collect();
        let mut lib = LibraryIndex::build(&shows, |_| None);
        crate::lists::tell_episodes(&client_at(&address), &mut lib, &mapper).await;
        assert!(lib.no_episodes);
        assert_eq!(asked.lock().unwrap().len(), crate::marking::AT_ONCE);
    }

    fn client(server: &wiremock::MockServer) -> jellyfin::Client {
        client_at(&server.uri())
    }

    fn client_at(address: &str) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = jellyfin::Session { access_token: "t".into(), user_id: "u".into(), user_name: "u".into(), server_id: "s".into() };
        jellyfin::Client::new(address, device).unwrap().with_session(session)
    }

    /// A library with `shows`, their seasons and what their episodes say.
    fn with_episodes(shows: &[Item], mapper: &animemap::Mapper, episodes: &[(u32, u32)]) -> LibraryIndex {
        let mut lib = LibraryIndex::build(shows, |_| None);
        for (id, (tvdb, tmdb)) in lib.shows.clone() {
            lib.seasons.insert(id.clone(), episodes.iter().map(|e| e.0).collect());
            lib.held.insert(id, mapper.held(tvdb, tmdb, episodes));
        }
        lib
    }

    #[test]
    fn a_season_in_a_show_of_its_own_is_the_one_it_is_named() {
        let mapper = long_season();
        let from_one: Vec<_> = (1..=12).map(|n| (1, n)).collect();
        assert_eq!(found(&with_episodes(&[lib_show("212")], &mapper, &from_one), &mapper, &[211, 212, 213, 214]), [212]);
        // Named after its first season, as Jellyfin does with a whole show.
        let all: Vec<_> = (1..=74).map(|n| (1, n)).collect();
        assert_eq!(found(&with_episodes(&[lib_show("211")], &mapper, &all), &mapper, &[211, 212, 213, 214]), [211, 212, 213, 214]);
        let third: Vec<_> = (51..=62).map(|n| (1, n)).collect();
        assert_eq!(found(&with_episodes(&[lib_show("211")], &mapper, &third), &mapper, &[211, 212, 213, 214]), [213], "only its third is there");
    }

    fn lib_show(anilist: &str) -> Item {
        let mut show = the_show();
        show.provider_ids.insert("AniList".into(), anilist.into());
        show
    }

    #[test]
    fn a_stray_episode_says_nothing_of_the_other_seasons() {
        let mapper = long_season();
        let episodes: Vec<_> = (1..=26).map(|n| (1, n)).chain((1..=25).map(|n| (2, n))).collect();
        assert_eq!(found(&with_episodes(&[the_show()], &mapper, &episodes), &mapper, &[211, 212, 213, 214]), [211, 212]);
    }

    #[test]
    fn an_anime_the_lists_lack_is_not_there_because_its_show_is() {
        let mapper = long_season();
        let lib = with_episodes(&[the_show()], &mapper, &[(1, 1), (2, 1)]);
        let new = with_episodes(&[the_show()], &mapper, &[(1, 1), (4, 1)]);
        let new_on_simkl = |id| {
            let ids = Ids { anilist: Some(id), tvdb: Some(1000), ..Ids::default() };
            match_title(Catalog::Anime, 7, Some("tv"), &ids, &new, Some(&mapper)).0.is_some()
        };
        assert!(new_on_simkl(999) && !new_on_simkl(212), "season 4 is there, and the lists have none");
        let on_simkl = |anilist| {
            let ids = Ids { anilist, tvdb: Some(1000), ..Ids::default() };
            match_title(Catalog::Anime, 7, Some("tv"), &ids, &lib, Some(&mapper)).0.is_some()
        };
        assert!(!on_simkl(Some(999)) && !on_simkl(None), "a season announced just now");
        let lib = LibraryIndex::build(&[lib_show("999")], |_| None);
        assert!(match_entry(&entry(999, "TV"), &lib, Some(&mapper)).0.is_some(), "Jellyfin says it is that one");
        // A show the lists don't know at all goes by its ids.
        let other = LibraryIndex::build(&[in_library(ItemKind::Series, "s", ("Tvdb", "77"))], |_| None);
        let ids = Ids { anilist: Some(999), tvdb: Some(77), ..Ids::default() };
        assert!(match_title(Catalog::Anime, 7, Some("tv"), &ids, &other, Some(&mapper)).0.is_some());
    }

    fn item(catalog: Catalog, ids: Ids) -> ListItem {
        ListItem {
            id: 7,
            catalog,
            list: ListName::Watching,
            title: "Harbour Nine".into(),
            year: Some(2024),
            anime_type: None,
            ids,
            poster: Some("12/abc".into()),
            rating: Some(8),
            watched: 23,
            total: 62,
            not_aired: 2,
            added_at: Some("2026-11-01T00:00:00Z".into()),
            last_watched_at: Some("2026-11-20T20:00:00Z".into()),
            rated_at: None,
            note: None,
        }
    }

    fn library() -> LibraryIndex {
        let read = Instant::now();
        let hit = |id: &str, kind| LibHit { id: id.into(), kind, poster: None, favourite: false, read };
        LibraryIndex {
            hits: vec![hit("show", "series"), hit("film", "movie")],
            by_tvdb: HashMap::from([(81189, 0)]),
            by_tmdb_tv: HashMap::from([(1396, 0)]),
            by_tmdb_movie: HashMap::from([(1396, 1)]),
            ..Default::default()
        }
    }

    fn hit_of(r: &Row) -> Option<&str> {
        r.hit.as_ref().map(|h| h.id.as_str())
    }

    #[test]
    fn a_show_and_a_movie_with_the_same_tmdb_id_are_told_apart() {
        let ids = Ids { tmdb: Some(1396), ..Ids::default() };
        let show = row_of(item(Catalog::Tv, ids.clone()), &library(), None);
        assert_eq!((hit_of(&show), show.kind, show.movie), (Some("show"), Kind::Show, false));
        assert_eq!(show.target, Target::tv(1396, Of::Show));
        assert_eq!((show.score, show.progress, show.episodes, show.airing.as_deref()), (Some(80), 23, Some(62), Some("RELEASING")));
        assert_eq!(show.updated_at, 1_795_204_800, "the latest of its times");
        let film = row_of(item(Catalog::Movie, ids), &library(), None);
        assert_eq!((hit_of(&film), film.movie, film.card_id().as_str()), (Some("film"), true, "sk:movie:7"));
    }

    #[test]
    fn a_special_is_not_there_because_its_show_is() {
        let mut ova = item(Catalog::Anime, Ids { tvdb: Some(81189), tmdb: Some(1396), ..Ids::default() });
        ova.anime_type = Some("ova".into());
        let ova = row_of(ova, &library(), None);
        assert_eq!((hit_of(&ova), &ova.target), (None, &Target::Search));
        let mut tv = item(Catalog::Anime, Ids { tvdb: Some(81189), ..Ids::default() });
        tv.anime_type = Some("tv".into());
        assert_eq!(hit_of(&row_of(tv, &library(), None)), Some("show"));
    }

    #[test]
    fn a_title_matched_to_another_entry_is_not_this_one() {
        use crate::match_fixes::{Pick, SimklChoice};
        let show = library().hits.remove(0);
        let pick = |id| Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None });
        for (choice, seasonal, expected) in [(pick(8), false, true), (pick(7), false, false), (Choice::Skip, false, true), (pick(8), true, false)] {
            let mut fixes = Fixes::default();
            fixes.set_simkl("show", 1, Some(SimklChoice { choice: choice.clone(), seasonal }));
            assert_eq!(replaced_by_hand(&fixes, &show.id, 7), expected, "{choice:?} seasonal {seasonal}");
        }
        assert!(!replaced_by_hand(&Fixes::default(), &show.id, 7));
    }

    #[test]
    fn not_yet_aired() {
        let mut i = item(Catalog::Tv, Ids::default());
        (i.watched, i.total, i.not_aired, i.list) = (0, 10, 10, ListName::PlanToWatch);
        let r = row_of(i, &library(), None);
        assert_eq!((r.bucket, r.airing.as_deref()), (Bucket::Planning, Some("NOT_YET_RELEASED")));
    }
}
