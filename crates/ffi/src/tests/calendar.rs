//! The Calendar against a stand-in Jellyfin server. AniList isn't connected
//! here; how its episodes join in is tested in `kuragari_core::calendar`.

use std::sync::atomic::AtomicU16;

use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param, query_param_contains};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::*;
use crate::seerr::tests::{connect, seerr_server};
use crate::tests::{answer, signed_in};

fn day(id: i32) -> String {
    core::date(id).strftime("%Y-%m-%dT00:00:00.0000000Z").to_string()
}

fn episode(id: &str, series: &str, date: i32, played: bool) -> Value {
    json!({
        "Id": id, "Name": format!("Name of {id}"), "Type": "Episode", "SeriesId": series, "SeriesName": format!("Show {series}"),
        "ParentIndexNumber": 1, "IndexNumber": 2, "PremiereDate": day(date), "UserData": { "Played": played }
    })
}

fn list(items: Vec<Value>) -> Value {
    json!({ "TotalRecordCount": items.len(), "Items": items })
}

/// A library whose episodes aired on `days`, as a Jellyfin server answers.
async fn airs(server: &MockServer, episodes: Vec<(i32, Value)>) {
    let asked_date = |r: &Request, name: &str| {
        let value = r.url.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.into_owned())?;
        kuragari_core::dates::day_of(&value).map(day_id)
    };
    let respond = move |r: &Request| {
        let from = asked_date(r, "minPremiereDate").unwrap_or(i32::MIN);
        let to = asked_date(r, "maxPremiereDate").unwrap_or(i32::MAX);
        let mut found: Vec<_> = episodes.iter().filter(|(d, _)| (from..=to).contains(d)).collect();
        found.sort_by_key(|(d, _)| *d);
        let descending = r.url.query().is_some_and(|q| q.contains("Descending"));
        if descending {
            found.reverse();
        }
        ResponseTemplate::new(200).set_body_json(list(found.into_iter().map(|(_, e)| e.clone()).collect()))
    };
    Mock::given(method("GET")).and(path("/Items")).and(query_param_contains("includeItemTypes", "Episode")).respond_with(respond).mount(server).await;
    answer(server, "GET", "/Shows/Upcoming", list(vec![])).await;
    answer(server, "GET", "/Items", list(vec![])).await;
}

/// The page after a load, or why that failed.
fn page(app: &Kuragari, loaded: Result<()>) -> CalendarPage {
    loaded.expect("load");
    app.calendar().expect("loaded")
}

fn shown(c: &CalendarPage) -> Vec<(i32, String)> {
    c.weeks.iter().flat_map(|w| &w.days).flat_map(|d| d.entries.iter().map(|e| (d.id, e.card.id.clone()))).collect()
}

#[tokio::test]
async fn weeks_go_on_to_the_next_that_has_something() {
    let (server, app) = signed_in().await;
    let now = today();
    // Nothing for months around today.
    airs(&server, vec![(now - 100, episode("old", "a", now - 100, true)), (now, episode("new", "a", now, false)), (now + 90, episode("far", "b", now + 90, false))]).await;
    let c = page(&app, app.open_calendar(None, false).await);
    assert_eq!(shown(&c), [(now, "new".to_owned())]);
    assert_eq!(c.weeks.len(), 5);
    assert!(c.weeks.iter().all(|w| w.days.len() == 7 && w.id == monday(w.id)));
    let days: Vec<_> = c.weeks.iter().flat_map(|w| &w.days).collect();
    assert!(days.windows(2).all(|d| d[1].id == d[0].id + 1));
    assert_eq!(days.iter().filter(|d| d.today).map(|d| d.id).collect::<Vec<_>>(), [now]);
    assert!(c.has_earlier && c.has_later);
    assert_eq!(c.missing, ["AniList", "Seerr"]);
    let entry = &days.iter().find(|d| d.today).unwrap().entries[0];
    assert_eq!((entry.card.title.as_str(), entry.card.subtitle.as_str(), entry.card.safe_subtitle.as_str()), ("Show a", "S1 · E2 · Name of new", "S1 · E2"));
    assert_eq!((entry.card.kind.as_str(), entry.status.as_str(), entry.status_label.as_str()), ("episode", "available", "In library"));

    let c = page(&app, app.more_calendar(false).await);
    assert_eq!(shown(&c), [(now, "new".to_owned()), (now + 90, "far".to_owned())]);
    assert!(!c.has_later && c.end_text.contains("on Jellyfin"), "{}", c.end_text);
    let c = page(&app, app.more_calendar(true).await);
    assert_eq!(shown(&c)[0], (now - 100, "old".to_owned()));
    assert!(!c.has_earlier);
    // There is nothing more to ask for.
    assert_eq!(page(&app, app.more_calendar(true).await), c);
}

