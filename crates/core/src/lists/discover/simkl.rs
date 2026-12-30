//! Simkl's rows: what is trending among films, shows and anime, titles like
//! the ones the user rated highest, what comes out soon, and the best rated.
//!
//! Most of it is free: the trending and calendar files and the titles' own
//! pages don't count towards the user's daily limit. Only Top rated is
//! asked for, once per kind.

use crate::dates::{self, Date};
use futures_util::future::join_all;
use trackers::simkl::{Browse, Found, Linked, Order};

use super::*;

/// Liked titles whose pages are read for what to watch next.
pub(super) const MAX_SOURCES: usize = 10;
/// More than fit the row, for those that are left out after their pages
/// were read.
const SPARE: usize = 5;
/// How far down a page's suggestions still count.
const SUGGESTIONS: usize = 12;

/// Titles of each kind in Coming soon.
const SOON_PER_KIND: usize = 7;

const KINDS: [Catalog; 3] = [Catalog::Movie, Catalog::Tv, Catalog::Anime];

/// The strip over the rows: the lists people look for.
pub(super) fn links() -> Vec<(String, String)> {
    [
        ("Trending", "movies:trending"),
        ("Top rated", "movies:top"),
        ("Popular movies", "movies:popular"),
        ("Popular series", "shows:popular"),
        ("Popular anime", "anime:popular"),
    ]
    .map(|(text, key)| (text.to_owned(), key.to_owned()))
    .to_vec()
}

fn kind(catalog: Catalog) -> Kind {
    match catalog {
        Catalog::Movie => Kind::Movie,
        Catalog::Tv => Kind::Show,
        Catalog::Anime => Kind::Anime,
    }
}

/// "For you": what the pages of the liked titles suggest. The first
/// suggestion of a page counts most, and one that several pages have counts
/// for each. Without anything already listed.
fn for_you(pages: Vec<(String, Vec<Linked>)>, listed: &HashMap<EntryId, Bucket>) -> Vec<(Linked, String)> {
    struct Acc {
        points: usize,
        best: usize,
        like: String,
        title: Linked,
    }
    let mut all: Vec<Acc> = Vec::new();
    for (like, suggested) in pages {
        for (i, title) in suggested.into_iter().take(SUGGESTIONS).enumerate() {
            let entry = EntryId::Simkl(title.catalog, title.id);
            if listed.contains_key(&entry) {
                continue;
            }
            let points = SUGGESTIONS - i;
            match all.iter_mut().find(|a| (a.title.catalog, a.title.id) == (title.catalog, title.id)) {
                Some(a) => {
                    a.points += points;
                    if points > a.best {
                        a.best = points;
                        a.like = like.clone();
                    }
                }
                None => all.push(Acc { points, best: points, like: like.clone(), title }),
            }
        }
    }
    // Stable: equal ones keep the order of the liked titles.
    all.sort_by_key(|a| std::cmp::Reverse(a.points));
    all.into_iter().take(ROW_LEN + SPARE).map(|a| (a.title, a.like)).collect()
}

fn found(l: Linked) -> Found {
    Found { id: l.id, title: l.title, year: l.year, anime_type: l.anime_type, ids: l.ids, poster: l.poster, ..Found::default() }
}

/// The day something comes out, where the user is if the hour is known.
fn day(date: &str) -> Option<Date> {
    dates::day_here(date).or_else(|| date.parse().ok())
}

/// "24 Dec · Movie", "3 Jan · Season 2".
fn soon_line(catalog: Catalog, f: &Found) -> Option<String> {
    let day = day(f.date.as_deref()?)?;
    let what = f.season.map_or_else(|| kind(catalog).name().to_owned(), |n| format!("Season {n}"));
    Some(format!("{} {} · {what}", day.day(), day.strftime("%b")))
}

/// What most people wait for in the next weeks, soonest first. As many of
/// each kind: shows have ten times the followers of films and anime.
fn coming_soon(kinds: Vec<Vec<(Catalog, Found)>>) -> Vec<(Catalog, Found)> {
    let mut all = Vec::new();
    for mut found in kinds {
        found.retain(|(_, f)| f.followers > 0);
        found.sort_by_key(|(_, f)| std::cmp::Reverse(f.followers));
        found.truncate(SOON_PER_KIND);
        all.extend(found);
    }
    all.sort_by(|(_, a), (_, b)| a.date.cmp(&b.date));
    all
}

/// One of each in turn, so no kind has the start of the row to itself.
fn mixed(lists: Vec<Vec<(Catalog, Found)>>) -> Vec<(Catalog, Found)> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    while out.len() < ROW_LEN {
        let before = out.len();
        out.extend(lists.iter_mut().filter_map(Iterator::next));
        if out.len() == before {
            break;
        }
    }
    out.truncate(ROW_LEN);
    out
}

