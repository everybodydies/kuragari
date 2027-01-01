//! Async client for the Jellyfin HTTP API (server 10.9 and newer).
//!
//! Written from the public Jellyfin OpenAPI description. All calls are
//! async and need a tokio runtime supplied by the caller.
//!
//! ```no_run
//! # async fn demo() -> jellyfin::Result<()> {
//! use jellyfin::{Client, DeviceInfo, ItemsQuery, ItemKind};
//! let device = DeviceInfo {
//!     client: "Kuragari".into(),
//!     version: "0.1.0".into(),
//!     device: "my-laptop".into(),
//!     device_id: "stable-install-id".into(),
//! };
//! let (client, _info) = Client::discover("localhost:8096", device).await?;
//! let session = client.authenticate_by_name("demo", "demo").await?; // store it
//! let views = client.user_views().await?;
//! let movies = client
//!     .items(&ItemsQuery::new().parent(&views[0].id).types([ItemKind::Movie]).recursive(true).page(0, 50))
//!     .await?;
//! let start = client.playback_info(&movies.items[0].id).await?;
//! // mpv: loadfile start.stream_url; sub-add each start.external_subtitles[i].url
//! client.report_start(&start.progress(0.0, false)).await?;
//! # let _ = session; Ok(()) }
//! ```

mod chapters;
mod client;
mod download;
mod error;
mod memory;
pub mod models;
mod on_its_way;
mod playback;
mod query;
pub mod socket;
pub mod syncplay;
mod unchanged;
mod written;

pub use chapters::fill_segments;
pub use client::{Client, DeviceInfo, QuickConnect, normalize_url};
pub use download::{DownloadQuality, DownloadStream, MORE_AUDIO_BITRATE};
pub use error::{Error, Result};
pub use models::{
    Chapter, CollectionType, ExtraKind, ImageType, Item, ItemKind, ItemsPage, MediaSegment, MediaSource, MediaStream, MediaUrl, NameId, QueryFilters,
    Person, PublicSystemInfo, SegmentKind, Session, StreamKind, TICKS_PER_SECOND, TrickplayInfo, User, UserData,
    secs_to_ticks, ticks_to_secs,
};
pub use playback::{
    ExternalAudio, ExternalSubtitle, PlayMethod, PlaybackOptions, PlaybackProgress, PlaybackStart,
    mpv_device_profile,
};
pub use query::{DEFAULT_FIELDS, ItemFilter, ItemsQuery, SortBy, SortOrder};
pub use socket::{Socket, SocketMessage};
pub use unchanged::LibraryMark;
