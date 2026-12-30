//! The menus of a card in Downloads and of an episode on its show's page,
//! downloaded or not, and select mode for both.
//!
//! The menu's rows are built here when it opens, so they only offer what can
//! be done right now. Picking one looks the downloads up again.
//!
//! A selection belongs to the place it was made in, a tab or a show's page,
//! and only holds what shows there: what a filter, another tab or another
//! season hides is never paused or deleted with it.

use super::*;
use crate::DownloadAction;
use crate::library::season;

/// What a menu was opened on, as `ui/downloads.slint` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// A card: every download of a show, or a movie.
    Group,
    /// An episode on its show's page.
    Episode,
}

impl Scope {
    fn parse(s: &str) -> Option<Scope> {
        match s {
            "group" => Some(Scope::Group),
            "episode" => Some(Scope::Episode),
            _ => None,
        }
    }

}

/// The downloads of a card, by its key, as it shows them.
fn on_card(key: &str) -> Vec<Entry> {
    marked_show(key)
}

/// The download of the episode `id`.
fn on_episode(id: &str) -> Option<Entry> {
    let mut list = visible_entries();
    let at = position_of(&list, id)?;
    Some(list.swap_remove(at))
}

fn is_coming_down(e: &Entry) -> bool {
    matches!(e.state, State::Queued | State::Downloading)
}

fn can_resume(e: &Entry) -> bool {
    matches!(e.state, State::Paused | State::Failed)
}

fn ids_where(list: &[Entry], pick: impl Fn(&Entry) -> bool) -> Vec<String> {
    list.iter().filter(|e| pick(e)).map(|e| e.id.clone()).collect()
}

/// "Delete download (4.2 GB)", without the size while there is none.
fn delete_one_label(e: &Entry) -> String {
    let bytes = e.on_disk();
    if bytes > 0 { format!("Delete download ({})", format_bytes(bytes)) } else { "Delete download".into() }
}

/// What a menu offers besides the download.
#[derive(Debug, Default, Clone, Copy)]
struct Marking {
    /// It is this account's.
    can: bool,
    /// All that can be marked is watched.
    watched: bool,
    /// Whether the show or film is a favourite. `None`: not known.
    favourite: Option<bool>,
}

/// Whether the server can be told of it with others: it knows their show, and
/// they are this account's.
fn can_mark_together(e: &Entry) -> bool {
    e.item.series_id.is_some() && !is_foreign(e)
}

/// The same, or a film of this account's.
fn can_mark(e: &Entry) -> bool {
    if e.item.kind == ItemKind::Episode { can_mark_together(e) } else { !is_foreign(e) }
}

fn plain(action: &str, icon: &str, text: impl Into<SharedString>) -> DownloadAction {
    DownloadAction { action: action.into(), icon: icon.into(), text: text.into(), ..Default::default() }
}

/// A row that deletes downloads, once its `confirm` is pressed.
fn delete_row(action: &str, text: &str, confirm: String, rule: bool) -> DownloadAction {
    DownloadAction { confirm: confirm.into(), rule, danger: true, ..plain(action, "trash", text) }
}

/// Pause, resume and the newer files of these downloads. None without the
/// server: nothing moves then, so there is nothing to pause.
fn transfer_rows(list: &[Entry], show: bool, offline: bool) -> Vec<DownloadAction> {
    let mut rows = Vec::new();
    if offline {
        return rows;
    }
    let s = if show { "s" } else { "" };
    if list.iter().any(is_coming_down) {
        rows.push(plain("pause", "pause", format!("Pause download{s}")));
    }
    if list.iter().any(|e| e.state == State::Paused) {
        rows.push(plain("resume", "download", format!("Resume download{s}")));
    } else if list.iter().any(|e| e.state == State::Failed) {
        rows.push(plain("resume", "reload", "Try again"));
    }
    match list.iter().filter(|e| e.newer_file().is_some()).count() {
        0 => {}
        n if show => rows.push(plain("again", "reload", format!("Download {n} newer file{}", plural(n)))),
        _ => rows.push(plain("again", "reload", "Download again")),
    }
    rows
}

