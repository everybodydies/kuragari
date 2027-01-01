//! Public models plus the raw wire shapes from the Seerr OpenAPI spec
//! (`seerr-api.yml`, components/schemas: `MovieResult`, `TvResult`,
//! `PersonResult`, `MediaInfo`, `MediaRequest`, `MovieDetails`, `TvDetails`,
//! `Season`, `User`). Every wire field is optional/defaulted so a missing or
//! null field never fails a whole response.

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------- public API

/// Response of `GET /api/v1/status`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub commit_tag: Option<String>,
}

/// The user the API key acts as (`GET /api/v1/auth/me`, schema `User`).
/// An API key always acts as the admin user (id 1) unless the `X-Api-User`
/// header is used, which this client does not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: u64,
    /// Best available name: displayName, then username, then email.
    pub display_name: String,
    pub email: Option<String>,
    /// Seerr permission bit-field (see [`Permission`]).
    pub permissions: u64,
}

impl User {
    /// True if the user is admin or holds any of `perms`.
    pub fn has_any(&self, perms: &[Permission]) -> bool {
        self.permissions & (Permission::Admin as u64) != 0
            || perms.iter().any(|p| self.permissions & (*p as u64) != 0)
    }

    /// Can this user answer, retry and delete everyone's requests? Without
    /// it, only their own that wait for approval can be deleted.
    pub fn can_manage_requests(&self) -> bool {
        self.has_any(&[Permission::ManageRequests])
    }

    /// Can this user request movies?
    pub fn can_request_movies(&self) -> bool {
        self.has_any(&[Permission::Request, Permission::RequestMovie])
    }

    /// Can this user request TV shows?
    pub fn can_request_tv(&self) -> bool {
        self.has_any(&[Permission::Request, Permission::RequestTv])
    }
}

/// Seerr permission bits relevant to requesting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Permission {
    Admin = 2,
    ManageRequests = 16,
    Request = 32,
    AutoApprove = 128,
    RequestMovie = 262_144,
    RequestTv = 524_288,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Movie,
    Tv,
}

/// Availability of a title on the media server (`MediaInfo.status`:
/// 1 UNKNOWN, 2 PENDING, 3 PROCESSING, 4 PARTIALLY_AVAILABLE, 5 AVAILABLE,
/// then 6 DELETED on Overseerr, but 6 BLOCKLISTED and 7 DELETED on
/// Jellyseerr 2 and Seerr). Titles Seerr has never seen have no `mediaInfo`
/// and map to `Unknown`.
///
/// Both 6 and 7 map to `Deleted`: without a separate variant (which would
/// break exhaustive matches) a blocklisted title shows as requestable, and
/// a request for it fails with [`crate::Error::Forbidden`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MediaStatus {
    #[default]
    Unknown,
    Pending,
    Processing,
    PartiallyAvailable,
    Available,
    /// Was available, then removed from the media server. Can be requested again.
    Deleted,
}

impl MediaStatus {
    pub fn from_code(code: u64) -> Self {
        match code {
            2 => Self::Pending,
            3 => Self::Processing,
            4 => Self::PartiallyAvailable,
            5 => Self::Available,
            6 | 7 => Self::Deleted,
            _ => Self::Unknown,
        }
    }

    /// Short label for a badge.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Not requested",
            Self::Pending => "Pending",
            Self::Processing => "Processing",
            Self::PartiallyAvailable => "Partially available",
            Self::Available => "Available",
            Self::Deleted => "Deleted",
        }
    }
}

/// One page of search results (movies and TV only; people are dropped).
#[derive(Debug, Clone, PartialEq)]
pub struct SearchPage {
    pub page: u32,
    pub total_pages: u32,
    pub total_results: u32,
    pub results: Vec<SearchResult>,
}

/// The discover lists Kuragari shows on Home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Discover {
    /// Movies and TV trending today (`/discover/trending`).
    Trending,
    /// Popular movies (`/discover/movies`).
    PopularMovies,
    /// Popular TV (`/discover/tv`).
    PopularTv,
    /// Movies coming to cinemas (`/discover/movies/upcoming`).
    UpcomingMovies,
    /// TV shows about to premiere (`/discover/tv/upcoming`).
    UpcomingTv,
}

impl Discover {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Trending => "discover/trending",
            Self::PopularMovies => "discover/movies",
            Self::PopularTv => "discover/tv",
            Self::UpcomingMovies => "discover/movies/upcoming",
            Self::UpcomingTv => "discover/tv/upcoming",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub media_type: MediaType,
    pub tmdb_id: u64,
    /// `title` for movies, `name` for TV.
    pub title: String,
    /// From `releaseDate` / `firstAirDate`.
    pub year: Option<i32>,
    /// `releaseDate` / `firstAirDate` as sent (`YYYY-MM-DD`), if any.
    pub release_date: Option<String>,
    pub overview: String,
    /// TMDB path such as `/abc.jpg`; turn into a URL with [`crate::poster_url`].
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub vote_average: Option<f64>,
    pub status: MediaStatus,
    /// True if Seerr has an open request for the standard (not 4K) version
    /// (pending approval or approved), or the status is pending/processing.
    /// Always false for available media; for deleted media only a request
    /// waiting for approval counts.
    pub requested: bool,
    /// The Jellyfin item id, when the title is on the Jellyfin server Seerr
    /// watches (`mediaInfo.jellyfinMediaId`, not in the published schema).
    pub jellyfin_id: Option<String>,
}

