//! HTTP-level tests against wiremock. Response bodies follow the Seerr OpenAPI
//! schemas (seerr-api.yml): `/status` inline schema, `User`, the `/search`
//! inline page of `MovieResult | TvResult | PersonResult`, `MovieDetails`,
//! `TvDetails` + `Season`, `MediaInfo`, `MediaRequest`. Error bodies match what
//! a real Jellyseerr 2.7.3 container returns.

use seerr::{Client, Error, MediaStatus, MediaType, Quality, RequestStatus, Seasons};
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "test-api-key";

async fn setup() -> (MockServer, Client) {
    let server = MockServer::start().await;
    // Base URL given with /api/v1 and trailing slash: must be normalised.
    let client = Client::new(&format!("{}/api/v1/", server.uri()), KEY).unwrap();
    (server, client)
}

fn forbidden_key() -> ResponseTemplate {
    // Exact shape of Seerr's auth middleware rejection (verified against a live container).
    ResponseTemplate::new(403)
        .set_body_json(json!({"status": 403, "error": "You do not have permission to access this endpoint"}))
}

#[tokio::test]
async fn status_and_me() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "2.7.3", "commitTag": "ad492f4", "updateAvailable": false,
            "commitsBehind": 0, "restartRequired": false
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/me"))
        .and(header("X-Api-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1, "email": "admin@example.com", "username": null, "displayName": "Admin",
            "userType": 3, "permissions": 2, "avatar": "/avatar.png",
            "createdAt": "2020-09-02T05:02:23.000Z", "updatedAt": "2020-09-02T05:02:23.000Z",
            "requestCount": 5
        })))
        .mount(&server)
        .await;

    let st = client.status().await.unwrap();
    assert_eq!(st.version, "2.7.3");
    assert_eq!(st.commit_tag.as_deref(), Some("ad492f4"));
    let me = client.me().await.unwrap();
    assert_eq!(me.id, 1);
    assert_eq!(me.display_name, "Admin");
    assert!(me.can_request_movies() && me.can_request_tv());
}

#[tokio::test]
async fn bad_api_key_is_unauthorized() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/auth/me")).respond_with(forbidden_key()).mount(&server).await;
    Mock::given(path("/api/v1/request")).respond_with(forbidden_key()).mount(&server).await;

    let err = client.me().await.unwrap_err();
    assert!(matches!(err, Error::Unauthorized(_)), "{err:?}");
    assert_eq!(err.to_string(), "Seerr rejected the API key: You do not have permission to access this endpoint");
    // Same body on a request is still an auth problem, not a permission/quota one.
    let err = client.request_movie(1, None).await.unwrap_err();
    assert!(matches!(err, Error::Unauthorized(_)), "{err:?}");
}

#[tokio::test]
async fn search_parses_movies_and_tv_and_skips_people() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Tom & Jerry's (1940)!"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "page": 2, "totalPages": 7, "totalResults": 130,
            "results": [
                { "id": 550, "mediaType": "movie", "popularity": 10, "posterPath": "/fight.jpg",
                  "backdropPath": "/fb.jpg", "voteCount": 100, "voteAverage": 8.4, "genreIds": [18],
                  "overview": "A <i>movie</i>.<br>Of fists.", "originalLanguage": "en", "title": "Fight Club",
                  "originalTitle": "Fight Club", "releaseDate": "1999-10-15", "adult": false, "video": false,
                  "mediaInfo": { "id": 1, "tmdbId": 550, "tvdbId": null, "status": 5, "requests": [],
                                 "createdAt": "2020-09-12T10:00:27.000Z", "updatedAt": "2020-09-12T10:00:27.000Z" } },
                { "id": 1399, "mediaType": "tv", "posterPath": "/got.jpg", "overview": "A series",
                  "name": "Game of Thrones", "originalName": "Game of Thrones", "originCountry": ["US"],
                  "firstAirDate": "2011-04-17",
                  "mediaInfo": { "id": 2, "tmdbId": 1399, "tvdbId": 121361, "status": 2,
                                 "requests": [ { "id": 9, "status": 1 } ] } },
                { "id": 287, "mediaType": "person", "profilePath": "/p.jpg", "adult": false,
                  "knownFor": [ { "id": 550, "mediaType": "movie", "title": "Fight Club" } ] },
                { "id": 42, "mediaType": "movie", "title": "No Media Info", "releaseDate": "",
                  "posterPath": null },
                { "mediaType": "movie", "title": "broken: no id" }
            ]
        })))
        .mount(&server)
        .await;

    let page = client.search("  Tom & Jerry's (1940)!  ", 2).await.unwrap();
    assert_eq!((page.page, page.total_pages, page.total_results), (2, 7, 130));
    assert_eq!(page.results.len(), 3);

    let m = &page.results[0];
    assert_eq!((m.media_type, m.tmdb_id, m.title.as_str(), m.year), (MediaType::Movie, 550, "Fight Club", Some(1999)));
    assert_eq!(m.poster_path.as_deref(), Some("/fight.jpg"));
    assert_eq!(m.overview, "A movie.\nOf fists.");
    assert_eq!((m.status, m.requested), (MediaStatus::Available, false));

    let t = &page.results[1];
    assert_eq!((t.media_type, t.tmdb_id, t.title.as_str(), t.year), (MediaType::Tv, 1399, "Game of Thrones", Some(2011)));
    assert_eq!((t.status, t.requested), (MediaStatus::Pending, true));

    let n = &page.results[2];
    assert_eq!((n.status, n.requested, n.year, n.poster_path.clone()), (MediaStatus::Unknown, false, None, None));

    // Strict encoding on the wire: no '+', quotes or brackets left bare.
    let reqs = server.received_requests().await.unwrap();
    let q = reqs[0].url.query().unwrap();
    assert_eq!(q, "query=Tom%20%26%20Jerry%27s%20%281940%29%21&page=2");
}

