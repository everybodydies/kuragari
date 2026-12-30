//! What the lists say about their titles, and in which order they are.

use super::{Bucket, Kind, Row};
use crate::tracking::{Service, names_of, score_text};

/// Sort orders for [`sort_rows`], by the menu's sort keys (see
/// `filters::lists_menu`).
pub const SORT_SCORE: i32 = 2;

pub const SORT_AVERAGE: i32 = 4;

/// Under the card title: "S2 · Ep 5 of 12", "2025 · Airing" or
/// "2019" (the scores are in the bubbles on the cover).
#[cfg(test)]
fn subtitle(r: &Row) -> String {
    subtitle_for(r, false, false)
}

/// "S2 · Ep 5 of 12", "2025 · Airing" or "2019"; a title the library lacks says "Watched 4 of 12" for
/// its progress, so it can't read as an episode count or an air date. So does
/// a show whose seasons are one entry: it counts them all. `mixed`: the list
/// has more than one kind of title, so the line names this one's.
pub fn subtitle_for(r: &Row, missing: bool, mixed: bool) -> String {
    let ep = if missing || r.kind == Kind::Show { "Watched" } else { "Ep" };
    let kind = mixed.then(|| r.kind.name().to_string());
    let season = r.season.map(|s| format!("S{s}"));
    let year = r.year.map(|y| y.to_string());
    let eps = |n: u32| if n == 1 { "1 ep".to_string() } else { format!("{} eps", super::about::thousands(n)) };
    let detail = match r.bucket {
        Bucket::Watching | Bucket::Paused | Bucket::Dropped if !r.movie => Some(match (r.progress, r.episodes) {
            (0, Some(t)) => format!("Not started · {}", eps(t)),
            (0, None) => "Not started".to_string(),
            (p, Some(t)) => format!("{ep} {p} of {t}"),
            (p, None) => format!("{ep} {p}"),
        }),
        Bucket::Planning => match r.airing.as_deref() {
            Some("RELEASING") => Some("Airing".into()),
            Some("NOT_YET_RELEASED") => Some("Not yet aired".into()),
            _ => None,
        },
        _ => None,
    };
    let lead = if r.bucket == Bucket::Watching && r.rewatching { Some("Rewatching".to_string()) } else { None };
    let parts: Vec<String> = match r.bucket {
        Bucket::Watching | Bucket::Paused | Bucket::Dropped if !r.movie => [lead, kind, season, detail].into_iter().flatten().collect(),
        _ => [season, year, kind, detail].into_iter().flatten().collect(),
    };
    parts.join(" · ")
}

/// What a card's line depends on besides its title.
#[derive(Debug, Clone, Copy, Default)]
pub struct Look {
    /// As in [`sort_index`].
    pub sort: i32,
    /// The list has more than one kind of title.
    pub mixed: bool,
}

/// The card line for the chosen sort: sorting by score says which titles
/// have none, as they come last. The cover has the score of the others.
pub fn card_subtitle(r: &Row, look: Look, missing: bool) -> String {
    let line = subtitle_for(r, missing, look.mixed);
    if look.sort != SORT_SCORE || r.score.is_some() {
        return line;
    }
    let score = "Not rated".to_string();
    // First, so a narrow card cuts off the rest instead.
    if line.is_empty() { score } else { format!("{score} · {line}") }
}

/// A score as its bubble has it, out of 100 on AniList ("84") and out of 10
/// on Simkl ("8.4"), or "" while there is none.
pub fn bubble(service: &str, score: Option<u32>) -> String {
    score.filter(|s| *s > 0).map(|s| score_text(service, s)).unwrap_or_default()
}

/// The menu's sort key as a [`sort_rows`] order, and whether that order
/// must be turned around for the direction picked.
pub fn sort_index(key: &str, descending: bool) -> (i32, bool) {
    // Each order's natural direction: newest, A to Z, best, furthest.
    let (sort, natural_descending) = match key {
        "title" => (1, false),
        "score" => (SORT_SCORE, true),
        "average" => (SORT_AVERAGE, true),
        "progress" => (3, true),
        _ => (0, true),
    };
    (sort, descending != natural_descending)
}

