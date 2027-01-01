//! Home's Seerr rows: Trending, Popular and Coming Soon.
//!
//! Cards for titles the library lacks have kind `"request"` and an id of
//! `"movie:<tmdb>"` or `"tv:<tmdb>"` ([`crate::requests::parse_id`]). Titles
//! Seerr says are on the server are plain library cards that open the item,
//! but only once this Jellyfin server confirms the item id Seerr gave (Seerr
//! may watch another server, or a library this user can't see).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::dates::{self, Date};
use seerr::{Discover, MediaStatus, MediaType, SearchResult};

use crate::again::note;
use crate::cards::CardData;
use crate::requests::{Held, POSTER_WIDTH, media_type_str, standing};

pub const TRENDING: &str = "seerr:trending";
pub const POPULAR: &str = "seerr:popular";
pub const COMING_SOON: &str = "seerr:soon";
/// The rows' keys and titles, in their usual order.
pub const SEERR: [(&str, &str); 3] = [(TRENDING, "Trending"), (POPULAR, "Popular"), (COMING_SOON, "Coming Soon")];

/// How long loaded rows stay fresh before Home fetches them again.
pub const TTL: Duration = Duration::from_secs(15 * 60);
/// Cards per row.
const ROW_LEN: usize = 20;

/// What Seerr lists, and which of it is in the library.
pub struct Found {
    lists: Lists,
    library: HashMap<String, CardData>,
}

struct Lists {
    trending: Option<Vec<SearchResult>>,
    popular: Option<Vec<SearchResult>>,
    soon: Option<Vec<SearchResult>>,
}

/// One of the rows.
#[derive(Debug, Clone)]
pub struct Row {
    pub key: &'static str,
    pub title: &'static str,
    pub cards: Vec<Pick>,
}

/// A card and where its title stands: `"in-library"`, or what
/// [`standing`] says of one the library lacks.
#[derive(Debug, Clone)]
pub struct Pick {
    pub card: CardData,
    pub status: &'static str,
}

/// Asks Seerr for the rows' titles, and `jf` for those that are in the
/// library. An error when Seerr answered nothing.
pub async fn fetch(seerr: &seerr::Client, jf: Option<&jellyfin::Client>) -> Result<Found, seerr::Error> {
    let get = async |list| {
        seerr
            .discover(list, 1)
            .await
            .map(|p| p.results)
            .inspect_err(note)
            .inspect_err(|e| log::warn!("seerr discover {list:?}: {e}"))
    };
    let (trending, movies, tv, soon_movies, soon_tv) = tokio::join!(
        get(Discover::Trending),
        get(Discover::PopularMovies),
        get(Discover::PopularTv),
        get(Discover::UpcomingMovies),
        get(Discover::UpcomingTv),
    );
    let (trending, failed) = match trending {
        Ok(found) => (Some(found), None),
        Err(e) => (None, Some(e)),
    };
    let (movies, tv, soon_movies, soon_tv) = (movies.ok(), tv.ok(), soon_movies.ok(), soon_tv.ok());
    let lists = Lists { trending, popular: pair(movies, tv), soon: pair(soon_movies, soon_tv) };
    if let Some(e) = failed.filter(|_| lists.popular.is_none() && lists.soon.is_none()) {
        return Err(e);
    }
    let library = match jf {
        Some(jf) => on_server(jf, &lists).await,
        None => HashMap::new(),
    };
    Ok(Found { lists, library })
}

/// Why none of them came.
pub fn trouble(e: &seerr::Error) -> &'static str {
    if e.is_away() { "Seerr can't be reached." } else { "Couldn't load what's on Seerr." }
}