#[tokio::test]
async fn empty_search_makes_no_request() {
    let (server, client) = setup().await;
    let page = client.search("   ", 1).await.unwrap();
    assert!(page.results.is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn movie_details() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/movie/550"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 550, "imdbId": "tt0137523", "adult": false, "backdropPath": "/b.jpg",
            "posterPath": "/p.jpg", "budget": 1000, "genres": [{"id": 18, "name": "Drama"}],
            "homepage": "", "originalLanguage": "en", "originalTitle": "Fight Club",
            "overview": "Soap &amp; <b>fists</b>.", "popularity": 10, "releaseDate": "1999-10-15", "revenue": 0,
            "runtime": 139, "status": "Released", "tagline": "Mischief.<br>Mayhem.", "title": "Fight Club",
            "video": false, "voteAverage": 8.4, "voteCount": 100,
            "mediaInfo": { "status": 3, "requests": [ { "id": 3, "status": 2 } ] },
            "relatedVideos": [
                { "site": "YouTube", "key": "clip", "type": "Clip" }, { "site": "Vimeo", "key": "1", "type": "Trailer" },
                { "site": "YouTube", "key": "a/b", "type": "Trailer" }, { "site": "YouTube", "key": "aB-9_x", "type": "Trailer" }
            ],
            "watchProviders": [
                { "iso_3166_1": "DE", "buy": [{ "name": "Shop" }], "flatrate": [
                    { "displayPriority": 9, "name": "Netflix Standard with Ads" }, { "displayPriority": 0, "name": "Netflix" },
                    { "displayPriority": 10, "name": "Max with Ads" }, { "displayPriority": 11, "name": "Max" }, { "name": "Maxdome" }
                ] },
                { "iso_3166_1": "FR", "buy": [{ "name": "Shop" }] }
            ]
        })))
        .mount(&server)
        .await;
    let d = client.movie_details(550).await.unwrap();
    assert_eq!((d.tmdb_id, d.title.as_str(), d.year, d.runtime_minutes), (550, "Fight Club", Some(1999), Some(139)));
    assert_eq!(d.genres, vec!["Drama"]);
    assert_eq!((d.overview.as_str(), d.tagline.as_deref()), ("Soap & fists.", Some("Mischief.\nMayhem.")));
    assert_eq!(d.trailer.as_deref(), Some("https://www.youtube.com/watch?v=aB-9_x"));
    assert_eq!(d.streams, [seerr::Streams { country: "DE".into(), names: vec!["Netflix".into(), "Max".into(), "Maxdome".into()] }]);
    assert_eq!(d.imdb_id.as_deref(), Some("tt0137523"));
    assert_eq!((d.status, d.requested), (MediaStatus::Processing, true));
}

