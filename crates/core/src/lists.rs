//! The user's lists on AniList and Simkl, matched to the Jellyfin library:
//! what is on them ([`Row`]), where the library has it ([`LibraryIndex`]), how
//! to ask Seerr for what it lacks ([`find_on_seerr`]) and what the cards say
//! ([`card_subtitle`]). Which entries of the two services are one anime is up
//! to [`crate::my_list`]; [`merge`] makes one list out of both.
//!
//! An entry is matched by an "AniList" provider id Jellyfin already knows
//! first, then by the community lists (animemap) from AniList to TVDB / TMDB /
//! IMDb.

use std::time::Instant;

use trackers::anilist::ListStatus;
use trackers::simkl::{Catalog, ListName, web_url};

use crate::tracking::{Service, simkl_id, simkl_page_id};

pub mod about;
pub mod catalogue;
pub mod discover;
pub mod editor;
mod errors;
mod found;
pub(crate) mod library;
mod load;
pub(crate) mod matching;
mod merged;
pub mod pages;
pub mod parts;
pub mod picks;
pub mod planning;
pub mod scores;
pub mod search;
pub mod title_page;
mod season_of;
mod seerr;
pub mod simkl;
mod waiting;
mod words;

pub use errors::*;
pub use found::*;
pub use library::*;
pub use load::*;
pub use matching::*;
pub use merged::*;
pub use season_of::*;
pub use seerr::*;
pub use waiting::*;
pub use words::*;

/// The five tabs, in AniList's order. Rewatching counts as Watching. The
/// names are AniList's; Simkl's are [`Bucket::name_on`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Watching,
    Planning,
    Completed,
    Paused,
    Dropped,
}

pub const BUCKETS: [Bucket; 5] = [Bucket::Watching, Bucket::Planning, Bucket::Completed, Bucket::Paused, Bucket::Dropped];

impl Bucket {
    /// Stays the same whatever a service calls it.
    pub fn key(self) -> &'static str {
        match self {
            Bucket::Watching => "watching",
            Bucket::Planning => "planning",
            Bucket::Completed => "completed",
            Bucket::Paused => "paused",
            Bucket::Dropped => "dropped",
        }
    }

    pub fn of(status: ListStatus) -> Bucket {
        match status {
            ListStatus::Current | ListStatus::Repeating => Bucket::Watching,
            ListStatus::Planning => Bucket::Planning,
            ListStatus::Completed => Bucket::Completed,
            ListStatus::Paused => Bucket::Paused,
            ListStatus::Dropped => Bucket::Dropped,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Bucket::Watching => "Watching",
            Bucket::Planning => "Planning",
            Bucket::Completed => "Completed",
            Bucket::Paused => "Paused",
            Bucket::Dropped => "Dropped",
        }
    }

    /// Simkl's own name, except for Planning: Simkl says Plan to watch, and one
    /// list under two names was confusing.
    pub fn name_on(self, service: impl Into<Service>) -> &'static str {
        match (service.into(), self) {
            (Service::Simkl, Bucket::Paused) => "On hold",
            _ => self.name(),
        }
    }
}

/// Prefix of the card of an anime's entry on MyAnimeList, before its AniList
/// id. Only where AniList's entry has a card of its own.
const MAL_CARD: &str = "mal:";

fn mal_card(id: &str) -> Option<u64> {
    id.strip_prefix(MAL_CARD)?.parse().ok()
}

/// One title on a service. Written out it is the title's card and page id.
/// An anime goes by its AniList id, also where its entry is on MyAnimeList.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryId {
    AniList(u64),
    Simkl(Catalog, u64),
}

impl EntryId {
    pub fn parse(id: &str) -> Option<EntryId> {
        anilist_id(id).or_else(|| mal_card(id)).map(EntryId::AniList).or_else(|| simkl_id(id).map(|(c, id)| EntryId::Simkl(c, id)))
    }

    pub fn card_id(self) -> String {
        match self {
            EntryId::AniList(id) => format!("al:{id}"),
            EntryId::Simkl(catalog, id) => simkl_page_id(catalog, id),
        }
    }

    /// The card of its entry on `s`.
    pub fn card_id_on(self, s: Service) -> String {
        match self {
            EntryId::AniList(id) if s == Service::MyAnimeList => format!("{MAL_CARD}{id}"),
            _ => self.card_id(),
        }
    }