/// Orders one tab's rows by the chosen sort. `reverse` turns the main key
/// around only: unscored titles (and, by progress, titles with an unknown
/// episode total) stay last and ties stay newest first.
pub fn sort_rows(rows: &mut [&Row], sort: i32, reverse: bool) {
    use std::cmp::Ordering;
    let recent = |a: &Row, b: &Row| b.updated_at.cmp(&a.updated_at);
    let dir = |o: Ordering| if reverse { o.reverse() } else { o };
    match sort {
        1 => rows.sort_by(|a, b| dir(a.title.to_lowercase().cmp(&b.title.to_lowercase())).then_with(|| recent(a, b))),
        SORT_SCORE | SORT_AVERAGE => {
            // Simkl's titles nobody rated have an average of 0.
            let score = |r: &Row| if sort == SORT_SCORE { r.score } else { r.average.filter(|s| *s > 0) };
            rows.sort_by(|a, b| {
                let (a_score, b_score) = (score(a), score(b));
                a_score.is_none().cmp(&b_score.is_none()).then_with(|| dir(b_score.cmp(&a_score))).then_with(|| recent(a, b))
            });
        }
        3 => rows.sort_by(|a, b| {
            let unknown = |r: &Row| !r.episodes.is_some_and(|t| t > 0);
            unknown(a).cmp(&unknown(b)).then_with(|| dir(b.fraction().total_cmp(&a.fraction()).then_with(|| b.progress.cmp(&a.progress)))).then_with(|| recent(a, b))
        }),
        _ => rows.sort_by(|a, b| dir(recent(a, b))),
    }
}

/// Whose titles a list has, for the line beside its title.
pub struct Summary {
    /// (service, user name there)
    pub of: Vec<(Service, String)>,
}

