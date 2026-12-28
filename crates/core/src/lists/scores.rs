//! What Simkl's lists and catalogue leave out: everyone's average score, for
//! the bubble on its covers, and the ids a title has elsewhere, which find
//! it in the library. Both are read from the title's own page, which Simkl
//! doesn't count towards the daily limit. A few at a time, for the open list
//! or page, and then they are kept.
//!
//! The app reads them in a loop of its own: after [`want`] or [`resume`] says
//! so, [`next`], [`ask`] and [`take`] until `next` has nothing left.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use store::Store;
use trackers::Ids;
use trackers::simkl::{Catalog, Client, TitlePage};

use crate::again::note;
use crate::errors::log_failure;
use crate::tracking::{simkl_id, simkl_page_id};

const KEY: &str = "simkl_titles";
/// A score hardly moves: how long one is kept before it is read again.
const DAY: i64 = 24 * 3600;
const KEEP: i64 = 30 * DAY;
/// Pages read at the same time.
const TOGETHER: usize = 4;
/// The most that wait to be read.
const WAITING: usize = 300;
/// How long nothing is read after Simkl didn't answer; longer each time it
/// doesn't, up to fifteen times this.
const PAUSE: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// 0 to 100; 0 when nobody rated it.
    #[serde(rename = "s")]
    pub score: u8,
    /// Unix seconds.
    #[serde(rename = "t")]
    at: i64,
    #[serde(rename = "i", default)]
    pub ids: Ids,
    /// Its page couldn't be read: nothing is known of it.
    #[serde(rename = "b", default, skip_serializing_if = "std::ops::Not::not")]
    broken: bool,
    /// Left out of what the app suggests by itself.
    #[serde(rename = "a", default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
}

impl Known {
    fn new(rating: f64, ids: Ids, at: i64) -> Known {
        Known { score: (rating * 10.0).round().clamp(0.0, 100.0) as u8, at, ids, broken: false, adult: false }
    }

    fn of(p: TitlePage, at: i64) -> Known {
        Known { adult: p.is_adult(), ..Known::new(p.rating.map_or(0.0, |r| r.0), p.ids, at) }
    }
}

/// By card id.
type All = HashMap<String, Known>;

#[derive(Default)]
struct Scores {
    /// `None` until the store was read.
    known: Option<All>,
    /// Still to be read, the next one last.
    waiting: Vec<(Catalog, u64)>,
    reading: bool,
    /// Simkl didn't answer: [`resume`] goes on.
    paused: bool,
    /// How often in a row it didn't.
    failures: u32,
}

static SCORES: Mutex<Option<Scores>> = Mutex::new(None);

fn with<T>(store: &Store, f: impl FnOnce(&mut Scores, &mut All) -> T) -> T {
    let mut all = SCORES.lock().unwrap_or_else(|e| e.into_inner());
    let s = all.get_or_insert_default();
    let mut known = s.known.take().unwrap_or_else(|| {
        let kept = store.get(KEY).unwrap_or_else(|e| {
            log::warn!("couldn't read what is kept of Simkl titles: {e}");
            None
        });
        kept.unwrap_or_default()
    });
    let out = f(s, &mut known);
    s.known = Some(known);
    out
}

fn keep(store: &Store, known: &All) {
    log_failure("keeping what Simkl said of its titles", store.set(KEY, known));
}

/// The average of the title with this card id, 0 to 100, if it was read.
pub fn known(store: &Store, id: &str) -> Option<u32> {
    with(store, |_, known| known.get(id).map(|s| u32::from(s.score)).filter(|s| *s > 0))
}

/// What the page of the title with this card id said, if it was read.
pub fn page(store: &Store, id: &str) -> Option<Known> {
    with(store, |_, known| known.get(id).filter(|k| !k.broken).cloned())
}

