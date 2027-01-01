//! Deleting with Undo: a deleted download leaves the list at once and waits
//! in the trash; its files go when its Undo ends (time up, closed, another
//! one, or quitting). Undo puts it back. A batch leaves the trash under its
//! lock exactly once, by Undo or by the commit, so neither runs twice.
//! Downloading one of them again first finishes its delete, so an id is never
//! on the list and in the trash at once.

use super::*;

/// One delete from the Downloads screen, offered back by one Undo toast.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrashBatch {
    pub id: u64,
    pub entries: Vec<Trashed>,
}

/// A deleted download waiting for its files to go.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trashed {
    pub entry: Entry,
    /// Files its task wrote before the entry recorded them (the task was
    /// stopping when it was deleted).
    pub extra: Vec<PathBuf>,
}

/// Shows that have downloads now and none once those `pick` chooses go.
pub fn emptied_shows(es: &[Entry], pick: impl Fn(&Entry) -> bool) -> HashSet<String> {
    let (mut gone, mut left) = (HashSet::new(), HashSet::new());
    for e in es.iter().filter(|e| !e.removed && e.item.kind == ItemKind::Episode) {
        if pick(e) { &mut gone } else { &mut left }.insert(group_key(&e.item));
    }
    gone.retain(|k| !left.contains(k));
    gone
}

/// The shows among [`emptied_shows`] that lose two or more downloads, not
/// all of them watched.
pub fn abandoned_shows(es: &[Entry], pick: impl Fn(&Entry) -> bool) -> HashSet<String> {
    let mut gone = emptied_shows(es, &pick);
    gone.retain(|k| {
        let of: Vec<&Entry> = es.iter().filter(|e| !e.removed && group_key(&e.item) == *k).collect();
        of.len() > 1 && of.iter().any(|e| !e.played)
    });
    gone
}

/// Takes the downloads in `ids` off the list for the trash. Ones already
/// deleted (kept only until their progress syncs) stay as they are.
pub fn take_for_trash(es: &mut Vec<Entry>, ids: &[String]) -> Vec<Entry> {
    let mut out = Vec::new();
    es.retain(|e| {
        if ids.contains(&e.id) && !e.removed {
            let mut e = e.clone();
            // Its task is stopping: Undo queues it again.
            if e.state == State::Downloading {
                e.state = State::Queued;
            }
            e.speed = 0.0;
            out.push(e);
            false
        } else {
            true
        }
    });
    out
}

/// Takes the trashed downloads `pick` chooses (by batch and entry) out of
/// the trash; batches left empty go. What it returns is no longer in the
/// trash, so whoever takes it is the only one to act on it.
pub fn take_from_trash(trash: &mut Vec<TrashBatch>, pick: impl Fn(u64, &Entry) -> bool) -> Vec<Trashed> {
    let mut out = Vec::new();
    for b in trash.iter_mut() {
        let id = b.id;
        let (take, keep): (Vec<Trashed>, Vec<Trashed>) = std::mem::take(&mut b.entries).into_iter().partition(|t| pick(id, &t.entry));
        b.entries = keep;
        out.extend(take);
    }
    trash.retain(|b| !b.entries.is_empty());
    out
}

/// Puts trashed downloads back on the list. One whose id is on the list
/// again is returned instead (its delete should finish).
pub fn restore_into(es: &mut Vec<Entry>, back: Vec<Trashed>) -> (usize, Vec<Trashed>) {
    let mut n = 0;
    let mut clash = Vec::new();
    for t in back {
        if es.iter().any(|e| e.id == t.entry.id) {
            clash.push(t);
            continue;
        }
        let mut e = t.entry;
        // It finished just as it was deleted: the file is complete.
        if e.state != State::Done
            && !e.file.is_empty()
            && Path::new(&e.file).exists()
            && !Path::new(&e.part_path()).exists()
        {
            e.state = State::Done;
            e.error = None;
            if !e.open {
                e.leave_old_cut();
            }
        }
        // The server watcher only looks at the list, so it may have missed it.
        if e.state == State::Queued {
            e.queue_again();
        }
        es.push(e);
        n += 1;
    }
    (n, clash)
}

/// Files on their way out: give them to [`Downloads::delete`].
#[must_use]
pub struct Going {
    pub(super) files: Vec<Trashed>,
    /// The downloads on the list whose files these are: they don't need them.
    pub(super) skip: HashSet<String>,
    /// The ids counted in `removing`.
    pub(super) counted: Vec<String>,
}

/// What [`Downloads::commit`] leaves to do.
pub struct Committed {
    /// Files to delete; `None`: none now.
    pub files: Option<Going>,
    /// Some have progress the server hasn't heard of: they are back on the
    /// list, marked removed, for the next sync.
    pub waits_for_sync: bool,
}

