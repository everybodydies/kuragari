//! The search in the iPhone's Settings: every setting, with the page it is on.
//! Tests check the list against the pages in ios/Kuragari.

use kuragari_core::settings_search::{Words, find};

use crate::Kuragari;

/// A page of Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SettingsPage {
    /// The list of all pages.
    Start,
    Appearance,
    Home,
    /// Discover's part of it, on its own.
    Discover,
    /// The order of Search's sections, also a part of it.
    Search,
    Notifications,
    Playback,
    Languages,
    Downloads,
    AutoDownload,
    Tracking,
    Simkl,
    AniList,
    MyAnimeList,
    Jellyfin,
    Seerr,
    About,
}

impl SettingsPage {
    fn name(self) -> &'static str {
        match self {
            Self::Start => "Settings",
            Self::Appearance => "Appearance",
            Self::Home | Self::Discover | Self::Search => "Home and Discover",
            Self::Notifications => "Notifications",
            Self::Playback => "Playback",
            Self::Languages => "Languages and Subtitles",
            Self::Downloads => "Downloads",
            Self::AutoDownload => "Auto-download",
            Self::Tracking => "Tracking",
            Self::Simkl => "Simkl",
            Self::AniList => "AniList",
            Self::MyAnimeList => "MyAnimeList",
            Self::Jellyfin => "Jellyfin",
            Self::Seerr => "Seerr",
            Self::About => "Help and About",
        }
    }
}

/// When a setting is there.
#[derive(Clone, Copy, PartialEq)]
enum There {
    Always,
    /// While the next episode plays by itself.
    Autoplay,
    /// While it does after a countdown.
    Countdown,
    /// With a service connected.
    Tracking,
    /// With a service or Seerr connected.
    Sections,
    /// With both in Search.
    Split,
    /// With several connected, or while anime doesn't go to the only one.
    Anime,
    /// With anime on several.
    Several,
    Simkl,
    AniList,
    MyAnimeList,
    Seerr,
}

/// A setting that was found.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingHit {
    pub title: String,
    pub page: SettingsPage,
    /// "Languages and Subtitles"
    pub page_name: String,
}

use SettingsPage as P;
use There::Always;

