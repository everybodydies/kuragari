//! Seerr against a stand-in server.

use std::sync::Mutex;
use std::time::Instant;

use kuragari_core::seerr_link::{SECRET_KEY, URL_KEY};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::tests::{answer, fresh, launch, posted, signed_in};

/// Remembers what the app was told.
#[derive(Default)]
pub(crate) struct Ear {
    now: Mutex<Option<Seerr>>,
    said: Mutex<Vec<(String, bool, Option<SeerrOffer>)>>,
    over: Mutex<Vec<u64>>,
    season: Mutex<Option<SeasonOffer>>,
}

impl SeerrListener for Ear {
    fn changed(&self, seerr: Seerr) {
        *self.now.lock().unwrap() = Some(seerr);
    }

    fn said(&self, message: String, error: bool, offer: Option<SeerrOffer>, _: Option<crate::MessageGroup>) {
        self.said.lock().unwrap().push((message, error, offer));
    }

    fn offer_over(&self, id: u64) {
        self.over.lock().unwrap().push(id);
    }

    fn requests_changed(&self) {}

    fn season_offered(&self, offer: Option<SeasonOffer>) {
        *self.season.lock().unwrap() = offer;
    }
}

impl Ear {
    fn words(&self) -> Vec<String> {
        self.said.lock().unwrap().iter().map(|(m, ..)| m.clone()).collect()
    }

    fn last_offer(&self) -> SeerrOffer {
        self.said.lock().unwrap().last().and_then(|(.., o)| o.clone()).expect("an offer")
    }
}

async fn until(what: &str, done: impl AsyncFn() -> bool) {
    let start = Instant::now();
    while !done().await {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) async fn seerr_server() -> MockServer {
    // One of its own: a shared one goes on answering once it is dropped.
    let server = MockServer::builder().listener(std::net::TcpListener::bind("127.0.0.1:0").unwrap()).start().await;
    is_there(&server).await;
    server
}

async fn is_there(server: &MockServer) {
    answer(server, "GET", "/api/v1/status", json!({ "version": "2.7.3" })).await;
    answer(server, "GET", "/api/v1/auth/me", json!({ "id": 1, "displayName": "mika", "permissions": 2 })).await;
}

async fn takes_requests(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1, "status": 2 })))
        .mount(server)
        .await;
}

pub(crate) async fn connect(app: &Arc<Kuragari>, server: &MockServer) -> Arc<Ear> {
    let ear = Arc::new(Ear::default());
    app.start_seerr(ear.clone()).expect("start");
    app.connect_seerr(server.uri(), " key ".into());
    until("connecting", async || !app.seerr().busy).await;
    assert!(app.seerr().connected, "{}", app.seerr().label);
    ear
}

/// Whether no request is on its way or waits for its Undo.
fn all_answered(app: &Kuragari) -> bool {
    app.inner.seerr().held.is_empty()
}

async fn requests_to(server: &MockServer) -> Vec<Value> {
    posted(server, "/api/v1/request").await
}

#[tokio::test]
async fn a_connection_is_there_after_a_restart_and_gone_after_disconnecting() {
    let server = seerr_server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    assert!(app.seerr().label.ends_with("as mika · Seerr 2.7.3"), "{}", app.seerr().label);
    until("saving", async || secrets.get(SECRET_KEY).unwrap().is_some() && store.get::<String>(URL_KEY).unwrap().is_some()).await;
    assert_eq!(secrets.get(SECRET_KEY).unwrap().as_deref(), Some("key"));

    let app = launch(&store, &secrets);
    assert!(app.seerr().busy && !app.seerr().connected);
    app.start_seerr(Arc::new(Ear::default())).unwrap();
    until("restoring", async || app.seerr().connected && !app.seerr().busy).await;
    app.disconnect_seerr();
    assert!(!app.seerr().connected);
    until("forgetting", async || secrets.get(SECRET_KEY).unwrap().is_none() && store.get::<String>(URL_KEY).unwrap().is_none()).await;
}

#[tokio::test]
async fn a_rejected_key_says_so_and_saves_nothing() {
    let server = MockServer::start().await;
    answer(&server, "GET", "/api/v1/status", json!({ "version": "2.7.3" })).await;
    Mock::given(path("/api/v1/auth/me"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "error": "no" })))
        .mount(&server)
        .await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.start_seerr(Arc::new(Ear::default())).unwrap();
    app.connect_seerr(server.uri(), "wrong".into());
    until("connecting", async || !app.seerr().busy).await;
    assert!(!app.seerr().connected);
    assert!(app.seerr().label.contains("API key"), "{}", app.seerr().label);
    assert_eq!(secrets.get(SECRET_KEY).unwrap(), None);
    app.connect_seerr("".into(), "key".into());
    assert!(!app.seerr().busy);
    assert!(app.seerr().label.contains("isn't an address"), "{}", app.seerr().label);
}

#[tokio::test]
async fn an_unreachable_seerr_stays_connected_and_is_asked_again() {
    let (store, secrets) = fresh();
    store.set(URL_KEY, "http://127.0.0.1:1").unwrap();
    secrets.set(SECRET_KEY, "key").unwrap();
    let app = launch(&store, &secrets);
    app.start_seerr(Arc::new(Ear::default())).unwrap();
    until("restoring", async || !app.seerr().busy).await;
    assert_eq!((app.seerr().connected, app.seerr().label.as_str()), (true, "Seerr can't be reached right now"));
}

