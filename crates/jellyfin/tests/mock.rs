//! Request-shape tests against a wiremock server.

use std::time::Duration;

use jellyfin::{
    Client, DeviceInfo, Error, ExtraKind, ImageType, ItemFilter, ItemKind, ItemsQuery, PlayMethod, Session,
    SortBy, SortOrder,
};
use serde_json::json;
use wiremock::matchers::{any, body_json, body_partial_json, header_regex, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn device() -> DeviceInfo {
    DeviceInfo {
        client: "Kuragari".into(),
        version: "0.1.0".into(),
        device: "test box".into(),
        device_id: "dev-123".into(),
    }
}

fn session() -> Session {
    Session {
        access_token: "tok".into(),
        user_id: "u1".into(),
        user_name: "demo".into(),
        server_id: "s1".into(),
    }
}

async fn signed_in() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::new(&server.uri(), device())
        .expect("client")
        .with_session(session());
    (server, client)
}

const AUTH_RE: &str = r#"^MediaBrowser Client="Kuragari", Device="test box", DeviceId="dev-123", Version="0.1.0", Token="tok"$"#;

#[tokio::test]
async fn public_info_and_discover() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/System/Info/Public"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ServerName": "dev", "Version": "10.10.0", "Id": "abc", "StartupWizardCompleted": true
        })))
        .mount(&server)
        .await;
    // No scheme: https fails (plain-text server), http works.
    let addr = server.uri().trim_start_matches("http://").to_owned();
    let (client, info) = Client::discover(&addr, device()).await.expect("discover");
    assert_eq!(info.server_name.as_deref(), Some("dev"));
    assert!(info.startup_wizard_completed);
    assert_eq!(client.base_url(), server.uri());
}

fn redirect(status: u16, to: String) -> ResponseTemplate {
    ResponseTemplate::new(status).insert_header("location", to)
}

async fn answers_like_jellyfin(server: &MockServer, base: &str) {
    Mock::given(path(format!("{base}/System/Info/Public")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Version": "10.10.0", "Id": "abc"})))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{base}/Users/AuthenticateByName")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"AccessToken": "tok", "User": {"Id": "u1"}})))
        .mount(server)
        .await;
}

/// Signing in goes straight to where the server redirects to.
#[tokio::test]
async fn discover_follows_a_redirect_to_a_base_path() {
    let server = MockServer::start().await;
    answers_like_jellyfin(&server, "/jellyfin").await;
    Mock::given(path("/System/Info/Public"))
        .respond_with(redirect(302, "/jellyfin/System/Info/Public".into()))
        .mount(&server)
        .await;
    let (client, _) = Client::discover(&server.uri(), device()).await.expect("discover");
    assert_eq!(client.base_url(), format!("{}/jellyfin", server.uri()));
    assert_eq!(client.authenticate_by_name("a", "secret").await.expect("sign in").user_id, "u1");
}

#[tokio::test]
async fn discover_names_the_other_server_it_is_sent_to() {
    let (server, other) = (MockServer::start().await, MockServer::start().await);
    answers_like_jellyfin(&other, "").await;
    Mock::given(path("/System/Info/Public"))
        .respond_with(redirect(301, format!("{}/System/Info/Public", other.uri())))
        .mount(&server)
        .await;
    let Err(err) = Client::discover(&server.uri(), device()).await else { panic!("discover should fail") };
    assert!(matches!(&err, Error::Redirected(to) if *to == other.uri()), "{err:?}");
}

#[tokio::test]
async fn a_sign_in_is_not_sent_on_to_another_server() {
    for status in [301, 302, 307, 308] {
        let (server, other) = (MockServer::start().await, MockServer::start().await);
        answers_like_jellyfin(&other, "").await;
        // First within the server, then away from it.
        Mock::given(path("/Users/AuthenticateByName"))
            .respond_with(redirect(308, "/moved".into()))
            .mount(&server)
            .await;
        Mock::given(path("/moved"))
            .respond_with(redirect(status, format!("{}/Users/AuthenticateByName", other.uri())))
            .mount(&server)
            .await;
        let client = Client::new(&server.uri(), device()).expect("client");
        let err = client.authenticate_by_name("a", "secret").await.expect_err("refused");
        assert!(matches!(&err, Error::Redirected(to) if *to == other.uri()), "{status}: {err:?}");
        assert!(client.session().is_none());
        assert!(other.received_requests().await.expect("recorded").is_empty(), "{status}");
    }
}

/// The path may change on the same server, with the password kept (308).
#[tokio::test]
async fn a_sign_in_follows_a_redirect_on_the_same_server() {
    let server = MockServer::start().await;
    answers_like_jellyfin(&server, "/jellyfin").await;
    Mock::given(path("/Users/AuthenticateByName"))
        .respond_with(redirect(308, "/jellyfin/Users/AuthenticateByName".into()))
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), device()).expect("client");
    assert_eq!(client.authenticate_by_name("a", "secret").await.expect("sign in").user_id, "u1");
}

