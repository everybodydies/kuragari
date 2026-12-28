//! "Don't download over cellular": watches the connection and holds the queue.

use super::*;

/// How often the connection is checked while downloads avoid cellular.
const CELLULAR_INTERVAL: Duration = Duration::from_secs(5);
/// A check that takes longer counts as unanswered.
const CELLULAR_TIMEOUT: Duration = Duration::from_secs(10);

/// What the last check of the connection said.
static CONNECTION: Mutex<Connection> = Mutex::new(Connection::NotChecked);

fn connection() -> Connection {
    CONNECTION.lock().map(|c| *c).unwrap_or_default()
}

fn set_connection(now: Connection) {
    if let Ok(mut c) = CONNECTION.lock() {
        *c = now;
    }
}

/// Downloads wait: the setting is on and this is cellular.
pub(super) fn held() -> bool {
    connection().holds(crate::prefs::get().download_not_on_cellular)
}

/// Whether the connection lets downloads start.
pub(super) fn may_start() -> bool {
    connection().may_start(crate::prefs::get().download_not_on_cellular)
}

/// "Don't download over cellular" was switched.
pub fn cellular_changed(app: &AppRef, w: &AppWindow) {
    if crate::prefs::get().download_not_on_cellular {
        // Forget an answer from the last time it was on.
        set_connection(Connection::NotChecked);
        if let Some(m) = mgr() {
            m.cellular_wake.notify_one();
        }
    } else {
        pump(app);
    }
    refresh_ui(app, w, false);
}

/// What the computer is connected through, asked now. `None`: not known.
pub async fn link() -> Option<netcost::Link> {
    let check = tokio::task::spawn_blocking(netcost::link);
    tokio::time::timeout(CELLULAR_TIMEOUT, check).await.ok().and_then(Result::ok).flatten()
}

/// Checks the connection while the setting is on, and holds or starts
/// downloads when it changes.
pub(super) async fn cellular_watcher(app: AppRef) {
    let Some(m) = mgr().cloned() else { return };
    let mut misses = 0;
    loop {
        if !crate::prefs::get().download_not_on_cellular {
            m.cellular_wake.notified().await;
            continue;
        }
        let answer = link().await;
        // No internet, but the server may be on this network.
        let answer = match (answer, app.jf()) {
            (Some(netcost::Link::Offline), Some(client)) => {
                let reached = tokio::time::timeout(CELLULAR_TIMEOUT, client.public_info()).await;
                Some(if matches!(reached, Ok(Ok(_))) { netcost::Link::Other } else { netcost::Link::Offline })
            }
            (answer, _) => answer,
        };
        let before = connection();
        let now = connection_after(before, answer, &mut misses);
        set_connection(now);
        if held() {
            m.list.hold_running();
        }
        if before != now {
            if let Some(client) = app.jf() {
                client.network_changed();
            }
            if now != Connection::None {
                look_again();
                crate::requests::look_again();
                kuragari_core::tracking::look_again();
            }
            log::info!("downloads: {}", match now {
                Connection::Cellular => "on cellular, waiting",
                Connection::NotCellular => "not on cellular",
                Connection::None => "no connection",
                Connection::Unknown | Connection::NotChecked => "can't tell whether this is cellular",
            });
            save(&app);
            pump(&app);
            let app2 = app.clone();
            app.on_ui(move |w| {
                w.global::<crate::Prefs>().set_cellular_unknown(now == Connection::Unknown);
                refresh_ui(&app2, w, false);
            });
        }
        tokio::select! {
            _ = m.cellular_wake.notified() => {}
            _ = tokio::time::sleep(CELLULAR_INTERVAL) => {}
        }
    }
}
