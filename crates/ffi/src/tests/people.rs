//! Casts, people's pages, and what a film is beside.

use std::sync::Arc;

use serde_json::json;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{answer, signed_in};
use crate::browse::Trailer;
use crate::seerr::{Seerr, SeerrListener, SeerrOffer};
use crate::{Kuragari, Stand};

struct Deaf;

impl SeerrListener for Deaf {
    fn changed(&self, _: Seerr) {}
    fn said(&self, _: String, _: bool, _: Option<SeerrOffer>, _: Option<crate::MessageGroup>) {}
    fn offer_over(&self, _: u64) {}
    fn requests_changed(&self) {}
    fn season_offered(&self, _: Option<crate::SeasonOffer>) {}
}

async fn seerr(app: &Arc<Kuragari>) -> MockServer {
    // One of its own: a shared one goes on answering once it is dropped.
    let server = MockServer::builder().listener(std::net::TcpListener::bind("127.0.0.1:0").unwrap()).start().await;
    answer(&server, "GET", "/api/v1/status", json!({ "version": "2.7.3" })).await;
    answer(&server, "GET", "/api/v1/auth/me", json!({ "id": 1, "displayName": "mika", "permissions": 2 })).await;
    app.start_seerr(Arc::new(Deaf)).expect("start");
    app.connect_seerr(server.uri(), "key".into());
    let start = std::time::Instant::now();
    while !app.seerr().connected {
        assert!(start.elapsed().as_secs() < 5, "timed out connecting");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    server
}

/// Ann has a page with a TMDB id and one film here.
async fn ann(server: &MockServer) {
    answer(server, "GET", "/Items/ann", json!({
        "Id": "ann", "Name": "Ann Lee", "Type": "Person", "Overview": " Acts. ", "PremiereDate": "1979-03-14T00:00:00Z",
        "ProductionLocations": ["Lisbon"], "ProviderIds": { "Tmdb": "287" }, "ImageTags": { "Primary": "face" }
    })).await;
    answer(server, "GET", "/Items", json!({ "Items": [
        { "Id": "m1", "Name": "Low Water", "Type": "Movie", "ProductionYear": 2020, "ProviderIds": { "Tmdb": "1" } }
    ], "TotalRecordCount": 1 })).await;
}

fn credits() -> serde_json::Value {
    json!({ "id": 287, "cast": [
        { "id": 1, "mediaType": "movie", "title": "Low Water", "character": "Elena (voice)", "voteCount": 5, "mediaInfo": { "status": 5 } },
        { "id": 2, "mediaType": "movie", "title": "Tide", "releaseDate": "2021-01-01", "character": "Mia", "voteCount": 9 },
    ], "crew": [] })
}

#[tokio::test]
async fn a_title_names_its_cast_and_crew() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/m1", json!({
        "Id": "m1", "Name": "Low Water", "Type": "Movie", "ProviderIds": { "Tmdb": "1" },
        "People": [
            { "Id": "ann", "Name": "Ann Lee", "Role": "Elena", "Type": "Actor", "PrimaryImageTag": "face" },
            { "Id": "bo", "Name": "Bo", "Type": "GuestStar" },
            { "Id": "di", "Name": "Di Rector", "Type": "Director" },
            { "Id": "wr", "Name": "Wri Ter", "Type": "Writer" }
        ]
    })).await;
    let page = app.details("m1".into()).await.expect("details");
    assert_eq!((page.directors.as_str(), page.writers.as_str()), ("Di Rector", "Wri Ter"));
    assert_eq!(page.seerr_id.as_deref(), Some("movie:1"));
    let cast: Vec<_> = page.cast.iter().map(|f| (f.name.as_str(), f.role.as_str(), f.initials.as_str(), f.photo_url.is_some())).collect();
    assert_eq!(cast, [("Ann Lee", "Elena", "AL", true), ("Bo", "Guest star", "B", false)]);
}

#[tokio::test]
async fn a_page_without_seerr() {
    let (server, app) = signed_in().await;
    ann(&server).await;
    let page = app.person("ann".into()).await.expect("person");
    assert!(page.life.starts_with("Born 14 Mar 1979 (") && page.life.ends_with("· Lisbon"), "{}", page.life);
    assert_eq!(page.overview, "Acts.");
    assert!(page.photo_url.is_some());
    assert_eq!(page.library.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["m1"]);
    assert_eq!(app.person_titles("ann".into(), "Ann Lee".into(), None, None).await.expect("titles"), None);
}

