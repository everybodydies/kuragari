//! User preferences (Settings): stored as one JSON value in the settings
//! table, mirrored in the Slint `Prefs` global, and turned into mpv options.
//!
//! The UI edits `Prefs` directly and calls `changed()`; [`init`] reads the
//! whole global back, saves it and hands old and new values to the player so
//! only the mpv options that changed are touched.

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex, RwLock};

use anyhow::bail;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, SharedString};

use kuragari_core::messages::MessageGroup;
use kuragari_core::my_list::AnimeOn;
use kuragari_core::next_season::{self, How};
use kuragari_core::skips::{ShowSkips, Skips};
use kuragari_core::subtitles::{self, SubtitleStyle, clean_langs};

use crate::app::{AppRef, sync_model};
use crate::discover_choices;
use crate::search_choices;
use crate::home_rows::{self, Arrangement};
use crate::tracking::{Rules, Services};
use crate::{AppWindow, LibraryLanguages, Prefs as UiPrefs, TrackedLibrary};

// Settings search (its index lives beside this file; ui-preview uses it too).
#[path = "settings_index.rs"]
pub mod settings_index;
mod transfer;

const KEY: &str = "prefs";

/// The languages of one library. `None`: the setting for everything counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryLangs {
    /// Like [`Prefs::audio_lang`]; empty is the file's default track.
    pub audio: Option<String>,
    /// Like [`Prefs::sub_lang`]; empty is the file's default subtitles.
    pub sub: Option<String>,
    /// Like [`Prefs::sub_mode`].
    pub sub_mode: Option<u8>,
}

/// Every setting, with the defaults Kuragari had before Settings existed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    // Playback
    pub autoplay_next: bool,
    pub up_next_countdown: u32,
    /// No countdown once the episode is over: the next one starts at once.
    pub up_next_only_while_playing: bool,
    /// 0 off, 1 show a button, 2 skip automatically.
    pub skip_intro: u8,
    /// This and `skip_preview` are missing in settings from before they had
    /// their own choice: see [`Prefs::fill_in`].
    #[serde(default = "unset")]
    pub skip_recap: u8,
    pub skip_credits: u8,
    #[serde(default = "unset")]
    pub skip_preview: u8,
    /// Seconds an automatic skip waits, 0 = straight away.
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
    /// What picking a song does: 0 finds it on Spotify, 1 on YouTube, 2 copies its
    /// name.
    pub song_pick: u8,
    /// Where the server marked nothing, chapter names say what to skip.
    pub skip_by_chapters: bool,
    pub rewind_on_resume: u32,
    pub skip_small: u32,
    pub skip_large: u32,
    pub show_chapters: bool,
    pub keep_speed: bool,
    pub click_toggles_pause: bool,
    pub start_fullscreen: bool,
    pub exit_fullscreen_on_close: bool,
    pub max_volume: u32,
    /// Mbit/s, 0 = original quality.
    pub max_bitrate: u32,
    // Video
    pub hwdec: bool,
    pub deinterlace: bool,
    /// The picture's colours in the black bars (player settings menu).
    pub ambient_light: bool,
    /// 0 normal, 1 large, 2 extra large.
    pub buffer: u8,
    // Audio
    pub audio_lang: String,
    /// 0 original, 1 up to 5.1, 2 stereo.
    pub audio_channels: u8,
    pub downmix_normalize: bool,
    pub loudnorm: bool,
    pub passthrough: bool,
    // Subtitles
    pub sub_lang: String,
    /// 0 always, 1 only for other-language audio, 2 off.
    pub sub_mode: u8,
    pub remember_tracks: bool,
    pub sub_font: String,
    pub sub_size: u32,
    pub sub_color: u8,
    pub sub_border_size: u32,
    pub sub_border_color: u8,
    /// 0 none, 1 translucent box, 2 solid box.
    pub sub_background: u8,
    pub sub_position: u32,
    pub sub_bold: bool,
    pub sub_italic: bool,
    /// 0 keep, 1 scale, 2 force mine, 3 strip.
    pub sub_ass_override: u8,
    pub sub_use_margins: bool,
    /// Libraries with languages of their own, by Jellyfin library id.
    pub library_langs: BTreeMap<String, LibraryLangs>,
    // Appearance
    pub accent: u8,
    pub black_background: bool,
    pub card_size: u8,
    pub show_watched: bool,
    pub show_unwatched_count: bool,
    pub hide_spoilers: bool,
    pub show_hero: bool,
    /// Which rows Home shows, and their order.
    pub home_rows: Arrangement,
    /// Which rows My list's Discover shows, and their order (`discover_rows`).
    pub discover_rows: Arrangement,
    /// The order of Search's sections (`search_choices`).
    pub search_sections: Arrangement,
    /// AniList and Simkl have a section each there.
    pub search_split: bool,
    pub continue_click_plays: bool,
    pub episode_click_opens: bool,
    pub reduce_motion: bool,
    // Tracking
    pub simkl_enabled: bool,
    pub anilist_enabled: bool,
    pub mal_enabled: bool,
    /// Which of them an anime goes to, and is shown from.
    pub anime_on: AnimeOn,
    /// Rewatches are kept apart on Simkl (PRO and VIP accounts only).
    pub simkl_rewatches: bool,
    /// Also send what is marked watched by hand or watched in other
    /// Jellyfin apps.
    pub track_elsewhere: bool,
    pub watched_percent: u32,
    /// Count as watched when the credits start, where the server marks them
    /// (`watched_percent` for the rest, and always at "The very end").
    pub watched_at_credits: bool,
    /// Scores in the Rate sheet: 10 (1 to 10) or 100 (1 to 100). Either way
    /// one score is sent: AniList gets it exactly, Simkl rounded to 1 to 10.
    pub rating_scale: u32,
    /// Offer to rate a movie or season when it has just been finished.
    pub ask_rating: bool,
    /// Jellyfin library ids whose items are never sent to Simkl.
    pub simkl_untracked: Vec<String>,
    /// As `simkl_untracked`, for AniList.
    pub anilist_untracked: Vec<String>,
    /// And for MyAnimeList.
    pub mal_untracked: Vec<String>,
    /// From before each service had its own list: [`Prefs::fill_in`] gives
    /// it to both.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub untracked_libraries: Vec<String>,
    // Seerr
    /// Older setting for its three rows on Home, read once and turned into
    /// `home_rows`.
    #[serde(skip_serializing)]
    pub show_discover: bool,
    /// Films missing from a collection and seasons missing from a series,
    /// on their pages.
    pub seerr_in_library: bool,
    /// Its Request results in Search.
    pub seerr_in_search: bool,
    // Seerr requests
    /// Seasons ticked when the season picker opens: 0 all, 1 the first
    /// missing one, 2 the newest, 3 none.
    pub request_seasons: u8,
    /// Ask for the quality before each movie request. Off: one from a
    /// cover goes out at once, in Seerr's default quality.
    pub request_ask_quality: bool,
    /// The next season of a show, near the end of the one being watched:
    /// 0 off, 1 ask, 2 automatic (`kuragari_core::next_season::How`).
    pub request_next_season: u8,
    /// So many episodes before the last.
    pub request_next_season_before: u32,
    // Downloads
    /// Empty: the default folder (Videos/Kuragari).
    pub download_dir: String,
    /// Mbit/s of a transcoded download, 0 = the original file.
    pub download_quality: u32,
    /// GB all downloads together may take, 0 = no limit. New ones wait
    /// when there is no room; nothing is deleted for it.
    pub download_limit: u32,
    pub download_concurrency: u32,
    pub download_subtitles: bool,
    /// Hold downloads back on cellular, hotspots and metered connections.
    pub download_not_on_cellular: bool,
    /// Older setting, read once and turned into `delete_watched`.
    #[serde(skip_serializing)]
    pub delete_after_watching: bool,
    /// Watched downloads: 0 keep, 1 delete right away, 2 delete
    /// `delete_watched_days` after watching (or `delete_watched_hours`, unless
    /// 0), 3 keep the last `keep_watched`
    /// of each show. A show's own setting can override it.
    pub delete_watched: u8,
    pub delete_watched_days: u32,
    pub delete_watched_hours: u32,
    pub keep_watched: u32,
    /// Delete a show's downloads once it is Completed and rated on AniList
    /// (per season) or Simkl (the whole show). With neither connected, ask
    /// to once Jellyfin says it is watched (`downloads::finished`).
    pub delete_when_rated: bool,
    /// Deleting a whole show's downloads also turns off its auto-download.
    pub stop_sync_on_delete: bool,
    /// Replace downloads by themselves once the server has a newer file.
    pub auto_newer: bool,
    /// Auto-download the shows on the Watching lists of AniList, MyAnimeList and Simkl
    /// (`downloads::watching`): the next few episodes of each, up to a
    /// total of unwatched ones for all of them.
    pub auto_watching: bool,
    pub auto_watching_simkl: bool,
    pub auto_watching_mal: bool,
    pub auto_watching_per_show: u32,
    pub auto_watching_total: u32,
    /// When their season runs out of episodes, go on with the next one's.
    pub auto_watching_next_season: bool,
    /// Play the downloaded copy even when the server is reachable.
    pub prefer_downloads: bool,
    // Notifications (sent by the system, see src/notify.rs)
    pub notify_episodes: bool,
    pub notify_requests: bool,
    pub notify_downloads: bool,
    pub notify_versions: bool,
    // Short messages inside the window (see `Prefs::says`)
    pub say_sync: bool,
    pub say_lists: bool,
    pub say_requests: bool,
    pub say_downloads: bool,
    // Advanced
    pub mpv_options: String,
    pub debug_logging: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            autoplay_next: true,
            up_next_countdown: 5,
            up_next_only_while_playing: false,
            skip_intro: 1,
            skip_recap: 1,
            skip_credits: 1,
            skip_preview: 1,
            skip_delay: 0,
            skip_joined: true,
            hide_skip_after: 5,
            show_songs: false,
            song_pick: 0,
            skip_by_chapters: true,
            rewind_on_resume: 0,
            skip_small: 10,
            skip_large: 30,
            show_chapters: true,
            keep_speed: false,
            click_toggles_pause: true,
            start_fullscreen: false,
            exit_fullscreen_on_close: true,
            max_volume: 130,
            max_bitrate: 0,
            hwdec: true,
            deinterlace: false,
            ambient_light: false,
            buffer: 0,
            audio_lang: String::new(),
            audio_channels: 0,
            downmix_normalize: false,
            loudnorm: false,
            passthrough: false,
            sub_lang: "en,eng".into(),
            sub_mode: 0,
            remember_tracks: true,
            sub_font: String::new(),
            sub_size: 55,
            sub_color: 0,
            sub_border_size: 3,
            sub_border_color: 0,
            sub_background: 0,
            sub_position: 100,
            sub_bold: false,
            sub_italic: false,
            sub_ass_override: 0,
            sub_use_margins: false,
            library_langs: BTreeMap::new(),
            accent: 0,
            black_background: false,
            card_size: 1,
            show_watched: true,
            show_unwatched_count: true,
            hide_spoilers: false,
            show_hero: true,
            home_rows: Arrangement::default(),
            discover_rows: Arrangement::default(),
            search_sections: Arrangement::default(),
            search_split: true,
            continue_click_plays: false,
            episode_click_opens: false,
            reduce_motion: false,
            simkl_enabled: true,
            anilist_enabled: true,
            mal_enabled: true,
            anime_on: AnimeOn::TOGETHER,
            simkl_rewatches: false,
            track_elsewhere: true,
            watched_percent: 90,
            watched_at_credits: true,
            rating_scale: 10,
            ask_rating: true,
            simkl_untracked: Vec::new(),
            anilist_untracked: Vec::new(),
            mal_untracked: Vec::new(),
            untracked_libraries: Vec::new(),
            show_discover: true,
            seerr_in_library: true,
            seerr_in_search: true,
            request_seasons: 0,
            request_ask_quality: true,
            request_next_season: How::Ask.into(),
            request_next_season_before: next_season::BEFORE,
            download_dir: String::new(),
            download_quality: 0,
            download_limit: 0,
            download_concurrency: 2,
            download_subtitles: true,
            download_not_on_cellular: false,
            delete_after_watching: false,
            delete_watched: 0,
            delete_watched_days: 7,
            delete_watched_hours: 0,
            keep_watched: 2,
            delete_when_rated: false,
            stop_sync_on_delete: true,
            auto_newer: false,
            auto_watching: false,
            auto_watching_simkl: false,
            auto_watching_mal: false,
            auto_watching_per_show: 3,
            auto_watching_total: 20,
            auto_watching_next_season: true,
            prefer_downloads: true,
            notify_episodes: true,
            notify_requests: true,
            notify_downloads: true,
            notify_versions: true,
            say_sync: true,
            say_lists: true,
            say_requests: true,
            say_downloads: true,
            mpv_options: String::new(),
            debug_logging: false,
        }
    }
}

