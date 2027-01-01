//! Watching a finished title again, from the Rewatch button on its details
//! page.
//!
//! A series (or one of its seasons) becomes unwatched on Jellyfin, so Play,
//! Next Up and the watched marks start over, and a synced show downloads
//! its episodes again. Play counts and last-played dates stay. A film just
//! plays from the start.
//!
//! What was started is kept in the settings table (key `rewatches`) until
//! every episode has been seen again. [`crate::tracking`] asks [`finished`]
//! whether something just watched belongs to a rewatch: AniList leaves a
//! completed entry alone otherwise.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use jellyfin::{Client, Item, ItemKind};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::downloads::{Before, now_unix, set_back, sync_targets};
use crate::lists::about::thousands;
use crate::marking::{AT_ONCE, Failed, Was, apply, join_all, restore};
use crate::play::has_file;
use crate::tracking::{Seen, Service, Services};

const KEY: &str = "rewatches";
/// How many rewatches Home's Next Up looks into.
const HOME_MAX: usize = 5;
/// An episode list this close to the start may be from just before it, and
/// says everything is watched.
const SETTLE_SECS: i64 = 60;
/// How long a rewatch that ended waits to be counted.
const COUNT_SECS: i64 = 24 * 60 * 60;

/// What a rewatch needs from the app it runs in.
pub trait Host: Send + Sync + 'static {
    fn store(&self) -> &Store;

    fn rewatches(&self) -> &Rewatches;

    /// The signed-in Jellyfin user's id.
    fn user_id(&self) -> Option<String>;

    /// Whether what was watched in another app is looked for, so that a
    /// rewatch that ended there can still be counted.
    fn looks_elsewhere(&self) -> bool;

    /// Looks for it now.
    fn look_elsewhere(&self);

    /// These episodes are unwatched on the server now: it wasn't somebody else.
    fn unwatched_here(self: &Arc<Self>, episodes: &[String]);

    /// The same for their downloads, which begin again. Returns how they were.
    fn unwatch_downloads(self: &Arc<Self>, episodes: &[String]) -> Vec<Before>;

    /// Unwatched on the server since the rewatch began, and maybe partway
    /// through already: their downloads aren't watched either, but keep their
    /// position.
    fn downloads_not_watched(self: &Arc<Self>, episodes: &[String]);

    /// The rewatch was undone: those downloads are watched again.
    fn downloads_rewatched(self: &Arc<Self>, was: &[Before]);

    /// A film's download plays from the start.
    fn film_again(self: &Arc<Self>, id: &str);

    /// Lets auto-download and the clean-up look again.
    fn check_downloads(self: &Arc<Self>);
}

/// A rewatch in progress.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Rewatch {
    /// Unix seconds; also tells one rewatch of a title from the next.
    started: i64,
    /// "Season 2", or empty for the whole show.
    season: String,
    /// What is being watched again, in order (a film: just itself).
    episodes: Vec<String>,
    /// The season of each of `episodes`.
    season_ids: Vec<String>,
    /// Which of them were finished here since.
    seen: Vec<String>,
    /// Not every episode is unwatched on the server yet: the app quit, or
    /// lost the server, halfway through starting. See [`finish_start`].
    starting: bool,
    /// While `starting`: when each of `episodes` was last played before.
    last_played: Vec<Option<String>>,
    /// Since when nothing is left to watch, though not all of it was seen
    /// here. See [`end`].
    ended: Option<i64>,
}

impl Rewatch {
    /// The episodes a start that was cut off still has to begin again.
    /// Not those finished here since, or played on another device.
    fn left<'a>(&self, episodes: &'a [Item]) -> Vec<&'a Item> {
        let before: HashMap<&String, &Option<String>> = self.episodes.iter().zip(&self.last_played).collect();
        let last = |e: &Item| e.user_data.as_ref().and_then(|u| u.last_played_date.clone());
        // Saved without the dates: then all of them.
        let same = |e: &Item| match self.last_played.is_empty() {
            true => self.episodes.contains(&e.id),
            false => before.get(&e.id) == Some(&&last(e)),
        };
        episodes.iter().filter(|e| !self.seen.contains(&e.id) && same(e)).collect()
    }

    /// The next `n` episodes to watch: after the last one watched, like
    /// Jellyfin's Next Up.
    fn upcoming<'a>(&self, episodes: &'a [Item], played: impl Fn(&Item) -> bool, n: usize) -> Vec<&'a Item> {
        let watched = |e: &Item| self.seen.contains(&e.id) || played(e);
        let list: Vec<&Item> = episodes.iter().filter(|e| self.episodes.contains(&e.id)).collect();
        let start = list.iter().rposition(|e| watched(e)).map_or(0, |i| i + 1);
        list.into_iter().skip(start).take(n).collect()
    }

    /// (watched again, all of them). Counts what was watched elsewhere too.
    fn progress(&self, episodes: &[Item]) -> (usize, usize) {
        let list = episodes.iter().filter(|e| self.episodes.contains(&e.id));
        let done = list.clone().filter(|e| self.seen.contains(&e.id) || e.played()).count();
        (done, list.count())
    }

    /// "Rewatching · 3 of 28", "Rewatching Season 2".
    fn label(&self, episodes: &[Item]) -> String {
        let what = if self.season.is_empty() { "Rewatching".to_string() } else { format!("Rewatching {}", self.season) };
        match self.progress(episodes) {
            (0, _) => what,
            (done, total) => format!("{what} · {done} of {total}"),
        }
    }

    /// Notes that `id` was finished, if it belongs to this rewatch and
    /// wasn't seen yet.
    fn see(&mut self, id: &str) -> Option<Seen> {
        if !self.episodes.iter().any(|e| e == id) || self.seen.iter().any(|e| e == id) {
            return None;
        }
        self.seen.push(id.to_string());
        Some(Seen { started: self.started, last: self.over() || self.episodes.last().is_some_and(|e| e == id) })
    }

    /// An episode, or a season's, are to be seen (again).
    fn unsee(&mut self, id: &str) {
        let of_season: HashSet<&String> =
            self.episodes.iter().zip(&self.season_ids).filter(|(_, s)| *s == id).map(|(e, _)| e).collect();
        self.seen.retain(|e| e != id && !of_season.contains(e));
    }

    /// Whether it still waits to be counted, now that nothing is left to
    /// watch. `looks`: what was watched elsewhere is looked for.
    fn waits(&self, looks: bool, now: i64) -> bool {
        looks && self.ended.is_none_or(|at| now - at <= COUNT_SECS)
    }

    fn over(&self) -> bool {
        self.seen.len() >= self.episodes.len()
    }
}

