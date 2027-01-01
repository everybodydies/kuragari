//! Data types returned by the Jellyfin API.
//!
//! Every field is optional or defaulted: servers omit fields that were not
//! requested (see `Fields=`), send `null` in places, and add new item types
//! over time. Unknown enum values map to an `Unknown` variant instead of
//! failing the whole response.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

/// Jellyfin time unit: 10,000,000 ticks per second.
pub const TICKS_PER_SECOND: i64 = 10_000_000;

/// Convert ticks to seconds.
pub fn ticks_to_secs(ticks: i64) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

/// Convert seconds to ticks (negative and NaN inputs become 0).
pub fn secs_to_ticks(secs: f64) -> i64 {
    if secs.is_finite() && secs > 0.0 {
        (secs * TICKS_PER_SECOND as f64).round() as i64
    } else {
        0
    }
}

/// Deserialize `null` as `T::default()` (for Vec/HashMap/bool fields).
pub(crate) fn null_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(de)?.unwrap_or_default())
}

macro_rules! string_enum {
    // `extra` holds a number and never comes from the server.
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $s:literal),+ $(,)? } $($(#[$extra_meta:meta])* + $extra:ident(u8))?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        #[non_exhaustive]
        pub enum $name {
            $($variant,)+
            $($(#[$extra_meta])* $extra(u8),)?
            /// A value this client does not know about.
            #[default]
            Unknown,
        }

        impl $name {
            /// The wire name, as used in JSON and query strings.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $s,)+
                    $($name::$extra(_) => stringify!($extra),)?
                    $name::Unknown => "Unknown",
                }
            }

            /// Parse a wire name; unknown names give `Unknown`.
            pub fn parse(s: &str) -> Self {
                match s {
                    $($s => $name::$variant,)+
                    _ => $name::Unknown,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = Option::<String>::deserialize(d)?;
                Ok(s.map(|s| $name::parse(&s)).unwrap_or_default())
            }
        }
    };
}

string_enum! {
    /// The `Type` of an item (`BaseItemKind`).
    ItemKind {
        AggregateFolder = "AggregateFolder",
        Audio = "Audio",
        AudioBook = "AudioBook",
        BoxSet = "BoxSet",
        Channel = "Channel",
        CollectionFolder = "CollectionFolder",
        Episode = "Episode",
        Folder = "Folder",
        Genre = "Genre",
        Movie = "Movie",
        MusicAlbum = "MusicAlbum",
        MusicArtist = "MusicArtist",
        MusicVideo = "MusicVideo",
        Person = "Person",
        Photo = "Photo",
        PhotoAlbum = "PhotoAlbum",
        Playlist = "Playlist",
        PlaylistsFolder = "PlaylistsFolder",
        Season = "Season",
        Series = "Series",
        Studio = "Studio",
        Trailer = "Trailer",
        TvChannel = "TvChannel",
        UserView = "UserView",
        Video = "Video",
    }
}

string_enum! {
    /// What a video that belongs to a title is (`ExtraType`). The server says
    /// "Unknown" itself, for one in a folder that is only called "extras".
    ExtraKind {
        Clip = "Clip",
        Trailer = "Trailer",
        BehindTheScenes = "BehindTheScenes",
        DeletedScene = "DeletedScene",
        Interview = "Interview",
        Scene = "Scene",
        Sample = "Sample",
        ThemeSong = "ThemeSong",
        ThemeVideo = "ThemeVideo",
        Featurette = "Featurette",
        Short = "Short",
    }
}

string_enum! {
    /// Image slot of an item.
    ImageType {
        Primary = "Primary",
        Art = "Art",
        Backdrop = "Backdrop",
        Banner = "Banner",
        Logo = "Logo",
        Thumb = "Thumb",
        Disc = "Disc",
        Box = "Box",
        Screenshot = "Screenshot",
        Menu = "Menu",
        Chapter = "Chapter",
        BoxRear = "BoxRear",
        Profile = "Profile",
    }
}

string_enum! {
    /// Kind of media stream inside a media source.
    StreamKind {
        Audio = "Audio",
        Video = "Video",
        Subtitle = "Subtitle",
        EmbeddedImage = "EmbeddedImage",
        Data = "Data",
        Lyric = "Lyric",
    }
}

/// `CollectionType` of a library view (lowercase on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum CollectionType {
    Movies,
    TvShows,
    Music,
    MusicVideos,
    Trailers,
    HomeVideos,
    BoxSets,
    Books,
    Photos,
    LiveTv,
    Playlists,
    Folders,
    #[default]
    Unknown,
}

