//! The Watching lists that auto-download reads: AniList's, MyAnimeList's and
//! Simkl's, each
//! with its own switch. A show on several is one show here, so nothing downloads
//! or counts twice.
//!
//! Simkl keeps a TV show in one piece, with all its seasons. Which episodes
//! were watched there is asked for only when Jellyfin knows of fewer
//! ([`Asks`]). An anime there is mostly one season, like on AniList, and is
//! placed by its AniList id, so the same rules hold for it.

use trackers::anilist::ListStatus;
use trackers::simkl::{Catalog, ListItem, ListName};

use super::*;
use crate::anime_match::LibraryIndex;
use crate::followed::{Episodes, Standing, Standings};
use crate::lists::is_movie;
use crate::match_fixes::Fixes;
use crate::my_list::{SimklAnime, anilist_of};
use crate::tracking::{Host, Service, anime_client, anime_mapper, any_connected, simkl_client};
use crate::{anime_match, followed};

/// The library shows on AniList's Watching list as last seen, so a show can be
/// left out before the first check, or offline.
const ANILIST_KEY: &str = "downloads.watching";
/// The same for Simkl's.
const SIMKL_KEY: &str = "downloads.watching_simkl";
/// And for MyAnimeList's.
const MAL_KEY: &str = "downloads.watching_mal";
/// Their seasons on it, to go on after one that is finished.
const SEASONS_KEY: &str = "downloads.watching_seasons";

/// Whose Watching lists auto-download.
pub use crate::tracking::Services as Which;

/// What the last check found on one list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundOn {
    /// The library shows on it, by series id.
    pub shows: HashSet<String>,
    pub checked: bool,
    pub failed: bool,
}

/// What the last check found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub anilist: FoundOn,
    pub mal: FoundOn,
    pub simkl: FoundOn,
    pub seasons: Seasons,
}

impl Found {
    /// That of the last check before this run.
    pub fn read(store: &store::Store) -> Self {
        fn get<T: Default + serde::de::DeserializeOwned>(store: &store::Store, key: &str) -> T {
            let kept = store.get(key).unwrap_or_else(|e| {
                log::warn!("couldn't read {key}: {e}");
                None
            });
            kept.unwrap_or_default()
        }
        let on = |key| FoundOn { shows: get(store, key), ..FoundOn::default() };
        Found { anilist: on(ANILIST_KEY), mal: on(MAL_KEY), simkl: on(SIMKL_KEY), seasons: get(store, SEASONS_KEY) }
    }

    /// Saves what differs from `before`.
    pub fn save(&self, before: &Found, store: &store::Store) {
        let set = |key, r: store::Result<()>| {
            if let Err(e) = r {
                log::warn!("couldn't save {key}: {e}");
            }
        };
        if self.anilist.shows != before.anilist.shows {
            set(ANILIST_KEY, store.set(ANILIST_KEY, &self.anilist.shows));
        }
        if self.mal.shows != before.mal.shows {
            set(MAL_KEY, store.set(MAL_KEY, &self.mal.shows));
        }
        if self.simkl.shows != before.simkl.shows {
            set(SIMKL_KEY, store.set(SIMKL_KEY, &self.simkl.shows));
        }
        if self.seasons != before.seasons {
            set(SEASONS_KEY, store.set(SEASONS_KEY, &self.seasons));
        }
    }

    /// The library shows on the lists that are switched on.
    pub fn shows(&self, which: Which) -> HashSet<String> {
        let on = |on: bool, f: &FoundOn| if on { f.shows.clone() } else { HashSet::new() };
        let mut shows = on(which.anilist, &self.anilist);
        shows.extend(on(which.mal, &self.mal));
        shows.extend(on(which.simkl, &self.simkl));
        shows
    }

    /// Settings' line under a list's switch.
    pub fn status(&self, service: Service) -> String {
        let f = match service {
            Service::AniList => &self.anilist,
            Service::MyAnimeList => &self.mal,
            Service::Simkl => &self.simkl,
        };
        let list = match (f.failed, f.checked) {
            (true, _) => ListCheck::Failed,
            (false, false) => ListCheck::NotYet,
            (false, true) => ListCheck::Shows(f.shows.len()),
        };
        watching_text(list, service.name())
    }
}