/// Marks a setting the saved value doesn't have yet.
const UNSET: u8 = u8::MAX;

fn unset() -> u8 {
    UNSET
}

impl Prefs {
    /// Fills in settings that are newer than the saved value: recaps
    /// followed `skip_intro`, and previews get a button unless skipping
    /// was off altogether. "What gets updated" was one list for both
    /// services.
    fn fill_in(&mut self) {
        for id in std::mem::take(&mut self.untracked_libraries) {
            for list in [&mut self.simkl_untracked, &mut self.anilist_untracked] {
                if !list.contains(&id) {
                    list.push(id.clone());
                }
            }
        }
        if self.skip_recap == UNSET {
            self.skip_recap = self.skip_intro;
        }
        if self.skip_preview == UNSET {
            self.skip_preview = u8::from(self.skip_intro != 0 || self.skip_credits != 0);
        }
    }

    /// Every number within what Settings lets you pick, whatever a field or
    /// an imported file says.
    fn in_range(mut self) -> Self {
        for (choice, last) in [
            (&mut self.skip_intro, 2),
            (&mut self.skip_recap, 2),
            (&mut self.skip_credits, 2),
            (&mut self.skip_preview, 2),
            (&mut self.buffer, 2),
            (&mut self.audio_channels, 2),
            (&mut self.sub_mode, 2),
            (&mut self.sub_color, subtitles::COLORS.len() as u8 - 1),
            (&mut self.sub_border_color, subtitles::BORDER_COLORS.len() as u8 - 1),
            (&mut self.sub_background, 2),
            (&mut self.sub_ass_override, 3),
            (&mut self.accent, 5),
            (&mut self.card_size, 2),
            (&mut self.request_seasons, 3),
            (&mut self.request_next_season, 2),
            (&mut self.delete_watched, 3),
            (&mut self.song_pick, 2),
        ] {
            *choice = (*choice).min(last);
        }
        for (number, min, max) in [
            (&mut self.up_next_countdown, 0, 120),
            (&mut self.skip_delay, 0, 60),
            (&mut self.hide_skip_after, 0, 60),
            (&mut self.rewind_on_resume, 0, 300),
            (&mut self.skip_small, 1, 600),
            (&mut self.skip_large, 1, 600),
            (&mut self.max_volume, 100, 300),
            (&mut self.max_bitrate, 0, 200),
            (&mut self.sub_size, 10, 200),
            (&mut self.sub_border_size, 0, 20),
            (&mut self.sub_position, 0, 150),
            (&mut self.watched_percent, 50, 100),
            (&mut self.request_next_season_before, 0, 99),
            (&mut self.download_quality, 0, 200),
            (&mut self.download_limit, 0, 100_000),
            (&mut self.download_concurrency, 1, 4),
            (&mut self.delete_watched_days, 1, 365),
            (&mut self.delete_watched_hours, 0, crate::downloads::MAX_CLEANUP_HOURS),
            (&mut self.keep_watched, 1, 99),
            (&mut self.auto_watching_per_show, 1, 99),
            (&mut self.auto_watching_total, 1, 999),
        ] {
            *number = (*number).clamp(min, max);
        }
        for own in self.library_langs.values_mut() {
            own.sub_mode = own.sub_mode.filter(|&m| m <= 2);
        }
        if self.rating_scale != 100 {
            self.rating_scale = 10;
        }
        self
    }

    /// Whether messages of `group` show.
    pub fn says(&self, group: MessageGroup) -> bool {
        match group {
            MessageGroup::Sync => self.say_sync,
            MessageGroup::Lists => self.say_lists,
            MessageGroup::Requests => self.say_requests,
            MessageGroup::Downloads => self.say_downloads,
        }
    }

    /// Whether markers for the intro, credits... matter: something that has them can be
    /// skipped, or the credits decide when a video counts as watched.
    pub fn uses_segments(&self) -> bool {
        self.watched_at_credits
            || [self.skip_intro, self.skip_recap, self.skip_credits, self.skip_preview].iter().any(|&m| m != 0)
    }

    /// The "Skip ..." settings.
    pub fn skips(&self) -> Skips {
        Skips { intro: self.skip_intro, recap: self.skip_recap, credits: self.skip_credits, preview: self.skip_preview }
    }

    /// These settings as they apply to a show with choices of its `own`.
    pub fn with_skips(mut self, own: ShowSkips) -> Prefs {
        let Skips { intro, recap, credits, preview } = own.over(self.skips());
        (self.skip_intro, self.skip_recap) = (intro, recap);
        (self.skip_credits, self.skip_preview) = (credits, preview);
        self
    }

    /// What happens to watched downloads, unless a show says otherwise.
    pub fn cleanup(&self) -> crate::downloads::Cleanup {
        crate::downloads::Cleanup::from_parts(self.delete_watched.into(), self.cleanup_hours(), self.keep_watched)
    }

    fn cleanup_hours(&self) -> u32 {
        crate::downloads::cleanup_hours(self.delete_watched_days, self.delete_watched_hours)
    }

    /// Share of a video that counts as watched, 0..=1.
    pub fn watched_fraction(&self) -> f64 {
        f64::from(self.watched_percent.clamp(50, 100)) / 100.0
    }

    /// When something counts as watched.
    pub fn watched_rule(&self) -> kuragari_core::progress::WatchedRule {
        kuragari_core::progress::WatchedRule { share: self.watched_fraction(), at_credits: self.watched_at_credits }
    }

    /// Streaming limit in bits per second, `None` for original quality.
    pub fn max_bitrate_bps(&self) -> Option<u64> {
        (self.max_bitrate > 0).then(|| u64::from(self.max_bitrate) * 1_000_000)
    }

    /// These settings as they apply to something in `library`: its own
    /// languages where it has them.
    pub fn for_library(&self, library: Option<&str>) -> Prefs {
        let mut p = self.clone();
        if let Some(own) = library.and_then(|id| self.library_langs.get(id)) {
            if let Some(v) = &own.audio {
                p.audio_lang = v.clone();
            }
            if let Some(v) = &own.sub {
                p.sub_lang = v.clone();
            }
            if let Some(v) = own.sub_mode {
                p.sub_mode = v;
            }
        }
        p
    }

    fn subtitle_style(&self) -> SubtitleStyle<'_> {
        SubtitleStyle {
            font: &self.sub_font,
            size: self.sub_size,
            color: self.sub_color,
            border_size: self.sub_border_size,
            border_color: self.sub_border_color,
            background: self.sub_background,
            position: self.sub_position,
            bold: self.sub_bold,
            italic: self.sub_italic,
            ass_override: self.sub_ass_override,
        }
    }

    /// What gets updated on the tracking services.
    pub fn rules(&self) -> Rules {
        Rules {
            updates: Services { simkl: self.simkl_enabled, anilist: self.anilist_enabled, mal: self.mal_enabled },
            anime: self.anime_on,
            simkl_rewatches: self.simkl_rewatches,
            simkl_untracked: self.simkl_untracked.clone(),
            anilist_untracked: self.anilist_untracked.clone(),
            mal_untracked: self.mal_untracked.clone(),
        }
    }
}

static CURRENT: LazyLock<RwLock<Prefs>> = LazyLock::new(|| RwLock::new(Prefs::default()));
pub use kuragari_core::item_library::LibraryView;

/// Libraries last loaded from Jellyfin, for the settings made per library.
static LIBRARIES: Mutex<Vec<LibraryView>> = Mutex::new(Vec::new());

/// The current preferences.
pub fn get() -> Prefs {
    CURRENT.read().map(|p| p.clone()).unwrap_or_default()
}