/// The rewatches going on, by [`key`].
#[derive(Default)]
pub struct Rewatches {
    all: Mutex<Option<HashMap<String, Rewatch>>>,
    /// Those whose episodes are being marked unwatched right now.
    busy: Mutex<Vec<String>>,
    /// Held while [`crate::set_back`] reads and saves.
    pub(crate) set_back: Mutex<()>,
}

/// While it lives, nothing else marks the episodes of this rewatch.
struct Busy<'a>(&'a Rewatches, String);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| *k != self.1);
    }
}

impl Rewatches {
    pub const fn new() -> Self {
        Self { all: Mutex::new(None), busy: Mutex::new(Vec::new()), set_back: Mutex::new(()) }
    }

    /// Reads what was saved, when the app starts.
    pub fn load(&self, store: &Store) {
        match store.get(KEY) {
            Ok(saved) => {
                if let Ok(mut all) = self.all.lock() {
                    *all = saved;
                }
            }
            Err(e) => log::warn!("couldn't read the rewatches: {e}"),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Rewatch>) -> T) -> Option<T> {
        self.all.lock().ok().map(|mut all| f(all.get_or_insert_default()))
    }

    /// `None` while its episodes are being marked already.
    fn busy(&self, key: &str) -> Option<Busy<'_>> {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if busy.iter().any(|k| k == key) {
            return None;
        }
        busy.push(key.to_owned());
        Some(Busy(self, key.to_owned()))
    }

    /// Episodes whose rewatch is still starting. Their downloads may still say
    /// watched, which must not get them deleted.
    pub fn starting(&self) -> HashSet<String> {
        self.with(|all| {
            let starting = all.values().filter(|r| r.starting);
            starting.flat_map(|r| r.episodes.iter().filter(|e| !r.seen.contains(e)).cloned()).collect()
        })
        .unwrap_or_default()
    }
}

/// Changes the list and saves it, under one lock so writes land in order.
fn change<T>(host: &impl Host, f: impl FnOnce(&mut HashMap<String, Rewatch>) -> T) -> Option<T> {
    host.rewatches().with(|all| {
        let out = f(all);
        if let Err(e) = host.store().set(KEY, all) {
            log::warn!("couldn't save the rewatches: {e}");
        }
        out
    })
}

/// Rewatches are kept per Jellyfin user and series (or film).
fn key(user: &str, id: &str) -> String {
    format!("{user}/{id}")
}

fn my_key(host: &impl Host, id: &str) -> Option<String> {
    Some(key(&host.user_id()?, id))
}

/// The rewatch of `id` by the signed-in user, and its key.
fn active(host: &impl Host, id: &str) -> Option<(String, Rewatch)> {
    let key = my_key(host, id)?;
    let r = host.rewatches().with(|all| all.get(&key).cloned())??;
    Some((key, r))
}

/// The [`key`] of the rewatch `item` could belong to.
fn key_for(host: &impl Host, item: &Item) -> Option<String> {
    let id = item.series_id.as_deref().filter(|s| !s.is_empty()).unwrap_or(&item.id);
    // Signed out (a download, offline): whoever is watching it again.
    my_key(host, id).or_else(|| {
        let any = key("", id);
        host.rewatches().with(|all| all.keys().find(|k| k.ends_with(&any)).cloned()).flatten()
    })
}

/// Notes `item` as seen, and ends its rewatch if it was the last one.
fn see_in(all: &mut HashMap<String, Rewatch>, key: &str, item: &Item) -> Option<Seen> {
    let r = all.get_mut(key)?;
    let seen = r.see(&item.id);
    if r.over() {
        all.remove(key);
    }
    seen
}

/// `item` was watched to the end: whether that was part of a rewatch.
pub fn finished(host: &impl Host, item: &Item) -> Option<Seen> {
    let key = key_for(host, item)?;
    if !host.rewatches().with(|all| all.contains_key(&key))? {
        return None;
    }
    change(host, |all| see_in(all, &key, item)).flatten()
}

/// What [`finished`] would answer for each of `items` in turn. Changes
/// nothing.
pub fn would_finish(host: &impl Host, items: &[Item]) -> Vec<Option<Seen>> {
    let mut all = host.rewatches().with(|all| all.clone()).unwrap_or_default();
    items.iter().map(|i| see_in(&mut all, &key_for(host, i)?, i)).collect()
}

/// Whether a title is being watched again.
pub fn is_active(host: &impl Host, id: &str) -> bool {
    active(host, id).is_some()
}

/// The next `n` episodes of a show if it is being watched again, and the ids of
/// those set back to unwatched. `user`: whose `episodes` these are.
/// `played_here`: watched here, not yet on the server.
pub fn going_on(host: &impl Host, user: &str, series: &str, episodes: &[Item], played_here: &HashSet<String>, n: usize) -> (Vec<Item>, HashSet<String>) {
    let next = upcoming(host, series, episodes, played_here, n).into_iter().cloned().collect();
    (next, back(host, user, series, episodes, played_here))
}

/// The `episodes` of `series` that `user` set back to unwatched. None once
/// somebody else is signed in: which ones a rewatch has unwatched is only known
/// of who is.
fn back(host: &impl Host, user: &str, series: &str, episodes: &[Item], played_here: &HashSet<String>) -> HashSet<String> {
    let rewatching = active(host, series).map(|(_, r)| r.episodes.into_iter().collect()).unwrap_or_default();
    if host.user_id().as_deref() != Some(user) {
        return HashSet::new();
    }
    crate::set_back::look(host, user, series, episodes, played_here, &rewatching)
}

fn upcoming<'a>(host: &impl Host, series: &str, episodes: &'a [Item], played_here: &HashSet<String>, n: usize) -> Vec<&'a Item> {
    active(host, series)
        .map(|(_, r)| r.upcoming(episodes, |e| e.played() || played_here.contains(&e.id), n))
        .unwrap_or_default()
}

/// The episodes a synced show should have downloaded. A season watched again
/// comes first: it can sit before watched ones. So can episodes set back to
/// unwatched, which are next. `user`: whose `episodes` these are.
pub fn targets<'a>(host: &impl Host, user: &str, series: &str, episodes: &'a [Item], played_here: &HashSet<String>, n: usize) -> Vec<&'a Item> {
    let mut targets = upcoming(host, series, episodes, played_here, n);
    let back = back(host, user, series, episodes, played_here);
    for e in set_back(episodes, played_here, &HashSet::new(), &back, n).into_iter().chain(sync_targets(episodes, played_here, n)) {
        if !targets.iter().any(|t| t.id == e.id) {
            targets.push(e);
        }
    }
    targets
}

