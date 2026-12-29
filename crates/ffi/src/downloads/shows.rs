//! What a show is set to: keeping its next episodes downloaded, deleting
//! them once watched, and its own quality. The rules are the desktop app's
//! ([`kuragari_core::downloads`]).

use std::collections::HashSet;
use std::time::Duration;

use jellyfin::Client;
use kuragari_core::downloads::{
    Account, Cleanup, Entry, Host as _, ShowRule, auto_download_text, cleanup_for, cleanup_text, drop_removed, drop_unwanted,
    follow_settings, group_key, leave_out_rules, menu_value, new_episodes_text, now_unix, plural, resume_rules, season_of, seen_show, server_is_away, short_of_space_text, stop_rules,
    watched_shows, why_not_checked,
};
use kuragari_core::{rewatch, tracking, versions};
use serde::{Deserialize, Serialize};

use super::run::Desk;
use crate::{Error, Kuragari, MessageGroup, Result};

/// iOS gives the app about 30 seconds in the background, and ends it if it
/// takes longer. How long the server gets to answer at all, and then to say
/// what is new. Starting the app needs some of it too.
const CHECK_WAIT: Duration = Duration::from_secs(5);
const LOOK_WAIT: Duration = Duration::from_secs(15);

/// What happens to a download once it is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AfterWatching {
    #[default]
    Keep,
    RightAway,
    /// Deleted this many days after watching.
    AfterDays { days: u32 },
    /// The same in hours, for what isn't whole days.
    AfterHours { hours: u32 },
    /// The last few watched of each show stay, and of all films together.
    KeepLast { count: u32 },
}

impl From<AfterWatching> for Cleanup {
    fn from(a: AfterWatching) -> Self {
        match a {
            AfterWatching::Keep => Cleanup::Keep,
            AfterWatching::RightAway => Cleanup::RightAway,
            AfterWatching::AfterDays { days } => Cleanup::AfterDays(days.max(1)),
            AfterWatching::AfterHours { hours } => Cleanup::after_hours(hours),
            AfterWatching::KeepLast { count } => Cleanup::KeepLast(count.max(1)),
        }
    }
}

impl From<Cleanup> for AfterWatching {
    fn from(c: Cleanup) -> Self {
        match c {
            Cleanup::Keep => AfterWatching::Keep,
            Cleanup::RightAway => AfterWatching::RightAway,
            Cleanup::AfterDays(days) => AfterWatching::AfterDays { days },
            Cleanup::AfterHours(hours) => AfterWatching::AfterHours { hours },
            Cleanup::KeepLast(count) => AfterWatching::KeepLast { count },
        }
    }
}

/// What a show is set to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShowDownloads {
    /// The series id.
    pub key: String,
    pub title: String,
    /// Keep this many unwatched episodes downloaded, 0 for off. `None`: as
    /// in Settings, with the Watching list or by the number there.
    pub next: Option<u32>,
    /// It is on a Watching list, which auto-downloads.
    pub on_list: bool,
    /// `None`: as in Settings.
    pub after_watching: Option<AfterWatching>,
    /// Mbit/s to convert to, 0 for the original file. `None`: as in Settings.
    pub quality: Option<u32>,
    /// Why the last check for episodes failed, or "".
    pub problem: String,
}

impl ShowDownloads {
    /// `rule`: with `sync` as it is for who is signed in.
    fn new(key: String, rule: ShowRule, on_list: bool) -> Self {
        ShowDownloads {
            key,
            next: u32::try_from(menu_value(Some(&rule), on_list)).ok(),
            on_list,
            title: rule.title,
            after_watching: rule.cleanup.map(Into::into),
            quality: rule.quality,
            problem: rule.error.unwrap_or_default(),
        }
    }
}

