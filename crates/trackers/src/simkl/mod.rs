//! Simkl API client (AUTH V2; sign-ins made with V1 keep working until
//! Simkl ends them).
//!
//! Docs: <https://api.simkl.org>. Every request carries the documented
//! required URL parameters `client_id`, `app-name`, `app-version` and a
//! `User-Agent: name/version` header ("Headers and required parameters",
//! <https://api.simkl.org/conventions/headers>). We also send the
//! `simkl-api-key` header, which the same page lists as an accepted
//! alternative for the client id.

mod browse;
mod entry;
mod library;
mod page;
mod pin;
mod rewatch;
mod search;

use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use reach::Reach;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::retry_after_header;
use crate::limit::Gate;
use crate::{AppInfo, Error, MediaKind, MediaRef, Result};

pub use browse::{Airs, Browse, Finale, Found, Order, Page, Scheduled, SeasonEnds};
pub use entry::{EntryEdit, EpisodeState, Episodes, Finished, NO_DATE, NOTE_LENGTH, Progress};
pub use library::{LibrarySnapshot, ListItem, ListName};
pub use page::{Linked, TitlePage, web_url};
pub use pin::{Grant, PinCode, PinFlow, PollResult};
pub use rewatch::Rewatched;
pub use search::{Catalog, Title};

/// Production API host.
pub const DEFAULT_BASE_URL: &str = "https://api.simkl.com";

/// Request plumbing shared by [`Client`] and [`PinFlow`].
#[derive(Debug, Clone)]
struct Api {
    http: reqwest::Client,
    /// Hands redirects back instead of following them; built when first used.
    unfollowed: Arc<OnceLock<reqwest::Client>>,
    base_url: String,
    app: AppInfo,
}

impl Api {
    fn new(base_url: &str, app: AppInfo) -> Self {
        Self {
            http: crate::http_client(&app),
            unfollowed: Arc::default(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            app,
        }
    }

    fn request(
        &self,
        method: Method,
        path: &str,
        client_id: &str,
        token: Option<&str>,
    ) -> RequestBuilder {
        let req = self.request_on(&self.http, method, path, client_id);
        match token {
            Some(token) => req.bearer_auth(token),
            None => req,
        }
    }

    /// A request whose redirect is the answer. Without a sign-in.
    fn request_unfollowed(&self, method: Method, path: &str, client_id: &str) -> Result<RequestBuilder> {
        let http = match self.unfollowed.get() {
            Some(c) => c,
            None => {
                let c = crate::http_builder(&self.app).redirect(reqwest::redirect::Policy::none()).build()?;
                self.unfollowed.get_or_init(|| c)
            }
        };
        Ok(self.request_on(http, method, path, client_id))
    }

    fn request_on(&self, http: &reqwest::Client, method: Method, path: &str, client_id: &str) -> RequestBuilder {
        self.identified(http.request(method, format!("{}{}", self.base_url, path)), client_id).header("simkl-api-key", client_id)
    }

    /// What every request says about the app.
    fn identified(&self, req: RequestBuilder, client_id: &str) -> RequestBuilder {
        req.query(&[
            ("client_id", client_id),
            ("app-name", self.app.name.as_str()),
            ("app-version", self.app.version.as_str()),
        ])
    }
}

/// Error envelope, "Errors and status codes"
/// (<https://api.simkl.org/conventions/errors>):
/// `{ "error": "client_id_failed", "code": 412, "message": "..." }`.
#[derive(Debug, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: Option<String>,
    /// `error_description` is the `/oauth2` endpoints' name for it.
    #[serde(default, alias = "error_description")]
    message: Option<String>,
}

/// Maps non-success statuses to [`Error`] following the retry table on the
/// Errors page: 429 / 5xx retry, 401 re-authenticate, other 4xx permanent.
async fn check(resp: Response) -> Result<Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let retry_after = retry_after_header(resp.headers());
    let text = resp.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ErrorBody>(&text)
        .ok()
        .and_then(|b| match (b.error, b.message) {
            (Some(e), Some(m)) => Some(format!("{e}: {m}")),
            (e, m) => e.or(m),
        })
        .unwrap_or_else(|| text.chars().take(200).collect());
    Err(match status {
        StatusCode::TOO_MANY_REQUESTS => Error::RateLimited { retry_after },
        StatusCode::UNAUTHORIZED => Error::Unauthorized(message),
        StatusCode::NOT_FOUND => Error::NotFound(message),
        _ => Error::Http {
            status: status.as_u16(),
            message,
        },
    })
}

