//! When Jellyfin, Seerr, Simkl or AniList can't be reached: noticing it,
//! noticing that it is back, and the words for it.
//!
//! Each client notes how its requests end ([`reach::Reach`]). One that fails
//! may have itself to blame, so the service is asked before it counts as away
//! ([`gone`]). From then on it is asked again after growing pauses, until it
//! answers ([`back`]). What a page does without an answer is in
//! [`crate::again`].

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reach::Reach;
use tokio::sync::{Notify, watch};
use tokio::sync::futures::Notified;

use crate::again::Again;

/// A check that takes longer counts as unanswered.
const PATIENCE: Duration = Duration::from_secs(10);

/// A client that can be asked whether its service is there.
pub trait Asks: Send + Sync {
    fn reach(&self) -> &Reach;
    /// Whether it is there. That it refuses is an answer too.
    fn answers(&self) -> impl Future<Output = bool> + Send;
    /// The pauses between two checks.
    fn pauses(&self) -> Vec<Duration>;
}

impl Asks for jellyfin::Client {
    fn reach(&self) -> &Reach {
        self.reach()
    }

    async fn answers(&self) -> bool {
        self.me().await.err().is_none_or(|e| !e.is_away())
    }

    fn pauses(&self) -> Vec<Duration> {
        Again::server().pauses()
    }
}

impl Asks for seerr::Client {
    fn reach(&self) -> &Reach {
        self.reach()
    }

    async fn answers(&self) -> bool {
        self.status().await.err().is_none_or(|e| !e.is_away())
    }

    fn pauses(&self) -> Vec<Duration> {
        Again::server().pauses()
    }
}

impl Asks for trackers::simkl::Client {
    fn reach(&self) -> &Reach {
        self.reach()
    }

    async fn answers(&self) -> bool {
        self.user().await.err().is_none_or(|e| !e.is_away())
    }

    fn pauses(&self) -> Vec<Duration> {
        Again::service().pauses()
    }
}

impl Asks for trackers::anilist::Client {
    fn reach(&self) -> &Reach {
        self.reach()
    }

    async fn answers(&self) -> bool {
        self.ping().await.err().is_none_or(|e| !e.is_away())
    }

    fn pauses(&self) -> Vec<Duration> {
        Again::service().pauses()
    }
}

async fn answers(client: &impl Asks) -> bool {
    tokio::time::timeout(PATIENCE, client.answers()).await.unwrap_or(false)
}

/// Waits until the service of `client` is away: a request failed, and so did
/// asking whether it is there.
pub async fn gone(client: &impl Asks) {
    let mut failures = client.reach().failures();
    // One from before anyone listened.
    if client.reach().has_failed() && !answers(client).await {
        return;
    }
    loop {
        // Those of the check itself are no news.
        failures.mark_unchanged();
        if failures.changed().await.is_err() {
            // The client holds the other end.
            return std::future::pending().await;
        }
        if !answers(client).await {
            return;
        }
    }
}

/// The same for whichever client is in use: it changes with the account, and
/// then `changed` is told.
pub async fn gone_from<C: Asks>(client: impl Fn() -> Option<C>, changed: &Notify) {
    loop {
        // From before the client is read, so no change is missed.
        let other = listen(changed);
        match client() {
            None => other.await,
            Some(client) => tokio::select! {
                () = other => {}
                () = gone(&client) => return,
            },
        }
    }
}

/// Waits until a service that was away answers. `now` has it asked at once:
/// the app is in front again, or the device has another connection.
pub async fn back(client: &impl Asks, now: &Notify) {
    let mut checks = Checks::new(client, now);
    loop {
        checks.next().await;
        if answers(client).await {
            return;
        }
    }
}

/// When to ask a service that is away: after pauses that grow, or at once when
/// `now` is told, also if that was while it was being asked, or when it
/// answered something else.
pub struct Checks<'a> {
    now: &'a Notify,
    told: Pin<Box<Notified<'a>>>,
    reach: Reach,
    answers: watch::Receiver<u64>,
    /// The last one was asked for without a pause.
    hurried: bool,
    pause: Duration,
    left: std::vec::IntoIter<Duration>,
}

impl<'a> Checks<'a> {
    pub fn new(client: &impl Asks, now: &'a Notify) -> Self {
        let mut left = client.pauses().into_iter();
        Checks { now, told: listen(now), reach: client.reach().clone(), answers: client.reach().answers(), hurried: false, pause: left.next().unwrap_or(PATIENCE), left }
    }

    /// These, or new ones if `client` is another one by now.
    pub fn of(self, client: &impl Asks) -> Self {
        if self.reach.is(client.reach()) { self } else { Self::new(client, self.now) }
    }

