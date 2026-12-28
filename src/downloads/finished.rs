//! "Delete when completed" without Simkl or AniList: Jellyfin's watched
//! state says when a show or season is done, and the app asks before it
//! deletes anything (the card in ui/finished-card.slint).
//!
//! [`note`] remembers a season in which something was just watched, here
//! or on another device. The sync worker's [`pass`] then looks at the whole
//! show on the server: a show that has ended and is fully watched is asked
//! about as a whole, a show still running by season, once the season is
//! over. A season that may still get episodes waits. Notes are saved until the question is
//! answered, so one that couldn't be asked (offline, or Kuragari closed)
//! comes back.
//!
//! With a tracker connected none of this runs: a rating there is the yes
//! (see `finished_pass`).

use super::*;

use std::collections::BTreeSet;

const WAITING_KEY: &str = "downloads_finished_waiting";
/// Whether the last pass was asking (`true`), so a start after a change made
/// just before quitting still catches up. Missing: it wasn't.
const ASKING_KEY: &str = "downloads_finished_asking";
static WAITING: Mutex<Vec<Waiting>> = Mutex::new(Vec::new());
/// What the card shows. Only touched on the UI thread, together with the card.
static ASK: Mutex<Option<Ask>> = Mutex::new(None);
/// Bumped by each answer, so a pass that began before it changes nothing.
static ANSWERS: AtomicU64 = AtomicU64::new(0);
/// The last pass asked: not switched off, and no tracker connected.
static ASKING: AtomicBool = AtomicBool::new(false);
pub(super) fn init(app: &AppRef) {
    ASKING.store(matches!(app.store.get(ASKING_KEY), Ok(Some(true))), Ordering::SeqCst);
    match app.store.get::<Vec<Waiting>>(WAITING_KEY) {
        Ok(Some(list)) => {
            if let Ok(mut w) = WAITING.lock() {
                *w = list;
            }
        }
        Ok(None) => {}
        Err(e) => log::warn!("couldn't read the finished shows to ask about: {e}"),
    }
}

/// Changes the waiting list and saves it.
fn with_waiting<T>(app: &AppRef, f: impl FnOnce(&mut Vec<Waiting>) -> T) -> Option<T> {
    // Saved under the lock, so writes land in order.
    let mut list = WAITING.lock().ok()?;
    let before = list.clone();
    let out = f(&mut list);
    if *list != before
        && let Err(e) = app.store.set(WAITING_KEY, &*list)
    {
        log::warn!("couldn't save the finished shows to ask about: {e}");
    }
    Some(out)
}

/// Notes whether this pass asks; returns whether the last one did.
fn set_asking(app: &AppRef, on: bool) -> bool {
    let was = ASKING.swap(on, Ordering::SeqCst);
    if was != on
        && let Err(e) = app.store.set(ASKING_KEY, &on)
    {
        log::warn!("couldn't save whether finished shows are asked about: {e}");
    }
    was
}

/// Looks again once an Undo offered now has run out, so what it takes back
/// isn't acted on (the cleanup deletes for good).
pub fn check_after_undo(app: &AppRef) {
    app.rt.spawn(async {
        tokio::time::sleep(crate::app::UNDO_WINDOW + Duration::from_secs(1)).await;
        check_finished_soon();
    });
}

/// Whether finished shows are asked about: switched on, and no tracker
/// whose rating decides instead.
fn asks() -> bool {
    crate::prefs::get().delete_when_rated && crate::tracking::any_connected() == Some(false)
}

/// An episode was finished here just now (before anything else is told).
pub fn mark_now(id: &str) {
    if let Some(d) = downloads() {
        d.finished_now(id);
    }
}

/// Something was marked unwatched by hand: believe the server at once.
pub fn unmark_now() {
    forget_now();
    check_finished_soon();
}

/// [`unmark_now`] while Undo is still offered: looks at nothing yet.
pub fn forget_now() {
    if let Some(d) = downloads() {
        d.forget_finished_now();
    }
}

/// A rewatch started. The question goes at once, but what it was about is
/// kept and nothing is checked: Undo is still offered, and brings it back.
pub fn watching_again(app: &AppRef) {
    forget_now();
    app.on_ui(take_down);
}

