//! What a title's page says about its files, its dates and when it ends.

use crate::dates::{self, Date};
use jellyfin::{Item, MediaStream, PlayMethod, PlaybackStart, StreamKind, ticks_to_secs};
use seerr::TvDetails;

use crate::cards::join;
use crate::downloads::format_bytes;
use crate::romanized::with_reading;

// ----- File quality ----------------------------------------------------------------

fn contains_ci(hay: Option<&str>, needle: &str) -> bool {
    hay.is_some_and(|h| h.to_ascii_lowercase().contains(&needle.to_ascii_lowercase()))
}

pub fn video_stream(streams: &[MediaStream]) -> Option<&MediaStream> {
    streams.iter().find(|s| s.kind == StreamKind::Video)
}

/// The audio track that plays by default.
fn main_audio(streams: &[MediaStream]) -> Option<&MediaStream> {
    let audio = || streams.iter().filter(|s| s.kind == StreamKind::Audio);
    audio().find(|s| s.is_default).or_else(|| audio().next())
}

pub fn resolution(v: &MediaStream) -> Option<&'static str> {
    let (w, h) = (v.width.unwrap_or(0), v.height.unwrap_or(0));
    Some(if w >= 3200 || h >= 2000 {
        "4K"
    } else if w >= 1800 || h >= 1000 {
        "1080p"
    } else if w >= 1200 || h >= 700 {
        "720p"
    } else if w > 0 || h > 0 {
        "SD"
    } else {
        return None;
    })
}

pub fn dynamic_range(v: &MediaStream) -> Option<&'static str> {
    let t = v.video_range_type.as_deref().unwrap_or("").to_ascii_uppercase();
    if t.starts_with("DOVI") {
        Some("Dolby Vision")
    } else if t == "HDR10PLUS" {
        Some("HDR10+")
    } else if t == "HDR10" {
        Some("HDR10")
    } else if t == "HLG" {
        Some("HLG")
    } else if v.video_range.as_deref().is_some_and(|r| r.eq_ignore_ascii_case("HDR")) {
        Some("HDR")
    } else {
        None
    }
}

fn immersive(a: &MediaStream) -> Option<&'static str> {
    let any = |n: &str| {
        contains_ci(a.profile.as_deref(), n) || contains_ci(a.display_title.as_deref(), n) || contains_ci(a.title.as_deref(), n)
    };
    if any("atmos") {
        Some("Atmos")
    } else if any("dts:x") || any("dts-x") {
        Some("DTS:X")
    } else {
        None
    }
}

fn surround(a: &MediaStream) -> Option<&'static str> {
    match a.channels? {
        8.. => Some("7.1"),
        6 | 7 => Some("5.1"),
        _ => None,
    }
}

/// Badges for the head: resolution, HDR format, Atmos / DTS:X and
/// surround channels, in that order.
pub fn quality_badges(streams: &[MediaStream]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(v) = video_stream(streams) {
        out.extend(resolution(v));
        out.extend(dynamic_range(v));
    }
    if let Some(a) = main_audio(streams) {
        out.extend(immersive(a));
        out.extend(surround(a));
    }
    out.into_iter().map(str::to_owned).collect()
}

fn codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "hevc" | "h265" => "HEVC".into(),
        "h264" | "avc" => "H.264".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "mpeg2video" => "MPEG-2".into(),
        "truehd" => "TrueHD".into(),
        "eac3" => "Dolby Digital Plus".into(),
        "ac3" => "Dolby Digital".into(),
        "dts" => "DTS".into(),
        "aac" => "AAC".into(),
        "flac" => "FLAC".into(),
        "opus" => "Opus".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// "4K · HEVC · Dolby Vision".
fn video_fact(v: &MediaStream) -> String {
    join(&[
        resolution(v).unwrap_or_default().to_owned(),
        v.codec.as_deref().map(codec_name).unwrap_or_default(),
        dynamic_range(v).unwrap_or_default().to_owned(),
    ])
}