/// Result of [`Client::mark_watched`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkResult {
    /// Simkl matched the item and recorded it. Counts are those reported in
    /// `added`; they are 0 when the item was already in the user's history.
    Added {
        movies: u32,
        shows: u32,
        episodes: u32,
    },
    /// Simkl could not match the ids (`not_found` was non-empty). Retrying
    /// unchanged will not help.
    NotFound,
}

/// The signed-in user, from `GET /users/settings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: Option<u64>,
    pub name: String,
    pub avatar: Option<String>,
    /// `free`, `pro` or `vip`.
    pub account_type: Option<String>,
}

/// Renew the access token when it has less than this left.
const RENEW_BEFORE: Duration = Duration::from_secs(24 * 3600);

/// Called with the renewed sign-in, to save it.
type OnRenew = Arc<dyn Fn(&Grant) + Send + Sync>;

/// Authenticated Simkl client. Clones share one sign-in, so a renewed token
/// reaches all of them. `Debug` does not print the token.
#[derive(Clone)]
pub struct Client {
    api: Api,
    client_id: String,
    grant: Arc<tokio::sync::Mutex<Grant>>,
    on_renew: Option<OnRenew>,
    gate: Gate,
    /// Host of the trending and calendar files.
    files_url: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("api", &self.api)
            .field("client_id", &self.client_id)
            .field("grant", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl Client {
    /// `client_id` is the id of the user's own Simkl app registration;
    /// `grant` comes from [`PinFlow`].
    pub fn new(client_id: impl Into<String>, grant: Grant) -> Self {
        Self::with_options(client_id, grant, DEFAULT_BASE_URL, AppInfo::default())
    }

    pub fn with_options(
        client_id: impl Into<String>,
        grant: Grant,
        base_url: &str,
        app: AppInfo,
    ) -> Self {
        Self {
            api: Api::new(base_url, app),
            client_id: client_id.into(),
            grant: Arc::new(tokio::sync::Mutex::new(grant)),
            on_renew: None,
            gate: Gate::default(),
            files_url: browse::FILES_URL.to_owned(),
        }
    }

    /// Reads the files for everyone from another host, for tests.
    pub fn files_from(mut self, url: &str) -> Self {
        self.files_url = url.trim_end_matches('/').to_owned();
        self
    }

    /// Calls `f` with every renewed sign-in, so it can be saved.
    pub fn on_renew(mut self, f: impl Fn(&Grant) + Send + Sync + 'static) -> Self {
        self.on_renew = Some(Arc::new(f));
        self
    }

    /// What the requests of this client and its clones tell of Simkl.
    pub fn reach(&self) -> &Reach {
        &self.gate.reach
    }

    /// Ends the sign-in on Simkl's side (AUTH V2 only).
    pub async fn revoke(&self) -> Result<()> {
        let refresh = self.grant.lock().await.refresh_token.clone();
        match refresh {
            Some(t) => self.api.revoke(&self.client_id, &t).await,
            None => Ok(()),
        }
    }

    /// The access token to send, renewed first when it is about to run out.
    async fn token(&self) -> String {
        let mut grant = self.grant.lock().await;
        if grant.expires_within(RENEW_BEFORE) {
            // A failure doesn't matter yet: if the token really is no good,
            // the request gets a 401 and `send` deals with it.
            let _ = self.renew(&mut grant).await;
        }
        grant.access_token.clone()
    }

    /// Renews the sign-in in place. The lock is held meanwhile, because each
    /// renewal ends the access token before it.
    async fn renew(&self, grant: &mut Grant) -> Result<()> {
        let Some(refresh) = grant.refresh_token.clone() else {
            return Err(Error::Unauthorized("the sign-in can't be renewed".into()));
        };
        *grant = self.api.refresh(&self.client_id, &refresh).await?;
        if let Some(f) = &self.on_renew {
            f(grant);
        }
        Ok(())
    }

    /// Sends a request (`build` adds its body and query). A 401 renews the
    /// token and tries once more. After a 429 nothing is sent until the
    /// wait Simkl asked for is over.
    async fn send(
        &self,
        method: Method,
        path: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<Response> {
        self.gate.pass(self.send_now(method, path, build)).await
    }

    async fn send_now(
        &self,
        method: Method,
        path: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<Response> {
        let attempt = |token: String| {
            let req = self.api.request(method.clone(), path, &self.client_id, Some(&token));
            let req = build(req);
            async move { check(req.send().await?).await }
        };
        let used = self.token().await;
        let denied = match attempt(used.clone()).await {
            Err(e) if e.is_unauthorized() => e,
            r => return r,
        };
        let token = {
            let mut grant = self.grant.lock().await;
            // Another request may have renewed it already.
            if grant.access_token == used {
                if grant.is_legacy() {
                    return Err(denied);
                }
                self.renew(&mut grant).await?;
            }
            grant.access_token.clone()
        };
        attempt(token).await
    }

    /// Validates the token and returns the user name.
    ///
    /// Docs: "Get the authenticated user's settings", `GET /users/settings`
    /// (<https://api.simkl.org/api-reference/simkl/get-user-settings>).
    /// Response: `{ "user": { "name", "avatar", ... }, "account": { "id", "type", ... }, ... }`.
    pub async fn user(&self) -> Result<User> {
        #[derive(Deserialize)]
        struct Settings {
            user: SettingsUser,
            #[serde(default)]
            account: Option<Account>,
        }
        #[derive(Deserialize)]
        struct SettingsUser {
            name: String,
            #[serde(default)]
            avatar: Option<String>,
        }
        #[derive(Deserialize)]
        struct Account {
            #[serde(default)]
            id: Option<u64>,
            #[serde(default, rename = "type")]
            kind: Option<String>,
        }

        let resp = self.send(Method::GET, "/users/settings", |r| r).await?;
        let s: Settings = resp.json().await?;
        let account = s.account;
        Ok(User {
            id: account.as_ref().and_then(|a| a.id),
            name: s.user.name,
            avatar: s.user.avatar.filter(|a| !a.is_empty()),
            account_type: account.and_then(|a| a.kind),
        })
    }

    /// Adds a finished movie or episode to the user's history, watched at
    /// [`MediaRef::watched_at`], or now when that is not set.
    pub async fn mark_watched(&self, media: &MediaRef) -> Result<MarkResult> {
        let at = media.watched_time().unwrap_or_else(SystemTime::now);
        self.mark_watched_at(media, at).await
    }

    /// Adds a finished movie or episode to the user's history.
    ///
    /// Docs: "Add to History", `POST /sync/history`
    /// (<https://api.simkl.org/api-reference/simkl/add-to-history>). Success is
    /// `201` with `{ "added": {...}, "not_found": { "movies": [], "shows": [], "episodes": [] } }`;
    /// the docs say to branch on `not_found` being empty, not on the status.
    pub async fn mark_watched_at(
        &self,
        media: &MediaRef,
        watched_at: SystemTime,
    ) -> Result<MarkResult> {
        let body = history_body(media, &crate::iso8601(watched_at))?;
        let resp = self.send(Method::POST, "/sync/history", |r| r.json(&body)).await?;
        let parsed: HistoryResponse = resp.json().await?;
        let nf = parsed.not_found.unwrap_or_default();
        if !nf.is_empty() {
            return Ok(MarkResult::NotFound);
        }
        let added = parsed.added.unwrap_or_default();
        Ok(MarkResult::Added {
            movies: added.movies,
            shows: added.shows,
            episodes: added.episodes,
        })
    }
}

/// Most updates [`Client::mark_all_watched`] takes. The docs give no limit;
/// this keeps one request, and what a failed one holds up, small.
pub const MARK_ALL_MAX: usize = 100;

/// Result of [`Client::mark_all_watched`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkedAll {
    /// For each update in the order given, whether Simkl matched it.
    pub found: Vec<bool>,
    /// How many Simkl reported as not found in a way that doesn't say which
    /// of them they are.
    pub unplaced: usize,
}

impl MarkedAll {
    fn read(sent: &[MediaRef], bodies: &[Value], nf: &NotFound) -> Self {
        let mut out = MarkedAll { found: vec![true; sent.len()], unplaced: 0 };
        // `not_found` "carries the verbatim input", so its ids are ours.
        let ids: Vec<Option<&Value>> = bodies.iter().map(|b| entry_of(b).and_then(|(_, e)| e.get("ids"))).collect();
        let films = nf.movies.iter().map(|m| (MediaKind::Movie, m));
        let shows = nf.shows.iter().chain(&nf.anime).chain(&nf.episodes).map(|m| (MediaKind::Episode, m));
        for (kind, missing) in films.chain(shows) {
            let numbers = numbers_in(missing);
            let mut placed = false;
            for (i, media) in sent.iter().enumerate() {
                let same = missing.get("ids").is_some() && missing.get("ids") == ids[i];
                let listed = numbers.is_empty()
                    || numbers.iter().any(|&(season, episode)| {
                        Some(episode) == media.episode && season.is_none_or(|s| s == media.season.unwrap_or(1))
                    });
                // TMDB numbers films and shows apart.
                if same && listed && media.kind == kind {
                    out.found[i] = false;
                    placed = true;
                }
            }
            if !placed {
                out.unplaced += 1;
            }
        }
        out
    }
}

/// Whether `media` has what an update needs (an id, and an episode's number).
pub fn can_mark(media: &MediaRef) -> bool {
    history_body(media, "").is_ok()
}

/// The list a [`history_body`] puts its title in, and the title.
fn entry_of(body: &Value) -> Option<(&str, &Value)> {
    let (list, entries) = body.as_object()?.iter().next()?;
    Some((list.as_str(), entries.get(0)?))
}

/// The (season, episode) numbers a title in a body lists.
fn numbers_in(entry: &Value) -> Vec<(Option<u32>, u32)> {
    let number = |v: &Value| v.get("number").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<_> = list(entry, "episodes").iter().filter_map(|e| Some((None, number(e)?))).collect();
    for season in list(entry, "seasons") {
        out.extend(list(&season, "episodes").iter().filter_map(|e| Some((number(&season), number(e)?))));
    }
    out
}

/// One body for several [`history_body`]s: the episodes of a title go
/// together under it.
fn merged_body(bodies: &[Value]) -> Value {
    let mut lists: Map<String, Value> = Map::new();
    for (list, entry) in bodies.iter().filter_map(entry_of) {
        let slot = lists.entry(list).or_insert_with(|| json!([]));
        let Some(titles) = slot.as_array_mut() else { continue };
        let same = titles.iter_mut().find(|t| list != "movies" && head(t) == head(entry));
        match same {
            Some(title) => {
                append(title, entry, "episodes");
                for season in entry.get("seasons").and_then(Value::as_array).into_iter().flatten() {
                    let known = title.get_mut("seasons").and_then(Value::as_array_mut);
                    match known.and_then(|all| all.iter_mut().find(|s| s.get("number") == season.get("number"))) {
                        Some(s) => append(s, season, "episodes"),
                        None => append(title, &json!({ "seasons": [season] }), "seasons"),
                    }
                }
            }
            None => titles.push(entry.clone()),
        }
    }
    Value::Object(lists)
}

/// A title in a body without its episodes.
fn head(entry: &Value) -> Map<String, Value> {
    let mut m = entry.as_object().cloned().unwrap_or_default();
    m.retain(|k, _| k != "seasons" && k != "episodes");
    m
}

/// Adds what `from` lists under `key` to `to`.
fn append(to: &mut Value, from: &Value, key: &str) {
    let Some(more) = from.get(key).and_then(Value::as_array) else { return };
    match to.get_mut(key).and_then(Value::as_array_mut) {
        Some(all) => all.extend(more.iter().cloned()),
        None => to[key] = json!(more),
    }
}

impl Client {
    /// Adds several finished movies and episodes to the user's history in
    /// one request, each watched at [`MediaRef::watched_at`] (or now). At
    /// most [`MARK_ALL_MAX`], and only what [`can_mark`] accepts.
    ///
    /// Docs: "Add to History", "Tracker apps batch catch-up syncs by sending
    /// every newly-watched item in one call"; what was in the history
    /// already stays as it is.
    pub async fn mark_all_watched(&self, media: &[MediaRef]) -> Result<MarkedAll> {
        let now = SystemTime::now();
        let bodies: Vec<Value> = media
            .iter()
            .map(|m| history_body(m, &crate::iso8601(m.watched_time().unwrap_or(now))))
            .collect::<Result<_>>()?;
        let body = merged_body(&bodies);
        let resp = self.send(Method::POST, "/sync/history", |r| r.json(&body)).await?;
        let parsed: HistoryResponse = resp.json().await?;
        Ok(MarkedAll::read(media, &bodies, &parsed.not_found.unwrap_or_default()))
    }
}

/// What kind of title a [`Client::watched_status`] lookup is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LookupKind {
    Movie,
    Show,
}

/// The user's state for one title, from [`Client::watched_status`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchState {
    /// Simkl knows the title (`result` was not `"not_found"`).
    pub found: bool,
    /// Simkl's own id for the title, when found.
    pub simkl: Option<u64>,
    /// Watched or being watched.
    pub watched: bool,
    /// Watchlist: `watching`, `completed`, `plantowatch`, `hold`,
    /// `dropped`, or `None` when the title is in no list.
    pub list: Option<String>,
    /// ISO-8601 time of the last watch event.
    pub last_watched_at: Option<String>,
    /// Shows only (`extended=counters`).
    pub episodes_watched: Option<u32>,
    pub episodes_aired: Option<u32>,
    pub episodes_total: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct WatchedEntry {
    #[serde(default)]
    result: Value,
    #[serde(default)]
    simkl: Option<u64>,
    #[serde(default)]
    list: Option<String>,
    #[serde(default)]
    last_watched_at: Option<String>,
    #[serde(default)]
    episodes_watched: Option<u32>,
    #[serde(default)]
    episodes_aired: Option<u32>,
    #[serde(default)]
    episodes_total: Option<u32>,
}

impl WatchedEntry {
    fn into_state(self) -> WatchState {
        let found = !matches!(&self.result, Value::String(s) if s == "not_found");
        WatchState {
            found,
            simkl: self.simkl,
            watched: self.result == Value::Bool(true),
            list: self.list.filter(|l| !l.is_empty()),
            last_watched_at: self.last_watched_at.filter(|t| !t.is_empty()),
            episodes_watched: self.episodes_watched,
            episodes_aired: self.episodes_aired,
            episodes_total: self.episodes_total,
        }
    }
}

/// Body of `POST /sync/watched` for one title: its ids (as strings, as in
/// the schema) and its type, which the docs recommend sending.
pub(crate) fn watched_body(kind: LookupKind, ids: &crate::Ids) -> Result<Value> {
    let mut out = Map::new();
    let mut put = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|s| !s.is_empty()) {
            out.insert(k.to_owned(), Value::String(v));
        }
    };
    put("tmdb", ids.tmdb.map(|v| v.to_string()));
    put("imdb", ids.imdb.clone());
    put("tvdb", ids.tvdb.map(|v| v.to_string()));
    put("anilist", ids.anilist.map(|v| v.to_string()));
    put("mal", ids.mal.map(|v| v.to_string()));
    if let Some(id) = ids.simkl {
        out.insert("simkl".into(), json!(id));
    }
    if out.is_empty() {
        return Err(Error::InvalidInput("title has no id Simkl can look up".into()));
    }
    let kind = match kind {
        LookupKind::Movie => "movie",
        LookupKind::Show => "show",
    };
    Ok(json!([{ "ids": out, "type": kind }]))
}

