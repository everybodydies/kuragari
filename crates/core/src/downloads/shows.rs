//! Auto-download: the next few episodes of a show, and shows that are done.

use super::*;

/// The regular episodes the server has a file of, in order.
fn regular<'a>(episodes: impl IntoIterator<Item = &'a Item>) -> Vec<&'a Item> {
    let there = |e: &&Item| e.parent_index_number.unwrap_or(1) != 0 && e.location_type.as_deref() != Some("Virtual");
    episodes.into_iter().filter(there).collect()
}

/// The episodes a synced show should have downloaded: the next `n`
/// unwatched ones after the last watched episode (specials and missing
/// episodes left out). `played_here`: watched here, not yet on the server.
pub fn sync_targets<'a>(episodes: impl IntoIterator<Item = &'a Item>, played_here: &HashSet<String>, n: usize) -> Vec<&'a Item> {
    let list = regular(episodes);
    let played = |e: &Item| played_here.contains(&e.id) || e.played();
    let start = list.iter().rposition(|e| played(e)).map_or(0, |i| i + 1);
    list[start..].iter().copied().filter(|e| !played(e)).take(n).collect()
}

/// Whether an episode was watched and is unwatched again. The server also has a
/// date, and no place, for one that was only opened for a moment.
pub(super) fn was_watched(e: &Item) -> bool {
    e.user_data.as_ref().is_some_and(|u| !u.played && u.last_played_date.is_some() && u.playback_position_ticks == 0)
}

/// The first `n` episodes that were watched and are unwatched again, up to
/// the last watched one, where [`sync_targets`] only starts. One that was
/// skipped isn't among them: the server has no date for it. `seen_there`:
/// what AniList or Simkl has as watched, which a mark as unwatched doesn't
/// change. `rewatching`: the episodes of a rewatch, which has an order of its own.
pub fn set_back<'a>(
    episodes: impl IntoIterator<Item = &'a Item>,
    played_here: &HashSet<String>,
    seen_there: &HashSet<String>,
    rewatching: &HashSet<String>,
    n: usize,
) -> Vec<&'a Item> {
    let list = regular(episodes);
    let played = |e: &Item| played_here.contains(&e.id) || e.played();
    let end = list.iter().rposition(|e| played(e) || seen_there.contains(&e.id)).map_or(0, |i| i + 1);
    list[..end].iter().copied().filter(|e| !played(e) && was_watched(e) && !rewatching.contains(&e.id)).take(n).collect()
}

/// Takes a show's auto-download episodes that never started off the list
/// unless they are in `keep`: one can wait for space long enough to be
/// watched some other way. Returns the ones that went, for
/// [`Downloads::discard`]: one may still be stopping, with artwork written.
pub fn drop_unwanted(es: &mut Vec<Entry>, key: &str, keep: &HashSet<&str>) -> Vec<Entry> {
    es.extract_if(.., |e| {
        let unstarted = e.auto && !e.replacing && e.state == State::Queued && e.file.is_empty() && !e.removed && !e.pending_sync;
        unstarted && group_key(&e.item) == key && !keep.contains(e.id.as_str())
    })
    .collect()
}

/// Puts a show's auto-downloads that never started in the order of `ids`,
/// in the places they have in the queue: one waiting for space holds back
/// those behind it, so a season watched again must come first.
pub fn order_synced(es: &mut [Entry], ids: &[&str]) {
    let rank = |e: &Entry| ids.iter().position(|id| *id == e.id);
    let places: Vec<usize> = (0..es.len())
        .filter(|&i| {
            let e = &es[i];
            e.auto && !e.replacing && e.state == State::Queued && e.file.is_empty() && !e.removed && rank(e).is_some()
        })
        .collect();
    let mut sorted: Vec<Entry> = places.iter().map(|&i| es[i].clone()).collect();
    sorted.sort_by_key(rank);
    for (i, e) in places.into_iter().zip(sorted) {
        es[i] = e;
    }
}

/// Adds episodes found by a show sync; returns the ids of the new ones.
/// `listed`: for the Watching list, not a show's own rule. `parked`:
/// just deleted with Undo still offered ([`Downloads::trashed_ids`]), not
/// fetched again meanwhile.
pub fn add_synced(
    es: &mut Vec<Entry>,
    items: &[&Item],
    listed: bool,
    parked: &HashSet<String>,
    (server_id, user_id): &Account,
    now: i64,
) -> Vec<String> {
    let mut new = Vec::new();
    for item in items.iter().filter(|i| !parked.contains(&i.id)) {
        match position_of(es, &item.id).map(|i| &mut es[i]) {
            Some(e) if e.removed => {
                e.removed = false;
                e.queue_again();
                e.bytes = 0;
                e.played = false;
                e.watched_at = None;
                e.auto = true;
                e.listed = listed;
                new.push(item.id.clone());
            }
            Some(_) => {}
            None => {
                es.push(Entry {
                    id: item.id.clone(),
                    item: (*item).clone(),
                    added: now,
                    server_id: server_id.clone(),
                    user_id: user_id.clone(),
                    auto: true,
                    listed,
                    ..Entry::default()
                });
                new.push(item.id.clone());
            }
        }
    }
    new
}

