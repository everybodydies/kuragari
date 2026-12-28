//! The sections of Search's results, what they are called, and the user's
//! order of them.

use crate::arrange::Arrangement;

pub const LIBRARY: &str = "library";
pub const LISTS: &str = "lists";
/// Titles Seerr can be asked for.
pub const REQUEST: &str = "request";
/// AniList's and Simkl's catalogues in one section, or that of the only one
/// that is connected.
pub const SERVICES: &str = "services";
/// Each of them, where the user has them apart.
pub const ANILIST: &str = "anilist";
pub const SIMKL: &str = "simkl";

/// What there is to search now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    /// Seerr is connected, and in use for Search.
    pub seerr: bool,
    pub anilist: bool,
    pub simkl: bool,
    /// The user has AniList and Simkl apart.
    pub split: bool,
}

impl Sources {
    /// AniList and Simkl have a section each.
    pub fn is_split(self) -> bool {
        self.split && self.anilist && self.simkl
    }

    fn has(self, key: &str) -> bool {
        let tracked = self.anilist || self.simkl;
        match key {
            LIBRARY => true,
            LISTS => tracked,
            REQUEST => self.seerr,
            SERVICES => tracked && !self.is_split(),
            ANILIST | SIMKL => self.is_split(),
            _ => false,
        }
    }
}

/// A section by its name on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Section {
    pub key: &'static str,
    pub title: &'static str,
    /// Where its titles come from, if the name doesn't say.
    pub source: &'static str,
}

const USUAL: [&str; 6] = [LIBRARY, LISTS, REQUEST, SERVICES, ANILIST, SIMKL];

fn usual() -> Vec<String> {
    USUAL.map(String::from).to_vec()
}

/// All of them. Until AniList and Simkl are moved apart, they are where the two
/// are together, and the other way round.
fn order(arrangement: &Arrangement) -> Vec<String> {
    let mut saved = arrangement.clone();
    if !saved.order.iter().any(|k| k == SERVICES)
        && let Some(at) = saved.order.iter().position(|k| k == ANILIST || k == SIMKL)
    {
        saved.order.insert(at, SERVICES.to_owned());
    }
    saved.sorted(&usual())
}

/// The sections in the user's order, also those that can't show now, but
/// AniList and Simkl either together or apart.
pub fn places(arrangement: &Arrangement, split: bool) -> Vec<String> {
    only(order(arrangement), split)
}

fn only(mut keys: Vec<String>, split: bool) -> Vec<String> {
    keys.retain(|k| if split { k != SERVICES } else { k != ANILIST && k != SIMKL });
    keys
}

fn section(key: &str, sources: Sources) -> Option<Section> {
    if !sources.has(key) {
        return None;
    }
    let (key, title, source) = match key {
        LIBRARY => (LIBRARY, "In your library", ""),
        LISTS => (LISTS, "On your lists", ""),
        REQUEST => (REQUEST, "Request", "Seerr"),
        ANILIST => (ANILIST, "On AniList", ""),
        SIMKL => (SIMKL, "On Simkl", ""),
        SERVICES if sources.anilist && sources.simkl => (SERVICES, "On AniList and Simkl", ""),
        SERVICES if sources.anilist => (SERVICES, "On AniList", ""),
        _ => (SERVICES, "On Simkl", ""),
    };
    Some(Section { key, title, source })
}

/// The sections there are with these `sources`, in the user's order.
pub fn listed(arrangement: &Arrangement, sources: Sources) -> Vec<Section> {
    order(arrangement).iter().filter_map(|key| section(key, sources)).collect()
}

/// `arrangement` with the section `key` moved to where `target` is. Those that
/// aren't there now keep their neighbours, also AniList's and Simkl's own while
/// the two are together.
pub fn with_moved(arrangement: &Arrangement, sources: Sources, key: &str, target: &str) -> Arrangement {
    let current = only(usual(), sources.is_split());
    let known: Vec<String> = usual().into_iter().filter(|k| current.contains(k) || arrangement.order.contains(k)).collect();
    let mut new = Arrangement { order: order(arrangement), ..arrangement.clone() };
    new.order.retain(|k| known.contains(k));
    let there: Vec<String> = known.iter().filter(|k| sources.has(k)).cloned().collect();
    new.move_to(&there, &known, key, target);
    new
}

/// Whether the sections are in another order than usual.
pub fn is_arranged(arrangement: &Arrangement, split: bool) -> bool {
    places(arrangement, split) != places(&Arrangement::default(), split)
}

