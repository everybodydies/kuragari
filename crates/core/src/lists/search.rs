//! AniList's and Simkl's titles in Search: how far each service's answer is,
//! and what of them shows. They are asked once the typing rests. The user has
//! both in one section, where an anime that both know shows once, or each in
//! its own ([`Search::split`]), which shows all it finds.
//!
//! What the library has shows here too and says so: left out, a title that is
//! matched to the wrong one there would be nowhere. One in the row of the
//! user's own lists, or to request, isn't here again.

use std::collections::HashSet;

use trackers::anilist::{self, Browse, BrowseSort};
use trackers::simkl::{self, Catalog};

use super::picks::{Matcher, Pick};
use super::{ANILIST_NOT_CONNECTED, EntryId, Row, SIMKL_NOT_CONNECTED, Target, is_entry, is_movie, names, scores, tracker_error};
use crate::again::{Again, Passes, said};
use crate::away::says_away;
use crate::my_list::AnimeOn;
use crate::title_search::{Answer, Answering, Match, Said, best, both, fold, missing_note, simkl_anime};
use crate::tracking::{self, Service};

/// AniList's titles per page.
const PER_PAGE: u32 = 40;
/// Pages read for one, while none of their titles is to show.
pub const SKIPPED: u32 = 3;

const SERVICES: [Service; 2] = [Service::AniList, Service::Simkl];

/// Where `service` is in [`Search::halves`].
pub fn at(service: Service) -> usize {
    match service {
        Service::AniList | Service::MyAnimeList => 0,
        Service::Simkl => 1,
    }
}

/// What Search shows to request, and what the filters let through.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Beside {
    /// The films and shows there are to request, if that section is above.
    /// Simkl often names a title only by its own id, so these go by name.
    pub titles: Vec<Known>,
    /// What the library has is filtered out.
    pub no_library: bool,
    /// Films, or shows, are filtered out.
    pub no_movies: bool,
    pub no_shows: bool,
}

/// A film or show to request.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    /// As [`fold`] has it.
    pub title: String,
    /// None when Seerr doesn't say: the name has to do then.
    pub year: Option<i32>,
    pub movie: bool,
    pub tmdb: Option<i32>,
}

impl Known {
    fn is(&self, p: &Pick) -> bool {
        // An anime there is by the season, and the title to request is the
        // whole show.
        let anime = matches!(p.entry, EntryId::AniList(_) | EntryId::Simkl(Catalog::Anime, _));
        if anime || self.movie != p.movie {
            return false;
        }
        if let (Some(a), Target::Tmdb { id, .. }) = (self.tmdb, &p.target) {
            return a == *id;
        }
        self.year.is_none_or(|y| p.year == Some(y)) && !self.title.is_empty() && self.title == fold(&p.title)
    }
}

impl Beside {
    fn has(&self, p: &Pick) -> bool {
        self.titles.iter().any(|t| t.is(p))
    }

    fn lets(&self, p: &Pick) -> bool {
        !(if p.movie { self.no_movies } else { self.no_shows } || self.no_library && p.hit.is_some())
    }
}

/// A search as far as it is.
pub struct Search {
    /// What is searched for, trimmed.
    pub text: String,
    /// It is of one service, and the other has a section of its own.
    pub split: bool,
    /// The titles in the row of the user's own, and whose lists they are from.
    pub own: Vec<Row>,
    pub from: Vec<Service>,
    pub beside: Beside,
    /// What `picks` answer; empty while there is no answer to show.
    pub shown: String,
    pub picks: Vec<Pick>,
    /// By [`at`].
    pub halves: [Half; 2],
    /// Pages in a row that had nothing to show.
    pub skipped: u32,
    /// Some of `picks` couldn't be looked up in the library, and may be later.
    pub unmatched: Option<Again>,
    /// `picks`, or the ones on their way, are matched or picked in another way
    /// than they would be now.
    pub stale: bool,
}

/// How far one service's answer is.
#[derive(Debug, Clone, PartialEq)]
pub struct Half {
    pub said: Said,
    pub page: u32,
    pub more: bool,
    /// Why it, or its next page, isn't there.
    pub error: String,
    /// `page` failed, and may be there later.
    pub missed: Option<Again>,
}

