//! The player's settings on the iPhone, and what they mean for mpv. What a
//! video is and how far it got is in [`crate::playback`].

use std::collections::HashMap;

use kuragari_core::downloads::Connection;
use kuragari_core::language::all_codes;
use kuragari_core::progress::WatchedRule;
use kuragari_core::skips::{ShowSkips, Skips, save_show_skips, show_skips};
use kuragari_core::subtitles::{self, SubtitleStyle};
use serde::{Deserialize, Serialize};

use crate::{Error, Inner, Kuragari, Result};

const SETTINGS_KEY: &str = "player.settings";
/// Furthest the sound or the subtitles can be moved, either way.
const SYNC_MAX_MS: i32 = 10_000;
/// The longest "Rewind when resuming", in seconds.
pub(crate) const REWIND_MAX: u32 = 300;
/// In percent.
const NORMAL_SPEED: u32 = 100;
/// Of the skip length, in seconds, as in the desktop app.
pub(crate) const SKIP_MAX: u32 = 600;

/// What happens at an intro, the credits and the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SkipMode {
    Never,
    Button,
    Automatic,
}

impl SkipMode {
    pub(crate) fn number(self) -> u8 {
        match self {
            Self::Never => 0,
            Self::Button => 1,
            Self::Automatic => 2,
        }
    }

    pub(crate) fn from_number(n: u8) -> Self {
        match n {
            0 => Self::Never,
            1 => Self::Button,
            _ => Self::Automatic,
        }
    }
}

/// A show's own say over what is skipped. `None`: as in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ShowSkipping {
    pub intro: Option<SkipMode>,
    pub recap: Option<SkipMode>,
    pub credits: Option<SkipMode>,
    pub preview: Option<SkipMode>,
}

/// When subtitles show by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SubtitlesShown {
    Always,
    /// Only when the audio is in none of the subtitle languages.
    OtherLanguage,
    Never,
}

/// What is behind subtitles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleBox {
    None,
    Translucent,
    Solid,
}

/// What happens to subtitles that bring their own style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum StyledSubtitles {
    Keep,
    /// In their style, at the size in Settings.
    Resize,
    /// All in the style from Settings.
    Replace,
    /// Plain text, without anything the file says about it.
    Strip,
}

/// Into how many channels surround sound is mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SoundChannels {
    /// As many as the headphones or speakers take.
    Original,
    /// 7.1 becomes 5.1.
    Surround,
    Stereo,
}

impl SoundChannels {
    pub(crate) fn number(self) -> u8 {
        match self {
            Self::Original => 0,
            Self::Surround => 1,
            Self::Stereo => 2,
        }
    }

    pub(crate) fn from_number(n: u8) -> Self {
        match n {
            0 => Self::Original,
            1 => Self::Surround,
            _ => Self::Stereo,
        }
    }
}

/// What picking a song does: finds it there, or copies its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum SongPick {
    Spotify,
    YouTube,
    Copy,
}

impl SongPick {
    pub(crate) fn number(self) -> u8 {
        match self {
            Self::Spotify => 0,
            Self::YouTube => 1,
            Self::Copy => 2,
        }
    }

    pub(crate) fn from_number(n: u8) -> Self {
        match n {
            1 => Self::YouTube,
            2 => Self::Copy,
            _ => Self::Spotify,
        }
    }
}

