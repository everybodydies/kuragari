//! Simkl, AniList and MyAnimeList on the iPhone: signing in, what gets updated, where a
//! title stands and rating it. The work is [`kuragari_core::tracking`], which
//! is the desktop app's too.
//!
//! Tracking runs once per process, so only one [`Kuragari`] may start it.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jellyfin::{Client, ImageType, Item, ItemKind};
use kuragari_core::again::{Passes, noting};
use kuragari_core::elsewhere::{self, Looks};
use kuragari_core::lists::EntryId;
pub(crate) use kuragari_core::marking::change::RESTORE_WAIT;
use kuragari_core::match_fixes;
use kuragari_core::my_list::AnimeOn;
use kuragari_core::rewatch;
use kuragari_core::rating_offer::{self, Offer};
use kuragari_core::tracking::{self as core, Change, Host, News, RatingTarget, Rules, Seen, Services};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

use crate::{Again, BasedOn, Error, Inner, Kuragari, MessageAbout, MessageGroup, Party, Result};

const RULES_KEY: &str = "tracking.rules";
/// How often [`Kuragari::finish_tracking`] looks whether all is sent.
const LOOK_AGAIN: Duration = Duration::from_millis(250);
/// The offer to rate shows a small poster, sharp on every phone.
const OFFER_POSTER_W: u32 = 180;

/// Where the titles that were watched are noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TrackingService {
    Simkl,
    AniList,
    MyAnimeList,
}

impl From<TrackingService> for core::Service {
    fn from(s: TrackingService) -> Self {
        match s {
            TrackingService::Simkl => Self::Simkl,
            TrackingService::AniList => Self::AniList,
            TrackingService::MyAnimeList => Self::MyAnimeList,
        }
    }
}

impl From<core::Service> for TrackingService {
    fn from(s: core::Service) -> Self {
        match s {
            core::Service::Simkl => Self::Simkl,
            core::Service::AniList => Self::AniList,
            core::Service::MyAnimeList => Self::MyAnimeList,
        }
    }
}

/// What the services were told about `title`, "" for one without a name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToldOf {
    pub title: String,
    pub told: Vec<Told>,
}

/// `text` stands beside the logos of `services`: "Marked watched".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Told {
    pub services: Vec<TrackingService>,
    pub text: String,
}

impl From<core::Told> for Told {
    fn from(t: core::Told) -> Self {
        Told { services: t.services.iter().map(Into::into).collect(), text: t.short }
    }
}

/// Which services have the user's anime. Films and shows are only on Simkl
/// whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AnimePlaces {
    pub simkl: bool,
    pub ani_list: bool,
    pub my_anime_list: bool,
    /// A change made by hand goes to all of them. Otherwise to one alone.
    pub together: bool,
}

impl From<AnimeOn> for AnimePlaces {
    fn from(on: AnimeOn) -> Self {
        AnimePlaces { simkl: on.simkl, ani_list: on.anilist, my_anime_list: on.mal, together: on.together }
    }
}

/// How a service stands, for its part of Settings.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServiceState {
    pub connected: bool,
    /// Signing in, or checking the sign-in.
    pub busy: bool,
    /// The sign-in has ended, and what is watched waits for the next one.
    pub expired: bool,
    /// "Signed in as mika", or why it isn't.
    pub label: String,
    /// What is watched here is sent there.
    pub updates: bool,
    /// Kuragari has an app registered there. Without one, the user needs to
    /// make their own and give its client ID.
    pub has_app: bool,
    /// The user's own client ID, if one is in use.
    pub client_id: String,
    /// The ids of the libraries that it isn't told about.
    pub untracked: Vec<String>,
}

/// What to do on Simkl's page to sign in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SignInCode {
    pub code: String,
    /// The page to type it on.
    pub url: String,
    /// The same page with it filled in.
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Tracking {
    pub simkl: ServiceState,
    pub anilist: ServiceState,
    pub mal: ServiceState,
    /// Simkl waits for this code.
    pub code: Option<SignInCode>,
    /// "2 updates waiting to sync", or "".
    pub waiting: String,
    pub anime: AnimePlaces,
    /// What is marked as watched, or watched in another Jellyfin app, is sent too.
    pub elsewhere: bool,
    /// After a film or a season, a rating is asked for.
    pub ask_rating: bool,
    /// Titles are rated from 1 to 100, as AniList keeps it, and not to 10.
    pub rates_out_of_hundred: bool,
    /// What is started again gets its own dates and progress on Simkl.
    pub simkl_rewatches: bool,
}

/// The redirect URL for the user's own app on AniList.
#[uniffi::export]
pub fn anilist_redirect_url() -> String {
    core::anilist_redirect_url()
}

/// The same for the user's own app on MyAnimeList.
#[uniffi::export]
pub fn mal_redirect_url() -> String {
    core::mal_redirect_url()
}

