//! Asking again by itself for what a page couldn't load.
//!
//! A page shows what it has and asks again for the rest while it is open:
//! after as long as the service asked for, or after pauses that grow. This is
//! the shared rule: which failures can pass and how long to wait. Each app
//! knows by itself which page is open.
//!
//! Many loads log a failure and go on without that part. [`note`] beside the
//! log line keeps it for the [`noting`] around the load, so that the page
//! learns that something is missing.

use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// The first pause after a failure that said nothing about waiting.
const FIRST: Duration = Duration::from_secs(5);
/// The longest pause for the user's own servers.
const MOST_SERVER: Duration = Duration::from_secs(60);
/// The longest pause for AniList and Simkl, which count requests.
const MOST_SERVICE: Duration = Duration::from_secs(10 * 60);
/// The first pause after a limit that didn't say how long. AniList's is a
/// minute.
const LIMITED: Duration = Duration::from_secs(60);
/// Added to the wait a service asked for: it counts in whole seconds.
const MARGIN: Duration = Duration::from_secs(1);

/// Pauses that double from `first` up to `most`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Growing {
    first: Duration,
    most: Duration,
}

impl Growing {
    fn pause(self, tries: u32) -> Duration {
        self.first.saturating_mul(2u32.saturating_pow(tries)).min(self.most)
    }
}

/// A failure that can pass by itself, so asking again later is worth it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Again {
    /// The wait a service asked for.
    asked: Option<Duration>,
    /// For failures that said nothing about waiting.
    growing: Option<Growing>,
}

impl Again {
    pub(crate) fn server() -> Self {
        Again { asked: None, growing: Some(Growing { first: FIRST, most: MOST_SERVER }) }
    }

    pub(crate) fn service() -> Self {
        Again { asked: None, growing: Some(Growing { first: FIRST, most: MOST_SERVICE }) }
    }

    /// How long to wait now, after asking again `tries` times already.
    pub fn pause(self, tries: u32) -> Duration {
        let growing = self.growing.map(|g| g.pause(tries));
        // One that keeps asking for a short wait is asked less often too.
        let asked = self.asked.map(|a| match tries {
            0 => a + MARGIN,
            n => (a + MARGIN).max(Growing { first: FIRST, most: MOST_SERVER }.pause(n)),
        });
        match (asked, growing) {
            (Some(a), Some(g)) => a.min(g),
            (a, g) => a.or(g).unwrap_or(MOST_SERVER),
        }
    }

    /// A service had too many requests: it answers again soon, once asked less.
    pub fn is_limit(self) -> bool {
        self.asked.is_some() || self.growing.is_some_and(|g| g.first == LIMITED)
    }

    /// Every pause until they stop growing, for an app that waits by itself.
    pub fn pauses(self) -> Vec<Duration> {
        // By then even the shortest has grown to the longest.
        let mut pauses: Vec<Duration> = (0..10).map(|tries| self.pause(tries)).collect();
        // The last one goes for all after it, so once is enough. One in the
        // middle may stay the same for a while before it grows.
        while let [.., before, last] = pauses[..]
            && before == last
        {
            pauses.pop();
        }
        pauses
    }

    /// Both failed in one load. The sooner one counts: until a service's own
    /// wait is over, its client answers without sending anything, so asking
    /// early for the other costs nothing.
    pub fn and(self, other: Again) -> Again {
        let asked = match (self.asked, other.asked) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let growing = match (self.growing, other.growing) {
            (Some(a), Some(b)) => Some(Growing { first: a.first.max(b.first), most: a.most.max(b.most) }),
            (a, b) => a.or(b),
        };
        Again { asked, growing }
    }
}

/// What a page says of a failure: that Kuragari goes on by itself when it
/// does, in place of asking the user to try again later.
pub fn said(message: &str, missed: Option<Again>) -> String {
    if missed.is_none() { message.to_owned() } else { goes_on(message) }
}

/// Whether `message` says that, so there is nothing for the user to do.
pub fn goes_on_itself(message: &str) -> bool {
    message.contains("Kuragari keeps trying.")
}

