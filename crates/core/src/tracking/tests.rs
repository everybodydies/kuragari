use super::*;
use crate::downloads::KeptSeries;
use crate::match_fixes::Pick;

/// Both services that were there before MyAnimeList.
const BOTH: Services = Services { simkl: true, anilist: true, mal: false };

/// MyAnimeList where nobody answers.
fn nowhere() -> mal::Hosts {
    mal::Hosts::at("http://127.0.0.1:9")
}

#[test]
fn kept_scores_survive_until_the_account_changes() {
    let store = store::Store::open_in_memory().unwrap();
    let key = simkl_rate_key("s1", &Ids::default());
    assert_eq!(kept_score(&store, &key), None);
    keep_score(&store, &key, Some(80));
    keep_score(&store, &anilist_rate_key(Service::AniList, 7), Some(83));
    assert_eq!(kept_score(&store, &key), Some(80));
    store.cache_clear(&format!("{SCORE_CACHE}{}:", Service::Simkl.as_str())).unwrap();
    assert_eq!(kept_score(&store, &key), None);
    assert_eq!(kept_score(&store, &anilist_rate_key(Service::AniList, 7)), Some(83));
    keep_score(&store, &anilist_rate_key(Service::AniList, 7), None);
    assert_eq!(kept_score(&store, &anilist_rate_key(Service::AniList, 7)), None);
}

#[test]
fn a_pills_score_is_the_newest_known() {
    let store = store::Store::open_in_memory().unwrap();
    let key = anilist_rate_key(Service::AniList, 7);
    assert_eq!(current_score(&store, &key, None), None);
    keep_score(&store, &key, Some(60));
    assert_eq!(current_score(&store, &key, None), Some(60), "AniList can't be asked");
    assert_eq!(current_score(&store, &key, Some(Some(70))), Some(70));
    assert_eq!(current_score(&store, &key, Some(None)), None, "cleared there");
    // One still to be sent wins, also when it clears the score.
    let job = |score| RateJob {
        item_id: "s1".into(),
        label: "Frieren".into(),
        rate: AniListRate { media_id: 7, score, status_if_new: ListStatus::Current, watched_to: None, unsure: None },
    };
    store.enqueue_replacing(store::SERVICE_ANILIST, &key, &job(83)).unwrap();
    assert_eq!(current_score(&store, &key, Some(Some(70))), Some(83));
    store.enqueue_replacing(store::SERVICE_ANILIST, &key, &job(0)).unwrap();
    assert_eq!(current_score(&store, &key, Some(Some(70))), None);
}

#[tokio::test]
async fn a_rating_reaches_only_the_pill_of_its_entry() {
    let target = |service, dest| RatingTarget { service, scope: String::new(), current: None, waiting: false, known: true, dest, seasonal: false };
    let anilist = target("AniList", RateDest::AniList { on: Service::AniList, media_id: 7, status_if_new: ListStatus::Current, watched_to: None, unsure: None });
    assert!(anilist.is_pill("s1", "AniList", "al:7"));
    assert!(!anilist.is_pill("s1", "AniList", "al:8"), "another season's");
    assert!(!anilist.is_pill("s1", "Simkl", "al:7"));
    let simkl = |id| target("Simkl", RateDest::Simkl(SimklRate { show: true, title: "Frieren".into(), year: None, ids: Ids { simkl: id, ..Default::default() }, rating: 0 }));
    assert!(simkl(None).is_pill("s1", "Simkl", "sk:tv:5"), "matched by the show's ids");
    assert!(!simkl(None).is_pill("s1", "Simkl", ""), "not tracked");
    assert!(simkl(Some(5)).is_pill("s1", "Simkl", "sk:anime:5"));
    assert!(!simkl(Some(5)).is_pill("s1", "Simkl", "sk:anime:6"));
    assert_eq!((simkl(Some(5)).simkl_title(), simkl(Some(5)).anilist_media()), (Some(5), None));
    assert_eq!((anilist.simkl_title(), anilist.anilist_media()), (None, Some((Service::AniList, 7))));

    // A score from the list editor shows only where it is that title's.
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let title = |simkl| SimklTitleRef { simkl, film: false, seasons: Seasons::All, ids: Ids::default() };
    let mut five = simkl(Some(5));
    assert!(!five.simkl_scored(&app, "s1", &title(6), Some(80)));
    assert_eq!(five.current, None);
    assert!(five.simkl_scored(&app, "s1", &title(5), Some(80)));
    assert_eq!(five.current, Some(80));
    // Matched by TMDB, where a film and a show can have the same number.
    let ids = Ids { tmdb: Some(3), ..Default::default() };
    let of_tmdb = |film| SimklTitleRef { film, ids: ids.clone(), ..title(5) };
    let mut show = simkl(None);
    if let RateDest::Simkl(rate) = &mut show.dest {
        rate.ids = ids.clone();
    }
    assert!(!show.simkl_scored(&app, "s1", &of_tmdb(true), Some(80)));
    assert!(show.simkl_scored(&app, "s1", &of_tmdb(false), Some(80)));
}

/// Simkl's own id decides, and a list that can't be read says nothing.
#[tokio::test]
async fn simkl_scores_come_from_the_rated_lists() {
    let srv = MockServer::start().await;
    Mock::given(path("/sync/ratings/shows/1,2,3,4,5,6,7,8,9,10")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({}))).mount(&srv).await;
    Mock::given(path("/sync/ratings/anime/1,2,3,4,5,6,7,8,9,10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "anime": [{"user_rating": 8, "show": {"ids": {"simkl": 5}}}]
        })))
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    let c = t.simkl_client("cid", simkl::Grant::legacy("tok"));
    let ids = |id| Ids { simkl: Some(id), ..Default::default() };
    let show = simkl::LookupKind::Show;
    assert_eq!(simkl_score(&t, &c, show, Some(5), &ids(5)).await, Some(Some(80)));
    assert_eq!(simkl_score(&t, &c, show, Some(6), &ids(6)).await, Some(None));
    let film = simkl::LookupKind::Movie;
    assert_eq!(simkl_score(&t, &c, film, Some(5), &ids(5)).await, None, "the films can't be read");
    Mock::given(path("/sync/ratings/movies/1,2,3,4,5,6,7,8,9,10")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({}))).mount(&srv).await;
    assert_eq!(simkl_score(&t, &c, film, Some(5), &ids(5)).await, Some(Some(80)), "an anime film");
    assert_eq!(simkl_score(&t, &c, film, Some(6), &ids(6)).await, Some(None));
}

/// The pill doesn't wait for a slow list, but the list is there next time.
#[tokio::test]
async fn a_slow_simkl_score_is_there_the_next_time() {
    let srv = MockServer::start().await;
    let slow = Duration::from_millis(300);
    for list in ["shows", "anime"] {
        Mock::given(path(format!("/sync/ratings/{list}/1,2,3,4,5,6,7,8,9,10")))
            .respond_with(ResponseTemplate::new(200).set_delay(slow).set_body_json(serde_json::json!({
                list: [{"user_rating": 8, "show": {"ids": {"simkl": 5}}}]
            })))
            .expect(1)
            .mount(&srv)
            .await;
    }
    let t = Arc::new(Tracker::new(srv.uri(), srv.uri(), nowhere()));
    let c = t.simkl_client("cid", simkl::Grant::legacy("tok"));
    let ids = Ids { simkl: Some(5), ..Default::default() };
    let show = simkl::LookupKind::Show;
    assert_eq!(simkl_score_soon(Duration::from_millis(50), &t, &c, show, Some(5), &ids).await, None);
    assert_eq!(simkl_score_soon(Duration::from_secs(10), &t, &c, show, Some(5), &ids).await, Some(Some(80)));
}

fn item(kind: ItemKind, id: &str, ids: &[(&str, &str)]) -> Item {
    Item {
        id: id.into(),
        kind,
        provider_ids: ids
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Default::default()
    }
}

fn episode(season: i32, ep: i32, ids: &[(&str, &str)]) -> Item {
    Item {
        name: "The Episode".into(),
        series_id: Some("ser1".into()),
        series_name: Some("Frieren".into()),
        parent_index_number: Some(season),
        index_number: Some(ep),
        ..item(ItemKind::Episode, "ep1", ids)
    }
}

fn series(ids: &[(&str, &str)]) -> Item {
    Item {
        name: "Frieren".into(),
        production_year: Some(2023),
        ..item(ItemKind::Series, "ser1", ids)
    }
}

#[test]
fn a_collection_of_anime_is_no_anime() {
    let of = |kind| Item { genres: vec!["Anime".into()], ..item(kind, "known1", &[]) };
    assert!(known_anime(&of(ItemKind::Series)));
    assert!(known_anime(&of(ItemKind::Movie)));
    assert!(!known_anime(&of(ItemKind::BoxSet)));
}

#[test]
fn dedupe_keys() {
    assert_eq!(dedupe_key(Service::Simkl, "abc"), "simkl:abc");
    assert_eq!(dedupe_key(Service::AniList, "abc"), "anilist:abc");
    assert_eq!(Service::parse("simkl"), Some(Service::Simkl));
    assert_eq!(Service::parse("anilist"), Some(Service::AniList));
    assert_eq!(Service::parse("x"), None);
}

#[test]
fn simkl_movie_payload() {
    let mut m = item(
        ItemKind::Movie,
        "m1",
        &[("Tmdb", "603"), ("Imdb", "tt0133093"), ("Tvdb", "169")],
    );
    m.name = "The Matrix".into();
    m.production_year = Some(1999);
    let r = simkl_media(&m, None).expect("payload");
    assert_eq!(r.kind, trackers::MediaKind::Movie);
    assert_eq!(r.title, "The Matrix");
    assert_eq!(r.year, Some(1999));
    assert_eq!(r.ids.tmdb, Some(603));
    assert_eq!(r.ids.imdb.as_deref(), Some("tt0133093"));
    assert_eq!(r.ids.tvdb, Some(169));

    // No usable ids.
    let bare = item(ItemKind::Movie, "m2", &[("Imdb", "garbage"), ("Tmdb", "x")]);
    assert!(simkl_media(&bare, None).is_none());
}

#[test]
fn simkl_episode_uses_series_ids() {
    let ep = episode(2, 5, &[("Tvdb", "999999"), ("Tmdb", "1")]);
    let s = series(&[
        ("Tvdb", "424536"),
        ("Tmdb", "209867"),
        ("Imdb", "tt22248376"),
    ]);
    let r = simkl_media(&ep, Some(&s)).expect("payload");
    assert_eq!(r.kind, trackers::MediaKind::Episode);
    assert_eq!(r.title, "Frieren");
    assert_eq!(r.year, Some(2023));
    assert_eq!(r.ids.tvdb, Some(424536));
    assert_eq!(r.ids.tmdb, Some(209867));
    assert_eq!(r.ids.imdb.as_deref(), Some("tt22248376"));
    assert_eq!((r.season, r.episode), (Some(2), Some(5)));
    // Without the series there's nothing Simkl can match.
    assert!(simkl_media(&ep, None).is_none());
    // Missing episode number.
    let mut no_num = ep.clone();
    no_num.index_number = None;
    assert!(simkl_media(&no_num, Some(&s)).is_none());
    // Not a movie/episode.
    assert!(simkl_media(&s, None).is_none());
}

#[test]
fn waiting_updates_follow_a_corrected_match() {
    let store = store::Store::open_in_memory().unwrap();
    let ep = Item { id: "e1".into(), ..episode(2, 3, &[]) };
    let title = Item { id: "show".into(), ..series(&[]) };
    let watched = |id: &str| AniListJob { item_id: id.into(), label: String::new(), media_id: 5, movie: false, episode: 3, first: false, watched_at: None, rewatch: None };
    store.enqueue("anilist", "anilist:e1", &watched("e1")).unwrap();
    store.enqueue("anilist", "anilist:x", &watched("x")).unwrap();
    let rate = |media_id| RateJob {
        item_id: "show".into(),
        label: String::new(),
        rate: AniListRate { media_id, score: 80, status_if_new: ListStatus::Current, watched_to: None, unsure: None },
    };
    store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 5), &rate(5)).unwrap();
    store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 4), &rate(4)).unwrap();
    // Back to the automatic match (no correction is set in tests), which
    // was entry 9.
    let c = Corrected {
        title: &title,
        items: std::slice::from_ref(&ep),
        season: Some(2),
        anilist: true,
        before: Some(5),
        now: Some(9),
        ratings: true,
    };
    resend(&store, &c, None).unwrap();
    // The episode is matched again; another title's and season's stay.
    assert!(store.pending_by_key("anilist:e1").unwrap().is_none());
    let later: LaterJob = store.pending_by_key("later:anilist:e1").unwrap().unwrap().payload_as().unwrap();
    assert!(later.anilist && !later.simkl && later.accepted);
    assert!(store.pending_by_key("anilist:x").unwrap().is_some());
    assert_eq!(queued_score_in(&store, &anilist_rate_key(Service::AniList, 9)), Some(Some(80)));
    assert_eq!(queued_score_in(&store, &anilist_rate_key(Service::AniList, 5)), None);
    assert_eq!(queued_score_in(&store, &anilist_rate_key(Service::AniList, 4)), Some(Some(80)));
}

#[test]
fn waiting_simkl_updates_keep_their_time() {
    let store = store::Store::open_in_memory().unwrap();
    let ep = Item { id: "e1".into(), ..episode(2, 3, &[]) };
    let title = Item { id: "show".into(), ..series(&[("Tvdb", "77")]) };
    let media = MediaRef { flat: true, watched_at: Some(1000), ..MediaRef::episode("", None, simkl_only(5), 2, 15) };
    store.enqueue("simkl", "simkl:e1", &SimklJob { item_id: "e1".into(), label: String::new(), media, rewatch: None }).unwrap();
    let rate = |id| RateJob {
        item_id: "show".into(),
        label: String::new(),
        rate: SimklRate { show: true, title: String::new(), year: None, ids: simkl_only(id), rating: 9 },
    };
    for id in [5, 6] {
        store.enqueue_replacing("simkl", &simkl_rate_key("show", &simkl_only(id)), &rate(id)).unwrap();
    }
    let c = Corrected {
        title: &title,
        items: std::slice::from_ref(&ep),
        season: Some(2),
        anilist: false,
        before: Some(5),
        now: None,
        ratings: true,
    };
    resend(&store, &c, None).unwrap();
    let job: SimklJob = store.pending_by_key("simkl:e1").unwrap().unwrap().payload_as().unwrap();
    assert_eq!((job.media.ids.tvdb, job.media.ids.simkl, job.media.episode), (Some(77), None, Some(3)));
    assert_eq!((job.media.watched_at, job.media.flat), (Some(1000), false));
    // This season's rating follows, another season's stays.
    assert_eq!(queued_score_in(&store, &simkl_rate_key("show", &Ids::default())), Some(Some(90)));
    assert_eq!(queued_score_in(&store, &simkl_rate_key("show", &simkl_only(5))), None);
    assert_eq!(queued_score_in(&store, &simkl_rate_key("show", &simkl_only(6))), Some(Some(90)));
}

#[test]
fn corrected_matches_replace_the_ids() {
    let use_ = |offset| Choice::Use(Pick { id: 9, title: "Right".into(), note: String::new(), offset, episodes: Some(15) });
    let mut ep = episode(2, 3, &[("AniList", "111")]);
    ep.index_number_end = Some(4);
    // An anime entry counts on its own; a show keeps season and number.
    let flat = simkl_from_fix(&ep, &SimklChoice { choice: use_(12), seasonal: true });
    assert_eq!(flat.iter().map(|m| m.episode).collect::<Vec<_>>(), [Some(15)], "past the entry's end");
    assert!(flat.iter().all(|m| m.flat && m.ids == simkl_only(9) && m.title.is_empty()));
    let show = simkl_from_fix(&ep, &SimklChoice { choice: use_(0), seasonal: false });
    assert_eq!((show[0].season, show[0].episode, show[0].flat), (Some(2), Some(3), false));
    assert!(simkl_from_fix(&ep, &SimklChoice { choice: Choice::Skip, seasonal: false }).is_empty());

    let job = anilist_from_fix(&ep, &use_(0)).unwrap();
    assert_eq!((job.media_id, job.episode, job.movie), (9, 4, false));
    assert_eq!(anilist_from_fix(&ep, &use_(12)).unwrap().episode, 15, "the file's last one in the entry");
    // Outside the entry, or not tracked: nothing to send.
    assert!(anilist_from_fix(&ep, &use_(-4)).is_none() && anilist_from_fix(&ep, &use_(13)).is_none());
    assert!(anilist_from_fix(&ep, &Choice::Skip).is_none());
    let film = item(ItemKind::Movie, "m", &[]);
    assert!(anilist_from_fix(&film, &use_(0)).unwrap().movie);
}

#[test]
fn only_a_known_missing_score_is_unrated() {
    let target = |known, current| RatingTarget {
        service: "AniList",
        scope: String::new(),
        current,
        waiting: false,
        known,
        dest: RateDest::AniList { on: Service::AniList, media_id: 1, status_if_new: ListStatus::Completed, watched_to: None, unsure: None },
        seasonal: true,
    };
    assert!(target(true, None).unrated());
    assert!(!target(false, None).unrated(), "the tracker couldn't be asked");
    assert!(!target(true, Some(80)).unrated());
}

#[test]
fn rated_titles_match_on_any_id() {
    let ours = Ids { tvdb: Some(5), imdb: Some("tt1".into()), ..Ids::default() };
    assert!(same_title(&Ids { tvdb: Some(5), ..Ids::default() }, &ours));
    assert!(same_title(&Ids { imdb: Some("tt1".into()), ..Ids::default() }, &ours));
    assert!(!same_title(&Ids { tmdb: Some(5), ..Ids::default() }, &ours));
    assert!(!same_title(&Ids::default(), &Ids::default()));
    let a = serde_json::json!({ "tv_shows": { "rated_at": "2026-01-01" }, "anime": { "rated_at": "2026-02-02" } });
    assert_eq!(activity_stamp(&a, &["tv_shows", "anime"], "rated_at"), "2026-01-01|2026-02-02");
}

