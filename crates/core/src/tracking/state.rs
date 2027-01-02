//! [`Tracker`]: the clients, sign-in state and kept answers behind the module.

use tokio::task::AbortHandle;

use super::*;
use crate::again;
use crate::my_list::AnimeOn;

const SIMKL_API_ENV: &str = "KURAGARI_SIMKL_API";
const ANILIST_API_ENV: &str = "KURAGARI_ANILIST_API";
const MAL_API_ENV: &str = "KURAGARI_MAL_API";
/// How often the anime lists are checked for a newer version. Only one that
/// changed is downloaded.
const ANIME_LISTS_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// How long after a check that failed the next one is.
const ANIME_LISTS_RETRY: Duration = Duration::from_secs(3600);
/// How late that look may be before the lists count as old: it comes with the
/// next hourly one.
const ANIME_LISTS_LATE: Duration = Duration::from_secs(2 * 3600);

#[derive(Default)]
pub(super) struct Clients {
    pub(super) simkl: Option<simkl::Client>,
    pub(super) anilist: Option<anilist::Client>,
    /// Goes by the list on MyAnimeList alone, and asks AniList for the rest
    /// without a sign-in.
    pub(super) mal: Option<anilist::Client>,
}

impl Clients {
    /// `s`: one of [`Service::ANIME`].
    pub(super) fn anime_mut(&mut self, s: Service) -> &mut Option<anilist::Client> {
        if s == Service::MyAnimeList { &mut self.mal } else { &mut self.anilist }
    }
}

/// The anime lists, as they were last read.
struct AnimeLists {
    mapper: animemap::Mapper,
    /// When they are to be checked again. By the clock, which goes on while the
    /// device sleeps.
    check_at: SystemTime,
    /// The last look for newer ones failed.
    outdated: bool,
}

pub struct Tracker {
    pub(super) simkl_base: String,
    anilist_base: String,
    pub(super) mal_hosts: mal::Hosts,
    /// Which AniList entry is which on MyAnimeList, from the anime lists.
    mal_ids: Arc<anilist::MalIds>,
    /// The app, as the services are told.
    pub(super) info: AppInfo,
    pub(super) clients: RwLock<Clients>,
    /// Bumped on every connect / disconnect / sign-out, so late results of
    /// an older flow are ignored.
    generation: [AtomicU64; 3],
    /// Running sign-in flows.
    flows: Mutex<[Option<CancelHandle>; 3]>,
    /// Services paused after a 429 until this instant.
    paused_until: Mutex<[Option<Instant>; 3]>,
    /// What was watched while a sign-in had expired, by service.
    pub(super) returning: [Mutex<Returning>; 3],
    /// Counts the offers to undo sending that.
    pub(super) offers: AtomicU64,
    last_error: Mutex<Option<String>>,
    mapper: Mutex<Option<AnimeLists>>,
    /// Held while the anime lists are read.
    reading_lists: tokio::sync::Mutex<()>,
    pub(super) wake: Notify,
    /// Has services that are away asked at once.
    pub(super) look: Notify,
    /// What follows whether each service is there.
    followers: Mutex<[Option<AbortHandle>; 3]>,
    /// The Simkl sign-in was made with AUTH V1 (see [`forget_v1_app`]).
    pub(super) simkl_v1: AtomicBool,
    /// Recent lookups for the details page (status pills, ratings), so a
    /// page and its Rate sheet don't ask the trackers twice.
    pub(super) lookups: Lookups,
    /// Where AniList's answers are kept, once the app gave it.
    shelf: OnceLock<Arc<StoreShelf>>,
}

/// How long an answer about the user's lists is taken as current. The app's
/// own changes show at once; this is for changes made elsewhere.
const LOOKUP_TTL: Duration = Duration::from_secs(120);
/// How long an AniList entry is reused (AniList has no cheap "did anything
/// change?" request like Simkl's activities).
const MEDIA_TTL: Duration = Duration::from_secs(5 * 60);
/// The same for one that lacks something: shorter than any pause before a
/// page asks again.
const PARTIAL_TTL: Duration = Duration::from_secs(3);
/// How long what the people you follow did is reused.
const FOLLOWING_TTL: Duration = Duration::from_secs(10 * 60);
/// How long a Simkl answer is reused while Simkl says nothing changed: aired
/// episode counts still move.
const UNCHANGED_TTL: Duration = Duration::from_secs(6 * 3600);

