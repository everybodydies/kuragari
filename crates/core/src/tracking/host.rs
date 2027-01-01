//! What tracking needs from the app it runs in, and what it tells that app.

use tokio::task::JoinHandle;

use super::*;
use crate::downloads::KeptSeries;
use crate::messages::{About, MessageGroup};
use crate::my_list::AnimeOn;

/// The app around tracking: the desktop window or the iPhone app.
pub trait Host: Send + Sync + Sized + 'static {
    fn store(&self) -> &store::Store;
    /// The tokio runtime that requests run on.
    fn rt(&self) -> &tokio::runtime::Handle;
    /// The signed-in Jellyfin client, `None` while signed out.
    fn jf(&self) -> Option<jellyfin::Client>;
    /// Where downloaded lists may be kept, which the system can empty.
    fn cache_dir(&self) -> &Path;
    /// What Settings says about updating the services.
    fn rules(&self) -> Rules;

    /// Whether the user wants the messages of `group`.
    fn shows(&self, group: MessageGroup) -> bool;
    /// Shows a short message. From any thread.
    fn toast(self: &Arc<Self>, message: impl Into<String>, error: bool);
    /// Something changed that a screen may show. From any thread.
    fn tell(self: &Arc<Self>, news: News);
    /// The same for what is kept outside tracking. It is called at once
    /// where the change happens, on any thread, so it must not wait.
    fn changed(change: Change<'_>);
    /// Runs `f` where taps are handled, so none comes in between.
    fn on_main(&self, f: impl FnOnce() + Send + 'static);
    /// Opens a page to sign in.
    fn open_url(self: &Arc<Self>, url: &str);
    /// Tells each second how long a sign-in code still works. Dropped to stop.
    fn count_down(&self, lasts: Duration) -> impl Future<Output = ()> + Send;
    /// Work that should finish before the app quits.
    fn keep_until_exit(&self, task: JoinHandle<()>);

    /// `item` was finished in this app. Answers which rewatch it belongs to.
    fn finished_here(self: &Arc<Self>, item: &Item) -> Option<Seen>;
    /// What [`Host::finished_here`] would answer for each of `items` in turn.
    fn would_finish(self: &Arc<Self>, items: &[Item]) -> Vec<Option<Seen>>;
    /// A series as it was saved with its downloads, to match its episodes by
    /// while Jellyfin is away.
    fn kept_series(self: &Arc<Self>, id: &str) -> Option<KeptSeries>;
    /// Episodes of a season that `account` watched here and Jellyfin hasn't
    /// been told about yet.
    fn unsynced_watched(&self, season_id: &str, account: &(String, String)) -> Vec<Item>;
}

/// Something finished as part of a rewatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// When the rewatch was started (unix seconds), which names it.
    pub started: i64,
    /// Its last episode, or all of them have been seen now.
    pub last: bool,
}

/// The signed-in Jellyfin (server id, user id), if any.
pub(super) fn account(app: &Arc<impl Host>) -> Option<(String, String)> {
    let s = app.jf()?.session()?;
    Some((s.server_id, s.user_id))
}

/// What gets updated, from Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// The services with "Update ... automatically" on.
    pub updates: Services,
    /// The ids of libraries that aren't tracked on Simkl.
    pub simkl_untracked: Vec<String>,
    pub anilist_untracked: Vec<String>,
    pub mal_untracked: Vec<String>,
    /// Where anime goes, whichever way it was watched.
    pub anime: AnimeOn,
    /// Rewatches are kept apart on Simkl, which needs PRO or VIP there.
    pub simkl_rewatches: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { updates: Services::ALL, simkl_untracked: Vec::new(), anilist_untracked: Vec::new(), mal_untracked: Vec::new(), anime: AnimeOn::default(), simkl_rewatches: false }
    }
}

impl Rules {
    /// The services to update, with these connected. AniList and MyAnimeList
    /// have only anime, so without anime they have nothing to do.
    pub fn updating(&self, connected: Services) -> Services {
        self.updates.and(Services { simkl: true, ..self.anime.shown(connected).services() })
    }

    fn untracked(&self, s: Service) -> &[String] {
        match s {
            Service::Simkl => &self.simkl_untracked,
            Service::AniList => &self.anilist_untracked,
            Service::MyAnimeList => &self.mal_untracked,
        }
    }

    /// The services a library is tracked on.
    pub fn library_tracked(&self, id: &str) -> Services {
        Services::of(|s| !self.untracked(s).iter().any(|l| l == id))
    }

    /// The services an item with these ancestors is tracked on.
    pub fn tracked_among(&self, ancestors: &[Item]) -> Services {
        ancestors.iter().fold(Services::ALL, |on, a| on.and(self.library_tracked(&a.id)))
    }

