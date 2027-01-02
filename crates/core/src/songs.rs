//! "Songs": the openings and endings of an anime, by name, to copy or to look
//! for on Spotify and YouTube.
//!
//! The names come from AnimeThemes ([`trackers::animethemes`]), which is only
//! asked when someone opens Songs. It goes by AniList's ids, so what a title is
//! there is found as for tracking. It has next to no links to the songs
//! themselves: they are searched for by name and artist.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jellyfin::{Item, ItemKind};
use trackers::AppInfo;
use trackers::animethemes::{AnimeSongs, Client, Theme, ThemeKind};

use crate::again::note;
use crate::away::service_away;
use crate::lists::lists_library_error;
use crate::reuse::Reuse;
use crate::tracking::{self, Host};

/// Songs of an anime that still airs are added as they are heard.
const KEEP: Duration = Duration::from_secs(6 * 3600);
/// Soon asked again: AnimeThemes may learn of a new anime any day.
const KEEP_NOTHING: Duration = Duration::from_secs(10 * 60);

mod playing;

pub use playing::{Beside, Heard, SongCard, heard, heard_in_anime};

mod series;

pub use series::LastSeries;

const NAME: &str = "AnimeThemes";
const NO_LISTS: &str = "Couldn't load the lists that say which anime this is. Try again in a moment.";
const NO_MATCH: &str = "Kuragari doesn't know which anime on AniList this is. Fix match on its page can help.";

/// Whose songs.
#[derive(Debug, Clone)]
pub enum Of {
    /// A movie in the library.
    Movie(Box<Item>),
    /// A season of a series in the library, by its id; `None` for all it has.
    Season { series: Box<Item>, season: Option<String> },
    /// An episode or movie that plays.
    Playing(Box<Item>),
    /// An entry on AniList, for a title the library lacks.
    Entry(u64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    /// "In this episode", or "" when there is only one.
    pub heading: String,
    pub songs: Vec<Song>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Song {
    /// "Opening 1"
    pub label: String,
    /// "Episodes 1–14", or "" when that isn't known.
    pub episodes: String,
    pub title: String,
    /// "Sora Amamiya, Rika Mayama", or "" when that isn't known.
    pub artist: String,
    /// What Copy copies: "Skyreach - Sora Amamiya".
    pub copy: String,
    /// The searches for it. `spotify_app`: in Spotify's own app.
    pub spotify: String,
    pub spotify_app: String,
    pub youtube: String,
}

impl Song {
    /// "Haru · Yorushika", for the player.
    pub fn name(&self) -> String {
        if self.artist.is_empty() { self.title.clone() } else { format!("{} · {}", self.title, self.artist) }
    }
}

/// The entries on AniList a title is, each with the numbers its episodes have there.
type Places = Vec<(u64, Vec<u32>)>;

/// The entry on AniList among those of a title the library lacks ("al:154587").
/// AnimeThemes can't be asked for an anime that only MyAnimeList has.
pub fn entry<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<u64> {
    let on_anilist = |id: &str| id.strip_prefix("al:")?.parse().ok().filter(|id| trackers::anilist::mal_only(*id).is_none());
    ids.into_iter().find_map(on_anilist)
}

fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let base = std::env::var("KURAGARI_ANIMETHEMES_URL").unwrap_or_else(|_| trackers::animethemes::DEFAULT_BASE_URL.into());
        Client::at(&AppInfo::default(), &base)
    })
}

fn kept() -> &'static Reuse<Vec<u64>, Arc<Vec<AnimeSongs>>> {
    static KEPT: OnceLock<Reuse<Vec<u64>, Arc<Vec<AnimeSongs>>>> = OnceLock::new();
    KEPT.get_or_init(Reuse::default)
}

/// The songs, or why they can't be shown. Empty when none are known.
/// `device`: see [`crate::errors`].
pub async fn find(app: &Arc<impl Host>, of: &Of, device: &str) -> Result<Vec<Section>, String> {
    let (found, places, split) = look_up(app, of, &LastSeries::default(), device).await?;
    Ok(sections(&found, &places, split))
}

