//! Integration tests against a real Jellyfin server.
//!
//! Skipped unless `JELLYFIN_TEST_URL` is set. Start the dev server with
//! `scripts/dev-jellyfin.sh`, then:
//!
//! ```sh
//! JELLYFIN_TEST_URL=http://localhost:8096 cargo test --test live
//! ```
//!
//! Optional: `JELLYFIN_TEST_USER` / `JELLYFIN_TEST_PASSWORD` (default demo/demo).

use std::time::Duration;

use jellyfin::{
    Client, CollectionType, DeviceInfo, Error, ImageType, Item, ItemFilter, ItemKind, ItemsQuery,
    SortBy, SortOrder, TICKS_PER_SECOND,
};

/// The server revokes older tokens of a device id on sign-in, so every
/// test signs in with its own id (tests run in parallel).
fn device_named(name: &str) -> DeviceInfo {
    DeviceInfo {
        client: "kuragari-tests".into(),
        version: "0.1.0".into(),
        device: format!("integration test {name}"),
        device_id: format!("kuragari-it-{name}"),
    }
}

fn device() -> DeviceInfo {
    device_named("anon")
}

fn server_url() -> Option<String> {
    std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty())
}

macro_rules! require_server {
    () => {
        match server_url() {
            Some(u) => u,
            None => {
                eprintln!("JELLYFIN_TEST_URL not set; skipping");
                return;
            }
        }
    };
}

async fn sign_in(url: &str, test: &str) -> Client {
    let client = Client::new(url, device_named(test)).expect("client");
    let user = std::env::var("JELLYFIN_TEST_USER").unwrap_or_else(|_| "demo".into());
    let pw = std::env::var("JELLYFIN_TEST_PASSWORD").unwrap_or_else(|_| "demo".into());
    client.authenticate_by_name(&user, &pw).await.expect("sign in");
    client
}

/// A code approved by a signed-in user signs the other device in.
#[tokio::test]
async fn quick_connect() {
    let url = require_server!();
    let approver = sign_in(&url, "quick-approver").await;
    let client = Client::new(&url, device_named("quick-new")).expect("client");
    let quick = client.quick_connect().await.expect("code");
    assert!(quick.code.len() == 6 && quick.code.bytes().all(|b| b.is_ascii_digit()), "{}", quick.code);
    let approve = async {
        // After the first look, which finds it not approved yet.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let res = reqwest::Client::new()
            .post(format!("{url}/QuickConnect/Authorize"))
            .query(&[("code", &quick.code)])
            .header("authorization", approver.auth_header())
            .send()
            .await
            .expect("authorize");
        assert!(res.status().is_success(), "{}", res.status());
    };
    let (approved, ()) = tokio::join!(client.quick_connect_approved(&quick, Duration::from_millis(100), || true), approve);
    assert!(approved.expect("approved"));
    let session = client.authenticate_with_quick_connect(&quick).await.expect("sign in");
    assert_eq!(client.me().await.expect("me").id, session.user_id);
}

async fn find(client: &Client, kind: ItemKind, name: &str) -> Item {
    let page = client
        .items(&ItemsQuery::new().types([kind]).recursive(true).search(name).limit(5))
        .await
        .expect("items");
    page.items
        .into_iter()
        // Offline servers keep the year in movie names: "Big Test Movie (2020)".
        .find(|i| i.name.starts_with(name))
        .unwrap_or_else(|| panic!("{kind} {name:?} not found; run scripts/dev-jellyfin.sh"))
}

async fn episode(client: &Client, season: i32, number: i32) -> Item {
    let show = find(client, ItemKind::Series, "Test Show").await;
    client
        .episodes(&show.id, None)
        .await
        .expect("episodes")
        .into_iter()
        .find(|e| e.parent_index_number == Some(season) && e.index_number == Some(number))
        .unwrap_or_else(|| panic!("S{season}E{number} not found"))
}

