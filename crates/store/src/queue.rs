//! Durable queue of pending tracker updates (AniList, MyAnimeList, Simkl).
//!
//! Flow: when playback finishes, the app calls [`Store::enqueue`] with a
//! dedupe key such as `"simkl:episode:<jellyfin item id>"`. A worker
//! periodically takes [`Store::due`] items, posts them, then calls
//! [`Store::mark_done`] or [`Store::mark_failed`]. Items survive restarts;
//! failures back off exponentially (30 s, 60 s, 120 s, ... capped at 6 h).

use std::time::Duration;

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::Serialize;

use crate::{Result, Store, unix_now};

pub const SERVICE_SIMKL: &str = "simkl";
pub const SERVICE_ANILIST: &str = "anilist";
pub const SERVICE_MAL: &str = "mal";

/// First retry delay.
pub const BACKOFF_BASE: Duration = Duration::from_secs(30);
/// Longest retry delay.
pub const BACKOFF_MAX: Duration = Duration::from_secs(6 * 3600);
/// A dedupe key completed within this window cannot be enqueued again.
pub const DEDUPE_WINDOW: Duration = Duration::from_secs(24 * 3600);
/// History rows older than [`DEDUPE_WINDOW`] are trimmed to this many.
const HISTORY_KEEP: i64 = 500;

/// Delay before the next try after `attempts` failed attempts (`attempts >= 1`):
/// 30 s · 2^(attempts-1), capped at 6 h. `attempts == 0` gives zero.
pub fn backoff_delay(attempts: u32) -> Duration {
    if attempts == 0 {
        return Duration::ZERO;
    }
    let shift = (attempts - 1).min(32);
    let secs = BACKOFF_BASE.as_secs().saturating_mul(1u64 << shift);
    Duration::from_secs(secs.min(BACKOFF_MAX.as_secs()))
}

/// An item waiting to be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingUpdate {
    pub id: i64,
    pub service: String,
    pub dedupe_key: String,
    pub payload: serde_json::Value,
    /// Unix seconds.
    pub created_at: i64,
    /// Failed attempts so far.
    pub attempts: u32,
    /// Unix seconds; the item is due when `next_attempt_at <= now`.
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
}

impl PendingUpdate {
    /// Deserialize the payload into the caller's type.
    pub fn payload_as<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_value(self.payload.clone())?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStatus {
    Done,
    Failed,
}

impl HistoryStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// What an update becomes in [`Store::revise`].
#[derive(Debug, Clone, PartialEq)]
pub struct Revised {
    pub service: String,
    pub dedupe_key: String,
    pub payload: serde_json::Value,
}

/// A finished (sent or permanently failed) item.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: i64,
    pub service: String,
    pub dedupe_key: String,
    pub payload: serde_json::Value,
    pub status: HistoryStatus,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub finished_at: i64,
}

const PENDING_COLS: &str =
    "id, service, dedupe_key, payload, created_at, attempts, next_attempt_at, last_error";

/// A row whose `payload` is not valid JSON (outside corruption, a bad
/// restore). It must not block the rest of the queue.
struct BadRow {
    id: i64,
    raw: String,
    error: String,
}

/// `Err(BadRow)` for an undecodable payload; SQL errors stay SQL errors.
fn pending_from_row(r: &Row<'_>) -> rusqlite::Result<std::result::Result<PendingUpdate, BadRow>> {
    let id = r.get(0)?;
    let payload: String = r.get(3)?;
    let payload = match serde_json::from_str(&payload) {
        Ok(p) => p,
        Err(e) => {
            return Ok(Err(BadRow {
                id,
                raw: payload,
                error: e.to_string(),
            }));
        }
    };
    Ok(Ok(PendingUpdate {
        id,
        service: r.get(1)?,
        dedupe_key: r.get(2)?,
        payload,
        created_at: r.get(4)?,
        attempts: r.get(5)?,
        next_attempt_at: r.get(6)?,
        last_error: r.get(7)?,
    }))
}

