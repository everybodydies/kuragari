//! Finding something new on Simkl: what is trending, what comes out soon,
//! and its whole catalog by genre, year and order.
//!
//! Trending titles and the calendar are files Simkl makes for everyone
//! ("Trending data files", <https://api.simkl.org/api-reference/trending>;
//! "Calendar data files", <https://api.simkl.org/api-reference/calendar>):
//! they don't count towards the user's daily limit, and take no sign-in.
//! The rest are ordinary requests.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use super::page::{ids_of, list, name, number, poster_url, text};
use super::{Catalog, Client, check};
use crate::{Error, Ids, Result};

/// Where the files are.
pub(super) const FILES_URL: &str = "https://data.simkl.in";
/// Titles per page of [`Client::browse`]. Searches give at most 50.
const PER_PAGE: u32 = 50;
/// The last page Simkl gives of anything.
const LAST_PAGE: u32 = 20;
/// Simkl lists these like any other; its docs leave them out of apps for
/// everyone.
const ADULT: [&str; 2] = ["erotica", "hentai"];

/// A title found by looking around.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub id: u64,
    pub title: String,
    pub year: Option<u32>,
    /// Anime only: `tv`, `movie`, `ova`, `ona`, `special`, ...
    pub anime_type: Option<String>,
    /// Only Simkl's own from most of [`Client::browse`].
    pub ids: Ids,
    pub poster: Option<String>,
    /// Everyone's average, 0 to 10.
    pub rating: Option<f64>,
    /// The day it comes out, `2027-01-08`, or the moment if that is known,
    /// `2027-01-08T14:30:00Z` ([`Client::upcoming`] only).
    pub date: Option<String>,
    /// The season that starts then, if it isn't the first.
    pub season: Option<u32>,
    /// How many watch it or plan to. 0 from [`Client::browse`].
    pub followers: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Trending,
    Popular,
    Score,
    Released,
}

impl Order {
    fn path(self) -> &'static str {
        match self {
            Order::Trending => "popular-this-week",
            Order::Popular => "popular-all-time",
            Order::Score => "rank",
            Order::Released => "release-date",
        }
    }
}

/// A part of one catalog. `None` is any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browse {
    pub catalog: Catalog,
    pub order: Order,
    /// Simkl's name for it in addresses, e.g. `science-fiction`.
    pub genre: Option<String>,
    pub year: Option<i32>,
    /// Anime only, as addresses have it: `tv`, `movies`, `ovas`, ...
    pub format: Option<String>,
    /// Finds titles by name instead, best first. The rest is ignored.
    pub search: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub found: Vec<Found>,
    pub has_more: bool,
}

impl Found {
    pub fn poster_url(&self) -> Option<String> {
        poster_url(self.poster.as_deref())
    }

    /// `None` without an id or title, and for adult titles.
    fn parse(v: &Value) -> Option<Found> {
        let ids = ids_of(v.get("ids")?);
        if list(v, "genres").filter_map(Value::as_str).any(is_adult) {
            return None;
        }
        let rating = v.get("ratings").and_then(|r| r.get("simkl")).and_then(|r| r.get("rating")).and_then(Value::as_f64);
        // A search says what an anime is in `type`.
        let searched = || text(v, "type").filter(|_| v.get("endpoint_type").and_then(Value::as_str) == Some("anime"));
        Some(Found {
            id: ids.simkl?,
            title: text(v, "title_en").or(name(v))?,
            year: number(v, "year").or_else(|| year_of(&text(v, "release_date")?)),
            anime_type: text(v, "anime_type").or_else(searched),
            ids,
            poster: text(v, "poster"),
            rating: rating.filter(|r| *r > 0.0),
            date: None,
            season: None,
            followers: ["plan_to_watch", "watching"].iter().filter_map(|k| number(v, k)).sum(),
        })
    }
}

pub(super) fn is_adult(genre: &str) -> bool {
    ADULT.iter().any(|a| genre.eq_ignore_ascii_case(a))
}

/// The year in `03/15/2021` or `2021-03-15`.
fn year_of(date: &str) -> Option<u32> {
    date.split(['/', '-']).find(|p| p.len() == 4)?.parse().ok()
}

