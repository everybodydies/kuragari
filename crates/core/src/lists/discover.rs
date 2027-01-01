//! The rows of titles to find something new in, for My list's Discover and
//! the services' own. On AniList the season's and the next season's most
//! popular shows, what is trending, recommendations for the titles the user
//! scored highest ("For you"), and the best rated and most popular of all
//! time; Simkl's rows are in [`simkl`]. A strip of links, and each row's "See
//! all", go on to [`super::catalogue`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use trackers::anilist::{Browse, BrowseSort, Found, MAX_SOURCES, Recommendation, Season};
use trackers::simkl::Catalog;

use super::picks::{Matcher, Pick};
use super::{ANILIST_NOT_CONNECTED, Bucket, EntryId, Kind, Row, SIMKL_NOT_CONNECTED, scores, tracker_error};
use crate::again::{Again, said};
use crate::arrange::Arrangement;
use crate::away::{Trouble, says_away};
use crate::discover_rows;
use crate::tracking::{self, Host, Service};

mod simkl;

/// How long loaded rows are shown before they are read again. Simkl counts
/// some of the requests, and its rows move once a day.
pub fn ttl(service: Service) -> Duration {
    Duration::from_secs(match service {
        Service::Simkl => 6 * 3600,
        _ => 30 * 60,
    })
}

/// Cards per row.
const ROW_LEN: usize = 20;

/// One row of cards.
pub struct PickRow {
    /// Of [`crate::discover_rows`], which also names it.
    pub key: &'static str,
    /// After the name: "Fall 2026".
    pub detail: String,
    /// What "See all" opens in Browse; "" for none.
    pub more: String,
    pub picks: Vec<Pick>,
}

// ----- Picking -------------------------------------------------------------------------

/// The user's titles to ask for recommendations: highest scored first,
/// then (when few are scored) the most recently updated Completed and
/// Watching ones.
pub fn sources(rows: &[Row], service: Service) -> Vec<(EntryId, String)> {
    let most = if service == Service::AniList { MAX_SOURCES } else { simkl::MAX_SOURCES };
    let mut scored: Vec<&Row> = rows.iter().filter(|r| r.score.is_some_and(|s| s >= 60)).collect();
    scored.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| b.updated_at.cmp(&a.updated_at)));
    let mut recent: Vec<&Row> = rows
        .iter()
        .filter(|r| r.score.is_none() && matches!(r.bucket, Bucket::Completed | Bucket::Watching))
        .collect();
    recent.sort_by_key(|r| std::cmp::Reverse(r.updated_at));
    scored
        .into_iter()
        .chain(recent)
        .take(most)
        .map(|r| (r.entry, r.title.clone()))
        .collect()
}

/// "For you": recommendations summed over the user's sources, best first,
/// without anything already listed or recommended against.
fn for_you(recs: Vec<Recommendation>, listed: &HashMap<EntryId, Bucket>, titles: &HashMap<u64, String>) -> Vec<(Found, String)> {
    struct Acc {
        votes: i64,
        best: i32,
        like: u64,
        found: Found,
    }
    let mut acc: HashMap<u64, Acc> = HashMap::new();
    let mut order = Vec::new();
    for r in recs {
        let id = r.found.media.id;
        if r.rating <= 0 || listed.contains_key(&EntryId::AniList(id)) || r.found.media_list_entry.is_some() || titles.contains_key(&id) {
            continue;
        }
        let a = acc.entry(id).or_insert_with(|| {
            order.push(id);
            Acc { votes: 0, best: i32::MIN, like: r.source, found: r.found.clone() }
        });
        a.votes += i64::from(r.rating);
        if r.rating > a.best {
            a.best = r.rating;
            a.like = r.source;
        }
    }
    let mut picks: Vec<Acc> = order.into_iter().filter_map(|id| acc.remove(&id)).collect();
    // Stable: equal votes keep AniList's order.
    picks.sort_by_key(|a| std::cmp::Reverse(a.votes));
    picks
        .into_iter()
        .filter_map(|a| Some((a.found, titles.get(&a.like)?.clone())))
        .take(ROW_LEN)
        .collect()
}