#[tokio::test]
async fn public_info_rejects_non_jellyfin() {
    let server = MockServer::start().await;
    Mock::given(path("/System/Info/Public"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), device()).expect("client");
    assert!(matches!(client.public_info().await, Err(Error::NotJellyfin(_))));
}

#[tokio::test]
async fn discover_tells_not_jellyfin_from_unreachable() {
    // Something answers, but isn't Jellyfin.
    let server = MockServer::start().await;
    Mock::given(path("/System/Info/Public"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let addr = server.uri().trim_start_matches("http://").to_owned();
    assert!(matches!(Client::discover(&addr, device()).await, Err(Error::NotJellyfin(_))));

    // Nothing listens there: a network error, not "not Jellyfin".
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr")
    };
    let Err(err) = Client::discover(&format!("http://{closed}"), device()).await else {
        panic!("discover should fail");
    };
    assert!(matches!(err, Error::Http(_)), "{err:?}");
}

#[tokio::test]
async fn https_to_plain_http_is_tls_but_not_certificate() {
    // https:// typed for a server that only speaks plain http: the handshake
    // fails, but nothing is wrong with a certificate.
    let server = MockServer::start().await;
    let https = server.uri().replacen("http://", "https://", 1);
    let Err(err) = Client::discover(&https, device()).await else {
        panic!("discover should fail");
    };
    assert!(err.is_tls(), "{err:?}");
    assert!(!err.is_certificate(), "{err:?}");
}

#[tokio::test]
async fn authenticate_sends_header_and_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .and(header_regex(
            "authorization",
            r#"^MediaBrowser Client="Kuragari", Device="test box", DeviceId="dev-123", Version="0.1.0"$"#,
        ))
        .and(body_partial_json(json!({"Username": "demo", "Pw": "pw"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AccessToken": "tok", "ServerId": "s1",
            "User": {"Id": "u1", "Name": "demo", "ServerId": "s1"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), device()).expect("client");
    let s = client.authenticate_by_name("demo", "pw").await.expect("auth");
    assert_eq!(s, session());
    assert_eq!(client.session(), Some(session()));
    assert!(client.auth_header().ends_with(r#"Token="tok""#));
}

#[tokio::test]
async fn wrong_password_is_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(path("/Users/AuthenticateByName"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Error processing request."))
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), device()).expect("client");
    assert!(matches!(
        client.authenticate_by_name("demo", "bad").await,
        Err(Error::Unauthorized)
    ));
    assert!(client.session().is_none());
}

// Quick Connect answers as in Jellyfin's QuickConnectController.
const OFTEN: std::time::Duration = std::time::Duration::from_millis(1);

async fn starts_quick_connect(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/QuickConnect/Initiate"))
        .and(header_regex("authorization", r#"^MediaBrowser Client="[^"]+", Device="[^"]+", DeviceId="[^"]+", Version="[^"]+"$"#))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Authenticated": false, "Secret": "s3cret", "Code": "482913", "DeviceId": "dev"
        })))
        .mount(server)
        .await;
}

fn quick_connect_state() -> wiremock::MockBuilder {
    Mock::given(method("GET")).and(path("/QuickConnect/Connect")).and(query_param("secret", "s3cret"))
}

#[tokio::test]
async fn quick_connect_signs_in_once_approved() {
    let server = MockServer::start().await;
    starts_quick_connect(&server).await;
    // Not yet, then a hiccup, then approved.
    let waiting = json!({"Authenticated": false, "Secret": "s3cret", "Code": "482913"});
    quick_connect_state()
        .respond_with(ResponseTemplate::new(200).set_body_json(waiting))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    quick_connect_state().respond_with(ResponseTemplate::new(503)).up_to_n_times(1).mount(&server).await;
    quick_connect_state()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Authenticated": true})))
        .expect(1)
        .mount(&server)
        .await;
    // A hiccup here doesn't cost the approval.
    Mock::given(path("/Users/AuthenticateWithQuickConnect"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateWithQuickConnect"))
        .and(body_json(json!({"Secret": "s3cret"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AccessToken": "tok", "ServerId": "srv", "User": {"Id": "u1", "Name": "demo"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::new(&server.uri(), device()).expect("client");
    let quick = client.quick_connect().await.expect("code");
    assert_eq!(quick.code, "482913");
    assert!(client.quick_connect_approved(&quick, OFTEN, || true).await.expect("approved"));
    let s = client.authenticate_with_quick_connect(&quick).await.expect("sign in");
    assert_eq!((s.user_name.as_str(), s.access_token.as_str()), ("demo", "tok"));
    assert_eq!(client.session(), Some(s));
}

#[tokio::test]
async fn quick_connect_says_when_it_is_off_or_the_code_is_gone() {
    let server = MockServer::start().await;
    starts_quick_connect(&server).await;
    let client = Client::new(&server.uri(), device()).expect("client");
    let quick = client.quick_connect().await.expect("code");
    for (status, off) in [(404, false), (401, true)] {
        server.reset().await;
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(status)).mount(&server).await;
        for err in [
            client.quick_connect_approved(&quick, OFTEN, || true).await.expect_err("refused"),
            client.authenticate_with_quick_connect(&quick).await.expect_err("refused"),
        ] {
            let expected = if off { matches!(err, Error::QuickConnectOff) } else { matches!(err, Error::QuickConnectExpired) };
            assert!(expected, "{status}: {err:?}");
        }
        // No code to expire yet, so never "expired".
        assert!(matches!(client.quick_connect().await, Err(Error::QuickConnectOff)), "{status}");
    }
    assert!(client.session().is_none());
}

/// Cancel: the server isn't asked again.
#[tokio::test]
async fn quick_connect_stops_when_no_longer_wanted() {
    let server = MockServer::start().await;
    starts_quick_connect(&server).await;
    quick_connect_state()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Authenticated": false})))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), device()).expect("client");
    let quick = client.quick_connect().await.expect("code");
    let asked = std::cell::Cell::new(0);
    let wanted = || asked.replace(asked.get() + 1) == 0;
    assert!(!client.quick_connect_approved(&quick, OFTEN, wanted).await.expect("stopped"));
}

/// The secret signs in, so it stays with the server like a password.
#[tokio::test]
async fn quick_connect_is_not_sent_on_to_another_server() {
    let (server, other) = (MockServer::start().await, MockServer::start().await);
    starts_quick_connect(&server).await;
    let client = Client::new(&server.uri(), device()).expect("client");
    let quick = client.quick_connect().await.expect("code");
    server.reset().await;
    for p in ["/QuickConnect/Initiate", "/QuickConnect/Connect", "/Users/AuthenticateWithQuickConnect"] {
        Mock::given(path(p)).respond_with(redirect(307, format!("{}/jf{p}?secret=s3cret", other.uri()))).mount(&server).await;
    }
    let sent_on = |e: Error| match e {
        Error::Redirected(to) => assert_eq!(to, format!("{}/jf", other.uri())),
        e => panic!("{e:?}"),
    };
    sent_on(client.quick_connect().await.err().expect("refused"));
    sent_on(client.quick_connect_approved(&quick, OFTEN, || true).await.expect_err("refused"));
    sent_on(client.authenticate_with_quick_connect(&quick).await.expect_err("refused"));
    assert!(other.received_requests().await.expect("recorded").is_empty());
}

#[tokio::test]
async fn not_signed_in() {
    let client = Client::new("http://127.0.0.1:1", device()).expect("client");
    assert!(matches!(client.user_views().await, Err(Error::NotSignedIn)));
}

#[tokio::test]
async fn items_query_shape() {
    let (server, client) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(header_regex("authorization", AUTH_RE))
        .and(query_param("userId", "u1"))
        .and(query_param("parentId", "lib"))
        .and(query_param("includeItemTypes", "Movie"))
        .and(query_param("recursive", "true"))
        .and(query_param("sortBy", "SortName"))
        .and(query_param("sortOrder", "Ascending"))
        .and(query_param("filters", "IsUnplayed"))
        .and(query_param("startIndex", "20"))
        .and(query_param("limit", "10"))
        .and(query_param("enableUserData", "true"))
        .and(query_param("imageTypeLimit", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [
                {"Id": "m1", "Name": "A", "Type": "Movie", "ProductionYear": 2020,
                 "ProviderIds": {"Tmdb": "42"}, "UserData": {"Played": false, "PlaybackPositionTicks": 0}},
                {"Id": "x", "Name": "B", "Type": "BrandNewType"}
            ],
            "TotalRecordCount": 31, "StartIndex": 20
        })))
        .expect(1)
        .mount(&server)
        .await;
    let page = client
        .items(
            &ItemsQuery::new()
                .parent("lib")
                .types([ItemKind::Movie])
                .recursive(true)
                .sort([SortBy::SortName], SortOrder::Ascending)
                .filter(ItemFilter::IsUnplayed)
                .page(20, 10),
        )
        .await
        .expect("items");
    assert_eq!(page.total_record_count, 31);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].provider_id("tmdb"), Some("42"));
    assert_eq!(page.items[1].kind, ItemKind::Unknown);
}

#[tokio::test]
async fn what_a_show_left_part_way_and_how_many_files_it_has() {
    let (server, client) = signed_in().await;
    // As Jellyfin 12.4 answers: the version that was left, not the episode.
    Mock::given(path("/UserItems/Resume"))
        .and(query_param("userId", "u1"))
        .and(query_param("parentId", "show"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [
            {"Id": "e1b", "UserData": {"PlaybackPositionTicks": 500000000, "ItemId": "e1b"}}
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/Shows/NextUp"))
        .and(query_param("seriesId", "show"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "e2b", "MediaSourceCount": 2}]})))
        .expect(1)
        .mount(&server)
        .await;
    let left = client.resume_items_in("show").await.expect("resume");
    assert_eq!((left[0].id.as_str(), left[0].resume_position_ticks()), ("e1b", 500_000_000));
    let next = client.next_up_for_series("show").await.expect("nextup").expect("an episode");
    assert_eq!(next.media_source_count, Some(2));
    let asked = server.received_requests().await.expect("requests");
    let next_up = asked.iter().find(|r| r.url.path() == "/Shows/NextUp").expect("nextup");
    assert!(next_up.url.query().is_some_and(|q| q.contains("MediaSourceCount")), "only sent when asked for");
}

#[tokio::test]
async fn home_rows_endpoints() {
    let (server, client) = signed_in().await;
    Mock::given(path("/UserItems/Resume"))
        .and(query_param("userId", "u1"))
        .and(query_param("limit", "12"))
        .and(query_param("mediaTypes", "Video"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "r"}]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/Shows/NextUp"))
        .and(query_param("userId", "u1"))
        .and(query_param("limit", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "n"}]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/Items/Latest"))
        .and(query_param("userId", "u1"))
        .and(query_param("parentId", "lib"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"Id": "l"}])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/UserViews"))
        .and(query_param("userId", "u1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{"Id": "v", "Name": "Movies", "CollectionType": "movies", "Type": "CollectionFolder"}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(client.resume_items(12).await.expect("resume")[0].id, "r");
    assert_eq!(client.next_up(5).await.expect("nextup")[0].id, "n");
    assert_eq!(client.latest(Some("lib"), 16).await.expect("latest")[0].id, "l");
    let views = client.user_views().await.expect("views");
    assert_eq!(views[0].collection_type, Some(jellyfin::CollectionType::Movies));
}

#[tokio::test]
async fn shows_endpoints() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Shows/ser/Seasons"))
        .and(query_param("userId", "u1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "s1", "Type": "Season", "IndexNumber": 1}]})))
        .mount(&server)
        .await;
    Mock::given(path("/Shows/ser/Episodes"))
        .and(query_param("seasonId", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "e1", "Type": "Episode", "IndexNumber": 1, "ParentIndexNumber": 1}]})))
        .mount(&server)
        .await;
    Mock::given(path("/Items"))
        .and(query_param("searchTerm", "big test"))
        .and(query_param("includeItemTypes", "Movie,Series"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "m"}, {"Id": "ser"}], "TotalRecordCount": 2})))
        .mount(&server)
        .await;
    // Named "Big Test S01E01" and so on: they match as well as the series does.
    Mock::given(path("/Items"))
        .and(query_param("searchTerm", "big test"))
        .and(query_param("includeItemTypes", "Episode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Items": [{"Id": "e1"}, {"Id": "e2"}], "TotalRecordCount": 2})))
        .mount(&server)
        .await;
    assert_eq!(client.seasons("ser").await.expect("seasons")[0].index_number, Some(1));
    let eps = client.episodes("ser", Some("s1")).await.expect("episodes");
    assert_eq!(eps[0].parent_index_number, Some(1));
    let found = client.search("big test", 2).await.expect("search");
    let found: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(found, ["m", "ser", "e1", "e2"], "episodes don't push their series out");
}