type Found = (Arc<Vec<AnimeSongs>>, Places, Split);

async fn look_up(app: &Arc<impl Host>, of: &Of, last: &LastSeries, device: &str) -> Result<Found, String> {
    let library = |e: jellyfin::Error| lists_library_error(&e, device);
    let mapper = async || tracking::anime_mapper(app).await.ok_or_else(|| NO_LISTS.to_owned());
    let mut split = Split::None;
    let places: Places = match of {
        Of::Entry(id) => vec![(*id, Vec::new())],
        Of::Movie(movie) => movie_places(app, movie).await?,
        Of::Playing(movie) if movie.kind == ItemKind::Movie => movie_places(app, movie).await?,
        Of::Playing(episode) => {
            let (Some(jf), Some(series)) = (app.jf(), episode.series_id.as_deref()) else { return Ok(Found::default()) };
            let (series, episodes) = last.whole(&jf, series).await.map_err(library)?;
            split = Split::Episode;
            places(&mapper().await?, &series, &episodes, |e| e.id == episode.id)
        }
        Of::Season { series, season } => {
            let Some(jf) = app.jf() else { return Ok(Found::default()) };
            let episodes = jf.episodes(&series.id, None).await.map_err(library)?;
            let mapper = mapper().await?;
            let places = places(&mapper, series, &episodes, |e| season.is_none() || e.season_id == *season);
            // An entry of many seasons, such as One Piece's, has the songs of all.
            let long = |(id, _): &(u64, Vec<u32>)| u32::try_from(*id).is_ok_and(|id| mapper.spans_seasons(id));
            if season.is_some() && places.iter().any(long) {
                split = Split::Season;
            }
            places
        }
    };
    if places.is_empty() {
        return Err(NO_MATCH.into());
    }
    let ids: Vec<u64> = places.iter().map(|(id, _)| *id).collect();
    let keep = |found: &Arc<Vec<AnimeSongs>>| if found.iter().any(|a| !a.themes.is_empty()) { KEEP } else { KEEP_NOTHING };
    let found = kept().get(ids.clone(), keep, async { client().songs(&ids).await.map(Arc::new) }).await.map_err(|e| failed(&e, device))?;
    Ok((found, places, split))
}

fn failed(e: &trackers::Error, device: &str) -> String {
    note(e);
    match e {
        trackers::Error::RateLimited { .. } => format!("{NAME} is busy right now. Try again in a minute."),
        e if e.is_away() => service_away(NAME, e.by_proxy(), device),
        other => {
            log::warn!("songs: {other}");
            format!("{NAME} sent back an error. Try again in a moment.")
        }
    }
}

async fn movie_places(app: &Arc<impl Host>, movie: &Item) -> Result<Places, String> {
    match tracking::anilist_id_of(app, movie, None).await {
        Some(id) => Ok(vec![(id, Vec::new())]),
        // Unknown only if the lists could be asked.
        None => tracking::anime_mapper(app).await.map(|_| Places::new()).ok_or_else(|| NO_LISTS.into()),
    }
}

/// Where the `wanted` episodes are, the entries in the order they come.
fn places(mapper: &animemap::Mapper, series: &Item, episodes: &[Item], wanted: impl Fn(&Item) -> bool) -> Places {
    let mut found = Places::new();
    for e in episodes.iter().filter(|e| e.kind == ItemKind::Episode && wanted(e)) {
        let Some((id, last)) = tracking::anilist_place(mapper, e, series, episodes, |_| true) else { continue };
        // A file with several episodes goes by its last.
        let more = tracking::episode_span(e).map_or(0, |(first, last)| last - first);
        let numbers = last.saturating_sub(more).max(1)..=last;
        match found.iter_mut().find(|(known, _)| *known == id) {
            Some((_, all)) => all.extend(numbers),
            None => found.push((id, numbers.collect())),
        }
    }
    found
}

