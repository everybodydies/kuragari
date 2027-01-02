//! Turning Jellyfin items into cards and heroes: titles, subtitles, progress
//! and image addresses.

use crate::details::genres_text;
use jellyfin::{Client, ImageType, Item, ItemKind, ticks_to_secs};
use serde::{Deserialize, Deserializer, Serialize};

// Image request widths (about 2x the on-screen size for HiDPI).
pub const POSTER_W: u32 = 320;
/// Of the poster on a title's page.
pub const DETAILS_POSTER_W: u32 = 480;
pub const BACKDROP_W: u32 = 1920;
const LOGO_W: u32 = 900;
pub(crate) const THUMB_W: u32 = 560;

/// The address of the poster on a title's page.
pub fn page_poster(client: &Client, item: &Item) -> Option<String> {
    item.poster().map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(DETAILS_POSTER_W), Some(tag)))
}

/// The address under which a card shows the poster `url` of a title's page. It
/// was loaded for the list, and stands in while the server is away.
pub fn as_on_card(url: &str) -> Option<String> {
    let (large, small) = (format!("maxWidth={DETAILS_POSTER_W}"), format!("maxWidth={POSTER_W}"));
    (url.contains("/Images/Primary?") && url.contains(&large)).then(|| url.replace(&large, &small))
}

/// See [`kind_str`]. By a name of its own, as serde would want to borrow a
/// plain `&'static str` from what it reads.
type Kind = &'static str;

/// `Send` version of a `Card`, built on the network side.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CardData {
    pub id: String,
    #[serde(deserialize_with = "saved_kind")]
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    /// What "Hide spoilers" shows in their place until an episode is started.
    pub safe_title: String,
    pub safe_subtitle: String,
    pub image_url: Option<String>,
    /// The image is an episode's own picture, which "Hide spoilers" blurs.
    pub still: bool,
    /// Of an episode: its show's, small, or the show's poster.
    pub backdrop_url: Option<String>,
    /// The title as a picture, for its page to open with.
    pub logo_url: Option<String>,
    pub progress: f32,
    /// It has a resume point, also if it was watched before, when `progress`
    /// is 0.
    pub started: bool,
    pub played: bool,
    pub unplayed: i32,
    pub favourite: bool,
    /// A service's average as it writes it ("84" on AniList, "8.4" on Simkl),
    /// empty for none.
    pub score: String,
    /// The user's own score there, the same way.
    pub own_score: String,
    /// Both are out of 100, not 10.
    pub of_hundred: bool,
}

pub fn kind_str(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Movie | ItemKind::Video | ItemKind::MusicVideo => "movie",
        ItemKind::Series => "series",
        ItemKind::Season => "season",
        ItemKind::Episode => "episode",
        ItemKind::BoxSet => "collection",
        ItemKind::Folder | ItemKind::CollectionFolder | ItemKind::UserView => "folder",
        _ => "other",
    }
}

/// A [`kind_str`] that was saved.
fn saved_kind<'de, D: Deserializer<'de>>(from: D) -> Result<&'static str, D::Error> {
    let kind = String::deserialize(from)?;
    let known = ["movie", "series", "season", "episode", "collection", "folder"];
    Ok(known.into_iter().find(|k| *k == kind).unwrap_or("other"))
}

pub fn progress_of(item: &Item) -> f32 {
    let Some(ud) = &item.user_data else { return 0.0 };
    if ud.played {
        return 0.0;
    }
    if let Some(p) = ud.played_percentage {
        return (p / 100.0).clamp(0.0, 1.0) as f32;
    }
    match item.run_time_ticks {
        Some(total) if total > 0 => (ud.playback_position_ticks as f64 / total as f64) as f32,
        _ => 0.0,
    }
}

/// How far one that is in progress is, also if it was watched before: then
/// `progress_of` is 0, as a list ticks it off.
pub fn resume_progress(item: &Item) -> f32 {
    match item.run_time_ticks {
        Some(total) if total > 0 && item.resume_position_ticks() > 0 => (item.resume_position_ticks() as f64 / total as f64).clamp(0.0, 1.0) as f32,
        _ => progress_of(item),
    }
}

