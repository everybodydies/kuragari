//! Random steps in random order, with what must always hold checked after each
//! one: a download is started, paused, deleted, taken back, watched and cleaned
//! up while its task is halfway and files of another one are still going.
//!
//! A normal run tries a few hundred orders. For a long one:
//! `PROPTEST_CASES=200000 cargo test --release -p kuragari-core clash`.
//! A failure prints the shortest order of steps that breaks a rule.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use super::*;

const COUNT: WatchedAt =
    WatchedAt { rule: crate::progress::WatchedRule { share: 0.9, at_credits: true }, by_chapters: true };
/// Two episodes of a season, one of a show with the same name (so the same
/// file names), and two versions of a film.
const IDS: [&str; 5] = ["a1", "a2", "b1", "film", "film-4k"];

/// What the video of `id` holds.
fn video(id: &str) -> Vec<u8> {
    format!("the whole of {id}").into_bytes()
}

fn me() -> Account {
    ("server".into(), "me".into())
}

fn iso(at: i64) -> String {
    crate::dates::text(at).unwrap()
}

/// Which downloads a step is about, one bit for each of [`IDS`].
fn ids_of(bits: u8) -> Vec<String> {
    IDS.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0).map(|(_, id)| id.to_string()).collect()
}

/// What is watched, on the server and here: both versions of the film.
fn title_of(id: &str) -> &str {
    if id.starts_with("film") { "film" } else { id }
}

fn show_of(id: &str) -> &'static str {
    match id {
        "a1" | "a2" => "a",
        "b1" => "b",
        "film" => "film",
        _ => "film-4k",
    }
}

#[derive(Debug, Clone)]
enum Step {
    /// The user presses Download.
    Add(usize),
    /// Undo of that.
    TakeBackAdd(usize),
    /// Auto-download queues it.
    AddAuto(usize),
    /// The server has newer files of these, and the user wants them.
    AddNewer(u8),
    Pause(u8),
    Resume(u8),
    /// Delete, with Undo.
    Trash(u8),
    Undo,
    /// The chance for Undo is over.
    Commit,
    /// The files of a delete go, on their own thread.
    DeleteFiles,
    /// Free places in the queue are filled.
    Start,
    /// A task gets one step further. `true`: even if it was just stopped, as
    /// it was past looking.
    Go(usize, bool),
    /// A task breaks off; `true`: because of the server.
    Break(usize, bool),
    /// The server answers again.
    ServerBack,
    /// Signed out, or on cellular.
    HoldAll,
    Quality(bool),
    /// Watched from the file without the server, to the end or halfway.
    Watch(usize, bool),
    /// Watched to the end from the server, which knows.
    Stream(usize),
    /// Offline progress is sent.
    Send,
    /// Watched on another device, or marked unwatched there.
    Elsewhere(usize, bool),
    /// A show or film is watched again from the start, and Undo of that.
    Rewatch(usize),
    UndoRewatch,
    /// The server's word on a show is taken over.
    Hear(usize),
    /// A mark that can be undone begins or ends.
    Hold(usize),
    Release(usize),
    CleanUp(Cleanup),
    /// "Keep the last few": the show has ended and all of it is watched.
    ShowDone(usize),
    /// What was just played or finished no longer counts as just now.
    TimePasses,
    Restart,
}

fn step() -> impl Strategy<Value = Step> {
    let id = 0..IDS.len();
    let some = 1..(1u8 << IDS.len());
    let cleanup = prop_oneof![3 => Just(Cleanup::RightAway), 1 => Just(Cleanup::KeepLast(1))];
    prop_oneof![
        6 => id.clone().prop_map(Step::Add),
        1 => id.clone().prop_map(Step::TakeBackAdd),
        1 => id.clone().prop_map(Step::AddAuto),
        2 => some.clone().prop_map(Step::AddNewer),
        2 => some.clone().prop_map(Step::Pause),
        2 => some.clone().prop_map(Step::Resume),
        3 => some.prop_map(Step::Trash),
        2 => Just(Step::Undo),
        3 => Just(Step::Commit),
        4 => Just(Step::DeleteFiles),
        6 => Just(Step::Start),
        24 => (id.clone(), any::<bool>()).prop_map(|(i, late)| Step::Go(i, late)),
        1 => (id.clone(), any::<bool>()).prop_map(|(i, server)| Step::Break(i, server)),
        1 => Just(Step::ServerBack),
        1 => Just(Step::HoldAll),
        1 => any::<bool>().prop_map(Step::Quality),
        4 => (id.clone(), any::<bool>()).prop_map(|(i, end)| Step::Watch(i, end)),
        1 => id.clone().prop_map(Step::Stream),
        1 => Just(Step::Send),
        2 => (id.clone(), any::<bool>()).prop_map(|(i, played)| Step::Elsewhere(i, played)),
        1 => id.clone().prop_map(Step::Rewatch),
        1 => Just(Step::UndoRewatch),
        2 => id.clone().prop_map(Step::Hear),
        1 => id.clone().prop_map(Step::Hold),
        1 => id.clone().prop_map(Step::Release),
        3 => cleanup.prop_map(Step::CleanUp),
        1 => id.prop_map(Step::ShowDone),
        1 => Just(Step::TimePasses),
        1 => Just(Step::Restart),
    ]
}

