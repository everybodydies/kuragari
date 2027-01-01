//! Titles from AniList's and Simkl's catalogues: Discover's rows, what "See
//! all" opens ([`catalogue`]) and the search over both ([`search`]). What
//! there is and what a card says comes from [`kuragari_core::lists`].
//!
//! What is known of each title is kept once ([`Finds`]), so a title reads the
//! same wherever it shows, also after it was put on a list or matched to the
//! library.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, MutexGuard, OnceLock};
use std::time::Instant;

use kuragari_core::again::{self, noting, said};
use kuragari_core::anime_match;
use kuragari_core::arrange::Arrangement;
use kuragari_core::away::says_away;
use kuragari_core::discover_rows;
use kuragari_core::lists::discover::{self as rows, Asked, Fetched, links_of, ttl};
use kuragari_core::lists::editor::session::Shown;
use kuragari_core::lists::picks::{Held, JustSaved, ListsView, Matcher, Pick, Plan, subtitle, view_of};
use kuragari_core::lists::planning::{self, Added, Other, Planned, Twin, plan_toast};
use kuragari_core::lists::{Bucket, EntryId, LoadError, Target, bubble, scores};
use kuragari_core::tracking::{self, Host, Service};

use crate::lists::{PATIENCE, SERVICES, asked_as, at, moved, seerr_id};
use crate::{Again, Card, Error, Inner, Kuragari, ListCard, MessageGroup, Party, Result};

mod catalogue;
mod page;
mod search;

pub use catalogue::*;
pub use page::*;
pub use search::*;

const ROWS_KEY: &str = "discover.rows";

/// A row of titles to find something new in.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DiscoverRow {
    pub key: String,
    /// "This season · Fall 2026"
    pub title: String,
    /// What "See all" opens, `None` for nothing.
    pub more: Option<CatalogueLink>,
    pub cards: Vec<ListCard>,
}

/// Something to open in a catalogue. See [`Kuragari::catalogue_filters`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogueLink {
    /// "Fall 2026"
    pub title: String,
    /// "AniList", "MyAnimeList" or "Simkl"
    pub service: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Discover {
    /// The seasons around this one, and lists people look for.
    pub links: Vec<CatalogueLink>,
    pub rows: Vec<DiscoverRow>,
    /// What didn't load, or "".
    pub note: String,
    /// Whose rows that is about.
    #[uniffi(default = [])]
    pub silent: Vec<Party>,
    /// All of `silent` can't be reached. Otherwise one answered, but with an
    /// error.
    #[uniffi(default = false)]
    pub away: bool,
    /// It can pass, so [`Kuragari::open_discover`] is worth calling again.
    #[uniffi(default = None)]
    pub again: Option<Again>,
    /// Why there are no recommendations, or "".
    pub for_you: String,
    /// Why there is no row at all, or "".
    pub none: String,
}

/// A row that Discover can show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoverChoice {
    pub key: String,
    pub title: String,
    pub service: String,
    pub shown: bool,
}

/// What Discover shows, in its order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoverSettings {
    pub rows: Vec<DiscoverChoice>,
    /// Something differs from the usual.
    pub custom: bool,
}

struct Loaded {
    /// `None`: AniList has yet to answer, and this is what was last known.
    at: Option<Instant>,
    fetched: Fetched,
}

/// One service's rows.
#[derive(Default)]
struct Shelf {
    loaded: Option<Loaded>,
    /// Whose lists the rows were picked for.
    user: String,
    error: String,
    /// What of the last load can pass.
    missed: Option<again::Again>,
    /// Goes up with every sign-out, which drops the load that runs.
    generation: u64,
}

/// What a service's loaded lists say, and when they were asked for.
struct Lists {
    view: ListsView,
    /// `None`: they are what was last known.
    asked: Option<Instant>,
}

/// By [`at`], `None` while they aren't loaded.
type Views = [Option<Lists>; 2];

/// A title as it was last read, without a line of its own.
struct Known {
    pick: Pick,
    read: Instant,
}

/// What a card's line says in one place alone.
struct Line {
    lead: Option<String>,
    airing: Option<String>,
}

