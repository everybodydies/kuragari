//! Remembers a 429, so nothing more is sent until the service said to try
//! again: requests in that window only fail, and count against the limit.
//! Whether the service answers at all is noted beside it.

use std::sync::{Arc, Mutex};

use tokio::time::Instant;

use reach::Reach;

use crate::{Error, Result};

/// Shared by the clones of one client.
#[derive(Clone, Default)]
pub(crate) struct Gate {
    closed_until: Arc<Mutex<Option<Instant>>>,
    pub reach: Reach,
}

impl Gate {
    /// Sends `request`, unless the service asked us to wait.
    pub async fn pass<T>(&self, request: impl Future<Output = Result<T>>) -> Result<T> {
        self.check()?;
        let asked = self.reach.ask(std::time::Instant::now(), false);
        let answer = request.await;
        asked.ended(std::time::Instant::now(), answer.as_ref().err().is_none_or(|e| !e.is_away()));
        self.note(answer)
    }

    /// [`Error::RateLimited`] with the time left while the service asked us
    /// to wait.
    pub fn check(&self) -> Result<()> {
        let until = *self.closed_until.lock().unwrap_or_else(|e| e.into_inner());
        match until.map(|u| u.saturating_duration_since(Instant::now())) {
            Some(left) if !left.is_zero() => Err(Error::RateLimited { retry_after: Some(left) }),
            _ => Ok(()),
        }
    }

    /// Notes the wait a 429 asked for. One without `Retry-After` doesn't
    /// close the gate.
    fn note<T>(&self, r: Result<T>) -> Result<T> {
        if let Err(Error::RateLimited { retry_after: Some(d) }) = &r {
            let until = Instant::now() + *d;
            let mut g = self.closed_until.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_none_or(|old| old < until) {
                *g = Some(until);
            }
        }
        r
    }
}
