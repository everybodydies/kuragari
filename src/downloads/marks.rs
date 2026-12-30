//! Watched marks made elsewhere in the app, while downloads must not react to
//! them yet ([`Hold`]).

use std::borrow::Cow;

use super::*;

thread_local! {
    /// What was marked by hand of the downloads that haven't heard of it yet
    /// ([`Hold`]), by their ids (UI thread).
    static MARKED: RefCell<HashMap<String, Mark>> = RefCell::default();
}

/// How a download shows until it hears of a mark.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    played: bool,
    /// Who made it.
    by: Option<Account>,
    /// The download then: whether it was watched, and when last.
    was: (bool, Option<String>),
}

impl Mark {
    fn new(e: &Entry, played: bool, by: Option<Account>) -> Mark {
        Mark { played, by, was: (e.played, e.last_played.clone()) }
    }

    /// Whether `e` hasn't changed since, neither by this nor by itself.
    fn holds(&self, e: &Entry) -> bool {
        e.played != self.played && (e.played, &e.last_played) == (self.was.0, &self.was.1)
    }
}

fn viewer() -> Option<Account> {
    mgr().and_then(|m| account(&m.app))
}

/// Shows the downloads that are any of `ids` as marked until they hear of it.
/// Returns the marks from before, for [`show_as_before`].
pub fn show_marked(w: &AppWindow, ids: &[String], played: bool) -> Vec<(String, Option<Mark>)> {
    let by = viewer();
    let of_it = |e: &&Entry| !of_another(e, by.as_ref()) && ids.iter().any(|id| e.has_version(id));
    let found: Vec<(String, Mark)> =
        with_entries(|es| es.iter().filter(of_it).map(|e| (e.id.clone(), Mark::new(e, played, by.clone()))).collect()).unwrap_or_default();
    if found.is_empty() {
        return Vec::new();
    }
    let before = MARKED.with_borrow_mut(|marked| found.into_iter().map(|(id, mark)| (id.clone(), marked.insert(id, mark))).collect());
    show_marks(w);
    before
}

/// Takes [`show_marked`] back.
pub fn show_as_before(w: &AppWindow, before: Vec<(String, Option<Mark>)>) {
    if before.is_empty() {
        return;
    }
    MARKED.with_borrow_mut(|marked| {
        for (id, mark) in before {
            match mark {
                Some(mark) => drop(marked.insert(id, mark)),
                None => drop(marked.remove(&id)),
            }
        }
    });
    show_marks(w);
}

/// Shows the downloads `is` picks as they are again.
pub fn show_unmarked(w: &AppWindow, is: impl Fn(&Entry) -> bool) {
    if MARKED.with_borrow(HashMap::is_empty) {
        return;
    }
    let ids: HashSet<String> = with_entries(|es| es.iter().filter(|e| is(e)).map(|e| e.id.clone()).collect()).unwrap_or_default();
    MARKED.with_borrow_mut(|marked| marked.retain(|id, _| !ids.contains(id)));
    show_marks(w);
}

/// Brings what shows downloads as marked up to date.
fn show_marks(w: &AppWindow) {
    fill_show(w);
    if let Some(m) = mgr() {
        fill_groups(&m.app, w, &visible_entries());
        show_selection(w);
    }
}

/// Puts the marks they haven't heard of on `list`, the downloads: on a copy, if there
/// are any.
pub(super) fn with_marks<'a>(list: impl Into<Cow<'a, [Entry]>>) -> Cow<'a, [Entry]> {
    let mut list = list.into();
    if MARKED.with_borrow(HashMap::is_empty) {
        return list;
    }
    let viewer = viewer();
    MARKED.with_borrow(|marked| {
        for e in list.to_mut() {
            if let Some(mark) = marked.get(&e.id).filter(|mark| mark.by == viewer && mark.holds(e)) {
                (e.played, e.position_ticks) = (mark.played, 0);
            }
        }
    });
    list
}

/// Forgets the marks that `list`, the downloads, have heard of, and those of
/// another account.
pub(super) fn forget_heard(list: &[Entry]) {
    if MARKED.with_borrow(HashMap::is_empty) {
        return;
    }
    let viewer = viewer();
    MARKED.with_borrow_mut(|marked| marked.retain(|id, mark| mark.by == viewer && list.iter().any(|e| e.id == *id && mark.holds(e))));
}

/// A rewatch started: downloads of these episodes start over with it.
/// Returns how they were, for [`rewatched`].
pub fn unwatch(app: &AppRef, ids: &[String]) -> Vec<Before> {
    let Some(acct) = account(app) else { return Vec::new() };
    let was = downloads().map(|d| d.unwatch(ids, &acct)).unwrap_or_default();
    save(app);
    if was.iter().any(|b| b.watched.is_some()) {
        finished::watching_again(app);
    }
    was
}

