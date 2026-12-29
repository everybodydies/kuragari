//! Auto-download for the whole Watching list on AniList and Simkl ([`Lists`]):
//! every show on it that is in the library keeps its next few episodes
//! downloaded, up to a total for all of them together. A show with its own number goes by that instead and
//! doesn't count toward the total; one left out by hand
//! ([`ShowRule::left_out`]) gets none.
//!
//! When the season on the list runs out of episodes, the first ones of the
//! next season can follow. AniList takes a season off the Watching list once
//! its last episode is watched, and the next one only goes on it with its
//! first: in between, the show is remembered by [`Seasons`].
//!
//! The total covers unwatched episodes this queued ([`Entry::listed`]),
//! waiting or on disk, also those of shows that have since left the list: it
//! is a cap on what builds up. Room is shared out one episode per show at a
//! time, the most recently watched show first. An episode set back to unwatched
//! comes before later ones of its show that are there already, so it goes over
//! the total rather than wait for them: nothing is deleted for it.

use std::cmp::Reverse;

use trackers::anilist::{Followed, ListStatus};

use super::kept_marks::number_of;
use super::shows::was_watched;
use super::*;
use crate::anime_match::LibraryIndex;
use crate::followed::{Episodes, Standings};
use crate::match_fixes::{Choice, SimklChoice};
use crate::tracking::anilist_place;
use crate::versions;

/// What came of the last look at the Watching list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListCheck {
    NotYet,
    Failed,
    /// How many of its shows are in the library.
    Shows(usize),
}

/// What a show's Auto-download menu has selected: its own number, 0 for
/// off, -1 for "as in Settings" (it is on the Watching list).
pub fn menu_value(rule: Option<&ShowRule>, on_list: bool) -> i32 {
    match rule {
        Some(r) if r.sync > 0 => r.sync as i32,
        Some(r) if r.left_out => 0,
        _ if on_list => -1,
        _ => 0,
    }
}

/// Settings' line about the total. `used`: downloads that [`counts`] under it.
pub fn total_text(used: usize, total: u32) -> String {
    format!("{used} of {total} unwatched episodes downloaded or waiting.")
}

/// Settings' line under the switch of a `service`.
pub fn watching_text(list: ListCheck, service: &str) -> String {
    match list {
        ListCheck::Failed => format!("Couldn't read your list from {service}. Trying again in a few minutes."),
        ListCheck::NotYet => format!("Checks your list once Jellyfin and {service} answer."),
        ListCheck::Shows(0) => format!("None of the shows on your {service} list are in your library."),
        ListCheck::Shows(n) => {
            format!("{n} show{} on your {service} list {} in your library.", plural(n), if n == 1 { "is" } else { "are" })
        }
    }
}

/// Whether an entry takes a place under the total.
pub fn counts(e: &Entry, rules: &HashMap<String, ShowRule>) -> bool {
    !e.seen_on_anilist && e.listed && e.auto && !e.played && !e.removed && rules.get(&group_key(&e.item)).is_none_or(|r| r.sync == 0)
}

/// Queued by this and never started, so it can go again without a loss.
fn unstarted(e: &Entry, rules: &HashMap<String, ShowRule>) -> bool {
    let own = rules.get(&group_key(&e.item)).is_some_and(|r| r.sync > 0);
    e.listed && e.auto && !e.replacing && !own && !e.played && !e.removed && e.state == State::Queued && e.file.is_empty() && !e.pending_sync
}

/// The next `n` episodes of the Watching entries in `progress` (AniList id
/// to episodes watched), and the ones AniList has as watched. `place`: an
/// episode's entry and its number there.
pub fn watching_targets<'a>(
    episodes: &'a [Item],
    progress: &HashMap<u64, u32>,
    place: impl Fn(&Item) -> Option<(u64, u32)>,
    played_here: &HashSet<String>,
    n: usize,
) -> (Vec<&'a Item>, HashSet<String>) {
    let mut on_anilist = HashSet::new();
    let mine: Vec<&Item> = episodes
        .iter()
        .filter(|e| match place(e).and_then(|(id, number)| Some((number, *progress.get(&id)?))) {
            Some((number, watched)) => {
                if number <= watched {
                    on_anilist.insert(e.id.clone());
                }
                true
            }
            None => false,
        })
        .collect();
    let seen = played_here.union(&on_anilist).cloned().collect();
    (sync_targets(mine, &seen, n), on_anilist)
}

/// One show of the list with the episodes it should have, next first.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub key: String,
    pub title: String,
    pub episodes: Vec<Item>,
    /// When any of it was last watched (ISO 8601, so it sorts by time).
    pub last_watched: Option<String>,
    /// The ids of the episodes of a rewatch, which weren't set back one by one.
    pub rewatching: HashSet<String>,
}

/// For [`Wanted::last_watched`].
pub fn last_watched(episodes: &[Item]) -> Option<String> {
    episodes.iter().filter_map(|e| e.user_data.as_ref()?.last_played_date.clone()).max()
}

/// The episodes to have in the queue, in order, with `room` places: every
/// show's next one, then every show's second, and so on. `has`: already
/// there and staying, which takes no place here. `ahead`: set back to unwatched
/// while later ones of its show have a place, so it comes first, with room or not.
fn share_out(shows: &[Wanted], room: usize, has: impl Fn(&str) -> bool, ahead: impl Fn(&Item) -> bool) -> Vec<&Item> {
    let mut order: Vec<&Wanted> = shows.iter().collect();
    order.sort_by_cached_key(|s| (Reverse(s.last_watched.clone()), s.title.to_lowercase()));
    let most = order.iter().map(|s| s.episodes.len()).max().unwrap_or(0);
    let (mut queue, others): (Vec<&Item>, Vec<&Item>) = (0..most)
        .flat_map(|i| order.iter().filter_map(move |s| s.episodes.get(i)))
        .filter(|e| !has(&e.id))
        .partition(|e| ahead(e));
    let left = room.saturating_sub(queue.len());
    queue.extend(others.into_iter().take(left));
    queue
}

/// The last episode there is of those `on_list`, and the ones of the season
/// after it, if the library has that one. `entry`: an episode's AniList entry,
/// as AniList can split a season in two; one it doesn't know goes by its season.
fn season_after(
    episodes: &[Item],
    on_list: impl Fn(&Item) -> bool,
    entry: impl Fn(&Item) -> Option<u64>,
) -> Option<(&Item, Vec<&Item>)> {
    let there = |e: &&Item| e.parent_index_number != Some(0) && e.location_type.as_deref() != Some("Virtual");
    let regular: Vec<&Item> = episodes.iter().filter(there).collect();
    let end = regular.iter().rposition(|e| on_list(e))?;
    let after = &regular[end + 1..];
    let end = regular[end];
    let first = after.first()?;
    // Not the one after a season that is missing.
    let (next, last) = first.parent_index_number.zip(end.parent_index_number)?;
    if next != last && next != last + 1 {
        return None;
    }
    let season = |e: &Item| entry(e).ok_or(e.parent_index_number);
    let next = season(first);
    Some((end, after.iter().copied().take_while(|e| season(e) == next).collect()))
}

/// Series id -> AniList id -> whether it was watched to the end and is off the
/// list.
type Entries = HashMap<String, HashMap<u64, bool>>;

