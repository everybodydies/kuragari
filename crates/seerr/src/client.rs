use std::sync::Arc;
use std::time::{Duration, Instant};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reach::Reach;
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::json;
use url::Url;

use crate::error::{Error, Result};
use crate::models::*;

/// Everything except RFC 3986 "unreserved" characters gets percent-encoded,
/// spaces become `%20` (not `+`). Seerr rejects some characters that a
/// browser's `encodeURIComponent` would leave as-is, so be strict.
const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

const TIMEOUT: Duration = Duration::from_secs(20);

/// Largest response body accepted. Search pages and details are small.
const MAX_BODY: u64 = 16 * 1024 * 1024;

/// Follow redirects only on the same scheme, host and port, or from http to
/// https on the same host. The API key is a custom header, which reqwest
/// keeps on every redirect; a forward-auth proxy or a misconfigured one must
/// not get it, nor a plain-http URL.
fn same_origin_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let origin = |u: &Url| (u.scheme().to_owned(), u.host_str().map(str::to_ascii_lowercase), u.port_or_known_default());
        let from = attempt.previous().last().map(origin);
        let to = origin(attempt.url());
        // http -> https on the same host (a proxy upgrading the scheme) is
        // safe; the other way round, or another host or port, is not.
        let upgrade = from.as_ref().is_some_and(|f| f.0 == "http" && to.0 == "https" && f.1 == to.1);
        if from.as_ref() == Some(&to) || upgrade {
            if let Some(first) = attempt.previous().first().filter(|_| upgrade) {
                trust::sent_on(first.as_str(), attempt.url().as_str());
            }
            attempt.follow()
        } else {
            let msg = format!(
                "the server redirected to {}://{}, a different address; not sending the API key there",
                to.0,
                to.1.unwrap_or_default()
            );
            attempt.error(msg)
        }
    })
}

/// Async Seerr client. Cheap to clone; share it freely.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// Normalised API root, always ending in `/api/v1/`.
    api: Arc<Url>,
    /// Normalised server root as shown to the user (no trailing slash).
    base: Arc<str>,
    reach: Reach,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("seerr::Client").field("base", &self.base).finish_non_exhaustive()
    }
}

/// Normalise what the user typed into the server root:
/// trims whitespace, adds `https://` if no scheme was given, drops query,
/// fragment, trailing slashes and a trailing `/api/v1` (or `/api`).
/// Keeps sub-paths such as `https://host/seerr`.
pub fn normalize_base_url(input: &str) -> Result<Url> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(Error::InvalidUrl(input.to_string()));
    }
    let with_scheme = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let mut url = Url::parse(&with_scheme).map_err(|_| Error::InvalidUrl(raw.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err(Error::InvalidUrl(raw.to_string()));
    }
    url.set_query(None);
    url.set_fragment(None);
    let mut path = url.path().trim_end_matches('/').to_string();
    for suffix in ["/api/v1", "/api"] {
        if path.to_ascii_lowercase().ends_with(suffix) {
            path.truncate(path.len() - suffix.len());
            break;
        }
    }
    let path = path.trim_end_matches('/');
    url.set_path(if path.is_empty() { "/" } else { path });
    Ok(url)
}

/// TMDB image CDN URL, e.g. `poster_url("/abc.jpg", 342)` ->
/// `https://image.tmdb.org/t/p/w342/abc.jpg`. Pass `0` for the original size.
pub fn poster_url(path: &str, width: u32) -> String {
    let path = path.trim();
    let sep = if path.starts_with('/') { "" } else { "/" };
    if width == 0 {
        format!("https://image.tmdb.org/t/p/original{sep}{path}")
    } else {
        format!("https://image.tmdb.org/t/p/w{width}{sep}{path}")
    }
}

/// What kind of call failed, so 403s can be classified correctly.
#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Read,
    Request,
}

