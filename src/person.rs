//! The page of someone in a cast: everything the library has with them,
//! and the titles it lacks, which Seerr can request.
//!
//! The library's half comes from Jellyfin and shows first. Seerr's half
//! follows on its own: it knows people by TMDB id, which Jellyfin usually
//! has; if not, the title the page was opened from tells (its cast is
//! looked up by name). Each half has a generation counter that drops
//! answers for a page the user already left; apart, so that reloading one
//! doesn't lose the other's answer.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use jellyfin::{Client, ImageType, Item};
use kuragari_core::again::{Passes, note, noting, said};
use kuragari_core::away::or_remembered;
pub use kuragari_core::people::Via;
use kuragari_core::people::{MISSING_MAX, find_credits, items_by_id, library_cards, life, missing_cards};
use seerr::{Credit, MediaType};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use crate::again::{self, Part};
use crate::app::{AppRef, Route, model, update_rows};
use crate::late::{self, About};
use crate::library::{CardData, ToCard, load_card_images};
use crate::{AppState, AppWindow, Card, CastMember, PersonInfo};

const PORTRAIT_W: u32 = 480;
/// Bumped by every load of the library's half, so late answers are dropped.
static GEN: AtomicU64 = AtomicU64::new(0);
/// The same for Seerr's half.
static SEERR_GEN: AtomicU64 = AtomicU64::new(0);
static OPEN: Mutex<Option<Open>> = Mutex::new(None);


/// The person the page is about, and what has loaded.
#[derive(Clone)]
struct Open {
    id: String,
    name: String,
    via: Option<Via>,
    tmdb: Option<u64>,
    /// `None` until the library has answered.
    library: Option<Vec<Item>>,
    /// More titles from the library, which only Seerr knew this person is in.
    extra: Vec<Item>,
    /// Seerr's list, one entry per title; empty until it has answered.
    credits: Vec<Credit>,
}

impl Open {
    /// Every title the library has with them, once it has answered.
    fn owned(&self) -> Option<Vec<Item>> {
        let mut all = self.library.clone()?;
        let more: Vec<Item> = self.extra.iter().filter(|e| all.iter().all(|i| i.id != e.id)).cloned().collect();
        all.extend(more);
        Some(all)
    }
}

fn open() -> Option<Open> {
    OPEN.lock().ok()?.clone()
}

fn with_open(f: impl FnOnce(&mut Open)) {
    if let Ok(mut o) = OPEN.lock()
        && let Some(o) = o.as_mut()
    {
        f(o);
    }
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_open_person(move |member| {
            if let Some(w) = app.ui.upgrade() {
                open_person(&app, &w, member);
            }
        });
    }
    {
        let app = app.clone();
        st.on_person_retry(move || {
            let (Some(w), Some(o)) = (app.ui.upgrade(), open()) else { return };
            load(&app, &w, o.id, o.name, o.via);
        });
    }
    {
        let app = app.clone();
        st.on_person_missing_retry(move || {
            if let Some(w) = app.ui.upgrade() {
                load_credits(&app, &w);
            }
        });
    }
}

fn open_person(app: &AppRef, w: &AppWindow, member: CastMember) {
    if member.id.is_empty() || app.jf().is_none() {
        return;
    }
    let st = w.global::<AppState>();
    let via = crate::extras::open_tmdb();
    let (id, name) = (member.id.to_string(), member.name.to_string());
    app.push(w, Route::Person { id: id.clone(), name: name.clone(), via });
    st.set_person_opened(st.get_person_opened().wrapping_add(1));
    load(app, w, id, name, via);
    // The face that was clicked is already here.
    let mut p = st.get_person();
    if !p.has_image && member.has_image {
        p.image = member.image;
        p.has_image = true;
        st.set_person(p);
    }
}