fn language_of(s: &MediaStream) -> Option<String> {
    let code = s.language.as_deref()?.trim().to_ascii_lowercase();
    Some(
        match code.as_str() {
            "eng" | "en" => "English",
            "jpn" | "ja" => "Japanese",
            "spa" | "es" => "Spanish",
            "fre" | "fra" | "fr" => "French",
            "ger" | "deu" | "de" => "German",
            "ita" | "it" => "Italian",
            "por" | "pt" => "Portuguese",
            "kor" | "ko" => "Korean",
            "chi" | "zho" | "zh" => "Chinese",
            "rus" | "ru" => "Russian",
            "dut" | "nld" | "nl" => "Dutch",
            "swe" | "sv" => "Swedish",
            "nor" | "no" | "nob" => "Norwegian",
            "dan" | "da" => "Danish",
            "fin" | "fi" => "Finnish",
            "pol" | "pl" => "Polish",
            "tur" | "tr" => "Turkish",
            "ara" | "ar" => "Arabic",
            "hin" | "hi" => "Hindi",
            "und" | "" => return None,
            _ => return Some(code.to_ascii_uppercase()),
        }
        .to_owned(),
    )
}

/// The languages of the tracks of this kind, each once, and how many tracks
/// don't say.
fn languages(streams: &[MediaStream], kind: StreamKind) -> (Vec<String>, usize) {
    let mut langs: Vec<String> = Vec::new();
    let mut unnamed = 0;
    for s in streams.iter().filter(|s| s.kind == kind) {
        match language_of(s) {
            Some(l) if !langs.contains(&l) => langs.push(l),
            Some(_) => {}
            None => unnamed += 1,
        }
    }
    (langs, unnamed)
}

/// "English · TrueHD · Atmos · 7.1 (+2 more: Spanish, French)".
fn audio_fact(streams: &[MediaStream]) -> Option<String> {
    let a = main_audio(streams)?;
    let others = streams.iter().filter(|s| s.kind == StreamKind::Audio).count().saturating_sub(1);
    let main = join(&[
        language_of(a).unwrap_or_default(),
        a.codec.as_deref().map(codec_name).unwrap_or_default(),
        immersive(a).unwrap_or_default().to_owned(),
        surround(a).map(str::to_owned).unwrap_or_else(|| match a.channels {
            Some(2) => "Stereo".into(),
            Some(1) => "Mono".into(),
            _ => String::new(),
        }),
    ]);
    if main.is_empty() {
        return None;
    }
    let first = language_of(a);
    let mut also = languages(streams, StreamKind::Audio).0;
    also.retain(|l| Some(l) != first.as_ref());
    Some(match (others, also.is_empty()) {
        (0, _) => main,
        (1, true) => format!("{main} (+1 more track)"),
        (n, true) => format!("{main} (+{n} more tracks)"),
        (n, false) => format!("{main} (+{n} more: {})", also.join(", ")),
    })
}

/// "English, Japanese and 4 more".
fn subtitles_fact(streams: &[MediaStream]) -> Option<String> {
    let (langs, unnamed) = languages(streams, StreamKind::Subtitle);
    if langs.is_empty() {
        return match unnamed {
            0 => None,
            1 => Some("1 track".into()),
            n => Some(format!("{n} tracks")),
        };
    }
    Some(match langs.len() {
        1 | 2 => langs.join(" and "),
        3 => format!("{}, {} and {}", langs[0], langs[1], langs[2]),
        n => format!("{}, {} and {} more", langs[0], langs[1], n - 2),
    })
}

pub fn size_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", bytes as f64 / 1e6) }
}

// ----- The file that plays ---------------------------------------------------------

/// "8.4 Mbit/s"
pub fn bitrate(bps: f64) -> Option<String> {
    (bps > 0.0).then(|| if bps >= 1e6 { format!("{:.1} Mbit/s", bps / 1e6) } else { format!("{:.0} kbit/s", bps / 1e3) })
}

/// A smaller download, which the server converted: how large it is. What is
/// known of its original isn't true of it. `local`: a download plays.
fn converted_size(start: &PlaybackStart, local: bool) -> Option<u64> {
    let size = std::fs::metadata(&start.stream_url).ok().filter(|_| local)?.len();
    (start.media_source.size? != size).then_some(size)
}