/// Puts `ids` that need reading before what waits already.
fn queue(waiting: &mut Vec<(Catalog, u64)>, ids: Vec<(Catalog, u64)>, known: &All, now: i64) {
    let fresh = |id: &(Catalog, u64)| known.get(&simkl_page_id(id.0, id.1)).is_some_and(|s| now - s.at < KEEP);
    let new: Vec<_> = ids.into_iter().filter(|id| !fresh(id)).take(WAITING).collect();
    waiting.retain(|id| !new.contains(id) && !fresh(id));
    waiting.extend(new.into_iter().rev());
    let over = waiting.len().saturating_sub(WAITING);
    waiting.drain(..over);
}

/// Has the pages that aren't known of the titles with these card ids read, in
/// this order. True if the reading has to be started.
pub fn want<'a>(store: &Store, ids: impl IntoIterator<Item = &'a str>) -> bool {
    let ids: Vec<_> = ids.into_iter().filter_map(simkl_id).collect();
    with(store, |s, known| {
        queue(&mut s.waiting, ids, known, store::unix_now());
        let start = !s.paused && !s.reading && !s.waiting.is_empty();
        s.reading |= start;
        start
    })
}

/// A while after Simkl didn't answer: true if there is more to read.
/// `connected`: whether Simkl still is.
pub fn resume(store: &Store, connected: bool) -> bool {
    with(store, |s, _| {
        s.paused = false;
        if !connected {
            s.waiting.clear();
        }
        s.reading = !s.waiting.is_empty();
        s.reading
    })
}

/// The next few to [`ask`] for. None are left when it is empty, and then the
/// reading is over.
pub fn next(store: &Store) -> Vec<(Catalog, u64)> {
    with(store, |s, known| {
        let from = s.waiting.len().saturating_sub(TOGETHER);
        let next: Vec<_> = s.waiting.drain(from..).rev().collect();
        s.reading = !next.is_empty();
        if next.is_empty() {
            keep(store, known);
        }
        next
    })
}

/// Titles' pages by card id, as Simkl answered.
pub type Pages = Vec<(String, trackers::Result<TitlePage>)>;

pub async fn ask(client: &Client, titles: Vec<(Catalog, u64)>) -> Pages {
    let mut asked = tokio::task::JoinSet::new();
    for (catalog, id) in titles {
        let client = client.clone();
        asked.spawn(async move { (simkl_page_id(catalog, id), client.title_page(catalog, id).await) });
    }
    asked.join_all().await
}

/// What came of [`ask`].
pub struct Taken {
    pub found: Vec<(String, Known)>,
    /// Simkl doesn't answer: [`resume`] after this long.
    pub wait: Option<Duration>,
}

/// Keeps what these pages say.
pub fn take(store: &Store, pages: Pages) -> Taken {
    let now = store::unix_now();
    let (mut found, mut broken) = (Vec::new(), Vec::new());
    let mut failed = false;
    let mut again = Vec::new();
    for (id, page) in pages {
        match page {
            Ok(p) => found.push((id, Known::of(p, now))),
            Err(trackers::Error::NotFound(_)) => found.push((id, Known::new(0.0, Ids::default(), now))),
            // This page's own trouble: what is known of it stays, it is
            // asked again tomorrow, and the others go on.
            Err(e @ (trackers::Error::Decode(_) | trackers::Error::Http { .. })) => {
                log::info!("simkl score of {id}: {e}");
                broken.push(id);
            }
            Err(e) => {
                log::info!("simkl score: {e}");
                failed = true;
                again.extend(simkl_id(&id));
            }
        }
    }
    // All of them: it is Simkl.
    failed |= found.is_empty() && broken.len() > 1;
    let wait = with(store, |s, known| {
        known.extend(found.iter().cloned());
        for id in broken {
            known.entry(id).or_insert(Known { broken: true, ..Known::new(0.0, Ids::default(), 0) }).at = now - KEEP + DAY;
        }
        if !failed {
            s.failures = 0;
            return None;
        }
        s.failures += 1;
        s.waiting.extend(again);
        s.reading = false;
        s.paused = true;
        keep(store, known);
        Some(PAUSE * s.failures.min(15))
    });
    Taken { found, wait }
}