/// All of `id` was marked watched at `at`, which ends its rewatch, but not one
/// begun since.
pub(crate) fn over_since(host: &impl Host, id: &str, at: i64) {
    let Some(key) = my_key(host, id) else { return };
    let is_over = |all: &HashMap<String, Rewatch>| all.get(&key).is_some_and(|r| r.started <= at);
    if host.rewatches().with(|all| is_over(all)) == Some(true) {
        change(host, |all| {
            if is_over(all) {
                all.remove(&key);
            }
        });
    }
}

/// The watched marks of these titles, seasons or episodes were changed by
/// hand.
pub fn marked(host: &impl Host, ids: &[String], played: bool) {
    let Some(user) = my_key(host, "") else { return };
    let whole: Vec<String> = ids.iter().map(|id| format!("{user}{id}")).collect();
    let touched = host.rewatches().with(|all| {
        whole.iter().any(|key| all.contains_key(key))
            || (!played && all.iter().any(|(k, r)| k.starts_with(&user) && (r.seen.iter().chain(&r.season_ids)).any(|e| ids.contains(e))))
    });
    if touched != Some(true) {
        return;
    }
    change(host, |all| match played {
        // All of it: the rewatch is over.
        true => {
            all.retain(|k, _| !whole.contains(k));
        }
        // To be seen (again).
        false => {
            for (k, r) in all.iter_mut().filter(|(k, _)| k.starts_with(&user)) {
                if whole.contains(k) {
                    r.seen.clear();
                } else {
                    ids.iter().for_each(|id| r.unsee(id));
                }
            }
        }
    });
}

/// A title's rewatch as it was, for an Undo that brings it back.
#[derive(Debug, Clone, Default)]
pub struct Kept(Option<(String, Rewatch)>);

pub fn keep(host: &impl Host, id: &str) -> Kept {
    Kept(active(host, id))
}

/// [`keep`] for the rewatch that `item` could belong to.
pub fn keep_for(host: &impl Host, item: &Item) -> Kept {
    keep(host, item.series_id.as_deref().filter(|s| !s.is_empty()).unwrap_or(&item.id))
}

/// Puts the rewatch back, unless a newer one took over. What was seen in
/// it since stays seen.
pub fn put_back(host: &impl Host, kept: Kept) {
    let Some((key, r)) = kept.0 else { return };
    change(host, |all| match all.get_mut(&key) {
        Some(now) if now.started == r.started => {
            for e in &r.seen {
                now.see(e);
            }
        }
        Some(_) => {}
        None => {
            all.insert(key, r);
        }
    });
}

/// [`put_back`] for the Undo of a mark of `ids`: the other episodes stay as
/// they are now, as an Undo of theirs may have come first.
pub fn undone(host: &impl Host, mut kept: Kept, ids: &[String]) {
    // All of them were marked again since.
    if ids.is_empty() {
        return;
    }
    if let Some((key, r)) = &mut kept.0
        && host.rewatches().with(|all| all.contains_key(key)) == Some(true)
    {
        r.seen.retain(|e| ids.contains(e));
    }
    put_back(host, kept);
}

/// What the details page shows of a rewatch.
#[derive(Debug, Default)]
pub struct Shown {
    /// "Rewatching · 3 of 28", in place of Watched. Empty: not rewatching.
    pub label: String,
    /// The episode Play starts. Jellyfin's own Next Up looks past a season
    /// that is watched again while later ones stay watched.
    pub next: Option<Item>,
}

/// Looks up the rewatch of an open series. One request, and only while
/// there is a rewatch.
pub async fn shown<H: Host>(host: &Arc<H>, client: &Client, series: &str) -> Shown {
    let Some((key, r)) = active(&**host, series) else { return Shown::default() };
    if client.is_remembered() {
        let episodes = client.episodes(series, None).await.unwrap_or_default();
        return Shown { label: r.label(&episodes), next: r.upcoming(&episodes, Item::played, 1).first().map(|e| (*e).clone()) };
    }
    finish_start(host, client, &key, series, &r).await;
    let episodes = match client.episodes(series, None).await {
        Ok(e) => e,
        Err(e) => {
            log::info!("episodes of the rewatch of {series}: {e}");
            return Shown { label: r.label(&[]), next: None };
        }
    };
    if ended(&r, &episodes) {
        end(&**host, &key, &r);
        return Shown::default();
    }
    goes_on(&**host, &key, &r);
    Shown { label: r.label(&episodes), next: r.upcoming(&episodes, Item::played, 1).first().map(|e| (*e).clone()) }
}

/// Whether nothing is left to watch: the rest was watched elsewhere, or is
/// gone from the library. Never while it is still starting: episodes not
/// begun again yet look the same.
fn ended(r: &Rewatch, episodes: &[Item]) -> bool {
    if r.starting {
        return false;
    }
    let (done, total) = r.progress(episodes);
    done == total && now_unix() - r.started > SETTLE_SECS
}

/// Nothing is left of `r`. What was watched on another device or marked by
/// hand still counts for AniList once the app comes across it, which ends the
/// rewatch. If it doesn't, it is dropped after a while.
fn end(host: &impl Host, key: &str, r: &Rewatch) {
    let now = now_unix();
    if !r.waits(host.looks_elsewhere(), now) {
        forget(host, key, r.started);
    } else if r.ended.is_none() {
        set_ended(host, key, r.started, Some(now));
        host.look_elsewhere();
    }
}

/// Something of `r` is left to watch, maybe since an Undo.
fn goes_on(host: &impl Host, key: &str, r: &Rewatch) {
    if r.ended.is_some() {
        set_ended(host, key, r.started, None);
    }
}

fn set_ended(host: &impl Host, key: &str, started: i64, ended: Option<i64>) {
    change(host, |all| {
        if let Some(r) = all.get_mut(key).filter(|r| r.started == started) {
            r.ended = ended;
        }
    });
}

