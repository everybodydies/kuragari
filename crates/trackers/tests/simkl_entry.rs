//! Reading and changing one entry on Simkl against wiremock. Shapes follow
//! the examples of <https://api.simkl.org/api-reference/simkl/get-watched>,
//! `add-to-list`, `add-to-history`, `edit-memos` and `edit-history-dates`.

use serde_json::{Value, json};
use trackers::simkl::{Catalog, Client, EntryEdit, Finished, Grant, ListName};
use trackers::{AppInfo, Error};
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer) -> Client {
    Client::with_options("id", Grant::legacy("token"), &server.uri(), AppInfo::new("kuragari-test", "1"))
}

/// Expects `body` once at `at`, in the order these are mounted.
async fn takes(server: &MockServer, at: &str, body: Value, answer: Value) {
    Mock::given(method("POST"))
        .and(path(at))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(201).set_body_json(answer))
        .expect(1)
        .mount(server)
        .await;
}

fn done() -> Value {
    json!({ "added": { "movies": 0, "shows": 1, "episodes": 2 }, "not_found": { "movies": [], "shows": [], "episodes": [] } })
}

async fn paths(server: &MockServer) -> Vec<String> {
    server.received_requests().await.unwrap().iter().map(|r| r.url.path().to_owned()).collect()
}

#[tokio::test]
async fn progress_lists_every_episode_in_order() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/watched"))
        .and(query_param("extended", "episodes"))
        .and(body_json(json!([{ "ids": { "simkl": 7 }, "type": "show" }])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "result": true, "simkl": 7, "list": "watching", "last_watched_at": "2026-05-15T00:35:15Z",
            "episodes_total": 4, "episodes_aired": 3, "episodes_to_be_aired": 1, "episodes_watched": 1,
            "seasons": [
                { "number": 2, "episodes": [{ "number": 1, "watched": false, "aired": false, "last_watched_at": null }] },
                { "number": 0, "episodes": [{ "number": 1, "watched": true, "aired": true }] },
                { "number": 1, "episodes": [
                    { "number": 2, "watched": false, "aired": true, "last_watched_at": null },
                    { "number": 1, "watched": true, "aired": true, "last_watched_at": "2026-05-15T00:35:15Z" }
                ] }
            ]
        }])))
        .mount(&server)
        .await;
    let p = client(&server).progress(Catalog::Anime, 7).await.unwrap();
    assert_eq!((p.list, p.total), (Some(ListName::Watching), 4));
    let seen: Vec<_> = p.episodes.iter().map(|e| (e.season, e.number, e.watched, e.aired)).collect();
    assert_eq!(seen, [(1, 1, true, true), (1, 2, false, true), (2, 1, false, false)], "specials don't count");
    assert_eq!(p.episodes[0].watched_at.as_deref(), Some("2026-05-15T00:35:15Z"));
}

#[tokio::test]
async fn progress_of_several_shows_is_one_request() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/watched"))
        .and(query_param("extended", "episodes"))
        .and(body_json(json!([{ "ids": { "simkl": 7 }, "type": "show" }, { "ids": { "simkl": 8 }, "type": "show" }])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "result": "not_found" },
            { "result": true, "seasons": [{ "number": 1, "episodes": [{ "number": 1, "watched": true, "aired": true }] }] }
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let got = client(&server).progress_of(&[7, 8]).await.unwrap();
    assert_eq!(got.len(), 1);
    assert!(got[&8].episodes[0].watched);
}