/// A mark changed some of them.
pub fn save_and_show(app: &AppRef) {
    save(app);
    let app2 = app.clone();
    app.on_ui(move |w| refresh_ui(&app2, w));
}

/// These titles, seasons or series were marked by hand (see
/// [`Downloads::drop_unsent`]).
pub fn drop_unsent(app: &AppRef, ids: &[String], played: bool) -> Dropped {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return Dropped::default() };
    let dropped = list.drop_unsent(ids, played, &acct);
    if !dropped.is_empty() {
        save(app);
    }
    dropped
}

/// `id` was taken out of Continue Watching (see [`Downloads::drop_place`]).
pub fn drop_place(app: &AppRef, id: &str) -> Dropped {
    let (Some(acct), Some(list)) = (account(app), downloads()) else { return Dropped::default() };
    let dropped = list.drop_place(id, &acct);
    save(app);
    dropped
}

/// The mark of these was undone.
pub fn unsent_again(app: &AppRef, dropped: &Dropped, undone: impl Fn(&str) -> bool) {
    if let Some(list) = downloads().filter(|_| !dropped.is_empty()) {
        list.unsent_again(dropped, undone);
        save(app);
    }
}

/// Shows whose downloads have to hear of a bulk mark, saved until they did:
/// `(account, series id, mark)`, the last to tell one mark from the next.
const MARKS_KEY: &str = "downloads_marks_waiting";
type MarkedShow = ((String, String), String, String);

fn with_marked_shows<T>(app: &AppRef, f: impl FnOnce(&mut Vec<MarkedShow>) -> T) -> Option<T> {
    /// Held from reading to writing.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().ok()?;
    let mut list: Vec<MarkedShow> = app.store.get(MARKS_KEY).ok()?.unwrap_or_default();
    let before = list.clone();
    let out = f(&mut list);
    if list != before
        && let Err(e) = app.store.set(MARKS_KEY, &list)
    {
        log::warn!("couldn't save the shows marked watched: {e}");
    }
    Some(out)
}

/// Tells the downloads of the shows noted by [`hold_marked`] what is watched now.
/// A show waits while a mark of it can still be undone, one of its
/// downloads plays (its file is in use), has progress to send or can come
/// back from the trash, or the server can't be reached.
pub(super) async fn take_marks(app: &AppRef) {
    // It would be cut off halfway.
    if app.quitting() {
        return;
    }
    let (Some(client), Some(acct), Some(downloads)) = (app.jf(), account(app), downloads()) else { return };
    let mine: Vec<MarkedShow> =
        with_marked_shows(app, |list| list.iter().filter(|(a, ..)| *a == acct).cloned().collect()).unwrap_or_default();
    for show in mine {
        let series = &show.1;
        let of_show = |e: &Entry| group_key(&e.item) == *series && e.belongs_to(&acct);
        let waits = || {
            let busy = |e: &Entry| of_show(e) && (downloads.is_playing(&e.id) || (e.pending_sync && !e.removed));
            is_held(series, &acct) || with_entries(|es| es.iter().any(busy)) == Some(true)
        };
        if waits() {
            continue;
        }
        let trashed = downloads.with_trash(|trash| trash.iter().any(|b| b.entries.iter().any(|t| of_show(&t.entry))));
        if trashed == Some(true) {
            continue;
        }
        if with_entries(|es| es.iter().any(of_show)) != Some(true) {
            with_marked_shows(app, |list| list.retain(|s| *s != show));
            continue;
        }
        let film = with_entries(|es| es.iter().any(|e| of_show(e) && e.item.kind != ItemKind::Episode)) == Some(true);
        let marked = match film {
            true => client.item(series).await.map(|i| vec![i]),
            false => crate::versions::episodes(&client, series, None).await,
        };
        let episodes = match marked {
            Ok(e) => e,
            // Gone from the server: nothing to hear.
            Err(jellyfin::Error::NotFound(_)) => Vec::new(),
            Err(e) => {
                log::debug!("watched marks of {series}: {e}");
                continue;
            }
        };
        // The server may add another copy of the show.
        if waits() || episodes.iter().any(|e| downloads.is_playing(&e.id)) {
            continue;
        }
        let mut watched = Vec::new();
        let changed = with_entries(|es| {
            let mut changed = false;
            for ep in &episodes {
                if let Some(ud) = &ep.user_data
                    && let Some(e) = own_entry(es, &ep.id, &acct)
                {
                    let (moved, newly) = downloads.take_watch(e, ud, watched_at());
                    changed |= moved;
                    if newly {
                        watched.push(ep);
                    }
                }
            }
            changed
        });
        if changed == Some(true) {
            save(app);
            app.on_ui({
                let app = app.clone();
                move |w| refresh_ui(&app, w)
            });
        }
        for ep in watched {
            finished::note(app, ep, false);
        }
        app.on_ui({
            let show = show.clone();
            // Marked again meanwhile, it waits for that one.
            move |w| {
                if !is_held(&show.1, &show.0) {
                    show_unmarked(w, |e| group_key(&e.item) == show.1);
                }
            }
        });
        // Only now, so quitting before this doesn't lose it. Marked again
        // meanwhile, it is another entry and stays.
        with_marked_shows(app, |list| list.retain(|s| *s != show));
    }
}

