//! Export and import of the settings, as the file both apps read and write
//! (docs/SETTINGS-FILE.md). It holds no sign-ins and no server addresses.

use std::collections::BTreeMap;

use kuragari_core::arrange::Arrangement;
use kuragari_core::downloads::{Cleanup, MAX_CLEANUP_HOURS, cleanup_hours, cleanup_settings};
use kuragari_core::language::{all_codes, languages};
use kuragari_core::my_list::AnimeOn;
use kuragari_core::settings_file::{self, MAX_BYTES, Plan, Settings};
use kuragari_core::subtitles;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::home::Choices;
use crate::tracking::SavedRules;
use crate::player::{REWIND_MAX, SKIP_MAX, SongPick};
use crate::{
    CardSize, DownloadSettings, Error, Inner, Kuragari, LibraryLanguages, LookSettings, MessageSettings, NewsSettings, PlayerSettings, Result, SeerrSettings,
    SkipMode, SoundChannels, StyledSubtitles, SubtitleBox, SubtitlesShown,
};

/// Languages, saved as the desktop app does: "ja,jpn,en,eng".
#[derive(Debug, Clone, Default, PartialEq)]
struct Languages(Vec<String>);

impl Serialize for Languages {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.iter().map(|l| all_codes(l)).collect::<Vec<_>>().join(","))
    }
}

impl<'de> Deserialize<'de> for Languages {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(Self(languages(&String::deserialize(d)?)))
    }
}

/// [`LibraryLanguages`] in the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct LibraryLangs {
    audio: Option<Languages>,
    sub: Option<Languages>,
    sub_mode: Option<u8>,
}

/// The iPhone's settings by the names of the desktop app's, which are the
/// fields of `Prefs` in src/prefs.rs. What only the iPhone has starts with
/// "iphone".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct File {
    autoplay_next: bool,
    up_next_countdown: u32,
    up_next_only_while_playing: bool,
    skip_intro: u8,
    skip_recap: u8,
    skip_credits: u8,
    skip_preview: u8,
    skip_delay: u32,
    skip_joined: bool,
    hide_skip_after: u32,
    show_songs: bool,
    song_pick: u8,
    skip_by_chapters: bool,
    rewind_on_resume: u32,
    skip_small: u32,
    keep_speed: bool,
    iphone_small_window: bool,
    show_chapters: bool,
    max_bitrate: u32,
    iphone_max_bitrate_cellular: u32,
    audio_lang: Languages,
    sub_lang: Languages,
    sub_mode: u8,
    remember_tracks: bool,
    /// Its fonts aren't a computer's.
    iphone_sub_font: String,
    sub_size: u32,
    sub_color: u8,
    sub_border_size: u32,
    sub_border_color: u8,
    sub_background: u8,
    sub_position: u32,
    sub_bold: bool,
    sub_italic: bool,
    sub_ass_override: u8,
    audio_channels: u8,
    downmix_normalize: bool,
    library_langs: BTreeMap<String, LibraryLangs>,
    watched_percent: u32,
    watched_at_credits: bool,
    accent: u8,
    card_size: u8,
    hide_spoilers: bool,
    continue_click_plays: bool,
    episode_click_opens: bool,
    simkl_enabled: bool,
    anilist_enabled: bool,
    mal_enabled: bool,
    anime_on: AnimeOn,
    track_elsewhere: bool,
    ask_rating: bool,
    /// 10 or 100.
    rating_scale: u32,
    simkl_rewatches: bool,
    discover_rows: Arrangement,
    search_sections: Arrangement,
    search_split: bool,
    simkl_untracked: Vec<String>,
    anilist_untracked: Vec<String>,
    mal_untracked: Vec<String>,
    show_hero: bool,
    home_rows: Arrangement,
    seerr_in_library: bool,
    seerr_in_search: bool,
    request_seasons: u8,
    request_next_season: u8,
    request_next_season_before: u32,
    /// On from the start here, and off on a computer, whose file isn't to
    /// turn it off.
    iphone_download_not_on_cellular: bool,
    download_quality: u32,
    download_limit: u32,
    download_concurrency: u32,
    download_subtitles: bool,
    prefer_downloads: bool,
    delete_watched: u8,
    delete_watched_days: u32,
    /// Instead of the days, unless 0.
    delete_watched_hours: u32,
    keep_watched: u32,
    delete_when_rated: bool,
    stop_sync_on_delete: bool,
    auto_watching: bool,
    auto_watching_simkl: bool,
    auto_watching_mal: bool,
    auto_watching_per_show: u32,
    auto_watching_total: u32,
    auto_watching_next_season: bool,
    auto_newer: bool,
    notify_episodes: bool,
    notify_requests: bool,
    notify_downloads: bool,
    say_sync: bool,
    say_lists: bool,
    say_requests: bool,
    say_downloads: bool,
}