/// A version of a title that Radarr or Sonarr has, for
/// [`crate::Client::delete_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Managed {
    /// Seerr's own number for the title.
    pub media_id: u64,
    pub is_4k: bool,
    /// The Jellyfin item it is, once Seerr found it there.
    pub jellyfin_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MovieDetails {
    pub tmdb_id: u64,
    pub title: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub overview: String,
    pub tagline: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub runtime_minutes: Option<u32>,
    pub genres: Vec<String>,
    pub vote_average: Option<f64>,
    pub imdb_id: Option<String>,
    pub status: MediaStatus,
    pub requested: bool,
    /// All requests for it, also old ones and those for 4K.
    pub requests: Vec<MediaRequest>,
    /// What Radarr or Sonarr has of it.
    pub managed: Vec<Managed>,
    /// The TMDB collection (franchise) the movie belongs to.
    pub collection: Option<CollectionRef>,
    pub cast: Vec<CastRef>,
    /// The trailer's page on YouTube.
    pub trailer: Option<String>,
    pub streams: Vec<Streams>,
    /// TMDB's: "dystopia", "based on novel or book".
    pub keywords: Vec<String>,
}

/// A TMDB collection named on a movie (`belongs_to_collection`).
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRef {
    pub id: u64,
    pub name: String,
}

/// `GET /api/v1/collection/{id}`: the films of a collection in release order,
/// each with its Seerr status.
#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub id: u64,
    pub name: String,
    pub parts: Vec<SearchResult>,
}

/// One title a person worked on (`GET /api/v1/person/{id}/combined_credits`).
#[derive(Debug, Clone, PartialEq)]
pub struct Credit {
    pub title: SearchResult,
    /// The character they play, or for crew their job ("Director"). May be empty.
    pub role: String,
    /// In front of the camera; false for crew.
    pub cast: bool,
    /// TMDB votes: how well known the title is.
    pub votes: u32,
    pub genre_ids: Vec<u32>,
    pub adult: bool,
}

/// Someone in a title's cast (`credits.cast` of its details).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastRef {
    /// TMDB person id.
    pub id: u64,
    pub name: String,
    /// The character they play, may be empty.
    pub role: String,
    /// For [`crate::poster_url`].
    pub photo_path: Option<String>,
}

/// Where a title streams in one country, as JustWatch tells TMDB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Streams {
    /// "DE"
    pub country: String,
    /// The services with a subscription, the best known first.
    pub names: Vec<String>,
}

/// The next episode TMDB lists for a running show.
#[derive(Debug, Clone, PartialEq)]
pub struct NextEpisode {
    pub season: u32,
    pub episode: u32,
    pub name: String,
    /// `YYYY-MM-DD`.
    pub air_date: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TvDetails {
    pub tmdb_id: u64,
    pub name: String,
    pub year: Option<i32>,
    pub first_air_date: Option<String>,
    pub overview: String,
    pub tagline: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub genres: Vec<String>,
    pub vote_average: Option<f64>,
    pub tvdb_id: Option<u64>,
    pub number_of_seasons: Option<u32>,
    pub number_of_episodes: Option<u32>,
    pub next_episode: Option<NextEpisode>,
    /// Network names, e.g. "HBO".
    pub networks: Vec<String>,
    /// All seasons TMDB lists, including season 0 (specials) if present,
    /// sorted by season number.
    pub seasons: Vec<SeasonInfo>,
    pub cast: Vec<CastRef>,
    /// The trailer's page on YouTube.
    pub trailer: Option<String>,
    pub streams: Vec<Streams>,
    /// TMDB's, as in [`MovieDetails::keywords`].
    pub keywords: Vec<String>,
    pub status: MediaStatus,
    pub requested: bool,
    /// All requests for it, also old ones and those for 4K.
    pub requests: Vec<MediaRequest>,
    /// What Radarr or Sonarr has of it.
    pub managed: Vec<Managed>,
    /// Seerr treats it as anime (TMDB's "anime" keyword), so Sonarr's anime
    /// quality applies.
    pub anime: bool,
    /// Seerr has seen the show in Sonarr. It then only adds seasons to it:
    /// the show keeps the quality it has there, whatever a request asks for.
    /// Can be out of date, when the show was since taken out of Sonarr.
    pub in_sonarr: bool,
}

/// The quality a request asks for: a profile of one Radarr or Sonarr server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quality {
    pub server_id: u64,
    pub profile_id: u64,
}

/// A quality profile of a Radarr or Sonarr server, e.g. "HD-1080p".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityProfile {
    pub id: u64,
    pub name: String,
}

/// What [`crate::Client::quality_choices`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityChoices {
    pub server_id: u64,
    pub profiles: Vec<QualityProfile>,
    /// The profile requests get when they don't name one.
    pub default_profile: Option<u64>,
    /// The same for anime, where Sonarr has its own.
    pub anime_profile: Option<u64>,
}

impl QualityChoices {
    /// Name of the profile a request gets when it doesn't name one (unless
    /// a rule in Seerr says otherwise).
    pub fn default_name(&self, anime: bool) -> Option<&str> {
        let id = self.anime_profile.filter(|_| anime).or(self.default_profile)?;
        self.profiles.iter().find(|p| p.id == id).map(|p| p.name.as_str())
    }
}

