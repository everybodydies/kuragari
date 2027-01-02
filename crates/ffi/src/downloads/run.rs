//! Running the queue: the tasks, the transfers iOS makes for them, and the
//! workers that watch the server and send offline progress.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jellyfin::{Client, Item, ItemKind, MediaSource};
use kuragari_core::away;
use kuragari_core::cut_short::Left;
use kuragari_core::downloads::{
    Kept, kept_text,
    Account, AudioEnd, Connection, Downloads, Entry, Fetch, Host, Limits, RunError, RunFlag, SHOW_SYNC_INTERVAL, SIGNED_OUT, Server, State,
    UNREACHABLE, WatchedAt, complete, file_len, look_at_disk, measure_waiting, now_unix, plural, prepare, server_after,
    server_answered, shown_name, is_coming, take_finished,
};
use kuragari_core::item_library::kept;
use kuragari_core::marking::later;
use kuragari_core::tracking;
use kuragari_core::versions::{self, Which};

use super::shelf::{Busy, Ended, Shelf, belongs};
use super::{PlacesOffer, Transfer, TransferEnd};
use crate::{Inner, MessageGroup, Party};

/// A check that takes longer counts as unanswered.
const SERVER_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// How often offline progress is sent when nothing else asks for it.
const SYNC_INTERVAL: Duration = Duration::from_secs(60);
/// How long iOS gets to stop a transfer.
const STOP_WAIT: Duration = Duration::from_secs(15);
/// Conversions the server ends early in a row before the download fails.
const CUTS: u32 = 4;
/// What iOS keeps to go on with a transfer is smaller; a bigger part file is
/// a whole video that arrived just before the app was closed.
const RESUME_MOST: u64 = 1 << 20;

/// The downloads with the app around them.
#[derive(Clone)]
pub(crate) struct Desk {
    pub(super) inner: Arc<Inner>,
    pub(crate) shelf: Arc<Shelf>,
}

impl Host for Desk {
    fn downloads(&self) -> &Downloads {
        &self.shelf.list
    }

    fn limits(&self) -> Limits {
        self.shelf.limits()
    }

    fn root(&self) -> PathBuf {
        self.shelf.root.clone()
    }

    async fn free_space(&self) -> Option<u64> {
        let shelf = self.shelf.clone();
        tokio::task::spawn_blocking(move || shelf.transfers.free_space()).await.ok().flatten()
    }

    fn subtitles(&self) -> bool {
        self.shelf.settings().subtitle_files
    }

    /// The version it has a part of, else the one picked.
    async fn settle(&self, client: &Client, item: Item, begun: Option<&str>) -> Item {
        versions::settle(&self.inner.store, client, item, begun.map_or(Which::Picked, Which::File)).await
    }

    async fn keep_about(&self, client: &Client, item: &Item) {
        if let Some(series) = item.series_id.as_deref().filter(|_| item.kind == ItemKind::Episode) {
            self.keep_series(client, series).await;
        }
        // Its library, whose languages also count offline. A conversion can't
        // change its audio later, so this waits for the server.
        self.inner.ask_library(client, item).await;
    }

    /// As when the server converts it while it plays.
    fn audio(&self, item: &Item, source: &MediaSource) -> Option<i32> {
        self.inner.audio_for(item, source, kept(&self.inner.store, item).as_deref())
    }

    fn audio_languages(&self, item: &Item) -> String {
        let library = kept(&self.inner.store, item);
        self.inner.player_settings().for_library(library.as_deref()).audio_codes()
    }

    fn measured(&self) {
        self.pump();
    }

    fn changed(&self) {
        self.save();
        self.recheck_finished();
        self.tell_finished();
        self.shelf.listener.changed();
    }

    fn progressed(&self, _: &str) {
        self.shelf.listener.progressed();
    }

    fn save(&self) {
        self.shelf.save(&self.inner.rt);
    }
}