#[test]
fn anilist_id_preference() {
    // Episode's own AniList id wins, episode number as-is.
    let ep = episode(2, 7, &[("AniList", "555")]);
    let s = series(&[("AniList", "111")]);
    let j = anilist_from_provider(&ep, Some(&s)).expect("job");
    assert_eq!((j.media_id, j.episode, j.movie), (555, 7, false));
    assert_eq!(j.label, "Frieren S2E7");

    // Series id only for season 1.
    let ep1 = episode(1, 3, &[]);
    let j = anilist_from_provider(&ep1, Some(&s)).expect("job");
    assert_eq!((j.media_id, j.episode), (111, 3));
    let ep2 = episode(2, 3, &[]);
    assert!(anilist_from_provider(&ep2, Some(&s)).is_none());

    // Movie.
    let m = item(ItemKind::Movie, "m", &[("anilist", "42")]);
    let j = anilist_from_provider(&m, None).expect("job");
    assert_eq!((j.media_id, j.movie), (42, true));
    assert!(anilist_from_provider(&item(ItemKind::Movie, "m", &[]), None).is_none());
}

const FRIBB: &str = r#"[{"type":"TV","anidb_id":1,"anilist_id":101},
    {"type":"TV","anidb_id":2,"anilist_id":102},
    {"type":"Movie","anidb_id":3,"anilist_id":103}]"#;
const LISTS: &str = r#"<anime-list>
    <anime anidbid="1" tvdbid="77" defaulttvdbseason="1"/>
    <anime anidbid="2" tvdbid="77" defaulttvdbseason="2"/>
    <anime anidbid="3" tvdbid="movie" defaulttvdbseason="1" tmdbid="900" imdbid="tt0000900"/>
    </anime-list>"#;

/// One season that AniList splits after episode 12, into 101 and 102.
const SPLIT: &str = r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="1"/>
    <anime anidbid="2" tvdbid="77" defaulttvdbseason="1" episodeoffset="12"/></anime-list>"#;

#[test]
fn anilist_via_mapper() {
    let mapper =
        animemap::Mapper::from_slices(FRIBB.as_bytes(), LISTS.as_bytes()).expect("lists");
    let s = series(&[("Tvdb", "77")]);
    let j = anilist_from_mapper(&mapper, &episode(1, 5, &[]), Some(&s), None).expect("s1");
    assert_eq!((j.media_id, j.episode), (101, 5));
    let j = anilist_from_mapper(&mapper, &episode(2, 3, &[]), Some(&s), None).expect("s2");
    assert_eq!((j.media_id, j.episode), (102, 3));
    // Not anime.
    let other = series(&[("Tvdb", "12345")]);
    assert!(anilist_from_mapper(&mapper, &episode(1, 1, &[]), Some(&other), None).is_none());
    // Movie by tmdb or imdb.
    let m = item(ItemKind::Movie, "m", &[("Tmdb", "900")]);
    assert_eq!(
        anilist_from_mapper(&mapper, &m, None, None).map(|j| j.media_id),
        Some(103)
    );
    let m = item(ItemKind::Movie, "m", &[("Imdb", "tt0000900")]);
    assert_eq!(
        anilist_from_mapper(&mapper, &m, None, None).map(|j| j.media_id),
        Some(103)
    );
}

#[test]
fn episodes_find_their_place_in_a_watching_entry() {
    let mapper = animemap::Mapper::from_slices(FRIBB.as_bytes(), LISTS.as_bytes()).expect("lists");
    let at = |s: &Item, season, n, entry: u64| anilist_place(&mapper, &episode(season, n, &[]), s, &[], |id| id == entry);
    let s = series(&[("Tvdb", "77")]);
    assert_eq!(at(&s, 2, 5, 102), Some((102, 5)));
    assert_eq!(at(&s, 1, 5, 102), None);
    // Jellyfin names one entry for the series, the lists know another.
    let s = series(&[("Tvdb", "77"), ("AniList", "555")]);
    assert_eq!(at(&s, 1, 5, 555), Some((555, 5)));
    assert_eq!(at(&s, 1, 5, 101), Some((101, 5)));
    assert_eq!(at(&s, 0, 1, 101), None);
    let mapper = animemap::Mapper::from_slices(FRIBB.as_bytes(), SPLIT.as_bytes()).expect("lists");
    let s = series(&[("Tvdb", "77"), ("AniList", "101")]);
    let at = |n, entry: u64| anilist_place(&mapper, &episode(1, n, &[]), &s, &[], |id| id == entry);
    assert_eq!(at(12, 101), Some((101, 12)));
    assert_eq!(at(13, 101), None);
    assert_eq!(at(13, 102), Some((102, 1)));
    // Another entry's series in a library with one per entry: the lists'
    // numbers aren't its own.
    let other = series(&[("Tvdb", "77"), ("AniList", "555")]);
    assert_eq!(anilist_place(&mapper, &episode(1, 13, &[]), &other, &[], |_| true), Some((555, 13)));
    // The lists leave out a recap: the same entry, another number.
    let recap = r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="1"><mapping-list>
        <mapping anidbseason="1" tvdbseason="1">;13-14;</mapping></mapping-list></anime></anime-list>"#;
    let mapper = animemap::Mapper::from_slices(FRIBB.as_bytes(), recap.as_bytes()).expect("lists");
    assert_eq!(anilist_place(&mapper, &episode(1, 14, &[]), &s, &[], |_| true), Some((101, 13)));
}

#[test]
fn absolute_numbers() {
    let eps: Vec<Item> = [(0, 1), (1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (3, 1)]
        .iter()
        .map(|(s, e)| episode(*s, *e, &[]))
        .collect();
    assert_eq!(absolute_episode(&eps, 1, 2), Some(2));
    assert_eq!(absolute_episode(&eps, 2, 2), Some(5));
    assert_eq!(absolute_episode(&eps, 3, 1), Some(6));
    assert_eq!(absolute_episode(&eps, 0, 1), None);
}

#[test]
fn absolute_numbers_with_double_episodes_and_gaps() {
    // Season 1: six double-episode files (E1-2 ... E11-12).
    let mut eps: Vec<Item> = (0..6)
        .map(|i| {
            let mut e = episode(1, 2 * i + 1, &[]);
            e.index_number_end = Some(2 * i + 2);
            e
        })
        .collect();
    // Season 2: E3 missing from the library.
    eps.extend([1, 2, 4].iter().map(|e| episode(2, *e, &[])));
    assert_eq!(absolute_episode(&eps, 2, 1), Some(13));
    assert_eq!(absolute_episode(&eps, 3, 1), Some(17));
    // Season 2 keeps counting (E13-E24).
    let eps: Vec<Item> = (1..=12).map(|e| episode(1, e, &[])).chain((13..=24).map(|e| episode(2, e, &[]))).collect();
    assert_eq!(absolute_episode(&eps, 3, 1), Some(25));
    // A stray E50 in season 1 doesn't count as 50 episodes.
    let mut eps: Vec<Item> = (1..=12).map(|e| episode(1, e, &[])).collect();
    eps.push(episode(1, 50, &[]));
    assert_eq!(absolute_episode(&eps, 2, 1), Some(14));
}

#[test]
fn multi_episode_files() {
    let s = item(ItemKind::Series, "Show", &[("Tvdb", "1")]);
    let mut ep = episode(1, 11, &[("AniList", "7")]);
    ep.index_number_end = Some(12);
    assert_eq!(episode_span(&ep), Some((11, 12)));
    assert_eq!(label_of(&ep), "Frieren S1E11-12");
    assert_eq!(anilist_from_provider(&ep, Some(&s)).expect("job").episode, 12);
    let sent: Vec<_> = simkl_episodes(&ep, Some(&s)).iter().map(|m| m.episode).collect();
    assert_eq!(sent, [Some(11), Some(12)]);
    // An end before the start is ignored; a huge one is capped.
    ep.index_number_end = Some(3);
    assert_eq!(episode_span(&ep), Some((11, 11)));
    assert_eq!(simkl_episodes(&ep, Some(&s)).len(), 1);
    ep.index_number_end = Some(9999);
    assert_eq!(episode_span(&ep), Some((11, 20)));
}

#[test]
fn services_that_say_the_same_are_named_together() {
    use Service::{AniList, MyAnimeList, Simkl};
    let of = |said: &[Said]| {
        let told = told_of(&said.iter().collect::<Vec<_>>());
        let short: Vec<_> = told.iter().map(|t| (t.services.names(), t.short.clone())).collect();
        (short, in_words(&told))
    };
    let is = |said: &[Said], short: &[(&str, &str)], full: &str| {
        let short: Vec<_> = short.iter().map(|(on, what)| (on.to_string(), what.to_string())).collect();
        assert_eq!(of(said), (short, full.to_owned()));
    };
    let watched = |s, episode| Said::watched(s, "Show S2E5", episode);
    let simkl = watched(Simkl, None);
    is(&[simkl.clone(), watched(AniList, Some(5)), watched(MyAnimeList, Some(5))], &[("AniList, MyAnimeList and Simkl", "Marked watched")], "Marked watched on AniList, MyAnimeList and Simkl");
    // AniList has the whole show in one entry.
    is(&[simkl.clone(), watched(AniList, Some(17))], &[("Simkl", "Marked watched"), ("AniList", "Ep 17")], "Marked watched on Simkl · Ep 17 on AniList");
    is(&[watched(AniList, Some(17)), simkl.clone(), watched(MyAnimeList, Some(17))], &[("Simkl", "Marked watched"), ("AniList and MyAnimeList", "Ep 17")], "Marked watched on Simkl · Ep 17 on AniList and MyAnimeList");
    is(&[watched(AniList, Some(17))], &[("AniList", "Marked watched · Ep 17")], "Marked watched on AniList: Ep 17");
    // Without one that counts like the label, the first says that it was marked.
    is(&[watched(AniList, Some(17)), watched(MyAnimeList, Some(4))], &[("MyAnimeList", "Marked watched · Ep 4"), ("AniList", "Ep 17")], "Marked watched on MyAnimeList: Ep 4 · Ep 17 on AniList");
    // What differs stays apart.
    is(&[simkl, Said::on(AniList, "Completed", "")], &[("Simkl", "Marked watched"), ("AniList", "Completed")], "Marked watched on Simkl · Completed on AniList");
    is(&[Said::removed(Simkl), Said::removed(AniList)], &[("AniList and Simkl", "Removed")], "Removed from your AniList and Simkl");
    let shows = |label: &str, n| Said::watched(AniList, label, Some(n)) != Said::watched(AniList, label, None);
    assert!(!shows("Show S1E5-6", 6) && !shows("Show E6", 6), "the label has it");
    assert!(shows("Show S1E16", 6) && shows("Area 6", 6) && shows("", 6));
}

#[test]
fn texts() {
    assert_eq!(sync_status_text(0, Some("x")), "");
    assert_eq!(sync_status_text(1, None), "1 update waiting to sync");
    assert_eq!(
        sync_status_text(3, Some("Couldn't reach Simkl.")),
        "3 updates waiting to sync · Couldn't reach Simkl."
    );
    let sent = |id: &str, label: &str, message: Said, group| Success { item_id: id.into(), label: label.into(), message, group };
    let (sync, lists) = (Some(MessageGroup::Sync), Some(MessageGroup::Lists));
    let simkl = sent("a", "Show S1E5", Said::watched(Service::Simkl, "", None), sync);
    let anilist = sent("a", "Show S1E5", Said::watched(Service::AniList, "Show S1E5", Some(5)), sync);
    let one = "Show S1E5: Marked watched on AniList and Simkl";
    assert_eq!(success_toast(&[&simkl, &anilist]).as_deref(), Some(one));
    let note = one.trim_start_matches("Show S1E5: ").to_owned();
    let told = told_of(&[&simkl.message, &anilist.message]);
    assert_eq!(told.iter().map(|t| t.short.as_str()).collect::<Vec<_>>(), ["Marked watched"], "the logos name the services");
    assert_eq!(news_of(&[&simkl, &anilist]), Some(News::Tracked { item_id: "a".into(), title: "Show S1E5".into(), told, note, message: one.into(), group: sync, about: Some(About::synced(vec!["a".into()])) }));
    let rated = sent("b", "B", Said::on(Service::Simkl, "Rated 8/10", ""), lists);
    let two = "Synced 2 watched items to your trackers";
    assert_eq!(success_toast(&[&simkl, &rated]).as_deref(), Some(two));
    // No single switch is about both.
    assert_eq!(news_of(&[&simkl, &rated]), Some(News::Synced { message: two.into(), group: None, about: None }));
    assert_eq!(news_of(&[]), None);
    assert_eq!(success_toast(&[]), None);
    // A client ID from before AUTH V2.
    let e = trackers::Error::Unauthorized("invalid_client: nope".into());
    assert!(describe(Service::Simkl, &e).contains("create a new app"));
}

#[test]
fn payload_roundtrip() {
    let job = AniListJob {
        item_id: "i".into(),
        label: "L".into(),
        media_id: 5,
        movie: false,
        episode: 3,
        first: false,
        watched_at: None,
        rewatch: None,
    };
    let v = serde_json::to_value(&job).unwrap();
    assert_eq!(v["item_id"], "i");
    let back: AniListJob = serde_json::from_value(v).unwrap();
    assert_eq!(back, job);
}

// ----- Queue worker against a local mock --------------------------------------------

use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn simkl_job(id: &str) -> SimklJob {
    let s = series(&[("Tvdb", "77")]);
    let mut ep = episode(1, 5, &[]);
    ep.id = id.into();
    SimklJob {
        item_id: id.into(),
        label: label_of(&ep),
        media: simkl_media(&ep, Some(&s)).unwrap(),
        rewatch: None,
    }
}

fn anilist_job(id: &str) -> AniListJob {
    AniListJob {
        item_id: id.into(),
        label: "Frieren S1E5".into(),
        media_id: 101,
        movie: false,
        episode: 5,
        first: false,
        watched_at: None,
        rewatch: None,
    }
}

#[test]
fn a_removed_entry_leaves_nothing_waiting() {
    let store = store::Store::open_in_memory().unwrap();
    store.enqueue("simkl", "simkl:ep1", &simkl_job("ep1")).unwrap();
    store.enqueue("anilist", "anilist:ep1", &anilist_job("ep1")).unwrap();
    let other = AniListJob { media_id: 102, ..anilist_job("ep2") };
    store.enqueue("anilist", "anilist:ep2", &other).unwrap();
    let rate = serde_json::json!({ "label": "Frieren", "rate": { "media_id": 101, "score": 80, "status_if_new": "CURRENT" } });
    store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 101), &rate).unwrap();
    let season = UnsureSeason { account: Default::default(), series_id: "s".into(), season_id: "s1".into(), number: Some(1) };
    let check = SeasonCheck { item_id: "s".into(), label: "Frieren".into(), media_id: 101, season, mal: false };
    store.enqueue(SERVICE_LATER, &later_key("season:101"), &check).unwrap();
    let complete = CompleteJob { item_id: "s".into(), label: "Frieren".into(), media_id: 101, complete: 12, number: Some(1) };
    store.enqueue("anilist", "anilist:complete:101:1", &complete).unwrap();
    // An edit drops only what would complete it.
    assert_eq!(drop_waiting(&store, Service::AniList, |p| is_completion(p) && p["media_id"] == 101).unwrap(), 2);
    store.enqueue_replacing(SERVICE_LATER, &later_key("season:101"), &check).unwrap();
    assert_eq!(drop_anilist_jobs(&store, Service::AniList, 101).unwrap(), 3);
    let left: Vec<String> = store.pending(10).unwrap().into_iter().map(|p| p.dedupe_key).collect();
    assert_eq!(left, ["simkl:ep1", "anilist:ep2"]);
}

#[test]
fn an_edited_simkl_entry_keeps_no_old_rating_waiting() {
    let store = store::Store::open_in_memory().unwrap();
    let rate = |show, ids: Ids| RateJob { item_id: "s".into(), label: "Frieren".into(), rate: SimklRate { show, title: "Frieren".into(), year: None, ids, rating: 8 } };
    let tvdb = Ids { tvdb: Some(77), ..Ids::default() };
    store.enqueue("simkl", "simkl:ep1", &simkl_job("ep1")).unwrap();
    store.enqueue("simkl", "simkl:rate:s", &rate(true, tvdb.clone())).unwrap();
    // A film with the same number, and a show matched by hand to another entry.
    store.enqueue("simkl", "simkl:rate:film", &rate(false, tvdb.clone())).unwrap();
    store.enqueue("simkl", "simkl:rate:other", &rate(true, Ids { simkl: Some(6), ..tvdb.clone() })).unwrap();
    store.enqueue("anilist", "anilist:ep1", &anilist_job("ep1")).unwrap();
    let title = SimklTitleRef { simkl: 5, film: false, seasons: Seasons::All, ids: tvdb };
    let left = || store.pending(10).unwrap().into_iter().map(|p| p.dedupe_key).collect::<Vec<_>>();
    assert_eq!(drop_simkl_jobs(&store, &title, false).unwrap(), 1);
    assert_eq!(left(), ["simkl:ep1", "simkl:rate:film", "simkl:rate:other", "anilist:ep1"]);
    // Another season of an anime has the same ids: its episodes still go out.
    let second = SimklTitleRef { seasons: Seasons::One(2), ..title.clone() };
    assert_eq!(drop_simkl_jobs(&store, &second, true).unwrap(), 0);
    // Taken off the list: an episode still to be sent would put it back.
    assert_eq!(drop_simkl_jobs(&store, &title, true).unwrap(), 1);
    assert_eq!(left(), ["simkl:rate:film", "simkl:rate:other", "anilist:ep1"]);
}