// ----- Links ----------------------------------------------------------------------------

/// The season now, with its year.
pub fn this_season() -> (Season, i32) {
    let (year, month, _) = crate::dates::parts(crate::dates::today());
    (Season::of_month(month), year)
}

/// Opens the season: "season:FALL:2026".
pub fn season_key(season: Season, year: i32) -> String {
    format!("season:{}:{year}", season.name().to_ascii_uppercase())
}

/// "Fall 2026" and the key that opens it in Browse.
fn season_link((season, year): (Season, i32)) -> (String, String) {
    (format!("{} {year}", season.name()), season_key(season, year))
}

/// The strip over the rows of `services`, each link with the service that has
/// what it opens ([`super::catalogue`]).
pub fn links_of(services: &[Service]) -> Vec<(Service, String, String)> {
    let on = |service, links: Vec<(String, String)>| links.into_iter().map(move |(text, key)| (service, text, key));
    match (services.contains(&Service::AniList), services.contains(&Service::Simkl)) {
        (true, true) => {
            let anime = links(this_season()).into_iter().take(3).chain([("Top rated anime".to_owned(), "top".to_owned())]).collect();
            let rest = [("Top rated movies", "movies:top"), ("Popular movies", "movies:popular"), ("Popular series", "shows:popular")];
            on(Service::AniList, anime).chain(on(Service::Simkl, rest.map(|(text, key)| (text.to_owned(), key.to_owned())).to_vec())).collect()
        }
        (false, true) => on(Service::Simkl, simkl::links()).collect(),
        (true, false) => on(Service::AniList, links(this_season())).collect(),
        (false, false) => Vec::new(),
    }
}

/// The strip over the rows: the seasons around this one and the lists
/// people look for.
fn links(now: (Season, i32)) -> Vec<(String, String)> {
    let near = [-1, 0, 1].map(|by| season_link(now.0.step(now.1, by)));
    let rest = [("Top rated", "top"), ("Popular movies", "movies"), ("All anime", "all")];
    near.into_iter().chain(rest.map(|(text, key)| (text.to_owned(), key.to_owned()))).collect()
}

// ----- Reading --------------------------------------------------------------------------

/// One service's rows.
pub struct Fetched {
    pub summary: String,
    /// What to say of `missing`, unless the service is `away`, see [`Fetched::arrived`].
    pub note: String,
    /// Shown in place of For you when it couldn't be picked.
    pub for_you: String,
    pub rows: Vec<PickRow>,
    /// The rows that didn't load, or not all of them.
    pub missing: Vec<&'static str>,
    /// None of the requests for them was answered: the service can't be reached.
    pub away: bool,
    /// All were matched with the anime ID lists.
    pub matched: bool,
}

/// The rows a load asks for: all, or those that the last one missed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked(Option<Vec<&'static str>>);

impl Asked {
    /// What to ask for again after `last`: all of it if the rows that are
    /// there weren't all matched to the library.
    pub fn missed_by(last: Option<&Fetched>) -> Asked {
        Asked(last.filter(|f| f.matched && !f.missing.is_empty()).map(|f| f.missing.clone()))
    }

    pub fn is_all(&self) -> bool {
        self.0.is_none()
    }

    fn has(&self, key: &str) -> bool {
        self.0.as_ref().is_none_or(|keys| keys.contains(&key))
    }
}

impl Fetched {
    /// The answer to `wanted`, with what `old` had that it doesn't. `missed`:
    /// what the load noted, see [`crate::again::noting`].
    pub fn arrived(mut self, service: Service, wanted: &Asked, old: Option<Fetched>, missed: Option<Again>) -> Fetched {
        if let Some(old) = old {
            // Some of the old ones stay.
            if !wanted.is_all() || !self.missing.is_empty() {
                self.matched &= old.matched;
            }
            self.rows = merged(old.rows, self.rows, &self.missing);
        }
        self.note = match service {
            _ if self.missing.is_empty() || self.away => String::new(),
            Service::Simkl => said("Part of Discover didn't load. Refresh to try again.", missed),
            _ => said("Part of Discover couldn't be loaded or is from before. Refresh to try again.", missed),
        };
        self
    }
}

