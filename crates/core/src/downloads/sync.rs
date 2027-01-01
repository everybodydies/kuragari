//! Sending offline progress to Jellyfin.

use jiff::SignedDuration;

use super::*;

/// Progress the server hasn't heard of.
struct Unsent {
    id: String,
    /// It is with [`Downloads::others`].
    other: bool,
    ticks: i64,
    played: bool,
    /// That it was watched is news: the server may have it as unwatched by
    /// hand since, if it knew before.
    mark: bool,
    last_played: Option<String>,
    /// Where the server keeps the resume point, for a title with versions.
    place: Option<String>,
}

/// Whether the server has no play of `there`, which was watched here. It
/// doesn't count one that it is only told of afterwards, so something watched
/// offline needs its first.
fn not_counted(there: &Item) -> bool {
    there.user_data.as_ref().is_none_or(|u| u.play_count == 0)
}

/// How far the server's clock may be ahead of this one.
pub(super) const CLOCKS: SignedDuration = SignedDuration::from_mins(2);

impl Entry {
    /// Playback stopped, and its last report is on the way to the server.
    fn stopped_at(&mut self, ticks: i64, finished: bool, at: String) {
        // The server has yet to hear that it was watched, which a report of a
        // place doesn't say.
        let owed = self.pending_sync && self.played && !finished;
        self.position_ticks = if finished { 0 } else { ticks };
        if finished {
            self.finish(now_unix());
        }
        self.last_played = Some(at);
        self.pending_sync = true;
        // Its reports may have moved the server's place.
        self.begun_from = None;
        self.live = if owed { Live::No } else { Live::Finished(Instant::now()) };
    }

    /// Whether that it was watched is news to the server.
    pub(super) fn tells_watched(&self) -> bool {
        self.played && (self.position_ticks == 0 || self.begun_from.is_none_or(|from| !from.played))
    }

    /// Whether the place it was left at here is old: `there`, as the server
    /// has it, was played on another device since.
    fn overtaken_by(&self, there: &Item) -> bool {
        self.played_before(there, CLOCKS)
    }
}

/// What a pass of [`Downloads::send_progress`] did.
#[derive(Debug, Clone, Default)]
pub struct Sent {
    /// How many titles the server took.
    pub count: usize,
    /// The list has to be saved, also when something isn't sent any more.
    pub changed: bool,
    /// Not sent, as another device had got further meanwhile.
    pub kept: Vec<Kept>,
    /// Not sent either, as another device played it later.
    pub overtaken: Vec<Item>,
}

impl Sent {
    /// The titles whose place on the server stays: what is here follows it.
    pub fn theirs(&self) -> impl Iterator<Item = &Item> {
        self.kept.iter().map(|k| &k.there).chain(&self.overtaken)
    }
}

/// Offline progress that a mark made by hand took the place of, for
/// [`Downloads::unsent_again`]: the downloads as they were.
#[derive(Debug, Clone, Default)]
pub struct Dropped(Vec<Entry>);

impl Dropped {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn ids(&self) -> impl ExactSizeIterator<Item = &String> {
        self.0.iter().map(|e| &e.id)
    }

    pub fn extend(&mut self, more: Dropped) {
        self.0.extend(more.0);
    }

    /// Forgets the ones `stays` says no to: they were marked again since.
    pub fn retain(&mut self, stays: impl Fn(&Item) -> bool) {
        self.0.retain(|e| stays(&e.item));
    }
}