/// The rows of a card's menu, for its downloads. `auto`: the show auto-downloads.
fn menu_rows(list: &[Entry], offline: bool, auto: bool, marking: Marking) -> Vec<DownloadAction> {
    let Some(first) = list.first() else { return Vec::new() };
    let show = first.item.kind == ItemKind::Episode;
    let mut rows: Vec<DownloadAction> = Vec::new();

    if let Some(e) = next_of(list) {
        let verb = if e.is_started() { "Resume" } else { "Play" };
        let code = if show { subtitle_of(&e.item) } else { String::new() };
        rows.push(plain("play", "play", if code.is_empty() { verb.into() } else { format!("{verb} {code}") }));
        if e.is_started() {
            rows.push(plain("from-start", "restart", "Play from start"));
        }
    }
    if marking.can {
        // Of a show, those that are downloaded, as its card counts them.
        let (action, state) = if marking.watched { ("unwatched", "unwatched") } else { ("watched", "watched") };
        rows.push(plain(action, "check-circle", if show { format!("Mark episodes {state}") } else { format!("Mark {state}") }));
    }
    if let Some(on) = marking.favourite.filter(|_| !offline) {
        let (action, icon, text) =
            if on { ("unfavourite", "heart-filled", "Remove from favourites") } else { ("favourite", "heart", "Add to favourites") };
        rows.push(plain(action, icon, text));
    }
    if !offline && (!show || first.item.series_id.is_some()) {
        rows.push(plain("details", "info", if show { "Show all episodes" } else { "Open details" }));
    }
    rows.extend(transfer_rows(list, show, offline));
    if show && auto {
        rows.push(plain("auto-off", "auto-download", "Turn off auto-download"));
    }
    rows.push(plain("select", "check-box", "Select"));

    let watched: Vec<&Entry> = list.iter().filter(|e| e.played).collect();
    let some = show && !watched.is_empty() && watched.len() < list.len();
    if some {
        rows.push(delete_row("delete-watched", "Delete watched episodes", format!("Delete {}", delete_label(watched)), true));
    }
    rows.push(if show {
        delete_row("delete", "Delete downloads", format!("Delete {}", delete_label(list)), !some)
    } else {
        delete_row("delete", "Delete download", delete_one_label(first), true)
    });
    rows
}

/// What an episode's menu goes by, besides the episode.
#[derive(Debug, Default, Clone)]
struct OnPage {
    offline: bool,
    /// The server lists it, as far as is known.
    listed: bool,
    /// A click on it opens its details already (Settings).
    click_opens: bool,
    /// This account may delete it from the server.
    can_delete: bool,
}

/// The rows of an episode's menu on its show's page: the same ones in the same order,
/// downloaded (`e`) or not, and as on the iPhone (`EpisodeMenu`).
fn episode_rows(ep: &Episode, e: Option<&Entry>, on: &OnPage) -> Vec<DownloadAction> {
    let mut rows = Vec::new();
    let there = on.listed && !on.offline;
    if there || e.is_some_and(|e| e.state == State::Done) {
        let started = ep.progress > 0.0 && !ep.played;
        rows.push(plain("play", "play", if started { format!("Resume from {}%", ((ep.progress * 100.0).round() as i32).clamp(1, 99)) } else { "Play".into() }));
        if started {
            rows.push(plain("from-start", "restart", "Play from start"));
        }
    }
    // Without the server a mark waits for it.
    if !ep.foreign {
        rows.push(if ep.played { plain("unwatched", "check-circle", "Mark unwatched") } else { plain("watched", "check-circle", "Mark watched") });
        if ep.behind {
            rows.push(plain("up-to", "list", "Mark watched up to here"));
        }
    }
    if there && !on.click_opens {
        rows.push(plain("details", "info", "Episode details"));
    }
    // The download's rows stay together, down to its delete.
    match e {
        Some(e) => rows.extend(transfer_rows(std::slice::from_ref(e), false, on.offline)),
        None if there => rows.push(plain("download", "download", "Download")),
        None => {}
    }
    if let Some(e) = e {
        rows.push(delete_row("delete", "Delete download", delete_one_label(e), false));
    }
    if there && on.can_delete {
        rows.push(DownloadAction { rule: true, danger: true, ..plain("server-delete", "server-delete", "Delete from server") });
    }
    rows
}

/// The rows of the menu opened on `id`.
pub(super) fn actions_for(w: &AppWindow, scope: &str, id: &str) -> Vec<DownloadAction> {
    match Scope::parse(scope) {
        Some(Scope::Group) => show_rows(w, &on_card(id)),
        Some(Scope::Episode) => {
            let Some(ep) = season::episode_shown(id) else { return Vec::new() };
            let st = w.global::<AppState>();
            let on = OnPage {
                offline: st.get_offline(),
                listed: season::is_listed(id),
                click_opens: crate::prefs::get().episode_click_opens,
                can_delete: st.get_details_can_delete(),
            };
            episode_rows(&ep, on_episode(id).as_ref(), &on)
        }
        None => Vec::new(),
    }
}

