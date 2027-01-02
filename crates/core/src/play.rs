//! What plays next, from where, and what the player says about it.

use std::time::Duration;

use jellyfin::{Client, Item, ItemKind, MediaSource, PlayMethod, PlaybackOptions, PlaybackStart};

use crate::cards::{episode_code, join};
use crate::marking::is_special;

/// False for a missing episode Jellyfin lists (with "display missing
/// episodes" on), which has no file to play.
pub fn has_file(e: &Item) -> bool {
    e.location_type.as_deref() != Some("Virtual")
}

/// What playing `item` starts: a series' next episode, a season's first
/// unwatched one, or the item itself. `next`: the show's episode to go on with,
/// when it isn't the server's own answer. `marks` puts on an item what was
/// marked here and the server doesn't know yet.
pub async fn playable(client: &Client, item: Item, next: Option<Item>, marks: impl Fn(&mut Item)) -> jellyfin::Result<Item> {
    match item.kind {
        ItemKind::Series => {
            let next = match next {
                Some(next) => Some(next),
                None => client.next_up_for_series(&item.id).await?,
            };
            if let Some(next) = still_next(client, &item.id, next, &marks).await? {
                return Ok(next);
            }
            // The server names none once the last episode is watched, even
            // with others left before it.
            let mut eps = client.episodes(&item.id, None).await?;
            eps.iter_mut().for_each(marks);
            first_to_play(eps)
                .ok_or_else(|| jellyfin::Error::Playback("this series has no episodes".into()))
        }
        ItemKind::Season => {
            let series = item.series_id.clone().unwrap_or_default();
            let mut eps: Vec<Item> = client.episodes(&series, Some(&item.id)).await?.into_iter().filter(has_file).collect();
            eps.iter_mut().for_each(marks);
            let first_unplayed = eps.iter().position(|e| !e.played()).unwrap_or(0);
            eps.into_iter()
                .nth(first_unplayed)
                .ok_or_else(|| jellyfin::Error::Playback("this season has no episodes".into()))
        }
        _ => Ok(item),
    }
}

/// The next episode of a show, given the one the server names. If that was
/// marked watched here meanwhile, it is the first after it that isn't, or else
/// the first of all, if any.
pub async fn still_next(client: &Client, series: &str, next: Option<Item>, marks: impl Fn(&mut Item)) -> jellyfin::Result<Option<Item>> {
    let Some(mut next) = next else { return Ok(None) };
    let was = next.played();
    marks(&mut next);
    // The server itself may name a watched one. What is remembered of it named
    // one that was watched since.
    if was && !client.is_remembered() || !next.played() {
        return Ok(Some(next));
    }
    let mut eps = match client.episodes(series, None).await {
        // A page only asks for the seasons that are looked at.
        Err(jellyfin::Error::NotRemembered) => return next_in_seasons(client, series, &next, marks).await,
        eps => eps?,
    };
    eps.iter_mut().for_each(marks);
    let after = neighbours(&eps, &next.id, None).1.into_iter().find(|e| !e.played());
    Ok(after.or_else(|| first_to_play(eps).filter(|e| !e.played())))
}

/// The first episode after `watched` that isn't, from the seasons that are
/// remembered. `None` where one between them isn't: the next may be in there.
async fn next_in_seasons(client: &Client, series: &str, watched: &Item, marks: impl Fn(&mut Item)) -> jellyfin::Result<Option<Item>> {
    let Some(own) = watched.season_id.as_deref().filter(|_| !is_special(watched)) else { return Ok(None) };
    let seasons = client.seasons(series).await?;
    for season in seasons.iter().skip_while(|s| s.id != own).filter(|s| s.index_number != Some(0)) {
        let mut eps = match client.episodes(series, Some(&season.id)).await {
            Err(jellyfin::Error::NotRemembered) if season.played() => continue,
            eps => eps?,
        };
        eps.iter_mut().for_each(&marks);
        let eps = if season.id == own { neighbours(&eps, &watched.id, None).1 } else { eps };
        if let Some(next) = eps.into_iter().find(|e| has_file(e) && !e.played()) {
            return Ok(Some(next));
        }
    }
    Ok(None)
}

/// Where a show starts that the server names no next episode of: the first one
/// that isn't watched, or from the start.
fn first_to_play(eps: Vec<Item>) -> Option<Item> {
    let mut regular: Vec<Item> = eps.into_iter().filter(|e| e.parent_index_number != Some(0) && has_file(e)).collect();
    let at = regular.iter().position(|e| !e.played()).unwrap_or(0);
    (at < regular.len()).then(|| regular.swap_remove(at))
}

