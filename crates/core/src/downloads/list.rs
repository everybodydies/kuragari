//! The list of downloads: what an entry holds and how the list is read.

use super::*;

/// How the error of a finished download whose file is gone starts.
const MISSING: &str = "The file is missing";

/// A file's size on disk; `None`: it isn't there.
pub fn file_len(file: &str) -> Option<u64> {
    std::fs::metadata(file).ok().filter(|m| m.is_file()).map(|m| m.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Queued,
    Downloading,
    Paused,
    Done,
    Failed,
    /// A state this build doesn't know (saved by a newer one); treated as
    /// paused when the list loads.
    #[serde(other)]
    Unknown,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Queued => "queued",
            State::Downloading => "downloading",
            State::Paused | State::Unknown => "paused",
            State::Done => "done",
            State::Failed => "failed",
        }
    }
}

/// A subtitle file saved next to the video.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalSub {
    pub path: String,
    pub title: String,
    pub language: Option<String>,
    pub index: i32,
}

/// An intro / credits marker kept for offline playback.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSegment {
    pub kind: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Jellyfin item id (a movie or an episode).
    pub id: String,
    pub item: Item,
    pub state: State,
    pub error: Option<String>,
    /// It failed because of the server or the connection, so it starts again
    /// by itself once the server is back.
    pub server_fault: bool,
    /// Absolute path of the finished file (`.part` while downloading).
    pub file: String,
    pub bytes: u64,
    pub total: Option<u64>,
    /// Mbit/s of a transcoded download, 0 for the original file.
    pub quality: u32,
    pub media_source: Option<MediaSource>,
    pub subtitles: Vec<LocalSub>,
    /// Languages a conversion left out, each in a file of its own.
    pub more_audio: Vec<MoreAudio>,
    pub segments: Vec<SavedSegment>,
    /// Unix seconds when the server was last asked for `segments`.
    pub markers_asked: i64,
    /// Seconds from then until it is asked again.
    pub markers_wait: i64,
    /// Its opening and ending, `None` until they were found out.
    pub songs: Option<crate::songs::Heard>,
    /// Unix seconds when they were last looked for.
    pub songs_asked: i64,
    /// Seconds from then until they are looked for again.
    pub songs_wait: i64,
    pub thumb: Option<String>,
    /// Unix seconds.
    pub added: i64,
    /// Latest known resume point and watched state, local or from the server.
    pub position_ticks: i64,
    pub played: bool,
    pub last_played: Option<String>,
    /// When it was last watched on any device, as the server said last.
    pub played_there: Option<String>,
    /// Progress made here that the server hasn't confirmed.
    pub pending_sync: bool,
    /// What the server had when the progress that waits (`pending_sync`) was
    /// begun, as far as known here: whether another device got further since.
    pub begun_from: Option<LeftAt>,
    /// Progress made here when the server had nothing to keep it with: its
    /// file was gone. Sent once the title turns up under a new id.
    pub unplaced: bool,
    /// The server has another file for it now.
    pub newer: Option<Newer>,
    /// The ids its title had on the server before; see [`Downloads::look_for_newer`].
    pub old_ids: Vec<String>,
    /// Versions that were beside its own before it had a new id: no newer
    /// files.
    pub beside: Vec<String>,
    /// The version to download, when that isn't the one picked.
    pub version: Option<String>,
    /// On its way in place of an older file, by [`Downloads::replace_next`].
    pub replacing: bool,
    /// The copy of an older file, while this one gets its newer file: it plays until
    /// that is there, and then goes ([`Downloads::let_go`]).
    pub old: Option<Box<Entry>>,
    /// Watched and deleted ("Delete after watching"), or never downloaded but
    /// streamed ([`Downloads::keep_streamed`]); kept only until the progress
    /// is synced.
    pub removed: bool,
    /// Unix seconds when it was first seen watched, for delayed deletes.
    pub watched_at: Option<i64>,
    /// The user downloaded it when it had been watched already, and hasn't
    /// seen it again since: no cleanup takes it.
    pub again: bool,
    /// When a film with `again` was started once more (unix seconds): only
    /// a play after that counts.
    pub again_since: i64,
    /// Jellyfin server and user the download was made for. Empty on
    /// downloads made before this was recorded (they sync to whoever is
    /// signed in, as before).
    pub server_id: String,
    pub user_id: String,
    /// The file's version (ETag or Last-Modified) when the part file was
    /// started, sent as `If-Range` on resume so a file replaced on the
    /// server starts over instead of being appended to the old part.
    pub validator: Option<String>,
    /// How big the file is going to be, asked before its download starts,
    /// for the space limit.
    pub expected: Option<Expected>,
    /// Queued by its show's auto-download, not picked by the user.
    pub auto: bool,
    /// Queued because its show is on a Watching list
    /// ([`watching`]); counts toward that setting's total.
    pub listed: bool,
    /// AniList or Simkl had it as watched when the Watching list was last checked,
    /// whatever Jellyfin says: takes no place under that total.
    pub seen_on_anilist: bool,
    #[serde(skip)]
    pub full: FullDisk,
    /// When the server was last asked for `expected`. Not saved, so it is
    /// asked again after a restart.
    #[serde(skip)]
    pub measured: Option<Instant>,
    /// Its file is missing together with the folders of all shows and movies: the
    /// drive isn't connected, so the file still takes its space there.
    #[serde(skip)]
    pub away: bool,
    #[serde(skip)]
    pub speed: f64,
    /// Not saved: after a restart of the app it simply starts again.
    #[serde(skip)]
    pub retry: Retry,
    /// Whether playback's own reports carry what `pending_sync` stands
    /// for, so the sync pass leaves it alone.
    #[serde(skip)]
    pub live: Live,
    /// When the server last took a report of its playback.
    #[serde(skip)]
    pub told: Option<Instant>,
    /// It plays from its file, and hasn't been stopped yet.
    #[serde(skip)]
    pub open: bool,
    /// How often it was said to be watched again ([`Entry::watch_again`]).
    #[serde(skip)]
    pub restarts: u32,
}

