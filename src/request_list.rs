//! The Requests tab in Downloads: everything asked for on Seerr, newest
//! first, where each request stands, and what this account may do with it.
//!
//! What is listed and what each row says is `kuragari_core::request_list`'s
//! work; this shows it.
//!
//! State lives on the UI thread. A generation counter drops the answers to
//! an older load, and those from before a request was changed here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jellyfin::ItemKind;
use kuragari_core::again::{Again, Passes, noting, said};
use kuragari_core::messages::MessageGroup;
use kuragari_core::request_list::{Action, Key, List, Row, arr, fetch, key_of, named_item, overtaken, read_title, refusal, waiting};
use seerr::{Error, MediaRequest, MediaType};
use slint::{ComponentHandle, Model, VecModel};

use crate::again::{self, Part};
use crate::app::{AppRef, model, update_rows};
use crate::late::{self, About};
use crate::{AppState, AppWindow, RequestRow, Screen};

/// Longest a click waits for the library before the title's own page opens.
const FIND_TIMEOUT: Duration = Duration::from_secs(4);

/// Bumped by every load, and by a change that makes a running one stale.
static GEN: AtomicU64 = AtomicU64::new(0);
/// Bumped by every click on a request.
static OPEN_GEN: AtomicU64 = AtomicU64::new(0);
/// Bumped by every count of what waits, and when Seerr is another one.
static COUNT_GEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static LIST: RefCell<List> = RefCell::default();
    /// Titles that weren't read, and when to ask for them again.
    static UNREAD: RefCell<(Vec<Key>, Option<Again>)> = RefCell::default();
}

fn with<R>(f: impl FnOnce(&mut List) -> R) -> R {
    LIST.with_borrow_mut(f)
}

// ----- Showing -----------------------------------------------------------------------------

/// The Slint row of a [`Row`], still without its poster.
fn to_row(r: Row) -> RequestRow {
    RequestRow {
        id: i32::try_from(r.id).unwrap_or_default(),
        title: r.title.into(),
        kind: r.kind.into(),
        meta: r.meta.into(),
        poster: Default::default(),
        has_poster: false,
        status: r.status.into(),
        status_text: r.status_text.into(),
        progress: r.progress.unwrap_or(-1.0),
        can_answer: r.can_answer,
        can_retry: r.can_retry,
        can_delete: r.can_delete,
        delete_note: r.delete_note.into(),
        busy: r.busy,
    }
}

/// Puts `rows` in the list. Rows that stay are kept, with the keyboard on
/// their buttons, and the arrow ring stays on its request.
fn show_rows(st: &AppState, rows: Vec<RequestRow>) {
    let list = st.get_requests_list();
    let ringed = usize::try_from(st.get_requests_ring()).ok().and_then(|i| list.row_data(i)).map(|r| r.id);
    let ring = ringed.and_then(|id| rows.iter().position(|r| r.id == id)).map_or(-1, |i| i as i32);
    match list.as_any().downcast_ref::<VecModel<RequestRow>>() {
        Some(m) if m.row_count() > 0 => merge(m, rows),
        _ => st.set_requests_list(model(rows)),
    }
    st.set_requests_ring(ring);
}

/// Changes `list` into `rows`, touching only what differs.
fn merge(list: &VecModel<RequestRow>, rows: Vec<RequestRow>) {
    let keep: HashSet<i32> = rows.iter().map(|r| r.id).collect();
    for i in (0..list.row_count()).rev() {
        if list.row_data(i).is_some_and(|r| !keep.contains(&r.id)) {
            list.remove(i);
        }
    }
    for (i, row) in rows.into_iter().enumerate() {
        match (i..list.row_count()).find(|&at| list.row_data(at).is_some_and(|r| r.id == row.id)) {
            Some(at) if at == i => {
                if list.row_data(i).as_ref() != Some(&row) {
                    list.set_row_data(i, row);
                }
            }
            Some(at) => {
                list.remove(at);
                list.insert(i, row);
            }
            None => list.insert(i, row),
        }
    }
}