fn parse_all(body: &Value) -> Vec<Found> {
    // `null` is nothing found.
    let mut seen = HashSet::new();
    body.as_array().into_iter().flatten().filter_map(Found::parse).filter(|f| seen.insert(f.id)).collect()
}

/// The day of a moment that stands for a whole day: midnight where the title
/// is from, so in UTC that is the evening before for the east.
fn day_of(date: &str) -> Option<Date> {
    let at = date.parse::<Timestamp>().ok()?.checked_add(SignedDuration::from_hours(12)).ok()?;
    Some(TimeZone::UTC.to_datetime(at).date())
}

/// When an episode airs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Airs {
    /// Unix seconds.
    At(i64),
    /// The hour isn't known.
    On(Date),
}

/// `date` as a calendar file has it.
fn airs(date: &str, timed: bool) -> Option<Airs> {
    Some(if timed { Airs::At(date.parse::<Timestamp>().ok()?.as_second()) } else { Airs::On(day_of(date)?) })
}

/// An episode in a calendar file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheduled {
    /// The show's Simkl id.
    pub id: u64,
    /// Anime have none.
    pub season: Option<u32>,
    pub episode: u32,
    pub airs: Airs,
    /// It ends its season. Simkl doesn't say so of anime, and its count of
    /// their episodes is often only what has been announced so far.
    pub last: bool,
}

/// Midnight in Japan, in seconds of a UTC day.
const JAPAN_MIDNIGHT: i64 = 15 * 3600;

/// Every episode in a calendar file, without specials.
fn scheduled(catalog: Catalog, body: &Value) -> Vec<Scheduled> {
    let mut all: Vec<Scheduled> = list(body, "calendar")
        .filter_map(|c| {
            let date = text(c, "date")?;
            let at = date.parse::<Timestamp>().ok()?.as_second();
            // An anime at midnight in Japan mostly has no known hour, also
            // where the file says it does.
            let timed = c.get("has_time").and_then(Value::as_bool) == Some(true)
                && !(catalog == Catalog::Anime && at.rem_euclid(24 * 3600) == JAPAN_MIDNIGHT);
            let airs = airs(&date, timed)?;
            let e = c.get("episode")?;
            let season = e.get("season").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
            let last = ends_season(number(c, "finale_type"));
            (season != Some(0)).then_some(Scheduled { id: number(c, "simkl_id")?.into(), season, episode: number(e, "episode")?, airs, last })
        })
        .collect();
    let highest = highest(all.iter().map(|s| ((s.id, s.season), s.episode)));
    for s in &mut all {
        s.last &= highest.get(&(s.id, s.season)) == Some(&s.episode);
    }
    all
}

/// What `finale_type` says: 1 before a break, 2 for a season, 3 for the whole
/// show.
fn ends_season(finale_type: Option<u32>) -> bool {
    matches!(finale_type, Some(2 | 3))
}

/// The last episode a file has of each show's season. Simkl marks some as the
/// end that others come after.
fn highest<K: Eq + Hash>(episodes: impl Iterator<Item = (K, u32)>) -> HashMap<K, u32> {
    let mut highest = HashMap::new();
    for (season, episode) in episodes {
        let known = highest.entry(season).or_default();
        *known = episode.max(*known);
    }
    highest
}

/// The titles of a calendar file whose film comes out, or whose season
/// starts, on `today` (`2026-12-23`) or later. Each once, at its first day.
fn upcoming(catalog: Catalog, body: &Value, today: &str) -> Vec<Found> {
    let mut seen = HashSet::new();
    list(body, "calendar")
        .filter_map(|c| {
            let date = text(c, "date")?;
            let timed = c.get("has_time").and_then(Value::as_bool) == Some(true);
            let date = if timed { date } else { day_of(&date)?.to_string() };
            if date.as_str() < today {
                return None;
            }
            let episode = c.get("episode");
            // Special episodes are season 0.
            let season = episode.and_then(|e| e.get("season")).and_then(Value::as_u64);
            let first = episode.and_then(|e| number(e, "episode")) == Some(1) && season != Some(0);
            if catalog != Catalog::Movie && !first {
                return None;
            }
            let id = number(c, "simkl_id")?;
            let mut found = Found::parse(body.get("metadata")?.get(id.to_string())?)?;
            found.date = Some(date);
            found.season = season.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 1);
            Some(found)
        })
        .filter(|f| seen.insert(f.id))
        .collect()
}

