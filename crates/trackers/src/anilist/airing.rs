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
use serde_json::{Value, json};

use super::saved::{FOLLOWED, Kind};
use super::{Client, FuzzyDate, ListStatus, Title, on_anilist, typed};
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

/// An anime's next episode, and how far its season goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coming {
    pub next: NextAiring,
    /// How many episodes there will be. `None` while AniList doesn't know,
    /// or when its schedule goes past that.
    pub total: Option<u32>,
    /// When the last one airs. Only with `total`.
    pub end: Option<SeasonEnd>,
}

/// When the last episode of a season airs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonEnd {
    /// Unix seconds.
    pub at: i64,
    /// AniList has the day as the season's end too, or the episode is the
    /// next one. Otherwise it is only where the schedule puts it, which a
    /// break still moves.
    pub sure: bool,
}

impl From<NextAiring> for Coming {
    fn from(next: NextAiring) -> Self {
        Coming { next, total: None, end: None }
    }
}

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Japan is this far ahead of UTC, all year.
const JAPAN: i64 = 9 * HOUR;

/// Asks for the last episode that the schedule of `$id` has. Two can air at
/// once.
pub(super) const LAST_SCHEDULED: &str = "last: Page(perPage: 1) { airingSchedules(mediaId: $id, sort: [TIME_DESC, EPISODE_DESC]) { episode airingAt } }";

impl Coming {
    /// From `media` (`episodes endDate nextAiringEpisode`) and the whole
    /// answer, with what [`LAST_SCHEDULED`] asked for.
    pub(super) fn read(media: &Value, answer: &Value) -> Option<Self> {
        fn one<T: serde::de::DeserializeOwned>(v: Option<&Value>) -> Option<T> {
            T::deserialize(v?).ok()
        }
        let next = one(media.get("nextAiringEpisode"))?;
        let last = one(answer.pointer("/last/airingSchedules/0"));
        Some(Self::of(next, one(media.get("episodes")), last, one(media.get("endDate"))))
    }

    /// `last`: the last episode on the schedule, `end`: the season's last day
    /// in Japan.
    fn of(next: NextAiring, total: Option<u32>, last: Option<NextAiring>, end: Option<FuzzyDate>) -> Self {
        // What has only one has no last one.
        let fits = |t: &u32| *t > 1 && next.episode <= *t && last.is_none_or(|l| l.episode <= *t);
        let Some(total) = total.filter(fits) else { return next.into() };
        let end = end.and_then(day_number);
        let day = |at: i64| (at + JAPAN).div_euclid(DAY);
        let end = if next.episode == total {
            Some(SeasonEnd { at: next.airing_at, sure: true })
        } else if let Some(last) = last.filter(|l| l.episode == total && l.airing_at >= next.airing_at) {
            Some(SeasonEnd { at: last.airing_at, sure: end == Some(day(last.airing_at)) })
        } else {
            // At the time of the next one, so that it is the right day here too.
            let later = end.map(|end| end - day(next.airing_at)).filter(|days| *days > 0);
            later.map(|days| SeasonEnd { at: next.airing_at + days * DAY, sure: false })
        };
        Coming { next, total: Some(total), end }
    }
}

/// Days since 1970. `None` when the day isn't known.
fn day_number(d: FuzzyDate) -> Option<i64> {
    let (year, month, day) = (i16::try_from(d.year?).ok()?, i8::try_from(d.month?).ok()?, i8::try_from(d.day?).ok()?);
    let midnight = jiff::civil::Date::new(year, month, day).ok()?.at(0, 0, 0, 0);
    Some(jiff::tz::TimeZone::UTC.to_timestamp(midnight).ok()?.as_second().div_euclid(DAY))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 2027-01-02 18:30 in Japan.
    const FIRST: i64 = 1_798_882_200;
    const WEEK: i64 = 7 * DAY;

    fn at(episode: u32, airing_at: i64) -> NextAiring {
        NextAiring { episode, airing_at }
    }

    fn january(day: u32) -> Option<FuzzyDate> {
        Some(FuzzyDate { year: Some(2027), month: Some(1), day: Some(day) })
    }

    fn end(at: i64, sure: bool) -> Option<SeasonEnd> {
        Some(SeasonEnd { at, sure })
    }

    #[test]
    fn a_season_ends_with_its_last_episode() {
        let of = |episode, total, last, end| {
            let c = Coming::of(at(episode, FIRST), total, last, end);
            (c.total, c.end)
        };
        let last = Some(at(12, FIRST + 4 * WEEK));
        assert_eq!(of(8, Some(12), last, None), (Some(12), end(FIRST + 4 * WEEK, false)));
        assert_eq!(of(8, Some(12), last, january(30)), (Some(12), end(FIRST + 4 * WEEK, true)));
        assert_eq!(of(8, Some(12), last, january(23)), (Some(12), end(FIRST + 4 * WEEK, false)), "a break came since");
        assert_eq!(of(12, Some(12), Some(at(12, FIRST)), None), (Some(12), end(FIRST, true)), "the next one is the last");
        assert_eq!(of(11, Some(12), Some(at(12, FIRST)), None), (Some(12), end(FIRST, false)), "two at once");
    }

    #[test]
    fn what_is_not_known_of_a_season_is_left_out() {
        let of = |episode, total, last, end| {
            let c = Coming::of(at(episode, FIRST), total, last, end);
            (c.total, c.end)
        };
        assert_eq!(of(8, None, Some(at(12, FIRST + 4 * WEEK)), january(30)), (None, None), "the schedule often has 12 until the count is known");
        assert_eq!(of(8, Some(25), Some(at(24, FIRST + 16 * WEEK)), None), (Some(25), None));
        assert_eq!(of(8, Some(12), Some(at(13, FIRST + 5 * WEEK)), None), (None, None), "it goes on");
        assert_eq!(of(13, Some(12), None, None), (None, None));
        assert_eq!(of(1, Some(1), None, None), (None, None));
        // The schedule doesn't have it.
        assert_eq!(of(8, Some(12), None, january(30)), (Some(12), end(FIRST + 4 * WEEK, false)));
        assert_eq!(of(8, Some(12), None, january(2)), (Some(12), None), "that is before the last one");
        assert_eq!(of(8, Some(12), None, Some(FuzzyDate { year: Some(2027), month: Some(3), day: None })), (Some(12), None));
    }

    #[test]
    fn the_answer_without_its_schedule_still_reads() {
        let media = json!({ "episodes": 12, "endDate": { "year": null, "month": null, "day": null }, "nextAiringEpisode": { "episode": 8, "airingAt": FIRST } });
        let read = |answer: Value| Coming::read(&media, &answer).map(|c| (c.total, c.end));
        assert_eq!(read(json!({})), Some((Some(12), None)));
        assert_eq!(read(json!({ "last": { "airingSchedules": [] } })), Some((Some(12), None)));
        assert_eq!(read(json!({ "last": { "airingSchedules": [{ "episode": 12, "airingAt": FIRST + WEEK }] } })), Some((Some(12), end(FIRST + WEEK, false))));
        assert_eq!(Coming::read(&json!({ "nextAiringEpisode": null }), &json!({})), None);
    }
}