    /// Whether one of these services has a library switched off, so an
    /// item's library matters.
    pub fn leaves_out_libraries(&self, on: Services) -> bool {
        on.iter().any(|s| !self.untracked(s).is_empty())
    }
}

/// What a screen may show, for [`Host::tell`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// A service's card in Settings.
    Status { service: Service, connected: bool, busy: bool, label: String },
    /// A connected service can't be reached any more, or answers again.
    Away { service: Service, away: bool },
    /// The code to type on Simkl's page `url`, or "" when there is none.
    /// `link` is the same page with it filled in. It works for `seconds`.
    Pin { code: String, url: String, link: String, seconds: i32 },
    /// Whether the Simkl sign-in is of the kind that Simkl is ending.
    SimklV1(bool),
    /// The saved Simkl client ID can't sign in again, so it is gone.
    SimklClientForgotten,
    /// What waits to be sent, "" for nothing.
    Sync(String),
    /// The saved sign-ins are in use now.
    Restored,
    Connected(Service),
    Disconnected(Service),
    /// Known ratings, and offers to rate, were about another account.
    RatingsForgotten,
    /// Updates arrived: pages that show where a title stands are behind.
    Sent,
    /// An update of just `item_id` arrived. `message` is `note` with its name, `title`.
    /// `told` is `note` in parts, one for each service, to show with their logos.
    Tracked { item_id: String, title: String, told: Vec<Told>, note: String, message: String, group: Option<MessageGroup>, about: Option<About> },
    /// Updates of several titles arrived, or are on their way.
    Synced { message: String, group: Option<MessageGroup>, about: Option<About> },
    /// A service was signed in to again, and what was watched while its
    /// sign-in had expired is about to go there. `message` shows with Undo,
    /// which is [`undo_watched`]. Nothing is sent before [`send_watched_now`]
    /// says that the offer ended.
    SendsWatched { message: String, offer: SendOffer },
    /// A note on Simkl changed, which the lists don't tell by themselves.
    SimklNote { catalog: simkl::Catalog, id: u64, note: String },
    /// Simkl keeps no rewatches for this account, so that is to be off.
    SimklRewatchesNeedPro,
    /// The user was on a service's website, where anything may have changed.
    MayHaveChanged,
}

/// What changed for things kept outside tracking, for [`Host::changed`].
#[derive(Debug, Clone, Copy)]
pub enum Change<'a> {
    /// The anime list shown is another account's: AniList or MyAnimeList is
    /// signed in to or out of.
    AniListAccount,
    /// Any entry of the anime list may be another now.
    AniListEntries,
    AniListSaved(&'a anilist::MediaListEntry),
    /// This entry was taken off the list.
    AniListRemoved(u64),
    /// Any Simkl entry may be another now.
    SimklEntries,
    /// There are newer anime lists: any title may be another one's season now.
    AnimeLists,
}

static LISTENER: OnceLock<fn(Change<'_>)> = OnceLock::new();

/// Passes changes on to [`Host::changed`] from now on. The `Tracker` can't
/// hold its host, which is of the app's own type.
pub(super) fn listen<H: Host>(_: &Arc<H>) {
    let _ = LISTENER.set(H::changed);
}

pub(super) fn announce(change: Change<'_>) {
    match change {
        Change::SimklEntries => crate::followed::forget_simkl(),
        Change::AniListAccount => crate::airing::forget_anilist(),
        _ => {}
    }
    if let Some(tell) = LISTENER.get() {
        tell(change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_service_has_its_own_libraries() {
        const SIMKL: Services = Services { simkl: true, ..Services::NONE };
        const ANIME: Services = Services { simkl: false, ..Services::ALL };
        let p = Rules {
            simkl_untracked: vec!["anime".into()],
            anilist_untracked: vec!["films".into(), "home".into()],
            mal_untracked: vec!["old anime".into()],
            ..Rules::default()
        };
        // The library is one of several ancestors.
        let in_library = |id: &str| {
            let above = ["season", "series", id, "root"].map(|id| Item { id: id.into(), ..Default::default() });
            p.tracked_among(&above)
        };
        assert_eq!(in_library("anime"), ANIME);
        assert_eq!(in_library("films"), Services { anilist: false, ..Services::ALL });
        assert_eq!(in_library("old anime"), Services { mal: false, ..Services::ALL });
        assert_eq!(in_library("shows"), Services::ALL);
        let p = Rules { anilist_untracked: vec!["films".into()], ..Rules::default() };
        assert!(p.leaves_out_libraries(Services::ALL));
        assert!(!p.leaves_out_libraries(SIMKL));
    }
}
