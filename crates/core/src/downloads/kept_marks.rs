//! "Mark watched" and "Mark unwatched" pressed while Jellyfin can't be
//! reached: kept until it can, and what the downloads show meanwhile.
//! [`crate::marking::later`] sends them.

use std::sync::Weak;

use jiff::Timestamp;

use super::newer::Finder;
use super::sync::CLOCKS;
use super::*;
use crate::marking::{Scope, Was, is_special};

/// Settings key of the marks that wait for the server.
pub const MARKS_KEY: &str = "marks.waiting";

/// What was marked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// A film, episode, season or show.
    One(String),
    /// Episodes of a show.
    Episodes { series: String, scope: Scope },
    /// An episode goes back to what it was: Undo came after the server had
    /// taken its mark, and it was away again.
    Back(Was),
}

impl Target {
    /// The id a page has of it.
    pub fn id(&self) -> &str {
        match self {
            Target::One(id) => id,
            Target::Episodes { series, .. } => series,
            Target::Back(was) => &was.id,
        }
    }
}

/// A mark that waits for the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeptMark {
    /// Tells it from the others, also from an older one of the same title.
    pub number: u64,
    account: Account,
    pub target: Target,
    pub played: bool,
    /// When it was made (Unix seconds).
    pub at: i64,
    /// The shows and films whose downloads it is about ([`group_key`]).
    shows: Vec<String>,
    /// Season and number of the last one, for [`Scope::UpTo`], if known.
    upto: Option<(i32, i32)>,
    /// The downloads that were watched only with it.
    pub news: Vec<String>,
    /// Somebody holds the other end while Undo is offered.
    #[serde(skip)]
    offer: Weak<()>,
}

/// What a mark that waits makes of a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkWaiting {
    pub played: bool,
    /// Where it was left goes also if it is `played` already.
    pub clears: bool,
}

/// Where a title belongs: what tells whether a mark is about it.
#[derive(Debug, Clone)]
pub(super) struct Place {
    kind: ItemKind,
    series: Option<String>,
    season: Option<String>,
    /// It is among the specials.
    special: bool,
    /// Season and number of an episode.
    number: Option<(i32, i32)>,
    /// A season's own.
    season_number: Option<i32>,
    /// When the server last had it played.
    last: Option<Timestamp>,
}

impl Place {
    fn of(item: &Item) -> Self {
        Self {
            kind: item.kind,
            series: item.series_id.clone(),
            season: item.season_id.clone(),
            special: is_special(item),
            number: number_of(item),
            season_number: item.index_number.filter(|_| item.kind == ItemKind::Season),
            last: last_played(item),
        }
    }
}

impl KeptMark {
    /// Whether it is about the title `item`.
    pub fn is_about(&self, item: &Item) -> bool {
        self.covers(&item.id, &Place::of(item))
    }

    fn covers(&self, title: &str, item: &Place) -> bool {
        let is = |of: &Option<String>, id: &str| of.as_deref() == Some(id);
        let season = item.kind == ItemKind::Season;
        match &self.target {
            Target::Back(was) => title == was.id,
            Target::One(id) => title == id || is(&item.season, id) || is(&item.series, id),
            Target::Episodes { series, scope } => {
                if !is(&item.series, series) {
                    return *scope == Scope::Show && title == series;
                }
                match scope {
                    Scope::Show => true,
                    Scope::All if season => item.season_number != Some(0),
                    Scope::All => !item.special,
                    Scope::Season { id, .. } => title == id || is(&item.season, id),
                    // Those before its own.
                    Scope::UpTo(_) if season => self.upto.zip(item.season_number).is_some_and(|((last, _), n)| 0 < n && n < last),
                    Scope::UpTo(id) => {
                        let before = |(season, last): (i32, i32), (s, n): (i32, i32)| (s == 0) == (season == 0) && (s, n) <= (season, last);
                        title == id || self.upto.zip(item.number).is_some_and(|(upto, n)| before(upto, n))
                    }
                    Scope::Picked(ids) => ids.iter().any(|id| id == title),
                }
            }
        }
    }

