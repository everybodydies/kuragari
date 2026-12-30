//! The AniList and the Simkl lists in one. What is on MyAnimeList is part of
//! AniList's by now.

use std::collections::HashMap;

use trackers::simkl::Catalog;

use super::{EntryId, Kind, Row, Summary};
use crate::away::says_away;
use crate::match_fixes;
use crate::my_list::{AnimeOn, SimklAnime, linked};
use crate::tracking::Service;

/// `r` as an anime of Simkl's, if it is one.
pub fn simkl_anime(r: &Row) -> Option<SimklAnime> {
    match r.entry {
        EntryId::Simkl(Catalog::Anime, id) => Some(SimklAnime { id, movie: r.movie, anilist: r.anilist }),
        _ => None,
    }
}

/// One list of both. A title of only one of them stays as it is there.
fn merge(anilist: Vec<Row>, simkl: Vec<Row>) -> Vec<Row> {
    let on_anilist: HashMap<u64, usize> = anilist.iter().enumerate().filter_map(|(i, r)| Some((r.entry.anilist()?, i))).collect();
    let anime: Vec<SimklAnime> = simkl.iter().filter_map(simkl_anime).collect();
    let pairs = match_fixes::with(|fixes| linked(fixes, &on_anilist.keys().copied().collect(), &anime));
    let mut rows = anilist;
    for other in simkl {
        let pair = match other.entry {
            EntryId::Simkl(Catalog::Anime, id) => pairs.get(&id).and_then(|a| on_anilist.get(a)).copied(),
            _ => None,
        };
        match pair.and_then(|i| rows.get_mut(i)) {
            Some(row) => complete(row, other),
            None => rows.push(other),
        }
    }
    rows
}

/// What only Simkl knows about an anime that is on both.
fn complete(row: &mut Row, simkl: Row) {
    row.score = row.score.or(simkl.score);
    if let EntryId::Simkl(_, id) = simkl.entry {
        row.simkl = Some(id);
    }
    // Often the English one.
    row.also.push(simkl.title);
    if row.hit.is_none() && simkl.hit.is_some() {
        row.hit = simkl.hit;
        row.season = row.season.or(simkl.season);
    }
}

/// What the bar says of a service that didn't answer. `at`: when its titles
/// are from, if they show. `waiting`: changes kept for it.
fn silent(service: Service, error: &str, at: Option<&str>, waiting: usize) -> String {
    let name = service.name();
    let shown = match at {
        Some(at) => format!("Couldn't refresh your {name} titles. They are from {at}."),
        None => format!("Your {name} titles are missing. {error}"),
    };
    match waiting {
        0 => shown,
        1 => format!("{shown} A change of yours goes there when it answers again."),
        n => format!("{shown} {n} changes of yours go there when it answers again."),
    }
}

/// A service's lists as they were last loaded.
pub struct Listed {
    /// The user's name there.
    pub user: String,
    pub rows: Vec<Row>,
    /// See [`super::Fetched::note`].
    pub note: String,
    /// When they arrived ("21:04"), or [`SAVED_AT`].
    pub at: String,
}

/// Stands for the time of lists that were saved, by whichever start of the
/// app: "They are from before."
pub const SAVED_AT: &str = "before";

/// What there is of one service for [`one_list`].
pub struct Source {
    pub service: Service,
    /// `None` until it answered.
    pub listed: Option<Listed>,
    /// Why it didn't answer the last time, or "".
    pub error: String,
    /// How many changes wait for it.
    pub waiting: usize,
}

pub struct OneList {
    pub rows: Vec<Row>,
    pub summary: Summary,
    /// What couldn't be read or matched, or "".
    pub note: String,
    /// The services whose titles couldn't be read.
    pub silent: Vec<Service>,
    /// All of them can't be reached. Otherwise one answered, but with an error.
    pub away: bool,
}

