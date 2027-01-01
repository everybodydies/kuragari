//! Simkl client against wiremock. Request/response shapes follow
//! <https://api.simkl.org> (sections cited per test).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use trackers::simkl::{Catalog, Client, Grant, LookupKind, MarkResult, PinFlow, PollResult, RateResult, RatedType};
use trackers::{AppInfo, CancelHandle, Error, Ids, MediaRef};
use wiremock::matchers::{body_json, body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CLIENT_ID: &str = "test-client-id";
const TOKEN: &str = "test-access-token";

fn app() -> AppInfo {
    AppInfo::new("kuragari-test", "1.2.3")
}

/// "Headers and required parameters": client_id, app-name, app-version on
/// every URL plus a `User-Agent: name/version` header.
fn required_params(m: wiremock::MockBuilder) -> wiremock::MockBuilder {
    m.and(query_param("client_id", CLIENT_ID))
        .and(query_param("app-name", "kuragari-test"))
        .and(query_param("app-version", "1.2.3"))
        .and(header("user-agent", "kuragari-test/1.2.3"))
        .and(header("simkl-api-key", CLIENT_ID))
}

fn client(server: &MockServer) -> Client {
    Client::with_options(CLIENT_ID, Grant::legacy(TOKEN), &server.uri(), app())
}

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

// ---- Device flow (AUTH V2): "Device flow", "Tokens and refresh" ----

fn token_body(access: &str) -> serde_json::Value {
    json!({
        "access_token": access, "token_type": "Bearer", "expires_in": 604800,
        "refresh_token": "simkl_rt_1", "scope": "media:read media:write"
    })
}

fn code(expires_in: u64) -> trackers::simkl::PinCode {
    trackers::simkl::PinCode {
        device_code: "DEV".into(),
        user_code: "BDWP-HQPK".into(),
        verification_url: "https://simkl.com/pin".into(),
        verification_url_complete: "https://simkl.com/pin?user_code=BDWP-HQPK".into(),
        expires_in,
        interval: 1,
    }
}

/// A poll for `device_code`, or a renewal (`grant_type=refresh_token`).
fn token_request(contains: &str) -> wiremock::MockBuilder {
    Mock::given(method("POST"))
        .and(path("/oauth2/token"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string_contains("client_id=test-client-id"))
        .and(body_string_contains(contains))
}

fn oauth_err(status: u16, error: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "error": error, "error_description": "why" }))
}

#[tokio::test]
async fn device_start_asks_to_write_and_reads_documented_response() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/oauth2/device")))
        .and(body_string_contains("client_id=test-client-id"))
        .and(body_string_contains("scope=media%3Awrite"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "DEV", "user_code": "BDWP-HQPK",
            "verification_uri": "https://simkl.com/pin",
            "verification_uri_complete": "https://simkl.com/pin?user_code=BDWP-HQPK",
            "expires_in": 900, "interval": 5
        })))
        .expect(1)
        .mount(&server)
        .await;
    let c = PinFlow::with_options(&server.uri(), app()).start(CLIENT_ID).await.unwrap();
    assert_eq!(c, trackers::simkl::PinCode { interval: 5, ..code(900) });
    assert!(!format!("{c:?}").contains("DEV"), "{c:?}");
}

#[tokio::test]
async fn a_v1_client_id_is_refused() {
    let server = MockServer::start().await;
    Mock::given(path("/oauth2/device")).respond_with(oauth_err(401, "invalid_client")).mount(&server).await;
    let err = PinFlow::with_options(&server.uri(), app()).start(CLIENT_ID).await.unwrap_err();
    assert!(matches!(&err, Error::Unauthorized(m) if m.contains("invalid_client")), "{err:?}");
}

#[tokio::test]
async fn device_poll_states() {
    let server = MockServer::start().await;
    let flow = PinFlow::with_options(&server.uri(), app());
    for (dev, error) in [("PEND", "authorization_pending"), ("SLOW", "slow_down"), ("GONE", "expired_token")] {
        token_request(&format!("device_code={dev}")).respond_with(oauth_err(400, error)).mount(&server).await;
    }
    token_request("device_code=DONE")
        .and(body_string_contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("simkl_at_1")))
        .mount(&server)
        .await;
    assert_eq!(flow.poll(CLIENT_ID, "PEND").await.unwrap(), PollResult::Pending);
    assert_eq!(flow.poll(CLIENT_ID, "SLOW").await.unwrap(), PollResult::SlowDown);
    assert_eq!(flow.poll(CLIENT_ID, "GONE").await.unwrap(), PollResult::Expired);
    let PollResult::Authorized(g) = flow.poll(CLIENT_ID, "DONE").await.unwrap() else { panic!("not authorized") };
    assert_eq!(g.access_token, "simkl_at_1");
    assert_eq!(g.refresh_token.as_deref(), Some("simkl_rt_1"));
    assert!(!g.is_legacy() && g.expires_at.is_some());
}

