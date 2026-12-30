//! What was watched without Kuragari's player: marked watched by hand, here
//! or anywhere else, or played in another Jellyfin app. With "Sync what
//! you watched elsewhere" on, it goes to Simkl and AniList too.
//!
//! Jellyfin has no list of such changes, so what it says is watched is kept
//! ([`Known`], settings key `elsewhere.known`) and compared: at start, when
//! the app comes to the front, after a mark made here, and every
//! [`EVERY`]. That also finds what happened while Kuragari was closed, and
//! one path serves every way of marking. Normally a comparison is one small
//! request; the whole list is read only when that doesn't explain the count.
//!
//! A mark made here is left alone until it has settled and no Undo is on
//! offer: Simkl and AniList have no undo.
//!
//! The first look (after turning this on, or with another account) only
//! notes what is watched already. Nothing from before is sent.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use jellyfin::{Item, ItemFilter, ItemKind, ItemsPage, ItemsQuery, SortBy, SortOrder};
use serde::{Deserialize, Serialize};
use store::Store;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::tracking::{self, Host};

/// What this needs from the app besides tracking.
pub trait Looks: Host {
    /// "Sync what you watched elsewhere" is on.
    fn looks_elsewhere(&self) -> bool;
    /// A message offers to undo a mark made here.
    fn undo_offered(&self) -> bool;
    /// Something is open in the player.
    fn is_playing(&self) -> impl Future<Output = bool> + Send;
    /// `item` was watched elsewhere, maybe as part of a rewatch.
    fn finished_elsewhere(self: &Arc<Self>, item: &Item);
}

pub(crate) const KNOWN: &str = "elsewhere.known";
pub(crate) const HERE: &str = "elsewhere.here";
/// When the last look was (unix seconds). Not in [`KNOWN`], which is large
/// and rarely changes.
pub(crate) const LOOKED: &str = "elsewhere.looked";
/// Between two looks while nothing happens.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// Coming to the front doesn't cause a look this soon (seconds) after the last one.
const FRONT_AGAIN: i64 = 2 * 60;
/// After a look that failed; longer each time, up to [`EVERY`].
const FAILED_AGAIN: Duration = Duration::from_secs(30);
/// For the whole list, which takes a slow server a while with thousands of
/// watched episodes.
const WHOLE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// While the sign-ins are still being restored.
const NOT_READY: Duration = Duration::from_secs(5);
/// How long after a mark (or its Undo) made here Jellyfin's answer counts:
/// a whole show is marked episode by episode, and Undo is offered next.
const SETTLE: Duration = Duration::from_secs(10);
/// Looks again whether an Undo offer has gone.
const UNDO_AGAIN: Duration = Duration::from_secs(2);
/// The most recently watched items a look asks for.
const NEWEST: u32 = 50;
/// Looks again whether the player has stopped.
const PLAYING_AGAIN: Duration = Duration::from_secs(30);
/// How far (seconds) the server's clock may be ahead of this one.
const CLOCKS: i64 = 2 * 60;
/// For the whole list. The client takes 64 MiB at most, about 65,000 items.
const PAGES: Pages = Pages { size: 20_000, overlap: 500 };
/// How often the whole list is read again at once when it changed meanwhile.
const TRIES: u32 = 3;
/// Ids per request (they go in the address).
const IDS: usize = 100;

// ----- When to look -----------------------------------------------------------

struct Times {
    next: Instant,
    /// Not before this, whatever `next` says.
    settled: Instant,
    /// Unix seconds, as an `Instant` stands still while the device sleeps.
    last: Option<i64>,
    /// Counts the changes made here, to notice one during a look.
    changes: u64,
    /// Changes still being made.
    busy: u32,
    /// Read the whole list next time: at start, and after a mark made here,
    /// which can cancel out another in the count.
    whole: bool,
}

static TIMES: Mutex<Option<Times>> = Mutex::new(None);
static WAKE: Notify = Notify::const_new();

fn times<T>(f: impl FnOnce(&mut Times) -> T) -> Option<T> {
    let mut t = TIMES.lock().ok()?;
    let now = Instant::now();
    Some(f(t.get_or_insert(Times { next: now, settled: now, last: None, changes: 0, busy: 0, whole: true })))
}

/// Held while what Jellyfin calls watched is being changed here, from before
/// the first request until after the last. Nothing is compared meanwhile.
#[must_use = "dropped at once, a look can run halfway through the change"]
pub struct Changing(Option<(Store, String)>);

/// Watched marks are changed by hand.
pub fn changing() -> Changing {
    times(|t| t.whole = true);
    hold(None)
}

/// The player tells Jellyfin where it stopped in `item`, which may mark it
/// watched, also after a few tries.
pub fn reporting(store: &Store, item: &Item) -> Changing {
    hold(Some((store.clone(), item.id.clone())))
}

fn hold(reported: Option<(Store, String)>) -> Changing {
    times(|t| t.busy += 1);
    settle();
    Changing(reported)
}

impl Drop for Changing {
    fn drop(&mut self) {
        // Jellyfin dates a play by when it was told.
        if let Some((store, id)) = self.0.take() {
            change_here(&store, |h| h.reported(&id, store::unix_now()));
        }
        times(|t| t.busy = t.busy.saturating_sub(1));
        settle();
    }
}

/// Looks again once Jellyfin's answer has settled.
fn settle() {
    times(|t| {
        t.changes += 1;
        t.next = Instant::now();
        t.settled = t.next + SETTLE;
    });
    WAKE.notify_one();
}

/// The app came to the front, maybe after watching something elsewhere.
pub fn came_to_front() {
    if times(|t| t.last.is_none_or(|l| (store::unix_now() - l).abs() > FRONT_AGAIN)) == Some(true) {
        look_now();
    }
}

/// A service was connected.
pub fn look_now() {
    times(|t| t.next = Instant::now());
    WAKE.notify_one();
}