/// Why the lists can't be compared with the library now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoLists {
    /// The saved sign-ins are still being read, or the anime lists are
    /// missing, without which shows would look as if they had left.
    NotYet,
    /// Jellyfin didn't answer.
    Away,
}

/// One service's list.
#[derive(Debug, Clone, Default)]
pub enum List {
    /// Switched off or signed out.
    #[default]
    Off,
    /// It didn't answer: what its shows have stays.
    Failed,
    /// `whose`: see [`Seasons::whose`].
    Read { shows: ByShow, whose: String },
}

/// The Watching lists, compared with the library.
#[derive(Clone, Default)]
pub struct Lists {
    pub anilist: List,
    pub mal: List,
    pub simkl: List,
    /// To place episodes with, unless no list is read.
    pub mapper: Option<Arc<animemap::Mapper>>,
    pub asker: Asker,
}

/// What to ask the services before [`Downloads::go_on`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asks {
    /// AniList ids, for MyAnimeList too.
    pub standings: Vec<u64>,
    /// Shows on Simkl, by whose episodes were watched.
    pub episodes: Vec<Whole>,
}

/// What they said.
#[derive(Debug, Clone, Default)]
pub struct Answers {
    /// `None` if AniList or MyAnimeList didn't answer.
    pub standings: Option<Arc<Standings>>,
    /// By Simkl id; a show that is missing wasn't answered for.
    pub episodes: HashMap<u64, Episodes>,
}

/// Asks for them.
#[derive(Clone, Default)]
pub struct Asker {
    /// Those of AniList and MyAnimeList.
    anime: Vec<trackers::anilist::Client>,
    /// With where the user is with all that is on the lists there.
    simkl: Option<(trackers::simkl::Client, Standings)>,
}

impl Asker {
    pub async fn ask(self, asks: Asks) -> Answers {
        let asked = self.anime.iter().map(|c| followed::standings(c, asks.standings.clone()));
        let answers: Option<Vec<_>> = futures_util::future::join_all(asked).await.into_iter().collect();
        let mut standings = answers.map(|all| all.into_iter().reduce(|a, b| Arc::new(both(&a, &b))).unwrap_or_default());
        let mut episodes = HashMap::new();
        if let Some((client, there)) = &self.simkl {
            standings = standings.map(|s| Arc::new(both(&s, there)));
            episodes = followed::simkl_episodes(client, &asks.episodes).await;
        }
        Answers { standings, episodes }
    }
}

/// Where the user is by two services: what either has as watched or given up
/// counts.
fn both(anilist: &Standings, simkl: &Standings) -> Standings {
    let mut out = simkl.clone();
    for (id, a) in anilist {
        let s = out.entry(*id).or_insert(*a);
        let over = |s: Option<ListStatus>| matches!(s, Some(ListStatus::Completed | ListStatus::Dropped | ListStatus::Paused));
        *s = Standing {
            status: if over(a.status) { a.status } else { s.status.or(a.status) },
            progress: a.progress.max(s.progress),
            // While it is on the second list its entry goes by its length there.
            episodes: if s.status == Some(ListStatus::Current) { a.episodes.max(s.episodes) } else { a.episodes.or(s.episodes) },
        };
    }
    out
}

/// Where the user is on Simkl with each anime, by AniList id.
fn simkl_standings(items: &[ListItem], fixes: &Fixes) -> Standings {
    let standing = |i: &ListItem| {
        let status = match i.list {
            ListName::Watching => ListStatus::Current,
            ListName::PlanToWatch => ListStatus::Planning,
            ListName::Completed => ListStatus::Completed,
            ListName::Hold => ListStatus::Paused,
            ListName::Dropped => ListStatus::Dropped,
        };
        Some((anilist_id(i, fixes)?, Standing { status: Some(status), progress: i.watched, episodes: Some(i.total).filter(|n| *n > 0) }))
    };
    items.iter().filter_map(standing).collect()
}