    /// The check itself was answered, though not as hoped: that is no news.
    pub fn was_answered(&mut self) {
        self.answers.mark_unchanged();
    }

    /// Waits until it is time for the next one.
    pub async fn next(&mut self) {
        // It answered something during the check, and that is the last word.
        // Once only: it may have been part of the check.
        let answered = self.answers.has_changed().unwrap_or(false) && !self.reach.has_failed();
        self.answers.mark_unchanged();
        self.hurried = answered && !self.hurried;
        if self.hurried {
            return;
        }
        tokio::select! {
            () = self.told.as_mut() => self.told = listen(self.now),
            Ok(()) = self.answers.changed() => {}
            () = tokio::time::sleep(self.pause) => self.pause = self.left.next().unwrap_or(self.pause),
        }
    }
}

/// Hears of `now` from here on, not only once it is awaited.
pub(crate) fn listen(now: &Notify) -> Pin<Box<Notified<'_>>> {
    let mut told = Box::pin(now.notified());
    told.as_mut().enable();
    told
}

/// Why something of the user's own `server` isn't there. `by_proxy`: what
/// stands in front of it answered, so the connection is fine.
pub fn server_away(server: &str, by_proxy: bool, device: &str) -> String {
    match by_proxy {
        true => format!("{server} can't be reached. Check that the server is running."),
        false => format!("{server} can't be reached. Check that the server is running and {device} is online."),
    }
}

/// The same for a service on the web.
pub fn service_away(service: &str, by_proxy: bool, device: &str) -> String {
    match by_proxy {
        true => format!("{service} is down right now. Try again in a moment."),
        false => format!("{service} can't be reached. Check that {device} is online."),
    }
}

/// Whether `text` is one of these two about `service`, and not that it answered
/// with an error, or that something else is away.
pub fn says_away(service: &str, text: &str) -> bool {
    text.strip_prefix(service).is_some_and(|t| t.starts_with(" can't be reached.") || t.starts_with(" is down right now."))
}

/// Whether what a load stopped at is that nobody is there to answer.
pub fn is_away(e: &anyhow::Error) -> bool {
    e.chain().any(|e| {
        e.downcast_ref::<jellyfin::Error>().is_some_and(jellyfin::Error::is_away)
            || e.downcast_ref::<seerr::Error>().is_some_and(seerr::Error::is_away)
            || e.downcast_ref::<trackers::Error>().is_some_and(trackers::Error::is_away)
            || e.downcast_ref::<Arc<trackers::Error>>().is_some_and(|e| e.is_away())
    })
}