impl TvDetails {
    /// Season numbers (excluding specials) that are neither available nor
    /// already requested: what a "request missing seasons" button would send.
    pub fn requestable_seasons(&self) -> Vec<u32> {
        self.seasons
            .iter()
            .filter(|s| s.season_number > 0 && s.is_requestable())
            .map(|s| s.season_number)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeasonInfo {
    pub season_number: u32,
    pub name: String,
    pub episode_count: u32,
    pub air_date: Option<String>,
    pub poster_path: Option<String>,
    /// From `mediaInfo.seasons[].status`; `Unknown` if Seerr has no record.
    pub status: MediaStatus,
    /// The same for the 4K version.
    pub status_4k: MediaStatus,
    /// True if a non-4K request that is open or failed includes this season:
    /// Seerr takes no other one for it then, also after the season was deleted.
    /// Never for an available season.
    pub requested: bool,
    /// `requested`, and all there is of it is a request that failed.
    pub failed: bool,
}

impl SeasonInfo {
    pub fn is_requestable(&self) -> bool {
        !self.requested
            && matches!(self.status, MediaStatus::Unknown | MediaStatus::Deleted)
    }
}

/// An episode as TMDB lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeInfo {
    pub number: u32,
    /// `YYYY-MM-DD`
    pub air_date: Option<String>,
}

/// Which seasons of a show to request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seasons {
    All,
    List(Vec<u32>),
}

/// `MediaRequest.status`: 1 PENDING APPROVAL, 2 APPROVED, 3 DECLINED
/// (newer servers also use 4 FAILED, 5 COMPLETED).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestStatus {
    PendingApproval,
    Approved,
    Declined,
    Failed,
    Completed,
    Unknown,
}

impl RequestStatus {
    pub fn from_code(code: u64) -> Self {
        match code {
            1 => Self::PendingApproval,
            2 => Self::Approved,
            3 => Self::Declined,
            4 => Self::Failed,
            5 => Self::Completed,
            _ => Self::Unknown,
        }
    }
}

/// A request that Seerr accepted (`201`, schema `MediaRequest`).
#[derive(Debug, Clone, PartialEq)]
pub struct RequestCreated {
    pub id: u64,
    pub status: RequestStatus,
    /// Seasons included in the request (TV only).
    pub seasons: Vec<u32>,
}

impl RequestCreated {
    /// Message suitable for a success toast.
    pub fn summary(&self) -> &'static str {
        match self.status {
            RequestStatus::Approved | RequestStatus::Completed => "Request approved",
            RequestStatus::PendingApproval => "Request sent, waiting for approval",
            RequestStatus::Declined => "Request was declined",
            RequestStatus::Failed => "Request failed on the server",
            RequestStatus::Unknown => "Request sent",
        }
    }
}

// ---------------------------------------------------------------- wire types

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireUser {
    pub id: u64,
    pub display_name: Option<String>,
    pub username: Option<String>,
    pub plex_username: Option<String>,
    pub jellyfin_username: Option<String>,
    pub email: Option<String>,
    pub permissions: Option<f64>,
}