impl Downloads {
    /// Notes where a stream of `item` stopped, until the server confirms it:
    /// like what is watched of a download offline. Without a download, an entry
    /// that is only there for this waits in the list. False if it can't be
    /// kept, because the download is of another cut. `source`: the file that
    /// played.
    pub fn keep_streamed(&self, item: &Item, source: &MediaSource, position_ticks: i64, finished: bool, at: String, account: &Account) -> bool {
        let known = self.with_progress_of(&item.id, account, |e| {
            if e.removed {
                e.item = item.clone();
                e.media_source = Some(source.clone());
                e.newer = None;
            }
            let fits = finished || e.same_cut(&source.id);
            if fits {
                e.stopped_at(position_ticks, finished, at.clone());
            }
            fits
        });
        known.unwrap_or_else(|| {
            let mut entry = Entry {
                id: item.id.clone(),
                item: item.clone(),
                state: State::Done,
                media_source: Some(source.clone()),
                added: now_unix(),
                removed: true,
                server_id: account.0.clone(),
                user_id: account.1.clone(),
                ..Entry::default()
            };
            entry.stopped_at(position_ticks, finished, at);
            self.with_entries(|es| self.keep_unsent(es, entry)).is_some()
        })
    }

    /// Adds `e`, which is only there until it is sent, to the list `es`, or to
    /// the [`others`](Self::others) if its title is on the list or may come
    /// back to it with Undo.
    pub(super) fn keep_unsent(&self, es: &mut Vec<Entry>, e: Entry) {
        if position_of(es, &e.id).is_none() && !self.trashed_ids().contains(&e.id) {
            es.push(e);
        } else {
            self.with_others(|others| others.push(e));
        }
    }

    /// What `account` watched of `id`: with its download, one just deleted
    /// included, or kept aside from another account's.
    pub(super) fn with_progress_of<T>(&self, id: &str, account: &Account, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.with_entries(|es| {
            if let Some(e) = own_entry(es, id, account) {
                return Some(f(e));
            }
            self.with_trash(|t| {
                let mut own = self.others.lock().ok()?;
                let trashed = t.iter_mut().flat_map(|b| &mut b.entries).map(|t| &mut t.entry);
                trashed.chain(own.iter_mut()).find(|e| e.has_version(id) && e.belongs_to(account)).map(f)
            })
            .flatten()
        })
        .flatten()
    }

    /// The last report of a playback of `id` by `account` ended, which stopped
    /// at `ticks`. `told`: the server has it all; otherwise the sync pass sends
    /// it from here on. Whether anything is kept here for it.
    /// Signed out (`None`), it is the download's.
    pub fn stop_reported(&self, id: &str, account: Option<&Account>, ticks: i64, finished: bool, told: bool) -> bool {
        let ended = |e: &mut Entry| {
            // Another playback of it may have stopped since.
            let this = e.position_ticks == if finished { 0 } else { ticks };
            let owed = e.played && !finished && e.live == Live::No;
            e.open &= !this;
            if told && this && !owed {
                e.pending_sync = false;
                e.unplaced = false;
            }
            if this || !told {
                e.live = Live::No;
            }
        };
        let known = match account {
            Some(account) => self.with_progress_of(id, account, ended),
            None => self.with_played(id, ended),
        };
        self.with_others(drop_removed);
        known.is_some()
    }

    /// `item`, which the server just sent, with where `account` stopped if
    /// the server hasn't been told that yet.
    pub fn with_unsent(&self, mut item: Item, account: &Account) -> Item {
        // First, as what was played since comes after them.
        self.with_kept_marks(&mut item, account);
        let unsent = |e: &mut Entry| {
            let source = item.media_sources.first().map_or(item.id.as_str(), |s| &s.id);
            let behind = e.is_behind(&item, e.position_ticks);
            // Seen to its end, no version of it has a place left.
            let over = e.played && e.position_ticks == 0;
            let holds = (over || e.same_cut(source)) && !e.overtaken_by(&item) && !behind;
            e.pending_sync.then(|| (holds.then_some(e.position_ticks), e.played && !behind))
        };
        if let Some((ticks, played)) = self.with_progress_of(&item.id, account, unsent).flatten() {
            let ud = item.user_data.get_or_insert_with(Default::default);
            if let Some(ticks) = ticks.filter(|t| *t != ud.playback_position_ticks) {
                ud.playback_position_ticks = ticks;
                // It was of the place before.
                ud.played_percentage = None;
            }
            ud.played |= played;
        }
        item
    }