#[tokio::test]
async fn public_info_and_discover() {
    let url = require_server!();
    let client = Client::new(&url, device()).expect("client");
    let info = client.public_info().await.expect("public info");
    assert!(info.version.is_some());
    assert!(info.startup_wizard_completed);
    let addr = url.trim_start_matches("http://").to_owned();
    let (found, info2) = Client::discover(&addr, device()).await.expect("discover");
    assert_eq!(info2.id, info.id);
    assert_eq!(found.base_url(), url.trim_end_matches('/'));
}

#[tokio::test]
async fn sign_in_me_and_errors() {
    let url = require_server!();
    let client = sign_in(&url, "sign_in_me_and_errors").await;
    let s = client.session().expect("session");
    assert!(!s.access_token.is_empty());
    assert!(!s.server_id.is_empty());
    let me = client.me().await.expect("me");
    assert_eq!(me.id, s.user_id);

    let bad = Client::new(&url, device()).expect("client");
    assert!(matches!(
        bad.authenticate_by_name("demo", "wrong").await,
        Err(Error::Unauthorized)
    ));

    // A restored session works on a fresh client; logout revokes it.
    let restored = Client::new(&url, device_named("sign_in_me_and_errors"))
        .expect("client").with_session(s.clone());
    restored.me().await.expect("restored session");
    let other = sign_in(&url, "sign_in_me_and_errors_other").await; // own device id, so logging out leaves `client` valid
    other.logout().await.expect("logout");
    assert!(other.session().is_none());
}

#[tokio::test]
async fn views() {
    let url = require_server!();
    let client = sign_in(&url, "views").await;
    let views = client.user_views().await.expect("views");
    let kinds: Vec<_> = views.iter().map(|v| v.collection_type).collect();
    assert!(kinds.contains(&Some(CollectionType::Movies)), "{views:?}");
    assert!(kinds.contains(&Some(CollectionType::TvShows)), "{views:?}");
}

#[tokio::test]
async fn items_paging_sorting_filters() {
    let url = require_server!();
    let client = sign_in(&url, "items_paging_sorting_filters").await;
    let views = client.user_views().await.expect("views");
    let movies_lib = views
        .iter()
        .find(|v| v.collection_type == Some(CollectionType::Movies))
        .expect("movies lib");
    let base = ItemsQuery::new()
        .parent(&movies_lib.id)
        .types([ItemKind::Movie])
        .recursive(true)
        .sort([SortBy::SortName], SortOrder::Ascending);
    let p1 = client.items(&base.clone().page(0, 1)).await.expect("page 1");
    let p2 = client.items(&base.clone().page(1, 1)).await.expect("page 2");
    assert_eq!(p1.total_record_count, 2);
    assert_eq!(p1.items.len(), 1);
    assert_eq!(p2.items.len(), 1);
    assert_eq!(p2.start_index, 1);
    assert!(p1.items[0].name.starts_with("Another Test Movie"));
    assert!(p2.items[0].name.starts_with("Big Test Movie"));
    assert_eq!(p2.items[0].production_year, Some(2020));

    let desc = client
        .items(&base.clone().sort([SortBy::SortName], SortOrder::Descending))
        .await
        .expect("desc");
    assert!(desc.items[0].name.starts_with("Big Test Movie"));

    let unplayed = client
        .items(&base.clone().filter(ItemFilter::IsUnplayed))
        .await
        .expect("unplayed");
    assert!(unplayed.items.iter().all(|i| !i.played()));

    let all_eps = client
        .items(&ItemsQuery::new().types([ItemKind::Episode]).recursive(true))
        .await
        .expect("episodes");
    assert_eq!(all_eps.total_record_count, 5);

    let latest = client.latest(Some(&movies_lib.id), 10).await.expect("latest");
    assert!(!latest.is_empty());
}

