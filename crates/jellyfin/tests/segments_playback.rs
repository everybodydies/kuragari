//! Media segments, ancestors and the streaming bitrate limit, against wiremock.

use jellyfin::{Client, DeviceInfo, ItemKind, PlayMethod, PlaybackOptions, SegmentKind, Session};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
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

#[tokio::test]
async fn media_segments_parsed_sorted_filtered() {
    let (server, client) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/MediaSegments/ep1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Items": [
                {"Id": "a", "ItemId": "ep1", "Type": "Outro", "StartTicks": 12_000_000_000i64, "EndTicks": 13_000_000_000i64},
                {"Id": "b", "ItemId": "ep1", "Type": "Intro", "StartTicks": 300_000_000, "EndTicks": 1_200_000_000},
                {"Id": "c", "ItemId": "ep1", "Type": "Recap", "StartTicks": 500, "EndTicks": 500},
                {"Id": "d", "ItemId": "ep1", "Type": "SomethingNew", "StartTicks": 0, "EndTicks": 100_000_000}
            ],
            "TotalRecordCount": 4, "StartIndex": 0
        })))
        .expect(1)
        .mount(&server)
        .await;
    let segs = client.media_segments("ep1").await.expect("segments");
    assert_eq!(segs.len(), 3, "zero-length segment dropped");
    assert_eq!(segs[0].kind, SegmentKind::Unknown);
    assert_eq!(segs[1].kind, SegmentKind::Intro);
    assert!((segs[1].start_secs - 30.0).abs() < 1e-9);
    assert!((segs[1].end_secs - 120.0).abs() < 1e-9);
    assert!(segs[1].contains(30.0) && !segs[1].contains(120.0));
    assert_eq!(segs[2].kind, SegmentKind::Outro);
}