    /// The service whose entry a card names, where it says so.
    pub fn named_service(id: &str) -> Option<Service> {
        mal_card(id).map(|_| Service::MyAnimeList)
    }

    /// Whose entry the editor of a `card` changes first.
    pub fn edited_on(self, card: &str) -> Service {
        EntryId::named_service(card).unwrap_or_else(|| self.named_on())
    }

    /// Whether a card or pill is about this title.
    pub fn is_card(self, id: &str) -> bool {
        EntryId::parse(id).is_some_and(|e| e.same(self))
    }

    /// Whether both name one title. A status line only knows a show from a
    /// movie, and calls anime a show.
    pub fn same(self, other: EntryId) -> bool {
        match (self, other) {
            (EntryId::Simkl(a, x), EntryId::Simkl(b, y)) => x == y && (a == Catalog::Movie) == (b == Catalog::Movie),
            (a, b) => a == b,
        }
    }

    pub fn anilist(self) -> Option<u64> {
        match self {
            EntryId::AniList(id) => Some(id),
            EntryId::Simkl(..) => None,
        }
    }

    /// Whether it is an entry of an anime, which has one for each season.
    pub fn is_anime(self) -> bool {
        matches!(self, EntryId::AniList(_) | EntryId::Simkl(Catalog::Anime, _))
    }

    /// Its page there.
    pub fn url(self) -> String {
        self.url_on(self.named_on())
    }

    /// The page of its entry on `s`.
    pub fn url_on(self, s: Service) -> String {
        match self {
            EntryId::AniList(id) if s == Service::MyAnimeList => crate::tracking::mal_url(id),
            EntryId::AniList(id) => trackers::anilist::website(id),
            EntryId::Simkl(catalog, id) => web_url(catalog, id),
        }
    }

    /// The same, or "" when its page on `s` itself isn't known.
    pub fn page_on(self, s: Service) -> String {
        match self {
            EntryId::AniList(id) if s == Service::MyAnimeList => crate::tracking::mal_page(id).unwrap_or_default(),
            _ => self.url_on(s),
        }
    }

    /// The service whose entry of it is shown first, for naming that.
    pub fn named_on(self) -> Service {
        match self {
            EntryId::AniList(id) if trackers::anilist::mal_only(id).is_some() => Service::MyAnimeList,
            EntryId::AniList(_) => crate::tracking::anime_service(),
            EntryId::Simkl(..) => Service::Simkl,
        }
    }

    /// The service it is an entry of. What is on MyAnimeList is with
    /// AniList's: see [`EntryId::named_on`].
    pub fn on(self) -> Service {
        match self {
            EntryId::AniList(_) => Service::AniList,
            EntryId::Simkl(..) => Service::Simkl,
        }
    }
}

/// What a title is, for the Type filter. AniList has only anime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
    Anime,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Movie => "Movie",
            Kind::Show => "Series",
            Kind::Anime => "Anime",
        }
    }

    /// The Type filter's choice (`filters::simkl_lists_menu`), `None` for All.
    pub fn picked(key: &str) -> Option<Kind> {
        match key {
            "movie" => Some(Kind::Movie),
            "show" => Some(Kind::Show),
            "anime" => Some(Kind::Anime),
            _ => None,
        }
    }

    /// Several of them, inside a sentence.
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Movie => "movies",
            Kind::Show => "shows",
            Kind::Anime => "anime",
        }
    }
}

/// How to ask Seerr for a title the library lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Known TMDB id; `media_type` is "movie" or "tv". `of`: which of the
    /// show's seasons it is there.
    Tmdb { media_type: &'static str, id: i32, of: Of },
    /// No TMDB id in the lists: find it on Seerr by title when asked.
    Search,
}

impl Target {
    pub fn movie(id: i32) -> Target {
        Target::Tmdb { media_type: "movie", id, of: Of::Show }
    }

    pub fn tv(id: i32, of: Of) -> Target {
        Target::Tmdb { media_type: "tv", id, of }
    }

    /// Whether it is this title there, whichever season.
    pub fn is(&self, media_type: &str, id: i32) -> bool {
        matches!(self, Target::Tmdb { media_type: m, id: i, .. } if (*m, *i) == (media_type, id))
    }