/// Which songs come first, under a heading of their own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Split {
    #[default]
    None,
    /// Those heard in the episode that plays.
    Episode,
    /// Those heard in the season that is picked.
    Season,
}

fn sections(found: &[AnimeSongs], places: &Places, split: Split) -> Vec<Section> {
    let mut sections = Vec::new();
    let (mut here, mut other) = (Vec::new(), Vec::new());
    let several = found.iter().filter(|a| !a.themes.is_empty()).count() > 1;
    for anime in found {
        let numbers = places.iter().find(|(id, _)| *id == anime.anilist_id).map(|(_, n)| n.as_slice()).unwrap_or_default();
        let mut songs = Vec::new();
        for (theme, heard) in merged(&anime.themes) {
            let song = song(theme, &heard, &anime.title);
            if split != Split::None {
                // Most have one opening and one ending, all the way through.
                let is_here = !numbers.is_empty()
                    && if heard.is_empty() { theme.kind != ThemeKind::Insert } else { numbers.iter().any(|n| heard.iter().any(|r| r.has(*n))) };
                let list = if is_here { &mut here } else { &mut other };
                list.push(song);
            } else {
                songs.push(song);
            }
        }
        if !songs.is_empty() {
            sections.push(Section { heading: if several { anime.title.clone() } else { String::new() }, songs });
        }
    }
    if here.is_empty() || other.is_empty() {
        here.append(&mut other);
        if !here.is_empty() {
            sections.push(Section { heading: String::new(), songs: here });
        }
    } else {
        let heading = if split == Split::Episode { "In this episode" } else { "In this season" };
        sections.push(Section { heading: heading.into(), songs: here });
        sections.push(Section { heading: "Other songs".into(), songs: other });
    }
    sections
}

/// Episodes in a row; without an end while more may come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    from: u32,
    to: Option<u32>,
}

impl Run {
    fn has(self, n: u32) -> bool {
        n >= self.from && self.to.is_none_or(|to| n <= to)
    }
}

/// "1, 3-5, 13-". Nothing if a part of it can't be read, rather than a wrong half.
fn runs(texts: &[String]) -> Vec<Run> {
    let part = |p: &str| {
        let p = p.trim();
        let (from, to) = p.split_once('-').map_or((p, p), |(from, to)| (from.trim(), to.trim()));
        let run = Run { from: from.parse().ok()?, to: if to.is_empty() { None } else { Some(to.parse().ok()?) } };
        run.to.is_none_or(|to| to >= run.from).then_some(run)
    };
    let all: Option<Vec<Run>> = texts.iter().flat_map(|t| t.split(',')).map(part).collect();
    let mut all = all.unwrap_or_default();
    all.sort();
    let mut joined: Vec<Run> = Vec::new();
    for run in all {
        match joined.last_mut() {
            Some(last) if last.to.is_none_or(|to| run.from <= to.saturating_add(1)) => {
                last.to = last.to.zip(run.to).map(|(a, b)| a.max(b));
            }
            _ => joined.push(run),
        }
    }
    joined
}

/// "Episodes 1–4, 6–12", "From episode 13". No line ends within "6–12".
fn episodes_text(runs: &[Run]) -> String {
    let one = |r: &Run| match r.to {
        Some(to) if to == r.from => to.to_string(),
        Some(to) => format!("{}\u{2060}–\u{2060}{to}", r.from),
        None => format!("{} on", r.from),
    };
    match runs {
        [] => String::new(),
        [Run { from, to: None }] => format!("From episode {from}"),
        [Run { from, to: Some(to) }] if from == to => format!("Episode {from}"),
        all => format!("Episodes {}", all.iter().map(one).collect::<Vec<_>>().join(", ")),
    }
}