#[tokio::test]
async fn item_details() {
    let url = require_server!();
    let client = sign_in(&url, "item_details").await;
    let m = find(&client, ItemKind::Movie, "Big Test Movie").await;
    let d = client.item(&m.id).await.expect("item");
    assert_eq!(d.kind, ItemKind::Movie);
    assert!(d.run_time_ticks.unwrap_or(0) > 80 * TICKS_PER_SECOND);
    assert!(d.user_data.is_some());
    let src = d.media_sources.first().expect("media source");
    let audio = src
        .media_streams
        .iter()
        .filter(|s| s.kind == jellyfin::StreamKind::Audio)
        .count();
    assert_eq!(audio, 2);
    assert!(matches!(client.item("0123456789abcdef0123456789abcdef").await, Err(Error::NotFound(_)) | Err(Error::Status { .. })));
}

#[tokio::test]
async fn seasons_and_episodes() {
    let url = require_server!();
    let client = sign_in(&url, "seasons_and_episodes").await;
    let show = find(&client, ItemKind::Series, "Test Show").await;
    let seasons = client.seasons(&show.id).await.expect("seasons");
    let nums: Vec<_> = seasons.iter().filter_map(|s| s.index_number).collect();
    assert_eq!(nums, vec![1, 2]);
    let s1 = client.episodes(&show.id, Some(&seasons[0].id)).await.expect("s1");
    assert_eq!(s1.len(), 3);
    assert!(s1.iter().all(|e| e.series_id.as_deref() == Some(show.id.as_str())));
    let s2 = client.episodes(&show.id, Some(&seasons[1].id)).await.expect("s2");
    assert_eq!(s2.len(), 2);
    let all = client.episodes(&show.id, None).await.expect("all");
    assert_eq!(all.len(), 5);
}

#[tokio::test]
async fn search() {
    let url = require_server!();
    let client = sign_in(&url, "search").await;
    let r = client.search("test movie", 20).await.expect("search");
    let names: Vec<_> = r.iter().map(|i| i.name.as_str()).collect();
    assert!(names.iter().any(|n| n.starts_with("Big Test Movie")), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("Another Test Movie")), "{names:?}");
    let r = client.search("test show", 20).await.expect("search");
    assert!(r.iter().any(|i| i.kind == ItemKind::Series), "{r:?}");
    assert!(client.search("zzzz-nothing", 20).await.expect("search").is_empty());
}

#[tokio::test]
async fn playback_info_serves_bytes() {
    let url = require_server!();
    let client = sign_in(&url, "playback_info_serves_bytes").await;
    let m = find(&client, ItemKind::Movie, "Big Test Movie").await;
    let p = client.playback_info(&m.id).await.expect("playback info");
    assert!(!p.play_session_id.is_empty());
    assert!(!p.media_source_id.is_empty());
    assert_eq!(p.audio_streams().count(), 2);
    assert_eq!(p.embedded_subtitles().count(), 1);
    assert_eq!(p.external_subtitles.len(), 1, "{:?}", p.external_subtitles);

    // The URL must work without any header (as mpv opens it).
    let http = reqwest::Client::new();
    let resp = http
        .get(&p.stream_url)
        .header("Range", "bytes=0-4095")
        .send()
        .await
        .expect("stream");
    assert!(resp.status().is_success(), "{}", resp.status());
    let bytes = resp.bytes().await.expect("bytes");
    assert_eq!(bytes.len(), 4096);
    assert_eq!(&bytes[..4], &[0x1A, 0x45, 0xDF, 0xA3], "Matroska magic");

    // The stream endpoint itself lets anonymous requests through, so check
    // the token parameter on an endpoint that needs auth. Jellyfin 12
    // rejects the legacy `api_key` but accepts `ApiKey` (as does 10.10).
    let stream = url::Url::parse(&p.stream_url).expect("stream url");
    let (key, token) = stream
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("apikey") || k == "api_key")
        .expect("stream url carries the token");
    assert_eq!(key, "ApiKey");
    let me = http
        .get(format!("{url}/Users/Me"))
        .query(&[(key.as_ref(), token.as_ref())])
        .send()
        .await
        .expect("users/me");
    assert!(me.status().is_success(), "{} with {key}", me.status());

    let sub = http
        .get(&p.external_subtitles[0].url)
        .send()
        .await
        .expect("subtitle");
    assert!(sub.status().is_success());
    let text = sub.text().await.expect("text");
    assert!(text.contains("-->"), "{text}");
}