/// The answers that came; the rest go to the log, and the first of them on.
struct Answers<'a> {
    device: &'a str,
    error: Option<String>,
    /// See [`Fetched::away`].
    away: bool,
    /// The rows they were for.
    missing: Vec<&'static str>,
}

impl Answers<'_> {
    fn take<T: Default>(&mut self, row: &'static str, what: &str, answer: trackers::Result<T>) -> T {
        answer.unwrap_or_else(|e| {
            log::warn!("Simkl discover, {what}: {e}");
            let text = tracker_error(Service::Simkl, &e, self.device);
            self.away &= says_away(Service::Simkl.name(), &text);
            self.error.get_or_insert(text);
            if !self.missing.contains(&row) {
                self.missing.push(row);
            }
            T::default()
        })
    }
}

fn trending_row(catalog: Catalog) -> &'static str {
    match catalog {
        Catalog::Movie => discover_rows::SIMKL_MOVIES,
        Catalog::Tv => discover_rows::SIMKL_SHOWS,
        Catalog::Anime => discover_rows::SIMKL_ANIME,
    }
}

pub(super) async fn fetch(
    app: &Arc<impl Host>,
    sources: Vec<(EntryId, String)>,
    matcher: impl Future<Output = Result<Arc<Matcher>, String>>,
    wanted: &Asked,
    device: &str,
) -> Result<Fetched, String> {
    let simkl = tracking::simkl_client().ok_or(SIMKL_NOT_CONNECTED)?;
    let simkl = &simkl;
    let today = dates::today().to_string();
    let today = today.as_str();
    let top = |catalog| Browse { catalog, order: Order::Score, genre: None, year: None, format: None, search: String::new() };
    // Every kind, or none when the row isn't asked for.
    let kinds = |row| if wanted.has(row) { KINDS.to_vec() } else { Vec::new() };
    let like = wanted.has(discover_rows::SIMKL_FOR_YOU);
    let liked = sources.iter().filter(|_| like).filter_map(|(entry, title)| match entry {
        EntryId::Simkl(catalog, id) => Some((*catalog, *id, title.clone())),
        EntryId::AniList(_) => None,
    });
    let (matcher, trending, upcoming, rated, pages) = tokio::join!(
        matcher,
        join_all(KINDS.into_iter().filter(|c| wanted.has(trending_row(*c))).map(|c| async move { (c, simkl.trending(c).await) })),
        join_all(kinds(discover_rows::SIMKL_SOON).into_iter().map(|c| simkl.upcoming(c, today))),
        // One after the other: these aren't Simkl's files.
        async {
            let mut out = Vec::new();
            for c in kinds(discover_rows::SIMKL_TOP) {
                out.push(simkl.browse(&top(c), 1).await);
            }
            out
        },
        join_all(liked.map(|(catalog, id, title)| async move { (title, simkl.title_page(catalog, id).await) })),
    );
    let matcher = matcher?;
    let mut answers = Answers { device, error: None, away: true, missing: Vec::new() };
    let pick = |catalog: Catalog, f: Found, lead: Option<String>| {
        let known = scores::page(app.store(), &EntryId::Simkl(catalog, f.id).card_id());
        matcher.simkl(catalog, f, known, lead)
    };

    let mut rows = Vec::new();
    for (catalog, found) in trending {
        let (key, plural) = (trending_row(catalog), kind(catalog).plural());
        rows.push(PickRow {
            key,
            detail: String::new(),
            more: format!("{plural}:trending"),
            picks: answers.take(key, "trending", found).into_iter().take(ROW_LEN).map(|f| pick(catalog, f, None)).collect(),
        });
    }

    let no_sources = sources.is_empty();
    // A liked title that Simkl dropped since is no failure of the row.
    let pages = pages
        .into_iter()
        .map(|(title, page)| (title, answers.take(discover_rows::SIMKL_FOR_YOU, "a liked title", page.map(|p| p.more).or_else(|e| if matches!(e, trackers::Error::NotFound(_)) { Ok(Vec::new()) } else { Err(e) }))))
        .collect();
    // Suggestions don't say what they are: their own pages do.
    let mut suggested = for_you(pages, &matcher.listed);
    answers.take(discover_rows::SIMKL_FOR_YOU, "a suggestion", scores::read(app.store(), simkl, suggested.iter().map(|(l, _)| (l.catalog, l.id))).await);
    suggested.retain(|(l, _)| scores::page(app.store(), &EntryId::Simkl(l.catalog, l.id).card_id()).is_some_and(|k| !k.adult));
    suggested.truncate(ROW_LEN);
    rows.push(PickRow {
        key: discover_rows::SIMKL_FOR_YOU,
        detail: String::new(),
        more: String::new(),
        picks: suggested.into_iter().map(|(l, like)| pick(l.catalog, found(l), Some(format!("Like {like}")))).collect(),
    });

    let tagged = |catalog, found: Vec<Found>| found.into_iter().map(move |f| (catalog, f)).collect::<Vec<_>>();
    let upcoming = KINDS.into_iter().zip(upcoming).map(|(c, found)| tagged(c, answers.take(discover_rows::SIMKL_SOON, "the calendar", found))).collect();
    let soon = coming_soon(upcoming).into_iter().map(|(catalog, f)| {
        let line = soon_line(catalog, &f);
        Pick { airing: Some("NOT_YET_RELEASED".into()), ..pick(catalog, f, line) }
    });
    rows.push(PickRow { key: discover_rows::SIMKL_SOON, detail: String::new(), more: String::new(), picks: soon.collect() });

    let rated: Vec<_> = KINDS.into_iter().zip(rated).map(|(c, page)| tagged(c, answers.take(discover_rows::SIMKL_TOP, "top rated", page).found)).collect();
    rows.push(PickRow {
        key: discover_rows::SIMKL_TOP,
        detail: String::new(),
        more: "movies:top".into(),
        picks: mixed(rated).into_iter().map(|(catalog, f)| pick(catalog, f, Some(kind(catalog).name().to_owned()))).collect(),
    });

    rows.retain(|r| wanted.has(r.key));
    if rows.iter().all(|r| r.picks.is_empty())
        && let Some(e) = answers.error
    {
        return Err(e);
    }
    let for_you = if no_sources { "Rate a few titles on Simkl, or finish some, and titles like them show up here." } else { "" };
    Ok(Fetched { summary: "Movies, series and anime".into(), note: String::new(), for_you: for_you.into(), rows, missing: answers.missing, away: answers.away, matched: matcher.is_whole() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(id: u64) -> Linked {
        Linked { id, catalog: Catalog::Tv, title: format!("T{id}"), year: None, anime_type: None, ids: Default::default(), poster: None, relation: None }
    }

    fn at(id: u64, followers: u32, date: &str) -> (Catalog, Found) {
        (Catalog::Tv, Found { id, followers, date: Some(date.into()), ..Found::default() })
    }

    #[test]
    fn what_several_liked_titles_suggest_comes_first() {
        let listed = HashMap::from([(EntryId::Simkl(Catalog::Tv, 3), Bucket::Planning)]);
        let pages = vec![("A".to_owned(), vec![linked(1), linked(2), linked(3)]), ("B".to_owned(), vec![linked(2), linked(4)])];
        let got: Vec<_> = for_you(pages, &listed).into_iter().map(|(l, like)| (l.id, like)).collect();
        assert_eq!(got, [(2, "B".to_owned()), (1, "A".to_owned()), (4, "B".to_owned())]);
    }

    #[test]
    fn soon_is_what_most_wait_for_by_day() {
        let mut shows: Vec<_> = (0..20).map(|i| at(i + 10, 500, "2027-01-02")).collect();
        shows.push(at(1, 9000, "2027-01-09"));
        shows.push(at(2, 0, "2027-01-01"));
        let got = coming_soon(vec![vec![at(3, 5, "2026-12-30")], shows]);
        assert_eq!(got.len(), SOON_PER_KIND + 1);
        assert_eq!((got.first().map(|g| g.1.id), got.last().map(|g| g.1.id)), (Some(3), Some(1)));
        assert!(got.iter().all(|g| g.1.id != 2), "nobody waits for it");
    }

    #[test]
    fn a_day_and_what_comes_then() {
        let film = Found { date: Some("2026-12-24".into()), ..Found::default() };
        assert_eq!(soon_line(Catalog::Movie, &film).as_deref(), Some("24 Dec · Movie"));
        let show = Found { date: Some("2027-01-03".into()), season: Some(2), ..Found::default() };
        assert_eq!(soon_line(Catalog::Tv, &show).as_deref(), Some("3 Jan · Season 2"));
        assert_eq!(soon_line(Catalog::Tv, &Found::default()), None);
    }

    #[test]
    fn top_rated_takes_turns() {
        let list = |c, ids: &[u64]| ids.iter().map(|&id| (c, Found { id, ..Found::default() })).collect::<Vec<_>>();
        let got: Vec<u64> = mixed(vec![list(Catalog::Movie, &[1, 2, 3]), list(Catalog::Tv, &[4]), list(Catalog::Anime, &[5, 6])]).into_iter().map(|t| t.1.id).collect();
        assert_eq!(got, [1, 4, 5, 2, 6, 3]);
    }
}
