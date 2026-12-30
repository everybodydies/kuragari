//! "Delete when completed". With Simkl or AniList connected, a show or season
//! that is Completed and rated there loses its downloads. With neither, the
//! app asks once Jellyfin says it is watched, and deletes nothing unasked
//! ([`kuragari_core::downloads::finished`] has the rules).

use std::collections::HashSet;

use jellyfin::{Client, Item, ItemKind};
use kuragari_core::downloads::{
    Account, Ask, Noted, Waiting, finished_text, finished_title, forget_notes, group_key, note_answer, note_season, note_shows,
    season_of, watched_shows,
};
use kuragari_core::tracking;

use super::Deleted;
use super::run::Desk;
use crate::Kuragari;

const WAITING_KEY: &str = "downloads_finished_waiting";
/// Whether the last look was asking, so that switching it on just before the
/// app closed still catches up.
const ASKING_KEY: &str = "downloads_finished_asking";

/// What waits to be asked about.
#[derive(Default)]
pub(super) struct Finishing {
    waiting: Vec<Waiting>,
    asking: bool,
    ask: Option<Ask>,
    /// Counts the answers: a look that began before one changes nothing.
    answers: u64,
}

impl Finishing {
    pub(super) fn read(store: &store::Store) -> Self {
        let waiting = store.get(WAITING_KEY).unwrap_or_else(|e| {
            log::warn!("couldn't read the finished shows to ask about: {e}");
            None
        });
        let asking = matches!(store.get(ASKING_KEY), Ok(Some(true)));
        Finishing { waiting: waiting.unwrap_or_default(), asking, ..Finishing::default() }
    }
}

/// Whether to delete the downloads of a show or season that is done.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FinishedQuestion {
    /// The series id.
    pub key: String,
    /// "Finished with season 2 of Meridian?"
    pub title: String,
    pub text: String,
    /// How many downloads a yes deletes.
    pub count: u32,
}

impl From<&Ask> for FinishedQuestion {
    fn from(ask: &Ask) -> Self {
        FinishedQuestion { key: ask.key.clone(), title: finished_title(ask), text: finished_text(ask), count: ask.ids.len() as u32 }
    }
}

#[uniffi::export]
impl Kuragari {
    /// What to ask now, if anything.
    pub fn finished_question(&self) -> Option<FinishedQuestion> {
        let desk = self.inner.downloads.get()?;
        if !desk.shelf.settings().delete_when_rated || tracking::any_connected() == Some(true) {
            return None;
        }
        let account = desk.account();
        desk.shelf.finishing(|f| f.ask.as_ref().filter(|a| Some(&a.account) == account.as_ref()).map(Into::into))
    }

    /// The answer to `question`, which isn't asked again until something of it
    /// is watched again. `None`: nothing was deleted, as it wasn't to be or
    /// the question has changed since.
    pub fn answer_finished(&self, question: FinishedQuestion, delete: bool) -> Option<Deleted> {
        let desk = self.inner.downloads.get()?;
        let ask = desk.shelf.finishing(|f| {
            let ask = f.ask.take_if(|a| FinishedQuestion::from(&*a) == question)?;
            f.answers += 1;
            Some(ask)
        })?;
        desk.change_waiting(|list| note_answer(list, &ask));
        let deleted = if delete {
            let whole = ask.seasons.is_empty() && desk.auto_downloads(&ask.key, &ask.account);
            let stopped = if whole { desk.stop_own_auto(&HashSet::from([ask.key])) } else { Vec::new() };
            desk.trash(&ask.ids, stopped)
        } else {
            None
        };
        // The next one, if there is one.
        desk.shelf.ask_shows();
        desk.shelf.listener.changed();
        deleted
    }

    /// What to ask before "Delete when completed" is switched on, if it may
    /// delete something at once.
    pub fn rated_question(&self) -> Option<String> {
        let desk = self.inner.downloads.get()?;
        let account = desk.account()?;
        let watched = desk.shelf.list.with_entries(|es| !watched_shows(es, &account).is_empty()).unwrap_or(false);
        (watched && tracking::any_connected() == Some(true)).then(|| {
            "Series and seasons you've already completed and rated lose their downloads now. This can't be undone.".into()
        })
    }
}

impl Desk {
    /// Changes the shows that wait, and saves them.
    fn change_waiting(&self, change: impl FnOnce(&mut Vec<Waiting>)) {
        self.shelf.finishing(|f| {
            let before = f.waiting.clone();
            change(&mut f.waiting);
            // Saved under the lock, so writes land in order.
            if f.waiting != before {
                self.shelf.keep(WAITING_KEY, &f.waiting);
            }
        });
    }

