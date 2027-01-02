//! The openings and endings of an anime. See [`kuragari_core::songs`].

use std::sync::Arc;

use jellyfin::ItemKind;
use kuragari_core::songs::{self, Of};
use kuragari_core::tracking::known_anime;

use crate::playback::Playback;
use crate::{Error, Kuragari, Result};

/// Whose songs.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SongsOf {
    /// A film or show of the library, with the season that is picked.
    Title { id: String, season: Option<String> },
    /// What plays: from [`Playback::songs_of`].
    Playing { id: String },
    /// Of a title the library lacks: from [`songs_entry`].
    Entry { id: u64 },
}

/// The opening and ending of what plays, for [`SkipRules`](crate::SkipRules).
#[derive(Debug, Clone, Default, uniffi::Object)]
pub struct HeardSongs(pub(crate) songs::Heard);

/// Where a song is heard in the video.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SongPart {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// Songs under one heading, or under "".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SongSection {
    pub heading: String,
    pub songs: Vec<Song>,
}

/// See `songs::Song`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Song {
    /// "Opening 1"
    pub label: String,
    /// "Episodes 1–14", or "".
    pub episodes: String,
    pub title: String,
    /// "" when not known.
    pub artist: String,
    /// "Haru · Yorushika", for the player.
    pub name: String,
    /// What Copy copies.
    pub copy: String,
    /// The searches for it.
    pub spotify: String,
    pub youtube: String,
}

impl From<songs::Song> for Song {
    fn from(s: songs::Song) -> Self {
        Song {
            name: s.name(),
            label: s.label,
            episodes: s.episodes,
            title: s.title,
            artist: s.artist,
            copy: s.copy,
            spotify: s.spotify,
            youtube: s.youtube,
        }
    }
}

impl From<songs::Section> for SongSection {
    fn from(s: songs::Section) -> Self {
        SongSection { heading: s.heading, songs: s.songs.into_iter().map(Into::into).collect() }
    }
}

/// The one of a title's `entries` ("al:154587") that its songs are known by.
#[uniffi::export]
pub fn songs_entry(entries: Vec<String>) -> Option<u64> {
    songs::entry(entries.iter().map(String::as_str))
}

#[uniffi::export]
impl Kuragari {
    /// The songs, empty when none are known. AnimeThemes is only asked here.
    pub async fn songs(&self, of: SongsOf) -> Result<Vec<SongSection>> {
        let of = match of {
            SongsOf::Entry { id } => Of::Entry(id),
            SongsOf::Playing { id } => {
                Of::Playing(self.ask(move |client| async move { client.item(&id).await.map(Box::new) }).await?)
            }
            SongsOf::Title { id, season } => {
                let title = self.ask(move |client| async move { client.item(&id).await.map(Box::new) }).await?;
                if title.kind == ItemKind::Movie { Of::Movie(title) } else { Of::Season { series: title, season } }
            }
        };
        let inner = self.inner.clone();
        self.run(async move {
            let found = songs::find(&inner, &of, &inner.this_device).await.map_err(Error::failed)?;
            Ok(found.into_iter().map(Into::into).collect())
        })
        .await
    }
}

#[uniffi::export]
impl Playback {
    /// For [`Kuragari::songs`], if it is anime, which only its show says.
    pub async fn songs_of(self: Arc<Self>) -> Option<SongsOf> {
        let anime = match self.item.series_id.clone() {
            None => known_anime(&self.item),
            Some(series) => {
                let client = self.client.clone();
                let show = self.rt.spawn(async move { client.item(&series).await });
                matches!(show.await, Ok(Ok(show)) if known_anime(&show))
            }
        };
        anime.then(|| SongsOf::Playing { id: self.item.id.clone() })
    }

    /// The opening and ending of it: those saved with its download, else from
    /// AnimeThemes, if the settings say so. `None`: they aren't known. Call it
    /// where [`Self::songs_of`] had an answer, or without the server.
    pub async fn heard_songs(self: Arc<Self>) -> Option<Arc<HeardSongs>> {
        if !self.inner.player_settings().show_songs {
            return None;
        }
        let saved = self.inner.saved_songs(&self.item.id);
        if saved.is_whole() {
            return Some(Arc::new(HeardSongs(saved)));
        }
        let (inner, item) = (self.inner.clone(), self.item.clone());
        let asked = self.rt.spawn(async move { songs::heard(&inner, &item, &songs::LastSeries::default(), &inner.this_device).await });
        let found = asked.await.ok()?.inspect_err(|why| log::debug!("song of what plays: {why}")).unwrap_or_default().or(saved);
        (!found.is_empty()).then(|| Arc::new(HeardSongs(found)))
    }
}
