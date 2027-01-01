//! The downloads as this app keeps them: the shared list with what the
//! workers know, and how it is saved.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use jellyfin::Item;
use kuragari_core::downloads::{Found, Kept};
use kuragari_core::downloads::{
    Account, Connection, Downloads, Entry, GB, KEY, Limits, RULES_KEY, SeasonEpisodes, Server, ShowRule, TRASH_KEY, TrashBatch,
    Refused, SERIES_KEY, carry_on, file_len, now_unix, parse_list, parse_rules, parse_series,
};
use serde_json::Value;
use store::Store;
use tokio::sync::{Notify, oneshot, watch};

use super::finished::Finishing;
use super::{DownloadFilters, DownloadSettings, DownloadsListener, TransferEnd, Transfers};

const SETTINGS_KEY: &str = "download_settings";
const FILTERS_KEY: &str = "downloads.filters";
const UNSAID_KEY: &str = "downloads.unsaid";
const UNSHOWN_KEY: &str = "downloads.unshown";

/// How often a running download is saved, and its speed measured anew.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// How many shows' episodes are kept for their Download menus.
const PAGES: usize = 8;

/// A show's id and its episodes.
type Page = (String, Arc<Vec<SeasonEpisodes>>);

pub(crate) struct Shelf {
    pub(crate) list: Downloads,
    /// The folder they are in. iOS moves it with every update of the app, so
    /// what is saved leaves it out.
    pub(super) root: PathBuf,
    pub(super) store: Store,
    /// The saved list couldn't be read or backed up: don't overwrite it.
    pub(super) read_only: bool,
    pub(super) transfers: Arc<dyn Transfers>,
    pub(super) listener: Arc<dyn DownloadsListener>,
    settings: Mutex<DownloadSettings>,
    filters: Mutex<DownloadFilters>,
    /// The Watching lists, as last seen.
    found: Mutex<Found>,
    /// The shows to ask about once they are watched.
    finishing: Mutex<Finishing>,
    link: Mutex<Connection>,
    pub(super) server: watch::Sender<Server>,
    pub(super) server_wake: Notify,
    pub(super) sync_wake: Notify,
    /// iOS has said which transfers it still has; before that, one could be
    /// started twice.
    pub(super) ready: watch::Sender<bool>,
    /// Tasks doing something themselves rather than waiting for iOS.
    pub(crate) busy: watch::Sender<usize>,
    /// How often the shows were asked for, and up to which that is done.
    asked: AtomicU64,
    pub(super) answered: watch::Sender<u64>,
    /// What plays from its file, and how often.
    plays: Mutex<HashMap<String, usize>>,
    /// What was played to its end and may be opened there once more, and how
    /// often.
    ended: Mutex<HashMap<String, usize>>,
    /// Auto-downloads turned off by a delete, by its batch, for Undo.
    stopped: Mutex<HashMap<u64, Vec<(String, ShowRule)>>>,
    /// The shows' settings couldn't be read: don't overwrite them.
    pub(super) rules_read_only: bool,
    rules_saved: Mutex<()>,
    /// Finished downloads that no notification has told of yet. Saved, as a
    /// show's episodes can take longer than iOS lets the app live.
    unsaid: Mutex<Vec<String>>,
    /// Places that gave way to another device's, until the offer to use them
    /// was on screen. Saved, as iOS may end the app before it is opened.
    unshown: Mutex<Vec<Kept>>,
    /// Who waits for the transfer of which download.
    pub(super) arrivals: Mutex<HashMap<String, oneshot::Sender<Ended>>>,
    /// The episodes of the shows opened lately, the last one at the end.
    pages: Mutex<Vec<Page>>,
    /// Where each running transfer was a moment ago.
    paces: Mutex<HashMap<String, (Instant, u64)>>,
    /// The series of the episodes, as the server has them.
    series: Mutex<HashMap<String, Item>>,
    /// Those the server refused.
    pub(super) refused: Refused,
    /// Held while those still missing are asked for.
    pub(super) tidying: tokio::sync::Mutex<()>,
    saves: AtomicU64,
    /// The save lock: the last save whose changes are written.
    saved: Mutex<u64>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A download that plays from its file, until dropped.
pub(crate) struct InPlay {
    shelf: Arc<Shelf>,
    id: String,
    /// See [`Self::ended`].
    has_ended: bool,
}

impl InPlay {
    fn new(shelf: Arc<Shelf>, id: String, has_ended: bool) -> Self {
        *lock(shelf.counted(has_ended)).entry(id.clone()).or_default() += 1;
        InPlay { shelf, id, has_ended }
    }