    fn covers_download(&self, e: &Entry) -> bool {
        let named = || match &self.target {
            Target::One(id) | Target::Episodes { scope: Scope::UpTo(id), .. } => e.has_version(id),
            Target::Episodes { scope: Scope::Picked(ids), .. } => ids.iter().any(|id| e.has_version(id)),
            _ => false,
        };
        e.belongs_to(&self.account) && (self.is_about(&e.item) || named())
    }

    /// Whether it changes a title that is `played`. One marked by itself also
    /// loses its place, as on the server.
    fn changes(&self, played: bool) -> bool {
        self.played != played || matches!(self.target, Target::One(_))
    }

    /// Whether the server has a later play of `there`, which counts instead.
    pub fn overtaken_by(&self, there: &Item) -> bool {
        self.is_before(last_played(there))
    }

    fn is_before(&self, played: Option<Timestamp>) -> bool {
        let at = Timestamp::from_second(self.at).ok();
        played.zip(at).is_some_and(|(last, at)| last - at > CLOCKS)
    }

    /// The shows and films it is about, as far as was known without the
    /// server.
    pub fn shows(&self) -> &[String] {
        &self.shows
    }

    /// Undo is still offered, so nobody hears of it yet.
    pub fn is_offered(&self) -> bool {
        self.offer.strong_count() > 0
    }
}

/// A mark that was just kept, for its Undo. It isn't sent while this lives.
#[derive(Debug)]
pub struct Offer {
    number: u64,
    /// The downloads as they were.
    before: Vec<Entry>,
    /// Every download it is about.
    about: Vec<String>,
    /// Older marks of the same title, which it took the place of.
    replaced: Vec<KeptMark>,
    _held: Arc<()>,
}

impl Offer {
    pub fn before(&self) -> &[Entry] {
        &self.before
    }

    pub fn about(&self) -> &[String] {
        &self.about
    }
}

impl Downloads {
    /// Reads the marks of the last run.
    pub fn read_marks(&self, store: &store::Store) {
        match store.get(MARKS_KEY) {
            Ok(marks) => drop(self.with_marks(|m| *m = marks.unwrap_or_default())),
            Err(e) => log::warn!("marks that wait for the server unreadable: {e}"),
        }
    }

    pub(super) fn with_marks<T>(&self, f: impl FnOnce(&mut Vec<KeptMark>) -> T) -> Option<T> {
        self.marks.lock().ok().map(|mut m| f(&mut m))
    }

    /// Saves them. The lock is held meanwhile, so the last change is the one
    /// that stays.
    fn save_marks(&self, store: &store::Store) -> store::Result<()> {
        self.with_marks(|m| store.set(MARKS_KEY, m)).unwrap_or(Ok(()))
    }

    /// The marks `account` made that wait, the oldest first.
    pub fn kept_marks(&self, account: &Account) -> Vec<KeptMark> {
        self.with_marks(|m| m.iter().filter(|m| m.account == *account).cloned().collect()).unwrap_or_default()
    }

    pub fn has_kept_marks(&self, account: &Account) -> bool {
        self.with_marks(|m| m.iter().any(|m| m.account == *account)) == Some(true)
    }

    /// Whether a mark of `show` ([`group_key`]) waits that somebody made of
    /// whom `whose` says yes.
    pub fn waits_for_mark(&self, show: &str, whose: impl Fn(&Account) -> bool) -> bool {
        self.with_marks(|m| m.iter().any(|m| whose(&m.account) && m.shows.iter().any(|s| s == show))) == Some(true)
    }

