//! The AniList and Simkl matches corrected by hand ("Fix match" on the
//! details page).
//!
//! A correction belongs to a library movie or series and wins over every
//! automatic match: status, watched updates, ratings and the library lookups
//! of AniList entries all ask here first. AniList, and anime on Simkl, have
//! one entry per season, so those are kept by season; anything else on Simkl
//! is one entry for the whole title.

use std::collections::{BTreeMap, HashMap};
use std::sync::RwLock;

use jellyfin::{Item, ItemKind};
use serde::{Deserialize, Serialize};

const KEY: &str = "tracker.matches";

/// A title picked on AniList or Simkl.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub id: u64,
    pub title: String,
    /// "TV · 2024 · 12 episodes", for showing the match again.
    #[serde(default)]
    pub note: String,
    /// Added to the library's episode number to get the entry's.
    #[serde(default)]
    pub offset: i32,
    /// How many episodes the entry has, when that is known.
    #[serde(default)]
    pub episodes: Option<u32>,
}

impl Pick {
    /// The entry's episode for library episode `n`; `None` before its first
    /// or past its last.
    pub fn episode(&self, n: u32) -> Option<u32> {
        u32::try_from(i64::from(n) + i64::from(self.offset))
            .ok()
            .filter(|e| *e > 0 && self.episodes.is_none_or(|total| *e <= total))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Don't send anything for it.
    Skip,
    Use(Pick),
}

/// One title's corrections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct TitleFix {
    /// By season; a movie is season 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    anilist: BTreeMap<u32, Choice>,
    /// The AniList entries those replaced, by season.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    anilist_wrong: BTreeMap<u32, u64>,
    /// Simkl anime entries, by season.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    simkl_seasons: BTreeMap<u32, Choice>,
    /// The whole title on Simkl.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    simkl: Option<Choice>,
    /// A film's [`film_key`]: its id changes when its file is replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    film: Option<String>,
}

/// What a film on `server` is known by whatever its file: its TMDB or IMDb
/// id. The server is part of it, as another one doesn't know this one's ids:
/// there a film would look gone.
fn film_key(server: &str, item: &Item) -> Option<String> {
    if item.kind != ItemKind::Movie {
        return None;
    }
    ["Tmdb", "Imdb"].into_iter().find_map(|p| Some(format!("{server}/{p}:{}", item.provider_id(p).filter(|id| !id.is_empty())?)))
}

#[derive(Debug, PartialEq)]
enum FilmNews {
    /// It is corrected, but couldn't be recognised under another id yet.
    Unnamed,
    /// It isn't corrected, but the same film with these ids is: other copies,
    /// or this one before its file was replaced.
    Others(Vec<String>),
}

impl TitleFix {
    fn is_empty(&self) -> bool {
        self.anilist.is_empty() && self.simkl_seasons.is_empty() && self.simkl.is_none()
    }
}

/// A correction on Simkl and what it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimklChoice {
    pub choice: Choice,
    /// It is an anime entry standing for one season.
    pub seasonal: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fixes(HashMap<String, TitleFix>);

impl Fixes {
    pub fn anilist(&self, id: &str, season: u32) -> Option<Choice> {
        self.0.get(id)?.anilist.get(&season).cloned()
    }