/// Loads a person's page, or reloads it in place when it is the open one
/// (also on Back: a title may have been watched since).
pub fn load(app: &AppRef, w: &AppWindow, id: String, name: String, via: Option<Via>) {
    let Some(client) = app.jf() else { return };
    let by_itself = again::begin(app, Part::Person);
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let st = w.global::<AppState>();
    let holds = open().is_some_and(|o| o.id == id && o.library.is_some());
    if holds {
        // Opened from another title: that one may know them on Seerr.
        with_open(|o| o.via = via.or(o.via));
    } else if !(by_itself && open().is_some_and(|o| o.id == id)) {
        SEERR_GEN.fetch_add(1, Ordering::SeqCst);
        st.set_person_library(model(Vec::new()));
        st.set_person_missing(model(Vec::new()));
        st.set_person(PersonInfo {
            id: id.as_str().into(),
            name: name.as_str().into(),
            initials: crate::extras::initials(&name).into(),
            ..Default::default()
        });
        st.set_person_error(SharedString::new());
        st.set_person_missing_note(SharedString::new());
        st.set_person_missing_loading(false);
        st.set_person_loading(true);
        if let Ok(mut o) = OPEN.lock() {
            *o = Some(Open { id: id.clone(), name: name.clone(), via, tmdb: None, library: None, extra: Vec::new(), credits: Vec::new() });
        }
    }
    let asked: Vec<String> = open().map(|o| o.extra.into_iter().map(|i| i.id).collect()).unwrap_or_default();
    let away = st.get_offline();
    let app2 = app.clone();
    let id2 = id.clone();
    app.spawn(
        noting(async move {
            let person = |c: Client| {
                let id = id.clone();
                async move { c.item(&id).await }
            };
            let titles = |c: Client| {
                let id = id.clone();
                async move { c.titles_with_person(&id).await }
            };
            // Those have a watched state to bring up to date too.
            let (person, titles, extra) =
                tokio::join!(or_remembered(&client, away, person), or_remembered(&client, away, titles), items_by_id(&client, &asked));
            let (titles, remembered) = titles;
            (client, person.0.inspect_err(note), titles.inspect_err(note), extra, asked, remembered)
        }),
        move |w, ((client, person, titles, extra, asked, remembered), missed)| {
            if GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            let st = w.global::<AppState>();
            let missed = if remembered { missed.or(jellyfin::Error::NotRemembered.again()) } else { missed };
            again::settle(&app2, Part::Person, missed, move |app, w| {
                if GEN.load(Ordering::SeqCst) == generation {
                    load(app, w, id2.clone(), name.clone(), via);
                }
            });
            st.set_person_loading(false);
            if remembered || titles.as_ref().is_err_and(|e| e.is_away()) {
                late::page_gone(w);
            }
            late::heard(About::Page);
            let titles = match titles {
                Ok(t) => t,
                // Offline: the page that is there stays, quietly.
                Err(e) if e.is_away() && holds => {
                    crate::library::go_offline(w);
                    return;
                }
                Err(e) if holds && by_itself && missed.is_some() => {
                    log::info!("titles with a person, again: {e}");
                    return;
                }
                Err(e) if holds || matches!(e, jellyfin::Error::Unauthorized) => {
                    crate::library::report(&app2, w, "Couldn't reload this page", &e);
                    return;
                }
                Err(e) => {
                    log::warn!("titles with a person: {e}");
                    crate::library::went_offline(w, &e);
                    let message = crate::library::library_error_text(&e, &st.get_server_name(), crate::library::THIS_DEVICE);
                    st.set_person_error(said(&message, missed).into());
                    return;
                }
            };
            st.set_person_error(SharedString::new());
            if remembered {
                crate::library::go_offline(w);
            } else {
                crate::library::leave_offline(&app2, w);
            }
            let tmdb = match person {
                Ok(p) => {
                    show_person(&app2, w, &client, &p);
                    crate::extras::tmdb_of(&p)
                }
                // The titles are what the page is for.
                Err(e) => {
                    log::info!("details of a person: {e}");
                    None
                }
            };
            with_open(|o| {
                o.tmdb = tmdb.or(o.tmdb);
                o.library = Some(titles);
                if let Some(fresh) = extra {
                    refresh_extra(&mut o.extra, &asked, fresh);
                }
            });
            render(&app2, w);
            load_credits(&app2, w);
        },
    );
}

/// Empties the page (signed out, or the session expired).
pub fn clear(w: &AppWindow) {
    GEN.fetch_add(1, Ordering::SeqCst);
    SEERR_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut o) = OPEN.lock() {
        *o = None;
    }
    let st = w.global::<AppState>();
    st.set_person(PersonInfo::default());
    st.set_person_library(model(Vec::new()));
    st.set_person_missing(model(Vec::new()));
    st.set_person_loading(false);
    st.set_person_missing_loading(false);
}

/// A title was marked watched or unwatched: kept for the next time the
/// cards are built.
pub fn set_played(id: &str, played: bool) {
    with_open(|o| {
        for i in o.library.iter_mut().flatten().chain(&mut o.extra).filter(|i| i.id == id) {
            let data = i.user_data.get_or_insert_default();
            data.played = played;
        }
    });
}

/// The same for a title added to the favourites or taken out.
pub fn set_favourite(id: &str, on: bool) {
    with_open(|o| {
        for i in o.library.iter_mut().flatten().chain(&mut o.extra).filter(|i| i.id == id) {
            i.user_data.get_or_insert_default().is_favorite = on;
        }
    });
}