fn set_current(p: Prefs) {
    crate::log_file::set_detailed(p.debug_logging);
    crate::tracking::set_anime_on(p.anime_on);
    if let Ok(mut g) = CURRENT.write() {
        *g = p;
    }
}

/// Reads the saved preferences (defaults for anything missing) and makes
/// them current. Call before mpv is created.
pub fn load(store: &store::Store) -> Prefs {
    let p = read(store);
    set_current(p.clone());
    p
}

fn read(store: &store::Store) -> Prefs {
    let mut p = match store.get::<Prefs>(KEY) {
        Ok(Some(p)) => p,
        Ok(None) => Prefs::default(),
        Err(e) => match store.get::<serde_json::Value>(KEY) {
            // One field this build can't read (e.g. written by another
            // version): keep every other setting.
            Ok(Some(raw)) => {
                let (p, skipped) = from_value_lenient(&raw);
                // Runs before the logger starts.
                eprintln!("[kuragari] some settings could not be read and use their defaults: {}", skipped.join(", "));
                p
            }
            _ => {
                eprintln!("[kuragari] settings could not be read, using defaults: {e}");
                Prefs::default()
            }
        },
    };
    p.fill_in();
    if p.delete_after_watching {
        p.delete_after_watching = false;
        if p.delete_watched == 0 {
            p.delete_watched = 1;
        }
    }
    if !p.show_discover {
        p.show_discover = true;
        kuragari_core::home::hide_seerr(&mut p.home_rows);
    }
    p
}

/// Reads saved settings field by field: a field with the wrong type or
/// range gets its default instead of resetting every setting. Returns the
/// names of the fields that were dropped.
fn from_value_lenient(raw: &serde_json::Value) -> (Prefs, Vec<String>) {
    let Some(obj) = raw.as_object() else { return (Prefs::default(), vec!["(all)".into()]) };
    let mut kept = serde_json::Map::new();
    let mut skipped = Vec::new();
    for (k, v) in obj {
        let one = serde_json::Value::Object([(k.clone(), v.clone())].into_iter().collect());
        if serde_json::from_value::<Prefs>(one).is_ok() {
            kept.insert(k.clone(), v.clone());
        } else {
            skipped.push(k.clone());
        }
    }
    let p = serde_json::from_value(serde_json::Value::Object(kept)).unwrap_or_default();
    (p, skipped)
}

/// Checks that downloads can be written to `dir` (a "Download folder"
/// value; empty means the default folder): an absolute path to a folder
/// that exists or can be created, and is writable.
fn check_download_dir(dir: &str) -> anyhow::Result<()> {
    let dir = dir.trim();
    if dir.is_empty() {
        return Ok(());
    }
    let path = match dir.strip_prefix("~/") {
        Some(rest) => match directories::BaseDirs::new() {
            Some(d) => d.home_dir().join(rest),
            None => bail!("there is no home folder"),
        },
        None => std::path::PathBuf::from(dir),
    };
    if !path.is_absolute() {
        bail!("enter a full path, like /home/me/Videos");
    }
    std::fs::create_dir_all(&path)?;
    if !path.is_dir() {
        bail!("that is a file, not a folder");
    }
    // A folder that exists can still be read-only.
    let probe = path.join(format!(".kuragari-write-test-{}", std::process::id()));
    std::fs::write(&probe, b"")?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Swaps every setting for `new` (Reset, an import and their Undo). False when
/// they can't be saved: it says so, and nothing changes.
fn replace_all(app: &AppRef, w: &AppWindow, new: Prefs) -> bool {
    if !save(app, &new) {
        return false;
    }
    to_ui(w, &new);
    apply(app, w, new, true);
    true
}

/// Saves `new` and applies it. When it can't be saved it says so, and `new`
/// counts until Kuragari quits.
fn commit(app: &AppRef, w: &AppWindow, new: Prefs) {
    if new != get() {
        save(app, &new);
        apply(app, w, new, false);
    }
}

/// Makes `new` the settings that count, with all that a change sets off. The
/// only way to do that while the app runs, but for [`set_cleanup`].
/// `custom_options`: the user's own mpv lines as well.
fn apply(app: &AppRef, w: &AppWindow, new: Prefs, custom_options: bool) {
    let old = get();
    set_current(new.clone());
    crate::player::apply_prefs(w, &old, &new, custom_options);
    if custom_options {
        let skipped = skipped_option_lines(&new.mpv_options);
        w.global::<UiPrefs>().set_mpv_options_note(skipped.join("\n").into());
    }
    for effect in effects(&old, &new) {
        effect.happen(app, w, &old, &new);
    }
}

/// What a change of settings sets off outside mpv.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// What Settings says about each library.
    Libraries,
    LearnDownloadLibraries,
    HomeRows,
    DiscoverRows,
    SearchSections,
    SeerrInLibrary,
    SeerrInSearch,
    NextSeason,
    TrackersSwitched,
    AnimeSwitched,
    /// The pages kept of titles say something else now.
    TitlePages,
    CheckRewatches,
    WatchedElsewhere,
    AutoplayOff,
    StartDownloads,
    DownloadSpace,
    Cellular,
    FinishedDownloads,
    AutoWatching,
    AutoNewer,
    CleanUp,
}

/// In the order they happen.
fn effects(old: &Prefs, new: &Prefs) -> Vec<Effect> {
    use Effect::*;
    macro_rules! differ {
        ($($field:ident),+) => { $(old.$field != new.$field)||+ };
    }
    [
        // The libraries that follow the shared languages say what they are.
        (Libraries, differ!(audio_lang, sub_lang, sub_mode, library_langs, simkl_untracked, anilist_untracked, mal_untracked)),
        (LearnDownloadLibraries, old.library_langs.is_empty() && !new.library_langs.is_empty()),
        (HomeRows, differ!(home_rows)),
        (DiscoverRows, differ!(discover_rows)),
        (SearchSections, differ!(search_sections, search_split)),
        (SeerrInLibrary, differ!(seerr_in_library)),
        (SeerrInSearch, differ!(seerr_in_search)),
        (NextSeason, differ!(request_next_season, request_next_season_before)),
        // A film's Rewatch button goes by them, and the page below Settings
        // says where its title stands.
        (TrackersSwitched, differ!(anime_on, simkl_rewatches, simkl_enabled, anilist_enabled, mal_enabled)),
        (AnimeSwitched, differ!(anime_on)),
        // The next episode's name is on them, or left out.
        (TitlePages, differ!(anime_on, hide_spoilers)),
        (CheckRewatches, !old.simkl_rewatches && new.simkl_rewatches),
        (WatchedElsewhere, differ!(track_elsewhere, simkl_enabled, anilist_enabled, mal_enabled, anime_on)),
        (AutoplayOff, old.autoplay_next && !new.autoplay_next),
        (StartDownloads, differ!(download_concurrency)),
        (DownloadSpace, differ!(download_limit, download_quality)),
        (Cellular, differ!(download_not_on_cellular)),
        (FinishedDownloads, differ!(delete_when_rated)),
        (AutoWatching, differ!(auto_watching, auto_watching_simkl, auto_watching_mal, auto_watching_per_show, auto_watching_total, auto_watching_next_season)),
        (AutoNewer, differ!(auto_newer)),
        (CleanUp, old.cleanup() != new.cleanup()),
    ]
    .into_iter()
    .filter_map(|(effect, happens)| happens.then_some(effect))
    .collect()
}

impl Effect {
    fn happen(self, app: &AppRef, w: &AppWindow, old: &Prefs, new: &Prefs) {
        match self {
            Effect::Libraries => refresh_libraries(w),
            Effect::LearnDownloadLibraries => crate::item_library::learn_downloads(app),
            Effect::HomeRows => home_rows_changed(app, w, &old.home_rows, &new.home_rows),
            Effect::DiscoverRows => discover_rows_changed(app, w),
            Effect::SearchSections => {
                w.global::<UiPrefs>().set_search_split(new.search_split);
                refresh_search_sections(w, false);
                if old.search_split != new.search_split {
                    crate::lists::search_split_changed(w);
                }
                // A title in two sections shows in the upper one.
                crate::requests::show_results(app, w, false);
                crate::lists::search_beside_changed(app, w);
            }
            // Also on the pages below Settings, which don't reload when you go
            // back to them.
            Effect::SeerrInLibrary => {
                crate::extras::reload_missing(app, w);
                crate::person::follow_settings(app, w);
            }
            Effect::SeerrInSearch => crate::library::refresh_search(app, w),
            Effect::NextSeason => next_season::clear(app),
            Effect::AnimeSwitched => crate::lists::anime_switched(w),
            Effect::TitlePages => {
                crate::titles::expire();
                if new.hide_spoilers {
                    crate::library::season::blur_stills(app, w);
                }
            }
            Effect::TrackersSwitched => crate::extras::trackers_switched(app, w),
            Effect::CheckRewatches => crate::tracking::check_rewatches(app),
            // Turned on, what is watched already is noted at once: only what
            // comes after counts.
            Effect::WatchedElsewhere => crate::elsewhere::switched(app),
            Effect::AutoplayOff => crate::player::autoplay_off(app, w),
            Effect::StartDownloads => crate::downloads::start_queued(app),
            Effect::DownloadSpace => crate::downloads::space_changed(app, w),
            Effect::Cellular => crate::downloads::cellular_changed(app, w),
            Effect::FinishedDownloads => crate::downloads::check_finished_soon(),
            Effect::AutoWatching => crate::downloads::watching_changed(app, w),
            Effect::AutoNewer => {
                // Under a title it says whether its newer file comes by itself.
                crate::downloads::refresh_ui(app, w);
                crate::downloads::wake_sync();
            }
            Effect::CleanUp => crate::downloads::cleanup_changed(app, w, crate::downloads::Revert::Settings(old.cleanup())),
        }
    }
}