/// Splits decoded rows from undecodable ones.
fn split_rows(
    rows: impl Iterator<Item = rusqlite::Result<std::result::Result<PendingUpdate, BadRow>>>,
) -> Result<(Vec<PendingUpdate>, Vec<BadRow>)> {
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for row in rows {
        match row? {
            Ok(p) => good.push(p),
            Err(b) => bad.push(b),
        }
    }
    Ok((good, bad))
}

impl Store {
    /// Queue an update. Returns `false` (and stores nothing) if an item with
    /// the same `dedupe_key` is already pending, or was sent successfully in
    /// the last 24 h.
    pub fn enqueue<P: Serialize + ?Sized>(
        &self,
        service: &str,
        dedupe_key: &str,
        payload: &P,
    ) -> Result<bool> {
        self.enqueue_at(service, dedupe_key, payload, unix_now())
    }

    /// [`Store::enqueue`] with an explicit clock (unix seconds).
    pub fn enqueue_at<P: Serialize + ?Sized>(
        &self,
        service: &str,
        dedupe_key: &str,
        payload: &P,
        now: i64,
    ) -> Result<bool> {
        let payload = serde_json::to_string(payload)?;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let recently_done: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracker_history
                           WHERE dedupe_key = ?1 AND status = 'done' AND finished_at > ?2)",
            params![dedupe_key, now - DEDUPE_WINDOW.as_secs() as i64],
            |r| r.get(0),
        )?;
        if recently_done {
            return Ok(false);
        }
        let inserted = tx.execute(
            "INSERT INTO tracker_queue (service, dedupe_key, payload, created_at, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(dedupe_key) DO NOTHING",
            params![service, dedupe_key, payload, now],
        )?;
        tx.commit()?;
        Ok(inserted == 1)
    }

    /// Queue an update that replaces any pending one with the same
    /// `dedupe_key` (its payload, attempts and error), e.g. a rating the user
    /// changed before the last one was sent. Unlike [`Store::enqueue`] it
    /// ignores the history: sending the same key again is the point.
    pub fn enqueue_replacing<P: Serialize + ?Sized>(
        &self,
        service: &str,
        dedupe_key: &str,
        payload: &P,
    ) -> Result<()> {
        self.enqueue_replacing_at(service, dedupe_key, payload, unix_now())
    }

    /// [`Store::enqueue_replacing`] with an explicit clock (unix seconds).
    pub fn enqueue_replacing_at<P: Serialize + ?Sized>(
        &self,
        service: &str,
        dedupe_key: &str,
        payload: &P,
        now: i64,
    ) -> Result<()> {
        let payload = serde_json::to_string(payload)?;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // A new row (new id), so a worker still sending the old one can't
        // mark this one done when it finishes.
        tx.execute("DELETE FROM tracker_queue WHERE dedupe_key = ?1", [dedupe_key])?;
        tx.execute(
            "INSERT INTO tracker_queue (service, dedupe_key, payload, created_at, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![service, dedupe_key, payload, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The pending item with this `dedupe_key`, if any. An item with an
    /// undecodable payload counts as none ([`Store::due`] quarantines it).
    pub fn pending_by_key(&self, dedupe_key: &str) -> Result<Option<PendingUpdate>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {PENDING_COLS} FROM tracker_queue WHERE dedupe_key = ?1"
        ))?;
        Ok(stmt
            .query_row([dedupe_key], pending_from_row)
            .optional()?
            .and_then(|r| r.ok()))
    }

    /// Items with `next_attempt_at <= now`, oldest-due first, at most `limit`.
    ///
    /// An item whose stored payload is not valid JSON is quarantined: it
    /// moves to history as `failed` (its raw text kept as a JSON string) and
    /// is left out, so it cannot block the queue. The result may then hold
    /// fewer than `limit` items even though more are due.
    pub fn due(&self, now: i64, limit: usize) -> Result<Vec<PendingUpdate>> {
        self.due_where("", "", now, limit)
    }

    /// Due items of one service only, like [`Store::due`] (including its
    /// quarantine of undecodable rows).
    pub fn due_for(&self, service: &str, now: i64, limit: usize) -> Result<Vec<PendingUpdate>> {
        self.due_where("service = ?3 AND", service, now, limit)
    }

    /// Due items of every service except `service`, like [`Store::due`].
    pub fn due_except(&self, service: &str, now: i64, limit: usize) -> Result<Vec<PendingUpdate>> {
        self.due_where("service != ?3 AND", service, now, limit)
    }

    /// Shared body of the `due*` queries. `filter` is an SQL prefix for the
    /// WHERE clause that may use `?3` (bound to `service`); empty for none.
    fn due_where(
        &self,
        filter: &str,
        service: &str,
        now: i64,
        limit: usize,
    ) -> Result<Vec<PendingUpdate>> {
        let mut conn = self.lock();
        let (good, bad) = {
            let sql = format!(
                "SELECT {PENDING_COLS} FROM tracker_queue
                 WHERE {filter} next_attempt_at <= ?1 ORDER BY next_attempt_at, id LIMIT ?2"
            );
            let mut stmt = conn.prepare_cached(&sql)?;
            let limit = limit.min(i64::MAX as usize) as i64;
            let rows = if filter.is_empty() {
                stmt.query_map(params![now, limit], pending_from_row)?
            } else {
                stmt.query_map(params![now, limit, service], pending_from_row)?
            };
            split_rows(rows)?
        };
        if !bad.is_empty() {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for b in bad {
                tx.execute(
                    "UPDATE tracker_queue SET payload = ?2 WHERE id = ?1",
                    params![b.id, serde_json::Value::String(b.raw).to_string()],
                )?;
                let error = format!("stored payload is not valid JSON: {}", b.error);
                move_to_history(&tx, b.id, HistoryStatus::Failed, Some(&error), now)?;
            }
            tx.commit()?;
        }
        Ok(good)
    }

    /// All pending items (for a status screen), oldest first. Items with an
    /// undecodable payload are skipped ([`Store::due`] quarantines them).
    pub fn pending(&self, limit: usize) -> Result<Vec<PendingUpdate>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {PENDING_COLS} FROM tracker_queue ORDER BY id LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit.min(i64::MAX as usize) as i64], pending_from_row)?;
        Ok(split_rows(rows)?.0)
    }

    /// Earliest `next_attempt_at` of any pending item, so a worker knows how
    /// long it may sleep.
    pub fn next_due_at(&self) -> Result<Option<i64>> {
        Ok(self
            .lock()
            .query_row("SELECT MIN(next_attempt_at) FROM tracker_queue", [], |r| {
                r.get(0)
            })?)
    }

    /// [`Store::next_due_at`] of one service.
    pub fn next_due_for(&self, service: &str) -> Result<Option<i64>> {
        let sql = "SELECT MIN(next_attempt_at) FROM tracker_queue WHERE service = ?1";
        Ok(self.lock().query_row(sql, [service], |r| r.get(0))?)
    }

    /// Number of pending items.
    pub fn pending_count(&self) -> Result<u64> {
        let n: i64 = self
            .lock()
            .query_row("SELECT COUNT(*) FROM tracker_queue", [], |r| r.get(0))?;
        Ok(n as u64)
    }

    /// The item was sent: move it to history as `done`. Returns `false` if no
    /// pending item has this id.
    pub fn mark_done(&self, id: i64) -> Result<bool> {
        self.mark_done_at(id, unix_now())
    }

    /// [`Store::mark_done`] with an explicit clock (unix seconds).
    pub fn mark_done_at(&self, id: i64, now: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let moved = move_to_history(&tx, id, HistoryStatus::Done, None, now)?;
        tx.commit()?;
        Ok(moved)
    }

    /// A send failed. If `retryable`, the attempt counter goes up and the item
    /// is rescheduled with exponential backoff ([`backoff_delay`]); otherwise
    /// it moves to history as `failed`. Returns `false` if no pending item has
    /// this id.
    pub fn mark_failed(&self, id: i64, error: &str, retryable: bool) -> Result<bool> {
        self.mark_failed_at(id, error, retryable, unix_now())
    }

    /// [`Store::mark_failed`] with an explicit clock (unix seconds).
    pub fn mark_failed_at(&self, id: i64, error: &str, retryable: bool, now: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let attempts: Option<u32> = tx
            .query_row(
                "SELECT attempts FROM tracker_queue WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(attempts) = attempts else {
            return Ok(false);
        };
        let attempts = attempts.saturating_add(1);
        if retryable {
            let next = now.saturating_add(backoff_delay(attempts).as_secs() as i64);
            tx.execute(
                "UPDATE tracker_queue SET attempts = ?2, next_attempt_at = ?3, last_error = ?4
                 WHERE id = ?1",
                params![id, attempts, next, error],
            )?;
        } else {
            tx.execute(
                "UPDATE tracker_queue SET attempts = ?2 WHERE id = ?1",
                params![id, attempts],
            )?;
            move_to_history(&tx, id, HistoryStatus::Failed, Some(error), now)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Make every pending item (of `service`, or all if `None`) due at `now`,
    /// e.g. after the network returns or the user signs in again. One whose
    /// payload has a `not_before` (unix seconds) isn't due before that.
    pub fn retry_now(&self, service: Option<&str>, now: i64) -> Result<usize> {
        Ok(self.lock().execute(
            "UPDATE tracker_queue SET next_attempt_at = ?1
             WHERE next_attempt_at > ?1 AND (?2 IS NULL OR service = ?2)
               AND CASE WHEN json_valid(payload) THEN coalesce(json_extract(payload, '$.not_before'), 0) ELSE 0 END <= ?1",
            params![now, service],
        )?)
    }

    /// Drop pending items of one service (e.g. when the user disconnects it).
    pub fn clear_pending(&self, service: &str) -> Result<usize> {
        Ok(self
            .lock()
            .execute("DELETE FROM tracker_queue WHERE service = ?1", [service])?)
    }

    /// Revises updates of `service` whose payload `about` picks, because what
    /// they were sent as was wrong. The pending ones are replaced by what
    /// `new` makes of them, and the ones sent no longer stop the same update
    /// from being queued again. All of it happens, or none.
    pub fn revise(
        &self,
        service: &str,
        about: impl Fn(&serde_json::Value) -> bool,
        new: impl Fn(&PendingUpdate) -> Vec<Revised>,
    ) -> Result<()> {
        let now = unix_now();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (mut old, _) = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {PENDING_COLS} FROM tracker_queue WHERE service = ?1 ORDER BY id"
            ))?;
            split_rows(stmt.query_map([service], pending_from_row)?)?
        };
        old.retain(|p| about(&p.payload));
        for p in &old {
            tx.execute("DELETE FROM tracker_queue WHERE id = ?1", [p.id])?;
        }
        for r in old.iter().flat_map(new) {
            tx.execute("DELETE FROM tracker_queue WHERE dedupe_key = ?1", [&r.dedupe_key])?;
            tx.execute(
                "INSERT INTO tracker_queue (service, dedupe_key, payload, created_at, next_attempt_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![r.service, r.dedupe_key, serde_json::to_string(&r.payload)?, now],
            )?;
        }
        forget_sent(&tx, service, about)?;
        tx.commit()?;
        Ok(())
    }

    /// Lets sent updates of `service` whose payload `about` picks be queued
    /// again, as [`Store::revise`] does; pending ones stay as they are.
    pub fn allow_again(&self, service: &str, about: impl Fn(&serde_json::Value) -> bool) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        forget_sent(&tx, service, about)?;
        tx.commit()?;
        Ok(())
    }

    /// Whether the item is still pending: it may have been revised since it
    /// was read.
    pub fn is_pending(&self, id: i64) -> Result<bool> {
        Ok(self.lock().query_row(
            "SELECT EXISTS(SELECT 1 FROM tracker_queue WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Most recent history entries, newest first. A row whose payload is
    /// not valid JSON is returned with the raw text as a JSON string.
    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, service, dedupe_key, payload, status, attempts, last_error,
                    created_at, finished_at
             FROM tracker_history ORDER BY finished_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit.min(i64::MAX as usize) as i64], |r| {
            let payload: String = r.get(3)?;
            let status: String = r.get(4)?;
            Ok(HistoryEntry {
                id: r.get(0)?,
                service: r.get(1)?,
                dedupe_key: r.get(2)?,
                payload: serde_json::from_str(&payload)
                    .unwrap_or(serde_json::Value::String(payload)),
                status: if status == "done" {
                    HistoryStatus::Done
                } else {
                    HistoryStatus::Failed
                },
                attempts: r.get(5)?,
                last_error: r.get(6)?,
                created_at: r.get(7)?,
                finished_at: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Takes the sent updates `about` picks out of the way of [`Store::enqueue`].
fn forget_sent(tx: &Transaction<'_>, service: &str, about: impl Fn(&serde_json::Value) -> bool) -> Result<()> {
    let sent: Vec<(i64, String)> = {
        let mut stmt = tx.prepare(
            "SELECT id, payload FROM tracker_history WHERE service = ?1 AND status = 'done'",
        )?;
        stmt.query_map([service], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (id, payload) in sent {
        if serde_json::from_str(&payload).is_ok_and(|p| about(&p)) {
            tx.execute(
                "UPDATE tracker_history SET dedupe_key = 'old:' || dedupe_key WHERE id = ?1",
                [id],
            )?;
        }
    }
    Ok(())
}

fn move_to_history(
    tx: &Transaction<'_>,
    id: i64,
    status: HistoryStatus,
    error: Option<&str>,
    now: i64,
) -> Result<bool> {
    let n = tx.execute(
        "INSERT INTO tracker_history
            (queue_id, service, dedupe_key, payload, status, attempts, last_error,
             created_at, finished_at)
         SELECT id, service, dedupe_key, payload, ?2, attempts, COALESCE(?3, last_error),
                created_at, ?4
         FROM tracker_queue WHERE id = ?1",
        params![id, status.as_str(), error, now],
    )?;
    if n == 0 {
        return Ok(false);
    }
    tx.execute("DELETE FROM tracker_queue WHERE id = ?1", [id])?;
    // Keep history small, but never drop rows still needed for dedupe.
    tx.execute(
        "DELETE FROM tracker_history
         WHERE finished_at <= ?1
           AND id NOT IN (SELECT id FROM tracker_history ORDER BY id DESC LIMIT ?2)",
        params![now - DEDUPE_WINDOW.as_secs() as i64, HISTORY_KEEP],
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn backoff_schedule() {
        let secs: Vec<u64> = (0..=12).map(|a| backoff_delay(a).as_secs()).collect();
        assert_eq!(
            secs,
            [
                0, 30, 60, 120, 240, 480, 960, 1920, 3840, 7680, 15360, 21600, 21600
            ]
        );
        assert_eq!(backoff_delay(u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn revised_updates_are_replaced_and_can_be_queued_again() {
        let s = Store::open_in_memory().unwrap();
        let p = |id: &str| json!({ "item_id": id });
        for id in ["sent", "waiting", "other"] {
            assert!(s.enqueue(SERVICE_SIMKL, id, &p(id)).unwrap());
        }
        assert!(s.enqueue(SERVICE_ANILIST, "a:waiting", &p("waiting")).unwrap());
        let sent = s.pending_by_key("sent").unwrap().unwrap();
        s.mark_done(sent.id).unwrap();
        let waiting = s.pending_by_key("waiting").unwrap().unwrap();
        s.revise(
            SERVICE_SIMKL,
            |p| p["item_id"] != "other",
            |old| vec![Revised { service: old.service.clone(), dedupe_key: old.dedupe_key.clone(), payload: p("new") }],
        )
        .unwrap();
        assert_eq!(s.pending_count().unwrap(), 3, "another item and service stay");
        assert_eq!(s.pending_by_key("waiting").unwrap().unwrap().payload, p("new"));
        assert!(!s.is_pending(waiting.id).unwrap(), "a worker holding the old one can tell");
        assert!(s.enqueue(SERVICE_SIMKL, "sent", &p("sent")).unwrap());
        s.mark_done(s.pending_by_key("sent").unwrap().unwrap().id).unwrap();
        s.allow_again(SERVICE_SIMKL, |p| p["item_id"] == "sent").unwrap();
        assert!(s.enqueue(SERVICE_SIMKL, "sent", &p("sent")).unwrap());
    }

    /// The ones without a clock of their own go by the time it is.
    #[test]
    fn what_happens_now_is_dated_now() {
        let s = Store::open_in_memory().unwrap();
        let before = unix_now();
        assert!(before > 1_700_000_000);
        s.enqueue_replacing(SERVICE_ANILIST, "a", &1).unwrap();
        let first = s.pending_by_key("a").unwrap().unwrap();
        assert!(s.is_pending(first.id).unwrap());
        assert_eq!(s.due(before - 1, 9).unwrap().len(), 0);
        assert!(s.mark_failed(first.id, "away", true).unwrap());
        let wait = BACKOFF_BASE.as_secs() as i64;
        assert_eq!((s.due(before + wait - 1, 9).unwrap().len(), s.due(unix_now() + wait, 9).unwrap().len()), (0, 1));
        assert!(s.mark_failed(first.id, "refused", false).unwrap());
        assert!(!s.is_pending(first.id).unwrap());
        assert!(!s.mark_failed(first.id, "refused", false).unwrap(), "it is gone");
        assert_eq!(s.history(9).unwrap().len(), 1);
    }

    #[test]
    fn enqueue_dedupes_pending_and_recent() {
        let s = Store::open_in_memory().unwrap();
        let key = "simkl:episode:abc";
        let p = json!({"tvdb": 1, "season": 1, "episode": 2});
        assert!(s.enqueue_at(SERVICE_SIMKL, key, &p, 100).unwrap());
        assert!(
            !s.enqueue_at(SERVICE_SIMKL, key, &p, 101).unwrap(),
            "already pending"
        );
        assert_eq!(s.pending_count().unwrap(), 1);

        let item = s.due(100, 10).unwrap().pop().unwrap();
        assert_eq!(item.payload, p);
        assert_eq!(item.attempts, 0);
        assert!(s.mark_done_at(item.id, 200).unwrap());
        assert!(!s.mark_done_at(item.id, 200).unwrap(), "already moved");
        assert_eq!(s.pending_count().unwrap(), 0);

        let day = DEDUPE_WINDOW.as_secs() as i64;
        assert!(
            !s.enqueue_at(SERVICE_SIMKL, key, &p, 200 + day - 1).unwrap(),
            "done < 24h ago"
        );
        assert!(
            s.enqueue_at(SERVICE_SIMKL, key, &p, 200 + day).unwrap(),
            "24h passed"
        );
        // a different key is independent
        assert!(
            s.enqueue_at(SERVICE_ANILIST, "anilist:episode:abc", &p, 300)
                .unwrap()
        );
    }

    #[test]
    fn failed_items_retry_with_backoff() {
        let s = Store::open_in_memory().unwrap();
        assert!(
            s.enqueue_at(SERVICE_ANILIST, "k", &json!({"m": 1}), 0)
                .unwrap()
        );
        let id = s.due(0, 1).unwrap()[0].id;

        let mut now = 0;
        for (attempt, delay) in [(1u32, 30i64), (2, 60), (3, 120), (4, 240)] {
            assert!(s.mark_failed_at(id, "HTTP 503", true, now).unwrap());
            assert!(
                s.due(now + delay - 1, 10).unwrap().is_empty(),
                "not yet due"
            );
            let item = s.due(now + delay, 10).unwrap().pop().unwrap();
            assert_eq!(item.attempts, attempt);
            assert_eq!(item.next_attempt_at, now + delay);
            assert_eq!(item.last_error.as_deref(), Some("HTTP 503"));
            now += delay;
        }
        assert_eq!(s.next_due_at().unwrap(), Some(now));

        // cap at 6 h
        for _ in 0..20 {
            s.mark_failed_at(id, "down", true, now).unwrap();
        }
        let item = &s.pending(10).unwrap()[0];
        assert_eq!(item.next_attempt_at - now, 6 * 3600);
        assert_eq!(item.attempts, 24);

        // retry_now brings it forward
        assert_eq!(s.retry_now(Some(SERVICE_SIMKL), now).unwrap(), 0);
        assert_eq!(s.retry_now(None, now).unwrap(), 1);
        assert_eq!(s.due(now, 10).unwrap().len(), 1);

        // non-retryable -> history as failed, and can be enqueued again
        assert!(s.mark_failed_at(id, "HTTP 401", false, now).unwrap());
        assert_eq!(s.pending_count().unwrap(), 0);
        let h = s.history(10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].status, HistoryStatus::Failed);
        assert_eq!(h[0].attempts, 25);
        assert_eq!(h[0].last_error.as_deref(), Some("HTTP 401"));
        assert!(
            s.enqueue_at(SERVICE_ANILIST, "k", &json!({"m": 1}), now)
                .unwrap()
        );
        assert!(!s.mark_failed_at(9999, "x", true, now).unwrap());
    }

    #[test]
    fn due_orders_and_limits() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..5 {
            s.enqueue_at("simkl", &format!("k{i}"), &json!(i), 10 - i)
                .unwrap();
        }
        let due = s.due(8, 2).unwrap();
        let keys: Vec<_> = due.iter().map(|d| d.dedupe_key.as_str()).collect();
        assert_eq!(keys, ["k4", "k3"]);
        assert_eq!(s.due(8, 100).unwrap().len(), 3);
        assert_eq!(due[0].payload_as::<i64>().unwrap(), 4);
        assert_eq!(s.clear_pending("simkl").unwrap(), 5);
        assert_eq!(s.next_due_at().unwrap(), None);
    }

    #[test]
    fn retry_now_respects_not_before_and_bad_rows() {
        let s = Store::open_in_memory().unwrap();
        let now = 1_000;
        for (key, payload) in [("bad", json!({})), ("waits", json!({ "not_before": now + 5 })), ("goes", json!({ "not_before": now }))] {
            s.enqueue_at(SERVICE_SIMKL, key, &payload, now + 10).unwrap();
        }
        s.lock().execute("UPDATE tracker_queue SET payload = '{not json' WHERE dedupe_key = 'bad'", []).unwrap();
        assert_eq!(s.retry_now(None, now).unwrap(), 2);
        assert_eq!(s.retry_now(None, now + 5).unwrap(), 1);
    }

    #[test]
    fn undecodable_payload_does_not_block_the_queue() {
        let s = Store::open_in_memory().unwrap();
        s.enqueue_at(SERVICE_SIMKL, "bad", &json!(1), 0).unwrap();
        s.enqueue_at(SERVICE_SIMKL, "good", &json!(2), 0).unwrap();
        s.lock()
            .execute(
                "UPDATE tracker_queue SET payload = '{not json' WHERE dedupe_key = 'bad'",
                [],
            )
            .unwrap();
        // Status screen: skipped, not an error.
        let keys: Vec<_> = s
            .pending(10)
            .unwrap()
            .into_iter()
            .map(|p| p.dedupe_key)
            .collect();
        assert_eq!(keys, ["good"]);
        // Worker: the good item comes through; the bad one is quarantined.
        let due = s.due(0, 10).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].dedupe_key, "good");
        assert_eq!(s.pending_count().unwrap(), 1);
        let h = s.history(10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].dedupe_key, "bad");
        assert_eq!(h[0].status, HistoryStatus::Failed);
        assert_eq!(h[0].payload, json!("{not json"));
        assert!(h[0].last_error.as_deref().unwrap().contains("not valid JSON"));
        // A corrupt history row doesn't break history() either.
        s.lock()
            .execute("UPDATE tracker_history SET payload = 'x{'", [])
            .unwrap();
        assert_eq!(s.history(10).unwrap()[0].payload, json!("x{"));
    }

    #[test]
    fn due_for_and_except_quarantine_bad_rows_too() {
        let s = Store::open_in_memory().unwrap();
        s.enqueue_at("simkl", "bad", &json!(1), 0).unwrap();
        s.enqueue_at("simkl", "good", &json!(2), 0).unwrap();
        s.enqueue_at("anilist", "bad2", &json!(3), 0).unwrap();
        s.lock()
            .execute("UPDATE tracker_queue SET payload = '{' WHERE dedupe_key LIKE 'bad%'", [])
            .unwrap();
        let keys = |v: Vec<PendingUpdate>| v.into_iter().map(|p| p.dedupe_key).collect::<Vec<_>>();
        assert_eq!(keys(s.due_for("simkl", 0, 10).unwrap()), ["good"]);
        assert!(s.pending_by_key("bad2").unwrap().is_none());
        assert!(s.due_except("simkl", 0, 10).unwrap().is_empty());
        assert_eq!(s.pending_count().unwrap(), 1);
        assert_eq!(s.history(10).unwrap().len(), 2);
    }

    #[test]
    fn due_for_and_except_split_by_service() {
        let s = Store::open_in_memory().unwrap();
        s.enqueue_at("simkl", "a", &json!(1), 1).unwrap();
        s.enqueue_at("later", "b", &json!(2), 2).unwrap();
        s.enqueue_at("anilist", "c", &json!(3), 3).unwrap();
        let only: Vec<_> = s.due_for("later", 10, 10).unwrap().into_iter().map(|d| d.dedupe_key).collect();
        assert_eq!(only, ["b"]);
        let rest: Vec<_> = s.due_except("later", 10, 10).unwrap().into_iter().map(|d| d.dedupe_key).collect();
        assert_eq!(rest, ["a", "c"]);
        assert!(s.due_for("later", 1, 10).unwrap().is_empty());
    }

    #[test]
    fn enqueue_replacing_overwrites_and_ignores_history() {
        let s = Store::open_in_memory().unwrap();
        s.enqueue_replacing_at("simkl", "rate:x", &json!({"r": 7}), 100).unwrap();
        let first = s.pending_by_key("rate:x").unwrap().unwrap();
        s.mark_failed_at(first.id, "offline", true, 100).unwrap();
        s.enqueue_replacing_at("simkl", "rate:x", &json!({"r": 9}), 110).unwrap();
        let p = s.pending_by_key("rate:x").unwrap().unwrap();
        assert_eq!(p.payload, json!({"r": 9}));
        assert_eq!((p.attempts, p.next_attempt_at, p.last_error.as_deref()), (0, 110, None));
        assert_eq!(s.pending_count().unwrap(), 1);
        assert_ne!(p.id, first.id, "a send of the old row can't finish the new one");
        assert!(!s.mark_done_at(first.id, 111).unwrap());
        // Sent: the same key can be queued again at once.
        s.mark_done_at(p.id, 120).unwrap();
        s.enqueue_replacing_at("simkl", "rate:x", &json!({"r": 4}), 130).unwrap();
        assert_eq!(s.pending_by_key("rate:x").unwrap().unwrap().payload, json!({"r": 4}));
        assert!(s.pending_by_key("nope").unwrap().is_none());
    }

    #[test]
    fn history_is_trimmed_but_keeps_dedupe_window() {
        let s = Store::open_in_memory().unwrap();
        let day = DEDUPE_WINDOW.as_secs() as i64;
        // 600 old completions
        for i in 0..600 {
            s.enqueue_at("simkl", &format!("old{i}"), &json!(null), 0)
                .unwrap();
        }
        for item in s.due(0, 1000).unwrap() {
            s.mark_done_at(item.id, 1).unwrap();
        }
        assert_eq!(
            s.history(10_000).unwrap().len(),
            600,
            "all within 24h: kept"
        );
        // one more, two days later: old rows beyond the newest 500 go
        s.enqueue_at("simkl", "new", &json!(null), 2 * day).unwrap();
        let id = s.due(2 * day, 1).unwrap()[0].id;
        s.mark_done_at(id, 2 * day).unwrap();
        let h = s.history(10_000).unwrap();
        assert_eq!(h.len(), HISTORY_KEEP as usize);
        assert_eq!(h[0].dedupe_key, "new");
        assert_eq!(h[0].status, HistoryStatus::Done);
    }
}