impl Desk {
    pub(crate) fn client(&self) -> Option<Client> {
        self.inner.session().client.clone()
    }

    pub(crate) fn account(&self) -> Option<Account> {
        self.client()?.session().map(|s| (s.server_id, s.user_id))
    }

    /// Settings' answer to what counts as watched.
    pub(super) fn watched_at(&self) -> WatchedAt {
        let settings = self.inner.player_settings();
        WatchedAt { rule: settings.watched_rule(), by_chapters: settings.skip_by_chapters }
    }

    pub(super) fn say(&self, message: String, error: bool) {
        self.shelf.listener.said(message, error, None, None);
    }

    /// Says what went as it should, which a switch in Settings turns off.
    pub(super) fn say_about(&self, group: MessageGroup, message: String) {
        self.shelf.listener.said(message, false, Some(group), None);
    }

    /// Another device was further: says so, and offers the places from here.
    fn offer_places(&self, kept: Vec<Kept>) {
        let hide = self.inner.look_settings().hide_spoilers;
        let Some((message, label)) = kept_text(&kept, hide) else { return };
        self.shelf.offers(&kept);
        self.shelf.listener.offered(message, Arc::new(PlacesOffer { desk: self.clone(), label, kept }));
    }

    fn say_failed(&self, failed: &[(String, String)]) {
        if let Some((message, about)) = kuragari_core::messages::failed_downloads(failed) {
            self.shelf.listener.said(message, true, None, Some(about.into()));
        }
    }

    /// Starts queued downloads while there are free slots.
    pub(crate) fn pump(&self) {
        let shelf = &self.shelf;
        let Some(account) = self.account() else { return };
        for (id, flag) in shelf.list.start_next(&account, &shelf.limits(), || self.may_start()).unwrap_or_default() {
            self.inner.rt.spawn(self.clone().run(id, flag, None, shelf.busy()));
        }
        self.get_audio(&account);
    }

    /// Has iOS get the other languages of smaller downloads.
    fn get_audio(&self, account: &Account) {
        let shelf = &self.shelf;
        self.stop_audio(true);
        let Some(client) = self.client().filter(|_| self.may_start()) else { return };
        for job in shelf.list.next_audio(&client, &shelf.limits(), |e| belongs(e, Some(account))) {
            shelf.transfers.start(Transfer {
                id: job.key,
                url: job.url,
                authorization: client.auth_header(),
                part: job.part.display().to_string(),
                resumable: false,
                estimate: job.estimate,
                not_on_cellular: shelf.settings().not_on_cellular,
            });
        }
    }

    /// Stops the audio files on their way that nobody wants any more, or all.
    pub(super) fn stop_audio(&self, keep_wanted: bool) {
        for key in self.shelf.list.audio_to_stop(keep_wanted) {
            self.shelf.transfers.stop(key);
        }
    }

    /// The transfer of an audio file is over. False: nobody wants it.
    pub(super) fn audio_ended(&self, key: String, end: TransferEnd) -> bool {
        let wanted = self.shelf.list.adopt_audio(&key);
        let how = match end {
            TransferEnd::Arrived => AudioEnd::Arrived,
            TransferEnd::Stopped | TransferEnd::Lost => AudioEnd::Lost,
            TransferEnd::Refused { status } => AudioEnd::from(&refusal(status)),
            TransferEnd::NotSaved { .. } | TransferEnd::Full => AudioEnd::NotSaved,
        };
        let (desk, busy) = (self.clone(), self.shelf.busy());
        self.inner.rt.spawn(async move {
            let _busy = busy;
            if desk.shelf.list.audio_ended(&key, None, how).await {
                desk.changed();
            }
            desk.pump();
        });
        wanted
    }

    fn may_start(&self) -> bool {
        let shelf = &self.shelf;
        *shelf.ready.borrow() && shelf.link() != Connection::None && shelf.server() == Server::Up
    }