#[tokio::test]
async fn media_segments_404_is_empty() {
    let (server, client) = signed_in().await;
    Mock::given(path("/MediaSegments/old"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    assert!(
        client
            .media_segments("old")
            .await
            .expect("404 ok")
            .is_empty()
    );
    Mock::given(path("/MediaSegments/broken"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    assert!(client.media_segments("broken").await.is_err());
}

#[tokio::test]
async fn ancestors_parsed() {
    let (server, client) = signed_in().await;
    Mock::given(method("GET"))
        .and(path("/Items/ep1/Ancestors"))
        .and(query_param("userId", "u1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"Id": "season", "Type": "Season"},
            {"Id": "series", "Type": "Series"},
            {"Id": "lib", "Name": "Shows", "Type": "CollectionFolder", "CollectionType": "tvshows"},
            {"Id": "root", "Type": "AggregateFolder"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let a = client.ancestors("ep1").await.expect("ancestors");
    assert_eq!(a.len(), 4);
    assert_eq!(a[1].kind, ItemKind::Series);
    assert_eq!(a[2].kind, ItemKind::CollectionFolder);
    assert_eq!(
        a[2].collection_type,
        Some(jellyfin::CollectionType::TvShows)
    );
}

fn direct_source() -> Value {
    json!({
        "PlaySessionId": "ps1",
        "MediaSources": [{"Id": "ms1", "SupportsDirectPlay": true, "SupportsDirectStream": true, "MediaStreams": []}]
    })
}

/// The JSON body of the single PlaybackInfo request the server received.
async fn sent_body(server: &MockServer) -> Value {
    let reqs = server.received_requests().await.expect("recording");
    let r = reqs
        .iter()
        .find(|r| r.url.path().ends_with("/PlaybackInfo"))
        .expect("PlaybackInfo request");
    serde_json::from_slice(&r.body).expect("json body")
}

#[tokio::test]
async fn no_bitrate_limit_keeps_old_profile() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(direct_source()))
        .mount(&server)
        .await;
    let p = client.playback_info("it1").await.expect("playback");
    assert_eq!(p.play_method, PlayMethod::DirectPlay);
    let body = sent_body(&server).await;
    assert_eq!(body["MaxStreamingBitrate"], json!(1_000_000_000u64));
    assert_eq!(
        body["DeviceProfile"]["MaxStreamingBitrate"],
        json!(1_000_000_000u64)
    );
    assert_eq!(body["DeviceProfile"]["TranscodingProfiles"], json!([]));
    assert_eq!(body["DeviceProfile"], jellyfin::mpv_device_profile());
}

#[tokio::test]
async fn bitrate_limit_sent_and_transcode_url_gets_api_key() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .and(body_partial_json(json!({
            "MaxStreamingBitrate": 8_000_000,
            "DeviceProfile": {
                "MaxStreamingBitrate": 8_000_000,
                "MaxStaticBitrate": 8_000_000,
                "TranscodingProfiles": [{
                    "Protocol": "hls", "Container": "ts", "Type": "Video", "Context": "Streaming",
                    "VideoCodec": "h264,hevc", "BreakOnNonKeyFrames": true
                }]
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps1",
            "MediaSources": [{
                "Id": "ms1", "SupportsDirectPlay": false, "SupportsDirectStream": false,
                "SupportsTranscoding": true,
                "TranscodingUrl": "/videos/it1/master.m3u8?MediaSourceId=ms1&VideoBitrate=8000000",
                "MediaStreams": []
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let opts = PlaybackOptions {
        max_streaming_bitrate: Some(8_000_000),
        ..Default::default()
    };
    let p = client
        .playback_info_with("it1", &opts)
        .await
        .expect("playback");
    assert_eq!(p.play_method, PlayMethod::Transcode);
    assert_eq!(
        p.stream_url,
        format!(
            "{}/videos/it1/master.m3u8?MediaSourceId=ms1&VideoBitrate=8000000&ApiKey=tok",
            server.uri()
        )
    );
    let profiles = &sent_body(&server).await["DeviceProfile"]["TranscodingProfiles"];
    assert_eq!(profiles.as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn transcode_url_with_api_key_untouched() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps1",
            "MediaSources": [{
                "Id": "ms1", "SupportsDirectPlay": false, "SupportsDirectStream": false,
                "TranscodingUrl": "/videos/it1/master.m3u8?MediaSourceId=ms1&ApiKey=tok",
                "MediaStreams": []
            }]
        })))
        .mount(&server)
        .await;
    let opts = PlaybackOptions {
        max_streaming_bitrate: Some(4_000_000),
        ..Default::default()
    };
    let p = client
        .playback_info_with("it1", &opts)
        .await
        .expect("playback");
    assert_eq!(
        p.stream_url,
        format!(
            "{}/videos/it1/master.m3u8?MediaSourceId=ms1&ApiKey=tok",
            server.uri()
        )
    );
}

#[tokio::test]
async fn forced_transcode_turns_direct_play_off_and_takes_the_transcode() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .and(body_partial_json(json!({
            "EnableDirectPlay": false,
            "EnableDirectStream": false,
            "EnableTranscoding": true,
            "DeviceProfile": { "DirectPlayProfiles": [] }
        })))
        // A server that still says the file could play directly: the
        // forced transcode must take the transcoding URL all the same.
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps1",
            "MediaSources": [{
                "Id": "ms1", "SupportsDirectPlay": true, "SupportsDirectStream": true,
                "SupportsTranscoding": true,
                "TranscodingUrl": "/videos/it1/master.m3u8?MediaSourceId=ms1",
                "MediaStreams": []
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let opts = PlaybackOptions { force_transcode: true, ..Default::default() };
    let p = client.playback_info_with("it1", &opts).await.expect("playback");
    assert_eq!(p.play_method, PlayMethod::Transcode);
    assert_eq!(p.stream_url, format!("{}/videos/it1/master.m3u8?MediaSourceId=ms1&ApiKey=tok", server.uri()));
    let profiles = &sent_body(&server).await["DeviceProfile"]["TranscodingProfiles"];
    assert_eq!(profiles.as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn forced_transcode_without_a_transcode_url_is_an_error() {
    let (server, client) = signed_in().await;
    Mock::given(method("POST"))
        .and(path("/Items/it1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(direct_source()))
        .mount(&server)
        .await;
    let opts = PlaybackOptions { force_transcode: true, ..Default::default() };
    let err = client.playback_info_with("it1", &opts).await.expect_err("no transcode offered");
    assert!(matches!(err, jellyfin::Error::Playback(_)), "{err:?}");
}