#[tokio::test]
async fn worker_sends_and_retries() {
    let simkl_srv = MockServer::start().await;
    let anilist_srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .and(body_string_contains("\"tvdb\":\"77\""))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "added": {"movies": 0, "shows": 1, "episodes": 1},
            "not_found": {"movies": [], "shows": [], "episodes": []}
        })))
        .expect(1)
        .mount(&simkl_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 5, "repeat": 0}}
        })))
        .expect(1)
        .mount(&anilist_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 28, "format": "TV",
                "title": {"romaji": "Sousou no Frieren"},
                "mediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 4, "repeat": 0}}}
        })))
        .mount(&anilist_srv)
        .await;

    let t = Tracker::new(simkl_srv.uri(), anilist_srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    assert!(
        store
            .enqueue(
                "simkl",
                &dedupe_key(Service::Simkl, "ep1"),
                &simkl_job("ep1")
            )
            .unwrap()
    );
    assert!(
        store
            .enqueue(
                "anilist",
                &dedupe_key(Service::AniList, "ep1"),
                &anilist_job("ep1")
            )
            .unwrap()
    );
    // Same item again: deduped.
    assert!(
        !store
            .enqueue(
                "simkl",
                &dedupe_key(Service::Simkl, "ep1"),
                &simkl_job("ep1")
            )
            .unwrap()
    );

    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.successes.len(), 2);
    assert!(r.sent);
    assert_eq!(
        success_toast(&r.successes.iter().collect::<Vec<_>>()).as_deref(),
        Some("Frieren S1E5: Marked watched on AniList and Simkl")
    );
    assert_eq!(store.pending_count().unwrap(), 0);
    // Sent within 24 h: can't be queued again.
    assert!(
        !store
            .enqueue(
                "simkl",
                &dedupe_key(Service::Simkl, "ep1"),
                &simkl_job("ep1")
            )
            .unwrap()
    );
}

#[test]
fn a_rewatch_goes_on_from_what_the_editor_saved() {
    let store = store::Store::open_in_memory().unwrap();
    let entry = |status, repeat| anilist::MediaListEntry {
        id: 9,
        media_id: 101,
        status: Some(status),
        progress: Some(0),
        repeat: Some(repeat),
        score: None,
        started_at: None,
        completed_at: None,
        created_at: None,
    };
    // No rewatch known: nothing to keep.
    rewatch_edited(&store, Service::AniList, &entry(ListStatus::Completed, 1));
    assert!(rewatch_marks(&store, Service::AniList).is_empty());
    let mark = RewatchMark { started: 50, repeat: 0, begun: false, done: false };
    mark_rewatch(&store, Service::AniList, 101, mark);
    // A count raised by hand isn't taken for this rewatch's.
    rewatch_edited(&store, Service::AniList, &entry(ListStatus::Completed, 1));
    assert_eq!(rewatch_marks(&store, Service::AniList)[&101], RewatchMark { repeat: 1, ..mark });
    // Completed by mistake, then set back.
    mark_rewatch(&store, Service::AniList, 101, RewatchMark { begun: true, done: true, ..mark });
    rewatch_edited(&store, Service::AniList, &entry(ListStatus::Repeating, 0));
    assert_eq!(rewatch_marks(&store, Service::AniList)[&101], RewatchMark { begun: true, done: false, ..mark });
}

/// Two rewatches of a three-episode anime. An update that arrives late,
/// or again after its answer was lost, neither reopens nor counts.
#[tokio::test]
async fn worker_sends_rewatches() {
    let srv = MockServer::start().await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    let entry = |status: &str, progress: u32, repeat: u32| {
        serde_json::json!({"id": 9, "mediaId": 101, "status": status, "progress": progress, "repeat": repeat})
    };
    let mark = |started, repeat, begun, done| RewatchMark { started, repeat, begun, done };
    // (rewatch, episode, entry before, what is saved, mark after)
    let steps = [
        (700, 1, entry("COMPLETED", 3, 0), Some(entry("REPEATING", 1, 0)), mark(700, 0, true, false)),
        (700, 3, entry("REPEATING", 1, 0), Some(entry("COMPLETED", 3, 1)), mark(700, 0, true, true)),
        (700, 2, entry("COMPLETED", 3, 1), None, mark(700, 0, true, true)),
        (900, 1, entry("COMPLETED", 3, 1), Some(entry("REPEATING", 1, 1)), mark(900, 1, true, false)),
        // The first one's, only now.
        (700, 2, entry("REPEATING", 1, 1), None, mark(900, 1, true, false)),
        // Saved the last time already, as far as AniList knows.
        (900, 3, entry("COMPLETED", 3, 2), None, mark(900, 1, true, true)),
        // Started before the last update of the first watch got there.
        (950, 1, entry("CURRENT", 2, 0), None, mark(950, 0, false, false)),
        (950, 2, entry("COMPLETED", 3, 0), Some(entry("REPEATING", 2, 0)), mark(950, 0, true, false)),
    ];
    for (n, (started, episode, before, saved, after)) in steps.into_iter().enumerate() {
        srv.reset().await;
        Mock::given(method("POST"))
            .and(body_string_contains("SaveMediaListEntry"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"SaveMediaListEntry": saved}
            })))
            .expect(u64::from(saved.is_some()))
            .mount(&srv)
            .await;
        Mock::given(method("POST"))
            .and(body_string_contains("Media(id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"Media": {"id": 101, "episodes": 3, "format": "TV", "title": {}, "mediaListEntry": before}}
            })))
            .mount(&srv)
            .await;
        let seen = Seen { started, last: episode == 3 };
        let job = AniListJob { episode, rewatch: Some(seen), ..anilist_job("ep") };
        assert!(store.enqueue("anilist", &format!("step{n}"), &job).unwrap());
        let r = run_pass(&t, &store).await;
        assert!(r.errors.is_empty(), "step {n}: {:?}", r.errors);
        srv.verify().await;
        assert_eq!(rewatch_marks(&store, Service::AniList)[&101], after, "step {n}");
    }
}

/// Simkl names the rewatch in its first answer, and gets that name back with
/// the next episode of the same season.
#[tokio::test]
async fn worker_sends_rewatches_to_simkl() {
    let srv = MockServer::start().await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    let store = store::Store::open_in_memory().unwrap();
    let answer = |kind: &str, status: Option<&str>, id: Option<u64>, added: u32| {
        serde_json::json!({
            "added": {"movies": 0, "shows": 0, "episodes": added, "statuses": [{"response": {"simkl_type": kind, "rewatch_id": id, "rewatch_status": status}}]},
            "not_found": {"movies": [], "shows": [], "episodes": []}
        })
    };
    let (counted, watched) = (Some("Rewatch counted on Simkl"), Some("Marked watched on Simkl"));
    let saved = |id| answer("tv", Some("active"), Some(id), 1);
    let nothing = || answer("tv", None, None, 0);
    // (rewatch, plan, [(the id sent, Simkl's answer)], what is said, needs PRO)
    let steps = [
        (700, "pro", vec![(None, saved(5))], counted, false),
        (700, "pro", vec![(Some(5), answer("tv", Some("completed"), Some(5), 1))], counted, false),
        // An id with a refusal isn't a success.
        (700, "pro", vec![(Some(5), answer("tv", Some("too_soon"), Some(5), 0))], None, false),
        // That rewatch is gone.
        (700, "pro", vec![(Some(5), nothing()), (None, saved(6))], counted, false),
        (700, "pro", vec![(Some(6), saved(6))], counted, false),
        // The next season may be another title there.
        (800, "pro", vec![(None, answer("anime", Some("active"), Some(8), 1))], counted, false),
        (800, "pro", vec![(None, answer("anime", Some("active"), Some(9), 1))], counted, false),
        (900, "pro", vec![(None, answer("tv", None, None, 1))], watched, false),
        (900, "pro", vec![(None, answer("tv", Some("not_eligible"), None, 0)), (None, answer("tv", None, None, 1))], watched, false),
        (900, "vip", vec![(None, nothing())], None, false),
        // A plan Simkl doesn't name isn't a free one.
        (900, "", vec![(None, nothing())], None, false),
        // Then it goes there as without rewatches, or it would be missing.
        (900, "free", vec![(None, nothing()), (None, answer("tv", None, None, 1))], None, true),
        (900, "pro", vec![(None, answer("tv", Some("pro_required"), None, 0)), (None, answer("tv", None, None, 1))], None, true),
    ];
    for (n, (started, plan, sends, said, needs_pro)) in steps.into_iter().enumerate() {
        srv.reset().await;
        for (_, answer) in &sends {
            Mock::given(method("POST"))
                .and(path("/sync/history"))
                .respond_with(ResponseTemplate::new(201).set_body_json(answer))
                .up_to_n_times(1)
                .mount(&srv)
                .await;
        }
        Mock::given(path("/users/settings"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"user": {"name": "a"}, "account": {"id": 1, "type": plan}})))
            .mount(&srv)
            .await;
        let mut job = simkl_job("ep");
        job.rewatch = Some(Seen { started, last: false });
        assert!(store.enqueue("simkl", &format!("step{n}"), &job).unwrap());
        let r = run_pass(&t, &store).await;
        assert!(r.errors.is_empty(), "step {n}: {:?}", r.errors);
        assert_eq!(r.successes.first().map(|s| s.message.full()).as_deref(), said, "step {n}");
        assert_eq!(r.needs_pro, needs_pro, "step {n}");
        let got = srv.received_requests().await.unwrap();
        let ids = got.iter().filter(|r| r.url.path() == "/sync/history").map(|r| r.body_json::<serde_json::Value>().unwrap()["shows"][0]["rewatch_id"].as_u64());
        assert_eq!(ids.collect::<Vec<_>>(), sends.iter().map(|(id, _)| *id).collect::<Vec<_>>(), "step {n}");
        assert!(got[0].url.query().is_some_and(|q| q.contains("allow_rewatch=yes")), "step {n}");
    }
}

#[test]
fn old_simkl_rewatches_are_forgotten() {
    let mut kept = SimklRewatches::default();
    let of = |n: i64| (n, "title".to_owned());
    for n in 0..201 {
        kept.keep(of(n), 1);
    }
    kept.keep(of(200), 2);
    assert_eq!((kept.id(&of(0)), kept.id(&of(1)), kept.id(&of(200))), (None, Some(1), Some(2)));
}

/// Sent earlier today, an episode still goes out as part of a rewatch.
#[test]
fn rewatches_get_their_own_queue_keys() {
    let seen = |started| Some(Seen { started, last: false });
    assert_eq!(watch_id("ep1", None), "ep1");
    assert_ne!(watch_id("ep1", seen(700)), watch_id("ep1", None));
    assert_ne!(watch_id("ep1", seen(700)), watch_id("ep1", seen(900)));
}

#[tokio::test]
async fn worker_handles_errors() {
    let simkl_srv = MockServer::start().await;
    let anilist_srv = MockServer::start().await;
    // Simkl down: retryable.
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .respond_with(ResponseTemplate::new(503).set_body_string("down"))
        .mount(&simkl_srv)
        .await;
    // AniList token revoked.
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "data": null, "errors": [{"message": "Invalid token", "status": 401}]
        })))
        .mount(&anilist_srv)
        .await;

    let t = Tracker::new(simkl_srv.uri(), anilist_srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    store
        .enqueue("simkl", "simkl:ep1", &simkl_job("ep1"))
        .unwrap();
    store
        .enqueue("anilist", "anilist:ep1", &anilist_job("ep1"))
        .unwrap();
    store
        .enqueue("anilist", "anilist:ep2", &anilist_job("ep2"))
        .unwrap();

    let r = run_pass(&t, &store).await;
    assert!(r.successes.is_empty());
    assert_eq!(r.signed_out, vec![(Service::AniList, 1)]);
    assert!(!t.connected(Service::AniList));
    assert!(t.connected(Service::Simkl));
    // Simkl entry rescheduled; both AniList entries (the one that got
    // the 401 too) wait for a new sign-in.
    let pending = store.pending(10).unwrap();
    assert_eq!(pending.len(), 3, "{pending:?}");
    assert!(
        pending
            .iter()
            .all(|p| p.next_attempt_at > store::unix_now())
    );
    assert!(store.due(store::unix_now(), 10).unwrap().is_empty());
    assert!(
        sync_status_text(3, t.last_error().as_deref())
            .starts_with("3 updates waiting to sync · ")
    );
    let w = next_wait(&t, &store);
    assert!(w >= Duration::from_secs(1) && w <= MAX_IDLE);
    // Reconnecting makes them all due again.
    assert_eq!(store.retry_now(Some("anilist"), store::unix_now()).unwrap(), 2);
    assert_eq!(store.due(store::unix_now(), 10).unwrap().len(), 2);
}

/// Coming back to a page doesn't ask again; another account does.
#[tokio::test]
async fn who_you_follow_is_kept_until_the_account_changes() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Viewer": {"id": 1, "name": "me"}, "Page": {"mediaList": []}}
        })))
        // Whose account it is, once, and then who they follow twice.
        .expect(3)
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    let a = t.anilist_client("a.b.c");
    t.anilist_following(&a, 101).await.unwrap();
    t.anilist_following(&a, 101).await.unwrap();
    t.set_anilist(None);
    t.anilist_following(&a, 101).await.unwrap();
}

/// One details page: the status line, the rating and the next episode
/// ask at the same time.
#[tokio::test]
async fn lookups_are_shared_and_kept_while_nothing_changed() {
    let simkl_srv = MockServer::start().await;
    let anilist_srv = MockServer::start().await;
    let activities = |shows: &str| {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "tv_shows": {"all": shows, "rated_at": "r1"}, "anime": {"all": "a1", "rated_at": "r2"},
            "movies": {"all": "m1", "rated_at": "r3"}
        }))
    };
    Mock::given(path("/sync/activities")).respond_with(activities("s1")).up_to_n_times(2).expect(2).mount(&simkl_srv).await;
    Mock::given(path("/sync/activities")).respond_with(activities("s2")).expect(1).mount(&simkl_srv).await;
    Mock::given(path("/sync/watched"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{"result": true, "simkl": 5, "list": "watching"}])))
        .expect(2)
        .mount(&simkl_srv)
        .await;
    for list in ["shows", "anime"] {
        Mock::given(path(format!("/sync/ratings/{list}/1,2,3,4,5,6,7,8,9,10")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&simkl_srv)
            .await;
    }
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 28, "mediaListEntry": null}}
        })))
        .expect(1)
        .mount(&anilist_srv)
        .await;

    let t = Tracker::new(simkl_srv.uri(), anilist_srv.uri(), nowhere());
    let (s, a) = (t.simkl_client("cid", simkl::Grant::legacy("tok")), t.anilist_client("a.b.c"));
    let ids = Ids { tvdb: Some(77), ..Default::default() };
    let show = simkl::LookupKind::Show;
    let (w1, w2, rated, m1, m2) = tokio::join!(
        t.simkl_watch(&s, show, &ids),
        t.simkl_watch(&s, show, &ids),
        t.simkl_rated(&s, show),
        t.anilist_media(Service::AniList, &a, 101),
        t.anilist_media(Service::AniList, &a, 101),
    );
    assert_eq!(w1.unwrap(), w2.unwrap());
    assert_eq!(rated, Some(Vec::new()));
    assert_eq!(m1.unwrap(), m2.unwrap());

    // Two minutes on, Simkl says nothing changed: only that is asked.
    t.lookups.activities.clear();
    t.simkl_watch(&s, show, &ids).await.unwrap();
    // Then something did change: the status again, the ratings not.
    t.lookups.activities.clear();
    t.simkl_watch(&s, show, &ids).await.unwrap();
    t.simkl_rated(&s, show).await.unwrap();

    // An entry AniList saved shows without asking for it again.
    let entry = anilist::MediaListEntry { id: 9, media_id: 101, status: Some(ListStatus::Current), progress: Some(5), repeat: None, score: None, started_at: None, completed_at: None, created_at: None };
    t.anilist_saved(Service::AniList, &entry);
    assert_eq!(t.anilist_media(Service::AniList, &a, 101).await.unwrap().media_list_entry, Some(entry));
}