impl Client {
    /// Build a client. `base_url` may be with or without scheme, trailing
    /// slash, or `/api/v1`. Does no network I/O; call [`Client::me`] to
    /// validate the key.
    pub fn new(base_url: &str, api_key: &str) -> Result<Self> {
        let base = normalize_base_url(base_url)?;
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return Err(Error::InvalidApiKey);
        }
        let mut key = HeaderValue::from_str(api_key).map_err(|_| Error::InvalidApiKey)?;
        key.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert("X-Api-Key", key);
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let http = trust::secure(reqwest::Client::builder(), trust::For::address(base.as_str()))
            .default_headers(headers)
            .user_agent(concat!("kuragari-seerr/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .redirect(same_origin_redirects())
            .build()
            .map_err(Error::from)?;
        let mut api = base.clone();
        let api_path = format!("{}/api/v1/", base.path().trim_end_matches('/'));
        api.set_path(&api_path);
        Ok(Self {
            http,
            api: Arc::new(api),
            base: base.as_str().trim_end_matches('/').into(),
            reach: Reach::default(),
        })
    }

    /// The normalised server root (e.g. `https://host/seerr`), for storing in settings.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// The server root with https, if that is where requests to an http address
    /// were sent on to, also if the certificate there was turned down. Only a
    /// proxy that adds https is followed, so the path is the same.
    pub fn moved_to(&self) -> Option<String> {
        let mut base = Url::parse(&self.base).ok().filter(|base| base.scheme() == "http")?;
        let server = trust::behind(base.as_str())?;
        base.set_scheme("https").ok()?;
        base.set_port(Some(server.port())).ok()?;
        Some(base.as_str().trim_end_matches('/').to_owned())
    }

    /// What the requests of this client and its clones tell of Seerr.
    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    /// The web page of a title: `media` is "movie" or "tv".
    pub fn title_page(&self, media: &str, tmdb_id: i32) -> String {
        format!("{}/{media}/{tmdb_id}", self.base)
    }

    /// The web page with what a search for `text` finds.
    pub fn search_page(&self, text: &str) -> String {
        format!("{}/search?query={}", self.base, utf8_percent_encode(text.trim(), QUERY_VALUE))
    }

    /// `GET /api/v1/status` (public, no key needed). Confirms the address is a Seerr server.
    pub async fn status(&self) -> Result<Status> {
        let st: Status = self.get_json("status", &[], Ctx::Read).await?;
        if st.version.is_empty() {
            return Err(Error::Decode("this does not look like a Seerr server (no version in /api/v1/status)".into()));
        }
        Ok(st)
    }

    /// `GET /api/v1/auth/me`: validates the API key and returns the user it acts as.
    pub async fn me(&self) -> Result<User> {
        let u: WireUser = self.get_json("auth/me", &[], Ctx::Read).await?;
        Ok(u.into())
    }

    /// `GET /api/v1/search?query=..&page=..`. Returns movies and TV only.
    /// `page` starts at 1 (0 is treated as 1).
    pub async fn search(&self, query: &str, page: u32) -> Result<SearchPage> {
        let query = query.trim();
        let page = page.max(1);
        if query.is_empty() {
            return Ok(SearchPage { page, total_pages: 0, total_results: 0, results: Vec::new() });
        }
        let page_s = page.to_string();
        let w: WireSearchPage =
            self.get_json("search", &[("query", query), ("page", &page_s)], Ctx::Read).await?;
        Ok(into_page(w, page))
    }

    /// One page of a discover list (`GET /api/v1/discover/...`), the lists
    /// Seerr's own Discover page shows. Movies and TV only. `page` starts at 1.
    pub async fn discover(&self, list: Discover, page: u32) -> Result<SearchPage> {
        let page = page.max(1);
        let page_s = page.to_string();
        let w: WireSearchPage = self.get_json(list.path(), &[("page", &page_s)], Ctx::Read).await?;
        Ok(into_page(w, page))
    }

    /// `GET /api/v1/movie/{tmdb_id}`.
    pub async fn movie_details(&self, tmdb_id: u64) -> Result<MovieDetails> {
        let w: WireMovieDetails = self.get_json(&format!("movie/{tmdb_id}"), &[], Ctx::Read).await?;
        Ok(w.into_details(tmdb_id))
    }

    /// `GET /api/v1/tv/{tmdb_id}`, with seasons and per-season status.
    pub async fn tv_details(&self, tmdb_id: u64) -> Result<TvDetails> {
        let w: WireTvDetails = self.get_json(&format!("tv/{tmdb_id}"), &[], Ctx::Read).await?;
        Ok(w.into_details(tmdb_id))
    }

    /// `GET /api/v1/tv/{tmdb_id}/season/{season}`: its episodes, as TMDB lists
    /// them.
    pub async fn season_episodes(&self, tmdb_id: u64, season: u32) -> Result<Vec<EpisodeInfo>> {
        let w: WireSeasonEpisodes = self.get_json(&format!("tv/{tmdb_id}/season/{season}"), &[], Ctx::Read).await?;
        Ok(w.into_episodes())
    }

    /// `GET /api/v1/collection/{id}`: a TMDB collection and its films.
    pub async fn collection(&self, collection_id: u64) -> Result<Collection> {
        let w: WireCollection = self.get_json(&format!("collection/{collection_id}"), &[], Ctx::Read).await?;
        Ok(w.into_collection(collection_id))
    }

    /// `GET /api/v1/person/{id}/combined_credits`: every movie and show a
    /// person (by TMDB id) worked on, with its Seerr status. A title comes
    /// up once per role.
    pub async fn person_credits(&self, person_id: u64) -> Result<Vec<Credit>> {
        let w: WireCredits = self.get_json(&format!("person/{person_id}/combined_credits"), &[], Ctx::Read).await?;
        Ok(w.into_credits())
    }

    /// The cast of a movie or show, from its details: names with their TMDB
    /// person ids.
    pub async fn title_cast(&self, media_type: MediaType, tmdb_id: u64) -> Result<Vec<CastRef>> {
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Tv => "tv",
        };
        let w: WireTitleCredits = self.get_json(&format!("{kind}/{tmdb_id}"), &[], Ctx::Read).await?;
        Ok(w.credits.unwrap_or_default().into_cast_refs())
    }

