//! What an anime was made from, and what AniList's users give that.
//!
//! Docs: `MediaSource`
//! (<https://docs.anilist.co/reference/enum/mediasource>). The work itself is
//! among the `relations`, as "SOURCE" since their version 2.

use serde_json::{Value, json};

use super::saved::Kind;
use super::{Client, Title};
use crate::{Result, mal};

/// What [`Source::read`] goes by, besides the anime's own fields.
macro_rules! source_fields {
    () => {
        "source(version: 3) sources: relations { edges { relationType(version: 2) node { \
id idMal type format isAdult countryOfOrigin popularity averageScore title { romaji english native userPreferred } } } }"
    };
}
pub(super) use source_fields;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    /// `MediaSource`: "MANGA", "LIGHT_NOVEL", "ORIGINAL", ... or "".
    pub kind: String,
    pub work: Option<Work>,
}

/// The manga or novel itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    /// Its page on AniList.
    pub url: String,
    /// The same on MyAnimeList, or "" when AniList doesn't know it.
    pub mal_url: String,
    pub title: String,
    /// `MediaFormat`: "MANGA", "NOVEL" or "ONE_SHOT".
    pub format: String,
    /// "JP", "KR", ... or "".
    pub country: String,
    /// Everyone's average, 1 to 100; `None` until enough have rated it.
    pub score: Option<u32>,
}

/// Whether AniList has works of this kind: it lists no games, for example,
/// and what it relates to an anime made from one is something else.
fn has_works(kind: &str) -> bool {
    let print = ["NOVEL", "MANGA", "COMIC", "DOUJINSHI", "BOOK"];
    matches!(kind, "" | "OTHER") || kind != "VISUAL_NOVEL" && print.iter().any(|p| kind.contains(p))
}

impl Source {
    /// Of an anime asked for with `source_fields`. `None` when AniList
    /// doesn't say.
    pub(super) fn read(anime: &Value) -> Option<Source> {
        let kind = anime["source"].as_str().unwrap_or_default().to_owned();
        let work = has_works(&kind).then(|| best_work(anime, &kind)).flatten();
        (!kind.is_empty() || work.is_some()).then_some(Source { kind, work })
    }
}

/// An anime can have several, such as the manga and a one-shot before it: the
/// one of the kind AniList names, then the best known.
fn best_work(anime: &Value, kind: &str) -> Option<Work> {
    let edges = anime.pointer("/sources/edges")?.as_array()?;
    let nodes = edges.iter().filter(|e| e["relationType"] == "SOURCE").map(|e| &e["node"]);
    let works = nodes.filter(|n| n["type"] == "MANGA" && n["isAdult"] != true);
    let node = works.max_by_key(|n| ((n["format"] == "NOVEL") == kind.contains("NOVEL"), n["popularity"].as_u64()))?;
    let text = |name: &str| node[name].as_str().unwrap_or_default().to_owned();
    let title: Title = serde_json::from_value(node["title"].clone()).unwrap_or_default();
    Some(Work {
        url: node["id"].as_u64().map(|id| format!("https://anilist.co/manga/{id}")).unwrap_or_default(),
        mal_url: node["idMal"].as_u64().map(mal::manga_website).unwrap_or_default(),
        title: title.display()?.to_owned(),
        format: text("format"),
        country: text("countryOfOrigin"),
        score: node["averageScore"].as_u64().and_then(|s| u32::try_from(s).ok()).filter(|s| *s > 0),
    })
}

const SOURCE_QUERY: &str = concat!("query ($id: Int) { Media(id: $id, type: ANIME) { id ", source_fields!(), " } }");

impl Client {
    /// The same for an anime that was read elsewhere.
    pub(super) async fn source_of(&self, media_id: u64) -> Result<Option<Source>> {
        let d = self.ask(Kind::Source, &format!("source:{media_id}"), SOURCE_QUERY, json!({ "id": media_id })).await?;
        Ok(Source::read(&d["Media"]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(relation: &str, format: &str, title: &str, popularity: u32, score: Option<u32>) -> Value {
        json!({ "relationType": relation, "node": { "id": popularity, "type": "MANGA", "format": format, "isAdult": false, "countryOfOrigin": "JP",
            "popularity": popularity, "averageScore": score, "title": { "userPreferred": title } } })
    }

    fn read(kind: &str, edges: &[Value]) -> Option<Source> {
        Source::read(&json!({ "source": kind, "sources": { "edges": edges } }))
    }

    fn title(s: Option<Source>) -> Option<(String, Option<u32>)> {
        s?.work.map(|w| (w.title, w.score))
    }

    #[test]
    fn the_work_is_of_the_named_kind_and_the_best_known() {
        let edges = [
            edge("SOURCE", "NOVEL", "Novelisation", 900, Some(73)),
            edge("SOURCE", "ONE_SHOT", "First draft", 10, Some(71)),
            edge("SOURCE", "MANGA", "The manga", 500, Some(91)),
            edge("ALTERNATIVE", "MANGA", "Another", 9_000, Some(99)),
        ];
        assert_eq!(title(read("MANGA", &edges)), Some(("The manga".into(), Some(91))));
        assert_eq!(title(read("LIGHT_NOVEL", &edges)), Some(("Novelisation".into(), Some(73))));
        // The only one there is, although AniList names another kind.
        assert_eq!(title(read("WEB_NOVEL", &edges[2..])), Some(("The manga".into(), Some(91))));
    }

    #[test]
    fn the_work_has_its_page() {
        let mut manga = edge("SOURCE", "MANGA", "The manga", 30013, None);
        let pages = |manga: &Value| read("MANGA", std::slice::from_ref(manga)).and_then(|s| s.work).map(|w| (w.url, w.mal_url)).unwrap();
        assert_eq!(pages(&manga), ("https://anilist.co/manga/30013".into(), String::new()));
        manga["node"]["idMal"] = json!(13);
        assert_eq!(pages(&manga), ("https://anilist.co/manga/30013".into(), "https://myanimelist.net/manga/13".into()));
    }

    #[test]
    fn a_work_of_another_kind_is_not_the_source() {
        let manga = [edge("SOURCE", "MANGA", "The manga", 500, Some(91))];
        for kind in ["ORIGINAL", "VISUAL_NOVEL", "VIDEO_GAME", "ANIME", "MULTIMEDIA_PROJECT"] {
            assert_eq!(read(kind, &manga), Some(Source { kind: kind.into(), work: None }), "{kind}");
        }
    }

    #[test]
    fn little_is_enough() {
        assert_eq!(Source::read(&json!({ "source": null, "sources": null })), None);
        assert_eq!(read("MANGA", &[]), Some(Source { kind: "MANGA".into(), work: None }));
        assert_eq!(title(read("MANGA", &[edge("SOURCE", "MANGA", "New", 1, None)])), Some(("New".into(), None)));
        let mut adult = edge("SOURCE", "MANGA", "Adult", 1, Some(80));
        adult["node"]["isAdult"] = json!(true);
        assert_eq!(title(read("MANGA", &[adult])), None);
        assert_eq!(title(read("MANGA", &[json!({ "relationType": "SOURCE", "node": null })])), None);
    }
}