#[tokio::test]
async fn an_undone_request_never_reaches_seerr() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 60, None).unwrap();
    // A second tap changes nothing.
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 60, None).unwrap();
    assert_eq!(ear.words(), ["Requested Fight Club"]);
    assert_eq!(app.seerr().requested, ["movie:550"]);
    assert!(!all_answered(&app));

    app.take_offer(ear.last_offer().id);
    assert_eq!(app.seerr().requested, [""; 0]);
    assert!(all_answered(&app));
    assert_eq!(ear.words().last().unwrap(), "Fight Club won't be requested");
    app.finish_seerr(1).await;
    assert!(requests_to(&server).await.is_empty());
}

#[tokio::test]
async fn a_request_goes_out_after_its_undo_or_when_the_app_leaves() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 0, None).unwrap();
    until("sending", async || all_answered(&app)).await;
    assert_eq!(*ear.over.lock().unwrap(), [ear.last_offer().id]);

    let quality = SeerrQuality { label: "UHD".into(), server: 2, profile: 7 };
    app.request_title("tv:1399".into(), "Thrones".into(), vec![1, 3], Some(quality), 60, None).unwrap();
    assert_eq!(ear.words().last().unwrap(), "Requested Thrones in UHD");
    app.finish_seerr(5).await;
    assert_eq!(
        requests_to(&server).await,
        [
            json!({ "mediaType": "movie", "mediaId": 550 }),
            json!({ "mediaType": "tv", "mediaId": 1399, "seasons": [1, 3], "serverId": 2, "profileId": 7 }),
        ]
    );
    assert_eq!(app.seerr().requested, ["movie:550", "tv:1399", "tv:1399/1", "tv:1399/3"]);
    assert!(app.request_title("tv:1".into(), "Empty".into(), vec![], None, 60, None).is_err());
    assert!(app.request_title("person:1".into(), "Nobody".into(), vec![], None, 60, None).is_err());
}

#[tokio::test]
async fn a_request_that_failed_can_be_tried_again() {
    let server = seerr_server().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "message": "oops" })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    takes_requests(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 0, None).unwrap();
    until("failing", async || ear.said.lock().unwrap().iter().any(|(_, error, _)| *error)).await;
    assert!(app.seerr().requested.is_empty() && all_answered(&app));
    let again = ear.last_offer();
    assert_eq!(again.label, "Try Again");
    app.take_offer(again.id);
    assert_eq!(app.seerr().requested, ["movie:550"]);
    until("sending", async || all_answered(&app)).await;
    // Good for one tap.
    app.take_offer(again.id);
    app.finish_seerr(1).await;
    assert_eq!(requests_to(&server).await.len(), 2);
}

#[tokio::test]
async fn a_request_that_cannot_reach_seerr_is_given_up() {
    let server = seerr_server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 60, None).unwrap();
    let address = *server.address();
    drop(server);
    app.finish_seerr(5).await;
    assert_eq!(ear.words(), ["Requested Fight Club"], "nobody is there to read an error");
    assert!(app.seerr().requested.is_empty() && all_answered(&app));
    app.resume_seerr();
    let (message, error, offer) = ear.said.lock().unwrap()[1].clone();
    assert_eq!((message.as_str(), error), ("Couldn't reach Seerr, so Fight Club wasn't requested", true));

    // Seerr is back. Only the user's tap sends it.
    let Ok(listener) = std::net::TcpListener::bind(address) else { return };
    let server = MockServer::builder().listener(listener).start().await;
    takes_requests(&server).await;
    app.resume_seerr();
    app.finish_seerr(1).await;
    assert!(requests_to(&server).await.is_empty());
    app.take_offer(offer.expect("an offer").id);
    until("sending", async || all_answered(&app)).await;
    assert_eq!(requests_to(&server).await.len(), 1);
    assert_eq!(app.seerr().requested, ["movie:550"]);
}

#[tokio::test]
async fn a_seerr_that_was_away_is_found_again() {
    let server = seerr_server().await;
    let (base, address) = (server.uri(), *server.address());
    drop(server);
    let (store, secrets) = fresh();
    store.set(URL_KEY, &base).unwrap();
    secrets.set(SECRET_KEY, "key").unwrap();
    let app = launch(&store, &secrets);
    app.start_seerr(Arc::new(Ear::default())).unwrap();
    until("restoring", async || app.seerr().label.contains("reached")).await;
    let changes = app.seerr().changes;

    let Ok(listener) = std::net::TcpListener::bind(address) else { return };
    let server = MockServer::builder().listener(listener).start().await;
    is_there(&server).await;
    until("asking", async || {
        app.resume_seerr();
        app.seerr().label.contains("as mika")
    })
    .await;
    assert_eq!(app.seerr().changes, changes + 1, "the pages load again");
}

#[tokio::test]
async fn a_request_that_was_declined_on_seerr_can_be_made_again() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    answer(&server, "GET", "/api/v1/movie/550", json!({ "id": 550, "title": "Fight Club" })).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 60, None).unwrap();
    // Seerr doesn't know it yet, which says nothing.
    app.seerr_title("movie:550".into(), String::new(), None).await.expect("title");
    assert_eq!(app.seerr().requested, ["movie:550"]);
    app.finish_seerr(5).await;
    let title = app.seerr_title("movie:550".into(), String::new(), None).await.expect("title");
    assert!(title.can_request && app.seerr().requested.is_empty());
}

#[tokio::test]
async fn more_seasons_wait_for_the_last_request() {
    let server = seerr_server().await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    app.request_title("tv:1".into(), "Show".into(), vec![1], None, 60, None).unwrap();
    let more = app.request_title("tv:1".into(), "Show".into(), vec![2], None, 60, None);
    assert!(matches!(more, Err(Error::Failed { message, .. }) if message.contains("still on its way")));
}