/// Those of [`File`] that are kept with the downloads.
const DOWNLOADS: [&str; 19] = [
    "iphone_download_not_on_cellular",
    "download_quality",
    "download_limit",
    "download_concurrency",
    "download_subtitles",
    "prefer_downloads",
    "delete_watched",
    "delete_watched_days",
    "delete_watched_hours",
    "keep_watched",
    "delete_when_rated",
    "stop_sync_on_delete",
    "auto_watching",
    "auto_watching_simkl",
    "auto_watching_mal",
    "auto_watching_per_show",
    "auto_watching_total",
    "auto_watching_next_season",
    "auto_newer",
];

impl File {
    fn cleanup(&self) -> Cleanup {
        Cleanup::from_parts(self.delete_watched.into(), cleanup_hours(self.delete_watched_days, self.delete_watched_hours), self.keep_watched)
    }

    fn set_cleanup(&mut self, cleanup: Cleanup) {
        let (mode, hours, keep) = cleanup.parts(Cleanup::Keep);
        self.delete_watched = mode as u8;
        (self.delete_watched_days, self.delete_watched_hours) = cleanup_settings(hours as u32);
        self.keep_watched = keep as u32;
    }
}

impl Settings for File {
    fn in_range(mut self) -> Self {
        for (choice, last) in [
            (&mut self.skip_intro, 2),
            (&mut self.skip_recap, 2),
            (&mut self.skip_credits, 2),
            (&mut self.skip_preview, 2),
            (&mut self.sub_mode, 2),
            (&mut self.sub_color, subtitles::COLORS.len() as u8 - 1),
            (&mut self.sub_background, 2),
            (&mut self.sub_border_color, subtitles::BORDER_COLORS.len() as u8 - 1),
            (&mut self.sub_ass_override, 3),
            (&mut self.audio_channels, 2),
            (&mut self.accent, 5),
            (&mut self.card_size, 2),
            (&mut self.request_seasons, 3),
            (&mut self.request_next_season, 2),
            (&mut self.delete_watched, 3),
        ] {
            *choice = (*choice).min(last);
        }
        for (number, min, max) in [
            (&mut self.up_next_countdown, 0, 120),
            (&mut self.skip_delay, 0, 60),
            (&mut self.hide_skip_after, 0, 60),
            (&mut self.rewind_on_resume, 0, REWIND_MAX),
            (&mut self.skip_small, 1, SKIP_MAX),
            (&mut self.max_bitrate, 0, 200),
            (&mut self.iphone_max_bitrate_cellular, 0, 200),
            (&mut self.sub_size, 10, 200),
            (&mut self.sub_border_size, 0, 20),
            (&mut self.sub_position, 0, 150),
            (&mut self.watched_percent, 50, 100),
            (&mut self.request_next_season_before, 0, 99),
            (&mut self.download_quality, 0, 200),
            (&mut self.download_limit, 0, 100_000),
            (&mut self.download_concurrency, 1, 4),
            (&mut self.delete_watched_days, 1, 365),
            (&mut self.delete_watched_hours, 0, MAX_CLEANUP_HOURS),
            (&mut self.keep_watched, 1, 99),
            (&mut self.auto_watching_per_show, 1, 99),
            (&mut self.auto_watching_total, 1, 999),
        ] {
            *number = (*number).clamp(min, max);
        }
        if self.rating_scale != 100 {
            self.rating_scale = 10;
        }
        for own in self.library_langs.values_mut() {
            own.sub_mode = own.sub_mode.filter(|&m| m <= 2);
        }
        self
    }

    /// Only the number of the rule that counts is kept.
    fn kept(mut self) -> Self {
        self.set_cleanup(self.cleanup());
        self.library_langs.retain(|_, own| *own != LibraryLangs::default());
        self
    }

    fn deletes_more(&self, before: &Self) -> bool {
        (self.delete_when_rated && !before.delete_when_rated) || (self.cleanup() != before.cleanup() && self.cleanup() != Cleanup::Keep)
    }
}

/// A settings file to save.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SettingsFile {
    /// "kuragari-settings-2026-12-24.json"
    pub name: String,
    pub text: String,
}