impl Client {
    /// The user's watch state for one movie or show.
    ///
    /// Docs: "Look up watched status for items", `POST /sync/watched`
    /// (<https://api.simkl.org/api-reference/simkl/get-watched>). It takes an
    /// array of `{ "ids", "type" }` and answers a parallel array of
    /// `{ "result": true | false | "not_found", "list", "last_watched_at",
    /// "episodes_watched", ... }`; `extended=counters` adds the episode
    /// totals for shows. The docs reserve it for apps that don't cache the
    /// whole library, which Kuragari doesn't. An empty request answers `null`.
    pub async fn watched_status(&self, kind: LookupKind, ids: &crate::Ids) -> Result<WatchState> {
        let body = watched_body(kind, ids)?;
        let resp = self
            .send(Method::POST, "/sync/watched", |r| {
                let r = r.json(&body);
                if kind == LookupKind::Show { r.query(&[("extended", "counters")]) } else { r }
            })
            .await?;
        let entries: Option<Vec<WatchedEntry>> = resp.json().await?;
        Ok(entries
            .and_then(|e| e.into_iter().next())
            .map(WatchedEntry::into_state)
            .unwrap_or_default())
    }
}

#[derive(Debug, Deserialize)]
struct HistoryResponse {
    #[serde(default)]
    added: Option<Added>,
    #[serde(default)]
    not_found: Option<NotFound>,
}