    /// `GET /api/v1/request?filter=all&sort=added`: the newest `take`
    /// requests (every user's, for an admin key), newest first. Declined
    /// requests are left out.
    pub async fn requests(&self, take: u32) -> Result<Vec<MediaRequest>> {
        self.request_page(take, None).await
    }

    /// As [`Client::requests`], only those made by user `user`.
    pub async fn requests_by(&self, user: u64, take: u32) -> Result<Vec<MediaRequest>> {
        self.request_page(take, Some(user)).await
    }

    async fn request_page(&self, take: u32, user: Option<u64>) -> Result<Vec<MediaRequest>> {
        let mut requests = self.request_list(user, 0, take).await?.requests;
        requests.retain(|r| r.status != RequestStatus::Declined);
        Ok(requests)
    }

    /// Up to `take` (at most 100) requests from number `skip` on, newest
    /// first, declined ones included: everyone's this user may see, or only
    /// those of `user`.
    pub async fn request_list(&self, user: Option<u64>, skip: u32, take: u32) -> Result<RequestPage> {
        let take = take.clamp(1, 100).to_string();
        let from = skip.to_string();
        let user = user.map(|u| u.to_string());
        let mut query = vec![("take", take.as_str()), ("skip", from.as_str()), ("filter", "all"), ("sort", "added")];
        if let Some(user) = &user {
            query.push(("requestedBy", user));
        }
        let w: WireRequestPage = self.get_json("request", &query, Ctx::Read).await?;
        let next = skip + w.results.len() as u32;
        Ok(RequestPage {
            next,
            total: w.page_info.and_then(|p| id_of(p.results)).map_or(next, |n| n as u32),
            requests: w
                .results
                .into_iter()
                .filter_map(|v| serde_json::from_value::<WireMediaRequest>(v).ok())
                .filter_map(WireMediaRequest::into_request)
                .collect(),
        })
    }

    /// `GET /api/v1/request/count`: how many requests wait for approval,
    /// everyone's.
    pub async fn waiting(&self) -> Result<u32> {
        #[derive(serde::Deserialize)]
        struct Count {
            #[serde(default)]
            pending: u32,
        }
        Ok(self.get_json::<Count>("request/count", &[], Ctx::Read).await?.pending)
    }

    /// `POST /api/v1/request/{id}/approve`: hands it to Radarr or Sonarr.
    /// Needs [`User::can_manage_requests`], like the two below.
    pub async fn approve(&self, request: u64) -> Result<()> {
        self.change_request(Method::POST, &format!("request/{request}/approve")).await
    }

    /// `POST /api/v1/request/{id}/decline`.
    pub async fn decline(&self, request: u64) -> Result<()> {
        self.change_request(Method::POST, &format!("request/{request}/decline")).await
    }