/// What is known of the titles that were found.
#[derive(Default)]
pub(crate) struct Finds {
    /// Server and user the titles are matched to.
    jellyfin: String,
    shelves: [Shelf; 2],
    known: HashMap<EntryId, Known>,
    /// The lines of a catalogue's titles, which come back by their ids.
    lines: HashMap<EntryId, Line>,
    /// For titles that say later which they are.
    matcher: Option<Arc<Matcher>>,
    saved: JustSaved,
    /// Being put on a list.
    planning: HashSet<EntryId>,
    /// The pages of titles that were opened, the last one at the end.
    pages: Vec<page::Opened>,
}

impl Finds {
    fn learn(&mut self, picks: &[Pick], matcher: &Arc<Matcher>) {
        self.knows(matcher);
        for p in picks {
            let mut pick = Pick { lead: None, ..p.clone() };
            // It was read while the library couldn't be.
            if let Some(best) = self.matcher.as_ref().filter(|m| matcher.unchecked && !m.unchecked) {
                best.again(&mut pick);
            }
            self.saved.apply(&mut pick);
            // Seerr said which one it is, and it was read without that.
            if let Some(old) = self.known.get(&p.entry) {
                pick.target.or_known(&old.pick.target);
            }
            self.known.insert(p.entry, Known { pick, read: Instant::now() });
        }
    }

    /// Goes up when what is known of `service`'s titles is dropped. An answer
    /// asked for before that belongs to nobody any more.
    fn generation(&self, service: Service) -> u64 {
        self.shelves[at(service)].generation
    }

    fn generations(&self) -> [u64; 2] {
        SERVICES.map(|s| self.generation(s))
    }

    /// `p` with what was learned of it since. Its line and place stay.
    fn follow(&mut self, store: &store::Store, lists: &Views, p: &mut Pick) {
        let Some(Known { pick: known, read }) = self.known.get_mut(&p.entry) else { return };
        if matches!(known.entry, EntryId::Simkl(..)) && (known.unchecked || known.average.is_none()) {
            if let Some(page) = scores::page(store, &known.entry.card_id()) {
                known.average = Some(u32::from(page.score)).filter(|s| *s > 0).or(known.average);
                if let Some(matcher) = self.matcher.as_ref().filter(|_| known.unchecked) {
                    matcher.learn(known, page.ids);
                }
            }
        }
        if let Some(Lists { view: (listed, on_seerr, scores), asked }) = &lists[at(known.entry.on())] {
            if let Some((_, target)) = on_seerr.get(&known.entry) {
                known.target.or_known(target);
            }
            if let Some(bucket) = listed.get(&known.entry) {
                (known.listed, known.own, known.plan) = (Some(*bucket), scores.get(&known.entry).copied(), None);
            } else if known.listed.is_some() && asked.is_some_and(|at| at > *read) {
                // It was taken off since, unless it was just put on here.
                (known.listed, known.own, known.plan) = (None, None, Some(Plan::Offer));
                self.saved.apply(known);
            }
        }
        *p = Pick { lead: p.lead.take(), airing: p.airing.take(), ..known.clone() };
    }

    /// `matcher` is kept if it says more than the one before, which was read
    /// at another time or without a part of it. Then all titles are looked up
    /// with it, and this returns true.
    fn knows(&mut self, matcher: &Arc<Matcher>) -> bool {
        // All from one reading of the library have its time.
        let read = |m: &Matcher| m.library.hits.first().map(|h| h.read);
        let says = |m: &Matcher| (!m.unchecked, m.is_whole(), read(m));
        if self.matcher.as_deref().is_some_and(|old| says(matcher) <= says(old)) {
            return false;
        }
        self.known.values_mut().for_each(|k| matcher.again(&mut k.pick));
        self.matcher = Some(matcher.clone());
        true
    }

    /// The title is on `bucket`'s list now, or on none.
    fn changed(&mut self, entry: EntryId, bucket: Option<Bucket>, score: Option<Option<u8>>) {
        let own = if bucket.is_none() { Some(None) } else { score.map(|s| s.map(u32::from)) };
        self.saved.keep(entry, Some(bucket), own);
        for Known { pick: p, read } in self.known.values_mut().filter(|k| k.pick.entry.same(entry)) {
            // Lists asked for before this don't know of it.
            *read = Instant::now();
            p.listed = bucket;
            p.plan = bucket.is_none().then_some(Plan::Offer);
            if let Some(own) = own {
                p.own = own;
            }
        }
    }