/// While it lives, the downloads of a show are left alone: neither what the
/// server says is watched nor a cleanup reaches them, as Undo couldn't
/// bring back a deleted file. Then [`take_marks`] catches up.
pub struct Hold(Vec<String>);

/// Taken before the first mark of `ids`: films, episodes, or seasons or shows
/// with all of their episodes. The shows are noted at once, so their
/// downloads hear of the marks even if Kuragari quits before the end. Holds
/// nothing when none of it is downloaded or gets downloaded by itself.
pub fn hold_marked(app: &AppRef, ids: &[String]) -> Hold {
    let shows = with_entries(|es| {
        let mut shows: Vec<String> = ids.iter().flat_map(|id| shows_marked(es, id)).collect();
        shows.sort_unstable();
        shows.dedup();
        shows
    });
    let mut shows = shows.unwrap_or_default();
    // One without downloads may be about to get some.
    let rules = rules();
    shows.extend(ids.iter().filter(|id| rules.get(*id).is_some_and(|r| r.sync > 0) && !shows.contains(id)).cloned().collect::<Vec<_>>());
    if let Some(acct) = account(app).filter(|_| !shows.is_empty()) {
        with_marked_shows(app, |list| {
            list.retain(|(a, s, _)| *a != acct || !shows.contains(s));
            list.extend(shows.iter().map(|s| (acct.clone(), s.clone(), uuid::Uuid::new_v4().to_string())));
        });
    }
    if let Some(d) = downloads() {
        d.hold(&shows);
    }
    Hold(shows)
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(d) = downloads() {
            d.release(&self.0);
        }
        // What waited for it.
        check_finished_soon();
    }
}

pub(super) fn is_held(series: &str, account: &Account) -> bool {
    downloads().is_some_and(|d| d.is_held(series, account))
}

/// A film is being watched again. The server still has it as watched, but no
/// cleanup takes its download until it has been seen to the end once more.
pub fn film_again(app: &AppRef, id: &str) {
    let Some(acct) = account(app) else { return };
    if with_entry(id, |e| e.belongs_to(&acct) && e.see_again(now_unix())) == Some(true) {
        save(app);
    }
}

/// Unwatched on the server since a rewatch began, and maybe partway through
/// already: their downloads aren't watched either, but keep their position.
pub fn not_watched(app: &AppRef, ids: &[String]) {
    let Some(acct) = account(app) else { return };
    let was = with_entries(|es| {
        let these = es.iter_mut().filter(|e| ids.contains(&e.id) && e.belongs_to(&acct));
        these.filter_map(Entry::watch_again).count()
    });
    save(app);
    if was.unwrap_or(0) > 0 {
        finished::watching_again(app);
    }
}

/// The rewatch was undone: those downloads are watched again.
pub fn rewatched<'a>(app: &AppRef, was: impl IntoIterator<Item = &'a Before>) {
    if let Some(list) = downloads() {
        list.rewatched(was);
    }
    save(app);
    check_finished_soon();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_shows_until_the_downloads_have_heard_of_it() {
        let entry = |id: &str, played| Entry { id: id.into(), played, position_ticks: 50, last_played: Some("then".into()), ..Entry::default() };
        let mut list = [entry("a", false), entry("b", true), entry("c", false), entry("d", true)];
        let mark = |e: &Entry| (e.id.clone(), Mark::new(e, !e.played, None));
        MARKED.set(list.iter().map(mark).collect());
        MARKED.with_borrow_mut(|marked| marked.get_mut("c").unwrap().by = Some(("s".into(), "them".into())));
        let shown = |list: &[Entry]| with_marks(list).iter().map(|e| (e.played, e.position_ticks)).collect::<Vec<_>>();
        assert_eq!(shown(&list), [(true, 0), (false, 0), (false, 50), (false, 0)]);
        // Heard of, and seen to its end again without the server.
        list[0].played = true;
        list[1].last_played = Some("now".into());
        assert_eq!(shown(&list)[..2], [(true, 50), (true, 50)]);
        forget_heard(&list);
        // Marked again elsewhere: nothing hides that.
        list[0].played = false;
        assert_eq!(shown(&list), [(false, 50), (true, 50), (false, 50), (false, 0)]);
        // Deleted meanwhile.
        forget_heard(&list[..3]);
        assert!(MARKED.with_borrow(HashMap::is_empty));
    }
}