    /// Which season it is, once it is known which title.
    pub fn of(&self) -> Option<Of> {
        match self {
            Target::Tmdb { of, .. } => Some(*of),
            Target::Search => None,
        }
    }

    /// It, or what was known `before` if that says more.
    pub fn or_known(&mut self, before: &Target) {
        let more = match (&*self, before) {
            (Target::Search, _) => true,
            (Target::Tmdb { media_type, id, of: Of::Unclear }, known) => known.is(media_type, *id),
            _ => false,
        };
        if more {
            self.clone_from(before);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Missing,
    Requesting,
    Requested,
}

/// A library title an entry matched.
#[derive(Debug, Clone)]
pub struct LibHit {
    pub id: String,
    pub kind: &'static str,
    pub poster: Option<String>,
    pub favourite: bool,
    /// When the library was read, so a favourite changed here since wins.
    pub read: Instant,
}

/// Without `read`: the same title from a later reading is no change.
impl PartialEq for LibHit {
    fn eq(&self, other: &LibHit) -> bool {
        (&self.id, self.kind, &self.poster, self.favourite) == (&other.id, other.kind, &other.poster, other.favourite)
    }
}

/// One list entry, ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub entry: EntryId,
    /// The AniList entry of an anime of Simkl's, as far as Simkl says.
    pub anilist: Option<u64>,
    /// In one list of both, Simkl's entry of an anime that is on both.
    pub simkl: Option<u64>,
    pub kind: Kind,
    pub bucket: Bucket,
    pub rewatching: bool,
    pub title: String,
    /// Its names in other languages, for the search.
    pub also: Vec<String>,
    pub year: Option<i32>,
    /// AniList `MediaStatus`: "RELEASING", "NOT_YET_RELEASED", ...
    pub airing: Option<String>,
    pub movie: bool,
    pub progress: u32,
    pub episodes: Option<u32>,
    /// The user's own score, 0 to 100.
    pub score: Option<u32>,
    /// Everyone's average, 0 to 100.
    pub average: Option<u32>,
    pub updated_at: i64,
    /// Provider season when it isn't the first (from the anime lists).
    pub season: Option<u32>,
    pub cover: Option<String>,
    pub hit: Option<LibHit>,
    pub target: Target,
    pub request: Request,
    /// The library couldn't be read, so it may well have this title.
    pub unchecked: bool,
}

impl Row {
    pub fn card_id(&self) -> String {
        self.entry.card_id()
    }

    /// Watched share for the progress bar, 0 when unknown.
    pub fn fraction(&self) -> f32 {
        match self.episodes {
            Some(total) if total > 0 => (self.progress as f32 / total as f32).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

impl From<ListName> for Bucket {
    fn from(list: ListName) -> Bucket {
        match list {
            ListName::Watching => Bucket::Watching,
            ListName::PlanToWatch => Bucket::Planning,
            ListName::Completed => Bucket::Completed,
            ListName::Hold => Bucket::Paused,
            ListName::Dropped => Bucket::Dropped,
        }
    }
}

/// The AniList id in a card or page id, `al:<id>`.
pub fn anilist_id(id: &str) -> Option<u64> {
    id.strip_prefix("al:")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn row(bucket: Bucket) -> Row {
        Row {
            entry: EntryId::AniList(1),
            anilist: None,
            simkl: None,
            kind: Kind::Anime,
            bucket,
            rewatching: false,
            title: "Frieren".into(),
            also: Vec::new(),
            year: Some(2023),
            airing: Some("FINISHED".into()),
            movie: false,
            progress: 5,
            episodes: Some(28),
            score: Some(85),
            average: Some(84),
            updated_at: 10,
            season: None,
            cover: None,
            hit: None,
            target: Target::Search,
            request: Request::Missing,
            unchecked: false,
        }
    }

    #[test]
    fn ids_go_there_and_back() {
        for id in [EntryId::AniList(21), EntryId::Simkl(Catalog::Movie, 5), EntryId::Simkl(Catalog::Anime, 9)] {
            assert_eq!(EntryId::parse(&id.card_id()), Some(id));
        }
        assert_eq!(EntryId::parse("tv:1399"), None);
    }
}