impl CollectionType {
    pub fn as_str(self) -> &'static str {
        match self {
            CollectionType::Movies => "movies",
            CollectionType::TvShows => "tvshows",
            CollectionType::Music => "music",
            CollectionType::MusicVideos => "musicvideos",
            CollectionType::Trailers => "trailers",
            CollectionType::HomeVideos => "homevideos",
            CollectionType::BoxSets => "boxsets",
            CollectionType::Books => "books",
            CollectionType::Photos => "photos",
            CollectionType::LiveTv => "livetv",
            CollectionType::Playlists => "playlists",
            CollectionType::Folders => "folders",
            CollectionType::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "movies" => CollectionType::Movies,
            "tvshows" => CollectionType::TvShows,
            "music" => CollectionType::Music,
            "musicvideos" => CollectionType::MusicVideos,
            "trailers" => CollectionType::Trailers,
            "homevideos" => CollectionType::HomeVideos,
            "boxsets" => CollectionType::BoxSets,
            "books" => CollectionType::Books,
            "photos" => CollectionType::Photos,
            "livetv" => CollectionType::LiveTv,
            "playlists" => CollectionType::Playlists,
            "folders" => CollectionType::Folders,
            _ => CollectionType::Unknown,
        }
    }
}

impl Serialize for CollectionType {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CollectionType {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Option::<String>::deserialize(d)?;
        Ok(s.map(|s| CollectionType::parse(&s)).unwrap_or_default())
    }
}

/// `GET /System/Info/Public`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PublicSystemInfo {
    pub local_address: Option<String>,
    pub server_name: Option<String>,
    pub version: Option<String>,
    pub product_name: Option<String>,
    pub operating_system: Option<String>,
    pub id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub startup_wizard_completed: bool,
}

/// A signed-in user session. Serializable so the app can store it
/// (keep `access_token` in the OS keychain).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub user_id: String,
    pub user_name: String,
    pub server_id: String,
}

/// A Jellyfin user (`UserDto`, trimmed).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct User {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub server_id: Option<String>,
    pub server_name: Option<String>,
    pub primary_image_tag: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub has_password: bool,
    pub last_login_date: Option<String>,
    pub last_activity_date: Option<String>,
}

/// Per-user state of an item (`UserItemDataDto`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserData {
    #[serde(deserialize_with = "null_default")]
    pub played: bool,
    #[serde(deserialize_with = "null_default")]
    pub playback_position_ticks: i64,
    pub played_percentage: Option<f64>,
    pub unplayed_item_count: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub play_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub is_favorite: bool,
    pub last_played_date: Option<String>,
    pub key: Option<String>,
    pub item_id: Option<String>,
}

impl UserData {
    /// Resume position in seconds.
    pub fn position_secs(&self) -> f64 {
        ticks_to_secs(self.playback_position_ticks)
    }
}

/// A cast or crew member (`BaseItemPerson`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Person {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub role: Option<String>,
    /// "Actor", "Director", "Writer", ...
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    pub primary_image_tag: Option<String>,
}

/// A name + id pair (studios, genre items).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct NameId {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub id: String,
}

/// A trailer on the web (`MediaUrl`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaUrl {
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    pub name: Option<String>,
}

/// One stream (video, audio or subtitle track) of a media source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaStream {
    /// Jellyfin's stream index (external subtitles are numbered too).
    #[serde(deserialize_with = "null_default")]
    pub index: i32,
    #[serde(rename = "Type")]
    pub kind: StreamKind,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub display_title: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub is_default: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_forced: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_hearing_impaired: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_external: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_text_subtitle_stream: bool,
    /// "External", "Embed", "Encode", "Hls", "Drop".
    pub delivery_method: Option<String>,
    /// Server-relative (or absolute when `is_external_url`) URL for
    /// externally delivered subtitles.
    /// The server puts the access token in it, so it is never written out
    /// (saved downloads keep the stream): it only counts right after
    /// `playback_info`.
    #[serde(skip_serializing)]
    pub delivery_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub is_external_url: bool,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// "16:9" or "2.40:1", as it is shown: a DVD's pixels aren't square.
    pub aspect_ratio: Option<String>,
    pub bit_rate: Option<u64>,
    /// "SDR" / "HDR".
    pub video_range: Option<String>,
    /// "SDR", "HDR10", "HDR10Plus", "HLG", "DOVI", "DOVIWithHDR10", ...
    pub video_range_type: Option<String>,
    /// Codec profile, e.g. "Main 10" or (audio) "Dolby TrueHD + Dolby Atmos".
    pub profile: Option<String>,
}