#[tokio::test]
async fn worker_rate_limit_pauses() {
    let simkl_srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "120"))
        .expect(1)
        .mount(&simkl_srv)
        .await;
    let t = Tracker::new(simkl_srv.uri(), "http://127.0.0.1:9".into(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    let store = store::Store::open_in_memory().unwrap();
    store.enqueue("simkl", "simkl:a", &simkl_job("a")).unwrap();
    store.enqueue("simkl", "simkl:b", &simkl_job("b")).unwrap();
    let _ = run_pass(&t, &store).await;
    // Second entry was not sent (paused), first was rescheduled.
    let paused = t.paused_for(Service::Simkl).expect("paused");
    assert!(paused > Duration::from_secs(100));
    assert_eq!(store.pending_count().unwrap(), 2);
    // Entry b is still due but the service is paused: wait ~ the pause.
    assert!(next_wait(&t, &store) > Duration::from_secs(100));
    // The other service isn't paused: its next try doesn't wait for that.
    store.enqueue("anilist", "anilist:c", &anilist_job("c")).unwrap();
    let c = store.pending_by_key("anilist:c").unwrap().unwrap();
    store.mark_failed(c.id, "away", true).unwrap();
    assert!(next_wait(&t, &store) <= store::BACKOFF_BASE);
}

#[test]
fn connected_messages() {
    assert_eq!(
        connected_message(Service::Simkl, &Ok(())),
        ("Connected to Simkl".to_owned(), false)
    );
    let (msg, error) = connected_message(Service::AniList, &Err(anyhow::anyhow!("locked")));
    assert!(error);
    assert!(msg.starts_with("Connected to AniList, but the sign-in couldn't be saved to the keychain (locked)"));
}

#[test]
fn env_override() {
    assert_eq!(env_or("KURAGARI_TEST_UNSET_VAR", "https://x"), "https://x");
}

#[tokio::test]
async fn worker_sends_ratings_and_skips_later_entries() {
    let simkl_srv = MockServer::start().await;
    let anilist_srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/ratings"))
        .and(body_string_contains("\"rating\":9"))
        .and(body_string_contains("\"shows\""))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "added": {"movies": 0, "shows": 1, "statuses": [{"response": {"status": "watching"}}]},
            "not_found": {"movies": [], "shows": []}
        })))
        .expect(1)
        .mount(&simkl_srv)
        .await;
    Mock::given(method("POST"))
        .and(path("/sync/ratings/remove"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "deleted": {"movies": 1}, "not_found": {"movies": [], "shows": []}
        })))
        .expect(1)
        .mount(&simkl_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("scoreRaw"))
        .and(body_string_contains("\"scoreRaw\":87"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 4, "repeat": 0, "score": 90}}
        })))
        .expect(1)
        .mount(&anilist_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 28, "format": "TV",
                "title": {"romaji": "Sousou no Frieren"},
                "mediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 4, "repeat": 0, "score": 0}}}
        })))
        .mount(&anilist_srv)
        .await;

    let t = Tracker::new(simkl_srv.uri(), anilist_srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    let show = SimklRate {
        show: true,
        title: "Frieren".into(),
        year: Some(2023),
        ids: Ids { tvdb: Some(77), ..Default::default() },
        rating: 7,
    };
    let job = |r: SimklRate| RateJob { item_id: "series1".into(), label: "Frieren".into(), rate: r };
    store.enqueue_replacing("simkl", &simkl_rate_key("series1", &Ids::default()), &job(show.clone())).unwrap();
    // Changed before it was sent: only the newer score goes out.
    store
        .enqueue_replacing("simkl", &simkl_rate_key("series1", &Ids::default()), &job(SimklRate { rating: 9, ..show.clone() }))
        .unwrap();
    // A film's rating cleared.
    let movie = RateJob {
        item_id: "movie1".into(),
        label: "Dune (2021)".into(),
        rate: SimklRate { show: false, title: "Dune".into(), year: Some(2021), ids: Ids { tmdb: Some(438631), ..Default::default() }, rating: 0 },
    };
    store.enqueue_replacing("simkl", &simkl_rate_key("movie1", &Ids::default()), &movie).unwrap();
    let season = RateJob {
        item_id: "series1".into(),
        label: "Frieren".into(),
        rate: AniListRate { media_id: 101, score: 87, status_if_new: ListStatus::Current, watched_to: None, unsure: None },
    };
    store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 101), &season).unwrap();
    assert_eq!(queued_score_in(&store, &simkl_rate_key("series1", &Ids::default())), Some(Some(90)));
    assert_eq!(queued_score_in(&store, &anilist_rate_key(Service::AniList, 101)), Some(Some(87)));
    assert_eq!(queued_score_in(&store, &simkl_rate_key("movie1", &Ids::default())), Some(None));
    // Waiting for Jellyfin: not this pass's business.
    store
        .enqueue(SERVICE_LATER, &later_key("ep9"), &serde_json::json!({"item_id": "ep9"}))
        .unwrap();

    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let mut msgs: Vec<_> = r.successes.iter().map(|s| format!("{}: {}", s.item_id, s.message.full())).collect();
    msgs.sort();
    assert_eq!(
        msgs,
        [
            "movie1: Rating cleared on Simkl",
            "series1: Rated 87/100 on AniList",
            "series1: Rated 9/10 on Simkl",
        ]
    );
    let left = store.pending(10).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].service, SERVICE_LATER);
    // Rating again right after: not blocked by the dedupe window.
    store.enqueue_replacing("simkl", &simkl_rate_key("series1", &Ids::default()), &job(show)).unwrap();
    assert_eq!(store.pending_count().unwrap(), 2);
}

#[test]
fn later_job_roundtrip() {
    let item = Item { id: "ep1".into(), kind: ItemKind::Episode, series_id: Some("s1".into()), ..Default::default() };
    let job = LaterJob { item_id: "ep1".into(), label: "Frieren S1E5".into(), item: item.clone(), simkl: true, anilist: false, mal: false, finished_at: None, accepted: false, rewatch: None, account: None, away_since: None };
    let store = store::Store::open_in_memory().unwrap();
    assert!(store.enqueue(SERVICE_LATER, &later_key("ep1"), &job).unwrap());
    let due = store.due_for(SERVICE_LATER, store::unix_now(), 10).unwrap();
    assert_eq!(due[0].payload_as::<LaterJob>().unwrap(), job);
    assert!(store.due_except(SERVICE_LATER, store::unix_now(), 10).unwrap().is_empty());
    // Entries saved before `finished_at` existed still decode.
    let mut old = serde_json::to_value(&job).unwrap();
    old.as_object_mut().unwrap().remove("finished_at");
    let old: LaterJob = serde_json::from_value(old).unwrap();
    assert_eq!(old.finished_at, None);
}

/// Fix match puts an AniList update back in line with what Simkl still
/// waited for: only AniList's part is past asking Settings.
#[test]
fn only_what_anilist_had_queued_ignores_settings() {
    let services = |simkl, anilist| Services { simkl, anilist, mal: false };
    let job = LaterJob {
        item_id: "ep1".into(),
        label: "Frieren S1E5".into(),
        item: Item::default(),
        simkl: true,
        anilist: true,
        mal: false,
        finished_at: None,
        accepted: false,
        rewatch: None,
        account: None,
        away_since: None,
    };
    assert_eq!((job.follows_settings(), job.goes_anyway()), (BOTH, services(false, false)));
    let job = LaterJob { accepted: true, ..job };
    assert_eq!((job.follows_settings(), job.goes_anyway()), (services(true, false), services(false, true)));
}

/// Twelve episodes marked watched at once: one request to Simkl, and
/// one look and one save on AniList.
#[tokio::test]
async fn a_season_marked_at_once_takes_few_requests() {
    let simkl_srv = MockServer::start().await;
    let anilist_srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "added": {"movies": 0, "shows": 1, "episodes": 11},
            "not_found": {"movies": [], "shows": [], "episodes": [
                {"ids": {"tvdb": "77"}, "seasons": [{"number": 1, "episodes": [{"number": 12}]}]}
            ]}
        })))
        .expect(1)
        .mount(&simkl_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .and(body_string_contains("\"progress\":12"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 12, "repeat": 0}}
        })))
        .expect(1)
        .mount(&anilist_srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 28, "format": "TV", "title": {}, "mediaListEntry": null}}
        })))
        .expect(1)
        .mount(&anilist_srv)
        .await;
    let t = Tracker::new(simkl_srv.uri(), anilist_srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    for n in 1..=12u32 {
        let id = format!("ep{n}");
        let mut job = simkl_job(&id);
        job.label = format!("Show S1E{n}");
        job.media.episode = Some(n);
        store.enqueue("simkl", &format!("simkl:{id}"), &job).unwrap();
        store.enqueue("anilist", &format!("anilist:{id}"), &AniListJob { episode: n, ..anilist_job(&id) }).unwrap();
    }
    let r = run_pass(&t, &store).await;
    assert_eq!(r.toasts, ["Simkl couldn't find “Show S1E12”"]);
    assert_eq!(success_toast(&r.successes.iter().collect::<Vec<_>>()).as_deref(), Some("Synced 12 watched items to your trackers"));
    assert_eq!(store.pending_count().unwrap(), 0);
}

/// Simkl refuses a request with several updates: each goes on its own,
/// so only the bad one is lost.
#[tokio::test]
async fn one_refused_update_doesnt_take_the_others_along() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("\"number\":13"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({"error": "wrong_parameter"})))
        .expect(2)
        .mount(&srv)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({"added": {"episodes": 1}})))
        .expect(2)
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    let store = store::Store::open_in_memory().unwrap();
    for n in 12..=14u32 {
        let mut job = simkl_job(&format!("ep{n}"));
        job.media.episode = Some(n);
        store.enqueue("simkl", &format!("simkl:ep{n}"), &job).unwrap();
    }
    let r = run_pass(&t, &store).await;
    assert_eq!((r.successes.len(), r.toasts.len()), (2, 1));
    assert_eq!(store.pending_count().unwrap(), 0);
}

/// Simkl misses something without saying what in a way we know: asked
/// one by one, it is told apart.
#[tokio::test]
async fn an_unclear_answer_is_asked_again_one_by_one() {
    let srv = MockServer::start().await;
    let missing = |n: u32| ResponseTemplate::new(201).set_body_json(serde_json::json!({
        "not_found": {"movies": [], "shows": [{"ids": {"tvdb": n}}], "episodes": []}
    }));
    let sent = |n: u32| body_string_contains(format!("\"number\":{n}"));
    Mock::given(sent(12)).and(sent(13)).respond_with(missing(77)).expect(1).with_priority(1).mount(&srv).await;
    Mock::given(sent(13)).respond_with(missing(77)).expect(1).with_priority(2).mount(&srv).await;
    Mock::given(sent(12))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({"added": {"episodes": 1}})))
        .expect(1)
        .with_priority(2)
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    let store = store::Store::open_in_memory().unwrap();
    for n in 12..=13u32 {
        let mut job = simkl_job(&format!("ep{n}"));
        job.media.episode = Some(n);
        store.enqueue("simkl", &format!("simkl:ep{n}"), &job).unwrap();
    }
    let r = run_pass(&t, &store).await;
    assert_eq!((r.successes.len(), r.toasts.len()), (1, 1));
}

/// The message says what the list has now, not what was asked for.
#[tokio::test]
async fn an_episode_past_the_end_is_told_as_the_last() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 12}}
        })))
        .mount(&srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 12, "format": "TV", "title": {}, "mediaListEntry":
                {"id": 9, "mediaId": 101, "status": "CURRENT", "progress": 11}}}
        })))
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    let job = AniListJob { episode: 13, label: "Frieren S1E13".into(), ..anilist_job("ep") };
    store.enqueue("anilist", "anilist:ep", &job).unwrap();
    let r = run_pass(&t, &store).await;
    let said = success_toast(&r.successes.iter().collect::<Vec<_>>());
    assert_eq!(said.as_deref(), Some("Frieren S1E13: Marked watched on AniList: Ep 12"), "{:?}", r.errors);
}

/// Several episodes of a rewatch at once, the last among them.
#[tokio::test]
async fn a_rewatch_marked_at_once_counts_once() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "COMPLETED", "progress": 3, "repeat": 1}}
        })))
        .expect(1)
        .mount(&srv)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 3, "format": "TV", "title": {}, "mediaListEntry":
                {"id": 9, "mediaId": 101, "status": "COMPLETED", "progress": 3, "repeat": 0}}}
        })))
        .expect(1)
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let store = store::Store::open_in_memory().unwrap();
    for n in 1..=3 {
        let job = AniListJob { episode: n, rewatch: Some(Seen { started: 700, last: n == 3 }), ..anilist_job("ep") };
        store.enqueue("anilist", &format!("ep{n}@700"), &job).unwrap();
    }
    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(rewatch_marks(&store, Service::AniList)[&101], RewatchMark { started: 700, repeat: 0, begun: true, done: true });
}

#[test]
fn jellyfins_dates_are_read() {
    let mut ep = episode(1, 1, &[]);
    assert_eq!(watched_at(&ep), None);
    let date = |d: &str| Some(jellyfin::UserData { last_played_date: Some(d.into()), ..Default::default() });
    ep.user_data = date("2026-12-22T13:16:18.5535389Z");
    assert_eq!(watched_at(&ep), Some(1_797_945_378));
    ep.user_data = date("soon");
    assert_eq!(watched_at(&ep), None);
}

#[test]
fn watched_run_stops_at_a_gap() {
    let ep = |n: i32, end: Option<i32>| Item {
        kind: ItemKind::Episode,
        index_number: Some(n),
        index_number_end: end,
        ..Default::default()
    };
    assert_eq!(watched_run(&[], 1), 0);
    assert_eq!(watched_run(&[ep(3, None), ep(1, Some(2)), ep(3, None)], 1), 3);
    assert_eq!(watched_run(&[ep(1, None), ep(3, None)], 1), 1);
    assert_eq!(watched_run(&[ep(2, None)], 1), 0);
    // Numbered on from the season before.
    assert_eq!(watched_run(&[ep(13, None), ep(14, None)], 13), 2);
}

/// AniList with entry 101, on the list with `status` or not at all.
/// Saving answers with a completed entry.
async fn anilist_with(status: Option<&str>) -> (MockServer, Tracker) {
    let srv = MockServer::start().await;
    let entry = status.map(|s| serde_json::json!({"id": 9, "mediaId": 101, "status": s, "progress": 0, "repeat": 0}));
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "COMPLETED", "progress": 12, "repeat": 0}}
        })))
        .with_priority(1)
        .mount(&srv)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 12, "format": "TV", "title": {"romaji": "Frieren"}, "mediaListEntry": entry}}
        })))
        .mount(&srv)
        .await;
    let t = Tracker::new("http://127.0.0.1:9".into(), srv.uri(), nowhere());
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    (srv, t)
}

/// Variables of the list entries saved.
async fn saved(srv: &MockServer) -> Vec<serde_json::Value> {
    srv.received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok())
        .filter(|b| b["query"].as_str().is_some_and(|q| q.contains("SaveMediaListEntry")))
        .map(|b| b["variables"].clone())
        .collect()
}

#[tokio::test]
async fn a_season_rated_without_jellyfin_is_checked_later_if_it_was_added() {
    for (status, checks) in [(None, 1), (Some("PAUSED"), 0)] {
        let (srv, t) = anilist_with(status).await;
        let store = store::Store::open_in_memory().unwrap();
        let season = UnsureSeason {
            account: ("server1".into(), "user1".into()),
            series_id: "series1".into(),
            season_id: "season1".into(),
            number: Some(1),
        };
        let job = RateJob {
            item_id: "series1".into(),
            label: "Frieren".into(),
            rate: AniListRate { media_id: 101, score: 87, status_if_new: ListStatus::Current, watched_to: None, unsure: Some(season.clone()) },
        };
        store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 101), &job).unwrap();
        let r = run_pass(&t, &store).await;
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        // The rating itself doesn't wait.
        assert_eq!(saved(&srv).await.len(), 1);
        let left = store.pending(10).unwrap();
        assert_eq!(left.len(), checks);
        if let Some(it) = left.first() {
            assert_eq!(it.service, SERVICE_LATER);
            assert_eq!(it.payload_as::<SeasonCheck>().unwrap().season, season);
            assert!(it.payload_as::<LaterJob>().is_err());
            drop_season_checks(&store, Service::AniList);
            assert_eq!(store.pending_count().unwrap(), 0);
        }
    }
}

#[tokio::test]
async fn a_rated_season_is_completed_only_when_covered_and_untouched() {
    for (status, watched, completes) in [
        (Some("CURRENT"), 12, true),
        // The Jellyfin season goes on into the next entry.
        (Some("CURRENT"), 24, true),
        (Some("CURRENT"), 11, false),
        (Some("DROPPED"), 12, false),
        (None, 12, false),
    ] {
        let (srv, t) = anilist_with(status).await;
        let store = store::Store::open_in_memory().unwrap();
        let job = CompleteJob { item_id: "series1".into(), label: "Frieren".into(), media_id: 101, complete: watched, number: Some(1) };
        store.enqueue_replacing("anilist", "anilist:complete:101", &job).unwrap();
        let r = run_pass(&t, &store).await;
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(store.pending_count().unwrap(), 0);
        let saved = saved(&srv).await;
        assert_eq!(saved.len(), usize::from(completes), "{status:?} {watched}");
        if completes {
            assert_eq!(saved[0]["status"], "COMPLETED");
            assert_eq!(saved[0]["progress"], 12);
        }
    }
}

#[test]
fn a_corrected_match_drops_the_completion_of_the_old_entry() {
    let store = store::Store::open_in_memory().unwrap();
    let job = |title: &str, media_id, number| CompleteJob {
        item_id: title.into(),
        label: String::new(),
        media_id,
        complete: 12,
        number: Some(number),
    };
    store.enqueue_replacing("anilist", "a", &job("show", 5, 2)).unwrap();
    store.enqueue_replacing("anilist", "b", &job("show", 6, 2)).unwrap();
    store.enqueue_replacing("anilist", "c", &job("other", 5, 2)).unwrap();
    store.enqueue_replacing("anilist", "d", &job("show", 5, 1)).unwrap();
    let title = Item { id: "show".into(), ..Default::default() };
    let fixed = |before| Corrected { title: &title, items: &[], season: Some(2), anilist: true, before, now: Some(7), ratings: true };
    drop_completion(&store, &fixed(None)).unwrap();
    assert_eq!(store.pending_count().unwrap(), 4);
    drop_completion(&store, &fixed(Some(5))).unwrap();
    let left: Vec<_> = store.pending(10).unwrap().into_iter().map(|p| p.dedupe_key).collect();
    assert_eq!(left, ["b", "c", "d"]);
}

#[test]
fn ratings_queued_by_older_versions_still_decode() {
    let old = serde_json::json!({"media_id": 101, "score": 87, "status_if_new": "CURRENT"});
    assert_eq!(serde_json::from_value::<AniListRate>(old).unwrap().unsure, None);
}

#[test]
fn hundred_point_scores_round_for_simkl() {
    assert_eq!([1, 4, 5, 14, 15, 83, 85, 94, 95, 100].map(to_ten), [1, 1, 1, 1, 2, 8, 9, 9, 10, 10]);
}

#[test]
fn a_given_score_shows_as_the_service_keeps_it() {
    for (on, kept) in [(Service::AniList, 83), (Service::MyAnimeList, 80), (Service::Simkl, 80)] {
        let mut t = RatingTarget::made_up(on);
        t.rated(Some(83));
        assert_eq!((t.current, t.waiting), (Some(kept), true), "{on:?}");
        t.rated(None);
        assert_eq!((t.current, t.waiting), (None, true), "{on:?}");
    }
}

#[test]
fn another_season_is_never_rated_on_the_last_ones_entry() {
    for button in [true, false] {
        let mut targets: Vec<_> = Service::ALL.map(RatingTarget::made_up).into();
        leave_season(&mut targets, button);
        assert_eq!(targets.iter().map(|t| t.service).collect::<Vec<_>>(), ["Simkl"], "button: {button}");
    }
}

