//! UI preview with mock data. No network and no mpv.
//!
//! Usage: ui-preview [screen] [WIDTHxHEIGHT]
//!
//! Screens: signin, signin-error, signin-busy, signin-quick-connect (its code; -off, -asking, -expired), home, home-loading, home-empty,
//! home-error, home-nextup, home-new,
//! library, library-loading, details, details-series, details-episode, details-episode-page, details-loading,
//! search, search-empty, search-none, search-seerr-busy (nothing yet, Seerr still asked), search-offline, search-offline-empty,
//! search-offline-none, search-offline-worst (awkward titles), settings, settings-pin,
//! settings-connected, lists, lists-planning, lists-noseerr, lists-missing,
//! lists-loading, lists-error, lists-empty, lists-simkl, lists-simkl-planned,
//! lists-simkl-anime, lists-simkl-none, lists-simkl-loading, lists-simkl-error,
//! find (My list's search; also -start, -loading, -refreshing, -only (nothing on the lists), -one, -many, -none, -none-long,
//! -none-own, -error, -error-own, -note, -worst),
//! lists-simkl-empty, lists-simkl-discover, lists-discover, lists-discover-loading,
//! lists-discover-noscore, browse, browse-filtered, browse-loading, browse-error, browse-more-error,
//! browse-empty, browse-nomatch, browse-search, browse-search-loading, browse-search-error,
//! browse-search-none, browse-search-nomatch, browse-search-worst (awkward titles), browse-simkl
//! (also -filtered, -error, -nomatch, -empty, -search, -search-none, -search-error, -search-worst), anime, anime-requested, anime-owned, anime-error,
//! anime-listed (on Planning), anime-worst (long title, both trackers' longest lines), downloads, downloads-offline, downloads-empty, home-offline, player, player-paused,
//! player-skip, player-upnext, player-error, player-loading, home-offline-empty,
//! library-error, library-offline, library-filtered, library-nomatch,
//! library-stale, library-end, library-many, search-seerr-error, search-failed,
//! details-episode (a series opened at one of its episodes, PREVIEW_EPISODE=0..7),
//! person, person-loading, person-error, person-empty (nothing by them), person-seerr-error,
//! person-noseerr (library only), person-worst (long names, many titles),
//! signin-unreachable, startup-error (its own small window).
//! Env: PREVIEW_ART=<picture>[:<picture>…] gives the banner on Home real
//! pictures, and a title's page the first (none: a title without one).
//! PREVIEW_SEERR_SHEET=open|loading|busy|error|failed|movie|insonarr|noquality|movie-one (one quality)|worst|movie-worst|notyet|part|unclear|nothing
//! |requests|own|requests-worst|movie-requests|movie-none (with requests to answer) opens the
//! Seerr request sheet (PREVIEW_SEERR_TITLE="…" names its show or movie).
//! PREVIEW_MATCH=open|picked|fixed|skip|searching|none|error opens the Fix match sheet
//! on a details screen.
//! PREVIEW_SONGS=few|episode|loading|error|empty|worst opens Songs, over a title's page or the player;
//! =menu has it only in their menus.
//! PREVIEW_SONG="Haru · Yorushika" the song that plays, with PREVIEW_SONG_SKIP=1 once the intro was
//! skipped after 5 seconds, and with PREVIEW_SONG_OFFLINE=1 without internet.
//! PREVIEW_SERVER_DELETE=show|movie|loading|error|worst opens Delete from server on a
//! details screen, and =menu only lists it and Manage on Seerr in the options menu.
//! PREVIEW_TRUST=first|changed|worst opens "Trust this server?" over any screen; on settings,
//! =trusted or =refused has a certificate like that for Jellyfin and Seerr.
//! PREVIEW_PLAYER_ERROR=file shows player-error for a file that can't be opened.
//! PREVIEW_FILLER=1 marks some episodes on details-series as filler or recap, =all every one.
//! PREVIEW_HOME_LOAD=<ms> plays Home's load sequence; PREVIEW_HOME_REFRESHING=1
//! shows its reload indicator. PREVIEW_REDUCE_MOTION=1 turns Reduce motion on;
//! PREVIEW_HIDE_SPOILERS=1 turns Hide spoilers on.
//! PREVIEW_CALENDAR=slow (weeks take 3 s), failed (the first further weeks don't
//! load), one (a single entry in all) or worst (awkward names, 26 in a day).
//! PREVIEW_FRIENDS=none|one|worst changes who you follow on anime and details-series.
//! PREVIEW_EXTRAS=none|one|worst changes the trailer and the extras on details and details-series.
//! PREVIEW_FAVOURITE=1 fills the heart on details; PREVIEW_FAVOURITES=one|many|worst
//! changes Home's Favourites row.
//! PREVIEW_DISCOVER_ROWS=<order>[/<hidden>] arranges My list's Discover
//! (simkl:trending-shows/anilist:season; /all hides every row).
//! PREVIEW_LIBRARIES=worst fills Settings' "Languages per library" with long,
//! short and non-Latin names, long language lists and many libraries.
//! downloads-movies and downloads-show (a show's page on its downloads) also take -offline;
//! PREVIEW_DOWNLOADS=worst fills Downloads with awkward titles, missing posters,
//! big numbers and many shows.
//! PREVIEW_DOWNLOAD=plays has a press of Download on details and details-series wait,
//! load and be there within two seconds, instead of doing nothing.
//! PREVIEW_NEWER=1 puts newer files on the server for some downloads, and for
//! the film on the movie page; =soon has them come by themselves.
//! downloads-requests shows Downloads' Requests tab (its data is made up here);
//! PREVIEW_WAITING=<n> puts that number of requests to answer on the rail.
//! PREVIEW_REQUESTS=member|worst|empty|one|loading|error|stale|more-failed changes it.
//! On settings-connected, PREVIEW_LIBRARIES=one|worst fills "What gets updated",
//! and PREVIEW_TRACKERS=simkl,anilist,mal|none connects only those services.
//! PREVIEW_IMPORT=one|many|worst|error on settings (Advanced) shows a picked settings file.
//! PREVIEW_AWAY=1 has Seerr, Simkl and AniList out of reach, and Home without Seerr's rows.
//! PREVIEW_HIDDEN=<n>|only|instead hides that many titles under "Request" in Search,
//! and PREVIEW_HIDDEN_OPEN=1 shows them.
//! PREVIEW_SEERR_SEARCH_OFF=1 turns off Seerr's results in Search.
//! PREVIEW_KEYS=down,right,menu,enter,esc,... presses keys 600 ms after start;
//! wait<ms> among them holds back the rest, shift is held from there on.
//! PREVIEW_LETTER_LOAD=<ms> makes Library take that long to get to a letter.
//! PREVIEW_LISTS=worst fills lists-simkl with the hardest titles there are.
//! PREVIEW_LIBRARY_REFRESHING=1 shows Library mid sort or filter change.
//! PREVIEW_TOAST="…;…" shows toasts, the last one in front, and stops their
//! time. One begins with ! for an error, ? for a notice, ^ for one with Undo,
//! @ for what the services were told ("@Meridian S2E5|Simkl:Marked watched|AniList:Ep 17"),
//! or !! for an error with the button in PREVIEW_TOAST_ACTION ("Try again");
//! with =Search that opens Search for a title. PREVIEW_TOAST_LEFT=0.6 leaves
//! Undo 60 % of its time. PREVIEW_TOASTS="1000:…;1500:…" shows each after
//! that many ms, and their time runs.
//! Parts to skip: PREVIEW_PARTS=1 fills the player's pages (=own with parts
//! of the user's own, =long with many of those and long chapter names, =none without chapters), PREVIEW_MARKING=recap|intro|
//! credits|preview shows the panel (with ",moves" or ",empty" after it),
//! PREVIEW_ASK=1 the question after going back, PREVIEW_AHEAD=1 the
//! button of a part that moves (player-skip), and PREVIEW_PARTS_SET=3 as many on details-series.
//! PREVIEW_SKIP_NAME="…" is the name of the part on the skip button.
//! PREVIEW_SKIP_OLD=<ms> lets it leave after that long, as nobody pressed it.
//! PREVIEW_CHAPTERS=numbered|worst (long and Japanese names) changes the player's chapters,
//! PREVIEW_AT=<seconds> where it is; PgUp and PgDn step through them.
//! Player: PREVIEW_SKIP_IN=3 (player-skip counting down), PREVIEW_SKIPPED=1
//! (after an automatic skip; also on player-upnext), PREVIEW_SKIP_BACK=1 (with
//! _IN, after another part was skipped; =<ms>: both skipped in a row from
//! then), PREVIEW_CREDITS=1
//! (player-upnext over the credits), PREVIEW_TRANSCODE=1
//! (player-error offering "Try with transcoding"), PREVIEW_DIP=1 (player-loading
//! in the dip to dark between episodes; =<ms>[,<load ms>]: from then on to the next
//! one and its name, which PREVIEW_DIP_NAME=worst makes very long, on white).
//! PREVIEW_REWATCH_ASK=seasons, one or worst asks "Start a rewatch?" on player
//! (with ",<ms>" after it from then on).
//! PREVIEW_SEASON=1 (or long) asks for the next season, on player-upnext and
//! as the card on a page.
//! PREVIEW_KEYS=o opens the playback settings, q the queue (then down, enter...);
//! PREVIEW_QUEUE=last, loading or failed changes what the queue has, worst fills
//! the queue and settings with the longest and oddest values;
//! PREVIEW_TRACKS=worst fills the audio and subtitle menu (PREVIEW_KEYS=t) with awkward forced tracks,
//! few with two or three short ones, one with a single audio track;
//! PREVIEW_STATS=1 shows the performance overlay, PREVIEW_SHADERS=0 an empty
//! shader folder, PREVIEW_AMBIENT=1 a wide film with ambient light.
//! PREVIEW_HOME_RELOAD=<ms> reloads Home in place after that long;
//! PREVIEW_DOWNLOADS_EDIT=<ms> takes the second download away after that long;
//! PREVIEW_CLICK=<x>,<y>,<ms>[,<hold ms>] clicks there after that long, and
//! PREVIEW_PAGE_LOAD=<ms> shows the placeholders for that long, then the page,
//! on the lists, Browse, a person, Calendar, Search and requests (a downloaded
//! show: its pictures arrive then);
//! PREVIEW_DETAILS_LOAD=<ms> makes Details load for that long (the poster
//! handoff), and PREVIEW_DETAILS_POSTER=<ms> brings a poster that isn't the
//! card's that long after the click, as from the Calendar.
//! PREVIEW_OFFLINE_FLIPS=<ms>,<ms>,... makes the server go away or come back
//! at each of those times.
//! PREVIEW_ITEMS=<n> fills Library, Downloads, Requests and the open season with that many items,
//! PREVIEW_SOURCE=<kind> is what a show is based on, such as "Light novel",
//! PREVIEW_SOURCE_ON=mal|worst has that on MyAnimeList, or there with a very long name, and
//! PREVIEW_BENCH=<ms> scrolls the screen up and down for that long, prints how long
//! frames took to draw, and quits (build with --release).
//! PREVIEW_BENCH_OPEN=series|episode opens a show five times from home, prints how much
//! work each frame of its arrival was, and quits (only on Linux). With episode it goes to
//! PREVIEW_EPISODE.
//!
//! More screens: mylist (Lists with AniList and Simkl; -planned, -down, -loading, -error, -empty,
//! -discover), calendar (today is Wed 23 Dec 2026, with weeks from 2024 to April 2027; -month,
//! -month-loading, -filtered, -empty, -lacking, -loading, -note), title-film, title-seerr, title-requested,
//! title-owned and title-worst (a title from Simkl or Seerr), search-lists (with titles of the
//! user's lists; -only, -late, -worst), search-filtered, downloads-filtered, anime-noseerr,
//! details-error, details-series-loading, details-episodes-error, details-airing-soon.
//! downloads-show is details-series, opened from Downloads.
//! Without the server, nothing of it downloaded: details-away, details-series-away, details-season-away
//! (a season that wasn't opened before), details-unseen (nor was the title), library-away.
//!
//! Home and Settings: PREVIEW_HOME_ROWS=<order>[/<hidden>] arranges Home's rows.
//! PREVIEW_NO_SEERR=1 and PREVIEW_NO_ANILIST=1 leave those unconnected. PREVIEW_SEERR_AWAY=1 has
//! Seerr connected but away, PREVIEW_NO_INTERNET=1 this computer offline, PREVIEW_NO_DOWNLOADS=1
//! nothing downloaded for the notice to name.
//! PREVIEW_DRAG=<x>,<y>,<x2>,<y2>,<ms>[,<hold>] drags.
//! PREVIEW_SHORTCUTS=1 opens the keyboard shortcuts over any screen.
//! PREVIEW_SETTINGS_TAB=<name or number> opens a section, PREVIEW_SETTINGS_SEARCH=<text> types
//! into the search, PREVIEW_SETTINGS_JUMP=<section>:<title> jumps to a setting.
//! PREVIEW_OWN_APP=1 shows the steps for an app of one's own at Simkl and AniList,
//! PREVIEW_SIMKL_V1=1 (settings-connected) a sign-in from before AUTH V2.
//! PREVIEW_NEW_VERSION=0.4.0 is a newer version that is out, with
//! PREVIEW_UPDATE=offer|fetching|failed|refused|installed for one that can be installed, or
//! PREVIEW_PACKAGED=1 for a copy from a package manager. PREVIEW_CHECK=none|offline|<version>
//! is what "Check now" finds.
//! PREVIEW_OUTPUT_MISSING=1 has the picked audio output unplugged.
//! Search: PREVIEW_FIND=loading|refreshing|error|note|refused|many|worst|more is how AniList and Simkl
//! answer (on search-lists), PREVIEW_MERGED=1 puts both in one section,
//! PREVIEW_ORDER=simkl,library orders the sections, PREVIEW_RECENT=1 has recent searches.
//! Calendar: PREVIEW_CALENDAR_FOCUS=<day of December>,<entry> puts the keyboard ring there.
//! A title's page: PREVIEW_RATE=rated|sheet|sheet-rated|none, or offer|offer-100|offer-movie on any
//! screen for the card after finishing. PREVIEW_ENTRY=listed|new|loading|error|failed|busy|down|
//! waiting|baddate|long opens the list editor on any screen, simkl|simkl-done|simkl-movie|simkl-long|
//! simkl-down the one for Simkl, both (-differs, -new, -none, -asking) one for AniList and Simkl,
//! three (the same endings) with MyAnimeList too. PREVIEW_PILLS=same has one pill for both services.
//! PREVIEW_HOP_NOTE=1 (anime) shows the line for a title of Simkl's that opened one of its parts,
//! PREVIEW_ANIME_LISTS=one|none is a title on no list, one with only AniList connected.
//! PREVIEW_ANIME_LISTS=three has MyAnimeList beside AniList and Simkl.
//! PREVIEW_VERSIONS=two|downloaded|worst (details) or show (details-series) has several files.
//! PREVIEW_REWATCH=one|seasons|active (details-series) or film (details) is for the Rewatch button.
//! PREVIEW_MARKS=one|done|many (details-series) is for Mark watched.
//! PREVIEW_SEASONS=one|many|worst (details-series, downloads-show) changes the seasons, and
//! two|done|loading|failed on details-series the download menu.
//! PREVIEW_SHOW_SKIPS=0..2 (details-series) is a show's own choice for intro and credits.
//! PREVIEW_SHOW_INFO=none is a downloaded show whose details aren't known.
//! Player: PREVIEW_SKIP=0..2 sets every skip setting. On player-upnext PREVIEW_ENDING=1 has the
//! card over the last seconds, PREVIEW_STOPPED=1 a countdown stopped by pausing, and
//! PREVIEW_TOLD="Simkl:Marked watched|AniList:Ep 17" is its last line.
//! PREVIEW_SYNCPLAY=list|group|group-sheet|group-watch-sheet shows Watch Together.
//! Downloads: PREVIEW_DOWNLOADS=none (details-series) is a show without any.
//! PREVIEW_SYNC=on|off is auto-download of a show, PREVIEW_WATCHING=on|worst|failed|none|signed-out
//! that of the Watching list. PREVIEW_CELLULAR=1 holds downloads back on cellular,
//! PREVIEW_LIMIT=held|long|disk|over is the space limit, PREVIEW_RESTART=1 has some waiting to
//! start again. PREVIEW_QUALITY=6 is a show's own quality, PREVIEW_DELETE=0..3 its "After
//! watching", PREVIEW_CONFIRM=settings (or s0 on downloads-show) asks before deleting.
//! PREVIEW_FINISHED=show|season|long asks what to do with a finished show's downloads.
//!
//! Most callbacks are wired to mock behaviour so the screens can be clicked
//! through (navigation, search filtering, season switching, watched toggles,
//! volume, track selection, requests).

#[allow(dead_code)]
#[path = "../title_menu.rs"]
mod title_menu;

#[path = "../toasts.rs"]
#[allow(dead_code)]
mod toasts;

#[path = "../toast_rows.rs"]
mod toast_rows;

#[path = "../images.rs"]
#[allow(dead_code)]
mod images;

#[path = "../filters.rs"]
#[allow(dead_code)]
mod filters;

#[path = "../keys.rs"]
mod keys;

#[path = "../mouse.rs"]
mod mouse;

#[path = "../settings_index.rs"]
mod settings_index;

#[path = "../home_rows.rs"]
#[allow(dead_code)]
mod home_rows;

#[path = "../discover_choices.rs"]
mod discover_choices;

#[path = "../search_choices.rs"]
mod search_choices;

#[path = "../row_choices.rs"]
mod row_choices;

#[path = "../reflow.rs"]
mod reflow;

#[path = "../ring.rs"]
mod ring;

#[path = "../sign.rs"]
#[allow(dead_code)]
mod sign;

#[path = "../card_blocks.rs"]
mod card_blocks;

/// The Calendar's scroll is the app's own; only its entries are made up.
#[path = "../calendar"]
#[allow(dead_code)]
mod calendar {
    pub mod show;
    pub mod timeline;
}
use calendar::timeline::{Edge, Side, Timeline};

impl reflow::Keyed for Card {
    fn key(&self) -> &str {
        &self.id
    }
    fn status(&self) -> &str {
        &self.status
    }
    fn set_status(&mut self, status: &str) {
        self.status = status.into();
    }
    fn adopt(&mut self, old: &Self) {
        if old.has_image && !self.has_image {
            self.image = old.image.clone();
            self.image_blurred = old.image_blurred.clone();
            self.has_image = true;
        }
    }
}

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use kuragari_core::based_on;
use kuragari_core::discover_rows;
use kuragari_core::tracking::Service;
use kuragari_ui::*;

// ---------------------------------------------------------------------------
// Player settings menu and queue
// ---------------------------------------------------------------------------

fn facts(rows: &[(&str, &str)]) -> ModelRc<Fact> {
    model(rows.iter().map(|(l, v)| Fact { label: s(l), safe_value: s(v), value: s(v), ..Default::default() }).collect())
}

/// Marks the picked row of a single-choice list and returns its label.
fn pick_row(rows: &ModelRc<Track>, id: i32) -> SharedString {
    let mut label = SharedString::new();
    for i in 0..rows.row_count() {
        let mut t = rows.row_data(i).unwrap();
        t.selected = t.id == id;
        if t.selected {
            label = t.label.clone();
        }
        rows.set_row_data(i, t);
    }
    label
}

/// A Settings section by name ("Audio and video") or number.
fn settings_section(v: &str) -> i32 {
    settings_index::SECTIONS.iter().position(|s| s.eq_ignore_ascii_case(v)).map_or_else(|| v.parse().unwrap_or(0), |i| i as i32)
}

/// The Audio output setting's choices, from the mock outputs.
fn mock_output_options(po: &PlayOpts, picked: i32) {
    po.set_output(picked);
    po.set_output_options(model(
        po.get_outputs().iter().map(|t| Opt { label: t.label, value: t.id, ..Opt::default() }).collect(),
    ));
}

fn mock_play_options(app: &AppWindow) {
    let po = app.global::<PlayOpts>();
    let env = |name: &str| std::env::var(name).ok();
    po.set_outputs(model(tracks(
        &["Automatic", "Built-in Audio Analog Stereo", "HDA NVidia Digital Stereo (HDMI 2)", "WH-1000XM5"],
        0,
        false,
    )));
    let shaders: &[&str] = if env("PREVIEW_SHADERS").as_deref() == Some("0") {
        &["Off"]
    } else {
        &["Off", "Anime4K_Clamp_Highlights", "Anime4K_Restore_CNN_M", "FSRCNNX_x2_8-0-4-1"]
    };
    po.set_shaders(model(
        shaders.iter().enumerate().map(|(i, l)| Track { id: i as i32, label: s(l), forced: false, selected: i == 0 }).collect(),
    ));
    po.set_info(facts(&[
        ("File", "Meridian.S02E05.Low.Water.1080p.BluRay.x265.mkv"),
        ("Playing", "Original file"),
        ("Container", "MKV"),
        ("Size", "2.8 GB"),
        ("Bitrate", "8.4 Mbit/s"),
        ("Length", "45 min"),
        ("Video", "1920×1080 · HEVC · 23.976 fps · SDR"),
        ("Audio", "English · E-AC3 5.1"),
        ("Subtitles", "English · SRT"),
    ]));
    po.set_stats(facts(&[
        ("Video", "1920×1080 · HEVC · 23.976 fps"),
        ("Decoding", "Graphics card (vaapi)"),
        ("Drawn at", "1280×800"),
        ("Dropped", "0 frames"),
        ("Bitrate", "7.9 Mbit/s"),
        ("Audio", "EAC3 · 5.1 · 48 kHz · 640 kbit/s"),
        ("A/V sync", "0 ms"),
        ("Buffer", "124 s · 3.1 MB/s"),
    ]));
    po.set_stats_on(env("PREVIEW_STATS").is_some());

    let queue_mode = env("PREVIEW_QUEUE").unwrap_or_default();
    let mut queue = vec![QueueItem {
        id: s("e5"),
        title: s("S2 · E5 · Low Water"),
        safe_title: s("S2 · E5"),
        unnamed: true,
        meta: s("45 min"),
        image: art(320, 180, 3),
        has_image: true,
        current: true,
        ..QueueItem::default()
    }];
    if queue_mode.is_empty() {
        let next = ["Slack Tide", "The Lamplighter's Daughter Returns", "Undertow", "Salt", "Landfall"];
        queue.extend(next.iter().enumerate().map(|(i, name)| {
            let still = art(320, 180, 5 + i as u32);
            QueueItem {
                id: s(&format!("e{}", i + 6)),
                title: s(&format!("S2 · E{} · {name}", i + 6)),
                safe_title: s(&format!("S2 · E{}", i + 6)),
                meta: s("46 min"),
                blurred: images::blurred(&still),
                image: still,
                has_image: i != 3,
                spoiler: i > 1,
                unnamed: i > 1,
                progress: if i == 1 { 0.4 } else { 0.0 },
                played: i == 0,
                current: false,
            }
        }));
    } else if queue_mode == "worst" {
        let next: &[(&str, &str, bool)] = &[
            (
                "S1 · E1099 · That Time I Got Reincarnated and Raised by the Strongest Guild in the Capital, Part 1",
                "24 min",
                true,
            ),
            ("S1 · E1100 · M", "2 h 14 min", false),
            ("S1 · E1101 · 転生したらスライムだった件 魔王と竜の建国譚 そして始まる新しい物語", "", false),
            ("S1 · E1102 · الحلقة الأخيرة من الموسم الطويل", "24 min", true),
            ("Episode 1103", "", false),
        ];
        queue.extend(next.iter().enumerate().map(|(i, (title, meta, still))| QueueItem {
            id: s(&format!("w{i}")),
            title: s(title),
            meta: s(meta),
            image: art(320, 180, 5 + i as u32),
            has_image: *still,
            progress: if i == 1 { 1.0 } else { 0.0 },
            played: i == 0,
            ..QueueItem::default()
        }));
        po.set_queue_more(s("1,114 more episodes after these"));
        po.set_outputs(model(tracks(
            &[
                "Automatic",
                "Monitor of sof-hda-dsp Speaker + Headphones, HDMI / DisplayPort 3 Output (pipewire)",
                "AV",
            ],
            1,
            false,
        )));
        po.set_output_label(s("Monitor of sof-hda-dsp Speaker + Headphones, HDMI / DisplayPort 3 Output (pipewire)"));
        po.set_shaders(model(tracks(&["Off", "Anime4K_Upscale_CNN_x2_VL+Restore_CNN_Soft_VL+AutoDownscalePre_x4"], 1, false)));
        po.set_shader_label(s("Anime4K_Upscale_CNN_x2_VL+Restore_CNN_Soft_VL+AutoDownscalePre_x4"));
        po.set_info(facts(&[
            (
                "File",
                "[SubsPlease] Tensei Shitara Slime Datta Ken 3rd Season - 1099 (1080p BluRay Remux AVC TrueHD Atmos 7.1 \
                 Dual Audio) [0A1B2C3D].v2.mkv",
            ),
            ("Playing", "Converted by the server (HEVC to H.264, TrueHD to AAC)"),
            ("Size", "118 GB"),
            ("Video", "3840×2160 · HEVC · 23.976 fps · Dolby Vision"),
            ("Audio", "Japanese - Director's commentary with the original cast · TrueHD 7.1"),
            ("Subtitles", "English - Signs and songs, honorifics, styled for the deaf and hard of hearing · ASS"),
        ]));
    } else if queue_mode != "last" {
        po.set_queue_state(s(&queue_mode));
    }
    po.set_queue_available(true);
    po.set_queue(model(queue));

    if env("PREVIEW_AMBIENT").is_some() {
        app.global::<Prefs>().set_ambient_light(true);
        po.set_ambient_frame(images::blurred(&backdrop(3)));
        po.set_video_y(0.14);
        po.set_video_h(0.72);
        po.set_ambient_on(true);
    }

    let w = app.as_weak();
    po.on_set_zoom(move |z| w.unwrap().global::<PlayOpts>().set_zoom(z));
    let w = app.as_weak();
    po.on_set_audio_sync(move |ms| w.unwrap().global::<PlayOpts>().set_audio_sync(ms));
    let w = app.as_weak();
    po.on_set_sub_sync(move |ms| w.unwrap().global::<PlayOpts>().set_sub_sync(ms));
    let w = app.as_weak();
    po.on_set_sleep(move |m| {
        let app = w.unwrap();
        let po = app.global::<PlayOpts>();
        po.set_sleep(m);
        po.set_sleep_label(match m {
            0 => s("Off"),
            -1 => s("When this ends"),
            m => s(&format!("{m} min left")),
        });
    });
    mock_output_options(&po, 1);
    // PREVIEW_OUTPUT_MISSING=1: the picked audio output is unplugged.
    po.set_output_missing(env("PREVIEW_OUTPUT_MISSING").is_some());
    let w = app.as_weak();
    po.on_set_output(move |id| {
        let app = w.unwrap();
        let po = app.global::<PlayOpts>();
        po.set_output_label(pick_row(&po.get_outputs(), id));
        mock_output_options(&po, id);
    });
    let w = app.as_weak();
    po.on_toggle_shader(move |id| {
        let app = w.unwrap();
        let po = app.global::<PlayOpts>();
        let rows = po.get_shaders();
        let mut on = Vec::new();
        for i in 0..rows.row_count() {
            let mut t = rows.row_data(i).unwrap();
            t.selected = if id == 0 { t.id == 0 } else if t.id == id { !t.selected } else { t.selected && t.id != 0 };
            if t.selected && t.id != 0 {
                on.push(t.label.clone());
            }
            rows.set_row_data(i, t);
        }
        let mut off = rows.row_data(0).unwrap();
        off.selected = on.is_empty();
        rows.set_row_data(0, off);
        po.set_shader_label(match on.as_slice() {
            [] => s("Off"),
            [one] => one.clone(),
            more => s(&format!("{} on", more.len())),
        });
    });
    po.on_queue_play(|id| eprintln!("queue-play: {id}"));
}

// ---------------------------------------------------------------------------
// Generated artwork
// ---------------------------------------------------------------------------

type Rgb = (f32, f32, f32);

fn hex(c: u32) -> Rgb {
    (
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    )
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

// (sky top, sky bottom, glow, ground)
const PALETTES: &[(u32, u32, u32, u32)] = &[
    (0x0d1b2a, 0xe0794a, 0xffd38a, 0x1a0f14),
    (0x0b1026, 0x3a2a6b, 0xb9a6ff, 0x0a0816),
    (0x07231f, 0x2f8f7a, 0xd7ffe8, 0x04120f),
    (0x2b0b12, 0xb8343f, 0xffb199, 0x14060a),
    (0x101418, 0x5a6b78, 0xe9eef2, 0x080a0c),
    (0x1e1405, 0xc2861d, 0xfff0b5, 0x120b03),
    (0x061528, 0x1f5f9e, 0x9fe0ff, 0x040b16),
    (0x1a0a26, 0x8d3f8f, 0xffc2f0, 0x0d0514),
    (0x14180a, 0x6d7d2a, 0xf2f7b0, 0x090c04),
    (0x220f05, 0x7a3b1c, 0xffcf9e, 0x0f0603),
];

fn frac(x: f32) -> f32 {
    x - x.floor()
}

/// A simple "landscape at dusk" picture so posters and backdrops look like art.
fn art(w: u32, h: u32, seed: u32) -> Image {
    let (top, bottom, glow, ground) = PALETTES[seed as usize % PALETTES.len()];
    let (top, bottom, glow, ground) = (hex(top), hex(bottom), hex(glow), hex(ground));
    let s = seed as f32;
    let cx = 0.25 + 0.5 * frac(s * 0.618);
    let cy = 0.30 + 0.25 * frac(s * 0.377);
    let horizon = 0.58 + 0.12 * frac(s * 0.271);
    let aspect = w as f32 / h as f32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let pixels = buf.make_mut_slice();
    for y in 0..h {
        let v = y as f32 / h as f32;
        for x in 0..w {
            let u = x as f32 / w as f32;
            let mut c = mix(top, bottom, (v / horizon).powf(1.4));
            let dx = (u - cx) * aspect;
            let dy = v - cy;
            let d2 = dx * dx + dy * dy;
            c = mix(c, glow, (-d2 * 9.0).exp() * 0.9);
            // Sun disc
            if d2 < 0.004 {
                c = mix(c, (1.0, 0.97, 0.9), 0.85);
            }
            // Two ridges of hills
            let ridge1 = horizon + 0.05 * (u * 7.0 + s).sin() + 0.03 * (u * 17.0 + s * 2.0).sin();
            let ridge2 = horizon + 0.12 + 0.04 * (u * 5.0 + s * 3.0).sin();
            if v > ridge1 {
                c = mix(c, mix(ground, bottom, 0.25), 0.85);
            }
            if v > ridge2 {
                c = mix(c, ground, 0.95);
            }
            // Vignette
            let vx = (u - 0.5) * 2.0;
            let vy = (v - 0.5) * 2.0;
            let vig = 1.0 - 0.35 * (vx * vx + vy * vy).min(1.0);
            let i = (y * w + x) as usize;
            pixels[i] = Rgba8Pixel {
                r: (c.0 * vig * 255.0) as u8,
                g: (c.1 * vig * 255.0) as u8,
                b: (c.2 * vig * 255.0) as u8,
                a: 255,
            };
        }
    }
    Image::from_rgba8(buf)
}

fn poster(seed: u32) -> Image {
    art(240, 360, seed)
}
fn thumb(seed: u32) -> Image {
    art(400, 225, seed)
}
fn backdrop(seed: u32) -> Image {
    art(1600, 900, seed)
}

/// The pictures in PREVIEW_ART, each with whether there is one.
fn own_art() -> Vec<(Image, bool)> {
    let paths = std::env::var("PREVIEW_ART").unwrap_or_default();
    paths
        .split(':')
        .filter(|p| !p.is_empty())
        .map(|path| {
            if path == "none" {
                return (Image::default(), false);
            }
            let img = Image::load_from_path(std::path::Path::new(path));
            let img = img.unwrap_or_else(|_| panic!("PREVIEW_ART: can't read {path}"));
            (img, true)
        })
        .collect()
}

/// The banner's titles.
fn set_heroes(st: &AppState, mut heroes: Vec<Hero>) {
    for (hero, art) in heroes.iter_mut().zip(own_art()) {
        (hero.backdrop, hero.has_backdrop) = art;
    }
    for hero in &mut heroes {
        (hero.wash, hero.wash_edge) = images::wash(&hero.backdrop);
    }
    st.set_heroes(model(heroes));
}

/// A stand-in headshot: a soft silhouette (head and shoulders) on a tinted ground.
fn headshot(seed: u32) -> Image {
    let (top, bottom, glow, ground) = PALETTES[seed as usize % PALETTES.len()];
    let (bg, bg2, skin, cloth) = (hex(top), hex(bottom), mix(hex(glow), (0.85, 0.72, 0.62), 0.6), hex(ground));
    let n = 192u32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(n, n);
    let pixels = buf.make_mut_slice();
    for y in 0..n {
        let v = y as f32 / n as f32;
        for x in 0..n {
            let u = x as f32 / n as f32;
            let mut c = mix(bg, bg2, v);
            let (hx, hy) = ((u - 0.5) / 0.19, (v - 0.40) / 0.24);
            let (sx, sy) = ((u - 0.5) / 0.42, (v - 1.02) / 0.34);
            if sx * sx + sy * sy < 1.0 {
                c = mix(cloth, bg2, 0.25);
            }
            let hd = hx * hx + hy * hy;
            if hd < 1.0 {
                c = mix(skin, mix(skin, bg2, 0.5), (u - 0.38).max(0.0) * 1.2);
            }
            let i = (y * n + x) as usize;
            pixels[i] = Rgba8Pixel { r: (c.0 * 255.0) as u8, g: (c.1 * 255.0) as u8, b: (c.2 * 255.0) as u8, a: 255 };
        }
    }
    Image::from_rgba8(buf)
}

// ---------------------------------------------------------------------------
// Mock data
// ---------------------------------------------------------------------------

fn s(x: &str) -> SharedString {
    x.into()
}

/// "S2 · E6 · Slack Tide" as "Hide spoilers" shows it: "S2 · E6".
fn unnamed(line: &str) -> String {
    line.split(" · ").take(2).collect::<Vec<_>>().join(" · ")
}

fn card(id: &str, kind: &str, title: &str, subtitle: &str, image: Option<Image>) -> Card {
    let episode = kind == "episode";
    Card {
        safe_title: s(title),
        safe_subtitle: if episode { s(&unnamed(subtitle)) } else { s(subtitle) },
        image_blurred: image.as_ref().filter(|_| episode).map(images::blurred).unwrap_or_default(),
        id: s(id),
        kind: s(kind),
        title: s(title),
        subtitle: s(subtitle),
        has_image: image.is_some(),
        image: image.unwrap_or_default(),
        ..Default::default()
    }
}

const MOVIES: &[(&str, &str)] = &[
    ("The Long Dusk", "2023"),
    ("Paper Lanterns", "2019"),
    ("Salt and Iron", "2021"),
    ("A Quiet Harbour", "2018"),
    ("Northbound", "2022"),
    ("The Cartographer's Daughter", "2020"),
    ("Glasshouse", "2017"),
    ("Low Tide", "2024"),
    ("Embers of the Valley", "2016"),
    ("Midnight Tram", "2021"),
    ("Hollow Pines", "2015"),
    ("The Lighthouse Keeper's Year", "2022"),
    ("Copper Sky", "2019"),
    ("Second Summer", "2023"),
    ("Riverlight", "2014"),
    ("The Orchard", "2020"),
    ("Static Bloom", "2024"),
    ("Far Field", "2018"),
    ("Winter Signal", "2013"),
    ("Small Hours", "2021"),
    ("The Ninth Bell", "2017"),
    ("Driftwood", "2022"),
    ("Amber Road", "2016"),
    ("Last Train to Orla", "2019"),
];

const SHOWS: &[(&str, &str, i32)] = &[
    ("Meridian", "4 seasons", 3),
    ("The Archive", "2 seasons", 0),
    ("Foxglove", "3 seasons", 12),
    ("Undertow", "1 season", 5),
    ("Station Eleven Road", "2 seasons", 0),
    ("Brightwater", "5 seasons", 1),
    ("Harbourmaster", "1 season", 8),
    ("The Night Office", "3 seasons", 0),
];

/// The key of the Seerr row with this title; none for AniList's Rows on Discover.
fn seerr_key(title: &str) -> SharedString {
    home_rows::SEERR.iter().find(|(_, t)| *t == title).map(|(k, _)| s(k)).unwrap_or_default()
}

/// PREVIEW_PARTS: the pages under "Parts to skip" in the player.
fn mock_parts(app: &AppWindow, kind: &str) {
    let ui = app.global::<SkipParts>();
    let part = |id, title: &str, note: &str, own, mode| SkipPart {
        id,
        title: s(title),
        note: s(note),
        own,
        mode,
    };
    let long = kind == "long";
    let recap = if long {
        "Set by you: chapter “Previously, on the long and winding road to the harbour at the end of the world”"
    } else {
        "Not found"
    };
    ui.set_available(true);
    ui.set_summary(s(if long { "1 set by you" } else { "2 of 4 found" }));
    ui.set_scope(s("Season 2"));
    let mut parts = vec![
        part(1, "Recap", recap, long, 1),
        part(0, "Intro", "Found: chapter “Opening”", false, 2),
        part(2, "Credits", "Found: 21:40 to 23:10", false, 1),
        part(3, "Preview", "Not found", false, 0),
    ];
    // Some of the user's own; "long" has all there can be.
    match kind {
        "long" => {
            let names = ["The message from the sponsor of tonight", "第3章 港の灯りとタイトルカード", "A", "إعلان الراعي"];
            parts.extend((0..10).map(|i| {
                part(10 + i, names[i as usize % names.len()], "Set by you: 1:23:45 to 1:20:10 before the end", true, i % 3)
            }));
        }
        "own" => parts.extend([
            part(10, "Sponsor", "Set by you: chapter “Sponsor”", true, 2),
            part(11, "Extra part", "Set by you: 0:20 long, moves around", true, 1),
        ]),
        _ => {}
    }
    ui.set_next_own(if kind == "long" { -1 } else { parts.len() as i32 + 6 });
    ui.set_parts(model(parts));
    let names: Vec<String> = match kind {
        "none" => Vec::new(),
        "long" => (1..=30)
            .map(|i| if i % 3 == 0 { format!("第{i}章 港の灯り") } else { format!("Chapter {i}: the long and winding road to the harbour") })
            .collect(),
        _ => ["Prologue", "Opening", "Part A", "Part B", "Ending", "Epilogue"].map(String::from).to_vec(),
    };
    ui.set_current(if names.is_empty() { -1 } else { 2 });
    let w = app.as_weak();
    // Which place each part has, as far as it was picked here.
    let picked = std::cell::RefCell::new(std::collections::HashMap::new());
    let show = std::rc::Rc::new(move |choice: Option<i32>| {
        let app = w.unwrap();
        let ui = app.global::<SkipParts>();
        let page = ui.get_page();
        if let Some(place) = choice {
            picked.borrow_mut().insert(page, place);
        }
        let own = page >= 10;
        let listed = ui.get_parts().iter().find(|p| p.id == page);
        let usual = if !own { Some(-1) } else { listed.is_some().then_some(-4) };
        let now = picked.borrow().get(&page).copied().or(usual);
        let row = |id, label: &str, detail: &str| PartPlace { id, label: s(label), detail: s(detail), picked: now == Some(id) };
        let mut rows = Vec::new();
        if !own {
            rows.push(row(-1, "Find it automatically", if now == Some(-1) { "Not found" } else { "" }));
        }
        if !names.is_empty() && (own || page < 2) {
            rows.push(row(-2, "Always the first chapter", "0:00 to 4:00"));
        }
        if !names.is_empty() && (own || page >= 2) {
            rows.push(row(-3, "Always the last chapter", "Not in this episode"));
        }
        rows.extend(names.iter().enumerate().map(|(i, name)| {
            let times = format!("{}:00 to {}:28", i * 4, i * 4 + 4);
            row(i as i32, &kuragari_core::marks::chapter_label(name), &times)
        }));
        rows.push(row(-4, "Mark start and end", if now == Some(-4) { "0:20 long, moves around" } else { "" }));
        ui.set_places(model(rows));
        ui.set_added(own && now.is_some());
        let titles = ["Intro", "Recap", "Credits", "Preview"];
        ui.set_title(match listed {
            Some(part) => part.title,
            None if !own => s(titles[page.clamp(0, 3) as usize]),
            None if now.is_some() && !ui.get_name().is_empty() => ui.get_name(),
            None => s(if now.is_some() { "First chapter" } else { "New part" }),
        });
        ui.set_help(s(match now {
            None => "Pick where it is to add it. It then counts for every episode of Season 2.",
            Some(-2) => "Skips the first chapter in every episode of Season 2. One of 5 minutes or more is left alone.",
            Some(-1) if names.is_empty() => "This video has no chapters, so mark it once by hand.",
            Some(-1) => "Pick the chapter that is the recap.",
            Some(-4) => "It moves around, so press the button when it starts.",
            Some(_) => "Skipped in every episode of Season 2 with a chapter called “Prologue”, wherever it starts.",
        }));
        ui.set_page_row(ui.get_parts().iter().position(|p| p.id == page).unwrap_or(ui.get_parts().row_count()) as i32);
        ui.set_own_mode(if own { 1 } else { -1 });
    });
    {
        let (show, w) = (show.clone(), app.as_weak());
        ui.on_refresh(move || {
            w.unwrap().global::<SkipParts>().set_name(s(""));
            show(None);
        });
    }
    {
        let show = show.clone();
        ui.on_choose_place(move |_, place| show(Some(place)));
    }
    ui.on_rename(move |_, _| show(None));
    let w = app.as_weak();
    ui.on_mark(move |part| {
        let app = w.unwrap();
        let ui = app.global::<SkipParts>();
        ui.set_asking(-1);
        ui.set_mark_phrase(s(["the intro", "the recap", "the credits", "the preview", "“Sponsor”"][part.clamp(0, 4) as usize]));
        ui.set_mark_side(0);
        ui.set_length(2712.0);
        ui.set_mark_start(0.0);
        ui.set_mark_end(-1.0);
        ui.set_marking(part);
    });
    let w = app.as_weak();
    ui.on_save_mark(move || w.unwrap().global::<SkipParts>().set_marking(-1));
}

/// The libraries Settings lists Recently Added rows for. PREVIEW_LIBRARIES=
/// `one` has a single library, `worst` has 25 with awkward names.
fn mock_libraries() -> Vec<(String, String)> {
    let named = |names: &[&str]| names.iter().enumerate().map(|(i, n)| (format!("lib-{i}"), n.to_string())).collect::<Vec<_>>();
    match std::env::var("PREVIEW_LIBRARIES").as_deref() {
        Ok("one") => return named(&["Movies"]),
        Ok("worst") => {
            let mut libs = named(&[
                "Kids' Movies & Cartoons (Dubbed, 4K Remux)",
                "Kids' Movies & Cartoons (Dubbed, 4K Remux, Christmas and Halloween Specials Only)",
                "M",
                "葬送のフリーレンとその他のアニメ",
                "나 혼자만 레벨업",
                "الرسالة",
                "Đất Rừng Phương Nam",
                "<Harmony/>",
            ]);
            libs.extend((libs.len()..25).map(|i| (format!("lib-{i}"), format!("Library {}", i + 1))));
            return libs;
        }
        _ => {}
    }
    [("lib-movies", "Movies"), ("lib-shows", "Shows"), ("lib-anime", "Anime"), ("lib-col", "Collections")]
        .map(|(id, name)| (id.to_string(), name.to_string()))
        .to_vec()
}

/// `<order>[/<hidden>]` in an environment variable, keys split by commas.
fn arrangement_from(name: &str) -> home_rows::Arrangement {
    let saved = std::env::var(name).unwrap_or_default();
    let (order, hidden) = saved.split_once('/').unwrap_or((&saved, ""));
    let keys = |v: &str| v.split(',').filter(|k| !k.is_empty()).map(String::from).collect();
    home_rows::Arrangement { order: keys(order), hidden: keys(hidden) }
}

/// Settings > Home and Discover > Rows on Home, kept in memory. PREVIEW_HOME_ROWS=
/// <order>[/<hidden>] starts with an arrangement: row keys split by commas,
/// e.g. `seerr:trending,continue/next-up`.
fn mock_home_rows(app: &AppWindow) -> Rc<RefCell<home_rows::Arrangement>> {
    let arr = Rc::new(RefCell::new(arrangement_from("PREVIEW_HOME_ROWS")));
    let ui = app.global::<Prefs>();
    let change = {
        let (arr, app) = (arr.clone(), app.as_weak());
        move |rebuild: bool, f: &dyn Fn(&AppWindow, &home_rows::Arrangement, &[(String, String)]) -> home_rows::Arrangement| {
            let app = app.unwrap();
            let listed = home_rows::listed(&app, &mock_libraries());
            let new = f(&app, &arr.borrow(), &listed);
            *arr.borrow_mut() = new;
            home_rows::show_choices(&app, &arr.borrow(), &listed, rebuild);
            home_rows::arrange(&app, &arr.borrow(), &mock_libraries());
        }
    };
    let c = change.clone();
    ui.on_home_rows_opened(move || c(true, &|_, a, _| a.clone()));
    let c = change.clone();
    ui.on_home_row_show(move |pos, on| c(false, &|w, a, _| home_rows::with_shown(w, a, pos, on)));
    let c = change.clone();
    ui.on_home_row_move(move |from, to| c(false, &|w, a, l| home_rows::with_moved(w, a, l, from, to)));
    ui.on_home_rows_reset(move || change(false, &|_, _, _| home_rows::Arrangement::default()));
    arr
}

/// Home's Seerr rows: mostly titles to request, a few requested, one or two
/// already on the server.
fn discover_rows() -> Vec<HomeRow> {
    const PICKS: &[(&str, &str)] = &[
        ("Glass Orchard", "2026 · Movie"),
        ("The Ninth Tide", "2026 · Series"),
        ("Copperline", "2025 · Movie"),
        ("Hollow Crown Academy", "2026 · Series"),
        ("Night Ferry", "2026 · Movie"),
        ("Small Gods of Kyoto", "2025 · Series"),
        ("Vantablack", "2026 · Movie"),
        ("Fieldwork", "2024 · Series"),
        ("The Cartographer", "2026 · Movie"),
    ];
    const SOON: &[(&str, &str)] = &[
        ("Starling Hours", "Tomorrow · Series"),
        ("Meridian: Low Water", "24 Dec · Movie"),
        ("Kitsune Express", "2 Jan 2027 · Series"),
        ("Afterlight", "9 Jan 2027 · Movie"),
        ("Brass and Bone", "16 Jan 2027 · Series"),
        ("The Quiet Year", "30 Jan 2027 · Movie"),
        ("Signal Fire", "6 Feb 2027 · Series"),
    ];
    let row = |title: &str, items: &[(&str, &str)], offset: u32| {
        let cards = items
            .iter()
            .enumerate()
            .map(|(i, (t, sub))| {
                let have = offset == 40 && i == 2;
                let mut c = card(&format!("d{offset}-{i}"), if have { "movie" } else { "request" }, t, sub, Some(poster(i as u32 + offset)));
                c.status = s(if have { "in-library" } else if i % 4 == 1 { "requested" } else { "missing" });
                c
            })
            .collect();
        HomeRow { key: seerr_key(title), title: s(title), cards: model(cards), ..Default::default() }
    };
    vec![row("Trending", PICKS, 40), row("Popular", &PICKS[3..], 47), row("Coming Soon", SOON, 52)]
}

fn movie_cards(n: usize, offset: u32) -> Vec<Card> {
    MOVIES
        .iter()
        .cycle()
        .take(n)
        .enumerate()
        .map(|(i, (t, y))| {
            let seed = i as u32 + offset;
            let img = if i % 11 == 7 { None } else { Some(poster(seed)) };
            let mut c = card(&format!("m{}", i + offset as usize), "movie", t, y, img);
            c.played = i % 5 == 2;
            c.favourite = i % 3 == 0;
            if i % 7 == 3 {
                c.progress = 0.35;
            }
            c
        })
        .collect()
}

/// Home's Favourites row, by name. PREVIEW_FAVOURITES=one, many (a full row
/// of 50) or worst (awkward titles and missing artwork).
fn favourite_cards() -> Vec<Card> {
    let env = std::env::var("PREVIEW_FAVOURITES").unwrap_or_default();
    let n = if env == "many" { 60 } else { 24 };
    let mut cards: Vec<Card> = movie_cards(n, 0).into_iter().chain(show_cards(20).into_iter().filter(|c| c.favourite)).collect();
    if env == "worst" {
        cards = [
            ("That Time I Was Summoned to Another World Again, but the Demon Lord Turned Out to Be My Landlord Season 2 Part 1", "2024–", "series"),
            ("M", "", "movie"),
            ("葬送のフリーレン", "2023–2024", "series"),
            ("مدينة الملح", "2019", "movie"),
            ("The Lord of the Rings Collection", "", "collection"),
            ("VID_20190704_183355", "", "movie"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (t, sub, kind))| {
            let mut c = card(&format!("f{i}"), kind, t, sub, (i % 3 != 1).then(|| poster(i as u32)));
            c.unplayed_count = if i == 0 { 1122 } else { 0 };
            c
        })
        .collect();
    }
    if env.is_empty() {
        cards.retain(|c| c.favourite);
    }
    cards.truncate(if env == "one" { 1 } else { 50 });
    cards.sort_by_key(|c| c.title.to_lowercase());
    for c in &mut cards {
        c.favourite = true;
    }
    cards
}

fn show_cards(offset: u32) -> Vec<Card> {
    SHOWS
        .iter()
        .enumerate()
        .map(|(i, (t, sub, unplayed))| {
            let img = if i == 4 { None } else { Some(poster(i as u32 + offset)) };
            let mut c = card(&format!("s{i}"), "series", t, sub, img);
            c.unplayed_count = *unplayed;
            c.favourite = i % 4 == 0;
            c.played = *unplayed == 0 && i % 2 == 1;
            c
        })
        .collect()
}

/// The "Airing this week" row: library shows that are watched or planned on
/// AniList or Simkl, soonest first, with the next episode and when it airs.
fn airing_cards(offset: u32) -> Vec<Card> {
    let items = [
        ("Lantern Keepers", "Ep 8 · In 40 min"),
        ("Star Ferry", "Ep 3 · Today 23:30"),
        ("Tidewater Academy", "S2 · E11 · Tomorrow 17:00"),
        ("Paper Moons", "Ep 5 · Wed 18:30"),
        ("Iron Orchard", "Ep 20 · Thu"),
        ("Saltwind", "Ep 2 · Fri 22:00"),
        ("Hollow Bell", "Ep 7 · Sat 16:30"),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (t, sub))| {
            let mut c = card(&format!("air{i}"), "series", t, sub, Some(poster(i as u32 + offset)));
            c.unplayed_count = if i == 2 { 1 } else { 0 };
            c.finale = i == 0 || i == 2;
            c
        })
        .collect()
}

fn continue_cards() -> Vec<Card> {
    let items = [
        ("Meridian", "S2 · E5 · 24 min left", 0.62, "episode"),
        ("The Long Dusk", "1 h 12 min left", 0.28, "movie"),
        ("Foxglove", "S1 · E3 · 12 min left", 0.81, "episode"),
        ("Copper Sky", "38 min left", 0.55, "movie"),
        ("Undertow", "S1 · E8 · 41 min left", 0.12, "episode"),
        ("Brightwater", "S5 · E1 · 27 min left", 0.4, "episode"),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (t, sub, p, k))| {
            let mut c = card(&format!("c{i}"), k, t, sub, Some(thumb(i as u32 * 3 + 1)));
            c.progress = *p;
            c
        })
        .collect()
}

/// The row "Extras" of a film or show; `which` is PREVIEW_EXTRAS.
fn extra_cards(which: &str, series: bool) -> Vec<Card> {
    let extra = |i: u32, title: &str, subtitle: &str| card(&format!("x{i}"), "extra", title, subtitle, Some(thumb(i + 3)));
    match which {
        "none" => Vec::new(),
        "one" => vec![extra(0, "The missing hour", "Deleted scene · 3 min")],
        "worst" => {
            let mut cards = vec![
                card("x0", "extra", "A conversation with the director, the composer and the whole of the second unit about the storm that nearly ended it", "Behind the scenes · 1 h 48 min · Season 12: The Long Way Round the Northern Islands", None),
                card("x1", "extra", "ノンクレジットオープニング「深海の光」", "2 min · Season 1", Some(thumb(4))),
                card("x2", "extra", "x", "", None),
                card("x3", "extra", "مقابلة مع المخرج", "Interview · 1 min", Some(thumb(9))),
            ];
            cards.extend((4..60).map(|i| extra(i, &format!("NCED{i}_1080p_BD_x265_10bit_FLAC"), "2 min · Season 2")));
            cards
        }
        _ if series => vec![
            extra(0, "Table read", "Behind the scenes · 21 min"),
            extra(1, "Hollis Amari on the finale", "Interview · 14 min"),
            extra(2, "Creditless opening", "2 min · Season 1"),
            extra(3, "Creditless ending", "2 min · Season 1"),
            extra(4, "Bloopers", "6 min · Season 2"),
        ],
        _ => {
            let mut watched = extra(1, "Drawing the coast", "Behind the scenes · 32 min");
            watched.played = true;
            let mut started = extra(2, "Rosa Lindqvist and Samuel Achebe", "Interview · 11 min left");
            started.progress = 0.55;
            vec![extra(0, "The missing hour", "Deleted scene · 3 min"), watched, started, extra(5, "Teaser", "Trailer · 1 min")]
        }
    }
}

fn next_up_cards() -> Vec<Card> {
    let items = [
        // Shows already in Continue Watching are left out (as load_home does).
        ("Saltmarsh", "S3 · E1 · Spring Tide"),
        ("Harbourmaster", "S1 · E2 · Fog Warning"),
        ("The Archive", "S2 · E1 · Index"),
        ("Kestrel Road", "S1 · E4 · Seeds"),
        ("Lanternfish", "S2 · E2 · Lines"),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (t, sub))| {
            let img = if i == 3 { None } else { Some(thumb(i as u32 * 2 + 5)) };
            card(&format!("n{i}"), "episode", t, sub, img)
        })
        .collect()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

const OVERVIEW: &str = "When a retired cartographer receives a hand-drawn map of a coastline that doesn't exist, she sets out with her estranged daughter to find it. Their route takes them through flooded towns, abandoned observatories and a lighthouse that has kept its lamp burning for forty years without a keeper. As the map keeps changing, the two of them have to decide which of their old arguments are worth carrying any further, and which can finally be left behind on the shore.";

fn episodes(season: i32) -> Vec<Episode> {
    let titles = [
        "Low Water",
        "The Ferryman",
        "Signals",
        "A House on Stilts",
        "Undercurrent",
        "Pilot Light",
        "The Long Way Round",
        "Harbour Lights",
    ];
    let overviews = [
        "The tide goes out further than anyone has seen in years, and something old is left on the sand.",
        "A stranger offers to carry the crew across the estuary, but his price keeps changing every time someone asks.",
        "Radio static from the old station turns out to be a voice, repeating the same coordinates every night at 2 a.m.",
        "Mara visits the family who refused to leave when the river moved, and finds out why they stayed.",
        "Old loyalties pull the crew in different directions as the storm season starts early.",
        "A power cut leaves the town in the dark for three days, and the lighthouse becomes the only meeting place.",
        "",
        "Everyone returns to the harbour for the festival, but not everyone is welcome.",
    ];
    (0..8)
        .map(|i| Episode {
            id: s(&format!("e{season}-{i}")),
            number: s(&format!("E{}", i + 1)),
            title: s(titles[i]),
            safe_title: s(&format!("Episode {}", i + 1)),
            overview: s(overviews[i]),
            runtime: s(&format!("{} min", 41 + (i * 7) % 15)),
            has_thumb: i != 6,
            thumb: if i != 6 { thumb(i as u32 + season as u32 * 3) } else { Image::default() },
            thumb_blurred: if i != 6 { images::blurred(&thumb(i as u32 + season as u32 * 3)) } else { Image::default() },
            progress: if i == 4 && season == 1 { 0.45 } else { 0.0 },
            played: season == 0 || (season == 1 && i < 4),
            behind: season > 1 || (season == 1 && i > 4),
            download_state: s(match (season, i) {
                (1, 3) | (1, 4) => "done",
                (1, 5) => "downloading",
                (1, 6) => "queued",
                _ => "",
            }),
            download_progress: if i == 5 { 0.55 } else { 0.0 },
            filler: s(match (std::env::var("PREVIEW_FILLER").as_deref(), i) {
                (Ok("all"), _) | (Ok(_), 2 | 5 | 6) => "Filler",
                (Ok(_), 3) => "Recap",
                _ => "",
            }),
            download_status: s(match (season, i) {
                (1, 5) => "812 MB of 1.5 GB · 11 MB/s · 1 min left",
                (1, 6) => "Waiting",
                _ => "",
            }),
            download_size: s(if season == 1 && (3..5).contains(&i) { "1.4 GB" } else { "" }),
            download_unsynced: season == 1 && i == 4,
            download_newer: if season == 1 && i == 3 { newer_file(newer_line()) } else { s("") },
            // The one on its way still has the copy of its older file then.
            download_plays: season == 1 && ((3..5).contains(&i) || i == 5 && std::env::var("PREVIEW_NEWER").is_ok()),
            download_newer_comes: newer_comes() && season == 1 && i == 3,
            ..Default::default()
        })
        .collect()
}

/// PREVIEW_SEASONS=one, many or worst: other seasons on a series' page.
fn other_seasons() -> Option<Vec<Season>> {
    let season = |name: &str, played: bool| Season { id: s("1"), name: s(name), number: 1, played, unplayed: if played { 0 } else { 3 } };
    match std::env::var("PREVIEW_SEASONS").as_deref() {
        Ok("one") => Some(vec![season("Season 1", true)]),
        Ok("many") => Some((1..=20).map(|n| season(&format!("Season {n}"), n < 5)).collect()),
        Ok("worst") => Some(vec![season("Kaguya-sama wa Kokurasetai? Tensai-tachi no Renai Zunousen", true)]),
        _ => None,
    }
}

/// A series' download button. PREVIEW_SEASONS=one (nothing to choose), two,
/// many (more than fit), done (everything downloaded), loading or failed (its
/// episodes aren't known); else a mix.
fn set_season_downloads(st: &AppState) {
    let which = std::env::var("PREVIEW_SEASONS").unwrap_or_default();
    if matches!(which.as_str(), "loading" | "failed") {
        st.set_season_downloads_loading(which == "loading");
        if which == "failed" {
            st.set_season_downloads(model(vec![Opt { label: s("Try again"), value: -2, detail: s("Couldn't load episodes"), ..Default::default() }]));
        }
        return;
    }
    let seasons: Vec<(String, &str, i32)> = match which.as_str() {
        "one" => vec![("Season 1".into(), "12 episodes", 12)],
        "two" => vec![
            ("All seasons".into(), "22 episodes", 22),
            ("Season 1".into(), "12 episodes", 12),
            ("Season 2".into(), "10 episodes", 10),
        ],
        "many" => std::iter::once(("All seasons".into(), "240 episodes", 240))
            .chain((1..=20).map(|n| (format!("Season {n}"), "12 episodes", 12)))
            .collect(),
        "done" => vec![
            ("All seasons".into(), "Downloaded", 0),
            ("Season 1".into(), "Downloaded", 0),
            ("Season 2".into(), "Downloaded", 0),
        ],
        _ => vec![
            ("All seasons".into(), "22 more episodes", 22),
            ("Season 1".into(), "Downloaded", 0),
            ("Season 2".into(), "4 more episodes", 4),
            ("Season 3".into(), "10 episodes", 10),
            ("Season 4".into(), "Downloading, 2 of 8 done", 0),
            ("Specials".into(), "3 episodes", 3),
        ],
    };
    let mixed = which.is_empty();
    st.set_season_download_count(seasons.len() as i32);
    st.set_season_download(SeasonDownload {
        note: s(seasons[0].1),
        left: seasons[0].2,
        active: if mixed { 8 } else { 0 },
        started: mixed || which == "done",
        state: s(if which == "done" { "done" } else { "" }),
        progress: if mixed { 0.4 } else { -1.0 },
    });
    // As `SeasonStatus::short` and `season_mark` have it.
    let short = |note: &str| match note {
        "Downloaded" => String::new(),
        n => n.trim_start_matches("Downloading, ").trim_end_matches(" done").trim_end_matches(" episodes").trim_end_matches(" episode").to_owned(),
    };
    let mark = |note: &str| s(if note == "Downloaded" { "downloaded" } else if note.starts_with("Downloading") { "download" } else { "" });
    let options = seasons
        .iter()
        .enumerate()
        .map(|(i, (name, note, left))| Opt { label: s(name), value: i as i32, detail: short(note).into(), spoken: s(note), icon: mark(note), disabled: *left == 0, ..Opt::default() });
    let next = Opt { label: s("Next episode"), value: -3, detail: s("S2 · E5"), spoken: s("S2 · E5"), ..Opt::default() };
    let options = std::iter::once(next).chain(options).collect();
    st.set_season_downloads(model(options));
}

/// A series' Mark watched button. PREVIEW_MARKS=one (nothing to choose),
/// done (all watched), many (long names and numbers).
fn set_marks(st: &AppState) {
    let which = std::env::var("PREVIEW_MARKS").unwrap_or_default();
    let done = which == "done";
    let rows: Vec<(String, &str, bool)> = match which.as_str() {
        "one" => vec![("Season 1".into(), "12 episodes", false)],
        "done" => vec![
            ("All seasons".into(), "22 episodes", false),
            ("Season 1".into(), "12 episodes", false),
            ("Season 2".into(), "10 episodes", false),
            ("Specials".into(), "Unwatched", true),
        ],
        "many" => [("All seasons".into(), "1,122 left", false)]
            .into_iter()
            .chain([("The Drifting Harbour Arc: Return to the House on Stilts, Part 2".into(), "1 episode", false)])
            .chain((2..=20).map(|n| (format!("Season {n}"), if n < 5 { "Watched" } else { "62 episodes" }, n < 5)))
            .collect(),
        _ => vec![
            ("All seasons".into(), "22 left", false),
            ("Season 1".into(), "Watched", true),
            ("Season 2".into(), "4 left", false),
            ("Season 3".into(), "10 episodes", false),
            ("Season 4".into(), "8 episodes", false),
            ("Specials".into(), "3 episodes", false),
        ],
    };
    st.set_mark_unwatches(done);
    st.set_mark_options(model(
        rows.iter()
            .enumerate()
            .map(|(i, (name, detail, off))| Opt { label: s(name), value: i as i32, detail: s(detail), disabled: *off, ..Opt::default() })
            .collect(),
    ));
    if which == "many" {
        let mut row = st.get_seasons().row_data(0).unwrap_or_default();
        row.name = s(&rows[1].0);
        row.played = false;
        st.get_seasons().set_row_data(0, row);
    }
}

/// The Rewatch button. PREVIEW_REWATCH=one (one season, starts at once),
/// seasons (its menu), film (a movie completed on AniList) or active (being
/// watched again: the Rewatching label).
fn set_rewatch(st: &AppState) {
    let Ok(which) = std::env::var("PREVIEW_REWATCH") else { return };
    let row = |i: i32, label: &str, detail: &str| Opt { label: s(label), value: i, detail: s(detail), ..Opt::default() };
    let mut d = st.get_details();
    d.progress = 0.0;
    d.progress_label = s("");
    let line = |state: &str, label: &str| TrackerLine { service: s("AniList"), state: s(state), label: s(label), id: s("al:154587"), ..Default::default() };
    if which == "active" {
        d.play_label = s("Play S2 · E4");
        d.progress_label = s("S2 · E4 · Low Water");
        st.set_rewatch_label(s("Rewatching Season 2 · 3 of 10"));
        st.set_tracker_lines(model(vec![line("watching", "Season 2 · Rewatching · 3 of 10")]));
    } else {
        d.played = true;
        d.can_restart = false;
        d.play_label = s("Play");
        st.set_tracker_lines(model(vec![line("completed", "Completed")]));
        st.set_rewatch_options(model(match which.as_str() {
            "seasons" => vec![
                row(0, "All seasons", "36 episodes"),
                row(1, "Season 1", "12 episodes"),
                row(2, "Season 2", "10 episodes"),
                row(3, "Season 3", "14 episodes"),
            ],
            _ => vec![row(0, "All seasons", "12 episodes")],
        }));
    }
    st.set_airing(Airing::default());
    st.set_details(d);
    st.set_anilist(ServiceStatus { connected: true, ..st.get_anilist() });
}

/// The Version button. PREVIEW_VERSIONS=two, show (a series), worst (many,
/// with long and odd names) or downloaded.
fn set_versions(st: &AppState) {
    let Ok(which) = std::env::var("PREVIEW_VERSIONS") else { return };
    let rows: Vec<(&str, &str)> = match which.as_str() {
        "worst" => vec![
            ("2160p UHD BluRay REMUX DV HDR10+ HEVC TrueHD Atmos 7.1-FraMeSToR", "4K · Dolby Vision · 92.4 GB · Downloaded"),
            ("Extended Collector's Edition with the alternative ending", "4K · HDR10+ · 118.0 GB"),
            ("ディレクターズ・カット完全版コレクターズエディション", "1080p · 31.6 GB"),
            ("1080p", "8.1 GB"),
            ("1080p", "7.9 GB"),
            ("النسخة الكاملة للمخرج", "720p · 1.2 GB"),
            ("M", "SD · 640 MB"),
            ("Version 8", ""),
            ("Workprint", "SD · 420 MB"),
            ("Open matte", "1080p · 14.2 GB"),
            ("Theatrical", "1080p · 12.0 GB"),
            ("Pan and scan", "SD · 700 MB"),
        ],
        "downloaded" => vec![("2160p HDR", "4K · HDR10 · 62.0 GB"), ("1080p", "8.1 GB · Downloaded")],
        _ => vec![("2160p HDR", "4K · HDR10 · 62.0 GB"), ("Director's Cut", "1080p · 11.4 GB"), ("1080p", "8.1 GB")],
    };
    st.set_version_text(match which.as_str() {
        "worst" => s("Version · 2160p UHD BluRay REMUX…"),
        _ => s("Version · 2160p HDR"),
    });
    st.set_version_heading(match which.as_str() {
        "show" => s("Plays and downloads this version, in every episode that has it."),
        "downloaded" | "worst" => s("Plays and downloads this version. To download another one, delete the download first."),
        _ => s("Plays and downloads this version."),
    });
    st.set_version_for(if which == "show" { s("S2 · E4") } else { s("") });
    st.set_versions_stacked(which == "worst");
    st.set_versions(model(
        rows.iter().enumerate().map(|(i, (l, d))| Opt { label: s(l), value: i as i32, detail: s(d), ..Opt::default() }).collect(),
    ));
}

/// The episode of season 1 that "episode" cards open the series at.
fn preview_episode() -> String {
    let season = if preview_items().is_some() { "many-e" } else { "e1-" };
    format!("{season}{}", std::env::var("PREVIEW_EPISODE").unwrap_or_else(|_| "6".into()))
}

/// PREVIEW_ITEMS
fn preview_items() -> Option<usize> {
    std::env::var("PREVIEW_ITEMS").ok()?.parse().ok()
}

thread_local! {
    /// All episodes of the season on show, and the page's filter.
    static SEASON: RefCell<(Vec<Episode>, filters::Menu)> = RefCell::new((Vec::new(), filters::episodes_menu()));
}

/// Another season's episodes.
fn set_season(st: &AppState, episodes: Vec<Episode>) {
    SEASON.with_borrow_mut(|(all, _)| *all = episodes);
    show_season(st, true);
}

/// Changes episodes of the season on show.
fn change_episodes(st: &AppState, which: impl Fn(&Episode) -> bool, change: impl Fn(&mut Episode)) {
    SEASON.with_borrow_mut(|(all, _)| all.iter_mut().filter(|e| which(e)).for_each(change));
    show_season(st, false);
}

/// Shows what the filter lets through, as src/library/season.rs does.
fn show_season(st: &AppState, fresh: bool) {
    let (rows, next, hides) = SEASON.with_borrow_mut(|(all, menu)| {
        filters::offer_hiding_filler(menu, all.iter().any(|e| e.filler == "Filler"));
        let mut rows: Vec<Episode> = all
            .iter()
            .filter(|e| match menu.one("watched") {
                "unwatched" => !e.played,
                "watched" => e.played,
                "progress" => e.progress > 0.0,
                _ => true,
            })
            .filter(|e| !menu.has("only", "downloaded") || !e.download_state.is_empty())
            .filter(|e| !menu.has("hide", "filler") || e.filler != "Filler")
            .cloned()
            .collect();
        if menu.one("order") == "last" {
            rows.reverse();
        }
        st.set_episode_filters(menu.to_ui());
        st.set_episode_filter_active(menu.active() as i32);
        let next = all.iter().find(|e| e.progress > 0.0).or_else(|| all.iter().find(|e| !e.played)).map(|e| e.id.clone());
        let hides = rows.is_empty() && !all.is_empty();
        (rows, next, hides)
    });
    let target = st.get_episode_target();
    let at = |id: &SharedString| rows.iter().position(|e| e.id == *id).map_or(-1, |i| i as i32);
    let mark = if target.is_empty() { -1 } else { at(&target) };
    let any = next.is_some() || SEASON.with_borrow(|(all, _)| all.iter().any(|e| !target.is_empty() && e.id == target));
    let next = if mark >= 0 { mark } else { next.map_or(-1, |id| at(&id)) };
    st.set_episode_next_hidden(any && next < 0);
    let old = st.get_episodes();
    let kept = old.as_any().downcast_ref::<VecModel<Episode>>().filter(|_| !fresh && !rows.is_empty() && rows.iter().all(|r| old.iter().any(|o| o.id == r.id)));
    if let Some(old) = kept {
        for i in (0..old.row_count()).rev() {
            if old.row_data(i).is_some_and(|o| rows.iter().all(|r| r.id != o.id)) {
                old.remove(i);
            }
        }
        for (i, row) in rows.into_iter().enumerate() {
            if old.row_data(i).as_ref() != Some(&row) {
                old.set_row_data(i, row);
            }
        }
    } else {
        st.set_episodes(model(rows));
        st.set_episodes_turn(st.get_episodes_turn() + 1);
    }
    st.set_episode_mark(mark);
    st.set_episode_next(next);
    st.set_episodes_hidden(hides);
}

/// A pick in the page's Filter menu: the cards fade out, and the others come in.
fn filter_season(app: &AppWindow, change: impl FnOnce(&mut filters::Menu) -> bool) {
    if !SEASON.with_borrow_mut(|(_, menu)| change(menu)) {
        return;
    }
    let st = app.global::<AppState>();
    SEASON.with_borrow(|(_, menu)| {
        st.set_episode_filters(menu.to_ui());
        st.set_episode_filter_active(menu.active() as i32);
    });
    st.set_episodes_emptying(true);
    let w = app.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(150), move || {
        let app = w.unwrap();
        let st = app.global::<AppState>();
        st.set_episodes_emptying(false);
        show_season(&st, true);
    });
}

/// PREVIEW_NEWER=1: the server has newer files than some of the downloads.
fn newer_file(text: &str) -> SharedString {
    s(if std::env::var("PREVIEW_NEWER").is_ok() { text } else { "" })
}

/// PREVIEW_NEWER=soon: they come by themselves.
fn newer_comes() -> bool {
    std::env::var("PREVIEW_NEWER").is_ok_and(|v| v == "soon")
}

fn newer_line() -> &'static str {
    if newer_comes() { "Newer file, downloads by itself soon" } else { "Newer file on the server · 3.1 GB" }
}

/// Mock of a series' downloads, on its page: Meridian, season 2. `saved`: the
/// server is away, so the page only has what is kept with them.
fn open_show(st: &AppState, saved: bool) {
    st.set_download_show(s("s0"));
    if saved {
        st.set_details_saved(true);
        st.set_episodes_local(true);
        st.set_season_downloads(model(Vec::new()));
        st.set_similar(model(Vec::new()));
        st.set_friends(model(Vec::new()));
        st.set_missing_seasons_label(s(""));
        st.set_match_available(false);
        // The next episode comes from Seerr, which only the full page asks.
        st.set_facts(model(st.get_facts().iter().filter(|f| f.label != "Next episode").collect()));
        // PREVIEW_SHOW_INFO=none: the series' own details aren't kept.
        if std::env::var("PREVIEW_SHOW_INFO").as_deref() == Ok("none") {
            let d = st.get_details();
            st.set_details(Details { subtitle: s(""), meta: s(""), overview: s(""), ..d });
            st.set_directors(s(""));
            st.set_writers(s(""));
            st.set_cast(model(Vec::new()));
            st.set_facts(model(Vec::new()));
        }
        if other_seasons().is_none() {
            st.set_seasons(model(st.get_seasons().iter().take(2).collect()));
        }
    }
    st.set_download_show_delete(s("6 episodes (8.1 GB)"));
    st.set_download_show_play_id(s("e1-4"));
    let row = |label: &str, value: i32, icon: &str| MenuAction { label: s(label), value, icon: s(icon), ..Default::default() };
    let mut foot = Vec::new();
    if !saved {
        if std::env::var("PREVIEW_NEWER").is_ok() {
            foot.push(row("Download 2 newer files", 0, "reload"));
        }
        foot.push(row("Pause downloads", 1, "pause"));
    }
    foot.push(MenuAction { detail: s("8.1 GB"), danger: true, leads: true, ..row("Delete all downloads", 3, "trash") });
    st.set_download_show_foot(model(foot));
    let mut eps: Vec<Episode> = episodes(1).into_iter().filter(|e| !saved || !e.download_state.is_empty()).collect();
    // PREVIEW_DOWNLOADS=worst: every state, with the longest lines.
    if std::env::var("PREVIEW_DOWNLOADS").as_deref() == Ok("worst") {
        let states = [
            ("downloading", "1012 MB of 124.8 GB · 640 KB/s · 2 days left"),
            ("queued", LONG_WAIT),
            ("paused", "Paused · 1.1 GB of 6.8 GB (restarts when resumed)"),
            ("failed", LONG_ERROR),
            ("no-space", "Waiting for space · 2.3 GB"),
            ("done", ""),
        ];
        eps = (0..60)
            .map(|i| {
                let (state, status) = states[i % 6];
                Episode {
                    id: s(&format!("w{i}")),
                    number: s(&format!("E{}", 1119 + i)),
                    title: s(["That Time We Got Lost on the Way to the Harbour and Everyone Blamed the Weather", "M", "葬送のフリーレン"][i % 3]),
                    download_state: s(state),
                    download_status: s(status),
                    download_size: s(if state == "done" { "124.8 GB · 120 Mbit/s" } else { "" }),
                    download_unsynced: state == "done",
                    download_progress: 0.4,
                    download_plays: state == "done",
                    played: false,
                    ..eps[i % 4].clone()
                }
            })
            .collect();
    }
    set_season(st, eps);
}

fn download_groups() -> (Vec<DownloadGroup>, Vec<DownloadGroup>) {
    let g = |id: &str, kind: &str, title: &str, sub: &str, img: Image, played: bool, active: bool, failed: bool, progress: f32, watched: f32, unwatched: i32| DownloadGroup {
        id: s(id),
        kind: s(kind),
        title: s(title),
        subtitle: s(sub),
        newer: match (kind, active || failed) {
            ("series", false) => newer_file("2 newer files"),
            ("movie", false) => newer_file(if newer_comes() { "Newer file, downloads by itself soon" } else { "Newer file · 3.1 GB" }),
            _ => s(""),
        },
        newer_comes: newer_comes() && kind == "movie",
        poster: img,
        has_poster: true,
        played,
        active,
        failed,
        state: s(if failed { "failed" } else if !active { "" } else if sub.contains("Paused") { "paused" } else { "downloading" }),
        progress,
        watched,
        unwatched,
        unsynced: kind == "movie" && watched > 0.0,
        selected: false,
    };
    (
        vec![
            g("s0", "series", "Meridian", "3 of 5 episodes", poster(0), false, true, false, 0.7, 0.0, 2),
            g("s1", "series", "Low Country", "8 episodes · 9.6 GB", poster(3), false, false, false, 1.0, 0.0, 5),
            g("s2", "series", "Paper Lanterns", "12 episodes · 4.1 GB", poster(8), true, false, false, 1.0, 0.0, 0),
        ],
        vec![
            g("m5", "movie", "The Cartographer's Daughter", "2020 · 4.2 GB", poster(5), false, false, false, 1.0, 0.42, 0),
            g("m7", "movie", "Copper Sky", "Paused · 1.1 GB of 6.8 GB", poster(2), false, true, false, 0.16, 0.0, 0),
            g("m9", "movie", "Midnight Tram", "Your Jellyfin account isn't allowed to download", poster(4), false, false, true, 0.0, 0.0, 0),
        ],
    )
}

/// Search's results offline: shows, movies and episodes that are downloaded.
fn download_results(query: &str) -> Vec<Card> {
    let mut show = card("s1", "download-show", "The Low Country", "Series · 8 episodes", Some(poster(3)));
    show.unplayed_count = 5;
    let mut film = card("m5", "movie", "The Cartographer's Daughter", "Movie · 2020", Some(poster(5)));
    film.progress = 0.42;
    let mut seen = card("e2", "episode", "The Ferryman", "S2 · E6 · Meridian", Some(poster(0)));
    seen.played = true;
    let mut unseen = card("e3", "episode", "Under the Ice", "S1 · E3 · The Low Country", Some(poster(3)));
    unseen.safe_title = s("The Low Country");
    unseen.safe_subtitle = s("S1 · E3");
    unseen.image_blurred = Default::default();
    let cards = [show, film, seen, unseen];
    cards.into_iter().filter(|c| c.title.to_lowercase().contains(query)).collect()
}

/// The same with titles, counts and artwork that are hard to lay out.
fn worst_download_results() -> Vec<Card> {
    let mut long = card(
        "w0",
        "download-show",
        "I Was Reincarnated as the 7th Prince so I Can Take My Time Perfecting My Magical Ability Season 2",
        "Series · 1122 episodes",
        Some(poster(1)),
    );
    long.unplayed_count = 1122;
    let mut cjk = card("w3", "download-show", "葬送のフリーレン", "Series · 1 episode", Some(poster(6)));
    cjk.unplayed_count = 1;
    let long_episode = "That Time We Got Lost on the Way to the Harbour and Everyone Blamed the Weather";
    vec![
        long,
        card("w1", "movie", "M", "Movie", None),
        card("w2", "movie", "[Group] Show - 01v2 (BD 1920x1080 x265 10bit FLAC) [A1B2C3D4]", "Movie", None),
        cjk,
        card("w4", "movie", "الرسالة", "Movie · 1976", Some(poster(7))),
        card("w5", "episode", long_episode, "S2026 · E1122 · Kaguya-sama: Love Is War? The First Kiss That Never Ends", Some(poster(8))),
        card("w6", "episode", "Episode 7", "E7 · Đất Rừng Phương Nam", None),
    ]
}

/// The longest a waiting download says, and a reason from the system.
const LONG_WAIT: &str = "The server answered with an error (503), trying again soon · 1012 MB of 124.8 GB";
const LONG_ERROR: &str = "Couldn't write the file: Permission denied (os error 13): /media/external-drive/Downloads/Kuragari/Shows/Meridian/Season 02/Meridian S02E08.mkv";

/// PREVIEW_DOWNLOADS=worst: cards that are hard to lay out.
fn worst_downloads() -> (Vec<DownloadGroup>, Vec<DownloadGroup>) {
    let (mut shows, mut movies) = download_groups();
    let long = "I Was Reincarnated as the 7th Prince so I Can Take My Time Perfecting My Magical Ability Season 2";
    for (g, title) in shows.iter_mut().zip([long, "M", "葬送のフリーレン"]) {
        g.title = s(title);
        g.subtitle = s("1122 episodes · 1431.7 GB");
        g.unwatched = 1122;
    }
    shows[1].has_poster = false;
    movies[0].title = s("[Group] Show - 01v2 (BD 1920x1080 x265 10bit FLAC) [A1B2C3D4]");
    movies[0].subtitle = s("2020 · 124.8 GB · 120 Mbit/s");
    movies[1].has_poster = false;
    movies[1].subtitle = s(LONG_WAIT);
    movies[2].subtitle = s(LONG_ERROR);
    let many: Vec<DownloadGroup> = (0..40)
        .map(|i| DownloadGroup { id: s(&format!("many{i}")), ..shows[i % 3].clone() })
        .collect();
    shows.extend(many);
    (shows, movies)
}

/// Seerr's requests as an admin sees them, or `member`: someone who may only
/// take back their own.
fn request_rows(kind: &str) -> Vec<RequestRow> {
    let movie_note = "Delete this request? Radarr keeps the title, so it can still download.";
    // Title, kind, meta, status, its text, progress, question before deleting.
    let rows = [
        ("The Glass Orchard", "movie", "2026 · Requested today · by Mia", "waiting", "Waiting for approval", -1.0, "Delete this request from Seerr?"),
        ("Low Tide Radio", "series", "2025 · Seasons 2 and 3 · Requested yesterday", "downloading", "Downloading · 62%", 0.62, "Delete this request? The download carries on in Sonarr."),
        ("Paper Lanterns", "movie", "2024 · 4K · Requested 3 days ago", "failed", "Failed: Seerr couldn't send it to Radarr", -1.0, "Delete this request from Seerr?"),
        ("Harbour Lights", "series", "2023 · Seasons 1 to 3 · Requested 1 week ago", "partial", "Partly in library · 1 of 3 seasons", -1.0, "Delete this request? Sonarr keeps the title, so it can still download."),
        ("Northbound", "movie", "2026 · Requested 1 week ago", "approved", "Approved", -1.0, movie_note),
        ("Meridian", "series", "2022 · Season 4 · Requested 2 weeks ago · by Jonas", "available", "In library", -1.0, "Delete this request? Its files stay on the server."),
        ("The Long Winter", "movie", "2019 · Requested 1 month ago · by Mia", "declined", "Declined", -1.0, "Delete this request from Seerr?"),
        ("Signal Fire", "movie", "2021 · Requested 3 months ago", "gone", "No longer on the server", -1.0, "Delete this request from Seerr?"),
    ];
    let admin = kind != "member";
    let mut out: Vec<RequestRow> = rows
        .into_iter()
        .enumerate()
        .map(|(i, (title, of, meta, status, text, progress, note))| RequestRow {
            id: i as i32 + 1,
            title: s(title),
            kind: s(of),
            // Someone else's isn't theirs to see.
            meta: s(if admin { meta } else { meta.split(" · by ").next().unwrap_or(meta) }),
            poster: poster(i as u32 + 40),
            has_poster: true,
            status: s(status),
            status_text: s(text),
            progress,
            can_answer: admin && status == "waiting",
            can_retry: admin && status == "failed",
            can_delete: admin || status == "waiting",
            delete_note: s(note),
            busy: false,
        })
        .collect();
    match kind {
        "one" => out.truncate(1),
        "worst" => {
            out[0].title = s("I Was Reincarnated as the 7th Prince so I Can Take My Time Perfecting My Magical Ability Season 2");
            out[0].meta = s("2026 · Seasons 1 to 21 and specials · 4K · Requested 11 months ago · by Bartholomew Featherstonehaugh-Cholmondeley");
            out[1].title = s("M");
            out[1].has_poster = false;
            out[1].meta = s("");
            out[2].title = s("葬送のフリーレン");
            out[3].title = s("الرسالة");
            out[3].status_text = s("Partly in library · 12 of 24 seasons");
            // Still looked up, and not found.
            out[4].title = s("");
            out[4].has_poster = false;
            out[4].meta = s("Requested 1 week ago");
            out[5].title = s("Title unavailable");
            out[5].has_poster = false;
            out[6].busy = true;
            let many: Vec<RequestRow> = (0..192).map(|i| RequestRow { id: 100 + i, ..out[i as usize % 8].clone() }).collect();
            out.extend(many);
        }
        _ => {}
    }
    out
}

/// Fills the Requests tab, and answers its buttons a moment later.
fn show_requests(app: &AppWindow) {
    let st = app.global::<AppState>();
    let kind = std::env::var("PREVIEW_REQUESTS").unwrap_or_default();
    let rows = match kind.as_str() {
        "empty" | "loading" | "error" => Vec::new(),
        _ => request_rows(&kind),
    };
    st.set_requests_loading(kind == "loading");
    st.set_requests_total(match kind.as_str() {
        "loading" | "error" => -1,
        "more-failed" => 143,
        _ => rows.len() as i32,
    });
    st.set_requests_others(!matches!(kind.as_str(), "member" | "empty" | "loading" | "error"));
    if matches!(kind.as_str(), "error" | "stale") {
        st.set_requests_error(s("Couldn't reach the server."));
    }
    st.set_requests_more(kind == "more-failed");
    st.set_requests_more_failed(kind == "more-failed");
    st.set_requests_list(model(rows));
    let w = app.as_weak();
    st.on_requests_only_mine(move |mine| {
        let app = w.unwrap();
        let st = app.global::<AppState>();
        let rows: Vec<RequestRow> = request_rows("").into_iter().filter(|r| !mine || !r.meta.contains(" · by ")).collect();
        st.set_requests_mine(mine);
        st.set_requests_total(rows.len() as i32);
        st.set_requests_list(model(rows));
    });
    let w = app.as_weak();
    st.on_requests_act(move |id, action| {
        let list = w.unwrap().global::<AppState>().get_requests_list();
        let set = move |list: &ModelRc<RequestRow>, f: &dyn Fn(&mut RequestRow)| {
            if let Some((i, mut r)) = list.iter().enumerate().find(|(_, r)| r.id == id) {
                f(&mut r);
                list.set_row_data(i, r);
            }
        };
        set(&list, &|r| r.busy = true);
        let w = w.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            if action == "delete" {
                let left: Vec<RequestRow> = list.iter().filter(|r| r.id != id).collect();
                st.set_requests_total(left.len() as i32);
                st.set_requests_list(model(left));
                return;
            }
            set(&list, &|r| {
                (r.status, r.status_text) = if action == "decline" { (s("declined"), s("Declined")) } else { (s("approved"), s("Approved")) };
                (r.busy, r.can_answer, r.can_retry) = (false, false, false);
            });
        });
    });
    st.on_requests_open(|id| eprintln!("requests-open: {id}"));
}

fn download_plays() -> bool {
    std::env::var("PREVIEW_DOWNLOAD").is_ok_and(|v| v == "plays")
}

/// PREVIEW_DOWNLOAD=plays: a pressed download goes through its states.
fn play_downloads(app: &AppWindow) {
    if !download_plays() {
        return;
    }
    let st = app.global::<AppState>();
    let steps = [(0, "queued", 0.0), (300, "downloading", 0.0), (700, "downloading", 0.4), (1100, "downloading", 0.8), (1500, "done", 1.0)];
    let w = app.as_weak();
    st.on_download(move |id| {
        for (after, state, progress) in steps {
            let (w, id) = (w.clone(), id.clone());
            slint::Timer::single_shot(std::time::Duration::from_millis(after), move || {
                let app = w.unwrap();
                let st = app.global::<AppState>();
                let mut d = st.get_details();
                if d.id == id {
                    (d.download_state, d.download_progress) = (s(state), progress);
                    st.set_details(d);
                }
                change_episodes(&st, |e| e.id == id, |e| (e.download_state, e.download_progress) = (s(state), progress));
            });
        }
    });
    let w = app.as_weak();
    st.on_download_season(move |_| {
        for (after, state, progress) in steps {
            let w = w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(after), move || {
                let app = w.unwrap();
                let st = app.global::<AppState>();
                let done = state == "done";
                let now = SeasonDownload { left: 0, active: if done { 0 } else { 3 }, state: s(state), progress: if done { -1.0 } else { progress }, ..st.get_season_download() };
                st.set_season_download(now);
            });
        }
    });
}

/// The Downloads menu and select mode, on the mock data. (The app's rows and
/// words come from src/downloads/actions.rs.)
fn set_download_actions(app: &AppWindow) {
    let st = app.global::<AppState>();
    let worst = std::env::var("PREVIEW_DOWNLOADS").is_ok_and(|v| v == "worst");
    let w = app.as_weak();
    st.on_download_actions(move |scope, id| {
        let app = w.unwrap();
        let st = app.global::<AppState>();
        let row = |action: &str, icon: &str, text: &str, confirm: &str, rule: bool| DownloadAction {
            action: s(action),
            icon: s(icon),
            text: s(text),
            confirm: s(confirm),
            rule,
            danger: !confirm.is_empty() || action == "server-delete",
        };
        let show = scope == "group" && !id.starts_with('m');
        let online = !st.get_offline();
        if scope == "episode" {
            let ep = st.get_episodes().iter().find(|e| e.id == id).unwrap_or_default();
            let done = ep.download_state == "done";
            let mut rows = Vec::new();
            if online || done {
                rows.push(row("play", "play", if ep.progress > 0.0 { "Resume from 45%" } else { "Play" }, "", false));
                if ep.progress > 0.0 {
                    rows.push(row("from-start", "restart", "Play from start", "", false));
                }
            }
            let (action, text) = if ep.played { ("unwatched", "Mark unwatched") } else { ("watched", "Mark watched") };
            rows.push(row(action, "check-circle", text, "", false));
            if ep.behind {
                rows.push(row("up-to", "list", "Mark watched up to here", "", false));
            }
            if online {
                rows.push(row("details", "details", "Episode details", "", false));
            }
            match ep.download_state.as_str() {
                _ if !online => {}
                "" => rows.push(row("download", "download", "Download", "", false)),
                "paused" => rows.push(row("resume", "download", "Resume download", "", false)),
                "failed" => rows.push(row("resume", "reload", "Try again", "", false)),
                "done" if !ep.download_newer.is_empty() => rows.push(row("again", "reload", "Download again", "", false)),
                "done" => {}
                _ => rows.push(row("pause", "pause", "Pause download", "", false)),
            }
            if !ep.download_state.is_empty() {
                rows.push(row("delete", "trash", "Delete download", "Delete download (1.4 GB)", false));
            }
            if online {
                rows.push(row("server-delete", "server-delete", "Delete from server", "", true));
            }
            return model(rows);
        }
        let mut rows = vec![row("play", "play", if show { "Resume S2 · E5" } else { "Play" }, "", false)];
        if show {
            rows.push(row("from-start", "restart", "Play from start", "", false));
        }
        let played = [st.get_download_shows(), st.get_download_movies()].iter().any(|m| m.iter().any(|g| g.id == id && g.played));
        let state = if played { "unwatched" } else { "watched" };
        rows.push(row(state, "check-circle", &if show { format!("Mark episodes {state}") } else { format!("Mark {state}") }, "", false));
        if online {
            rows.push(row("favourite", "heart", "Add to favourites", "", false));
            rows.push(row("details", "details", if show { "Show all episodes" } else { "Open details" }, "", false));
        }
        if online && show {
            rows.push(row("pause", "pause", "Pause downloads", "", false));
            rows.push(row("auto-off", "auto-download", "Turn off auto-download", "", false));
        }
        rows.push(row("select", "check-box", "Select", "", false));
        if show {
            rows.push(row("delete-watched", "trash", "Delete watched episodes", "Delete 3 episodes (4.1 GB)", true));
            let all = if worst { "Delete 1122 episodes (1431.7 GB)" } else { "Delete 6 episodes (8.1 GB)" };
            rows.push(row("delete", "trash", "Delete downloads", all, false));
        } else {
            rows.push(row("delete", "trash", "Delete download", "Delete download (1.4 GB)", true));
        }
        model(rows)
    });
    let picked = Rc::new(RefCell::new(Vec::<String>::new()));
    let ids = |st: &AppState| -> Vec<String> {
        match st.get_downloads_tab() {
            _ if st.get_screen() == Screen::Details => st.get_episodes().iter().map(|e| e.id.to_string()).collect(),
            0 => st.get_download_shows().iter().map(|g| g.id.to_string()).collect(),
            1 => st.get_download_movies().iter().map(|g| g.id.to_string()).collect(),
            _ => Vec::new(),
        }
    };
    let show = move |st: &AppState, picked: &[String]| {
        for groups in [st.get_download_shows(), st.get_download_movies()] {
            for (i, g) in groups.iter().enumerate() {
                groups.set_row_data(i, DownloadGroup { selected: picked.contains(&g.id.to_string()), ..g });
            }
        }
        let rows = st.get_episodes();
        for (i, r) in rows.iter().enumerate() {
            rows.set_row_data(i, Episode { selected: picked.contains(&r.id.to_string()), ..r });
        }
        if st.get_downloads_selecting() {
            let n = picked.len();
            let what = if st.get_screen() == Screen::Details { "episode" } else { ["show", "movie"][st.get_downloads_tab().clamp(0, 1) as usize] };
            let size = if worst { "1431.7 GB" } else { "8.1 GB" };
            let ends = if n == 1 { "" } else { "s" };
            st.set_downloads_selected(n as i32);
            st.set_downloads_selected_all(n == ids(st).len());
            st.set_downloads_selected_text(s(&if n == 0 { "Nothing selected".into() } else { format!("{n} {what}{ends} · {size}") }));
            let episodes = if worst { "1122 episodes".into() } else { format!("{n} {what}{ends}") };
            st.set_downloads_selected_delete_brief(s(&format!("Delete {episodes}")));
            st.set_downloads_selected_delete(s(&format!("Delete {episodes} ({size})")));
            let all_played = rows.iter().filter(|e| e.selected).all(|e| e.played);
            st.set_downloads_selected_mark(s(if st.get_screen() != Screen::Details || n == 0 { "" } else if all_played { "unwatched" } else { "watched" }));
            st.set_downloads_selected_missing(rows.iter().any(|e| e.selected && e.download_state.is_empty()));
            st.set_downloads_selected_here(n > 0 && (st.get_screen() != Screen::Details || rows.iter().any(|e| e.selected && !e.download_state.is_empty())));
            st.set_downloads_selected_pausable(n > 0);
            st.set_downloads_selected_resumable(n > 1);
        }
    };
    let select = {
        let (w, picked) = (app.as_weak(), picked.clone());
        move |on: bool| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            picked.borrow_mut().clear();
            st.set_downloads_selecting(on);
            show(&st, &[]);
        }
    };
    let toggle = {
        let (w, picked) = (app.as_weak(), picked.clone());
        move |id: &str| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_downloads_selecting(true);
            let mut p = picked.borrow_mut();
            match p.iter().position(|x| x == id) {
                Some(i) => drop(p.remove(i)),
                None => p.push(id.to_string()),
            }
            show(&st, &p);
        }
    };
    st.on_downloads_select(select.clone());
    st.on_downloads_select_toggle({
        let toggle = toggle.clone();
        move |id, _| toggle(&id)
    });
    st.on_downloads_select_all({
        let (w, picked) = (app.as_weak(), picked.clone());
        move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_downloads_selecting(true);
            let all = ids(&st);
            let mut p = picked.borrow_mut();
            *p = if p.len() == all.len() { Vec::new() } else { all };
            show(&st, &p);
        }
    });
    st.on_downloads_select_act({
        let select = select.clone();
        let w = app.as_weak();
        move |action| {
            eprintln!("downloads-select-act: {action}");
            if action == "watched" || action == "unwatched" {
                let app = w.unwrap();
                let picked: Vec<_> = app.global::<AppState>().get_episodes().iter().filter(|e| e.selected).map(|e| e.id).collect();
                change_episodes(&app.global(), |e| picked.contains(&e.id), |e| (e.played, e.progress) = (action == "watched", 0.0));
                select(false);
                preview_toasts::say(&app, &format!("^Marked 3 episodes as {action}"));
            }
            if action == "delete" {
                select(false);
                let app = w.unwrap();
                preview_toasts::say(&app, "^Deleted 3 downloads");
            }
        }
    });
    let w = app.as_weak();
    st.on_download_act(move |action, scope, id| {
        eprintln!("download-act: {action} {scope} {id}");
        let app = w.unwrap();
        match action.as_str() {
            "watched" | "unwatched" if scope == "group" => {
                let st = app.global::<AppState>();
                for groups in [st.get_download_shows(), st.get_download_movies()] {
                    for (i, g) in groups.iter().enumerate().filter(|(_, g)| g.id == id) {
                        groups.set_row_data(i, DownloadGroup { played: action == "watched", watched: 0.0, ..g });
                    }
                }
            }
            "watched" | "unwatched" => app.global::<AppState>().invoke_toggle_played(id.clone()),
            "up-to" => app.global::<AppState>().invoke_mark_up_to(id.clone()),
            "download" => app.global::<AppState>().invoke_download(id.clone()),
            "delete" if scope == "episode" => change_episodes(
                &app.global(),
                |e| e.id == id,
                |e| (e.download_state, e.download_status, e.download_size, e.download_progress) = (s(""), s(""), s(""), 0.0),
            ),
            _ => {}
        }
        if action == "select" {
            select(true);
            toggle(&id);
        }
    });
}

fn tracks(labels: &[&str], selected: usize, with_off: bool) -> Vec<Track> {
    let mut v = Vec::new();
    if with_off {
        v.push(Track { id: -1, label: s("Off"), forced: false, selected: selected == usize::MAX });
    }
    for (i, l) in labels.iter().enumerate() {
        // "!" at the start: a forced track.
        let (label, forced) = l.strip_prefix('!').map_or((*l, false), |l| (l, true));
        v.push(Track { id: i as i32 + 1, label: s(label), forced, selected: i == selected });
    }
    v
}

fn movie_details(id: &str, played: bool) -> Details {
    Details {
        id: s(id),
        kind: s("movie"),
        title: s("The Cartographer's Daughter"),
        subtitle: s(""),
        meta: s("2020 · 2 h 12 min · PG-13 · ★ 7.8"),
        genres: s("Drama, Adventure"),
        overview: s(OVERVIEW),
        poster: poster(5),
        has_poster: true,
        backdrop: backdrop(5),
        has_backdrop: true,
        played,
        favourite: std::env::var("PREVIEW_FAVOURITE").is_ok(),
        progress: if played { 0.0 } else { 0.42 },
        progress_label: s(if played { "" } else { "1 h 17 min left" }),
        safe_progress_label: s(if played { "" } else { "1 h 17 min left" }),
        play_label: s(if played { "Play" } else { "Resume from 55:20" }),
        can_play: true,
        can_restart: !played,
        can_download: true,
        download_state: s(if std::env::var("PREVIEW_NEWER").is_ok() { "done" } else if played || download_plays() { "" } else { "downloading" }),
        download_progress: 0.62,
        download_newer: newer_file(newer_line()),
        ..Default::default()
    }
}

fn series_details() -> Details {
    Details {
        id: s("s0"),
        kind: s("series"),
        title: s("Meridian"),
        subtitle: s(""),
        meta: s("2019–2024 · 4 seasons · TV-14 · ★ 8.4"),
        genres: s("Drama, Mystery"),
        overview: s("A coastal town that the maps forgot, a ferry crew that never quite gets paid, and a radio station that broadcasts to no one. Meridian follows the people who stayed when the river moved."),
        poster: poster(0),
        has_poster: true,
        backdrop: backdrop(1),
        has_backdrop: true,
        played: false,
        favourite: std::env::var("PREVIEW_FAVOURITE").is_ok(),
        progress: 0.45,
        progress_label: s("S2 · E5 · Undercurrent · 30 min left"),
        safe_progress_label: s("S2 · E5 · Undercurrent · 30 min left"),
        play_label: s("Resume S2 · E5"),
        can_play: true,
        can_restart: false,
        can_download: false,
        download_state: s(""),
        download_progress: 0.0,
        ..Default::default()
    }
}

fn cast(series: bool) -> Vec<CastMember> {
    let people: &[(&str, &str)] = if series {
        &[
            ("Ines Carvalho", "Mara Quill"),
            ("Tobias Wren", "Hal Dunmore"),
            ("Adaeze Okafor", "Sister Ruth"),
            ("Kenji Arai", "The Radio Man"),
            ("Liv Haraldsen", "Pip"),
            ("Mateo Ruiz", "Constable Barrow"),
            ("Saoirse Kelleher", "Nan Quill"),
            ("Bram Visser", "Guest star"),
            ("Yara Haddad", "Ferry Captain"),
            ("Owen Pryce", "Young Hal"),
        ]
    } else {
        &[
            ("Ines Carvalho", "Elena Marsh"),
            ("Tobias Wren", "Captain Aldous Grey"),
            ("Adaeze Okafor", "Dr. Ama Fenwick"),
            ("Kenji Arai", "Hiro Tanabe"),
            ("Liv Haraldsen", "Young Elena"),
            ("Mateo Ruiz", "The Surveyor"),
            ("Saoirse Kelleher", "Margaret Marsh"),
            ("Bram Visser", "Harbourmaster"),
            ("Yara Haddad", "Nadia"),
            ("Owen Pryce", "Station Clerk"),
        ]
    };
    people
        .iter()
        .enumerate()
        .map(|(i, (name, role))| {
            let has = i != 4;
            let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).collect();
            CastMember {
                id: s(&format!("p{i}")),
                name: s(name),
                role: s(role),
                initials: s(&initials),
                image: if has { headshot(i as u32 * 3 + 1) } else { Image::default() },
                has_image: has,
                ..Default::default()
            }
        })
        .collect()
}

/// Who you follow on AniList on an anime's page. PREVIEW_FRIENDS=none, one or
/// worst (AniList's longest names, a full 50, few pictures).
fn set_friends(st: &AppState, series: bool) {
    let which = std::env::var("PREVIEW_FRIENDS").unwrap_or_default();
    let usual = [
        ("mikasa_ito", "Watching\n9 of 12", "85"), ("Tollund", "Completed", "90"), ("reika", "Rewatching\n3 of 12", "100"), ("ozwin", "Completed", ""),
        ("Halcyon", "Dropped\n2 of 12", "40"), ("nettle", "Paused\n6 of 12", "73"), ("Bao", "Planning", ""),
    ];
    let worst = [
        ("WWWWWWWWWWWWWWWWWWWW", "Rewatching\n1071 of 1122", "100"), ("Al", "Dropped\n1 of 1122", "1"), ("ThePlanetariumKeeper", "Watching\n1122 watched", "99"),
    ];
    let rows: Vec<(&str, &str, &str)> = match which.as_str() {
        "none" => Vec::new(),
        "one" => usual[..1].to_vec(),
        "worst" => worst.iter().chain(&usual).copied().cycle().take(50).collect(),
        _ => usual.to_vec(),
    };
    let scope = if series { "Season 2 on AniList" } else { "On AniList" };
    st.set_friends_note(s(&if which == "worst" { format!("{scope} · the latest 50") } else { scope.to_owned() }));
    let people = rows.iter().enumerate().map(|(i, (name, role, score))| {
        let has = i != 3 && (which != "worst" || i > 5);
        CastMember {
            name: s(name),
            role: s(role),
            initials: name.chars().take(1).flat_map(char::to_uppercase).collect::<String>().into(),
            image: if has { headshot(i as u32 * 5 + 2) } else { Image::default() },
            has_image: has,
            score: s(score),
            url: s(&format!("https://anilist.co/user/{name}")),
            ..Default::default()
        }
    });
    st.set_friends(model(people.collect()));
}

/// The page of someone in a cast, with titles in the library and missing ones.
fn set_person(st: &AppState, m: &CastMember) {
    st.set_person(PersonInfo {
        id: m.id.clone(),
        name: m.name.clone(),
        meta: s("Born 14 Mar 1979 (47) · Bergen, Norway"),
        overview: s(
            "Trained at the Bergen National Theatre before moving to film, and known for quiet, \
             watchful leads. Has directed two short films and narrates audiobooks between shoots.",
        ),
        initials: m.initials.clone(),
        image: m.image.clone(),
        has_image: m.has_image,
    });
    let role = |mut c: Card, role: &str| {
        c.subtitle = s(&format!("{} · {role}", c.subtitle));
        c
    };
    let mut shows = show_cards(30).into_iter();
    let mut library: Vec<Card> = movie_cards(5, 2).into_iter().map(|c| role(c, m.role.as_str())).collect();
    if let Some(mut show) = shows.next() {
        show.subtitle = s("2019 · Narrator");
        library.insert(1, show);
    }
    st.set_person_library(model(library));
    let missing = [
        ("Atlas of Ash", "2026 · Ines", "requested"),
        ("The Cartographer's Son", "2023 · Elin Voss", "missing"),
        ("Harbour Lights", "2021 · Detective Marsh", "missing"),
        ("The Ninth Ferry", "2018 · Director", "missing"),
        ("Winter Post", "2015 · Clara", "missing"),
        ("Saltmarsh", "2012 · Young Ada", "missing"),
        ("Small Hours", "2010 · Nurse", "missing"),
    ];
    st.set_person_missing(model(
        missing
            .iter()
            .enumerate()
            .map(|(i, (t, sub, status))| {
                let art = if i == 4 { None } else { Some(poster(i as u32 + 60)) };
                let mut c = card(&format!("{}", 700 + i), "request", t, sub, art);
                c.status = s(status);
                c
            })
            .collect(),
    ));
    st.set_person_missing_capped(false);
    st.set_person_missing_note(s(""));
    st.set_person_missing_failed(false);
    st.set_person_opened(st.get_person_opened() + 1);
}

fn fact(label: &str, value: &str) -> Fact {
    // "S3 · E4 · The Ferryman · Tue 24 Dec" without its name.
    let parts: Vec<&str> = value.split(" · ").collect();
    let safe = match parts[..] {
        [season, episode, _, when] if label == "Next episode" => [season, episode, when].join(" · "),
        _ => value.to_string(),
    };
    Fact { label: s(label), safe_value: s(&safe), value: s(value), ..Default::default() }
}

/// What a title was made from. `score` and `title`: "" when not known.
fn source(kind: &str, score: &str, title: &str) -> BasedOn {
    let on = std::env::var("PREVIEW_SOURCE_ON").unwrap_or_default();
    let title = if on == "worst" && !title.is_empty() { "The Reincarnated Lighthouse Keeper's Unreasonably Detailed Guide to Every Storm That Has Ever Been, Volume Zero" } else { title };
    let (url, site) = match on.as_str() {
        _ if title.is_empty() => ("", ""),
        "mal" | "worst" => ("https://myanimelist.net/manga/1", "MyAnimeList"),
        _ => ("https://anilist.co/manga/1", "AniList"),
    };
    let b = based_on::BasedOn { icon: based_on::icon(kind), kind: kind.into(), score: score.into(), title: title.into(), url: url.into(), site };
    BasedOn { icon: s(b.icon), said: s(&b.said()), line: s(&b.fact()), kind: s(&b.kind), score: s(&b.score), url: s(&b.url), site: s(b.site) }
}

/// The details page's extra sections, as the app fills them in.
fn set_details_extras(st: &AppState<'_>, series: bool) {
    st.set_cast(model(cast(series)));
    if series {
        set_friends(st, true);
    }
    let average = |service: &str, score: &str| ServiceScore { service: s(service), score: s(score) };
    st.set_averages(model(if series { vec![average("AniList", "84"), average("Simkl", "8.2")] } else { vec![average("Simkl", "7.9")] }));
    st.set_based_on(if series { source(&std::env::var("PREVIEW_SOURCE").unwrap_or_else(|_| "Manga".into()), "87", "The Long Winter's Road") } else { source("Book", "", "") });
    st.set_tracker_lines(model(if series {
        vec![
            TrackerLine { service: s("AniList"), state: s("watching"), label: s("Season 2 · Watching · 7 of 12"), id: s("al:154587"), url: s("https://anilist.co/anime/154587"), ..Default::default() },
            TrackerLine { service: s("Simkl"), state: s("watching"), label: s("Whole series · Watching · 14 of 36"), id: s("sk:tv:17465"), url: s("https://simkl.com/tv/17465"), ..Default::default() },
        ]
    } else {
        vec![TrackerLine { service: s("Simkl"), state: s("planned"), label: s("Planning"), id: s("sk:movie:53536"), url: s("https://simkl.com/movies/53536"), ..Default::default() }]
    }));
    // AniList: the next episode of an airing show ("details-airing-soon"
    // shows the accent countdown within a day).
    st.set_airing(if series {
        if std::env::args().nth(1).as_deref() == Some("details-airing-soon") {
            Airing { lead: s("Episodes 11 and 12 of 12 air"), when: s("in 5 h"), at: s("18:30"), end: s("Finale"), soon: true }
        } else {
            Airing { lead: s("Episode 8 of 12 airs"), when: s("in 3 days"), at: s("Sat 18:30"), end: s("Ends around 30 Jan"), soon: false }
        }
    } else {
        Airing::default()
    });
    // A film's trailer is a file here, a show's a link.
    let extras = std::env::var("PREVIEW_EXTRAS").unwrap_or_default();
    st.set_trailer(s(match extras.as_str() {
        "none" => "",
        _ if series => "https://www.youtube.com/watch?v=preview",
        _ => "file",
    }));
    st.set_extra_videos(model(extra_cards(&extras, series)));
    let similar: Vec<Card> = movie_cards(14, 6).into_iter().filter(|c| !c.title.starts_with("The Cartographer")).collect();
    if series {
        st.set_quality_badges(model(vec![s("1080p"), s("HDR10"), s("5.1")]));
        st.set_ends_at(s(""));
        st.set_directors(s(""));
        st.set_writers(s("Hollis Amari, June Okonkwo"));
        st.set_collection(model(Vec::new()));
        st.set_collection_name(s(""));
        st.set_collection_note(s(""));
        st.set_similar(model(show_cards(3).into_iter().filter(|c| c.title != "Meridian").collect()));
        st.set_missing_seasons_label(s("Request 2 missing seasons"));
        st.set_facts(model(vec![
            fact("Status", "Running · Tuesdays at 21:00"),
            fact("Next episode", "S4 · E9 · Slack Water · Tue 22 Dec"),
            fact("Season ends", "S4 · E12 · Tue 12 Jan"),
            fact("Episodes", "36 episodes across 4 seasons"),
            fact("First aired", "2 Apr 2019"),
            fact("Network", "Northlight"),
            fact("Based on", &st.get_based_on().line),
            fact("Ratings", "91% from critics"),
        ]));
    } else {
        st.set_quality_badges(model(vec![s("4K"), s("Dolby Vision"), s("Atmos"), s("7.1")]));
        st.set_ends_at(s("23:07"));
        st.set_directors(s("Rosa Lindqvist"));
        st.set_writers(s("Rosa Lindqvist, Samuel Achebe"));
        st.set_similar(model(similar));
        st.set_missing_seasons_label(s(""));
        st.set_collection_name(s("The Cartographer Collection"));
        st.set_collection_note(s("2 of 4 in your library"));
        let mut first = card("m40", "movie", "The Cartographer", "2016", Some(poster(11)));
        first.played = true;
        let mut this = card("m5", "movie", "The Cartographer's Daughter", "2020", Some(poster(5)));
        this.status = s("current");
        this.progress = 0.42;
        let mut third = card("603", "request", "The Cartographer's Son", "2023", Some(poster(17)));
        third.status = s("missing");
        let mut fourth = card("604", "request", "Atlas of Ash", "2026", Some(poster(19)));
        fourth.status = s("requested");
        st.set_collection(model(vec![first, this, third, fourth]));
        st.set_facts(model(vec![
            fact("Released", "13 Mar 2020"),
            fact("Studio", "Halyard Pictures, North Wind"),
            fact("Based on", &st.get_based_on().line),
            fact("Ratings", "86% from critics"),
            fact("Video", "4K · HEVC · Dolby Vision"),
            fact("Audio", "English · TrueHD · Atmos · 7.1 (+2 more tracks)"),
            fact("Subtitles", "English, Spanish and 4 more"),
            fact("File", "MKV · 58.2 GB"),
        ]));
    }
}

/// A library card as search shows it: "Movie · 2023", "Series · 2016".
fn search_card(mut c: Card) -> Card {
    let what = match c.kind.as_str() {
        "movie" => "Movie",
        "series" => "Series",
        _ => return c,
    };
    c.subtitle = if c.subtitle.is_empty() { s(what) } else { s(&format!("{what} · {}", c.subtitle)) };
    c
}

/// PREVIEW_HIDDEN=<n>: that many titles Search hides under "Request" for
/// being in the library, with a Show that works. "only": one, and nothing to
/// request. "instead": one, and the results are for another name.
fn set_hidden(app: &AppWindow, how: &str) {
    let st = app.global::<AppState>();
    let n = how.parse().unwrap_or(1);
    let listed = if how == "only" { Vec::new() } else { seerr_results() };
    let hidden: Vec<SeerrResult> = (0..n)
        .map(|i| SeerrResult {
            tmdb_id: 900 + i,
            media_type: s(if i % 2 == 0 { "tv" } else { "movie" }),
            title: s(["Dusk Harbour", "The Long Dusk"][i as usize % 2]),
            year: s("2024"),
            has_poster: true,
            poster: poster(i as u32 + 3),
            status: s("available"),
            status_label: s("In library"),
            ..Default::default()
        })
        .collect();
    if how == "instead" {
        st.set_search_text(s("dusk harbour cour 2"));
        st.set_search_seerr_note(kuragari_core::requests::instead_note("dusk harbour cour 2", "dusk harbour").into());
    }
    let note = |n, shown| kuragari_core::requests::hidden_note(n, shown).into();
    st.set_search_hidden_note(note(hidden.len(), false));
    st.set_search_seerr(model(listed.clone()));
    let ui = app.as_weak();
    st.on_search_show_hidden(move |open| {
        let Some(app) = ui.upgrade() else { return };
        let st = app.global::<AppState>();
        let shown = if open { hidden.clone() } else { Vec::new() };
        st.set_search_seerr(model(shown.into_iter().chain(listed.clone()).collect()));
        st.set_search_hidden_shown(open);
        st.set_search_hidden_note(note(hidden.len(), open));
    });
}

fn seerr_results() -> Vec<SeerrResult> {
    let items = [
        (101, "movie", "The Long Dusk: Part Two", "2025", "none", ""),
        (102, "tv", "Low Country", "2024", "pending", "Requested"),
        (104, "movie", "Long Dusk Rising", "2026", "none", ""),
        (105, "tv", "The Dusk Files", "2022", "partial", "Partly in library"),
        (106, "movie", "Dusk Till Dawn Road", "2021", "processing", "On its way"),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (id, mt, t, y, st, lbl))| SeerrResult {
            tmdb_id: *id,
            media_type: s(mt),
            title: s(t),
            year: s(y),
            overview: s(""),
            has_poster: i != 2,
            poster: if i != 2 { poster(i as u32 + 13) } else { Image::default() },
            status: s(st),
            status_label: s(lbl),
        })
        .collect()
}

// ---------------------------------------------------------------------------

/// Sets details and the accent tint from its poster, as the app does.
fn set_details_tinted(st: &AppState<'_>, d: Details) {
    let art = if d.has_poster { d.poster.clone() } else { d.backdrop.clone() };
    st.set_details_tint(images::tint_of(&art).unwrap_or_default());
    set_washed(st, d);
}

/// Sets details with the colours its backdrop melts into, and with the first
/// picture in PREVIEW_ART.
fn set_washed(st: &AppState<'_>, mut d: Details) {
    if let Some(art) = own_art().into_iter().next() {
        (d.backdrop, d.has_backdrop) = art;
    }
    (d.wash, d.wash_edge) = images::wash(&d.backdrop);
    st.set_details(d);
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

/// (day offset from Mon 30 Nov 2026, time, title, detail, status, label, source, kind, seed)
type MockEntry = (u32, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, u32);
const CALENDAR: &[MockEntry] = &[
    (21, "16:00", "Harbor Lights", "Ep 11", "available", "In library", "AniList · Jellyfin", "anime", 3),
    (21, "18:30", "Paper Moon Diner", "Ep 7", "available", "In library", "AniList · Jellyfin", "anime", 7),
    (21, "", "Low Tide Station", "S2 · E9 · Undertow", "available", "In library", "Jellyfin", "show", 4),
    (22, "", "Meridian", "S3 · E2 · Slack Tide", "available", "In library", "Jellyfin", "show", 1),
    (22, "17:00", "Starfall Academy", "Ep 12", "airing", "Aired", "AniList", "anime", 11),
    (22, "", "The Long Dusk", "Movie", "requested", "Requested", "Seerr", "movie", 2),
    (23, "15:30", "Kite Runner Club", "Ep 5", "airing", "In 40 min", "AniList", "anime", 6),
    (23, "23:30", "Night Market Ghosts", "Ep 9", "airing", "23:30", "AniList", "anime", 9),
    (23, "", "Copper Sky", "S1 · E4", "airing", "New episode", "Jellyfin", "show", 5),
    (23, "", "Ironwood", "Season 2 premiere", "requested", "Requested", "Seerr", "show", 12),
    (23, "", "Embers of the Valley", "S4 · E1", "airing", "New episode", "Jellyfin", "show", 13),
    (23, "", "Glass Harbour", "S1 · E6", "airing", "New episode", "Jellyfin", "show", 14),
    (25, "14:00", "Harbor Lights", "Ep 12", "airing", "14:00", "AniList", "anime", 3),
    (26, "", "Midnight Tram", "Movie", "available", "In library", "Seerr", "movie", 8),
    (26, "18:30", "Paper Moon Diner", "Ep 8", "airing", "18:30", "AniList", "anime", 7),
    (4, "", "Meridian", "S3 · E1 · Low Water", "available", "In library", "Jellyfin", "show", 1),
    (8, "18:30", "Paper Moon Diner", "Ep 6", "available", "In library", "AniList · Jellyfin", "anime", 7),
    (11, "", "North Shore", "Movie", "available", "In library", "Seerr", "movie", 15),
    (14, "16:00", "Harbor Lights", "Ep 10", "available", "In library", "AniList · Jellyfin", "anime", 3),
    (15, "", "Meridian", "S3 · E1", "available", "In library", "Jellyfin", "show", 1),
    (29, "17:00", "Starfall Academy", "Ep 13", "airing", "17:00", "AniList", "anime", 11),
    (30, "", "Ironwood", "S2 · E2", "requested", "Requested", "Seerr", "show", 12),
    (32, "", "Kite Runner Club", "Ep 6", "airing", "Time TBA", "AniList", "anime", 6),
];

/// The mock entries the calendar menu lets through: (sources, types, statuses).
fn calendar_passes(menu: &filters::Menu, e: &MockEntry) -> bool {
    let sources = menu.picked("source");
    let types = menu.picked("type");
    let statuses = menu.picked("status");
    (sources.is_empty() || sources.iter().any(|k| e.6.to_lowercase().contains(k)))
        && (types.is_empty() || types.contains(&e.7))
        && (statuses.is_empty() || statuses.contains(&e.4))
}

/// The mock Calendar: December's entries over and over, some weeks empty,
/// from today (Wednesday 23 December 2026) back to 2024 and on to April.
struct MockCalendar {
    timeline: Timeline,
    menu: filters::Menu,
    /// PREVIEW_CALENDAR=slow|failed|one|worst.
    how: String,
}

thread_local! {
    static CALENDAR_STATE: RefCell<Option<MockCalendar>> = const { RefCell::new(None) };
}

/// Wednesday 23 December 2026.
fn calendar_today() -> i32 {
    calendar::timeline::day_id(kuragari_core::dates::date(2026, 12, 23).unwrap())
}

const CALENDAR_LONG: &str = "I Was Reincarnated as the Seventh Daughter of a Ruined House, So I Will Restore It with Bookkeeping: The Second Ledger";

fn calendar_entries(day: i32, how: &str, menu: &filters::Menu) -> Vec<CalendarEntry> {
    let today = calendar_today();
    // Offset 0 is Monday 30 November; the mock's four weeks repeat.
    let offset = day - (today - 23);
    let week = offset.div_euclid(7);
    if how == "one" && offset != 25 || how != "worst" && (week == 5 || week == -3 || week == -4) {
        return Vec::new();
    }
    let mock = if (0..35).contains(&offset) { offset } else { 7 + (offset - 7).rem_euclid(21) } as u32;
    let mut out: Vec<CalendarEntry> = CALENDAR
        .iter()
        .filter(|e| e.0 == mock && calendar_passes(menu, e))
        .map(|&(_, time, title, detail, status, label, source, kind, seed)| {
            // Outside December everything has aired, or is still to come.
            let (status, label) = match (0..35).contains(&offset) {
                true => (status, label),
                false if day < today => ("available", "In library"),
                false if status == "requested" => (status, label),
                false => ("airing", if time.is_empty() { "New episode" } else { time }),
            };
            CalendarEntry {
                key: s(&format!("{day}:{title}")),
                time: s(time),
                title: s(title),
                detail: s(detail),
                safe_detail: if detail.starts_with('S') && detail.contains(" · E") { s(&unnamed(detail)) } else { s(detail) },
                status: s(status),
                status_label: s(label),
                source: s(source),
                kind: s(kind),
                soon: label == "In 40 min",
                finale: matches!((title, detail), ("Kite Runner Club", "Ep 5") | ("Harbor Lights", "Ep 12") | ("Starfall Academy", "Ep 12" | "Ep 13")),
                image: poster(seed),
                has_image: seed != 14,
                air_label: if status == "airing" { s(label) } else { s(time) },
                card_id: match (source, status) {
                    ("AniList", _) => s("al:1"),
                    (_, "requested") => s("tv:1"),
                    _ => s(&format!("{day}:{title}")),
                },
                card_kind: s(match (status, kind) {
                    ("available", "movie") => "movie",
                    ("available", _) => "episode",
                    ("airing", _) if source.contains("Jellyfin") => "series",
                    _ => "request",
                }),
                list_id: if source == "AniList" { s("al:1") } else { s("") },
                played: seed == 3 && status == "available",
                progress: if seed == 4 { 0.4 } else { 0.0 },
                favourite: false,
            }
        })
        .collect();
    if how == "worst" && !out.is_empty() {
        // A day with a whole season dropped at once, and awkward names.
        let some = out.clone();
        if day.rem_euclid(7) == 3 {
            out = (0..26).map(|i| CalendarEntry { key: s(&format!("{day}:{i}")), ..some[i % some.len()].clone() }).collect();
        }
        for (i, title) in [CALENDAR_LONG, "M", "葬送のフリーレン ～旅立ちの章と魔法使いの弟子たち～", "مسلسل طويل جدا"].iter().enumerate() {
            if let Some(e) = out.get_mut(i) {
                e.title = s(title);
                e.has_image = i != 1;
                e.detail = s(["S28 · E1122 · The One Where Everybody Finds Out at the Worst Possible Moment", "Film", "", "Ep 1071"][i]);
                e.safe_detail = e.detail.clone();
            }
        }
    }
    out
}

fn calendar_counts(c: &MockCalendar, start: i32, weeks: i32) -> Vec<[usize; 7]> {
    (0..weeks).map(|w| std::array::from_fn(|d| calendar_entries(start + 7 * w + d as i32, &c.how, &c.menu).len())).collect()
}

fn with_calendar<T>(f: impl FnOnce(&mut MockCalendar) -> T) -> T {
    CALENDAR_STATE.with(|c| f(c.borrow_mut().as_mut().expect("the mock calendar")))
}

/// The mock Calendar's `calendar::fill`, `place` and `scroll_view`.
fn calendar_show(app: &AppWindow, fill: Option<bool>) {
    let today = calendar_today();
    let st = app.global::<AppState>();
    with_calendar(|c| {
        if let Some(keep) = fill {
            calendar::show::fill(app, &c.timeline, today, keep, |day| calendar_entries(day, &c.how, &c.menu));
            let shown: usize = c.timeline.weeks.iter().map(|w| w.total()).sum();
            let ends = c.timeline.edge(Side::Before) == Edge::End && c.timeline.edge(Side::After) == Edge::End;
            st.set_calendar_empty(shown == 0 && ends);
            st.set_calendar_hiding(c.menu.active() > 0);
        }
        calendar::show::place(app, &c.timeline, today, |side| match side {
            Side::Before => ("This is where your calendar starts".into(), "Nothing in your library, lists or requests has an earlier date.".into()),
            Side::After => (
                "That's everything with a date so far".into(),
                "Dates go up to 21 Mar 2027 on AniList, 5 Feb 2027 on Jellyfin and 9 Apr 2027 on Seerr. New ones show up here once they're known.".into(),
            ),
        });
    });
    calendar_scrolled(app);
}

fn calendar_scrolled(app: &AppWindow) {
    let today = calendar_today();
    let asked = with_calendar(|c| {
        calendar::show::show_view(app, &c.timeline, today);
        [Side::Before, Side::After].map(|side| {
            let days = c.timeline.wanted(side)?;
            c.timeline.set_edge(side, Edge::Loading);
            Some((side, days))
        })
    });
    for (side, days) in asked.into_iter().flatten() {
        let app = app.as_weak();
        let wait = with_calendar(|c| if c.how == "slow" { 3000 } else { 350 });
        slint::Timer::single_shot(std::time::Duration::from_millis(wait), move || {
            let app = app.unwrap();
            let failed = with_calendar(|c| {
                if c.how == "failed" {
                    c.timeline.set_edge(side, Edge::Failed);
                    // Trying again works.
                    c.how.clear();
                    return true;
                }
                let counts = calendar_counts(c, days.start, (days.end - days.start) / 7);
                c.timeline.add(side, counts);
                false
            });
            calendar_show(&app, (!failed).then_some(true));
        });
    }
}

/// Wires the mock Calendar up; `open` also fills it.
fn mock_calendar(app: &AppWindow, month: bool, open: bool) {
    let how = std::env::var("PREVIEW_CALENDAR").unwrap_or_default();
    let today = calendar_today();
    let mut c = MockCalendar { timeline: Timeline::new(month), menu: filters::calendar_menu(), how };
    if open {
        c.timeline.go_today(today);
        let first = calendar::timeline::monday(today) - 7;
        let known = if c.how == "one" { (today, today + 2) } else { (today - 900, today + 107) };
        let (first, weeks) = if c.how == "one" { (first + 7, 1) } else { (first, 5) };
        let counts = calendar_counts(&c, first, weeks);
        c.timeline.open(first, counts, known);
    }
    CALENDAR_STATE.with(|s| *s.borrow_mut() = Some(c));
    let st = app.global::<AppState>();
    macro_rules! on {
        ($setter:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
            let w = app.as_weak();
            st.$setter(move |$($arg),*| {
                let $app = &w.unwrap();
                $body
            });
        }};
    }
    let refit = |app: &AppWindow| {
        let f = app.global::<AppState>().get_calendar_sizes();
        with_calendar(|c| {
            c.timeline.refit(calendar::timeline::Fit {
                per_row: f.per_row.max(1) as usize,
                card_h: f.card_h,
                gap: f.gap,
                narrow: f.narrow,
                row_h: f.row_h,
                inset: f.inset,
                view_h: f.view_h,
            })
        });
    };
    refit(app);
    on!(on_calendar_fit, |app| {
        refit(app);
        calendar_show(app, None);
    });
    on!(on_calendar_scrolled, |app| {
        let view = -app.global::<AppState>().get_calendar_y();
        with_calendar(|c| c.timeline.scrolled(view));
        calendar_scrolled(app);
    });
    on!(on_calendar_step, |app, by| {
        with_calendar(|c| if by == 0 { c.timeline.go_today(today) } else { c.timeline.step(by) });
        calendar_scrolled(app);
    });
    on!(on_calendar_retry, |app, before| {
        with_calendar(|c| c.timeline.set_edge(if before { Side::Before } else { Side::After }, Edge::More));
        calendar_show(app, None);
    });
    let view = move |app: &AppWindow, month: bool, day: i32| {
        with_calendar(|c| {
            c.timeline.month = month;
            if day == today { c.timeline.go_today(day) } else { c.timeline.go_to(day) }
            c.timeline.refit(c.timeline.fit);
        });
        let st = app.global::<AppState>();
        st.set_calendar_travel(0);
        st.set_calendar_cut(true);
        st.set_calendar_month(month);
        calendar_show(app, None);
    };
    on!(on_calendar_set_month, |app, month| {
        let day = with_calendar(|c| if c.timeline.in_view(today) { today } else { c.timeline.current().unwrap_or(today) + if month { 0 } else { 6 } });
        view(app, month, day);
    });
    on!(on_calendar_open_day, |app, day| view(app, false, day));
    st.on_calendar_open({
        let w = app.as_weak();
        move |key| {
            let app = w.unwrap();
            app.global::<AppState>().invoke_open_item(key, s("series"));
        }
    });
    let w = app.as_weak();
    st.on_calendar_key(move |what| {
        let app = w.unwrap();
        let st = app.global::<AppState>();
        let focus = usize::try_from(st.get_calendar_focus_entry()).ok().map(|e| (st.get_calendar_focus_day(), e));
        let to = match what.as_str() {
            "clear" => focus.map(|_| (-1, -1)),
            "dismiss-note" => {
                st.set_calendar_note(SharedString::new());
                return true;
            }
            "open" | "play" => None,
            dir => with_calendar(|c| {
                let to = c.timeline.move_focus(focus, dir, today)?;
                c.timeline.reveal(to.0, to.1);
                Some((to.0, to.1 as i32))
            }),
        };
        let Some((day, entry)) = to else { return false };
        st.set_calendar_focus_day(day);
        st.set_calendar_focus_entry(entry);
        calendar_scrolled(&app);
        true
    });
    if open {
        calendar_show(app, Some(false));
    } else {
        st.set_calendar_empty(!st.get_calendar_loading());
    }
}

// ---------------------------------------------------------------------------
// AniList lists
// ---------------------------------------------------------------------------

/// The average for the score bubble, out of 100 on AniList and 10 on Simkl:
/// whole and half scores, a low one, and a title too few have scored.
fn set_score(c: &mut Card, i: usize, simkl: bool) {
    let (ten, hundred) = [("8.4", "84"), ("7.6", "76"), ("", ""), ("9.1", "91"), ("8", "80"), ("6.9", "69"), ("7.2", "72"), ("4.5", "45")][i % 8];
    c.score = s(if simkl { ten } else { hundred });
    c.of_hundred = !simkl;
}

/// The user's own score there; most titles have none, and one has only that.
fn set_own_score(c: &mut Card, i: usize, simkl: bool) {
    c.own_score = s(match (i % 8, simkl) {
        (0, false) => "85",
        (0, true) => "9",
        (2 | 3, false) => "100",
        (2 | 3, true) => "10",
        (6, false) => "40",
        (6, true) => "4",
        _ => "",
    });
}

/// (title, subtitle, progress, in library)
const LIST_WATCHING: &[(&str, &str, f32, bool)] = &[
    ("Sky Lantern Festival", "Ep 7 of 12", 0.58, true),
    ("Iron Orchard", "S2 · Ep 3 of 13", 0.23, true),
    ("The Ninth Lighthouse", "Ep 18 of 24", 0.75, true),
    ("Paper Moon Courier", "Rewatching · Ep 2 of 12", 0.16, true),
    ("Crimson Tide Academy", "Watched 4", 0.0, false),
    ("Hollow Bell Station", "Not started · 11 eps", 0.0, false),
];
const LIST_PLANNING: &[(&str, &str, bool)] = &[
    ("Glass Wing Requiem", "2024", true),
    ("Moss and Starlight", "2025 · Airing", true),
    ("The Clockmaker's Fox", "2019", true),
    ("Winter Harbour Diaries", "2026 · Not yet aired", false),
    ("Salt Road Caravan", "2022", false),
    ("Second Sun", "2021", false),
    ("Lantern Keeper: The Movie", "2023", false),
];

/// Simkl's Watching list: (title, kind, card line, progress, in library).
const SIMKL_WATCHING: &[(&str, &str, &str, f32, bool)] = &[
    ("Harbour Nine", "show", "Series · Watched 23 of 62", 0.37, true),
    ("Iron Orchard", "anime", "Anime · S2 · Ep 3 of 13", 0.23, true),
    ("The Salt Ledger", "show", "Series · Watched 7 of 9", 0.78, true),
    ("The Ninth Lighthouse", "anime", "Anime · Ep 18 of 24", 0.75, true),
    ("Low Season", "show", "Series · Not started · 8 eps", 0.0, true),
    ("Crimson Tide Academy", "anime", "Anime · Watched 4", 0.0, false),
    ("Embers of the Valley", "show", "Series · Watched 31 of 40", 0.0, false),
];
/// Planning, where the films are too.
const SIMKL_PLANNED: &[(&str, &str, &str, f32, bool)] = &[
    ("Salt & Signal", "movie", "2026 · Movie", 0.0, true),
    ("Moss and Starlight", "anime", "2025 · Anime · Airing", 0.0, true),
    ("Northbound", "movie", "2023 · Movie", 0.0, false),
    ("Winter Harbour Diaries", "show", "2027 · Series · Not yet aired", 0.0, false),
];

/// The worst a Simkl list holds: a light novel's title, one letter, right to
/// left, a show past 1,000 episodes, no poster.
const SIMKL_WORST: &[(&str, &str, &str, f32, bool)] = &[
    ("My Next Life as a Villainess: All Routes Lead to Doom! The Movie and Everything That Came Before It", "anime", "Anime · S12 · Ep 1,071 of 1,122", 0.95, true),
    ("M", "show", "Series · Not started · 1 ep", 0.0, true),
    ("مسلسل باب الحارة", "show", "Series · Watched 1204 of 13872", 0.09, true),
    ("葬送のフリーレン 〜旅の終わりから始まる、ふたりの物語〜", "anime", "Anime · S2 · Watched 3 of 12", 0.0, false),
    ("Untitled", "movie", "Movie", 0.0, false),
];

/// One of Simkl's lists, narrowed to a kind ("all", "movie", "show", "anime").
fn set_simkl_lists(st: &AppState, tab: i32, kind: &str) {
    let worst = std::env::var("PREVIEW_LISTS").is_ok_and(|v| v == "worst");
    let all = if worst { SIMKL_WORST } else if tab == 1 { SIMKL_PLANNED } else { SIMKL_WATCHING };
    let (mut have, mut missing) = (Vec::new(), Vec::new());
    for (i, (title, k, line, progress, lib)) in all.iter().enumerate().filter(|(_, r)| kind == "all" || r.1 == kind) {
        // One kind: the lines don't name it.
        let line = if kind == "all" { line.to_string() } else { line.split(" · ").filter(|p| !["Series", "Anime", "Movie"].contains(p)).collect::<Vec<_>>().join(" · ") };
        let in_library = if *k == "movie" { "movie" } else { "series" };
        let mut c = card(&format!("si{tab}{i}"), if *lib { in_library } else { "request" }, title, &line, (!worst || i % 2 == 0).then(|| poster(60 + 10 * tab as u32 + i as u32)));
        c.list_id = s(&format!("sk:tv:{tab}{i}"));
        set_score(&mut c, i, true);
        set_own_score(&mut c, i, true);
        c.progress = *progress;
        if *lib {
            have.push(c);
        } else {
            c.status = s("missing");
            missing.push(c);
        }
    }
    let total = have.len() + missing.len();
    let names = match kind { "movie" => "movies", "show" => "shows", "anime" => "anime", _ => "" };
    st.set_lists_only(s(names));
    st.set_lists_total(all.len() as i32);
    st.set_lists_summary(s(&if total == 0 { "mia on Simkl".to_string() } else { format!("mia on Simkl · {} of {total} in your library", have.len()) }));
    st.set_lists_have(model(have));
    st.set_lists_missing(model(missing));
}

fn simkl_tabs(st: &AppState) {
    st.set_list_tabs(model(vec![
        ListTab { name: s("Watching"), count: SIMKL_WATCHING.len() as i32 },
        ListTab { name: s("Planning"), count: SIMKL_PLANNED.len() as i32 },
        ListTab { name: s("Completed"), count: 1204 },
        ListTab { name: s("Paused"), count: 6 },
        ListTab { name: s("Dropped"), count: 11 },
    ]));
}

fn list_tabs(st: &AppState) {
    st.set_list_tabs(model(vec![
        ListTab { name: s("Watching"), count: LIST_WATCHING.len() as i32 },
        ListTab { name: s("Planning"), count: LIST_PLANNING.len() as i32 },
        ListTab { name: s("Completed"), count: 148 },
        ListTab { name: s("Paused"), count: 2 },
        ListTab { name: s("Dropped"), count: 5 },
    ]));
}

fn set_lists(st: &AppState, tab: i32) {
    let (have, missing): (Vec<Card>, Vec<Card>) = if tab == 1 {
        let mut have = Vec::new();
        let mut missing = Vec::new();
        for (i, (t, sub, lib)) in LIST_PLANNING.iter().enumerate() {
            let mut c = card(&format!("pl{i}"), if *lib { "series" } else { "request" }, t, sub, Some(poster(40 + i as u32)));
            set_score(&mut c, i, false);
            set_own_score(&mut c, i, false);
            if !lib {
                c.status = s(if i == 4 { "requested" } else { "missing" });
                missing.push(c);
            } else {
                have.push(c);
            }
        }
        (have, missing)
    } else {
        let mut have = Vec::new();
        let mut missing = Vec::new();
        for (i, (t, sub, p, lib)) in LIST_WATCHING.iter().enumerate() {
            let mut c = card(&format!("wa{i}"), if *lib { "series" } else { "request" }, t, sub, Some(poster(20 + i as u32)));
            set_score(&mut c, i, false);
            set_own_score(&mut c, i, false);
            c.progress = *p;
            if *lib {
                have.push(c);
            } else {
                c.status = s("missing");
                missing.push(c);
            }
        }
        (have, missing)
    };
    let total = have.len() + missing.len();
    st.set_lists_total(total as i32);
    st.set_lists_summary(s(&format!("mia on AniList · {} of {total} in your library", have.len())));
    st.set_lists_have(model(have));
    st.set_lists_missing(model(missing));
}

/// A Discover card: (title, subtitle, in library, on a list).
type DiscoverCard = (&'static str, &'static str, bool, bool);
/// Rows on Discover.
/// (title, what "See all" opens, cards)
const DISCOVER_ROWS: &[(&str, &str, &[DiscoverCard])] = &[
    ("This season · Fall 2026", "season:FALL:2026", &[
        ("Moss and Starlight", "2026 · Airing · On Planning", true, true),
        ("Ember Kite Brigade", "2026 · Airing", false, false),
        ("The Quiet Cartographer", "2026 · Airing", false, false),
        ("Ninefold Garden", "2026 · Airing · Watching", true, true),
        ("Sablewind", "2026 · Airing", false, false),
        ("Copper Heron", "2026 · Short · Airing", false, false),
        ("Atlas of Small Rooms", "2026 · Airing", true, false),
        ("Tidewater Saints", "2026 · Airing", false, false),
    ]),
    ("Trending on AniList", "trending", &[
        ("Lantern Keeper: The Movie", "2023 · Movie · On Planning", false, true),
        ("Velvet Static", "2026 · Airing", false, false),
        ("Sky Lantern Festival", "2025 · 12 eps · Watching", true, true),
        ("Oak and Ashfall", "2024 · 24 eps", true, false),
        ("Paper Moon Courier", "2021 · 12 eps · Completed", true, true),
        ("Hollow Crown Relay", "2026 · Upcoming", false, false),
        ("Fennel Street Detectives", "2025 · 13 eps", false, false),
        ("Midnight Rail", "2024 · 12 eps", false, false),
    ]),
    ("For you", "", &[
        ("Driftglass", "Like Iron Orchard · 2022", false, false),
        ("A Field of Quiet Bells", "Like The Ninth Lighthouse · 2020", true, false),
        ("Starling Post", "Like Iron Orchard · 2019", false, false),
        ("The Long Thaw", "Like Sky Lantern Festival · 2021", false, false),
        ("Wren & Wolf", "Like The Ninth Lighthouse · 2023", false, false),
        ("Lamplighters", "Like Paper Moon Courier · 2018", true, false),
        ("Cinder Choir", "Like Iron Orchard · 2024", false, false),
        ("Northbound Orchard", "Like Sky Lantern Festival · 2017", false, false),
    ]),
    ("Coming next season · Winter 2027", "season:WINTER:2027", &[
        ("Snowline Express", "2027 · Upcoming", false, false),
        ("Ember Kite Brigade: Ashes", "2027 · Movie · Upcoming · On Planning", false, true),
        ("The Glass Tide", "2027 · Upcoming", false, false),
        ("Second Sun, Third Moon", "2027 · Upcoming", false, false),
        ("Harrow and Finch", "2027 · Upcoming", false, false),
        ("Rooftop Botany Club", "2027 · Upcoming", false, false),
        ("Saltglass", "2027 · Upcoming", false, false),
        ("Copper Heron 2", "2027 · Short · Upcoming", false, false),
    ]),
    ("Top rated", "top", &[
        ("Oak and Ashfall", "2024 · 24 eps", true, false),
        ("The Long Thaw", "2021 · 26 eps", false, false),
        ("Paper Moon Courier", "2021 · 12 eps · Completed", true, true),
        ("Letters to the Tide", "2016 · Movie", false, false),
        ("Driftglass", "2022 · 13 eps", false, false),
        ("Fennel Street Detectives", "2025 · 13 eps", false, false),
        ("Lamplighters", "2018 · 50 eps", true, false),
        ("Midnight Rail", "2024 · 12 eps", false, false),
    ]),
];

fn set_discover(st: &AppState, seerr: bool) {
    let rows: Vec<DiscoverRow> = DISCOVER_ROWS
        .iter()
        .enumerate()
        .map(|(r, (title, more, items))| {
            let cards: Vec<Card> = items
                .iter()
                .enumerate()
                .map(|(i, (t, sub, lib, listed))| {
                    let mut c = card(&format!("d{r}-{i}"), if *lib { "series" } else { "request" }, t, sub, Some(poster(60 + (r * 10 + i) as u32)));
                    // Upcoming titles have no score yet.
                    if !sub.contains("Upcoming") {
                        set_score(&mut c, r + i, false);
                        if *listed {
                            set_own_score(&mut c, i, false);
                        }
                    }
                    c.status = s(if *lib { "in-library" } else if !seerr { "absent" } else if r == 0 && i == 4 { "requested" } else { "missing" });
                    c.list_add = s(if *listed { "" } else { "add" });
                    c.list_id = s(&format!("d{r}-{i}"));
                    c
                })
                .collect();
            DiscoverRow { title: s(title), more: s(more), service: s("AniList"), cards: model(cards) }
        })
        .collect();
    let links = [
        ("Summer 2026", "season:SUMMER:2026"),
        ("Fall 2026", "season:FALL:2026"),
        ("Winter 2027", "season:WINTER:2027"),
        ("Top rated", "top"),
        ("Popular movies", "movies"),
        ("All anime", "all"),
    ];
    st.set_lists_discover_links(model(links.iter().map(|(text, key)| DiscoverLink { text: s(text), key: s(key), service: s("AniList") }).collect()));
    st.set_lists_discover_summary(s("Fall 2026 season"));
    st.set_lists_discover(model(rows));
}

/// Settings' "Languages per library": one with languages of its own, one
/// partly, one that follows the rest.
fn library_languages() -> Vec<LibraryLanguages> {
    let same = |name: &str| LibraryLanguages {
        id: s(name),
        name: s(name),
        summary: s("Use general setting"),
        sub_mode: -1,
        ..LibraryLanguages::default()
    };
    if std::env::var("PREVIEW_LIBRARIES").is_ok_and(|v| v == "worst") {
        let audio = "Japanese, then English, then Spanish, then German, then French, then Portuguese";
        let subs = "English, then Portuguese, then Norwegian, then pt-br (unknown code)";
        let mut libs = vec![
            LibraryLanguages {
                summary: s(&format!("{audio} audio · {subs} subtitles for other languages")),
                audio_source: 2,
                audio_codes: s("jpn,eng,spa,ger,fre,por"),
                audio_label: s(audio),
                sub_source: 2,
                sub_codes: s("eng,por,nor,pt-br"),
                sub_label: s(subs),
                sub_mode: 1,
                ..same("Anime Series (Subbed, Dual Audio and Uncut Broadcast Versions) 4K Remux Archive")
            },
            LibraryLanguages { summary: s("Default audio · no subtitles"), audio_source: 1, sub_mode: 2, ..same("M") },
            same("アニメ映画・劇場版コレクション（字幕・吹き替え両対応）"),
            same("أفلام ومسلسلات عربية"),
        ];
        libs.extend((1..=16).map(|n| same(&format!("Shared library {n}"))));
        return libs;
    }
    vec![
        LibraryLanguages {
            summary: s("Japanese audio · English subtitles"),
            audio_source: 2,
            audio_codes: s("jpn"),
            audio_label: s("Japanese"),
            sub_mode: 0,
            ..same("Anime")
        },
        LibraryLanguages {
            summary: s("Default audio · English subtitles for other languages"),
            audio_source: 1,
            sub_mode: 1,
            ..same("Movies")
        },
        same("Shows"),
    ]
}

// ---------------------------------------------------------------------------
// AniList Browse, and the page of an anime the library lacks
// ---------------------------------------------------------------------------

const BROWSE_NAMES: &[&str] = &[
    "Ember Kite Brigade", "Moss and Starlight", "The Quiet Cartographer", "Sablewind", "Ninefold Garden", "Copper Heron",
    "Atlas of Small Rooms", "Tidewater Saints", "Velvet Static", "Hollow Crown Relay", "The Very Long Correspondence of Two Lighthouse Keepers",
    "Marrow Lane", "Kitebone", "Cicada Hours", "Lantern Tax", "Unsent Letters Bureau", "Orchid Protocol", "Rain on the Ninth Floor",
];

const SEASON_NAMES: [&str; 4] = ["Winter", "Spring", "Summer", "Fall"];

/// `season` 0 for any, else 1 to 4, of `year`; `n` titles from `from`.
fn browse_cards(season: i32, year: i32, from: usize, n: usize, seerr: bool) -> Vec<Card> {
    (from..from + n)
        .map(|i| {
            let lib = i % 5 == 1;
            let k = i + (season as usize * 7 + year as usize) % BROWSE_NAMES.len();
            let state = if year == 2026 && season == 4 { "Airing" } else if year >= 2026 { "Upcoming" } else { "12 eps" };
            let mut c = card(
                &if lib { format!("br{season}-{year}-{i}") } else { format!("al:{year}{season}{i}") },
                if lib { "series" } else { "request" },
                BROWSE_NAMES[k % BROWSE_NAMES.len()],
                &format!("{year} · {state}{}", if i % 7 == 1 { " · Watching" } else { "" }),
                Some(poster(200 + k as u32 % 40)),
            );
            if state != "Upcoming" {
                set_score(&mut c, i, false);
                if i % 7 == 1 {
                    c.own_score = s("85");
                }
            }
            c.status = s(if lib { "in-library" } else if !seerr { "absent" } else if i == 3 { "requested" } else { "missing" });
            c.list_add = s(if i % 7 == 1 { "" } else { "add" });
            c.list_id = c.id.clone();
            c
        })
        .collect()
}

/// The season shown, with the year (0 for none).
fn set_browse(st: &AppState, season: i32, year: i32) {
    let title = match (season, year) {
        (_, 0) => "All anime".to_string(),
        (0, y) => y.to_string(),
        (q, y) => format!("{} {y}", SEASON_NAMES[(q - 1) as usize]),
    };
    st.set_browse_title(title.into());
    st.set_browse_title_names_service(false);
    st.set_browse_kind(2);
    st.set_browse_season(season);
    st.set_browse_dated(year > 0);
    st.set_browse_now((season, year) == (4, 2026));
    st.set_browse_can_earlier(year > 0);
    st.set_browse_can_later(year > 0 && (year, season) < (2027, 4));
    st.set_browse_items(model(browse_cards(season, if year == 0 { 2024 } else { year }, 0, 24, st.get_seerr_enabled())));
    st.set_browse_has_more(true);
    st.set_browse_error(s(""));
}

/// Simkl's Discover, over [`set_discover`]'s cards.
fn set_simkl_discover(st: &AppState) {
    set_discover(st, true);
    let titles = [
        ("Trending movies on Simkl", "movies:trending"),
        ("Trending series on Simkl", "shows:trending"),
        ("Trending anime on Simkl", "anime:trending"),
        ("For you", ""),
        ("Coming soon", ""),
        ("Top rated", "movies:top"),
    ];
    let days = ["24 Dec · Movie", "27 Dec · Season 2", "1 Jan · Series", "3 Jan · Anime", "8 Jan · Season 14", "9 Jan · Movie · Planning", "15 Jan · Movie", "19 Jan · Series"];
    let kinds = ["Movie · 1994", "Series · 2008 · Completed", "Anime · 2009"];
    let mine = st.get_lists_discover();
    let from = [1, 0, 3, 2, 3, 4];
    let rows = titles.iter().zip(from).enumerate().map(|(r, ((title, more), from))| {
        let base = mine.row_data(from).unwrap().cards;
        let cards = base.iter().enumerate().map(|(i, mut c)| {
            c.id = s(&format!("sd{r}-{i}"));
            c.list_id = s(&format!("sk:movie:{r}{i}"));
            c.score = s("");
            c.own_score = s("");
            if r != 4 {
                set_score(&mut c, r + i, true);
            }
            c.subtitle = match r {
                0 => s(["2026", "2025 · Planning"][i % 2]),
                1 => s(["2024", "2026 · Watching"][i % 2]),
                4 => s(days[i]),
                5 => s(kinds[i % 3]),
                _ => c.subtitle.replace("On Planning", "Planning").into(),
            };
            c.list_add = s(if ["Watching", "Completed", "Planning"].iter().any(|l| c.subtitle.contains(l)) { "" } else { "add" });
            c
        });
        DiscoverRow { title: s(title), more: s(more), service: s("Simkl"), cards: model(cards.collect()) }
    });
    st.set_lists_discover(model(rows.collect()));
    let links = ["Trending", "Top rated", "Popular movies", "Popular series", "Popular anime"];
    st.set_lists_discover_links(model(links.iter().map(|l| DiscoverLink { text: s(l), key: s("all"), service: s("Simkl") }).collect()));
    st.set_lists_discover_summary(s("Movies, series and anime"));
}

/// The other services' part of an editor for several: Simkl's, and with
/// `three` in `entry` MyAnimeList's.
fn set_beside(app: &AppWindow, entry: &str) {
    use kuragari_core::list_entry::both::{Beside, Besides};
    use kuragari_core::list_entry::{Form, WATCHING};
    use kuragari_core::lists::editor::{has_none, removal};
    use kuragari_core::tracking::Services;
    let st = app.global::<AppState>();
    let own = Form { status: WATCHING, score: 85, progress: "7".into(), notes: st.get_entry_notes().into(), ..Form::default() };
    let (three, entry) = (entry.starts_with("three"), entry.replacen("three", "both", 1));
    let there = match entry.as_str() {
        "both-differs" => Form { status: 5, score: 60, progress: "4".into(), ..Form::default() },
        "both-new" => Form { status: -1, progress: "0".into(), ..Form::default() },
        _ => own,
    };
    let was = form_of(st.get_entry_was());
    let mut others = Vec::new();
    if three {
        let mal = if entry == "both" { was.clone() } else { there.clone() };
        others.push(Beside { service: Service::MyAnimeList, there: mal, total: 12, out: Some(12), ..Beside::default() });
    }
    let mut alone = Vec::new();
    if entry == "both-none" {
        alone.push(has_none(Service::Simkl));
    } else {
        others.push(Beside { there, total: 12, out: Some(12), anilist: Some(12), ..Beside::default() });
    }
    let all = |f: &dyn Fn(&Besides) -> Services| f(&Besides(others.iter().map(|b| (b, false)).collect()));
    let (listed, along) = (all(&|b| b.listed()), all(&|b| b.goes_along()));
    st.set_entry_services(Services { anilist: true, ..all(&|b| b.services()) }.names().into());
    st.set_entry_more_hint(s(if entry == "both-none" { "" } else { "Not on Simkl" }));
    st.set_entry_beside_asking(s(match (entry == "both-asking", three) {
        (false, _) => "",
        (true, false) => "Simkl",
        (true, true) => "MyAnimeList and Simkl",
    }));
    st.set_entry_beside_goes_along(along.any());
    st.set_entry_removal(removal(Service::AniList, true, listed, along).into());
    let others = Rc::new(RefCell::new(others));
    let (o, from) = (others.clone(), was.clone());
    st.on_entry_beside_line(move |_, now| Besides(o.borrow().iter().map(|b| (b, false)).collect()).lines(&from, &form_of(now), &alone).into());
    let o = others.clone();
    st.on_entry_beside_differing(move |_| {
        let o = o.borrow();
        let differing = Besides(o.iter().map(|b| (b, false)).collect()).differing(&was);
        kuragari_ui::Differing { names: differing.names().into(), listed: listed.any() }
    });
    let w = app.as_weak();
    st.on_entry_beside_switch(move || {
        let w = w.unwrap();
        let st = w.global::<AppState>();
        let same = !st.get_entry_beside_same();
        others.borrow_mut().iter_mut().for_each(|b| b.same = same);
        st.set_entry_beside_same(same);
        st.set_entry_beside_round(st.get_entry_beside_round() + 1);
    });
}

fn form_of(f: EntryForm) -> kuragari_core::list_entry::Form {
    kuragari_core::list_entry::Form {
        status: f.status,
        score: f.score,
        progress: f.progress.into(),
        repeat: f.repeat.into(),
        started: f.started.into(),
        finished: f.finished.into(),
        notes: f.notes.into(),
    }
}

thread_local! {
    /// Settings > Home and Discover > Rows on Discover, kept in memory. It starts with
    /// PREVIEW_DISCOVER_ROWS=<order>[/<hidden>], where `all` hides every row.
    static DISCOVER_ROWS_SET: RefCell<home_rows::Arrangement> = RefCell::new({
        let mut a = arrangement_from("PREVIEW_DISCOVER_ROWS");
        if a.hidden == ["all"] {
            a.hidden = discover_rows::ordered(&a, &BOTH).iter().map(|r| r.key.to_owned()).collect();
        }
        a
    });
}

const BOTH: [Service; 2] = [Service::AniList, Service::Simkl];

/// The services whose rows Discover has.
fn discover_services(st: &AppState) -> Vec<Service> {
    BOTH.into_iter().filter(|s| if *s == Service::Simkl { st.get_simkl().connected } else { st.get_anilist().connected }).collect()
}

/// Settings > Home > Search results, from PREVIEW_ORDER.
fn mock_search_sections(app: &AppWindow) {
    let order = Rc::new(RefCell::new(arrangement_from("PREVIEW_ORDER")));
    search_choices::arrange(app, &order.borrow());
    let ui = app.global::<Prefs>();
    let app = app.as_weak();
    let change = move |rebuild: bool, f: &dyn Fn(&AppWindow, &home_rows::Arrangement) -> home_rows::Arrangement| {
        let app = app.unwrap();
        let new = f(&app, &order.borrow());
        search_choices::arrange(&app, &new);
        search_choices::show(&app, &new, rebuild);
        order.replace(new);
    };
    let c = change.clone();
    ui.on_search_sections_opened(move || c(true, &|_, a| a.clone()));
    let c = change.clone();
    ui.on_changed(move || c(false, &|_, a| a.clone()));
    let c = change.clone();
    ui.on_search_section_move(move |from, to| c(false, &|w, a| search_choices::with_moved(w, a, from, to)));
    ui.on_search_sections_reset(move || change(false, &|_, _| home_rows::Arrangement::default()));
}

fn mock_discover_rows(app: &AppWindow) {
    let ui = app.global::<Prefs>();
    let app = app.as_weak();
    let change = move |rebuild: bool, f: &dyn Fn(&AppWindow, &home_rows::Arrangement, &[Service]) -> home_rows::Arrangement| {
        let app = app.unwrap();
        let st = app.global::<AppState>();
        let services = discover_services(&st);
        let new = DISCOVER_ROWS_SET.with_borrow(|a| f(&app, a, &services));
        discover_choices::show(&app, &new, &services, rebuild);
        DISCOVER_ROWS_SET.set(new);
        if st.get_lists_discovering() {
            set_my_discover(&st);
        }
    };
    let c = change.clone();
    ui.on_discover_rows_opened(move || c(true, &|_, a, _| a.clone()));
    let c = change.clone();
    ui.on_discover_row_show(move |pos, on| c(false, &|w, a, _| discover_choices::with_shown(w, a, pos, on)));
    let c = change.clone();
    ui.on_discover_row_move(move |from, to| c(false, &|w, a, services| discover_choices::with_moved(w, a, services, from, to)));
    ui.on_discover_rows_reset(move || change(false, &|_, _, _| home_rows::Arrangement::default()));
}

fn my_list_tabs(st: &AppState) {
    let not_anime = |rows: &[(&str, &str, &str, f32, bool)]| rows.iter().filter(|r| r.1 != "anime").count();
    let tabs = [
        ("Watching", LIST_WATCHING.len() + not_anime(SIMKL_WATCHING)),
        ("Planning", LIST_PLANNING.len() + not_anime(SIMKL_PLANNED)),
        ("Completed", 1318),
        ("Paused", 8),
        ("Dropped", 15),
    ];
    st.set_list_tabs(model(tabs.iter().map(|(name, n)| ListTab { name: s(name), count: *n as i32 }).collect()));
}

/// My list: anime from AniList with movies and shows from Simkl.
fn set_my_list(st: &AppState, tab: i32) {
    my_list_tabs(st);
    set_lists(st, tab);
    let anime = [st.get_lists_have(), st.get_lists_missing()].map(|m| {
        m.iter()
            .map(|mut c| {
                c.subtitle = format!("Anime · {}", c.subtitle).as_str().into();
                c
            })
            .collect::<Vec<_>>()
    });
    set_simkl_lists(st, tab, "all");
    let rest = [st.get_lists_have(), st.get_lists_missing()].map(|m| m.iter().filter(|c| !c.subtitle.contains("Anime")).collect::<Vec<_>>());
    // In turn, as "Last updated" would have them.
    let [have, missing] = [0, 1].map(|half: usize| {
        let (mut a, mut b) = (anime[half].iter().cloned(), rest[half].iter().cloned());
        let mut out = Vec::new();
        loop {
            let before = out.len();
            out.extend(a.next());
            out.extend(b.next());
            if out.len() == before {
                break out;
            }
        }
    });
    let total = have.len() + missing.len();
    st.set_lists_total(total as i32);
    st.set_lists_summary(s(&format!("mia on AniList and Simkl · {} of {total} in your library", have.len())));
    st.set_lists_have(model(have));
    st.set_lists_missing(model(missing));
}

/// My list's Discover: anime rows from AniList between Simkl's.
fn set_my_discover(st: &AppState) {
    set_simkl_discover(st);
    let simkl = st.get_lists_discover();
    set_discover(st, true);
    let anilist = st.get_lists_discover();
    // Which cards stand in for each row's.
    let from = |key: &str| match key {
        discover_rows::ANILIST_SEASON => (&anilist, 0),
        discover_rows::ANILIST_TRENDING => (&anilist, 1),
        discover_rows::ANILIST_FOR_YOU => (&anilist, 2),
        discover_rows::ANILIST_NEXT => (&anilist, 3),
        discover_rows::ANILIST_TOP => (&anilist, 4),
        discover_rows::SIMKL_MOVIES => (&simkl, 0),
        discover_rows::SIMKL_SHOWS => (&simkl, 1),
        discover_rows::SIMKL_FOR_YOU => (&simkl, 3),
        _ => (&simkl, 4),
    };
    let rows = DISCOVER_ROWS_SET.with_borrow(|a| {
        let on = discover_rows::ordered(a, &BOTH).into_iter().filter(|r| a.shows(r.key));
        on.map(|r| {
            let (rows, i) = from(r.key);
            let title = if r.key == discover_rows::ANILIST_SEASON { "This season · Fall 2026" } else { r.title };
            DiscoverRow { title: s(title), ..rows.row_data(i).unwrap() }
        })
        .collect::<Vec<_>>()
    });
    st.set_lists_discover_none(s(if rows.is_empty() { "Every row is turned off." } else { "" }));
    st.set_lists_discover(model(rows));
    let links = [("Summer 2026", "AniList"), ("Fall 2026", "AniList"), ("Winter 2027", "AniList"), ("Top rated anime", "AniList"), ("Top rated movies", "Simkl"), ("Popular movies", "Simkl"), ("Popular series", "Simkl")];
    st.set_lists_discover_links(model(links.iter().map(|(l, on)| DiscoverLink { text: s(l), key: s("all"), service: s(on) }).collect()));
    st.set_lists_discover_summary(s("Movies, series and anime"));
}

/// My list has only Simkl's titles.
fn simkl_only(st: &AppState) -> bool {
    st.get_simkl().connected && !st.get_anilist().connected
}

/// Simkl's Browse: `kind` 0 movies, 1 shows, 2 anime.
fn set_simkl_browse(st: &AppState, kind: i32) {
    set_browse(st, 0, 2024);
    let name = ["movies", "shows", "anime"][kind as usize];
    st.set_browse_service(s("Simkl"));
    st.set_browse_kind(kind);
    st.set_browse_dated(false);
    let searching = !st.get_browse_query().is_empty();
    st.set_browse_title_names_service(!searching);
    st.set_browse_title(if searching { s(["Movies", "Series", "Anime"][kind as usize]) } else { s(&format!("Trending {name} on Simkl")) });
    let m = st.get_browse_items();
    for i in 0..m.row_count() {
        let mut c = m.row_data(i).unwrap();
        c.list_id = s(&format!("sk:tv:{kind}{i}"));
        c.subtitle = s(&format!("20{:02}{}", 26 - i % 20, if i % 7 == 1 { " · Planning" } else { "" }));
        set_score(&mut c, i, true);
        c.own_score = s(if i % 7 == 1 { "9" } else { "" });
        m.set_row_data(i, c);
    }
}

/// Titles as AniList has them: very long, one letter, no cover, only told
/// apart at the end, and in other scripts.
const WORST_ANIME: &[(&str, &str)] = &[
    ("My Next Life as the Lighthouse Keeper's Third Apprentice: All Routes Lead to the Same Extremely Small Island, Season 2 Part 1", "2026 · TV · Upcoming · On Planning"),
    ("My Next Life as the Lighthouse Keeper's Third Apprentice: All Routes Lead to the Same Extremely Small Island, Season 2 Part 2", "2027 · Upcoming"),
    ("K", "2012 · 13 eps · Completed"),
    ("灯台守の三番弟子に転生したら島が小さすぎた件について", "2025 · 1 ep"),
    ("Unanswered//butterfly", ""),
    ("등대지기의 세 번째 제자", "1963 · 1,787 eps"),
];

/// Browse while `text` is searched for.
fn set_browse_search(st: &AppState, text: &str) {
    set_browse(st, 0, 0);
    st.set_browse_text(s(text));
    st.set_browse_query(s(text.trim()));
}

/// My list's search as the services answered it: `n` titles of every kind.
fn find_cards(from: usize, n: usize) -> Vec<Card> {
    let mut cards = browse_cards(0, 2024, from, n, true);
    for (i, c) in cards.iter_mut().enumerate() {
        let (kind, id) = [("Anime", "al:5"), ("Series", "sk:tv:"), ("Movie", "sk:movie:"), ("Anime movie", "al:7")][(from + i) % 4];
        c.list_id = s(&format!("{id}{}", from + i));
        c.subtitle = s(&format!("{kind} · 20{:02}{}", 26 - i % 20, if i % 7 == 1 { " · Completed" } else { "" }));
        c.own_score = s("");
        set_score(c, i, !kind.starts_with("Anime"));
    }
    cards
}

/// A row of the user's own titles.
fn find_own(n: usize) -> Vec<Card> {
    let lines = ["Watching · Ep 5 of 12", "Planning · 2026 · Airing", "Rewatching · S2 · Ep 3 of 24", "Completed · 2019", "Dropped · Watched 23 of 62"];
    let mut cards = browse_cards(1, 2020, 0, n, true);
    for (i, c) in cards.iter_mut().enumerate() {
        c.subtitle = s(lines[i % lines.len()]);
        c.list_add = s("");
        c.own_score = s(if i % 3 == 0 { "85" } else { "" });
    }
    cards
}

/// The row in the app's Search: only what the library lacks.
fn search_own(n: usize, worst: bool) -> Vec<Card> {
    let mut cards = find_own(n);
    for (i, c) in cards.iter_mut().enumerate() {
        c.kind = s("request");
        c.status = s(["missing", "requested", "missing"][i % 3]);
        if worst && let Some((title, _)) = WORST_ANIME.get(i) {
            c.title = s(title);
            c.has_image = i != 2;
        }
    }
    cards
}

/// AniList's and Simkl's titles in Search: "", "loading", "refreshing",
/// "error", "note", "refused", "more", "many" or "worst". With PREVIEW_MERGED they share
/// a section.
fn set_find(app: &AppWindow, state: &str) {
    let split = std::env::var("PREVIEW_MERGED").is_err();
    app.global::<Prefs>().set_search_split(split);
    let st = app.global::<AppState>();
    st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mara") });
    st.set_simkl(ServiceStatus { connected: true, busy: false, label: s("Signed in as mara") });
    let items = match state {
        "error" | "loading" => 0,
        "many" => 400,
        _ => 24,
    };
    let find = |place: &str, from: usize| {
        let cards = model(find_cards(from, items));
        if state == "worst" {
            for (i, (title, _)) in WORST_ANIME.iter().enumerate() {
                let mut c = cards.row_data(i).unwrap();
                c.title = s(title);
                c.has_image = i != 2;
                cards.set_row_data(i, c);
            }
        }
        FindSection {
            place: s(place),
            items: cards,
            loading: matches!(state, "loading" | "refreshing"),
            refreshing: state == "refreshing",
            more: state == "more",
            silent: s(&match state {
                "error" => place.replace(" and ", ","),
                "note" => "Simkl".to_owned(),
                _ => String::new(),
            }),
            trouble: s(if state == "refused" && place.starts_with("AniList") { "Couldn't load more from AniList. AniList answered with an error (500)." } else { "" }),
        }
    };
    let finds = if split { vec![find("AniList", 0), find("Simkl", 30)] } else { vec![find("AniList and Simkl", 0), FindSection::default()] };
    st.set_finds(model(finds));
}

/// A title the library lacks that isn't AniList's: `look` is "simkl", "film",
/// "seerr" (what Seerr knows, without Simkl) or "worst".
fn set_title(st: &AppState, title: &str, request: &str, look: &str) {
    set_anime(st, title, request, false);
    // Fix match is for titles of the library.
    st.set_match_available(false);
    let film = look == "film";
    let (seerr, worst) = (look == "seerr", look == "worst");
    let mut d = st.get_details();
    d.id = s("tv:900");
    d.kind = s("title");
    d.meta = s(match look {
        "film" => "2026 · Movie · PG-13 · 2 h 28 min · ★ 8.1",
        "seerr" => "2026 · Series · 3 seasons · ★ 7.9",
        "worst" => "1974 · Music video · Airing · TV-MA · 1204 episodes · ★ 10.0",
        _ => "2026 · Series · Airing · TV-14 · 24 episodes · ★ 8.4",
    });
    if worst {
        d.title = s("Ƨtarling Post: 風の谷のとても長い題名 and the Extraordinarily Unabridged Chronicle of the Lamplighters' Union, Part Two");
        d.overview = s("");
        d.has_poster = false;
        d.has_backdrop = false;
    }
    st.set_details(d);
    st.set_anime(Anime {
        id: s("tv:900"),
        stand: s(if worst { "Seasons 1 to 9, 11, 13, 15, 17 and 19 to 23 requested" } else { "Season 3 requested" }),
        service: s(if seerr { "Seerr" } else { "Simkl" }),
        other: s(if film || seerr { "" } else { "AniList" }),
        other_url: s("https://anilist.co/anime/900"),
        note: s(if worst { "Simkl has no entry of its own for this one. This is the closest." } else { "" }),
        trailer: s(if seerr || worst { "" } else { "https://example.com/trailer" }),
        url: s("https://example.com"),
        genres: if seerr { model(Vec::new()) } else { model(["Drama", "Fantasy", "Mystery"].map(s).to_vec()) },
        streams: if film { model(["Netflix", "Disney Plus"].map(|n| AnimeLink { name: s(n), url: s("https://example.com") }).to_vec()) } else { model(Vec::new()) },
        ..st.get_anime()
    });
    st.set_airing(Airing::default());
    if !film && request != "absent" {
        let stands: &[&str] = match request {
            "requested" => &["requested"; 5],
            "in-library" => &["in-library"; 5],
            "more" => &["in-library", "partial", "requested", "failed", "missing"],
            _ => &["missing"; 5],
        };
        let names = ["Season 1", "Season 2", "Season 3", "Season 4", "Season 5"];
        let season = |(i, status): (usize, &&str)| {
            let name = if worst { "Season 1: The Unabridged Ashes of the Lamplighters' Union" } else { names[i % 5] };
            let mut c = card(&format!("season:{}", i + 1), "request", name, if worst { "1,204 episodes · 1974" } else { "8 episodes · 2024" }, (!worst).then(|| poster(400 + i as u32)));
            c.status = s(status);
            c
        };
        st.set_title_seasons(model(stands.iter().cycle().take(if worst { 60 } else { 5 }).enumerate().map(season).collect()));
    }
    if !film {
        st.set_cast(model(Vec::new()));
    }
    st.set_tracker_lines(model(if seerr {
        Vec::new()
    } else {
        let (state, label) = match std::env::var("PREVIEW_ANIME_LISTS").as_deref() {
            _ if worst => ("watching", "Watching · 1187 of 1204"),
            Ok("one" | "none") => ("none", "Not on your list"),
            _ => ("planned", "Planning"),
        };
        vec![TrackerLine { service: s("Simkl"), state: s(state), label: s(label), id: s("sk:anime:1"), ..Default::default() }]
    }));
    set_plan(st);
    // Simkl only names the franchise of anime.
    let kept = |cards: ModelRc<Card>| {
        model(
            cards
                .iter()
                .map(|mut c| {
                    c.list_add = s("");
                    c.list_id = s("");
                    c.subtitle = c.subtitle.replace(" · On Planning", "").into();
                    if worst {
                        c.title = s("Ember Kite Brigade: The Unabridged Ashes of the Lamplighters' Union");
                        c.status = s("absent");
                        c.has_image = false;
                    }
                    c
                })
                .collect(),
        )
    };
    st.set_collection(if worst { kept(st.get_collection()) } else { model(Vec::new()) });
    st.set_similar(if seerr { model(Vec::new()) } else { kept(st.get_similar()) });
    let fact = |label: &str, value: &str| Fact { label: s(label), safe_value: s(value), value: s(value), ..Default::default() };
    st.set_facts(model(if film {
        vec![fact("Director", "Rosa Lindqvist"), fact("Released", "13 Mar 2026"), fact("Genres", "Adventure, Drama, Fantasy"), fact("Score on Simkl", "★ 8.1 · 41,207 votes")]
    } else if seerr {
        vec![fact("Network", "Northlight"), fact("First aired", "2 Apr 2024"), fact("Next episode", "S3 · E4 · Slack Water · Tue 29 Dec"), fact("Episodes", "3 seasons · 36 episodes"), fact("Genres", "Drama, Mystery"), fact("Score on TMDB", "★ 7.9")]
    } else if worst {
        vec![fact("Genres", "Action, Adventure, Comedy, Drama, Ecchi, Educational, Fantasy, Gag Humor, Gore, Harem, Historical, Isekai, Martial Arts"), fact("Score on Simkl", "★ 10.0 · 1 vote"), Fact { below: s("Raito Gādian Yunion · Очень длинное название · عنوان طويل جدا · The Lamplighters' Union"), ..fact("Also known as", "ライトガーディアン・ユニオン ザ・コンプリートストーリー") }]
    } else {
        vec![fact("Network", "Northlight"), fact("Aired", "Since 3 Oct 2026"), fact("Next episode", "S1 · E12 · Slack Water · Tue 29 Dec"), fact("Episode length", "52 min"), fact("Genres", "Adventure, Drama, Fantasy"), fact("Score on Simkl", "★ 8.4 · 1,850 votes"), fact("Also known as", "The Kites · Los cometas")]
    }));
}

/// A title that is on no list, by its first pill, offers Add to Planning.
fn set_plan(st: &AppState) {
    let mut a = st.get_anime();
    a.plan = s(if st.get_tracker_lines().row_data(0).is_some_and(|l| l.state == "none") { "add" } else { "" });
    st.set_anime(a);
}

fn set_anime(st: &AppState, title: &str, request: &str, worst: bool) {
    st.set_details(Details {
        id: s("al:900"),
        kind: s("anime"),
        title: s(title),
        meta: s("2026 · TV · Airing · 24 episodes · ★ 84"),
        overview: s("Every autumn the kites come down burning. Tamsin, the brigade's worst flyer, is the only one who can hear what they say before they hit the roofs.\nWhen the warnings stop, she and a disgraced signal officer follow the last string up through the weather to find out who has been cutting them. What they find has been flying a great deal longer than the town has been standing, and it remembers every name it was given."),
        poster: poster(61),
        has_poster: true,
        backdrop: backdrop(61),
        has_backdrop: true,
        ..Default::default()
    });
    st.set_anime(Anime {
        other: s("Simkl"),
        other_url: s("https://simkl.com/anime/900"),
        mal_url: s(if std::env::var("PREVIEW_ANIME_LISTS").is_ok_and(|v| v == "three") { "https://myanimelist.net/anime/900" } else { "" }),
        other_note: s(""),
        note: s(if std::env::var("PREVIEW_HOP_NOTE").is_ok() { "AniList splits this series into parts. This is the one you're at." } else { "" }),
        id: s("al:900"),
        service: s("AniList"),
        request: s(request),
        trailer: s("https://example.com/trailer"),
        url: s("https://anilist.co/anime/900"),
        library_id: s(if request == "in-library" { "s1" } else { "" }),
        library_kind: s("series"),
        genre_key: s("genre:"),
        genres: model(["Adventure", "Drama", "Fantasy", "Mystery", "Supernatural"].map(s).to_vec()),
        streams: model(["Crunchyroll", "Netflix", "HIDIVE", "Bilibili TV"].map(|n| AnimeLink { name: s(n), url: s("https://example.com") }).to_vec()),
        ..Default::default()
    });
    st.set_quality_badges(model(Vec::new()));
    st.set_ends_at(s(""));
    st.set_directors(s(""));
    st.set_writers(s(""));
    st.set_seasons(model(Vec::new()));
    st.set_episodes(model(Vec::new()));
    st.set_missing_seasons_label(s(""));
    st.set_rate_available(false);
    let line = |service: &str, id: &str, state: &str, label: &str| TrackerLine { service: s(service), state: s(state), label: s(label), id: s(id), ..Default::default() };
    // PREVIEW_ANIME_LISTS=one: only AniList is connected. "none": on neither's list.
    // "three": MyAnimeList too.
    st.set_tracker_lines(model(match std::env::var("PREVIEW_ANIME_LISTS").as_deref() {
        Ok("one") => vec![line("AniList", "al:154587", "none", "Not on your list")],
        Ok("none") => vec![line("AniList", "al:154587", "none", "Not on your list"), line("Simkl", "", "none", "Not on your list")],
        Ok("three") => vec![line("AniList", "al:154587", "watching", "Watching · 7 of 24"), line("MyAnimeList", "mal:154587", "watching", "Watching · 7 of 24"), line("Simkl", "sk:anime:1", "planned", "Planning")],
        _ => vec![line("AniList", "al:154587", "watching", "Watching · 7 of 24"), line("Simkl", "sk:anime:1", "planned", "Planning")],
    }));
    set_plan(st);
    st.set_airing(if worst {
        Airing { lead: s("Episodes 1121 and 1122 of 1122 air"), when: s("in 13 days"), at: s("19 Nov 18:30"), end: s("Ends around 30 Nov 2028"), soon: false }
    } else {
        Airing { lead: s("Episode 11 of 24 airs"), when: s("in 3 days"), at: s("Fri 17:30"), end: s("Ends 2 Apr"), soon: false }
    });
    let faces = [
        ("Tamsin Vael", "Aoi Hoshino"), ("Corporal Idris Fenn", "Ren Takeda"), ("The Oldest Kite", "Michiko Oda"), ("Pell", "Sora Minami"),
        ("Mayor Quillon", "Daichi Mori"), ("Nan Harrow", ""), ("Little Bracken", "Yui Kase"), ("The Signal", "Kaito Arai"), ("Oriel", "Hana Shima"),
    ];
    st.set_cast(model(
        faces
            .iter()
            .enumerate()
            .map(|(i, (name, voice))| CastMember {
                id: s(""),
                name: s(name),
                role: s(voice),
                initials: name.split(' ').filter_map(|w| w.chars().next()).take(2).collect::<String>().into(),
                image: headshot(i as u32 + 3),
                has_image: i != 5,
                ..Default::default()
            })
            .collect(),
    ));
    set_friends(st, false);
    let row = |from: u32, items: &[(&str, &str, bool, bool)]| -> Vec<Card> {
        items
            .iter()
            .enumerate()
            .map(|(i, (t, sub, lib, listed))| {
                let id = format!("{}{from}{i}", if *lib { "an" } else { "al:" });
                let mut c = card(&id, if *lib { "series" } else { "request" }, t, sub, Some(poster(from + i as u32)));
                c.status = s(if *lib { "in-library" } else { "missing" });
                c.list_add = s(if *listed { "" } else { "add" });
                if !sub.contains("2027") {
                    set_score(&mut c, i, false);
                    if *listed {
                        set_own_score(&mut c, i, false);
                    }
                }
                c.list_id = c.id.clone();
                c
            })
            .collect()
    };
    st.set_collection_name(s("Related"));
    st.set_collection_note(s(""));
    st.set_collection(model(row(300, &[
        ("Ember Kite", "Prequel · 2023 · Completed", true, true),
        ("Ember Kite Brigade: Ashes", "Sequel · 2027 · On Planning", false, true),
        ("Ember Kite: Lamp Oil", "Side story · 2024", false, false),
    ])));
    st.set_similar(model(row(320, &[
        ("Tidewater Saints", "2026 · Airing", false, false),
        ("The Long Thaw", "2021 · 26 eps", false, false),
        ("Oak and Ashfall", "2024 · 24 eps", true, false),
        ("Driftglass", "2022 · 13 eps", false, false),
        ("Starling Post", "2019 · 12 eps", false, false),
        ("Wren & Wolf", "2023 · 12 eps", false, false),
        ("Cinder Choir", "2024 · 24 eps", false, false),
        ("Midnight Rail", "2024 · 12 eps", false, false),
    ])));
    let fact = |label: &str, value: &str| Fact { label: s(label), safe_value: s(value), value: s(value), ..Default::default() };
    let based_on = source("Light novel", "85", "Hi no Tako Ryodan");
    st.set_based_on(based_on.clone());
    st.set_facts(model(vec![
        fact("Studio", "Halyard Animation"),
        fact("Season", "Fall 2026"),
        fact("Aired", "Since 3 Oct 2026"),
        fact("Episode length", "24 min"),
        fact("Based on", &based_on.line),
        fact("Score on AniList", "★ 84/100 · on 81,234 lists"),
        Fact { below: s("Hi no Tako Ryodan"), ..fact("Also known as", "火の凧旅団") },
        fact("Tags", "Found family, Coming of age, Military, Flight, Tragedy"),
    ]));
}

/// The toasts as in the app (`App::show_toast`), with buttons that do nothing.
mod preview_toasts {
    use std::cell::RefCell;
    use std::time::Duration;

    use slint::{ComponentHandle, Timer, TimerMode};

    use kuragari_core::messages::About;
    use kuragari_core::tracking::{Services, Told};
    use super::toasts::{Button, Toast, ToastKind, Toasts, ToldOf};
    use super::{AppState, AppWindow, toast_rows};

    const TICK: Duration = Duration::from_millis(100);
    const OFFER: Duration = Duration::from_secs(8);

    thread_local! {
        static UP: RefCell<Toasts<(), ()>> = RefCell::default();
        static CLOCK: Timer = Timer::default();
    }

    /// "Simkl+AniList:Marked watched"
    pub fn told(one: &str) -> Option<Told> {
        let (names, short) = one.split_once(':')?;
        let services = Services::of(|s| names.split('+').any(|n| n == s.name()));
        services.any().then(|| Told { services, short: short.into(), full: format!("{short} on {}", services.names()) })
    }

    /// See PREVIEW_TOAST at the top for how `text` begins.
    pub fn say(w: &AppWindow, text: &str) {
        let button = |label: &str| Some(Button { label: label.into(), action: (), commit: None });
        let action = || std::env::var("PREVIEW_TOAST_ACTION").unwrap_or_else(|_| "Try again".into());
        let (kind, button, undo, message) = if let Some(m) = text.strip_prefix("!!") {
            (ToastKind::Error, button(&action()), None, m)
        } else if let Some(m) = text.strip_prefix('!') {
            (ToastKind::Error, None, None, m)
        } else if let Some(m) = text.strip_prefix('?') {
            (ToastKind::Info, None, None, m)
        } else if let Some(m) = text.strip_prefix('^') {
            (ToastKind::Success, button("Undo"), Some(OFFER), m)
        } else {
            (ToastKind::Success, None, None, text)
        };
        let (message, told) = match message.strip_prefix('@').map(|m| m.split('|')) {
            Some(mut parts) => {
                let title = parts.next().unwrap_or_default().to_owned();
                let told: Vec<Told> = parts.filter_map(told).collect();
                let all = told.iter().map(|t| t.full.as_str()).collect::<Vec<_>>().join(" · ");
                (format!("{title}: {all}"), Some(ToldOf { title, told }))
            }
            None => (message.to_owned(), None),
        };
        let about = message.contains("Marked watched on").then(|| About::synced(vec![message.clone()]));
        UP.with_borrow_mut(|up| up.post(Toast { message, told, kind, button, undo, group: None, about }));
        show(w);
    }

    pub fn end(w: &AppWindow, number: i32) {
        UP.with_borrow_mut(|up| up.end(number as u64));
        show(w);
    }

    fn show(w: &AppWindow) {
        toast_rows::show(w, &UP.with_borrow(|up| up.shown()));
    }

    fn pass(w: &AppWindow, time: Duration) {
        let held = w.global::<AppState>().get_toasts_held();
        UP.with_borrow_mut(|up| up.pass(time, held, false));
        show(w);
    }

    pub fn init(w: &AppWindow) {
        let st = w.global::<AppState>();
        let weak = w.as_weak();
        st.on_toast_pressed(move |number| {
            eprintln!("toast-pressed: {number}");
            end(&weak.unwrap(), number);
        });
        let weak = w.as_weak();
        st.on_toast_dismissed(move |number| {
            eprintln!("toast-dismissed: {number}");
            end(&weak.unwrap(), number);
        });
        let weak = w.as_weak();
        st.on_toast_undo_pressed(move || {
            let offer = UP.with_borrow(|up| up.front_offer());
            eprintln!("toast-undo-pressed: {offer:?}");
            if let Some(number) = offer {
                end(&weak.unwrap(), number as i32);
            }
        });
        if let Ok(all) = std::env::var("PREVIEW_TOASTS") {
            for (after, text) in all.split(';').filter_map(|t| t.split_once(':')) {
                let (weak, text) = (w.as_weak(), text.to_owned());
                let after = Duration::from_millis(after.parse().expect("ms before the colon"));
                Timer::single_shot(after, move || say(&weak.unwrap(), &text));
            }
        }
        if let Ok(all) = std::env::var("PREVIEW_TOAST") {
            all.split(';').for_each(|text| say(w, text));
            if let Some(left) = std::env::var("PREVIEW_TOAST_LEFT").ok().and_then(|l| l.parse::<f32>().ok()) {
                pass(w, OFFER.mul_f32(1.0 - left));
            }
            return;
        }
        let weak = w.as_weak();
        CLOCK.with(|clock| {
            clock.start(TimerMode::Repeated, TICK, move || {
                if let Some(w) = weak.upgrade() {
                    pass(&w, TICK);
                }
            });
        });
    }
}

/// Shows `text` in the player where the jumps are told.
fn say_low(app: &AppWindow, text: &str) {
    let st = app.global::<AppState>();
    st.set_player_hud(text.into());
    st.set_player_hud_low(true);
    st.set_player_hud_seq(st.get_player_hud_seq() + 1);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let screen = args.next().unwrap_or_else(|| "home".into());
    let size = args.next().unwrap_or_else(|| "1440x900".into());
    let (w, h) = size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))
        .unwrap_or((1440.0, 900.0));

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .require_opengl()
        .select()?;

    if screen == "startup-error" {
        let w = StartupError::new()?;
        w.set_message(s("rfin is Kuragari's old version, and it's still open. Quit it, then start Kuragari again."));
        w.on_dismissed(|| {
            let _ = slint::quit_event_loop();
        });
        w.run()?;
        return Ok(());
    }

    let app = AppWindow::new()?;
    app.window().set_size(slint::LogicalSize::new(w, h));
    mouse::init(&app, || ());
    ring::init(&app);
    card_blocks::init(&app);
    let st = app.global::<AppState>();

    // Common data
    st.set_user_name(s("mara"));
    st.set_server_name(s("Living Room"));
    st.set_server_url(s("https://media.example.net"));
    st.set_server_address(s("https://media.example.net"));
    st.set_username(s("mara"));
    st.set_libraries(model(vec![
        Library { id: s("lib-movies"), name: s("Movies"), kind: s("movies") },
        Library { id: s("lib-shows"), name: s("Shows"), kind: s("tvshows") },
        Library { id: s("lib-anime"), name: s("Anime"), kind: s("tvshows") },
        Library { id: s("lib-col"), name: s("Collections"), kind: s("boxsets") },
    ]));
    let heroes = vec![
        Hero {
            id: s("c0"),
            kind: s("episode"),
            title: s("Meridian"),
            meta: s("S2 · E5 · Low Water · 24 min left"),
            safe_meta: s("S2 · E5 · Low Water · 24 min left"),
            backdrop_blurred: Default::default(),
            wash: Default::default(),
            wash_edge: Default::default(),
            overview: s("The tide goes out further than anyone has seen in years, and something old is left on the sand. Mara and the ferry crew argue over who gets to look first."),
            backdrop: backdrop(1),
            has_backdrop: true,
            poster: poster(3),
            has_poster: true,
            progress: 0.62,
        },
        Hero {
            id: s("c1"),
            kind: s("movie"),
            title: s("The Long Dusk"),
            meta: s("2021 · 1 h 12 min left"),
            safe_meta: s("2021 · 1 h 12 min left"),
            backdrop_blurred: Default::default(),
            wash: Default::default(),
            wash_edge: Default::default(),
            overview: s("A night-shift surveyor maps a valley that seems to grow a little every evening."),
            backdrop: backdrop(2),
            has_backdrop: true,
            poster: poster(5),
            has_poster: true,
            progress: 0.28,
        },
        Hero {
            id: s("c2"),
            kind: s("episode"),
            title: s("Foxglove"),
            meta: s("S1 · E3 · The Garden Wall · 12 min left"),
            safe_meta: s("S1 · E3 · The Garden Wall · 12 min left"),
            backdrop_blurred: Default::default(),
            wash: Default::default(),
            wash_edge: Default::default(),
            overview: s("Iris finds the gate to the walled garden unlocked for the first time since spring."),
            backdrop: backdrop(4),
            has_backdrop: true,
            poster: poster(7),
            has_poster: true,
            progress: 0.81,
        },
    ];
    st.set_has_hero(true);
    st.set_hero(heroes[0].clone());
    set_heroes(&st, heroes);
    let continue_row = continue_cards();
    st.set_home_rows(model(vec![
        HomeRow { key: s("continue"), title: s("Continue Watching"), wide: true, cards: model(continue_row), ..Default::default() },
        HomeRow { key: s("next-up"), title: s("Next Up"), wide: true, cards: model(next_up_cards()), ..Default::default() },
        HomeRow { key: s("airing"), title: s("Airing this week"), wide: false, cards: model(airing_cards(9)), ..Default::default() },
        HomeRow { key: s("favourites"), title: s("Favourites"), wide: false, cards: model(favourite_cards()), ..Default::default() },
        HomeRow { key: s("latest:lib-movies"), title: s("Recently Added in Movies"), wide: false, cards: model(movie_cards(14, 0)), ..Default::default() },
        HomeRow { key: s("latest:lib-shows"), title: s("Recently Added in Shows"), wide: false, cards: model(show_cards(20)), ..Default::default() },
    ]));
    st.set_library_title(s("Movies"));
    st.set_current_library_id(s("lib-movies"));
    st.set_library_items(model(movie_cards(24, 0)));
    st.set_library_has_more(true);
    set_details_tinted(&st, movie_details("m5", false));
    set_details_extras(&st, false);
    st.set_seasons(model(Vec::new()));
    st.set_seerr_enabled(true);
    st.set_discover_rows(model(discover_rows()));
    st.set_audio_tracks(model(tracks(&["English · E-AC3 5.1", "English · AAC Stereo · Commentary", "Japanese · AAC 2.0"], 0, false)));
    st.set_subtitle_tracks(model(tracks(&["English · SRT", "!English · PGS", "English · SDH · PGS", "Spanish · ASS", "Japanese · SRT"], 0, true)));
    st.set_track_summary(s("English · English subtitles"));
    // PREVIEW_TRACKS=worst: forced tracks with awkward names, and many of them.
    if std::env::var("PREVIEW_TRACKS").as_deref() == Ok("worst") {
        let long = "!Portuguese · Letreiros, canções e diálogos em outros idiomas (edição do colecionador) · PGS · External";
        let mut subs = vec!["!Track 1", long, "!Japanese · 看板・歌詞のみ（強制字幕）完全版コレクターズエディション · ASS", "!ABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMNOPQRSTUVWXYZ"];
        subs.extend(["!English · SRT · External"; 40]);
        st.set_audio_tracks(model(tracks(&["!Japanese · Director's commentary with the whole cast · TrueHD 7.1", "!English · AAC 2.0"], 0, false)));
        st.set_subtitle_tracks(model(tracks(&subs, 1, true)));
    }
    // PREVIEW_TRACKS=few: the short lists most files have; one: the least there can be.
    if std::env::var("PREVIEW_TRACKS").as_deref() == Ok("few") {
        st.set_audio_tracks(model(tracks(&["German · DTS 2.0", "Japanese · DTS 2.0"], 1, false)));
        st.set_subtitle_tracks(model(tracks(&["!German · PGS", "German · PGS"], 1, true)));
    }
    if std::env::var("PREVIEW_TRACKS").as_deref() == Ok("one") {
        st.set_audio_tracks(model(tracks(&["Track 1"], 0, false)));
        st.set_subtitle_tracks(model(Vec::new()));
    }
    st.set_chapters(model(vec![
        Chapter { time: 0.0, title: s("Opening") },
        Chapter { time: 95.0, title: s("Part A") },
        Chapter { time: 1310.0, title: s("Part B") },
        Chapter { time: 2600.0, title: s("Ending") },
        Chapter { time: 2690.0, title: s("Preview") },
    ]));
    let named = |list: &[(f32, &str)]| model(list.iter().map(|&(time, title)| Chapter { time, title: s(title) }).collect::<Vec<_>>());
    match std::env::var("PREVIEW_CHAPTERS").as_deref() {
        Ok("numbered") => st.set_chapters(named(&[(0.0, "Chapter 01"), (75.0, "Chapter 02"), (171.0, "Chapter 03"), (190.0, "Chapter 04")])),
        Ok("worst") => st.set_chapters(named(&[
            (0.0, "M"),
            (171.0, "Previously, on the long and winding road to the harbour at the end of the world, told by those who stayed behind"),
            (1700.0, "第3章 港の灯りと、遠い夏の約束"),
        ])),
        _ => {}
    }
    st.set_volume(80.0);
    st.set_simkl(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
    st.set_anilist(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
    st.set_mal(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
    st.set_seerr(ServiceStatus { connected: true, busy: false, label: s("Connected to requests.example.net") });
    st.set_seerr_url(s("https://requests.example.net"));
    st.set_sync_status(s("2 updates waiting to sync"));
    // PREVIEW_OWN_APP=1: a build without its own Simkl / AniList apps, so
    // Settings shows the steps for registering one. Any other value is also
    // typed in as the AniList client ID.
    let own_app = std::env::var("PREVIEW_OWN_APP").ok();
    let has_app = own_app.is_none();
    // PREVIEW_SIMKL_V1=1 (settings-connected): signed in the old way.
    st.set_simkl_v1(std::env::var("PREVIEW_SIMKL_V1").is_ok());
    if let Some(id) = own_app.filter(|v| v != "1") {
        st.set_anilist_client_id(s(&id));
    }
    st.set_simkl_has_app(has_app);
    st.set_anilist_has_app(has_app);
    app.global::<Prefs>().set_download_dir_default(s("~/Videos/Kuragari"));
    app.global::<Prefs>().set_sub_lang_label(s("English"));
    settings_index::wire(&app);
    // PREVIEW_IMPORT=one, many, worst (a long file name, all there is to say)
    // or error (another file): a settings file was picked (settings, Advanced).
    // Import… and Cancel work.
    let picked = |app: &AppWindow, mode: &str| {
        let (changes, note) = match mode {
            "one" => (1, "kuragari-settings-2026-12-23.json changes 1 setting."),
            "worst" => (
                112,
                "kuragari-settings-living-room-before-reinstalling-everything_final (2).json changes 112 settings, including when watched downloads are deleted. Its mpv options: deband=yes, video-sync=display-resample. Left out, as a file can do harm with them: input-commands, script, scripts-append, glsl-shaders, log-file. You can add them yourself under mpv options. 14 settings in it can't be used here and stay as now.",
            ),
            "error" => (0, "Meridian.S01E02.metadata.json isn't a Kuragari settings file."),
            _ => (12, "kuragari-settings-2026-12-23.json changes 12 settings. Its mpv options: deband=yes."),
        };
        let p = app.global::<Prefs>();
        p.set_import_changes(changes);
        p.set_import_note(s(note));
        p.set_import_failed(mode == "error");
    };
    if let Ok(mode) = std::env::var("PREVIEW_IMPORT") {
        picked(&app, &mode);
    }
    let weak = app.as_weak();
    app.global::<Prefs>().on_pick_import(move || {
        if let Some(app) = weak.upgrade() {
            picked(&app, "many");
        }
    });
    let answered = |app: &slint::Weak<AppWindow>| {
        let weak = app.clone();
        move || {
            if let Some(app) = weak.upgrade() {
                app.global::<Prefs>().set_import_changes(0);
                app.global::<Prefs>().set_import_note(s(""));
            }
        }
    };
    app.global::<Prefs>().on_cancel_import(answered(&app.as_weak()));
    app.global::<Prefs>().on_import_settings(answered(&app.as_weak()));
    // PREVIEW_SHORTCUTS=1 opens the keyboard shortcuts sheet (over any screen).
    if std::env::var("PREVIEW_SHORTCUTS").is_ok() {
        app.global::<KeysSheet>().set_open(true);
    }
    // PREVIEW_SETTINGS_SEARCH=<text> types into Settings' search field;
    // PREVIEW_SETTINGS_JUMP=<section>:<title> (Seerr:Seerr) jumps to a setting after
    // 600 ms (it stays lit for the screenshot: SHOT_WAIT ~1).
    if let Ok(q) = std::env::var("PREVIEW_SETTINGS_SEARCH") {
        app.global::<SettingsSearch>().set_query(q.into());
    }
    if let Ok(j) = std::env::var("PREVIEW_SETTINGS_JUMP")
        && let Some((sec, title)) = j.split_once(':')
    {
        let sec = settings_section(sec);
        let title = SharedString::from(title);
        let weak = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
            if let Some(app) = weak.upgrade() {
                app.global::<SettingsSearch>().invoke_open(sec, title.clone());
            }
        });
    }
    // PREVIEW_REDUCE_MOTION=1: Settings > Appearance > Reduce motion on.
    if std::env::var("PREVIEW_REDUCE_MOTION").is_ok() {
        app.global::<Prefs>().set_reduce_motion(true);
    }
    // PREVIEW_HIDE_SPOILERS=1: Settings > Appearance > Hide spoilers on.
    if std::env::var("PREVIEW_HIDE_SPOILERS").is_ok() {
        app.global::<Prefs>().set_hide_spoilers(true);
    }
    // PREVIEW_SEERR_SEARCH_OFF=1: Settings > Seerr > Show Seerr results in search off.
    if std::env::var("PREVIEW_SEERR_SEARCH_OFF").is_ok() {
        app.global::<Prefs>().set_seerr_in_search(false);
    }
    st.set_can_go_back(false);

    let series_mode = Rc::new(RefCell::new(false));
    let set_series = {
        let app = app.as_weak();
        move |on: bool| {
            let app = app.unwrap();
            let st = app.global::<AppState>();
            if on {
                set_details_tinted(&st, series_details());
                set_details_extras(&st, true);
                st.set_seasons(model(vec![
                    Season { id: s("se1"), name: s("Season 1"), number: 1, played: true, unplayed: 0 },
                    Season { id: s("se2"), name: s("Season 2"), number: 2, played: false, unplayed: 4 },
                    Season { id: s("se3"), name: s("Season 3"), number: 3, played: false, unplayed: 10 },
                    Season { id: s("se4"), name: s("Season 4"), number: 4, played: false, unplayed: 8 },
                    Season { id: s("sp"), name: s("Specials"), number: 0, played: false, unplayed: 3 },
                ]));
                st.set_selected_season(1);
                if let Some(seasons) = other_seasons() {
                    st.set_selected_season(seasons.len().min(2) as i32 - 1);
                    st.set_seasons(model(seasons));
                }
                set_season(&st, preview_items().map_or_else(|| episodes(1), many_episodes));
                set_season_downloads(&st);
            } else {
                set_details_tinted(&st, movie_details("m5", false));
                set_details_extras(&st, false);
                st.set_seasons(model(Vec::new()));
                st.set_episodes(model(Vec::new()));
            }
        }
    };

    // Filter-and-sort menus with mock genres and years. Picks change the
    // menus; the library's Watched and title order also change the grid.
    let menus = Rc::new(RefCell::new([
        filters::library_menu(
            filters::LibraryShape::default(),
            &["Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary", "Drama", "Family", "Fantasy", "History", "Horror", "Mystery", "Romance", "Science Fiction", "Thriller", "War", "Western"]
                .map(String::from),
            &(1968..=2024).collect::<Vec<_>>(),
        ),
        filters::search_menu(std::env::var("PREVIEW_SEERR_SEARCH_OFF").is_err()),
        filters::downloads_menu(),
        filters::calendar_menu(),
        filters::lists_menu(screen.starts_with("mylist") || screen.starts_with("lists-simkl"), screen.starts_with("mylist")),
        if screen.starts_with("browse-simkl") {
            filters::simkl_browse_menu(1, (1920..=2027).rev(), screen.contains("-search"))
        } else {
            filters::browse_menu((1960..=2027).rev(), screen.starts_with("browse-search"))
        },
    ]));
    if screen.ends_with("-filtered") {
        let mut m = menus.borrow_mut();
        m[0].toggle(0, 1);
        m[0].toggle(1, 1);
        m[0].toggle(2, 1);
        m[0].toggle(3, 6);
        m[0].toggle(3, 13);
        m[2].toggle(1, 1);
        m[1].toggle(1, 1);
        m[3].toggle(1, 2);
        m[5].toggle(2, 0);
        m[5].toggle(3, 3);
        m[5].toggle(3, 10);
    }
    if screen == "library-many" {
        // More picks than the bar has room for.
        let mut m = menus.borrow_mut();
        m[0].toggle(1, 1);
        for c in [2, 4, 6, 8, 10, 13] {
            m[0].toggle(3, c);
        }
    }
    if screen == "lists-missing" {
        // Not in your library, by title.
        let mut m = menus.borrow_mut();
        m[4].toggle(1, 2);
        m[4].toggle(0, 1);
    }
    if screen == "lists-simkl-anime" || screen == "lists-simkl-none" {
        // Only anime; or only movies, on a list without any.
        let mut m = menus.borrow_mut();
        m[4].toggle(2, if screen == "lists-simkl-anime" { 3 } else { 1 });
    }
    if screen == "calendar-empty" {
        // Movies that air: nothing this week.
        let mut m = menus.borrow_mut();
        m[3].toggle(2, 2);
        m[3].toggle(3, 0);
    }
    let show_menus = {
        let app = app.as_weak();
        let menus = menus.clone();
        move |refresh: bool| {
            let app_w = app.clone();
            let app = app.unwrap();
            let st = app.global::<AppState>();
            let m = menus.borrow();
            st.set_library_filters(m[0].to_ui());
            st.set_library_filter_label(m[0].sort_label("sort").into());
            st.set_library_by_title(m[0].sort("sort").0 == "title");
            st.set_library_filter_active(m[0].active() as i32);
            st.set_library_filter_summary(m[0].summary().into());
            let tokens: Vec<FilterToken> = m[0]
                .tokens()
                .into_iter()
                .map(|(g, c, label)| FilterToken { label: label.into(), group: g as i32, choice: c as i32 })
                .collect();
            st.set_library_filter_picks(tokens.len() as i32);
            st.set_library_last_pick(tokens.last().cloned().unwrap_or_default());
            st.set_library_filter_tokens(model(tokens));
            st.set_search_filters(m[1].to_ui());
            st.set_search_filter_active(m[1].active() as i32);
            st.set_downloads_filters(m[2].to_ui());
            st.set_downloads_filter_label(m[2].label("sort").into());
            st.set_downloads_filter_active(m[2].active() as i32);
            if let Some(t) = m[2].tokens_ui(&st.get_downloads_filter_tokens()) {
                st.set_downloads_filter_tokens(t);
            }
            st.set_calendar_filters(m[3].to_ui());
            st.set_calendar_filter_label(m[3].label("sort").into());
            st.set_calendar_filter_active(m[3].active() as i32);
            if let Some(t) = m[3].tokens_ui(&st.get_calendar_filter_tokens()) {
                st.set_calendar_filter_tokens(t);
            }
            st.set_lists_filters(m[4].to_ui());
            st.set_lists_filter_label(m[4].label("sort").into());
            if let Some(t) = m[4].tokens_ui(&st.get_lists_filter_tokens()) {
                st.set_lists_filter_tokens(t);
            }
            let show = m[4].one("show");
            st.set_lists_filter(match show { "have" => 1, "missing" => 2, _ => 0 });
            if simkl_only(&st) && st.get_list_tabs().row_count() > 1 {
                set_simkl_lists(&st, st.get_lists_tab(), m[4].one("type"));
            }
            st.set_browse_filters(m[5].to_ui());
            st.set_browse_filter_label(m[5].label("sort").into());
            st.set_browse_filter_active(m[5].active() as i32);
            if let Some(t) = m[5].tokens_ui(&st.get_browse_filter_tokens()) {
                st.set_browse_filter_tokens(t);
            }
            st.set_browse_summary(m[5].summary().into());
            if st.get_screen() == Screen::Calendar && st.get_calendar_weeks().iter().next().is_some() {
                with_calendar(|c| {
                    c.menu = m[3].clone();
                    if let Some(first) = c.timeline.weeks.first().map(|w| w.start) {
                        let counts = calendar_counts(c, first, c.timeline.weeks.len() as i32);
                        c.timeline.recount(counts);
                    }
                });
                calendar_show(&app, Some(false));
            }
            let mut cards = movie_cards(24, 0);
            match m[0].one("watched") {
                "unwatched" => cards.retain(|c| !c.played),
                "watched" => cards.retain(|c| c.played),
                "progress" => cards.retain(|c| c.progress > 0.0),
                _ => {}
            }
            if m[0].one("show") == "favourites" {
                cards.retain(|c| c.favourite);
            }
            if m[0].one("sort") == "title" {
                cards.sort_by_key(|c| c.title.to_lowercase());
                if m[0].sort("sort").1 {
                    cards.reverse();
                }
            }
            let (count, end) = if m[0].active() > 0 {
                (format!("{} of 312", cards.len()), format!("{} of 312 movies", cards.len()))
            } else {
                ("312".to_string(), "312 movies".to_string())
            };
            st.set_library_count(count.into());
            st.set_library_end_note(end.into());
            if !refresh || st.get_library_items().row_count() == 0 {
                st.set_library_items(model(cards));
                return;
            }
            // Like the app: the old posters stay, dimmed, until the new
            // page "arrives".
            st.set_library_refreshing(true);
            st.set_library_loading(true);
            slint::Timer::single_shot(std::time::Duration::from_millis(450), move || {
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                st.set_library_loading(false);
                st.set_library_refreshing(false);
                st.set_library_items(model(cards));
            });
        }
    };
    show_menus(false);
    {
        let menus = menus.clone();
        let show = show_menus.clone();
        st.on_tags_fit(|tokens, width| filters::tags_fit(&tokens, width));
        let w = app.as_weak();
        st.on_filter_toggled(move |screen, g, c| {
            if screen == "episodes" {
                return filter_season(&w.unwrap(), |m| m.toggle(g as usize, c as usize));
            }
            let i = match screen.as_str() { "library" => 0, "search" => 1, "calendar" => 3, "lists" => 4, "browse" => 5, _ => 2 };
            if menus.borrow_mut()[i].toggle(g as usize, c as usize) {
                show(true);
            }
        });
    }
    {
        let menus = menus.clone();
        let show = show_menus.clone();
        let w = app.as_weak();
        st.on_filter_direction(move |screen, g, d| {
            if screen == "episodes" {
                return filter_season(&w.unwrap(), |m| m.set_direction(g as usize, d));
            }
            let i = match screen.as_str() { "library" => 0, "search" => 1, "calendar" => 3, "lists" => 4, "browse" => 5, _ => 2 };
            if menus.borrow_mut()[i].set_direction(g as usize, d) {
                show(true);
            }
        });
    }
    {
        let menus = menus.clone();
        let show = show_menus.clone();
        st.on_lists_show_all(move || {
            let mut m = menus.borrow_mut();
            m[4].pick("show", "all");
            m[4].pick("type", "all");
            drop(m);
            show(true);
        });
    }
    {
        let menus = menus.clone();
        let show = show_menus.clone();
        let w = app.as_weak();
        st.on_filter_reset(move |screen| {
            if screen == "episodes" {
                return filter_season(&w.unwrap(), |m| m.reset());
            }
            let i = match screen.as_str() { "library" => 0, "search" => 1, "calendar" => 3, "lists" => 4, "browse" => 5, _ => 2 };
            if menus.borrow_mut()[i].reset() {
                show(true);
            }
        });
    }

    // Screen selection
    let mut screen_enum = Screen::Home;
    match screen.as_str() {
        "signin" | "signin-error" | "signin-busy" => {
            screen_enum = Screen::Signin;
            st.set_server_url(s(""));
            st.set_username(s(""));
            if screen == "signin-error" {
                st.set_server_url(s("https://media.example.net"));
                st.set_username(s("mara"));
                st.set_password(s("hunter22"));
                st.set_signin_error(s("Wrong username or password."));
                st.set_signin_error_field(s("password"));
                st.set_signin_attempts(1);
            }
            if screen == "signin-busy" {
                st.set_server_url(s("https://media.example.net"));
                st.set_username(s("mara"));
                st.set_password(s("hunter22"));
                st.set_signin_busy(true);
            }
        }
        "home" => {}
        "home-loading" => st.set_home_loading(true),
        // Nothing started: the banner shows Next Up over the first episode's
        // own still, and an episode was just added (for Hide spoilers).
        "home-nextup" => {
            let mut hero = st.get_heroes().row_data(0).unwrap();
            hero.meta = s("S2 · E6 · Slack Tide");
            hero.safe_meta = s("S2 · E6");
            hero.progress = 0.0;
            hero.backdrop = thumb(7);
            hero.backdrop_blurred = images::blurred(&thumb(7));
            set_heroes(&st, vec![hero]);
            let mut added = show_cards(20);
            added.insert(0, card("e2-5", "episode", "Slack Tide", "Meridian · S2 · E6", Some(thumb(7))));
            added[0].safe_title = s("Meridian");
            added[0].safe_subtitle = s("S2 · E6");
            st.set_home_rows(model(vec![
                HomeRow { key: s("next-up"), title: s("Next Up"), wide: true, cards: model(next_up_cards()), ..Default::default() },
                HomeRow { key: s("latest:lib-shows"), title: s("Recently Added in Shows"), wide: false, cards: model(added), ..Default::default() },
            ]));
        }
        // Nothing to go on with: the banner shows new titles.
        "home-new" => {
            let mut hero = st.get_heroes().row_data(1).unwrap();
            hero.meta = s("2021 · 2 h 4 min");
            hero.safe_meta = hero.meta.clone();
            hero.progress = 0.0;
            let mut show = hero.clone();
            show.id = s("s2");
            show.kind = s("series");
            show.title = s("Foxglove");
            show.meta = s("2024 · Drama, Mystery");
            show.safe_meta = s("2024 · Drama, Mystery");
            show.backdrop = backdrop(4);
            st.set_hero(hero.clone());
            set_heroes(&st, vec![hero, show]);
            st.set_home_rows(model(vec![
                HomeRow { key: s("latest:lib-movies"), title: s("Recently Added in Movies"), wide: false, cards: model(movie_cards(14, 0)), ..Default::default() },
                HomeRow { key: s("latest:lib-shows"), title: s("Recently Added in Shows"), wide: false, cards: model(show_cards(20)), ..Default::default() },
            ]));
        }
        "home-empty" => {
            st.set_has_hero(false);
            st.set_home_rows(model(Vec::new()));
        }
        "home-error" => {
            st.set_has_hero(false);
            st.set_home_rows(model(Vec::new()));
            st.set_home_error(s("Living Room can't be reached. Check that the server is running and this computer is online."));
        }
        "library" | "library-filtered" | "library-many" => {
            screen_enum = Screen::Library;
            st.set_can_go_back(true);
        }
        "library-nomatch" => {
            screen_enum = Screen::Library;
            st.set_can_go_back(true);
            {
                let mut m = menus.borrow_mut();
                m[0].toggle(1, 1);
                m[0].toggle(4, 3);
            }
            show_menus(false);
            st.set_library_items(model(Vec::new()));
            st.set_library_has_more(false);
            st.set_library_end_note(s(""));
            st.set_library_count(s("0 of 312"));
        }
        "library-stale" => {
            screen_enum = Screen::Library;
            st.set_library_has_more(false);
            st.set_library_stale(true);
            st.set_library_error(s("Living Room can't be reached. Check that the server is running and this computer is online."));
        }
        "library-end" => {
            screen_enum = Screen::Library;
            st.set_library_has_more(false);
        }
        "library-loading" => {
            screen_enum = Screen::Library;
            st.set_library_items(model(Vec::new()));
            st.set_library_loading(true);
        }
        "details" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
        }
        "details-series" | "details-airing-soon" | "downloads-show" | "downloads-show-offline" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            *series_mode.borrow_mut() = true;
            set_series(true);
            // PREVIEW_DOWNLOADS=none: nothing of the series is downloaded.
            if std::env::var("PREVIEW_DOWNLOADS").as_deref() == Ok("none") {
                change_episodes(&st, |_| true, |e| (e.download_state, e.download_status, e.download_size) = (s(""), s(""), s("")));
            } else {
                let offline = screen.ends_with("offline");
                open_show(&st, offline);
                st.set_offline(offline);
            }
        }
        // An unwatched episode's own page (its poster is its still).
        "details-episode-page" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_details(Details {
                id: s("e2-4"),
                kind: s("episode"),
                title: s("Undercurrent"),
                subtitle: s("Meridian"),
                meta: s("S2 · E5 · 2020 · 48 min"),
                poster: thumb(7),
                wide: true,
                before: s("e2-3"),
                after: s("e2-5"),
                backdrop: backdrop(1),
                progress: 0.0,
                progress_label: s(""),
                play_label: s("Play"),
                can_restart: false,
                download_state: s(""),
                ..movie_details("e2-4", false)
            });
        }
        "details-episode" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            *series_mode.borrow_mut() = true;
            set_series(true);
            // As the app: known once the page is up.
            let app_w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(100), move || {
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                st.set_episode_target(s(&preview_episode()));
                show_season(&st, false);
            });
        }
        "person" | "person-loading" | "person-error" | "person-empty" | "person-seerr-error" | "person-noseerr"
        | "person-worst" => {
            let mut who = cast(false).swap_remove(0);
            if screen == "person-worst" {
                who.name = s("Aleksandra Wilhelmina Konstantinopoulou-Featherstonehaugh 渡辺 真理子 von und zu Hohenlohe");
                who.initials = s("AH");
                who.has_image = false;
            }
            set_person(&st, &who);
            let empty = || model(Vec::<Card>::new());
            match screen.as_str() {
                "person-loading" | "person-error" => {
                    st.set_person_library(empty());
                    st.set_person_missing(empty());
                    let mut p = st.get_person();
                    p.meta = s("");
                    p.overview = s("");
                    st.set_person(p);
                    if screen == "person-loading" {
                        st.set_person_loading(true);
                        st.set_person_missing_loading(true);
                    } else {
                        st.set_person_error(s("Your Jellyfin server didn't answer. Check that it's on, then try again."));
                    }
                }
                "person-empty" => {
                    st.set_person_library(empty());
                    st.set_person_missing(empty());
                    let mut p = st.get_person();
                    p.meta = s("");
                    p.overview = s("");
                    st.set_person(p);
                }
                "person-seerr-error" => {
                    st.set_person_missing(empty());
                    st.set_person_missing_note(s("Seerr didn't answer, so titles you don't have aren't shown."));
                    st.set_person_missing_failed(true);
                }
                "person-noseerr" => st.set_person_missing(empty()),
                "person-worst" => {
                    let mut p = st.get_person();
                    p.meta = s("Born 29 Feb 1904 – died 31 Dec 1999 (95) · Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogogoch, Wales, United Kingdom");
                    p.overview = s(&"A very long life story that goes on well past the few lines the page has room for. ".repeat(20));
                    st.set_person(p);
                    let long = |mut c: Card| {
                        c.title = s("The Extraordinarily Long and Winding Title of a Film Nobody Could Fit on a Poster 進撃の巨人");
                        c.subtitle = s("1998 · Second Assistant to the Undersecretary of Maritime Affairs (voice)");
                        c
                    };
                    // 300 titles sharing 12 posters, which are slow to draw.
                    let some = movie_cards(12, 0);
                    let mut library: Vec<Card> = (0..300)
                        .map(|i| {
                            let mut c = some[i % some.len()].clone();
                            c.id = s(&format!("m{i}"));
                            c
                        })
                        .collect();
                    library[0] = long(library[0].clone());
                    library[3].unplayed_count = 12345;
                    st.set_person_library(model(library));
                    let art: Vec<Image> = (0..12).map(poster).collect();
                    let mut missing: Vec<Card> = (0..60)
                        .map(|i| {
                            let mut c = card(&format!("{}", 900 + i), "request", "زمن الخوف", "2004 · نور", Some(art[i % art.len()].clone()));
                            c.status = s(["missing", "requested", "pending"][i % 3]);
                            c
                        })
                        .collect();
                    missing[0] = long(missing[0].clone());
                    st.set_person_missing(model(missing));
                    st.set_person_missing_capped(true);
                }
                _ => {}
            }
            st.set_can_go_back(true);
            screen_enum = Screen::Person;
        }
        "details-loading" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_details_loading(true);
        }
        // A series while it loads: season and episode placeholders too.
        "details-series-loading" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_details(Details { id: s("s1"), kind: s("series"), ..Default::default() });
            st.set_details_loading(true);
        }
        // The page couldn't load: Try again (loads it after a beat) and Back.
        "details-error" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_details(Details { id: s("m5"), ..Default::default() });
            st.set_details_error(s("Living Room can't be reached. Check that the server is running and this computer is online."));
        }
        // Without the server, and not downloaded: a film and a show opened before,
        // a season that wasn't, and a film that only the library's list told of.
        "details-away" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_offline(true);
            st.set_details(Details { progress: 0.0, download_state: s(""), can_restart: false, ..movie_details("m5", true) });
        }
        "details-series-away" | "details-season-away" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            *series_mode.borrow_mut() = true;
            set_series(true);
            st.set_offline(true);
            change_episodes(&st, |_| true, |e| (e.download_state, e.download_status, e.download_size) = (s(""), s(""), s("")));
            st.set_details(Details { download_state: s(""), ..st.get_details() });
            if screen == "details-season-away" {
                st.set_episodes(model(Vec::new()));
                st.set_episodes_rest(s(kuragari_core::away::REST));
            }
        }
        "details-unseen" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_offline(true);
            st.set_details(Details {
                genres: s(""),
                meta: s("2020 · 2 h 12 min · PG-13 · ★ 7.8"),
                overview: s(""),
                progress: 0.0,
                progress_label: s(""),
                play_label: s("Play"),
                download_state: s(""),
                can_restart: false,
                played: false,
                ..movie_details("m5", true)
            });
            st.set_details_rest(s(kuragari_core::away::REST));
            st.set_cast(model(Vec::new()));
            st.set_directors(s(""));
            st.set_writers(s(""));
            st.set_extra_videos(model(Vec::new()));
            st.set_collection(model(Vec::new()));
            st.set_similar(model(Vec::new()));
            st.set_quality_badges(model(Vec::new()));
            st.set_facts(model(Vec::new()));
            st.set_trailer(s(""));
        }
        "library-away" => {
            screen_enum = Screen::Library;
            st.set_offline(true);
            st.set_library_has_more(true);
            st.set_library_rest(s(kuragari_core::away::MORE));
        }
        // A season's episodes couldn't load.
        "details-episodes-error" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            *series_mode.borrow_mut() = true;
            set_series(true);
            st.set_episodes(model(Vec::new()));
            st.set_episodes_error(s("Living Room can't be reached. Check that the server is running and this computer is online."));
        }
        "search" | "search-filtered" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            st.set_search_text(s("dusk"));
            let lib: Vec<Card> = movie_cards(24, 0)
                .into_iter()
                .filter(|c| ["The Long Dusk", "Copper Sky", "Embers of the Valley", "Midnight Tram"].contains(&c.title.as_str()))
                .map(search_card)
                .collect();
            st.set_search_library(model(lib));
            st.set_search_seerr(model(seerr_results()));
        }
        // With titles of the user's AniList and Simkl lists.
        // PREVIEW_FIND: how AniList and Simkl answer (set_find).
        // PREVIEW_ORDER: the sections' order, such as "simkl,library".
        "search-lists" | "search-lists-only" | "search-lists-late" | "search-lists-worst" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            let worst = screen == "search-lists-worst";
            set_find(&app, &std::env::var("PREVIEW_FIND").unwrap_or_else(|_| if worst { "worst" } else { "" }.into()));
            st.set_search_text(s(if worst { "that time i got reincarnated as a slime and opened a very small bookshop at the end of the world" } else { "dusk" }));
            st.set_search_own(model(search_own(if worst { 20 } else { 3 }, worst)));
            if screen != "search-lists-only" {
                st.set_search_library(model(movie_cards(3, 0).into_iter().map(search_card).collect()));
            }
            if screen == "search-lists-late" {
                st.set_search_seerr_busy(true);
            } else if screen != "search-lists-only" {
                st.set_search_seerr(model(seerr_results()));
            }
        }
        "search-seerr-error" | "search-failed" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            st.set_search_text(s("dusk"));
            if screen == "search-seerr-error" {
                let lib: Vec<Card> = movie_cards(24, 0)
                    .into_iter()
                    .filter(|c| ["The Long Dusk", "Copper Sky", "Embers of the Valley", "Midnight Tram"].contains(&c.title.as_str()))
                    .collect();
                st.set_search_library(model(lib));
            } else {
                st.set_search_library_error(s("Couldn't search your library: Living Room can't be reached."));
            }
            st.set_search_seerr_error(s("Couldn't search Seerr: it can't be reached. Kuragari keeps trying."));
        }
        "search-empty" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            // PREVIEW_RECENT=1: with recent searches.
            if std::env::var("PREVIEW_RECENT").is_ok() {
                st.set_search_recent(model(vec![s("long dusk"), s("copper sky"), s("frieren"), s("the bear")]));
            }
        }
        "search-none" | "search-seerr-busy" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            st.set_search_text(s("zzyzx"));
            st.set_search_seerr_busy(screen == "search-seerr-busy");
        }
        // Without the server: what's downloaded (src/download_search.rs).
        "search-offline" | "search-offline-empty" | "search-offline-none" | "search-offline-worst" => {
            screen_enum = Screen::Search;
            st.set_can_go_back(true);
            st.set_offline(true);
            st.set_downloads_playable(true);
            if screen != "search-offline-empty" {
                st.set_search_offline(true);
                st.set_search_text(s(if screen == "search-offline-none" { "zzyzx" } else { "the" }));
            }
            st.set_search_library(model(match screen.as_str() {
                "search-offline" => download_results("the"),
                "search-offline-worst" => worst_download_results(),
                _ => Vec::new(),
            }));
        }
        "settings" => {
            screen_enum = Screen::Settings;
            st.set_can_go_back(true);
            app.global::<Prefs>().set_library_languages(model(library_languages()));
        }
        "downloads" | "downloads-filtered" | "downloads-offline" | "downloads-movies" | "downloads-movies-offline" | "downloads-requests" => {
            screen_enum = Screen::Downloads;
            st.set_can_go_back(true);
            st.set_downloads_count(7);
            let (shows, movies) = download_groups();
            st.set_download_shows(model(shows));
            st.set_download_movies(model(movies));
            st.set_downloads_tab(match screen.as_str() {
                "downloads-movies" | "downloads-movies-offline" => 1,
                "downloads-requests" => 2,
                _ => 0,
            });
            show_requests(&app);
            if std::env::var("PREVIEW_DOWNLOADS").is_ok_and(|v| v == "worst") {
                let (shows, movies) = worst_downloads();
                st.set_download_shows(model(shows));
                st.set_download_movies(model(movies));
            }
            st.set_downloads_summary(s("8.1 GB on disk · 412 GB free"));
            st.set_downloads_active(2);
            st.set_downloads_pausable(2);
            // PREVIEW_CELLULAR=1: held back by "Don't download over cellular".
            if std::env::var("PREVIEW_CELLULAR").is_ok() {
                st.set_downloads_held(true);
                for groups in [st.get_download_shows(), st.get_download_movies()] {
                    for i in 0..groups.row_count() {
                        if let Some(mut g) = groups.row_data(i).filter(|g| g.state == "downloading") {
                            g.state = s("queued");
                            groups.set_row_data(i, g);
                        }
                    }
                }
            }
            st.set_offline(screen.ends_with("offline"));
        }
        "calendar" | "calendar-filtered" | "calendar-month" | "calendar-empty" | "calendar-loading" | "calendar-month-loading" | "calendar-note" | "calendar-lacking" => {
            screen_enum = Screen::Calendar;
            let month = screen.starts_with("calendar-month");
            st.set_calendar_month(month);
            let loading = screen.ends_with("-loading");
            st.set_calendar_loading(loading);
            mock_calendar(&app, month, !loading && !matches!(screen.as_str(), "calendar-empty" | "calendar-lacking"));
            if loading {
                st.set_calendar_title(s(if month { "December 2026" } else { "21 to 27 Dec 2026" }));
            }
            // PREVIEW_CALENDAR_FOCUS=<day of December>,<entry> shows the keyboard ring there.
            if let Some((d, e)) = std::env::var("PREVIEW_CALENDAR_FOCUS").ok().as_deref().and_then(|v| v.split_once(',')) {
                st.set_calendar_focus_day(calendar_today() - 23 + d.parse::<i32>().unwrap_or(0));
                st.set_calendar_focus_entry(e.parse().unwrap_or(-1));
            }
            if screen == "calendar-lacking" {
                st.set_calendar_lacking(true);
                st.set_calendar_failed(s("Titles from Jellyfin and Seerr are missing"));
            }
            if screen == "calendar-note" {
                st.set_calendar_note(s("Connect Seerr in Settings > Seerr to see your requests."));
                st.set_calendar_failed(s("AniList's titles are missing"));
            }
        }
        "downloads-empty" => {
            screen_enum = Screen::Downloads;
            st.set_can_go_back(true);
        }
        "home-offline" | "home-offline-empty" => {
            screen_enum = Screen::Home;
            st.set_offline(true);
            st.set_has_hero(false);
            st.set_downloads_count(7);
            if screen == "home-offline" {
                // What downloads::offline_home_rows builds from the downloads.
                let cont: Vec<Card> = continue_cards().into_iter().take(3).collect();
                let shows: Vec<Card> = show_cards(20)
                    .into_iter()
                    .take(3)
                    .map(|mut c| {
                        c.kind = s("download-show");
                        c.subtitle = s("6 episodes · 8.4 GB");
                        c
                    })
                    .collect();
                let mut movies = movie_cards(4, 3);
                movies[0].unsynced = true;
                st.set_home_rows(model(vec![
                    HomeRow { key: s("continue"), title: s("Continue Watching"), wide: true, cards: model(cont), ..Default::default() },
                    HomeRow { key: s("downloads:shows"), title: s("Downloaded series"), wide: false, cards: model(shows), ..Default::default() },
                    HomeRow { key: s("downloads:movies"), title: s("Downloaded movies"), wide: false, cards: model(movies), ..Default::default() },
                ]));
                st.set_home_offline(true);
            } else {
                st.set_home_rows(model(Vec::new()));
            }
        }
        "library-error" | "library-offline" => {
            screen_enum = Screen::Library;
            st.set_library_items(model(Vec::new()));
            st.set_library_has_more(false);
            st.set_library_error(s("Living Room can't be reached. Check that the server is running and this computer is online."));
            st.set_offline(screen == "library-offline");
            st.set_downloads_playable(st.get_offline());
            st.set_library_count(s(""));
        }
        "signin-quick-connect" | "signin-quick-connect-off" | "signin-quick-connect-asking" | "signin-quick-connect-expired" => {
            screen_enum = Screen::Signin;
            st.set_server_url(s("https://media.example.net"));
            st.set_quick_connect_code(s("482913"));
            st.set_quick_connect_seconds_left(587);
            match screen.trim_start_matches("signin-quick-connect") {
                "-off" => {
                    st.set_signin_error(s("Quick Connect is turned off on this server. Sign in with your username and password instead."));
                    st.set_signin_error_field(s("quick-connect"));
                    st.set_signin_attempts(1);
                }
                "-asking" => {
                    st.set_signin_busy(true);
                    st.set_quick_connect(QuickConnectStage::Asking);
                }
                "-expired" => {
                    st.set_quick_connect_seconds_left(0);
                    st.set_quick_connect(QuickConnectStage::Expired);
                }
                _ => {
                    st.set_signin_busy(true);
                    st.set_quick_connect(QuickConnectStage::Waiting);
                }
            }
        }
        "signin-unreachable" => {
            screen_enum = Screen::Signin;
            st.set_server_url(s("192.168.1.20"));
            st.set_username(s("mara"));
            st.set_password(s("hunter22"));
            st.set_signin_error(s("Couldn't reach 192.168.1.20. Check the address and port, that the server is running, and that this computer is online."));
            st.set_signin_error_field(s("url"));
            st.set_signin_attempts(1);
        }
        "settings-pin" => {
            screen_enum = Screen::Settings;
            st.set_can_go_back(true);
            st.set_simkl_client_id(s("3f9c2a7b81d04e6f"));
            st.set_simkl(ServiceStatus { connected: false, busy: false, label: s("Waiting for you to approve Kuragari on Simkl") });
            st.set_simkl_pin(s("BDWP-HQPK"));
            st.set_simkl_pin_url(s("https://simkl.com/pin"));
            st.set_simkl_pin_seconds_left(287);
            st.set_anilist_client_id(s("21877"));
            st.set_anilist(ServiceStatus { connected: false, busy: true, label: s("Waiting for the browser…") });
            st.set_seerr(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
        }
        "lists" | "lists-planning" | "lists-noseerr" | "lists-missing" | "lists-loading" | "lists-error" | "lists-empty"
        | "lists-discover" | "lists-discover-loading" | "lists-discover-noscore" => {
            screen_enum = Screen::Lists;
            st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            match screen.as_str() {
                "lists-loading" => st.set_lists_loading(true),
                "lists-error" => st.set_lists_error(s("AniList can't be reached. Check that this computer is online.")),
                "lists-empty" => {
                    st.set_list_tabs(model(vec![ListTab { name: s("Watching"), count: 0 }]));
                    st.set_lists_summary(s("mia on AniList"));
                }
                _ => {
                    list_tabs(&st);
                    let tab = if screen == "lists-planning" || screen == "lists-noseerr" { 1 } else { 0 };
                    st.set_lists_tab(tab);
                    set_lists(&st, tab);
                    if screen == "lists-noseerr" {
                        st.set_seerr_enabled(false);
                        let m = st.get_lists_missing();
                        for i in 0..m.row_count() {
                            let mut c = m.row_data(i).unwrap();
                            c.status = s("absent");
                            m.set_row_data(i, c);
                        }
                    }
                    if screen.starts_with("lists-discover") {
                        st.set_lists_discovering(true);
                        st.set_lists_discover_summary(s("Fall 2026 season"));
                        if screen == "lists-discover-loading" {
                            st.set_lists_discover_loading(true);
                        } else {
                            set_discover(&st, true);
                        }
                        if screen == "lists-discover-noscore" {
                            let rows = st.get_lists_discover();
                            let kept: Vec<DiscoverRow> = rows.iter().take(2).collect();
                            st.set_lists_discover(model(kept));
                            st.set_lists_discover_for_you(s("Score a few anime on AniList, or finish some, and titles like them show up here."));
                        }
                    }
                }
            }
        }
        "mylist" | "mylist-planned" | "mylist-down" | "mylist-loading" | "mylist-error" | "mylist-empty" | "mylist-discover" => {
            screen_enum = Screen::Lists;
            st.set_simkl(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            match screen.as_str() {
                "mylist-loading" => st.set_lists_loading(true),
                "mylist-error" => st.set_lists_error(s("AniList can't be reached. Check that this computer is online.")),
                "mylist-empty" => {
                    st.set_list_tabs(model(vec![ListTab { name: s("Watching"), count: 0 }]));
                    st.set_lists_summary(s("mia on AniList and Simkl"));
                }
                _ => {
                    set_my_list(&st, 0);
                    match screen.as_str() {
                        "mylist-planned" => {
                            st.set_lists_tab(1);
                            set_my_list(&st, 1);
                        }
                        "mylist-down" => st.set_simkl_away(true),
                        "mylist-discover" => {
                            st.set_lists_discovering(true);
                            set_my_discover(&st);
                        }
                        _ => {}
                    }
                }
            }
        }
        "lists-simkl" | "lists-simkl-planned" | "lists-simkl-anime" | "lists-simkl-none" | "lists-simkl-loading" | "lists-simkl-error" | "lists-simkl-empty" | "lists-simkl-discover" => {
            screen_enum = Screen::Lists;
            st.set_simkl(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            st.set_anilist(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
            match screen.as_str() {
                "lists-simkl-loading" => st.set_lists_loading(true),
                "lists-simkl-error" => st.set_lists_error(s("Simkl can't be reached. Check that this computer is online.")),
                "lists-simkl-empty" => {
                    st.set_list_tabs(model(vec![ListTab { name: s("Watching"), count: 0 }]));
                    st.set_lists_summary(s("mia on Simkl"));
                }
                _ => {
                    simkl_tabs(&st);
                    st.set_lists_tab(if screen == "lists-simkl-planned" { 1 } else { 0 });
                    if screen == "lists-simkl-discover" {
                        st.set_lists_discovering(true);
                        set_simkl_discover(&st);
                    }
                }
            }
            show_menus(false);
        }
        "browse-simkl" | "browse-simkl-filtered" | "browse-simkl-error" | "browse-simkl-empty" | "browse-simkl-nomatch" | "browse-simkl-search"
        | "browse-simkl-search-none" | "browse-simkl-search-error" | "browse-simkl-search-worst" => {
            screen_enum = Screen::Browse;
            st.set_can_go_back(true);
            st.set_simkl(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            if screen.contains("-search") {
                let text = if screen.ends_with("-worst") { "that time i got reincarnated as a slime and opened a very small bookshop at the end of the world" } else { "lantern" };
                set_browse_search(&st, text);
            }
            let filtered = screen.ends_with("-filtered") || screen.ends_with("-nomatch");
            set_simkl_browse(&st, if filtered { 2 } else { i32::from(screen.contains("-search")) });
            if filtered {
                let mut m = menus.borrow_mut();
                m[5] = filters::simkl_browse_menu(2, (1920..=2027).rev(), false);
                m[5].pick("sort", "score");
                m[5].pick("genre", "slice-of-life");
                m[5].pick("format", "movies");
                m[5].pick("year", "2016");
                st.set_browse_title(s("Top rated anime"));
            }
            show_menus(false);
            if ["-none", "-nomatch", "-error", "-empty"].iter().any(|e| screen.ends_with(e)) {
                st.set_browse_items(model(Vec::new()));
                st.set_browse_has_more(false);
            }
            if screen.ends_with("-error") {
                st.set_browse_error(s("Simkl can't be reached. Check that this computer is online."));
            }
            if screen.ends_with("-worst") {
                let m = st.get_browse_items();
                for (i, (title, _)) in WORST_ANIME.iter().enumerate() {
                    let mut c = m.row_data(i).unwrap();
                    c.title = s(title);
                    c.subtitle = s(["2026 · Music video · Planning", "", "1902"][i % 3]);
                    c.has_image = i != 2;
                    m.set_row_data(i, c);
                }
            }
        }
        "browse" | "browse-filtered" | "browse-loading" | "browse-error" | "browse-more-error" | "browse-empty" | "browse-nomatch"
        | "browse-search" | "browse-search-loading" | "browse-search-error" | "browse-search-none" | "browse-search-nomatch" | "browse-search-worst" => {
            screen_enum = Screen::Browse;
            st.set_can_go_back(true);
            st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            set_browse(&st, 4, 2026);
            let down = s("AniList can't be reached. Check that this computer is online.");
            let clear = || {
                st.set_browse_items(model(Vec::new()));
                st.set_browse_has_more(false);
            };
            match screen.as_str() {
                "browse-loading" => {
                    clear();
                    st.set_browse_loading(true);
                }
                "browse-error" => {
                    clear();
                    st.set_browse_error(down);
                }
                "browse-more-error" => {
                    st.set_browse_items(model(browse_cards(4, 2026, 0, 8, true)));
                    st.set_browse_error(down);
                }
                "browse-empty" => {
                    set_browse(&st, 4, 2027);
                    clear();
                }
                "browse-nomatch" => {
                    clear();
                    let mut m = menus.borrow_mut();
                    m[5].toggle(2, 2);
                    m[5].toggle(3, 8);
                    st.set_browse_filters(m[5].to_ui());
                    if let Some(t) = m[5].tokens_ui(&st.get_browse_filter_tokens()) {
                        st.set_browse_filter_tokens(t);
                    }
                    st.set_browse_filter_active(2);
                    st.set_browse_summary(m[5].summary().into());
                }
                _ => {}
            }
            if let Some(state) = screen.strip_prefix("browse-search") {
                let text = if state == "-worst" { "that time i got reincarnated as a slime and opened a very small bookshop at the end of the world" } else { "lantern" };
                set_browse_search(&st, text);
                match state {
                    "-loading" => {
                        st.set_browse_loading(true);
                        st.set_browse_refreshing(true);
                    }
                    "-error" => {
                        clear();
                        st.set_browse_error(s("AniList is busy. Try again in a minute."));
                    }
                    "-none" => clear(),
                    "-nomatch" => {
                        clear();
                        st.set_browse_title(s("Fall 2026"));
                        st.set_browse_season(4);
                        st.set_browse_dated(true);
                        let mut m = menus.borrow_mut();
                        m[5].toggle(2, 1);
                        m[5].toggle(3, 3);
                        st.set_browse_filters(m[5].to_ui());
                        if let Some(t) = m[5].tokens_ui(&st.get_browse_filter_tokens()) {
                            st.set_browse_filter_tokens(t);
                        }
                        st.set_browse_filter_active(2);
                        st.set_browse_summary(m[5].summary().into());
                    }
                    "-worst" => {
                        for (i, (title, sub)) in WORST_ANIME.iter().enumerate() {
                            let m = st.get_browse_items();
                            let mut c = m.row_data(i).unwrap();
                            c.title = s(title);
                            c.subtitle = s(sub);
                            c.has_image = i != 2;
                            m.set_row_data(i, c);
                        }
                    }
                    _ => {}
                }
            }
        }
        "anime" | "anime-requested" | "anime-owned" | "anime-noseerr" | "anime-listed" | "anime-worst" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            let request = match screen.as_str() {
                "anime-requested" => "requested",
                "anime-owned" => "in-library",
                "anime-noseerr" => "absent",
                _ => "missing",
            };
            st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            let worst = screen == "anime-worst";
            let title = if worst {
                "The Apothecary Who Was Banished to the Border Village and Decided to Open a Quiet Tea House With a Retired Dragon Season 2 Part 2"
            } else {
                "Ember Kite Brigade"
            };
            set_anime(&st, title, request, worst);
            if worst || screen == "anime-listed" {
                let mut a = st.get_anime();
                a.plan = s("");
                st.set_anime(a);
                let anilist = |state: &str, label: &str| TrackerLine { service: s("AniList"), state: s(state), label: s(label), id: s("al:154587"), ..Default::default() };
                st.set_tracker_lines(model(if worst {
                    let simkl = TrackerLine { service: s("Simkl"), state: s("watching"), url: s("https://simkl.com/tv/1"), label: s("Whole series · Watching · 1121 of 1122"), ..Default::default() };
                    vec![anilist("watching", "Season 23 · Rewatching · 1121 of 1122"), simkl]
                } else {
                    vec![anilist("planned", "Planning")]
                }));
            }
        }
        "anime-error" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            st.set_details(Details { id: s("al:900"), ..Default::default() });
            st.set_details_error(s("AniList can't be reached. Check that this computer is online."));
        }
        // A title the library lacks from Simkl, or with what Seerr knows.
        "title" | "title-film" | "title-seerr" | "title-more" | "title-worst" | "title-requested" | "title-owned" | "title-refused" | "title-noseerr" => {
            screen_enum = Screen::Details;
            st.set_can_go_back(true);
            let request = match screen.as_str() {
                "title-requested" => "requested",
                "title-owned" => "in-library",
                "title-more" | "title-worst" => "more",
                "title-refused" => "refused",
                "title-noseerr" => "absent",
                _ => "missing",
            };
            let look = screen.strip_prefix("title-").filter(|look| matches!(*look, "film" | "seerr" | "worst")).unwrap_or("simkl");
            set_title(&st, "Ember Kite Brigade", request, look);
            st.set_seerr_enabled(request != "absent");
        }
        "settings-connected" => {
            screen_enum = Screen::Settings;
            st.set_can_go_back(true);
            let only = std::env::var("PREVIEW_TRACKERS").unwrap_or_default();
            if only.is_empty() || only.contains("simkl") {
                st.set_simkl(ServiceStatus { connected: true, busy: false, label: s("Signed in as mara") });
            }
            if only.is_empty() || only.contains("anilist") {
                st.set_anilist(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            }
            if only.is_empty() || only.contains("mal") {
                st.set_mal(ServiceStatus { connected: true, busy: false, label: s("Signed in as mia") });
            }
            let on = |name: &str, simkl, anilist| TrackedLibrary { id: s(name), name: s(name), simkl, anilist, mal: anilist };
            let libraries = if std::env::var("PREVIEW_LIBRARIES").is_ok() {
                mock_libraries().iter().enumerate().map(|(i, (_, name))| on(name, i % 3 != 0, i % 2 == 0)).collect()
            } else {
                vec![on("Anime", false, true), on("Movies", true, false), on("Shows", true, true), on("Home videos", false, false)]
            };
            app.global::<Prefs>().set_tracked_libraries(model(libraries));
        }
        "player" | "player-paused" | "player-skip" | "player-upnext" | "player-error" | "player-loading" => {
            screen_enum = Screen::Player;
            app.set_video_frame(backdrop(3));
            app.set_media_title(s("Meridian"));
            st.set_player_subtitle(s("S2 · E5 · Low Water"));
            st.set_player_safe_subtitle(s("S2 · E5"));
            app.set_duration(2712.0);
            app.set_position(std::env::var("PREVIEW_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(1645.0));
            app.set_buffered(1890.0);
            app.set_paused(screen == "player-paused");
            st.set_has_next(true);
            st.set_has_previous(true);
            if screen == "player-error" {
                st.set_player_error(s("Playback stopped"));
                st.set_player_error_detail(s("The stream broke off at 27:25. Check that Living Room is still reachable."));
                st.set_player_retry_at(1645.0);
                // PREVIEW_PLAYER_ERROR=file: a file that can't be opened.
                if std::env::var("PREVIEW_PLAYER_ERROR").as_deref() == Ok("file") {
                    st.set_player_error(s("Couldn't play this"));
                    st.set_player_error_detail(s("Living Room sent something the video player can't open. Another version may play: its details page lists them."));
                    st.set_player_retry_at(-1.0);
                    st.set_player_error_kind(s("file"));
                }
                // PREVIEW_TRANSCODE=1: "Couldn't play this" with "Try with transcoding".
                if std::env::var("PREVIEW_TRANSCODE").is_ok() {
                    st.set_player_error(s("Couldn't play this"));
                    st.set_player_error_detail(s("Living Room sent something the video player can't open."));
                    st.set_player_retry_at(-1.0);
                    st.set_player_can_transcode(true);
                    st.set_player_error_kind(s("file"));
                }
            }
            // PREVIEW_REWATCH_ASK=seasons, one or worst: "Start a rewatch?",
            // before anything plays; from <ms> on with a number after a comma.
            if let Ok(which) = std::env::var("PREVIEW_REWATCH_ASK") {
                let (which, at) = which.split_once(',').unwrap_or((&which, "0"));
                let detail = match which {
                    "one" => "You've finished Meridian. Starting over marks the episodes of Season 2 unwatched, and AniList counts a rewatch as you go.",
                    "worst" => "You've finished That Time I Got Reincarnated as a Slime and Had to Run a Bookshop at the End of the World: Visions of Coleus. Starting over marks its episodes unwatched, and AniList and Simkl count a rewatch as you go.",
                    _ => "You've finished Meridian. Starting over marks its episodes unwatched, and AniList and Simkl count a rewatch as you go.",
                };
                app.set_video_frame(Default::default());
                app.set_position(0.0);
                app.set_duration(0.0);
                app.set_buffered(0.0);
                st.set_player_subtitle(s("S1 · E1 · High Tide"));
                st.set_player_safe_subtitle(s("S1 · E1"));
                st.set_rewatch_ask_seasons(which != "one");
                let w = app.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(at.parse().unwrap_or(0)), move || {
                    if let Some(app) = w.upgrade() {
                        app.global::<AppState>().set_rewatch_ask(s(detail));
                    }
                });
                let w = app.as_weak();
                st.on_rewatch_answer(move |choice| {
                    println!("rewatch: {choice}");
                    if let Some(app) = w.upgrade() {
                        app.global::<AppState>().set_rewatch_ask(s(""));
                        app.set_video_frame(backdrop(3));
                        app.set_duration(2712.0);
                    }
                });
            }
            if screen == "player-loading" {
                app.set_status_text(s("Buffering…"));
                // PREVIEW_DIP=1: the dip to dark between episodes, loading.
                // PREVIEW_DIP=<ms>[,<load ms>]: dips at <ms> after start and comes
                // back up that much later (1 s), with the next episode's titles.
                let dip = std::env::var("PREVIEW_DIP").unwrap_or_default();
                let (at, load) = dip.split_once(',').unwrap_or((&dip, "1000"));
                let load = load.parse().unwrap_or(1000);
                let long = std::env::var("PREVIEW_DIP_NAME").as_deref() == Ok("worst");
                match at.parse::<u64>().ok() {
                    None if std::env::var("PREVIEW_DIP").is_ok() => {
                        app.set_status_text(s("Loading…"));
                        st.set_player_dip(true);
                    }
                    Some(ms) => {
                        app.set_status_text(s(""));
                        let w = app.as_weak();
                        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                            let Some(app) = w.upgrade() else { return };
                            app.global::<AppState>().set_player_dip(true);
                            app.set_status_text(s("Loading…"));
                            let w = app.as_weak();
                            slint::Timer::single_shot(std::time::Duration::from_millis(load * 2 / 3), move || {
                                let Some(app) = w.upgrade() else { return };
                                app.global::<AppState>().set_player_subtitle(s(if long {
                                    "S12 · E1024 · The One Where Everybody Finally Finds Out What Happened at the Lighthouse the Night the Ferry Didn't Come Back, and Why Nobody Ever Said a Word"
                                } else {
                                    "S2 · E6 · Slack Tide"
                                }));
                                let white = slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(&[255; 3 * 16 * 9], 16, 9));
                                if long {
                                    app.set_media_title(s("That Time I Got Reincarnated as a Slime and Had to Run a Bookshop at the End of the World: Visions of Coleus"));
                                }
                                app.global::<AppState>().set_player_safe_subtitle(s("S2 · E6"));
                                app.set_video_frame(if long { white } else { backdrop(5) });
                            });
                            let w = app.as_weak();
                            slint::Timer::single_shot(std::time::Duration::from_millis(load), move || {
                                let Some(app) = w.upgrade() else { return };
                                app.set_status_text(s(""));
                                app.global::<AppState>().set_player_dip(false);
                                app.global::<AppState>().set_player_name_seq(1);
                            });
                        });
                    }
                    None => {}
                }
            }
            // Trickplay: one mock frame per 5 minutes.
            st.set_trickplay_available(true);
            if screen == "player-skip" {
                // PREVIEW_SKIP_NAME: of a part of the user's own.
                let name = std::env::var("PREVIEW_SKIP_NAME").unwrap_or("intro".into());
                st.set_skip_label(s(&format!("Skip {name}")));
                // PREVIEW_SKIP_OLD=<ms>: nobody pressed it by then.
                if let Some(ms) = std::env::var("PREVIEW_SKIP_OLD").ok().and_then(|v| v.parse().ok()) {
                    let w = app.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                        let Some(app) = w.upgrade() else { return };
                        app.global::<AppState>().set_skip_old(true);
                    });
                }
                // PREVIEW_SKIP_IN=<s>: counting down to an automatic skip.
                if let Ok(n) = std::env::var("PREVIEW_SKIP_IN") {
                    st.set_skip_seconds(n.parse().unwrap_or(3));
                }
                // PREVIEW_SKIPPED=1: just after an automatic skip.
                if std::env::var("PREVIEW_SKIPPED").is_ok() {
                    st.set_skip_label(s(&format!("Skipped {name}")));
                    st.set_skip_done(true);
                }
                // PREVIEW_SKIP_BACK=1: a recap was skipped before the part
                // counting down. PREVIEW_SKIP_BACK=<ms>: it is skipped at
                // <ms>, and the intro 3 s later.
                let back = std::env::var("PREVIEW_SKIP_BACK").ok().and_then(|v| v.parse::<u64>().ok());
                if back == Some(1) {
                    st.set_skip_back(s("the recap"));
                } else if let Some(ms) = back {
                    st.set_skip_label(s("Skip recap"));
                    let (first, second) = (app.as_weak(), app.as_weak());
                    slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                        let Some(app) = first.upgrade() else { return };
                        let st = app.global::<AppState>();
                        st.set_skip_label(s("Skip intro"));
                        st.set_skip_seconds(3);
                        st.set_skip_back(s("the recap"));
                    });
                    slint::Timer::single_shot(std::time::Duration::from_millis(ms + 3000), move || {
                        let Some(app) = second.upgrade() else { return };
                        let st = app.global::<AppState>();
                        // Gone back to the recap meanwhile.
                        if st.get_skip_back().is_empty() {
                            return;
                        }
                        st.set_skip_done(true);
                        st.set_skip_seconds(0);
                        st.set_skip_back(s(""));
                        st.set_skip_label(s("Skipped intro"));
                    });
                }
                let w = app.as_weak();
                st.on_skip_go_back(move || {
                    let Some(app) = w.upgrade() else { return };
                    let st = app.global::<AppState>();
                    st.set_skip_back(s(""));
                    st.set_skip_seconds(0);
                    st.set_skip_label(s(""));
                });
                if std::env::var("PREVIEW_AHEAD").is_ok() {
                    st.set_skip_label(s("Skip intro · 1:30 ahead"));
                    st.set_skip_ahead(true);
                }
                let w = app.as_weak();
                st.on_skip_cancel(move || {
                    let Some(app) = w.upgrade() else { return };
                    let st = app.global::<AppState>();
                    if !st.get_skip_done() {
                        say_low(&app, "Skip cancelled");
                    }
                    // Two were skipped in a row: once more for the first.
                    if back.is_some_and(|ms| ms > 1) && st.get_skip_label() == "Skipped intro" {
                        st.set_skip_label(s("Skipped recap"));
                        return;
                    }
                    st.set_skip_seconds(0);
                    st.set_skip_done(false);
                    st.set_skip_label(s("Skip intro"));
                });
            }
            if screen == "player-upnext" {
                st.set_up_next_title(s(if app.global::<Prefs>().get_hide_spoilers() { "S2 · E6" } else { "S2 · E6 · Slack Tide" }));
                st.set_up_next_seconds(4);
                st.set_up_next_total(10);
                // PREVIEW_TOLD="Simkl:Marked watched|AniList:Ep 17": what its last line says.
                let told = std::env::var("PREVIEW_TOLD").unwrap_or_else(|_| "Simkl+AniList:Marked watched".into());
                let told: Vec<_> = told.split('|').filter_map(preview_toasts::told).collect();
                st.set_up_next_notes(toast_rows::notes(&told));
                st.set_up_next_note(s(&told.iter().map(|t| t.full.as_str()).collect::<Vec<_>>().join(" · ")));
                let still = backdrop(5);
                let hide = app.global::<Prefs>().get_hide_spoilers();
                st.set_up_next_image(if hide { images::blurred(&still) } else { still });
                st.set_up_next_has_image(true);
                if std::env::var("PREVIEW_SKIPPED").is_ok() {
                    st.set_up_next_skipped(s("Watch credits"));
                }
                // PREVIEW_STOPPED=1: pausing stopped the countdown.
                if std::env::var("PREVIEW_STOPPED").is_ok() {
                    st.set_up_next_seconds(0);
                }
                // PREVIEW_ENDING=1: the card over the last seconds ("Stop after this").
                if std::env::var("PREVIEW_ENDING").is_ok() {
                    st.set_up_next_ending(true);
                    st.set_up_next_note(s(""));
                    let w = app.as_weak();
                    st.on_up_next_cancel(move || {
                        let app = w.unwrap();
                        app.global::<AppState>().set_up_next_title(s(""));
                        say_low(&app, "Stops when this ends");
                    });
                }
                // PREVIEW_SEASON=1: the card asks for the next season too.
                if std::env::var("PREVIEW_SEASON").is_ok() {
                    st.set_up_next_season(3);
                }
                let w = app.as_weak();
                st.on_up_next_answer(move |_| w.unwrap().global::<AppState>().set_up_next_season(0));
                // PREVIEW_CREDITS=1: the card over the credits ("Watch credits").
                if std::env::var("PREVIEW_CREDITS").is_ok() {
                    st.set_up_next_at_credits(true);
                    st.set_up_next_note(s(""));
                    app.set_position(2630.0);
                }
            }
        }
        other => eprintln!("unknown screen '{other}', showing home"),
    }
    st.set_screen(screen_enum);
    if screen_enum == Screen::Calendar {
        // Apply the calendar menu's picks to the mock entries.
        show_menus(false);
    }

    mock_play_options(&app);

    {
        let app_w = app.as_weak();
        st.on_trickplay_at(move |secs| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_trickplay_tile(art(320, 180, 10 + (secs / 300.0) as u32));
            st.set_trickplay_x(0);
            st.set_trickplay_y(0);
            st.set_trickplay_w(320);
            st.set_trickplay_h(180);
            st.set_trickplay_ready(true);
        });
    }
    {
        let app_w = app.as_weak();
        st.on_player_retry(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_player_error(s(""));
            st.set_player_error_detail(s(""));
        });
    }

    // Sync and cleanup via env var: PREVIEW_SYNC=on (synced shows and a
    // show with its own cleanup), off (nothing synced yet). PREVIEW_DELETE=
    // 0..3 picks Settings' "After watching", PREVIEW_SETTINGS_TAB the section.
    if let Ok(mode) = std::env::var("PREVIEW_SYNC") {
        let on = mode == "on";
        let sync = if on { 3 } else { 0 };
        st.set_details_sync(sync);
        st.set_download_show_cleanup_mode(if on { 3 } else { -1 });
        st.set_download_show_cleanup_hours(7 * 24);
        st.set_download_show_cleanup_keep(2);
        let note = if on { "Only the last 2 watched episodes are kept." } else { "Watched episodes are kept." };
        st.set_details_cleanup(s(note));
        if let Ok(scope) = std::env::var("PREVIEW_CONFIRM") {
            st.set_cleanup_confirm_scope(s(&scope));
            st.set_cleanup_confirm_count(12);
            st.set_cleanup_confirm_text(s("This deletes 12 watched downloads (14.2 GB) now."));
        }
        if on {
            st.set_synced_shows(model(vec![
                SyncedShow { key: s("s0"), title: s("Meridian"), count: 3, quality: 6, cleanup: s("Watched: keep the last 2 (this series)"), failed: false, on_list: false },
                SyncedShow { key: s("s1"), title: s("Low Tide Station"), count: 5, quality: -1, cleanup: s("Watched: delete 1 week after watching (as in Settings)"), failed: false, on_list: false },
                SyncedShow { key: s("s2"), title: s("Harbor Lights"), count: 2, quality: -1, cleanup: s("Couldn't check for new episodes: the server no longer has this series"), failed: true, on_list: false },
            ]));
        }
    }
    // PREVIEW_WATCHING=on (the Watching lists auto-download, one show
    // is left out), worst (long title, everything at 1), failed or none (no
    // show in the library), signed-out (neither service is connected), simkl
    // (only that one is).
    if let Ok(mode) = std::env::var("PREVIEW_WATCHING") {
        let p = app.global::<Prefs>();
        let (on_simkl, on_anilist) = (mode != "signed-out", !matches!(mode.as_str(), "signed-out" | "simkl"));
        p.set_auto_watching(on_anilist);
        p.set_auto_watching_simkl(on_simkl);
        let (mut anilist, mut simkl) = (st.get_anilist(), st.get_simkl());
        (anilist.connected, simkl.connected) = (on_anilist, on_simkl);
        st.set_anilist(anilist);
        st.set_simkl(simkl);
        st.set_details_sync(-1);
        st.set_details_on_list(true);
        if mode == "worst" {
            p.set_auto_watching_per_show(99);
            p.set_auto_watching_total(999);
        }
        let status = |service: &str, shows: u32| match mode.as_str() {
            "failed" => format!("Couldn't read your list from {service}. Trying again in a few minutes."),
            "none" => format!("None of the series on your {service} list are in your library."),
            "worst" => format!("124 series on your {service} list are in your library."),
            _ => format!("{shows} series on your {service} list are in your library."),
        };
        st.set_watching_status(s(&status("AniList", 12)));
        st.set_watching_status_simkl(s(&status("Simkl", 5)));
        st.set_watching_total(s(match mode.as_str() {
            "worst" => "999 of 999 unwatched episodes downloaded or waiting.",
            "none" => "0 of 20 unwatched episodes downloaded or waiting.",
            _ => "18 of 20 unwatched episodes downloaded or waiting.",
        }));
        let title = if mode == "worst" { "That Time I Got Reincarnated in Another World as the Overworked Clerk of a Bankrupt Adventurers' Guild" } else { "Meridian" };
        st.set_synced_shows(model(vec![
            SyncedShow { key: s("s0"), title: s(title), count: 0, quality: -1, cleanup: s("On your Watching list, but left out of auto-download"), failed: false, on_list: true },
            SyncedShow { key: s("s1"), title: s("Low Tide Station"), count: 5, quality: -1, cleanup: s("Watched: delete 1 week after watching (as in Settings)"), failed: false, on_list: true },
        ]));
    }
    {
        let w = app.as_weak();
        st.on_set_show_sync(move |_, _, v| {
            let app = w.unwrap();
            app.global::<AppState>().set_details_sync(v);
        });
    }
    // PREVIEW_QUALITY=6: the show's own download quality (-1 as in Settings).
    if let Some(q) = std::env::var("PREVIEW_QUALITY").ok().and_then(|v| v.parse().ok()) {
        st.set_details_quality(q);
    }
    {
        let ui = app.as_weak();
        st.on_set_show_cleanup(move |id, mode, hours, keep| {
            let app = ui.unwrap();
            let st = app.global::<AppState>();
            st.set_download_show_cleanup_mode(mode);
            st.set_download_show_cleanup_hours(hours);
            st.set_download_show_cleanup_keep(keep);
            st.set_cleanup_confirm_count(12);
            st.set_cleanup_confirm_text(s("This deletes 12 watched downloads (14.2 GB) now."));
            // As in Settings and Keep ask nothing.
            st.set_cleanup_confirm_scope(if mode > 0 { id } else { s("") });
        });
        let ui = app.as_weak();
        st.on_cleanup_confirm(move |_| ui.unwrap().global::<AppState>().set_cleanup_confirm_scope(s("")));
        let w = app.as_weak();
        st.on_set_show_quality(move |_, _, v| {
            let app = w.unwrap();
            app.global::<AppState>().set_details_quality(v);
        });
    }
    set_download_actions(&app);
    play_downloads(&app);
    // PREVIEW_RESTART=1: downloads that broke off wait to start again.
    if std::env::var("PREVIEW_RESTART").is_ok() {
        change_episodes(&st, |e| e.download_state == "downloading", |e| (e.download_state, e.download_status) = (s("queued"), s(LONG_WAIT)));
        let movies = st.get_download_movies();
        for i in 0..movies.row_count() {
            if let Some(mut g) = movies.row_data(i).filter(|g| g.failed) {
                g.failed = false;
                g.active = true;
                g.state = s("queued");
                g.subtitle = s(LONG_WAIT);
                movies.set_row_data(i, g);
            }
        }
    }
    // PREVIEW_LIMIT=held (downloads wait for space), long (one waits, with
    // a very long name), disk (the disk is full) or over (more is on disk than the limit allows),
    // under a 10 GB limit.
    if let Ok(mode) = std::env::var("PREVIEW_LIMIT") {
        app.global::<Prefs>().set_download_limit(10);
        st.set_downloads_summary(s("8.1 GB of 10 GB used · 412 GB free"));
        if mode == "over" {
            st.set_downloads_summary(s("14.6 GB of 10 GB used · 412 GB free"));
            st.set_downloads_over_limit(true);
        }
        st.set_downloads_active(0);
        st.set_downloads_pausable(2);
        st.set_downloads_no_space(2);
        if mode == "long" {
            st.set_downloads_no_space(1);
        }
        st.set_downloads_no_space_text(s(if mode == "long" {
            "That Time I Got Reincarnated as a Slime: Visions of Coleus and the Long Way Home to Tempest S2 E13 needs 24.6 GB, more than your whole 10 GB limit. Raise the limit to download it."
        } else if mode == "disk" {
            st.set_downloads_disk_full(true);
            "2 downloads are waiting. They start by themselves once there is enough free space."
        } else if mode == "over" {
            "2 downloads are waiting: your 10 GB limit is used up. Delete something or raise the limit."
        } else {
            "2 downloads are waiting: 1.9 GB of your 10 GB limit is left. Delete something or raise the limit."
        }));
        change_episodes(
            &st,
            |e| e.download_state == "downloading" || e.download_state == "queued",
            |e| (e.download_state, e.download_status, e.download_progress) = (s("no-space"), s("Waiting for space · 2.3 GB"), 0.0),
        );
        for groups in [st.get_download_shows(), st.get_download_movies()] {
            for i in 0..groups.row_count() {
                if let Some(mut g) = groups.row_data(i).filter(|g| g.state == "downloading") {
                    g.state = s("no-space");
                    g.subtitle = s(if g.kind == "series" { "Waiting for space · 4 of 6" } else { "Waiting for space · 2.3 GB" });
                    groups.set_row_data(i, g);
                }
            }
        }
    }
    // PREVIEW_CELLULAR=1: "Don't download over cellular" on; =unknown: on a
    // system that can't tell.
    if let Ok(v) = std::env::var("PREVIEW_CELLULAR") {
        app.global::<Prefs>().set_download_not_on_cellular(true);
        app.global::<Prefs>().set_cellular_unknown(v == "unknown");
    }
    // PREVIEW_SKIP=<n>: every "Skip ..." setting. PREVIEW_SHOW_SKIPS=<n>:
    // the show's own intro and credits choices.
    if let Some(v) = std::env::var("PREVIEW_SKIP").ok().and_then(|v| v.parse().ok()) {
        let p = app.global::<Prefs>();
        p.set_skip_intro(v);
        p.set_skip_recap(v);
        p.set_skip_credits(v);
        p.set_skip_preview(v);
    }
    let own = std::env::var("PREVIEW_SHOW_SKIPS").ok().and_then(|v| v.parse().ok()).unwrap_or(-1);
    st.set_details_skips(ShowSkips { intro: own, recap: -1, credits: own, preview: -1 });
    {
        let w = app.as_weak();
        st.on_set_show_skip(move |_, part, mode| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            let mut s = st.get_details_skips();
            match part {
                0 => s.intro = mode,
                1 => s.recap = mode,
                2 => s.credits = mode,
                3 => s.preview = mode,
                _ => s = ShowSkips { intro: mode, recap: mode, credits: mode, preview: mode },
            }
            st.set_details_skips(s);
        });
    }
    if let Ok(v) = std::env::var("PREVIEW_PARTS") {
        mock_parts(&app, &v);
    }
    // PREVIEW_MARKING=recap: marking that part; ",moves" and ",empty" after it.
    if let Ok(v) = std::env::var("PREVIEW_MARKING") {
        let ui = app.global::<SkipParts>();
        let word = v.split(',').next().unwrap_or("recap");
        let part = ["intro", "recap", "credits", "preview"].iter().position(|w| *w == word).unwrap_or(1) as i32;
        ui.set_scope(s("Season 2"));
        ui.set_mark_phrase(s(&format!("the {word}")));
        let (start, end) = if part >= 2 { (2590.0, 2680.0) } else { (0.0, 88.0) };
        ui.set_length(2712.0);
        ui.set_mark_start(if v.contains("empty") { -1.0 } else { start });
        ui.set_mark_end(if v.contains("empty") { -1.0 } else { end });
        ui.set_mark_place(v.contains("moves").into());
        ui.set_mark_side(if part >= 2 { 1 } else { -1 });
        ui.set_marking(part);
    }
    if std::env::var("PREVIEW_ASK").is_ok() {
        let ui = app.global::<SkipParts>();
        ui.set_ask_phrase(s("the recap"));
        ui.set_ask_times(s("0:00 to 1:28"));
        ui.set_asking(1);
        let w = app.as_weak();
        ui.on_close_question(move || {
            println!("the question is closed for good");
            w.unwrap().global::<SkipParts>().set_asking(-1);
        });
    }
    if let Some(n) = std::env::var("PREVIEW_PARTS_SET").ok().and_then(|v| v.parse::<i32>().ok()) {
        let parts = ["Intro", "Recap", "Credits", "Preview"];
        let details = ["Chapter “Prologue”", "0:00 to 1:28", "1:30 long, moves around", "2:10 to 0:40 before the end"];
        let row = |i: i32| MarkRow {
            season: i / 4 + 1,
            part: i % 4,
            title: s(&format!("{}, Season {}", parts[(i % 4) as usize], i / 4 + 1)),
            detail: s(details[(i % 4) as usize]),
        };
        st.set_details_marks(model((0..n).map(row).collect()));
        let w = app.as_weak();
        st.on_remove_mark(move |_, season, part| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            let left = st.get_details_marks().iter().filter(|m| (m.season, m.part) != (season, part)).collect();
            st.set_details_marks(model(left));
        });
    }
    if let Ok(v) = std::env::var("PREVIEW_DELETE") {
        app.global::<Prefs>().set_delete_watched(v.parse().unwrap_or(0));
    }
    // PREVIEW_NEW_VERSION=0.4.0: that version of Kuragari is out.
    if let Ok(v) = std::env::var("PREVIEW_NEW_VERSION") {
        let prefs = app.global::<Prefs>();
        prefs.set_new_version(s(&v));
        // PREVIEW_UPDATE=offer, fetching, failed, refused or installed: an AppImage's.
        let (step, note) = match std::env::var("PREVIEW_UPDATE").as_deref() {
            Ok("offer") => (UpdateStep::Offer, ""),
            Ok("fetching") => (UpdateStep::Fetching, "43%"),
            Ok("failed") => (UpdateStep::Failed, "Kuragari's file was moved. Close Kuragari and open it again first."),
            Ok("refused") => (UpdateStep::Refused, "Kuragari's maker hasn't signed this version, so somebody else may have changed it. It wasn't installed, and your Kuragari is as it was. Don't install it by hand either."),
            Ok("installed") => (UpdateStep::Installed, ""),
            _ => (UpdateStep::Page, ""),
        };
        prefs.set_update_step(step);
        prefs.set_update_note(s(note));
        let w = app.as_weak();
        prefs.on_update(move || w.unwrap().global::<Prefs>().set_update_step(UpdateStep::Fetching));
        let w = app.as_weak();
        prefs.on_cancel_update(move || w.unwrap().global::<Prefs>().set_update_step(UpdateStep::Offer));
    }
    // PREVIEW_CHECK=none, offline or 0.10.0: what "Check now" finds, after a second.
    if let Ok(found) = std::env::var("PREVIEW_CHECK") {
        let w = app.as_weak();
        app.global::<Prefs>().on_check_now(move || {
            w.unwrap().global::<Prefs>().set_checking(true);
            let (w, found) = (w.clone(), found.clone());
            slint::Timer::single_shot(std::time::Duration::from_secs(1), move || {
                let w = w.unwrap();
                let prefs = w.global::<Prefs>();
                prefs.set_checking(false);
                prefs.set_check_failed(found == "offline");
                match found.as_str() {
                    "none" => prefs.set_check_note(s("Found nothing newer than Kuragari 0.9.0.")),
                    "offline" => prefs.set_check_note(s("GitHub can't be reached. Check that this computer is online.")),
                    version => {
                        prefs.set_new_version(s(version));
                        prefs.set_update_step(UpdateStep::Offer);
                        prefs.set_update_wanted(true);
                        w.global::<SettingsSearch>().invoke_open(0, prefs.invoke_update_title());
                    }
                }
            });
        });
    }
    if std::env::var_os("PREVIEW_PACKAGED").is_some() {
        app.global::<Prefs>().set_packaged(true);
    }
    if let Ok(v) = std::env::var("PREVIEW_SETTINGS_TAB") {
        st.set_settings_tab(settings_section(&v));
    }

    preview_toasts::init(&app);

    // The list editor via env var: PREVIEW_ENTRY=listed, new (on no list),
    // loading, error (it couldn't be read), failed (a save didn't go out),
    // busy, down (AniList isn't answering), waiting (a change wasn't sent
    // yet), baddate, long (long title and notes). For Simkl: simkl (a show
    // being watched), simkl-done, simkl-movie, simkl-long, simkl-down (a change
    // waits). For an anime on both: both, both-differs, both-new (not on
    // Simkl's lists), both-none (Simkl has no entry for it), both-asking. With
    // MyAnimeList too: three, three-differs, and so on.
    let lists = |on_simkl: bool, movie: bool| {
        let all: &[(i32, &str)] = match (on_simkl, movie) {
            (false, _) => &[(0, "Watching"), (1, "Planning"), (2, "Completed"), (3, "Rewatching"), (4, "Paused"), (5, "Dropped")],
            (true, false) => &[(0, "Watching"), (1, "Planning"), (2, "Completed"), (4, "On hold"), (5, "Dropped")],
            (true, true) => &[(1, "Planning"), (2, "Completed"), (5, "Dropped")],
        };
        model(all.iter().map(|&(status, name)| EntryChoice { status, name: s(name) }).collect::<Vec<_>>())
    };
    st.set_entry_choices(lists(false, false));
    if let Ok(entry) = std::env::var("PREVIEW_ENTRY") {
        let listed = !matches!(entry.as_str(), "new" | "loading" | "error");
        let form = if listed {
            EntryForm {
                status: 0,
                score: 85,
                progress: s("7"),
                repeat: s("0"),
                started: s("2026-10-03"),
                finished: s(""),
                notes: s(if entry == "long" {
                    "Watching with the group on Fridays.\nThe second half follows the novel's third book, so read that first.\nStop after episode 9 until everyone is back from holiday, then catch up on both.\nThe film comes after this."
                } else {
                    "Watching with the group on Fridays."
                }),
            }
        } else {
            EntryForm { status: 1, progress: s("0"), repeat: s("0"), ..Default::default() }
        };
        st.set_entry_title(s(if matches!(entry.as_str(), "long" | "down") {
            "The Cartographer's Daughter and the Lighthouse at the End of the Map, Second Season"
        } else {
            "Meridian: Low Water"
        }));
        if !matches!(entry.as_str(), "loading" | "error") {
            st.set_entry_facts(s("TV · 12 episodes"));
            st.set_entry_total(12);
        }
        st.set_entry_listed(listed);
        st.set_entry_loading(entry == "loading");
        st.set_entry_busy(entry == "busy");
        if entry == "error" {
            st.set_entry_load_error(s("AniList can't be reached. Check that this computer is online."));
        }
        if entry == "failed" {
            st.set_entry_error(s("AniList is busy right now. Try again in a minute."));
        }
        st.set_entry_was(form.clone());
        st.set_entry_status(form.status);
        st.set_entry_score(form.score);
        st.set_entry_progress(if entry == "failed" || entry == "busy" { s("8") } else { form.progress });
        st.set_entry_repeat(form.repeat);
        st.set_entry_started(if entry == "baddate" { s("3 October") } else { form.started });
        st.set_entry_finished(form.finished);
        st.set_entry_notes(form.notes);
        if entry == "down" {
            st.set_entry_partial(true);
            st.set_entry_note(s("AniList isn't answering, so this is what Kuragari last knew. What you save goes there when it's back."));
        }
        if entry == "waiting" {
            st.set_entry_waiting(true);
            st.set_entry_status(2);
            st.set_entry_note(s("Your last change hasn't reached AniList yet."));
        }
        if entry.starts_with("simkl") {
            let movie = entry == "simkl-movie";
            st.set_entry_service(s("Simkl"));
            st.set_entry_movie(movie);
            st.set_entry_choices(lists(true, movie));
            let form = EntryForm {
                status: if matches!(entry.as_str(), "simkl-done" | "simkl-movie") { 2 } else { 0 },
                score: 80,
                progress: s(if entry == "simkl-long" { "1204" } else { "23" }),
                repeat: s("0"),
                finished: s(if matches!(entry.as_str(), "simkl-done" | "simkl-movie") { "2026-11-20" } else { "" }),
                notes: s(if entry == "simkl-long" {
                    "Watching with the group on Fridays. The second half follows the third book, so read that first. Stop after episode 9 until everyone is back from the holiday."
                } else {
                    "Watching with the group on Fridays."
                }),
                ..Default::default()
            };
            st.set_entry_title(s(match entry.as_str() {
                "simkl-long" => "My Next Life as a Villainess: All Routes Lead to Doom! The Movie and Everything That Came Before It",
                "simkl-movie" => "Northbound",
                _ => "Harbour Nine",
            }));
            st.set_entry_facts(s(match entry.as_str() {
                "simkl-long" => "Series · 13872 episodes",
                "simkl-movie" => "Movie",
                _ => "Series · 62 episodes",
            }));
            st.set_entry_total(if movie { 0 } else if entry == "simkl-long" { 13872 } else { 62 });
            st.set_entry_status(form.status);
            st.set_entry_score(form.score);
            st.set_entry_progress(form.progress.clone());
            st.set_entry_started(s(""));
            st.set_entry_finished(form.finished.clone());
            st.set_entry_notes(form.notes.clone());
            st.set_entry_was(form);
            if entry == "simkl-down" {
                st.set_entry_partial(true);
                st.set_entry_waiting(true);
                st.set_entry_note(s("Simkl isn't answering. Your change goes there when it's back."));
            }
        }
        if entry.starts_with("both") || entry.starts_with("three") {
            set_beside(&app, &entry);
        }
        st.set_entry_open(true);
    }
    st.on_entry_date_parts(|d| {
        let mut p = d.split('-').map(|n| n.trim().parse().unwrap_or(0));
        DateParts { year: p.next().unwrap_or(0), month: p.next().unwrap_or(0), day: p.next().unwrap_or(0) }
    });
    st.on_entry_today(|| DateParts { year: 2026, month: 12, day: 22 });
    st.on_entry_service_of(|id| s(if id.starts_with("sk:") { "Simkl" } else { "AniList" }));
    st.on_entry_date_ok(|d| d.is_empty() || d.starts_with("20"));
    {
        let w = app.as_weak();
        st.on_entry_edit(move |_, _| w.unwrap().global::<AppState>().set_entry_open(true));
        let w = app.as_weak();
        st.on_entry_close(move || w.unwrap().global::<AppState>().set_entry_open(false));
        let w = app.as_weak();
        st.on_entry_pick_status(move |i| w.unwrap().global::<AppState>().set_entry_status(i));
    }
    // PREVIEW_PILLS=same: AniList and Simkl say the same, so one pill for both.
    st.on_pills_alike(|a, b| a.state == b.state && a.label == b.label);
    if std::env::var("PREVIEW_PILLS").is_ok() {
        let line = |service: &str, id: &str| TrackerLine { service: s(service), id: s(id), state: s("watching"), label: s("Watching · 7 of 12"), score: s(if service == "AniList" { "85" } else { "9" }), ..Default::default() };
        st.set_tracker_lines(model(vec![line("Simkl", "sk:anime:1"), line("AniList", "al:154587")]));
    }
    // PREVIEW_FINISHED=show, season or long: the question after finishing a
    // show with no tracker connected.
    let finished = std::env::var("PREVIEW_FINISHED").unwrap_or_default();
    if !finished.is_empty() {
        st.set_simkl(Default::default());
        st.set_anilist(Default::default());
        app.global::<Prefs>().set_delete_when_rated(true);
        st.set_finished_title(s(match finished.as_str() {
            "season" => "Finished with season 2 of Meridian?",
            "long" => "Finished with season 3 of The Extraordinarily Long Journey of the Lighthouse Keeper's Youngest Daughter?",
            _ => "Finished with Meridian?",
        }));
        st.set_finished_text(s(match finished.as_str() {
            "season" => "The 12 watched episodes take up 8.1 GB.\nAuto-download stays on.",
            "long" => "The 124 watched episodes take up 182.4 GB.\nAuto-download stays on.",
            _ => "The 12 watched episodes take up 8.1 GB.\nDeleting them also turns off auto-download.",
        }));
        st.set_finished_count(if finished == "long" { 124 } else { 12 });
        st.set_finished_open(true);
        let w = app.as_weak();
        st.on_finished_answer(move |_| w.unwrap().global::<AppState>().set_finished_open(false));
    }
    set_rewatch(&st);
    set_versions(&st);
    set_marks(&st);

    // Rating via env var: PREVIEW_RATE=rated (the button shows a score),
    // sheet (Rate sheet open, nothing picked), sheet-rated (open, 8 picked,
    // one score waiting to sync), none (no tracker knows the title).
    let rate = std::env::var("PREVIEW_RATE").unwrap_or_default();
    let series_rate = screen.starts_with("details-series") || screen.starts_with("downloads-show");
    st.set_rate_available(rate != "none");
    let rated = rate.contains("rated");
    // PREVIEW_RATE=...-100: Settings on the 100-point scale.
    let hundred = rate.ends_with("100");
    app.global::<Prefs>().set_rating_scale(if hundred { 100 } else { 10 });
    st.set_rate_current(if !rated { 0 } else if hundred { 83 } else { 80 });
    if rated {
        // The targets' scores below: whole ones on Simkl.
        let lines = st.get_tracker_lines();
        for (i, mut line) in lines.iter().enumerate() {
            line.score = s(if line.service == "Simkl" { "8" } else if hundred { "83" } else { "73" });
            lines.set_row_data(i, line);
        }
    }
    st.set_rate_sheet_title(s(if series_rate { "Meridian" } else { "The Cartographer's Daughter" }));
    st.set_rate_targets(model(vec![
        RateTarget {
            service: s("Simkl"),
            scope: s(if series_rate { "Whole series" } else { "" }),
            current: if rated { 80 } else { 0 },
            waiting: false,
            selected: true,
        },
        RateTarget {
            service: s("AniList"),
            scope: s(if series_rate { "Season 2 · Meridian: Low Water" } else { "" }),
            current: if rated { 73 } else { 0 },
            waiting: rated,
            selected: true,
        },
    ]));
    st.set_rate_score(if !rated { 0 } else if hundred { 83 } else { 80 });
    st.set_rate_sheet_open(rate.starts_with("sheet"));
    // PREVIEW_RATE=offer (or offer-100, offer-movie): the card after
    // finishing something. A score on it opens the sheet.
    let movie_offer = rate == "offer-movie";
    st.set_rate_offer_title(s(if movie_offer { "The Cartographer's Daughter and the Long Way Home" } else { "Meridian" }));
    st.set_rate_offer_what(s(if movie_offer { "You finished the movie" } else { "You finished season 2" }));
    st.set_rate_offer_has_poster(!movie_offer);
    st.set_rate_offer_poster(poster(3));
    st.set_rate_offer_ready(rate.starts_with("offer"));
    {
        let w = app.as_weak();
        st.on_rate_offer_pick(move |score| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_rate_score(score);
            st.set_rate_sheet_open(true);
        });
        let w = app.as_weak();
        st.on_rate_offer_dismiss(move || w.unwrap().global::<AppState>().set_rate_offer_ready(false));
    }
    // PREVIEW_SEASON=1 (or long): the card that asks for the next season.
    let season = std::env::var("PREVIEW_SEASON").unwrap_or_default();
    let show = if season == "long" { "The Cartographer's Daughter and the Long Way Home Across the Drowned Provinces of the North" } else { "Meridian" };
    st.set_next_season_title(s(&format!("Request season 3 of {show}?")));
    st.set_next_season_what(s("2 episodes left in season 2"));
    st.set_next_season_has_poster(season != "long");
    st.set_next_season_poster(poster(3));
    st.set_next_season_open(!season.is_empty());
    {
        let w = app.as_weak();
        st.on_next_season_answer(move |_| w.unwrap().global::<AppState>().set_next_season_open(false));
        let w = app.as_weak();
        st.on_next_season_left_open(move || w.unwrap().global::<AppState>().set_next_season_open(false));
    }
    {
        let w = app.as_weak();
        st.on_rate_open(move || w.unwrap().global::<AppState>().set_rate_sheet_open(true));
        let w = app.as_weak();
        st.on_rate_close(move || w.unwrap().global::<AppState>().set_rate_sheet_open(false));
        let w = app.as_weak();
        st.on_rate_submit(move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_rate_current(st.get_rate_score());
            st.set_rate_sheet_open(false);
        });
        let w = app.as_weak();
        st.on_rate_toggle(move |i| {
            let rows = w.unwrap().global::<AppState>().get_rate_targets();
            if let Some(mut r) = rows.row_data(i as usize) {
                r.selected = !r.selected;
                rows.set_row_data(i as usize, r);
            }
        });
    }

    set_songs(&app);
    set_server_delete(&app, !screen.starts_with("anime") && !screen.starts_with("title"));
    set_trust(&app);

    // Fix match via env var: PREVIEW_MATCH=open, picked, fixed, skip,
    // searching, none, error.
    let mode = std::env::var("PREVIEW_MATCH").unwrap_or_default();
    // An anime outside the library has nothing to correct.
    st.set_seerr_away(std::env::var_os("PREVIEW_SEERR_AWAY").is_some());
    st.set_no_internet(std::env::var_os("PREVIEW_NO_INTERNET").is_some());
    st.set_match_available(!screen.starts_with("anime") && !screen.starts_with("title"));
    st.set_match_sheet_title(s(if series_rate { "Meridian" } else { "The Cartographer's Daughter" }));
    st.set_match_services(model(vec![s("Simkl"), s("AniList")]));
    st.set_match_service(if series_rate { 1 } else { 0 });
    st.set_match_scope(s(if series_rate { "Season 2 only. AniList has an entry for each season." } else { "" }));
    st.set_match_query(st.get_match_sheet_title());
    st.set_match_state(s(match mode.as_str() {
        "fixed" | "skip" | "none" | "error" => &mode,
        "searching" => "loading",
        _ => "auto",
    }));
    st.set_match_current(s(if mode == "error" { "AniList is out of reach. Check your connection." } else { "Meridian Gaiden" }));
    st.set_match_current_note(s("OVA · 2 episodes"));
    match mode.as_str() {
        "searching" => st.set_match_searching(true),
        "none" => st.set_match_message(s("Nothing on AniList for “Meridian”.\nTry its original title, or fewer words.")),
        "error" => {
            st.set_match_failed(true);
            st.set_match_message(s("AniList is out of reach. Check your connection."));
        }
        _ => {
            let rows = [
                ("Meridian", "TV · 2022 · 12 episodes"),
                ("Meridian: Low Water", "TV · 2024 · 12 episodes"),
                ("Meridian Gaiden", "OVA · 2023 · 2 episodes"),
                ("Meridian the Movie: The Long Way Round to the Harbour at the End of the World", "Movie · 2025"),
                ("Meridian Zero", "ONA · 2021 · 6 episodes"),
                ("Meridian Break Time", "TV short · 2024 · 24 episodes"),
            ];
            st.set_match_results(model(
                rows.iter()
                    .enumerate()
                    .map(|(i, (t, n))| MatchTitle { title: s(t), note: s(n), image: poster(i as u32 + 3), has_image: true })
                    .collect(),
            ));
            if mode == "picked" {
                st.set_match_picked(1);
                st.set_match_first(s("Season 2, episode 1"));
                st.set_match_start(s("1"));
            }
        }
    }
    {
        let w = app.as_weak();
        st.on_match_open(move || w.unwrap().global::<AppState>().set_match_sheet_open(true));
        let w = app.as_weak();
        st.on_match_close(move || w.unwrap().global::<AppState>().set_match_sheet_open(false));
        let w = app.as_weak();
        st.on_match_set_service(move |i| w.unwrap().global::<AppState>().set_match_service(i));
        let w = app.as_weak();
        st.on_match_pick(move |i| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_match_picked(i);
            st.set_match_first(s("Season 2, episode 1"));
            st.set_match_start(s("1"));
        });
        if !mode.is_empty() {
            st.set_match_sheet_open(true);
        }
    }

    // Watch Together via env var: PREVIEW_SYNCPLAY=list (sheet with groups),
    // group (in a group), group-sheet (in a group, sheet open).
    if let Ok(mode) = std::env::var("PREVIEW_SYNCPLAY") {
        let sp = app.global::<SyncPlay>();
        sp.set_groups(model(vec![
            SyncGroup { id: s("g1"), name: s("Friday movie night"), members: s("kim, ola"), state_label: s("Playing"), state: s("playing") },
            SyncGroup { id: s("g2"), name: s("Anime club"), members: s("sam"), state_label: s("Paused"), state: s("paused") },
        ]));
        if mode.starts_with("group") {
            sp.set_in_group(true);
            sp.set_group_name(s("Friday movie night"));
            sp.set_members(model(vec![s("mara (you)"), s("kim"), s("ola")]));
            sp.set_member_initials(model(vec![s("M"), s("K"), s("O")]));
            sp.set_status(s("Playing for everyone"));
            sp.set_state(s("playing"));
            sp.set_now_playing(s("Meridian · S2 · E5 · Low Water"));
            sp.set_safe_now_playing(s("Meridian · S2 · E5"));
            // group-watch: the player was closed while the group goes on.
            sp.set_can_watch(mode.starts_with("group-watch"));
        }
        // group-big: a 12-person group (the member list scrolls).
        if mode == "group-big-sheet" {
            let names = ["mara (you)", "kim", "ola", "sam", "jo", "lee", "ana", "tom", "eli", "noa", "ivo", "ben"];
            sp.set_members(model(names.iter().map(|n| s(n)).collect()));
            sp.set_member_initials(model(names.iter().map(|n| s(&n[..1].to_uppercase())).collect()));
        }
        // list-error: listing failed, with Try again; list-signin: the
        // session ended; list-busy: joining.
        if mode == "list-error" || mode == "list-signin" {
            sp.set_groups(model(Vec::new()));
            sp.set_list_failed(true);
            if mode == "list-error" {
                sp.set_error(s("Couldn't list groups: Living Room can't be reached."));
                sp.set_can_retry(true);
            } else {
                sp.set_error(s("Couldn't list groups: your session has ended. Sign in again."));
                sp.set_needs_sign_in(true);
            }
        }
        if mode == "list-busy" {
            sp.set_busy(true);
            sp.set_busy_target(s("g1"));
        }
        if mode.starts_with("list") || mode.ends_with("-sheet") {
            let w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
                w.unwrap().global::<SyncPlay>().set_sheet_open(true);
            });
        }
        let w = app.as_weak();
        sp.on_open_sheet(move || w.unwrap().global::<SyncPlay>().set_sheet_open(true));
        let w = app.as_weak();
        sp.on_join(move |id| {
            let w = w.unwrap();
            let sp = w.global::<SyncPlay>();
            sp.set_sheet_open(false);
            preview_toasts::say(&w, &format!("Joined {id}"));
        });
    }

    if let Ok(how) = std::env::var("PREVIEW_HIDDEN") {
        set_hidden(&app, &how);
        if std::env::var("PREVIEW_HIDDEN_OPEN").is_ok() {
            st.invoke_search_show_hidden(true);
        }
    }

    // Seerr season sheet via env var: PREVIEW_SEERR_SHEET=open|loading|busy|error|failed|movie
    // |notyet|part|unclear|nothing (what it says of the season it was opened for)
    // |requests|own|requests-worst|movie-requests|movie-none (the requests there are, and their buttons)
    // |insonarr (a show whose quality Sonarr keeps)|noquality (no choices)|movie-one (only one)|worst|movie-worst (many, long names).
    if let Ok(mode) = std::env::var("PREVIEW_SEERR_SHEET") {
        let mk = |n: i32, name: &str, detail: &str, label: &str, req: bool, sel: bool| SeerrSeason {
            number: n, name: s(name), detail: s(detail), status_label: s(label), requestable: req, selected: sel,
            status: s(if label.contains("library") { "available" } else { "approved" }), ..Default::default()
        };
        st.set_seerr_sheet_title(s(&std::env::var("PREVIEW_SEERR_TITLE").unwrap_or("Low Country".into())));
        // As from a cover, but not the ones for a title that is there.
        let from_cover = !matches!(mode.as_str(), "requests" | "own" | "requests-worst" | "movie-requests" | "movie-none");
        if from_cover {
            st.set_seerr_sheet_shows_cover(true);
            st.set_seerr_sheet_year(s("2019"));
            st.set_seerr_sheet_cover(poster(5));
            st.set_seerr_sheet_has_cover(mode != "loading");
        }
        st.set_seerr_sheet_seasons(model(vec![
            mk(1, "Season 1", "10 episodes · 2019", "In library", false, false),
            mk(2, "Season 2", "10 episodes · 2021", "Requested", false, false),
            mk(3, "Season 3", "8 episodes · 2023", "", true, true),
            mk(4, "Season 4", "8 episodes · 2024", "", true, false),
            mk(0, "Specials", "3 episodes", "", true, false),
        ]));
        st.set_seerr_sheet_selected(1);
        st.set_seerr_sheet_requestable(3);
        st.set_seerr_sheet_live(model(vec![2, 3, 4]));
        st.set_seerr_sheet_live_rank(model(vec![0, 0, 0, 1, 2]));
        let q = |label: &str, value: i32| Opt { label: s(label), value, ..Default::default() };
        st.set_seerr_sheet_qualities(model(vec![
            q("Seerr's default", 0),
            q("Any", 1),
            q("HD-720p", 3),
            q("HD-1080p", 4),
            q("Ultra-HD", 5),
        ]));
        st.set_seerr_sheet_quality_note(s("Usually HD-1080p."));
        if matches!(mode.as_str(), "notyet" | "part" | "unclear" | "nothing") {
            use kuragari_core::lists::Wish;
            let season = |number, name: &str, status, requested| seerr::SeasonInfo {
                season_number: number,
                name: name.into(),
                episode_count: 24,
                air_date: Some("2024-10-04".into()),
                poster_path: None,
                status,
                status_4k: seerr::MediaStatus::Unknown,
                requested,
                failed: false,
            };
            let mut seasons = vec![season(1, "Season 1", seerr::MediaStatus::PartiallyAvailable, true)];
            if mode != "nothing" {
                seasons.push(season(2, "Season 2", seerr::MediaStatus::Unknown, false));
                seasons.push(season(3, "Season 3", seerr::MediaStatus::Unknown, false));
            }
            let wish = match mode.as_str() {
                "notyet" => Wish::NotYet("Season 4".into()),
                "part" => Wish::Season { number: 2, part: Some("Cour 2".into()), there: None },
                "unclear" => Wish::Unclear,
                _ => Wish::Season { number: 1, part: Some("Cour 2".into()), there: Some(false) },
            };
            let (rows, note) = kuragari_core::requests::season_rows_for(&seasons, 0, "2026-12-28", Some(&wish));
            st.set_seerr_sheet_note(note.into());
            st.set_seerr_sheet_requestable(rows.iter().filter(|r| r.requestable).count() as i32);
            st.set_seerr_sheet_selected(rows.iter().filter(|r| r.requestable && r.selected).count() as i32);
            st.set_seerr_sheet_seasons(model(rows.iter().map(|r| mk(r.number, &r.name, &r.detail, r.status_label, r.requestable, r.selected)).collect()));
        }
        // The requests there are, with each kind of button: as someone who
        // manages them, or who made one (`own`).
        if matches!(mode.as_str(), "requests" | "requests-worst" | "own" | "movie-requests" | "movie-none") {
            use seerr::{MediaRequest, MediaStatus as M, MediaType, RequestStatus as R};
            let film = mode.starts_with("movie");
            let worst = mode == "requests-worst";
            let season = |n: u32, status, requested| seerr::SeasonInfo {
                season_number: n,
                name: if worst && n == 4 { "Season 4: The One with the Very Long Name That Never Ends".into() } else { format!("Season {n}") },
                episode_count: 7 + n,
                air_date: Some(format!("{}-10-04", 2018 + n)),
                poster_path: None,
                status,
                status_4k: M::Unknown,
                requested,
                failed: false,
            };
            let ask = |id: u64, by: &str, status, seasons: &[u32]| MediaRequest {
                id,
                status,
                media_type: if film { MediaType::Movie } else { MediaType::Tv },
                tmdb_id: 1,
                is_4k: id >= 90,
                media_status: M::PartiallyAvailable,
                media_status_4k: M::Unknown,
                seasons: seasons.to_vec(),
                seasons_done: 0,
                created_at: None,
                requested_by: Some(seerr::Requester { id: if by == "me" { 1 } else { 2 }, name: by.into() }),
                jellyfin_id: None,
                download: None,
            };
            let user = seerr::User { id: 1, display_name: "me".into(), email: None, permissions: if mode == "own" { 32 } else { 2 } };
            let sam = if worst { "Maximiliana Featherstonehaugh-Cholmondeley" } else { "Sam" };
            let rows = if film {
                let asked = [ask(1, "me", R::Completed, &[]), ask(90, sam, R::PendingApproval, &[])];
                kuragari_core::request_window::movie_rows(if mode == "movie-none" { &[] } else { &asked }, Some(&user))
            } else {
                let mut seasons =
                    vec![season(1, M::Available, false), season(2, M::Unknown, true), season(3, M::Unknown, false), season(4, M::Unknown, false)];
                let mut asked = vec![ask(1, "me", R::Completed, &[1]), ask(2, if mode == "own" { "me" } else { sam }, R::PendingApproval, &[2])];
                if worst {
                    seasons.extend((5..=30).map(|n| season(n, if n % 3 == 0 { M::Unknown } else { M::Processing }, n % 3 != 0)));
                    asked.extend([ask(3, sam, R::Failed, &[4]), ask(4, sam, R::Approved, &[5, 7, 8]), ask(5, "me", R::Approved, &[10, 11]), ask(90, sam, R::PendingApproval, &[1, 2, 3])]);
                }
                let ticks = kuragari_core::requests::season_rows(&seasons, 1, "2026-12-28");
                kuragari_core::request_window::show_rows(ticks, &seasons, &asked, Some(&user))
            };
            let rows: Vec<SeerrSeason> = rows
                .into_iter()
                .map(|r| {
                    let q = r.request.as_ref();
                    SeerrSeason {
                        number: r.number,
                        name: s(&r.name),
                        detail: s(&r.detail),
                        status: s(r.status),
                        status_label: s(&r.status_label),
                        requestable: r.requestable,
                        selected: r.selected,
                        request: q.map_or(0, |q| q.id as i32),
                        can_answer: q.is_some_and(|q| q.can_answer),
                        can_retry: q.is_some_and(|q| q.can_retry),
                        can_delete: q.is_some_and(|q| q.can_delete),
                        delete_note: s(q.map_or("", |q| &q.delete_note)),
                        busy: false,
                    }
                })
                .collect();
            let live: Vec<i32> = (0..rows.len() as i32).filter(|i| rows[*i as usize].requestable).collect();
            st.set_seerr_sheet_live_rank(model((0..rows.len() as i32).map(|i| live.iter().filter(|l| **l < i).count() as i32).collect()));
            st.set_seerr_sheet_requestable(live.len() as i32);
            st.set_seerr_sheet_live(model(live));
            st.set_seerr_sheet_selected(rows.iter().filter(|r| r.selected).count() as i32);
            st.set_seerr_sheet_has_requests(rows.iter().any(|r| r.request > 0));
            st.set_seerr_sheet_manages(film);
            if mode == "movie-none" {
                st.set_seerr_sheet_note(s(kuragari_core::request_window::movie_note(M::Available, true)));
            }
            if film {
                st.set_seerr_sheet_qualities(model(Vec::new()));
            }
            st.set_seerr_sheet_seasons(model(rows));
            let w = app.as_weak();
            st.on_seerr_sheet_act(move |id, action| {
                let w = w.unwrap();
                let rows = w.global::<AppState>().get_seerr_sheet_seasons();
                change_request_row(&rows, id, |r| r.busy = true);
                let (w, action) = (w.as_weak(), action.to_string());
                slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
                    let rows = w.unwrap().global::<AppState>().get_seerr_sheet_seasons();
                    change_request_row(&rows, id, |r| {
                        r.busy = false;
                        (r.can_answer, r.can_retry) = (false, false);
                        if matches!(action.as_str(), "delete" | "decline") {
                            (r.can_delete, r.request) = (false, 0);
                        } else {
                            (r.status, r.status_label) = ("approved".into(), "On its way".into());
                        }
                    });
                });
            });
        }
        if mode == "insonarr" {
            st.set_seerr_sheet_quality_kept(true);
            st.set_seerr_sheet_quality_note(s("If Sonarr still has this series, it keeps its quality."));
        }
        // Names from people's Radarr and Sonarr set-ups, and many of them.
        if mode == "worst" || mode == "movie-worst" {
            let names = [
                "Any", "SD", "HD-720p", "HD-1080p", "Ultra-HD", "HD - 720p/1080p", "[German] HD Bluray + WEB",
                "Remux + WEB 2160p (Alternative)", "[Anime] Remux-1080p", "SQP-1 WEB (2160p)", "WEB-1080p", "WEB-2160p",
                "UHD Bluray + WEB", "Remux + WEB 1080p", "[French MULTi.VF] HD Bluray + WEB (1080p)", "日本語 1080p",
                "Kids", "Documentaries", "Bluray-576p", "x265 only",
            ];
            let mut options = vec![q("Seerr's default", 0)];
            options.extend(names.iter().zip(1..).map(|(n, i)| q(n, i)));
            st.set_seerr_sheet_qualities(model(options));
            st.set_seerr_sheet_quality(15);
            st.set_seerr_sheet_quality_kept(true);
            st.set_seerr_sheet_quality_note(s("If Sonarr still has this series, it keeps its quality."));
        }
        if mode == "movie-one" {
            st.set_seerr_sheet_qualities(model(vec![q("HD-1080p", 0)]));
            st.set_seerr_sheet_quality_note(s(""));
        }
        if mode == "noquality" {
            st.set_seerr_sheet_qualities(model(vec![q("Seerr's default", 0)]));
            st.set_seerr_sheet_quality_note(s("Couldn't load the choices, so Seerr picks its default."));
        }
        st.set_seerr_sheet_movie(mode.starts_with("movie"));
        st.set_seerr_sheet_loading(mode == "loading");
        st.set_seerr_sheet_busy(mode == "busy");
        // error: the request failed; failed: the seasons didn't load.
        if mode == "error" {
            st.set_seerr_sheet_error(s("You've reached your Seerr request quota. Try again when it resets."));
        }
        if mode == "failed" {
            st.set_seerr_sheet_load_failed(true);
            st.set_seerr_sheet_can_search(true);
            st.set_seerr_sheet_error(s("Seerr couldn't find this series' seasons. Try again, or search for it by name."));
        }
        // Opened a moment after start, as in the app, so it takes focus.
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
            w.unwrap().global::<AppState>().set_seerr_sheet_open(true);
        });
    }

    // ---- Mock behaviour ---------------------------------------------------
    let history: Rc<RefCell<Vec<Screen>>> = Rc::new(RefCell::new(Vec::new()));
    // The screens left with back, for the mouse's forward button.
    let ahead: Rc<RefCell<Vec<Screen>>> = Rc::new(RefCell::new(Vec::new()));

    let navigate = {
        let app = app.as_weak();
        let history = history.clone();
        let ahead = ahead.clone();
        move |to: Screen| {
            let app = app.unwrap();
            let st = app.global::<AppState>();
            let from = st.get_screen();
            if from != to {
                history.borrow_mut().push(from);
                ahead.borrow_mut().clear();
            }
            st.set_screen(to);
            st.set_can_go_back(!history.borrow().is_empty());
        }
    };
    // From the rail: a page that already shows goes to its top.
    let choose = {
        let n = navigate.clone();
        let app = app.as_weak();
        move |to: Screen| {
            let app = app.unwrap();
            let st = app.global::<AppState>();
            if st.get_screen() == to {
                st.set_page_to_top(st.get_page_to_top() + 1);
            }
            n(to);
        }
    };

    {
        let app_w = app.as_weak();
        let history = history.clone();
        let ahead = ahead.clone();
        st.on_back(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if let Some(prev) = history.borrow_mut().pop() {
                ahead.borrow_mut().push(st.get_screen());
                st.set_screen(prev);
            }
            st.set_can_go_back(!history.borrow().is_empty());
        });
    }
    {
        let app_w = app.as_weak();
        let history = history.clone();
        st.on_forward(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if let Some(next) = ahead.borrow_mut().pop() {
                history.borrow_mut().push(st.get_screen());
                st.set_screen(next);
            }
            st.set_can_go_back(!history.borrow().is_empty());
        });
    }
    {
        let app_w = app.as_weak();
        st.on_open_neighbour(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let n: usize = id.trim_start_matches("e2-").parse().unwrap_or(4);
            let mut d = st.get_details();
            d.title = s(&format!("Episode {}", n + 1));
            d.meta = s(&format!("S2 · E{} · 2020 · 48 min", n + 1));
            d.poster = thumb(n as u32);
            d.before = if n == 0 { s("") } else { s(&format!("e2-{}", n - 1)) };
            d.after = if n == 7 { s("") } else { s(&format!("e2-{}", n + 1)) };
            d.id = id;
            // The page before fades out first, as in the app.
            st.set_details_leaving(true);
            let app_w = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(110), move || {
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                st.set_details(d);
                st.set_details_opened(st.get_details_opened().wrapping_add(1));
                let app_w = app.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(1), move || {
                    app_w.unwrap().global::<AppState>().set_details_leaving(false);
                });
            });
        });
        let c = choose.clone();
        st.on_go_home(move || c(Screen::Home));
    }
    if std::env::var("PREVIEW_TOAST_ACTION").is_ok_and(|a| a == "Search") {
        // The not-found toast's Search: opens Search with the title in it.
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_toast_pressed(move |number| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            preview_toasts::end(&app, number);
            st.set_search_text(s("Dusk Season 2"));
            n(Screen::Search);
            st.invoke_search(s("Dusk Season 2"));
        });
    }
    {
        let c = choose.clone();
        st.on_go_search(move || c(Screen::Search));
    }
    {
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_go_calendar(move || {
            let app = app_w.unwrap();
            let again = app.global::<AppState>().get_screen() == Screen::Calendar;
            n(Screen::Calendar);
            // Started on another screen.
            if CALENDAR_STATE.with(|c| c.borrow().is_none()) {
                mock_calendar(&app, false, true);
            }
            with_calendar(|c| c.timeline.page_opened(again, calendar_today()));
            calendar_scrolled(&app);
        });
    }
    {
        let c = choose.clone();
        let app_w = app.as_weak();
        st.on_go_lists(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if st.get_list_tabs().row_count() == 0 {
                st.set_lists_tab(0);
                if st.get_anilist().connected && st.get_simkl().connected {
                    set_my_list(&st, 0);
                } else if simkl_only(&st) {
                    simkl_tabs(&st);
                    set_simkl_lists(&st, 0, "all");
                } else {
                    list_tabs(&st);
                    st.set_lists_only(s(""));
                    set_lists(&st, 0);
                }
            }
            c(Screen::Lists)
        });
    }
    {
        let app_w = app.as_weak();
        let menus = menus.clone();
        st.on_lists_changed(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if simkl_only(&st) {
                return set_simkl_lists(&st, st.get_lists_tab(), menus.borrow()[4].one("type"));
            }
            if st.get_anilist().connected && st.get_simkl().connected {
                set_my_list(&st, st.get_lists_tab());
                if st.get_lists_discovering() && st.get_lists_discover().row_count() == 0 {
                    set_my_discover(&st);
                }
                return;
            }
            set_lists(&st, st.get_lists_tab());
            if st.get_lists_discovering() && st.get_lists_discover().row_count() == 0 {
                set_discover(&st, st.get_seerr_enabled());
            }
        });
    }
    {
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_lists_open(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let mut models = vec![st.get_lists_missing(), st.get_browse_items(), st.get_collection(), st.get_similar()];
            models.extend(st.get_finds().iter().map(|f| f.items));
            models.push(st.get_person_missing());
            models.extend(st.get_lists_discover().iter().map(|r| r.cards));
            models.extend(st.get_discover_rows().iter().map(|r| r.cards));
            let title = models.iter().flat_map(|m| m.iter()).find(|c| c.id == id).map_or_else(|| s("Untitled"), |c| c.title);
            let title = st.get_search_seerr().iter().find(|r| id == format!("{}:{}", r.media_type, r.tmdb_id).as_str()).map_or(title, |r| r.title);
            // The preview's cards don't say which are anime.
            if id.starts_with("al:") {
                set_anime(&st, &title, "missing", false);
            } else {
                set_title(&st, &title, "missing", if st.get_simkl().connected { "simkl" } else { "seerr" });
            }
            n(Screen::Details)
        });
    }
    // AniList's and Simkl's titles come after a beat. "zz" finds nothing.
    {
        let app_w = app.as_weak();
        st.on_find_load_more(move |slot| {
            let finds = app_w.unwrap().global::<AppState>().get_finds();
            let mut f = finds.row_data(slot as usize).unwrap();
            let n = f.items.row_count();
            f.items = model(f.items.iter().chain(find_cards(n, 24)).collect::<Vec<Card>>());
            f.more = n < 150;
            finds.set_row_data(slot as usize, f);
        });
    }
    // Browse: seasons step and more titles arrive after a beat, as in the app.
    {
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_open_browse(move |service, key| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if service == "Simkl" || (service.is_empty() && st.get_simkl().connected) {
                st.set_browse_text(s(""));
                st.set_browse_query(s(""));
                set_simkl_browse(&st, i32::from(key.starts_with("shows")) + 2 * i32::from(key.starts_with("anime")));
                st.set_browse_opened(st.get_browse_opened() + 1);
                return n(Screen::Browse);
            }
            st.set_browse_service(s("AniList"));
            let mut parts = key.split(':').skip(1);
            let season = parts.next().and_then(|q| SEASON_NAMES.iter().position(|n| n.eq_ignore_ascii_case(q))).map_or(0, |i| i as i32 + 1);
            set_browse(&st, season, parts.next().and_then(|y| y.parse().ok()).unwrap_or(0));
            st.set_browse_text(s(""));
            st.set_browse_query(s(""));
            st.set_browse_opened(st.get_browse_opened() + 1);
            n(Screen::Browse)
        });
    }
    {
        let go = {
            let app_w = app.as_weak();
            Rc::new(move |season: i32, year: i32| {
                let st = app_w.unwrap();
                let st = st.global::<AppState>();
                let items = st.get_browse_items();
                set_browse(&st, season, year);
                st.set_browse_items(items);
                st.set_browse_loading(true);
                st.set_browse_refreshing(true);
                let app_w = app_w.clone();
                slint::Timer::single_shot(std::time::Duration::from_millis(450), move || {
                    let app = app_w.unwrap();
                    let st = app.global::<AppState>();
                    st.set_browse_loading(false);
                    st.set_browse_refreshing(false);
                    set_browse(&st, season, year);
                });
            })
        };
        let year_of = |st: &AppState| st.get_browse_title().split(' ').next_back().and_then(|y| y.parse::<i32>().ok()).unwrap_or(0);
        let (app_w, g) = (app.as_weak(), go.clone());
        st.on_browse_pick_kind(move |i| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if i == 2 && st.get_anilist().connected {
                st.set_browse_service(s("AniList"));
                return g(0, 0);
            }
            set_simkl_browse(&st, i);
        });
        let (app_w, g) = (app.as_weak(), go.clone());
        st.on_browse_pick_season(move |i| {
            let app = app_w.unwrap();
            let year = year_of(&app.global::<AppState>());
            g(i, if year == 0 { 2026 } else { year });
        });
        let (app_w, g) = (app.as_weak(), go.clone());
        st.on_browse_step(move |by| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let (season, year) = (st.get_browse_season(), year_of(&st));
            if season == 0 {
                g(0, year + by);
            } else {
                let at = year * 4 + season - 1 + by;
                g(at % 4 + 1, at / 4);
            }
        });
        let g = go.clone();
        st.on_browse_this_season(move || g(4, 2026));
        let g = go.clone();
        st.on_browse_all_years(move || g(0, 0));
        // Any text finds something, except "zz".
        let app_w = app.as_weak();
        let menus = menus.clone();
        st.on_browse_search(move |text| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let query = text.trim();
            if st.get_browse_query().is_empty() != query.is_empty() {
                let menu = filters::browse_menu((1960..=2027).rev(), !query.is_empty());
                st.set_browse_filters(menu.to_ui());
                st.set_browse_filter_label(menu.label("sort").into());
                menus.borrow_mut()[5] = menu;
            }
            st.set_browse_query(s(query));
            go(0, 0);
            if query == "zz" {
                let app_w = app.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(460), move || {
                    let app = app_w.unwrap();
                    let st = app.global::<AppState>();
                    st.set_browse_items(model(Vec::new()));
                    st.set_browse_has_more(false);
                });
            }
        });
        let app_w = app.as_weak();
        st.on_browse_load_more(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_browse_loading(true);
            let app_w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                let have = st.get_browse_items();
                let more = browse_cards(st.get_browse_season(), 2026, have.row_count(), 24, true);
                if let Some(v) = have.as_any().downcast_ref::<VecModel<Card>>() {
                    v.extend(more);
                }
                st.set_browse_loading(false);
                st.set_browse_has_more(have.row_count() < 72);
            });
        });
    }
    {
        let app_w = app.as_weak();
        st.on_lists_plan(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let mut a = st.get_anime();
            if a.id == id {
                a.plan = s("");
                st.set_anime(a);
                st.set_tracker_lines(model(vec![TrackerLine { service: s("AniList"), state: s("planned"), label: s("Planning"), id: s("al:154587"), ..Default::default() }]));
            }
            let models = st.get_lists_discover().iter().map(|r| r.cards).chain(st.get_finds().iter().map(|f| f.items)).chain([st.get_browse_items(), st.get_collection(), st.get_similar()]).collect::<Vec<_>>();
            for cards in models {
                for i in 0..cards.row_count() {
                    let mut c = cards.row_data(i).unwrap();
                    if c.list_id == id {
                        c.list_add = s("");
                        c.subtitle = s(&format!("{} · On Planning", c.subtitle));
                        preview_toasts::say(&app, &format!("Added {} to Planning", c.title));
                        cards.set_row_data(i, c);
                    }
                }
            }
        });
    }
    {
        let c = choose.clone();
        st.on_go_settings(move || c(Screen::Settings));
    }
    {
        let c = choose.clone();
        st.on_go_downloads(move || c(Screen::Downloads));
    }
    {
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_open_download_show(move |_| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_episode_target(st.get_download_show_play_id());
            st.set_details_opened(st.get_details_opened().wrapping_add(1));
            n(Screen::Details);
        });
        let app_w = app.as_weak();
        st.on_download_show_act(move |v| {
            eprintln!("download-show-act: {v}");
            if v == 3 {
                preview_toasts::say(&app_w.unwrap(), "^Deleted 6 downloads");
            }
        });
    }
    {
        let n = navigate.clone();
        let app_w = app.as_weak();
        st.on_open_person(move |m| {
            set_person(&app_w.unwrap().global::<AppState>(), &m);
            n(Screen::Person);
        });
    }
    {
        let n = navigate.clone();
        let c = choose.clone();
        let app_w = app.as_weak();
        // Library id -> its cards and place, as the app keeps them.
        let left: RefCell<std::collections::HashMap<SharedString, (ModelRc<Card>, f32)>> = RefCell::default();
        st.on_open_library(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            // It stays set on the other screens here, so it is the grid's.
            let held = st.get_current_library_id();
            if held == id {
                return c(Screen::Library);
            }
            left.borrow_mut().insert(held, (st.get_library_items(), st.get_library_y()));
            let kept = left.borrow_mut().remove(&id);
            st.set_library_opens_at(kept.as_ref().map_or(0.0, |k| k.1));
            let name = st
                .get_libraries()
                .iter()
                .find(|l| l.id == id)
                .map(|l| l.name.clone())
                .unwrap_or_default();
            st.set_library_title(name);
            st.set_current_library_id(id.clone());
            st.set_library_openings(st.get_library_openings() + 1);
            if let Some((cards, _)) = kept {
                st.set_library_items(cards);
                return n(Screen::Library);
            }
            // Like the app: open on the placeholders, then add the cards
            // to the same model when the "fetch" returns.
            let shows = id.as_str() == "lib-shows" || id.as_str() == "lib-anime";
            let cards = if shows { show_cards(20) } else { movie_cards(24, 0) };
            st.set_library_items(model(Vec::new()));
            st.set_library_has_more(!shows);
            st.set_library_loading(true);
            n(Screen::Library);
            let app_w2 = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
                let app = app_w2.unwrap();
                let st = app.global::<AppState>();
                if let Some(vec) = st.get_library_items().as_any().downcast_ref::<VecModel<Card>>() {
                    vec.extend(cards);
                }
                st.set_library_loading(false);
            });
        });
    }
    {
        let n = navigate.clone();
        let set_series = set_series.clone();
        let app_w = app.as_weak();
        let page_w = app.as_weak();
        st.on_open_page(move |id, kind| page_w.unwrap().global::<AppState>().invoke_open_item(id, kind));
        st.on_open_item(move |id, kind| {
            set_series(matches!(kind.as_str(), "series" | "episode"));
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_episode_target(if kind.as_str() == "episode" { s(&preview_episode()) } else { s("") });
            show_season(&st, false);
            st.set_details_opened(st.get_details_opened().wrapping_add(1));
            n(Screen::Details);
            // PREVIEW_DETAILS_POSTER=<ms>: the library's own poster, which isn't
            // the one on the card, arrives that long after the click.
            let own = std::env::var("PREVIEW_DETAILS_POSTER").ok().and_then(|v| v.parse::<u64>().ok());
            if let Some(ms) = own {
                let w = app_w.clone();
                slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                    let app = w.unwrap();
                    let st = app.global::<AppState>();
                    let mut d = st.get_details();
                    d.poster = poster(5);
                    d.has_poster = true;
                    st.set_details(d);
                });
            }
            // PREVIEW_DETAILS_LOAD=<ms>: the page loads for that long, as
            // over the network, then shows the clicked card's artwork.
            if let Some(ms) = std::env::var("PREVIEW_DETAILS_LOAD").ok().and_then(|v| v.parse::<u64>().ok()) {
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                let image = st
                    .get_home_rows()
                    .iter()
                    .flat_map(|r| r.cards.iter().collect::<Vec<_>>())
                    .chain(st.get_library_items().iter())
                    .find(|c| c.id == id)
                    .map(|c| c.image);
                st.set_details_loading(true);
                let mut d = st.get_details();
                d.has_poster = false;
                st.set_details(d);
                let w = app_w.clone();
                slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                    let app = w.unwrap();
                    let st = app.global::<AppState>();
                    let mut d = st.get_details();
                    if let Some(img) = image.clone() {
                        d.poster = img;
                    }
                    st.set_details(d);
                    st.set_details_loading(false);
                    if own.is_some() {
                        return;
                    }
                    let w = w.clone();
                    // The artwork arrives a moment after the page.
                    slint::Timer::single_shot(std::time::Duration::from_millis(120), move || {
                        let app = w.unwrap();
                        let st = app.global::<AppState>();
                        let mut d = st.get_details();
                        d.has_poster = true;
                        st.set_details(d);
                    });
                });
            }
        });
    }
    {
        // To a letter: among the cards there are, by their mock titles. Or to
        // the end, with the rest of the 96 there can be.
        let app_w = app.as_weak();
        let ask = Rc::new(std::cell::Cell::new(0));
        let ask2 = ask.clone();
        let ask3 = ask.clone();
        let jump_ms = || std::env::var("PREVIEW_LETTER_LOAD").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        st.on_library_letter(move |key, held| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let letter = key.to_lowercase();
            if !st.get_library_by_title() || letter.chars().count() != 1 || !letter.chars().all(char::is_alphabetic) {
                return false;
            }
            if held {
                return true;
            }
            ask.set(ask.get() + 1);
            let (mine, ask) = (ask.get(), ask.clone());
            st.set_library_jumping(true);
            let app_w = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(jump_ms()), move || {
                if ask.get() != mine {
                    return;
                }
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                st.set_library_jumping(false);
                match st.get_library_items().iter().position(|c| sort_title(&c.title).starts_with(&letter)) {
                    Some(i) => st.set_library_jump_to(i as i32),
                    None => {
                        preview_toasts::say(&app, &format!("?Nothing here starts with {}", letter.to_uppercase()));
                    }
                }
            });
            true
        });
        let app_w = app.as_weak();
        st.on_library_to_end(move || {
            ask3.set(ask3.get() + 1);
            let (mine, ask) = (ask3.get(), ask3.clone());
            app_w.unwrap().global::<AppState>().set_library_jumping(true);
            let app_w = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(jump_ms()), move || {
                if ask.get() != mine {
                    return;
                }
                let app = app_w.unwrap();
                let st = app.global::<AppState>();
                let items = st.get_library_items();
                if let Some(vec) = items.as_any().downcast_ref::<VecModel<Card>>() {
                    let n = vec.row_count() as u32;
                    vec.extend(movie_cards(96u32.saturating_sub(n) as _, n));
                }
                st.set_library_has_more(false);
                st.set_library_jumping(false);
                st.set_library_jump_to(items.row_count() as i32);
            });
        });
        let app_w = app.as_weak();
        st.on_library_letter_cancel(move || {
            ask2.set(ask2.get() + 1);
            app_w.unwrap().global::<AppState>().set_library_jumping(false);
        });
    }
    {
        let app_w = app.as_weak();
        st.on_library_load_more(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let items = st.get_library_items();
            let n = items.row_count();
            if n >= 96 {
                st.set_library_has_more(false);
                return;
            }
            st.set_library_loading(true);
            let app_w2 = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
                let app = app_w2.unwrap();
                let st = app.global::<AppState>();
                // Appended to the same model, as the app does.
                if let Some(vec) = st.get_library_items().as_any().downcast_ref::<VecModel<Card>>() {
                    vec.extend(movie_cards(24, n as u32));
                }
                st.set_library_loading(false);
            });
        });
    }
    {
        let app_w = app.as_weak();
        st.on_select_season(move |i| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            // As the app: the old season stays (dimmed) until the new one lands.
            st.set_episodes_loading(true);
            let app_w2 = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(450), move || {
                let app = app_w2.unwrap();
                let st = app.global::<AppState>();
                set_season(&st, episodes(i));
                st.set_episodes_loading(false);
            });
        });
    }
    {
        // Try again on a page that didn't load: loads it after a beat.
        let app_w = app.as_weak();
        st.on_details_retry(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_details_error(s(""));
            st.set_details_loading(true);
            let app_w2 = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
                let app = app_w2.unwrap();
                let st = app.global::<AppState>();
                set_details_tinted(&st, movie_details("m5", false));
                set_details_extras(&st, false);
                st.set_details_loading(false);
            });
        });
    }
    // PREVIEW_WAITING=<n>: requests that wait for an answer.
    st.set_requests_waiting(std::env::var("PREVIEW_WAITING").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    // Some are in Downloads already.
    st.on_card_download_state(|id, kind| match kind.as_str() {
        "movie" | "episode" if id.ends_with('2') => s("show"),
        "movie" | "episode" | "series" => s("add"),
        _ => s(""),
    });
    st.on_plays_here(|id| id.ends_with('2'));
    st.on_library_known(|_| true);
    st.on_card_download(|id, kind, title| eprintln!("card-download: {id}, {kind}, {title}"));
    // The card actions menu: watched states and Continue Watching change
    // on the cards, as the app does before the server answers.
    {
        let app_w = app.as_weak();
        st.on_card_action(move |action, id, _kind| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let mut models: Vec<ModelRc<Card>> = st.get_home_rows().iter().map(|r| r.cards).collect();
            models.push(st.get_library_items());
            for m in models {
                for i in 0..m.row_count() {
                    let Some(mut c) = m.row_data(i) else { continue };
                    if c.id != id {
                        continue;
                    }
                    match action.as_str() {
                        "watched" | "unwatched" => {
                            c.played = action == "watched";
                            if c.played {
                                c.progress = 0.0;
                                c.unplayed_count = 0;
                            }
                            m.set_row_data(i, c);
                        }
                        "favourite" | "unfavourite" => {
                            c.favourite = action == "favourite";
                            m.set_row_data(i, c);
                        }
                        "unresume" => {
                            if let Some(v) = m.as_any().downcast_ref::<VecModel<Card>>() {
                                v.remove(i);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
            }
            if action == "watched" {
                preview_toasts::say(&app, "^Marked as watched");
            }
        });
    }
    {
        // Several episodes at once: the episodes shown change, and the toast
        // offers Undo.
        let app_w = app.as_weak();
        let mark = move |upto: Option<slint::SharedString>, message: &str| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let n = SEASON.with_borrow(|(all, _)| upto.and_then(|id| all.iter().position(|e| e.id == id)).map_or(all.len(), |i| i + 1));
            let ids: Vec<_> = SEASON.with_borrow(|(all, _)| all[..n].iter().map(|e| e.id.clone()).collect());
            change_episodes(&st, |e| ids.contains(&e.id), |e| (e.played, e.progress) = (true, 0.0));
            preview_toasts::say(&app, &format!("^{message}"));
        };
        let m = mark.clone();
        st.on_mark_season(move |_| m(None, "Marked Season 1 as watched"));
        st.on_mark_up_to(move |id| mark(Some(id), "Marked 14 episodes as watched, up to S2 · E4"));
    }
    {
        let app_w = app.as_weak();
        st.on_set_favourite(move |_id, on| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let mut d = st.get_details();
            d.favourite = on;
            st.set_details(d);
        });
    }
    {
        let app_w = app.as_weak();
        st.on_toggle_played(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            if st.get_episodes().iter().any(|e| e.id == id) {
                return change_episodes(&st, |e| e.id == id, |e| (e.played, e.progress) = (!e.played, 0.0));
            }
            let mut d = st.get_details();
            let left_off = d.progress > 0.0;
            d.played = !d.played;
            d.can_restart = false;
            d.progress = 0.0;
            if d.played && left_off {
                d.play_label = s("Play");
            }
            set_details_tinted(&st, d.clone());
            if d.played && left_off {
                preview_toasts::say(&app, &format!("^Marked {} as watched", d.title));
            } else if !d.played {
                preview_toasts::say(&app, "Marked as unwatched");
            }
        });
    }
    {
        let app_w = app.as_weak();
        let n = navigate.clone();
        st.on_play(move |_id, _resume| {
            let app = app_w.unwrap();
            app.set_video_frame(backdrop(3));
            app.set_media_title(s("Meridian"));
            app.global::<AppState>().set_player_subtitle(s("S2 · E5 · Low Water"));
            app.global::<AppState>().set_player_safe_subtitle(s("S2 · E5"));
            app.set_duration(2712.0);
            app.set_position(1645.0);
            app.set_buffered(1890.0);
            app.set_paused(false);
            n(Screen::Player);
        });
    }
    {
        let app_w = app.as_weak();
        let history = history.clone();
        st.on_stop_playback(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let prev = history.borrow_mut().pop().unwrap_or(Screen::Home);
            st.set_screen(prev);
            st.set_can_go_back(!history.borrow().is_empty());
        });
    }
    {
        let app_w = app.as_weak();
        st.on_search_went_offline(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_search_offline(true);
            st.set_search_library(model(download_results(&st.get_search_text().to_lowercase())));
        });
    }
    {
        let app_w = app.as_weak();
        st.on_search(move |text| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let q = text.to_lowercase();
            if q.is_empty() {
                st.set_search_offline(false);
                st.set_search_library(model(Vec::new()));
                st.set_search_own(model(Vec::new()));
                st.set_search_seerr(model(Vec::new()));
                return;
            }
            if st.get_offline() {
                st.set_search_offline(true);
                st.set_search_library(model(download_results(&q)));
                return;
            }
            st.set_search_offline(false);
            let lib: Vec<Card> = movie_cards(24, 0)
                .into_iter()
                .chain(show_cards(20))
                .filter(|c| c.title.to_lowercase().contains(&q))
                .map(search_card)
                .collect();
            st.set_search_library(model(lib));
            st.set_search_own(model(search_own(18, false).into_iter().filter(|c| c.title.to_lowercase().contains(&q)).collect()));
            let seerr: Vec<SeerrResult> = seerr_results()
                .into_iter()
                .filter(|r| r.title.to_lowercase().contains(&q))
                .collect();
            st.set_search_seerr(model(seerr));
        });
    }
    {
        let app_w = app.as_weak();
        // The server takes a moment to answer.
        let set = |ui: &slint::Weak<AppWindow>, id: &str, status: &str| {
            let app = ui.unwrap();
            let st = app.global::<AppState>();
            let mut models = vec![match st.get_screen() {
                Screen::Lists => st.get_lists_missing(),
                Screen::Person => st.get_person_missing(),
                _ => st.get_collection(),
            }];
            models.extend([st.get_similar(), st.get_browse_items(), st.get_search_own()]);
            models.extend(st.get_finds().iter().map(|f| f.items));
            models.extend(st.get_lists_discover().iter().map(|r| r.cards));
            let mut a = st.get_anime();
            if a.id == id {
                a.request = s(status);
                st.set_anime(a);
            }
            for cards in models {
                for i in 0..cards.row_count() {
                    let mut c = cards.row_data(i).unwrap();
                    if c.id == id {
                        c.status = s(status);
                        if status == "requested" {
                            preview_toasts::say(&app, &format!("^Requested {}", c.title));
                        }
                        cards.set_row_data(i, c);
                    }
                }
            }
        };
        st.on_request_card(move |id| {
            set(&app_w, &id, "requesting");
            let app_w = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(1500), move || set(&app_w, &id, "requested"));
        });
    }
    {
        let app_w = app.as_weak();
        st.on_request(move |id, _mt| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let v: Vec<SeerrResult> = st
                .get_search_seerr()
                .iter()
                .map(|mut r| {
                    if r.tmdb_id == id {
                        r.status = s("pending");
                        r.status_label = s("Requested");
                    }
                    r
                })
                .collect();
            st.set_search_seerr(model(v));
            preview_toasts::say(&app, "^Requested");
        });
    }
    {
        let app_w = app.as_weak();
        st.on_set_volume(move |v| app_w.unwrap().global::<AppState>().set_volume(v));
    }
    {
        let app_w = app.as_weak();
        st.on_set_audio(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let v: Vec<Track> = st.get_audio_tracks().iter().map(|mut t| { t.selected = t.id == id; t }).collect();
            st.set_audio_tracks(model(v));
        });
    }
    {
        let app_w = app.as_weak();
        st.on_set_subtitle(move |id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let v: Vec<Track> = st.get_subtitle_tracks().iter().map(|mut t| { t.selected = t.id == id; t }).collect();
            st.set_subtitle_tracks(model(v));
        });
    }
    {
        let app_w = app.as_weak();
        let n = navigate.clone();
        st.on_sign_in(move |_url, _user, _pass| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_signin_busy(true);
            st.set_signin_error(s(""));
            let app_w2 = app_w.clone();
            let n = n.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
                app_w2.unwrap().global::<AppState>().set_signin_busy(false);
                n(Screen::Home);
            });
        });
    }
    {
        let app_w = app.as_weak();
        st.on_signin_cancel(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_signin_busy(false);
            st.set_quick_connect(QuickConnectStage::None);
        });
    }
    {
        // A code after 0.7 s, which expires 4 s later. A second one is approved.
        let app_w = app.as_weak();
        let n = navigate.clone();
        st.on_quick_connect_start(move |_url| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            let again = st.get_quick_connect() == QuickConnectStage::Expired;
            st.set_signin_busy(true);
            st.set_signin_error(s(""));
            st.set_quick_connect(if again { QuickConnectStage::Renewing } else { QuickConnectStage::Asking });
            let step = |ms, from: &'static [QuickConnectStage], to, then: Box<dyn Fn(&AppState)>| {
                let app_w = app_w.clone();
                slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
                    let app = app_w.unwrap();
                    let st = app.global::<AppState>();
                    if from.contains(&st.get_quick_connect()) {
                        st.set_quick_connect(to);
                        then(&st);
                    }
                });
            };
            step(700, &[QuickConnectStage::Asking, QuickConnectStage::Renewing], QuickConnectStage::Waiting, Box::new(move |st| {
                st.set_quick_connect_code(s(if again { "705128" } else { "482913" }));
                st.set_quick_connect_seconds_left(600);
            }));
            if again {
                let n = n.clone();
                step(3700, &[QuickConnectStage::Waiting], QuickConnectStage::Approved, Box::new(|_| {}));
                step(4700, &[QuickConnectStage::Approved], QuickConnectStage::Approved, Box::new(move |_| n(Screen::Home)));
            } else {
                step(4700, &[QuickConnectStage::Waiting], QuickConnectStage::Expired, Box::new(|st| st.set_signin_busy(false)));
            }
        });
    }
    {
        let app_w = app.as_weak();
        st.on_sign_out(move || app_w.unwrap().global::<AppState>().set_screen(Screen::Signin));
    }
    {
        let app_w = app.as_weak();
        st.on_simkl_connect(move |_id| {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_simkl_pin(s("BDWP-HQPK"));
            st.set_simkl_pin_url(s("https://simkl.com/pin"));
            st.set_simkl_pin_seconds_left(300);
        });
    }
    {
        let app_w = app.as_weak();
        st.on_simkl_cancel(move || app_w.unwrap().global::<AppState>().set_simkl_pin(s("")));
    }
    {
        let app_w = app.as_weak();
        st.on_simkl_disconnect(move || {
            app_w.unwrap().global::<AppState>().set_simkl(ServiceStatus { connected: false, busy: false, label: s("Not connected") })
        });
    }
    {
        let app_w = app.as_weak();
        st.on_seerr_disconnect(move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            st.set_seerr(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
            st.set_seerr_enabled(false);
        });
    }
    st.on_open_url(|url| eprintln!("open-url: {url}"));
    title_menu::init(&app);
    app.global::<AppState>().on_pills_score(|lines| {
        let score = lines.iter().find_map(|l| l.score.parse::<f32>().ok().map(|n| if n > 10.0 { n } else { n * 10.0 } as i32));
        if lines.iter().any(|l| !l.id.is_empty()) { score.unwrap_or(0) } else { -1 }
    });
    st.on_open_title_site(|site| eprintln!("open-title-site: {site}"));
    {
        let app_w = app.as_weak();
        st.on_open_on_seerr(move |id| {
            eprintln!("open-on-seerr: {id}");
            app_w.unwrap().global::<AppState>().set_seerr_opening(id);
            let app_w = app_w.clone();
            slint::Timer::single_shot(std::time::Duration::from_secs(2), move || app_w.unwrap().global::<AppState>().set_seerr_opening(s("")));
        });
    }

    // Player transport mock
    st.on_hold_speed(|on| {
        eprintln!("hold-speed: {on}");
        on
    });
    {
        let app_w = app.as_weak();
        app.on_toggle_pause(move || {
            let app = app_w.unwrap();
            app.set_paused(!app.get_paused());
            eprintln!("paused: {}", app.get_paused());
            let st = app.global::<AppState>();
            // As in the app, except over the last seconds, which wait with the video.
            if app.get_paused() && st.get_up_next_seconds() > 0 && !st.get_up_next_ending() {
                st.set_up_next_seconds(0);
                say_low(&app, "Countdown stopped");
            }
        });
    }
    {
        let app_w = app.as_weak();
        app.on_frame_step(move |forward, _| {
            let app = app_w.unwrap();
            if app.get_paused() {
                app.set_position(app.get_position() + if forward { 1.0 } else { -1.0 } / 24.0);
            }
            app.get_paused()
        });
    }
    {
        let app_w = app.as_weak();
        app.on_seek_relative(move |d, _| {
            let app = app_w.unwrap();
            app.set_position((app.get_position() + d).clamp(0.0, app.get_duration()));
        });
    }
    {
        let app_w = app.as_weak();
        app.on_seek_absolute(move |t, _| app_w.unwrap().set_position(t));
        // The chapter keys, on the made-up chapters.
        let app_w = app.as_weak();
        app.on_chapter_step(move |forward| {
            let app = app_w.unwrap();
            let pos = app.get_position();
            let mut times = app.global::<AppState>().get_chapters().iter().map(|c| c.time).collect::<Vec<_>>().into_iter();
            let to = if forward { times.find(|t| *t > pos + 0.5) } else { times.rfind(|t| *t < pos - 3.0) };
            if let Some(t) = to {
                app.set_position(t);
            }
            to.unwrap_or(-1.0)
        });
        let app_w = app.as_weak();
        app.on_chapter_name(move |at| {
            let chapters = app_w.unwrap().global::<AppState>().get_chapters();
            chapters.iter().filter(|c| c.time <= at + 0.01).last().map_or(s(""), |c| c.title)
        });
    }
    {
        let app_w = app.as_weak();
        app.on_toggle_fullscreen(move || {
            let app = app_w.unwrap();
            let full = !app.window().is_fullscreen();
            app.window().set_fullscreen(full);
            app.set_fullscreen(full);
        });
    }

    // Home's load sequence: PREVIEW_HOME_LOAD=<ms> shows the placeholders,
    // then the page after that long (and Seerr's rows 600 ms later).
    // PREVIEW_HOME_REFRESHING=1 shows the reload indicator.
    if std::env::var("PREVIEW_REDUCE_MOTION").is_ok() {
        app.global::<Prefs>().set_reduce_motion(true);
    }
    if std::env::var("PREVIEW_HOME_REFRESHING").is_ok() {
        app.global::<AppState>().set_home_refreshing(true);
    }
    // PREVIEW_LIBRARY_REFRESHING=1: a sort or filter change still loading.
    if std::env::var("PREVIEW_LIBRARY_REFRESHING").is_ok() {
        app.global::<AppState>().set_library_refreshing(true);
        app.global::<AppState>().set_library_loading(true);
    }
    // PREVIEW_NO_SEERR=1, PREVIEW_NO_ANILIST=1: not connected.
    if std::env::var("PREVIEW_NO_SEERR").is_ok() {
        let st = app.global::<AppState>();
        st.set_seerr(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
        st.set_seerr_enabled(false);
        st.set_discover_rows(model(Vec::new()));
    }
    if std::env::var("PREVIEW_NO_ANILIST").is_ok() {
        app.global::<AppState>().set_anilist(ServiceStatus { connected: false, busy: false, label: s("Not connected") });
    }
    mock_discover_rows(&app);
    mock_search_sections(&app);
    let arrangement = mock_home_rows(&app);
    home_rows::arrange(&app, &arrangement.borrow(), &mock_libraries());
    let _load_timer = slint::Timer::default();
    let _late_timer = slint::Timer::default();
    if let Some(ms) = std::env::var("PREVIEW_HOME_LOAD").ok().and_then(|v| v.parse::<u64>().ok()) {
        let st = app.global::<AppState>();
        let rows = st.get_home_rows();
        let discover = st.get_discover_rows();
        st.set_home_rows(model(Vec::new()));
        st.set_discover_rows(model(Vec::new()));
        home_rows::arrange(&app, &arrangement.borrow(), &mock_libraries());
        st.set_home_loading(true);
        let w = app.as_weak();
        let arr = arrangement.clone();
        _load_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(ms), move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_home_enter(true);
            st.set_home_loading(false);
            st.set_home_rows(rows.clone());
            home_rows::arrange(&app, &arr.borrow(), &mock_libraries());
        });
        let w = app.as_weak();
        let arr = arrangement.clone();
        _late_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(ms + 600), move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_home_enter(true);
            st.set_discover_rows(discover.clone());
            home_rows::arrange(&app, &arr.borrow(), &mock_libraries());
        });
    }

    if std::env::var("PREVIEW_AWAY").is_ok() {
        let st = app.global::<AppState>();
        let away = |name: &str| ServiceStatus { connected: true, busy: false, label: kuragari_core::away::label(name).into() };
        st.set_simkl(away("Simkl"));
        st.set_simkl_away(true);
        st.set_anilist(away("AniList"));
        st.set_anilist_away(true);
        st.set_seerr(away("Seerr"));
        st.set_seerr_away(true);
        st.set_discover_rows(model(Vec::new()));
        home_rows::arrange(&app, &arrangement.borrow(), &mock_libraries());
    }

    // PREVIEW_PAGE_LOAD=<ms>: the page shows its placeholders for that long,
    // then what it holds arrives.
    if let Some(ms) = std::env::var("PREVIEW_PAGE_LOAD").ok().and_then(|v| v.parse::<u64>().ok()) {
        let st = app.global::<AppState>();
        let (tabs, have, missing) = (st.get_list_tabs(), st.get_lists_have(), st.get_lists_missing());
        let discover = st.get_lists_discover();
        let discovering = st.get_lists_discovering();
        let browse = st.get_browse_items();
        let person = st.get_person();
        let (titles, more_titles) = (st.get_person_library(), st.get_person_missing());
        let weeks = st.get_calendar_weeks();
        let (found, requestable) = (st.get_search_library(), st.get_search_seerr());
        let requests = st.get_requests_list();
        let loading = move |st: &AppState, on: bool| {
            st.set_lists_loading(on && !discovering);
            st.set_lists_discover_loading(on && discovering);
            st.set_browse_loading(on);
            st.set_person_loading(on);
            st.set_calendar_loading(on);
            st.set_search_busy(on);
            st.set_requests_loading(on);
        };
        loading(&st, true);
        if discovering {
            st.set_lists_discover(model(Vec::new()));
        } else {
            st.set_list_tabs(model(Vec::new()));
            st.set_lists_have(model(Vec::new()));
            st.set_lists_missing(model(Vec::new()));
        }
        st.set_browse_items(model(Vec::new()));
        st.set_person(PersonInfo { has_image: false, meta: s(""), overview: s(""), ..person.clone() });
        st.set_person_library(model(Vec::new()));
        st.set_person_missing(model(Vec::new()));
        st.set_calendar_weeks(model(Vec::new()));
        st.set_search_library(model(Vec::new()));
        st.set_search_seerr(model(Vec::new()));
        st.set_requests_list(model(Vec::new()));
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            let Some(app) = w.upgrade() else { return };
            let st = app.global::<AppState>();
            loading(&st, false);
            st.set_list_tabs(tabs.clone());
            st.set_lists_have(have.clone());
            st.set_lists_missing(missing.clone());
            st.set_lists_discover(discover.clone());
            st.set_browse_items(browse.clone());
            st.set_person(person.clone());
            st.set_person_library(titles.clone());
            st.set_person_missing(more_titles.clone());
            st.set_calendar_weeks(weeks.clone());
            st.set_search_library(found.clone());
            st.set_search_seerr(requestable.clone());
            st.set_requests_list(requests.clone());
        });
    }

    // PREVIEW_KEYS=down,down,... presses those keys 600 ms in (for the
    // first-arrow key pills); names: up, down, left, right, menu, enter, esc,
    // tab, backtab, pageup, pagedown, home, end, or one letter.
    if let Ok(keys) = std::env::var("PREVIEW_KEYS") {
        let mut at = 600;
        for k in keys.split(',').map(str::to_string) {
            if let Some(ms) = k.strip_prefix("wait").and_then(|ms| ms.parse::<u64>().ok()) {
                at += ms;
                continue;
            }
            let w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(at), move || {
                use slint::platform::{Key, WindowEvent};
                let Some(app) = w.upgrade() else { return };
                let k = k.as_str();
                let text: slint::SharedString = match k {
                    "up" => Key::UpArrow.into(),
                    "down" => Key::DownArrow.into(),
                    "left" => Key::LeftArrow.into(),
                    "right" => Key::RightArrow.into(),
                    "menu" => Key::Menu.into(),
                    "tab" => Key::Tab.into(),
                    "backtab" => Key::Backtab.into(),
                    // Held until the end of the list.
                    "alt" | "shift" => {
                        let text = if k == "alt" { Key::Alt.into() } else { Key::Shift.into() };
                        app.window().dispatch_event(WindowEvent::KeyPressed { text });
                        return;
                    }
                    "enter" => Key::Return.into(),
                    "esc" => Key::Escape.into(),
                    "pageup" => Key::PageUp.into(),
                    "pagedown" => Key::PageDown.into(),
                    "home" => Key::Home.into(),
                    "end" => Key::End.into(),
                    other => other.into(),
                };
                app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                app.window().dispatch_event(WindowEvent::KeyReleased { text });
            });
        }
    }
    // PREVIEW_CLICK=<x>,<y>,<ms>[;<x>,<y>,<ms>...]: clicks there after that
    // long (as the pointer would), e.g. on a card to watch the poster handoff.
    // A fourth number holds the button down that long, to watch the press.
    let clicks: Vec<(f32, f32, u64, u64)> = std::env::var("PREVIEW_CLICK")
        .unwrap_or_default()
        .split(';')
        .filter_map(|c| {
            let p: Vec<f32> = c.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            (p.len() >= 3).then(|| (p[0], p[1], p[2] as u64, p.get(3).map_or(0, |h| *h as u64)))
        })
        .collect();
    for (x, y, ms, hold) in clicks {
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            use slint::platform::{PointerEventButton, WindowEvent};
            let app = w.unwrap();
            let position = slint::LogicalPosition::new(x, y);
            let win = app.window();
            win.dispatch_event(WindowEvent::PointerMoved { position });
            win.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            let release = move |app: &AppWindow| {
                app.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            };
            if hold == 0 {
                release(&app);
            } else {
                let w = app.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(hold), move || release(&w.unwrap()));
            }
        });
    }
    // PREVIEW_OFFLINE_FLIPS=<ms>,<ms>,...: the server goes away or comes back
    // at each of those times.
    for ms in std::env::var("PREVIEW_OFFLINE_FLIPS").unwrap_or_default().split(',').filter_map(|v| v.parse::<u64>().ok()) {
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            st.set_offline(!st.get_offline());
        });
    }
    // PREVIEW_DRAG=<x>,<y>,<x2>,<y2>,<ms>[,<hold>]: presses at x,y after that
    // long, moves to x2,y2 and lets go (after <hold> ms), e.g. on a handle
    // in Settings' Rows on Home.
    if let Ok(d) = std::env::var("PREVIEW_DRAG") {
        let p: Vec<f32> = d.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if p.len() >= 5 {
            let w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(p[4] as u64), move || {
                use slint::platform::{PointerEventButton, WindowEvent};
                let app = w.unwrap();
                let start = slint::LogicalPosition::new(p[0], p[1]);
                let end = slint::LogicalPosition::new(p[2], p[3]);
                let win = app.window();
                win.dispatch_event(WindowEvent::PointerMoved { position: start });
                win.dispatch_event(WindowEvent::PointerPressed { position: start, button: PointerEventButton::Left });
                win.dispatch_event(WindowEvent::PointerMoved { position: end });
                let w = app.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(p.get(5).map_or(0, |h| *h as u64)), move || {
                    w.unwrap().window().dispatch_event(WindowEvent::PointerReleased { position: end, button: PointerEventButton::Left });
                });
            });
        }
    }
    // PREVIEW_DOWNLOADS_EDIT=<ms>: the second show and movie are deleted.
    if let Some(ms) = std::env::var("PREVIEW_DOWNLOADS_EDIT").ok().and_then(|v| v.parse::<u64>().ok()) {
        let app_w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            let app = app_w.unwrap();
            let st = app.global::<AppState>();
            for groups in [st.get_download_shows(), st.get_download_movies()] {
                if let Some(m) = groups.as_any().downcast_ref::<VecModel<DownloadGroup>>().filter(|m| m.row_count() > 1) {
                    m.remove(1);
                }
            }
        });
    }
    // PREVIEW_HOME_RELOAD=<ms>: Home reloads after that long, as after
    // playing something: the third Continue Watching card moves to the
    // front and the last one goes, Next Up loses its first card and gains
    // one, and the banner's slides change.
    if let Some(ms) = std::env::var("PREVIEW_HOME_RELOAD").ok().and_then(|v| v.parse::<u64>().ok()) {
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            let rows = st.get_home_rows();
            let mut pending = Vec::new();
            for r in rows.iter() {
                let mut cards: Vec<Card> = r.cards.iter().collect();
                if r.title == "Continue Watching" && cards.len() > 3 {
                    let c = cards.remove(2);
                    cards.insert(0, Card { progress: (c.progress + 0.2).min(0.95), ..c });
                    cards.pop();
                } else if r.title == "Next Up" && cards.len() > 1 {
                    cards.remove(0);
                    let mut extra = cards[0].clone();
                    extra.id = s("next-new");
                    extra.title = s("Tidewater");
                    cards.push(extra);
                } else {
                    continue;
                }
                if let Some(m) = r.cards.as_any().downcast_ref::<VecModel<Card>>() {
                    reflow::leave(m, &cards);
                }
                pending.push((r.cards.clone(), cards));
            }
            slint::Timer::single_shot(std::time::Duration::from_millis(160), move || {
                for (m, cards) in pending {
                    if let Some(m) = m.as_any().downcast_ref::<VecModel<Card>>() {
                        reflow::settle(m, cards);
                    }
                }
            });
            // The banner: what Continue Watching now starts with.
            let banner = app.global::<HomeBanner>();
            let old: Vec<Hero> = st.get_heroes().iter().collect();
            let shown = &old[banner.get_index().rem_euclid(old.len() as i32) as usize];
            let mut heroes = old.clone();
            heroes.rotate_right(1);
            let keep = heroes[0].id == shown.id;
            banner.set_keep_first(keep);
            banner.set_swaps(banner.get_swaps() + 1);
            if !keep {
                banner.set_ghost(shown.backdrop.clone());
                banner.set_ghost_wash(shown.wash.clone());
                banner.set_ghost_wash_edge(shown.wash_edge.clone());
                banner.set_ghost_title(shown.title.clone());
                banner.set_ghost_meta(shown.meta.clone());
                banner.set_ghost_on(true);
            }
            st.set_hero(heroes[0].clone());
            st.set_heroes(model(heroes));
            banner.set_index(0);
        });
    }

    if let Some(n) = preview_items() {
        app.global::<AppState>().set_library_items(model(many_cards(n)));
        set_season(&app.global(), many_episodes(n));
        let some = download_groups().0;
        let shows = (0..n).map(|i| some[i % some.len()].clone()).collect();
        app.global::<AppState>().set_download_shows(model(shows));
        let some: Vec<RequestRow> = app.global::<AppState>().get_requests_list().iter().collect();
        let requests = some.iter().cycle().take(n).cloned().collect();
        app.global::<AppState>().set_requests_list(model(requests));
    }
    // Pages that were filled without `set_details_tinted`.
    set_washed(&app.global(), app.global::<AppState>().get_details());
    let _bench = std::env::var("PREVIEW_BENCH").ok().and_then(|v| v.parse::<u64>().ok()).map(|ms| bench(&app, ms));
    #[cfg(target_os = "linux")]
    if let Ok(kind) = std::env::var("PREVIEW_BENCH_OPEN") {
        bench_open(&app, kind);
    }

    sign::init(&app, || std::env::var_os("PREVIEW_NO_DOWNLOADS").is_none(), || ());
    app.run()?;
    Ok(())
}

/// What Jellyfin sorts a title by, near enough: "The Matrix" is under M.
fn sort_title(title: &str) -> String {
    let title = title.to_lowercase();
    title.strip_prefix("the ").unwrap_or(&title).to_string()
}

/// `n` library posters by title, sharing a few pictures, so a big library is quick to make.
fn many_cards(n: usize) -> Vec<Card> {
    let some = movie_cards(24, 0);
    let mut cards: Vec<Card> = (0..n)
        .map(|i| {
            let mut c = some[i % some.len()].clone();
            c.id = s(&format!("many{i}"));
            c.title = s(&format!("{} {}", c.title, i + 1));
            c
        })
        .collect();
    cards.sort_by_cached_key(|c| sort_title(&c.title));
    cards
}

/// A season of `n` episodes, from the mock season's.
fn many_episodes(n: usize) -> Vec<Episode> {
    let some = episodes(2);
    (0..n)
        .map(|i| {
            let mut e = some[i % some.len()].clone();
            e.id = s(&format!("many-e{i}"));
            e.number = s(&format!("E{}", i + 1));
            // One episode to go on with, far down, for the N key.
            e.played = i < n / 2;
            e.progress = 0.0;
            e
        })
        .collect()
}

/// PREVIEW_BENCH: wheel steps over the middle of the window, a frame time
/// report, then quits. The first second (start-up) isn't counted.
fn bench(app: &AppWindow, ms: u64) -> slint::Timer {
    use slint::RenderingState;
    use slint::platform::WindowEvent;
    use std::time::{Duration, Instant};
    const WARM_UP: Duration = Duration::from_secs(1);
    let begun = Instant::now();
    let frames: Rc<RefCell<Vec<Duration>>> = Rc::default();
    let start = std::cell::Cell::new(begun);
    let seen = frames.clone();
    let first = std::cell::Cell::new(true);
    app.window()
        .set_rendering_notifier(move |state, _| match state {
            RenderingState::BeforeRendering => start.set(Instant::now()),
            RenderingState::AfterRendering => {
                if first.replace(false) {
                    println!("first frame after {:.0} ms", begun.elapsed().as_secs_f64() * 1e3);
                }
                if begun.elapsed() > WARM_UP {
                    seen.borrow_mut().push(start.get().elapsed());
                }
            }
            _ => {}
        })
        .expect("the renderer reports its frames");
    let w = app.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(app) = w.upgrade() else { return };
        let run = begun.elapsed();
        if run >= WARM_UP + Duration::from_millis(ms) {
            let mut f: Vec<f64> = frames.borrow().iter().map(|d| d.as_secs_f64() * 1e3).collect();
            f.sort_by(f64::total_cmp);
            let at = |q: f64| f.get(((f.len() as f64 - 1.0) * q) as usize).copied().unwrap_or_default();
            println!("{} frames ({:.1} fps), draw median {:.2} ms, p95 {:.2} ms, worst {:.2} ms",
                f.len(), f.len() as f64 * 1e3 / ms as f64, at(0.5), at(0.95), at(1.0));
            let _ = slint::quit_event_loop();
            return;
        }
        let size = app.window().size().to_logical(app.window().scale_factor());
        // Two seconds down, two seconds up.
        let down = (run.as_millis() / 2000).is_multiple_of(2);
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(size.width / 2.0, size.height / 2.0),
            delta_x: 0.0,
            delta_y: if down { -120.0 } else { 120.0 },
        });
    });
    timer
}

/// PREVIEW_BENCH_OPEN: opens a show from the page there is, five times, and reports
/// what the UI thread computed for each frame until it has arrived. Processor
/// time, so the graphics card (or its emulation) isn't in it. Other
/// systems count it another way.
#[cfg(target_os = "linux")]
fn bench_open(app: &AppWindow, kind: String) {
    use std::time::{Duration, Instant};
    const ARRIVAL: Duration = Duration::from_millis(1800);
    fn worked() -> f64 {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: it only writes to `t`.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
    }
    let opened: Rc<std::cell::Cell<Option<Instant>>> = Rc::default();
    // When, and what it took.
    let frames: Rc<RefCell<Vec<(f64, f64)>>> = Rc::default();
    let last = Rc::new(std::cell::Cell::new(0.0));
    let (at, seen, before) = (opened.clone(), frames.clone(), last.clone());
    app.window()
        .set_rendering_notifier(move |state, _| {
            if let (slint::RenderingState::AfterRendering, Some(at)) = (state, at.get()) {
                let now = worked();
                seen.borrow_mut().push((at.elapsed().as_secs_f64() * 1e3, now - before.replace(now)));
            }
        })
        .expect("the renderer reports its frames");
    let w = app.as_weak();
    slint::spawn_local(async move {
        let pause = |d: Duration| {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            slint::Timer::single_shot(d, move || {
                let _ = tx.send(());
            });
            rx
        };
        for run in 1..=5 {
            let _ = pause(Duration::from_millis(1200)).await;
            let Some(app) = w.upgrade() else { return };
            frames.borrow_mut().clear();
            last.set(worked());
            opened.set(Some(Instant::now()));
            app.global::<AppState>().invoke_open_item(s("m1"), s(&kind));
            let _ = pause(ARRIVAL).await;
            opened.set(None);
            let all = frames.take();
            let late = |ms: f64| all.iter().filter(|f| f.1 > ms).count();
            let mut worst = all.clone();
            worst.sort_by(|a, b| b.1.total_cmp(&a.1));
            let worst: Vec<_> = worst.iter().take(6).map(|(at, ms)| format!("{ms:.1} at {at:.0}")).collect();
            println!("{run}: {} frames, {:.0} ms in all; over 7 ms: {}, over 16 ms: {}; worst: {}",
                all.len(), all.iter().map(|f| f.1).sum::<f64>(), late(7.0), late(16.0), worst.join(", "));
            app.global::<AppState>().invoke_back();
        }
        let _ = slint::quit_event_loop();
    })
    .expect("the event loop is there");
}

/// PREVIEW_TRUST: the question about a server's certificate, which any answer closes, and
/// what Settings says of one.
fn set_trust(app: &AppWindow) {
    let st = app.global::<AppState>();
    let mode = std::env::var("PREVIEW_TRUST").unwrap_or_default();
    let trusted = ServerTrust { since: s("1 January 2027"), refused: mode == "refused" };
    if mode == "trusted" || mode == "refused" {
        st.set_jellyfin_trust(trusted.clone());
        st.set_seerr_trust(trusted);
    }
    for stops in [false, true] {
        let w = app.as_weak();
        let ends = move |seerr: bool| {
            let app = w.unwrap();
            let st = app.global::<AppState>();
            let now = ServerTrust { since: s(if stops { "" } else { "1 January 2027" }), refused: stops };
            if seerr { st.set_seerr_trust(now) } else { st.set_jellyfin_trust(now) }
        };
        if stops { st.on_trust_stop(ends) } else { st.on_trust_review(ends) }
    }
    let w = app.as_weak();
    st.on_trust_answer(move |yes| {
        eprintln!("trust: {yes}");
        w.unwrap().global::<AppState>().set_trust_open(false);
    });
    if !["first", "changed", "worst"].contains(&mode.as_str()) {
        return;
    }
    let (changed, worst) = (mode != "first", mode == "worst");
    let old = "4B:0E:91:C7:5A:D2:38:F6:1D:A4:73:0C:E9:5F:B8:26\n97:3C:E1:08:AB:64:F2:5D:10:C9:7E:43:B6:8A:2F:D5";
    let new = "E2:77:1A:B9:0D:54:C3:6F:82:F1:3E:95:48:DA:07:BC\n61:2B:F8:9D:34:A0:5E:C7:19:E6:72:0B:AD:43:8F:D1";
    let host = if worst { "jellyfin-media-server.wohnzimmer.the-cartographers-household.example-dynamic-dns.co.uk" } else { "jellyfin.home" };
    let fact = |name, value: &str, mono, dim| TrustFact { name: s(name), value: s(value), mono, dim };
    let mut facts = vec![
        fact("Server", &format!("{host}:8920"), false, false),
        fact("Issued by", if worst { "Cartographer Household Root Certificate Authority 家の認証局 2026" } else { "Itself" }, false, false),
        fact("Valid until", "29 September 2036", false, false),
    ];
    if changed {
        facts.extend([fact("New fingerprint", new, true, false), fact("The one you trusted", old, true, true)]);
        st.set_trust_title(s("This server's certificate has changed"));
        st.set_trust_text(s(&format!("{host} no longer has the certificate you trusted on 1 January 2027. That happens when you renew it or set up the server again. If you did neither, someone else could be answering in its place.")));
        st.set_trust_note(s("Kuragari doesn't connect to this server until you trust the new one, and has sent it nothing. Your downloads still play."));
        st.set_trust_no(s("Not now"));
        st.set_trust_yes(s("Trust new certificate"));
    } else {
        facts.push(fact("Fingerprint (SHA-256)", old, true, false));
        st.set_trust_title(s("Trust this server?"));
        st.set_trust_text(s(&format!("This computer can't confirm that {host} is really your server, because the server made its security certificate itself. That's normal for one you set up at home. Anywhere else, someone could be answering in its place.")));
        st.set_trust_note(s("To be sure, compare the fingerprint with your server's. Your password hasn't been sent yet. Kuragari will trust only this certificate, and only for this server. You can take this back in Settings."));
        st.set_trust_no(s("Cancel"));
        st.set_trust_yes(s("Trust server"));
    }
    st.set_trust_facts(model(facts));
    st.set_trust_changed(changed);
    st.set_trust_open(true);
}

/// Changes the request sheet's row of request `id`.
/// PREVIEW_SERVER_DELETE: the options menu's entry and its sheet, whose Delete
/// only closes it.
fn set_server_delete(app: &AppWindow, in_library: bool) {
    let st = app.global::<AppState>();
    let mode = std::env::var("PREVIEW_SERVER_DELETE").unwrap_or_default();
    st.set_details_can_delete(!mode.is_empty() && in_library);
    st.set_on_seerr(!mode.is_empty() && in_library);
    if mode == "menu" {
        st.set_on_seerr_waiting(s("1 waiting"));
    }
    let name = match mode.as_str() {
        "worst" => "The Extraordinarily Long and Winding Chronicle of the Cartographer's Daughter: Beyond the Unmapped Sea – Director's Cut 完全版",
        "movie" => "Big Buck Bunny",
        _ => "Meridian",
    };
    let seasons = if mode == "worst" { 38 } else { 4 };
    let everyone = "The files are deleted for everyone who uses this server.";
    let again = "If Sonarr looks after the series, it may download it again.";
    // Question, text, button, name to type.
    let words = move |i: i32| match (mode.as_str(), i) {
        ("movie", _) => (name.to_string(), format!("2 versions, 11.4 GB. {everyone} The movie also leaves Radarr, so it isn't downloaded again."), "Delete movie".to_string(), ""),
        ("worst", 0) => (name.to_string(), format!("1,204 episodes, 3127.4 GB. {everyone} {again}"), "Delete 1,204 episodes".into(), name),
        (_, 0) => (name.to_string(), format!("48 episodes, 61.0 GB. {everyone} The series also leaves Sonarr, so it isn't downloaded again."), "Delete 48 episodes".into(), name),
        (_, i) => (format!("Season {i} of {name}"), format!("12 episodes, 15.2 GB. {everyone} {again}"), "Delete 12 episodes".into(), ""),
    };
    let mode = std::env::var("PREVIEW_SERVER_DELETE").unwrap_or_default();
    let pick = move |st: &AppState, i: i32| {
        let (what, text, button, to_type) = words(i);
        st.set_server_delete_choice(i);
        st.set_server_delete_question(s(&format!("Delete {what} from the server?")));
        st.set_server_delete_text(s(&text));
        st.set_server_delete_button(s(&button));
        st.set_server_delete_to_type(s(to_type));
    };
    if mode != "movie" {
        let label = |i| if i == 0 { "Whole series".to_string() } else { format!("Season {i}") };
        st.set_server_delete_choices(model((0..=seasons).map(|i| Opt { label: s(&label(i)), value: i, ..Default::default() }).collect()));
    }
    pick(&st, 0);
    st.set_server_delete_loading(mode == "loading");
    if mode == "error" {
        st.set_server_delete_error(s("Couldn't read what is on the server: the server can't be reached."));
    }
    st.set_server_delete_open(!mode.is_empty() && mode != "menu");
    let w = app.as_weak();
    st.on_server_delete_pick(move |i| pick(&w.unwrap().global::<AppState>(), i));
    let w = app.as_weak();
    st.on_server_delete(move |_, _| w.unwrap().global::<AppState>().set_server_delete_open(true));
    let w = app.as_weak();
    st.on_server_delete_close(move || w.unwrap().global::<AppState>().set_server_delete_open(false));
    let w = app.as_weak();
    st.on_server_delete_confirm(move || {
        eprintln!("server-delete");
        w.unwrap().global::<AppState>().set_server_delete_open(false);
    });
    st.on_server_delete_is_typed(|name, typed| kuragari_core::server_delete::is_typed(&name, &typed));
}

/// PREVIEW_SONGS: Songs in the menus and its sheet, which opens empty for a second.
fn set_songs(app: &AppWindow) {
    let st = app.global::<AppState>();
    let mode = std::env::var("PREVIEW_SONGS").unwrap_or_default();
    st.set_title_has_songs(!mode.is_empty());
    st.set_playing_has_songs(!mode.is_empty());
    let on = !mode.is_empty();
    st.set_song_now(s(&std::env::var("PREVIEW_SONG").unwrap_or_default()));
    st.on_song_now_picked(|| eprintln!("song"));
    if !st.get_song_now().is_empty() {
        st.set_song_copy(st.get_song_now());
        st.set_song_parts(model(vec![
            kuragari_ui::SongPart { from: 60.0, to: 150.0, name: st.get_song_now() },
            kuragari_ui::SongPart { from: 1300.0, to: 1390.0, name: s("Suisei no Parade · yama") },
        ]));
    }
    if std::env::var("PREVIEW_SONG_SKIP").is_ok() {
        let song = st.get_song_now();
        st.set_song_now(s(""));
        let later = |ms: u64, change: Box<dyn FnOnce(&AppState)>| {
            let w = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || change(&w.unwrap().global::<AppState>()));
        };
        later(5000, Box::new(move |st| {
            st.set_song_now(song);
            st.set_skip_label(s("Skipped intro"));
            st.set_skip_done(true);
        }));
        later(11000, Box::new(|st| {
            st.set_skip_label(s(""));
        }));
    }
    if std::env::var("PREVIEW_SONG_OFFLINE").is_ok() {
        st.set_offline(true);
    }
    st.on_is_on_anilist(move |_, _| on);
    let song = |heading: &str, label: &str, episodes: &str, title: &str, artist: &str| SongRow {
        heading: s(heading),
        label: s(label),
        episodes: s(episodes),
        title: s(title),
        artist: s(artist),
        copy: s(&format!("{title} - {artist}")),
        spotify: s("https://open.spotify.com/search/"),
        spotify_app: s(""),
        youtube: s("https://www.youtube.com/results?search_query="),
    };
    let songs = match mode.as_str() {
        "error" | "empty" => Vec::new(),
        "episode" => vec![
            song("In this episode", "Opening 2", "Episodes 17\u{2060}–\u{2060}28", "Haru", "Yorushika"),
            song("", "Ending 1", "Episodes 1\u{2060}–\u{2060}28", "Anytime Anywhere", "milet"),
            song("Other songs", "Opening 1", "Episodes 1\u{2060}–\u{2060}16", "Yuusha", "YOASOBI"),
            song("", "Insert song", "Episode 1", "bliss", "milet"),
        ],
        "worst" => (1..=60)
            .map(|i| match i % 4 {
                0 => song("", &format!("Ending {i} · English Version"), "Episodes 1\u{2060}–\u{2060}3, 5\u{2060}–\u{2060}12, 14, 17\u{2060}–\u{2060}25, 1157\u{2060}–\u{2060}1162, 1164 on", "Ano Hi Mita Hana no Namae o Bokutachi wa Mada Shiranai to Itta Kimi no Koe ga Kikoeru", "Extraordinarily Long Idol Unit Name feat. Sora Amamiya, Rika Mayama, Ayaka Ohashi, Miku Itou, Kaori Ishihara, 石原夏織"),
                1 => song(if i == 1 { "Attack on the Extraordinarily Long and Winding Chronicle of the Cartographer's Daughter: Final Season Part 2" } else { "" }, &format!("Opening {i}"), "", "勇者", "مغني الأغاني"),
                2 => song(if i == 30 { "Part 2" } else { "" }, "Insert song", "Episode 1100", "Donaudampfschifffahrtsgesellschaftskapitänsmützenabzeichenverordnungsblattausgabestelle", "X"),
                _ => song("", "Opening", "From episode 13", "أغنية البداية", "가수"),
            })
            .collect(),
        _ => vec![
            song("", "Opening 1", "Episodes 1\u{2060}–\u{2060}16", "Yuusha", "YOASOBI"),
            song("", "Opening 2", "Episodes 17\u{2060}–\u{2060}28", "Haru", "Yorushika"),
            song("", "Ending", "Episodes 1\u{2060}–\u{2060}28", "Anytime Anywhere", "milet"),
        ],
    };
    st.set_songs_title(s(if mode == "worst" { "The Extraordinarily Long and Winding Chronicle of the Cartographer's Daughter: Beyond the Unmapped Sea" } else { "Frieren: Beyond Journey's End" }));
    let w = app.as_weak();
    let fill = move || {
        let w = w.unwrap();
        let st = w.global::<AppState>();
        st.set_songs_open(true);
        st.set_songs(model(Vec::new()));
        st.set_songs_error(s(""));
        st.set_songs_loading(true);
        let (w, mode, songs) = (w.as_weak(), mode.clone(), songs.clone());
        slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
            let w = w.unwrap();
            let st = w.global::<AppState>();
            if mode == "loading" {
                return;
            }
            if mode == "error" {
                st.set_songs_error(s("AnimeThemes can't be reached. Try again in a moment."));
            }
            st.set_songs(model(songs.clone()));
            st.set_songs_loading(false);
        });
    };
    if on && std::env::var("PREVIEW_SONGS").as_deref() != Ok("menu") {
        // Not before the screen is the picked one, which closes it.
        slint::Timer::single_shot(std::time::Duration::from_millis(300), fill.clone());
    }
    let again = fill.clone();
    st.on_songs_of_title(again);
    let again = fill.clone();
    st.on_songs_of_playing(again);
    st.on_songs_retry(fill);
    let w = app.as_weak();
    st.on_songs_close(move || w.unwrap().global::<AppState>().set_songs_open(false));
}

fn change_request_row(rows: &slint::ModelRc<SeerrSeason>, id: i32, change: impl Fn(&mut SeerrSeason)) {
    for i in 0..rows.row_count() {
        if let Some(mut row) = rows.row_data(i).filter(|r| r.request == id) {
            change(&mut row);
            rows.set_row_data(i, row);
        }
    }
}