    fn forget(&mut self, service: Service) {
        let shelf = &mut self.shelves[at(service)];
        *shelf = Shelf { generation: shelf.generation + 1, ..Shelf::default() };
        self.known.retain(|entry, _| entry.on() != service);
        self.lines.retain(|entry, _| entry.on() != service);
        self.saved.forget(service);
        self.pages.retain(|p| !p.is_of(service));
    }
}

/// The app keeps what is requested itself.
fn no_requests() -> Held {
    Arc::new(|_| false)
}

#[uniffi::export]
impl Kuragari {
    /// Loads the rows that may be out of date, or with `again` all of them.
    /// [`Self::discover`] has the outcome, also if only one of the services
    /// answered.
    pub async fn open_discover(&self, again: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.open_discover(again).await }).await
    }

    /// What is loaded, `None` while nothing is.
    pub fn discover(&self) -> Option<Discover> {
        self.inner.discover()
    }

    /// Puts a title that is on no list on the one of titles to watch. How it
    /// went comes through the [`crate::TrackingListener`].
    pub async fn add_to_planning(&self, entry: String) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.plan(&entry).await }).await
    }

    /// Titles of a [`CataloguePage`], as they are now.
    pub fn found_titles(&self, entries: Vec<String>) -> Vec<ListCard> {
        self.inner.found_titles(&entries)
    }

    /// Looks up titles that were found while the library or the anime ID
    /// lists couldn't be read. How long to wait before the next try, or
    /// `None` when all of them were.
    pub async fn match_found(&self) -> Option<Again> {
        let inner = self.inner.clone();
        self.run(async move { Ok(inner.match_found().await) }).await.ok().flatten().map(Into::into)
    }

    pub fn discover_settings(&self) -> DiscoverSettings {
        self.inner.discover_settings()
    }

    pub fn set_discover_row(&self, key: String, shown: bool) -> Result<()> {
        self.inner.arrange_discover(|a, _| a.set_shown(&key, shown))
    }

    /// Moves a row to where the row `target` is.
    pub fn move_discover_row(&self, key: String, target: String) -> Result<()> {
        self.inner.arrange_discover(|a, services| *a = discover_rows::with_moved(a, services, &key, &target))
    }

    /// Every row, in the usual order.
    pub fn reset_discover_rows(&self) -> Result<()> {
        self.inner.arrange_discover(|a, _| *a = Arrangement::default())
    }
}