#[tokio::test]
async fn opening_it_again_only_reads_what_was_watched() {
    let (server, app) = signed_in().await;
    let now = today();
    Mock::given(method("GET"))
        .and(path("/Items"))
        .and(query_param("ids", "new"))
        .respond_with(ResponseTemplate::new(200).set_body_json(list(vec![episode("new", "a", now, true)])))
        .with_priority(1)
        .mount(&server)
        .await;
    airs(&server, vec![(now, episode("new", "a", now, false))]).await;
    let played = |c: &CalendarPage| c.weeks.iter().flat_map(|w| &w.days).flat_map(|d| &d.entries).map(|e| e.card.played).collect::<Vec<_>>();
    let c = page(&app, app.open_calendar(None, false).await);
    assert_eq!(played(&c), [false]);
    let asked = async || server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == "/Shows/Upcoming").count();
    assert_eq!(asked().await, 1);
    let c = page(&app, app.open_calendar(Some(now), false).await);
    assert_eq!((played(&c), asked().await), (vec![true], 1));
    // Refreshed by hand, or a day that isn't loaded.
    app.open_calendar(Some(now), true).await.expect("refresh");
    assert_eq!(asked().await, 2);
    let far = now + 400;
    let c = page(&app, app.open_calendar(Some(far), false).await);
    assert_eq!(asked().await, 3);
    assert!(c.weeks.iter().flat_map(|w| &w.days).any(|d| d.id == far));
}

#[tokio::test]
async fn a_refresh_keeps_the_weeks_a_list_shows() {
    let (server, app) = signed_in().await;
    let now = today();
    airs(&server, vec![(now - 20, episode("old", "a", now - 20, true)), (now, episode("new", "a", now, false)), (now + 60, episode("far", "b", now + 60, false))]).await;
    let ids = |c: &CalendarPage| c.weeks.iter().map(|w| w.id).collect::<Vec<_>>();
    page(&app, app.open_calendar(None, false).await);
    let before = page(&app, app.more_calendar(true).await);
    assert!(before.weeks[0].id <= now - 20);
    // Further down, the weeks above stay.
    let after = page(&app, app.open_calendar(Some(now + 7), true).await);
    assert_eq!((ids(&after), shown(&after)), (ids(&before), shown(&before)));
}

/// The page asks again by itself while a service is away, also while someone
/// scrolls.
#[tokio::test]
async fn a_long_list_stays_while_there_is_nothing_new() {
    let (server, app) = signed_in().await;
    let now = today();
    // Away for three loads.
    Mock::given(path("/Shows/Upcoming")).respond_with(ResponseTemplate::new(503)).up_to_n_times(3).mount(&server).await;
    airs(&server, vec![(now, episode("new", "a", now, false)), (now + 90, episode("far", "b", now + 90, false))]).await;
    page(&app, app.open_calendar(None, false).await);
    let long = page(&app, app.more_calendar(false).await);
    assert!(long.weeks.len() * 7 > RELOAD_DAYS && long.again.is_some());
    assert_eq!(page(&app, app.open_calendar(Some(now), false).await), long);
    // The weeks that came in later lack something that is there now.
    app.inner.calendar().loaded.as_mut().unwrap().holes.push("Jellyfin");
    assert!(page(&app, app.open_calendar(Some(now), false).await).weeks.len() < long.weeks.len());
    // It is back: now the list is whole.
    let c = page(&app, app.open_calendar(Some(now), false).await);
    assert_eq!((c.again, c.failed.as_str()), (None, ""));
}