    /// `POST /api/v1/request/{id}/retry`: sends a failed request to Radarr or
    /// Sonarr again.
    pub async fn retry(&self, request: u64) -> Result<()> {
        self.change_request(Method::POST, &format!("request/{request}/retry")).await
    }

    /// `DELETE /api/v1/request/{id}`: takes it off Seerr's list. Radarr or
    /// Sonarr keeps the title, and its files stay. Without
    /// [`User::can_manage_requests`] only for one's own that waits for approval.
    pub async fn delete_request(&self, request: u64) -> Result<()> {
        self.change_request(Method::DELETE, &format!("request/{request}")).await
    }

    /// `DELETE /api/v1/media/{id}/file`: has Radarr or Sonarr remove this
    /// version of the whole title and delete its files. There is no way back.
    /// Only with [`User::can_manage_requests`]. Seerr can say it did when
    /// Radarr or Sonarr no longer had the title.
    pub async fn delete_files(&self, version: &Managed) -> Result<()> {
        /// They answer when the files are gone.
        const LIMIT: Duration = Duration::from_secs(120);
        let is_4k = if version.is_4k { "true" } else { "false" };
        let url = self.url(&format!("media/{}/file", version.media_id), &[("is4k", is_4k)])?;
        let resp = self.send(self.http.delete(url).timeout(LIMIT)).await?;
        let (status, body) = read(resp).await?;
        if status.is_success() { Ok(()) } else { Err(classify(status, &body, Ctx::Read)) }
    }

    async fn change_request(&self, method: Method, path: &str) -> Result<()> {
        let resp = self.send(self.http.request(method, self.url(path, &[])?)).await?;
        let (status, body) = read(resp).await?;
        if status.is_success() { Ok(()) } else { Err(classify(status, &body, Ctx::Request)) }
    }

    /// The quality profiles a request can pick from: those of the Radarr
    /// (movies) or Sonarr (shows) that gets Seerr's requests by default
    /// (`GET /api/v1/service/radarr` and `/radarr/{id}`, or `sonarr`). 4K
    /// servers take separate 4K requests, so they don't count. `None` when
    /// Seerr has no such server.
    pub async fn quality_choices(&self, media_type: MediaType) -> Result<Option<QualityChoices>> {
        let service = match media_type {
            MediaType::Movie => "service/radarr",
            MediaType::Tv => "service/sonarr",
        };
        let servers: Vec<WireServer> = self.get_json(service, &[], Ctx::Read).await?;
        let Some(id) = servers.into_iter().find(WireServer::takes_requests).and_then(|s| id_of(s.id)) else {
            return Ok(None);
        };
        let w: WireServerDetails = self.get_json(&format!("{service}/{id}"), &[], Ctx::Read).await?;
        Ok(Some(w.into_choices(id)))
    }

    /// `POST /api/v1/request` for a movie, in Seerr's default quality unless
    /// one is given.
    pub async fn request_movie(&self, tmdb_id: u64, quality: Option<Quality>) -> Result<RequestCreated> {
        self.create_request(json!({ "mediaType": "movie", "mediaId": tmdb_id }), quality).await
    }

    /// `POST /api/v1/request` for a show, in Seerr's default quality unless
    /// one is given. An empty `Seasons::List` is rejected locally.
    pub async fn request_tv(
        &self,
        tmdb_id: u64,
        seasons: Seasons,
        quality: Option<Quality>,
    ) -> Result<RequestCreated> {
        let seasons = match seasons {
            Seasons::All => json!("all"),
            Seasons::List(mut v) => {
                v.sort_unstable();
                v.dedup();
                if v.is_empty() {
                    return Err(Error::NothingToRequest("no seasons were selected".into()));
                }
                json!(v)
            }
        };
        self.create_request(json!({ "mediaType": "tv", "mediaId": tmdb_id, "seasons": seasons }), quality).await
    }