#[test]
fn the_rate_button_stays_while_another_season_is_looked_up() {
    let stays = |on: &[Service], button| leave_season(&mut on.iter().map(|s| RatingTarget::made_up(*s)).collect(), button);
    assert!(stays(&[Service::AniList], true));
    assert!(stays(&[Service::MyAnimeList], true));
    assert!(stays(&[], true), "a third season picked before the second was known");
    assert!(!stays(&[Service::AniList], false), "there was none, or nobody can be asked");
}

#[test]
fn only_an_error_of_the_server_itself_is_about_one_title() {
    let away = |status| Away::from(&jellyfin::Error::Status { status, body: String::new() }).map(|a| a.this_title);
    assert_eq!(away(500), Some(true));
    for status in [429, 502, 503, 504] {
        assert_eq!(away(status), Some(false), "{status}");
    }
    assert_eq!(away(400), None);
}

#[test]
fn the_file_with_the_entrys_first_episode_is_known() {
    let file = |first: i32, last: Option<i32>| Item {
        kind: ItemKind::Episode,
        index_number: Some(first),
        index_number_end: last,
        ..Default::default()
    };
    assert!(holds_first(&file(1, None), 1));
    assert!(!holds_first(&file(3, None), 3));
    assert!(holds_first(&file(1, Some(2)), 2));
    // Episode 13 of the season is the first of AniList's second part.
    assert!(holds_first(&file(13, None), 1));
    // Picked by hand, with a file that goes on past the entry's end.
    let first = |offset, item: &Item| {
        let pick = Pick { id: 5, title: String::new(), note: String::new(), offset, episodes: Some(3) };
        anilist_from_fix(item, &Choice::Use(pick)).unwrap().first
    };
    assert!(!first(0, &file(2, Some(4))));
    assert!(first(0, &file(1, Some(4))));
    assert!(first(-12, &file(13, None)));
}

/// The first episode's update waits after a failed try: the second's
/// still says when the show was begun.
#[tokio::test]
async fn waiting_updates_give_their_dates() {
    let noon = |day| crate::dates::unix_at(crate::dates::date(2026, 12, day).unwrap().at(12, 0, 0, 0)).unwrap();
    let srv = MockServer::start().await;
    Mock::given(body_string_contains("Media(id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"Media": {"id": 101, "episodes": 2, "format": "TV", "title": {}, "mediaListEntry": null}}
        })))
        .mount(&srv)
        .await;
    Mock::given(body_string_contains("SaveMediaListEntry"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"SaveMediaListEntry": {"id": 9, "mediaId": 101, "status": "COMPLETED", "progress": 2}}
        })))
        .mount(&srv)
        .await;
    let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    let job = |episode, day| AniListJob { episode, first: episode == 1, watched_at: Some(noon(day)), ..anilist_job("ep") };
    let later = store::unix_now() + 3600;
    let store = store::Store::open_in_memory().unwrap();
    store.enqueue_at("anilist", "anilist:e1", &job(1, 4), later).unwrap();
    store.enqueue("anilist", "anilist:e2", &job(2, 9)).unwrap();
    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let saved = &saved(&srv).await[0];
    assert_eq!((&saved["startedAt"]["day"], &saved["completedAt"]["day"]), (&4.into(), &9.into()));
}

#[tokio::test]
async fn cancelling_while_the_token_is_saved_takes_it_back() {
    test_secrets();
    let saved = || store::secrets::get("test.tracker").unwrap();
    // Cancelled before, during, and not at all.
    assert!(save_token("test.tracker", "a".into(), || false).await.is_none());
    assert_eq!(saved(), None);
    let checks = std::cell::Cell::new(0);
    let until_saved = || checks.replace(checks.get() + 1) == 0;
    assert!(save_token("test.tracker", "b".into(), until_saved).await.is_none());
    assert_eq!(checks.get(), 2);
    assert_eq!(saved(), None);
    assert!(save_token("test.tracker", "c".into(), || true).await.unwrap().is_ok());
    assert_eq!(saved().as_deref(), Some("c"));
    // Cancelled right after: gone, unless a new sign-in has started.
    forget_token("test.tracker", || false).await;
    assert_eq!(saved().as_deref(), Some("c"));
    forget_token("test.tracker", || true).await;
    assert_eq!(saved(), None);
}

/// Keeps the secrets of tests in memory instead of the real keychain. One
/// for all tests, so each uses names of its own.
fn test_secrets() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| store::secrets::install(store::secrets::Secrets::in_memory()));
}

/// An app without a window or settings.
pub(crate) struct TestApp {
    store: store::Store,
    rt: tokio::runtime::Handle,
    jf: Mutex<Option<jellyfin::Client>>,
    rules: Mutex<Rules>,
    /// The show saved with its downloads.
    kept: Mutex<Option<KeptSeries>>,
    /// What it was told, as text.
    told: Mutex<Vec<String>>,
    dir: PathBuf,
}

impl TestApp {
    fn set_jf(&self, client: Option<jellyfin::Client>) {
        *self.jf.lock().unwrap() = client;
    }

    fn has_heard(&self, words: &str) -> bool {
        self.told.lock().unwrap().iter().any(|n| n.contains(words))
    }

    async fn hears(&self, words: &str) {
        let start = std::time::Instant::now();
        while !self.has_heard(words) {
            assert!(start.elapsed() < Duration::from_secs(5), "never heard {words:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

impl Host for TestApp {
    fn store(&self) -> &store::Store {
        &self.store
    }

    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    fn jf(&self) -> Option<jellyfin::Client> {
        self.jf.lock().unwrap().clone()
    }

    fn cache_dir(&self) -> &Path {
        &self.dir
    }

    fn rules(&self) -> Rules {
        self.rules.lock().unwrap().clone()
    }

    fn shows(&self, _: MessageGroup) -> bool {
        true
    }

    fn toast(self: &Arc<Self>, _: impl Into<String>, _: bool) {}

    fn tell(self: &Arc<Self>, news: News) {
        self.told.lock().unwrap().push(format!("{news:?}"));
    }

    fn changed(_: Change<'_>) {}

    fn on_main(&self, f: impl FnOnce() + Send + 'static) {
        f();
    }

    fn open_url(self: &Arc<Self>, _: &str) {}

    async fn count_down(&self, _: Duration) {}

    fn keep_until_exit(&self, _: tokio::task::JoinHandle<()>) {}

    fn finished_here(self: &Arc<Self>, _: &Item) -> Option<Seen> {
        None
    }

    fn would_finish(self: &Arc<Self>, items: &[Item]) -> Vec<Option<Seen>> {
        vec![None; items.len()]
    }

    fn kept_series(self: &Arc<Self>, id: &str) -> Option<KeptSeries> {
        self.kept.lock().unwrap().clone().filter(|k| k.item.id == id)
    }

    fn unsynced_watched(&self, _: &str, _: &(String, String)) -> Vec<Item> {
        Vec::new()
    }
}

/// An app signed in to the Jellyfin at `url` as `user1`.
pub(crate) fn app_with_jellyfin(url: &str, server: &str) -> Arc<TestApp> {
    let session = jellyfin::Session {
        server_id: server.into(),
        user_id: "user1".into(),
        access_token: "token".into(),
        ..Default::default()
    };
    let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
    Arc::new(TestApp {
        store: store::Store::open_in_memory().unwrap(),
        rt: tokio::runtime::Handle::current(),
        jf: Mutex::new(Some(jellyfin::Client::new(url, device).unwrap().with_session(session))),
        rules: Mutex::default(),
        kept: Mutex::default(),
        told: Mutex::default(),
        dir: std::env::temp_dir().join("kuragari-test-nothing-is-written-here"),
    })
}

/// An episode finished while Jellyfin was away, for both services.
fn finished_offline(app: &Arc<impl Host>) {
    let item = Item { series_id: Some("series1".into()), ..episode(1, 5, &[]) };
    let job = serde_json::json!({
        "item_id": item.id, "label": "Frieren S1E5", "item": item, "simkl": true, "anilist": true,
        "finished_at": 1_700_000_000, "account": ["server1", "user1"],
    });
    assert!(app.store().enqueue(SERVICE_LATER, &later_key(&item.id), &job).unwrap());
}

async fn jellyfin_answers(status: u16) -> MockServer {
    let srv = MockServer::start().await;
    let series = series(&[("Tvdb", "123"), ("AniList", "101")]);
    let answer = ResponseTemplate::new(status).set_body_json(Item { id: "series1".into(), ..series });
    Mock::given(method("GET")).respond_with(answer).mount(&srv).await;
    srv
}

fn both_signed_in() -> Arc<Tracker> {
    both_signed_in_at("http://127.0.0.1:9")
}

fn both_signed_in_at(server: &str) -> Arc<Tracker> {
    let t = Tracker::new(server.into(), server.into(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    knows_lists(&t, LISTS);
    Arc::new(t)
}

/// Signs the whole process in to both services, at one server that lasts as
/// long as it does. For code that asks for the sign-ins itself. Without
/// anything mounted, the server answers 404.
pub(crate) async fn signed_in_here() -> &'static MockServer {
    static SERVER: tokio::sync::OnceCell<MockServer> = tokio::sync::OnceCell::const_new();
    let server = SERVER.get_or_init(|| async { MockServer::builder().start().await }).await;
    TRACKER.get_or_init(|| both_signed_in_at(&server.uri()));
    server
}

/// [`signed_in_here`], with nothing mounted and for one test at a time: for
/// those that need answers.
pub(crate) async fn signed_in_alone() -> (&'static MockServer, tokio::sync::MutexGuard<'static, ()>) {
    static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let alone = ALONE.lock().await;
    let server = signed_in_here().await;
    server.reset().await;
    (server, alone)
}

#[tokio::test]
async fn anime_lists_are_checked_once_a_day() {
    let (server, dir) = (MockServer::start().await, tempfile::tempdir().unwrap());
    let sources = animemap::Sources { fribb_url: format!("{}/fribb", server.uri()), anime_lists_url: format!("{}/lists", server.uri()) };
    let t = Tracker::new("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into(), nowhere());
    // Not in use yet: nothing to keep up to date.
    t.check_lists(dir.path(), &sources).await;
    knows_lists(&t, "<anime-list></anime-list>");
    t.check_lists(dir.path(), &sources).await;
    assert!(server.received_requests().await.unwrap().is_empty(), "it isn't due");

    let has = async |id| t.mapper(dir.path()).await.unwrap().anilist_for_anidb(id);
    t.lists_are_due();
    assert!(!t.check_lists(dir.path(), &sources).await);
    assert_eq!(server.received_requests().await.unwrap().len(), 2, "and the old ones stay without an answer");
    assert!(!t.lists_are_current());
    assert_eq!(has(9).await, None);
    t.check_lists(dir.path(), &sources).await;
    assert_eq!(server.received_requests().await.unwrap().len(), 2, "not at once again");

    let answer = |p: &'static str, body: &'static str| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_string(body)).mount(&server);
    answer("/fribb", r#"[{"type":"TV","anidb_id":9,"anilist_id":900}]"#).await;
    answer("/lists", r#"<anime-list><anime anidbid="9" tvdbid="77" defaulttvdbseason="1"/></anime-list>"#).await;
    t.lists_are_due();
    assert!(t.check_lists(dir.path(), &sources).await, "what waits for them goes on");
    assert!(t.lists_are_current());
    assert_eq!(has(9).await, Some(900), "in use without a restart");
}

/// Its anime lists, so it doesn't download the real ones.
fn knows_lists(t: &Tracker, lists: &str) {
    let mapper = animemap::Mapper::from_slices(FRIBB.as_bytes(), lists.as_bytes()).expect("lists");
    assert!(t.knows_lists(mapper));
}

fn waiting_services(store: &store::Store) -> Vec<String> {
    let mut s: Vec<String> = store.pending(10).unwrap().into_iter().map(|p| p.service).collect();
    s.sort();
    s
}

#[tokio::test]
async fn offline_episodes_wait_for_a_new_jellyfin_sign_in() {
    let srv = jellyfin_answers(401).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    finished_offline(&app);
    let t = both_signed_in();
    resolve_later(&app, &t).await;
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER]);
    // Signed in again: both get it.
    let srv = jellyfin_answers(200).await;
    app.set_jf(app_with_jellyfin(&srv.uri(), "server1").jf());
    app.store().retry_now(None, store::unix_now()).unwrap();
    resolve_later(&app, &t).await;
    assert_eq!(waiting_services(app.store()), ["anilist", "simkl"]);
}

#[tokio::test]
async fn offline_episodes_wait_for_their_own_server() {
    // Another server, which doesn't have the series.
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server2");
    finished_offline(&app);
    resolve_later(&app, &both_signed_in()).await;
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER]);
}

#[tokio::test]
async fn offline_episodes_wait_for_a_signed_out_tracker() {
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    finished_offline(&app);
    let t = both_signed_in();
    t.set_anilist(None);
    resolve_later(&app, &t).await;
    // Simkl doesn't wait for AniList.
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER, "simkl"]);
    // Nor does the next episode of the show for this one.
    let waits = app.store().pending(10).unwrap().into_iter().find(|p| p.service == SERVICE_LATER).unwrap();
    assert_eq!(waits.payload["simkl"], false);
    let next = Item { id: "ep2".into(), series_id: Some("series1".into()), ..episode(1, 6, &[]) };
    let job = serde_json::json!({ "item_id": "ep2", "label": "Frieren S1E6", "item": next, "simkl": true, "anilist": true });
    app.store().enqueue(SERVICE_LATER, "later:ep2", &job).unwrap();
    app.store().retry_now(None, store::unix_now()).unwrap();
    resolve_later(&app, &t).await;
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER, SERVICE_LATER, "simkl", "simkl"]);
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    app.store().retry_now(None, store::unix_now()).unwrap();
    resolve_later(&app, &t).await;
    assert_eq!(waiting_services(app.store()), ["anilist", "anilist", "simkl", "simkl"]);
}

#[tokio::test]
async fn rating_a_season_completes_it_only_once_it_is_over() {
    // Entry 101 has 12 episodes.
    for (watched_to, status) in [(5, "CURRENT"), (12, "COMPLETED"), (24, "COMPLETED")] {
        let (srv, t) = anilist_with(None).await;
        let store = store::Store::open_in_memory().unwrap();
        let rate = serde_json::json!({ "media_id": 101, "score": 87, "status_if_new": "COMPLETED", "watched_to": watched_to });
        let job = serde_json::json!({ "item_id": "series1", "label": "Frieren", "rate": rate });
        store.enqueue_replacing("anilist", &anilist_rate_key(Service::AniList, 101), &job).unwrap();
        let r = run_pass(&t, &store).await;
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(saved(&srv).await[0]["status"], status, "watched up to {watched_to}");
    }
}

#[test]
fn a_season_counts_up_to_its_last_episode_there() {
    let ep = |season, n, played| Item { user_data: Some(jellyfin::UserData { played, ..Default::default() }), ..episode(season, n, &[]) };
    assert_eq!(Season::of(&[]), Season::Going);
    assert_eq!(Season::first_of(&[Item { index_number: None, ..ep(1, 1, true) }, ep(1, 0, true)]), None);
    assert_eq!(Season::of(&[ep(1, 1, true), ep(1, 2, false)]), Season::Going);
    assert_eq!(Season::of(&[ep(1, 2, true), ep(1, 1, true)]), Season::Done { first: 1, last: 2 });
    // Numbered on from the last season, with a file for two and one missing.
    let double = Item { index_number_end: Some(17), ..ep(2, 16, true) };
    assert_eq!(Season::of(&[ep(2, 13, true), ep(2, 14, true), double]), Season::Done { first: 13, last: 17 });
    // A special among them.
    assert_eq!(Season::of(&[ep(1, 1, true), ep(1, 2, true), ep(0, 9, true)]), Season::Done { first: 1, last: 2 });
    let numbered_on = [ep(0, 1, true), ep(2, 13, true), ep(2, 14, true)];
    assert_eq!(Season::of(&numbered_on), Season::Done { first: 13, last: 14 });
    assert_eq!(Season::first_of(&numbered_on).and_then(|e| e.index_number), Some(13));
}

#[test]
fn a_disconnected_service_gets_nothing_that_waited() {
    let store = store::Store::open_in_memory().unwrap();
    let job = |simkl, anilist| serde_json::json!({ "item_id": "e", "simkl": simkl, "anilist": anilist, "finished_at": 5 });
    store.enqueue(SERVICE_LATER, "later:both", &job(true, true)).unwrap();
    store.enqueue(SERVICE_LATER, "later:anilist", &job(false, true)).unwrap();
    drop_later(&store, Service::AniList).unwrap();
    let left = store.pending(10).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].dedupe_key.as_str(), &left[0].payload), ("later:both", &job(true, false)));
}

#[test]
fn a_rated_season_is_counted_in_its_entry() {
    let season = Season::Done { first: 1, last: 24 };
    let pick = |offset| Pick { id: 5, title: String::new(), note: String::new(), offset, episodes: Some(12) };
    // One library season for two entries, matched by hand.
    assert_eq!(season.end_in(&pick(0)), Some(12));
    assert_eq!(season.end_in(&pick(-12)), Some(12));
    assert_eq!(season.end_in(&pick(-30)), None);
    assert_eq!(Season::Done { first: 1, last: 5 }.end_in(&pick(0)), Some(5));
    // The second entry of a split season, placed by library episode 13.
    assert_eq!(season.end_from(13, 1), Some(12));
    assert_eq!(season.end_from(1, 1), Some(24));
    assert_eq!(Season::Going.end_from(1, 1), None);
}

