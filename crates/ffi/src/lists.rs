//! My list: the user's AniList and Simkl lists in one, matched to the
//! library. What is on it and what its cards say comes from
//! [`kuragari_core::lists`]; this keeps what was loaded of each service.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use kuragari_core::again::{self, said};
use kuragari_core::anime_match;
use kuragari_core::away::says_away;
use kuragari_core::errors::log_failure;
use kuragari_core::lists::{
    self as core, BUCKETS, Bucket, EntryId, Kind, LibHit, Listed, LoadError, Look, Of, OneList, Row, Source, Sources, Target, Wanted, bubble, card_subtitle,
    one_list, scores, sort_index, sort_rows,
};
use kuragari_core::lists::editor::{anilist_of, kept_anime, session::Shown, simkl_of};
use kuragari_core::requests::{SearchRow, seerr_name};
use kuragari_core::tracking::{self, Service, restored};
use serde::{Deserialize, Serialize};

use crate::seerr::{failed, season_id};
use crate::tracking::RESTORE_WAIT;
use crate::{Again, Card, Error, Inner, Kuragari, Party, Result};

const FILTERS_KEY: &str = "my_list.filters";
/// How long loaded lists show again without asking the service. Changes the
/// app makes don't wait for it.
const FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// How long a page doesn't ask for lists that failed.
const FAILED_FOR: Duration = Duration::from_secs(60);
/// How long AniList gets to answer before what was last known shows.
pub(crate) const PATIENCE: Duration = Duration::from_millis(150);
/// How often the app hears of average scores while they come in.
const SCORES_EVERY: Duration = Duration::from_secs(2);
/// Whose lists there are. MyAnimeList's are with AniList's.
pub(crate) const SERVICES: [Service; 2] = [Service::AniList, Service::Simkl];

/// Count the changes of each service's lists, in the order of [`SERVICES`].
static CHANGES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn at(service: Service) -> usize {
    match service {
        Service::AniList | Service::MyAnimeList => 0,
        Service::Simkl => 1,
    }
}

/// The lists on `service` changed, or may have: the next visit loads them.
pub(crate) fn moved(service: Service) {
    CHANGES[at(service)].fetch_add(1, Ordering::SeqCst);
}

/// A title on My list, or one that was found on its services.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ListCard {
    /// Its entry on a list, unlike any other's.
    pub entry: String,
    /// "movie" or "series" for what the library has. "request" is one of
    /// Seerr's titles, by Seerr's id, and "anime" one the library lacks and
    /// Seerr isn't known to have. [`Kuragari::list_place`] says where those
    /// lead.
    pub card: Card,
    /// It is requested once this is in [`crate::Seerr::requested`]: the title,
    /// or its season alone where the title is one.
    #[uniffi(default = "")]
    pub asked_as: String,
    /// "AniList", "MyAnimeList" or "Simkl", whose scores these are.
    pub service: String,
    /// Its page there.
    pub url: String,
    /// Everyone's average as the service writes it: "84" on AniList (out of
    /// 100), "8.4" on Simkl. "" while there is none.
    pub average: String,
    /// The user's own.
    pub score: String,
    /// It is on no list, so [`Kuragari::add_to_planning`] can put it on one.
    pub can_plan: bool,
    /// The library couldn't be read, so it may well have this title: it isn't
    /// offered for a request.
    #[uniffi(default = false)]
    pub unchecked: bool,
}

/// One of My list's lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListTab {
    /// "watching", "planning", "completed", "paused" or "dropped".
    pub key: String,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct ListFilters {
    /// "updated", "title", "score", "average" or "progress".
    pub sort: String,
    pub descending: bool,
    /// "all", "have" (in the library) or "missing".
    pub show: String,
    /// "all", "movie", "show" or "anime".
    pub kind: String,
    /// "both", "anilist" or "simkl".
    pub from: String,
}

impl Default for ListFilters {
    fn default() -> Self {
        ListFilters { sort: "updated".into(), descending: true, show: "all".into(), kind: "all".into(), from: "both".into() }
    }
}