/// What a full disk did to a download.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FullDisk {
    /// How often in a row it ended there without getting further.
    pub tries: u32,
    /// The furthest it got.
    pub bytes: u64,
    /// What it needs at least, if it turned out bigger than was known.
    pub needs: Option<Expected>,
}

/// How far a title was watched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftAt {
    pub ticks: i64,
    pub played: bool,
}

/// Starting again by itself after breaking off.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Retry {
    /// Why it broke off. `Some` in the queue: it doesn't start before `at`,
    /// or before the server watcher has looked, while that is `None`.
    pub why: Option<String>,
    pub at: Option<Instant>,
    /// Restarts so far without getting further.
    pub count: usize,
    /// The furthest it got.
    pub bytes: u64,
}

/// A download's size at one quality (in bytes, estimated for a transcode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Expected {
    pub quality: u32,
    pub bytes: u64,
}

/// What carries a download's unsent progress to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Live {
    /// The sync pass.
    #[default]
    No,
    /// The next progress report. When the position was last noted.
    Playing(Instant),
    /// Playback was stopped, and the "stopped" report carries it. Since when.
    Stopped(Instant),
    /// Only the "stopped" report: it was watched to the end, which a
    /// progress report doesn't say. When it finished.
    Finished(Instant),
}

impl Entry {
    /// The copy that plays: this one once it is there, and until then the one of the
    /// older file. How far it was watched is only right on `self`.
    pub fn copy(&self) -> &Entry {
        self.old.as_deref().filter(|_| self.state != State::Done).unwrap_or(self)
    }

    /// Whether there is a copy that plays.
    pub fn is_here(&self) -> bool {
        !self.removed && self.copy().state == State::Done
    }

    /// Whether `id` is a version of its title, or was its id before.
    pub fn has_version(&self, id: &str) -> bool {
        self.versions().any(|v| v == id)
    }

    /// Its id, then those it had before and those of its versions.
    pub fn versions(&self) -> impl Iterator<Item = &str> {
        let sources = Some(&self.item.media_sources).filter(|s| s.len() > 1);
        std::iter::once(self.id.as_str()).chain(self.old_ids.iter().map(String::as_str)).chain(sources.into_iter().flatten().map(|s| s.id.as_str()))
    }

