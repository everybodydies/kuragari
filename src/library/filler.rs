//! The "Filler" and "Recap" labels on a show's episodes. What is marked comes
//! from `kuragari_core::filler`, and `season.rs` hides it.

use std::cell::RefCell;

use kuragari_core::filler::{self, Kind, Marks};

use super::*;

thread_local! {
    /// The marks of a show, with its id.
    static MARKS: RefCell<(String, Marks)> = RefCell::default();
}

/// The page of the show `series` lists its episodes: with what is kept of it.
pub(super) fn open(app: &AppRef, series: &str) {
    MARKS.with_borrow_mut(|known| {
        if known.0 != series {
            *known = (series.into(), filler::kept(&app.store, series));
        }
    });
}

/// Labels episodes of the show `series`, as far as [`open`] or [`look`] know them.
pub(super) fn put(series: &str, episodes: &mut [Episode]) {
    MARKS.with_borrow(|(of, marks)| {
        for e in episodes {
            e.filler = if of == series { marks.label(&e.id).into() } else { SharedString::new() };
        }
    });
}

pub(super) fn is_filler(e: &Episode) -> bool {
    e.filler == Kind::Filler.label()
}

/// The label of the episode `item` on its own page, "" for anything else.
/// One that isn't known yet follows.
pub(super) fn of_page(app: &AppRef, item: &Item) -> SharedString {
    let Some(series) = item.series_id.as_deref().filter(|_| item.kind == ItemKind::Episode) else { return SharedString::new() };
    open(app, series);
    let known: SharedString = MARKS.with_borrow(|(_, marks)| marks.label(&item.id).into());
    let Some(client) = app.jf() else { return known };
    let (series, id) = (series.to_owned(), item.id.clone());
    let app2 = app.clone();
    app.spawn(
        async move {
            let marks = filler::look(&app2, &client, &series, std::slice::from_ref(&id)).await;
            (series, id, marks)
        },
        |w, (series, id, marks)| {
            let st = w.global::<AppState>();
            let mut d = st.get_details();
            if let Some(marks) = marks.filter(|_| d.id == id.as_str()) {
                d.filler = marks.label(&id).into();
                st.set_details(d);
                MARKS.set((series, marks));
            }
        },
    );
    known
}

/// Looks up the marks of `series`, whose episodes `ids` are on the page.
pub(super) fn look(app: &AppRef, client: Client, series: String, ids: Vec<String>) {
    let app2 = app.clone();
    app.spawn(
        async move {
            let marks = filler::look(&app2, &client, &series, &ids).await;
            (series, marks)
        },
        |w, (series, marks)| {
            let Some(marks) = marks else { return };
            // Another show's page is open by now.
            if w.global::<AppState>().get_details().id != series {
                return;
            }
            let now = (series, marks);
            if MARKS.with_borrow(|known| *known != now) {
                MARKS.set(now);
                season::refill(w, false);
            }
        },
    );
}

/// The match of the open show `series` was corrected: its episodes may be others
/// now.
pub(crate) fn match_changed(app: &AppRef, series: &str) {
    let ids: Vec<String> = season::all_episodes().iter().map(|e| e.id.to_string()).collect();
    if let Some(client) = app.jf().filter(|_| !ids.is_empty()) {
        look(app, client, series.to_owned(), ids);
    }
}