/// My list with one of its lists open.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MyList {
    pub lists: Vec<ListTab>,
    /// The key of the one that is open.
    pub open: String,
    pub in_library: Vec<ListCard>,
    pub missing: Vec<ListCard>,
    /// How many titles the open list has, also those that are filtered out.
    pub total: u32,
    /// "mika on AniList and Simkl · 9 of 12 in your library"
    pub summary: String,
    /// What couldn't be read or matched, or "".
    pub note: String,
    /// Whose titles that is about, if they couldn't be read.
    #[uniffi(default = [])]
    pub silent: Vec<Party>,
    /// All of `silent` can't be reached. Otherwise one answered, but with an
    /// error.
    #[uniffi(default = false)]
    pub away: bool,
    /// It can pass, so [`Kuragari::open_my_list`] is worth calling again.
    #[uniffi(default = None)]
    pub again: Option<Again>,
    pub filters: ListFilters,
    /// Titles come from both services, so there is a choice of which.
    pub both: bool,
}

/// Where a title leads that the library lacks.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ListPlace {
    /// The library has it after all, which wasn't known yet.
    pub library: Option<Card>,
    /// As Seerr has it, by Seerr's id. `None`: Seerr isn't connected or
    /// doesn't have it.
    pub seerr: Option<Card>,
    /// Its page on the service.
    pub url: String,
}

struct Loaded {
    user: String,
    rows: Vec<Row>,
    note: String,
    at: String,
    /// `None`: the service has yet to answer, and this is what was last known.
    asked: Option<Instant>,
    /// [`CHANGES`] when it was asked.
    changes: u64,
}

#[derive(Default)]
struct Shelf {
    loaded: Option<Loaded>,
    error: String,
    /// What of the last load can pass.
    missed: Option<again::Again>,
    /// Goes up with every load and sign-out. A sign-out drops the load that
    /// runs.
    generation: u64,
    loading: bool,
    /// When the last load ended, and [`CHANGES`] when it was asked.
    ended: Option<(Instant, u64)>,
}

pub(crate) struct Desk {
    /// Server and user the rows are matched to.
    jellyfin: String,
    shelves: [Shelf; 2],
    filters: ListFilters,
    /// The hearts pressed, and when: they win over a library read before.
    hearts: HashMap<String, (bool, Instant)>,
}

impl Desk {
    pub(crate) fn new(store: &store::Store) -> Self {
        fn saved<T: Default + serde::de::DeserializeOwned>(store: &store::Store, key: &str) -> T {
            let saved = store.get(key).unwrap_or_else(|e| {
                log::warn!("reading {key}: {e}");
                None
            });
            saved.unwrap_or_default()
        }
        Desk {
            jellyfin: String::new(),
            shelves: Default::default(),
            filters: saved(store, FILTERS_KEY),
            hearts: HashMap::new(),
        }
    }

    fn forget(&mut self, service: Service) {
        let shelf = &mut self.shelves[at(service)];
        *shelf = Shelf { generation: shelf.generation + 1, ..Shelf::default() };
    }

    /// What is loaded of `service`'s lists.
    pub(crate) fn rows(&self, service: Service) -> Option<&[Row]> {
        self.shelves[at(service)].loaded.as_ref().map(|l| l.rows.as_slice())
    }

    /// When those were asked for, `None` also while they are what was last
    /// known.
    pub(crate) fn asked(&self, service: Service) -> Option<Instant> {
        self.shelves[at(service)].loaded.as_ref()?.asked
    }

    /// Why the last load of them missed something, if that can pass.
    pub(crate) fn missed(&self, service: Service) -> Option<again::Again> {
        self.shelves[at(service)].missed
    }

    /// They couldn't be read, as it can't be reached. Not for MyAnimeList's
    /// with AniList's name: AniList may well be there.
    pub(crate) fn is_away(&self, service: Service) -> bool {
        says_away(service.name(), &self.shelves[at(service)].error)
    }

    /// The user's name there.
    pub(crate) fn user(&self, service: Service) -> Option<&str> {
        self.shelves[at(service)].loaded.as_ref().map(|l| l.user.as_str())
    }

    pub(crate) fn is_favourite(&self, hit: &LibHit) -> bool {
        self.hearts.get(&hit.id).filter(|(_, at)| *at > hit.read).map_or(hit.favourite, |(on, _)| *on)
    }
}

