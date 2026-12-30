//! The player's settings, and what they do to a playback.

use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::{answer, fresh, launch, posted, signed_in, with_film};
use crate::{
    Chapter, Kuragari, LibraryLanguages, PartKind, PartPlace, PlayerSettings, PlayerTrack, Segment, ShowSkipping, SkipMode,
    SoundChannels, StyledSubtitles, SubtitlePick, SubtitlesShown,
};

fn set(app: &Kuragari, change: impl FnOnce(&mut PlayerSettings)) {
    let mut settings = app.player_settings();
    change(&mut settings);
    app.set_player_settings(settings).expect("save");
}

fn chapter(start: f64, name: &str) -> Chapter {
    Chapter { start, name: name.into() }
}

fn track(id: i64, audio: bool, language: &str, file: Option<i32>) -> PlayerTrack {
    PlayerTrack { id, audio, language: Some(language.into()), title: None, forced: false, selected: false, file }
}

#[test]
fn settings_are_kept_and_new_ones_get_their_default() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    assert_eq!(app.player_settings(), PlayerSettings::default());
    set(&app, |s| (s.countdown, s.audio_sync_ms, s.skip_length) = (5, 99_999, 0));
    let again = launch(&store, &secrets).player_settings();
    assert_eq!((again.countdown, again.audio_sync_ms, again.skip_length), (5, 10_000, 1));
    // From a version that knew only one of them.
    store.set("player.settings", &json!({ "skip_intro": "automatic" })).expect("set");
    let old = app.player_settings();
    assert_eq!(old, PlayerSettings { skip_intro: SkipMode::Automatic, ..PlayerSettings::default() });
}

#[test]
fn a_speed_is_kept_only_while_the_setting_is_on() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let speed = || app.player_settings().speed_percent;
    set(&app, |s| s.speed_percent = 150);
    assert_eq!(speed(), 100);
    set(&app, |s| (s.keep_speed, s.speed_percent) = (true, 150));
    assert_eq!(speed(), 150);
    set(&app, |s| s.keep_speed = false);
    set(&app, |s| s.keep_speed = true);
    assert_eq!(speed(), 100, "not one from long ago");
}

#[test]
fn settings_become_mpv_options() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let has = |name: &str, value: &str| assert_eq!(app.player_options().get(name).map(String::as_str), Some(value), "{name}");
    has("slang", "en,eng");
    has("alang", "");
    has("sid", "auto");
    has("subs-with-matching-audio", "yes");
    set(&app, |s| {
        s.audio_languages = vec!["ja".into(), "de".into()];
        s.subtitles_shown = SubtitlesShown::Never;
        s.audio_sync_ms = -250;
    });
    has("alang", "ja,jpn,de,deu,ger");
    has("sid", "no");
    has("audio-delay", "-0.25");
}

#[test]
fn sound_is_mixed_down_only_when_asked_for() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let option = |name: &str| app.player_options().get(name).cloned();
    assert_eq!((option("audio-channels"), option("audio-normalize-downmix")), (None, Some("no".into())));
    set(&app, |s| (s.channels, s.normalize_downmix) = (SoundChannels::Stereo, true));
    assert_eq!((option("audio-channels").as_deref(), option("audio-normalize-downmix").as_deref()), (Some("stereo"), Some("yes")));
    set(&app, |s| (s.channels, s.normalize_downmix) = (SoundChannels::Surround, false));
    assert_eq!((option("audio-channels").as_deref(), option("audio-normalize-downmix").as_deref()), (Some("5.1,stereo"), Some("no")));
}

#[test]
fn subtitles_take_every_style_the_desktop_has() {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    set(&app, |s| {
        (s.subtitle_italic, s.subtitle_border_color, s.subtitles_with_style) = (true, 2, StyledSubtitles::Strip);
    });
    let options = app.player_options();
    assert_eq!((options["sub-italic"].as_str(), options["sub-border-color"].as_str()), ("yes", "#FFFFFF"));
    assert_eq!(options["sub-ass-override"], "strip");
}

#[tokio::test]
async fn chapter_names_fill_in_what_the_server_has_not_marked() {
    let (_server, app) = with_film().await;
    let marks = async |app: &Kuragari| {
        let playback = app.play("film".into(), true).await.expect("play");
        playback.marks(vec![chapter(0.0, "Intro"), chapter(90.0, "One"), chapter(8_650.0, "Credits")], 0.0).await
    };
    let labels = |m: &crate::Marks| m.segments.iter().map(|s| (s.label.clone(), s.start, s.automatic)).collect::<Vec<_>>();
    let found = marks(&app).await;
    assert_eq!(found.chapters.len(), 3);
    // The server's credits count, not the chapter's.
    assert_eq!(
        labels(&found),
        [
            ("Skip intro".into(), 0.0, false),
            ("Skip credits".into(), 4_000.0, false),
            ("Skip preview".into(), 8_600.0, false),
            ("Skip credits".into(), 8_700.0, false),
        ]
    );
    set(&app, |s| {
        s.skip_by_chapters = false;
        s.show_chapters = false;
        s.skip_credits = SkipMode::Never;
        s.skip_preview = SkipMode::Automatic;
    });
    let found = marks(&app).await;
    assert!(found.chapters.is_empty());
    assert_eq!(labels(&found), [("Skip preview".into(), 8_600.0, true)]);
}