/// The app's side of tracking. Called on any thread, one call at a time.
#[uniffi::export(with_foreign)]
pub trait TrackingListener: Send + Sync {
    fn changed(&self, tracking: Tracking);
    /// Something to say for a moment. `group`: the switch that turns it off.
    /// `about`: it takes the place of one about the same.
    /// `told`: `message` in parts, where it is about one title on the services.
    fn said(&self, message: String, error: bool, group: Option<MessageGroup>, about: Option<MessageAbout>, told: Option<ToldOf>);
    /// As `said`, with an Undo.
    fn sends_watched(&self, message: String, offer: Arc<WatchedOffer>);
    /// Show this page, to sign in on.
    fn show_page(&self, url: String);
    /// Titles may stand elsewhere on the services than a page shows.
    fn standings_changed(&self);
    /// [`Kuragari::my_list`] says something new.
    fn lists_changed(&self);
    /// Something was finished that isn't rated yet. `None` takes back what
    /// was offered.
    fn rating_offered(&self, offer: Option<RatingOffer>);
}

/// Longer than a message with a button shows, for everyone.
const WATCHED_OFFER: Duration = Duration::from_secs(21);

/// What was watched while a service's sign-in had expired is about to be sent
/// there. It is, unless this is taken back within [`WATCHED_OFFER`].
#[derive(uniffi::Object)]
pub struct WatchedOffer {
    inner: Arc<Inner>,
    offer: core::SendOffer,
}

/// How an Undo went.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Undone {
    pub message: String,
    pub error: bool,
}

#[uniffi::export]
impl WatchedOffer {
    /// Sends none of it.
    pub fn undo(&self) -> Undone {
        if core::undo_watched(&self.inner, self.offer) {
            Undone { message: self.offer.undone(), error: false }
        } else {
            Undone { message: "Too late to undo that".into(), error: true }
        }
    }
}

/// Where a title stands on a service.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Standing {
    pub service: String,
    /// "watching", "completed", "planned", "paused", "dropped" or "none".
    pub state: String,
    /// "Season 2 · Watching · 5 of 12"
    pub label: String,
    /// The user's own, or "": "85" on AniList (out of 100), "8.5" on Simkl.
    pub score: String,
    /// The title's page there, or "".
    pub url: String,
    /// What [`Kuragari::edit_entry`] opens, or "".
    pub entry: String,
    /// What it is about, when that is one season: "Season 2", or "".
    pub scope: String,
    /// Everyone's average, or "": "84" on AniList. Simkl's comes from
    /// [`Kuragari::simkl_average`].
    #[uniffi(default = "")]
    pub average: String,
    /// What an anime was made from.
    #[uniffi(default = None)]
    pub based_on: Option<BasedOn>,
}

/// Where a title the library lacks stands on the services.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryStandings {
    pub standings: Vec<Standing>,
    /// A service didn't answer, and may later.
    pub again: Option<Again>,
}

/// A service that a rating can go to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RatingPlace {
    pub service: String,
    /// "Whole show", "Season 2 · Frieren 2nd Season", or "" for a film.
    pub scope: String,
    /// 1 to 100, `None` while there is none.
    pub score: Option<u8>,
    /// `score` isn't sent yet.
    pub waiting: bool,
    /// Certain to have no score yet.
    pub unrated: bool,
}

/// A title on the services, for its page.
#[derive(uniffi::Record)]
pub struct TitleTracking {
    pub standings: Vec<Standing>,
    /// `None`: it can't be rated anywhere.
    pub rating: Option<Arc<Rating>>,
    /// A film that was watched, and a service counts another time.
    #[uniffi(default = false)]
    pub film_again: bool,
    /// A service didn't answer, and may later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

/// Asks for a rating of what was just finished.
#[derive(uniffi::Record)]
pub struct RatingOffer {
    /// The film or series.
    pub item_id: String,
    pub title: String,
    /// "You finished season 2"
    pub what: String,
    pub poster_url: Option<String>,
    pub rating: Arc<Rating>,
}

/// Rating one title.
#[derive(uniffi::Object)]
pub struct Rating {
    inner: Arc<Inner>,
    item: Item,
    targets: Mutex<Vec<RatingTarget>>,
}

#[uniffi::export]
impl Rating {
    pub fn places(&self) -> Vec<RatingPlace> {
        self.targets()
            .iter()
            .map(|t| RatingPlace { service: t.service.into(), scope: t.scope.clone(), score: t.current, waiting: t.waiting, unrated: t.unrated() })
            .collect()
    }

    /// Whether a service still lacks a score, also after those given since
    /// this was made.
    pub fn still_unrated(&self) -> bool {
        let mut targets = self.targets();
        targets.iter_mut().for_each(|t| t.refresh(&self.inner, &self.item.id));
        rating_offer::unrated(&targets)
    }