impl Shelf {
    /// The load `generation` has ended. False if there was a sign-out since.
    fn end(&mut self, generation: u64, changes: u64) -> bool {
        let current = self.generation == generation;
        if current {
            self.loading = false;
            self.ended = Some((Instant::now(), changes));
        }
        current
    }

    fn is_fresh(&self, service: Service) -> bool {
        self.error.is_empty()
            && self.missed.is_none()
            && self.loaded.as_ref().is_some_and(|l| {
                l.note.is_empty() && l.asked.is_some_and(|t| t.elapsed() < FRESH_FOR) && l.changes == CHANGES[at(service)].load(Ordering::SeqCst)
            })
    }
}

/// Seerr's id for it, as in "tv:1396".
pub(crate) fn seerr_id(target: &Target) -> Option<String> {
    match target {
        Target::Tmdb { media_type, id, .. } => Some(format!("{media_type}:{id}")),
        Target::Search => None,
    }
}

/// [`ListCard::asked_as`] of `entry`, which Seerr has as `target`.
pub(crate) fn asked_as(entry: EntryId, target: &Target) -> String {
    match (seerr_id(target), target.of()) {
        (Some(id), Some(Of::Show)) => id,
        (Some(id), Some(Of::Season(n))) => season_id(&id, n),
        _ => entry.card_id(),
    }
}

/// `seerr`: it can be asked for what the library lacks.
pub(crate) fn list_card(r: &Row, look: Look, seerr: bool, favourite: impl Fn(&LibHit) -> bool) -> ListCard {
    let service = r.entry.named_on().name();
    let subtitle = card_subtitle(r, look, r.hit.is_none());
    let (id, kind, image_url) = match (&r.hit, seerr_id(&r.target).filter(|_| seerr && !r.unchecked)) {
        (Some(hit), _) => (hit.id.clone(), hit.kind, hit.poster.clone()),
        (None, Some(id)) => (id, "request", r.cover.clone()),
        (None, None) => (r.card_id(), "anime", r.cover.clone()),
    };
    let have = r.hit.is_some();
    ListCard {
        entry: r.card_id(),
        asked_as: asked_as(r.entry, &r.target),
        card: Card {
            id,
            kind: kind.into(),
            title: r.title.clone(),
            subtitle: subtitle.clone(),
            safe_title: r.title.clone(),
            safe_subtitle: subtitle,
            image_url,
            still: false,
            backdrop_url: None,
            progress: if !have || matches!(r.bucket, Bucket::Completed | Bucket::Planning) { 0.0 } else { r.fraction() },
            started: false,
            played: have && r.bucket == Bucket::Completed,
            unplayed: 0,
            favourite: r.hit.as_ref().is_some_and(favourite),
            finale: false,
            series: String::new(),
            missing: false,
        },
        service: service.into(),
        url: r.entry.url(),
        average: bubble(service, r.average),
        score: bubble(service, r.score),
        can_plan: false,
        unchecked: r.unchecked,
    }
}

#[uniffi::export]
impl Kuragari {
    /// Loads the lists that may be out of date, or with `again` all of them
    /// and the library too. [`Self::my_list`] has the outcome, also if only
    /// one of the services answered.
    pub async fn open_my_list(&self, again: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.open_my_list(again).await }).await
    }

    /// What is loaded, with the list `open`, or the first. `None` while
    /// nothing is.
    pub fn my_list(&self, open: Option<String>) -> Option<MyList> {
        self.inner.my_list(open.as_deref())
    }

    pub fn set_list_filters(&self, filters: ListFilters) {
        log_failure("saving the filters of My list", self.inner.store.set(FILTERS_KEY, &filters));
        self.inner.lists().filters = filters;
    }

    /// Which title one on My list is on Seerr, to request it, or in the library
    /// if that has it by now. Seerr is asked for it by name if the lists don't
    /// say.
    pub async fn list_place(&self, entry: String) -> Result<ListPlace> {
        let inner = self.inner.clone();
        self.run(async move { inner.list_place(&entry).await }).await
    }
}

