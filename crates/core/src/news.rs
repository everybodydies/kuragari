//! What there is to notify of: new episodes of shows the user has started,
//! Seerr requests that arrived and finished downloads, with their wording.
//!
//! [`new_episodes`] and [`arrived_requests`] compare the server's answer with
//! what the last look saw, so nothing is said about what was there at the
//! first one. The desktop app keeps that while it runs; the iPhone app saves
//! it, as iOS starts it anew for each look.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use jellyfin::{Item, ItemFilter, ItemKind, ItemsQuery, SortBy, SortOrder};
use seerr::{MediaRequest, MediaStatus, MediaType, RequestStatus};
use serde::{Deserialize, Serialize};

use crate::cards::{episode_code, not_started};

/// Newest episodes asked for, and again while there are new ones.
const EPISODES: u32 = 100;
/// Episodes per request when listing all of them once.
const PAGE: u32 = 1000;
/// Newest requests asked for.
const REQUESTS: u32 = 100;
/// Between looks at the seasons of partly available shows, which take a
/// request each (see [`State::AskSeasons`]).
const SEASONS_INTERVAL: u64 = 30 * 60;
/// More titles than this at once share one notification.
const MAX_AT_ONCE: usize = 3;

/// One notification.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub title: String,
    pub body: String,
    pub open: Open,
}

/// What a click opens. The app comes to the front either way.
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    Window,
    /// As a card with this id and kind would.
    Item(String, &'static str),
    /// A web page, in the browser. The app stays where it is.
    Page(&'static str),
    /// Where a new version of the app is installed. Desktop only.
    Update,
}

// ----- New episodes -------------------------------------------------------------------

/// Tells an episode of a show from its others, also after its file was
/// replaced by a better one, which gives it a new id: season and number.
type Number = (i32, i32);

/// The show's id, or its own for one that belongs to none.
fn place(item: &Item) -> (&str, Number) {
    match (&item.series_id, item.index_number) {
        (Some(series), Some(n)) => (series, (item.parent_index_number.unwrap_or(-1), n)),
        _ => (&item.id, (-1, -1)),
    }
}

/// Every episode seen on the server so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// Server and user.
    account: String,
    /// By show.
    episodes: HashMap<String, HashSet<Number>>,
}

/// The server lists it from metadata, but has no file for it.
fn is_missing(item: &Item) -> bool {
    item.location_type.as_deref() == Some("Virtual")
}

impl Known {
    fn new(account: String) -> Self {
        Known { account, episodes: HashMap::new() }
    }

    fn has(&self, item: &Item) -> bool {
        let (show, number) = place(item);
        self.episodes.get(show).is_some_and(|e| e.contains(&number))
    }

    fn learn(&mut self, items: &[Item]) {
        for item in items.iter().filter(|i| !is_missing(i)) {
            let (show, number) = place(item);
            self.episodes.entry(show.to_string()).or_default().insert(number);
        }
    }

    /// The unwatched episodes in `items` that weren't there last time, by
    /// show, each show's in the order to watch them.
    fn added(&self, items: &[Item]) -> Vec<Vec<Item>> {
        let mut seen = HashSet::new();
        let mut shows: Vec<Vec<Item>> = Vec::new();
        for item in items {
            if self.has(item)
                || item.series_id.is_none()
                || item.played()
                || is_missing(item)
                || !seen.insert(place(item))
            {
                continue;
            }
            match shows.iter_mut().find(|s| s[0].series_id == item.series_id) {
                Some(show) => show.push(item.clone()),
                None => shows.push(vec![item.clone()]),
            }
        }
        for show in &mut shows {
            show.sort_by_key(|i| (i.parent_index_number, i.index_number));
        }
        shows
    }
}

