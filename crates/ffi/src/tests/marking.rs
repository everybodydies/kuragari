//! Marking several episodes at once, and Undo.

use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{answer, signed_in};
use crate::Error;

fn episode(season: i32, number: i32, played: bool, ticks: i64) -> Value {
    json!({
        "Id": format!("e{season}-{number}"), "Name": "One", "Type": "Episode", "SeriesId": "show", "SeriesName": "Meridian",
        "SeasonId": format!("s{season}"), "SeasonName": format!("Season {season}"),
        "ParentIndexNumber": season, "IndexNumber": number,
        "UserData": { "Played": played, "PlaybackPositionTicks": ticks }
    })
}

async fn show(server: &MockServer) {
    let list = vec![episode(0, 1, false, 0), episode(1, 1, true, 0), episode(1, 2, false, 77), episode(2, 1, false, 0), episode(2, 2, false, 0)];
    answer(server, "GET", "/Shows/show/Episodes", json!({ "Items": list, "TotalRecordCount": 5 })).await;
}

async fn marked(server: &MockServer) -> Vec<String> {
    let mut ids: Vec<String> = server
        .received_requests()
        .await
        .expect("recording")
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .filter_map(|r| Some(r.url.path().strip_prefix("/UserPlayedItems/")?.to_string()))
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn up_to_an_episode_and_back() {
    let (server, app) = signed_in().await;
    show(&server).await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": false })))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/UserItems/e1-2/UserData"))
        .and(body_json(json!({ "PlaybackPositionTicks": 77, "Played": false })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let done = app.mark_episodes("show".into(), Some("e2-1".into()), true, 6).await.expect("mark");
    assert_eq!((done.message.as_str(), done.error), ("Marked 2 episodes as watched, up to S2 · E1", false));
    assert_eq!(marked(&server).await, ["e1-2", "e2-1"], "not the watched one, nor the special");

    let undo = done.undo.expect("an offer");
    let back = app.undo_mark(undo, 6).await.expect("undo");
    assert_eq!((back.message.as_str(), back.undo), ("Put back as it was", None));
    server.verify().await;
    assert!(app.undo_mark(undo, 6).await.expect("late").error, "only once");
}

#[tokio::test]
async fn only_the_episodes_picked() {
    let (server, app) = signed_in().await;
    show(&server).await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    let ids = ["e0-1", "e1-1", "e2-2"].map(String::from).to_vec();
    let done = app.mark_picked("show".into(), ids, true, 6).await.expect("mark");
    assert_eq!(done.message, "Marked 2 episodes as watched");
    assert!(done.undo.is_some());
    assert_eq!(marked(&server).await, ["e0-1", "e2-2"], "a special too, not the one watched before");
}

#[tokio::test]
async fn a_mark_that_fails_is_taken_back_and_said() {
    let (server, app) = signed_in().await;
    show(&server).await;
    for (id, status) in [("e1-2", 200), ("e2-1", 500)] {
        Mock::given(method("POST"))
            .and(path(format!("/UserPlayedItems/{id}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "Played": true })))
            .mount(&server)
            .await;
    }
    Mock::given(method("DELETE"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": false })))
        .mount(&server)
        .await;
    Mock::given(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    let failed = app.mark_episodes("show".into(), Some("e2-1".into()), true, 6).await;
    assert!(matches!(failed, Err(Error::Failed { .. })), "{failed:?}");
}

#[tokio::test]
async fn nothing_left_offers_no_undo() {
    let (server, app) = signed_in().await;
    show(&server).await;
    let done = app.mark_episodes("show".into(), Some("e1-1".into()), true, 6).await.expect("mark");
    assert_eq!((done.message.as_str(), done.undo), ("Nothing left to change there", None));
}

/// Which episodes offer "Mark watched up to here".
#[tokio::test]
async fn episodes_know_what_is_left_before_them() {
    let (server, app) = signed_in().await;
    let list = vec![episode(1, 1, true, 0), episode(1, 2, false, 0), episode(0, 1, false, 0), episode(1, 3, false, 0)];
    Mock::given(method("GET"))
        .and(path("/Shows/show/Episodes"))
        .and(query_param("seasonId", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": list, "TotalRecordCount": 4 })))
        .mount(&server)
        .await;
    let episodes = app.episodes("show".into(), "s1".into()).await.expect("episodes");
    assert_eq!(episodes.iter().map(|e| (e.behind, e.apart)).collect::<Vec<_>>(), [(false, false), (false, false), (false, true), (true, false)]);
    let special = &episodes[2];
    assert_eq!((&*special.number, special.safe_title.starts_with("Special ")), ("Special", true), "not another E1: {special:?}");
}

/// As on the desktop, and as a whole season does.
#[tokio::test]
async fn an_unwatched_title_keeps_its_play_count_and_date() {
    let (server, app) = signed_in().await;
    let last = "2026-01-02T03:04:05Z";
    let film = json!({ "Id": "film", "Name": "Dune", "Type": "Movie", "UserData": { "Played": true, "PlayCount": 3, "LastPlayedDate": last } });
    answer(&server, "GET", "/Items/film", film).await;
    // This would clear both.
    Mock::given(method("DELETE")).respond_with(ResponseTemplate::new(200)).expect(0).mount(&server).await;
    Mock::given(method("POST"))
        .and(path("/UserItems/film/UserData"))
        .and(body_json(json!({ "PlaybackPositionTicks": 0, "Played": false, "LastPlayedDate": last })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    app.set_played("film".into(), false, 0).await.expect("unwatched");
    server.verify().await;
}

/// What is marked by hand while Undo shows isn't touched by it.
#[tokio::test]
async fn undo_leaves_what_was_marked_since() {
    let (server, app) = signed_in().await;
    show(&server).await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/UserPlayedItems/e2-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": false })))
        .expect(1)
        .mount(&server)
        .await;
    answer(&server, "GET", "/Items/e1-2", episode(1, 2, true, 0)).await;
    Mock::given(method("POST"))
        .and(path("/UserItems/e1-2/UserData"))
        .and(body_json(json!({ "PlaybackPositionTicks": 0, "Played": false })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let done = app.mark_episodes("show".into(), Some("e2-1".into()), true, 6).await.expect("mark");
    // Would get its resume point back, but this comes later and counts.
    app.set_played("e1-2".into(), false, 0).await.expect("unwatched");
    let undo = done.undo.expect("an offer");
    app.take_undo(undo);
    assert!(!app.undo_mark(undo, 6).await.expect("undo").error);
    server.verify().await;
}

#[tokio::test]
async fn a_title_leaves_continue_watching_and_comes_back() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Dune", "Type": "Movie", "UserData": { "PlaybackPositionTicks": 77 } })).await;
    for ticks in [0, 77] {
        Mock::given(method("POST"))
            .and(path("/UserItems/film/UserData"))
            .and(body_json(json!({ "PlaybackPositionTicks": ticks })))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
    }
    let done = app.remove_from_resume("film".into(), 6).await.expect("removed");
    assert_eq!((done.message.as_str(), done.error), ("Removed from Continue Watching", false));
    app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo");
    server.verify().await;
}

#[tokio::test]
async fn one_season_is_marked_alone() {
    let (server, app) = signed_in().await;
    // The server puts a special before the episodes it was shown before.
    let list = json!({ "Items": [episode(0, 1, false, 0), episode(2, 1, false, 0), episode(2, 2, false, 0)], "TotalRecordCount": 3 });
    Mock::given(path("/Shows/show/Episodes"))
        .and(query_param("seasonId", "s2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(list))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    let done = app.mark_season("show".into(), "s2".into(), true, 6).await.expect("mark");
    assert_eq!(done.message, "Marked Season 2 as watched");
    assert_eq!(marked(&server).await, ["e2-1", "e2-2"]);
    assert!(done.undo.is_some());
}

#[tokio::test]
async fn a_failed_undo_keeps_where_a_film_was_left() {
    let (server, app) = signed_in().await;
    let film = |id: &str, at: i64| json!({ "Id": id, "Name": "Dune", "Type": "Movie", "UserData": { "PlaybackPositionTicks": at } });
    answer(&server, "GET", "/Items/film", film("film", 900)).await;
    answer(&server, "GET", "/Items/other", film("other", 0)).await;
    let set = |id: &str, ticks: i64| {
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .and(body_json(json!({ "PlaybackPositionTicks": ticks })))
    };
    set("film", 0).respond_with(ResponseTemplate::new(200).set_body_json(json!({}))).mount(&server).await;
    set("film", 900).respond_with(ResponseTemplate::new(400)).up_to_n_times(1).expect(1).mount(&server).await;
    set("film", 900).respond_with(ResponseTemplate::new(200).set_body_json(json!({}))).expect(1).mount(&server).await;
    // Kept with a version that isn't known here.
    set("other", 0).respond_with(ResponseTemplate::new(200).set_body_json(json!({}))).expect(1).mount(&server).await;

    let done = app.remove_from_resume("film".into(), 6).await.expect("removed");
    let failed = app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo");
    assert!(failed.error);
    let put_back = app.undo_mark(failed.undo.expect("another offer"), 6).await.expect("undo");
    assert_eq!((put_back.error, put_back.undo), (false, None));
    assert_eq!(app.remove_from_resume("other".into(), 6).await.expect("removed").undo, None);
    server.verify().await;
}

/// Takes marks and places, and has `item`, the film or episode it is asked for.
async fn takes_marks(server: &MockServer, item: Value) {
    let id = item["Id"].as_str().expect("an id").to_owned();
    answer(server, "GET", &format!("/Items/{id}"), item).await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(server)
        .await;
    Mock::given(method("POST")).and(path_regex("^/UserItems/")).respond_with(ResponseTemplate::new(204)).mount(server).await;
}

async fn unmarked(server: &MockServer) -> usize {
    let sent = server.received_requests().await.expect("recording");
    sent.iter().filter(|r| r.method.as_str() == "POST" && r.body_json::<Value>().is_ok_and(|b| b["Played"] == false)).count()
}

#[tokio::test]
async fn one_title_goes_back_to_where_it_was_left() {
    let (server, app) = signed_in().await;
    let mut film = episode(1, 2, false, 77);
    (film["Id"], film["Type"], film["Name"]) = ("film".into(), "Movie".into(), "Dune".into());
    film["UserData"]["LastPlayedDate"] = "2026-01-01".into();
    takes_marks(&server, film).await;
    let done = app.set_played("film".into(), true, 6).await.expect("marked");
    assert_eq!((done.message.as_str(), done.error), ("Marked Dune as watched", false));
    assert_eq!(marked(&server).await, ["film"]);
    let undo = done.undo.expect("an offer");
    let back = app.undo_mark(undo, 6).await.expect("undo");
    assert_eq!((back.message.as_str(), back.error, back.undo), ("Put back as it was", false, None));
    let sent = server.received_requests().await.expect("recording");
    let last = sent.iter().rfind(|r| r.method.as_str() == "POST").expect("the place");
    assert_eq!((last.url.path(), last.body_json::<Value>().expect("json")["PlaybackPositionTicks"].clone()), ("/UserItems/film/UserData", json!(77)));
    assert!(app.undo_mark(undo, 6).await.expect("late").error, "only once");
}

/// `mark_episodes`, which a show's card uses, takes the Specials along.
#[tokio::test]
async fn all_seasons_leave_the_specials_out() {
    let (server, app) = signed_in().await;
    show(&server).await;
    Mock::given(method("POST"))
        .and(path_regex("^/UserPlayedItems/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": true })))
        .mount(&server)
        .await;
    let done = app.mark_seasons("show".into(), true, 6).await.expect("marked");
    assert_eq!((done.message.as_str(), done.undo.is_some()), ("Marked Meridian as watched", true));
    assert_eq!(marked(&server).await, ["e1-2", "e2-1", "e2-2"]);
}

/// The app doesn't ask first, so there has to be a way back.
#[tokio::test]
async fn without_its_place_a_title_is_not_marked() {
    let (server, app) = signed_in().await;
    Mock::given(method("GET")).and(path_regex("/Items/film$")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    assert!(app.set_played("film".into(), true, 6).await.is_err());
    assert!(marked(&server).await.is_empty());
}

/// The place may be in another file of it. One that is gone has none.
#[tokio::test]
async fn without_the_place_in_each_file_a_title_is_not_marked() {
    for (status, is_marked) in [(500, false), (404, true)] {
        let (server, app) = signed_in().await;
        let film = json!({
            "Id": "film", "Name": "Dune", "Type": "Movie", "UserData": { "Played": false },
            "MediaSources": [{ "Id": "film" }, { "Id": "film4k" }]
        });
        takes_marks(&server, film).await;
        Mock::given(method("GET")).and(path_regex("/Items/film4k$")).respond_with(ResponseTemplate::new(status)).mount(&server).await;
        assert_eq!(app.set_played("film".into(), true, 6).await.is_ok_and(|done| done.undo.is_some()), is_marked, "{status}");
        assert_eq!(!marked(&server).await.is_empty(), is_marked, "{status}");
    }
}

/// Its name could say what happens in it.
#[tokio::test]
async fn an_episode_is_named_by_its_number() {
    let (server, app) = signed_in().await;
    takes_marks(&server, episode(1, 2, false, 0)).await;
    let done = app.set_played("e1-2".into(), true, 6).await.expect("marked");
    assert_eq!(done.message, "Marked S1 · E2 as watched");
    assert!(done.undo.is_some());
}

#[tokio::test]
async fn one_mark_offers_undo_only_where_it_can() {
    let (server, app) = signed_in().await;
    takes_marks(&server, episode(1, 1, true, 0)).await;
    let done = app.set_played("e1-1".into(), true, 6).await.expect("marked");
    assert_eq!((done.message.as_str(), done.undo), ("", None), "it was watched already");
    takes_marks(&server, json!({ "Id": "s1", "Name": "Season 1", "Type": "Season", "UserData": { "Played": false } })).await;
    assert_eq!(app.set_played("s1".into(), true, 6).await.expect("marked").undo, None);
    takes_marks(&server, episode(1, 2, false, 77)).await;
    assert_eq!(app.set_played("e1-2".into(), true, 0).await.expect("marked").undo, None, "it isn't asked for");
}

/// Undo would put it back over the later mark.
#[tokio::test]
async fn one_that_is_marked_again_has_no_undo() {
    let (server, app) = signed_in().await;
    takes_marks(&server, episode(1, 2, false, 77)).await;
    for again in ["e1-2", "s1", "show"] {
        let before = unmarked(&server).await;
        let undo = app.set_played("e1-2".into(), true, 6).await.expect("marked").undo.expect("an offer");
        app.set_played(again.into(), true, 0).await.expect("marked again");
        assert!(!app.can_undo(undo), "{again}");
        assert!(app.undo_mark(undo, 6).await.expect("undo").error, "{again}");
        assert_eq!(unmarked(&server).await, before, "{again}");
    }
}

#[tokio::test]
async fn a_failed_undo_of_one_can_be_tried_again() {
    let (server, app) = signed_in().await;
    Mock::given(method("POST")).and(path("/UserItems/e1-2/UserData")).respond_with(ResponseTemplate::new(400)).up_to_n_times(1).mount(&server).await;
    let mut left = episode(1, 2, false, 77);
    left["UserData"]["LastPlayedDate"] = "2026-01-01".into();
    takes_marks(&server, left).await;
    let undo = app.set_played("e1-2".into(), true, 6).await.expect("marked").undo.expect("an offer");
    let failed = app.undo_mark(undo, 6).await.expect("undo");
    assert!(failed.error);
    let back = app.undo_mark(failed.undo.expect("another offer"), 6).await.expect("undo");
    assert_eq!((back.error, back.undo), (false, None));
    assert_eq!(unmarked(&server).await, 2);
}

/// What was sent to change a film that is `was`, marked watched and undone:
/// method, watched, place and date.
async fn sent_by_undo(was: Value) -> (String, Vec<(String, Value, Value, Value)>) {
    let (server, app) = signed_in().await;
    takes_marks(&server, json!({ "Id": "film", "Name": "Dune", "Type": "Movie", "UserData": was })).await;
    answer(&server, "DELETE", "/UserPlayedItems/film", json!({ "Played": false })).await;
    let done = app.set_played("film".into(), true, 6).await.expect("marked");
    let before = server.received_requests().await.expect("recording").len();
    assert!(!app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo").error);
    let sent = server.received_requests().await.expect("recording");
    let of = |r: &wiremock::Request| {
        let body = r.body_json::<Value>().unwrap_or_default();
        (r.method.to_string(), body["Played"].clone(), body["PlaybackPositionTicks"].clone(), body["LastPlayedDate"].clone())
    };
    (done.message, sent[before..].iter().filter(|r| r.method.as_str() != "GET").map(of).collect())
}

/// Only then does Jellyfin forget the play that the mark counted.
#[tokio::test]
async fn undo_leaves_no_play_of_one_never_played() {
    let (_, sent) = sent_by_undo(json!({ "Played": false })).await;
    assert_eq!(sent, [("DELETE".into(), Value::Null, Value::Null, Value::Null)]);
}

#[tokio::test]
async fn undo_keeps_when_one_was_last_played() {
    let (_, sent) = sent_by_undo(json!({ "Played": false, "PlaybackPositionTicks": 77, "LastPlayedDate": "2026-01-02" })).await;
    assert_eq!(sent, [("POST".into(), json!(false), json!(0), json!("2026-01-02")), ("POST".into(), Value::Null, json!(77), Value::Null)]);
}

/// A mark takes only the place of one that was watched before.
#[tokio::test]
async fn one_begun_again_goes_back_to_its_place() {
    let (message, sent) = sent_by_undo(json!({ "Played": true, "PlaybackPositionTicks": 77, "LastPlayedDate": "2026-01-02" })).await;
    assert_eq!(message, "Marked Dune as watched");
    assert_eq!(sent, [("POST".into(), Value::Null, json!(77), Value::Null)]);
}

/// Else it would come back to Continue Watching.
#[tokio::test]
async fn a_mark_ends_the_undo_of_removing() {
    let (server, app) = signed_in().await;
    takes_marks(&server, episode(1, 2, false, 77)).await;
    for (marked, ends) in [("e1-2", true), ("s1", true), ("show", true), ("e1-1", false)] {
        let undo = app.remove_from_resume("e1-2".into(), 6).await.expect("removed").undo.expect("an offer");
        app.set_played(marked.into(), true, 0).await.expect("marked");
        assert_eq!(app.can_undo(undo), !ends, "{marked}");
    }
}