impl Inner {
    pub(crate) fn lists(&self) -> MutexGuard<'_, Desk> {
        self.lists.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The services My list has titles of. AniList has only anime, which can
    /// be on Simkl alone.
    pub(crate) fn listing(&self) -> Vec<Service> {
        let anilist = self.anime_on().on_anime_list() && tracking::anilist_client().is_some();
        let on = [(Service::AniList, anilist), (Service::Simkl, tracking::simkl_client().is_some())];
        on.into_iter().filter(|(_, on)| *on).map(|(service, _)| service).collect()
    }

    /// Loads the lists of `services` for a page that marks what is on them.
    /// Those that failed a moment ago wait: a page asks often. Returns whether
    /// anything is new.
    pub(crate) async fn lists_beside(self: &Arc<Self>, services: &[Service]) -> Result<bool> {
        self.lists_here().await?;
        let asked = |s: Service| self.lists().asked(s);
        let load = async |s: Service| {
            let failed = {
                let desk = self.lists();
                let shelf = &desk.shelves[at(s)];
                (!shelf.error.is_empty() || shelf.missed.is_some()) && shelf.ended.is_some_and(|(at, _)| at.elapsed() < FAILED_FOR)
            };
            if failed || !services.contains(&s) {
                return Ok(false);
            }
            let before = asked(s);
            self.load_lists(s, false).await.map(|()| asked(s) != before)
        };
        let (anilist, simkl) = tokio::join!(load(Service::AniList), load(Service::Simkl));
        Ok(anilist? | simkl?)
    }

    /// The lists are matched to one library, and forgotten with another.
    async fn lists_here(&self) -> Result<()> {
        // Right after the start, it isn't known yet who is signed in.
        restored(RESTORE_WAIT).await;
        let key = anime_match::cache_key(&self.client()?);
        {
            let mut desk = self.lists();
            if desk.jellyfin != key {
                SERVICES.into_iter().for_each(|s| desk.forget(s));
                desk.hearts.clear();
                desk.jellyfin = key;
            }
        }
        Ok(())
    }

    pub(crate) async fn open_my_list(self: Arc<Self>, again: bool) -> Result<()> {
        self.lists_here().await?;
        let services = self.listing();
        let loads = async |service| if services.contains(&service) { self.load_lists(service, again).await } else { Ok(()) };
        let (anilist, simkl) = tokio::join!(loads(Service::AniList), loads(Service::Simkl));
        anilist.and(simkl)?;
        let desk = self.lists();
        let shelves = || services.iter().map(|s| &desk.shelves[at(*s)]);
        if shelves().any(|s| s.loaded.is_some()) {
            return Ok(());
        }
        match shelves().find(|s| !s.error.is_empty()) {
            Some(s) => Err(Error::Failed { message: s.error.clone(), offline: false, again: s.missed.map(Into::into) }),
            None => Ok(()),
        }
    }

    /// Fails only if the sign-in to Jellyfin is over. What else goes wrong is
    /// kept beside what was loaded before.
    async fn load_lists(self: &Arc<Self>, service: Service, again: bool) -> Result<()> {
        let called = Instant::now();
        // One at a time: what the first one loads is fresh for the others.
        let _turn = self.lists_turn[at(service)].lock().await;
        let client = self.client()?;
        let changes = CHANGES[at(service)].load(Ordering::SeqCst);
        let generation = {
            let shelf = &mut self.lists().shelves[at(service)];
            let failed_meanwhile = shelf.ended.is_some_and(|(at, of)| at > called && of == changes);
            if !again && (shelf.is_fresh(service) || failed_meanwhile) {
                return Ok(());
            }
            shelf.generation += 1;
            shelf.loading = true;
            shelf.generation
        };
        let asked = Instant::now();
        // The words of an error tell `noting` whether it can pass.
        let ((fetched, error), missed) = again::noting(async {
            // Boxed: together they are more than a thread's stack holds.
            let mut fetching = Box::pin(async {
                let fetched = core::fetch(self, service, again, |hit| self.lists().is_favourite(hit)).await;
                let error = fetched.as_ref().err().map(|e| e.text(&self.this_device)).unwrap_or_default();
                (fetched, error)
            });
            let known = Box::pin(async {
                tokio::time::sleep(PATIENCE).await;
                self.show_last_known(service, generation, changes).await;
            });
            tokio::select! {
                biased;
                fetched = &mut fetching => fetched,
                () = known => fetching.await,
            }
        })
        .await;
        if let Err(LoadError::Jellyfin(e @ (jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn))) = &fetched {
            self.lists().shelves[at(service)].end(generation, changes);
            return Err(self.failed(&client, e).await);
        }
        // It can fail before they had a chance to show. Without the library
        // there are none.
        if matches!(fetched, Err(LoadError::Tracker(..))) {
            self.show_last_known(service, generation, changes).await;
        }
        let mut desk = self.lists();
        let shelf = &mut desk.shelves[at(service)];
        if !shelf.end(generation, changes) {
            return Ok(());
        }
        shelf.missed = missed;
        shelf.error = said(&error, missed);
        match fetched {
            Ok(mut f) => {
                if service == Service::Simkl {
                    for r in &mut f.rows {
                        r.average = scores::known(&self.store, &r.card_id());
                    }
                }
                if let Some(old) = shelf.loaded.as_ref().filter(|o| o.user == f.user) {
                    core::keep_requests(&mut f.rows, &old.rows);
                }
                let at = kuragari_core::dates::clock(kuragari_core::dates::now());
                shelf.loaded = Some(Loaded { user: f.user, rows: f.rows, note: f.note, at, asked: Some(asked), changes });
            }
            Err(e) => log::warn!("the lists on {}: {}", service.name(), e.text(&self.this_device)),
        }
        Ok(())
    }