    /// Keeps a mark until the server can be told, and changes the downloads at
    /// once. What was watched of them before and says otherwise isn't sent any
    /// more. Not kept if it can't be saved: it would be lost with the app.
    pub fn keep_mark(&self, store: &store::Store, account: &Account, target: Target, played: bool, at: i64) -> store::Result<Offer> {
        let held = Arc::new(());
        let (mut shows, upto) = self
            .with_entries(|es| {
                let upto = match &target {
                    Target::Episodes { scope: Scope::UpTo(id), .. } => {
                        let last = es.iter().find(|e| e.has_version(id)).and_then(|e| number_of(&e.item));
                        last.or_else(|| self.places.lock().ok()?.get(id)?.number)
                    }
                    _ => None,
                };
                (shows_marked(es, target.id()), upto)
            })
            .unwrap_or_default();
        if shows.is_empty() {
            shows.push(target.id().to_owned());
        }
        let mut mark = KeptMark {
            number: 0,
            account: account.clone(),
            target,
            played,
            at,
            shows,
            upto,
            news: Vec::new(),
            offer: Arc::downgrade(&held),
        };
        self.with_entries(|es| {
            let new = |e: &&Entry| played && !e.played && e.is_here() && mark.covers_download(e);
            mark.news = es.iter().filter(new).map(|e| e.id.clone()).collect();
        });
        let before_it = self.with_marks(|m| {
            let was = m.clone();
            mark.number = next_number(m);
            // The same once more: the last one counts.
            let replaced: Vec<KeptMark> = m.extract_if(.., |m| m.account == *account && m.target == mark.target).collect();
            if played {
                mark.news.extend(replaced.iter().flat_map(|old| old.news.clone()));
            }
            m.push(mark.clone());
            (was, replaced)
        });
        let (before_it, replaced) = before_it.unwrap_or_default();
        if let Err(e) = self.save_marks(store) {
            self.with_marks(|m| *m = before_it);
            return Err(e);
        }
        if !played {
            self.forget_finished_now();
        }
        let (mut before, mut about) = (Vec::new(), Vec::new());
        self.each_progress(|e| {
            if !mark.covers_download(e) {
                return;
            }
            about.push(e.id.clone());
            if mark.changes(e.played) {
                before.push(e.clone());
                e.marked_here(played, at);
            }
        });
        Ok(Offer { number: mark.number, before, about, replaced, _held: held })
    }

    /// Undo: the mark is never sent, and the downloads are as they were, but
    /// for what was played or marked since. False if it is too late.
    pub fn take_back_mark(&self, store: &store::Store, offer: &Offer) -> bool {
        let taken = self.with_marks(|m| {
            let i = m.iter().position(|m| m.number == offer.number)?;
            let taken = m.remove(i);
            let later = m[i..].to_vec();
            // What was marked before it still waits.
            m.extend(offer.replaced.iter().cloned());
            m.sort_by_key(|m| m.number);
            Some((taken, later))
        });
        let Some((mark, later)) = taken.flatten() else { return false };
        if let Err(e) = self.save_marks(store) {
            log::warn!("couldn't save that a mark was undone: {e}");
        }
        let mut left: Vec<&Entry> = offer.before.iter().filter(|e| !later.iter().any(|m| m.covers_download(e))).collect();
        self.each_progress(|e| {
            let same = |was: &&&Entry| was.id == e.id && was.user_id == e.user_id && was.server_id == e.server_id;
            let Some(i) = left.iter().position(|was| same(&was)) else { return };
            e.unmarked_here(left.remove(i), mark.played);
        });
        // Only there until it is sent, and gone from the list meanwhile.
        self.with_entries(|es| left.iter().filter(|e| e.pending_sync).for_each(|e| self.keep_unsent(es, Entry { removed: true, old: None, ..Entry::clone(e) })));
        true
    }

    /// The server took a mark of `was`, which was undone, and can't be told
    /// now. Its download is as it was already.
    pub fn keep_back(&self, store: &store::Store, account: &Account, was: Was, at: i64) {
        let shows = self.with_entries(|es| shows_marked(es, &was.id)).filter(|s| !s.is_empty()).unwrap_or_else(|| vec![was.id.clone()]);
        self.with_marks(|m| {
            let (number, played) = (next_number(m), was.played);
            m.push(KeptMark {
                number,
                account: account.clone(),
                target: Target::Back(was),
                played,
                at,
                shows,
                upto: None,
                news: Vec::new(),
                offer: Weak::new(),
            });
        });
        if let Err(e) = self.save_marks(store) {
            log::warn!("couldn't save what goes back: {e}");
        }
    }