/// What the connection to a service says in Settings while it is away.
pub fn label(service: &str) -> String {
    format!("{service} can't be reached right now")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Instant;

    use super::*;

    /// Answers the checks as told, and from then on with the last.
    struct Fake {
        reach: Reach,
        there: Mutex<Vec<bool>>,
        asked: Mutex<u32>,
    }

    impl Fake {
        fn new(there: &[bool]) -> Self {
            Fake { reach: Reach::default(), there: Mutex::new(there.iter().rev().copied().collect()), asked: Mutex::default() }
        }

        fn fail(&self) {
            self.reach.ask(Instant::now(), false).ended(Instant::now(), false);
        }

        fn asked(&self) -> u32 {
            *self.asked.lock().unwrap()
        }
    }

    impl Asks for Fake {
        fn reach(&self) -> &Reach {
            &self.reach
        }

        async fn answers(&self) -> bool {
            *self.asked.lock().unwrap() += 1;
            let mut there = self.there.lock().unwrap();
            let there = if there.len() > 1 { there.pop().unwrap() } else { there[0] };
            self.reach.ask(Instant::now(), false).ended(Instant::now(), there);
            there
        }

        fn pauses(&self) -> Vec<Duration> {
            Again::server().pauses()
        }
    }

    async fn soon(f: impl Future<Output = ()>) -> bool {
        tokio::time::timeout(Duration::from_millis(10), f).await.is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn one_failed_request_is_checked_first() {
        let c = Fake::new(&[true, false]);
        let gone = gone(&c);
        tokio::pin!(gone);
        assert!(!soon(gone.as_mut()).await);
        assert_eq!(c.asked(), 0, "nothing failed yet");
        c.fail();
        assert!(!soon(gone.as_mut()).await, "it answers");
        c.fail();
        assert!(soon(gone.as_mut()).await);
        assert_eq!(c.asked(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn follows_the_client_that_is_in_use() {
        let (used, changed) = (Mutex::new(None), Notify::new());
        let gone = gone_from(|| used.lock().unwrap().take(), &changed);
        tokio::pin!(gone);
        assert!(!soon(gone.as_mut()).await, "signed out");
        for (there, is_gone) in [(true, false), (false, true)] {
            let c = Fake::new(&[there]);
            c.fail();
            *used.lock().unwrap() = Some(c);
            changed.notify_waiters();
            assert_eq!(soon(gone.as_mut()).await, is_gone);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_failed_before_anyone_listened_counts() {
        let c = Fake::new(&[false]);
        c.fail();
        assert!(soon(gone(&c)).await);
    }

    #[tokio::test(start_paused = true)]
    async fn it_is_asked_less_and_less_until_it_answers() {
        let c = Fake::new(&[false, false, false, true]);
        let start = tokio::time::Instant::now();
        back(&c, &Notify::new()).await;
        assert_eq!((c.asked(), start.elapsed().as_secs()), (4, 5 + 10 + 20 + 40));
    }

    #[tokio::test(start_paused = true)]
    async fn it_is_asked_at_once_when_told() {
        let (c, now) = (Fake::new(&[true]), Notify::new());
        now.notify_one();
        assert!(soon(back(&c, &now)).await);
    }

    /// The connection came while the check without one still ran.
    #[tokio::test(start_paused = true)]
    async fn being_told_during_a_check_counts() {
        let (c, now) = (Fake::new(&[true]), Notify::new());
        let mut checks = Checks::new(&c, &now);
        now.notify_waiters();
        checks.next().await;
        now.notify_waiters();
        assert!(soon(checks.next()).await);
        assert!(!soon(checks.next()).await, "only once");
    }

    /// As when a page loaded again before the next check.
    #[tokio::test(start_paused = true)]
    async fn it_is_asked_at_once_when_it_answers_something_else() {
        let (c, now) = (Fake::new(&[false, true]), Notify::new());
        let mut checks = Checks::new(&c, &now);
        c.reach.ask(Instant::now(), false).ended(Instant::now(), true);
        assert!(soon(checks.next()).await, "it was during a check");
        c.reach.ask(Instant::now(), false).ended(Instant::now(), true);
        assert!(!soon(checks.next()).await, "not again and again");
        let back = back(&c, &now);
        tokio::pin!(back);
        assert!(!soon(back.as_mut()).await);
        for (asked, is_back) in [(1, false), (2, true)] {
            c.reach.ask(Instant::now(), false).ended(Instant::now(), true);
            assert_eq!((soon(back.as_mut()).await, c.asked()), (is_back, asked));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn checks_go_over_to_another_client() {
        let (one, other, now) = (Fake::new(&[false]), Fake::new(&[false]), Notify::new());
        let answer = |c: &Fake| c.reach.ask(Instant::now(), false).ended(Instant::now(), true);
        let mut checks = Checks::new(&one, &now).of(&one);
        answer(&one);
        checks.was_answered();
        assert!(!soon(checks.next()).await, "only the check was");
        let mut checks = checks.of(&other);
        answer(&one);
        assert!(!soon(checks.next()).await, "nobody uses that one any more");
        answer(&other);
        assert!(soon(checks.next()).await);
    }

    #[test]
    fn a_proxy_that_answers_means_the_device_is_online() {
        let phone = "this iPhone";
        assert_eq!(server_away("Nas", false, phone), "Nas can't be reached. Check that the server is running and this iPhone is online.");
        assert!(!server_away("Nas", true, phone).contains("online"));
        assert_eq!(service_away("AniList", false, phone), "AniList can't be reached. Check that this iPhone is online.");
        assert_eq!(crate::again::goes_on(&service_away("AniList", true, phone)), "AniList is down right now. Kuragari keeps trying.");
    }

    #[test]
    fn a_service_that_answers_with_an_error_is_not_away() {
        let phone = "this iPhone";
        for by_proxy in [true, false] {
            assert!(says_away("AniList", &service_away("AniList", by_proxy, phone)));
            assert!(says_away("AniList", &crate::again::goes_on(&service_away("AniList", by_proxy, phone))));
            assert!(!says_away("AniList", &server_away("Your Jellyfin server", by_proxy, phone)));
        }
        assert!(!says_away("AniList", "AniList is busy right now. Try again in a minute."));
        let jellyfin = |status| anyhow::Error::from(jellyfin::Error::Status { status, body: String::new() }).context("the library");
        assert!(is_away(&jellyfin(503)) && !is_away(&jellyfin(500)));
        assert!(is_away(&Arc::new(trackers::Error::Http { status: 503, message: String::new() }).into()));
    }
}
