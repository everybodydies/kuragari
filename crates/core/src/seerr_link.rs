//! The connection to Seerr: made in Settings, saved, made again at every
//! start, and followed while it is in use. The same in both apps.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use seerr::{Client, User};
use store::Store;
use store::secrets::Secrets;
use tokio::runtime::Handle;
use tokio::sync::Notify;

use crate::away;
use crate::certificates::{self, Server};
use crate::requests::{RestoreFailure, check, connected_label, restore_failure};
use crate::saved::save_sign_in;
use crate::seerr_address::{Trouble, connect_error_text, find};

pub const URL_KEY: &str = "seerr.url";
pub const SECRET_KEY: &str = "seerr.api_key";

/// The app that a [`Link`] is in.
pub trait Host: Send + Sync + 'static {
    fn rt(&self) -> &Handle;

    fn store(&self) -> &Store;

    fn secrets(&self) -> store::Result<Secrets>;

    fn seerr_link(&self) -> &Link;

    /// The connection is as `now` says. Told in order, one at a time.
    fn seerr_changed(self: &Arc<Self>, now: State, news: News);

    /// Something went wrong that the user should hear of.
    fn seerr_trouble(self: &Arc<Self>, message: String);
}

/// What happened to the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// Only what Settings says about it is different.
    Looks,
    /// It is another one, or none: nothing of the last one stays.
    Other,
    /// Seerr answers again: what couldn't load can now.
    Back,
}

/// The connection as Settings shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// There is one to ask, even while Seerr is away.
    pub connected: bool,
    /// It is being made or checked.
    pub busy: bool,
    pub label: String,
    /// Where Seerr is, or was before it was disconnected.
    pub address: String,
    /// It can't be reached.
    pub away: bool,
    /// It was to be connected, and its certificate was turned down: the user
    /// can be asked about it.
    pub refused: Option<Server>,
}

impl State {
    /// Before [`start`].
    pub fn saved(store: &Store) -> Self {
        let address = store.get::<String>(URL_KEY).unwrap_or_else(|e| {
            log::warn!("seerr: reading the saved address: {e}");
            None
        });
        let address = address.filter(|a| !a.trim().is_empty()).unwrap_or_default();
        // Until the saved key is read.
        let busy = !address.is_empty();
        State { busy, label: if busy { "Checking…" } else { "Not connected" }.into(), address, ..State::default() }
    }

    fn says(&mut self, connected: bool, busy: bool, label: impl Into<String>) {
        (self.connected, self.busy, self.label) = (connected, busy, label.into());
        self.refused = None;
    }
}

struct Now {
    state: State,
    client: Option<Client>,
    /// `None` while Seerr hasn't said.
    user: Option<User>,
    /// Goes up with every connect, disconnect and start: what was asked
    /// before no longer counts.
    generation: u64,
    /// What is saved is to be forgotten, unless another sign-in replaces it
    /// first.
    forget: bool,
}

impl Now {
    fn leave(&mut self) {
        (self.client, self.user, self.state.away) = (None, None, false);
    }
}

pub struct Link {
    now: Mutex<Now>,
    /// Held while the app is told, so two changes arrive in order.
    telling: Mutex<()>,
    /// Held while the sign-in is saved or forgotten, so neither undoes the other.
    saving: Mutex<()>,
    /// Asks Seerr at once whether it is there. Also told when the connection
    /// is another one.
    look: Notify,
}