#[tokio::test]
async fn filters_are_kept_and_say_what_they_hide() {
    let (server, app) = signed_in().await;
    let now = today();
    airs(&server, vec![(now, episode("new", "a", now, false))]).await;
    assert_eq!(app.calendar(), None);
    app.open_calendar(None, false).await.expect("open");
    let films = CalendarFilters { kinds: vec!["movie".into()], ..Default::default() };
    app.set_calendar_filters(films.clone());
    let c = app.calendar().expect("loaded");
    assert!(shown(&c).is_empty() && c.hiding);
    assert_eq!(Desk::new(&app.inner.store).filters, films);
    app.set_calendar_filters(CalendarFilters::default());
    let c = app.calendar().expect("loaded");
    assert!(shown(&c).len() == 1 && !c.hiding);
}

#[tokio::test]
async fn a_server_that_is_away_says_so_and_what_was_there_goes_with_the_account() {
    let (server, app) = signed_in().await;
    Mock::given(path("/Items")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    Mock::given(path("/Shows/Upcoming")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    match app.open_calendar(None, false).await {
        Err(Error::Failed { message, offline: true, again }) => {
            assert!(message.contains("Jellyfin") && message.contains("iPhone") && message.ends_with("keeps trying."), "{message}");
            assert_eq!(again.expect("it can come back").pauses[0], 5);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(app.calendar(), None);
    app.sign_out().await.expect("sign out");
    assert_eq!(app.open_calendar(None, false).await, Err(Error::SignedOut));
}

#[tokio::test]
async fn a_part_that_is_missing_is_there_after_the_next_load() {
    let (server, app) = signed_in().await;
    let now = today();
    Mock::given(path("/Shows/Upcoming")).respond_with(ResponseTemplate::new(503)).up_to_n_times(1).mount(&server).await;
    airs(&server, vec![(now, episode("new", "a", now, false))]).await;
    let c = page(&app, app.open_calendar(None, false).await);
    assert!(c.again.is_some() && c.failed == "Jellyfin's titles are missing.", "{c:?}");
    // Not asked to refresh, but something was missing.
    let c = page(&app, app.open_calendar(None, false).await);
    assert_eq!((c.again.clone(), c.failed.as_str()), (None, ""));
    assert_eq!(shown(&c).len(), 1);
}

#[tokio::test]
async fn an_expired_session_asks_to_sign_in_again() {
    let (server, app) = signed_in().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
    assert_eq!(app.open_calendar(None, false).await, Err(Error::SignedOut));
    assert_eq!(app.calendar(), None);
}

#[tokio::test]
async fn a_heart_shows_on_every_date_of_its_show() {
    let (server, app) = signed_in().await;
    let now = today();
    let upcoming = [("soon", now + 1), ("later", now + 60)].map(|(id, day)| {
        let mut e = episode(id, "a", day, false);
        e["LocationType"] = json!("Virtual");
        e
    });
    answer(&server, "GET", "/Shows/Upcoming", list(upcoming.to_vec())).await;
    airs(&server, vec![]).await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "IsFavorite": true }))).mount(&server).await;
    let hearts = |c: &CalendarPage| c.weeks.iter().flat_map(|w| &w.days).flat_map(|d| &d.entries).map(|e| (e.card.kind.clone(), e.card.favourite)).collect::<Vec<_>>();
    assert_eq!(hearts(&page(&app, app.open_calendar(None, false).await)), [("series".to_owned(), false)]);
    app.set_favourite("a".into(), true).await.expect("heart");
    assert_eq!(hearts(&app.calendar().expect("loaded")), [("series".to_owned(), true)]);
    let more = page(&app, app.more_calendar(false).await);
    assert_eq!(hearts(&more), [("series".to_owned(), true), ("series".to_owned(), true)]);
}

