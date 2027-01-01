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

/// On a title's page or in a season, for what was never loaded.
pub const REST: &str = "The rest shows when Jellyfin is back.";
/// Where a library's list ends for now.
pub const MORE: &str = "More titles show when Jellyfin is back.";

/// What `ask` answers for a page, and whether that is only what is
/// [remembered](jellyfin::Client::remembered): the server's answer, or while it
/// is away, or as good as gone ([`reach::Reach::is_gone`]), what it said before.
/// `away`: that is known already, so it isn't asked unless nothing is remembered.
pub async fn or_remembered<T, F>(client: &jellyfin::Client, away: bool, ask: impl Fn(jellyfin::Client) -> F) -> (jellyfin::Result<T>, bool)
where
    F: Future<Output = jellyfin::Result<T>>,
{
    if away && let Ok(known) = ask(client.remembered()).await {
        return (Ok(known), true);
    }
    let since = tokio::time::Instant::now();
    let asked = ask(client.clone());
    tokio::pin!(asked);
    let answer = if away {
        unless_gone_since(client, since, asked).await
    } else {
        let early = tokio::select! {
            biased;
            answer = &mut asked => Some(answer),
            () = looks(client, since, jellyfin::Client::is_gone) => None,
            () = checks(client, since) => None,
        };
        match early {
            Some(answer) => answer,
            // The page doesn't stay empty until the request fails. That goes on
            // meanwhile: it may hold what the other waits for.
            None => {
                let gone = std::time::Instant::now();
                tokio::select! {
                    biased;
                    known = ask(client.remembered()) => match known {
                        Ok(known) => {
                            // Nobody waits for the request any more, so it can't say so itself.
                            client.reach().ask(gone, false).ended(std::time::Instant::now(), false);
                            return (Ok(known), true);
                        }
                        Err(_) => unless_gone_since(client, since, asked).await,
                    },
                    answer = &mut asked => answer,
                }
            }
        }
    };
    match answer {
        // One whose certificate changed isn't away: the page has to say so.
        Err(e) if e.is_away() && !e.is_certificate() && !away => match ask(client.remembered()).await {
            Ok(known) => (Ok(known), true),
            Err(_) => (Err(e), false),
        },
        answer => (answer, false),
    }
}

/// What `ask` answers for a page. Once the server couldn't be reached it isn't
/// waited for: another request failed meanwhile or just before, so this one
/// would only keep the page empty. The page asks again when the server is back.
pub async fn unless_gone<T>(client: &jellyfin::Client, ask: impl Future<Output = jellyfin::Result<T>>) -> jellyfin::Result<T> {
    unless_gone_since(client, tokio::time::Instant::now(), ask).await
}

async fn unless_gone_since<T>(
    client: &jellyfin::Client,
    since: tokio::time::Instant,
    ask: impl Future<Output = jellyfin::Result<T>>,
) -> jellyfin::Result<T> {
    tokio::select! {
        biased;
        answer = ask => answer,
        () = looks(client, since, |client| client.reach().has_failed()) => Err(jellyfin::Error::NotRemembered),
    }
}

/// Asks the server something small while an answer takes long, and never ends:
/// again and again, as it can go away after the first. One that answers this is there, only slow: it isn't [gone](jellyfin::Client::is_gone) then.
async fn checks(client: &jellyfin::Client, since: tokio::time::Instant) {
    tokio::time::sleep_until(since + CHANCE).await;
    loop {
        client.answers().await;
        tokio::time::sleep(CHANCE).await;
    }
}

/// Waits until `so` is true of `client`, but at least [`CHANCE`] from `since` on.
async fn looks(client: &jellyfin::Client, since: tokio::time::Instant, so: impl Fn(&jellyfin::Client) -> bool) {
    tokio::time::sleep_until(since + CHANCE).await;
    while !so(client) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// How long a page's request is waited for even if the one before it failed.
const CHANCE: Duration = Duration::from_secs(2);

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

/// Whether `text`, which a page would show, only says that somebody is away:
/// the app's one notice ([`crate::sign`]) says that.
pub fn says_gone(text: &str) -> bool {
    ["can't be reached", "couldn't be reached", "Couldn't reach", " is down right now", "until Jellyfin is back"].iter().any(|s| text.contains(s))
}

/// What went wrong with a page that is made from several answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trouble {
    /// Somebody can't be reached. The app's one notice says who.
    pub gone: bool,
    /// The rest, or "".
    pub says: String,
}

