//! Home's Seerr rows: Trending, Popular and Coming Soon, with a Request
//! button on every title the library lacks.
//!
//! The rows live in `AppState.discover-rows`, apart from Jellyfin's
//! `home-rows`, so they load on their own and never hold up Home. They load
//! when Home does (at most every [`TTL`] unless forced) and clear when Seerr
//! disconnects or Settings turns all three off (crate::home_rows). Which
//! titles go in them is `kuragari_core::discover`'s work.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kuragari_core::again::noting;
use kuragari_core::discover::{TTL, fetch, rows};
pub(crate) use kuragari_core::requests::parse_id;
use seerr::{MediaStatus, MediaType, SearchResult};
use slint::{ComponentHandle, Model, ModelRc};

use crate::again::{self, Part};
use crate::app::{AppRef, model, update_rows};
use crate::late::{self, About};
use crate::library::ToCard;
use crate::{AppState, AppWindow, Card, HomeRow};

/// Bumped by every load and clear, so late answers are dropped.
static GEN: AtomicU64 = AtomicU64::new(0);
/// When the rows on screen were fetched.
static LOADED: Mutex<Option<Instant>> = Mutex::new(None);

/// Loads the rows if Seerr is connected and any of them is on in Settings, or
/// clears them if not. Without `force`, rows fetched in the last [`TTL`] stay.
pub fn load(app: &AppRef, w: &AppWindow, force: bool) {
    let st = w.global::<AppState>();
    let client = match crate::requests::seerr_client() {
        Some(c) if st.get_seerr_enabled() && crate::home_rows::shows_any_seerr(&crate::prefs::get().home_rows) => c,
        _ => return clear(w),
    };
    let fresh = LOADED.lock().ok().and_then(|l| *l).is_some_and(|t| t.elapsed() < TTL);
    if fresh && !force && st.get_discover_rows().row_count() > 0 {
        return;
    }
    let by_itself = again::begin(app, Part::HomeSeerr);
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let jf = app.jf();
    let app2 = app.clone();
    if !by_itself {
        st.set_discover_loading(true);
    }
    app.spawn(
        noting(async move { fetch(&client, jf.as_ref()).await }),
        move |w, (found, missed)| {
            if GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            again::settle(&app2, Part::HomeSeerr, missed, |app, w| load(app, w, true));
            w.global::<AppState>().set_discover_loading(false);
            // Everything failed (Seerr down, say): keep what is on screen.
            let Some(found) = found else {
                let st = w.global::<AppState>();
                if st.get_discover_rows().row_count() == 0 {
                    late::fails(w, About::HomeSeerr, |w| w.global::<AppState>().set_discover_missing(true));
                }
                late::heard(About::HomeSeerr);
                return;
            };
            let today = kuragari_core::dates::today();
            let rows = crate::requests::with_held(|held| rows(found, today, held));
            let st = w.global::<AppState>();
            late::answered(About::HomeSeerr);
            st.set_discover_missing(false);
            // New rows settle in under the library's; fresh ones for rows
            // already on screen swap in place.
            st.set_home_enter(st.get_discover_rows().row_count() == 0);
            st.set_discover_rows(model(
                rows.iter()
                    .map(|row| HomeRow {
                        key: row.key.into(),
                        title: row.title.into(),
                        cards: model(row.cards.iter().map(|p| Card { status: p.status.into(), ..p.card.to_card() }).collect()),
                        ..Default::default()
                    })
                    .collect(),
            ));
            crate::prefs::arrange_home(w);
            if let Ok(mut l) = LOADED.lock() {
                *l = Some(Instant::now());
            }
            for p in rows.iter().flat_map(|r| &r.cards) {
                if let Some(url) = &p.card.image_url {
                    load_image(&app2, generation, p.card.id.clone(), url.clone());
                }
            }
        },
    );
}

/// Takes the rows off Home and drops any load in flight.
pub fn clear(w: &AppWindow) {
    again::done(Part::HomeSeerr);
    late::over(About::HomeSeerr);
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut l) = LOADED.lock() {
        *l = None;
    }
    let st = w.global::<AppState>();
    st.set_discover_loading(false);
    st.set_discover_missing(false);
    if st.get_discover_rows().row_count() > 0 {
        st.set_discover_rows(model(Vec::new()));
        crate::prefs::arrange_home(w);
    }
}

/// The Request button on a discover card.
pub fn request_card(app: &AppRef, w: &AppWindow, id: &str) {
    let (Some((media_type, tmdb)), Some(card)) = (parse_id(id), find_card(w, id)) else { return };
    if card.status == "missing" {
        crate::requests::open_request(app, tmdb, media_type, card.title.to_string(), crate::requests::year_of(&card.subtitle), card.has_image.then(|| card.image.clone()));
    }
}

/// Mirrors a request's progress onto the matching discover card: `status` is
/// `"missing"`, `"requesting"` or `"requested"`.
pub fn set_request_state(w: &AppWindow, tmdb_id: i32, media_type: &str, status: &str) {
    let id = format!("{media_type}:{tmdb_id}");
    for row in w.global::<AppState>().get_discover_rows().iter() {
        update_rows(&row.cards, |c| c.kind == "request" && c.id == id.as_str(), |c| c.status = status.into());
    }
}

/// The title of a discover card, for request toasts.
pub fn title_of(w: &AppWindow, tmdb_id: i32, media_type: &str) -> Option<String> {
    find_card(w, &format!("{media_type}:{tmdb_id}")).map(|c| c.title.to_string())
}

// ----- Internals -----------------------------------------------------------

/// As [`standing`], from what Seerr's details of a title say: whether it is
/// already asked for, or on its way.
pub(crate) fn asked_for(status: MediaStatus, requested: bool, tmdb_id: u64, media_type: MediaType) -> bool {
    crate::requests::with_held(|held| kuragari_core::requests::asked_for(status, requested, tmdb_id, media_type, held))
}

/// Where a title the library lacks stands, as its card's status.
pub(crate) fn standing(r: &SearchResult) -> &'static str {
    crate::requests::with_held(|held| kuragari_core::requests::standing(r, held))
}

fn find_card(w: &AppWindow, id: &str) -> Option<Card> {
    w.global::<AppState>()
        .get_discover_rows()
        .iter()
        .find_map(|row| row.cards.iter().find(|c| c.id == id))
}

fn rows_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    w.global::<AppState>().get_discover_rows().iter().map(|r| r.cards).collect()
}

fn load_image(app: &AppRef, generation: u64, id: String, url: String) {
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        if GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let Some(w) = ui.upgrade() else { return };
        for m in rows_models(&w) {
            update_rows(
                &m,
                |c| c.id == id.as_str(),
                |c| {
                    c.image = img.clone();
                    c.has_image = true;
                },
            );
        }
    });
}
