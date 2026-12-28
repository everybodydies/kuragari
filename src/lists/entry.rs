//! The list editor (`ui/entry-sheet.slint`): one title's entry on the
//! signed-in user's AniList or MyAnimeList, or on Simkl (`entry/simkl.rs`), read fresh when
//! it opens. Saving sends only the fields that were changed, so what another
//! device wrote meanwhile stays. While the service is down the editor shows
//! what was known last, and what is saved waits (`ListChange`).
//!
//! An anime that is on several services has one editor (`entry/both.rs`): the
//! form is AniList's, or MyAnimeList's without it, and what is changed in it
//! goes to the others too.
//!
//! The form and what is sent for it are shared with the iPhone app:
//! [`kuragari_core::list_entry`].

mod both;
mod part;
mod simkl;

pub(super) use both::twin;

use kuragari_core::again::{Again, Passes};
use kuragari_core::list_entry::simkl::Known;
use kuragari_core::list_entry::*;
use kuragari_core::lists::editor::{Source, *};
use trackers::anilist::{Entry, EntryMedia, FuzzyDate};

use kuragari_core::lists::editor::read_anime;
use part::Part;

use super::*;
use crate::tracking::{ListTitle, Service as Tracked};
use crate::{DateParts, Differing, EntryChoice, EntryForm};

/// Bumped when the editor opens, closes or reads again: an answer for an
/// earlier one no longer touches the fields.
static GEN: AtomicU64 = AtomicU64::new(0);
static OPEN: Mutex<Option<Open>> = Mutex::new(None);

struct Open {
    id: EntryId,
    /// Whose entry is in the form.
    own: Tracked,
    /// Its entry on AniList or MyAnimeList; `None` when it is on no list, or not read yet.
    entry_id: Option<u64>,
    /// What Simkl said about the title.
    simkl: Known,
    episodes: Option<u32>,
    source: Source,
    /// What picking a status filled in, to take back if another is picked.
    filled: Vec<Filled>,
    /// Its entries on the other services, when one editor changes all.
    beside: both::Sides,
}

// ----- The sheet -----------------------------------------------------------------------

/// For the calendar; what isn't known is 0.
fn parts(d: FuzzyDate) -> DateParts {
    DateParts { year: d.year.unwrap_or(0), month: d.month.unwrap_or(0) as i32, day: d.day.unwrap_or(0) as i32 }
}

fn today() -> String {
    kuragari_core::dates::today().to_string()
}

fn form(st: &AppState) -> Form {
    Form {
        status: st.get_entry_status(),
        score: st.get_entry_score(),
        progress: st.get_entry_progress().into(),
        repeat: st.get_entry_repeat().into(),
        started: st.get_entry_started().into(),
        finished: st.get_entry_finished().into(),
        notes: st.get_entry_notes().into(),
    }
}

fn set_form(st: &AppState, f: &Form) {
    st.set_entry_status(f.status);
    st.set_entry_score(f.score);
    st.set_entry_progress(f.progress.as_str().into());
    st.set_entry_repeat(f.repeat.as_str().into());
    st.set_entry_started(f.started.as_str().into());
    st.set_entry_finished(f.finished.as_str().into());
    st.set_entry_notes(f.notes.as_str().into());
}

/// What the service has.
fn was(st: &AppState) -> Form {
    form_from(st.get_entry_was())
}

fn form_from(f: EntryForm) -> Form {
    Form {
        status: f.status,
        score: f.score,
        progress: f.progress.into(),
        repeat: f.repeat.into(),
        started: f.started.into(),
        finished: f.finished.into(),
        notes: f.notes.into(),
    }
}

fn set_was(st: &AppState, f: &Form) {
    st.set_entry_was(EntryForm {
        status: f.status,
        score: f.score,
        progress: f.progress.as_str().into(),
        repeat: f.repeat.as_str().into(),
        started: f.started.as_str().into(),
        finished: f.finished.as_str().into(),
        notes: f.notes.as_str().into(),
    });
}

/// Fills the sheet: `there` is what the service has, or had last. A change
/// that still waits is shown as made.
fn start(st: &AppState, there: &Form, waiting: Option<&ListChange>, source: Source, service: Tracked) {
    let Start { was, now, listed, source } = start_from(there, waiting, source);
    st.set_entry_listed(listed);
    set_was(st, &was);
    set_form(st, &now);
    show_source(st, source, service);
    if let Ok(mut o) = OPEN.lock()
        && let Some(o) = o.as_mut()
    {
        o.source = source;
    }
}

