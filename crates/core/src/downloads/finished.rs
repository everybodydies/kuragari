//! "Delete when completed" without Simkl or AniList: Jellyfin's watched state
//! says when a show or season is done, and the app asks before it deletes
//! anything. A show that has ended and is fully watched is asked about as a
//! whole, a show still running by season, once the season is over. A season
//! that may still get episodes waits.

use super::*;
use crate::lists::about::thousands;

/// With nothing newer on the server, a season counts as over once its last
/// episode aired this long ago (weekly shows skip a week now and then).
const SEASON_OVER_DAYS: i64 = 14;

/// A show to look at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Waiting {
    /// (server id, user id) it was watched as.
    pub account: (String, String),
    /// The series id.
    pub key: String,
    pub title: String,
    pub seasons: Vec<Noted>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Noted {
    pub season: i32,
    /// The episode watched last (`""`: not known).
    pub episode: String,
    /// It had been watched before: ask only if it closes the season.
    pub again: bool,
}

/// The question on screen, with exactly the downloads a yes deletes.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub account: (String, String),
    pub key: String,
    pub title: String,
    /// The seasons it covers; empty: the whole show.
    pub seasons: Vec<i32>,
    pub ids: Vec<String>,
    pub bytes: u64,
    /// The show auto-downloads.
    pub synced: bool,
}

/// Adds a season to the shows waiting to be asked about.
pub fn note_season(list: &mut Vec<Waiting>, account: (String, String), key: String, title: String, noted: Noted) {
    let i = match list.iter().position(|w| w.key == key && w.account == account) {
        Some(i) => i,
        None => {
            list.push(Waiting { account, key, title, seasons: Vec::new() });
            list.len() - 1
        }
    };
    let seasons = &mut list[i].seasons;
    // A first watch isn't undone by watching another episode again.
    let again = noted.again && seasons.iter().find(|n| n.season == noted.season).is_none_or(|n| n.again);
    seasons.retain(|n| n.season != noted.season);
    seasons.push(Noted { again, ..noted });
}

/// Adds what is watched already, when asking is switched on. `shows`: from
/// [`watched_shows`].
pub fn note_shows(list: &mut Vec<Waiting>, account: &Account, shows: Vec<DoneShow>) {
    for (key, title, _, seasons) in shows {
        for (season, _) in seasons {
            note_season(list, account.clone(), key.clone(), title.clone(), Noted { season, ..Noted::default() });
        }
    }
}

/// Takes these notes off the list, unless something newer was watched.
pub fn forget_notes(list: &mut Vec<Waiting>, account: &Account, key: &str, notes: &[Noted]) {
    for w in list.iter_mut().filter(|w| w.key == key && w.account == *account) {
        w.seasons.retain(|n| !notes.contains(n));
    }
    list.retain(|w| !w.seasons.is_empty());
}

/// `ask` was answered, either way: it isn't asked again until something of
/// the season is watched again.
pub fn note_answer(list: &mut Vec<Waiting>, ask: &Ask) {
    for w in list.iter_mut().filter(|w| w.key == ask.key && w.account == ask.account) {
        w.seasons.retain(|n| !ask.seasons.is_empty() && !ask.seasons.contains(&n.season));
    }
    list.retain(|w| !w.seasons.is_empty());
}

impl Downloads {
    /// The question to ask about a waiting show, if it is finished, and the
    /// notes that are settled without one ([`forget_notes`]). `episodes`: the
    /// show's, if they were asked for just now. `synced`: it auto-downloads.
    pub async fn look_finished(
        &self,
        client: &Client,
        w: &Waiting,
        episodes: Option<Vec<Item>>,
        synced: bool,
    ) -> Result<(Option<Ask>, Vec<Noted>), jellyfin::Error> {
        let watched = |seasons: &[i32]| self.with_entries(|es| watched_downloads(es, &w.account, &w.key, seasons)).unwrap_or_default();
        // Nothing of it is downloaded, or the server has it no more.
        let over = || Ok((None, w.seasons.clone()));
        if watched(&[]).0.is_empty() {
            return over();
        }
        let episodes = match episodes {
            Some(e) => e,
            None => match client.episodes(&w.key, None).await {
                Ok(e) => e,
                Err(jellyfin::Error::NotFound(_)) => return over(),
                Err(e) => return Err(e),
            },
        };
        if self.is_held(&w.key, &w.account) {
            return Ok((None, Vec::new()));
        }
        // Watched here, which the server may not know yet.
        let mut here: HashSet<String> = w.seasons.iter().map(|n| n.episode.clone()).filter(|id| self.watched_now(id)).collect();
        self.with_entries(|es| {
            let ours = es.iter().filter(|e| e.played && e.belongs_to(&w.account) && group_key(&e.item) == w.key);
            here.extend(ours.map(|e| e.id.clone()));
        });
        // Whether the show has ended only matters once a season is watched.
        let mut title = w.title.clone();
        let mut v = judge(&episodes, &w.seasons, &here, true, now_unix());
        if !v.done.is_empty() {
            let series = match client.item(&w.key).await {
                Ok(s) => s,
                Err(jellyfin::Error::NotFound(_)) => return over(),
                Err(e) => return Err(e),
            };
            if series.status.as_deref() != Some("Ended") {
                v = judge(&episodes, &w.seasons, &here, false, now_unix());
            }
            if !series.name.is_empty() {
                title = series.name;
            }
        }
        let seasons = if v.whole { Vec::new() } else { v.done.clone() };
        let (ids, bytes) = if v.done.is_empty() { Default::default() } else { watched(&seasons) };
        // An old favourite, or nothing of it is downloaded.
        let settled =
            w.seasons.iter().filter(|n| !v.wait.contains(&n.season) && (ids.is_empty() || !v.done.contains(&n.season))).cloned().collect();
        let ask = (!ids.is_empty()).then(|| Ask { account: w.account.clone(), key: w.key.clone(), title, seasons, ids, bytes, synced });
        Ok((ask, settled))
    }
}

