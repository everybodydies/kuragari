//! AniList client against wiremock. Shapes follow docs.anilist.co:
//! GraphQL POST body `{ "query", "variables" }` ("Authenticated Requests"),
//! `SaveMediaListEntry` arguments (Mutation reference), errors and 429
//! handling ("Rate Limiting").

use std::time::Duration;

use serde_json::{Value, json};
use trackers::anilist::{Client, FuzzyDate, ListStatus, MediaListEntry, RewatchStep, SaveOutcome, WatchedDays};
use trackers::{AppInfo, Error};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN: &str = "header.payload.signature";

fn client(server: &MockServer) -> Client {
    Client::with_options(TOKEN, &server.uri(), AppInfo::new("kuragari-test", "1.2.3"))
}

/// Matches a GraphQL request whose query contains `needle` and whose
/// `variables` equal `vars` exactly (so omitted arguments stay omitted).
fn gql(needle: &'static str, vars: Value) -> impl Fn(&Request) -> bool + Send + Sync + 'static {
    move |req: &Request| {
        let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
            return false;
        };
        body["query"].as_str().is_some_and(|q| q.contains(needle)) && body["variables"] == vars
    }
}

/// Any `SaveMediaListEntry` mutation.
fn mutation() -> impl Fn(&Request) -> bool + Send + Sync + 'static {
    |req: &Request| {
        serde_json::from_slice::<Value>(&req.body)
            .ok()
            .and_then(|b| {
                b["query"]
                    .as_str()
                    .map(|q| q.contains("SaveMediaListEntry("))
            })
            .unwrap_or(false)
    }
}

/// Every AniList request: POST to the endpoint with the documented headers.
fn post() -> wiremock::MockBuilder {
    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("authorization", "Bearer header.payload.signature"))
        .and(header("content-type", "application/json"))
        .and(header("accept", "application/json"))
}

fn media_body(episodes: Option<u32>, format: &str, entry: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "data": { "Media": {
            "id": 21, "episodes": episodes, "format": format,
            "title": { "romaji": "One Piece", "english": "ONE PIECE", "native": "ONE PIECE", "userPreferred": "One Piece" },
            "mediaListEntry": entry
        } }
    }))
}

fn saved(id: u64, status: &str, progress: u32, repeat: u32) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "data": { "SaveMediaListEntry": {
            "id": id, "mediaId": 21, "status": status, "progress": progress, "repeat": repeat
        } }
    }))
}

async fn mount_media(server: &MockServer, episodes: Option<u32>, format: &str, entry: Value) {
    post()
        .and(gql("Media(id: $id, type: ANIME)", json!({ "id": 21 })))
        .respond_with(media_body(episodes, format, entry))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn viewer() {
    let server = MockServer::start().await;
    post()
        .and(gql("Viewer { id name }", json!({})))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": { "Viewer": { "id": 5, "name": "Josh" } } })),
        )
        .expect(1)
        .mount(&server)
        .await;
    let v = client(&server).viewer().await.unwrap();
    assert_eq!((v.id, v.name.as_str()), (5, "Josh"));
}

/// Asked for together with where it stands, so it costs no request.
#[tokio::test]
async fn media_says_what_it_was_made_from() {
    let server = MockServer::start().await;
    let edge = |relation: &str, title: &str| json!({ "relationType": relation, "node": { "type": "MANGA", "format": "MANGA", "countryOfOrigin": "JP", "averageScore": 87, "title": { "userPreferred": title } } });
    let media = json!({ "id": 21, "source": "MANGA", "sources": { "edges": [edge("ALTERNATIVE", "Spin-off"), edge("SOURCE", "The manga")] } });
    post().and(gql("source(version: 3)", json!({ "id": 21 }))).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": media } }))).expect(1).mount(&server).await;
    let source = client(&server).media(21).await.unwrap().source.unwrap();
    let work = source.work.unwrap();
    assert_eq!((source.kind.as_str(), work.title.as_str(), work.score), ("MANGA", "The manga", Some(87)));
}

#[tokio::test]
async fn media_and_entry() {
    let server = MockServer::start().await;
    post()
        .and(gql(
            "mediaListEntry { id mediaId status progress repeat score(format: POINT_100) startedAt { year month day }",
            json!({ "id": 21 }),
        ))
        .respond_with(media_body(
            Some(12),
            "TV",
            json!({ "id": 7, "mediaId": 21, "status": "PAUSED", "progress": 4, "repeat": 0, "score": 85.0 }),
        ))
        .expect(2)
        .mount(&server)
        .await;
    let c = client(&server);
    let m = c.media(21).await.unwrap();
    assert_eq!(m.episodes, Some(12));
    assert_eq!(m.format.as_deref(), Some("TV"));
    assert_eq!(m.title.display(), Some("One Piece"));
    assert_eq!(
        c.media_list_entry(21).await.unwrap(),
        Some(MediaListEntry {
            id: 7,
            media_id: 21,
            status: Some(ListStatus::Paused),
            progress: Some(4),
            repeat: Some(0),
            score: Some(85),
            started_at: None,
            completed_at: None,
            created_at: None,
        })
    );
    assert_eq!(m.media_list_entry.unwrap().score_10(), Some(9));
}

#[tokio::test]
async fn unknown_media_is_not_found() {
    let server = MockServer::start().await;
    post()
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errors": [{ "message": "Not Found.", "status": 404, "locations": [{ "line": 1, "column": 19 }] }],
            "data": { "Media": null }
        })))
        .mount(&server)
        .await;
    let e = client(&server).media(999_999_999).await.unwrap_err();
    assert!(
        matches!(e, Error::NotFound(_)) && !e.is_retryable(),
        "{e:?}"
    );
}