/// The seasons on the Watching list as last seen, to go on after them, by whose
/// they are ([`whose`](Self::whose)).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seasons(HashMap<String, Entries>);

impl Seasons {
    /// The accounts on Jellyfin and the service together.
    pub fn whose(account: &Account, there: impl std::fmt::Display) -> String {
        format!("{}/{}/{there}", account.0, account.1)
    }

    /// Remembers `shows` for [`with_left`]. `all`: those that left the list are
    /// among them; otherwise the ones known before stay for when they are.
    pub fn remember(&mut self, whose: &str, shows: &ByShow, all: bool) {
        let known = self.0.entry(whose.into()).or_default();
        if all {
            known.clear();
        }
        for (key, show) in shows {
            let entries = known.entry(key.clone()).or_default();
            entries.extend(&show.left);
            entries.extend(show.progress.keys().map(|id| (*id, false)));
        }
    }

    /// The entries that aren't among `shows` any more, which the service has
    /// to say more about: watched to the end, or given up?
    pub fn gone(&self, shows: &ByShow, whose: &str) -> Vec<u64> {
        let on = |key: &str, id: &u64| shows.get(key).is_some_and(|s| s.progress.contains_key(id));
        let all = self.0.get(whose).into_iter().flatten();
        all.flat_map(|(key, entries)| entries.iter().filter(|(id, done)| !**done && !on(key, id)).map(|(id, _)| *id)).collect()
    }
}

/// A library show with its entries on the Watching list.
#[derive(Debug, Clone)]
pub struct OnList {
    pub series: Item,
    /// AniList id -> episodes watched.
    pub progress: HashMap<u64, u32>,
    /// Entries that have left the list since: whether they were watched to the
    /// end, `false` while AniList hasn't said. Only what follows them counts.
    pub left: HashMap<u64, bool>,
    /// AniList id -> episodes of Simkl's entry, which can go on where AniList
    /// starts another.
    pub lengths: HashMap<u64, u32>,
    /// It is on Simkl's list with all its seasons.
    pub whole: Option<Whole>,
}

/// A show on Simkl's list that isn't one season of AniList's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Whole {
    pub catalog: trackers::simkl::Catalog,
    pub id: u64,
    /// How many episodes, and when the last: the same means nothing changed.
    pub watched: u32,
    pub last_watched_at: Option<String>,
    /// An anime AniList has no id for. It is some season of the show, which
    /// one only Jellyfin can tell.
    pub anime: bool,
}

/// Watching entries by the library show they belong to (its series id).
pub type ByShow = HashMap<String, OnList>;

/// Adds the entries that were on the list `before` and were watched to the
/// end. `standings`: of those [`gone`](Seasons::gone), `None` if AniList
/// didn't answer.
pub fn with_left(mut shows: ByShow, before: &Seasons, whose: &str, library: &LibraryIndex, standings: Option<&Standings>) -> ByShow {
    for (key, entries) in before.0.get(whose).into_iter().flatten() {
        let Some(series) = library.get(key) else { continue };
        for (&id, &done) in entries {
            if shows.get(key).is_some_and(|s| s.progress.contains_key(&id)) {
                continue;
            }
            let done = match standings {
                _ if done => true,
                None => false,
                Some(s) if s.get(&id).is_some_and(|s| s.status == Some(ListStatus::Completed)) => true,
                // Dropped, paused or taken off.
                Some(_) => continue,
            };
            let show = shows.entry(key.clone()).or_insert_with(|| OnList::new(series));
            show.left.insert(id, done);
        }
    }
    shows
}

impl OnList {
    pub fn new(series: &Item) -> Self {
        OnList { series: series.clone(), progress: HashMap::new(), left: HashMap::new(), lengths: HashMap::new(), whole: None }
    }

    /// Nothing of it is on the list any more.
    pub(super) fn gone(&self) -> bool {
        self.progress.is_empty() && self.whole.is_none()
    }

    /// Adds what the `other` service's list has of the show.
    pub(super) fn join(&mut self, other: &OnList) {
        for (id, n) in &other.progress {
            let p = self.progress.entry(*id).or_default();
            *p = (*p).max(*n);
        }
        for (id, done) in &other.left {
            *self.left.entry(*id).or_default() |= done;
        }
        self.lengths.extend(&other.lengths);
        self.whole = self.whole.take().or_else(|| other.whole.clone());
        // Only gone from one. One that is finished there can go on here, where
        // Simkl's entry is longer.
        self.left.retain(|id, done| *done || !self.progress.contains_key(id));
    }

    /// The show as a whole, unless its seasons on the lists say more.
    fn as_whole(&self) -> Option<&Whole> {
        self.whole.as_ref().filter(|w| !w.anime || (self.progress.is_empty() && self.left.is_empty()))
    }
}

/// The episodes that Simkl counts to an entry past where AniList ends it: the
/// next ones of the same season, up to its length.
fn past_the_end(episodes: &[Item], lengths: &HashMap<u64, u32>, place: impl Fn(&Item) -> Option<(u64, u32)>) -> HashMap<String, (u64, u32)> {
    let mut out = HashMap::new();
    if lengths.is_empty() {
        return out;
    }
    let mut last: Option<(&Item, u64, u32)> = None;
    for e in episodes {
        let holds = crate::tracking::episode_span(e).map_or(1, |(first, last)| last - first + 1);
        if let Some((id, number)) = place(e) {
            last = Some((e, id, number));
        } else if let Some((before, id, number)) = last
            && e.parent_index_number == before.parent_index_number
            && e.index_number.zip(before.index_number_end.or(before.index_number)).is_some_and(|(e, b)| e == b + 1)
            && lengths.get(&id).is_some_and(|all| number < *all)
        {
            // Like AniList's, a file with several episodes goes by its last.
            out.insert(e.id.clone(), (id, number + holds));
            last = Some((e, id, number + holds));
        }
    }
    out
}

/// A show that is on Simkl's list as a whole, before it is known which episodes
/// were watched there.
#[derive(Debug, Clone)]
struct WholeShow {
    key: String,
    whole: Whole,
    /// Those the entry is about, without specials and missing ones.
    episodes: Vec<OnSimkl>,
    /// All seasons the library has of the show.
    seasons: HashSet<i32>,
    /// Those watched as far as Jellyfin, this app and AniList know.
    seen: HashSet<String>,
    /// Those watched here, for [`set_back`].
    here: HashSet<String>,
    /// Those of a rewatch.
    rewatching: HashSet<String>,
    n: usize,
    next_season: bool,
}

/// An episode of a show on Simkl.
#[derive(Debug, Clone)]
struct OnSimkl {
    item: Item,
    /// Its numbers in the entry, for a season the user matched to one of its
    /// own (Fix match).
    flat: Option<Vec<u32>>,
}

/// Which of `episodes` the Simkl entry `id` is about. `fix`: an episode's
/// corrected match.
fn on_entry(episodes: Vec<Item>, id: u64, fix: impl Fn(&Item) -> Option<SimklChoice>) -> Vec<OnSimkl> {
    let mut by_season = false;
    let mut out = Vec::new();
    for item in episodes {
        let flat = match fix(&item) {
            None => None,
            Some(SimklChoice { choice: Choice::Use(p), seasonal }) if p.id == id => {
                by_season |= seasonal;
                let numbers = || crate::tracking::episode_span(&item).map(|(first, last)| (first..=last).filter_map(|n| p.episode(n)).collect());
                seasonal.then(|| numbers().unwrap_or_default())
            }
            // Another entry's, or not tracked.
            Some(_) => continue,
        };
        out.push(OnSimkl { item, flat });
    }
    out.retain(|e| !by_season || e.flat.as_ref().is_some_and(|n| !n.is_empty()));
    out
}

