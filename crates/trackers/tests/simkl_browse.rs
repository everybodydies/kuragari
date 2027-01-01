//! Trending, coming soon, and browsing Simkl's catalog. Bodies follow the
//! examples in Simkl's docs.

use serde_json::json;
use trackers::simkl::{Browse, Catalog, Client, Finale, Grant, Order};
use trackers::{AppInfo, Error};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer) -> Client {
    Client::with_options("cid", Grant::legacy("token"), &server.uri(), AppInfo::new("kuragari", "0.3.0")).files_from(&server.uri())
}

fn browse(catalog: Catalog) -> Browse {
    Browse { catalog, order: Order::default(), genre: None, year: None, format: None, search: String::new() }
}

#[tokio::test]
async fn trending_needs_no_sign_in_and_skips_adult_titles() {
    let server = MockServer::start().await;
    let body = json!([
        { "title": "Harbour Nine", "release_date": "03/15/2021", "poster": "12/abc", "rank": 3, "status": "ongoing",
          "genres": ["Drama"], "ids": { "simkl_id": 7, "slug": "harbour-nine", "tmdb": "1396", "imdb": "tt01" },
          "ratings": { "simkl": { "rating": 8.4, "votes": 12 }, "imdb": { "rating": 9.0, "votes": 5 } } },
        { "title": "No", "genres": ["Erotica"], "ids": { "simkl_id": 8 } },
        { "title": "No id", "ids": {} },
    ]);
    Mock::given(method("GET"))
        .and(path("/discover/trending/tv/week_100.json"))
        .and(query_param("client_id", "cid"))
        .and(query_param("app-name", "kuragari"))
        .and(header("user-agent", "kuragari/0.3.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    let found = client(&server).trending(Catalog::Tv).await.unwrap();
    assert_eq!(found.len(), 1);
    let f = &found[0];
    assert_eq!((f.id, f.year, f.rating, f.ids.tmdb), (7, Some(2021), Some(8.4), Some(1396)));
    let sent = server.received_requests().await.unwrap();
    assert!(!sent[0].headers.contains_key("authorization"), "the files are for everyone");
}

#[tokio::test]
async fn browsing_names_every_part_of_the_address() {
    let server = MockServer::start().await;
    let item = json!([{ "title": "A", "year": 2019, "ids": { "simkl_id": 1 }, "anime_type": "ova" }]);
    for at in [
        "/movies/genres/science-fiction/movies/all/2019/rank",
        "/tv/genres/all/all/all/all/all/popular-this-week",
        "/anime/genres/all/ovas/all/all/release-date",
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .and(query_param("page", "2"))
            .respond_with(ResponseTemplate::new(200).insert_header("X-Pagination-Page", "2").insert_header("X-Pagination-Page-Count", "3").set_body_json(&item))
            .expect(1)
            .mount(&server)
            .await;
    }
    let c = client(&server);
    let film = Browse { order: Order::Score, genre: Some("science-fiction".into()), year: Some(2019), ..browse(Catalog::Movie) };
    let anime = Browse { order: Order::Released, format: Some("ovas".into()), ..browse(Catalog::Anime) };
    for b in [film, browse(Catalog::Tv), anime] {
        let page = c.browse(&b, 2).await.unwrap();
        assert!(page.has_more, "{b:?}");
        assert_eq!((page.found[0].id, page.found[0].anime_type.as_deref()), (1, Some("ova")));
    }
}

#[tokio::test]
async fn a_search_ends_at_the_last_page_and_nothing_is_no_error() {
    let server = MockServer::start().await;
    let found = json!([{ "title": "Kaubooi Bibappu", "title_en": "Cowboy Bebop", "endpoint_type": "anime", "type": "tv", "year": 1998,
        "ids": { "simkl_id": 37089, "tmdb": "30991" } }]);
    Mock::given(path("/search/anime"))
        .and(query_param("q", "bebop"))
        .respond_with(ResponseTemplate::new(200).insert_header("X-Pagination-Page", "1").insert_header("X-Pagination-Page-Count", "1").set_body_json(found))
        .mount(&server)
        .await;
    Mock::given(path("/search/movie")).respond_with(ResponseTemplate::new(200).set_body_string("null")).mount(&server).await;
    let c = client(&server);
    let page = c.browse(&Browse { search: "bebop".into(), ..browse(Catalog::Anime) }, 1).await.unwrap();
    assert!(!page.has_more);
    assert_eq!((page.found[0].title.as_str(), page.found[0].anime_type.as_deref()), ("Cowboy Bebop", Some("tv")));
    let none = c.browse(&Browse { search: "zzz".into(), ..browse(Catalog::Movie) }, 1).await.unwrap();
    assert!(none.found.is_empty() && !none.has_more);
}

#[tokio::test]
async fn one_search_finds_every_kind() {
    let server = MockServer::start().await;
    let found = json!([
        { "title": "Bebop", "endpoint_type": "movies", "year": 2001, "ids": { "simkl_id": 5, "tmdb": "9" } },
        { "title": "Kaubooi Bibappu", "title_en": "Cowboy Bebop", "endpoint_type": "anime", "type": "tv", "year": 1998, "ids": { "simkl_id": 37089 } },
        { "title": "Cowboy Bebop", "endpoint_type": "tv", "year": 2021, "ids": { "simkl_id": 5 } },
        { "title": "Bebop", "endpoint_type": "movies", "year": 2001, "ids": { "simkl_id": 5 } },
        { "title": "No kind", "ids": { "simkl_id": 6 } },
    ]);
    Mock::given(path("/search/all"))
        .and(query_param("q", "bebop"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).insert_header("X-Pagination-Page", "2").insert_header("X-Pagination-Page-Count", "3").set_body_json(found))
        .mount(&server)
        .await;
    let (found, more) = client(&server).search_all("bebop", 2).await.unwrap();
    assert!(more);
    let got: Vec<_> = found.iter().map(|(c, f)| (*c, f.id, f.title.as_str())).collect();
    // Films and shows are numbered apart.
    assert_eq!(got, [(Catalog::Movie, 5, "Bebop"), (Catalog::Anime, 37089, "Cowboy Bebop"), (Catalog::Tv, 5, "Cowboy Bebop")]);
    assert_eq!(found[1].1.anime_type.as_deref(), Some("tv"));
}

#[tokio::test]
async fn a_busy_simkl_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "5")).mount(&server).await;
    let got = client(&server).browse(&browse(Catalog::Tv), 1).await;
    assert!(matches!(got, Err(Error::RateLimited { .. })), "{got:?}");
}