/// The episode before `episode_id` and all those after it (specials and
/// missing episodes, which have no file, skipped). A special has no place among
/// the others, so after one it goes on from the next that isn't watched, if any,
/// or from `again`: where the show goes on that is being watched again.
pub fn neighbours(eps: &[Item], episode_id: &str, again: Option<&str>) -> (Option<Item>, Vec<Item>) {
    let Some(pos) = eps.iter().position(|e| e.id == episode_id) else { return (None, Vec::new()) };
    let regular = |e: &&Item| e.parent_index_number != Some(0) && has_file(e);
    let previous = eps[..pos].iter().rev().find(regular).cloned();
    let following = if is_special(&eps[pos]) {
        let all: Vec<&Item> = eps.iter().filter(regular).collect();
        let from = again.and_then(|id| all.iter().position(|e| e.id == id)).or_else(|| next_unwatched(&all, |e| e.played()));
        let from = from.unwrap_or(all.len());
        all[from..].iter().map(|e| (*e).clone()).collect()
    } else {
        eps[pos + 1..].iter().filter(regular).cloned().collect()
    };
    (previous, following)
}

/// Where to go on in `eps`, which are in order: at the first one that isn't
/// watched after the last that is, or else at the first of all that isn't.
pub(crate) fn next_unwatched<T>(eps: &[T], watched: impl Fn(&T) -> bool) -> Option<usize> {
    let after = eps.iter().rposition(&watched).map_or(0, |last| last + 1);
    if after < eps.len() { Some(after) } else { eps.iter().position(|e| !watched(e)) }
}

/// How to ask the server for a video: within `limit` bits per second, or with
/// `convert` for one that can't be played as it is.
pub fn stream_options(limit: Option<u64>, convert: bool) -> PlaybackOptions {
    PlaybackOptions {
        max_streaming_bitrate: limit,
        // A video the server converts comes without the subtitles inside it.
        embedded_subtitles_as_files: convert || limit.is_some(),
        force_transcode: convert,
        ..PlaybackOptions::default()
    }
}

/// What mpv is to play of the server's answer to [`stream_options`]. A converted
/// video has only one audio track, so it asks again if that isn't the one
/// `audio` picks. One that plays as it is has its own subtitles.
pub async fn settle_stream(
    client: &Client,
    mut start: PlaybackStart,
    options: PlaybackOptions,
    audio: impl FnOnce(&MediaSource) -> Option<i32>,
) -> PlaybackStart {
    if start.play_method != PlayMethod::Transcode {
        start.external_subtitles.retain(|s| !s.inside_video);
        return start.for_mpv();
    }
    let source = &start.media_source;
    let Some(audio) = audio(source).filter(|i| Some(*i) != source.default_audio_stream_index) else { return start.for_mpv() };
    with_audio(client, &start, options, audio).await.unwrap_or_else(|e| {
        log::info!("the audio stays the video's own: {e}");
        start.for_mpv()
    })
}

/// The converted video `start` once more, with the audio track `audio` (the
/// server's number) in it. `options`: what it was asked for with.
pub async fn with_audio(
    client: &Client,
    start: &PlaybackStart,
    options: PlaybackOptions,
    audio: i32,
) -> jellyfin::Result<PlaybackStart> {
    let source = Some(start.media_source.id.clone());
    let options = PlaybackOptions { audio_stream_index: Some(audio), media_source_id: source, ..options };
    Ok(client.playback_info_with(&start.item_id, &options).await?.for_mpv())
}

/// mpv's option for how many seconds before a spot it starts to read.
pub const READS_BEFORE: &str = "hr-seek-demuxer-offset";

/// The value for [`READS_BEFORE`]. A converted video comes in pieces of 3 to 6
/// seconds, and by itself mpv goes to the start of the piece after the spot.
pub fn reads_before(start: &PlaybackStart) -> &'static str {
    if start.play_method == PlayMethod::Transcode { "6" } else { "0" }
}

/// Start position: the resume point minus "Rewind when resuming".
pub fn resume_position(resume_secs: f64, rewind: u32) -> f64 {
    if resume_secs <= 0.0 {
        return 0.0;
    }
    (resume_secs - f64::from(rewind)).max(0.0)
}

/// The player's title and the line under it.
pub fn player_titles(item: &Item) -> (String, String) {
    match item.kind {
        ItemKind::Episode => (
            item.series_name.clone().unwrap_or_default(),
            join(&[episode_code(item), item.name.clone()]),
        ),
        // An extra has no word about the title it belongs to.
        _ if item.extra_type.is_some() => (item.name.clone(), crate::bonus::what(item).to_string()),
        _ => (
            item.name.clone(),
            item.production_year.map(|y| y.to_string()).unwrap_or_default(),
        ),
    }
}