    /// iOS still has the transfer of `id`, or ended it (`end`) while the app
    /// was closed: goes on with it. False if nobody wants it any more.
    pub(super) fn adopt(&self, id: &str, end: Option<TransferEnd>) -> bool {
        let Some((flag, job)) = self.shelf.list.adopt(id) else { return false };
        let told = self.shelf.await_arrival(id);
        if let Some(end) = end
            && let Some(tell) = self.shelf.arrival(id)
        {
            let _ = tell.send((end, self.shelf.busy()));
        }
        self.inner.rt.spawn(self.clone().run(id.to_owned(), flag, Some((job, told)), self.shelf.busy()));
        true
    }

    /// One download from start to end.
    async fn run(self, id: String, flag: Arc<RunFlag>, adopted: Option<Adopted>, busy: Busy) {
        let list = &self.shelf.list;
        let mut busy = Some(busy);
        let mut written = Vec::new();
        let result = self.fetch(&id, &flag, adopted, &mut written, &mut busy).await;
        let _busy = busy.unwrap_or_else(|| self.shelf.busy());
        // Past the last write: a delete from now on removes files itself.
        let going = list.close(&id, &flag, &written);
        let deleted = going.is_some();
        if let Some(going) = going {
            let shelf = self.shelf.clone();
            let _ = tokio::task::spawn_blocking(move || shelf.list.delete(&going)).await;
        }
        self.shelf.forget_pace(&id);
        let (result, entry) = list.ended(&id, &flag, result, deleted);
        // iOS keeps nothing of a conversion that stopped, so it takes no space.
        if let Some(e) = entry.as_ref().filter(|e| e.state != State::Done)
            && file_len(&e.part_path()).is_none()
        {
            list.with_entry(&id, |e| if !matches!(e.state, State::Done | State::Downloading) { e.bytes = 0 });
        }
        if let (Err(RunError::Failed(why)), Some(e)) = (&result, &entry) {
            self.say_failed(&[(shown_name(e, self.inner.look_settings().hide_spoilers), why.clone())]);
        }
        if matches!(result, Err(RunError::BrokeOff(_))) {
            self.ask_server();
        }
        if result.is_ok() && entry.is_some() {
            self.shelf.unsaid(|ids| ids.push(id));
        }
        self.changed();
        self.let_go();
        self.pump();
    }

    /// Tells of the films that finished, and of the shows of which none is
    /// still coming.
    ///
    /// iOS can start the app for one transfer, with the sign-in locked and the
    /// server not asked yet. What waits then may well be coming.
    fn tell_finished(&self) {
        let shelf = &self.shelf;
        if shelf.unsaid(|ids| ids.is_empty()) {
            return;
        }
        let account = self.account();
        let known = account.is_some() && *shelf.ready.borrow() && shelf.link() != Connection::NotChecked && shelf.server() != Server::Asked;
        let can_start = shelf.link() != Connection::None && shelf.server() == Server::Up;
        let no_room = shelf.list.no_room(&shelf.limits(), |e| account.as_ref().is_some_and(|a| e.belongs_to(a)));
        let groups = shelf.unsaid(|ids| {
            shelf.list.with_entries(|es| take_finished(ids, es, |e| {
                    is_coming(e, account.as_ref(), can_start, &no_room) || !known && e.state == State::Queued
                })).unwrap_or_default()
        });
        for news in groups.iter().filter_map(|items| self.inner.news_of_downloads(items)) {
            shelf.listener.finished(news);
        }
    }