#[tokio::test]
async fn tv_details_with_season_status() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/tv/1399"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1399, "name": "Game of Thrones", "firstAirDate": "2011-04-17", "overview": "Ice &amp;<br>fire.", "tagline": "<i>Winter</i>",
            "posterPath": "/got.jpg", "numberOfSeasons": 3, "genres": [{"id": 1, "name": "Drama"}],
            "externalIds": { "tvdbId": 121361, "imdbId": "tt0944947" },
            "keywords": [ { "id": 210024, "name": "anime" }, { "id": 1, "name": "based on manga" }, { "id": 2 } ],
            "seasons": [
                { "id": 3, "airDate": "2013-03-31", "episodeCount": 10, "name": "Season 3", "overview": "", "seasonNumber": 3 },
                { "id": 0, "airDate": null, "episodeCount": 14, "name": "Specials", "seasonNumber": 0 },
                { "id": 1, "airDate": "2011-04-17", "episodeCount": 10, "name": "Season 1", "seasonNumber": 1, "posterPath": "/s1.jpg" },
                { "id": 2, "airDate": "2012-04-01", "episodeCount": 10, "name": "", "seasonNumber": 2 }
            ],
            "mediaInfo": {
                "status": 4, "tvdbId": 121361, "externalServiceId": 42,
                "seasons": [ { "seasonNumber": 1, "status": 5 }, { "seasonNumber": 2, "status": 3 } ],
                "requests": [
                    { "id": 7, "status": 2, "seasons": [ { "id": 70, "seasonNumber": 2, "status": 2 } ] },
                    { "id": 8, "status": 3, "seasons": [ { "id": 80, "seasonNumber": 3, "status": 3 } ] }
                ]
            }
        })))
        .mount(&server)
        .await;
    let d = client.tv_details(1399).await.unwrap();
    assert_eq!((d.name.as_str(), d.year, d.tvdb_id, d.number_of_seasons), ("Game of Thrones", Some(2011), Some(121361), Some(3)));
    assert_eq!((d.overview.as_str(), d.tagline.as_deref()), ("Ice &\nfire.", Some("Winter")));
    assert_eq!(d.status, MediaStatus::PartiallyAvailable);
    let nums: Vec<u32> = d.seasons.iter().map(|s| s.season_number).collect();
    assert_eq!(nums, vec![0, 1, 2, 3]);
    assert_eq!(d.seasons[1].status, MediaStatus::Available);
    assert_eq!(d.seasons[1].poster_path.as_deref(), Some("/s1.jpg"));
    assert_eq!((d.seasons[2].name.as_str(), d.seasons[2].status, d.seasons[2].requested), ("Season 2", MediaStatus::Processing, true));
    // Season 3's only request was declined, so it can be requested again.
    assert_eq!((d.seasons[3].status, d.seasons[3].requested, d.seasons[3].episode_count), (MediaStatus::Unknown, false, 10));
    assert_eq!(d.requestable_seasons(), vec![3]);
    let requests: Vec<_> = d.requests.iter().map(|r| (r.id, r.status, r.seasons.as_slice())).collect();
    assert_eq!(requests, [(7, RequestStatus::Approved, &[2][..]), (8, RequestStatus::Declined, &[3])]);
    assert!(d.anime && d.in_sonarr);
    assert_eq!(d.keywords, ["anime", "based on manga"]);
}

#[tokio::test]
async fn quality_choices_of_the_default_server() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/service/sonarr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 0, "name": "4K", "is4k": true, "isDefault": true, "activeProfileId": 5 },
            { "id": 1, "name": "Old", "is4k": false, "isDefault": false, "activeProfileId": 1 },
            { "id": 2, "name": "Main", "is4k": false, "isDefault": true, "activeProfileId": 4 }
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/service/sonarr/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "server": { "id": 2, "isDefault": true, "activeProfileId": 4, "activeAnimeProfileId": 6 },
            "profiles": [ { "id": 4, "name": "HD-1080p" }, { "id": 6, "name": "Anime" }, { "id": 7, "name": "" } ],
            "rootFolders": [], "languageProfiles": null, "tags": []
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/service/radarr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;

    let q = client.quality_choices(MediaType::Tv).await.unwrap().unwrap();
    assert_eq!(q.server_id, 2);
    assert_eq!(q.profiles.iter().map(|p| p.id).collect::<Vec<_>>(), vec![4, 6]);
    assert_eq!((q.default_name(false), q.default_name(true)), (Some("HD-1080p"), Some("Anime")));
    assert_eq!(client.quality_choices(MediaType::Movie).await.unwrap(), None);
}