fn show_person(app: &AppRef, w: &AppWindow, client: &Client, item: &Item) {
    let st = w.global::<AppState>();
    let mut p = st.get_person();
    p.meta = life(item, kuragari_core::dates::today()).into();
    p.overview = item.overview.as_deref().unwrap_or_default().trim().into();
    st.set_person(p);
    let Some(tag) = item.image_tag(ImageType::Primary) else { return };
    let url = client.image_url(&item.id, ImageType::Primary, Some(PORTRAIT_W), Some(tag));
    let (ui, id) = (app.ui.clone(), item.id.clone());
    app.images.load(url, move |img| {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        let mut p = st.get_person();
        if p.id == id.as_str() {
            p.image = img;
            p.has_image = true;
            st.set_person(p);
        }
    });
}

// ----- Seerr -----------------------------------------------------------------

/// Whether the page offers titles the library lacks.
fn offers_missing() -> bool {
    crate::prefs::get().seerr_in_library && crate::requests::seerr_client().is_some()
}

/// Seerr connected or not, or its switch in Settings changed: the page
/// (under Settings) follows.
pub fn follow_settings(app: &AppRef, w: &AppWindow) {
    if open().is_none_or(|o| o.library.is_none()) {
        return;
    }
    render(app, w);
    load_credits(app, w);
}

fn load_credits(app: &AppRef, w: &AppWindow) {
    let generation = SEERR_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let by_itself = again::begin(app, Part::Credits);
    let st = w.global::<AppState>();
    if !by_itself {
        st.set_person_missing_note(SharedString::new());
        st.set_person_missing_failed(false);
    }
    let (Some(o), Some(seerr), Some(jf)) = (open(), crate::requests::seerr_client(), app.jf()) else {
        st.set_person_missing_loading(false);
        return;
    };
    let Some(library) = o.library else {
        st.set_person_missing_loading(false);
        return;
    };
    // Without titles to request, Seerr still tells the parts, and titles of
    // the library that Jellyfin doesn't credit them on.
    st.set_person_missing_loading(!by_itself && offers_missing() && st.get_person_missing().row_count() == 0);
    let (app2, name) = (app.clone(), o.name.clone());
    app.spawn(
        noting(async move { find_credits(&seerr, &jf, &o.name, o.tmdb, o.via, &library).await }),
        move |w, (result, missed)| {
            if SEERR_GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            again::settle(&app2, Part::Credits, missed, move |app, w| {
                if SEERR_GEN.load(Ordering::SeqCst) == generation {
                    load_credits(app, w);
                }
            });
            let st = w.global::<AppState>();
            if result.is_ok() {
                st.set_person_missing_failed(false);
                st.set_person_missing_note(SharedString::new());
            }
            st.set_person_missing_loading(false);
            match result {
                Ok(Some(found)) => {
                    with_open(|o| {
                        o.tmdb = Some(found.tmdb);
                        o.credits = found.credits;
                        if let Some(owned) = found.owned {
                            o.extra = owned;
                        }
                    });
                    render(&app2, w);
                }
                // Nothing the page promised is missing.
                _ if !offers_missing() => {}
                Ok(None) => st.set_person_missing_note(
                    format!("Seerr has no match for {name}, so titles to request can't be shown.").into(),
                ),
                Err(e) => {
                    log::warn!("seerr credits of a person: {e}");
                    st.set_person_missing_failed(true);
                    st.set_person_missing_note(said("Couldn't get titles to request from Seerr.", missed).into());
                }
            }
        },
    );
}

/// Puts the `fresh` answer for the `asked` titles in place; those the server
/// no longer gives go, and titles Seerr has added since stay.
fn refresh_extra(extra: &mut Vec<Item>, asked: &[String], fresh: Vec<Item>) {
    extra.retain(|e| !asked.contains(&e.id) || fresh.iter().any(|f| f.id == e.id));
    for f in fresh {
        if let Some(e) = extra.iter_mut().find(|e| e.id == f.id) {
            *e = f;
        }
    }
}

// ----- Cards -----------------------------------------------------------------

fn render(app: &AppRef, w: &AppWindow) {
    let (Some(o), Some(client)) = (open(), app.jf()) else { return };
    let Some(library) = o.owned() else { return };
    let st = w.global::<AppState>();
    let data = library_cards(&client, &library, &o.credits);
    if let Some(new) = update_cards(&st.get_person_library(), data.iter().map(CardData::to_card).collect()) {
        st.set_person_library(new);
    }
    load_images(app, data, |w| vec![w.global::<AppState>().get_person_library()], w);

    let missing = if offers_missing() { missing_cards(&library, &o.credits, crate::discover::standing) } else { Vec::new() };
    let cards = missing
        .iter()
        .map(|(c, status)| {
            let mut card = c.to_card();
            card.status = (*status).into();
            card
        })
        .collect();
    if let Some(new) = update_cards(&st.get_person_missing(), cards) {
        st.set_person_missing(new);
    }
    st.set_person_missing_capped(missing.len() == MISSING_MAX);
    load_images(app, missing.into_iter().map(|(c, _)| c).collect(), |w| vec![w.global::<AppState>().get_person_missing()], w);
}

