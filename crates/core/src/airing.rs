//! When the next episode of an anime airs, from AniList: the countdown on
//! its page ("Episode 8 of 12 airs in 3 days · Sat 18:30 · Ends around 30 Jan").
//! And Home's "Airing this week": library shows on the user's Watching and
//! planning lists, on AniList and Simkl, soonest first.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Context;
use crate::dates::{self, DateTime};
use jellyfin::{Client, Item, ItemKind, ItemsQuery};
pub use trackers::anilist::{Coming, NextAiring, SeasonEnd};
use trackers::{anilist, simkl};
use trackers::anilist::{AiringEntry, Followed, airing_entries};
use trackers::simkl::{Airs, Catalog, ListItem, ListName, Scheduled};

use crate::again::note;
use crate::calendar::midnight;
use crate::match_fixes::Fixes;
use crate::my_list::{SimklAnime, anilist_of};
use crate::tracking::{Host, anilist_client, anilist_id_of, anilist_next_airing, anime_mapper, connected_services, simkl_client};

/// Title of the Home row.
pub const ROW_TITLE: &str = "Airing this week";
/// How far ahead the Home row looks.
const WEEK_SECS: i64 = 7 * 24 * 3600;
/// Shows in the Home row at most.
const ROW_MAX: usize = 20;
/// How long AniList's shows wait for Simkl's, and all for what was watched.
const BRIEF: Duration = Duration::from_secs(4);
/// Within this, the countdown is in the accent colour.
const SOON_SECS: i64 = 24 * 3600;

/// The Watching and Planning shows with an episode coming up, soonest first.
async fn watching_and_planned() -> anyhow::Result<Vec<AiringEntry>> {
    let client = anilist_client().context("AniList isn't connected")?;
    Ok(airing_entries(&crate::followed::followed(&client).await.inspect_err(note)?))
}

/// The episode on a card of the Home row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upcoming {
    /// Simkl numbers the episodes of a show by season; anime have none.
    pub season: Option<u32>,
    pub episode: u32,
    /// Unix seconds; the end of its day when the hour isn't known.
    pub airing_at: i64,
    pub whole_day: bool,
    /// The season's last episode, as far as the service knows.
    pub last: bool,
}

impl From<&AiringEntry> for Upcoming {
    fn from(e: &AiringEntry) -> Self {
        Upcoming { season: None, episode: e.next.episode, airing_at: e.next.airing_at, whole_day: false, last: e.last }
    }
}

impl From<Scheduled> for Upcoming {
    fn from(s: Scheduled) -> Self {
        let (airing_at, whole_day) = match s.airs {
            Airs::At(at) => (at, false),
            Airs::On(day) => (midnight(dates::plus_days(day, 1)) - 1, true),
        };
        Upcoming { season: s.season, episode: s.episode, airing_at, whole_day, last: s.last }
    }
}

impl Upcoming {
    fn within_a_week(&self, now: i64) -> bool {
        self.airing_at > now && self.airing_at < now + WEEK_SECS
    }
}

/// A library series with its next episode, and whether the user is watching
/// it (or else plans to).
type Airing = (Item, Upcoming, bool);

/// A show on the user's Simkl lists with its episodes of the next weeks.
type OnSimkl = (ListItem, Vec<Scheduled>);

/// What a service last said, for when it doesn't answer.
struct Last<T>(Mutex<(u64, Option<Arc<T>>)>);

impl<T> Last<T> {
    fn get(&self) -> MutexGuard<'_, (u64, Option<Arc<T>>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whose answer the next one is.
    fn account(&self) -> u64 {
        self.get().0
    }

    /// Another account may come next.
    fn forget(&self) {
        let mut last = self.get();
        *last = (last.0 + 1, None);
    }

    /// Keeps `answer` or, without one, gives what was kept. Nothing for an
    /// `account` that was signed out meanwhile.
    fn or_kept(&self, account: u64, answer: Option<Arc<T>>) -> Option<Arc<T>> {
        let mut last = self.get();
        if last.0 != account {
            return None;
        }
        if answer.is_some() {
            last.1 = answer;
        }
        last.1.clone()
    }
}