    /// Whether a place in `source` (a media source id) is the same place in
    /// the file that is downloaded.
    pub fn same_cut(&self, source: &str) -> bool {
        let own = self.copy();
        let sources = &own.item.media_sources;
        if let Some(newer) = own.newer.as_ref().filter(|n| n.source == source || sources.len() < 2) {
            return newer.same_cut;
        }
        sources.len() < 2 || own.media_source.as_ref().is_none_or(|own| crate::versions::same_cut(sources, &own.id, source))
    }

    /// Where the server keeps its resume point, when the title has versions.
    pub fn place(&self) -> Option<String> {
        let own = self.copy();
        let source = own.source_id()?;
        crate::versions::has_versions(&own.item).then(|| source.to_owned())
    }

    /// The intro / credits markers saved with it.
    pub fn markers(&self) -> Vec<MediaSegment> {
        self.segments
            .iter()
            .map(|s| MediaSegment { kind: segment_kind(&s.kind), start_secs: s.start, end_secs: s.end })
            .collect()
    }

    /// The chapters of the file, unless it is another version than the one
    /// the item's list is for.
    pub fn chapters(&self) -> &[jellyfin::Chapter] {
        let own = self.media_source.as_ref().is_none_or(|s| s.id == self.id || self.old_ids.contains(&s.id));
        if own { &self.item.chapters } else { &[] }
    }

    /// Bytes this download takes from the space limit: what is on disk, or
    /// the whole file while it downloads.
    pub fn committed(&self) -> u64 {
        match self.state {
            State::Done => self.size(),
            State::Failed if self.away && self.lost_its_file() => self.size(),
            State::Downloading => self.expected.map(|x| x.bytes).or(self.total).unwrap_or(0).max(self.bytes),
            State::Queued | State::Paused | State::Failed | State::Unknown => self.bytes,
        }
    }

    /// [`committed`](Self::committed), and what the copy of the older file takes
    /// beside it.
    pub fn takes(&self) -> u64 {
        self.committed() + self.old_bytes()
    }

    pub(super) fn old_bytes(&self) -> u64 {
        self.old.as_ref().map_or(0, |old| old.committed())
    }

    /// The size of the whole file at `quality`, once known.
    pub fn size_at(&self, quality: u32) -> Option<u64> {
        let size = match self.expected {
            Some(x) if x.quality == quality => Some(x.bytes),
            _ if self.quality == quality => self.total.filter(|t| *t > 0),
            _ => None,
        };
        size.max(self.needs_at(quality))
    }

    /// What it needs at least, after a full disk ended it.
    pub(super) fn needs_at(&self, quality: u32) -> Option<u64> {
        self.full.needs.filter(|x| x.quality == quality).map(|x| x.bytes)
    }

    /// The item as the download knows it: how far it was watched, here or
    /// on the server.
    pub fn item_with_progress(&self) -> Item {
        let mut item = self.item.clone();
        let ud = item.user_data.get_or_insert_with(Default::default);
        ud.playback_position_ticks = self.position_ticks;
        ud.played = self.played;
        item
    }

    /// Watched, and not waiting to be seen again: a cleanup may take it.
    pub fn seen(&self) -> bool {
        self.played && !self.again
    }

    /// It was watched to the end.
    pub fn finish(&mut self, now: i64) {
        if std::mem::take(&mut self.again) {
            self.watched_at = None;
            self.not_queued_as_watched();
        }
        self.played = true;
        self.watched_at.get_or_insert(now);
    }

    /// Whether something watched was last seen to its end after it was added
    /// to the list (or started again), going by when it was last played and where that stopped:
    /// part of the way through, it is still being seen again.
    pub fn seen_since_added(&self, last_played: Option<&str>, position_ticks: i64) -> bool {
        let at = last_played.and_then(crate::dates::unix);
        position_ticks == 0 && at.is_some_and(|at| at > self.added.max(self.again_since))
    }

    /// Something watched is to be seen again from `now` on. Returns whether
    /// it was watched.
    pub fn see_again(&mut self, now: i64) -> bool {
        self.again |= self.played;
        self.again_since = if self.played { now } else { self.again_since };
        self.played
    }

    /// As its download starts: had it been watched when the user asked for it?
    pub fn note_watched_before(&mut self) {
        // Its mark waits while one of its show can be undone.
        let server = self.item.user_data.as_ref().filter(|u| u.played && !self.played);
        let (played, last_played, at) = match server {
            Some(u) => (true, &u.last_played_date, u.playback_position_ticks),
            None => (self.played, &self.last_played, self.position_ticks),
        };
        self.again = played && !self.auto && !self.seen_since_added(last_played.as_deref(), at);
    }