/// The credits still say when a film was watched if nothing offers to skip
/// them.
#[tokio::test]
async fn credits_that_are_never_skipped_still_count_as_watched() {
    let (_server, app) = with_film().await;
    set(&app, |s| s.skip_credits = SkipMode::Never);
    let playback = app.play("film".into(), true).await.expect("play");
    playback.clone().marks(Vec::new(), 0.0).await;
    playback.clone().report(0.0, 9_000.0, false, None, None);
    assert_eq!(playback.stop(8_710.0, 9_000.0).await, Ok(true));
}

#[tokio::test]
async fn it_plays_until_it_is_stopped_or_dropped() {
    let (_server, app) = with_film().await;
    assert!(!app.inner.plays());
    let playback = app.play("film".into(), true).await.expect("play");
    assert!(app.inner.plays());
    playback.clone().report(0.0, 9_000.0, false, None, None);
    playback.stop(10.0, 9_000.0).await.expect("stop");
    assert!(!app.inner.plays());
    let playback = app.play("film".into(), true).await.expect("play");
    assert!(app.inner.plays());
    drop(playback);
    assert!(!app.inner.plays(), "closed before it started");
}

/// An episode of "show" with a subtitle file beside it and one taken out of
/// the video.
async fn with_episode() -> (wiremock::MockServer, std::sync::Arc<Kuragari>) {
    let (server, app) = signed_in().await;
    Mock::given(method("GET"))
        .and(path_regex("/Items/one$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Id": "one", "Name": "One", "Type": "Episode", "SeriesId": "show", "SeriesName": "Severance", "RunTimeTicks": 14_000_000_000i64
        })))
        .mount(&server)
        .await;
    answer(&server, "POST", "/Items/one/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{
            "Id": "one", "SupportsDirectPlay": true, "SupportsDirectStream": true, "Container": "mkv", "MediaStreams": [
                { "Index": 0, "Type": "Subtitle", "IsExternal": true, "IsForced": true, "Language": "eng", "Codec": "srt",
                  "DeliveryMethod": "External", "DeliveryUrl": "/Videos/one/0.srt", "IsTextSubtitleStream": true },
                { "Index": 1, "Type": "Video" }
            ]
        }]
    }))
    .await;
    answer(&server, "GET", "/MediaSegments/one", json!({ "Items": [
        { "Type": "Intro", "StartTicks": 0, "EndTicks": 900_000_000i64 }
    ] }))
    .await;
    (server, app)
}

#[tokio::test]
async fn a_shows_own_choice_goes_before_the_settings() {
    let (_server, app) = with_episode().await;
    let own = ShowSkipping { intro: Some(SkipMode::Automatic), recap: None, credits: None, preview: None };
    app.set_show_skipping("show".into(), own).expect("save");
    assert_eq!(app.show_skipping("show".into()), own);
    let playback = app.play("one".into(), true).await.expect("play");
    assert!(playback.clone().marks(Vec::new(), 0.0).await.segments[0].automatic);
    app.set_show_skipping("show".into(), ShowSkipping { intro: Some(SkipMode::Never), ..own }).expect("save");
    assert!(playback.clone().marks(Vec::new(), 0.0).await.segments.is_empty());
    set(&app, |s| s.skip_intro = SkipMode::Automatic);
    assert!(playback.clone().marks(Vec::new(), 0.0).await.segments.is_empty(), "the show's own choice");
    app.set_show_skipping("show".into(), app.show_skipping("none".into())).expect("save");
    assert!(playback.marks(Vec::new(), 0.0).await.segments[0].automatic);
}

