//! One Kuragari at a time per data folder.
//!
//! Two copies would resume the same downloads into the same `.part` files
//! and overwrite each other's saved state, so the second one to start
//! stops. The lock is an OS file lock on `kuragari.lock` in the data folder:
//! it is released when the process ends, even after a crash, so a stale
//! lock file never blocks a new start.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;

const LOCK_FILE: &str = "kuragari.lock";

/// Held for as long as Kuragari runs; dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// Takes the single-instance lock in `data_dir`. `Ok(None)`: another Kuragari
/// holds it. `Err`: the lock file couldn't be opened or locked (e.g. a file
/// system without locks); callers should carry on rather than refuse to
/// start.
pub fn acquire(data_dir: &Path) -> std::io::Result<Option<InstanceLock>> {
    acquire_file(&data_dir.join(LOCK_FILE))
}

/// [`acquire`] on a lock file by its full path.
pub fn acquire_file(path: &Path) -> std::io::Result<Option<InstanceLock>> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // For people looking at the folder; the lock itself is what counts.
    let _ = file.set_len(0);
    let _ = writeln!(file, "{}", std::process::id());
    Ok(Some(InstanceLock { _file: file }))
}

/// Message for the second copy, which then quits.
pub const ALREADY_RUNNING: &str = "Kuragari is already running.";

/// [`acquire`] for `main`: quits when another Kuragari runs in `data_dir`;
/// carries on without a lock when locking isn't possible there.
pub fn acquire_or_exit(data_dir: &Path) -> Option<InstanceLock> {
    match acquire(data_dir) {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            // Runs before the logger starts.
            eprintln!("[kuragari] {ALREADY_RUNNING}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("[kuragari] couldn't check for another running Kuragari, carrying on: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_lock_is_refused_until_the_first_is_dropped() {
        let dir = std::env::temp_dir().join(format!("kuragari-instance-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = acquire(&dir).unwrap();
        assert!(first.is_some());
        assert!(acquire(&dir).unwrap().is_none());
        drop(first);
        assert!(acquire(&dir).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