/// How far a task is: what [`prepare`], [`fetch`] and [`complete`] do, cut
/// where something else can come in between.
#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    Asking,
    Naming,
    Pictures,
    Subtitles,
    Details,
    Half,
    Rest,
    Whole,
    Closing,
    Ending,
}

struct Task {
    id: String,
    flag: Arc<RunFlag>,
    at: At,
    /// What the server said when it began.
    item: Item,
    file: PathBuf,
    quality: u32,
    written: Vec<PathBuf>,
    result: Option<Result<(), RunError>>,
    deleted: bool,
    /// It went on once after it was stopped.
    late: bool,
    progress: Option<fetch::Progress>,
}

struct World {
    rt: tokio::runtime::Runtime,
    list: Downloads,
    root: tempfile::TempDir,
    limits: Limits,
    tasks: Vec<Task>,
    going: Vec<Going>,
    batches: Vec<u64>,
    held: Vec<&'static str>,
    clock: i64,
    server: BTreeMap<String, jellyfin::UserData>,
    /// Watched to the end without the server, which hasn't been told.
    unsent: BTreeSet<String>,
    /// Asked for by the user, and not seen to the end since.
    to_see: BTreeSet<String>,
    /// Downloads watched to the end, and nothing said otherwise since.
    seen: BTreeSet<String>,
    /// What the last rewatch changed, while it can be undone.
    rewatch: Vec<(Before, bool)>,
}

impl World {
    fn new() -> Self {
        World {
            rt: tokio::runtime::Builder::new_current_thread().build().unwrap(),
            list: Downloads::default(),
            root: tempfile::tempdir().unwrap(),
            limits: Limits { space: None, at_once: 2, quality: 0 },
            tasks: Vec::new(),
            going: Vec::new(),
            batches: Vec::new(),
            held: Vec::new(),
            clock: 1_700_000_000,
            server: BTreeMap::new(),
            unsent: BTreeSet::new(),
            to_see: BTreeSet::new(),
            seen: BTreeSet::new(),
            rewatch: Vec::new(),
        }
    }

    fn item(&self, id: &str) -> Item {
        let user_data = Some(self.server.get(title_of(id)).cloned().unwrap_or_default());
        if id.starts_with("film") {
            let media_sources = ["film", "film-4k"].map(|id| MediaSource { id: id.into(), ..MediaSource::default() }).into();
            return Item { id: id.into(), name: "Film".into(), kind: ItemKind::Movie, user_data, media_sources, ..Item::default() };
        }
        Item {
            id: id.into(),
            name: "Episode".into(),
            kind: ItemKind::Episode,
            series_id: Some(show_of(id).into()),
            series_name: Some("Show".into()),
            parent_index_number: Some(1),
            index_number: Some(if id == "a2" { 2 } else { 1 }),
            user_data,
            ..Item::default()
        }
    }

    fn entry(&self, id: &str) -> Option<Entry> {
        self.list.with_entries(|es| es.iter().find(|e| e.id == id && !e.removed).cloned()).flatten()
    }

    fn trashed(&self) -> Vec<Entry> {
        self.list.with_trash(|t| t.iter().flat_map(|b| &b.entries).map(|t| t.entry.clone()).collect()).unwrap()
    }

    fn commit(&mut self, pick: impl Fn(u64, &Entry) -> bool, quitting: bool) {
        self.going.extend(self.list.commit(pick, quitting).and_then(|c| c.files));
    }

    fn discard(&mut self, gone: Vec<Entry>) {
        self.going.extend(self.list.discard(gone));
        self.list.with_entries(drop_removed);
    }

    fn delete_files(&mut self) {
        for going in std::mem::take(&mut self.going) {
            self.list.delete(&going);
        }
    }

    fn start(&mut self) {
        for (id, flag) in self.list.start_next(&me(), &self.limits, || true).unwrap() {
            let item = Item { id: id.clone(), ..Item::default() };
            let quality = self.limits.quality;
            let (file, written) = Default::default();
            self.tasks.push(Task { id, flag, at: At::Asking, item, file, quality, written, result: None, deleted: false, late: false, progress: None });
        }
    }

