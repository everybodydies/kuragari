//! Whether a service answers, as the requests to it tell. The clients of
//! Jellyfin, Seerr, Simkl and AniList each keep a [`Reach`], which their
//! clones share.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::watch;

/// A request without an answer for this long: what can do without the server
/// shouldn't wait for it.
const SILENT_AFTER: Duration = Duration::from_secs(2);
/// And after this long it is as good as gone, not only slow.
const GONE_AFTER: Duration = Duration::from_secs(5);
/// How long a failure counts. After that the server may be back.
const COUNTS_FOR: Duration = Duration::from_secs(60);

/// Whether an answer with this HTTP status only says that the service isn't
/// there: a proxy in front of one that is off says so itself (52x is
/// Cloudflare's). A plain 500 comes from one that is there.
pub fn is_away_status(status: u16) -> bool {
    matches!(status, 502..=504 | 520..=530)
}

#[derive(Clone, Default)]
pub struct Reach(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// How many requests it left without an answer.
    failures: watch::Sender<u64>,
    /// How many it answered.
    answers: watch::Sender<u64>,
}

#[derive(Default)]
struct State {
    /// The requests on their way: a number, and when each was sent.
    waiting: Vec<(u64, Instant)>,
    sent: u64,
    answered: Option<Instant>,
    /// It couldn't be reached.
    failed: Option<Instant>,
    /// Someone stopped waiting for it.
    given_up: Option<Instant>,
    /// Since when this network is in use.
    network: Option<Instant>,
}

impl State {
    /// Whether a request sent `then` still tells something: nothing was
    /// answered since, and the network is the same.
    fn counts(&self, then: Instant) -> bool {
        self.answered.is_none_or(|at| at < then) && self.network.is_none_or(|at| at <= then)
    }

    fn waits_for(&self, long: Duration, now: Instant) -> bool {
        self.waiting.iter().any(|(_, at)| now.saturating_duration_since(*at) >= long && self.counts(*at))
    }
}

fn lately(at: Option<Instant>, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < COUNTS_FOR)
}

/// A request on its way. Dropping it says nothing about the server.
pub struct Asked<'a> {
    reach: &'a Reach,
    number: u64,
    at: Instant,
}

impl Asked<'_> {
    /// `answered`: with anything but [`is_away_status`].
    pub fn ended(self, now: Instant, answered: bool) {
        let mut state = self.reach.state();
        if answered && state.network.is_none_or(|at| at <= self.at) {
            state.answered = Some(now);
            state.failed = None;
            state.given_up = None;
            drop(state);
            self.reach.0.answers.send_modify(|n| *n += 1);
        } else if !answered && state.counts(self.at) {
            state.failed = Some(now);
            drop(state);
            self.reach.0.failures.send_modify(|n| *n += 1);
        }
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.reach.state().waiting.retain(|(n, _)| *n != self.number);
    }
}

impl Reach {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Both are of the same client.
    pub fn is(&self, other: &Reach) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Hears of each request that wasn't answered, from now on. One may have
    /// itself to blame, so ask the service before believing it.
    pub fn failures(&self) -> watch::Receiver<u64> {
        self.0.failures.subscribe()
    }

    /// Hears of each request that was answered, from now on.
    pub fn answers(&self) -> watch::Receiver<u64> {
        self.0.answers.subscribe()
    }