#[tokio::test]
async fn an_update_waits_a_month_for_its_account() {
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server2");
    finished_offline(&app);
    let waiting = || app.store().pending(10).unwrap().pop();
    // It waited long already, for something else: the month starts now.
    let now = store::unix_now();
    let mut job = waiting().unwrap().payload;
    job["finished_at"] = serde_json::Value::Null;
    app.store().enqueue_replacing_at(SERVICE_LATER, "later:ep", &job, now - 90 * 24 * 3600).unwrap();
    let old = waiting().unwrap();
    assert_eq!(old.dedupe_key, "later:ep");
    let t = both_signed_in();
    resolve_later(&app, &t).await;
    let it = app.store().pending_by_key("later:ep").unwrap().unwrap();
    assert_eq!(it.payload["finished_at"], old.created_at);
    let since = it.payload["away_since"].as_i64().unwrap();
    assert!(since >= now);
    // Back with Jellyfin down: a later absence is counted from its own start.
    let down = jellyfin_answers(503).await;
    let other = app.jf();
    app.set_jf(app_with_jellyfin(&down.uri(), "server1").jf());
    resolve_later(&app, &t).await;
    let back = app.store().pending_by_key("later:ep").unwrap().unwrap();
    assert!(back.payload.get("away_since").is_none());
    app.set_jf(other);
    let mut job = it.payload;
    job["away_since"] = (since - 31 * 24 * 3600).into();
    app.store().enqueue_replacing(SERVICE_LATER, "later:ep", &job).unwrap();
    resolve_later(&app, &t).await;
    assert!(app.store().pending_by_key("later:ep").unwrap().is_none());
}

#[tokio::test]
async fn another_user_of_the_server_sends_what_they_can_see() {
    let watched_by_user2 = |app: &Arc<TestApp>| {
        finished_offline(app);
        let it = app.store().pending(1).unwrap().pop().unwrap();
        let mut job = it.payload;
        job["account"] = serde_json::json!(["server1", "user2"]);
        app.store().enqueue_replacing(SERVICE_LATER, &it.dedupe_key, &job).unwrap();
    };
    for (status, waits) in [(200, false), (404, true), (403, true)] {
        let srv = jellyfin_answers(status).await;
        let app = app_with_jellyfin(&srv.uri(), "server1");
        watched_by_user2(&app);
        resolve_later(&app, &both_signed_in()).await;
        assert_eq!(waiting_services(app.store()) == [SERVICE_LATER], waits, "{status}");
    }
}

#[test]
fn an_update_for_one_service_has_its_own_key() {
    let store = store::Store::open_in_memory().unwrap();
    let job = |simkl, anilist, at| LaterJob {
        item_id: "ep1".into(),
        label: String::new(),
        item: episode(1, 1, &[]),
        simkl,
        anilist,
        mal: false,
        finished_at: Some(at),
        accepted: false,
        rewatch: None,
        account: None,
        away_since: None,
    };
    // AniList was signed out when it was matched; then it is seen again.
    let (old, new) = (job(false, true, 5), job(true, false, 900));
    assert!(store.enqueue(SERVICE_LATER, &old.key(), &old).unwrap());
    assert!(store.enqueue(SERVICE_LATER, &new.key(), &new).unwrap());
    done_with_later(&store, &new.key()).unwrap();
    let left = store.pending(10).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].payload_as::<LaterJob>().unwrap(), old);
    assert_eq!(job(true, true, 5).key(), later_key("ep1"));
}

#[tokio::test]
async fn each_service_gets_only_the_libraries_it_tracks() {
    let srv = MockServer::start().await;
    let above = serde_json::json!([
        { "Id": "series1", "Type": "Series" },
        { "Id": "anime", "Type": "CollectionFolder" },
    ]);
    Mock::given(path("/Items/ep1/Ancestors")).respond_with(ResponseTemplate::new(200).set_body_json(above)).mount(&srv).await;
    let answer = Item { id: "series1".into(), ..series(&[("Tvdb", "123"), ("AniList", "101")]) };
    Mock::given(path("/Items/series1")).respond_with(ResponseTemplate::new(200).set_body_json(answer)).mount(&srv).await;
    let prefs = |simkl: &[&str], anilist: &[&str]| Rules {
        simkl_untracked: simkl.iter().map(|l| l.to_string()).collect(),
        anilist_untracked: anilist.iter().map(|l| l.to_string()).collect(),
        ..Default::default()
    };
    let anime: &[&str] = &["anime"];
    for (simkl_off, anilist_off, sent) in [
        (anime, &["films"][..], &["anilist"][..]),
        (&["films"], anime, &["simkl"]),
        (anime, anime, &[]),
        (&["films"], &["films"], &["anilist", "simkl"]),
    ] {
        let app = app_with_jellyfin(&srv.uri(), "server1");
        finished_offline(&app);
        resolve_later_with(&app, &both_signed_in(), &prefs(simkl_off, anilist_off)).await;
        assert_eq!(waiting_services(app.store()), sent, "off for Simkl: {simkl_off:?}, for AniList: {anilist_off:?}");
    }

    // AniList is signed out: what it doesn't track doesn't wait for it.
    let t = both_signed_in();
    t.set_anilist(None);
    let app = app_with_jellyfin(&srv.uri(), "server1");
    finished_offline(&app);
    resolve_later_with(&app, &t, &prefs(&[], anime)).await;
    assert_eq!(waiting_services(app.store()), ["simkl"]);
    // What only AniList tracks does, and Simkl never gets it.
    let app = app_with_jellyfin(&srv.uri(), "server1");
    finished_offline(&app);
    resolve_later_with(&app, &t, &prefs(anime, &[])).await;
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER]);
    assert_eq!(app.store().pending(1).unwrap()[0].payload["simkl"], false);
}

#[tokio::test]
async fn anime_goes_where_the_setting_says() {
    use crate::my_list::AnimeOn;
    let srv = MockServer::start().await;
    let anime = Item { id: "series1".into(), ..series(&[("Tvdb", "123"), ("AniList", "101")]) };
    Mock::given(path("/Items/series1")).respond_with(ResponseTemplate::new(200).set_body_json(anime)).mount(&srv).await;
    // Known to no list and with no id of AniList's.
    let other = |genre: &str| Item { id: "series1".into(), genres: vec![genre.into()], ..series(&[("Tvdb", "999")]) };
    for (genre, id) in [("Drama", "drama"), ("Anime", "unlisted")] {
        Mock::given(path(format!("/{id}/Items/series1"))).respond_with(ResponseTemplate::new(200).set_body_json(other(genre))).mount(&srv).await;
    }
    for (title, on, sent) in [
        ("", AnimeOn::TOGETHER, &["anilist", "simkl"][..]),
        ("", AnimeOn::SEPARATELY, &["anilist", "simkl"]),
        ("", AnimeOn::NOT_SIMKL, &["anilist"]),
        ("", AnimeOn::NOT_ANILIST, &["simkl"]),
        // What isn't anime goes to Simkl whatever is picked.
        ("/drama", AnimeOn::NOT_SIMKL, &["simkl"]),
        ("/drama", AnimeOn::NOT_ANILIST, &["simkl"]),
        ("/unlisted", AnimeOn::NOT_SIMKL, &[]),
    ] {
        let app = app_with_jellyfin(&format!("{}{title}", srv.uri()), "server1");
        let rules = Rules { anime: on, ..Default::default() };
        *app.rules.lock().unwrap() = rules.clone();
        finished_offline(&app);
        resolve_later_with(&app, &both_signed_in(), &rules).await;
        assert_eq!(waiting_services(app.store()), sent, "{title} with {on:?}");
    }
}

#[tokio::test]
async fn a_page_shows_anime_only_where_it_is_tracked() {
    use crate::my_list::AnimeOn;
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let anime = series(&[("AniList", "101")]);
    let drama = series(&[("Tvdb", "999")]);
    for (item, on, shown) in [
        (&anime, AnimeOn::TOGETHER, (true, true)),
        (&anime, AnimeOn::NOT_SIMKL, (false, true)),
        (&anime, AnimeOn::NOT_ANILIST, (true, false)),
        (&drama, AnimeOn::NOT_SIMKL, (true, true)),
    ] {
        *app.rules.lock().unwrap() = Rules { anime: on, ..Default::default() };
        let t = both_signed_in();
        let left = left_with(&app, &t, item, None).await;
        assert_eq!((left.simkl, left.anilist), shown, "{on:?}");
    }
}

/// Else its list would show, but nothing watched would be sent there.
#[tokio::test]
async fn anime_goes_to_the_service_left_even_if_it_was_off() {
    use crate::my_list::AnimeOn;
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let anime = series(&[("AniList", "101")]);
    for (gone, on, simkl) in [(Service::Simkl, AnimeOn::NOT_ANILIST, false), (Service::AniList, AnimeOn::NOT_SIMKL, true)] {
        let rules = Rules { anime: AnimeOn { mal: false, ..on }, ..Default::default() };
        *app.rules.lock().unwrap() = rules.clone();
        let t = both_signed_in();
        t.clear_client(gone);
        let left = Services { simkl, anilist: !simkl, mal: false };
        assert_eq!(Services::updating(&t, &rules), left, "without {gone:?}");
        assert_eq!(left_with(&app, &t, &anime, None).await, left, "without {gone:?}");
    }
}

#[tokio::test]
async fn a_page_keeps_a_place_only_for_what_can_stand_somewhere() {
    use crate::my_list::AnimeOn;
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let anime = series(&[("AniList", "101")]);
    let drama = series(&[("Tvdb", "999")]);
    let unnamed = series(&[]);
    let film = item(ItemKind::Movie, "film", &[("AniList", "103")]);
    let folder = item(ItemKind::Folder, "folder", &[("Tmdb", "5")]);
    let t = both_signed_in();
    for (item, on, (simkl, anilist), expected) in [
        (&drama, AnimeOn::TOGETHER, (true, true), true),
        (&drama, AnimeOn::TOGETHER, (false, true), false),
        (&anime, AnimeOn::TOGETHER, (false, true), true),
        (&film, AnimeOn::TOGETHER, (false, true), true),
        (&anime, AnimeOn::NOT_ANILIST, (false, true), false),
        (&unnamed, AnimeOn::TOGETHER, (true, true), false),
        (&drama, AnimeOn::TOGETHER, (false, false), false),
        (&folder, AnimeOn::TOGETHER, (true, true), false),
    ] {
        *app.rules.lock().unwrap() = Rules { anime: on, ..Default::default() };
        assert_eq!(may_be_on(&app, &t, item, Some(1), Services { simkl, anilist, mal: false }).await, expected, "{} with {on:?}, {simkl} {anilist}", item.name);
    }
}

#[tokio::test]
async fn a_film_waits_only_for_the_service_that_needs_its_library() {
    // Another server is signed in, which can't tell the film's library.
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server2");
    let film = item(ItemKind::Movie, "film", &[("Tmdb", "5"), ("AniList", "7")]);
    let job = serde_json::json!({
        "item_id": "film", "label": "Film", "item": film, "simkl": true, "anilist": true,
        "finished_at": 1_700_000_000, "account": ["server1", "user1"],
    });
    app.store().enqueue(SERVICE_LATER, &later_key("film"), &job).unwrap();
    let prefs = Rules { anilist_untracked: vec!["home".into()], ..Default::default() };
    let t = both_signed_in();
    assert!(resolve_later_with(&app, &t, &prefs).await);
    assert!(!resolve_later_with(&app, &t, &prefs).await);
    assert_eq!(waiting_services(app.store()), [SERVICE_LATER, "simkl"]);
    let waits = app.store().pending(10).unwrap().into_iter().find(|p| p.service == SERVICE_LATER).unwrap();
    assert_eq!((&waits.payload["simkl"], &waits.payload["anilist"]), (&false.into(), &true.into()));
}

#[test]
fn a_saved_picks_note_tells_its_catalog() {
    use simkl::Catalog::{Anime, Movie, Tv};
    for (note, show, catalog) in [
        ("Anime · 2019 · 26 episodes", true, Anime),
        ("Anime movie · 2020", false, Anime),
        ("TV series · 2008", true, Tv),
        ("Movie · 1999", false, Movie),
        ("", true, Tv),
        ("", false, Movie),
    ] {
        assert_eq!(noted_catalog(note, show), catalog, "{note}");
    }
}

/// Jellyfin has the first entry's id on the series.
#[tokio::test]
async fn a_split_season_updates_the_entry_each_episode_is_in() {
    let srv = MockServer::start().await;
    let series = Item { id: "series1".into(), ..series(&[("Tvdb", "77"), ("AniList", "101")]) };
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_json(series)).mount(&srv).await;
    let single = |n| Item { id: format!("ep{n}"), series_id: Some("series1".into()), ..episode(1, n, &[]) };
    let double = Item { index_number_end: Some(13), ..single(12) };
    let three = Item { index_number_end: Some(3), ..single(1) };
    let early = SPLIT.replace("\"12\"", "\"2\"");
    let cases = [
        (SPLIT, single(5), vec![(101, 5, false)]),
        (SPLIT, single(14), vec![(102, 2, false)]),
        (SPLIT, double, vec![(101, 12, false), (102, 1, true)]),
        (&early, three, vec![(101, 2, true), (102, 1, true)]),
    ];
    for (lists, item, expected) in cases {
        let app = app_with_jellyfin(&srv.uri(), "server1");
        let t = Tracker::new("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into(), nowhere());
        t.set_anilist(Some(t.anilist_client("a.b.c")));
        knows_lists(&t, lists);
        let job = serde_json::json!({ "item_id": item.id, "label": "", "item": item, "simkl": false, "anilist": true });
        app.store().enqueue(SERVICE_LATER, "later:ep", &job).unwrap();
        resolve_later(&app, &Arc::new(t)).await;
        let mut sent: Vec<(u64, u32, bool)> = app
            .store
            .pending(10)
            .unwrap()
            .iter()
            .map(|p| p.payload_as::<AniListJob>().unwrap())
            .map(|j| (j.media_id, j.episode, j.first))
            .collect();
        sent.sort();
        assert_eq!(sent, expected, "{}", item.id);
    }
}

/// Which switch in Settings a message goes by.
#[test]
fn ratings_and_list_changes_are_not_something_watched() {
    let of = |p: serde_json::Value| group_of(&p, "Saved");
    assert_eq!(of(serde_json::to_value(simkl_job("ep1")).unwrap()), Some(MessageGroup::Sync));
    assert_eq!(of(serde_json::to_value(anilist_job("ep1")).unwrap()), Some(MessageGroup::Sync));
    for other in ["rate", "complete", "change"] {
        assert_eq!(of(serde_json::json!({ "item_id": "ep1", other: {} })), Some(MessageGroup::Lists), "{other}");
    }
}

/// Marked by hand it waits a moment, and unmarked by then it isn't sent.
#[tokio::test]
async fn an_unmarked_title_takes_back_its_mark() {
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    signed_in_here().await;
    let of = |id: &str, season: &str| Item {
        id: id.into(),
        series_id: Some("series1".into()),
        season_id: Some(season.into()),
        ..episode(1, 5, &[])
    };
    let episodes = [of("ep1", "s1"), of("ep2", "s1"), of("ep3", "s2")];
    let film = item(ItemKind::Movie, "film", &[("Tmdb", "5")]);
    let waiting = || -> Vec<String> {
        app.store().pending(10).unwrap().iter().map(|p| p.payload["item_id"].as_str().unwrap().to_owned()).collect()
    };
    on_marked(&app, &episodes, 0).unwrap();
    on_marked(&app, &[film], 0).unwrap();
    assert!(app.store().due(store::unix_now(), 10).unwrap().is_empty(), "sent before it can be taken back");
    assert_eq!(app.store().due(store::unix_now() + MARK_SETTLE_SECS + 1, 10).unwrap().len(), 4);
    on_unmarked(&app, &["ep1".to_string()]).unwrap();
    assert_eq!(waiting(), ["ep2", "ep3", "film"]);
    on_unmarked(&app, &["s2".to_string()]).unwrap();
    assert_eq!(waiting(), ["ep2", "film"]);
    on_unmarked(&app, &["series1".to_string()]).unwrap();
    assert_eq!(waiting(), ["film"]);
    // Marked again, it counts again.
    on_marked(&app, &episodes[..1], 0).unwrap();
    assert_eq!(waiting(), ["film", "ep1"]);
    // Also once it is matched, but not its rating.
    let ep = &episodes[0];
    app.store().enqueue("simkl", "simkl:ep1", &Placed::new(&simkl_job("ep1"), ep, None)).unwrap();
    app.store().enqueue("anilist", "anilist:ep1", &Placed::new(&anilist_job("ep1"), ep, None)).unwrap();
    let rating = serde_json::json!({ "item_id": "series1", "label": "Show", "rate": 80, "media_id": 101 });
    app.store().enqueue("anilist", "anilist:rate:101", &rating).unwrap();
    on_unmarked(&app, &["s1".to_string()]).unwrap();
    assert_eq!(waiting(), ["film", "series1"]);
    // Matched and then unmarked before it was sent, it still counts when marked again.
    on_marked(&app, &episodes[1..2], 0).unwrap();
    done_with_later(app.store(), &later_key("ep2")).unwrap();
    on_unmarked(&app, &["ep2".to_string()]).unwrap();
    on_marked(&app, &episodes[1..2], 0).unwrap();
    assert!(still_waits(app.store(), &later_key("ep2")));
}

/// Coming back to the app doesn't cut short the time to undo a mark.
#[tokio::test]
async fn a_fresh_mark_waits_also_when_the_server_is_back() {
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    signed_in_here().await;
    let film = item(ItemKind::Movie, "film", &[("Tmdb", "5")]);
    on_marked(&app, &[film], 0).unwrap();
    on_watched_elsewhere(&app, &[item(ItemKind::Movie, "other", &[("Tmdb", "6")])]).unwrap();
    jellyfin_reachable(&app);
    let now = store::unix_now();
    let due = |at| app.store().due_for(SERVICE_LATER, at, 10).unwrap().len();
    assert_eq!((due(now), due(now + MARK_SETTLE_SECS + 1)), (1, 2));
    app.store().retry_now(None, now + MARK_SETTLE_SECS + 1).unwrap();
}