impl From<WireUser> for User {
    fn from(w: WireUser) -> Self {
        let pick = |s: &Option<String>| s.as_deref().filter(|s| !s.trim().is_empty()).map(str::to_string);
        let display_name = pick(&w.display_name)
            .or_else(|| pick(&w.username))
            .or_else(|| pick(&w.jellyfin_username))
            .or_else(|| pick(&w.plex_username))
            .or_else(|| pick(&w.email))
            .unwrap_or_else(|| format!("User {}", w.id));
        User {
            id: w.id,
            display_name,
            email: pick(&w.email),
            permissions: w.permissions.map(|p| p as u64).unwrap_or(0),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireSearchPage {
    pub page: Option<f64>,
    pub total_pages: Option<f64>,
    pub total_results: Option<f64>,
    /// `anyOf MovieResult | TvResult | PersonResult`, decoded one by one.
    pub results: Vec<serde_json::Value>,
}

/// Fields shared by `MovieResult` and `TvResult`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireResult {
    pub id: Option<f64>,
    pub media_type: Option<String>,
    pub title: Option<String>,
    pub name: Option<String>,
    pub original_title: Option<String>,
    pub original_name: Option<String>,
    pub release_date: Option<String>,
    pub first_air_date: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub vote_average: Option<f64>,
    pub media_info: Option<WireMediaInfo>,
}

/// `cast` and `crew` are decoded one by one, like search results.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireCredits {
    pub cast: Option<Vec<serde_json::Value>>,
    pub crew: Option<Vec<serde_json::Value>>,
}

/// What `CreditCast` and `CreditCrew` have beyond [`WireResult`].
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireCreditPart {
    pub character: Option<String>,
    pub job: Option<String>,
    pub vote_count: Option<f64>,
    pub genre_ids: Option<Vec<f64>>,
    pub adult: Option<bool>,
}

/// The cast of a movie's or show's details.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireTitleCredits {
    pub credits: Option<WireCredits>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireCastRef {
    pub id: Option<f64>,
    pub name: Option<String>,
    pub character: Option<String>,
    pub profile_path: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireMediaInfo {
    pub id: Option<f64>,
    pub status: Option<f64>,
    pub tvdb_id: Option<f64>,
    /// Not in the published schema: the item id on a Jellyfin media server.
    pub jellyfin_media_id: Option<String>,
    /// Not in the published schema: its number on the Radarr or Sonarr that has it.
    pub external_service_id: Option<f64>,
    // The same for the version in 4K.
    pub jellyfin_media_id4k: Option<String>,
    pub external_service_id4k: Option<f64>,
    pub requests: Option<Vec<WireRequest>>,
    // Not in the published schema either: how much is there in 4K, and what
    // Radarr's or Sonarr's queue has.
    pub status4k: Option<f64>,
    pub download_status: Option<Vec<Value>>,
    pub download_status4k: Option<Vec<Value>>,
    /// Not in the published schema, but returned by the server: per-season availability.
    pub seasons: Option<Vec<WireSeasonStatus>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireSeasonStatus {
    pub season_number: Option<f64>,
    pub status: Option<f64>,
    pub status4k: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireRequest {
    pub id: Option<f64>,
    pub status: Option<f64>,
    pub is4k: Option<bool>,
    pub seasons: Option<Vec<WireSeasonStatus>>,
    /// Read loosely, as only some of the answers with a request need them.
    pub created_at: Value,
    pub requested_by: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireGenre {
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireMovieDetails {
    pub id: Option<f64>,
    pub imdb_id: Option<String>,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub overview: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub tagline: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub runtime: Option<f64>,
    pub genres: Option<Vec<WireGenre>>,
    pub vote_average: Option<f64>,
    pub media_info: Option<WireMediaInfo>,
    pub collection: Option<WireCollectionRef>,
    pub credits: Option<WireCredits>,
    pub keywords: Option<Vec<WireKeyword>>,
    pub related_videos: Value,
    pub watch_providers: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireCollectionRef {
    pub id: Option<f64>,
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireCollection {
    pub id: Option<f64>,
    pub name: Option<String>,
    /// `MovieResult`s, already sorted by release date by the server.
    pub parts: Option<Vec<WireResult>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireEpisode {
    pub name: Option<String>,
    pub air_date: Option<String>,
    pub episode_number: Option<f64>,
    pub season_number: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireNetwork {
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireExternalIds {
    pub tvdb_id: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireSeason {
    pub season_number: Option<f64>,
    pub name: Option<String>,
    pub episode_count: Option<f64>,
    pub air_date: Option<String>,
    pub poster_path: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireTvDetails {
    pub id: Option<f64>,
    pub name: Option<String>,
    pub original_name: Option<String>,
    pub first_air_date: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub overview: Option<String>,
    #[serde(deserialize_with = "prose::optional")]
    pub tagline: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub genres: Option<Vec<WireGenre>>,
    pub vote_average: Option<f64>,
    pub number_of_seasons: Option<f64>,
    pub number_of_episodes: Option<f64>,
    pub next_episode_to_air: Option<WireEpisode>,
    pub networks: Option<Vec<WireNetwork>>,
    pub seasons: Option<Vec<WireSeason>>,
    pub external_ids: Option<WireExternalIds>,
    pub keywords: Option<Vec<WireKeyword>>,
    pub media_info: Option<WireMediaInfo>,
    pub credits: Option<WireCredits>,
    pub related_videos: Value,
    pub watch_providers: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireSeasonEpisodes {
    pub episodes: Option<Vec<WireEpisode>>,
}

impl WireSeasonEpisodes {
    pub fn into_episodes(self) -> Vec<EpisodeInfo> {
        let read = |e: WireEpisode| Some(EpisodeInfo { number: id_of(e.episode_number)? as u32, air_date: non_empty(e.air_date) });
        self.episodes.into_iter().flatten().filter_map(read).collect()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireKeyword {
    pub id: Option<f64>,
    pub name: Option<String>,
}

fn keywords(all: Option<Vec<WireKeyword>>) -> Vec<String> {
    all.into_iter().flatten().filter_map(|k| non_empty(k.name)).collect()
}

/// TMDB's "anime" keyword, which Seerr goes by.
const ANIME_KEYWORD: u64 = 210_024;

/// One entry of `GET /service/radarr` or `/service/sonarr`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct WireServer {
    pub id: Option<f64>,
    #[serde(rename = "is4k")]
    pub is_4k: Option<bool>,
    pub is_default: Option<bool>,
    pub active_profile_id: Option<f64>,
    pub active_anime_profile_id: Option<f64>,
}

impl WireServer {
    /// Whether ordinary (not 4K) requests go to it.
    pub fn takes_requests(&self) -> bool {
        self.is_default == Some(true) && self.is_4k != Some(true)
    }
}

/// `GET /service/radarr/{id}` or `/service/sonarr/{id}`, trimmed.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireServerDetails {
    pub server: Option<WireServer>,
    pub profiles: Option<Vec<WireProfile>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireProfile {
    pub id: Option<f64>,
    pub name: Option<String>,
}

impl WireServerDetails {
    pub fn into_choices(self, server_id: u64) -> QualityChoices {
        let server = self.server.unwrap_or_default();
        QualityChoices {
            server_id,
            profiles: self
                .profiles
                .into_iter()
                .flatten()
                .filter_map(|p| Some(QualityProfile { id: id_of(p.id)?, name: non_empty(p.name)? }))
                .collect(),
            default_profile: id_of(server.active_profile_id),
            anime_profile: id_of(server.active_anime_profile_id).filter(|id| *id > 0),
        }
    }
}

/// Error bodies: Seerr's error handler sends `{ "message": ..., "errors": [...] }`;
/// the auth middleware sends `{ "status": 403, "error": "..." }`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireError {
    pub message: Option<String>,
    pub error: Option<String>,
    pub errors: Option<Vec<serde_json::Value>>,
}

// ---------------------------------------------------------------- helpers

pub(crate) fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

pub(crate) fn id_of(v: Option<f64>) -> Option<u64> {
    v.filter(|v| v.is_finite() && *v >= 0.0).map(|v| v as u64)
}

pub(crate) fn year_of(date: Option<&str>) -> Option<i32> {
    let d = date?.trim();
    let y = d.get(..4)?;
    if y.bytes().all(|b| b.is_ascii_digit()) { y.parse().ok() } else { None }
}

impl WireMediaInfo {
    pub fn status(&self) -> MediaStatus {
        id_of(self.status).map(MediaStatus::from_code).unwrap_or_default()
    }

    /// Standard (not 4K) requests that are still open: pending approval or
    /// approved. Declined, failed and completed ones don't count, so a title
    /// whose old request was completed and that was then deleted from the
    /// media server can be requested again, and a 4K request doesn't mark
    /// the standard version as requested.
    fn live_requests(&self) -> impl Iterator<Item = &WireRequest> {
        self.requests.iter().flatten().filter(|r| {
            r.is4k != Some(true)
                && matches!(
                    id_of(r.status).map(RequestStatus::from_code),
                    Some(RequestStatus::PendingApproval | RequestStatus::Approved)
                )
        })
    }

    /// An open request, or the title is pending/processing. Never for
    /// available media. For deleted media only a request still waiting for
    /// approval counts (someone asked again after the removal); an approved
    /// one is the old request that was fulfilled before the media was
    /// removed (a new approval moves the status to processing).
    pub fn requested(&self) -> bool {
        match self.status() {
            MediaStatus::Available => false,
            MediaStatus::Deleted => has_pending(self.live_requests()),
            MediaStatus::Pending | MediaStatus::Processing => true,
            MediaStatus::Unknown | MediaStatus::PartiallyAvailable => self.live_requests().next().is_some(),
        }
    }

    /// The versions that Radarr or Sonarr has. Seerr keeps the number there of
    /// one that was removed again.
    fn managed(&self) -> Vec<Managed> {
        let Some(media_id) = id_of(self.id) else { return Vec::new() };
        let version = |is_4k, status: Option<f64>, service: Option<f64>, jellyfin_id: &Option<String>| {
            let status = id_of(status).map(MediaStatus::from_code).unwrap_or_default();
            (service.is_some() && status != MediaStatus::Deleted)
                .then(|| Managed { media_id, is_4k, jellyfin_id: jellyfin_id.clone().and_then(|id| non_empty(Some(id))) })
        };
        [
            version(false, self.status, self.external_service_id, &self.jellyfin_media_id),
            version(true, self.status4k, self.external_service_id4k, &self.jellyfin_media_id4k),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Every request for the title, whatever became of it.
    fn all_requests(&self, media_type: MediaType, tmdb_id: u64) -> Vec<MediaRequest> {
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Tv => "tv",
        };
        let read = |r: &WireRequest| {
            let media = WireRequestMedia {
                tmdb_id: Some(tmdb_id as f64),
                media_type: Some(kind.into()),
                status: self.status,
                status4k: self.status4k,
                jellyfin_media_id: self.jellyfin_media_id.clone(),
                download_status: self.download_status.clone(),
                download_status4k: self.download_status4k.clone(),
            };
            let request = WireMediaRequest {
                id: r.id,
                status: r.status,
                kind: None,
                is_4k: r.is4k,
                media: Some(media),
                seasons: r.seasons.clone(),
                created_at: r.created_at.as_str().map(str::to_string),
                requested_by: serde_json::from_value(r.requested_by.clone()).ok(),
            };
            request.into_request()
        };
        self.requests.iter().flatten().filter_map(read).collect()
    }

    pub fn season_status(&self, n: u32) -> MediaStatus {
        self.season_code(n, |s| s.status)
    }

    pub fn season_status_4k(&self, n: u32) -> MediaStatus {
        self.season_code(n, |s| s.status4k)
    }

    fn season_code(&self, n: u32, code: fn(&WireSeasonStatus) -> Option<f64>) -> MediaStatus {
        self.seasons
            .iter()
            .flatten()
            .find(|s| id_of(s.season_number) == Some(n as u64))
            .and_then(|s| id_of(code(s)))
            .map(MediaStatus::from_code)
            .unwrap_or_default()
    }

    /// See [`SeasonInfo::requested`].
    pub fn season_requested(&self, n: u32) -> bool {
        // One that failed is sent again instead. A season that was deleted and
        // asked for again keeps its status until it is back, and the approved
        // request says that it is on its way.
        self.season_status(n) != MediaStatus::Available
            && self
                .requests_of(n)
                .any(|s| matches!(s, RequestStatus::PendingApproval | RequestStatus::Approved | RequestStatus::Failed))
    }

    /// See [`SeasonInfo::failed`].
    fn season_failed(&self, n: u32) -> bool {
        let open = |s| matches!(s, RequestStatus::PendingApproval | RequestStatus::Approved);
        matches!(self.season_status(n), MediaStatus::Unknown | MediaStatus::Pending | MediaStatus::Deleted)
            && self.requests_of(n).any(|s| s == RequestStatus::Failed)
            && !self.requests_of(n).any(open)
    }

    /// How the non-4K requests for season `n` stand.
    fn requests_of(&self, n: u32) -> impl Iterator<Item = RequestStatus> {
        let is_for = move |r: &&WireRequest| r.seasons.iter().flatten().any(|s| id_of(s.season_number) == Some(n as u64));
        let requests = self.requests.iter().flatten().filter(|r| r.is4k != Some(true)).filter(is_for);
        requests.filter_map(|r| id_of(r.status).map(RequestStatus::from_code))
    }
}

/// Any of these requests is still waiting for approval.
fn has_pending<'a>(mut it: impl Iterator<Item = &'a WireRequest>) -> bool {
    it.any(|r| id_of(r.status).map(RequestStatus::from_code) == Some(RequestStatus::PendingApproval))
}

fn status_pair(mi: Option<&WireMediaInfo>) -> (MediaStatus, bool) {
    mi.map(|m| (m.status(), m.requested())).unwrap_or_default()
}

fn genres(g: Option<Vec<WireGenre>>) -> Vec<String> {
    g.into_iter().flatten().filter_map(|g| non_empty(g.name)).collect()
}

impl WireResult {
    pub fn into_result(self) -> Option<SearchResult> {
        let media_type = match self.media_type.as_deref()? {
            "movie" => MediaType::Movie,
            "tv" => MediaType::Tv,
            _ => return None,
        };
        let tmdb_id = id_of(self.id)?;
        let (status, requested) = status_pair(self.media_info.as_ref());
        let (title, date) = match media_type {
            MediaType::Movie => (non_empty(self.title).or(non_empty(self.original_title)), self.release_date),
            MediaType::Tv => (non_empty(self.name).or(non_empty(self.original_name)), self.first_air_date),
        };
        Some(SearchResult {
            media_type,
            tmdb_id,
            title: title.unwrap_or_default(),
            year: year_of(date.as_deref()),
            release_date: non_empty(date),
            overview: self.overview.unwrap_or_default(),
            poster_path: non_empty(self.poster_path),
            backdrop_path: non_empty(self.backdrop_path),
            vote_average: self.vote_average,
            status,
            requested,
            jellyfin_id: self.media_info.and_then(|m| non_empty(m.jellyfin_media_id)),
        })
    }
}

impl WireCredits {
    /// Cast first, then crew. Malformed entries are dropped.
    pub fn into_credits(self) -> Vec<Credit> {
        let cast = self.cast.into_iter().flatten().map(|v| (v, true));
        let crew = self.crew.into_iter().flatten().map(|v| (v, false));
        cast.chain(crew)
            .filter_map(|(v, cast)| {
                let part: WireCreditPart = serde_json::from_value(v.clone()).ok()?;
                let title = serde_json::from_value::<WireResult>(v).ok()?.into_result()?;
                Some(Credit {
                    title,
                    role: non_empty(if cast { part.character } else { part.job }).unwrap_or_default(),
                    cast,
                    votes: id_of(part.vote_count).unwrap_or(0) as u32,
                    genre_ids: part.genre_ids.into_iter().flatten().filter_map(|g| id_of(Some(g))).map(|g| g as u32).collect(),
                    adult: part.adult.unwrap_or(false),
                })
            })
            .collect()
    }

    pub fn into_cast_refs(self) -> Vec<CastRef> {
        self.cast
            .into_iter()
            .flatten()
            .filter_map(|v| serde_json::from_value::<WireCastRef>(v).ok())
            .filter_map(|c| {
                Some(CastRef {
                    id: id_of(c.id)?,
                    name: non_empty(c.name)?,
                    role: non_empty(c.character).unwrap_or_default(),
                    photo_path: non_empty(c.profile_path),
                })
            })
            .collect()
    }
}

/// The YouTube page of the first trailer in `relatedVideos`, else of a teaser.
/// Read loosely, as the page does without it.
fn trailer(videos: &Value) -> Option<String> {
    let videos = videos.as_array()?;
    let of = |kind: &str| {
        let is = |v: &&Value| v["type"] == kind && v["site"] == "YouTube";
        videos.iter().filter(is).filter_map(|v| v["key"].as_str()).find(|key| {
            !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
    };
    of("Trailer").or_else(|| of("Teaser")).map(|key| format!("https://www.youtube.com/watch?v={key}"))
}

/// The countries of `watchProviders` where a title is part of a subscription.
fn streams(providers: &Value) -> Vec<Streams> {
    let country = |p: &Value| {
        let mut on: Vec<_> = p["flatrate"].as_array()?.iter().filter_map(|s| Some((s["displayPriority"].as_f64(), s["name"].as_str()?))).collect();
        on.sort_by(|a, b| a.0.unwrap_or(f64::MAX).total_cmp(&b.0.unwrap_or(f64::MAX)));
        let mut names: Vec<String> = Vec::new();
        for (_, name) in on {
            // "Netflix Standard with Ads" beside Netflix says nothing new.
            let is_plan = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
            if !names.iter().any(|n| is_plan(name, n)) {
                names.retain(|n| !is_plan(n, name));
                names.push(name.to_owned());
            }
        }
        (!names.is_empty()).then(|| p["iso_3166_1"].as_str().map(|c| Streams { country: c.to_owned(), names }))?
    };
    providers.as_array().into_iter().flatten().filter_map(country).collect()
}

impl WireMovieDetails {
    pub fn into_details(self, fallback_id: u64) -> MovieDetails {
        let (status, requested) = status_pair(self.media_info.as_ref());
        let release_date = non_empty(self.release_date);
        let tmdb_id = id_of(self.id).unwrap_or(fallback_id);
        MovieDetails {
            managed: self.media_info.as_ref().map(WireMediaInfo::managed).unwrap_or_default(),
            requests: self.media_info.as_ref().map(|m| m.all_requests(MediaType::Movie, tmdb_id)).unwrap_or_default(),
            tmdb_id,
            title: non_empty(self.title).or(non_empty(self.original_title)).unwrap_or_default(),
            year: year_of(release_date.as_deref()),
            release_date,
            overview: self.overview.unwrap_or_default(),
            tagline: non_empty(self.tagline),
            poster_path: non_empty(self.poster_path),
            backdrop_path: non_empty(self.backdrop_path),
            runtime_minutes: id_of(self.runtime).filter(|r| *r > 0).map(|r| r as u32),
            genres: genres(self.genres),
            vote_average: self.vote_average,
            imdb_id: non_empty(self.imdb_id),
            status,
            requested,
            collection: self.collection.and_then(|c| {
                Some(CollectionRef {
                    id: id_of(c.id).filter(|id| *id > 0)?,
                    name: non_empty(c.name).unwrap_or_default(),
                })
            }),
            cast: self.credits.unwrap_or_default().into_cast_refs(),
            trailer: trailer(&self.related_videos),
            streams: streams(&self.watch_providers),
            keywords: keywords(self.keywords),
        }
    }
}

impl WireCollection {
    pub fn into_collection(self, fallback_id: u64) -> Collection {
        Collection {
            id: id_of(self.id).unwrap_or(fallback_id),
            name: non_empty(self.name).unwrap_or_default(),
            parts: self
                .parts
                .into_iter()
                .flatten()
                .filter_map(|mut p| {
                    // Parts are movies; older servers leave mediaType out.
                    p.media_type.get_or_insert_with(|| "movie".into());
                    p.into_result()
                })
                .collect(),
        }
    }
}

impl WireTvDetails {
    pub fn into_details(self, fallback_id: u64) -> TvDetails {
        let mi = self.media_info.as_ref();
        let (status, requested) = status_pair(mi);
        let mut seasons: Vec<SeasonInfo> = self
            .seasons
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let n = id_of(s.season_number)? as u32;
                Some(SeasonInfo {
                    season_number: n,
                    name: non_empty(s.name).unwrap_or_else(|| {
                        if n == 0 { "Specials".into() } else { format!("Season {n}") }
                    }),
                    episode_count: id_of(s.episode_count).unwrap_or(0) as u32,
                    air_date: non_empty(s.air_date),
                    poster_path: non_empty(s.poster_path),
                    status: mi.map(|m| m.season_status(n)).unwrap_or_default(),
                    status_4k: mi.map(|m| m.season_status_4k(n)).unwrap_or_default(),
                    requested: mi.is_some_and(|m| m.season_requested(n)),
                    failed: mi.is_some_and(|m| m.season_failed(n)),
                })
            })
            .collect();
        seasons.sort_by_key(|s| s.season_number);
        let first_air_date = non_empty(self.first_air_date);
        let anime = self.keywords.iter().flatten().any(|k| id_of(k.id) == Some(ANIME_KEYWORD));
        // Seerr keeps the number of a show that was removed again.
        let in_sonarr = status != MediaStatus::Deleted && mi.is_some_and(|m| m.external_service_id.is_some());
        let tmdb_id = id_of(self.id).unwrap_or(fallback_id);
        TvDetails {
            managed: mi.map(WireMediaInfo::managed).unwrap_or_default(),
            requests: mi.map(|m| m.all_requests(MediaType::Tv, tmdb_id)).unwrap_or_default(),
            tmdb_id,
            name: non_empty(self.name).or(non_empty(self.original_name)).unwrap_or_default(),
            year: year_of(first_air_date.as_deref()),
            first_air_date,
            overview: self.overview.unwrap_or_default(),
            tagline: non_empty(self.tagline),
            poster_path: non_empty(self.poster_path),
            backdrop_path: non_empty(self.backdrop_path),
            genres: genres(self.genres),
            vote_average: self.vote_average,
            tvdb_id: self
                .external_ids
                .and_then(|e| id_of(e.tvdb_id))
                .or_else(|| mi.and_then(|m| id_of(m.tvdb_id)))
                .filter(|id| *id > 0),
            cast: self.credits.unwrap_or_default().into_cast_refs(),
            trailer: trailer(&self.related_videos),
            streams: streams(&self.watch_providers),
            keywords: keywords(self.keywords),
            number_of_seasons: id_of(self.number_of_seasons).map(|n| n as u32),
            number_of_episodes: id_of(self.number_of_episodes).map(|n| n as u32),
            next_episode: self.next_episode_to_air.and_then(|e| {
                Some(NextEpisode {
                    season: id_of(e.season_number)? as u32,
                    episode: id_of(e.episode_number)? as u32,
                    name: non_empty(e.name).unwrap_or_default(),
                    air_date: non_empty(e.air_date),
                })
            }),
            networks: self.networks.into_iter().flatten().filter_map(|n| non_empty(n.name)).collect(),
            seasons,
            status,
            requested,
            anime,
            in_sonarr,
        }
    }
}

/// One entry of `GET /request` (schema `MediaRequest`, trimmed).
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRequest {
    /// What [`crate::Client::approve`] and the like take.
    pub id: u64,
    pub status: RequestStatus,
    pub media_type: MediaType,
    pub tmdb_id: u64,
    /// For the 4K version, which `media_status` says nothing about.
    pub is_4k: bool,
    /// Where the title stands on the media server.
    pub media_status: MediaStatus,
    /// The same for its 4K version.
    pub media_status_4k: MediaStatus,
    /// Requested seasons (TV only).
    pub seasons: Vec<u32>,
    /// How many of `seasons` Seerr marks as arrived. Older versions never do.
    pub seasons_done: usize,
    /// When it was made, in UTC (`2026-12-20T18:04:05.000Z`).
    pub created_at: Option<String>,
    pub requested_by: Option<Requester>,
    /// As [`SearchResult::jellyfin_id`].
    pub jellyfin_id: Option<String>,
    /// How far Radarr or Sonarr has downloaded what was asked for, 0 to 1.
    /// `None` while nothing of it is in their queue.
    pub download: Option<f32>,
}

impl MediaRequest {
    /// Where the version that was asked for stands.
    pub fn version_status(&self) -> MediaStatus {
        if self.is_4k { self.media_status_4k } else { self.media_status }
    }

    /// It came, and nothing of its title is on the media server any more. That
    /// may be on its way again, for another request. Seerr also calls a
    /// request complete when what was left of it was deleted before it came.
    pub fn is_gone(&self) -> bool {
        self.status == RequestStatus::Completed
            && !matches!(self.version_status(), MediaStatus::Available | MediaStatus::PartiallyAvailable)
    }
}

/// Who made a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    pub id: u64,
    pub name: String,
}

/// Part of the request list ([`crate::Client::request_list`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RequestPage {
    pub requests: Vec<MediaRequest>,
    /// Where the next page starts. Counts entries that couldn't be read.
    pub next: u32,
    /// How many there are on all pages.
    pub total: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireRequestPage {
    pub page_info: Option<WirePageInfo>,
    pub results: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WirePageInfo {
    pub results: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireMediaRequest {
    pub id: Option<f64>,
    pub status: Option<f64>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(rename = "is4k")]
    pub is_4k: Option<bool>,
    pub media: Option<WireRequestMedia>,
    /// Their `status` is a request's, not a title's.
    pub seasons: Option<Vec<WireSeasonStatus>>,
    pub created_at: Option<String>,
    pub requested_by: Option<WireUser>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireRequestMedia {
    pub tmdb_id: Option<f64>,
    pub media_type: Option<String>,
    pub status: Option<f64>,
    pub status4k: Option<f64>,
    // Not in the published schema, as in `WireMediaInfo`: the item on
    // Jellyfin, and what Radarr's or Sonarr's queue has of the title.
    pub jellyfin_media_id: Option<String>,
    pub download_status: Option<Vec<serde_json::Value>>,
    pub download_status4k: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireDownload {
    pub size: Option<f64>,
    pub size_left: Option<f64>,
    pub download_id: Option<String>,
    pub episode: Option<WireEpisode>,
}

/// How much of `queue` is there, of all sizes together. Only the episodes of
/// `seasons` count, unless that is empty. A season that downloads as one
/// file is listed once per episode, each time with its whole size.
fn downloaded(queue: Vec<serde_json::Value>, seasons: &[u32]) -> Option<f32> {
    let mut seen: Vec<String> = Vec::new();
    let (mut size, mut left) = (0.0, 0.0);
    for d in queue.into_iter().filter_map(|v| serde_json::from_value::<WireDownload>(v).ok()) {
        let season = d.episode.and_then(|e| id_of(e.season_number));
        if !seasons.is_empty() && season.is_some_and(|n| !seasons.iter().any(|s| u64::from(*s) == n)) {
            continue;
        }
        if let Some(id) = non_empty(d.download_id) {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
        }
        let Some(all) = d.size.filter(|s| s.is_finite() && *s > 0.0) else { continue };
        size += all;
        left += d.size_left.filter(|l| l.is_finite()).unwrap_or(all).clamp(0.0, all);
    }
    (size > 0.0).then(|| (1.0 - left / size) as f32)
}

impl WireMediaRequest {
    pub fn into_request(self) -> Option<MediaRequest> {
        let media = self.media?;
        let kind = media.media_type.as_deref().or(self.kind.as_deref())?;
        let media_type = match kind {
            "movie" => MediaType::Movie,
            "tv" => MediaType::Tv,
            _ => return None,
        };
        let is_4k = self.is_4k == Some(true);
        let mut seasons = Vec::new();
        let mut seasons_done = 0;
        for s in self.seasons.into_iter().flatten() {
            let Some(n) = id_of(s.season_number) else { continue };
            seasons.push(n as u32);
            if id_of(s.status).map(RequestStatus::from_code) == Some(RequestStatus::Completed) {
                seasons_done += 1;
            }
        }
        let queue = if is_4k { media.download_status4k } else { media.download_status };
        let status = |code| id_of(code).map(MediaStatus::from_code).unwrap_or_default();
        Some(MediaRequest {
            id: id_of(self.id)?,
            status: id_of(self.status).map(RequestStatus::from_code).unwrap_or(RequestStatus::Unknown),
            media_type,
            tmdb_id: id_of(media.tmdb_id)?,
            is_4k,
            media_status: status(media.status),
            media_status_4k: status(media.status4k),
            download: downloaded(queue.unwrap_or_default(), &seasons),
            seasons,
            seasons_done,
            created_at: non_empty(self.created_at),
            requested_by: self.requested_by.map(User::from).map(|u| Requester { id: u.id, name: u.display_name }),
            jellyfin_id: non_empty(media.jellyfin_media_id),
        })
    }
}