    /// Until the load `generation` has the lists from AniList, they show as
    /// they were last known.
    async fn show_last_known(self: &Arc<Self>, service: Service, generation: u64, changes: u64) {
        if service != Service::AniList || self.lists().shelves[at(service)].loaded.is_some() {
            return;
        }
        let Some(f) = core::last_known(self, |hit| self.lists().is_favourite(hit)).await else { return };
        {
            let shelf = &mut self.lists().shelves[at(service)];
            if shelf.generation != generation {
                return;
            }
            shelf.loaded = Some(Loaded { user: f.user, rows: f.rows, note: f.note, at: core::SAVED_AT.into(), asked: None, changes });
        }
        self.lists_changed();
    }

    fn my_list(self: &Arc<Self>, open: Option<&str>) -> Option<MyList> {
        let key = anime_match::cache_key(&self.client().ok()?);
        let services = self.listing();
        let (anime, seerr) = (self.anime_on(), self.seerr_client().is_ok());
        let desk = self.lists();
        if desk.jellyfin != key {
            return None;
        }
        // The other's titles would push those of the first around. Not while
        // one that failed is asked again: that is said, and can take long.
        if services.iter().map(|s| &desk.shelves[at(*s)]).any(|s| s.loaded.is_none() && s.loading && s.error.is_empty()) {
            return None;
        }
        let both = services.len() > 1;
        let sources = self.sources(&desk, services);
        let filters = desk.filters.clone();
        let from = match filters.from.as_str() {
            "anilist" if both => Some(Service::AniList),
            "simkl" if both => Some(Service::Simkl),
            _ => None,
        };
        let list = one_list(sources, from, anime)?;
        let missed = SERVICES.into_iter().filter_map(|s| desk.shelves[at(s)].missed).reduce(again::Again::and);
        let page = MyList { again: missed.map(Into::into), ..page(list, open, filters, both, seerr, |hit| desk.is_favourite(hit)) };
        drop(desk);
        self.want_scores(page.in_library.iter().chain(&page.missing).map(|c| c.entry.as_str()));
        Some(page)
    }

    fn sources(&self, desk: &Desk, services: Vec<Service>) -> Vec<Source> {
        let source = |service| {
            let shelf = &desk.shelves[at(service)];
            let listed = shelf.loaded.as_ref().map(|l| Listed { user: l.user.clone(), rows: l.rows.clone(), note: l.note.clone(), at: l.at.clone() });
            let waiting = if shelf.error.is_empty() { 0 } else { tracking::waiting_count(&self.store, service) };
            Source { service, listed, error: shelf.error.clone(), waiting }
        };
        services.into_iter().map(source).collect()
    }

