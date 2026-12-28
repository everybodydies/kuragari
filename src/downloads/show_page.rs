//! The Downloaded side of a series' page: what of the series on the details
//! page is downloaded, and which of the page's two sides shows.

use std::cell::Cell;

use super::*;

thread_local! {
    /// The shows whose page was last on its Downloaded side (UI thread).
    static ON_DOWNLOADS: RefCell<HashSet<String>> = RefCell::default();
    /// When an emptied page last went back. It is still up while it fades
    /// out, and must not go back twice.
    static WENT_BACK: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The page of the show `key` opens on its downloads (`true`), or on all
/// episodes.
pub fn remember_side(key: &str, downloads: bool) {
    ON_DOWNLOADS.with_borrow_mut(|shows| {
        if downloads {
            shows.insert(key.to_string());
        } else {
            shows.remove(key);
        }
    });
}

pub fn is_on_downloads(key: &str) -> bool {
    ON_DOWNLOADS.with_borrow(|shows| shows.contains(key))
}

/// Opens the page of a downloaded show on its downloads.
pub(super) fn open_show(app: &AppRef, w: &AppWindow, key: String) {
    let st = w.global::<AppState>();
    if matches!(app.route(), Route::Details { id } if id == key) && st.get_details().id == key.as_str() && !st.get_details_loading() {
        return show_side(app, w, true);
    }
    remember_side(&key, true);
    crate::library::open_downloaded(app, w, key);
}

/// Turns the open series' page to its downloads, or to all episodes.
pub(super) fn show_side(app: &AppRef, w: &AppWindow, downloads: bool) {
    let st = w.global::<AppState>();
    if st.get_details_local() == downloads {
        return;
    }
    select(w, false);
    remember_side(&st.get_details().id, downloads);
    st.set_details_local(downloads);
    if downloads {
        fill_show(w);
        crate::library::select_season_by_id(app, w, picked_season_id().as_deref());
    } else {
        all_episodes_season(app, w);
    }
}

/// Rate and Fix match are about the season picked among all episodes.
pub(super) fn all_episodes_season(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let season = st.get_seasons().row_data(st.get_selected_season().max(0) as usize);
    crate::library::select_season_by_id(app, w, season.as_ref().map(|s| s.id.as_str()));
}

/// Another season on the Downloaded side. All episodes follow it, so both
/// sides, the rating and the match are about the same season.
pub(super) fn select_show_season(app: &AppRef, w: &AppWindow, index: i32) {
    if let Ok(mut open) = OPEN_SHOW.lock()
        && let Some((_, season)) = open.as_mut()
    {
        *season = index;
    }
    fill_show(w);
    // What was picked in the season before went with it.
    show_selection(w);
    crate::library::select_season_by_id(app, w, picked_season_id().as_deref());
    crate::download_info::season_changed(app, w);
}

/// A season was picked among all episodes, by its id on the server: the
/// Downloaded side follows if some of it is there.
pub fn season_picked(w: &AppWindow, season_id: &str) {
    let Some((key, now)) = OPEN_SHOW.lock().ok().and_then(|o| o.clone()) else { return };
    let list = show_entries(&key);
    let Some(season) = list.iter().find(|e| e.item.season_id.as_deref() == Some(season_id)).map(|e| season_of(&e.item)) else { return };
    let Some(index) = seasons_of(&list).iter().position(|s| *s == season).map(|i| i as i32).filter(|i| *i != now) else { return };
    if let Ok(mut open) = OPEN_SHOW.lock() {
        *open = Some((key, index));
    }
    fill_show(w);
    show_selection(w);
}

/// The season picked on the Downloaded side, by its id on the server.
fn picked_season_id() -> Option<String> {
    open_show_parts()?.season_id
}

/// The season the open page starts at, when it is on its Downloaded side.
pub fn season_to_open(w: &AppWindow) -> Option<String> {
    let st = w.global::<AppState>();
    (st.get_details_local() && !st.get_download_show().is_empty()).then(picked_season_id).flatten()
}

/// The downloads of the series on the details page, or of none.
pub(super) fn follow_details(w: &AppWindow) {
    let st = w.global::<AppState>();
    let d = st.get_details();
    let key = (d.kind == "series" && !d.id.is_empty()).then(|| d.id.to_string());
    let changed = OPEN_SHOW.lock().ok().is_none_or(|o| o.as_ref().map(|(k, _)| k) != key.as_ref());
    if changed {
        // What was being picked for deleting is on the page before. A page
        // may also change behind the Downloads screen.
        if picking_episodes() {
            select(w, false);
        }
        if let Ok(mut open) = OPEN_SHOW.lock() {
            *open = key.clone().map(|k| (k, -1));
        }
        st.set_download_show_episodes(model(Vec::new()));
        st.set_download_show("".into());
    }
    let Some(key) = key else {
        st.set_details_local(false);
        return;
    };
    // Without the server there is no other side.
    st.set_details_local(is_on_downloads(&key) || st.get_details_saved());
    fill_show(w);
    if changed {
        fill_rules(w);
    }
}

/// The show `id` is about, when some of it is downloaded: by the series' own
/// id, or by one of its episodes'.
pub fn show_of(id: &str) -> Option<String> {
    let list = visible_entries();
    list.iter()
        .filter(|e| e.item.kind == ItemKind::Episode)
        .find(|e| group_key(&e.item) == id || e.has_version(id))
        .map(|e| group_key(&e.item))
}

/// Whether the server knows the show filed under `key`: one saved without
/// its series id goes by its name.
pub fn is_on_server(key: &str) -> bool {
    known_to_server(&show_entries(key), key)
}

pub(super) fn known_to_server(list: &[Entry], key: &str) -> bool {
    list.iter().find(|e| e.item.kind == ItemKind::Episode).is_none_or(|e| e.item.series_id.as_deref() == Some(key))
}

/// What the open show's downloads say about it, to look it up by.
pub struct OpenShow {
    /// The picked season's number, its id on the server, and its first downloaded episode.
    pub season: i32,
    pub season_id: Option<String>,
    pub first: Option<Item>,
}

/// The downloads of the series on the details page; `None` without any, or
/// for a show saved without its series id.
pub fn open_show_parts() -> Option<OpenShow> {
    let (key, season_index) = OPEN_SHOW.lock().ok()?.clone()?;
    let list = show_entries(&key);
    let season = *seasons_of(&list).get(usize::try_from(season_index).ok()?)?;
    let first = list
        .iter()
        .map(|e| &e.item)
        .filter(|i| season_of(i) == season && i.index_number.is_some_and(|n| n > 0))
        .min_by_key(|i| i.index_number);
    if list.first()?.item.series_id.as_deref() != Some(key.as_str()) {
        return None;
    }
    Some(OpenShow {
        season,
        season_id: first.and_then(|i| i.season_id.clone()),
        first: first.cloned(),
    })
}

/// The first downloaded episode of the picked season, if that is the server's
/// season `id`: AniList's entry is found by it when the server is away.
pub fn first_of_season(id: &str) -> Option<Item> {
    open_show_parts().filter(|o| o.season_id.as_deref() == Some(id))?.first
}

/// Every series with downloads, those waiting on Undo included, and whether
/// any of them is this account's. `None` when the list couldn't be read in
/// full.
pub fn series_ids(app: &AppRef) -> Option<HashMap<String, bool>> {
    let m = mgr()?;
    if m.read_only { None } else { m.list.series_ids(account(app).as_ref()) }
}

/// Nothing of this show is downloaded any more.
pub fn show_gone(key: &str) -> bool {
    show_entries(key).is_empty()
}

/// The downloads on one card, in order: a show's episodes, or a movie.
pub(crate) fn show_entries(key: &str) -> Vec<Entry> {
    visible_entries().into_iter().filter(|e| group_key(&e.item) == key).collect()
}

/// Quality of the saved file; nothing for a transcoded one, whose streams
/// aren't the original's.
pub(crate) fn badges_of(e: &Entry) -> Vec<SharedString> {
    let Some(source) = e.media_source.as_ref().filter(|_| e.quality == 0) else { return Vec::new() };
    crate::extras::quality_badges(&source.media_streams).into_iter().map(SharedString::from).collect()
}

/// Fills the page's Downloaded side: seasons with downloads, the selected
/// season's episodes and the episode Play starts without the server.
pub(super) fn fill_show(w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some((key, mut season_index)) = OPEN_SHOW.lock().ok().and_then(|o| o.clone()) else { return };
    let list = with_marks(show_entries(&key));
    if list.is_empty() {
        st.set_download_show("".into());
        if st.get_details_saved() {
            leave_empty_page(w, key);
        } else {
            // All episodes show now, and stay when one is downloaded again.
            remember_side(&key, false);
            st.set_details_local(false);
        }
        return;
    }
    let seasons = seasons_of(&list);
    let next = next_of(&list);
    if season_index < 0 || season_index as usize >= seasons.len() {
        season_index = next
            .and_then(|n| seasons.iter().position(|s| *s == season_of(&n.item)))
            .unwrap_or(0) as i32;
        if let Ok(mut open) = OPEN_SHOW.lock() {
            *open = Some((key.clone(), season_index));
        }
    }
    let finished = |e: &&Entry| e.state == State::Done;
    let bytes: u64 = list.iter().map(Entry::on_disk).sum();
    let done = list.iter().filter(finished).count();
    st.set_download_show(key.as_str().into());
    st.set_download_show_delete(delete_label(&list).into());
    st.set_download_show_meta(show_meta(done, list.len(), seasons.len(), bytes).into());
    let newer = group(&list, &HashSet::new(), None, |_| false).first().map(newer_on_card);
    st.set_download_show_newer(newer.unwrap_or_default().into());
    st.set_download_show_play_id(next.map(|e| e.id.as_str()).unwrap_or_default().into());

    let season_rows: Vec<Season> = seasons
        .iter()
        .map(|s| {
            let in_season: Vec<&Entry> = list.iter().filter(|e| season_of(&e.item) == *s).collect();
            Season {
                id: s.to_string().into(),
                name: season_name(*s).into(),
                played: in_season.iter().all(|e| e.played),
                unplayed: in_season.iter().filter(|e| !e.played).count() as i32,
            }
        })
        .collect();
    if let Some(new) = sync_model(&st.get_download_show_seasons(), season_rows, |s| s.id.clone()) {
        st.set_download_show_seasons(new);
    }
    st.set_download_show_season(season_index);

    // Loaded once somebody looks at them.
    let stills = st.get_details_local();
    let season = seasons[season_index as usize];
    let old: Vec<Episode> = st.get_download_show_episodes().iter().collect();
    let mut episodes: Vec<Episode> = list
        .iter()
        .filter(|e| season_of(&e.item) == season)
        .map(|e| {
            let runtime = e.item.runtime_secs().unwrap_or(0.0);
            let mut ep = Episode {
                id: e.id.as_str().into(),
                number: e.item.index_number.map(|n| format!("E{n}")).unwrap_or_default().into(),
                title: e.item.name.as_str().into(),
                safe_title: crate::library::episode_name(e.item.index_number).into(),
                overview: e.item.overview.clone().unwrap_or_default().into(),
                runtime: if runtime > 0.0 { crate::library::format_duration(runtime).into() } else { SharedString::default() },
                thumb: Default::default(),
                thumb_blurred: Default::default(),
                has_thumb: false,
                progress: if e.played || runtime <= 0.0 {
                    0.0
                } else {
                    (jellyfin::ticks_to_secs(e.position_ticks) / runtime).clamp(0.0, 1.0) as f32
                },
                played: e.played,
                behind: e.item.series_id.is_some() && is_behind(&list, e),
                foreign: is_foreign(e),
                download_state: shown_state(e, lacks_space(&e.id)).into(),
                download_progress: e.fraction(),
                download_status: shown_status(e).into(),
                download_size: shown_size(e).into(),
                download_unsynced: e.is_unsynced(),
                download_newer: newer_text(e).into(),
                selected: false,
            };
            if let Some(o) = old.iter().find(|o| o.id == ep.id && o.has_thumb) {
                ep.thumb = o.thumb.clone();
                ep.thumb_blurred = o.thumb_blurred.clone();
                ep.has_thumb = true;
            } else if let Some(img) = e.thumb.as_deref().filter(|_| stills).and_then(|t| load_image(Path::new(t))) {
                ep.thumb_blurred = crate::images::blurred(&img);
                ep.thumb = img;
                ep.has_thumb = true;
            }
            ep
        })
        .collect();
    mark_selected(Place::Episodes, &mut episodes, |e| &e.id, |e| &mut e.selected);
    let current = st.get_download_show_episodes();
    if current.row_count() == episodes.len() && episodes.iter().enumerate().all(|(i, e)| current.row_data(i).is_some_and(|c| c.id == e.id)) {
        for (i, e) in episodes.into_iter().enumerate() {
            if current.row_data(i).as_ref() != Some(&e) {
                current.set_row_data(i, e);
            }
        }
    } else {
        st.set_download_show_episodes(model(episodes));
    }
}

/// The last download of `key` is gone and the server isn't there to show the
/// rest of the show: back to where its page was opened from.
fn leave_empty_page(w: &AppWindow, key: String) {
    let ui = w.as_weak();
    // Not in the middle of what deleted it.
    slint::Timer::single_shot(Duration::ZERO, move || {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        if WENT_BACK.get().is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return;
        }
        if st.get_details_saved() && st.get_screen() == Screen::Details && st.get_details().id == key.as_str() && show_gone(&key) {
            WENT_BACK.set(Some(Instant::now()));
            st.invoke_back();
        }
    });
}

/// The artwork saved with a show's downloads: its poster, and its backdrop.
pub(crate) fn saved_art(list: &[Entry]) -> (Option<slint::Image>, Option<slint::Image>) {
    // A queued episode has no file, so no folder, yet.
    let dir = list.iter().filter(|e| !e.file.is_empty()).find_map(|e| art_dir(&e.item, Path::new(&e.file)));
    let from = |name: &str| dir.as_ref().and_then(|d| load_image(&d.join(name)));
    let still = || list.iter().find_map(|e| e.thumb.as_deref().and_then(|t| load_image(Path::new(t))));
    (from("poster.jpg").or_else(still), from("backdrop.jpg"))
}