#[tokio::test]
async fn titles_come_without_the_details() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items", json!({ "Items": [{ "Id": "m1", "Name": "Low Water", "Type": "Movie" }], "TotalRecordCount": 1 })).await;
    let page = app.person("ann".into()).await.expect("person");
    assert_eq!((page.life.as_str(), page.photo_url, page.library.len(), page.known), ("", None, 1, false));
}

#[tokio::test]
async fn seerr_adds_parts_and_what_is_missing() {
    let (server, app) = signed_in().await;
    ann(&server).await;
    let seerr = seerr(&app).await;
    answer(&seerr, "GET", "/api/v1/person/287/combined_credits", credits()).await;
    let tmdb = app.person("ann".into()).await.expect("person").tmdb;
    let titles = app.person_titles("ann".into(), "Ann Lee".into(), tmdb, None).await.expect("titles").expect("seerr");
    assert_eq!(titles.library[0].subtitle, "2020 · Elena");
    let missing: Vec<_> = titles.missing.iter().map(|c| (c.card.id.as_str(), c.card.subtitle.as_str(), c.stand)).collect();
    assert_eq!(missing, [("movie:2", "2021 · Mia", Stand::Missing)]);
    assert!(!titles.capped && titles.note.is_empty());
}

#[tokio::test]
async fn someone_without_an_id_is_found_through_the_title() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    let seerr = seerr(&app).await;
    answer(&seerr, "GET", "/api/v1/person/287/combined_credits", credits()).await;
    answer(&seerr, "GET", "/api/v1/movie/1", json!({
        "id": 1, "title": "Low Water", "credits": { "cast": [{ "id": 287, "name": "Ann Lee" }], "crew": [] }
    })).await;
    let ask = async |from: Option<&str>| app.person_titles("ann".into(), "Ann Lee".into(), None, from.map(str::to_string)).await;
    assert_eq!(ask(Some("movie:1")).await.expect("titles").expect("seerr").missing.len(), 1);
    // Better no list than someone else's.
    let nobody = ask(None).await.expect("titles").expect("seerr");
    assert!(nobody.missing.is_empty());
    assert_eq!(nobody.note, "Seerr has no match for Ann Lee, so titles to request can't be shown.");
    let failed = ask(Some("movie:9")).await.expect_err("Seerr doesn't answer");
    assert!(failed.to_string().contains("Couldn't get titles to request from Seerr."), "{failed}");
}

#[tokio::test]
async fn nothing_is_offered_while_the_library_cant_be_checked() {
    let (server, app) = signed_in().await;
    ann(&server).await;
    // Asked for by id, the server doesn't answer.
    Mock::given(path("/Items")).and(query_param("ids", "m2")).respond_with(ResponseTemplate::new(500)).with_priority(1).mount(&server).await;
    let seerr = seerr(&app).await;
    let mut known = credits();
    known["cast"][1]["mediaInfo"] = json!({ "status": 4, "jellyfinMediaId": "m2" });
    answer(&seerr, "GET", "/api/v1/person/287/combined_credits", known).await;
    let failed = app.person_titles("ann".into(), "Ann Lee".into(), Some(287), None).await.expect_err("can't tell");
    assert!(failed.to_string().contains("Couldn't check your library"), "{failed}");
}

#[tokio::test]
async fn a_films_collection_has_what_is_missing() {
    let (server, app) = signed_in().await;
    let film = |id: &str, tmdb: &str| json!({ "Id": id, "Name": id, "Type": "Movie", "ProviderIds": { "Tmdb": tmdb } });
    answer(&server, "GET", "/Items/m1", film("m1", "1")).await;
    answer(&server, "GET", "/Items/m1/Collections", json!({ "Items": [{ "Id": "set", "Name": "The Tides", "Type": "BoxSet" }], "TotalRecordCount": 1 })).await;
    answer(&server, "GET", "/Items", json!({ "Items": [film("m1", "1")], "TotalRecordCount": 1 })).await;
    // With one film there is nothing to show.
    assert_eq!(app.film_collection("m1".into()).await.expect("alone"), None);
    let seerr = seerr(&app).await;
    // Seerr may know more once it answers.
    let busy = Mock::given(path("/api/v1/movie/1")).respond_with(ResponseTemplate::new(503)).mount_as_scoped(&seerr).await;
    let missed = app.film_collection("m1".into()).await;
    assert!(matches!(missed, Err(crate::Error::Failed { again: Some(_), .. })), "{missed:?}");
    drop(busy);
    answer(&seerr, "GET", "/api/v1/movie/1", json!({ "id": 1, "title": "One", "collection": { "id": 9, "name": "Tides" } })).await;
    answer(&seerr, "GET", "/api/v1/collection/9", json!({ "id": 9, "name": "Tides", "parts": [
        { "id": 1, "mediaType": "movie", "title": "One", "mediaInfo": { "status": 5 } },
        { "id": 2, "mediaType": "movie", "title": "Two", "releaseDate": "2021-01-01" }
    ] })).await;
    let set = app.film_collection("m1".into()).await.expect("collection").expect("two films");
    assert_eq!((set.name.as_str(), set.note.as_str()), ("The Tides", "1 of 2 in your library"));
    let films: Vec<_> = set.films.iter().map(|f| (f.card.id.as_str(), f.stand)).collect();
    assert_eq!(films, [("m1", Stand::InLibrary), ("movie:2", Stand::Missing)]);
    app.set_seerr_settings(crate::SeerrSettings { in_library: false, ..app.seerr().settings }).expect("off");
    assert_eq!(app.film_collection("m1".into()).await.expect("off"), None);
}