/// [`said`] for something that is asked for again.
pub fn goes_on(message: &str) -> String {
    if message.is_empty() {
        return String::new();
    }
    // Said already, by whoever made the message.
    let what = [" Try again in a ", " Refresh to try again", " Kuragari keeps trying."].iter().find_map(|s| message.rfind(s)).map_or(message, |at| &message[..at]);
    format!("{what} Kuragari keeps trying.")
}

/// An error that says whether it can pass by itself.
pub trait Passes {
    /// `None` when asking again would only fail again: a rejected sign-in, a
    /// title that doesn't exist, an answer that can't be read.
    fn again(&self) -> Option<Again>;
}

impl Passes for trackers::Error {
    fn again(&self) -> Option<Again> {
        if !self.is_retryable() {
            return None;
        }
        Some(match self {
            trackers::Error::RateLimited { retry_after: Some(d) } => Again { asked: Some(*d), growing: None },
            trackers::Error::RateLimited { retry_after: None } => {
                Again { asked: None, growing: Some(Growing { first: LIMITED, most: MOST_SERVICE }) }
            }
            _ => Again::service(),
        })
    }
}

impl Passes for jellyfin::Error {
    fn again(&self) -> Option<Again> {
        (self.is_transient() && !self.is_certificate()).then(Again::server)
    }
}

impl Passes for seerr::Error {
    fn again(&self) -> Option<Again> {
        self.is_transient().then(Again::server)
    }
}

impl<E: Passes> Passes for Arc<E> {
    fn again(&self) -> Option<Again> {
        E::again(self)
    }
}

impl Passes for anyhow::Error {
    fn again(&self) -> Option<Again> {
        self.chain().find_map(|e| {
            if let Some(e) = e.downcast_ref::<trackers::Error>() {
                return e.again();
            }
            if let Some(e) = e.downcast_ref::<Arc<trackers::Error>>() {
                return e.again();
            }
            if let Some(e) = e.downcast_ref::<jellyfin::Error>() {
                return e.again();
            }
            e.downcast_ref::<seerr::Error>().and_then(Passes::again)
        })
    }
}

tokio::task_local! {
    static NOTED: Cell<Option<Again>>;
}

/// Runs a load and says whether something in it failed that can pass, as
/// [`note`] was told. What the load gives to `tokio::spawn` isn't heard: wrap
/// that in its own `noting` and pass the answer to [`keep`].
pub fn noting<F: Future>(load: F) -> impl Future<Output = (F::Output, Option<Again>)> {
    // Boxed: each step around it would hold the whole load on the stack, and
    // several of these inside each other are more than a thread has.
    let load = Box::pin(load);
    NOTED.scope(Cell::new(None), async {
        let value = load.await;
        (value, NOTED.with(Cell::get))
    })
}

/// A part of the load around this failed with `e` and is left out.
pub fn note(e: &impl Passes) {
    keep(e.again());
}

/// As [`note`], for something on the web that didn't answer and has no error
/// of its own here (the anime ID lists).
pub fn note_unanswered() {
    keep(Some(Again::service()));
}