    /// Gives `score` (1 to 100, `None` clears it) to the picked places, by
    /// their positions in [`places`](Self::places). Without a connection it
    /// is sent later. Simkl keeps whole tens.
    pub fn rate(&self, picked: Vec<u32>, score: Option<u8>) -> Result<()> {
        let mut targets = self.targets();
        let mut chosen: Vec<&mut RatingTarget> =
            targets.iter_mut().enumerate().filter(|(i, _)| picked.iter().any(|p| *p as usize == *i)).map(|(_, t)| t).collect();
        let copies: Vec<RatingTarget> = chosen.iter().map(|t| (**t).clone()).collect();
        core::rate(&self.inner, &self.item, &copies, score).map_err(Error::failed)?;
        for t in &mut chosen {
            t.rated(score);
        }
        Ok(())
    }
}

impl Rating {
    fn targets(&self) -> MutexGuard<'_, Vec<RatingTarget>> {
        self.targets.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl Kuragari {
    /// Signs back in to the services and sends what waits. Call it once.
    pub fn start_tracking(&self, listener: Arc<dyn TrackingListener>) -> Result<()> {
        self.handle()?;
        {
            let mut desk = self.inner.desk();
            if desk.listener.is_some() {
                return Ok(());
            }
            desk.listener = Some(listener);
        }
        store::secrets::install(self.inner.secrets.clone());
        match_fixes::init(&self.inner.store);
        core::start(&self.inner, &self.inner.device.version);
        elsewhere::init(&self.inner);
        Ok(())
    }

    pub fn tracking(&self) -> Tracking {
        self.inner.desk().shown.clone()
    }

    /// Signs in to a service. `client_id`: the user's own, or "" for
    /// Kuragari's. How it goes comes through the listener.
    pub fn connect_tracking(&self, service: TrackingService, client_id: String) {
        let _one = self.inner.tap();
        self.inner.tracking(|t| service_mut(t, service.into()).client_id = client_id.trim().to_owned());
        match service {
            TrackingService::Simkl => core::simkl_connect(&self.inner, client_id),
            TrackingService::AniList => core::anilist_connect(&self.inner, client_id),
            TrackingService::MyAnimeList => core::mal_connect(&self.inner, client_id),
        }
    }

    pub fn cancel_tracking(&self, service: TrackingService) {
        let _one = self.inner.tap();
        core::cancel_sign_in(&self.inner, service.into());
    }

    /// Signs out. What waits to be sent there is dropped.
    pub fn disconnect_tracking(&self, service: TrackingService) {
        let _one = self.inner.tap();
        core::disconnect(&self.inner, service.into());
    }

    pub fn set_tracking_updates(&self, service: TrackingService, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| match service {
            TrackingService::Simkl => rules.simkl = on,
            TrackingService::AniList => rules.anilist = on,
            TrackingService::MyAnimeList => rules.mal = on,
        })
    }

    /// Whether `service` has the user's anime. The others stay as they show.
    pub fn set_anime_on(&self, service: TrackingService, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| {
            rules.anime = rules.anime.shown(core::connected_services());
            match service {
                TrackingService::Simkl => rules.anime.simkl = on,
                TrackingService::AniList => rules.anime.anilist = on,
                TrackingService::MyAnimeList => rules.anime.mal = on,
            }
        })
    }