/// Why a service didn't answer, and whether that can pass.
pub type Failure = (String, Option<Again>);

impl Half {
    pub const fn new(said: Said) -> Half {
        Half { said, page: 0, more: false, error: String::new(), missed: None }
    }
}

impl Search {
    pub const fn new() -> Search {
        Search { text: String::new(), split: false, own: Vec::new(), from: Vec::new(), beside: Beside { titles: Vec::new(), no_library: false, no_movies: false, no_shows: false }, shown: String::new(), picks: Vec::new(), halves: [Half::new(Said::NotAsked), Half::new(Said::NotAsked)], skipped: 0, unmatched: None, stale: false }
    }

    /// Whether everything asked for `text` is there.
    pub fn answered(&self) -> bool {
        !self.stale && self.shown == self.text && self.halves.iter().all(|h| h.said != Said::NotYet)
    }

    /// The titles for the grid.
    pub fn visible(&self, on: AnimeOn) -> impl Iterator<Item = &Pick> {
        let simkl_anime = if self.split { on.on_simkl() } else { simkl_anime(on, self.halves[at(Service::AniList)].said) };
        let mut seen = HashSet::new();
        let own = |p: &Pick| {
            let anilist = p.ids.anilist.filter(|_| is_simkl_anime(p.entry)).map(EntryId::AniList);
            self.own.iter().any(|r| is_entry(r, p.entry) || anilist.is_some_and(|a| is_entry(r, a)))
        };
        self.picks.iter().filter(move |p| (simkl_anime || !is_simkl_anime(p.entry)) && !own(p) && self.beside.lets(p) && !self.beside.has(p) && seen.insert(p.entry))
    }

    /// Whether the grid has the film or show `known` as one to request. Not
    /// while its titles answer another search. A title of the library can lack
    /// seasons, or be matched wrong, and Seerr's card still has to be there.
    pub fn has(&self, on: AnimeOn, known: &Known) -> bool {
        self.shown == self.text && self.visible(on).any(|p| p.hit.is_none() && known.is(p))
    }

    /// Whether the filters or the other sections leave nothing of what is
    /// there, while there are more pages.
    pub fn wants_more(&self, on: AnimeOn) -> bool {
        self.answered() && self.halves.iter().any(|h| h.more) && self.visible(on).next().is_none()
    }

    /// Takes in one service's answer to the first or next page. Its titles are
    /// left to the caller.
    pub fn take(&mut self, service: Service, page: u32, answer: Result<(usize, bool), Failure>) {
        let half = &mut self.halves[at(service)];
        half.page = page;
        half.missed = None;
        match answer {
            Ok((found, more)) => {
                if page == 1 {
                    half.said = if found == 0 { Said::Nothing } else { Said::Found };
                }
                half.more = more;
                half.error = String::new();
            }
            Err((e, missed)) => {
                if page == 1 {
                    half.said = Said::Failed;
                }
                half.more = false;
                half.error = said(&e, missed);
                half.missed = missed;
            }
        }
    }

    /// The pages to ask for again, and how long to wait.
    pub fn missed(&self) -> (Vec<(Service, u32)>, Option<Again>) {
        let halves = || SERVICES.into_iter().map(|s| (s, &self.halves[at(s)])).filter(|(_, h)| h.missed.is_some());
        (halves().map(|(s, h)| (s, h.page)).collect(), halves().filter_map(|(_, h)| h.missed).reduce(Again::and))
    }

    /// The services that nothing is there of, as they failed. One that only
    /// has no further page isn't among them.
    pub fn silent(&self) -> Vec<Service> {
        SERVICES.into_iter().filter(|s| self.halves[at(*s)].said == Said::Failed).collect()
    }

    /// Whether all of those can't be reached.
    pub fn is_away(&self) -> bool {
        let silent = self.silent();
        !silent.is_empty() && silent.into_iter().all(|s| says_away(s.name(), &self.halves[at(s)].error))
    }