    /// It was played to its end, and the credits that were skipped may still
    /// be watched: only a clean-up leaves the file alone.
    pub(crate) fn ended(self) -> Self {
        // Before `self` is dropped, so that it's never without either.
        Self::new(self.shelf.clone(), self.id.clone(), true)
    }
}

impl Drop for InPlay {
    fn drop(&mut self) {
        let mut plays = lock(self.shelf.counted(self.has_ended));
        if let Some(n) = plays.get_mut(&self.id) {
            *n -= 1;
            if *n == 0 {
                plays.remove(&self.id);
            }
        }
        drop(plays);
        // It may be watched, and wait to go.
        self.shelf.sync_wake.notify_one();
    }
}

/// How a transfer ended. It counts as busy from there on, so the app doesn't
/// sleep before the one waiting for it goes on.
pub(crate) type Ended = (TransferEnd, Busy);

/// Counts as busy until dropped.
pub(crate) struct Busy(Arc<Shelf>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.send_modify(|n| *n -= 1);
    }
}

impl Shelf {
    /// Reads what was saved and finishes deletes left from last time.
    pub(super) fn open(store: Store, root: PathBuf, transfers: Arc<dyn Transfers>, listener: Arc<dyn DownloadsListener>) -> Self {
        let mut read_only = false;
        let read = |key: &str| store.get::<Value>(key);
        let (mut entries, unreadable) = match read(KEY) {
            Ok(Some(mut raw)) => {
                let kept = raw.clone();
                each_entry(&mut raw, |e| move_paths(e, |p| absolute(p, &root)));
                parse_list(raw).unwrap_or_else(|why| {
                    // Keep a copy before anything overwrites it.
                    let backup = format!("{KEY}.unreadable.{}", now_unix());
                    log::warn!("download list unreadable ({why}); saved a copy as {backup}");
                    if let Err(e) = store.set(&backup, &kept) {
                        log::warn!("couldn't back up the download list, so it won't be changed: {e}");
                        read_only = true;
                    }
                    Default::default()
                })
            }
            Ok(None) => Default::default(),
            Err(e) => {
                log::warn!("download list unreadable, so it won't be changed: {e}");
                read_only = true;
                Default::default()
            }
        };
        for part in carry_on(&mut entries, file_len) {
            let _ = std::fs::remove_file(&part);
        }
        let mut rules_read_only = false;
        let rules = read(RULES_KEY).unwrap_or_else(|e| {
            log::warn!("show download settings unreadable, so they won't be changed: {e}");
            rules_read_only = true;
            None
        });
        let settings = store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("download settings unreadable: {e}");
            None
        });
        let filters = store.get(FILTERS_KEY).unwrap_or_else(|e| {
            log::warn!("download filters unreadable: {e}");
            None
        });
        let (found, finishing) = (Found::read(&store), Finishing::read(&store));
        let unsaid = store.get(UNSAID_KEY).unwrap_or_else(|e| {
            log::warn!("finished downloads to tell of unreadable: {e}");
            None
        });
        let unshown = store.get(UNSHOWN_KEY).unwrap_or_else(|e| {
            log::warn!("places to offer unreadable: {e}");
            None
        });
        let series = store.get(SERIES_KEY).unwrap_or_else(|e| {
            log::warn!("saved show details unreadable: {e}");
            None
        });
        let trash = match read(TRASH_KEY) {
            Ok(Some(mut raw)) if !read_only => {
                each_trashed(&mut raw, |p| absolute(p, &root));
                serde_json::from_value::<Vec<TrashBatch>>(raw).unwrap_or_else(|e| {
                    log::warn!("couldn't read the downloads waiting to be deleted: {e}");
                    Vec::new()
                })
            }
            Ok(_) => Vec::new(),
            Err(e) => {
                log::warn!("couldn't read the downloads waiting to be deleted: {e}");
                Vec::new()
            }
        };
        // Written together with the list, so they aren't on it; if one is
        // anyway, the delete wins.
        let going: HashSet<&str> = trash.iter().flat_map(|b| &b.entries).map(|t| t.entry.id.as_str()).collect();
        entries.retain(|e| e.removed || !going.contains(e.id.as_str()));
        let list = Downloads::new((entries, unreadable), rules.map(parse_rules).unwrap_or_default());
        list.with_trash(|t| *t = trash);
        list.read_marks(&store);
        Shelf {
            list,
            root,
            store,
            read_only,
            transfers,
            listener,
            settings: Mutex::new(settings.unwrap_or_default()),
            filters: Mutex::new(filters.unwrap_or_default()),
            found: Mutex::new(found),
            finishing: Mutex::new(finishing),
            link: Mutex::default(),
            server: watch::Sender::default(),
            server_wake: Notify::new(),
            sync_wake: Notify::new(),
            ready: watch::Sender::new(false),
            busy: watch::Sender::new(0),
            asked: AtomicU64::new(0),
            answered: watch::Sender::new(0),
            plays: Mutex::default(),
            ended: Mutex::default(),
            stopped: Mutex::default(),
            rules_read_only,
            rules_saved: Mutex::default(),
            unsaid: Mutex::new(unsaid.unwrap_or_default()),
            unshown: Mutex::new(unshown.unwrap_or_default()),
            arrivals: Mutex::default(),
            pages: Mutex::default(),
            paces: Mutex::default(),
            series: Mutex::new(parse_series(series.unwrap_or_default())),
            refused: Refused::default(),
            tidying: tokio::sync::Mutex::default(),
            saves: AtomicU64::new(0),
            saved: Mutex::new(0),
        }
    }

    /// Reads or changes the finished downloads still to tell of.
    pub(crate) fn unsaid<T>(&self, f: impl FnOnce(&mut Vec<String>) -> T) -> T {
        let mut ids = lock(&self.unsaid);
        let before = ids.clone();
        let answer = f(&mut ids);
        if *ids != before {
            self.keep(UNSAID_KEY, &*ids);
        }
        answer
    }

    /// These places are to be offered.
    pub(super) fn offers(&self, kept: &[Kept]) {
        self.change_unshown(kept, kept);
    }

    /// The offer of these was on screen, or is out of date.
    pub(super) fn forget_offers(&self, kept: &[Kept]) {
        self.change_unshown(kept, &[]);
    }

    /// The places whose offer never was on screen, of any account.
    pub(super) fn unshown(&self) -> Vec<Kept> {
        lock(&self.unshown).clone()
    }

    /// Takes those of the same titles as `old` out, and puts `new` in.
    fn change_unshown(&self, old: &[Kept], new: &[Kept]) {
        let mut all = lock(&self.unshown);
        let had = all.len();
        all.retain(|a| !old.iter().any(|k| k.is_of(a)));
        if all.len() != had || !new.is_empty() {
            all.extend_from_slice(new);
            self.keep(UNSHOWN_KEY, &*all);
        }
    }

    pub(super) fn busy(self: &Arc<Self>) -> Busy {
        self.busy.send_modify(|n| *n += 1);
        Busy(self.clone())
    }

    pub(crate) fn play(self: &Arc<Self>, id: &str) -> InPlay {
        InPlay::new(self.clone(), id.to_owned(), false)
    }

    fn counted(&self, has_ended: bool) -> &Mutex<HashMap<String, usize>> {
        if has_ended { &self.ended } else { &self.plays }
    }

    /// `id` may be opened at its end once more.
    pub(super) fn has_ended(&self, id: &str) -> bool {
        lock(&self.ended).contains_key(id)
    }

    pub(super) fn in_play(&self) -> HashSet<String> {
        lock(&self.plays).keys().cloned().collect()
    }

    /// Has the shows looked through for episodes to download.
    pub(crate) fn ask_shows(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.sync_wake.notify_one();
    }

    pub(super) fn asked(&self) -> u64 {
        self.asked.load(Ordering::SeqCst)
    }

    /// Returns once everything asked for by now is looked through, or the
    /// server didn't answer.
    pub(super) async fn shows_asked(&self) {
        let asked = self.asked();
        let _ = self.answered.subscribe().wait_for(|n| *n >= asked).await;
    }

    pub(super) fn note_stopped(&self, batch: u64, shows: Vec<(String, ShowRule)>) {
        if !shows.is_empty() {
            lock(&self.stopped).insert(batch, shows);
        }
    }

    pub(super) fn take_stopped(&self, batch: u64) -> Vec<(String, ShowRule)> {
        lock(&self.stopped).remove(&batch).unwrap_or_default()
    }

    /// Fails with what to tell the user.
    pub(super) fn save_rules(&self) -> Result<(), String> {
        // Snapshot and write under one lock, so writes land in order.
        let _saving = lock(&self.rules_saved);
        if self.rules_read_only {
            return Err("what is saved can't be read".into());
        }
        let rules = self.list.saved_rules().ok_or("they are in a bad state")?;
        self.store.set(RULES_KEY, &rules).map_err(|e| e.to_string())
    }

    pub(super) fn settings(&self) -> DownloadSettings {
        lock(&self.settings).clone()
    }

    pub(super) fn set_settings(&self, new: DownloadSettings) -> store::Result<()> {
        self.store.set(SETTINGS_KEY, &new)?;
        *lock(&self.settings) = new;
        Ok(())
    }

    pub(super) fn filters(&self) -> DownloadFilters {
        lock(&self.filters).clone()
    }

    pub(super) fn set_filters(&self, new: DownloadFilters) {
        self.keep(FILTERS_KEY, &new);
        *lock(&self.filters) = new;
    }

    pub(super) fn found<T>(&self, f: impl FnOnce(&mut Found) -> T) -> T {
        f(&mut lock(&self.found))
    }

    pub(super) fn finishing<T>(&self, f: impl FnOnce(&mut Finishing) -> T) -> T {
        f(&mut lock(&self.finishing))
    }

    pub(crate) fn series<T>(&self, f: impl FnOnce(&HashMap<String, Item>) -> T) -> T {
        f(&lock(&self.series))
    }

    /// Changes the kept series, and saves them if that made a difference.
    pub(super) fn change_series(&self, f: impl FnOnce(&mut HashMap<String, Item>) -> bool) {
        let mut series = lock(&self.series);
        if f(&mut series) {
            self.keep(SERIES_KEY, &*series);
        }
    }

    /// Saves what the app does without if it is lost.
    pub(super) fn keep(&self, key: &str, value: &impl serde::Serialize) {
        if let Err(e) = self.store.set(key, value) {
            log::warn!("couldn't save {key}: {e}");
        }
    }

    /// What iOS gets counts as running, also while the app is closed: over
    /// HTTP/2 it would load all of it at the same time.
    pub(super) fn limits(&self) -> Limits {
        let s = self.settings();
        Limits {
            space: (s.limit_gb > 0).then(|| u64::from(s.limit_gb) * GB),
            at_once: s.at_once.clamp(1, 4) as usize,
            quality: s.quality,
        }
    }

    pub(super) fn link(&self) -> Connection {
        *lock(&self.link)
    }

    /// Returns what it was before.
    pub(super) fn set_link(&self, now: Connection) -> Connection {
        std::mem::replace(&mut *lock(&self.link), now)
    }

    /// Whether the videos wait for another connection. iOS holds them back
    /// itself, so they go on by themselves once there is one, also while the
    /// app is closed.
    pub(super) fn held(&self) -> bool {
        self.link().holds(self.settings().not_on_cellular)
    }

    pub(super) fn server(&self) -> Server {
        *self.server.borrow()
    }

    pub(crate) fn set_server(&self, now: Server) {
        self.server.send_replace(now);
    }

    /// Returns once downloads may start as far as the server goes.
    pub(super) async fn server_answers(&self) {
        let _ = self.server.subscribe().wait_for(|s| *s == Server::Up).await;
    }

    /// The downloads the space limit holds back.
    pub(super) fn no_room(&self, account: Option<&Account>) -> HashSet<String> {
        self.list.no_room(&self.limits(), |e| account.is_none_or(|a| e.belongs_to(a)))
    }

    pub(super) fn pages(&self) -> Vec<Page> {
        lock(&self.pages).clone()
    }

    pub(super) fn keep_page(&self, show: String, seasons: Vec<SeasonEpisodes>) {
        let mut pages = lock(&self.pages);
        pages.retain(|(id, _)| *id != show);
        pages.push((show, Arc::new(seasons)));
        let over = pages.len().saturating_sub(PAGES);
        pages.drain(..over);
    }

    /// Whether the files of `id` are on the list, or wait for Undo.
    pub(super) fn knows(&self, id: &str) -> bool {
        self.list.with_entry(id, |e| !e.removed) == Some(true)
            || self.list.with_trash(|t| t.iter().flat_map(|b| &b.entries).any(|t| t.entry.id == id)) == Some(true)
    }

    /// Takes back who waits for the transfer of `id`.
    pub(super) fn arrival(&self, id: &str) -> Option<oneshot::Sender<Ended>> {
        lock(&self.arrivals).remove(id)
    }

    pub(crate) fn await_arrival(&self, id: &str) -> oneshot::Receiver<Ended> {
        let (tell, told) = oneshot::channel();
        lock(&self.arrivals).insert(id.to_owned(), tell);
        told
    }

    /// The speed of a transfer that got to `bytes`, once it can be told, and
    /// whether it's time to save.
    pub(super) fn pace(&self, id: &str, bytes: u64) -> (Option<f64>, bool) {
        let now = Instant::now();
        let mut paces = lock(&self.paces);
        let (at, before) = *paces.entry(id.to_owned()).or_insert((now, bytes));
        let since = now.saturating_duration_since(at);
        // Begun again, or the app was closed meanwhile: no speed from that.
        let speed = (bytes >= before && since >= Duration::from_millis(500) && since < SAVE_EVERY * 2)
            .then(|| (bytes - before) as f64 / since.as_secs_f64());
        let renew = bytes < before || since >= SAVE_EVERY;
        if renew {
            paces.insert(id.to_owned(), (now, bytes));
        }
        (speed, renew)
    }

    pub(super) fn forget_pace(&self, id: &str) {
        lock(&self.paces).remove(id);
    }

    /// Saves the list on a blocking thread; saves asked for in quick
    /// succession are written once.
    pub(super) fn save(self: &Arc<Self>, rt: &tokio::runtime::Handle) {
        let seq = self.saves.fetch_add(1, Ordering::SeqCst) + 1;
        let shelf = self.clone();
        rt.spawn_blocking(move || shelf.write(seq));
    }

    /// Writes every change up to save `seq`, unless a newer write did. The
    /// snapshot is taken under the save lock, so an older one is never written
    /// after a newer.
    fn write(&self, seq: u64) {
        let mut saved = lock(&self.saved);
        if *saved >= seq {
            return;
        }
        let upto = self.saves.load(Ordering::SeqCst);
        if self.read_only {
            *saved = upto;
            return;
        }
        let written = self.list.saved().and_then(|(mut list, mut trash)| {
            each_entry(&mut list, |e| move_paths(e, |p| relative(p, &self.root)));
            each_trashed(&mut trash, |p| relative(p, &self.root));
            self.store.set_all(&[(KEY, &list), (TRASH_KEY, &trash)]).map_err(|e| e.to_string())
        });
        match written {
            Ok(()) => *saved = upto,
            Err(e) => log::warn!("couldn't save the download list: {e}"),
        }
    }
}

