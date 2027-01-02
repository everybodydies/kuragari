//! MyAnimeList client.
//!
//! Docs: <https://myanimelist.net/apiconfig/references/api/v2>. Reading and
//! changing the user's anime list, and the details of one anime.
//!
//! The docs give no rate limit; an address that asks too much gets 403 for
//! everything, which is taken as "wait a while" ([`Error::RateLimited`]). So
//! the whole list is read in as few requests as it allows, and what anime are
//! about comes from AniList (see [`crate::anilist::Client::with_mal`]).

pub mod login;

use std::sync::Arc;
use std::time::Duration;

use reach::Reach;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedMutexGuard;

use crate::anilist::FuzzyDate;
use crate::error::retry_after_header;
use crate::limit::Gate;
use crate::{AppInfo, Error, Result};

pub use login::{DEFAULT_PORT, Grant, Login, redirect_uri};

/// Most entries one request for the list gives.
const LIST_MAX: usize = 1000;
/// Pages of the list read at most.
const PAGES_MAX: usize = 100;
/// How long nothing is sent after MyAnimeList refused everything.
const BLOCKED: Duration = Duration::from_secs(5 * 60);

/// Where MyAnimeList is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    pub(crate) api: String,
    pub(crate) auth: String,
}

impl Default for Hosts {
    fn default() -> Self {
        Hosts { api: "https://api.myanimelist.net/v2".into(), auth: "https://myanimelist.net/v1/oauth2".into() }
    }
}

impl Hosts {
    /// One server for both, for tests.
    pub fn at(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Hosts { api: format!("{base}/v2"), auth: format!("{base}/v1/oauth2") }
    }
}

/// The docs: "DoS detected etc.".
pub(crate) fn blocked() -> Error {
    Error::RateLimited { retry_after: Some(BLOCKED) }
}

/// Where an anime is on the user's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Watching,
    Completed,
    OnHold,
    Dropped,
    PlanToWatch,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Watching => "watching",
            Status::Completed => "completed",
            Status::OnHold => "on_hold",
            Status::Dropped => "dropped",
            Status::PlanToWatch => "plan_to_watch",
        }
    }
}

/// The user's entry for an anime (`my_list_status`, or `list_status` in the
/// list).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub status: Option<Status>,
    /// 1 to 10, 0 when not rated.
    #[serde(default)]
    pub score: u8,
    /// The answer to a change calls it by its other name.
    #[serde(default, alias = "num_watched_episodes")]
    pub num_episodes_watched: u32,
    #[serde(default)]
    pub is_rewatching: bool,
    #[serde(default)]
    pub num_times_rewatched: u32,
    /// `YYYY-MM-DD`, `YYYY-MM` or `YYYY`.
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub finish_date: Option<String>,
    #[serde(default)]
    pub comments: String,
    /// ISO 8601.
    #[serde(default)]
    pub updated_at: Option<String>,
}

impl Entry {
    /// Unix seconds of the last change.
    pub fn updated(&self) -> Option<i64> {
        self.updated_at.as_deref()?.parse::<jiff::Timestamp>().ok().map(|t| t.as_second())
    }
}

/// `YYYY-MM-DD`, or as much of it as is known.
pub(crate) fn read_date(s: &str) -> Option<FuzzyDate> {
    let mut parts = s.split('-');
    let year = parts.next()?.parse().ok()?;
    let mut part = |most: u32| parts.next().and_then(|p| p.parse().ok()).filter(|n| (1..=most).contains(n));
    let month = part(12);
    let day = month.and_then(|_| part(31));
    Some(FuzzyDate { year: Some(year), month, day })
}

/// What to change in an entry; `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub status: Option<Status>,
    pub is_rewatching: Option<bool>,
    pub num_watched_episodes: Option<u32>,
    pub num_times_rewatched: Option<u32>,
    /// 0 clears it.
    pub score: Option<u8>,
    pub comments: Option<String>,
    /// The docs only name the dates as part of the answer. Other clients
    /// have long sent them.
    pub start_date: Option<FuzzyDate>,
    pub finish_date: Option<FuzzyDate>,
}