/// The languages of one library. `None`: as for all the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct LibraryLanguages {
    pub audio: Option<Vec<String>>,
    pub subtitles: Option<Vec<String>>,
    pub shown: Option<SubtitlesShown>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct PlayerSettings {
    /// The next episode starts by itself.
    pub autoplay_next: bool,
    /// Seconds it is announced for, 0: not at all.
    pub countdown: u32,
    /// Only while this one still plays: over its credits or last seconds. Once
    /// it is over, the next one starts at once.
    pub countdown_only_while_playing: bool,
    pub skip_intro: SkipMode,
    pub skip_recap: SkipMode,
    pub skip_credits: SkipMode,
    pub skip_preview: SkipMode,
    /// Seconds an automatic skip waits.
    pub skip_delay: u32,
    /// Parts to skip automatically that follow straight on each other go in
    /// one skip.
    pub skip_joined: bool,
    /// Seconds until a skip button that nobody presses leaves, and then only
    /// shows with the controls. 0: it stays.
    pub hide_skip_after: u32,
    /// The player shows that it knows the song of an opening or ending. Off,
    /// AnimeThemes is only asked by the Songs list.
    pub show_songs: bool,
    pub song_pick: SongPick,
    /// Where the server marked nothing, chapter names say what to skip.
    pub skip_by_chapters: bool,
    pub show_chapters: bool,
    /// Seconds to go back when a video is continued, or plays on after a
    /// pause.
    pub rewind_on_resume: u32,
    /// Seconds that the skip buttons, a double tap and the lock screen go on
    /// or back, 1 to 600.
    pub skip_length: u32,
    /// The speed picked in the player is for the next videos too.
    pub keep_speed: bool,
    /// That speed, in percent. 100 while it isn't kept.
    pub speed_percent: u32,
    /// Leaving the app takes the video along in iOS's small window.
    pub small_window: bool,
    /// Mbit/s of what the server sends, 0: the original.
    pub max_mbit: u32,
    /// The same over cellular and hotspots.
    pub max_mbit_cellular: u32,
    /// The preferred ones, the best first: "ja". Empty: the video's own.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitles_shown: SubtitlesShown,
    /// Libraries with languages of their own, by Jellyfin's id.
    pub library_languages: HashMap<String, LibraryLanguages>,
    /// The tracks picked while watching are kept for the show.
    pub remember_tracks: bool,
    /// Percent of a video from which on it counts as watched, 50 to 100.
    pub watched_percent: u32,
    /// It does at the credits already, where they are marked. Not with 100.
    pub watched_at_credits: bool,
    /// A font family of the iPhone's. Empty: the player's own.
    pub subtitle_font: String,
    pub subtitle_size: u32,
    /// Its place in [`subtitle_colors`].
    pub subtitle_color: u8,
    pub subtitle_border: u32,
    /// Its place in [`subtitle_border_colors`].
    pub subtitle_border_color: u8,
    pub subtitle_box: SubtitleBox,
    /// Percent of the picture's height, from the top.
    pub subtitle_position: u32,
    pub subtitle_bold: bool,
    pub subtitle_italic: bool,
    pub subtitles_with_style: StyledSubtitles,
    /// How much later the sound comes, for headphones that are late.
    pub audio_sync_ms: i32,
    pub channels: SoundChannels,
    /// Mixed down, the sound is kept from clipping.
    pub normalize_downmix: bool,
}

impl Default for PlayerSettings {
    /// The desktop app's, but for the countdown: a phone isn't always looked
    /// at.
    fn default() -> Self {
        Self {
            autoplay_next: true,
            countdown: 10,
            countdown_only_while_playing: false,
            skip_intro: SkipMode::Button,
            skip_recap: SkipMode::Button,
            skip_credits: SkipMode::Button,
            skip_preview: SkipMode::Button,
            skip_delay: 0,
            skip_joined: true,
            hide_skip_after: 5,
            show_songs: false,
            song_pick: SongPick::Spotify,
            skip_by_chapters: true,
            show_chapters: true,
            rewind_on_resume: 0,
            skip_length: 10,
            keep_speed: false,
            speed_percent: NORMAL_SPEED,
            small_window: true,
            max_mbit: 0,
            max_mbit_cellular: 0,
            audio_languages: Vec::new(),
            subtitle_languages: vec!["en".into()],
            subtitles_shown: SubtitlesShown::Always,
            library_languages: HashMap::new(),
            remember_tracks: true,
            watched_percent: 90,
            watched_at_credits: true,
            subtitle_font: String::new(),
            subtitle_size: 55,
            subtitle_color: 0,
            subtitle_border: 3,
            subtitle_border_color: 0,
            subtitle_box: SubtitleBox::None,
            subtitle_position: 100,
            subtitle_bold: false,
            subtitle_italic: false,
            subtitles_with_style: StyledSubtitles::Keep,
            audio_sync_ms: 0,
            channels: SoundChannels::Original,
            normalize_downmix: false,
        }
    }
}