/// The rows of the menu of a card with these downloads.
pub(super) fn show_rows(w: &AppWindow, list: &[Entry]) -> Vec<DownloadAction> {
    let Some(first) = list.first() else { return Vec::new() };
    let key = group_key(&first.item);
    let auto = menu_value(rules().get(&key), watching::shows().contains(&key)) != 0;
    let marking = Marking {
        can: list.iter().any(can_mark),
        watched: list.iter().filter(|e| can_mark(e)).all(|e| e.played),
        favourite: favourite(first),
    };
    menu_rows(list, w.global::<AppState>().get_offline(), auto, marking)
}

/// The show or film that `e` is of, as the server knows it.
fn title_id(e: &Entry) -> Option<&str> {
    if e.item.kind == ItemKind::Episode { e.item.series_id.as_deref() } else { Some(&e.item.id) }
}

/// Whether the show or film is a favourite, as far as that is known.
fn favourite(e: &Entry) -> Option<bool> {
    let (id, client) = (title_id(e)?, mgr()?.app.jf()?);
    crate::anime_match::favourite(&client, id).map(|on| crate::favourites::shown(id, on))
}

/// Reads the library if it wasn't lately, for [`favourite`].
pub(super) fn know_favourites(app: &AppRef) {
    let Some(client) = app.jf() else { return };
    app.spawn(async move { crate::anime_match::library(&client).await }, |_, result| {
        if let Err(e) = result {
            log::info!("the favourites among the downloads aren't known: {e}");
        }
    });
}

/// A row picked in that menu (after its confirm, if it has one).
pub(super) fn act(app: &AppRef, w: &AppWindow, action: &str, scope: &str, id: &str) {
    match Scope::parse(scope) {
        Some(Scope::Group) => act_on_card(app, w, action, id),
        Some(Scope::Episode) => act_on_episode(app, w, action, id),
        None => {}
    }
}

fn act_on_episode(app: &AppRef, w: &AppWindow, action: &str, id: &str) {
    let st = w.global::<AppState>();
    let download = || on_episode(id).map(|e| vec![e.id]).unwrap_or_default();
    match action {
        "play" => st.invoke_play(id.into(), true),
        "from-start" => st.invoke_play(id.into(), false),
        "watched" | "unwatched" => st.invoke_toggle_played(id.into()),
        "up-to" => st.invoke_mark_up_to(id.into()),
        "download" => st.invoke_download(id.into()),
        "pause" => pause_ids(app, w, &download()),
        "resume" => resume_ids(app, w, &download()),
        "again" => download_again(app, w, &download()),
        "details" => st.invoke_open_item(id.into(), "episode-page".into()),
        "delete" => trash_ids(app, w, &download(), Vec::new()),
        "server-delete" => st.invoke_server_delete(id.into(), "this episode".into()),
        other => log::warn!("unknown episode action {other:?}"),
    }
}

fn act_on_card(app: &AppRef, w: &AppWindow, action: &str, id: &str) {
    let list = on_card(id);
    let Some(first) = list.first() else { return };
    let show = first.item.kind == ItemKind::Episode;
    let st = w.global::<AppState>();
    match action {
        "play" | "from-start" => {
            if let Some(e) = next_of(&list) {
                st.invoke_play(e.id.as_str().into(), action == "play");
            }
        }
        "watched" | "unwatched" if show => {
            let ids = ids_where(&list, can_mark_together);
            if let Some(series) = &first.item.series_id {
                crate::watched::mark_downloads(app, w, series.clone(), ids, action == "watched");
            }
        }
        "watched" | "unwatched" => st.invoke_card_action(action.into(), id.into(), "movie".into()),
        "favourite" | "unfavourite" => {
            if let Some(title) = title_id(first) {
                let name = first.item.series_name.as_ref().filter(|_| show).unwrap_or(&first.item.name);
                crate::favourites::set(app, w, title.to_owned(), action == "favourite", name);
            }
        }
        "details" => st.invoke_open_item(id.into(), if show { "series" } else { "movie" }.into()),
        "pause" => pause_ids(app, w, &ids_where(&list, is_coming_down)),
        "resume" => resume_ids(app, w, &ids_where(&list, can_resume)),
        "again" => download_again(app, w, &ids_where(&list, |e| e.newer_file().is_some())),
        "auto-off" => {
            st.invoke_set_show_sync(id.into(), first.item.series_name.clone().unwrap_or_default().into(), 0);
        }
        "select" => toggle(w, id, false),
        "delete-watched" => trash_ids(app, w, &ids_where(&list, |e| e.played), Vec::new()),
        "delete" if show => trash_shows(app, w, |e| group_key(&e.item) == id),
        "delete" => delete(app, w, id),
        other => log::warn!("unknown download action {other:?}"),
    }
}

//
// Select mode
//

/// Where cards can be picked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    #[default]
    Shows,
    Movies,
    /// A show's page, with the episodes of one season, downloaded or not.
    Episodes,
}