/// One playable version of an item (`MediaSourceInfo`, trimmed).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSource {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub name: Option<String>,
    /// "File", "Http", "Rtmp", ...
    pub protocol: Option<String>,
    pub path: Option<String>,
    pub container: Option<String>,
    pub size: Option<u64>,
    pub bitrate: Option<u64>,
    pub run_time_ticks: Option<i64>,
    pub e_tag: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub is_remote: bool,
    #[serde(deserialize_with = "null_default")]
    pub supports_direct_play: bool,
    #[serde(deserialize_with = "null_default")]
    pub supports_direct_stream: bool,
    #[serde(deserialize_with = "null_default")]
    pub supports_transcoding: bool,
    /// Never written out, like [`MediaStream::delivery_url`].
    #[serde(skip_serializing)]
    pub transcoding_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub media_streams: Vec<MediaStream>,
    pub default_audio_stream_index: Option<i32>,
    pub default_subtitle_stream_index: Option<i32>,
    #[serde(deserialize_with = "null_default")]
    pub required_http_headers: HashMap<String, String>,
}

/// A library item: movie, series, season, episode, library view, folder...
/// (`BaseItemDto`, trimmed to what the app uses).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub original_title: Option<String>,
    pub sort_name: Option<String>,
    pub server_id: Option<String>,
    #[serde(rename = "Type")]
    pub kind: ItemKind,
    pub media_type: Option<String>,
    pub collection_type: Option<CollectionType>,
    #[serde(deserialize_with = "null_default")]
    pub is_folder: bool,
    pub parent_id: Option<String>,

    #[serde(deserialize_with = "prose::optional")]
    pub overview: Option<String>,
    #[serde(deserialize_with = "prose::several")]
    pub taglines: Vec<String>,
    pub production_year: Option<i32>,
    pub premiere_date: Option<String>,
    pub end_date: Option<String>,
    /// Countries of a title; for a person, where they were born.
    #[serde(deserialize_with = "null_default")]
    pub production_locations: Vec<String>,
    pub date_created: Option<String>,
    /// Series status: "Continuing" / "Ended".
    pub status: Option<String>,
    /// Series air days, e.g. `["Tuesday"]`.
    #[serde(deserialize_with = "null_default")]
    pub air_days: Vec<String>,
    /// Series air time, e.g. "21:00" or "9:00 PM".
    pub air_time: Option<String>,
    pub run_time_ticks: Option<i64>,
    pub community_rating: Option<f32>,
    pub critic_rating: Option<f32>,
    pub official_rating: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub studios: Vec<NameId>,
    #[serde(deserialize_with = "null_default")]
    pub people: Vec<Person>,
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,

    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub season_id: Option<String>,
    pub season_name: Option<String>,
    /// Episode number (or season number for a season).
    pub index_number: Option<i32>,
    pub index_number_end: Option<i32>,
    /// Season number of an episode.
    pub parent_index_number: Option<i32>,
    pub child_count: Option<u32>,
    pub recursive_item_count: Option<u32>,

    /// Keys such as "Tmdb", "Tvdb", "Imdb", "AniList".
    #[serde(deserialize_with = "null_default")]
    pub provider_ids: HashMap<String, String>,

    /// Image type name ("Primary", "Thumb", "Logo"...) to tag.
    #[serde(deserialize_with = "null_default")]
    pub image_tags: HashMap<String, String>,
    #[serde(deserialize_with = "null_default")]
    pub backdrop_image_tags: Vec<String>,
    pub primary_image_aspect_ratio: Option<f64>,
    pub parent_backdrop_item_id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub parent_backdrop_image_tags: Vec<String>,
    pub parent_thumb_item_id: Option<String>,
    pub parent_thumb_image_tag: Option<String>,
    pub parent_logo_item_id: Option<String>,
    pub parent_logo_image_tag: Option<String>,
    pub parent_primary_image_item_id: Option<String>,
    pub parent_primary_image_tag: Option<String>,
    pub series_primary_image_tag: Option<String>,
    pub series_thumb_image_tag: Option<String>,

    pub user_data: Option<UserData>,
    /// `"FileSystem"` for a real file, `"Virtual"` for a missing episode
    /// the server lists from metadata only.
    pub location_type: Option<String>,
    /// Whether this account may delete it, files and all. Only filled by
    /// `item()` or when `Fields=CanDelete`.
    #[serde(deserialize_with = "null_default")]
    pub can_delete: bool,

    /// How many files ("versions") the item has. Left out by the server for
    /// one, and only filled by `item()`, `episodes()` and next up.
    pub media_source_count: Option<u32>,
    /// Only filled by `item()` (details) or when `Fields=MediaSources`.
    #[serde(deserialize_with = "null_default")]
    pub media_sources: Vec<MediaSource>,
    #[serde(deserialize_with = "null_default")]
    pub media_streams: Vec<MediaStream>,

    /// Trickplay thumbnail sets: media source id, then thumbnail width, to
    /// the set's layout. Filled by `item()` when the server generated them.
    #[serde(deserialize_with = "null_default")]
    pub trickplay: HashMap<String, HashMap<String, TrickplayInfo>>,

    /// Chapters of the item's own file. Filled by `item()`.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<Chapter>,

    /// Set on a trailer or an extra: what it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_type: Option<ExtraKind>,
    /// Trailers on the web. Filled by `item()`.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub remote_trailers: Vec<MediaUrl>,
    /// How many trailers there are as files, see
    /// [`Client::local_trailers`](crate::Client::local_trailers). Filled by `item()`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_trailer_count: Option<u32>,
    /// How many extras, see
    /// [`Client::special_features`](crate::Client::special_features). Filled by
    /// `item()` or when `Fields=SpecialFeatureCount`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub special_feature_count: Option<u32>,
}