fn show_source(st: &AppState, source: Source, service: Tracked) {
    st.set_entry_partial(source.unread);
    st.set_entry_waiting(source.waiting);
    st.set_entry_note(source.note(service).into());
}

fn close(w: &AppWindow) {
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut o) = OPEN.lock() {
        *o = None;
    }
    w.global::<AppState>().set_entry_open(false);
}

/// Signed out of `service`: nothing of the account stays open.
pub(super) fn clear(w: &AppWindow, service: Service) {
    if OPEN.lock().is_ok_and(|o| o.as_ref().is_some_and(|o| o.id.service() == service || o.beside.is_wanted())) {
        close(w);
    }
}

/// Opens the editor for the entry `id` names (as [`EntryId::card_id`]; ""
/// is the open page's title, on AniList if that has it).
fn open(app: &AppRef, w: &AppWindow, id: &str, title: &str) {
    let st = w.global::<AppState>();
    let id = if id.is_empty() {
        let ids: Vec<SharedString> = st.get_tracker_lines().iter().map(|l| l.id).filter(|id| !id.is_empty()).collect();
        ids.iter().find(|id| anilist_id(id).is_some()).or(ids.first()).cloned().unwrap_or_default()
    } else {
        id.into()
    };
    let card = id;
    let Some(id) = EntryId::parse(&card) else { return };
    let own = id.edited_on(&card);
    let (id, own, beside) = both::pair(app, id, own);
    if let Ok(mut o) = OPEN.lock() {
        *o = Some(Open { id, own, entry_id: None, simkl: Default::default(), episodes: None, source: Source::default(), filled: Vec::new(), beside });
    }
    offer(&st, id, own);
    st.set_entry_title(title.into());
    st.set_entry_facts(SharedString::new());
    st.set_entry_total(0);
    st.set_entry_listed(false);
    st.set_entry_busy(false);
    st.set_entry_error(SharedString::new());
    let blank = form_of(None);
    set_form(&st, &blank);
    set_was(&st, &blank);
    show_source(&st, Source::default(), own);
    both::reset(&st);
    read(app, w, id);
    st.set_entry_open(true);
}

/// The lists to pick from.
fn offer(st: &AppState, id: EntryId, own: Tracked) {
    let (statuses, movie) = match id {
        EntryId::AniList(_) => ((0..STATUSES.len() as i32).collect(), false),
        EntryId::Simkl(catalog, _) => {
            let movie = catalog == trackers::simkl::Catalog::Movie;
            (kuragari_core::list_entry::simkl::choices(movie), movie)
        }
    };
    st.set_entry_service(own.name().into());
    st.set_entry_url(id.url_on(own).into());
    st.set_entry_movie(movie);
    st.set_entry_choices(model(statuses.into_iter().map(|status| EntryChoice { status, name: status_name(status, own).into() }).collect()));
}

fn status_name(status: i32, service: Tracked) -> &'static str {
    match status {
        WATCHING => Bucket::Watching.name_on(service),
        PLANNING => Bucket::Planning.name_on(service),
        COMPLETED => Bucket::Completed.name_on(service),
        PAUSED => Bucket::Paused.name_on(service),
        DROPPED => Bucket::Dropped.name_on(service),
        _ => "Rewatching",
    }
}

/// The editor is open and couldn't be filled: reads it again when it is time.
fn read_again(app: &AppRef, id: EntryId, missed: Option<Again>) {
    let generation = GEN.load(Ordering::SeqCst);
    again::settle(app, again::Part::Entry, missed, move |app, w| {
        let st = w.global::<AppState>();
        if GEN.load(Ordering::SeqCst) == generation && st.get_entry_open() && !st.get_entry_load_error().is_empty() {
            read(app, w, id);
        }
    });
}

