//! Asks the server whether titles are still as they were, so that a big
//! library isn't read again for nothing.
//!
//! The server notes when it last saved each title, which it does for new and
//! edited ones, and for all it goes through in a scan. Watched marks and
//! favourites don't count. What was deleted is only seen in how many there
//! are.

use std::time::{Duration, Instant, SystemTime};

use jiff::SignedDuration;

use crate::client::Client;
use crate::error::Result;
use crate::models::ItemKind;
use crate::query::ItemsQuery;
use crate::syncplay::{ServerTime, format_time};

/// How far back from the mark is looked for changes: one can take a while to
/// be saved, and the server's clock can be put right by a little.
const MARGIN: SignedDuration = SignedDuration::from_mins(5);

/// After this the library counts as changed in any case: the server doesn't
/// tell everything, such as that someone may see other titles than before.
const TRUSTED_FOR: SignedDuration = SignedDuration::from_hours(24);

/// How long a big library may take to be counted.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// What is looked at. The server can show a show from several folders as one,
/// and then counts it once: that one of them was deleted is only seen in the
/// number of episodes.
const KINDS: [ItemKind; 4] = [ItemKind::Series, ItemKind::Movie, ItemKind::Season, ItemKind::Episode];

/// How the library was at some moment, see [`Client::mark_library`].
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryMark {
    count: u32,
    /// The same moment on the server's clock and on this device's. Of those
    /// the first stands still while the device sleeps, and the second can be
    /// changed.
    server: ServerTime,
    here: (Instant, SystemTime),
}

impl Client {
    /// Notes how the library is now. Take it before the titles are read: then
    /// a change while they are counts as one.
    pub async fn mark_library(&self) -> Result<LibraryMark> {
        let here = (Instant::now(), SystemTime::now());
        let (server, count) = tokio::try_join!(self.server_time(), self.count(None))?;
        Ok(LibraryMark { count, server, here })
    }

    /// Whether anything may have been added, changed or deleted since `mark`.
    /// Jellyfin 10.10 can't tell and answers with an error.
    pub async fn library_changed(&self, mark: &LibraryMark) -> Result<bool> {
        let since = mark.server.saturating_sub(MARGIN).unwrap_or(mark.server);
        let passed = mark.here.0.elapsed().max(mark.here.1.elapsed().unwrap_or_default());
        let (now, count, saved) = tokio::try_join!(self.server_time(), self.count(None), self.count(Some(since)))?;
        Ok(saved > 0 || count != mark.count || !trusted(mark.server, now, passed))
    }

    async fn count(&self, saved_since: Option<ServerTime>) -> Result<u32> {
        let q = ItemsQuery {
            include_item_types: KINDS.to_vec(),
            recursive: Some(true),
            without_missing: true,
            min_date_last_saved: saved_since.map(format_time),
            // Else a server that groups films into collections counts those,
            // and all as saved just now (seen on 10.11).
            no_collections: true,
            limit: Some(0),
            fields: Some(Vec::new()),
            enable_user_data: false,
            ..ItemsQuery::default()
        };
        // That it takes long doesn't mean that the server is away.
        Ok(self.items_within(&q, TIME_LIMIT).await?.total_record_count)
    }
}

/// Whether a mark still says something: it isn't too old, and the server's
/// clock wasn't put back so far that a change since could have a time from
/// before it.
fn trusted(marked: ServerTime, now: ServerTime, passed: Duration) -> bool {
    let on_server = now.duration_since(marked);
    let passed = SignedDuration::try_from(passed).unwrap_or(SignedDuration::MAX);
    on_server.max(passed) < TRUSTED_FOR && on_server.saturating_add(MARGIN) >= passed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_trusted_for_a_day_and_while_the_clock_goes_on() {
        let at = |s: &str| s.parse::<ServerTime>().unwrap();
        let marked = at("2026-01-01T12:00:00Z");
        let after = |now: &str, hours: u64| trusted(marked, at(now), Duration::from_secs(hours * 3600));
        assert!(after("2026-01-01T13:00:00Z", 1));
        assert!(after("2026-01-01T12:56:00Z", 1), "a clock put back within the margin");
        assert!(!after("2026-01-01T12:54:00Z", 1));
        assert!(!after("2025-01-01T12:00:00Z", 1));
        assert!(after("2026-01-01T22:00:00Z", 1), "this device slept meanwhile");
        assert!(!after("2026-01-02T12:00:00Z", 1), "it slept for a day");
        assert!(!after("2026-01-02T12:00:00Z", 24));
        assert!(!trusted(marked, ServerTime::MAX, Duration::MAX));
    }
}
