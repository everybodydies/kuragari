//! Small response cache (home rows, library pages) so the app can show
//! something instantly on start, then refresh from the network.

use std::time::Duration;

use rusqlite::{OptionalExtension, params};

use crate::{Result, Store, unix_now};

impl Store {
    /// Cached bytes for `key` if stored less than `max_age` ago.
    pub fn cache_get(&self, key: &str, max_age: Duration) -> Result<Option<Vec<u8>>> {
        self.cache_get_at(key, max_age, unix_now())
    }

    /// [`Store::cache_get`] with an explicit clock (unix seconds).
    pub fn cache_get_at(&self, key: &str, max_age: Duration, now: i64) -> Result<Option<Vec<u8>>> {
        Ok(match self.cache_get_with_age_at(key, now)? {
            Some((bytes, age)) if age <= max_age => Some(bytes),
            _ => None,
        })
    }

    /// Cached bytes for `key` regardless of age, with their age. Use this for
    /// "show stale data, then refresh".
    pub fn cache_get_with_age(&self, key: &str) -> Result<Option<(Vec<u8>, Duration)>> {
        self.cache_get_with_age_at(key, unix_now())
    }

    /// [`Store::cache_get_with_age`] with an explicit clock (unix seconds).
    pub fn cache_get_with_age_at(
        &self,
        key: &str,
        now: i64,
    ) -> Result<Option<(Vec<u8>, Duration)>> {
        let row: Option<(Vec<u8>, i64)> = self
            .lock()
            .query_row(
                "SELECT value, stored_at FROM cache WHERE key = ?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(bytes, stored_at)| {
            let age = Duration::from_secs(now.saturating_sub(stored_at).max(0) as u64);
            (bytes, age)
        }))
    }

    /// Store (or replace) a cache entry.
    pub fn cache_put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        self.cache_put_at(key, bytes, unix_now())
    }

    /// [`Store::cache_put`] with an explicit clock (unix seconds).
    pub fn cache_put_at(&self, key: &str, bytes: &[u8], now: i64) -> Result<()> {
        self.lock().execute(
            "INSERT INTO cache (key, value, size, stored_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value, size = excluded.size, stored_at = excluded.stored_at",
            params![key, bytes, bytes.len() as i64, now],
        )?;
        Ok(())
    }

    /// Remove one cache entry. Returns whether it existed.
    pub fn cache_delete(&self, key: &str) -> Result<bool> {
        Ok(self
            .lock()
            .execute("DELETE FROM cache WHERE key = ?1", [key])?
            > 0)
    }

    /// Remove every entry whose key starts with `prefix` (`""` clears all,
    /// e.g. on sign-out). Case-sensitive. Returns the number removed.
    pub fn cache_clear(&self, prefix: &str) -> Result<usize> {
        // Not LIKE: that ignores ASCII case and needs wildcard escaping.
        Ok(self.lock().execute(
            "DELETE FROM cache WHERE substr(key, 1, length(?1)) = ?1",
            [prefix],
        )?)
    }

    /// Total bytes of cached values.
    pub fn cache_size(&self) -> Result<u64> {
        let n: i64 =
            self.lock()
                .query_row("SELECT COALESCE(SUM(size), 0) FROM cache", [], |r| r.get(0))?;
        Ok(n as u64)
    }

    /// Remove every entry whose key starts with `prefix` but not with `but`.
    pub fn cache_clear_but(&self, prefix: &str, but: &str) -> Result<usize> {
        Ok(self.lock().execute(
            "DELETE FROM cache WHERE substr(key, 1, length(?1)) = ?1 AND substr(key, 1, length(?2)) <> ?2",
            [prefix, but],
        )?)
    }

    /// Delete the oldest entries whose key starts with `prefix` (`""` for
    /// any) until their total value size is at most `max_bytes`. Returns the
    /// number of entries removed.
    pub fn cache_prune(&self, prefix: &str, max_bytes: u64) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let total: i64 =
            tx.query_row("SELECT COALESCE(SUM(size), 0) FROM cache WHERE substr(key, 1, length(?1)) = ?1", [prefix], |r| r.get(0))?;
        let mut excess = total - max_bytes.min(i64::MAX as u64) as i64;
        let mut removed = 0;
        if excess > 0 {
            let victims: Vec<(String, i64)> = {
                let mut stmt =
                    tx.prepare("SELECT key, size FROM cache WHERE substr(key, 1, length(?1)) = ?1 ORDER BY stored_at ASC, key ASC")?;
                let rows = stmt.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?;
                let mut out = Vec::new();
                for row in rows {
                    let (key, size) = row?;
                    if excess <= 0 {
                        break;
                    }
                    excess -= size;
                    out.push((key, size));
                }
                out
            };
            let mut del = tx.prepare("DELETE FROM cache WHERE key = ?1")?;
            for (key, _) in &victims {
                removed += del.execute([key])?;
            }
        }
        tx.commit()?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::Store;

    #[test]
    fn get_respects_max_age() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put_at("home", b"{\"rows\":[]}", 1_000).unwrap();
        let hour = Duration::from_secs(3600);
        assert_eq!(
            s.cache_get_at("home", hour, 1_000 + 3600)
                .unwrap()
                .as_deref(),
            Some(&b"{\"rows\":[]}"[..])
        );
        assert_eq!(s.cache_get_at("home", hour, 1_000 + 3601).unwrap(), None);
        let (bytes, age) = s
            .cache_get_with_age_at("home", 1_000 + 7200)
            .unwrap()
            .unwrap();
        assert_eq!(bytes, b"{\"rows\":[]}");
        assert_eq!(age, Duration::from_secs(7200));
        assert_eq!(s.cache_get_at("nope", hour, 1_000).unwrap(), None);
    }

    #[test]
    fn put_replaces_and_real_clock_works() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put("k", b"one").unwrap();
        s.cache_put("k", b"two!").unwrap();
        assert_eq!(
            s.cache_get("k", Duration::from_secs(60))
                .unwrap()
                .as_deref(),
            Some(&b"two!"[..])
        );
        assert_eq!(s.cache_size().unwrap(), 4);
    }

    #[test]
    fn prune_removes_oldest_first() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put_at("a", &[0; 100], 1).unwrap();
        s.cache_put_at("b", &[0; 100], 2).unwrap();
        s.cache_put_at("c", &[0; 100], 3).unwrap();
        assert_eq!(s.cache_prune("", 1_000).unwrap(), 0);
        assert_eq!(s.cache_prune("", 150).unwrap(), 2);
        assert_eq!(s.cache_size().unwrap(), 100);
        let any = Duration::from_secs(u64::MAX / 4);
        assert!(s.cache_get_at("a", any, 10).unwrap().is_none());
        assert!(s.cache_get_at("b", any, 10).unwrap().is_none());
        assert!(s.cache_get_at("c", any, 10).unwrap().is_some());
        assert_eq!(s.cache_prune("", 0).unwrap(), 1);
        assert_eq!(s.cache_size().unwrap(), 0);
    }

    #[test]
    fn deleting_says_if_there_was_one() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put("a", b"1").unwrap();
        assert!(s.cache_delete("a").unwrap());
        assert!(!s.cache_delete("a").unwrap());
    }

    #[test]
    fn prune_and_clear_leave_other_prefixes() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put_at("score:1", &[0; 100], 1).unwrap();
        for (i, key) in ["a:1:x", "a:1:y", "a:2:x"].into_iter().enumerate() {
            s.cache_put_at(key, &[0; 100], 2 + i as i64).unwrap();
        }
        let has = |key: &str| s.cache_get_with_age(key).unwrap().is_some();
        assert_eq!(s.cache_prune("a:", 200).unwrap(), 1);
        assert_eq!(["score:1", "a:1:x", "a:1:y", "a:2:x"].map(has), [true, false, true, true]);
        assert_eq!(s.cache_clear_but("a:", "a:2:").unwrap(), 1);
        assert_eq!(["score:1", "a:1:y", "a:2:x"].map(has), [true, false, true]);
    }

    #[test]
    fn clear_by_prefix_escapes_wildcards() {
        let s = Store::open_in_memory().unwrap();
        s.cache_put("jf:home", b"1").unwrap();
        s.cache_put("jf:lib:1", b"1").unwrap();
        s.cache_put("jf_x", b"1").unwrap();
        s.cache_put("seerr:1", b"1").unwrap();
        assert_eq!(s.cache_clear("jf:").unwrap(), 2);
        assert_eq!(s.cache_clear("j_").unwrap(), 0);
        // Case-sensitive: "JF:" is another prefix.
        s.cache_put("JF:home", b"1").unwrap();
        assert_eq!(s.cache_clear("jf:").unwrap(), 0);
        assert!(s.cache_delete("JF:home").unwrap());
        // Non-ASCII prefixes work (length/substr count characters).
        s.cache_put("ü:1", b"1").unwrap();
        assert_eq!(s.cache_clear("ü:").unwrap(), 1);
        assert!(s.cache_delete("jf_x").unwrap());
        assert_eq!(s.cache_clear("").unwrap(), 1);
    }
}
