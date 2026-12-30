//! What the Downloads screen, offline Home and the details page show.

use super::*;

/// What the whole queue waits for, if anything.
pub(super) fn waiting() -> Option<&'static str> {
    waits_for(held(), server())
}

/// What a download that isn't finished says about itself: how far it is,
/// how fast and how long still, what it waits for, or why it failed. Once
/// it's here nothing.
pub(super) fn shown_status(e: &Entry) -> String {
    if e.state == State::Done {
        String::new()
    } else if lacks_space(&e.id) {
        no_space_status(e)
    } else {
        status_text(e, waiting())
    }
}

/// A finished download's size and quality.
pub(super) fn shown_size(e: &Entry) -> String {
    if e.state == State::Done { status_text(e, None) } else { String::new() }
}

pub fn row_of(e: &Entry, no_room: bool) -> DownloadRow {
    DownloadRow {
        id: e.id.as_str().into(),
        title: e.item.name.as_str().into(),
        subtitle: subtitle_of(&e.item).into(),
        group: group_of(&e.item).into(),
        group_key: group_key(&e.item).into(),
        state: shown_state(e, no_room).into(),
        watched: e.watched_fraction(),
        played: e.played,
        image: Default::default(),
        image_blurred: Default::default(),
        has_image: false,
    }
}

/// The downloads that play without the server.
pub fn playable_offline() -> Vec<Entry> {
    let mut list = visible_entries();
    list.retain(|e| e.state == State::Done);
    list
}

/// [`shown_name`] as Settings' "Hide spoilers" has it.
pub(super) fn name_shown(e: &Entry) -> String {
    shown_name(e, crate::prefs::get().hide_spoilers)
}

/// As whoever is signed in sees them.
pub(super) fn visible_entries() -> Vec<Entry> {
    let viewer = mgr().and_then(|m| account(&m.app));
    with_entries(|es| in_order(es, viewer.as_ref())).unwrap_or_default()
}

/// Brings the Downloads screen, the rail badge and the download buttons on
/// details pages up to date. `full`: the list itself may have changed.
pub fn refresh_ui(app: &AppRef, w: &AppWindow, full: bool) {
    let no_room = update_no_space(app);
    let limit = space_limit();
    let list = visible_entries();
    finished::downloads_changed(&list);
    forget_heard(&list);
    let st = w.global::<AppState>();
    let mut rows: Vec<DownloadRow> = list.iter().map(|e| row_of(e, no_room.contains(&e.id))).collect();
    let current = st.get_downloads();
    let same_ids = current.row_count() == rows.len()
        && rows.iter().enumerate().all(|(i, r)| current.row_data(i).is_some_and(|c| c.id == r.id));
    if same_ids && !full {
        for (i, mut r) in rows.into_iter().enumerate() {
            if let Some(old) = current.row_data(i) {
                r.image = old.image.clone();
                r.image_blurred = old.image_blurred.clone();
                r.has_image = old.has_image;
                if old != r {
                    current.set_row_data(i, r);
                }
            }
        }
    } else {
        // Keep loaded thumbnails.
        let old: Vec<DownloadRow> = current.iter().collect();
        for (r, e) in rows.iter_mut().zip(&list) {
            if let Some(o) = old.iter().find(|o| o.id == r.id && o.has_image) {
                r.image = o.image.clone();
                r.image_blurred = o.image_blurred.clone();
                r.has_image = true;
            } else if let Some(path) = &e.thumb
                && let Ok(img) = slint::Image::load_from_path(Path::new(path))
            {
                if e.item.kind == ItemKind::Episode {
                    r.image_blurred = crate::images::blurred(&img);
                }
                r.image = img;
                r.has_image = true;
            }
        }
        st.set_downloads(model(rows));
    }
    fill_groups(app, w);
    st.set_downloads_summary(space_summary(&list, limit, free_space_cached(&root_dir(app))).into());
    st.set_downloads_active(
        list.iter()
            .filter(|e| matches!(e.state, State::Queued | State::Downloading) && !no_room.contains(&e.id))
            .count() as i32,
    );
    st.set_downloads_no_space(no_room.len() as i32);
    let qualities = Qualities { rules: rules(), global: limits().quality };
    let room = room();
    let used = list.iter().map(Entry::committed).sum::<u64>() + downloads().map_or(0, |d| d.trash_bytes());
    st.set_downloads_no_space_text(
        room.map(|r| no_space_text(&list, &no_room, used, r, |e| qualities.of(&e.item))).unwrap_or_default().into(),
    );
    st.set_downloads_disk_full(room.is_some_and(|r| r.disk));
    st.set_downloads_over_limit(limit.is_some_and(|l| used > l));
    st.set_downloads_held(held());
    st.set_downloads_playable(list.iter().any(|e| e.state == State::Done));
    let acct = account(app);
    st.set_downloads_pausable(own_in(&list, PAUSABLE, acct.as_ref()).len() as i32);
    st.set_downloads_resumable(own_in(&list, RESUMABLE, acct.as_ref()).len() as i32);
    fill_rules(w);
    let local = st.get_details_local();
    decorate_details(w);
    if local && !st.get_details_local() {
        // The last download went: all episodes show, on their own season.
        show_page::all_episodes_season(app, w);
    }
    show_selection(w);
    crate::download_info::downloads_changed(app, w);
    if st.get_home_offline() {
        st.set_home_rows(model(offline_home_rows(app, w)));
        crate::prefs::arrange_home(w);
    }
    crate::library::refresh_download_results(app, w);
}

