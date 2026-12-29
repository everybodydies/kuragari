//! What a title's page says beside its name: files, dates, when it ends.

use serde_json::json;

use super::{answer, signed_in};
use crate::{AiringEpisode, Fact, countdown, facts_with};

fn streams() -> serde_json::Value {
    json!([
        { "Type": "Video", "Index": 0, "Width": 3840, "Height": 1600, "Codec": "hevc", "VideoRange": "HDR", "VideoRangeType": "HDR10" },
        { "Type": "Audio", "Index": 1, "Codec": "eac3", "Channels": 6, "Language": "eng", "IsDefault": true },
        { "Type": "Subtitle", "Index": 2, "Language": "eng" },
        { "Type": "Subtitle", "Index": 3, "Language": "ger" },
        { "Type": "Subtitle", "Index": 4, "Language": "fre" },
        { "Type": "Subtitle", "Index": 5, "Language": "jpn" }
    ])
}

#[tokio::test]
async fn a_film_names_its_file_and_what_is_left() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/m1", json!({
        "Id": "m1", "Name": "Dune", "Type": "Movie", "RunTimeTicks": 60_000_000_000_i64, "Tags": ["desert", "based on novel or book"],
        "PremiereDate": "2021-09-15T00:00:00Z",
        "UserData": { "PlaybackPositionTicks": 20_000_000_000_i64 },
        "MediaSources": [{ "Id": "m1", "Container": "mkv", "Size": 24_300_000_000_i64, "MediaStreams": streams() }]
    })).await;
    let film = app.details("m1".into()).await.expect("details");
    assert_eq!(film.badges, ["4K", "HDR10", "5.1"]);
    assert_eq!((film.seconds_left, film.next_episode), (Some(4000.0), None));
    let fact = |label: &str| film.facts.iter().find(|f| f.label == label).expect("fact");
    assert_eq!(fact("Released").value, "15 Sep 2021");
    assert_eq!(fact("File").value, "MKV · 22.6 GB");
    assert_eq!(fact("Subtitles").value, "English, German and 2 more");
    assert_eq!(fact("Subtitles").full, "English, German, French, Japanese");
    assert_eq!(fact("Audio").full, "");
    let book = film.based_on.clone().expect("a book");
    assert_eq!((book.icon.as_str(), book.kind.as_str(), book.score.as_str()), ("book", "Book", ""));
    let line = |facts: Vec<Fact>| facts.into_iter().find(|f| f.label == "Based on").map(|f| f.value);
    assert_eq!(line(film.facts.clone()), None, "the app adds it, as AniList may know more");
    assert_eq!(line(facts_with(film.facts, Some(book))).as_deref(), Some("Book"));
}

#[tokio::test]
async fn a_show_has_the_quality_of_the_episode_play_starts() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/s1", json!({ "Id": "s1", "Name": "Dark", "Type": "Series", "Status": "Ended", "RecursiveItemCount": 26 })).await;
    answer(&server, "GET", "/Shows/s1/Seasons", json!({ "Items": [{ "Id": "one", "Name": "Season 1", "Type": "Season", "IndexNumber": 1 }] })).await;
    let episode = json!({ "Id": "e2", "Name": "Lies", "Type": "Episode", "SeriesId": "s1", "IndexNumber": 2, "ParentIndexNumber": 1 });
    answer(&server, "GET", "/Shows/NextUp", json!({ "Items": [episode], "TotalRecordCount": 1 })).await;
    answer(&server, "GET", "/Items/e2", json!({ "Id": "e2", "Name": "Lies", "Type": "Episode", "MediaStreams": streams() })).await;
    let show = app.details("s1".into()).await.expect("details");
    assert_eq!((show.next_episode.as_deref(), show.seconds_left), (Some("e2"), None));
    assert!(show.badges.is_empty());
    assert!(show.facts.iter().any(|f| f.label == "Status" && f.value == "Ended"));
    assert_eq!(app.quality("e2".into()).await.expect("quality"), ["4K", "HDR10", "5.1"]);
    // Without Seerr there is nothing to add.
    assert_eq!(app.show_facts("s1".into()).await, Ok(None));
}

#[test]
fn the_countdown_ends_once_it_aired() {
    let at = |seconds: i64| AiringEpisode { episode: 8, airs_at: store::unix_now() + seconds };
    assert_eq!(countdown(at(-5)), None);
    let soon = countdown(at(40 * 60 + 30)).expect("a countdown");
    assert_eq!((soon.when.as_str(), soon.soon), ("in 40 min", true));
}
