//! Going on after the database file was damaged: by a crash of the system, a
//! full or failing disk, or another program.
//!
//! [`open`] checks the file. A damaged one is kept under another name, and
//! what can still be read is taken from it, the rest from the copy that
//! [`copy_daily`] makes of a sound one (without the cache).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, ErrorCode, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, Store, copy};

/// A new copy is made when the last one is this old.
const COPY_EVERY: Duration = Duration::from_secs(24 * 3600);
/// The settings key of what [`told`] has to say.
const RESCUED: &str = "rescued";

/// What was lost with a damaged database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rescue {
    /// Only the updates that waited for a tracker, if there were any.
    Queue,
    /// What changed since the copy was made, this many hours before. Updates
    /// that waited for a tracker then are gone too: they may have been sent
    /// since.
    SinceCopy { hours: u64 },
    /// Everything.
    All,
}

/// As [`Store::open`], but goes on with a damaged file. What that cost is
/// kept for [`told`]. Settings that come from the copy go through `outdated`
/// first, to take out what was only true then.
///
/// Other errors (a database from a newer Kuragari, a file that can't be
/// opened) change nothing.
pub fn open(path: impl AsRef<Path>, outdated: impl Fn(&Store) -> Result<()>) -> Result<Store> {
    let path = path.as_ref();
    if beside(path, REPAIRED).exists() {
        put_in_place(path)?;
    }
    let damage = match open_sound(path) {
        Err(e) if is_damage(&e) => e,
        other => return other,
    };
    log::error!("the database is damaged: {damage}");
    match rescue(path, outdated) {
        Ok(()) => open_sound(path),
        Err(e) => {
            // Such as a full disk. Damage in the cache needn't stop the app.
            log::error!("it couldn't be repaired: {e}");
            if beside(path, REPAIRED).exists() {
                // At the next start it would undo what is changed from here on.
                remove(&beside(path, REPAIRED))?;
            } else {
                // Nothing is replaced yet. The space may be what SQLite needs.
                for end in [".new", ".new-wal", ".new-shm", ".new.tmp", ".damaged", ".damaged-wal", ".damaged-shm"] {
                    let _ = remove(&beside(path, end));
                }
            }
            let as_it_is = Store::open(path).map_err(|_| e)?;
            rows(&as_it_is, "settings")?;
            Ok(as_it_is)
        }
    }
}

/// What the last rescue cost, once.
pub fn told(store: &Store) -> Option<Rescue> {
    let rescue = store.get(RESCUED).unwrap_or_else(|e| {
        log::warn!("what became of the damaged database: {e}");
        None
    })?;
    if let Err(e) = store.delete(RESCUED) {
        log::warn!("couldn't note that the damage was told: {e}");
    }
    Some(rescue)
}

/// Copies the database at `path` in the background, if that is due. A file
/// that has become damaged doesn't replace the copy.
pub fn copy_daily(path: PathBuf) {
    in_background(move || copy_if_due(&path));
}

fn in_background(copying: impl FnOnce() -> Result<()> + Send + 'static) {
    // One at a time: they write to the same file.
    static ONE: Mutex<()> = Mutex::new(());
    let thread = std::thread::Builder::new().name("kuragari-copy".into()).spawn(move || {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = copying() {
            log::warn!("couldn't copy the database: {e}");
        }
    });
    if let Err(e) = thread {
        log::warn!("couldn't copy the database: {e}");
    }
}

fn open_sound(path: &Path) -> Result<Store> {
    // SQLite takes an empty file for a new database.
    let empty = |p: PathBuf| std::fs::metadata(p).map_or(true, |m| m.len() == 0);
    if path.exists() && empty(path.into()) && empty(beside(path, "-wal")) && beside(path, ".copy").exists() {
        return Err(Error::Damaged("the file is empty".into()));
    }
    let store = Store::open(path)?;
    check(&store, "PRAGMA quick_check(1)")?;
    Ok(store)
}