    /// Everything on the lists that are loaded, also what the filters hide.
    pub(crate) fn on_lists(&self) -> Vec<Row> {
        let (services, anime) = (self.listing(), self.anime_on());
        let sources = self.sources(&self.lists(), services);
        one_list(sources, None, anime).map(|l| l.rows).unwrap_or_default()
    }

    async fn list_place(self: Arc<Self>, entry: &str) -> Result<ListPlace> {
        let id = EntryId::parse(entry).ok_or_else(|| Error::failed("This title isn't on your list any more."))?;
        let nowhere = ListPlace { library: None, seerr: None, url: id.url() };
        let row = {
            let desk = self.lists();
            desk.rows(id.on()).and_then(|rows| rows.iter().find(|r| r.entry == id)).map(|r| (list_card(r, Look::default(), true, |hit| desk.is_favourite(hit)), Wanted::from(r), r.hit.is_some(), r.unchecked))
        };
        let (mut card, wanted) = match row {
            Some((card, _, true, _)) => return Ok(ListPlace { library: Some(card.card), ..nowhere }),
            Some((.., true)) => return Ok(nowhere),
            Some((card, wanted, ..)) => (card, wanted),
            // One that was found on its service.
            None => {
                let Some(p) = self.found(id).await else { return Ok(nowhere) };
                let card = self.found_card(&p);
                if p.hit.is_some() {
                    return Ok(ListPlace { library: Some(card.card), ..nowhere });
                }
                (card, Wanted::from(&p))
            }
        };
        let Ok(seerr) = self.seerr_client() else { return Ok(nowhere) };
        let mut target = wanted.target.clone();
        if target == Target::Search {
            match core::find_on_seerr(&Sources::of(&self, seerr).await, &wanted).await {
                Ok(Some(found)) => {
                    target = found.target();
                    // Named as Seerr has it, so a wrong match shows.
                    card.card.title = seerr_name(&found.name, card.card.title);
                    self.placed(id, &target);
                }
                Ok(None) => return Ok(nowhere),
                Err(e) => {
                    log::warn!("seerr: looking up a title of My list: {e}");
                    return Err(failed("Couldn't ask Seerr for this title", &e));
                }
            }
        }
        // The list may have known it before the title's page.
        self.found_on_seerr(id, &target);
        let Some(id) = seerr_id(&target) else { return Ok(nowhere) };
        (card.card.id, card.card.kind) = (id, "request".into());
        Ok(ListPlace { seerr: Some(card.card), ..nowhere })
    }

    /// It turned out which title and season `entry` is on Seerr.
    pub(crate) fn placed(&self, entry: EntryId, target: &Target) {
        let mut changed = false;
        for r in self.lists().shelves[at(entry.on())].loaded.iter_mut().flat_map(|l| &mut l.rows).filter(|r| r.entry == entry) {
            changed |= r.target != *target;
            r.target = target.clone();
        }
        // Before it is told: whoever hears of it reads both.
        if self.found_on_seerr(entry, target) || changed {
            self.lists_changed();
        }
    }

    /// What `entry` is on Seerr, as far as that is known.
    pub(crate) fn target_of(&self, entry: EntryId) -> Option<Target> {
        let listed = self.lists().rows(entry.on()).and_then(|rows| rows.iter().find(|r| r.entry == entry)).map(|r| r.target.clone());
        listed.or_else(|| self.found_target(entry))
    }

    /// What Seerr is asked, to find an entry of a list or of its service.
    pub(crate) async fn wanted(self: &Arc<Self>, entry: EntryId) -> Option<Wanted> {
        let listed = self.lists().rows(entry.on()).and_then(|rows| rows.iter().find(|r| r.entry == entry)).map(Wanted::from);
        match listed {
            Some(wanted) => Some(wanted),
            None => self.found(entry).await.as_ref().map(Wanted::from),
        }
    }