    /// One step of the task `n`. Whether there is one.
    fn go(&mut self, n: usize, late: bool) -> bool {
        if self.tasks.is_empty() {
            return false;
        }
        let n = n % self.tasks.len();
        let list = &self.list;
        let now = self.item(&self.tasks[n].id);
        let t = &mut self.tasks[n];
        let id = t.id.clone();
        let stopped = t.flag.is_cancelled();
        let write = |path: &Path, what: &[u8]| {
            let written = std::fs::write(path, what);
            // One deleted for good doesn't need its folder any more.
            assert!(written.is_ok() || stopped, "{id} can't write {}: {written:?}", path.display());
        };
        if t.flag.is_cancelled() && !matches!(t.at, At::Closing | At::Ending) && !(late && !std::mem::replace(&mut t.late, true)) {
            t.result = Some(Err(RunError::Cancelled));
            t.at = At::Closing;
        }
        let base = || base_of(&t.file).display().to_string();
        t.at = match t.at {
            At::Asking => {
                (t.item, t.progress) = (now, list.progress_of(&id));
                At::Naming
            }
            At::Naming => 'naming: {
                let Some(named) = list.choose_file(&id, self.root.path(), &t.item, "mkv", t.quality, &id) else {
                    assert!(stopped);
                    t.result = Some(Err(RunError::Cancelled));
                    break 'naming At::Closing;
                };
                if !named.stale.is_empty() {
                    for old in &named.stale {
                        let _ = std::fs::remove_file(old);
                    }
                    list.with_own(&id, |e| e.bytes = 0);
                }
                t.file = named.file;
                if named.whole && !part_of(&t.file).exists() && t.file.exists() {
                    list.with_own(&id, |e| e.bytes = file_len(&e.file).unwrap());
                    t.result = Some(Ok(()));
                    At::Closing
                } else {
                    t.written.push(t.file.clone());
                    std::fs::create_dir_all(t.file.parent().unwrap()).unwrap();
                    At::Pictures
                }
            }
            At::Pictures => {
                let thumb = PathBuf::from(format!("{}.jpg", base()));
                t.written.push(thumb.clone());
                write(&thumb, b"thumb");
                list.with_own(&id, |e| e.thumb = Some(thumb.display().to_string()));
                let poster = art_dir(&t.item, &t.file).unwrap().join("poster.jpg");
                if !poster.exists() {
                    write(&poster, b"poster");
                }
                At::Subtitles
            }
            At::Subtitles => {
                let sub = PathBuf::from(format!("{}.en.3.srt", base()));
                t.written.push(sub.clone());
                write(&sub, b"sub");
                let saved = LocalSub { path: sub.display().to_string(), index: 3, ..LocalSub::default() };
                list.with_own(&id, |e| {
                    if e.subtitles.iter().all(|s| s.path != saved.path) {
                        e.subtitles.push(saved);
                    }
                });
                At::Details
            }
            At::Details => {
                let subtitles = vec![LocalSub { path: format!("{}.en.3.srt", base()), index: 3, ..LocalSub::default() }];
                self.rt.block_on(remove_old_subtitles(list, &id, &subtitles));
                let ready = Ready {
                    item: t.item.clone(),
                    file: t.file.clone(),
                    quality: t.quality,
                    source: MediaSource { id: id.clone(), ..MediaSource::default() },
                    subtitles,
                    more_audio: Vec::new(),
                    segments: Vec::new(),
                    thumb: Some(format!("{}.jpg", base())),
                    total: Some(video(&id).len() as u64),
                    progress: t.progress.take(),
                };
                list.note_ready(&id, ready, Some(me()));
                t.written.push(part_of(&t.file));
                At::Half
            }
            At::Half => {
                write(&part_of(&t.file), &video(&id)[..5]);
                list.with_own(&id, |e| e.bytes = 5);
                At::Rest
            }
            At::Rest => {
                write(&part_of(&t.file), &video(&id));
                At::Whole
            }
            At::Whole => {
                let job = Fetch::of(&Entry { file: t.file.display().to_string(), media_source: Some(MediaSource::default()), ..Entry::default() });
                t.result = Some(self.rt.block_on(complete(list, &id, &job.unwrap())));
                assert!(stopped || matches!(t.result, Some(Ok(()))), "{id} couldn't get its name: {:?}", t.result);
                At::Closing
            }
            At::Closing => {
                if let Some(going) = list.close(&id, &t.flag, &t.written) {
                    list.delete(&going);
                    t.deleted = true;
                }
                At::Ending
            }
            At::Ending => {
                let t = self.tasks.remove(n);
                let _ = list.ended(&id, &t.flag, t.result.unwrap(), t.deleted);
                return true;
            }
        };
        true
    }

    fn step(&mut self, step: &Step) {
        self.clock += 10;
        let now = self.clock;
        match step {
            Step::Add(i) => {
                let id = IDS[*i];
                if self.trashed().iter().any(|e| e.id == id) {
                    self.commit(|_, e| e.id == id, false);
                    self.to_see.remove(id);
                }
                // By its page, a film comes with an id and a name only.
                let item = if id.starts_with("film") { Item { id: id.into(), name: "Film".into(), ..Item::default() } } else { self.item(id) };
                if self.list.add(&[item], &me(), now) > 0 {
                    // One deleted under its other version comes back as that.
                    let id = self.list.with_entries(|es| position_of(es, id).map(|i| es[i].id.clone())).flatten().unwrap();
                    self.seen.remove(&id);
                    self.to_see.insert(id);
                }
            }
            Step::TakeBackAdd(i) => {
                let gone = self.list.remove(&[IDS[*i].to_string()]);
                self.to_see.remove(IDS[*i]);
                self.discard(gone);
            }
            Step::AddAuto(i) => {
                let item = self.item(IDS[*i]);
                let played_here = self.list.with_entries(|es| es.iter().any(|e| e.id == item.id && e.played)).unwrap();
                if !item.played() && !played_here && !self.list.is_held(show_of(&item.id), &me()) {
                    let parked = self.list.trashed_ids();
                    self.list.with_entries(|es| add_synced(es, &[&item], false, &parked, &me(), now));
                }
            }
            Step::AddNewer(bits) => {
                let ids = ids_of(*bits);
                self.list.with_entries(|es| {
                    for e in es.iter_mut().filter(|e| ids.contains(&e.id) && e.state == State::Done) {
                        e.newer = Some(Newer { source: e.id.clone(), bytes: 9, same_cut: true, since: 0 });
                    }
                });
                self.going.extend(self.list.download_again(&ids, &me(), &self.limits, self.clock).files);
            }
            Step::Pause(ids) => self.list.pause(&ids_of(*ids)),
            Step::Resume(ids) => self.list.resume(&ids_of(*ids)),
            Step::Trash(ids) => {
                let (batch, taken) = self.list.trash(&ids_of(*ids));
                if !taken.is_empty() {
                    self.batches.push(batch);
                }
            }
            Step::Undo => {
                if let Some(batch) = self.batches.pop() {
                    let (_, clash) = self.list.restore(batch);
                    assert!(clash.is_empty(), "{clash:?} was on the list and in the trash");
                }
            }
            Step::Commit => {
                if !self.batches.is_empty() {
                    let batch = self.batches.remove(0);
                    let gone: Vec<String> =
                        self.list.with_trash(|t| t.iter().filter(|b| b.id == batch).flat_map(|b| &b.entries).map(|t| t.entry.id.clone()).collect()).unwrap();
                    self.to_see.retain(|id| !gone.contains(id));
                    self.commit(|b, _| b == batch, false);
                }
            }
            Step::DeleteFiles => {
                self.going.extend(self.list.let_go(|e| self.list.plays(e)));
                self.delete_files();
            }
            Step::Start => self.start(),
            Step::Go(n, late) => {
                self.go(*n, *late);
            }
            Step::Break(n, server) => {
                if !self.tasks.is_empty() {
                    let n = n % self.tasks.len();
                    let t = &mut self.tasks[n];
                    if !matches!(t.at, At::Closing | At::Ending) {
                        let why = "it broke".to_string();
                        t.result = Some(Err(if *server { RunError::BrokeOff(why) } else { RunError::Failed(why) }));
                        t.at = At::Closing;
                    }
                }
            }
            Step::ServerBack => {
                self.list.with_entries(|es| server_answered(es, true, |_| true, Instant::now(), false));
            }
            Step::HoldAll => self.list.hold_running(),
            Step::Quality(convert) => self.limits.quality = if *convert { 8 } else { 0 },
            Step::Watch(i, end) => {
                let id = IDS[*i];
                if self.entry(id).is_some_and(|e| e.playback("p".into()).is_some()) {
                    self.list.note_progress(id, 500, *end, true, iso(now));
                    self.list.with_entry(id, |e| e.live = Live::No);
                    if *end {
                        self.list.finished_now(id);
                        self.unsent.insert(title_of(id).into());
                        self.saw(id);
                    }
                }
            }
            Step::Stream(i) => {
                let id = IDS[*i];
                self.server.insert(title_of(id).into(), jellyfin::UserData { played: true, last_played_date: Some(iso(now)), ..Default::default() });
                self.list.finished_now(id);
                self.saw(id);
                // It can be downloaded as another version.
                let of = self.list.with_entries(|es| position_of(es, id).map(|i| es[i].id.clone())).unwrap();
                if self.list.note_progress(id, 0, true, false, iso(now)) {
                    self.seen.insert(of.unwrap_or(id.into()));
                }
            }
            Step::Send => {
                // As in `send_progress`.
                let sent: Vec<(String, bool, i64)> = self
                    .list
                    .with_entries(|es| {
                        let due = es.iter_mut().filter(|e| e.waits_for_sync(Instant::now()) && !self.list.keeps_still(e));
                        due.map(|e| {
                            e.pending_sync = false;
                            (e.id.clone(), e.played, e.position_ticks)
                        })
                        .collect()
                    })
                    .unwrap();
                self.list.with_entries(drop_removed);
                for (id, played, ticks) in sent {
                    let on_server = self.server.entry(title_of(&id).into()).or_default();
                    on_server.played |= played;
                    on_server.playback_position_ticks = ticks;
                    on_server.last_played_date = Some(iso(now));
                    if played {
                        self.unsent.remove(title_of(&id));
                    }
                }
            }
            Step::Elsewhere(i, played) => {
                let last_played_date = Some(iso(now));
                let data = jellyfin::UserData { played: *played, last_played_date, ..Default::default() };
                self.server.insert(title_of(IDS[*i]).into(), data);
                self.seen.retain(|id| title_of(id) != title_of(IDS[*i]));
                if *played {
                    self.saw(IDS[*i]);
                }
            }
            Step::Rewatch(i) => {
                let title = title_of(IDS[*i]);
                let ids: Vec<String> = IDS.iter().filter(|id| title_of(id) == title).map(|id| id.to_string()).collect();
                self.server.insert(title.into(), jellyfin::UserData::default());
                self.list.forget_finished_now();
                let was = self.list.unwatch(&ids, &me());
                self.seen.retain(|id| title_of(id) != title);
                self.unsent.remove(title);
                self.rewatch.clear();
                for before in was {
                    let news = self.entry(&before.id).is_some() && self.to_see.insert(before.id.clone());
                    self.rewatch.push((before, news));
                }
            }
            Step::UndoRewatch => {
                for (before, news) in std::mem::take(&mut self.rewatch) {
                    let title = title_of(&before.id).to_string();
                    self.list.with_own(&before.id, |e| before.put_back(e));
                    if before.pending_sync && before.watched.is_some() && self.entry(&before.id).is_some_and(|e| e.pending_sync && e.played) {
                        self.unsent.insert(title);
                    }
                    if news {
                        self.to_see.remove(&before.id);
                    }
                }
            }
            Step::Hear(i) => {
                let show = show_of(IDS[*i]);
                let episodes: Vec<Item> = IDS.iter().filter(|id| show_of(id) == show).map(|id| self.item(id)).collect();
                self.list.note_watched(&me(), show, &episodes, COUNT);
            }
            Step::Hold(i) => {
                let show = show_of(IDS[*i]);
                self.list.hold(&[show.into()]);
                self.held.push(show);
            }
            Step::Release(i) => {
                if !self.held.is_empty() {
                    let show = self.held.remove(i % self.held.len());
                    self.list.release(&[show.into()]);
                }
            }
            Step::CleanUp(cleanup) => {
                let (gone, _) = self.list.clean_up(now, |_| *cleanup, || false);
                for e in &gone {
                    assert!(!self.held.contains(&show_of(&e.id)), "{} went while its mark could be undone", e.id);
                }
                self.not_unseen(&gone);
                self.discard(gone);
            }
            Step::ShowDone(i) => {
                let show = show_of(IDS[*i]);
                if let Some(ids) = self.list.with_entries(|es| seen_show(es, &me(), show)).unwrap() {
                    let gone = self.list.remove(&ids);
                    self.not_unseen(&gone);
                    self.discard(gone);
                }
            }
            Step::TimePasses => *self.list.recent.lock().unwrap() = Default::default(),
            Step::Restart => self.restart(),
        }
    }

    fn saw(&mut self, id: &str) {
        self.to_see.retain(|t| title_of(t) != title_of(id));
    }

    fn not_unseen(&self, gone: &[Entry]) {
        for e in gone {
            assert!(!self.to_see.contains(&e.id), "{} was deleted as watched, but it was asked for and not seen since", e.id);
        }
    }

    fn restart(&mut self) {
        // Quitting ends the chance for Undo, and the files of deletes go.
        for e in self.trashed() {
            self.to_see.remove(&e.id);
        }
        self.commit(|_, _| true, true);
        self.delete_files();
        // A download deleted for good while it runs has a moment to stop.
        while let Some(n) = self.tasks.iter().position(|t| t.at == At::Ending || t.flag.is_cancelled()) {
            self.go(n, false);
        }
        let (list, trash) = self.list.saved().unwrap();
        self.tasks.clear();
        self.held.clear();
        self.batches.clear();
        let (mut entries, unreadable) = parse_list(list).unwrap();
        let shared = carry_on(&mut entries, file_len);
        assert!(shared.is_empty(), "{shared:?} held several downloads");
        self.list = Downloads::new((entries, unreadable), Default::default());
        self.list.with_trash(|t| *t = serde_json::from_value(trash).unwrap());
        self.commit(|_, _| true, false);
        self.delete_files();
    }

    /// What holds at any moment.
    fn check(&self) {
        let all = self.list.with_entries(|es| es.clone()).unwrap();
        let listed: Vec<&Entry> = all.iter().filter(|e| !e.removed).collect();
        let trashed = self.trashed();
        let mut ids = BTreeSet::new();
        let mut files = BTreeSet::new();
        for e in all.iter().filter(|e| !e.removed).chain(&trashed) {
            assert!(ids.insert(&e.id), "{} is there twice", e.id);
            assert!(e.file.is_empty() || files.insert(&e.file), "two downloads have {}", e.file);
            if let Some(old) = &e.old {
                assert!(files.insert(&old.file), "two downloads have {}", old.file);
                assert!(e.playback("p".into()).is_some(), "{} doesn't play while its newer file downloads", e.id);
                assert_eq!(std::fs::read(&old.file).unwrap(), video(&e.id), "the old copy of {} is something else", e.id);
                assert!(old.thumb.iter().chain(old.subtitles.iter().map(|s| &s.path)).all(|p| Path::new(p).exists()), "{} lost what is beside its old copy", e.id);
            }
            if e.state == State::Done {
                assert!(Path::new(&e.file).exists(), "the file of {} is gone", e.id);
                assert_eq!(std::fs::read(&e.file).unwrap(), video(&e.id), "{} plays something else", e.id);
                assert_eq!(e.bytes, video(&e.id).len() as u64, "the size of {}", e.id);
                assert!(e.thumb.as_ref().is_some_and(|t| Path::new(t).exists()), "the picture of {} is gone", e.id);
                assert!(e.subtitles.iter().all(|s| Path::new(&s.path).exists()), "the subtitles of {} are gone", e.id);
                assert!(art_dir(&e.item, Path::new(&e.file)).unwrap().join("poster.jpg").exists(), "the poster of {} is gone", e.id);
            }
        }
        let live = |id: &str| self.tasks.iter().any(|t| t.id == id && !t.flag.is_cancelled());
        for e in &listed {
            assert!(e.state != State::Downloading || live(&e.id), "{} says it downloads, but nothing does", e.id);
        }
        let mut running = BTreeSet::new();
        for t in &self.tasks {
            assert!(running.insert(&t.id), "{} is downloaded twice at once", t.id);
            let on_list = listed.iter().find(|e| e.id == t.id);
            assert!(
                t.at == At::Ending || t.flag.is_cancelled() || on_list.is_some_and(|e| e.state == State::Downloading),
                "{} downloads, but the list says {:?}",
                t.id,
                on_list.map(|e| e.state)
            );
        }
        for id in &self.unsent {
            let kept = all.iter().chain(&trashed).any(|e| title_of(&e.id) == id && e.pending_sync && e.played);
            assert!(kept, "{id} was watched offline, and the server will never hear of it");
        }
        for e in &listed {
            assert!(e.played || !self.seen.contains(&e.id), "{} was watched, and its download has forgotten it", e.id);
        }
        for id in &self.to_see {
            assert!(ids.contains(id), "{id} was asked for and is gone");
        }
    }

    /// Lets everything come to rest. Nothing may be stuck or left behind.
    fn settle(&mut self) {
        for show in std::mem::take(&mut self.held) {
            self.list.release(&[show.into()]);
        }
        for e in self.trashed() {
            self.to_see.remove(&e.id);
        }
        self.commit(|_, _| true, false);
        self.delete_files();
        for _ in 0..4 {
            self.list.resume(&ids_of(!0));
            self.list.with_entries(|es| server_answered(es, true, |_| true, Instant::now(), false));
            self.start();
            while self.go(0, false) {}
        }
        self.going.extend(self.list.let_go(|_| false));
        self.delete_files();
        self.step(&Step::Send);
        self.check();
        let list = self.list.with_entries(|es| es.clone()).unwrap();
        let mut known = BTreeSet::new();
        for e in &list {
            assert_eq!(e.state, State::Done, "{} never finishes", e.id);
            known.insert(PathBuf::from(&e.file));
            known.extend(e.subtitles.iter().map(|s| PathBuf::from(&s.path)));
            known.extend(e.thumb.iter().map(PathBuf::from));
            known.insert(art_dir(&e.item, Path::new(&e.file)).unwrap().join("poster.jpg"));
        }
        let mut there = BTreeSet::new();
        files_in(self.root.path(), &mut there);
        assert_eq!(there.difference(&known).collect::<Vec<_>>(), Vec::<&PathBuf>::new(), "files nobody knows of");
    }
}