/// Finishes a start that was cut off, now that the server answers. One
/// still going on is left alone.
async fn finish_start<H: Host>(host: &Arc<H>, client: &Client, key: &str, id: &str, r: &Rewatch) {
    if !r.starting || now_unix() - r.started < SETTLE_SECS {
        return;
    }
    // Suspended, an app can take longer than that to start one.
    let Some(_busy) = host.rewatches().busy(key) else { return };
    let work = async {
        let episodes = client.episodes(id, None).await?;
        // One that is unwatched already may have been begun: its position stays.
        let watched: Vec<Was> = r.left(&episodes).into_iter().filter(|e| e.played()).cloned().map(Was::from).collect();
        for chunk in watched.chunks(AT_ONCE) {
            unwatch(client, chunk).await.into_iter().collect::<jellyfin::Result<()>>()?;
        }
        let watched: Vec<String> = watched.into_iter().map(|e| e.id).collect();
        let begun = episodes.iter().filter(|e| !e.played() && r.episodes.contains(&e.id) && !r.seen.contains(&e.id));
        Ok::<_, jellyfin::Error>((watched, begun.map(|e| e.id.clone()).collect::<Vec<_>>()))
    };
    match work.await {
        Ok((watched, begun)) => {
            host.unwatch_downloads(&watched);
            host.downloads_not_watched(&begun);
            started_fully(&**host, key, r.started);
            // No Undo here: a question about other shows can come back.
            host.check_downloads();
        }
        Err(e) => log::info!("couldn't finish starting the rewatch of {id}: {e}"),
    }
}

fn started_fully(host: &impl Host, key: &str, started: i64) {
    change(host, |all| {
        if let Some(r) = all.get_mut(key).filter(|r| r.started == started) {
            r.starting = false;
            r.last_played.clear();
        }
    });
}

/// Drops the rewatch, unless a newer one took over.
fn forget(host: &impl Host, key: &str, started: i64) {
    change(host, |all| {
        if all.get(key).is_some_and(|r| r.started == started) {
            all.remove(key);
        }
    });
}

/// The next episodes of the latest rewatches, newest first, for Home's Next
/// Up: Jellyfin leaves out a show with nothing watched yet, and one whose
/// later seasons are watched.
async fn next_up<H: Host>(host: &Arc<H>, client: &Client) -> Vec<Item> {
    let Some(user) = my_key(&**host, "") else { return Vec::new() };
    let mut mine: Vec<(String, Rewatch)> = host
        .rewatches()
        .with(|all| all.iter().filter_map(|(k, r)| Some((k.strip_prefix(&user)?.to_string(), r.clone()))).collect())
        .unwrap_or_default();
    mine.sort_by_key(|(_, r)| std::cmp::Reverse(r.started));
    // A film being watched again has no episodes to list.
    mine.retain(|(id, r)| r.episodes.first() != Some(id));
    // At once, and only a few: Home waits for it.
    let cut_off = mine.iter().filter(|(_, r)| r.starting).take(HOME_MAX).cloned();
    join_all(
        cut_off
            .map(|(id, r)| {
                let (host, client, key) = (host.clone(), client.clone(), format!("{user}{id}"));
                async move { finish_start(&host, &client, &key, &id, &r).await }
            })
            .collect(),
    )
    .await;
    let (next, asked) = continue_with(client, &mine).await;
    for (id, r, over) in asked {
        let key = format!("{user}{id}");
        if over { end(&**host, &key, &r) } else { goes_on(&**host, &key, &r) }
    }
    next
}

/// Home's Next Up as Jellyfin has it, with the shows being watched again in
/// front: those go on from there.
pub async fn with_next_up<H: Host>(host: &Arc<H>, client: &Client, mut next_up: Vec<Item>) -> Vec<Item> {
    let mut again = self::next_up(host, client).await;
    next_up.retain(|n| !again.iter().any(|a| a.series_id == n.series_id));
    again.append(&mut next_up);
    again
}

/// The next episode of each of `rewatches`, at most [`HOME_MAX`], and the
/// rewatches it asked about with whether they have ended: those don't take
/// the place of one still going on.
async fn continue_with(client: &Client, rewatches: &[(String, Rewatch)]) -> (Vec<Item>, Vec<(String, Rewatch, bool)>) {
    let (mut next, mut asked) = (Vec::new(), Vec::new());
    for some in rewatches.chunks(HOME_MAX) {
        let lists = join_all(
            some.iter()
                .map(|(id, _)| {
                    let (client, id) = (client.clone(), id.clone());
                    async move { client.episodes(&id, None).await }
                })
                .collect(),
        )
        .await;
        let mut failed = false;
        for ((id, r), list) in some.iter().zip(lists) {
            let Ok(episodes) = list else {
                failed = true;
                continue;
            };
            let over = ended(r, &episodes);
            asked.push((id.clone(), r.clone(), over));
            if !over {
                next.extend(r.upcoming(&episodes, Item::played, 1).into_iter().cloned());
            }
        }
        // Home isn't held up by a server that doesn't answer.
        if failed || next.len() >= HOME_MAX {
            break;
        }
    }
    next.truncate(HOME_MAX);
    (next, asked)
}

// ----- The button -----------------------------------------------------------------

/// A row of the button's menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// `None`: the whole show.
    pub season: Option<String>,
    pub name: String,
    pub episodes: u32,
}

/// What of a series can be watched again: once every season is watched
/// (Specials aside), the whole show, then each season when there are more.
pub fn choices(seasons: &[Item]) -> Vec<Choice> {
    let regular: Vec<&Item> = seasons
        .iter()
        .filter(|s| s.index_number != Some(0) && s.location_type.as_deref() != Some("Virtual"))
        .collect();
    if regular.is_empty() || !regular.iter().all(|s| s.played()) {
        return Vec::new();
    }
    let count = |s: &Item| s.child_count.unwrap_or(0);
    let mut out =
        vec![Choice { season: None, name: "All seasons".into(), episodes: regular.iter().map(|s| count(s)).sum() }];
    if regular.len() > 1 {
        out.extend(regular.iter().map(|s| Choice { season: Some(s.id.clone()), name: s.name.clone(), episodes: count(s) }));
    }
    out
}

impl Choice {
    /// A film: offered once AniList has it as completed, or Simkl if it keeps
    /// rewatches, since playing it again only makes a difference there.
    pub fn film() -> Self {
        Self { season: None, name: String::new(), episodes: 0 }
    }

    /// "12 episodes", or empty.
    pub fn detail(&self) -> String {
        match self.episodes {
            0 => String::new(),
            1 => "1 episode".into(),
            n => format!("{} episodes", thousands(n)),
        }
    }
}

/// What is asked when the first episode of a finished show is played again
/// without the Rewatch button.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub series: String,
    pub title: String,
    /// What can be started over, the likeliest first. Never empty.
    pub choices: Vec<Choice>,
    /// Which services count it.
    counted: Services,
}