fn usable<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub const fn new() -> Self {
        let state = State { connected: false, busy: false, label: String::new(), address: String::new(), away: false, refused: None };
        Link {
            now: Mutex::new(Now { state, client: None, user: None, generation: 0, forget: false }),
            telling: Mutex::new(()),
            saving: Mutex::new(()),
            look: Notify::const_new(),
        }
    }

    pub fn state(&self) -> State {
        usable(&self.now).state.clone()
    }

    pub fn client(&self) -> Option<Client> {
        usable(&self.now).client.clone()
    }

    /// The client, and who it is signed in as once Seerr said so.
    pub fn signed_in(&self) -> Option<(Client, Option<User>)> {
        let now = usable(&self.now);
        now.client.clone().map(|c| (c, now.user.clone()))
    }

    /// Seerr says who `client` is signed in as.
    pub fn is_user(&self, client: &Client, user: &User) {
        let mut now = usable(&self.now);
        if now.client.as_ref().is_some_and(|c| c.base_url() == client.base_url()) {
            now.user = Some(user.clone());
        }
    }

    /// Tells one connection from the next.
    pub fn generation(&self) -> u64 {
        usable(&self.now).generation
    }

    /// The client, which can take up to `wait` to be there.
    pub async fn soon(&self, wait: Duration) -> Option<Client> {
        let end = tokio::time::Instant::now() + wait;
        loop {
            if let Some(client) = self.client() {
                return Some(client);
            }
            if !self.state().busy || tokio::time::Instant::now() >= end {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// The app is in front again, or the network is another one: a Seerr that
    /// was away may be back.
    pub fn look_again(&self) {
        self.look.notify_waiters();
    }

    fn next(&self) -> u64 {
        let mut now = usable(&self.now);
        now.generation += 1;
        now.generation
    }
}

impl Default for Link {
    fn default() -> Self {
        Self::new()
    }
}

/// Changes connection number `generation` and tells the app. False when it is
/// another one by now.
fn change<H: Host>(app: &Arc<H>, generation: u64, change: impl FnOnce(&mut Now) -> News) -> bool {
    let link = app.seerr_link();
    let _telling = usable(&link.telling);
    let (state, news) = {
        let mut now = usable(&link.now);
        if now.generation != generation {
            return false;
        }
        let news = change(&mut now);
        (now.state.clone(), news)
    };
    app.seerr_changed(state, news);
    true
}

/// Connects to the Seerr that was saved, if there is one.
pub fn start<H: Host>(app: &Arc<H>) {
    let generation = app.seerr_link().next();
    let state = State::saved(app.store());
    let address = state.address.clone();
    change(app, generation, |now| {
        now.state = state;
        News::Looks
    });
    if !address.is_empty() {
        app.rt().spawn(restore(app.clone(), address, generation));
    }
}

/// Connects to another Seerr, and saves it once it answered.
pub fn connect<H: Host>(app: &Arc<H>, address: &str, api_key: String) {
    let link = app.seerr_link();
    let generation = link.next();
    link.look_again();
    let client = Client::new(address, &api_key);
    change(app, generation, |now| {
        now.leave();
        match &client {
            Ok(_) => now.state.says(false, true, "Connecting…"),
            Err(e) => now.state.says(false, false, connect_error_text(e)),
        }
        News::Other
    });
    if client.is_ok() {
        app.rt().spawn(first(app.clone(), address.trim().to_owned(), api_key, generation));
    }
}

/// Forgets the connection. While one is being made, this cancels it.
pub fn disconnect<H: Host>(app: &Arc<H>) {
    let link = app.seerr_link();
    let generation = link.next();
    link.look_again();
    change(app, generation, |now| {
        now.leave();
        now.forget = true;
        now.state.says(false, false, "Not connected");
        News::Other
    });
    let app = app.clone();
    app.rt().clone().spawn(async move {
        // Also when another one is being made: that may fail.
        let forgotten = saving(&app, |app| {
            if usable(&app.seerr_link().now).forget {
                app.store().delete(URL_KEY)?;
                app.secrets()?.delete(SECRET_KEY)?;
                certificates::tidy(app.store());
            }
            Ok(())
        });
        if let Err(e) = forgotten.await {
            log::warn!("forgetting the Seerr sign-in: {e}");
            app.seerr_trouble("Couldn't forget the Seerr sign-in. Try disconnecting again.".into());
        }
    });
}

/// Does `work` on what is saved, one after another.
async fn saving<H: Host>(app: &Arc<H>, work: impl FnOnce(&H) -> store::Result<()> + Send + 'static) -> Result<(), String> {
    let app = app.clone();
    let done = tokio::task::spawn_blocking(move || {
        let _one = usable(&app.seerr_link().saving);
        work(&app)
    });
    done.await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

async fn first<H: Host>(app: Arc<H>, address: String, api_key: String, generation: u64) {
    let checked = async {
        let client = find(&address, &api_key).await?;
        match check(&client).await {
            Ok((status, user)) => Ok((client, status, user)),
            Err(why) => Err(Trouble::new(why, &client)),
        }
    };
    let checked = checked.await;
    let connected = checked.as_ref().ok().map(|(client, ..)| client.clone());
    let current = change(&app, generation, |now| match checked {
        Ok((client, status, user)) => {
            let base = client.base_url();
            now.state.says(true, false, connected_label(base, &user, &status.version));
            now.state.address = base.to_owned();
            (now.client, now.user) = (Some(client), Some(user));
            News::Other
        }
        Err(e) => {
            log::warn!("seerr: connecting: {}", e.why);
            now.state.says(false, false, e.text());
            now.state.refused = e.refused();
            News::Looks
        }
    });
    let Some(client) = connected.filter(|_| current) else {
        return;
    };
    let base = client.base_url().to_owned();
    let saved = saving(&app, move |app| {
        let link = app.seerr_link();
        if link.generation() != generation {
            return Ok(());
        }
        save_sign_in(&app.secrets()?, app.store(), SECRET_KEY, api_key.trim(), URL_KEY, &base)?;
        certificates::tidy(app.store());
        let mut now = usable(&link.now);
        // Not if it was disconnected while this was saved.
        now.forget &= now.generation != generation;
        Ok(())
    });
    if let Err(e) = saved.await
        && app.seerr_link().generation() == generation
    {
        app.seerr_trouble(format!("Seerr is connected, but only until the app closes: {e}"));
    }
    follow(&app, &client, generation).await;
}

async fn restore<H: Host>(app: Arc<H>, address: String, generation: u64) {
    let reading = app.clone();
    let client = tokio::task::spawn_blocking(move || {
        let key = reading.secrets().and_then(|s| s.get(SECRET_KEY)).map_err(|e| format!("Couldn't read the Seerr API key: {e}"))?;
        let key = key.filter(|k| !k.trim().is_empty()).ok_or("The API key is no longer saved. Paste it again to reconnect.")?;
        Client::new(&address, &key).map_err(|e| e.to_string())
    });
    let client = client.await.map_err(|e| e.to_string()).flatten();
    // Used at once: the pages find out by themselves if it is away.
    let current = change(&app, generation, |now| match &client {
        Ok(client) => {
            now.client = Some(client.clone());
            now.state.says(true, true, "Checking…");
            News::Other
        }
        Err(e) => {
            now.state.says(false, false, e.clone());
            News::Looks
        }
    });
    if let Ok(client) = client
        && current
        && look(&app, &client, generation, false).await
    {
        follow(&app, &client, generation).await;
    }
}

/// Notices when Seerr is away, as long as the connection is this one.
async fn follow<H: Host>(app: &Arc<H>, client: &Client, generation: u64) {
    let link = app.seerr_link();
    loop {
        let other = away::listen(&link.look);
        if link.generation() != generation {
            return;
        }
        tokio::select! {
            () = away::gone(client) => {
                if !look(app, client, generation, true).await {
                    return;
                }
            }
            () = other => {}
        }
    }
}

/// Asks Seerr whether it is there, and later again while it isn't. False when
/// the connection ended or is another one. `troubled`: it didn't answer
/// just now.
async fn look<H: Host>(app: &Arc<H>, client: &Client, generation: u64, mut troubled: bool) -> bool {
    let mut checks = away::Checks::new(client, &app.seerr_link().look);
    loop {
        let checked = check(client).await;
        let mut again = false;
        let current = change(app, generation, |now| {
            now.state.away = checked.as_ref().is_err_and(seerr::Error::is_away);
            match &checked {
                Ok((status, user)) => {
                    now.state.says(true, false, connected_label(client.base_url(), user, &status.version));
                    now.user = Some(user.clone());
                    if troubled { News::Back } else { News::Looks }
                }
                Err(e) => match restore_failure(e) {
                    RestoreFailure::Rejected => {
                        now.leave();
                        now.state.says(false, false, e.to_string());
                        News::Other
                    }
                    RestoreFailure::KeepSaved(label) => {
                        log::warn!("seerr: {e}");
                        now.state.says(true, false, label);
                        again = true;
                        News::Looks
                    }
                },
            }
        });
        if !current {
            return false;
        }
        if !again {
            return checked.is_ok();
        }
        troubled = true;
        checks.next().await;
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    struct App {
        rt: Handle,
        store: Store,
        secrets: Secrets,
        link: Link,
    }

    impl Host for App {
        fn rt(&self) -> &Handle {
            &self.rt
        }
        fn store(&self) -> &Store {
            &self.store
        }
        fn secrets(&self) -> store::Result<Secrets> {
            Ok(self.secrets.clone())
        }
        fn seerr_link(&self) -> &Link {
            &self.link
        }
        fn seerr_changed(self: &Arc<Self>, _: State, _: News) {}
        fn seerr_trouble(self: &Arc<Self>, message: String) {
            panic!("{message}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_that_fails_right_after_disconnecting_doesnt_bring_the_old_one_back() {
        let app = Arc::new(App {
            rt: Handle::current(),
            store: Store::open_in_memory().unwrap(),
            secrets: Secrets::in_memory(),
            link: Link::new(),
        });
        app.store.set(URL_KEY, &"http://old.example").unwrap();
        app.secrets.set(SECRET_KEY, "old key").unwrap();
        let refuses = MockServer::start().await;
        Mock::given(any()).respond_with(ResponseTemplate::new(403)).mount(&refuses).await;

        // The keychain is slow: nothing is forgotten before the next one is made.
        let slow = tokio::task::block_in_place(|| {
            let slow = usable(&app.link.saving);
            disconnect(&app);
            connect(&app, &refuses.uri(), "wrong key".into());
            slow
        });
        while app.link.state().busy {
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(slow);
        for _ in 0..500 {
            if app.secrets.get(SECRET_KEY).unwrap().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(app.secrets.get(SECRET_KEY).unwrap(), None);
        assert_eq!(app.store.get::<String>(URL_KEY).unwrap(), None);
        assert!(!app.link.state().connected);
    }
}