fn files_in(dir: &Path, out: &mut BTreeSet<PathBuf>) {
    for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if path.is_dir() { files_in(&path, out) } else { out.insert(path); }
    }
}

fn run(steps: &[Step]) {
    let mut w = World::new();
    for s in steps {
        w.step(s);
        w.check();
    }
    w.settle();
}

proptest! {
    #![proptest_config(ProptestConfig { max_shrink_iters: 20_000, ..ProptestConfig::default() })]

    #[test]
    fn whatever_order_downloads_change_in_the_rules_hold(steps in proptest::collection::vec(step(), 1..60)) {
        run(&steps);
    }
}

/// All steps of a task that isn't disturbed.
fn whole_task() -> Vec<Step> {
    vec![Step::Go(0, false); 11]
}

/// The shortest orders that broke a rule once.
mod once_broken {
    use super::*;

    #[test]
    fn a_folder_another_download_is_about_to_use_stays() {
        let mut steps = vec![Step::Add(0), Step::Start];
        steps.extend(whole_task());
        // The next episode has its name and its folder, and nothing in it yet.
        steps.extend([Step::Add(1), Step::Start, Step::Go(0, false), Step::Go(0, false)]);
        // The first one goes, which leaves that folder empty.
        steps.extend([Step::Stream(0), Step::CleanUp(Cleanup::RightAway), Step::DeleteFiles, Step::Go(0, false)]);
        run(&steps);
    }