/// Says so when it fails, and returns false.
fn save(app: &AppRef, p: &Prefs) -> bool {
    let saved = app.store.set(KEY, p);
    if let Err(e) = &saved {
        app.toast(format!("Couldn't save settings: {e}"), true);
    }
    saved.is_ok()
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let ui = w.global::<UiPrefs>();
    settings_index::wire(w);
    init_home_rows(app, &ui);
    init_discover_rows(app, &ui);
    init_search_sections(app, &ui);
    refresh_search_sections(w, false);
    transfer::init(app, &ui);
    to_ui(w, &get());
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_data_dir(app.paths.data_dir.display().to_string().into());

    {
        let app = app.clone();
        ui.on_changed(move || {
            if let Some(w) = app.ui.upgrade() {
                update(&app, &w, false);
            }
        });
    }
    {
        let app = app.clone();
        // A language chip: 0 subtitles, 1 audio.
        ui.on_lang_toggle(move |target, code| {
            let Some(w) = app.ui.upgrade() else { return };
            let ui = w.global::<UiPrefs>();
            if target == 0 {
                ui.set_sub_lang(toggle_lang(&ui.get_sub_lang(), &code).into());
            } else {
                ui.set_audio_lang(toggle_lang(&ui.get_audio_lang(), &code).into());
            }
            update(&app, &w, false);
        });
    }
    {
        let app = app.clone();
        ui.on_apply_mpv_options(move || {
            if let Some(w) = app.ui.upgrade() {
                update(&app, &w, true);
            }
        });
    }
    {
        let app = app.clone();
        ui.on_reset(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let old = get();
            if !replace_all(&app, &w, Prefs::default()) {
                return;
            }
            // Undo puts back every setting as it was before the reset.
            app.toast_undo(
                "Settings reset to their defaults",
                crate::app::UNDO_WINDOW,
                move |app, w| {
                    if replace_all(app, w, old) {
                        app.toast("Settings restored", false);
                    }
                },
                |_| {},
            );
        });
    }
    {
        let app = app.clone();
        ui.on_clear_image_cache(move || {
            app.images.clear();
            app.toast("Image cache cleared", false);
        });
    }
    {
        let app = app.clone();
        ui.on_open_log_folder(move || {
            let dir = crate::log_file::dir(&app.paths);
            if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| open::that_detached(&dir)) {
                app.toast(format!("Couldn't open {}: {e}", dir.display()), true);
            }
        });
    }
    {
        let app = app.clone();
        ui.on_toggle_simkl_library(move |id| toggle_library(&app, &id, |p| &mut p.simkl_untracked));
    }
    {
        let app = app.clone();
        ui.on_toggle_anilist_library(move |id| toggle_library(&app, &id, |p| &mut p.anilist_untracked));
    }
    {
        let app = app.clone();
        ui.on_toggle_mal_library(move |id| toggle_library(&app, &id, |p| &mut p.mal_untracked));
    }
    {
        let app = app.clone();
        ui.on_library_lang_toggle(move |id, target, code| {
            change_library(&app, &id, |own| {
                let list = own_list(own, target);
                // The first pick starts a new list, not one on top of the
                // languages everything else uses.
                *list = Some(toggle_lang(list.as_deref().unwrap_or(""), &code));
            });
        });
    }
    {
        let app = app.clone();
        ui.on_library_lang_source(move |id, target, source| {
            change_library(&app, &id, |own| match source {
                LANGS_SHARED => *own_list(own, target) = None,
                LANGS_FILE_DEFAULT => *own_list(own, target) = Some(String::new()),
                _ => {}
            });
        });
    }
    {
        let app = app.clone();
        ui.on_library_lang_codes(move |id, target, codes| {
            change_library(&app, &id, |own| *own_list(own, target) = Some(codes.to_string()));
        });
    }
    {
        let app = app.clone();
        ui.on_library_sub_mode(move |id, mode| {
            change_library(&app, &id, |own| own.sub_mode = (0..=2).contains(&mode).then(|| u8_of(mode)));
        });
    }
}

/// Where a library's languages come from, as `LibraryLanguages` says it.
const LANGS_SHARED: i32 = 0;
const LANGS_FILE_DEFAULT: i32 = 1;
const LANGS_PICKED: i32 = 2;

/// A library's own list: 0 subtitles, 1 audio (as for `lang-toggle`).
fn own_list(own: &mut LibraryLangs, target: i32) -> &mut Option<String> {
    if target == 0 { &mut own.sub } else { &mut own.audio }
}

/// Changes the languages of library `id`, then saves and applies them.
fn change_library(app: &AppRef, id: &str, change: impl FnOnce(&mut LibraryLangs)) {
    let Some(w) = app.ui.upgrade() else { return };
    let mut new = get();
    let mut own = new.library_langs.remove(id).unwrap_or_default();
    change(&mut own);
    // A library that follows the shared settings again needs no entry.
    if own != LibraryLangs::default() {
        new.library_langs.insert(id.to_string(), own);
    }
    commit(app, &w, new);
    // Also when nothing changed: the row shows what counts, not what was pressed.
    refresh_libraries(&w);
}

/// Settings > Home and Discover > Rows on Home.
fn init_home_rows(app: &AppRef, ui: &UiPrefs) {
    ui.on_home_rows_opened({
        let app = app.clone();
        move || {
            if let Some(w) = app.ui.upgrade() {
                refresh_home_rows(&w, true);
            }
        }
    });
    ui.on_home_row_show({
        let app = app.clone();
        move |pos, shown| {
            let Some(w) = app.ui.upgrade() else { return };
            let new = home_rows::with_shown(&w, &get().home_rows, pos, shown);
            set_home_rows(&app, &w, new);
        }
    });
    ui.on_home_row_move({
        let app = app.clone();
        move |from, to| {
            let Some(w) = app.ui.upgrade() else { return };
            let new = home_rows::with_moved(&w, &get().home_rows, &listed_home_rows(&w), from, to);
            set_home_rows(&app, &w, new);
        }
    });
    ui.on_home_rows_reset({
        let app = app.clone();
        move || {
            let Some(w) = app.ui.upgrade() else { return };
            let old = get().home_rows;
            set_home_rows(&app, &w, Arrangement::default());
            app.toast_undo(
                "Rows on Home are back to their defaults",
                crate::app::UNDO_WINDOW,
                move |app, w| set_home_rows(app, w, old),
                |_| {},
            );
        }
    });
}

/// Settings > Home and Discover > Rows on Discover.
fn init_discover_rows(app: &AppRef, ui: &UiPrefs) {
    ui.on_discover_rows_opened({
        let app = app.clone();
        move || {
            if let Some(w) = app.ui.upgrade() {
                refresh_discover_rows(&w, true);
            }
        }
    });
    ui.on_discover_row_show({
        let app = app.clone();
        move |pos, shown| {
            let Some(w) = app.ui.upgrade() else { return };
            let new = discover_choices::with_shown(&w, &get().discover_rows, pos, shown);
            set_discover_rows(&app, &w, new);
        }
    });
    ui.on_discover_row_move({
        let app = app.clone();
        move |from, to| {
            let Some(w) = app.ui.upgrade() else { return };
            let new = discover_choices::with_moved(&w, &get().discover_rows, &crate::lists::discover_services(), from, to);
            set_discover_rows(&app, &w, new);
        }
    });
    ui.on_discover_rows_reset({
        let app = app.clone();
        move || {
            let Some(w) = app.ui.upgrade() else { return };
            let old = get().discover_rows;
            set_discover_rows(&app, &w, Arrangement::default());
            app.toast_undo(
                "Discover is back to its usual rows",
                crate::app::UNDO_WINDOW,
                move |app, w| set_discover_rows(app, w, old),
                |_| {},
            );
        }
    });
}

/// Settings > Home and Discover > Search results.
fn init_search_sections(app: &AppRef, ui: &UiPrefs) {
    ui.on_search_sections_opened({
        let app = app.clone();
        move || {
            if let Some(w) = app.ui.upgrade() {
                refresh_search_sections(&w, true);
            }
        }
    });
    ui.on_search_section_move({
        let app = app.clone();
        move |from, to| {
            let Some(w) = app.ui.upgrade() else { return };
            let new = search_choices::with_moved(&w, &get().search_sections, from, to);
            commit(&app, &w, Prefs { search_sections: new, ..get() });
        }
    });
    ui.on_search_sections_reset({
        let app = app.clone();
        move || {
            let Some(w) = app.ui.upgrade() else { return };
            let old = get().search_sections;
            commit(&app, &w, Prefs { search_sections: Arrangement::default(), ..get() });
            app.toast_undo(
                "Search results are back in their usual order",
                crate::app::UNDO_WINDOW,
                move |app, w| commit(app, w, Prefs { search_sections: old, ..get() }),
                |_| {},
            );
        }
    });
}

/// Brings Settings' list up to date: a service or Seerr came or went.
pub fn refresh_search_sections(w: &AppWindow, rebuild: bool) {
    let sections = get().search_sections;
    search_choices::arrange(w, &sections);
    search_choices::show(w, &sections, rebuild);
}

/// Saves which rows Discover shows and their order, and applies it.
fn set_discover_rows(app: &AppRef, w: &AppWindow, new: Arrangement) {
    commit(app, w, Prefs { discover_rows: new, ..get() });
}

fn discover_rows_changed(app: &AppRef, w: &AppWindow) {
    refresh_discover_rows(w, false);
    crate::lists::discover_arranged(app, w);
}

/// Brings Settings' list up to date: other rows can show since a service came
/// or went.
pub fn refresh_discover_rows(w: &AppWindow, rebuild: bool) {
    discover_choices::show(w, &get().discover_rows, &crate::lists::discover_services(), rebuild);
}

/// Switches a library on or off in one service's list of those left out.
fn toggle_library(app: &AppRef, id: &str, list: fn(&mut Prefs) -> &mut Vec<String>) {
    let Some(w) = app.ui.upgrade() else { return };
    let mut p = get();
    let left_out = list(&mut p);
    if left_out.iter().any(|l| l == id) {
        left_out.retain(|l| l != id);
    } else {
        left_out.push(id.to_owned());
    }
    commit(app, &w, p);
}

