//! What Kuragari's iOS app calls in Rust.
//!
//! One [`Kuragari`] object for the whole app: signing in, browsing and
//! starting playback. UniFFI turns it into a Swift class whose slow methods
//! are `async`. Everything on screen comes back as finished text and image
//! addresses, made by the same `kuragari-core` functions as the desktop app.
//!
//! Requests run on a tokio runtime of their own. UniFFI doesn't pass on
//! Swift's task cancellation: a call that nobody waits for runs to its end,
//! so a screen has to drop an answer it no longer wants. Signing in, which
//! saves something, has [`Kuragari::cancel_sign_in`].

mod about;
mod account;
mod beside;
mod browse;
mod calendar;
mod certificates;
mod downloads;
mod error;
mod fix_match;
mod libraries;
mod list_editor;
mod discover;
mod lists;
mod look;
mod messages;
mod news;
mod next_season;
mod parts;
mod home;
mod marking;
mod people;
mod reach;
mod rewatch;
mod playback;
mod player;
mod search_sections;
mod seerr;
mod server_delete;
mod settings_search;
mod shared_log;
mod skipping;
mod songs;
mod stills;
mod together;
mod tracking;
mod transfer;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use jellyfin::{Client, DeviceInfo};
use kuragari_core::again::{Passes, noting};
use kuragari_core::away;
use kuragari_core::errors::{capitalize, library_error_text};
use kuragari_core::rewatch::Rewatches;
use kuragari_core::saved;
use store::Store;
use store::secrets::Secrets;
use tokio::runtime::Runtime;

pub use about::*;
pub use account::{Account, QuickConnectListener, SignedIn};
pub use browse::*;
pub use calendar::*;
pub use self::certificates::*;
pub use downloads::*;
pub use error::{Again, KuragariError, Result, SignInField};
use error::KuragariError as Error;
pub use fix_match::*;
pub use list_editor::*;
pub use discover::*;
pub use lists::*;
pub use shared_log::*;
pub use look::*;
pub use messages::*;
pub use news::*;
pub use next_season::SeasonOffer;
pub use parts::*;
pub use beside::*;
pub use home::*;
pub use marking::MarkDone;
pub use people::*;
pub use self::reach::{Party, ReachListener};
pub use playback::*;
pub use rewatch::RewatchChoice;
pub use player::*;
pub use self::seerr::*;
pub use settings_search::*;
pub use skipping::*;
pub use together::*;
pub use tracking::*;
pub use transfer::*;

uniffi::setup_scaffolding!();

/// Kuragari's Rust side. Make one at launch and keep it.
#[derive(uniffi::Object)]
pub struct Kuragari {
    inner: Arc<Inner>,
    /// `None` only while being dropped.
    rt: Option<Runtime>,
}

/// What requests running on the runtime share.
struct Inner {
    store: Store,
    secrets: Secrets,
    device: DeviceInfo,
    /// The device as error messages name it: "this iPhone".
    this_device: String,
    session: Mutex<Session>,
    /// The runtime's, for work that nobody waits for.
    rt: tokio::runtime::Handle,
    /// For lists that can be downloaded again.
    cache_dir: PathBuf,
    /// The library and filters a page was last asked for with, which ends a
    /// longer read for others.
    browsing: Mutex<Option<(String, LibraryFilters)>>,
    calendar: Mutex<calendar::Desk>,
    marks: Mutex<marking::Desk>,
    deletes: Mutex<server_delete::Desk>,
    /// Signals that something to delete was undone or sent.
    deletes_moved: tokio::sync::Notify,
    together: Mutex<together::Desk>,
    /// The connection to the server while watching together.
    line: kuragari_core::together::line::Line,
    rewatches: Rewatches,
    /// The server's, by id and name, as last loaded.
    libraries: Mutex<Vec<(String, String)>>,
    /// One change of what Home shows at a time.
    home_change: Mutex<()>,
    /// What Home was last made of.
    home_sent: Mutex<kuragari_core::home::OnHome>,
    /// One change after another, so what Undo goes back to is never half of
    /// the change before.
    marking_turn: tokio::sync::Mutex<()>,
    lists: Mutex<lists::Desk>,
    /// Held while AniList's or Simkl's lists load.
    lists_turn: [tokio::sync::Mutex<()>; 2],
    finds: Mutex<discover::Finds>,
    /// Held while Discover's rows of AniList or Simkl load.
    finds_turn: [tokio::sync::Mutex<()>; 2],
    seerr: Mutex<self::seerr::Desk>,
    reach: Mutex<self::reach::Desk>,
    /// Signed in to Jellyfin, or out.
    client_changed: tokio::sync::Notify,
    /// Locked while [`SeerrListener`] hears of a change.
    telling_seerr: Mutex<()>,
    seerr_link: kuragari_core::seerr_link::Link,
    next_seasons: kuragari_core::next_season::NextSeasons,
    /// Signals that Seerr has answered a request.
    answered: tokio::sync::Notify,
    desk: Mutex<tracking::Desk>,
    /// Locked while [`TrackingListener`] hears of a change.
    telling: Mutex<()>,
    /// The same for what it is offered to rate.
    telling_offer: Mutex<()>,
    taps: Mutex<()>,
    /// Shows and films whose library the server was asked for already.
    item_libraries: libraries::Libraries,
    /// Held during a look for news.
    news_turn: tokio::sync::Mutex<()>,
    /// What was opened last in the player.
    playing: Mutex<std::sync::Weak<Playback>>,
    /// `None` until [`Kuragari::start_downloads`].
    downloads: OnceLock<downloads::Desk>,
}

