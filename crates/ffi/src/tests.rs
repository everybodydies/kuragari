//! The bridge against a stand-in Jellyfin server.

use std::sync::Arc;

use serde_json::{Value, json};
use store::Store;
use store::secrets::Secrets;
use wiremock::matchers::{body_partial_json, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod about;
mod anilist_saved;
mod away;
mod browse;
mod certificates;
mod demo;
mod downloads;
mod home;
mod in_parts;
mod marking;
mod marks_sent;
mod news;
mod people;
mod player;
mod rewatch;
mod server_delete;
mod skipping;
mod together;
mod shared_log;
mod transfer;
mod undo_in_rewatch;

use crate::{Account, Error, Kuragari, QuickConnectListener, SignInField};

/// An app start: what it saved is in `store` and `secrets`.
pub(crate) fn launch(store: &Store, secrets: &Secrets) -> Arc<Kuragari> {
    Kuragari::with(store.clone(), secrets.clone(), std::env::temp_dir(), "test phone".into(), "this iPhone".into(), "0.1.0".into())
        .expect("start")
}

pub(crate) fn fresh() -> (Store, Secrets) {
    (Store::open_in_memory().expect("store"), Secrets::in_memory())
}

pub(crate) async fn answer(server: &MockServer, verb: &str, at: &str, body: Value) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// A server where demo / demo can sign in.
async fn server() -> MockServer {
    // Not a pooled one, so that dropping it takes it away.
    let server = MockServer::builder().start().await;
    answer(&server, "GET", "/System/Info/Public", json!({ "ServerName": "attic", "Version": "10.10.0", "Id": "s1" }))
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .and(body_partial_json(json!({ "Username": "demo", "Pw": "demo" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AccessToken": "tok", "ServerId": "s1", "User": { "Id": "u1", "Name": "demo" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(9)
        .mount(&server)
        .await;
    server
}

pub(crate) async fn signed_in() -> (MockServer, Arc<Kuragari>) {
    let server = server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(server.uri(), "demo".into(), "demo".into()).await.expect("sign in");
    (server, app)
}

/// The bodies of what was posted to `at`, in order.
pub(crate) async fn posted(server: &MockServer, at: &str) -> Vec<Value> {
    let requests = server.received_requests().await.expect("recording");
    requests
        .iter()
        .filter(|r| r.method.as_str() == "POST" && r.url.path() == at)
        .map(|r| r.body_json().expect("json"))
        .collect()
}

#[tokio::test]
async fn a_sign_in_is_there_after_a_restart_and_gone_after_signing_out() {
    let server = server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert_eq!(app.restore().await, Ok(None));
    let signed_in = app.sign_in(format!(" {} ", server.uri()), "demo".into(), "demo".into()).await.expect("sign in");
    assert_eq!(signed_in.not_remembered, None);
    let account = Account {
        server_url: server.uri(),
        server_name: "attic".into(),
        user_id: "u1".into(),
        user_name: "demo".into(),
        server_id: "s1".into(),
    };
    assert_eq!(signed_in.account, account);

    let app = launch(&store, &secrets);
    assert_eq!(app.restore().await, Ok(Some(account)));
    app.sign_out().await.expect("sign out");
    assert_eq!(app.home(None).await, Err(Error::SignedOut));
    assert_eq!(secrets.get("jellyfin.token").expect("secrets"), None);

    let app = launch(&store, &secrets);
    assert_eq!(app.restore().await, Ok(None));
    assert_eq!(app.last_server(), Some(server.uri()));
    assert!(app.last_user().is_some());
}

#[tokio::test]
async fn sign_in_errors_name_the_field() {
    let server = server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let field = |r: crate::Result<_>| match r.map(|_: crate::SignedIn| ()) {
        Err(Error::SignIn { field, .. }) => field,
        other => panic!("{other:?}"),
    };
    let sign_in = |url: &str, user: &str, pass: &str| app.sign_in(url.into(), user.into(), pass.into());
    assert_eq!(field(sign_in(" ", "demo", "demo").await), Some(SignInField::Address));
    assert_eq!(field(sign_in(&server.uri(), " ", "demo").await), Some(SignInField::Username));
    assert_eq!(field(sign_in(&server.uri(), "demo", "wrong").await), Some(SignInField::Password));
    assert_eq!(field(sign_in("http://127.0.0.1:1", "demo", "demo").await), Some(SignInField::Address));
    assert_eq!(secrets.get("jellyfin.token").expect("secrets"), None);
}

#[tokio::test]
async fn a_cancelled_sign_in_saves_nothing() {
    let server = MockServer::start().await;
    // Cancels while the server is answering.
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let cancel = app.clone();
    Mock::given(path("/System/Info/Public"))
        .respond_with(move |_: &wiremock::Request| {
            assert!(cancel.cancel_sign_in());
            ResponseTemplate::new(200).set_body_json(json!({ "ServerName": "attic", "Version": "10.10.0", "Id": "s1" }))
        })
        .mount(&server)
        .await;
    let result = app.sign_in(server.uri(), "demo".into(), "demo".into()).await;
    assert_eq!(result, Err(Error::Cancelled));
    assert!(posted(&server, "/Users/AuthenticateByName").await.is_empty(), "the password was sent");
    assert_eq!(app.restore().await, Ok(None));
    assert!(!app.cancel_sign_in(), "nothing is under way");
}

/// Keeps what it hears.
#[derive(Default)]
struct Heard(std::sync::Mutex<Vec<String>>);

impl QuickConnectListener for Heard {
    fn code(&self, code: String, seconds: u32) {
        self.0.lock().expect("heard").push(format!("{code} for {seconds} s"));
    }

    fn approved(&self) {
        self.0.lock().expect("heard").push("approved".into());
    }
}

const SOON: std::time::Duration = std::time::Duration::from_millis(5);

/// A server that gives the code 123456.
async fn with_quick_connect() -> MockServer {
    let server = MockServer::start().await;
    answer(&server, "GET", "/System/Info/Public", json!({ "ServerName": "attic", "Version": "10.10.0", "Id": "s1" })).await;
    answer(&server, "POST", "/QuickConnect/Initiate", json!({ "Code": "123456", "Secret": "hush", "Authenticated": false })).await;
    server
}

#[tokio::test]
async fn a_code_approved_elsewhere_signs_in() {
    let server = with_quick_connect().await;
    let waiting = ResponseTemplate::new(200).set_body_json(json!({ "Authenticated": false }));
    Mock::given(path("/QuickConnect/Connect")).respond_with(waiting).up_to_n_times(2).mount(&server).await;
    answer(&server, "GET", "/QuickConnect/Connect", json!({ "Authenticated": true })).await;
    answer(&server, "POST", "/Users/AuthenticateWithQuickConnect", json!({ "AccessToken": "tok", "ServerId": "s1", "User": { "Id": "u1", "Name": "demo" } })).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let heard = Arc::new(Heard::default());
    let done = app.quick_connect_every(SOON, server.uri(), heard.clone()).await.expect("signed in");
    assert_eq!((done.account.user_name.as_str(), done.not_remembered), ("demo", None));
    assert_eq!(*heard.0.lock().expect("heard"), ["123456 for 600 s", "approved"]);
    assert_eq!(app.restore().await, Ok(Some(done.account)));
}

#[tokio::test]
async fn a_code_can_run_out_be_cancelled_or_not_be_given() {
    let server = with_quick_connect().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ask = async |address: String| app.quick_connect_every(SOON, address, Arc::new(Heard::default())).await;
    // The server dropped it.
    let gone = Mock::given(path("/QuickConnect/Connect")).respond_with(ResponseTemplate::new(404)).mount_as_scoped(&server).await;
    assert_eq!(ask(server.uri()).await, Err(Error::CodeExpired));
    drop(gone);
    let cancel = app.clone();
    let cancels = move |_: &wiremock::Request| {
        cancel.cancel_sign_in();
        ResponseTemplate::new(200).set_body_json(json!({ "Authenticated": false }))
    };
    Mock::given(path("/QuickConnect/Connect")).respond_with(cancels).mount(&server).await;
    assert_eq!(ask(server.uri()).await, Err(Error::Cancelled));
    assert!(matches!(ask("  ".into()).await, Err(Error::SignIn { field: Some(SignInField::Address), .. })));
    server.reset().await;
    answer(&server, "GET", "/System/Info/Public", json!({ "ServerName": "attic", "Version": "10.10.0", "Id": "s1" })).await;
    Mock::given(path("/QuickConnect/Initiate")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
    match ask(server.uri()).await {
        Err(Error::SignIn { message, field: None }) => assert!(message.contains("turned off"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(app.restore().await, Ok(None));
}

#[tokio::test]
async fn an_expired_session_signs_out() {
    let (server, app) = signed_in().await;
    Mock::given(path_regex("(?i)views")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
    assert_eq!(app.libraries().await, Err(Error::SignedOut));
    assert_eq!(app.restore().await, Ok(None));
}

#[tokio::test]
async fn an_unreachable_server_is_offline_not_signed_out() {
    let (store, secrets) = fresh();
    let account = json!({
        "server_url": "http://127.0.0.1:1", "server_name": "attic",
        "user_id": "u1", "user_name": "demo", "server_id": "s1"
    });
    store.set("jellyfin.account", &account).expect("store");
    secrets.set("jellyfin.token", "tok").expect("secrets");
    let app = launch(&store, &secrets);
    app.restore().await.expect("restoring works offline");
    match app.libraries().await {
        Err(Error::Failed { message, offline: true, .. }) => {
            assert_eq!(
                message,
                "attic can't be reached. Check that the server is running and this iPhone is online."
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(app.restore().await, Ok(Some(_))));
}

const FILM_TICKS: i64 = 9_000 * 10_000_000;

/// A 2.5-hour film, stopped after 10 minutes last time.
pub(crate) async fn with_film() -> (MockServer, Arc<Kuragari>) {
    let (server, app) = signed_in().await;
    Mock::given(method("GET"))
        .and(path_regex("/Items/film$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "film", "Name": "Dune", "Type": "Movie", "ProductionYear": 2021, "RunTimeTicks": FILM_TICKS,
            "UserData": { "PlaybackPositionTicks": 600 * 10_000_000i64, "Played": false }
        })))
        .mount(&server)
        .await;
    answer(&server, "POST", "/Items/film/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{
            "Id": "src", "SupportsDirectPlay": true, "SupportsDirectStream": true, "RunTimeTicks": FILM_TICKS,
            "Container": "mkv", "MediaStreams": []
        }]
    }))
    .await;
    answer(&server, "GET", "/MediaSegments/film", json!({
        "Items": [{ "Type": "Outro", "StartTicks": 4_000 * 10_000_000i64, "EndTicks": 4_100 * 10_000_000i64 },
            { "Type": "Preview", "StartTicks": 8_600 * 10_000_000i64, "EndTicks": FILM_TICKS },
            { "Type": "Outro", "StartTicks": 8_700 * 10_000_000i64, "EndTicks": FILM_TICKS },
            { "Type": "Commercial", "StartTicks": 0, "EndTicks": 600_000_000i64 }]
    }))
    .await;
    Mock::given(method("POST"))
        .and(path_regex("^/(Sessions/Playing|UserItems/film/UserData)"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    (server, app)
}

fn seconds(report: &Value) -> i64 {
    report["PositionTicks"].as_i64().expect("position") / 10_000_000
}

#[tokio::test]
async fn stopping_before_the_credits_keeps_the_resume_point() {
    let (server, app) = with_film().await;
    let playback = app.play("film".into(), false).await.expect("play");
    let source = playback.source();
    assert_eq!((source.title.as_str(), source.subtitle.as_str(), source.start_at), ("Dune", "2021", 600.0));
    let segments = playback.clone().marks(Vec::new(), 0.0).await.segments;
    let shown: Vec<_> = segments.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(shown, ["Skip credits", "Skip preview", "Skip credits"]);
    playback.clone().report(600.0, 9_000.0, false, None, None);
    // 95 %: past the server's own mark, before the credits.
    assert_eq!(playback.clone().stop(8_550.0, 9_000.0).await, Ok(false));
    assert_eq!(posted(&server, "/Sessions/Playing").await.iter().map(seconds).collect::<Vec<_>>(), [600]);
    // Held below the server's mark, then the real position.
    assert_eq!(posted(&server, "/Sessions/Playing/Stopped").await.iter().map(seconds).collect::<Vec<_>>(), [8_055]);
    let resume = posted(&server, "/UserItems/film/UserData").await;
    assert_eq!(resume, [json!({ "PlaybackPositionTicks": 8_550 * 10_000_000i64 })]);
}

#[tokio::test]
async fn rewind_when_resuming_counts_at_the_start() {
    let (_server, app) = with_film().await;
    let settings = crate::PlayerSettings { rewind_on_resume: 10, ..app.player_settings() };
    app.set_player_settings(settings).expect("set");
    let playback = app.play("film".into(), false).await.expect("play");
    assert_eq!(playback.source().start_at, 590.0);
    assert_eq!(app.play("film".into(), true).await.expect("play").source().start_at, 0.0);
}

#[tokio::test]
async fn stopping_in_the_credits_counts_as_watched_once() {
    let (server, app) = with_film().await;
    let playback = app.play("film".into(), true).await.expect("play");
    assert_eq!(playback.source().start_at, 0.0);
    playback.clone().marks(Vec::new(), 0.0).await;
    playback.clone().report(0.0, 9_000.0, false, None, None);
    assert_eq!(playback.clone().stop(8_710.0, 9_000.0).await, Ok(true));
    assert_eq!(playback.clone().stop(10.0, 9_000.0).await, Ok(false));
    playback.clone().report(10.0, 9_000.0, false, None, None);
    assert_eq!(posted(&server, "/Sessions/Playing/Stopped").await.iter().map(seconds).collect::<Vec<_>>(), [9_000]);
    assert!(posted(&server, "/Sessions/Playing/Progress").await.is_empty());
}

#[tokio::test]
async fn a_pause_while_a_report_is_on_its_way_still_arrives() {
    let (server, app) = with_film().await;
    let (paused, mut arrived) = tokio::sync::mpsc::unbounded_channel();
    let (start, mut started) = tokio::sync::mpsc::unbounded_channel();
    let playback = app.play("film".into(), true).await.expect("play");
    // The start takes a while; the progress report after it tells the test.
    Mock::given(path("/Sessions/Playing"))
        .respond_with(move |_: &wiremock::Request| {
            start.send(()).expect("test waits");
            ResponseTemplate::new(204).set_delay(std::time::Duration::from_millis(200))
        })
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/Sessions/Playing/Progress"))
        .respond_with(move |r: &wiremock::Request| {
            paused.send(r.body_json::<Value>().expect("json")).expect("test waits");
            ResponseTemplate::new(204)
        })
        .with_priority(1)
        .mount(&server)
        .await;
    playback.clone().report(0.0, 9_000.0, false, None, None);
    started.recv().await.expect("the start");
    playback.clone().report(1.0, 9_000.0, false, None, None);
    playback.clone().report(2.0, 9_000.0, true, None, None);
    let report = tokio::time::timeout(std::time::Duration::from_secs(10), arrived.recv()).await;
    let report = report.expect("a report").expect("a report");
    assert_eq!((seconds(&report), &report["IsPaused"]), (2, &json!(true)));
}

#[tokio::test]
async fn a_cancel_after_the_password_was_accepted_ends_the_session() {
    let server = MockServer::start().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let cancel = app.clone();
    answer(&server, "GET", "/System/Info/Public", json!({ "ServerName": "attic", "Version": "10.10.0", "Id": "s1" }))
        .await;
    Mock::given(path("/Users/AuthenticateByName"))
        .respond_with(move |_: &wiremock::Request| {
            assert!(cancel.cancel_sign_in());
            ResponseTemplate::new(200).set_body_json(json!({
                "AccessToken": "tok", "ServerId": "s1", "User": { "Id": "u1", "Name": "demo" }
            }))
        })
        .mount(&server)
        .await;
    let (left, mut logged_out) = tokio::sync::mpsc::unbounded_channel();
    Mock::given(path("/Sessions/Logout"))
        .respond_with(move |_: &wiremock::Request| {
            left.send(()).expect("test waits");
            ResponseTemplate::new(204)
        })
        .mount(&server)
        .await;
    assert_eq!(app.sign_in(server.uri(), "demo".into(), "demo".into()).await, Err(Error::Cancelled));
    assert_eq!(secrets.get("jellyfin.token").expect("secrets"), None);
    let left = tokio::time::timeout(std::time::Duration::from_secs(10), logged_out.recv()).await;
    assert_eq!(left, Ok(Some(())));
}

#[tokio::test]
async fn a_video_that_never_started_is_not_reported() {
    let (server, app) = with_film().await;
    let playback = app.play("film".into(), false).await.expect("play");
    assert_eq!(playback.clone().stop(0.0, 0.0).await, Ok(false));
    assert!(posted(&server, "/Sessions/Playing/Stopped").await.is_empty());
}

#[tokio::test]
async fn home_leaves_out_empty_and_failed_rows() {
    let (server, app) = signed_in().await;
    let film = json!({ "Id": "film", "Name": "Dune", "Type": "Movie", "ProductionYear": 2021 });
    Mock::given(path_regex("(?i)views"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [
            { "Id": "m", "Name": "Films", "Type": "CollectionFolder", "CollectionType": "movies" },
            { "Id": "a", "Name": "Music", "Type": "CollectionFolder", "CollectionType": "music" }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path_regex("(?i)resume")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    answer(&server, "GET", "/Shows/NextUp", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    Mock::given(path_regex("/Items/Latest$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([film])))
        .mount(&server)
        .await;
    Mock::given(path_regex("/Items$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [], "TotalRecordCount": 0 })))
        .with_priority(9)
        .mount(&server)
        .await;
    let home = app.home(None).await.expect("home");
    let titles: Vec<&str> = home.rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Recently Added in Films"]);
    assert_eq!(home.rows[0].cards[0].title, "Dune");
    assert!(home.again.is_some(), "Continue Watching may load later");
}

#[tokio::test]
async fn an_episode_opens_its_show_at_its_season() {
    let (server, app) = signed_in().await;
    let item = |id: &str, body: Value| {
        Mock::given(path_regex(format!("/Items/{id}$"))).respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    item("e", json!({ "Id": "e", "Name": "Two", "Type": "Episode", "SeriesId": "show", "SeasonId": "s2" }))
        .mount(&server)
        .await;
    item("show", json!({ "Id": "show", "Name": "Severance", "Type": "Series", "ChildCount": 3 })).mount(&server).await;
    answer(&server, "GET", "/Shows/show/Seasons", json!({ "Items": [
        { "Id": "s1", "Name": "Season 1", "Type": "Season", "IndexNumber": 1 },
        { "Id": "s0", "Name": "Specials", "Type": "Season", "IndexNumber": 0 },
        { "Id": "s2", "Name": "Season 2", "Type": "Season", "IndexNumber": 2 }
    ]}))
    .await;
    answer(&server, "GET", "/Shows/NextUp", json!({ "Items": [] })).await;
    let details = app.details("e".into()).await.expect("details");
    assert_eq!((details.id.as_str(), details.title.as_str()), ("show", "Severance"));
    assert_eq!((details.initial_season, details.opened.map(|o| o.id).as_deref()), (2, Some("e")));
    assert_eq!((details.next_episode.as_deref(), details.can_play), (Some("e"), true), "Play starts it");
    assert!(details.meta.contains("2 seasons"), "Specials aren't counted: {}", details.meta);
}

#[tokio::test]
async fn a_collection_lists_what_it_holds() {
    let (server, app) = signed_in().await;
    Mock::given(path_regex("/Items/set$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "set", "Name": "Trilogy", "Type": "BoxSet" })))
        .mount(&server)
        .await;
    Mock::given(path_regex("/Items$"))
        .and(query_param("parentId", "set"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [{ "Id": "one", "Name": "One", "Type": "Movie" }, { "Id": "two", "Name": "Two", "Type": "Movie" }],
            "TotalRecordCount": 2
        })))
        .mount(&server)
        .await;
    let details = app.details("set".into()).await.expect("details");
    assert!(!details.can_play);
    assert_eq!(details.items.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["one", "two"]);
}

#[tokio::test]
async fn an_episode_knows_its_tracks_and_the_next_one() {
    let (server, app) = signed_in().await;
    Mock::given(path_regex("/Items/one$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "one", "Name": "One", "Type": "Episode", "SeriesId": "show", "SeriesName": "Severance",
            "ParentIndexNumber": 1, "IndexNumber": 1
        })))
        .mount(&server)
        .await;
    answer(&server, "POST", "/Items/one/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{
            "Id": "src", "SupportsDirectPlay": true, "SupportsDirectStream": true, "Container": "mkv", "MediaStreams": [
                { "Index": 0, "Type": "Subtitle", "IsExternal": true, "DisplayTitle": "Beside" },
                { "Index": 1, "Type": "Video" },
                { "Index": 2, "Type": "Audio", "DisplayTitle": "Japanese" },
                { "Index": 3, "Type": "Audio" },
                { "Index": 4, "Type": "Subtitle", "DisplayTitle": "English" }
            ]
        }]
    }))
    .await;
    let episode = |id: &str, season: i32, number: i32, at: &str| {
        json!({
            "Id": id, "Name": id, "Type": "Episode", "SeriesName": "Severance",
            "ParentIndexNumber": season, "IndexNumber": number, "LocationType": at
        })
    };
    answer(&server, "GET", "/Shows/show/Episodes", json!({ "Items": [
        episode("one", 1, 1, "FileSystem"), episode("missing", 1, 2, "Virtual"),
        episode("special", 0, 1, "FileSystem"), episode("three", 1, 3, "FileSystem")
    ]}))
    .await;
    let playback = app.play("one".into(), false).await.expect("play");
    let source = playback.source();
    let tracks = |t: &[crate::playback::Track]| t.iter().map(|t| (t.index, t.title.clone())).collect::<Vec<_>>();
    assert_eq!(tracks(&source.audio_tracks), [(2, "Japanese".into()), (3, String::new())]);
    assert_eq!(tracks(&source.subtitle_tracks), [(4, "English".into())]);
    let info = playback.file_info(Some("1920×1080".into()), 1_400.0, Some("Japanese".into()), None);
    assert_eq!(
        info.iter().map(|f| (f.label.as_str(), f.value.as_str())).collect::<Vec<_>>(),
        [("File", "One"), ("Playing", "Original file"), ("Container", "MKV"), ("Length", "23 min"), ("Video", "1920×1080 · SDR"), ("Audio", "Japanese")]
    );
    let around = playback.neighbours().await;
    assert_eq!(around.previous, None);
    let following = around.following.expect("the server says");
    assert_eq!(following.len(), 1);
    let next = &following[0];
    assert_eq!((next.id.as_str(), next.title.as_str(), next.subtitle.as_str()), ("three", "Severance", "S1 · E3 · three"));
    answer(&server, "GET", "/Items/three", json!({ "Id": "three", "Name": "three", "Type": "Episode", "SeriesId": "show", "RunTimeTicks": 14_000_000_000i64 })).await;
    answer(&server, "POST", "/Items/three/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{ "Id": "src", "SupportsDirectPlay": true, "Container": "mkv" }]
    }))
    .await;
    let last = app.play("three".into(), false).await.expect("play").neighbours().await;
    assert_eq!(last.previous.map(|p| p.id).as_deref(), Some("one"), "not a special, and not one without a file");
    assert_eq!(last.following, Some(Vec::new()));
}

#[test]
fn what_gets_updated_is_kept() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert!(app.tracking().simkl.updates && app.tracking().anilist.updates);
    app.set_tracking_updates(crate::TrackingService::Simkl, false).expect("save");
    assert!(!app.tracking().simkl.updates);
    app.set_library_tracked(crate::TrackingService::AniList, "films".into(), false).expect("save");
    app.set_library_tracked(crate::TrackingService::AniList, "home".into(), false).expect("save");
    app.set_library_tracked(crate::TrackingService::AniList, "home".into(), true).expect("save");
    app.set_sends_elsewhere(false).expect("save");
    app.set_asks_rating(false).expect("save");
    assert!(!app.tracking().rates_out_of_hundred);
    app.set_rates_out_of_hundred(true).expect("save");
    assert!(!app.tracking().simkl_rewatches);
    app.set_simkl_rewatches(true).expect("save");
    let again = launch(&store, &secrets).tracking();
    assert_eq!((again.simkl.untracked.len(), again.anilist.untracked.as_slice()), (0, ["films".to_owned()].as_slice()));
    assert!(!again.elsewhere && !again.ask_rating && again.rates_out_of_hundred && again.simkl_rewatches);
    assert_eq!((again.simkl.updates, again.anilist.updates), (false, true));
    assert!(!again.simkl.connected);
}
