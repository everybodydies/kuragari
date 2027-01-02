//! Answers kept across restarts: what costs a request and what doesn't, and
//! that the user's own changes always show.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use trackers::anilist::{Browse, BrowseSort, Client, EntryEdit, ListStatus, Refresh, Season, Shelf};
use trackers::{AppInfo, Error};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, Vec<u8>>>);

impl Shelf for Memory {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn put(&self, key: &str, bytes: &[u8]) {
        self.0.lock().unwrap().insert(key.into(), bytes.into());
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
    fn clear(&self, prefix: &str, but: Option<&str>) {
        self.0.lock().unwrap().retain(|k, _| !k.starts_with(prefix) || but.is_some_and(|b| k.starts_with(b)));
    }
}

impl Memory {
    /// As if `ms` had gone by since everything was kept.
    fn age(&self, ms: i64) {
        for (key, bytes) in self.0.lock().unwrap().iter_mut() {
            if key.ends_with(":own") {
                let mut own: Value = serde_json::from_slice(bytes).unwrap();
                for at in ["at", "changed"] {
                    own[at] = json!((own[at].as_i64().unwrap() - ms).max(0));
                }
                for c in own["changes"].as_object_mut().unwrap().values_mut() {
                    c[0] = json!(c[0].as_i64().unwrap() - ms);
                }
                *bytes = serde_json::to_vec(&own).unwrap();
            } else {
                let at = i64::from_le_bytes(bytes[..8].try_into().unwrap()) - ms;
                bytes[..8].copy_from_slice(&at.to_le_bytes());
            }
        }
    }
    fn keys(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// Another start of the app, signed in with `token`.
fn start(a: &AniList, shelf: &Arc<Memory>, token: &str) -> Client {
    Client::with_options(token, &a.server.uri(), AppInfo::new("kuragari-test", "1.0")).saving_on(shelf.clone())
}

fn media(id: u64, entry: Value) -> Value {
    json!({ "id": id, "type": "ANIME", "status": "FINISHED", "endDate": { "year": 2001, "month": 4 }, "title": { "userPreferred": format!("Show {id}") }, "mediaListEntry": entry })
}

fn entry(id: u64, status: &str, progress: u32) -> Value {
    json!({ "id": id, "status": status, "progress": progress, "score": 0 })
}

/// Longer than two clock ticks, so that what follows is later.
async fn tick() {
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
}

fn status(p: &trackers::anilist::AnimePage) -> Option<(ListStatus, u32)> {
    let e = p.found.media_list_entry.as_ref()?;
    Some((e.status?, e.progress.unwrap_or(0)))
}

/// An AniList that answers what the app asks. `list` is what is on the
/// viewer's list: (anime, entry).
struct AniList {
    server: MockServer,
    log: Arc<Mutex<Vec<&'static str>>>,
}

impl AniList {
    /// What was asked since the last look, by a word of each query.
    fn asked(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.log.lock().unwrap())
    }
}

async fn anilist(list: Vec<(u64, Value)>, airing: Option<i64>) -> AniList {
    let server = MockServer::start().await;
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    let answer = move |req: &Request| {
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        let (q, vars) = (body["query"].as_str().unwrap(), &body["variables"]);
        let words = [
            ("SaveMediaListEntry(", "save"), ("DeleteMediaListEntry(", "delete"), ("Viewer", "viewer"), ("nextAiringEpisode { episode airingAt } } } } } }", "followed"),
            ("updatedAt", "list"), ("MediaListCollection", "standings"), ("r1: Page", "rows"), ("r0: Page", "row"), ("id_in: $ids", "recommended"), ("media(", "browse"),
        ];
        seen.lock().unwrap().push(words.into_iter().find(|w| q.contains(w.0)).map_or("page", |w| w.1));
        let on_list = |id: u64| list.iter().find(|(m, _)| *m == id).map_or(Value::Null, |(_, e)| e.clone());
        let data = if q.contains("SaveMediaListEntry(") {
            let progress = vars["progress"].as_u64().unwrap_or(0);
            json!({ "SaveMediaListEntry": { "id": vars["id"].as_u64().unwrap_or(70), "mediaId": vars["mediaId"], "status": vars["status"], "progress": progress, "score": 0 } })
        } else if q.contains("DeleteMediaListEntry(") {
            json!({ "DeleteMediaListEntry": { "deleted": true } })
        } else if q.contains("Viewer") {
            json!({ "Viewer": { "id": 1, "name": "me" } })
        } else if q.contains("MediaListCollection") {
            let entries = list.iter().map(|(id, e)| {
                let mut e = e.clone();
                (e["media"], e["mediaId"]) = (media(*id, Value::Null), json!(id));
                e
            });
            json!({ "MediaListCollection": { "lists": [{ "entries": entries.collect::<Vec<_>>() }] } })
        } else if q.contains("r0: Page") {
            let rows = q.matches(": Page(").count();
            (0..rows).map(|i| (format!("r{i}"), json!({ "media": [media(5, on_list(5))] }))).collect::<serde_json::Map<_, _>>().into()
        } else if q.contains("id_in: $ids") {
            let one = |id: &Value| json!({ "id": id, "recommendations": { "nodes": [{ "rating": 5, "mediaRecommendation": media(5, on_list(5)) }] } });
            json!({ "Page": { "media": vars["ids"].as_array().unwrap().iter().map(one).collect::<Vec<_>>() } })
        } else if q.contains("airingSchedules(") && !q.contains("Media(id") {
            json!({ "Page": { "airingSchedules": [] } })
        } else if q.contains("media(") {
            json!({ "Page": { "pageInfo": { "hasNextPage": false }, "media": [media(5, on_list(5))] } })
        } else {
            let id = vars["id"].as_u64().unwrap();
            let mut m = media(id, on_list(id));
            m["relations"] = json!({ "edges": [{ "relationType": "SEQUEL", "node": media(6, on_list(6)) }] });
            if let Some(at) = airing {
                (m["status"], m["nextAiringEpisode"]) = (json!("RELEASING"), json!({ "episode": 3, "airingAt": at }));
            }
            json!({ "Media": m })
        };
        ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
    };
    Mock::given(wiremock::matchers::method("POST")).respond_with(answer).mount(&server).await;
    AniList { server, log }
}

#[tokio::test]
async fn a_finished_anime_is_asked_for_once_a_week() {
    let a = anilist(vec![(5, entry(50, "CURRENT", 3))], None).await;
    let shelf = Arc::new(Memory::default());
    start(&a, &shelf, "me").anime_page(5).await.unwrap();
    assert_eq!(a.asked(), ["page"]);
    // The app starts again a few days later: only where the viewer stands is asked, once for all pages.
    shelf.age(3 * DAY);
    let c = start(&a, &shelf, "me");
    let p = c.anime_page(5).await.unwrap();
    assert_eq!(status(&p), Some((ListStatus::Current, 3)));
    assert_eq!(a.asked(), ["viewer", "standings"]);
    c.anime_page(5).await.unwrap();
    assert!(a.asked().is_empty());
    shelf.age(5 * DAY);
    c.anime_page(5).await.unwrap();
    assert_eq!(a.asked(), ["page"]);
}

#[tokio::test]
async fn an_airing_anime_is_asked_for_again_once_its_episode_airs() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let a = anilist(vec![], Some(i64::try_from(now).unwrap() - 1800)).await;
    // (minutes since it was asked for, asked again): the episode aired half
    // an hour ago.
    for (minutes, again) in [(20, false), (40, true)] {
        let shelf = Arc::new(Memory::default());
        start(&a, &shelf, "me").anime_page(5).await.unwrap();
        shelf.age(minutes * 60_000);
        a.asked();
        start(&a, &shelf, "me").anime_page(5).await.unwrap();
        assert_eq!(a.asked().contains(&"page"), again, "after {minutes} minutes");
    }
}

#[tokio::test]
async fn changes_made_here_show_in_what_was_kept_before() {
    let a = anilist(vec![(5, entry(50, "CURRENT", 3)), (6, entry(60, "PLANNING", 0))], None).await;
    let shelf = Arc::new(Memory::default());
    let c = start(&a, &shelf, "me");
    c.anime_list(1).await.unwrap();
    c.anime_page(5).await.unwrap();
    c.save_entry(5, Some(50), &EntryEdit { status: Some(ListStatus::Completed), progress: Some(12), ..Default::default() }).await.unwrap();
    c.delete_entry(60).await.unwrap();
    a.asked();
    let p = c.anime_page(5).await.unwrap();
    assert_eq!(status(&p), Some((ListStatus::Completed, 12)));
    assert_eq!(p.related[0].found.media_list_entry, None, "taken off the list");
    assert!(a.asked().is_empty());
    // Also after a restart, and in what shows before AniList answers.
    let c = start(&a, &shelf, "me").last_known();
    let p = c.anime_page(5).await.unwrap();
    assert_eq!((status(&p), &p.related[0].found.media_list_entry), (Some((ListStatus::Completed, 12)), &None));
    let list = c.anime_list(1).await.unwrap();
    assert_eq!(list.iter().map(|e| (e.id, e.status, e.progress)).collect::<Vec<_>>(), [(50, Some(ListStatus::Completed), Some(12))]);
    assert!(a.asked().is_empty(), "last_known never asks");
    // The list from before them isn't passed off as AniList's.
    start(&a, &shelf, "me").anime_list(1).await.unwrap();
    assert_eq!(a.asked(), ["list"]);
}

#[tokio::test]
async fn changes_made_elsewhere_show_once_the_list_was_read() {
    let shelf = Arc::new(Memory::default());
    let before = anilist(vec![(5, entry(50, "CURRENT", 3))], None).await;
    start(&before, &shelf, "me").anime_page(5).await.unwrap();
    tick().await;
    let after = anilist(vec![(5, entry(50, "CURRENT", 7)), (6, entry(60, "DROPPED", 1))], None).await;
    let c = start(&after, &shelf, "me");
    c.anime_list(1).await.unwrap();
    let p = c.anime_page(5).await.unwrap();
    assert_eq!(status(&p), Some((ListStatus::Current, 7)));
    assert_eq!(p.related[0].found.media_list_entry.as_ref().and_then(|e| e.status), Some(ListStatus::Dropped));
    assert_eq!(after.asked(), ["list"]);
    // It may have been changed on the website: the standings are asked again.
    tick().await;
    c.refresh(Refresh::Own);
    tick().await;
    c.anime_page(5).await.unwrap();
    assert_eq!(after.asked(), ["viewer", "standings"]);
}

#[tokio::test]
async fn discover_asks_only_for_the_rows_that_move() {
    let a = anilist(vec![], None).await;
    let shelf = Arc::new(Memory::default());
    let base = Browse { descending: true, ..Browse::default() };
    let rows = [
        Browse { sort: BrowseSort::Trending, ..base.clone() },
        Browse { season: Some(Season::Fall), year: Some(2026), ..base.clone() },
        Browse { sort: BrowseSort::Score, ..base.clone() },
    ];
    let open = async |c: &Client| {
        c.anime_list(1).await.unwrap();
        assert_eq!(c.browse_rows(&rows, 20).await.unwrap().iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1]);
        assert_eq!(c.recommendations(&[1, 2]).await.unwrap().iter().map(|r| r.source).collect::<Vec<_>>(), [1, 2]);
    };
    let c = start(&a, &shelf, "me");
    open(&c).await;
    assert_eq!(a.asked(), ["list", "rows", "recommended"]);
    shelf.age(HOUR);
    open(&start(&a, &shelf, "me")).await;
    assert_eq!(a.asked(), ["list"]);
    shelf.age(7 * HOUR);
    open(&start(&a, &shelf, "me")).await;
    assert_eq!(a.asked(), ["list", "row"], "only Trending");
    // Another favourite: only its recommendations are new.
    let c = start(&a, &shelf, "me");
    c.recommendations(&[1, 2, 3]).await.unwrap();
    assert_eq!(a.asked(), ["recommended"]);
    // Refresh by hand.
    tick().await;
    c.refresh(Refresh::Discover);
    c.browse_rows(&rows, 20).await.unwrap();
    assert_eq!(a.asked(), ["rows"]);
}