#[tokio::test]
async fn trailers_and_extras_are_bare_lists() {
    let (server, client) = signed_in().await;
    let extra = json!([{"Id": "x", "Type": "Video", "ExtraType": "DeletedScene"}, {"Id": "y", "Type": "Video", "ExtraType": "SomethingNew"}]);
    for (at, body) in [("/Items/m/SpecialFeatures", extra), ("/Items/m/LocalTrailers", json!([{"Id": "t", "Type": "Trailer", "ExtraType": "Trailer"}]))] {
        Mock::given(method("GET"))
            .and(path(at))
            .and(query_param("userId", "u1"))
            .and(header_regex("authorization", AUTH_RE))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    Mock::given(path("/Items/m"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "m", "Type": "Movie", "LocalTrailerCount": 1, "SpecialFeatureCount": 2,
            "RemoteTrailers": [{"Url": "https://youtu.be/a"}, {"Url": null, "Name": "Trailer"}]
        })))
        .mount(&server)
        .await;
    let extras = client.special_features("m").await.expect("extras");
    assert_eq!(extras[0].extra_type, Some(ExtraKind::DeletedScene));
    assert_eq!(extras[1].id, "y", "a kind this version doesn't know");
    assert_eq!(client.local_trailers("m").await.expect("trailers")[0].id, "t");
    let film = client.item("m").await.expect("film");
    assert_eq!((film.local_trailer_count, film.special_feature_count), (Some(1), Some(2)));
    assert_eq!(film.remote_trailers.len(), 2);
}

