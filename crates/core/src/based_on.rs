//! What a title was made from: the manga or novel with its score on AniList
//! for anime, and at least what kind of work it is for the rest, as far as
//! TMDB's keywords say so.

use trackers::anilist::{Source, Work};

use crate::lists::about::plain;
use crate::tracking::{Service, connected_services, score_text};

/// Its line in a title's details.
pub const BASED_ON: &str = "Based on";
/// The lines it stands behind there.
const AFTER: [&str; 2] = ["Studio", "Network"];
/// What TMDB's keywords about it start with.
const KEYWORD: &str = "based on ";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BasedOn {
    /// "comic", "light-novel", "book", "game" or "work" for any other. ""
    /// for what only the details say: an original or a true story.
    pub icon: &'static str,
    /// "Manga", "Light novel", "Book"
    pub kind: String,
    /// Everyone's average on AniList, out of 100, or "".
    pub score: String,
    /// The work's own title, or "".
    pub title: String,
    /// The work's page on [`BasedOn::site`], or "".
    pub url: String,
    /// "AniList" or "MyAnimeList", or "" without a page.
    pub site: &'static str,
}

/// As [`BasedOn::icon`], for a kind such as "Manga".
pub fn icon(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    let is = |words: &[&str]| words.iter().any(|w| kind.contains(w));
    if is(&["game", "visual novel"]) {
        "game"
    } else if is(&["manga", "manhwa", "manhua", "comic", "webtoon", "doujinshi", "graphic novel"]) {
        "comic"
    } else if is(&["light novel", "web novel"]) {
        "light-novel"
    } else if is(&["novel", "book", "short story", "memoir"]) {
        "book"
    } else if kind.is_empty() || is(&["original", "true ", "actual ", "real ", "real-life", "historical "]) {
        ""
    } else {
        "work"
    }
}

/// What the work is. Its own format counts for more than what AniList calls
/// the source: the score is the work's.
fn kind_of(source: &Source) -> String {
    let named = source.kind.as_str();
    let Some(work) = &source.work else { return plain(named) };
    match (work.format.as_str(), work.country.as_str()) {
        ("NOVEL", _) => plain(if named.ends_with("NOVEL") { named } else { "NOVEL" }),
        (_, "KR") => "Manhwa".into(),
        (_, "CN" | "TW" | "HK") => "Manhua".into(),
        _ if ["COMIC", "DOUJINSHI", "PICTURE_BOOK"].contains(&named) => plain(named),
        _ => "Manga".into(),
    }
}

/// The work's page and the site it is on.
fn page_of(work: &Work, on_mal: bool) -> Option<(String, &'static str)> {
    let mal = on_mal.then_some((&work.mal_url, Service::MyAnimeList));
    let pages = mal.into_iter().chain([(&work.url, Service::AniList)]);
    pages.into_iter().find(|(url, _)| !url.is_empty()).map(|(url, s)| (url.clone(), s.name()))
}

impl BasedOn {
    /// What AniList or MyAnimeList says of an anime. "Other" alone says
    /// nothing, and the server's keywords may know more.
    pub fn of_anime(source: &Source) -> Option<BasedOn> {
        let connected = connected_services();
        Self::of_anime_for(source, connected.mal && !connected.anilist)
    }

    /// `on_mal`: the user has MyAnimeList and not AniList. The work's page is
    /// then the one there, if it's known. Its score is always AniList's.
    fn of_anime_for(source: &Source, on_mal: bool) -> Option<BasedOn> {
        let kind = kind_of(source);
        let (title, score) = source.work.as_ref().map(|w| (w.title.clone(), w.score.map(|s| score_text("AniList", s)).unwrap_or_default())).unwrap_or_default();
        let (url, site) = source.work.as_ref().and_then(|w| page_of(w, on_mal)).unwrap_or_default();
        (!kind.is_empty() && kind != "Other").then(|| BasedOn { icon: icon(&kind), kind, score, title, url, site })
    }