#[tokio::test]
async fn first_episode_creates_current_entry() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "mediaId": 21, "status": "CURRENT", "progress": 3 }),
        ))
        .respond_with(saved(100, "CURRENT", 3, 0))
        .expect(1)
        .mount(&server)
        .await;
    let out = client(&server).set_progress(21, 3, None).await.unwrap();
    assert!(
        matches!(out, SaveOutcome::Updated(e) if e.progress == Some(3) && e.status == Some(ListStatus::Current))
    );
}

#[tokio::test]
async fn last_episode_completes() {
    let server = MockServer::start().await;
    mount_media(
        &server,
        Some(12),
        "TV",
        json!({ "id": 99, "mediaId": 21, "status": "CURRENT", "progress": 11, "repeat": 0 }),
    )
    .await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": 12 }),
        ))
        .respond_with(saved(99, "COMPLETED", 12, 0))
        .expect(1)
        .mount(&server)
        .await;
    let out = client(&server).set_progress(21, 12, None).await.unwrap();
    assert!(matches!(out, SaveOutcome::Updated(e) if e.status == Some(ListStatus::Completed)));
}

#[tokio::test]
async fn progress_never_goes_down_and_completed_is_kept() {
    for entry in [
        json!({ "id": 99, "mediaId": 21, "status": "CURRENT", "progress": 5, "repeat": 0 }),
        json!({ "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": 12, "repeat": 0 }),
    ] {
        let server = MockServer::start().await;
        mount_media(&server, Some(12), "TV", entry).await;
        // No mutation may be sent.
        post()
            .and(mutation())
            .respond_with(saved(0, "CURRENT", 0, 0))
            .expect(0)
            .mount(&server)
            .await;
        let out = client(&server).set_progress(21, 3, None).await.unwrap();
        assert!(matches!(out, SaveOutcome::Unchanged(_)), "{out:?}");
    }
}

#[tokio::test]
async fn rewatch_finish_increments_repeat() {
    let server = MockServer::start().await;
    mount_media(
        &server,
        Some(12),
        "TV",
        json!({ "id": 99, "mediaId": 21, "status": "REPEATING", "progress": 11, "repeat": 1 }),
    )
    .await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": 12, "repeat": 2 }),
        ))
        .respond_with(saved(99, "COMPLETED", 12, 2))
        .expect(1)
        .mount(&server)
        .await;
    let out = client(&server).set_progress(21, 12, None).await.unwrap();
    assert!(matches!(out, SaveOutcome::Updated(e) if e.repeat == Some(2)));
}

#[tokio::test]
async fn rewatch_in_progress_stays_repeating() {
    let server = MockServer::start().await;
    mount_media(
        &server,
        Some(12),
        "TV",
        json!({ "id": 99, "mediaId": 21, "status": "REPEATING", "progress": 2, "repeat": 1 }),
    )
    .await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "id": 99, "mediaId": 21, "status": "REPEATING", "progress": 3 }),
        ))
        .respond_with(saved(99, "REPEATING", 3, 1))
        .expect(1)
        .mount(&server)
        .await;
    client(&server).set_progress(21, 3, None).await.unwrap();
}

/// The entry `before` of a media with `total` episodes, then `step`:
/// what is saved (`Null`: nothing).
async fn rewatch_step(total: u32, before: Value, step: RewatchStep, want: Value) {
    let server = MockServer::start().await;
    mount_media(&server, Some(total), "TV", before).await;
    let saves = u64::from(!want.is_null());
    let status = want["status"].as_str().unwrap_or("CURRENT").to_owned();
    let mutation = if want.is_null() { json!({}) } else { want };
    post()
        .and(gql("SaveMediaListEntry(", mutation))
        .respond_with(saved(99, &status, 1, 1))
        .expect(saves)
        .mount(&server)
        .await;
    let c = client(&server);
    let media = c.media(21).await.unwrap();
    let out = c.save_rewatch(&media, step).await.unwrap();
    assert_eq!(matches!(out, SaveOutcome::Updated(_)), saves == 1, "{out:?}");
}

#[tokio::test]
async fn rewatch_steps() {
    let entry = |status: &str, progress: u32| {
        json!({ "id": 99, "mediaId": 21, "status": status, "progress": progress, "repeat": 1 })
    };
    let save = |status: &str, progress: u32| {
        json!({ "id": 99, "mediaId": 21, "status": status, "progress": progress })
    };
    let counted = |progress: u32| {
        json!({ "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": progress, "repeat": 2 })
    };
    let ep = |episode: u32| RewatchStep { episode: Some(episode), restart: false, last: false };
    let first = |episode: u32| RewatchStep { restart: true, ..ep(episode) };
    let last = |episode: u32| RewatchStep { last: true, ..ep(episode) };

    // It opens again at its first episode, also when one was going already.
    rewatch_step(12, entry("COMPLETED", 12), first(1), save("REPEATING", 1)).await;
    rewatch_step(12, entry("REPEATING", 5), first(1), save("REPEATING", 1)).await;
    // Then goes on, never back, and counts at the end.
    rewatch_step(12, entry("REPEATING", 1), ep(2), save("REPEATING", 2)).await;
    rewatch_step(12, entry("REPEATING", 3), ep(2), Value::Null).await;
    rewatch_step(12, entry("REPEATING", 11), last(12), counted(12)).await;
    // Paused on AniList and picked up again.
    rewatch_step(12, entry("PAUSED", 5), ep(6), save("REPEATING", 6)).await;
    // Completed meanwhile: a late episode leaves it alone.
    rewatch_step(12, entry("COMPLETED", 12), ep(5), Value::Null).await;
    // One season of a longer entry: completed again, not counted.
    rewatch_step(220, entry("REPEATING", 34), last(35), save("COMPLETED", 220)).await;
    // A single episode, and a movie.
    rewatch_step(1, entry("COMPLETED", 1), first(1), counted(1)).await;
    let movie = RewatchStep { episode: None, restart: true, last: true };
    rewatch_step(1, entry("COMPLETED", 1), movie, counted(1)).await;
    // Never completed on AniList: ordinary progress.
    let current = json!({ "mediaId": 21, "status": "CURRENT", "progress": 1 });
    rewatch_step(12, Value::Null, first(1), current).await;
}

