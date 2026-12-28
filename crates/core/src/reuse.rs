//! Answers kept for a while and shared: asking for something that is still
//! good, or already on its way, costs no second request.

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::time::Instant;

/// Past this many answers, expired ones are dropped as new ones come in.
const TIDY_AT: usize = 200;

enum Kept<V> {
    Good { until: Instant, value: V },
    /// Only for those who were already waiting when it failed.
    Failed { at: Instant, error: Arc<trackers::Error> },
}

/// One per key. Its lock is held while the answer is fetched, so whoever
/// else asks meanwhile waits for that answer.
type Slot<V> = Arc<tokio::sync::Mutex<Option<Kept<V>>>>;

/// Answers by key.
pub struct Reuse<K, V>(Mutex<HashMap<K, Slot<V>>>);

impl<K, V> Default for Reuse<K, V> {
    fn default() -> Self {
        Reuse(Mutex::new(HashMap::new()))
    }
}

impl<K: Eq + Hash + Clone, V: Clone> Reuse<K, V> {
    fn slots(&self) -> MutexGuard<'_, HashMap<K, Slot<V>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn slot(&self, key: &K) -> Slot<V> {
        let mut slots = self.slots();
        if slots.len() >= TIDY_AT && !slots.contains_key(key) {
            let now = Instant::now();
            // A locked slot is being fetched: keep it.
            slots.retain(|_, s| s.try_lock().map_or(true, |k| matches!(&*k, Some(Kept::Good { until, .. }) if *until > now)));
        }
        slots.entry(key.clone()).or_default().clone()
    }

    /// The kept answer for `key`, or what `fetch` gets, kept for `keep_for`
    /// of it. `fetch` only runs when there is none. An error goes to those
    /// waiting for this fetch and isn't kept.
    pub async fn get(
        &self,
        key: K,
        keep_for: impl FnOnce(&V) -> Duration,
        fetch: impl Future<Output = trackers::Result<V>>,
    ) -> Result<V, Arc<trackers::Error>> {
        let asked = Instant::now();
        let slot = self.slot(&key);
        let mut kept = slot.lock().await;
        match kept.as_ref() {
            Some(Kept::Good { until, value }) if *until > Instant::now() => return Ok(value.clone()),
            Some(Kept::Failed { at, error }) if *at > asked => return Err(error.clone()),
            _ => {}
        }
        match fetch.await {
            Ok(value) => {
                *kept = Some(Kept::Good { until: Instant::now() + keep_for(&value), value: value.clone() });
                Ok(value)
            }
            Err(e) => {
                let error = Arc::new(e);
                *kept = Some(Kept::Failed { at: Instant::now(), error: error.clone() });
                Err(error)
            }
        }
    }

    /// Changes the kept answer for `key` to what `f` makes of it, good for
    /// as long as before; `None` drops it. An answer still on its way is
    /// dropped too, as it may be from before the change.
    pub fn change(&self, key: &K, f: impl FnOnce(V) -> Option<V>) {
        let mut slots = self.slots();
        let Some(slot) = slots.remove(key) else { return };
        let Ok(mut kept) = slot.try_lock() else { return };
        let Some(Kept::Good { until, value }) = kept.take() else { return };
        if let Some(value) = f(value) {
            slots.insert(key.clone(), Arc::new(tokio::sync::Mutex::new(Some(Kept::Good { until, value }))));
        }
    }

    /// Forgets everything. A fetch under way answers only those who already
    /// wait for it.
    pub fn clear(&self) {
        self.slots().clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    /// The number of the request that answered.
    async fn ask(r: &Reuse<u8, u32>, calls: &AtomicU32, keep: Duration) -> u32 {
        let fetch = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            Ok(calls.fetch_add(1, Ordering::SeqCst) + 1)
        };
        r.get(1, |_| keep, fetch).await.unwrap()
    }

    #[tokio::test]
    async fn shares_and_expires() {
        let (r, calls) = (Reuse::default(), AtomicU32::new(0));
        assert_eq!(tokio::join!(ask(&r, &calls, MIN), ask(&r, &calls, MIN)), (1, 1));
        assert_eq!(ask(&r, &calls, MIN).await, 1);
        r.clear();
        assert_eq!(ask(&r, &calls, Duration::ZERO).await, 2);
        assert_eq!(ask(&r, &calls, MIN).await, 3);
    }

    #[tokio::test]
    async fn errors_reach_those_waiting_and_are_not_kept() {
        let (r, calls) = (Reuse::<u8, u32>::default(), AtomicU32::new(0));
        let fail = || async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            calls.fetch_add(1, Ordering::SeqCst);
            Err(trackers::Error::Timeout)
        };
        let (a, b) = tokio::join!(r.get(1, |_| MIN, fail()), r.get(1, |_| MIN, fail()));
        assert!(a.is_err() && b.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(ask(&r, &calls, MIN).await, 2);
    }

    #[tokio::test]
    async fn changes_drop_what_was_on_its_way() {
        let (r, calls) = (Reuse::default(), AtomicU32::new(0));
        let (first, ()) = tokio::join!(ask(&r, &calls, MIN), async {
            tokio::time::sleep(Duration::from_millis(5)).await;
            r.change(&1, |v| Some(v + 100));
        });
        assert_eq!(first, 1);
        assert_eq!(ask(&r, &calls, MIN).await, 2);
        r.change(&1, |v| Some(v + 100));
        assert_eq!(ask(&r, &calls, MIN).await, 102);
        r.change(&1, |_| None);
        assert_eq!(ask(&r, &calls, MIN).await, 3);
    }
}