    async fn fetch(
        &self,
        id: &str,
        flag: &RunFlag,
        adopted: Option<Adopted>,
        written: &mut Vec<PathBuf>,
        busy: &mut Option<Busy>,
    ) -> Result<(), RunError> {
        let (mut ready, mut told) = match adopted {
            Some((job, told)) => {
                written.extend([job.file.clone(), job.part.clone()]);
                (Some(job), Some(told))
            }
            None => (None, None),
        };
        let mut cuts = 0;
        let mut refused_rest = false;
        loop {
            // One taken up again knows its files, but not where to get them.
            let job = match ready.take() {
                Some(job) if told.is_some() || !job.url.is_empty() => job,
                _ => {
                    let client = self.client().ok_or_else(|| RunError::BrokeOff(SIGNED_OUT.into()))?;
                    let Some(job) = prepare(self, &client, id, flag, written).await? else { return Ok(()) };
                    job
                }
            };
            let there = file_len(&job.part.display().to_string());
            let end = match there {
                Some(len) if told.is_none() && (len > RESUME_MOST || !job.resumable) => TransferEnd::Arrived,
                _ => self.transfer(id, &job, flag, told.take(), busy).await?,
            };
            match end {
                TransferEnd::Arrived => match job.cut_short().await {
                    None => return complete(&self.shelf.list, id, &job).await,
                    Some((got, expected)) => {
                        let _ = tokio::fs::remove_file(&job.part).await;
                        cuts += 1;
                        if cuts >= CUTS {
                            return Err(RunError::cut_short(got, expected));
                        }
                        log::info!("download {id}: the conversion ended early; starting again ({cuts})");
                    }
                },
                TransferEnd::Stopped => return Err(RunError::Cancelled),
                TransferEnd::Lost => return Err(RunError::BrokeOff(UNREACHABLE.into())),
                TransferEnd::NotSaved { reason } => return Err(RunError::Failed(format!("Couldn't write the file: {reason}"))),
                TransferEnd::Full => return Err(RunError::DiskFull),
                // The file isn't what it was when this began, or what iOS kept
                // asks with a sign-in from before: from the start.
                TransferEnd::Refused { status: 401 | 412 | 416 } if !refused_rest && job.part.exists() => {
                    refused_rest = true;
                    let _ = tokio::fs::remove_file(&job.part).await;
                }
                TransferEnd::Refused { status } => return Err(refusal(status).into()),
            }
            ready = Some(job);
        }
    }

    /// Has iOS get the video and waits for it, however long that takes.
    async fn transfer(
        &self,
        id: &str,
        job: &Fetch,
        flag: &RunFlag,
        told: Option<Told>,
        busy: &mut Option<Busy>,
    ) -> Result<TransferEnd, RunError> {
        let shelf = &self.shelf;
        let mut told = match told {
            Some(told) => told,
            None => {
                let client = self.client().ok_or_else(|| RunError::BrokeOff(SIGNED_OUT.into()))?;
                let told = shelf.await_arrival(id);
                if flag.is_cancelled() {
                    shelf.arrival(id);
                    return Err(RunError::Cancelled);
                }
                shelf.transfers.start(Transfer {
                    id: id.to_owned(),
                    url: job.url.clone(),
                    authorization: client.auth_header(),
                    part: job.part.display().to_string(),
                    resumable: job.resumable,
                    estimate: job.estimate,
                    not_on_cellular: shelf.settings().not_on_cellular,
                });
                told
            }
        };
        *busy = None;
        let ended = tokio::select! {
            ended = &mut told => ended.ok(),
            _ = flag.wait() => {
                *busy = Some(shelf.busy());
                shelf.transfers.stop(id.to_owned());
                tokio::time::timeout(STOP_WAIT, told).await.ok().and_then(Result::ok)
            }
        };
        let (end, still_busy) = ended.unzip();
        busy.get_or_insert_with(|| still_busy.unwrap_or_else(|| shelf.busy()));
        shelf.arrival(id);
        Ok(match end.unwrap_or(TransferEnd::Stopped) {
            // iOS stopped it, not the app: closed by hand, or its space ran out.
            TransferEnd::Stopped if !flag.is_cancelled() => TransferEnd::Lost,
            end => end,
        })
    }

    /// A download broke off because of the server: nothing starts until the
    /// watcher has looked. Call once the download is back in the queue.
    pub(super) fn ask_server(&self) {
        if self.shelf.server() == Server::Up {
            self.shelf.set_server(Server::Asked);
        }
        self.shelf.server_wake.notify_one();
    }