#[tokio::test]
async fn progress_reporting_and_resume() {
    let url = require_server!();
    let client = sign_in(&url, "progress_reporting_and_resume").await;
    let m = find(&client, ItemKind::Movie, "Another Test Movie").await;
    client.mark_unplayed(&m.id).await.expect("reset");

    let p = client.playback_info(&m.id).await.expect("playback info");
    client.report_start(&p.progress(0.0, false)).await.expect("start");
    client.report_progress(&p.progress(10.0, false)).await.expect("progress");
    client.report_progress(&p.progress(20.0, true)).await.expect("paused");
    client.report_stopped(&p.progress(21.0, true)).await.expect("stopped");

    // The server writes user data asynchronously; poll briefly.
    let mut pos = 0;
    for _ in 0..20 {
        let d = client.item(&m.id).await.expect("item");
        pos = d.resume_position_ticks();
        if pos > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(pos, 21 * TICKS_PER_SECOND);

    let resume = client.resume_items(10).await.expect("resume");
    let r = resume.iter().find(|i| i.id == m.id).expect("movie in resume row");
    assert!(r.user_data.as_ref().is_some_and(|u| u.played_percentage.unwrap_or(0.0) > 0.0));

    // Clean up so reruns start fresh.
    client.mark_unplayed(&m.id).await.expect("reset");
}

#[tokio::test]
async fn next_up_after_watching() {
    let url = require_server!();
    let client = sign_in(&url, "next_up_after_watching").await;
    let e1 = episode(&client, 1, 1).await;
    client.mark_played(&e1.id).await.expect("played");
    let next = client.next_up(10).await.expect("next up");
    assert!(next.iter().any(|e| e.index_number == Some(2) && e.parent_index_number == Some(1)), "{next:?}");
    let series_next = client
        .next_up_for_series(e1.series_id.as_deref().expect("series id"))
        .await
        .expect("next up for series")
        .expect("some");
    assert_eq!(series_next.index_number, Some(2));
    client.mark_unplayed(&e1.id).await.expect("unplayed");
}

#[tokio::test]
async fn mark_played_unplayed() {
    let url = require_server!();
    let client = sign_in(&url, "mark_played_unplayed").await;
    let ep = find(&client, ItemKind::Movie, "Big Test Movie").await;
    let ud = client.mark_played(&ep.id).await.expect("played");
    assert!(ud.played);
    assert!(client.item(&ep.id).await.expect("item").played());
    let ud = client.mark_unplayed(&ep.id).await.expect("unplayed");
    assert!(!ud.played);
    assert!(!client.item(&ep.id).await.expect("item").played());
    let fav = client.set_favorite(&ep.id, true).await.expect("fav");
    assert!(fav.is_favorite);
    let fav = client.set_favorite(&ep.id, false).await.expect("unfav");
    assert!(!fav.is_favorite);
}

#[tokio::test]
async fn image_url_serves_image() {
    let url = require_server!();
    let client = sign_in(&url, "image_url_serves_image").await;
    let m = find(&client, ItemKind::Movie, "Big Test Movie").await;
    let (id, tag) = m.poster().expect("movie has a primary image (extracted frame)");
    let img = client.image_url(id, ImageType::Primary, Some(200), Some(tag));
    let bytes = client.get_bytes(&img).await.expect("image bytes");
    assert!(bytes.len() > 100);
    // JPEG, PNG or WebP magic.
    assert!(
        bytes.starts_with(&[0xFF, 0xD8]) || bytes.starts_with(&[0x89, b'P']) || bytes.starts_with(b"RIFF"),
        "not an image"
    );
}