    /// The error in place of the grid, or the line over it.
    pub fn trouble(&self) -> (String, String) {
        let asked = || SERVICES.into_iter().map(|s| (s, &self.halves[at(s)])).filter(|(_, h)| h.said != Said::NotAsked);
        if asked().all(|(_, h)| h.said == Said::Failed) {
            return (asked().map(|(_, h)| h.error.as_str()).collect::<Vec<_>>().join(" "), String::new());
        }
        let note = |(s, h): (Service, &Half)| match h.said {
            Said::Failed => missing_note(s, &h.error),
            _ => format!("Couldn't load more from {}. {}", s.name(), h.error),
        };
        (String::new(), asked().filter(|(_, h)| !h.error.is_empty()).map(note).collect::<Vec<_>>().join(" "))
    }
}

pub fn is_simkl_anime(entry: EntryId) -> bool {
    matches!(entry, EntryId::Simkl(Catalog::Anime, _))
}

/// Titles as a service gives them, and whether there are more.
pub enum Titles {
    AniList(Vec<anilist::Found>),
    Simkl(Vec<(Catalog, simkl::Found)>),
}
pub type Read = Result<(Titles, bool), Failure>;

async fn read(service: Service, text: String, page: u32, device: String) -> Read {
    match service {
        Service::AniList | Service::MyAnimeList => {
            let anilist = tracking::anilist_client().ok_or((ANILIST_NOT_CONNECTED.to_owned(), None))?;
            let query = Browse { search: text, sort: BrowseSort::Match, descending: true, ..Browse::default() };
            let found = anilist.browse(&query, page, PER_PAGE).await.map_err(|e| (tracker_error(service, &e, &device), e.again()))?;
            Ok((Titles::AniList(found.found), found.has_more))
        }
        Service::Simkl => {
            let simkl = tracking::simkl_client().ok_or((SIMKL_NOT_CONNECTED.to_owned(), None))?;
            let (found, more) = simkl.search_all(&text, page).await.map_err(|e| (tracker_error(service, &e, &device), e.again()))?;
            Ok((Titles::Simkl(found), more))
        }
    }
}

/// What a card's line starts with: here every kind is among the others.
fn lead(catalog: Catalog, movie: bool) -> Option<String> {
    let name = match catalog {
        Catalog::Movie => "Movie",
        Catalog::Tv => "Series",
        Catalog::Anime if movie => "Anime movie",
        Catalog::Anime => "Anime",
    };
    Some(name.to_owned())
}

/// The titles with how well each matches `text`.
pub fn picks_of(store: &store::Store, matcher: &Matcher, titles: Titles, text: &str) -> Vec<(Option<Match>, Pick)> {
    let query = fold(text);
    match titles {
        Titles::AniList(found) => found
            .into_iter()
            .map(|f| {
                let rank = best(names(&f.media.title), &query);
                let lead = lead(Catalog::Anime, f.media.is_movie());
                (rank, matcher.pick(f, lead))
            })
            .collect(),
        Titles::Simkl(found) => found
            .into_iter()
            .map(|(catalog, f)| {
                let rank = best([f.title.as_str()], &query);
                let known = scores::page(store, &EntryId::Simkl(catalog, f.id).card_id());
                let lead = lead(catalog, is_movie(catalog, f.anime_type.as_deref()));
                (rank, matcher.simkl(catalog, f, known, lead))
            })
            .collect(),
    }
}

/// The answers that are there, and the one still on its way.
pub type Answers = (Vec<(Service, Read)>, Option<(Service, Answering<Read>)>);

