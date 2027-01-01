//! The state downloads share between tasks and screens, and the steps that
//! need more than one of its locks.
//!
//! Lock order: running, rules, entries, trash, others. `removing`, `leaving`,
//! `holds`, `marks`, `places`, `recent`, `audio`, `disk` and `art_tried` come last and are never held while taking another.

use super::*;

/// A running download task. It stays registered until it has stopped.
#[derive(Default)]
pub struct RunFlag {
    cancelled: AtomicBool,
    wake: tokio::sync::Notify,
    /// The task is past its last write; a delete now removes files itself.
    pub(super) closed: AtomicBool,
    /// Deleted while the task ran: the files to remove once it stops. More
    /// than one when it was added and deleted again meanwhile.
    pub(super) doomed: Mutex<Vec<Entry>>,
    /// Deleted after its last write: the task's result is for an entry
    /// that is gone (a new one with the same id may have been added).
    pub(super) gone: AtomicBool,
}

impl RunFlag {
    /// Its download was deleted for good, and its files go once it stops.
    pub(super) fn is_doomed(&self) -> bool {
        self.doomed.lock().is_ok_and(|d| !d.is_empty())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Returns once the task is cancelled.
    pub async fn wait(&self) {
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// The settings that say what may start, and how it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The space limit in bytes; `None`: no limit.
    pub space: Option<u64>,
    /// How many run at once.
    pub at_once: usize,
    /// Mbit/s of new downloads whose show has no quality of its own, 0 for the
    /// original file.
    pub quality: u32,
}

/// The downloads of this device.
#[derive(Default)]
pub struct Downloads {
    entries: Mutex<Vec<Entry>>,
    /// Saved entries this build couldn't read, written back as they were.
    unreadable: Vec<serde_json::Value>,
    /// Running downloads, by item id, until their task has stopped.
    pub(super) running: Mutex<HashMap<String, Arc<RunFlag>>>,
    /// Deleted downloads whose files are still being removed; they don't
    /// start again until that is done, so the removal can't hit new files.
    pub(super) removing: Mutex<HashMap<String, usize>>,
    /// Deleted downloads whose files are being removed: another title with
    /// the same name keeps out of their folder.
    pub(super) leaving: Mutex<Vec<Entry>>,
    rules: Mutex<HashMap<String, ShowRule>>,
    pub(super) rules_unreadable: serde_json::Map<String, serde_json::Value>,
    /// Deleted downloads whose files stay until their Undo toast ends.
    /// Saved with the list, so a crash in between still deletes them at
    /// the next start.
    pub(super) trash: Mutex<Vec<TrashBatch>>,
    pub(super) trash_seq: AtomicU64,
    /// What accounts watched of titles that the list has for another account,
    /// until the server has it. Saved at the end of the list.
    pub(super) others: Mutex<Vec<Entry>>,
    /// Shows (series ids) or films with a mark that can still be undone, and
    /// in how many offers.
    pub(super) holds: Mutex<BTreeMap<String, usize>>,
    /// Marks made while the server was away ([`KeptMark`]).
    pub(super) marks: Mutex<Vec<KeptMark>>,
    /// Where the titles belong that the pages showed, by id: what a mark is
    /// about beyond the downloads.
    pub(super) places: Mutex<HashMap<String, Place>>,
    pub(super) recent: Mutex<Recent>,
    /// The audio files on their way, by [`AudioJob::key`].
    pub(super) audio: Mutex<HashMap<String, Getting>>,
    /// What all downloads together can take on the disk ([`Downloads::note_free`]).
    pub(super) disk: Mutex<Option<u64>>,
    /// Folders whose pictures were looked for ([`Downloads::fill_art`]).
    pub(super) art_tried: Mutex<HashSet<PathBuf>>,
    /// Held while someone asks how much of the disk is free.
    pub(super) disk_look: tokio::sync::Mutex<()>,
    /// Held while pictures for the timeline are written ([`previews`]).
    pub(super) previews: tokio::sync::Mutex<()>,
    /// Held by [`Downloads::fill_previews`]: the ids the server had none
    /// or not all for, and when.
    pub(super) previews_round: tokio::sync::Mutex<HashMap<String, Instant>>,
}

impl Downloads {
    /// The downloads as [`parse_list`] and [`parse_rules`] read them, carried
    /// on from the last run by [`carry_on`].
    pub fn new(
        (mut entries, unreadable): (Vec<Entry>, Vec<serde_json::Value>),
        (rules, rules_unreadable): (HashMap<String, ShowRule>, serde_json::Map<String, serde_json::Value>),
    ) -> Self {
        let mut seen = HashSet::new();
        let mut others: Vec<Entry> = entries.extract_if(.., |e| !seen.insert(e.id.clone()) && e.removed).collect();
        // Nothing looks for the titles of these, so each start tries again.
        others.iter_mut().for_each(|e| e.pending_sync |= e.unplaced);
        Downloads {
            entries: Mutex::new(entries),
            unreadable,
            others: Mutex::new(others),
            rules: Mutex::new(rules),
            rules_unreadable,
            ..Default::default()
        }
    }

    /// Whether every saved download could be read, so the list is complete.
    pub fn all_readable(&self) -> bool {
        self.unreadable.is_empty()
    }

    pub fn with_entries<T>(&self, f: impl FnOnce(&mut Vec<Entry>) -> T) -> Option<T> {
        self.entries.lock().ok().map(|mut es| f(&mut es))
    }

    /// The download of `id`, or of another version of the title.
    pub fn with_entry<T>(&self, id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.with_entries(|es| {
            let i = position_of(es, id)?;
            es.get_mut(i).map(f)
        })
        .flatten()
    }

    /// The download `id` was played from: also one deleted since, which may
    /// come back with Undo.
    pub fn with_played<T>(&self, id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.with_entries(|es| {
            if let Some(i) = position_of(es, id) {
                return Some(f(&mut es[i]));
            }
            self.with_trash(|t| {
                let mut all: Vec<&mut Entry> = t.iter_mut().flat_map(|b| &mut b.entries).map(|t| &mut t.entry).collect();
                let i = all.iter().position(|e| e.id == id).or_else(|| all.iter().position(|e| e.has_version(id)))?;
                Some(f(all[i]))
            })
            .flatten()
        })
        .flatten()
    }

    /// The download with exactly this `id`, for its own task: also one just
    /// deleted, which may come back with Undo. `None` once it is deleted for
    /// good, though it may have been added again: that one gets its own task.
    pub(super) fn with_own<T>(&self, id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        let running = self.running.lock().ok()?;
        if running.get(id).is_some_and(|f| f.is_doomed()) {
            return None;
        }
        self.with_entries(|es| {
            if let Some(e) = es.iter_mut().find(|e| e.id == id) {
                return Some(f(e));
            }
            self.with_trash(|t| t.iter_mut().flat_map(|b| &mut b.entries).find(|t| t.entry.id == id).map(|t| f(&mut t.entry))).flatten()
        })
        .flatten()
    }

    /// Changes the shows' rules, or reads them while nothing else changes them.
    /// Don't start, stop or delete a download inside.
    pub fn with_rules<T>(&self, f: impl FnOnce(&mut HashMap<String, ShowRule>) -> T) -> Option<T> {
        self.rules.lock().ok().map(|mut r| f(&mut r))
    }

    pub fn rules(&self) -> HashMap<String, ShowRule> {
        self.with_rules(|r| r.clone()).unwrap_or_default()
    }

    /// The deleted downloads that wait out their Undo. Inside
    /// [`with_entries`](Self::with_entries), a download moving between the
    /// two is seen in exactly one.
    pub fn with_trash<T>(&self, f: impl FnOnce(&mut Vec<TrashBatch>) -> T) -> Option<T> {
        self.trash.lock().ok().map(|mut t| f(&mut t))
    }

    pub(super) fn with_others<T>(&self, f: impl FnOnce(&mut Vec<Entry>) -> T) -> Option<T> {
        self.others.lock().ok().map(|mut o| f(&mut o))
    }

    /// Takes what `account` has in the [`others`](Self::others) and `which`
    /// says yes to.
    pub fn take_aside(&self, account: &Account, which: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        self.with_others(|others| others.extract_if(.., |e| e.belongs_to(account) && which(e)).collect()).unwrap_or_default()
    }

    /// `account` downloads `items`: what is only on the list until another
    /// account's progress of them is sent makes way, or the download would be
    /// that account's.
    pub(super) fn make_way<'a>(&self, es: &mut Vec<Entry>, items: impl IntoIterator<Item = &'a Item>, account: &Account) {
        for item in items {
            let theirs = es.extract_if(.., |e| e.removed && e.has_version(&item.id) && !e.belongs_to(account)).collect::<Vec<_>>();
            // Their own goes on with the download.
            if position_of(es, &item.id).is_none() {
                es.extend(self.take_aside(account, |e| e.id == item.id).pop());
            }
            self.with_others(|others| others.extend(theirs));
        }
    }

    /// The values to save under [`KEY`] and [`TRASH_KEY`]: both or neither, so
    /// a delete waiting on Undo is never on the list and forgotten by the
    /// trash at once.
    pub fn saved(&self) -> Result<(serde_json::Value, serde_json::Value), String> {
        let (list, trash) = self
            .with_entries(|es| {
                let trash = self.with_trash(|t| serde_json::to_value(&*t));
                let list = self.with_others(|others| es.iter().chain(&*others).map(serde_json::to_value).collect::<Result<Vec<_>, _>>());
                (list, trash)
            })
            .ok_or("the list is locked")?;
        let mut list = list.ok_or("the list is locked")?.map_err(|e| e.to_string())?;
        list.extend(self.unreadable.iter().cloned());
        let trash = trash.ok_or("the trash is locked")?.map_err(|e| e.to_string())?;
        Ok((serde_json::Value::Array(list), trash))
    }

    /// The value to save under [`RULES_KEY`].
    pub fn saved_rules(&self) -> Option<serde_json::Map<String, serde_json::Value>> {
        let mut out = self.rules_unreadable.clone();
        for (k, r) in self.with_rules(|r| r.clone())? {
            match serde_json::to_value(r) {
                Ok(v) => {
                    out.insert(k, v);
                }
                Err(e) => log::warn!("couldn't save show download settings: {e}"),
            }
        }
        Some(out)
    }

    /// The quality each download gets now.
    pub fn qualities(&self, limits: &Limits) -> Qualities {
        Qualities { rules: self.rules(), global: limits.quality }
    }

    /// The downloads the space limit or the disk holds back, of those that are `ready`.
    pub fn no_room(&self, limits: &Limits, ready: impl Fn(&Entry) -> bool) -> HashSet<String> {
        let qualities = self.qualities(limits);
        self.with_entries(|es| plan(es, self.set_aside(), self.room(limits), limits.space, 0, ready, |e| qualities.of(&e.item)).no_room)
            .unwrap_or_default()
    }

    /// Marks what may run now as running and returns it, for the app to start
    /// a task for each. `may_start` is asked under the lock
    /// [`hold_running`](Self::hold_running) takes: once that has it, nothing
    /// new starts. `None`: nothing may, so what is held back for space isn't
    /// known either.
    pub fn start_next(&self, account: &Account, limits: &Limits, may_start: impl FnOnce() -> bool) -> Option<Vec<(String, Arc<RunFlag>)>> {
        let mut running = self.running.lock().ok()?;
        if !may_start() {
            return None;
        }
        let room = self.room(limits);
        let removing: HashSet<String> = self.removing.lock().map(|r| r.keys().cloned().collect()).unwrap_or_default();
        let qualities = self.qualities(limits);
        // Tasks that are only stopping don't take a slot.
        let slots = limits.at_once.saturating_sub(running.values().filter(|f| !f.is_cancelled()).count());
        self.with_entries(|es| {
            // A task still stopping for this id: it starts once that is done.
            // A download made for another account waits for that one.
            let ready = |e: &Entry| !running.contains_key(&e.id) && !removing.contains(&e.id) && e.belongs_to(account);
            // One that is downloaded again has its room while its old file goes.
            let going = es.iter().filter(|e| e.state == State::Queued && !e.removed && removing.contains(&e.id));
            let coming: u64 = going.filter_map(|e| e.size_at(qualities.of(&e.item))).sum();
            let start = plan(es, self.set_aside() + coming, room, limits.space, slots, ready, |e| qualities.of(&e.item)).start;
            let mut out = Vec::new();
            for id in start {
                let Some(e) = es.iter_mut().find(|e| e.id == id) else { continue };
                e.state = State::Downloading;
                if e.size_at(qualities.of(&e.item)).is_none() {
                    // Its show's next ones wait until the server is asked again.
                    e.measured = None;
                }
                e.error = None;
                e.server_fault = false;
                e.retry.why = None;
                e.retry.at = None;
                let flag = Arc::new(RunFlag::default());
                running.insert(id.clone(), flag.clone());
                out.push((id, flag));
            }
            out
        })
    }

    /// Takes back a download whose transfer went on without the app (iOS does
    /// them itself): marks it as running again, past [`prepare`]. `None`: it
    /// was paused or deleted, or never got that far, so its transfer has to
    /// stop.
    pub fn adopt(&self, id: &str) -> Option<(Arc<RunFlag>, Fetch)> {
        let mut running = self.running.lock().ok()?;
        self.with_entries(|es| {
            let e = es.iter_mut().find(|e| e.id == id && !e.removed)?;
            if e.state != State::Queued || e.file.is_empty() || running.contains_key(id) {
                return None;
            }
            let job = Fetch::of(e)?;
            e.state = State::Downloading;
            let flag = Arc::new(RunFlag::default());
            running.insert(id.to_owned(), flag.clone());
            Some((flag, job))
        })
        .flatten()
    }

    /// Asks a running download to stop. It stays registered until its task
    /// has stopped, so it isn't started a second time meanwhile.
    pub fn cancel(&self, id: &str) {
        if let Ok(running) = self.running.lock()
            && let Some(flag) = running.get(id)
        {
            flag.cancel();
        }
    }

    /// Stops running downloads and puts them back in the queue.
    pub fn hold_running(&self) {
        let Ok(running) = self.running.lock() else { return };
        self.with_entries(|es| requeue(&running, es));
    }

    pub fn pause(&self, ids: &[String]) {
        // Held throughout, or one could start between the two.
        let Ok(running) = self.running.lock() else { return };
        for flag in ids.iter().filter_map(|id| running.get(id)) {
            flag.cancel();
        }
        self.with_entries(|es| {
            for e in es.iter_mut().filter(|e| ids.contains(&e.id)) {
                if matches!(e.state, State::Queued | State::Downloading) {
                    e.state = State::Paused;
                    e.speed = 0.0;
                }
            }
        });
    }

    /// Queues paused or failed downloads again.
    pub fn resume(&self, ids: &[String]) {
        self.with_entries(|es| {
            for e in es.iter_mut().filter(|e| ids.contains(&e.id)) {
                if matches!(e.state, State::Paused | State::Failed) {
                    e.queue_again();
                }
            }
        });
    }

    /// Adds what the user picked to the queue (an id and a name are enough).
    /// Returns how many were added. Call
    /// [`finish_trashed`](Self::finish_trashed) with the ids first.
    pub fn add(&self, items: &[Item], account: &Account, now: i64) -> usize {
        self.with_entries(|es| {
            self.make_way(es, items, account);
            add_picked(es, items, account, now)
        })
        .unwrap_or(0)
    }

    /// A task has written its last file: a delete from now on removes files
    /// itself. `written`: what it wrote. Returns the files to delete if its
    /// download was deleted meanwhile.
    pub fn close(&self, id: &str, flag: &RunFlag, written: &[PathBuf]) -> Option<Going> {
        let doomed = {
            let _running = self.running.lock().ok()?;
            flag.closed.store(true, Ordering::SeqCst);
            let doomed = flag.doomed.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
            let doomed: Vec<Trashed> =
                doomed.into_iter().map(|entry| Trashed { entry, extra: written.to_vec() }).collect();
            if doomed.is_empty() {
                self.attach_written(id, written);
            }
            self.leave(&doomed);
            doomed
        };
        // Still running as far as the list knows, so it can't start meanwhile.
        (!doomed.is_empty()).then(|| Going {
            counted: Vec::new(),
            skip: HashSet::from([id.to_owned()]),
            files: doomed,
        })
    }

    /// A download task has stopped (and the files of a delete meanwhile,
    /// `deleted`, are gone). Only now may the id start again. Returns what
    /// became of it, and the entry unless that is gone.
    pub fn ended(&self, id: &str, flag: &Arc<RunFlag>, result: Result<(), RunError>, deleted: bool) -> (Result<(), RunError>, Option<Entry>) {
        // Kept until the end, or it could start again before the list says how
        // this went.
        let mut running = self.running.lock().ok();
        if let Some(r) = &mut running
            && r.get(id).is_some_and(|f| Arc::ptr_eq(f, flag))
        {
            r.remove(id);
        }
        // Paused or deleted meanwhile: an error is from the stop, and a
        // deleted download's file is gone even if it had finished.
        let deleted = deleted || flag.gone.load(Ordering::SeqCst);
        let result = match result {
            Err(RunError::Failed(_) | RunError::BrokeOff(_) | RunError::DiskFull) if flag.is_cancelled() || deleted => Err(RunError::Cancelled),
            Ok(()) if deleted => Err(RunError::Cancelled),
            r => r,
        };
        let end = |e: &mut Entry| {
            e.speed = 0.0;
            match &result {
                Ok(()) => {
                    e.state = State::Done;
                    e.error = None;
                    e.replacing = false;
                    if !e.open && !self.plays(e) {
                        e.leave_old_cut();
                    }
                    e.full = FullDisk::default();
                }
                // `admit` put it back in the queue.
                Err(RunError::Cancelled | RunError::NoSpace) => {}
                Err(RunError::DiskFull) => {
                    log::info!("download {id}: the disk is full");
                    e.filled_the_disk();
                }
                Err(RunError::BrokeOff(why)) => {
                    log::info!("download {id} broke off: {why}");
                    e.broke_off(why.clone());
                }
                Err(RunError::Failed(msg)) => {
                    e.state = State::Failed;
                    e.error = Some(msg.clone());
                }
            }
            e.clone()
        };
        let entry = self.with_entries(|es| es.iter_mut().find(|e| e.id == id).map(end)).flatten();
        if matches!(result, Err(RunError::DiskFull)) {
            // Until the app looks at the disk again.
            self.note_free(Some(0));
        }
        let gave_up = entry.as_ref().filter(|e| e.state == State::Failed && matches!(result, Err(RunError::DiskFull)));
        let result = match gave_up.and_then(|e| e.error.clone()) {
            Some(why) => Err(RunError::Failed(why)),
            None => result,
        };
        (result, entry)
    }
}

/// [`Downloads::add`] on the list.
fn add_picked(es: &mut Vec<Entry>, items: &[Item], (server_id, user_id): &Account, now: i64) -> usize {
    let mut n = 0;
    for item in items {
        if let Some(e) = position_of(es, &item.id).map(|i| &mut es[i]) {
            e.auto = false;
            if e.removed {
                // Deleted after watching but not yet synced: download again.
                e.removed = false;
                e.queue_again();
                e.bytes = 0;
                e.old = None;
                e.added = now;
                // It was watched before this: no cleanup takes it until it is
                // seen again.
                e.again = e.played;
                n += 1;
            }
            continue;
        }
        es.push(Entry {
            id: item.id.clone(),
            item: item.clone(),
            added: now,
            server_id: server_id.clone(),
            user_id: user_id.clone(),
            ..Entry::default()
        });
        n += 1;
    }
    n
}

pub(super) fn requeue(running: &HashMap<String, Arc<RunFlag>>, es: &mut [Entry]) {
    for e in es.iter_mut().filter(|e| e.state == State::Downloading) {
        if let Some(flag) = running.get(&e.id) {
            flag.cancel();
        }
        e.state = State::Queued;
        e.speed = 0.0;
    }
}