#[derive(Default)]
struct Session {
    /// The signed-in client, `None` while signed out.
    client: Option<Client>,
    /// The name of the server `client` talks to, for messages.
    server_name: String,
    /// The sign-in under way, `None` once it is saved, cancelled or failed.
    signing_in: Option<u64>,
    sign_ins: u64,
}

#[uniffi::export]
impl Kuragari {
    /// `data_dir`: where the database goes. `cache_dir`: for what can be
    /// downloaded again. `device_name`: what the server's
    /// device list shows. `this_device`: how messages call it ("this iPhone").
    #[uniffi::constructor]
    pub fn new(
        data_dir: String,
        cache_dir: String,
        device_name: String,
        this_device: String,
        app_version: String,
    ) -> Result<Arc<Self>> {
        let db = Path::new(&data_dir).join("kuragari.db");
        let store = saved::open(&db)
            .map_err(|e| Error::failed(format!("Kuragari's settings couldn't be opened: {e}")))?;
        let secrets = Secrets::os().map_err(|e| Error::failed(format!("The Keychain couldn't be opened: {e}")))?;
        store::rescue::copy_daily(db);
        Self::with(store, secrets, cache_dir.into(), device_name, this_device, app_version)
    }

    /// What to tell the user about damage to the saved data. It is given only
    /// once, also over several launches, so ask when it can be shown.
    pub fn damage_notice(&self) -> Option<String> {
        saved::notice(&self.inner.store)
    }
}

