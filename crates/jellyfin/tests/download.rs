//! Downloads (original and transcoded, resuming with Range) and writing back
//! offline progress, against wiremock.

use jellyfin::{Client, DeviceInfo, DownloadQuality, Session};
use serde_json::json;
use wiremock::matchers::{body_json, header, header_regex, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn device() -> DeviceInfo {
    DeviceInfo {
        client: "Kuragari".into(),
        version: "0.1.0".into(),
        device: "test box".into(),
        device_id: "dev-123".into(),
    }
}

async fn signed_in() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::new(&server.uri(), device())
        .expect("client")
        .with_session(Session {
            access_token: "tok".into(),
            user_id: "u1".into(),
            user_name: "demo".into(),
            server_id: "s1".into(),
        });
    (server, client)
}

async fn read_all(client: &Client, url: &str, offset: u64) -> (Vec<u8>, bool, Option<u64>) {
    let mut s = client.open_download(url, offset).await.expect("open");
    let mut out = Vec::new();
    while let Some(c) = s.next_chunk().await.expect("chunk") {
        out.extend_from_slice(&c);
    }
    (out, s.resumed, s.remaining)
}

#[tokio::test]
async fn original_download_url_and_body() {
    let (server, client) = signed_in().await;
    let url = client
        .download_url("m1", Some("src1"), DownloadQuality::Original, None)
        .expect("url");
    assert!(url.starts_with(&format!("{}/Items/m1/Download?", server.uri())), "{url}");
    assert!(url.contains("mediaSourceId=src1") && !url.contains("tok"), "{url}");

    Mock::given(method("GET"))
        .and(path("/Items/m1/Download"))
        .and(header_regex("authorization", "Token=\"tok\""))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .expect(1)
        .mount(&server)
        .await;
    let (body, resumed, remaining) = read_all(&client, &url, 0).await;
    assert_eq!(body, b"0123456789");
    assert!(!resumed);
    assert_eq!(remaining, Some(10));
}

#[tokio::test]
async fn resume_with_range() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(method("GET"))
        .and(path("/Items/m1/Download"))
        .and(header("range", "bytes=4-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 4-9/10")
                .set_body_bytes(b"456789".to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (body, resumed, remaining) = read_all(&client, &url, 4).await;
    assert_eq!(body, b"456789");
    assert!(resumed);
    assert_eq!(remaining, Some(6));
}

#[tokio::test]
async fn server_without_range_support_starts_over() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(&server)
        .await;
    let (body, resumed, _) = read_all(&client, &url, 4).await;
    assert_eq!(body, b"0123456789");
    assert!(!resumed, "a 200 to a Range request is the whole file");
}

#[tokio::test]
async fn transcoded_download_url() {
    let (server, client) = signed_in().await;
    let url = client
        .download_url("e1", None, DownloadQuality::Transcode { max_bitrate: 4_000_000 }, Some(2))
        .expect("url");
    assert!(url.starts_with(&format!("{}/Videos/e1/stream.mkv?", server.uri())), "{url}");
    for part in ["static=false", "videoCodec=h264", "audioCodec=aac", "videoBitRate=3808000", "deviceId=dev-123", "audioStreamIndex=2", "playSessionId=download-4000000-2", "maxWidth=1280", "maxHeight=720"] {
        assert!(url.contains(part), "{part} missing from {url}");
    }
    assert!(!url.contains("tok"), "{url}");
}

/// A server that sends the client on to another host (a login page, a file
/// store) must not hand it the access token.
#[tokio::test]
async fn a_redirect_does_not_pass_the_token_on() {
    let (server, client) = signed_in().await;
    let other = MockServer::start().await;
    Mock::given(path("/moved"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"x".to_vec()))
        .expect(2)
        .mount(&other)
        .await;
    for from in ["/Items/m1/Download", "/Videos/m1/s1/Subtitles/0/0/Stream.srt"] {
        Mock::given(path(from))
            .respond_with(ResponseTemplate::new(302).insert_header("location", format!("{}/moved", other.uri())))
            .mount(&server)
            .await;
    }
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    assert_eq!(read_all(&client, &url, 0).await.0, b"x");
    // The server puts the token in its subtitle addresses itself.
    let subtitle = format!("{}/Videos/m1/s1/Subtitles/0/0/Stream.srt?ApiKey=tok", server.uri());
    assert_eq!(client.get_bytes(&subtitle).await.expect("subtitle"), b"x");
    for r in other.received_requests().await.expect("recorded") {
        assert!(!format!("{:?}", r.headers).contains("tok"), "{:?}", r.headers);
        assert!(!r.url.as_str().contains("tok"), "{}", r.url);
    }
}