    /// `id` was taken out of Continue Watching: where `account` stopped isn't
    /// sent any more, or it would be back.
    pub fn drop_place(&self, id: &str, account: &Account) -> Dropped {
        let mut dropped = Vec::new();
        self.each_progress(|e| {
            let unsent = e.pending_sync || e.unplaced;
            if !unsent || e.position_ticks == 0 || !e.has_version(id) || !e.belongs_to(account) {
                return;
            }
            dropped.push(e.clone());
            if e.played {
                // That it was watched still is.
                e.position_ticks = 0;
                return;
            }
            e.pending_sync = false;
            e.unplaced = false;
        });
        Dropped(dropped)
    }

    /// Every download, those waiting on Undo and what is kept aside included.
    pub(super) fn each_progress(&self, mut f: impl FnMut(&mut Entry)) {
        self.with_entries(|es| {
            es.iter_mut().for_each(&mut f);
            self.with_trash(|t| t.iter_mut().flat_map(|b| &mut b.entries).for_each(|t| f(&mut t.entry)));
            self.with_others(|others| others.iter_mut().for_each(&mut f));
        });
    }

    /// Titles, seasons or series were marked by hand, and the server has it:
    /// what was watched of them offline and says otherwise isn't sent any
    /// more, or it would undo the mark.
    pub fn drop_unsent(&self, ids: &[String], played: bool, account: &Account) -> Dropped {
        let mut dropped = Vec::new();
        self.each_progress(|e| {
            let is_one = |id: &String| e.has_version(id) || [&e.item.season_id, &e.item.series_id].into_iter().any(|i| i.as_ref() == Some(id));
            if (e.pending_sync || e.unplaced) && e.played != played && e.belongs_to(account) && ids.iter().any(is_one) {
                dropped.push(e.clone());
                e.pending_sync = false;
                e.unplaced = false;
            }
        });
        Dropped(dropped)
    }

    /// The mark of these was undone. Not over what was played since.
    pub fn unsent_again(&self, dropped: &Dropped, undone: impl Fn(&str) -> bool) {
        // The mark may have left its own time on the server as the last play.
        let now_last = |e: &mut Entry| {
            if e.position_ticks > 0 {
                e.last_played = Some(jellyfin::syncplay::time_now());
            }
        };
        self.with_entries(|es| {
            for was in dropped.0.iter().filter(|e| undone(&e.id)) {
                let again = |e: &mut Entry| {
                    let taken_away = e.position_ticks == 0 && e.last_played == was.last_played;
                    if e.played == was.played && (e.position_ticks == was.position_ticks || taken_away) {
                        e.position_ticks = was.position_ticks;
                        e.pending_sync = true;
                        now_last(e);
                    }
                };
                let same = |e: &&mut Entry| e.id == was.id && e.user_id == was.user_id && e.server_id == was.server_id;
                let found = es.iter_mut().find(same).map(again).is_some()
                    || self.with_trash(|t| t.iter_mut().flat_map(|b| &mut b.entries).map(|t| &mut t.entry).find(same).map(again).is_some())
                        == Some(true)
                    || self.with_others(|others| others.iter_mut().find(same).map(again).is_some()) == Some(true);
                if found {
                    continue;
                }
                // Deleted, and gone for good meanwhile: it is only there until
                // this is sent.
                let mut gone = Entry { removed: true, pending_sync: true, old: None, ..was.clone() };
                now_last(&mut gone);
                self.keep_unsent(es, gone);
            }
        });
    }