/// (page, title as it is there, when it is there, extra words people may
/// search for, never shown).
const INDEX: &[(P, &str, There, &str)] = &[
    (P::Start, "Export Settings", Always, "backup save share move transfer file json"),
    (P::Start, "Import Settings", Always, "backup restore load move transfer file json"),
    (P::Start, "Reset All Settings", Always, "default defaults restore original start over"),
    (P::Start, "Sign Out", Always, "log out logout account server user jellyfin"),
    (P::Appearance, "Accent Colour", Always, "color theme"),
    (P::Appearance, "Card Size", Always, "poster cover big small"),
    (P::Appearance, "Hide Spoilers", Always, "blur episodes summary"),
    (P::Appearance, "Tap on Continue Watching", Always, "card next up click opens details page play resume"),
    (P::Appearance, "Tap on an Episode", Always, "click opens details description play"),
    (P::Home, "Banner", Always, "hero continue watching top"),
    (P::Home, "Rows on Home", Always, "hide show order reorder move next up recently added favourites favorites"),
    (P::Discover, "Rows on Discover", There::Tracking, "hide show order reorder move trending season"),
    (P::Search, "Search Results", There::Sections, "order reorder sections anilist simkl seerr library lists request"),
    (P::Search, "Separate AniList and Simkl", There::Split, "split merge together own section search results"),
    (P::Notifications, "New Episodes", Always, "notify alert push"),
    (P::Notifications, "Arrived Requests", Always, "notify alert push seerr available"),
    (P::Notifications, "Finished Downloads", Always, "notify alert push"),
    (P::Notifications, "Sync Messages", Always, "toast popup in-app notifications turn off hide synced watched simkl anilist"),
    (P::Notifications, "List and Rating Messages", Always, "toast popup in-app notifications turn off hide saved planning score fix match simkl anilist"),
    (P::Notifications, "Request Messages", Always, "toast popup in-app notifications turn off hide seerr approved declined"),
    (P::Notifications, "Download Messages", Always, "toast popup in-app notifications turn off hide auto-download deleted"),
    (P::Playback, "Play the Next Episode Automatically", Always, "autoplay automatic binge"),
    (P::Playback, "Countdown", There::Autoplay, "next episode up next seconds timer"),
    (P::Playback, "No Countdown After the End", There::Countdown, "next episode up next instant at once skip"),
    (P::Playback, "Intros", Always, "skip opening op automatic"),
    (P::Playback, "Recaps", Always, "skip previously automatic"),
    (P::Playback, "Credits", Always, "skip outro ending ed automatic"),
    (P::Playback, "Previews", Always, "skip next time automatic"),
    (P::Playback, "Wait Before Skipping", Always, "delay seconds automatic"),
    (P::Playback, "Skip Connected Parts Together", Always, "joined at once in one go automatic preview recap intro credits"),
    (P::Playback, "Hide Skip Button After", Always, "fade disappear seconds intro credits never"),
    (P::Playback, "Use Chapter Names", Always, "skip intro"),
    (P::Playback, "Show Songs While Playing", Always, "music opening op ending ed animethemes note name spotify youtube"),
    (P::Playback, "Picking a Song", Always, "music opening op ending ed spotify youtube copy name"),
    (P::Playback, "Count as Watched At", Always, "percent finished played scrobble"),
    (P::Playback, "Count as Watched When the Credits Start", Always, "finished played scrobble"),
    (P::Playback, "Skip Length", Always, "seconds seek jump forward back double tap lock screen 10 30"),
    (P::Playback, "Keep the Playback Speed", Always, "rate faster slower 2x"),
    (P::Playback, "Open Picture in Picture by Itself", Always, "pip small window float leave automatically background"),
    (P::Playback, "Audio Channels", Always, "downmix mix down stereo surround 5.1 7.1 headphones sound"),
    (P::Playback, "Normalise Volume When Downmixing", Always, "normalise normalize downmix stereo clipping loud sound"),
    (P::Playback, "Rewind When Resuming", Always, "go back continue seconds pause"),
    (P::Playback, "Show Chapters on the Timeline", Always, "marks"),
    (P::Playback, "On Wi-Fi", Always, "streaming quality bitrate mbit wlan transcode"),
    (P::Playback, "Over Cellular", Always, "streaming quality bitrate mbit mobile data 4g 5g lte transcode"),
    (P::Languages, "Audio", Always, "preferred language dub sound"),
    (P::Languages, "Subtitles", Always, "preferred language sub"),
    (P::Languages, "Show Subtitles", Always, "off always captions"),
    (P::Languages, "Remember What You Pick", Always, "track audio language per series show"),
    (P::Languages, "Languages per Library", Always, "anime audio dub sub"),
    (P::Languages, "Font", Always, "subtitle style text"),
    (P::Languages, "Size", Always, "subtitle style text bigger"),
    (P::Languages, "Colour", Always, "subtitle style text color"),
    (P::Languages, "Bold", Always, "subtitle style text"),
    (P::Languages, "Italic", Always, "subtitle style text slanted"),
    (P::Languages, "Outline", Always, "subtitle style border"),
    (P::Languages, "Outline Colour", Always, "subtitle style border color"),
    (P::Languages, "Background", Always, "subtitle style box"),
    (P::Languages, "Position", Always, "subtitle style higher bottom"),
    (P::Languages, "Styled Subtitles", Always, "ass ssa anime override remove styling plain"),
    (P::Downloads, "Don't Download Over Cellular", Always, "wifi wi-fi mobile data roaming 4g 5g lte"),
    (P::Downloads, "Quality", Always, "download original convert bitrate mbit"),
    (P::Downloads, "Downloads at the Same Time", Always, "parallel concurrent limit"),
    (P::Downloads, "Download Subtitle Files", Always, "srt ass external captions"),
    (P::Downloads, "Play the Downloaded Copy", Always, "stream instead prefer local offline file"),
    (P::Downloads, "Space Limit", Always, "storage size gb disk maximum"),
    (P::Downloads, "After Watching", Always, "delete watched cleanup keep days"),
    (P::Downloads, "Delete When Completed", Always, "cleanup rated finished series show"),
    (P::Downloads, "Clear Image Cache", Always, "saved pictures storage space posters free delete"),
    (P::Downloads, "Auto-download", Always, "automatic sync episodes continue with next season"),
    (P::AutoDownload, "Your AniList Watching List", Always, "automatic sync episodes continue with next season"),
    (P::AutoDownload, "Your MyAnimeList Watching List", Always, "mal automatic sync episodes continue with next season"),
    (P::AutoDownload, "Your Simkl Watching List", Always, "automatic sync episodes continue with next season"),
    (P::AutoDownload, "Episodes of Each Series", Always, "show next number anilist myanimelist simkl watching list"),
    (P::AutoDownload, "Stop Auto-download When Deleting a Series", Always, "show sync remove"),
    (P::AutoDownload, "Auto-download Newer Files", Always, "automatic replaced again quality update"),
    (P::Tracking, "Simkl", Always, "connect sign in account tracking scrobble"),
    (P::Tracking, "AniList", Always, "connect sign in account tracking scrobble anime"),
    (P::Tracking, "MyAnimeList", Always, "mal connect sign in account tracking scrobble anime"),
    (P::Tracking, "Anime", There::Anime, "both separately only my list anilist simkl myanimelist"),
    (P::Tracking, "Change Them Together", There::Several, "anime both separately edit one anilist simkl myanimelist"),
    (P::Tracking, "Libraries", There::Tracking, "library exclude ignore track update"),
    (P::Tracking, "Sync What You Watched Elsewhere", There::Tracking, "mark watched jellyfin tv scrobble"),
    (P::Tracking, "Ask for a Rating When You Finish", There::Tracking, "rate score prompt"),
    (P::Tracking, "Rate on a Scale Of", There::Tracking, "rating score 10 100 points"),
    (P::Simkl, "Update Automatically", There::Simkl, "scrobble tracking pause stop"),
    (P::Simkl, "Keep Rewatches on Simkl", There::Simkl, "again repeat vip pro"),
    (P::AniList, "Update Automatically", There::AniList, "scrobble tracking pause stop"),
    (P::MyAnimeList, "Update Automatically", There::MyAnimeList, "mal scrobble tracking pause stop"),
    (P::Jellyfin, "Jellyfin", Always, "server address account certificate trusted trust stop trusting fingerprint https ssl tls security"),
    (P::Seerr, "Seerr", Always, "connect jellyseerr overseerr request server api key"),
    (P::Seerr, "In Search", There::Seerr, "request results show hide"),
    (P::Seerr, "Missing Seasons on a Series' Page", There::Seerr, "request show hide"),
    (P::Seerr, "Seasons Ticked at First", There::Seerr, "request select default"),
    (P::Seerr, "Request the Next Season", There::Seerr, "automatic ask while watching off"),
    (P::Seerr, "When to Ask", There::Seerr, "next season request episodes before the last"),
    (P::About, "Version", Always, "about update number"),
    (P::About, "Report a Problem", Always, "bug issue help feedback github"),
    (P::About, "Share Log", Always, "logs crash error diagnostics debug send bug report"),
    (P::About, "Licences", Always, "license open source credits"),
];