#[tokio::test]
async fn playback_info_builds_urls() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .and(header_regex("authorization", AUTH_RE))
        .and(body_partial_json(json!({
            "UserId": "u1",
            "EnableDirectPlay": true,
            "DeviceProfile": {"DirectPlayProfiles": [{"Type": "Video"}, {"Type": "Audio"}]}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps1",
            "MediaSources": [{
                "Id": "ms1", "Container": "mkv", "SupportsDirectPlay": true, "SupportsDirectStream": true,
                "ETag": "e1", "DefaultAudioStreamIndex": 2,
                "MediaStreams": [
                    {"Index": 0, "Type": "Subtitle", "IsExternal": true, "Codec": "subrip", "Language": "eng",
                     "DisplayTitle": "English - SUBRIP - External", "DeliveryMethod": "External",
                     "DeliveryUrl": "/Videos/it1/ms1/Subtitles/0/0/Stream.srt?ApiKey=tok"},
                    {"Index": 1, "Type": "Video", "Codec": "h264"},
                    {"Index": 2, "Type": "Audio", "Codec": "aac", "IsDefault": true},
                    {"Index": 3, "Type": "Audio", "Codec": "aac"},
                    {"Index": 4, "Type": "Subtitle", "Codec": "subrip"}
                ]
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let p = client.playback_info("it1").await.expect("playback");
    assert_eq!(p.play_session_id, "ps1");
    assert_eq!(p.media_source_id, "ms1");
    assert_eq!(p.play_method, PlayMethod::DirectPlay);
    let u = url::Url::parse(&p.stream_url).expect("url");
    assert_eq!(u.path(), "/Videos/it1/stream");
    let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
    assert_eq!(q.get("static").map(String::as_str), Some("true"));
    assert_eq!(q.get("mediaSourceId").map(String::as_str), Some("ms1"));
    assert_eq!(q.get("ApiKey").map(String::as_str), Some("tok"));
    // Jellyfin 12 rejects the legacy `api_key` parameter.
    assert!(!q.contains_key("api_key"));
    assert_eq!(q.get("playSessionId").map(String::as_str), Some("ps1"));
    assert_eq!(p.external_subtitles.len(), 1);
    assert_eq!(
        p.external_subtitles[0].url,
        format!("{}/Videos/it1/ms1/Subtitles/0/0/Stream.srt?ApiKey=tok", server.uri())
    );
    assert_eq!(p.audio_streams().count(), 2);
    assert_eq!(p.embedded_subtitles().count(), 1);
}

/// A converted download comes without the subtitles inside the video, so
/// the server is asked for them as files.
#[tokio::test]
async fn embedded_subtitles_as_files() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaSources": [{
                "Id": "ms1", "SupportsDirectPlay": true,
                "MediaStreams": [
                    {"Index": 0, "Type": "Video", "Codec": "h264"},
                    {"Index": 1, "Type": "Audio", "Codec": "aac"},
                    {"Index": 2, "Type": "Subtitle", "Codec": "mov_text", "Language": "jpn", "IsDefault": true,
                     "DeliveryMethod": "External", "DeliveryUrl": "/Videos/it1/ms1/Subtitles/2/0/Stream.srt?ApiKey=tok"},
                    // One the server can't take out.
                    {"Index": 3, "Type": "Subtitle", "Codec": "dvdsub", "DeliveryMethod": "Encode"},
                    {"Index": 4, "Type": "Subtitle", "Codec": "ass", "IsExternal": true,
                     "DeliveryUrl": "/Videos/it1/ms1/Subtitles/4/0/Stream.ass"}
                ]
            }]
        })))
        .expect(2)
        .mount(&server)
        .await;
    let opts = jellyfin::PlaybackOptions { embedded_subtitles_as_files: true, ..Default::default() };
    let p = client.playback_info_with("it1", &opts).await.expect("playback");
    let subs: Vec<_> = p.external_subtitles.iter().map(|s| (s.index, s.codec.as_deref(), s.inside_video)).collect();
    assert_eq!(subs, [(2, Some("srt"), true), (4, Some("ass"), false)]);
    let sent = &server.received_requests().await.expect("requests")[0];
    let body: serde_json::Value = serde_json::from_slice(&sent.body).expect("json");
    let profiles = body["DeviceProfile"]["SubtitleProfiles"].as_array().expect("profiles");
    assert!(profiles.iter().all(|p| p["Method"] == "External"));
    assert_eq!(body["SubtitleStreamIndex"], -1);

    // Playing the video leaves them inside it.
    let p = client.playback_info("it1").await.expect("playback");
    assert_eq!(p.external_subtitles.iter().map(|s| s.index).collect::<Vec<_>>(), [4]);
}

