//! The page of a downloaded show or movie without the server: tagline, facts,
//! description, trackers, cast and the Rate button, as with it.
//!
//! A movie's details are saved with its download. A show's series item is
//! kept in the settings (key `downloads.shows`) from the moment one of its
//! episodes is downloaded until the last one is gone, so the page reads the
//! same without a server. Each time the page loads from the server, and once a
//! day, the copy is brought up to date: what is watched without the server is
//! matched by it too.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use jellyfin::{Client, Item, ItemKind, UserData};
use kuragari_core::downloads::{KeptSeries, Refused, SERIES_KEY, ask_for_series, parse_series, read_series, series_checked, series_to_ask};
use slint::ComponentHandle;

use crate::app::AppRef;
use crate::downloads::{self, Entry};
use crate::ratings::{self, Page};
use crate::{AppState, AppWindow, Details, extras};

/// Saved series by id; `None` until first read.
static SHOWS: Mutex<Option<HashMap<String, Item>>> = Mutex::new(None);
static REFUSED: LazyLock<Refused> = LazyLock::new(Refused::default);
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

/// The series `id`, if it is kept here.
pub fn kept(app: &AppRef, id: &str) -> Option<KeptSeries> {
    Some(KeptSeries::new(&app.store, saved(app, id)?))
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
    let id = item.id.clone();
    with_shows(app, |shows| {
        if shows.get(&item.id) != Some(&item) {
            shows.insert(item.id.clone(), item);
            write(app, shows);
        }
    });
    series_checked(&app.store, &id, store::unix_now());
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
/// or not checked for a day, and drops those with no downloads left. Only series of this account's
/// downloads are asked for: another server wouldn't know them.
pub async fn tidy(app: &AppRef) {
    let Some(wanted) = crate::downloads::series_ids(app) else { return };
    let due = with_shows(app, |shows| {
        let before = shows.len();
        shows.retain(|id, _| wanted.contains_key(id));
        if shows.len() != before {
            write(app, shows);
        }
        series_to_ask(&app.store, &wanted, shows, store::unix_now())
    });
    let Some(client) = app.jf() else { return };
    ask_for_series(&client, due.unwrap_or_default(), &REFUSED, |item| store(app, item)).await;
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
    fill_head(app, w, &list, head(&item, &list));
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

/// Fills the details page of a downloaded movie with what is saved with it.
pub fn show_film(app: &AppRef, w: &AppWindow, film: &Entry) {
    let item = film.item_now();
    downloads::start_from_downloads(&item.id, true);
    crate::library::season::only_here(w);
    fill_head(app, w, std::slice::from_ref(film), film_head(film));
    extras::load_saved(app, w, &item, None, downloads::badges_of(film));
    if let Ok(mut s) = SHOWN.lock() {
        *s = None;
    }
    downloads::decorate_details(w);
    w.global::<AppState>().set_download_show_play_id(film.id.as_str().into());
    ratings::clear(w, Page::Details);
    ratings::load(app, w, Page::Details, &item, None, None);
}

/// Puts `head` on the page with the artwork saved with the downloads `list`,
/// and marks the page as made of them.
fn fill_head(app: &AppRef, w: &AppWindow, list: &[Entry], head: Details) {
    let st = w.global::<AppState>();
    let (poster, backdrop) = downloads::saved_art(list);
    if let Some(tint) = poster.as_ref().or(backdrop.as_ref()).and_then(crate::images::tint_of) {
        st.set_details_tint(tint);
    }
    st.set_details_error("".into());
    st.set_details_loading(false);
    st.set_details_saved(true);
    st.set_details_marks(crate::player::mark_rows(&crate::player::show_marks(&app.store, &head.id)));
    st.set_details_skips(crate::player::skips_for_ui(kuragari_core::skips::show_skips(&app.store, &head.id)));
    let (wash, wash_edge) = backdrop.as_ref().map(crate::images::wash).unwrap_or_default();
    st.set_details(Details {
        wash,
        wash_edge,
        has_poster: poster.is_some(),
        poster: poster.unwrap_or_default(),
        has_backdrop: backdrop.is_some(),
        backdrop: backdrop.unwrap_or_default(),
        ..head
    });
}

/// A movie's title, facts and buttons, by its download.
fn film_head(film: &Entry) -> Details {
    let item = film.item_now();
    let text = kuragari_core::details::details_text(&item, None);
    let genres = kuragari_core::details::genres_text(&item);
    let done = film.state == downloads::State::Done;
    Details {
        id: item.id.as_str().into(),
        kind: kuragari_core::cards::kind_str(item.kind).into(),
        title: item.name.as_str().into(),
        subtitle: text.subtitle.into(),
        meta: text.meta.strip_suffix(genres.as_str()).map_or(text.meta.as_str(), |m| m.trim_end_matches(" · ")).into(),
        genres: genres.into(),
        overview: item.overview.clone().unwrap_or_default().into(),
        played: item.played(),
        favourite: crate::favourites::shown(&item.id, kuragari_core::cards::is_favourite(&item)),
        progress: text.progress,
        progress_label: text.progress_label.into(),
        safe_progress_label: text.safe_progress_label.into(),
        play_label: text.play_label.into(),
        can_play: done && text.can_play,
        can_restart: done && text.can_restart,
        can_download: true,
        ..Default::default()
    }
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

/// Brings the page of a movie up to date with its download: it was watched or
/// marked here, or is gone. A page that the server filled follows it too while
/// the server is away: they agreed when it loaded.
pub fn film_changed(w: &AppWindow) {
    let st = w.global::<AppState>();
    let old = st.get_details();
    let saved = st.get_details_saved();
    if old.kind != "movie" || !(saved || st.get_offline()) {
        return;
    }
    let Some(film) = downloads::film_of(&old.id) else {
        if saved {
            downloads::leave_empty_page(w, old.id.to_string());
        }
        return;
    };
    if !saved && (film.state != downloads::State::Done || downloads::is_foreign(&film)) {
        return;
    }
    let head = film_head(&film);
    let now = Details {
        played: head.played,
        progress: head.progress,
        progress_label: head.progress_label,
        safe_progress_label: head.safe_progress_label,
        play_label: head.play_label,
        can_play: head.can_play,
        can_restart: head.can_restart,
        ..old.clone()
    };
    if now != old {
        extras::left_at(w, &old.id, &film.item_now());
        st.set_details(now);
    }
}

/// Something about the downloads changed: what Play starts, or the season on
/// show (the open one's may be gone).
pub fn downloads_changed(app: &AppRef, w: &AppWindow) {
    film_changed(w);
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
        wash: old.wash.clone(),
        wash_edge: old.wash_edge.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::State;

    #[test]
    fn a_movies_page_offers_what_its_download_can_do() {
        let mut film = Entry {
            id: "film".into(),
            state: State::Done,
            position_ticks: 6_000_000_000,
            item: Item {
                id: "film".into(),
                name: "Slack Tide".into(),
                kind: ItemKind::Movie,
                production_year: Some(2024),
                genres: vec!["Drama".into()],
                run_time_ticks: Some(12_000_000_000),
                ..Default::default()
            },
            ..Default::default()
        };
        let d = film_head(&film);
        assert_eq!((d.id.as_str(), d.kind.as_str(), d.title.as_str(), d.genres.as_str()), ("film", "movie", "Slack Tide", "Drama"));
        assert_eq!(d.meta, "2024 · 20 min");
        // The place it was left at here, not the server's.
        assert_eq!((d.progress, d.played, d.can_play, d.can_restart), (0.5, false, true, true));

        (film.played, film.position_ticks) = (true, 0);
        let d = film_head(&film);
        assert_eq!((d.progress, d.played, d.can_play, d.can_restart), (0.0, true, true, false));

        film.state = State::Downloading;
        assert!(!film_head(&film).can_play);
    }
}