#[uniffi::export]
impl Kuragari {
    /// The settings that hold every word of `query`, those with it in their
    /// name first.
    pub fn find_settings(&self, query: String) -> Vec<SettingHit> {
        let tracking = self.tracking();
        let (simkl, anilist, mal) = (tracking.simkl.connected, tracking.anilist.connected, tracking.mal.connected);
        let seerr = self.seerr().connected;
        let connected = [(simkl, tracking.anime.simkl), (anilist, tracking.anime.ani_list), (mal, tracking.anime.my_anime_list)];
        let with_anime = connected.iter().filter(|(there, anime)| *there && *anime).count();
        let there = |when| match when {
            There::Always => true,
            There::Autoplay => self.player_settings().autoplay_next,
            There::Countdown => {
                let settings = self.player_settings();
                settings.autoplay_next && settings.countdown > 0
            }
            There::Anime => {
                let there = connected.iter().filter(|c| c.0).count();
                there > 1 || there > with_anime
            }
            There::Several => with_anime > 1,
            There::Tracking => simkl || anilist || mal,
            There::Sections => self.search_settings().sections.len() > 1,
            There::Split => self.search_settings().split.is_some(),
            There::Simkl => simkl,
            There::AniList => anilist,
            There::MyAnimeList => mal,
            There::Seerr => seerr,
        };
        matching(&query, there)
    }
}

