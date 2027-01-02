//! The connection to the server: the websocket its updates arrive on. While
//! watching together also how far its clock is off, and what it hears of this
//! player.
//!
//! An app calls [`keep`] once someone is signed in, and so hears what they
//! watch or mark on other devices ([`Host::changed_elsewhere`]).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, SystemTime};

use jellyfin::models::UserData;
use jellyfin::syncplay::TimeSync;
use jellyfin::{Client, Error, SocketMessage};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::{Moment, Report};

/// How long a Buffering / Ready report waits for the one before it.
const STATE_ORDER_WAIT: Duration = Duration::from_secs(5);
/// How long to wait for the websocket before asking for anything.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// How often to look whether the session is still the same.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Longer than this between two looks, and the app was asleep: the server has
/// given up on the connection, though nothing here says so.
const ASLEEP: Duration = Duration::from_secs(20);
/// The longest wait before the next try to connect: after the connection was
/// lost, and where there was none yet, as behind a proxy that lets none through.
const RETRY_MOST: Duration = Duration::from_secs(30);
const RETRY_MOST_WITHOUT: Duration = Duration::from_secs(5 * 60);
/// Changes made elsewhere come in bursts, as when a season is marked: they
/// count once it has been quiet for this long.
const QUIET: Duration = Duration::from_secs(1);
/// But they aren't kept back longer than this.
const HOLD_MOST: Duration = Duration::from_secs(5);
/// How long saying goodbye on a connection may take that is likely dead.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// The app a [`Line`] runs in.
pub trait Host: Send + Sync + 'static {
    fn rt(&self) -> &tokio::runtime::Handle;

    fn line(&self) -> &Line;

    /// The signed-in client.
    fn client(&self) -> Option<Client>;

    /// The server says something.
    fn heard(self: &Arc<Self>, message: SocketMessage);

    /// Something was watched or marked on another device, or may have been
    /// while there was no connection: what shows may be old.
    fn changed_elsewhere(self: &Arc<Self>);

    /// The websocket is back after it was lost. The server took this app out of
    /// its group meanwhile, which has to be joined again.
    fn reconnected(self: &Arc<Self>);

    /// The session is over: the group is gone with it.
    fn signed_out(self: &Arc<Self>);
}

#[derive(Default)]
pub struct Line {
    socket: Mutex<Option<SocketTask>>,
    clock: RwLock<TimeSync>,
    /// Which clock loop is the current one.
    clock_turn: AtomicU64,
    /// The last thing the server was told of this player: the next waits for it.
    last_state: Mutex<Option<Told>>,
    look: Notify,
    /// The connection is to be closed and made again.
    anew: AtomicBool,
}

struct Told {
    task: JoinHandle<()>,
    /// The next one says the same anew, so this may be given up for it.
    passes: bool,
}

/// Changes that wait for the burst they came in to end.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Burst(Option<(Instant, Instant)>);

impl Burst {
    fn add(&mut self, now: Instant) {
        let first = self.0.map_or(now, |(first, _)| first);
        self.0 = Some((first, now));
    }

    fn ends(&self) -> Option<Instant> {
        self.0.map(|(first, last)| (last + QUIET).min(first + HOLD_MOST))
    }

