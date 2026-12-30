//! A downloaded show's page without the server: tagline, facts, description,
//! trackers, cast and the Rate button, as with it.
//!
//! The series item is kept in the settings (key `downloads.shows`) from the
//! moment one of its episodes is downloaded until the last one is gone, so
//! the page reads the same without a server. Each time the page loads from
//! the server, the copy is brought up to date.

use std::collections::HashMap;
use std::sync::Mutex;

use jellyfin::{Client, Item, ItemKind, UserData};
use kuragari_core::downloads::{SERIES_KEY, missing_series, parse_series, read_series};
use slint::ComponentHandle;

use crate::app::AppRef;
use crate::downloads::{self, Entry};
use crate::ratings::{self, Page};
use crate::{AppState, AppWindow, Details, extras};

/// Saved series by id; `None` until first read.
static SHOWS: Mutex<Option<HashMap<String, Item>>> = Mutex::new(None);
/// Series the server refused this session, so they aren't asked for again.
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The series the page was filled with from here, and the season number its
/// Rate button is about.
static SHOWN: Mutex<Option<(Item, i32)>> = Mutex::new(None);

fn with_shows<T>(app: &AppRef, f: impl FnOnce(&mut HashMap<String, Item>) -> T) -> Option<T> {
    let mut guard = SHOWS.lock().ok()?;
    let shows = guard.get_or_insert_with(|| {
        // Only a copy of what the server has: anything unreadable is dropped
        // and fetched again.
        let raw = app.store.get::<HashMap<String, serde_json::Value>>(SERIES_KEY).unwrap_or_else(|e| {
            log::warn!("saved show details unreadable: {e}");
            None
        });
        parse_series(raw.unwrap_or_default())
    });
    Some(f(shows))
}

fn write(app: &AppRef, shows: &HashMap<String, Item>) {
    if let Err(e) = app.store.set(SERIES_KEY, shows) {
        log::warn!("couldn't save show details: {e}");
    }
}

fn saved(app: &AppRef, id: &str) -> Option<Item> {
    with_shows(app, |s| s.get(id).cloned()).flatten()
}

/// A downloaded show's title in its own language, if that is known.
pub fn original_title(app: &AppRef, id: &str) -> Option<String> {
    with_shows(app, |s| s.get(id).and_then(|i| i.original_title.clone())).flatten()
}

/// Fetches a series and keeps it.
async fn fetch(app: &AppRef, client: &Client, id: &str) -> Result<(), jellyfin::Error> {
    let item = read_series(client, id).await?;
    if item.kind == ItemKind::Series {
        store(app, item);
    }
    Ok(())
}

fn store(app: &AppRef, mut item: Item) {
    // Watched state lives on the downloads themselves.
    item.user_data = None;
    with_shows(app, |shows| {
        if shows.get(&item.id) != Some(&item) {
            shows.insert(item.id.clone(), item);
            write(app, shows);
        }
    });
}

/// The details page got `item`, a series, from the server: the copy kept with
/// its downloads, if it has any, is brought up to date.
pub fn loaded(app: &AppRef, item: &Item) {
    if !crate::downloads::show_gone(&item.id) {
        store(app, item.clone());
    }
}

/// Keeps the series of an episode being downloaded, unless it is already.
pub async fn keep(app: &AppRef, client: &Client, series_id: &str) {
    if saved(app, series_id).is_none()
        && let Err(e) = fetch(app, client, series_id).await
    {
        log::debug!("show details of {series_id}: {e}");
    }
}

/// Fetches the series still missing (downloads made before they were kept)
/// and drops those with no downloads left. Only series of this account's
/// downloads are asked for: another server wouldn't know them.
pub async fn tidy(app: &AppRef) {
    let Some(wanted) = crate::downloads::series_ids(app) else { return };
    let missing = with_shows(app, |shows| {
        let before = shows.len();
        shows.retain(|id, _| wanted.contains_key(id));
        if shows.len() != before {
            write(app, shows);
        }
        missing_series(&wanted, shows)
    });
    let Some(client) = app.jf() else { return };
    for id in missing.unwrap_or_default() {
        if REFUSED.lock().is_ok_and(|r| r.contains(&id)) {
            continue;
        }
        match fetch(app, &client, &id).await {
            Ok(()) => {}
            // Not now: the next pass tries again.
            Err(e) if e.is_transient() || matches!(e, jellyfin::Error::Unauthorized) => return,
            Err(e) => {
                log::info!("show details of {id}: {e}");
                if let Ok(mut r) = REFUSED.lock() {
                    r.push(id);
                }
            }
        }
    }
}