#[tokio::test]
async fn total_override_and_clamping() {
    // AniList doesn't know the count yet (airing); caller knows it's 2.
    let server = MockServer::start().await;
    mount_media(&server, None, "TV", Value::Null).await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "mediaId": 21, "status": "COMPLETED", "progress": 2 }),
        ))
        .respond_with(saved(1, "COMPLETED", 2, 0))
        .expect(1)
        .mount(&server)
        .await;
    client(&server).set_progress(21, 2, Some(2)).await.unwrap();
}

#[tokio::test]
async fn episode_past_the_end_is_clamped_but_not_completed() {
    // Episode 20 of a 12-episode entry is a mapping error: never COMPLETED for it.
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "mediaId": 21, "status": "CURRENT", "progress": 12 }),
        ))
        .respond_with(saved(1, "CURRENT", 12, 0))
        .expect(1)
        .mount(&server)
        .await;
    client(&server).set_progress(21, 20, None).await.unwrap();
}

#[tokio::test]
async fn movie_completed() {
    let server = MockServer::start().await;
    mount_media(&server, Some(1), "MOVIE", Value::Null).await;
    post()
        .and(gql(
            "SaveMediaListEntry(",
            json!({ "mediaId": 21, "status": "COMPLETED", "progress": 1 }),
        ))
        .respond_with(saved(5, "COMPLETED", 1, 0))
        .expect(1)
        .mount(&server)
        .await;
    let out = client(&server).mark_movie_completed(21, WatchedDays::default()).await.unwrap();
    assert!(matches!(out, SaveOutcome::Updated(_)));
}

#[tokio::test]
async fn movie_already_completed_is_unchanged() {
    let server = MockServer::start().await;
    mount_media(
        &server,
        Some(1),
        "MOVIE",
        json!({ "id": 5, "mediaId": 21, "status": "COMPLETED", "progress": 1, "repeat": 0 }),
    )
    .await;
    post()
        .and(mutation())
        .respond_with(saved(0, "CURRENT", 0, 0))
        .expect(0)
        .mount(&server)
        .await;
    let out = client(&server).mark_movie_completed(21, WatchedDays::default()).await.unwrap();
    assert!(matches!(out, SaveOutcome::Unchanged(_)));
}

#[tokio::test]
async fn rate_limit_is_retryable_with_delay() {
    let server = MockServer::start().await;
    // Exactly the documented 429 response.
    post()
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "30")
                .insert_header("X-RateLimit-Limit", "90")
                .insert_header("X-RateLimit-Remaining", "0")
                .insert_header("X-RateLimit-Reset", "1502035959")
                .set_body_json(json!({ "data": null, "errors": [{ "message": "Too Many Requests.", "status": 429 }] })),
        )
        .mount(&server)
        .await;
    let e = client(&server).viewer().await.unwrap_err();
    assert!(
        matches!(e, Error::RateLimited { .. }) && e.is_retryable(),
        "{e:?}"
    );
    assert_eq!(e.retry_after(), Some(Duration::from_secs(30)));
}

#[tokio::test]
async fn invalid_token_and_server_errors() {
    let server = MockServer::start().await;
    post()
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [{ "message": "Invalid token", "status": 400 }], "data": null
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    post()
        .respond_with(ResponseTemplate::new(500).set_body_string("<html>oops</html>"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    post()
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [{ "message": "Validation error.", "status": 400 }], "data": null
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    // A broken query mentions "token" but is not a sign-in problem.
    post()
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [{ "message": "Syntax Error: Unexpected token \"}\".", "status": 400 }],
            "data": null
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let e = c.viewer().await.unwrap_err();
    assert!(e.is_unauthorized() && !e.is_retryable(), "{e:?}");
    let e = c.viewer().await.unwrap_err();
    assert!(
        matches!(e, Error::Http { status: 500, .. }) && e.is_retryable(),
        "{e:?}"
    );
    let e = c.viewer().await.unwrap_err();
    assert!(matches!(e, Error::GraphQl(_)) && !e.is_retryable(), "{e:?}");
    let e = c.viewer().await.unwrap_err();
    assert!(
        matches!(e, Error::GraphQl(_)) && !e.is_unauthorized(),
        "{e:?}"
    );
}

#[test]
fn debug_does_not_print_the_token() {
    let c = trackers::anilist::Client::new("eyJsecret.eyJsecret.sig");
    let dbg = format!("{c:?}");
    assert!(!dbg.contains("secret") && dbg.contains("redacted"), "{dbg}");
}

#[tokio::test]
async fn anime_list_merges_status_and_custom_lists() {
    let server = MockServer::start().await;
    let media = |id: u64, format: &str| {
        json!({
            "id": id, "episodes": 12, "format": format, "status": "FINISHED",
            "seasonYear": 2019, "averageScore": if id == 103 { None } else { Some(84) }, "startDate": { "year": 2019 },
            "title": { "romaji": format!("Show {id}"), "english": null, "native": null, "userPreferred": format!("Show {id}") },
            "coverImage": { "large": format!("https://img/{id}-l.jpg"), "extraLarge": format!("https://img/{id}-xl.jpg") }
        })
    };
    post()
        .and(gql("averageScore", json!({ "userId": 7 })))
        .and(gql("MediaListCollection(", json!({ "userId": 7 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "MediaListCollection": { "lists": [
                // A custom list first: its copy of entry 1 is dropped, and
                // entry 3 (hidden from the status lists) is kept.
                { "isCustomList": true, "entries": [
                    { "id": 1, "status": "CURRENT", "progress": 5, "updatedAt": 300, "score": 0, "media": media(101, "TV") },
                    { "id": 3, "status": "PLANNING", "progress": 0, "updatedAt": 100, "score": null, "media": media(103, "MOVIE") }
                ] },
                { "isCustomList": false, "entries": [
                    { "id": 1, "status": "CURRENT", "progress": 5, "updatedAt": 300, "score": 85.0, "media": media(101, "TV") },
                    { "id": 2, "status": "COMPLETED", "progress": 12, "updatedAt": 200, "score": 70.0, "media": media(102, "TV") },
                    // Media AniList no longer sends: skipped, not fatal.
                    { "id": 4, "status": "CURRENT", "progress": 1, "updatedAt": 50, "score": null, "media": null },
                    null
                ] },
                null
            ] } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let list = client(&server).anime_list(7).await.unwrap();
    let ids: Vec<u64> = list.iter().map(|e| e.id).collect();
    assert_eq!(ids, [1, 2, 3], "newest first, each entry once");
    assert_eq!(list[0].status, Some(ListStatus::Current));
    assert_eq!(list[0].score, Some(85), "the status list's copy wins");
    assert_eq!(list[0].media.cover_url(), Some("https://img/101-xl.jpg"));
    assert_eq!(list[0].media.year(), Some(2019));
    assert!(list[2].media.is_movie());
    assert_eq!(list[2].score, None);
    assert_eq!((list[0].media.average_score, list[2].media.average_score), (Some(84), None));
}

#[tokio::test]
async fn anime_list_without_collection_is_not_found() {
    let server = MockServer::start().await;
    post()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "MediaListCollection": null } })))
        .mount(&server)
        .await;
    let err = client(&server).anime_list(7).await.unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
}

// ---- Scores: SaveMediaListEntry(scoreRaw) ----

fn scored(status: &str, score: u32) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "data": { "SaveMediaListEntry": {
            "id": 7, "mediaId": 21, "status": status, "progress": 3, "repeat": 0, "score": score
        } }
    }))
}