impl Offer {
    /// "You've finished Severance. Starting over marks its episodes unwatched."
    pub fn detail(&self) -> String {
        // A later season alone, so say which.
        let what = match self.choices.as_slice() {
            [Choice { season: Some(_), name, .. }] => format!("the episodes of {name}"),
            _ => "its episodes".into(),
        };
        let on = self.counted;
        let counts = match (on.any(), on.several()) {
            (false, _) => String::new(),
            (true, several) => format!(", and {} {} a rewatch as you go", on.names(), if several { "count" } else { "counts" }),
        };
        format!("You've finished {}. Starting over marks {what} unwatched{counts}.", self.title)
    }
}

/// Whether playing `item` should ask to start a rewatch. Only an episode that
/// was watched costs requests. `simkl_keeps`: the user has Simkl keep rewatches.
pub async fn offer<H: Host>(host: &Arc<H>, client: &Client, item: &Item, simkl_keeps: bool) -> Option<Offer> {
    let given = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
    if item.kind != ItemKind::Episode || !item.played() || item.parent_index_number == Some(0) {
        return None;
    }
    let (series, season) = (given(&item.series_id)?, given(&item.season_id)?);
    // One is going on already.
    if !shown(host, client, &series).await.label.is_empty() {
        return None;
    }
    let (seasons, episodes) = tokio::join!(client.seasons(&series), client.episodes(&series, Some(&season)));
    let failed = |e: &jellyfin::Error| log::info!("whether to ask for a rewatch of {series}: {e}");
    let choices = choices_at(&seasons.inspect_err(failed).ok()?, &episodes.inspect_err(failed).ok()?, item);
    let connected = crate::tracking::connected_services();
    let counted = if simkl_keeps { connected } else { connected.without(Services::of(|s| s == Service::Simkl)) };
    let title = item.series_name.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "this series".into());
    (!choices.is_empty()).then_some(Offer { series, title, choices, counted })
}

/// What can be started over where `item` is played, `episodes` being its
/// season's: nothing but at the first episode of a season. At the start of the
/// show that is all of it, or only that season; further on, only the season.
fn choices_at(seasons: &[Item], episodes: &[Item], item: &Item) -> Vec<Choice> {
    let first = episodes.iter().find(|e| e.parent_index_number != Some(0) && has_file(e));
    // Another version of it has an id of its own, but the same number.
    let same = |e: &Item| e.id == item.id || (e.index_number.is_some() && e.index_number == item.index_number);
    if !first.is_some_and(|e| e.played() && same(e)) {
        return Vec::new();
    }
    let mut all = choices(seasons);
    match all.iter().position(|c| c.season.is_some() && c.season == item.season_id) {
        // Its first season comes right after "All seasons".
        Some(1) => all.truncate(2),
        Some(i) => all = vec![all.swap_remove(i)],
        // One season: the whole show is all there is.
        None => all.truncate(1),
    }
    all
}

/// A film is watched again: played from the start.
pub fn start_film<H: Host>(host: &Arc<H>, id: &str) {
    let Some(key) = my_key(&**host, id) else { return };
    host.film_again(id);
    let r = Rewatch { started: now_unix(), episodes: vec![id.to_owned()], ..Default::default() };
    change(&**host, |all| all.insert(key, r));
}

/// A rewatch that has just begun, for its Undo.
#[derive(Debug, Clone)]
pub struct Started {
    key: String,
    rewatch: Rewatch,
    /// Those that starting over changed, as they were.
    was: Vec<Was>,
    downloads: Vec<Before>,
}

impl Started {
    pub fn episodes(&self) -> &[String] {
        &self.rewatch.episodes
    }

    /// When, which tells it from the title's other rewatches.
    pub(crate) fn started(&self) -> i64 {
        self.rewatch.started
    }

    /// Those that starting over changed.
    pub(crate) fn changed(&self) -> Vec<String> {
        self.was.iter().map(|e| e.id.clone()).collect()
    }

    /// "Rewatching Severance, Season 2". `syncs`: it auto-downloads.
    pub fn message(&self, title: &str, syncs: bool) -> String {
        let season = &self.rewatch.season;
        let of = if season.is_empty() { title.to_owned() } else { format!("{title}, {season}") };
        let more = if syncs { ". Auto-download gets the episodes again" } else { "" };
        format!("Rewatching {of}{more}")
    }
}

/// Starts a show, or the season `season` with its id and name, over: its
/// episodes become unwatched.
pub async fn start<H: Host>(host: &Arc<H>, client: &Client, id: &str, season: Option<(String, String)>) -> jellyfin::Result<Started> {
    let started = now_unix();
    let key = my_key(&**host, id).ok_or(jellyfin::Error::Unauthorized)?;
    let Some(_busy) = host.rewatches().busy(&key) else {
        return Err(jellyfin::Error::Playback("it is just being started".into()));
    };
    let (season_id, season) = season.unzip();
    let list: Vec<Item> = client
        .episodes(id, season_id.as_deref())
        .await?
        .into_iter()
        .filter(|e| e.kind == ItemKind::Episode && e.parent_index_number != Some(0) && has_file(e))
        .collect();
    if list.is_empty() {
        return Err(jellyfin::Error::Playback("it has no episodes".into()));
    }
    let rewatch = Rewatch {
        started,
        season: season.unwrap_or_default(),
        episodes: list.iter().map(|e| e.id.clone()).collect(),
        season_ids: list.iter().map(|e| e.season_id.clone().unwrap_or_default()).collect(),
        seen: Vec::new(),
        starting: true,
        last_played: list.iter().map(|e| e.user_data.as_ref().and_then(|u| u.last_played_date.clone())).collect(),
        ended: None,
    };
    // One that came out since has nothing to begin again.
    let was: Vec<Was> = list.into_iter().map(Was::from).filter(|e| e.played || e.ticks > 0).collect();
    // First, so quitting halfway doesn't lose it.
    change(&**host, |all| all.insert(key.clone(), rewatch.clone()));
    match apply(client, &was, false).await {
        Ok(()) => {
            host.unwatched_here(&rewatch.episodes);
            // Here, not once the page hears of it: quitting comes first then.
            let downloads = host.unwatch_downloads(&rewatch.episodes);
            started_fully(&**host, &key, started);
            Ok(Started { key, rewatch, was, downloads })
        }
        Err(Failed { error, left }) => {
            // With some left unwatched it goes on later instead.
            if left.is_empty() {
                forget(&**host, &key, started);
            } else {
                host.unwatched_here(&rewatch.episodes);
            }
            Err(error)
        }
    }
}