pub fn init(app: &Arc<impl Looks>) {
    let app = app.clone();
    app.rt().clone().spawn(async move {
        match app.store().get::<Here>(HERE) {
            Ok(saved) => {
                if let Ok(mut h) = HERE_NOW.lock() {
                    let saved = saved.unwrap_or_default();
                    h.finished.extend(saved.finished);
                    h.stopped.extend(saved.stopped);
                    h.unwatched.extend(saved.unwatched);
                }
            }
            Err(e) => log::warn!("couldn't read what was finished here: {e}"),
        }
        let mut again = FAILED_AGAIN;
        loop {
            let Some(due) = times(|t| t.next.max(t.settled)) else { return };
            tokio::select! {
                _ = tokio::time::sleep_until(due) => {}
                _ = WAKE.notified() => continue,
            }
            if times(|t| t.busy > 0) == Some(true) || app.undo_offered() {
                times(|t| t.settled = Instant::now() + UNDO_AGAIN);
                continue;
            }
            // Jellyfin marks what plays as watched a little before its end.
            // Whether that counts is known once it stops.
            if app.is_playing().await {
                times(|t| t.settled = t.settled.max(Instant::now() + PLAYING_AGAIN));
                continue;
            }
            let ready = tracking::any_connected().is_some() && app.jf().is_some();
            times(|t| t.next = Instant::now() + if ready { EVERY } else { NOT_READY });
            if ready {
                times(|t| t.last = Some(store::unix_now()));
                match look(&app).await {
                    Ok(()) => again = FAILED_AGAIN,
                    Err(e) => {
                        log::info!("couldn't look for what was watched elsewhere: {e}");
                        // Soon: until the first look, nothing counts yet.
                        times(|t| t.next = t.next.min(Instant::now() + again));
                        again = (again * 2).min(EVERY);
                    }
                }
            }
        }
    });
}

// ----- What is known ------------------------------------------------------------

/// What was played in Kuragari's player and not yet seen as watched on the
/// server, by item id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Here {
    /// Finished: the trackers have been told.
    finished: HashMap<String, Played>,
    /// Stopped before "Count as watched at". Jellyfin has its own idea of
    /// when that is, and may call it watched. The next look settles it.
    stopped: HashMap<String, Played>,
    /// Marked unwatched by hand, with when (unix seconds): films, episodes,
    /// seasons or series. Until a look has seen that, they are still in
    /// [`Known`], and watching them again would go unnoticed. `None`: marked
    /// watched again by hand since, which can keep an older date.
    unwatched: HashMap<String, Option<i64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Played {
    /// Of its watched state, which copies of a title share.
    key: String,
    series: Option<String>,
    season: Option<String>,
    /// When the player closed it, or Jellyfin heard of that (unix seconds).
    at: i64,
}

impl Played {
    fn now(item: &Item) -> Self {
        Played {
            key: key_of(item).to_owned(),
            series: item.series_id.clone(),
            season: item.season_id.clone(),
            at: store::unix_now(),
        }
    }

    /// Whether `item` is watched because of this, and not because it was
    /// played again after.
    fn explains(&self, item: &Item) -> bool {
        tracking::watched_at(item).is_none_or(|at| at <= self.at + CLOCKS)
    }
}

impl Here {
    fn explains(&self, item: &Item) -> bool {
        [&self.finished, &self.stopped].into_iter().any(|played| {
            let same = played.iter().filter(|(id, p)| **id == item.id || p.key == key_of(item));
            same.into_iter().any(|(_, p)| p.explains(item))
        })
    }

    fn reported(&mut self, id: &str, now: i64) {
        for p in [&mut self.finished, &mut self.stopped].into_iter().filter_map(|played| played.get_mut(id)) {
            p.at = now;
        }
    }

    /// `id` (a film, an episode, or a season or series with all of its
    /// episodes) was marked by hand, which counts over what was played.
    fn marked(&mut self, id: &str, watched: bool) {
        let other = |i: &String, p: &mut Played| {
            i != id && p.series.as_deref() != Some(id) && p.season.as_deref() != Some(id)
        };
        self.stopped.retain(other);
        if watched {
            self.unwatched.entry(id.to_owned()).and_modify(|since| *since = None);
        } else {
            self.finished.retain(other);
            self.unwatched.insert(id.to_owned(), Some(store::unix_now()));
        }
    }

    /// Whether `item`, which is watched, was marked unwatched and then
    /// played again.
    fn seen_again(&self, item: &Item) -> bool {
        let ids = [Some(&item.id), item.series_id.as_ref(), item.season_id.as_ref()];
        let at = tracking::watched_at(item);
        ids.into_iter().flatten().filter_map(|id| self.unwatched.get(id)).any(|since| match since {
            Some(since) => at.is_some_and(|at| at >= since - CLOCKS),
            None => true,
        })
    }

    /// Whether `item`, or all of its season or series, was marked unwatched.
    fn was_unwatched(&self, item: &Item) -> bool {
        [Some(&item.id), item.series_id.as_ref(), item.season_id.as_ref()].into_iter().flatten().any(|id| self.unwatched.contains_key(id))
    }

    /// A look that began with `then` has settled what was in it.
    fn settled(&mut self, then: &Here, known: &Known) {
        self.finished.retain(|_, p| !known.watched.contains_key(&p.key));
        self.stopped.retain(|id, p| then.stopped.get(id) != Some(p));
        self.unwatched.retain(|id, at| then.unwatched.get(id) != Some(at));
    }

    /// What it says about `id` is as in `before` again.
    fn put_back(&mut self, before: &Here, id: &str) {
        fn restore<V: Clone>(now: &mut HashMap<String, V>, before: &HashMap<String, V>, id: &str) {
            match before.get(id) {
                Some(v) => now.insert(id.to_owned(), v.clone()),
                None => now.remove(id),
            };
        }
        restore(&mut self.finished, &before.finished, id);
        restore(&mut self.stopped, &before.stopped, id);
        restore(&mut self.unwatched, &before.unwatched, id);
    }
}

static HERE_NOW: LazyLock<Mutex<Here>> = LazyLock::new(Mutex::default);

fn change_here(store: &Store, f: impl FnOnce(&mut Here)) {
    let Ok(mut h) = HERE_NOW.lock() else { return };
    let before = h.clone();
    f(&mut h);
    if *h == before {
        return;
    }
    if let Err(e) = store.set(HERE, &*h) {
        log::warn!("couldn't save what was played here: {e}");
    }
}

/// `item` was finished in Kuragari's player.
pub fn finished_here(app: &Arc<impl Looks>, item: &Item) {
    if on(app) {
        change_here(app.store(), |h| {
            h.stopped.remove(&item.id);
            h.finished.insert(item.id.clone(), Played::now(item));
        });
    }
}

/// `item` was stopped in Kuragari's player before it counted as watched.
pub fn stopped_here(app: &Arc<impl Looks>, item: &Item) {
    if on(app) {
        change_here(app.store(), |h| {
            h.stopped.insert(item.id.clone(), Played::now(item));
        });
        settle();
    }
}

/// The watched mark of these titles, seasons or episodes was changed by hand.
pub fn marked<'a>(app: &Arc<impl Looks>, ids: impl IntoIterator<Item = &'a String>, watched: bool) {
    if on(app) {
        change_here(app.store(), |h| ids.into_iter().for_each(|id| h.marked(id, watched)));
    }
}

/// What is noted before marks that can be undone.
#[derive(Clone)]
pub struct Kept(Here);

pub fn keep() -> Kept {
    Kept(HERE_NOW.lock().map(|h| h.clone()).unwrap_or_default())
}

