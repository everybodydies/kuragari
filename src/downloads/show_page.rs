//! What the page of a series has of its downloads: they stand among the
//! episodes that the server lists (`crate::library::season`), and make up all
//! of the page without the server.

use std::cell::Cell;

use super::*;
use crate::MenuAction;

thread_local! {
    /// The shows whose page shows what is downloaded until the server's is there
    /// (UI thread).
    static FROM_DOWNLOADS: RefCell<HashSet<String>> = RefCell::default();
    /// The series on the details page (UI thread).
    static OPEN: RefCell<Option<String>> = const { RefCell::new(None) };
    /// When an emptied page last went back. It is still up while it fades
    /// out, and must not go back twice.
    static WENT_BACK: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The page of the show `key` starts with what is downloaded of it (`true`), or
/// waits for the server.
pub fn start_from_downloads(key: &str, on: bool) {
    FROM_DOWNLOADS.with_borrow_mut(|shows| {
        if on {
            shows.insert(key.to_string());
        } else {
            shows.remove(key);
        }
    });
}

pub fn starts_from_downloads(key: &str) -> bool {
    FROM_DOWNLOADS.with_borrow(|shows| shows.contains(key))
}

/// Opens the page of a downloaded show at the downloaded episode to go on with.
pub(super) fn open_show(app: &AppRef, w: &AppWindow, key: String) {
    let list = marked_show(&key);
    let next = next_of(&list).filter(|e| !e.played);
    crate::library::open_downloaded(app, w, key, next.map(|e| (e.id.clone(), season_of(&e.item))));
}

/// The downloads of a show, as its page and card show them.
pub(crate) fn marked_show(key: &str) -> Vec<Entry> {
    with_marks(show_entries(key)).into_owned()
}

/// Brings what the page of a series has of its downloads up to date.
pub(super) fn follow_details(w: &AppWindow) {
    let st = w.global::<AppState>();
    let d = st.get_details();
    let key = (d.kind == "series" && !d.id.is_empty()).then(|| d.id.to_string());
    let changed = OPEN.with_borrow(|open| *open != key);
    if changed {
        // What was being picked is on the page before. A page may also change
        // behind the Downloads screen.
        if picking_episodes() {
            select(w, false);
        }
        OPEN.set(key.clone());
    }
    fill_show(w);
    if changed && key.is_some() {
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

/// The download of the movie `id`, asked for by any of its versions.
pub(crate) fn film_of(id: &str) -> Option<Entry> {
    let mut found = visible_entries_where(|e| e.item.kind != ItemKind::Episode && e.has_version(id));
    let at = found.iter().position(|e| e.id == id).unwrap_or(0);
    (!found.is_empty()).then(|| with_marks(vec![found.swap_remove(at)]).into_owned().remove(0))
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

/// What is downloaded of the season picked on the page; `None` without any, or
/// for a show saved without its series id.
pub fn open_show_parts(w: &AppWindow) -> Option<OpenShow> {
    let key = OPEN.with_borrow(Clone::clone)?;
    let list = show_entries(&key);
    let season = crate::library::season::picked_number(w).filter(|s| list.iter().any(|e| season_of(&e.item) == *s))?;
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
pub fn first_of_season(w: &AppWindow, id: &str) -> Option<Item> {
    open_show_parts(w).filter(|o| o.season_id.as_deref() == Some(id))?.first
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
    visible_entries_where(|e| group_key_ref(&e.item) == key)
}

/// Quality of the saved file; nothing for a transcoded one, whose streams
/// aren't the original's.
pub(crate) fn badges_of(e: &Entry) -> Vec<SharedString> {
    let Some(source) = e.media_source.as_ref().filter(|_| e.quality == 0) else { return Vec::new() };
    crate::extras::quality_badges(&source.media_streams).into_iter().map(SharedString::from).collect()
}

/// Puts the download `e` on its episode's card, or none. A mark or a place that the
/// server hasn't heard of yet counts more than the server's.
pub(crate) fn put_download(ep: &mut Episode, e: Option<&Entry>) {
    let Some(e) = e else {
        ep.download_state = SharedString::default();
        ep.download_progress = 0.0;
        ep.download_status = SharedString::default();
        ep.download_size = SharedString::default();
        ep.download_unsynced = false;
        ep.download_newer = SharedString::default();
        ep.download_plays = false;
        ep.download_newer_comes = false;
        return;
    };
    ep.download_state = shown_state(e, lacks_space(&e.id)).into();
    ep.download_progress = e.fraction();
    ep.download_status = shown_status(e).into();
    ep.download_size = shown_size(e).into();
    ep.download_unsynced = e.is_unsynced();
    let coming = coming_newer();
    ep.download_newer = newer_text(e, &coming).into();
    ep.download_newer_comes = coming.contains(&e.id);
    ep.download_plays = e.is_here();
    if e.pending_sync && !is_foreign(e) {
        ep.played = e.played;
        ep.progress = progress_here(e);
    }
}

/// How far a download was watched here.
fn progress_here(e: &Entry) -> f32 {
    let runtime = e.item.runtime_secs().unwrap_or(0.0);
    if e.played || runtime <= 0.0 { 0.0 } else { (jellyfin::ticks_to_secs(e.position_ticks) / runtime).clamp(0.0, 1.0) as f32 }
}

/// The card of a download that the server doesn't list, without its still.
pub(crate) fn episode_row(e: &Entry, behind: bool) -> Episode {
    let runtime = e.item.runtime_secs().unwrap_or(0.0);
    let mut ep = Episode {
        id: e.id.as_str().into(),
        number: e.item.index_number.map(|n| format!("E{n}")).unwrap_or_default().into(),
        title: e.item.name.as_str().into(),
        safe_title: crate::library::episode_name(e.item.index_number).into(),
        overview: e.item.overview.clone().unwrap_or_default().into(),
        runtime: if runtime > 0.0 { crate::library::format_duration(runtime).into() } else { SharedString::default() },
        progress: progress_here(e),
        played: e.played,
        behind,
        foreign: is_foreign(e),
        ..Default::default()
    };
    put_download(&mut ep, Some(e));
    ep
}

/// What the Download button's menu does to all that is downloaded of the show.
/// Each is one of the card's menu too, by the same action.
const FOOT: [&str; 4] = ["again", "pause", "resume", "delete"];

fn foot(rows: Vec<crate::DownloadAction>, size: &str) -> Vec<MenuAction> {
    let value = |action: &str| FOOT.iter().position(|a| *a == action).map(|i| i as i32);
    rows.into_iter()
        .filter_map(|r| {
            let value = value(&r.action)?;
            let delete = r.action == "delete";
            Some(MenuAction {
                label: if delete { "Delete all downloads".into() } else { r.text },
                value,
                icon: r.icon,
                detail: if delete { size.into() } else { SharedString::default() },
                danger: delete,
                leads: delete,
            })
        })
        .collect()
}

/// A row of that menu was picked.
pub(super) fn foot_picked(app: &AppRef, w: &AppWindow, value: i32) {
    if let Some(action) = usize::try_from(value).ok().and_then(|i| FOOT.get(i)) {
        act(app, w, action, "group", &w.global::<AppState>().get_details().id);
    }
}

/// Fills what the page of a series has of its downloads: its seasons and
/// episodes, the end of the Download button's menu and the episode Play starts without
/// the server.
pub(super) fn fill_show(w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(key) = OPEN.with_borrow(Clone::clone) else {
        st.set_download_show("".into());
        return;
    };
    let list = marked_show(&key);
    let next = next_of(&list);
    st.set_download_show(if list.is_empty() { "" } else { key.as_str() }.into());
    st.set_download_show_play_id(next.map(|e| e.id.as_str()).unwrap_or_default().into());
    if list.is_empty() {
        st.set_download_show_foot(model(Vec::new()));
        if st.get_details_saved() {
            return leave_empty_page(w, key);
        }
    } else {
        st.set_download_show_delete(delete_label(&list).into());
        let bytes = list.iter().map(Entry::on_disk).sum();
        let foot = foot(show_rows(w, &list), &if bytes > 0 { format_bytes(bytes) } else { String::new() });
        if let Some(new) = sync_model(&st.get_download_show_foot(), foot, |f| f.value) {
            st.set_download_show_foot(new);
        }
    }
    crate::library::season::fill_seasons(w, &list);
    crate::library::season::fill(w, &list);
}

/// The last download of `key`, a show or a movie, is gone and the server isn't
/// there to show the rest: back to where its page was opened from.
pub(crate) fn leave_empty_page(w: &AppWindow, key: String) {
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
    let dir = list.iter().find_map(Entry::art_folder);
    let from = |name: &str| dir.as_ref().and_then(|d| load_image(&d.join(name)));
    let still = || list.iter().find_map(|e| e.still().and_then(|t| load_image(Path::new(t))));
    (from("poster.jpg").or_else(still), from("backdrop.jpg"))
}
