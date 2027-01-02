//! Export and import of the settings.

use serde_json::{Value, json};

use super::downloads::start;
use super::fresh;
use crate::{
    AfterWatching, CardSize, DownloadSettings, Kuragari, LibraryLanguages, LookSettings, MessageSettings, NewsSettings, PlayerSettings, SeerrSettings, SkipMode,
    SongPick, SoundChannels, StyledSubtitles, SubtitlesShown, TrackingService,
};

fn file(settings: &Value) -> Vec<u8> {
    json!({ "app": "kuragari", "format": 1, "version": "0.3.0", "settings": settings }).to_string().into_bytes()
}

/// Every setting other than its default.
fn change_all(app: &Kuragari) {
    let mut p = app.player_settings();
    p.autoplay_next = false;
    (p.countdown, p.countdown_only_while_playing) = (20, true);
    (p.skip_intro, p.skip_recap) = (SkipMode::Automatic, SkipMode::Never);
    (p.skip_credits, p.skip_preview) = (SkipMode::Automatic, SkipMode::Never);
    (p.skip_delay, p.skip_joined, p.skip_by_chapters, p.show_chapters, p.rewind_on_resume) = (3, false, false, false, 5);
    (p.skip_length, p.hide_skip_after) = (30, 15);
    (p.show_songs, p.song_pick) = (true, SongPick::YouTube);
    (p.max_mbit, p.max_mbit_cellular) = (20, 4);
    (p.audio_languages, p.subtitle_languages) = (vec!["ja".into()], vec!["de".into(), "en".into()]);
    p.subtitles_shown = SubtitlesShown::OtherLanguage;
    let own = LibraryLanguages { audio: Some(Vec::new()), subtitles: Some(vec!["fr".into()]), shown: Some(SubtitlesShown::Never) };
    p.library_languages.insert("anime".into(), own);
    (p.remember_tracks, p.watched_percent, p.watched_at_credits) = (false, 80, false);
    (p.keep_speed, p.small_window) = (true, false);
    (p.subtitle_font, p.subtitle_size, p.subtitle_color, p.subtitle_border) = ("Georgia".into(), 60, 2, 1);
    (p.subtitle_box, p.subtitle_position, p.subtitle_bold) = (crate::SubtitleBox::Solid, 90, true);
    p.subtitles_with_style = StyledSubtitles::Strip;
    (p.subtitle_italic, p.subtitle_border_color) = (true, 2);
    (p.channels, p.normalize_downmix) = (SoundChannels::Stereo, true);
    app.set_player_settings(p).expect("player");
    app.set_look_settings(LookSettings { accent: 3, card_size: CardSize::Large, hide_spoilers: true, continue_plays: true, episode_opens: true }).expect("look");
    app.set_news_settings(NewsSettings { episodes: true, requests: true, downloads: true }).expect("news");
    app.set_message_settings(MessageSettings { sync: false, lists: false, requests: false, downloads: false }).expect("messages");
    app.set_tracking_updates(TrackingService::Simkl, false).expect("simkl");
    app.set_tracking_updates(TrackingService::AniList, false).expect("anilist");
    app.set_tracking_updates(TrackingService::MyAnimeList, false).expect("mal");
    app.set_anime_together(false).expect("anime");
    app.set_anime_on(TrackingService::MyAnimeList, false).expect("anime");
    app.set_sends_elsewhere(false).expect("elsewhere");
    app.set_asks_rating(false).expect("rating");
    app.set_rates_out_of_hundred(true).expect("scale");
    app.set_library_tracked(TrackingService::Simkl, "films".into(), false).expect("library");
    app.set_library_tracked(TrackingService::AniList, "anime".into(), false).expect("library");
    app.set_library_tracked(TrackingService::MyAnimeList, "anime".into(), false).expect("library");
    app.set_seerr_settings(SeerrSettings { in_search: false, in_library: false, seasons: 2, next_season: 2, next_season_before: 4 }).expect("seerr");
    app.set_simkl_rewatches(true).expect("rewatches");
    app.set_discover_row("anilist:season".into(), false).expect("row");
    app.inner.arrange_search(|a| a.order = vec!["services".into(), "library".into()]).expect("sections");
    app.set_search_split(false).expect("split");
    app.set_home_banner(false).expect("banner");
    app.set_home_row("next-up".into(), false).expect("row");
    app.set_download_settings(DownloadSettings {
        not_on_cellular: false,
        quality: 8,
        limit_gb: 50,
        at_once: 4,
        after_watching: AfterWatching::KeepLast { count: 4 },
        delete_when_rated: true,
        stop_auto_on_delete: false,
        auto_watching: true,
        watching_per_show: 5,
        watching_total: 30,
        watching_next_season: false,
        auto_watching_simkl: true,
        auto_watching_mal: true,
        auto_newer: true,
        plays_downloads: false,
        subtitle_files: false,
    })
    .expect("downloads");
}