impl Kuragari {
    fn with(
        store: Store,
        secrets: Secrets,
        cache_dir: PathBuf,
        device_name: String,
        this_device: String,
        app_version: String,
    ) -> Result<Arc<Self>> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kuragari")
            .enable_all()
            .build()
            .map_err(|e| Error::failed(format!("Kuragari couldn't start: {e}")))?;
        kuragari_core::certificates::start(&store);
        let device = DeviceInfo {
            client: "Kuragari".into(),
            version: app_version,
            device: device_name,
            device_id: saved::device_id(&store),
        };
        let rewatches = Rewatches::new();
        rewatches.load(&store);
        let inner = Arc::new(Inner {
            rewatches,
            calendar: Mutex::new(calendar::Desk::new(&store)),
            lists: Mutex::new(lists::Desk::new(&store)),
            lists_turn: Default::default(),
            finds: Mutex::default(),
            finds_turn: Default::default(),
            seerr: Mutex::new(self::seerr::Desk::new(&store)),
            reach: Mutex::default(),
            client_changed: tokio::sync::Notify::new(),
            telling_seerr: Mutex::default(),
            browsing: Mutex::default(),
            marks: Mutex::default(),
            deletes: Mutex::default(),
            deletes_moved: tokio::sync::Notify::new(),
            together: Mutex::default(),
            line: Default::default(),
            libraries: Mutex::default(),
            home_change: Mutex::default(),
            home_sent: Mutex::default(),
            marking_turn: tokio::sync::Mutex::default(),
            seerr_link: Default::default(),
            next_seasons: Default::default(),
            answered: tokio::sync::Notify::new(),
            desk: Mutex::new(tracking::Desk::new(&store)),
            telling: Mutex::default(),
            telling_offer: Mutex::default(),
            taps: Mutex::default(),
            item_libraries: libraries::Libraries::default(),
            news_turn: tokio::sync::Mutex::default(),
            playing: Mutex::default(),
            downloads: OnceLock::new(),
            rt: rt.handle().clone(),
            cache_dir,
            store,
            secrets,
            device,
            this_device,
            session: Mutex::default(),
        });
        inner.adopt_home_switch();
        Ok(Arc::new(Self { inner, rt: Some(rt) }))
    }

    fn handle(&self) -> Result<&tokio::runtime::Handle> {
        self.rt.as_ref().map(Runtime::handle).ok_or_else(|| Error::failed("Kuragari is closing."))
    }

    /// Runs `work` on the runtime and waits for it.
    async fn run<T: Send + 'static>(&self, work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
        self.handle()?.spawn(work).await.unwrap_or_else(|e| {
            log::error!("a request ended early: {e}");
            Err(Error::failed("Something went wrong."))
        })
    }

    /// [`Self::ask`] for something a page is whole without. That there is none
    /// because something failed for now is an error, so the app keeps what it
    /// had and asks again.
    async fn ask_unless_later<T, F>(&self, ask: impl FnOnce(Client) -> F + Send + 'static) -> Result<Option<T>>
    where
        T: Send + 'static,
        F: Future<Output = jellyfin::Result<Option<T>>> + Send + 'static,
    {
        let answer = self.ask(|client| {
            let work = ask(client);
            async {
                let (value, missed) = noting(work).await;
                Ok((value?, missed))
            }
        });
        Error::unless_later(answer.await?)
    }

    /// Runs `ask` with the signed-in client. An answer that the session has
    /// expired signs out.
    async fn ask<T, F>(&self, ask: impl FnOnce(Client) -> F + Send + 'static) -> Result<T>
    where
        T: Send + 'static,
        F: Future<Output = jellyfin::Result<T>> + Send + 'static,
    {
        let inner = self.inner.clone();
        self.run(async move {
            let client = inner.client()?;
            match ask(client.clone()).await {
                Ok(answer) => Ok(answer),
                Err(e) => Err(inner.failed(&client, &e).await),
            }
        })
        .await
    }
}

impl Kuragari {
    /// [`Self::ask`] for what a page only shows. While the server is away `ask`
    /// goes by what it said before: `true`.
    async fn ask_or_remembered<T, F>(&self, ask: impl Fn(Client) -> F + Send + Sync + 'static) -> Result<(T, bool)>
    where
        T: Send + 'static,
        F: Future<Output = jellyfin::Result<T>> + Send + 'static,
    {
        let away = !self.inner.server_may_answer();
        self.ask(move |client| async move {
            let (answer, remembered) = away::or_remembered(&client, away, ask).await;
            Ok((answer?, remembered))
        })
        .await
    }

    /// [`Self::ask_unless_later`] in the same way.
    async fn shown_unless_later<T, F>(&self, ask: impl Fn(Client) -> F + Send + Sync + 'static) -> Result<Option<T>>
    where
        T: Send + 'static,
        F: Future<Output = jellyfin::Result<Option<T>>> + Send + 'static,
    {
        let asked = self.ask_or_remembered(move |client| {
            let work = ask(client);
            async {
                let (value, missed) = noting(work).await;
                Ok((value?, missed))
            }
        });
        Error::unless_later(asked.await?.0)
    }

    /// What is remembered of the server, for a page that couldn't be loaded.
    async fn remember<T, F>(&self, ask: impl FnOnce(Client) -> F + Send + 'static) -> Option<T>
    where
        T: Send + 'static,
        F: Future<Output = jellyfin::Result<T>> + Send + 'static,
    {
        let client = self.inner.client().ok()?.remembered();
        self.run(async move { Ok(ask(client).await.ok()) }).await.ok().flatten()
    }
}

impl Drop for Kuragari {
    fn drop(&mut self) {
        // Dropping a runtime waits for its threads, which panics when the
        // last reference goes on one of them.
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

impl Inner {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn client(&self) -> Result<Client> {
        self.session().client.clone().ok_or(Error::SignedOut)
    }

    /// What to tell about `e`, which a request with `client` ended in.
    async fn failed(self: &Arc<Self>, client: &Client, e: &jellyfin::Error) -> Error {
        if matches!(e, jellyfin::Error::Unauthorized) {
            self.expired(client).await;
            return Error::SignedOut;
        }
        // Signed out while this was running.
        if matches!(e, jellyfin::Error::NotSignedIn) {
            return Error::SignedOut;
        }
        Error::Failed {
            message: match self.is_offline() {
                true if e.is_away() => format!("{} is offline.", capitalize(&self.this_device)),
                _ => library_error_text(e, &self.session().server_name, &self.this_device),
            },
            offline: e.is_away(),
            again: e.again().map(Into::into),
        }
    }
}
