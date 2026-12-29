//! Everything a page about one anime shows: the synopsis, facts, cast,
//! where it streams, the rest of its franchise and what people recommend
//! alongside it, in one request.
//!
//! Docs: "Media" (<https://docs.anilist.co/reference/object/media>) and the
//! connections it links to.

use serde::Deserialize;
use serde_json::{Value, json};

use super::discover::{FIELDS, parse_all};
use super::saved::Kind;
use super::source::{Source, source_fields};
use super::{Client, Found, FuzzyDate, NextAiring, mal_only, typed};
use crate::{Error, Result};

/// A character and who voices them in Japanese.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    pub name: String,
    pub image: Option<String>,
    pub voice: Option<String>,
}

/// Another anime of the franchise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// `MediaRelation`: "SEQUEL", "PREQUEL", "SIDE_STORY", ...
    pub relation: String,
    pub found: Found,
}

/// Where it can be streamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamLink {
    pub site: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimePage {
    pub found: Found,
    /// Plain text; paragraphs are separated by a blank line.
    pub description: String,
    pub banner: Option<String>,
    pub genres: Vec<String>,
    /// Best fitting first, without spoilers.
    pub tags: Vec<String>,
    /// Users with it on a list.
    pub popularity: u32,
    /// Minutes an episode.
    pub duration: Option<u32>,
    pub source: Option<Source>,
    /// `MediaSeason`: "FALL", ...
    pub season: Option<String>,
    pub end_date: Option<FuzzyDate>,
    pub studios: Vec<String>,
    /// The trailer's web page.
    pub trailer: Option<String>,
    pub next: Option<NextAiring>,
    pub streams: Vec<StreamLink>,
    pub characters: Vec<Character>,
    pub related: Vec<Related>,
    pub recommended: Vec<Found>,
}

fn page_query() -> String {
    format!(
        "query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} \
startDate {{ year month day }} endDate {{ year month day }} \
description(asHtml: false) bannerImage genres popularity duration season {} \
tags {{ name rank isMediaSpoiler }} studios(isMain: true) {{ nodes {{ name }} }} trailer {{ id site }} \
nextAiringEpisode {{ episode airingAt }} externalLinks {{ url site type isDisabled }} \
characters(sort: [ROLE, RELEVANCE], perPage: 18) {{ edges {{ node {{ name {{ userPreferred }} image {{ large }} }} \
voiceActors(language: JAPANESE) {{ name {{ userPreferred }} }} }} }} \
relations {{ edges {{ relationType(version: 2) node {{ type {FIELDS} }} }} }} \
recommendations(sort: [RATING_DESC], perPage: 18) {{ nodes {{ rating mediaRecommendation {{ {FIELDS} }} }} }} }} }}",
        source_fields!()
    )
}