fn read(app: &AppRef, w: &AppWindow, id: EntryId) {
    let by_itself = again::begin(app, again::Part::Entry);
    if !by_itself {
        let st = w.global::<AppState>();
        st.set_entry_load_error(SharedString::new());
        st.set_entry_loading(true);
    }
    match id {
        EntryId::AniList(media_id) => {
            read_anilist(app, w, media_id);
            both::read(app, w, media_id);
        }
        EntryId::Simkl(catalog, id) => {
            let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
            let (app2, app3) = (app.clone(), app.clone());
            app.spawn(noting(async move { simkl::read(&app2, catalog, id).await }), move |w, (result, missed)| {
                if GEN.load(Ordering::SeqCst) != generation {
                    return;
                }
                let st = w.global::<AppState>();
                match result {
                    Ok(e) => {
                        st.set_entry_load_error(SharedString::new());
                        fill_simkl(&app3, w, e);
                    }
                    Err(e) => {
                        st.set_entry_load_error(said(&e, missed).into());
                        read_again(&app3, EntryId::Simkl(catalog, id), missed);
                    }
                }
                st.set_entry_loading(false);
            });
        }
    }
}

/// What Simkl has of the open title after a save that failed partway, under
/// what is typed; `None` when it couldn't be read.
fn now_known(w: &AppWindow, e: Option<simkl::Entry>) {
    let Ok(mut open) = OPEN.lock() else { return };
    let Some(o) = open.as_mut() else { return };
    if let Some(e) = e {
        let st = w.global::<AppState>();
        st.set_entry_total(e.known.markable() as i32);
        st.set_entry_listed(e.form.status >= 0);
        let typed = keep_typed(&was(&st), form(&st), &e.form);
        set_was(&st, &e.form);
        set_form(&st, &typed);
        o.simkl = e.known;
    }
    o.simkl.begun = true;
}

fn fill_simkl(app: &AppRef, w: &AppWindow, e: simkl::Entry) {
    let st = w.global::<AppState>();
    let EntryId::Simkl(catalog, id) = e.id else { return };
    let out = e.out as i32;
    offer(&st, e.id, Tracked::Simkl);
    if !e.title.is_empty() {
        st.set_entry_title(e.title.into());
    }
    st.set_entry_facts(e.facts.into());
    st.set_entry_total(out);
    let waiting = crate::tracking::waiting_simkl_change(&app.store, catalog, id);
    start(&st, &e.form, waiting.as_ref(), Source { down: e.down, unread: e.down, waiting: false }, Tracked::Simkl);
    if let Ok(mut o) = OPEN.lock()
        && let Some(o) = o.as_mut()
    {
        o.id = e.id;
        o.episodes = u32::try_from(out).ok();
        o.simkl = e.known;
    }
}

fn read_anilist(app: &AppRef, w: &AppWindow, media_id: u64) {
    let st = w.global::<AppState>();
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let own = own();
    let Some(client) = crate::tracking::anime_client(own) else {
        st.set_entry_loading(false);
        st.set_entry_load_error(connect(own).into());
        return;
    };
    let app2 = app.clone();
    app.spawn(async move { read_anime(&client, own, media_id).await }, move |w, (own, result)| {
        if GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let st = w.global::<AppState>();
        match result {
            Ok(m) => {
                st.set_entry_load_error(SharedString::new());
                if let Ok(mut o) = OPEN.lock()
                    && let Some(o) = o.as_mut()
                {
                    o.own = own;
                }
                offer(&st, EntryId::AniList(media_id), own);
                fill(&app2, w, &m);
            }
            Err(e) if e.is_retryable() && fill_last_known(&app2, w, media_id) => {
                st.set_entry_load_error(SharedString::new());
                log::info!("{} entry {media_id}: {e}", own.name());
            }
            Err(e) => {
                let missed = e.again();
                st.set_entry_load_error(said(&kuragari_core::lists::tracker_error(own, &e, THIS_DEVICE), missed).into());
                read_again(&app2, EntryId::AniList(media_id), missed);
            }
        }
        w.global::<AppState>().set_entry_loading(false);
        both::settle(w);
    });
}

/// Whose entry is in the form.
fn own() -> Tracked {
    OPEN.lock().ok().and_then(|o| Some(o.as_ref()?.own)).unwrap_or(Tracked::AniList)
}

