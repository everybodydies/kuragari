//! AniList's and Simkl's whole catalogue, a page at a time: what "See all" of
//! a row in [`super::discover`] opens, and what it can be narrowed to.

use std::collections::HashMap;

use trackers::anilist::{self, BrowseSort, Season};
use trackers::simkl::{self, Catalog};

use super::discover::this_season;
use super::picks::{Matcher, Pick};
use super::{ANILIST_NOT_CONNECTED, Bucket, EntryId, SIMKL_NOT_CONNECTED, scores, tracker_error};
use crate::tracking::{self, Service};

/// Titles per page.
const PER_PAGE: u32 = 40;
/// Pages read for one, while all of them are on the user's lists.
const SKIPPED: u32 = 5;
/// The first year offered; AniList has little before it.
const FIRST_YEAR: i32 = 1960;
/// The same for Simkl's films.
const FIRST_SIMKL_YEAR: i32 = 1920;
pub const SEASONS: [Season; 4] = [Season::Winter, Season::Spring, Season::Summer, Season::Fall];
/// Simkl's catalogs in the order they are offered.
pub const KINDS: [Catalog; 3] = [Catalog::Movie, Catalog::Tv, Catalog::Anime];
pub const KIND_NAMES: [&str; 3] = ["movies", "shows", "anime"];

/// The years there are titles of, the last ones first. Next year's first
/// seasons are announced early.
pub fn years(service: Service) -> impl Iterator<Item = i32> {
    let first = match service {
        Service::Simkl => FIRST_SIMKL_YEAR,
        _ => FIRST_YEAR,
    };
    (first..=this_season().1 + 1).rev()
}

/// Formats of AniList's and their names.
pub const ANIME_FORMATS: [(&str, &str); 6] = [("TV", "TV"), ("MOVIE", "Movie"), ("OVA", "OVA"), ("ONA", "ONA"), ("SPECIAL", "Special"), ("TV_SHORT", "Short")];
/// Formats of Simkl's anime.
pub const SIMKL_FORMATS: [(&str, &str); 6] =
    [("tv", "TV"), ("movies", "Movie"), ("ovas", "OVA"), ("onas", "ONA"), ("specials", "Special"), ("music", "Music video")];

/// Genres on AniList (its own names), without the adult-only one.
pub const ANIME_GENRES: [&str; 18] = [
    "Action",
    "Adventure",
    "Comedy",
    "Drama",
    "Ecchi",
    "Fantasy",
    "Horror",
    "Mahou Shoujo",
    "Mecha",
    "Music",
    "Mystery",
    "Psychological",
    "Romance",
    "Sci-Fi",
    "Slice of Life",
    "Sports",
    "Supernatural",
    "Thriller",
];

/// Genres of Simkl's movies, shows and anime, as its addresses name them;
/// without the adult ones.
pub const SIMKL_GENRES: [&[&str]; 3] = [
    &[
        "action", "adventure", "animation", "comedy", "crime", "documentary", "drama", "family", "fantasy", "history", "horror", "music",
        "mystery", "romance", "science-fiction", "thriller", "tv-movie", "war", "western",
    ],
    &[
        "action", "adventure", "animation", "awards-show", "children", "comedy", "crime", "documentary", "drama", "family", "fantasy", "food",
        "game-show", "history", "home-and-garden", "horror", "indie", "korean-drama", "martial-arts", "mini-series", "musical", "mystery", "news",
        "podcast", "reality", "romance", "science-fiction", "soap", "special-interest", "sport", "suspense", "talk-show", "thriller", "travel",
        "video-game-play", "war", "western",
    ],
    &[
        "action", "adventure", "comedy", "drama", "ecchi", "educational", "fantasy", "gag-humor", "gore", "harem", "historical", "horror", "idol",
        "isekai", "josei", "kids", "magic", "martial-arts", "mecha", "military", "music", "mystery", "mythology", "parody", "psychological",
        "racing", "reincarnation", "romance", "samurai", "school", "sci-fi", "seinen", "shoujo", "shoujo-ai", "shounen", "shounen-ai",
        "slice-of-life", "space", "sports", "strategy-game", "super-power", "supernatural", "thriller", "vampire", "yaoi", "yuri",
    ],
];

/// "science-fiction" -> "Science fiction".
pub fn genre_label(slug: &str) -> String {
    match slug {
        "sci-fi" => "Sci-Fi".into(),
        "tv-movie" => "TV movie".into(),
        "korean-drama" => "Korean drama".into(),
        _ => {
            let words = slug.replace('-', " ");
            words[..1].to_uppercase() + &words[1..]
        }
    }
}