/// What the server's episodes say about the noted seasons.
#[derive(Debug, Default, PartialEq)]
pub struct Verdict {
    /// The show has ended and every episode is watched.
    pub whole: bool,
    /// Seasons watched and over.
    pub done: Vec<i32>,
    /// Seasons not all watched, or perhaps not over yet.
    pub wait: Vec<i32>,
}

/// `episodes`: the whole show in order. `watched_here`: watched, but the
/// server may not know yet. Specials don't count; episodes without a season
/// number do.
pub fn judge(episodes: &[Item], noted: &[Noted], watched_here: &HashSet<String>, ended: bool, now: i64) -> Verdict {
    let regular: Vec<&Item> = episodes.iter().filter(|e| e.parent_index_number != Some(0)).collect();
    let on_server = |e: &&&Item| e.location_type.as_deref() != Some("Virtual");
    let played = |e: &&Item| e.played() || watched_here.contains(&e.id);
    let last_of = |season: i32| {
        regular.iter().filter(on_server).filter(|e| season_of(e) == season).max_by_key(|e| e.index_number.unwrap_or(0))
    };
    let mut v = Verdict::default();
    for n in noted {
        // Watching an old favourite again isn't finishing the season.
        if n.again && last_of(n.season).is_none_or(|e| e.id != n.episode) {
            continue;
        }
        let mut season = regular.iter().filter(on_server).filter(|e| season_of(e) == n.season).peekable();
        if season.peek().is_none() {
            continue;
        }
        if !season.all(played) {
            v.wait.push(n.season);
            continue;
        }
        // More of it is announced.
        let to_come = regular
            .iter()
            .filter(|e| season_of(e) == n.season && !on_server(e))
            .any(|e| aired(e).is_none_or(|at| at > now));
        let newer = regular.iter().any(|e| season_of(e) > n.season);
        let aired_long_ago = last_of(n.season).and_then(|e| aired(e)).is_none_or(|at| at + SEASON_OVER_DAYS * DAY <= now);
        if ended || (!to_come && (newer || aired_long_ago)) {
            v.done.push(n.season);
        } else {
            v.wait.push(n.season);
        }
    }
    v.done.sort();
    v.whole = ended && !v.done.is_empty() && regular.iter().filter(on_server).all(played);
    v
}

/// When an episode aired (Unix time), else when it was added.
fn aired(e: &Item) -> Option<i64> {
    let date = e.premiere_date.as_deref().or(e.date_created.as_deref())?;
    crate::dates::unix(date)
}

/// The watched downloads a yes would delete: (ids, bytes).
pub fn watched_downloads(list: &[Entry], account: &(String, String), key: &str, seasons: &[i32]) -> (Vec<String>, u64) {
    let mut ids = Vec::new();
    let mut bytes = 0;
    for e in list {
        if e.item.kind == ItemKind::Episode
            && e.state == State::Done
            && e.seen()
            && !e.removed
            && e.belongs_to(account)
            && group_key(&e.item) == key
            && (seasons.is_empty() || seasons.contains(&season_of(&e.item)))
        {
            ids.push(e.id.clone());
            bytes += e.size();
        }
    }
    (ids, bytes)
}