/// `new` in place of the rows it has. One that stayed empty because it
/// couldn't be read leaves what was there.
fn merged(old: Vec<PickRow>, new: Vec<PickRow>, missing: &[&'static str]) -> Vec<PickRow> {
    let (mut rows, mut new) = (old, new);
    new.retain(|n| !(n.picks.is_empty() && missing.contains(&n.key) && rows.iter().any(|o| o.key == n.key)));
    rows.retain(|o| new.iter().all(|n| n.key != o.key));
    rows.extend(new);
    rows
}

/// The rows that are a list of their own on AniList: key, what follows the name, "See all" key
/// and what to ask for.
fn catalogue(now: (Season, i32)) -> Vec<(&'static str, String, String, Browse)> {
    let popular = Browse { descending: true, ..Browse::default() };
    let next = now.0.step(now.1, 1);
    let season = |row: &'static str, at: (Season, i32)| {
        let (name, key) = season_link(at);
        (row, name, key, Browse { season: Some(at.0), year: Some(at.1), ..popular.clone() })
    };
    vec![
        season(discover_rows::ANILIST_SEASON, now),
        (discover_rows::ANILIST_TRENDING, String::new(), "trending".into(), Browse { sort: BrowseSort::Trending, ..popular.clone() }),
        season(discover_rows::ANILIST_NEXT, next),
        (discover_rows::ANILIST_TOP, String::new(), "top".into(), Browse { sort: BrowseSort::Score, ..popular.clone() }),
        (discover_rows::ANILIST_MOVIES, String::new(), "movies".into(), Browse { formats: vec!["MOVIE".into()], ..popular.clone() }),
    ]
}

/// Reads the rows of `service`. `sources`: see [`sources`]. `matcher`: the
/// [`Matcher::load`] for the service's lists.
pub async fn fetch(
    app: &Arc<impl Host>,
    service: Service,
    sources: Vec<(EntryId, String)>,
    matcher: impl Future<Output = Result<Arc<Matcher>, String>>,
    wanted: &Asked,
    device: &str,
) -> Result<Fetched, String> {
    match service {
        Service::AniList | Service::MyAnimeList => {
            let anilist = tracking::anilist_client().ok_or(ANILIST_NOT_CONNECTED)?;
            fetch_anilist(anilist, sources, matcher, wanted, device).await
        }
        Service::Simkl => simkl::fetch(app, sources, matcher, wanted, device).await,
    }
}

/// AniList's rows as they were last known, to show while it is asked.
pub async fn last_known(sources: Vec<(EntryId, String)>, matcher: impl Future<Output = Result<Arc<Matcher>, String>>, device: &str) -> Result<Fetched, String> {
    let anilist = tracking::anilist_client().ok_or(ANILIST_NOT_CONNECTED)?.last_known();
    fetch_anilist(anilist, sources, matcher, &Asked::default(), device).await
}

