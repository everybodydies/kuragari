//! Reads what Simkl's lists and catalogue leave out of its titles
//! ([`kuragari_core::lists::scores`]), and puts it on the covers.

use kuragari_core::lists::scores::{self, Known};
use trackers::simkl::Client;

use super::*;

/// See [`scores::known`].
pub(crate) fn known(app: &AppRef, id: &str) -> Option<u32> {
    scores::known(&app.store, id)
}

/// See [`scores::page`].
pub(super) fn page(app: &AppRef, id: &str) -> Option<Known> {
    scores::page(&app.store, id)
}

/// Reads the pages that aren't known of the titles with these card ids,
/// in this order, and puts each on its covers as it arrives.
pub(crate) fn want<'a>(app: &AppRef, ids: impl IntoIterator<Item = &'a str>) {
    let Some(client) = crate::tracking::simkl_client() else { return };
    if scores::want(&app.store, ids) {
        read_next(app, client);
    }
}

/// Goes on with what waits, a while after Simkl didn't answer.
fn resume(app: &AppRef, after: Duration) {
    let app2 = app.clone();
    app.after(after, move |_| {
        let client = crate::tracking::simkl_client();
        let more = scores::resume(&app2.store, client.is_some());
        if let Some(client) = client.filter(|_| more) {
            read_next(&app2, client);
        }
    });
}

/// Reads the next few, shows them, and goes on until none waits. False when
/// there was nothing left.
fn read_next(app: &AppRef, client: Client) -> bool {
    let next = scores::next(&app.store);
    if next.is_empty() {
        return false;
    }
    let (app2, client2) = (app.clone(), client.clone());
    app.spawn(async move { scores::ask(&client, next).await }, move |w, pages| {
        let taken = scores::take(&app2.store, pages);
        show(w, &taken.found);
        picks::learned(&app2, taken.found.into_iter().filter_map(|(id, k)| Some((EntryId::parse(&id)?, k))).collect());
        if let Some(wait) = taken.wait {
            resume(&app2, wait);
            // A list sorted by the average gets its order meanwhile.
            refresh(&app2, w, Service::Simkl);
        } else if !read_next(&app2, client2) {
            // A long list asks for its next ones, and gets its order.
            refresh(&app2, w, Service::Simkl);
        }
    });
    true
}

/// Puts new scores on the covers on screen, and in the lists.
fn show(w: &AppWindow, found: &[(String, Known)]) {
    let score_of = |id: &str| found.iter().find(|(f, _)| f == id).map(|(_, s)| u32::from(s.score));
    if let Ok(mut state) = service::SIMKL.state.lock()
        && let Some(l) = state.as_mut()
    {
        for r in &mut l.rows {
            if let Some(s) = score_of(&r.card_id()) {
                r.average = Some(s);
            }
        }
    }
    let st = w.global::<AppState>();
    let mut models = vec![st.get_lists_have(), st.get_lists_missing(), st.get_collection(), st.get_similar(), st.get_browse_items(), st.get_search_own()];
    models.extend(st.get_finds().iter().map(|f| f.items));
    models.extend(discover::row_models(w));
    for m in models {
        crate::app::update_rows(&m, |c| score_of(&c.list_id).is_some(), |c| c.score = bubble("Simkl", score_of(&c.list_id)).into());
    }
}