#[tokio::test]
async fn a_picked_quality_goes_with_the_request() {
    let (server, client) = setup().await;
    for body in [
        json!({"mediaType": "movie", "mediaId": 550, "serverId": 0, "profileId": 7}),
        json!({"mediaType": "tv", "mediaId": 1399, "seasons": [2], "serverId": 0, "profileId": 7}),
    ] {
        Mock::given(method("POST"))
            .and(path("/api/v1/request"))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1, "status": 2 })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let quality = Some(Quality { server_id: 0, profile_id: 7 });
    client.request_movie(550, quality).await.unwrap();
    client.request_tv(1399, Seasons::List(vec![2]), quality).await.unwrap();
}

#[tokio::test]
async fn request_movie_and_tv_bodies() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .and(header("X-Api-Key", KEY))
        .and(body_json(json!({"mediaType": "movie", "mediaId": 550})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 11, "status": 2, "media": { "tmdbId": 550, "status": 3 }, "is4k": false,
            "createdAt": "2020-09-12T10:00:27.000Z", "updatedAt": "2020-09-12T10:00:27.000Z"
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .and(body_json(json!({"mediaType": "tv", "mediaId": 1399, "seasons": "all"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 12, "status": 1, "seasons": [ {"seasonNumber": 1}, {"seasonNumber": 2} ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .and(body_json(json!({"mediaType": "tv", "mediaId": 1399, "seasons": [1, 3]})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 13, "status": 1 })))
        .mount(&server)
        .await;

    let r = client.request_movie(550, None).await.unwrap();
    assert_eq!((r.id, r.status), (11, RequestStatus::Approved));
    assert_eq!(r.summary(), "Request approved");
    let r = client.request_tv(1399, Seasons::All, None).await.unwrap();
    assert_eq!((r.id, r.status, r.seasons.clone()), (12, RequestStatus::PendingApproval, vec![1, 2]));
    let r = client.request_tv(1399, Seasons::List(vec![3, 1, 3]), None).await.unwrap();
    assert_eq!(r.id, 13);

    let err = client.request_tv(1399, Seasons::List(vec![]), None).await.unwrap_err();
    assert!(matches!(err, Error::NothingToRequest(_)));
}

async fn request_error(status: u16, body: serde_json::Value) -> Error {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    client.request_movie(550, None).await.unwrap_err()
}

#[tokio::test]
async fn request_errors_are_typed() {
    let e = request_error(409, json!({"message": "Request for this media already exists."})).await;
    assert!(matches!(e, Error::AlreadyRequested(_)), "{e:?}");
    assert_eq!(e.to_string(), "Already requested: Request for this media already exists.");

    let e = request_error(403, json!({"message": "Movie Quota exceeded."})).await;
    assert!(matches!(e, Error::QuotaExceeded(_)), "{e:?}");
    assert_eq!(e.to_string(), "Request quota reached: Movie Quota exceeded.");

    let e = request_error(403, json!({"message": "You do not have permission to request movies."})).await;
    assert!(matches!(e, Error::Forbidden(_)), "{e:?}");
    assert_eq!(e.status(), Some(403));

    let e = request_error(202, json!({"message": "No seasons available to request"})).await;
    assert!(matches!(e, Error::NothingToRequest(ref m) if m == "No seasons available to request"), "{e:?}");

    let e = request_error(500, json!({"message": "Something went wrong."})).await;
    assert_eq!(e.to_string(), "Seerr error (HTTP 500): Something went wrong.");
}

#[tokio::test]
async fn other_errors() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/movie/1"))
        .respond_with(ResponseTemplate::new(404).set_body_json(
            json!({"message": "Unable to retrieve movie.", "errors": [{"path": "/api/v1/movie/1", "message": "Unable to retrieve movie."}]}),
        ))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "message": "Parameter 'query' must be url encoded. Its value may not contain reserved characters.",
            "errors": [{"path": ".query.query", "message": "Parameter 'query' must be url encoded. Its value may not contain reserved characters."}]
        })))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<!doctype html><html></html>"))
        .mount(&server)
        .await;

    let e = client.movie_details(1).await.unwrap_err();
    assert_eq!(e.to_string(), "Not found on Seerr: Unable to retrieve movie.");
    assert!(e.is_unknown_title());
    let gone = |message: &str| Error::Api { status: 500, message: message.into() }.is_unknown_title();
    assert!(gone("[TMDB] Failed to fetch TV show details: Request failed with status code 404"));
    assert!(!gone("Unable to retrieve movie."), "also TMDB being down");
    assert!(!gone("Something went wrong."));
    assert!(!Error::Network("timed out".into()).is_unknown_title());
    let e = client.search("x", 1).await.unwrap_err();
    assert!(matches!(e, Error::Api { status: 400, .. }), "{e:?}");
    let e = client.status().await.unwrap_err();
    assert!(matches!(e, Error::Decode(_)), "{e:?}");
    assert!(e.to_string().contains("check the server address"));
}