    #[test]
    fn a_poster_another_download_counts_on_stays() {
        let mut steps = vec![Step::Add(0), Step::Start];
        steps.extend(whole_task());
        steps.extend([Step::Add(1), Step::Start]);
        // Deleting is decided first, then the next one finds the poster there.
        steps.extend([Step::Stream(0), Step::CleanUp(Cleanup::RightAway)]);
        steps.extend([Step::Go(0, false), Step::Go(0, false), Step::Go(0, false), Step::DeleteFiles]);
        steps.extend(whole_task());
        run(&steps);
    }

    #[test]
    fn what_was_watched_while_a_download_got_ready_counts() {
        run(&[Step::Add(3), Step::Start, Step::Go(0, false), Step::Stream(3)]);
    }

    /// The server is asked, then the show is started over.
    #[test]
    fn a_rewatch_while_a_download_got_ready_counts() {
        let mut steps = vec![Step::Elsewhere(2, true), Step::Add(2), Step::Start, Step::Go(0, false), Step::Rewatch(2)];
        steps.extend(vec![Step::Go(0, false); 4]);
        steps.push(Step::ShowDone(2));
        run(&steps);
        steps.swap(0, 1);
        run(&steps);

        let mut w = World::new();
        w.list.add(&[w.item("b1")], &me(), w.clock);
        w.start();
        w.step(&Step::Elsewhere(2, true));
        w.go(0, false);
        w.step(&Step::Rewatch(2));
        while w.tasks.iter().any(|t| t.at != At::Half) {
            w.go(0, false);
        }
        let e = w.entry("b1").unwrap();
        assert!(!e.played && !e.item.played(), "seeing it from now on is news");
    }