/// Reads the pages of these titles that aren't known yet, all at once, for
/// a row that needs them before it shows. Fails if Simkl didn't answer.
pub async fn read(store: &Store, client: &Client, ids: impl IntoIterator<Item = (Catalog, u64)>) -> trackers::Result<()> {
    let new = ids.into_iter().filter(|(catalog, id)| page(store, &simkl_page_id(*catalog, *id)).is_none());
    let pages = ask(client, new.collect()).await;
    let now = store::unix_now();
    let mut result = Ok(());
    let mut found = Vec::new();
    for (id, page) in pages {
        match page {
            Ok(p) => found.push((id, Known::of(p, now))),
            // This page's own trouble.
            Err(e @ (trackers::Error::NotFound(_) | trackers::Error::Decode(_) | trackers::Error::Http { .. })) => log::info!("simkl page of {id}: {e}"),
            Err(e) => result = Err(e),
        }
    }
    if !found.is_empty() {
        with(store, |_, known| {
            known.extend(found);
            keep(store, known);
        });
    }
    result
}

/// The average of a title for its own page, 1 to 100. Read again once it is
/// old; if that fails, the old one stays.
pub async fn average(store: &Store, client: &Client, catalog: Catalog, id: u64) -> Option<u32> {
    let key = simkl_page_id(catalog, id);
    let now = store::unix_now();
    let (old, fresh) = with(store, |_, known| {
        let Some(k) = known.get(&key) else { return (None, false) };
        // A new title gets its first ratings within days.
        let keep = if k.score == 0 { DAY } else { KEEP };
        (Some(u32::from(k.score)).filter(|s| *s > 0), now - k.at < keep)
    });
    if fresh {
        return old;
    }
    let page = match client.title_page(catalog, id).await {
        // A status line calls an anime a show, or a film.
        Err(trackers::Error::NotFound(_)) if catalog != Catalog::Anime => client.title_page(Catalog::Anime, id).await,
        page => page,
    };
    let new = match page {
        Ok(p) => Known::of(p, now),
        Err(trackers::Error::NotFound(_)) => Known::new(0.0, Ids::default(), now),
        Err(e) => {
            log::info!("simkl average of {key}: {e}");
            note(&e);
            return old;
        }
    };
    let score = u32::from(new.score);
    with(store, |_, known| {
        known.insert(key, new);
        keep(store, known);
    });
    Some(score).filter(|s| *s > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rating: f64, at: i64) -> Known {
        Known::new(rating, Ids::default(), at)
    }

    #[test]
    fn what_is_open_is_read_first_and_once() {
        let tv = |id| (Catalog::Tv, id);
        let known = All::from([("sk:tv:2".to_owned(), read(8.44, 1000)), ("sk:tv:4".to_owned(), read(7.0, 1000 - KEEP))]);
        let mut waiting = vec![tv(9), tv(3)];
        queue(&mut waiting, vec![tv(1), tv(2), tv(3), tv(4)], &known, 1000);
        // Taken from the end: 1, 3, 4 (too old), then what waited before.
        assert_eq!(waiting, [tv(9), tv(4), tv(3), tv(1)]);
        queue(&mut waiting, (100..100 + WAITING as u64 + 5).map(tv).collect(), &known, 1000);
        assert_eq!((waiting.len(), waiting.last()), (WAITING, Some(&tv(100))));
    }

    #[test]
    fn a_score_reads_as_everywhere() {
        assert_eq!(super::super::bubble("Simkl", Some(u32::from(read(8.44, 0).score))), "8.4");
        assert_eq!(super::super::bubble("Simkl", Some(u32::from(read(0.0, 0).score))), "");
    }
}
