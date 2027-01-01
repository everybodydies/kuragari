//! AniList GraphQL client.
//!
//! Docs: <https://docs.anilist.co>. Requests are `POST https://graphql.anilist.co`
//! with `{ "query", "variables" }`, `Authorization: Bearer <token>`,
//! `Content-Type` and `Accept: application/json` ("Authenticated Requests",
//! <https://docs.anilist.co/guide/auth/authenticated-requests>).
//!
//! Rate limit ("Rate Limiting", <https://docs.anilist.co/guide/rate-limiting>):
//! 90 a minute (temporarily 30). What counts is every field at the top of a
//! query, not the request: measured in December 2026, a query with eight
//! `Media(...)` used up eight, and `Page { media(id_in: ...) }` with 50 ids
//! one. Several `media(...)` in one `Page` count each. Exceeding it returns HTTP 429 with
//! `Retry-After: <seconds>` and `{"data": null, "errors": [{"message": "Too Many Requests.", "status": 429}]}`,
//! which maps to a retryable [`Error::RateLimited`] carrying the delay.

pub mod airing;
mod browse;
mod discover;
mod entry;
mod following;
mod lists;
pub mod login;
mod mal;
mod page;
mod saved;
mod source;

use std::collections::HashMap;
use std::sync::Arc;

use reach::Reach;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::error::retry_after_header;
use crate::limit::Gate;
use crate::{AppInfo, Error, Result};

pub use airing::{AiringEntry, Coming, Followed, NextAiring, ScheduledEpisode, SeasonEnd, airing_entries};
pub use browse::{Browse, BrowsePage, BrowseSort};
pub use discover::{Found, ListRef, MAX_SOURCES, Recommendation, Season};
pub use entry::{Entry, EntryEdit, EntryMedia};
pub use following::{Following, FollowingPage};
pub use lists::{CoverImage, FuzzyDate, ListEntry, ListMedia};
pub use login::{LoopbackLogin, authorize_url, parse_pasted_token};
pub use mal::{Lists, MalIds, MalList, mal_only, website};
pub use page::{AnimePage, Character, Related, StreamLink};
pub use saved::{Refresh, Shelf};
pub use source::{Source, Work};

use saved::{Kind, Saved, now};
use source::source_fields;

/// Production GraphQL endpoint.
pub const DEFAULT_BASE_URL: &str = "https://graphql.anilist.co";

/// `MediaListStatus` enum (<https://docs.anilist.co/reference/enum/medialiststatus>).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ListStatus {
    Current,
    Planning,
    Completed,
    Dropped,
    Paused,
    Repeating,
}

/// The authenticated user (`Viewer { id name }`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Viewer {
    pub id: u64,
    pub name: String,
}

/// `MediaTitle`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Title {
    pub romaji: Option<String>,
    pub english: Option<String>,
    pub native: Option<String>,
    pub user_preferred: Option<String>,
}

impl Title {
    /// Best display title.
    pub fn display(&self) -> Option<&str> {
        self.user_preferred
            .as_deref()
            .or(self.english.as_deref())
            .or(self.romaji.as_deref())
            .or(self.native.as_deref())
    }
}

/// The viewer's list entry for a media (`MediaList`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaListEntry {
    pub id: u64,
    pub media_id: u64,
    pub status: Option<ListStatus>,
    #[serde(default)]
    pub progress: Option<u32>,
    #[serde(default)]
    pub repeat: Option<u32>,
    /// The viewer's score on a 0..=100 scale (`score(format: POINT_100)`);
    /// `None` or 0 when not rated.
    #[serde(default, deserialize_with = "score_100")]
    pub score: Option<u32>,
    /// When the viewer started and finished it.
    #[serde(default)]
    pub started_at: Option<FuzzyDate>,
    #[serde(default)]
    pub completed_at: Option<FuzzyDate>,
    /// When it was put on the list (unix seconds).
    #[serde(default)]
    pub created_at: Option<i64>,
}

impl MediaListEntry {
    /// The viewer gave it a score.
    pub fn rated(&self) -> bool {
        self.score.is_some_and(|s| s > 0)
    }

    /// The score on a 1 to 10 scale, `None` when unscored.
    pub fn score_10(&self) -> Option<u8> {
        self.score.filter(|s| *s > 0).map(mal::to_score)
    }
}