    #[test]
    fn a_watched_show_queued_again_is_not_done() {
        run(&[Step::Elsewhere(1, true), Step::Add(1), Step::Hear(0), Step::ShowDone(0)]);
        // Watched offline and deleted, but the server doesn't know yet.
        let mut steps = vec![Step::Add(0), Step::Start];
        steps.extend(whole_task());
        steps.extend([Step::Watch(0, true), Step::CleanUp(Cleanup::RightAway), Step::Add(0), Step::ShowDone(0)]);
        run(&steps);
    }

    #[test]
    fn another_quality_leaves_no_picture_behind() {
        let go = |n, late| Step::Go(n, late);
        run(&[
            Step::Add(2),
            Step::Add(0),
            Step::Start,
            go(0, false),
            go(0, false),
            go(1, false),
            go(1, false),
            go(1, false),
            Step::Quality(true),
            Step::Pause(0b111),
            Step::Trash(0b100),
        ]);
    }

    #[test]
    fn undo_of_a_delete_at_the_last_moment_gives_the_whole_file() {
        let mut steps = vec![Step::Add(2), Step::Start];
        steps.extend(vec![Step::Go(0, false); 7]);
        steps.extend([Step::Trash(0b100), Step::Go(0, true), Step::Undo]);
        run(&steps);
    }