#[derive(Debug, Default, Deserialize)]
struct Added {
    #[serde(default)]
    movies: u32,
    #[serde(default)]
    shows: u32,
    #[serde(default)]
    episodes: u32,
}

#[derive(Debug, Default, Deserialize)]
struct NotFound {
    #[serde(default)]
    movies: Vec<Value>,
    /// Not in the docs' example, but anime can be sent under its own key.
    #[serde(default)]
    anime: Vec<Value>,
    #[serde(default)]
    shows: Vec<Value>,
    #[serde(default)]
    episodes: Vec<Value>,
}

impl NotFound {
    fn is_empty(&self) -> bool {
        [&self.movies, &self.shows, &self.anime, &self.episodes].into_iter().all(Vec::is_empty)
    }
}

/// Builds the `POST /sync/history` body.
///
/// Ids are sent as strings, as in the schema ("TMDb ID. Example: `"296"`").
/// The docs say "Send every ID you have on writes — Simkl picks the first that
/// resolves", with `title` + `year` as a fallback.
///
/// Episodes ("Specific episodes only" in the Granularity section):
/// `{ "shows": [{ "ids", "seasons": [{ "number", "episodes": [{ "number", "watched_at" }] }] }] }`.
/// With series ids (tvdb/tmdb/imdb) the season/episode numbers are Jellyfin's
/// TVDB-style numbers, so `use_tvdb_anime_seasons: true` is set when a TVDB id
/// is present (per-item option table: "Use when syncing from
/// Plex/Sonarr/Kodi/Jellyfin"; it only affects anime). With only AniList/MAL
/// ids (one entry per season), the episode is sent with the top-level
/// `episodes[]` shorthand, which the docs describe for anime sequential
/// numbering. With `ids.simkl` only that id is sent.
pub(crate) fn history_body(media: &MediaRef, watched_at: &str) -> Result<Value> {
    let ids = &media.ids;
    let mut out_ids = Map::new();
    let put = |m: &mut Map<String, Value>, k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|s| !s.is_empty()) {
            m.insert(k.to_owned(), Value::String(v));
        }
    };

    // A title picked by hand goes by Simkl's own id alone: any other id (or
    // the title) could lead back to the match the user corrected.
    if let Some(id) = ids.simkl {
        let mut item = Map::new();
        item.insert("ids".into(), json!({ "simkl": id }));
        if media.kind == MediaKind::Movie {
            item.insert("watched_at".into(), json!(watched_at));
            return Ok(json!({ "movies": [item] }));
        }
        let number = media
            .episode
            .ok_or_else(|| Error::InvalidInput("episode number missing".into()))?;
        let ep = json!({ "number": number, "watched_at": watched_at });
        if media.flat {
            item.insert("episodes".into(), json!([ep]));
            return Ok(json!({ "anime": [item] }));
        }
        let season = media.season.unwrap_or(1);
        item.insert("seasons".into(), json!([{ "number": season, "episodes": [ep] }]));
        return Ok(json!({ "shows": [item] }));
    }

    match media.kind {
        MediaKind::Movie => {
            put(&mut out_ids, "tmdb", ids.tmdb.map(|v| v.to_string()));
            put(&mut out_ids, "imdb", ids.imdb.clone());
            put(&mut out_ids, "anilist", ids.anilist.map(|v| v.to_string()));
            put(&mut out_ids, "mal", ids.mal.map(|v| v.to_string()));
            if out_ids.is_empty() {
                return Err(Error::InvalidInput(
                    "movie has no tmdb/imdb/anilist/mal id".into(),
                ));
            }
            let mut movie = item_head(media, out_ids);
            movie.insert("watched_at".into(), json!(watched_at));
            Ok(json!({ "movies": [movie] }))
        }
        MediaKind::Episode => {
            let episode = media
                .episode
                .ok_or_else(|| Error::InvalidInput("episode number missing".into()))?;
            let ep = json!({ "number": episode, "watched_at": watched_at });

            put(&mut out_ids, "tvdb", ids.tvdb.map(|v| v.to_string()));
            put(&mut out_ids, "tmdb", ids.tmdb.map(|v| v.to_string()));
            put(&mut out_ids, "imdb", ids.imdb.clone());
            let has_series_ids = !out_ids.is_empty();

            let show = if has_series_ids {
                let season = media.season.unwrap_or(1);
                let mut show = item_head(media, out_ids);
                if ids.tvdb.is_some() {
                    show.insert("use_tvdb_anime_seasons".into(), json!(true));
                }
                show.insert(
                    "seasons".into(),
                    json!([{ "number": season, "episodes": [ep] }]),
                );
                show
            } else {
                put(&mut out_ids, "anilist", ids.anilist.map(|v| v.to_string()));
                put(&mut out_ids, "mal", ids.mal.map(|v| v.to_string()));
                if out_ids.is_empty() {
                    return Err(Error::InvalidInput(
                        "episode has no tvdb/tmdb/imdb/anilist/mal id".into(),
                    ));
                }
                let mut show = item_head(media, out_ids);
                show.insert("episodes".into(), json!([ep]));
                show
            };
            Ok(json!({ "shows": [show] }))
        }
    }
}