#[tokio::test]
async fn score_keeps_the_status_of_an_existing_entry() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", json!({ "id": 7, "mediaId": 21, "status": "CURRENT", "progress": 3 })).await;
    post()
        .and(gql("scoreRaw: $scoreRaw", json!({ "id": 7, "mediaId": 21, "scoreRaw": 83 })))
        .respond_with(scored("CURRENT", 83))
        .expect(1)
        .mount(&server)
        .await;
    let e = client(&server).set_score(21, Some(83), ListStatus::Completed, None).await.unwrap();
    assert_eq!((e.status, e.score, e.score_10()), (Some(ListStatus::Current), Some(83), Some(8)));
}

#[tokio::test]
async fn score_adds_a_new_entry_with_its_status() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    post()
        .and(gql("scoreRaw: $scoreRaw", json!({ "mediaId": 21, "status": "COMPLETED", "scoreRaw": 100 })))
        .respond_with(scored("COMPLETED", 100))
        .expect(1)
        .mount(&server)
        .await;
    let e = client(&server).set_score(21, Some(100), ListStatus::Completed, None).await.unwrap();
    assert_eq!(e.score_10(), Some(10));
}

#[tokio::test]
async fn score_adds_a_season_as_completed_only_when_it_is_over() {
    for (total, watched_to, status) in [
        (Some(12), 12, "COMPLETED"),
        // The library's season goes on into the next entry.
        (Some(12), 24, "COMPLETED"),
        (Some(12), 5, "CURRENT"),
        // Still airing, with no total yet.
        (None, 5, "CURRENT"),
    ] {
        let server = MockServer::start().await;
        mount_media(&server, total, "TV", Value::Null).await;
        post()
            .and(gql("scoreRaw: $scoreRaw", json!({ "mediaId": 21, "status": status, "scoreRaw": 80 })))
            .respond_with(scored(status, 80))
            .expect(1)
            .mount(&server)
            .await;
        client(&server).set_score(21, Some(80), ListStatus::Completed, Some(watched_to)).await.unwrap();
    }
}

#[tokio::test]
async fn clearing_a_score_sends_zero_and_needs_an_entry() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", json!({ "id": 7, "mediaId": 21, "status": "COMPLETED", "progress": 12, "score": 60 })).await;
    post()
        .and(gql("scoreRaw: $scoreRaw", json!({ "id": 7, "mediaId": 21, "scoreRaw": 0 })))
        .respond_with(scored("COMPLETED", 0))
        .expect(1)
        .mount(&server)
        .await;
    let e = client(&server).set_score(21, None, ListStatus::Completed, None).await.unwrap();
    assert_eq!(e.score_10(), None);

    let empty = MockServer::start().await;
    mount_media(&empty, Some(12), "TV", Value::Null).await;
    post().and(mutation()).respond_with(scored("COMPLETED", 0)).expect(0).mount(&empty).await;
    assert!(matches!(
        client(&empty).set_score(21, None, ListStatus::Completed, None).await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn out_of_range_scores_are_refused() {
    let server = MockServer::start().await;
    post().respond_with(scored("CURRENT", 0)).expect(0).mount(&server).await;
    for bad in [0, 101] {
        assert!(matches!(
            client(&server).set_score(21, Some(bad), ListStatus::Current, None).await,
            Err(Error::InvalidInput(_))
        ));
    }
}

// ---- Discover: season, trending, recommendations, Add to Planning ----

fn found(id: u64, title: &str, entry: Value) -> Value {
    json!({
        "id": id, "episodes": 12, "format": "TV", "status": "RELEASING", "seasonYear": 2026,
        "startDate": { "year": 2026 },
        "title": { "romaji": title, "english": null, "native": null, "userPreferred": title },
        "coverImage": { "large": "l.jpg", "extraLarge": null },
        "mediaListEntry": entry
    })
}

#[tokio::test]
async fn browse_rows_reads_every_row_in_one_request() {
    use trackers::anilist::{Browse, BrowseSort, Season};
    let server = MockServer::start().await;
    post()
        .and(|req: &Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let q = body["query"].as_str().unwrap_or("");
            q.contains("r0: Page(page: 1, perPage: 20) { media(type: ANIME, isAdult: false, sort: [POPULARITY_DESC, ID], season: FALL, seasonYear: 2026)")
                && q.contains("sort: [TRENDING_DESC, ID])")
                && q.contains("format_in: [MOVIE]")
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": {
            "r0": { "media": [
                found(1, "Alpha", Value::Null),
                found(2, "Beta", json!({ "id": 9, "status": "PLANNING" })),
                { "id": "not a number" }
            ] },
            "r1": null,
            "r2": { "media": [found(3, "Gamma", Value::Null)] }
        } })))
        .expect(1)
        .mount(&server)
        .await;
    let base = Browse { descending: true, ..Browse::default() };
    let rows = [
        Browse { season: Some(Season::Fall), year: Some(2026), ..base.clone() },
        Browse { sort: BrowseSort::Trending, ..base.clone() },
        Browse { formats: vec!["MOVIE".into()], ..base },
    ];
    let got = client(&server).browse_rows(&rows, 20).await.unwrap();
    assert_eq!(got.iter().map(Vec::len).collect::<Vec<_>>(), vec![2, 0, 1], "the unreadable item is skipped");
    assert_eq!(got[0][0].media.title.display(), Some("Alpha"));
    assert_eq!(got[0][0].media_list_entry, None);
    assert_eq!(got[0][1].media_list_entry.as_ref().and_then(|e| e.status), Some(ListStatus::Planning));
    assert_eq!(got[0][0].media.cover_url(), Some("l.jpg"));
}