    /// Waits for its end, for good while there is none.
    async fn over(self) {
        match self.ends() {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }
}

/// Whether the server only says what this app did itself (`wrote`). The seasons
/// and folders of a title come with it, and are the ones with a count.
fn is_own(changed: &[UserData], wrote: impl Fn(&str) -> bool) -> bool {
    let titles = || changed.iter().filter(|c| c.unplayed_item_count.is_none());
    let own = |c: &UserData| c.item_id.as_deref().is_some_and(&wrote);
    if titles().next().is_some() { titles().all(own) } else { changed.iter().all(own) }
}

struct SocketTask {
    token: String,
    connected: watch::Receiver<bool>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Line {
    pub fn now(&self) -> Moment {
        Moment::now(self.clock.read().map(|c| c.clone()).unwrap_or_default())
    }

    /// Closes the connection and makes another: whoever is at the other end is to
    /// be checked again.
    pub fn connect_anew(&self) {
        self.anew.store(true, Ordering::Relaxed);
        self.woke();
    }

    /// The app may have slept: the connection is looked at now rather than in
    /// a few seconds.
    pub fn woke(&self) {
        self.look.notify_waiters();
        // One that is about to wait hears it too.
        self.look.notify_one();
    }

    /// Ends the clock's loop: out of the group.
    pub fn stop_clock(&self) {
        self.clock_turn.fetch_add(1, Ordering::Relaxed);
    }
}

/// Runs a request whose answer comes over the websocket. `what`: for the log.
pub fn send(host: &impl Host, what: &'static str, request: impl Future<Output = jellyfin::Result<()>> + Send + 'static) {
    host.rt().spawn(async move {
        if let Err(e) = request.await {
            log::warn!("syncplay {what}: {e}");
        }
    });
}

/// Sends Buffering or Ready after the previous one has finished, so they reach
/// the server in order: a Ready overtaken by its Buffering would leave the
/// group waiting for us.
pub fn report(host: &impl Host, client: Client, report: Report) {
    let passes = !report.rejoins;
    tell(host, passes, async move {
        if report.rejoins {
            let _ = client.syncplay_set_ignore_wait(false).await;
        }
        let r = if report.ready { client.syncplay_ready(&report.state).await } else { client.syncplay_buffering(&report.state).await };
        if let Err(e) = r {
            log::debug!("syncplay {}: {e}", if report.ready { "ready" } else { "buffering" });
        }
    });
}

/// Runs `request` once the one before is through, or has hung for too long.
fn tell(host: &impl Host, passes: bool, request: impl Future<Output = ()> + Send + 'static) {
    let mut last = lock(&host.line().last_state);
    let previous = last.take();
    let task = host.rt().spawn(async move {
        match previous {
            // Dropped rather than let it land after this one.
            Some(Told { mut task, passes: true }) => {
                if tokio::time::timeout(STATE_ORDER_WAIT, &mut task).await.is_err() {
                    task.abort();
                }
            }
            Some(Told { task, .. }) => drop(task.await),
            None => {}
        }
        request.await;
    });
    *last = Some(Told { task, passes });
}

/// Tells the server whether the group waits for this player, in order with
/// [`report`].
pub fn ignore_wait(host: &impl Host, client: Client, ignore: bool) {
    tell(host, false, async move {
        if let Err(e) = client.syncplay_set_ignore_wait(ignore).await {
            log::debug!("syncplay ignore wait: {e}");
        }
    });
}

/// Measures the clock offset (quickly at first, then twice a minute) and
/// tells the server our latency, until [`Line::stop_clock`].
pub fn start_clock<H: Host>(host: &Arc<H>) {
    let Some(client) = host.client() else { return };
    let line = host.line();
    let turn = line.clock_turn.fetch_add(1, Ordering::Relaxed) + 1;
    if let Ok(mut c) = line.clock.write() {
        *c = TimeSync::default();
    }
    let host2 = host.clone();
    host.rt().spawn(async move {
        let mut round = 0u32;
        while host2.line().clock_turn.load(Ordering::Relaxed) == turn {
            match client.time_sample().await {
                Ok(sample) => {
                    let rtt = host2
                        .line()
                        .clock
                        .write()
                        .map(|mut c| {
                            c.add(sample);
                            c.rtt_ms()
                        })
                        .unwrap_or(sample.rtt_ms);
                    if (round % 4 == 3 || round == 0)
                        && let Err(e) = client.syncplay_ping(rtt).await
                    {
                        log::debug!("syncplay ping: {e}");
                    }
                }
                Err(e) => log::debug!("time sync: {e}"),
            }
            round += 1;
            let wait = if round < 8 { Duration::from_secs(1) } else { Duration::from_secs(30) };
            tokio::time::sleep(wait).await;
        }
    });
}

fn token(client: &Client) -> Option<String> {
    client.session().map(|s| s.access_token)
}

/// Keeps the websocket open for the signed-in session, until it is signed out.
pub fn keep<H: Host>(host: &Arc<H>) {
    drop(receiver(host));
}

/// Starts the websocket for the signed-in session if needed. The future
/// resolves once it is connected (requests made before that would miss
/// the group's answer).
pub fn connect<H: Host>(host: &Arc<H>) -> impl Future<Output = jellyfin::Result<()>> + Send + 'static {
    let first = receiver(host);
    if first.as_ref().is_some_and(|connected| !*connected.borrow()) {
        // It may be waiting minutes for its next try.
        host.line().woke();
    }
    let host = host.clone();
    async move {
        let mut rx = first;
        // A second try for a loop that was exiting when we looked: its
        // sender drops, and the next look starts a new one.
        for _ in 0..2 {
            let Some(mut current) = rx.take().or_else(|| receiver(&host)) else {
                return Err(Error::NotSignedIn);
            };
            match tokio::time::timeout(CONNECT_WAIT, current.wait_for(|c| *c)).await {
                Ok(Ok(_)) => return Ok(()),
                // The loop ended (sender dropped): look again.
                Ok(Err(_)) => continue,
                Err(_) => break,
            }
        }
        Err(Error::Socket("couldn't connect to the server".into()))
    }
}

/// The connection state of the socket loop for the signed-in session,
/// starting the loop if none runs for it.
fn receiver<H: Host>(host: &Arc<H>) -> Option<watch::Receiver<bool>> {
    let client = host.client()?;
    let tok = token(&client)?;
    let mut slot = lock(&host.line().socket);
    if let Some(task) = slot.as_ref().filter(|t| t.token == tok) {
        return Some(task.connected.clone());
    }
    let (tx, connected) = watch::channel(false);
    *slot = Some(SocketTask { token: tok.clone(), connected: connected.clone() });
    host.rt().spawn(socket_loop(host.clone(), client, tok, tx));
    Some(connected)
}

/// For log lines: a network error's text includes the request URL, and the
/// websocket URL carries the access token.
fn without_url(e: Error) -> Error {
    match e {
        Error::Http(e) => Error::Http(e.without_url()),
        other => other,
    }
}

/// Keeps the socket open (reconnecting with backoff) until sign-out or a
/// new sign-in.
async fn socket_loop<H: Host>(host: Arc<H>, client: Client, tok: String, connected: watch::Sender<bool>) {
    let still_signed_in = || host.client().and_then(|c| token(&c)).as_deref() == Some(tok.as_str());
    let mut backoff = Duration::from_secs(1);
    let mut lost = false;
    let mut failed = false;
    // The app was away: it hears of it even if the connection doesn't come back.
    let mut away = false;
    while still_signed_in() {
        // Before connecting: what is asked meanwhile may come after the check.
        host.line().anew.store(false, Ordering::Relaxed);
        match client.connect_socket().await {
            Ok(mut socket) => {
                backoff = Duration::from_secs(1);
                away = false;
                // Whatever came before this moment was missed.
                let missed = lost || std::mem::take(&mut failed);
                let _ = connected.send(true);
                log::info!("websocket connected");
                if std::mem::replace(&mut lost, true) {
                    host.reconnected();
                }
                if missed {
                    host.changed_elsewhere();
                }
                let mut burst = Burst::default();
                let mut check = tokio::time::interval(LOOK_EVERY);
                let mut looked = SystemTime::now();
                loop {
                    tokio::select! {
                        msg = socket.next() => match msg {
                            Some(Ok(SocketMessage::UserDataChanged(changed))) => {
                                if !is_own(&changed, |id| client.wrote_lately(id)) {
                                    burst.add(Instant::now());
                                }
                            }
                            Some(Ok(msg)) => host.heard(msg),
                            Some(Err(e)) => {
                                log::warn!("websocket: {}", without_url(e));
                                break;
                            }
                            None => break,
                        },
                        () = burst.over() => {
                            burst = Burst::default();
                            host.changed_elsewhere();
                        }
                        _ = async { tokio::select! { _ = check.tick() => {}, _ = host.line().look.notified() => {} } } => {
                            let slept = looked.elapsed().is_ok_and(|t| t > ASLEEP);
                            looked = SystemTime::now();
                            away = slept;
                            if slept || host.line().anew.swap(false, Ordering::Relaxed) || !still_signed_in() {
                                let _ = tokio::time::timeout(CLOSE_WAIT, socket.close()).await;
                                break;
                            }
                        }
                    }
                }
                let _ = connected.send(false);
            }
            Err(Error::Unauthorized) => break,
            Err(e) => {
                // Once, not at every try while the server is away.
                let level = if std::mem::replace(&mut failed, true) { log::Level::Debug } else { log::Level::Warn };
                log::log!(level, "websocket connect: {}", without_url(e));
                if std::mem::take(&mut away) {
                    host.changed_elsewhere();
                }
            }
        }
        if !still_signed_in() {
            break;
        }
        // Only asleep: the server is likely there.
        if away {
            continue;
        }
        let waits = SystemTime::now();
        tokio::select! {
            _ = tokio::time::sleep(backoff) => {}
            _ = host.line().look.notified() => {
                if waits.elapsed().is_ok_and(|t| t > ASLEEP) {
                    away = true;
                }
            }
        }
        backoff = (backoff * 2).min(if lost { RETRY_MOST } else { RETRY_MOST_WITHOUT });
    }
    let is_last = {
        let mut slot = lock(&host.line().socket);
        slot.take_if(|t| t.token == tok).is_some()
    };
    // Unless another session has its own by now.
    if is_last {
        host.signed_out();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_elsewhere_isnt_hidden_by_one_made_here() {
        let title = |id: &str| UserData { item_id: Some(id.into()), ..Default::default() };
        let season = |id: &str| UserData { unplayed_item_count: Some(3), ..title(id) };
        let wrote = |id: &str| ["e1", "s1"].contains(&id);
        assert!(is_own(&[title("e1"), season("s1")], wrote));
        assert!(is_own(&[title("e1"), season("s2")], wrote), "its season wasn't touched itself");
        assert!(!is_own(&[title("e1"), title("e2"), season("s1")], wrote));
        assert!(!is_own(&[title("e2"), season("s1")], wrote), "the season was marked here, and then this");
        // A favourite show.
        assert!(is_own(&[season("s1")], wrote) && !is_own(&[season("s2")], wrote));
    }

    #[test]
    fn a_burst_ends_once_it_is_quiet_but_never_waits_for_long() {
        let start = Instant::now();
        let after = |secs: f64| start + Duration::from_secs_f64(secs);
        let mut burst = Burst::default();
        assert_eq!(burst.ends(), None);
        burst.add(start);
        assert_eq!(burst.ends(), Some(after(1.0)));
        burst.add(after(0.5));
        assert_eq!(burst.ends(), Some(after(1.5)));
        // A long series that is marked goes on for a while.
        burst.add(after(4.5));
        assert_eq!(burst.ends(), Some(after(5.0)));
    }
}
