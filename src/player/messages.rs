//! The player's error panel and the tracker confirmation.

use kuragari_core::tracking::Told;

use super::*;

/// Shows the error panel in the player ("Try again" repeats the last play).
pub(super) fn show_error(w: &AppWindow, title: &str, detail: &str) {
    dip(w, false);
    w.set_status_text("".into());
    let st = w.global::<AppState>();
    st.set_skip_label("".into());
    st.set_player_error(title.into());
    st.set_player_error_detail(detail.into());
    st.set_player_retry_at(-1.0);
    st.set_player_error_kind("".into());
    st.set_player_can_transcode(false);
}

pub(super) fn clear_error(w: &AppWindow) {
    clear_ask(w);
    let st = w.global::<AppState>();
    st.set_player_error("".into());
    st.set_player_error_detail("".into());
    st.set_player_retry_at(-1.0);
    st.set_player_error_kind("".into());
    st.set_player_can_transcode(false);
}

/// The server by the name the rest of the app uses ("Living Room"), for
/// error text; "your server" before one is known.
pub(super) fn server_name(w: &AppWindow) -> String {
    let name = w.global::<AppState>().get_server_name();
    if name.trim().is_empty() { "your server".into() } else { name.to_string() }
}

/// Puts the trackers' confirmation for `item_id` on the up-next card when
/// that item is the one that just ended and the card is up. Returns false
/// (so the caller shows its usual toast) otherwise. UI thread only.
pub fn show_tracked(w: &AppWindow, item_id: &str, text: &str, told: &[Told]) -> bool {
    let ended = LAST_ENDED.with(|l| l.borrow().as_deref() == Some(item_id));
    let card_up = UP_NEXT.with(|u| u.borrow().is_some());
    if !ended || !card_up {
        return false;
    }
    let st = w.global::<AppState>();
    st.set_up_next_notes(crate::toast_rows::notes(told));
    st.set_up_next_note(text.into());
    true
}
