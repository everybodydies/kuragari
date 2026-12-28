//! Finding anime that aren't on the viewer's list yet: the season's
//! shows, what is trending, and recommendations for titles they liked.
//!
//! Docs: "Pagination" (<https://docs.anilist.co/guide/graphql/pagination>)
//! for `Page { media(...) }` (see `browse`); `Media.recommendations` is a
//! `RecommendationConnection` whose nodes carry a community `rating` and the
//! recommended `mediaRecommendation`. Every media comes with the viewer's
//! `mediaListEntry`, so callers can tell what is already on a list.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use super::saved::{Kind, now};
use super::{Browse, BrowseSort, Client, ListStatus, ListMedia, SaveOutcome, SaveVars, on_anilist};
use crate::{Error, Result};

/// Fields read for every discovered anime.
pub(super) const FIELDS: &str = "id episodes format status isAdult seasonYear averageScore startDate { year } \
title { romaji english native userPreferred } coverImage { large extraLarge } \
mediaListEntry { id status progress score(format: POINT_100) }";

/// Recommendations read per source title.
const RECS_PER_SOURCE: u32 = 8;
/// Source titles asked about in one request.
pub const MAX_SOURCES: usize = 6;

/// `MediaSeason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Season {
    Winter,
    Spring,
    Summer,
    Fall,
}

impl Season {
    /// The anime season a month (1 to 12) falls in: January to March is
    /// Winter, and so on by quarter.
    pub fn of_month(month: u32) -> Season {
        match month {
            1..=3 => Season::Winter,
            4..=6 => Season::Spring,
            7..=9 => Season::Summer,
            _ => Season::Fall,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Season::Winter => "Winter",
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Fall => "Fall",
        }
    }

    /// The season `by` seasons after this one of `year` (before it when
    /// negative), with the year it falls in.
    pub fn step(self, year: i32, by: i32) -> (Season, i32) {
        let at = year * 4 + self as i32 + by;
        let season = match at.rem_euclid(4) {
            0 => Season::Winter,
            1 => Season::Spring,
            2 => Season::Summer,
            _ => Season::Fall,
        };
        (season, at.div_euclid(4))
    }
}

/// The viewer's entry for a discovered anime, if it is on their list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ListRef {
    pub id: u64,
    pub status: Option<ListStatus>,
    /// Episodes watched.
    #[serde(default)]
    pub progress: Option<u32>,
    /// The viewer's score, 1 to 100.
    #[serde(default, deserialize_with = "super::score_100")]
    pub score: Option<u32>,
}

/// A discovered anime.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    #[serde(flatten)]
    pub media: ListMedia,
    #[serde(default)]
    pub media_list_entry: Option<ListRef>,
    #[serde(default)]
    pub is_adult: bool,
}

/// A recommendation for one of the viewer's titles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommendation {
    /// The title it was recommended for.
    pub source: u64,
    /// AniList users' net votes for it (can be negative).
    pub rating: i32,
    pub found: Found,
}

/// Parsed one by one: an item we can't read is skipped, not the page.
pub(super) fn parse_all(values: Vec<serde_json::Value>) -> Vec<Found> {
    values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect()
}

impl Client {
    /// Anime whose title matches `text`, best match first.
    pub async fn search_anime(&self, text: &str, per_page: u32) -> Result<Vec<Found>> {
        let b = Browse { search: text.to_owned(), sort: BrowseSort::Match, ..Browse::default() };
        Ok(self.browse(&b, 1, per_page).await?.found)
    }

    /// The best-rated recommendations for each of `sources` (AniList media
    /// ids, at most [`MAX_SOURCES`]; the rest are ignored), in one lookup for
    /// all that aren't kept. Recommendations with no media, and adult ones,
    /// are skipped, and so is a source AniList no longer has, or one that
    /// [`Client::last_known`] doesn't know.
    pub async fn recommendations(&self, sources: &[u64]) -> Result<Vec<Recommendation>> {
        let sources = on_anilist(sources);
        let sources = &sources[..sources.len().min(MAX_SOURCES)];
        let key = |id: u64| format!("recommended:{id}");
        let mut got: HashMap<u64, Value> = HashMap::new();
        for &id in sources {
            if let Some(v) = self.kept(Kind::Recommendations, &key(id)).await? {
                got.insert(id, v);
            }
        }
        let missing: Vec<u64> = sources.iter().copied().filter(|id| !got.contains_key(id)).collect();
        if !missing.is_empty() && !(self.offline && !got.is_empty()) {
            let query = format!(
                "query ($ids: [Int]) {{ Page(page: 1, perPage: {MAX_SOURCES}) {{ media(id_in: $ids, type: ANIME) {{ \
id recommendations(sort: [RATING_DESC], perPage: {RECS_PER_SOURCE}) {{ nodes {{ rating mediaRecommendation {{ {FIELDS} }} }} }} }} }} }}"
            );
            let at = now();
            let mut d: Value = self.graphql(&query, json!({ "ids": missing })).await?;
            let Some(Value::Array(found)) = d.pointer_mut("/Page/media").map(Value::take) else {
                return Err(Error::Decode("no recommendations in the answer".into()));
            };
            got.extend(found.into_iter().filter_map(|v| Some((v["id"].as_u64()?, v))));
            for id in missing {
                // One that is gone is kept as such, or it'd be asked for each time.
                let v = got.entry(id).or_insert_with(|| json!({ "id": id }));
                self.keep(Kind::Recommendations, &key(id), at, v);
            }
        }

        #[derive(Deserialize)]
        struct Node {
            #[serde(default)]
            rating: Option<i32>,
            #[serde(default, rename = "mediaRecommendation")]
            media: Option<serde_json::Value>,
        }
        #[derive(Deserialize)]
        struct Conn {
            #[serde(default)]
            nodes: Vec<Option<Node>>,
        }
        #[derive(Deserialize)]
        struct Source {
            id: u64,
            #[serde(default)]
            recommendations: Option<Conn>,
        }
        let mut out = Vec::new();
        // In the order asked for, which equal votes go by.
        for id in sources {
            let Some(src) = got.remove(id).and_then(|v| serde_json::from_value::<Source>(v).ok()) else { continue };
            let nodes = src.recommendations.map(|c| c.nodes).unwrap_or_default();
            for node in nodes.into_iter().flatten() {
                let Some(found) = node
                    .media
                    .and_then(|v| serde_json::from_value::<Found>(v).ok())
                    .filter(|f| !f.is_adult)
                else {
                    continue;
                };
                out.push(Recommendation { source: src.id, rating: node.rating.unwrap_or(0), found });
            }
        }
        self.mark(out.iter_mut().map(|r| &mut r.found)).await;
        Ok(out)
    }

    /// Puts `media_id` on the Planning list. An anime already on any list
    /// is left as it is ([`SaveOutcome::Unchanged`]).
    pub async fn add_to_planning(&self, media_id: u64) -> Result<SaveOutcome> {
        let media = self.media_to_change(media_id).await?;
        if let Some(entry) = media.media_list_entry {
            return Ok(SaveOutcome::Unchanged(entry));
        }
        let vars = SaveVars {
            id: None,
            media_id,
            status: ListStatus::Planning,
            progress: 0,
            repeat: None,
            started_at: None,
            completed_at: None,
        };
        Ok(SaveOutcome::Updated(self.save(vars).await?))
    }
}
