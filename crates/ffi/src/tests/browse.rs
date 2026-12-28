//! Libraries: their filters and pages.

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use super::{answer, fresh, launch, signed_in};
use crate::{Library, LibraryFilters, LibrarySort};

fn films() -> Library {
    Library { id: "lib".into(), name: "Films".into(), kind: "movies".into(), films: true }
}

#[test]
fn each_library_keeps_its_own_filters() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert_eq!(app.library_filters("a".into()), LibraryFilters::default());
    let picked = LibraryFilters {
        sort: LibrarySort::Rating,
        descending: true,
        watched: "unwatched".into(),
        genres: vec!["Drama".into()],
        ..Default::default()
    };
    app.set_library_filters("a".into(), picked.clone());
    let app = launch(&store, &secrets);
    assert_eq!(app.library_filters("a".into()), picked);
    assert_eq!(app.library_filters("b".into()), LibraryFilters::default());
}

#[tokio::test]
async fn a_library_says_what_it_can_be_filtered_by() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/Filters", json!({ "Genres": ["war", "Drama"], "Years": [1994, 2021, 1999] })).await;
    let choices = app.library_choices(films()).await.expect("choices");
    assert_eq!(choices.genres, ["Drama", "war"]);
    assert_eq!(choices.decades, [2020, 1990]);
}

#[tokio::test]
async fn a_collection_can_be_filtered() {
    let (server, app) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("parentId", "c1"))
        .and(query_param("filters", "IsUnplayed"))
        // Right in it, whatever it is.
        .and(wiremock::matchers::query_param_is_missing("recursive"))
        .and(wiremock::matchers::query_param_is_missing("includeItemTypes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{ "Id": "m1", "Name": "One", "Type": "Movie" }], "TotalRecordCount": 1
        })))
        .mount(&server)
        .await;
    let filters = LibraryFilters { watched: "unwatched".into(), ..Default::default() };
    let collection = Library { id: "c1".into(), name: "Tides".into(), kind: "collection".into(), films: true };
    let page = app.library_page(collection, filters, 0, 1000).await.expect("page");
    assert_eq!((page.cards.len(), page.next), (1, None));
}

#[tokio::test]
async fn filters_reach_the_server() {
    let (server, app) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("filters", "IsResumable,IsFavorite"))
        .and(query_param("genres", "Drama"))
        .and(query_param("minCommunityRating", "7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{ "Id": "m1", "Name": "One", "Type": "Movie" }], "TotalRecordCount": 1
        })))
        .mount(&server)
        .await;
    let filters = LibraryFilters {
        watched: "progress".into(),
        favourites: true,
        genres: vec!["Drama".into()],
        rating: 7,
        ..Default::default()
    };
    let page = app.library_page(films(), filters, 0, 60).await.expect("page");
    assert_eq!(page.cards.len(), 1);
    assert_eq!((page.next, page.total), (None, Some(1)));
}

/// Without `recursive` the server doesn't look at `is4K`.
#[tokio::test]
async fn only_4k_shows_in_a_collection() {
    let (server, app) = signed_in().await;
    let film = |id: &str, width: u32| json!({ "Id": id, "Name": id, "Type": "Movie", "MediaStreams": [{ "Type": "Video", "Index": 0, "Width": width }] });
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [film("a", 1920), film("b", 3840)], "TotalRecordCount": 2 })))
        .mount(&server)
        .await;
    let collection = Library { id: "c1".into(), name: "Tides".into(), kind: "collection".into(), films: true };
    let page = app.library_page(collection, LibraryFilters { uhd: true, ..Default::default() }, 0, 1000).await.expect("page");
    assert_eq!(page.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b"]);
    assert_eq!((page.next, page.total), (None, None));
}

/// The server can't filter by HDR, so pages are read until some turn up.
#[tokio::test]
async fn hdr_reads_on_past_pages_without_any() {
    let (server, app) = signed_in().await;
    let film = |id: &str, range: &str| {
        json!({ "Id": id, "Name": id, "Type": "Movie", "MediaStreams": [{ "Type": "Video", "Index": 0, "VideoRange": range }] })
    };
    for (start, items) in [
        ("0", vec![film("a", "SDR"), film("b", "SDR")]),
        ("2", vec![film("c", "HDR"), film("d", "SDR")]),
    ] {
        Mock::given(method("GET"))
            .and(path("/Items"))
            .and(query_param("startIndex", start))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": items, "TotalRecordCount": 4 })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let page = app.library_page(films(), LibraryFilters { hdr: true, ..Default::default() }, 0, 60).await.expect("page");
    assert_eq!(page.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c"]);
    assert_eq!(page.next, None);
}

/// Several filters are picked in one go, each while the last is still read.
#[tokio::test]
async fn other_filters_end_the_search_for_hdr() {
    let (server, app) = signed_in().await;
    let page = json!({ "Items": [{ "Id": "a", "Name": "a", "Type": "Movie" }], "TotalRecordCount": 1000 });
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page).set_delay(Duration::from_millis(50)))
        .mount(&server)
        .await;
    let hdr = LibraryFilters { hdr: true, ..Default::default() };
    let (first, second) = tokio::join!(app.library_page(films(), hdr, 0, 60), async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        app.library_page(films(), LibraryFilters::default(), 0, 60).await
    });
    assert_eq!(first.expect("first").cards.len(), 0);
    assert_eq!(second.expect("second").cards.len(), 1);
    let asked = server.received_requests().await.expect("recording");
    assert_eq!(asked.iter().filter(|r| r.url.path() == "/Items").count(), 2);
}

#[tokio::test]
async fn searches_are_remembered_until_forgotten() {
    let (_server, app) = signed_in().await;
    for text in ["dune", "foxglove"] {
        app.remember_search(text.into());
    }
    assert_eq!(app.recent_searches(), ["foxglove", "dune"]);
    app.forget_search(Some("foxglove".into()));
    assert_eq!(app.recent_searches(), ["dune"]);
    app.forget_search(None);
    assert!(app.recent_searches().is_empty());
}