/// AniList sends scores as floats; on the 100-point scale they are whole.
fn score_100<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<u32>, D::Error> {
    let v: Option<f64> = Option::deserialize(d)?;
    Ok(v.filter(|s| s.is_finite() && *s > 0.0).map(|s| s.round() as u32))
}

/// An anime (`Media(type: ANIME)`), with the viewer's entry when signed in.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: u64,
    /// Total episodes; `None` while unknown (e.g. still airing).
    pub episodes: Option<u32>,
    /// `MediaFormat` as a string: `TV`, `TV_SHORT`, `MOVIE`, `SPECIAL`, `OVA`, `ONA`, ...
    pub format: Option<String>,
    /// Everyone's average, 1 to 100; `None` until enough have rated it.
    #[serde(default)]
    pub average_score: Option<u32>,
    #[serde(default)]
    pub title: Title,
    #[serde(default)]
    pub media_list_entry: Option<MediaListEntry>,
    /// The next episode to air; `None` when nothing is scheduled.
    #[serde(default)]
    pub next_airing_episode: Option<NextAiring>,
    /// The same with the season's end; only [`Client::media`] says.
    #[serde(skip)]
    pub coming: Option<Coming>,
    /// What it was made from; only [`Client::media`] says.
    #[serde(skip)]
    pub source: Option<Source>,
    /// AniList didn't answer about that, so asking again soon may tell more.
    #[serde(skip)]
    pub source_missed: bool,
    /// MyAnimeList was asked and doesn't have it: this is AniList's.
    #[serde(skip)]
    pub not_on_mal: bool,
}

impl Media {
    /// Whether `episode` is known to be the last one, or past it.
    pub fn ends_by(&self, episode: u32) -> bool {
        self.next_airing_episode.is_none() && self.episodes.is_some_and(|n| (1..=episode).contains(&n))
    }

    /// The highest of `episodes` within the entry, or of all when none is.
    pub fn furthest(&self, episodes: &[u32]) -> Option<u32> {
        let real = episodes.iter().copied().filter(|e| *e > 0);
        let total = self.episodes.filter(|t| *t > 0).unwrap_or(u32::MAX);
        real.clone().filter(|e| *e <= total).max().or(real.max())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MalId {
    id: u64,
    id_mal: Option<u64>,
}

/// Result of [`Client::set_progress`] / [`Client::mark_movie_completed`].
#[derive(Debug, Clone, PartialEq)]
pub enum SaveOutcome {
    /// `SaveMediaListEntry` was sent; the saved entry.
    Updated(MediaListEntry),
    /// Nothing to do: the entry already has this progress or more, or is
    /// COMPLETED (never downgraded).
    Unchanged(MediaListEntry),
}

/// The fields of [`MediaListEntry`].
macro_rules! entry_fields {
    () => {
        "id mediaId status progress repeat score(format: POINT_100) \
startedAt { year month day } completedAt { year month day } createdAt"
    };
}

/// The fields of [`Media`].
macro_rules! media_fields {
    () => {
        concat!(
            "id episodes format averageScore title { romaji english native userPreferred } \
nextAiringEpisode { episode airingAt } mediaListEntry { ",
            entry_fields!(),
            " }"
        )
    };
}

fn media_query() -> String {
    format!(
        "query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {} endDate {{ year month day }} {} }} {} }}",
        media_fields!(),
        source_fields!(),
        airing::LAST_SCHEDULED
    )
}

const MEDIA_LIST_QUERY: &str = concat!(
    "query ($ids: [Int]) { Page(page: 1, perPage: 50) { media(id_in: $ids, type: ANIME) { ",
    media_fields!(),
    " } } }"
);

const MAL_IDS_QUERY: &str = "query ($id: Int) { Media(id: $id, type: ANIME) { id idMal } }";
const BY_MAL_QUERY: &str = "query ($ids: [Int]) { Page(page: 1, perPage: 50) { media(idMal_in: $ids, type: ANIME) { id idMal } } }";

/// AniList's page size limit.
pub const PAGE_MAX: usize = 50;

/// The days something was watched, for the dates of its entry. They are only
/// used where the entry has no date yet, and on a completed entry only if it
/// was put on the list around then.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchedDays {
    /// Of the entry's first episode; `None` when that isn't among them.
    pub first: Option<FuzzyDate>,
    /// Of the last one watched.
    pub last: Option<FuzzyDate>,
    /// When the first of them was watched (unix seconds).
    pub at: Option<i64>,
}

/// An entry this much older (seconds) than what was watched, or newer, was
/// put on the list because of it.
const SAME_WATCH: i64 = 24 * 3600;

/// Something watched again, for [`Client::save_rewatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RewatchStep {
    /// 1-based, AniList numbering; `None` for a movie.
    pub episode: Option<u32>,
    /// The entry hasn't been opened again for this rewatch yet.
    pub restart: bool,
    /// Nothing more of this rewatch follows.
    pub last: bool,
}

