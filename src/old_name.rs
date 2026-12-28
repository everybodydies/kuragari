//! What the app saved while it was called rfin.
//!
//! The first start as Kuragari copies rfin's database (settings, accounts,
//! the download list, the tracker queue) and takes over its image cache.
//! rfin's own database is then renamed and stays as a backup: an rfin that
//! is started again would otherwise send the same tracker updates and
//! resume the same downloads a second time. Saved sign-ins are
//! found by `store::secrets`, and downloaded files stay where they are:
//! the download list holds their full paths.

use std::path::{Path, PathBuf};

use crate::app::Paths;
use crate::instance::{self, InstanceLock};

const OLD_DB: &str = "rfin.sqlite3";
const OLD_DB_BACKUP: &str = "rfin.sqlite3.backup";
const OLD_LOCK: &str = "rfin.lock";

/// Brings rfin's data over if Kuragari has none yet. Call before opening
/// the store. Hold the returned lock while the app runs: it keeps an rfin
/// that is still in use from writing to the same downloads folder.
pub fn carry_over(paths: &Paths) -> anyhow::Result<Option<InstanceLock>> {
    match directories::ProjectDirs::from("", "", "rfin") {
        Some(old) => carry_over_from(old.data_dir(), old.cache_dir(), paths),
        None => Ok(None),
    }
}

/// The addresses Jellyfin gives with a media source carry the access token.
/// Older versions saved them with each download.
const TOKEN_FIELDS: &[&str] = &["DeliveryUrl", "TranscodingUrl"];
const TOKENS_REMOVED: &str = "downloads.tokens_removed";

/// Takes the access tokens older versions saved with downloads out of the
/// database, and out of rfin's. Call before the download list is read, with
/// the lock from [`carry_over`] held.
pub fn remove_saved_tokens(store: &store::Store) {
    if let Err(e) = store.purge_fields(TOKEN_FIELDS, TOKENS_REMOVED) {
        log::warn!("couldn't clean up the saved downloads, trying again next time: {e}");
    }
    let Some(old) = directories::ProjectDirs::from("", "", "rfin") else { return };
    if let Err(e) = clean_old(old.data_dir()) {
        log::warn!("couldn't clean up rfin's old database, trying again next time: {e}");
    }
}

/// rfin's own database is there too if it couldn't be renamed, or if rfin
/// was started again.
fn clean_old(old_data: &Path) -> store::Result<()> {
    for name in [OLD_DB_BACKUP, OLD_DB] {
        let db = old_data.join(name);
        if db.exists() {
            store::Store::open(db)?.purge_fields(TOKEN_FIELDS, TOKENS_REMOVED)?;
        }
    }
    Ok(())
}

fn carry_over_from(
    old_data: &Path,
    old_cache: &Path,
    paths: &Paths,
) -> anyhow::Result<Option<InstanceLock>> {
    let old_db = old_data.join(OLD_DB);
    if !old_db.exists() {
        return Ok(None);
    }
    let lock = match instance::acquire_file(&old_data.join(OLD_LOCK)) {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => anyhow::bail!("rfin is Kuragari's old version, and it's still open. Quit it, then start Kuragari again."),
        // Same as for Kuragari's own lock: carry on without one.
        Err(e) => {
            eprintln!("[kuragari] couldn't check for a running rfin, carrying on: {e}");
            None
        }
    };
    let db = paths.data_dir.join(crate::DB_FILE);
    if !db.exists() {
        // Stop on failure: starting empty would look like everything was
        // lost, and the next start would no longer try.
        store::copy_database(&old_db, &db)
            .map_err(|e| anyhow::anyhow!("copying your rfin settings from {} failed: {e}", old_db.display()))?;
        if let Err(e) = std::fs::rename(&old_db, old_data.join(OLD_DB_BACKUP)) {
            eprintln!("[kuragari] couldn't set rfin's database aside: {e}");
        }
        for name in ["images", "anime-lists"] {
            let (from, to) = (old_cache.join(name), paths.cache_dir.join(name));
            // Only a cache: whatever can't be moved is downloaded again.
            if from.exists() && !to.exists() {
                let _ = std::fs::rename(from, to);
            }
        }
    }
    Ok(lock)
}