#[tokio::test]
async fn unreachable_server_is_network_error() {
    let client = Client::new("http://127.0.0.1:9", KEY).unwrap();
    let e = client.status().await.unwrap_err();
    assert!(matches!(e, Error::Network(_)), "{e:?}");
}

/// Run against a real server: `SEERR_LIVE_URL=http://localhost:5055 cargo test -- --ignored live`
#[tokio::test]
#[ignore]
async fn live_status_and_bad_key() {
    let Ok(url) = std::env::var("SEERR_LIVE_URL") else { return };
    let client = Client::new(&url, "definitely-not-the-key").unwrap();
    let st = client.status().await.unwrap();
    assert!(!st.version.is_empty());
    let e = client.me().await.unwrap_err();
    assert!(matches!(e, Error::Unauthorized(_)), "{e:?}");
    // Reserved characters must be encoded or Seerr answers 400 before auth.
    let e = client.search("Tom & Jerry's (1940)! a+b*", 1).await.unwrap_err();
    assert!(matches!(e, Error::Unauthorized(_)), "{e:?}");
    println!("live: version {} / {e}", st.version);
}

#[tokio::test]
async fn discover_lists() {
    let (server, client) = setup().await;
    // Trending mixes movies, TV and people; people are dropped.
    Mock::given(method("GET"))
        .and(path("/api/v1/discover/trending"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "page": 1, "totalPages": 500, "totalResults": 10000,
            "results": [
                {"id": 1311031, "mediaType": "movie", "title": "Demon Slayer: Infinity Castle",
                 "releaseDate": "2025-07-18", "posterPath": "/ds.jpg", "voteAverage": 7.6,
                 "mediaInfo": {"id": 4, "tmdbId": 1311031, "status": 5, "jellyfinMediaId": "a1b2c3", "requests": []}},
                {"id": 2, "mediaType": "person", "name": "Someone", "profilePath": "/p.jpg"},
                {"id": 95479, "mediaType": "tv", "name": "Jujutsu Kaisen", "firstAirDate": "2020-10-03",
                 "mediaInfo": {"id": 9, "tmdbId": 95479, "status": 3, "requests": [{"id": 3, "status": 2}]}}
            ]
        })))
        .mount(&server)
        .await;
    // The upcoming lists carry `mediaType` too (Seerr sets it on every result).
    Mock::given(method("GET"))
        .and(path("/api/v1/discover/movies/upcoming"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "page": 2, "totalPages": 7, "totalResults": 130,
            "results": [{"id": 9, "mediaType": "movie", "title": "Soon", "releaseDate": "2027-01-15"}]
        })))
        .mount(&server)
        .await;

    let page = client.discover(seerr::Discover::Trending, 0).await.unwrap();
    assert_eq!(page.results.len(), 2);
    let movie = &page.results[0];
    assert_eq!(movie.media_type, MediaType::Movie);
    assert_eq!(movie.release_date.as_deref(), Some("2025-07-18"));
    assert_eq!(movie.status, MediaStatus::Available);
    assert_eq!(movie.jellyfin_id.as_deref(), Some("a1b2c3"));
    let show = &page.results[1];
    assert_eq!(show.media_type, MediaType::Tv);
    assert_eq!(show.status, MediaStatus::Processing);
    assert!(show.requested);
    assert_eq!(show.jellyfin_id, None);

    let soon = client.discover(seerr::Discover::UpcomingMovies, 2).await.unwrap();
    assert_eq!((soon.page, soon.total_pages), (2, 7));
    assert_eq!(soon.results[0].title, "Soon");
    assert_eq!(soon.results[0].year, Some(2027));
}