#[test]
fn a_simkl_page_id_reads_back() {
    for catalog in [simkl::Catalog::Movie, simkl::Catalog::Tv, simkl::Catalog::Anime] {
        assert_eq!(simkl_id(&simkl_page_id(catalog, 42)), Some((catalog, 42)));
    }
    assert_eq!(simkl_id("al:42"), None);
    assert_eq!(simkl_id("sk:tv:x"), None);
}

#[test]
fn rewatch_is_offered_where_a_finished_film_is_counted_again() {
    let again = |stands: &[(&str, &str)], on, rules: &Rules| counts_again(stands.iter().copied(), on, rules);
    let on = Rules { simkl_rewatches: true, ..Rules::default() };
    let off = Rules::default();
    let simkl = [("AniList", "planned"), ("Simkl", "completed")];
    assert!(again(&simkl, BOTH, &on));
    assert!(!again(&simkl, BOTH, &off), "Simkl has the film already");
    assert!(!again(&simkl, Services { simkl: false, anilist: true, mal: false }, &on), "not told about its library");
    assert!(again(&[("AniList", "completed")], BOTH, &off));
    assert!(!again(&[], BOTH, &on));
}

#[test]
fn any_id_of_a_film_is_enough_for_simkl() {
    for (name, id) in [("Tmdb", "5"), ("Imdb", "tt5"), ("Tvdb", "5"), ("AniList", "5")] {
        assert!(simkl_media(&item(ItemKind::Movie, "m", &[(name, id)]), None).is_some(), "{name}");
    }
    assert!(simkl_media(&item(ItemKind::Movie, "m", &[("MyAnimeList", "5")]), None).is_none());
    assert!(simkl_media(&item(ItemKind::Movie, "m", &[]), None).is_none());
}

#[test]
fn an_update_split_for_two_services_keeps_when_it_was_watched() {
    let store = store::Store::open_in_memory().unwrap();
    for (finished_at, kept) in [(Some(5), 5), (None, 1_000)] {
        let job = LaterJob {
            item_id: "film".into(),
            label: String::new(),
            item: item(ItemKind::Movie, "film", &[]),
            simkl: true,
            anilist: true,
            mal: false,
            finished_at,
            accepted: false,
            rewatch: None,
            account: None,
            away_since: None,
        };
        store.enqueue_replacing_at(SERVICE_LATER, "later:both", &job, 1_000).unwrap();
        let it = store.pending_by_key("later:both").unwrap().unwrap();
        split_by_service(&store, &it, job, BOTH).unwrap();
        let left = store.pending(10).unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|p| p.payload["finished_at"] == kept), "{left:?}");
        left.iter().for_each(|p| assert!(store.mark_done(p.id).unwrap()));
    }
}

#[tokio::test]
async fn an_update_of_another_account_is_not_given_up_early() {
    let srv = jellyfin_answers(404).await;
    let app = app_with_jellyfin(&srv.uri(), "server2");
    finished_offline(&app);
    let mut job = app.store().pending(1).unwrap().pop().unwrap().payload;
    for (days, kept) in [(29, true), (31, false)] {
        job["away_since"] = (store::unix_now() - days * 24 * 3600).into();
        app.store().enqueue_replacing(SERVICE_LATER, "later:ep", &job).unwrap();
        resolve_later(&app, &both_signed_in()).await;
        assert_eq!(app.store().pending_by_key("later:ep").unwrap().is_some(), kept, "{days} days");
    }
}

/// Nothing says whether it is anime, so "not on AniList" would be a guess.
#[tokio::test]
async fn an_episode_whose_series_cannot_be_read_waits() {
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let t = both_signed_in();
    let ep = episode(1, 5, &[]);
    let found = |series: Option<Item>, why| {
        let (app, t, ep) = (app.clone(), t.clone(), ep.clone());
        async move { automatic_anilist(&app, &t, &mut Looked::default(), &ep, series.as_ref(), why, None).await }
    };
    assert!(found(None, Some("no connection")).await.is_err());
    let anime = series(&[("AniList", "101")]);
    assert_eq!(found(Some(anime), None).await.unwrap().map(|j| (j.media_id, j.episode)), Some((101, 5)));
}

/// The lists number this show through, so its earlier seasons are counted.
#[tokio::test]
async fn an_absolute_number_counts_the_seasons_before() {
    let srv = MockServer::start().await;
    let all: Vec<Item> = (1..=12).map(|n| (1, n)).chain((1..=12).map(|n| (2, n))).map(|(s, n)| Item { id: format!("s{s}e{n}"), ..episode(s, n, &[]) }).collect();
    Mock::given(method("GET"))
        .and(path("/Shows/ser1/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Items": all, "TotalRecordCount": all.len() })))
        .mount(&srv)
        .await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = Tracker::new("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into(), nowhere());
    knows_lists(&t, r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="a"/></anime-list>"#);
    let t = Arc::new(t);
    let series = series(&[("Tvdb", "77")]);
    let job = automatic_anilist(&app, &t, &mut Looked::default(), &episode(2, 3, &[]), Some(&series), None, app.jf().as_ref()).await.unwrap().unwrap();
    assert_eq!((job.media_id, job.episode), (101, 15));
}

#[tokio::test]
async fn a_rated_season_finds_the_entry_of_its_first_episode() {
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let t = both_signed_in();
    let series = series(&[]);
    let first = Item { index_number_end: Some(2), ..episode(1, 1, &[("AniList", "101")]) };
    let entry = |season| {
        let (app, t, first, series) = (app.clone(), t.clone(), first.clone(), series.clone());
        async move { anilist_entry_of(&app, &t, &first, &series, &season).await }
    };
    assert_eq!(entry(Season::Done { first: 1, last: 12 }).await, Some((101, Some(12))));
    assert_eq!(entry(Season::Going).await, Some((101, None)));
}

#[tokio::test]
async fn the_last_episode_of_an_entry_does_not_go_on() {
    let (srv, _alone) = signed_in_alone().await;
    for (id, episodes, next) in [(9101, Some(12), None), (9102, None, Some(5)), (9103, None, None)] {
        Mock::given(method("POST"))
            .and(body_string_contains(id.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "data": { "Media": {
                "id": id, "episodes": episodes, "format": "TV", "title": { "romaji": "Frieren" },
                "nextAiringEpisode": next.map(|n| serde_json::json!({ "episode": n, "airingAt": 2_000_000_000, "timeUntilAiring": 5 })),
            } } })))
            .mount(srv)
            .await;
    }
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let goes_on = async |id: &str, n| anilist_goes_on(&app, &episode(1, n, &[("AniList", id)]), &series(&[])).await;
    assert_eq!((goes_on("9101", 11).await, goes_on("9101", 12).await), (Some(true), Some(false)));
    assert_eq!((goes_on("9102", 4).await, goes_on("9103", 4).await), (Some(true), None));
}

#[tokio::test]
async fn a_removed_entry_takes_its_waiting_update_along() {
    signed_in_here().await;
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    app.store().enqueue("anilist", "anilist:ep1", &anilist_job("ep1")).unwrap();
    let media = anilist_job("ep1").media_id;
    anilist_removed(&app, Service::AniList, media + 1);
    assert_eq!(app.store().pending_count().unwrap(), 1);
    anilist_removed(&app, Service::AniList, media);
    assert_eq!(app.store().pending_count().unwrap(), 0);
}

/// Until it is matched, the worker leaves it to the one who saved it.
#[tokio::test]
async fn an_episode_that_just_finished_is_saved_for_later_first() {
    signed_in_here().await;
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    on_finished(&app, episode(1, 5, &[]));
    let now = store::unix_now();
    let due = |at| app.store().due_for(SERVICE_LATER, at, 10).unwrap().len();
    assert_eq!((due(now), due(now + LATER_GRACE_SECS + 1)), (0, 1));
}

#[tokio::test]
async fn a_rating_is_remembered_and_a_cleared_one_forgotten() {
    signed_in_here().await;
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let dest = RateDest::AniList { on: Service::AniList, media_id: 9201, status_if_new: ListStatus::Current, watched_to: None, unsure: None };
    let target = RatingTarget { service: "AniList", scope: String::new(), current: None, waiting: false, known: true, dest, seasonal: true };
    let kept = || kept_score(app.store(), &anilist_rate_key(Service::AniList, 9201));
    rate(&app, &series(&[]), std::slice::from_ref(&target), Some(1)).unwrap();
    assert_eq!(kept(), Some(1));
    rate(&app, &series(&[]), &[target], None).unwrap();
    assert_eq!(kept(), None);
}

/// Clearing the rating of an entry that is gone is done; giving one isn't.
#[tokio::test]
async fn only_a_score_needs_the_entry_to_be_there() {
    for (score, failed) in [(0, 0), (80, 1)] {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({ "data": null, "errors": [{ "message": "Not Found.", "status": 404 }] })))
            .mount(&srv)
            .await;
        let t = Tracker::new(srv.uri(), srv.uri(), nowhere());
        t.set_anilist(Some(t.anilist_client("a.b.c")));
        let store = store::Store::open_in_memory().unwrap();
        let rate = serde_json::json!({ "media_id": 101, "score": score, "status_if_new": "CURRENT" });
        store.enqueue("anilist", &anilist_rate_key(Service::AniList, 101), &serde_json::json!({ "item_id": "s", "label": "Frieren", "rate": rate })).unwrap();
        run_pass(&t, &store).await;
        assert_eq!(store.pending_count().unwrap(), 0);
        let failures = store.history(10).unwrap().iter().filter(|h| h.status == store::HistoryStatus::Failed).count();
        assert_eq!(failures, failed, "score {score}");
    }
}

/// An error about one show doesn't hold up the others that need Jellyfin.
#[tokio::test]
async fn a_season_check_tells_an_unreadable_show_from_a_server_that_is_away() {
    for (status, away) in [(500, false), (503, true)] {
        let srv = jellyfin_answers(status).await;
        let app = app_with_jellyfin(&srv.uri(), "server1");
        let season = UnsureSeason { account: ("server1".into(), "user1".into()), series_id: "series1".into(), season_id: "s1".into(), number: Some(1) };
        let check = SeasonCheck { item_id: "series1".into(), label: "Frieren".into(), media_id: 101, season, mal: false };
        let found = watched_of(&app, &both_signed_in(), &check).await;
        assert!(matches!((found, away), (Err(Wait::Jellyfin(_)), true) | (Err(Wait::Other(_)), false)), "{status}");
    }
}

/// The card in Settings says so, and what waits goes out on the return.
#[tokio::test]
async fn a_service_that_goes_away_is_noticed_and_so_is_its_return() {
    let srv = MockServer::start().await;
    let viewer = serde_json::json!({"data": {"Viewer": {"id": 1, "name": "mika"}}});
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(&viewer)).mount(&srv).await;
    let app = app_with_jellyfin("http://127.0.0.1:9", "server1");
    let t = Arc::new(Tracker::new(srv.uri(), srv.uri(), nowhere()));
    let client = t.anilist_client("tok");
    t.set_anilist(Some(client.clone()));
    follow(&app, &t, Service::AniList);
    let key = "anilist:7";
    app.store().enqueue("anilist", key, &1).unwrap();
    let due = || app.store().due(store::unix_now() + 5, 10).unwrap();
    app.store().mark_failed_at(due()[0].id, "down", true, store::unix_now() + 3600).unwrap();
    assert!(due().is_empty());
    app.told.lock().unwrap().clear();

    srv.reset().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(502)).mount(&srv).await;
    assert!(client.viewer().await.is_err());
    app.hears("AniList can't be reached right now").await;
    srv.reset().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(&viewer)).mount(&srv).await;
    // As when the window is in front again. It may be asking just then.
    let start = std::time::Instant::now();
    while due().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5), "its return wasn't noticed");
        t.look.notify_waiters();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(app.has_heard("Signed in as mika") && app.has_heard("away: false"));
}

/// Whether an update can be queued though one with its key was sent today.
fn sent_and_queued_again(app: &Arc<TestApp>, meanwhile: impl FnOnce()) -> [bool; 2] {
    let queue = || {
        let anilist = app.store().enqueue("anilist", "anilist:again", &anilist_job("again")).unwrap();
        [anilist, app.store().enqueue("simkl", "simkl:again", &simkl_job("again")).unwrap()]
    };
    assert_eq!(queue(), [true, true]);
    for p in app.store().pending(10).unwrap() {
        app.store().mark_done(p.id).unwrap();
    }
    meanwhile();
    queue()
}

/// The count is set back in the editor, and the episode watched again the
/// same evening.
#[tokio::test]
async fn an_episode_watched_again_after_an_edit_is_sent_again() {
    signed_in_here().await;
    let media_id = anilist_job("again").media_id;
    let entry = |media_id| serde_json::from_value(serde_json::json!({ "id": 1, "mediaId": media_id, "status": "CURRENT", "progress": 3 })).unwrap();
    let title = |tvdb| SimklTitleRef { simkl: 5, film: false, seasons: Seasons::All, ids: Ids { tvdb: Some(tvdb), ..Ids::default() } };
    let app = || app_with_jellyfin("http://127.0.0.1:9", "server1");

    let a = app();
    assert_eq!(sent_and_queued_again(&a, || {}), [false, false], "nothing changed");
    let a = app();
    let other = || {
        anilist_edited(&a, Service::AniList, &entry(media_id + 1));
        simkl_edited(&a, &title(78), false, false);
    };
    assert_eq!(sent_and_queued_again(&a, other), [false, false], "another title");
    let a = app();
    let edit = || {
        anilist_edited(&a, Service::AniList, &entry(media_id));
        simkl_edited(&a, &title(77), false, false);
    };
    assert_eq!(sent_and_queued_again(&a, edit), [true, true]);
    let a = app();
    let remove = || {
        anilist_removed(&a, Service::AniList, media_id);
        simkl_edited(&a, &title(77), true, true);
    };
    assert_eq!(sent_and_queued_again(&a, remove), [true, true]);
    // Another account knows nothing of it.
    let a = app();
    assert_eq!(sent_and_queued_again(&a, || forget_updates(a.store(), Service::AniList).unwrap()), [true, false]);
}

fn who(id: u64, name: &str) -> Who {
    anilist::Viewer { id, name: name.into() }.into()
}

/// AniList signed in to again, as `id`.
async fn returns(t: &Tracker, srv: &MockServer, id: u64) {
    let viewer = serde_json::json!({ "data": { "Viewer": { "id": id, "name": "mika" } } });
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(viewer)).mount(srv).await;
    t.set_anilist(Some(t.anilist_client("a.b.c")));
}

/// AniList ends the sign-in while an episode waits for both services.
async fn anilist_expired(app: &Arc<TestApp>, server: &str) -> Arc<Tracker> {
    let t = both_signed_in_at(server);
    note_account(app.store(), &t, Service::AniList, &who(3, "mika"));
    assert!(t.sign_out_if(Service::AniList, t.generation(Service::AniList)));
    save_signed_out(app.store(), &t, Service::AniList);
    finished_offline(app);
    resolve_later(app, &t).await;
    t
}