#[tokio::test]
async fn what_is_known_of_discover_shows_without_the_rest() {
    let a = anilist(vec![], None).await;
    let shelf = Arc::new(Memory::default());
    let (known, new) = (Browse::default(), Browse { sort: BrowseSort::Trending, ..Browse::default() });
    let c = start(&a, &shelf, "me");
    c.browse_rows(std::slice::from_ref(&known), 20).await.unwrap();
    c.recommendations(&[1]).await.unwrap();
    let last = c.last_known();
    assert_eq!(last.browse_rows(&[new.clone(), known], 20).await.unwrap().iter().map(Vec::len).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(last.recommendations(&[2, 1]).await.unwrap().iter().map(|r| r.source).collect::<Vec<_>>(), [1]);
    assert!(last.browse_rows(&[new], 20).await.is_err());
    assert!(last.recommendations(&[2]).await.is_err());
}

#[tokio::test]
async fn a_week_is_settled_only_if_asked_for_after_it() {
    let a = anilist(vec![], None).await;
    let now = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
    let week = |to: i64| (to - 7 * 86_400, to);
    // It ended two days ago. Asked for a day before its end, or just now?
    for (asked_for, asks) in [(3 * DAY, 1), (0, 0)] {
        let shelf = Arc::new(Memory::default());
        let (from, to) = week(now - 2 * 86_400);
        start(&a, &shelf, "me").airing_schedule(&[5], from, to).await.unwrap();
        shelf.age(asked_for);
        a.asked();
        start(&a, &shelf, "me").airing_schedule(&[5], from, to).await.unwrap();
        assert_eq!(a.asked().len(), asks, "asked for {asked_for} ms ago");
    }
}

#[tokio::test]
async fn a_search_without_listed_titles_is_never_kept() {
    let a = anilist(vec![], None).await;
    let shelf = Arc::new(Memory::default());
    let c = start(&a, &shelf, "me");
    c.anime_list(1).await.unwrap();
    a.asked();
    for (unlisted, times) in [(true, 2), (false, 1)] {
        let b = Browse { search: "sword".into(), unlisted, ..Browse::default() };
        c.browse(&b, 1, 40).await.unwrap();
        c.browse(&b, 1, 40).await.unwrap();
        assert_eq!(a.asked().len(), times, "unlisted: {unlisted}");
    }
}

#[tokio::test]
async fn signing_out_leaves_nothing_and_another_account_sees_nothing() {
    let a = anilist(vec![(5, entry(50, "CURRENT", 3))], None).await;
    let shelf = Arc::new(Memory::default());
    shelf.put("score:5", b"8");
    let c = start(&a, &shelf, "me");
    c.anime_page(5).await.unwrap();
    assert!(shelf.keys() > 1);
    c.forget_saved();
    assert_eq!(shelf.keys(), 1, "only what isn't AniList's answer");
    // One still on its way isn't kept.
    c.anime_page(5).await.unwrap();
    assert_eq!(shelf.keys(), 1);
    // The sign-in ran out while the app was closed.
    start(&a, &shelf, "me").anime_page(5).await.unwrap();
    let other = start(&a, &shelf, "someone else");
    assert_eq!(shelf.keys(), 1);
    assert!(matches!(other.last_known().anime_page(5).await, Err(Error::InvalidInput(_))));
}

/// What was kept but is too old isn't passed off as an answer.
#[tokio::test]
async fn a_failure_shows_although_something_old_is_kept() {
    let a = anilist(vec![], None).await;
    let shelf = Arc::new(Memory::default());
    start(&a, &shelf, "me").anime_page(5).await.unwrap();
    shelf.age(30 * DAY);
    let c = start(&a, &shelf, "me");
    a.server.reset().await;
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "30"))
        .mount(&a.server)
        .await;
    assert!(matches!(c.anime_page(5).await, Err(Error::RateLimited { .. })));
    assert!(c.last_known().anime_page(5).await.is_ok());
}