#[tokio::test]
async fn tracks_are_kept_for_the_show() {
    let (_server, app) = with_episode().await;
    let play = async || app.play("one".into(), true).await.expect("play");
    let tracks = [track(1, true, "eng", None), track(2, true, "jpn", None), track(1, false, "eng", None), track(2, false, "eng", Some(0))].to_vec();
    let playback = play().await;
    assert_eq!((playback.audio_pick(tracks.clone()), playback.subtitle_pick(tracks.clone())), (None, SubtitlePick::Keep));
    let languages = async || play().await.options().get("alang").cloned();
    assert_eq!(languages().await, None);
    playback.keep_track(tracks.clone(), true, Some(2));
    assert_eq!(playback.subtitle_pick(tracks.clone()), SubtitlePick::Keep, "only the audio was picked");
    // The player opens the next one with it, and with the subtitles for it.
    assert_eq!(languages().await.as_deref(), Some("ja,jpn"));
    // The file with the signs, which only the server says it is.
    playback.keep_track(tracks.clone(), false, Some(2));
    let next = play().await;
    // Its audio is written "ja" and comes first this time.
    let other = [track(1, true, "ja", None), track(2, true, "en", None), track(1, false, "en", None), track(3, false, "en", Some(0))].to_vec();
    assert_eq!((next.audio_pick(other.clone()), next.subtitle_pick(other.clone())), (Some(1), SubtitlePick::Track { id: 3 }));
    next.keep_track(other.clone(), false, None);
    assert_eq!(play().await.subtitle_pick(other.clone()), SubtitlePick::Off);
    // Without the setting they are neither used nor changed.
    set(&app, |s| s.remember_tracks = false);
    assert_eq!(languages().await, None);
    let last = play().await;
    last.keep_track(other.clone(), true, Some(2));
    assert_eq!((last.audio_pick(other.clone()), last.subtitle_pick(other.clone())), (None, SubtitlePick::Keep));
    set(&app, |s| s.remember_tracks = true);
    assert_eq!(play().await.audio_pick(other), Some(1));
}

#[tokio::test]
async fn subtitles_follow_the_audio_until_some_are_picked() {
    let (_server, app) = with_episode().await;
    set(&app, |s| (s.subtitle_languages, s.subtitles_shown) = (vec!["en".into()], SubtitlesShown::OtherLanguage));
    let play = async || app.play("one".into(), true).await.expect("play");
    let tracks = [track(1, true, "eng", None), track(2, true, "jpn", None), track(1, false, "ger", None), track(2, false, "eng", None)].to_vec();
    let playback = play().await;
    assert!(playback.subtitles_follow(tracks.clone()));
    assert_eq!(playback.subtitles_for(tracks.clone(), 2), SubtitlePick::Track { id: 2 });
    assert_eq!(playback.subtitles_for(tracks.clone(), 1), SubtitlePick::Off, "understood");
    playback.keep_track(tracks.clone(), true, Some(2));
    assert!(playback.subtitles_follow(tracks.clone()), "only the audio was picked");
    playback.keep_track(tracks.clone(), false, None);
    assert!(!play().await.subtitles_follow(tracks.clone()), "turned off for the show");
    set(&app, |s| s.remember_tracks = false);
    assert!(play().await.subtitles_follow(tracks.clone()));
    set(&app, |s| s.subtitles_shown = SubtitlesShown::Always);
    assert!(!play().await.subtitles_follow(tracks));
}

#[tokio::test]
async fn the_server_hears_how_much_it_may_send() {
    let (server, app) = signed_in().await;
    Mock::given(method("GET"))
        .and(path_regex("/Items/film$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "film", "Name": "Dune", "Type": "Movie" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/Items/film/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "PlaySessionId": "ps", "MediaSources": [{ "Id": "src", "SupportsDirectPlay": true, "SupportsDirectStream": true, "Container": "mkv", "MediaStreams": [] }]
        })))
        .mount(&server)
        .await;
    set(&app, |s| (s.max_mbit, s.max_mbit_cellular) = (20, 4));
    app.play("film".into(), true).await.expect("play");
    set(&app, |s| s.max_mbit = 0);
    app.play("film".into(), true).await.expect("play");
    let asked: Vec<Option<i64>> =
        posted(&server, "/Items/film/PlaybackInfo").await.iter().map(|b: &Value| b["MaxStreamingBitrate"].as_i64()).collect();
    assert_eq!(asked[0], Some(20_000_000));
    assert_ne!(asked[1], Some(20_000_000));
}