static ANILIST: Last<Vec<Followed>> = Last(Mutex::new((0, None)));
static SIMKL: Last<Vec<OnSimkl>> = Last(Mutex::new((0, None)));

/// AniList is signed in to or out of.
pub(crate) fn forget_anilist() {
    ANILIST.forget();
}

/// Simkl is signed in to or out of.
pub(crate) fn forget_simkl() {
    SIMKL.forget();
}

/// The library's series on the user's Watching and planning lists, on AniList
/// and Simkl, with an episode in the next seven days, soonest first. A service
/// that doesn't answer counts with what it said before. `None` when nothing
/// can be known now.
pub async fn this_week(app: &Arc<impl Host>, jf: &Client) -> Option<Vec<(Item, Upcoming)>> {
    let now = store::unix_now();
    let (anilist, simkl) = (anilist_client(), simkl_client());
    let anime = app.rules().anime.among(connected_services());
    let anilist = anilist.filter(|_| anime.on_anime_list());
    let asked = anilist.is_some() || simkl.is_some();
    let both = anilist.is_some();
    let (anilist, simkl) = tokio::join!(
        async { on_anilist(&anilist?).await },
        async { on_simkl(app, simkl?, anime.on_simkl(), both).await },
    );
    if asked && anilist.is_none() && simkl.is_none() {
        return None;
    }
    let (anilist, simkl) = (anilist.unwrap_or_default(), simkl.unwrap_or_default());
    let mut week = airing_entries(&anilist);
    week.retain(|e| Upcoming::from(e).within_a_week(now));
    let on_simkl: Vec<(&ListItem, Upcoming)> = simkl.iter().filter_map(|(item, all)| Some((item, next_episode(all, now)?))).collect();
    if week.is_empty() && on_simkl.is_empty() {
        return Some(Vec::new());
    }
    let lib = match crate::anime_match::library(jf).await {
        Ok(l) => l,
        Err(e) => {
            log::info!("library for the airing row: {e}");
            note(&e);
            return None;
        }
    };
    let mapper = anime_mapper(app).await;
    // The entries that need nothing from Simkl: AniList's dates are the better
    // ones, also when they are past this week.
    let mut settled: HashSet<u64> = airing_entries(&anilist).iter().map(|e| e.media_id).collect();
    let mut from_anilist: Vec<Airing> = Vec::new();
    for e in &week {
        match lib.series_for_anilist(mapper.as_ref(), e.media_id) {
            Some(m) => from_anilist.push((m.series.clone(), e.into(), e.watching)),
            None => {
                // Simkl may have ids that say where it is.
                settled.remove(&e.media_id);
                log::debug!("airing: {:?} isn't in the library", e.title.display());
            }
        }
    }
    let mut from_simkl: Vec<Airing> = Vec::new();
    for (item, next) in on_simkl {
        let watching = item.list == ListName::Watching;
        let same = crate::match_fixes::with(|fixes| anilist_id(fixes, item)).filter(|id| settled.contains(id));
        match lib.series_for_simkl(mapper.as_ref(), item) {
            Some(series) if same.is_none() => from_simkl.push((series.clone(), next, watching)),
            // Watched there makes it more than planned.
            Some(series) => from_anilist.iter_mut().filter(|(s, ..)| s.id == series.id).for_each(|a| a.2 |= watching),
            None => log::debug!("airing: {:?} isn't in the library", item.title),
        }
    }
    Some(watched_now(jf, one_row(from_anilist, from_simkl)).await)
}

/// The same series with what was watched of them, which the kept library may
/// not know yet. As they are when the server doesn't say.
async fn watched_now(jf: &Client, mut row: Vec<(Item, Upcoming)>) -> Vec<(Item, Upcoming)> {
    if row.is_empty() {
        return row;
    }
    let q = ItemsQuery { no_collections: true, ..ItemsQuery::new() };
    let q = q.ids(row.iter().map(|(series, _)| &series.id)).recursive(true).fields(["ProviderIds"]);
    match tokio::time::timeout(BRIEF, jf.items(&q)).await {
        Ok(Ok(page)) => {
            let mut now: HashMap<_, _> = page.items.into_iter().map(|i| (i.id.clone(), i)).collect();
            for (series, _) in &mut row {
                if let Some(i) = now.remove(&series.id) {
                    *series = i;
                }
            }
        }
        Ok(Err(e)) => {
            log::info!("what was watched of the airing row: {e}");
            note(&e);
        }
        Err(_) => log::info!("what was watched of the airing row: it takes too long"),
    }
    row
}