/// The list of downloads changed: look again if some the question is about
/// have gone.
pub(super) fn downloads_changed(list: &[Entry]) {
    let gone = ASK.lock().is_ok_and(|a| a.as_ref().is_some_and(|a| a.ids.iter().any(|id| !list.iter().any(|e| e.id == *id))));
    if gone {
        check_finished_soon();
    }
}

/// An episode was watched to the end, here or (as the server says) on
/// another device. `again`: it had been watched before.
pub fn note(app: &AppRef, item: &Item, again: bool) {
    if remember(app, item, again) {
        check_finished_soon();
    }
}

fn remember(app: &AppRef, item: &Item, again: bool) -> bool {
    if item.kind != ItemKind::Episode || item.series_id.is_none() || !asks() {
        return false;
    }
    let Some(account) = account(app) else { return false };
    let title = item.series_name.clone().unwrap_or_default();
    let noted = Noted { season: season_of(item), episode: item.id.clone(), again };
    with_waiting(app, |list| note_season(list, account, group_key(item), title, noted));
    true
}

/// Switched on, or the last tracker disconnected: ask about what is
/// finished already.
fn note_all(app: &AppRef, account: &(String, String)) {
    let shows = with_entries(|es| watched_shows(es, account)).unwrap_or_default();
    with_waiting(app, |list| note_shows(list, account, shows));
}

/// Brings the watched state of downloaded shows up to date from the server
/// and notes what was watched elsewhere. Auto-downloaded shows are skipped:
/// `sync_shows` has just done those. `None`: the server can't be reached.
async fn refresh(app: &AppRef, client: &jellyfin::Client, acct: &(String, String)) -> Option<HashMap<String, Vec<Item>>> {
    let rules = rules();
    let read = watching::just_read();
    let keys: BTreeSet<String> = with_entries(|es| {
        es.iter()
            .filter(|e| e.item.kind == ItemKind::Episode && e.state == State::Done && !e.removed && e.belongs_to(acct))
            .filter_map(|e| e.item.series_id.clone())
            .filter(|key| rules.get(key).is_none_or(|r| r.sync == 0) && !read.contains(key))
            .collect()
    })
    .unwrap_or_default();
    let mut shows = HashMap::new();
    let mut changed = false;
    let mut reached = true;
    let list = downloads()?;
    for key in keys {
        let episodes = match crate::versions::episodes(&client, &key, None).await {
            Ok(e) => e,
            Err(e) if e.is_away() || matches!(e, jellyfin::Error::Unauthorized) => {
                log::debug!("watched check of {key}: {e}");
                reached = false;
                // Try again on the next pass.
                if let Some(m) = mgr() {
                    m.shows_dirty.store(true, Ordering::SeqCst);
                }
                break;
            }
            // Only this show fails.
            Err(e) => {
                log::debug!("watched check of {key}: {e}");
                continue;
            }
        };
        let mut watched = Vec::new();
        with_entries(|es| {
            for ep in &episodes {
                if let Some(ud) = &ep.user_data
                    && !list.is_playing(&ep.id)
                    && let Some(e) = own_entry(es, &ep.id, acct)
                {
                    let (moved, seen) = list.take_watch(e, ud, watched_at());
                    changed |= moved;
                    if seen {
                        watched.push(ep);
                    }
                }
            }
        });
        for ep in watched {
            remember(app, ep, false);
        }
        shows.insert(key, episodes);
    }
    if changed {
        save(app);
        // First, so the question isn't about downloads that go anyway.
        apply_cleanup(app, true);
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w, false)
        });
        crate::library::server_moved(app);
    }
    reached.then_some(shows)
}

