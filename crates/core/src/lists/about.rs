//! What the page of a title that the library lacks says about it, from
//! AniList or Simkl.

use trackers::anilist::{AnimePage, FuzzyDate, NextAiring, StreamLink, mal_only};
use trackers::simkl::{Catalog, TitlePage};

use super::{EntryId, is_movie};
use crate::based_on::{BASED_ON, BasedOn};
use crate::cards::format_duration;
use crate::dates;
use crate::romanized::{japanese, other_titles};
use crate::tracking::score_text;

/// The page's text and links, ready to show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct About {
    /// Whose words they are, and where that is on the web.
    pub service: &'static str,
    pub url: String,
    /// "2020 · TV · 24 episodes · ★ 8.7"
    pub meta: String,
    pub overview: String,
    pub banner: Option<String>,
    pub genres: Vec<String>,
    /// "Studio" and "MAPPA".
    pub facts: Vec<(String, String)>,
    /// Its page on the web, or "".
    pub trailer: String,
    pub next: Option<NextAiring>,
    pub streams: Vec<StreamLink>,
    /// Characters, who voices them in Japanese, and their pictures.
    pub faces: Vec<(String, String, Option<String>)>,
    pub based_on: Option<BasedOn>,
}

// ----- Wording -------------------------------------------------------------------------

/// "MANGA" -> "Manga", "LIGHT_NOVEL" -> "Light novel".
pub(crate) fn plain(name: &str) -> String {
    let lower = name.replace('_', " ").to_lowercase();
    let mut c = lower.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub fn format_name(format: &str) -> String {
    match format {
        "TV" | "OVA" | "ONA" => format.to_owned(),
        "TV_SHORT" => "TV short".to_owned(),
        "MUSIC" => "Music video".to_owned(),
        other => plain(other),
    }
}

pub fn relation_name(relation: &str) -> String {
    match relation {
        "SIDE_STORY" => "Side story".to_owned(),
        "SPIN_OFF" => "Spin-off".to_owned(),
        "ALTERNATIVE" => "Alternative".to_owned(),
        "PARENT" => "Main story".to_owned(),
        "CHARACTER" => "Same characters".to_owned(),
        "CONTAINS" => "Includes".to_owned(),
        "OTHER" => "Related".to_owned(),
        other => plain(other),
    }
}

/// The story's own order first, loose links last.
pub fn relation_rank(relation: &str) -> usize {
    ["PREQUEL", "SEQUEL", "PARENT", "SIDE_STORY", "SPIN_OFF", "ALTERNATIVE", "SUMMARY", "COMPILATION", "CONTAINS"]
        .iter()
        .position(|r| *r == relation)
        .unwrap_or(usize::MAX)
}

/// "3 Oct 2026", "Oct 2026" or "2026", as far as it is known.
fn date(d: &FuzzyDate) -> Option<String> {
    let year = d.year?;
    let month = d.month.and_then(|m| dates::date(year, m, d.day.unwrap_or(1)));
    Some(match (month, d.day) {
        (Some(at), Some(_)) => dates::long(at),
        (Some(at), None) => at.strftime("%b %Y").to_string(),
        _ => year.to_string(),
    })
}

/// 81234 -> "81,234", for how many there are. An episode's number stays plain:
/// "Ep 1071 of 1122".
pub fn thousands(n: impl std::fmt::Display) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn airing_name(status: &str) -> Option<&'static str> {
    Some(match status {
        "RELEASING" => "Airing",
        "NOT_YET_RELEASED" => "Upcoming",
        "CANCELLED" => "Cancelled",
        "HIATUS" => "On hiatus",
        _ => return None,
    })
}

/// A relation of Simkl's as AniList writes it: "side story" is "SIDE_STORY".
pub fn simkl_relation(relation: &str) -> String {
    relation.to_uppercase().replace([' ', '-'], "_")
}

/// "2019-04-06" (or a time on that day) -> "6 Apr 2019".
pub fn day(date: Option<&str>) -> Option<String> {
    dates::day_of(date?).map(dates::long)
}

