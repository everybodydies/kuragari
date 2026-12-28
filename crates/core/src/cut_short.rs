//! A title that was past its "count as watched" mark when the app went away
//! without closing the player: swiped away, ended by iOS or crashed. It counts
//! as watched at the next start, as if the player had been closed there.

use jellyfin::{Item, MediaSource};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::downloads::{Account, Downloads, now_unix};
use crate::errors::log_failure;
use crate::tracking;

const KEY: &str = "playing.cut_short";
/// How often the time it was last seen to play is saved again (seconds).
const SAVE_EVERY: i64 = 60;

/// What plays, past its mark.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CutShort {
    pub item: Item,
    source: MediaSource,
    account: Account,
    /// When it was last seen to play there (unix seconds).
    pub at: i64,
    /// Noted as watched: only Simkl and AniList haven't heard.
    #[serde(default)]
    counted: bool,
}

impl CutShort {
    pub fn now(item: &Item, source: &MediaSource, account: Account) -> Self {
        CutShort { item: item.clone(), source: source.clone(), account, at: now_unix(), counted: false }
    }

    /// Not once another has taken its place.
    fn is_saved(&self, store: &Store) -> bool {
        matches!(store.get::<CutShort>(KEY), Ok(Some(now)) if now.item.id == self.item.id && now.at == self.at)
    }
}

/// Follows what plays: saves it once it is `past` its mark, and forgets it
/// when playback goes back to before that. `saved`: when it was saved, which
/// the player keeps.
pub fn follow(store: &Store, saved: &mut Option<i64>, past: bool, playing: impl FnOnce() -> Option<CutShort>) {
    if !past {
        return closed(store, saved);
    }
    // The server hears of it all along: with an old time, its own would look
    // like another device's.
    if saved.is_some_and(|at| (0..SAVE_EVERY).contains(&(now_unix() - at))) {
        return;
    }
    if let Some(playing) = playing() {
        log_failure("saving what is about to be watched", store.set(KEY, &playing));
        *saved = Some(now_unix());
    }
}

/// The player was closed, which has noted where.
pub fn closed(store: &Store, saved: &mut Option<i64>) {
    if saved.take().is_some() {
        log_failure("forgetting what was about to be watched", store.delete(KEY));
    }
}

/// The title the app left like that the last time it ran.
#[derive(Debug, Default)]
pub struct Left {
    title: Option<CutShort>,
}

impl Left {
    /// Reads it when the app starts, before anything plays.
    pub fn read(store: &Store) -> Self {
        let title = store.get(KEY).unwrap_or_else(|e| {
            log::warn!("couldn't read what was about to be watched: {e}");
            None
        });
        Left { title }
    }

    /// Notes it as watched in `list` once its `account` is signed in: then it
    /// is returned, for what the app does with it.
    pub fn count(&mut self, store: &Store, list: &Downloads, account: &Account) -> Option<&CutShort> {
        let left = self.title.as_mut().filter(|l| !l.counted && l.account == *account)?;
        left.counted = true;
        // Only once, or a later start would undo what was done with it since.
        if left.is_saved(store) {
            log_failure("saving what counts as watched", store.set(KEY, &*left));
        }
        let at = crate::dates::text(left.at).unwrap_or_else(jellyfin::syncplay::time_now);
        list.keep_streamed(&left.item, &left.source, 0, true, at, account);
        list.stop_reported(&left.item.id, Some(account), 0, true, false);
        log::info!("{} was closed near its end: it counts as watched", left.item.id);
        Some(left)
    }

    /// Hands it over for Simkl and AniList, once it is known who is signed in
    /// there. Only then it is forgotten.
    pub fn tell(&mut self, store: &Store, account: &Account) -> Option<CutShort> {
        tracking::any_connected()?;
        self.told(store, account)
    }

    fn told(&mut self, store: &Store, account: &Account) -> Option<CutShort> {
        let left = self.title.take_if(|l| l.counted && l.account == *account)?;
        if left.is_saved(store) {
            log_failure("forgetting what was about to be watched", store.delete(KEY));
        }
        Some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Account {
        ("s1".into(), "u1".into())
    }

    fn film() -> Option<CutShort> {
        let source = MediaSource { id: "film".into(), ..Default::default() };
        Some(CutShort { at: 1_700_000_000, ..CutShort::now(&Item { id: "film".into(), ..Default::default() }, &source, me()) })
    }

    #[test]
    fn a_title_left_past_its_mark_counts_at_the_next_start() {
        let store = Store::open_in_memory().unwrap();
        let mut saved = None;
        follow(&store, &mut saved, false, || panic!("not yet"));
        follow(&store, &mut saved, true, film);
        follow(&store, &mut saved, true, || panic!("once is enough"));

        let list = Downloads::default();
        let mut left = Left::read(&store);
        assert!(left.count(&store, &list, &("s1".into(), "u2".into())).is_none(), "somebody else");
        assert!(left.count(&store, &list, &me()).is_some() && left.count(&store, &list, &me()).is_none());
        let kept = list.with_entry("film", |e| (e.played, e.position_ticks, e.pending_sync, e.last_played.clone()));
        assert_eq!(kept, Some((true, 0, true, crate::dates::text(1_700_000_000))));
        assert!(list.has_unsent(&me()));
        // Closed again before the services were known.
        let mut left = Left::read(&store);
        assert!(left.count(&store, &list, &me()).is_none(), "once is enough");
        assert!(left.told(&store, &("s1".into(), "u2".into())).is_none(), "somebody else's services");
        assert!(left.told(&store, &me()).is_some());
        assert!(Left::read(&store).title.is_none());
    }

    #[test]
    fn the_time_it_was_left_at_is_kept_up_to_date() {
        let store = Store::open_in_memory().unwrap();
        let mut saved = Some(now_unix() - SAVE_EVERY);
        follow(&store, &mut saved, true, film);
        assert!(Left::read(&store).title.is_some());
        follow(&store, &mut saved, true, || panic!("not that soon"));
    }

    #[test]
    fn going_back_or_closing_the_player_forgets_it() {
        let store = Store::open_in_memory().unwrap();
        let mut saved = None;
        follow(&store, &mut saved, true, film);
        follow(&store, &mut saved, false, || panic!("nothing to save"));
        assert!(saved.is_none() && Left::read(&store).title.is_none());
        follow(&store, &mut saved, true, film);
        closed(&store, &mut saved);
        assert!(saved.is_none() && Left::read(&store).title.is_none());
    }
}
