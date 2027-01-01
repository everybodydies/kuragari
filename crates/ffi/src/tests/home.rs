//! Which rows Home shows.

use serde_json::json;
use wiremock::matchers::{path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{answer, fresh, launch, signed_in};
use crate::Kuragari;

async fn films_and_shows(server: &MockServer) {
    let item = |id: &str| json!({ "Id": id, "Name": id, "Type": "Movie" });
    let list = |ids: &[&str]| json!({ "Items": ids.iter().map(|i| item(i)).collect::<Vec<_>>(), "TotalRecordCount": ids.len() });
    Mock::given(path_regex("(?i)views"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [
            { "Id": "a", "Name": "Films", "Type": "CollectionFolder", "CollectionType": "movies" },
            { "Id": "b", "Name": "Shows", "Type": "CollectionFolder", "CollectionType": "tvshows" }
        ] })))
        .mount(server)
        .await;
    Mock::given(path_regex("(?i)resume")).respond_with(ResponseTemplate::new(200).set_body_json(list(&["half"]))).mount(server).await;
    answer(server, "GET", "/Shows/NextUp", list(&["half", "next"])).await;
    Mock::given(path_regex("/Items/Latest$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([item("new")])))
        .mount(server)
        .await;
    Mock::given(path_regex("/Items$")).respond_with(ResponseTemplate::new(200).set_body_json(list(&["loved"]))).with_priority(9).mount(server).await;
}

async fn loaded(app: &Kuragari) -> Vec<String> {
    app.home(None).await.expect("home").rows.into_iter().map(|r| r.key).collect()
}

fn listed(app: &Kuragari) -> Vec<String> {
    app.home_settings().rows.into_iter().map(|r| r.key).collect()
}

#[tokio::test]
async fn rows_that_are_off_are_not_asked_for() {
    let (server, app) = signed_in().await;
    films_and_shows(&server).await;
    assert_eq!(loaded(&app).await, ["continue", "next-up", "favourites", "latest:a", "latest:b"]);
    assert!(!app.home_settings().custom);
    app.set_home_row("latest:a".into(), false).expect("off");
    app.set_home_row("favourites".into(), false).expect("off");
    let asked = |requests: Vec<wiremock::Request>| requests.iter().filter(|r| r.url.path().ends_with("/Latest") || r.url.path() == "/Items").count();
    let before = asked(server.received_requests().await.expect("recording"));
    assert_eq!(loaded(&app).await, ["continue", "next-up", "latest:b"]);
    assert_eq!(asked(server.received_requests().await.expect("recording")) - before, 1);
    // Still listed, to turn it back on.
    let settings = app.home_settings();
    assert!(settings.custom && settings.rows.iter().any(|r| r.key == "latest:a" && r.title == "Recently Added in Films" && !r.shown));
}

#[tokio::test]
async fn next_up_has_what_is_in_progress_without_its_own_row() {
    let (server, app) = signed_in().await;
    films_and_shows(&server).await;
    let next = async || app.home(None).await.expect("home").rows.iter().find(|r| r.key == "next-up").expect("next up").cards.len();
    assert_eq!(next().await, 1);
    app.set_home_row("continue".into(), false).expect("off");
    assert_eq!(next().await, 2);
}

#[tokio::test]
async fn a_row_that_fails_stays_as_it_shows() {
    let server = super::server().await;
    films_and_shows(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(server.uri(), "demo".into(), "demo".into()).await.expect("sign in");
    let before = app.home(None).await.expect("home");
    assert!(!before.kept);
    let fails = async |at: &str, status: u16| {
        Mock::given(path_regex(at)).respond_with(ResponseTemplate::new(status)).with_priority(1).mount(&server).await;
    };
    let again = async || app.home(Some(before.clone())).await.expect("home");
    // Favourites and both libraries. No use asking for them again, so what
    // did load is kept for the next start, and nothing else.
    fails("/Items$", 400).await;
    fails("/Items/Latest$", 400).await;
    let now = again().await;
    assert_eq!((&now.rows, &now.heroes, now.kept), (&before.rows, &before.heroes, true));
    let keys = |h: &crate::Home| h.rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>();
    assert_eq!(app.last_home().map(|l| keys(&l.home)).expect("kept"), ["continue", "next-up"]);
    // Nothing shows yet.
    let first = app.home(None).await.expect("home");
    assert_eq!((keys(&first), first.kept), (vec!["continue".to_string(), "next-up".into()], false));

    fails("(?i)resume$", 500).await;
    let now = again().await;
    assert_eq!((&now.rows, &now.heroes), (&before.rows, &before.heroes), "once in Continue Watching, not in Next Up too");
    assert!(now.again.is_some(), "asked for again");

    // Turned off while they fail: they go.
    app.set_home_row("latest:a".into(), false).expect("off");
    app.set_home_row("favourites".into(), false).expect("off");
    assert_eq!(keys(&again().await), ["continue", "next-up", "latest:b"]);
}

/// Films and shows that weren't watched, while there is nothing to go on with.
#[tokio::test]
async fn new_titles_fill_an_empty_banner() {
    let (server, app) = signed_in().await;
    let empty = json!({ "Items": [], "TotalRecordCount": 0 });
    for at in ["(?i)views$", "(?i)resume$", "/Items$"] {
        Mock::given(path_regex(at)).respond_with(ResponseTemplate::new(200).set_body_json(&empty)).mount(&server).await;
    }
    let new = json!({ "Items": [{ "Id": "film", "Name": "film", "Type": "Movie" }, { "Id": "show", "Name": "show", "Type": "Series" }], "TotalRecordCount": 2 });
    Mock::given(path_regex("/Items$"))
        .and(query_param("includeItemTypes", "Movie,Series"))
        .and(query_param("filters", "IsUnplayed"))
        .and(query_param("sortBy", "DateCreated"))
        .respond_with(ResponseTemplate::new(200).set_body_json(new))
        .with_priority(1)
        .mount(&server)
        .await;
    let banner = async || app.home(None).await.expect("home").heroes.into_iter().map(|h| h.id).collect::<Vec<_>>();
    // Next Up doesn't answer: there may be something in it.
    Mock::given(path_regex("/Shows/NextUp$")).respond_with(ResponseTemplate::new(500)).up_to_n_times(1).with_priority(1).mount(&server).await;
    answer(&server, "GET", "/Shows/NextUp", empty).await;
    assert!(banner().await.is_empty());
    assert_eq!(banner().await, ["film", "show"]);
    app.set_home_banner(false).expect("off");
    assert!(banner().await.is_empty());
}

#[tokio::test]
async fn the_order_and_the_banner_are_kept() {
    let (server, app) = signed_in().await;
    films_and_shows(&server).await;
    assert_eq!(app.home(None).await.expect("home").heroes.len(), 1);
    app.move_home_row("latest:b".into(), "continue".into()).expect("move");
    app.set_home_banner(false).expect("banner");
    assert_eq!(listed(&app)[..3], ["latest:b", "continue", "next-up"]);
    assert!(app.home(None).await.expect("home").heroes.is_empty());
    app.reset_home_rows().expect("reset");
    assert_eq!(listed(&app)[..4], ["continue", "next-up", "airing", "favourites"]);
    let settings = app.home_settings();
    assert!(!settings.custom && !settings.banner, "the banner isn't a row");
}

#[tokio::test]
async fn seerrs_old_switch_turns_its_rows_off_once() {
    let (store, secrets) = fresh();
    store.set("seerr.settings", &json!({ "on_home": false, "in_search": true })).expect("save");
    let app = launch(&store, &secrets);
    let seerr = |app: &Kuragari| app.home_settings().rows.iter().filter(|r| r.seerr && r.shown).count();
    assert_eq!(seerr(&app), 0);
    app.reset_home_rows().expect("reset");
    assert_ne!(seerr(&launch(&store, &secrets)), 0);
}

#[tokio::test]
async fn another_account_doesnt_see_the_last_ones_libraries() {
    let (server, app) = signed_in().await;
    films_and_shows(&server).await;
    app.home(None).await.expect("home");
    assert!(listed(&app).contains(&"latest:a".to_string()));
    let _ = app.sign_out().await;
    assert!(!listed(&app).iter().any(|k| k.starts_with("latest:")));
}

#[tokio::test]
async fn the_last_home_is_there_after_a_restart_and_gone_after_signing_out() {
    let server = super::server().await;
    films_and_shows(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(server.uri(), "demo".into(), "demo".into()).await.expect("sign in");
    assert_eq!(app.last_home(), None);
    let home = app.home(None).await.expect("home");

    let app = launch(&store, &secrets);
    assert_eq!(app.last_home(), None, "nobody is signed in yet");
    app.restore().await.expect("restore");
    let last = app.last_home().expect("the last Home");
    assert_eq!(last.home, home);
    assert!(last.at.elapsed().expect("before now").as_secs() < 60);
    // The libraries' rows can be drawn before the server has answered.
    let listed = listed(&app);
    assert!(home.rows.iter().all(|r| listed.contains(&r.key)), "{listed:?}");

    // One with a row missing isn't kept in place of a whole one.
    server.reset().await;
    Mock::given(path_regex("(?i)resume")).respond_with(ResponseTemplate::new(500)).with_priority(1).mount(&server).await;
    films_and_shows(&server).await;
    assert_ne!(app.home(None).await.expect("home"), home);
    assert_eq!(app.last_home().map(|l| l.home), Some(home));

    app.sign_out().await.expect("sign out");
    assert!(store.cache_get_with_age("home.last.s1:u1").expect("store").is_none());
}

#[tokio::test]
async fn an_episodes_card_knows_its_shows_backdrop() {
    let (server, app) = signed_in().await;
    let episode = json!({ "Id": "e1", "Name": "Undercurrent", "Type": "Episode", "SeriesId": "s", "SeriesName": "Meridian",
        "ImageTags": { "Primary": "still" }, "ParentBackdropItemId": "s", "ParentBackdropImageTags": ["wall"] });
    // This season has a backdrop of its own, and the other show none.
    let season = json!({ "Id": "e2", "Name": "Ebb", "Type": "Episode", "SeriesId": "s", "SeriesPrimaryImageTag": "poster",
        "ImageTags": { "Primary": "still" }, "ParentBackdropItemId": "s-2", "ParentBackdropImageTags": ["other"] });
    let bare = json!({ "Id": "e3", "Name": "Flood", "Type": "Episode", "SeriesId": "t", "SeriesPrimaryImageTag": "poster",
        "ImageTags": { "Primary": "still" } });
    let film = json!({ "Id": "m1", "Name": "Tides", "Type": "Movie", "BackdropImageTags": ["sea"] });
    Mock::given(path_regex("(?i)resume"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [episode, season, bare, film], "TotalRecordCount": 4 })))
        .with_priority(1)
        .mount(&server)
        .await;
    films_and_shows(&server).await;
    let rows = app.home(None).await.expect("home").rows;
    let cards = &rows.iter().find(|r| r.key == "continue").expect("continue watching").cards;
    assert!(cards[0].still);
    assert!(cards[0].image_url.as_deref().is_some_and(|url| url.contains("/Items/e1/Images/Primary")));
    let behind = |at: usize, what: &str| cards[at].backdrop_url.as_deref().is_some_and(|url| url.contains(what));
    assert!(behind(0, "/Items/s/Images/Backdrop"));
    assert!(behind(1, "/Items/s/Images/Primary"));
    assert!(behind(2, "/Items/t/Images/Primary"));
    assert_eq!(cards[3].backdrop_url, None);
}
