//! Settings search: an index of every setting (title, description and the
//! section it lives in), and the matching behind the search field at the
//! top of Settings. The titles are the row ids: the row (or group, or
//! service card) with that title in that section lights up after a jump.
//! Tests check that every title is on its section's page in
//! ui/settings*.slint, and that every setting there is listed here.

use kuragari_core::settings_search::{Words, find};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, SettingHit, SettingsSearch};

/// The sections by number, as `SettingsSections` in ui/settings-widgets.slint
/// names them.
pub mod section {
    pub const GENERAL: usize = 0;
    pub const PLAYBACK: usize = 1;
    pub const CONTROLS: usize = 2;
    pub const LANGUAGES: usize = 3;
    pub const SUBTITLE_STYLE: usize = 4;
    pub const AUDIO_VIDEO: usize = 5;
    pub const APPEARANCE: usize = 6;
    pub const HOME: usize = 7;
    pub const DOWNLOADS: usize = 8;
    pub const AUTO_DOWNLOAD: usize = 9;
    pub const TRACKING: usize = 10;
    pub const REQUESTS: usize = 11;
    pub const ADVANCED: usize = 12;
}

/// Section names, in the order of Settings' section list.
pub const SECTIONS: [&str; 13] = [
    "General",
    "Playback",
    "Player controls",
    "Languages and subtitles",
    "Subtitle style",
    "Audio and video",
    "Appearance",
    "Home and Discover",
    "Downloads",
    "Auto-download",
    "Tracking",
    "Seerr",
    "Advanced",
];