#[tokio::test]
async fn similar_titles_keep_their_order_when_asked_again() {
    let (server, app) = signed_in().await;
    let film = |id: &str, played: bool| json!({ "Id": id, "Name": id, "Type": "Movie", "UserData": { "Played": played } });
    answer(&server, "GET", "/Items/m1/Similar", json!({ "Items": [film("a", false), film("m1", false), film("b", false)], "TotalRecordCount": 3 })).await;
    answer(&server, "GET", "/Items", json!({ "Items": [film("b", true), film("a", false)], "TotalRecordCount": 2 })).await;
    let got = async |shown: &[&str]| -> Vec<(String, bool)> {
        let shown = shown.iter().map(|s| s.to_string()).collect();
        app.similar("m1".into(), shown).await.expect("similar").into_iter().map(|c| (c.id, c.played)).collect()
    };
    let is = |id: &str, played| (id.to_string(), played);
    assert_eq!(got(&[]).await, [is("a", false), is("b", false)]);
    assert_eq!(got(&["a", "b"]).await, [is("a", false), is("b", true)]);
}

#[tokio::test]
async fn a_titles_trailer_and_extras() {
    let (server, app) = signed_in().await;
    let film = |id: &str, files: u32, extras: u32| {
        json!({ "Id": id, "Name": id, "Type": "Movie", "LocalTrailerCount": files, "SpecialFeatureCount": extras, "RemoteTrailers": [{ "Url": "https://youtu.be/a" }] })
    };
    answer(&server, "GET", "/Items/m1", film("m1", 1, 1)).await;
    answer(&server, "GET", "/Items/m2", film("m2", 0, 0)).await;
    answer(&server, "GET", "/Items/m3", film("m3", 0, 2)).await;
    answer(&server, "GET", "/Items/m1/LocalTrailers", json!([{ "Id": "t1", "Name": "Official", "Type": "Trailer", "ExtraType": "Trailer" }])).await;
    answer(&server, "GET", "/Items/m2/LocalTrailers", json!([])).await;
    answer(&server, "GET", "/Items/m1/SpecialFeatures", json!([{ "Id": "x1", "Name": "The storm", "Type": "Video", "ExtraType": "DeletedScene" }])).await;
    Mock::given(path("/Items/m3/SpecialFeatures")).respond_with(ResponseTemplate::new(503)).mount(&server).await;

    assert_eq!(app.details("m1".into()).await.expect("details").trailer, Some(Trailer::File));
    assert_eq!(app.details("m2".into()).await.expect("details").trailer, Some(Trailer::Link { url: "https://youtu.be/a".into() }));
    assert_eq!(app.trailer_file("m1".into()).await.expect("trailer").as_deref(), Some("t1"));
    assert_eq!(app.trailer_file("m2".into()).await.expect("none"), None);

    let extras = app.title_extras("m1".into(), Vec::new()).await.expect("extras").expect("one");
    let cards: Vec<_> = extras.cards.iter().map(|c| (c.id.as_str(), c.kind.as_str(), c.subtitle.as_str())).collect();
    assert_eq!(cards, [("x1", "extra", "Deleted scene")]);
    assert_eq!(app.title_extras("m2".into(), Vec::new()).await.expect("none"), None);
    let missed = app.title_extras("m3".into(), Vec::new()).await;
    assert!(matches!(missed, Err(crate::Error::Failed { again: Some(_), .. })), "{missed:?}");
}