    // ------------------------------------------------------------ internals

    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        let mut url = self.api.join(path).map_err(|_| Error::InvalidUrl(path.to_string()))?;
        if !query.is_empty() {
            let q = query
                .iter()
                .map(|(k, v)| {
                    format!("{}={}", utf8_percent_encode(k, QUERY_VALUE), utf8_percent_encode(v, QUERY_VALUE))
                })
                .collect::<Vec<_>>()
                .join("&");
            // Already fully encoded, so `set_query` leaves it untouched.
            url.set_query(Some(&q));
        }
        Ok(url)
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let asked = self.reach.ask(Instant::now(), false);
        let answer = request.send().await;
        asked.ended(Instant::now(), answer.as_ref().is_ok_and(|a| !reach::is_away_status(a.status().as_u16())));
        Ok(answer?)
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)], ctx: Ctx) -> Result<T> {
        let url = self.url(path, query)?;
        let resp = self.send(self.http.request(Method::GET, url)).await?;
        let (status, body) = read(resp).await?;
        if !status.is_success() {
            return Err(classify(status, &body, ctx));
        }
        decode(&body)
    }

    async fn create_request(&self, mut body: serde_json::Value, quality: Option<Quality>) -> Result<RequestCreated> {
        if let Some(q) = quality {
            // Profile numbers belong to one server, so both go along.
            body["serverId"] = json!(q.server_id);
            body["profileId"] = json!(q.profile_id);
        }
        let url = self.url("request", &[])?;
        let resp = self.send(self.http.post(url).json(&body)).await?;
        let (status, body) = read(resp).await?;
        if !status.is_success() {
            return Err(classify(status, &body, Ctx::Request));
        }
        // 201 carries a MediaRequest. 202 means "No seasons available to request".
        let w: WireRequest = serde_json::from_slice(&body).unwrap_or_default();
        if status == StatusCode::CREATED && id_of(w.id).is_none() {
            // Created, but the body isn't what we expected: still a success.
            return Ok(RequestCreated { id: 0, status: RequestStatus::Unknown, seasons: Vec::new() });
        }
        match id_of(w.id) {
            Some(id) if status != StatusCode::ACCEPTED || w.status.is_some() => Ok(RequestCreated {
                id,
                status: id_of(w.status).map(RequestStatus::from_code).unwrap_or(RequestStatus::Unknown),
                seasons: w
                    .seasons
                    .into_iter()
                    .flatten()
                    .filter_map(|s| id_of(s.season_number).map(|n| n as u32))
                    .collect(),
            }),
            _ => Err(Error::NothingToRequest(
                error_message(&body).unwrap_or_else(|| "every season is already requested or available".into()),
            )),
        }
    }
}

/// Decodes a page of mixed results, dropping people and anything malformed.
fn into_page(w: WireSearchPage, page: u32) -> SearchPage {
    let results = w
        .results
        .into_iter()
        .filter_map(|v| serde_json::from_value::<WireResult>(v).ok())
        .filter_map(WireResult::into_result)
        .collect();
    SearchPage {
        page: id_of(w.page).map(|p| p as u32).unwrap_or(page),
        total_pages: id_of(w.total_pages).unwrap_or(0) as u32,
        total_results: id_of(w.total_results).unwrap_or(0) as u32,
        results,
    }
}

async fn read(mut resp: reqwest::Response) -> Result<(StatusCode, Vec<u8>)> {
    let status = resp.status();
    let too_large = || Error::Decode(format!("the response is too large (over {} MiB)", MAX_BODY / (1024 * 1024)));
    if resp.content_length().is_some_and(|n| n > MAX_BODY) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if (body.len() + chunk.len()) as u64 > MAX_BODY {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|e| {
        let looks_html = body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<');
        if looks_html {
            Error::Decode("got a web page instead of JSON; check the server address".into())
        } else {
            Error::Decode(e.to_string())
        }
    })
}

/// Pull a readable message out of an error body (`{message}` or `{error}`),
/// falling back to short plain text.
fn error_message(body: &[u8]) -> Option<String> {
    if let Ok(w) = serde_json::from_slice::<WireError>(body) {
        let mut msg = w.message.or(w.error).filter(|m| !m.trim().is_empty());
        // Validation errors: append the first detail if the message is generic.
        if let (Some(m), Some(first)) = (&mut msg, w.errors.as_ref().and_then(|e| e.first()))
            && let Some(detail) = first.get("message").and_then(|v| v.as_str())
            && !m.contains(detail)
        {
            m.push_str(": ");
            m.push_str(detail);
        }
        if msg.is_some() {
            return msg;
        }
    }
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    if text.is_empty() || text.starts_with('<') || text.starts_with('{') {
        return None;
    }
    Some(text.chars().take(200).collect())
}