fn update(app: &AppRef, w: &AppWindow, custom_options: bool) {
    let old = get();
    let mut new = from_ui(w, &old);
    if new.download_dir != old.download_dir {
        // Said under the field, where the folder was typed.
        let error = match check_download_dir(&new.download_dir) {
            Ok(()) => String::new(),
            Err(e) => {
                let msg = format!("Can't download to {}: {e}. Still using the folder before.", new.download_dir);
                new.download_dir = old.download_dir.clone();
                w.global::<UiPrefs>().set_download_dir(s(&old.download_dir));
                msg
            }
        };
        w.global::<UiPrefs>().set_download_dir_error(error.into());
    }
    if new == old && !custom_options {
        return;
    }
    save(app, &new);
    let u = w.global::<UiPrefs>();
    u.set_audio_lang_label(lang_label(&new.audio_lang).into());
    u.set_sub_lang_label(lang_label(&new.sub_lang).into());
    let n = custom_options_list(&new.mpv_options).len();
    apply(app, w, new, custom_options);
    if custom_options {
        app.toast(
            if n == 0 {
                "No mpv options to apply".to_string()
            } else {
                format!("Applied {n} mpv option{}", if n == 1 { "" } else { "s" })
            },
            false,
        );
    }
}

/// Puts Settings' "After watching" back, e.g. when its change was
/// cancelled. Sets nothing off: that would ask about it again.
pub fn set_cleanup(app: &AppRef, w: &AppWindow, c: crate::downloads::Cleanup) {
    let mut p = get();
    let (mode, hours, keep) = c.parts(p.cleanup());
    p.delete_watched = u8_of(mode);
    (p.delete_watched_days, p.delete_watched_hours) = crate::downloads::cleanup_settings(u32_of(hours).max(1));
    p.keep_watched = u32_of(keep).max(1);
    set_current(p.clone());
    save(app, &p);
    to_ui(w, &p);
}

/// Shown as the placeholder of "Download folder".
pub fn set_default_download_dir(w: &AppWindow, dir: &std::path::Path) {
    w.global::<UiPrefs>().set_download_dir_default(dir.display().to_string().into());
}

/// Called when the Jellyfin libraries load, for the settings made per
/// library.
pub fn set_libraries(w: &AppWindow, libs: Vec<LibraryView>) {
    if let Ok(mut g) = LIBRARIES.lock() {
        *g = libs;
    }
    refresh_libraries(w);
    refresh_home_rows(w, false);
    // Where a new library's row goes depends on the ones before it.
    arrange_home(w);
}

/// The server's libraries as (id, name).
fn named_libraries() -> Vec<(String, String)> {
    LIBRARIES.lock().map(|g| g.iter().map(|l| (l.id.clone(), l.name.clone())).collect()).unwrap_or_default()
}

/// The rows Settings lists under Rows on Home.
fn listed_home_rows(w: &AppWindow) -> Vec<(String, String)> {
    let libraries = named_libraries();
    home_rows::listed(w, &libraries)
}

/// AniList, Simkl or Seerr connected or dropped: Settings lists other rows.
pub fn home_sources_changed(w: &AppWindow) {
    refresh_home_rows(w, false);
}

fn refresh_home_rows(w: &AppWindow, rebuild: bool) {
    home_rows::show_choices(w, &get().home_rows, &listed_home_rows(w), rebuild);
}

/// Puts Home's loaded rows in the user's order, without the ones turned
/// off. Call after changing `home-rows` or `discover-rows`.
pub fn arrange_home(w: &AppWindow) {
    let libraries = named_libraries();
    home_rows::arrange(w, &get().home_rows, &libraries);
}

/// Saves which rows Home shows and their order, and applies it.
fn set_home_rows(app: &AppRef, w: &AppWindow, new: Arrangement) {
    commit(app, w, Prefs { home_rows: new, ..get() });
}

/// Shows a new arrangement on Home and in Settings, and loads the rows it
/// turned on (rows that are off aren't loaded).
fn home_rows_changed(app: &AppRef, w: &AppWindow, old: &Arrangement, new: &Arrangement) {
    refresh_home_rows(w, false);
    if old == new {
        return;
    }
    arrange_home(w);
    if home_rows::shows_any_seerr(old) != home_rows::shows_any_seerr(new) {
        crate::discover::load(app, w, true);
    }
    // Next Up lists what Continue Watching shows only while that is off.
    let turned_on = old.hidden.iter().any(|k| new.shows(k) && !home_rows::is_seerr(k));
    if turned_on || old.shows(home_rows::CONTINUE) != new.shows(home_rows::CONTINUE) {
        crate::library::load_home(app, w);
    }
}

/// Whether the server's libraries were loaded since the app started.
pub fn libraries_loaded() -> bool {
    LIBRARIES.lock().is_ok_and(|g| !g.is_empty())
}

/// False when the server's libraries are loaded and `id` isn't one of them.
pub fn library_may_exist(id: &str) -> bool {
    LIBRARIES.lock().map_or(true, |g| g.is_empty() || g.iter().any(|l| l.id == id))
}