/// The marks of these items were undone.
pub fn put_back<'a>(app: &Arc<impl Looks>, before: &Kept, ids: impl IntoIterator<Item = &'a String>) {
    if on(app) {
        change_here(app.store(), |h| ids.into_iter().for_each(|id| h.put_back(&before.0, id)));
    }
}

/// Whether there is anything to look for. When a sign-in has expired there
/// isn't, but where things stood is kept for when it is back.
fn on(app: &Arc<impl Looks>) -> bool {
    app.looks_elsewhere() && tracking::any_tracking(&app.rules()) == Some(true)
}

/// Whether what was watched elsewhere will be looked for, now or once the
/// sign-ins are restored.
pub fn looks(app: &impl Looks) -> bool {
    app.looks_elsewhere() && tracking::any_tracking(&app.rules()) != Some(false)
}

/// This setting or a service's own switch changed. Turned off, the next
/// look after turning it on starts afresh.
pub fn switched(app: &Arc<impl Looks>) {
    let nothing_on = tracking::any_connected() == Some(true) && tracking::any_tracking(&app.rules()) == Some(false);
    if !app.looks_elsewhere() || nothing_on {
        forget(app);
    } else {
        look_now();
    }
}

/// A service was disconnected. Without another, it starts afresh.
pub fn disconnected(app: &Arc<impl Looks>) {
    if tracking::any_tracking(&app.rules()) == Some(false) {
        forget(app);
    }
}

/// Held while the result of a look is saved, so [`forget`] can't come in
/// between.
static SAVING: Mutex<()> = Mutex::new(());

fn forget(app: &Arc<impl Looks>) {
    let _saving = SAVING.lock();
    // A look under way started from what is forgotten now.
    times(|t| t.changes += 1);
    for key in [KNOWN, HERE, LOOKED] {
        if let Err(e) = app.store().delete(key) {
            log::warn!("couldn't forget what was watched: {e}");
        }
    }
    if let Ok(mut h) = HERE_NOW.lock() {
        *h = Here::default();
    }
}

/// What Jellyfin said was watched at the last look. Films and episodes, by
/// the key of their watched state, which survives a file being replaced
/// (their id doesn't), with their id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Known {
    /// Server and user.
    account: String,
    /// How many there were, by Jellyfin's count.
    total: u32,
    watched: HashMap<String, String>,
    /// Watched when they were last on the server. When they are back (a disk
    /// that was away, a library scanned again), that is no news, unless
    /// they were played since.
    gone: HashMap<String, Gone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Gone {
    id: String,
    /// When that was noticed (unix seconds).
    since: i64,
}

impl Gone {
    fn played_since(&self, item: &Item) -> bool {
        tracking::watched_at(item).is_some_and(|at| at > self.since)
    }
}

fn key_of(item: &Item) -> &str {
    item.user_data.as_ref().and_then(|u| u.key.as_deref()).filter(|k| !k.is_empty()).unwrap_or(&item.id)
}

/// All that is watched.
#[derive(Default)]
struct All {
    /// The key and id of each.
    ids: Vec<(String, String)>,
    /// Those that may be news. All of them would fill the memory.
    items: Vec<Item>,
    /// By the server's count.
    total: u32,
}

impl All {
    fn add(&mut self, items: Vec<Item>, news: impl Fn(&Item) -> bool) {
        self.ids.extend(items.iter().map(|i| (key_of(i).to_owned(), i.id.clone())));
        self.items.extend(items.into_iter().filter(news));
    }
}

impl Known {
    fn first(account: String, all: All) -> Self {
        Known { account, total: all.total, watched: all.ids.into_iter().collect(), gone: HashMap::new() }
    }

    /// Tells whether an item is here just as it was, so there is nothing to add.
    fn unchanged(&self) -> impl Fn(&Item) -> bool {
        let gone: HashSet<&str> = self.gone.iter().flat_map(|(key, g)| [key.as_str(), g.id.as_str()]).collect();
        move |i| self.watched.get(key_of(i)) == Some(&i.id) && !gone.contains(key_of(i)) && !gone.contains(i.id.as_str())
    }

    /// Forgets that those of `items` were watched for which `again` says so.
    fn forget(&mut self, items: &[Item], again: impl Fn(&Item) -> bool) {
        for item in items.iter().filter(|i| again(i)) {
            let key = key_of(item);
            self.watched.retain(|k, id| k != key && *id != item.id);
        }
    }

    /// Notes these as watched, and returns the ones that weren't before.
    fn add(&mut self, items: &[Item]) -> Vec<Item> {
        let ids: HashSet<String> = self.watched.values().cloned().collect();
        let mut new = Vec::new();
        for item in items {
            let key = key_of(item);
            let gone = self.gone.remove(key).or_else(|| {
                let other = self.gone.iter().find(|(_, g)| g.id == item.id).map(|(k, _)| k.clone())?;
                self.gone.remove(&other)
            });
            let had = self.watched.insert(key.to_owned(), item.id.clone()).is_some() || ids.contains(&item.id);
            if !had && gone.is_none_or(|g| g.played_since(item)) {
                new.push(item.clone());
            }
        }
        new
    }

    /// What is new, if the newest items explain the server's count;
    /// otherwise something else changed too, and nothing is noted.
    fn add_newest(&mut self, page: &ItemsPage) -> Option<Vec<Item>> {
        let unknown = page.items.iter().filter(|i| !self.watched.contains_key(key_of(i))).count();
        if i64::from(page.total_record_count) - i64::from(self.total) != i64::try_from(unknown).ok()? {
            return None;
        }
        self.total = page.total_record_count;
        Some(self.add(&page.items))
    }

    /// The ids of what was watched and isn't in the whole list `all`.
    fn missing(&self, all: &All) -> Vec<String> {
        let (keys, ids): (HashSet<&str>, HashSet<&str>) = all.ids.iter().map(|(k, id)| (k.as_str(), id.as_str())).unzip();
        let missing = self.watched.iter().filter(|(k, id)| !keys.contains(k.as_str()) && !ids.contains(id.as_str()));
        missing.map(|(_, id)| id.clone()).collect()
    }

    /// Takes in the whole list. `found`: those of [`Known::missing`] that
    /// are still on the server. Returns what is new.
    fn add_all(&mut self, all: &All, missing: &[String], found: &[Item], now: i64) -> Vec<Item> {
        let unwatched: HashSet<&str> = found.iter().filter(|i| !i.played()).map(|i| i.id.as_str()).collect();
        let there: HashSet<&str> = found.iter().map(|i| i.id.as_str()).collect();
        let missing: HashSet<&str> = missing.iter().map(String::as_str).collect();
        let new = self.add(&all.items);
        self.watched.retain(|_, id| !unwatched.contains(id.as_str()));
        let gone = self.watched.extract_if(|_, id| missing.contains(id.as_str()) && !there.contains(id.as_str()));
        self.gone.extend(gone.map(|(key, id)| (key, Gone { id, since: now })));
        // The id under an older key.
        let (keys, ids): (HashSet<&str>, HashSet<&str>) = all.ids.iter().map(|(k, id)| (k.as_str(), id.as_str())).unzip();
        self.watched.retain(|k, id| keys.contains(k.as_str()) || !ids.contains(id.as_str()));
        self.total = all.total;
        new
    }
}