const SAVE_MUTATION: &str = concat!(
    "mutation ($id: Int, $mediaId: Int, $status: MediaListStatus, $progress: Int, $repeat: Int, \
$startedAt: FuzzyDateInput, $completedAt: FuzzyDateInput) { \
SaveMediaListEntry(id: $id, mediaId: $mediaId, status: $status, progress: $progress, repeat: $repeat, \
startedAt: $startedAt, completedAt: $completedAt) { ",
    entry_fields!(),
    " } }"
);

/// Sets only the score (and, for a new entry, its status). `scoreRaw` is
/// the 100-point score whatever scale the user picked; 0 clears it.
const SCORE_MUTATION: &str = concat!(
    "mutation ($id: Int, $mediaId: Int, $status: MediaListStatus, $scoreRaw: Int) { \
SaveMediaListEntry(id: $id, mediaId: $mediaId, status: $status, scoreRaw: $scoreRaw) { ",
    entry_fields!(),
    " } }"
);

const VIEWER_QUERY: &str = "query { Viewer { id name } }";

/// Variables for [`SAVE_MUTATION`]. Absent fields are omitted, so the
/// argument is not provided and AniList leaves that field unchanged.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveVars {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u64>,
    media_id: u64,
    status: ListStatus,
    progress: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    repeat: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at: Option<FuzzyDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    completed_at: Option<FuzzyDate>,
}

impl SaveVars {
    /// The empty dates of a completed `entry` that was only just put on the
    /// list, e.g. by a rating sent before what was watched. `None` when there
    /// is nothing to fill in, or it was completed before.
    fn missing_dates(entry: &MediaListEntry, episode: u32, finished: bool, days: WatchedDays) -> Option<Self> {
        let new = entry.created_at.zip(days.at).is_some_and(|(created, at)| created >= at - SAME_WATCH);
        if !new || entry.status != Some(ListStatus::Completed) || entry.repeat.unwrap_or(0) > 0 {
            return None;
        }
        let empty = |date: Option<FuzzyDate>| date.is_none_or(|d| d.is_empty());
        let started_at = days.first.filter(|_| empty(entry.started_at));
        let completed_at = days.last.filter(|_| finished && empty(entry.completed_at));
        (started_at.is_some() || completed_at.is_some()).then(|| SaveVars {
            id: Some(entry.id),
            media_id: entry.media_id,
            status: ListStatus::Completed,
            progress: episode.max(entry.progress.unwrap_or(0)),
            repeat: None,
            started_at: started_at.or(entry.started_at),
            completed_at: completed_at.or(entry.completed_at.filter(|d| !d.is_empty())),
        })
    }

    /// With the dates `entry` has, which are sent along so that a change of
    /// status leaves them, or else those of `days`: the first when nothing
    /// was watched before, the last when this completes it. A rewatch adds
    /// none.
    fn dated(self, entry: Option<&MediaListEntry>, days: WatchedDays) -> Self {
        let has = |date: fn(&MediaListEntry) -> Option<FuzzyDate>| entry.and_then(date).filter(|d| !d.is_empty());
        let again = matches!(entry.and_then(|e| e.status), Some(ListStatus::Completed | ListStatus::Repeating))
            || entry.and_then(|e| e.repeat).unwrap_or(0) > 0;
        let begins = !again && entry.and_then(|e| e.progress).unwrap_or(0) == 0;
        let ends = !again && self.status == ListStatus::Completed;
        SaveVars {
            started_at: has(|e| e.started_at).or(days.first.filter(|_| begins)),
            completed_at: has(|e| e.completed_at).or(days.last.filter(|_| ends)),
            ..self
        }
    }
}