/// A converted video has lost the subtitles inside it. One sent as it is
/// still has them, and would list each twice.
#[tokio::test]
async fn subtitles_inside_come_as_files_only_when_the_server_converts() {
    let (server, app) = signed_in().await;
    set(&app, |s| (s.max_mbit, s.max_mbit_cellular) = (4, 4));
    for (id, direct) in [("small", true), ("large", false)] {
        answer(&server, "GET", &format!("/Items/{id}"), json!({ "Id": id, "Name": "Dune", "Type": "Movie" })).await;
        answer(&server, "POST", &format!("/Items/{id}/PlaybackInfo"), json!({
            "PlaySessionId": "ps", "MediaSources": [{
                "Id": "src", "SupportsDirectPlay": direct, "SupportsDirectStream": direct, "Container": "mkv",
                "SupportsTranscoding": true, "TranscodingUrl": if direct { Value::Null } else { json!("/videos/large/master.m3u8") },
                "MediaStreams": [
                    { "Index": 2, "Type": "Subtitle", "Codec": "subrip", "Language": "eng", "DeliveryUrl": "/Videos/x/Subtitles/2/0/Stream.srt" },
                    { "Index": 3, "Type": "Subtitle", "Codec": "subrip", "IsExternal": true, "DeliveryUrl": "/Videos/x/Subtitles/3/0/Stream.srt" }
                ]
            }]
        }))
        .await;
    }
    let files = async |id: &str| {
        let source = app.play(id.into(), true).await.expect("play").source();
        source.subtitles.iter().map(|s| s.index).collect::<Vec<_>>()
    };
    assert_eq!(files("small").await, [3]);
    assert_eq!(files("large").await, [2, 3]);
}

#[tokio::test]
async fn a_video_that_does_not_play_can_be_converted_once() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Dune", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64 })).await;
    let source = |direct: bool| {
        json!({ "PlaySessionId": "ps", "MediaSources": [{
            "Id": "src", "Container": "mkv", "SupportsDirectPlay": direct, "SupportsDirectStream": direct, "SupportsTranscoding": true,
            "TranscodingUrl": if direct { Value::Null } else { json!("/videos/film/master.m3u8") }, "MediaStreams": [
                { "Index": 2, "Type": "Subtitle", "Codec": "subrip", "DeliveryUrl": "/Videos/x/Subtitles/2/0/Stream.srt" }
            ]
        }] })
    };
    let info = |direct: bool| {
        Mock::given(method("POST"))
            .and(path("/Items/film/PlaybackInfo"))
            .and(body_partial_json(json!({ "EnableDirectPlay": direct })))
            .respond_with(ResponseTemplate::new(200).set_body_json(source(direct)))
    };
    info(true).mount(&server).await;
    info(false).mount(&server).await;
    let playback = app.play("film".into(), true).await.expect("play");
    assert!(playback.can_be_converted());
    let converted = app.play_converted("film".into(), Some(90.0)).await.expect("play");
    assert!(!converted.can_be_converted(), "it was already");
    let source = converted.source();
    assert!(source.url.contains("master.m3u8"));
    assert_eq!((source.start_at, source.subtitles.len()), (90.0, 1), "its subtitles come as files");
}

#[tokio::test]
async fn a_converted_video_comes_in_the_right_language() {
    let (server, app) = signed_in().await;
    set(&app, |s| {
        (s.max_mbit, s.max_mbit_cellular) = (4, 4);
        s.audio_languages = vec!["ja".into()];
    });
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Dune", "Type": "Movie" })).await;
    answer(&server, "POST", "/Items/film/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{
            "Id": "src", "SupportsDirectPlay": false, "SupportsDirectStream": false, "Container": "mkv", "DefaultAudioStreamIndex": 1,
            "SupportsTranscoding": true, "TranscodingUrl": "/videos/film/master.m3u8", "MediaStreams": [
                { "Index": 1, "Type": "Audio", "Language": "eng" }, { "Index": 2, "Type": "Audio", "Language": "jpn" }
            ]
        }]
    }))
    .await;
    app.play("film".into(), true).await.expect("play");
    set(&app, |s| s.audio_languages = vec!["en".into()]);
    app.play("film".into(), true).await.expect("play");
    let asked: Vec<Option<i64>> =
        posted(&server, "/Items/film/PlaybackInfo").await.iter().map(|b: &Value| b["AudioStreamIndex"].as_i64()).collect();
    // English is the video's own.
    assert_eq!(asked, [None, Some(2), None]);
}

#[tokio::test]
async fn another_audio_track_of_a_converted_video_is_asked_for() {
    let (server, app) = signed_in().await;
    set(&app, |s| s.remember_tracks = false);
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Dune", "Type": "Movie" })).await;
    answer(&server, "POST", "/Items/film/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{
            "Id": "src", "SupportsDirectPlay": false, "SupportsDirectStream": false, "Container": "mkv", "DefaultAudioStreamIndex": 1,
            "SupportsTranscoding": true, "TranscodingUrl": "/videos/film/master.m3u8", "MediaStreams": [
                { "Index": 1, "Type": "Audio", "Language": "eng" }, { "Index": 2, "Type": "Audio", "Language": "eng" }
            ]
        }]
    }))
    .await;
    answer(&server, "POST", "/Sessions/Playing/Stopped", json!(null)).await;
    let playback = app.play("film".into(), true).await.expect("play");
    assert_eq!(playback.source().converted_audio, Some(1));
    // It starts right at the spot, not a few seconds later.
    assert_eq!(playback.options().get("hr-seek-demuxer-offset").map(String::as_str), Some("6"));
    playback.clone().report(95.0, 100.0, false, None, None);
    let other = playback.clone().with_audio(2).await.expect("the other track");
    assert_eq!(other.source().item_id, "film");
    assert!(app.inner.plays(), "it may still be called off");
    other.takes_over();
    // It goes on, so it isn't over, however far in it is.
    playback.leave(95.0, 100.0).await.expect("leave");
    let ends: Vec<Value> = posted(&server, "/Sessions/Playing/Stopped").await;
    assert_eq!(ends.len(), 1);
    assert!(ends[0]["PositionTicks"].as_i64() < Some(1_000_000_000), "not the whole length: {ends:?}");
    // Only this once, as picks aren't remembered.
    app.play("film".into(), true).await.expect("play");
    let asked: Vec<Option<i64>> =
        posted(&server, "/Items/film/PlaybackInfo").await.iter().map(|b: &Value| b["AudioStreamIndex"].as_i64()).collect();
    assert_eq!(asked, [None, Some(2), None]);
}