/// Reads the server's libraries as last loaded; none before that.
pub fn with_libraries<T>(f: impl FnOnce(&[LibraryView]) -> T) -> T {
    f(&LIBRARIES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A library's row in "Languages per library".
fn library_languages(p: &Prefs, id: &str, name: &str) -> LibraryLanguages {
    let own = p.library_langs.get(id).cloned().unwrap_or_default();
    let source = |list: &Option<String>| match list {
        None => LANGS_SHARED,
        Some(l) if clean_langs(l).is_empty() => LANGS_FILE_DEFAULT,
        Some(_) => LANGS_PICKED,
    };
    let codes = |list: &Option<String>| s(list.as_deref().unwrap_or(""));
    let label = |list: &Option<String>| lang_label(list.as_deref().unwrap_or("")).into();
    LibraryLanguages {
        id: id.into(),
        name: name.into(),
        summary: if own == LibraryLangs::default() {
            "Use general setting".into()
        } else {
            languages_summary(&p.for_library(Some(id))).into()
        },
        audio_source: source(&own.audio),
        audio_codes: codes(&own.audio),
        audio_label: label(&own.audio),
        sub_source: source(&own.sub),
        sub_codes: codes(&own.sub),
        sub_label: label(&own.sub),
        sub_mode: own.sub_mode.map_or(-1, i32::from),
    }
}

/// The languages in short: "Japanese audio · English subtitles".
fn languages_summary(p: &Prefs) -> String {
    let named = |codes: &str, what: &str| match lang_label(codes) {
        l if l.is_empty() => format!("default {what}"),
        l => format!("{l} {what}"),
    };
    let audio = match lang_label(&p.audio_lang) {
        l if l.is_empty() => "Default audio".to_string(),
        l => format!("{l} audio"),
    };
    let subs = match p.sub_mode {
        2 => "no subtitles".to_string(),
        1 => format!("{} for other languages", named(&p.sub_lang, "subtitles")),
        _ => named(&p.sub_lang, "subtitles"),
    };
    format!("{audio} · {subs}")
}

fn refresh_libraries(w: &AppWindow) {
    let p = get();
    let rules = p.rules();
    let rows: Vec<TrackedLibrary> = LIBRARIES
        .lock()
        .map(|g| {
            g.iter()
                .map(|l| {
                    let on = rules.library_tracked(&l.id);
                    TrackedLibrary { id: l.id.as_str().into(), name: l.name.as_str().into(), simkl: on.simkl, anilist: on.anilist, mal: on.mal }
                })
                .collect()
        })
        .unwrap_or_default();
    let ui = w.global::<UiPrefs>();
    // The rows stay (and so does the list's scroll position), so a switch
    // slides when it's flipped.
    if let Some(new) = sync_model(&ui.get_tracked_libraries(), rows, |l| l.id.clone()) {
        ui.set_tracked_libraries(new);
    }
    // Not collections: what's in one belongs to another library.
    let rows: Vec<LibraryLanguages> = LIBRARIES
        .lock()
        .map(|g| {
            g.iter()
                .filter(|l| l.kind != "boxsets")
                .map(|l| library_languages(&p, &l.id, &l.name))
                .collect()
        })
        .unwrap_or_default();
    if let Some(new) = sync_model(&ui.get_library_languages(), rows, |l| l.id.clone()) {
        ui.set_library_languages(new);
    }
}

fn s(v: &str) -> SharedString {
    v.into()
}

fn i(v: impl Into<i64>) -> i32 {
    v.into().clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn u32_of(v: i32) -> u32 {
    v.max(0) as u32
}

fn u8_of(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn to_ui(w: &AppWindow, p: &Prefs) {
    let u = w.global::<UiPrefs>();
    // About a folder that was typed, and these settings bring their own.
    u.set_download_dir_error(Default::default());
    u.set_audio_lang_label(lang_label(&p.audio_lang).into());
    u.set_sub_lang_label(lang_label(&p.sub_lang).into());
    u.set_autoplay_next(p.autoplay_next);
    u.set_up_next_countdown(i(p.up_next_countdown));
    u.set_up_next_only_while_playing(p.up_next_only_while_playing);
    u.set_skip_intro(i(p.skip_intro));
    u.set_skip_recap(i(p.skip_recap));
    u.set_skip_credits(i(p.skip_credits));
    u.set_skip_preview(i(p.skip_preview));
    u.set_skip_delay(i(p.skip_delay));
    u.set_skip_joined(p.skip_joined);
    u.set_hide_skip_after(i(p.hide_skip_after));
    u.set_show_songs(p.show_songs);
    u.set_song_pick(i(p.song_pick));
    u.set_skip_by_chapters(p.skip_by_chapters);
    u.set_rewind_on_resume(i(p.rewind_on_resume));
    u.set_skip_small(i(p.skip_small));
    u.set_skip_large(i(p.skip_large));
    u.set_show_chapters(p.show_chapters);
    u.set_keep_speed(p.keep_speed);
    u.set_click_toggles_pause(p.click_toggles_pause);
    u.set_start_fullscreen(p.start_fullscreen);
    u.set_exit_fullscreen_on_close(p.exit_fullscreen_on_close);
    u.set_max_volume(i(p.max_volume));
    u.set_max_bitrate(i(p.max_bitrate));
    u.set_hwdec(p.hwdec);
    u.set_deinterlace(p.deinterlace);
    u.set_ambient_light(p.ambient_light);
    u.set_buffer(i(p.buffer));
    u.set_audio_lang(s(&p.audio_lang));
    u.set_audio_channels(i(p.audio_channels));
    u.set_downmix_normalize(p.downmix_normalize);
    u.set_loudnorm(p.loudnorm);
    u.set_passthrough(p.passthrough);
    u.set_sub_lang(s(&p.sub_lang));
    u.set_sub_mode(i(p.sub_mode));
    u.set_remember_tracks(p.remember_tracks);
    u.set_sub_font(s(&p.sub_font));
    u.set_sub_size(i(p.sub_size));
    u.set_sub_color(i(p.sub_color));
    u.set_sub_border_size(i(p.sub_border_size));
    u.set_sub_border_color(i(p.sub_border_color));
    u.set_sub_background(i(p.sub_background));
    u.set_sub_position(i(p.sub_position));
    u.set_sub_bold(p.sub_bold);
    u.set_sub_italic(p.sub_italic);
    u.set_sub_ass_override(i(p.sub_ass_override));
    u.set_sub_use_margins(p.sub_use_margins);
    u.set_accent(i(p.accent));
    u.set_black_background(p.black_background);
    u.set_card_size(i(p.card_size));
    u.set_show_watched(p.show_watched);
    u.set_show_unwatched_count(p.show_unwatched_count);
    u.set_hide_spoilers(p.hide_spoilers);
    u.set_show_hero(p.show_hero);
    u.set_continue_click_plays(p.continue_click_plays);
    u.set_episode_click_opens(p.episode_click_opens);
    u.set_reduce_motion(p.reduce_motion);
    u.set_search_split(p.search_split);
    u.set_simkl_enabled(p.simkl_enabled);
    u.set_anilist_enabled(p.anilist_enabled);
    u.set_mal_enabled(p.mal_enabled);
    u.set_anime_simkl(p.anime_on.simkl);
    u.set_anime_anilist(p.anime_on.anilist);
    u.set_anime_mal(p.anime_on.mal);
    u.set_anime_together(p.anime_on.together);
    u.set_track_elsewhere(p.track_elsewhere);
    u.set_simkl_rewatches(p.simkl_rewatches);
    u.set_watched_percent(i(p.watched_percent));
    u.set_watched_at_credits(p.watched_at_credits);
    u.set_seerr_in_library(p.seerr_in_library);
    u.set_seerr_in_search(p.seerr_in_search);
    u.set_rating_scale(if p.rating_scale == 100 { 100 } else { 10 });
    u.set_ask_rating(p.ask_rating);
    u.set_request_seasons(i(p.request_seasons));
    u.set_request_ask_quality(p.request_ask_quality);
    u.set_request_next_season(i(p.request_next_season));
    u.set_request_next_season_before(i(p.request_next_season_before));
    u.set_download_dir(s(&p.download_dir));
    u.set_download_quality(i(p.download_quality));
    u.set_download_limit(i(p.download_limit));
    u.set_download_concurrency(i(p.download_concurrency));
    u.set_download_subtitles(p.download_subtitles);
    u.set_download_not_on_cellular(p.download_not_on_cellular);
    u.set_delete_watched(i(p.delete_watched));
    u.set_delete_watched_hours(i(p.cleanup_hours()));
    u.set_keep_watched(i(p.keep_watched));
    u.set_delete_when_rated(p.delete_when_rated);
    u.set_stop_sync_on_delete(p.stop_sync_on_delete);
    u.set_auto_newer(p.auto_newer);
    u.set_auto_watching(p.auto_watching);
    u.set_auto_watching_simkl(p.auto_watching_simkl);
    u.set_auto_watching_mal(p.auto_watching_mal);
    u.set_auto_watching_per_show(i(p.auto_watching_per_show));
    u.set_auto_watching_total(i(p.auto_watching_total));
    u.set_auto_watching_next_season(p.auto_watching_next_season);
    u.set_prefer_downloads(p.prefer_downloads);
    u.set_notify_episodes(p.notify_episodes);
    u.set_notify_requests(p.notify_requests);
    u.set_notify_downloads(p.notify_downloads);
    u.set_notify_versions(p.notify_versions);
    u.set_say_sync(p.say_sync);
    u.set_say_lists(p.say_lists);
    u.set_say_requests(p.say_requests);
    u.set_say_downloads(p.say_downloads);
    u.set_mpv_options(s(&p.mpv_options));
    u.set_debug_logging(p.debug_logging);
}

/// Reads the `Prefs` global. What isn't in it stays as in `old`.
fn from_ui(w: &AppWindow, old: &Prefs) -> Prefs {
    let u = w.global::<UiPrefs>();
    let (delete_watched_days, delete_watched_hours) = crate::downloads::cleanup_settings(u32_of(u.get_delete_watched_hours()));
    Prefs {
        autoplay_next: u.get_autoplay_next(),
        up_next_countdown: u32_of(u.get_up_next_countdown()),
        up_next_only_while_playing: u.get_up_next_only_while_playing(),
        skip_intro: u8_of(u.get_skip_intro()),
        skip_recap: u8_of(u.get_skip_recap()),
        skip_credits: u8_of(u.get_skip_credits()),
        skip_preview: u8_of(u.get_skip_preview()),
        skip_delay: u32_of(u.get_skip_delay()),
        skip_joined: u.get_skip_joined(),
        hide_skip_after: u32_of(u.get_hide_skip_after()),
        show_songs: u.get_show_songs(),
        song_pick: u8_of(u.get_song_pick()),
        skip_by_chapters: u.get_skip_by_chapters(),
        rewind_on_resume: u32_of(u.get_rewind_on_resume()),
        skip_small: u32_of(u.get_skip_small()),
        skip_large: u32_of(u.get_skip_large()),
        show_chapters: u.get_show_chapters(),
        keep_speed: u.get_keep_speed(),
        click_toggles_pause: u.get_click_toggles_pause(),
        start_fullscreen: u.get_start_fullscreen(),
        exit_fullscreen_on_close: u.get_exit_fullscreen_on_close(),
        max_volume: u32_of(u.get_max_volume()),
        max_bitrate: u32_of(u.get_max_bitrate()),
        hwdec: u.get_hwdec(),
        deinterlace: u.get_deinterlace(),
        ambient_light: u.get_ambient_light(),
        buffer: u8_of(u.get_buffer()),
        audio_lang: u.get_audio_lang().to_string(),
        audio_channels: u8_of(u.get_audio_channels()),
        downmix_normalize: u.get_downmix_normalize(),
        loudnorm: u.get_loudnorm(),
        passthrough: u.get_passthrough(),
        sub_lang: u.get_sub_lang().to_string(),
        sub_mode: u8_of(u.get_sub_mode()),
        remember_tracks: u.get_remember_tracks(),
        sub_font: u.get_sub_font().to_string(),
        sub_size: u32_of(u.get_sub_size()),
        sub_color: u8_of(u.get_sub_color()),
        sub_border_size: u32_of(u.get_sub_border_size()),
        sub_border_color: u8_of(u.get_sub_border_color()),
        sub_background: u8_of(u.get_sub_background()),
        sub_position: u32_of(u.get_sub_position()),
        sub_bold: u.get_sub_bold(),
        sub_italic: u.get_sub_italic(),
        sub_ass_override: u8_of(u.get_sub_ass_override()),
        sub_use_margins: u.get_sub_use_margins(),
        library_langs: old.library_langs.clone(),
        accent: u8_of(u.get_accent()),
        black_background: u.get_black_background(),
        card_size: u8_of(u.get_card_size()),
        show_watched: u.get_show_watched(),
        show_unwatched_count: u.get_show_unwatched_count(),
        hide_spoilers: u.get_hide_spoilers(),
        show_hero: u.get_show_hero(),
        home_rows: old.home_rows.clone(),
        discover_rows: old.discover_rows.clone(),
        search_sections: old.search_sections.clone(),
        search_split: u.get_search_split(),
        show_discover: old.show_discover,
        seerr_in_library: u.get_seerr_in_library(),
        seerr_in_search: u.get_seerr_in_search(),
        continue_click_plays: u.get_continue_click_plays(),
        episode_click_opens: u.get_episode_click_opens(),
        reduce_motion: u.get_reduce_motion(),
        simkl_enabled: u.get_simkl_enabled(),
        anilist_enabled: u.get_anilist_enabled(),
        mal_enabled: u.get_mal_enabled(),
        anime_on: AnimeOn { anilist: u.get_anime_anilist(), mal: u.get_anime_mal(), simkl: u.get_anime_simkl(), together: u.get_anime_together() },
        track_elsewhere: u.get_track_elsewhere(),
        simkl_rewatches: u.get_simkl_rewatches(),
        watched_percent: u32_of(u.get_watched_percent()),
        watched_at_credits: u.get_watched_at_credits(),
        rating_scale: if u.get_rating_scale() == 100 { 100 } else { 10 },
        ask_rating: u.get_ask_rating(),
        simkl_untracked: old.simkl_untracked.clone(),
        anilist_untracked: old.anilist_untracked.clone(),
        mal_untracked: old.mal_untracked.clone(),
        untracked_libraries: old.untracked_libraries.clone(),
        request_seasons: u8_of(u.get_request_seasons()),
        request_ask_quality: u.get_request_ask_quality(),
        request_next_season: u8_of(u.get_request_next_season()),
        request_next_season_before: u32_of(u.get_request_next_season_before()),
        download_dir: u.get_download_dir().trim().to_string(),
        download_quality: u32_of(u.get_download_quality()),
        download_limit: u32_of(u.get_download_limit()),
        download_concurrency: u32_of(u.get_download_concurrency()),
        download_subtitles: u.get_download_subtitles(),
        download_not_on_cellular: u.get_download_not_on_cellular(),
        delete_after_watching: old.delete_after_watching,
        delete_watched: u8_of(u.get_delete_watched()),
        delete_watched_days,
        delete_watched_hours,
        keep_watched: u32_of(u.get_keep_watched()),
        delete_when_rated: u.get_delete_when_rated(),
        stop_sync_on_delete: u.get_stop_sync_on_delete(),
        auto_newer: u.get_auto_newer(),
        auto_watching: u.get_auto_watching(),
        auto_watching_simkl: u.get_auto_watching_simkl(),
        auto_watching_mal: u.get_auto_watching_mal(),
        auto_watching_per_show: u32_of(u.get_auto_watching_per_show()),
        auto_watching_total: u32_of(u.get_auto_watching_total()),
        auto_watching_next_season: u.get_auto_watching_next_season(),
        prefer_downloads: u.get_prefer_downloads(),
        notify_episodes: u.get_notify_episodes(),
        notify_requests: u.get_notify_requests(),
        notify_downloads: u.get_notify_downloads(),
        notify_versions: u.get_notify_versions(),
        say_sync: u.get_say_sync(),
        say_lists: u.get_say_lists(),
        say_requests: u.get_say_requests(),
        say_downloads: u.get_say_downloads(),
        mpv_options: u.get_mpv_options().to_string(),
        debug_logging: u.get_debug_logging(),
    }
    .in_range()
}

// ----- mpv ------------------------------------------------------------------

/// The mpv options these settings control, as (option, value) pairs. The
/// same list is used at startup and when a setting changes.
pub fn mpv_options(p: &Prefs) -> BTreeMap<&'static str, String> {
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let (max, back) = match p.buffer {
        1 => ("400MiB", "150MiB"),
        2 => ("1GiB", "300MiB"),
        _ => ("150MiB", "50MiB"),
    };
    let mut m = BTreeMap::new();
    m.insert(
        "hwdec",
        if p.hwdec { "auto-safe" } else { "no" }.to_string(),
    );
    m.insert("deinterlace", yes(p.deinterlace));
    m.insert("demuxer-max-bytes", max.to_string());
    m.insert("demuxer-max-back-bytes", back.to_string());
    m.insert("volume-max", p.max_volume.clamp(100, 300).to_string());

    m.insert("alang", clean_langs(&p.audio_lang));
    m.insert("audio-channels", subtitles::channels(p.audio_channels).to_string());
    m.insert("audio-normalize-downmix", yes(p.downmix_normalize));
    m.insert(
        "af",
        if p.loudnorm {
            "lavfi=[dynaudnorm=f=250:g=31]"
        } else {
            ""
        }
        .to_string(),
    );
    m.insert(
        "audio-spdif",
        // Evening out needs decoded sound, which passthrough doesn't give.
        if p.passthrough && !p.loudnorm {
            "ac3,eac3,dts,dts-hd,truehd"
        } else {
            ""
        }
        .to_string(),
    );

    m.extend(subtitles::languages(&p.sub_lang, p.sub_mode));
    // Past 100 is below the picture, which ambient light doesn't draw.
    let lowest = if p.ambient_light { 100 } else { 150 };
    m.extend(subtitles::style(&p.subtitle_style(), lowest));
    // With ambient light the bars aren't drawn, so nothing may sit in them.
    m.insert("sub-use-margins", yes(p.sub_use_margins && !p.ambient_light));
    m
}

/// The mpv options `library` sets itself. The rest stay as they are for
/// everything.
pub fn library_options(p: &Prefs, library: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(own) = library.and_then(|id| p.library_langs.get(id)) else { return Vec::new() };
    let mut names = Vec::new();
    if own.audio.is_some() {
        names.push("alang");
    }
    if own.sub.is_some() {
        names.push("slang");
    }
    if own.sub_mode.is_some() {
        names.extend(["subs-with-matching-audio", "subs-fallback"]);
    }
    let mut all = mpv_options(&p.for_library(library));
    names.into_iter().filter_map(|n| Some((n, all.remove(n)?))).collect()
}

/// Options Kuragari needs for drawing video in its window; custom lines can't
/// change them.
const PROTECTED: &[&str] = &[
    "vo",
    "wid",
    "gpu-context",
    "gpu-api",
    "idle",
    "input-default-bindings",
    "osc",
    "video-timing-offset",
    "keep-open",
    "config",
    "config-dir",
    "input-ipc-server",
];

/// Parses the "mpv options" box: one `option=value` per line, `#` comments,
/// an optional leading `--`, and a bare `option` meaning `option=yes`.
/// Lines of the mpv options box that Apply leaves out, each with the reason.
pub fn skipped_option_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let k = l.trim_start_matches("--").split('=').next().unwrap_or("").trim();
            if k.is_empty() || k.contains(char::is_whitespace) {
                Some(format!("Skipped \"{l}\": write it as option=value"))
            } else if PROTECTED.contains(&k) {
                Some(format!("Skipped \"{l}\": Kuragari sets {k} itself"))
            } else {
                None
            }
        })
        .collect()
}