/// Whether a card for going on with one says that it was watched.
pub fn done_with(item: &Item) -> bool {
    item.played() && item.resume_position_ticks() == 0
}

/// "S1 · E3", or "Special 3" for one of season 0.
pub fn code(season: impl Into<i64>, episode: impl Into<i64>) -> String {
    match (season.into(), episode.into()) {
        (0, e) => format!("Special {e}"),
        (s, e) => format!("S{s} · E{e}"),
    }
}

/// The same for an episode, or nothing without a number.
pub fn episode_code(item: &Item) -> String {
    match (item.parent_index_number, item.index_number) {
        (Some(s), Some(e)) => code(s, e),
        (None, Some(e)) => format!("E{e}"),
        _ => String::new(),
    }
}

/// An episode you haven't started: "Hide spoilers" keeps its name, picture
/// and summary back.
pub fn not_started(item: &Item) -> bool {
    item.kind == ItemKind::Episode && !item.played() && item.resume_position_ticks() == 0
}

/// What an episode is called under "Hide spoilers": "Episode 3".
pub fn episode_name(number: Option<i32>) -> String {
    number.map_or_else(|| "Episode".to_string(), |n| format!("Episode {n}"))
}

/// What stands before an episode's name in its season: "E3". `special`: one that
/// is listed inside a regular season, which has an E3 of its own.
pub fn number_in_season(number: Option<i32>, special: bool) -> String {
    if special { "Special".into() } else { number.map(|n| format!("E{n}")).unwrap_or_default() }
}

/// What it is called there under "Hide spoilers".
pub fn name_in_season(number: Option<i32>, special: bool) -> String {
    match number {
        Some(n) if special => code(0, n),
        None if special => "Special".into(),
        _ => episode_name(number),
    }
}

/// The item's name, or nothing for an episode that isn't started.
pub fn safe_name(item: &Item) -> String {
    if not_started(item) { String::new() } else { item.name.clone() }
}

pub fn format_duration(secs: f64) -> String {
    let mins = (secs / 60.0).round() as i64;
    if mins >= 60 {
        format!("{} h {} min", mins / 60, mins % 60)
    } else {
        format!("{} min", mins.max(1))
    }
}

pub fn format_clock(secs: f64) -> String {
    let s = secs.max(0.0) as i64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

pub fn time_left(item: &Item) -> Option<String> {
    let total = item.runtime_secs()?;
    let pos = ticks_to_secs(item.resume_position_ticks());
    (pos > 0.0 && total > pos).then(|| format!("{} left", format_duration(total - pos)))
}

pub fn year_range(item: &Item) -> String {
    let start = item.production_year;
    let end = item
        .end_date
        .as_deref()
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse::<i32>().ok());
    match (start, end, item.status.as_deref()) {
        (Some(s), _, Some("Continuing")) => format!("{s}–"),
        (Some(s), Some(e), _) if e != s => format!("{s}–{e}"),
        (Some(s), _, _) => s.to_string(),
        _ => String::new(),
    }
}

/// A card's title and subtitle under "Hide spoilers": the show and "S1 · E3"
/// for an episode, else as they are.
pub fn safe_lines(item: &Item, title: &str, subtitle: &str) -> (String, String) {
    if item.kind != ItemKind::Episode {
        return (title.to_string(), subtitle.to_string());
    }
    match item.series_name.clone().filter(|s| !s.is_empty()) {
        Some(series) => (series, episode_code(item)),
        None => (episode_name(item.index_number), String::new()),
    }
}