    /// Episodes of a season `account` watched here that the server hasn't been
    /// told about yet, those waiting on Undo included.
    pub fn unsynced_watched(&self, season_id: &str, account: &Account) -> Vec<Item> {
        let watched = |e: &&Entry| {
            e.played && e.pending_sync && e.item.season_id.as_deref() == Some(season_id) && e.belongs_to(account)
        };
        // The list and the trash are read together, as when they are saved.
        self.with_entries(|es| {
            let mut out: Vec<Item> = es.iter().filter(watched).map(|e| e.item.clone()).collect();
            self.with_trash(|t| {
                out.extend(t.iter().flat_map(|b| b.entries.iter().map(|t| &t.entry)).filter(watched).map(|e| e.item.clone()));
            });
            self.with_others(|others| out.extend(others.iter().filter(watched).map(|e| e.item.clone())));
            out
        })
        .unwrap_or_default()
    }

    /// Whether anything `account` watched or marked is still to be sent.
    pub fn has_unsent(&self, account: &Account) -> bool {
        let unsent = |e: &Entry| e.pending_sync && e.belongs_to(account);
        self.has_kept_marks(account)
            || self.with_entries(|es| es.iter().any(unsent) || self.with_others(|o| o.iter().any(unsent)) == Some(true)) == Some(true)
    }