#[tokio::test]
async fn what_is_watched_waits_for_an_expired_sign_in() {
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    assert_eq!(waiting_services(app.store()), ["later", "simkl"]);
    assert_eq!(Services::updating(&t, &Rules::default()), BOTH);
    assert_eq!(t.label_without(Service::AniList), LABEL_SIGNED_OUT);
    // Also after a restart, but not once the user has disconnected it.
    let next = Tracker::new("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into(), nowhere());
    load_signed_out(app.store(), &next);
    assert_eq!(next.expired(), Services { anilist: true, ..Services::NONE });
    forget_signed_out_state(app.store(), &t, Service::AniList);
    assert_eq!(Services::updating(&t, &Rules::default()), Services { simkl: true, ..Services::NONE });
    load_signed_out(app.store(), &next);
    assert!(!next.expired().any());
}

#[tokio::test]
async fn what_waited_is_offered_once_all_of_it_is_matched() {
    let (away, srv) = (jellyfin_answers(503).await, MockServer::start().await);
    let app = app_with_jellyfin(&away.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    returns(&t, &srv, 3).await;
    assert!(t.paused_for(Service::AniList).is_some(), "nothing goes there before it is known what waits");
    assert!(offer_undo(&app, &t, false).await, "what waits is due first");
    resolve_later(&app, &t).await;
    assert!(!offer_undo(&app, &t, false).await);
    assert!(!app.has_heard("SendsWatched"), "Jellyfin is away, so nobody knows what it is");
    assert_eq!(t.paused_for(Service::AniList), None);

    let back = jellyfin_answers(200).await;
    app.set_jf(app_with_jellyfin(&back.uri(), "server1").jf());
    app.store().retry_now(None, store::unix_now()).unwrap();
    resolve_later(&app, &t).await;
    assert!(offer_undo(&app, &t, true).await, "there is more to match");
    assert!(!offer_undo(&app, &t, false).await);
    assert!(app.has_heard("Sending Frieren S1E5 to AniList"));
    assert!(t.paused_for(Service::AniList).is_some());
    assert_eq!(t.paused_for(Service::Simkl), None);
    assert!(!offer_undo(&app, &t, false).await);
    assert_eq!(app.told.lock().unwrap().iter().filter(|n| n.contains("SendsWatched")).count(), 1, "once");
}

#[tokio::test]
async fn another_account_doesnt_get_what_waited() {
    let srv = jellyfin_answers(200).await;
    // The name may have changed since, the id doesn't.
    for (id, name, same) in [(3, "mika", true), (3, "mika2", true), (4, "mika", false)] {
        let app = app_with_jellyfin(&srv.uri(), "server1");
        let t = anilist_expired(&app, &srv.uri()).await;
        let said = signed_in_by(app.store(), &t, Service::AniList, &who(id, name));
        assert_eq!(said.is_none(), same, "{said:?}");
        assert_eq!(waiting_services(app.store()), if same { &["later", "simkl"][..] } else { &["simkl"] }, "{id} {name}");
    }
}

/// While AniList doesn't say who that is, it could be anybody.
#[tokio::test]
async fn nothing_is_sent_to_an_unknown_account() {
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    assert!(!offer_undo(&app, &t, false).await);
    assert!(!app.has_heard("SendsWatched"));
    assert!(t.paused_for(Service::AniList).is_some_and(|d| d > Duration::from_secs(50)), "asked again later");
}

#[tokio::test]
async fn a_cancelled_sign_in_is_offered_again_at_the_next() {
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    for _ in 0..2 {
        returns(&t, &srv, 3).await;
        offer_undo(&app, &t, false).await;
        resolve_later(&app, &t).await;
        offer_undo(&app, &t, false).await;
        t.clear_client(Service::AniList);
        end_offer(&t, SendOffer::latest(&t, Service::AniList));
        t.sign_in_cancelled(Service::AniList);
    }
    assert_eq!(app.told.lock().unwrap().iter().filter(|n| n.contains("SendsWatched")).count(), 2);
}

/// Anime goes to Simkl meanwhile, as the lists show it, and to AniList later.
#[tokio::test]
async fn another_service_stands_in_for_an_expired_one() {
    use crate::my_list::AnimeOn;
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    let rules = Rules { anime: AnimeOn { mal: false, ..AnimeOn::NOT_SIMKL }, ..Default::default() };
    assert_eq!(Services::updating(&t, &rules), BOTH);
    let off = Rules { anime: AnimeOn { mal: false, ..AnimeOn::NOT_ANILIST }, ..Default::default() };
    assert_eq!(Services::updating(&t, &off), Services { simkl: true, ..Services::NONE });
}

/// Undo is about the offer: a rating and what is watched later still go.
#[tokio::test]
async fn undo_takes_back_only_what_was_offered() {
    let srv = jellyfin_answers(200).await;
    let app = app_with_jellyfin(&srv.uri(), "server1");
    let t = anilist_expired(&app, &srv.uri()).await;
    let rate = RateJob { item_id: "e5".into(), label: "Frieren".into(), rate: AniListRate { media_id: 101, score: 80, status_if_new: ListStatus::Current, watched_to: None, unsure: None } };
    app.store().enqueue(store::SERVICE_ANILIST, "rate", &rate).unwrap();
    returns(&t, &srv, 3).await;
    offer_undo(&app, &t, false).await;
    resolve_later(&app, &t).await;
    let later = AniListJob { item_id: "e6".into(), label: "Frieren S1E6".into(), media_id: 101, movie: false, episode: 6, first: false, watched_at: Some(store::unix_now() + 60), rewatch: None };
    app.store().enqueue(store::SERVICE_ANILIST, "e6", &later).unwrap();
    offer_undo(&app, &t, false).await;
    let offer = SendOffer::latest(&t, Service::AniList);
    assert!(undo_offer(&app, &t, offer));
    let left: Vec<String> = app.store().pending(10).unwrap().into_iter().filter(|p| p.service == store::SERVICE_ANILIST).map(|p| p.dedupe_key).collect();
    assert_eq!(left, ["rate", "e6"]);
    assert_eq!(t.paused_for(Service::AniList), None);
    assert!(!undo_offer(&app, &t, offer));
}

/// Absolute numbering: the lists count on over the seasons.
const ABSOLUTE: &str = r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="a"/></anime-list>"#;

/// A Jellyfin with `series`, whose first season has 12 episodes.
async fn jellyfin_with(series: &Item) -> MockServer {
    let srv = MockServer::start().await;
    let first: Vec<Item> = (1..=12).map(|n| Item { id: format!("s1e{n}"), ..episode(1, n, &[]) }).collect();
    let all = serde_json::json!({ "Items": first, "TotalRecordCount": 12, "StartIndex": 0 });
    Mock::given(path(format!("/Shows/{}/Episodes", series.id))).respond_with(ResponseTemplate::new(200).set_body_json(all)).mount(&srv).await;
    let above = serde_json::json!([{ "Id": "anime", "Type": "CollectionFolder" }]);
    Mock::given(path("/Items/ep1/Ancestors")).respond_with(ResponseTemplate::new(200).set_body_json(above)).mount(&srv).await;
    Mock::given(path(format!("/Items/{}", series.id))).respond_with(ResponseTemplate::new(200).set_body_json(series)).mount(&srv).await;
    srv
}

/// `item`, an episode of `series1`, was finished by user1 of server1.
fn finished(app: &Arc<TestApp>, item: &Item) {
    let job = serde_json::json!({
        "item_id": item.id, "label": "Frieren", "item": item, "simkl": true, "anilist": true,
        "finished_at": 1_700_000_000, "account": ["server1", "user1"],
    });
    assert!(app.store().enqueue(SERVICE_LATER, &later_key(&item.id), &job).unwrap());
}

/// What is in the queues of the services, and those that still wait.
fn outcome(app: &TestApp) -> (Vec<(String, serde_json::Value)>, Vec<&'static str>) {
    let (later, mut sent): (Vec<_>, Vec<_>) = app.store.pending(20).unwrap().into_iter().partition(|p| p.service == SERVICE_LATER);
    sent.sort_by(|a, b| a.dedupe_key.cmp(&b.dedupe_key));
    let waits = ["anilist", "simkl"].into_iter().filter(|s| later.iter().any(|p| p.payload[*s] == true)).collect();
    (sent.into_iter().map(|p| (p.dedupe_key, p.payload)).collect(), waits)
}

fn knowing(lists: &str) -> Arc<Tracker> {
    let t = Tracker::new("http://127.0.0.1:9".into(), "http://127.0.0.1:9".into(), nowhere());
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    knows_lists(&t, lists);
    Arc::new(t)
}

/// The rule for sending without Jellyfin: the same as with it, or nothing yet.
#[tokio::test]
async fn without_jellyfin_an_episode_goes_where_it_would_with_it_or_waits() {
    use crate::my_list::AnimeOn;
    let ep = |season, n| Item { series_id: Some("series1".into()), ..episode(season, n, &[]) };
    let double = Item { index_number_end: Some(13), ..ep(1, 12) };
    let own_id = Item { series_id: Some("series1".into()), ..episode(2, 1, &[("AniList", "555")]) };
    // Its last episode is found by a mapping of its own, the first isn't.
    let mapped = ABSOLUTE.replace("\"a\"/>", "\"a\"><mapping-list><mapping anidbseason=\"1\" tvdbseason=\"2\">;14-2;</mapping></mapping-list></anime>");
    let half_known = Item { index_number_end: Some(2), ..ep(2, 1) };
    let (anime, both): (&[(&str, &str)], &[(&str, &str)]) = (&[("Tvdb", "77")], &[("Tvdb", "77"), ("AniList", "101")]);
    let (all, no_simkl) = (Rules::default(), Rules { anime: AnimeOn::NOT_SIMKL, ..Default::default() });
    let library_off = Rules { anilist_untracked: vec!["anime".into()], ..Default::default() };
    let other_off = Rules { simkl_untracked: vec!["films".into()], ..Default::default() };
    // `goes`: what is sent for with Jellyfin. `waits`: which of the services has to without it.
    let cases: [(&str, &str, &[(&str, &str)], &Item, &Rules, &[&str], &[&str]); 13] = [
        ("a first season", LISTS, anime, &ep(1, 5), &all, &["anilist:ep1", "simkl:ep1"], &[]),
        ("a later season", LISTS, anime, &ep(2, 3), &all, &["anilist:ep1", "simkl:ep1"], &[]),
        ("the first half of a split season", SPLIT, both, &ep(1, 5), &all, &["anilist:ep1", "simkl:ep1"], &[]),
        ("the second half of a split season", SPLIT, both, &ep(1, 14), &all, &["anilist:ep1", "simkl:ep1"], &[]),
        ("two entries in a file", SPLIT, both, &double, &all, &["anilist:ep1", "anilist:ep1#101", "simkl:ep1", "simkl:ep1#e13"], &[]),
        ("an id of its own", LISTS, anime, &own_id, &all, &["anilist:ep1", "simkl:ep1"], &[]),
        ("numbers over all seasons", ABSOLUTE, anime, &ep(2, 1), &all, &["anilist:ep1", "simkl:ep1"], &["anilist"]),
        ("half a file by number", &mapped, anime, &half_known, &all, &["anilist:ep1", "simkl:ep1", "simkl:ep1#e2"], &["anilist"]),
        ("no anime", LISTS, &[("Tvdb", "999")], &ep(1, 5), &all, &["simkl:ep1"], &[]),
        ("anime that Simkl isn't told of", LISTS, anime, &ep(1, 5), &no_simkl, &["anilist:ep1"], &[]),
        ("the same with numbers over all seasons", ABSOLUTE, anime, &ep(2, 1), &no_simkl, &["anilist:ep1"], &["anilist", "simkl"]),
        ("a library that is off", LISTS, anime, &ep(1, 5), &library_off, &["simkl:ep1"], &["anilist"]),
        ("another library that is off", LISTS, anime, &ep(1, 5), &other_off, &["anilist:ep1", "simkl:ep1"], &["simkl"]),
    ];
    for (what, lists, ids, item, rules, goes, waits) in cases {
        let show = Item { id: "series1".into(), ..series(ids) };
        let srv = jellyfin_with(&show).await;
        let down = jellyfin_answers(503).await;
        let app_at = |url: String| {
            let app = app_with_jellyfin(&url, "server1");
            *app.rules.lock().unwrap() = rules.clone();
            finished(&app, item);
            app
        };
        let there = app_at(srv.uri());
        resolve_later(&there, &knowing(lists)).await;
        let (with, none) = outcome(&there);
        assert_eq!(with.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), goes, "{what}");
        assert!(none.is_empty(), "{what}: {none:?}");

        let away = app_at(down.uri());
        *away.kept.lock().unwrap() = Some(KeptSeries { item: show, checked: Some(store::unix_now()) });
        resolve_later(&away, &knowing(lists)).await;
        let (without, left) = outcome(&away);
        assert_eq!(left, waits, "{what}");
        let expected: Vec<_> = with.iter().filter(|(key, _)| !waits.iter().any(|s| key.starts_with(s))).cloned().collect();
        assert_eq!(without, expected, "{what}");

        // Jellyfin is back: the rest follows, and nothing goes out twice.
        away.set_jf(there.jf());
        away.store().retry_now(None, store::unix_now()).unwrap();
        resolve_later(&away, &knowing(lists)).await;
        assert_eq!(outcome(&away), (with, vec![]), "{what}");
        let done = away.store().history(20).unwrap().iter().filter(|h| h.service != SERVICE_LATER).count();
        assert_eq!(done, 0, "{what}");
    }
}

/// Saved details that may be wrong by now aren't gone by.
#[tokio::test]
async fn without_jellyfin_an_episode_waits_if_its_show_may_have_changed() {
    let now = store::unix_now();
    let ep = Item { series_id: Some("series1".into()), ..episode(1, 5, &[]) };
    let old = Item { id: "series1".into(), ..series(&[("Tvdb", "77")]) };
    let kept = |checked| Some(KeptSeries { item: old.clone(), checked });
    let down = jellyfin_answers(503).await;
    let signed_out = jellyfin_answers(401).await;
    let title_fails = jellyfin_answers(500).await;
    for (what, server, user, kept) in [
        ("not saved", &down, "user1", None),
        ("saved by an older version", &down, "user1", kept(None)),
        ("checked long ago", &down, "user1", kept(Some(now - 8 * 24 * 3600))),
        ("somebody else watched it", &down, "user2", kept(Some(now))),
        ("Jellyfin wants a new sign-in", &signed_out, "user1", kept(Some(now))),
        ("Jellyfin is there, but fails at the show", &title_fails, "user1", kept(Some(now))),
    ] {
        let app = app_with_jellyfin(&server.uri(), "server1");
        *app.kept.lock().unwrap() = kept;
        finished(&app, &ep);
        let mut job = app.store().pending(1).unwrap().remove(0).payload;
        job["account"][1] = user.into();
        app.store().enqueue_replacing(SERVICE_LATER, &later_key("ep1"), &job).unwrap();
        resolve_later(&app, &both_signed_in()).await;
        assert_eq!(outcome(&app), (vec![], vec!["anilist", "simkl"]), "{what}");
    }

    // The anime lists may lack a new show, or the second part of a season.
    let app = app_with_jellyfin(&down.uri(), "server1");
    *app.kept.lock().unwrap() = kept(Some(now));
    finished(&app, &ep);
    let t = knowing(LISTS);
    t.lists_are_due();
    resolve_later(&app, &t).await;
    let (sent, left) = outcome(&app);
    assert_eq!((sent[0].0.as_str(), left), ("simkl:ep1", vec!["anilist"]));

    // Nor is it left out for good because the old details call it anime.
    let app = app_with_jellyfin(&down.uri(), "server1");
    app.rules.lock().unwrap().anime = crate::my_list::AnimeOn::NOT_SIMKL;
    *app.kept.lock().unwrap() = kept(None);
    finished(&app, &ep);
    resolve_later(&app, &both_signed_in()).await;
    assert_eq!(outcome(&app), (vec![], vec!["anilist", "simkl"]));

    // Its ids were corrected in Jellyfin meanwhile: the new ones count.
    let app = app_with_jellyfin(&down.uri(), "server1");
    *app.kept.lock().unwrap() = kept(Some(now - 8 * 24 * 3600));
    finished(&app, &ep);
    resolve_later(&app, &both_signed_in()).await;
    let srv = jellyfin_with(&Item { id: "series1".into(), ..series(&[("AniList", "102")]) }).await;
    app.set_jf(app_with_jellyfin(&srv.uri(), "server1").jf());
    app.store().retry_now(None, store::unix_now()).unwrap();
    resolve_later(&app, &both_signed_in()).await;
    let sent = outcome(&app).0;
    assert_eq!(sent.iter().find(|(key, _)| key == "anilist:ep1").unwrap().1["media_id"], 102);
}

/// A match corrected by hand is on the device, whatever became of the show.
#[tokio::test]
async fn without_jellyfin_a_corrected_match_counts_however_old_the_show_is() {
    let down = jellyfin_answers(503).await;
    let pick = |id| Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None });
    let simkl = |choice| Some(SimklChoice { choice, seasonal: true });
    for (show, anilist, simkl, goes, waits) in [
        ("fixed-both", Some(pick(900)), simkl(pick(901)), &["anilist:ep1", "simkl:ep1"][..], &[][..]),
        ("fixed-anilist", Some(pick(900)), None, &["anilist:ep1"], &["simkl"]),
        ("fixed-simkl", None, simkl(pick(901)), &["simkl:ep1"], &["anilist"]),
        ("not-tracked", Some(Choice::Skip), simkl(Choice::Skip), &[], &[]),
    ] {
        let app = app_with_jellyfin(&down.uri(), "server1");
        match_fixes::change(app.store(), |f| {
            f.set_anilist(show, 1, anilist, None);
            f.set_simkl(show, 1, simkl);
        })
        .unwrap();
        let item = Item { id: show.into(), ..series(&[("Tvdb", "77")]) };
        *app.kept.lock().unwrap() = Some(KeptSeries { item, checked: None });
        finished(&app, &Item { series_id: Some(show.into()), ..episode(1, 5, &[]) });
        resolve_later(&app, &both_signed_in()).await;
        let (sent, left) = outcome(&app);
        assert_eq!((sent.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), left), (goes.to_vec(), waits.to_vec()), "{show}");
        for (key, job) in sent {
            let id = if key.starts_with("simkl") { &job["media"]["ids"]["simkl"] } else { &job["media_id"] };
            assert_eq!(id, if key.starts_with("simkl") { 901 } else { 900 }, "{show}");
        }
    }
}

/// Each try can take ten seconds, and what can be sent waits behind it.
#[tokio::test]
async fn jellyfin_is_asked_once_while_it_is_away() {
    let down = jellyfin_answers(503).await;
    let app = app_with_jellyfin(&down.uri(), "server1");
    for (n, show) in ["series1", "series2", "series3"].into_iter().enumerate() {
        finished(&app, &Item { id: format!("ep{n}"), series_id: Some(show.into()), ..episode(1, 5, &[]) });
    }
    // The show of the last one is saved: it goes, though the others wait.
    let item = Item { id: "series3".into(), ..series(&[("Tvdb", "77")]) };
    *app.kept.lock().unwrap() = Some(KeptSeries { item, checked: Some(store::unix_now()) });
    resolve_later(&app, &both_signed_in()).await;
    assert_eq!(waiting_services(app.store()), ["anilist", SERVICE_LATER, SERVICE_LATER, "simkl"]);
    assert_eq!(down.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_film_that_just_finished_waits_for_its_library_while_jellyfin_is_away() {
    signed_in_here().await;
    let down = jellyfin_answers(503).await;
    let app = app_with_jellyfin(&down.uri(), "server1");
    app.rules.lock().unwrap().anilist_untracked = vec!["home".into()];
    on_finished(&app, item(ItemKind::Movie, "film", &[("Tmdb", "5"), ("AniList", "7")]));
    let start = std::time::Instant::now();
    while outcome(&app).1 != ["anilist"] {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", outcome(&app));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let sent = outcome(&app).0;
    assert_eq!(sent.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["simkl:film"]);
}

#[test]
fn an_own_client_id_goes_before_the_built_in_one() {
    assert_eq!(id_to_use("", Some("built-in")), "built-in");
    assert_eq!(id_to_use(" ", Some("built-in")), "built-in");
    assert_eq!(id_to_use(" own ", Some("built-in")), "own");
    assert_eq!(id_to_use("", None), "");
    // Saved before there was a built-in one, it stays the user's own.
    assert_eq!(typed_id("own".into(), Some("built-in")), "own");
    assert_eq!(typed_id("built-in".into(), Some("built-in")), "");
    assert_eq!(typed_id(String::new(), Some("built-in")), "");
}

/// AniList shows the secret right beside the ID, which is only digits.
#[test]
fn the_built_in_anilist_id_is_no_secret() {
    assert!(ANILIST_REGISTERED.bytes().all(|b| b.is_ascii_digit()), "not AniList's ID, maybe its secret");
    assert!(SIMKL_REGISTERED.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
}