impl Downloads {
    /// Deletes downloads that can come back: off the list now, files later
    /// ([`commit`](Self::commit)). Returns the batch for
    /// [`restore`](Self::restore), and the downloads as they were.
    pub fn trash(&self, ids: &[String]) -> (u64, Vec<Entry>) {
        let batch = self.trash_seq.fetch_add(1, Ordering::SeqCst) + 1;
        // Off the list and into the trash under both locks, so a save sees it
        // in exactly one of them.
        let taken = self
            .with_entries(|es| {
                let taken = take_for_trash(es, ids);
                let Ok(mut t) = self.trash.lock() else {
                    es.extend(taken);
                    return Vec::new();
                };
                if !taken.is_empty() {
                    t.push(TrashBatch {
                        id: batch,
                        entries: taken.iter().cloned().map(|entry| Trashed { entry, extra: Vec::new() }).collect(),
                    });
                }
                taken
            })
            .unwrap_or_default();
        // A running download stops (its part file stays, for Undo).
        for e in &taken {
            self.cancel(&e.id);
        }
        (batch, taken)
    }

    /// Undo of [`trash`](Self::trash). Returns how many came back, and the
    /// ids of those already on the list again: their delete has to finish
    /// (can't happen, as downloading again finishes it first).
    pub fn restore(&self, batch: u64) -> (usize, HashSet<String>) {
        let (n, clash) = self
            .with_entries(|es| {
                let back = self.with_trash(|t| take_from_trash(t, |b, _| b == batch)).unwrap_or_default();
                restore_into(es, back)
            })
            .unwrap_or_default();
        let ids = clash.iter().map(|t| t.entry.id.clone()).collect();
        if !clash.is_empty() {
            self.with_trash(|t| t.push(TrashBatch { id: batch, entries: clash }));
        }
        (n, ids)
    }

    /// Finishes the deletes `pick` chooses (by batch and entry). Ones with
    /// offline progress not yet sent go back on the list marked removed until
    /// it is. A task still stopping deletes its own files once stopped.
    pub fn commit(&self, pick: impl Fn(u64, &Entry) -> bool, quitting: bool) -> Option<Committed> {
        let mut now = Vec::new();
        let mut waiting = false;
        {
            let running = self.running.lock().ok()?;
            self.with_entries(|es| {
                let Ok(mut trash) = self.trash.lock() else { return };
                let taken = take_from_trash(&mut trash, &pick);
                for t in taken {
                    let flag = running.get(&t.entry.id);
                    // Quitting: a task still stopping may never get to delete
                    // its files, so the delete stays in the trash and the next
                    // start finishes it.
                    if quitting && flag.is_some_and(|f| !f.closed.load(Ordering::SeqCst)) {
                        match trash.iter_mut().next() {
                            Some(b) => b.entries.push(t),
                            None => trash.push(TrashBatch { id: 0, entries: vec![t] }),
                        }
                        continue;
                    }
                    // Offline progress not yet sent: back on the list, marked
                    // removed, until it is.
                    if t.entry.pending_sync || t.entry.unplaced {
                        let e = Entry { removed: true, old: None, ..t.entry.clone() };
                        match es.iter().find(|e| e.id == t.entry.id) {
                            None => {
                                es.push(e);
                                waiting = true;
                            }
                            Some(new) if new.user_id != e.user_id || new.server_id != e.server_id => {
                                self.with_others(|others| others.push(e));
                                waiting = true;
                            }
                            Some(_) => {}
                        }
                    }
                    match flag {
                        Some(flag) if !flag.closed.load(Ordering::SeqCst) => {
                            flag.cancel();
                            if let Ok(mut d) = flag.doomed.lock() {
                                d.push(t.entry.clone());
                            }
                            // Files of an earlier run go now.
                            if !t.extra.is_empty() {
                                now.push(Trashed { entry: Entry { id: t.entry.id.clone(), ..Entry::default() }, extra: t.extra });
                            }
                        }
                        Some(flag) => {
                            // Past its last write: its result is for a download
                            // that is gone.
                            flag.gone.store(true, Ordering::SeqCst);
                            now.push(t);
                        }
                        None => now.push(t),
                    }
                }
            });
        }
        Some(Committed { files: self.going(now, HashSet::new()), waits_for_sync: waiting })
    }

    /// Deletes the files of downloads taken off the list (or marked removed)
    /// for good. A download whose task still runs is cancelled, and its files
    /// go once the task has stopped: it may still write some, and Windows
    /// can't delete a file that is open.
    pub fn discard(&self, gone: Vec<Entry>) -> Option<Going> {
        let skip: HashSet<String> = gone.iter().map(|e| e.id.clone()).collect();
        let mut now = Vec::new();
        if let Ok(running) = self.running.lock() {
            for e in gone {
                match running.get(&e.id) {
                    Some(flag) if !flag.closed.load(Ordering::SeqCst) => {
                        flag.cancel();
                        if let Ok(mut d) = flag.doomed.lock() {
                            d.push(e);
                        }
                    }
                    Some(flag) => {
                        flag.gone.store(true, Ordering::SeqCst);
                        now.push(Trashed { entry: e, extra: Vec::new() });
                    }
                    None => now.push(Trashed { entry: e, extra: Vec::new() }),
                }
            }
        }
        self.going(now, skip)
    }