/// The key of a genre of Simkl's by its name on a title's page ("Slice of
/// Life"). `kind`: 0 movies, 1 shows, 2 anime.
pub fn simkl_genre(kind: usize, name: &str) -> Option<&'static str> {
    let slug = name.trim().to_lowercase().replace('&', "and").replace(' ', "-");
    SIMKL_GENRES.get(kind)?.iter().copied().find(|g| *g == slug)
}

/// The key that opens a genre by its name on a title's page, `None` for one
/// that can't be browsed. `kind`: Simkl's, `None` is AniList.
pub fn genre_key(kind: Option<usize>, name: &str) -> Option<String> {
    match kind {
        None => ANIME_GENRES.contains(&name).then(|| format!("genre:{name}")),
        Some(kind) => simkl_genre(kind, name).map(|genre| format!("{}:genre:{genre}", KIND_NAMES[kind])),
    }
}

/// What of a catalogue shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked {
    pub service: Service,
    /// On Simkl, an index into [`KINDS`].
    pub kind: usize,
    pub search: String,
    /// AniList's only, and never without a year.
    pub season: Option<Season>,
    pub year: Option<i32>,
    /// "popular", "trending", "score", "released", "title" (AniList's only) or
    /// "match" for a search.
    pub sort: String,
    /// Simkl's orders run one way.
    pub descending: bool,
    /// Simkl takes one at a time.
    pub genres: Vec<String>,
    pub formats: Vec<String>,
    /// Without what is on the user's lists.
    pub unlisted: bool,
}

impl Picked {
    /// What a link opens. On AniList "season:FALL:2026", "trending", "top",
    /// "movies" or "genre:Fantasy"; anything else is the whole catalogue. On
    /// Simkl "movies:trending", "shows:top", "anime:popular" or
    /// "anime:genre:isekai"; anything else is what is trending of the kind
    /// `last`.
    pub fn of(service: Service, key: &str, last: usize) -> Picked {
        let mut p = Picked {
            service,
            kind: 0,
            search: String::new(),
            season: None,
            year: None,
            sort: "popular".into(),
            descending: true,
            genres: Vec::new(),
            formats: Vec::new(),
            unlisted: false,
        };
        match service {
            Service::Simkl => p.open_simkl(key, last),
            _ => p.open(key),
        }
        p
    }

    fn open(&mut self, key: &str) {
        match key.split_once(':') {
            Some(("season", at)) => {
                let known = |year: &i32| years(self.service).any(|y| y == *year);
                if let Some((name, year)) = at.split_once(':')
                    && let Some(year) = year.parse().ok().filter(known)
                {
                    self.year = Some(year);
                    self.season = SEASONS.into_iter().find(|s| s.name().eq_ignore_ascii_case(name));
                }
            }
            Some(("genre", genre)) => self.genres.extend(ANIME_GENRES.into_iter().find(|g| *g == genre).map(str::to_owned)),
            _ => match key {
                "trending" => self.sort = "trending".into(),
                "top" => self.sort = "score".into(),
                "movies" => self.formats.push("MOVIE".into()),
                _ => {}
            },
        }
    }

    fn open_simkl(&mut self, key: &str, last: usize) {
        let (name, rest) = key.split_once(':').unwrap_or((key, ""));
        self.kind = KIND_NAMES.iter().position(|n| *n == name).unwrap_or(last);
        self.sort = match rest {
            "top" => "score",
            "popular" => "popular",
            _ => "trending",
        }
        .into();
        if let Some(("genre", genre)) = rest.split_once(':') {
            // Also by its name, from a title's page.
            self.genres.extend(simkl_genre(self.kind, genre).map(str::to_owned));
            self.sort = "popular".into();
        }
    }

    /// A season on or back, or a year when no season is picked. From the
    /// whole catalogue it starts at this season. `None`: there is none.
    pub fn stepped(&self, by: i32) -> Option<(Option<Season>, i32)> {
        let to = match (self.season, self.year) {
            (Some(s), Some(y)) => {
                let (s, y) = s.step(y, by);
                (Some(s), y)
            }
            (_, Some(y)) => (None, y + by),
            (_, None) => {
                let (s, y) = this_season();
                (Some(s), y)
            }
        };
        years(self.service).any(|y| y == to.1).then_some(to)
    }