    /// Sends the progress `account` made offline. Progress made under another
    /// account waits until that one signs in. Once the server is away the pass
    /// ends; a title it can't answer for right now waits for the next one.
    pub async fn send_progress(&self, client: &Client, account: &Account) -> Sent {
        let now = Instant::now();
        let pending: Vec<Unsent> = self
            .with_entries(|es| {
                let others = self.with_others(|o| o.clone()).unwrap_or_default();
                // Those kept aside are the older ones.
                (others.iter().map(|e| (e, true)).chain(es.iter().map(|e| (e, false))))
                    .filter(|(e, _)| e.waits_for_sync(now) && e.belongs_to(account))
                    .map(|(e, other)| Unsent {
                        id: e.id.clone(),
                        other,
                        ticks: e.position_ticks,
                        played: e.played,
                        mark: e.tells_watched(),
                        last_played: e.last_played.clone(),
                        place: e.place(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut sent = Sent::default();
        let mut finder = Finder::new(client);
        for Unsent { id, other, ticks, played, mark, last_played, place } in pending {
            let mut ticks_there = ticks;
            let mut last = last_played.as_deref();
            let at = place.as_deref().unwrap_or(&id);
            let uncounted = match client.item(at).await {
                Ok(there) => {
                    let behind = |e: &mut Entry| {
                        let behind = e.pending_sync && e.is_behind(&there, ticks) && !self.keeps_still(e);
                        behind.then(|| {
                            // Still open in the player: it may get further yet.
                            if e.open || e.position_ticks != ticks {
                                return None;
                            }
                            let kept = Kept::new(e, &there);
                            e.pending_sync = false;
                            e.unplaced = false;
                            Some(kept)
                        })
                    };
                    if let Some(kept) = self.with_unsent_of(&id, other, account, behind).flatten() {
                        log::info!("{id} was watched further elsewhere: its place here isn't sent");
                        sent.changed |= kept.is_some();
                        sent.kept.extend(kept);
                        continue;
                    }
                    let overtaken = |e: &mut Entry| {
                        // A mark being made by hand looks like a play.
                        let old = e.overtaken_by(&there) && !self.keeps_still(e);
                        if old && !mark && e.position_ticks == ticks && e.played == played {
                            e.pending_sync = false;
                            e.unplaced = false;
                        }
                        old
                    };
                    if self.with_unsent_of(&id, other, account, overtaken) == Some(true) {
                        log::info!("{id} was played elsewhere since: its place here isn't sent");
                        if !mark {
                            sent.changed = true;
                            sent.overtaken.push(there);
                            continue;
                        }
                        // Only that it was watched.
                        ticks_there = there.user_data.as_ref().map_or(0, |u| u.playback_position_ticks);
                        last = None;
                    }
                    Ok(mark && not_counted(&there))
                }
                // Marking the title below counts, and a place needs no count.
                Err(jellyfin::Error::NotFound(_)) if at != id || !mark => Ok(false),
                Err(e) => Err(e),
            };
            // Changed by a bulk mark since: that comes first.
            if self.with_unsent_of(&id, other, account, |e| e.pending_sync && e.played == played && !self.keeps_still(e)) != Some(true) {
                continue;
            }
            // Watched here: mark it watched there too. Otherwise only the resume
            // point moves, so something watched on another device stays watched.
            let result = async {
                let plays = uncounted?.then_some(1);
                if mark && place.is_some() {
                    // Clears the resume points of the other versions, or one of
                    // them stays in Continue Watching.
                    client.mark_played(&id).await?;
                }
                let sent = client.set_user_data(at, ticks_there, mark.then_some(true), last, plays).await;
                // That file is gone from the server, but the title isn't.
                let same_cut = || self.with_unsent_of(&id, other, account, |e| e.same_cut(&id)).unwrap_or(true);
                if at != id && matches!(sent, Err(jellyfin::Error::NotFound(_))) && (mark || same_cut()) {
                    return client.update_user_data(&id, ticks_there, mark.then_some(true), last).await;
                }
                sent
            }
            .await;
            // Its file may have been replaced by one with another name.
            let (result, placed) = match result {
                Err(gone @ jellyfin::Error::NotFound(_)) => {
                    let moved = match self.with_unsent_of(&id, other, account, |e| e.clone()) {
                        Some(e) => self.send_to_moved(client, &mut finder, &e).await,
                        None => Ok(Moved::Gone),
                    };
                    match moved {
                        Ok(Moved::Told) => (Ok(()), true),
                        Ok(Moved::Behind(there)) => {
                            let behind = |e: &mut Entry| {
                                (!e.open && e.position_ticks == ticks).then(|| {
                                    let kept = Kept::new(e, &there);
                                    (e.pending_sync, e.unplaced) = (false, false);
                                    kept
                                })
                            };
                            let kept = self.with_unsent_of(&id, other, account, behind).flatten();
                            sent.changed |= kept.is_some();
                            sent.kept.extend(kept);
                            continue;
                        }
                        Ok(Moved::Gone) => (Err(gone), false),
                        Err(e) => (Err(e), true),
                    }
                }
                result => (result, true),
            };
            match result {
                Ok(()) => {
                    self.with_unsent_of(&id, other, account, |e| {
                        // Unless it played again meanwhile.
                        if e.position_ticks == ticks && e.played == played {
                            e.pending_sync = false;
                            e.unplaced = false;
                        }
                    });
                    sent.count += 1;
                    sent.changed = true;
                }
                Err(e) if is_away(client, &e).await => {
                    log::debug!("offline progress sync: the server is away: {e}");
                    break;
                }
                // The others can still go out.
                Err(e) if e.is_transient() => log::warn!("progress of {id} waits: {e}"),
                Err(e) => {
                    // Nothing to sync to now.
                    log::warn!("couldn't sync progress of {id}: {e}");
                    sent.changed = true;
                    self.with_unsent_of(&id, other, account, |en| {
                        en.pending_sync = false;
                        en.unplaced = !placed;
                    });
                }
            }
        }
        if sent.changed {
            self.with_entries(drop_removed);
            self.with_others(drop_removed);
        }
        sent
    }

    /// What `account` has yet to send of `id`: from the list, or of the
    /// [`others`](Self::others).
    fn with_unsent_of<T>(&self, id: &str, other: bool, account: &Account, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.with_entries(|es| {
            let own = |e: &&mut Entry| e.id == id && e.belongs_to(account);
            if other { self.with_others(|o| o.iter_mut().find(own).map(f)).flatten() } else { es.iter_mut().find(own).map(f) }
        })
        .flatten()
    }
}