/// "en,eng,jpn" read back as "English, then Japanese"; codes it doesn't
/// know are named as typed with "(unknown code)".
pub fn lang_label(codes: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    for code in codes.split(',').map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()) {
        let name = lang_name(&code).map(str::to_string).unwrap_or_else(|| format!("{code} (unknown code)"));
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.len() {
        0 => String::new(),
        1 => names.remove(0),
        _ => {
            let last = names.pop().unwrap_or_default();
            format!("{}, then {last}", names.join(", then "))
        }
    }
}

/// Adds the language `code` stands for to the end of the comma list, or
/// takes it out (in every code style it's written in) when it's there.
pub fn toggle_lang(list: &str, code: &str) -> String {
    let code = code.trim().to_ascii_lowercase();
    let name = lang_name(&code);
    let same = |c: &str| {
        let c = c.to_ascii_lowercase();
        c == code || (name.is_some() && lang_name(&c) == name)
    };
    let mut codes: Vec<&str> = list.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    if codes.iter().any(|c| same(c)) {
        codes.retain(|c| !same(c));
    } else if !code.is_empty() {
        codes.push(&code);
    }
    codes.join(",")
}

/// Common ISO 639-1 / 639-2 codes, as mpv matches them.
pub fn lang_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" | "eng" => "English",
        "ja" | "jpn" => "Japanese",
        "de" | "ger" | "deu" => "German",
        "fr" | "fre" | "fra" => "French",
        "es" | "spa" => "Spanish",
        "it" | "ita" => "Italian",
        "pt" | "por" => "Portuguese",
        "nl" | "dut" | "nld" => "Dutch",
        "sv" | "swe" => "Swedish",
        "no" | "nor" | "nb" | "nob" => "Norwegian",
        "da" | "dan" => "Danish",
        "fi" | "fin" => "Finnish",
        "pl" | "pol" => "Polish",
        "ru" | "rus" => "Russian",
        "uk" | "ukr" => "Ukrainian",
        "cs" | "cze" | "ces" => "Czech",
        "tr" | "tur" => "Turkish",
        "ar" | "ara" => "Arabic",
        "he" | "heb" => "Hebrew",
        "hi" | "hin" => "Hindi",
        "zh" | "chi" | "zho" => "Chinese",
        "ko" | "kor" => "Korean",
        "th" | "tha" => "Thai",
        "vi" | "vie" => "Vietnamese",
        "id" | "ind" => "Indonesian",
        "el" | "gre" | "ell" => "Greek",
        "hu" | "hun" => "Hungarian",
        "ro" | "rum" | "ron" => "Romanian",
        "bg" | "bul" => "Bulgarian",
        "hr" | "hrv" => "Croatian",
        "sr" | "srp" => "Serbian",
        "sk" | "slo" | "slk" => "Slovak",
        "sl" | "slv" => "Slovenian",
        "et" | "est" => "Estonian",
        "lv" | "lav" => "Latvian",
        "lt" | "lit" => "Lithuanian",
        "is" | "ice" | "isl" => "Icelandic",
        "ca" | "cat" => "Catalan",
        "eu" | "baq" | "eus" => "Basque",
        "gl" | "glg" => "Galician",
        "fa" | "per" | "fas" => "Persian",
        "ur" | "urd" => "Urdu",
        "bn" | "ben" => "Bengali",
        "ta" | "tam" => "Tamil",
        "te" | "tel" => "Telugu",
        "ml" | "mal" => "Malayalam",
        "ms" | "may" | "msa" => "Malay",
        "tl" | "tgl" | "fil" => "Filipino",
        _ => return None,
    })
}

pub fn custom_options_list(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(custom_option).collect()
}