fn each_entry(list: &mut Value, mut change: impl FnMut(&mut Value)) {
    list.as_array_mut().into_iter().flatten().for_each(&mut change);
}

fn each_trashed(trash: &mut Value, move_path: impl Fn(&str) -> String) {
    each_entry(trash, |batch| {
        each_entry(&mut batch["entries"], |t| {
            move_paths(&mut t["entry"], &move_path);
            each_entry(&mut t["extra"], |p| move_one(p, &move_path));
        });
    });
}

/// Changes every path in a saved [`Entry`].
fn move_paths(entry: &mut Value, move_path: impl Fn(&str) -> String) {
    // The copy of an older file.
    if let Some(old) = entry.get_mut("old").filter(|old| old.is_object()) {
        move_paths(old, &move_path as &dyn Fn(&str) -> String);
    }
    for key in ["file", "thumb"] {
        if let Some(p) = entry.get_mut(key) {
            move_one(p, &move_path);
        }
    }
    if let Some(subs) = entry.get_mut("subtitles") {
        each_entry(subs, |s| {
            if let Some(p) = s.get_mut("path") {
                move_one(p, &move_path);
            }
        });
    }
}

fn move_one(path: &mut Value, move_path: impl Fn(&str) -> String) {
    if let Some(p) = path.as_str() {
        *path = Value::String(move_path(p));
    }
}