#[tokio::test]
async fn device_wait_polls_until_authorized() {
    let server = MockServer::start().await;
    // Registered first, so it answers the first two polls.
    token_request("device_code=DEV")
        .respond_with(oauth_err(400, "authorization_pending"))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    token_request("device_code=DEV")
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("final")))
        .expect(1)
        .mount(&server)
        .await;
    let started = std::time::Instant::now();
    let flow = PinFlow::with_options(&server.uri(), app());
    let g = flow.wait_for_token(CLIENT_ID, &code(30), None).await.unwrap();
    assert_eq!(g.access_token, "final");
    assert!(started.elapsed() >= Duration::from_secs(2), "must wait `interval` between polls");
}

#[tokio::test]
async fn device_wait_can_be_cancelled_times_out_and_slows_down() {
    let server = MockServer::start().await;
    token_request("device_code=DEV").respond_with(oauth_err(400, "authorization_pending")).mount(&server).await;
    token_request("device_code=SLOW").respond_with(oauth_err(400, "slow_down")).expect(1).mount(&server).await;
    let flow = PinFlow::with_options(&server.uri(), app());

    let cancel = CancelHandle::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        c2.cancel();
    });
    let err = flow.wait_for_token(CLIENT_ID, &code(60), Some(&cancel)).await.unwrap_err();
    assert!(matches!(err, Error::Cancelled), "{err:?}");

    let err = flow.wait_for_token(CLIENT_ID, &code(1), None).await.unwrap_err();
    assert!(matches!(err, Error::Timeout), "{err:?}");

    // slow_down adds 5 s, which is past this code's end: no second poll.
    let slow = trackers::simkl::PinCode { device_code: "SLOW".into(), ..code(4) };
    let err = flow.wait_for_token(CLIENT_ID, &slow, None).await.unwrap_err();
    assert!(matches!(err, Error::Timeout), "{err:?}");
}

// ---- Renewing the access token ----

fn grant(access: &str, expires_in: i64) -> Grant {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    Grant {
        access_token: access.into(),
        refresh_token: Some("simkl_rt_1".into()),
        expires_at: Some((now + expires_in) as u64),
    }
}

/// `/sync/activities` answers `new` and refuses everything else.
async fn mount_activities(server: &MockServer) {
    Mock::given(path("/sync/activities"))
        .and(header("authorization", "Bearer new"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "all": "x" })))
        .mount(server)
        .await;
    Mock::given(path("/sync/activities")).respond_with(ResponseTemplate::new(401)).mount(server).await;
}

type Saved = std::sync::Arc<std::sync::Mutex<Vec<Grant>>>;

fn renewing(server: &MockServer, g: Grant) -> (Client, Saved) {
    let saved = Saved::default();
    let s = saved.clone();
    let c = Client::with_options(CLIENT_ID, g, &server.uri(), app()).on_renew(move |g| s.lock().unwrap().push(g.clone()));
    (c, saved)
}

#[tokio::test]
async fn a_token_about_to_run_out_is_renewed_first() {
    let server = MockServer::start().await;
    mount_activities(&server).await;
    token_request("grant_type=refresh_token")
        .and(body_string_contains("refresh_token=simkl_rt_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("new")))
        .expect(1)
        .mount(&server)
        .await;
    let (c, saved) = renewing(&server, grant("old", 3600));
    c.activities().await.unwrap();
    c.clone().activities().await.unwrap();
    let saved = saved.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].access_token, "new");
}

#[tokio::test]
async fn requests_refused_together_renew_once() {
    let server = MockServer::start().await;
    mount_activities(&server).await;
    token_request("grant_type=refresh_token")
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("new")))
        .expect(1)
        .mount(&server)
        .await;
    // Looks valid for days, but the server refuses it.
    let (c, _) = renewing(&server, grant("old", 5 * 24 * 3600));
    let (a, b) = tokio::join!(c.activities(), c.activities());
    a.unwrap();
    b.unwrap();
}