    /// Call with the `running` lock held, so none of these starts before its
    /// files are gone.
    pub(super) fn going(&self, files: Vec<Trashed>, skip: HashSet<String>) -> Option<Going> {
        if files.is_empty() {
            return None;
        }
        let counted: Vec<String> = files.iter().map(|t| t.entry.id.clone()).collect();
        // Downloading one again waits until its old files are gone.
        if let Ok(mut r) = self.removing.lock() {
            for id in &counted {
                *r.entry(id.clone()).or_default() += 1;
            }
        }
        self.leave(&files);
        Some(Going { files, skip, counted })
    }

    /// Deletes these files, on this thread. Save the list afterwards.
    pub fn delete(&self, going: &Going) {
        for t in &going.files {
            // Asked each time: another download may begin meanwhile, with a
            // file in the same folder.
            remove_files(&t.entry, &t.extra, || self.in_use(&going.skip));
            if let Ok(mut l) = self.leaving.lock()
                && let Some(at) = l.iter().position(|e| e.id == t.entry.id && e.file == t.entry.file)
            {
                l.swap_remove(at);
            }
        }
        if let Ok(mut r) = self.removing.lock() {
            for id in &going.counted {
                if let Some(n) = r.get_mut(id) {
                    *n -= 1;
                    if *n == 0 {
                        r.remove(id);
                    }
                }
            }
        }
    }

    /// Bytes of deleted downloads whose files wait out their Undo: still on
    /// disk, and back on the list if it is pressed.
    pub fn trash_bytes(&self) -> u64 {
        self.with_trash(|t| trashed(t).map(Entry::takes).sum()).unwrap_or(0)
    }

    /// The files of deleted downloads that wait out their Undo.
    pub fn trashed_files(&self) -> HashSet<PathBuf> {
        self.with_trash(|t| trashed(t).flat_map(|e| std::iter::once(e).chain(e.old.as_deref())).map(|e| PathBuf::from(&e.file)).collect()).unwrap_or_default()
    }

    /// The deleted downloads whose files are still there: waiting on Undo, on
    /// their task to stop, or being removed. `running`: that lock, held.
    pub(super) fn going_entries(&self, running: &HashMap<String, Arc<RunFlag>>) -> Vec<Entry> {
        let mut all: Vec<Entry> = self.with_trash(|t| trashed(t).cloned().collect()).unwrap_or_default();
        for flag in running.values() {
            if let Ok(d) = flag.doomed.lock() {
                all.extend(d.iter().cloned());
            }
        }
        if let Ok(l) = self.leaving.lock() {
            all.extend(l.iter().cloned());
        }
        all
    }

    /// Notes that these files are being removed, until [`delete`](Self::delete)
    /// is done with them. Call with the `running` lock held.
    pub(super) fn leave(&self, files: &[Trashed]) {
        if let Ok(mut l) = self.leaving.lock() {
            l.extend(files.iter().map(|t| t.entry.clone()));
        }
    }

    /// Ids of the downloads waiting on Undo.
    pub fn trashed_ids(&self) -> HashSet<String> {
        self.with_trash(|t| trashed(t).map(|e| e.id.clone()).collect()).unwrap_or_default()
    }

    /// Files a stopping task wrote for a download deleted meanwhile, so its
    /// delete removes them too. Call with the `running` lock held.
    pub(super) fn attach_written(&self, id: &str, written: &[PathBuf]) {
        if written.is_empty() {
            return;
        }
        self.with_trash(|trash| {
            for t in trash.iter_mut().flat_map(|b| b.entries.iter_mut()).filter(|t| t.entry.id == id) {
                t.extra.extend(written.iter().cloned());
            }
        });
    }

    /// What the list and the trash use (a delete waiting on Undo keeps
    /// its files, and its show's artwork, until it is final).
    pub(super) fn in_use(&self, skip: &HashSet<String>) -> InUse {
        let mut u = self.with_entries(|es| InUse::of(es, skip)).unwrap_or_default();
        self.with_trash(|trash| {
            let parked: Vec<Entry> = trashed(trash).cloned().collect();
            u.extend(InUse::of(&parked, skip));
        });
        u
    }
}

fn trashed(trash: &[TrashBatch]) -> impl Iterator<Item = &Entry> {
    trash.iter().flat_map(|b| &b.entries).map(|t| &t.entry)
}
