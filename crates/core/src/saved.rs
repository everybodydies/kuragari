//! Opening what the app saved, also when the file was damaged.

use std::path::Path;

use serde_json::Value;
use store::Store;
use store::rescue::{self, Rescue};
use store::secrets::Secrets;

use crate::errors::log_failure;
use crate::{downloads, elsewhere, next_season};

const DEVICE_ID: &str = "device_id";
/// Requests that older versions kept for a Seerr that was away. They are
/// dropped: nobody expects them to go out any more.
const OLD_REQUESTS: &str = "seerr.unsent";

/// Opens the database at `path`, repaired if it was damaged. Show [`notice`]
/// once there is a screen.
pub fn open(path: impl AsRef<Path>) -> store::Result<Store> {
    let store = rescue::open(path, without_the_outdated)?;
    if let Err(e) = store.delete(OLD_REQUESTS) {
        log::warn!("dropping old Seerr requests: {e}");
    }
    Ok(store)
}

/// Takes out of an older copy what was only true then. It would be done a
/// second time: updates are sent, files deleted.
fn without_the_outdated(store: &Store) -> store::Result<()> {
    for key in [elsewhere::KNOWN, elsewhere::HERE, elsewhere::LOOKED, downloads::TRASH_KEY, downloads::MARKS_KEY, next_season::WAITING] {
        store.delete(key)?;
    }
    // Progress made offline, which would move what was watched since back.
    if let Some(Value::Array(mut list)) = store.get(downloads::KEY)? {
        for entry in &mut list {
            for waits in ["pending_sync", "unplaced"] {
                if let Some(waits) = entry.get_mut(waits) {
                    *waits = false.into();
                }
            }
        }
        store.set(downloads::KEY, &list)?;
    }
    Ok(())
}

/// What to tell the user about damage to the saved data, once.
pub fn notice(store: &Store) -> Option<String> {
    Some(match rescue::told(store)? {
        Rescue::Queue => "Kuragari's saved data was damaged. Updates that waited to go to Simkl or AniList may be missing there.".into(),
        Rescue::SinceCopy { hours } => format!(
            "Kuragari's saved data was damaged, so it went back to a copy from {} ago. Changes since then are gone.",
            age_text(hours)
        ),
        Rescue::All => "Kuragari's saved data was damaged beyond repair. Your settings, sign-in and list of downloads are gone.".into(),
    })
}

fn age_text(hours: u64) -> String {
    let (n, unit) = match hours {
        0 => return "less than an hour".into(),
        1..48 => (hours, "hour"),
        _ => (hours / 24, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// The id Jellyfin knows this install by. It stays the same between starts,
/// so the server doesn't list a new device each time.
pub fn device_id(store: &Store) -> String {
    match store.get::<String>(DEVICE_ID) {
        Ok(Some(id)) if !id.is_empty() => return id,
        Ok(_) => {}
        Err(e) => log::warn!("reading the device id: {e}"),
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    if let Err(e) = store.set(DEVICE_ID, &id) {
        log::warn!("saving the device id: {e}");
    }
    id
}

/// Saves a sign-in: `secret` in the keychain, and under `key` in the store
/// what it belongs to. If the store refuses, the keychain gets back what it
/// had, so no token stays behind that nothing points to.
pub fn save_sign_in<T: serde::Serialize>(secrets: &Secrets, store: &Store, secret_name: &str, secret: &str, key: &str, value: &T) -> store::Result<()> {
    let before = secrets.get(secret_name).ok().flatten();
    secrets.set(secret_name, secret)?;
    let saved = store.set(key, value);
    // Not if a newer sign-in has saved its own meanwhile.
    if saved.is_err() && secrets.get(secret_name).ok().flatten().as_deref() == Some(secret) {
        // Also if the earlier one couldn't be read: it is overwritten by
        // now, and the store still names its account, not this token's.
        match before {
            Some(before) => log_failure("putting the last sign-in back", secrets.set(secret_name, &before)),
            None => log_failure("forgetting the sign-in", secrets.delete(secret_name)),
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn says_how_old_the_copy_is() {
        for (hours, text) in [(0, "less than an hour"), (1, "1 hour"), (47, "47 hours"), (48, "2 days"), (100, "4 days")] {
            assert_eq!(age_text(hours), text);
        }
    }

    #[test]
    fn only_the_copy_forgets_what_was_true_then() {
        let dir = tempfile::tempdir().unwrap();
        let (path, copy) = (dir.path().join("k.db"), dir.path().join("k.db.copy"));
        let outdated = [elsewhere::KNOWN, elsewhere::HERE, elsewhere::LOOKED, downloads::TRASH_KEY, downloads::MARKS_KEY, next_season::WAITING];
        for path in [&copy, &path] {
            let s = Store::open(path).unwrap();
            outdated.iter().chain(&["prefs"]).for_each(|key| s.set(key, &1).unwrap());
            s.set(downloads::KEY, &json!([{ "id": "a", "pending_sync": true, "unplaced": true }, { "id": "b" }])).unwrap();
        }
        let s = open(&path).unwrap();
        assert!(outdated.iter().all(|key| s.get::<i32>(key).unwrap().is_some()));
        assert_eq!(notice(&s), None);
        drop(s);

        std::fs::write(&path, "junk".repeat(5000)).unwrap();
        let s = open(&path).unwrap();
        assert!(notice(&s).unwrap().contains("a copy from less than an hour ago"));
        assert_eq!(notice(&s), None, "said once");
        assert!(outdated.iter().all(|key| s.get::<i32>(key).unwrap().is_none()));
        assert_eq!(s.get::<i32>("prefs").unwrap(), Some(1));
        assert_eq!(s.get::<Value>(downloads::KEY).unwrap(), Some(json!([{ "id": "a", "pending_sync": false, "unplaced": false }, { "id": "b" }])));
    }

    #[test]
    fn requests_kept_by_older_versions_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k.db");
        Store::open(&path).unwrap().set(OLD_REQUESTS, &json!([{ "base": "http://h/", "tmdb_id": 5 }])).unwrap();
        assert_eq!(open(&path).unwrap().get::<Value>(OLD_REQUESTS).unwrap(), None);
    }

    #[test]
    fn an_unreadable_device_id_is_replaced_for_good() {
        let s = Store::open_in_memory().unwrap();
        s.set("device_id", &["not", "text"]).unwrap();
        let id = device_id(&s);
        assert_eq!(id.len(), 32);
        assert_eq!(device_id(&s), id);
    }


    /// A value the store can't write.
    struct Unwritable;
    impl serde::Serialize for Unwritable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("full"))
        }
    }

    #[test]
    fn no_token_stays_behind_when_the_account_is_not_saved() {
        let secrets = Secrets::in_memory();
        let store = Store::open_in_memory().unwrap();
        let secret = || secrets.get("test.sign-in").unwrap();

        assert!(save_sign_in(&secrets, &store, "test.sign-in", "new", "account", &Unwritable).is_err());
        assert_eq!(secret(), None);

        save_sign_in(&secrets, &store, "test.sign-in", "first", "account", &1).unwrap();
        assert_eq!(secret().as_deref(), Some("first"));
        assert_eq!(store.get::<i32>("account").unwrap(), Some(1));

        // The sign-in before it still works.
        assert!(save_sign_in(&secrets, &store, "test.sign-in", "second", "account", &Unwritable).is_err());
        assert_eq!(secret().as_deref(), Some("first"));
    }
}