// ----- Looking ------------------------------------------------------------------

fn watched_query() -> ItemsQuery {
    let mut q = ItemsQuery::new()
        .types([ItemKind::Movie, ItemKind::Episode])
        .recursive(true)
        .filter(ItemFilter::IsPlayed)
        .fields(["ProviderIds", "DateCreated"]);
    q.enable_image_types = Vec::new();
    q.image_type_limit = Some(0);
    q
}

#[derive(Clone, Copy)]
struct Pages {
    size: u32,
    /// So many of the next page's items each page has too. Titles from the same
    /// moment can stand in another order on each, and a change meanwhile moves
    /// those after it along: one left out would look new later.
    overlap: u32,
}

/// Every watched film and episode, with those in full that `news` picks.
async fn all_watched(client: &jellyfin::Client, pages: Pages, news: impl Fn(&Item) -> bool) -> anyhow::Result<All> {
    for _ in 0..TRIES {
        if let Some(all) = read_pages(client, pages, &news).await? {
            return Ok(all);
        }
    }
    anyhow::bail!("what is watched changed while it was read")
}

/// `None`: it changed between two pages.
async fn read_pages(client: &jellyfin::Client, pages: Pages, news: impl Fn(&Item) -> bool) -> jellyfin::Result<Option<All>> {
    let mut all = All::default();
    let mut seen: HashSet<String> = HashSet::new();
    // By the server's places: it leaves out what it can't read, so a page may
    // have fewer items than were asked for.
    for start in (0..).step_by(pages.size as usize) {
        let limit = pages.size + pages.overlap;
        let query = watched_query().sort([SortBy::DateCreated, SortBy::SortName], SortOrder::Ascending).page(start, limit);
        let ItemsPage { mut items, total_record_count: total, .. } = client.items_within(&query, WHOLE_TIMEOUT).await?;
        if start > 0 {
            let joins = items.first().is_some_and(|i| seen.contains(&i.id));
            if total != all.total || !joins {
                return Ok(None);
            }
            items.retain(|i| !seen.contains(&i.id));
        }
        all.total = total;
        seen.extend(items.iter().map(|i| i.id.clone()));
        all.add(items, &news);
        if start + limit >= total {
            // One that was marked unwatched meanwhile would stay known as watched.
            let stale = start > 0 && all.ids.len() > total as usize;
            return Ok((!stale).then_some(all));
        }
    }
    Ok(None)
}

/// Compares, and returns what is newly watched. Changes `known` to match.
/// `whole`: don't try with the newest items only.
async fn compare(client: &jellyfin::Client, known: &mut Known, whole: bool, here: &Here) -> anyhow::Result<Vec<Item>> {
    if !whole {
        let newest = watched_query().sort([SortBy::DatePlayed], SortOrder::Descending).limit(NEWEST);
        if let Some(new) = known.add_newest(&client.items(&newest).await?) {
            return Ok(new);
        }
    }
    let unchanged = known.unchanged();
    let all = all_watched(client, PAGES, |i| !unchanged(i) || here.seen_again(i)).await?;
    drop(unchanged);
    known.forget(&all.items, |i| here.seen_again(i));
    let missing = known.missing(&all);
    let mut found = Vec::new();
    for ids in missing.chunks(IDS) {
        let mut q = ItemsQuery::new().ids(ids.iter().cloned()).fields(Vec::<String>::new());
        q.enable_image_types = Vec::new();
        found.extend(client.items(&q).await?.items);
    }
    Ok(known.add_all(&all, &missing, &found, store::unix_now()))
}

async fn look(app: &Arc<impl Looks>) -> anyhow::Result<()> {
    if !on(app) {
        return Ok(());
    }
    let Some((client, session)) = app.jf().and_then(|c| c.session().map(|s| (c, s))) else { return Ok(()) };
    let account = format!("{}/{}", session.server_id, session.user_id);
    let started = store::unix_now();
    let (before, whole) = times(|t| (t.changes, t.whole)).unwrap_or_default();
    let saved = app.store().get::<Known>(KNOWN)?.filter(|k| k.account == account);
    let here = HERE_NOW.lock().map(|h| h.clone()).unwrap_or_default();
    let (known, new) = match saved.clone() {
        Some(mut known) => {
            let new = compare(&client, &mut known, whole, &here).await?;
            (known, new)
        }
        None => (Known::first(account, all_watched(&client, PAGES, |_| false).await?), Vec::new()),
    };
    let _saving = SAVING.lock();
    // Changed here, or switched off, meanwhile: this may be half of it. The
    // next look, which that asked for, sees all of it.
    if times(|t| t.changes) != Some(before) || !on(app) {
        return Ok(());
    }
    let looked = app.store().get::<i64>(LOOKED)?;
    let mut new = news(new, &here, looked, |i| app.would_finish(std::slice::from_ref(i)) != [None]);
    if !new.is_empty() {
        log::info!("{} watched elsewhere or marked by hand", new.len());
        tracking::sort_by_watched(&mut new);
        // Before saving: after a crash in between they are queued again,
        // which the queue ignores.
        tracking::on_watched_elsewhere(app, &new)?;
    }
    if saved.as_ref() != Some(&known) {
        app.store().set(KNOWN, &known)?;
    }
    app.store().set(LOOKED, &started)?;
    for item in &new {
        app.finished_elsewhere(item);
    }
    // Unless more was changed since.
    times(|t| t.whole &= t.changes != before);
    if !here.finished.is_empty() || !here.stopped.is_empty() || !here.unwatched.is_empty() {
        change_here(app.store(), |h| h.settled(&here, &known));
    }
    Ok(())
}

/// Those of `new` that the trackers should hear of. `rewatched`: seeing it
/// is part of a rewatch.
fn news(mut new: Vec<Item>, here: &Here, looked: Option<i64>, rewatched: impl Fn(&Item) -> bool) -> Vec<Item> {
    // One to be seen again keeps its old date when it is marked by hand.
    new.retain(|i| !here.explains(i) && (!came_back(i, looked) || here.was_unwatched(i) || rewatched(i)));
    new.iter_mut().for_each(|i| drop_old_date(i, looked));
    new
}