fn anilist_id(i: &ListItem, fixes: &Fixes) -> Option<u64> {
    let movie = is_movie(i.catalog, i.anime_type.as_deref());
    (i.catalog == Catalog::Anime).then(|| anilist_of(fixes, SimklAnime { id: i.id, movie, anilist: i.ids.anilist }))?
}

fn whole(i: &ListItem, anime: bool) -> Whole {
    Whole { catalog: i.catalog, id: i.id, watched: i.watched, last_watched_at: i.last_watched_at.clone(), anime }
}

/// What is on Simkl's Watching list, with the library show it is about.
fn on_simkl<'a>(items: &'a [ListItem], library: &'a LibraryIndex, mapper: &animemap::Mapper) -> Vec<(&'a ListItem, &'a Item)> {
    let watching = |i: &&ListItem| i.list == ListName::Watching && !is_movie(i.catalog, i.anime_type.as_deref());
    items.iter().filter(watching).filter_map(|i| Some((i, library.series_for_simkl(Some(mapper), i)?))).collect()
}

/// Simkl's Watching list by library show. `episodes`: which were watched, as
/// far as Simkl answered.
fn by_simkl(on_list: &[(&ListItem, &Item)], fixes: &Fixes, episodes: &HashMap<u64, Episodes>) -> ByShow {
    let mut out = ByShow::new();
    for (i, series) in on_list {
        let show = out.entry(series.id.clone()).or_insert_with(|| OnList::new(series));
        // One matched by hand on Simkl alone: AniList's match can be the wrong
        // one, so its episodes go by the correction.
        let by_hand = !fixes.titles_for_simkl(i.id).is_empty() && fixes.anilist_for_simkl(i.id, false).is_none();
        match anilist_id(i, fixes).filter(|_| !by_hand) {
            Some(id) => {
                // How far, like on AniList: Simkl counts how many.
                let far = episodes.get(&i.id).and_then(|e| e.flat.iter().max().copied()).unwrap_or(i.watched);
                let p = show.progress.entry(id).or_default();
                *p = far.max(*p);
                show.lengths.insert(id, i.total);
            }
            None => {
                let whole = whole(i, i.catalog == Catalog::Anime && !by_hand);
                // Of several, the show itself, or the one watched last.
                let rank = |w: &Whole| (!w.anime, w.last_watched_at.clone());
                if show.whole.as_ref().is_none_or(|there| rank(there) < rank(&whole)) {
                    show.whole = Some(whole);
                }
            }
        }
    }
    out
}

/// Reads the lists that are switched on and compares them with the library.
pub async fn read_lists(
    host: &Arc<impl Host>,
    client: &Client,
    account: &Account,
    which: Which,
    next_season: bool,
    before: &Seasons,
) -> Result<Lists, NoLists> {
    let anilist = anime_client(Service::AniList).filter(|_| which.anilist);
    let mal = anime_client(Service::MyAnimeList).filter(|_| which.mal);
    let simkl = simkl_client().filter(|_| which.simkl);
    let there = Which { anilist: anilist.is_some(), mal: mal.is_some(), simkl: simkl.is_some() };
    if which.without(there).any() && any_connected().is_none() {
        return Err(NoLists::NotYet);
    }
    let mut lists = Lists::default();
    if !there.any() {
        return Ok(lists);
    }
    // Something is downloaded by it: not as it was before the server went away.
    let library = anime_match::library_now(client).await.map_err(|e| {
        log::info!("library for auto-download: {e}");
        NoLists::Away
    })?;
    let Some(mapper) = anime_mapper(host).await else {
        log::info!("no anime lists for auto-download");
        return Err(NoLists::NotYet);
    };
    let read = async |c: Option<trackers::anilist::Client>, account_on: &str| {
        let Some(c) = c else { return (List::Off, None) };
        let list = match followed::followed(&c).await {
            Ok(list) => match c.viewer().await {
                Ok(viewer) => {
                    let whose = Seasons::whose(account, format!("{account_on}{}", viewer.id));
                    let mut shows = by_show(&list, &library, Some(&mapper));
                    if next_season {
                        let standings = followed::standings(&c, before.gone(&shows, &whose)).await;
                        shows = with_left(shows, before, &whose, &library, standings.as_deref());
                    }
                    List::Read { shows, whose }
                }
                Err(e) => failed("the anime account", &e),
            },
            Err(e) => failed("the anime list", &e),
        };
        // Without its list only the others' shows go on, and those know about them.
        let asker = Some(c).filter(|_| matches!(list, List::Read { .. }));
        (list, asker)
    };
    let ((anilist, a), (mal, b)) = tokio::join!(read(anilist, ""), read(mal, "mal/"));
    (lists.anilist, lists.mal) = (anilist, mal);
    lists.asker.anime = a.into_iter().chain(b).collect();
    if let Some(c) = simkl {
        lists.simkl = match followed::simkl_items(host, &c).await {
            Ok(items) => match crate::lists::simkl::account_id(&c).await {
                Ok(id) => {
                    let whose = Seasons::whose(account, format!("simkl/{id}"));
                    let fixes = crate::match_fixes::with(Clone::clone);
                    let standings = simkl_standings(&items, &fixes);
                    let on_list = on_simkl(&items, &library, &mapper);
                    let begun = on_list.iter().filter(|(i, _)| i.catalog == Catalog::Anime && i.watched > 0);
                    let begun: Vec<Whole> = begun.map(|(i, _)| whole(i, false)).collect();
                    let mut shows = by_simkl(&on_list, &fixes, &followed::simkl_episodes(&c, &begun).await);
                    if next_season {
                        shows = with_left(shows, before, &whose, &library, Some(&standings));
                    }
                    lists.asker.simkl = Some((c, standings));
                    List::Read { shows, whose }
                }
                Err(e) => failed("simkl account", &e),
            },
            Err(e) => failed("simkl list", &e),
        };
    }
    lists.mapper = Some(Arc::new(mapper));
    Ok(lists)
}

