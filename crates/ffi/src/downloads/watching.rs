//! Auto-download for the Watching lists on AniList, MyAnimeList and Simkl: every show on
//! them that is in the library keeps its next few episodes downloaded, up to a
//! total for all of them ([`kuragari_core::downloads::watching`] has the rules).

use std::collections::{HashMap, HashSet};

use jellyfin::{Client, Item};
use kuragari_core::downloads::{
    Account, Answers, Asks, Found, Lists, Looked, NoLists, Which, counts, read_lists, rules_for, total_text,
};
use kuragari_core::rewatch;

use super::run::Desk;
use super::shows::Round;
use crate::{Kuragari, TrackingService};

#[uniffi::export]
impl Kuragari {
    /// How auto-download of a service's Watching list stands, for under its
    /// switch.
    pub fn watching_status(&self, service: TrackingService) -> String {
        let Some(desk) = self.inner.downloads.get() else { return String::new() };
        desk.shelf.found(|f| f.status(service.into()))
    }

    /// How much of the lists' total is taken.
    pub fn watching_total_status(&self) -> String {
        let Some(desk) = self.inner.downloads.get() else { return String::new() };
        let (list, account) = (&desk.shelf.list, desk.account());
        let rules = rules_for(&list.rules(), account.as_ref());
        let ours = |e: &&kuragari_core::downloads::Entry| super::belongs(e, account.as_ref()) && counts(e, &rules);
        let used = list.with_entries(|es| es.iter().filter(ours).count()).unwrap_or(0);
        total_text(used, desk.shelf.settings().watching_total)
    }
}

impl Desk {
    /// The lists that are switched on.
    pub(super) fn which(&self) -> Which {
        let settings = self.shelf.settings();
        Which { anilist: settings.auto_watching, mal: settings.auto_watching_mal, simkl: settings.auto_watching_simkl }
    }

    /// The library shows on the Watching lists while they auto-download, as of
    /// the last check.
    pub(super) fn listed(&self) -> HashSet<String> {
        let which = self.which();
        self.shelf.found(|f| f.shows(which))
    }

    /// Notes how the check went, and lets the screens know.
    fn set_found(&self, change: impl FnOnce(&mut Found)) {
        let (before, now) = self.shelf.found(|f| {
            let before = f.clone();
            change(f);
            (before, f.clone())
        });
        now.save(&before, &self.shelf.store);
        if before != now {
            self.follow_settings();
            self.shelf.listener.changed();
        }
    }

    /// Checks the Watching lists and queues what is missing.
    pub(super) async fn keep_listed(&self, client: &Client, account: &Account, round: &mut Round) {
        let next_season = self.shelf.settings().watching_next_season;
        let before = self.shelf.found(|f| f.seasons.clone());
        match read_lists(&self.inner, client, account, self.which(), next_season, &before).await {
            Ok(lists) => {
                let asker = lists.asker.clone();
                self.follow(client, account, lists, |asks| asker.ask(asks), round).await;
            }
            Err(NoLists::Away) => round.away = true,
            Err(NoLists::NotYet) => {}
        }
    }

    /// The same with the `lists` at hand. `ask`: see [`Lists::asker`].
    pub(crate) async fn follow<F: Future<Output = Answers>>(
        &self,
        client: &Client,
        account: &Account,
        lists: Lists,
        ask: impl FnOnce(Asks) -> F,
        round: &mut Round,
    ) {
        self.set_found(|f| lists.note(f));
        if lists.silent() {
            return;
        }
        let Some(mapper) = &lists.mapper else {
            // Off, or signed out: what is on the iPhone stays.
            self.apply_listed(&Looked::default(), account, round);
            return;
        };
        let (shows, keep) = self.shelf.found(|f| lists.shows(f));
        let settings = self.shelf.settings();
        let (n, next_season) = (settings.watching_per_show.max(1) as usize, settings.watching_next_season);
        let again = |key: &str, episodes: &[Item], played: &HashSet<String>| {
            rewatch::going_on(&*self.inner, &account.1, key, episodes, played, n)
        };
        let mut looked = self.shelf.list.look_watching(client, account, &shows, mapper, n, next_season, self.watched_at(), again).await;
        looked.keep.extend(keep);
        if !looked.away {
            let answers = ask(looked.asks()).await;
            self.shelf.list.go_on(&mut looked, &answers);
        }
        for episode in &looked.elsewhere {
            self.note_finished(episode, false);
        }
        round.changed |= looked.changed;
        round.away |= looked.away;
        // Somebody else may be signed in by now.
        if !looked.away && self.account().as_ref() == Some(account) {
            self.set_found(|f| lists.finish(&looked, next_season, f));
            self.apply_listed(&looked, account, round);
        }
    }

    fn apply_listed(&self, looked: &Looked, account: &Account, round: &mut Round) {
        let total = || self.which().any().then_some(self.shelf.settings().watching_total as usize);
        let Some(done) = self.shelf.list.apply_watching(looked, account, total) else { return };
        self.discard(done.gone);
        round.added.extend(done.added);
        round.changed |= done.marked;
    }

    /// The names of the shows with downloads.
    pub(super) fn titles(&self) -> HashMap<String, String> {
        let name = |e: &kuragari_core::downloads::Entry| {
            Some((kuragari_core::downloads::group_key(&e.item), e.item.series_name.clone()?))
        };
        self.shelf.list.with_entries(|es| es.iter().filter_map(name).collect()).unwrap_or_default()
    }
}