/// All settings from before a reset.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OldSettings {
    pub file: SettingsFile,
    pub speed_percent: u32,
    pub audio_sync_ms: i32,
    /// The downloads couldn't be opened, so what is set for them stayed.
    #[uniffi(default = false)]
    pub but_downloads: bool,
}

/// What the player keeps of what was picked in it, which isn't in the file.
#[derive(Clone, Copy, PartialEq)]
struct Picks {
    speed_percent: u32,
    audio_sync_ms: i32,
}

impl Picks {
    fn of(p: &PlayerSettings) -> Self {
        Picks { speed_percent: p.speed_percent, audio_sync_ms: p.audio_sync_ms }
    }
}

#[uniffi::export]
impl Kuragari {
    pub fn export_settings(&self) -> SettingsFile {
        let mut text = settings_file::to_file(&self.inner.file(), &self.inner.device.version);
        if self.inner.downloads.get().is_none() {
            text = without_downloads(&text).unwrap_or(text);
        }
        SettingsFile { name: settings_file::file_name(), text }
    }

    /// What to ask before [`Kuragari::import_settings`] with this file:
    /// "mine.json changes 3 settings." `None` when all are like that already.
    pub fn ask_import(&self, name: String, bytes: Vec<u8>) -> Result<Option<String>> {
        let now = self.inner.file();
        let plan = plan(&now, &name, bytes)?;
        if plan.changes == 0 && plan.unusable > 0 {
            return Err(Error::failed(format!("Nothing in {name} can be used here.")));
        }
        if plan.changes == 0 {
            return Ok(None);
        }
        // What would go right now, as Settings asks for each of the two.
        let after = plan.new.cleanup();
        let watched = (after != now.cleanup()).then(|| self.cleanup_question(None, Some(after.into()))).flatten();
        let rated = (plan.new.delete_when_rated && !now.delete_when_rated).then(|| self.rated_question()).flatten();
        let parts = [Some(settings_file::question(&name, &now, &plan)), watched, rated];
        Ok(Some(parts.into_iter().flatten().collect::<Vec<_>>().join(" ")))
    }

    /// Takes over the settings in the file.
    pub fn import_settings(&self, name: String, bytes: Vec<u8>) -> Result<()> {
        let old = self.inner.file();
        let new = plan(&old, &name, bytes)?.new;
        self.change_all(&old, &new, None)
    }

    /// Puts every setting back to what it was at first, also the speed and the
    /// sound's delay, which are picked in the player. Gives what
    /// [`restore_settings`](Self::restore_settings) undoes it with, `None`:
    /// all are like that already.
    pub fn reset_settings(&self) -> Result<Option<OldSettings>> {
        let (old, new) = (self.inner.file(), File::of(All::default()));
        let (picks, first) = (Picks::of(&self.inner.player_settings()), Picks::of(&PlayerSettings::default()));
        let opened = self.inner.downloads.get().is_some();
        if old == new && picks == first {
            return if opened { Ok(None) } else { Err(Error::failed("Your downloads couldn't be opened, so their settings stay as they are.")) };
        }
        let kept = OldSettings { file: self.export_settings(), speed_percent: picks.speed_percent, audio_sync_ms: picks.audio_sync_ms, but_downloads: !opened };
        self.change_all(&old, &new, Some(first))?;
        Ok(Some(kept))
    }

    pub fn restore_settings(&self, old: OldSettings) -> Result<()> {
        let now = self.inner.file();
        let before = plan(&now, &old.file.name, old.file.text.into_bytes())?.new;
        self.change_all(&now, &before, Some(Picks { speed_percent: old.speed_percent, audio_sync_ms: old.audio_sync_ms }))
    }
}

/// The downloads couldn't start, so what is set for them isn't known.
fn without_downloads(text: &str) -> Option<String> {
    let mut file: serde_json::Value = serde_json::from_str(text).ok()?;
    let settings = file.get_mut("settings")?.as_object_mut()?;
    settings.retain(|name, _| !DOWNLOADS.contains(&name.as_str()));
    Some(format!("{file:#}\n"))
}

/// `name`: the file's, for messages.
fn plan(now: &File, name: &str, bytes: Vec<u8>) -> Result<Plan<File>> {
    let text = if bytes.len() as u64 > MAX_BYTES { String::new() } else { String::from_utf8(bytes).unwrap_or_default() };
    let file = settings_file::from_file(&text).map_err(|e| Error::failed(format!("{name} {e}.")))?;
    Ok(settings_file::plan(now, &file))
}