    /// An episode was watched to the end, here or on another device. `again`:
    /// it had been watched before.
    pub(super) fn note_finished(&self, item: &Item, again: bool) {
        // With a service connected, a rating there decides instead. Not known
        // yet: the next look sorts it out.
        if item.kind != ItemKind::Episode
            || item.series_id.is_none()
            || !self.shelf.settings().delete_when_rated
            || tracking::any_connected() == Some(true)
        {
            return;
        }
        let Some(account) = self.account() else { return };
        let noted = Noted { season: season_of(item), episode: item.id.clone(), again };
        let title = item.series_name.clone().unwrap_or_default();
        self.change_waiting(|list| note_season(list, account, group_key(item), title, noted));
    }

    /// A rewatch started. The question goes at once, but the shows that wait
    /// are kept: an Undo brings it back.
    pub(super) fn watching_again(&self) {
        self.shelf.list.forget_finished_now();
        self.shelf.finishing(|f| f.ask = None);
    }

    /// Some of what the question is about has gone: looks again.
    pub(super) fn recheck_finished(&self) {
        let Some(ids) = self.shelf.finishing(|f| f.ask.as_ref().map(|a| a.ids.clone())) else { return };
        let there = |id: &String| self.shelf.list.with_entries(|es| es.iter().any(|e| e.id == *id && !e.removed)).unwrap_or(true);
        if !ids.iter().all(there) {
            self.shelf.finishing(|f| f.ask.take_if(|a| a.ids == ids));
            self.shelf.ask_shows();
        }
    }

    /// Looks at the shows that wait, and asks about the first one that is
    /// finished. The others follow once it is answered. `connected`: whether a
    /// service is, if that is known yet.
    pub(crate) async fn ask_finished(&self, client: &Client, account: &Account, connected: Option<bool>) {
        let Some(connected) = connected else { return };
        let on = self.shelf.settings().delete_when_rated && !connected;
        let (was, answers) = self.shelf.finishing(|f| (std::mem::replace(&mut f.asking, on), f.answers));
        if was != on {
            self.shelf.keep(ASKING_KEY, &on);
        }
        if !on {
            self.change_waiting(Vec::clear);
            self.put_question(None, answers);
            return;
        }
        if !was {
            let shows = self.shelf.list.with_entries(|es| watched_shows(es, account)).unwrap_or_default();
            self.change_waiting(|list| note_shows(list, account, shows));
        }
        // The one on screen comes first, so it never turns into another under
        // the finger.
        let (open, mut waiting) = self.shelf.finishing(|f| {
            let ours: Vec<Waiting> = f.waiting.iter().filter(|w| w.account == *account).cloned().collect();
            (f.ask.as_ref().filter(|a| a.account == *account).map(|a| a.key.clone()), ours)
        });
        let list = &self.shelf.list;
        // Just marked, which can be taken back: the end of that asks again.
        if open.as_ref().is_some_and(|key| list.is_held(key, account)) {
            return;
        }
        waiting.retain(|w| !list.is_held(&w.key, account));
        waiting.sort_by_key(|w| Some(&w.key) != open.as_ref());
        for w in waiting {
            let is_open = open.as_ref() == Some(&w.key);
            // What was asked is settled. It goes first, and the next one comes
            // with a look of its own.
            if open.is_some() && !is_open {
                self.put_question(None, answers);
                self.shelf.ask_shows();
                return;
            }
            let syncs = self.auto_downloads(&w.key, account);
            match list.look_finished(client, &w, None, syncs).await {
                Ok((ask, settled)) => {
                    if !settled.is_empty() {
                        self.change_waiting(|list| forget_notes(list, &w.account, &w.key, &settled));
                    }
                    if ask.is_some() {
                        self.put_question(ask, answers);
                        return;
                    }
                }
                Err(e) => {
                    log::debug!("finished check of {}: {e}", w.key);
                    if is_open {
                        return;
                    }
                }
            }
        }
        self.put_question(None, answers);
    }

    /// Unless one was answered since `answers` was read.
    fn put_question(&self, ask: Option<Ask>, answers: u64) {
        let changed = self.shelf.finishing(|f| {
            let new = f.answers == answers && f.ask != ask;
            if new {
                f.ask = ask;
            }
            new
        });
        if changed {
            self.shelf.listener.changed();
        }
    }
}