#[uniffi::export]
impl Kuragari {
    pub fn show_downloads(&self, key: String) -> ShowDownloads {
        let Some(desk) = self.inner.downloads.get() else { return ShowDownloads::new(key, ShowRule::default(), false) };
        let rule = desk.shelf.list.rules().remove(&key).unwrap_or_default().seen_by(desk.account().as_ref());
        let on_list = desk.listed().contains(&key);
        ShowDownloads::new(key, rule, on_list)
    }

    /// The shows with a number of their own, and those left out of the
    /// Watching list's, by name.
    pub fn auto_downloads(&self) -> Vec<ShowDownloads> {
        let Some(desk) = self.inner.downloads.get() else { return Vec::new() };
        let account = desk.account();
        let listed = desk.listed();
        let mut shows: Vec<ShowDownloads> = desk
            .shelf
            .list
            .rules()
            .into_iter()
            .filter(|(key, r)| syncs(r, account.as_ref()) || r.left_out && listed.contains(key))
            .map(|(key, rule)| {
                let on_list = listed.contains(&key);
                ShowDownloads::new(key, rule.seen_by(account.as_ref()), on_list)
            })
            .collect();
        shows.sort_by_cached_key(|s| (s.title.to_lowercase(), s.key.clone()));
        shows
    }

    /// Keeps the next `next` unwatched episodes of a show downloaded; 0 turns
    /// that off. `None`: as in Settings, so with the Watching list if that has
    /// the show, or else the number there. What to say about it, or "".
    pub fn set_auto_download(&self, key: String, title: String, next: Option<u32>) -> Result<String> {
        let desk = self.desk()?;
        let list = &desk.shelf.list;
        let on_list = desk.listed().contains(&key);
        let as_listed = next.is_none() && on_list;
        let as_in_settings = next.is_none();
        let next = if as_in_settings && !on_list { desk.shelf.settings().watching_per_show.max(1) } else { next.unwrap_or(0) };
        list.change_rule(&key, &title, |r| {
            r.sync = next;
            r.as_in_settings = as_in_settings;
            r.synced_by = (next > 0 || as_in_settings).then(|| desk.account()).flatten();
            r.left_out = !as_in_settings && next == 0 && (on_list || r.left_out);
            r.error = None;
        });
        let mut said = String::new();
        if next > 0 {
            let global = desk.shelf.settings().after_watching.into();
            let own = list.rules().remove(&key).and_then(|r| r.cleanup);
            said = auto_download_text(next, &title, own.unwrap_or(global));
        } else {
            if as_listed {
                said = format!("{title} auto-downloads with your Watching list, as in Settings");
            }
            // Also then: the next check queues those the total has room for.
            let gone = list.with_entries(|es| drop_unwanted(es, &key, &HashSet::new())).unwrap_or_default();
            desk.discard(gone);
        }
        desk.rules_changed()?;
        Ok(said)
    }

    /// The quality of a show's new downloads, `None` for the one in Settings.
    pub fn set_show_quality(&self, key: String, title: String, quality: Option<u32>) -> Result<()> {
        let desk = self.desk()?;
        desk.shelf.list.change_rule(&key, &title, |r| r.quality = quality);
        desk.rules_changed()
    }

    /// `None`: as in Settings. Ask first ([`cleanup_question`](Self::cleanup_question)).
    pub fn set_show_after_watching(&self, key: String, title: String, after: Option<AfterWatching>) -> Result<()> {
        let desk = self.desk()?;
        desk.shelf.list.change_rule(&key, &title, |r| r.cleanup = after.map(Into::into));
        desk.rules_changed()
    }