/// mpv gets only web addresses for subtitles, whatever the server says.
#[tokio::test]
async fn subtitles_with_other_addresses_are_left_out() {
    let (server, client) = signed_in().await;
    let sub = |index: i32, url: &str, external: bool| {
        json!({"Index": index, "Type": "Subtitle", "IsExternal": true, "IsExternalUrl": external, "DeliveryUrl": url})
    };
    Mock::given(path("/Items/it1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaSources": [{
                "Id": "ms1", "SupportsDirectPlay": true,
                "MediaStreams": [
                    sub(0, "https://subs.example/a.srt", true),
                    sub(1, "HTTP://subs.example/b.srt", true),
                    sub(2, "file:///home/me/notes.txt", true),
                    sub(3, "/home/me/notes.txt", true),
                    sub(4, "other:thing", true),
                    sub(5, " https://subs.example/c.srt", true),
                    sub(6, "é", true),
                    sub(7, "file:///home/me/notes.txt", false)
                ]
            }]
        })))
        .mount(&server)
        .await;
    let p = client.playback_info("it1").await.expect("playback");
    let urls: Vec<_> = p.external_subtitles.iter().map(|s| (s.index, s.url.as_str())).collect();
    let on_server = format!("{}/file:///home/me/notes.txt", server.uri());
    assert_eq!(
        urls,
        [(0, "https://subs.example/a.srt"), (1, "HTTP://subs.example/b.srt"), (7, on_server.as_str())]
    );
}