/// Fills the details page of the downloaded show `key` from what is kept
/// here. False when nothing of it is downloaded.
pub fn show(app: &AppRef, w: &AppWindow, key: &str) -> bool {
    let list = downloads::show_entries(key);
    let Some(first) = list.first() else { return false };
    let item = saved(app, key).unwrap_or_else(|| Item {
        id: key.to_string(),
        name: first.item.series_name.clone().unwrap_or_default(),
        kind: ItemKind::Series,
        ..Default::default()
    });
    downloads::start_from_downloads(key, true);
    crate::library::season::only_here(w);
    let st = w.global::<AppState>();
    let (poster, backdrop) = downloads::saved_art(&list);
    if let Some(tint) = poster.as_ref().or(backdrop.as_ref()).and_then(crate::images::tint_of) {
        st.set_details_tint(tint);
    }
    st.set_details_error("".into());
    st.set_details_loading(false);
    st.set_details_saved(true);
    st.set_details_marks(crate::player::mark_rows(&crate::player::show_marks(&app.store, key)));
    st.set_details_skips(crate::player::skips_for_ui(kuragari_core::skips::show_skips(&app.store, key)));
    st.set_details(Details {
        has_poster: poster.is_some(),
        poster: poster.unwrap_or_default(),
        has_backdrop: backdrop.is_some(),
        backdrop: backdrop.unwrap_or_default(),
        ..head(&item, &list)
    });
    let next = downloads::next_of(&list);
    extras::load_saved(app, w, &item, next.map(|e| e.item.clone()), next.map(downloads::badges_of).unwrap_or_default());
    if let Ok(mut s) = SHOWN.lock() {
        *s = Some((item, i32::MIN));
    }
    downloads::decorate_details(w);
    // The title before's, until this one's are known. A show filed by its
    // name has none.
    ratings::clear(w, Page::Details);
    season_changed(app, w);
    true
}

/// The page's title, facts and Play button, by the downloads `list`.
fn head(item: &Item, list: &[Entry]) -> Details {
    let next = downloads::next_of(list).map(|e| Item {
        user_data: Some(UserData { played: e.played, playback_position_ticks: e.position_ticks, ..Default::default() }),
        ..e.item.clone()
    });
    let text = kuragari_core::details::details_text(item, next.as_ref());
    Details {
        id: item.id.as_str().into(),
        kind: "series".into(),
        title: item.name.as_str().into(),
        subtitle: text.subtitle.into(),
        meta: text.meta.into(),
        overview: item.overview.clone().unwrap_or_default().into(),
        progress: text.progress,
        progress_label: text.progress_label.into(),
        safe_progress_label: text.safe_progress_label.into(),
        play_label: text.play_label.into(),
        // Until one of them has finished downloading there is nothing to play.
        can_play: next.is_some(),
        ..Default::default()
    }
}

/// The page is still the one [`show`] filled.
fn shown(w: &AppWindow) -> Option<(Item, i32)> {
    let st = w.global::<AppState>();
    let shown = SHOWN.lock().ok()?.clone()?;
    (st.get_details_saved() && st.get_details().id == shown.0.id.as_str()).then_some(shown)
}

/// Something about the downloads changed: what Play starts, or the season on
/// show (the open one's may be gone).
pub fn downloads_changed(app: &AppRef, w: &AppWindow) {
    let Some((item, _)) = shown(w) else { return };
    let list = downloads::show_entries(&item.id);
    if list.is_empty() {
        return;
    }
    let st = w.global::<AppState>();
    let old = st.get_details();
    let now = Details {
        poster: old.poster.clone(),
        has_poster: old.has_poster,
        backdrop: old.backdrop.clone(),
        has_backdrop: old.has_backdrop,
        ..head(&item, &list)
    };
    if now != old {
        st.set_details(now);
    }
    season_changed(app, w);
}

/// The page may show another season now: AniList rates each on its own.
pub fn season_changed(app: &AppRef, w: &AppWindow) {
    let Some((item, rated)) = shown(w) else { return };
    let Some(open) = downloads::open_show_parts(w).filter(|o| o.season != rated) else { return };
    if let Ok(mut s) = SHOWN.lock() {
        *s = Some((item.clone(), open.season));
    }
    ratings::load(app, w, Page::Details, &item, open.season_id, open.first);
}