    /// What to ask before `after` is set for `show`, or in Settings: how much
    /// it would delete at once. `None`: nothing.
    pub fn cleanup_question(&self, show: Option<String>, after: Option<AfterWatching>) -> Option<String> {
        let desk = self.inner.downloads.get()?;
        let list = &desk.shelf.list;
        let (old_global, old_rules) = (desk.shelf.settings().after_watching, list.rules());
        let (mut global, mut rules) = (old_global, old_rules.clone());
        match show.clone() {
            Some(key) => rules.entry(key).or_default().cleanup = after.map(Into::into),
            None => global = after.unwrap_or_default(),
        }
        let (n, bytes) = list.would_clean_up(now_unix(), show.as_deref(), |e| cleanup_for(e, &rules, global.into()));
        // Those of shows that go whole once they have ended ("Keep the last
        // few"). Only the server knows whether they have.
        let newly = |e: &Entry| {
            matches!(cleanup_for(e, &rules, global.into()), Cleanup::KeepLast(_))
                && !matches!(cleanup_for(e, &old_rules, old_global.into()), Cleanup::KeepLast(_))
        };
        let account = desk.account().unwrap_or_default();
        let whole = list
            .with_entries(|es| {
                let seen: HashSet<String> =
                    watched_shows(es, &account).into_iter().filter(|(_, _, all, _)| *all).map(|(key, ..)| key).collect();
                es.iter().filter(|e| !e.removed && seen.contains(&group_key(&e.item)) && newly(e)).count()
            })
            .unwrap_or_default();
        let mut parts = Vec::new();
        if n > 0 {
            parts.push(cleanup_text(n, bytes));
        }
        if whole > 0 {
            parts.push("A show that has ended and that you've watched in full loses all its downloads.".into());
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// Whether something watched here is still to be sent to the server, which
    /// [`check_downloads`](Self::check_downloads) does.
    pub fn progress_waits(&self) -> bool {
        let Some(desk) = self.inner.downloads.get() else { return false };
        desk.account().is_some_and(|account| desk.shelf.list.has_unsent(&account))
    }

    /// iOS gives the app a moment in the background: sends what was watched
    /// offline, looks for new episodes and hands them to iOS. Returns once that is done.
    pub async fn check_downloads(&self) {
        let Some(desk) = self.inner.downloads.get().cloned() else { return };
        // Whether the server is there was found out before the app slept, and
        // nothing starts without it.
        desk.shelf.server_wake.notify_one();
        let shelf = desk.shelf.clone();
        let there = self
            .run(async move {
                // Started for this, the services' sign-ins are still being read.
                let (there, ()) = tokio::join!(tokio::time::timeout(CHECK_WAIT, shelf.server_answers()), tracking::restored(CHECK_WAIT));
                Ok(there.is_ok())
            })
            .await;
        if there.unwrap_or(false) {
            desk.shelf.ask_shows();
            self.hand_over(LOOK_WAIT).await;
        }
    }
}

impl Desk {
    fn rules_changed(&self) -> Result<()> {
        let saved = self.shelf.save_rules();
        self.shelf.ask_shows();
        self.changed();
        self.pump();
        saved.map_err(|why| Error::failed(format!("That works only until Kuragari closes, as it couldn't be saved: {why}.")))
    }

    /// Brings the shows set to "as in Settings" in line with the number there
    /// and with what the Watching lists have.
    pub(super) fn follow_settings(&self) {
        let (next, listed) = (self.shelf.settings().watching_per_show, self.listed());
        if self.shelf.list.with_rules(|r| follow_settings(r, next, &listed)) == Some(true) {
            self.save_rules();
        }
    }

    pub(super) fn save_rules(&self) {
        if let Err(why) = self.shelf.save_rules() {
            log::warn!("couldn't save show download settings: {why}");
        }
    }

    /// Whether a show auto-downloads by a number of its own.
    pub(super) fn auto_downloads(&self, key: &str, account: &Account) -> bool {
        self.shelf.list.rules().get(key).is_some_and(|r| syncs(r, Some(account)))
    }

    /// Turns auto-download off for these shows, also that of the Watching
    /// list. Their rules as they were.
    pub(super) fn stop_auto(&self, shows: &HashSet<String>) -> Vec<(String, ShowRule)> {
        self.stop_shows(shows, self.listed())
    }

    /// Turns off only the numbers these shows have of their own: with all of
    /// them watched, the Watching list has nothing to download until there is
    /// something new.
    pub(super) fn stop_own_auto(&self, shows: &HashSet<String>) -> Vec<(String, ShowRule)> {
        self.stop_shows(shows, HashSet::new())
    }

    fn stop_shows(&self, shows: &HashSet<String>, listed: HashSet<String>) -> Vec<(String, ShowRule)> {
        let titles = self.titles();
        let on_list: Vec<&String> = shows.iter().filter(|s| listed.contains(*s)).collect();
        let stopped = self
            .shelf
            .list
            .with_rules(|rules| {
                let mut stopped = stop_rules(rules, shows);
                // One that also had its own number is in there already.
                let left = leave_out_rules(rules, &on_list, &titles);
                stopped.extend(left.into_iter().filter(|(key, _)| !stopped.iter().any(|(k, _)| k == key)).collect::<Vec<_>>());
                stopped
            })
            .unwrap_or_default();
        if !stopped.is_empty() {
            self.save_rules();
        }
        stopped
    }

    pub(super) fn resume_auto(&self, stopped: Vec<(String, ShowRule)>) {
        if stopped.is_empty() {
            return;
        }
        self.shelf.list.with_rules(|r| resume_rules(r, stopped));
        // The number in Settings may be another one by now.
        self.follow_settings();
        self.save_rules();
        self.shelf.ask_shows();
    }

    /// Deletes the files of downloads taken off the list or marked removed.
    pub(super) fn discard(&self, gone: Vec<Entry>) {
        if gone.is_empty() {
            return;
        }
        let going = self.shelf.list.discard(gone);
        self.shelf.list.with_entries(drop_removed);
        self.delete(going);
        self.changed();
    }

    /// Queues the next episodes of the shows that auto-download, those of the
    /// Watching list last, which share what room there is. Whether the server answered.
    pub(super) async fn keep_up(&self, client: &Client, account: &Account) -> bool {
        let list = &self.shelf.list;
        let shows: Vec<(String, ShowRule)> = list.rules().into_iter().filter(|(_, r)| syncs(r, Some(account))).collect();
        let (mut round, mut checks) = (Round::default(), Vec::new());
        let mut away = 0;
        for (key, rule) in shows {
            let episodes = match versions::episodes(client, &key, None).await {
                Ok(episodes) => episodes,
                Err(e) if server_is_away(&e) => {
                    log::debug!("auto-download: {e}");
                    // One show can be too much for it; two are the server.
                    away += 1;
                    if away > 1 {
                        break;
                    }
                    continue;
                }
                Err(e) => {
                    log::warn!("couldn't check show {key} for episodes: {e}");
                    checks.push((key, Some(why_not_checked(&e))));
                    continue;
                }
            };
            checks.push((key.clone(), None));
            // Just marked: the end of that asks again. And somebody else may
            // be signed in by now.
            if list.is_held(&key, account) || self.account().as_ref() != Some(account) {
                continue;
            }
            let watched = list.note_watched(account, &key, &episodes, self.watched_at());
            round.changed |= watched.changed;
            for episode in &watched.elsewhere {
                self.note_finished(episode, false);
            }
            // Set to another number while the server answered: the next round
            // has that one.
            if list.rules().get(&key).is_none_or(|r| r.sync != rule.sync) {
                continue;
            }
            let targets = rewatch::targets(&*self.inner, &account.1, &key, &episodes, &watched.played, rule.sync as usize);
            // Turned off while the server answered.
            let Some((gone, new)) = list.sync_show(&key, &targets, account, now_unix()) else { continue };
            self.discard(gone);
            if !new.is_empty() {
                round.added.push((rule.title, new));
            }
        }
        if away <= 1 {
            self.keep_listed(client, account, &mut round).await;
        }
        let Round { added, changed, away: list_away } = round;
        let (failed, noted) = if checks.is_empty() { Default::default() } else { list.note_checks(checks) };
        if noted {
            self.save_rules();
        }
        for title in failed {
            self.say(format!("Couldn't check {title} for new episodes. See Settings, Auto-download."), true);
        }
        if changed {
            self.shelf.listener.server_moved();
        }
        if changed || noted || !added.is_empty() {
            self.changed();
            self.pump();
        }
        let no_room = self.shelf.no_room(Some(account));
        let all: usize = added.iter().map(|(_, ids)| ids.len()).sum();
        let fits: Vec<(String, usize)> =
            added.into_iter().map(|(title, ids)| (title, ids.iter().filter(|id| !no_room.contains(*id)).count())).collect();
        if let Some(what) = new_episodes_text(&fits, self.shelf.held()) {
            let short = all - fits.iter().map(|(_, n)| n).sum::<usize>();
            match short {
                0 if !self.shelf.held() => self.say_about(MessageGroup::Downloads, what),
                n => self.say(what + &short_of_space_text(n, self.shelf.list.short_of(&self.shelf.limits()), "iPhone"), false),
            }
        }
        away == 0 && !list_away
    }

    /// Deletes what has been watched, as the settings say.
    pub(super) fn clean_up(&self) {
        // A show's own "Keep" may be among what can't be read.
        if self.shelf.rules_read_only {
            return;
        }
        let global = self.shelf.settings().after_watching.into();
        let rules = self.shelf.list.rules();
        // One that is just being started again isn't marked unwatched yet.
        let starting = self.inner.rewatches.starting();
        // Looked at with the list locked: one may just be opened.
        let kept = |e: &Entry| self.shelf.in_play().contains(&e.id) || self.shelf.has_ended(&e.id) || starting.contains(&e.id);
        let cleanup_of = |e: &Entry| if kept(e) { Cleanup::Keep } else { cleanup_for(e, &rules, global) };
        let (gone, stamped) = self.shelf.list.clean_up(now_unix(), cleanup_of, || false);
        if gone.is_empty() {
            if stamped {
                self.save();
            }
            return;
        }
        let n = gone.len();
        log::info!("deleted {n} watched download(s)");
        self.discard(gone);
        self.pump();
        self.say_about(MessageGroup::Downloads, format!("Deleted {n} watched download{}", plural(n)));
    }

    /// "Keep the last few" ends with the show: once it has ended and all of
    /// it is watched, the last few go too. With "Delete when completed", so do
    /// a show (Simkl) or season (AniList) that is Completed and rated.
    pub(super) async fn finish_shows(&self, client: &Client, account: &Account) {
        if self.shelf.rules_read_only {
            return;
        }
        let list = &self.shelf.list;
        let keeps_last = |key: &str| {
            let own = list.rules().get(key).and_then(|r| r.cleanup);
            matches!(own.unwrap_or(self.shelf.settings().after_watching.into()), Cleanup::KeepLast(_))
        };
        let unreadable = list.unreadable_rules();
        let when_rated = || self.shelf.settings().delete_when_rated;
        for (key, title, all, seasons) in list.with_entries(|es| watched_shows(es, account)).unwrap_or_default() {
            if !(when_rated() || all && keeps_last(&key)) || unreadable.contains(&key) {
                continue;
            }
            // Rated the first time round, and not done with this one.
            if rewatch::is_active(&*self.inner, &key) && !rewatch::shown(&self.inner, client, &key).await.label.is_empty() {
                continue;
            }
            let series = match client.item(&key).await {
                Ok(series) => series,
                Err(e) => {
                    log::debug!("whether {key} has ended: {e}");
                    continue;
                }
            };
            let title = if title.is_empty() { series.name.clone() } else { title };
            let ended = series.status.as_deref() == Some("Ended") && series.user_data.as_ref().is_some_and(|u| u.played);
            // Looked at again: the server took a while.
            if ended && keeps_last(&key) && self.finish_show(account, &key, false) {
                self.say_about(MessageGroup::Downloads, format!("Deleted {title}: it has ended and you've watched it all"));
                continue;
            }
            if !when_rated() {
                continue;
            }
            let done = tracking::finished(&self.inner, &series, &seasons).await;
            if when_rated() && self.account().as_ref() == Some(account) {
                self.finish_rated(account, &key, &title, &done);
            }
        }
    }

    /// Deletes all of a show, if all of it that is here is watched, and turns
    /// its auto-download off. `leave_out`: also that of the Watching list.
    fn finish_show(&self, account: &Account, key: &str, leave_out: bool) -> bool {
        let list = &self.shelf.list;
        let Some(ids) = list.with_entries(|es| seen_show(es, account, key)).flatten() else { return false };
        if !self.may_delete(key, account, &ids) {
            return false;
        }
        // First: a rule may get the show's name from its downloads.
        let show = HashSet::from([key.to_owned()]);
        if leave_out && self.listed().contains(key) {
            self.stop_auto(&show);
        } else if self.auto_downloads(key, account) {
            self.stop_own_auto(&show);
        }
        self.delete_watched(&ids)
    }

    /// Deletes what the services call Completed and rated.
    pub(crate) fn finish_rated(&self, account: &Account, key: &str, title: &str, done: &[tracking::Finished]) {
        if let Some(whole) = done.iter().find(|f| f.season.is_none())
            && self.finish_show(account, key, true)
        {
            self.say_about(MessageGroup::Downloads, format!("Deleted {title}: completed and rated on {}", whole.service));
            return;
        }
        let gone: Vec<i32> = done.iter().filter_map(|f| f.season).collect();
        let of_them = |e: &&Entry| {
            !e.removed && e.seen() && e.belongs_to(account) && group_key(&e.item) == key && gone.contains(&season_of(&e.item))
        };
        let ids: Vec<String> =
            self.shelf.list.with_entries(|es| es.iter().filter(of_them).map(|e| e.id.clone()).collect()).unwrap_or_default();
        if self.may_delete(key, account, &ids) && self.delete_watched(&ids) {
            let seasons = gone.iter().map(|s| format!("season {s}")).collect::<Vec<_>>().join(", ");
            self.say_about(MessageGroup::Downloads, format!("Deleted {title} {seasons}: completed and rated on AniList"));
        }
    }

    /// Whether none of these downloads of a show plays, and no mark on the show
    /// may still be taken back.
    fn may_delete(&self, key: &str, account: &Account, ids: &[String]) -> bool {
        let plays = self.shelf.in_play();
        !self.shelf.list.is_held(key, account) && !ids.iter().any(|id| plays.contains(id))
    }

    /// Deletes downloads for good.
    fn delete_watched(&self, ids: &[String]) -> bool {
        let gone = self.shelf.list.remove(ids);
        if gone.is_empty() {
            return false;
        }
        self.discard(gone);
        self.pump();
        true
    }
}

/// What a check for new episodes did.
#[derive(Default)]
pub(crate) struct Round {
    /// (show, ids of its new episodes)
    pub(super) added: Vec<(String, Vec<String>)>,
    pub(super) changed: bool,
    pub(super) away: bool,
}

/// Every download of the shows and films that `ids` are of.
pub(super) fn whole_shows(es: &[Entry], ids: &[String]) -> Vec<String> {
    let keys: HashSet<String> = es.iter().filter(|e| !e.removed && ids.contains(&e.id)).map(|e| group_key(&e.item)).collect();
    es.iter().filter(|e| !e.removed && keys.contains(&group_key(&e.item))).map(|e| e.id.clone()).collect()
}

/// Whether a show auto-downloads for `account`: for what somebody else hasn't
/// watched, it doesn't.
pub(super) fn syncs(rule: &ShowRule, account: Option<&Account>) -> bool {
    auto_of(rule, account) > 0
}

/// How many episodes a show keeps downloaded for `account`.
pub(super) fn auto_of(rule: &ShowRule, account: Option<&Account>) -> u32 {
    rule.sync_for(account)
}