    /// Whether one change made by hand is for all services with anime.
    pub fn set_anime_together(&self, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| rules.anime.together = on)
    }

    /// Whether what is watched in `library` is sent to `service`.
    pub fn set_library_tracked(&self, service: TrackingService, library: String, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| {
            let untracked = match service {
                TrackingService::Simkl => &mut rules.simkl_untracked,
                TrackingService::AniList => &mut rules.anilist_untracked,
                TrackingService::MyAnimeList => &mut rules.mal_untracked,
            };
            untracked.retain(|l| *l != library);
            if !on {
                untracked.push(library);
            }
        })
    }

    pub fn set_sends_elsewhere(&self, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| rules.elsewhere = on)
    }

    /// Needs a PRO or VIP account. With another one it goes off again, and
    /// why is said.
    pub fn set_simkl_rewatches(&self, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| rules.simkl_rewatches = on)?;
        self.inner.check_rewatches();
        Ok(())
    }

    pub fn set_asks_rating(&self, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| rules.ask_rating = on)?;
        if !on {
            self.inner.drop_offer();
        }
        Ok(())
    }

    pub fn set_rates_out_of_hundred(&self, on: bool) -> Result<()> {
        self.inner.set_rules(|rules| rules.rates_out_of_hundred = on)
    }

    /// Sends what waits now.
    pub fn sync_tracking(&self) {
        core::sync_now(&self.inner);
    }

    /// The app is in front again, or the connection is back.
    pub fn resume_tracking(&self) {
        core::window_focused(&self.inner);
        core::jellyfin_reachable(&self.inner);
        elsewhere::came_to_front();
    }

    /// A page is about to open in the browser. After a service's own, where
    /// titles stand is asked anew.
    pub fn opened_page(&self, url: String) {
        core::website_opened(&url);
    }

    /// Ends once what was just watched is on its way to the services, or
    /// after `seconds`. For when the app is about to be suspended; what isn't
    /// sent by then goes out at the next start.
    pub async fn finish_tracking(&self, seconds: u32) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                let work = async {
                    let tasks = std::mem::take(&mut inner.desk().tasks);
                    for task in tasks {
                        let _ = task.await;
                    }
                    while inner.store.next_due_at().is_ok_and(|at| at.is_some_and(|at| at <= store::unix_now())) {
                        tokio::time::sleep(LOOK_AGAIN).await;
                    }
                };
                let _ = tokio::time::timeout(Duration::from_secs(seconds.into()), work).await;
                Ok(())
            })
            .await;
    }

    /// Where a film or show stands on the services, and where it can be
    /// rated. `season`: the one picked on its page; AniList has an entry for
    /// each. `shown`: what the page has by now, which stays for a service that
    /// doesn't answer.
    pub async fn title_tracking(&self, id: String, season: Option<String>, shown: Vec<Standing>) -> Result<TitleTracking> {
        let inner = self.inner.clone();
        if !core::can_rate() {
            return Ok(TitleTracking { standings: Vec::new(), rating: None, film_again: false, again: None });
        }
        let asked = self.ask_or_remembered(move |client| {
            let (inner, id, season, shown) = (inner.clone(), id.clone(), season.clone(), shown.clone());
            async move {
                let item = client.item(&id).await?;
                let episodes = match &season {
                    Some(season) if item.kind == ItemKind::Series => client.episodes_along(&id, Some(season)).await?,
                    _ => Vec::new(),
                };
                let first = core::Season::first_of(&episodes).cloned();
                // A season may be in two parts there: the one being watched.
                // Specials can be listed among its episodes.
                let ours = |e: &&Item| first.as_ref().is_some_and(|f| e.parent_index_number == f.parent_index_number);
                let current = episodes.iter().filter(ours).find(|e| !e.played() && core::episode_span(e).is_some()).cloned().or_else(|| first.clone());
                let watched_film = item.kind == ItemKind::Movie && item.played();
                let rules = inner.rules();
                let ((stands, targets, on), missed) = noting(async {
                    tokio::join!(
                        core::status_lines(&inner, &item, current.as_ref()),
                        core::rating_targets(&inner, &item, first.as_ref(), core::Season::of(&episodes)),
                        async {
                            // Where a film watched again is counted.
                            match watched_film {
                                true => core::tracked_by(&inner, &item, &rules, rules.updating(core::connected_services())).await,
                                false => rules.updating(core::connected_services()),
                            }
                        },
                    )
                })
                .await;
                let standings = standings(stands, &shown);
                let film_again = watched_film && core::counts_again(standings.iter().map(|s| (s.service.as_str(), s.state.as_str())), on, &rules);
                let rating = (!targets.is_empty()).then(|| Arc::new(Rating { inner, item, targets: Mutex::new(targets) }));
                Ok(TitleTracking { standings, rating, film_again, again: missed.map(Into::into) })
            }
        });
        let (found, remembered) = asked.await?;
        // A list may not have told what the services know it by.
        let waits = || jellyfin::Error::NotRemembered.again().map(Into::into);
        Ok(TitleTracking { again: found.again.or_else(|| if remembered { waits() } else { None }), ..found })
    }

    /// Rating a title the library lacks: `standings` are what its page has of
    /// it. `None`: no service that is connected has it.
    pub fn entry_rating(&self, title: String, film: bool, standings: Vec<Standing>) -> Option<Arc<Rating>> {
        if !core::can_rate() {
            return None;
        }
        let known: Vec<_> = standings
            .into_iter()
            .map(|s| core::EntryScore { score: core::score_of_text(&s.service, &s.score), entry: s.entry, scope: s.scope })
            .collect();
        let (item, targets) = core::entry_targets(&self.inner, &title, film, &known)?;
        Some(Arc::new(Rating { inner: self.inner.clone(), item, targets: Mutex::new(targets) }))
    }

    /// Where a title the library lacks stands: `entries` are those of its
    /// [`crate::SeerrPage`]s. `shown` as in [`Self::title_tracking`].
    pub async fn entry_standings(&self, entries: Vec<String>, film: bool, shown: Vec<Standing>) -> Result<EntryStandings> {
        let inner = self.inner.clone();
        self.run(async move {
            let entries: Vec<_> = entries.iter().filter_map(|e| EntryId::parse(e)).collect();
            let (stands, missed) = noting(core::entry_lines(&inner, &entries, film)).await;
            Ok(EntryStandings { standings: standings(stands, &shown), again: missed.map(Into::into) })
        })
        .await
    }
}