/// The last episode of a show's season. Season and number are TMDB's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Finale {
    /// The show's id on TMDB.
    pub show: u64,
    pub season: u32,
    pub episode: u32,
}

/// What [`SeasonEnds`] need of a month's file. It has thousands of episodes, so
/// the rest isn't kept.
#[derive(Deserialize)]
struct Month {
    calendar: Vec<Dated>,
    metadata: HashMap<String, About>,
}

#[derive(Deserialize)]
struct Dated {
    simkl_id: u64,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    has_time: Option<bool>,
    #[serde(default)]
    finale_type: Option<u32>,
    #[serde(default)]
    episode: Option<Number>,
}

#[derive(Deserialize)]
struct Number {
    #[serde(default)]
    season: Option<u32>,
    #[serde(default)]
    episode: Option<u32>,
}

#[derive(Deserialize)]
struct About {
    #[serde(default)]
    ids: Value,
}

/// Which seasons a month's file says end in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeasonEnds {
    /// Those that go on in a later month are among them. With when they air.
    pub ends: HashMap<Finale, Airs>,
    /// The last episode it has of each show (by TMDB id) and season.
    pub latest: HashMap<(u64, u32), u32>,
}

fn season_ends(m: &Month) -> SeasonEnds {
    let shows: HashMap<&str, u64> = m.metadata.iter().filter_map(|(id, about)| Some((id.as_str(), ids_of(&about.ids).tmdb?))).collect();
    let numbered: Vec<(Finale, Option<Airs>)> = m
        .calendar
        .iter()
        .filter_map(|d| {
            let n = d.episode.as_ref()?;
            // Season 0 is specials.
            let season = n.season.filter(|s| *s > 0)?;
            let show = *shows.get(d.simkl_id.to_string().as_str())?;
            let airs = ends_season(d.finale_type).then(|| airs(d.date.as_deref()?, d.has_time == Some(true))).flatten();
            Some((Finale { show, season, episode: n.episode? }, airs))
        })
        .collect();
    let latest = highest(numbered.iter().map(|(f, _)| ((f.show, f.season), f.episode)));
    let is_last = |f: &Finale| latest.get(&(f.show, f.season)) == Some(&f.episode);
    let ends = numbered.into_iter().filter_map(|(f, airs)| Some((f, airs?))).filter(|(f, _)| is_last(f)).collect();
    SeasonEnds { ends, latest }
}

/// Whether there are pages after this one.
fn has_more(resp: &reqwest::Response) -> bool {
    let header = |name: &str| resp.headers().get(name)?.to_str().ok()?.parse::<u32>().ok();
    let (at, pages) = (header("X-Pagination-Page").unwrap_or(1), header("X-Pagination-Page-Count").unwrap_or(1));
    at < pages.min(LAST_PAGE)
}