#[tokio::test]
async fn disconnecting_drops_what_waits() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 0, None).unwrap();
    until("sending", async || all_answered(&app)).await;
    app.request_title("movie:551".into(), "Other".into(), vec![], None, 60, None).unwrap();
    let offer = ear.last_offer().id;
    app.disconnect_seerr();
    assert!(ear.over.lock().unwrap().contains(&offer));
    assert!(app.seerr().requested.is_empty() && all_answered(&app));
    app.take_offer(offer);
    app.finish_seerr(1).await;
    assert_eq!(requests_to(&server).await.len(), 1);
}

#[tokio::test]
async fn what_goes_wrong_while_the_app_is_away_is_said_later() {
    let server = seerr_server().await;
    let refuses = |id: i32, status: u16| {
        Mock::given(method("POST"))
            .and(path("/api/v1/request"))
            .and(wiremock::matchers::body_partial_json(json!({ "mediaId": id })))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "message": "no" })))
    };
    refuses(550, 502).mount(&server).await;
    refuses(551, 403).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 60, None).unwrap();
    app.request_title("movie:551".into(), "Other".into(), vec![], None, 60, None).unwrap();
    app.finish_seerr(5).await;
    assert!(app.seerr().requested.is_empty() && all_answered(&app));
    assert_eq!(ear.words().len(), 2, "nobody is there to read an error");
    app.resume_seerr();
    for title in ["Fight Club", "Other"] {
        let said = ear.said.lock().unwrap();
        let (message, error, offer) = said[2..].iter().find(|(m, ..)| m.contains(title)).expect(title);
        assert!(*error && offer.is_some(), "{message}");
    }
}

#[tokio::test]
async fn a_request_under_way_cannot_bring_a_left_seerr_back() {
    let server = seerr_server().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_delay(Duration::from_millis(300)))
        .mount(&server)
        .await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 0, None).unwrap();
    until("sending", async || !requests_to(&server).await.is_empty()).await;
    app.disconnect_seerr();
    until("failing", async || app.inner.seerr().held.is_empty()).await;
    assert_eq!(ear.words(), ["Requested Fight Club"]);
    assert!(!app.seerr().connected && all_answered(&app));
}

#[tokio::test]
async fn an_overtaken_load_ends_as_the_newer_one_does() {
    let server = seerr_server().await;
    let slow = |ms: u64| ResponseTemplate::new(500).set_delay(Duration::from_millis(ms));
    let list = || Mock::given(method("GET")).and(path("/api/v1/request"));
    list().respond_with(slow(50)).up_to_n_times(1).mount(&server).await;
    list().respond_with(slow(300)).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    let first = tokio::spawn({
        let app = app.clone();
        async move { app.load_seerr_requests(false).await }
    });
    until("the first", async || app.inner.seerr().loads > 1).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(app.load_seerr_requests(false).await.is_err());
    assert!(first.await.unwrap().is_err());
}

fn show(name: &str) -> Value {
    json!({
        "id": 1399, "name": name, "firstAirDate": "2011-04-17", "overview": "o", "numberOfSeasons": 2,
        "voteAverage": 8.44, "genres": [{ "id": 1, "name": "Drama" }],
        "seasons": [
            { "airDate": "2011-04-17", "episodeCount": 10, "name": "Season 1", "seasonNumber": 1 },
            { "airDate": "2012-04-01", "episodeCount": 10, "name": "", "seasonNumber": 2, "posterPath": "/two.jpg" }
        ],
        "backdropPath": "/wall.jpg",
        "credits": { "cast": [
            { "id": 5, "name": "Ann Lee", "character": "The Queen", "profilePath": "/ann.jpg" },
            { "id": 6, "name": "Bo", "character": "", "profilePath": null }
        ] },
        "mediaInfo": { "status": 4, "seasons": [{ "seasonNumber": 1, "status": 5 }] }
    })
}

#[tokio::test]
async fn a_show_lists_what_is_missing_and_leads_to_the_library() {
    let (jellyfin, app) = signed_in().await;
    let in_library = json!({ "Id": "s9", "Name": "Thrones", "Type": "Series", "ProviderIds": { "Tmdb": "1399" } });
    answer(&jellyfin, "GET", "/Items", json!({ "Items": [
        { "Id": "s8", "Name": "Thrones", "Type": "Series", "ProviderIds": { "Tmdb": "7" } }, in_library
    ], "TotalRecordCount": 2 })).await;
    Mock::given(path("/Items/s9")).respond_with(ResponseTemplate::new(200).set_body_json(&in_library)).mount(&jellyfin).await;
    Mock::given(path("/Users/u1/Items/s9")).respond_with(ResponseTemplate::new(200).set_body_json(&in_library)).mount(&jellyfin).await;
    let server = seerr_server().await;
    takes_requests(&server).await;
    answer(&server, "GET", "/api/v1/tv/1399", show("Thrones")).await;
    connect(&app, &server).await;

    let title = app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title");
    assert_eq!((title.meta.as_str(), title.genres.as_str()), ("2011 · 2 seasons · ★ 8.4 · Drama", "Drama"));
    assert_eq!(title.backdrop_url.as_deref(), Some("https://image.tmdb.org/t/p/w1280/wall.jpg"));
    let cast: Vec<_> = title.cast.iter().map(|f| (f.name.as_str(), f.role.as_str(), f.initials.as_str(), f.photo_url.as_deref())).collect();
    assert_eq!(cast, [("Ann Lee", "The Queen", "AL", Some("https://image.tmdb.org/t/p/w185/ann.jpg")), ("Bo", "", "B", None)]);
    assert_eq!((title.stand, title.library_id.as_deref(), title.can_request), (Stand::Partial, Some("s9"), true));
    let seasons: Vec<_> = title.seasons.iter().map(|s| (s.number, s.name.as_str(), s.can_request, s.ticked)).collect();
    assert_eq!(seasons, [(1, "Season 1", false, false), (2, "Season 2", true, true)]);
    assert_eq!(title.seasons.iter().map(|s| s.stand).collect::<Vec<_>>(), [Stand::InLibrary, Stand::Missing]);
    assert_eq!(title.seasons[1].poster_url.as_deref(), Some("https://image.tmdb.org/t/p/w342/two.jpg"));
    // Its qualities didn't load, so there is only the default.
    assert_eq!(title.qualities.iter().map(|q| q.profile).collect::<Vec<_>>(), [0]);

    let on_seerr = |missing: &str| Ok(Some(LibraryOnSeerr { id: "tv:1399".into(), missing: missing.into(), waiting: String::new() }));
    assert_eq!(app.library_on_seerr("s9".into()).await, on_seerr("Request 1 missing season"));
    app.set_seerr_settings(SeerrSettings { in_library: false, seasons: 3, ..Default::default() }).unwrap();
    assert_eq!(app.library_on_seerr("s9".into()).await, on_seerr(""));
    assert!(app.seerr_title("tv:1399".into(), String::new(), None).await.unwrap().seasons.iter().all(|s| !s.ticked));

    // Looking at a show again sends its request first.
    app.request_title("tv:1399".into(), "Thrones".into(), vec![2], None, 60, None).unwrap();
    app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title");
    assert_eq!(requests_to(&server).await.len(), 1);
    // From here on it stands as Seerr says.
    app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title");
    assert!(app.seerr().requested.is_empty());
}