/// What a page shows once the services were asked: `shown` stays for one that
/// was silent, and goes for one that doesn't have the title.
pub(crate) fn standings(stands: Vec<core::Stand>, shown: &[Standing]) -> Vec<Standing> {
    let one = |stand: core::Stand| {
        let kept = shown.iter().find(|s| stand.keeps(&s.service, &s.entry));
        let rated = stand.rated.map(|s| score_of(stand.service, s));
        let Some(line) = stand.line else {
            return kept.map(|kept| Standing { score: rated.unwrap_or_else(|| kept.score.clone()), ..kept.clone() });
        };
        let unscored = line.score.is_none();
        let mut new = Standing::from(line);
        // It didn't tell these.
        if let Some(kept) = kept {
            new.average.clone_from(&kept.average);
            new.based_on.clone_from(&kept.based_on);
            if unscored {
                new.score = rated.unwrap_or_else(|| kept.score.clone());
            }
        }
        Some(new)
    };
    stands.into_iter().filter_map(one).collect()
}

/// As [`Standing::score`].
fn score_of(service: &str, score: Option<u8>) -> String {
    score.filter(|s| *s > 0).map(|s| core::score_text(service, s.into())).unwrap_or_default()
}

impl From<core::StatusLine> for Standing {
    fn from(l: core::StatusLine) -> Self {
        Standing {
            entry: l.entry,
            service: l.service.into(),
            state: l.state.into(),
            label: core::scoped(&l.scope, l.state, &l.label),
            score: score_of(l.service, l.score.flatten()),
            url: l.url,
            scope: l.scope,
            average: kuragari_core::lists::bubble(l.service, l.average),
            based_on: l.based_on.map(Into::into),
        }
    }
}

/// Which services are told, as saved.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedRules {
    pub(crate) simkl: bool,
    pub(crate) anilist: bool,
    pub(crate) mal: bool,
    /// The ids of libraries that aren't tracked there.
    pub(crate) simkl_untracked: Vec<String>,
    pub(crate) anilist_untracked: Vec<String>,
    pub(crate) mal_untracked: Vec<String>,
    pub(crate) anime: AnimeOn,
    pub(crate) elsewhere: bool,
    pub(crate) ask_rating: bool,
    pub(crate) rates_out_of_hundred: bool,
    pub(crate) simkl_rewatches: bool,
}

impl Default for SavedRules {
    fn default() -> Self {
        SavedRules {
            simkl: true,
            anilist: true,
            mal: true,
            simkl_untracked: Vec::new(),
            anilist_untracked: Vec::new(),
            mal_untracked: Vec::new(),
            anime: AnimeOn::default(),
            elsewhere: true,
            ask_rating: true,
            rates_out_of_hundred: false,
            simkl_rewatches: false,
        }
    }
}

/// What tracking has said, and to whom.
pub(crate) struct Desk {
    shown: Tracking,
    rules: SavedRules,
    listener: Option<Arc<dyn TrackingListener>>,
    /// Counts the ratings asked for, so a slow one doesn't replace a later one.
    offers: u64,
    /// The title the last one was about.
    offered: Option<String>,
    /// Work that [`Kuragari::finish_tracking`] waits for.
    tasks: Vec<JoinHandle<()>>,
}

impl Desk {
    pub(crate) fn new(store: &store::Store) -> Self {
        let rules: SavedRules = store.get(RULES_KEY).unwrap_or_else(|e| {
            log::warn!("reading what gets updated: {e}");
            None
        }).unwrap_or_default();
        let state = |s: core::Service| ServiceState {
            connected: false,
            busy: false,
            expired: false,
            label: core::LABEL_NOT_CONNECTED.into(),
            updates: true,
            has_app: core::app_client_id(s).is_some(),
            client_id: core::own_client_id(store, s),
            untracked: Vec::new(),
        };
        let mut desk = Desk {
            shown: Tracking {
                simkl: state(core::Service::Simkl),
                anilist: state(core::Service::AniList),
                mal: state(core::Service::MyAnimeList),
                code: None,
                waiting: String::new(),
                anime: rules.anime.into(),
                elsewhere: true,
                ask_rating: true,
                rates_out_of_hundred: false,
                simkl_rewatches: rules.simkl_rewatches,
            },
            rules,
            listener: None,
            offers: 0,
            offered: None,
            tasks: Vec::new(),
        };
        desk.show_rules();
        desk
    }
}

impl Desk {
    fn show_rules(&mut self) {
        let Desk { shown, rules, .. } = self;
        shown.simkl.updates = rules.simkl;
        shown.anilist.updates = rules.anilist;
        shown.mal.updates = rules.mal;
        shown.simkl.untracked.clone_from(&rules.simkl_untracked);
        shown.anilist.untracked.clone_from(&rules.anilist_untracked);
        shown.mal.untracked.clone_from(&rules.mal_untracked);
        let connected = core::Services { simkl: shown.simkl.connected, anilist: shown.anilist.connected, mal: shown.mal.connected };
        shown.anime = rules.anime.shown(connected).into();
        shown.elsewhere = rules.elsewhere;
        shown.ask_rating = rules.ask_rating;
        shown.rates_out_of_hundred = rules.rates_out_of_hundred;
        shown.simkl_rewatches = rules.simkl_rewatches;
    }
}

fn service_mut(t: &mut Tracking, s: core::Service) -> &mut ServiceState {
    match s {
        core::Service::Simkl => &mut t.simkl,
        core::Service::AniList => &mut t.anilist,
        core::Service::MyAnimeList => &mut t.mal,
    }
}