    /// "Fall 2026", "2026", or what the whole catalogue is narrowed to.
    pub fn title(&self) -> String {
        if self.service == Service::Simkl {
            // The key of its series says "shows".
            let kind = ["movies", "series", "anime"].get(self.kind).copied().unwrap_or_default();
            return match self.sort.as_str() {
                "match" => format!("{}{}", kind[..1].to_uppercase(), &kind[1..]),
                "popular" => format!("Popular {kind}"),
                "score" => format!("Top rated {kind}"),
                "released" => format!("Newest {kind}"),
                // Its name has to be there, as in Discover.
                _ => format!("Trending {kind} on Simkl"),
            };
        }
        if let Some(y) = self.year {
            return self.season.map_or_else(|| y.to_string(), |s| format!("{} {y}", s.name()));
        }
        let narrowed = !self.genres.is_empty() || !self.formats.is_empty() || self.unlisted;
        match self.sort.as_str() {
            "score" if self.descending && !narrowed => "Top rated".into(),
            "trending" if self.descending && !narrowed => "Trending".into(),
            _ => "All anime".into(),
        }
    }

    pub fn query(&self) -> Query {
        match self.service {
            Service::AniList | Service::MyAnimeList => Query::AniList(anilist::Browse {
                search: self.search.clone(),
                season: self.season,
                year: self.year,
                genres: self.genres.clone(),
                formats: self.formats.clone(),
                unlisted: self.unlisted,
                sort: match self.sort.as_str() {
                    "trending" => BrowseSort::Trending,
                    "score" => BrowseSort::Score,
                    "released" => BrowseSort::StartDate,
                    "title" => BrowseSort::Title,
                    "match" => BrowseSort::Match,
                    _ => BrowseSort::Popularity,
                },
                descending: self.descending,
            }),
            Service::Simkl => Query::Simkl {
                browse: simkl::Browse {
                    catalog: KINDS.get(self.kind).copied().unwrap_or(Catalog::Movie),
                    order: match self.sort.as_str() {
                        "popular" => simkl::Order::Popular,
                        "score" => simkl::Order::Score,
                        "released" => simkl::Order::Released,
                        _ => simkl::Order::Trending,
                    },
                    genre: self.genres.first().cloned(),
                    year: self.year,
                    format: self.formats.first().cloned(),
                    search: self.search.clone(),
                },
                unlisted: self.unlisted,
            },
        }
    }
}

/// What a service is asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Query {
    AniList(anilist::Browse),
    /// Simkl doesn't know "not on my lists": those are left out here.
    Simkl { browse: simkl::Browse, unlisted: bool },
}

/// Titles as the service gives them.
pub enum Titles {
    AniList(Vec<anilist::Found>),
    Simkl(Catalog, Vec<simkl::Found>),
}

impl Titles {
    pub fn picks(self, store: &store::Store, matcher: &Matcher) -> Vec<Pick> {
        match self {
            Titles::AniList(found) => found.into_iter().map(|f| matcher.pick(f, None)).collect(),
            Titles::Simkl(catalog, found) => found
                .into_iter()
                .map(|f| {
                    let known = scores::page(store, &EntryId::Simkl(catalog, f.id).card_id());
                    matcher.simkl(catalog, f, known, None)
                })
                .collect(),
        }
    }
}

/// Titles, the page they end at, and whether there are more.
pub type Answer = Result<(Titles, u32, bool), String>;

/// Reads a page. `listed`: what is on the user's lists.
pub async fn read(query: &Query, page: u32, listed: &HashMap<EntryId, Bucket>, device: &str) -> Answer {
    match query {
        Query::AniList(query) => {
            let anilist = tracking::anilist_client().ok_or(ANILIST_NOT_CONNECTED)?;
            let mut at = page;
            loop {
                let found = anilist.browse(query, at, PER_PAGE).await.map_err(|e| tracker_error(Service::AniList, &e, device))?;
                // AniList leaves out only what is on its own list.
                let skip = query.unlisted && found.found.is_empty() && found.has_more;
                if !skip || at + 1 >= page + SKIPPED {
                    return Ok((Titles::AniList(found.found), at, found.has_more && !skip));
                }
                at += 1;
            }
        }
        Query::Simkl { browse, unlisted } => read_simkl(browse, page, unlisted.then_some(listed), device).await,
    }
}

/// `without`: the titles to leave out. A page of only those is followed by
/// the next one.
async fn read_simkl(query: &simkl::Browse, first: u32, without: Option<&HashMap<EntryId, Bucket>>, device: &str) -> Answer {
    let simkl = tracking::simkl_client().ok_or(SIMKL_NOT_CONNECTED)?;
    let mut page = first;
    loop {
        let mut p = simkl.browse(query, page).await.map_err(|e| tracker_error(Service::Simkl, &e, device))?;
        if let Some(listed) = without {
            p.found.retain(|f| !listed.contains_key(&EntryId::Simkl(query.catalog, f.id)));
        }
        if !p.found.is_empty() || !p.has_more || page + 1 >= first + SKIPPED {
            // Nothing after that many pages: that is the end of it.
            let has_more = p.has_more && !p.found.is_empty();
            return Ok((Titles::Simkl(query.catalog, p.found), page, has_more));
        }
        page += 1;
    }
}