#[test]
fn a_title_the_library_lacks_opens_its_own_page() {
    let of = |open: Open| Entry {
        key: "k".into(),
        date: core::date(2),
        at: None,
        title: "T".into(),
        detail: String::new(),
        safe_detail: String::new(),
        status: core::Status::Requested,
        sources: core::SEERR,
        kind: core::Kind::Movie,
        image: None,
        open,
        library_id: None,
        anilist: None,
        season: None,
        requested: false,
        on_seerr: Vec::new(),
        number: None,
        on_tmdb: None,
        finale: true,
        play_id: None,
        marks: Default::default(),
    };
    let anime = entry(&of(Open::Anime(9)), 0);
    assert!(anime.card.finale && anime.is_film);
    assert_eq!((anime.card.kind.as_str(), anime.card.id.as_str()), ("anime", "al:9"));
    assert_eq!((anime.service.as_str(), anime.url.as_str()), ("AniList", "https://anilist.co/anime/9"));
    let film = entry(&of(Open::Title("movie:5".into())), 0);
    assert_eq!((film.card.kind.as_str(), film.card.id.as_str()), ("request", "movie:5"));
}

#[test]
fn a_week_in_two_months_names_each_days_own() {
    let start = day_id(kuragari_core::dates::date(2026, 12, 28).unwrap());
    let (weeks, _) = weeks(&[], &(start..start + 7), &CalendarFilters::default(), 0, start);
    let months: Vec<_> = weeks[0].days.iter().map(|d| d.month.as_str()).collect();
    assert_eq!(months[..4], ["December 2026"; 4]);
    assert_eq!(months[4..], ["January 2027"; 3]);
}

#[tokio::test]
async fn what_seerr_has_stays_while_it_is_away() {
    let (server, app) = signed_in().await;
    let now = today();
    airs(&server, vec![(now, episode("new", "a", now, false))]).await;
    let seerr = seerr_server().await;
    answer(&seerr, "GET", "/api/v1/movie/7", json!({ "id": 7, "title": "Later", "releaseDate": day(now + 3) })).await;
    let film = json!({ "id": 1, "status": 2, "type": "movie", "media": { "id": 1, "tmdbId": 7, "mediaType": "movie", "status": 3 } });
    let (says, list) = (Arc::new(AtomicU16::new(200)), json!({ "results": [film] }));
    let now_says = says.clone();
    let respond = move |_: &Request| ResponseTemplate::new(now_says.load(Ordering::SeqCst)).set_body_json(&list);
    Mock::given(method("GET")).and(path("/api/v1/request")).respond_with(respond).mount(&seerr).await;
    connect(&app, &seerr).await;

    let before = page(&app, app.open_calendar(None, false).await);
    assert_eq!(shown(&before).iter().map(|(d, _)| *d).collect::<Vec<_>>(), [now, now + 3], "{before:?}");
    // Pulled while it is away: they are all there, and it is asked again.
    says.store(503, Ordering::SeqCst);
    let c = page(&app, app.open_calendar(None, true).await);
    assert_eq!(shown(&c), shown(&before));
    assert!(c.failed.is_empty() && c.again.is_some(), "{c:?}");
    // It turns the app away: nothing to wait for.
    says.store(403, Ordering::SeqCst);
    let c = page(&app, app.open_calendar(None, true).await);
    assert_eq!(shown(&c).iter().map(|(d, _)| *d).collect::<Vec<_>>(), [now]);
    assert_eq!((c.failed.as_str(), c.again), ("Seerr's titles are missing.", None));
}