    /// Its show is being watched again: not watched any more. Returns
    /// whether it was, and since when.
    pub fn watch_again(&mut self) -> Option<Option<i64>> {
        let was = self.played.then_some(self.watched_at);
        self.played = false;
        self.watched_at = None;
        self.again = false;
        self.restarts += 1;
        self.not_queued_as_watched();
        was
    }

    /// Queued when it was watched: seeing it from now on is news again.
    pub fn not_queued_as_watched(&mut self) {
        if let Some(ud) = &mut self.item.user_data {
            ud.played = false;
        }
    }

    /// Local playback noted a position. Its reports carry it, unless
    /// earlier offline progress (perhaps "watched", which a progress report
    /// doesn't say) is still waiting for the sync pass.
    pub fn note_local(&mut self, finished: bool, now: Instant) {
        let ours = !self.pending_sync || matches!(self.live, Live::Playing(_) | Live::Stopped(_));
        self.live = match (ours, finished) {
            (false, _) => Live::No,
            (true, false) => Live::Playing(now),
            (true, true) => Live::Finished(now),
        };
        self.pending_sync = true;
    }

    /// The server took a report of `ticks`. Whether that covers everything
    /// pending here.
    pub fn take_report(&mut self, ticks: i64) -> bool {
        self.told = Some(Instant::now());
        // What it has now is from here, not from another device.
        let length = self.item.run_time_ticks.unwrap_or(0) as f64;
        if let Some(from) = &mut self.begun_from {
            from.ticks = ticks;
            from.played |= length > 0.0 && ticks as f64 > length * crate::progress::SERVER_RESUME_SHARE;
        }
        let covered = self.pending_sync && matches!(self.live, Live::Playing(_) | Live::Stopped(_)) && self.position_ticks == ticks;
        if covered {
            self.pending_sync = false;
        }
        covered
    }

    /// Progress the sync pass has to send: not what a running playback is
    /// reporting itself.
    pub fn waits_for_sync(&self, now: Instant) -> bool {
        self.pending_sync
            && match self.live {
                Live::No => true,
                Live::Playing(t) | Live::Stopped(t) | Live::Finished(t) => now.saturating_duration_since(t) >= LIVE_GRACE,
            }
    }

    /// Whether the screens say that its progress waits. Sooner than the sync
    /// pass takes over: once playback has ended, only for a moment is it as
    /// good as sent.
    pub fn shows_unsent(&self, now: Instant) -> bool {
        match self.live {
            Live::Stopped(t) | Live::Finished(t) => self.pending_sync && now.saturating_duration_since(t) >= UNSENT_AFTER,
            Live::No | Live::Playing(_) => self.waits_for_sync(now),
        }
    }

