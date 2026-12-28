//! System notifications: new episodes of shows you've started, Seerr
//! requests that arrived, finished downloads and new versions of Kuragari
//! (found by `updates`), each with a switch in Settings. They only come
//! while Kuragari is open.
//!
//! Finished downloads are handed in by `downloads` ([`downloaded`]). For the
//! rest one task asks Jellyfin and Seerr (never Simkl or AniList) every few
//! minutes and compares the answer with the last one, so nothing is said
//! about what was there when Kuragari started. A click opens the title.
//! What is news, and its wording, is in `kuragari_core::news`.
//! When the system takes no notifications, a toast says it instead.

use std::time::Duration;

use jellyfin::Item;
use kuragari_core::news::{Note, Open, arrived_requests, download_note, episode_notes, find_arrived, new_episodes, request_note, request_notes};
use slint::ComponentHandle;

use crate::app::{AppRef, Route, in_use, raise};
use crate::{AppState, prefs};

#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use toasts as platform;
#[cfg(all(unix, not(target_os = "macos")))]
use xdg as platform;

/// Before the first check: signing in comes first.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// Between checks.
const INTERVAL: Duration = Duration::from_secs(5 * 60);

pub fn init(app: &AppRef) {
    platform::init(app);
    app.rt.spawn(watch(app.clone()));
}

/// Downloads finished: one movie, or episodes of one show, each with
/// whether it was started already. Not said while the window is in use, a
/// playing video included: Downloads shows it there.
pub fn downloaded(app: &AppRef, items: &[(Item, bool)]) {
    let p = prefs::get();
    if p.notify_downloads
        && let Some(note) = download_note(items, p.hide_spoilers)
    {
        let app2 = app.clone();
        app.on_ui(move |w| {
            if !in_use(w) {
                // Not on the UI thread: the system may take a moment.
                app2.rt.clone().spawn_blocking(move || platform::show(&app2, note));
            }
        });
    }
}

/// A new version of Kuragari is out.
/// `body` says what a click does.
pub fn new_version(app: &AppRef, version: &str, body: &str, open: Open) {
    platform::show(app, Note { title: format!("Kuragari {version} is out"), body: body.into(), open });
}

/// A click on a notification.
fn clicked(app: &AppRef, open: Open) {
    if let Open::Page(url) = open {
        return crate::open_url(app, url);
    }
    let app2 = app.clone();
    if open == Open::Update {
        return app.on_ui(move |w| crate::updates::open(&app2, w));
    }
    app.on_ui(move |w| {
        raise(w);
        let Open::Item(id, kind) = open else { return };
        // A sheet stays: it may hold changes, and would cover the title.
        if app2.route() == Route::SignIn || w.invoke_sheet_showing() {
            return;
        }
        let st = w.global::<AppState>();
        if app2.route() == Route::Player {
            st.invoke_stop_playback();
        }
        // Offline, opening a downloaded title would play it.
        if st.get_offline() && crate::downloads::local_playback(&app2, &id).is_some() {
            st.invoke_go_downloads();
            return;
        }
        crate::library::open_item(&app2, w, id, kind.to_string());
    });
}

/// The system didn't take `notes`: one toast says them all.
fn not_shown(app: &AppRef, notes: &[Note], why: &dyn std::fmt::Display) {
    log::warn!("system notifications: {why}");
    // A toast can't be clicked: that one gets its button.
    let (updates, notes): (Vec<_>, Vec<_>) = notes.iter().cloned().partition(|n| n.open == Open::Update);
    if !notes.is_empty() {
        app.toast_info(toast_text(&notes));
    }
    if !updates.is_empty() {
        let app2 = app.clone();
        app.on_ui(move |w| crate::updates::offer(&app2, w));
    }
}

/// The logo as a file, for systems where Kuragari isn't installed with an
/// icon of its own. (macOS takes no icon.)
#[cfg(not(target_os = "macos"))]
fn icon_file(app: &AppRef) -> Option<std::path::PathBuf> {
    static ICON: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let path = app.paths.cache_dir.join("notification-icon.png");
        std::fs::write(&path, include_bytes!("../assets/logo/app-icon-256.png"))
            .map_err(|e| log::warn!("notification icon: {e}"))
            .ok()
            .map(|()| path)
    })
    .clone()
}

// ----- Checking for news --------------------------------------------------------------