/// Whether the section `a` is above `b`.
pub fn is_above(arrangement: &Arrangement, a: &str, b: &str) -> bool {
    let order = order(arrangement);
    let place = |key: &str| order.iter().position(|k| k == key);
    place(a) < place(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Sources = Sources { seerr: true, anilist: true, simkl: true, split: false };
    const SPLIT: Sources = Sources { split: true, ..ALL };

    fn keys(a: &Arrangement, sources: Sources) -> Vec<&'static str> {
        listed(a, sources).iter().map(|s| s.key).collect()
    }

    #[test]
    fn only_what_can_be_searched_is_listed() {
        let a = Arrangement::default();
        assert_eq!(keys(&a, ALL), [LIBRARY, LISTS, REQUEST, SERVICES]);
        assert_eq!(keys(&a, SPLIT), [LIBRARY, LISTS, REQUEST, ANILIST, SIMKL]);
        assert_eq!(keys(&a, Sources { seerr: false, anilist: false, ..Sources { simkl: false, ..SPLIT } }), [LIBRARY]);
        let simkl = Sources { anilist: false, seerr: false, ..SPLIT };
        assert_eq!(keys(&a, simkl), [LIBRARY, LISTS, SERVICES]);
        assert_eq!(listed(&a, simkl)[2].title, "On Simkl");
        assert!(!is_arranged(&a, false) && !is_arranged(&a, true));
    }

    #[test]
    fn a_section_moves_and_the_others_keep_their_order() {
        let a = with_moved(&Arrangement::default(), ALL, SERVICES, LIBRARY);
        assert_eq!(keys(&a, ALL), [SERVICES, LIBRARY, LISTS, REQUEST]);
        assert!(is_arranged(&a, false));
        assert!(is_above(&a, SERVICES, REQUEST));
        assert!(!is_above(&Arrangement::default(), SERVICES, REQUEST));
        assert!(!is_arranged(&with_moved(&a, ALL, SERVICES, REQUEST), false));
    }

    #[test]
    fn apart_the_services_start_where_they_were_together() {
        let a = with_moved(&Arrangement::default(), ALL, SERVICES, LIBRARY);
        assert_eq!(keys(&a, SPLIT), [ANILIST, SIMKL, LIBRARY, LISTS, REQUEST]);
        let a = with_moved(&a, SPLIT, SIMKL, REQUEST);
        assert_eq!(keys(&a, SPLIT), [ANILIST, LIBRARY, LISTS, REQUEST, SIMKL]);
        assert_eq!(keys(&a, ALL), [SERVICES, LIBRARY, LISTS, REQUEST], "together again");
        let back = with_moved(&with_moved(&Arrangement::default(), SPLIT, ANILIST, LIBRARY), SPLIT, ANILIST, REQUEST);
        assert!(!is_arranged(&back, true));
        assert_eq!(places(&back, true).len(), 5);
    }

    #[test]
    fn apart_the_services_keep_their_places_while_one_is_away() {
        let a = with_moved(&Arrangement::default(), SPLIT, ANILIST, LISTS);
        assert_eq!(keys(&a, SPLIT), [LIBRARY, ANILIST, LISTS, REQUEST, SIMKL]);
        for one in [ALL, Sources { anilist: false, ..SPLIT }] {
            let b = with_moved(&a, one, REQUEST, LISTS);
            assert_eq!(keys(&b, one), [LIBRARY, SERVICES, REQUEST, LISTS]);
            assert_eq!(keys(&b, SPLIT), [LIBRARY, ANILIST, REQUEST, LISTS, SIMKL]);
        }
    }

    #[test]
    fn a_section_that_is_away_keeps_its_place() {
        let no_seerr = Sources { seerr: false, ..ALL };
        let a = with_moved(&Arrangement::default(), no_seerr, SERVICES, LISTS);
        assert_eq!(keys(&a, no_seerr), [LIBRARY, SERVICES, LISTS]);
        assert_eq!(keys(&a, ALL), [LIBRARY, SERVICES, LISTS, REQUEST]);
    }

    #[test]
    fn a_strange_settings_file_still_has_every_section_once() {
        let a = Arrangement { order: ["services", "nonsense", "services"].map(String::from).to_vec(), hidden: Vec::new() };
        let mut order = order(&a);
        order.sort();
        assert_eq!(order, ["anilist", "library", "lists", "request", "services", "simkl"]);
    }
}