/// Looks at the shows waiting and puts up the question for the first one
/// that is finished. The others follow once it is answered.
pub(super) async fn pass(app: &AppRef) {
    let answers = ANSWERS.load(Ordering::SeqCst);
    if crate::tracking::any_connected().is_none() {
        // Restoring the sign-ins asks for another pass.
        return;
    }
    if !asks() {
        set_asking(app, false);
        with_waiting(app, Vec::clear);
        show(app, None, answers);
        return;
    }
    let (Some(client), Some(acct)) = (app.jf(), account(app)) else {
        show(app, None, answers);
        return;
    };
    if !set_asking(app, true) {
        note_all(app, &acct);
    }
    // Can't look: whatever is asked stays as it is.
    let Some(mut shows) = refresh(app, &client, &acct).await else { return };
    let mut waiting: Vec<Waiting> =
        WAITING.lock().map(|l| l.iter().filter(|w| w.account == acct).cloned().collect()).unwrap_or_default();
    // The question on screen comes first, so it never turns into one about
    // another show under the pointer.
    let open = ASK.lock().ok().and_then(|a| a.as_ref().map(|a| a.key.clone()));
    // Just marked, with Undo still offered: the end of that asks again.
    if open.as_ref().is_some_and(|key| is_held(key, &acct)) {
        return;
    }
    waiting.retain(|w| !is_held(&w.key, &acct));
    waiting.sort_by_key(|w| Some(&w.key) != open.as_ref());
    for w in waiting {
        let is_open = open.as_ref() == Some(&w.key);
        match look(app, &client, &w, shows.remove(&w.key)).await {
            Ok(Some(ask)) => {
                show(app, if open.is_some() && !is_open { None } else { Some(ask) }, answers);
                if open.is_some() && !is_open {
                    // The old question is gone; this one is next.
                    check_finished_soon();
                }
                return;
            }
            Ok(None) => {}
            Err(e) => {
                log::debug!("finished check of {}: {e}", w.key);
                if is_open {
                    return;
                }
            }
        }
    }
    show(app, None, answers);
}

/// The question to ask about a waiting show, if it is finished. What turns
/// out not to be is taken off the list.
async fn look(
    app: &AppRef,
    client: &jellyfin::Client,
    w: &Waiting,
    episodes: Option<Vec<Item>>,
) -> Result<Option<Ask>, jellyfin::Error> {
    let Some(list) = downloads() else { return Ok(None) };
    let (ask, settled) = list.look_finished(client, w, episodes, rule(&w.key).sync > 0).await?;
    if !settled.is_empty() {
        with_waiting(app, |list| forget_notes(list, &w.account, &w.key, &settled));
    }
    Ok(ask)
}

/// Puts the question up, updates it or (`None`) takes it down, unless one
/// was answered since `answers` was read.
fn show(app: &AppRef, ask: Option<Ask>, answers: u64) {
    app.on_ui(move |w| {
        if ANSWERS.load(Ordering::SeqCst) != answers {
            // The answer asked for a fresh look.
            return;
        }
        let st = w.global::<AppState>();
        if let Some(a) = &ask {
            st.set_finished_title(finished_title(a).into());
            st.set_finished_text(finished_text(a).into());
            st.set_finished_count(a.ids.len() as i32);
        }
        st.set_finished_open(ask.is_some());
        if let Ok(mut a) = ASK.lock() {
            *a = ask;
        }
    });
}

/// Signed out: the question was for that account. It comes back with it.
pub fn take_down(w: &AppWindow) {
    ANSWERS.fetch_add(1, Ordering::SeqCst);
    w.global::<AppState>().set_finished_open(false);
    if let Ok(mut a) = ASK.lock() {
        *a = None;
    }
}

/// Delete or Keep. Either way this isn't asked again until something of
/// the season is watched again.
pub(super) fn answer(app: &AppRef, w: &AppWindow, delete: bool) {
    let ask = ASK.lock().ok().and_then(|mut a| a.take());
    take_down(w);
    let Some(a) = ask.filter(|a| account(app).as_ref() == Some(&a.account)) else { return };
    with_waiting(app, |list| note_answer(list, &a));
    // Some may have gone another way since.
    let left = with_entries(|es| es.iter().any(|e| !e.removed && a.ids.contains(&e.id))).unwrap_or(false);
    if delete && !left {
        app.toast_info("Those downloads were already deleted");
    } else if delete {
        let stopped = if a.seasons.is_empty() { stop_sync(app, &HashSet::from([a.key])) } else { Vec::new() };
        // With Undo (of both), as every delete the user asks for.
        trash_ids(app, w, &a.ids, stopped);
    }
    // The next finished show, if there is one.
    check_finished_soon();
}