/// While its service is down: what the lists said when they were last read.
/// False when they weren't.
fn fill_last_known(app: &AppRef, w: &AppWindow, media_id: u64) -> bool {
    let own = own();
    // They show AniList's entry, not one opened beside it.
    let shown = own == EntryId::AniList(media_id).named_on();
    let known = ANILIST.state.lock().ok().filter(|_| shown).and_then(|s| {
        let rows = &s.as_ref()?.rows;
        Some(rows.iter().find(|r| r.entry == EntryId::AniList(media_id)).map(|r| (last_form(r), r.episodes, r.title.clone())))
    });
    let waiting = crate::tracking::waiting_anilist_change(&app.store, own, media_id);
    let (there, episodes, title) = match known {
        Some(Some((form, episodes, title))) => (form, episodes, Some(title)),
        // On no list, or the change that waits says what it was.
        Some(None) => (form_of(None), None, None),
        None if waiting.is_some() => (form_of(None), None, None),
        None => return false,
    };
    let st = w.global::<AppState>();
    if let Ok(mut o) = OPEN.lock()
        && let Some(o) = o.as_mut()
    {
        o.episodes = episodes;
    }
    if let Some(title) = title {
        st.set_entry_title(title.into());
    }
    st.set_entry_total(episodes.unwrap_or(0) as i32);
    start(&st, &there, waiting.as_ref(), Source { down: true, unread: true, waiting: false }, own);
    true
}

fn fill(app: &AppRef, w: &AppWindow, m: &EntryMedia) {
    let st = w.global::<AppState>();
    if let Ok(mut o) = OPEN.lock()
        && let Some(o) = o.as_mut()
    {
        o.entry_id = m.entry.as_ref().map(|e| e.id);
        o.episodes = m.episodes;
    }
    // AniList's own title says which season this is.
    if let Some(t) = m.title.display() {
        st.set_entry_title(t.into());
    }
    st.set_entry_facts(anilist_facts(m).into());
    st.set_entry_total(m.episodes.unwrap_or(0) as i32);
    let own = own();
    let waiting = crate::tracking::waiting_anilist_change(&app.store, own, m.id);
    start(&st, &form_of(m.entry.as_ref()), waiting.as_ref(), Source::default(), own);
}

struct Ready {
    id: EntryId,
    own: Tracked,
    entry_id: Option<u64>,
    episodes: Option<u32>,
    simkl: Known,
    source: Source,
}

/// What saving or removing goes by, if the sheet is ready for it.
fn current(st: &AppState) -> Option<Ready> {
    if !st.get_entry_open() || st.get_entry_busy() || st.get_entry_loading() || !st.get_entry_load_error().is_empty() {
        return None;
    }
    OPEN.lock().ok()?.as_ref().map(|o| Ready { id: o.id, own: o.own, entry_id: o.entry_id, episodes: o.episodes, simkl: o.simkl.clone(), source: o.source })
}

/// A change as it waits if the service can't take it.
struct Later {
    title: ListTitle,
    change: ListChange,
    /// Shows it as made, everywhere the title is.
    show: Box<dyn FnOnce(&AppRef, &AppWindow) + Send>,
}

impl Later {
    /// `now`: `None` takes it off.
    fn new(title: ListTitle, was: Form, now: Option<Form>, source: Source, show: impl FnOnce(&AppRef, &AppWindow) + Send + 'static) -> Later {
        Later { title, change: ListChange { was, now, unread: source.unread, at: store::unix_now() }, show: Box::new(show) }
    }

    /// Counts as `part` gone, unless the change can't be kept.
    fn keep(self, app: &AppRef, w: &AppWindow, service: Tracked, part: Part) {
        let name = part.title().to_owned();
        match crate::tracking::change_later(app, self.title, &name, self.change) {
            Ok(()) => {
                (self.show)(app, w);
                part.went(app, w, service, Did::waits(service, &name));
            }
            Err(e) => part.refused(app, w, service, e),
        }
    }
}