/// Saved downloads keep the media source; the addresses in it carry the
/// access token and must not be saved with it.
#[test]
fn addresses_with_a_token_are_not_written_out() {
    let source: jellyfin::MediaSource = serde_json::from_value(json!({
        "Id": "ms1", "TranscodingUrl": "/videos/it1/master.m3u8?ApiKey=tok",
        "MediaStreams": [{"Index": 0, "Type": "Subtitle", "DeliveryUrl": "/Videos/it1/Stream.srt?ApiKey=tok"}]
    }))
    .expect("source");
    assert!(source.transcoding_url.is_some() && source.media_streams[0].delivery_url.is_some());
    let saved = serde_json::to_string(&source).expect("json");
    assert!(saved.contains("ms1") && !saved.contains("tok"), "{saved}");
    let back: jellyfin::MediaSource = serde_json::from_str(&saved).expect("read back");
    assert_eq!(back.media_streams.len(), 1);
}

#[tokio::test]
async fn playback_reports() {
    let (server, client) = signed_in().await;
    let expected = json!({
        "ItemId": "it1", "MediaSourceId": "ms1", "PlaySessionId": "ps1", "PositionTicks": 125_000_000
    });
    Mock::given(method("POST"))
        .and(path("/Sessions/Playing"))
        .and(body_partial_json(json!({"ItemId": "it1", "PositionTicks": 0, "IsPaused": false})))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Sessions/Playing/Progress"))
        .and(body_partial_json(expected.clone()))
        .and(body_partial_json(json!({"IsPaused": true})))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Sessions/Playing/Stopped"))
        .and(body_partial_json(expected))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let mut p = jellyfin::PlaybackProgress {
        item_id: "it1".into(),
        media_source_id: "ms1".into(),
        play_session_id: "ps1".into(),
        position_ticks: 0,
        is_paused: false,
        audio_stream_index: None,
        subtitle_stream_index: None,
        play_method: PlayMethod::DirectPlay,
    };
    client.report_start(&p).await.expect("start");
    p.position_ticks = jellyfin::secs_to_ticks(12.5);
    p.is_paused = true;
    client.report_progress(&p).await.expect("progress");
    client.report_stopped(&p).await.expect("stopped");
}

#[tokio::test]
async fn played_and_favorite() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/UserPlayedItems/it1"))
        .and(query_param("userId", "u1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Played": true, "PlayCount": 1})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/UserPlayedItems/it1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Played": false})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/UserFavoriteItems/it1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"IsFavorite": true})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/UserFavoriteItems/it1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"IsFavorite": false})))
        .expect(1)
        .mount(&server)
        .await;
    assert!(client.mark_played("it1").await.expect("played").played);
    assert!(!client.mark_unplayed("it1").await.expect("unplayed").played);
    assert!(client.set_favorite("it1", true).await.expect("fav").is_favorite);
    assert!(!client.set_favorite("it1", false).await.expect("unfav").is_favorite);
}