/// Each song once, openings first, with when it is heard. AnimeThemes lists one
/// again that comes back later or was cut differently.
fn merged(themes: &[Theme]) -> Vec<(&Theme, Vec<Run>)> {
    let mut all: Vec<(&Theme, Vec<String>)> = Vec::new();
    for t in themes {
        let same = |k: &Theme| k.kind == t.kind && k.group == t.group && k.title == t.title && k.artists == t.artists;
        match all.iter_mut().find(|(k, _)| same(k)) {
            Some((_, heard)) => heard.extend(t.episodes.iter().cloned()),
            None => all.push((t, t.episodes.clone())),
        }
    }
    let kind = |t: &Theme| match t.kind {
        ThemeKind::Opening => 0,
        ThemeKind::Ending => 1,
        ThemeKind::Insert => 2,
    };
    all.sort_by_key(|(t, _)| (t.group.is_some(), kind(t), t.number));
    all.into_iter().map(|(t, heard)| (t, runs(&heard))).collect()
}

fn song(t: &Theme, heard: &[Run], anime: &str) -> Song {
    let kind = match t.kind {
        ThemeKind::Opening => "Opening",
        ThemeKind::Ending => "Ending",
        ThemeKind::Insert => "Insert song",
    };
    let mut label = t.number.map_or(kind.to_owned(), |n| format!("{kind} {n}"));
    if let Some(group) = &t.group {
        label = format!("{label} · {group}");
    }
    let artist = t.artists.join(", ");
    // All of a long cast would find nothing.
    let search = encoded(&format!("{} {}", t.title, t.artists.first().map_or(anime, String::as_str)));
    Song {
        label,
        episodes: episodes_text(heard),
        copy: if artist.is_empty() { t.title.clone() } else { format!("{} - {artist}", t.title) },
        title: t.title.clone(),
        artist,
        spotify: format!("https://open.spotify.com/search/{search}"),
        spotify_app: format!("spotify:search:{search}"),
        youtube: format!("https://www.youtube.com/results?search_query={search}"),
    }
}