fn save(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(Ready { id, own, entry_id, episodes, simkl: known, source }) = current(&st) else { return };
    let EntryId::AniList(media_id) = id else { return simkl::save(app, w, id, known, episodes, source) };
    let (was, now) = (was(&st), form(&st));
    let edit = match diff(&was, &now, episodes) {
        Ok(e) => e,
        Err(why) => {
            st.set_entry_error(why.into());
            return;
        }
    };
    let part = Part::own(&st, both::save(&was, &now));
    if edit.is_empty() {
        if source.waiting {
            take_back(app, w, own, media_id, &was, episodes, source);
        }
        // Only the others change.
        return part.next(app, w);
    }
    let score = edit.score.map(|s| Some(s).filter(|s| *s > 0));
    let standing = standing_of(&now);
    let later = Later::new(ListTitle::anime(own, media_id), was, Some(now), source, move |app, w| {
        show_anilist(app, w, own, media_id, score, standing, episodes);
    });
    if source.down {
        later.keep(app, w, own, part);
        return;
    }
    let Some(client) = crate::tracking::anime_client(own) else {
        return part.refused(app, w, own, connect(own).into());
    };
    send(
        app,
        w,
        own,
        later,
        part,
        async move {
            // Watching an episode may have added it since: what the sheet
            // starts from isn't what is there.
            if entry_id.is_none() && client.entry(media_id).await?.entry.is_some() {
                return Err(trackers::Error::InvalidInput(ADDED_SINCE.into()));
            }
            client.save_entry(media_id, entry_id, &edit).await
        },
        move |app, w, entry: Entry, part| {
            let status = entry.status.unwrap_or(ListStatus::Planning);
            crate::tracking::anilist_edited(app, own, &entry.summary(media_id));
            changed(app, w, own, media_id, score, Some((status, entry.progress.unwrap_or(0))), episodes);
            let did = Did::saved(own, part.title(), entry_id.is_some(), status);
            part.went(app, w, own, did);
        },
    );
}

/// The change that waited isn't wanted after all: the title is as it `was`.
fn take_back(app: &AppRef, w: &AppWindow, own: Tracked, media_id: u64, was: &Form, episodes: Option<u32>, source: Source) {
    let waiting = crate::tracking::waiting_anilist_change(&app.store, own, media_id);
    crate::tracking::drop_anilist_change(app, own, media_id);
    let known = show_anilist(app, w, own, media_id, waiting.filter(rescored).map(|_| score_of(was)), standing_of(was), episodes);
    // A row taken off comes back with the lists.
    if known && !source.down {
        super::load(app, w, Service::AniList, false);
    }
}

fn remove(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(Ready { id, own, entry_id, episodes, simkl: known, source }) = current(&st) else { return };
    let EntryId::AniList(media_id) = id else { return simkl::remove(app, w, id, known, source) };
    let part = Part::own(&st, both::remove());
    if was(&st).status < 0 {
        // It never got there, or is on another service's list only.
        if source.waiting {
            take_back(app, w, own, media_id, &was(&st), episodes, source);
        }
        return part.next(app, w);
    }
    let later = Later::new(ListTitle::anime(own, media_id), was(&st), None, source, move |app, w| {
        show_anilist(app, w, own, media_id, Some(None), None, episodes);
    });
    if source.down {
        later.keep(app, w, own, part);
        return;
    }
    let Some(entry_id) = entry_id else { return };
    let Some(client) = crate::tracking::anime_client(own) else {
        return part.refused(app, w, own, connect(own).into());
    };
    send(app, w, own, later, part, async move { client.delete_entry(entry_id).await }, move |app, w, (), part| {
        crate::tracking::anilist_removed(app, own, media_id);
        changed(app, w, own, media_id, Some(None), None, episodes);
        let did = Did::removed(part.title());
        part.went(app, w, own, did);
    });
}

/// Runs a change with the sheet busy, as one `part` of a save. When the
/// service is down it waits.
fn send<T: Send + 'static>(
    app: &AppRef,
    w: &AppWindow,
    service: Tracked,
    later: Later,
    part: Part,
    change: impl Future<Output = trackers::Result<T>> + Send + 'static,
    done: impl FnOnce(&AppRef, &AppWindow, T, Part) + Send + 'static,
) {
    part.begins(w);
    let app2 = app.clone();
    app.spawn(change, move |w, result| {
        let connected = crate::tracking::connected_services().has(service);
        match result {
            // Signed out meanwhile: nothing shows it any more.
            Ok(_) if !connected => part.gone(&app2, w),
            Ok(v) => done(&app2, w, v, part),
            Err(e) if e.is_retryable() => {
                log::info!("a change on {} waits: {e}", service.name());
                if connected { later.keep(&app2, w, service, part) } else { part.gone(&app2, w) }
            }
            Err(e) => part.refused(&app2, w, service, refusal(service, &e, THIS_DEVICE)),
        }
    });
}