/// Poster card (2:3).
pub fn poster_card(client: &Client, item: &Item) -> CardData {
    let (title, subtitle) = match item.kind {
        ItemKind::Episode => (
            item.name.clone(),
            join(&[item.series_name.clone().unwrap_or_default(), episode_code(item)]),
        ),
        ItemKind::Series => (item.name.clone(), year_range(item)),
        ItemKind::Season => (
            item.name.clone(),
            item.series_name.clone().unwrap_or_default(),
        ),
        _ => (
            item.name.clone(),
            item.production_year.map(|y| y.to_string()).unwrap_or_default(),
        ),
    };
    let art = item.poster();
    let (safe_title, safe_subtitle) = safe_lines(item, &title, &subtitle);
    CardData {
        id: item.id.clone(),
        kind: kind_str(item.kind),
        title,
        subtitle,
        safe_title,
        safe_subtitle,
        still: item.kind == ItemKind::Episode && art.is_some_and(|(id, _)| id == item.id),
        image_url: art.map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(POSTER_W), Some(tag))),
        backdrop_url: show_backdrop(client, item),
        logo_url: logo_url(client, item),
        progress: progress_of(item),
        started: item.resume_position_ticks() > 0,
        played: item.played(),
        unplayed: unplayed_count(item),
        favourite: is_favourite(item),
        score: String::new(),
        own_score: String::new(),
        of_hundred: false,
    }
}

/// A library grid's poster: its second line carries what the grid is
/// sorted by, so the order explains itself ("Added 3 days ago").
pub fn library_card(client: &Client, item: &Item, sort: &str, today: crate::dates::Date) -> CardData {
    let mut card = poster_card(client, item);
    if !matches!(item.kind, ItemKind::Movie | ItemKind::Series | ItemKind::Video | ItemKind::BoxSet) {
        return card;
    }
    let sorted_by = match sort {
        "added" => item.date_created.as_deref().and_then(date_of).map(|d| format!("Added {}", ago(d, today))),
        "released" => item.premiere_date.as_deref().and_then(date_of).map(crate::dates::long),
        "rating" => item.community_rating.filter(|r| *r > 0.0).map(|r| join(&[card.subtitle.clone(), format!("Rated {r:.1}")])),
        // A show's own play date doesn't move when an episode plays (the
        // sort uses the episodes'), so shows keep their years.
        "watched" if item.kind == ItemKind::Series => None,
        "watched" => Some(
            item.user_data
                .as_ref()
                .and_then(|u| u.last_played_date.as_deref())
                .and_then(date_of)
                .map(|d| format!("Watched {}", ago(d, today)))
                .unwrap_or_else(|| "Not watched yet".into()),
        ),
        _ => None,
    };
    if let Some(line) = sorted_by {
        card.subtitle = line;
    }
    card
}

/// The day of a Jellyfin date ("2023-03-12T10:20:30.0000000Z").
pub fn date_of(s: &str) -> Option<crate::dates::Date> {
    crate::dates::day_of(s)
}

/// "today", "3 days ago", "2 weeks ago", "5 months ago", or the month for
/// anything over a year back ("Mar 2021").
pub fn ago(day: crate::dates::Date, today: crate::dates::Date) -> String {
    let days = crate::dates::days_between(day, today);
    let n = |n: i64, unit: &str| if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") };
    match days {
        i64::MIN..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=6 => n(days, "day"),
        7..=29 => n(days / 7, "week"),
        30..=364 => n((days / 30).max(1), "month"),
        _ => day.strftime("%b %Y").to_string(),
    }
}

/// What is behind an episode's page until that has loaded: its show's backdrop,
/// or its poster if the item names none. Small, so it is there at once.
fn show_backdrop(client: &Client, item: &Item) -> Option<String> {
    let series = item.series_id.as_deref().filter(|_| item.kind == ItemKind::Episode)?;
    // The server names the nearest one, which can be the season's.
    let tag = item.parent_backdrop_image_tags.first().filter(|_| item.parent_backdrop_item_id.as_deref() == Some(series));
    tag.map(|tag| client.image_url(series, ImageType::Backdrop, Some(THUMB_W), Some(tag))).or_else(|| hero_poster_url(client, item))
}

