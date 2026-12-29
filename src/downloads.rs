//! Offline downloads: a queue of movies and episodes saved to disk, the
//! Downloads screen, playing them without a connection, and sending the
//! progress made offline back to Jellyfin.
//!
//! What the iOS app does alike is in [`kuragari_core::downloads`]: the list
//! and its rules, the transfer and the sending. This is the rest: Settings,
//! the store, the workers that watch the server and the connection, toasts
//! and screens.
//!
//! The list of downloads is one JSON value in the settings table (key
//! `downloads`). Each entry keeps the Jellyfin item, so the Downloads
//! screen and offline playback need no server. Files are written to
//! `<name>.part` and renamed when complete; an original-quality download
//! continues where it stopped (HTTP `Range`) after a pause, a network error
//! or a restart.
//!
//! Progress made while playing a download is kept on the entry
//! (`position_ticks`, `played`) and marked `pending_sync` until the server
//! has it: the normal playback reports cover the online case, and the sync
//! worker sends the rest with `update_user_data` once the server answers.
//!
//! Shows can be synced: a rule per show (key `download_rules`) keeps the
//! next few unwatched episodes downloaded, and watched downloads are
//! deleted right away, some days after watching, or once more than a few
//! newer ones are watched (Settings, or the show's own rule). Deleting a
//! whole show turns its sync off, unless Settings says otherwise. The shows
//! on the Watching list of AniList or Simkl can be synced as one, see [`watching`].
//!
//! A space limit (Settings) only holds back new downloads: one that
//! doesn't fit beside what is on disk and on its way stays queued ("no-space")
//! until there is room. Nothing is deleted for it. See [`plan`].
//!
//! Persistence: [`save`] only asks for a write; one writer at a time takes
//! a fresh snapshot of the list and stores it on a blocking thread, so
//! writes never land out of order and never run on the UI thread. The list
//! is read entry by entry: an entry this build can't read (e.g. written by
//! a newer one) is kept as it was and written back unchanged.
//!
//! With "Don't download over cellular" on, a watcher asks the system about
//! the connection every few seconds. On cellular, running downloads go back
//! to the queue and [`pump`] starts none until the connection changes.
//!
//! A download that breaks off because of the server doesn't fail for good:
//! it goes back to the queue, and [`server_watcher`] asks whether the server
//! answers. While it doesn't, nothing starts; once it does, everything
//! carries on. When the server is fine and only that download breaks off, it
//! starts again after a while, and is marked failed after a few times.
//!
//! Downloads remember the server and user they were made for; offline
//! progress is only sent while that account is signed in.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use jellyfin::{Item, ItemKind, MediaSource};
use kuragari_core::messages::MessageGroup;
use serde::Deserialize;
use slint::{ComponentHandle, Model, SharedString};

use crate::app::{AppRef, Route, ToastKind, model, sync_model, update_rows};
use crate::filters::{self, Menu, Saved};
use crate::{AppState, AppWindow, Card, DownloadGroup, DownloadRow, HomeRow, Episode, Screen, Season, Opt, SeasonDownload, SettingsSearch, SyncedShow};

mod actions;
mod cellular;
mod cleanup;
mod files;
pub mod finished;
mod groups;
mod list;
mod marks;
mod menu;
mod offline;
mod queue;
mod run;
mod screen;
mod server;
mod show_page;
mod shows;
mod space;
mod sync;
mod trash;
mod watching;

/// Seerr's requests (`crate::request_list`), after Shows and Movies: none of
/// the downloads are on it.
pub(crate) const REQUESTS_TAB: i32 = 2;

pub(crate) use kuragari_core::downloads::*;

pub(crate) use cellular::*;
pub(crate) use cleanup::*;
use files::*;
pub(crate) use groups::*;
pub(crate) use list::*;
pub(crate) use marks::*;
pub(crate) use menu::*;
// Named, as the shared one takes the list.
pub(crate) use offline::next_downloaded;
pub(crate) use offline::*;
pub(crate) use queue::*;
pub(crate) use screen::*;
pub(crate) use show_page::*;
pub(crate) use space::*;
pub(crate) use sync::*;

use actions::*;
use run::*;
pub use server::{ask_server, look_again};
use server::*;
use shows::*;
use trash::*;