fn failed(what: &str, e: &dyn std::fmt::Display) -> List {
    log::info!("{what} for auto-download: {e}");
    List::Failed
}

impl Lists {
    /// Those that are switched on didn't answer, so nothing changes.
    pub fn silent(&self) -> bool {
        let lists = [&self.anilist, &self.mal, &self.simkl];
        lists.iter().any(|l| matches!(l, List::Failed)) && !lists.iter().any(|l| matches!(l, List::Read { .. }))
    }

    /// Notes how reading them went, before the shows are looked up.
    pub fn note(&self, found: &mut Found) {
        for (list, f) in [(&self.anilist, &mut found.anilist), (&self.mal, &mut found.mal), (&self.simkl, &mut found.simkl)] {
            match list {
                List::Off => *f = FoundOn::default(),
                List::Failed => f.failed = true,
                List::Read { shows, .. } => *f = FoundOn { shows: shows.keys().cloned().collect(), checked: true, failed: false },
            }
        }
    }

    /// The shows to look up, each once, and those to leave as they are because
    /// a list that had them didn't answer.
    pub fn shows(&self, found: &Found) -> (ByShow, HashSet<String>) {
        let mut keep = HashSet::new();
        let mut out = ByShow::new();
        for (list, f) in [(&self.anilist, &found.anilist), (&self.mal, &found.mal), (&self.simkl, &found.simkl)] {
            match list {
                List::Off => {}
                List::Failed => keep.extend(f.shows.iter().cloned()),
                List::Read { shows, .. } => {
                    for (key, show) in shows {
                        match out.get_mut(key) {
                            Some(there) => there.join(show),
                            None => {
                                out.insert(key.clone(), show.clone());
                            }
                        }
                    }
                }
            }
        }
        out.retain(|key, _| !keep.contains(key));
        (out, keep)
    }

    /// Notes what there is to remember once the shows are `looked` up.
    pub fn finish(mut self, looked: &Looked, next_season: bool, found: &mut Found) {
        for list in [&mut self.anilist, &mut self.mal, &mut self.simkl] {
            if let List::Read { shows, whose } = list {
                // Only one that is on none of the lists any more.
                shows.retain(|key, s| !looked.over.contains(key) || !s.gone());
                found.seasons.remember(whose, shows, next_season);
            }
        }
        self.note(found);
    }
}

#[cfg(test)]
mod tests {
    use trackers::Ids;

    use super::*;