    /// It was matched to an entry on AniList, which only has anime.
    pub fn is_anime(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|t| t.anilist.values().any(|c| matches!(c, Choice::Use(_))))
    }

    /// All of the title `id`, by season.
    pub(crate) fn anilist_of(&self, id: &str) -> BTreeMap<u32, Choice> {
        self.0.get(id).map(|t| t.anilist.clone()).unwrap_or_default()
    }

    pub fn simkl(&self, id: &str, season: u32) -> Option<SimklChoice> {
        let t = self.0.get(id)?;
        if let Some(choice) = t.simkl_seasons.get(&season) {
            return Some(SimklChoice { choice: choice.clone(), seasonal: true });
        }
        t.simkl.clone().map(|choice| SimklChoice { choice, seasonal: false })
    }

    /// Some season of the title has a Simkl entry of its own.
    pub fn simkl_by_season(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|t| !t.simkl_seasons.is_empty())
    }

    /// Sets or (with `None`) forgets the AniList correction of one season.
    /// `automatic`: the entry it is matched to without one, if known.
    pub fn set_anilist(&mut self, id: &str, season: u32, choice: Option<Choice>, automatic: Option<u64>) {
        let t = self.0.entry(id.to_owned()).or_default();
        // Corrected again, the automatic match isn't looked up anew.
        let automatic = automatic.or_else(|| t.anilist_wrong.get(&season).copied());
        let wrong = automatic.filter(|auto| match &choice {
            Some(Choice::Use(p)) => p.id != *auto,
            Some(Choice::Skip) => true,
            None => false,
        });
        match wrong {
            Some(auto) => t.anilist_wrong.insert(season, auto),
            None => t.anilist_wrong.remove(&season),
        };
        match choice {
            Some(c) => t.anilist.insert(season, c),
            None => t.anilist.remove(&season),
        };
        self.tidy(id);
    }

    /// The AniList entry `season` is matched to without its correction, if
    /// that is known and another one.
    pub fn replaced(&self, id: &str, season: u32) -> Option<u64> {
        self.0.get(id)?.anilist_wrong.get(&season).copied()
    }

    /// The automatic match became known after `season` was corrected.
    pub fn note_automatic(&mut self, id: &str, season: u32, automatic: u64) {
        if let Some(choice) = self.anilist(id, season) {
            self.set_anilist(id, season, Some(choice), Some(automatic));
        }
    }

    /// Sets the Simkl correction. One for the whole title replaces those of
    /// its seasons; `None` forgets what `season` goes by now: its own entry,
    /// or else the one for the whole title.
    pub fn set_simkl(&mut self, id: &str, season: u32, choice: Option<SimklChoice>) {
        let t = self.0.entry(id.to_owned()).or_default();
        match choice {
            Some(SimklChoice { choice, seasonal: true }) => {
                t.simkl_seasons.insert(season, choice);
            }
            Some(SimklChoice { choice, seasonal: false }) => {
                t.simkl_seasons.clear();
                t.simkl = Some(choice);
            }
            None => {
                if t.simkl_seasons.remove(&season).is_none() {
                    t.simkl = None;
                }
            }
        }
        self.tidy(id);
    }

    /// What is new about film `item`, going by its [`film_key`].
    fn film_news(&self, server: &str, item: &Item) -> Option<FilmNews> {
        let key = film_key(server, item)?;
        match self.0.get(&item.id) {
            Some(t) => (t.film.as_ref() != Some(&key)).then_some(FilmNews::Unnamed),
            None => {
                let same = self.0.iter().filter(|(_, t)| t.film.as_ref() == Some(&key));
                let ids: Vec<String> = same.map(|(id, _)| id.clone()).collect();
                (!ids.is_empty()).then_some(FilmNews::Others(ids))
            }
        }
    }

    /// Notes what a corrected film can be recognised by.
    pub fn name_film(&mut self, server: &str, item: &Item) {
        if let Some(t) = self.0.get_mut(&item.id) {
            t.film = film_key(server, item);
        }
    }

    /// The correction of a film that had id `before` is `item`'s now.
    fn move_film(&mut self, before: &str, item: &Item) {
        if !self.0.contains_key(&item.id)
            && let Some(fix) = self.0.remove(before)
        {
            self.0.insert(item.id.clone(), fix);
        }
    }

    fn tidy(&mut self, id: &str) {
        if self.0.get(id).is_some_and(TitleFix::is_empty) {
            self.0.remove(id);
        }
    }

    /// The titles (and their season) corrected to AniList entry `anilist`.
    pub fn titles_for(&self, anilist: u64) -> Vec<(&str, u32)> {
        let mut out: Vec<(&str, u32)> = self
            .0
            .iter()
            .flat_map(|(id, t)| {
                t.anilist
                    .iter()
                    .filter(|(_, c)| matches!(c, Choice::Use(p) if p.id == anilist))
                    .map(|(season, _)| (id.as_str(), *season))
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The titles (and their season, 0 for a whole title) corrected to Simkl
    /// entry `simkl`.
    pub fn titles_for_simkl(&self, simkl: u64) -> Vec<(&str, u32)> {
        let uses = |c: &Choice| matches!(c, Choice::Use(p) if p.id == simkl);
        let mut out: Vec<(&str, u32)> = self
            .0
            .iter()
            .flat_map(|(id, t)| {
                let whole = t.simkl.iter().filter(|c| uses(c)).map(|_| 0);
                let seasons = t.simkl_seasons.iter().filter(|(_, c)| uses(c)).map(|(season, _)| *season);
                whole.chain(seasons).map(|season| (id.as_str(), season))
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The Simkl entry a title is corrected to that is also corrected to
    /// AniList entry `anilist`, and whether it is for more than that.
    pub fn simkl_for_anilist(&self, anilist: u64, movie: bool) -> Option<(u64, bool)> {
        self.titles_for(anilist).into_iter().find_map(|(id, season)| {
            let fix = self.simkl(id, season)?;
            // A correction of the whole show isn't about its specials.
            if !fix.seasonal && season == 0 && !movie {
                return None;
            }
            match fix.choice {
                Choice::Use(p) => Some((p.id, !fix.seasonal && season > 1)),
                Choice::Skip => None,
            }
        })
    }

    /// The other way round. Of a show corrected as a whole its first season is
    /// meant.
    pub fn anilist_for_simkl(&self, simkl: u64, movie: bool) -> Option<u64> {
        self.titles_for_simkl(simkl).into_iter().find_map(|(id, season)| {
            let whole = season == 0 && !movie && !self.simkl_by_season(id);
            match self.anilist(id, if whole { 1 } else { season })? {
                Choice::Use(p) => Some(p.id),
                Choice::Skip => None,
            }
        })
    }

    /// AniList entry `anilist` was title `id`'s automatic match (for
    /// `season`, when that is known) and the user replaced it. Other entries
    /// of the title, such as a season's second half, still belong to it.
    pub fn ruled_out(&self, id: &str, season: Option<u32>, anilist: u64) -> bool {
        self.0
            .get(id)
            .is_some_and(|t| t.anilist_wrong.iter().any(|(s, a)| *a == anilist && season.is_none_or(|n| n == *s)))
    }
}

/// The title and season `item` (a movie or an episode) is corrected under.
pub fn place(item: &Item, series: Option<&Item>) -> Option<(String, u32)> {
    match item.kind {
        ItemKind::Movie => Some((item.id.clone(), 0)),
        ItemKind::Episode => {
            let id = series.map(|s| s.id.clone()).or_else(|| item.series_id.clone())?;
            let season = item.parent_index_number.and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
            Some((id, season))
        }
        _ => None,
    }
    .filter(|(id, _)| !id.is_empty())
}

// ----- The saved ones --------------------------------------------------------------

static FIXES: RwLock<Option<Fixes>> = RwLock::new(None);

/// Reads the corrections saved in `store`.
pub fn init(store: &store::Store) {
    let saved = store.get::<Fixes>(KEY).unwrap_or_else(|e| {
        log::warn!("couldn't read the corrected matches: {e}");
        None
    });
    if let Ok(mut g) = FIXES.write() {
        *g = Some(saved.unwrap_or_default());
    }
}

/// Runs `f` on the corrections.
pub fn with<R>(f: impl FnOnce(&Fixes) -> R) -> R {
    match FIXES.read() {
        Ok(g) => match g.as_ref() {
            Some(fixes) => f(fixes),
            None => f(&Fixes::default()),
        },
        Err(_) => f(&Fixes::default()),
    }
}

/// Film `item` was seen on the server. A correction follows it to a new id,
/// once the old one is gone: another copy keeps its own.
pub async fn film_seen(store: &store::Store, jf: &jellyfin::Client, item: &Item) {
    let Some(server) = jf.session().map(|s| s.server_id) else { return };
    let changed = match with(|f| f.film_news(&server, item)) {
        None => return,
        Some(FilmNews::Unnamed) => change(store, |f| f.name_film(&server, item)),
        Some(FilmNews::Others(ids)) => {
            let mut gone = None;
            for id in ids {
                if matches!(jf.item(&id).await, Err(jellyfin::Error::NotFound(_))) {
                    gone = Some(id);
                    break;
                }
            }
            let Some(id) = gone else { return };
            change(store, |f| f.move_film(&id, item))
        }
    };
    if let Err(e) = changed {
        log::warn!("couldn't move the corrected match of {}: {e}", item.name);
    }
}

/// Changes the corrections; they are only in effect once saved.
pub fn change(store: &store::Store, f: impl FnOnce(&mut Fixes)) -> anyhow::Result<()> {
    let mut g = FIXES.write().map_err(|_| anyhow::anyhow!("the corrected matches can't be changed"))?;
    let mut next = g.clone().unwrap_or_default();
    f(&mut next);
    store.set(KEY, &next)?;
    *g = Some(next);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(id: u64, offset: i32) -> Choice {
        Choice::Use(Pick { id, title: format!("T{id}"), note: String::new(), offset, episodes: None })
    }

    /// A signed-in client for a mock server.
    fn client(srv: &wiremock::MockServer) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        jellyfin::Client::new(&srv.uri(), device).unwrap().with_session(jellyfin::Session {
            access_token: "t".into(),
            user_id: "u".into(),
            user_name: "u".into(),
            server_id: "s".into(),
        })
    }

    #[test]
    fn episodes_shift() {
        let Choice::Use(p) = pick(1, -12) else { unreachable!() };
        assert_eq!(p.episode(13), Some(1));
        assert_eq!(p.episode(12), None);
        let long = Pick { offset: 61, episodes: Some(63), ..p };
        assert_eq!((long.episode(1), long.episode(2), long.episode(3)), (Some(62), Some(63), None));
    }

    #[test]
    fn a_title_is_corrected_under_its_show_and_season() {
        let film = Item { id: "m".into(), kind: ItemKind::Movie, ..Default::default() };
        let show = Item { id: "s".into(), kind: ItemKind::Series, ..Default::default() };
        let ep = Item { id: "e".into(), kind: ItemKind::Episode, series_id: Some("s2".into()), parent_index_number: Some(3), ..Default::default() };
        let under = |id: &str, season| Some((id.to_owned(), season));
        assert_eq!(place(&film, None), under("m", 0));
        assert_eq!((place(&ep, Some(&show)), place(&ep, None)), (under("s", 3), under("s2", 3)));
        assert_eq!(place(&Item { parent_index_number: None, ..ep.clone() }, None), under("s2", 1));
        assert_eq!(place(&Item { series_id: None, ..ep.clone() }, None), None);
        assert_eq!(place(&Item { series_id: Some(String::new()), ..ep }, None), None);
        assert_eq!((place(&show, None), place(&Item { id: String::new(), ..film }, None)), (None, None));
    }

    #[test]
    fn anilist_is_by_season() {
        let mut f = Fixes::default();
        f.set_anilist("s", 2, Some(pick(20, 0)), Some(19));
        f.set_anilist("s", 3, Some(Choice::Skip), Some(30));
        assert_eq!(f.anilist("s", 2), Some(pick(20, 0)));
        assert_eq!(f.anilist("s", 1), None);
        assert_eq!(f.titles_for(20), vec![("s", 2)]);
        assert!(f.ruled_out("s", Some(2), 19) && f.ruled_out("s", None, 19) && !f.ruled_out("s", Some(1), 19));
        assert!(!f.ruled_out("s", Some(2), 21), "the season's second half");
        assert!(f.ruled_out("s", Some(3), 30));
        // Picked again, the automatic match is still known to be wrong.
        f.set_anilist("s", 2, Some(pick(22, 0)), None);
        assert!(f.ruled_out("s", Some(2), 19) && !f.ruled_out("s", Some(2), 20));
        assert_eq!(f.replaced("s", 2), Some(19));
        // Confirming the automatic match rules nothing out.
        f.set_anilist("s", 2, Some(pick(19, 0)), None);
        assert!(!f.ruled_out("s", Some(2), 19));
        // Found out after the correction.
        f.set_anilist("s", 2, Some(pick(20, 0)), None);
        f.note_automatic("s", 2, 18);
        assert!(f.ruled_out("s", Some(2), 18));
        f.set_anilist("s", 2, None, None);
        f.note_automatic("s", 2, 18);
        f.set_anilist("s", 3, None, None);
        assert_eq!(f, Fixes::default());
    }

    #[test]
    fn a_film_keeps_its_correction_when_its_file_is_replaced() {
        let film = |id: &str, tmdb: &str| {
            let ids = [("Tmdb".to_string(), tmdb.to_string())].into_iter().collect();
            Item { id: id.into(), kind: ItemKind::Movie, provider_ids: ids, ..Default::default() }
        };
        let mut f = Fixes::default();
        let (old, new) = (film("old", "603"), film("new", "603"));
        // Saved by an older version, then seen on the server.
        f.set_anilist("old", 0, Some(Choice::Skip), Some(3));
        assert_eq!((f.film_news("s", &old), f.film_news("s", &new)), (Some(FilmNews::Unnamed), None));
        f.name_film("s", &old);
        assert_eq!((f.film_news("s", &old), f.film_news("s", &film("other", "604"))), (None, None));
        assert_eq!(f.film_news("s", &new), Some(FilmNews::Others(vec!["old".into()])));
        // The same film on another server is no news of this one.
        assert_eq!(f.film_news("t", &new), None);
        f.move_film("old", &new);
        assert_eq!((f.anilist("new", 0), f.anilist("old", 0), f.replaced("new", 0)), (Some(Choice::Skip), None, Some(3)));
        assert_eq!(f.film_news("s", &new), None);
        f.set_anilist("new", 0, None, None);
        assert_eq!(f, Fixes::default());
    }

    /// Two corrected copies: the one whose file is gone gives up its own.
    #[tokio::test]
    async fn only_a_film_that_is_gone_gives_up_its_correction() {
        use wiremock::matchers::path_regex;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let film = |id: &str| {
            let ids = [("Tmdb".to_string(), "42".to_string())].into_iter().collect();
            Item { id: id.into(), kind: ItemKind::Movie, provider_ids: ids, ..Default::default() }
        };
        Mock::given(path_regex("copy|new")).respond_with(ResponseTemplate::new(200).set_body_json(film("copy"))).mount(&srv).await;
        let jf = client(&srv);
        let server = jf.session().unwrap().server_id;
        let store = store::Store::open_in_memory().unwrap();
        change(&store, |f| {
            for id in ["copy", "gone"] {
                f.set_anilist(id, 0, Some(if id == "gone" { pick(9, 0) } else { Choice::Skip }), None);
                f.name_film(&server, &film(id));
            }
        })
        .unwrap();
        film_seen(&store, &jf, &film("new")).await;
        assert_eq!(with(|f| (f.anilist("new", 0), f.anilist("gone", 0))), (Some(pick(9, 0)), None));
        film_seen(&store, &jf, &film("third")).await;
        assert_eq!(with(|f| (f.anilist("third", 0), f.anilist("copy", 0))), (None, Some(Choice::Skip)));
        change(&store, |f| ["copy", "new"].iter().for_each(|id| f.set_anilist(id, 0, None, None))).unwrap();
    }

    #[test]
    fn simkl_season_wins_over_the_whole_show() {
        let whole = |c| SimklChoice { choice: c, seasonal: false };
        let season = |c| SimklChoice { choice: c, seasonal: true };
        let mut f = Fixes::default();
        f.set_simkl("s", 1, Some(whole(pick(1, 0))));
        f.set_simkl("s", 2, Some(season(pick(2, 0))));
        assert_eq!(f.simkl("s", 1), Some(whole(pick(1, 0))));
        assert_eq!(f.simkl("s", 2), Some(season(pick(2, 0))));
        assert!(f.simkl_by_season("s"));
        // Forgetting the season's own keeps the whole show's.
        f.set_simkl("s", 2, None);
        assert_eq!(f.simkl("s", 2), Some(whole(pick(1, 0))));
        f.set_simkl("s", 2, Some(season(pick(2, 0))));
        // A new one for the whole show replaces the season's.
        f.set_simkl("s", 1, Some(whole(Choice::Skip)));
        assert_eq!(f.simkl("s", 2), Some(whole(Choice::Skip)));
        f.set_simkl("s", 2, None);
        assert_eq!(f, Fixes::default());
    }

    #[test]
    fn saved_and_read_back() {
        let store = store::Store::open_in_memory().unwrap();
        let mut f = Fixes::default();
        f.set_anilist("m", 0, Some(pick(7, 3)), Some(6));
        f.set_simkl("m", 0, Some(SimklChoice { choice: Choice::Skip, seasonal: false }));
        store.set(KEY, &f).unwrap();
        assert_eq!(store.get::<Fixes>(KEY).unwrap(), Some(f));
    }

    fn simkl(choice: Choice, seasonal: bool) -> Option<SimklChoice> {
        Some(SimklChoice { choice, seasonal })
    }

    #[test]
    fn a_correction_of_a_season_leads_both_ways() {
        let mut f = Fixes::default();
        f.set_anilist("show", 2, Some(pick(20, 0)), None);
        f.set_simkl("show", 2, simkl(pick(200, 0), true));
        assert_eq!((f.simkl_for_anilist(20, false), f.anilist_for_simkl(200, false)), (Some((200, false)), Some(20)));
        assert_eq!((f.simkl_for_anilist(21, false), f.anilist_for_simkl(201, false)), (None, None));
        // Corrected on one service only: the other's own id counts.
        f.set_anilist("other", 1, Some(pick(30, 0)), None);
        assert_eq!(f.simkl_for_anilist(30, false), None);
        f.set_simkl("other", 1, simkl(Choice::Skip, false));
        assert_eq!(f.simkl_for_anilist(30, false), None, "not tracked there");
    }

    #[test]
    fn a_whole_show_is_its_first_season_and_not_its_specials() {
        let mut f = Fixes::default();
        f.set_anilist("show", 0, Some(pick(25, 0)), None);
        f.set_anilist("show", 1, Some(pick(20, 0)), None);
        f.set_anilist("show", 2, Some(pick(22, 0)), None);
        f.set_simkl("show", 1, simkl(pick(200, 0), false));
        assert_eq!(f.anilist_for_simkl(200, false), Some(20));
        assert_eq!((f.simkl_for_anilist(20, false), f.simkl_for_anilist(22, false), f.simkl_for_anilist(25, false)), (Some((200, false)), Some((200, true)), None));
        // A film is kept as season 0 too.
        f.set_anilist("film", 0, Some(pick(40, 0)), None);
        f.set_simkl("film", 0, simkl(pick(400, 0), false));
        assert_eq!((f.simkl_for_anilist(40, true), f.anilist_for_simkl(400, true)), (Some((400, false)), Some(40)));
    }
}