#[tokio::test]
async fn progress_of_a_movie_on_no_list_and_of_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/watched"))
        .and(query_param_is_missing("extended"))
        .and(body_json(json!([{ "ids": { "simkl": 5 }, "type": "movie" }])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{ "result": false, "simkl": 5, "list": null, "last_watched_at": null }])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/sync/watched"))
        .and(body_json(json!([{ "ids": { "simkl": 6 }, "type": "movie" }])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{ "result": "not_found" }])))
        .mount(&server)
        .await;
    let c = client(&server);
    let p = c.progress(Catalog::Movie, 5).await.unwrap();
    assert_eq!((p.list, p.total, p.episodes.len()), (None, 0, 0));
    assert!(matches!(c.progress(Catalog::Movie, 6).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn every_part_of_an_edit_goes_where_it_belongs() {
    let server = MockServer::start().await;
    let id = json!({ "simkl": 7 });
    let at = "2026-10-03T12:00:00Z";
    takes(&server, "/sync/history", json!({ "shows": [{ "ids": id, "seasons": [{ "number": 1, "episodes": [{ "number": 3, "watched_at": at }, { "number": 4, "watched_at": at }] }] }] }), done()).await;
    // Still airing: Simkl keeps it on Watching.
    takes(&server, "/sync/add-to-list", json!({ "shows": [{ "ids": id, "to": "completed" }] }), json!({ "added": { "movies": [], "shows": [{ "to": "watching", "ids": id, "type": "show" }] }, "not_found": { "shows": [] } })).await;
    takes(&server, "/sync/ratings", json!({ "shows": [{ "ids": id, "rating": 8 }] }), done()).await;
    takes(&server, "/sync/history/edit-memos", json!({ "shows": [{ "ids": id, "memo": { "text": "Good", "is_private": true } }] }), json!({ "updated": {}, "not_found": {}, "errors": [] })).await;
    takes(&server, "/sync/history/edit-dates", json!({ "shows": [{ "ids": id, "seasons": [{ "number": 1, "episodes": [{ "number": 2, "watched_at": at }] }] }] }), done()).await;
    let mut edit = EntryEdit {
        watch: vec![(1, vec![3, 4])],
        watched_at: Some(at.into()),
        list: Some(ListName::Completed),
        rating: Some(8),
        note: Some("Good".into()),
        new_note: true,
        finished: Some(Finished { at: at.into(), episodes: vec![(1, vec![2])] }),
        ..EntryEdit::default()
    };
    assert!(!edit.is_empty());
    assert_eq!(client(&server).save_entry(Catalog::Anime, 7, &mut edit).await.unwrap(), Some(ListName::Watching));
    assert!(edit.is_empty(), "all of it is in: {edit:?}");
    assert_eq!(paths(&server).await[..2], ["/sync/history", "/sync/add-to-list"], "the list last: episodes can move it");
}

#[tokio::test]
async fn taking_things_off() {
    let server = MockServer::start().await;
    let id = json!({ "simkl": 7 });
    takes(&server, "/sync/history/remove", json!({ "shows": [{ "ids": id, "seasons": [{ "number": 2, "episodes": [{ "number": 1 }] }] }] }), json!({ "deleted": { "episodes": 1 }, "not_found": {} })).await;
    takes(&server, "/sync/ratings/remove", json!({ "shows": [{ "ids": id }] }), json!({ "deleted": {}, "not_found": { "shows": [{ "ids": id }] } })).await;
    // The text alone, so who can see it stays. Nothing there: fine too.
    takes(&server, "/sync/history/edit-memos", json!({ "shows": [{ "ids": id, "memo": "" }] }), json!({ "not_found": { "shows": [{ "ids": id }] } })).await;
    let mut edit = EntryEdit { unwatch: vec![(2, vec![1])], rating: Some(0), note: Some(String::new()), ..EntryEdit::default() };
    let c = client(&server);
    assert_eq!(c.save_entry(Catalog::Tv, 7, &mut edit).await.unwrap(), None);
    // All of it: without seasons, which would keep it on the list.
    takes(&server, "/sync/history/remove", json!({ "movies": [{ "ids": id }] }), json!({ "deleted": { "movies": 1 }, "not_found": {} })).await;
    c.remove_entry(Catalog::Movie, 7).await.unwrap();
}

#[tokio::test]
async fn a_201_that_changed_nothing_is_an_error() {
    let server = MockServer::start().await;
    let id = json!({ "simkl": 7 });
    takes(&server, "/sync/add-to-list", json!({ "movies": [{ "ids": id, "to": "plantowatch" }] }), json!({ "added": {}, "not_found": { "movies": [{ "ids": id }] } })).await;
    let c = client(&server);
    let mut edit = EntryEdit { list: Some(ListName::PlanToWatch), ..EntryEdit::default() };
    assert!(matches!(c.save_entry(Catalog::Movie, 7, &mut edit).await, Err(Error::NotFound(_))));
    takes(&server, "/sync/history/edit-memos", json!({ "movies": [{ "ids": id, "memo": "a" }] }), json!({ "not_found": {}, "errors": [{ "error": "memo_newlines" }] })).await;
    let mut edit = EntryEdit { note: Some("a".into()), ..EntryEdit::default() };
    assert!(matches!(c.save_entry(Catalog::Movie, 7, &mut edit).await, Err(Error::InvalidInput(why)) if why == "memo_newlines"));
}

/// What went out before a failure is known, so it can be shown.
#[tokio::test]
async fn a_failure_halfway_leaves_what_was_not_saved() {
    let server = MockServer::start().await;
    let id = json!({ "simkl": 7 });
    takes(&server, "/sync/ratings", json!({ "shows": [{ "ids": id, "rating": 8 }] }), done()).await;
    takes(&server, "/sync/history/edit-memos", json!({ "shows": [{ "ids": id, "memo": "a" }] }), json!({ "not_found": {}, "errors": [{ "error": "memo_newlines" }] })).await;
    let mut edit = EntryEdit { rating: Some(8), note: Some("a".into()), ..EntryEdit::default() };
    assert!(client(&server).save_entry(Catalog::Tv, 7, &mut edit).await.is_err());
    assert_eq!((edit.rating, edit.note.as_deref()), (None, Some("a")));
}