pub(super) const PAUSABLE: &[State] = &[State::Queued, State::Downloading];
pub(super) const RESUMABLE: &[State] = &[State::Paused, State::Failed];

/// The ids of the downloads in one of `states`, without those of other
/// accounts: only theirs pauses and resumes them all.
pub(super) fn own_in(list: &[Entry], states: &[State], acct: Option<&Account>) -> Vec<String> {
    list.iter().filter(|e| states.contains(&e.state) && !e.removed && !offline::of_another(e, acct)).map(|e| e.id.clone()).collect()
}

/// Brings the cards on the Shows and Movies tabs up to date.
pub(super) fn fill_groups(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let list = with_marks(visible_entries());
    let no_room = list.iter().filter(|e| lacks_space(&e.id)).map(|e| e.id.clone()).collect();
    let (mut shows, mut movies) = groups_of(
        &list,
        &no_room,
        &st.get_download_shows().iter().chain(st.get_download_movies().iter()).collect::<Vec<_>>(),
    );
    apply_menu(w, &menu(app), &list, &mut shows, &mut movies);
    // The cards that stay are updated in place (a progress tick, one deleted
    // or added, another order), so they stay put, progress glides and only
    // new ones arrive.
    if let Some(shows) = crate::app::edit_model(&st.get_download_shows(), shows, |g| g.id.clone()) {
        st.set_download_shows(shows);
    }
    if let Some(movies) = crate::app::edit_model(&st.get_download_movies(), movies, |g| g.id.clone()) {
        st.set_download_movies(movies);
    }
}

/// Home's rows while offline, from what's downloaded, whatever the Downloads
/// screen's filters hide. The images come from its models as far as they are
/// there.
fn offline_home_rows(app: &AppRef, w: &AppWindow) -> Vec<HomeRow> {
    let st = w.global::<AppState>();
    let list = visible_entries();
    let no_room = list.iter().filter(|e| lacks_space(&e.id)).map(|e| e.id.clone()).collect();
    // Those that are filtered out are on Home already.
    let home = st.get_home_rows();
    let on_home = home.iter().filter(|r| r.key.starts_with("downloads:")).flat_map(|r| r.cards.iter().collect::<Vec<_>>());
    let loaded = on_home.filter(|c| c.has_image).map(|c| DownloadGroup { id: c.id, poster: c.image, has_poster: true, ..Default::default() });
    let old: Vec<_> = st.get_download_shows().iter().chain(st.get_download_movies().iter()).chain(loaded).collect();
    let (mut shows, mut movies) = groups_of(&list, &no_room, &old);
    sort_as_picked(&menu(app), &list, [&mut shows, &mut movies]);
    offline_rows(&list, &st.get_downloads().iter().collect::<Vec<_>>(), shows, movies)
}