#[test]
fn an_export_gives_another_iphone_the_same_settings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ((store, secrets), (other, others)) = (fresh(), fresh());
    let (app, _phone) = start(&store, &secrets, &dir.path().join("a"));
    let (there, _other) = start(&other, &others, &dir.path().join("b"));
    let untouched = serde_json::from_str::<Value>(&there.export_settings().text).expect("json");
    change_all(&app);
    let made = app.export_settings();
    assert!(made.name.starts_with("kuragari-settings-") && made.name.ends_with(".json"));

    let all = serde_json::from_str::<Value>(&made.text).expect("json");
    let same: Vec<_> = all["settings"].as_object().expect("settings").iter().filter(|(k, v)| untouched["settings"][k] == **v).map(|(k, _)| k).collect();
    // The number of a rule that doesn't count stays.
    assert_eq!(same, ["delete_watched_days", "delete_watched_hours"]);

    let bytes = made.text.clone().into_bytes();
    let asked = there.ask_import("mine.json".into(), bytes.clone()).expect("read").expect("a question");
    assert!(asked.ends_with("settings, including when watched downloads are deleted."), "{asked}");
    there.import_settings("mine.json".into(), bytes.clone()).expect("import");
    assert_eq!(there.export_settings().text, made.text);
    assert_eq!(there.player_settings(), app.player_settings());
    assert_eq!(there.look_settings(), app.look_settings());
    assert_eq!(there.download_settings(), app.download_settings());
    assert_eq!(there.ask_import("mine.json".into(), bytes).expect("read"), None);
}

#[test]
fn a_reset_is_how_a_new_iphone_starts_and_can_be_undone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let (app, _phone) = start(&store, &secrets, dir.path());
    let first = app.export_settings().text;
    assert_eq!(app.reset_settings().expect("nothing to do"), None);
    app.set_player_settings(PlayerSettings { audio_sync_ms: 800, ..app.player_settings() }).expect("sound");
    assert!(app.reset_settings().expect("reset").is_some(), "picked in the player");
    change_all(&app);
    app.set_player_settings(PlayerSettings { speed_percent: 150, audio_sync_ms: 800, ..app.player_settings() }).expect("speed");
    let (changed, player) = (app.export_settings().text, app.player_settings());
    let old = app.reset_settings().expect("reset").expect("changed");
    assert_eq!((app.export_settings().text, app.player_settings()), (first, PlayerSettings::default()));
    app.restore_settings(old).expect("undo");
    assert_eq!((app.export_settings().text, app.player_settings()), (changed, player));
}

#[test]
fn a_reset_says_when_downloads_are_left_out() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let app = Kuragari::with(store, secrets, dir.path().into(), "test phone".into(), "this iPhone".into(), "0.1.0".into()).expect("app");
    assert!(app.reset_settings().is_err(), "they may differ, but can't be changed");
    app.set_look_settings(LookSettings { accent: 3, ..app.look_settings() }).expect("look");
    assert!(app.reset_settings().expect("reset").expect("changed").but_downloads);
    assert_eq!(app.look_settings().accent, 0);
}

