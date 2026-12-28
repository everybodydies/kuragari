//! The menu for a title with more than one file: which one plays and
//! downloads. See [`kuragari_core::versions`].

use std::sync::Mutex;

use jellyfin::{Client, Item};
use kuragari_core::versions as core;
pub use kuragari_core::versions::{ResumePoints, Which, episodes, file_id, has_versions};
use slint::{ComponentHandle, Model, SharedString};

use crate::app::{AppRef, model};
use crate::library::episode_code;
use crate::{AppState, AppWindow, Opt};

/// A name and its details share a line in the menu up to about this many
/// letters.
const LINE_CHARS: usize = 48;
/// Longer names are cut in the button.
const BUTTON_CHARS: usize = 24;

/// See [`core::is_wanted`].
pub fn is_wanted(app: &AppRef, item: &Item, source_id: &str, which: Which<'_>) -> bool {
    core::is_wanted(&app.store, item, source_id, which)
}

/// See [`core::settle`].
pub async fn settle(app: &AppRef, client: &Client, item: Item, which: Which<'_>) -> Item {
    core::settle(&app.store, client, item, which).await
}

/// What the menu offers, and the version that is downloaded.
static OFFERED: Mutex<Option<(core::Offer, Option<String>)>> = Mutex::new(None);

fn offered() -> Option<core::Offer> {
    OFFERED.lock().ok()?.as_ref().map(|(offer, _)| offer.clone())
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let app = app.clone();
    w.global::<AppState>().on_pick_version(move |row| {
        if let Some(w) = app.ui.upgrade() {
            pick(&app, &w, row);
        }
    });
}

/// Whether the details need a line of their own. Chinese, Japanese and Korean
/// letters are as wide as two others.
fn stacked<'a>(rows: impl IntoIterator<Item = (&'a str, &'a str)>) -> bool {
    let width = |s: &str| s.chars().map(|c| if ('\u{1100}'..='\u{ffef}').contains(&c) && !('\u{2000}'..'\u{2e80}').contains(&c) { 2 } else { 1 }).sum::<usize>();
    rows.into_iter().any(|(name, detail)| width(name) + width(detail) > LINE_CHARS)
}

fn button(label: &str) -> String {
    let short = if label.chars().count() > BUTTON_CHARS {
        format!("{}…", label.chars().take(BUTTON_CHARS - 1).collect::<String>().trim_end())
    } else {
        label.to_owned()
    };
    format!("Version · {short}")
}

/// Shows the menu for `item`, as [`settle`] left it. `None`, or a title with
/// one file: no menu.
pub fn offer(w: &AppWindow, item: Option<&Item>) {
    let st = w.global::<AppState>();
    let have = item.and_then(|i| crate::downloads::version_of(&i.id));
    let Some(offer) = item.and_then(|i| core::Offer::new(i, have.as_deref())) else {
        if let Ok(mut o) = OFFERED.lock() {
            *o = None;
        }
        if st.get_versions().row_count() > 0 {
            st.set_versions(model(Vec::new()));
        }
        return;
    };
    let row = |(i, r): (usize, &core::Row)| Opt {
        label: r.name.as_str().into(),
        value: i as i32,
        detail: r.detail.as_str().into(),
        disabled: false,
    };
    let rows: Vec<Opt> = offer.rows.iter().enumerate().map(row).collect();
    st.set_versions_stacked(stacked(offer.rows.iter().map(|r| (r.name.as_str(), r.detail.as_str()))));
    st.set_version_heading(offer.heading.as_str().into());
    st.set_version_for(if offer.is_episode() { episode_code(&offer.item).into() } else { SharedString::new() });
    choose(&st, offer.chosen, &offer.rows[offer.chosen].name);
    // Unchanged on a reload: an open menu stays.
    if !st.get_versions().iter().eq(rows.iter().cloned()) {
        st.set_versions(model(rows));
    }
    if let Ok(mut o) = OFFERED.lock() {
        *o = Some((offer, have));
    }
}

/// A download was finished or deleted: the menu says which version is one.
pub fn downloads_changed(w: &AppWindow) {
    // Asked every half second while something downloads.
    let same = OFFERED.lock().is_ok_and(|o| o.as_ref().is_none_or(|(o, have)| *have == crate::downloads::version_of(&o.item.id)));
    if !same && let Some(o) = offered() {
        offer(w, Some(&o.item));
    }
}

fn choose(st: &AppState, row: usize, label: &str) {
    st.set_version(row as i32);
    st.set_version_text(button(label).into());
}

fn pick(app: &AppRef, w: &AppWindow, row: i32) {
    let Some(core::Offer { item, rows, .. }) = offered() else { return };
    let Some((row, picked)) = usize::try_from(row).ok().and_then(|i| Some((i, rows.get(i)?))) else { return };
    if let Err(e) = core::choose(&app.store, &item, &picked.id) {
        log::warn!("couldn't save the picked version: {e}");
        app.toast("Couldn't save your pick", true);
        return;
    }
    crate::library::forget_ahead();
    // At once; the badges, facts and resume point come with the reload.
    choose(&w.global::<AppState>(), row, &picked.name);
    crate::library::refresh_current(app, w);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_take_a_line_of_their_own() {
        assert!(!stacked([("2160p HDR", "4K · HDR10 · 62.0 GB · Downloaded")]));
        assert!(stacked([("1080p", ""), ("Extended Collector's Edition", "4K · HDR10+ · 118.0 GB")]));
        assert!(stacked([("ディレクターズ・カット完全版", "1080p · 31.6 GB · Downloaded")]));
        assert_eq!(button("Extended Collector's Edition"), "Version · Extended Collector's Ed…");
    }
}