/// Episodes added since the last check, of shows the user has started. The
/// first check for an account lists them all, so that an old one whose file
/// is replaced later isn't taken for new.
pub async fn new_episodes(jf: &jellyfin::Client, last: &mut Option<Known>) -> jellyfin::Result<Vec<Vec<Item>>> {
    let account = crate::anime_match::cache_key(jf);
    let Some(known) = last.as_mut().filter(|k| k.account == account) else {
        let mut all = Known::new(account);
        let mut start = 0;
        loop {
            // Oldest first: one added meanwhile doesn't move the pages.
            let mut query = by_date(SortOrder::Ascending).page(start, PAGE);
            // Only their numbers count here, and there can be tens of thousands.
            query.fields = Some(Vec::new());
            query.enable_user_data = false;
            query.enable_image_types.clear();
            query.image_type_limit = Some(0);
            query.enable_total_record_count = true;
            let page = jf.items(&query).await?;
            all.learn(&page.items);
            start += PAGE;
            // A page is shorter when the server can't read one of its episodes.
            if start >= page.total_record_count {
                break;
            }
        }
        *last = Some(all);
        return Ok(Vec::new());
    };
    let mut items = Vec::new();
    loop {
        let page = jf.items(&by_date(SortOrder::Descending).page(items.len() as u32, EPISODES)).await?.items;
        // Up to a page with nothing new: a scan can add more than one page.
        let last = page.len() < EPISODES as usize
            || page.iter().all(|i| is_missing(i) || known.has(i));
        items.extend(page);
        if last {
            break;
        }
    }
    let mut shows = Vec::new();
    for show in known.added(&items) {
        if let Some(series) = &show[0].series_id
            && has_started(jf, series).await?
        {
            shows.push(show);
        }
    }
    // Only now: after an error the next check finds them again.
    known.learn(&items);
    Ok(shows)
}

fn by_date(order: SortOrder) -> ItemsQuery {
    let mut query = ItemsQuery::new()
        .types([ItemKind::Episode])
        .recursive(true)
        .sort([SortBy::DateCreated], order)
        .fields(["DateCreated"]);
    query.enable_total_record_count = false;
    query.enable_image_types = vec![jellyfin::ImageType::Primary];
    query
}