/// What the trackers said lately, shared by the details page (status pills,
/// ratings, next episode) and the Downloads clean-up.
#[derive(Default)]
pub(super) struct Lookups {
    /// Simkl's `/sync/activities`: when each kind of list last changed.
    pub(super) activities: Reuse<(), Arc<serde_json::Value>>,
    /// By title and the activity stamp it was asked under, so an answer
    /// lasts until something changes on Simkl.
    pub(super) watch: Reuse<(simkl::LookupKind, String, Option<String>), simkl::WatchState>,
    /// By list and its `rated_at`.
    pub(super) rated: Reuse<(simkl::RatedType, Option<String>), Arc<Vec<simkl::Rated>>>,
    /// An AniList entry, with where the user stands on this service.
    pub(super) media: Reuse<(Service, u64), anilist::Media>,
    /// By AniList id: the people followed there who have it on a list.
    following: Reuse<u64, Arc<anilist::FollowingPage>>,
}

impl Lookups {
    /// The client of `s` changed, maybe to another account.
    fn forget(&self, s: Service) {
        match s {
            Service::Simkl => {
                self.forget_simkl();
                self.rated.clear();
            }
            Service::AniList | Service::MyAnimeList => {
                self.forget_anilist_entries();
                self.following.clear();
                announce(Change::AniListAccount);
            }
        }
    }

    pub(super) fn forget_anilist_entries(&self) {
        self.media.clear();
        announce(Change::AniListEntries);
    }

    /// Something was sent to Simkl. The rated lists stay, as watching
    /// doesn't change them.
    pub(super) fn forget_simkl(&self) {
        self.activities.clear();
        self.watch.clear();
        announce(Change::SimklEntries);
    }
}

/// How long an answer that holds `next` is good for: `most`, or until that
/// episode airs, when another becomes the next.
pub fn until_aired(next: Option<anilist::NextAiring>, most: Duration) -> Duration {
    let left = next.map(|n| n.airing_at - store::unix_now()).filter(|s| *s > 0);
    left.and_then(|s| u64::try_from(s).ok()).map_or(most, |s| most.min(Duration::from_secs(s)))
}

/// When a tracker's website was last opened from here.
static WEBSITE_OPENED: Mutex<Option<Instant>> = Mutex::new(None);
/// How long after that coming back to the window counts as coming back from it.
const WEBSITE_VISIT: Duration = Duration::from_secs(30 * 60);

/// A link is opening in the browser. On a tracker's website the user may
/// change things (see [`window_focused`]).
pub fn website_opened(url: &str) {
    if ["https://anilist.co/", "https://myanimelist.net/", "https://simkl.com/", "https://api.simkl.com/redirect"].iter().any(|site| url.starts_with(site))
        && let Ok(mut at) = WEBSITE_OPENED.lock()
    {
        *at = Some(Instant::now());
    }
}

/// The window is in front again: after a visit to a tracker's website,
/// what is kept may be out of date, and so may the open page.
pub fn window_focused(app: &Arc<impl Host>) {
    look_again();
    check_anime_lists(app);
    let visited = WEBSITE_OPENED.lock().is_ok_and(|at| at.is_some_and(|at| at.elapsed() < WEBSITE_VISIT));
    if visited && let Some(t) = TRACKER.get() {
        t.lookups.forget(Service::Simkl);
        t.anilist_moved();
        t.lookups.following.clear();
        app.tell(News::MayHaveChanged);
    }
}