#[tokio::test]
async fn a_failed_renewal_signs_out_only_when_simkl_says_so() {
    for (answer, signed_out) in [
        (oauth_err(400, "invalid_grant"), true),
        (oauth_err(401, "invalid_client"), true),
        (ResponseTemplate::new(503), false),
        (ResponseTemplate::new(403).set_body_string("<html>blocked</html>"), false),
        (ResponseTemplate::new(401).set_body_string("<html>proxy login</html>"), false),
        (ResponseTemplate::new(200).set_body_string("<html>log in to wifi</html>"), false),
    ] {
        let server = MockServer::start().await;
        mount_activities(&server).await;
        token_request("grant_type=refresh_token").respond_with(answer).mount(&server).await;
        let (c, saved) = renewing(&server, grant("old", 5 * 24 * 3600));
        let err = c.activities().await.unwrap_err();
        assert_eq!(err.is_unauthorized(), signed_out, "{err:?}");
        assert_eq!(err.is_retryable(), !signed_out, "{err:?}");
        assert!(saved.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn revoke_sends_the_refresh_token_and_skips_v1() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/revoke"))
        .and(body_string_contains("token=simkl_rt_1"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    renewing(&server, grant("a", 3600)).0.revoke().await.unwrap();
    client(&server).revoke().await.unwrap();
}

#[test]
fn grants_survive_the_keychain() {
    let g = grant("a", 60);
    assert_eq!(Grant::from_secret(&g.to_secret()), Some(g));
    // Saved before AUTH V2: the bare token.
    let old = Grant::from_secret("abc123").unwrap();
    assert!(old.is_legacy());
    assert_eq!(old.to_secret(), "abc123");
    assert_eq!(Grant::from_secret("{broken"), None);
    assert_eq!(Grant::from_secret(" "), None);
}

// ---- "Get the authenticated user's settings", GET /users/settings ----

#[tokio::test]
async fn user_settings() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("GET")).and(path("/users/settings")))
        .and(header("authorization", "Bearer test-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {
                "name": "jane_doe",
                "joined_at": "2018-06-12T14:23:08.000Z",
                "gender": "female",
                "avatar": "https://simkl.in/avatars/12/12345678abcdef9/user_100.jpg",
                "bio": "Big into sci-fi shows and slice-of-life anime.",
                "loc": "Lisbon, Portugal",
                "age": "27 years"
            },
            "account": { "id": 12345, "timezone": "Europe/Lisbon", "type": "free", "anime_title_language": "en" },
            "preferences": { "hide_anime": false }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let user = client(&server).user().await.unwrap();
    assert_eq!(user.name, "jane_doe");
    assert_eq!(user.id, Some(12345));
    assert_eq!(user.account_type.as_deref(), Some("free"));
    assert!(user.avatar.is_some());
}

// ---- "Add to History", POST /sync/history ----

/// Documented success envelope (counts vary).
fn history_ok(movies: u32, shows: u32, episodes: u32) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(json!({
        "added": {
            "movies": movies, "shows": shows, "episodes": episodes,
            "statuses": [{
                "request": { "type": "movie" },
                "response": { "status": "completed", "simkl_type": "movie", "anime_type": null }
            }]
        },
        "not_found": { "movies": [], "shows": [], "episodes": [] }
    }))
}

#[tokio::test]
async fn mark_movie_watched() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        .and(header("authorization", "Bearer test-access-token"))
        .and(header("content-type", "application/json"))
        // "One movie": { "movies": [{ "ids": {...} }] } with per-item watched_at.
        .and(body_json(json!({
            "movies": [{
                "title": "Oppenheimer",
                "year": 2023,
                "ids": { "tmdb": "872585", "imdb": "tt15398776" },
                "watched_at": "2025-05-15T22:30:00Z"
            }]
        })))
        .respond_with(history_ok(1, 0, 0))
        .expect(1)
        .mount(&server)
        .await;

    let movie = MediaRef::movie(
        "Oppenheimer",
        Some(2023),
        Ids {
            tmdb: Some(872585),
            imdb: Some("tt15398776".into()),
            ..Ids::default()
        },
    );
    let r = client(&server)
        .mark_watched_at(&movie, at(1_747_348_200))
        .await
        .unwrap();
    assert_eq!(
        r,
        MarkResult::Added {
            movies: 1,
            shows: 0,
            episodes: 0
        }
    );
}

#[tokio::test]
async fn mark_episode_watched_with_series_ids() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        // "Specific episodes only" shape; TVDB-style numbering flag for anime.
        .and(body_json(json!({
            "shows": [{
                "title": "The Last of Us",
                "year": 2023,
                "ids": { "tvdb": "392256", "tmdb": "100088", "imdb": "tt3581920" },
                "use_tvdb_anime_seasons": true,
                "seasons": [{ "number": 1, "episodes": [{ "number": 3, "watched_at": "2025-05-15T22:30:00Z" }] }]
            }]
        })))
        .respond_with(history_ok(0, 1, 1))
        .expect(1)
        .mount(&server)
        .await;

    let ep = MediaRef::episode(
        "The Last of Us",
        Some(2023),
        Ids {
            tvdb: Some(392256),
            tmdb: Some(100088),
            imdb: Some("tt3581920".into()),
            ..Ids::default()
        },
        1,
        3,
    );
    let r = client(&server)
        .mark_watched_at(&ep, at(1_747_348_200))
        .await
        .unwrap();
    assert_eq!(
        r,
        MarkResult::Added {
            movies: 0,
            shows: 1,
            episodes: 1
        }
    );
}

#[tokio::test]
async fn mark_anime_episode_with_only_anilist_id_uses_episode_shorthand() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        // "Top-level episodes[] shorthand ... Useful for anime sequential numbering".
        .and(body_json(json!({
            "shows": [{
                "title": "Frieren",
                "ids": { "anilist": "154587", "mal": "52991" },
                "episodes": [{ "number": 7, "watched_at": "2025-05-15T22:30:00Z" }]
            }]
        })))
        .respond_with(history_ok(0, 0, 1))
        .expect(1)
        .mount(&server)
        .await;

    let ep = MediaRef::episode(
        "Frieren",
        None,
        Ids {
            anilist: Some(154587),
            mal: Some(52991),
            ..Ids::default()
        },
        1,
        7,
    );
    let r = client(&server)
        .mark_watched_at(&ep, at(1_747_348_200))
        .await
        .unwrap();
    assert_eq!(
        r,
        MarkResult::Added {
            movies: 0,
            shows: 0,
            episodes: 1
        }
    );
}