/// As [`note`], for what another [`noting`] found.
pub fn keep(missed: Option<Again>) {
    let Some(new) = missed else { return };
    // Outside a load nobody asks again, and there is nothing to tell.
    let _ = NOTED.try_with(|n| n.set(Some(n.get().map_or(new, |old| old.and(new)))));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn limited(secs: Option<u64>) -> trackers::Error {
        trackers::Error::RateLimited { retry_after: secs.map(Duration::from_secs) }
    }

    fn down() -> jellyfin::Error {
        jellyfin::Error::Status { status: 503, body: String::new() }
    }

    #[test]
    fn the_pauses_as_a_list_end_where_they_stop_growing() {
        let secs = |a: Option<Again>| a.unwrap().pauses().iter().map(Duration::as_secs).collect::<Vec<_>>();
        assert_eq!(secs(down().again()), [5, 10, 20, 40, 60]);
        assert_eq!(secs(limited(None).again()), [60, 120, 240, 480, 600]);
        let long = secs(limited(Some(3600)).again());
        assert_eq!(long, [3601]);
        assert_eq!(secs(limited(Some(20)).again()), [21, 21, 21, 40, 60]);
    }

    #[test]
    fn a_limit_is_told_from_a_service_that_is_down() {
        assert!(limited(Some(42)).again().unwrap().is_limit());
        assert!(limited(None).again().unwrap().is_limit());
        assert!(!down().again().unwrap().is_limit());
        let busy = trackers::Error::Http { status: 503, message: String::new() };
        assert!(!busy.again().unwrap().is_limit());
    }

    #[test]
    fn waits_as_long_as_the_service_asked() {
        let a = limited(Some(42)).again().unwrap();
        assert_eq!(a.pause(0), 43 * SEC);
        assert_eq!(a.pause(3), 43 * SEC);
    }

    #[test]
    fn a_short_wait_asked_again_and_again_grows() {
        let a = limited(Some(1)).again().unwrap();
        assert_eq!([0, 1, 2, 9].map(|n| a.pause(n).as_secs()), [2, 10, 20, 60]);
    }

    #[test]
    fn a_limit_without_a_wait_starts_at_a_minute() {
        let a = limited(None).again().unwrap();
        assert_eq!([0, 1, 2, 3, 4, u32::MAX].map(|n| a.pause(n).as_secs()), [60, 120, 240, 480, 600, 600]);
    }

    #[test]
    fn a_server_that_is_down_is_asked_every_minute_at_last() {
        let a = down().again().unwrap();
        assert_eq!([0, 1, 2, 3, 4, 40].map(|n| a.pause(n).as_secs()), [5, 10, 20, 40, 60, 60]);
        let s = seerr::Error::Network("connection failed".into());
        assert_eq!(s.again(), Some(a));
    }

    #[test]
    fn what_cannot_pass_is_not_asked_again() {
        assert_eq!(trackers::Error::Unauthorized("revoked".into()).again(), None);
        assert_eq!(trackers::Error::NotFound("gone".into()).again(), None);
        assert_eq!(jellyfin::Error::Unauthorized.again(), None);
        assert_eq!(seerr::Error::Unauthorized("key".into()).again(), None);
        assert_eq!(seerr::Error::Decode("html".into()).again(), None);
        assert_eq!(anyhow::anyhow!("nothing known").again(), None);
    }

    #[test]
    fn an_error_is_found_inside_others() {
        let e = anyhow::Error::new(Arc::new(limited(Some(9)))).context("the followed anime");
        assert_eq!(e.again().unwrap().pause(0), 10 * SEC);
        assert!(anyhow::Error::new(down()).context("episodes").again().is_some());
    }

    #[test]
    fn of_two_failures_the_sooner_counts() {
        let day = limited(Some(5 * 3600)).again().unwrap();
        let both = day.and(down().again().unwrap());
        assert_eq!(both.pause(0), 5 * SEC);
        assert_eq!(day.and(limited(Some(30)).again().unwrap()).pause(0), 31 * SEC);
    }

    #[test]
    fn says_that_it_goes_on_by_itself() {
        let busy = "AniList is busy right now. Try again in a minute.";
        assert_eq!(said(busy, limited(None).again()), "AniList is busy right now. Kuragari keeps trying.");
        assert_eq!(said("Nas can't be reached.", down().again()), "Nas can't be reached. Kuragari keeps trying.");
        assert_eq!(goes_on(&said(busy, limited(None).again())), "AniList is busy right now. Kuragari keeps trying.");
        assert_eq!(said(busy, None), busy);
        assert!(goes_on_itself(&said(busy, down().again())) && !goes_on_itself(busy));
        assert_eq!(said("", down().again()), "");
    }

    #[tokio::test]
    async fn a_load_hears_of_the_parts_it_left_out() {
        let (v, missed) = noting(async {
            tokio::join!(async { note(&down()) }, async { note(&jellyfin::Error::Unauthorized) });
            7
        })
        .await;
        assert_eq!((v, missed), (7, down().again()));
        assert_eq!(noting(async { note(&jellyfin::Error::Unauthorized) }).await.1, None);
        // Outside a load it does nothing.
        note(&down());
    }

    #[tokio::test]
    async fn a_spawned_part_is_passed_on() {
        let (_, missed) = noting(async {
            let (_, m) = tokio::spawn(noting(async { note(&down()) })).await.unwrap();
            keep(m);
        })
        .await;
        assert!(missed.is_some());
    }
}