fn item_head(media: &MediaRef, ids: Map<String, Value>) -> Map<String, Value> {
    let mut m = Map::new();
    if !media.title.is_empty() {
        m.insert("title".into(), json!(media.title));
    }
    if let Some(y) = media.year {
        m.insert("year".into(), json!(y));
    }
    m.insert("ids".into(), Value::Object(ids));
    m
}

// ----- Ratings ------------------------------------------------------------------

/// Which list [`Client::ratings`] reads. Simkl keeps anime apart from
/// other shows, so a show's rating can be in either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RatedType {
    Movies,
    Shows,
    Anime,
}

impl RatedType {
    fn as_str(self) -> &'static str {
        match self {
            RatedType::Movies => "movies",
            RatedType::Shows => "shows",
            RatedType::Anime => "anime",
        }
    }
}

/// Result of [`Client::rate`] and [`Client::remove_rating`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateResult {
    /// Saved (or cleared). `status` is the list Simkl filed a newly rated
    /// title under (`completed`, `watching`, `plantowatch`), when it said.
    Saved { status: Option<String> },
    /// Simkl couldn't match the ids, or refused the value.
    NotFound,
}

/// Body of `POST /sync/ratings` (`rating: Some`) or `/sync/ratings/remove`.
///
/// Docs: "Add Ratings" (<https://api.simkl.org/api-reference/simkl/add-ratings>):
/// `{ "movies": [{ "rating", "ids", "title", "year" }], "shows": [...] }`, ids as
/// strings, every id we have; out-of-range values are dropped into
/// `not_found` with a 201, so they are refused here. "Remove Ratings" takes
/// the same body without `rating`.
pub(crate) fn rating_body(
    kind: LookupKind,
    title: &str,
    year: Option<u32>,
    ids: &crate::Ids,
    rating: Option<u8>,
) -> Result<Value> {
    if let Some(r) = rating
        && !(1..=10).contains(&r)
    {
        return Err(Error::InvalidInput(format!("rating {r} is outside 1 to 10")));
    }
    let Value::Array(mut items) = watched_body(kind, ids)? else {
        return Err(Error::InvalidInput("no ids".into()));
    };
    let Some(Value::Object(mut item)) = items.pop() else {
        return Err(Error::InvalidInput("no ids".into()));
    };
    item.remove("type");
    if !title.is_empty() {
        item.insert("title".into(), json!(title));
    }
    if let Some(y) = year {
        item.insert("year".into(), json!(y));
    }
    if let Some(r) = rating {
        item.insert("rating".into(), json!(r));
    }
    let key = match kind {
        LookupKind::Movie => "movies",
        LookupKind::Show => "shows",
    };
    Ok(json!({ key: [Value::Object(item)] }))
}

