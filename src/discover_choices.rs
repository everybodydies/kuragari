//! Settings > Home and Discover > Rows on Discover: which rows My list's Discover shows,
//! and their order. The rules are in [`kuragari_core::discover_rows`].

use kuragari_core::arrange::Arrangement;
use kuragari_core::discover_rows;
use kuragari_core::tracking::Service;
use slint::ComponentHandle;

use crate::{AppWindow, Prefs, ReorderRow, row_choices};

/// Fills the list with the rows there are with `services` in use; `rebuild`
/// as in [`row_choices::update`].
pub fn show(w: &AppWindow, a: &Arrangement, services: &[Service], rebuild: bool) {
    let ui = w.global::<Prefs>();
    let rows = discover_rows::ordered(a, services).into_iter().enumerate().map(|(pos, r)| ReorderRow {
        key: r.key.into(),
        title: r.title.into(),
        // With one service, all are its own.
        source: if services.len() > 1 { r.service.name() } else { "" }.into(),
        pos: pos as i32,
        shown: a.shows(r.key),
    });
    if let Some(new) = row_choices::update(&ui.get_discover_row_choices(), rows.collect(), rebuild) {
        ui.set_discover_row_choices(new);
    }
    ui.set_discover_rows_custom(discover_rows::is_arranged(a, services));
}

fn key_at(w: &AppWindow, pos: i32) -> Option<String> {
    row_choices::key_at(&w.global::<Prefs>().get_discover_row_choices(), pos)
}

/// `a` with the row at `pos` turned on or off.
pub fn with_shown(w: &AppWindow, a: &Arrangement, pos: i32, shown: bool) -> Arrangement {
    let mut a = a.clone();
    if let Some(key) = key_at(w, pos) {
        a.set_shown(&key, shown);
    }
    a
}

/// `a` with the row at `from` moved to `to`.
pub fn with_moved(w: &AppWindow, a: &Arrangement, services: &[Service], from: i32, to: i32) -> Arrangement {
    match (key_at(w, from), key_at(w, to)) {
        (Some(key), Some(target)) => discover_rows::with_moved(a, services, &key, &target),
        _ => a.clone(),
    }
}