    fn series(id: &str, ids: &[(&str, &str)]) -> Item {
        Item {
            id: id.into(),
            kind: ItemKind::Series,
            provider_ids: ids.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            ..Item::default()
        }
    }

    fn item(id: u64, catalog: Catalog, list: ListName, watched: u32, ids: Ids) -> ListItem {
        ListItem {
            id,
            catalog,
            list,
            title: String::new(),
            year: None,
            anime_type: (catalog == Catalog::Anime).then(|| "tv".into()),
            ids,
            poster: None,
            rating: None,
            watched,
            total: 12,
            not_aired: 0,
            added_at: None,
            last_watched_at: None,
            rated_at: None,
            note: None,
        }
    }

    fn mapper() -> animemap::Mapper {
        animemap::Mapper::from_slices(b"[]", b"<anime-list></anime-list>").unwrap()
    }

    fn read(shows: ByShow) -> List {
        List::Read { shows, whose: "me".into() }
    }

    #[test]
    fn simkls_list_has_shows_in_one_piece_and_anime_by_season() {
        let library = LibraryIndex::new(vec![series("tv", &[("Tvdb", "7")]), series("anime", &[("AniList", "10")])]);
        let tvdb = |n| Ids { tvdb: Some(n), ..Ids::default() };
        let anilist = Ids { anilist: Some(10), ..Ids::default() };
        let items = [
            item(1, Catalog::Tv, ListName::Watching, 3, tvdb(7)),
            item(2, Catalog::Anime, ListName::Watching, 5, anilist.clone()),
            item(3, Catalog::Tv, ListName::Watching, 1, tvdb(8)),
            item(4, Catalog::Movie, ListName::Watching, 0, tvdb(7)),
        ];
        let from = |items: &[ListItem], episodes: &[(u64, &[u32])]| {
            let episodes = episodes.iter().map(|(id, n)| (*id, Episodes { flat: n.iter().copied().collect(), ..Episodes::default() })).collect();
            by_simkl(&on_simkl(items, &library, &mapper()), &Fixes::default(), &episodes)
        };
        assert_eq!(from(&items, &[(2, &[1, 2, 4, 5, 6])])["anime"].progress, HashMap::from([(10, 6)]), "one was skipped");
        let shows = from(&items, &[]);
        assert_eq!(shows.len(), 2);
        assert_eq!(shows["tv"].whole.as_ref().map(|w| (w.id, w.watched, w.anime)), Some((1, 3, false)));
        assert!(shows["tv"].progress.is_empty());
        assert_eq!((&shows["anime"].progress, &shows["anime"].whole), (&HashMap::from([(10, 5)]), &None));
        let planned = [item(2, Catalog::Anime, ListName::PlanToWatch, 0, anilist)];
        assert!(from(&planned, &[]).is_empty());
        let at = simkl_standings(&planned, &Fixes::default())[&10];
        assert_eq!((at.status, at.progress, at.episodes), (Some(ListStatus::Planning), 0, Some(12)));
    }

    #[test]
    fn of_several_entries_of_a_show_the_show_itself_counts() {
        let library = LibraryIndex::new(vec![series("tv", &[("Tvdb", "7")])]);
        let of = |id, catalog| item(id, catalog, ListName::Watching, 1, Ids { tvdb: Some(7), ..Ids::default() });
        for items in [[of(1, Catalog::Tv), of(2, Catalog::Anime)], [of(2, Catalog::Anime), of(1, Catalog::Tv)]] {
            let shows = by_simkl(&on_simkl(&items, &library, &mapper()), &Fixes::default(), &HashMap::new());
            assert_eq!(shows["tv"].whole.as_ref().map(|w| w.id), Some(1));
        }
    }

    #[test]
    fn a_season_matched_by_hand_on_simkl_goes_by_that() {
        use crate::match_fixes::{Choice, Pick, SimklChoice};
        let show = series("anime", &[("AniList", "10")]);
        let i = item(2, Catalog::Anime, ListName::Watching, 4, Ids { anilist: Some(30), ..Ids::default() });
        let mut fixes = Fixes::default();
        let pick = Pick { id: 2, title: String::new(), note: String::new(), offset: 0, episodes: None };
        fixes.set_simkl("anime", 2, Some(SimklChoice { choice: Choice::Use(pick), seasonal: true }));
        let shows = by_simkl(&[(&i, &show)], &fixes, &HashMap::new());
        assert!(shows["anime"].progress.is_empty());
        assert_eq!(shows["anime"].whole.as_ref().map(|w| (w.id, w.anime)), Some((2, false)));
    }