/// Wide card (16:9) for Continue Watching / Next Up. One that is watched
/// again shows what is left of it, not that it was watched.
pub fn wide_card(client: &Client, item: &Item) -> CardData {
    let (title, subtitle) = match item.kind {
        // In progress: "S2 · E5 · 24 min left"; not started: "S2 · E6 · The Ferryman".
        ItemKind::Episode => (
            item.series_name.clone().unwrap_or_else(|| item.name.clone()),
            join(&[episode_code(item), time_left(item).unwrap_or_else(|| item.name.clone())]),
        ),
        _ => (
            item.name.clone(),
            time_left(item)
                .or_else(|| item.production_year.map(|y| y.to_string()))
                .unwrap_or_default(),
        ),
    };
    let art = item.thumb();
    let (safe_title, safe_subtitle) = safe_lines(item, &title, &subtitle);
    CardData {
        id: item.id.clone(),
        kind: kind_str(item.kind),
        title,
        subtitle,
        safe_title,
        safe_subtitle,
        still: item.kind == ItemKind::Episode && art.is_some_and(|(_, id, _)| id == item.id),
        image_url: art.map(|(kind, id, tag)| client.image_url(id, kind, Some(THUMB_W), Some(tag))),
        backdrop_url: show_backdrop(client, item),
        logo_url: logo_url(client, item),
        progress: resume_progress(item),
        started: item.resume_position_ticks() > 0,
        played: done_with(item),
        unplayed: 0,
        favourite: is_favourite(item),
        score: String::new(),
        own_score: String::new(),
        of_hundred: false,
    }
}

pub fn is_favourite(item: &Item) -> bool {
    item.user_data.as_ref().is_some_and(|u| u.is_favorite)
}

pub fn unplayed_count(item: &Item) -> i32 {
    if matches!(item.kind, ItemKind::Series | ItemKind::Season) {
        item.user_data
            .as_ref()
            .and_then(|u| u.unplayed_item_count)
            .unwrap_or(0) as i32
    } else {
        0
    }
}

pub fn join(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A search result's second line says what it is, so a film and a show of
/// the same name tell apart: "Movie · 2023", "Series · 2016".
pub fn search_subtitle(kind: &str, subtitle: &str) -> String {
    let what = match kind {
        "movie" => "Movie",
        "series" => "Series",
        _ => return subtitle.to_string(),
    };
    if subtitle.is_empty() { what.to_string() } else { format!("{what} · {subtitle}") }
}

/// What the top of Home shows about one item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeroData {
    pub id: String,
    #[serde(deserialize_with = "saved_kind")]
    pub kind: Kind,
    pub title: String,
    pub meta: String,
    pub safe_meta: String,
    pub overview: String,
    pub backdrop_url: Option<String>,
    /// The backdrop is the own picture of an episode that isn't started.
    pub still: bool,
    pub poster_url: Option<String>,
    /// The title as the picture it's known by, if the server has that.
    pub logo_url: Option<String>,
    pub progress: f32,
    /// It has a resume point, also if it was watched before, when `progress`
    /// is 0.
    pub resumes: bool,
}

/// The title as a picture, for the top of Home and of its own page.
pub fn logo_url(client: &Client, item: &Item) -> Option<String> {
    item.logo().map(|(id, tag)| client.image_url(id, ImageType::Logo, Some(LOGO_W), Some(tag)))
}

pub fn hero_from(client: &Client, item: &Item) -> HeroData {
    let (title, meta, safe_meta) = match item.kind {
        ItemKind::Episode => {
            let meta = |name: String| join(&[episode_code(item), name, time_left(item).unwrap_or_default()]);
            (
                item.series_name.clone().unwrap_or_else(|| item.name.clone()),
                meta(item.name.clone()),
                meta(safe_name(item)),
            )
        }
        // Its runtime is an episode's, and the server counts Specials as a season.
        ItemKind::Series => {
            let meta = join(&[year_range(item), genres_text(item)]);
            (item.name.clone(), meta.clone(), meta)
        }
        _ => {
            let meta = join(&[
                item.production_year.map(|y| y.to_string()).unwrap_or_default(),
                time_left(item)
                    .or_else(|| item.runtime_secs().map(format_duration))
                    .unwrap_or_default(),
            ]);
            (item.name.clone(), meta.clone(), meta)
        }
    };
    let art = wide_art(item);
    HeroData {
        id: item.id.clone(),
        kind: kind_str(item.kind),
        title,
        meta,
        safe_meta,
        overview: item.overview.clone().unwrap_or_default(),
        backdrop_url: art.map(|(kind, id, tag)| client.image_url(id, kind, Some(BACKDROP_W), Some(tag))),
        still: not_started(item) && art.is_some_and(|(_, id, _)| id == item.id),
        poster_url: hero_poster_url(client, item),
        logo_url: logo_url(client, item),
        // How much of a show was watched isn't where it goes on.
        progress: if item.kind == ItemKind::Series { 0.0 } else { resume_progress(item) },
        resumes: item.resume_position_ticks() > 0,
    }
}