/// (section, title, description, extra words people may search for).
/// Descriptions follow the rows' own text (the default state where it
/// changes); the extra words are never shown. They also hold the name of the
/// section a setting was in before, for those who look for it there, and
/// "show" for what the app calls a series.
const INDEX: &[(usize, &str, &str, &str)] = &[
    // General
    (section::GENERAL, "Jellyfin", "Your server and user. Sign out here.", "server account sign out trust certificate https self-signed"),
    (section::GENERAL, "Notifications", "What your system tells you about while Kuragari is open.", "notify alert desktop"),
    (section::GENERAL, "New episodes", "When your server gets an episode of a series you've started watching.", "notify alert desktop show shows"),
    (section::GENERAL, "Arrived requests", "When something you requested on Seerr is on your server.", "notify alert desktop seerr available"),
    (section::GENERAL, "Finished downloads", "While you aren't using Kuragari: once per movie, and once per series when no more of its episodes are waiting.", "notify alert desktop show shows"),
    (section::GENERAL, "New versions", "When a new Kuragari is out. Asks GitHub once a day.", "notify update upgrade release latest check now search look"),
    (section::GENERAL, "Messages in the app", "Short messages at the bottom when something went as it should.", "toast popup in-app notifications turn off hide"),
    (section::GENERAL, "Sync messages", "When what you watched reaches Jellyfin or a tracking service. Also the line on the Up next card.", "toast popup in-app notifications turn off hide synced watched jellyfin simkl anilist"),
    (section::GENERAL, "List and rating messages", "When you change your lists, a rating or a match.", "toast popup in-app notifications turn off hide saved planning score fix match simkl anilist"),
    (section::GENERAL, "Request messages", "When you approve, decline or delete a Seerr request.", "toast popup in-app notifications turn off hide seerr approved declined"),
    (section::GENERAL, "Download messages", "When downloads start, or are deleted after watching.", "toast popup in-app notifications turn off hide auto-download deleted"),
    (section::GENERAL, "Keyboard shortcuts", "Every key in Kuragari, for the screen you're on first.", "keys hotkeys keybindings"),
    (section::GENERAL, "Help and about", "Version, licence and keyboard shortcuts.", "about version update github licence license"),
    (section::GENERAL, "Data folder", "Where Kuragari keeps its settings and lists.", "path directory location database config"),
    (section::GENERAL, "Credits", "What Kuragari is made with, and where its data comes from.", "attribution slint tmdb simkl anilist mpv thanks"),
    // Playback
    (section::PLAYBACK, "Play the next episode automatically", "", "autoplay auto play next episode binge"),
    (section::PLAYBACK, "Up next countdown", "How long Up next shows before the next episode starts.", "autoplay timer"),
    (section::PLAYBACK, "No countdown after the end", "Up next counts down only while the episode still plays.", "autoplay next episode instant at once skip"),
    (section::PLAYBACK, "Skipping", "Intros, recaps, credits and previews. A series can have its own choice, on its page.", "segments markers plugin automatic button show shows"),
    (section::PLAYBACK, "Skip intros", "Off, with a button, or automatically.", "intro opening op segments automatic"),
    (section::PLAYBACK, "Skip recaps", "The look back at earlier episodes.", "recap previously on segments automatic"),
    (section::PLAYBACK, "Skip credits", "Skipping the credits of an episode goes to the next one.", "credits ending ed outro segments automatic"),
    (section::PLAYBACK, "Skip previews", "The look ahead at the next episode.", "preview next time teaser segments automatic"),
    (section::PLAYBACK, "Wait before skipping", "For automatic skips, here or on a series' page. The skip button shows the countdown.", "delay countdown seconds automatic intro credits show shows"),
    (section::PLAYBACK, "Skip connected parts together", "One countdown and one jump when automatic parts follow straight on each other.", "joined at once in one go automatic preview recap intro credits"),
    (section::PLAYBACK, "Hide skip button after", "If you don't press it. It comes back with the controls, and Enter still skips.", "fade disappear seconds intro credits never"),
    (section::PLAYBACK, "Show songs while playing", "A note in the player when Kuragari knows the anime's opening or ending.", "music song opening op ending ed animethemes note name spotify youtube"),
    (section::PLAYBACK, "Picking a song", "Finds it on Spotify or YouTube, or copies its name.", "music song opening ending search open clicking copy"),
    (section::PLAYBACK, "Use chapter names when the server has no marks", "Finds these parts by chapters named Opening, Ending and so on. Server marks need Jellyfin 10.10 or newer and a plugin.", "chapters segments markers plugin intro opening op ending ed credits recap preview"),
    (section::PLAYBACK, "Count as watched at", "How much of an episode or movie you need to see before it counts as watched: on Jellyfin and the tracking services, and for Delete after watching.", "played threshold percent scrobble"),
    (section::PLAYBACK, "Count as watched when the credits start", "Where your server or a chapter name marks the credits. Everything else counts at 90 %.", "played ending outro segments markers scrobble"),
    (section::PLAYBACK, "Streaming quality", "Lower limits make the server convert videos that are above them. Useful away from home.", "bitrate transcode transcoding bandwidth"),
    (section::PLAYBACK, "Playback buffer", "A larger buffer rides out slow networks but uses more memory.", "cache stutter"),
    // Player controls
    (section::CONTROLS, "Short skip", "Arrow keys and the skip buttons.", "seek jump seconds"),
    (section::CONTROLS, "Long skip", "Shift + arrow keys, and J and L.", "seek jump seconds"),
    (section::CONTROLS, "Rewind when resuming", "Go back a little when you continue a video or play on after a pause.", "resume continue pause unpause"),
    (section::CONTROLS, "Show chapters on the timeline", "Marks where chapters start. Hover the timeline to see the chapter name.", "chapters timeline"),
    (section::CONTROLS, "Click the video to play or pause", "Double-click always toggles fullscreen.", "mouse"),
    (section::CONTROLS, "Maximum volume", "", "loud boost"),
    (section::CONTROLS, "Keep the playback speed", "Off: every video starts at normal speed.", "speed rate"),
    (section::CONTROLS, "Play in fullscreen", "Switch to fullscreen when a video starts.", "full screen"),
    (section::CONTROLS, "Leave fullscreen when the player closes", "", "full screen exit"),
    // Languages and subtitles
    (section::LANGUAGES, "Preferred audio languages", "The order audio languages are picked in.", "dub language"),
    (section::LANGUAGES, "Preferred subtitle languages", "The order subtitle languages are picked in.", "subtitle language"),
    (section::LANGUAGES, "Show subtitles", "Always, only for other languages, or off.", "subs captions"),
    (section::LANGUAGES, "Remember track choices per series or movie", "Audio and subtitle tracks you pick are chosen again when you come back and for the next episodes.", "show shows"),
    (section::LANGUAGES, "Languages per library", "Audio and subtitle languages for one library, like Japanese audio for anime.", "dub anime movies"),
    // Subtitle style
    (section::SUBTITLE_STYLE, "Font", "Leave empty for the default.", "subtitle typeface"),
    (section::SUBTITLE_STYLE, "Size", "", "subtitle font size"),
    (section::SUBTITLE_STYLE, "Text colour", "", "subtitle color"),
    (section::SUBTITLE_STYLE, "Bold", "", "subtitle weight"),
    (section::SUBTITLE_STYLE, "Italic", "", "subtitle"),
    (section::SUBTITLE_STYLE, "Outline", "", "subtitle border"),
    (section::SUBTITLE_STYLE, "Outline colour", "", "subtitle border color"),
    (section::SUBTITLE_STYLE, "Background", "A box behind the text. Needs mpv 0.38 or newer.", "subtitle box"),
    (section::SUBTITLE_STYLE, "Position", "", "subtitle placement height"),
    (section::SUBTITLE_STYLE, "Use the black bars", "Lets subtitles sit below a widescreen picture instead of over it.", "letterbox"),
    (section::SUBTITLE_STYLE, "Styled subtitles", "Subtitles in .ass files, common for anime, bring their own fonts and placement.", "ass ssa override"),
    // Audio and video
    (section::AUDIO_VIDEO, "Audio output", "Where sound plays. Also in the player, under Playback settings.", "device speakers headphones hdmi sound card"),
    (section::AUDIO_VIDEO, "Audio channels", "Stereo mixes surround down for headphones or TV speakers. Up to 5.1 folds 7.1 into 5.1.", "downmix surround"),
    (section::AUDIO_VIDEO, "Normalise volume when downmixing", "Keeps surround audio from clipping when it plays on stereo speakers.", "normalize"),
    (section::AUDIO_VIDEO, "Even out loudness", "Makes quiet dialogue and loud scenes closer in volume.", "compressor night mode"),
    (section::AUDIO_VIDEO, "Audio passthrough", "Sends Dolby and DTS audio untouched to a receiver over HDMI or S/PDIF.", "spdif bitstream"),
    (section::AUDIO_VIDEO, "Hardware decoding", "Uses the graphics card to decode video. Turn off if you see glitches.", "hwdec gpu"),
    (section::AUDIO_VIDEO, "Deinterlacing", "For old TV recordings with comb-like lines.", "interlaced"),
    (section::AUDIO_VIDEO, "Ambient light", "Fills the black bars around the picture with its colours. Also in the player, under Playback settings.", "glow ambilight letterbox bars"),
    // Appearance
    (section::APPEARANCE, "Accent colour", "The colour of buttons, links and highlights.", "color theme"),
    (section::APPEARANCE, "Black background", "Pure black, for OLED screens.", "dark theme"),
    (section::APPEARANCE, "Card size", "How big posters are on Home and in the library. Smaller fits more on a row.", "poster"),
    (section::APPEARANCE, "Reduce motion", "Keeps short fades; turns off slides, zooms and pulses.", "animation accessibility"),
    (section::APPEARANCE, "Show watched checkmarks", "", "played"),
    (section::APPEARANCE, "Show unwatched episode counts", "", "badge"),
    (section::APPEARANCE, "Hide spoilers", "Blurs the picture and hides the title and summary of episodes you haven't started.", "blur"),
    (section::APPEARANCE, "Clicking an episode", "Episode cards on a series page.", "open details playback"),
    (section::APPEARANCE, "Clicking a Continue Watching card", "", "resume play open details home"),
    // Home and Discover
    (section::HOME, "Show the banner on Home", "The rotating Continue Watching header.", "hero"),
    (section::HOME, "Rows on Home", "Which rows Home shows, and their order.", "hide show reorder order move arrange sort seerr discover trending popular coming soon continue watching next up recently added airing favourites favorites"),
    (section::HOME, "Rows on Discover", "Which rows Discover shows, and their order.", "tracking simkl anilist my list categories category hide show disable reorder order move arrange sort trending movies shows anime season for you coming soon next top rated"),
    (section::HOME, "Search results", "What Search shows first.", "order reorder move arrange sort sections library lists request seerr anilist simkl"),
    (section::HOME, "Separate AniList and Simkl", "Each has a section of its own in Search, or they share one.", "split merge together own section search results"),
    // Downloads
    (section::DOWNLOADS, "Download folder", "Where downloads are stored.", "path directory location"),
    (section::DOWNLOADS, "Quality", "Original files, or converted to a smaller size. A series can have its own.", "download transcode"),
    (section::DOWNLOADS, "Downloads at the same time", "", "parallel concurrent"),
    (section::DOWNLOADS, "Download subtitle files", "Subtitles stored next to the video on the server. Subtitles inside the video always come along.", ""),
    (section::DOWNLOADS, "Don't download over cellular", "Downloads wait on mobile data, a phone's hotspot or a metered network, then carry on.", "wifi wi-fi tethering roaming lte 4g 5g"),
    (section::DOWNLOADS, "Storage", "Manage single downloads on the Downloads page.", "disk space"),
    (section::DOWNLOADS, "Space limit", "New downloads wait when there's no room left. Nothing is deleted to make space.", "maximum total size storage disk gb"),
    (section::DOWNLOADS, "Play the downloaded copy", "Also when the server can be reached: starts faster and uses no bandwidth. Off: stream, and use the download only when offline.", "offline"),
    (section::DOWNLOADS, "After watching", "What happens to a download once it's watched.", "delete cleanup"),
    (section::DOWNLOADS, "Delete after", "How long a watched download stays, with “Delete after a set time”.", "days cleanup watched"),
    (section::DOWNLOADS, "Watched downloads to keep", "How many of each series stay, with “Keep the last few”.", "cleanup number last show shows"),
    (section::DOWNLOADS, "Delete when completed", "Asks when you finish a series or season. With a tracking service connected, rating it deletes its downloads.", "cleanup rated finished show shows"),
    // Auto-download
    (section::AUTO_DOWNLOAD, "Auto-download your AniList Watching list", "Every series you're watching on AniList. You choose how many episodes.", "anilist sync automatic cap limit show shows"),
    (section::AUTO_DOWNLOAD, "Auto-download your MyAnimeList Watching list", "Every series you're watching on MyAnimeList. You choose how many episodes.", "mal sync automatic cap limit show shows"),
    (section::AUTO_DOWNLOAD, "Auto-download your Simkl Watching list", "Every TV series and anime you're watching on Simkl. You choose how many episodes.", "simkl sync automatic cap limit show shows"),
    (section::AUTO_DOWNLOAD, "Episodes of each series", "How many of the next ones auto-download for each series.", "anilist simkl sync next number show shows"),
    (section::AUTO_DOWNLOAD, "Episodes in total", "The most unwatched episodes the Watching list auto-downloads, all series together.", "anilist simkl sync cap limit maximum show shows"),
    (section::AUTO_DOWNLOAD, "Continue with next season", "When a season on your Watching list runs out, the first episodes of the next one download too.", "anilist simkl sync sequel following"),
    (section::AUTO_DOWNLOAD, "Stop auto-download when deleting a series", "Deleting a whole series from Downloads turns off its auto-download too. Off: its next episodes download again.", "sync remove series show shows"),
    (section::AUTO_DOWNLOAD, "Auto-download newer files", "When a file is replaced on your server, downloads the new one once it hasn't changed for 5 minutes, unless you've finished watching it. Your place is kept. The old copy is deleted once the new one is there, so you can keep watching offline.", "replace update upgrade new version again"),
    (section::AUTO_DOWNLOAD, "Series", "The series that keep their next unwatched episodes downloaded as you watch.", "sync auto-downloaded shows"),
    // Tracking
    (section::TRACKING, "Simkl", "Marks episodes and movies as watched on Simkl when you finish them.", "tracking scrobble client id api app"),
    (section::TRACKING, "AniList", "Updates your anime list when you finish an episode.", "tracking anime client id api redirect url token"),
    (section::TRACKING, "MyAnimeList", "Updates your anime list when you finish an episode.", "mal tracking anime client id api redirect url"),
    (section::TRACKING, "Anime", "Which services have your anime, when several are connected.", "both together separately only simkl and anilist myanimelist mal sync split my list tracking"),
    (section::TRACKING, "Change them together", "Editing an anime's entry changes it on every service.", "both separately apart anilist myanimelist mal simkl sync my list tracking"),
    (section::TRACKING, "Sync what you watched elsewhere", "Episodes and movies you mark as watched, or watch in another Jellyfin app, also go to the services you connected.", "simkl anilist myanimelist mal tracking mark watched count scrobble tv phone"),
    (section::TRACKING, "Keep rewatches on Simkl", "What you start again with Rewatch gets its own dates and progress there. Needs Simkl PRO or VIP.", "rewatch again repeat vip pro tracking"),
    (section::TRACKING, "Ask for a rating when you finish", "After a movie or the last episode of a season, if you haven't rated it yet.", "rate score prompt tracking"),
    (section::TRACKING, "Rate on a scale of", "One score goes to every service: AniList keeps it exactly, the others get it rounded to 1 to 10.", "ratings score 100 tracking"),
    (section::TRACKING, "What gets updated", "Choose which libraries update which service.", "libraries to track exclude ignore separate tracking"),
    (section::TRACKING, "Update automatically", "Off keeps you signed in but sends nothing you watch. Ratings are still sent.", "simkl anilist myanimelist mal scrobble tracking pause stop"),
    // Seerr
    (section::REQUESTS, "Seerr", "Request movies and series that aren't on your server yet.", "jellyseerr overseerr requests show shows"),
    (section::REQUESTS, "Show missing titles in the library", "Movies missing from a collection and seasons missing from a series, on their pages.", "seerr request hide collection requests show shows"),
    (section::REQUESTS, "Show Seerr results in search", "Titles you can request, below the ones in your library.", "request hide requests"),
    (section::REQUESTS, "Seasons ticked at first", "When you request a series. You can change them before it goes to Seerr.", "seerr season picker default select requests show shows"),
    (section::REQUESTS, "Ask for the quality of movies", "Before each movie request.", "seerr request profile radarr 4k 1080p requests"),
    (section::REQUESTS, "Request the next season", "Near the end of a season, if it isn't on your server yet.", "seerr automatic ask while watching requests"),
    (section::REQUESTS, "When to ask", "How many episodes are left then. In a short season, after the first episode.", "seerr next season episodes before last requests"),
    // Advanced
    (section::ADVANCED, "mpv options", "One option=value per line, applied over the other settings.", "config custom"),
    (section::ADVANCED, "Export settings", "Saves every setting, in all sections, to a file. Sign-ins, the download folder and the audio output aren't in it.", "backup back up save share move transfer computer json"),
    (section::ADVANCED, "Import settings", "Replaces your settings with the ones in an exported file. Sign-ins, the download folder and the audio output stay.", "backup restore load move transfer computer json"),
    (section::ADVANCED, "Clear image cache", "Posters and backdrops download again as you browse.", ""),
    (section::ADVANCED, "Reset all settings", "Puts every setting back to its default. Sign-ins and the audio output stay.", "defaults"),
    (section::ADVANCED, "Debug logging", "More detail in the log, for finding out what causes a problem.", "verbose"),
    (section::ADVANCED, "Log", "What went wrong, crashes too, to send with a bug report. It names titles and your server, but no sign-ins.", "crash report bug file"),
];

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub section: usize,
    pub title: &'static str,
    pub description: &'static str,
}