impl Inner {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Held while a tap is handled, or what must not have one in between
    /// ([`Host::on_main`]).
    fn tap(&self) -> MutexGuard<'_, ()> {
        self.taps.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes what is shown and says so.
    fn tracking(&self, change: impl FnOnce(&mut Tracking)) {
        // Held until the listener has it, so two changes arrive in order.
        let _telling = self.telling.lock().unwrap_or_else(|e| e.into_inner());
        let (shown, listener) = {
            let mut desk = self.desk();
            change(&mut desk.shown);
            desk.show_rules();
            (desk.shown.clone(), desk.listener.clone())
        };
        if let Some(l) = listener {
            l.changed(shown);
        }
    }

    pub(crate) fn set_rules(self: &Arc<Self>, change: impl FnOnce(&mut SavedRules)) -> Result<()> {
        let saved = {
            let mut desk = self.desk();
            let mut rules = desk.rules.clone();
            change(&mut rules);
            self.store.set(RULES_KEY, &rules).map(|()| desk.rules = rules)
        };
        core::set_anime_on(self.desk().rules.anime);
        // Also after a failure, so the switch goes back.
        self.tracking(|_| ());
        elsewhere::switched(self);
        // Who shows on a title's page, and whether it offers Rewatch.
        self.standings_changed();
        saved.map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    pub(crate) fn saved_rules(&self) -> SavedRules {
        self.desk().rules.clone()
    }

    /// Switches "Keep rewatches on Simkl" off again if the account has none.
    /// When Simkl doesn't say, the first rewatch that is sent finds out.
    pub(crate) fn check_rewatches(self: &Arc<Self>) {
        if !self.desk().rules.simkl_rewatches {
            return;
        }
        let inner = self.clone();
        self.rt.spawn(async move {
            match core::simkl_has_rewatches().await {
                Ok(Some(true)) => {}
                Ok(Some(false)) => inner.rewatches_need_pro(),
                Ok(None) => log::info!("Simkl doesn't say which plan the account has"),
                Err(why) => log::info!("couldn't ask Simkl for the account's plan: {why}"),
            }
        });
    }

    fn rewatches_need_pro(self: &Arc<Self>) {
        if !self.desk().rules.simkl_rewatches {
            return;
        }
        if let Err(e) = self.set_rules(|rules| rules.simkl_rewatches = false) {
            log::warn!("switching rewatches on Simkl off: {e}");
        }
        self.toast("Simkl keeps rewatches only for PRO and VIP accounts", true);
    }

    /// `group`: the switch that turns the message off.
    pub(crate) fn say(&self, message: impl Into<String>, error: bool, group: Option<MessageGroup>) {
        if let Some(l) = self.listener() {
            l.said(message.into(), error, group, None, None);
        }
    }

    /// Where the user has anime, of the connected services.
    pub(crate) fn anime_on(&self) -> AnimeOn {
        let (on, connected) = (self.desk().rules.anime, core::connected_services());
        if connected.any() { on.among(connected) } else { on }
    }

    fn listener(&self) -> Option<Arc<dyn TrackingListener>> {
        self.desk().listener.clone()
    }
}

impl Host for Inner {
    fn store(&self) -> &store::Store {
        &self.store
    }

    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    fn jf(&self) -> Option<Client> {
        self.session().client.clone()
    }

    fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    fn rules(&self) -> Rules {
        let rules = &self.desk().rules;
        Rules {
            updates: Services { simkl: rules.simkl, anilist: rules.anilist, mal: rules.mal },
            simkl_untracked: rules.simkl_untracked.clone(),
            anilist_untracked: rules.anilist_untracked.clone(),
            mal_untracked: rules.mal_untracked.clone(),
            anime: rules.anime,
            simkl_rewatches: rules.simkl_rewatches,
        }
    }

    fn shows(&self, group: kuragari_core::messages::MessageGroup) -> bool {
        self.message_settings().shows(group.into())
    }

    fn toast(self: &Arc<Self>, message: impl Into<String>, error: bool) {
        self.say(message, error, None);
    }