/// Poster for the hero: the series poster for an episode (its own Primary
/// image is a 16:9 still), else the item's own poster.
fn hero_poster_url(client: &Client, item: &Item) -> Option<String> {
    let series = match (&item.series_id, &item.series_primary_image_tag) {
        (Some(id), Some(tag)) => Some((id.as_str(), tag.as_str())),
        _ => None,
    };
    let poster = if item.kind == ItemKind::Episode {
        series
    } else {
        item.poster()
    };
    poster.map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(POSTER_W), Some(tag)))
}

/// Backdrop, or failing that a wide thumbnail, for the hero.
fn wide_art(item: &Item) -> Option<(ImageType, &str, &str)> {
    item.backdrop().map(|(id, tag)| (ImageType::Backdrop, id, tag)).or_else(|| item.thumb())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pages_poster_is_known_from_its_card() {
        let device = jellyfin::DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "0".into() };
        let client = Client::new("http://server/jf", device).unwrap();
        let url = |kind, width| client.image_url("m", kind, Some(width), Some("tag"));
        assert_eq!(as_on_card(&url(ImageType::Primary, DETAILS_POSTER_W)), Some(url(ImageType::Primary, POSTER_W)));
        let item: Item = serde_json::from_str(r#"{"Id":"m","Type":"Movie","ImageTags":{"Primary":"tag"}}"#).unwrap();
        assert_eq!(page_poster(&client, &item), Some(url(ImageType::Primary, DETAILS_POSTER_W)));
        for other in [url(ImageType::Primary, POSTER_W), url(ImageType::Backdrop, DETAILS_POSTER_W), "https://image.tmdb.org/t/p/w500/a.jpg".into()] {
            assert_eq!(as_on_card(&other), None);
        }
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(42.0 * 60.0), "42 min");
        assert_eq!(format_duration(132.0 * 60.0), "2 h 12 min");
        assert_eq!(format_duration(10.0), "1 min");
        assert_eq!(format_clock(754.0), "12:34");
        assert_eq!(format_clock(3725.0), "1:02:05");
    }

    #[test]
    fn sort_lines_say_when() {
        let today = crate::dates::date(2026, 12, 21).unwrap();
        let d = |s: &str| date_of(s).unwrap();
        assert_eq!(ago(d("2026-12-21T08:00:00.0000000Z"), today), "today");
        assert_eq!(ago(d("2026-12-20T08:00:00Z"), today), "yesterday");
        assert_eq!(ago(d("2026-12-18"), today), "3 days ago");
        assert_eq!(ago(d("2026-12-14"), today), "1 week ago");
        assert_eq!(ago(d("2026-11-21"), today), "1 month ago");
        assert_eq!(ago(d("2025-03-02"), today), "Mar 2025");
        assert_eq!(date_of("2021"), None);
    }

    #[test]
    fn episode_codes() {
        let item = Item {
            parent_index_number: Some(2),
            index_number: Some(5),
            ..Default::default()
        };
        assert_eq!(episode_code(&item), "S2 · E5");
        assert_eq!(episode_code(&Item { parent_index_number: Some(0), ..item.clone() }), "Special 5");
        assert_eq!(join(&["a".into(), "".into(), "b".into()]), "a · b");
    }
}
