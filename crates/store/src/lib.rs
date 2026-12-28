//! Local storage for Kuragari.
//!
//! * [`Store`]: one SQLite database (WAL mode) holding settings, a small
//!   response cache and the queue of pending tracker updates
//!   (which must survive restarts and network failures).
//! * [`secrets`]: access tokens in the OS keychain (Windows Credential Manager,
//!   macOS Keychain, Secret Service on Linux), with an explicit in-memory
//!   fallback. Tokens are never written to plain files.
//!
//! The API is synchronous and every call is short (one small transaction).
//! `Store` is `Clone + Send + Sync`; clones share one connection behind a
//! mutex, so it can be used from the UI thread and from tokio tasks alike.
//! From async code, wrapping calls in `spawn_blocking` is optional for these
//! tiny queries but recommended for [`secrets`], whose OS calls may block
//! (e.g. an unlock prompt).
//!
//! Time is passed in explicitly where it matters (`*_at` variants taking unix
//! seconds) so tests can inject a clock; the plain variants use [`unix_now`].

mod cache;
mod error;
mod queue;
pub mod rescue;
pub mod secrets;
mod settings;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::Connection;

pub use error::{Error, Result};
pub use queue::{
    BACKOFF_BASE, BACKOFF_MAX, DEDUPE_WINDOW, HistoryEntry, HistoryStatus, PendingUpdate, Revised,
    SERVICE_ANILIST, SERVICE_MAL, SERVICE_SIMKL, backoff_delay,
};

/// Current time as unix seconds.
pub fn unix_now() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// How long a connection waits on a lock held by another connection
/// (e.g. a second process) before failing with `SQLITE_BUSY`.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Schema migrations, applied in order. `PRAGMA user_version` stores how many
/// have been applied. Never edit an entry once released; append a new one.
const MIGRATIONS: &[&str] = &[
    // 1: initial schema
    "
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) STRICT;

    CREATE TABLE cache (
        key       TEXT PRIMARY KEY NOT NULL,
        value     BLOB NOT NULL,
        size      INTEGER NOT NULL,
        stored_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX cache_stored_at ON cache(stored_at);

    CREATE TABLE tracker_queue (
        id              INTEGER PRIMARY KEY AUTOINCREMENT,
        service         TEXT NOT NULL,
        dedupe_key      TEXT NOT NULL UNIQUE,
        payload         TEXT NOT NULL,
        created_at      INTEGER NOT NULL,
        attempts        INTEGER NOT NULL DEFAULT 0,
        next_attempt_at INTEGER NOT NULL,
        last_error      TEXT
    ) STRICT;
    CREATE INDEX tracker_queue_due ON tracker_queue(next_attempt_at, id);

    CREATE TABLE tracker_history (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        queue_id    INTEGER NOT NULL,
        service     TEXT NOT NULL,
        dedupe_key  TEXT NOT NULL,
        payload     TEXT NOT NULL,
        status      TEXT NOT NULL CHECK (status IN ('done', 'failed')),
        attempts    INTEGER NOT NULL,
        last_error  TEXT,
        created_at  INTEGER NOT NULL,
        finished_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX tracker_history_dedupe ON tracker_history(dedupe_key, finished_at);
    ",
];

/// Copies the database at `from` to `to`, with everything still in its WAL
/// file. `from` is left as it is. `to` appears only once the copy is
/// complete, so a copy cut short is simply made again next time.
pub fn copy_database(from: &Path, to: &Path) -> Result<()> {
    copy(from, to, "")
}

/// [`copy_database`], with `change` (SQL) made to the copy before it appears.
fn copy(from: &Path, to: &Path, change: &str) -> Result<()> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    // Not CREATE: a missing `from` is an error, not an empty database.
    let source = Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    source.busy_timeout(BUSY_TIMEOUT)?;
    let mut copy = Connection::open(&tmp)?;
    // -1: every page in one step, so nothing can change halfway.
    let step = rusqlite::backup::Backup::new(&source, &mut copy)?.step(-1)?;
    if step != rusqlite::backup::StepResult::Done {
        return Err(std::io::Error::other("the database is in use").into());
    }
    copy.execute_batch(change)?;
    copy.close().map_err(|(_, e)| e)?;
    std::fs::rename(&tmp, to)?;
    Ok(())
}

/// Handle to the Kuragari SQLite database. Cheap to clone; clones share one
/// connection.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Open (or create) the database at `path`, creating parent directories,
    /// enabling WAL mode and applying pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // journal_mode returns the resulting mode as a row.
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            // Some filesystems (e.g. network shares) refuse WAL; the store
            // still works in the default rollback-journal mode.
            log_warn(&format!("SQLite WAL mode unavailable, using {mode}"));
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    /// A private in-memory database (for tests and as a last resort).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Schema version (number of applied migrations).
    pub fn schema_version(&self) -> Result<u32> {
        let conn = self.lock();
        Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock cannot leave the connection in a
        // half-written state (every write is one transaction), so recover.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let target = MIGRATIONS.len() as u32;
    loop {
        // Read the version inside an IMMEDIATE transaction so two processes
        // opening the same file at once cannot both apply a migration.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: u32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if current > target {
            return Err(Error::SchemaTooNew {
                found: current,
                supported: target,
            });
        }
        if current == target {
            return Ok(());
        }
        tx.execute_batch(MIGRATIONS[current as usize])?;
        tx.pragma_update(None, "user_version", current + 1)?;
        tx.commit()?;
    }
}

fn log_warn(msg: &str) {
    eprintln!("[store] warning: {msg}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/deeper/kuragari.db");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as u32);
        let mode: String = s
            .lock()
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        drop(s);
        // Re-open: no migration re-run (would fail on CREATE TABLE).
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as u32);
    }

    #[test]
    fn copy_database_includes_the_wal_and_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.db"), dir.path().join("b.db"));
        let a = Store::open(&from).unwrap();
        a.set("k", &"v").unwrap();
        // Left over from a copy that was cut short.
        std::fs::write(dir.path().join("b.db.tmp"), "junk").unwrap();
        // `a` is still open, so its last write is only in the WAL file.
        copy_database(&from, &to).unwrap();
        let b = Store::open(&to).unwrap();
        assert_eq!(b.schema_version().unwrap(), MIGRATIONS.len() as u32);
        assert_eq!(b.get::<String>("k").unwrap().as_deref(), Some("v"));
        assert_eq!(a.get::<String>("k").unwrap().as_deref(), Some("v"));
        assert!(copy_database(&dir.path().join("none.db"), &dir.path().join("c.db")).is_err());
        assert!(!dir.path().join("c.db").exists() && !dir.path().join("none.db").exists());
    }

    #[test]
    fn refuses_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", 999).unwrap();
        }
        match Store::open(&path) {
            Err(Error::SchemaTooNew { found: 999, .. }) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn store_is_send_sync_clone() {
        fn check<T: Send + Sync + Clone + 'static>() {}
        check::<Store>();
        check::<secrets::Secrets>();
    }
}