/// Whether `item` was added to the server since the last look with an older
/// play: watched long ago, and only the file is back.
fn came_back(item: &Item, looked: Option<i64>) -> bool {
    let added = item.date_created.as_deref().and_then(crate::dates::unix);
    let (Some(looked), Some(added), Some(played)) = (looked, added, tracking::watched_at(item)) else { return false };
    added > looked && played < looked
}

/// Marking by hand keeps the date of an earlier play. What wasn't watched
/// at the last look was watched after it, so an older date is dropped, and
/// the time of this look counts.
fn drop_old_date(item: &mut Item, looked: Option<i64>) {
    let old = tracking::watched_at(item).zip(looked).is_some_and(|(at, looked)| at < looked);
    if let Some(data) = item.user_data.as_mut().filter(|_| old) {
        data.last_played_date = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn item(id: &str, key: &str, played: bool) -> Item {
        let user_data = jellyfin::UserData { played, key: Some(key.into()), ..Default::default() };
        Item { id: id.into(), kind: ItemKind::Episode, user_data: Some(user_data), ..Default::default() }
    }

    fn watched(ids: &[&str]) -> Vec<Item> {
        ids.iter().map(|id| item(id, &format!("key-{id}"), true)).collect()
    }

    fn page(items: Vec<Item>, total: u32) -> ItemsPage {
        ItemsPage { items, total_record_count: total, start_index: 0 }
    }

    fn known(ids: &[&str]) -> Known {
        Known::first("s/u".into(), all(&watched(ids)))
    }

    fn all(items: &[Item]) -> All {
        let mut all = All { total: items.len() as u32, ..All::default() };
        all.add(items.to_vec(), |_| true);
        all
    }

    fn ids(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn the_newest_items_are_enough_when_they_explain_the_count() {
        let mut k = known(&["a", "b"]);
        assert_eq!(ids(&k.add_newest(&page(watched(&["b", "a"]), 2)).unwrap()), [""; 0]);
        assert_eq!(ids(&k.add_newest(&page(watched(&["c", "b"]), 3)).unwrap()), ["c"]);
        assert_eq!(ids(&k.add_newest(&page(watched(&["c", "b"]), 3)).unwrap()), [""; 0], "only once");
        // One more than the page shows: it was last played long ago.
        assert!(k.add_newest(&page(watched(&["c", "b"]), 4)).is_none());
        // One marked unwatched, another watched.
        assert!(k.add_newest(&page(watched(&["d", "c"]), 3)).is_none());
    }

    #[test]
    fn unwatched_and_watched_again_counts() {
        let mut k = known(&["a", "b"]);
        let all = all(&watched(&["a"]));
        let missing = k.missing(&all);
        assert_eq!(missing, ["b"]);
        assert!(k.add_all(&all, &missing, &[item("b", "key-b", false)], 100).is_empty());
        assert_eq!(ids(&k.add_newest(&page(watched(&["b", "a"]), 2)).unwrap()), ["b"]);
    }

    #[test]
    fn a_disk_that_was_away_is_no_news() {
        let mut k = known(&["a", "b", "c"]);
        let missing = k.missing(&All::default());
        assert!(k.add_all(&All::default(), &missing, &[], 100).is_empty());
        let back = all(&watched(&["a", "b", "c"]));
        let missing = k.missing(&back);
        assert!(missing.is_empty());
        assert!(k.add_all(&back, &missing, &[], 200).is_empty());
        assert_eq!(k, known(&["a", "b", "c"]));
    }

    #[test]
    fn watched_again_after_it_was_away_counts() {
        let mut k = known(&["a", "b"]);
        k.add_all(&All::default(), &k.missing(&All::default()), &[], 1_000);
        let mut back = watched(&["a", "b"]);
        for (item, date) in back.iter_mut().zip(["1970-01-01T00:10:00Z", "1970-01-01T00:20:00Z"]) {
            item.user_data.as_mut().unwrap().last_played_date = Some(date.into());
        }
        assert_eq!(ids(&k.add_newest(&page(back, 2)).unwrap()), ["b"]);
    }

    #[test]
    fn a_replaced_file_or_new_metadata_is_no_news() {
        let mut k = known(&["a", "b"]);
        // Another file, so another id; and other metadata, so another key.
        let all = all(&[item("a2", "key-a", true), item("b", "key-b2", true)]);
        let missing = k.missing(&all);
        assert!(k.add_all(&all, &missing, &[], 100).is_empty());
        assert_eq!(k.watched.len(), 2);
        assert!(k.missing(&all).is_empty());
    }

    fn dated(mut item: Item, at: i64) -> Item {
        let date = crate::dates::text(at).unwrap();
        item.user_data.as_mut().unwrap().last_played_date = Some(date);
        item
    }

    fn played(key: &str, at: i64) -> Played {
        Played { key: key.into(), series: Some("show".into()), season: Some("s1".into()), at }
    }

    #[test]
    fn what_was_played_here_is_not_from_elsewhere() {
        let mut h = Here::default();
        h.stopped.insert("a".into(), played("key-a", 10_000));
        let a = item("a", "key-a", true);
        assert!(h.explains(&dated(a.clone(), 9_000)));
        assert!(h.explains(&a), "no date");
        assert!(h.explains(&dated(item("a-4k", "key-a", true), 9_000)), "another copy");
        assert!(!h.explains(&dated(a.clone(), 20_000)), "finished on another device later");
        assert!(!h.explains(&dated(item("b", "key-b", true), 9_000)));
        h.reported("a", 20_000);
        assert!(h.explains(&dated(a, 20_000)), "Jellyfin heard of it late");
    }

    #[test]
    fn a_mark_by_hand_counts_over_what_was_played() {
        let mut h = Here::default();
        h.stopped.insert("a".into(), played("key-a", 1));
        h.finished.insert("b".into(), played("key-b", 1));
        h.marked("c", true);
        assert_eq!((h.stopped.len(), h.finished.len()), (1, 1), "another title");
        h.marked("s1", true);
        assert_eq!((h.stopped.len(), h.finished.len()), (0, 1), "the trackers have what was finished");
        h.marked("show", false);
        assert!(h.finished.is_empty());
    }

    /// Kuragari was closed before a look saw the unwatched mark.
    #[test]
    fn watched_again_after_an_unseen_unwatched_mark_counts() {
        let mut h = Here::default();
        h.marked("show", false);
        let now = h.unwatched["show"].unwrap();
        let episode = |id: &str, at| {
            let mut e = dated(item(id, &format!("key-{id}"), true), at);
            e.series_id = Some("show".into());
            e
        };
        let items = [episode("a", now + 3_600), episode("b", now - 3_600), dated(item("c", "key-c", true), now + 3_600)];
        let mut k = known(&["a", "b", "c"]);
        k.forget(&items, |i| h.seen_again(i));
        assert_eq!(ids(&k.add_all(&all(&items), &[], &[], now)), ["a"], "not the one with its old date, nor another title");
        // Marked by hand, which keeps the old date.
        h.marked("b", false);
        h.marked("b", true);
        assert!(h.seen_again(&items[1]));
    }

    #[test]
    fn undo_puts_back_what_was_noted() {
        let mut h = Here::default();
        h.finished.insert("a".into(), played("key-a", 1));
        h.marked("b", false);
        let before = h.clone();
        for watched in [false, true] {
            ["a", "b", "c"].iter().for_each(|id| h.marked(id, watched));
        }
        assert_ne!(h, before);
        ["a", "b", "c"].iter().for_each(|id| h.put_back(&before, id));
        assert_eq!(h, before);
    }

    #[test]
    fn an_old_date_is_not_when_it_was_watched() {
        let date = |at, looked| {
            let mut i = dated(item("a", "key-a", true), at);
            drop_old_date(&mut i, looked);
            tracking::watched_at(&i)
        };
        assert_eq!(date(100, Some(5_000)), None);
        assert_eq!(date(6_000, Some(5_000)), Some(6_000));
        assert_eq!(date(100, None), Some(100));
    }

    #[test]
    fn an_old_play_of_a_new_file_is_no_news() {
        let added = |played, added: i64| Item {
            date_created: crate::dates::text(added),
            ..dated(item("a", "key-a", true), played)
        };
        assert!(came_back(&added(100, 6_000), Some(5_000)));
        assert!(!came_back(&added(5_500, 6_000), Some(5_000)), "played since");
        assert!(!came_back(&added(100, 200), Some(5_000)), "there all along: marked by hand");
        assert!(!came_back(&added(100, 6_000), None));
        assert!(!came_back(&item("a", "key-a", true), Some(5_000)));
    }

    #[test]
    fn dates_right_at_a_limit() {
        let mut h = Here::default();
        h.marked("a", false);
        let since = h.unwatched["a"].unwrap();
        let a = |at| dated(item("a", "key-a", true), at);
        assert!(h.seen_again(&a(since - CLOCKS)), "the server's clock can be behind");
        assert!(!h.seen_again(&a(since - CLOCKS - 1)));

        let gone = Gone { id: "a".into(), since: 100 };
        assert!(!gone.played_since(&a(100)) && gone.played_since(&a(101)));

        let added = |played, added: i64| Item { date_created: crate::dates::text(added), ..a(played) };
        assert!(!came_back(&added(100, 5_000), Some(5_000)), "the last look saw it");
        assert!(!came_back(&added(5_000, 6_000), Some(5_000)), "played since");
        let mut at_the_look = a(5_000);
        drop_old_date(&mut at_the_look, Some(5_000));
        assert_eq!(tracking::watched_at(&at_the_look), Some(5_000));
    }

    #[test]
    fn a_look_settles_only_what_it_saw() {
        let mut h = Here::default();
        for id in ["seen", "waits"] {
            h.finished.insert(id.into(), played(&format!("key-{id}"), 1));
            h.stopped.insert(id.into(), played(&format!("key-{id}"), 1));
            h.unwatched.insert(id.into(), Some(1));
        }
        let then = h.clone();
        // During the look.
        h.stopped.insert("waits".into(), played("key-waits", 2));
        h.unwatched.insert("waits".into(), None);
        h.settled(&then, &known(&["seen"]));
        let kept = [h.finished.keys().collect::<Vec<_>>(), h.stopped.keys().collect(), h.unwatched.keys().collect()];
        assert_eq!(kept, [["waits"], ["waits"], ["waits"]]);
    }

    /// A file that is back is news only for one who marked it unwatched, or
    /// watches the show again.
    #[test]
    fn an_old_play_counts_when_it_was_to_be_seen_again() {
        let back = Item { date_created: Some("1970-01-01T02:00:00Z".into()), series_id: Some("show".into()), ..dated(item("a", "key-a", true), 100) };
        let mut here = Here::default();
        let sent = |here: &Here, rewatched| news(vec![back.clone()], here, Some(5_000), |_| rewatched);
        assert!(sent(&here, false).is_empty());
        assert_eq!(ids(&sent(&here, true)), ["a"]);
        here.marked("show", false);
        assert_eq!(ids(&sent(&here, false)), ["a"]);
        here.finished.insert("a".into(), played("key-a", 100));
        assert!(sent(&here, true).is_empty(), "the player has told of it");
    }

    #[test]
    fn a_title_known_under_either_name_is_no_news() {
        // Its id is another one now (a replaced file), or its key.
        let mut k = known(&["a", "b"]);
        assert!(k.add(&[item("a2", "key-a", true), item("b", "key-b2", true)]).is_empty());
        // Away and back with new metadata.
        let mut k = known(&["a"]);
        k.add_all(&All::default(), &["a".into()], &[], 1_000);
        assert!(k.add(&[item("other", "key-other", true)]).len() == 1 && k.gone.len() == 1);
        assert!(k.add(&[item("a", "key-a2", true)]).is_empty());
        assert!(k.gone.is_empty());

        // Forgotten under either name too.
        for again in [item("a2", "key-a", true), item("a", "key-a2", true)] {
            let mut k = known(&["a", "b"]);
            k.forget(&[again], |_| true);
            assert_eq!(k.watched.keys().collect::<Vec<_>>(), ["key-b"]);
        }
    }

    /// One small request when nothing or little changed; the whole list and
    /// the missing ones when the count doesn't add up.
    #[tokio::test]
    async fn looks_at_everything_only_when_it_has_to() {
        let srv = MockServer::start().await;
        let list = |items: &[Item], total: u32| {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Items": items, "TotalRecordCount": total, "StartIndex": 0
            }))
        };
        let items = || Mock::given(method("GET")).and(path("/Items"));
        let newest = || items().and(query_param("sortBy", "DatePlayed")).and(query_param("filters", "IsPlayed"));
        let client = client(&srv.uri());
        let mut k = known(&["a", "b"]);

        newest().respond_with(list(&watched(&["c", "b", "a"]), 3)).expect(1).mount(&srv).await;
        assert_eq!(ids(&compare(&client, &mut k, false, &Here::default()).await.unwrap()), ["c"]);
        srv.verify().await;
        srv.reset().await;

        // "a" is unwatched now, and "d" is new.
        newest().respond_with(list(&watched(&["d", "c", "b"]), 3)).expect(1).mount(&srv).await;
        items()
            .and(query_param("sortBy", "DateCreated,SortName"))
            .and(query_param("filters", "IsPlayed"))
            .respond_with(list(&watched(&["b", "c", "d"]), 3))
            .expect(1)
            .mount(&srv)
            .await;
        items()
            .and(query_param("ids", "a"))
            .and(query_param_is_missing("filters"))
            .respond_with(list(&[item("a", "key-a", false)], 1))
            .expect(1)
            .mount(&srv)
            .await;
        assert_eq!(ids(&compare(&client, &mut k, false, &Here::default()).await.unwrap()), ["d"]);
        assert_eq!(k, known(&["b", "c", "d"]));
    }

    /// Answers with the pages of what `list` holds. `then` changes the list after
    /// each request, and gets the number of it.
    async fn pages(srv: &MockServer, list: Vec<Item>, then: impl Fn(&mut Vec<Item>, usize) + Send + Sync + 'static) {
        let list = Mutex::new((list, 0));
        let answer = move |r: &wiremock::Request| {
            let number = |name: &str| r.url.query_pairs().find(|(k, _)| k == name).map_or(0, |(_, v)| v.parse().unwrap());
            let (list, asked) = &mut *list.lock().unwrap();
            let items: Vec<Item> = list.iter().skip(number("startIndex")).take(number("limit")).cloned().collect();
            let body = serde_json::json!({ "Items": items, "TotalRecordCount": list.len(), "StartIndex": 0 });
            *asked += 1;
            then(list, *asked);
            ResponseTemplate::new(200).set_body_json(body)
        };
        Mock::given(method("GET")).and(path("/Items")).respond_with(answer).mount(srv).await;
    }

    async fn requests(srv: &MockServer) -> usize {
        srv.received_requests().await.unwrap().len()
    }

    const SMALL: Pages = Pages { size: 3, overlap: 2 };

    #[tokio::test]
    async fn a_long_list_is_read_in_pages() {
        for (count, asked) in [(0, 1), (3, 1), (5, 1), (6, 2), (8, 2), (9, 3)] {
            let srv = MockServer::start().await;
            let names: Vec<String> = (0..count).map(|n| n.to_string()).collect();
            let list = watched(&names.iter().map(String::as_str).collect::<Vec<_>>());
            pages(&srv, list.clone(), |_, _| ()).await;
            let read = all_watched(&client(&srv.uri()), SMALL, |i| i.id == "2").await.unwrap();
            assert_eq!(read.ids, all(&list).ids, "{count}");
            assert_eq!(ids(&read.items), if count > 2 { vec!["2"] } else { vec![] });
            assert_eq!((read.total, requests(&srv).await), (count, asked), "{count}");
        }
    }

    const NAMES: [&str; 9] = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];

    /// What is read of [`NAMES`] when the list changes so after the first page,
    /// sorted, and the requests it took.
    async fn read_while(change: impl Fn(&mut Vec<Item>) + Send + Sync + 'static) -> (String, usize) {
        let srv = MockServer::start().await;
        pages(&srv, watched(&NAMES), move |list, asked| {
            if asked == 1 {
                change(list);
            }
        })
        .await;
        let read = all_watched(&client(&srv.uri()), SMALL, |_| false).await.unwrap();
        let mut ids: Vec<String> = read.ids.into_iter().map(|(_, id)| id).collect();
        ids.sort();
        (ids.concat(), requests(&srv).await)
    }

    #[tokio::test]
    async fn nothing_is_left_out_when_the_list_changes_between_two_pages() {
        let unwatched = read_while(|list| _ = list.remove(1)).await;
        assert_eq!(unwatched, ("acdefghi".into(), 4), "read again");
        // Another count wouldn't tell: one more, one less.
        let swapped = read_while(|list| {
            list.remove(1);
            list.extend(watched(&["j"]));
        })
        .await;
        assert_eq!(swapped, ("acdefghij".into(), 6));
        // More than the pages overlap by.
        let (read, asked) = read_while(|list| {
            list.drain(..4);
            list.extend(watched(&["j", "k", "l", "m"]));
        })
        .await;
        assert_eq!((read.as_str(), asked), ("efghijklm", 5));
    }

    /// Titles added at the same moment.
    #[tokio::test]
    async fn titles_that_change_places_are_all_read() {
        assert_eq!(read_while(|list| list.swap(4, 5)).await, ("abcdefghi".into(), 3));
        assert_eq!(read_while(|list| list.swap(3, 4)).await, ("abcdefghi".into(), 3));
    }

    /// Jellyfin counts what it can't read, but leaves it out of the page.
    #[tokio::test]
    async fn an_unreadable_title_does_not_end_the_list() {
        let srv = MockServer::start().await;
        let answer = |r: &wiremock::Request| {
            let number = |name: &str| r.url.query_pairs().find(|(k, _)| k == name).map_or(0, |(_, v)| v.parse().unwrap());
            let page = NAMES.iter().skip(number("startIndex")).take(number("limit")).copied().filter(|n| *n != "b" && *n != "d");
            let items = watched(&page.collect::<Vec<_>>());
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Items": items, "TotalRecordCount": 9, "StartIndex": 0 }))
        };
        Mock::given(method("GET")).and(path("/Items")).respond_with(answer).mount(&srv).await;
        let read = all_watched(&client(&srv.uri()), SMALL, |_| false).await.unwrap();
        assert_eq!(read.ids, all(&watched(&["a", "c", "e", "f", "g", "h", "i"])).ids);
    }

    #[tokio::test]
    async fn a_list_that_keeps_changing_is_left_for_the_next_look() {
        let srv = MockServer::start().await;
        pages(&srv, watched(&NAMES), |list, _| _ = list.pop()).await;
        assert!(all_watched(&client(&srv.uri()), Pages { size: 2, overlap: 1 }, |_| true).await.is_err());
        assert_eq!(requests(&srv).await, 2 * TRIES as usize);
    }

    #[tokio::test]
    async fn a_failed_look_changes_nothing() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(503)).mount(&srv).await;
        let mut k = known(&["a"]);
        assert!(compare(&client(&srv.uri()), &mut k, false, &Here::default()).await.is_err());
        assert_eq!(k, known(&["a"]));
    }

    fn client(url: &str) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo {
            client: "test".into(),
            device: "test".into(),
            device_id: "test".into(),
            version: "1".into(),
        };
        jellyfin::Client::new(url, device).unwrap().with_session(jellyfin::Session {
            access_token: "t".into(),
            user_id: "u".into(),
            user_name: "u".into(),
            server_id: "s".into(),
        })
    }
}