/// AniList client, signed in or not. `Debug` does not print the token.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base_url: String,
    /// `None`: only what AniList tells everyone.
    token: Option<String>,
    /// Whose token it is, once asked.
    viewer: Arc<OnceCell<Viewer>>,
    gate: Gate,
    /// Answers kept across restarts, see [`saved`].
    saved: Option<Arc<Saved>>,
    /// Only gives what is kept, see [`Client::last_known`].
    offline: bool,
    /// The user's list on MyAnimeList, see [`mal`].
    mal: Option<Arc<MalList>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .field("token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl Client {
    /// `token` from [`LoopbackLogin`] or [`parse_pasted_token`].
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_options(token, DEFAULT_BASE_URL, AppInfo::default())
    }

    pub fn with_options(token: impl Into<String>, base_url: &str, app: AppInfo) -> Self {
        Self { token: Some(token.into()), ..Self::public(base_url, app) }
    }

    /// A client without a sign-in. AniList answers it all but what is about
    /// the viewer.
    pub fn public(base_url: &str, app: AppInfo) -> Self {
        Self {
            http: crate::http_client(&app),
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: None,
            viewer: Arc::default(),
            gate: Gate::default(),
            saved: None,
            offline: false,
            mal: None,
        }
    }

    /// Sends one GraphQL operation and returns `data`. After a 429 nothing
    /// is sent until the wait AniList asked for is over.
    async fn graphql<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        if self.offline {
            return Err(Error::InvalidInput("nothing is kept of that".into()));
        }
        self.gate.pass(self.graphql_now(query, variables)).await
    }

    async fn graphql_now<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        let request = self.http.post(&self.base_url);
        let request = match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let resp = request
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?;
        let status = resp.status();
        let retry_after = retry_after_header(resp.headers());
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after });
        }
        let text = resp.text().await?;
        let body: GqlResponse = match serde_json::from_str(&text) {
            Ok(b) => b,
            Err(e) => {
                return Err(if status.is_success() {
                    Error::Decode(e.to_string())
                } else {
                    http_error(status, text.chars().take(200).collect())
                });
            }
        };
        if let Some(err) = body.errors.as_ref().and_then(|e| e.first()) {
            let code = err.status.unwrap_or(status.as_u16());
            let msg = err.message.clone();
            return Err(match code {
                429 => Error::RateLimited { retry_after },
                401 => Error::Unauthorized(msg),
                // An invalid/expired token is reported as 400 "Invalid token".
                // Not any message with "token" in it: a query syntax error
                // reads "Syntax Error: Unexpected token ...".
                400 if is_token_rejection(&msg) => Error::Unauthorized(msg),
                // Not any 403: one can refuse this request alone.
                403 if is_switched_off(&msg) => unavailable(msg),
                404 => Error::NotFound(msg),
                500.. => Error::Http {
                    status: code,
                    message: msg,
                },
                _ => Error::GraphQl(msg),
            });
        }
        if !status.is_success() {
            return Err(http_error(status, text.chars().take(200).collect()));
        }
        let data = body
            .data
            .filter(|d| !d.is_null())
            .ok_or_else(|| Error::Decode("response has no data".into()))?;
        serde_json::from_value(data).map_err(|e| Error::Decode(e.to_string()))
    }

    /// What the requests of this client and its clones tell of AniList.
    /// Or of MyAnimeList, when that has the list.
    pub fn reach(&self) -> &Reach {
        if let Some(list) = self.own_mal() {
            return list.reach();
        }
        &self.gate.reach
    }

    /// Asks AniList for next to nothing, to learn whether it answers.
    /// The same for MyAnimeList, when that has the list.
    pub async fn ping(&self) -> Result<()> {
        if let Some(list) = self.own_mal() {
            return self.mal_viewer(list).await.map(drop);
        }
        self.graphql::<Value>("query { Viewer { id } }", Value::Null).await.map(drop)
    }

    /// Whose token this is, which also validates it. A client (and its
    /// clones) asks AniList once: a token never changes user.
    pub async fn viewer(&self) -> Result<Viewer> {
        if self.offline {
            let known = self.viewer.get().cloned().or_else(|| self.last_viewer());
            return known.ok_or_else(|| Error::InvalidInput("nothing is kept of that".into()));
        }
        self.viewer.get_or_try_init(|| self.ask_viewer()).await.cloned()
    }

    /// `query { Viewer { id name } }`.
    async fn ask_viewer(&self) -> Result<Viewer> {
        if let Some(list) = self.own_mal() {
            let viewer = self.mal_viewer(list).await?;
            self.keep_viewer(&viewer);
            return Ok(viewer);
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            viewer: Option<Viewer>,
        }
        let d: Data = self.graphql(VIEWER_QUERY, json!({})).await?;
        let viewer = d.viewer.ok_or_else(|| Error::Unauthorized("no viewer for this token".into()))?;
        self.keep_viewer(&viewer);
        Ok(viewer)
    }

    /// `Media(id, type: ANIME)` with episode count, format, title and the
    /// viewer's list entry. Unknown ids give [`Error::NotFound`].
    pub async fn media(&self, media_id: u64) -> Result<Media> {
        match self.own_mal() {
            Some(list) => self.mal_media_to_show(list, media_id).await,
            None => self.anilist_media(media_id).await,
        }
    }

    /// The same for changing the entry: on MyAnimeList, that alone is asked,
    /// so its answer lacks the next episode.
    pub async fn media_to_change(&self, media_id: u64) -> Result<Media> {
        match self.own_mal() {
            Some(list) => self.mal_media(list, media_id).await,
            None => self.anilist_media(media_id).await,
        }
    }

    /// [`Client::media_list`] with the entries as they are right now, also on
    /// MyAnimeList, whose list is kept for a while.
    pub async fn media_list_now(&self, ids: &[u64]) -> Result<Vec<Media>> {
        let Some(list) = self.own_mal() else { return self.media_list(ids).await };
        let mut out = Vec::new();
        for id in ids {
            match self.mal_media(list, *id).await {
                Err(Error::NotFound(_)) => {}
                m => out.push(m?),
            }
        }
        Ok(out)
    }

    async fn anilist_media(&self, media_id: u64) -> Result<Media> {
        // AniList would only say that it has no such anime.
        if mal_only(media_id).is_some() {
            return Err(Error::NotFound(format!("AniList media {media_id}")));
        }
        let mut d: Value = self.graphql(&media_query(), json!({ "id": media_id })).await?;
        let m = d["Media"].take();
        if m.is_null() {
            return Err(Error::NotFound(format!("AniList media {media_id}")));
        }
        let (source, coming) = (Source::read(&m), Coming::read(&m, &d));
        Ok(Media { source, coming, ..typed(m)? })
    }

    /// The MyAnimeList id of an entry. Both sites cut shows up the same way.
    pub async fn mal_id(&self, media_id: u64) -> Result<Option<u64>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            media: Option<MalId>,
        }
        if let Some(mal) = mal_only(media_id) {
            return Ok(Some(mal));
        }
        let key = format!("mal:{media_id}");
        // Only one that is there is kept: a new anime gets its id later.
        if let Some(v) = self.kept(Kind::Ids { all: true }, &key).await? {
            return Ok(v.as_u64());
        }
        let at = now();
        let id = match self.graphql::<Data>(MAL_IDS_QUERY, json!({ "id": media_id })).await {
            Ok(d) => d.media.and_then(|m| m.id_mal),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        if let Some(id) = id {
            self.keep(Kind::Ids { all: true }, &key, at, &mut json!(id));
        }
        Ok(id)
    }

    /// The entries with these MyAnimeList ids, by that id. Those AniList
    /// doesn't know are left out.
    pub async fn by_mal_ids(&self, mal_ids: &[u64]) -> Result<HashMap<u64, u64>> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            media: Vec<Option<MalId>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            page: Option<P>,
        }
        let mut out = HashMap::new();
        for ids in mal_ids.chunks(PAGE_MAX) {
            let vars = json!({ "ids": ids });
            let key = format!("mals:{vars}");
            let kind = Kind::Ids { all: false };
            let d: Data = typed(self.ask(kind, &key, BY_MAL_QUERY, vars).await?)?;
            out.extend(d.page.into_iter().flat_map(|p| p.media).flatten().filter_map(|m| Some((m.id_mal?, m.id))));
        }
        Ok(out)
    }

    /// [`Client::media`] for several ids, [`PAGE_MAX`] per request. Ids
    /// AniList doesn't know are left out.
    pub async fn media_list(&self, media_ids: &[u64]) -> Result<Vec<Media>> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            media: Vec<Option<Media>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            page: Option<P>,
        }
        let mut out = Vec::new();
        for ids in on_anilist(media_ids).chunks(PAGE_MAX) {
            let d: Data = self.graphql(MEDIA_LIST_QUERY, json!({ "ids": ids })).await?;
            out.extend(d.page.into_iter().flat_map(|p| p.media).flatten());
        }
        match self.own_mal() {
            Some(list) => self.with_mal_standings(list, media_ids, out).await,
            None => Ok(out),
        }
    }

    /// The viewer's entry for `media_id`, if it is on their list.
    pub async fn media_list_entry(&self, media_id: u64) -> Result<Option<MediaListEntry>> {
        Ok(self.media_to_change(media_id).await?.media_list_entry)
    }

    async fn save(&self, vars: SaveVars) -> Result<MediaListEntry> {
        if let Some(list) = self.own_mal() {
            return self.mal_save(list, &vars).await;
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            save_media_list_entry: Option<MediaListEntry>,
        }
        let vars = serde_json::to_value(&vars).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let r = self.graphql(SAVE_MUTATION, vars).await;
        self.sent(r.and_then(|d: Data| d.save_media_list_entry.ok_or_else(|| Error::Decode("SaveMediaListEntry returned null".into()))))
    }

    /// Records that episode `episode` (1-based, AniList numbering) was watched.
    ///
    /// `total_episodes` overrides AniList's count (pass `None` to use it).
    /// Rules:
    /// - progress never goes down;
    /// - status becomes CURRENT, or COMPLETED once `episode == total`;
    /// - an `episode` past `total` (usually a mapping error) is clamped to
    ///   `total` but does not complete the entry;
    /// - a COMPLETED entry is left alone, but see [`WatchedDays`];
    /// - a REPEATING entry keeps REPEATING, and on the last episode becomes
    ///   COMPLETED with `repeat + 1`.
    ///
    /// This reads the entry and then writes an absolute `progress`, so calls
    /// for the same `media_id` must not run concurrently (a slower call for
    /// an earlier episode could otherwise lower the progress).
    pub async fn set_progress(
        &self,
        media_id: u64,
        episode: u32,
        total_episodes: Option<u32>,
    ) -> Result<SaveOutcome> {
        if episode == 0 {
            return Err(Error::InvalidInput("episode numbers start at 1".into()));
        }
        let media = self.media_to_change(media_id).await?;
        self.save_progress(&media, episode, total_episodes, WatchedDays::default()).await
    }

    /// [`Client::set_progress`] for several watched episodes at once: the
    /// furthest counts. One past the entry's end doesn't hide its real last
    /// episode, which completes it. Each with the day it was watched, which
    /// `days.last` is worked out from.
    pub async fn set_furthest(
        &self,
        media_id: u64,
        episodes: &[(u32, Option<FuzzyDate>)],
        days: WatchedDays,
    ) -> Result<SaveOutcome> {
        let media = self.media_to_change(media_id).await?;
        let numbers: Vec<u32> = episodes.iter().map(|(e, _)| *e).collect();
        let Some(episode) = media.furthest(&numbers) else {
            return Err(Error::InvalidInput("episode numbers start at 1".into()));
        };
        let last = episodes.iter().filter(|(e, _)| *e <= episode).filter_map(|(_, day)| *day).max();
        let days = WatchedDays { last, ..days };
        self.save_progress(&media, episode, None, days).await
    }

    async fn save_progress(
        &self,
        media: &Media,
        episode: u32,
        total_episodes: Option<u32>,
        days: WatchedDays,
    ) -> Result<SaveOutcome> {
        let media_id = media.id;
        let total = total_episodes.or(media.episodes).filter(|t| *t > 0);
        // Only the real last episode completes; a clamped one does not.
        let finished = total == Some(episode);
        let episode = total.map_or(episode, |t| episode.min(t));

        let entry = &media.media_list_entry;
        let current = entry.as_ref().and_then(|e| e.progress).unwrap_or(0);
        let status = entry.as_ref().and_then(|e| e.status);
        let vars = |status, repeat| SaveVars {
            id: entry.as_ref().map(|e| e.id),
            media_id,
            status,
            progress: episode,
            repeat,
            started_at: None,
            completed_at: None,
        };

        let save = match (status, entry) {
            (Some(ListStatus::Completed), Some(e)) => {
                return self.fill_dates(e, SaveVars::missing_dates(e, episode, finished, days)).await;
            }
            (_, Some(e)) if episode <= current && status != Some(ListStatus::Planning) => {
                return Ok(SaveOutcome::Unchanged(e.clone()));
            }
            (Some(ListStatus::Repeating), Some(e)) => {
                if finished {
                    vars(ListStatus::Completed, Some(e.repeat.unwrap_or(0) + 1))
                } else {
                    vars(ListStatus::Repeating, None)
                }
            }
            _ => {
                let mut v = vars(
                    if finished {
                        ListStatus::Completed
                    } else {
                        ListStatus::Current
                    },
                    None,
                );
                v.progress = episode.max(current);
                v
            }
        };
        Ok(SaveOutcome::Updated(self.save(save.dated(entry.as_ref(), days)).await?))
    }

    /// Scores `media_id` 1 to 100 (`scoreRaw`, AniList's 100-point scale,
    /// shown in whatever format the user picked), or clears it with `None`. An entry that isn't on the list yet is added
    /// with `status_if_new`; an existing entry keeps its status. With
    /// `watched_to`, the last episode watched, one that goes on after that
    /// (or may) is added as CURRENT instead of COMPLETED: a completed entry
    /// takes no more progress.
    ///
    /// Docs: "SaveMediaListEntry" (<https://docs.anilist.co/reference/mutation>):
    /// `scoreRaw: Int`, "the score of the media in 100 point".
    pub async fn set_score(
        &self,
        media_id: u64,
        score: Option<u8>,
        status_if_new: ListStatus,
        watched_to: Option<u32>,
    ) -> Result<MediaListEntry> {
        if let Some(s) = score
            && !(1..=100).contains(&s)
        {
            return Err(Error::InvalidInput(format!("score {s} is outside 1 to 100")));
        }
        let media = self.media_to_change(media_id).await?;
        let status_if_new = match watched_to {
            Some(n) if status_if_new == ListStatus::Completed && !media.ends_by(n) => ListStatus::Current,
            _ => status_if_new,
        };
        let entry = media.media_list_entry;
        if score.is_none() && entry.is_none() {
            return Err(Error::NotFound(format!("no list entry for AniList media {media_id}")));
        }
        if let Some(list) = self.own_mal() {
            let new = entry.is_none().then_some((status_if_new, media.episodes));
            return self.mal_score(list, media_id, score.map_or(0, u32::from), new).await;
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Vars {
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<u64>,
            media_id: u64,
            #[serde(skip_serializing_if = "Option::is_none")]
            status: Option<ListStatus>,
            score_raw: u32,
        }
        let vars = Vars {
            id: entry.as_ref().map(|e| e.id),
            media_id,
            status: entry.is_none().then_some(status_if_new),
            score_raw: score.map_or(0, u32::from),
        };
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            save_media_list_entry: Option<MediaListEntry>,
        }
        let vars = serde_json::to_value(&vars).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let r = self.graphql(SCORE_MUTATION, vars).await;
        self.sent(r.and_then(|d: Data| d.save_media_list_entry.ok_or_else(|| Error::Decode("SaveMediaListEntry returned null".into()))))
    }

    /// Marks a movie (or any single-episode media) COMPLETED. Already
    /// COMPLETED stays unchanged; REPEATING becomes COMPLETED with `repeat + 1`.
    pub async fn mark_movie_completed(&self, media_id: u64, days: WatchedDays) -> Result<SaveOutcome> {
        let media = self.media_to_change(media_id).await?;
        self.complete(&media, days).await
    }

    async fn fill_dates(&self, entry: &MediaListEntry, vars: Option<SaveVars>) -> Result<SaveOutcome> {
        Ok(match vars {
            Some(vars) => SaveOutcome::Updated(self.save(vars).await?),
            None => SaveOutcome::Unchanged(entry.clone()),
        })
    }

    async fn complete(&self, media: &Media, days: WatchedDays) -> Result<SaveOutcome> {
        let total = media.episodes.filter(|t| *t > 0).unwrap_or(1);
        let entry = &media.media_list_entry;
        let repeat = match entry {
            Some(e) if e.status == Some(ListStatus::Completed) => {
                return self.fill_dates(e, SaveVars::missing_dates(e, total, true, days)).await;
            }
            Some(e) if e.status == Some(ListStatus::Repeating) => Some(e.repeat.unwrap_or(0) + 1),
            _ => None,
        };
        let vars = SaveVars {
            id: entry.as_ref().map(|e| e.id),
            media_id: media.id,
            status: ListStatus::Completed,
            progress: total,
            repeat,
            started_at: None,
            completed_at: None,
        };
        Ok(SaveOutcome::Updated(self.save(vars.dated(entry.as_ref(), days)).await?))
    }

    /// Records something watched as part of a rewatch, on an entry just read
    /// with [`Client::media`].
    ///
    /// - Its first update turns a COMPLETED entry into REPEATING at that
    ///   episode; one that is REPEATING already starts over from there.
    /// - The entry's last episode (or a movie) completes it with
    ///   `repeat + 1`.
    /// - A rewatch that ends earlier, e.g. of one season of an entry that
    ///   spans several, puts the entry back to COMPLETED without counting.
    /// - An entry that was never completed follows the usual rules.
    /// - The entry's dates stay those of the first watch.
    ///
    /// Sending the first update twice can count twice: compare `repeat`
    /// before a retry.
    pub async fn save_rewatch(&self, media: &Media, step: RewatchStep) -> Result<SaveOutcome> {
        if step.episode == Some(0) {
            return Err(Error::InvalidInput("episode numbers start at 1".into()));
        }
        let entry = match &media.media_list_entry {
            Some(e) if matches!(e.status, Some(ListStatus::Completed | ListStatus::Repeating)) => e,
            // Put aside halfway through the rewatch.
            Some(e) if !step.restart && matches!(e.status, Some(ListStatus::Paused | ListStatus::Dropped)) => e,
            _ => {
                return match step.episode {
                    Some(episode) => self.save_progress(media, episode, None, WatchedDays::default()).await,
                    None => self.complete(media, WatchedDays::default()).await,
                };
            }
        };
        let completed = entry.status == Some(ListStatus::Completed);
        let total = media.episodes.filter(|t| *t > 0);
        let current = entry.progress.unwrap_or(0);
        let episode = step.episode.or(total).unwrap_or(1);
        let finished = step.episode.is_none() || total == Some(episode);
        let episode = total.map_or(episode, |t| episode.min(t));
        let (status, progress, repeat) = if completed && !step.restart {
            return Ok(SaveOutcome::Unchanged(entry.clone()));
        } else if finished {
            (ListStatus::Completed, episode, Some(entry.repeat.unwrap_or(0) + 1))
        } else if step.last {
            if completed {
                return Ok(SaveOutcome::Unchanged(entry.clone()));
            }
            (ListStatus::Completed, total.unwrap_or(episode.max(current)), None)
        } else if step.restart || episode > current {
            (ListStatus::Repeating, episode, None)
        } else {
            return Ok(SaveOutcome::Unchanged(entry.clone()));
        };
        let vars = SaveVars {
            id: Some(entry.id),
            media_id: media.id,
            status,
            progress,
            repeat,
            started_at: None,
            completed_at: None,
        };
        Ok(SaveOutcome::Updated(self.save(vars.dated(Some(entry), WatchedDays::default())).await?))
    }
}