    /// Seerr found these titles, so what is on the lists of them can say which
    /// it is there.
    pub(crate) fn lists_heard(&self, found: &[SearchRow]) {
        let mut told = false;
        for row in self.lists().shelves.iter_mut().filter_map(|s| s.loaded.as_mut()).flat_map(|l| &mut l.rows) {
            if row.hit.is_some() || row.target != Target::Search {
                continue;
            }
            if let Some(r) = found.iter().find(|r| core::is_result(row, r.media_type, r.tmdb_id, &r.title, r.year.parse().ok())) {
                // Which season of it an anime is, its page there tells.
                let of = if r.media_type == "tv" && row.entry.is_anime() { Of::Unclear } else { Of::Show };
                row.target = Target::Tmdb { media_type: r.media_type, id: r.tmdb_id, of };
                told = true;
            }
        }
        if told {
            self.lists_changed();
        }
    }

    // ----- What Simkl's lists leave out ------------------------------------

    /// Reads the average scores that aren't known yet of these titles.
    pub(crate) fn want_scores<'a>(self: &Arc<Self>, entries: impl Iterator<Item = &'a str>) {
        if tracking::simkl_client().is_some() && scores::want(&self.store, entries) {
            self.rt.spawn(self.clone().read_scores());
        }
    }

    async fn read_scores(self: Arc<Self>) {
        let mut told = Instant::now();
        loop {
            let Some(client) = tracking::simkl_client() else {
                // Signed out: the next sign-in starts it again.
                scores::resume(&self.store, false);
                break;
            };
            let next = scores::next(&self.store);
            if next.is_empty() {
                break;
            }
            let taken = scores::take(&self.store, scores::ask(&client, next).await);
            let by_average = {
                let mut desk = self.lists();
                let found: HashMap<_, _> = taken.found.iter().map(|(id, k)| (id.as_str(), u32::from(k.score))).collect();
                for r in desk.shelves[at(Service::Simkl)].loaded.iter_mut().flat_map(|l| &mut l.rows) {
                    if let Some(score) = found.get(r.card_id().as_str()) {
                        r.average = Some(*score);
                    }
                }
                desk.filters.sort == "average"
            };
            // In that order the posters would trade places all the time.
            // Each time the app reads the whole page again.
            if taken.wait.is_some() || !by_average && told.elapsed() >= SCORES_EVERY {
                told = Instant::now();
                self.lists_changed();
            }
            if let Some(wait) = taken.wait {
                tokio::time::sleep(wait).await;
                if !scores::resume(&self.store, tracking::simkl_client().is_some()) {
                    return;
                }
            }
        }
        self.lists_changed();
    }

    // ----- For the editor --------------------------------------------------

    /// One change of an anime is for its Simkl entry too.
    pub(crate) fn is_for_both(&self) -> bool {
        let on = self.anime_on();
        on.together && on.simkl && on.on_anime_list() && tracking::anilist_client().is_some() && tracking::simkl_client().is_some()
    }

    /// The entry to edit for `id`, and for one editor of all services its
    /// place on Simkl's lists, if it is on one.
    pub(crate) fn pair(&self, id: EntryId) -> (EntryId, Option<Option<EntryId>>) {
        if !self.is_for_both() {
            return (id, None);
        }
        match (id, self.known_twin(id)) {
            (EntryId::AniList(_), simkl) => (id, Some(simkl)),
            (EntryId::Simkl(..), Some(anilist)) => (anilist, Some(Some(id))),
            (EntryId::Simkl(..), None) => (id, None),
        }
    }

    /// The same anime on the other service, by the user's lists on Simkl.
    pub(crate) fn known_twin(&self, id: EntryId) -> Option<EntryId> {
        let loaded = self.lists().shelves[at(Service::Simkl)].loaded.as_ref().map(|l| l.rows.iter().filter_map(core::simkl_anime).collect::<Vec<_>>());
        let anime = loaded.unwrap_or_else(|| kept_anime(&self.store));
        match id {
            EntryId::AniList(media_id) => simkl_of(&anime, media_id),
            EntryId::Simkl(..) => anilist_of(anime, id),
        }
    }

    /// What the lists said of an AniList entry: `None` if they aren't
    /// loaded, `Some(None)` if it is on none.
    pub(crate) fn last_on_anilist(&self, id: EntryId) -> Option<Option<Row>> {
        let desk = self.lists();
        desk.shelves[at(Service::AniList)].loaded.as_ref().map(|l| l.rows.iter().find(|r| r.entry == id).cloned())
    }

    /// The lists show a change at once, and are read again when they are next
    /// seen.
    pub(crate) fn show_changes(&self, changes: &[Shown]) {
        let mut desk = self.lists();
        for change in changes {
            let service = change.entry.on();
            let rows = desk.shelves[at(service)].loaded.as_mut().map(|l| &mut l.rows);
            if let Some(rows) = rows {
                show_change(rows, change);
            }
            moved(service);
        }
        drop(desk);
        self.finds_changed(changes);
        self.standings_changed();
        self.lists_changed();
    }

    /// An anime was changed on MyAnimeList, but not the entry that is shown.
    pub(crate) fn mal_part_changed(&self) {
        moved(Service::MyAnimeList);
        self.standings_changed();
        self.lists_changed();
    }

    // ----- What happens elsewhere ------------------------------------------

    /// The heart of a title was pressed.
    pub(crate) fn lists_favourite(&self, id: &str, on: bool) {
        self.lists().hearts.insert(id.to_owned(), (on, Instant::now()));
    }

    /// Someone signed in to `service`.
    pub(crate) fn lists_signed_in(self: &Arc<Self>, service: Service) {
        moved(service);
        if service == Service::Simkl {
            let inner = self.clone();
            self.rt.spawn(async move { core::simkl::signed_in(&inner.store).await });
        }
    }

    /// The sign-in to `service` ended. `for_good`: the user disconnected it.
    pub(crate) fn lists_signed_out(&self, service: Service, for_good: bool) {
        self.lists().forget(service);
        self.finds_signed_out(service);
        if service == Service::Simkl {
            if for_good { core::simkl::forget_account(&self.store) } else { core::simkl::signed_out() }
        }
    }
}