#[derive(Debug, Deserialize)]
struct RateResponse {
    #[serde(default)]
    added: Option<RateAdded>,
    #[serde(default)]
    not_found: Option<NotFound>,
}

#[derive(Debug, Default, Deserialize)]
struct RateAdded {
    #[serde(default)]
    statuses: Vec<RateStatus>,
}

#[derive(Debug, Deserialize)]
struct RateStatus {
    #[serde(default)]
    response: Option<RateStatusResponse>,
}

#[derive(Debug, Deserialize)]
struct RateStatusResponse {
    #[serde(default)]
    status: Option<String>,
}

impl Client {
    /// Rates a movie or show 1 to 10, replacing any earlier rating.
    ///
    /// Docs: "Add Ratings", `POST /sync/ratings`. Success is `201` with
    /// `added.statuses[]` and an empty `not_found`; a title that isn't on
    /// the user's list is filed under `completed`, `watching` or
    /// `plantowatch` (reported per item in `statuses[].response.status`).
    pub async fn rate(
        &self,
        kind: LookupKind,
        title: &str,
        year: Option<u32>,
        ids: &crate::Ids,
        rating: u8,
    ) -> Result<RateResult> {
        let body = rating_body(kind, title, year, ids, Some(rating))?;
        self.send_rating("/sync/ratings", &body).await
    }