/// The question.
pub fn finished_title(a: &Ask) -> String {
    let title = if a.title.is_empty() { "this series" } else { &a.title };
    match a.seasons.as_slice() {
        // Season 0 here: episodes without a season number.
        [] | [0] => format!("Finished with {title}?"),
        [s] => format!("Finished with season {s} of {title}?"),
        many => format!("Finished with {} seasons of {title}?", many.len()),
    }
}

/// What a yes deletes, and on its own line what becomes of auto-download.
pub fn finished_text(a: &Ask) -> String {
    let size = format_bytes(a.bytes);
    let what = match a.ids.len() {
        1 => format!("The watched episode takes up {size}."),
        n => format!("The {} watched episodes take up {size}.", thousands(n)),
    };
    match (a.synced, a.seasons.is_empty()) {
        (false, _) => what,
        (true, true) => format!("{what}\nDeleting them also turns off auto-download."),
        (true, false) => format!("{what}\nAuto-download stays on."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn every_watched_season_is_noted() {
        let me = ("server".to_owned(), "me".to_owned());
        let mut list = Vec::new();
        note_shows(&mut list, &me, vec![("show".into(), "Show".into(), false, vec![(1, Item::default()), (3, Item::default())])]);
        let noted: Vec<_> = list.iter().map(|w| (w.key.as_str(), w.seasons.iter().map(|n| n.season).collect::<Vec<_>>())).collect();
        assert_eq!(noted, [("show", vec![1, 3])]);
    }

    fn ep(season: i32, n: i32, played: bool, days_ago: i64) -> Item {
        let at = crate::dates::text(NOW - days_ago * DAY);
        Item {
            id: format!("s{season}e{n}"),
            kind: ItemKind::Episode,
            series_id: Some("show".into()),
            parent_index_number: Some(season),
            index_number: Some(n),
            premiere_date: at,
            user_data: Some(jellyfin::UserData { played, ..Default::default() }),
            ..Item::default()
        }
    }

    fn missing(mut e: Item) -> Item {
        e.location_type = Some("Virtual".into());
        e
    }

    fn noted(season: i32, episode: &str) -> Noted {
        Noted { season, episode: episode.into(), again: false }
    }

    fn judged(eps: &[Item], n: Noted, ended: bool) -> Verdict {
        let here = HashSet::from([n.episode.clone()]);
        judge(eps, &[n], &here, ended, NOW)
    }

    #[test]
    fn an_ended_show_is_done_once_all_is_watched() {
        // The last one was only just watched; the special and an episode
        // the server doesn't have don't count.
        let eps = [ep(0, 1, false, 900), ep(1, 1, true, 800), missing(ep(1, 2, false, 790)), ep(2, 1, false, 5)];
        let v = judged(&eps, noted(2, "s2e1"), true);
        assert_eq!(v, Verdict { whole: true, done: vec![2], wait: vec![] });
        // An unwatched first season: only the second is done.
        let eps = [ep(1, 1, false, 800), ep(2, 1, true, 500)];
        assert_eq!(judged(&eps, noted(2, "s2e1"), true), Verdict { whole: false, done: vec![2], wait: vec![] });
    }

    #[test]
    fn a_running_show_is_done_by_season() {
        let eps = [ep(1, 1, true, 400), ep(1, 2, true, 393), ep(2, 1, false, 3)];
        assert_eq!(judged(&eps, noted(1, "s1e2"), false), Verdict { whole: false, done: vec![1], wait: vec![] });
        // One episode short.
        let eps = [ep(1, 1, false, 400), ep(1, 2, true, 393)];
        assert_eq!(judged(&eps, noted(1, "s1e2"), false), Verdict { whole: false, done: vec![], wait: vec![1] });
    }

    #[test]
    fn episodes_without_a_season_number_count() {
        let bare = |n, played| Item { parent_index_number: None, ..ep(1, n, played, 400) };
        assert!(judged(&[bare(1, true), bare(2, true)], noted(0, "s1e2"), true).whole);
        // Unwatched ones keep the show from being finished.
        let v = judged(&[ep(1, 1, true, 400), bare(2, false)], noted(1, "s1e1"), true);
        assert_eq!(v, Verdict { whole: false, done: vec![1], wait: vec![] });
    }

    #[test]
    fn an_airing_season_waits() {
        // Caught up with this week's episode.
        let eps = [ep(1, 1, true, 9), ep(1, 2, true, 2)];
        assert_eq!(judged(&eps, noted(1, "s1e2"), false).wait, [1]);
        // Nothing new for a good while: over.
        let eps = [ep(1, 1, true, 30), ep(1, 2, true, 23)];
        assert_eq!(judged(&eps, noted(1, "s1e2"), false).done, [1]);
        // Unless more is announced.
        let eps = [ep(1, 1, true, 30), ep(1, 2, true, 23), missing(ep(1, 3, false, -20))];
        assert_eq!(judged(&eps, noted(1, "s1e2"), false).wait, [1]);
    }

    #[test]
    fn rewatching_only_counts_at_the_end_of_the_season() {
        let eps = [ep(1, 1, true, 400), ep(1, 2, true, 393)];
        let again = |id: &str| Noted { again: true, ..noted(1, id) };
        assert_eq!(judged(&eps, again("s1e1"), true), Verdict::default());
        assert!(judged(&eps, again("s1e2"), true).whole);
    }

    #[test]
    fn specials_are_never_a_finished_season() {
        assert_eq!(judged(&[ep(0, 1, true, 400)], noted(0, "s0e1"), true), Verdict::default());
        assert_eq!(judged(&[], noted(1, "s1e1"), true), Verdict::default());
    }

    #[test]
    fn notes_merge_by_show_and_season() {
        let acct = ("srv".to_string(), "me".to_string());
        let mut list = Vec::new();
        let mut put = |n: Noted| note_season(&mut list, acct.clone(), "show".into(), "Show".into(), n);
        put(noted(1, "s1e1"));
        put(Noted { again: true, ..noted(1, "s1e2") });
        put(Noted { again: true, ..noted(2, "s2e1") });
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].seasons, [noted(1, "s1e2"), Noted { again: true, ..noted(2, "s2e1") }]);
    }

    #[test]
    fn only_watched_downloads_of_the_account_go() {
        let acct = ("srv".to_string(), "me".to_string());
        let entry = |season, n, played| Entry {
            id: format!("s{season}e{n}"),
            item: ep(season, n, played, 1),
            state: State::Done,
            played,
            total: Some(100),
            server_id: acct.0.clone(),
            user_id: acct.1.clone(),
            ..Entry::default()
        };
        let mut es = vec![entry(1, 1, true), entry(1, 2, true), entry(1, 3, false), entry(2, 1, true)];
        es.push(Entry { user_id: "other".into(), ..entry(1, 4, true) });
        es.push(Entry { removed: true, ..entry(1, 5, true) });
        es.push(Entry { state: State::Downloading, ..entry(1, 6, true) });
        assert_eq!(watched_downloads(&es, &acct, "show", &[1]), (vec!["s1e1".into(), "s1e2".into()], 200));
        assert_eq!(watched_downloads(&es, &acct, "show", &[]).0, ["s1e1", "s1e2", "s2e1"]);
        assert!(watched_downloads(&es, &acct, "another", &[]).0.is_empty());
    }

    #[test]
    fn wording() {
        let mut a = Ask {
            account: Default::default(),
            key: "show".into(),
            title: "Meridian".into(),
            seasons: vec![],
            ids: vec!["a".into(), "b".into()],
            bytes: 1_610_612_736,
            synced: true,
        };
        assert_eq!(finished_title(&a), "Finished with Meridian?");
        assert_eq!(finished_text(&a), "The 2 watched episodes take up 1.5 GB.\nDeleting them also turns off auto-download.");
        a.seasons = vec![2];
        a.ids.pop();
        assert_eq!(finished_title(&a), "Finished with season 2 of Meridian?");
        assert!(finished_text(&a).ends_with("Auto-download stays on."));
        a.synced = false;
        assert_eq!(finished_text(&a), "The watched episode takes up 1.5 GB.");
        a.seasons = vec![1, 2];
        assert_eq!(finished_title(&a), "Finished with 2 seasons of Meridian?");
    }

    #[test]
    fn an_answer_settles_the_seasons_it_was_about() {
        let me = || ("s".to_string(), "u".to_string());
        let waiting = || vec![Waiting { account: me(), key: "show".into(), seasons: vec![noted(1, "s1e9"), noted(2, "s2e9")], ..Default::default() }];
        let ask = |seasons: &[i32]| Ask { account: me(), key: "show".into(), title: String::new(), seasons: seasons.to_vec(), ids: Vec::new(), bytes: 0, synced: false };
        let left = |ask: &Ask| {
            let mut list = waiting();
            note_answer(&mut list, ask);
            list.iter().flat_map(|w| w.seasons.iter().map(|n| n.season)).collect::<Vec<_>>()
        };
        assert_eq!(left(&ask(&[1])), [2]);
        assert!(left(&ask(&[])).is_empty(), "the whole series");
        assert_eq!(left(&Ask { key: "other".into(), ..ask(&[]) }), [1, 2]);
        assert_eq!(left(&Ask { account: ("s".into(), "else".into()), ..ask(&[]) }), [1, 2]);
    }
}