#[tokio::test]
async fn download_errors_map_to_status() {
    let (server, client) = signed_in().await;
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    let err = client.open_download(&url, 0).await.err().expect("error");
    assert!(matches!(err, jellyfin::Error::Forbidden(_)), "{err:?}");
}

#[tokio::test]
async fn update_user_data_new_endpoint() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/UserItems/e1/UserData"))
        .and(query_param("userId", "u1"))
        .and(body_json(json!({
            "PlaybackPositionTicks": 6_000_000_000i64,
            "Played": false,
            "LastPlayedDate": "2026-12-20T10:00:00Z"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "PlaybackPositionTicks": 6_000_000_000i64 })))
        .expect(1)
        .mount(&server)
        .await;
    client
        .update_user_data("e1", 6_000_000_000, Some(false), Some("2026-12-20T10:00:00Z"))
        .await
        .expect("update");
}

#[tokio::test]
async fn update_user_data_falls_back_to_old_endpoint() {
    let (server, client) = signed_in().await;
    Mock::given(path("/UserItems/e1/UserData"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Users/u1/Items/e1/UserData"))
        .and(body_json(json!({ "PlaybackPositionTicks": 0, "Played": true, "PlayCount": 1 })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    client.set_user_data("e1", 0, Some(true), None, Some(1)).await.expect("update");
}

#[tokio::test]
async fn unwatching_a_title_unwatches_its_other_versions() {
    let (server, client) = signed_in().await;
    let post = |id: &str, played: bool, ticks: i64| {
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .and(body_json(json!({ "PlaybackPositionTicks": ticks, "Played": false })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": played, "ItemId": id })))
            .expect(1)
    };
    // Still watched: the 720p version is.
    post("e1", true, 50).mount(&server).await;
    post("e1b", false, 0).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/Items/e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "e1", "MediaSources": [{ "Id": "e1" }, { "Id": "e1b" }] })))
        .expect(1)
        .mount(&server)
        .await;
    client.unwatch("e1", 50, None).await.expect("unwatch");
    // One file: nothing more is asked.
    post("e2", false, 0).mount(&server).await;
    client.unwatch("e2", 0, None).await.expect("unwatch");
}

#[tokio::test]
async fn resume_sends_if_range_and_reports_validator() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=4-"))
        .and(header("if-range", "\"v1\""))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 4-9/10")
                .insert_header("etag", "\"v1\"")
                .set_body_bytes(b"456789".to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;
    let mut s = client.open_download_if(&url, 4, Some("\"v1\"")).await.expect("open");
    assert!(s.resumed);
    assert_eq!(s.validator.as_deref(), Some("\"v1\""));
    assert_eq!(s.next_chunk().await.expect("chunk").as_deref(), Some(&b"456789"[..]));
}

#[tokio::test]
async fn partial_answer_at_the_wrong_offset_starts_over() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=4-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 0-9/10")
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&server)
        .await;
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(&server)
        .await;
    let (body, resumed, _) = read_all(&client, &url, 4).await;
    assert_eq!(body, b"0123456789");
    assert!(!resumed);
}

#[tokio::test]
async fn range_not_satisfiable_at_full_size_is_complete() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=10-"))
        .respond_with(ResponseTemplate::new(416).insert_header("content-range", "bytes */10"))
        .expect(1)
        .mount(&server)
        .await;
    let (body, resumed, remaining) = read_all(&client, &url, 10).await;
    assert!(body.is_empty());
    assert!(resumed, "the part file is already complete");
    assert_eq!(remaining, Some(0));
}

#[tokio::test]
async fn range_not_satisfiable_past_the_end_starts_over() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=12-"))
        .respond_with(ResponseTemplate::new(416).insert_header("content-range", "bytes */10"))
        .mount(&server)
        .await;
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
        .mount(&server)
        .await;
    let (body, resumed, _) = read_all(&client, &url, 12).await;
    assert_eq!(body, b"0123456789");
    assert!(!resumed);
}

#[tokio::test]
async fn partial_answer_of_a_changed_file_starts_over() {
    let (server, client) = signed_in().await;
    let url = client.download_url("m1", None, DownloadQuality::Original, None).expect("url");
    // A server that ignores If-Range and sends the new version's tail.
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=4-"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 4-9/10")
                .insert_header("etag", "\"v2\"")
                .set_body_bytes(b"ABCDEF".to_vec()),
        )
        .mount(&server)
        .await;
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"v2\"").set_body_bytes(b"0123ABCDEF".to_vec()))
        .mount(&server)
        .await;
    let mut s = client.open_download_if(&url, 4, Some("\"v1\"")).await.expect("open");
    assert!(!s.resumed, "must not append v2 bytes to a v1 part file");
    assert_eq!(s.validator.as_deref(), Some("\"v2\""));
    assert_eq!(s.next_chunk().await.expect("chunk").as_deref(), Some(&b"0123ABCDEF"[..]));
}
