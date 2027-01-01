//! Carrying on once the server is back.

use std::sync::LazyLock;

use kuragari_core::away;
use tokio::sync::watch;

use super::*;

/// A check that takes longer counts as unanswered.
pub(super) const SERVER_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether the server answers, as far as downloads know.
static SERVER: LazyLock<watch::Sender<Server>> = LazyLock::new(watch::Sender::default);

pub(super) fn server() -> Server {
    *SERVER.borrow()
}

fn set_server(now: Server) {
    SERVER.send_replace(now);
}

/// A download broke off because of the server: nothing starts until the
/// watcher has looked. Call once the download is back in the queue. One that
/// is away already is asked when its pause is over.
pub fn ask_server() {
    let asks = SERVER.send_if_modified(|s| {
        let up = *s == Server::Up;
        if up {
            *s = Server::Asked;
        }
        up
    });
    if asks && let Some(m) = mgr() {
        m.server_wake.notify_one();
    }
}

/// Whether the server answered when it was last asked.
pub fn server_answers() -> bool {
    server() == Server::Up
}

/// Has [`server_watcher`] look when the server doesn't answer, whatever asked.
pub(super) async fn follow_server(app: AppRef) {
    loop {
        away::gone_from(|| app.jf(), &app.jf_changed).await;
        ask_server();
        // The watcher asks by itself until it is back.
        let _ = SERVER.subscribe().wait_for(|s| *s == Server::Up).await;
    }
}

/// The window is in front again, or the connection is another one: a server
/// that was away is asked at once.
pub fn look_again() {
    if server() != Server::Up
        && let Some(m) = mgr()
    {
        m.server_wake.notify_one();
    }
}

/// Finds out whether the server answers after a download broke off, and
/// starts the downloads again once it does.
pub(super) async fn server_watcher(app: AppRef) {
    let Some(m) = mgr().cloned() else { return };
    let mut checks: Option<away::Checks> = None;
    loop {
        let before = server();
        if before == Server::Up {
            checks = None;
            m.server_wake.notified().await;
            continue;
        }
        // Signing in wakes this.
        let Some(client) = app.jf() else {
            // It would hear of the signing in instead.
            checks = None;
            set_server(Server::SignedOut);
            m.server_wake.notified().await;
            continue;
        };
        // From before it is asked: a page may be answered meanwhile.
        let next = match checks.take() {
            Some(c) => checks.insert(c.of(&client)),
            None => checks.insert(away::Checks::new(&client, &m.server_wake)),
        };
        let now = match tokio::time::timeout(SERVER_CHECK_TIMEOUT, client.me()).await {
            Ok(answer) => {
                if !answer.as_ref().is_err_and(|e| e.is_away()) {
                    next.was_answered();
                }
                server_after(answer.map(drop))
            }
            Err(_) => Server::Away,
        };
        set_server(now);
        if now == Server::Up {
            let was_away = before != Server::Asked;
            let acct = account(&app).unwrap_or_default();
            let failed = with_entries(|es| server_answered(es, was_away, |e| e.belongs_to(&acct), Instant::now(), crate::prefs::get().hide_spoilers)).unwrap_or_default();
            if was_away {
                log::info!("downloads: the server is back");
            }
            app.toast_failed_downloads(&failed);
            save(&app);
            pump(&app);
        } else if now != before {
            // What finished is announced without waiting for the rest.
            save(&app);
            log::info!("downloads: {}", if now == Server::Away { "the server is away, waiting" } else { "signed out, waiting" });
        }
        if now != before {
            let app2 = app.clone();
            let was_away = before != Server::Asked;
            app.on_ui(move |w| server_changed(&app2, w, now, was_away));
        }
        if now != Server::Up {
            next.next().await;
        }
    }
}

/// Shows what the watcher found, the way a page that couldn't load does.
fn server_changed(app: &AppRef, w: &AppWindow, now: Server, was_away: bool) {
    let st = w.global::<AppState>();
    match now {
        Server::Away => {
            st.set_offline(true);
            crate::library::name_next_here(app, w);
        }
        Server::SignedOut => app.toast_with_action(
            "Jellyfin signed you out. Downloads carry on once you sign in again.",
            ToastKind::Info,
            "Sign in",
            |app, w| crate::library::report(app, w, "", &jellyfin::Error::Unauthorized),
        ),
        // Only that one request failed. Its page asks again after a pause:
        // loaded at once, it could fail the same way over and over.
        _ if !was_away => st.set_offline(false),
        _ if st.get_offline() => {
            // Loads Home itself if that shows only downloads.
            let home_loads = st.get_home_offline() && app.route() == Route::Home;
            crate::library::leave_offline(app, w);
            if !home_loads {
                crate::library::refresh_current(app, w);
            }
            // What else waits for it, such as the libraries in the rail.
            crate::again::hurry();
            kuragari_core::next_season::look_at_waiting(app);
        }
        _ => {}
    }
    refresh_ui(app, w);
}
