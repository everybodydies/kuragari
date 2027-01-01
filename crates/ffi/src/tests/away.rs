//! Pages while the server is away: what it said since the app was started.

use std::time::{Duration, Instant};

use serde_json::json;
use wiremock::MockServer;

use super::{answer, signed_in};
use crate::{Library, LibraryFilters};

fn shows() -> Library {
    Library { id: "lib".into(), name: "Shows".into(), kind: "tvshows".into(), films: false }
}

/// A library with one show, which has one season.
async fn dark(server: &MockServer) {
    answer(server, "GET", "/Items", json!({ "Items": [{ "Id": "s", "Name": "Dark", "Type": "Series", "ProductionYear": 2017 }], "TotalRecordCount": 90 })).await;
    answer(server, "GET", "/Items/s", json!({ "Id": "s", "Name": "Dark", "Type": "Series", "ProductionYear": 2017, "Overview": "Caves." })).await;
    answer(server, "GET", "/Shows/s/Seasons", json!({ "Items": [
        { "Id": "a", "Name": "Season 1", "Type": "Season", "IndexNumber": 1, "SeriesId": "s" },
        { "Id": "b", "Name": "Season 2", "Type": "Season", "IndexNumber": 2, "SeriesId": "s" },
    ] }))
    .await;
    answer(server, "GET", "/Shows/s/Episodes", json!({ "Items": [
        { "Id": "e1", "Name": "Secrets", "Type": "Episode", "IndexNumber": 1, "ParentIndexNumber": 1, "SeriesId": "s", "SeasonId": "a" },
    ] }))
    .await;
}

#[tokio::test]
async fn a_page_opened_before_opens_whole() {
    let (server, app) = signed_in().await;
    dark(&server).await;
    app.details("s".into()).await.expect("details");
    app.episodes("s".into(), "a".into()).await.expect("episodes");
    drop(server);

    assert!(app.details("s".into()).await.is_err(), "the page asks until the server is back");
    let page = app.remembered_details("s".into()).await.expect("remembered");
    assert_eq!((page.overview.as_str(), page.seasons.len(), page.rest.as_str()), ("Caves.", 2, ""));
    assert_eq!(app.remembered_episodes("s".into(), "a".into()).await.expect("season")[0].id, "e1");
    // The one that wasn't opened isn't an empty one.
    assert!(app.remembered_episodes("s".into(), "b".into()).await.is_none());
}

/// As when the computer with the server is switched off: nothing refuses the
/// request, which would take many seconds to fail by itself.
#[tokio::test]
async fn a_page_isnt_waited_for_once_the_server_is_gone() {
    let (server, app) = signed_in().await;
    let late = wiremock::ResponseTemplate::new(200).set_body_json(json!({ "Items": [] })).set_delay(Duration::from_secs(25));
    wiremock::Mock::given(wiremock::matchers::any()).respond_with(late).with_priority(1).mount(&server).await;
    let client = app.inner.client().expect("signed in");
    let start = Instant::now();
    let fails = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        client.reach().ask(Instant::now(), false).ended(Instant::now(), false);
    };
    let (page, season, ()) = tokio::join!(app.details("s".into()), app.episodes("s".into(), "a".into()), fails);
    for e in [page.map(drop).unwrap_err(), season.map(drop).unwrap_err()] {
        assert!(matches!(&e, crate::Error::Failed { offline: true, again: Some(_), .. }), "{e:?}");
    }
    assert!(start.elapsed() < Duration::from_secs(6), "{:?}", start.elapsed());
}

#[tokio::test]
async fn a_page_never_opened_has_what_the_library_told() {
    let (server, app) = signed_in().await;
    dark(&server).await;
    app.library_page(shows(), LibraryFilters::default(), 0, 60).await.expect("page");
    drop(server);

    let page = app.remembered_details("s".into()).await.expect("remembered");
    assert_eq!((page.title.as_str(), page.overview.as_str(), page.seasons.len()), ("Dark", "", 0));
    assert_eq!(page.rest, "The rest shows when Jellyfin is back.");
    assert!(app.remembered_details("other".into()).await.is_none());
}

#[tokio::test]
async fn a_library_has_the_pages_that_were_loaded() {
    let (server, app) = signed_in().await;
    dark(&server).await;
    app.library_page(shows(), LibraryFilters::default(), 0, 60).await.expect("page");
    drop(server);

    let page = app.remembered_library_page(shows(), LibraryFilters::default(), 0, 60).await.expect("remembered");
    // The list goes on, so its end can say that more comes.
    assert_eq!((page.cards.len(), page.next, page.total), (1, Some(1), Some(90)));
    assert!(app.remembered_library_page(shows(), LibraryFilters::default(), 1, 60).await.is_none());
    let unwatched = LibraryFilters { watched: "unwatched".into(), ..Default::default() };
    assert!(app.remembered_library_page(shows(), unwatched, 0, 60).await.is_none());
}