impl Summary {
    /// "mia on AniList · 9 of 12 in your library".
    pub fn line(&self, have: usize, total: usize) -> String {
        let names: Vec<&str> = self.of.iter().map(|o| o.0.name()).collect();
        let services = names_of(&names);
        let user = self.of.first().map_or("", |o| o.1.as_str());
        // One name is only said if it is the user's on both.
        let one = !user.is_empty() && self.of.iter().all(|o| o.1.eq_ignore_ascii_case(user));
        let lead = if one { format!("{user} on {services}") } else { format!("On {services}") };
        match total {
            0 => lead,
            _ if have == total => format!("{lead} · All {total} in your library"),
            _ => format!("{lead} · {have} of {total} in your library"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::row;

    #[test]
    fn subtitles() {
        assert_eq!(subtitle(&row(Bucket::Watching)), "Ep 5 of 28");
        let mut r = row(Bucket::Watching);
        r.season = Some(2);
        r.rewatching = true;
        assert_eq!(subtitle(&r), "Rewatching · S2 · Ep 5 of 28");
        let mut r = row(Bucket::Paused);
        r.progress = 0;
        r.episodes = None;
        assert_eq!(subtitle(&r), "Not started");
        assert_eq!(subtitle(&row(Bucket::Completed)), "2023");
        let mut r = row(Bucket::Planning);
        r.airing = Some("NOT_YET_RELEASED".into());
        r.year = None;
        assert_eq!(subtitle(&r), "Not yet aired");
        let mut r = row(Bucket::Watching);
        r.movie = true;
        assert_eq!(subtitle(&r), "2023", "movies have no episode count");
        assert_eq!(card_subtitle(&row(Bucket::Watching), Look { sort: SORT_SCORE, mixed: false }, false), "Ep 5 of 28");
        let mut r = row(Bucket::Planning);
        r.score = None;
        assert_eq!(card_subtitle(&r, Look { sort: SORT_SCORE, mixed: false }, false), "Not rated · 2023");
        assert_eq!(card_subtitle(&row(Bucket::Completed), Look { sort: SORT_SCORE, mixed: false }, false), "2023");
        assert_eq!(card_subtitle(&row(Bucket::Watching), Look { sort: 0, mixed: false }, false), "Ep 5 of 28");
        assert_eq!(card_subtitle(&row(Bucket::Watching), Look { sort: 0, mixed: false }, true), "Watched 5 of 28");
    }

    #[test]
    fn a_mixed_list_names_each_kind() {
        let mixed = Look { sort: 0, mixed: true };
        let mut show = row(Bucket::Watching);
        show.kind = Kind::Show;
        assert_eq!(card_subtitle(&show, mixed, false), "Series · Watched 5 of 28", "all its seasons are one entry");
        assert_eq!(card_subtitle(&show, Look::default(), false), "Watched 5 of 28");
        let mut anime = row(Bucket::Watching);
        anime.season = Some(2);
        assert_eq!(card_subtitle(&anime, mixed, false), "Anime · S2 · Ep 5 of 28");
        let mut film = row(Bucket::Completed);
        (film.kind, film.movie) = (Kind::Movie, true);
        assert_eq!(card_subtitle(&film, mixed, false), "2023 · Movie");
    }

    #[test]
    fn sorting() {
        let mut a = row(Bucket::Watching);
        a.title = "beta".into();
        a.score = Some(70);
        a.progress = 20;
        a.updated_at = 1;
        let mut b = row(Bucket::Watching);
        b.title = "Alpha".into();
        b.score = None;
        b.progress = 2;
        b.updated_at = 3;
        let mut c = row(Bucket::Watching);
        c.title = "gamma".into();
        c.score = Some(90);
        c.episodes = None;
        c.updated_at = 2;
        let order = |sort| {
            let mut v = vec![&a, &b, &c];
            sort_rows(&mut v, sort, false);
            v.iter().map(|r| r.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(0), ["Alpha", "gamma", "beta"]);
        assert_eq!(order(1), ["Alpha", "beta", "gamma"]);
        assert_eq!(order(2), ["gamma", "beta", "Alpha"]);
        assert_eq!(order(3), ["beta", "Alpha", "gamma"], "unknown totals last");
        // Lowest score first still keeps the unscored title last.
        let mut v = vec![&a, &b, &c];
        sort_rows(&mut v, 2, true);
        assert_eq!(v.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["beta", "gamma", "Alpha"]);
        // Least watched first still keeps the unknown total last.
        let mut v = vec![&a, &b, &c];
        sort_rows(&mut v, 3, true);
        assert_eq!(v.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Alpha", "beta", "gamma"]);
    }

    #[test]
    fn sorting_by_the_average() {
        let titled = |title: &str, average, updated_at| Row { title: title.into(), average, updated_at, ..row(Bucket::Planning) };
        let rows = [
            titled("good", Some(84), 1),
            titled("nobody rated it", Some(0), 5),
            titled("best", Some(91), 2),
            titled("not known", None, 6),
            titled("good, newer", Some(84), 3),
        ];
        let order = |reverse| {
            let mut v: Vec<&Row> = rows.iter().collect();
            sort_rows(&mut v, SORT_AVERAGE, reverse);
            v.iter().map(|r| r.title.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(order(false), ["best", "good, newer", "good", "not known", "nobody rated it"], "not by the user's own score");
        assert_eq!(order(true), ["good, newer", "good", "best", "not known", "nobody rated it"], "without one: last both ways");
    }

    #[test]
    fn summaries() {
        let line = |of: &[(Service, &str)], have, total| Summary { of: of.iter().map(|o| (o.0, o.1.to_owned())).collect() }.line(have, total);
        assert_eq!(line(&[(Service::AniList, "mia")], 9, 12), "mia on AniList · 9 of 12 in your library");
        assert_eq!(line(&[(Service::AniList, "mia")], 3, 3), "mia on AniList · All 3 in your library");
        assert_eq!(line(&[(Service::AniList, "")], 0, 0), "On AniList");
        let both = |other| [(Service::AniList, "mia"), (Service::Simkl, other)];
        assert_eq!(line(&both("Mia"), 9, 12), "mia on AniList and Simkl · 9 of 12 in your library");
        assert_eq!(line(&both("other"), 0, 0), "On AniList and Simkl");
        let three = [(Service::AniList, "mia"), (Service::MyAnimeList, ""), (Service::Simkl, "mia")];
        assert_eq!(line(&three, 2, 11), "On AniList, MyAnimeList and Simkl · 2 of 11 in your library");
    }
}