    #[test]
    fn a_download_asked_for_again_before_its_files_went_is_whole() {
        let mut steps = vec![Step::Add(2), Step::Start];
        steps.extend(whole_task());
        steps.extend([Step::Watch(2, false), Step::Trash(0b100), Step::Add(2)]);
        run(&steps);
    }

    #[test]
    fn what_was_watched_while_undo_was_offered_counts() {
        run(&[Step::Add(4), Step::Trash(0b10000), Step::Stream(4), Step::Undo]);
        // Of the two versions deleted, the one that was watched.
        run(&[Step::AddAuto(3), Step::Trash(0b01000), Step::Add(4), Step::Trash(0b10000), Step::Stream(4), Step::Undo]);
    }

    /// A download is deleted and asked for again before its task has stopped,
    /// and another one takes the file name meanwhile.
    #[test]
    fn a_stopping_task_leaves_the_next_download_of_the_same_alone() {
        let mut steps = vec![Step::AddAuto(2), Step::Start, Step::Add(0)];
        steps.extend(vec![Step::Go(0, false); 4]);
        steps.extend([Step::Trash(0b110), Step::Start, Step::Add(2), Step::Go(1, false), Step::Go(1, false), Step::Go(2, true)]);
        run(&steps);
    }

    /// Deleted, asked for and deleted again, all before the task has stopped.
    #[test]
    fn a_download_deleted_twice_while_it_stops_leaves_nothing() {
        let mut steps = vec![Step::Add(0), Step::Start];
        // Half of it is there, from an earlier try.
        steps.extend(vec![Step::Go(0, false); 6]);
        steps.extend([Step::Pause(1), Step::Go(0, false), Step::Go(0, false), Step::Go(0, false), Step::Resume(1), Step::Start]);
        steps.extend([Step::Trash(1), Step::Commit, Step::Add(0), Step::Trash(1), Step::Commit]);
        run(&steps);
    }
}