#[tokio::test]
async fn someone_opened_before_is_asked_for_again() {
    let (server, app) = signed_in().await;
    dark(&server).await;
    answer(&server, "GET", "/Items/p", json!({ "Id": "p", "Name": "Ann", "Type": "Person", "Overview": "Acts." })).await;
    assert!(app.person("p".into()).await.expect("person").again.is_none());
    drop(server);

    let person = app.person("p".into()).await.expect("remembered");
    assert_eq!((person.overview.as_str(), person.library.len()), ("Acts.", 1));
    assert!(person.again.is_some());
}

#[tokio::test]
async fn an_episode_watched_since_isnt_the_next_one() {
    let (server, app) = signed_in().await;
    dark(&server).await;
    answer(&server, "GET", "/Shows/NextUp", json!({ "Items": [{ "Id": "e1", "Name": "Secrets", "Type": "Episode", "SeriesId": "s", "UserData": { "Played": false } }] })).await;
    answer(&server, "POST", "/UserPlayedItems/e1", json!({ "Played": true })).await;
    assert_eq!(app.details("s".into()).await.expect("details").next_episode.as_deref(), Some("e1"));
    app.inner.client().expect("client").mark_played("e1").await.expect("marked");
    drop(server);
    assert_eq!(app.remembered_details("s".into()).await.expect("remembered").next_episode, None);
}

/// A page only asks for the seasons that are looked at, never for all episodes.
#[tokio::test]
async fn the_next_one_is_found_in_the_seasons_that_were_opened() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/s", json!({ "Id": "s", "Name": "Dark", "Type": "Series" })).await;
    let season = |id, number| json!({ "Id": id, "Name": id, "Type": "Season", "IndexNumber": number, "SeriesId": "s" });
    answer(&server, "GET", "/Shows/s/Seasons", json!({ "Items": [season("a", 1), season("b", 2), season("c", 3)] })).await;
    let episode = |id: &str, season: &str, number, at| {
        json!({ "Id": id, "Name": id, "Type": "Episode", "IndexNumber": at, "ParentIndexNumber": number, "SeriesId": "s", "SeasonId": season,
            "UserData": { "Played": false } })
    };
    let (e1, e2, e3, e4) = (episode("e1", "a", 1, 1), episode("e2", "a", 1, 2), episode("e3", "b", 2, 1), episode("e4", "c", 3, 1));
    for (id, episodes) in [("a", json!([e1, e2])), ("b", json!([e3])), ("c", json!([e4]))] {
        wiremock::Mock::given(wiremock::matchers::path("/Shows/s/Episodes"))
            .and(wiremock::matchers::query_param("seasonId", id))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({ "Items": episodes })))
            .mount(&server)
            .await;
    }
    answer(&server, "GET", "/Shows/NextUp", json!({ "Items": [e1] })).await;
    for id in ["e1", "e2", "e3"] {
        answer(&server, "POST", &format!("/UserPlayedItems/{id}"), json!({ "Played": true })).await;
    }
    app.details("s".into()).await.expect("details");
    for season in ["a", "b"] {
        app.episodes("s".into(), season.into()).await.expect("episodes");
    }
    let client = app.inner.client().expect("client");
    // After the last, the next is in a season that was never opened.
    for (watched, next) in [("e1", Some("e2")), ("e2", Some("e3")), ("e3", None)] {
        client.mark_played(watched).await.expect("marked");
        let page = app.remembered_details("s".into()).await.expect("remembered");
        assert_eq!(page.next_episode.as_deref(), next, "after {watched}");
    }
}

#[tokio::test]
async fn a_film_opened_before_still_has_its_extras() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/m", json!({ "Id": "m", "Name": "Dune", "Type": "Movie", "SpecialFeatureCount": 1 })).await;
    answer(&server, "GET", "/Items/m/SpecialFeatures", json!([{ "Id": "x", "Name": "Sand", "Type": "Video", "ExtraType": "Interview" }])).await;
    let shown = app.title_extras("m".into(), vec![]).await.expect("extras").expect("some").cards;
    assert_eq!(shown.len(), 1);
    drop(server);
    assert_eq!(app.title_extras("m".into(), vec![]).await.expect("remembered").expect("some").cards, shown);
}