    fn tell(self: &Arc<Self>, news: News) {
        match news {
            News::Restored => self.services_changed(),
            News::Status { service, connected, busy, label } => {
                self.tracking(|t| {
                    let s = service_mut(t, service);
                    (s.connected, s.busy, s.label) = (connected, busy, label);
                    s.expired = !connected && core::has_expired(service);
                });
                if !connected {
                    self.lists_signed_out(service, false);
                }
                // Pages show a connected service only.
                self.standings_changed();
            }
            News::Away { service, away } => self.set_away(Party::from(service), away),
            News::Pin { code, url, link, .. } => {
                self.tracking(|t| t.code = (!code.is_empty()).then_some(SignInCode { code, url, link }));
            }
            News::SimklClientForgotten => self.tracking(|t| t.simkl.client_id.clear()),
            News::Sync(text) => self.tracking(|t| t.waiting = text),
            // Below the video or on a page, it reads the same.
            News::Tracked { title, told, message, group, about, .. } => {
                if let Some(l) = self.listener() {
                    let told = ToldOf { title, told: told.into_iter().map(Into::into).collect() };
                    l.said(message, false, group.map(Into::into), about.map(Into::into), Some(told));
                }
            }
            News::Synced { message, group, about } => {
                if let Some(l) = self.listener() {
                    l.said(message, false, group.map(Into::into), about.map(Into::into), None);
                }
            }
            News::SendsWatched { message, offer } => {
                // With nobody to ask, it is sent.
                if let Some(l) = self.listener() {
                    l.sends_watched(message, Arc::new(WatchedOffer { inner: self.clone(), offer }));
                    self.rt.spawn(async move {
                        tokio::time::sleep(WATCHED_OFFER).await;
                        core::send_watched_now(offer);
                    });
                } else {
                    core::send_watched_now(offer);
                }
            }
            News::Sent => self.standings_changed(),
            News::MayHaveChanged => {
                [core::Service::AniList, core::Service::Simkl].into_iter().for_each(crate::lists::moved);
                self.standings_changed();
            }
            News::Connected(service) => {
                self.services_changed();
                self.lists_signed_in(service);
                if service == core::Service::Simkl {
                    // Perhaps another account than before.
                    self.check_rewatches();
                }
                elsewhere::look_now();
            }
            News::Disconnected(service) => {
                self.services_changed();
                self.lists_signed_out(service, true);
                elsewhere::disconnected(self);
            }
            News::SimklNote { catalog, id, note } => {
                let inner = self.clone();
                self.rt.spawn(async move { kuragari_core::lists::simkl::keep_note(&inner.store, catalog, id, note).await });
            }
            News::RatingsForgotten => self.drop_offer(),
            News::SimklV1(_) => {}
            News::SimklRewatchesNeedPro => self.rewatches_need_pro(),
        }
    }

    fn changed(change: Change<'_>) {
        use kuragari_core::followed;
        crate::lists::moved(if matches!(change, Change::SimklEntries) { core::Service::Simkl } else { core::Service::AniList });
        match change {
            Change::AniListAccount | Change::AniListEntries => followed::forget(),
            Change::AniListSaved(entry) => {
                if !followed::entry_saved(entry) {
                    return;
                }
            }
            Change::AniListRemoved(id) => followed::entry_removed(id),
            // Home's copy is dropped already, and the Calendar doesn't show Simkl's.
            Change::SimklEntries => return,
            Change::AnimeLists => crate::lists::moved(core::Service::Simkl),
        }
        crate::calendar::lists_moved();
    }

    fn on_main(&self, f: impl FnOnce() + Send + 'static) {
        let _one = self.tap();
        f();
    }

    fn open_url(self: &Arc<Self>, url: &str) {
        if let Some(l) = self.listener() {
            l.show_page(url.to_owned());
        }
    }

    // The app doesn't show how long the code lasts.
    async fn count_down(&self, _: Duration) {}

    fn keep_until_exit(&self, task: JoinHandle<()>) {
        let tasks = &mut self.desk().tasks;
        tasks.retain(|t| !t.is_finished());
        tasks.push(task);
    }

    fn finished_here(self: &Arc<Self>, item: &Item) -> Option<Seen> {
        elsewhere::finished_here(self, item);
        rewatch::finished(&**self, item)
    }

    fn would_finish(self: &Arc<Self>, items: &[Item]) -> Vec<Option<Seen>> {
        rewatch::would_finish(&**self, items)
    }

    fn kept_series(self: &Arc<Self>, id: &str) -> Option<kuragari_core::downloads::KeptSeries> {
        self.downloads.get()?.kept_series(id)
    }

    fn unsynced_watched(&self, season_id: &str, account: &(String, String)) -> Vec<Item> {
        Inner::unsynced_watched(self, season_id, account)
    }
}

impl Looks for Inner {
    fn looks_elsewhere(&self) -> bool {
        self.desk().rules.elsewhere
    }

    // A mark is taken back by unmarking, which is a change of its own.
    fn undo_offered(&self) -> bool {
        self.offers_undo()
    }

    async fn is_playing(&self) -> bool {
        self.plays()
    }

    fn finished_elsewhere(self: &Arc<Self>, item: &Item) {
        rewatch::finished(&**self, item);
    }
}

impl Inner {
    pub(crate) fn standings_changed(&self) {
        if let Some(l) = self.listener() {
            l.standings_changed();
        }
    }