#[tokio::test]
async fn not_found_items_are_reported() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "added": { "movies": 0, "shows": 0, "episodes": 0, "statuses": [] },
            "not_found": {
                "movies": [],
                "shows": [{ "title": "Nope", "ids": { "tvdb": "1" } }],
                "episodes": []
            }
        })))
        .mount(&server)
        .await;
    let ep = MediaRef::episode(
        "Nope",
        None,
        Ids {
            tvdb: Some(1),
            ..Ids::default()
        },
        1,
        1,
    );
    assert_eq!(
        client(&server).mark_watched(&ep).await.unwrap(),
        MarkResult::NotFound
    );
}

#[tokio::test]
async fn mark_watched_rejects_items_without_ids() {
    let server = MockServer::start().await;
    let movie = MediaRef::movie("Untitled", None, Ids::default());
    let err = client(&server).mark_watched(&movie).await.unwrap_err();
    assert!(matches!(err, Error::InvalidInput(_)));
    assert!(!err.is_retryable());
}

// ---- "Errors and status codes" ----

#[tokio::test]
async fn error_classification() {
    let server = MockServer::start().await;
    let c = client(&server);

    Mock::given(path("/users/settings"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "user_token_failed", "code": 401 })),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/users/settings"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "17")
                .set_body_json(json!({ "error": "too_many_requests", "code": 429 })),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/users/settings"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/users/settings"))
        .respond_with(ResponseTemplate::new(412).set_body_json(json!({
            "error": "client_id_failed", "code": 412, "message": "Your client_id is wrong. Try another one"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    let e = c.user().await.unwrap_err();
    assert!(e.is_unauthorized() && !e.is_retryable(), "{e:?}");

    let e = c.user().await.unwrap_err();
    assert!(e.is_retryable(), "{e:?}");
    assert_eq!(e.retry_after(), Some(Duration::from_secs(17)));

    // The same client now waits without asking; a new one starts afresh.
    let e = c.user().await.unwrap_err();
    assert!(e.retry_after().is_some_and(|d| d <= Duration::from_secs(17)), "{e:?}");
    let c = client(&server);

    let e = c.user().await.unwrap_err();
    assert!(
        matches!(e, Error::Http { status: 503, .. }) && e.is_retryable(),
        "{e:?}"
    );

    let e = c.user().await.unwrap_err();
    assert!(
        matches!(&e, Error::Http { status: 412, message } if message.contains("client_id_failed")),
        "{e:?}"
    );
    assert!(!e.is_retryable());
}

#[tokio::test]
async fn network_errors_are_retryable() {
    // Nothing listens on this port once the listener is dropped.
    let uri = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let c = Client::with_options(CLIENT_ID, Grant::legacy(TOKEN), &uri, app());
    let e = c.user().await.unwrap_err();
    assert!(matches!(e, Error::Network(_)) && e.is_retryable(), "{e:?}");
}

#[tokio::test]
async fn mark_watched_uses_the_recorded_watch_time() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        .and(body_json(json!({
            "movies": [{
                "title": "Oppenheimer",
                "year": 2023,
                "ids": { "tmdb": "872585" },
                "watched_at": "2025-05-15T22:30:00Z"
            }]
        })))
        .respond_with(history_ok(1, 0, 0))
        .expect(1)
        .mount(&server)
        .await;
    let movie = MediaRef::movie(
        "Oppenheimer",
        Some(2023),
        Ids {
            tmdb: Some(872585),
            ..Ids::default()
        },
    )
    .with_watched_at(at(1_747_348_200));
    // Survives the queue round trip.
    let queued: MediaRef = serde_json::from_str(&serde_json::to_string(&movie).unwrap()).unwrap();
    assert_eq!(queued.watched_at, Some(1_747_348_200));
    client(&server).mark_watched(&queued).await.unwrap();
}

#[test]
fn payloads_queued_before_watched_at_still_decode() {
    let old = r#"{"kind":"movie","title":"X","ids":{"tmdb":1}}"#;
    let m: MediaRef = serde_json::from_str(old).unwrap();
    assert_eq!(m.watched_at, None);
    assert_eq!(m.watched_time(), None);
}

#[test]
fn debug_does_not_print_tokens() {
    let c = Client::new("cid", Grant::legacy("s3cr3t-token"));
    let dbg = format!("{c:?}");
    assert!(!dbg.contains("s3cr3t") && dbg.contains("redacted"), "{dbg}");
    let dbg = format!("{:?}", PollResult::Authorized(Grant::legacy("s3cr3t-token")));
    assert!(!dbg.contains("s3cr3t"), "{dbg}");
}

#[tokio::test]
async fn device_start_clamps_huge_server_values() {
    let server = MockServer::start().await;
    Mock::given(path("/oauth2/device"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "D", "user_code": "ABCD-EFGH", "expires_in": u64::MAX, "interval": u64::MAX
        })))
        .mount(&server)
        .await;
    let code = PinFlow::with_options(&server.uri(), app()).start(CLIENT_ID).await.unwrap();
    assert!(code.expires_in <= 3600 && code.interval <= 60, "{code:?}");
    assert_eq!(code.verification_url_complete, "https://simkl.com/pin");
}