    #[test]
    fn a_show_on_both_lists_is_one() {
        let on = |progress: &[(u64, u32)], left: &[(u64, bool)]| {
            let s = OnList { progress: progress.iter().copied().collect(), left: left.iter().copied().collect(), ..OnList::new(&series("a", &[])) };
            read(ByShow::from([("a".to_string(), s)]))
        };
        let shows = |anilist, simkl| Lists { anilist, simkl, ..Lists::default() }.shows(&Found::default()).0;
        let got = shows(on(&[(10, 3), (20, 1)], &[]), on(&[(10, 5)], &[]));
        assert_eq!((got.len(), &got["a"].progress), (1, &HashMap::from([(10, 5), (20, 1)])));
        // One has it as finished already, the other not yet: it can be longer there.
        for (a, b) in [(on(&[(10, 11)], &[]), on(&[], &[(10, true)])), (on(&[], &[(10, true)]), on(&[(10, 11)], &[]))] {
            let got = shows(a, b);
            assert_eq!((&got["a"].progress, &got["a"].left), (&HashMap::from([(10, 11)]), &HashMap::from([(10, true)])));
        }
        // Given up on one, or no answer yet.
        let got = shows(on(&[(10, 11)], &[]), on(&[], &[(10, false)]));
        assert!(got["a"].left.is_empty() && got["a"].progress[&10] == 11);
    }

    #[test]
    fn a_list_that_doesnt_answer_keeps_its_shows() {
        let shows = |ids: &[&str]| ids.iter().map(|id| (id.to_string(), OnList::new(&series(id, &[])))).collect::<ByShow>();
        let mut found = Found::default();
        Lists { anilist: read(shows(&["a", "b"])), simkl: read(shows(&["b", "c"])), ..Lists::default() }.note(&mut found);
        let which = |anilist, simkl| Which { anilist, mal: false, simkl };
        assert_eq!(found.shows(which(true, true)).len(), 3);
        assert_eq!(found.shows(which(false, true)), HashSet::from(["b".to_string(), "c".into()]));
        let now = Lists { anilist: List::Failed, simkl: read(shows(&["b", "d"])), ..Lists::default() };
        now.note(&mut found);
        let (look, keep) = now.shows(&found);
        assert_eq!(look.into_keys().collect::<Vec<_>>(), ["d"]);
        assert_eq!(keep, HashSet::from(["a".to_string(), "b".into()]));
        assert!(found.status(Service::AniList).starts_with("Couldn't read your list from AniList"));
        assert_eq!(found.status(Service::Simkl), "2 series on your Simkl list are in your library.");
        Lists { anilist: List::Off, ..now }.note(&mut found);
        assert!(found.anilist.shows.is_empty() && !found.anilist.failed);
    }

    #[test]
    fn what_either_service_has_as_over_counts() {
        let at = |status, progress| Standings::from([(1, Standing { status, progress, episodes: None })]);
        let got = |a, b| both(&at(a, 1), &at(b, 2))[&1];
        assert_eq!(got(Some(ListStatus::Planning), Some(ListStatus::Dropped)).status, Some(ListStatus::Dropped));
        assert_eq!(got(Some(ListStatus::Completed), Some(ListStatus::Planning)).status, Some(ListStatus::Completed));
        let long = |status, episodes| Standings::from([(1, Standing { status: Some(status), progress: 0, episodes: Some(episodes) })]);
        let length = |simkl| both(&long(ListStatus::Current, 12), &long(simkl, 24))[&1].episodes;
        assert_eq!((length(ListStatus::Current), length(ListStatus::Completed)), (Some(24), Some(12)));
        assert_eq!(got(None, Some(ListStatus::Planning)), Standing { status: Some(ListStatus::Planning), progress: 2, episodes: None });
    }
}