/// The option in one line of the box. `None`: it has none that counts.
fn custom_option(line: &str) -> Option<(String, String)> {
    let l = line.trim();
    if l.is_empty() || l.starts_with('#') {
        return None;
    }
    let l = l.trim_start_matches("--");
    let (k, v) = match l.split_once('=') {
        Some((k, v)) => (k.trim(), v.trim()),
        None => (l, "yes"),
    };
    if k.is_empty() || k.contains(char::is_whitespace) {
        log::warn!("ignoring mpv option line: {l}");
        return None;
    }
    if PROTECTED.contains(&k) {
        log::warn!("mpv option {k} is set by Kuragari and can't be changed");
        return None;
    }
    let v = v.trim_matches('"');
    Some((k.to_string(), v.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_chips_toggle() {
        use super::toggle_lang;
        assert_eq!(toggle_lang("en,eng", "eng"), "");
        assert_eq!(toggle_lang("jpn,en,eng", "eng"), "jpn");
        assert_eq!(toggle_lang("jpn", "eng"), "jpn,eng");
        assert_eq!(toggle_lang("", "jpn"), "jpn");
        assert_eq!(toggle_lang(" ja , xx ", "jpn"), "xx");
    }

    #[test]
    fn language_labels() {
        assert_eq!(super::lang_label("en,eng"), "English");
        assert_eq!(super::lang_label("jpn, eng"), "Japanese, then English");
        assert_eq!(super::lang_label("xx"), "xx (unknown code)");
        assert_eq!(super::lang_label(""), "");
    }

    #[test]
    fn newer_skip_settings_start_from_the_older_ones() {
        let load = |json: &str| {
            let mut p: Prefs = serde_json::from_str(json).unwrap();
            p.fill_in();
            (p.skip_intro, p.skip_recap, p.skip_preview)
        };
        assert_eq!(load(r#"{"skip_intro": 2}"#), (2, 2, 1));
        assert_eq!(load(r#"{"skip_intro": 0}"#), (0, 0, 1));
        assert_eq!(load(r#"{"skip_intro": 0, "skip_credits": 0}"#), (0, 0, 0));
        assert_eq!(load(r#"{"skip_intro": 2, "skip_recap": 0, "skip_preview": 2}"#), (2, 0, 2));
        assert_eq!(load("{}"), (1, 1, 1));
    }

    #[test]
    fn skipped_mpv_lines() {
        let s = super::skipped_option_lines("# c\ndeband=yes\nbad line=1\n");
        assert_eq!(s.len(), 1);
        assert!(s[0].contains("bad line"));
    }

    use super::*;

    #[test]
    fn what_a_change_sets_off() {
        use Effect::*;
        type Change = fn(&mut Prefs);
        let on = Prefs { simkl_rewatches: false, ..Prefs::default() };
        assert_eq!(effects(&on, &on), []);
        let cases: [(Change, &[Effect]); 16] = [
            (|p| p.sub_size += 1, &[]),
            (|p| p.audio_lang = "jpn".into(), &[Libraries]),
            (|p| p.simkl_untracked.push("lib".into()), &[Libraries]),
            (|p| p.library_langs = with_library(LibraryLangs { sub_mode: Some(1), ..Default::default() }).library_langs, &[Libraries, LearnDownloadLibraries]),
            (|p| p.home_rows.hidden.push("latest".into()), &[HomeRows]),
            (|p| p.discover_rows.hidden.push("trending".into()), &[DiscoverRows]),
            (|p| p.search_split = false, &[SearchSections]),
            (|p| p.hide_spoilers = !p.hide_spoilers, &[TitlePages]),
            (|p| p.anime_on = AnimeOn::NOT_SIMKL, &[TrackersSwitched, AnimeSwitched, TitlePages, WatchedElsewhere]),
            (|p| p.simkl_rewatches = true, &[TrackersSwitched, CheckRewatches]),
            (|p| p.download_limit += 10, &[DownloadSpace]),
            (|p| p.auto_watching = !p.auto_watching, &[AutoWatching]),
            (|p| p.auto_watching_simkl = !p.auto_watching_simkl, &[AutoWatching]),
            (|p| p.auto_watching_mal = !p.auto_watching_mal, &[AutoWatching]),
            (|p| p.auto_newer = true, &[AutoNewer]),
            (|p| p.delete_watched = 1, &[CleanUp]),
        ];
        for (i, (change, expected)) in cases.into_iter().enumerate() {
            let mut new = on.clone();
            change(&mut new);
            assert_eq!(effects(&on, &new), expected, "case {i}");
        }
        let playing_on = Prefs { autoplay_next: true, ..on.clone() };
        let stopping = Prefs { autoplay_next: false, ..on };
        assert_eq!(effects(&playing_on, &stopping), [AutoplayOff]);
        assert_eq!(effects(&stopping, &playing_on), [], "turning it on starts nothing");
    }

    /// One that is read from the screen but never put there would go back to
    /// its default with the next change of any other.
    #[test]
    fn every_setting_read_from_the_screen_is_shown_on_it() {
        let source = include_str!("prefs.rs");
        let part = |start: &str| source.split_once(start).and_then(|(_, rest)| rest.split_once("\n}\n")).expect("the function").0;
        let (shown, read) = (part("\nfn to_ui("), part("\nfn from_ui("));
        let names: Vec<&str> = read.split("u.get_").skip(1).filter_map(|rest| rest.split_once("()")).map(|(name, _)| name).collect();
        assert!(names.len() > 50, "{names:?}");
        for name in names {
            assert!(shown.contains(&format!("u.set_{name}(")), "{name} isn't in to_ui");
        }
    }

    #[test]
    fn defaults_match_the_old_behaviour() {
        let m = mpv_options(&Prefs::default());
        assert_eq!(m["hwdec"], "auto-safe");
        assert_eq!(m["demuxer-max-bytes"], "150MiB");
        assert_eq!(m["slang"], "en,eng");
        assert_eq!(m["volume-max"], "130");
        assert_eq!(m["af"], "");
        assert_eq!(Prefs::default().watched_fraction(), 0.9);
        assert_eq!(Prefs::default().max_bitrate_bps(), None);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let p: Prefs = serde_json::from_str(r#"{"skip_small": 5, "unknown_field": 1}"#).unwrap();
        assert_eq!(p.skip_small, 5);
        assert_eq!(p.skip_large, 30);
        assert!(p.autoplay_next);
        assert!(p.watched_at_credits);
    }

    #[test]
    fn one_bad_field_keeps_the_others() {
        let raw = serde_json::json!({"skip_small": 5, "skip_intro": 300, "sub_lang": "jpn", "hwdec": "maybe"});
        assert!(serde_json::from_value::<Prefs>(raw.clone()).is_err());
        let (p, mut skipped) = from_value_lenient(&raw);
        skipped.sort();
        assert_eq!(skipped, ["hwdec", "skip_intro"]);
        assert_eq!(p.skip_small, 5);
        assert_eq!(p.sub_lang, "jpn");
        assert_eq!(p.skip_intro, Prefs::default().skip_intro);
        assert!(p.hwdec);
    }

    #[test]
    fn download_folder_checks() {
        assert!(check_download_dir("").is_ok());
        assert!(check_download_dir("relative/dir").is_err());
        let tmp = std::env::temp_dir().join(format!("kuragari-prefs-test-{}", std::process::id()));
        let nested = tmp.join("a/b");
        assert!(check_download_dir(&nested.display().to_string()).is_ok());
        assert!(nested.is_dir());
        let file = tmp.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(check_download_dir(&file.display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn options_follow_settings() {
        let p = Prefs {
            hwdec: false,
            buffer: 2,
            audio_lang: " jpn , eng,".into(),
            audio_channels: 2,
            loudnorm: true,
            sub_mode: 1,
            sub_background: 2,
            sub_color: 1,
            sub_ass_override: 3,
            max_bitrate: 8,
            ..Prefs::default()
        };
        let m = mpv_options(&p);
        assert_eq!(m["hwdec"], "no");
        assert_eq!(m["demuxer-max-bytes"], "1GiB");
        assert_eq!(m["alang"], "jpn,eng");
        assert_eq!(m["audio-channels"], "stereo");
        assert!(m["af"].contains("dynaudnorm"));
        assert_eq!(m["subs-with-matching-audio"], "no");
        assert_eq!(m["sub-border-style"], "background-box");
        assert_eq!(m["sub-back-color"], "#FF000000");
        assert_eq!(m["sub-color"], "#FFE94D");
        assert_eq!(m["sub-ass-override"], "strip");
        assert_eq!(p.max_bitrate_bps(), Some(8_000_000));
    }

    fn with_library(own: LibraryLangs) -> Prefs {
        Prefs {
            audio_lang: "eng".into(),
            library_langs: [("anime".to_string(), own)].into(),
            ..Prefs::default()
        }
    }

    #[test]
    fn a_library_overrides_only_what_it_sets() {
        let p = with_library(LibraryLangs { audio: Some("jpn".into()), ..Default::default() });
        assert_eq!(library_options(&p, Some("anime")), [("alang", "jpn".to_string())]);
        assert!(library_options(&p, None).is_empty());
        assert!(library_options(&p, Some("movies")).is_empty());
        assert_eq!(p.for_library(Some("movies")).audio_lang, "eng");
        // Empty is the file's default, not "use general setting".
        let p = with_library(LibraryLangs { audio: Some(String::new()), sub_mode: Some(1), ..Default::default() });
        assert_eq!(
            library_options(&p, Some("anime")),
            [
                ("alang", String::new()),
                ("subs-with-matching-audio", "no".into()),
                ("subs-fallback", "default".into())
            ]
        );
        assert_eq!(p.for_library(Some("anime")).sub_mode, 1);
    }

    #[test]
    fn library_rows() {
        let p = with_library(LibraryLangs { audio: Some("jpn".into()), sub_mode: Some(1), ..Default::default() });
        let row = library_languages(&p, "anime", "Anime");
        assert_eq!(row.summary, "Japanese audio · English subtitles for other languages");
        assert_eq!((row.audio_source, row.sub_source, row.sub_mode), (LANGS_PICKED, LANGS_SHARED, 1));
        assert_eq!(library_languages(&p, "movies", "Movies").summary, "Use general setting");
        let p = with_library(LibraryLangs { audio: Some(" ".into()), sub_mode: Some(2), ..Default::default() });
        let row = library_languages(&p, "anime", "Anime");
        assert_eq!(row.summary, "Default audio · no subtitles");
        assert_eq!(row.audio_source, LANGS_FILE_DEFAULT);
    }

    #[test]
    fn library_languages_are_saved() {
        let p = with_library(LibraryLangs { sub: Some("eng".into()), ..Default::default() });
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Prefs>(&json).unwrap(), p);
    }

    #[test]
    fn custom_option_lines() {
        let list = custom_options_list(
            "# comment\n\n--profile=gpu-hq\ndeband\n vo=gpu \nsub-font = \"Noto Sans\"\nbad key=1\n",
        );
        assert_eq!(
            list,
            vec![
                ("profile".to_string(), "gpu-hq".to_string()),
                ("deband".to_string(), "yes".to_string()),
                ("sub-font".to_string(), "Noto Sans".to_string()),
            ]
        );
    }

    #[test]
    fn home_rows_survive_saving() {
        let mut p = Prefs::default();
        p.home_rows.order = vec!["latest:a".into(), "continue".into()];
        p.home_rows.set_shown("next-up", false);
        let back: Prefs = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(back.home_rows, p.home_rows);
    }

    #[test]
    fn seerr_rows_that_were_off_stay_off() {
        let store = store::Store::open_in_memory().unwrap();
        store.set(KEY, &serde_json::json!({ "show_discover": false })).unwrap();
        let mut p = read(&store);
        assert!(!home_rows::shows_any_seerr(&p.home_rows));
        assert!(p.home_rows.shows(home_rows::CONTINUE));
        // Turned on in Rows on Home, one stays on after a restart.
        p.home_rows.set_shown(home_rows::POPULAR, true);
        store.set(KEY, &p).unwrap();
        let p = read(&store);
        assert!(p.home_rows.shows(home_rows::POPULAR) && !p.home_rows.shows(home_rows::TRENDING));
    }

    #[test]
    fn the_shared_library_choice_goes_to_both_services() {
        let store = store::Store::open_in_memory().unwrap();
        store.set(KEY, &serde_json::json!({ "untracked_libraries": ["a", "b"] })).unwrap();
        let p = read(&store);
        assert_eq!((&p.simkl_untracked, &p.anilist_untracked), (&vec!["a".to_string(), "b".into()], &vec!["a".into(), "b".into()]));
        // Switched back on for one service, it stays on after a restart.
        store.set(KEY, &Prefs { simkl_untracked: vec!["a".into()], ..p }).unwrap();
        let p = read(&store);
        assert_eq!((p.simkl_untracked.len(), p.anilist_untracked.len()), (1, 2));
    }
}
