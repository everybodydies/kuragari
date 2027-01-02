//! Kuragari: a fast native desktop client for Jellyfin, with Seerr requests
//! and AniList, MyAnimeList and Simkl tracking.
//!
//! Module map:
//! - `app`       shared context (UI handle, runtime, store, navigation, toasts)
//! - `calendar`  the Calendar screen: AniList airing, library episodes, Seerr requests
//! - `certificates` "Trust this server?", for one with a certificate of its own
//! - `downloads` offline downloads, the Downloads screen, offline progress sync
//! - `images`    async image loading and caching
//! - `library`   Jellyfin screens: sign-in, home, library, details, search
//! - `play_options` the player's settings menu and queue
//! - `player`    mpv playback, Jellyfin progress reporting, skip / up next
//! - `mouse`     the mouse's back button, and its pointer hiding in the player
//! - `awake`     keeps the screen on while a video plays
//! - `notify`    system notifications: new episodes, arrived requests, downloads
//! - `updates`   tells about new versions of Kuragari, and installs them on Linux
//! - `now_playing` the OS's "now playing" controls and media keys
//! - `old_name`  settings and downloads from when the app was called rfin
//! - `prefs`     Settings: stored preferences and the mpv options they set
//! - `quit`      the closing steps, however the app ends
//! - `video`     mpv render context -> OpenGL texture -> Slint image
//! - `tracking`  AniList, MyAnimeList and Simkl sign-in and the scrobble queue
//! - `elsewhere` what was marked by hand or watched in other Jellyfin apps
//! - `rewatch`   the Rewatch button: starting a finished title over
//! - `watched`   marking a season, or all up to an episode, watched
//! - `requests`  Seerr sign-in, search and requests
//! - `lists`     the AniList lists screen, matched to the library
//! - `discover`  Home's Seerr rows (Trending, Popular, Coming Soon)
//! - `discover_choices` which rows My list's Discover shows and their order, in Settings
//! - `search_choices` the order of Search's sections
//! - `favourites` the heart, and what Home's Favourites row lists
//! - `home_rows` which rows Home shows and their order
//! - `syncplay`  Watch Together (Jellyfin SyncPlay groups)

// Release builds on Windows open no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod again;
mod airing;
mod app;
mod awake;
mod bonus;
mod calendar;
mod card_blocks;
mod card_menu;
mod certificates;
mod discover;
mod discover_choices;
mod download_info;
mod download_search;
mod downloads;
mod elsewhere;
mod everywhere;
mod extras;
mod favourites;
mod filters;
mod home_rows;
mod hop;
mod images;
mod instance;
mod internet;
mod item_library;
mod keys;
mod late;
mod library;
mod lists;
mod log_file;
mod matches;
mod mouse;
mod next_season;
mod notify;
mod now_playing;
mod old_name;
#[cfg(test)]
mod lost_heights;
#[cfg(test)]
mod own_values;
mod person;
mod play_options;
mod player;
mod prefs;
mod quit;
mod reflow;
mod ratings;
mod request_list;
mod requests;
mod rewatch;
mod ring;
mod row_choices;
mod search_choices;
mod server_delete;
mod sign;
mod songs;
mod syncplay;
mod title_menu;
mod titles;
mod toast_rows;
mod toasts;
mod tracking;
mod updates;
mod versions;
mod video;
mod watched;

use std::sync::Arc;

use anyhow::Context;
use kuragari_core::{anime_match, match_fixes, saved};
use slint::ComponentHandle;

use app::{App, Paths};

use kuragari_ui::*;

/// How long quitting waits for the final "playback stopped" report and a
/// scrobble being queued (see [`app::App::keep_until_exit`]).
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The database, in the data folder.
const DB_FILE: &str = "kuragari.sqlite3";

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => match updates::restart_if_asked() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                report_startup_error(&anyhow::Error::from(e).context("The new version didn't open. Start Kuragari yourself"));
                std::process::ExitCode::FAILURE
            }
        },
        Err(e) => {
            report_startup_error(&e);
            std::process::ExitCode::FAILURE
        }
    }
}