/// What is followed on AniList, or was when it last answered.
async fn on_anilist(client: &anilist::Client) -> Option<Arc<Vec<Followed>>> {
    let account = ANILIST.account();
    let answer = crate::followed::followed(client).await.inspect_err(|e| {
        log::info!("anilist airing list: {e}");
        note(e);
    });
    ANILIST.or_kept(account, answer.ok())
}

/// The shows and `anime` the user watches or plans to on Simkl, or did when it
/// last answered. Its lists can take minutes the first time: with AniList's
/// shows to show meanwhile (`briefly`), they come with a later answer.
async fn on_simkl(app: &Arc<impl Host>, client: simkl::Client, anime: bool, briefly: bool) -> Option<Arc<Vec<OnSimkl>>> {
    let account = SIMKL.account();
    let app2 = app.clone();
    // On its own, so that it goes on when it isn't waited for.
    let read = app.rt().spawn(async move { read_simkl(&app2, &client, anime).await });
    let answer = if briefly {
        match tokio::time::timeout(BRIEF, read).await {
            Ok(answer) => answer,
            Err(_) => Ok(Err(Arc::new(trackers::Error::Timeout))),
        }
    } else {
        read.await
    };
    let shows = match answer {
        Ok(Ok(shows)) => Some(Arc::new(shows)),
        Ok(Err(e)) => {
            log::info!("simkl airing list: {e}");
            note(&e);
            None
        }
        Err(e) => {
            log::warn!("simkl airing list: {e}");
            None
        }
    };
    SIMKL.or_kept(account, shows)
}

async fn read_simkl(app: &Arc<impl Host>, client: &simkl::Client, anime: bool) -> Result<Vec<OnSimkl>, Arc<trackers::Error>> {
    let items = crate::followed::simkl_items(app, client).await?;
    let mut out = Vec::new();
    for catalog in [Catalog::Tv, Catalog::Anime] {
        let wanted = |i: &&ListItem| i.catalog == catalog && matches!(i.list, ListName::Watching | ListName::PlanToWatch);
        let listed: Vec<&ListItem> = items.iter().filter(wanted).collect();
        if listed.is_empty() || (catalog == Catalog::Anime && !anime) {
            continue;
        }
        let mut airs: HashMap<u64, Vec<Scheduled>> = HashMap::new();
        for s in crate::followed::simkl_schedule(client, catalog).await?.iter() {
            airs.entry(s.id).or_default().push(*s);
        }
        out.extend(listed.into_iter().filter_map(|i| Some((i.clone(), airs.remove(&i.id)?))));
    }
    Ok(out)
}

/// The first of a show's episodes in the seven days from `now`.
fn next_episode(episodes: &[Scheduled], now: i64) -> Option<Upcoming> {
    let all = episodes.iter().map(|s| Upcoming::from(*s)).filter(|u| u.within_a_week(now));
    all.min_by_key(|u| (u.airing_at, u.season, u.episode))
}

/// The AniList entry of an anime on Simkl.
fn anilist_id(fixes: &Fixes, item: &ListItem) -> Option<u64> {
    let movie = item.anime_type.as_deref() == Some("movie");
    (item.catalog == Catalog::Anime).then(|| anilist_of(fixes, SimklAnime { id: item.id, movie, anilist: item.ids.anilist }))?
}

/// Each series once, soonest first. What AniList says of one goes before
/// Simkl. When there are too many, the planned ones make room.
fn one_row(anilist: Vec<Airing>, simkl: Vec<Airing>) -> Vec<(Item, Upcoming)> {
    let mut rows: Vec<Airing> = Vec::new();
    let mut add = |all: Vec<Airing>, known: usize| {
        for (series, next, watching) in all {
            match rows.iter().position(|(s, ..)| s.id == series.id) {
                Some(i) => {
                    let row = &mut rows[i];
                    row.2 |= watching;
                    // Two entries of one service (cours) can be one series.
                    if i >= known && next.airing_at < row.1.airing_at {
                        row.1 = next;
                    }
                }
                None => rows.push((series, next, watching)),
            }
        }
        rows.len()
    };
    let known = add(anilist, 0);
    add(simkl, known);
    rows.sort_by_key(|(_, next, watching)| (!watching, next.airing_at));
    rows.truncate(ROW_MAX);
    rows.sort_by_key(|(_, next, _)| next.airing_at);
    rows.into_iter().map(|(series, next, _)| (series, next)).collect()
}