    /// What TMDB's keywords say of any title: "based on novel or book".
    /// Jellyfin has them as tags. The work itself isn't among them.
    pub fn of_keywords(keywords: &[String]) -> Option<BasedOn> {
        let named = keywords.iter().filter_map(|k| {
            let k = k.trim().to_lowercase();
            let of = k.strip_prefix(KEYWORD)?;
            let of = ["a ", "an ", "the "].iter().find_map(|the| of.strip_prefix(the)).unwrap_or(of);
            let kind = match of {
                "novel or book" => "Book".into(),
                "webcomic or webtoon" => "Webcomic".into(),
                "memoir or autobiography" => "Memoir".into(),
                of => plain(of),
            };
            (!kind.is_empty()).then(|| BasedOn { icon: icon(&kind), kind, ..BasedOn::default() })
        });
        // A work before "true story".
        named.min_by_key(|b| b.icon.is_empty())
    }

    /// "Manga · ★ 87/100 on AniList · Frieren", for its line in the details.
    /// The title comes last: it can be too long for the line.
    pub fn fact(&self) -> String {
        if self.kind == "Original" {
            return "Original story".into();
        }
        let score = if self.score.is_empty() { String::new() } else { format!("★ {}/100 on AniList", self.score) };
        crate::cards::join(&[self.kind.clone(), score, self.title.clone()])
    }

    /// "Based on the manga Frieren", for a tooltip or a screen reader. Only
    /// of one with an icon.
    pub fn said(&self) -> String {
        let kind = self.kind.to_lowercase();
        if !self.title.is_empty() {
            format!("Based on the {kind} {}", self.title)
        } else if self.icon == "work" {
            // "Live action" and "Myths, legends or folklore" take no "a".
            format!("Based on: {kind}")
        } else {
            format!("Based on a {kind}")
        }
    }
}