/// A chapter of a video file (`ChapterInfo`). The server names those without
/// a name "Chapter 1", "Chapter 2"...
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Chapter {
    #[serde(deserialize_with = "null_default")]
    pub start_position_ticks: i64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

impl Chapter {
    pub fn new(start_secs: f64, name: &str) -> Self {
        Chapter { start_position_ticks: secs_to_ticks(start_secs), name: name.into() }
    }

    pub fn start_secs(&self) -> f64 {
        ticks_to_secs(self.start_position_ticks)
    }
}

/// One trickplay thumbnail set (`TrickplayInfoDto`): frames of
/// `width` x `height` pixels, packed `tile_width` x `tile_height` to a
/// tile image, one frame every `interval` milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TrickplayInfo {
    #[serde(deserialize_with = "null_default")]
    pub width: u32,
    #[serde(deserialize_with = "null_default")]
    pub height: u32,
    #[serde(deserialize_with = "null_default")]
    pub tile_width: u32,
    #[serde(deserialize_with = "null_default")]
    pub tile_height: u32,
    #[serde(deserialize_with = "null_default")]
    pub thumbnail_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub interval: u32,
}

impl TrickplayInfo {
    /// Frames per tile image.
    pub fn per_tile(&self) -> u32 {
        self.tile_width.saturating_mul(self.tile_height)
    }

    /// The frame shown at `secs`: (tile index, x, y) of its top-left
    /// corner in that tile, in pixels. `None` if the set is empty.
    pub fn frame_at(&self, secs: f64) -> Option<(u32, u32, u32)> {
        if self.interval == 0 || self.thumbnail_count == 0 || self.per_tile() == 0 {
            return None;
        }
        let n = ((secs.max(0.0) * 1000.0) / self.interval as f64).floor() as u32;
        let n = n.min(self.thumbnail_count - 1);
        let in_tile = n % self.per_tile();
        Some((
            n / self.per_tile(),
            (in_tile % self.tile_width) * self.width,
            (in_tile / self.tile_width) * self.height,
        ))
    }
}

impl Item {
    /// Tag of an image of this item, if it has one.
    pub fn image_tag(&self, kind: ImageType) -> Option<&str> {
        self.image_tags.get(kind.as_str()).map(String::as_str)
    }

