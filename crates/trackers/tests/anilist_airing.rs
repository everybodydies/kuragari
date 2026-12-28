//! AniList airing schedule against wiremock (`Media.nextAiringEpisode`,
//! `MediaListCollection`), shapes from docs.anilist.co.

use serde_json::{Value, json};
use trackers::anilist::{Client, NextAiring, airing_entries};
use trackers::{AppInfo, Error};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn client(server: &MockServer) -> Client {
    Client::with_options("tok", &server.uri(), AppInfo::new("kuragari-test", "1.2.3"))
}

fn gql(needle: &'static str, vars: Value) -> impl Fn(&Request) -> bool + Send + Sync + 'static {
    move |req: &Request| {
        let Ok(body) = serde_json::from_slice::<Value>(&req.body) else { return false };
        body["query"].as_str().is_some_and(|q| q.contains(needle)) && body["variables"] == vars
    }
}

fn reply(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
}

#[tokio::test]
async fn next_airing_episode() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .and(gql("nextAiringEpisode", json!({ "id": 7 })))
        .respond_with(reply(json!({ "Media": { "id": 7, "nextAiringEpisode": { "episode": 8, "airingAt": 1_767_000_000 } } })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(gql("nextAiringEpisode", json!({ "id": 8 })))
        .respond_with(reply(json!({ "Media": { "id": 8, "nextAiringEpisode": null } })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(gql("nextAiringEpisode", json!({ "id": 9 })))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "data": { "Media": null }, "errors": [{ "message": "Not Found.", "status": 404 }]
        })))
        .mount(&server)
        .await;

    let c = client(&server);
    assert_eq!(c.media(7).await.unwrap().next_airing_episode, Some(NextAiring { episode: 8, airing_at: 1_767_000_000 }));
    assert_eq!(c.media(8).await.unwrap().next_airing_episode, None);
    assert!(matches!(c.media(9).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn followed_list_with_next_episodes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(gql("Viewer", json!({})))
        .respond_with(reply(json!({ "Viewer": { "id": 42, "name": "me" } })))
        .expect(1)
        .mount(&server)
        .await;
    // Show 1 has seven episodes, so the one coming up is its last.
    let entry = |id: u64, status: &str, progress: u32, next: Value| {
        json!({ "mediaId": id, "status": status, "progress": progress, "media": {
            "id": id, "episodes": (id == 1).then_some(7), "title": { "romaji": format!("Show {id}"), "english": null, "native": null, "userPreferred": format!("Show {id}") },
            "nextAiringEpisode": next } })
    };
    Mock::given(method("POST"))
        .and(gql("MediaListCollection(userId: $userId, type: ANIME, status_in: [CURRENT, PLANNING, REPEATING])", json!({ "userId": 42 })))
        .respond_with(reply(json!({ "MediaListCollection": { "lists": [
            { "entries": [
                entry(1, "CURRENT", 6, json!({ "episode": 7, "airingAt": 2_000 })),
                entry(2, "CURRENT", 3, json!(null)),
                entry(3, "CURRENT", 0, json!({ "episode": 1, "airingAt": 1_000 })),
            ] },
            // A custom list repeats entry 1 and holds others.
            { "entries": [
                entry(1, "CURRENT", 6, json!({ "episode": 7, "airingAt": 2_000 })),
                entry(4, "PLANNING", 0, json!({ "episode": 2, "airingAt": 500 })),
                entry(5, "REPEATING", 0, json!({ "episode": 2, "airingAt": 400 })),
                null,
            ] },
            null,
        ] } })))
        .mount(&server)
        .await;

    let c = client(&server);
    let followed = c.followed().await.unwrap();
    assert_eq!(followed.iter().map(|e| e.media_id).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
    // The viewer is only asked for once.
    assert_eq!(c.followed().await.unwrap(), followed);
    let got = airing_entries(&followed);
    let ids: Vec<_> = got.iter().map(|e| (e.media_id, e.watching, e.progress, e.next.episode, e.last)).collect();
    assert_eq!(ids, vec![(4, false, 0, 2, false), (3, true, 0, 1, false), (1, true, 6, 7, true)]);
    assert_eq!(got[2].title.display(), Some("Show 1"));
}

#[tokio::test]
async fn several_media_in_one_request() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(gql("media(id_in: $ids, type: ANIME)", json!({ "ids": [7, 8, 9] })))
        .respond_with(reply(json!({ "Page": { "media": [
            { "id": 8, "mediaListEntry": { "id": 1, "mediaId": 8, "status": "COMPLETED", "score": 80 } },
            { "id": 7, "mediaListEntry": null },
        ] } })))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let got = c.media_list(&[7, 8, 9]).await.unwrap();
    assert_eq!(got.iter().map(|m| m.id).collect::<Vec<_>>(), vec![8, 7]);
    assert!(got[0].media_list_entry.as_ref().unwrap().rated());
    assert!(c.media_list(&[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn nothing_is_sent_while_rate_limited() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "1"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(reply(json!({ "Media": { "id": 7 } })))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    assert!(matches!(c.media(7).await, Err(Error::RateLimited { .. })));
    // A clone waits too, and says for how long.
    let e = c.clone().media(7).await.unwrap_err();
    assert!(e.retry_after().is_some_and(|d| d <= std::time::Duration::from_secs(1)), "{e:?}");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(c.media(7).await.unwrap().id, 7);
}

#[tokio::test]
async fn the_schedule_says_which_episode_is_the_last() {
    let server = MockServer::start().await;
    let airs = |media: u64, episode: u32, total: Value| {
        json!({ "episode": episode, "airingAt": 100 * media + u64::from(episode), "mediaId": media, "media": { "episodes": total, "format": "TV" } })
    };
    Mock::given(method("POST"))
        .and(gql("userPreferred } episodes format", json!({ "ids": [1, 2, 3], "from": 0, "to": 900, "page": 1 })))
        .respond_with(reply(json!({ "Page": { "pageInfo": { "hasNextPage": false }, "airingSchedules": [
            airs(1, 12, json!(13)),
            airs(1, 13, json!(13)),
            // More than AniList counted: it may go on.
            airs(1, 14, json!(13)),
            // Nobody knows how many there will be.
            airs(2, 5, json!(null)),
            // The only one there is.
            airs(3, 1, json!(1)),
        ] } })))
        .expect(1)
        .mount(&server)
        .await;
    let got = client(&server).airing_schedule(&[1, 2, 3], 0, 900).await.unwrap();
    let last: Vec<(u64, u32)> = got.iter().filter(|e| e.last).map(|e| (e.media_id, e.episode)).collect();
    assert_eq!((got.len(), last), (5, vec![(1, 13)]));
}

#[tokio::test]
async fn how_far_the_schedule_goes() {
    let server = MockServer::start().await;
    let page = |at: Value| json!({ "airingSchedules": at });
    // 100 ids go in one request, the rest in the next.
    let ids: Vec<u64> = (1..=101).collect();
    for (ids, first, last) in [(&ids[..100], 5_000, 9_000), (&ids[100..], 2_000, 7_000)] {
        Mock::given(method("POST"))
            .and(gql("sort: TIME_DESC", json!({ "ids": ids })))
            .respond_with(reply(json!({ "first": page(json!([{ "airingAt": first }])), "last": page(json!([{ "airingAt": last }])) })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let c = client(&server);
    assert_eq!(c.airing_span(&ids).await.unwrap(), Some((2_000, 9_000)));
    // Nobody followed: nothing to ask.
    assert_eq!(c.airing_span(&[]).await.unwrap(), None);
}

#[tokio::test]
async fn a_schedule_without_times_has_no_span() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(gql("sort: TIME_DESC", json!({ "ids": [3] })))
        .respond_with(reply(json!({ "first": { "airingSchedules": [] }, "last": { "airingSchedules": null } })))
        .mount(&server)
        .await;
    assert_eq!(client(&server).airing_span(&[3]).await.unwrap(), None);
}