async fn watch(app: AppRef) {
    let mut episodes = None;
    let mut requests = None;
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        let p = prefs::get();
        // Turned off, or signed out: what comes meanwhile isn't news later.
        match app.jf().filter(|_| p.notify_episodes) {
            Some(jf) => match new_episodes(&jf, &mut episodes).await {
                Ok(shows) => {
                    let notes = episode_notes(&shows, p.hide_spoilers);
                    if !notes.is_empty() {
                        // Home has them too, without a visit to another page.
                        crate::library::server_moved(&app);
                    }
                    show_all(&app, notes);
                }
                Err(e) => log::info!("checking for new episodes: {e}"),
            },
            None => episodes = None,
        }
        match crate::requests::seerr_client().filter(|_| p.notify_requests) {
            Some(c) => match arrived_requests(&c, &mut requests).await {
                Ok(arrived) => {
                    let mut notes = Vec::new();
                    for a in arrived {
                        let open = match app.jf() {
                            Some(jf) => find_arrived(&jf, &a).await,
                            None => Open::Window,
                        };
                        notes.push(request_note(&a, open));
                    }
                    show_all(&app, request_notes(notes));
                }
                Err(e) => log::info!("checking Seerr requests: {e}"),
            },
            None => requests = None,
        }
        // The rail's number, whether or not its news is wanted.
        crate::request_list::count(&app);
        tokio::time::sleep(INTERVAL).await;
    }
}

fn show_all(app: &AppRef, notes: Vec<Note>) {
    for note in notes {
        platform::show(app, note);
    }
}

/// "Severance: 2 new episodes; Dune: Your request has arrived".
fn toast_text(notes: &[Note]) -> String {
    notes.iter().map(|n| format!("{}: {}", n.title, n.body)).collect::<Vec<_>>().join("; ")
}

// ----- Platforms ----------------------------------------------------------------------

/// Linux and the BSDs: the notification service on the session bus.
/// <https://specifications.freedesktop.org/notification-spec/latest/>
#[cfg(all(unix, not(target_os = "macos")))]
mod xdg {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    use futures_util::StreamExt;
    use mpris_server::zbus;
    use tokio::sync::mpsc;
    use zbus::zvariant::Value;

    use super::{Note, Open, clicked, icon_file, not_shown};
    use crate::app::AppRef;

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    static NOTES: OnceLock<mpsc::UnboundedSender<Note>> = OnceLock::new();

    pub fn init(app: &AppRef) {
        let (tx, rx) = mpsc::unbounded_channel();
        if NOTES.set(tx).is_ok() {
            app.rt.spawn(run(app.clone(), rx));
        }
    }

    pub fn show(_app: &AppRef, note: Note) {
        if let Some(tx) = NOTES.get() {
            let _ = tx.send(note);
        }
    }

    /// Connects to the bus once there is something to show, and stays to
    /// hear of clicks.
    async fn run(app: AppRef, mut notes: mpsc::UnboundedReceiver<Note>) {
        while let Some(note) = notes.recv().await {
            let mut next = Some(note);
            if let Err(e) = serve(&app, &mut notes, &mut next).await
                && let Some(note) = next
            {
                let mut missed = vec![note];
                while let Ok(note) = notes.try_recv() {
                    missed.push(note);
                }
                not_shown(&app, &missed, &e);
            }
        }
    }

    /// Shows `next`, then what comes in on `notes`, until the bus is gone.
    /// On an error `next` is the one that wasn't shown.
    async fn serve(
        app: &AppRef,
        notes: &mut mpsc::UnboundedReceiver<Note>,
        next: &mut Option<Note>,
    ) -> zbus::Result<()> {
        let bus = zbus::Connection::session().await?;
        let service = zbus::Proxy::new(&bus, SERVICE, PATH, SERVICE).await?;
        let mut clicks = service.receive_signal("ActionInvoked").await?;
        let icon = icon_file(app).and_then(|p| reqwest::Url::from_file_path(p).ok()).map(String::from);
        let mut shown: HashMap<u32, Open> = HashMap::new();
        loop {
            if let Some(note) = next.as_ref() {
                let id = notify(&service, note, icon.as_deref()).await?;
                shown.insert(id, note.open.clone());
                *next = None;
            }
            tokio::select! {
                note = notes.recv() => match note {
                    Some(note) => *next = Some(note),
                    None => return Ok(()),
                },
                click = clicks.next() => {
                    let Some(click) = click else { return Ok(()) };
                    // Other apps' clicks can come by too.
                    if let Ok((id, _action)) = click.body().deserialize::<(u32, String)>()
                        && let Some(open) = shown.remove(&id)
                    {
                        clicked(app, open);
                    }
                }
            }
        }
    }