/// For any part of an address.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.trim().bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(kind: ThemeKind, number: Option<u32>, title: &str, artists: &[&str], episodes: &[&str]) -> Theme {
        let own = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect();
        Theme { kind, number, group: None, episodes: own(episodes), title: title.into(), artists: own(artists) }
    }

    fn anime(id: u64, title: &str, themes: Vec<Theme>) -> AnimeSongs {
        AnimeSongs { anilist_id: id, title: title.into(), themes }
    }

    fn text(episodes: &[&str]) -> String {
        episodes_text(&runs(&episodes.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()))
    }

    #[test]
    fn a_title_the_library_lacks_is_known_by_its_entry_on_anilist() {
        assert_eq!(entry(["al:154587"]), Some(154587));
        assert_eq!(entry(["sk:anime:9", "", "al:154587"]), Some(154587));
        // The last is only on MyAnimeList.
        for id in ["sk:tv:9", "", "al:", "al:1000052991"] {
            assert_eq!(entry([id]), None, "{id}");
        }
    }

    #[test]
    fn says_when_a_song_is_heard() {
        assert_eq!(text(&["1-14"]), "Episodes 1\u{2060}–\u{2060}14");
        assert_eq!(text(&["7"]), "Episode 7");
        assert_eq!(text(&["13-"]), "From episode 13");
        assert_eq!(text(&["1-3, 5-12"]), "Episodes 1\u{2060}–\u{2060}3, 5\u{2060}–\u{2060}12");
        assert_eq!(text(&["1157-1162, 1164-"]), "Episodes 1157\u{2060}–\u{2060}1162, 1164 on");
        // Two cuts of one song.
        assert_eq!(text(&["6-", "1-4", "5"]), "From episode 1");
        for unknown in [&[][..], &["TV"], &["1-4, ?"], &["9-2"], &["-3"]] {
            assert_eq!(text(unknown), "", "{unknown:?}");
        }
    }

    #[test]
    fn a_song_can_be_copied_and_searched_for() {
        let known = song(&theme(ThemeKind::Opening, Some(1), "Yuusha & Co", &["YOASOBI", "Ado"], &[]), &[], "Frieren");
        assert_eq!((known.label.as_str(), known.artist.as_str(), known.copy.as_str()), ("Opening 1", "YOASOBI, Ado", "Yuusha & Co - YOASOBI, Ado"));
        assert_eq!(known.spotify, "https://open.spotify.com/search/Yuusha%20%26%20Co%20YOASOBI");
        // Without an artist, the anime narrows it down.
        let unsung = song(&theme(ThemeKind::Ending, None, "勇者/?", &[], &[]), &[], "Frieren");
        assert_eq!((unsung.label.as_str(), unsung.copy.as_str()), ("Ending", "勇者/?"));
        assert_eq!(unsung.youtube, "https://www.youtube.com/results?search_query=%E5%8B%87%E8%80%85%2F%3F%20Frieren");
    }

    #[test]
    fn songs_of_the_episode_come_first() {
        let found = [anime(1, "A", vec![
            theme(ThemeKind::Ending, Some(1), "E", &[], &["1-12"]),
            theme(ThemeKind::Opening, Some(1), "O1", &[], &["1-6"]),
            theme(ThemeKind::Opening, Some(2), "O2", &[], &["7-"]),
        ])];
        let said = |places: Places, split| {
            let titles = |s: Section| (s.heading, s.songs.into_iter().map(|s| s.title).collect::<Vec<_>>().join(" "));
            sections(&found, &places, split).into_iter().map(titles).collect::<Vec<_>>()
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(said(vec![(1, vec![8])], Split::Episode), [pair("In this episode", "O2 E"), pair("Other songs", "O1")]);
        assert_eq!(said(vec![(1, (1..=12).collect())], Split::Season), [pair("", "O1 O2 E")]);
        // Where it is isn't known: all of them, without a heading.
        assert_eq!(said(vec![(1, Vec::new())], Split::Episode), [pair("", "O1 O2 E")]);
        assert_eq!(said(vec![(1, Vec::new())], Split::None), [pair("", "O1 O2 E")]);
    }

    #[test]
    fn an_opening_without_episodes_is_taken_as_heard() {
        let found = [anime(1, "A", vec![
            theme(ThemeKind::Opening, Some(1), "O1", &[], &["1-12"]),
            theme(ThemeKind::Opening, Some(2), "O2", &[], &["13-24"]),
            theme(ThemeKind::Ending, None, "E", &[], &[]),
            theme(ThemeKind::Insert, None, "I", &[], &[]),
        ])];
        let said = |numbers| sections(&found, &vec![(1, numbers)], Split::Episode).into_iter().map(|s| s.songs.into_iter().map(|s| s.title).collect::<String>()).collect::<Vec<_>>();
        assert_eq!(said(vec![3]), ["O1E", "O2I"]);
        assert_eq!(said(Vec::new()), ["O1O2EI"]);
    }

    #[test]
    fn entries_of_one_season_keep_apart_and_songs_come_once() {
        let twice = vec![theme(ThemeKind::Ending, Some(1), "E", &["X"], &["1-3"]), theme(ThemeKind::Ending, Some(3), "E", &["X"], &["9"])];
        let found = [anime(1, "Part 1", twice), anime(2, "Nothing", Vec::new()), anime(3, "Part 2", vec![theme(ThemeKind::Opening, None, "O", &[], &[])])];
        let all = sections(&found, &Vec::new(), Split::None);
        assert_eq!(all.iter().map(|s| s.heading.as_str()).collect::<Vec<_>>(), ["Part 1", "Part 2"]);
        assert_eq!(all[0].songs.iter().map(|s| (s.label.as_str(), s.episodes.as_str())).collect::<Vec<_>>(), [("Ending 1", "Episodes 1\u{2060}–\u{2060}3, 9")]);
        assert_eq!(sections(&[], &Vec::new(), Split::Episode), []);
    }
}