// ---- Ratings: "Add Ratings", "Remove Ratings", "Get the user's rated items" ----

fn ids_tmdb_imdb() -> Ids {
    Ids { tmdb: Some(296), imdb: Some("tt0181852".into()), ..Default::default() }
}

#[tokio::test]
async fn rate_movie_sends_documented_body() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/ratings")))
        .and(header("authorization", "Bearer test-access-token"))
        .and(body_json(json!({ "movies": [{
            "title": "Terminator 3", "year": 2003, "rating": 8,
            "ids": { "tmdb": "296", "imdb": "tt0181852" }
        }] })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "added": { "movies": 1, "shows": 0, "statuses": [
                { "request": { "rating": 8, "ids": { "tmdb": "296" } }, "response": { "status": "completed" } }
            ] },
            "not_found": { "movies": [], "shows": [] }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let r = client(&server)
        .rate(LookupKind::Movie, "Terminator 3", Some(2003), &ids_tmdb_imdb(), 8)
        .await
        .unwrap();
    assert_eq!(r, RateResult::Saved { status: Some("completed".into()) });
}

#[tokio::test]
async fn rate_show_and_not_found() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/ratings")))
        .and(body_json(json!({ "shows": [{ "title": "Frieren", "rating": 10, "ids": { "tvdb": "424536" } }] })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "added": { "movies": 0, "shows": 0, "statuses": [] },
            "not_found": { "movies": [], "shows": [{ "rating": 10, "ids": { "tvdb": "424536" } }] }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let ids = Ids { tvdb: Some(424536), ..Default::default() };
    let r = client(&server).rate(LookupKind::Show, "Frieren", None, &ids, 10).await.unwrap();
    assert_eq!(r, RateResult::NotFound);
}

#[tokio::test]
async fn rate_refuses_out_of_range_and_idless() {
    let server = MockServer::start().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(201)).expect(0).mount(&server).await;
    let c = client(&server);
    for bad in [0u8, 11] {
        assert!(matches!(
            c.rate(LookupKind::Movie, "x", None, &ids_tmdb_imdb(), bad).await,
            Err(Error::InvalidInput(_))
        ));
    }
    assert!(matches!(
        c.rate(LookupKind::Movie, "x", None, &Ids::default(), 5).await,
        Err(Error::InvalidInput(_))
    ));
}

#[tokio::test]
async fn remove_rating_omits_the_value() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("POST")).and(path("/sync/ratings/remove")))
        .and(body_json(json!({ "movies": [{ "title": "Terminator 3", "ids": { "tmdb": "296", "imdb": "tt0181852" } }] })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deleted": { "movies": 1, "shows": 0 },
            "not_found": { "movies": [], "shows": [] }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let r = client(&server)
        .remove_rating(LookupKind::Movie, "Terminator 3", None, &ids_tmdb_imdb())
        .await
        .unwrap();
    assert_eq!(r, RateResult::Saved { status: None });
}

#[tokio::test]
async fn ratings_list_and_matching() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("GET")).and(path("/sync/ratings/anime/1,2,3,4,5,6,7,8,9,10")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "anime": [
                { "user_rating": 10, "status": "completed",
                  "show": { "title": "Hunter x Hunter", "year": 2011, "ids": { "simkl": 40398, "mal": "11061", "imdb": "tt2098220" } } },
                { "user_rating": null, "show": { "ids": { "simkl": 1 } } }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    required_params(Mock::given(method("GET")).and(path("/sync/ratings/movies/1,2,3,4,5,6,7,8,9,10")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let rated = c.ratings(RatedType::Anime).await.unwrap();
    assert_eq!(rated.len(), 1);
    assert_eq!(rated[0].rating, 10);
    assert!(rated[0].is(Some(40398), &Ids::default()));
    assert!(!rated[0].is(Some(5), &Ids { mal: Some(11061), ..Default::default() }), "simkl ids win");
    assert!(rated[0].is(None, &Ids { mal: Some(11061), ..Default::default() }));
    assert!(rated[0].is(None, &Ids { imdb: Some("tt2098220".into()), ..Default::default() }));
    assert!(!rated[0].is(None, &Ids { tmdb: Some(1), ..Default::default() }));
    assert!(c.ratings(RatedType::Movies).await.unwrap().is_empty());
}

// ---- A match corrected by hand: "Search by text query", "Handling anime" ----

fn only_simkl(id: u64) -> Ids {
    Ids { simkl: Some(id), ..Ids::default() }
}

#[tokio::test]
async fn corrected_match_goes_by_simkl_id_alone() {
    let server = MockServer::start().await;
    for body in [
        // "Anime-Native Integration": flat numbers, no season.
        json!({ "anime": [{ "ids": { "simkl": 439744 }, "episodes": [{ "number": 4, "watched_at": "2025-05-15T22:30:00Z" }] }] }),
        json!({ "shows": [{ "ids": { "simkl": 2090 }, "seasons": [{ "number": 2, "episodes": [{ "number": 4, "watched_at": "2025-05-15T22:30:00Z" }] }] }] }),
        json!({ "movies": [{ "ids": { "simkl": 53536 }, "watched_at": "2025-05-15T22:30:00Z" }] }),
    ] {
        required_params(Mock::given(method("POST")).and(path("/sync/history")))
            .and(body_json(body))
            .respond_with(history_ok(0, 0, 1))
            .expect(1)
            .mount(&server)
            .await;
    }
    let when = at(1_747_348_200);
    let c = client(&server);
    let anime = MediaRef { flat: true, ..MediaRef::episode("Wrong", Some(1999), only_simkl(439744), 2, 4) };
    c.mark_watched_at(&anime, when).await.unwrap();
    c.mark_watched_at(&MediaRef::episode("Wrong", None, only_simkl(2090), 2, 4), when).await.unwrap();
    c.mark_watched_at(&MediaRef::movie("Wrong", None, only_simkl(53536)), when).await.unwrap();
}

#[tokio::test]
async fn text_search_keeps_the_kind_asked_for() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("GET")).and(path("/search/all")))
        .and(query_param("q", "attack on titan"))
        .and(query_param("extended", "full"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "title": "Shingeki no Kyojin", "title_en": "Attack on Titan", "year": 2013, "endpoint_type": "anime", "type": "tv",
              "poster": "39/abc", "ep_count": 25, "ids": { "simkl_id": 39687, "slug": "x" } },
            { "title": "Attack on Titan", "year": 2015, "endpoint_type": "movies", "poster": null, "ids": { "simkl_id": 5 } },
            { "title": "AOT: Chronicle", "year": 2020, "endpoint_type": "anime", "type": "movie", "ids": { "simkl_id": 1358719 } },
            { "title": "Titans", "year": 2018, "endpoint_type": "tv", "ep_count": null, "ids": { "simkl_id": 7 } },
            { "title": "No id", "endpoint_type": "tv" }
        ])))
        .mount(&server)
        .await;
    let c = client(&server);
    let shows = c.search(LookupKind::Show, "attack on titan").await.unwrap();
    assert_eq!(shows.iter().map(|t| t.id).collect::<Vec<_>>(), [39687, 1358719, 7]);
    let first = &shows[0];
    assert_eq!((first.title.as_str(), first.catalog, first.episodes), ("Attack on Titan", Catalog::Anime, Some(25)));
    assert_eq!(first.anime_type.as_deref(), Some("tv"));
    assert!(first.poster_url().unwrap().contains("posters/39/abc_m.webp"));
    let films = c.search(LookupKind::Movie, "attack on titan").await.unwrap();
    assert_eq!(films.iter().map(|t| t.id).collect::<Vec<_>>(), [5, 1358719]);
}