/// Those of `ids` that AniList has, see [`mal_only`].
fn on_anilist(ids: &[u64]) -> Vec<u64> {
    ids.iter().copied().filter(|id| mal_only(*id).is_none()).collect()
}

/// AniList's phrases for a token it refuses.
fn is_token_rejection(msg: &str) -> bool {
    let msg = msg.to_ascii_lowercase();
    [
        "invalid token",
        "token expired",
        "token has expired",
        "expired token",
        "unauthorized",
        "unauthenticated",
    ]
    .iter()
    .any(|p| msg.contains(p))
}

/// Whether an answer says that all of AniList's API is off.
fn is_switched_off(msg: &str) -> bool {
    let msg = msg.to_lowercase();
    ["disabled", "unavailable", "maintenance"].iter().any(|w| msg.contains(w))
}

/// AniList answers 403 while its API is switched off or down
/// (<https://docs.anilist.co/guide/considerations>), so it is an outage.
fn unavailable(message: String) -> Error {
    Error::Http { status: StatusCode::SERVICE_UNAVAILABLE.as_u16(), message }
}

fn http_error(status: StatusCode, message: String) -> Error {
    match status.as_u16() {
        401 => Error::Unauthorized(message),
        403 => unavailable(message),
        404 => Error::NotFound(message),
        code => Error::Http {
            status: code,
            message,
        },
    }
}

/// Reads an answer.
fn typed<T: DeserializeOwned>(data: Value) -> Result<T> {
    serde_json::from_value(data).map_err(|e| Error::Decode(e.to_string()))
}

/// GraphQL response envelope.
#[derive(Debug, Deserialize)]
struct GqlResponse {
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    errors: Option<Vec<GqlError>>,
}

#[derive(Debug, Deserialize)]
struct GqlError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    status: Option<u16>,
}