    /// Looks now whether the server is back. Nothing if it isn't away.
    pub(crate) fn look_again(&self) {
        self.shelf.server_wake.notify_one();
    }

    /// Has [`Desk::watch_server`] look when any request to the server fails.
    pub(super) async fn follow_server(self) {
        loop {
            away::gone_from(|| self.client(), &self.inner.client_changed).await;
            self.ask_server();
            // The watcher asks by itself until it is back.
            self.shelf.server_answers().await;
        }
    }

    /// Tells the pages when the server is away, and when it is back.
    pub(super) async fn tell_server(self) {
        let mut server = self.shelf.server.subscribe();
        loop {
            // Being asked says nothing yet.
            let Ok(now) = server.wait_for(|s| *s != Server::Asked).await.map(|s| *s) else { return };
            self.inner.set_away(Party::Jellyfin, now == Server::Away);
            if now != Server::Away {
                kuragari_core::next_season::look_at_waiting(&self.inner);
            }
            if server.changed().await.is_err() {
                return;
            }
        }
    }

    /// Finds out whether the server answers after a download broke off, and
    /// starts the downloads again once it does.
    pub(super) async fn watch_server(self) {
        let shelf = &self.shelf;
        let mut checks: Option<away::Checks> = None;
        loop {
            let before = shelf.server();
            if before == Server::Up {
                checks = None;
                shelf.server_wake.notified().await;
                continue;
            }
            // Signing in wakes this.
            let Some(client) = self.client() else {
                // It would hear of the signing in instead.
                checks = None;
                shelf.set_server(Server::SignedOut);
                shelf.server_wake.notified().await;
                continue;
            };
            // From before it is asked: a page may be answered meanwhile.
            let next = match checks.take() {
                Some(c) => checks.insert(c.of(&client)),
                None => checks.insert(away::Checks::new(&client, &shelf.server_wake)),
            };
            let now = match tokio::time::timeout(SERVER_CHECK_TIMEOUT, client.me()).await {
                Ok(answer) => {
                    if !answer.as_ref().is_err_and(|e| e.is_away()) {
                        next.was_answered();
                    }
                    server_after(answer.map(drop))
                }
                Err(_) => Server::Away,
            };
            // The app stays awake until those that broke off have started.
            let _busy = (now == Server::Up).then(|| shelf.busy());
            shelf.set_server(now);
            if now == Server::Up {
                let account = self.account();
                let hide = self.inner.look_settings().hide_spoilers;
                let failed = shelf
                    .list
                    .with_entries(|es| {
                        server_answered(es, before != Server::Asked, |e| belongs(e, account.as_ref()), Instant::now(), hide)
                    })
                    .unwrap_or_default();
                self.say_failed(&failed);
                self.changed();
                self.pump();
                if before == Server::Away {
                    // What was marked and watched meanwhile goes at once.
                    shelf.sync_wake.notify_one();
                }
                continue;
            }
            if now != before {
                self.changed();
            }
            next.next().await;
        }
    }