    /// The download `id` is `now` on the server: so is what was marked.
    pub(super) fn marks_follow(&self, id: &str, now: &str) {
        self.with_marks(|m| {
            for mark in m.iter_mut() {
                match &mut mark.target {
                    Target::One(of) | Target::Back(Was { id: of, .. }) | Target::Episodes { scope: Scope::UpTo(of), .. } if of == id => *of = now.to_owned(),
                    Target::Episodes { scope: Scope::Picked(ids), .. } => ids.iter_mut().filter(|of| *of == id).for_each(|of| *of = now.to_owned()),
                    _ => {}
                }
            }
        });
    }

    /// Where the title `id` of `account` is on the server now, which has a new
    /// id for a file that was replaced. `None`: it is gone.
    pub(crate) async fn title_now(&self, client: &Client, id: &str, account: &Account) -> jellyfin::Result<Option<Item>> {
        let Some(item) = self.with_progress_of(id, account, |e| e.item_known_by_id()) else { return Ok(None) };
        if item.id != id {
            // The download has moved there already.
            match client.item(&item.id).await {
                Err(jellyfin::Error::NotFound(_)) => {}
                found => return found.map(Some),
            }
        }
        Finder::new(client).find(&item).await
    }

    /// The server has it, or never will.
    pub fn mark_done(&self, store: &store::Store, number: u64) {
        self.with_marks(|m| m.retain(|m| m.number != number));
        if let Err(e) = self.save_marks(store) {
            log::warn!("couldn't save that a mark was sent: {e}");
        }
    }

    /// The server won't have a mark of `items`, which it sent: their downloads
    /// are as they are there again.
    pub fn take_refused(&self, items: &[Item], account: &Account) {
        for item in items {
            let Some(there) = &item.user_data else { continue };
            // Never far enough to stay watched here.
            self.with_progress_of(&item.id, account, |e| take_server_state(e, there, f64::INFINITY, false));
        }
    }

    /// `item` as the server sent it for a page, with the marks it hasn't heard
    /// of. Where it belongs is remembered, for the marks made on that page.
    pub fn with_kept_marks(&self, item: &mut Item, account: &Account) {
        if let Ok(mut places) = self.places.lock() {
            places.insert(item.id.clone(), Place::of(item));
        }
        let of_it = |m: &&KeptMark| m.account == *account && m.is_about(item) && !m.overtaken_by(item);
        // One after the other, as they are sent: a place that one clears is gone.
        let changed = |m: &mut Vec<KeptMark>| m.iter().filter(of_it).fold(None, |now, m| if m.changes(now.unwrap_or(item.played())) { Some(m.played) } else { now });
        let Some(played) = self.with_marks(changed).flatten() else { return };
        let ud = item.user_data.get_or_insert_with(Default::default);
        if ud.played != played || ud.playback_position_ticks > 0 {
            ud.played = played;
            ud.playback_position_ticks = 0;
            ud.played_percentage = None;
            // Of a season or show.
            let left = if played { Some(0) } else { item.child_count.filter(|_| item.kind == ItemKind::Season) };
            ud.unplayed_item_count = ud.unplayed_item_count.and(left).or(ud.unplayed_item_count);
        }
    }

