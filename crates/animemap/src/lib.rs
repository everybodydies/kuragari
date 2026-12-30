//! TVDB / TMDB / IMDb -> AniList mapping for Kuragari.
//!
//! Jellyfin knows a series by its TVDB / TMDB / IMDb ids and an episode by
//! its provider season + episode number. AniList splits shows differently
//! (one entry per cour or season, specials and movies separate). This crate
//! joins two community lists to bridge that:
//!
//! * [Anime-Lists/anime-lists](https://github.com/Anime-Lists/anime-lists)
//!   `anime-list-full.xml`: how each AniDB entry's episodes lie on TheTVDB
//!   and TheMovieDB (default season, episode offset, per-episode mappings).
//! * [Fribb/anime-lists](https://github.com/Fribb/anime-lists)
//!   `anime-list-mini.json`: AniDB id -> AniList id, plus movie ids.
//!
//! AniDB episode numbers are used as AniList episode numbers (both count the
//! regular episodes of one entry from 1).
//!
//! ```no_run
//! # async fn demo() -> Result<(), animemap::Error> {
//! use std::time::Duration;
//! let mapper = animemap::Mapper::load("/tmp/animemap".as_ref(), Duration::from_secs(86_400)).await?;
//! let hit = mapper.resolve_episode(&animemap::EpisodeQuery {
//!     tvdb_id: Some(267440),
//!     season: 3,
//!     episode: 13,
//!     ..Default::default()
//! });
//! # Ok(()) }
//! ```

mod fetch;
mod fribb;
mod index;
mod show;
mod xml;

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub use fetch::FetchStatus;
pub use show::Held;

/// Default download location of the Fribb list.
pub const FRIBB_URL: &str =
    "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";
/// Default download location of the Anime-Lists XML.
pub const ANIME_LISTS_URL: &str =
    "https://raw.githubusercontent.com/Anime-Lists/anime-lists/master/anime-list-full.xml";

/// File names used inside the cache directory.
pub const FRIBB_FILE: &str = "anime-list-mini.json";
pub const ANIME_LISTS_FILE: &str = "anime-list-full.xml";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("xml error: {0}")]
    Xml(String),
    #[error("download from {0} does not look like an anime list")]
    InvalidDownload(String),
    #[error("background task failed: {0}")]
    Task(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Which provider's season/episode numbering the query uses. Jellyfin's
/// numbering follows the metadata provider of the library (TheTVDB plugin
/// or the built-in TheMovieDB provider). The preferred provider is tried
/// first, then the other one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Numbering {
    #[default]
    Tvdb,
    Tmdb,
}

/// A finished episode as Jellyfin describes it. Ids are the **series** ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpisodeQuery {
    pub tvdb_id: Option<u32>,
    pub tmdb_id: Option<u32>,
    /// `tt1234567`; only used to find a TVDB id when none is given.
    pub imdb_id: Option<String>,
    /// Provider season number (`0` = specials).
    pub season: u32,
    /// Episode number within `season`.
    pub episode: u32,
    /// Absolute episode number, if known (needed for shows mapped with
    /// absolute numbering and no per-season rules; the app can compute it by
    /// counting the episodes of earlier seasons).
    pub absolute_episode: Option<u32>,
    pub numbering: Numbering,
}

/// Where to send the progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimeTarget {
    pub anilist_id: u32,
    /// Episode number within the AniList entry (1-based).
    pub episode: u32,
    pub anidb_id: u32,
}

/// Where an AniList series entry sits on TVDB / TMDB (see
/// [`Mapper::series_for_anilist`]). A season is `None` when the entry uses
/// absolute numbering or only explicit episode rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeriesRef {
    pub tvdb: Option<u32>,
    pub tvdb_season: Option<u32>,
    pub tmdb: Option<u32>,
    pub tmdb_season: Option<u32>,
    /// Numbered absolutely: the entry runs across the show's seasons.
    pub absolute: bool,
}

/// Where an AniList series is on TMDB ([`Mapper::tmdb_place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TmdbPlace {
    pub show: u32,
    pub season: u32,
    /// The one of the season it starts with: 1 unless it is a later part.
    pub first_episode: u32,
}