/// Shows with seasons whose downloads are all seen, those still to come
/// included: (show key, title, whole show seen, [(season, one of its
/// episodes)] seen).
pub type DoneShow = (String, String, bool, Vec<(i32, Item)>);

/// `account`'s downloads that are there or on their way.
pub fn watched_shows(list: &[Entry], account: &(String, String)) -> Vec<DoneShow> {
    let list: Vec<&Entry> =
        list.iter().filter(|e| e.item.kind == ItemKind::Episode && !e.removed && e.belongs_to(account)).collect();
    let mut keys: Vec<String> = list.iter().filter(|e| e.state == State::Done).map(|e| group_key(&e.item)).collect();
    keys.sort();
    keys.dedup();
    let mut out = Vec::new();
    for key in keys {
        let show: Vec<&Entry> = list.iter().copied().filter(|e| group_key(&e.item) == key).collect();
        let mut seasons: Vec<i32> = show.iter().map(|e| season_of(&e.item)).collect();
        seasons.sort();
        seasons.dedup();
        let done: Vec<(i32, Item)> = seasons
            .into_iter()
            .filter(|s| show.iter().filter(|e| season_of(&e.item) == *s).all(|e| e.seen()))
            .filter_map(|s| show.iter().find(|e| season_of(&e.item) == s).map(|e| (s, e.item.clone())))
            .collect();
        if done.is_empty() {
            continue;
        }
        let all = show.iter().all(|e| e.seen());
        let title = show[0].item.series_name.clone().unwrap_or_default();
        out.push((key, title, all, done));
    }
    out
}

/// The downloads `account` has of a show, if there are any and it has seen
/// every one of them.
pub fn seen_show(list: &[Entry], account: &(String, String), key: &str) -> Option<Vec<String>> {
    let show = || list.iter().filter(|e| !e.removed && e.belongs_to(account) && group_key(&e.item) == key);
    let mut ids = show().map(|e| e.id.clone()).peekable();
    (ids.peek().is_some() && show().all(Entry::seen)).then(|| ids.collect())
}

/// What a look at a show's episodes on the server says.
pub struct Watched<'a> {
    /// Ids of the episodes watched, here or there.
    pub played: HashSet<String>,
    /// Those with a finished download that were watched elsewhere since.
    pub elsewhere: Vec<&'a Item>,
    /// Whether the list changed.
    pub changed: bool,
}

impl Downloads {
    /// Brings a show's downloads up to date with what was watched elsewhere,
    /// which counts too and keeps the cleanup current (only for this account's
    /// downloads: the user data is its own).
    pub fn note_watched<'a>(&self, account: &Account, key: &str, episodes: &'a [Item], count: WatchedAt) -> Watched<'a> {
        let mut changed = false;
        let mut elsewhere = Vec::new();
        let played = self
            .with_entries(|es| {
                for ep in episodes {
                    if let Some(ud) = &ep.user_data
                        && !self.is_playing(&ep.id)
                        && let Some(e) = own_entry(es, &ep.id, account)
                    {
                        let (moved, watched) = self.take_watch(e, ud, count);
                        changed |= moved;
                        if watched {
                            elsewhere.push(ep);
                        }
                    }
                }
                // What another account only streamed is on the list too.
                let counts = |e: &Entry| e.played && (!e.removed || e.belongs_to(account));
                let mut played: HashSet<String> =
                    es.iter().filter(|e| counts(e) && group_key(&e.item) == key).map(|e| e.id.clone()).collect();
                // One may be known by the id of another version.
                let listed = episodes.iter().filter(|ep| crate::versions::has_versions(ep));
                played.extend(listed.filter(|ep| es.iter().any(|e| counts(e) && e.has_version(&ep.id))).map(|ep| ep.id.clone()));
                played
            })
            .unwrap_or_default();
        // One finished moments ago without a download, or whose download went at
        // once: the server may not have the report yet.
        let played = played.into_iter().chain(episodes.iter().filter(|e| self.watched_now(&e.id)).map(|e| e.id.clone())).collect();
        Watched { played, elsewhere, changed }
    }

    /// Brings a synced show's queue in line with `targets`, the episodes it
    /// should have, in order. Returns the unstarted ones that went, for
    /// [`discard`](Self::discard), and the ids of the new ones. `None`: its
    /// auto-download was turned off meanwhile.
    pub fn sync_show(&self, key: &str, targets: &[&Item], account: &Account, now: i64) -> Option<(Vec<Entry>, Vec<String>)> {
        let ids: Vec<&str> = targets.iter().map(|i| i.id.as_str()).collect();
        // The rules stay locked while adding, so it can't be turned off in between.
        self.with_rules(|rules| {
            if rules.get(key).is_none_or(|r| r.sync == 0) {
                return None;
            }
            self.with_entries(|es| {
                let gone = drop_unwanted(es, key, &ids.iter().copied().collect());
                self.make_way(es, targets.iter().copied(), account);
                let new = add_synced(es, targets, false, &self.trashed_ids(), account, now);
                order_synced(es, &ids);
                (gone, new)
            })
        })
        .flatten()
    }
}