#[tokio::test]
async fn finds_the_title_behind_the_ids() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("GET")).and(path("/search/id")))
        .and(query_param("tvdb", "267440"))
        .and(query_param("type", "tv"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "type": "anime", "title": "Attack on Titan", "poster": "39/abc", "year": 2013, "total_episodes": 75,
              "anime_type": "tv", "ids": { "simkl": 39687, "slug": "attack-on-titan" } }
        ])))
        .mount(&server)
        .await;
    let ids = Ids { tvdb: Some(267440), ..Ids::default() };
    let t = client(&server).title_for(LookupKind::Show, &ids).await.unwrap().unwrap();
    assert_eq!((t.id, t.catalog, t.episodes), (39687, Catalog::Anime, Some(75)));
    assert_eq!(client(&server).title_for(LookupKind::Show, &Ids::default()).await.unwrap(), None);
}

/// A season marked at once, a film and an episode of a show Simkl lacks go
/// in one request, and the answer is told apart per update.
#[tokio::test]
async fn several_updates_share_one_request() {
    let server = MockServer::start().await;
    let t = |n: u32| format!("2025-05-15T22:30:0{n}Z");
    let show = json!({ "tvdb": "77" });
    required_params(Mock::given(method("POST")).and(path("/sync/history")))
        .and(body_json(json!({
            "shows": [
                {
                    "title": "Show", "ids": show, "use_tvdb_anime_seasons": true,
                    "seasons": [
                        { "number": 1, "episodes": [{ "number": 1, "watched_at": t(0) }, { "number": 2, "watched_at": t(1) }] },
                        { "number": 2, "episodes": [{ "number": 1, "watched_at": t(2) }] }
                    ]
                },
                {
                    "title": "Nope", "ids": { "tvdb": "1" }, "use_tvdb_anime_seasons": true,
                    "seasons": [{ "number": 1, "episodes": [{ "number": 1, "watched_at": t(4) }] }]
                }
            ],
            "movies": [{ "title": "Film", "ids": { "tmdb": "5" }, "watched_at": t(3) }]
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "added": { "movies": 1, "shows": 1, "episodes": 2 },
            "not_found": {
                "movies": [],
                "shows": [{ "title": "Nope", "ids": { "tvdb": "1" }, "type": "show" }],
                "episodes": [
                    { "ids": show, "seasons": [{ "number": 1, "episodes": [{ "number": 2 }] }] },
                    { "something": "else" }
                ]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let ids = |tvdb| Ids { tvdb: Some(tvdb), ..Ids::default() };
    let film = Ids { tmdb: Some(5), ..Ids::default() };
    let media: Vec<MediaRef> = [
        MediaRef::episode("Show", None, ids(77), 1, 1),
        MediaRef::episode("Show", None, ids(77), 1, 2),
        MediaRef::episode("Show", None, ids(77), 2, 1),
        MediaRef::movie("Film", None, film),
        MediaRef::episode("Nope", None, ids(1), 1, 1),
    ]
    .into_iter()
    .zip(1_747_348_200..)
    .map(|(m, secs)| m.with_watched_at(at(secs)))
    .collect();

    let r = client(&server).mark_all_watched(&media).await.unwrap();
    assert_eq!(r.found, [true, false, true, true, false]);
    assert_eq!(r.unplaced, 1);
}

/// TMDB numbers films and shows apart: a film that isn't found says nothing
/// about a show with the same number.
#[tokio::test]
async fn a_missing_film_doesnt_take_a_show_along() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "not_found": { "movies": [{ "ids": { "tmdb": "5" } }], "shows": [], "episodes": [] }
        })))
        .mount(&server)
        .await;
    let ids = || Ids { tmdb: Some(5), ..Ids::default() };
    let media = [MediaRef::movie("Film", None, ids()), MediaRef::episode("Show", None, ids(), 1, 1)];
    let r = client(&server).mark_all_watched(&media).await.unwrap();
    assert_eq!((r.found, r.unplaced), (vec![false, true], 0));
}