#[tokio::test]
async fn it_says_when_it_could_not_ask_what_follows() {
    let (server, app) = signed_in().await;
    let episode = json!({ "Id": "one", "Name": "One", "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": 1, "IndexNumber": 1 });
    answer(&server, "GET", "/Items/one", episode.clone()).await;
    answer(&server, "POST", "/Items/one/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{ "Id": "src", "SupportsDirectPlay": true, "Container": "mkv", "MediaStreams": [] }]
    }))
    .await;
    let playback = app.play("one".into(), true).await.expect("play");
    assert!(playback.clone().neighbours().await.following.is_none(), "the server has no answer");
    answer(&server, "GET", "/Shows/show/Episodes", json!({ "Items": [episode] })).await;
    assert!(playback.neighbours().await.following.expect("the last one").is_empty());
}

#[tokio::test]
async fn chapter_names_work_when_only_the_player_knows_the_length() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Dune", "Type": "Movie" })).await;
    answer(&server, "POST", "/Items/film/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{ "Id": "src", "SupportsDirectPlay": true, "Container": "mkv", "MediaStreams": [] }]
    }))
    .await;
    answer(&server, "GET", "/MediaSegments/film", json!({ "Items": [] })).await;
    let playback = app.play("film".into(), true).await.expect("play");
    let found = playback.marks(vec![chapter(0.0, "Opening"), chapter(90.0, "One"), chapter(1_300.0, "Credits")], 1_400.0).await;
    let parts: Vec<_> = found.segments.iter().map(|s| (s.kind, s.start)).collect();
    assert_eq!(parts, [(PartKind::Intro, 0.0), (PartKind::Credits, 1_300.0)]);
}

#[tokio::test]
async fn a_part_marked_before_the_server_answers_counts_from_the_end() {
    let (_server, app) = with_episode().await;
    let playback = app.play("one".into(), true).await.expect("play");
    playback.mark_part(PartKind::Credits, 1_320.0, 1_400.0, false).expect("mark");
    assert_eq!(app.set_parts("show".into())[0].detail, "The last 1:20");
}

/// Its chapters: 0:00 "Prologue", 1:30 "One", in 23:20.
async fn with_chapters() -> (wiremock::MockServer, std::sync::Arc<Kuragari>, std::sync::Arc<crate::Playback>) {
    let (server, app) = with_episode().await;
    let playback = app.play("one".into(), true).await.expect("play");
    playback.clone().marks(vec![chapter(0.0, "Prologue"), chapter(90.0, "One")], 0.0).await;
    (server, app, playback)
}

fn spans(segments: &[Segment]) -> Vec<(PartKind, f64, f64, bool)> {
    segments.iter().map(|s| (s.kind, s.start, s.end, s.automatic)).collect()
}