/// Whether any episode of the show is watched, or partly.
async fn has_started(jf: &jellyfin::Client, series: &str) -> jellyfin::Result<bool> {
    for filter in [ItemFilter::IsPlayed, ItemFilter::IsResumable] {
        let mut query =
            ItemsQuery::new().parent(series).types([ItemKind::Episode]).recursive(true).filter(filter).limit(1);
        query.enable_total_record_count = false;
        if !jf.items(&query).await?.items.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

// ----- Seerr requests -----------------------------------------------------------------

/// The user's requests at the last check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Requests {
    server: String,
    user: u64,
    /// Requests that hadn't arrived.
    waiting: HashSet<u64>,
    /// The highest request id so far.
    newest: u64,
    /// In seconds since 1970, as it can be saved.
    seasons_checked: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Something requested is on the server.
#[derive(Debug, PartialEq)]
pub struct Arrived {
    movie: bool,
    tmdb: u64,
    title: String,
    /// Requested seasons; empty for a movie, or when Seerr doesn't say.
    seasons: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting,
    Arrived,
    /// Some of the show is there. Older Seerr versions don't say on the
    /// request whether that is the part that was requested.
    AskSeasons,
}

/// `completes`: this Seerr marks requests as completed. `first`: at the
/// first check, where asking an older Seerr about every show that is there
/// would take too many requests, so those count as arrived.
fn request_state(r: &MediaRequest, completes: bool, first: bool) -> State {
    if r.status == RequestStatus::Completed {
        return State::Arrived;
    }
    // Of a 4K request only its completion says anything.
    if r.is_4k {
        return State::Waiting;
    }
    match r.media_status {
        // A show stays available when another season is requested.
        MediaStatus::Available if r.seasons.is_empty() || (first && !completes) => State::Arrived,
        MediaStatus::Available | MediaStatus::PartiallyAvailable if !completes && !r.seasons.is_empty() => {
            State::AskSeasons
        }
        _ => State::Waiting,
    }
}

/// Requests of the API key's user that arrived since the last check. The
/// first check for a server only looks.
pub async fn arrived_requests(c: &seerr::Client, last: &mut Option<Requests>) -> Result<Vec<Arrived>, seerr::Error> {
    // Asked every time: the key can be another user's by now.
    let user = c.me().await?.id;
    if last.as_ref().is_some_and(|l| l.server != c.base_url() || l.user != user) {
        *last = None;
    }
    let requests = c.requests_by(user, REQUESTS).await?;
    let completes = requests.iter().any(|r| r.status == RequestStatus::Completed);
    let ask_seasons = last.as_ref().is_none_or(|l| now().abs_diff(l.seasons_checked) >= SEASONS_INTERVAL);
    let mut waiting = HashSet::new();
    let mut arrived = Vec::new();
    for r in &requests {
        // Arrived before: it stays so.
        if last.as_ref().is_some_and(|l| r.id <= l.newest && !l.waiting.contains(&r.id)) {
            continue;
        }
        let there = match request_state(r, completes, last.is_none()) {
            State::Arrived => true,
            State::Waiting => false,
            State::AskSeasons if !ask_seasons => false,
            State::AskSeasons => match c.tv_details(r.tmdb_id).await {
                Ok(show) => has_seasons(&show, &r.seasons),
                Err(e) => {
                    log::info!("seerr show {}: {e}", r.tmdb_id);
                    // Rather silent than announcing something old later.
                    last.is_none()
                }
            },
        };
        if !there {
            waiting.insert(r.id);
        } else if last.is_some() && !r.is_gone() {
            let movie = r.media_type == MediaType::Movie;
            let details = if movie {
                c.movie_details(r.tmdb_id).await.map(|d| (d.title, Vec::new()))
            } else {
                c.tv_details(r.tmdb_id).await.map(|d| (d.name, d.seasons))
            };
            let (title, known) = match details {
                Ok(d) => d,
                Err(e) => {
                    // The next check tries again; the others don't wait for it.
                    log::info!("title of seerr request {}: {e}", r.id);
                    waiting.insert(r.id);
                    continue;
                }
            };
            // One that was deleted before it came counts as complete too.
            let is_gone = |n: &u32| {
                let status = |s: &seerr::SeasonInfo| if r.is_4k { s.status_4k } else { s.status };
                known.iter().any(|s| s.season_number == *n && status(s) == MediaStatus::Deleted)
            };
            let mut seasons: Vec<u32> = r.seasons.iter().copied().filter(|n| !is_gone(n)).collect();
            if seasons.is_empty() && !r.seasons.is_empty() {
                continue;
            }
            seasons.sort_unstable();
            arrived.push(Arrived { movie, tmdb: r.tmdb_id, title, seasons });
        }
    }
    let newest = requests.iter().map(|r| r.id).chain(last.as_ref().map(|l| l.newest)).max().unwrap_or(0);
    let seasons_checked = match last.as_ref() {
        Some(l) if !ask_seasons => l.seasons_checked,
        _ => now(),
    };
    if !arrived.is_empty() {
        // One can be there under another title, see `find_arrived`.
        crate::library_mark::moved();
    }
    *last = Some(Requests { server: c.base_url().to_string(), user, waiting, newest, seasons_checked });
    Ok(arrived)
}

fn has_seasons(show: &seerr::TvDetails, wanted: &[u32]) -> bool {
    wanted.iter().all(|n| show.seasons.iter().any(|s| s.season_number == *n && s.status == MediaStatus::Available))
}

/// What a click on an arrived request opens: its page, if this Jellyfin
/// has it.
pub async fn find_arrived(jf: &jellyfin::Client, a: &Arrived) -> Open {
    let (item_kind, kind) = if a.movie { (ItemKind::Movie, "movie") } else { (ItemKind::Series, "series") };
    let tmdb = a.tmdb.to_string();
    // Asked fresh: the kept library list may be from before it arrived.
    let found = jf.search_kinds(&a.title, &[item_kind], 20).await.unwrap_or_default();
    if let Some(item) = found.iter().find(|i| i.provider_id("Tmdb").is_some_and(|id| id.trim() == tmdb)) {
        return Open::Item(item.id.clone(), kind);
    }
    // Under another title there, for example in another language.
    let library = crate::anime_match::library(jf).await.ok();
    let id = library.and_then(|l| l.by_tmdb(item_kind, a.tmdb).map(|i| i.id.clone()));
    id.map_or(Open::Window, |id| Open::Item(id, kind))
}

// ----- Wording ------------------------------------------------------------------------

/// "S2 · E5 · Low Water". `hide` leaves the name out (Hide spoilers).
fn episode_line(item: &Item, hide: bool) -> String {
    let name = if hide { "" } else { item.name.as_str() };
    let parts: Vec<String> = [episode_code(item), name.to_string()].into_iter().filter(|s| !s.is_empty()).collect();
    if parts.is_empty() { "1 episode".into() } else { parts.join(" · ") }
}

fn show_name(item: &Item) -> String {
    item.series_name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "A series".into())
}

/// One notification per show, or one for all when there are many.
/// `hide_spoilers` leaves out the names of episodes that weren't started.
pub fn episode_notes(shows: &[Vec<Item>], hide_spoilers: bool) -> Vec<Note> {
    let notes = shows
        .iter()
        .filter_map(|episodes| {
            let first = episodes.first()?;
            Some(Note {
                title: show_name(first),
                body: match episodes.len() {
                    1 => format!("New episode: {}", episode_line(first, hide_spoilers && not_started(first))),
                    n => format!("{n} new episodes"),
                },
                open: Open::Item(first.id.clone(), "episode"),
            })
        })
        .collect();
    together(notes, |n| format!("New episodes of {n} series"))
}

pub fn request_note(a: &Arrived, open: Open) -> Note {
    let what = match a.seasons.as_slice() {
        [] => String::new(),
        [0] => ": specials".into(),
        [n] => format!(": season {n}"),
        s => format!(": {} seasons", s.len()),
    };
    Note { title: a.title.clone(), body: format!("Your request has arrived{what}"), open }
}

pub fn download_note(items: &[(Item, bool)], hide_spoilers: bool) -> Option<Note> {
    let (first, started) = items.first()?;
    if first.kind != ItemKind::Episode {
        return Some(Note {
            title: first.name.clone(),
            body: "Finished downloading".into(),
            open: Open::Item(first.id.clone(), "movie"),
        });
    }
    let what = match items.len() {
        1 => episode_line(first, hide_spoilers && !started),
        n => format!("{n} episodes"),
    };
    Some(Note {
        title: show_name(first),
        body: format!("Finished downloading {what}"),
        open: Open::Item(crate::downloads::group_key(first), "download-show"),
    })
}

/// One notification per request, or one for all when there are many.
pub fn request_notes(notes: Vec<Note>) -> Vec<Note> {
    together(notes, |n| format!("{n} requests have arrived"))
}

/// `notes` as they are, or as one under `title` when there are many.
fn together(notes: Vec<Note>, title: impl Fn(usize) -> String) -> Vec<Note> {
    let n = notes.len();
    if n <= MAX_AT_ONCE {
        return notes;
    }
    let names: Vec<&str> = notes.iter().take(MAX_AT_ONCE).map(|n| n.title.as_str()).collect();
    let body = format!("{} and {} more", names.join(", "), n - MAX_AT_ONCE);
    vec![Note { title: title(n), body, open: Open::Window }]
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn episode(series: &str, season: i32, n: i32, added: &str) -> Item {
        Item {
            id: format!("{series}-{season}-{n}-{added}"),
            kind: ItemKind::Episode,
            name: format!("Name {n}"),
            series_id: Some(series.into()),
            series_name: Some(format!("Show {series}")),
            parent_index_number: Some(season),
            index_number: Some(n),
            date_created: Some(added.into()),
            ..Item::default()
        }
    }

    fn known(items: &[Item]) -> Known {
        let mut n = Known::new("a".into());
        n.learn(items);
        n
    }

    fn numbers(shows: &[Vec<Item>]) -> Vec<Vec<i32>> {
        shows.iter().map(|s| s.iter().filter_map(|i| i.index_number).collect()).collect()
    }

    #[test]
    fn only_unwatched_episodes_that_werent_there_are_new() {
        let old = episode("a", 1, 1, "2026-01-01");
        let mut watched = episode("a", 1, 4, "2026-01-05");
        watched.user_data = Some(jellyfin::UserData { played: true, ..Default::default() });
        let now = [
            watched,
            episode("a", 1, 3, "2026-01-04"),
            episode("b", 1, 1, "2026-01-03"),
            episode("a", 1, 2, "2026-01-02"),
            old.clone(),
        ];
        assert_eq!(numbers(&known(&[old]).added(&now)), [vec![2, 3], vec![1]]);
    }

    #[test]
    fn a_better_copy_of_an_episode_isnt_new() {
        let before = known(&[episode("a", 1, 1, "2026-01-01")]);
        assert!(before.added(&[episode("a", 1, 1, "2026-02-01")]).is_empty());
    }

    #[test]
    fn an_episode_listed_as_missing_is_new_once_its_file_is_there() {
        let missing = Item { location_type: Some("Virtual".into()), ..episode("a", 1, 2, "2026-01-01") };
        let before = known(std::slice::from_ref(&missing));
        assert!(before.added(&[missing]).is_empty());
        assert_eq!(numbers(&before.added(&[episode("a", 1, 2, "2026-01-02")])), [[2]]);
    }

    #[test]
    fn episode_wording() {
        let one = vec![vec![episode("a", 2, 5, "x")]];
        assert_eq!(episode_notes(&one, false)[0].body, "New episode: S2 · E5 · Name 5");
        assert_eq!(episode_notes(&one, true)[0].body, "New episode: S2 · E5");
        let two = vec![vec![episode("a", 2, 5, "x"), episode("a", 2, 6, "x")]];
        let note = &episode_notes(&two, false)[0];
        assert_eq!((note.title.as_str(), note.body.as_str()), ("Show a", "2 new episodes"));
        assert_eq!(note.open, Open::Item("a-2-5-x".into(), "episode"));
    }

    #[test]
    fn many_shows_share_a_notification() {
        let shows: Vec<Vec<Item>> = ["a", "b", "c", "d", "e"].iter().map(|s| vec![episode(s, 1, 1, "x")]).collect();
        assert_eq!(episode_notes(&shows[..3], false).len(), 3);
        let all = episode_notes(&shows, false);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "New episodes of 5 series");
        assert_eq!(all[0].body, "Show a, Show b, Show c and 2 more");
    }

    #[test]
    fn download_wording() {
        let ep = |n| (episode("a", 1, n, "x"), false);
        let body = |items: &[(Item, bool)], hide| download_note(items, hide).unwrap().body;
        assert_eq!(body(&[ep(3)], false), "Finished downloading S1 · E3 · Name 3");
        assert_eq!(body(&[ep(3)], true), "Finished downloading S1 · E3");
        // Started already: its name is no spoiler.
        assert_eq!(body(&[(ep(3).0, true)], true), "Finished downloading S1 · E3 · Name 3");
        assert_eq!(body(&[ep(3), ep(4)], true), "Finished downloading 2 episodes");
        let film = Item { id: "f".into(), kind: ItemKind::Movie, name: "Tom & Jerry".into(), ..Item::default() };
        let note = download_note(&[(film, false)], true).unwrap();
        assert_eq!((note.title.as_str(), note.body.as_str()), ("Tom & Jerry", "Finished downloading"));
        assert_eq!(download_note(&[], false), None);
    }

    #[test]
    fn request_wording() {
        let body = |seasons: &[u32]| {
            let a = Arrived { movie: false, tmdb: 1, title: "T".into(), seasons: seasons.to_vec() };
            request_note(&a, Open::Window).body
        };
        assert_eq!(body(&[]), "Your request has arrived");
        assert_eq!(body(&[2]), "Your request has arrived: season 2");
        assert_eq!(body(&[0]), "Your request has arrived: specials");
        assert_eq!(body(&[1, 2]), "Your request has arrived: 2 seasons");
    }

    #[tokio::test]
    async fn new_episodes_of_shows_that_arent_started_are_left_out() {
        let server = MockServer::start().await;
        let device = jellyfin::DeviceInfo { client: "t".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
        let jf = jellyfin::Client::new(&server.uri(), device).unwrap();
        jf.set_session(Some(jellyfin::Session { access_token: "t".into(), user_id: "u".into(), ..Default::default() }));
        let page = |items: &[Item]| ResponseTemplate::new(200).set_body_json(json!({ "Items": items }));
        let newest = |items: &[Item]| Mock::given(path("/Items")).and(query_param("sortBy", "DateCreated")).respond_with(page(items));
        let old = episode("a", 1, 1, "2026-01-01");
        let now = [episode("b", 1, 1, "2026-01-03"), episode("a", 1, 2, "2026-01-02"), old.clone()];
        let started = |series: &'static str, filter: &'static str, items: &[Item]| {
            Mock::given(path("/Items"))
                .and(query_param("parentId", series))
                .and(query_param("filters", filter))
                .respond_with(page(items))
        };

        let mut last = None;
        let first = newest(std::slice::from_ref(&old)).mount_as_scoped(&server).await;
        assert!(new_episodes(&jf, &mut last).await.unwrap().is_empty());
        drop(first);
        newest(&now).mount(&server).await;
        // The server fails halfway: nothing is lost.
        assert!(new_episodes(&jf, &mut last).await.is_err());
        started("a", "IsPlayed", &[]).mount(&server).await;
        started("a", "IsResumable", std::slice::from_ref(&old)).mount(&server).await;
        started("b", "IsPlayed", &[]).mount(&server).await;
        started("b", "IsResumable", &[]).mount(&server).await;
        let shows = new_episodes(&jf, &mut last).await.unwrap();
        assert_eq!(shows.iter().map(|s| s[0].series_id.as_deref()).collect::<Vec<_>>(), [Some("a")]);
        assert!(new_episodes(&jf, &mut last).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_new_episode_behind_a_big_scan_is_found() {
        let server = MockServer::start().await;
        let device = jellyfin::DeviceInfo { client: "t".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
        let jf = jellyfin::Client::new(&server.uri(), device).unwrap();
        jf.set_session(Some(jellyfin::Session { access_token: "t".into(), user_id: "u".into(), ..Default::default() }));
        let page = |items: &[Item]| ResponseTemplate::new(200).set_body_json(json!({ "Items": items }));
        let old = episode("a", 1, 1, "2026-01-01");
        let scan: Vec<Item> = (1..=100).map(|n| episode("b", 1, n, "2026-01-03")).collect();
        let sorted = |order: &'static str, start: &'static str| {
            Mock::given(path("/Items")).and(query_param("sortOrder", order)).and(query_param("startIndex", start))
        };
        sorted("Ascending", "0").respond_with(page(std::slice::from_ref(&old))).mount(&server).await;
        sorted("Descending", "0").respond_with(page(&scan)).mount(&server).await;
        sorted("Descending", "100").respond_with(page(&[episode("a", 1, 2, "2026-01-02"), old.clone()])).mount(&server).await;
        let played = |series: &'static str| {
            Mock::given(path("/Items")).and(query_param("parentId", series))
        };
        played("a").respond_with(page(&[old])).mount(&server).await;
        played("b").respond_with(page(&[])).mount(&server).await;

        let mut last = None;
        assert!(new_episodes(&jf, &mut last).await.unwrap().is_empty());
        assert_eq!(numbers(&new_episodes(&jf, &mut last).await.unwrap()), [[2]]);
        assert!(new_episodes(&jf, &mut last).await.unwrap().is_empty());
    }

    /// What the first look misses would be news at the next one.
    #[tokio::test]
    async fn an_unreadable_episode_does_not_end_the_first_look() {
        let server = MockServer::start().await;
        let device = jellyfin::DeviceInfo { client: "t".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
        let jf = jellyfin::Client::new(&server.uri(), device).unwrap();
        jf.set_session(Some(jellyfin::Session { access_token: "t".into(), user_id: "u".into(), ..Default::default() }));
        // The server counts it, but leaves it out of the first page.
        let all: Vec<Item> = (2..=1001).map(|n| episode("a", 1, n, "2026-01-01")).collect();
        for (start, items) in [("0", &all[..999]), ("1000", &all[999..])] {
            Mock::given(path("/Items"))
                .and(query_param("startIndex", start))
                .and(query_param("enableUserData", "false"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": items, "TotalRecordCount": 1001 })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let mut last = None;
        assert!(new_episodes(&jf, &mut last).await.unwrap().is_empty());
        assert!(all.iter().all(|e| last.as_ref().unwrap().has(e)));
    }

    /// Seerr with user 7's `requests`: (id, type, request status, media status, seasons).
    async fn seerr_answers(server: &MockServer, requests: &[(u64, &str, u32, u32, &[u32])]) -> wiremock::MockGuard {
        let results: Vec<_> = requests
            .iter()
            .map(|(id, kind, status, media, seasons)| {
                json!({ "id": id, "type": kind, "status": status, "is4k": false,
                    "media": { "tmdbId": id * 10, "mediaType": kind, "status": media },
                    "seasons": seasons.iter().map(|n| json!({ "seasonNumber": n, "status": 2 })).collect::<Vec<_>>() })
            })
            .collect();
        Mock::given(path("/api/v1/request"))
            .and(query_param("requestedBy", "7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": results })))
            .mount_as_scoped(server)
            .await
    }

    async fn seerr() -> (MockServer, seerr::Client) {
        let server = MockServer::start().await;
        let json_at = |p: &str, body| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body));
        json_at("/api/v1/auth/me", json!({ "id": 7, "displayName": "k", "permissions": 2 })).mount(&server).await;
        json_at("/api/v1/movie/20", json!({ "id": 20, "title": "Film" })).mount(&server).await;
        let client = seerr::Client::new(&server.uri(), "key").unwrap();
        (server, client)
    }

    async fn show_with_seasons(server: &MockServer, statuses: &[(u32, u32)]) -> wiremock::MockGuard {
        let seasons: Vec<_> = statuses.iter().map(|(n, _)| json!({ "seasonNumber": n, "name": "S" })).collect();
        let info: Vec<_> = statuses.iter().map(|(n, s)| json!({ "seasonNumber": n, "status": s })).collect();
        Mock::given(path("/api/v1/tv/30"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 30, "name": "Show", "seasons": seasons, "mediaInfo": { "status": 4, "seasons": info }
            })))
            .mount_as_scoped(server)
            .await
    }

    #[tokio::test]
    async fn a_request_is_announced_once_when_it_arrives() {
        let (server, c) = seerr().await;
        let mut last = None;
        // 1 was there already; 2 is on its way.
        let m = seerr_answers(&server, &[(2, "movie", 2, 3, &[]), (1, "movie", 5, 5, &[])]).await;
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        drop(m);
        let _m = seerr_answers(&server, &[(2, "movie", 5, 5, &[]), (1, "movie", 5, 5, &[])]).await;
        let film = Arrived { movie: true, tmdb: 20, title: "Film".into(), seasons: vec![] };
        assert_eq!(arrived_requests(&c, &mut last).await.unwrap(), [film]);
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_older_seerr_is_asked_which_seasons_are_there() {
        let (server, c) = seerr().await;
        let _m = seerr_answers(&server, &[(3, "tv", 2, 4, &[2])]).await;
        let mut last = None;
        let tv = show_with_seasons(&server, &[(1, 5), (2, 3)]).await;
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        drop(tv);
        let _tv = show_with_seasons(&server, &[(1, 5), (2, 5)]).await;
        // Not asked again so soon.
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        if let Some(l) = &mut last {
            l.seasons_checked -= SEASONS_INTERVAL;
        }
        let show = Arrived { movie: false, tmdb: 30, title: "Show".into(), seasons: vec![2] };
        assert_eq!(arrived_requests(&c, &mut last).await.unwrap(), [show]);
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_season_there_from_the_start_isnt_news_later() {
        let (server, c) = seerr().await;
        let _m = seerr_answers(&server, &[(3, "tv", 2, 4, &[1])]).await;
        let _tv = show_with_seasons(&server, &[(1, 5), (2, 3)]).await;
        let mut last = None;
        for _ in 0..3 {
            assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
            if let Some(l) = &mut last {
                l.seasons_checked -= SEASONS_INTERVAL;
            }
        }
    }

    #[tokio::test]
    async fn another_season_of_a_show_that_is_there_waits_for_that_season() {
        let (server, c) = seerr().await;
        let mut last = None;
        let m = seerr_answers(&server, &[]).await;
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        drop(m);
        // The show is available as a whole; season 2 was only just requested.
        let _m = seerr_answers(&server, &[(3, "tv", 2, 5, &[2])]).await;
        let _tv = show_with_seasons(&server, &[(1, 5), (2, 3)]).await;
        if let Some(l) = &mut last {
            l.seasons_checked -= SEASONS_INTERVAL;
        }
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        assert!(last.unwrap().waiting.contains(&3));
    }

    #[tokio::test]
    async fn a_title_seerr_cannot_find_does_not_hold_back_the_others() {
        let (server, c) = seerr().await;
        let mut last = None;
        let m = seerr_answers(&server, &[(5, "movie", 2, 3, &[]), (2, "movie", 2, 3, &[])]).await;
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        drop(m);
        // Movie 50 has no answer (404).
        let _m = seerr_answers(&server, &[(5, "movie", 5, 5, &[]), (2, "movie", 5, 5, &[])]).await;
        let got = arrived_requests(&c, &mut last).await.unwrap();
        assert_eq!(got.iter().map(|a| a.tmdb).collect::<Vec<_>>(), [20]);
    }

    #[tokio::test]
    async fn what_was_deleted_before_it_came_has_not_arrived() {
        let (server, c) = seerr().await;
        let mut last = None;
        let m = seerr_answers(&server, &[(2, "movie", 2, 3, &[]), (3, "tv", 2, 4, &[1, 2])]).await;
        let tv = show_with_seasons(&server, &[(1, 5), (2, 3)]).await;
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
        drop((m, tv));
        // Seerr calls them complete, although one season is all that is there.
        let _m = seerr_answers(&server, &[(2, "movie", 5, 7, &[]), (3, "tv", 5, 4, &[1, 2])]).await;
        let _tv = show_with_seasons(&server, &[(1, 5), (2, 7)]).await;
        let show = Arrived { movie: false, tmdb: 30, title: "Show".into(), seasons: vec![1] };
        assert_eq!(arrived_requests(&c, &mut last).await.unwrap(), [show]);
        assert!(arrived_requests(&c, &mut last).await.unwrap().is_empty());
    }

    #[test]
    fn a_season_requested_before_the_start_still_waits_for_completion() {
        let r = MediaRequest {
            id: 1,
            status: RequestStatus::Approved,
            media_type: MediaType::Tv,
            tmdb_id: 1,
            is_4k: false,
            media_status: MediaStatus::Available,
            seasons: vec![2],
            media_status_4k: MediaStatus::Unknown,
            seasons_done: 0,
            created_at: None,
            requested_by: None,
            jellyfin_id: None,
            download: None,
        };
        assert_eq!(request_state(&r, true, true), State::Waiting);
        assert_eq!(request_state(&r, false, true), State::Arrived);
        assert_eq!(request_state(&r, false, false), State::AskSeasons);
    }

    #[test]
    fn a_4k_request_has_arrived_only_when_completed() {
        let r = MediaRequest {
            id: 1,
            status: RequestStatus::Approved,
            media_type: MediaType::Movie,
            tmdb_id: 1,
            is_4k: true,
            media_status: MediaStatus::Available,
            seasons: vec![],
            media_status_4k: MediaStatus::Unknown,
            seasons_done: 0,
            created_at: None,
            requested_by: None,
            jellyfin_id: None,
            download: None,
        };
        assert_eq!(request_state(&r, false, false), State::Waiting);
        assert_eq!(request_state(&MediaRequest { is_4k: false, ..r.clone() }, false, false), State::Arrived);
        assert_eq!(request_state(&MediaRequest { status: RequestStatus::Completed, ..r }, true, false), State::Arrived);
    }
}