fn classify(status: StatusCode, body: &[u8], ctx: Ctx) -> Error {
    let msg = error_message(body);
    let text = || msg.clone().unwrap_or_else(|| status.canonical_reason().unwrap_or("error").to_string());
    match status.as_u16() {
        401 => Error::Unauthorized(text()),
        403 if ctx == Ctx::Request => {
            let lower = msg.as_deref().unwrap_or("").to_ascii_lowercase();
            if lower.contains("quota") {
                Error::QuotaExceeded(text())
            } else if lower.contains("permission to access this endpoint") {
                Error::Unauthorized(text())
            } else {
                Error::Forbidden(msg.unwrap_or_else(|| "you do not have permission to make this request".into()))
            }
        }
        403 => Error::Unauthorized(text()),
        404 => Error::NotFound(text()),
        409 => Error::AlreadyRequested(msg.unwrap_or_else(|| "this media was already requested".into())),
        code => Error::Api { status: code, message: text() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_base_urls() {
        let n = |s| normalize_base_url(s).unwrap().to_string();
        assert_eq!(n("https://seerr.example.com"), "https://seerr.example.com/");
        assert_eq!(n("https://seerr.example.com/"), "https://seerr.example.com/");
        assert_eq!(n("https://seerr.example.com/api/v1"), "https://seerr.example.com/");
        assert_eq!(n("https://seerr.example.com/api/v1/"), "https://seerr.example.com/");
        assert_eq!(n("  http://10.0.0.5:5055/API/V1/  "), "http://10.0.0.5:5055/");
        assert_eq!(n("seerr.example.com:5055"), "https://seerr.example.com:5055/");
        assert_eq!(n("https://host/seerr/"), "https://host/seerr");
        assert_eq!(n("https://host/seerr/api/v1?x=1#y"), "https://host/seerr");
        assert!(normalize_base_url("").is_err());
        assert!(normalize_base_url("ftp://host").is_err());
        assert!(normalize_base_url("http://").is_err());
    }

    #[test]
    fn api_root_and_query_encoding() {
        let c = Client::new("https://host/seerr/api/v1/", "k").unwrap();
        assert_eq!(c.base_url(), "https://host/seerr");
        let u = c.url("search", &[("query", "Tom & Jerry: 100% (1940)! 'x' ü+*"), ("page", "2")]).unwrap();
        assert_eq!(
            u.as_str(),
            "https://host/seerr/api/v1/search?query=Tom%20%26%20Jerry%3A%20100%25%20%281940%29%21%20%27x%27%20%C3%BC%2B%2A&page=2"
        );
        let c = Client::new("http://localhost:5055", "k").unwrap();
        assert_eq!(c.url("movie/550", &[]).unwrap().as_str(), "http://localhost:5055/api/v1/movie/550");
    }

    #[test]
    fn web_pages() {
        let c = Client::new("https://host/seerr/", "k").unwrap();
        assert_eq!(c.title_page("tv", 1399), "https://host/seerr/tv/1399");
        assert_eq!(c.search_page(" Tom & Jerry: 100% #1 "), "https://host/seerr/search?query=Tom%20%26%20Jerry%3A%20100%25%20%231");
        assert_eq!(c.search_page("葬送"), "https://host/seerr/search?query=%E8%91%AC%E9%80%81");
        let c = Client::new("http://localhost:5055", "k").unwrap();
        assert_eq!(c.title_page("movie", 550), "http://localhost:5055/movie/550");
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(matches!(Client::new("http://h", "  "), Err(Error::InvalidApiKey)));
        assert!(matches!(Client::new("http://h", "a\nb"), Err(Error::InvalidApiKey)));
    }

    #[test]
    fn poster_urls() {
        assert_eq!(poster_url("/abc.jpg", 342), "https://image.tmdb.org/t/p/w342/abc.jpg");
        assert_eq!(poster_url("abc.jpg", 500), "https://image.tmdb.org/t/p/w500/abc.jpg");
        assert_eq!(poster_url("/abc.jpg", 0), "https://image.tmdb.org/t/p/original/abc.jpg");
    }

    #[test]
    fn years() {
        assert_eq!(year_of(Some("2001-07-20")), Some(2001));
        assert_eq!(year_of(Some("")), None);
        assert_eq!(year_of(Some("n/a")), None);
        assert_eq!(year_of(None), None);
    }
}