    /// Sends offline progress, and asks what was watched elsewhere.
    pub(super) async fn sync(self) {
        let shelf = &self.shelf;
        let mut last_asked: Option<Instant> = None;
        // From the last time the app ran.
        let mut unshown = shelf.unshown();
        let mut left = Left::read(&shelf.store);
        loop {
            let asked = shelf.asked();
            let mut looked = false;
            self.look_for_files().await;
            if look_at_disk(&self).await {
                self.changed();
            }
            self.pump();
            if let Some(account) = self.account() {
                if let Some(title) = left.count(&shelf.store, &shelf.list, &account) {
                    self.save();
                    self.inner.finished_watching(&title.item);
                    self.changed();
                }
                if let Some(title) = left.tell(&shelf.store, &account) {
                    tracking::finished_at(&self.inner, title.item, title.at);
                }
            }
            if let (Some(client), Some(account)) = (self.client(), self.account()) {
                if measure_waiting(&self, &client, &shelf.no_room(Some(&account))).await {
                    self.changed();
                    self.pump();
                }
                if !unshown.is_empty()
                    && let Ok(still) = shelf.list.still_kept(&client, &unshown, &account).await
                {
                    let mine: Vec<Kept> = unshown.extract_if(.., |k| k.belongs_to(&account)).collect();
                    shelf.forget_offers(&mine);
                    self.offer_places(still);
                }
                // First: what was played since comes after them.
                let marked = later::send(&self.inner, &client).await;
                let sent = shelf.list.send_progress(&client, &account).await;
                let mut moved = false;
                for there in sent.theirs() {
                    let (changed, watched) = shelf.list.follow(there, &account, self.watched_at());
                    if watched {
                        self.note_finished(there, false);
                    }
                    moved |= changed;
                }
                if moved {
                    // The pages may still show the place from here.
                    self.watched_elsewhere();
                }
                if sent.changed {
                    self.changed();
                }
                self.offer_places(sent.kept);
                let sent = sent.count + marked;
                if sent > 0 {
                    // What was finished offline can be matched for Simkl and AniList now.
                    tracking::jellyfin_reachable(&self.inner);
                    shelf.listener.server_moved();
                    self.say_about(MessageGroup::Sync, format!("Synced what you watched offline ({sent} item{})", plural(sent)));
                }
                if asked > *shelf.answered.borrow() || last_asked.is_none_or(|t| t.elapsed() >= SHOW_SYNC_INTERVAL) {
                    // First, or an episode under a new id is downloaded twice.
                    self.look_for_newer(&client, &account).await;
                    if shelf.list.fill_art(&client).await {
                        self.changed();
                    }
                    let kept_up = self.keep_up(&client, &account).await;
                    let reached = self.ask_watched(&client, &account).await;
                    // If not, it is asked again on the next round.
                    last_asked = (kept_up && reached).then(Instant::now);
                    looked = reached;
                    if reached {
                        self.finish_shows(&client, &account).await;
                        self.ask_finished(&client, &account, tracking::any_connected()).await;
                    }
                }
            }
            // "Delete after a week" comes due with time.
            self.clean_up();
            // Those that played when their newer file came.
            self.let_go();
            self.replace_next().await;
            shelf.answered.send_replace(asked);
            let desk = self.clone();
            // On its own, as it can take requests for each show, and pictures.
            self.inner.rt.spawn(async move {
                desk.inner.learn_libraries(&desk.shelf.list).await;
                if let (Some(client), Some(account)) = (desk.client(), desk.account()) {
                    desk.tidy_series(&client, &account).await;
                    if looked {
                        // Small, so also on cellular.
                        if desk.shelf.list.fill_markers(&client, &account, now_unix(), || desk.may_start()).await {
                            desk.changed();
                        }
                        if desk.inner.player_settings().show_songs {
                            let last = Arc::new(kuragari_core::songs::LastSeries::default());
                            let heard = |item: Item| {
                                let (inner, last) = (desk.inner.clone(), last.clone());
                                async move { kuragari_core::songs::heard(&inner, &item, &last, &inner.this_device).await }
                            };
                            if desk.shelf.list.fill_songs(&account, now_unix(), || desk.may_start(), heard).await {
                                desk.changed();
                            }
                        }
                        let go_on = || desk.may_start() && desk.shelf.link().may_start(desk.shelf.settings().not_on_cellular);
                        desk.shelf.list.fill_previews(&client, &account, go_on).await;
                    }
                }
            });
            tokio::select! {
                () = shelf.sync_wake.notified() => {}
                () = tokio::time::sleep(SYNC_INTERVAL) => {}
            }
        }
    }

