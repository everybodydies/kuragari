//! Which titles this app told the server something about lately. The server
//! tells every device of a change, the one that made it included.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long after its answer the server's word of a request may still come. The
/// server gathers changes for half a second. The same title changed elsewhere in
/// that time goes unnoticed.
const ECHOES_FOR: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct Written(Mutex<HashMap<String, Instant>>);

impl Written {
    pub(crate) fn note(&self, id: &str, now: Instant) {
        let mut ids = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ids.retain(|_, at| now.saturating_duration_since(*at) < ECHOES_FOR);
        ids.insert(id.to_owned(), now);
    }

    pub(crate) fn has(&self, id: &str, now: Instant) -> bool {
        let ids = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ids.get(id).is_some_and(|at| now.saturating_duration_since(*at) < ECHOES_FOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_made_here_is_known_for_a_while() {
        let (written, start) = (Written::default(), Instant::now());
        written.note("a", start);
        assert!(written.has("a", start + ECHOES_FOR / 2));
        assert!(!written.has("b", start));
        assert!(!written.has("a", start + ECHOES_FOR));
        // And isn't kept for good.
        written.note("b", start + ECHOES_FOR);
        assert_eq!(written.0.lock().unwrap().len(), 1);
    }
}
