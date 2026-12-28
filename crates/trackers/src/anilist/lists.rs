//! The viewer's whole anime list (`MediaListCollection`).
//!
//! Docs: "Media List" (<https://docs.anilist.co/guide/graphql/queries/media-list>).
//! The collection comes back split into one list per status plus the
//! user's custom lists. Entries can be hidden from the status lists and
//! live only in a custom list, so custom lists are read too; an entry that
//! shows up twice is kept once.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::saved::{Kind, LIST};
use super::{Client, ListStatus, Title, score_100, typed};
use crate::{Error, Result};

const COLLECTION_QUERY: &str = "query ($userId: Int) { \
MediaListCollection(userId: $userId, type: ANIME) { lists { isCustomList entries { \
id status progress updatedAt score(format: POINT_100) \
media { id episodes format status seasonYear averageScore startDate { year } \
title { romaji english native userPreferred } coverImage { large extraLarge } } } } } }";

/// `MediaCoverImage`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverImage {
    pub large: Option<String>,
    pub extra_large: Option<String>,
}

/// `FuzzyDate`: any part may be unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FuzzyDate {
    pub year: Option<i32>,
    #[serde(default)]
    pub month: Option<u32>,
    #[serde(default)]
    pub day: Option<u32>,
}

impl FuzzyDate {
    /// "2026-10-03", "2026-10", "2026", or "" without a year.
    pub fn text(self) -> String {
        match (self.year, self.month, self.day) {
            (Some(y), Some(m), Some(d)) => format!("{y:04}-{m:02}-{d:02}"),
            (Some(y), Some(m), None) => format!("{y:04}-{m:02}"),
            (Some(y), ..) => format!("{y:04}"),
            _ => String::new(),
        }
    }

    /// AniList sends a date that isn't set as one without any part.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The anime of a list entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMedia {
    pub id: u64,
    pub episodes: Option<u32>,
    /// `MediaFormat`: `TV`, `MOVIE`, `OVA`, ...
    pub format: Option<String>,
    /// `MediaStatus`: `FINISHED`, `RELEASING`, `NOT_YET_RELEASED`, ...
    pub status: Option<String>,
    pub season_year: Option<i32>,
    /// Only the year, except on [`super::AnimePage`].
    #[serde(default)]
    pub start_date: Option<FuzzyDate>,
    /// Everyone's weighted average, 0 to 100; `None` while too few have
    /// scored it. The viewer's own is [`ListEntry::score`].
    #[serde(default)]
    pub average_score: Option<u32>,
    #[serde(default)]
    pub title: Title,
    #[serde(default)]
    pub cover_image: CoverImage,
}

impl ListMedia {
    /// Year it started airing.
    pub fn year(&self) -> Option<i32> {
        self.start_date
            .as_ref()
            .and_then(|d| d.year)
            .or(self.season_year)
    }

    pub fn is_movie(&self) -> bool {
        self.format.as_deref() == Some("MOVIE")
    }

    /// Biggest cover available.
    pub fn cover_url(&self) -> Option<&str> {
        self.cover_image
            .extra_large
            .as_deref()
            .or(self.cover_image.large.as_deref())
    }
}

/// One entry of the viewer's anime list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListEntry {
    /// The list entry's own id.
    pub id: u64,
    pub status: Option<ListStatus>,
    #[serde(default)]
    pub progress: Option<u32>,
    /// Unix seconds of the last change.
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default, deserialize_with = "score_100")]
    pub score: Option<u32>,
    pub media: ListMedia,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawList {
    #[serde(default)]
    is_custom_list: bool,
    /// Parsed one by one, so an entry AniList sends without its media (or
    /// with a field we can't read) is skipped instead of failing the list.
    #[serde(default)]
    entries: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawCollection {
    #[serde(default)]
    lists: Vec<Option<RawList>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CollectionData {
    media_list_collection: Option<RawCollection>,
}

/// Status lists first, then custom lists; each list entry id once.
fn flatten(collection: RawCollection) -> Vec<ListEntry> {
    let mut lists: Vec<RawList> = collection.lists.into_iter().flatten().collect();
    lists.sort_by_key(|l| l.is_custom_list);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let entries = lists
        .into_iter()
        .flat_map(|l| l.entries)
        .filter_map(|v| serde_json::from_value::<ListEntry>(v).ok());
    for entry in entries {
        if seen.insert(entry.id) {
            out.push(entry);
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.updated_at));
    out
}

impl Client {
    /// Every anime on `user_id`'s list (pass [`Client::viewer`]'s id; the
    /// user is not inferred from the token), most recently updated first.
    /// With those that are only on MyAnimeList, if that is connected too.
    pub async fn anime_list(&self, user_id: u64) -> Result<Vec<ListEntry>> {
        if let Some(list) = self.own_mal() {
            return self.mal_anime_list(list).await;
        }
        self.with_mal_entries(self.own_list(user_id)).await
    }

    /// What is on AniList's list.
    pub(super) async fn own_list(&self, user_id: u64) -> Result<Vec<ListEntry>> {
        let d = self.ask(Kind::List, LIST, COLLECTION_QUERY, json!({ "userId": user_id })).await?;
        let d: CollectionData = typed(d)?;
        let collection = d
            .media_list_collection
            .ok_or_else(|| Error::NotFound(format!("AniList list of user {user_id}")))?;
        Ok(flatten(collection))
    }
}