/// Answers every request with `body`, announced as `length` bytes long.
async fn answers(body: &'static str, length: usize) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = socket.read(&mut [0; 4096]).await;
            let head = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {length}\r\n\r\n");
            let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
        }
    });
    url
}

#[tokio::test]
async fn an_answer_cut_off_halfway_is_worth_another_try() {
    let ask = |url: String| async move {
        let c = Client::with_options(CLIENT_ID, Grant::legacy(TOKEN), &url, app());
        c.search(LookupKind::Movie, "Dune").await.unwrap_err()
    };
    let cut_off = ask(answers("[{\"mov", 500).await).await;
    assert!(cut_off.is_retryable(), "{cut_off:?}");
    let nonsense = ask(answers("[{\"mov", 6).await).await;
    assert!(matches!(nonsense, Error::Decode(_)) && !nonsense.is_retryable(), "{nonsense:?}");
}

// ---- A title's page: "Redirect & deep-linking", `GET /movies|tv|anime/{id}` ----

fn redirect(kind: &str, tmdb: &str) -> wiremock::MockBuilder {
    required_params(Mock::given(method("GET")).and(path("/redirect")))
        .and(query_param("to", "simkl"))
        .and(query_param("type", kind))
        .and(query_param("tmdb", tmdb))
}

/// The answer is the redirect itself: following it would load simkl.com.
#[tokio::test]
async fn find_tmdb_reads_the_location_without_following_it() {
    let server = MockServer::start().await;
    redirect("tv", "85937")
        .respond_with(ResponseTemplate::new(301).insert_header("Location", "https://simkl.com/anime/831411/kimetsu-no-yaiba"))
        .expect(1)
        .mount(&server)
        .await;
    redirect("movie", "1")
        .respond_with(ResponseTemplate::new(301).insert_header("Location", "https://simkl.com/search/?q=1"))
        .mount(&server)
        .await;
    redirect("movie", "2").respond_with(ResponseTemplate::new(404)).mount(&server).await;
    redirect("movie", "3").respond_with(ResponseTemplate::new(503)).mount(&server).await;
    let c = client(&server);
    assert_eq!(c.find_tmdb(LookupKind::Show, 85937).await.unwrap(), Some((Catalog::Anime, 831411)));
    assert_eq!(c.find_tmdb(LookupKind::Movie, 1).await.unwrap(), None);
    assert_eq!(c.find_tmdb(LookupKind::Movie, 2).await.unwrap(), None);
    assert!(matches!(c.find_tmdb(LookupKind::Movie, 3).await, Err(Error::Http { status: 503, .. })));
    required_params(Mock::given(method("GET")).and(path("/redirect")))
        .and(query_param("anilist", "101922"))
        .respond_with(ResponseTemplate::new(301).insert_header("Location", "https://simkl.com/anime/831411/kimetsu-no-yaiba"))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(c.find(LookupKind::Show, "anilist", 101922).await.unwrap(), Some((Catalog::Anime, 831411)));
    let sent = server.received_requests().await.unwrap();
    assert!(sent.iter().all(|r| !r.headers.contains_key("authorization")), "a lookup needs no sign-in");
}