/// One lookup for all of them, in the order asked for, whatever order
/// AniList answers in.
#[tokio::test]
async fn recommendations_for_several_titles_in_one_lookup() {
    let server = MockServer::start().await;
    post()
        .and(gql("Page(page: 1, perPage: 6) { media(id_in: $ids, type: ANIME) { id recommendations(", json!({ "ids": [10, 12, 11] })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": { "media": [
            { "id": 11, "recommendations": { "nodes": [{ "rating": 7, "mediaRecommendation": found(8, "Zeta", Value::Null) }] } },
            { "id": 10, "recommendations": { "nodes": [
                { "rating": 120, "mediaRecommendation": found(5, "Delta", Value::Null) },
                { "rating": 9, "mediaRecommendation": { "isAdult": true, "id": 6, "title": { "userPreferred": "X" } } },
                { "rating": 3, "mediaRecommendation": null },
                null
            ] } }
        ] } } })))
        .expect(1)
        .mount(&server)
        .await;
    // AniList no longer has 12.
    let recs = client(&server).recommendations(&[10, 12, 11]).await.unwrap();
    assert_eq!(recs.iter().map(|r| (r.source, r.rating, r.found.media.id)).collect::<Vec<_>>(), vec![(10, 120, 5), (11, 7, 8)]);
    // Nothing to ask about: no request.
    assert!(client(&server).recommendations(&[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn add_to_planning_creates_a_planning_entry() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    post()
        .and(gql("SaveMediaListEntry(", json!({ "mediaId": 21, "status": "PLANNING", "progress": 0 })))
        .respond_with(saved(30, "PLANNING", 0, 0))
        .expect(1)
        .mount(&server)
        .await;
    let out = client(&server).add_to_planning(21).await.unwrap();
    assert!(matches!(out, SaveOutcome::Updated(ref e) if e.status == Some(ListStatus::Planning)), "{out:?}");
}

#[tokio::test]
async fn add_to_planning_leaves_a_listed_anime_alone() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", json!({ "id": 7, "mediaId": 21, "status": "CURRENT", "progress": 3 })).await;
    post().and(mutation()).respond_with(saved(7, "PLANNING", 0, 0)).expect(0).mount(&server).await;
    let out = client(&server).add_to_planning(21).await.unwrap();
    assert!(matches!(out, SaveOutcome::Unchanged(ref e) if e.status == Some(ListStatus::Current)), "{out:?}");
}

// ---- Browse and the page of one anime ----

#[tokio::test]
async fn browse_reads_a_page_and_whether_more_follow() {
    let server = MockServer::start().await;
    post()
        .and(gql("seasonYear: $seasonYear", json!({ "page": 2, "perPage": 40, "sort": ["POPULARITY_DESC", "ID"], "season": "SUMMER", "seasonYear": 2024 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": {
            "pageInfo": { "hasNextPage": true }, "media": [found(4, "Delta", Value::Null)]
        } } })))
        .expect(1)
        .mount(&server)
        .await;
    let b = trackers::anilist::Browse {
        season: Some(trackers::anilist::Season::Summer),
        year: Some(2024),
        descending: true,
        ..Default::default()
    };
    let page = client(&server).browse(&b, 2, 40).await.unwrap();
    assert!(page.has_more);
    assert_eq!(page.found.iter().map(|f| f.media.id).collect::<Vec<_>>(), vec![4]);
}