#[tokio::test]
async fn a_season_can_be_requested_unless_seerr_has_a_request_for_it() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/tv/1399"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1399, "name": "Show", "numberOfSeasons": 5,
            "seasons": [
                { "id": 1, "episodeCount": 10, "name": "Season 1", "seasonNumber": 1 },
                { "id": 2, "episodeCount": 10, "name": "Season 2", "seasonNumber": 2 },
                { "id": 3, "episodeCount": 10, "name": "Season 3", "seasonNumber": 3 },
                { "id": 4, "episodeCount": 10, "name": "Season 4", "seasonNumber": 4 },
                { "id": 5, "episodeCount": 10, "name": "Season 5", "seasonNumber": 5 }
            ],
            "mediaInfo": {
                "status": 4,
                "seasons": [
                    { "seasonNumber": 1, "status": 6 },
                    { "seasonNumber": 2, "status": 7 },
                    { "seasonNumber": 4, "status": 5 }
                ],
                "requests": [
                    // Came, and was then deleted.
                    { "id": 1, "status": 5, "seasons": [ { "seasonNumber": 1 } ] },
                    // Deleted, and asked for again: it stays deleted until it is back.
                    { "id": 2, "status": 2, "seasons": [ { "seasonNumber": 2 } ] },
                    // A 4K request doesn't block the standard version.
                    { "id": 3, "status": 1, "is4k": true, "seasons": [ { "seasonNumber": 3 } ] },
                    // One that failed does: Seerr takes no other until that is sent
                    // again or deleted.
                    { "id": 4, "status": 4, "seasons": [ { "seasonNumber": 5 } ] },
                    // Season 4 is available: its approved request is done.
                    { "id": 5, "status": 2, "seasons": [ { "seasonNumber": 4 } ] }
                ]
            }
        })))
        .mount(&server)
        .await;
    let d = client.tv_details(1399).await.unwrap();
    assert_eq!(d.seasons[0].status, MediaStatus::Deleted);
    // Status 7 (Jellyseerr's DELETED after BLOCKLISTED was added) is known.
    assert_eq!(d.seasons[1].status, MediaStatus::Deleted);
    let requested: Vec<u32> = d.seasons.iter().filter(|s| s.requested).map(|s| s.season_number).collect();
    assert_eq!(requested, [2, 5]);
    assert_eq!(d.requestable_seasons(), vec![1, 3]);
}

#[tokio::test]
async fn deleted_movie_with_old_request_is_not_requested() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/movie/550"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 550, "title": "Fight Club",
            "mediaInfo": { "status": 6, "requests": [ { "id": 3, "status": 2 } ] }
        })))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/movie/551"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 551, "title": "Other",
            "mediaInfo": { "status": 1, "requests": [ { "id": 4, "status": 1, "is4k": true } ] }
        })))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/movie/552"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 552, "title": "Again",
            "mediaInfo": { "status": 7, "requests": [ { "id": 5, "status": 5 }, { "id": 6, "status": 1 } ] }
        })))
        .mount(&server)
        .await;
    let d = client.movie_details(550).await.unwrap();
    assert_eq!((d.status, d.requested), (MediaStatus::Deleted, false));
    let d = client.movie_details(551).await.unwrap();
    assert!(!d.requested, "a 4K request must not mark the standard version");
    let d = client.movie_details(552).await.unwrap();
    assert_eq!((d.status, d.requested), (MediaStatus::Deleted, true), "re-requested after the removal");
}

#[tokio::test]
async fn created_request_with_odd_body_is_success() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/request"))
        .respond_with(ResponseTemplate::new(201).set_body_string("OK"))
        .mount(&server)
        .await;
    let r = client.request_movie(550, None).await.unwrap();
    assert_eq!(r.status, RequestStatus::Unknown);
}