impl Place {
    /// The one on screen. `None`: the requests, or a page without episodes.
    fn now(st: &AppState) -> Option<Place> {
        if st.get_screen() == Screen::Details {
            return (st.get_details().kind == "series" && st.get_episodes().row_count() > 0).then_some(Place::Episodes);
        }
        match st.get_downloads_tab() {
            0 => Some(Place::Shows),
            1 => Some(Place::Movies),
            _ => None,
        }
    }
}

/// The picked cards (group keys) or episodes (ids).
#[derive(Debug, Default)]
struct Selection {
    place: Place,
    ids: HashSet<String>,
    /// Where a Shift+click's range starts.
    anchor: Option<String>,
}

impl Selection {
    /// A click on `id`: flips it, or with `range` adds everything from the
    /// last one clicked up to it. `shown` is what shows there, in order.
    fn click(&mut self, shown: &[String], id: &str, range: bool) {
        let at = |id: &str| shown.iter().position(|s| s == id);
        let Some(to) = at(id) else { return };
        if range && let Some(from) = self.anchor.as_deref().and_then(at) {
            self.ids.extend(shown[from.min(to)..=from.max(to)].iter().cloned());
            return;
        }
        if !self.ids.remove(id) {
            self.ids.insert(id.to_string());
        }
        self.anchor = Some(id.to_string());
    }

    /// All of them, or none once all are picked.
    fn click_all(&mut self, shown: &[String]) {
        if self.has_all(shown) {
            self.ids.clear();
        } else {
            self.ids.extend(shown.iter().cloned());
        }
    }

    fn has_all(&self, shown: &[String]) -> bool {
        !shown.is_empty() && shown.iter().all(|id| self.ids.contains(id))
    }

    /// Whether this download goes with the selection.
    fn covers(&self, e: &Entry) -> bool {
        if self.place == Place::Episodes { self.ids.iter().any(|id| e.has_version(id)) } else { self.ids.contains(&group_key(&e.item)) }
    }

    /// "3 series · 12.4 GB".
    fn text(&self, picked: &[Entry]) -> String {
        if self.ids.is_empty() {
            return "Nothing selected".into();
        }
        crate::library::join(&[self.count(self.ids.len()), size_of(picked)])
    }

    fn count(&self, n: usize) -> String {
        let what = match self.place {
            Place::Shows => return format!("{n} series"),
            Place::Movies => "movie",
            Place::Episodes => "episode",
        };
        format!("{n} {what}{}", plural(n))
    }

    /// What the confirm button says goes: a show counts by its episodes, and
    /// of episodes only the downloaded ones do.
    fn delete_text(&self, picked: &[Entry]) -> String {
        if self.place == Place::Shows {
            return format!("Delete {}", delete_label(picked));
        }
        let (what, size) = (self.count(picked.len()), size_of(picked));
        if size.is_empty() { format!("Delete {what}") } else { format!("Delete {what} ({size})") }
    }
}

/// What they take on the disk, or "" while that is nothing.
fn size_of(list: &[Entry]) -> String {
    let bytes: u64 = list.iter().map(Entry::on_disk).sum();
    if bytes > 0 { format_bytes(bytes) } else { String::new() }
}

/// The picked episodes among those of the season.
fn picked_episodes(ids: &HashSet<String>) -> Vec<Episode> {
    season::all_episodes().into_iter().filter(|e| ids.contains(e.id.as_str())).collect()
}

/// Those the server can be told of together: all of this account's, of a show
/// that it knows.
fn markable(w: &AppWindow, picked: &[Episode]) -> Vec<Episode> {
    if !is_on_server(&w.global::<AppState>().get_details().id) {
        return Vec::new();
    }
    picked.iter().filter(|e| !e.foreign).cloned().collect()
}

thread_local! {
    /// Set while select mode is on (UI thread).
    static SELECTION: RefCell<Option<Selection>> = const { RefCell::new(None) };
}

/// The ids that can be picked where the screen is now, in order.
fn shown_ids(st: &AppState) -> Vec<String> {
    match Place::now(st) {
        Some(Place::Shows) => st.get_download_shows().iter().map(|g| g.id.to_string()).collect(),
        Some(Place::Movies) => st.get_download_movies().iter().map(|g| g.id.to_string()).collect(),
        Some(Place::Episodes) => st.get_episodes().iter().map(|e| e.id.to_string()).collect(),
        None => Vec::new(),
    }
}

/// Turns select mode on, with nothing picked, or off.
pub(super) fn select(w: &AppWindow, on: bool) {
    let st = w.global::<AppState>();
    let place = Place::now(&st);
    if on && place.is_none() || !on && !st.get_downloads_selecting() {
        return;
    }
    SELECTION.set(place.filter(|_| on).map(|place| Selection { place, ..Default::default() }));
    st.set_downloads_selecting(on);
    show_selection(w);
}