/// The line under the player's title with "Hide spoilers" on: without the name
/// of an episode that isn't started.
pub fn safe_player_line(item: &Item) -> String {
    if crate::cards::not_started(item) { episode_code(item) } else { player_titles(item).1 }
}

/// Whether the server no longer has `id`, e.g. as its file got another name. It
/// takes a report of playing it all the same, and that is lost.
pub async fn is_gone(client: &Client, id: &str) -> bool {
    matches!(client.item(id).await, Err(jellyfin::Error::NotFound(_)))
}

/// Sets the resume point, with one more try after a network blip. No more
/// than that: a late one could undo something newer.
pub async fn send_resume_point(client: &Client, id: &str, ticks: i64) -> jellyfin::Result<()> {
    match client.update_user_data(id, ticks, None, None).await {
        Err(e) if e.is_transient() => {
            tokio::time::sleep(Duration::from_secs(2)).await;
            client.update_user_data(id, ticks, None, None).await
        }
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_spoilers_keeps_the_name_of_what_plays_until_it_is_started() {
        let line = |kind: &str, played: bool, ticks: i64| {
            let item: Item = serde_json::from_value(serde_json::json!({
                "Id": "e", "Name": "Slack Tide", "Type": kind, "SeriesName": "Meridian", "ParentIndexNumber": 2, "IndexNumber": 6,
                "ProductionYear": 2021,
                "UserData": { "Played": played, "PlaybackPositionTicks": ticks, "PlayCount": 0, "IsFavorite": false },
            }))
            .unwrap();
            safe_player_line(&item)
        };
        assert_eq!(line("Episode", false, 0), "S2 · E6");
        assert_eq!(line("Episode", false, 10), "S2 · E6 · Slack Tide", "resumed");
        assert_eq!(line("Episode", true, 0), "S2 · E6 · Slack Tide", "watched before");
        assert_eq!(line("Movie", false, 0), "2021");
    }

    fn episode(id: &str, season: i32, played: bool, place: &str) -> Item {
        serde_json::from_value(serde_json::json!({
            "Id": id, "Name": id, "Type": "Episode", "ParentIndexNumber": season, "LocationType": place,
            "UserData": { "Played": played, "PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false },
        }))
        .unwrap()
    }

    #[test]
    fn a_show_without_a_next_episode_starts_at_the_first_unwatched_one() {
        let first = |eps: &[Item]| first_to_play(eps.to_vec()).map(|e| e.id);
        let special = episode("special", 0, false, "FileSystem");
        let missing = episode("missing", 1, false, "Virtual");
        let (one, two, last) = (episode("1", 1, true, "FileSystem"), episode("2", 1, false, "FileSystem"), episode("3", 1, true, "FileSystem"));
        assert_eq!(first(&[special.clone(), one.clone(), missing.clone(), two, last.clone()]).as_deref(), Some("2"));
        assert_eq!(first(&[special.clone(), one, missing.clone(), last]).as_deref(), Some("1"), "all watched");
        assert_eq!(first(&[special, missing]), None);
    }

    #[test]
    fn after_a_special_comes_the_next_unwatched_episode() {
        let after = |id: &str, watched: [bool; 4]| {
            let [one, two, three, four] = watched;
            let eps = [
                episode("special", 0, false, "FileSystem"),
                episode("special 2", 0, false, "FileSystem"),
                episode("1", 1, one, "FileSystem"),
                episode("2", 1, two, "FileSystem"),
                episode("missing", 1, false, "Virtual"),
                episode("3", 2, three, "FileSystem"),
                episode("4", 2, four, "FileSystem"),
            ];
            let ids = |again| neighbours(&eps, id, again).1.into_iter().map(|e| e.id).collect::<Vec<_>>();
            assert_eq!(ids(Some("1")).len(), if id == "1" { 3 } else { 4 }, "watched again from the start");
            ids(None)
        };
        assert_eq!(after("special", [true, true, false, false]), ["3", "4"]);
        assert_eq!(after("special", [false; 4]), ["1", "2", "3", "4"], "a show that isn't begun");
        assert_eq!(after("special", [true, false, true, false]), ["4"], "the one left out stays left out");
        assert_eq!(after("special", [true, false, true, true]), ["2", "3", "4"], "until nothing else is left");
        assert!(after("special", [true; 4]).is_empty(), "all are watched");
        assert_eq!(after("1", [true; 4]), ["2", "3", "4"], "as ever after the others");
    }
}