/// What the player's "File info" says of the file itself, by name. What comes
/// out of it, such as the size of the picture, only the player knows. `title`:
/// for a file without a name.
pub fn file_facts(start: &PlaybackStart, title: &str, local: bool) -> Vec<(&'static str, String)> {
    let source = &start.media_source;
    let converted = converted_size(start, local);
    let path = if converted.is_some() { Some(start.stream_url.as_str()) } else { source.path.as_deref() };
    let name = path.and_then(|p| p.rsplit(['/', '\\']).next()).or(source.name.as_deref()).unwrap_or(title);
    let playing = match start.play_method {
        _ if converted.is_some() => "Your download, converted by the server",
        _ if local => "Your download",
        PlayMethod::DirectPlay => "Original file",
        PlayMethod::DirectStream => "Repackaged by the server, same quality",
        PlayMethod::Transcode => "Converted by the server",
    };
    let container = match converted {
        Some(_) => name.rsplit_once('.').map_or("", |(_, ending)| ending),
        None => source.container.as_deref().unwrap_or_default(),
    };
    let rate = source.bitrate.filter(|_| converted.is_none()).and_then(|b| bitrate(b as f64));
    let facts = [
        ("File", name.to_owned()),
        ("Playing", playing.to_owned()),
        ("Container", container.to_uppercase()),
        ("Size", converted.or(source.size).map(format_bytes).unwrap_or_default()),
        ("Bitrate", rate.unwrap_or_default()),
    ];
    facts.into_iter().filter(|(_, value)| !value.is_empty()).collect()
}

/// "HEVC · Dolby Vision", for a player that shows the file as it is. "" for a
/// converted one: the server doesn't say what it made of it.
pub fn video_format(start: &PlaybackStart, local: bool) -> String {
    if start.play_method == PlayMethod::Transcode || converted_size(start, local).is_some() {
        return String::new();
    }
    let Some(v) = video_stream(&start.media_source.media_streams) else { return String::new() };
    join(&[v.codec.as_deref().map(codec_name).unwrap_or_default(), dynamic_range(v).unwrap_or("SDR").to_owned()])
}

// ----- Facts -------------------------------------------------------------------

fn date_of(iso: Option<&str>) -> Option<Date> {
    dates::day_of(iso?)
}

fn studios(item: &Item) -> String {
    item.studios.iter().map(|s| s.name.as_str()).filter(|n| !n.is_empty()).take(2).collect::<Vec<_>>().join(", ")
}

/// "84% from critics"; the community score is already on the meta line.
fn ratings(item: &Item) -> Option<String> {
    let critics = item.critic_rating.filter(|r| *r > 0.0)?;
    Some(format!("{critics:.0}% from critics"))
}

/// With how it is read below it, see [`with_reading`].
fn original_title(item: &Item) -> Option<String> {
    item.original_title.as_deref().filter(|t| *t != item.name).map(|t| with_reading(t, &item.name))
}

pub fn movie_facts(item: &Item) -> Vec<(String, String)> {
    let mut f: Vec<(String, String)> = Vec::new();
    let mut put = |label: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            f.push((label.to_owned(), v));
        }
    };
    put("Released", date_of(item.premiere_date.as_deref()).map(dates::long));
    put("Studio", Some(studios(item)));
    put("Ratings", ratings(item));
    put("Original title", original_title(item));
    let source = item.media_sources.first();
    let streams: &[MediaStream] = source.map(|s| s.media_streams.as_slice()).unwrap_or(&item.media_streams);
    put("Video", video_stream(streams).map(video_fact));
    put("Audio", audio_fact(streams));
    put("Subtitles", subtitles_fact(streams));
    put(
        "File",
        source.map(|s| {
            join(&[
                s.container.as_deref().map(|c| c.split(',').next().unwrap_or(c).to_ascii_uppercase()).unwrap_or_default(),
                s.size.map(size_text).unwrap_or_default(),
            ])
        }),
    );
    f
}

/// Jellyfin's `AirTime` comes as "21:00" or "9:00 PM": keep it as written.
fn schedule(item: &Item) -> Option<String> {
    let day = item.air_days.first()?;
    let days = if item.air_days.len() > 1 { item.air_days.join(", ") } else { format!("{day}s") };
    Some(match item.air_time.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("{days} at {t}"),
        None => days,
    })
}