/// The default downloads folder in `videos`: "Kuragari", or "rfin" for
/// someone who already has downloads there, so a show isn't split over two
/// folders.
pub fn downloads_dir(videos: &Path) -> PathBuf {
    let (new, old) = (videos.join("Kuragari"), videos.join("rfin"));
    if !new.exists() && old.is_dir() { old } else { new }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kuragari-old-name-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn new_paths(root: &Path) -> Paths {
        let paths = Paths { data_dir: root.join("data"), cache_dir: root.join("cache") };
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        std::fs::create_dir_all(&paths.cache_dir).unwrap();
        paths
    }

    #[test]
    fn brings_settings_and_cache_over_once() {
        let root = temp("carry");
        let (old_data, old_cache) = (root.join("rfin-data"), root.join("rfin-cache"));
        std::fs::create_dir_all(old_cache.join("images")).unwrap();
        std::fs::write(old_cache.join("images/a"), "a").unwrap();
        let open_old = || store::Store::open(old_data.join(OLD_DB)).unwrap();
        open_old().set("device_id", &"same").unwrap();
        let paths = new_paths(&root);
        let device_id = || {
            let new = store::Store::open(paths.data_dir.join(crate::DB_FILE)).unwrap();
            new.get::<String>("device_id").unwrap()
        };

        let lock = carry_over_from(&old_data, &old_cache, &paths).unwrap();
        assert!(lock.is_some());
        assert_eq!(device_id().as_deref(), Some("same"));
        assert!(paths.cache_dir.join("images/a").exists());
        assert!(!old_data.join(OLD_DB).exists() && old_data.join(OLD_DB_BACKUP).exists());
        drop(lock);

        // Someone goes back to rfin, which starts empty: its data is left
        // alone from now on, and the two still don't run side by side.
        open_old().set("device_id", &"other").unwrap();
        let lock = carry_over_from(&old_data, &old_cache, &paths).unwrap();
        assert_eq!(device_id().as_deref(), Some("same"));
        assert_eq!(open_old().get::<String>("device_id").unwrap().as_deref(), Some("other"));
        let refused = carry_over_from(&old_data, &old_cache, &paths).unwrap_err();
        assert!(refused.to_string().contains("still open"), "{refused}");
        drop(lock);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_tokens_from_the_old_databases() {
        let root = temp("tokens");
        clean_old(&root).unwrap();
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let entry = serde_json::json!([{"id": "a", "media_source": {
            "Id": "s", "TranscodingUrl": "/v?ApiKey=SECRET", "MediaStreams": [{"Index": 2, "DeliveryUrl": "/s?ApiKey=SECRET"}]
        }}]);
        let open = |name: &str| store::Store::open(root.join(name)).unwrap();
        for name in [OLD_DB, OLD_DB_BACKUP] {
            open(name).set("downloads", &entry).unwrap();
        }
        clean_old(&root).unwrap();
        let left = serde_json::json!([{"id": "a", "media_source": {"Id": "s", "MediaStreams": [{"Index": 2}]}}]);
        for name in [OLD_DB, OLD_DB_BACKUP] {
            assert_eq!(open(name).get::<serde_json::Value>("downloads").unwrap().as_ref(), Some(&left));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_install_has_nothing_to_bring_over() {
        let root = temp("fresh");
        let paths = new_paths(&root);
        assert!(carry_over_from(&root.join("none"), &root.join("none"), &paths).unwrap().is_none());
        assert!(!root.join("none").exists() && !paths.data_dir.join(crate::DB_FILE).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_copy_is_an_error_and_is_tried_again() {
        let root = temp("broken");
        let old_data = root.join("rfin-data");
        std::fs::create_dir_all(&old_data).unwrap();
        std::fs::write(old_data.join(OLD_DB), "not a database, but long enough to be read as one".repeat(20)).unwrap();
        let paths = new_paths(&root);
        assert!(carry_over_from(&old_data, &root, &paths).is_err());
        assert!(!paths.data_dir.join(crate::DB_FILE).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_an_existing_downloads_folder() {
        let videos = temp("videos");
        assert_eq!(downloads_dir(&videos), videos.join("Kuragari"));
        std::fs::create_dir(videos.join("rfin")).unwrap();
        assert_eq!(downloads_dir(&videos), videos.join("rfin"));
        std::fs::create_dir(videos.join("Kuragari")).unwrap();
        assert_eq!(downloads_dir(&videos), videos.join("Kuragari"));
        let _ = std::fs::remove_dir_all(&videos);
    }
}