/// Loads the posters that aren't on their cards yet.
fn load_images(app: &AppRef, mut data: Vec<CardData>, models: fn(&AppWindow) -> Vec<ModelRc<Card>>, w: &AppWindow) {
    let done: HashSet<String> =
        models(w).iter().flat_map(|m| m.iter().filter(|c| c.has_image).map(|c| c.id.to_string()).collect::<Vec<_>>()).collect();
    data.retain(|c| !done.contains(&c.id));
    load_card_images(app, &data, models);
}

/// Brings `current` up to date. Cards already on screen keep their poster
/// and place; the same titles are written in place, otherwise the model to
/// set is returned, in which only new cards arrive in the wave.
fn update_cards(current: &ModelRc<Card>, mut cards: Vec<Card>) -> Option<ModelRc<Card>> {
    let old: HashMap<SharedString, Card> = current.iter().map(|c| (c.id.clone(), c)).collect();
    for c in &mut cards {
        if let Some(o) = old.get(&c.id) {
            c.kept = true;
            if o.has_image {
                c.image = o.image.clone();
                c.has_image = true;
            }
        }
    }
    crate::app::sync_model(current, cards, |c| c.id.clone())
}

// ----- Requests ----------------------------------------------------------------

/// The Request button on one of the page's cards.
pub fn request_card(app: &AppRef, w: &AppWindow, id: &str) {
    let Some((media_type, tmdb)) = crate::discover::parse_id(id) else { return };
    let cards = w.global::<AppState>().get_person_missing();
    if let Some(card) = cards.iter().find(|c| c.id == id && c.status == "missing") {
        crate::requests::open_request(app, tmdb, media_type, card.title.to_string(), crate::requests::year_of(&card.subtitle), card.has_image.then(|| card.image.clone()));
    }
}

/// Mirrors a request's progress onto the matching card.
pub fn set_request_state(w: &AppWindow, tmdb_id: i32, media_type: &str, status: &str) {
    let id = format!("{media_type}:{tmdb_id}");
    update_rows(&w.global::<AppState>().get_person_missing(), |c| c.id == id.as_str(), |c| c.status = status.into());
    // Kept for the next time the cards are built.
    with_open(|o| {
        for c in &mut o.credits {
            let media = if c.title.media_type == MediaType::Movie { "movie" } else { "tv" };
            if media == media_type && u64::try_from(tmdb_id) == Ok(c.title.tmdb_id) {
                c.title.requested = status == "requested";
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_only_seerr_knew_stay_through_a_reload() {
        let i = |id: &str| Item { id: id.into(), ..Default::default() };
        let mut o = Open {
            id: "p".into(),
            name: "P".into(),
            via: None,
            tmdb: None,
            library: None,
            extra: vec![i("b"), i("c")],
            credits: Vec::new(),
        };
        assert!(o.owned().is_none());
        // The library lists "b" itself by now.
        o.library = Some(vec![i("a"), i("b")]);
        let ids: Vec<_> = o.owned().unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn a_reload_keeps_what_seerr_added_meanwhile() {
        let i = |id: &str, name: &str| Item { id: id.into(), name: name.into(), ..Default::default() };
        let mut extra = vec![i("a", "old"), i("gone", ""), i("new", "")];
        refresh_extra(&mut extra, &["a".into(), "gone".into()], vec![i("a", "fresh")]);
        let got: Vec<_> = extra.iter().map(|e| (e.id.as_str(), e.name.as_str())).collect();
        assert_eq!(got, [("a", "fresh"), ("new", "")]);
    }

    #[test]
    fn cards_on_screen_stay() {
        let card = |id: &str, sub: &str| Card { id: id.into(), subtitle: sub.into(), ..Default::default() };
        let current = model(vec![Card { has_image: true, ..card("a", "2020") }]);
        assert!(update_cards(&current, vec![card("a", "2020 · Elena")]).is_none());
        let a = current.row_data(0).unwrap();
        assert!(a.has_image && a.subtitle == "2020 · Elena");
        let new = update_cards(&current, vec![card("b", ""), card("a", "")]).unwrap();
        let got: Vec<_> = new.iter().map(|c| (c.id.to_string(), c.kept, c.has_image)).collect();
        assert_eq!(got, [("b".to_string(), false, false), ("a".to_string(), true, true)]);
    }
}
