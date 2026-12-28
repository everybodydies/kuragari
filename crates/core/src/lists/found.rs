//! Searching the user's lists by title, as they are loaded: the first part of
//! My list's search (the rest is in [`crate::title_search`]).

use std::cmp::Reverse;

use trackers::anilist::Title;
use trackers::simkl::Catalog;

use super::{BUCKETS, EntryId, Row, Target, simkl_anime, subtitle_for};
use crate::title_search::{Match, best, fold};
use crate::{match_fixes, my_list};

/// Every name AniList has for a title.
pub fn names(title: &Title) -> impl Iterator<Item = &str> {
    [&title.english, &title.romaji, &title.native].into_iter().filter_map(|n| n.as_deref())
}

/// The titles of `rows` that match, best first; among equals what is being
/// watched leads, then what changed last.
pub fn found_on_lists(rows: Vec<Row>, text: &str) -> Vec<Row> {
    let query = fold(text);
    let rank = |r: &Row| best(std::iter::once(&r.title).chain(&r.also).map(String::as_str), &query);
    let mut found: Vec<(Match, Row)> = rows.into_iter().filter_map(|r| Some((rank(&r)?, r))).collect();
    found.sort_by_key(|(m, r)| (*m, BUCKETS.iter().position(|b| *b == r.bucket), Reverse(r.updated_at)));
    found.into_iter().map(|(_, r)| r).collect()
}

/// The line of a title found on the lists starts with the list: "Watching · Ep
/// 5 of 12", "Planning · 2026".
pub fn found_line(r: &Row) -> String {
    let line = subtitle_for(r, false, false);
    match (r.rewatching, line.is_empty()) {
        // It says so itself.
        (true, false) => line,
        (_, true) => r.bucket.name().to_owned(),
        _ => format!("{} · {line}", r.bucket.name()),
    }
}

/// Whether `row` is the title `entry`, or the same anime on the other service.
pub fn is_entry(row: &Row, entry: EntryId) -> bool {
    row.entry == entry
        || match entry {
            EntryId::AniList(id) => simkl_anime(row).and_then(|a| match_fixes::with(|f| my_list::anilist_of(f, a))) == Some(id),
            EntryId::Simkl(catalog, id) => catalog == Catalog::Anime && row.simkl == Some(id),
        }
}

/// "On your lists" in the app's Search is a short row: My list's search has the
/// rest.
const SHORT_ROW: usize = 20;

/// That row: what of `rows` matches and the library lacks. `movies` and
/// `shows`: which of them are searched for.
pub fn lacking_on_lists(rows: Vec<Row>, text: &str, movies: bool, shows: bool) -> Vec<Row> {
    let wanted = |r: &Row| r.hit.is_none() && if r.movie { movies } else { shows };
    let mut found = found_on_lists(rows.into_iter().filter(wanted).collect(), text);
    found.truncate(SHORT_ROW);
    found
}

/// Whether `row` is the title Seerr found, so it doesn't show twice: by its
/// TMDB id (`media_type` is "movie" or "tv"), or for an anime without one by
/// any of its names, with a year of difference, as AniList and TMDB don't
/// always agree on it.
pub fn is_result(row: &Row, media_type: &str, tmdb: i32, title: &str, year: Option<i32>) -> bool {
    if row.target != Target::Search {
        return row.target.is(media_type, tmdb);
    }
    let (Some(a), Some(b)) = (row.year, year) else { return false };
    let title = fold(title);
    let mut names = std::iter::once(&row.title).chain(&row.also);
    row.movie == (media_type == "movie") && a.abs_diff(b) <= 1 && !title.is_empty() && names.any(|n| fold(n) == title)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::{Bucket, LibHit, Of};
    use super::super::tests::row;
    use super::*;

    const FILM: EntryId = EntryId::Simkl(Catalog::Movie, 5);
    const ANIME: EntryId = EntryId::Simkl(Catalog::Anime, 10);

    fn listed(entry: EntryId, title: &str, bucket: Bucket) -> Row {
        Row { entry, title: title.into(), ..row(bucket) }
    }

    #[test]
    fn the_lists_are_searched_by_every_name() {
        let frieren = Row { also: vec!["Sousou no Frieren".into(), "葬送のフリーレン".into()], ..listed(EntryId::AniList(1), "Frieren", Bucket::Completed) };
        let other = listed(FILM, "Sousou", Bucket::Dropped);
        for (text, found) in [("frieren", vec![EntryId::AniList(1)]), ("フリーレン", vec![EntryId::AniList(1)]), ("sousou", vec![FILM, EntryId::AniList(1)]), ("", vec![]), ("?", vec![])] {
            let got: Vec<EntryId> = found_on_lists(vec![frieren.clone(), other.clone()], text).iter().map(|r| r.entry).collect();
            assert_eq!(got, found, "{text:?}");
        }
    }

    #[test]
    fn what_is_being_watched_leads_among_equals() {
        let rows = vec![listed(FILM, "Dusk One", Bucket::Dropped), listed(ANIME, "Dusk Two", Bucket::Watching)];
        assert_eq!(found_on_lists(rows, "dusk")[0].entry, ANIME);
    }

    #[test]
    fn a_card_says_which_list_it_is_on() {
        assert_eq!(found_line(&row(Bucket::Watching)), "Watching · Ep 5 of 28");
        assert_eq!(found_line(&Row { rewatching: true, ..row(Bucket::Watching) }), "Rewatching · Ep 5 of 28");
        assert_eq!(found_line(&Row { year: None, airing: None, ..row(Bucket::Planning) }), "Planning");
    }

    #[test]
    fn the_short_row_has_what_the_library_lacks() {
        let hit = LibHit { id: "1".into(), kind: "movie", poster: None, favourite: false, read: Instant::now() };
        let had = Row { hit: Some(hit), ..listed(FILM, "Dusk", Bucket::Planning) };
        let rows: Vec<Row> = (0..50).map(|i| Row { movie: i % 2 == 0, ..listed(EntryId::AniList(i), &format!("Dusk {i}"), Bucket::Planning) }).chain([had]).collect();
        let row = lacking_on_lists(rows.clone(), "dusk", true, true);
        assert!(row.len() == SHORT_ROW && row.iter().all(|r| r.hit.is_none()));
        assert!(lacking_on_lists(rows, "dusk", true, false).iter().all(|r| r.movie));
    }

    #[test]
    fn a_result_is_a_listed_title_by_id_or_else_by_name_and_year() {
        let row = Row { target: Target::tv(7, Of::Show), ..listed(ANIME, "Dusk", Bucket::Planning) };
        assert!(is_result(&row, "tv", 7, "Another name", None));
        assert!(!is_result(&row, "movie", 7, "Dusk", Some(2023)));
        let row = Row { target: Target::Search, also: vec!["Yūgure".into(), "!".into()], ..row };
        for (kind, title, year, same) in [
            ("tv", "Yugure", Some(2024), true),
            ("movie", "Dusk", Some(2023), false),
            ("tv", "Dusk", Some(2026), false),
            ("tv", "Dusk", None, false),
            ("tv", "…", Some(2023), false),
        ] {
            assert_eq!(is_result(&row, kind, 1, title, year), same, "{title} {year:?}");
        }
    }
}