#[tokio::test]
async fn a_part_can_be_set_for_the_season() {
    let (_server, app, playback) = with_chapters().await;
    let parts = playback.parts().expect("an episode");
    assert_eq!((parts.scope.as_str(), parts.summary.as_str()), ("this series", "1 of 4 found"));
    assert_eq!(parts.parts[1].note, "Found: 0:00 to 1:30");

    // Setting one that Settings leave alone gives it a button.
    set(&app, |s| (s.skip_recap, s.skip_intro) = (SkipMode::Never, SkipMode::Never));
    let now = playback.use_chapter(PartKind::Recap, 0).expect("set");
    assert_eq!(spans(&now), [(PartKind::Recap, 0.0, 90.0, false)]);
    let page = playback.part(PartKind::Recap);
    assert_eq!((page.place, page.mode, page.chapters.len()), (PartPlace::Chapter { index: 0 }, Some(SkipMode::Button), 2));
    let now = playback.set_part_mode(PartKind::Recap, Some(SkipMode::Automatic)).expect("set");
    assert!(now[0].automatic && !now[0].timed);
    assert!(playback.use_chapter(PartKind::Recap, 9).is_err());

    // The next time it plays it is still there, and the show's page has it.
    let again = app.play("one".into(), true).await.expect("play");
    let found = again.marks(vec![chapter(5.0, "Start"), chapter(20.0, "Prologue"), chapter(95.0, "One")], 0.0).await;
    assert_eq!(spans(&found.segments), [(PartKind::Recap, 20.0, 95.0, true)]);
    let set = app.set_parts("show".into());
    assert_eq!(set.len(), 1);
    let removed = app.remove_part("show".into(), set[0].season, set[0].kind).expect("remove").expect("was set");
    assert!(app.set_parts("show".into()).is_empty());
    removed.undo().expect("undo");
    assert_eq!(app.set_parts("show".into()), set);
    assert!(playback.find_part(PartKind::Recap).expect("find").is_empty());
}

#[tokio::test]
async fn a_part_that_moves_gets_a_button_and_is_never_skipped_by_itself() {
    let (_server, app, playback) = with_chapters().await;
    set(&app, |s| s.skip_recap = SkipMode::Automatic);
    assert!(playback.mark_part(PartKind::Recap, 100.0, 101.0, false).is_err(), "too short");
    let marked = playback.mark_part(PartKind::Recap, 100.0, 160.0, false).expect("mark");
    assert!(marked.iter().any(|s| s.kind == PartKind::Recap && s.automatic && s.timed));
    assert_eq!(playback.part_times(PartKind::Recap), "1:40 to 2:40");
    assert_eq!(playback.part_ahead(30.0), None);

    // Closing the question where it is holds for the next video too, until the
    // part is marked again.
    let asks = |now: Vec<Segment>| now.iter().find(|s| s.kind == PartKind::Recap).map(|s| (s.automatic, s.timed));
    playback.close_question(PartKind::Recap).expect("close");
    assert_eq!(asks(playback.skipped_parts()), Some((true, false)));
    let next = app.play("one".into(), true).await.expect("play");
    assert_eq!(asks(next.marks(Vec::new(), 1_400.0).await.segments), Some((true, false)));
    assert_eq!(asks(playback.mark_part(PartKind::Recap, 100.0, 160.0, false).expect("mark")), Some((true, true)));

    let moving = playback.part_moves(PartKind::Recap).expect("moves");
    assert!(moving.iter().all(|s| s.kind != PartKind::Recap));
    assert_eq!(playback.part_ahead(30.0).as_deref(), Some("Skip recap · 1:00 ahead"));
    assert_eq!(playback.part_ahead(1_000.0), None, "it is in the first half");
    let jump = playback.jump_ahead(40.0).expect("there");
    assert_eq!((jump.start, jump.end, jump.timed), (40.0, 100.0, false));
    assert_eq!(playback.part_ahead(100.0), None, "once");
    playback.went_back(39.0);
    assert!(playback.part_ahead(100.0).is_some());
}

#[tokio::test]
async fn the_first_and_last_chapter_can_be_a_part() {
    let (_server, _app, playback) = with_chapters().await;
    let edges = |kind| playback.part(kind).edges.into_iter().map(|e| (e.last, e.times)).collect::<Vec<_>>();
    assert_eq!(edges(PartKind::Recap), [(false, "0:00 to 1:30".to_owned())]);
    // "One" is most of the episode.
    assert_eq!(edges(PartKind::Credits), [(true, "Not in this episode".to_owned())]);
    let now = playback.use_edge(PartKind::Recap, false).expect("set");
    assert!(now.iter().any(|s| (s.kind, s.start, s.end, s.timed) == (PartKind::Recap, 0.0, 90.0, false)));
    assert_eq!(playback.part(PartKind::Recap).place, PartPlace::FirstChapter);
}