#[tokio::test]
async fn anime_page_reads_every_part() {
    let server = MockServer::start().await;
    let mut media = found(9, "Main", json!({ "id": 1, "status": "CURRENT", "progress": 4, "score": 83 }));
    let mut sequel = found(10, "Main 2", Value::Null);
    sequel["type"] = json!("ANIME");
    let mut manga = found(11, "Main (manga)", Value::Null);
    manga["type"] = json!("MANGA");
    for (k, v) in json!({
        "startDate": { "year": 2026, "month": 10, "day": 3 },
        "description": "One.<br>Two.", "bannerImage": "b.jpg", "genres": ["Drama"], "popularity": 1200, "averageScore": 84,
        "duration": 24, "source": "MANGA", "season": "FALL",
        "tags": [{ "name": "Low", "rank": 20 }, { "name": "Top", "rank": 90 }, { "name": "Twist", "rank": 99, "isMediaSpoiler": true }],
        "studios": { "nodes": [{ "name": "Studio" }] },
        "trailer": { "id": "abc_1-2", "site": "youtube" },
        "nextAiringEpisode": { "episode": 5, "airingAt": 100 },
        "externalLinks": [
            { "url": "https://a", "site": "Site", "type": "STREAMING" },
            { "url": "https://b", "site": "Site", "type": "STREAMING" },
            { "url": "https://c", "site": "Wiki", "type": "INFO" }
        ],
        "characters": { "edges": [{ "node": { "name": { "userPreferred": "Hero" }, "image": { "large": "h.jpg" } }, "voiceActors": [{ "name": { "userPreferred": "Voice" } }] }, null] },
        "sources": { "edges": [{ "relationType": "SOURCE", "node": manga }] },
        "relations": { "edges": [{ "relationType": "SEQUEL", "node": sequel }, { "relationType": "SOURCE", "node": manga }] },
        "recommendations": { "nodes": [{ "rating": 9, "mediaRecommendation": found(12, "Like it", Value::Null) }, { "rating": 1, "mediaRecommendation": null }] }
    })
    .as_object()
    .unwrap()
    {
        media[k] = v.clone();
    }
    post()
        .and(gql("mediaListEntry { id status progress score(format: POINT_100) }", json!({ "id": 9 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": media } })))
        .expect(1)
        .mount(&server)
        .await;
    let p = client(&server).anime_page(9).await.unwrap();
    assert_eq!(p.description, "One.\nTwo.");
    assert_eq!(p.tags, vec!["Top", "Low"]);
    assert_eq!(p.trailer.as_deref(), Some("https://www.youtube.com/watch?v=abc_1-2"));
    assert_eq!(p.next.map(|n| n.next.episode), Some(5));
    assert_eq!(p.streams.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(), vec!["https://a"]);
    assert_eq!((p.characters.len(), p.characters[0].voice.as_deref()), (1, Some("Voice")));
    assert_eq!(p.related.iter().map(|r| (r.relation.as_str(), r.found.media.id)).collect::<Vec<_>>(), vec![("SEQUEL", 10)], "no manga");
    assert_eq!(p.source.and_then(|s| s.work).map(|w| w.title).as_deref(), Some("Main (manga)"));
    assert_eq!(p.recommended.iter().map(|f| f.media.id).collect::<Vec<_>>(), vec![12]);
    assert_eq!(p.found.media_list_entry.as_ref().map(|e| (e.progress, e.score)), Some((Some(4), Some(83))));
    assert_eq!(p.found.media.start_date.and_then(|d| d.day), Some(3));
    assert_eq!(p.found.media.average_score, Some(84));
}

/// The people followed, without the viewer (AniList counts them in) and
/// without rows that can't be read.
#[tokio::test]
async fn following_lists_other_peoples_entries() {
    let server = MockServer::start().await;
    let row = |id: u64, status: &str, progress: Value, score: f64| {
        json!({ "status": status, "progress": progress, "score": score,
            "user": { "id": id, "name": format!("u{id}"), "siteUrl": format!("https://anilist.co/user/u{id}"), "avatar": { "large": "a.png" } }, "media": { "episodes": 12 } })
    };
    let mut bare = row(4, "PLANNING", Value::Null, 0.0);
    bare["user"]["avatar"] = Value::Null;
    let rows = json!([row(2, "CURRENT", json!(5), 85.0), row(1, "COMPLETED", json!(12), 90.0), { "status": "CURRENT", "user": null },
        row(3, "SOMETHING_NEW", json!(1), 0.0), null, bare]);
    post()
        .and(gql("Viewer {", json!({})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Viewer": { "id": 1, "name": "u1" } } })))
        .expect(1)
        .mount(&server)
        .await;
    post()
        .and(gql("query ($id: Int) { Page(page: 1, perPage: 50) { mediaList(mediaId: $id, type: ANIME, isFollowing: true", json!({ "id": 9 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": {
            "Page": { "mediaList": rows }
        } })))
        .expect(1)
        .mount(&server)
        .await;
    let p = client(&server).following(9).await.unwrap();
    assert_eq!(p.people.iter().map(|f| (f.name.as_str(), f.progress, f.score)).collect::<Vec<_>>(), vec![("u2", 5, Some(85)), ("u4", 0, None)]);
    assert_eq!((p.people[0].avatar.as_deref(), p.people[1].avatar.as_deref()), (Some("a.png"), None));
    assert_eq!((p.episodes, p.more), (Some(12), false));
}

#[tokio::test]
async fn an_entry_is_read_whole_and_only_changes_are_sent() {
    use trackers::anilist::{EntryEdit, FuzzyDate};
    let server = MockServer::start().await;
    let entry = json!({ "id": 7, "status": "CURRENT", "progress": 4, "repeat": 0, "score": 83, "notes": "ok",
        "startedAt": { "year": 2026, "month": 10, "day": 3 }, "completedAt": { "year": null, "month": null, "day": null } });
    post()
        .and(gql("mediaListEntry { id status progress repeat", json!({ "id": 9 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": {
            "id": 9, "episodes": 12, "format": "TV", "title": { "userPreferred": "Main" }, "mediaListEntry": entry
        } } })))
        .mount(&server)
        .await;
    let m = client(&server).entry(9).await.unwrap();
    let e = m.entry.unwrap();
    assert_eq!((e.id, e.progress, e.score, e.notes.as_deref()), (7, Some(4), Some(83), Some("ok")));
    assert_eq!(e.started_at, Some(FuzzyDate { year: Some(2026), month: Some(10), day: Some(3) }));

    // A cleared date is nulls, a cleared score 0; the rest isn't mentioned.
    post()
        .and(gql(
            "SaveMediaListEntry(id: $id, mediaId: $mediaId, scoreRaw: $scoreRaw, startedAt: $startedAt)",
            json!({ "id": 7, "mediaId": 9, "scoreRaw": 0, "startedAt": { "year": null, "month": null, "day": null } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "SaveMediaListEntry": { "id": 7, "status": "CURRENT", "score": 0 } } })))
        .expect(1)
        .mount(&server)
        .await;
    let edit = EntryEdit { score: Some(0), started_at: Some(FuzzyDate::default()), ..Default::default() };
    let saved = client(&server).save_entry(9, Some(7), &edit).await.unwrap();
    assert_eq!((saved.status, saved.score), (Some(ListStatus::Current), None));
}

#[tokio::test]
async fn deleting_an_entry_already_gone_is_fine() {
    let server = MockServer::start().await;
    post()
        .and(gql("DeleteMediaListEntry(id: $id)", json!({ "id": 7 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "DeleteMediaListEntry": { "deleted": true } } })))
        .mount(&server)
        .await;
    post()
        .and(gql("DeleteMediaListEntry(id: $id)", json!({ "id": 8 })))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "errors": [{ "message": "Not Found.", "status": 404 }], "data": null })))
        .mount(&server)
        .await;
    client(&server).delete_entry(7).await.unwrap();
    client(&server).delete_entry(8).await.unwrap();
}