/// The page of a show whose first `there` seasons are in the library, and its
/// window to request it: of its four, Seerr hasn't found any there yet.
async fn a_show_seerr_has_not_found(there: u32) -> (LibraryOnSeerr, SeerrTitle) {
    let (jellyfin, app) = signed_in().await;
    let show = json!({ "Id": "s9", "Name": "ALF", "Type": "Series", "ProviderIds": { "Tmdb": "1399" } });
    let seasons: Vec<Value> = (1..=there).map(|n| json!({ "Id": format!("n{n}"), "Type": "Season", "SeriesId": "s9", "IndexNumber": n })).collect();
    Mock::given(path("/Items"))
        .and(wiremock::matchers::query_param("includeItemTypes", "Season"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "TotalRecordCount": there, "Items": seasons })))
        .with_priority(1)
        .mount(&jellyfin)
        .await;
    answer(&jellyfin, "GET", "/Items", json!({ "Items": [show], "TotalRecordCount": 1 })).await;
    answer(&jellyfin, "GET", "/Items/s9", show).await;
    let server = seerr_server().await;
    let listed: Vec<Value> = (1..=4).map(|n| json!({ "airDate": "1986-09-22", "episodeCount": 25, "seasonNumber": n })).collect();
    answer(&server, "GET", "/api/v1/tv/1399", json!({ "id": 1399, "name": "ALF", "seasons": listed })).await;
    connect(&app, &server).await;
    let on_page = app.library_on_seerr("s9".into()).await.unwrap().expect("on Seerr");
    (on_page, app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title"))
}

#[tokio::test]
async fn seasons_the_library_has_are_not_missing_before_seerr_finds_them() {
    let (on_page, title) = a_show_seerr_has_not_found(3).await;
    assert_eq!(on_page.missing, "Request 1 missing season");
    assert_eq!(title.seasons.iter().map(|s| s.can_request).collect::<Vec<_>>(), [false, false, false, true]);
    assert_eq!((title.stand, title.library_id.as_deref()), (Stand::Partial, Some("s9")));

    let (on_page, title) = a_show_seerr_has_not_found(4).await;
    assert_eq!(on_page.missing, "");
    assert_eq!((title.stand, title.can_request), (Stand::InLibrary, false));
}