#[tokio::test]
async fn a_part_of_ones_own_is_added_named_and_removed() {
    let (_server, app, playback) = with_chapters().await;
    set(&app, |s| s.skip_intro = SkipMode::Never);
    let new = playback.parts().expect("an episode").next.expect("room");
    let page = playback.part(new);
    assert_eq!((page.title.as_str(), page.place, page.mode), ("New part", PartPlace::Nowhere, None));
    // Not there before it has a place.
    playback.rename_part(new, "Sponsor".into()).expect("nothing to do");
    assert_eq!(playback.parts().expect("an episode").parts.len(), 4);

    let now = playback.mark_part(new, 600.0, 660.0, false).expect("mark");
    assert_eq!(spans(&now), [(new, 600.0, 660.0, false)]);
    assert_eq!((now[0].label.as_str(), now[0].timed), ("Skip extra part", true));
    let now = playback.rename_part(new, "Sponsor".into()).expect("rename");
    assert_eq!((now[0].label.as_str(), now[0].name.as_str()), ("Skip Sponsor", "Sponsor"));
    assert!(playback.set_part_mode(new, Some(SkipMode::Automatic)).expect("set")[0].automatic);
    assert!(playback.set_part_mode(new, None).is_err(), "Settings say nothing about it");
    let parts = playback.parts().expect("an episode");
    assert_eq!((parts.parts.len(), parts.summary.as_str(), parts.next == Some(new)), (5, "1 set by you", false));

    let set = app.set_parts("show".into());
    assert_eq!(set[0].title, "Sponsor, No season");
    let removed = app.remove_part("show".into(), set[0].season, set[0].kind).expect("remove").expect("was set");
    assert_eq!(removed.message(), "Sponsor removed for this series");
    assert!(app.set_parts("show".into()).is_empty());
    removed.undo().expect("undo");
    // As it was, but its number stays free for one that is being added.
    let back = app.set_parts("show".into());
    assert_eq!(back, [crate::SetPart { kind: back[0].kind, ..set[0].clone() }]);
    assert_eq!(playback.parts().expect("an episode").next, Some(new));

    // The same while it plays.
    let kind = back[0].kind;
    let removed = playback.remove_part(kind).expect("remove").expect("was set");
    assert!(playback.skipped_parts().is_empty());
    removed.undo().expect("undo");
    assert_eq!(spans(&playback.skipped_parts()), [(kind, 600.0, 660.0, true)]);
}

#[tokio::test]
async fn a_film_has_no_parts_to_set() {
    let (_server, app) = with_film().await;
    let playback = app.play("film".into(), true).await.expect("play");
    playback.clone().marks(Vec::new(), 0.0).await;
    assert_eq!(playback.parts(), None);
    assert!(playback.use_chapter(PartKind::Intro, 0).is_err());
}

#[tokio::test]
async fn what_counts_as_watched_is_a_setting() {
    let (_server, app) = with_film().await;
    set(&app, |s| (s.watched_percent, s.watched_at_credits) = (100, true));
    let playback = app.play("film".into(), true).await.expect("play");
    playback.clone().marks(Vec::new(), 0.0).await;
    playback.clone().report(0.0, 9_000.0, false, None, None);
    assert_eq!(playback.stop(8_710.0, 9_000.0).await, Ok(false), "in the credits");
    set(&app, |s| (s.watched_percent, s.watched_at_credits) = (60, false));
    let playback = app.play("film".into(), true).await.expect("play");
    playback.clone().report(0.0, 9_000.0, false, None, None);
    assert_eq!(playback.stop(5_500.0, 9_000.0).await, Ok(true));
}

#[tokio::test]
async fn a_library_has_languages_of_its_own() {
    let (server, app) = with_episode().await;
    answer(&server, "GET", "/Items/one/Ancestors", json!([{ "Id": "anime", "Name": "Anime", "Type": "CollectionFolder", "CollectionType": "tvshows" }]))
        .await;
    answer(&server, "GET", "/UserViews", json!({ "Items": [{ "Id": "anime", "Name": "Anime", "Type": "CollectionFolder", "CollectionType": "tvshows" }] }))
        .await;
    let own = LibraryLanguages { audio: Some(vec!["ja".into()]), ..LibraryLanguages::default() };
    set(&app, |s| {
        s.library_languages.insert("anime".into(), own.clone());
        s.library_languages.insert("films".into(), LibraryLanguages::default());
    });
    assert_eq!(app.player_settings().library_languages.len(), 1, "one that says nothing isn't kept");
    let options = app.play("one".into(), true).await.expect("play").options();
    assert_eq!(options.get("alang").map(String::as_str), Some("ja,jpn"));
    assert_eq!(options.get("slang").map(String::as_str), Some("en,eng"), "as everywhere");
    set(&app, |s| s.library_languages.clear());
    assert!(app.play("one".into(), true).await.expect("play").options().is_empty());
}