/// Where the lists come from (overridable for tests and mirrors).
#[derive(Debug, Clone)]
pub struct Sources {
    pub fribb_url: String,
    pub anime_lists_url: String,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            fribb_url: FRIBB_URL.to_owned(),
            anime_lists_url: ANIME_LISTS_URL.to_owned(),
        }
    }
}

/// How `load` obtained the lists, plus index sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadInfo {
    pub fribb: FetchStatus,
    pub anime_lists: FetchStatus,
    /// Why refreshing the Fribb list failed, when `fribb` is
    /// [`FetchStatus::StaleFallback`].
    pub fribb_error: Option<String>,
    /// Same for the Anime-Lists XML.
    pub anime_lists_error: Option<String>,
    /// AniDB entries with TVDB/TMDB/movie data.
    pub mapped_entries: usize,
    /// AniDB ids with a known AniList id.
    pub anilist_links: usize,
}

/// The loaded, immutable mapping. Cheap to clone (shared `Arc`).
#[derive(Debug, Clone)]
pub struct Mapper {
    index: Arc<index::Index>,
    info: Option<LoadInfo>,
}

impl Mapper {
    /// Both were loaded at once.
    pub fn is(&self, other: &Mapper) -> bool {
        Arc::ptr_eq(&self.index, &other.index)
    }

    /// Loads both lists from `cache_dir`, downloading them first when they
    /// are missing or were last checked more than `max_age` ago. A failed
    /// download falls back to a stale cached copy; it is an error only when
    /// there is no copy at all. A download replaces the cache only if it
    /// parses, and an unreadable cache falls back to the previous copy
    /// (`<file>.bak`). Parsing runs on tokio's blocking pool.
    pub async fn load(cache_dir: &Path, max_age: Duration) -> Result<Mapper> {
        Self::load_with(&Self::client()?, &Sources::default(), cache_dir, max_age).await
    }

    /// Asks for newer lists, however new the cached ones are. Only those that
    /// changed are downloaded.
    pub async fn load_newer(sources: &Sources, cache_dir: &Path) -> Result<Mapper> {
        Self::load_with(&Self::client()?, sources, cache_dir, Duration::ZERO).await
    }