    /// Provider id by name, case-insensitive ("tmdb", "Tvdb", "IMDB"...).
    pub fn provider_id(&self, name: &str) -> Option<&str> {
        self.provider_ids
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn played(&self) -> bool {
        self.user_data.as_ref().is_some_and(|u| u.played)
    }

    pub fn resume_position_ticks(&self) -> i64 {
        self.user_data
            .as_ref()
            .map_or(0, |u| u.playback_position_ticks)
    }

    pub fn runtime_secs(&self) -> Option<f64> {
        self.run_time_ticks.map(ticks_to_secs)
    }

    /// Best poster image: `(item_id, tag)` of this item's Primary image,
    /// else the series' (for episodes/seasons) or parent's Primary image.
    pub fn poster(&self) -> Option<(&str, &str)> {
        if let Some(tag) = self.image_tag(ImageType::Primary) {
            return Some((&self.id, tag));
        }
        if let (Some(id), Some(tag)) = (&self.series_id, &self.series_primary_image_tag) {
            return Some((id, tag));
        }
        self.parent_primary_image_item_id.as_deref().zip(self.parent_primary_image_tag.as_deref())
    }

    /// Best backdrop: `(item_id, tag)` of this item's first backdrop, else
    /// the parent's (series) backdrop.
    pub fn backdrop(&self) -> Option<(&str, &str)> {
        if let Some(tag) = self.backdrop_image_tags.first() {
            return Some((&self.id, tag));
        }
        let tag = self.parent_backdrop_image_tags.first()?;
        Some((self.parent_backdrop_item_id.as_deref()?, tag))
    }

    /// The title drawn as a picture: `(item_id, tag)` of this item's, else of
    /// its series'.
    pub fn logo(&self) -> Option<(&str, &str)> {
        if let Some(tag) = self.image_tag(ImageType::Logo) {
            return Some((&self.id, tag));
        }
        Some((self.parent_logo_item_id.as_deref()?, self.parent_logo_image_tag.as_deref()?))
    }

    /// Wide thumbnail for "continue watching" rows: own Thumb, parent Thumb,
    /// own Primary for episodes (which are 16:9 screenshots), else backdrop.
    pub fn thumb(&self) -> Option<(ImageType, &str, &str)> {
        if let Some(tag) = self.image_tag(ImageType::Thumb) {
            return Some((ImageType::Thumb, &self.id, tag));
        }
        if let (Some(id), Some(tag)) = (&self.parent_thumb_item_id, &self.parent_thumb_image_tag) {
            return Some((ImageType::Thumb, id, tag));
        }
        if self.kind == ItemKind::Episode
            && let Some(tag) = self.image_tag(ImageType::Primary)
        {
            return Some((ImageType::Primary, &self.id, tag));
        }
        self.backdrop()
            .map(|(id, tag)| (ImageType::Backdrop, id, tag))
    }
}

/// One page of `GET /Items` (and similar) results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ItemsPage {
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<Item>,
    #[serde(deserialize_with = "null_default")]
    pub total_record_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub start_index: u32,
}

/// `GET /Items/Filters`: the genres and years found under a folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct QueryFilters {
    #[serde(deserialize_with = "null_default")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub years: Vec<i32>,
}

string_enum! {
    /// Kind of a media segment (`MediaSegmentType`, Jellyfin 10.10+).
    SegmentKind {
        Intro = "Intro",
        Outro = "Outro",
        Recap = "Recap",
        Preview = "Preview",
        Commercial = "Commercial",
    }
    /// A part that the user added themselves, by its number.
    + Own(u8)
}

/// A marked span of an item, e.g. the intro or the end credits
/// (`GET /MediaSegments/{itemId}`). Times are in seconds from the start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaSegment {
    pub kind: SegmentKind,
    pub start_secs: f64,
    pub end_secs: f64,
}

impl MediaSegment {
    /// Whether `position_secs` lies inside this segment (start inclusive,
    /// end exclusive).
    pub fn contains(&self, position_secs: f64) -> bool {
        position_secs >= self.start_secs && position_secs < self.end_secs
    }
}

/// Wire form of one `MediaSegmentDto`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct MediaSegmentDto {
    #[serde(rename = "Type")]
    pub kind: SegmentKind,
    #[serde(deserialize_with = "null_default")]
    pub start_ticks: i64,
    #[serde(deserialize_with = "null_default")]
    pub end_ticks: i64,
}

/// `{ "Items": [...] }` of `GET /MediaSegments/{itemId}`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct MediaSegmentPage {
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<MediaSegmentDto>,
}