impl Edit {
    fn form(&self) -> Vec<(&'static str, String)> {
        let number = |n: Option<u32>| n.map(|n| n.to_string());
        let fields = [
            ("status", self.status.map(|s| s.as_str().to_owned())),
            ("is_rewatching", self.is_rewatching.map(|b| b.to_string())),
            ("num_watched_episodes", number(self.num_watched_episodes)),
            ("num_times_rewatched", number(self.num_times_rewatched)),
            ("score", number(self.score.map(u32::from))),
            ("comments", self.comments.clone()),
            ("start_date", self.start_date.map(FuzzyDate::text)),
            ("finish_date", self.finish_date.map(FuzzyDate::text)),
        ];
        fields.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    #[serde(default)]
    pub large: Option<String>,
    #[serde(default)]
    pub medium: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Titles {
    #[serde(default)]
    pub en: Option<String>,
    #[serde(default)]
    pub ja: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Season {
    pub year: i32,
    /// `winter`, `spring`, `summer` or `fall`.
    pub season: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
}

/// An anime of the same franchise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Related {
    pub node: Anime,
    /// `sequel`, `prequel`, `side_story`, ...
    pub relation_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommended {
    pub node: Anime,
}

/// An anime (`node`). Only [`Client::page`] has all of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Anime {
    pub id: u64,
    pub title: String,
    pub main_picture: Option<Picture>,
    pub alternative_titles: Option<Titles>,
    /// 0 when unknown.
    pub num_episodes: u32,
    /// `tv`, `ova`, `movie`, `special`, `ona`, `music`, ...
    pub media_type: Option<String>,
    /// `finished_airing`, `currently_airing` or `not_yet_aired`.
    pub status: Option<String>,
    pub start_season: Option<Season>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    /// Everyone's average, 1 to 10.
    pub mean: Option<f64>,
    pub my_list_status: Option<Entry>,
    /// `white`, `gray` or `black`: safe for work, maybe not, not.
    pub nsfw: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub synopsis: Option<String>,
    pub genres: Vec<Named>,
    pub num_list_users: u32,
    /// Seconds.
    pub average_episode_duration: u32,
    pub source: Option<String>,
    pub studios: Vec<Named>,
    pub related_anime: Vec<Related>,
    pub recommendations: Vec<Recommended>,
}

/// An anime on the user's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub node: Anime,
    pub list_status: Entry,
}

/// The signed-in user (`GET /users/@me`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct User {
    pub id: u64,
    pub name: String,
}

const NODE_FIELDS: &str = "id,title,main_picture,alternative_titles,num_episodes,media_type,status,start_season,start_date,mean,nsfw";
const ENTRY_FIELDS: &str = "start_date,finish_date,num_times_rewatched,comments";

/// Called with the renewed sign-in, to save it.
type OnRenew = Arc<dyn Fn(&Grant) + Send + Sync>;

/// Authenticated MyAnimeList client. Clones share one sign-in, so a renewed
/// token reaches all of them. `Debug` does not print the token.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    hosts: Hosts,
    client_id: String,
    grant: Arc<tokio::sync::Mutex<Grant>>,
    on_renew: Option<OnRenew>,
    gate: Gate,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("hosts", &self.hosts).field("grant", &"<redacted>").finish_non_exhaustive()
    }
}

/// `{ "error": "invalid_token", "message": "" }`
#[derive(Default, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: String,
    #[serde(default)]
    message: String,
}

async fn check(resp: Response) -> Result<Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let retry_after = retry_after_header(resp.headers());
    let text = resp.text().await.unwrap_or_default();
    let message = match serde_json::from_str::<ErrorBody>(&text) {
        Ok(b) if !b.message.is_empty() => format!("{}: {}", b.error, b.message),
        Ok(b) => b.error,
        Err(_) => text.chars().take(200).collect(),
    };
    Err(match status {
        StatusCode::TOO_MANY_REQUESTS => Error::RateLimited { retry_after },
        StatusCode::FORBIDDEN => blocked(),
        StatusCode::UNAUTHORIZED => Error::Unauthorized(message),
        StatusCode::NOT_FOUND => Error::NotFound(message),
        _ => Error::Http { status: status.as_u16(), message },
    })
}

impl Client {
    /// `client_id` is the id of the user's own app registration; `grant`
    /// comes from [`Login`].
    pub fn new(client_id: impl Into<String>, grant: Grant, hosts: Hosts, app: &AppInfo) -> Self {
        Client {
            http: crate::http_client(app),
            hosts,
            client_id: client_id.into(),
            grant: Arc::new(tokio::sync::Mutex::new(grant)),
            on_renew: None,
            gate: Gate::default(),
        }
    }

    /// Calls `f` with every renewed sign-in, so it can be saved.
    pub fn on_renew(mut self, f: impl Fn(&Grant) + Send + Sync + 'static) -> Self {
        self.on_renew = Some(Arc::new(f));
        self
    }

    /// What the requests of this client and its clones tell of MyAnimeList.
    pub fn reach(&self) -> &Reach {
        &self.gate.reach
    }

    /// Renews the sign-in in place and gives the new access token. The lock is
    /// held meanwhile, because each renewal ends the access token before it.
    /// It goes on when nobody waits for it any more: an answer that isn't
    /// saved would end the sign-in.
    async fn renew(&self, mut grant: OwnedMutexGuard<Grant>) -> Result<String> {
        let c = self.clone();
        let work = async move {
            *grant = login::refresh(&c.http, &c.hosts, &c.client_id, &grant.refresh_token).await?;
            if let Some(f) = &c.on_renew {
                f(&grant);
            }
            Ok(grant.access_token.clone())
        };
        tokio::spawn(work).await.unwrap_or_else(|e| Err(Error::Io(std::io::Error::other(e))))
    }

