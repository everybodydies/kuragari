//! Key/value settings stored as JSON.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Result, Store};

impl Store {
    /// Read a setting. `Ok(None)` if it was never set.
    /// A stored value that no longer deserializes as `T` is an error
    /// ([`crate::Error::Json`]); callers usually fall back to a default.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let raw: Option<String> = self
            .lock()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    /// Write (insert or replace) a setting.
    pub fn set<T: Serialize + ?Sized>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        self.lock().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, json],
        )?;
        Ok(())
    }

    /// Write several settings in one transaction: all of them land, or
    /// none do (a crash between two plain `set`s could leave them out of
    /// step).
    pub fn set_all(&self, values: &[(&str, &serde_json::Value)]) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for (key, value) in values {
            let json = serde_json::to_string(value)?;
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, json],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove a setting. Returns whether it existed.
    pub fn delete(&self, key: &str) -> Result<bool> {
        Ok(self
            .lock()
            .execute("DELETE FROM settings WHERE key = ?1", [key])?
            > 0)
    }

    /// Removes the object fields named in `fields` from every setting, at
    /// any depth, and rewrites the file so that nothing of them stays in its
    /// free space. For data that should never have been saved.
    ///
    /// Does it once per database: `done_key` is the setting that says it is
    /// done. Returns whether it ran now. After an error it is still to do.
    pub fn purge_fields(&self, fields: &[&str], done_key: &str) -> Result<bool> {
        if self.get::<bool>(done_key)?.unwrap_or(false) {
            return Ok(false);
        }
        {
            let mut conn = self.lock();
            let tx = conn.transaction()?;
            let rows: Vec<(String, String)> = tx
                .prepare("SELECT key, value FROM settings")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (key, raw) in rows {
                if !fields.iter().any(|f| raw.contains(f)) {
                    continue;
                }
                // Not JSON: nothing can read it, so it isn't touched.
                let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
                if remove_fields(&mut value, fields) {
                    tx.execute("UPDATE settings SET value = ?2 WHERE key = ?1", params![key, value.to_string()])?;
                }
            }
            tx.commit()?;
            // Older copies of the values are still in unused pages and in
            // the WAL file.
            conn.execute_batch("VACUUM")?;
            let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
            if busy != 0 {
                return Err(std::io::Error::other("the database is in use").into());
            }
        }
        self.set(done_key, &true)?;
        Ok(true)
    }
}

/// Whether anything was removed.
fn remove_fields(value: &mut serde_json::Value, fields: &[&str]) -> bool {
    let mut removed = false;
    match value {
        serde_json::Value::Object(map) => {
            for f in fields {
                removed |= map.remove(*f).is_some();
            }
            for v in map.values_mut() {
                removed |= remove_fields(v, fields);
            }
        }
        serde_json::Value::Array(list) => {
            for v in list {
                removed |= remove_fields(v, fields);
            }
        }
        _ => {}
    }
    removed
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use crate::{Error, Store};

    #[derive(Debug, PartialEq, serde::Serialize, Deserialize)]
    struct Server {
        url: String,
        user_id: String,
        port: Option<u16>,
    }

    #[test]
    fn set_all_writes_together() {
        let store = Store::open_in_memory().unwrap();
        store.set("a", &1).unwrap();
        let list = serde_json::json!([{"id": "x"}]);
        let trash = serde_json::json!([]);
        store.set_all(&[("a", &list), ("b", &trash)]).unwrap();
        assert_eq!(store.get::<serde_json::Value>("a").unwrap(), Some(list));
        assert_eq!(store.get::<serde_json::Value>("b").unwrap(), Some(trash));
        store.set_all(&[]).unwrap();
    }

    #[test]
    fn roundtrip_and_overwrite() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.get::<String>("missing").unwrap(), None);

        let v = Server {
            url: "https://jf.example".into(),
            user_id: "abc".into(),
            port: None,
        };
        s.set("server", &v).unwrap();
        assert_eq!(s.get::<Server>("server").unwrap(), Some(v));

        s.set("volume", &0.5f64).unwrap();
        s.set("volume", &0.75f64).unwrap();
        assert_eq!(s.get::<f64>("volume").unwrap(), Some(0.75));

        s.set("name", "plain str").unwrap();
        assert_eq!(
            s.get::<String>("name").unwrap().as_deref(),
            Some("plain str")
        );

        assert!(s.delete("volume").unwrap());
        assert!(!s.delete("volume").unwrap());
        assert_eq!(s.get::<f64>("volume").unwrap(), None);
    }

    #[test]
    fn wrong_type_is_json_error() {
        let s = Store::open_in_memory().unwrap();
        s.set("x", "text").unwrap();
        assert!(matches!(s.get::<u32>("x"), Err(Error::Json(_))));
    }

    /// Nothing of a purged value is left in any of the database's files,
    /// even while it is open.
    #[test]
    fn purge_fields_leaves_no_trace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let on_disk = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .flat_map(|f| std::fs::read(f.unwrap().path()).unwrap())
                .collect::<Vec<u8>>()
        };
        let holds = |text: &str| on_disk().windows(text.len()).any(|w| w == text.as_bytes());
        let s = Store::open(&path).unwrap();
        let entry = |n: u64| serde_json::json!({"id": n, "streams": [{"Url": format!("/a?key=SECRET{n}"), "Codec": "srt"}]});
        // Long enough to fill pages of its own, then made shorter: the old
        // copy stays behind in free pages.
        s.set("list", &(0..500).map(entry).collect::<Vec<_>>()).unwrap();
        s.set("list", &[entry(1)]).unwrap();
        s.set("other", "about a Url").unwrap();
        s.set("big", &u64::MAX).unwrap();
        assert!(holds("SECRET"));

        assert!(s.purge_fields(&["Url"], "purged").unwrap());
        assert!(!holds("SECRET"));
        let kept = serde_json::json!([{"id": 1, "streams": [{"Codec": "srt"}]}]);
        assert_eq!(s.get::<serde_json::Value>("list").unwrap(), Some(kept));
        assert_eq!(s.get::<String>("other").unwrap().as_deref(), Some("about a Url"));
        assert_eq!(s.get::<u64>("big").unwrap(), Some(u64::MAX));
        assert!(!s.purge_fields(&["Url"], "purged").unwrap(), "only once");
    }

    #[test]
    fn persists_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        Store::open(&path)
            .unwrap()
            .set("k", &vec![1, 2, 3])
            .unwrap();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get::<Vec<i32>>("k").unwrap(), Some(vec![1, 2, 3]));
    }
}