#[tokio::test]
async fn searches_anime_by_title() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(gql("search: $search", json!({ "page": 1, "perPage": 30, "sort": ["SEARCH_MATCH", "ID"], "search": "frieren" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": { "media": [
            { "id": 154587, "episodes": 28, "format": "TV", "status": "FINISHED", "isAdult": false, "seasonYear": 2023,
              "startDate": { "year": 2023 }, "title": { "userPreferred": "Sousou no Frieren" },
              "coverImage": { "large": "https://x/l.jpg", "extraLarge": null }, "mediaListEntry": null }
        ] } } })))
        .expect(1)
        .mount(&server)
        .await;
    let found = client(&server).search_anime("frieren", 30).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].media.id, found[0].media.episodes, found[0].media.year()), (154587, Some(28), Some(2023)));
}

/// Thirteen episodes mapped to an entry of twelve: the twelfth completes it.
#[tokio::test]
async fn an_episode_past_the_end_doesnt_hide_the_last() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    let media = client(&server).media(21).await.unwrap();
    assert_eq!(media.furthest(&[1, 13, 12, 0]), Some(12));
    assert_eq!(media.furthest(&[13, 14]), Some(14));
    assert_eq!(media.furthest(&[0]), None);
}

/// The dates saved with the furthest of `episodes` of a twelve-episode entry.
async fn dates_saved(before: Value, episodes: &[u32], days: WatchedDays) -> (Value, Value) {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", before).await;
    post().and(mutation()).respond_with(saved(99, "CURRENT", 1, 0)).expect(1).mount(&server).await;
    let episodes: Vec<_> = episodes.iter().map(|e| (*e, days.last)).collect();
    client(&server).set_furthest(21, &episodes, days).await.unwrap();
    let sent: Value = server.received_requests().await.unwrap().last().unwrap().body_json().unwrap();
    (sent["variables"]["startedAt"].clone(), sent["variables"]["completedAt"].clone())
}

#[tokio::test]
async fn dates_are_filled_in_but_never_replaced() {
    let day = |day| FuzzyDate { year: Some(2026), month: Some(12), day: Some(day) };
    let sent = |d| json!({ "year": 2026, "month": 12, "day": d });
    let entry = |status: &str, progress: u32, started: Value, completed: Value| {
        json!({
            "id": 99, "mediaId": 21, "status": status, "progress": progress, "repeat": 0,
            "startedAt": started, "completedAt": completed
        })
    };
    let unset = json!({ "year": null, "month": null, "day": null });
    let days = WatchedDays { first: Some(day(1)), last: Some(day(5)), at: None };
    let later = WatchedDays { first: None, ..days };

    // The first episodes, then the last one.
    assert_eq!(dates_saved(Value::Null, &[1, 2], days).await, (sent(1), Value::Null));
    let planned = entry("PLANNING", 0, unset.clone(), unset.clone());
    assert_eq!(dates_saved(planned, &[1], days).await, (sent(1), Value::Null));
    assert_eq!(dates_saved(Value::Null, &[1, 12], days).await, (sent(1), sent(5)));
    // Begun before, on a day nobody noted.
    let begun = entry("CURRENT", 3, unset.clone(), unset.clone());
    assert_eq!(dates_saved(begun.clone(), &[1, 4], days).await, (Value::Null, Value::Null));
    assert_eq!(dates_saved(begun, &[12], later).await, (Value::Null, sent(5)));
    assert_eq!(dates_saved(Value::Null, &[4], later).await, (Value::Null, Value::Null));
    // Set by hand, one of them only in part.
    let spring = json!({ "year": 2020, "month": 4, "day": null });
    let set = entry("CURRENT", 0, spring.clone(), sent(2));
    assert_eq!(dates_saved(set, &[1, 12], days).await, (spring.clone(), sent(2)));
    // A rewatch keeps the first watch's dates, and doesn't make any up.
    let again = entry("REPEATING", 0, spring.clone(), sent(2));
    assert_eq!(dates_saved(again, &[1, 12], days).await, (spring, sent(2)));
    let again = entry("REPEATING", 0, unset.clone(), unset);
    assert_eq!(dates_saved(again, &[1, 12], days).await, (Value::Null, Value::Null));
    // Put aside halfway through one.
    let mut aside = entry("PAUSED", 0, Value::Null, Value::Null);
    aside["repeat"] = json!(1);
    assert_eq!(dates_saved(aside, &[1, 12], days).await, (Value::Null, Value::Null));
}