async fn fetch_anilist(
    anilist: trackers::anilist::Client,
    sources: Vec<(EntryId, String)>,
    matcher: impl Future<Output = Result<Arc<Matcher>, String>>,
    wanted: &Asked,
    device: &str,
) -> Result<Fetched, String> {
    let now = this_season();
    let source_ids: Vec<u64> = sources.iter().filter_map(|s| s.0.anilist()).collect();
    let titles: HashMap<u64, String> = sources.into_iter().filter_map(|(entry, title)| Some((entry.anilist()?, title))).collect();
    let mut catalogue = catalogue(now);
    catalogue.retain(|c| wanted.has(c.0));
    let asked: Vec<Browse> = catalogue.iter().map(|c| c.3.clone()).collect();
    let (matcher, found, recs) = tokio::join!(
        matcher,
        async { if asked.is_empty() { Ok(Vec::new()) } else { anilist.browse_rows(&asked, ROW_LEN as u32).await } },
        async { if wanted.has(discover_rows::ANILIST_FOR_YOU) { anilist.recommendations(&source_ids).await.map(Some) } else { Ok(None) } },
    );
    let matcher = matcher?;
    for e in [found.as_ref().err(), recs.as_ref().err()].into_iter().flatten() {
        log::warn!("AniList discover: {e}");
    }
    let errors = [found.as_ref().err(), recs.as_ref().err()].map(|e| e.map(|e| tracker_error(Service::AniList, e, device)));
    let away = errors.iter().flatten().all(|e| says_away(Service::AniList.name(), e));
    let mut missing: Vec<&'static str> = Vec::new();
    if found.is_err() {
        missing.extend(catalogue.iter().map(|c| c.0));
    }
    if recs.is_err() {
        missing.push(discover_rows::ANILIST_FOR_YOU);
    }
    // What failed stays as it was last known, if it is.
    let last = anilist.last_known();
    let found = match found {
        Err(_) => last.browse_rows(&asked, ROW_LEN as u32).await,
        ok => ok,
    };
    let recs = match recs {
        Err(_) => last.recommendations(&source_ids).await.map(Some),
        ok => ok,
    };

    let mut rows: Vec<PickRow> = catalogue
        .into_iter()
        .zip(found.unwrap_or_default())
        .map(|((key, detail, more, _), found)| PickRow { key, detail, more, picks: found.into_iter().map(|f| matcher.pick(f, None)).collect() })
        .collect();
    if let Ok(Some(recs)) = recs {
        let picks = for_you(recs, &matcher.listed, &titles)
            .into_iter()
            .map(|(f, like)| matcher.pick(f, Some(format!("Like {like}"))))
            .collect();
        rows.push(PickRow { key: discover_rows::ANILIST_FOR_YOU, detail: String::new(), more: String::new(), picks });
    }
    if rows.iter().all(|r| r.picks.is_empty())
        && let Some(e) = errors.into_iter().flatten().next()
    {
        return Err(e);
    }
    let for_you = if titles.is_empty() {
        "Score a few anime on AniList, or finish some, and titles like them show up here.".to_string()
    } else {
        String::new()
    };
    Ok(Fetched { summary: format!("{} {} season", now.0.name(), now.1), note: String::new(), for_you, rows, missing, away, matched: matcher.is_whole() })
}

// ----- Together -------------------------------------------------------------------------

/// A row as it shows.
pub struct ShownRow<'a> {
    /// "This season · Fall 2026"
    pub title: String,
    pub key: &'static str,
    /// See [`PickRow::more`].
    pub more: &'a str,
    pub service: Service,
    pub picks: Vec<&'a Pick>,
}

/// For a refresh by hand: AniList itself is asked next time, not what is kept.
pub fn refresh() {
    crate::tracking::refresh_anilist(trackers::anilist::Refresh::Discover);
}

/// The rows of the services in use, as one page.
pub struct Shown<'a> {
    pub rows: Vec<ShownRow<'a>>,
    pub summary: String,
    pub trouble: Trouble,
    /// See [`Fetched::for_you`].
    pub for_you: String,
    /// Why there is no row at all, or "".
    pub none: &'static str,
}