#[tokio::test]
async fn redirects_to_another_origin_are_refused() {
    let (server, client) = setup().await;
    let other = MockServer::start().await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", format!("{}/login", other.uri())))
        .mount(&server)
        .await;
    Mock::given(path("/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "x"})))
        .expect(0)
        .mount(&other)
        .await;
    let e = client.status().await.unwrap_err();
    assert!(e.to_string().contains("different address"), "{e}");

    // A redirect on the same server is still followed.
    Mock::given(path("/api/v1/auth/me"))
        .respond_with(ResponseTemplate::new(301).insert_header("Location", "/api/v1/auth/me2"))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/auth/me2"))
        .and(header("X-Api-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 1, "displayName": "A", "permissions": 2})))
        .mount(&server)
        .await;
    assert_eq!(client.me().await.unwrap().id, 1);
}

#[tokio::test]
async fn requests_of_one_user() {
    let (server, client) = setup().await;
    // Fields of schema MediaRequest in seerr-api.yml.
    Mock::given(path("/api/v1/request"))
        .and(wiremock::matchers::query_param("requestedBy", "7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 2, "type": "movie", "status": 5, "is4k": false,
              "media": { "tmdbId": 550, "mediaType": "movie", "status": 5, "status4k": 1 } },
            { "id": 1, "type": "movie", "status": 2, "is4k": true,
              "media": { "tmdbId": 551, "mediaType": "movie", "status": 5, "status4k": 3 } }
        ] })))
        .expect(1)
        .mount(&server)
        .await;
    let got: Vec<_> = client.requests_by(7, 100).await.unwrap().iter().map(|r| (r.id, r.is_4k)).collect();
    assert_eq!(got, [(2, false), (1, true)]);
}

#[tokio::test]
async fn person_credits_with_roles_and_status() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/person/287/combined_credits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 287,
            "cast": [
                {"id": 550, "mediaType": "movie", "title": "Fight Club", "releaseDate": "1999-10-15",
                 "character": "Tyler Durden", "voteCount": 30000, "genreIds": [18], "adult": false,
                 "mediaInfo": {"status": 5, "jellyfinMediaId": "abc"}},
                {"id": 1, "mediaType": "tv", "name": "Late Show", "character": null, "voteCount": null,
                 "genreIds": [10767], "posterPath": null},
                {"id": "broken", "mediaType": "movie"}
            ],
            "crew": [{"id": 9, "mediaType": "movie", "title": "Made It", "job": "Producer", "voteCount": 12}]
        })))
        .mount(&server)
        .await;
    let credits = client.person_credits(287).await.unwrap();
    assert_eq!(credits.len(), 3);
    assert_eq!((credits[0].role.as_str(), credits[0].votes, credits[0].cast), ("Tyler Durden", 30000, true));
    assert_eq!(credits[0].title.status, MediaStatus::Available);
    assert_eq!(credits[0].title.jellyfin_id.as_deref(), Some("abc"));
    assert_eq!((credits[1].role.as_str(), credits[1].genre_ids.as_slice()), ("", &[10767][..]));
    assert_eq!((credits[2].role.as_str(), credits[2].cast), ("Producer", false));
}

#[tokio::test]
async fn title_cast_ids() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/tv/1399"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1399, "name": "Show",
            "credits": {"cast": [{"id": 5, "name": "Ann Lee", "character": "X", "profilePath": "/ann.jpg"}, {"id": 6, "name": null}], "crew": []}
        })))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/movie/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 2, "title": "No credits"})))
        .mount(&server)
        .await;
    let cast = client.title_cast(MediaType::Tv, 1399).await.unwrap();
    assert_eq!(cast, [seerr::CastRef { id: 5, name: "Ann Lee".into(), role: "X".into(), photo_path: Some("/ann.jpg".into()) }]);
    assert!(client.title_cast(MediaType::Movie, 2).await.unwrap().is_empty());
}