    /// What the marks of `account` that wait make of titles, by id: of those
    /// marked, and of what pages showed. For pages that can't load again.
    pub fn marks_waiting(&self, account: &Account) -> HashMap<String, MarkWaiting> {
        let marks = self.kept_marks(account);
        let mut now = HashMap::new();
        if marks.is_empty() {
            return now;
        }
        let places = self.places.lock().map(|p| p.clone()).unwrap_or_default();
        // The later one counts.
        for mark in &marks {
            let before = now.clone();
            let waiting = MarkWaiting { played: mark.played, clears: matches!(mark.target, Target::One(_)) };
            // Also those no page has shown yet.
            let named = match &mark.target {
                Target::Episodes { scope: Scope::Picked(ids), .. } => ids.as_slice(),
                Target::Episodes { scope: Scope::UpTo(id), .. } => std::slice::from_ref(id),
                Target::Episodes { scope: Scope::All | Scope::Season { .. }, .. } => &[],
                Target::One(id) | Target::Back(Was { id, .. }) | Target::Episodes { series: id, scope: Scope::Show } => std::slice::from_ref(id),
            };
            now.extend(named.iter().filter(|id| !places.get(*id).is_some_and(|p| mark.is_before(p.last))).map(|id| (id.clone(), waiting)));
            let about = |(id, place): &(&String, &Place)| mark.covers(id, place) && !mark.is_before(place.last);
            now.extend(places.iter().filter(about).map(|(id, _)| (id.clone(), waiting)));
            // A place that an earlier one clears is gone.
            for (id, w) in &mut now {
                w.clears |= before.get(id).is_some_and(|b| b.clears || b.played != w.played);
            }
        }
        // With one unwatched, nor is all of what it is in watched.
        for (id, place) in places.iter().filter(|(_, p)| !p.special) {
            if now.get(id).is_some_and(|w| !w.played) {
                let whole = [&place.series, &place.season].into_iter().flatten().cloned();
                now.extend(whole.map(|id| (id, MarkWaiting { played: false, clears: false })));
            }
        }
        // Played since: that has its own place, or says otherwise. Still told,
        // or an open page would go back to what it had before the mark.
        self.each_progress(|e| {
            if e.pending_sync
                && e.belongs_to(account)
                && let Some(w) = now.get_mut(&e.id).filter(|w| w.played != e.played || e.position_ticks > 0)
            {
                *w = MarkWaiting { played: e.played, clears: false };
            }
        });
        now
    }

    /// Whether the progress `account` made of `id` tells the server that it was
    /// watched to its end, which counts for more than a mark: it has its own
    /// date.
    pub fn tells_watched(&self, id: &str, account: &Account) -> bool {
        self.with_progress_of(id, account, |e| e.pending_sync && e.tells_watched()) == Some(true)
    }
}

fn last_played(item: &Item) -> Option<Timestamp> {
    crate::dates::moment(item.user_data.as_ref()?.last_played_date.as_deref()?)
}

/// Season and number of an episode.
pub(super) fn number_of(item: &Item) -> Option<(i32, i32)> {
    item.parent_index_number.zip(item.index_number).filter(|_| item.kind == ItemKind::Episode)
}

/// Never one that an Undo from before still has.
fn next_number(marks: &[KeptMark]) -> u64 {
    let now = u64::try_from(Timestamp::now().as_microsecond()).unwrap_or(0);
    marks.iter().map(|m| m.number + 1).max().unwrap_or(0).max(now)
}

impl Entry {
    /// Marked by hand while the server is away.
    fn marked_here(&mut self, played: bool, at: i64) {
        self.position_ticks = 0;
        // Watched here before the mark: the server hears when.
        if !(played && self.played) {
            self.pending_sync = false;
            self.unplaced = false;
            self.live = Live::No;
        }
        if !played {
            self.watch_again();
        } else if !self.seen() {
            self.finish(at);
        }
    }