/// An episode past the entry's end isn't when it was finished.
#[tokio::test]
async fn the_finish_is_the_day_of_the_entrys_own_episodes() {
    let server = MockServer::start().await;
    mount_media(&server, Some(12), "TV", Value::Null).await;
    let day = |day| Some(FuzzyDate { year: Some(2026), month: Some(12), day: Some(day) });
    let want = json!({
        "mediaId": 21, "status": "COMPLETED", "progress": 12, "completedAt": { "year": 2026, "month": 12, "day": 5 }
    });
    post().and(gql("completedAt: $completedAt", want)).respond_with(saved(99, "COMPLETED", 12, 0)).expect(1).mount(&server).await;
    client(&server).set_furthest(21, &[(12, day(5)), (13, day(9))], WatchedDays::default()).await.unwrap();
}

#[tokio::test]
async fn a_film_starts_and_finishes_the_same_day() {
    let server = MockServer::start().await;
    mount_media(&server, Some(1), "MOVIE", Value::Null).await;
    let date = json!({ "year": 2026, "month": 12, "day": 5 });
    let want = json!({ "mediaId": 21, "status": "COMPLETED", "progress": 1, "startedAt": date, "completedAt": date });
    post().and(gql("completedAt: $completedAt", want)).respond_with(saved(99, "COMPLETED", 1, 0)).expect(1).mount(&server).await;
    let day = Some(FuzzyDate { year: Some(2026), month: Some(12), day: Some(5) });
    client(&server).mark_movie_completed(21, WatchedDays { first: day, last: day, at: None }).await.unwrap();
}

/// A rating can put a title on the list as completed before the update about
/// watching it arrives.
#[tokio::test]
async fn an_entry_just_added_as_completed_gets_its_dates() {
    const DAY: i64 = 24 * 3600;
    let at = 1_800_000_000;
    let day = |day| Some(FuzzyDate { year: Some(2027), month: Some(1), day: Some(day) });
    let entry = |created: i64, repeat: u32, finished: Value| {
        json!({
            "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": 12, "repeat": repeat,
            "startedAt": null, "completedAt": finished, "createdAt": created
        })
    };
    let sent = |d| json!({ "year": 2027, "month": 1, "day": d });
    let want = |finished| {
        json!({
            "id": 99, "mediaId": 21, "status": "COMPLETED", "progress": 12, "startedAt": sent(3), "completedAt": finished
        })
    };
    for (before, want) in [
        (entry(at + 60, 0, Value::Null), Some(want(sent(5)))),
        (entry(at + 60, 0, sent(1)), Some(want(sent(1)))),
        // Completed long ago, or rewatched since.
        (entry(at - 30 * DAY, 0, Value::Null), None),
        (entry(at + 60, 1, Value::Null), None),
    ] {
        let server = MockServer::start().await;
        mount_media(&server, Some(12), "TV", before).await;
        let save = post().and(gql("completedAt: $completedAt", want.clone().unwrap_or_default()));
        save.respond_with(saved(99, "COMPLETED", 12, 0)).expect(u64::from(want.is_some())).mount(&server).await;
        let days = WatchedDays { first: day(3), last: None, at: Some(at) };
        let out = client(&server).set_furthest(21, &[(1, day(3)), (12, day(5))], days).await.unwrap();
        assert_eq!(matches!(out, SaveOutcome::Updated(_)), want.is_some());
    }
}

#[tokio::test]
async fn myanimelist_ids_lead_both_ways() {
    let server = MockServer::start().await;
    post()
        .and(gql("idMal", json!({ "id": 212888 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": { "id": 212888, "idMal": 64340 } } })))
        .mount(&server)
        .await;
    let gone = json!({ "errors": [{ "message": "Not Found.", "status": 404 }], "data": { "Media": null } });
    post().and(gql("idMal", json!({ "id": 1 }))).respond_with(ResponseTemplate::new(404).set_body_json(gone)).mount(&server).await;
    // At most 50 fit on a page.
    let many: Vec<u64> = (1..=51).collect();
    let page = |media: Value| ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": { "media": media } } }));
    post()
        .and(gql("idMal_in", json!({ "ids": many[..50] })))
        .respond_with(page(json!([{ "id": 101, "idMal": 1 }, null, { "id": 102, "idMal": null }])))
        .expect(1)
        .mount(&server)
        .await;
    post().and(gql("idMal_in", json!({ "ids": [51] }))).respond_with(page(json!([{ "id": 151, "idMal": 51 }]))).expect(1).mount(&server).await;
    let c = client(&server);
    assert_eq!(c.mal_id(212888).await.unwrap(), Some(64340));
    assert_eq!(c.mal_id(1).await.unwrap(), None);
    assert_eq!(c.by_mal_ids(&many).await.unwrap(), std::collections::HashMap::from([(1, 101), (51, 151)]));
}

/// How AniList says that its API is switched off for a while.
#[tokio::test]
async fn an_api_that_is_switched_off_is_away() {
    let off = json!({
        "errors": [{ "message": "The AniList API has been temporarily disabled due to severe stability issues.", "status": 403 }],
        "data": null
    });
    for body in [ResponseTemplate::new(403).set_body_json(off), ResponseTemplate::new(403).set_body_string("<html>blocked</html>")] {
        let server = MockServer::start().await;
        post().respond_with(body).mount(&server).await;
        let e = client(&server).viewer().await.unwrap_err();
        assert!(e.is_retryable() && e.is_away() && !e.is_unauthorized(), "{e:?}");
    }
    // One that refuses the request alone won't go through later either.
    let refused = json!({ "errors": [{ "message": "You are not allowed to do that.", "status": 403 }], "data": null });
    let server = MockServer::start().await;
    post().respond_with(ResponseTemplate::new(403).set_body_json(refused)).mount(&server).await;
    let e = client(&server).viewer().await.unwrap_err();
    assert!(!e.is_retryable() && !e.is_away(), "{e:?}");
}