#[tokio::test]
async fn requests_are_listed_and_can_be_deleted() {
    let server = seerr_server().await;
    let film = json!({ "id": 3, "type": "movie", "status": 1, "requestedBy": { "id": 7, "displayName": "Mia" },
        "media": { "tmdbId": 550, "mediaType": "movie", "status": 2 } });
    let list = |films: Vec<&Value>| json!({ "pageInfo": { "results": films.len() }, "results": films });
    Mock::given(method("GET"))
        .and(path("/api/v1/request"))
        .respond_with(ResponseTemplate::new(200).set_body_json(list(vec![&film])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    answer(&server, "GET", "/api/v1/request", list(vec![])).await;
    answer(&server, "GET", "/api/v1/movie/550", json!({ "id": 550, "title": "Fight Club" })).await;
    Mock::given(method("DELETE")).and(path("/api/v1/request/3")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert!(app.load_seerr_requests(false).await.is_err(), "not connected");
    let ear = connect(&app, &server).await;
    app.load_seerr_requests(false).await.expect("load");
    until("the title", async || app.seerr_requests().rows.iter().all(|r| r.title == "Fight Club")).await;
    let shown = app.seerr_requests();
    assert!(shown.loaded && shown.has_others && !shown.has_more);
    let row = &shown.rows[0];
    assert_eq!((row.title_id.as_str(), row.status.as_str(), row.can_answer, row.can_delete), ("movie:550", "waiting", true, true));

    let before = app.seerr().changes;
    app.change_request(3, RequestChange::Delete).await;
    assert_eq!(ear.words(), ["Deleted the request for Fight Club"]);
    assert!(app.seerr_requests().rows.is_empty());
    assert!(app.seerr().changes > before);
    app.change_request(99, RequestChange::Approve).await;
}

#[tokio::test]
async fn a_request_is_answered_from_its_titles_window() {
    let server = seerr_server().await;
    let mut show = show("Thrones");
    let request = |status| json!({ "id": 3, "status": status, "createdAt": "2026-12-20T18:04:05.000Z", "seasons": [{ "seasonNumber": 2 }], "requestedBy": { "id": 7, "displayName": "Sam" } });
    show["mediaInfo"]["requests"] = json!([request(1)]);
    Mock::given(path("/api/v1/tv/1399")).respond_with(ResponseTemplate::new(200).set_body_json(&show)).up_to_n_times(1).mount(&server).await;
    show["mediaInfo"]["requests"] = json!([request(2)]);
    answer(&server, "GET", "/api/v1/tv/1399", show).await;
    answer(&server, "POST", "/api/v1/request/3/approve", json!({})).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;

    let open = async || app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title").rows;
    let rows = open().await;
    let told: Vec<_> = rows.iter().map(|r| (r.season, r.name.as_str(), r.detail.as_str(), r.status.as_str())).collect();
    assert_eq!(told[1], (None, "Season 2", "by Sam", "Waiting"));
    assert!(rows[0].request.is_none() && rows[1].request.as_ref().is_some_and(|r| r.id == 3 && r.can_answer));
    // The list of requests was never read, and needn't be.
    app.change_title_request("tv:1399".into(), "Thrones".into(), 3, RequestChange::Approve).await;
    assert_eq!(ear.words(), ["Approved Thrones"]);
    let after = open().await;
    assert_eq!((after[1].status.as_str(), after[1].request.as_ref().map(|r| (r.can_answer, r.can_delete))), ("Requested", Some((false, true))));
}

#[tokio::test]
async fn a_season_whose_request_failed_says_so() {
    let server = seerr_server().await;
    let mut show = show("Thrones");
    show["mediaInfo"]["requests"] = json!([{ "id": 3, "status": 4, "seasons": [{ "seasonNumber": 2 }], "requestedBy": { "id": 8, "displayName": "Sam" } }]);
    answer(&server, "GET", "/api/v1/tv/1399", show).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    let title = app.seerr_title("tv:1399".into(), String::new(), None).await.expect("title");
    let told: Vec<_> = title.seasons.iter().map(|s| (s.status.as_str(), s.stand, s.can_request)).collect();
    assert_eq!(told, [("In library", Stand::InLibrary, false), ("Failed", Stand::Requested, false)]);
    assert_eq!(title.rows.iter().map(|r| r.failed).collect::<Vec<_>>(), [false, true]);
    assert_eq!(title.year, "2011");
}

#[tokio::test]
async fn a_request_someone_else_answered_says_so() {
    let server = seerr_server().await;
    let film = json!({ "id": 3, "type": "movie", "status": 1, "media": { "tmdbId": 550, "mediaType": "movie", "status": 2 } });
    answer(&server, "GET", "/api/v1/request", json!({ "pageInfo": { "results": 1 }, "results": [film] })).await;
    answer(&server, "GET", "/api/v1/movie/550", json!({ "id": 550, "title": "Fight Club" })).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request/3/approve"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({ "message": "Only pending requests can be approved or declined." })))
        .mount(&server)
        .await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.load_seerr_requests(false).await.expect("load");
    until("the title", async || app.seerr_requests().rows[0].title == "Fight Club").await;
    app.change_request(3, RequestChange::Approve).await;
    let said: Vec<(String, bool)> = ear.said.lock().unwrap().iter().map(|(m, error, _)| (m.clone(), *error)).collect();
    assert_eq!(said, [("The request for Fight Club was already answered".to_string(), false)]);
}

#[tokio::test]
async fn deleting_a_request_leaves_the_shows_others() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    let of = |id: u32, season: u32| json!({ "id": id, "type": "tv", "status": 2, "seasons": [{ "seasonNumber": season }],
        "media": { "tmdbId": 1399, "mediaType": "tv", "status": 3 } });
    answer(&server, "GET", "/api/v1/request", json!({ "pageInfo": { "results": 2 }, "results": [of(4, 3), of(3, 2)] })).await;
    answer(&server, "GET", "/api/v1/tv/1399", show("Thrones")).await;
    for id in [3, 4] {
        Mock::given(method("DELETE")).and(path(format!("/api/v1/request/{id}"))).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    }
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    for season in [2, 3] {
        app.request_title("tv:1399".into(), "Thrones".into(), vec![season], None, 0, None).expect("request");
        until("sending", async || all_answered(&app)).await;
    }
    app.load_seerr_requests(false).await.expect("load");
    app.change_request(3, RequestChange::Delete).await;
    assert_eq!(app.seerr().requested, ["tv:1399", "tv:1399/3"]);
    app.load_seerr_requests(false).await.expect("load");
    app.change_request(4, RequestChange::Delete).await;
    assert_eq!(app.seerr().requested, Vec::<String>::new());
}

#[tokio::test]
async fn a_blocked_title_is_not_offered_again() {
    let server = seerr_server().await;
    let blocked = ResponseTemplate::new(403).set_body_json(json!({ "message": "This media is blocklisted." }));
    Mock::given(method("POST")).and(path("/api/v1/request")).respond_with(blocked).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("movie:550".into(), "Fight Club".into(), vec![], None, 0, None).expect("request");
    until("failing", async || ear.said.lock().expect("lock").iter().any(|(_, error, _)| *error)).await;
    let said = ear.said.lock().expect("lock").iter().find(|(_, error, _)| *error).cloned().expect("said");
    assert_eq!(said.0, "Fight Club is on Seerr's blocklist, so it can't be requested");
    assert!(said.2.is_none());
    assert!(app.seerr().requested.is_empty());
}

#[tokio::test]
async fn trying_again_beside_another_request_says_why_not() {
    let server = seerr_server().await;
    Mock::given(method("POST")).and(path("/api/v1/request")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;
    app.request_title("tv:1399".into(), "Thrones".into(), vec![2], None, 0, None).expect("request");
    until("failing", async || all_answered(&app) && ear.last_offer().label == "Try Again").await;
    let again = ear.last_offer();
    app.request_title("tv:1399".into(), "Thrones".into(), vec![3], None, 60, None).expect("request");
    app.take_offer(again.id);
    assert_eq!(ear.words().last().unwrap(), "Your last request for Thrones is still on its way to Seerr. Try again in a moment.");
}

#[tokio::test]
async fn a_title_seerr_did_not_name_is_read_with_the_next_load() {
    let server = seerr_server().await;
    let film = json!({ "id": 3, "type": "movie", "status": 1, "requestedBy": { "id": 7, "displayName": "Mia" },
        "media": { "tmdbId": 550, "mediaType": "movie", "status": 2 } });
    answer(&server, "GET", "/api/v1/request", json!({ "pageInfo": { "results": 1 }, "results": [film] })).await;
    let named = || Mock::given(method("GET")).and(path("/api/v1/movie/550"));
    named().respond_with(ResponseTemplate::new(503)).up_to_n_times(1).mount(&server).await;
    named().respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 550, "title": "Fight Club" }))).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    app.load_seerr_requests(false).await.expect("load");
    until("the failure", async || app.seerr_requests().again.is_some()).await;
    let again = app.seerr_requests().again.unwrap();
    assert_eq!((again.pauses[0], again.pauses.last()), (5, Some(&60)));
    app.load_seerr_requests(false).await.expect("load");
    until("the title", async || app.seerr_requests().rows[0].title == "Fight Club").await;
    assert_eq!(app.seerr_requests().again, None);
}