#[uniffi::export]
pub fn default_player_settings() -> PlayerSettings {
    PlayerSettings::default()
}

/// Text colours for subtitles: "#FFFFFF".
#[uniffi::export]
pub fn subtitle_colors() -> Vec<String> {
    subtitles::COLORS.iter().map(ToString::to_string).collect()
}

/// The same for their outline.
#[uniffi::export]
pub fn subtitle_border_colors() -> Vec<String> {
    subtitles::BORDER_COLORS.iter().map(ToString::to_string).collect()
}

#[uniffi::export]
impl Kuragari {
    pub fn player_settings(&self) -> PlayerSettings {
        self.inner.player_settings()
    }

    pub fn set_player_settings(&self, settings: PlayerSettings) -> Result<()> {
        let settings = PlayerSettings {
            audio_sync_ms: settings.audio_sync_ms.clamp(-SYNC_MAX_MS, SYNC_MAX_MS),
            watched_percent: settings.watched_percent.clamp(50, 100),
            // One that follows the others again needs no entry.
            library_languages: settings.library_languages.into_iter().filter(|(_, own)| *own != LibraryLanguages::default()).collect(),
            rewind_on_resume: settings.rewind_on_resume.min(REWIND_MAX),
            skip_length: settings.skip_length.clamp(1, SKIP_MAX),
            speed_percent: if settings.keep_speed { settings.speed_percent.clamp(25, 400) } else { NORMAL_SPEED },
            ..settings
        };
        self.inner.store.set(SETTINGS_KEY, &settings).map_err(not_saved)
    }

    /// The mpv options that the settings stand for. They count from the next
    /// video on.
    pub fn player_options(&self) -> HashMap<String, String> {
        self.inner.player_settings().mpv_options().into_iter().map(|(name, value)| (name.into(), value)).collect()
    }

    pub fn show_skipping(&self, series_id: String) -> ShowSkipping {
        let own = show_skips(&self.inner.store, &series_id);
        let mode = |n: Option<u8>| n.map(SkipMode::from_number);
        ShowSkipping { intro: mode(own.intro), recap: mode(own.recap), credits: mode(own.credits), preview: mode(own.preview) }
    }

    pub fn set_show_skipping(&self, series_id: String, skipping: ShowSkipping) -> Result<()> {
        let number = |mode: Option<SkipMode>| mode.map(SkipMode::number);
        let own = ShowSkips {
            intro: number(skipping.intro),
            recap: number(skipping.recap),
            credits: number(skipping.credits),
            preview: number(skipping.preview),
        };
        save_show_skips(&self.inner.store, &series_id, own).map_err(not_saved)
    }
}

/// What the player's menu calls a video's subtitles, all of them together.
#[uniffi::export]
pub fn subtitle_names(names: Vec<String>) -> Vec<String> {
    kuragari_core::tracks::subtitle_names(&names)
}

/// Whether to hide these subtitles during a seek, or lines would be missing
/// after it. `codec`: as mpv calls it.
#[uniffi::export]
pub fn hides_for_seek(codec: String) -> bool {
    subtitles::are_pictures(&codec)
}

fn not_saved(e: store::Error) -> Error {
    Error::failed(format!("Couldn't save this setting: {e}"))
}

impl PlayerSettings {
    pub(crate) fn skips(&self) -> Skips {
        Skips {
            intro: self.skip_intro.number(),
            recap: self.skip_recap.number(),
            credits: self.skip_credits.number(),
            preview: self.skip_preview.number(),
        }
    }

