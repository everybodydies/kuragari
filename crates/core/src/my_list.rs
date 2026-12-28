//! One list out of the user's AniList and Simkl lists.
//!
//! What is on MyAnimeList's list is part of AniList's here, see
//! [`trackers::anilist::Client::with_mal`].
//!
//! Films and shows are only on Simkl. An anime can be on both, and then it is
//! one title here, as AniList has it: AniList has an entry for every season
//! and part, which Simkl may keep in one piece. The two entries are linked by
//! a correction made with Fix match, or else by the AniList id Simkl names.
//! Nothing that is only close counts: a change would go to the wrong title.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use trackers::{Ids, anilist};
use trackers::simkl::{self, Catalog, ListItem, LookupKind};

use crate::match_fixes::Fixes;
use crate::tracking::{Service, Services};

/// Which services have the user's anime, when several are connected. Movies
/// and shows are only on Simkl whatever this says. A library that is switched
/// off for a service stays off: this never brings one back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedAnimeOn")]
pub struct AnimeOn {
    pub anilist: bool,
    pub mal: bool,
    pub simkl: bool,
    /// A change made by hand goes to all of them. Otherwise to the one it was
    /// made on.
    pub together: bool,
}

/// As it is read back. Before MyAnimeList, one of four words said it all.
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedAnimeOn {
    Word(AnimeWord),
    Each {
        anilist: bool,
        mal: bool,
        simkl: bool,
        together: bool,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum AnimeWord {
    Together,
    Separately,
    AniList,
    Simkl,
}

impl From<SavedAnimeOn> for AnimeOn {
    fn from(saved: SavedAnimeOn) -> Self {
        match saved {
            SavedAnimeOn::Word(AnimeWord::Together) => AnimeOn::TOGETHER,
            SavedAnimeOn::Word(AnimeWord::Separately) => AnimeOn::SEPARATELY,
            SavedAnimeOn::Word(AnimeWord::AniList) => AnimeOn::NOT_SIMKL,
            SavedAnimeOn::Word(AnimeWord::Simkl) => AnimeOn::NOT_ANILIST,
            SavedAnimeOn::Each { anilist, mal, simkl, together } => AnimeOn { anilist, mal, simkl, together },
        }
    }
}

impl Default for AnimeOn {
    fn default() -> Self {
        Self::TOGETHER
    }
}

impl AnimeOn {
    pub const TOGETHER: AnimeOn = AnimeOn { anilist: true, mal: true, simkl: true, together: true };
    pub const SEPARATELY: AnimeOn = AnimeOn { together: false, ..Self::TOGETHER };
    pub const NOT_SIMKL: AnimeOn = AnimeOn { simkl: false, ..Self::TOGETHER };
    pub const NOT_ANILIST: AnimeOn = AnimeOn { anilist: false, ..Self::TOGETHER };

    pub fn services(self) -> Services {
        Services { simkl: self.simkl, anilist: self.anilist, mal: self.mal }
    }

    /// With only these services. What was switched off counts again when none
    /// would be left: the others were signed out since.
    pub fn among(self, connected: Services) -> AnimeOn {
        let on = self.shown(connected).services().and(connected);
        AnimeOn { anilist: on.anilist, mal: on.mal, simkl: on.simkl, ..self }
    }

    /// As its switches show it with these services: all of them are on when
    /// none would be. A switch of one that isn't connected stays as it is.
    pub fn shown(self, connected: Services) -> AnimeOn {
        if self.services().and(connected).any() {
            return self;
        }
        AnimeOn { anilist: self.anilist || connected.anilist, mal: self.mal || connected.mal, simkl: self.simkl || connected.simkl, ..self }
    }

    /// AniList or MyAnimeList has them, which keep every season apart.
    pub fn on_anime_list(self) -> bool {
        self.anilist || self.mal
    }

    pub fn on_simkl(self) -> bool {
        self.simkl
    }

    /// Several have them, and are changed one by one.
    pub fn apart(self) -> bool {
        !self.together && self.services().several()
    }
}

/// An anime on the user's Simkl lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimklAnime {
    pub id: u64,
    pub movie: bool,
    /// Its AniList entry, as far as Simkl says, or AniList (see [`name_all`]).
    pub anilist: Option<u64>,
}

/// How long AniList may take to say which anime is meant. It is only asked for
/// what Simkl lacks, so nothing waits long for it.
const BRIEF: Duration = Duration::from_secs(5);

/// The service that didn't answer, and why.
pub type NoAnswer = (Service, trackers::Error);

async fn brief<T>(answer: impl Future<Output = trackers::Result<T>>) -> trackers::Result<T> {
    let late = || trackers::Error::Http { status: 408, message: "AniList took too long to answer".into() };
    tokio::time::timeout(BRIEF, answer).await.unwrap_or_else(|_| Err(late()))
}

/// Simkl's entry with the id of AniList's `media_id`. Simkl often lacks the
/// AniList id of a new anime but has the one of MyAnimeList, which AniList
/// knows. `None` when Simkl has neither.
pub async fn on_simkl(simkl: &simkl::Client, anilist: Option<&anilist::Client>, media_id: u64) -> Result<Option<(Catalog, u64)>, NoAnswer> {
    let find = async |service, id| simkl.find(LookupKind::Show, service, id).await.map_err(|e| (Service::Simkl, e));
    if let Some(found) = find("anilist", media_id).await? {
        return Ok(Some(found));
    }
    let Some(anilist) = anilist else { return Ok(None) };
    match brief(anilist.mal_id(media_id)).await.map_err(|e| (Service::AniList, e))? {
        Some(mal) => find("mal", mal).await,
        None => Ok(None),
    }
}

/// The AniList entry of an anime with these ids on Simkl, asking AniList when
/// Simkl doesn't name it.
pub async fn on_anilist(anilist: Option<&anilist::Client>, ids: &Ids) -> trackers::Result<Option<u64>> {
    match (ids.anilist, ids.mal, anilist) {
        (None, Some(mal), Some(anilist)) => Ok(brief(anilist.by_mal_ids(&[mal])).await?.get(&mal).copied()),
        (named, ..) => Ok(named),
    }
}

/// Gives the anime on Simkl's lists the AniList ids Simkl lacks. `known`: what
/// AniList said before, by MyAnimeList id (`None`: it has no such anime). What
/// it doesn't answer in time is asked for at the next reading.
pub async fn name_all(anilist: Option<&anilist::Client>, items: &mut [ListItem], known: &mut HashMap<u64, Option<u64>>) {
    let mut ask: Vec<u64> = unnamed(items).filter(|mal| !known.contains_key(mal)).collect();
    ask.sort_unstable();
    ask.dedup();
    let asked = async {
        for ids in ask.chunks(anilist::PAGE_MAX) {
            let Some(anilist) = anilist else { break };
            let found = anilist.by_mal_ids(ids).await?;
            known.extend(ids.iter().map(|mal| (*mal, found.get(mal).copied())));
        }
        Ok(())
    };
    if let Err(e) = brief(asked).await {
        log::warn!("couldn't ask AniList for the anime on Simkl's lists: {e}");
        crate::again::note(&e);
    }
    name(items, known);
}

/// The anime among `items` whose AniList id Simkl lacks, by MyAnimeList id.
fn unnamed(items: &[ListItem]) -> impl Iterator<Item = u64> {
    let anime = items.iter().filter(|i| i.catalog == Catalog::Anime && i.ids.anilist.is_none());
    anime.filter_map(|i| i.ids.mal)
}

/// Gives those the AniList id in `known`, by MyAnimeList id.
fn name(items: &mut [ListItem], known: &HashMap<u64, Option<u64>>) {
    for i in items.iter_mut().filter(|i| i.catalog == Catalog::Anime && i.ids.anilist.is_none()) {
        i.ids.anilist = i.ids.mal.and_then(|mal| known.get(&mal)).copied().flatten();
    }
}

/// The AniList entry of a Simkl anime.
pub fn anilist_of(fixes: &Fixes, anime: SimklAnime) -> Option<u64> {
    fixes.anilist_for_simkl(anime.id, anime.movie).or(anime.anilist)
}

/// Which of the `simkl` anime are also on AniList, as Simkl id to AniList id.
/// Each AniList entry is linked once, by a correction before anything else:
/// the other titles that claim it stay on their own, so none goes missing.
pub fn linked(fixes: &Fixes, anilist: &HashSet<u64>, simkl: &[SimklAnime]) -> HashMap<u64, u64> {
    let by_hand = simkl.iter().filter_map(|s| Some((s.id, fixes.anilist_for_simkl(s.id, s.movie)?)));
    let named = simkl.iter().filter_map(|s| Some((s.id, anilist_of(fixes, *s)?)));
    let mut taken = HashSet::new();
    let mut out = HashMap::new();
    for (simkl, id) in by_hand.chain(named) {
        if anilist.contains(&id) && !out.contains_key(&simkl) && taken.insert(id) {
            out.insert(simkl, id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::match_fixes::{Choice, Pick, SimklChoice};

    fn anime(id: u64, anilist: Option<u64>) -> SimklAnime {
        SimklAnime { id, movie: false, anilist }
    }

    fn pick(id: u64) -> Choice {
        Choice::Use(Pick { id, title: String::new(), note: String::new(), offset: 0, episodes: None })
    }

    #[test]
    fn the_setting_from_before_myanimelist_is_still_read() {
        let read = |text: &str| serde_json::from_str::<AnimeOn>(text).unwrap();
        assert_eq!(read(r#""together""#), AnimeOn::TOGETHER);
        assert_eq!(read(r#""separately""#), AnimeOn::SEPARATELY);
        for (word, on) in [("simkl", Services { simkl: true, anilist: false, mal: true }), ("ani_list", Services { simkl: false, anilist: true, mal: true })] {
            assert_eq!(read(&format!("\"{word}\"")).services(), on, "{word}");
        }
        let new = AnimeOn { anilist: true, mal: false, simkl: true, together: false };
        assert_eq!(read(&serde_json::to_string(&new).unwrap()), new);
        assert!(serde_json::from_str::<AnimeOn>(r#""elsewhere""#).is_err());
    }

    #[test]
    fn anime_goes_somewhere_whoever_is_connected() {
        let bits = [false, true];
        for (anilist, mal, simkl) in bits.iter().flat_map(|&a| bits.iter().flat_map(move |&m| bits.map(|s| (a, m, s)))) {
            let connected = Services { simkl, anilist, mal };
            let on = |rule: AnimeOn| rule.among(connected).services();
            assert_eq!(on(AnimeOn::TOGETHER), connected);
            // What is switched off gets none, unless nobody else is there.
            let rest = Services { mal: false, ..connected };
            assert_eq!(on(AnimeOn { mal: false, ..AnimeOn::TOGETHER }), if rest.any() { rest } else { connected });
            assert_eq!(AnimeOn::SEPARATELY.among(connected).apart(), connected.several());
            // Its switch stays off while it isn't connected.
            assert_eq!(AnimeOn { mal: false, ..AnimeOn::TOGETHER }.shown(connected).mal, mal && !rest.any());
        }
    }

    #[test]
    fn an_anime_is_linked_by_the_id_simkl_names() {
        let on_anilist = HashSet::from([1, 2, 3]);
        let on_simkl = [anime(10, Some(1)), anime(20, None), anime(30, Some(9))];
        assert_eq!(linked(&Fixes::default(), &on_anilist, &on_simkl), HashMap::from([(10, 1)]));
    }

    fn redirect(service: &str, id: &str, to: Option<&str>) -> Mock {
        let answer = match to {
            Some(to) => ResponseTemplate::new(301).insert_header("Location", to),
            None => ResponseTemplate::new(404),
        };
        Mock::given(method("GET")).and(path("/redirect")).and(query_param(service, id)).respond_with(answer)
    }

    /// Overgeared: Simkl has it under its MyAnimeList id alone.
    #[tokio::test]
    async fn an_anime_simkl_knows_only_by_its_mal_id_is_found() {
        let server = MockServer::start().await;
        redirect("anilist", "212888", None).mount(&server).await;
        redirect("anilist", "207329", Some("https://simkl.com/anime/3012964")).mount(&server).await;
        redirect("anilist", "5", None).mount(&server).await;
        redirect("anilist", "6", None).mount(&server).await;
        Mock::given(method("POST")).and(body_partial_json(json!({"variables": {"id": 6}}))).respond_with(ResponseTemplate::new(401)).mount(&server).await;
        redirect("mal", "64340", Some("https://simkl.com/anime/3140896/tempal-item-no-chikara")).expect(1).mount(&server).await;
        let ids = |id: u64, mal: Option<u64>| {
            Mock::given(method("POST"))
                .and(body_partial_json(json!({"variables": {"id": id}})))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {"Media": {"id": id, "idMal": mal}}})))
        };
        ids(212888, Some(64340)).expect(1).mount(&server).await;
        ids(5, None).expect(1).mount(&server).await;
        let app = trackers::AppInfo::new("kuragari-test", "1.0");
        let simkl = simkl::Client::with_options("id", simkl::Grant::legacy("token"), &server.uri(), app.clone());
        let anilist = anilist::Client::with_options("a.b.c", &server.uri(), app);
        let find = |id| on_simkl(&simkl, Some(&anilist), id);
        assert_eq!(find(212888).await.unwrap(), Some((Catalog::Anime, 3140896)));
        assert_eq!(find(207329).await.unwrap(), Some((Catalog::Anime, 3012964)), "AniList isn't asked");
        assert_eq!(find(5).await.unwrap(), None);
        assert_eq!(find(6).await.unwrap_err().0, Service::AniList, "it is the one to blame");
        assert_eq!(on_simkl(&simkl, None, 212888).await.unwrap(), None, "signed out of AniList");
    }

    #[test]
    fn a_correction_goes_before_the_id_simkl_names() {
        let mut fixes = Fixes::default();
        fixes.set_anilist("show", 1, Some(pick(2)), None);
        fixes.set_simkl("show", 1, Some(SimklChoice { choice: pick(20), seasonal: true }));
        let on_anilist = HashSet::from([1, 2]);
        // 10 names the entry that 20 was corrected to, and comes first.
        let on_simkl = [anime(10, Some(2)), anime(20, Some(1))];
        assert_eq!(linked(&fixes, &on_anilist, &on_simkl), HashMap::from([(20, 2)]));
    }

    #[tokio::test]
    async fn simkls_list_gets_the_anilist_ids_it_lacks() {
        let item = |id: u64, catalog, anilist, mal| {
            let ids = trackers::Ids { anilist, mal, ..trackers::Ids::default() };
            serde_json::from_value::<ListItem>(json!({
                "id": id, "catalog": catalog, "list": simkl::ListName::PlanToWatch, "title": "", "ids": ids, "watched": 0, "total": 0, "not_aired": 0
            }))
            .unwrap()
        };
        let mut items = [
            item(1, Catalog::Anime, None, Some(64340)),
            item(2, Catalog::Anime, Some(7), Some(8)),
            item(3, Catalog::Anime, None, None),
            item(4, Catalog::Tv, None, Some(9)),
            item(5, Catalog::Anime, None, Some(10)),
        ];
        assert_eq!(unnamed(&items).collect::<Vec<_>>(), [64340, 10]);
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"variables": {"ids": [10, 64340]}})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {"Page": {"media": [{"id": 212888, "idMal": 64340}]}}})))
            .expect(1)
            .mount(&server)
            .await;
        let anilist = anilist::Client::with_options("a.b.c", &server.uri(), trackers::AppInfo::new("kuragari-test", "1.0"));
        let mut known = HashMap::new();
        let mut again = items.clone();
        name_all(Some(&anilist), &mut items, &mut known).await;
        assert_eq!(items.map(|i| i.ids.anilist), [Some(212888), Some(7), None, None, None]);
        assert_eq!(known, HashMap::from([(64340, Some(212888)), (10, None)]));
        // Read again: what AniList said is kept, also that it has no such anime.
        name_all(Some(&anilist), &mut again, &mut known).await;
        assert_eq!(again[0].ids.anilist, Some(212888));
    }

    #[test]
    fn two_titles_never_share_an_entry() {
        let on_simkl = [anime(10, Some(1)), anime(11, Some(1))];
        assert_eq!(linked(&Fixes::default(), &HashSet::from([1]), &on_simkl), HashMap::from([(10, 1)]));
    }
}