    /// Clears the user's rating of a movie or show; the title stays on
    /// their list.
    ///
    /// Docs: "Remove Ratings", `POST /sync/ratings/remove`, same body as
    /// [`Client::rate`] without `rating`.
    pub async fn remove_rating(
        &self,
        kind: LookupKind,
        title: &str,
        year: Option<u32>,
        ids: &crate::Ids,
    ) -> Result<RateResult> {
        let body = rating_body(kind, title, year, ids, None)?;
        self.send_rating("/sync/ratings/remove", &body).await
    }

    async fn send_rating(&self, path: &str, body: &Value) -> Result<RateResult> {
        let resp = self.send(Method::POST, path, |r| r.json(body)).await?;
        let parsed: RateResponse = resp.json().await?;
        let nf = parsed.not_found.unwrap_or_default();
        if !nf.is_empty() {
            return Ok(RateResult::NotFound);
        }
        let status = parsed
            .added
            .unwrap_or_default()
            .statuses
            .into_iter()
            .find_map(|s| s.response.and_then(|r| r.status));
        Ok(RateResult::Saved { status })
    }

    /// Every title of one type the user rated.
    ///
    /// Docs: "Get the user's rated items", `GET /sync/ratings/{type}/{rating}`
    /// with the full `1,2,...,10` list, which keeps only rated rows. Call it
    /// only when the type's `rated_at` moved in [`Client::activities`].
    pub async fn ratings(&self, kind: RatedType) -> Result<Vec<Rated>> {
        let path = format!("/sync/ratings/{}/1,2,3,4,5,6,7,8,9,10", kind.as_str());
        let resp = self.send(Method::GET, &path, |r| r).await?;
        // An empty result is `{}` (or, by the same quirk as /sync/watched, `null`).
        let body: Option<Value> = resp.json().await?;
        Ok(body.map(|b| parse_rated(&b)).unwrap_or_default())
    }
}

