//! Watching a finished show again.

use jellyfin::{Item, ItemKind};
use kuragari_core::tracking::{Host as _, Seen};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{answer, signed_in};
use crate::{Error, RewatchChoice};

fn episode(season: i32, number: i32, played: bool) -> Value {
    json!({
        "Id": format!("e{season}-{number}"), "Name": "One", "Type": "Episode", "SeriesId": "show", "SeriesName": "Meridian",
        "SeasonId": format!("s{season}"), "ParentIndexNumber": season, "IndexNumber": number,
        "UserData": { "Played": played, "LastPlayedDate": "2026-01-01" }
    })
}

/// A show of two watched seasons. Jellyfin has nothing next in it.
async fn finished_show(server: &MockServer) {
    let season = |n: i32| json!({ "Id": format!("s{n}"), "Name": format!("Season {n}"), "Type": "Season", "IndexNumber": n, "ChildCount": 2, "UserData": { "Played": true } });
    answer(server, "GET", "/Items/show", json!({ "Id": "show", "Name": "Meridian", "Type": "Series", "UserData": { "Played": true } })).await;
    answer(server, "GET", "/Shows/show/Seasons", json!({ "Items": [season(1), season(2)], "TotalRecordCount": 2 })).await;
    answer(server, "GET", "/Shows/NextUp", json!({ "Items": [], "TotalRecordCount": 0 })).await;
}

/// Its four episodes, for the next `times` that they are asked for.
async fn episodes(server: &MockServer, played: [bool; 4], times: u64) {
    let list: Vec<Value> = [(1, 1), (1, 2), (2, 1), (2, 2)].iter().zip(played).map(|((s, n), p)| episode(*s, *n, p)).collect();
    Mock::given(method("GET"))
        .and(path("/Shows/show/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": list, "TotalRecordCount": 4 })))
        .up_to_n_times(times)
        .mount(server)
        .await;
}

fn watched(id: &str) -> Item {
    Item { id: id.into(), kind: ItemKind::Episode, series_id: Some("show".into()), ..Default::default() }
}

#[tokio::test]
async fn a_show_starts_over_and_undo_brings_it_back() {
    let (server, app) = signed_in().await;
    finished_show(&server).await;
    episodes(&server, [true; 4], 1).await;
    episodes(&server, [false; 4], 99).await;
    for played in [false, true] {
        Mock::given(method("POST"))
            .and(path_regex("^/UserItems/e[12]-[12]/UserData$"))
            .and(body_partial_json(json!({ "Played": played, "LastPlayedDate": "2026-01-01" })))
            .respond_with(ResponseTemplate::new(204))
            .expect(4)
            .mount(&server)
            .await;
    }

    let page = app.details("show".into()).await.expect("page");
    let names: Vec<_> = page.rewatch.iter().map(|c| (c.name.as_str(), c.detail.as_str())).collect();
    assert_eq!(names, [("All seasons", "4 episodes"), ("Season 1", "2 episodes"), ("Season 2", "2 episodes")]);
    assert_eq!(page.rewatch_label, "");

    let done = app.rewatch("show".into(), "Meridian".into(), None, 6).await.expect("start");
    assert_eq!(done.message, "Rewatching Meridian");
    // Seen once, and never twice.
    assert!(app.inner.finished_here(&watched("e1-1")).is_some_and(|s| !s.last));
    assert_eq!(app.inner.finished_here(&watched("e1-1")), None);
    let page = app.details("show".into()).await.expect("page");
    assert_eq!(page.rewatch_label, "Rewatching · 1 of 4");
    assert!(page.play_label.contains("E2"), "{}", page.play_label);

    app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo");
    let page = app.details("show".into()).await.expect("page");
    assert_eq!(page.rewatch_label, "");
    server.verify().await;
}