/// Puts the line about it among a title's details, in place of an older one.
/// `label`: a line's name.
pub fn place<T>(facts: &mut Vec<T>, label: impl Fn(&T) -> &str, line: Option<T>) {
    facts.retain(|f| label(f) != BASED_ON);
    if let Some(line) = line {
        let at = facts.iter().rposition(|f| AFTER.contains(&label(f))).map_or(facts.len(), |i| i + 1);
        facts.insert(at, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anime(kind: &str, work: Option<(&str, &str, Option<u32>)>) -> BasedOn {
        let work = work.map(|(format, country, score)| Work { url: "https://anilist.co/manga/1".into(), mal_url: String::new(), title: "Frieren".into(), format: format.into(), country: country.into(), score });
        BasedOn::of_anime_for(&Source { kind: kind.into(), work }, false).unwrap()
    }

    #[test]
    fn an_anime_names_the_work_and_its_score() {
        let manga = anime("MANGA", Some(("MANGA", "JP", Some(87))));
        assert_eq!((manga.icon, manga.kind.as_str(), manga.score.as_str()), ("comic", "Manga", "87"));
        assert_eq!(manga.fact(), "Manga · ★ 87/100 on AniList · Frieren");
        assert_eq!(manga.said(), "Based on the manga Frieren");
        assert_eq!((manga.url.as_str(), anime("MANGA", None).url.as_str()), ("https://anilist.co/manga/1", ""));
        assert_eq!(anime("MANGA", Some(("MANGA", "JP", None))).fact(), "Manga · Frieren");
    }

    #[test]
    fn the_page_is_on_myanimelist_for_who_has_only_that() {
        let page = |url: &str, mal_url: &str, on_mal| {
            let work = Work { url: url.into(), mal_url: mal_url.into(), title: "Frieren".into(), format: "MANGA".into(), country: "JP".into(), score: Some(87) };
            let b = BasedOn::of_anime_for(&Source { kind: "MANGA".into(), work: Some(work) }, on_mal).unwrap();
            assert_eq!(b.fact(), "Manga · ★ 87/100 on AniList · Frieren");
            (b.url, b.site)
        };
        assert_eq!(page("ani", "mal", true), ("mal".into(), "MyAnimeList"));
        assert_eq!(page("ani", "mal", false), ("ani".into(), "AniList"));
        assert_eq!(page("ani", "", true), ("ani".into(), "AniList"), "AniList doesn't know its page there");
        assert_eq!(page("", "", true), (String::new(), ""));
        assert_eq!(anime("MANGA", None).site, "");
    }

    #[test]
    fn the_kind_is_the_works_own() {
        let kind = |named, format, country| anime(named, Some((format, country, None))).kind;
        assert_eq!(kind("LIGHT_NOVEL", "NOVEL", "JP"), "Light novel");
        assert_eq!(kind("OTHER", "NOVEL", "JP"), "Novel");
        assert_eq!(kind("WEB_NOVEL", "MANGA", "KR"), "Manhwa");
        assert_eq!(kind("MANGA", "MANGA", "CN"), "Manhua");
        assert_eq!(kind("LIGHT_NOVEL", "MANGA", "JP"), "Manga");
        assert_eq!(kind("DOUJINSHI", "ONE_SHOT", "JP"), "Doujinshi");
        assert_eq!(kind("", "MANGA", "JP"), "Manga");
    }

    #[test]
    fn without_a_work_the_kind_is_left() {
        let bare = |kind| anime(kind, None);
        assert_eq!((bare("VISUAL_NOVEL").icon, bare("VISUAL_NOVEL").said().as_str()), ("game", "Based on a visual novel"));
        assert_eq!((bare("4_KOMA_MANGA").icon, bare("4_KOMA_MANGA").fact().as_str()), ("comic", "4 koma manga"));
        assert_eq!((bare("ORIGINAL").icon, bare("ORIGINAL").fact().as_str()), ("", "Original story"));
        assert_eq!(BasedOn::of_anime(&Source { kind: "OTHER".into(), work: None }), None, "the server may know more");
        assert_eq!(BasedOn::of_anime(&Source::default()), None);
    }

    #[test]
    fn each_kind_has_its_icon() {
        let kinds = [("Manhwa", "comic"), ("Graphic novel", "comic"), ("Webcomic", "comic"), ("Web novel", "light-novel"), ("Novel", "book"), ("Memoir", "book"), ("Visual novel", "game"), ("Live action", "work"), ("Play or musical", "work"), ("Original", ""), ("True story", ""), ("Actual events", ""), ("Real person", ""), ("Historical event", "")];
        for (kind, expected) in kinds {
            assert_eq!(icon(kind), expected, "{kind}");
        }
        assert_eq!(anime("LIVE_ACTION", None).said(), "Based on: live action");
    }

    #[test]
    fn keywords_name_the_kind_of_work() {
        let of = |words: &[&str]| BasedOn::of_keywords(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>()).map(|b| (b.icon, b.kind));
        assert_eq!(of(&["dystopia", "based on true story", "Based on novel or book"]), Some(("book", "Book".into())));
        assert_eq!(of(&["based on video game"]), Some(("game", "Video game".into())));
        assert_eq!(of(&["based on a true story"]), Some(("", "True story".into())));
        assert_eq!(of(&["based on ", "love", "based"]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn its_line_replaces_an_older_one() {
        let mut facts = vec!["Status", "Network", "Ratings"];
        for _ in 0..2 {
            place(&mut facts, |f| f, Some(BASED_ON));
            assert_eq!(facts, ["Status", "Network", BASED_ON, "Ratings"]);
        }
        place(&mut facts, |f| f, None);
        assert_eq!(facts, ["Status", "Network", "Ratings"]);
        let mut bare = vec!["Status"];
        place(&mut bare, |f| f, Some(BASED_ON));
        assert_eq!(bare, ["Status", BASED_ON]);
    }
}