pub fn plural(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn minutes(n: Option<u32>) -> Option<String> {
    n.map(|m| format_duration(f64::from(m) * 60.0))
}

/// "★ 8.7"; nothing for a title nobody rated.
pub fn stars(score: Option<f64>) -> Option<String> {
    score.filter(|s| *s > 0.0).map(|s| format!("★ {s:.1}"))
}

pub fn dots(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn facts<const N: usize>(rows: [(&str, Option<String>); N]) -> Vec<(String, String)> {
    rows.into_iter().filter_map(|(l, v)| Some((l.to_owned(), v.filter(|v| !v.is_empty())?))).collect()
}

/// No blank lines: the head shows three lines, and they'd be one.
pub fn overview(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// "Movie", "Series", or an anime's format as the AniList pages name it.
pub fn kind_name(catalog: Catalog, anime_type: Option<&str>) -> String {
    match (catalog, anime_type) {
        (Catalog::Movie, _) => "Movie".to_owned(),
        (Catalog::Tv, _) | (_, None) => "Series".to_owned(),
        (Catalog::Anime, Some(t)) => format_name(&t.to_uppercase().replace(' ', "_")),
    }
}

// ----- What the services say ------------------------------------------------------------

/// What AniList says of an anime, or MyAnimeList of one that only it has.
pub fn of_anilist(p: &AnimePage) -> About {
    let m = &p.found.media;
    let (service, score_on, most) =
        if mal_only(m.id).is_some() { ("MyAnimeList", "Score on MyAnimeList", 10) } else { ("AniList", "Score on AniList", 100) };
    let score = m.average_score.map(|s| format!("★ {}", score_text(service, s)));
    let episodes = m.episodes.filter(|n| *n > 0 && !m.is_movie());
    let minutes = p.duration.map(|d| format_duration(f64::from(d) * 60.0));
    let meta = [
        m.year().map(|y| y.to_string()),
        m.format.as_deref().map(format_name),
        m.status.as_deref().and_then(airing_name).map(str::to_owned),
        episodes.map(|n| if n == 1 { "1 episode".to_owned() } else { format!("{} episodes", thousands(n)) }),
        if m.is_movie() { minutes.clone() } else { None },
        score.clone(),
    ];

    let title = m.title.display().unwrap_or_default();
    let names: Vec<&str> = [&m.title.romaji, &m.title.english, &m.title.native].into_iter().filter_map(|t| t.as_deref()).collect();
    let also = other_titles(title, &names, m.title.native.as_deref(), m.title.romaji.as_deref(), 4);
    let aired = match (m.start_date.as_ref().and_then(date), p.end_date.as_ref().and_then(date)) {
        (Some(from), Some(to)) if from != to => Some(format!("{from} to {to}")),
        (Some(from), None) if m.status.as_deref() == Some("RELEASING") => Some(format!("Since {from}")),
        (Some(from), _) => Some(from),
        _ => None,
    };
    // The season's own year: a winter show can start in late December.
    let season = p.season.as_deref().map(plain).and_then(|s| Some(format!("{s} {}", m.season_year.or(m.year())?)));
    let based_on = p.source.as_ref().and_then(BasedOn::of_anime);
    let facts = [
        ("Studio", Some(p.studios.join(", "))),
        ("Season", season),
        (if m.is_movie() { "Released" } else { "Aired" }, aired),
        ("Episode length", minutes.filter(|_| !m.is_movie())),
        (BASED_ON, based_on.as_ref().map(BasedOn::fact)),
        (score_on, score.map(|s| format!("{s}/{most}")).map(|s| if p.popularity > 0 { format!("{s} · on {} lists", thousands(p.popularity)) } else { s })),
        ("Also known as", Some(also)),
        ("Tags", Some(p.tags.iter().take(5).cloned().collect::<Vec<_>>().join(", "))),
    ];
    About {
        service,
        url: EntryId::AniList(m.id).url(),
        meta: meta.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        // No blank lines: the head shows three lines, and they'd be one.
        overview: p.description.replace("\n\n", "\n"),
        banner: p.banner.clone(),
        genres: p.genres.clone(),
        facts: facts.into_iter().filter_map(|(l, v)| Some((l.to_owned(), v.filter(|v| !v.is_empty())?))).collect(),
        trailer: p.trailer.clone().unwrap_or_default(),
        next: p.next,
        streams: p.streams.clone(),
        faces: p.characters.iter().map(|c| (c.name.clone(), c.voice.clone().unwrap_or_default(), c.image.clone())).collect(),
        based_on,
    }
}

/// What Simkl says of a title. `next`: its next episode, if someone else
/// knows. `genres_apart`: they aren't one of the facts.
pub fn of_simkl(p: &TitlePage, next: Option<String>, genres_apart: bool) -> About {
    let movie = is_movie(p.catalog, p.anime_type.as_deref());
    let score = stars(p.rating.map(|r| r.0));
    let length = minutes(p.runtime);
    let aired = match (day(p.released.as_deref()), day(p.last_aired.as_deref())) {
        (Some(from), Some(to)) if from != to && !movie && p.status.as_deref() == Some("ended") => Some(format!("{from} to {to}")),
        (Some(from), _) if p.status.as_deref() == Some("airing") => Some(format!("Since {from}")),
        (from, _) => from,
    };
    let names: Vec<&str> = p.other_titles.iter().map(String::as_str).collect();
    // Films and shows from anywhere have a Japanese name on Simkl.
    let original = japanese(&names).filter(|_| p.catalog == Catalog::Anime);
    let also = other_titles(&p.title, &names, original, None, 4);
    About {
        service: "Simkl",
        genres: if genres_apart { p.genres.clone() } else { Vec::new() },
        url: p.web_url(),
        meta: dots([
            p.year.map(|y| y.to_string()),
            Some(kind_name(p.catalog, p.anime_type.as_deref())),
            match p.status.as_deref() {
                Some("airing") => Some("Airing".into()),
                Some("tba") => Some("Upcoming".into()),
                _ => None,
            },
            p.certification.clone(),
            if movie { length.clone() } else { p.episodes.map(|n| plural(n, "episode")) },
            score.clone(),
        ]),
        overview: overview(&p.overview),
        banner: p.fanart_url(),
        facts: facts([
            ("Director", p.director.clone()),
            ("Studio", Some(p.studios.iter().take(2).cloned().collect::<Vec<_>>().join(", "))),
            ("Network", p.network.clone()),
            ("Season", p.season.clone()),
            (if movie { "Released" } else { "Aired" }, aired),
            ("Next episode", next),
            ("Episode length", length.filter(|_| !movie)),
            ("Genres", Some(p.genres.join(", ")).filter(|_| !genres_apart)),
            (
                "Score on Simkl",
                score.map(|s| match p.rating.map_or(0, |r| r.1) {
                    0 => s,
                    1 => format!("{s} · 1 vote"),
                    n => format!("{s} · {} votes", thousands(n)),
                }),
            ),
            ("Also known as", Some(also)),
        ]),
        trailer: p.trailer.as_deref().map(|y| format!("https://www.youtube.com/watch?v={y}")).unwrap_or_default(),
        ..About::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wording() {
        assert_eq!((plain("LIGHT_NOVEL").as_str(), format_name("TV_SHORT").as_str()), ("Light novel", "TV short"));
        assert_eq!((relation_name("SEQUEL").as_str(), relation_name("SPIN_OFF").as_str()), ("Sequel", "Spin-off"));
        assert_eq!((thousands(81_234).as_str(), thousands(999).as_str(), thousands(1_000_000).as_str()), ("81,234", "999", "1,000,000"));
        let d = |year, month, day| FuzzyDate { year, month, day };
        assert_eq!(date(&d(Some(2026), Some(10), Some(3))).as_deref(), Some("3 Oct 2026"));
        assert_eq!(date(&d(Some(2026), Some(10), None)).as_deref(), Some("Oct 2026"));
        assert_eq!(date(&d(Some(2026), None, None)).as_deref(), Some("2026"));
        assert_eq!(date(&d(None, Some(1), None)), None);
    }

    #[test]
    fn the_story_comes_before_loose_links() {
        let mut r = vec!["CHARACTER", "SIDE_STORY", "SEQUEL", "PREQUEL"];
        r.sort_by_key(|r| relation_rank(r));
        assert_eq!(r, ["PREQUEL", "SEQUEL", "SIDE_STORY", "CHARACTER"]);
    }
}