/// Undo: every episode is as it was. If that fails the rewatch goes on.
pub async fn undo<H: Host>(host: &Arc<H>, client: &Client, begun: &Started) -> jellyfin::Result<()> {
    let mut tried = 0;
    for chunk in begun.was.chunks(AT_ONCE) {
        tried += chunk.len();
        if let Some((_, error)) = restore(client, chunk).await.into_iter().next() {
            // To be watched again after all.
            for again in begun.was[..tried].chunks(AT_ONCE) {
                for e in unwatch(client, again).await.into_iter().filter_map(Result::err) {
                    log::warn!("couldn't go on with a rewatch: {e}");
                }
            }
            return Err(error);
        }
    }
    forget(&**host, &begun.key, begun.rewatch.started);
    host.downloads_rewatched(&begun.downloads);
    Ok(())
}

/// Makes episodes unwatched, each on its own: that keeps its play count and
/// last-played date, which marking a whole show unwatched clears.
async fn unwatch(client: &Client, episodes: &[Was]) -> Vec<jellyfin::Result<()>> {
    let one = |e: &Was| {
        let (client, id, date) = (client.clone(), e.id.clone(), e.last_played.clone());
        // With its date: without, Jellyfin drops the date and the count of
        // one that was only marked watched.
        async move { client.unwatch(&id, 0, date.as_deref()).await }
    };
    join_all(episodes.iter().map(one).collect()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::UserData;

    fn item(id: &str, number: i32, played: bool) -> Item {
        Item {
            id: id.into(),
            name: format!("Season {number}"),
            index_number: Some(number),
            user_data: Some(UserData { played, ..Default::default() }),
            ..Default::default()
        }
    }

    fn rewatch(episodes: &[&str]) -> Rewatch {
        Rewatch { episodes: episodes.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    fn ids(list: Vec<&Item>) -> Vec<&str> {
        list.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn a_season_between_watched_ones_is_next() {
        // Season 2 (b1 to b3) again, while seasons 1 and 3 stay watched.
        let eps = [item("a1", 1, true), item("b1", 1, false), item("b2", 2, false), item("b3", 3, false), item("c1", 1, true)];
        let mut r = rewatch(&["b1", "b2", "b3"]);
        assert_eq!(ids(r.upcoming(&eps, Item::played, 2)), ["b1", "b2"]);
        assert_eq!(r.see("b1"), Some(Seen { started: 0, last: false }));
        // The server may not have it as watched yet.
        assert_eq!(ids(r.upcoming(&eps, Item::played, 2)), ["b2", "b3"]);
        assert_eq!(ids(r.upcoming(&eps, |e| e.id == "b2", 2)), ["b3"]);
        assert!(ids(r.upcoming(&eps, |e| e.id == "b3", 2)).is_empty());
    }

    #[test]
    fn each_episode_counts_once() {
        let mut r = rewatch(&["b1", "b2"]);
        assert!(r.see("b1").is_some_and(|s| !s.last));
        assert_eq!(r.see("b1"), None, "seen already");
        assert_eq!(r.see("a1"), None, "not part of it");
        assert!(!r.over());
        assert!(r.see("b2").is_some_and(|s| s.last));
        assert!(r.over());
    }

    #[test]
    fn unwatched_again_by_hand() {
        let mut r = Rewatch { season_ids: vec!["b".into(), "b".into(), "c".into()], ..rewatch(&["b1", "b2", "c1"]) };
        for e in ["b1", "b2", "c1"] {
            r.see(e);
        }
        r.unsee("b1");
        assert_eq!(r.seen, ["b2", "c1"]);
        r.unsee("b");
        assert_eq!(r.seen, ["c1"]);
    }

    #[test]
    fn labels() {
        let eps = [item("b1", 1, false), item("b2", 2, true), item("b3", 3, false)];
        let mut r = rewatch(&["b1", "b3"]);
        assert_eq!(r.label(&eps), "Rewatching");
        r.see("b1");
        assert_eq!(r.label(&eps), "Rewatching · 1 of 2");
        r.season = "Season 2".into();
        assert_eq!(r.label(&eps), "Rewatching Season 2 · 1 of 2");
    }

    #[test]
    fn offered_once_every_season_is_watched() {
        let names = |c: Vec<Choice>| c.into_iter().map(|c| c.name).collect::<Vec<_>>();
        // Unwatched Specials don't hold it back, and aren't part of it.
        let specials = item("s0", 0, false);
        assert_eq!(names(choices(&[specials.clone(), item("s1", 1, true)])), ["All seasons"]);
        assert_eq!(
            names(choices(&[specials.clone(), item("s1", 1, true), item("s2", 2, true)])),
            ["All seasons", "Season 1", "Season 2"]
        );
        assert!(choices(&[item("s1", 1, true), item("s2", 2, false)]).is_empty());
        assert!(choices(&[specials]).is_empty());
    }

    #[test]
    fn asked_at_the_first_episode_of_a_season() {
        let seasons = [item("s0", 0, false), item("s1", 1, true), item("s2", 2, true), item("s3", 3, true)];
        let of = |season: &str, id: &str, number: i32, played: bool| Item {
            season_id: Some(season.into()),
            parent_index_number: season[1..].parse().ok(),
            ..item(id, number, played)
        };
        let names = |seasons: &[Item], episodes: &[Item], played: &Item| {
            choices_at(seasons, episodes, played).into_iter().map(|c| c.name).collect::<Vec<_>>()
        };
        let one = [of("s1", "a1", 1, true), of("s1", "a2", 2, true)];
        assert_eq!(names(&seasons, &one, &one[0]), ["All seasons", "Season 1"]);
        assert_eq!(names(&seasons[..2], &one, &one[0]), ["All seasons"], "the only season");
        assert!(names(&seasons, &one, &one[1]).is_empty(), "a scene looked up again");
        // Numbered on from season 1, with a special in front.
        let two = [of("s0", "x", 1, true), of("s2", "b1", 13, true), of("s2", "b2", 14, true)];
        assert_eq!(names(&seasons, &two, &two[1]), ["Season 2"]);
        assert_eq!(names(&seasons, &two, &of("s2", "b1-4k", 13, true)), ["Season 2"], "another version");
        // Not finished, or begun again elsewhere.
        assert!(names(&[item("s1", 1, true), item("s2", 2, false)], &one, &one[0]).is_empty());
        assert!(names(&seasons, &[of("s1", "a1", 1, false)], &one[0]).is_empty());
    }

    #[test]
    fn the_question_says_what_starts_over_and_who_counts() {
        let choice = |season: Option<&str>, name: &str| Choice { season: season.map(Into::into), name: name.into(), episodes: 9 };
        let offer = |choices, anilist, simkl| Offer { series: "s".into(), title: "Severance".into(), choices, counted: Services { anilist, simkl, mal: false } };
        assert_eq!(
            offer(vec![choice(None, "All seasons"), choice(Some("s1"), "Season 1")], true, true).detail(),
            "You've finished Severance. Starting over marks its episodes unwatched, and AniList and Simkl count a rewatch as you go."
        );
        assert_eq!(
            offer(vec![choice(Some("s2"), "Season 2")], false, false).detail(),
            "You've finished Severance. Starting over marks the episodes of Season 2 unwatched."
        );
    }

    #[test]
    fn a_cut_off_start_leaves_what_was_watched_since() {
        let played = |id: &str, played, at: Option<&str>| Item {
            user_data: Some(UserData { played, last_played_date: at.map(Into::into), ..Default::default() }),
            ..item(id, 1, played)
        };
        let mut r = Rewatch {
            starting: true,
            last_played: vec![Some("2026-01-01".into()), Some("2026-01-02".into()), Some("2026-01-03".into()), None, None],
            ..rewatch(&["b1", "b2", "b3", "b4", "b5"])
        };
        r.see("b4");
        let eps = [
            played("a1", true, None),
            // Watched again on another device.
            played("b1", true, Some("2026-02-01")),
            // Unwatched already.
            played("b2", false, Some("2026-01-02")),
            played("b3", true, Some("2026-01-03")),
            // Finished here.
            played("b4", true, None),
            // Marked watched without ever being played.
            played("b5", true, None),
        ];
        assert_eq!(ids(r.left(&eps)), ["b2", "b3", "b5"]);
        r.last_played.clear();
        assert_eq!(ids(r.left(&eps)), ["b1", "b2", "b3", "b5"]);
    }

    #[test]
    fn a_rewatch_still_starting_has_not_ended() {
        let eps = [item("b1", 1, true)];
        let mut r = rewatch(&["b1"]);
        assert!(ended(&r, &eps));
        r.starting = true;
        assert!(!ended(&r, &eps));
        // Begun just now: the list may be from before that.
        let r = Rewatch { started: now_unix(), ..rewatch(&["b1"]) };
        assert!(!ended(&r, &eps));
    }

    #[test]
    fn an_ended_rewatch_waits_a_day_to_be_counted() {
        let mut r = rewatch(&["b1"]);
        assert!(!r.waits(false, 1_000), "nobody looks");
        assert!(r.waits(true, 1_000));
        r.ended = Some(1_000);
        assert!(r.waits(true, 1_000 + COUNT_SECS));
        assert!(!r.waits(true, 1_001 + COUNT_SECS));
        // Found meanwhile: the last one ends it.
        assert!(r.see("b1").is_some_and(|s| s.last) && r.over());
    }

    /// A signed-in client for a mock server.
    fn client(srv: &wiremock::MockServer) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo {
            client: "test".into(),
            device: "test".into(),
            device_id: "test".into(),
            version: "1".into(),
        };
        jellyfin::Client::new(&srv.uri(), device).unwrap().with_session(jellyfin::Session {
            access_token: "t".into(),
            user_id: "u".into(),
            user_name: "u".into(),
            server_id: "s".into(),
        })
    }

    /// The newest ones were finished on another device: Home goes on to the
    /// older one still being watched.
    #[tokio::test]
    async fn ended_rewatches_leave_room_on_home() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let mut mine = Vec::new();
        for n in 0..=HOME_MAX {
            let (show, ep) = (format!("s{n}"), format!("e{n}"));
            let items = serde_json::json!({ "Items": [
                { "Id": ep, "Name": "Ep", "Type": "Episode", "UserData": { "Played": n < HOME_MAX } }
            ], "TotalRecordCount": 1 });
            Mock::given(method("GET"))
                .and(path(format!("/Shows/{show}/Episodes")))
                .respond_with(ResponseTemplate::new(200).set_body_json(items))
                .mount(&srv)
                .await;
            mine.push((show, rewatch(&[&ep])));
        }
        let (next, asked) = continue_with(&client(&srv), &mine).await;
        assert_eq!(ids(next.iter().collect()), [format!("e{HOME_MAX}")]);
        assert_eq!(asked.iter().map(|(.., over)| *over).collect::<Vec<_>>(), [vec![true; HOME_MAX], vec![false]].concat());
    }

    /// Two batches of episodes, and the last one isn't changed to `refused`:
    /// all the others are changed and put back.
    async fn refusing(refused: bool) -> (wiremock::MockServer, Vec<Was>) {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let ids: Vec<String> = (1..=AT_ONCE + 2).map(|n| format!("e{n}")).collect();
        for (i, id) in ids.iter().enumerate() {
            for played in [false, true] {
                let refuse = i + 1 == ids.len() && played == refused;
                Mock::given(method("POST"))
                    .and(path(format!("/UserItems/{id}/UserData")))
                    .and(body_partial_json(serde_json::json!({ "Played": played, "LastPlayedDate": "2026-01-01" })))
                    .respond_with(ResponseTemplate::new(if refuse { 403 } else { 204 }))
                    .expect(1)
                    .mount(&srv)
                    .await;
            }
        }
        let was = |id| Was { id, played: true, ticks: 0, last_played: Some("2026-01-01".into()), place: None };
        (srv, ids.into_iter().map(was).collect())
    }

    #[tokio::test]
    async fn a_failed_start_changes_nothing() {
        let (srv, was) = refusing(false).await;
        assert!(apply(&client(&srv), &was, false).await.is_err_and(|f| f.left.is_empty()));
        srv.verify().await;
    }

    #[tokio::test]
    async fn a_rewatch_goes_on_when_its_undo_fails() {
        let (srv, was) = refusing(true).await;
        let app = app(rewatch(&["e1"]));
        let begun = Started { key: "u/show".into(), rewatch: rewatch(&["e1"]), was, downloads: Vec::new() };
        assert!(undo(&app, &client(&srv), &begun).await.is_err());
        assert!(is_active(&*app, "show"));
        srv.verify().await;
    }

    /// One Undo came before that of a later mark, which remembers what the
    /// first one took back.
    #[test]
    fn an_undo_brings_back_only_its_own_episodes() {
        let mut r = rewatch(&["e1", "e2", "e3"]);
        r.see("e1");
        r.see("e3");
        let app = app(r);
        let kept = keep(&*app, "show");
        let seen = |id: &str| app.rewatches.with(|all| all.values().any(|r| r.seen.iter().any(|e| e == id))) == Some(true);
        marked(&*app, &["e1".into(), "e3".into()], false);
        undone(&*app, kept.clone(), &["e3".into()]);
        assert_eq!([seen("e1"), seen("e3")], [false, true]);
        // Gone meanwhile, all of it comes back.
        marked(&*app, &["show".into()], true);
        undone(&*app, kept, &["e3".into()]);
        assert_eq!([seen("e1"), seen("e3")], [true, true]);
    }

    struct App {
        store: Store,
        rewatches: Rewatches,
    }

    impl Host for App {
        fn store(&self) -> &Store {
            &self.store
        }
        fn rewatches(&self) -> &Rewatches {
            &self.rewatches
        }
        fn user_id(&self) -> Option<String> {
            Some("u".into())
        }
        fn looks_elsewhere(&self) -> bool {
            false
        }
        fn look_elsewhere(&self) {}
        fn unwatched_here(self: &Arc<Self>, _: &[String]) {}
        fn unwatch_downloads(self: &Arc<Self>, _: &[String]) -> Vec<Before> {
            Vec::new()
        }
        fn downloads_not_watched(self: &Arc<Self>, _: &[String]) {}
        fn downloads_rewatched(self: &Arc<Self>, _: &[Before]) {}
        fn film_again(self: &Arc<Self>, _: &str) {}
        fn check_downloads(self: &Arc<Self>) {}
    }

    /// Watching "show" again.
    fn app(r: Rewatch) -> Arc<App> {
        let app = Arc::new(App { store: Store::open_in_memory().unwrap(), rewatches: Rewatches::new() });
        change(&*app, |all| all.insert(my_key(&*app, "show").unwrap(), r));
        app
    }

    #[test]
    fn what_was_watched_offline_is_not_next_again() {
        let app = app(rewatch(&["b1", "b2", "b3"]));
        let eps = [item("b1", 1, true), item("b2", 2, false), item("b3", 3, false)];
        let next = |here: &[&str]| ids(upcoming(&*app, "show", &eps, &here.iter().map(|s| s.to_string()).collect(), 5));
        assert_eq!(next(&[]), ["b2", "b3"]);
        assert_eq!(next(&["b2"]), ["b3"]);
        assert!(upcoming(&*app, "another", &eps, &HashSet::new(), 5).is_empty());
    }

    /// They were unwatched all at once, not set back one by one.
    #[test]
    fn auto_download_leaves_what_a_rewatch_skipped() {
        let app = app(rewatch(&["b1", "b2", "b3"]));
        let dated = |id: &str, number, played| {
            let user_data = UserData { played, last_played_date: Some("2026-12-28T20:00:00Z".into()), ..Default::default() };
            Item { user_data: Some(user_data), ..item(id, number, played) }
        };
        let eps = [dated("a1", 1, false), dated("b1", 1, false), dated("b2", 2, true), dated("b3", 3, false), item("c1", 1, false)];
        let of = |user: &str, series: &str| ids(targets(&*app, user, series, &eps, &HashSet::new(), 2));
        assert_eq!(of("u", "show"), ["b3", "c1"], "the first look only remembers");
        let watched = eps.clone().map(|e| Item { user_data: e.user_data.clone().map(|u| UserData { played: true, ..u }), ..e });
        for series in ["show", "another"] {
            assert!(targets(&*app, "u", series, &watched, &HashSet::new(), 2).is_empty());
        }
        assert_eq!(of("u", "show"), ["b3", "a1", "c1"], "a1 isn't part of it");
        assert_eq!(of("u", "another"), ["a1", "b1", "b3", "c1"]);
        for series in ["show", "another"] {
            going_on(&*app, "somebody else", series, &watched, &HashSet::new(), 2);
            assert!(going_on(&*app, "somebody else", series, &eps, &HashSet::new(), 2).1.is_empty(), "not who is signed in");
        }
        let (next, back) = going_on(&*app, "u", "show", &eps, &HashSet::new(), 2);
        assert_eq!((ids(next.iter().collect()), back), (vec!["b3"], ["a1", "c1"].map(String::from).into()));
    }

    /// Their downloads still say watched, which must not delete them.
    #[test]
    fn only_a_rewatch_that_is_starting_guards_its_downloads() {
        let guarded = |starting| {
            let mut r = Rewatch { starting, ..rewatch(&["b1", "b2"]) };
            r.see("b1");
            app(r).rewatches.starting()
        };
        assert_eq!(guarded(true), HashSet::from(["b2".to_owned()]));
        assert!(guarded(false).is_empty());
    }

    #[test]
    fn a_rewatch_is_put_back_by_one_of_its_episodes() {
        let app = app(rewatch(&["b1", "b2"]));
        let episode = Item { series_id: Some("show".into()), ..item("b1", 1, true) };
        let kept = keep_for(&*app, &episode);
        change(&*app, |all| all.clear());
        assert!(!is_active(&*app, "show"));
        put_back(&*app, kept);
        assert!(is_active(&*app, "show"));
        // A film stands for itself.
        assert!(keep_for(&*app, &item("film", 1, true)).0.is_none());
        start_film(&app, "film");
        let film = keep_for(&*app, &item("film", 1, true)).0.unwrap().1;
        assert_eq!(film.episodes, ["film"]);
        assert!((now_unix() - film.started).abs() < 60, "it is told from an older one by this");
    }

    /// The server isn't there, so one that is tried again stays as it is, but
    /// asks. One that began just now is still being started.
    #[tokio::test]
    async fn a_start_is_finished_only_when_it_was_cut_off() {
        let srv = wiremock::MockServer::start().await;
        for (ago, starting, tried) in [(SETTLE_SECS + 5, true, true), (SETTLE_SECS - 5, true, false), (SETTLE_SECS + 5, false, false)] {
            srv.reset().await;
            let r = Rewatch { started: now_unix() - ago, starting, ..rewatch(&["b1"]) };
            let app = app(r.clone());
            finish_start(&app, &client(&srv), &my_key(&*app, "show").unwrap(), "show", &r).await;
            assert_eq!(!srv.received_requests().await.unwrap().is_empty(), tried, "{ago} s, {starting}");
        }
    }
}