    /// `may_take_long`: that it isn't answered yet says nothing.
    pub fn ask(&self, now: Instant, may_take_long: bool) -> Asked<'_> {
        let mut state = self.state();
        state.sent += 1;
        let number = state.sent;
        if !may_take_long {
            state.waiting.push((number, now));
        }
        Asked { reach: self, number, at: now }
    }

    /// Someone stopped waiting for an answer to what was asked `since`. After
    /// [`GONE_AFTER`] that counts as a failure.
    pub fn gave_up(&self, since: Instant, now: Instant) {
        let mut state = self.state();
        if !state.counts(since) {
            return;
        }
        state.given_up = Some(now);
        if now.saturating_duration_since(since) >= GONE_AFTER {
            state.failed = Some(now);
        }
    }

    pub fn network_changed(&self, now: Instant) {
        let mut state = self.state();
        state.network = Some(now);
        state.failed = None;
        state.given_up = None;
    }

    /// The last word on it is that it couldn't be reached, however long ago.
    pub fn has_failed(&self) -> bool {
        self.state().failed.is_some()
    }

    pub fn is_silent(&self, now: Instant) -> bool {
        let state = self.state();
        lately(state.failed, now) || lately(state.given_up, now) || state.waits_for(SILENT_AFTER, now)
    }

    pub fn is_gone(&self, now: Instant) -> bool {
        let state = self.state();
        lately(state.failed, now) || state.waits_for(GONE_AFTER, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_failure_counts_until_something_is_answered() {
        let (reach, start) = (Reach::default(), Instant::now());
        assert!(!reach.is_silent(start), "nothing was asked yet");
        reach.ask(start, false).ended(start + SECOND, false);
        assert!(reach.is_silent(start + 2 * SECOND) && reach.is_gone(start + 2 * SECOND));
        reach.ask(start + 2 * SECOND, false).ended(start + 3 * SECOND, true);
        assert!(!reach.is_silent(start + 3 * SECOND) && !reach.is_gone(start + 3 * SECOND));
    }

    #[tokio::test]
    async fn only_failures_that_count_are_told() {
        let (reach, start) = (Reach::default(), Instant::now());
        let mut told = reach.failures();
        let slow = reach.ask(start, false);
        reach.ask(start + SECOND, false).ended(start + 2 * SECOND, true);
        slow.ended(start + 30 * SECOND, false);
        assert!(!told.has_changed().unwrap(), "it answered something else meanwhile");
        reach.clone().ask(start + 31 * SECOND, false).ended(start + 32 * SECOND, false);
        told.changed().await.unwrap();
    }

    #[test]
    fn a_proxy_can_say_that_it_is_away() {
        assert!([502, 503, 504, 521, 530].into_iter().all(is_away_status));
        assert!(![200, 401, 404, 429, 500, 501].into_iter().any(is_away_status));
    }

    #[test]
    fn a_failure_is_forgotten_after_a_while() {
        let (reach, start) = (Reach::default(), Instant::now());
        reach.ask(start, false).ended(start, false);
        assert!(reach.is_gone(start + COUNTS_FOR - SECOND));
        assert!(!reach.is_silent(start + COUNTS_FOR));
    }

    #[test]
    fn a_request_that_waits_counts_while_nothing_else_is_answered() {
        let (reach, start) = (Reach::default(), Instant::now());
        let slow = reach.ask(start, false);
        assert!(!reach.is_silent(start + SECOND));
        assert!(reach.is_silent(start + SILENT_AFTER));
        assert!(!reach.is_gone(start + SILENT_AFTER), "it may only be slow");
        assert!(reach.is_gone(start + GONE_AFTER));
        reach.ask(start + SECOND, false).ended(start + GONE_AFTER, true);
        assert!(!reach.is_silent(start + 9 * SECOND), "only that one is slow");
        slow.ended(start + 30 * SECOND, false);
        assert!(!reach.is_silent(start + 30 * SECOND), "the server answered after it was sent");
    }

    #[test]
    fn one_that_may_take_long_or_is_dropped_tells_nothing() {
        let (reach, start) = (Reach::default(), Instant::now());
        let long = reach.ask(start, true);
        drop(reach.ask(start, false));
        assert!(!reach.is_silent(start + 9 * SECOND));
        long.ended(start + 9 * SECOND, false);
        assert!(reach.is_gone(start + 9 * SECOND), "but that it failed does");
    }

    #[test]
    fn a_short_wait_makes_it_silent_and_a_long_one_gone() {
        let (reach, start) = (Reach::default(), Instant::now());
        reach.gave_up(start, start + SECOND);
        assert!(reach.is_silent(start + SECOND) && !reach.is_gone(start + SECOND));
        reach.gave_up(start, start + GONE_AFTER);
        assert!(reach.is_gone(start + GONE_AFTER));
        reach.ask(start + 6 * SECOND, false).ended(start + 7 * SECOND, true);
        reach.gave_up(start + 6 * SECOND, start + 8 * SECOND);
        assert!(!reach.is_silent(start + 8 * SECOND), "it answered something else meanwhile");
    }

    #[test]
    fn another_network_starts_anew() {
        let (reach, start) = (Reach::default(), Instant::now());
        let (old, older) = (reach.ask(start, false), reach.ask(start, false));
        reach.gave_up(start, start + SECOND);
        reach.network_changed(start + 2 * SECOND);
        assert!(!reach.is_silent(start + 9 * SECOND));
        old.ended(start + 10 * SECOND, false);
        reach.gave_up(start, start + 10 * SECOND);
        assert!(!reach.is_silent(start + 10 * SECOND), "that was the old one");
        reach.ask(start + 10 * SECOND, false).ended(start + 11 * SECOND, false);
        older.ended(start + 12 * SECOND, true);
        assert!(reach.is_silent(start + 12 * SECOND), "so was this");
    }
}