#[tokio::test]
async fn one_season_ends_with_its_last_episode() {
    let (server, app) = signed_in().await;
    finished_show(&server).await;
    // The server gives only the season's when asked for it.
    let list = json!({ "Items": [episode(1, 1, true), episode(1, 2, true)], "TotalRecordCount": 2 });
    answer(&server, "GET", "/Shows/show/Episodes", list).await;
    Mock::given(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    let season = RewatchChoice { season: Some("s1".into()), name: "Season 1".into(), detail: String::new() };
    let done = app.rewatch("show".into(), "Meridian".into(), Some(season), 6).await.expect("start");
    assert_eq!(done.message, "Rewatching Meridian, Season 1");
    let list = [watched("e1-1"), watched("e1-2")];
    let seen = app.inner.would_finish(&list);
    assert!(matches!(seen[..], [Some(Seen { last: false, .. }), Some(Seen { last: true, .. })]), "{seen:?}");
    for item in &list {
        assert!(app.inner.finished_here(item).is_some());
    }
    assert_eq!(app.inner.would_finish(&list), [None, None], "it is over");
}

/// All of it marked watched by hand: the rewatch is over, until Undo.
#[tokio::test]
async fn marking_the_show_ends_it() {
    let (server, app) = signed_in().await;
    finished_show(&server).await;
    episodes(&server, [true; 4], 1).await;
    episodes(&server, [false; 4], 99).await;
    Mock::given(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    Mock::given(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    app.rewatch("show".into(), "Meridian".into(), None, 6).await.expect("start");
    let done = app.mark_episodes("show".into(), None, true, 6).await.expect("mark");
    assert_eq!(app.inner.would_finish(&[watched("e1-1")]), [None]);
    let undo = done.undo.expect("an offer");
    app.undo_mark(undo, 6).await.expect("undo");
    assert!(app.inner.would_finish(&[watched("e1-1")])[0].is_some());

    // The first three by hand count for it, and Undo takes them back.
    let done = app.mark_episodes("show".into(), Some("e2-1".into()), true, 6).await.expect("mark");
    assert!(app.inner.would_finish(&[watched("e2-2")])[0].is_some_and(|s| s.last));
    assert_eq!(app.inner.would_finish(&[watched("e2-1")]), [None]);
    app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo");
    assert!(app.inner.would_finish(&[watched("e2-1")])[0].is_some_and(|s| !s.last));
}

/// The first episode of a finished show asks, another one doesn't.
#[tokio::test]
async fn playing_a_finished_show_from_its_start_asks() {
    let (server, app) = signed_in().await;
    finished_show(&server).await;
    // The server gives only the season's when asked for it.
    let list = json!({ "Items": [episode(1, 1, true), episode(1, 2, true)], "TotalRecordCount": 2 });
    answer(&server, "GET", "/Shows/show/Episodes", list).await;
    let source = json!({ "Id": "file", "Container": "mkv", "SupportsDirectPlay": true });
    for n in [1, 2] {
        answer(&server, "GET", &format!("/Items/e1-{n}"), episode(1, n, true)).await;
        answer(&server, "POST", &format!("/Items/e1-{n}/PlaybackInfo"), json!({ "MediaSources": [source], "PlaySessionId": "p" })).await;
    }
    Mock::given(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(&server).await;

    // By the show's own Play button too, which starts at its first episode.
    for id in ["show", "e1-1"] {
        let offer = app.play(id.into(), false).await.expect("play").rewatch_offer().await.expect("a question");
        assert_eq!((offer.series.as_str(), offer.title.as_str()), ("show", "Meridian"));
        let names: Vec<_> = offer.choices.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["All seasons", "Season 1"]);
        assert_eq!(offer.detail, "You've finished Meridian. Starting over marks its episodes unwatched.");
    }
    assert_eq!(app.play("e1-2".into(), false).await.expect("play").rewatch_offer().await, None);

    // Not again while one is going on, even if the server still says watched.
    app.rewatch("show".into(), "Meridian".into(), None, 6).await.expect("start");
    assert_eq!(app.play("e1-1".into(), false).await.expect("play").rewatch_offer().await, None);
}

#[tokio::test]
async fn a_start_the_server_refuses_leaves_the_show_as_it_was() {
    let (server, app) = signed_in().await;
    finished_show(&server).await;
    episodes(&server, [true; 4], 99).await;
    Mock::given(path("/UserItems/e2-2/UserData"))
        .and(body_partial_json(json!({ "Played": false })))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    let failed = app.rewatch("show".into(), "Meridian".into(), None, 6).await;
    assert!(matches!(failed, Err(Error::Failed { .. })), "{failed:?}");
    assert_eq!(app.details("show".into()).await.expect("page").rewatch_label, "");
}

#[tokio::test]
async fn a_film_counts_once_it_is_watched_again() {
    let (_server, app) = signed_in().await;
    let film = Item { id: "film".into(), kind: ItemKind::Movie, ..Default::default() };
    assert_eq!(app.inner.finished_here(&film), None);
    app.rewatch_film("film".into());
    assert!(app.inner.finished_here(&film).is_some_and(|s| s.last));
    assert_eq!(app.inner.finished_here(&film), None);
}