/// The next episode of a series, and how far its season goes. `next_up` is
/// the episode Play starts: its AniList entry is asked first, then (for a show you are caught up on, whose
/// page maps to an older season) your Watching and Planning lists. An error when there may
/// be one that couldn't be asked for.
pub async fn next_of(app: &Arc<impl Host>, series: &Item, next_up: Option<&Item>) -> anyhow::Result<Option<Coming>> {
    if series.kind != ItemKind::Series {
        return Ok(None);
    }
    let mut failed = None;
    if let Some(media) = anilist_id_of(app, series, next_up).await {
        match anilist_next_airing(media).await {
            Ok(Some(n)) => return Ok(Some(n)),
            Ok(None) => {}
            Err(e) => {
                note(&e);
                failed = Some(e);
            }
        }
    }
    let list = watching_and_planned().await?;
    let client = app.jf().context("signed out")?;
    let lib = crate::anime_match::library(&client).await.inspect_err(note)?;
    let mapper = anime_mapper(app).await;
    let next = list
        .iter()
        .filter(|e| lib.series_for_anilist(mapper.as_ref(), e.media_id).is_some_and(|m| m.series.id == series.id))
        .min_by_key(|e| e.next.airing_at);
    match (next, failed) {
        // The list doesn't say how far the season goes.
        (Some(e), _) => match anilist_next_airing(e.media_id).await {
            Ok(known) => Ok(Some(known.unwrap_or(e.next.into()))),
            Err(err) => {
                note(&err);
                Ok(Some(e.next.into()))
            }
        },
        (None, Some(e)) => Err(e.into()),
        (None, None) => Ok(None),
    }
}

// ----- Wording ------------------------------------------------------------------------

/// The time to word against: seconds come from Unix time (right across a
/// DST change), calendar days from the local clock.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    ts: i64,
    local: DateTime,
}

impl Now {
    pub fn current() -> Now {
        Now { ts: store::unix_now(), local: dates::now() }
    }
}

/// Whole calendar days from `now` to `at`.
fn days_between(at: DateTime, now: DateTime) -> i64 {
    dates::days_between(now.date(), at.date())
}

/// "in 40 min", "in 5 h", "tomorrow", "in 3 days", for `secs` from now,
/// `days` calendar days away; `None` once it aired.
fn relative(secs: i64, days: i64) -> Option<String> {
    if secs <= 0 {
        return None;
    }
    Some(if secs < 3600 {
        format!("in {} min", (secs / 60).max(1))
    } else if days <= 0 {
        format!("in {} h", secs / 3600)
    } else if days == 1 {
        "tomorrow".to_owned()
    } else {
        format!("in {days} days")
    })
}

/// "18:30" today or tomorrow, "Sat 18:30" this week, "3 Jan 18:30" later.
fn clock(at: DateTime, days: i64) -> String {
    match days {
        ..=1 => at.strftime("%H:%M").to_string(),
        2..=6 => at.strftime("%a %H:%M").to_string(),
        _ => at.strftime("%-d %b %H:%M").to_string(),
    }
}

/// The Home card's line: "Ep 8 · Today 18:30", "Ep 8 · In 40 min",
/// "Ep 8 · Tomorrow 18:30", "Ep 8 · Sat 18:30"; "Ep 8 · Out now" once aired.
/// Without an hour "Ep 8 · Today", "Ep 8 · Sat". Of a show with seasons
/// "S2 · E8 · Today 18:30".
pub fn card_label(next: Upcoming, now: Now) -> String {
    let ep = match next.season {
        Some(season) => format!("S{season} · E{}", next.episode),
        None => format!("Ep {}", next.episode),
    };
    let Some(at) = dates::at(next.airing_at) else { return ep };
    let secs = next.airing_at - now.ts;
    let when = if secs <= 0 {
        "Out now".to_owned()
    } else if next.whole_day {
        match days_between(at, now.local) {
            ..=0 => "Today".to_owned(),
            1 => "Tomorrow".to_owned(),
            2..=6 => at.strftime("%a").to_string(),
            _ => at.strftime("%-d %b").to_string(),
        }
    } else if secs < 3600 {
        format!("In {} min", (secs / 60).max(1))
    } else {
        match days_between(at, now.local) {
            ..=0 => format!("Today {}", at.strftime("%H:%M")),
            1 => format!("Tomorrow {}", at.strftime("%H:%M")),
            d => clock(at, d),
        }
    };
    format!("{ep} · {when}")
}

