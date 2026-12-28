//! The Simkl library sync against wiremock. Shapes follow the examples of
//! <https://api.simkl.org/api-reference/simkl/get-all-items>,
//! `get-activities` and `get-user-ratings`.

use serde_json::{Value, json};
use trackers::simkl::{Catalog, Client, Grant, LibrarySnapshot, ListName};
use trackers::{AppInfo, Error};
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const T1: &str = "2026-12-01T10:00:00Z";
const T2: &str = "2026-12-02T10:00:00Z";

fn client(server: &MockServer) -> Client {
    Client::with_options("id", Grant::legacy("token"), &server.uri(), AppInfo::new("kuragari-test", "1"))
}

fn activities(all: &str) -> Value {
    let list = json!({ "all": T1, "rated_at": T1, "watching": T1, "plantowatch": null, "completed": T1, "hold": null, "dropped": null, "removed_from_list": null });
    json!({ "all": all, "settings": { "all": T1 }, "tv_shows": list, "anime": list, "movies": list })
}

fn show(id: u64, title: &str, status: &str, rating: Value) -> Value {
    json!({
        "added_to_watchlist_at": "2026-11-01T00:00:00Z", "last_watched_at": "2026-11-20T20:00:00Z", "user_rated_at": null,
        "user_rating": rating, "status": status, "last_watched": "S01E03", "next_to_watch": "S01E04",
        "watched_episodes_count": 3, "total_episodes_count": 10, "not_aired_episodes_count": 2,
        "show": { "title": title, "poster": "12/abc", "year": 2024, "ids": { "simkl": id, "slug": "x", "tvdb": "81189", "imdb": "tt1", "tmdb": "1396" } }
    })
}

async fn answer(server: &MockServer, at: &str, since: Option<&str>, times: u64, body: Value) {
    let m = Mock::given(method("GET")).and(path(at));
    let m = match since {
        Some(s) => m.and(query_param("date_from", s)),
        None => m.and(query_param_is_missing("date_from")),
    };
    m.respond_with(ResponseTemplate::new(200).set_body_json(body)).expect(times).mount(server).await;
}

/// A library read in full: one show, one movie, one anime.
async fn first(server: &MockServer) -> LibrarySnapshot {
    answer(server, "/sync/activities", None, 1, activities(T1)).await;
    answer(server, "/sync/all-items/shows", None, 1, json!({ "shows": [show(1, "Harbour Nine", "watching", json!(8)), { "status": "watching", "show": { "ids": {} } }] })).await;
    answer(server, "/sync/all-items/movies", None, 1, json!({ "movies": [{
        "added_to_watchlist_at": "2026-11-01T00:00:00Z", "last_watched_at": null, "user_rated_at": null, "user_rating": null,
        "status": "plantowatch", "last_watched": null, "next_to_watch": null,
        "watched_episodes_count": 0, "total_episodes_count": 0, "not_aired_episodes_count": 0,
        "movie": { "title": "Salt", "poster": null, "year": null, "ids": { "simkl": 2, "tmdb": "550" } }
    }] })).await;
    let mut anime = show(3, "Souvenir", "hold", Value::Null);
    anime["anime_type"] = json!("ova");
    anime["memo"] = json!({ "text": "Watch the film first", "is_private": true });
    anime["show"]["en_title"] = json!("Keepsake");
    anime["show"]["ids"] = json!({ "simkl": 3, "anilist": "154587", "mal": "52991" });
    answer(server, "/sync/all-items/anime", None, 1, json!({ "anime": [anime] })).await;
    client(server).library(None).await.unwrap()
}

#[tokio::test]
async fn the_first_time_every_catalog_is_read_in_full() {
    let server = MockServer::start().await;
    let library = first(&server).await;
    let [tv, movie, anime] = library.items.as_slice() else { panic!("{:?}", library.items) };
    assert_eq!((tv.id, tv.catalog, tv.list, tv.rating), (1, Catalog::Tv, ListName::Watching, Some(8)));
    assert_eq!((tv.watched, tv.total, tv.not_aired, tv.year), (3, 10, 2, Some(2024)));
    assert_eq!((tv.ids.tvdb, tv.ids.tmdb, tv.last_watched_at.as_deref()), (Some(81189), Some(1396), Some("2026-11-20T20:00:00Z")));
    assert_eq!(tv.poster_url().as_deref(), Some("https://wsrv.nl/?url=https://simkl.in/posters/12/abc_m.webp&q=90"));
    assert_eq!((movie.catalog, movie.list, movie.year, movie.rating), (Catalog::Movie, ListName::PlanToWatch, None, None));
    assert_eq!((anime.title.as_str(), anime.anime_type.as_deref(), anime.ids.anilist), ("Keepsake", Some("ova"), Some(154587)));
    assert_eq!((tv.note.as_deref(), anime.note.as_deref()), (None, Some("Watch the film first")));
    // What is saved loads back equal.
    let saved = serde_json::to_string(&library).unwrap();
    assert_eq!(serde_json::from_str::<LibrarySnapshot>(&saved).unwrap(), library);
}