/// Asks the services for these pages of the titles that match `text`.
pub async fn ask(text: &str, pages: &[(Service, u32)], device: &str) -> Answers {
    let asked = |(service, page): (Service, u32)| -> Answering<Read> { Box::pin(read(service, text.to_owned(), page, device.to_owned())) };
    match *pages {
        [a, b] => {
            let (mut here, mut late) = (Vec::new(), None);
            let (x, y) = both(asked(a), asked(b)).await;
            for (service, answer) in [(a.0, x), (b.0, y)] {
                match answer {
                    Answer::Here(read) => here.push((service, read)),
                    Answer::Late(rest) => late = Some((service, rest)),
                }
            }
            (here, late)
        }
        [one] => (vec![(one.0, asked(one).await)], None),
        _ => Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use crate::lists::tests::row;
    use trackers::anilist::ListMedia;

    use super::*;
    use crate::lists::{LibHit, LibraryIndex};
    use crate::lists::Bucket;
    use crate::lists::picks::pick_of;
    use std::collections::HashMap;

    fn listed(entry: EntryId, title: &str, bucket: Bucket) -> Row {
        Row { entry, title: title.into(), ..row(bucket) }
    }

    fn pick(entry: EntryId) -> Pick {
        let media = ListMedia { id: 1, ..Default::default() };
        let found = trackers::anilist::Found { media, media_list_entry: None, is_adult: false };
        Pick { entry, ..pick_of(found, None, &HashMap::new(), &LibraryIndex::default(), None, |_| false) }
    }

    const FILM: EntryId = EntryId::Simkl(Catalog::Movie, 5);
    const ANIME: EntryId = EntryId::Simkl(Catalog::Anime, 10);

    fn visible(s: &Search) -> Vec<EntryId> {
        s.visible(AnimeOn::TOGETHER).map(|p| p.entry).collect()
    }

    #[test]
    fn titles_picked_the_old_way_are_no_answer() {
        let mut s = Search { text: "dusk".into(), shown: "dusk".into(), ..Search::new() };
        assert!(s.answered());
        s.stale = true;
        assert!(!s.answered());
    }

    #[test]
    fn a_title_of_the_users_own_is_not_in_the_grid_again() {
        let both = Row { simkl: Some(10), ..listed(EntryId::AniList(1), "Frieren", Bucket::Watching) };
        let on_simkl = Row { anilist: Some(2), ..listed(EntryId::Simkl(Catalog::Anime, 11), "Dusk", Bucket::Watching) };
        let picks = [EntryId::AniList(1), EntryId::AniList(2), EntryId::AniList(3), ANIME, FILM, FILM].map(pick).to_vec();
        let mut s = Search { own: vec![both, on_simkl], picks, ..Search::new() };
        assert_eq!(visible(&s), [EntryId::AniList(3), FILM]);
        s.own.clear();
        s.halves[at(Service::AniList)].said = Said::Found;
        assert_eq!(visible(&s), [EntryId::AniList(1), EntryId::AniList(2), EntryId::AniList(3), FILM], "AniList has the anime");
    }

    #[test]
    fn a_title_in_another_section_is_not_in_the_grid_again() {
        let named = |entry, title: &str, movie| Pick { title: title.into(), year: Some(2023), movie, ..pick(entry) };
        let known = |title: &str, tmdb| Known { title: fold(title), year: Some(2023), movie: true, tmdb };
        let picks = vec![named(FILM, "The Long Dusk", true), named(ANIME, "The Long Dusk", true), named(EntryId::Simkl(Catalog::Tv, 7), "The Long Dusk", false)];
        let mut s = Search { picks, ..Search::new() };
        assert_eq!(visible(&s).len(), 3);
        s.beside.titles = vec![known("the long dusk!", Some(3))];
        assert_eq!(visible(&s), [ANIME, EntryId::Simkl(Catalog::Tv, 7)], "anime are told apart by season");
        s.picks[0].target = Target::movie(4);
        assert_eq!(visible(&s).len(), 3, "another film of that name");
        s.beside.titles = vec![Known { year: None, ..known("The Long Dusk", None) }];
        assert_eq!(visible(&s), [ANIME, EntryId::Simkl(Catalog::Tv, 7)], "Seerr doesn't always know the year");
        s.beside = Beside { no_movies: true, ..Beside::default() };
        assert_eq!(visible(&s), [EntryId::Simkl(Catalog::Tv, 7)]);
    }

    #[test]
    fn what_the_library_has_shows_unless_it_is_filtered_out() {
        let hit = LibHit { id: "lib1".into(), kind: "movie", poster: None, favourite: false, read: std::time::Instant::now() };
        let mut s = Search { picks: vec![Pick { hit: Some(hit), ..pick(FILM) }, pick(ANIME)], ..Search::new() };
        assert_eq!(visible(&s), [FILM, ANIME]);
        s.beside.no_library = true;
        assert_eq!(visible(&s), [ANIME]);
    }

    #[test]
    fn a_service_with_its_own_section_shows_its_anime() {
        let mut s = Search { split: true, picks: vec![pick(ANIME)], ..Search::new() };
        s.halves[at(Service::AniList)].said = Said::Found;
        assert_eq!(visible(&s), [ANIME]);
        assert_eq!(s.visible(AnimeOn::NOT_SIMKL).count(), 0, "the user has anime on AniList alone");
    }

    #[test]
    fn the_grid_says_what_it_has() {
        let film = Pick { title: "Dusk".into(), year: Some(2023), movie: true, ..pick(FILM) };
        let known = Known { title: fold("Dusk"), year: Some(2023), movie: true, tmdb: Some(3) };
        let mut s = Search { text: "dusk".into(), shown: "dusk".into(), picks: vec![film], ..Search::new() };
        assert!(s.has(AnimeOn::TOGETHER, &known));
        s.picks[0].hit = Some(LibHit { id: "lib1".into(), kind: "movie", poster: None, favourite: false, read: std::time::Instant::now() });
        assert!(!s.has(AnimeOn::TOGETHER, &known), "the library's can't be requested there");
        s.picks[0].hit = None;
        s.text = "dawn".into();
        assert!(!s.has(AnimeOn::TOGETHER, &known), "they are the titles of the search before");
    }

    #[test]
    fn reads_on_when_the_filters_leave_nothing() {
        let show = Pick { movie: false, ..pick(EntryId::Simkl(Catalog::Tv, 7)) };
        let mut s = Search { text: "dusk".into(), shown: "dusk".into(), picks: vec![show], ..Search::new() };
        s.take(Service::Simkl, 1, Ok((1, true)));
        assert!(!s.wants_more(AnimeOn::TOGETHER));
        s.beside.no_shows = true;
        assert!(s.wants_more(AnimeOn::TOGETHER));
        s.halves[at(Service::Simkl)].more = false;
        assert!(!s.wants_more(AnimeOn::TOGETHER), "there is nothing more");
    }

    #[test]
    fn asks_again_for_the_page_that_can_come() {
        let busy = trackers::Error::RateLimited { retry_after: Some(std::time::Duration::from_secs(20)) }.again();
        let mut s = Search { halves: [Half::new(Said::NotYet), Half::new(Said::NotYet)], ..Search::new() };
        s.take(Service::Simkl, 1, Err(("Simkl didn't accept the sign-in.".into(), None)));
        s.take(Service::AniList, 1, Ok((40, true)));
        assert_eq!(s.missed(), (vec![], None));
        s.take(Service::AniList, 2, Err(("AniList is busy right now. Try again in a minute.".into(), busy)));
        assert_eq!(s.missed(), (vec![(Service::AniList, 2)], busy));
        assert!(s.trouble().1.contains("AniList is busy right now. Kuragari keeps trying."), "{:?}", s.trouble());
        s.take(Service::AniList, 2, Ok((3, false)));
        assert_eq!(s.missed(), (vec![], None));
    }

    #[test]
    fn one_silent_service_leaves_a_note_and_two_an_error() {
        let mut s = Search { halves: [Half::new(Said::NotYet), Half::new(Said::NotYet)], ..Search::new() };
        s.take(Service::AniList, 1, Ok((3, true)));
        s.take(Service::Simkl, 1, Err(("Simkl can't be reached.".into(), None)));
        assert_eq!(s.trouble(), (String::new(), "Titles from Simkl are missing. Simkl can't be reached.".into()));
        assert!(s.silent() == [Service::Simkl] && s.is_away());
        s.take(Service::AniList, 2, Err(("AniList is busy.".into(), None)));
        assert!(s.trouble().1.starts_with("Couldn't load more from AniList. AniList is busy."), "its first page still shows");
        assert!(!s.silent().contains(&Service::AniList));
        s.take(Service::AniList, 1, Err(("AniList is busy.".into(), None)));
        assert_eq!(s.trouble(), ("AniList is busy. Simkl can't be reached.".into(), String::new()));
        assert!(!s.is_away(), "one of them answered");
    }
}