/// Something else than a click changed what shows there.
pub(crate) fn selection_changed(w: &AppWindow) {
    show_selection(w);
}

/// Marks the picked ones among the episodes that are about to show.
pub(crate) fn mark_picked_episodes(rows: &mut [Episode]) {
    mark_selected(Place::Episodes, rows, |e| &e.id, |e| &mut e.selected);
}

/// Select mode is on for a show's episodes.
pub(super) fn picking_episodes() -> bool {
    SELECTION.with_borrow(|s| s.as_ref().is_some_and(|s| s.place == Place::Episodes))
}

/// A click on a card or episode; turns select mode on if it wasn't.
pub(super) fn toggle(w: &AppWindow, id: &str, range: bool) {
    if !w.global::<AppState>().get_downloads_selecting() {
        select(w, true);
    }
    change(w, |s, shown| s.click(shown, id, range));
}

pub(super) fn toggle_all(w: &AppWindow) {
    if !w.global::<AppState>().get_downloads_selecting() {
        select(w, true);
    }
    change(w, Selection::click_all);
}

fn change(w: &AppWindow, f: impl FnOnce(&mut Selection, &[String])) {
    let shown = shown_ids(&w.global::<AppState>());
    SELECTION.with_borrow_mut(|s| {
        if let Some(s) = s {
            f(s, &shown);
        }
    });
    show_selection(w);
}

/// Marks the picked rows of `place` before they are shown, and drops from
/// the selection what isn't there any more.
pub(super) fn mark_selected<T>(place: Place, rows: &mut [T], id: impl Fn(&T) -> &SharedString, selected: impl Fn(&mut T) -> &mut bool) {
    SELECTION.with_borrow_mut(|s| {
        let Some(s) = s.as_mut().filter(|s| s.place == place) else { return };
        let mut left = HashSet::new();
        for r in rows {
            let on = s.ids.contains(id(r).as_str());
            if on {
                left.insert(id(r).to_string());
            }
            *selected(r) = on;
        }
        s.ids = left;
    });
}

/// Brings the marks and the selection bar up to date.
pub(super) fn show_selection(w: &AppWindow) {
    let st = w.global::<AppState>();
    // The open show went with its last download, and the page with it.
    if SELECTION.with_borrow(|s| s.as_ref().is_some_and(|s| Some(s.place) != Place::now(&st))) {
        select(w, false);
        return;
    }
    let on = |place: Place, id: &str| {
        SELECTION.with_borrow(|s| s.as_ref().is_some_and(|s| s.place == place && s.ids.contains(id)))
    };
    for (place, groups) in [(Place::Shows, st.get_download_shows()), (Place::Movies, st.get_download_movies())] {
        update_rows(&groups, |g| g.selected != on(place, &g.id), |g| g.selected = !g.selected);
    }
    update_rows(&st.get_episodes(), |e| e.selected != on(Place::Episodes, &e.id), |e| e.selected = !e.selected);

    let shown = shown_ids(&st);
    // Once it is off, the bar keeps what it said while it fades out.
    SELECTION.with_borrow(|s| {
        let Some(s) = s else { return };
        let mut picked = visible_entries();
        picked.retain(|e| s.covers(e));
        st.set_downloads_selected(s.ids.len() as i32);
        st.set_downloads_selected_all(s.has_all(&shown));
        st.set_downloads_selected_text(s.text(&picked).into());
        let delete = s.delete_text(&picked);
        st.set_downloads_selected_delete_brief(delete.split(" (").next().unwrap_or_default().into());
        st.set_downloads_selected_delete(delete.into());
        let episodes = if s.place == Place::Episodes { picked_episodes(&s.ids) } else { Vec::new() };
        let mark = match markable(w, &episodes) {
            list if list.is_empty() => "",
            list if list.iter().all(|e| e.played) => "unwatched",
            _ => "watched",
        };
        st.set_downloads_selected_mark(mark.into());
        st.set_downloads_selected_missing(episodes.iter().any(|e| e.download_state.is_empty()));
        st.set_downloads_selected_here(!picked.is_empty());
        st.set_downloads_selected_pausable(picked.iter().any(is_coming_down));
        st.set_downloads_selected_resumable(picked.iter().any(can_resume));
    });
    // Nothing left to pick from.
    if shown.is_empty() && st.get_downloads_selecting() {
        select(w, false);
    }
}