    async fn notify(service: &zbus::Proxy<'_>, note: &Note, icon: Option<&str>) -> zbus::Result<u32> {
        // Where the text can hold markup, "Tom & Jerry" has to be escaped.
        let abilities: Vec<String> = service.call("GetCapabilities", &()).await?;
        let body = if abilities.iter().any(|a| a == "body-markup") { escape(&note.body) } else { note.body.clone() };
        // Matches assets/kuragari.desktop.
        let hints = HashMap::from([("desktop-entry", Value::from("kuragari"))]);
        // "default" is a click on the notification itself.
        let actions = ["default", "Open"];
        let args = ("Kuragari", 0u32, icon.unwrap_or("kuragari"), &note.title, body, &actions[..], hints, -1i32);
        service.call("Notify", &args).await
    }

    pub(super) fn escape(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
}

/// Windows: toasts.
#[cfg(windows)]
mod toasts {
    use tauri_winrt_notification::Toast;

    use super::{Note, clicked, icon_file, not_shown};
    use crate::app::AppRef;

    /// Who the toasts are from.
    const APP_ID: &str = "Kuragari";

    pub fn init(app: &AppRef) {
        if let Err(e) = register(app) {
            log::warn!("system notifications: {e}");
        }
    }

    /// Gives Windows a name and icon for [`APP_ID`]; it shows no toasts
    /// from an app it doesn't know.
    fn register(app: &AppRef) -> windows_registry::Result<()> {
        let key = windows_registry::CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
        key.set_string("DisplayName", "Kuragari")?;
        if let Some(icon) = icon_file(app) {
            key.set_string("IconUri", icon.display().to_string())?;
        }
        Ok(())
    }

    pub fn show(app: &AppRef, note: Note) {
        let (app2, open) = (app.clone(), note.open.clone());
        // Also runs for a click in the notification centre later on.
        let toast = Toast::new(APP_ID).title(&note.title).text1(&note.body).on_activated(move |_| {
            clicked(&app2, open.clone());
            Ok(())
        });
        if let Err(e) = toast.show() {
            not_shown(app, &[note], &e);
        }
    }
}

/// macOS: Notification Center.
#[cfg(target_os = "macos")]
mod mac {
    use notify_rust::{Notification, NotificationResponse};

    use super::{Note, clicked, not_shown};
    use crate::app::AppRef;

    /// macOS only takes notifications from an app bundle, and Kuragari has
    /// none yet: they come as Terminal's, where a build from source starts.
    const BUNDLE: &str = "com.apple.Terminal";

    pub fn init(_app: &AppRef) {
        if let Err(e) = notify_rust::set_application(BUNDLE) {
            log::warn!("system notifications: {e}");
        }
    }

    /// On a thread of its own, which waits for the click.
    pub fn show(app: &AppRef, note: Note) {
        let app = app.clone();
        let thread = std::thread::Builder::new().name("kuragari-notify".into());
        let started = thread.spawn(move || {
            let open = note.open.clone();
            let app2 = app.clone();
            let result = Notification::new().summary(&note.title).body(&note.body).show().and_then(|handle| {
                handle.wait_for_response(move |r: &NotificationResponse| {
                    if matches!(r, NotificationResponse::Default | NotificationResponse::Action(_)) {
                        clicked(&app2, open);
                    }
                })
            });
            if let Err(e) = result {
                not_shown(&app, &[note], &e);
            }
        });
        if let Err(e) = started {
            log::warn!("system notifications: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_says_all_that_the_system_did_not_show() {
        let note = |t: &str| Note { title: t.into(), body: "2 new episodes".into(), open: Open::Window };
        assert_eq!(toast_text(&[note("A"), note("B")]), "A: 2 new episodes; B: 2 new episodes");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn titles_are_not_markup() {
        assert_eq!(xdg::escape("Tom & <Jerry>"), "Tom &amp; &lt;Jerry&gt;");
    }
}