#[tokio::test]
async fn only_what_can_pass_is_asked_for_again() {
    let server = seerr_server().await;
    let title = |id: u64, status| Mock::given(method("GET")).and(path(format!("/api/v1/movie/{id}"))).respond_with(ResponseTemplate::new(status));
    title(1, 503).mount(&server).await;
    title(2, 404).mount(&server).await;
    answer(&server, "GET", "/api/v1/service/radarr", json!([])).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    let failure = async |id: &str| match app.seerr_title(id.into(), String::new(), None).await {
        Err(Error::Failed { message, again, .. }) => (message.ends_with(" Kuragari keeps trying."), again.is_some()),
        other => panic!("{other:?}"),
    };
    assert_eq!(failure("movie:1").await, (true, true));
    assert_eq!(failure("movie:2").await, (false, false));
}

#[tokio::test]
async fn searching_needs_two_letters_and_a_connection() {
    let server = seerr_server().await;
    answer(&server, "GET", "/api/v1/search", json!({ "page": 1, "totalPages": 1, "totalResults": 2, "results": [
        { "id": 550, "mediaType": "movie", "title": "Fight Club", "releaseDate": "1999-10-15", "posterPath": "/p.jpg" },
        { "id": 9, "mediaType": "tv", "name": "Fighters", "mediaInfo": { "status": 5 } }
    ] })).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert!(app.search_seerr("fight".into()).await.is_err());
    connect(&app, &server).await;
    assert_eq!(app.search_seerr(" f ".into()).await, Ok(SeerrFound { cards: vec![], note: String::new() }));
    let found = app.search_seerr("fight".into()).await.expect("search");
    let seen: Vec<_> = found.cards.iter().map(|c| (c.card.id.as_str(), c.card.subtitle.as_str(), c.stand)).collect();
    assert_eq!(seen, [("movie:550", "Movie · 1999", Stand::Missing), ("tv:9", "Series", Stand::InLibrary)]);
}

#[tokio::test]
async fn without_a_service_a_title_has_no_page_there() {
    let (_server, app) = signed_in().await;
    assert_eq!(app.seerr_pages("tv:1396".into()).await.unwrap(), []);
    assert!(app.seerr_pages("al:1".into()).await.is_err());
}

