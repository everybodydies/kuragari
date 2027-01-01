//! Which answers are on their way, so that who needs the same one can wait for it
//! instead of asking a second time: a long season takes the server a while.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::watch;

/// By path and query, as in `memory.rs`: whether the answer is there.
type Asked = HashMap<String, watch::Receiver<bool>>;

#[derive(Clone, Default)]
pub(crate) struct OnItsWay(Arc<Mutex<Asked>>);

impl OnItsWay {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `key` is asked for now, until what this returns is dropped.
    pub(crate) fn begin(&self, key: String) -> Asking {
        let (done, coming) = watch::channel(false);
        self.asked().insert(key.clone(), coming);
        Asking { of: self.clone(), key, done }
    }

    /// Waits for the answer to `key`. False when none was on its way, or it
    /// didn't come.
    pub(crate) async fn arrives(&self, key: &str) -> bool {
        let coming = self.asked().get(key).cloned();
        match coming {
            Some(mut coming) => coming.wait_for(|there| *there).await.is_ok(),
            None => false,
        }
    }
}

pub(crate) struct Asking {
    of: OnItsWay,
    key: String,
    done: watch::Sender<bool>,
}

impl Asking {
    /// The answer is there.
    pub(crate) fn arrived(&self) {
        self.done.send_replace(true);
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut asked = self.of.asked();
        // Asked for again since, that one counts.
        if asked.get(&self.key).is_some_and(|coming| coming.same_channel(&self.done.subscribe())) {
            asked.remove(&self.key);
        }
    }
}