    pub fn fraction(&self) -> f32 {
        match (self.state, self.total) {
            (State::Done, _) => 1.0,
            (_, Some(t)) if t > 0 => (self.bytes as f64 / t as f64).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    /// Back to the queue after breaking off; the server watcher decides when
    /// it starts again.
    pub fn broke_off(&mut self, why: String) {
        self.state = State::Queued;
        self.error = None;
        self.retry.why = Some(why);
        self.retry.at = None;
    }

    /// Whether it waits to start again after breaking off.
    pub fn waits_to_retry(&self, now: Instant) -> bool {
        self.retry.why.is_some() && self.retry.at.is_none_or(|at| now < at)
    }

    /// The server is fine, so this download itself broke off: sets when it
    /// starts again, or marks it failed after too many times. Whether it
    /// did that.
    pub fn retry_later(&mut self, now: Instant) -> bool {
        // Getting further counts, but a conversion starts from zero each time.
        if self.quality == 0 && self.bytes > self.retry.bytes {
            self.retry.count = 0;
        }
        self.retry.bytes = self.retry.bytes.max(self.bytes);
        if let Some(wait) = RESTARTS.get(self.retry.count) {
            self.retry.count += 1;
            self.retry.at = Some(now + *wait);
            return false;
        }
        self.state = State::Failed;
        self.error = std::mem::take(&mut self.retry).why;
        self.server_fault = true;
        true
    }

    /// Starts again as if nothing had happened.
    pub fn queue_again(&mut self) {
        self.state = State::Queued;
        self.error = None;
        self.server_fault = false;
        self.retry = Retry::default();
        self.full = FullDisk::default();
    }

    /// The disk was full: waits in the queue for more room. Fails if the disk
    /// keeps having room for all but this, as with a quota.
    pub(super) fn filled_the_disk(&mut self) {
        const TRIES: u32 = 3;
        let further = self.bytes > self.full.bytes;
        self.full.tries = if further { 1 } else { self.full.tries + 1 };
        self.full.bytes = self.full.bytes.max(self.bytes);
        if self.full.tries >= TRIES {
            self.state = State::Failed;
            self.error = Some(NO_SPACE_LEFT.into());
            return;
        }
        self.state = State::Queued;
        if self.size_at(self.quality).is_none_or(|size| size <= self.bytes) {
            self.full.needs = Some(Expected { quality: self.quality, bytes: self.bytes + KEPT_FREE });
        }
    }

    pub fn lost_its_file(&self) -> bool {
        self.state == State::Failed && self.error.as_deref().is_some_and(|m| m.starts_with(MISSING))
    }

    fn wants_a_look(&self, lost: bool) -> bool {
        !self.removed && (self.lost_its_file() || self.may_be_back() || !lost && self.state == State::Done)
    }

    /// Tried again after its file was lost. If that is back, it only has to be
    /// taken over ([`prepare`]).
    fn may_be_back(&self) -> bool {
        self.state == State::Queued && self.bytes == 0 && !self.file.is_empty()
    }

    /// The folder all downloads were in with its file.
    fn top_folder(&self) -> Option<PathBuf> {
        art_dir(&self.item, Path::new(&self.file))?.parent()?.parent().map(Path::to_path_buf)
    }

    /// Marks a finished download failed when its file is gone (deleted by
    /// hand, or on a drive that isn't connected), and finished again once
    /// the file is back: only a whole file ever gets that name. `file_len`
    /// gives a file's size on disk. Whether anything changed.
    pub fn look_for_file(&mut self, file_len: impl Fn(&str) -> Option<u64>) -> bool {
        let lost = self.lost_its_file();
        if !self.removed && self.may_be_back() {
            self.bytes = file_len(&self.file).unwrap_or(0);
            return self.bytes > 0;
        }
        if self.removed || !(lost || self.state == State::Done) {
            return false;
        }
        match file_len(&self.file) {
            Some(len) if lost => {
                self.state = State::Done;
                self.error = None;
                self.bytes = len;
                self.total = Some(len);
                true
            }
            None if !lost => {
                self.state = State::Failed;
                self.error = Some(format!("{MISSING}. Connect the drive it's on, or download it again."));
                self.bytes = 0;
                true
            }
            _ => false,
        }
    }

    pub fn part_path(&self) -> String {
        format!("{}.part", self.file)
    }

    /// Whether this download belongs to the account `(server id, user id)`.
    /// Downloads with no recorded account belong to every account.
    pub fn belongs_to(&self, account: &(String, String)) -> bool {
        (self.server_id.is_empty() || self.server_id == account.0)
            && (self.user_id.is_empty() || self.user_id == account.1)
    }

    pub fn sort_key(&self) -> (String, i32, i32, String) {
        let group = group_of(&self.item);
        (
            group.to_lowercase(),
            self.item.parent_index_number.unwrap_or(0),
            self.item.index_number.unwrap_or(0),
            self.item.name.to_lowercase(),
        )
    }
}

/// The download of `id`, or of another version of the same title: the server
/// lists a title under the version watched last.
pub fn position_of(es: &[Entry], id: &str) -> Option<usize> {
    es.iter().position(|e| e.id == id).or_else(|| es.iter().position(|e| e.has_version(id)))
}

/// This account's download of `id`, or of another version of the title.
pub fn own_entry<'a>(es: &'a mut [Entry], id: &str, acct: &(String, String)) -> Option<&'a mut Entry> {
    let i = position_of(es, id)?;
    es.get_mut(i).filter(|e| e.belongs_to(acct))
}