/// The rows to show, without empty ones. `held`: requests Seerr doesn't
/// have yet, as they are now.
pub fn rows(found: Found, today: Date, held: &Held) -> Vec<Row> {
    let Found { lists, library } = found;
    let [trending_row, popular_row, soon_row] = SEERR;
    let mut rows = Vec::new();
    let mut add = |(key, title), results: &[SearchResult], dated| {
        let cards = picks(results, &library, today, dated, held);
        if !cards.is_empty() {
            rows.push(Row { key, title, cards });
        }
    };
    if let Some(trending) = lists.trending {
        add(trending_row, &trending, false);
    }
    if let Some(popular) = lists.popular {
        add(popular_row, &popular, false);
    }
    if let Some(mut soon) = lists.soon {
        // Soonest first; undated titles last.
        soon.sort_by(|a, b| match (&a.release_date, &b.release_date) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        add(soon_row, &soon, true);
    }
    rows
}

/// The items Seerr says are on the server that this Jellyfin server and user
/// actually have, by id. Empty if the check fails: those titles then don't
/// show as "In library".
async fn on_server(jf: &jellyfin::Client, lists: &Lists) -> HashMap<String, CardData> {
    let ids: HashSet<&str> = [&lists.trending, &lists.popular, &lists.soon]
        .into_iter()
        .flatten()
        .flatten()
        .filter(|r| in_library(r))
        .filter_map(|r| r.jellyfin_id.as_deref())
        .collect();
    if ids.is_empty() {
        return HashMap::new();
    }
    let query = jellyfin::ItemsQuery::new().ids(ids).recursive(true);
    match jf.items(&query).await {
        Ok(page) => page
            .items
            .iter()
            .map(|i| (i.id.clone(), crate::cards::poster_card(jf, i)))
            .collect(),
        Err(e) => {
            log::warn!("seerr discover: checking library items: {e}");
            note(&e);
            HashMap::new()
        }
    }
}

fn in_library(r: &SearchResult) -> bool {
    matches!(r.status, MediaStatus::Available | MediaStatus::PartiallyAvailable)
}

/// Movies and shows alternating, or whichever half arrived.
fn pair(movies: Option<Vec<SearchResult>>, tv: Option<Vec<SearchResult>>) -> Option<Vec<SearchResult>> {
    match (movies, tv) {
        (None, None) => None,
        (m, t) => Some(interleave(m.unwrap_or_default(), t.unwrap_or_default())),
    }
}

fn interleave(a: Vec<SearchResult>, b: Vec<SearchResult>) -> Vec<SearchResult> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => return out,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
}

fn picks(results: &[SearchResult], library: &HashMap<String, CardData>, today: Date, dated: bool, held: &Held) -> Vec<Pick> {
    let mut seen = HashSet::new();
    results
        .iter()
        .filter(|r| seen.insert((r.media_type, r.tmdb_id)))
        .filter_map(|r| pick(r, library, today, dated, held))
        .take(ROW_LEN)
        .collect()
}

/// One card. Titles on the server open there (a partly available show too:
/// its page offers the missing seasons); the rest can be requested. Available
/// titles that can't be found on this server are left out, since there is
/// nothing to open or request.
fn pick(r: &SearchResult, library: &HashMap<String, CardData>, today: Date, dated: bool, held: &Held) -> Option<Pick> {
    let tmdb = i32::try_from(r.tmdb_id).ok()?;
    let kind_word = match r.media_type {
        MediaType::Movie => "Movie",
        MediaType::Tv => "Series",
    };
    let when = if dated {
        r.release_date.as_deref().and_then(|d| release_label(d, today))
    } else {
        r.year.map(|y| y.to_string())
    };
    let subtitle = match when {
        Some(w) => format!("{w} · {kind_word}"),
        None => kind_word.to_string(),
    };
    let item = r.jellyfin_id.as_ref().filter(|_| in_library(r)).and_then(|id| library.get(id));
    if let Some(item) = item {
        // Watched state, progress and artwork from the server, as on any
        // other library card.
        return Some(Pick { card: CardData { subtitle, ..item.clone() }, status: "in-library" });
    }
    if r.status == MediaStatus::Available {
        return None;
    }
    let card = CardData {
        id: format!("{}:{tmdb}", media_type_str(r.media_type)),
        kind: "request",
        title: r.title.clone(),
        subtitle,
        image_url: r.poster_path.as_deref().map(|p| seerr::poster_url(p, POSTER_WIDTH)),
        ..Default::default()
    };
    Some(Pick { card, status: standing(r, held) })
}