/// Watching and marking in random order, here and elsewhere, with a look now
/// and then: the trackers hear of everything once.
#[cfg(test)]
mod clash_tests {
    use proptest::prelude::*;

    use super::*;

    const TITLES: usize = 3;

    #[derive(Debug, Clone)]
    enum Step {
        /// In another app.
        Watch(usize),
        /// By hand, in another app or here. `keeps`: Jellyfin leaves the date
        /// of the last play.
        Mark { title: usize, played: bool, here: bool, keeps: bool },
        Finish(usize),
        /// Stopped here, maybe where Jellyfin calls it watched.
        Stop(usize, bool),
        /// Its disk goes away, or is back.
        Plug(usize),
        /// `whole`: not only the newest items.
        Look { whole: bool },
    }

    fn step() -> impl Strategy<Value = Step> {
        let title = 0..TITLES;
        prop_oneof![
            2 => title.clone().prop_map(Step::Watch),
            3 => (title.clone(), any::<[bool; 3]>()).prop_map(|(title, [played, here, keeps])| Step::Mark { title, played, here, keeps }),
            2 => title.clone().prop_map(Step::Finish),
            1 => (title.clone(), any::<bool>()).prop_map(|(t, past)| Step::Stop(t, past)),
            1 => title.prop_map(Step::Plug),
            4 => any::<bool>().prop_map(|whole| Step::Look { whole }),
        ]
    }