    /// That was undone. `was`: from before it.
    fn unmarked_here(&mut self, was: &Entry, played: bool) {
        let since = self.played != played || self.position_ticks != 0 || self.last_played != was.last_played;
        if since {
            return;
        }
        self.played = was.played;
        self.watched_at = was.watched_at;
        self.again = was.again;
        self.position_ticks = was.position_ticks;
        self.pending_sync = was.pending_sync;
        self.unplaced = was.unplaced;
        self.item.user_data.clone_from(&was.item.user_data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Account {
        ("s".into(), "me".into())
    }

    fn episode(season: i32, number: i32) -> Entry {
        let item = Item {
            id: format!("{season}-{number}"),
            kind: ItemKind::Episode,
            series_id: Some("show".into()),
            season_id: Some(format!("season {season}")),
            parent_index_number: Some(season),
            index_number: Some(number),
            ..Default::default()
        };
        Entry { id: item.id.clone(), item, state: State::Done, server_id: "s".into(), user_id: "me".into(), ..Default::default() }
    }

    fn list(entries: impl IntoIterator<Item = Entry>) -> (Downloads, store::Store) {
        let list = Downloads::default();
        list.with_entries(|es| es.extend(entries));
        (list, store::Store::open_in_memory().unwrap())
    }

    fn watched(list: &Downloads) -> Vec<String> {
        list.with_entries(|es| es.iter().filter(|e| e.played).map(|e| e.id.clone()).collect()).unwrap()
    }

    #[test]
    fn a_mark_reaches_the_downloads_it_is_about() {
        let all = [episode(0, 1), episode(1, 1), episode(1, 2), episode(2, 1), episode(2, 2)];
        let season = |id: &str| Scope::Season { id: id.into(), name: String::new(), special: false };
        for (scope, marked) in [
            (Scope::Show, &["0-1", "1-1", "1-2", "2-1", "2-2"][..]),
            (Scope::All, &["1-1", "1-2", "2-1", "2-2"]),
            (season("season 1"), &["1-1", "1-2"]),
            (Scope::UpTo("2-1".into()), &["1-1", "1-2", "2-1"]),
            (Scope::UpTo("0-1".into()), &["0-1"]),
            (Scope::Picked(vec!["0-1".into(), "2-1".into()]), &["0-1", "2-1"]),
            // Not downloaded: its place among them isn't known.
            (Scope::UpTo("1-9".into()), &[]),
        ] {
            let (list, store) = list(all.clone());
            let target = Target::Episodes { series: "show".into(), scope: scope.clone() };
            drop(list.keep_mark(&store, &me(), target, true, 5).unwrap());
            assert_eq!(watched(&list), marked, "{scope:?}");
            assert!(list.is_held("show", &me()), "no clean-up until the server has it");
        }
    }

    #[test]
    fn each_account_has_its_own_marks() {
        let theirs = Entry { user_id: "them".into(), ..episode(1, 1) };
        let (list, store) = list([theirs, episode(1, 2)]);
        let kept = list.keep_mark(&store, &me(), Target::One("show".into()), true, 5).unwrap();
        assert_eq!(watched(&list), ["1-2"]);
        let them: Account = ("s".into(), "them".into());
        assert!(list.has_unsent(&me()) && !list.has_unsent(&them) && list.kept_marks(&them).is_empty());
        assert!(list.is_held("show", &me()) && !list.is_held("show", &them), "theirs go on");
        let still = |id: &str| list.with_entry(id, |e| e.clone()).map(|e| list.keeps_still(&e));
        assert_eq!((still("1-1"), still("1-2")), (Some(false), Some(true)));
        let on_their_page = list.with_unsent(episode(1, 1).item, &them);
        assert!(!on_their_page.played());
        drop(kept);
    }

    #[test]
    fn undo_takes_back_only_its_own_mark() {
        let (list, store) = list([episode(1, 1), episode(1, 2)]);
        let keep = |id: &str, played| list.keep_mark(&store, &me(), Target::One(id.into()), played, 5).unwrap();
        let show = keep("show", true);
        let one = keep("1-1", false);
        assert_eq!(watched(&list), ["1-2"]);
        let again = keep("1-1", true);
        assert_eq!(list.kept_marks(&me()).len(), 2, "the last of the same title counts");
        assert!(!list.take_back_mark(&store, &one), "too late");
        assert!(list.take_back_mark(&store, &show));
        assert_eq!(watched(&list), ["1-1"], "marked since");
        assert!(list.take_back_mark(&store, &again) && !list.take_back_mark(&store, &again));
        assert!(watched(&list).is_empty());
        assert_eq!(list.kept_marks(&me()).iter().map(|m| m.played).collect::<Vec<_>>(), [false], "the one before it waits again");
        assert!(list.take_back_mark(&store, &one));
        assert!(!list.has_unsent(&me()) && !list.is_held("show", &me()));
        // Also after a restart.
        list.read_marks(&store);
        assert!(!list.has_unsent(&me()));
    }

    #[test]
    fn undo_leaves_what_was_watched_since() {
        let (list, store) = list([episode(1, 1)]);
        let kept = list.keep_mark(&store, &me(), Target::One("1-1".into()), true, 5).unwrap();
        list.note_progress("1-1", 70, false, true, "2026-12-28T10:00:00Z".into());
        assert!(list.take_back_mark(&store, &kept));
        assert_eq!(list.with_entry("1-1", |e| (e.position_ticks, e.pending_sync)), Some((70, true)));
    }
}