fn check(store: &Store, pragma: &str) -> Result<()> {
    let found: String = store.lock().query_row(pragma, [], |r| r.get(0))?;
    if found == "ok" { Ok(()) } else { Err(Error::Damaged(found)) }
}

fn is_damage(e: &Error) -> bool {
    match e {
        Error::Damaged(_) => true,
        Error::Sqlite(e) => matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)),
        _ => false,
    }
}

/// `path` with `end` added to its name.
fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    name.into()
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// How old a file is. `None`: there is none, or it is from the future.
fn age(path: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(std::fs::metadata(path).ok()?.modified().ok()?).ok()
}

/// Makes a new copy right away, in the background: for a change that the old
/// one mustn't bring back.
pub fn copy_anew(store: &Store) {
    let path = store.lock().path().filter(|p| !p.is_empty()).map(PathBuf::from);
    if let Some(path) = path {
        in_background(move || {
            remove(&beside(&path, ".copy"))?;
            copy_if_due(&path)
        });
    }
}

fn copy_if_due(path: &Path) -> Result<()> {
    let to = beside(path, ".copy");
    if age(&to).is_some_and(|age| age < COPY_EVERY) {
        return Ok(());
    }
    open_sound(path)?;
    // The cache is most of the file and can be fetched again.
    copy(path, &to, "PRAGMA journal_mode = DELETE; DELETE FROM cache; VACUUM;")
}

/// A finished database that only has to take the damaged one's place.
const REPAIRED: &str = ".repaired";

/// Puts a sound database in the place of the damaged one at `path`. Cut short,
/// the next start does it again, or goes on once there is a [`REPAIRED`] one.
fn rescue(path: &Path, outdated: impl Fn(&Store) -> Result<()>) -> Result<()> {
    let damaged = beside(path, ".damaged");
    for end in ["", "-wal"] {
        let (from, to) = (beside(path, end), beside(&damaged, end));
        remove(&to)?;
        if from.exists() {
            std::fs::copy(from, to)?;
        }
    }
    remove(&beside(&damaged, "-shm"))?;

    let new = beside(path, ".new");
    let clear = || ["", "-wal", "-shm", ".tmp"].iter().try_for_each(|end| remove(&beside(&new, end)));
    clear()?;
    let old = open_damaged(&damaged).inspect_err(|e| log::warn!("nothing in it can be read: {e}")).ok();
    let readable = |table| rows(old.as_ref()?, table).inspect_err(|e| log::warn!("its {table} can't be read: {e}")).ok();
    let (settings, queue, history) = (readable("settings"), readable("tracker_queue"), readable("tracker_history"));

    let (store, from_copy) = match age_of_copy(path).and_then(|age| Ok((open_copy(path, &new)?, age))) {
        Ok((store, age)) => (store, Some(age)),
        Err(e @ Error::SchemaTooNew { .. }) => return Err(e),
        Err(e) => {
            log::warn!("no copy of the database to go back to: {e}");
            clear()?;
            (Store::open(&new)?, None)
        }
    };
    let lost = match (&settings, from_copy) {
        (Some(rows), _) => {
            replace(&store, "settings", rows)?;
            queue.is_none().then_some(Rescue::Queue)
        }
        (None, Some(age)) => {
            outdated(&store)?;
            Some(Rescue::SinceCopy { hours: age.as_secs() / 3600 })
        }
        (None, None) => Some(Rescue::All),
    };
    // Those in the copy may have been sent since.
    replace(&store, "tracker_queue", queue.as_deref().unwrap_or_default())?;
    if let Some(rows) = history {
        replace(&store, "tracker_history", &rows)?;
    }
    log::warn!("the database is repaired, lost: {lost:?}");
    if let Some(lost) = lost {
        store.set(RESCUED, &lost)?;
    }
    // Only the file itself is moved, and closing it wouldn't say if the disk is
    // too full to write everything into that.
    let mode: String = store.lock().query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))?;
    if mode != "delete" {
        return Err(Error::Damaged(format!("the new file stays in {mode} mode")));
    }
    drop((store, old));
    std::fs::rename(&new, beside(path, REPAIRED))?;
    put_in_place(path)
}