/// My list out of `sources`. `from`: only this service's titles. `None` when
/// none of them has anything to show.
pub fn one_list(sources: Vec<Source>, from: Option<Service>, anime: AnimeOn) -> Option<OneList> {
    if sources.iter().all(|s| s.listed.is_none()) {
        return None;
    }
    let (mut anilist, mut simkl, mut of, mut notes, mut gone) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut away = true;
    for Source { service, listed, error, waiting } in sources {
        // The anime lists are AniList's, MyAnimeList's, or both in one.
        let alone = service == Service::AniList && anime.mal && !anime.anilist;
        let named = if alone { Service::MyAnimeList } else { service };
        if !error.is_empty() {
            gone.push(named);
            // The error can name either of them.
            away &= says_away(service.name(), &error) || says_away(named.name(), &error);
            notes.push(silent(named, &error, listed.as_ref().map(|l| l.at.as_str()), waiting));
        }
        // One that is picked but couldn't be read has an empty list, and the
        // note says why.
        let Some(listed) = listed else { continue };
        if error.is_empty() && !listed.note.is_empty() && notes.is_empty() {
            notes.push(listed.note);
        }
        if from.is_some_and(|f| f != service) {
            continue;
        }
        of.push((named, listed.user));
        if service == Service::AniList && anime.mal && !alone {
            // Whose list that one is isn't read here.
            of.push((Service::MyAnimeList, String::new()));
        }
        match service {
            Service::AniList | Service::MyAnimeList => anilist = listed.rows,
            Service::Simkl => {
                simkl = listed.rows;
                if !anime.on_simkl() {
                    simkl.retain(|r| r.kind != Kind::Anime);
                }
            }
        }
    }
    Some(OneList { rows: merge(anilist, simkl), summary: Summary { of }, note: notes.join(" "), away: away && !gone.is_empty(), silent: gone })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;
    use super::*;
    use super::super::{Bucket, Kind, LibHit};
    use super::super::tests::row;

    fn simkl(catalog: Catalog, id: u64, bucket: Bucket, anilist: Option<u64>) -> Row {
        let kind = match catalog {
            Catalog::Movie => Kind::Movie,
            Catalog::Tv => Kind::Show,
            Catalog::Anime => Kind::Anime,
        };
        Row { entry: EntryId::Simkl(catalog, id), anilist, kind, score: Some(70), ..row(bucket) }
    }

    fn anilist(id: u64, bucket: Bucket) -> Row {
        Row { entry: EntryId::AniList(id), ..row(bucket) }
    }

    fn on(rows: &[Row]) -> Vec<(EntryId, Bucket)> {
        rows.iter().map(|r| (r.entry, r.bucket)).collect()
    }

    #[test]
    fn an_anime_on_both_is_one_title_where_anilist_has_it() {
        let rows = merge(
            vec![anilist(1, Bucket::Planning), anilist(2, Bucket::Watching)],
            vec![simkl(Catalog::Anime, 10, Bucket::Watching, Some(1)), simkl(Catalog::Anime, 11, Bucket::Dropped, None), simkl(Catalog::Tv, 1, Bucket::Watching, None)],
        );
        assert_eq!(
            on(&rows),
            [
                (EntryId::AniList(1), Bucket::Planning),
                (EntryId::AniList(2), Bucket::Watching),
                (EntryId::Simkl(Catalog::Anime, 11), Bucket::Dropped),
                (EntryId::Simkl(Catalog::Tv, 1), Bucket::Watching),
            ]
        );
    }

    #[test]
    fn what_anilist_lacks_comes_from_simkl() {
        let hit = LibHit { id: "show".into(), kind: "series", poster: None, favourite: false, read: Instant::now() };
        let other = || Row { hit: Some(hit.clone()), ..simkl(Catalog::Anime, 10, Bucket::Watching, Some(1)) };
        let unscored = Row { score: None, ..anilist(1, Bucket::Watching) };
        let rows = merge(vec![unscored], vec![other()]);
        assert_eq!((rows[0].score, rows[0].hit.as_ref()), (Some(70), Some(&hit)));
        assert_eq!(merge(vec![anilist(1, Bucket::Watching)], vec![other()])[0].score, Some(85), "AniList's own goes first");
    }

    #[test]
    fn the_bar_says_who_is_silent() {
        assert_eq!(silent(Service::Simkl, "", Some("14:10"), 0), "Couldn't refresh your Simkl titles. They are from 14:10.");
        assert_eq!(
            silent(Service::Simkl, "Simkl can't be reached.", None, 1),
            "Your Simkl titles are missing. Simkl can't be reached. A change of yours goes there when it answers again."
        );
    }

    fn source(service: Service, rows: Option<Vec<Row>>, error: &str) -> Source {
        let listed = rows.map(|rows| Listed { user: "mika".into(), rows, note: "Some weren't checked.".into(), at: "14:10".into() });
        Source { service, listed, error: error.into(), waiting: 0 }
    }

    #[test]
    fn one_service_can_be_down() {
        let up = || source(Service::AniList, Some(vec![anilist(1, Bucket::Watching)]), "");
        let list = one_list(vec![up(), source(Service::Simkl, None, "Simkl can't be reached.")], None, AnimeOn::TOGETHER).unwrap();
        // MyAnimeList's titles come with AniList's.
        assert_eq!((list.rows.len(), list.summary.of.iter().map(|o| o.0).collect::<Vec<_>>()), (1, vec![Service::AniList, Service::MyAnimeList]));
        let alone = one_list(vec![up()], None, AnimeOn { anilist: false, simkl: false, ..AnimeOn::TOGETHER }).unwrap();
        assert_eq!(alone.summary.of, [(Service::MyAnimeList, "mika".to_owned())]);
        let down = source(Service::AniList, Some(vec![anilist(1, Bucket::Watching)]), "down");
        let alone = one_list(vec![down], None, AnimeOn { anilist: false, simkl: false, ..AnimeOn::TOGETHER }).unwrap();
        assert_eq!(alone.note, "Couldn't refresh your MyAnimeList titles. They are from 14:10.");
        assert_eq!(list.note, "Some weren't checked. Your Simkl titles are missing. Simkl can't be reached.");
        assert_eq!((list.silent, alone.silent), (vec![Service::Simkl], vec![Service::MyAnimeList]));
        assert_eq!((list.away, alone.away), (true, false));
        assert!(one_list(vec![source(Service::Simkl, None, "down")], None, AnimeOn::TOGETHER).is_none());
        // Picked, but it couldn't be read.
        let list = one_list(vec![up(), source(Service::Simkl, None, "down")], Some(Service::Simkl), AnimeOn::TOGETHER).unwrap();
        assert!(list.rows.is_empty() && !list.note.is_empty());
    }

    #[test]
    fn anime_shows_from_where_the_user_has_it() {
        let both = || {
            let simkl = vec![simkl(Catalog::Anime, 10, Bucket::Watching, None), simkl(Catalog::Tv, 1, Bucket::Watching, None)];
            vec![source(Service::AniList, Some(vec![anilist(1, Bucket::Planning)]), ""), source(Service::Simkl, Some(simkl), "")]
        };
        let rows = |from, anime| on(&one_list(both(), from, anime).unwrap().rows).into_iter().map(|r| r.0).collect::<Vec<_>>();
        let (a, s, tv) = (EntryId::AniList(1), EntryId::Simkl(Catalog::Anime, 10), EntryId::Simkl(Catalog::Tv, 1));
        assert_eq!(rows(None, AnimeOn::SEPARATELY), [a, s, tv]);
        assert_eq!(rows(None, AnimeOn::NOT_SIMKL), [a, tv]);
        assert_eq!(rows(Some(Service::Simkl), AnimeOn::TOGETHER), [s, tv]);
    }
}