/// Further ahead than this, a date has its year.
const YEAR_AFTER: i64 = 300;

/// "Episode 8 of 12 airs in 3 days · Sat 18:30 · Ends around 30 Jan", in parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Countdown {
    /// "Episode 8 of 12 airs", "Episodes 11 and 12 of 12 air"
    pub lead: String,
    /// "in 3 days"
    pub when: String,
    /// "Sat 18:30"
    pub at: String,
    /// "Ends 30 Jan", "Ends around 30 Jan" while it can still move, "Finale",
    /// or "" when it isn't known.
    pub end: String,
    /// Within a day.
    pub soon: bool,
}

/// `None` once it aired.
pub fn countdown(coming: Coming, now: Now) -> Option<Countdown> {
    let next = coming.next;
    let at = dates::at(next.airing_at)?;
    let secs = next.airing_at - now.ts;
    let days = days_between(at, now.local);
    let ends = coming.end.and_then(|e| Some((dates::at(e.at)?, e.sure)));
    // Several at once count as one: the last of them ends the season.
    let finale = ends.is_some_and(|(day, _)| day.date() == at.date());
    let of = coming.total.map(|t| format!(" of {t}")).unwrap_or_default();
    let lead = match coming.total.filter(|t| finale && *t > next.episode) {
        Some(last) => {
            let to = if last == next.episode + 1 { "and" } else { "to" };
            format!("Episodes {} {to} {last}{of} air", next.episode)
        }
        None => format!("Episode {}{of} airs", next.episode),
    };
    let end = match ends {
        _ if finale => "Finale".to_owned(),
        Some((day, sure)) => {
            let format = if days_between(day, now.local) > YEAR_AFTER { "%-d %b %Y" } else { "%-d %b" };
            format!("Ends {}{}", if sure { "" } else { "around " }, day.strftime(format))
        }
        None => String::new(),
    };
    Some(Countdown { lead, when: relative(secs, days)?, at: clock(at, days), end, soon: secs < SOON_SECS })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(d: u32, h: i8, m: i8) -> DateTime {
        // 2026-12-14 is a Monday.
        dates::date(2026, 12, d).unwrap().at(h, m, 0, 0)
    }

    #[tokio::test]
    async fn the_row_has_what_was_watched_since_the_library_was_kept() {
        use serde_json::json;
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::query_param};
        let server = MockServer::start().await;
        let now = json!({ "Items": [{ "Id": "b", "Type": "Series", "UserData": { "UnplayedItemCount": 1 } }], "TotalRecordCount": 1 });
        Mock::given(query_param("ids", "a,b")).respond_with(ResponseTemplate::new(200).set_body_json(now)).mount(&server).await;
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = jellyfin::Session { access_token: "t".into(), user_id: "u".into(), user_name: "u".into(), server_id: "s".into() };
        let client = Client::new(&server.uri(), device).unwrap().with_session(session);
        let next = Upcoming { season: None, episode: 1, airing_at: 0, whole_day: false, last: false };
        let show = |id: &str| {
            let user_data = Some(jellyfin::UserData { unplayed_item_count: Some(7), ..Default::default() });
            (Item { id: id.into(), kind: ItemKind::Series, user_data, ..Default::default() }, next)
        };
        let left = |row: Vec<(Item, Upcoming)>| row.iter().map(|(i, _)| (i.id.clone(), crate::cards::unplayed_count(i))).collect::<Vec<_>>();
        let row = vec![show("a"), show("b")];
        assert_eq!(left(watched_now(&client, row.clone()).await), [("a".into(), 7), ("b".into(), 1)]);
        server.reset().await;
        let (kept, missed) = crate::again::noting(watched_now(&client, row)).await;
        assert_eq!(left(kept), [("a".into(), 7), ("b".into(), 7)]);
        assert!(missed.is_none(), "it answered, only not with this");
    }

    #[test]
    fn relative_wording() {
        assert_eq!(relative(0, 0), None);
        assert_eq!(relative(20, 0).as_deref(), Some("in 1 min"));
        assert_eq!(relative(40 * 60, 0).as_deref(), Some("in 40 min"));
        assert_eq!(relative(3 * 3600 + 1800, 0).as_deref(), Some("in 3 h"));
        // Under a day away but after midnight: tomorrow.
        assert_eq!(relative(5 * 3600, 1).as_deref(), Some("tomorrow"));
        assert_eq!(relative(70 * 3600, 3).as_deref(), Some("in 3 days"));
    }

    #[test]
    fn clock_wording() {
        assert_eq!(clock(t(14, 23, 30), 0), "23:30");
        assert_eq!(clock(t(15, 9, 5), 1), "09:05");
        assert_eq!(clock(t(19, 18, 30), 5), "Sat 18:30");
        assert_eq!(clock(t(21, 18, 30), 7), "21 Dec 18:30");
    }

    #[test]
    fn days_are_calendar_days() {
        assert_eq!(days_between(t(15, 1, 0), t(14, 23, 0)), 1);
        assert_eq!(days_between(t(14, 23, 0), t(14, 1, 0)), 0);
    }

    fn in_secs(episode: u32, secs: i64) -> NextAiring {
        NextAiring { episode, airing_at: store::unix_now() + secs }
    }

    fn soon(episode: u32, secs: i64) -> Upcoming {
        let NextAiring { episode, airing_at } = in_secs(episode, secs);
        Upcoming { season: None, episode, airing_at, whole_day: false, last: false }
    }

    #[test]
    fn home_card_wording() {
        let now = Now::current();
        assert_eq!(card_label(soon(8, -60), now), "Ep 8 · Out now");
        assert_eq!(card_label(soon(8, 40 * 60 + 30), now), "Ep 8 · In 40 min");
        let later = card_label(soon(8, 3 * 24 * 3600), now);
        assert!(later.starts_with("Ep 8 · ") && !later.contains("Today"), "{later}");
    }

    #[test]
    fn home_card_wording_for_simkls_episodes() {
        let now = Now::current();
        let aired = Upcoming { season: Some(2), ..soon(8, -60) };
        assert_eq!(card_label(aired, now), "S2 · E8 · Out now");
        let on = |days| Upcoming::from(Scheduled { id: 1, season: None, episode: 8, airs: Airs::On(dates::plus_days(now.local.date(), days)), last: false });
        assert_eq!(card_label(on(0), now), "Ep 8 · Today", "until the day is over");
        assert_eq!(card_label(on(1), now), "Ep 8 · Tomorrow");
        assert_eq!(card_label(on(3), now), format!("Ep 8 · {}", dates::plus_days(now.local.date(), 3).strftime("%a")));
    }

    #[test]
    fn a_shows_first_episode_of_the_week() {
        let ep = |episode, at| Scheduled { id: 1, season: Some(1), episode, airs: Airs::At(at), last: episode == 5 };
        let now = 1_000_000;
        let next = next_episode(&[ep(4, now - 10), ep(6, now + 500), ep(5, now + 500), ep(7, now + 900)], now);
        assert_eq!(next.map(|n| (n.episode, n.last)), Some((5, true)));
        assert_eq!(next_episode(&[ep(1, now + WEEK_SECS)], now), None);
    }

    #[test]
    fn what_a_service_said_is_kept_for_its_account() {
        let last = Last(Mutex::new((0, None)));
        let account = last.account();
        assert_eq!(last.or_kept(account, Some(Arc::new(1))).as_deref(), Some(&1));
        assert_eq!(last.or_kept(account, None).as_deref(), Some(&1));
        last.forget();
        assert_eq!(last.or_kept(account, Some(Arc::new(2))), None, "it was asked for before");
        assert_eq!(last.or_kept(last.account(), None), None);
    }

    fn airing(id: &str, episode: u32, at: i64, watching: bool) -> Airing {
        (Item { id: id.into(), ..Default::default() }, Upcoming { season: None, episode, airing_at: at, whole_day: false, last: false }, watching)
    }

    fn ids(rows: &[(Item, Upcoming)]) -> Vec<(&str, u32)> {
        rows.iter().map(|(s, n)| (s.id.as_str(), n.episode)).collect()
    }

    #[test]
    fn a_show_on_both_services_is_there_once_as_anilist_has_it() {
        let anilist = vec![airing("a", 3, 500, false), airing("a", 9, 300, false), airing("b", 1, 200, true)];
        let simkl = vec![airing("a", 4, 100, true), airing("c", 7, 400, true), airing("c", 8, 250, true)];
        assert_eq!(ids(&one_row(anilist, simkl)), [("b", 1), ("c", 8), ("a", 9)]);
    }

    #[test]
    fn a_seasons_end_stays_with_the_episode_that_is_shown() {
        let ending = |mut a: Airing| {
            a.1.last = true;
            a
        };
        let anilist = vec![airing("a", 12, 500, true), ending(airing("b", 12, 600, true))];
        let simkl = vec![ending(airing("a", 24, 100, true)), airing("b", 24, 100, true), ending(airing("c", 8, 900, true)), airing("c", 7, 800, true)];
        let rows = one_row(anilist, simkl);
        assert_eq!(rows.iter().map(|(_, n)| (n.episode, n.last)).collect::<Vec<_>>(), [(12, false), (12, true), (7, false)]);
    }

    #[test]
    fn planned_shows_make_room_for_watched_ones() {
        let planned = (0..30).map(|n| airing(&format!("p{n}"), 1, n, false)).collect();
        let rows = one_row(planned, vec![airing("w", 5, 900, true)]);
        assert_eq!((rows.len(), ids(&rows)[0], ids(&rows)[ROW_MAX - 1]), (ROW_MAX, ("p0", 1), ("w", 5)));
    }

    #[test]
    fn nothing_to_count_down_to_once_aired() {
        let now = Now::current();
        assert_eq!(countdown(in_secs(3, -5).into(), now), None);
        let a = countdown(in_secs(3, 7200).into(), now).unwrap();
        assert_eq!((a.lead.as_str(), a.end.as_str(), a.soon), ("Episode 3 airs", "", true));
        assert!(!countdown(in_secs(4, 3 * 24 * 3600).into(), now).unwrap().soon);
    }

    #[test]
    fn how_far_a_season_goes() {
        // At noon here, so that hours don't change the day.
        let on = |days: i32| dates::unix_at(dates::plus_days(dates::date(2026, 12, 14).unwrap(), days).at(12, 0, 0, 0)).unwrap();
        let now = Now { ts: on(0), local: t(14, 12, 0) };
        let line = |episode, total, end: Option<(i32, bool)>| {
            let end = end.map(|(days, sure)| SeasonEnd { at: on(days), sure });
            let c = countdown(Coming { next: NextAiring { episode, airing_at: on(3) }, total, end }, now).unwrap();
            (c.lead, c.end)
        };
        let is = |lead: &str, end: &str| (lead.to_owned(), end.to_owned());
        assert_eq!(line(8, Some(12), Some((31, false))), is("Episode 8 of 12 airs", "Ends around 14 Jan"));
        assert_eq!(line(8, Some(12), Some((31, true))), is("Episode 8 of 12 airs", "Ends 14 Jan"));
        assert_eq!(line(8, Some(12), None), is("Episode 8 of 12 airs", ""));
        assert_eq!(line(12, Some(12), Some((3, true))), is("Episode 12 of 12 airs", "Finale"));
        assert_eq!(line(11, Some(12), Some((3, false))), is("Episodes 11 and 12 of 12 air", "Finale"));
        assert_eq!(line(9, Some(12), Some((3, false))), is("Episodes 9 to 12 of 12 air", "Finale"));
        assert_eq!(line(8, None, None), is("Episode 8 airs", ""));
        assert_eq!(line(2, Some(50), Some((340, false))), is("Episode 2 of 50 airs", "Ends around 19 Nov 2027"));
    }
}