/// The browser gets everything `/redirect` needs in the link itself.
#[tokio::test]
async fn page_link_names_the_title_by_every_id_there_is() {
    let server = MockServer::start().await;
    let c = client(&server);
    let link = |kind, ids: Ids| c.page_link(kind, &ids).map(|l| l.replace(&server.uri(), ""));
    let app = "client_id=test-client-id&app-name=kuragari-test&app-version=1.2.3";
    let all = Ids { simkl: Some(831411), tmdb: Some(85937), tvdb: Some(348545), imdb: Some("tt9335498".into()), ..Ids::default() };
    assert_eq!(
        link(LookupKind::Show, all),
        Some(format!("/redirect?to=simkl&simkl=831411&tmdb=85937&tvdb=348545&imdb=tt9335498&type=tv&{app}"))
    );
    let film = Ids { tmdb: Some(7), imdb: Some(String::new()), ..Ids::default() };
    assert_eq!(link(LookupKind::Movie, film), Some(format!("/redirect?to=simkl&tmdb=7&type=movie&{app}")));
    assert_eq!(link(LookupKind::Movie, Ids::default()), None);
}

#[tokio::test]
async fn title_page_reads_what_the_docs_show() {
    let server = MockServer::start().await;
    required_params(Mock::given(method("GET")).and(path("/anime/831411")))
        .and(query_param("extended", "full"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "title": "Kimetsu no Yaiba", "en_title": "Demon Slayer", "year": 2019, "type": "anime", "anime_type": "tv",
            "ids": { "simkl": 831411, "tmdb": "85937", "tvdb": "348545", "imdb": "tt9335498", "anilist": "101922" },
            "poster": "11/abc", "fanart": "12/def", "first_aired": "2019-04-06T14:15:00Z", "last_aired": null,
            "status": "ended", "total_episodes": 26, "runtime": 24, "genres": ["Action", "Fantasy"], "network": "Tokyo MX",
            "season_name_year": "Spring 2019", "studios": [{ "id": 1, "name": "ufotable" }],
            "alt_titles": [{ "name": "Demon Slayer", "lang": 7 }, { "name": "鬼滅の刃", "lang": 25 }],
            "ratings": { "simkl": { "rating": 8.7, "votes": 1850 } },
            "trailers": [{ "name": "PV", "youtube": "pv", "type": "teaser" }, { "name": "T", "youtube": "real", "type": "trailer" }],
            "users_recommendations": [{ "title": "Jujutsu Kaisen", "en_title": null, "year": 2020, "poster": "11/jjk",
                "type": "anime", "anime_type": "tv", "ids": { "simkl": 1211265, "tmdb": "95479" } }],
            "relations": [{ "title": "Mugen Ressha Hen", "en_title": "Mugen Train", "year": 2021, "poster": null, "anime_type": "tv",
                "relation_type": "sequel", "ids": { "simkl": 1738291, "tmdb": "154634" } }, { "title": "No id", "ids": {} }],
            "similar": [{ "title": "Jujutsu Kaisen", "type": "anime", "ids": { "simkl": 1211265 } },
                { "title": "Dorohedoro", "type": "anime", "ids": { "simkl": 5 } }]
        })))
        .mount(&server)
        .await;
    let p = client(&server).title_page(Catalog::Anime, 831411).await.unwrap();
    assert_eq!((p.title.as_str(), p.year, p.episodes, p.runtime), ("Demon Slayer", Some(2019), Some(26), Some(24)));
    assert_eq!((p.ids.tmdb, p.ids.anilist, p.released.as_deref(), p.last_aired.as_deref()), (Some(85937), Some(101922), Some("2019-04-06T14:15:00Z"), None));
    assert_eq!((p.trailer.as_deref(), p.rating), (Some("real"), Some((8.7, 1850))));
    assert_eq!(p.other_titles, ["Kimetsu no Yaiba", "鬼滅の刃"]);
    assert_eq!(p.web_url(), "https://simkl.com/anime/831411");
    assert_eq!(p.fanart_url().as_deref(), Some("https://wsrv.nl/?url=https://simkl.in/fanart/12/def_medium.webp&q=90"));
    let relations: Vec<_> = p.relations.iter().map(|r| (r.title.as_str(), r.catalog, r.relation.as_deref())).collect();
    assert_eq!(relations, [("Mugen Train", Catalog::Anime, Some("sequel"))]);
    // Recommended and similar are one row, each title once.
    let more: Vec<_> = p.more.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(more, ["Jujutsu Kaisen", "Dorohedoro"]);
}

/// "Any field may be null or missing", and an unknown id answers `[]`.
#[tokio::test]
async fn title_page_copes_with_little_or_nothing() {
    let server = MockServer::start().await;
    let page = |p: &str, body: serde_json::Value| {
        Mock::given(method("GET")).and(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server)
    };
    page("/movies/1", json!({ "title": "Bare", "en_title": "", "year": null, "overview": "Little<br>or &lt;i&gt;nothing&lt;/i&gt;.", "ids": { "simkl_id": "1" }, "genres": null, "ratings": null })).await;
    page("/movies/2", json!([])).await;
    let c = client(&server);
    let p = c.title_page(Catalog::Movie, 1).await.unwrap();
    assert_eq!((p.title.as_str(), p.year, p.rating, p.trailer, p.overview.as_str()), ("Bare", None, None, None, "Little\nor nothing."));
    assert!(p.genres.is_empty() && p.other_titles.is_empty() && p.more.is_empty());
    assert!(matches!(c.title_page(Catalog::Movie, 2).await, Err(Error::NotFound(_))));
}