impl Inner {
    fn finds(&self) -> MutexGuard<'_, Finds> {
        self.finds.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What was found belongs to the library it is matched to.
    fn finds_here(&self) -> Result<MutexGuard<'_, Finds>> {
        let key = anime_match::cache_key(&self.client()?);
        let mut finds = self.finds();
        if finds.jellyfin != key {
            SERVICES.into_iter().for_each(|s| finds.forget(s));
            finds.jellyfin = key;
        }
        Ok(finds)
    }

    /// What titles are matched against now. `view`: see [`view_of`].
    async fn matcher(self: &Arc<Self>, view: ListsView) -> std::result::Result<Matcher, LoadError> {
        Matcher::load(self, view, no_requests(), |hit| self.lists().is_favourite(hit)).await
    }

    /// The same where titles are worth showing without the library, and what
    /// was missed for it.
    async fn matcher_or_bare(self: &Arc<Self>, view: ListsView) -> (Matcher, Option<again::Again>) {
        let ((matcher, _), missed) = noting(Matcher::load_or_bare(self, view, no_requests(), |hit| self.lists().is_favourite(hit), &self.this_device)).await;
        (matcher, missed)
    }

    /// What the loaded lists say of the titles on them.
    fn views(&self) -> Views {
        let desk = self.lists();
        SERVICES.map(|s| Some(Lists { view: view_of(desk.rows(s)?), asked: desk.asked(s) }))
    }

    /// Matches the titles again if the library was read anew since.
    async fn match_again(self: &Arc<Self>) {
        if self.finds().matcher.is_none() {
            return;
        }
        match self.matcher(ListsView::default()).await {
            Ok(m) => {
                if self.finds().knows(&Arc::new(m)) {
                    self.lists_changed();
                }
            }
            Err(e) => log::warn!("couldn't read the library for titles that were found: {}", e.text(&self.this_device)),
        }
    }

    pub(crate) async fn match_found(self: &Arc<Self>) -> Option<again::Again> {
        noting(self.match_again()).await.1
    }

    async fn open_discover(self: Arc<Self>, again: bool) -> Result<()> {
        // They say what to recommend, and what is listed already. What fails
        // of them is said below.
        let lists = self.clone().open_my_list(false).await;
        drop(self.finds_here()?);
        let services = self.listing();
        if again {
            rows::refresh();
        }
        let load = async |service| if services.contains(&service) { self.load_rows(service, again).await } else { Ok(()) };
        let (anilist, simkl) = tokio::join!(Box::pin(load(Service::AniList)), Box::pin(load(Service::Simkl)));
        anilist.and(simkl)?;
        self.match_again().await;
        let finds = self.finds();
        let shelves = || services.iter().map(|s| &finds.shelves[at(*s)]);
        if services.is_empty() || shelves().any(|s| s.loaded.is_some()) {
            return Ok(());
        }
        let error = shelves().find(|s| !s.error.is_empty()).map(|s| Error::Failed { message: s.error.clone(), offline: false, again: s.missed.map(Into::into) });
        lists.and(Err(error.unwrap_or_else(|| Error::failed("Discover didn't load. Try again in a moment."))))
    }

    async fn load_rows(self: &Arc<Self>, service: Service, again: bool) -> Result<()> {
        let called = Instant::now();
        // One at a time: what the first one loads is fresh for the others.
        let _turn = self.finds_turn[at(service)].lock().await;
        let (user, sources, view) = {
            let desk = self.lists();
            // Its lists didn't load: that is said on My list.
            let Some((user, listed)) = desk.user(service).zip(desk.rows(service)) else { return Ok(()) };
            (user.to_owned(), rows::sources(listed, service), view_of(listed))
        };
        let (generation, wanted) = {
            let shelf = &self.finds().shelves[at(service)];
            let last = shelf.loaded.as_ref().filter(|_| shelf.user == user);
            let at = last.and_then(|l| l.at);
            let mut wanted = Asked::default();
            if shelf.error.is_empty() && at.is_some_and(|at| at > called || !again && at.elapsed() < ttl(service)) {
                let whole = shelf.missed.is_none() && last.is_some_and(|l| l.fetched.missing.is_empty());
                if whole || at > Some(called) {
                    return Ok(());
                }
                wanted = Asked::missed_by(last.map(|l| &l.fetched));
            }
            (shelf.generation, wanted)
        };
        // Kept for the titles that say later which they are.
        let kept = OnceLock::new();
        let matcher = async |view| {
            let matcher = Arc::new(self.matcher(view).await.map_err(|e| e.text(&self.this_device))?);
            let _ = kept.set(matcher.clone());
            Ok(matcher)
        };
        let (fetched, missed) = noting(async {
            // Boxed: together they are more than a thread's stack holds.
            let mut fetching = Box::pin(rows::fetch(self, service, sources.clone(), matcher(view.clone()), &wanted, &self.this_device));
            let known = Box::pin(async {
                tokio::time::sleep(PATIENCE).await;
                if service == Service::AniList && self.finds().shelves[at(service)].loaded.is_none() {
                    let f = rows::last_known(sources.clone(), matcher(view.clone()), &self.this_device).await.ok()?;
                    self.show_known_rows(f, &user, generation, kept.get()?);
                }
                Some(())
            });
            tokio::select! {
                biased;
                fetched = &mut fetching => fetched,
                _ = known => fetching.await,
            }
        })
        .await;
        let mut finds = self.finds();
        if finds.shelves[at(service)].generation != generation {
            return Ok(());
        }
        match fetched {
            Ok(f) => {
                if let Some(m) = kept.get() {
                    f.rows.iter().for_each(|r| finds.learn(&r.picks, m));
                }
                let shelf = &mut finds.shelves[at(service)];
                let old = shelf.loaded.take().filter(|_| shelf.user == user);
                let at = match &old {
                    // The other rows are as old as they were.
                    Some(old) if !wanted.is_all() => old.at,
                    _ => Some(Instant::now()),
                };
                let fetched = f.arrived(service, &wanted, old.map(|o| o.fetched), missed);
                (shelf.loaded, shelf.user, shelf.error) = (Some(Loaded { at, fetched }), user, String::new());
            }
            Err(e) => finds.shelves[at(service)].error = said(&e, missed),
        }
        finds.shelves[at(service)].missed = missed;
        Ok(())
    }

    /// AniList's rows as they were last known, while it is asked.
    fn show_known_rows(&self, mut fetched: Fetched, user: &str, generation: u64, matcher: &Arc<Matcher>) {
        {
            let mut finds = self.finds();
            let shelf = &finds.shelves[at(Service::AniList)];
            if shelf.generation != generation || shelf.loaded.is_some() {
                return;
            }
            fetched.rows.iter().for_each(|r| finds.learn(&r.picks, matcher));
            fetched.missing.clear();
            let shelf = &mut finds.shelves[at(Service::AniList)];
            (shelf.loaded, shelf.user) = (Some(Loaded { at: None, fetched }), user.to_owned());
        }
        self.lists_changed();
    }

    fn discover(self: &Arc<Self>) -> Option<Discover> {
        let services = self.listing();
        let (arrangement, views) = (self.discover_rows(), self.views());
        // Without a service's lists none of its rows are asked for.
        let (unlisted, unreached) = {
            let desk = self.lists();
            (SERVICES.map(|s| desk.missed(s).filter(|_| desk.rows(s).is_none())), SERVICES.map(|s| desk.is_away(s)))
        };
        let mut finds = self.finds_here().ok()?;
        let finds = &mut *finds;
        // Titles are the same everywhere, so what was learned goes in first.
        let mut shelves = std::mem::take(&mut finds.shelves);
        for l in shelves.iter_mut().filter_map(|s| s.loaded.as_mut()) {
            l.fetched.rows.iter_mut().flat_map(|r| &mut r.picks).for_each(|p| finds.follow(&self.store, &views, p));
        }
        finds.shelves = shelves;
        let loaded: Vec<_> = services.iter().map(|s| (*s, finds.shelves[at(*s)].loaded.as_ref().map(|l| &l.fetched))).collect();
        if loaded.iter().all(|l| l.1.is_none()) {
            return None;
        }
        let missed = |s: Service| finds.shelves[at(s)].missed.or(unlisted[at(s)]);
        let all = rows::shown(&arrangement, &loaded, |s| missed(s).is_some());
        let again = services.iter().filter_map(|s| missed(*s)).reduce(again::Again::and);
        self.want_pages(all.rows.iter().flat_map(|r| r.picks.iter().copied()));
        let looks = self.looks();
        let error = services.iter().map(|s| &finds.shelves[at(*s)]).find(|s| s.loaded.is_some() && !s.error.is_empty()).map(|s| s.error.clone());
        let row = |r: &rows::ShownRow| DiscoverRow {
            key: r.key.into(),
            title: r.title.clone(),
            more: (!r.more.is_empty()).then(|| CatalogueLink { title: r.title.clone(), service: r.service.name().into(), key: r.more.into() }),
            cards: r.picks.iter().map(|p| looks.card(p)).collect(),
        };
        let silent: Vec<Service> = services.iter().copied().filter(|s| all.silent.contains(s) || !finds.shelves[at(*s)].error.is_empty()).collect();
        let is_away = |s: &Service| {
            let shelf = &finds.shelves[at(*s)];
            match &shelf.loaded {
                _ if !shelf.error.is_empty() => says_away(s.name(), &shelf.error),
                Some(l) => l.fetched.away,
                None => unreached[at(*s)],
            }
        };
        let away = !silent.is_empty() && silent.iter().all(is_away);
        Some(Discover {
            links: links_of(&services).into_iter().map(|(service, title, key)| CatalogueLink { title, service: service.name().into(), key }).collect(),
            rows: all.rows.iter().map(row).collect(),
            note: error.unwrap_or(all.note),
            silent: silent.into_iter().map(Party::from).collect(),
            away,
            again: again.map(Into::into),
            for_you: all.for_you,
            none: all.none.into(),
        })
    }

    fn found_titles(self: &Arc<Self>, entries: &[String]) -> Vec<ListCard> {
        let views = self.views();
        let mut finds = self.finds();
        let line = |k: &Known| match finds.lines.get(&k.pick.entry) {
            Some(l) => Pick { lead: l.lead.clone(), airing: l.airing.clone(), ..k.pick.clone() },
            None => k.pick.clone(),
        };
        let mut picks: Vec<Pick> = entries.iter().filter_map(|e| finds.known.get(&EntryId::parse(e)?).map(line)).collect();
        picks.iter_mut().for_each(|p| finds.follow(&self.store, &views, p));
        drop(finds);
        self.want_pages(picks.iter());
        let looks = self.looks();
        picks.iter().map(|p| looks.card(p)).collect()
    }

    /// Asks for the pages of Simkl's titles that aren't told apart yet, or
    /// have no score.
    fn want_pages<'a>(self: &Arc<Self>, picks: impl Iterator<Item = &'a Pick>) {
        let new = picks.filter(|p| matches!(p.entry, EntryId::Simkl(..)) && p.hit.is_none() && (p.unchecked || p.average.is_none()));
        let ids: Vec<String> = new.map(|p| p.entry.card_id()).collect();
        self.want_scores(ids.iter().map(String::as_str));
    }

    fn looks(&self) -> Looks<'_> {
        Looks { inner: self, seerr: self.seerr_client().is_ok() }
    }

    /// The title of `entry` as it was found, looked up in the library first
    /// if that wasn't possible before.
    pub(crate) async fn found(self: &Arc<Self>, entry: EntryId) -> Option<Pick> {
        let unchecked = self.finds().known.get(&entry)?.pick.unchecked;
        if unchecked && let (EntryId::Simkl(catalog, id), Some(client)) = (entry, tracking::simkl_client()) {
            if let Err(e) = scores::read(&self.store, &client, [(catalog, id)]).await {
                log::warn!("Simkl's page of a title that was tapped: {e}");
            }
            let views = self.views();
            let mut finds = self.finds();
            let mut p = finds.known.get(&entry)?.pick.clone();
            finds.follow(&self.store, &views, &mut p);
            return Some(p);
        }
        self.finds().known.get(&entry).map(|k| k.pick.clone())
    }

    /// Seerr was asked for it, and has it as `target`. Whether that is new.
    pub(crate) fn found_on_seerr(&self, entry: EntryId, target: &Target) -> bool {
        let mut finds = self.finds();
        let Some(k) = finds.known.get_mut(&entry) else { return false };
        let new = k.pick.target != *target;
        k.pick.target = target.clone();
        new
    }

    /// `p` as a card, for where the library has it.
    pub(crate) fn found_card(&self, p: &Pick) -> ListCard {
        self.looks().card(p)
    }

    /// What a title found there is on Seerr.
    pub(crate) fn found_target(&self, entry: EntryId) -> Option<Target> {
        self.finds().known.get(&entry).map(|k| k.pick.target.clone())
    }

    pub(crate) fn finds_signed_out(&self, service: Service) {
        self.finds().forget(service);
    }

    pub(crate) fn finds_changed(&self, changes: &[Shown]) {
        let mut finds = self.finds();
        for c in changes {
            finds.changed(c.entry, c.now.map(|n| n.0), c.score);
        }
    }

    // ----- Add to Planning -------------------------------------------------

    async fn plan(self: Arc<Self>, entry: &str) -> Result<()> {
        let entry = EntryId::parse(entry).ok_or_else(|| Error::failed("This title can't be added."))?;
        let title = {
            let mut finds = self.finds();
            let Some(title) = finds.known.get(&entry).map(|k| k.pick.title.clone()) else {
                return Err(Error::failed("This title can't be added."));
            };
            if !finds.planning.insert(entry) {
                return Ok(());
            }
            title
        };
        let done = planning::add(&self, entry, &title, self.twin(entry), &self.this_device).await;
        self.finds().planning.remove(&entry);
        match done {
            Ok(added) => {
                let (text, error) = plan_toast(&title, &added);
                self.say(text, error, added.is_plain().then_some(MessageGroup::Lists));
                self.planned(added);
            }
            Err(why) => self.toast(format!("Couldn't add {title} to {}. {why}", Bucket::Planning.name_on(entry.named_on())), true),
        }
        Ok(())
    }

    /// The same anime on the other service, when one change is for both.
    async fn twin(&self, entry: EntryId) -> std::result::Result<Twin, String> {
        if !self.is_for_both() {
            return Ok(Twin::NotWanted);
        }
        let known = match (entry, self.pair(entry)) {
            (EntryId::AniList(_), (_, simkl)) => simkl.flatten(),
            (EntryId::Simkl(..), (other, _)) => Some(other).filter(|o| *o != entry),
        };
        planning::twin(entry, known, &self.this_device).await
    }

    fn planned(self: &Arc<Self>, added: Added) {
        let mut on = vec![(added.entry, added.on)];
        if let Other::Went(twin, p) = added.other {
            on.push((twin, p));
        }
        for (entry, Planned { bucket, later, .. }) in on {
            self.finds().changed(entry, Some(bucket), None);
            if !later && entry.on() == Service::Simkl {
                tracking::simkl_added();
            }
            moved(entry.on());
        }
        self.standings_changed();
        self.lists_changed();
    }

    // ----- The user's order of the rows ------------------------------------

    pub(crate) fn discover_rows(&self) -> Arrangement {
        let saved = self.store.get(ROWS_KEY).unwrap_or_else(|e| {
            log::warn!("reading what Discover shows: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    pub(crate) fn arrange_discover(&self, change: impl FnOnce(&mut Arrangement, &[Service])) -> Result<()> {
        let services = self.listing();
        // One change at a time.
        let _one = self.home_change.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.discover_rows();
        change(&mut rows, &services);
        self.store.set(ROWS_KEY, &rows).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    fn discover_settings(&self) -> DiscoverSettings {
        let (arrangement, services) = (self.discover_rows(), self.listing());
        let choice = |r: discover_rows::Listed| DiscoverChoice { key: r.key.into(), title: r.title.into(), service: r.service.name().into(), shown: arrangement.shows(r.key) };
        DiscoverSettings {
            rows: discover_rows::ordered(&arrangement, &services).into_iter().map(choice).collect(),
            custom: discover_rows::is_arranged(&arrangement, &services),
        }
    }
}

/// How titles become cards.
struct Looks<'a> {
    inner: &'a Inner,
    /// Seerr can be asked for what the library lacks.
    seerr: bool,
}

impl Looks<'_> {
    fn card(&self, p: &Pick) -> ListCard {
        let service = p.entry.named_on().name();
        let line = subtitle(p);
        let seerr = seerr_id(&p.target).filter(|_| self.seerr && !p.unchecked);
        let (id, kind, image_url) = match (&p.hit, seerr) {
            (Some(hit), _) => (hit.id.clone(), hit.kind, hit.poster.clone()),
            (None, Some(id)) => (id, "request", p.cover.clone()),
            (None, None) => (p.entry.card_id(), "anime", p.cover.clone()),
        };
        ListCard {
            entry: p.entry.card_id(),
            asked_as: asked_as(p.entry, &p.target),
            card: Card {
                id,
                kind: kind.into(),
                title: p.title.clone(),
                subtitle: line.clone(),
                safe_title: p.title.clone(),
                safe_subtitle: line,
                image_url,
                still: false,
                backdrop_url: None,
                progress: 0.0,
                started: false,
                played: false,
                unplayed: 0,
                favourite: p.hit.as_ref().is_some_and(|hit| self.inner.lists().is_favourite(hit)),
                finale: false,
                series: String::new(),
                missing: false,
            },
            service: service.into(),
            url: p.entry.url(),
            average: bubble(service, p.average),
            score: bubble(service, p.own),
            can_plan: p.plan.is_some(),
            unchecked: false,
        }
    }
}

#[cfg(test)]
#[path = "tests/discover.rs"]
mod tests;
