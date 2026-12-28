//! What the user is told when Jellyfin can't be reached or refuses.

use super::*;

/// Called when the server says our token is no longer valid.
fn session_expired(app: &AppRef, w: &AppWindow) {
    if app.jf().is_none() {
        return;
    }
    // "Sign in" on a message over the player leads here too.
    crate::player::stop(app, w);
    leave_account(app, w);
    let st = w.global::<AppState>();
    st.set_signin_error("Your session has expired. Sign in again.".into());
    st.set_signin_error_field("".into());
    app.reset(w, Route::SignIn);
}

/// Shows a toast for a Jellyfin error, or signs out on 401.
pub fn report(app: &AppRef, w: &AppWindow, what: &str, e: &jellyfin::Error) {
    if matches!(e, jellyfin::Error::Unauthorized) {
        session_expired(app, w);
    } else {
        // Shown on Home and Downloads: downloads still play.
        went_offline(w, e);
        app.toast(format!("{what}: {}", friendly(e)), true);
    }
}

/// What the toasts about reaching the server are about.
pub(super) const CONNECTION: &str = "connection";

/// A page got no answer from the server. If that was only the page, the
/// watcher ends offline mode again.
pub(crate) fn go_offline(w: &AppWindow) {
    w.global::<AppState>().set_offline(true);
    crate::downloads::ask_server();
}

/// Goes offline if `e` says that the server is away and there is something to
/// show without it. Returns whether it did.
pub(crate) fn went_offline(w: &AppWindow, e: &jellyfin::Error) -> bool {
    let goes = e.is_away() && crate::downloads::has_downloads();
    if goes {
        go_offline(w);
    }
    goes
}

/// The server answered: out of offline mode, if it was on.
pub(crate) fn leave_offline(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    if !st.get_offline() {
        return;
    }
    st.set_offline(false);
    back_online(app, w);
    app.toast_latest(CONNECTION, "Back online", crate::app::ToastKind::Success);
    crate::downloads::wake_sync();
    crate::tracking::jellyfin_reachable(app);
    // Home still shows the downloads and the offline strip.
    if st.get_home_offline() {
        load_home(app, w);
    }
    // And a show's page only what is kept with its downloads.
    if st.get_details_saved() && matches!(app.route(), Route::Details { .. }) {
        refresh_current(app, w);
    }
}