pub fn init(app: &AppRef, w: &AppWindow) {
    let mut read_only = false;
    let (mut entries, unreadable) = match app.store.get::<serde_json::Value>(KEY) {
        Ok(Some(raw)) => match parse_list(raw.clone()) {
            Ok(parsed) => parsed,
            Err(e) => {
                // Keep a copy before anything overwrites it.
                let backup = format!("{KEY}.unreadable.{}", now_unix());
                log::warn!("download list unreadable ({e}); saved a copy as {backup}");
                if let Err(e) = app.store.set(&backup, &raw) {
                    log::warn!("couldn't back up the download list, so it won't be changed: {e}");
                    read_only = true;
                }
                (Vec::new(), Vec::new())
            }
        },
        Ok(None) => (Vec::new(), Vec::new()),
        Err(e) => {
            log::warn!("download list unreadable, so it won't be changed: {e}");
            read_only = true;
            (Vec::new(), Vec::new())
        }
    };
    for part in carry_on(&mut entries, file_len) {
        log::info!("{} held several downloads; they start again", part.display());
        let _ = std::fs::remove_file(&part);
    }
    let rules = match app.store.get::<serde_json::Value>(RULES_KEY) {
        Ok(Some(r)) => parse_rules(r),
        Ok(None) => Default::default(),
        Err(e) => {
            log::warn!("show download settings unreadable: {e}");
            Default::default()
        }
    };
    watching::init(app);
    let _ = MANAGER.set(Arc::new(Manager {
        app: app.clone(),
        list: Downloads::new((entries, unreadable), rules),
        read_only,
        save_requested: AtomicU64::new(0),
        save_written: Mutex::new(0),
        sync_wake: tokio::sync::Notify::new(),
        cellular_wake: tokio::sync::Notify::new(),
        server_wake: tokio::sync::Notify::new(),
        rules_save: Mutex::new(()),
        shows_dirty: AtomicBool::new(true),
    }));
    if let Some(d) = downloads() {
        d.read_marks(&app.store);
    }
    // In case the app ended between saving the settings and the rules.
    watching::follow(app);
    // Deletes still waiting on Undo when Kuragari last stopped (it quit before
    // they were done, or crashed): finish them now.
    match app.store.get::<Vec<TrashBatch>>(TRASH_KEY) {
        Ok(Some(batches)) if !batches.is_empty() && !read_only => {
            let ids: HashSet<String> =
                batches.iter().flat_map(|b| b.entries.iter().map(|t| t.entry.id.clone())).collect();
            log::info!("finishing {} deleted download(s) from last time", ids.len());
            // Written together with the list, so they aren't on it; if one
            // is anyway, the delete wins.
            with_entries(|es| es.retain(|e| !ids.contains(&e.id) || e.removed));
            if let Some(d) = downloads() {
                d.with_trash(|t| *t = batches);
            }
            commit_trash(app, |_, _| true, true);
        }
        Ok(_) => {}
        Err(e) => log::warn!("couldn't read the downloads waiting to be deleted: {e}"),
    }

    let st = w.global::<AppState>();
    macro_rules! on {
        ($setter:ident, |$app:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let a = app.clone();
            st.$setter(move |$($arg),*| {
                let $app = &a;
                let Some($w) = a.ui.upgrade() else { return };
                let $w = &$w;
                $body
            });
        }};
    }
    on!(on_go_downloads, |app, w| {
        app.push(w, Route::Downloads);
        select(w, false);
        refresh_ui(app, w, true);
        know_favourites(app);
        // Start on the tab that has something in it.
        let st = w.global::<AppState>();
        if st.get_downloads_tab() == 0 && st.get_download_shows().row_count() == 0 && st.get_download_movies().row_count() > 0 {
            st.set_downloads_tab(1);
        }
        if st.get_seerr_enabled() {
            crate::request_list::shown(app, w);
        }
    });
    on!(on_open_download_show, |app, w, key| open_show(app, w, key.to_string()));
    on!(on_show_downloaded, |app, w, downloads| show_side(app, w, downloads));
    on!(on_select_download_show_season, |app, w, index| select_show_season(app, w, index));
    on!(on_delete_download_show, |app, w, key, season| {
        // -1 is the only value that means "the whole show"; any other
        // negative number is a bad index and deletes nothing.
        if season < -1 {
            return;
        }
        trash_shows(app, w, |e| group_key(&e.item) == key.as_str() && (season < 0 || season_of(&e.item) == season));
    });
    on!(on_set_show_sync, |app, w, key, title, count| {
        let on_list = watching::shows().contains(key.as_str());
        // -1: as in Settings. A show on a Watching list goes by that, any
        // other gets the number there.
        let as_in_settings = count < 0;
        let count = if as_in_settings && !on_list { crate::prefs::get().auto_watching_per_show.max(1) as i32 } else { count };
        let was = menu_value(Some(&rule(&key)), on_list);
        set_rule(app, w, &key, &title, |r| {
            r.sync = count.max(0) as u32;
            r.as_in_settings = as_in_settings;
            r.left_out = count == 0 && (on_list || r.left_out);
            r.error = None;
        });
        if count > 0 {
            app.toast_about(MessageGroup::Downloads, auto_download_text(count as u32, &title, effective_cleanup(&key)));
        } else if was != 0 {
            // Also for -1: the next check queues those the total has room for.
            let dropped = with_entries(|es| drop_unwanted(es, &key, &HashSet::new())).unwrap_or_default();
            if !dropped.is_empty() {
                discard_files(app, dropped);
                save(app);
                refresh_ui(app, w, true);
            }
        }
        if count < 0 {
            app.toast_about(MessageGroup::Downloads, format!("{title} auto-downloads with your Watching list, as in Settings"));
        } else if count == 0 && was != 0 {
            app.toast_about(MessageGroup::Downloads, format!("Stopped syncing {title}. Its downloaded episodes stay."));
        }
    });
    on!(on_set_show_quality, |app, w, key, title, quality| {
        set_rule(app, w, &key, &title, |r| r.quality = u32::try_from(quality).ok());
        // Waiting ones may fit now (or not any more).
        pump(app);
        refresh_ui(app, w, false);
        let title = if title.is_empty() { "this show".to_string() } else { title.to_string() };
        let ids = no_space();
        let waiting = with_entries(|es| {
            es.iter().filter(|e| ids.contains(&e.id) && group_key(&e.item) == key.as_str()).count()
        });
        let what = match quality {
            0 => format!("New downloads of {title} keep the original file"),
            q if q > 0 => format!("New downloads of {title} are converted to {q} Mbit/s"),
            _ => format!("New downloads of {title} use the quality from Settings"),
        };
        said(app, what, waiting.unwrap_or(0));
    });
    on!(on_set_show_cleanup, |app, w, key, mode, hours, keep| {
        let before = rule(&key).cleanup;
        set_rule(app, w, &key, "", |r| {
            r.cleanup = (mode >= 0).then(|| Cleanup::from_parts(mode, hours.max(1) as u32, keep.max(1) as u32));
        });
        cleanup_changed(app, w, Revert::Show(key.to_string(), before));
    });
    on!(on_cleanup_confirm, |app, w, yes| confirm_cleanup(app, w, yes));
    on!(on_finished_answer, |app, w, delete| finished::answer(app, w, delete));
    finished::init(app);
    on!(on_download, |app, w, id| download_from_details(app, w, id.to_string()));
    st.on_card_download_state(|id, kind| card_state(&id, &kind).into());
    on!(on_card_download, |app, _w, id, kind, title| download_card(app, &id, &kind, &title));
    on!(on_card_show_download, |_app, w, id| show_download(w, &id));
    on!(on_download_season, |app, w, row| download_season(app, w, row));
    on!(on_download_again, |app, w, id| download_again(app, w, &[id.to_string()]));
    on!(on_download_resume, |app, w, id| resume(app, w, &id));
    {
        let w = w.as_weak();
        st.on_download_actions(move |scope, id| {
            model(w.upgrade().map(|w| actions_for(&w, &scope, &id)).unwrap_or_default())
        });
    }
    on!(on_download_act, |app, w, action, scope, id| act(app, w, &action, &scope, &id));
    on!(on_downloads_select, |_app, w, on| select(w, on));
    on!(on_downloads_select_toggle, |_app, w, id, range| toggle(w, &id, range));
    on!(on_downloads_select_all, |_app, w| toggle_all(w));
    on!(on_downloads_select_act, |app, w, action| act_on_selected(app, w, &action));
    on!(on_downloads_pause_all, |app, w| {
        let ids: Vec<String> = with_entries(|es| {
            es.iter()
                .filter(|e| matches!(e.state, State::Queued | State::Downloading))
                .map(|e| e.id.clone())
                .collect()
        })
        .unwrap_or_default();
        pause_ids(app, w, &ids);
    });
    on!(on_downloads_resume_all, |app, w| {
        let ids: Vec<String> = with_entries(|es| {
            es.iter()
                .filter(|e| matches!(e.state, State::Paused | State::Failed))
                .map(|e| e.id.clone())
                .collect()
        })
        .unwrap_or_default();
        resume_ids(app, w, &ids);
    });
    on!(on_open_downloads_folder, |app, _w| {
        let dir = root_dir(app);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| open::that_detached(&dir)) {
            app.toast(format!("Couldn't open the folder: {e}"), true);
        }
    });

    crate::prefs::set_default_download_dir(w, &default_dir(app));
    undo_unanswered(app, w);
    apply_cleanup(app, false);
    refresh_ui(app, w, true);
    // Already waiting for space when Kuragari closed: no news.
    announce_no_space(app, false);
    fill_missing_art(app);
    pump(app);
    let app2 = app.clone();
    app.rt.spawn(sync_worker(app2));
    app.rt.spawn(cellular_watcher(app.clone()));
    app.rt.spawn(server_watcher(app.clone()));
    app.rt.spawn(follow_server(app.clone()));
}

#[cfg(test)]
mod tests;