/// Whether a download is running or about to. One that is held back can
/// wait for days: by the space limit, by "Don't download over cellular" or
/// a server that is away (`can_start` is false), as it broke off and waits
/// to start again, or as it is for another account.
pub fn is_coming(e: &Entry, account: Option<&(String, String)>, can_start: bool, no_room: &HashSet<String>) -> bool {
    match e.state {
        State::Downloading => true,
        State::Queued => can_start && !e.waits_to_retry(Instant::now()) && account.is_some_and(|a| e.belongs_to(a)) && !no_room.contains(&e.id),
        State::Paused | State::Done | State::Failed | State::Unknown => false,
    }
}

/// Takes the ids that can be announced now out of `finished`, by show: when
/// none of the show's downloads are `coming`. Each item comes with whether it was started already.
pub fn take_finished(finished: &mut Vec<String>, es: &[Entry], coming: impl Fn(&Entry) -> bool) -> Vec<Vec<(Item, bool)>> {
    let busy: HashSet<String> = es
        .iter()
        .filter(|e| !e.removed && coming(e))
        .map(|e| group_key(&e.item))
        .collect();
    let mut groups: Vec<(String, Vec<(Item, bool)>)> = Vec::new();
    finished.retain(|id| {
        // Deleted, or downloading again.
        let Some(e) = es.iter().find(|e| e.id == *id && !e.removed && e.state == State::Done) else { return false };
        let key = group_key(&e.item);
        if busy.contains(&key) {
            return true;
        }
        let item = (e.item.clone(), e.played || e.position_ticks > 0);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, items)) => items.push(item),
            None => groups.push((key, vec![item])),
        }
        false
    });
    groups.into_iter().map(|(_, items)| items).collect()
}

/// Reads the saved list entry by entry: (entries, entries this build
/// can't read). `Err` when it isn't a list at all.
pub fn parse_list(raw: serde_json::Value) -> Result<(Vec<Entry>, Vec<serde_json::Value>), &'static str> {
    let serde_json::Value::Array(items) = raw else { return Err("not a list") };
    let mut entries = Vec::new();
    let mut unreadable = Vec::new();
    for v in items {
        match serde_json::from_value::<Entry>(v.clone()) {
            Ok(mut e) => {
                // Saved before `again` was: what was watched when its
                // download started stays, to be safe.
                if v.get("again").is_none() {
                    e.again = !e.auto && e.played && e.item.played();
                }
                entries.push(e);
            }
            Err(err) => {
                log::warn!("a saved download can't be read and is kept as it is: {err}");
                unreadable.push(v);
            }
        }
    }
    Ok((entries, unreadable))
}

/// Downloads saved under one file name, as happened when names were cut at
/// their last dot ("Mr. Robot" episodes all became "Mr.mkv"): unfinished
/// ones start again under their own name. Of the finished ones only the
/// one whose size matches the file can be what it holds; it keeps the file
/// and the others download again. When none (or several) match, all of
/// them download again and the file is deleted too. `file_len` gives a
/// file's size on disk. Returns the files to delete.
pub fn split_shared_files(entries: &mut [Entry], file_len: impl Fn(&str) -> Option<u64>) -> Vec<PathBuf> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for e in entries.iter().filter(|e| !e.removed && !e.file.is_empty()) {
        *count.entry(e.file.clone()).or_default() += 1;
    }
    // For each shared file, the one finished entry that matches its size.
    let mut keeper: HashMap<String, Option<String>> = HashMap::new();
    for (file, _) in count.iter().filter(|(_, n)| **n >= 2) {
        let len = file_len(file);
        let mut matching = entries
            .iter()
            .filter(|e| !e.removed && e.state == State::Done && &e.file == file)
            .filter(|e| len.is_some() && Some(e.bytes) == len);
        let first = matching.next().map(|e| e.id.clone());
        let unique = if matching.next().is_some() { None } else { first };
        keeper.insert(file.clone(), unique);
    }
    let mut remove = Vec::new();
    let push = |p: PathBuf, remove: &mut Vec<PathBuf>| {
        if !remove.contains(&p) {
            remove.push(p);
        }
    };
    for e in entries.iter_mut() {
        if e.removed {
            continue;
        }
        let Some(keep) = keeper.get(&e.file) else { continue };
        if e.state == State::Done {
            if keep.as_deref() == Some(e.id.as_str()) {
                continue;
            }
            if keep.is_none() {
                push(PathBuf::from(&e.file), &mut remove);
            }
            e.state = State::Queued;
        } else {
            push(PathBuf::from(e.part_path()), &mut remove);
        }
        e.file.clear();
        e.bytes = 0;
        e.validator = None;
    }
    remove
}