#[test]
fn nothing_starts_in_the_middle_of_a_pause() {
    let list = Downloads::default();
    list.add(&[Item { id: "a".into(), ..Item::default() }], &me(), 1);
    std::thread::scope(|s| {
        // The pause gets as far as the list, which is busy.
        let blocked = list.with_entries(|_| {
            s.spawn(|| list.pause(&["a".into()]));
            // Until it is through, nothing may start.
            let mut blocked = 0;
            for _ in 0..1000 {
                std::thread::sleep(Duration::from_millis(5));
                blocked = if list.running.try_lock().is_err() { blocked + 1 } else { 0 };
                if blocked == 3 {
                    break;
                }
            }
            blocked
        });
        assert_eq!(blocked, Some(3), "a download could start in the middle of a pause");
    });
    assert_eq!(list.with_own("a", |e| e.state), Some(State::Paused));
}

#[test]
fn a_finished_shows_question_leaves_out_what_is_to_be_seen_again() {
    let w = World::new();
    let entry = |id: &str, again| Entry { id: id.into(), item: w.item(id), state: State::Done, played: true, again, total: Some(10), ..Entry::default() };
    assert_eq!(watched_downloads(&[entry("a1", false), entry("a2", true)], &me(), "a", &[]), (vec!["a1".to_string()], 10));
}

#[test]
fn a_whole_file_stays_whatever_version_new_ones_get() {
    let w = World::new();
    let file = w.root.path().join("Movies/Film/Film.mkv");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, video("film")).unwrap();
    let source = Some(MediaSource { id: "one".into(), ..MediaSource::default() });
    let e = Entry { id: "film".into(), item: w.item("film"), file: file.display().to_string(), media_source: source, ..Entry::default() };
    w.list.with_entries(|es| es.push(e));
    let named = w.list.choose_file("film", w.root.path(), &w.item("film"), "mkv", 8, "two").unwrap();
    assert!(named.whole && named.stale.is_empty());
    assert_eq!(named.file, file);
}

#[test]
fn another_quality_goes_to_the_folder_downloads_go_to_now() {
    let w = World::new();
    let old = tempfile::tempdir().unwrap();
    let file = old.path().join("Movies/Film/Film.mkv").display().to_string();
    let e = Entry { id: "film".into(), item: w.item("film"), file, ..Entry::default() };
    w.list.with_entries(|es| es.push(e));
    let named = w.list.choose_file("film", w.root.path(), &w.item("film"), "mkv", 8, "film").unwrap();
    assert!(named.file.starts_with(w.root.path()), "{}", named.file.display());
}

#[test]
fn a_report_the_server_took_counts_for_one_just_deleted() {
    let w = World::new();
    let e = Entry { id: "a1".into(), item: w.item("a1"), state: State::Done, ..Entry::default() };
    w.list.with_entries(|es| es.push(e));
    w.list.trash(&["a1".into()]);
    assert!(w.list.note_progress("a1", 700, false, true, iso(w.clock)));
    assert_eq!(w.list.with_played("a1", |e| e.take_report(700)), Some(true));
    assert!(!w.trashed()[0].pending_sync);
}

/// Two episodes of a season go, decided one after the other.
#[test]
fn deletes_that_overlap_leave_no_empty_folder() {
    let w = World::new();
    let season = w.root.path().join("Shows/Show/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    for id in ["a1", "a2"] {
        let file = season.join(format!("{id}.mkv"));
        std::fs::write(&file, video(id)).unwrap();
        let e = Entry { id: id.into(), item: w.item(id), file: file.display().to_string(), state: State::Done, ..Entry::default() };
        w.list.with_entries(|es| es.push(e));
    }
    let first = w.list.discard(w.list.remove(&["a1".into()])).unwrap();
    let second = w.list.discard(w.list.remove(&["a2".into()])).unwrap();
    w.list.delete(&second);
    w.list.delete(&first);
    assert!(!w.root.path().join("Shows").exists());
}