fn shown_number(shown: SubtitlesShown) -> u8 {
    match shown {
        SubtitlesShown::Always => 0,
        SubtitlesShown::OtherLanguage => 1,
        SubtitlesShown::Never => 2,
    }
}

fn shown(number: u8) -> SubtitlesShown {
    match number {
        0 => SubtitlesShown::Always,
        1 => SubtitlesShown::OtherLanguage,
        _ => SubtitlesShown::Never,
    }
}

/// Every setting as each part of the app keeps its own.
struct All {
    player: PlayerSettings,
    look: LookSettings,
    news: NewsSettings,
    says: MessageSettings,
    rules: SavedRules,
    seerr: SeerrSettings,
    home: Choices,
    downloads: DownloadSettings,
    discover_rows: Arrangement,
    search_sections: Arrangement,
    search_split: bool,
}

impl Default for All {
    fn default() -> Self {
        All {
            player: PlayerSettings::default(),
            look: LookSettings::default(),
            news: NewsSettings::default(),
            says: MessageSettings::default(),
            rules: SavedRules::default(),
            seerr: SeerrSettings::default(),
            home: Choices::default(),
            downloads: DownloadSettings::default(),
            discover_rows: Arrangement::default(),
            search_sections: Arrangement::default(),
            search_split: true,
        }
    }
}

impl Inner {
    fn file(&self) -> File {
        File::of(All {
            player: self.player_settings(),
            look: self.look_settings(),
            news: self.news_settings(),
            says: self.message_settings(),
            rules: self.saved_rules(),
            seerr: self.seerr_settings(),
            home: self.home_choices(),
            downloads: self.download_settings(),
            discover_rows: self.discover_rows(),
            search_sections: self.search_sections(),
            search_split: self.search_split(),
        })
    }
}

impl File {
    fn of(all: All) -> Self {
        let All { player: p, look, news, says, rules, seerr, home, downloads: d, .. } = all;
        let mut file = File {
            autoplay_next: p.autoplay_next,
            up_next_countdown: p.countdown,
            up_next_only_while_playing: p.countdown_only_while_playing,
            skip_intro: p.skip_intro.number(),
            skip_recap: p.skip_recap.number(),
            skip_credits: p.skip_credits.number(),
            skip_preview: p.skip_preview.number(),
            skip_delay: p.skip_delay,
            skip_joined: p.skip_joined,
            hide_skip_after: p.hide_skip_after,
            show_songs: p.show_songs,
            song_pick: p.song_pick.number(),
            skip_by_chapters: p.skip_by_chapters,
            rewind_on_resume: p.rewind_on_resume,
            skip_small: p.skip_length,
            keep_speed: p.keep_speed,
            iphone_small_window: p.small_window,
            show_chapters: p.show_chapters,
            max_bitrate: p.max_mbit,
            iphone_max_bitrate_cellular: p.max_mbit_cellular,
            sub_mode: shown_number(p.subtitles_shown),
            audio_lang: Languages(p.audio_languages),
            sub_lang: Languages(p.subtitle_languages),
            remember_tracks: p.remember_tracks,
            iphone_sub_font: p.subtitle_font,
            sub_size: p.subtitle_size,
            sub_color: p.subtitle_color,
            sub_border_size: p.subtitle_border,
            sub_border_color: p.subtitle_border_color,
            sub_background: match p.subtitle_box {
                SubtitleBox::None => 0,
                SubtitleBox::Translucent => 1,
                SubtitleBox::Solid => 2,
            },
            sub_position: p.subtitle_position,
            sub_bold: p.subtitle_bold,
            sub_italic: p.subtitle_italic,
            sub_ass_override: match p.subtitles_with_style {
                StyledSubtitles::Keep => 0,
                StyledSubtitles::Resize => 1,
                StyledSubtitles::Replace => 2,
                StyledSubtitles::Strip => 3,
            },
            audio_channels: p.channels.number(),
            downmix_normalize: p.normalize_downmix,
            library_langs: p
                .library_languages
                .into_iter()
                .map(|(id, own)| {
                    let sub_mode = own.shown.map(shown_number);
                    (id, LibraryLangs { audio: own.audio.map(Languages), sub: own.subtitles.map(Languages), sub_mode })
                })
                .collect(),
            watched_percent: p.watched_percent,
            watched_at_credits: p.watched_at_credits,
            accent: look.accent,
            card_size: match look.card_size {
                CardSize::Small => 0,
                CardSize::Medium => 1,
                CardSize::Large => 2,
            },
            hide_spoilers: look.hide_spoilers,
            continue_click_plays: look.continue_plays,
            episode_click_opens: look.episode_opens,
            simkl_enabled: rules.simkl,
            anilist_enabled: rules.anilist,
            mal_enabled: rules.mal,
            anime_on: rules.anime,
            track_elsewhere: rules.elsewhere,
            ask_rating: rules.ask_rating,
            rating_scale: if rules.rates_out_of_hundred { 100 } else { 10 },
            simkl_rewatches: rules.simkl_rewatches,
            discover_rows: all.discover_rows,
            search_sections: all.search_sections,
            search_split: all.search_split,
            simkl_untracked: rules.simkl_untracked,
            anilist_untracked: rules.anilist_untracked,
            mal_untracked: rules.mal_untracked,
            show_hero: home.banner,
            home_rows: home.rows,
            seerr_in_library: seerr.in_library,
            seerr_in_search: seerr.in_search,
            request_seasons: seerr.seasons,
            request_next_season: seerr.next_season,
            request_next_season_before: seerr.next_season_before,
            iphone_download_not_on_cellular: d.not_on_cellular,
            download_quality: d.quality,
            download_limit: d.limit_gb,
            download_concurrency: d.at_once,
            download_subtitles: d.subtitle_files,
            prefer_downloads: d.plays_downloads,
            delete_watched: 0,
            delete_watched_days: 0,
            delete_watched_hours: 0,
            keep_watched: 0,
            delete_when_rated: d.delete_when_rated,
            stop_sync_on_delete: d.stop_auto_on_delete,
            auto_watching: d.auto_watching,
            auto_watching_simkl: d.auto_watching_simkl,
            auto_watching_mal: d.auto_watching_mal,
            auto_watching_per_show: d.watching_per_show,
            auto_watching_total: d.watching_total,
            auto_watching_next_season: d.watching_next_season,
            auto_newer: d.auto_newer,
            notify_episodes: news.episodes,
            notify_requests: news.requests,
            notify_downloads: news.downloads,
            say_sync: says.sync,
            say_lists: says.lists,
            say_requests: says.requests,
            say_downloads: says.downloads,
        };
        file.set_cleanup(d.after_watching.into());
        file
    }
}