    /// A title on the server, and what happened to it since the last look.
    #[derive(Default, Clone)]
    struct Title {
        away: bool,
        played: bool,
        last: Option<i64>,
        was_played: bool,
        was_away: bool,
        /// Watched without this app's player.
        elsewhere: bool,
        /// Played in this app.
        here: bool,
        /// Marked unwatched here since the last look.
        unwatched: bool,
        /// And played elsewhere after that.
        again: bool,
        /// Its disk went away before a look saw what happened to it.
        lost: bool,
        /// The last play finished in this app: the trackers have that one.
        finished: Option<i64>,
    }

    #[derive(Default)]
    struct World {
        clock: i64,
        titles: [Title; TITLES],
        here: Here,
        known: Option<Known>,
        looked: Option<i64>,
        /// A change made by hand here asks for the whole list.
        whole: bool,
    }

    impl World {
        fn item(&self, n: usize) -> Item {
            let t = &self.titles[n];
            let last_played_date = t.last.map(|at| crate::dates::text(at).unwrap());
            let data = jellyfin::UserData { played: t.played, key: Some(format!("key-{n}")), last_played_date, ..Default::default() };
            let created = crate::dates::text(1);
            Item { id: n.to_string(), kind: ItemKind::Movie, user_data: Some(data), date_created: created, ..Default::default() }
        }