fn page(
    list: OneList,
    open: Option<&str>,
    filters: ListFilters,
    both: bool,
    seerr: bool,
    favourite: impl Fn(&LibHit) -> bool,
) -> MyList {
    let OneList { rows: all, summary, note, silent, away } = list;
    let bucket = |key: &str| BUCKETS.into_iter().find(|b| b.key() == key);
    let count = |b: Bucket| all.iter().filter(|r| r.bucket == b).count();
    // One to open is always there.
    let shown: Vec<Bucket> = BUCKETS.into_iter().filter(|b| *b == Bucket::Watching || count(*b) > 0).collect();
    let open = open.and_then(bucket).filter(|b| shown.contains(b)).unwrap_or(Bucket::Watching);
    let mut rows: Vec<&Row> = all.iter().filter(|r| r.bucket == open).collect();
    let total = rows.len();
    let mixed = rows.windows(2).any(|r| r[0].kind != r[1].kind);
    let only = Kind::picked(&filters.kind);
    rows.retain(|r| only.is_none_or(|k| r.kind == k));
    let (sort, reverse) = sort_index(&filters.sort, filters.descending);
    sort_rows(&mut rows, sort, reverse);
    let look = Look { sort, mixed: mixed && only.is_none() };
    let cards = |have: bool| {
        let shows = filters.show == "all" || (filters.show == "have") == have;
        rows.iter().filter(|r| shows && r.hit.is_some() == have).map(|r| list_card(r, look, seerr, &favourite)).collect::<Vec<_>>()
    };
    let summary = summary.line(rows.iter().filter(|r| r.hit.is_some()).count(), rows.len());
    MyList {
        lists: shown.iter().map(|b| ListTab { key: b.key().into(), name: b.name().into(), count: small(count(*b)) }).collect(),
        open: open.key().into(),
        in_library: cards(true),
        missing: cards(false),
        total: small(total),
        summary,
        note,
        silent: silent.into_iter().map(Party::from).collect(),
        away,
        again: None,
        filters,
        both,
    }
}

fn show_change(rows: &mut Vec<Row>, change: &Shown) {
    let Some((bucket, rewatching, progress)) = change.now else {
        rows.retain(|r| !r.entry.same(change.entry));
        return;
    };
    for r in rows.iter_mut().filter(|r| r.entry.same(change.entry)) {
        r.bucket = bucket;
        r.rewatching = rewatching;
        if r.kind != Kind::Movie {
            r.progress = progress;
        }
        if let Some(score) = change.score {
            r.score = score.map(u32::from);
        }
    }
}

fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "tests/lists.rs"]
mod tests;