/// Brings the tab up to date with what is loaded.
fn render(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let today = kuragari_core::dates::today();
    let old: HashMap<i32, RequestRow> = st.get_requests_list().iter().filter(|r| r.has_poster).map(|r| (r.id, r)).collect();
    let mut posters: Vec<(i32, String)> = Vec::new();
    let rows: Vec<RequestRow> = with(|l| l.rows(today))
        .into_iter()
        .map(|mut r| {
            let poster_url = r.poster_url.take();
            let mut row = to_row(r);
            if let Some(o) = old.get(&row.id) {
                row.poster = o.poster.clone();
                row.has_poster = true;
            } else if let Some(url) = poster_url {
                posters.push((row.id, url));
            }
            row
        })
        .collect();
    show_rows(&st, rows);
    with(|l| {
        st.set_requests_total(if l.is_loaded() { l.total() as i32 } else { -1 });
        st.set_requests_more(l.has_more());
        st.set_requests_loading(l.is_first_load());
        st.set_requests_others(l.has_others());
        st.set_requests_mine(l.only_mine());
    });
    for (id, url) in posters {
        let ui = app.ui.clone();
        app.images.load(url, move |img| {
            let Some(w) = ui.upgrade() else { return };
            let rows = w.global::<AppState>().get_requests_list();
            update_rows(&rows, |r| r.id == id && !r.has_poster, |r| {
                r.poster = img.clone();
                r.has_poster = true;
            });
        });
    }
}

/// Asks how many requests wait for this account's answer. Quietly: without
/// an answer, what was known stays.
pub fn count(app: &AppRef) {
    let Some(c) = crate::requests::seerr_client() else { return };
    let generation = COUNT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    app.spawn(async move { waiting(&c).await }, move |w, result| match result {
        Ok(n) if COUNT_GEN.load(Ordering::SeqCst) == generation => {
            w.global::<AppState>().set_requests_waiting(i32::try_from(n).unwrap_or(i32::MAX));
        }
        Ok(_) => {}
        Err(e) => log::info!("counting seerr requests: {e}"),
    });
}

// ----- Loading -----------------------------------------------------------------------------

/// Reads the list again, as far as it was read, or its next page.
fn load(app: &AppRef, w: &AppWindow, more: bool) {
    let Some(c) = crate::requests::seerr_client() else { return };
    let by_itself = again::begin(app, Part::Requests);
    let what = with(|l| l.start(more));
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if !by_itself {
        w.global::<AppState>().set_requests_more_failed(false);
        render(app, w);
    }
    let app2 = app.clone();
    app.spawn(async move { fetch(&c, what).await }, move |w, result| {
        if GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let st = w.global::<AppState>();
        let missed = result.as_ref().err().and_then(Passes::again);
        again::settle(&app2, Part::Requests, missed, move |app, w| {
            // On another tab: this one loads when it shows.
            if GEN.load(Ordering::SeqCst) == generation && on_screen(w) {
                load(app, w, more);
            }
        });
        match result {
            Ok((user, page)) => {
                late::answered(About::Requests);
                st.set_requests_error("".into());
                st.set_requests_more_failed(false);
                with(|l| l.arrived(what, user, page));
                render(&app2, w);
                st.set_requests_loads(st.get_requests_loads().wrapping_add(1));
                load_titles(&app2);
                count(&app2);
            }
            Err(e) => {
                log::warn!("seerr requests: {e}");
                with(List::failed);
                if more {
                    st.set_requests_more_failed(true);
                } else {
                    let message = format!("{}.", crate::library::capitalize(&crate::requests::problem(&e)));
                    let message = said(&message, missed);
                    if st.get_requests_list().row_count() == 0 {
                        st.set_requests_error(message.into());
                    } else {
                        late::text(w, About::Requests, message, |w, text| w.global::<AppState>().set_requests_error(text.into()));
                    }
                }
                render(&app2, w);
                st.set_requests_loads(st.get_requests_loads().wrapping_add(1));
            }
        }
    });
}