#[tokio::test]
async fn images_and_bytes() {
    let (server, client) = signed_in().await;
    let url = client.image_url("it1", ImageType::Primary, Some(300), Some("t9"));
    assert_eq!(
        url,
        format!("{}/Items/it1/Images/Primary?maxWidth=300&tag=t9&quality=90", server.uri())
    );
    Mock::given(path("/Items/it1/Images/Primary"))
        .and(header_regex("authorization", AUTH_RE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1u8, 2, 3]))
        .mount(&server)
        .await;
    assert_eq!(client.get_bytes(&url).await.expect("bytes"), vec![1, 2, 3]);
    Mock::given(path("/missing"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    assert!(matches!(client.get_bytes("/missing").await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn logout_clears_session() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Sessions/Logout"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let clone = client.clone();
    client.logout().await.expect("logout");
    assert!(clone.session().is_none(), "clones share the session");
}

#[tokio::test]
async fn bad_json_is_decode_error() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items/it1"))
        .respond_with(|_: &Request| ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&server)
        .await;
    assert!(matches!(client.item("it1").await, Err(Error::Decode { .. })));
}

/// The websocket handshake authenticates with the `Authorization` header
/// only; the token is not repeated in the URL (where it would end up in
/// proxy and server access logs).
#[tokio::test]
async fn socket_handshake_uses_header_not_query_token() {
    let (server, client) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/socket"))
        .and(query_param("deviceId", "dev-123"))
        .and(header_regex("authorization", AUTH_RE))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    let res = client.connect_socket().await;
    assert!(matches!(res, Err(Error::Unauthorized)), "expected 401 from the mock");
    let reqs = server.received_requests().await.expect("recorded");
    assert!(reqs
        .iter()
        .all(|r| !r.url.query_pairs().any(|(k, _)| k.eq_ignore_ascii_case("api_key") || k.eq_ignore_ascii_case("apikey"))));
}

/// The access token goes only to the server itself, never to another host
/// (an external subtitle URL can point anywhere).
#[tokio::test]
async fn get_bytes_sends_auth_only_to_the_server() {
    let (server, client) = signed_in().await;
    let other = MockServer::start().await;
    Mock::given(path("/subs.srt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"1".to_vec()))
        .mount(&other)
        .await;
    Mock::given(path("/Items/it1/Images/Primary"))
        .and(header_regex("authorization", AUTH_RE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"2".to_vec()))
        .mount(&server)
        .await;
    assert_eq!(client.get_bytes(&format!("{}/subs.srt", other.uri())).await.expect("other host"), b"1");
    let reqs = other.received_requests().await.expect("recorded");
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].headers.get("authorization").is_none(), "token leaked to another host");
    let own = format!("{}/Items/it1/Images/Primary", server.uri());
    assert_eq!(client.get_bytes(&own).await.expect("same origin"), b"2");

    // With a base path, another app on the same host gets no token either.
    let sub = Client::new(&format!("{}/jellyfin", server.uri()), device()).expect("client").with_session(session());
    Mock::given(path("/other-app/x.srt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"3".to_vec()))
        .mount(&server)
        .await;
    assert_eq!(sub.get_bytes(&format!("{}/other-app/x.srt", server.uri())).await.expect("other path"), b"3");
    let reqs = server.received_requests().await.expect("recorded");
    let r = reqs.iter().find(|r| r.url.path() == "/other-app/x.srt").expect("request");
    assert!(r.headers.get("authorization").is_none(), "token leaked to another app on the host");
}

/// A body cut off mid-way is a network error (retryable), not a decode
/// error. wiremock can't send a short body, so a raw socket does it.
#[tokio::test]
async fn truncated_body_is_network_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"Id\":")
                .await;
            let _ = sock.shutdown().await;
        }
    });
    let client = Client::new(&format!("http://{addr}"), device()).expect("client").with_session(session());
    let err = client.item("it1").await.expect_err("truncated");
    assert!(matches!(err, Error::Http(_)), "{err:?}");
    assert!(err.is_transient(), "{err:?}");
    let err = client.get_bytes("/x").await.expect_err("truncated");
    assert!(matches!(err, Error::Http(_)), "{err:?}");
}

/// Servers send `null` for names and ids in nested objects; one such
/// entry must not fail the whole item.
#[tokio::test]
async fn null_nested_names_and_ids_decode() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items/it1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "it1", "Name": "Movie", "Type": "Movie",
            "People": [ { "Name": null, "Id": null, "Type": "Actor" }, { "Name": "A", "Id": "p1" } ],
            "Studios": [ { "Name": "S", "Id": null } ],
            "GenreItems": [ { "Name": null, "Id": "g1" } ],
            "MediaSources": [ { "Id": null, "Name": "file" } ]
        })))
        .mount(&server)
        .await;
    let item = client.item("it1").await.expect("decodes");
    assert_eq!(item.people.len(), 2);
    assert_eq!(item.people[0].name, "");
    assert_eq!(item.people[1].id, "p1");
}