#[tokio::test]
async fn request_list_pages_and_keeps_declined_ones() {
    let (server, client) = setup().await;
    let queued = |season: u32, id: &str, size: u32, left: u32| {
        json!({ "size": size, "sizeLeft": left, "downloadId": id, "episode": { "seasonNumber": season } })
    };
    Mock::given(path("/api/v1/request"))
        .and(wiremock::matchers::query_param("skip", "50"))
        .and(wiremock::matchers::query_param("take", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pageInfo": { "pages": 2, "pageSize": 50, "results": 54, "page": 2 },
            "results": [
                { "id": 4, "type": "tv", "status": 2, "is4k": false, "createdAt": "2026-12-20T18:04:05.000Z",
                  "requestedBy": { "id": 7, "displayName": "Mia", "permissions": 32 },
                  "seasons": [{ "seasonNumber": 1, "status": 5 }, { "seasonNumber": 2, "status": 2 }],
                  "media": { "tmdbId": 30, "mediaType": "tv", "status": 4, "jellyfinMediaId": "abc",
                    // Season 2 in one file, listed per episode; season 9 wasn't asked for.
                    "downloadStatus": [queued(2, "pack", 1000, 250), queued(2, "pack", 1000, 250), queued(9, "x", 9000, 9000), "odd"] } },
                { "id": 3, "type": "movie", "status": 3, "media": { "tmdbId": 20, "mediaType": "movie", "status": 1 } },
                { "id": 2, "type": "movie", "status": 2, "is4k": true,
                  "media": { "tmdbId": 21, "mediaType": "movie", "status": 5, "status4k": 3, "downloadStatus": [queued(0, "hd", 10, 5)] } },
                { "id": 1, "type": "movie", "media": null }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let page = client.request_list(None, 50, 50).await.unwrap();
    // The one without a title counts, or the next page would repeat one.
    assert_eq!((page.next, page.total, page.requests.len()), (54, 54, 3));
    let show = &page.requests[0];
    assert_eq!((show.seasons.as_slice(), show.seasons_done, show.download), (&[1, 2][..], 1, Some(0.75)));
    assert_eq!(show.requested_by, Some(seerr::Requester { id: 7, name: "Mia".into() }));
    assert_eq!((show.created_at.as_deref(), show.jellyfin_id.as_deref()), (Some("2026-12-20T18:04:05.000Z"), Some("abc")));
    assert_eq!((page.requests[1].status, page.requests[1].download), (RequestStatus::Declined, None));
    // The normal version's download says nothing about the 4K one.
    let four_k = &page.requests[2];
    assert_eq!((four_k.media_status_4k, four_k.download), (MediaStatus::Processing, None));
}

#[tokio::test]
async fn counts_the_requests_that_wait() {
    let (server, client) = setup().await;
    Mock::given(path("/api/v1/request/count"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "total": 9, "pending": 3, "approved": 6 })))
        .mount(&server)
        .await;
    assert_eq!(client.waiting().await.unwrap(), 3);
}

#[tokio::test]
async fn requests_can_be_answered_retried_and_deleted() {
    let (server, client) = setup().await;
    for (verb, at) in [("POST", "approve"), ("POST", "decline"), ("POST", "retry")] {
        Mock::given(method(verb))
            .and(path(format!("/api/v1/request/5/{at}")))
            .and(header("X-Api-Key", KEY))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 5, "status": 2 })))
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(method("DELETE")).and(path("/api/v1/request/5")).respond_with(ResponseTemplate::new(204)).expect(1).mount(&server).await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/request/6"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "message": "You do not have permission to delete this request." })))
        .mount(&server)
        .await;
    client.approve(5).await.unwrap();
    client.decline(5).await.unwrap();
    client.retry(5).await.unwrap();
    client.delete_request(5).await.unwrap();
    assert!(matches!(client.delete_request(6).await, Err(Error::Unauthorized(_))));
    assert!(matches!(client.delete_request(7).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn files_are_deleted_by_version() {
    let (server, client) = setup().await;
    let info = json!({
        "id": 12, "status": 5, "jellyfinMediaId": "abc", "externalServiceId": 3,
        "status4k": 5, "jellyfinMediaId4k": "def", "externalServiceId4k": 0
    });
    Mock::given(path("/api/v1/movie/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "title": "Big", "mediaInfo": info })))
        .mount(&server)
        .await;
    for (is_4k, answer) in [("false", 204), ("true", 404)] {
        Mock::given(method("DELETE"))
            .and(path("/api/v1/media/12/file"))
            .and(query_param("is4k", is_4k))
            .and(header("X-Api-Key", KEY))
            .respond_with(ResponseTemplate::new(answer))
            .expect(1)
            .mount(&server)
            .await;
    }
    let managed = client.movie_details(7).await.unwrap().managed;
    let ids: Vec<_> = managed.iter().map(|m| (m.is_4k, m.jellyfin_id.as_deref())).collect();
    assert_eq!(ids, [(false, Some("abc")), (true, Some("def"))]);
    client.delete_files(&managed[0]).await.unwrap();
    assert!(matches!(client.delete_files(&managed[1]).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn a_removed_title_is_no_longer_managed() {
    let (server, client) = setup().await;
    // Seerr keeps the number that Sonarr had for it.
    let info = json!({ "id": 12, "status": 7, "jellyfinMediaId": "abc", "externalServiceId": 3 });
    Mock::given(path("/api/v1/tv/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "name": "Big", "mediaInfo": info })))
        .mount(&server)
        .await;
    assert_eq!(client.tv_details(7).await.unwrap().managed, []);
}