/// Download, pause, resume, mark or delete everything picked. Downloading, marking and
/// deleting end select mode.
pub(super) fn act_on_selected(app: &AppRef, w: &AppWindow, action: &str) {
    let place = Place::now(&w.global::<AppState>());
    let Some(picked) = SELECTION.with_borrow(|s| {
        let s = s.as_ref().filter(|s| Some(s.place) == place && !s.ids.is_empty())?;
        Some(Selection { place: s.place, ids: s.ids.clone(), anchor: None })
    }) else {
        return;
    };
    let mut list = visible_entries();
    list.retain(|e| picked.covers(e));
    match action {
        "pause" => pause_ids(app, w, &ids_where(&list, is_coming_down)),
        "resume" => resume_ids(app, w, &ids_where(&list, can_resume)),
        "watched" | "unwatched" => {
            let ids = markable(w, &picked_episodes(&picked.ids)).into_iter().map(|e| e.id.into()).collect();
            select(w, false);
            crate::watched::mark_picked(app, w, ids, action == "watched");
        }
        "download" => {
            let episodes = picked_episodes(&picked.ids);
            select(w, false);
            let missing = episodes.iter().filter(|e| e.download_state.is_empty());
            let left = missing.map(|e| item_on_page(w, e)).collect();
            add_picked(app, w, &episodes.iter().map(|e| e.id.as_str()).collect(), left);
        }
        "delete" => {
            select(w, false);
            if picked.place == Place::Episodes {
                trash_files(app, w, |e| picked.covers(e));
            } else {
                trash_shows(app, w, |e| picked.covers(e));
            }
        }
        other => log::warn!("unknown action for the selected downloads: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB1: u64 = GB;

    fn ep(show: &str, n: i32, state: State, played: bool) -> Entry {
        Entry {
            id: format!("{show}{n}"),
            item: Item {
                id: format!("{show}{n}"),
                name: format!("Episode {n}"),
                kind: ItemKind::Episode,
                series_id: Some(show.into()),
                parent_index_number: Some(1),
                index_number: Some(n),
                ..Item::default()
            },
            state,
            played,
            total: Some(GB1),
            ..Entry::default()
        }
    }

    fn movie(state: State) -> Entry {
        Entry {
            id: "m".into(),
            item: Item { id: "m".into(), kind: ItemKind::Movie, ..Item::default() },
            state,
            total: Some(2 * GB1),
            ..Entry::default()
        }
    }

    fn texts(rows: &[DownloadAction]) -> Vec<&str> {
        rows.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn a_shows_menu_offers_what_applies() {
        let list = [ep("a", 1, State::Done, true), ep("a", 2, State::Done, false), ep("a", 3, State::Downloading, false)];
        let rows = menu_rows(&list, false, true, Marking::default());
        assert_eq!(
            texts(&rows),
            [
                "Play S1 · E2",
                "Show all episodes",
                "Pause downloads",
                "Turn off auto-download",
                "Select",
                "Delete watched episodes",
                "Delete downloads"
            ]
        );
        // One line between the harmless rows and the deletes, which all ask.
        assert_eq!(rows.iter().map(|r| r.rule).collect::<Vec<_>>(), [false, false, false, false, false, true, false]);
        assert!(rows.iter().all(|r| r.confirm.is_empty() != r.action.starts_with("delete")));
        assert_eq!(rows[5].confirm, "Delete 1 episode (1.0 GB)");
        // The one still downloading counts with what it has so far.
        assert_eq!(rows[6].confirm, "Delete 3 episodes (2.0 GB)");
    }

    #[test]
    fn offline_leaves_out_what_needs_the_server() {
        let list = [ep("a", 1, State::Done, false), ep("a", 2, State::Paused, false)];
        assert_eq!(texts(&menu_rows(&list, true, false, Marking::default())), ["Play S1 · E1", "Select", "Delete downloads"]);
        assert_eq!(texts(&menu_rows(&[movie(State::Failed)], true, false, Marking::default())), ["Select", "Delete download"]);
    }

    #[test]
    fn delete_watched_only_when_something_stays() {
        let has = |list: &[Entry]| menu_rows(list, true, false, Marking::default()).iter().any(|r| r.action == "delete-watched");
        assert!(!has(&[ep("a", 1, State::Done, true), ep("a", 2, State::Done, true)]));
        assert!(!has(&[ep("a", 1, State::Done, false)]));
        assert!(has(&[ep("a", 1, State::Done, true), ep("a", 2, State::Done, false)]));
    }

    #[test]
    fn one_file_plays_resumes_or_tries_again() {
        let mut started = movie(State::Done);
        started.position_ticks = 10;
        assert_eq!(texts(&menu_rows(&[started], false, false, Marking::default())), ["Resume", "Play from start", "Open details", "Select", "Delete download"]);
        assert!(menu_rows(&[], false, false, Marking::default()).is_empty());
    }

    fn on(page: &OnPage, mut row: Episode, e: Option<Entry>) -> Vec<String> {
        put_download(&mut row, e.as_ref());
        episode_rows(&row, e.as_ref(), page).into_iter().map(|r| r.text.to_string()).collect()
    }

    fn there() -> OnPage {
        OnPage { listed: true, can_delete: true, ..OnPage::default() }
    }

    #[test]
    fn an_episode_offers_the_same_downloaded_or_not() {
        let row = || Episode { id: "a2".into(), progress: 0.4, behind: true, ..Default::default() };
        assert_eq!(
            on(&there(), row(), None),
            ["Resume from 40%", "Play from start", "Mark watched", "Mark watched up to here", "Episode details", "Download", "Delete from server"]
        );
        let mut here = on(&there(), row(), Some(ep("a", 2, State::Done, false)));
        assert_eq!(here.iter().rev().take(2).rev().collect::<Vec<_>>(), ["Delete download", "Delete from server"]);
        here.retain(|r| r != "Delete download");
        let mut not = on(&there(), row(), None);
        not.retain(|r| r != "Download");
        assert_eq!(here, not);
    }

    #[test]
    fn only_deletes_are_red_and_the_servers_stands_apart() {
        let rows = episode_rows(&Episode::default(), Some(&ep("a", 1, State::Done, false)), &there());
        let red: Vec<_> = rows.iter().filter(|r| r.danger).map(|r| (r.action.as_str(), r.rule, r.confirm.as_str())).collect();
        // The one on the server is asked about in a sheet of its own.
        assert_eq!(red, [("delete", false, "Delete download (1.0 GB)"), ("server-delete", true, "")]);
        assert_ne!(rows[rows.len() - 2].icon, rows[rows.len() - 1].icon);
        assert!(menu_rows(&[movie(State::Done)], false, false, Marking::default()).iter().all(|r| r.danger == r.action.starts_with("delete")));
    }

    #[test]
    fn an_episodes_download_goes_on_from_its_menu() {
        let plain = OnPage { listed: true, ..OnPage::default() };
        let has = |state| on(&plain, Episode::default(), Some(ep("a", 1, state, false)));
        assert!(has(State::Downloading).contains(&"Pause download".into()));
        assert!(has(State::Paused).contains(&"Resume download".into()));
        assert!(has(State::Failed).contains(&"Try again".into()));
        assert!(has(State::Done).iter().all(|r| !r.contains("Download")));
    }

    #[test]
    fn without_the_server_an_episode_offers_what_its_file_can() {
        let away = OnPage { offline: true, ..there() };
        assert_eq!(on(&away, Episode::default(), Some(ep("a", 1, State::Done, false))), ["Play", "Mark watched", "Delete download"]);
        assert_eq!(on(&away, Episode::default(), Some(ep("a", 1, State::Downloading, false)))[0], "Mark watched");
        assert_eq!(on(&away, Episode::default(), None), ["Mark watched"]);
        // One that the server no longer has, while it is there; and another account's.
        let gone = OnPage { listed: false, ..there() };
        assert_eq!(on(&gone, Episode::default(), Some(ep("a", 1, State::Done, false))), ["Play", "Mark watched", "Delete download"]);
        let theirs = Episode { foreign: true, behind: true, ..Default::default() };
        assert_eq!(on(&gone, theirs, Some(ep("a", 1, State::Done, false))), ["Play", "Delete download"]);
    }

    #[test]
    fn a_click_that_opens_leaves_the_details_out() {
        let page = OnPage { click_opens: true, can_delete: false, ..there() };
        assert_eq!(on(&page, Episode::default(), None), ["Play", "Mark watched", "Download"]);
    }

    #[test]
    fn a_card_is_marked_and_made_a_favourite() {
        let rows = |list: &[Entry], offline, favourite| {
            let watched = list.iter().all(|e| e.played);
            let rows = menu_rows(list, offline, false, Marking { can: true, watched, favourite });
            rows.into_iter().map(|r| r.text.to_string()).collect::<Vec<_>>()
        };
        let film = [movie(State::Done)];
        assert_eq!(rows(&film, false, Some(false)), ["Play", "Mark watched", "Add to favourites", "Open details", "Select", "Delete download"]);
        assert_eq!(rows(&film, false, None), ["Play", "Mark watched", "Open details", "Select", "Delete download"]);
        // A mark waits for the server, a favourite can't.
        assert_eq!(rows(&film, true, Some(true)), ["Play", "Mark watched", "Select", "Delete download"]);
        let mut show = [ep("a", 1, State::Done, true), ep("a", 2, State::Done, false)];
        assert!(rows(&show, false, Some(true)).contains(&"Mark episodes watched".to_string()));
        assert!(rows(&show, false, Some(true)).contains(&"Remove from favourites".to_string()));
        show[1].played = true;
        assert!(rows(&show, false, None).contains(&"Mark episodes unwatched".to_string()));
    }

    #[test]
    fn a_newer_file_is_offered_only_with_the_server() {
        let newer = |mut e: Entry| {
            e.newer = Some(Newer { source: "s".into(), bytes: GB1, same_cut: true, since: 0 });
            e
        };
        let film = [newer(movie(State::Done))];
        assert_eq!(
            texts(&menu_rows(&film, false, false, Marking::default())),
            ["Play", "Open details", "Download again", "Select", "Delete download"]
        );
        assert!(!texts(&menu_rows(&film, true, false, Marking::default())).contains(&"Download again"));
        let show = [newer(ep("a", 1, State::Done, false)), newer(ep("a", 2, State::Done, false)), ep("a", 3, State::Done, false)];
        assert!(texts(&menu_rows(&show, false, false, Marking::default())).contains(&"Download 2 newer files"));
        let page = OnPage { listed: true, ..OnPage::default() };
        assert!(on(&page, Episode::default(), Some(show[0].clone())).contains(&"Download again".into()));
    }

    #[test]
    fn clicks_flip_and_shift_adds_a_range() {
        let shown: Vec<String> = ["a", "b", "c", "d"].map(String::from).into();
        let sorted = |s: &Selection| {
            let mut ids: Vec<_> = s.ids.iter().cloned().collect();
            ids.sort();
            ids.concat()
        };
        let mut s = Selection::default();
        // No start yet: a range is a plain click.
        s.click(&shown, "c", true);
        assert_eq!(sorted(&s), "c");
        s.click(&shown, "a", true);
        assert_eq!(sorted(&s), "abc");
        s.click(&shown, "b", false);
        assert_eq!(sorted(&s), "ac");
        // Not on this tab any more.
        s.click(&shown, "z", false);
        assert_eq!(sorted(&s), "ac");
        s.click_all(&shown);
        assert!(s.has_all(&shown));
        s.click_all(&shown);
        assert_eq!(sorted(&s), "");
        assert!(!s.has_all(&[]));
    }

    #[test]
    fn the_bar_counts_what_is_picked() {
        let ids = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        let list = [ep("a", 1, State::Done, false), ep("a", 2, State::Done, false), movie(State::Done)];
        let of = |s: &Selection| list.iter().filter(|e| s.covers(e)).cloned().collect::<Vec<_>>();
        let shows = Selection { place: Place::Shows, ids: ids(&["a"]), anchor: None };
        assert_eq!(of(&shows).len(), 2);
        assert_eq!(shows.text(&of(&shows)), "1 series · 2.0 GB");
        assert_eq!(shows.delete_text(&of(&shows)), "Delete 2 episodes (2.0 GB)");
        let episode = Selection { place: Place::Episodes, ids: ids(&["a1"]), anchor: None };
        assert_eq!(episode.text(&of(&episode)), "1 episode · 1.0 GB");
        assert_eq!(episode.delete_text(&of(&episode)), "Delete 1 episode (1.0 GB)");
        // Of the picked ones only that is here.
        let more = Selection { place: Place::Episodes, ids: ids(&["a1", "a7", "a8"]), anchor: None };
        assert_eq!(more.text(&of(&more)), "3 episodes · 1.0 GB");
        assert_eq!(more.delete_text(&of(&more)), "Delete 1 episode (1.0 GB)");
        // A queued movie has no size yet.
        let waiting = Selection { place: Place::Movies, ids: ids(&["m"]), anchor: None };
        assert_eq!(waiting.delete_text(&[movie(State::Queued)]), "Delete 1 movie");
        assert_eq!(Selection::default().text(&[]), "Nothing selected");
    }

    #[test]
    fn a_selection_keeps_only_what_shows() {
        let group = |id: &str| DownloadGroup { id: id.into(), ..Default::default() };
        SELECTION.set(Some(Selection { place: Place::Shows, ids: ["a", "b"].map(String::from).into(), anchor: None }));
        // On another tab nothing is marked or dropped.
        let mut movies = [group("a")];
        mark_selected(Place::Movies, &mut movies, |g| &g.id, |g| &mut g.selected);
        assert!(!movies[0].selected);
        // "b" was filtered out.
        let mut shows = [group("a"), group("c")];
        mark_selected(Place::Shows, &mut shows, |g| &g.id, |g| &mut g.selected);
        assert!(shows[0].selected && !shows[1].selected);
        assert_eq!(SELECTION.with_borrow(|s| s.as_ref().map(|s| s.ids.clone())), Some(["a".to_string()].into()));
        SELECTION.set(None);
    }
}