/// Every setting whose title, description, section name or extra words hold
/// each word of the query (case ignored). Title matches come first, then
/// in the order of the screen.
pub fn search(query: &str) -> Vec<Hit> {
    let words = |s: &(usize, &'static str, &'static str, &'static str)| Words { title: s.1, description: s.2, place: SECTIONS[s.0], extra: s.3 };
    find(query, INDEX.iter().map(|s| (s, words(s))))
        .into_iter()
        .map(|&(section, title, description, _)| Hit { section, title, description })
        .collect()
}

/// Answers the search field (SettingsSearch.find).
pub fn wire(w: &AppWindow) {
    w.global::<SettingsSearch>().on_find(|q| {
        let rows: Vec<SettingHit> = search(&q)
            .into_iter()
            .map(|h| SettingHit {
                title: SharedString::from(h.title),
                description: SharedString::from(h.description),
                section: h.section as i32,
                section_name: SharedString::from(SECTIONS[h.section]),
            })
            .collect();
        ModelRc::new(VecModel::from(rows))
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const SCREEN: &str = include_str!("../ui/settings.slint");
    const WIDGETS: &str = include_str!("../ui/settings-widgets.slint");
    const PAGES: [&str; 7] = [
        include_str!("../ui/settings-accounts.slint"),
        include_str!("../ui/settings-appearance.slint"),
        include_str!("../ui/settings-downloads.slint"),
        include_str!("../ui/settings-general.slint"),
        include_str!("../ui/settings-playback.slint"),
        include_str!("../ui/settings-search-results.slint"),
        include_str!("../ui/settings-subtitles.slint"),
    ];

    /// Every component in the settings files, by name.
    fn components() -> HashMap<&'static str, &'static str> {
        PAGES
            .iter()
            .flat_map(|src| src.split("component ").skip(1))
            .map(|c| c.split_once(|c: char| c.is_whitespace()).unwrap())
            .collect()
    }

    /// What a page's code says, with the settings components it uses.
    fn page_source(name: &str, all: &HashMap<&'static str, &'static str>) -> String {
        let body = all.get(name).unwrap_or_else(|| panic!("no component {name}"));
        let used = all.keys().filter(|c| **c != name && body.contains(&format!("{c} {{")));
        used.fold(body.to_string(), |src, c| src + &page_source(c, all))
    }

    /// Each section's code, by the page Settings shows for it.
    fn sections() -> Vec<String> {
        let all = components();
        let constants = WIDGETS.split_once("global SettingsSections").unwrap().1;
        let shown: HashMap<&str, &str> = SCREEN
            .lines()
            .filter_map(|l| l.trim().strip_prefix("if root.drawn == SettingsSections.")?.split_once(": "))
            .map(|(id, page)| (id, page.split_whitespace().next().unwrap()))
            .collect();
        (0..SECTIONS.len())
            .map(|i| {
                let id = constants.split("out property <int> ").skip(1).find_map(|c| {
                    let (id, rest) = c.split_once(": ")?;
                    (rest.split(';').next()? == i.to_string()).then_some(id)
                });
                page_source(shown[id.unwrap_or_else(|| panic!("section {i} has no name"))], &all)
            })
            .collect()
    }

    /// The titles rows, groups and cards have in `src`.
    fn titles(src: &str) -> impl Iterator<Item = &str> {
        src.lines().filter_map(|l| {
            let l = l.trim();
            let title = l.strip_prefix("title: \"").or_else(|| l.strip_prefix("name: \""))?;
            title.strip_suffix("\";").filter(|t| !t.contains('"'))
        })
    }

    #[test]
    fn every_setting_is_in_its_section() {
        let sections = sections();
        for &(section, title, _, _) in INDEX {
            let found = titles(&sections[section]).any(|t| t == title) || (title == "Jellyfin" && section == section::GENERAL);
            assert!(found, "{title} is in the settings index under {}, but not on that page", SECTIONS[section]);
        }
    }

    #[test]
    fn every_setting_can_be_found() {
        // Parts of a row that opens, the names over groups whose settings are
        // all found by their own titles, and steps of connecting.
        const LEFT_OUT: [&str; 30] = [
            "Audio",
            "Backup",
            "Cards and episodes",
            "Clicking",
            "Create an API client on AniList",
            "Create an app on MyAnimeList",
            "Create an app on Simkl",
            "Downloading",
            "Fullscreen",
            "General languages",
            "Language codes",
            "Look",
            "Maintenance",
            "Mouse, volume and speed",
            "Moving through a video",
            "Next episode",
            "Outline and background",
            "Paste its client ID",
            "Placement and styled subtitles",
            "Streaming",
            "Subtitles",
            "Text",
            "Updates and ratings",
            "Video",
            "Watched",
            "Watched downloads",
            "What to keep downloaded",
            "When to show them",
            "When you request",
            "While you watch",
        ];
        // Rows that say what is missing, and who is thanked.
        const NOT_SETTINGS: [&str; 10] =
            ["Airing this week", "No rows yet", "Trending, Popular and Coming Soon", "Slint", "TMDB", "mpv", "AniList and more", "Simkl", "FillerLists", "Where Seerr shows up"];
        for (i, src) in sections().iter().enumerate() {
            for title in titles(src).filter(|t| !LEFT_OUT.contains(t) && !NOT_SETTINGS.contains(t)) {
                assert!(
                    INDEX.iter().any(|&(section, t, _, _)| section == i && t == title),
                    "{title} ({}) can't be found with the settings search",
                    SECTIONS[i]
                );
            }
        }
    }

    #[test]
    fn sections_match_the_screen() {
        let names: Vec<_> = WIDGETS.lines().filter_map(|l| l.trim().strip_prefix("{ name: \"")?.split_once("\", icon")).map(|(n, _)| n).collect();
        assert_eq!(names, SECTIONS, "SECTIONS differs from SettingsSections.all");
        for (id, i) in [
            ("general", section::GENERAL),
            ("downloads", section::DOWNLOADS),
            ("tracking", section::TRACKING),
            ("requests", section::REQUESTS),
            ("advanced", section::ADVANCED),
        ] {
            assert!(WIDGETS.contains(&format!("out property <int> {id}: {i};")), "{id} is not {i}");
        }
    }

    #[test]
    fn finds_by_title_description_and_extra_words() {
        assert_eq!(search("subtitle")[0].title, "Preferred subtitle languages");
        let t: Vec<_> = search("hwdec").into_iter().map(|h| h.title).collect();
        assert_eq!(t, ["Hardware decoding"]);
        let t: Vec<_> = search("OLED").into_iter().map(|h| h.title).collect();
        assert_eq!(t, ["Black background"]);
        assert!(search("   ").is_empty());
        assert!(search("zzzz").is_empty());
    }

    #[test]
    fn finds_moved_settings_by_the_old_section() {
        for (old, title) in [
            ("tracking discover", "Rows on Discover"),
            ("tracking libraries", "What gets updated"),
            ("requests", "Show Seerr results in search"),
            ("simkl and anilist", "Anime"),
            ("appearance clicking", "Clicking an episode"),
            ("appearance continue watching", "Clicking a Continue Watching card"),
        ] {
            assert!(search(old).iter().any(|h| h.title == title), "{title} isn't found by {old}");
        }
        for (old, section) in [("tracking", section::TRACKING), ("requests", section::REQUESTS), ("home", section::HOME)] {
            let found = search(old).iter().filter(|h| h.section == section).count();
            assert_eq!(found, INDEX.iter().filter(|i| i.0 == section).count(), "{old} doesn't find its whole section");
        }
    }

    #[test]
    fn title_matches_come_first() {
        let hits = search("quality");
        assert_eq!(hits[0].title, "Streaming quality");
        assert_eq!(hits[1].title, "Quality");
        assert_eq!(hits[1].section, section::DOWNLOADS);
    }

    #[test]
    fn every_word_must_match() {
        assert_eq!(search("skip credits")[0].title, "Skip credits");
        assert!(search("skip credits").iter().all(|h| h.title != "Skip intros"));
    }
}