/// Seerr still answers, but has nothing there: that alone would be an empty page.
#[tokio::test]
async fn a_day_that_cannot_be_loaded_leaves_the_calendar_as_it_was() {
    let (server, app) = signed_in().await;
    let seerr = seerr_server().await;
    answer(&seerr, "GET", "/api/v1/request", json!({ "pageInfo": { "pages": 0, "results": 0 }, "results": [] })).await;
    connect(&app, &seerr).await;
    let nothing = json!({ "Items": [], "TotalRecordCount": 0 });
    answer(&server, "GET", "/Shows/Upcoming", nothing.clone()).await;
    answer(&server, "GET", "/Items", nothing).await;
    app.open_calendar(None, false).await.expect("open");
    let before = app.calendar().expect("loaded");
    assert_eq!((before.failed.as_str(), before.missing.as_slice()), ("", ["AniList".to_owned()].as_slice()));

    server.reset().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(503)).mount(&server).await;
    match app.open_calendar(Some(before.today + 400), false).await {
        Err(Error::Failed { message, .. }) => assert!(message.contains("Jellyfin"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(app.calendar(), Some(before));
}

#[test]
fn where_it_streams_is_one_line() {
    let all = |names: &[&str]| vec![Streams { country: "DE".into(), names: names.iter().map(|&n| n.into()).collect() }];
    assert_eq!(streams_in(&all(&["Netflix"]), "de"), "On Netflix");
    assert_eq!(streams_in(&all(&["Netflix", "Max"]), "DE"), "On Netflix and Max");
    assert_eq!(streams_in(&all(&["Netflix", "Max", "Joyn", "RTL"]), "DE"), "On Netflix, Max and 2 more");
    assert_eq!(streams_in(&all(&[]), "DE"), "");
    assert_eq!(streams_in(&all(&["Netflix"]), "US"), "");
}

#[tokio::test]
async fn a_title_has_a_page_on_seerrs_site() {
    let (_jellyfin, app) = signed_in().await;
    assert_eq!(app.seerr_web_page("tv:1396".into()).await.unwrap(), None, "not connected");
    let server = seerr_server().await;
    connect(&app, &server).await;
    assert_eq!(app.seerr_web_page("tv:1396".into()).await.unwrap(), Some(format!("{}/tv/1396", server.uri())));
    // One whose page wasn't opened.
    assert_eq!(app.seerr_web_page("al:5".into()).await.unwrap(), None);
}

/// Hears what can't be reached.
#[derive(Default)]
struct Reaches(Mutex<Vec<crate::Party>>);

impl crate::ReachListener for Reaches {
    fn changed(&self, away: Vec<crate::Party>, _online: bool) {
        *self.0.lock().unwrap() = away;
    }
}

#[tokio::test]
async fn a_seerr_that_goes_away_is_noticed_and_so_is_its_return() {
    let (_jellyfin, app) = signed_in().await;
    let server = seerr_server().await;
    let heard = Arc::new(Reaches::default());
    app.watch_reach(heard.clone());
    connect(&app, &server).await;
    let before = app.seerr();
    // A proxy in front of it answers.
    server.reset().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(502)).mount(&server).await;
    assert!(app.search_seerr("fight".into()).await.is_err());
    until("it is away", async || *heard.0.lock().unwrap() == [crate::Party::Seerr]).await;
    assert_eq!((app.seerr().connected, app.seerr().label), (true, "Seerr can't be reached right now".into()));
    server.reset().await;
    is_there(&server).await;
    until("it is back", async || {
        app.resume_seerr();
        heard.0.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(app.seerr().label, before.label);
    assert!(app.seerr().changes > before.changes, "pages load again");
}

#[tokio::test]
async fn a_season_is_requested_without_the_others() {
    let server = seerr_server().await;
    takes_requests(&server).await;
    let season = |n| json!({ "id": n, "seasonNumber": n, "name": format!("Season {n}"), "episodeCount": 12, "airDate": "2024-10-04" });
    let known = json!({ "status": 3, "seasons": [{ "seasonNumber": 1, "status": 3, "status4k": 1 }], "requests": [] });
    answer(&server, "GET", "/api/v1/tv/7", json!({ "id": 7, "name": "Dusk", "seasons": [season(1), season(2)], "mediaInfo": known })).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let ear = connect(&app, &server).await;

    // Requested elsewhere: only that season is.
    let show = app.seerr_title("tv:7".into(), String::new(), None).await.expect("title");
    assert!(!show.seasons[0].can_request && show.seasons[1].can_request, "{:?}", show.seasons);
    assert_eq!(app.seerr().requested, ["tv:7/1"]);

    app.request_title("tv:7".into(), "Dusk".into(), vec![2], None, 60, Some("al:9".into())).unwrap();
    assert_eq!(app.seerr().requested, ["al:9", "tv:7", "tv:7/1", "tv:7/2"]);
    app.take_offer(ear.last_offer().id);
    assert_eq!(app.seerr().requested, ["tv:7/1"], "Undo takes back only what it added");
}

/// Episode 9 of 10 of a show whose second season isn't on the server, half
/// watched.
async fn near_the_end(next_season: u8) -> (MockServer, MockServer, Arc<Kuragari>, Arc<Ear>, Arc<crate::Playback>) {
    let (server, app) = signed_in().await;
    for at in ["", "/Progress", "/Stopped"] {
        answer(&server, "POST", &format!("/Sessions/Playing{at}"), json!({})).await;
    }
    answer(&server, "GET", "/Items/nine", json!({
        "Id": "nine", "Name": "Nine", "Type": "Episode", "SeriesId": "show", "SeriesName": "Dusk", "RunTimeTicks": 6_000_000_000i64,
        "ParentIndexNumber": 1, "IndexNumber": 9, "PremiereDate": "2026-02-26T00:00:00Z"
    }))
    .await;
    answer(&server, "POST", "/Items/nine/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{ "Id": "nine", "SupportsDirectPlay": true, "Container": "mkv", "MediaStreams": [{ "Index": 0, "Type": "Video" }] }]
    }))
    .await;
    answer(&server, "GET", "/Items/show", json!({
        "Id": "show", "Name": "Dusk", "Type": "Series", "ProviderIds": { "Tmdb": "50" }, "ImageTags": { "Primary": "p1" }
    }))
    .await;
    answer(&server, "GET", "/Shows/show/Seasons", json!({ "Items": [{ "Id": "s1", "Type": "Season", "IndexNumber": 1 }] })).await;
    let seerr = seerr_server().await;
    takes_requests(&seerr).await;
    answer(&seerr, "GET", "/api/v1/tv/50", json!({ "id": 50, "name": "Dusk", "seasons": [
        { "seasonNumber": 1, "episodeCount": 10, "airDate": "2026-01-01" }, { "seasonNumber": 2, "episodeCount": 8, "airDate": "2026-06-01" }
    ] }))
    .await;
    answer(&seerr, "GET", "/api/v1/tv/50/season/1", json!({ "episodes": [
        { "episodeNumber": 9, "airDate": "2026-02-26" }, { "episodeNumber": 10, "airDate": "2026-03-05" }
    ] }))
    .await;
    let ear = connect(&app, &seerr).await;
    app.set_seerr_settings(SeerrSettings { next_season, ..Default::default() }).unwrap();
    let playback = app.play("nine".into(), true).await.expect("play");
    playback.clone().report(400.0, 600.0, false, None, None);
    (server, seerr, app, ear, playback)
}

#[tokio::test]
async fn the_next_season_is_offered_over_the_end_and_then_on_a_card() {
    let (_server, seerr, app, ear, playback) = near_the_end(1).await;
    until("the message", async || {
        let offered = playback.offer_next_season();
        assert_eq!(offered, !ear.words().is_empty());
        offered
    })
    .await;
    assert_eq!(ear.words(), ["1 episode left in Season 1"]);
    assert_eq!(ear.last_offer().label, "Request Season 2");
    playback.stop(600.0, 600.0).await.expect("stop");
    let card = ear.season.lock().unwrap().clone().expect("a card");
    assert_eq!((card.show, card.season, card.title.as_str()), (50, 2, "Request Season 2 of Dusk?"));
    assert!(card.poster_url.is_some_and(|url| url.contains("p1")));

    app.undo_lasts(0);
    app.take_offer(ear.last_offer().id);
    assert_eq!(*ear.season.lock().unwrap(), None);
    until("sending", async || !requests_to(&seerr).await.is_empty()).await;
    app.answer_season(50, 2, true);
    assert_eq!(requests_to(&seerr).await, [json!({ "mediaType": "tv", "mediaId": 50, "seasons": [2] })]);
    assert!(ear.words().contains(&"Requested Dusk Season 2".into()));
}

#[tokio::test]
async fn automatic_requests_the_next_season_with_undo() {
    let (_server, _seerr, app, ear, playback) = near_the_end(2).await;
    playback.stop(600.0, 600.0).await.expect("stop");
    until("the request", async || !ear.words().is_empty()).await;
    assert_eq!((ear.words(), ear.last_offer().label.as_str()), (vec!["Requested Dusk Season 2".to_string()], "Undo"));
    assert_eq!(app.seerr().requested, ["tv:50", "tv:50/2"]);
    assert_eq!(*ear.season.lock().unwrap(), None);
}

#[tokio::test]
async fn a_movies_failed_request_is_in_the_way_of_another() {
    let server = seerr_server().await;
    let of = |status: u32, is_4k: bool| json!({ "id": 7, "status": status, "is4k": is_4k, "type": "movie", "requestedBy": { "id": 1 } });
    let movie = |id: u32, request: Value| json!({ "id": id, "title": "Big", "mediaInfo": { "status": 1, "requests": [request] } });
    answer(&server, "GET", "/api/v1/movie/1", movie(1, of(4, false))).await;
    answer(&server, "GET", "/api/v1/movie/2", movie(2, of(4, true))).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    connect(&app, &server).await;
    let failed = app.seerr_title("movie:1".into(), String::new(), None).await.expect("title");
    assert!(!failed.can_request && failed.rows[0].request.is_some());
    assert_eq!(failed.note, "It was requested before, and that failed. It can be sent again.");
    assert!(app.seerr_title("movie:2".into(), String::new(), None).await.expect("title").can_request);
}

#[test]
fn an_entry_stands_as_its_own_season_does() {
    let season = |number, stand| SeerrSeason { number, name: String::new(), detail: String::new(), status: String::new(), poster_url: None, stand, can_request: stand == Stand::Missing, ticked: false };
    let seasons = [season(1, Stand::InLibrary), season(2, Stand::Requested), season(3, Stand::Missing)];
    let of = |number, there| Wish::Season { number, part: None, there };
    for (wish, stand) in [
        (Wish::First, Stand::InLibrary),
        (of(1, Some(false)), Stand::Partial),
        (of(2, None), Stand::Requested),
        // Another season of the show being requested says nothing of it.
        (of(3, None), Stand::Missing),
        (of(4, None), Stand::Missing),
        (Wish::NotYet("Season 4".into()), Stand::Missing),
        (Wish::Unclear, Stand::Missing),
    ] {
        assert_eq!(own_stand(&wish, &seasons), Some(stand), "{wish:?}");
    }
    assert_eq!(own_stand(&Wish::Unclear, &seasons[..2]), None, "whichever it is, it's there or requested");
}

#[tokio::test]
async fn an_account_that_may_not_request_is_told_apart_from_nothing_left() {
    // 2 is an admin's, 0 may only look.
    for (permissions, may, status, can) in [(0, false, 1, false), (2, true, 3, false), (2, true, 1, true)] {
        let server = MockServer::builder().listener(std::net::TcpListener::bind("127.0.0.1:0").unwrap()).start().await;
        answer(&server, "GET", "/api/v1/status", json!({ "version": "2.7.3" })).await;
        answer(&server, "GET", "/api/v1/auth/me", json!({ "id": 1, "displayName": "mika", "permissions": permissions })).await;
        answer(&server, "GET", "/api/v1/movie/1", json!({ "id": 1, "title": "Big", "mediaInfo": { "status": status, "requests": [] } })).await;
        let (store, secrets) = fresh();
        let app = launch(&store, &secrets);
        connect(&app, &server).await;
        let film = app.seerr_title("movie:1".into(), String::new(), None).await.expect("title");
        assert_eq!((film.may_request, film.can_request, film.own_stand), (may, can, None), "{permissions} {status}");
    }
}
