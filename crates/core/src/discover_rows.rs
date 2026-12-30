//! The rows of My list's Discover: which there are with the services in use,
//! what they are called, and the user's order of them and which are off.
//!
//! AniList has the anime and Simkl the rest. With both in use, a row that only
//! repeats the other service's isn't there, and the names say what is in each.

use crate::arrange::Arrangement;
use crate::tracking::Service;

struct Row {
    /// Settings are saved with it.
    key: &'static str,
    service: Service,
    /// Its name while only its service is in use.
    alone: &'static str,
    /// Its name beside the other service's rows. `None`: it isn't there then.
    beside: Option<&'static str>,
}

pub const ANILIST_SEASON: &str = "anilist:season";
pub const ANILIST_TRENDING: &str = "anilist:trending";
pub const ANILIST_FOR_YOU: &str = "anilist:for-you";
pub const ANILIST_NEXT: &str = "anilist:next";
pub const ANILIST_TOP: &str = "anilist:top";
pub const ANILIST_MOVIES: &str = "anilist:movies";
pub const SIMKL_MOVIES: &str = "simkl:trending-movies";
pub const SIMKL_SHOWS: &str = "simkl:trending-shows";
pub const SIMKL_ANIME: &str = "simkl:trending-anime";
pub const SIMKL_FOR_YOU: &str = "simkl:for-you";
pub const SIMKL_SOON: &str = "simkl:soon";
pub const SIMKL_TOP: &str = "simkl:top";

const fn row(service: Service, key: &'static str, alone: &'static str, beside: Option<&'static str>) -> Row {
    Row { key, service, alone, beside }
}

/// Every row, in the usual order. Simkl's rules ask for its name in the titles
/// of what is trending there (<https://api.simkl.org/api-reference/trending>).
const ROWS: [Row; 12] = [
    row(Service::AniList, ANILIST_SEASON, "This season", Some("This season")),
    row(Service::Simkl, SIMKL_MOVIES, "Trending movies on Simkl", Some("Trending movies on Simkl")),
    row(Service::Simkl, SIMKL_SHOWS, "Trending series on Simkl", Some("Trending series on Simkl")),
    row(Service::Simkl, SIMKL_ANIME, "Trending anime on Simkl", None),
    row(Service::AniList, ANILIST_TRENDING, "Trending on AniList", Some("Trending anime")),
    row(Service::AniList, ANILIST_FOR_YOU, "For you", Some("Anime for you")),
    row(Service::Simkl, SIMKL_FOR_YOU, "For you", Some("Movies and series for you")),
    row(Service::AniList, ANILIST_NEXT, "Coming next season", Some("Coming next season")),
    row(Service::Simkl, SIMKL_SOON, "Coming soon", Some("Movies and series coming soon")),
    row(Service::AniList, ANILIST_TOP, "Top rated", Some("Top rated anime")),
    row(Service::AniList, ANILIST_MOVIES, "Popular movies", None),
    row(Service::Simkl, SIMKL_TOP, "Top rated", None),
];

/// A row that can show with the services in use, by its name there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    pub key: &'static str,
    pub service: Service,
    pub title: &'static str,
}

/// The rows there are with `services` in use, in the user's order, also those
/// that are off.
pub fn ordered(arrangement: &Arrangement, services: &[Service]) -> Vec<Listed> {
    let usual = usual(services);
    let order = arrangement.sorted(&keys(&usual));
    order.iter().filter_map(|key| usual.iter().find(|r| r.key == key).copied()).collect()
}

fn usual(services: &[Service]) -> Vec<Listed> {
    let both = services.contains(&Service::AniList) && services.contains(&Service::Simkl);
    let title = |r: &Row| if both { r.beside } else { Some(r.alone) };
    let in_use = ROWS.iter().filter(|r| services.contains(&r.service));
    in_use.filter_map(|r| Some(Listed { key: r.key, service: r.service, title: title(r)? })).collect()
}

fn keys(rows: &[Listed]) -> Vec<String> {
    rows.iter().map(|r| r.key.to_owned()).collect()
}