impl WholeShow {
    /// Whether Simkl can know of more.
    fn asks(&self) -> bool {
        !self.whole.anime && self.whole.watched > 0 && self.episodes.iter().any(|e| !self.seen.contains(&e.item.id))
    }

    /// The episodes set back to unwatched. `on_simkl`: those Simkl has as watched.
    fn set_back(&self, on_simkl: &HashSet<String>) -> Vec<Item> {
        let seen: HashSet<String> = self.seen.union(on_simkl).cloned().collect();
        // Which season of the show an anime is, only the last one watched tells.
        let last = self.episodes.iter().rfind(|e| self.whole.anime && seen.contains(&e.item.id));
        let mine = |e: &&Item| last.is_none_or(|l| e.parent_index_number == l.item.parent_index_number);
        let episodes = self.episodes.iter().map(|e| &e.item).filter(mine);
        set_back(episodes, &self.here, &seen, &self.rewatching, self.n).into_iter().cloned().collect()
    }

    /// The next episodes, and those Simkl has as watched.
    fn pick(&self, there: &Episodes) -> (Vec<Item>, HashSet<String>) {
        let on_simkl = |e: &&OnSimkl| {
            if let Some(numbers) = &e.flat {
                return numbers.iter().all(|n| there.flat.contains(n));
            }
            let season = e.item.parent_index_number.and_then(|s| u32::try_from(s).ok()).unwrap_or(1);
            crate::tracking::episode_span(&e.item).is_some_and(|(first, last)| (first..=last).all(|n| there.watched.contains(&(season, n))))
        };
        let on_simkl: HashSet<String> = self.episodes.iter().filter(on_simkl).map(|e| e.item.id.clone()).collect();
        let seen: HashSet<String> = self.seen.union(&on_simkl).cloned().collect();
        let last = self.episodes.iter().rposition(|e| seen.contains(&e.item.id));
        if self.whole.anime && last.is_none() {
            return (Vec::new(), on_simkl);
        }
        // Where the user is on Simkl, if the library has nothing up to there.
        let by_season = self.episodes.iter().any(|e| e.flat.is_some());
        let at = there.watched.iter().filter(|(s, _)| last.is_none() && !by_season && *s > 0).max();
        let at = at.map(|(s, n)| (*s as i32, *n as i32));
        let after = |e: &OnSimkl| e.item.parent_index_number.zip(e.item.index_number) > at;
        let from = last.or_else(|| self.episodes.iter().position(after)).map_or(&[][..], |i| &self.episodes[i..]);
        // Without "Continue with next season", only the one the user is in; and
        // never past a season that is missing and wasn't watched.
        let more = self.next_season && !self.whole.anime;
        let passed = |s: i32| self.seasons.contains(&s) || there.watched.iter().any(|(w, _)| i64::from(*w) == i64::from(s));
        let mut season = at.map(|(s, _)| s).or_else(|| from.first()?.item.parent_index_number);
        let mine = from.iter().map(|e| &e.item).take_while(|e| {
            let next = e.parent_index_number;
            let follows = next == season || next.zip(season).is_some_and(|(next, s)| more && (s + 1..next).all(passed));
            season = next;
            follows
        });
        (sync_targets(mine, &seen, self.n).into_iter().cloned().collect(), on_simkl)
    }
}

/// The season after those on the list, before it is known where the user is in
/// it on AniList.
#[derive(Debug, Clone)]
struct Next {
    /// The show.
    key: String,
    /// The entry before it and the number of the last episode there is of
    /// that, unless it was watched to the end.
    before: Option<(u64, u32)>,
    /// Its AniList entry, if it has one.
    entry: Option<u64>,
    /// Its episodes and their numbers in the entry.
    episodes: Vec<(Item, Option<u32>)>,
    /// How many there is room for.
    n: usize,
    /// Nothing else of the show is on the list.
    alone: bool,
}