    /// Notices finished downloads whose file is gone, or there again.
    async fn look_for_files(&self) {
        let desk = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if desk.shelf.list.look_for_files(false, file_len) {
                desk.changed();
            }
        })
        .await;
    }

    /// Asks the server which finished downloads have another file there now.
    async fn look_for_newer(&self, client: &Client, account: &Account) {
        let plays = |e: &Entry| self.shelf.in_play().iter().any(|id| e.has_version(id));
        let (changed, looked) = self.shelf.list.look_for_newer(client, account, plays).await;
        if let Err(e) = looked {
            log::debug!("newer files on the server: {e}");
        }
        if changed {
            // A show under a new id takes its settings along.
            self.save_rules();
            self.changed();
        }
    }

    /// "Auto-download newer files": starts on the next one, if it's time for one.
    async fn replace_next(&self) {
        let shelf = &self.shelf;
        let (Some(client), Some(account)) = (self.client(), self.account()) else { return };
        let settings = shelf.settings();
        if !settings.auto_newer {
            return;
        }
        let ready = || self.may_start() && shelf.link().may_start(settings.not_on_cellular);
        let plays = |e: &Entry| shelf.in_play().iter().any(|id| e.has_version(id));
        let told = |item: &Item| {
            if self.take_watched(item, &account) {
                self.watched_elsewhere();
            }
        };
        let again = shelf.list.replace_next(&client, &account, &shelf.limits(), ready, plays, told, now_unix()).await;
        self.delete(again.files);
        if again.changed {
            self.changed();
            self.pump();
        }
    }

    /// Deletes the copies of older files whose newer one is there by now.
    fn let_go(&self) {
        let going = self.shelf.list.let_go(|e| self.shelf.in_play().iter().any(|id| e.has_version(id)));
        if going.is_some() {
            self.changed();
            self.delete(going);
        }
    }

    /// Takes over what was watched on other devices. Whether the server
    /// answered.
    async fn ask_watched(&self, client: &Client, account: &Account) -> bool {
        let heard = self.shelf.list.ask_watched(client, account, self.watched_at()).await;
        for item in &heard.watched {
            self.note_finished(item, false);
        }
        if heard.changed {
            self.watched_elsewhere();
        }
        heard.reached
    }

    /// Something was watched on another device, which the downloads have by
    /// now, but not the pages.
    pub(super) fn watched_elsewhere(&self) {
        self.changed();
        self.shelf.listener.server_moved();
    }

    /// Takes over what the server says about `item`, unless it hasn't heard
    /// yet what was watched here. Whether that changed anything.
    pub(super) fn take_watched(&self, item: &Item, account: &Account) -> bool {
        let (changed, watched) = self.shelf.list.take_watched(item, account, self.watched_at());
        if watched {
            self.note_finished(item, false);
        }
        changed
    }

    /// More of a video has arrived.
    pub(super) fn progress(&self, id: &str, bytes: u64, total: Option<u64>) {
        let (speed, save) = self.shelf.pace(id, bytes);
        let runs = self.shelf.list.with_entry(id, |e| {
            if e.state != State::Downloading {
                return false;
            }
            if let Some(total) = total.filter(|t| *t > 0) {
                e.total = Some(total);
            }
            if let Some(speed) = speed {
                e.speed = speed;
            }
            e.bytes = bytes;
            true
        });
        if runs != Some(true) {
            return;
        }
        if save {
            self.save();
        }
        self.shelf.listener.progressed();
    }
}

type Told = tokio::sync::oneshot::Receiver<Ended>;
/// A transfer that went on without the app, and who tells of its end.
type Adopted = (Fetch, Told);

/// What the server said no with.
fn refusal(status: u16) -> jellyfin::Error {
    let what = || "the download".to_owned();
    match status {
        401 => jellyfin::Error::Unauthorized,
        403 => jellyfin::Error::Forbidden(what()),
        404 => jellyfin::Error::NotFound(what()),
        status => jellyfin::Error::Status { status, body: String::new() },
    }
}