/// What you were watching and the next episode of each show, then the shows and
/// the movies. `rows`: those of the Downloads screen, for their pictures.
pub(super) fn offline_rows(list: &[Entry], rows: &[DownloadRow], shows: Vec<DownloadGroup>, movies: Vec<DownloadGroup>) -> Vec<HomeRow> {
    let ready: Vec<Entry> = list.iter().filter(|e| e.state == State::Done).cloned().collect();
    let episode_card = |e: &Entry| {
        let r = row_of(e, false);
        let picture = rows.iter().find(|r| r.id == e.id.as_str() && r.has_image);
        let item = e.item_now();
        let movie = r.group_key == r.id;
        Card {
            id: r.id,
            kind: if movie { "movie" } else { "episode" }.into(),
            title: if movie { r.title.clone() } else { r.group.clone() },
            subtitle: if movie {
                r.subtitle.clone()
            } else {
                crate::library::join(&[r.subtitle.to_string(), r.title.to_string()]).into()
            },
            safe_title: r.group,
            safe_subtitle: r.subtitle,
            image: picture.map(|p| p.image.clone()).unwrap_or_default(),
            image_blurred: picture.map(|p| p.image_blurred.clone()).unwrap_or_default(),
            has_image: picture.is_some(),
            progress: kuragari_core::cards::resume_progress(&item),
            played: kuragari_core::cards::done_with(&item),
            ..Default::default()
        }
    };
    let cont: Vec<Card> = go_on(&ready).into_iter().map(episode_card).collect();
    let keys: HashSet<String> = ready.iter().map(|e| group_key(&e.item)).collect();
    let cards = |groups: Vec<DownloadGroup>, kind: &str| -> Vec<Card> {
        let playable = groups.into_iter().filter(|g| keys.contains(g.id.as_str()));
        playable
            .map(|g| Card {
                id: g.id,
                kind: kind.into(),
                title: g.title,
                subtitle: g.subtitle,
                image: g.poster,
                has_image: g.has_poster,
                progress: if g.played { 0.0 } else { g.watched },
                played: g.played,
                unsynced: g.unsynced,
                unplayed_count: if kind == "download-show" { g.unwatched } else { 0 },
                ..Default::default()
            })
            .collect()
    };
    let row = |key: &str, title: &str, wide, cards: Vec<Card>| {
        (!cards.is_empty()).then(|| HomeRow { key: key.into(), title: title.into(), wide, cards: model(cards), ..Default::default() })
    };
    [
        row(crate::home_rows::CONTINUE, "Continue Watching", true, cont),
        row("downloads:shows", "Downloaded shows", false, cards(shows, "download-show")),
        row("downloads:movies", "Downloaded movies", false, cards(movies, "movie")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Puts the downloads on Home while offline (and keeps them current).
pub fn show_offline_home(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let rows = offline_home_rows(app, w);
    st.set_has_hero(false);
    st.set_home_error("".into());
    st.set_home_rows(model(rows));
    st.set_home_offline(true);
    crate::prefs::arrange_home(w);
}

/// Sync and cleanup settings: the open series', and the list of synced shows
/// in Settings.
pub(super) fn fill_rules(w: &AppWindow) {
    let st = w.global::<AppState>();
    let rules = rules();
    let global = crate::prefs::get().cleanup();
    let on_list = watching::shows();
    let open = st.get_details().id.to_string();
    let r = rules.get(&open).cloned().unwrap_or_default();
    let (mode, hours, keep) = r.cleanup.unwrap_or(global).parts(global);
    let quality_of = |r: &ShowRule| r.quality.map_or(-1, |q| q as i32);
    st.set_download_show_cleanup_mode(if r.cleanup.is_some() { mode } else { -1 });
    st.set_download_show_cleanup_hours(hours);
    st.set_download_show_cleanup_keep(keep);
    st.set_download_show_cleanup_default(global.describe().into());
    st.set_watching_status(watching::status(crate::tracking::Service::AniList).into());
    st.set_watching_status_simkl(watching::status(crate::tracking::Service::Simkl).into());
    st.set_watching_status_mal(watching::status(crate::tracking::Service::MyAnimeList).into());
    st.set_watching_total(watching::total_status().into());
    // Its own number, or left out of the Watching list's.
    let mut synced: Vec<SyncedShow> = rules
        .iter()
        .filter(|(k, r)| r.sync > 0 || (r.left_out && on_list.contains(*k)))
        .map(|(k, r)| SyncedShow {
            key: k.as_str().into(),
            title: if r.title.is_empty() { "Unknown show".into() } else { r.title.as_str().into() },
            count: menu_value(Some(r), on_list.contains(k)),
            on_list: on_list.contains(k),
            quality: quality_of(r),
            cleanup: match (&r.error, r.cleanup) {
                (Some(e), _) => format!("Couldn't check for new episodes: {e}"),
                _ if r.sync == 0 => "On your Watching list, but left out of auto-download".into(),
                (None, Some(c)) => format!("Watched: {} (this show)", c.describe().to_lowercase()),
                (None, None) => format!("Watched: {} (as in Settings)", global.describe().to_lowercase()),
            }
            .into(),
            failed: r.error.is_some(),
        })
        .collect();
    synced.sort_by_key(|s| s.title.to_lowercase());
    let current: Vec<SyncedShow> = st.get_synced_shows().iter().collect();
    if current != synced {
        st.set_synced_shows(model(synced));
    }
}

/// A running download's numbers changed.
pub(super) fn update_progress(app: &AppRef, w: &AppWindow, id: &str) {
    let Some(e) = with_entries(|es| es.iter().find(|e| e.id == id).cloned()).flatten() else { return };
    let st = w.global::<AppState>();
    update_rows(&st.get_downloads(), |r| r.id == id, |r| r.state = e.state.as_str().into());
    update_rows(&st.get_download_show_episodes(), |r| r.id == id, |r| {
        r.download_state = e.state.as_str().into();
        r.download_progress = e.fraction();
        r.download_status = shown_status(&e).into();
        r.download_size = shown_size(&e).into();
        r.download_unsynced = e.is_unsynced();
        r.download_newer = newer_text(&e).into();
    });
    let show = group_key(&e.item);
    update_card(&st, &show);
    if st.get_details().id == show {
        let mut whole = st.get_season_download();
        whole.progress = coming(&show_entries(&show)).unwrap_or(-1.0);
        st.set_season_download(whole);
    }
    // Every half second per download: count in place, no copies.
    let root = root_dir(app);
    if let Some(text) = with_entries(|es| space_summary(es.iter().filter(|e| !e.removed), space_limit(), free_space_cached(&root))) {
        st.set_downloads_summary(text.into());
    }
    decorate_one(w, id, Some(&e));
}

/// Brings the card of a show or movie up to date while it downloads. The
/// cards keep their order.
fn update_card(st: &AppState, key: &str) {
    let cards = [st.get_download_shows(), st.get_download_movies()];
    if !cards.iter().any(|cards| cards.iter().any(|g| g.id == key)) {
        return;
    }
    let list = show_entries(key);
    let no_room = list.iter().filter(|e| lacks_space(&e.id)).map(|e| e.id.clone()).collect();
    let (rules, on_list) = (rules(), watching::shows());
    let auto = |key: &str| menu_value(rules.get(key), on_list.contains(key)) != 0;
    let Some(now) = group(&list, &no_room, waiting(), auto).into_iter().next() else { return };
    for cards in cards {
        update_rows(&cards, |g| g.id == key, |g| {
            g.subtitle = now.subtitle.as_str().into();
            g.newer = newer_on_card(&now).into();
            g.state = now.state.into();
            g.progress = now.progress;
        });
    }
}

/// ("" | "queued" | "no-space" | "downloading" | "paused" | "done" | "failed", progress)
pub fn state_of(id: &str) -> (SharedString, f32) {
    with_entries(|es| {
        position_of(es, id)
            .map(|i| &es[i])
            .filter(|e| !e.removed)
            .map(|e| (SharedString::from(shown_state(e, lacks_space(&e.id))), e.fraction()))
    })
    .flatten()
    .unwrap_or_default()
}

/// [`free_space`], asked at most every few seconds.
fn free_space_cached(dir: &Path) -> Option<u64> {
    static LAST: Mutex<Option<(Instant, PathBuf, Option<u64>)>> = Mutex::new(None);
    let mut last = LAST.lock().ok()?;
    if let Some((at, d, free)) = &*last
        && d == dir
        && at.elapsed() < Duration::from_secs(5)
    {
        return *free;
    }
    let free = free_space(dir);
    *last = Some((Instant::now(), dir.to_path_buf(), free));
    free
}

/// Free space on the disk the downloads go to.
pub(super) fn free_space(dir: &Path) -> Option<u64> {
    // The folder may not exist yet; ask about the closest one that does.
    let mut probe = dir;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    fs4::available_space(probe).ok()
}

/// Sets the download state on the details page and its episode list.
pub fn decorate_details(w: &AppWindow) {
    let st = w.global::<AppState>();
    follow_details(w);
    let d = st.get_details();
    if d.kind == "series" {
        let r = rule(&d.id);
        let on_list = watching::shows().contains(d.id.as_str());
        let sync = menu_value(Some(&r), on_list);
        if st.get_details_sync() != sync {
            st.set_details_sync(sync);
        }
        if st.get_details_on_list() != on_list {
            st.set_details_on_list(on_list);
        }
        let quality = r.quality.map_or(-1, |q| q as i32);
        if st.get_details_quality() != quality {
            st.set_details_quality(quality);
        }
        let note: SharedString = effective_cleanup(&d.id).sentence().into();
        if st.get_details_cleanup() != note {
            st.set_details_cleanup(note);
        }
    }
    if !d.id.is_empty() {
        decorate_one(w, &d.id, None);
    }
    let eps = st.get_episodes();
    for i in 0..eps.row_count() {
        if let Some(mut ep) = eps.row_data(i) {
            let (state, progress) = state_of(&ep.id);
            if ep.download_state != state || (ep.download_progress - progress).abs() > 0.001 {
                ep.download_state = state;
                ep.download_progress = progress;
                eps.set_row_data(i, ep);
            }
        }
    }
    show_season_rows(w);
    crate::versions::downloads_changed(w);
}

fn decorate_one(w: &AppWindow, id: &str, entry: Option<&Entry>) {
    let st = w.global::<AppState>();
    let (state, progress) = match entry {
        Some(e) if !e.removed => (SharedString::from(e.state.as_str()), e.fraction()),
        Some(_) => Default::default(),
        None => state_of(id),
    };
    // The page may list the title under another of its versions.
    let about = |shown: &str| shown == id || entry.is_some_and(|e| e.has_version(shown));
    let mut d = st.get_details();
    let newer: SharedString = match entry {
        Some(e) => newer_text(e),
        None => with_entry(id, |e| if e.removed { String::new() } else { newer_text(e) }).unwrap_or_default(),
    }
    .into();
    if about(&d.id) && (d.download_state != state || d.download_newer != newer || (d.download_progress - progress).abs() > 0.001) {
        d.download_state = state.clone();
        d.download_newer = newer;
        d.download_progress = progress;
        st.set_details(d);
    }
    update_rows(
        &st.get_episodes(),
        |e| about(&e.id) && (e.download_state != state || (e.download_progress - progress).abs() > 0.001),
        |e| {
            e.download_state = state.clone();
            e.download_progress = progress;
        },
    );
    crate::versions::downloads_changed(w);
}

/// Episodes of a season the account `(server id, user id)` watched here that
/// the server hasn't been told about yet, those waiting on Undo included.
pub fn unsynced_watched(season_id: &str, account: &(String, String)) -> Vec<Item> {
    downloads().map(|d| d.unsynced_watched(season_id, account)).unwrap_or_default()
}

/// Ids of finished downloads, for showing them offline.
pub fn has_downloads() -> bool {
    with_entries(|es| es.iter().any(|e| e.state == State::Done && !e.removed)).unwrap_or(false)
}

/// Whether `kind` can be downloaded from its details page.
pub fn downloadable(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::MusicVideo)
}