/// `arrangement` with the row `key` moved to where `target` is. Rows that
/// aren't there with `services` keep their neighbours.
pub fn with_moved(arrangement: &Arrangement, services: &[Service], key: &str, target: &str) -> Arrangement {
    let mut new = arrangement.clone();
    let known: Vec<String> = ROWS.iter().map(|r| r.key.to_owned()).collect();
    new.move_to(&keys(&usual(services)), &known, key, target);
    new
}

/// Whether the rows there are show differently than usual.
pub fn is_arranged(arrangement: &Arrangement, services: &[Service]) -> bool {
    let ordered = ordered(arrangement, services);
    ordered.iter().any(|r| !arrangement.shows(r.key)) || ordered != usual(services)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Service; 2] = [Service::AniList, Service::Simkl];

    fn titles(a: &Arrangement, services: &[Service]) -> Vec<&'static str> {
        ordered(a, services).iter().map(|r| r.title).collect()
    }

    #[test]
    fn the_usual_rows() {
        let usual = Arrangement::default();
        assert_eq!(
            titles(&usual, &BOTH),
            [
                "This season",
                "Trending movies on Simkl",
                "Trending series on Simkl",
                "Trending anime",
                "Anime for you",
                "Movies and series for you",
                "Coming next season",
                "Movies and series coming soon",
                "Top rated anime",
            ]
        );
        assert_eq!(titles(&usual, &[Service::AniList]), ["This season", "Trending on AniList", "For you", "Coming next season", "Top rated", "Popular movies"]);
        assert_eq!(titles(&usual, &[Service::Simkl]), ["Trending movies on Simkl", "Trending series on Simkl", "Trending anime on Simkl", "For you", "Coming soon", "Top rated"]);
        assert!(titles(&usual, &[]).is_empty());
    }

    #[test]
    fn no_two_rows_share_a_name_or_a_key() {
        for services in [&BOTH[..], &BOTH[..1], &BOTH[1..]] {
            let mut names = titles(&Arrangement::default(), services);
            let count = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), count);
        }
        let mut keys = ROWS.map(|r| r.key);
        keys.sort_unstable();
        assert!(keys.windows(2).all(|k| k[0] != k[1]));
    }

    #[test]
    fn an_order_holds_when_a_service_goes_and_comes_back() {
        let usual = Arrangement::default();
        let a = with_moved(&usual, &BOTH, SIMKL_SHOWS, ANILIST_SEASON);
        assert_eq!(titles(&a, &BOTH)[..3], ["Trending series on Simkl", "This season", "Trending movies on Simkl"]);
        assert_eq!(titles(&a, &[Service::Simkl])[..2], ["Trending series on Simkl", "Trending movies on Simkl"]);
        assert!(!is_arranged(&a, &[Service::AniList]), "nothing of AniList's moved");
        // Simkl is away, and a row of AniList's moves: Simkl's stay in order.
        let b = with_moved(&a, &[Service::AniList], ANILIST_TOP, ANILIST_SEASON);
        assert_eq!(titles(&b, &BOTH)[..4], ["Trending series on Simkl", "Top rated anime", "This season", "Trending movies on Simkl"]);
    }

    #[test]
    fn arranged_is_what_differs_on_screen() {
        let mut a = Arrangement::default();
        assert!(!is_arranged(&a, &BOTH));
        a.set_shown(SIMKL_MOVIES, false);
        assert!(is_arranged(&a, &BOTH));
        assert_eq!(ordered(&a, &BOTH).len(), 9, "Settings still lists it");
        assert!(!is_arranged(&a, &[Service::AniList]));
        a.set_shown(SIMKL_MOVIES, true);
        assert!(!is_arranged(&a, &BOTH));
        // Moved there and back: the usual order again, though it is saved now.
        let back = with_moved(&with_moved(&a, &BOTH, ANILIST_TOP, ANILIST_SEASON), &BOTH, ANILIST_TOP, SIMKL_SOON);
        assert!(!is_arranged(&back, &BOTH));
    }

    #[test]
    fn keys_from_a_newer_version_are_skipped() {
        let a = Arrangement { order: vec!["trakt:trending".into(), SIMKL_SHOWS.into(), SIMKL_SHOWS.into()], hidden: vec!["trakt:trending".into()] };
        assert_eq!(ordered(&a, &BOTH).len(), 9);
    }
}