fn matching(query: &str, there: impl Fn(There) -> bool) -> Vec<SettingHit> {
    let all = INDEX.iter().filter(|s| there(s.2)).map(|s| (s, Words { title: s.1, description: "", place: s.0.name(), extra: s.3 }));
    find(query, all).into_iter().map(|&(page, title, ..)| SettingHit { title: title.into(), page, page_name: page.name().into() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Swift files of a page, without the pages that open from it.
    fn source(page: P) -> &'static [&'static str] {
        macro_rules! swift {
            ($($file:literal),+) => { &[$(include_str!(concat!("../../../ios/Kuragari/", $file))),+] };
        }
        match page {
            P::Start => swift!("Settings/SettingsView.swift", "Settings/BackupSection.swift"),
            P::Appearance => swift!("Settings/AppearanceView.swift"),
            P::Home => swift!("Settings/HomeSettingsView.swift"),
            P::Search => swift!("Settings/SearchSettingsView.swift"),
            P::Discover => swift!("Settings/DiscoverSettingsView.swift"),
            P::Notifications => swift!("Settings/NotificationsView.swift"),
            P::Playback => swift!("Settings/PlayerSettingsView.swift"),
            P::Languages => swift!("Settings/LanguageSettingsView.swift"),
            P::Downloads => swift!("Downloads/DownloadSettingsView.swift", "Downloads/ShowDownloads.swift"),
            P::AutoDownload => swift!("Downloads/ShowDownloads.swift"),
            P::Tracking => swift!("Settings/SettingsView.swift", "Settings/MyListSettings.swift", "Settings/TrackingSettings.swift"),
            P::Simkl | P::AniList | P::MyAnimeList => swift!("Settings/ServiceView.swift"),
            P::Jellyfin => swift!("Settings/JellyfinView.swift", "Shared/TrustSheet.swift"),
            P::Seerr => swift!("Settings/SeerrView.swift"),
            P::About => swift!("Settings/AboutView.swift"),
        }
    }

    const PAGES: [P; 17] = [
        P::Start, P::Appearance, P::Home, P::Discover, P::Search, P::Notifications, P::Playback, P::Languages, P::Downloads, P::AutoDownload,
        P::Tracking, P::Simkl, P::AniList, P::MyAnimeList, P::Jellyfin, P::Seerr, P::About,
    ];

    #[test]
    fn every_setting_is_on_its_page() {
        for (page, title, ..) in INDEX {
            // The services' names come from Swift's own list of them.
            let service = *page == P::Tracking && ["Simkl", "AniList", "MyAnimeList"].contains(title);
            let there = source(*page).iter().any(|s| s.contains(&format!("\"{title}\"")));
            assert!(service || there, "{title} isn't on {}", page.name());
        }
    }

    #[test]
    fn a_found_setting_can_be_scrolled_to() {
        // At the top of their page, or the page itself.
        const AT_THE_TOP: [&str; 10] = ["Accent Colour", "Rows on Home", "Rows on Discover", "Search Results", "Simkl", "AniList", "MyAnimeList", "Jellyfin", "Seerr", "Version"];
        for (page, title, ..) in INDEX {
            let marked = source(*page).iter().any(|s| {
                [format!(".id(\"{title}\")"), format!("name: \"{title}\"")].iter().any(|m| s.contains(m))
                    || ["link", "skip", "quality", "toggle", "languages"].iter().any(|f| s.contains(&format!(" {f}(\"{title}\"")))
            });
            assert!(marked || AT_THE_TOP.contains(title), "{title} on {} has no id to scroll to", page.name());
        }
    }

    #[test]
    fn every_setting_can_be_found() {
        // They only show with another one that can be found.
        const LEFT_OUT: [&str; 2] = ["Episodes in Total", "Continue with Next Season"];
        // Of the sheet about one show, in the same file as auto-download.
        const OF_A_SHOW: [&str; 3] = ["Auto-download", "Quality", "After Watching"];
        for page in PAGES {
            for control in ["Toggle(\"", "name: \"", " skip(\"", " quality(\"", " toggle(\"", " languages(\"", "Picker(\""] {
                for found in source(page).iter().flat_map(|s| s.split(control).skip(1)) {
                    let title = found.split('"').next().unwrap_or_default();
                    let known = INDEX.iter().any(|(p, t, ..)| *t == title && (*p == page || matches!(page, P::AniList | P::MyAnimeList)));
                    let elsewhere = LEFT_OUT.contains(&title) || (matches!(page, P::AutoDownload | P::Downloads) && OF_A_SHOW.contains(&title));
                    let other = page == P::Downloads && INDEX.iter().any(|(p, t, ..)| *t == title && *p == P::AutoDownload);
                    assert!(known || elsewhere || other, "{title} on {} can't be found", page.name());
                }
            }
        }
    }

    #[test]
    fn finds_what_is_there() {
        let titles = |query, all: bool| matching(query, |t| all || t == Always).into_iter().map(|h| (h.title, h.page)).collect::<Vec<_>>();
        assert_eq!(titles("double tap", true), [("Skip Length".to_owned(), P::Playback)]);
        assert_eq!(titles("subtitle size", true), [("Size".to_owned(), P::Languages)]);
        // Only shows with a watching list on: the page, and the switch of each.
        assert_eq!(titles("continue with next season", true).len(), 4);
        assert_eq!(titles("rewatches", true).len(), 1);
        assert!(titles("rewatches", false).is_empty());
    }
}