fn relative(path: &str, root: &Path) -> String {
    Path::new(path).strip_prefix(root).map_or_else(|_| path.to_owned(), |p| p.display().to_string())
}

fn absolute(path: &str, root: &Path) -> String {
    if path.is_empty() { String::new() } else { root.join(path).display().to_string() }
}

/// A `file://` address, as the player and the pictures take one.
pub(crate) fn file_url(path: &Path) -> Option<String> {
    let mut url = url::Url::from_file_path(path).ok()?.to_string();
    // `Url` leaves these as they are, but a path may not have them. Swift then
    // escapes all of it once more, and finds no such file.
    for (sign, escaped) in [("[", "%5B"), ("]", "%5D"), ("|", "%7C"), ("^", "%5E"), ("\\", "%5C")] {
        url = url.replace(sign, escaped);
    }
    Some(url)
}

pub(super) fn belongs(e: &Entry, account: Option<&Account>) -> bool {
    account.is_some_and(|a| e.belongs_to(a))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_copy_of_an_older_file_moves_with_its_download() {
        let old = json!({ "file": "Movies/a.mkv", "thumb": "Movies/a.jpg", "old": null });
        let mut entry = json!({ "file": "", "thumb": null, "subtitles": [{ "path": "b.srt" }], "old": old });
        move_paths(&mut entry, |p| absolute(p, Path::new("/new")));
        assert_eq!((&entry["old"]["file"], &entry["old"]["thumb"]), (&json!("/new/Movies/a.mkv"), &json!("/new/Movies/a.jpg")));
        assert_eq!((&entry["file"], &entry["subtitles"][0]["path"]), (&json!(""), &json!("/new/b.srt")));
    }

    #[test]
    fn a_files_address_has_only_signs_that_a_path_may_have() {
        let url = file_url(Path::new("/a b/Quiet Signal [1a2b]/50% ü#1 a|b^c\\d.mkv")).unwrap();
        assert_eq!(url, "file:///a%20b/Quiet%20Signal%20%5B1a2b%5D/50%25%20%C3%BC%231%20a%7Cb%5Ec%5Cd.mkv");
    }
}
