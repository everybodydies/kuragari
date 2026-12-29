//! Client for the Seerr API (`/api/v1`), the merged successor of Overseerr
//! and Jellyseerr. Written from the public OpenAPI spec (`seerr-api.yml`).
//!
//! ```no_run
//! # async fn demo() -> Result<(), seerr::Error> {
//! let client = seerr::Client::new("https://requests.example.com", "API_KEY")?;
//! client.me().await?; // validates the key
//! let page = client.search("Spirited Away", 1).await?;
//! if let Some(first) = page.results.first() {
//!     client.request_movie(first.tmdb_id, None).await?;
//! }
//! # Ok(()) }
//! ```

mod client;
mod error;
mod models;

pub use client::{Client, normalize_base_url, poster_url};
pub use error::{Error, Result};
pub use models::{EpisodeInfo, 
    CastRef, Collection, CollectionRef, Credit, Discover, Managed, MediaRequest, MediaStatus, MediaType, MovieDetails, NextEpisode, Permission, Quality, Streams,
    QualityChoices, QualityProfile,
    RequestCreated, RequestPage, RequestStatus, Requester, SearchPage,
    SearchResult, SeasonInfo, Seasons, Status, TvDetails, User,
};