/// The film "4k", whose other file is "hd", stopped halfway through.
async fn with_versions() -> (wiremock::MockServer, std::sync::Arc<Kuragari>) {
    let (server, app) = signed_in().await;
    let file = |id: &str, width: u32| {
        json!({ "Id": id, "Name": id.to_uppercase(), "RunTimeTicks": 72_000_000_000i64, "SupportsDirectPlay": true, "Container": "mkv",
                "MediaStreams": [{ "Index": 0, "Type": "Video", "Width": width, "Height": width / 16 * 9 }] })
    };
    for (id, at) in [("4k", 0), ("hd", 36_000_000_000i64)] {
        let user = json!({ "PlaybackPositionTicks": at, "ItemId": id });
        let sizes = json!({ "320": { "Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": 720, "Interval": 10_000 } });
        answer(&server, "GET", &format!("/Items/{id}"), json!({
            "Id": id, "Name": "Dune", "Type": "Movie", "RunTimeTicks": 72_000_000_000i64, "UserData": user,
            "MediaSources": [file("4k", 3840), file("hd", 1920)], "Trickplay": { id: sizes }
        }))
        .await;
    }
    answer(&server, "GET", "/Items", json!({ "Items": [{ "Id": "4k", "Name": "Dune", "Type": "Movie" }], "TotalRecordCount": 1 })).await;
    Mock::given(method("POST"))
        .and(path("/Items/4k/PlaybackInfo"))
        .respond_with(move |r: &wiremock::Request| {
            let asked: Value = r.body_json().unwrap_or_default();
            let id = asked["MediaSourceId"].as_str().unwrap_or("4k").to_owned();
            ResponseTemplate::new(200).set_body_json(json!({ "PlaySessionId": "ps", "MediaSources": [file(&id, 1920)] }))
        })
        .mount(&server)
        .await;
    (server, app)
}

#[tokio::test]
async fn the_picked_version_plays_from_where_the_title_was_left() {
    let (server, app) = with_versions().await;
    let versions = app.details("4k".into()).await.expect("details").versions.expect("versions");
    assert_eq!(versions.files.iter().map(|f| (f.name.as_str(), f.detail.as_str())).collect::<Vec<_>>(), [("4K", ""), ("HD", "1080p")]);
    assert_eq!((versions.of.as_str(), versions.episode.as_str(), versions.chosen), ("4k", "", 0));

    app.pick_version("4k".into(), "hd".into()).await.expect("pick");
    assert_eq!(app.details("4k".into()).await.expect("details").versions.expect("versions").chosen, 1);
    app.play("4k".into(), false).await.expect("play");
    // Continue Watching lists it as the version that was watched.
    let playback = app.play("hd".into(), false).await.expect("play");
    assert!((3_590.0..=3_600.0).contains(&playback.source().start_at), "{}", playback.source().start_at);
    // Everyone in a group sees the same one.
    app.play_at("4k".into(), 60.0, true).await.expect("play");
    let asked: Vec<_> = posted(&server, "/Items/4k/PlaybackInfo").await.iter().map(|b| b["MediaSourceId"].clone()).collect();
    assert_eq!(asked, ["hd", "hd", "4k"]);
}

#[tokio::test]
async fn the_timeline_gets_the_pictures_of_the_file_that_plays() {
    let (server, app) = with_versions().await;
    app.pick_version("4k".into(), "hd".into()).await.expect("pick");
    let playback = app.play("4k".into(), true).await.expect("play");
    let frame = playback.preview_frame(1_125.0).expect("a frame");
    assert_eq!((frame.image, frame.x, frame.y, frame.width, frame.height), (1, 640, 180, 320, 180));
    assert_eq!(playback.clone().preview_image(1).await, None, "the server has no such image");
    Mock::given(method("GET"))
        .and(path("/Videos/4k/Trickplay/320/1.jpg"))
        .and(wiremock::matchers::query_param("mediaSourceId", "hd"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3]))
        .mount(&server)
        .await;
    assert_eq!(playback.preview_image(1).await, Some(vec![1, 2, 3]));
}

#[test]
fn only_picture_subtitles_are_hidden_for_a_seek() {
    assert!(crate::player::hides_for_seek("hdmv_pgs_subtitle".into()));
    assert!(!crate::player::hides_for_seek("subrip".into()));
}

#[tokio::test]
async fn after_a_special_it_goes_on_with_what_is_not_watched() {
    let (server, app) = signed_in().await;
    let episode = |id: &str, season: i32, n: i32, played: bool| {
        json!({
            "Id": id, "Name": id, "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": season, "IndexNumber": n,
            "UserData": { "Played": played, "PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false },
        })
    };
    answer(&server, "GET", "/Items/special", episode("special", 0, 1, false)).await;
    answer(&server, "POST", "/Items/special/PlaybackInfo", json!({
        "PlaySessionId": "ps", "MediaSources": [{ "Id": "src", "SupportsDirectPlay": true, "Container": "mkv", "MediaStreams": [] }]
    }))
    .await;
    let all = [episode("special", 0, 1, false), episode("one", 1, 1, true), episode("two", 1, 2, false), episode("three", 1, 3, false)];
    answer(&server, "GET", "/Shows/show/Episodes", json!({ "Items": all })).await;
    let around = app.play("special".into(), true).await.expect("play").neighbours().await;
    assert_eq!(around.following.expect("the server answers").into_iter().map(|e| e.id).collect::<Vec<_>>(), ["two", "three"]);
}