    async fn token(&self) -> String {
        let grant = self.grant.clone().lock_owned().await;
        let now = grant.access_token.clone();
        if !grant.is_due() {
            return now;
        }
        // A failure doesn't matter yet: if the token really is no good,
        // the request gets a 401 and `send_now` deals with it.
        self.renew(grant).await.unwrap_or(now)
    }

    /// Sends a request (`build` adds its form and query). A 401 renews the
    /// token and tries once more.
    async fn send(&self, method: Method, path: &str, build: impl Fn(RequestBuilder) -> RequestBuilder) -> Result<Response> {
        self.gate.pass(self.send_now(method, path, build)).await
    }

    async fn send_now(&self, method: Method, path: &str, build: impl Fn(RequestBuilder) -> RequestBuilder) -> Result<Response> {
        let attempt = |token: String| {
            let req = build(self.http.request(method.clone(), format!("{}{path}", self.hosts.api)).bearer_auth(token));
            async move { check(req.send().await?).await }
        };
        let used = self.token().await;
        match attempt(used.clone()).await {
            Err(e) if e.is_unauthorized() => {}
            r => return r,
        }
        let token = {
            let grant = self.grant.clone().lock_owned().await;
            // Another request may have renewed it already.
            if grant.access_token == used { self.renew(grant).await? } else { grant.access_token.clone() }
        };
        attempt(token).await
    }

    /// Whose sign-in this is, which also validates it.
    pub async fn user(&self) -> Result<User> {
        Ok(self.send(Method::GET, "/users/@me", |r| r).await?.json().await?)
    }

    /// Everything on the user's list, last changed first.
    pub async fn list(&self) -> Result<Vec<Listed>> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            data: Vec<serde_json::Value>,
            #[serde(default)]
            paging: Paging,
        }
        #[derive(Default, Deserialize)]
        struct Paging {
            next: Option<String>,
        }
        let fields = format!("{NODE_FIELDS},list_status{{{ENTRY_FIELDS}}}");
        let mut out = Vec::new();
        for page in 0..PAGES_MAX {
            let (limit, offset) = (LIST_MAX.to_string(), (page * LIST_MAX).to_string());
            // Without `nsfw` it leaves some of the user's own entries out.
            let query = [("fields", fields.as_str()), ("limit", &limit), ("offset", &offset), ("sort", "list_updated_at"), ("nsfw", "true")];
            let p: Page = self.send(Method::GET, "/users/@me/animelist", |r| r.query(&query)).await?.json().await?;
            // One we can't read is left out, not the list.
            out.extend(p.data.into_iter().filter_map(|v| serde_json::from_value::<Listed>(v).ok()));
            if p.paging.next.is_none() {
                break;
            }
        }
        Ok(out)
    }

    async fn anime_with(&self, id: u64, fields: &str) -> Result<Anime> {
        Ok(self.send(Method::GET, &format!("/anime/{id}"), |r| r.query(&[("fields", fields), ("nsfw", "true")])).await?.json().await?)
    }

    /// One anime with the user's entry, and what it was made from.
    pub async fn anime(&self, id: u64) -> Result<Anime> {
        self.anime_with(id, &format!("{NODE_FIELDS},source,my_list_status{{{ENTRY_FIELDS}}}")).await
    }

    /// One anime with everything a page about it shows.
    pub async fn page(&self, id: u64) -> Result<Anime> {
        let more = "end_date,synopsis,genres,num_list_users,average_episode_duration,source,studios";
        let fields = format!("{NODE_FIELDS},my_list_status{{{ENTRY_FIELDS}}},{more},related_anime{{{NODE_FIELDS}}},recommendations{{{NODE_FIELDS}}}");
        self.anime_with(id, &fields).await
    }

    /// Changes the user's entry of `id`, or adds one. Fields that aren't
    /// sent stay as they are.
    pub async fn save(&self, id: u64, edit: &Edit) -> Result<Entry> {
        if edit.score.is_some_and(|s| s > 10) {
            return Err(Error::InvalidInput("a score is 0 to 10".into()));
        }
        let form = edit.form();
        if form.is_empty() {
            return Err(Error::InvalidInput("nothing to change".into()));
        }
        Ok(self.send(Method::PATCH, &format!("/anime/{id}/my_list_status"), |r| r.form(&form)).await?.json().await?)
    }

    /// Takes `id` off the user's list. One already gone counts as done.
    pub async fn delete(&self, id: u64) -> Result<()> {
        match self.send(Method::DELETE, &format!("/anime/{id}/my_list_status"), |r| r).await {
            Ok(_) | Err(Error::NotFound(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// The page of an anime on the web.
pub fn website(id: u64) -> String {
    format!("https://myanimelist.net/anime/{id}")
}

/// The same of a manga or novel.
pub fn manga_website(id: u64) -> String {
    format!("https://myanimelist.net/manga/{id}")
}