impl Client {
    /// One of the files for everyone.
    async fn file<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let req = self.api.http.get(format!("{}{path}", self.files_url));
        Ok(check(self.api.identified(req, &self.client_id).send().await?).await?.json().await?)
    }

    /// The hundred most watched titles of a catalog this week.
    pub async fn trending(&self, catalog: Catalog) -> Result<Vec<Found>> {
        Ok(parse_all(&self.file::<Value>(&format!("/discover/trending/{}/week_100.json", catalog.path())).await?))
    }

    /// The films of a catalog that come out, or the shows whose season
    /// starts, from `today` (`2026-12-23`) until about a month later, soonest
    /// first.
    pub async fn upcoming(&self, catalog: Catalog, today: &str) -> Result<Vec<Found>> {
        let file = if catalog == Catalog::Movie { "movie_release" } else { catalog.path() };
        Ok(upcoming(catalog, &self.file::<Value>(&format!("/calendar/v2/{file}.json")).await?, today))
    }

    /// The seasons of shows that end in a month. Simkl doesn't say so of
    /// anime. `None` for a month it has no file of: those before July 2024
    /// and more than three ahead.
    pub async fn season_ends(&self, year: i32, month: u32) -> Result<Option<SeasonEnds>> {
        match self.file::<Month>(&format!("/calendar/v2/{year}/{month}/tv.json")).await {
            Ok(m) => Ok(Some(season_ends(&m))),
            Err(Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Every episode of a catalog's shows from about yesterday until a month
    /// later. For [`Catalog::Tv`] and [`Catalog::Anime`].
    pub async fn schedule(&self, catalog: Catalog) -> Result<Vec<Scheduled>> {
        Ok(scheduled(catalog, &self.file(&format!("/calendar/v2/{}.json", catalog.path())).await?))
    }

    /// Page `page` (from 1) of a part of the catalog, or of a search.
    ///
    /// Docs: `GET /movies/genres/...`, `/tv/genres/...` and
    /// `/anime/genres/...` (<https://api.simkl.org/api-reference/simkl/get-movies-genres>),
    /// "Search by text query" (<https://api.simkl.org/api-reference/simkl/search-by-text>).
    pub async fn browse(&self, b: &Browse, page: u32) -> Result<Page> {
        let (page, limit) = (page.to_string(), PER_PAGE.to_string());
        let mut query = vec![("page", page.as_str()), ("limit", limit.as_str())];
        let path = if b.search.is_empty() {
            let any = |s: Option<&str>| s.unwrap_or("all").to_owned();
            let genre = any(b.genre.as_deref());
            let year = any(b.year.map(|y| y.to_string()).as_deref());
            let order = b.order.path();
            match b.catalog {
                Catalog::Movie => format!("/movies/genres/{genre}/movies/all/{year}/{order}"),
                Catalog::Tv => format!("/tv/genres/{genre}/all/all/all/{year}/{order}"),
                Catalog::Anime => format!("/anime/genres/{genre}/{}/all/{year}/{order}", any(b.format.as_deref())),
            }
        } else {
            query.extend([("q", b.search.as_str()), ("extended", "full")]);
            format!("/search/{}", if b.catalog == Catalog::Movie { "movie" } else { b.catalog.path() })
        };
        let resp = self.send(Method::GET, &path, |r| r.query(&query)).await?;
        Ok(Page { has_more: has_more(&resp), found: parse_all(&resp.json().await?) })
    }

    /// Page `page` (from 1) of the movies, shows and anime whose title matches
    /// `text`, best first, and whether there are more.
    ///
    /// Docs: "Search by text query", "Searching all types"
    /// (<https://api.simkl.org/api-reference/simkl/search-by-text>).
    pub async fn search_all(&self, text: &str, page: u32) -> Result<(Vec<(Catalog, Found)>, bool)> {
        let (page, limit) = (page.to_string(), PER_PAGE.to_string());
        let query = [("q", text), ("page", page.as_str()), ("limit", limit.as_str()), ("extended", "full")];
        let resp = self.send(Method::GET, "/search/all", |r| r.query(&query)).await?;
        let more = has_more(&resp);
        let body: Value = resp.json().await?;
        let mut seen = HashSet::new();
        let found = body.as_array().into_iter().flatten().filter_map(|v| Some((Catalog::parse(&self::text(v, "endpoint_type")?)?, Found::parse(v)?)));
        Ok((found.filter(|(catalog, f)| seen.insert((*catalog, f.id))).collect(), more))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_films_and_first_episodes_still_to_come() {
        let ep = |id: u64, date: &str, season: Option<u32>, episode: u32| {
            let mut e = json!({ "episode": episode });
            if let Some(s) = season {
                e["season"] = s.into();
            }
            json!({ "simkl_id": id, "date": date, "episode": e })
        };
        let title = |id: u64| json!({ "title": format!("T{id}"), "ids": { "simkl_id": id, "tmdb": "9" }, "rank": 5, "plan_to_watch": 40, "watching": null });
        let body = json!({
            "calendar": [
                ep(1, "2026-12-22T05:00:00Z", Some(1), 1), // yesterday
                ep(2, "2026-12-23T05:00:00Z", Some(3), 1),
                ep(3, "2026-12-24T05:00:00Z", Some(1), 4),
                ep(4, "2026-12-25T05:00:00Z", Some(0), 1), // a special
                ep(5, "2026-12-26T15:00:00Z", None, 1),
                ep(2, "2026-12-27T05:00:00Z", Some(4), 1), // once
                ep(6, "2026-12-28T05:00:00Z", Some(1), 1), // nothing known about it
            ],
            "metadata": { "1": title(1), "2": title(2), "3": title(3), "4": title(4), "5": title(5) },
        });
        let all = upcoming(Catalog::Tv, &body, "2026-12-23");
        assert_eq!((all[0].date.as_deref(), all[0].followers), (Some("2026-12-23"), 40));
        let got: Vec<_> = all.into_iter().map(|f| (f.id, f.season, f.ids.tmdb)).collect();
        assert_eq!(got, [(2, Some(3), Some(9)), (5, None, Some(9))]);
        let films = json!({ "calendar": [{ "simkl_id": 1, "date": "2026-12-23T05:00:00Z" }], "metadata": { "1": title(1) } });
        assert_eq!(upcoming(Catalog::Movie, &films, "2026-12-23").len(), 1);
    }

    #[test]
    fn a_day_is_the_one_where_the_title_is_from() {
        let day = |d: &str| day_of(d).unwrap_or_default().to_string();
        assert_eq!(day("2026-12-31T15:00:00Z"), "2027-01-01", "midnight in Japan");
        assert_eq!(day("2026-12-31T05:00:00Z"), "2026-12-31", "midnight in New York");
        assert_eq!(day("2026-12-31T00:00:00Z"), "2026-12-31");
        assert_eq!(day_of("soon"), None);
    }

    #[test]
    fn episodes_with_their_hour_if_it_is_known() {
        let ep = |id: u64, date: &str, timed: bool, episode: Value| json!({ "simkl_id": id, "date": date, "has_time": timed, "episode": episode });
        let body = json!({ "calendar": [
            ep(1, "2026-12-28T01:00:00Z", true, json!({ "season": 38, "episode": 13 })),
            ep(2, "2026-12-24T05:00:00Z", false, json!({ "season": 2, "episode": 4 })),
            ep(3, "2026-12-24T15:00:00Z", true, json!({ "episode": 12 })),
            ep(4, "2026-12-24T05:00:00Z", true, json!({ "season": 0, "episode": 1 })), // a special
            ep(5, "soon", true, json!({ "episode": 1 })),
            json!({ "simkl_id": 6, "date": "2026-12-24T05:00:00Z" }), // no episode
        ] });
        let day = |d| Airs::On(jiff::civil::date(2026, 12, d));
        let of = |catalog| scheduled(catalog, &body).into_iter().map(|s| (s.id, s.season, s.episode, s.airs)).collect::<Vec<_>>();
        let (first, second) = ((1, Some(38), 13, Airs::At(1_798_419_600)), (2, Some(2), 4, day(24)));
        assert_eq!(of(Catalog::Tv), [first, second, (3, None, 12, Airs::At(1_798_124_400))]);
        assert_eq!(of(Catalog::Anime), [first, second, (3, None, 12, day(25))], "midnight in Japan stands for the day");
    }

    #[test]
    fn the_episode_that_ends_a_season() {
        let ep = |id: u64, season: u32, episode: u32, finale: Value| {
            json!({ "simkl_id": id, "date": "2026-12-28T01:00:00Z", "has_time": true, "finale_type": finale, "episode": { "season": season, "episode": episode } })
        };
        let body = json!({ "calendar": [
            ep(1, 2, 9, json!(null)),
            ep(1, 2, 10, json!(2)),
            ep(1, 3, 11, json!(null)), // another season
            ep(2, 1, 6, json!(1)), // before a break
            ep(3, 1, 8, json!(3)),
            ep(4, 1, 5, json!(2)), // others come after it
            ep(4, 1, 6, json!(null)),
        ] });
        let last: Vec<_> = scheduled(Catalog::Tv, &body).into_iter().filter(|s| s.last).map(|s| (s.id, s.season, s.episode)).collect();
        assert_eq!(last, [(1, Some(2), 10), (3, Some(1), 8)]);
    }

    #[test]
    fn years_in_either_order() {
        assert_eq!((year_of("03/15/2021"), year_of("2021-03-15"), year_of("soon")), (Some(2021), Some(2021), None));
    }
}