    /// `item` was watched to the end: asks for a rating, if it is time for one.
    pub(crate) fn offer_rating(self: &Arc<Self>, item: &Item) {
        if !self.desk().rules.ask_rating || !core::can_rate() {
            return;
        }
        let number = self.next_offer();
        let (inner, item) = (self.clone(), item.clone());
        self.rt.spawn(async move {
            let Some(Offer { title, targets, what, .. }) = rating_offer::find(&inner, item).await else { return };
            let poster = title.image_tag(ImageType::Primary).zip(inner.jf());
            let offer = RatingOffer {
                item_id: title.id.clone(),
                title: title.name.clone(),
                what,
                poster_url: poster.map(|(tag, client)| client.image_url(&title.id, ImageType::Primary, Some(OFFER_POSTER_W), Some(tag))),
                rating: Arc::new(Rating { inner: inner.clone(), item: title, targets: Mutex::new(targets) }),
            };
            // Until it is told, so it can't come after its own withdrawal.
            let _telling = inner.telling_offer.lock();
            {
                let mut desk = inner.desk();
                if desk.offers != number {
                    return;
                }
                desk.offered = Some(offer.item_id.clone());
            }
            if let Some(l) = inner.listener() {
                l.rating_offered(Some(offer));
            }
        });
    }

    fn next_offer(&self) -> u64 {
        let mut desk = self.desk();
        desk.offers += 1;
        desk.offers
    }

    /// The match of title `id` was corrected: an offer to rate it is about
    /// the old one, and so may be one still being looked up.
    pub(crate) fn drop_offer_of(&self, id: &str) {
        self.next_offer();
        let about_it = self.desk().offered.as_deref() == Some(id);
        if about_it {
            self.drop_offer();
        }
    }

    /// Nobody is asked for a rating any more.
    pub(crate) fn drop_offer(&self) {
        let _telling = self.telling_offer.lock();
        self.next_offer();
        self.desk().offered = None;
        if let Some(l) = self.listener() {
            l.rating_offered(None);
        }
    }

    pub(crate) fn lists_changed(&self) {
        if let Some(l) = self.listener() {
            l.lists_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewatches_go_to_simkl_until_it_says_the_account_has_none() {
        let (store, secrets) = crate::tests::fresh();
        let app = crate::tests::launch(&store, &secrets);
        assert!(!app.tracking().simkl_rewatches);
        app.set_simkl_rewatches(true).expect("on");
        assert!(app.tracking().simkl_rewatches && app.inner.rules().simkl_rewatches);
        assert!(crate::tests::launch(&store, &secrets).tracking().simkl_rewatches, "saved");
        app.inner.tell(News::SimklRewatchesNeedPro);
        assert!(!app.tracking().simkl_rewatches && !app.inner.rules().simkl_rewatches);
    }

    #[test]
    fn a_line_opens_its_page_and_shows_the_score() {
        let line = core::StatusLine {
            service: "AniList",
            state: "watching",
            label: "Watching · 5 of 12".into(),
            entry: "al:101".into(),
            url: "https://anilist.co/anime/101".into(),
            scope: "Season 2".into(),
            score: Some(Some(85)),
            average: Some(84),
            based_on: None,
        };
        let shown = Standing::from(line.clone());
        assert_eq!(shown.url, "https://anilist.co/anime/101");
        assert_eq!((shown.label.as_str(), shown.score.as_str()), ("Season 2 · Watching · 5 of 12", "85"));
        assert_eq!(shown.average, "84");
        let on_simkl = Standing::from(core::StatusLine { service: "Simkl", ..line.clone() });
        assert_eq!((on_simkl.score.as_str(), on_simkl.average.as_str()), ("8.5", "8.4"));
        let off = Standing::from(core::StatusLine { entry: String::new(), url: String::new(), score: Some(None), ..line });
        assert_eq!((off.url.as_str(), off.score.as_str()), ("", ""));
    }

    #[test]
    fn a_line_stays_only_while_its_service_is_silent() {
        let line = |service, label: &str, score| core::StatusLine { service, state: "watching", label: label.into(), score, ..Default::default() };
        let page = |entry: &str| Standing { entry: entry.into(), average: "84".into(), ..line("AniList", "5 of 12", Some(Some(85))).into() };
        let labels = |stand, shown: &[Standing]| standings(vec![stand], shown).into_iter().map(|s| (s.label, s.score, s.average)).collect::<Vec<_>>();
        let silent = |line| core::Stand::silent("AniList", "al:101".into(), line);
        let known = |label: &str| vec![(label.to_owned(), "85".to_owned(), "84".to_owned())];
        assert_eq!(labels(silent(None), &[page("al:101")]), known("5 of 12"));
        assert_eq!(labels(silent(None), &[page("")]), known("5 of 12"), "its editor isn't offered");
        let rated = core::Stand { rated: Some(Some(95)), ..silent(None) };
        assert_eq!(labels(rated, &[page("al:101")])[0].1, "95", "rated since");
        assert_eq!(labels(silent(None), &[page("al:7")]), [], "another season's");
        assert_eq!(labels(core::Stand { silent: false, ..silent(None) }, &[page("al:101")]), [], "it says it doesn't have it");
        // A change that waits doesn't take away what it doesn't tell.
        assert_eq!(labels(silent(Some(line("AniList", "Dropped", None))), &[page("al:101")]), known("Dropped"));
    }
}