#[tokio::test]
async fn titles_with_a_person_include_shows_they_guest_in() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items"))
        .and(query_param("personIds", "p1"))
        .and(query_param("includeItemTypes", "Movie,Series"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{"Id": "m1", "Name": "Film", "Type": "Movie"}, {"Id": "s1", "Name": "Show", "Type": "Series"}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/Items"))
        .and(query_param("personIds", "p1"))
        .and(query_param("includeItemTypes", "Episode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [
                {"Id": "e1", "Type": "Episode", "SeriesId": "s1"},
                {"Id": "e2", "Type": "Episode", "SeriesId": "s2"},
                {"Id": "e3", "Type": "Episode", "SeriesId": "s2"},
                {"Id": "e4", "Type": "Episode"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    // Only the show not already found, and only once.
    Mock::given(path("/Items"))
        .and(query_param("ids", "s2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{"Id": "s2", "Name": "Guest show", "Type": "Series"}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let titles = client.titles_with_person("p1").await.unwrap();
    assert_eq!(titles.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["m1", "s1", "s2"]);
}

#[tokio::test]
async fn titles_with_a_person_survive_a_failed_guest_lookup() {
    for (movies, found) in [(json!([{"Id": "m1", "Type": "Movie"}]), Some(1)), (json!([]), None)] {
        let (server, client) = signed_in().await;
        Mock::given(path("/Items"))
            .and(query_param("includeItemTypes", "Movie,Series"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": movies })))
            .mount(&server)
            .await;
        Mock::given(path("/Items"))
            .and(query_param("includeItemTypes", "Episode"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        // With nothing else to show, "no titles" would be a guess.
        assert_eq!(client.titles_with_person("p1").await.ok().map(|t| t.len()), found);
    }
}

#[tokio::test]
async fn only_requests_that_may_change_something_count_as_changes() {
    let (server, client) = signed_in().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "m1" }))).mount(&server).await;
    let _ = client.item("m1").await;
    assert_eq!(client.changes(), 0);
    let _ = client.clone().mark_played("m1").await;
    assert_eq!(client.changes(), 2, "clones count together");
}

#[tokio::test]
async fn an_item_is_deleted_only_with_an_id() {
    let (server, client) = signed_in().await;
    for (id, answer) in [("gone", 204), ("kept", 401)] {
        Mock::given(method("DELETE"))
            .and(path(format!("/Items/{id}")))
            .respond_with(ResponseTemplate::new(answer))
            .expect(1)
            .mount(&server)
            .await;
    }
    client.delete_item("gone").await.unwrap();
    // Not allowed to delete isn't signed out.
    assert!(matches!(client.delete_item("kept").await, Err(Error::Forbidden(_))));
    for none in ["", " "] {
        assert!(client.delete_item(none).await.is_err());
    }
}

fn season(played: bool) -> serde_json::Value {
    json!({"Items": [{"Id": "e1", "Name": "One", "Type": "Episode", "SeriesId": "s", "UserData": {"Played": played}}]})
}

#[tokio::test]
async fn pages_opened_before_are_remembered_while_the_server_is_away() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items/m1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Id": "m1", "Name": "Dune", "Overview": "Sand."})))
        .mount(&server)
        .await;
    Mock::given(path("/Shows/s/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(season(false))).mount(&server).await;
    Mock::given(path("/Items/Latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"Id": "m2", "Name": "Heat"}])))
        .mount(&server)
        .await;
    Mock::given(path("/UserPlayedItems/s")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"Played": true}))).mount(&server).await;
    client.item("m1").await.unwrap();
    client.episodes("s", None).await.unwrap();
    client.latest(None, 5).await.unwrap();
    client.mark_played("s").await.unwrap();
    server.reset().await;

    let known = client.remembered();
    assert_eq!(known.item("m1").await.unwrap().overview.as_deref(), Some("Sand."));
    assert!(client.remembers_all_of("m1") && !client.remembers_all_of("m2"));
    // One only seen in a list has what the list told.
    assert_eq!(known.item("m2").await.unwrap().name, "Heat");
    // Marked as a whole after the season was loaded.
    assert!(known.episodes("s", None).await.unwrap()[0].user_data.as_ref().unwrap().played);
    for e in [known.item("m3").await.unwrap_err(), known.me().await.unwrap_err(), known.mark_played("m1").await.unwrap_err()] {
        assert!(matches!(e, Error::NotRemembered), "{e:?}");
        assert!(e.is_away());
    }
    assert!(server.received_requests().await.unwrap().is_empty(), "it asked the server");

    // Somebody else doesn't see it.
    client.set_session(Some(Session { user_id: "u2".into(), ..session() }));
    assert!(client.remembered().item("m2").await.is_err());
}

#[tokio::test]
async fn a_title_gone_from_the_server_is_forgotten() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items/m1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Id": "m1", "Name": "Dune"})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    client.item("m1").await.unwrap();
    assert!(matches!(client.item("m1").await, Err(Error::NotFound(_))));
    assert!(client.remembered().item("m1").await.is_err());
}

#[tokio::test]
async fn a_season_on_its_way_is_not_asked_for_twice() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Shows/s/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(season(false)).set_delay(Duration::from_millis(200)))
        .mount(&server)
        .await;
    Mock::given(path("/UserPlayedItems/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Played": true})))
        .mount(&server)
        .await;
    let along = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Marked while the list is on its way, which doesn't know yet.
        client.mark_played("e1").await.unwrap();
        client.episodes_along("s", Some("s1")).await
    };
    let (page, along) = tokio::join!(client.episodes("s", Some("s1")), along);
    assert!(!page.unwrap()[0].played());
    assert!(along.unwrap()[0].played());
    let lists = async || server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == "/Shows/s/Episodes").count();
    assert_eq!(lists().await, 1);

    // Another season isn't that one, and one that is there already may be old.
    client.episodes_along("s", Some("s2")).await.unwrap();
    client.episodes_along("s", Some("s1")).await.unwrap();
    assert_eq!(lists().await, 3);
}

#[tokio::test]
async fn a_season_that_did_not_come_is_asked_for_again() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Shows/s/Episodes"))
        .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_millis(100)))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/Shows/s/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(season(false))).mount(&server).await;
    let along = async {
        tokio::time::sleep(Duration::from_millis(30)).await;
        client.episodes_along("s", None).await
    };
    let (page, along) = tokio::join!(client.episodes("s", None), along);
    assert!(page.is_err());
    assert_eq!(along.unwrap().len(), 1);
}