        fn take(&mut self, step: &Step) {
            // Past any difference between the clocks.
            self.clock += 10 * 60;
            let now = self.clock;
            let here = |n: usize| Played { key: format!("key-{n}"), series: None, season: None, at: now };
            match *step {
                Step::Watch(n) if !self.titles[n].away => {
                    let t = &mut self.titles[n];
                    (t.played, t.last, t.elsewhere, t.again) = (true, Some(now), true, t.unwatched);
                }
                Step::Mark { title, played, here, keeps } if !self.titles[title].away => {
                    let t = &mut self.titles[title];
                    t.elsewhere |= played;
                    t.again &= played;
                    t.played = played;
                    if played && !(keeps && t.last.is_some()) {
                        t.last = Some(now);
                    }
                    if here {
                        let id = title.to_string();
                        self.here.marked(&id, played);
                        if let Some(Some(at)) = self.here.unwatched.get_mut(&id) {
                            *at = now;
                        }
                        self.whole = true;
                        self.titles[title].unwatched |= !played;
                    }
                }
                Step::Finish(n) if !self.titles[n].away => {
                    let t = &mut self.titles[n];
                    (t.played, t.last, t.here, t.finished) = (true, Some(now), true, Some(now));
                    self.here.stopped.remove(&n.to_string());
                    self.here.finished.insert(n.to_string(), here(n));
                }
                Step::Stop(n, past) if !self.titles[n].away => {
                    let t = &mut self.titles[n];
                    (t.played, t.last, t.here) = (t.played || past, Some(now), true);
                    self.here.stopped.insert(n.to_string(), here(n));
                }
                Step::Plug(n) => self.titles[n].away ^= true,
                Step::Look { whole } => self.look(whole),
                _ => {}
            }
        }

        /// As [`super::look`], with the server's answers made up.
        fn look(&mut self, whole: bool) {
            let there: Vec<Item> = (0..TITLES).filter(|n| !self.titles[*n].away).map(|n| self.item(n)).collect();
            let mut all: Vec<Item> = there.iter().filter(|i| i.played()).cloned().collect();
            all.sort_by_key(|i| std::cmp::Reverse(crate::tracking::watched_at(i)));
            let total = all.len() as u32;
            let first = self.known.is_none();
            let read = |news: &dyn Fn(&Item) -> bool| {
                let mut read = All { total, ..All::default() };
                read.add(all.clone(), news);
                read
            };
            let known = self.known.get_or_insert_with(|| Known::first("me".into(), read(&|_| false)));
            let mut new = None;
            if !whole && !self.whole {
                new = known.add_newest(&ItemsPage { items: all.clone(), total_record_count: total, start_index: 0 });
            }
            let new = new.unwrap_or_else(|| {
                let unchanged = known.unchanged();
                let all = read(&|i| !unchanged(i) || self.here.seen_again(i));
                drop(unchanged);
                known.forget(&all.items, |i| self.here.seen_again(i));
                let missing = known.missing(&all);
                let found: Vec<Item> = there.iter().filter(|i| missing.contains(&i.id)).cloned().collect();
                known.add_all(&all, &missing, &found, self.clock)
            });
            let new = news(new, &self.here, self.looked, |_| false);
            let then = self.here.clone();
            self.here.settled(&then, known);
            (self.looked, self.whole) = (Some(self.clock), false);
            for (n, t) in self.titles.iter_mut().enumerate() {
                let told = new.iter().filter(|i| i.id == n.to_string()).count();
                assert!(told <= 1, "{n} is told twice at once");
                if told > 0 {
                    assert!(t.played, "{n} isn't watched");
                    // Played here, and its disk went before a look saw that: kept
                    // any longer, it would hide a mark that keeps its date.
                    assert!(t.elsewhere || t.lost, "{n} wasn't watched elsewhere since the last look");
                }
                let seen_unwatched = !t.was_played && !t.was_away || t.again;
                if !first && seen_unwatched && t.played && !t.away && t.elsewhere && !t.here && t.last != t.finished {
                    assert_eq!(told, 1, "nobody hears that {n} was watched");
                }
                (t.was_played, t.was_away) = (t.played, t.away);
                t.lost = t.away && (t.lost || t.here || t.elsewhere);
                (t.elsewhere, t.here, t.unwatched, t.again) = Default::default();
            }
        }
    }

    fn run(steps: &[Step]) {
        let mut w = World { clock: 1_700_000_000, ..World::default() };
        w.take(&Step::Look { whole: true });
        steps.iter().for_each(|s| w.take(s));
        w.take(&Step::Look { whole: false });
    }

    proptest! {
        #[test]
        fn the_trackers_hear_of_everything_once(steps in proptest::collection::vec(step(), 1..14)) {
            run(&steps);
        }
    }
}
