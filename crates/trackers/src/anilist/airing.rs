//! Airing schedule: the anime the viewer follows with each one's next
//! episode, and the episodes airing in a period.
//!
//! `Media.nextAiringEpisode` is an `AiringSchedule` (`episode`, `airingAt`
//! in Unix seconds); AniList only promises that future airing data is
//! present (<https://docs.anilist.co/reference/object/airingschedule>).
//! `MediaListCollection` needs `type` plus a `userId`
//! (<https://docs.anilist.co/guide/graphql/queries/media-list>), so the
//! list first asks for the `Viewer`.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;

use super::saved::{FOLLOWED, Kind};
use super::{Client, ListStatus, Title, on_anilist, typed};
use crate::Result;

/// The next episode to air (`AiringSchedule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextAiring {
    /// Episode number within the AniList entry.
    pub episode: u32,
    /// Unix seconds.
    pub airing_at: i64,
}

/// A show on the viewer's Watching or Planning list that has an episode
/// coming up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiringEntry {
    pub media_id: u64,
    pub title: Title,
    /// Episodes the viewer has watched.
    pub progress: u32,
    /// On the Watching list, not only planned.
    pub watching: bool,
    pub next: NextAiring,
    /// `next` is the season's last episode.
    pub last: bool,
}

/// Whether `episode` ends an anime of `total` episodes, as far as AniList
/// knows how many there are. What has only one has no last one.
pub(super) fn is_last(episode: u32, total: Option<u32>) -> bool {
    episode > 1 && total == Some(episode)
}

const FOLLOWED_QUERY: &str = "query ($userId: Int) { \
MediaListCollection(userId: $userId, type: ANIME, status_in: [CURRENT, PLANNING, REPEATING]) { lists { entries { \
mediaId status progress media { id episodes title { romaji english native userPreferred } \
nextAiringEpisode { episode airingAt } } } } } }";

/// An anime on the viewer's Watching, Planning or Rewatching list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub media_id: u64,
    pub status: Option<ListStatus>,
    /// Episodes the viewer has watched.
    pub progress: u32,
    pub title: Title,
    pub next: Option<NextAiring>,
    /// `next` is the season's last episode.
    pub last: bool,
}

impl Client {
    /// The anime on the viewer's Watching, Planning and Rewatching lists. A
    /// show on several lists (custom lists) appears once.
    pub async fn followed(&self) -> Result<Vec<Followed>> {
        if self.is_mal() {
            return self.mal_followed(&self.anime_list(0).await?).await;
        }
        let viewer = self.viewer().await?;
        let d = self.ask(Kind::Followed, FOLLOWED, FOLLOWED_QUERY, json!({ "userId": viewer.id })).await?;
        let mut out = followed_entries(typed(d)?);
        if self.mal.is_some() {
            let only = self.only_on_mal(self.own_list(viewer.id)).await?;
            out.extend(self.mal_followed(&only).await?);
        }
        Ok(out)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CollectionData {
    media_list_collection: Option<Collection>,
}

#[derive(Deserialize)]
struct Collection {
    #[serde(default)]
    lists: Option<Vec<Option<List>>>,
}

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    entries: Option<Vec<Option<Entry>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    media_id: u64,
    #[serde(default)]
    status: Option<ListStatus>,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    media: Option<EntryMedia>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryMedia {
    #[serde(default)]
    title: Title,
    #[serde(default)]
    episodes: Option<u32>,
    #[serde(default)]
    next_airing_episode: Option<NextAiring>,
}

fn followed_entries(d: CollectionData) -> Vec<Followed> {
    let mut seen = HashSet::new();
    d.media_list_collection
        .and_then(|c| c.lists)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|l| l.entries)
        .flatten()
        .flatten()
        .filter(|e| seen.insert(e.media_id))
        .map(|e| {
            let (title, total, next) = e.media.map(|m| (m.title, m.episodes, m.next_airing_episode)).unwrap_or_default();
            let last = next.is_some_and(|n| is_last(n.episode, total));
            Followed { media_id: e.media_id, status: e.status, progress: e.progress.unwrap_or(0), title, next, last }
        })
        .collect()
}

/// The Watching (CURRENT) and Planning shows of `followed` that have an
/// episode scheduled, soonest first.
pub fn airing_entries(followed: &[Followed]) -> Vec<AiringEntry> {
    let mut out: Vec<AiringEntry> = followed
        .iter()
        .filter(|e| matches!(e.status, None | Some(ListStatus::Current | ListStatus::Planning)))
        .filter_map(|e| {
            let watching = e.status != Some(ListStatus::Planning);
            Some(AiringEntry { media_id: e.media_id, title: e.title.clone(), progress: e.progress, watching, next: e.next?, last: e.last })
        })
        .collect();
    out.sort_by_key(|e| (e.next.airing_at, e.media_id));
    out
}

/// One episode on the airing schedule (`AiringSchedule` with its media).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledEpisode {
    pub media_id: u64,
    pub episode: u32,
    /// It is the season's last.
    pub last: bool,
    /// Unix seconds.
    pub airing_at: i64,
    pub title: Title,
    /// `MediaFormat`: "TV", "TV_SHORT", "MOVIE", "ONA", ...
    pub format: Option<String>,
    /// Cover art (`coverImage.large`), when AniList has one.
    pub cover: Option<String>,
}