/// Everything showing the title follows, and asks its service again. See
/// [`show_anilist`].
fn changed(app: &AppRef, w: &AppWindow, own: Tracked, media_id: u64, score: Option<Option<u8>>, now: Option<(ListStatus, u32)>, episodes: Option<u32>) {
    let known = show_anilist(app, w, own, media_id, score, now, episodes);
    // A lookup under way may have read the entry before this.
    crate::extras::trackers_changed(app, w);
    if known {
        super::load(app, w, Service::AniList, false);
    }
}

/// Shows a change everywhere the title is. `now`: its status and episodes
/// watched, `None` when it was taken off. Whether the lists were loaded.
fn show_anilist(
    app: &AppRef,
    w: &AppWindow,
    own: Tracked,
    media_id: u64,
    score: Option<Option<u8>>,
    now: Option<(ListStatus, u32)>,
    episodes: Option<u32>,
) -> bool {
    let id = EntryId::AniList(media_id);
    if let Some(score) = score {
        crate::tracking::anilist_scored(app, own, media_id, score);
        crate::ratings::anime_scored(w, own, media_id, score);
    }
    let (state, label) = crate::tracking::anilist_standing(now.map(|n| Some(n.0)), now.map(|n| n.1), episodes);
    let line = crate::tracking::StatusLine { service: own.name(), state, label, score, ..Default::default() };
    if own != id.named_on() {
        // The lists show AniList's.
        crate::everywhere::standing(w, id, &line);
        return Service::AniList.lists().loaded();
    }
    let now = now.map(|(status, progress)| OnList { bucket: Bucket::of(status), rewatching: status == ListStatus::Repeating, progress });
    crate::everywhere::listed(app, w, id, now, &line)
}

pub(super) fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    st.on_entry_service_of(|id| EntryId::parse(&id).map(|e| e.edited_on(&id).name()).unwrap_or_default().into());
    st.on_entry_date_ok(|text| parse_date(&text).is_some());
    {
        let app = app.clone();
        st.on_entry_edit(move |id, title| {
            if let Some(w) = app.ui.upgrade() {
                open(&app, &w, &id, &title);
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_entry_pick_status(move |status| {
            let Some(w) = ui.upgrade() else { return };
            let st = w.global::<AppState>();
            let Ok(mut o) = OPEN.lock() else { return };
            let Some(o) = o.as_mut() else { return };
            let mut f = form(&st);
            let today = today();
            let was = was(&st).status;
            match o.id {
                EntryId::AniList(_) => pick_status(&mut f, was, status, o.episodes, Some(&today), &today, &mut o.filled),
                EntryId::Simkl(..) => {
                    let now = kuragari_core::dates::today();
                    let day = if o.source.down { Some(now) } else { o.simkl.finish_day(now) };
                    let finished = day.map(|d| d.to_string()).unwrap_or_default();
                    pick_status(&mut f, was, status, o.episodes, None, &finished, &mut o.filled);
                }
            }
            set_form(&st, &f);
        });
    }
    {
        let ui = app.ui.clone();
        st.on_entry_step(move |field, by| {
            let Some(w) = ui.upgrade() else { return };
            let st = w.global::<AppState>();
            if field == "progress" {
                st.set_entry_progress(step(&st.get_entry_progress(), by, st.get_entry_total()).into());
            } else {
                st.set_entry_repeat(step(&st.get_entry_repeat(), by, 0).into());
            }
        });
    }
    both::init(app, w);
    st.on_entry_date_parts(|text| parts(parse_date(&text).unwrap_or_default()));
    st.on_entry_today(|| parts(parse_date(&today()).unwrap_or_default()));
    {
        let app = app.clone();
        st.on_entry_save(move || {
            if let Some(w) = app.ui.upgrade() {
                save(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_entry_remove(move || {
            if let Some(w) = app.ui.upgrade() {
                remove(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_entry_retry(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let id = OPEN.lock().ok().and_then(|o| o.as_ref().map(|o| o.id));
            if let Some(id) = id {
                read(&app, &w, id);
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_entry_close(move || {
            if let Some(w) = ui.upgrade() {
                close(&w);
            }
        });
    }
}