/// Whether the signed-in Simkl account keeps rewatches (`None`: Simkl doesn't
/// say), or why it couldn't be asked.
pub async fn simkl_has_rewatches() -> Result<Option<bool>, String> {
    let client = simkl_client().ok_or("Not connected to Simkl.")?;
    client.user().await.map(|u| u.has_rewatches()).map_err(|e| describe(Service::Simkl, &e))
}

/// `field` of each of `lists` in Simkl's activities, as one stamp.
pub(super) fn activity_stamp(activities: &serde_json::Value, lists: &[&str], field: &str) -> String {
    lists
        .iter()
        .map(|k| activities.get(*k).and_then(|v| v.get(field)).and_then(|v| v.as_str()).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("|")
}

/// Changes whenever AniList or MyAnimeList is signed in to or out of.
pub fn anilist_account() -> u64 {
    TRACKER.get().map_or(0, |t| Service::ANIME.into_iter().map(|s| t.generation(s)).sum())
}

/// The anime switches of the settings, see [`set_anime_on`].
static ANIME_ON: Mutex<AnimeOn> = Mutex::new(AnimeOn::TOGETHER);

/// Which services have the user's anime, by the settings: the app says so
/// when it starts and each time that is changed.
pub fn set_anime_on(on: AnimeOn) {
    let was = ANIME_ON.lock().map(|mut a| std::mem::replace(&mut *a, on));
    if was.is_ok_and(|was| was.services() != on.services())
        && let Some(t) = TRACKER.get()
    {
        t.lookups.forget_anilist_entries();
    }
}

pub(super) fn anime_on() -> AnimeOn {
    ANIME_ON.lock().map(|a| *a).unwrap_or_default()
}

/// The page of an AniList entry on MyAnimeList, or AniList's where the anime
/// lists don't say which that is.
pub fn mal_url(media_id: u64) -> String {
    mal_page(media_id).unwrap_or_else(|| anilist::website(media_id))
}

/// The same, `None` where the lists don't say.
pub fn mal_page(media_id: u64) -> Option<String> {
    anilist::mal_only(media_id).or_else(|| TRACKER.get()?.mal_ids.mal(media_id)).map(mal::website)
}

/// The service whose entry of an anime is shown first: AniList, or
/// MyAnimeList where that is the only one with the user's anime.
pub fn anime_service() -> Service {
    TRACKER.get().map_or(Service::AniList, |t| t.first_anime())
}

pub(super) static TRACKER: OnceLock<Arc<Tracker>> = OnceLock::new();

pub(super) fn env_or(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .unwrap_or_else(|| default.to_owned())
}

impl Tracker {
    pub(super) fn new(simkl_base: String, anilist_base: String, mal_hosts: mal::Hosts) -> Self {
        Tracker {
            simkl_base,
            anilist_base,
            mal_hosts,
            mal_ids: Arc::default(),
            info: AppInfo::new("kuragari", env!("CARGO_PKG_VERSION")),
            clients: RwLock::new(Clients::default()),
            generation: Default::default(),
            flows: Mutex::default(),
            paused_until: Mutex::default(),
            returning: Default::default(),
            offers: AtomicU64::new(0),
            last_error: Mutex::new(None),
            mapper: Mutex::default(),
            reading_lists: tokio::sync::Mutex::default(),
            wake: Notify::new(),
            look: Notify::new(),
            followers: Mutex::default(),
            simkl_v1: AtomicBool::new(false),
            lookups: Lookups::default(),
            shelf: OnceLock::new(),
        }
    }

    pub(super) fn from_env(version: &str) -> Self {
        Self {
            info: AppInfo::new("kuragari", version),
            ..Self::new(
                env_or(SIMKL_API_ENV, simkl::DEFAULT_BASE_URL),
                env_or(ANILIST_API_ENV, anilist::DEFAULT_BASE_URL),
                Some(env_or(MAL_API_ENV, "")).filter(|b| !b.is_empty()).map_or_else(mal::Hosts::default, |b| mal::Hosts::at(&b)),
            )
        }
    }

    pub(super) fn simkl_client(&self, client_id: &str, grant: simkl::Grant) -> simkl::Client {
        simkl::Client::with_options(client_id, grant, &self.simkl_base, self.info.clone())
    }

    pub(super) fn anilist_client(&self, token: &str) -> anilist::Client {
        self.saving(anilist::Client::with_options(token, &self.anilist_base, self.info.clone()))
    }

    /// See [`Clients::mal`].
    pub(super) fn mal_client(&self, client: mal::Client) -> anilist::Client {
        let list = anilist::MalList::new(client, self.mal_ids.clone(), self.shelf.get().map(|s| s.clone() as _));
        self.saving(anilist::Client::public(&self.anilist_base, self.info.clone()).with_mal(Arc::new(list)))
    }

    fn saving(&self, client: anilist::Client) -> anilist::Client {
        match self.shelf.get() {
            Some(shelf) => client.saving_on(shelf.clone()),
            None => client,
        }
    }

    pub(super) fn simkl(&self) -> Option<simkl::Client> {
        self.clients.read().ok()?.simkl.clone()
    }

    /// The client that changes the list of `s`, one of [`Service::ANIME`].
    pub(super) fn anime_client(&self, s: Service) -> Option<anilist::Client> {
        let c = self.clients.read().ok()?;
        match s {
            Service::AniList => c.anilist.clone(),
            Service::MyAnimeList => c.mal.clone(),
            Service::Simkl => None,
        }
    }

    /// The service whose entry of an anime is shown first, when it has one.
    pub(super) fn first_anime(&self) -> Service {
        let on = anime_on().among(Services::connected(self));
        if on.anilist || !on.mal { Service::AniList } else { Service::MyAnimeList }
    }

    /// The client that reads the anime of all their lists.
    pub(super) fn reading(&self) -> Option<anilist::Client> {
        let on = anime_on().among(Services::connected(self));
        let c = self.clients.read().ok()?;
        match (&c.anilist, &c.mal) {
            (Some(a), Some(m)) if on.anilist && on.mal => Some(a.clone().along_with(m)),
            (Some(a), _) if on.anilist || !on.mal => Some(a.clone()),
            (_, Some(m)) => Some(m.clone()),
            (a, None) => a.clone(),
        }
    }

    /// Keeps what AniList answers in `store` from now on.
    pub(super) fn save_in(&self, store: &store::Store) {
        self.shelf.get_or_init(|| Arc::new(StoreShelf::new(store.clone())));
    }

    /// Asks AniList itself next time, whatever was kept.
    pub(super) fn refresh_anilist(&self, what: anilist::Refresh) {
        for c in Service::ANIME.into_iter().filter_map(|s| self.anime_client(s)) {
            c.refresh(what);
        }
    }

    /// The user's AniList may not be as known here.
    pub(super) fn anilist_moved(&self) {
        self.refresh_anilist(anilist::Refresh::Own);
        self.lookups.forget_anilist_entries();
    }

    pub(super) fn generation(&self, s: Service) -> u64 {
        self.generation[s.index()].load(Ordering::SeqCst)
    }

    pub(super) fn bump(&self, s: Service) -> u64 {
        self.generation[s.index()].fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(super) fn connected(&self, s: Service) -> bool {
        self.clients.read().is_ok_and(|c| match s {
            Service::Simkl => c.simkl.is_some(),
            Service::AniList => c.anilist.is_some(),
            Service::MyAnimeList => c.mal.is_some(),
        })
    }

    pub(super) fn set_simkl(&self, c: Option<simkl::Client>) {
        if let Ok(mut g) = self.clients.write() {
            g.simkl = c;
        }
        self.lookups.forget(Service::Simkl);
    }

    pub(super) fn set_anilist(&self, c: Option<anilist::Client>) {
        self.set_anime(Service::AniList, c);
    }

    /// `s`: one of [`Service::ANIME`].
    pub(super) fn set_anime(&self, s: Service, c: Option<anilist::Client>) {
        let old = self.clients.write().ok().and_then(|mut g| {
            std::mem::replace(g.anime_mut(s), c)
        });
        // Signed out: nothing of that account stays.
        if let Some(old) = old {
            old.forget_saved();
        }
        self.lookups.forget(s);
    }

    /// `task` follows `s` in place of the one before.
    pub(super) fn follows(&self, s: Service, task: Option<AbortHandle>) {
        if let Ok(mut f) = self.followers.lock()
            && let Some(old) = std::mem::replace(&mut f[s.index()], task)
        {
            old.abort();
        }
    }

    pub(super) fn clear_client(&self, s: Service) {
        self.follows(s, None);
        match s {
            Service::Simkl => self.set_simkl(None),
            Service::AniList | Service::MyAnimeList => self.set_anime(s, None),
        }
    }

    /// Runs `f` on the clients if `s` is still at `generation`. The check
    /// happens under the clients lock, so a concurrent disconnect (bump, then
    /// clear) either makes this skip or clears what it installed.
    pub(super) fn set_if(&self, s: Service, generation: u64, f: impl FnOnce(&mut Clients)) -> bool {
        let Ok(mut g) = self.clients.write() else {
            return false;
        };
        if self.generation(s) != generation {
            return false;
        }
        f(&mut g);
        drop(g);
        self.lookups.forget(s);
        true
    }

    /// Signs `s` out if nothing changed since `generation` was read.
    pub(super) fn sign_out_if(&self, s: Service, generation: u64) -> bool {
        if self.generation[s.index()]
            .compare_exchange(
                generation,
                generation + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
        {
            self.clear_client(s);
            self.has_expired(s);
            true
        } else {
            false
        }
    }

    /// Starts a sign-in flow for `s`, cancelling any running one.
    pub(super) fn start_flow(&self, s: Service) -> CancelHandle {
        let cancel = CancelHandle::new();
        if let Ok(mut f) = self.flows.lock()
            && let Some(old) = f[s.index()].replace(cancel.clone())
        {
            old.cancel();
        }
        cancel
    }

    pub(super) fn cancel_flow(&self, s: Service) {
        if let Ok(mut f) = self.flows.lock()
            && let Some(old) = f[s.index()].take()
        {
            old.cancel();
        }
    }

    pub(super) fn pause(&self, s: Service, d: Duration) {
        if let Ok(mut p) = self.paused_until.lock() {
            let until = Instant::now() + d;
            let slot = &mut p[s.index()];
            if slot.is_none_or(|old| old < until) {
                *slot = Some(until);
            }
        }
    }

    /// How long nothing goes to `s`, if at all: it asked for a pause, or an
    /// offer to undo is up.
    pub(super) fn paused_for(&self, s: Service) -> Option<Duration> {
        self.asked_to_pause(s).max(self.held_for(s))
    }

    pub(super) fn paused_by_service(&self, s: Service) -> bool {
        self.asked_to_pause(s).is_some()
    }

    fn asked_to_pause(&self, s: Service) -> Option<Duration> {
        let mut p = self.paused_until.lock().ok()?;
        let slot = &mut p[s.index()];
        let until = (*slot)?;
        let now = Instant::now();
        if until <= now {
            *slot = None;
            None
        } else {
            Some(until - now)
        }
    }

    pub(super) fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok()?.clone()
    }

    /// Simkl's activities, the cheap call that says whether anything else is
    /// worth asking again.
    pub(super) async fn simkl_activities(&self, c: &simkl::Client) -> Option<Arc<serde_json::Value>> {
        self.lookups
            .activities
            .get((), |_| LOOKUP_TTL, async { c.activities().await.map(Arc::new) })
            .await
            .map_err(|e| log::info!("simkl activities: {e}"))
            .ok()
    }

    pub(super) async fn simkl_watch(
        &self,
        c: &simkl::Client,
        kind: simkl::LookupKind,
        ids: &Ids,
    ) -> Result<simkl::WatchState, Arc<trackers::Error>> {
        let lists: &[&str] = match kind {
            // Anime films are filed under anime.
            simkl::LookupKind::Movie => &["movies", "anime"],
            simkl::LookupKind::Show => &["tv_shows", "anime"],
        };
        // Without any time there is nothing to go by.
        let stamp = self
            .simkl_activities(c)
            .await
            .map(|a| activity_stamp(&a, lists, "all"))
            .filter(|s| s.split('|').any(|p| !p.is_empty()));
        let ttl = if stamp.is_some() { UNCHANGED_TTL } else { LOOKUP_TTL };
        self.lookups
            .watch
            .get((kind, format!("{ids:?}"), stamp), |_| ttl, c.watched_status(kind, ids))
            .await
    }

    /// The user's rated films, or shows and anime. Each list is fetched
    /// again only when its `rated_at` moved.
    pub(super) async fn simkl_rated(&self, c: &simkl::Client, kind: simkl::LookupKind) -> Option<Vec<simkl::Rated>> {
        use simkl::RatedType::{Anime, Movies, Shows};
        let lists: &[(simkl::RatedType, &str)] = match kind {
            simkl::LookupKind::Movie => &[(Movies, "movies")],
            simkl::LookupKind::Show => &[(Shows, "tv_shows"), (Anime, "anime")],
        };
        let activities = self.simkl_activities(c).await;
        let mut out = Vec::new();
        for &(list, key) in lists {
            let stamp = activities.as_ref().map(|a| activity_stamp(a, &[key], "rated_at"));
            let ttl = if stamp.is_some() { UNCHANGED_TTL } else { LOOKUP_TTL };
            let rated = self
                .lookups
                .rated
                .get((list, stamp), |_| ttl, async { c.ratings(list).await.map(Arc::new) })
                .await
                .inspect_err(again::note)
                .map_err(|e| log::info!("simkl ratings: {e}"))
                .ok()?;
            out.extend(rated.iter().cloned());
        }
        Some(out)
    }

    /// An AniList entry, with where the user stands on `s`, whose client `c`
    /// is.
    pub(super) async fn anilist_media(&self, s: Service, c: &anilist::Client, id: u64) -> Result<anilist::Media, Arc<trackers::Error>> {
        // Until the next episode airs: then another one is next.
        let keep = |m: &anilist::Media| until_aired(m.next_airing_episode, if m.source_missed { PARTIAL_TTL } else { MEDIA_TTL });
        self.lookups.media.get((s, id), keep, c.media(id)).await
    }

    pub(super) async fn anilist_following(&self, c: &anilist::Client, id: u64) -> Result<Arc<anilist::FollowingPage>, Arc<trackers::Error>> {
        self.lookups.following.get(id, |_| FOLLOWING_TTL, async { c.following(id).await.map(Arc::new) }).await
    }

    /// The answer of `s` to a change: what is kept about the entry is
    /// brought up to date instead of asking again.
    pub(super) fn anilist_saved(&self, s: Service, entry: &anilist::MediaListEntry) {
        self.keep_entry(s, entry.media_id, Some(entry.clone()));
        // The lists show the entry of the first one that has it, which may
        // be this one all the same.
        if s == self.first_anime() || anilist::mal_only(entry.media_id).is_some() {
            announce(Change::AniListSaved(entry));
        } else {
            announce(Change::AniListEntries);
        }
    }

    pub(super) fn keep_entry(&self, s: Service, media_id: u64, entry: Option<anilist::MediaListEntry>) {
        self.lookups.media.change(&(s, media_id), |mut m| {
            m.media_list_entry = entry;
            Some(m)
        });
    }

    pub(super) fn set_last_error(&self, e: Option<String>) {
        if let Ok(mut g) = self.last_error.lock() {
            *g = e;
        }
    }

    /// Goes by these anime lists instead of loading them.
    #[cfg(test)]
    pub(super) fn knows_lists(&self, mapper: animemap::Mapper) -> bool {
        let check_at = SystemTime::now() + ANIME_LISTS_MAX_AGE;
        self.lists().replace(AnimeLists { mapper, check_at, outdated: false }).is_none()
    }

    fn lists(&self) -> MutexGuard<'_, Option<AnimeLists>> {
        self.mapper.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The anime mapper, loaded once (a failed load is retried next time).
    /// [`Tracker::check_lists`] keeps it up to date.
    pub(super) async fn mapper(&self, cache_dir: &Path) -> anyhow::Result<animemap::Mapper> {
        let known = || self.lists().as_ref().map(|l| l.mapper.clone());
        if let Some(m) = known() {
            return Ok(m);
        }
        let _one = self.reading_lists.lock().await;
        if let Some(m) = known() {
            return Ok(m);
        }
        match animemap::Mapper::load(cache_dir, ANIME_LISTS_MAX_AGE).await {
            Ok(m) => {
                self.take_lists(m.clone());
                Ok(m)
            }
            Err(e) => {
                self.mal_ids.settle();
                log::warn!("couldn't load the anime id lists: {e}");
                again::note_unanswered();
                Err(anyhow::anyhow!("couldn't load the anime ID lists ({e})"))
            }
        }
    }

    /// The anime lists, if they are loaded already.
    pub(super) fn loaded_mapper(&self) -> Option<animemap::Mapper> {
        self.lists().as_ref().map(|l| l.mapper.clone())
    }

    fn take_lists(&self, mapper: animemap::Mapper) {
        let info = mapper.load_info();
        if let Some(info) = &info {
            log::info!("anime lists loaded: {} entries, {} AniList links", info.mapped_entries, info.anilist_links);
        }
        let failed = info.is_some_and(|i| i.fribb_error.is_some() || i.anime_lists_error.is_some());
        let check_at = SystemTime::now() + if failed { ANIME_LISTS_RETRY } else { ANIME_LISTS_MAX_AGE };
        self.mal_ids.load(mapper.mal_ids().iter().map(|(anilist, mal)| (u64::from(*anilist), u64::from(*mal))));
        *self.lists() = Some(AnimeLists { mapper, check_at, outdated: failed });
    }

    /// Whether the lists are the newest, as far as the daily look can tell.
    pub(super) fn lists_are_current(&self) -> bool {
        self.lists().as_ref().is_some_and(|l| !l.outdated && l.check_at + ANIME_LISTS_LATE > SystemTime::now())
    }

    /// Looks for a newer version of the anime lists once a day, if they are in
    /// use. What goes by them is told when there is one.
    /// Answers whether they count as the newest again and didn't before.
    pub(super) async fn check_lists(&self, cache_dir: &Path, sources: &animemap::Sources) -> bool {
        // Also after the clock was set back.
        let due = || {
            let now = SystemTime::now();
            self.lists().as_ref().is_some_and(|l| l.check_at <= now || l.check_at > now + ANIME_LISTS_MAX_AGE)
        };
        if !due() {
            return false;
        }
        // Read by another meanwhile: that one looks for them.
        let Ok(_one) = self.reading_lists.try_lock() else { return false };
        if !due() {
            return false;
        }
        let before = self.lists_are_current();
        match animemap::Mapper::load_newer(sources, cache_dir).await {
            Ok(m) => {
                let is_new = m.load_info().is_some_and(|i| [i.fribb, i.anime_lists].contains(&animemap::FetchStatus::Downloaded));
                self.take_lists(m);
                if is_new {
                    announce(Change::AnimeLists);
                }
            }
            Err(e) => {
                log::warn!("couldn't check the anime id lists: {e}");
                if let Some(l) = self.lists().as_mut() {
                    l.check_at = SystemTime::now() + ANIME_LISTS_RETRY;
                    l.outdated = true;
                }
            }
        }
        !before && self.lists_are_current()
    }

    #[cfg(test)]
    pub(super) fn lists_are_due(&self) {
        if let Some(l) = self.lists().as_mut() {
            l.check_at = SystemTime::UNIX_EPOCH;
        }
    }
}

pub(super) fn anime_lists_dir(app: &Arc<impl Host>) -> PathBuf {
    app.cache_dir().join("anime-lists")
}