fn load_titles(app: &AppRef) {
    let Some(c) = crate::requests::seerr_client() else { return };
    let (unread, _) = UNREAD.take();
    let wanted = with(|l| {
        l.read_again(&unread);
        l.wanted_titles()
    });
    if wanted.is_empty() {
        return;
    }
    again::begin(app, Part::RequestTitles);
    for key in wanted {
        let (c, app2) = (c.clone(), app.clone());
        let base = c.base_url().to_string();
        app.spawn(noting(async move { read_title(&c, key).await }), move |w, (title, missed)| {
            // Another Seerr since.
            if crate::requests::seerr_client().is_none_or(|c| c.base_url() != base) {
                return;
            }
            with(|l| l.title_arrived(key, title));
            render(&app2, w);
            if let Some(m) = missed {
                UNREAD.with_borrow_mut(|u| {
                    u.0.push(key);
                    u.1 = Some(u.1.map_or(m, |o| o.and(m)));
                });
            }
            // They are asked for one by one: the last one settles for all.
            if !with(|l| l.is_reading_titles()) {
                let missed = UNREAD.with_borrow(|u| u.1);
                again::settle(&app2, Part::RequestTitles, missed, |app, w| {
                    // On another tab: they are read when this one shows.
                    if on_screen(w) {
                        load_titles(app);
                    }
                });
            }
        });
    }
}

fn on_screen(w: &AppWindow) -> bool {
    let st = w.global::<AppState>();
    st.get_screen() == Screen::Downloads
        && st.get_downloads_tab() == crate::downloads::REQUESTS_TAB
}

/// The tab came on screen, or Downloads did.
pub fn shown(app: &AppRef, w: &AppWindow) {
    if with(|l| l.is_stale()) {
        load(app, w, false);
    } else {
        load_titles(app);
    }
}

/// A request was made or changed here: what is on screen is out of date.
pub fn changed(app: &AppRef, w: &AppWindow) {
    if with(|l| l.is_used()) {
        load(app, w, false);
    } else {
        count(app);
    }
}

/// Seerr was connected, or left: nothing of the other account stays.
pub fn connection_changed(app: &AppRef, w: &AppWindow, enabled: bool) {
    GEN.fetch_add(1, Ordering::SeqCst);
    with(|l| *l = List::default());
    UNREAD.take();
    let st = w.global::<AppState>();
    st.set_requests_list(model(Vec::new()));
    late::over(About::Requests);
    st.set_requests_error("".into());
    st.set_requests_more_failed(false);
    COUNT_GEN.fetch_add(1, Ordering::SeqCst);
    st.set_requests_waiting(0);
    render(app, w);
    if enabled {
        if st.get_screen() == Screen::Downloads {
            load(app, w, false);
        } else {
            count(app);
        }
    }
    if !enabled && st.get_downloads_tab() == crate::downloads::REQUESTS_TAB {
        st.set_downloads_tab(0);
    }
}

// ----- Acting ------------------------------------------------------------------------------

fn act(app: &AppRef, w: &AppWindow, id: i32, action: &str) {
    let (Ok(id), Some(action)) = (u64::try_from(id), Action::parse(action)) else { return };
    let found = with(|l| {
        let r = l.get(id)?;
        Some((key_of(r), l.name_of(r).unwrap_or("this title").to_string()))
    });
    if let Some((key, name)) = found {
        change(app, w, id, key, name, action);
    }
}

/// Answers, sends again or deletes request `id`, which is for the title `key`
/// called `name`. False when it is being changed already.
pub fn change(app: &AppRef, w: &AppWindow, id: u64, key: Key, name: String, action: Action) -> bool {
    let Some(c) = crate::requests::seerr_client() else { return false };
    if !with(|l| l.begin(id)) {
        return false;
    }
    render(app, w);
    let app2 = app.clone();
    let base = c.base_url().to_string();
    app.spawn(async move { action.send(&c, id).await }, move |w, result| {
        if crate::requests::seerr_client().is_none_or(|c| c.base_url() != base) {
            return;
        }
        with(|l| l.end(id));
        match result {
            Ok(()) => {
                with(|l| l.apply(id, action));
                crate::calendar::changed();
                match action {
                    Action::Approve => app2.toast_about(MessageGroup::Requests, format!("Approved {name}")),
                    Action::Decline => app2.toast_info_about(MessageGroup::Requests, format!("Declined {name}")),
                    Action::Retry => app2.toast_about(MessageGroup::Requests, format!("Sent {name} to {} again", arr(key.0))),
                    Action::Delete => app2.toast_about(MessageGroup::Requests, format!("Deleted the request for {name}")),
                }
            }
            Err(e) => {
                if matches!(e, Error::NotFound(_)) {
                    with(|l| l.apply(id, Action::Delete));
                    crate::calendar::changed();
                }
                match overtaken(&e, action, &name) {
                    Some(message) => app2.toast_info(message),
                    None => {
                        log::warn!("seerr request {id}, {action:?}: {e}");
                        app2.toast(format!("Couldn't {} the request for {name}: {}.", action.verb(), refusal(&e)), true);
                    }
                }
            }
        }
        // Also after a failure: the row may offer what no longer works.
        changed(&app2, w);
        crate::requests::title_changed(&app2, key.0, key.1);
        crate::requests::reload_sheet(&app2, w, key);
    });
    true
}

