//! What is watched: what was played or marked here, and what the server says.

use jellyfin::ItemsQuery;

use super::*;

/// How long the server may take to hear that something was watched here.
const REPORT_GRACE: Duration = Duration::from_secs(120);

/// The settings for what counts as watched.
#[derive(Debug, Clone, Copy)]
pub struct WatchedAt {
    pub rule: crate::progress::WatchedRule,
    /// Chapter names mark the credits where the server doesn't.
    pub by_chapters: bool,
}

/// What was played here in the last minutes, as the server may not know yet.
#[derive(Default)]
pub(super) struct Recent {
    /// Finished here.
    finished: Vec<(String, Instant)>,
    /// The download playing (or just stopped), and when it last said so.
    playing: Option<(String, Instant)>,
}

/// A download as it was before [`Downloads::unwatch`].
#[derive(Debug, Clone)]
pub struct Before {
    pub id: String,
    /// Whether it was watched, and since when.
    pub watched: Option<Option<i64>>,
    /// As [`Entry::again`].
    pub again: bool,
    pub position_ticks: i64,
    pub pending_sync: bool,
    pub unplaced: bool,
    /// No download, but what was kept aside until it is sent.
    pub aside: Option<Box<Entry>>,
}

impl Before {
    pub fn put_back(&self, e: &mut Entry) {
        // Not over what was played since.
        if e.position_ticks == 0 && !e.pending_sync && !e.unplaced {
            e.position_ticks = self.position_ticks;
            e.pending_sync = self.pending_sync;
            e.unplaced = self.unplaced;
        }
        if let Some(watched_at) = self.watched {
            e.played = true;
            e.watched_at = watched_at;
            e.again = self.again;
        }
    }
}

/// The shows and films with a download that `id` is about: a film, an
/// episode, or a season or series with all of its episodes.
pub fn shows_marked(list: &[Entry], id: &str) -> Vec<String> {
    let about = |e: &&Entry| e.has_version(id) || [&e.item.series_id, &e.item.season_id].into_iter().any(|i| i.as_deref() == Some(id));
    list.iter().filter(about).map(|e| group_key(&e.item)).collect::<HashSet<_>>().into_iter().collect()
}

/// How much of a download counts as watched (0 to 1): up to its credits
/// where they are marked, as in the player.
pub fn watched_share(count: WatchedAt, e: &Entry) -> f64 {
    let e = e.copy();
    let Some(runtime) = e.item.runtime_secs().filter(|r| *r > 0.0) else { return count.rule.share };
    let chapters = if count.by_chapters { e.chapters() } else { &[] };
    crate::progress::watched_mark(count.rule, &jellyfin::fill_segments(&e.markers(), chapters, runtime), runtime) / runtime
}

/// Copies the server's resume point and watched state onto a download,
/// unless offline progress is waiting to go the other way. `mark`: how much of
/// it counts as watched here (0 to 1), see [`watched_share`]. `just_watched`:
/// it was finished here moments ago ([`Downloads::watched_now`]). Whether
/// anything changed.
pub fn take_server_state(e: &mut Entry, ud: &jellyfin::UserData, mark: f64, just_watched: bool) -> bool {
    e.played_there.clone_from(&ud.last_played_date);
    // Another cut's place means nothing in this file.
    let other_cut = crate::versions::kept_at(ud).is_some_and(|id| !e.same_cut(id));
    let ticks = if !other_cut { ud.playback_position_ticks } else if ud.played { 0 } else { e.position_ticks };
    if e.played && !ud.played {
        // Watched here as far as Settings ask, but not far enough for the
        // server's own mark.
        let past_mark = e.item.run_time_ticks.is_some_and(|t| t > 0 && ticks as f64 / t as f64 >= mark);
        // Or finished moments ago, and the server hasn't the report yet.
        if past_mark || just_watched {
            return false;
        }
    }
    // Downloaded to see it again, and it was, on another device.
    let seen_again = e.again && ud.played && e.seen_since_added(ud.last_played_date.as_deref(), ticks);
    if e.pending_sync || e.unplaced || (!seen_again && e.position_ticks == ticks && e.played == ud.played) {
        return false;
    }
    // Asked for though it was watched already, and still in the queue.
    let watched_before = ud.played && !e.played && !e.auto && !e.is_here() && !e.seen_since_added(ud.last_played_date.as_deref(), ticks);
    e.position_ticks = ticks;
    if watched_before {
        e.again = true;
    } else if ud.played && (seen_again || !(e.played || e.again)) {
        e.finish(now_unix());
    }
    if !ud.played {
        e.watched_at = None;
        if std::mem::take(&mut e.again) {
            e.not_queued_as_watched();
        }
    }
    e.played = ud.played;
    true
}