/// Gets the list ready after a start: what was interrupted carries on, and
/// files that are missing or back are noticed. `file_len`: a file's size on
/// disk. Returns files to delete, see [`split_shared_files`].
pub fn carry_on(entries: &mut [Entry], file_len: impl Fn(&str) -> Option<u64>) -> Vec<PathBuf> {
    let shared = split_shared_files(entries, &file_len);
    for e in entries {
        // Interrupted by quitting: carry on. A state from a newer build:
        // leave it for the user to resume.
        if e.state == State::Downloading {
            e.state = State::Queued;
        }
        if e.state == State::Unknown {
            e.state = State::Paused;
        }
        // Failed because of the server: try again, now that some time has
        // passed. Older builds only saved the message.
        if e.state == State::Failed
            && (e.server_fault || e.error.as_deref().is_some_and(|m| [UNREACHABLE, STALLED, SIGNED_OUT].contains(&m)))
        {
            e.queue_again();
        }
        e.look_for_file(&file_len);
        e.away = e.lost_its_file() && e.top_folder().is_some_and(|dir| is_empty_of_downloads(&dir));
    }
    shared
}

impl Downloads {
    /// Whether [`Downloads::look_for_files`] has any to look for.
    pub fn has_files_to_find(&self, lost: bool) -> bool {
        self.with_entries(|es| looked_at(es, lost).next().is_some()).unwrap_or(false)
    }

    /// Notices finished downloads whose file is gone, or there again. `lost`:
    /// looks only for files that were missing. The list isn't locked meanwhile, as
    /// a drive may be slow to answer. Whether anything changed.
    pub fn look_for_files(&self, lost: bool, file_len: impl Fn(&str) -> Option<u64>) -> bool {
        let wanted = |es: &mut Vec<Entry>| looked_at(es, lost).map(|e| (e.file.clone(), e.top_folder())).collect();
        let files: Vec<(String, Option<PathBuf>)> = self.with_entries(wanted).unwrap_or_default();
        let mut changed = false;
        for (file, top) in files {
            let len = file_len(&file);
            let away = len.is_none() && top.is_some_and(|dir| is_empty_of_downloads(&dir));
            // Told at once: by the time the last one is found, it may be there again.
            changed |= self
                .with_entries(|es| {
                    let is_it = |e: &Entry| e.file == file;
                    let Some(e) = es.iter_mut().find(|e| !e.removed && (is_it(e) || e.old.as_deref().is_some_and(is_it))) else { return false };
                    let e = match &mut e.old {
                        Some(old) if is_it(old) => old,
                        _ => e,
                    };
                    e.away = away;
                    e.look_for_file(|_| len)
                })
                .unwrap_or(false);
        }
        changed
    }
}

/// The downloads whose files are looked for, and the copies of older files that
/// still play.
fn looked_at(es: &[Entry], lost: bool) -> impl Iterator<Item = &Entry> {
    es.iter().filter(|e| !e.removed).flat_map(|e| std::iter::once(e).chain(e.old.as_deref())).filter(move |e: &&Entry| e.wants_a_look(lost))
}

/// Whether the download folder `top` has neither shows nor movies: its drive
/// isn't connected. The folder itself can be where the drive is mounted, and
/// then it stays without the drive.
fn is_empty_of_downloads(top: &Path) -> bool {
    !["Shows", "Movies"].iter().any(|kind| top.join(kind).is_dir())
}

/// How long progress of a deleted download waits for its title to come back.
const UNPLACED_DAYS: i64 = 30;

/// Takes deleted downloads off the list once their progress is sent. Whether
/// there were any.
pub fn drop_removed(es: &mut Vec<Entry>) -> bool {
    let before = es.len();
    let lately = |e: &Entry| {
        let played = e.last_played.as_deref().and_then(crate::dates::unix);
        played.is_some_and(|at| now_unix() - at < UNPLACED_DAYS * 24 * 60 * 60)
    };
    es.retain(|e| !e.removed || e.pending_sync || e.unplaced && lately(e));
    es.len() < before
}