/// "S3 · E4 · The Ferryman · Tue 24 Dec".
/// Without the name when not `named` ("Hide spoilers").
pub fn next_episode_text(tv: &TvDetails, today: Date, named: bool) -> Option<String> {
    let e = tv.next_episode.as_ref()?;
    let date = date_of(e.air_date.as_deref())?;
    if date < today {
        return None;
    }
    let when = if date == today {
        "today".to_owned()
    } else if date.year() == today.year() {
        date.strftime("%a %-d %b").to_string()
    } else {
        date.strftime("%a %-d %b %Y").to_string()
    };
    Some(join(&[format!("S{} · E{}", e.season, e.episode), if named { e.name.clone() } else { String::new() }, when]))
}

pub const NEXT_EPISODE: &str = "Next episode";

pub fn series_facts(item: &Item, tv: Option<&TvDetails>) -> Vec<(String, String)> {
    let mut f: Vec<(String, String)> = Vec::new();
    let mut put = |label: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            f.push((label.to_owned(), v));
        }
    };
    let running = item.status.as_deref() == Some("Continuing");
    put(
        "Status",
        item.status.as_deref().map(|s| match s {
            "Continuing" => join(&["Running".to_owned(), schedule(item).unwrap_or_default()]),
            "Ended" => "Ended".to_owned(),
            other => other.to_owned(),
        }),
    );
    if running {
        put(NEXT_EPISODE, tv.and_then(|tv| next_episode_text(tv, dates::today(), true)));
    }
    let seasons = tv
        .map(|t| t.seasons.iter().filter(|s| s.season_number > 0).count() as u32)
        .filter(|n| *n > 0)
        .or(item.child_count);
    let episodes = item.recursive_item_count.filter(|n| *n > 0).or(tv.and_then(|t| t.number_of_episodes));
    let plural = |n: u32, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    put(
        "Episodes",
        match (episodes, seasons) {
            (Some(e), Some(s)) if s > 1 => Some(format!("{} across {}", plural(e, "episode"), plural(s, "season"))),
            (Some(e), _) => Some(plural(e, "episode")),
            (None, Some(s)) => Some(plural(s, "season")),
            _ => None,
        },
    );
    put("First aired", date_of(item.premiere_date.as_deref()).map(dates::long));
    if item.status.as_deref() == Some("Ended") {
        put("Last aired", date_of(item.end_date.as_deref()).map(dates::long));
    }
    let network = Some(studios(item)).filter(|s| !s.is_empty()).or_else(|| tv.map(|t| t.networks.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    put("Network", network);
    put("Ratings", ratings(item));
    put("Original title", original_title(item));
    f
}

/// Every language of the fact called `label`, when its line can't name them
/// all; "" otherwise.
pub fn all_languages(item: &Item, label: &str) -> String {
    let kind = match label {
        "Audio" => StreamKind::Audio,
        "Subtitles" => StreamKind::Subtitle,
        _ => return String::new(),
    };
    let streams = item.media_sources.first().map_or(&item.media_streams, |s| &s.media_streams);
    let (langs, _) = languages(streams, kind);
    if langs.len() > 3 { langs.join(", ") } else { String::new() }
}

// ----- Ends at -------------------------------------------------------------------

pub fn remaining_secs(item: &Item) -> Option<f64> {
    let total = item.runtime_secs().filter(|t| *t > 0.0)?;
    let pos = ticks_to_secs(item.resume_position_ticks());
    Some(if pos > 0.0 && pos < total { total - pos } else { total })
}

/// "22:41": when the movie ends if you play (or resume) it now.
pub fn ends_at(remaining: f64, now: dates::DateTime) -> String {
    dates::clock(now.saturating_add(std::time::Duration::from_secs(remaining.round() as u64)))
}

#[cfg(test)]
mod tests {
    use jellyfin::{ItemKind, MediaSource};

    use super::*;

    fn stream(kind: StreamKind) -> MediaStream {
        MediaStream { kind, ..Default::default() }
    }

    #[test]
    fn a_converted_download_isnt_taken_for_its_original() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Meridian.mkv");
        std::fs::write(&file, vec![0; 3 * 1024 * 1024]).unwrap();
        let mut start = PlaybackStart {
            stream_url: file.to_string_lossy().into_owned(),
            play_method: PlayMethod::DirectPlay,
            ..playback_start()
        };
        let what = |start: &PlaybackStart| file_facts(start, "Meridian", true).into_iter().map(|(_, value)| value).collect::<Vec<_>>();
        assert_eq!(what(&start), ["Meridian.mkv", "Your download, converted by the server", "MKV", "3 MB"]);
        assert_eq!(video_format(&start, true), "");
        start.media_source.size = Some(3 * 1024 * 1024);
        assert_eq!(what(&start), ["Meridian (2160p).mp4", "Your download", "MP4", "3 MB", "40.0 Mbit/s"]);
        assert_eq!(video_format(&start, true), "HEVC · Dolby Vision");
        start.play_method = PlayMethod::Transcode;
        assert_eq!(video_format(&start, false), "");
        assert_eq!((bitrate(192_000.0).as_deref(), bitrate(0.0)), (Some("192 kbit/s"), None));
    }

    fn playback_start() -> PlaybackStart {
        let source = serde_json::from_value(serde_json::json!({
            "Id": "m", "Path": "/films/Meridian (2160p).mp4", "Container": "mp4", "Size": 60_000_000_000u64, "Bitrate": 40_000_000,
            "MediaStreams": [{ "Index": 0, "Type": "Video", "Codec": "hevc", "VideoRangeType": "DOVIWithHDR10" }],
        }));
        PlaybackStart {
            item_id: "m".into(),
            stream_url: String::new(),
            play_session_id: String::new(),
            media_source_id: "m".into(),
            play_method: PlayMethod::DirectPlay,
            media_source: source.unwrap(),
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        }
    }

    #[test]
    fn badges() {
        let mut v = stream(StreamKind::Video);
        v.width = Some(3840);
        v.height = Some(1600);
        v.codec = Some("hevc".into());
        v.video_range = Some("HDR".into());
        v.video_range_type = Some("DOVIWithHDR10".into());
        let mut a = stream(StreamKind::Audio);
        a.channels = Some(8);
        a.codec = Some("truehd".into());
        a.profile = Some("Dolby TrueHD + Dolby Atmos".into());
        a.language = Some("eng".into());
        a.is_default = true;
        let mut a2 = stream(StreamKind::Audio);
        a2.channels = Some(2);
        let streams = vec![v.clone(), a2.clone(), a.clone()];
        assert_eq!(quality_badges(&streams), ["4K", "Dolby Vision", "Atmos", "7.1"]);
        assert_eq!(video_fact(&v), "4K · HEVC · Dolby Vision");
        assert_eq!(audio_fact(&streams).unwrap(), "English · TrueHD · Atmos · 7.1 (+1 more track)");

        let mut sd = stream(StreamKind::Video);
        sd.width = Some(1920);
        sd.height = Some(800);
        sd.video_range = Some("SDR".into());
        a2.is_default = true;
        assert_eq!(quality_badges(&[sd, a2.clone()]), ["1080p"]);
        a2.language = Some("spa".into());
        a2.is_default = false;
        assert_eq!(audio_fact(&[a, a2]).unwrap(), "English · TrueHD · Atmos · 7.1 (+1 more: Spanish)");
        assert!(quality_badges(&[]).is_empty());
    }

    #[test]
    fn subtitles() {
        let sub = |l: &str| MediaStream { kind: StreamKind::Subtitle, language: Some(l.into()), ..Default::default() };
        assert_eq!(subtitles_fact(&[sub("eng")]).unwrap(), "English");
        assert_eq!(subtitles_fact(&[sub("eng"), sub("eng"), sub("jpn")]).unwrap(), "English and Japanese");
        assert_eq!(
            subtitles_fact(&[sub("eng"), sub("jpn"), sub("spa"), sub("fre"), sub("ger")]).unwrap(),
            "English, Japanese and 3 more"
        );
        assert_eq!(subtitles_fact(&[stream(StreamKind::Subtitle)]).unwrap(), "1 track");
        assert_eq!(subtitles_fact(&[]), None);
    }

    #[test]
    fn end_time() {
        let now = dates::date(2026, 12, 20).unwrap().at(20, 30, 0, 0);
        assert_eq!(ends_at(2.0 * 3600.0 + 11.0 * 60.0, now), "22:41");
        assert_eq!(ends_at(4.0 * 3600.0, now), "00:30");
        let item = Item {
            run_time_ticks: Some(100 * 10_000_000),
            user_data: Some(jellyfin::UserData { playback_position_ticks: 40 * 10_000_000, ..Default::default() }),
            ..Default::default()
        };
        assert_eq!(remaining_secs(&item), Some(60.0));
    }

    #[test]
    fn movie_fact_list() {
        let mut v = stream(StreamKind::Video);
        v.width = Some(1920);
        v.height = Some(1080);
        v.codec = Some("h264".into());
        let item = Item {
            name: "Dune".into(),
            original_title: Some("Dune".into()),
            premiere_date: Some("2021-09-15T00:00:00.0000000Z".into()),
            studios: vec![jellyfin::NameId { name: "Legendary Pictures".into(), id: "1".into() }],
            critic_rating: Some(83.0),
            community_rating: Some(7.8),
            media_sources: vec![MediaSource {
                container: Some("mkv".into()),
                size: Some(24_300_000_000),
                media_streams: vec![v],
                ..Default::default()
            }],
            ..Default::default()
        };
        let facts = movie_facts(&item);
        let get = |l: &str| facts.iter().find(|(k, _)| k == l).map(|(_, v)| v.as_str());
        assert_eq!(get("Released"), Some("15 Sep 2021"));
        assert_eq!(get("Studio"), Some("Legendary Pictures"));
        assert_eq!(get("Ratings"), Some("83% from critics"));
        assert_eq!(get("Original title"), None);
        assert_eq!(get("Video"), Some("1080p · H.264"));
        assert_eq!(get("File"), Some("MKV · 24.3 GB"));
        assert_eq!(get("Audio"), None);
    }

    fn tv(next: Option<(&str, u32, u32)>) -> TvDetails {
        TvDetails {
            requests: Vec::new(),
            managed: Vec::new(),
            cast: Vec::new(),
            trailer: None,
            streams: Vec::new(),
            tmdb_id: 1,
            name: "Meridian".into(),
            year: None,
            first_air_date: None,
            overview: String::new(),
            tagline: None,
            poster_path: None,
            backdrop_path: None,
            genres: vec![],
            vote_average: None,
            keywords: vec![],
            tvdb_id: None,
            number_of_seasons: Some(3),
            number_of_episodes: Some(30),
            next_episode: next.map(|(d, s, e)| seerr::NextEpisode {
                season: s,
                episode: e,
                name: "The Ferryman".into(),
                air_date: Some(d.into()),
            }),
            networks: vec!["HBO".into()],
            seasons: vec![],
            status: seerr::MediaStatus::Unknown,
            requested: false,
            anime: false,
            in_sonarr: false,
        }
    }

    #[test]
    fn series_fact_list() {
        let item = Item {
            kind: ItemKind::Series,
            status: Some("Continuing".into()),
            air_days: vec!["Tuesday".into()],
            air_time: Some("21:00".into()),
            child_count: Some(3),
            recursive_item_count: Some(28),
            premiere_date: Some("2019-04-02T00:00:00Z".into()),
            ..Default::default()
        };
        let facts = series_facts(&item, Some(&tv(None)));
        let get = |l: &str| facts.iter().find(|(k, _)| k == l).map(|(_, v)| v.clone());
        assert_eq!(get("Status").as_deref(), Some("Running · Tuesdays at 21:00"));
        assert_eq!(get("Episodes").as_deref(), Some("28 episodes across 3 seasons"));
        assert_eq!(get("First aired").as_deref(), Some("2 Apr 2019"));
        assert_eq!(get("Network").as_deref(), Some("HBO"));

        let today = dates::date(2026, 12, 20).unwrap();
        assert_eq!(
            next_episode_text(&tv(Some(("2026-12-22", 3, 4))), today, true).as_deref(),
            Some("S3 · E4 · The Ferryman · Tue 22 Dec")
        );
        assert_eq!(
            next_episode_text(&tv(Some(("2027-01-05", 3, 6))), today, true).as_deref(),
            Some("S3 · E6 · The Ferryman · Tue 5 Jan 2027")
        );
        assert_eq!(
            next_episode_text(&tv(Some(("2026-12-22", 3, 4))), today, false).as_deref(),
            Some("S3 · E4 · Tue 22 Dec")
        );
        assert_eq!(next_episode_text(&tv(Some(("2026-12-01", 3, 1))), today, true), None);
    }
}