/// What [`Downloads::ask_watched`] heard.
#[derive(Debug, Default)]
pub struct Heard {
    /// Something here is another than before.
    pub changed: bool,
    /// Finished downloads that were watched to the end on another device.
    pub watched: Vec<Item>,
    /// The server answered everything.
    pub reached: bool,
}

/// Downloads asked about at once.
const PAGE: usize = 100;

impl Downloads {
    /// Takes over what `account` watched of its finished downloads on other
    /// devices.
    pub async fn ask_watched(&self, client: &Client, account: &Account, count: WatchedAt) -> Heard {
        let finished = |e: &&Entry| e.is_here() && e.belongs_to(account);
        let ids: Vec<String> =
            self.with_entries(|es| es.iter().filter(finished).map(|e| e.id.clone()).collect()).unwrap_or_default();
        let mut heard = Heard { reached: true, ..Heard::default() };
        for ids in ids.chunks(PAGE) {
            let items = match client.items(&ItemsQuery::new().ids(ids)).await {
                Ok(page) => page.items,
                Err(e) => {
                    log::debug!("what was watched elsewhere: {e}");
                    // What the others said counts all the same.
                    heard.reached = false;
                    break;
                }
            };
            for item in items {
                let date = || self.with_entry(&item.id, |e| e.played_there.clone());
                let before = date();
                let (changed, watched) = self.take_watched(&item, account, count);
                // Only another date has to be saved too: Home without the server goes by it.
                heard.changed |= changed || before != date();
                if watched {
                    heard.watched.push(item);
                }
            }
        }
        heard
    }

    /// [`take_watch`](Self::take_watch) of the download of `item`, if it is
    /// `account`'s and doesn't play right now.
    pub fn take_watched(&self, item: &Item, account: &Account, count: WatchedAt) -> (bool, bool) {
        if self.is_playing(&item.id) { (false, false) } else { self.follow(item, account, count) }
    }

    /// The same of one that played a moment ago too: the server's place won
    /// over the one from here ([`Sent::theirs`]).
    pub fn follow(&self, item: &Item, account: &Account, count: WatchedAt) -> (bool, bool) {
        let Some(data) = &item.user_data else { return (false, false) };
        let take = |e: &mut Entry| if e.belongs_to(account) { self.take_watch(e, data, count) } else { (false, false) };
        self.with_entry(&item.id, take).unwrap_or_default()
    }

    /// [`take_server_state`], and whether that says a finished download was
    /// watched since. One that was watched when it was queued (to see it again)
    /// wasn't. Nothing changes while a mark of its show can be undone.
    pub fn take_watch(&self, e: &mut Entry, ud: &jellyfin::UserData, count: WatchedAt) -> (bool, bool) {
        if self.keeps_still(e) {
            return (false, false);
        }
        let before = e.seen();
        let changed = take_server_state(e, ud, watched_share(count, e), self.watched_now(&e.id));
        (changed, changed && e.seen() && !before && e.is_here() && !e.item.played())
    }

    /// Notes the position of a downloaded item while or after it plays.
    /// `local`: played from the download, so the server may not know yet.
    /// `at`: the time now, in ISO 8601. Whether it is downloaded.
    pub fn note_progress(&self, id: &str, position_ticks: i64, finished: bool, local: bool, at: String) -> bool {
        if finished {
            self.played_out(id);
        } else {
            self.note_playing(id);
        }
        self.with_played(id, |e| {
            if !local {
                // The server hears of a stream as it plays: what it has may be
                // from here.
                e.begun_from = None;
            } else if !e.pending_sync {
                e.begun_from = Some(e.known_place());
            }
            e.position_ticks = if finished { 0 } else { position_ticks };
            if finished {
                e.finish(now_unix());
            }
            e.last_played = Some(at);
            e.open = local;
            if local {
                e.note_local(finished, Instant::now());
            }
        })
        .is_some()
    }

    /// Playback of `id` was stopped, and its last report goes to the server.
    /// The screens show where it is now, and have to look once more after
    /// [`UNSENT_AFTER`]: see [`Entry::shows_unsent`].
    pub fn note_stopped(&self, id: &str) {
        self.with_played(id, |e| {
            if matches!(e.live, Live::Playing(_)) {
                e.live = Live::Stopped(Instant::now());
            }
            // Its newer file came while it played: the next time plays that.
            e.leave_old_cut();
        });
    }

    /// Whether the last report of `id` is still without an answer, so that its
    /// line says something else now than when it was stopped.
    pub fn still_unsent(&self, id: &str) -> bool {
        self.with_entry(id, |e| e.is_unsynced()) == Some(true)
    }