/// Text at a JSON path, if there is any.
fn text(v: &Value, path: &str) -> Option<String> {
    v.pointer(path)?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn number(v: &Value, path: &str) -> Option<u32> {
    v.pointer(path)?.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn list<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn one<T: serde::de::DeserializeOwned>(v: &Value, path: &str) -> Option<T> {
    serde_json::from_value(v.pointer(path)?.clone()).ok()
}

fn found(v: &Value) -> Option<Found> {
    parse_all(vec![v.clone()]).pop().filter(|f| !f.is_adult)
}

/// Every part but the anime itself is optional: one that is missing or
/// unreadable is left out, not the page.
fn read(m: &Value) -> Result<AnimePage> {
    let main: Found = serde_json::from_value(m.clone()).map_err(|e| Error::Decode(e.to_string()))?;
    let mut tags: Vec<(u32, String)> = list(m, "/tags")
        .iter()
        .filter(|t| !t["isMediaSpoiler"].as_bool().unwrap_or(false))
        .filter_map(|t| Some((number(t, "/rank").unwrap_or(0), text(t, "/name")?)))
        .collect();
    tags.sort_by_key(|t| std::cmp::Reverse(t.0));
    let trailer = text(m, "/trailer/id").and_then(|id| {
        // The id goes into a web address: only what ids are made of.
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        match m.pointer("/trailer/site")?.as_str()? {
            "youtube" => Some(format!("https://www.youtube.com/watch?v={id}")),
            "dailymotion" => Some(format!("https://www.dailymotion.com/video/{id}")),
            _ => None,
        }
    });
    let mut streams: Vec<StreamLink> = Vec::new();
    for l in list(m, "/externalLinks") {
        if l["type"].as_str() != Some("STREAMING") || l["isDisabled"].as_bool().unwrap_or(false) {
            continue;
        }
        let (Some(site), Some(url)) = (text(l, "/site"), text(l, "/url")) else { continue };
        // One link a site: some have one per region.
        if !streams.iter().any(|s| s.site == site) {
            streams.push(StreamLink { site, url });
        }
    }
    Ok(AnimePage {
        description: plain_text(m["description"].as_str().unwrap_or_default()),
        banner: text(m, "/bannerImage"),
        genres: list(m, "/genres").iter().filter_map(|g| g.as_str().map(str::to_owned)).collect(),
        tags: tags.into_iter().map(|t| t.1).collect(),
        popularity: number(m, "/popularity").unwrap_or(0),
        duration: number(m, "/duration").filter(|d| *d > 0),
        source: Source::read(m),
        season: text(m, "/season"),
        end_date: one(m, "/endDate"),
        studios: list(m, "/studios/nodes").iter().filter_map(|s| text(s, "/name")).collect(),
        trailer,
        next: one(m, "/nextAiringEpisode"),
        streams,
        characters: list(m, "/characters/edges")
            .iter()
            .filter_map(|e| {
                Some(Character {
                    name: text(e, "/node/name/userPreferred")?,
                    image: text(e, "/node/image/large"),
                    voice: text(e, "/voiceActors/0/name/userPreferred"),
                })
            })
            .collect(),
        related: list(m, "/relations/edges")
            .iter()
            .filter(|e| e.pointer("/node/type").and_then(Value::as_str) == Some("ANIME"))
            .filter_map(|e| Some(Related { relation: text(e, "/relationType")?, found: found(&e["node"])? }))
            .collect(),
        recommended: list(m, "/recommendations/nodes")
            .iter()
            .filter(|n| n["rating"].as_i64().unwrap_or(0) >= 0)
            .filter_map(|n| found(&n["mediaRecommendation"]))
            .collect(),
        found: main,
    })
}

/// AniList descriptions hold a little HTML (`<br>`, `<i>`), entities and
/// `~!spoilers!~`: plain paragraphs, without the spoilers.
fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("~!")
            && let Some(end) = rest.find("!~")
        {
            rest = &rest[end + 2..];
        } else if c == '<'
            && let Some(end) = rest.find('>')
            && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
        {
            let tag = rest[1..end].trim_start_matches('/').to_ascii_lowercase();
            if tag.starts_with("br") {
                out.push('\n');
            } else if tag == "p" {
                out.push_str("\n\n");
            }
            rest = &rest[end + 1..];
        } else if c == '&'
            && let Some(end) = rest.find(';').filter(|e| *e <= 8)
            && let Some(ch) = entity(&rest[1..end])
        {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    // Lines trimmed, and never more than one blank line between them.
    let mut text = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines().map(str::trim) {
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !text.is_empty() {
            text.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        text.push_str(line);
    }
    text
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "rsquo" => '’',
        "lsquo" => '‘',
        "ldquo" => '“',
        "rdquo" => '”',
        n => {
            let n = n.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(code)?
        }
    })
}

impl Client {
    /// The page of one anime. Unknown ids give [`Error::NotFound`].
    pub async fn anime_page(&self, id: u64) -> Result<AnimePage> {
        let mut page = self.ask_page(id).await?;
        let AnimePage { found, related, recommended, .. } = &mut page;
        self.mark(std::iter::once(found).chain(related.iter_mut().map(|r| &mut r.found)).chain(recommended)).await;
        Ok(page)
    }

    async fn ask_page(&self, id: u64) -> Result<AnimePage> {
        if let Some(mal) = mal_only(id) {
            let Some(list) = self.mal.as_deref() else { return Err(Error::NotFound(format!("AniList media {id}"))) };
            return self.mal_page(list, mal).await;
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            media: Option<Value>,
        }
        let d = self.ask(Kind::Page, &format!("page:{id}"), &page_query(), json!({ "id": id })).await?;
        let d: Data = typed(d)?;
        let m = d.media.ok_or_else(|| Error::NotFound(format!("AniList media {id}")))?;
        read(&m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_become_plain_text() {
        assert_eq!(
            plain_text("A <i>quiet</i> town &amp; its lake.<br><br>\nTwo friends &#039;meet&#039;. ~!He dies.!~<br>\n<br>\n<br>(Source: X)"),
            "A quiet town & its lake.\n\nTwo friends 'meet'.\n\n(Source: X)"
        );
        assert_eq!(plain_text("1 < 2 & 3 > 2; ~! open"), "1 < 2 & 3 > 2; ~! open");
        assert_eq!(plain_text("一<br>二"), "一\n二");
        assert_eq!(plain_text("!~ odd ~!x!~"), "!~ odd");
    }

    #[test]
    fn a_bare_anime_still_reads() {
        let p = read(&json!({ "id": 5, "title": { "userPreferred": "X" }, "description": null, "relations": null, "trailer": { "id": "a b", "site": "youtube" } })).unwrap();
        assert_eq!((p.found.media.id, p.description.as_str(), p.trailer, p.related.len()), (5, "", None, 0));
    }
}