const SCHEDULE_QUERY: &str = "query ($ids: [Int], $from: Int, $to: Int, $page: Int) { \
Page(page: $page, perPage: 50) { pageInfo { hasNextPage } \
airingSchedules(mediaId_in: $ids, airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) { \
episode airingAt mediaId media { title { romaji english native userPreferred } episodes format coverImage { large } } } } }";

const SPAN_QUERY: &str = "query ($ids: [Int]) { \
first: Page(perPage: 1) { airingSchedules(mediaId_in: $ids, sort: TIME) { airingAt } } \
last: Page(perPage: 1) { airingSchedules(mediaId_in: $ids, sort: TIME_DESC) { airingAt } } }";

/// Ids asked for per schedule request, and pages read per request at most.
const IDS_PER_QUERY: usize = 100;
const MAX_PAGES: u32 = 20;

impl Client {
    /// Episodes of `media_ids` airing after `from` and before `to` (Unix
    /// seconds), soonest first.
    pub async fn airing_schedule(&self, media_ids: &[u64], from: i64, to: i64) -> Result<Vec<ScheduledEpisode>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Cover {
            large: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct M {
            #[serde(default)]
            title: Title,
            episodes: Option<u32>,
            format: Option<String>,
            cover_image: Option<Cover>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct S {
            episode: u32,
            airing_at: i64,
            media_id: u64,
            media: Option<M>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PageInfo {
            #[serde(default)]
            has_next_page: bool,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct P {
            page_info: Option<PageInfo>,
            #[serde(default)]
            airing_schedules: Option<Vec<Option<S>>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            page: Option<P>,
        }
        let kind = Kind::Schedule { to };
        let mut out = Vec::new();
        for ids in on_anilist(media_ids).chunks(IDS_PER_QUERY) {
            for page in 1..=MAX_PAGES {
                let vars = json!({ "ids": ids, "from": from, "to": to, "page": page });
                let d: Data = typed(self.ask(kind, &format!("schedule:{vars}"), SCHEDULE_QUERY, vars).await?)?;
                let Some(p) = d.page else { break };
                for s in p.airing_schedules.into_iter().flatten().flatten() {
                    let m = s.media;
                    out.push(ScheduledEpisode {
                        media_id: s.media_id,
                        episode: s.episode,
                        last: is_last(s.episode, m.as_ref().and_then(|m| m.episodes)),
                        airing_at: s.airing_at,
                        format: m.as_ref().and_then(|m| m.format.clone()),
                        cover: m.as_ref().and_then(|m| m.cover_image.as_ref()?.large.clone()),
                        title: m.map(|m| m.title).unwrap_or_default(),
                    });
                }
                if !p.page_info.is_some_and(|i| i.has_next_page) {
                    break;
                }
            }
        }
        out.sort_by_key(|e| (e.airing_at, e.media_id, e.episode));
        out.dedup_by_key(|e| (e.media_id, e.episode));
        Ok(out)
    }

    /// When the first and last episode of `media_ids` on AniList's schedule
    /// air (Unix seconds): how far its dates go. `None` without any.
    pub async fn airing_span(&self, media_ids: &[u64]) -> Result<Option<(i64, i64)>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct S {
            airing_at: i64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct P {
            #[serde(default)]
            airing_schedules: Option<Vec<Option<S>>>,
        }
        #[derive(Deserialize)]
        struct Data {
            first: Option<P>,
            last: Option<P>,
        }
        let time = |p: Option<P>| p?.airing_schedules?.into_iter().flatten().next().map(|s| s.airing_at);
        let mut span: Option<(i64, i64)> = None;
        for ids in on_anilist(media_ids).chunks(IDS_PER_QUERY) {
            let vars = json!({ "ids": ids });
            let d: Data = typed(self.ask(Kind::Span, &format!("span:{vars}"), SPAN_QUERY, vars).await?)?;
            if let (Some(first), Some(last)) = (time(d.first), time(d.last)) {
                span = Some(span.map_or((first, last), |(a, b)| (a.min(first), b.max(last))));
            }
        }
        Ok(span)
    }
}