    /// A rewatch started: these downloads of `account` start over with it.
    /// Returns how they were, for [`Before::put_back`].
    pub fn unwatch(&self, ids: &[String], account: &Account) -> Vec<Before> {
        // Without a download of their own, there is only what the server
        // hasn't been told, and that is over.
        let aside = self.take_aside(account, |e| ids.contains(&e.id)).into_iter().map(|e| Before {
            id: e.id.clone(),
            watched: None,
            again: false,
            position_ticks: 0,
            pending_sync: false,
            unplaced: false,
            aside: Some(Box::new(e)),
        });
        self.with_entries(|es| {
            es.iter_mut()
                .filter(|e| ids.contains(&e.id) && e.belongs_to(account))
                .map(|e| {
                    let (position_ticks, pending_sync, again) = (e.position_ticks, e.pending_sync, e.again);
                    let was = Before { id: e.id.clone(), watched: e.watch_again(), again, position_ticks, pending_sync, unplaced: e.unplaced, aside: None };
                    e.position_ticks = 0;
                    // The server has just been told the same.
                    e.pending_sync = false;
                    e.unplaced = false;
                    e.live = Live::No;
                    was
                })
                .chain(aside)
                .collect()
        })
        .unwrap_or_default()
    }

    /// That was undone.
    pub fn rewatched<'a>(&self, was: impl IntoIterator<Item = &'a Before>) {
        self.with_entries(|es| {
            for b in was {
                if let Some(e) = &b.aside {
                    self.keep_unsent(es, Entry::clone(e));
                } else if let Some(i) = position_of(es, &b.id) {
                    b.put_back(&mut es[i]);
                }
            }
        });
    }

    /// An episode was finished here just now (before anything else is told).
    pub fn finished_now(&self, id: &str) {
        if let Ok(mut r) = self.recent.lock() {
            r.finished.retain(|(i, t)| i != id && t.elapsed() < REPORT_GRACE);
            r.finished.push((id.to_string(), Instant::now()));
        }
    }

    /// Whether it was finished here so recently that the server may not know.
    pub fn watched_now(&self, id: &str) -> bool {
        self.recent.lock().is_ok_and(|r| r.finished.iter().any(|(i, t)| i == id && t.elapsed() < REPORT_GRACE))
    }

    /// Something was marked unwatched by hand: believe the server at once.
    pub fn forget_finished_now(&self) {
        if let Ok(mut r) = self.recent.lock() {
            r.finished.clear();
        }
    }

    /// A download is playing. The server calls it watched a little before the
    /// end, which must not reach the cleanup while its file is in use.
    pub fn note_playing(&self, id: &str) {
        if let Ok(mut r) = self.recent.lock() {
            r.playing = Some((id.to_string(), Instant::now()));
        }
    }

    /// It was watched to its end: a clean-up may take it at once.
    fn played_out(&self, id: &str) {
        if let Ok(mut r) = self.recent.lock() {
            r.playing.take_if(|(i, _)| i == id);
        }
    }

    fn playing(&self, is_it: impl Fn(&str) -> bool) -> bool {
        self.recent.lock().is_ok_and(|r| r.playing.as_ref().is_some_and(|(i, t)| is_it(i) && t.elapsed() < LIVE_GRACE))
    }

    pub fn is_playing(&self, id: &str) -> bool {
        self.playing(|i| i == id)
    }

    /// [`is_playing`](Self::is_playing), also by the id of another version.
    pub fn plays(&self, e: &Entry) -> bool {
        self.playing(|i| e.has_version(i))
    }

    /// Leaves the downloads of these shows (series ids) and films alone until
    /// [`release`](Self::release): neither what the server says is watched nor
    /// a clean-up reaches them, as Undo of a mark couldn't bring back a deleted
    /// file. Each hold needs its own release.
    pub fn hold(&self, shows: &[String]) {
        if let Ok(mut held) = self.holds.lock() {
            for s in shows {
                *held.entry(s.clone()).or_default() += 1;
            }
        }
    }

    pub fn release(&self, shows: &[String]) {
        if let Ok(mut held) = self.holds.lock() {
            for s in shows {
                if let Some(n) = held.get_mut(s) {
                    *n -= 1;
                    if *n == 0 {
                        held.remove(s);
                    }
                }
            }
        }
    }

    /// Whether the downloads `account` has of `show` are left alone: also while
    /// a mark of its own waits for the server.
    pub fn is_held(&self, show: &str, account: &Account) -> bool {
        self.holds_show(show) || self.waits_for_mark(show, |a| a == account)
    }

    /// The same for one download.
    pub fn keeps_still(&self, e: &Entry) -> bool {
        let show = group_key(&e.item);
        self.holds_show(&show) || self.waits_for_mark(&show, |a| e.belongs_to(a))
    }

    fn holds_show(&self, show: &str) -> bool {
        self.holds.lock().is_ok_and(|held| held.contains_key(show))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNT: WatchedAt =
        WatchedAt { rule: crate::progress::WatchedRule { share: 0.9, at_credits: true }, by_chapters: true };

    #[test]
    fn a_mark_holds_the_downloads_it_is_about() {
        let entry = |id: &str, kind, show: Option<&str>, season: Option<&str>| {
            let item = Item { id: id.into(), kind, series_id: show.map(Into::into), season_id: season.map(Into::into), ..Default::default() };
            Entry { id: id.into(), item, ..Default::default() }
        };
        let list = [
            entry("e1", ItemKind::Episode, Some("show"), Some("s1")),
            entry("e2", ItemKind::Episode, Some("show"), Some("s2")),
            entry("film", ItemKind::Movie, None, None),
        ];
        for (id, held) in [("e1", "show"), ("s2", "show"), ("show", "show"), ("film", "film")] {
            assert_eq!(shows_marked(&list, id), [held], "{id}");
        }
        assert!(shows_marked(&list, "other").is_empty());
    }

    /// Its show was held as its download started, so its mark waits.
    #[test]
    fn a_download_of_something_watched_stays_though_its_mark_waits() {
        let watched = |at: &str| jellyfin::UserData { played: true, last_played_date: Some(at.into()), ..Default::default() };
        let item = Item { id: "waits".into(), user_data: Some(watched("2022-04-15T00:00:00Z")), ..Default::default() };
        let mut e = Entry { id: "waits".into(), item, state: State::Done, added: 1_700_000_000, ..Default::default() };
        e.note_watched_before();
        assert!(take_server_state(&mut e, &watched("2022-04-15T00:00:00Z"), 0.9, false));
        assert!(e.played && !e.seen());
        assert!(take_server_state(&mut e, &watched("2024-01-01T00:00:00Z"), 0.9, false));
        assert!(e.seen());
    }

    #[test]
    fn a_film_watched_again_stays_until_it_is_seen() {
        let seen = |at: &str| jellyfin::UserData { played: true, last_played_date: Some(at.into()), ..Default::default() };
        let mut e = Entry {
            id: "again-film".into(),
            item: Item { id: "again-film".into(), kind: ItemKind::Movie, ..Default::default() },
            state: State::Done,
            added: 1_600_000_000,
            played: true,
            watched_at: Some(1_650_000_000),
            ..Default::default()
        };
        assert!(e.see_again(1_700_000_000));
        assert!(!e.seen());
        // The play from before is no news.
        assert!(!take_server_state(&mut e, &seen("2022-04-15T00:00:00Z"), 0.9, false));
        assert!(!e.seen());
        assert!(take_server_state(&mut e, &seen("2024-01-01T00:00:00Z"), 0.9, false));
        assert!(e.seen());
        assert!(e.watched_at.is_some_and(|at| at > 1_700_000_000), "its days count from now");
        // Not watched: there is nothing to see again.
        let mut e = Entry { played: false, ..e };
        assert!(!e.see_again(1_800_000_000));
    }

    #[test]
    fn only_a_new_watch_of_a_finished_download_counts() {
        let list = Downloads::default();
        let entry = |id: &str, state, queued_as_played| Entry {
            id: id.into(),
            state,
            item: Item { id: id.into(), user_data: Some(jellyfin::UserData { played: queued_as_played, ..Default::default() }), ..Default::default() },
            ..Entry::default()
        };
        let seen = jellyfin::UserData { played: true, ..Default::default() };
        let unseen = jellyfin::UserData::default();
        assert_eq!(list.take_watch(&mut entry("tw1", State::Done, false), &seen, COUNT), (true, true));
        // Downloaded again to rewatch, or not there yet.
        assert_eq!(list.take_watch(&mut entry("tw1", State::Done, true), &seen, COUNT), (true, false));
        assert_eq!(list.take_watch(&mut entry("tw1", State::Queued, false), &seen, COUNT), (true, false));
        // The server hasn't heard yet that it was just finished here.
        let mut e = Entry { played: true, ..entry("tw2", State::Done, false) };
        list.finished_now("tw2");
        assert_eq!(list.take_watch(&mut e, &unseen, COUNT), (false, false));
        assert!(e.played);
        // Stopped past the mark set here, short of the server's own.
        let mut e = Entry { played: true, ..entry("tw4", State::Done, false) };
        e.item.run_time_ticks = Some(1000);
        let stopped = |at| jellyfin::UserData { playback_position_ticks: at, ..Default::default() };
        assert!(!take_server_state(&mut e, &stopped(850), 0.8, false));
        assert!(e.played);
        assert!(take_server_state(&mut e, &stopped(700), 0.8, false));
        assert!(!e.played);
        let mut e = Entry { played: true, ..entry("tw3", State::Done, false) };
        assert_eq!(list.take_watch(&mut e, &unseen, COUNT), (true, false));
        assert!(!e.played);
    }
}