impl MediaSegmentPage {
    /// Convert to seconds, drop empty or inverted spans, sort by start.
    pub(crate) fn into_segments(self) -> Vec<MediaSegment> {
        let mut out: Vec<MediaSegment> = self
            .items
            .into_iter()
            .filter(|d| d.end_ticks > d.start_ticks)
            .map(|d| MediaSegment {
                kind: d.kind,
                start_secs: ticks_to_secs(d.start_ticks.max(0)),
                end_secs: ticks_to_secs(d.end_ticks),
            })
            .collect();
        out.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_come_without_html() {
        let read = |text: &str| {
            let item: Item = serde_json::from_value(serde_json::json!({ "Id": "x", "Overview": text, "Taglines": [text] })).unwrap();
            assert_eq!(item.overview.as_ref(), item.taglines.first());
            item.overview.unwrap()
        };
        assert_eq!(
            read("Based on a fantasy shounen manga series written and illustrated by Tabata Yuuki.<br>Asta and Yuno are orphans"),
            "Based on a fantasy shounen manga series written and illustrated by Tabata Yuuki.\nAsta and Yuno are orphans"
        );
        assert_eq!(read("&lt;i&gt;Gold&lt;/i&gt; &amp;amp; silver"), "Gold & silver");

        let none: Item = serde_json::from_str(r#"{"Id": "x", "Overview": null, "Taglines": null}"#).unwrap();
        assert_eq!((none.overview, none.taglines), (None, vec![]));
    }

    #[test]
    fn trickplay_frames() {
        let json = r#"{"Id": "e1", "Type": "Episode", "Trickplay": {"ms1": {"320": {
            "Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10,
            "ThumbnailCount": 250, "Interval": 10000, "Bandwidth": 1}}}}"#;
        let item: Item = serde_json::from_str(json).unwrap();
        let info = &item.trickplay["ms1"]["320"];
        assert_eq!(info.per_tile(), 100);
        assert_eq!(info.frame_at(0.0), Some((0, 0, 0)));
        // Frame 13: row 1, column 3 of the first tile.
        assert_eq!(info.frame_at(135.0), Some((0, 960, 180)));
        // Frame 101: second tile, row 0, column 1.
        assert_eq!(info.frame_at(1010.0), Some((1, 320, 0)));
        // Past the end clamps to the last frame (249: tile 2, row 4, column 9).
        assert_eq!(info.frame_at(99999.0), Some((2, 2880, 720)));
        assert_eq!(TrickplayInfo::default().frame_at(5.0), None);
        let none: Item = serde_json::from_str(r#"{"Id": "x", "Trickplay": null}"#).unwrap();
        assert!(none.trickplay.is_empty());
    }

    #[test]
    fn tolerant_item() {
        let json = r#"{
            "Id": "abc", "Name": "X", "Type": "SomethingNew", "Genres": null,
            "UserData": {"Played": true, "PlaybackPositionTicks": null},
            "CollectionType": "weird", "ImageTags": {"Primary": "t1"},
            "UnknownField": [1,2,3]
        }"#;
        let item: Item = serde_json::from_str(json).expect("parse");
        assert_eq!(item.kind, ItemKind::Unknown);
        assert_eq!(item.collection_type, Some(CollectionType::Unknown));
        assert!(item.genres.is_empty());
        assert!(item.played());
        assert_eq!(item.resume_position_ticks(), 0);
        assert_eq!(item.poster(), Some(("abc", "t1")));
    }

    #[test]
    fn minimal_item() {
        let item: Item = serde_json::from_str(r#"{"Id":"1"}"#).expect("parse");
        assert_eq!(item.kind, ItemKind::Unknown);
        assert!(item.user_data.is_none());
    }

    #[test]
    fn ticks() {
        assert_eq!(secs_to_ticks(1.5), 15_000_000);
        assert_eq!(secs_to_ticks(-3.0), 0);
        assert_eq!(secs_to_ticks(f64::NAN), 0);
        assert!((ticks_to_secs(25_000_000) - 2.5).abs() < 1e-9);
    }

    #[test]
    fn kind_roundtrip() {
        assert_eq!(ItemKind::parse("Series"), ItemKind::Series);
        assert_eq!(
            serde_json::to_string(&ItemKind::Episode).expect("ser"),
            "\"Episode\""
        );
    }
}