/// A start from an app menu has no console, so an error that stops the app
/// also goes to `startup-error.log` in the data folder (or the temp folder
/// if there is none) and into a small window.
fn report_startup_error(e: &anyhow::Error) {
    let msg = format!("Kuragari couldn't start: {e:#}");
    eprintln!("{msg}");
    log::error!("{msg}");
    let dir = directories::ProjectDirs::from("", "", "kuragari")
        .map(|d| d.data_dir().to_path_buf())
        .filter(|d| std::fs::create_dir_all(d).is_ok())
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join("startup-error.log");
    let when = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Err(write_err) = std::fs::write(&path, format!("{msg}\n(unix time {when})\n")) {
        eprintln!("couldn't write {}: {write_err}", path.display());
    }
    if let Err(window_err) = show_startup_error(&e.to_string()) {
        eprintln!("couldn't show the error in a window: {window_err}");
    }
}

fn show_startup_error(message: &str) -> Result<(), slint::PlatformError> {
    let window = StartupError::new()?;
    window.set_message(message.into());
    let weak = window.as_weak();
    window.on_dismissed(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    window.run()
}

/// mpv gets to a server whose certificate only the user trusts through this
/// computer (`trust::relay`). With a proxy set, it would ask that one for it.
fn leave_out_proxies_here() {
    let known = std::env::var("no_proxy").or_else(|_| std::env::var("NO_PROXY")).unwrap_or_default();
    let all = if known.is_empty() { "127.0.0.1".to_owned() } else { format!("{known},127.0.0.1") };
    // SAFETY: nothing else runs yet.
    unsafe { std::env::set_var("no_proxy", all) };
}

fn run() -> anyhow::Result<()> {
    leave_out_proxies_here();
    // The video path needs an OpenGL renderer (FemtoVG on winit).
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .require_opengl()
        .select()?;
    // Matches assets/kuragari.desktop, so Linux docks show the logo.
    if let Err(e) = slint::set_xdg_app_id("kuragari") {
        eprintln!("[kuragari] couldn't set the app id: {e}");
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("kuragari-net")
        .build()?;

    let paths = app_paths()?;
    let _instance = instance::acquire_or_exit(&paths.data_dir);
    log_file::start(&paths);
    let _old_instance = old_name::carry_over(&paths)?;
    let db = paths.data_dir.join(DB_FILE);
    let store = saved::open(&db)?;
    // Before anything connects.
    kuragari_core::certificates::start(&store);
    let prefs = prefs::load(&store);
    old_name::remove_saved_tokens(&store);
    // Not before: they mustn't be in the copy.
    store::rescue::copy_daily(db);
    let device_id = saved::device_id(&store);
    let keychain_warning = install_secrets();

    let window = AppWindow::new()?;
    let app = App::new(window.as_weak(), rt.handle().clone(), store, paths, device_id);
    app.images.prune_disk(500 * 1024 * 1024);

    ring::init(&window);
    card_blocks::init(&window);
    prefs::init(&app, &window);
    let mpv = player::create_mpv(&prefs)?;
    player::init(&app, &window, mpv)?;
    play_options::init(&app, &window, mpv);
    now_playing::init(&app, &window);
    library::init(&app, &window);
    card_menu::init(&app, &window);
    favourites::init(&app, &window);
    match_fixes::init(&app.store);
    tracking::init(&app, &window);
    elsewhere::init(&app);
    // Before a saved Seerr connection comes back.
    request_list::init(&app, &window);
    // Before anything connects: it hears of each certificate only once.
    certificates::init(&app, &window);
    requests::init(&app, &window);
    lists::init(&app, &window);
    extras::init(&app, &window);
    title_menu::init(&window);
    bonus::init(&app, &window);
    internet::init(&app, &window);
    {
        let app = app.clone();
        sign::init(&window, downloads::has_downloads, move || {
            internet::look(&app);
            downloads::look_again();
            requests::look_again();
            kuragari_core::tracking::look_again();
        });
    }
    person::init(&app, &window);
    airing::init(&app);
    calendar::init(&app, &window);
    ratings::init(&app, &window);
    next_season::init(&app, &window);
    matches::init(&app, &window);
    server_delete::init(&app, &window);
    songs::init(&app, &window);
    rewatch::init(&app, &window);
    versions::init(&app, &window);
    watched::init(&app, &window);
    downloads::init(&app, &window);
    syncplay::init(&app, &window);
    notify::init(&app);
    updates::init(&app, &window);
    app::init_toast(&app, &window);
    {
        let app = app.clone();
        mouse::init(&window, move || {
            tracking::window_focused(&app);
            requests::look_again();
            downloads::look_again();
            elsewhere::came_to_front();
            let app2 = app.clone();
            app.on_ui(move |w| library::came_to_front(&app2, w));
        });
    }

    {
        let app = app.clone();
        window
            .global::<AppState>()
            .on_open_url(move |url| open_url(&app, &url));
    }

    // Only one shows. The one about the keychain is back at the next start.
    if let Some(msg) = saved::notice(&app.store).or(keychain_warning) {
        app.toast(msg, true);
    }
    library::restore_session(&app, &window);

    let w = window.as_weak();
    quit::prepare(move || {
        // Still open when macOS ends the app, and the steps can take a moment.
        if let Some(w) = w.upgrade() {
            let _ = w.hide();
            quit::show_hidden();
        }
        player::shutdown(&app, mpv);
        // An Undo toast still up: what it offered back becomes final now
        // (deleted downloads' files go).
        app.flush_undo();
        // Write a download-list save that hasn't started yet.
        downloads::flush(&app);
        // Let the final "playback stopped" report and a scrobble being queued
        // finish (and a delete whose Undo just ended); then give anything else
        // a moment.
        if !rt.block_on(app.finish_pending(QUIT_WAIT)) {
            log::warn!("quit before the last playback report or scrobble finished");
        }
        // Anything those changed in the download list.
        downloads::flush(&app);
        rt.shutdown_timeout(std::time::Duration::from_secs(1));
        // Without this line in the log, it was a crash.
        log::info!("quit");
    });
    let ran = window.run();
    quit::close();
    Ok(ran?)
}

fn app_paths() -> anyhow::Result<Paths> {
    let dirs = directories::ProjectDirs::from("", "", "kuragari")
        .context("could not find a home folder for app data")?;
    let paths = Paths {
        data_dir: dirs.data_dir().to_path_buf(),
        cache_dir: dirs.cache_dir().to_path_buf(),
    };
    std::fs::create_dir_all(&paths.data_dir)?;
    std::fs::create_dir_all(&paths.cache_dir)?;
    Ok(paths)
}

/// Uses the OS keychain for tokens. Without one (e.g. Linux with no Secret
/// Service), tokens live in memory only and the user is told so.
fn install_secrets() -> Option<String> {
    match store::secrets::Secrets::os() {
        Ok(s) => {
            store::secrets::install(s);
            None
        }
        Err(e) => {
            log::warn!("no OS keychain: {e}");
            store::secrets::install(store::secrets::Secrets::in_memory());
            let help = if cfg!(target_os = "linux") { " Install GNOME Keyring, KWallet or KeePassXC to keep them." } else { "" };
            Some(format!("No system keychain found, so sign-ins won't be remembered after you quit.{help}"))
        }
    }
}

pub fn open_url(app: &Arc<App>, url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    tracking::website_opened(url);
    if let Err(e) = open::that_detached(url) {
        app.toast(format!("Couldn't open the browser: {e}"), true);
    }
}

/// Keeps the secrets of tests in memory instead of the real keychain. One
/// for all tests, so each uses names of its own.
#[cfg(test)]
pub(crate) fn test_secrets() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| store::secrets::install(store::secrets::Secrets::in_memory()));
}
