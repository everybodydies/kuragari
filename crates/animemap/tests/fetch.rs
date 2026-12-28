//! Download / cache behaviour against a mock server.

use std::time::Duration;

use animemap::{FetchStatus, Mapper, Sources};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const JSON: &str = r#"[{"type":"TV","anidb_id":1,"anilist_id":101}]"#;
const XML: &str = r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="1"/></anime-list>"#;

fn sources(server: &MockServer) -> Sources {
    Sources {
        fribb_url: format!("{}/fribb.json", server.uri()),
        anime_lists_url: format!("{}/list.xml", server.uri()),
    }
}

async fn serve(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/fribb.json"))
        .and(header("if-none-match", "\"j1\""))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/list.xml"))
        .and(header("if-none-match", "\"x1\""))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/fribb.json"))
        .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"j1\"").set_body_string(JSON))
        .with_priority(5)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/list.xml"))
        .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"x1\"").set_body_string(XML))
        .with_priority(5)
        .mount(server)
        .await;
}

#[tokio::test]
async fn download_revalidate_and_fallback() {
    let dir = tempfile::tempdir().expect("tempdir");
    let client = reqwest::Client::new();
    let server = MockServer::start().await;
    serve(&server).await;
    let src = sources(&server);
    let day = Duration::from_secs(86_400);

    let m = Mapper::load_with(&client, &src, dir.path(), day).await.expect("first load");
    let info = m.load_info().expect("info");
    assert_eq!((info.fribb, info.anime_lists), (FetchStatus::Downloaded, FetchStatus::Downloaded));
    assert_eq!(m.anilist_for_anidb(1), Some(101));

    let m = Mapper::load_with(&client, &src, dir.path(), day).await.expect("fresh");
    assert_eq!(m.load_info().map(|i| i.fribb), Some(FetchStatus::Fresh));

    let m = Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("304");
    let info = m.load_info().expect("info");
    assert_eq!((info.fribb, info.anime_lists), (FetchStatus::NotModified, FetchStatus::NotModified));

    // Server broken: stale cache is used.
    server.reset().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let m = Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("stale");
    assert_eq!(m.load_info().map(|i| i.fribb), Some(FetchStatus::StaleFallback));
    assert_eq!(m.anilist_for_anidb(1), Some(101));

    // An HTML error page with status 200 must not replace the cache.
    server.reset().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>rate limited</html>"))
        .mount(&server)
        .await;
    let m = Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("stale");
    assert_eq!(m.load_info().map(|i| i.anime_lists), Some(FetchStatus::StaleFallback));
    assert_eq!(m.anilist_for_anidb(1), Some(101));

    // No cache and no server: error.
    let empty = tempfile::tempdir().expect("tempdir");
    assert!(Mapper::load_with(&client, &src, empty.path(), day).await.is_err());
}

/// A download that passes the cheap sniff test but does not parse must not
/// replace the good cache, and the reason is reported.
#[tokio::test]
async fn malformed_download_keeps_the_old_cache() {
    let dir = tempfile::tempdir().expect("tempdir");
    let client = reqwest::Client::new();
    let server = MockServer::start().await;
    serve(&server).await;
    let src = sources(&server);
    Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("first load");

    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/fribb.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"[{"anidb_id":1,"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/list.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"<anime-list><anime anidbid="1">\n<<<<<<< HEAD\n</wrong></anime-list>"#),
        )
        .mount(&server)
        .await;
    let m = Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("old cache");
    let info = m.load_info().expect("info");
    assert_eq!((info.fribb, info.anime_lists), (FetchStatus::StaleFallback, FetchStatus::StaleFallback));
    assert!(info.fribb_error.is_some() && info.anime_lists_error.is_some(), "{info:?}");
    assert_eq!(m.anilist_for_anidb(1), Some(101));
    let cached = std::fs::read_to_string(dir.path().join(animemap::FRIBB_FILE)).unwrap();
    assert_eq!(cached, JSON);
}

/// A cached file that became unreadable (e.g. truncated by a power loss)
/// falls back to the copy kept from before the last download.
#[tokio::test]
async fn corrupt_cache_falls_back_to_backup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let client = reqwest::Client::new();
    let server = MockServer::start().await;
    serve(&server).await;
    let src = sources(&server);
    let day = Duration::from_secs(86_400);
    Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("first");
    // Second download (no validators sent for a 200): the first copy becomes .bak.
    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/fribb.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(JSON))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/list.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(XML))
        .mount(&server)
        .await;
    Mapper::load_with(&client, &src, dir.path(), Duration::ZERO).await.expect("second");
    let fribb = dir.path().join(animemap::FRIBB_FILE);
    let mut bak = fribb.clone().into_os_string();
    bak.push(".bak");
    assert!(std::path::Path::new(&bak).exists());

    std::fs::write(&fribb, b"").unwrap();
    let m = Mapper::load_with(&client, &src, dir.path(), day).await.expect("backup");
    assert_eq!(m.anilist_for_anidb(1), Some(101));
    // The broken copy is not trusted as fresh: the next load downloads it again.
    let m = Mapper::load_with(&client, &src, dir.path(), day).await.expect("refetch");
    assert_eq!(m.load_info().unwrap().fribb, FetchStatus::Downloaded);
    assert_eq!(m.load_info().unwrap().anime_lists, FetchStatus::Fresh);
    assert!(!std::fs::read(&fribb).unwrap().is_empty());
}