    fn client() -> Result<reqwest::Client> {
        Ok(reqwest::Client::builder()
            .user_agent(concat!("kuragari-animemap/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build()?)
    }

    /// Like [`Mapper::load`] with a caller-supplied client and URLs.
    pub async fn load_with(
        client: &reqwest::Client,
        sources: &Sources,
        cache_dir: &Path,
        max_age: Duration,
    ) -> Result<Mapper> {
        tokio::fs::create_dir_all(cache_dir).await?;
        let json_path = cache_dir.join(FRIBB_FILE);
        let xml_path = cache_dir.join(ANIME_LISTS_FILE);
        let json_check = fetch::Validator {
            sniff: fetch::json_looks_valid,
            parses: |b| fribb::parse(b).is_ok(),
        };
        let xml_check = fetch::Validator {
            sniff: fetch::xml_looks_valid,
            parses: |b| xml::parse(b).is_ok(),
        };
        let (fribb, anime_lists) = tokio::join!(
            fetch::ensure(client, &sources.fribb_url, &json_path, max_age, json_check),
            fetch::ensure(client, &sources.anime_lists_url, &xml_path, max_age, xml_check),
        );
        let ((fribb, fribb_error), (anime_lists, anime_lists_error)) = (fribb?, anime_lists?);

        let mut mapper = tokio::task::spawn_blocking(move || -> Result<Mapper> {
            let fribb = fetch::read_parsed(&json_path, fribb::parse)?;
            let entries = fetch::read_parsed(&xml_path, xml::parse)?;
            Ok(Mapper {
                index: Arc::new(index::Index::build(fribb, entries)),
                info: None,
            })
        })
        .await
        .map_err(|e| Error::Task(e.to_string()))??;
        let (mapped_entries, anilist_links) = mapper.index.stats();
        mapper.info = Some(LoadInfo {
            fribb,
            anime_lists,
            fribb_error,
            anime_lists_error,
            mapped_entries,
            anilist_links,
        });
        Ok(mapper)
    }

    /// Parses already-downloaded lists (blocking).
    pub fn from_files(fribb_json: &Path, anime_lists_xml: &Path) -> Result<Mapper> {
        let json = std::fs::read(fribb_json)?;
        let xml = std::fs::read(anime_lists_xml)?;
        Self::from_slices(&json, &xml)
    }

    /// Parses lists from any readers (blocking); handy for tests.
    pub fn from_readers(mut fribb_json: impl Read, mut anime_lists_xml: impl Read) -> Result<Mapper> {
        let mut json = Vec::new();
        fribb_json.read_to_end(&mut json)?;
        let mut xml = Vec::new();
        anime_lists_xml.read_to_end(&mut xml)?;
        Self::from_slices(&json, &xml)
    }

    /// Parses lists held in memory (blocking).
    pub fn from_slices(fribb_json: &[u8], anime_lists_xml: &[u8]) -> Result<Mapper> {
        let fribb = fribb::parse(fribb_json)?;
        let entries = xml::parse(anime_lists_xml)?;
        Ok(Mapper {
            index: Arc::new(index::Index::build(fribb, entries)),
            info: None,
        })
    }

    /// How the last [`Mapper::load`] got its data (`None` for `from_*`).
    pub fn load_info(&self) -> Option<LoadInfo> {
        self.info.clone()
    }

    /// Maps a finished episode to an AniList entry + episode. `None` when
    /// the show is not in the lists, the episode is a special without an
    /// AniList episode, or the data is ambiguous.
    pub fn resolve_episode(&self, query: &EpisodeQuery) -> Option<AnimeTarget> {
        self.index.resolve_episode(query)
    }

    /// Maps a movie to its AniList id.
    pub fn resolve_movie(&self, tmdb_id: Option<u32>, imdb_id: Option<&str>) -> Option<u32> {
        self.index.resolve_movie(tmdb_id, imdb_id)
    }

    /// AniDB id -> AniList id.
    pub fn anilist_for_anidb(&self, anidb_id: u32) -> Option<u32> {
        self.index.anilist_for_anidb(anidb_id)
    }

    /// Every anime with both an AniList and a MyAnimeList id, in that order.
    pub fn mal_ids(&self) -> &[(u32, u32)] {
        self.index.mal_ids()
    }

    /// AniList series id -> its TVDB / TMDB series (and season), for finding
    /// an AniList entry in a library. `None` for movies and unknown ids.
    pub fn series_for_anilist(&self, anilist_id: u32) -> Option<SeriesRef> {
        self.index.series_for_anilist(anilist_id)
    }

    /// The season of a TMDB show that an AniList series is, or is part of.
    /// `None` when the lists don't have it there, or not in one season alone.
    pub fn tmdb_place(&self, anilist_id: u32) -> Option<TmdbPlace> {
        let (show, starts) = self.index.tmdb_starts(anilist_id)?;
        let mut regular = starts.into_iter().filter(|(season, _)| *season > 0);
        let (season, first_episode) = regular.next()?;
        regular.next().is_none().then_some(TmdbPlace { show, season, first_episode })
    }

    /// Whether some of an AniList series' episodes are in another TVDB or
    /// TMDB season than [`Mapper::series_for_anilist`] says.
    pub fn spans_seasons(&self, anilist_id: u32) -> bool {
        self.index.spans_seasons(anilist_id)
    }
}

// ----- Movies by AniList id (AniList lists -> library) ----------------------

/// Where an AniList movie lives on TMDB and IMDb.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovieRef {
    /// TMDB movie ids, smallest first.
    pub tmdb: Vec<u32>,
    /// IMDb ids as Jellyfin writes them (`tt0000900`).
    pub imdb: Vec<String>,
}

impl Mapper {
    /// The TMDB / IMDb ids of an AniList movie (the reverse of
    /// [`Mapper::resolve_movie`]). `None` when the lists know none.
    pub fn movie_for_anilist(&self, anilist_id: u32) -> Option<MovieRef> {
        let (tmdb, imdb) = self.index.movie_for_anilist(anilist_id)?;
        Some(MovieRef {
            tmdb,
            imdb: imdb.into_iter().map(|n| format!("tt{n:07}")).collect(),
        })
    }
}