fn put_in_place(path: &Path) -> Result<()> {
    // Those of the damaged one must not be applied to it.
    remove(&beside(path, "-wal"))?;
    remove(&beside(path, "-shm"))?;
    Ok(std::fs::rename(beside(path, REPAIRED), path)?)
}

fn age_of_copy(path: &Path) -> Result<Duration> {
    let changed = std::fs::metadata(beside(path, ".copy"))?.modified()?;
    Ok(SystemTime::now().duration_since(changed).unwrap_or_default())
}

fn open_copy(path: &Path, new: &Path) -> Result<Store> {
    copy(&beside(path, ".copy"), new, "")?;
    open_sound(new)
}

fn open_damaged(path: &Path) -> Result<Store> {
    let conn = Connection::open(path)?;
    // Without this SQLite refuses a file that was cut short.
    conn.pragma_update(None, "writable_schema", "ON")?;
    // An emptied file would get new tables, with nothing in them.
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? == 0 {
        return Err(Error::Damaged("it has no tables".into()));
    }
    Store::init(conn)
}

/// Everything in `table`, or an error if any of it is damaged.
fn rows(store: &Store, table: &str) -> Result<Vec<Vec<Value>>> {
    check(store, &format!("PRAGMA quick_check({table})"))?;
    let conn = store.lock();
    let mut query = conn.prepare(&format!("SELECT * FROM {table}"))?;
    let columns = query.column_count();
    let rows = query.query_map([], |r| (0..columns).map(|i| r.get(i)).collect())?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn replace(store: &Store, table: &str, rows: &[Vec<Value>]) -> Result<()> {
    let mut conn = store.lock();
    let tx = conn.transaction()?;
    tx.execute(&format!("DELETE FROM {table}"), [])?;
    for row in rows {
        let places = vec!["?"; row.len()].join(", ");
        tx.prepare_cached(&format!("INSERT INTO {table} VALUES ({places})"))?.execute(params_from_iter(row))?;
    }
    Ok(tx.commit()?)
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, Write};

    use super::*;

    /// A database with settings, a waiting update and a cache many times
    /// their size, closed. The cache comes last in the file.
    fn filled(dir: &tempfile::TempDir) -> PathBuf {
        let path = dir.path().join("k.db");
        let s = Store::open(&path).unwrap();
        for i in 0..200 {
            s.set(&format!("key{i}"), &"x".repeat(100)).unwrap();
        }
        s.enqueue("simkl", "a", &1).unwrap();
        s.cache_put("c", &[7; 400_000]).unwrap();
        path
    }

    fn overwrite(path: &Path, from: u64, len: usize) {
        let mut f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.seek(std::io::SeekFrom::Start(from)).unwrap();
        f.write_all(&vec![0xAB; len]).unwrap();
    }

    fn truncate(path: &Path, len: u64) {
        std::fs::OpenOptions::new().write(true).open(path).unwrap().set_len(len).unwrap();
    }

    fn key(s: &Store) -> Option<String> {
        s.get("key7").unwrap()
    }

    fn open(path: impl AsRef<Path>) -> Result<(Store, Option<Rescue>)> {
        let store = super::open(path, |s| s.set("outdated", &true))?;
        let lost = told(&store);
        assert_eq!(told(&store), None, "said once");
        Ok((store, lost))
    }

    #[test]
    fn a_sound_database_opens_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        let (s, lost) = open(&path).unwrap();
        assert_eq!(lost, None);
        assert!(key(&s).is_some() && s.cache_size().unwrap() > 0);
        assert!(!beside(&path, ".damaged").exists());
    }

    #[test]
    fn damage_in_the_cache_costs_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        copy_if_due(&path).unwrap();
        Store::open(&path).unwrap().set("key7", &"newer").unwrap();
        // Up to the end, except for the pages with everything else.
        truncate(&path, 200_000);

        let (s, lost) = open(&path).unwrap();
        assert_eq!(lost, None);
        assert_eq!((key(&s).as_deref(), s.get::<bool>("outdated").unwrap()), (Some("newer"), None));
        assert_eq!(s.pending_count().unwrap(), 1);
        assert_eq!(std::fs::metadata(beside(&path, ".damaged")).unwrap().len(), 200_000);
        drop(s);
        open_sound(&path).unwrap();
    }

    #[test]
    fn unreadable_settings_come_from_the_copy_without_the_waiting_updates() {
        for damage in ["start", "settings", "short", "empty"] {
            let dir = tempfile::tempdir().unwrap();
            let path = filled(&dir);
            let sent = Store::open(&path).unwrap();
            sent.mark_done(sent.enqueue("simkl", "b", &1).map(|_| sent.pending(2).unwrap()[1].id).unwrap()).unwrap();
            drop(sent);
            copy_if_due(&path).unwrap();
            match damage {
                "start" => overwrite(&path, 0, 4096),
                "settings" => overwrite(&path, 4096, 60_000),
                "short" => truncate(&path, 600),
                _ => truncate(&path, 0),
            }
            let (s, lost) = open(&path).unwrap();
            assert_eq!(lost, Some(Rescue::SinceCopy { hours: 0 }), "{damage}");
            assert!(key(&s).is_some() && s.get("outdated").unwrap() == Some(true), "{damage}");
            // It may have been sent since; what had been sent is still known.
            assert_eq!((s.pending_count().unwrap(), s.history(9).unwrap().len()), (0, 1), "{damage}");
        }
    }

    /// The page a table begins on, from 0.
    fn page_of(path: &Path, table: &str) -> u64 {
        let conn = Connection::open(path).unwrap();
        let sql = "SELECT rootpage FROM sqlite_schema WHERE name = ?1";
        conn.query_row(sql, [table], |r| r.get::<_, i64>(0)).unwrap() as u64 - 1
    }

    #[test]
    fn a_lost_queue_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        overwrite(&path, page_of(&path, "tracker_queue") * 4096, 4096);
        let (s, lost) = open(&path).unwrap();
        assert_eq!(lost, Some(Rescue::Queue));
        assert!(key(&s).is_some());
    }

    #[test]
    fn starts_over_without_a_usable_copy() {
        for copy in [None, Some("junk")] {
            let dir = tempfile::tempdir().unwrap();
            let path = filled(&dir);
            if let Some(junk) = copy {
                std::fs::write(beside(&path, ".copy"), junk.repeat(5000)).unwrap();
            }
            overwrite(&path, 0, 100_000);
            let (s, lost) = open(&path).unwrap();
            assert_eq!(lost, Some(Rescue::All));
            s.set("k", &1).unwrap();
            assert!(beside(&path, ".damaged").exists());
            assert!(!beside(&path, ".new.tmp").exists());
        }
    }

    #[test]
    fn what_cannot_be_repaired_still_opens_when_the_settings_are_sound() {
        for (from, opens) in [(200_000, true), (4096, false)] {
            let dir = tempfile::tempdir().unwrap();
            let path = filled(&dir);
            overwrite(&path, from, 60_000);
            // Can't be removed as a file: stands for a full disk.
            std::fs::create_dir(beside(&path, ".damaged")).unwrap();
            assert_eq!(open(&path).is_ok_and(|(s, _)| key(&s).is_some()), opens);
            // It mustn't become the copy.
            assert!(copy_if_due(&path).is_err() && !beside(&path, ".copy").exists());
        }
    }

    #[test]
    fn a_rescue_cut_short_goes_on_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        // Everything but the last step, with the damaged one still there.
        let repaired = Store::open(beside(&path, REPAIRED)).unwrap();
        repaired.set("key7", &"repaired").unwrap();
        repaired.set(RESCUED, &Rescue::Queue).unwrap();
        drop(repaired);
        overwrite(&path, 0, 100_000);
        std::fs::write(beside(&path, "-wal"), "junk").unwrap();
        let (s, lost) = open(&path).unwrap();
        assert_eq!((key(&s).as_deref(), lost), (Some("repaired"), Some(Rescue::Queue)));
        assert!(!beside(&path, REPAIRED).exists());
    }

    #[test]
    fn damage_anywhere_is_survived() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        copy_if_due(&path).unwrap();
        let sound = std::fs::read(&path).unwrap();
        let mut seed = 7_u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        for _ in 0..60 {
            let mut bytes = sound.clone();
            let (at, len) = (random(bytes.len()), random(20_000));
            let end = (at + len).min(bytes.len());
            match random(3) {
                0 => bytes.truncate(at),
                1 => bytes[at..end].fill(0),
                _ => bytes[at..end].iter_mut().for_each(|b| *b = random(256) as u8),
            }
            std::fs::write(&path, bytes).unwrap();
            let (s, rescue) = open(&path).unwrap_or_else(|e| panic!("{at}, {len}: {e}"));
            assert!(rescue != Some(Rescue::All) && key(&s).is_some(), "{at}, {len}: {rescue:?}");
            drop(s);
            open_sound(&path).unwrap_or_else(|e| panic!("{at}, {len}: {e}"));
        }
    }

    #[test]
    fn a_wal_file_of_the_damaged_database_is_not_applied_to_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        copy_if_due(&path).unwrap();
        // As after a crash: changes that are only in the WAL file.
        let open_still = Store::open(&path).unwrap();
        open_still.set("key7", &"in the wal").unwrap();
        let wal = std::fs::read(beside(&path, "-wal")).unwrap();
        drop(open_still);
        overwrite(&path, 0, 100_000);
        std::fs::write(beside(&path, "-wal"), wal).unwrap();

        open(&path).unwrap();
        let (s, rescue) = open(&path).unwrap();
        assert_eq!(rescue, None);
        assert_eq!(key(&s).map(|v| v.len()), Some(100));
    }

    #[test]
    fn a_copy_made_anew_takes_the_place_of_a_recent_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        copy_if_due(&path).unwrap();
        let s = Store::open(&path).unwrap();
        s.set("key7", &"new account").unwrap();
        copy_anew(&s);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::fs::read(beside(&path, ".copy")).map_or(true, |b| !b.windows(11).any(|w| w == b"new account")) {
            assert!(std::time::Instant::now() < until, "no new copy");
            std::thread::sleep(Duration::from_millis(5));
        }
        copy_anew(&Store::open_in_memory().unwrap());
    }

    #[test]
    fn other_errors_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        copy_if_due(&path).unwrap();
        Store::open(&path).unwrap().lock().pragma_update(None, "user_version", 999).unwrap();
        assert!(matches!(open(&path), Err(Error::SchemaTooNew { found: 999, .. })));
        assert!(!beside(&path, ".damaged").exists());
        // A folder in its place can't be opened.
        assert!(open(dir.path()).is_err());
    }

    #[test]
    fn copies_once_a_day_and_without_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = filled(&dir);
        let copy = beside(&path, ".copy");
        let in_copy = || key(&Store::open(&copy).unwrap()).unwrap();
        copy_if_due(&path).unwrap();
        assert!(std::fs::metadata(&copy).unwrap().len() < 100_000);

        Store::open(&path).unwrap().set("key7", &"newer").unwrap();
        copy_if_due(&path).unwrap();
        assert_ne!(in_copy(), "newer", "the copy is fresh");
        for wrong in [SystemTime::now() - COPY_EVERY, SystemTime::now() + COPY_EVERY] {
            Store::open(&path).unwrap().set("key7", &format!("{wrong:?}")).unwrap();
            std::fs::File::options().write(true).open(&copy).unwrap().set_modified(wrong).unwrap();
            copy_if_due(&path).unwrap();
            assert_eq!(in_copy(), format!("{wrong:?}"));
        }
    }
}