impl Kuragari {
    /// All of `new`, or when that fails still all of `old`. `new_picks`:
    /// `None` leaves what was picked in the player.
    fn change_all(&self, old: &File, new: &File, new_picks: Option<Picks>) -> Result<()> {
        let picks = Picks::of(&self.inner.player_settings());
        self.apply(new).and_then(|()| new_picks.map_or(Ok(()), |p| self.pick(p))).inspect_err(|_| {
            if let Err(e) = self.apply(old).and_then(|()| self.pick(picks)) {
                log::warn!("putting the settings back: {e}");
            }
        })
    }

    fn pick(&self, picks: Picks) -> Result<()> {
        let Picks { speed_percent, audio_sync_ms } = picks;
        self.set_player_settings(PlayerSettings { speed_percent, audio_sync_ms, ..self.inner.player_settings() })
    }

    fn apply(&self, f: &File) -> Result<()> {
        let f = f.clone();
        let cleanup = f.cleanup();
        self.set_player_settings(PlayerSettings {
            autoplay_next: f.autoplay_next,
            countdown: f.up_next_countdown,
            countdown_only_while_playing: f.up_next_only_while_playing,
            skip_intro: SkipMode::from_number(f.skip_intro),
            skip_recap: SkipMode::from_number(f.skip_recap),
            skip_credits: SkipMode::from_number(f.skip_credits),
            skip_preview: SkipMode::from_number(f.skip_preview),
            skip_delay: f.skip_delay,
            skip_joined: f.skip_joined,
            hide_skip_after: f.hide_skip_after,
            show_songs: f.show_songs,
            song_pick: SongPick::from_number(f.song_pick),
            skip_by_chapters: f.skip_by_chapters,
            show_chapters: f.show_chapters,
            rewind_on_resume: f.rewind_on_resume,
            skip_length: f.skip_small,
            keep_speed: f.keep_speed,
            small_window: f.iphone_small_window,
            max_mbit: f.max_bitrate,
            max_mbit_cellular: f.iphone_max_bitrate_cellular,
            audio_languages: f.audio_lang.0,
            subtitle_languages: f.sub_lang.0,
            subtitles_shown: shown(f.sub_mode),
            library_languages: f
                .library_langs
                .into_iter()
                .map(|(id, own)| {
                    let shown = own.sub_mode.map(shown);
                    (id, LibraryLanguages { audio: own.audio.map(|l| l.0), subtitles: own.sub.map(|l| l.0), shown })
                })
                .collect(),
            remember_tracks: f.remember_tracks,
            watched_percent: f.watched_percent,
            watched_at_credits: f.watched_at_credits,
            subtitle_font: f.iphone_sub_font,
            subtitle_size: f.sub_size,
            subtitle_color: f.sub_color,
            subtitle_border: f.sub_border_size,
            subtitle_border_color: f.sub_border_color,
            subtitle_box: match f.sub_background {
                0 => SubtitleBox::None,
                1 => SubtitleBox::Translucent,
                _ => SubtitleBox::Solid,
            },
            subtitle_position: f.sub_position,
            subtitle_bold: f.sub_bold,
            subtitle_italic: f.sub_italic,
            subtitles_with_style: match f.sub_ass_override {
                0 => StyledSubtitles::Keep,
                1 => StyledSubtitles::Resize,
                2 => StyledSubtitles::Replace,
                _ => StyledSubtitles::Strip,
            },
            channels: SoundChannels::from_number(f.audio_channels),
            normalize_downmix: f.downmix_normalize,
            // Picked in the player, so they aren't in the file.
            speed_percent: self.player_settings().speed_percent,
            audio_sync_ms: self.player_settings().audio_sync_ms,
        })?;
        self.set_look_settings(LookSettings {
            accent: f.accent,
            card_size: match f.card_size {
                0 => CardSize::Small,
                1 => CardSize::Medium,
                _ => CardSize::Large,
            },
            hide_spoilers: f.hide_spoilers,
            continue_plays: f.continue_click_plays,
            episode_opens: f.episode_click_opens,
        })?;
        self.set_news_settings(NewsSettings { episodes: f.notify_episodes, requests: f.notify_requests, downloads: f.notify_downloads })?;
        self.set_message_settings(MessageSettings { sync: f.say_sync, lists: f.say_lists, requests: f.say_requests, downloads: f.say_downloads })?;
        self.inner.set_rules(|rules| {
            rules.simkl = f.simkl_enabled;
            rules.anilist = f.anilist_enabled;
            rules.mal = f.mal_enabled;
            rules.anime = f.anime_on;
            rules.elsewhere = f.track_elsewhere;
            rules.ask_rating = f.ask_rating;
            rules.rates_out_of_hundred = f.rating_scale == 100;
            rules.simkl_rewatches = f.simkl_rewatches;
            rules.simkl_untracked = f.simkl_untracked;
            rules.anilist_untracked = f.anilist_untracked;
            rules.mal_untracked = f.mal_untracked;
        })?;
        if !f.ask_rating {
            self.inner.drop_offer();
        }
        self.inner.check_rewatches();
        self.inner.arrange_discover(|a, _| *a = f.discover_rows)?;
        self.inner.arrange_search(|a| *a = f.search_sections)?;
        self.inner.split_search(f.search_split)?;
        self.inner.change_home(|c| *c = Choices { banner: f.show_hero, rows: f.home_rows })?;
        self.set_seerr_settings(SeerrSettings {
            in_search: f.seerr_in_search,
            in_library: f.seerr_in_library,
            seasons: f.request_seasons,
            next_season: f.request_next_season,
            next_season_before: f.request_next_season_before,
        })?;
        let downloads = DownloadSettings {
            not_on_cellular: f.iphone_download_not_on_cellular,
            quality: f.download_quality,
            limit_gb: f.download_limit,
            at_once: f.download_concurrency,
            after_watching: cleanup.into(),
            delete_when_rated: f.delete_when_rated,
            stop_auto_on_delete: f.stop_sync_on_delete,
            auto_watching: f.auto_watching,
            auto_watching_simkl: f.auto_watching_simkl,
            auto_watching_mal: f.auto_watching_mal,
            watching_per_show: f.auto_watching_per_show,
            watching_total: f.auto_watching_total,
            watching_next_season: f.auto_watching_next_season,
            auto_newer: f.auto_newer,
            plays_downloads: f.prefer_downloads,
            subtitle_files: f.download_subtitles,
        };
        // While they couldn't start, only a change to them fails.
        if self.inner.downloads.get().is_none() && downloads == self.download_settings() {
            return Ok(());
        }
        self.set_download_settings(downloads)
    }
}