#[test]
fn a_file_from_the_desktop_app_changes_what_the_iphone_has() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let (app, _phone) = start(&store, &secrets, dir.path());
    let desktop = file(&json!({
        "skip_intro": 2, "audio_lang": "jpn", "sub_lang": "eng,en", "accent": 5, "delete_watched": 0, "delete_watched_days": 30,
        "sub_ass_override": 4, "max_volume": 200, "hwdec": true, "sub_font": "Consolas",
        "library_langs": { "anime": { "audio": "jpn", "sub": null, "sub_mode": 1 }, "films": {} },
    }));
    let asked = app.ask_import("pc.json".into(), desktop.clone()).expect("read");
    assert_eq!(asked.as_deref(), Some("pc.json changes 4 settings. 1 setting in it can't be used here and stays as now."));
    app.import_settings("pc.json".into(), desktop.clone()).expect("import");
    let p = app.player_settings();
    assert_eq!((p.skip_intro, p.audio_languages, p.subtitle_languages), (SkipMode::Automatic, vec!["ja".to_string()], vec!["en".to_string()]));
    assert_eq!((p.library_languages.len(), p.library_languages["anime"].shown), (1, Some(SubtitlesShown::OtherLanguage)));
    assert_eq!((app.look_settings().accent, p.subtitle_font.as_str()), (5, ""));
    let again = app.ask_import("pc.json".into(), desktop);
    assert!(again.unwrap_err().to_string().contains("Nothing in pc.json can be used here."));
}

#[test]
fn hours_and_days_until_a_watched_download_goes_come_from_a_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let (app, _phone) = start(&store, &secrets, dir.path());
    let after = |settings: Value| {
        app.import_settings("pc.json".into(), file(&settings)).expect("import");
        app.download_settings().after_watching
    };
    let hours = json!({ "delete_watched": 2, "delete_watched_days": 1, "delete_watched_hours": 6 });
    assert_eq!(after(hours), AfterWatching::AfterHours { hours: 6 });
    // One from before there were hours.
    assert_eq!(after(json!({ "delete_watched_days": 7 })), AfterWatching::AfterDays { days: 7 });
}

#[test]
fn settings_move_while_the_downloads_cant_start() {
    let (store, secrets) = fresh();
    let app = super::launch(&store, &secrets);
    let all = serde_json::from_str::<Value>(&app.export_settings().text).expect("json");
    let has = |name: &str| all["settings"].get(name).is_some();
    assert!(has("accent") && !has("download_limit") && !has("delete_watched") && !has("iphone_download_not_on_cellular"));
    app.import_settings("mine.json".into(), file(&json!({ "accent": 4 }))).expect("import");
    assert_eq!(app.look_settings().accent, 4);
    assert!(app.import_settings("mine.json".into(), file(&json!({ "accent": 1, "download_limit": 30 }))).is_err());
    assert_eq!(app.look_settings().accent, 4);
}

#[test]
fn a_computers_file_leaves_downloads_off_cellular() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let (app, _phone) = start(&store, &secrets, dir.path());
    app.import_settings("pc.json".into(), file(&json!({ "accent": 4, "download_not_on_cellular": false }))).expect("import");
    assert!(app.download_settings().not_on_cellular);
}

#[test]
fn other_files_change_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (store, secrets) = fresh();
    let (app, _phone) = start(&store, &secrets, dir.path());
    let before = app.export_settings().text;
    for bytes in [vec![0xff, 0xfe, 0], b"{}".to_vec(), vec![b' '; 1024 * 1024 + 1]] {
        let e = app.ask_import("film.mkv".into(), bytes.clone()).unwrap_err().to_string();
        assert!(e.contains("film.mkv isn't a Kuragari settings file."), "{e}");
        assert!(app.import_settings("film.mkv".into(), bytes).is_err());
    }
    assert_eq!(app.export_settings().text, before);
}