    /// The languages of the subtitles as mpv reads them: "en,eng,ja,jpn".
    pub(crate) fn audio_codes(&self) -> String {
        codes(&self.audio_languages)
    }

    pub(crate) fn subtitle_codes(&self) -> String {
        codes(&self.subtitle_languages)
    }

    /// As [`subtitles::languages`] counts.
    pub(crate) fn subtitle_mode(&self) -> u8 {
        match self.subtitles_shown {
            SubtitlesShown::Always => 0,
            SubtitlesShown::OtherLanguage => 1,
            SubtitlesShown::Never => 2,
        }
    }

    /// When something counts as watched.
    pub(crate) fn watched_rule(&self) -> WatchedRule {
        WatchedRule { share: f64::from(self.watched_percent.clamp(50, 100)) / 100.0, at_credits: self.watched_at_credits }
    }

    /// The settings as they apply to something in `library`.
    pub(crate) fn for_library(mut self, library: Option<&str>) -> Self {
        if let Some(own) = library.and_then(|id| self.library_languages.get(id)).cloned() {
            self.audio_languages = own.audio.unwrap_or(self.audio_languages);
            self.subtitle_languages = own.subtitles.unwrap_or(self.subtitle_languages);
            self.subtitles_shown = own.shown.unwrap_or(self.subtitles_shown);
        }
        self
    }

    /// The mpv options that say which tracks play.
    pub(crate) fn track_options(&self) -> Vec<(&'static str, String)> {
        let mode = self.subtitle_mode();
        let mut options = subtitles::languages(&self.subtitle_codes(), mode).to_vec();
        options.push(("sid", if mode == 2 { "no" } else { "auto" }.into()));
        options.push(("alang", self.audio_codes()));
        options
    }

    fn mpv_options(&self) -> Vec<(&'static str, String)> {
        let style = SubtitleStyle {
            font: &self.subtitle_font,
            size: self.subtitle_size,
            color: self.subtitle_color,
            border_size: self.subtitle_border,
            border_color: self.subtitle_border_color,
            background: match self.subtitle_box {
                SubtitleBox::None => 0,
                SubtitleBox::Translucent => 1,
                SubtitleBox::Solid => 2,
            },
            position: self.subtitle_position,
            bold: self.subtitle_bold,
            italic: self.subtitle_italic,
            ass_override: match self.subtitles_with_style {
                StyledSubtitles::Keep => 0,
                StyledSubtitles::Resize => 1,
                StyledSubtitles::Replace => 2,
                StyledSubtitles::Strip => 3,
            },
        };
        let mut options = subtitles::style(&style, 100);
        options.extend(self.track_options());
        options.extend([
            // In the picture, so that filling the screen can move them.
            ("sub-use-margins", "no".into()),
            // Also counts where the headphones or speakers take fewer channels.
            ("audio-normalize-downmix", if self.normalize_downmix { "yes" } else { "no" }.into()),
            ("audio-delay", (f64::from(self.audio_sync_ms) / 1000.0).to_string()),
        ]);
        if self.channels != SoundChannels::Original {
            options.push(("audio-channels", subtitles::channels(self.channels.number()).into()));
        }
        options
    }
}

fn codes(languages: &[String]) -> String {
    languages.iter().map(|l| all_codes(l)).collect::<Vec<_>>().join(",")
}

impl Inner {
    pub(crate) fn player_settings(&self) -> PlayerSettings {
        let saved = self.store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading the player's settings: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    /// Bits per second the server may send over today's connection, `None`:
    /// as many as the original has.
    pub(crate) fn max_bitrate(&self) -> Option<u64> {
        let settings = self.player_settings();
        let cellular = self.connection() == Connection::Cellular;
        let mbit = if cellular { settings.max_mbit_cellular } else { settings.max_mbit };
        (mbit > 0).then(|| u64::from(mbit) * 1_000_000)
    }
}