impl Trouble {
    pub fn add(&mut self, text: &str) {
        if says_gone(text) {
            self.gone = true;
        } else if !text.is_empty() {
            if !self.says.is_empty() {
                self.says.push(' ');
            }
            self.says.push_str(text);
        }
    }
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
            assert!(says_gone(&service_away("AniList", by_proxy, phone)) && says_gone(&server_away("Nas", by_proxy, phone)));
            assert!(says_away("AniList", &crate::again::goes_on(&service_away("AniList", by_proxy, phone))));
            assert!(!says_away("AniList", &server_away("Your Jellyfin server", by_proxy, phone)));
        }
        let busy = "AniList is busy right now. Try again in a minute.";
        assert!(!says_away("AniList", busy) && !says_gone(busy));
        let jellyfin = |status| anyhow::Error::from(jellyfin::Error::Status { status, body: String::new() }).context("the library");
        assert!(is_away(&jellyfin(503)) && !is_away(&jellyfin(500)));
        assert!(is_away(&Arc::new(trackers::Error::Http { status: 503, message: String::new() }).into()));
    }

    #[tokio::test]
    async fn what_the_server_said_stands_in_while_it_is_away() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::builder().start().await;
        let film = |name| ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Id": "m", "Name": name }));
        Mock::given(path("/Items/m")).respond_with(film("Dune")).up_to_n_times(1).mount(&server).await;
        Mock::given(path("/Items/m")).respond_with(film("Dune: Part One")).mount(&server).await;
        let device = jellyfin::DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "0".into() };
        let session = jellyfin::Session { user_id: "u".into(), user_name: "u".into(), access_token: "t".into(), server_id: "s".into() };
        let client = jellyfin::Client::new(&server.uri(), device).unwrap().with_session(session);
        let ask = |id: &'static str| move |client: jellyfin::Client| async move { client.item(id).await.map(|i| i.name) };
        client.item("m").await.unwrap();

        // Known to be away, it isn't asked. One that is there is.
        assert_eq!(or_remembered(&client, true, ask("m")).await.0.unwrap(), "Dune");
        let (name, remembered) = or_remembered(&client, false, ask("m")).await;
        assert_eq!((name.unwrap().as_str(), remembered), ("Dune: Part One", false));
        drop(server);
        let (name, remembered) = or_remembered(&client, false, ask("m")).await;
        assert_eq!((name.unwrap().as_str(), remembered), ("Dune: Part One", true));
        // With nothing remembered the page has to say why it is empty.
        let (missing, remembered) = or_remembered(&client, false, ask("other")).await;
        assert!(!remembered && !matches!(missing, Err(jellyfin::Error::NotRemembered)) && missing.unwrap_err().is_away());
    }

    /// Or the page would never show what is new on a slow disk.
    #[tokio::test]
    async fn a_slow_answer_is_waited_for_while_the_server_is_there() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let film = |name| ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Id": "m", "Name": name }));
        Mock::given(path("/Items/m")).respond_with(film("Dune")).up_to_n_times(1).mount(&server).await;
        // Longer than one check lasts.
        Mock::given(path("/Items/m")).respond_with(film("Dune: Part One").set_delay(Duration::from_secs(10))).mount(&server).await;
        let device = jellyfin::DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "0".into() };
        let session = jellyfin::Session { user_id: "u".into(), user_name: "u".into(), access_token: "t".into(), server_id: "s".into() };
        let client = jellyfin::Client::new(&server.uri(), device).unwrap().with_session(session);
        let ask = |client: jellyfin::Client| async move { client.item("m").await.map(|i| i.name) };
        client.item("m").await.unwrap();
        let (name, remembered) = or_remembered(&client, false, ask).await;
        assert_eq!((name.unwrap().as_str(), remembered), ("Dune: Part One", false));

        // It answers the first check and then nothing more.
        let server = MockServer::start().await;
        Mock::given(path("/Items/m")).respond_with(film("Dune")).up_to_n_times(1).mount(&server).await;
        Mock::given(path("/Users/Me")).respond_with(ResponseTemplate::new(401)).up_to_n_times(1).mount(&server).await;
        Mock::given(wiremock::matchers::any()).respond_with(film("late").set_delay(Duration::from_secs(25))).mount(&server).await;
        let client = jellyfin::Client::new(&server.uri(), client.device().clone()).unwrap().with_session(client.session().unwrap());
        client.item("m").await.unwrap();
        let (start, told) = (Instant::now(), client.reach().failures());
        let (name, remembered) = or_remembered(&client, false, ask).await;
        assert_eq!((name.unwrap().as_str(), remembered), ("Dune", true));
        assert!(told.has_changed().unwrap() && client.reach().has_failed());
        assert!(start.elapsed() < Duration::from_secs(12), "{:?}", start.elapsed());
    }

    /// As when the computer it runs on is switched off: nothing refuses, so each
    /// request waits until its time is up.
    #[tokio::test]
    async fn a_page_isnt_empty_until_a_silent_server_gives_up() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let film = ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Id": "m", "Name": "Dune" }));
        Mock::given(path("/Items/m")).respond_with(film.clone()).up_to_n_times(1).mount(&server).await;
        Mock::given(wiremock::matchers::any()).respond_with(film.set_delay(Duration::from_secs(25))).mount(&server).await;
        let device = jellyfin::DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "0".into() };
        let session = jellyfin::Session { user_id: "u".into(), user_name: "u".into(), access_token: "t".into(), server_id: "s".into() };
        let client = jellyfin::Client::new(&server.uri(), device).unwrap().with_session(session);
        let ask = |id: &'static str| move |client: jellyfin::Client| async move { client.item(id).await.map(|i| i.name) };
        client.item("m").await.unwrap();

        // Nothing is known yet: it may only be slow, but the page has something to show.
        let (start, told) = (Instant::now(), client.reach().failures());
        let (name, remembered) = or_remembered(&client, false, ask("m")).await;
        assert_eq!((name.unwrap().as_str(), remembered), ("Dune", true));
        assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
        assert!(told.has_changed().unwrap(), "so that the server is checked");

        // What is asked of another service meanwhile can be shared by both.
        let shared = tokio::sync::Mutex::new(());
        let ask = |client: jellyfin::Client| {
            let shared = &shared;
            async move {
                let _held = shared.lock().await;
                if !client.is_remembered() {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
                Ok(client.is_remembered())
            }
        };
        let asked = tokio::time::timeout(Duration::from_secs(8), or_remembered(&client, false, ask)).await;
        assert!(asked.is_ok(), "they wait for each other");
        let ask = |id: &'static str| move |client: jellyfin::Client| async move { client.item(id).await.map(|i| i.name) };

        // From now on it is known: a page that nothing is remembered of says so soon.
        let start = Instant::now();
        let (missing, remembered) = or_remembered(&client, false, ask("other")).await;
        assert!(!remembered && missing.unwrap_err().is_away());
        assert!(unless_gone(&client, ask("other")(client.clone())).await.unwrap_err().is_away());
        assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    }
}