/// "Today", "Tomorrow", "15 Jan", or "15 Jan 2028" outside this year.
/// Past dates (a show that premiered yesterday) read like any other date.
fn release_label(date: &str, today: Date) -> Option<String> {
    let d = dates::day_of(date)?;
    let days = dates::days_between(today, d);
    Some(match days {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        _ if d.year() == today.year() => d.strftime("%-d %b").to_string(),
        _ => dates::long(d),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(media_type: MediaType, tmdb_id: u64, status: MediaStatus, date: Option<&str>) -> SearchResult {
        SearchResult {
            media_type,
            tmdb_id,
            title: format!("T{tmdb_id}"),
            year: date.and_then(|d| d[..4].parse().ok()),
            release_date: date.map(str::to_string),
            overview: String::new(),
            poster_path: Some("/p.jpg".into()),
            backdrop_path: None,
            vote_average: None,
            status,
            requested: false,
            jellyfin_id: None,
        }
    }

    fn day(s: &str) -> Date {
        dates::day_of(s).unwrap()
    }

    fn found(lists: Lists) -> Found {
        Found { lists, library: HashMap::new() }
    }

    #[test]
    fn release_labels() {
        let today = day("2026-12-20");
        assert_eq!(release_label("2026-12-20", today).as_deref(), Some("Today"));
        assert_eq!(release_label("2026-12-21", today).as_deref(), Some("Tomorrow"));
        assert_eq!(release_label("2026-12-24", today).as_deref(), Some("24 Dec"));
        assert_eq!(release_label("2027-01-05", today).as_deref(), Some("5 Jan 2027"));
        assert_eq!(release_label("soon", today), None);
    }

    #[test]
    fn cards_by_status() {
        let today = day("2026-12-20");
        let library: HashMap<String, CardData> = [(
            "abc".to_string(),
            CardData {
                id: "abc".into(),
                kind: "movie",
                title: "T1".into(),
                subtitle: "2025".into(),
                image_url: Some("http://jf/abc.jpg".into()),
                progress: 0.0,
                played: true,
                unplayed: 0,
                ..Default::default()
            },
        )]
        .into();
        let mut have = result(MediaType::Movie, 1, MediaStatus::Available, Some("2025-03-01"));
        have.jellyfin_id = Some("abc".into());
        let p = pick(&have, &library, today, false, &Held::new()).unwrap();
        let c = &p.card;
        assert_eq!((c.kind, c.id.as_str(), p.status), ("movie", "abc", "in-library"));
        assert_eq!(c.subtitle.as_str(), "2025 · Movie");
        assert!(c.played);
        assert_eq!(c.image_url.as_deref(), Some("http://jf/abc.jpg"));

        // Available but not on this server: nothing to open or request.
        assert!(pick(&result(MediaType::Movie, 2, MediaStatus::Available, None), &library, today, false, &Held::new()).is_none());
        let mut elsewhere = result(MediaType::Movie, 6, MediaStatus::Available, None);
        elsewhere.jellyfin_id = Some("other-server".into());
        assert!(pick(&elsewhere, &library, today, false, &Held::new()).is_none());

        // Partly available and not found here: still requestable.
        let mut partial = result(MediaType::Tv, 3, MediaStatus::PartiallyAvailable, None);
        partial.jellyfin_id = Some("other-server".into());
        let p = pick(&partial, &library, today, false, &Held::new()).unwrap();
        let c = &p.card;
        assert_eq!((c.kind, c.id.as_str(), p.status), ("request", "tv:3", "missing"));
        assert_eq!(c.subtitle.as_str(), "Series");
        assert_eq!(c.image_url.as_deref(), Some("https://image.tmdb.org/t/p/w342/p.jpg"));

        let p = pick(&result(MediaType::Tv, 4, MediaStatus::Processing, None), &library, today, false, &Held::new()).unwrap();
        assert_eq!(p.status, "on-its-way");
        let mut asked = result(MediaType::Movie, 5, MediaStatus::Unknown, Some("2027-02-01"));
        asked.requested = true;
        let p = pick(&asked, &library, today, true, &Held::new()).unwrap();
        assert_eq!((p.status, p.card.subtitle.as_str()), ("requested", "1 Feb 2027 · Movie"));
    }

    #[test]
    fn rows_mix_dedupe_and_sort() {
        let today = day("2026-12-20");
        let m = |id, d| result(MediaType::Movie, id, MediaStatus::Unknown, d);
        let t = |id, d| result(MediaType::Tv, id, MediaStatus::Unknown, d);
        let rows = rows(
            found(Lists {
                trending: Some(vec![m(1, None), m(1, None), t(1, None)]),
                popular: pair(Some(vec![m(10, None), m(11, None), m(12, None)]), Some(vec![t(20, None)])),
                soon: pair(Some(vec![m(30, Some("2027-01-10")), m(31, None)]), Some(vec![t(40, Some("2026-12-28"))])),
            }),
            today,
            &Held::new(),
        );
        let ids = |i: usize| rows[i].cards.iter().map(|p| p.card.id.clone()).collect::<Vec<_>>();
        assert_eq!(rows.iter().map(|r| r.title).collect::<Vec<_>>(), ["Trending", "Popular", "Coming Soon"]);
        // A movie and a show may share a TMDB id; only true repeats go.
        assert_eq!(ids(0), ["movie:1", "tv:1"]);
        assert_eq!(ids(1), ["movie:10", "tv:20", "movie:11", "movie:12"]);
        assert_eq!(ids(2), ["tv:40", "movie:30", "movie:31"]);
        assert_eq!(rows[2].cards[0].card.subtitle.as_str(), "28 Dec · Series");
    }

    #[test]
    fn failed_lists_drop_their_row() {
        let rows = rows(
            found(Lists { trending: None, popular: pair(None, None), soon: Some(Vec::new()) }),
            day("2026-12-20"),
            &Held::new(),
        );
        assert!(rows.is_empty());
    }
}