/// One title the user rated, from [`Client::ratings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    /// Simkl's own id for the title.
    pub simkl: Option<u64>,
    pub ids: crate::Ids,
    /// 1..=10.
    pub rating: u32,
}

impl Rated {
    /// Whether this is the title with Simkl id `simkl` (from
    /// [`WatchState::simkl`]), or failing that, one sharing an external id.
    pub fn is(&self, simkl: Option<u64>, ids: &crate::Ids) -> bool {
        if let (Some(a), Some(b)) = (self.simkl, simkl) {
            return a == b;
        }
        let a = &self.ids;
        (a.tvdb.is_some() && a.tvdb == ids.tvdb)
            || (a.tmdb.is_some() && a.tmdb == ids.tmdb)
            || (a.imdb.is_some() && a.imdb == ids.imdb)
            || (a.anilist.is_some() && a.anilist == ids.anilist)
            || (a.mal.is_some() && a.mal == ids.mal)
    }
}

/// A JSON id that Simkl sends as a number or a numeric string.
fn id_u64(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The rated titles in a `/sync/ratings` answer: `{ "shows": [ { "user_rating",
/// "show": { "ids": { ... } } } ], "anime": [...], "movies": [ { ..., "movie": ... } ] }`.
pub(crate) fn parse_rated(body: &Value) -> Vec<Rated> {
    let mut out = Vec::new();
    for (list, inner) in [("shows", "show"), ("anime", "show"), ("movies", "movie")] {
        for row in body.get(list).and_then(Value::as_array).into_iter().flatten() {
            let Some(rating) = row.get("user_rating").and_then(Value::as_u64).filter(|r| *r > 0) else { continue };
            let Some(ids_json) = row.get(inner).and_then(|m| m.get("ids")) else { continue };
            let ids = ids_json;
            let ids = crate::Ids {
                simkl: id_u64(ids.get("simkl")),
                tmdb: id_u64(ids.get("tmdb")),
                tvdb: id_u64(ids.get("tvdb")),
                imdb: ids.get("imdb").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
                anilist: id_u64(ids.get("anilist")),
                mal: id_u64(ids.get("mal")),
            };
            out.push(Rated { simkl: id_u64(ids_json.get("simkl")), ids, rating: rating as u32 });
        }
    }
    out
}

impl Client {
    /// When the user's lists last changed, per category.
    ///
    /// Docs: `GET /sync/activities`
    /// (<https://api.simkl.org/api-reference/simkl/get-activities>). It is
    /// the cheap call to make before anything heavier: compare its
    /// `rated_at` timestamps with the last answer and only then fetch.
    pub async fn activities(&self) -> Result<Value> {
        let resp = self.send(Method::GET, "/sync/activities", |r| r).await?;
        Ok(resp.json().await?)
    }

}

#[cfg(test)]
mod rated_tests {
    use super::*;

    #[test]
    fn parses_rated_shows_and_anime() {
        let body = json!({
            "shows": [
                { "user_rating": 8, "show": { "title": "A", "ids": { "simkl": 1, "tvdb": "70626", "tmdb": "1981", "imdb": "tt1" } } },
                { "user_rating": null, "show": { "ids": { "tvdb": "5" } } }
            ],
            "anime": [ { "user_rating": 9, "show": { "ids": { "anilist": 21, "mal": "22" } } } ]
        });
        let r = parse_rated(&body);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].ids.tvdb, Some(70626));
        assert_eq!(r[0].ids.tmdb, Some(1981));
        assert_eq!(r[0].rating, 8);
        assert_eq!(r[1].ids.anilist, Some(21));
        assert_eq!(r[1].ids.mal, Some(22));
    }
}