pub fn by_show(list: &[Followed], library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> ByShow {
    let mut out = ByShow::new();
    for e in list.iter().filter(|e| e.status == Some(ListStatus::Current)) {
        let Some(m) = library.series_for_anilist(mapper, e.media_id) else { continue };
        let show = out.entry(m.series.id.clone()).or_insert_with(|| OnList::new(m.series));
        show.progress.insert(e.media_id, e.progress);
    }
    out
}

/// What the server says about the shows on the Watching list.
#[derive(Default)]
pub struct Looked {
    pub wanted: Vec<Wanted>,
    /// Shows that weren't checked: theirs stays.
    pub keep: HashSet<String>,
    /// The episodes AniList or Simkl has as watched.
    pub seen: HashSet<String>,
    /// The shows whose watched state is up to date now.
    pub read: HashSet<String>,
    /// Finished downloads that were watched on another device since.
    pub elsewhere: Vec<Item>,
    /// Whether the list of downloads changed.
    pub changed: bool,
    /// The shows that [`left`](OnList::left) the list and have no season to go
    /// on with: nothing to remember any more.
    pub over: HashSet<String>,
    /// What [`Downloads::go_on`] adds.
    next: Vec<Next>,
    /// The same for the shows on Simkl's list as a whole.
    whole: Vec<WholeShow>,
    /// The server went away, so [`wanted`](Self::wanted) isn't all.
    pub away: bool,
}

impl Looked {
    /// What [`Downloads::go_on`] needs to know.
    pub fn asks(&self) -> Asks {
        Asks {
            standings: self.next.iter().flat_map(|n| [n.entry, n.before.map(|(id, _)| id)]).flatten().collect(),
            episodes: self.whole.iter().filter(|w| w.asks()).map(|w| w.whole.clone()).collect(),
        }
    }
}

impl Downloads {
    /// Asks for the episodes of `shows`, and picks the next `n` of each.
    /// `again`: those of a show that is being watched again, given its
    /// episodes and which are watched here, which come first, and the ids of the
    /// whole rewatch ([`crate::rewatch::going_on`]). `next_season`:
    /// whether the season after those on the list follows when they run out,
    /// which takes [`go_on`](Self::go_on) after this.
    pub async fn look_watching(
        &self,
        client: &Client,
        account: &Account,
        shows: &ByShow,
        mapper: &animemap::Mapper,
        n: usize,
        next_season: bool,
        count: WatchedAt,
        again: impl Fn(&str, &[Item], &HashSet<String>) -> (Vec<Item>, HashSet<String>),
    ) -> Looked {
        let mut out = Looked::default();
        let mut slow = false;
        for (key, show) in shows {
            let OnList { series, progress, left, lengths, .. } = show;
            if self.rules().get(key).is_some_and(|r| r.sync_for(Some(account)) > 0 || r.left_out) {
                continue;
            }
            let alone = show.gone();
            if alone && left.values().any(|done| !done) {
                out.keep.insert(key.clone());
                continue;
            }
            let episodes = match versions::episodes(client, key, None).await {
                Ok(e) => e,
                Err(e) if server_is_away(&e) => {
                    log::debug!("watching list check: {e}");
                    // One show can be too much for it; two are the server.
                    if slow {
                        out.away = true;
                        return out;
                    }
                    slow = true;
                    out.keep.insert(key.clone());
                    continue;
                }
                // Only this show fails.
                Err(e) => {
                    log::warn!("couldn't check {key} for the watching list: {e}");
                    out.keep.insert(key.clone());
                    continue;
                }
            };
            // Just marked, with Undo still offered: the end of that asks again.
            if self.is_held(key, account) {
                out.keep.insert(key.clone());
                continue;
            }
            let watched = self.note_watched(account, key, &episodes, count);
            out.changed |= watched.changed;
            out.elsewhere.extend(watched.elsewhere.into_iter().cloned());
            out.read.insert(key.clone());
            let placed = |e: &Item| anilist_place(mapper, e, series, &episodes, |id| progress.contains_key(&id));
            let longer = past_the_end(&episodes, lengths, placed);
            let place = |e: &Item| placed(e).or_else(|| longer.get(&e.id).copied());
            let finished = |id| left.get(&id) == Some(&true);
            let in_finished = |e: &Item| !left.is_empty() && anilist_place(mapper, e, series, &episodes, finished).is_some();
            let in_finished: HashSet<String> = episodes.iter().filter(|e| in_finished(e)).map(|e| e.id.clone()).collect();
            let played = watched.played.union(&in_finished).cloned().collect();
            let (mut upcoming, mut on_anilist) = watching_targets(&episodes, progress, place, &played, n);
            on_anilist.extend(in_finished);
            let (mut next, rewatching) = again(key, &episodes, &watched.played);
            let back: Vec<Item> =
                set_back(episodes.iter().filter(|e| place(e).is_some()), &watched.played, &on_anilist, &rewatching, n).into_iter().cloned().collect();
            if let Some(whole) = show.as_whole() {
                let there = |e: &&Item| e.parent_index_number != Some(0) && e.location_type.as_deref() != Some("Virtual");
                let regular: Vec<Item> = episodes.iter().filter(there).cloned().collect();
                let seen = |e: &&Item| e.played() || watched.played.contains(&e.id) || on_anilist.contains(&e.id);
                let seen = regular.iter().filter(seen).map(|e| e.id.clone()).collect();
                let seasons = regular.iter().filter_map(|e| e.parent_index_number).collect();
                let episodes = on_entry(regular, whole.id, |e| crate::tracking::simkl_fix(e, Some(series)));
                if episodes.iter().all(|e| e.flat.is_none()) {
                    // All its seasons are on the list.
                    upcoming.clear();
                }
                let here = watched.played.clone();
                let rewatching = rewatching.clone();
                out.whole.push(WholeShow { key: key.clone(), whole: whole.clone(), episodes, seasons, seen, here, rewatching, n, next_season });
            } else if next_season && upcoming.len() < n {
                let any = |e: &Item| anilist_place(mapper, e, series, &episodes, |_| true);
                let on_list = |e: &Item| place(e).is_some() || on_anilist.contains(&e.id);
                let (end, after) = season_after(&episodes, on_list, |e| any(e).map(|(id, _)| id)).unzip();
                let after = after.unwrap_or_default();
                let played = |e: &Item| e.played() || watched.played.contains(&e.id);
                if after.iter().all(|e| played(e)) {
                    if alone {
                        out.over.insert(key.clone());
                    }
                } else {
                    // Those after the last one watched.
                    let from = after.iter().rposition(|e| played(e)).map_or(0, |i| i + 1);
                    out.next.push(Next {
                        key: key.clone(),
                        before: end.and_then(place),
                        entry: any(after[0]).map(|(id, _)| id),
                        episodes: after[from..].iter().map(|e| ((*e).clone(), any(e).map(|(_, number)| number))).collect(),
                        n: n - upcoming.len(),
                        alone,
                    });
                }
            }
            // A season watched again comes first; AniList still has it as watched.
            if alone {
                next.clear();
            }
            // And so has it those set back to unwatched.
            for e in back.iter().chain(upcoming) {
                if !next.iter().any(|t| t.id == e.id) {
                    next.push(e.clone());
                }
            }
            out.seen.extend(on_anilist.into_iter().filter(|id| !next.iter().any(|t| t.id == *id)));
            out.wanted.push(Wanted { key: key.clone(), title: series.name.clone(), last_watched: last_watched(&episodes), episodes: next, rewatching });
        }
        out.away = slow && out.read.is_empty();
        out
    }

    /// Adds the next season's first episodes, and those of shows on Simkl's list
    /// as a whole, to what was `looked` up. `answers`: to what [`Looked::asks`].
    /// Without one, only those already on the list of downloads stay.
    pub fn go_on(&self, looked: &mut Looked, answers: &Answers) {
        let standings = answers.standings.as_deref();
        for show in std::mem::take(&mut looked.whole) {
            let key = show.key.clone();
            let none = Episodes::default();
            let there = match answers.episodes.get(&show.whole.id) {
                Some(there) => there,
                None if show.asks() => {
                    looked.wanted.retain(|w| w.key != key);
                    looked.keep.insert(key);
                    continue;
                }
                None => &none,
            };
            // A season on Simkl beside others that are on AniList.
            let most = if show.episodes.iter().any(|e| e.flat.is_some()) { show.n } else { usize::MAX };
            let (targets, on_simkl) = show.pick(there);
            let Some(wanted) = looked.wanted.iter_mut().find(|w| w.key == key) else { continue };
            // On top of `most`.
            let mut back = show.set_back(&on_simkl);
            back.retain(|e| !wanted.episodes.iter().any(|t| t.id == e.id));
            for e in targets {
                if wanted.episodes.len() < most && !wanted.episodes.iter().any(|t| t.id == e.id) {
                    wanted.episodes.push(e);
                }
            }
            for e in back {
                if !wanted.episodes.iter().any(|t| t.id == e.id) {
                    // A finished season on AniList can have it.
                    looked.seen.remove(&e.id);
                    wanted.episodes.push(e);
                }
            }
            // One watched again isn't done with.
            looked.seen.extend(on_simkl.into_iter().filter(|id| !wanted.episodes.iter().any(|t| t.id == *id)));
        }
        let there: HashSet<String> =
            self.with_entries(|es| es.iter().filter(|e| !e.removed).map(|e| e.id.clone()).collect()).unwrap_or_default();
        for next in std::mem::take(&mut looked.next) {
            let at = next.entry.and_then(|id| standings?.get(&id));
            // More of the season before is to come to the server.
            let unfinished = next.before.is_some_and(|(id, last)| standings.and_then(|s| s.get(&id)?.episodes).is_some_and(|all| last < all));
            // Watched before, or given up.
            let wants = !unfinished && at.is_none_or(|s| matches!(s.status, None | Some(ListStatus::Current | ListStatus::Planning)));
            let progress = at.map_or(0, |s| s.progress);
            let unknown = standings.is_none() && (next.entry.is_some() || next.before.is_some());
            let (mut seen, mut episodes) = (Vec::new(), Vec::new());
            for (e, number) in next.episodes {
                if number.is_some_and(|n| n <= progress) {
                    seen.push(e.id);
                } else if wants && (!unknown || there.contains(&e.id)) {
                    episodes.push(e);
                }
            }
            looked.seen.extend(seen);
            let no_set = HashSet::new();
            let mut targets: Vec<Item> = sync_targets(&episodes, &no_set, next.n).into_iter().cloned().collect();
            if next.alone && targets.is_empty() && !unknown {
                looked.over.insert(next.key.clone());
            }
            if let Some(show) = looked.wanted.iter_mut().find(|w| w.key == next.key) {
                targets.retain(|e| !show.episodes.iter().any(|t| t.id == e.id));
                show.episodes.extend(targets);
            }
        }
    }

    /// Brings the list in line with what was `looked` up. `total`: how many
    /// unwatched ones there may be, `None` if this is switched off; asked
    /// while nothing else changes the rules. Returns the ones that went, for
    /// [`discard`](Self::discard), the new ones by show, and whether what
    /// AniList has as watched changed.
    pub fn apply_watching(&self, looked: &Looked, account: &Account, total: impl FnOnce() -> Option<usize>) -> Option<Applied> {
        // A show may have been left out, or given its own number, while the
        // server answered. The rules stay locked while adding, so that can't
        // happen in between.
        self.with_rules(|rules| {
            let rules = &rules_for(rules, Some(account));
            // The same goes for the setting itself, and for a mark that may
            // still be undone.
            let total = total();
            let held = |s: &Wanted| self.is_held(&s.key, account) || s.episodes.iter().any(|e| self.is_held(&group_key(e), account));
            let wanted: Vec<Wanted> = looked
                .wanted
                .iter()
                .filter(|s| total.is_some() && rules.get(&s.key).is_none_or(|r| r.sync == 0 && !r.left_out) && !held(s))
                .cloned()
                .collect();
            self.with_entries(|es| {
                let parked = self.trashed_ids();
                let ours = |e: &Entry| e.belongs_to(account);
                let change =
                    settle(es, &wanted, &looked.keep, rules, &parked, &looked.seen, total.unwrap_or(0), ours, |key| self.is_held(key, account));
                let queue: Vec<&Item> = change.queue.iter().collect();
                self.make_way(es, queue.iter().copied(), account);
                let new = add_synced(es, &queue, true, &parked, account, now_unix());
                order_synced(es, &queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>());
                let added = wanted
                    .iter()
                    .map(|s| (s.title.clone(), s.episodes.iter().filter(|e| new.contains(&e.id)).map(|e| e.id.clone()).collect::<Vec<_>>()))
                    .filter(|(_, ids)| !ids.is_empty())
                    .collect();
                Applied { gone: change.gone, added, marked: change.marked }
            })
        })
        .flatten()
    }
}

/// What [`Downloads::apply_watching`] did.
#[derive(Default)]
pub struct Applied {
    pub gone: Vec<Entry>,
    /// (show, ids of its new episodes)
    pub added: Vec<(String, Vec<String>)>,
    pub marked: bool,
}

/// What to change on the download list.
pub struct Change {
    /// Unstarted ones no longer wanted, taken off the list.
    pub gone: Vec<Entry>,
    /// What should wait in the queue, in order.
    pub queue: Vec<Item>,
    /// Whether what AniList has as watched changed on any entry.
    pub marked: bool,
}

/// Takes what isn't wanted any more off the list and picks what to add.
/// Shows in `keep` weren't checked: theirs stays. `ours`: entries of
/// the signed-in account. `held`: [`Downloads::is_held`].
#[allow(clippy::too_many_arguments)]
pub fn settle(
    es: &mut Vec<Entry>,
    wanted: &[Wanted],
    keep: &HashSet<String>,
    rules: &HashMap<String, ShowRule>,
    parked: &HashSet<String>,
    seen: &HashSet<String>,
    total: usize,
    ours: impl Fn(&Entry) -> bool,
    held: impl Fn(&str) -> bool,
) -> Change {
    // Queued by a number of its own the show had before: under the total now.
    for e in es.iter_mut().filter(|e| ours(e) && e.auto && wanted.iter().any(|s| s.key == group_key(&e.item))) {
        e.listed = true;
    }
    // Kept on the entry, as a show that leaves the list isn't asked about.
    let mut marked = false;
    for e in es.iter_mut().filter(|e| ours(e) && wanted.iter().any(|s| s.key == group_key(&e.item))) {
        let now = seen.contains(&e.id);
        marked |= e.seen_on_anilist != now;
        e.seen_on_anilist = now;
    }
    // A mark that may be undone leaves the show's downloads alone.
    let stays = |key: &str| keep.contains(key) || held(key);
    let loose = |e: &Entry| ours(e) && unstarted(e, rules) && !stays(&group_key(&e.item));
    let used = es.iter().filter(|e| ours(e) && counts(e, rules) && !loose(e)).count();
    let staying: HashSet<&str> = es.iter().filter(|e| !e.removed && !loose(e)).map(|e| e.id.as_str()).collect();
    // Set back to unwatched, and before one that has a place under the total.
    let ahead = |item: &Item| {
        if !was_watched(item) || wanted.iter().any(|s| s.rewatching.contains(&item.id)) {
            return false;
        }
        let later = |e: &Entry| number_of(item).zip(number_of(&e.item)).is_some_and(|(this, that)| this < that);
        es.iter().any(|e| ours(e) && counts(e, rules) && !loose(e) && group_key(&e.item) == group_key(item) && later(e))
    };
    let queue: Vec<Item> = share_out(wanted, total.saturating_sub(used), |id| staying.contains(id) || parked.contains(id), ahead)
        .into_iter()
        .cloned()
        .collect();
    let gone = es.extract_if(.., |e| loose(e) && !queue.iter().any(|q| q.id == e.id)).collect();
    Change { gone, queue, marked }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(show: &str, season: i32, n: i32, played: bool) -> Item {
        Item {
            id: format!("{show}-s{season}e{n}"),
            kind: ItemKind::Episode,
            series_id: Some(show.into()),
            parent_index_number: Some(season),
            index_number: Some(n),
            user_data: Some(jellyfin::UserData { played, ..Default::default() }),
            ..Item::default()
        }
    }

    fn show(key: &str, last: Option<&str>, n: i32) -> Wanted {
        Wanted {
            key: key.into(),
            title: key.into(),
            episodes: (1..=n).map(|i| ep(key, 1, i, false)).collect(),
            last_watched: last.map(Into::into),
            rewatching: HashSet::new(),
        }
    }

    /// An episode this queued, in `state`.
    fn listed(show: &str, n: i32, state: State) -> Entry {
        let item = ep(show, 1, n, false);
        let file = if state == State::Queued { String::new() } else { "f.mkv".into() };
        Entry { id: item.id.clone(), item, state, file, auto: true, listed: true, ..Entry::default() }
    }

    fn ids(v: &[Item]) -> Vec<&str> {
        v.iter().map(|e| e.id.as_str()).collect()
    }

    fn settled(es: &mut Vec<Entry>, wanted: &[Wanted], total: usize) -> (Vec<String>, Vec<String>) {
        let c = settle(es, wanted, &HashSet::new(), &HashMap::new(), &HashSet::new(), &HashSet::new(), total, |_| true, |_| false);
        (ids(&c.queue).into_iter().map(Into::into).collect(), c.gone.into_iter().map(|e| e.id).collect())
    }

    /// Season 1 is AniList entry 10, season 2 is 20.
    fn place(e: &Item) -> Option<(u64, u32)> {
        Some((u64::from(e.parent_index_number?.unsigned_abs()) * 10, e.index_number?.unsigned_abs()))
    }

    #[test]
    fn only_the_season_on_the_list_counts() {
        // Nothing is watched on Jellyfin; AniList has season 2 at episode 1.
        let eps: Vec<Item> = [(0, 1), (1, 1), (1, 2), (2, 1), (2, 2), (2, 3), (2, 4), (3, 1)].map(|(s, n)| ep("a", s, n, false)).into();
        let got = |progress: &[(u64, u32)], here: &[&str], n| {
            let here = here.iter().map(|s| s.to_string()).collect();
            watching_targets(&eps, &progress.iter().copied().collect(), place, &here, n).0.into_iter().map(|e| e.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(got(&[(20, 1)], &[], 2), ["a-s2e2", "a-s2e3"]);
        // The sequel isn't on the list, so it stays at the season's end.
        assert_eq!(got(&[(20, 3)], &[], 5), ["a-s2e4"]);
        // Watched here, before AniList has it.
        assert_eq!(got(&[(20, 1)], &["a-s2e2"], 1), ["a-s2e3"]);
        assert_eq!(got(&[(20, 4)], &[], 3), Vec::<String>::new());
        assert_eq!(got(&[(99, 0)], &[], 3), Vec::<String>::new());
    }

    #[test]
    fn the_season_after_those_on_the_list_follows() {
        let eps: Vec<Item> = [(0, 1), (1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (5, 1)].map(|(s, n)| ep("a", s, n, false)).into();
        let got = |on: &[i32], entry: &dyn Fn(&Item) -> Option<u64>| {
            let after = season_after(&eps, |e| on.contains(&e.parent_index_number.unwrap()), entry).map(|(_, after)| after);
            after.into_iter().flatten().map(|e| e.id.clone()).collect::<Vec<_>>()
        };
        let by_list = |e: &Item| place(e).map(|(id, _)| id);
        assert_eq!(got(&[1], &by_list), ["a-s2e1", "a-s2e2"]);
        assert_eq!(got(&[1], &|_| None), ["a-s2e1", "a-s2e2"], "AniList doesn't know them");
        assert_eq!(got(&[1, 2], &by_list), ["a-s3e1"]);
        assert!(got(&[3], &by_list).is_empty(), "season 4 is missing");
        assert!(got(&[5], &by_list).is_empty() && got(&[], &by_list).is_empty());
        // AniList has each episode of season 2 as an entry of its own.
        let split = |e: &Item| Some(place(e)?.0 + u64::from(place(e)?.1));
        assert_eq!(got(&[1], &split), ["a-s2e1"]);
    }

    fn standings(of: &[(u64, ListStatus)]) -> Standings {
        of.iter().map(|(id, status)| (*id, crate::followed::Standing { status: Some(*status), progress: 0, episodes: None })).collect()
    }

    #[test]
    fn a_season_watched_to_the_end_is_remembered() {
        let series = |id: &str| Item { id: id.into(), kind: ItemKind::Series, ..Item::default() };
        let library = LibraryIndex { items: vec![series("a"), series("b")] };
        let on = |id: &str, entries: &[u64]| {
            (id.to_string(), OnList { progress: entries.iter().map(|e| (*e, 1)).collect(), ..OnList::new(&series(id)) })
        };
        let mut seen = Seasons::default();
        seen.remember("me", &ByShow::from([on("a", &[10]), on("b", &[5, 6]), on("not there any more", &[7])]), true);
        let before: Seasons = serde_json::from_str(&serde_json::to_string(&seen).unwrap()).unwrap();
        let now = || ByShow::from([on("b", &[6])]);
        let mut gone = before.gone(&now(), "me");
        gone.sort_unstable();
        assert_eq!(gone, [5, 7, 10]);
        let left = |s: Option<&Standings>| {
            let shows = with_left(now(), &before, "me", &library, s);
            ["a", "b"].map(|key| shows.get(key).map(|s| s.left.clone()))
        };
        let done = standings(&[(10, ListStatus::Completed), (5, ListStatus::Completed)]);
        assert_eq!(left(Some(&done)), [Some(HashMap::from([(10, true)])), Some(HashMap::from([(5, true)]))]);
        let given_up = standings(&[(10, ListStatus::Dropped), (5, ListStatus::Paused)]);
        assert_eq!(left(Some(&given_up)), [None, Some(HashMap::new())]);
        assert_eq!(left(None), [Some(HashMap::from([(10, false)])), Some(HashMap::from([(5, false)]))], "AniList didn't answer");
        // It isn't asked again, and nobody else gets these.
        let mut after = before.clone();
        after.remember("me", &with_left(now(), &before, "me", &library, Some(&done)), true);
        assert!(after.gone(&now(), "me").is_empty() && before.gone(&now(), "you").is_empty());
        assert_eq!(with_left(now(), &before, "you", &library, Some(&done)).len(), 1);
        // Switched off for a while, or somebody else signed in.
        let mut off = after.clone();
        off.remember("me", &now(), false);
        off.remember("you", &now(), true);
        assert_eq!(with_left(now(), &off, "me", &library, None)["a"].left, HashMap::from([(10, true)]));
    }

    #[test]
    fn simkls_entry_can_go_on_where_anilists_ends() {
        let eps: Vec<Item> = [(1, 1), (1, 2), (1, 3), (1, 4), (2, 1)].map(|(s, n)| ep("a", s, n, false)).into();
        let place = |e: &Item| (e.parent_index_number == Some(1)).then_some(e.index_number? as u32).filter(|n| *n <= 2).map(|n| (10, n));
        let got = |all| {
            let mut got: Vec<_> = past_the_end(&eps, &HashMap::from([(10, all)]), place).into_iter().collect();
            got.sort();
            got
        };
        assert_eq!(got(3), [("a-s1e3".to_string(), (10, 3))]);
        assert_eq!(got(9).len(), 2, "another season is another entry");
        assert!(got(2).is_empty());
        let mut double = eps.clone();
        double[2].index_number_end = Some(4);
        double[3].index_number = Some(5);
        let mut got: Vec<_> = past_the_end(&double, &HashMap::from([(10, 9)]), place).into_values().collect();
        got.sort();
        assert_eq!(got, [(10, 4), (10, 5)], "a file with two episodes");
    }

    #[test]
    fn a_show_on_simkl_goes_on_over_its_seasons() {
        let whole = |watched, anime| Whole { catalog: trackers::simkl::Catalog::Tv, id: 1, watched, last_watched_at: None, anime };
        let show = |watched, anime, seen: &[&str], next_season| WholeShow {
            key: "a".into(),
            whole: whole(watched, anime),
            episodes: on_entry([(1, 1), (1, 2), (2, 1), (2, 2), (4, 1)].map(|(s, n)| ep("a", s, n, false)).into(), 1, |_| None),
            seasons: HashSet::from([1, 2, 4]),
            seen: seen.iter().map(|s| s.to_string()).collect(),
            here: HashSet::new(),
            rewatching: HashSet::new(),
            n: 2,
            next_season,
        };
        let pick = |s: WholeShow, there: &[(u32, u32)]| {
            let there = Episodes { watched: there.iter().copied().collect(), ..Episodes::default() };
            s.pick(&there).0.into_iter().map(|e| e.id).collect::<Vec<_>>()
        };
        // The same number of them can be others.
        assert!(show(1, false, &["a-s1e1"], true).asks() && !show(0, false, &[], true).asks());
        assert!(pick(show(4, false, &[], true), &[(2, 2)]).is_empty(), "season 3 is missing");
        assert_eq!(pick(show(5, false, &[], true), &[(2, 2), (3, 1)]), ["a-s4e1"], "but watched");
        let mut later = show(9, false, &[], true);
        later.episodes.retain(|e| e.item.parent_index_number == Some(4));
        later.seasons = HashSet::from([4]);
        assert!(pick(later.clone(), &[(1, 9)]).is_empty(), "seasons 2 and 3 are missing");
        assert_eq!(pick(later, &[(3, 9)]), ["a-s4e1"]);
        // Season 3 is another entry's (Fix match).
        let mut other = show(4, false, &[], true);
        other.seasons.insert(3);
        assert_eq!(pick(other, &[(2, 2)]), ["a-s4e1"]);
        assert_eq!(pick(show(1, false, &[], true), &[(1, 1)]), ["a-s1e2", "a-s2e1"]);
        assert_eq!(pick(show(0, false, &[], true), &[]), ["a-s1e1", "a-s1e2"]);
        assert_eq!(pick(show(1, false, &[], false), &[(1, 1)]), ["a-s1e2"]);
        assert!(pick(show(2, false, &["a-s1e2"], false), &[]).is_empty());
        // Which season of the show an anime is, only Jellyfin can tell.
        assert!(pick(show(1, true, &[], true), &[]).is_empty() && !show(1, true, &[], true).asks());
        assert_eq!(pick(show(1, true, &["a-s1e1"], true), &[]), ["a-s1e2"]);
    }

    #[test]
    fn what_was_set_back_comes_on_top_and_from_the_season_of_an_anime() {
        let back = |s, n| {
            let mut e = ep("a", s, n, false);
            e.user_data.as_mut().unwrap().last_played_date = Some("2026-12-28T20:00:00Z".into());
            e
        };
        let pick = crate::match_fixes::Pick { id: 1, title: String::new(), note: String::new(), offset: 0, episodes: None };
        let look = |anime, flat: bool| {
            let fix = |_: &Item| flat.then(|| SimklChoice { choice: Choice::Use(pick.clone()), seasonal: true });
            let watched = if anime { 4 } else { 5 };
            let show = WholeShow {
                key: "a".into(),
                whole: Whole { catalog: trackers::simkl::Catalog::Anime, id: 1, watched, last_watched_at: None, anime },
                episodes: on_entry(vec![back(1, 1), back(2, 1), ep("a", 2, 2, true), ep("a", 2, 3, false)], 1, fix),
                seasons: HashSet::from([1, 2]),
                seen: HashSet::from(["a-s2e2".to_string()]),
                here: HashSet::new(),
                rewatching: HashSet::new(),
                n: 1,
                next_season: true,
            };
            let show = WholeShow { n: if flat { 2 } else { 1 }, ..show };
            let there = Episodes { watched: HashSet::from([(1, 1), (2, 1), (2, 2)]), ..Episodes::default() };
            let mut looked = Looked { wanted: vec![Wanted { episodes: Vec::new(), ..self::show("a", None, 0) }], whole: vec![show], ..Looked::default() };
            looked.seen.insert("a-s1e1".into());
            Downloads::default().go_on(&mut looked, &Answers { episodes: HashMap::from([(1, there)]), ..Answers::default() });
            let mut got: Vec<String> = looked.wanted[0].episodes.iter().map(|e| e.id.clone()).collect();
            got.sort();
            assert!(got.iter().all(|id| !looked.seen.contains(id)), "they count under the total");
            got
        };
        assert_eq!(look(true, false), ["a-s2e1", "a-s2e3"]);
        assert_eq!(look(false, false), ["a-s1e1", "a-s2e3"]);
        assert_eq!(look(false, true), ["a-s1e1", "a-s2e1", "a-s2e3"]);
    }

    #[test]
    fn a_season_matched_to_a_simkl_entry_of_its_own_goes_by_that() {
        let eps: Vec<Item> = [(1, 1), (1, 2), (2, 1), (2, 2)].map(|(s, n)| ep("a", s, n, false)).into();
        let pick = crate::match_fixes::Pick { id: 9, title: String::new(), note: String::new(), offset: 0, episodes: None };
        let second = |e: &Item| (e.parent_index_number == Some(2)).then(|| SimklChoice { choice: Choice::Use(pick.clone()), seasonal: true });
        let ids = |id| on_entry(eps.clone(), id, second).into_iter().map(|e| e.item.id).collect::<Vec<_>>();
        assert_eq!(ids(9), ["a-s2e1", "a-s2e2"]);
        assert_eq!(ids(1), ["a-s1e1", "a-s1e2"], "the show's own entry has the rest");
        let show = WholeShow {
            key: "a".into(),
            whole: Whole { catalog: trackers::simkl::Catalog::Tv, id: 9, watched: 1, last_watched_at: None, anime: false },
            episodes: on_entry(eps.clone(), 9, second),
            seasons: HashSet::from([1, 2]),
            seen: HashSet::new(),
            here: HashSet::new(),
            rewatching: HashSet::new(),
            n: 3,
            next_season: true,
        };
        let there = Episodes { watched: HashSet::from([(1, 1)]), flat: HashSet::from([1]) };
        let (next, seen) = show.pick(&there);
        assert_eq!((next.len(), next[0].id.as_str(), seen), (1, "a-s2e2", HashSet::from(["a-s2e1".to_string()])));
    }

    #[test]
    fn an_anime_without_an_anilist_id_doesnt_replace_its_seasons_on_a_list() {
        let whole = |anime| Whole { catalog: trackers::simkl::Catalog::Anime, id: 1, watched: 0, last_watched_at: None, anime };
        let mut show = OnList { whole: Some(whole(true)), ..OnList::new(&Item::default()) };
        assert!(show.as_whole().is_some());
        show.progress.insert(10, 0);
        assert!(show.as_whole().is_none());
        show.whole = Some(whole(false));
        assert!(show.as_whole().is_some());
    }

    #[test]
    fn room_goes_round_the_shows_most_recent_first() {
        let shows = [show("old", Some("2026-01-01T00:00:00Z"), 3), show("never", None, 3), show("new", Some("2026-12-01T00:00:00Z"), 1)];
        let got = |room| share_out(&shows, room, |_| false, |_| false).into_iter().map(|e| e.id.as_str()).collect::<Vec<_>>();
        assert_eq!(got(2), ["new-s1e1", "old-s1e1"]);
        assert_eq!(got(5), ["new-s1e1", "old-s1e1", "never-s1e1", "old-s1e2", "never-s1e2"]);
        assert_eq!(got(50).len(), 7);
        assert!(got(0).is_empty());
    }

    #[test]
    fn the_total_is_never_passed() {
        let wanted = [show("a", None, 3), show("b", None, 3)];
        // Two on disk, one of them from a show that left the list.
        let mut es = vec![listed("a", 1, State::Done), listed("gone", 1, State::Done)];
        assert_eq!(settled(&mut es, &wanted, 4).0, ["b-s1e1", "a-s1e2"]);
        assert!(settled(&mut es, &wanted, 2).0.is_empty());
        // Lowered below what is there: nothing on disk goes.
        assert_eq!(settled(&mut es, &wanted, 1), (vec![], vec![]));
        assert_eq!(es.len(), 2);
        // Watched ones make room again.
        es[0].played = true;
        es[1].removed = true;
        assert_eq!(settled(&mut es, &wanted, 2).0, ["b-s1e1", "a-s1e2"]);
    }

    #[test]
    fn an_earlier_episode_goes_over_the_total() {
        let mut wanted = [show("a", None, 3), show("b", Some("2026-12-01T00:00:00Z"), 1)];
        let was = Some("2026-11-01T00:00:00Z".to_string());
        wanted[0].episodes[0].user_data.as_mut().unwrap().last_played_date = was.clone();
        let mut es = vec![listed("a", 2, State::Done), listed("a", 3, State::Done)];
        // Again with it queued, as at the next check.
        for _ in 0..2 {
            assert_eq!(settled(&mut es, &wanted, 2), (vec!["a-s1e1".into()], vec![]), "b waits for room");
            if es.len() == 2 {
                es.push(listed("a", 1, State::Queued));
            }
        }
        // It takes what room there is first.
        assert_eq!(settled(&mut es, &wanted, 3).0, ["a-s1e1"]);
        assert_eq!(settled(&mut es, &wanted, 4).0, ["a-s1e1", "b-s1e1"]);
        // Later ones that never started make way instead.
        let mut es = vec![listed("a", 2, State::Queued), listed("a", 3, State::Queued)];
        assert_eq!(settled(&mut es, &wanted[..1], 2), (vec!["a-s1e1".into(), "a-s1e2".into()], vec!["a-s1e3".into()]));
        // Nobody set these back: one that is new there, and one of a rewatch.
        let mut es = vec![listed("a", 2, State::Done), listed("a", 3, State::Done)];
        assert!(settled(&mut es, &[show("a", None, 3)], 2).0.is_empty());
        wanted[0].rewatching = HashSet::from(["a-s1e1".to_string()]);
        assert!(settled(&mut es, &wanted, 2).0.is_empty());
        // What was downloaded by hand has no place under the total.
        let mut es = vec![Entry { auto: false, listed: false, ..listed("c", 3, State::Done) }, listed("b", 9, State::Done)];
        let mut c = show("c", None, 2);
        c.episodes[0].user_data.as_mut().unwrap().last_played_date = was;
        assert!(settled(&mut es, &[c], 1).0.is_empty());
    }

    #[test]
    fn unstarted_ones_give_way_when_no_longer_wanted() {
        let wanted = [show("a", None, 2)];
        let mut by_hand = listed("gone", 2, State::Queued);
        by_hand.auto = false;
        let mut es = vec![listed("gone", 1, State::Queued), by_hand, listed("a", 1, State::Queued), listed("gone", 3, State::Paused)];
        // The paused one keeps its place under the total.
        let (queue, gone) = settled(&mut es, &wanted, 2);
        assert_eq!(queue, ["a-s1e1"]);
        assert_eq!(gone, ["gone-s1e1"]);
        assert_eq!(es.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["gone-s1e2", "a-s1e1", "gone-s1e3"]);
        // A show that couldn't be checked keeps what it has.
        let mut es = vec![listed("b", 1, State::Queued)];
        let keep = HashSet::from(["b".to_string()]);
        let c = settle(&mut es, &wanted, &keep, &HashMap::new(), &HashSet::new(), &HashSet::new(), 2, |_| true, |_| false);
        assert!(c.gone.is_empty());
        assert_eq!(ids(&c.queue), ["a-s1e1"]);
        // So does one just marked, until Undo is gone.
        let mut es = vec![listed("marked", 1, State::Queued)];
        let none = HashSet::new();
        let mut marked = |held: bool| settle(&mut es, &wanted, &none, &HashMap::new(), &none, &none, 2, |_| true, |_| held).gone.len();
        assert_eq!((marked(true), marked(false)), (0, 1));
    }

    #[test]
    fn what_is_there_already_takes_no_place() {
        let wanted = [show("a", None, 3)];
        // Downloaded by hand, and just deleted with Undo still offered.
        let mut es = vec![Entry { auto: false, listed: false, ..listed("a", 1, State::Done) }];
        let parked = HashSet::from(["a-s1e2".to_string()]);
        let c = settle(&mut es, &wanted, &HashSet::new(), &HashMap::new(), &parked, &HashSet::new(), 1, |_| true, |_| false);
        assert_eq!(ids(&c.queue), ["a-s1e3"]);
        // A show with its own number doesn't count toward the total.
        let rules = HashMap::from([("own".to_string(), ShowRule { sync: 3, ..ShowRule::default() })]);
        let mut es = vec![listed("own", 1, State::Done), listed("own", 2, State::Queued)];
        let c = settle(&mut es, &wanted, &HashSet::new(), &rules, &HashSet::new(), &HashSet::new(), 1, |_| true, |_| false);
        assert_eq!((ids(&c.queue), c.gone.len()), (vec!["a-s1e1"], 0));
    }

    #[test]
    fn episodes_watched_elsewhere_or_queued_by_the_shows_own_number_count_right() {
        let wanted = [show("a", None, 3)];
        // AniList has episode 1 as watched, Jellyfin doesn't.
        let mut es = vec![listed("a", 1, State::Done)];
        let seen = HashSet::from(["a-s1e1".to_string()]);
        let c = settle(&mut es, &wanted, &HashSet::new(), &HashMap::new(), &HashSet::new(), &seen, 1, |_| true, |_| false);
        assert_eq!((ids(&c.queue), c.marked), (vec!["a-s1e2"], true));
        // Still so once the show has left the list.
        assert_eq!(settled(&mut es, &[show("b", None, 1)], 1).0, ["b-s1e1"]);
        // The show had its own number until now.
        let mut es = vec![Entry { listed: false, ..listed("a", 1, State::Done) }];
        assert_eq!(settled(&mut es, &wanted, 2).0, ["a-s1e2"]);
    }

    #[test]
    fn the_menu_shows_what_applies() {
        let rule = |sync, left_out| ShowRule { sync, left_out, ..ShowRule::default() };
        assert_eq!(menu_value(None, false), 0);
        assert_eq!(menu_value(None, true), -1);
        assert_eq!(menu_value(Some(&rule(0, false)), true), -1);
        assert_eq!(menu_value(Some(&rule(5, false)), true), 5);
        assert_eq!(menu_value(Some(&rule(0, true)), true), 0);
    }

    #[test]
    fn status_wording() {
        let text = |n| watching_text(ListCheck::Shows(n), "Simkl");
        assert_eq!((text(1), text(12)), ("1 show on your Simkl list is in your library.".into(), "12 shows on your Simkl list are in your library.".into()));
        assert_eq!(text(0), "None of the shows on your Simkl list are in your library.");
        assert_eq!(watching_text(ListCheck::NotYet, "Simkl"), "Checks your list once Jellyfin and Simkl answer.");
        assert!(watching_text(ListCheck::Failed, "Simkl").starts_with("Couldn't read your list from Simkl."));
        assert_eq!(total_text(3, 20), "3 of 20 unwatched episodes downloaded or waiting.");
    }
}