#[tokio::test]
async fn the_seasons_that_end_in_a_month() {
    let server = MockServer::start().await;
    let airs = |id: u64, finale: serde_json::Value, season: u32, episode: u32| {
        json!({ "simkl_id": id, "date": "2026-12-23T05:00:00Z", "finale_type": finale, "episode": { "season": season, "episode": episode, "title": "T" } })
    };
    let show = |tmdb: serde_json::Value| json!({ "title": "Harbour Nine", "ids": { "simkl_id": 7, "tmdb": tmdb } });
    let body = json!({
        "calendar": [
            airs(7, json!(null), 2, 7),
            airs(7, json!(2), 2, 8),
            airs(8, json!(3), 1, 4),
            airs(8, json!(2), 3, 9), // but there is another
            airs(8, json!(null), 3, 10),
            airs(8, json!(1), 1, 2), // before a break
            airs(7, json!(2), 0, 3), // specials
            airs(9, json!(2), 1, 6), // TMDB doesn't have it
            airs(10, json!(2), 1, 6), // nothing known about it
            { "simkl_id": 8, "date": null, "has_time": null, "finale_type": 2, "episode": { "season": 4, "episode": 1 } },
        ],
        "metadata": { "7": show(json!("1396")), "8": show(json!("55")), "9": show(json!(null)) },
    });
    Mock::given(method("GET")).and(path("/calendar/v2/2026/12/tv.json")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
    let c = client(&server);
    let ends = |show, season, episode| Finale { show, season, episode };
    let got = c.season_ends(2026, 12).await.unwrap().unwrap();
    let day = trackers::simkl::Airs::On("2026-12-23".parse().unwrap());
    assert_eq!(got.ends, [(ends(1396, 2, 8), day), (ends(55, 1, 4), day)].into());
    assert_eq!(got.latest, [((1396, 2), 8), ((55, 1), 4), ((55, 3), 10), ((55, 4), 1)].into());
    assert_eq!(c.season_ends(2020, 1).await.unwrap(), None, "Simkl has no file that old");
}