/// What shows of the rows in the user's order, without those that are off.
/// `loaded` has every service in use, `None` for one whose rows aren't there.
/// `error`: why the last load of a service's rows, or of its lists before them, failed, or "".
pub fn shown<'a>(arrangement: &Arrangement, loaded: &[(Service, Option<&'a Fetched>)], error: impl Fn(Service) -> String) -> Shown<'a> {
    let services: Vec<Service> = loaded.iter().map(|l| l.0).collect();
    let both = services.len() > 1;
    let mut on = discover_rows::ordered(arrangement, &services);
    on.retain(|r| arrangement.shows(r.key));
    let mut rows: Vec<(usize, ShownRow)> = Vec::new();
    let (mut summary, mut trouble, mut for_you) = (String::new(), Trouble::default(), String::new());
    for &(service, fetched) in loaded {
        let error = error(service);
        let Some(f) = fetched else {
            if !error.is_empty() {
                // It has no rows to say it in.
                trouble.add(&format!("{}'s part of Discover didn't load. {error}", service.name()));
            }
            continue;
        };
        for r in &f.rows {
            let Some(at) = on.iter().position(|o| o.key == r.key) else { continue };
            let name = on[at].title;
            let title = if r.detail.is_empty() { name.to_owned() } else { format!("{name} · {}", r.detail) };
            // AniList has the anime.
            let picks: Vec<&Pick> = r.picks.iter().filter(|p| !both || service == Service::AniList || !matches!(p.entry, EntryId::Simkl(Catalog::Anime, _))).collect();
            if !picks.is_empty() {
                rows.push((at, ShownRow { title, key: r.key, more: &r.more, service, picks }));
            }
        }
        if summary.is_empty() {
            summary.clone_from(&f.summary);
        }
        trouble.gone |= f.away && !f.missing.is_empty();
        trouble.add(if error.is_empty() { &f.note } else { &error });
        if !both && on.iter().any(|r| matches!(r.key, discover_rows::ANILIST_FOR_YOU | discover_rows::SIMKL_FOR_YOU)) {
            for_you.clone_from(&f.for_you);
        }
    }
    let none = match (rows.is_empty() && for_you.is_empty(), on.is_empty()) {
        (false, _) => "",
        (true, true) => "Every row is turned off.",
        (true, false) if arrangement.hidden.is_empty() => "There are no titles right now.",
        (true, false) => "The rows that are turned on have no titles right now.",
    };
    if both {
        summary = "Movies, series and anime".into();
    }
    rows.sort_by_key(|r| r.0);
    Shown { rows: rows.into_iter().map(|r| r.1).collect(), summary, trouble, for_you, none }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trackers::anilist::{ListMedia, ListRef, ListStatus};

    fn found(id: u64, entry: Option<ListStatus>) -> Found {
        let media: ListMedia = serde_json::from_value(serde_json::json!({
            "id": id, "episodes": 12, "format": "TV", "status": "FINISHED", "seasonYear": 2024,
            "title": { "userPreferred": format!("Show {id}") }
        }))
        .unwrap();
        Found { media, media_list_entry: entry.map(|status| ListRef { id: 1, status: Some(status), progress: None, score: None }), is_adult: false }
    }

    fn rec(source: u64, rating: i32, id: u64) -> Recommendation {
        Recommendation { source, rating, found: found(id, None) }
    }

    #[test]
    fn what_was_missed_is_asked_for_again_and_joins_the_rest() {
        let pick = |id| crate::lists::picks::pick_of(found(id, None), None, &HashMap::new(), &Default::default(), None, |_| false);
        let row = |key, ids: &[u64]| PickRow { key, detail: String::new(), more: String::new(), picks: ids.iter().map(|id| pick(*id)).collect() };
        let fetched = |rows, missing| Fetched { summary: String::new(), note: String::new(), for_you: String::new(), rows, missing, away: false, matched: true };
        let (top, soon) = (discover_rows::SIMKL_TOP, discover_rows::SIMKL_SOON);
        let shown = |f: &Fetched| f.rows.iter().map(|r| (r.key, r.picks.iter().filter_map(|p| p.entry.anilist()).collect::<Vec<_>>())).collect::<Vec<_>>();

        // A row that failed keeps what it had.
        let old = fetched(vec![row(top, &[1]), row(soon, &[2])], vec![]);
        let f = fetched(vec![row(top, &[3]), row(soon, &[])], vec![soon]).arrived(Service::Simkl, &Asked::default(), Some(old), None);
        assert_eq!(shown(&f), [(soon, vec![2]), (top, vec![3])]);
        assert!(f.note.ends_with("Refresh to try again."), "{}", f.note);

        let all = |f: &Fetched, other: &str| {
            let loaded = [(Service::AniList, None), (Service::Simkl, Some(f))];
            super::shown(&Arrangement::default(), &loaded, |s| if s == Service::AniList { other.into() } else { String::new() }).trouble
        };
        assert_eq!(all(&f, "AniList can't be reached."), Trouble { gone: true, says: f.note.clone() });
        assert_eq!(all(&Fetched { note: String::new(), away: true, rows: vec![], missing: vec![soon], ..fetched(vec![], vec![]) }, "AniList is busy."), Trouble {
            gone: true,
            says: "AniList's part of Discover didn't load. AniList is busy.".into()
        });

        let wanted = Asked::missed_by(Some(&f));
        assert!(wanted.has(soon) && !wanted.has(top) && !wanted.is_all());
        let f = fetched(vec![row(soon, &[4])], vec![]).arrived(Service::Simkl, &wanted, Some(f), None);
        assert_eq!((shown(&f), f.note.as_str()), (vec![(top, vec![3]), (soon, vec![4])], ""));
        // Without the anime ID lists, all of them are matched anew.
        assert!(Asked::missed_by(Some(&Fetched { missing: vec![soon], matched: false, ..f })).is_all());
    }

    #[test]
    fn for_you_sums_votes_and_skips_listed() {
        let listed = HashMap::from([(EntryId::AniList(30), Bucket::Planning)]);
        let titles = HashMap::from([(1, "A".to_string()), (2, "B".to_string())]);
        let mut recs = vec![
            rec(1, 50, 10),
            rec(2, 40, 10), // 10 has 90 votes in all, liked most for A
            rec(1, 70, 20),
            rec(2, 5, 30),  // listed
            rec(1, -3, 40), // voted down
            rec(2, 9, 2),   // one of the sources themselves
        ];
        let mut on_list = rec(1, 100, 50);
        on_list.found.media_list_entry = Some(ListRef { id: 9, status: Some(ListStatus::Dropped), progress: None, score: None });
        recs.push(on_list);
        let got: Vec<(u64, String)> = for_you(recs, &listed, &titles).into_iter().map(|(f, l)| (f.media.id, l)).collect();
        assert_eq!(got, vec![(10, "A".to_string()), (20, "A".to_string())]);
    }

    #[test]
    fn sources_prefer_scores_then_recent() {
        let mut a = crate::lists::tests::row(Bucket::Completed);
        a.entry = EntryId::AniList(1);
        a.score = Some(90);
        let mut b = a.clone();
        b.entry = EntryId::AniList(2);
        b.score = Some(40); // too low to count as liked
        let mut c = a.clone();
        c.entry = EntryId::AniList(3);
        c.score = None;
        c.updated_at = 50;
        let mut d = a.clone();
        d.entry = EntryId::AniList(4);
        d.score = None;
        d.bucket = Bucket::Planning;
        let ids: Vec<u64> = sources(&[a, b, c, d], Service::AniList).into_iter().filter_map(|s| s.0.anilist()).collect();
        assert_eq!(ids, vec![1, 3]);
    }

    #[test]
    fn links_cover_the_seasons_around_this_one() {
        let l = links((Season::Fall, 2026));
        let first: Vec<(&str, &str)> = l.iter().take(4).map(|(t, k)| (t.as_str(), k.as_str())).collect();
        assert_eq!(
            first,
            [("Summer 2026", "season:SUMMER:2026"), ("Fall 2026", "season:FALL:2026"), ("Winter 2027", "season:WINTER:2027"), ("Top rated", "top")]
        );
        let c = catalogue((Season::Fall, 2026));
        assert_eq!((c[2].1.as_str(), c[2].2.as_str()), ("Winter 2027", "season:WINTER:2027"));
    }
}