/// Whether request `id` is being changed.
pub fn is_changing(id: u64) -> bool {
    with(|l| l.is_changing(id))
}

// ----- Opening -----------------------------------------------------------------------------

/// Its page in the library, or `None` when it isn't there.
async fn find(app: &AppRef, r: &MediaRequest) -> Option<(String, &'static str)> {
    let jf = app.jf()?;
    let (item_kind, kind) = match r.media_type {
        MediaType::Movie => (ItemKind::Movie, "movie"),
        MediaType::Tv => (ItemKind::Series, "series"),
    };
    if let Some(id) = named_item(&jf, r).await {
        return Some((id, kind));
    }
    let library = crate::anime_match::library(&jf).await.ok()?;
    library.by_tmdb(item_kind, r.tmdb_id).map(|i| (i.id.clone(), kind))
}

fn open(app: &AppRef, id: i32) {
    let Some(r) = u64::try_from(id).ok().and_then(|id| with(|l| l.get(id).cloned())) else { return };
    let generation = OPEN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let (app2, app3) = (app.clone(), app.clone());
    let page = format!("{}:{}", if r.media_type == MediaType::Movie { "movie" } else { "tv" }, r.tmdb_id);
    app.spawn(
        async move { tokio::time::timeout(FIND_TIMEOUT, find(&app2, &r)).await.ok().flatten() },
        move |w, found| {
            // Another click, or gone elsewhere meanwhile.
            let st = w.global::<AppState>();
            if OPEN_GEN.load(Ordering::SeqCst) != generation || !on_screen(w) {
                return;
            }
            match found {
                Some((id, kind)) => st.invoke_open_item(id.into(), kind.into()),
                None => crate::titles::open(&app3, w, &page),
            }
        },
    );
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    macro_rules! on {
        ($setter:ident, |$app:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let a = app.clone();
            st.$setter(move |$($arg),*| {
                let $app = &a;
                let Some($w) = a.ui.upgrade() else { return };
                let $w = &$w;
                $body
            });
        }};
    }
    on!(on_requests_shown, |app, w| shown(app, w));
    on!(on_requests_refresh, |app, w| {
        late::asked(About::Requests);
        load(app, w, false)
    });
    on!(on_requests_load_more, |app, w| {
        if with(|l| l.can_load_more()) {
            load(app, w, true);
        }
    });
    on!(on_requests_only_mine, |app, w, mine| {
        with(|l| l.set_only_mine(mine));
        late::over(About::Requests);
        late::asked(About::Requests);
        w.global::<AppState>().set_requests_error("".into());
        load(app, w, false);
    });
    on!(on_requests_open, |app, _w, id| open(app, id));
    on!(on_requests_act, |app, w, id, action| act(app, w, id, &action));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_changes_in_place() {
        let row = |id: i32, status: &str| RequestRow { id, status: status.into(), ..RequestRow::default() };
        let list = VecModel::from(vec![row(9, "waiting"), row(8, "a"), row(7, "a"), row(6, "a")]);
        // A new one on top, one answered, one gone, two the other way round
        // and an older page.
        let want = vec![row(10, "waiting"), row(9, "approved"), row(6, "a"), row(7, "a"), row(5, "a")];
        merge(&list, want.clone());
        assert_eq!(list.iter().collect::<Vec<_>>(), want);
        merge(&list, Vec::new());
        assert_eq!(list.row_count(), 0);
    }
}