#[tokio::test]
async fn nothing_is_read_again_while_nothing_changed() {
    let server = MockServer::start().await;
    let library = first(&server).await;
    server.reset().await;
    // Any other request would get a 404 and fail this.
    answer(&server, "/sync/activities", None, 1, activities(T1)).await;
    assert_eq!(client(&server).library(Some(library.clone())).await.unwrap(), library);
}

#[tokio::test]
async fn only_what_moved_is_asked_for() {
    let server = MockServer::start().await;
    let library = first(&server).await;
    server.reset().await;
    let mut now = activities(T2);
    now["tv_shows"]["completed"] = json!(T2);
    now["anime"]["rated_at"] = json!(T2);
    now["movies"]["removed_from_list"] = json!(T2);
    answer(&server, "/sync/activities", None, 1, now).await;
    answer(&server, "/sync/all-items/shows", Some(T1), 1, json!({ "shows": [show(1, "Harbour Nine", "completed", json!(9)), show(9, "New", "plantowatch", Value::Null)] })).await;
    answer(&server, "/sync/ratings/anime", Some(T1), 1, json!({ "anime": [{ "user_rating": 7, "user_rated_at": T2, "status": "hold", "show": { "title": "x", "ids": { "simkl": 3 } } }] })).await;
    answer(&server, "/sync/all-items/movies", None, 1, json!({})).await;
    let next = client(&server).library(Some(library)).await.unwrap();
    let seen: Vec<_> = next.items.iter().map(|i| (i.id, i.list, i.rating)).collect();
    assert_eq!(seen, [(1, ListName::Completed, Some(9)), (3, ListName::Hold, Some(7)), (9, ListName::PlanToWatch, None)]);
}

#[tokio::test]
async fn a_removed_rating_is_cleared() {
    let server = MockServer::start().await;
    let library = first(&server).await;
    server.reset().await;
    let mut now = activities(T2);
    now["tv_shows"]["rated_at"] = json!(T2);
    answer(&server, "/sync/activities", None, 1, now).await;
    answer(&server, "/sync/ratings/shows", Some(T1), 1, json!({ "shows": [{ "user_rating": null, "user_rated_at": null, "status": "watching", "show": { "ids": { "simkl": 1 } } }] })).await;
    let next = client(&server).library(Some(library)).await.unwrap();
    assert_eq!((next.items[0].rating, next.items.len()), (None, 3));
}

/// Simkl's older apps get "notinteresting" for "dropped" everywhere.
#[tokio::test]
async fn the_older_name_of_dropped() {
    let server = MockServer::start().await;
    let library = first(&server).await;
    server.reset().await;
    let mut now = activities(T2);
    now["tv_shows"]["notinteresting"] = json!(T2);
    answer(&server, "/sync/activities", None, 1, now).await;
    answer(&server, "/sync/all-items/shows", Some(T1), 1, json!({ "shows": [show(1, "Harbour Nine", "notinteresting", Value::Null)] })).await;
    let next = client(&server).library(Some(library)).await.unwrap();
    assert_eq!(next.items[0].list, ListName::Dropped);
}

/// A fresh account has no activity at all, and empty lists answer `null`.
#[tokio::test]
async fn an_empty_account() {
    let server = MockServer::start().await;
    answer(&server, "/sync/activities", None, 2, json!({ "all": null, "tv_shows": null })).await;
    for list in ["shows", "movies", "anime"] {
        answer(&server, &format!("/sync/all-items/{list}"), None, 2, Value::Null).await;
    }
    let c = client(&server);
    let library = c.library(None).await.unwrap();
    assert!(library.items.is_empty());
    // Without a time to go by, everything is read again.
    assert!(c.library(Some(library)).await.unwrap().items.is_empty());
}

#[tokio::test]
async fn a_failure_halfway_is_an_error() {
    let server = MockServer::start().await;
    answer(&server, "/sync/activities", None, 1, activities(T1)).await;
    answer(&server, "/sync/all-items/shows", None, 1, json!({})).await;
    Mock::given(path("/sync/all-items/movies")).respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "30")).mount(&server).await;
    assert!(matches!(client(&server).library(None).await, Err(Error::RateLimited { .. })));
}
