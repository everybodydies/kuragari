use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Movie,
    Episode,
}

/// External ids, as found in Jellyfin's `ProviderIds`.
///
/// For an [`MediaKind::Episode`], `tmdb`, `tvdb` and `imdb` are the ids of the
/// **series** (not the episode), while `anilist` and `mal` are the ids of the
/// anime entry the episode belongs to (one per season/cour).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ids {
    /// Simkl's own id, for a title the user picked by hand. Simkl uses it
    /// before any other id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simkl: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anilist: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal: Option<u64>,
}

impl Ids {
    pub fn is_empty(&self) -> bool {
        self.simkl.is_none()
            && self.tmdb.is_none()
            && self.tvdb.is_none()
            && self.imdb.as_deref().is_none_or(str::is_empty)
            && self.anilist.is_none()
            && self.mal.is_none()
    }
}

/// A finished movie or episode to report to a tracker. Serializable so the
/// app can keep it in its pending-update queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaRef {
    pub kind: MediaKind,
    /// Movie title, or the series title for an episode.
    pub title: String,
    /// Release year of the movie, or first-air year of the series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    pub ids: Ids,
    /// Season number (TVDB/Jellyfin numbering). Episodes only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    /// Episode number within `season`. Episodes only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    /// `episode` counts within one anime entry (`ids.simkl`), which has no
    /// seasons; `season` is then not sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flat: bool,
    /// When playback finished, in Unix seconds. Set it when queueing, so an
    /// update sent later (offline, retries) keeps the real watch time; `None`
    /// means "now" at send time. Absent in payloads queued before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watched_at: Option<u64>,
}

impl MediaRef {
    pub fn movie(title: impl Into<String>, year: Option<u32>, ids: Ids) -> Self {
        Self {
            kind: MediaKind::Movie,
            title: title.into(),
            year,
            ids,
            season: None,
            episode: None,
            flat: false,
            watched_at: None,
        }
    }

    pub fn episode(
        series_title: impl Into<String>,
        year: Option<u32>,
        series_ids: Ids,
        season: u32,
        episode: u32,
    ) -> Self {
        Self {
            kind: MediaKind::Episode,
            title: series_title.into(),
            year,
            ids: series_ids,
            season: Some(season),
            episode: Some(episode),
            flat: false,
            watched_at: None,
        }
    }

    /// Records when playback finished (see [`MediaRef::watched_at`]).
    #[must_use]
    pub fn with_watched_at(mut self, at: SystemTime) -> Self {
        self.watched_at = at.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs());
        self
    }

    /// [`MediaRef::watched_at`] as a time, if set.
    pub fn watched_time(&self) -> Option<SystemTime> {
        self.watched_at
            .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s)))
    }
}
