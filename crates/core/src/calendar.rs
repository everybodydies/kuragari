//! What airs or arrives, for the Calendar, merged from three places:
//!
//! - AniList: episodes of the anime on your Watching, Planning and
//!   Rewatching lists (`airingSchedules`), with their air time.
//! - Jellyfin: episodes of library shows by their air date
//!   (files you have, and the server's upcoming episodes it knows from
//!   metadata).
//! - Seerr: your requests on their release date (a film's release, a
//!   show's next episode and the premieres of the requested seasons).
//!
//! Which episode is a season's last is AniList's to say for anime, and
//! Simkl's for other shows. Jellyfin and Seerr can't: what they have of a
//! season may be just what is known so far.
//!
//! An AniList episode and a Jellyfin episode of the same library series on
//! the same day are one entry (with AniList's time and Jellyfin's "in the
//! library"); so are a Seerr show and its library series on the same day. A
//! request for an anime the library lacks joins its AniList episode, found by
//! the anime lists or, when they don't have it yet, by name.
//!
//! An anime whose show the library has without that season counts as one it
//! lacks ([`tell_seasons`], by the same rules as the lists).
//!
//! What every week needs (the library, what's upcoming on Jellyfin, the
//! Seerr requests, and the first and last date each source knows) is asked
//! for once, with the first weeks ([`basis`]). Further weeks then cost one
//! Jellyfin and one or a few AniList requests ([`ask`], then [`found`]).
//! Which weeks are loaded, and when, is up to each app.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::dates::{self, Date, day_of};
use jellyfin::{ImageType, Item, ItemKind, ItemsQuery, SortBy, SortOrder};
use trackers::anilist::ScheduledEpisode;
use trackers::simkl::{Finale, SeasonEnds};

use crate::again::{Passes, keep, note, note_unanswered, noting};
use crate::anime_match::LibraryIndex;
use crate::lists::{LibHit, SeasonAt, names, plain_name};
use crate::request_list::note_title;
use crate::match_fixes::Fixes;
use crate::reuse::Reuse;
use crate::sign::{self, Party};
use crate::title_search::fold;
use crate::tracking::Host;

/// Seerr requests looked at (newest first).
const REQUESTS: u32 = 60;
/// How long a title's Seerr details are reused.
const SEERR_FRESH_FOR: Duration = Duration::from_secs(30 * 60);
/// Within this, an airing time is lit: the one about to start.
const SOON_SECS: i64 = 3600;
/// Episodes asked of Jellyfin per load at most, and upcoming ones (asked
/// once for all weeks).
const JELLYFIN_LIMIT: u32 = 800;
const UPCOMING_LIMIT: u32 = 1000;
/// How long AniList's schedule for some weeks is reused.
const SCHEDULE_FRESH_FOR: Duration = Duration::from_secs(15 * 60);
/// Simkl writes its files anew this often.
const FINALES_FRESH_FOR: Duration = Duration::from_secs(6 * 3600);
/// The entries wait no longer than this for them: they only add a mark.
const FINALES_WAIT: Duration = Duration::from_secs(1);
/// The same for the seasons the library has: without them, its show opens.
const SEASONS_WAIT: Duration = Duration::from_secs(4);

/// Whether a title's heart shows, from its id, what the server said and when
/// that was read. An app with changes of its own on their way lets them win.
pub type Hearts = fn(&str, bool, Instant) -> bool;

// ----- Days ---------------------------------------------------------------------------
//
// Days are numbers (`day_id`), weeks the number of
// their Monday.

/// Day 1 is the first of the year 1, a Monday.
const DAY_ZERO: Date = Date::constant(0, 12, 31);

pub fn day_id(d: Date) -> i32 {
    dates::days_between(DAY_ZERO, d) as i32
}

pub fn date(id: i32) -> Date {
    dates::plus_days(DAY_ZERO, id)
}

pub fn monday(id: i32) -> i32 {
    id - (id - 1).rem_euclid(7)
}

// ----- Entries ------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Airing,
    Available,
    Requested,
}

impl Status {
    pub fn key(self) -> &'static str {
        match self {
            Status::Airing => "airing",
            Status::Available => "available",
            Status::Requested => "requested",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Anime,
    Show,
    Movie,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Anime => "anime",
            Kind::Show => "show",
            Kind::Movie => "movie",
        }
    }
}

pub const ANILIST: u8 = 1;
pub const JELLYFIN: u8 = 2;
pub const SEERR: u8 = 4;

/// What clicking an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    Item { id: String, kind: &'static str },
    /// The page of an anime the library lacks, by AniList id.
    Anime(u64),
    /// The page of a requested title the library lacks ("tv:<tmdb>").
    Title(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub key: String,
    pub date: Date,
    /// Unix seconds, when the time of day is known (AniList).
    pub at: Option<i64>,
    pub title: String,
    pub detail: String,
    /// The same without the episode's name, for Hide spoilers.
    pub safe_detail: String,
    pub status: Status,
    pub sources: u8,
    pub kind: Kind,
    pub image: Option<String>,
    pub open: Open,
    /// The library series or movie, to merge entries of the same title.
    pub library_id: Option<String>,
    /// What it is on AniList, as AniList or the anime lists say.
    pub anilist: Option<u64>,
    /// The season's number, where Jellyfin or Seerr brings it.
    pub season: Option<u32>,
    /// Seerr has a request for it.
    pub requested: bool,
    /// What it is on Seerr, or can be, to find the request for an anime.
    pub on_seerr: Vec<OnSeerr>,
    /// The episode's number, which tells two of a day apart.
    pub number: Option<u32>,
    /// Which one it is on TMDB, for a show's.
    pub on_tmdb: Option<Finale>,
    /// AniList has it as the last of its season: see [`Entry::ends_season`].
    pub finale: bool,
    /// A library episode or film that can play now (Space or P).
    pub play_id: Option<String>,
    /// Those of what its card stands for: see [`Entry::card`].
    pub marks: Marks,
}

/// A film, or a show's season if that is known, by its TMDB id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnSeerr {
    pub movie: bool,
    pub tmdb: u64,
    pub season: Option<u32>,
}

impl OnSeerr {
    fn is(&self, other: &OnSeerr) -> bool {
        let seasons_differ = self.season.zip(other.season).is_some_and(|(a, b)| a != b);
        (self.movie, self.tmdb) == (other.movie, other.tmdb) && !seasons_differ
    }
}

/// What a poster and its menu show of the user's own.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Marks {
    pub played: bool,
    pub progress: f32,
    /// Has a resume point, also if it was watched before.
    pub started: bool,
    pub favourite: bool,
}

impl Marks {
    pub fn set_played(&mut self, played: bool) {
        self.played = played;
        if played {
            self.progress = 0.0;
            self.started = false;
        }
    }

    pub fn of(item: &Item) -> Self {
        Marks {
            played: item.played(),
            progress: crate::cards::progress_of(item),
            started: item.resume_position_ticks() > 0,
            favourite: crate::cards::is_favourite(item),
        }
    }

    /// Of a show whose card here is one episode: what is watched of the
    /// show says nothing about that.
    pub fn of_show(item: &Item) -> Self {
        Marks { favourite: Marks::of(item).favourite, ..Marks::default() }
    }
}

impl Entry {
    pub fn source_label(&self) -> String {
        [(ANILIST, "AniList"), (JELLYFIN, "Jellyfin"), (SEERR, "Seerr")]
            .iter()
            .filter(|(bit, _)| self.sources & bit != 0)
            .map(|(_, name)| *name)
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// The card this is (id, kind), for Play and the actions menu: the
    /// episode or film that can play, else the library's show, else the
    /// page of a title the library lacks.
    pub fn card(&self) -> (Cow<'_, str>, &'static str) {
        // An AniList film can be a show's special here, so the kind comes
        // from what the library has.
        let film = matches!(self.open, Open::Item { kind: "movie", .. });
        match (&self.play_id, &self.library_id, &self.open) {
            (Some(id), _, _) => (id.into(), if film { "movie" } else { "episode" }),
            (None, Some(id), _) => (id.into(), "series"),
            (None, None, Open::Anime(id)) => (format!("al:{id}").into(), "request"),
            (None, None, Open::Title(id) | Open::Item { id, .. }) => (id.into(), "request"),
        }
    }

    /// It is the last episode of its season, as far as AniList or Simkl
    /// knows by now.
    pub fn ends_season(&self) -> bool {
        self.finale || self.on_tmdb.is_some_and(|n| ends(&ended(), &n))
    }

    /// Its line with Hide spoilers on: an episode's name shows once it was
    /// started.
    pub fn shown_safely(&self) -> &str {
        let started = self.marks.played || self.marks.progress > 0.0;
        if started { &self.detail } else { &self.safe_detail }
    }

    pub fn time(&self) -> String {
        self.at.and_then(dates::at).map(|t| t.strftime("%H:%M").to_string()).unwrap_or_default()
    }

    /// How it stands in one line, for the month and screen readers: "In
    /// library", "Requested", or when it airs.
    pub fn status_label(&self, now: i64) -> String {
        match self.status {
            Status::Available => "In library".into(),
            Status::Requested => "Requested".into(),
            Status::Airing => self.air_label(now),
        }
    }

    /// When it airs, over the poster's lower left: "18:30", "In 40 min",
    /// "Aired", and without a time "New episode" (a show's air
    /// date) or "Time TBA" (the day is known, the hour isn't). What is here
    /// or asked for only gives its time, if it has one.
    pub fn air_label(&self, now: i64) -> String {
        match self.status {
            Status::Available | Status::Requested => self.time(),
            Status::Airing => match self.at {
                Some(at) if at <= now => "Aired".into(),
                Some(at) if at - now < 3600 => format!("In {} min", ((at - now) / 60).max(1)),
                Some(_) => self.time(),
                None if self.kind != Kind::Movie && (self.on_tmdb.is_some() || self.sources & JELLYFIN != 0) => "New episode".into(),
                None if self.sources & SEERR != 0 => "Releases".into(),
                None => "Time TBA".into(),
            },
        }
    }

    pub fn soon(&self, now: i64) -> bool {
        self.status == Status::Airing && self.at.is_some_and(|at| at > now && at - now < SOON_SECS)
    }
}

/// Local midnight at the start of a day, Unix seconds.
pub(crate) fn midnight(d: Date) -> i64 {
    dates::unix_at(d.at(0, 0, 0, 0)).unwrap_or_default()
}

pub fn today() -> Date {
    dates::today()
}

// ----- Loading ------------------------------------------------------------------------

/// Seerr details by (is a show, TMDB id) with when they were fetched,
/// reused for a while.
type SeerrCache = HashMap<(bool, u64), (Instant, SeerrInfo)>;
static SEERR_CACHE: Mutex<Option<SeerrCache>> = Mutex::new(None);
/// AniList's schedule by the ids asked for and the time.
type ScheduleKey = (Vec<u64>, i64, i64);
static SCHEDULE: LazyLock<Reuse<ScheduleKey, Arc<Vec<ScheduledEpisode>>>> = LazyLock::new(Reuse::default);
pub(crate) type Months = HashMap<(i32, u32), SeasonEnds>;
/// The months Simkl was asked about, and what it said of each.
static FINALES: LazyLock<Reuse<(i32, u32), ()>> = LazyLock::new(Reuse::default);
static ENDED: LazyLock<Mutex<Months>> = LazyLock::new(Mutex::default);

/// Asks AniList anew next time.
pub fn forget() {
    SCHEDULE.clear();
}

/// Asks everyone anew next time, for a refresh by hand: also what is kept
/// between starts.
pub fn forget_all() {
    crate::tracking::refresh_anilist(trackers::anilist::Refresh::Airing);
    FINALES.clear();
    forget();
    crate::followed::forget();
    crate::anime_match::forget();
    crate::lists::doubt_library();
    if let Ok(mut g) = SEERR_CACHE.lock() {
        *g = None;
    }
}

/// What every week needs, asked for once.
pub struct Basis {
    pub lib: Option<Arc<LibraryIndex>>,
    /// The same with the seasons each show has files of, for anime: AniList
    /// has an entry for each. `None` if that isn't known.
    pub seasons: Option<crate::lists::LibraryIndex>,
    /// When `lib` was read.
    pub read: Instant,
    pub mapper: Option<animemap::Mapper>,
    /// Jellyfin's episodes from today on, files or not.
    pub upcoming: Vec<Item>,
    /// The Seerr requests on all their dates.
    pub seerr: Vec<Entry>,
    /// Those are from an earlier time, as Seerr didn't answer.
    pub seerr_kept: bool,
    /// The first and last date each source has anything on.
    pub spans: Vec<(&'static str, Date, Date)>,
    pub failed: Vec<&'static str>,
}

impl Basis {
    /// Whether Seerr is connected and said something just now.
    pub fn has_seerr(&self, seerr: &Option<seerr::Client>) -> bool {
        seerr.is_some() && !self.seerr_kept && !self.failed.contains(&"Seerr")
    }
}

/// Days `days` on their own, for what was loaded with a day either side.
pub fn within(entries: Vec<Entry>, days: &Range<i32>) -> Vec<Entry> {
    entries.into_iter().filter(|e| days.contains(&day_id(e.date))).collect()
}

/// The first and last day any source has something on; today at least.
pub fn known(basis: &Basis, today: i32) -> (i32, i32) {
    basis.spans.iter().fold((today, today), |(a, b), (_, from, to)| (a.min(day_id(*from)), b.max(day_id(*to))))
}

/// What the sources said about some days, a day either side included.
pub struct Raw {
    jellyfin: Option<anyhow::Result<Vec<Item>>>,
    anilist: Option<anyhow::Result<Arc<Vec<ScheduledEpisode>>>>,
}

pub struct Found {
    pub entries: Vec<Entry>,
    /// A source answered (or none was there to ask).
    pub any: bool,
    pub failed: Vec<&'static str>,
    /// What is watched of the films couldn't be read.
    pub behind: bool,
}

/// Asks Jellyfin and AniList about `days`, and a day either side: the two
/// can date an episode a day apart, and it must merge at the edge of what is
/// loaded too.
pub async fn ask(jf: &Option<jellyfin::Client>, anilist: &Option<trackers::anilist::Client>, days: &Range<i32>) -> Raw {
    let (start, end) = (date(days.start - 1), date(days.end + 1));
    let (jellyfin, anilist) = tokio::join!(
        async {
            match jf {
                Some(c) => Some(jellyfin_items(c, start, end).await),
                None => None,
            }
        },
        async {
            match anilist {
                Some(c) => Some(anilist_schedule(c, midnight(start), midnight(end)).await),
                None => None,
            }
        },
    );
    Raw { jellyfin, anilist }
}

/// Asks Simkl which seasons end in the months that have episodes of shows,
/// when it is connected. [`Entry::ends_season`] has the answers. The calendar
/// doesn't wait long for them: it loads again for those that come later.
async fn ask_finales(entries: &[Entry]) {
    ask_months(months(entries), FINALES_WAIT).await;
}

/// Asks Simkl about `months`, and waits no longer than `wait` for it.
pub(crate) async fn ask_months(months: BTreeSet<(i32, u32)>, wait: Duration) {
    let Some(c) = crate::tracking::simkl_client() else { return };
    let asked: Vec<_> = months
        .into_iter()
        .map(|(year, month)| {
            let c = c.clone();
            // On its own, so it goes on when nobody waits any more.
            tokio::spawn(async move {
                let fetch = async {
                    if let Some(found) = c.season_ends(year, month).await? {
                        ended().insert((year, month), found);
                    }
                    Ok(())
                };
                FINALES.get((year, month), |_| FINALES_FRESH_FOR, fetch).await
            })
        })
        .collect();
    let by = tokio::time::Instant::now() + wait;
    for month in asked {
        match tokio::time::timeout_at(by, month).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => {
                log::info!("the last episodes on Simkl: {e}");
                note(&e);
            }
            Ok(Err(e)) => log::warn!("the last episodes on Simkl: {e}"),
            Err(_) => return note_unanswered(),
        }
    }
}

/// The months to ask Simkl about: its dates can be a day off, and the month
/// after says whether a season goes on.
fn months(entries: &[Entry]) -> BTreeSet<(i32, u32)> {
    let shows = entries.iter().filter(|e| e.kind == Kind::Show && e.on_tmdb.is_some());
    let days = shows.flat_map(|e| [dates::plus_days(e.date, -1), dates::plus_days(e.date, 1)]);
    days.map(dates::parts).flat_map(|(year, month, _)| [(year, month), month_after((year, month))]).collect()
}

pub(crate) fn month_after((year, month): (i32, u32)) -> (i32, u32) {
    if month == 12 { (year + 1, 1) } else { (year, month + 1) }
}

/// Whether a month has the episode as its season's last, and the season
/// doesn't go on after it. Unknown until the month after is there too.
pub(crate) fn ends(months: &Months, n: &Finale) -> bool {
    let later = |m: &SeasonEnds| m.latest.get(&(n.show, n.season)).is_some_and(|e| *e > n.episode);
    months.iter().any(|(month, m)| m.ends.contains_key(n) && months.contains_key(&month_after(*month))) && !months.values().any(later)
}

pub(crate) fn ended() -> MutexGuard<'static, Months> {
    ENDED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The entries of `days` (and a day either side), from what was asked for
/// them and what is known already.
pub async fn found(basis: &Basis, raw: Raw, jf: Option<&jellyfin::Client>, days: &Range<i32>, hearts: Hearts) -> Found {
    let mut failed = Vec::new();
    let mut any = raw.jellyfin.is_none() && raw.anilist.is_none();
    let mut failure = |name: &'static str, e: anyhow::Error| {
        log::info!("calendar: {name}: {e}");
        note(&e);
        failed.push(name);
    };
    let wide = days.start - 1..days.end + 1;
    let lib = basis.lib.as_deref();
    let jellyfin = match (raw.jellyfin, jf) {
        (Some(Ok(mut items)), Some(c)) => {
            any = true;
            let have: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
            items.extend(basis.upcoming.iter().filter(|i| !have.contains(&i.id)).cloned());
            jellyfin_entries(c, lib, basis.mapper.as_ref(), items)
        }
        (Some(Err(e)), _) => {
            failure("Jellyfin", e);
            Vec::new()
        }
        _ => Vec::new(),
    };
    let anilist = match raw.anilist {
        Some(Ok(schedule)) => {
            any = true;
            anilist_entries(lib, basis.mapper.as_ref(), &schedule, &basis.seerr)
        }
        Some(Err(e)) => {
            failure("AniList", e);
            Vec::new()
        }
        None => Vec::new(),
    };
    let mut entries = merge(within(jellyfin, &wide), within(anilist, &wide), within(basis.seerr.clone(), &wide));
    if let Some(seasons) = &basis.seasons {
        crate::match_fixes::with(|fixes| tell_seasons(&mut entries, lib, seasons, basis.mapper.as_ref(), fixes));
    }
    ask_finales(&entries).await;
    let now = Instant::now();
    for e in &mut entries {
        let Some(id) = e.play_id.as_ref().or(e.library_id.as_ref()) else { continue };
        // A show's or film's heart comes from the library, which was read
        // once: one pressed since then wins.
        let read = if e.library_id.as_ref() == Some(id) { basis.read } else { now };
        e.marks.favourite = hearts(id, e.marks.favourite, read);
    }
    let mut behind = false;
    if let Some(c) = jf {
        // Films come from the cached library, which doesn't follow what was
        // watched since: asked for on their own.
        let films = entries.iter().filter(|e| e.card().1 == "movie").filter_map(|e| e.play_id.clone()).collect();
        match read_marks(c, films, hearts).await {
            Ok(marks) => adopt_marks(&mut entries, &marks),
            Err(e) => {
                log::info!("calendar: what is watched of the films: {e}");
                note(&e);
                behind = true;
            }
        }
    }
    // Requests are looked up side by side and answer in any order.
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    Found { entries, any, failed, behind }
}

/// What is watched of these episodes and films, by id.
pub async fn read_marks(c: &jellyfin::Client, ids: Vec<String>, hearts: Hearts) -> anyhow::Result<HashMap<String, Marks>> {
    let mut marks = HashMap::new();
    // They go in the address, which has only so much room.
    for ids in ids.chunks(100) {
        let page = c.items(&ItemsQuery { no_collections: true, ..ItemsQuery::new().ids(ids).recursive(true) }).await?;
        marks.extend(page.items.iter().map(|i| {
            let mut m = Marks::of(i);
            m.favourite = hearts(&i.id, m.favourite, Instant::now());
            (i.id.clone(), m)
        }));
    }
    Ok(marks)
}

pub fn adopt_marks(entries: &mut [Entry], marks: &HashMap<String, Marks>) {
    for e in entries {
        if let Some(m) = e.play_id.as_ref().and_then(|id| marks.get(id)) {
            e.marks = *m;
        }
    }
}

/// Which seasons the library has. Lists and Discover share what is read, and a
/// read that takes too long goes on for the next load.
fn read_seasons<H: Host>(app: &Arc<H>, jf: jellyfin::Client) -> impl Future<Output = Option<crate::lists::LibraryIndex>> + use<H> {
    let app2 = app.clone();
    let read = app.rt().spawn(noting(async move { crate::lists::library_by_season(&app2, &jf, false, |hit| hit.favourite).await }));
    let by = tokio::time::Instant::now() + SEASONS_WAIT;
    async move {
        match tokio::time::timeout_at(by, read).await {
            Ok(Ok((read, missed))) => {
                keep(missed);
                match read {
                    Ok((library, _)) => return Some(library),
                    Err(e) => {
                        log::info!("calendar: the seasons of the library: {e}");
                        note(&e);
                    }
                }
            }
            Ok(Err(e)) => log::warn!("calendar: the seasons of the library: {e}"),
            Err(_) => note_unanswered(),
        }
        None
    }
}

/// An anime is one season, so where the library has its show without that one
/// it isn't in the library: it opens its own page. Until here it goes by the
/// show, as the other sources do that it is merged with. `lib` has the hearts.
fn tell_seasons(entries: &mut [Entry], lib: Option<&LibraryIndex>, seasons: &crate::lists::LibraryIndex, mapper: Option<&animemap::Mapper>, fixes: &Fixes) {
    for e in entries.iter_mut().filter(|e| e.play_id.is_none()) {
        let (Some(anime), Some(show)) = (e.anilist, &e.library_id) else { continue };
        // AniList can have a later part of a season on its own. The library
        // that has files of the season is where the rest of it comes.
        if e.season.is_some_and(|n| seasons.seasons.get(show).is_some_and(|there| there.contains(&n))) {
            continue;
        }
        // Matched by hand (Fix match).
        if fixes.titles_for(anime).iter().any(|(id, _)| id == show) {
            continue;
        }
        let is_another = |copy: &LibHit| copy.id != *show && fixes.ruled_out(&copy.id, None, anime);
        match seasons.show_with(show, &SeasonAt::of(mapper, anime)) {
            Ok(Some(copy)) if copy.id == *show => {}
            Ok(None) => {}
            Ok(Some(copy)) if !is_another(&copy) => {
                e.open = Open::Item { id: copy.id.clone(), kind: copy.kind };
                e.marks = lib.and_then(|l| l.get(&copy.id)).map(Marks::of_show).unwrap_or_default();
                e.library_id = Some(copy.id);
            }
            Ok(Some(_)) | Err(()) => {
                (e.open, e.library_id, e.marks) = (Open::Anime(anime), None, Marks::default());
                if e.requested {
                    e.status = Status::Requested;
                } else if e.kind != Kind::Movie {
                    // Seerr can call the show available without this season.
                    e.status = Status::Airing;
                }
            }
        }
    }
}

/// Asks for what every week needs. While Seerr can't be reached, its requests
/// stay as they are in `before`, what was known of the same Seerr.
pub async fn basis(
    app: &Arc<impl Host>,
    jf: &Option<jellyfin::Client>,
    anilist: &Option<trackers::anilist::Client>,
    seerr: &Option<seerr::Client>,
    before: Option<Arc<Basis>>,
) -> Arc<Basis> {
    let lib = async {
        match jf {
            Some(jf) => Some(crate::anime_match::library(jf).await),
            None => None,
        }
    };
    let mapper = async { if anilist.is_some() { crate::tracking::anime_mapper(app).await } else { None } };
    let seasons = jf.clone().filter(|_| anilist.is_some()).map(|jf| read_seasons(app, jf));
    let (lib, mapper) = tokio::join!(lib, mapper);
    let read = Instant::now();
    let mut failed = Vec::new();
    let lib = lib.and_then(|r| {
        r.map_err(|e| {
            log::info!("library for the calendar: {e}");
            note(&e);
            failed.push("Jellyfin");
        })
        .ok()
    });
    let lib_ref = lib.as_deref();
    let (upcoming, jf_span, al_span, seerr, seasons) = tokio::join!(
        async {
            match jf {
                Some(c) => c.upcoming(UPCOMING_LIMIT).await,
                None => Ok(Vec::new()),
            }
        },
        async {
            match jf {
                Some(c) => Some(jellyfin_span(c).await),
                None => None,
            }
        },
        async {
            match anilist {
                Some(c) => Some(anilist_span(c).await),
                None => None,
            }
        },
        async {
            match seerr {
                Some(c) => Some(seerr_entries(c, lib_ref, mapper.as_ref()).await),
                None => None,
            }
        },
        async { seasons?.await },
    );
    let upcoming = upcoming.unwrap_or_else(|e| {
        log::info!("calendar: upcoming episodes: {e}");
        note(&e);
        failed.push("Jellyfin");
        Vec::new()
    });
    let mut spans = Vec::new();
    let mut take = |name: &'static str, r: Option<anyhow::Result<Option<(Date, Date)>>>| match r {
        Some(Ok(Some((from, to)))) => spans.push((name, from, to)),
        Some(Err(e)) => {
            log::info!("calendar: {name}'s dates: {e}");
            note(&e);
            failed.push(name);
        }
        _ => {}
    };
    let last_upcoming = upcoming.iter().filter_map(|i| i.premiere_date.as_deref().and_then(day_of)).max();
    take("AniList", al_span);
    take("Jellyfin", jf_span.map(|r| r.map(|span| widen(span, last_upcoming))));
    let mut seerr_kept = false;
    let seerr = seerr.map(|r| {
        r.or_else(|e| {
            // One that turns the app away is no reason to go on showing them.
            let Some(before) = before.filter(|b| !b.seerr.is_empty() && e.again().is_some()) else { return Err(e) };
            log::info!("calendar: Seerr's requests stay as they were: {e}");
            note(&e);
            seerr_kept = true;
            Ok(before.seerr.clone())
        })
    });
    let (seerr, seerr_span) = match seerr {
        Some(Ok(entries)) => {
            let dates = || entries.iter().map(|e| e.date);
            let span = dates().min().zip(dates().max());
            (entries, Some(Ok(span)))
        }
        Some(Err(e)) => (Vec::new(), Some(Err(e))),
        None => (Vec::new(), None),
    };
    take("Seerr", seerr_span);
    // Sorted first: one service can fail at several of these.
    failed.sort_unstable();
    failed.dedup();
    Arc::new(Basis { lib, seasons, read, mapper, upcoming, seerr, seerr_kept, spans, failed })
}

fn widen(span: Option<(Date, Date)>, day: Option<Date>) -> Option<(Date, Date)> {
    match (span, day) {
        (Some((from, to)), Some(day)) => Some((from.min(day), to.max(day))),
        (span, day) => span.or(day.map(|d| (d, d))),
    }
}

/// The air dates of the library's first and last episode.
async fn jellyfin_span(c: &jellyfin::Client) -> anyhow::Result<Option<(Date, Date)>> {
    let edge = |order| {
        ItemsQuery::new()
            .types([ItemKind::Episode])
            .recursive(true)
            // Leaves out episodes without a date, which would come first.
            .premiered_between("1900-01-01T00:00:00Z", "2200-01-01T00:00:00Z")
            .sort([SortBy::PremiereDate], order)
            .limit(1)
    };
    let (first, last) = (edge(SortOrder::Ascending), edge(SortOrder::Descending));
    let (first, last) = tokio::try_join!(c.items(&first), c.items(&last))?;
    let day = |page: Vec<Item>| page.first().and_then(|i| i.premiere_date.as_deref().and_then(day_of));
    Ok(day(first.items).zip(day(last.items)))
}

/// Library episodes that premiered between two dates: files, by air date.
async fn jellyfin_items(c: &jellyfin::Client, start: Date, end: Date) -> anyhow::Result<Vec<Item>> {
    let iso = |d: Date| format!("{}T00:00:00Z", d.strftime("%Y-%m-%d"));
    // A day either side: air dates are stored at midnight UTC, or in the
    // server's zone, and are read back as plain dates.
    let q = ItemsQuery::new()
        .types([ItemKind::Episode])
        .recursive(true)
        .premiered_between(iso(dates::plus_days(start, -1)), iso(dates::plus_days(end, 1)))
        .fields(["ProviderIds", "ParentId"])
        .limit(JELLYFIN_LIMIT);
    Ok(c.items(&q).await?.items)
}

fn jellyfin_entries(c: &jellyfin::Client, lib: Option<&LibraryIndex>, mapper: Option<&animemap::Mapper>, items: Vec<Item>) -> Vec<Entry> {
    let mut out = Vec::new();
    for it in items {
        let Some(date) = it.premiere_date.as_deref().and_then(day_of) else { continue };
        let Some(series_id) = it.series_id.clone() else { continue };
        let series = lib.and_then(|l| l.get(&series_id));
        let anime = series.is_some_and(|s| s.provider_id("AniList").is_some() || s.provider_id("AniDB").is_some());
        let virtual_item = it.location_type.as_deref() == Some("Virtual");
        let detail = episode_detail(&it, true);
        let safe_detail = episode_detail(&it, false);
        let image = it
            .series_primary_image_tag
            .as_deref()
            .map(|tag| c.image_url(&series_id, ImageType::Primary, Some(300), Some(tag)));
        let number = it.index_number.and_then(|n| u32::try_from(n).ok());
        let on_tmdb = || {
            let show = series?.provider_id("Tmdb")?.parse().ok()?;
            // A file with two episodes ends with the second.
            let last = it.index_number_end.or(it.index_number)?;
            Some(Finale { show, season: u32::try_from(it.parent_index_number?).ok()?, episode: u32::try_from(last).ok()? })
        };
        let on_tmdb = on_tmdb();
        let season = it.parent_index_number.and_then(|n| u32::try_from(n).ok());
        let anilist = || {
            let id = |name| series?.provider_id(name)?.trim().parse().ok();
            anime_of(mapper?, animemap::EpisodeQuery { tvdb_id: id("Tvdb"), tmdb_id: id("Tmdb"), season: season?, episode: number?, ..Default::default() })
        };
        let anilist = anilist();
        out.push(Entry {
            key: format!("jf:{}", it.id),
            date,
            at: None,
            title: it.series_name.clone().unwrap_or_else(|| it.name.clone()),
            detail,
            safe_detail,
            status: if virtual_item { Status::Airing } else { Status::Available },
            sources: JELLYFIN,
            kind: if anime { Kind::Anime } else { Kind::Show },
            image,
            open: Open::Item { id: series_id.clone(), kind: "series" },
            library_id: Some(series_id),
            anilist,
            season,
            requested: false,
            on_seerr: anilist.zip(mapper).and_then(|(id, m)| season_on_seerr(m, u32::try_from(id).ok()?)).into_iter().collect(),
            number,
            on_tmdb,
            finale: false,
            play_id: (!virtual_item).then(|| it.id.clone()),
            marks: if virtual_item { series.map(Marks::of_show).unwrap_or_default() } else { Marks::of(&it) },
        });
    }
    out
}

/// "S2 · E5 · Low Water", or without the name when not `named`.
fn episode_detail(it: &Item, named: bool) -> String {
    let mut parts = Vec::new();
    match (it.parent_index_number, it.index_number) {
        (Some(s), None) => parts.push(format!("S{s}")),
        (None, None) => {}
        _ => parts.push(crate::cards::episode_code(it)),
    }
    if named && !it.name.is_empty() && !it.name.starts_with("Episode ") {
        parts.push(it.name.clone());
    }
    parts.join(" · ")
}

/// The anime followed on AniList, in a steady order.
async fn followed_ids(c: &trackers::anilist::Client) -> anyhow::Result<Vec<u64>> {
    let mut ids: Vec<u64> = crate::followed::followed(c).await?.iter().map(|e| e.media_id).collect();
    ids.sort_unstable();
    Ok(ids)
}

/// The days of the first and last episode AniList has a time for.
async fn anilist_span(c: &trackers::anilist::Client) -> anyhow::Result<Option<(Date, Date)>> {
    let span = c.airing_span(&followed_ids(c).await?).await?;
    Ok(span.and_then(|(from, to)| Some((dates::at(from)?.date(), dates::at(to)?.date()))))
}

/// Episodes of the anime you follow that air between two times.
async fn anilist_schedule(c: &trackers::anilist::Client, from: i64, to: i64) -> anyhow::Result<Arc<Vec<ScheduledEpisode>>> {
    let ids = followed_ids(c).await?;
    if ids.is_empty() {
        return Ok(Arc::default());
    }
    let fetch = async { c.airing_schedule(&ids, from - 1, to).await.map(Arc::new) };
    Ok(SCHEDULE.get((ids.clone(), from, to), |_| SCHEDULE_FRESH_FOR, fetch).await?)
}

/// What a scheduled anime can be on Seerr: what the anime lists say, or if
/// they don't have it yet, the `requests` of its name. Not a show that it was
/// ruled out of by hand (Fix match), nor its show if it is a special: Seerr
/// has no dates of those. AniList has some of TMDB's films as specials.
fn on_seerr(mapper: Option<&animemap::Mapper>, s: &ScheduledEpisode, movie: bool, requests: &[Entry], fixes: &Fixes) -> Vec<OnSeerr> {
    let mut places = Vec::new();
    let mut special = false;
    if let Some((id, m)) = u32::try_from(s.media_id).ok().zip(mapper) {
        special = !movie && m.is_special(id);
        let films = m.movie_for_anilist(id).into_iter().flat_map(|r| r.tmdb);
        places.extend(films.map(|tmdb| OnSeerr { movie: true, tmdb: tmdb.into(), season: None }));
        places.extend(season_on_seerr(m, id).filter(|_| !movie));
    }
    if places.is_empty() && !special {
        // A later season has the name of its show there.
        let called: Vec<String> = names(&s.title).flat_map(|n| [Some(fold(n)), plain_name(n).map(|n| fold(&n))]).flatten().collect();
        let same = requests.iter().filter(|r| called.contains(&fold(&r.title))).flat_map(|r| &r.on_seerr);
        places.extend(same.filter(|p| p.movie == movie));
    }
    // Moved to another season of the show, it still belongs to it.
    let chosen = fixes.titles_for(s.media_id);
    let wrong = |id: &String| fixes.ruled_out(id, None, s.media_id) && !chosen.iter().any(|(c, _)| c == id);
    let ruled_out = |r: &&Entry| r.library_id.as_ref().is_some_and(wrong);
    let not: Vec<OnSeerr> = requests.iter().filter(ruled_out).flat_map(|r| r.on_seerr.clone()).collect();
    places.retain(|p| !not.iter().any(|n| (n.movie, n.tmdb) == (p.movie, p.tmdb)));
    places
}

/// The season of a show that an anime is on Seerr. None for a special.
fn season_on_seerr(mapper: &animemap::Mapper, anilist: u32) -> Option<OnSeerr> {
    let show = mapper.series_for_anilist(anilist).filter(|_| !mapper.is_special(anilist))?;
    // One that runs on into another season is in both.
    let season = show.tmdb_season.filter(|_| !mapper.spans_seasons(anilist));
    Some(OnSeerr { movie: false, tmdb: show.tmdb?.into(), season })
}

/// What an episode of Jellyfin's or Seerr's is on AniList, if its show is an
/// anime, to tell whether the library has that season ([`tell_seasons`]).
fn anime_of(mapper: &animemap::Mapper, mut episode: animemap::EpisodeQuery) -> Option<u64> {
    episode.absolute_episode = (episode.season == 1).then_some(episode.episode);
    mapper.resolve_episode(&episode).map(|t| t.anilist_id.into())
}

fn anilist_entries(lib: Option<&LibraryIndex>, mapper: Option<&animemap::Mapper>, schedule: &[ScheduledEpisode], requests: &[Entry]) -> Vec<Entry> {
    let mut out = Vec::new();
    let fixes = crate::match_fixes::with(Clone::clone);
    for s in schedule.iter() {
        let Some(at) = dates::at(s.airing_at) else { continue };
        let series = lib.and_then(|l| l.series_for_anilist(mapper, s.media_id)).map(|m| m.series);
        let movie = s.format.as_deref() == Some("MOVIE");
        let open = match series {
            Some(item) => Open::Item { id: item.id.clone(), kind: "series" },
            None => Open::Anime(s.media_id),
        };
        let detail = if movie { "Movie".into() } else { format!("Ep {}", s.episode) };
        out.push(Entry {
            key: format!("al:{}:{}", s.media_id, s.episode),
            date: at.date(),
            at: Some(s.airing_at),
            title: s.title.display().unwrap_or("Untitled").to_owned(),
            safe_detail: detail.clone(),
            detail,
            status: Status::Airing,
            sources: ANILIST,
            kind: if movie { Kind::Movie } else { Kind::Anime },
            image: s.cover.clone(),
            open,
            library_id: series.map(|i| i.id.clone()),
            anilist: Some(s.media_id),
            season: None,
            requested: false,
            on_seerr: on_seerr(mapper, s, movie, requests, &fixes),
            number: (!movie).then_some(s.episode),
            on_tmdb: None,
            finale: !movie && s.last,
            play_id: None,
            marks: series.map(Marks::of_show).unwrap_or_default(),
        });
    }
    out
}

type SeerrDate = (Date, String, String, Option<u32>, Option<u32>);

/// What Seerr says about a requested title, for its dates.
#[derive(Debug, Clone)]
struct SeerrInfo {
    title: String,
    poster: Option<String>,
    /// (date, detail, safe detail, season, episode) for each date in the
    /// title's future or recent past: of every season, asked for or not, the
    /// next episode last.
    dates: Vec<SeerrDate>,
}

impl SeerrInfo {
    /// The dates that go with a request for `seasons`, or for all when empty:
    /// their premieres, and the next episode unless one of them is that day.
    fn dates_of(&self, seasons: &[u32]) -> Vec<&SeerrDate> {
        let asked = |season: &Option<u32>| seasons.is_empty() || season.is_none_or(|n| seasons.contains(&n));
        let mut out: Vec<&SeerrDate> = Vec::new();
        for date in &self.dates {
            let (day, _, _, season, episode) = date;
            let goes = if episode.is_some() { !out.iter().any(|d| d.0 == *day) } else { asked(season) };
            if goes {
                out.push(date);
            }
        }
        out
    }
}

async fn seerr_info(c: &seerr::Client, r: &seerr::MediaRequest) -> Option<SeerrInfo> {
    let movie = r.media_type == seerr::MediaType::Movie;
    if let Ok(g) = SEERR_CACHE.lock()
        && let Some((at, info)) = g.as_ref().and_then(|m| m.get(&(movie, r.tmdb_id)))
        && at.elapsed() < SEERR_FRESH_FOR
    {
        return Some(info.clone());
    }
    let info = if movie {
        let d = c.movie_details(r.tmdb_id).await.inspect_err(note_title).map_err(|e| log::info!("seerr movie {}: {e}", r.tmdb_id)).ok()?;
        SeerrInfo {
            title: d.title,
            poster: d.poster_path.as_deref().map(|p| seerr::poster_url(p, 342)),
            dates: d.release_date.as_deref().and_then(day_of).map(|day| (day, "Movie".to_owned(), "Movie".to_owned(), None, None)).into_iter().collect(),
        }
    } else {
        let d = c.tv_details(r.tmdb_id).await.inspect_err(note_title).map_err(|e| log::info!("seerr show {}: {e}", r.tmdb_id)).ok()?;
        let mut dates: Vec<SeerrDate> = Vec::new();
        for s in &d.seasons {
            if s.season_number == 0 {
                continue;
            }
            if let Some(day) = s.air_date.as_deref().and_then(day_of) {
                let detail = format!("Season {} premiere", s.season_number);
                dates.push((day, detail.clone(), detail, Some(s.season_number), None));
            }
        }
        if let Some(n) = &d.next_episode
            && let Some(day) = n.air_date.as_deref().and_then(day_of)
        {
            let code = crate::cards::code(n.season, n.episode);
            let mut detail = code.clone();
            if !n.name.is_empty() && !n.name.starts_with("Episode ") {
                detail = format!("{detail} · {}", n.name);
            }
            dates.push((day, detail, code, Some(n.season), Some(n.episode)));
        }
        SeerrInfo { title: d.name, poster: d.poster_path.as_deref().map(|p| seerr::poster_url(p, 342)), dates }
    };
    if let Ok(mut g) = SEERR_CACHE.lock() {
        g.get_or_insert_with(HashMap::new).insert((movie, r.tmdb_id), (Instant::now(), info.clone()));
    }
    Some(info)
}

/// Your Seerr requests on all their release dates.
async fn seerr_entries(c: &seerr::Client, lib: Option<&LibraryIndex>, mapper: Option<&animemap::Mapper>) -> anyhow::Result<Vec<Entry>> {
    let requests = c.requests(REQUESTS).await?;
    let in_library = |r: &seerr::MediaRequest| {
        lib.and_then(|l| l.by_tmdb(if r.media_type == seerr::MediaType::Movie { ItemKind::Movie } else { ItemKind::Series }, r.tmdb_id))
    };
    // One title can have several requests (more seasons later): look it up
    // once, with the seasons of all of them (none listed means every season).
    let mut titles: Vec<seerr::MediaRequest> = Vec::new();
    for r in requests {
        // It came and was deleted: nobody waits for it any more.
        if r.is_gone() && in_library(&r).is_none() {
            continue;
        }
        let movie = r.media_type == seerr::MediaType::Movie;
        match titles.iter_mut().find(|t| (t.media_type == seerr::MediaType::Movie) == movie && t.tmdb_id == r.tmdb_id) {
            Some(t) => {
                if t.seasons.is_empty() || r.seasons.is_empty() {
                    t.seasons.clear();
                } else {
                    for n in r.seasons {
                        if !t.seasons.contains(&n) {
                            t.seasons.push(n);
                        }
                    }
                }
            }
            None => titles.push(r),
        }
    }
    let mut tasks = tokio::task::JoinSet::new();
    for r in titles {
        let c = c.clone();
        tasks.spawn(async move {
            let (info, missed) = noting(seerr_info(&c, &r)).await;
            (r, info, missed)
        });
    }
    let mut out = Vec::new();
    while let Some(done) = tasks.join_next().await {
        let Ok((r, info, missed)) = done else { continue };
        keep(missed);
        let Some(info) = info else { continue };
        let movie = r.media_type == seerr::MediaType::Movie;
        let item = in_library(&r);
        // A film that is here is here, whatever Seerr has heard of it.
        let available = r.media_status == seerr::MediaStatus::Available || (movie && item.is_some());
        let anime = item.is_some_and(|i| i.provider_id("AniList").is_some() || i.provider_id("AniDB").is_some());
        for &(date, ref detail, ref safe_detail, season, episode) in info.dates_of(&r.seasons) {
            let kind = if movie { Kind::Movie } else if anime { Kind::Anime } else { Kind::Show };
            let open = match item {
                Some(i) => Open::Item { id: i.id.clone(), kind: if movie { "movie" } else { "series" } },
                None => Open::Title(format!("{}:{}", if movie { "movie" } else { "tv" }, r.tmdb_id)),
            };
            // A show's next episode can be of a season nobody asked for.
            let asked = r.seasons.is_empty() || season.is_none_or(|n| r.seasons.contains(&n));
            let anilist = || {
                let numbering = animemap::Numbering::Tmdb;
                anime_of(mapper?, animemap::EpisodeQuery { tmdb_id: r.tmdb_id.try_into().ok(), season: season?, episode: episode.unwrap_or(1), numbering, ..Default::default() })
            };
            out.push(Entry {
                key: format!("se:{}:{}:{date}", if movie { "m" } else { "t" }, r.tmdb_id),
                date,
                at: None,
                title: info.title.clone(),
                detail: detail.clone(),
                safe_detail: safe_detail.clone(),
                status: match (asked, available) {
                    (false, _) => Status::Airing,
                    (true, true) => Status::Available,
                    (true, false) => Status::Requested,
                },
                sources: SEERR,
                kind,
                image: info.poster.clone(),
                open,
                library_id: item.map(|i| i.id.clone()),
                anilist: anilist(),
                season,
                requested: asked && !available,
                on_seerr: vec![OnSeerr { movie, tmdb: r.tmdb_id, season }],
                number: None,
                on_tmdb: season.zip(episode).map(|(season, episode)| Finale { show: r.tmdb_id, season, episode }),
                finale: false,
                play_id: item.filter(|_| movie).map(|i| i.id.clone()),
                marks: item.map(if movie { Marks::of } else { Marks::of_show }).unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

/// Joins the three lists: an AniList episode takes in a Jellyfin episode
/// of the same library series on the same day; a Seerr show joins a
/// library entry of the same series on the same day, and a Seerr title the
/// AniList episodes of the same title around that day.
fn merge(jellyfin: Vec<Entry>, anilist: Vec<Entry>, seerr: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut jellyfin: Vec<Option<Entry>> = jellyfin.into_iter().map(Some).collect();
    // Which episodes AniList has, to leave each its own file.
    let numbers: Vec<_> = anilist.iter().map(|a| (a.library_id.clone(), a.number, a.date)).collect();
    for mut a in anilist {
        let slot = a.library_id.as_ref().and_then(|lib_id| {
            let near = |x: Date, y: Date| dates::days_between(x, y).abs() <= 1;
            let of_show = |j: &Entry| j.library_id.as_ref() == Some(lib_id) && near(j.date, a.date);
            // The numbers can differ (a season AniList counts on from the
            // last), so they only say what goes first, and what belongs to
            // another of its episodes around that day.
            let same = |j: &Entry| a.number.is_some() && j.number == a.number;
            let taken = |j: &Entry| {
                j.number.is_some() && !same(j) && numbers.iter().any(|(id, n, day)| id.as_ref() == Some(lib_id) && *n == j.number && near(*day, j.date))
            };
            // Then the same day before a day either side, since AniList's
            // date is local and Jellyfin's is the air date where it aired
            // (a late-night Tokyo episode is a day ahead of Europe).
            let candidates = jellyfin.iter().enumerate().filter_map(|(i, j)| Some((i, j.as_ref()?)));
            candidates
                .filter(|(_, j)| of_show(j) && !taken(j))
                .min_by_key(|(_, j)| (!same(j), j.date != a.date, j.number))
                .map(|(i, _)| i)
        });
        if let Some(j) = slot.and_then(|i| jellyfin[i].take()) {
            a.sources |= JELLYFIN;
            a.on_tmdb = j.on_tmdb;
            if j.status == Status::Available {
                a.status = Status::Available;
                a.play_id = j.play_id;
                a.marks = j.marks;
            }
            if a.image.is_none() {
                a.image = j.image;
            }
        }
        out.push(a);
    }
    out.extend(jellyfin.into_iter().flatten());
    for s in seerr {
        let of_show = |e: &Entry| s.library_id.is_some() && e.library_id == s.library_id && e.date == s.date;
        if let Some(e) = out.iter_mut().find(|e| of_show(e)) {
            e.sources |= SEERR;
            // Another season of the show can have an episode that day.
            let asked = |e: &Entry| s.requested && e.on_seerr.iter().any(|p| s.on_seerr.iter().any(|o| p.is(o)));
            out.iter_mut().filter(|e| of_show(e) && asked(e)).for_each(|e| e.requested = true);
            continue;
        }
        // As with Jellyfin's, the dates can be a day apart. Two episodes on
        // one day are both what was asked for.
        let apart = |e: &Entry| dates::days_between(e.date, s.date).abs();
        let same = |e: &Entry| e.sources & ANILIST != 0 && apart(e) <= 1 && e.on_seerr.iter().any(|p| s.on_seerr.iter().any(|o| p.is(o)));
        let Some(day) = out.iter().filter(|e| same(e)).min_by_key(|e| apart(e)).map(|e| e.date) else {
            out.push(s);
            continue;
        };
        let alone = out.iter().filter(|e| e.date == day && same(e)).count() == 1;
        for e in out.iter_mut().filter(|e| e.date == day && same(e)) {
            e.sources |= SEERR;
            e.requested |= s.requested;
            if s.kind == Kind::Movie && e.kind != Kind::Movie {
                // AniList has it as a special.
                (e.kind, e.finale) = (Kind::Movie, false);
                e.detail.clone_from(&s.detail);
                e.safe_detail.clone_from(&s.safe_detail);
            }
            if alone && e.on_tmdb.is_none() {
                e.on_tmdb = s.on_tmdb;
            }
            if e.image.is_none() {
                e.image.clone_from(&s.image);
            }
            if s.library_id.is_some() && (s.kind == Kind::Movie || e.library_id.is_none()) {
                // A film's own entry says more than the show it goes with.
                e.library_id.clone_from(&s.library_id);
                e.open = s.open.clone();
                e.play_id.clone_from(&s.play_id);
                e.marks = s.marks;
            }
            // That a show is here says nothing about this episode.
            let film = s.kind == Kind::Movie && e.status != Status::Available;
            if film || e.library_id.is_none() && s.status == Status::Requested {
                e.status = s.status;
            }
        }
    }
    out
}

// ----- Showing ------------------------------------------------------------------------

/// "21 to 27 Dec 2026", "29 Dec 2026 to 4 Jan 2027", "28 Dec to 3 Jan 2027".
pub fn week_title(start: i32) -> String {
    let (start, end) = (date(start), date(start + 6));
    if start.year() != end.year() {
        format!("{} to {}", start.strftime("%-d %b %Y"), end.strftime("%-d %b %Y"))
    } else if start.month() != end.month() {
        format!("{} to {}", start.strftime("%-d %b"), end.strftime("%-d %b %Y"))
    } else {
        format!("{} to {}", start.strftime("%-d"), end.strftime("%-d %b %Y"))
    }
}

/// The month a week counts as: the one its Sunday is in.
pub fn month_title(start: i32) -> String {
    date(start + 6).strftime("%B %Y").to_string()
}

/// What the user picked in the Calendar's filters. Nothing picked in a group
/// lets all of it through.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picks<S> {
    /// "anilist", "jellyfin", "seerr".
    pub sources: Vec<S>,
    /// The keys of [`Kind`].
    pub kinds: Vec<S>,
    /// The keys of [`Status`].
    pub statuses: Vec<S>,
}

impl<S: AsRef<str>> Picks<S> {
    pub fn pass(&self, e: &Entry) -> bool {
        let from = |s: &S| match s.as_ref() {
            "anilist" => e.sources & ANILIST != 0,
            "jellyfin" => e.sources & JELLYFIN != 0,
            "seerr" => e.sources & SEERR != 0,
            _ => false,
        };
        let has = |picked: &[S], key: &str| picked.is_empty() || picked.iter().any(|p| p.as_ref() == key);
        (self.sources.is_empty() || self.sources.iter().any(from)) && has(&self.kinds, e.kind.key()) && has(&self.statuses, e.status.key())
    }
}

/// The order of a day's entries: those with a time in time order, then the
/// rest by title; or all `by_title`.
pub fn order(a: &Entry, b: &Entry, by_title: bool) -> std::cmp::Ordering {
    let time = || a.at.unwrap_or(i64::MAX).cmp(&b.at.unwrap_or(i64::MAX));
    let title = || a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| a.detail.cmp(&b.detail));
    if by_title { title().then_with(time) } else { time().then_with(title) }
}

/// The grey line about the sources that didn't answer.
pub fn failed_note(failed: &[&str]) -> String {
    sign::missing(&Party::ALL.into_iter().filter(|p| failed.contains(&p.name())).collect::<Vec<_>>())
}

/// What stands where the dates end: a title, and how far each source goes.
pub fn end_words(after: bool, spans: &[(&str, Date, Date)], failed: &[&str], today: Date) -> (String, String) {
    let (title, mut text) = match after {
        false => ("This is where your calendar starts", "Nothing in your library, lists or requests has an earlier date.".to_owned()),
        true => {
            let mut ahead: Vec<String> = spans
                .iter()
                .filter(|(_, _, to)| *to >= today)
                .map(|(name, _, to)| format!("{} on {name}", to.strftime("%-d %b %Y")))
                .collect();
            let title = if ahead.is_empty() { "Nothing later has a date yet" } else { "That's everything with a date so far" };
            let last = ahead.pop();
            let dates = match last {
                Some(last) if ahead.is_empty() => format!("Dates go up to {last}. "),
                Some(last) => format!("Dates go up to {} and {last}. ", ahead.join(", ")),
                None => String::new(),
            };
            (title, format!("{dates}New ones show up here once they're known."))
        }
    };
    if !failed.is_empty() {
        text = format!("There may be more: {} couldn't be reached.", failed.join(" and "));
    }
    (title.to_owned(), text)
}

/// Every source failed: who, and what to check. AniList is a web
/// service, so it only needs `this` device online; servers need running.
pub fn unreachable_message(failed: &[&str], this: &str) -> String {
    let servers: Vec<&str> = failed.iter().copied().filter(|&f| f != "AniList").collect();
    let check = match servers.len() {
        0 => format!("Check that this {this} is online."),
        1 => format!("Check that {} is running and this {this} is online.", servers[0]),
        _ => format!("Check that {} are running and this {this} is online.", servers.join(" and ")),
    };
    format!("{} couldn't be reached. {check}", failed.join(" and "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use trackers::simkl::Airs;

    fn d(y: i32, m: u32, day: u32) -> Date {
        crate::dates::date(y, m, day).unwrap()
    }

    #[tokio::test]
    async fn what_came_and_was_deleted_is_no_longer_requested() {
        use serde_json::json;
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |p: &str, body| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body));
        let film = |id: u64, tmdb: u64, status: u32, is_4k: bool, media: [u32; 2]| {
            json!({ "id": id, "type": "movie", "status": status, "is4k": is_4k,
                "media": { "tmdbId": tmdb, "mediaType": "movie", "status": media[0], "status4k": media[1] } })
        };
        // The first was deleted. Of the second only the version in 4K was, and it is still waited for.
        let requests = [film(3, 990_001, 5, false, [7, 1]), film(2, 990_002, 5, true, [3, 7]), film(1, 990_002, 2, false, [3, 7])];
        answer("/api/v1/request", json!({ "results": requests })).mount(&server).await;
        for id in [990_001, 990_002] {
            answer(&format!("/api/v1/movie/{id}"), json!({ "id": id, "title": "Film", "releaseDate": "2027-01-02" })).mount(&server).await;
        }
        let c = seerr::Client::new(&server.uri(), "key").unwrap();
        let listed = seerr_entries(&c, None, None).await.unwrap();
        assert_eq!(listed.iter().map(|e| (e.key.as_str(), e.status)).collect::<Vec<_>>(), [("se:m:990002:2027-01-02", Status::Requested)]);
    }

    #[tokio::test]
    async fn only_seasons_that_were_asked_for_are_requested() {
        use serde_json::json;
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |p: &str, body| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body));
        let show = |id: u64, tmdb: u64, status: u32, seasons: &[u32]| {
            let seasons: Vec<_> = seasons.iter().map(|n| json!({ "seasonNumber": n, "status": 2 })).collect();
            json!({ "id": id, "type": "tv", "status": 2, "is4k": false, "seasons": seasons,
                "media": { "tmdbId": tmdb, "mediaType": "tv", "status": status } })
        };
        // The next episode is of season 3 each time.
        let requests = [show(5, 990_011, 3, &[1]), show(4, 990_012, 3, &[1]), show(3, 990_012, 3, &[3]), show(2, 990_013, 3, &[]), show(1, 990_014, 5, &[1])];
        answer("/api/v1/request", json!({ "results": requests })).mount(&server).await;
        for id in 990_011..=990_014 {
            let next = json!({ "seasonNumber": 3, "episodeNumber": 4, "airDate": "2027-01-02", "name": "" });
            answer(&format!("/api/v1/tv/{id}"), json!({ "id": id, "name": "Show", "seasons": [], "nextEpisodeToAir": next })).mount(&server).await;
        }
        let c = seerr::Client::new(&server.uri(), "key").unwrap();
        let mut listed = seerr_entries(&c, None, None).await.unwrap();
        listed.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(listed.iter().map(|e| e.status).collect::<Vec<_>>(), [Status::Airing, Status::Requested, Status::Requested, Status::Airing]);
        assert_eq!(listed[0].status_label(0), "New episode");
    }

    /// Seerr's answer about a show is kept for a while, and must not keep the
    /// seasons that were asked for by then.
    #[tokio::test]
    async fn another_season_shows_as_soon_as_it_is_asked_for() {
        use serde_json::json;
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |p: &str, body| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body));
        let requests = |seasons: &[u32]| {
            let seasons: Vec<_> = seasons.iter().map(|n| json!({ "seasonNumber": n, "status": 2 })).collect();
            json!({ "results": [{ "id": 1, "type": "tv", "status": 2, "is4k": false, "seasons": seasons,
                "media": { "tmdbId": 990_021, "mediaType": "tv", "status": 3 } }] })
        };
        let season = |n: u32, day: &str| json!({ "seasonNumber": n, "episodeCount": 8, "airDate": day, "name": "" });
        answer(
            "/api/v1/tv/990021",
            json!({ "id": 990_021, "name": "Show", "seasons": [season(1, "2026-12-01"), season(2, "2027-01-02")],
                "nextEpisodeToAir": { "seasonNumber": 2, "episodeNumber": 1, "airDate": "2027-01-02", "name": "" } }),
        )
        .mount(&server)
        .await;
        let c = seerr::Client::new(&server.uri(), "key").unwrap();
        let mut seen = Vec::new();
        for asked in [&[1][..], &[1, 2], &[2]] {
            let guard = answer("/api/v1/request", requests(asked)).mount_as_scoped(&server).await;
            let mut listed: Vec<_> = seerr_entries(&c, None, None).await.unwrap().into_iter().map(|e| (e.date, e.detail)).collect();
            listed.sort();
            seen.push(listed);
            drop(guard);
        }
        let (first, second) = ((d(2026, 12, 1), "Season 1 premiere".to_owned()), (d(2027, 1, 2), "Season 2 premiere".to_owned()));
        let next = (d(2027, 1, 2), "S2 · E1".to_owned());
        assert_eq!(seen, [vec![first.clone(), next], vec![first, second.clone()], vec![second]]);
    }

    fn entry(key: &str, date: Date, sources: u8, status: Status, lib: Option<&str>) -> Entry {
        Entry {
            key: key.into(),
            date,
            at: None,
            title: key.into(),
            detail: String::new(),
            safe_detail: String::new(),
            status,
            sources,
            kind: Kind::Show,
            image: None,
            open: Open::Title(String::new()),
            library_id: lib.map(Into::into),
            anilist: None,
            season: None,
            requested: false,
            on_seerr: Vec::new(),
            number: None,
            on_tmdb: None,
            finale: false,
            play_id: None,
            marks: Marks::default(),
        }
    }

    #[test]
    fn air_dates_are_plain_dates() {
        assert_eq!(day_of("2026-12-21T00:00:00.0000000Z"), Some(d(2026, 12, 21)));
        assert_eq!(day_of("2026-12-21"), Some(d(2026, 12, 21)));
        assert_eq!(day_of("soon"), None);
        assert_eq!(day_of(""), None);
    }

    #[test]
    fn merges_an_episode_dated_a_day_apart() {
        // AniList's local date is a day behind Jellyfin's Tokyo air date.
        let jf = vec![entry("jf:1", d(2026, 12, 22), JELLYFIN, Status::Available, Some("s1"))];
        let al = vec![Entry { finale: true, ..entry("al:9:3", d(2026, 12, 21), ANILIST, Status::Airing, Some("s1")) }];
        let out = merge(jf, al, Vec::new());
        assert_eq!(out.len(), 1);
        assert!(out[0].finale);
        assert_eq!(out[0].sources, ANILIST | JELLYFIN);
        assert_eq!(out[0].status, Status::Available);
    }

    #[test]
    fn a_show_season_ends_where_simkl_says() {
        let (day, ends) = (d(2026, 12, 21), Finale { show: 987_654, season: 2, episode: 8 });
        ended().extend([((1999, 1), SeasonEnds { ends: [(ends, Airs::On(day))].into(), ..Default::default() }), ((1999, 2), SeasonEnds::default())]);
        let show = |key: &str, episode, sources, lib| Entry { on_tmdb: Some(Finale { episode, ..ends }), ..entry(key, day, sources, Status::Airing, Some(lib)) };
        let jf = vec![show("a7", 7, JELLYFIN, "a"), show("a8", 8, JELLYFIN, "a"), show("b8", 8, JELLYFIN, "b")];
        // AniList doesn't know how long this one is.
        let al = vec![entry("b", day, ANILIST, Status::Airing, Some("b"))];
        let seerr = vec![show("a", 8, SEERR, "a"), show("c7", 7, SEERR, "c"), show("d8", 8, SEERR, "d")];
        let mut out: Vec<_> = merge(jf, al, seerr).into_iter().map(|e| (e.key.clone(), e.ends_season())).collect();
        out.sort();
        assert_eq!(out, [("a7", false), ("a8", true), ("b", true), ("c7", false), ("d8", true)].map(|(k, last)| (k.to_owned(), last)));
    }

    #[test]
    fn simkl_is_asked_only_about_months_with_shows() {
        let of = |date, kind| Entry { kind, on_tmdb: Some(Finale { show: 1, season: 1, episode: 1 }), ..entry("k", date, JELLYFIN, Status::Airing, None) };
        let entries = [of(d(2026, 12, 31), Kind::Show), of(d(2027, 2, 10), Kind::Show), of(d(2026, 10, 5), Kind::Anime), entry("k", d(2026, 9, 1), ANILIST, Status::Airing, None)];
        assert_eq!(Vec::from_iter(months(&entries)), [(2026, 12), (2027, 1), (2027, 2), (2027, 3)]);
    }

    #[test]
    fn a_season_that_goes_on_next_month_has_not_ended() {
        let last = Finale { show: 1, season: 3, episode: 12 };
        let december = SeasonEnds { ends: [(last, Airs::On(d(2026, 12, 30)))].into(), latest: [((1, 3), 12)].into() };
        let mut months = Months::from([((2026, 12), december)]);
        assert!(!ends(&months, &last), "January isn't known yet");
        months.insert((2027, 1), SeasonEnds { latest: [((1, 4), 13), ((2, 3), 13)].into(), ..Default::default() });
        assert!(ends(&months, &last));
        months.insert((2027, 1), SeasonEnds { latest: [((1, 3), 13)].into(), ..Default::default() });
        assert!(!ends(&months, &last));
    }

    #[test]
    fn two_episodes_on_a_day_keep_their_own_files() {
        let day = d(2026, 12, 21);
        let numbered = |key: &str, sources, n| Entry { number: Some(n), play_id: (sources == JELLYFIN).then(|| key.into()), ..entry(key, day, sources, if sources == JELLYFIN { Status::Available } else { Status::Airing }, Some("s1")) };
        let plays = |jf: Vec<Entry>, al: Vec<Entry>| merge(jf, al, Vec::new()).into_iter().map(|e| e.play_id).collect::<Vec<_>>();
        let some = |id: &str| Some(id.to_owned());
        // Only the second is here.
        assert_eq!(plays(vec![numbered("j2", JELLYFIN, 2)], vec![numbered("a1", ANILIST, 1), numbered("a2", ANILIST, 2)]), [None, some("j2")]);
        // Listed the other way round.
        let jf = || vec![numbered("j2", JELLYFIN, 2), numbered("j1", JELLYFIN, 1)];
        assert_eq!(plays(jf(), vec![numbered("a1", ANILIST, 1), numbered("a2", ANILIST, 2)]), [some("j1"), some("j2")]);
        // AniList counts on from the season before: in order.
        assert_eq!(plays(jf(), vec![numbered("a25", ANILIST, 25), numbered("a26", ANILIST, 26)]), [some("j1"), some("j2")]);
    }

    #[test]
    fn hide_spoilers_names_what_was_started() {
        let mut e = entry("jf:1", d(2026, 12, 21), JELLYFIN, Status::Available, Some("s1"));
        (e.detail, e.safe_detail) = ("S1 · E1 · Low Water".into(), "S1 · E1".into());
        assert_eq!(e.shown_safely(), "S1 · E1");
        e.marks.progress = 0.4;
        assert_eq!(e.shown_safely(), "S1 · E1 · Low Water");
        e.marks.set_played(true);
        assert_eq!(e.shown_safely(), "S1 · E1 · Low Water");
        e.marks.set_played(false);
        assert_eq!(e.shown_safely(), "S1 · E1");
    }

    #[test]
    fn merges_the_same_episode_from_two_places() {
        let day = d(2026, 12, 21);
        let mut have = entry("jf:1", day, JELLYFIN, Status::Available, Some("s1"));
        have.play_id = Some("1".into());
        have.marks.played = true;
        let jf = vec![have, entry("jf:2", day, JELLYFIN, Status::Airing, Some("s2"))];
        let mut al = entry("al:9:3", day, ANILIST, Status::Airing, Some("s1"));
        al.at = Some(1);
        let other_day = entry("al:9:4", d(2026, 12, 28), ANILIST, Status::Airing, Some("s1"));
        let se = vec![
            entry("se:t:5", day, SEERR, Status::Requested, Some("s2")),
            entry("se:m:6", day, SEERR, Status::Requested, None),
        ];
        let out = merge(jf, vec![al, other_day], se);
        let keys: Vec<&str> = out.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["al:9:3", "al:9:4", "jf:2", "se:m:6"]);
        // AniList's time with the library's "have it".
        assert_eq!(out[0].sources, ANILIST | JELLYFIN);
        assert_eq!(out[0].status, Status::Available);
        // Space or P plays the library's episode.
        assert_eq!(out[0].play_id.as_deref(), Some("1"));
        assert!(out[0].marks.played);
        assert_eq!(out[1].sources, ANILIST);
        assert_eq!(out[2].sources, JELLYFIN | SEERR);
        assert_eq!(out[0].source_label(), "AniList · Jellyfin");
    }

    fn scheduled(media_id: u64, episode: u32, on: Date, english: &str, format: &str) -> ScheduledEpisode {
        ScheduledEpisode {
            media_id,
            episode,
            last: false,
            airing_at: midnight(on) + 12 * 3600,
            title: trackers::anilist::Title { english: Some(english.into()), ..Default::default() },
            format: Some(format.into()),
            cover: None,
        }
    }

    fn requested(id: &str, title: &str, on: Date) -> Entry {
        let movie = id.starts_with("movie");
        let kind = if movie { Kind::Movie } else { Kind::Show };
        let place = OnSeerr { movie, tmdb: id.split_once(':').unwrap().1.parse().unwrap(), season: (!movie).then_some(1) };
        Entry { title: title.into(), kind, on_seerr: vec![place], open: Open::Title(id.into()), requested: true, ..entry(&format!("se:{id}"), on, SEERR, Status::Requested, None) }
    }

    /// The key, sources and status of each entry.
    fn joined(mapper: Option<&animemap::Mapper>, schedule: &[ScheduledEpisode], seerr: Vec<Entry>) -> Vec<(String, u8, Status)> {
        let anilist = anilist_entries(None, mapper, schedule, &seerr);
        merge(Vec::new(), anilist, seerr).into_iter().map(|e| (e.key, e.sources, e.status)).collect()
    }

    #[test]
    fn a_requested_anime_the_library_lacks_is_one_entry() {
        const XML: &str = r#"<anime-list><anime anidbid="10" tvdbid="1000" defaulttvdbseason="1" tmdbtv="7000" tmdbseason="1"/><anime anidbid="30" tvdbid="1000" defaulttvdbseason="0" tmdbtv="7000" tmdbseason="0"/></anime-list>"#;
        const JSON: &str = r#"[{"type":"TV","anidb_id":10,"anilist_id":110},{"type":"SPECIAL","anidb_id":30,"anilist_id":130},{"type":"MOVIE","anidb_id":20,"anilist_id":120,"themoviedb_id":{"movie":[8000]}}]"#;
        let mapper = animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap();
        let day = d(2027, 1, 8);
        let both = ANILIST | SEERR;
        let show = [scheduled(110, 1, day, "Dusk", "TV")];
        let one = |key: &str| vec![(key.to_owned(), both, Status::Requested)];
        // By the lists, whatever it is called there, and a day apart too.
        assert_eq!(joined(Some(&mapper), &show, vec![requested("tv:7000", "Another name", day)]), one("al:110:1"));
        assert_eq!(joined(Some(&mapper), &show, vec![requested("tv:7000", "Dusk", d(2027, 1, 9))]), one("al:110:1"));
        assert_eq!(joined(Some(&mapper), &[scheduled(120, 1, day, "Dawn", "MOVIE")], vec![requested("movie:8000", "Dawn", day)]), one("al:120:1"));
        // The lists say it is another show, or a film has the number.
        let apart = |r: Entry| joined(Some(&mapper), &show, vec![r]).len();
        assert_eq!(apart(requested("tv:7001", "Dusk", day)), 2);
        assert_eq!(apart(requested("movie:7000", "Dusk", day)), 2);
        assert_eq!(apart(requested("tv:7000", "Dusk", d(2027, 1, 10))), 2);

        // Another season of it, and a show's special.
        let mut second = requested("tv:7000", "Dusk", day);
        second.on_seerr[0].season = Some(2);
        assert_eq!(apart(second), 2);
        let special = [scheduled(130, 1, day, "Dusk", "SPECIAL")];
        assert_eq!(joined(Some(&mapper), &special, vec![requested("tv:7000", "Dusk", day)]).len(), 2);

        // A film that AniList has as a special.
        let special = [scheduled(120, 1, day, "Dawn", "SPECIAL")];
        assert_eq!(joined(Some(&mapper), &special, vec![requested("movie:8000", "Dawn", day)]), one("al:120:1"));
        let film = vec![requested("movie:8000", "Dawn", day)];
        assert_eq!(merge(Vec::new(), anilist_entries(None, Some(&mapper), &special, &film), film)[0].kind, Kind::Movie);

        // It keeps the time and AniList's page.
        let seerr = vec![requested("tv:7000", "Dusk", day)];
        let e = merge(Vec::new(), anilist_entries(None, Some(&mapper), &show, &seerr), seerr).remove(0);
        assert_eq!((e.at, e.open.clone()), (Some(show[0].airing_at), Open::Anime(110)));
        assert_eq!((e.status_label(0), e.air_label(0)), ("Requested".to_owned(), "12:00".to_owned()));
    }

    #[test]
    fn a_requested_anime_that_runs_on_into_the_next_season_is_one_entry() {
        const XML: &str = r#"<anime-list><anime anidbid="10" tvdbid="1000" defaulttvdbseason="1" tmdbtv="7000" tmdbseason="1"><mapping-list><mapping anidbseason="1" tvdbseason="2" tmdbseason="2" start="13" end="24" offset="-12"/></mapping-list></anime></anime-list>"#;
        const JSON: &str = r#"[{"type":"TV","anidb_id":10,"anilist_id":110}]"#;
        let mapper = animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap();
        let day = d(2027, 1, 8);
        let mut next = requested("tv:7000", "Dusk", day);
        next.on_seerr[0].season = Some(2);
        assert_eq!(joined(Some(&mapper), &[scheduled(110, 13, day, "Dusk", "TV")], vec![next]).len(), 1);
    }

    #[test]
    fn a_joined_entry_keeps_the_last_episode_and_the_poster() {
        let day = d(2027, 1, 8);
        let on_tmdb = Some(Finale { show: 7000, season: 1, episode: 12 });
        let request = Entry { on_tmdb, image: Some("poster".into()), ..requested("tv:7000", "Dusk", day) };
        let seerr = vec![request];
        let anilist = anilist_entries(None, None, &[scheduled(110, 12, day, "Dusk", "TV")], &seerr);
        let out = merge(Vec::new(), anilist, seerr);
        assert_eq!((out.len(), out[0].on_tmdb, out[0].image.as_deref()), (1, on_tmdb, Some("poster")));
    }

    #[test]
    fn a_requested_anime_the_lists_lack_goes_by_its_name() {
        let day = d(2027, 1, 8);
        let len = |name: &str, r: Entry| joined(None, &[scheduled(110, 1, day, name, "TV")], vec![r]).len();
        assert_eq!(len("Dusk: Wasn't It", requested("tv:7000", "Dusk – Wasn’t it", day)), 1);
        assert_eq!(len("Dusk Season 2", requested("tv:7000", "Dusk", day)), 1);
        assert_eq!(len("Dusk", requested("tv:7000", "Dawn", day)), 2);
        assert_eq!(len("Dusk", requested("movie:7000", "Dusk", day)), 2);
    }

    #[test]
    fn a_request_joins_every_episode_of_its_day() {
        let day = d(2027, 1, 8);
        let next = d(2027, 1, 9);
        let schedule = [scheduled(110, 1, day, "Dusk", "TV"), scheduled(110, 2, day, "Dusk", "TV"), scheduled(110, 3, next, "Dusk", "TV")];
        let is = |n: u32, sources, status| (format!("al:110:{n}"), sources, status);
        assert_eq!(
            joined(None, &schedule, vec![requested("tv:7000", "Dusk", day)]),
            [is(1, ANILIST | SEERR, Status::Requested), is(2, ANILIST | SEERR, Status::Requested), is(3, ANILIST, Status::Airing)]
        );
    }

    #[test]
    fn a_film_that_is_here_plays_from_its_joined_entry() {
        let day = d(2027, 1, 8);
        let open = Open::Item { id: "m1".into(), kind: "movie" };
        let film = Entry { status: Status::Available, library_id: Some("m1".into()), play_id: Some("m1".into()), open: open.clone(), ..requested("movie:5", "Dawn", day) };
        let seerr = vec![film];
        let out = merge(Vec::new(), anilist_entries(None, None, &[scheduled(120, 1, day, "Dawn", "MOVIE")], &seerr), seerr);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].status, &out[0].open, out[0].card()), (Status::Available, &open, ("m1".into(), "movie")));
        // Also when the lists have it with a show that is here.
        let with_show = Entry { library_id: Some("s1".into()), kind: Kind::Movie, on_seerr: out[0].on_seerr.clone(), ..entry("al:120:1", day, ANILIST, Status::Airing, None) };
        let film = Entry { sources: SEERR, key: "se".into(), ..out[0].clone() };
        let out = merge(Vec::new(), vec![with_show], vec![film]);
        assert_eq!((out.len(), out[0].status, out[0].card()), (1, Status::Available, ("m1".into(), "movie")));
        // Or when only its request is known.
        let with_show = Entry { play_id: None, library_id: Some("s1".into()), status: Status::Airing, ..out[0].clone() };
        let out = merge(Vec::new(), vec![with_show], vec![requested("movie:5", "Dawn", day)]);
        assert_eq!((out.len(), out[0].status), (1, Status::Requested));
    }

    #[test]
    fn a_show_that_is_here_does_not_bring_its_next_episode() {
        let day = d(2027, 1, 8);
        let of = |status| Entry { status, ..requested("tv:7000", "Dusk", day) };
        let schedule = [scheduled(110, 5, day, "Dusk", "TV")];
        assert_eq!(joined(None, &schedule, vec![of(Status::Available)]), [("al:110:5".to_owned(), ANILIST | SEERR, Status::Airing)]);
    }

    #[test]
    fn an_anime_ruled_out_by_hand_stays_apart() {
        use crate::match_fixes::Choice;
        let day = d(2027, 1, 8);
        let request = [Entry { library_id: Some("s1".into()), ..requested("tv:7000", "Dusk", day) }];
        let places = |fixes: &Fixes| on_seerr(None, &scheduled(110, 1, day, "Dusk", "TV"), false, &request, fixes).len();
        assert_eq!(places(&Fixes::default()), 1);
        let mut fixes = Fixes::default();
        fixes.set_anilist("s1", 1, Some(Choice::Skip), Some(110));
        assert_eq!(places(&fixes), 0);
        // Only moved to another season of it.
        let pick = crate::match_fixes::Pick { id: 110, title: String::new(), note: String::new(), offset: 0, episodes: None };
        fixes.set_anilist("s1", 2, Some(Choice::Use(pick)), None);
        assert_eq!(places(&fixes), 1);
    }

    #[test]
    fn the_time_shows_beside_what_the_library_has() {
        let mut e = entry("a", d(2026, 12, 21), ANILIST | JELLYFIN, Status::Available, Some("s1"));
        // A date without a time says nothing more than "In library".
        assert_eq!((e.status_label(0).as_str(), e.air_label(0).as_str()), ("In library", ""));
        e.at = Some(1_000_000);
        assert_eq!(e.air_label(2_000_000), e.time());
        e.status = Status::Airing;
        assert_eq!(e.air_label(2_000_000), "Aired");
        assert_eq!(e.air_label(1_000_000 - 40 * 60), "In 40 min");
        assert_eq!(e.status_label(2_000_000), "Aired");
    }

    /// AniList has an entry for each season, and the library one show.
    #[test]
    fn a_season_the_library_lacks_opens_its_own_page() {
        use crate::match_fixes::{Choice, Pick};
        let xml = r#"<anime-list>
  <anime anidbid="11" tvdbid="1000" defaulttvdbseason="1" tmdbtv="5000" tmdbseason="1"/>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" tmdbtv="5000" tmdbseason="2"/>
</anime-list>"#;
        let json = r#"[{"type":"TV","anidb_id":11,"anilist_id":111},{"type":"TV","anidb_id":12,"anilist_id":112}]"#;
        let mapper = animemap::Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap();
        let show = |id: &str| Item { id: id.into(), kind: ItemKind::Series, provider_ids: [("Tvdb".to_owned(), "1000".to_owned())].into(), ..Default::default() };
        let season = |of: &str, n| Item { kind: ItemKind::Season, series_id: Some(of.into()), index_number: Some(n), ..Default::default() };
        let day = d(2027, 1, 2);
        // What the second season is, with these seasons and requests.
        let card = |shows: &[Item], seasons: &[Item], jellyfin: Vec<Entry>, seerr: Vec<Entry>, fixes: &Fixes| {
            let lib = LibraryIndex::new(shows.to_vec());
            let mut known = crate::lists::LibraryIndex::build(shows, |_| None);
            known.note_seasons(shows, seasons);
            let anilist = anilist_entries(Some(&lib), Some(&mapper), &[scheduled(112, 1, day, "Dusk 2", "TV")], &seerr);
            let mut all = merge(jellyfin, anilist, seerr);
            tell_seasons(&mut all, Some(&lib), &known, Some(&mapper), fixes);
            assert_eq!(all.len(), 1, "one episode is one entry");
            let (id, kind) = all[0].card();
            (id.into_owned(), kind, all[0].status)
        };
        let none = Fixes::default();
        let (own, here) = (("al:112".to_owned(), "request"), ("s1".to_owned(), "series"));
        let is = |(id, kind): &(String, &'static str), status| (id.clone(), *kind, status);
        let one = [show("s1")];
        assert_eq!(card(&one, &[season("s1", 1)], vec![], vec![], &none), is(&own, Status::Airing));
        assert_eq!(card(&one, &[season("s1", 1), season("s1", 2)], vec![], vec![], &none), is(&here, Status::Airing));
        assert_eq!(card(&one, &[], vec![], vec![], &none), is(&here, Status::Airing), "the seasons couldn't be read");
        // Jellyfin can know of the episode without a file of it.
        let upcoming = || vec![Entry { open: Open::Item { id: "s1".into(), kind: "series" }, ..entry("jf:1", day, JELLYFIN, Status::Airing, Some("s1")) }];
        assert_eq!(card(&one, &[season("s1", 1)], upcoming(), vec![], &none), is(&own, Status::Airing));
        let file = || vec![Entry { play_id: Some("e1".into()), ..entry("jf:1", day, JELLYFIN, Status::Available, Some("s1")) }];
        assert_eq!(card(&one, &[season("s1", 1)], file(), vec![], &none), ("e1".into(), "episode", Status::Available), "it came since");
        // The season was requested, and the show is there.
        let on_seerr = vec![OnSeerr { movie: false, tmdb: 5000, season: Some(2) }];
        let request = || vec![Entry { on_seerr: on_seerr.clone(), library_id: Some("s1".into()), open: Open::Item { id: "s1".into(), kind: "series" }, ..requested("tv:5000", "Dusk", day) }];
        assert_eq!(card(&one, &[season("s1", 1)], vec![], request(), &none), is(&own, Status::Requested));
        // It is in another library, as a copy of the show.
        let two = [show("s1"), show("s2")];
        assert_eq!(card(&two, &[season("s1", 1), season("s2", 2)], vec![], vec![], &none), ("s2".into(), "series", Status::Airing));
        let mut not_that = Fixes::default();
        not_that.set_anilist("s2", 2, Some(Choice::Skip), Some(112));
        assert_eq!(card(&two, &[season("s1", 1), season("s2", 2)], vec![], vec![], &not_that), is(&own, Status::Airing), "ruled out by hand");
        // Two episodes on the day it starts, and a special that nobody asked for.
        let lib = LibraryIndex::new(one.to_vec());
        let mut known = crate::lists::LibraryIndex::build(&one, |_| None);
        known.note_seasons(&one, &[season("s1", 1)]);
        let schedule = [scheduled(111, 171, day, "Dusk", "TV"), scheduled(112, 1, day, "Dusk 2", "TV"), scheduled(112, 2, day, "Dusk 2", "TV")];
        let mut all = merge(vec![], anilist_entries(Some(&lib), Some(&mapper), &schedule, &request()), request());
        tell_seasons(&mut all, Some(&lib), &known, Some(&mapper), &none);
        assert_eq!(all.iter().map(|e| (e.card().1, e.status)).collect::<Vec<_>>(), [("series", Status::Airing), ("request", Status::Requested), ("request", Status::Requested)]);
        // Said to be this show by hand.
        let mut by_hand = Fixes::default();
        by_hand.set_anilist("s1", 1, Some(Choice::Use(Pick { id: 112, title: String::new(), note: String::new(), offset: 0, episodes: None })), None);
        assert_eq!(card(&one, &[season("s1", 1)], vec![], vec![], &by_hand), is(&here, Status::Airing));
    }

    /// AniList only brings the anime you follow. Of another one, Jellyfin and
    /// Seerr can still have the next episode.
    #[tokio::test]
    async fn a_season_the_library_lacks_opens_its_own_page_without_anilist() {
        use serde_json::json;
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let xml = r#"<anime-list>
  <anime anidbid="11" tvdbid="1000" defaulttvdbseason="1" tmdbtv="990031" tmdbseason="1"/>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" tmdbtv="990031" tmdbseason="2"/>
</anime-list>"#;
        let json = r#"[{"type":"TV","anidb_id":11,"anilist_id":111},{"type":"TV","anidb_id":12,"anilist_id":112}]"#;
        let mapper = animemap::Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap();
        let server = MockServer::start().await;
        let answer = |p: &str, body| Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body));
        let next = json!({ "seasonNumber": 2, "episodeNumber": 14, "airDate": "2027-01-02", "name": "" });
        answer("/api/v1/tv/990031", json!({ "id": 990_031, "name": "Dusk", "seasons": [], "nextEpisodeToAir": next })).mount(&server).await;
        let seerr = seerr::Client::new(&server.uri(), "key").unwrap();
        let device = jellyfin::DeviceInfo { client: "Kuragari".into(), device: "test".into(), device_id: "test".into(), version: "0".into() };
        let jf = jellyfin::Client::new(&server.uri(), device).unwrap();
        let ids = [("Tvdb", "1000"), ("Tmdb", "990031")].map(|(k, v)| (k.to_owned(), v.to_owned()));
        let show = [Item { id: "s1".into(), kind: ItemKind::Series, provider_ids: ids.into(), ..Default::default() }];
        let lib = LibraryIndex::new(show.to_vec());
        let upcoming = Item {
            id: "v1".into(),
            kind: ItemKind::Episode,
            series_id: Some("s1".into()),
            series_name: Some("Dusk".into()),
            parent_index_number: Some(2),
            index_number: Some(14),
            premiere_date: Some("2027-01-02T00:00:00Z".into()),
            location_type: Some("Virtual".into()),
            ..Default::default()
        };
        let (own, here) = (("al:112", "request"), ("s1", "series"));
        // The seasons that are there and were asked for, and how far Seerr says the show has come.
        let cases = [
            (&[1][..], &[1][..], 4, own, [Status::Airing; 3]),
            (&[1], &[1, 2], 4, own, [Status::Airing, Status::Requested, Status::Requested]),
            (&[1], &[1, 2], 5, own, [Status::Airing; 3]),
            (&[1, 2], &[1], 4, here, [Status::Airing; 3]),
        ];
        for (there, asked, media, opens, status) in cases {
            let seasons: Vec<_> = there.iter().map(|n| Item { kind: ItemKind::Season, series_id: Some("s1".into()), index_number: Some(*n), ..Default::default() }).collect();
            let mut known = crate::lists::LibraryIndex::build(&show, |_| None);
            known.note_seasons(&show, &seasons);
            // By its episodes the library lacks this part, also of a season it has.
            known.held.insert("s1".into(), animemap::Held { there: [111].into(), missing: [112].into(), ..Default::default() });
            let asked: Vec<_> = asked.iter().map(|n| json!({ "seasonNumber": n, "status": 2 })).collect();
            let request = json!({ "results": [{ "id": 1, "type": "tv", "status": 2, "is4k": false, "seasons": asked,
                "media": { "tmdbId": 990_031, "mediaType": "tv", "status": media } }] });
            let guard = answer("/api/v1/request", request).mount_as_scoped(&server).await;
            let from_seerr = seerr_entries(&seerr, Some(&lib), Some(&mapper)).await.unwrap();
            drop(guard);
            let from_jellyfin = jellyfin_entries(&jf, Some(&lib), Some(&mapper), vec![upcoming.clone()]);
            let brought = [(from_jellyfin.clone(), vec![]), (vec![], from_seerr.clone()), (from_jellyfin, from_seerr)];
            for ((jellyfin, seerr), status) in brought.into_iter().zip(status) {
                let mut all = merge(jellyfin, vec![], seerr);
                tell_seasons(&mut all, Some(&lib), &known, Some(&mapper), &Fixes::default());
                assert_eq!(all.len(), 1, "one episode is one entry");
                let (id, kind) = all[0].card();
                assert_eq!((&*id, kind, all[0].status, &*all[0].detail), (opens.0, opens.1, status, "S2 · E14"), "{there:?} there, {asked:?} asked for");
            }
        }
    }

    #[test]
    fn a_card_stands_for_what_can_play() {
        let mut e = entry("a", d(2026, 12, 21), JELLYFIN, Status::Airing, None);
        assert_eq!(e.card(), ("".into(), "request"));
        e.open = Open::Title("tv:5".into());
        assert_eq!(e.card(), ("tv:5".into(), "request"));
        e.open = Open::Anime(9);
        assert_eq!(e.card(), ("al:9".into(), "request"));
        e.library_id = Some("s1".into());
        assert_eq!(e.card(), ("s1".into(), "series"));
        e.play_id = Some("e1".into());
        assert_eq!(e.card(), ("e1".into(), "episode"));
        // An AniList film that is a show's special here.
        e.kind = Kind::Movie;
        e.open = Open::Item { id: "s1".into(), kind: "series" };
        assert_eq!(e.card(), ("e1".into(), "episode"));
        e.open = Open::Item { id: "e1".into(), kind: "movie" };
        assert_eq!(e.card(), ("e1".into(), "movie"));
    }

    #[test]
    fn marks_read_again_reach_what_can_play() {
        let day = d(2026, 12, 21);
        let mut al = entry("al:9:3", day, ANILIST | JELLYFIN, Status::Available, Some("s1"));
        al.play_id = Some("1".into());
        let mut have = vec![al, entry("se:m:6", day, SEERR, Status::Requested, None)];
        let watched = Marks { played: true, ..Marks::default() };
        adopt_marks(&mut have, &HashMap::from([("1".to_owned(), watched)]));
        assert_eq!(have.iter().map(|e| e.marks.played).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn filters_by_source_type_and_status() {
        let day = d(2026, 12, 21);
        let a = entry("a", day, ANILIST | JELLYFIN, Status::Available, None);
        let s = entry("s", day, SEERR, Status::Requested, None);
        let passes = |picks: Picks<&str>| (picks.pass(&a), picks.pass(&s));
        assert_eq!(passes(Picks::default()), (true, true));
        assert_eq!(passes(Picks { sources: vec!["jellyfin"], ..Default::default() }), (true, false));
        assert_eq!(passes(Picks { statuses: vec!["requested"], ..Default::default() }), (false, true));
        // Movies hides the show too.
        assert_eq!(passes(Picks { kinds: vec!["movie"], statuses: vec!["requested"], ..Default::default() }), (false, false));
    }

    #[test]
    fn a_day_goes_by_time_and_then_by_title() {
        let day = d(2026, 12, 21);
        let at = |key: &str, at| Entry { at, ..entry(key, day, ANILIST, Status::Airing, None) };
        let list = [at("b", None), at("A", None), at("z", Some(5)), at("c", Some(9))];
        let sorted = |by_title| {
            let mut l: Vec<_> = list.iter().collect();
            l.sort_by(|a, b| order(a, b, by_title));
            l.iter().map(|e| e.key.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(sorted(false), ["z", "c", "A", "b"]);
        assert_eq!(sorted(true), ["A", "b", "c", "z"]);
    }

    #[test]
    fn the_end_says_how_far_each_source_goes() {
        let today = d(2026, 12, 23);
        let old = d(2001, 4, 7);
        let words = |spans: &[(&str, Date, Date)], failed: &[&str]| end_words(true, spans, failed, today);
        let all = [("AniList", old, d(2027, 3, 21)), ("Jellyfin", old, d(2027, 2, 5)), ("Seerr", old, d(2027, 4, 9))];
        assert_eq!(
            words(&all, &[]),
            (
                "That's everything with a date so far".into(),
                "Dates go up to 21 Mar 2027 on AniList, 5 Feb 2027 on Jellyfin and 9 Apr 2027 on Seerr. New ones show up here once they're known.".into()
            )
        );
        assert_eq!(words(&all[..1], &[]).1, "Dates go up to 21 Mar 2027 on AniList. New ones show up here once they're known.");
        // A library whose last episode aired long ago has nothing ahead.
        assert_eq!(words(&[("Jellyfin", old, old)], &[]), ("Nothing later has a date yet".into(), "New ones show up here once they're known.".into()));
        assert_eq!(words(&all, &["Seerr"]).1, "There may be more: Seerr couldn't be reached.");
    }

    #[test]
    fn weeks_take_only_their_own_days() {
        let days = day_id(d(2026, 12, 21))..day_id(d(2026, 12, 28));
        // An episode AniList dates on Sunday and Jellyfin on Monday, asked
        // for with a day either side: it belongs to the first week only.
        let load = |days: &Range<i32>| {
            let wide = days.start - 1..days.end + 1;
            let jf = vec![entry("jf:1", d(2026, 12, 28), JELLYFIN, Status::Available, Some("s1"))];
            let al = vec![entry("al:9:3", d(2026, 12, 27), ANILIST, Status::Airing, Some("s1"))];
            within(merge(within(jf, &wide), within(al, &wide), Vec::new()), days)
        };
        let keys = |es: Vec<Entry>| es.into_iter().map(|e| e.key).collect::<Vec<_>>();
        assert_eq!(keys(load(&days)), ["al:9:3"]);
        assert!(load(&(days.end..days.end + 7)).is_empty());
    }

    #[test]
    fn a_library_can_go_on_past_its_last_file() {
        let (a, b, c) = (d(2001, 4, 7), d(2026, 12, 20), d(2027, 2, 5));
        assert_eq!(widen(Some((a, b)), Some(c)), Some((a, c)));
        assert_eq!(widen(Some((a, b)), None), Some((a, b)));
        assert_eq!(widen(None, Some(c)), Some((c, c)));
        assert_eq!(widen(None, None), None);
    }

    #[test]
    fn unreachable_advice_fits_the_source() {
        assert_eq!(unreachable_message(&["AniList"], "computer"), "AniList couldn't be reached. Check that this computer is online.");
        assert_eq!(
            unreachable_message(&["AniList", "Seerr"], "iPhone"),
            "AniList and Seerr couldn't be reached. Check that Seerr is running and this iPhone is online."
        );
    }

    #[test]
    fn pill_wording() {
        let mut e = entry("a", d(2026, 12, 21), ANILIST, Status::Airing, None);
        let now = 1_000_000;
        e.at = Some(now + 40 * 60 + 5);
        assert_eq!(e.status_label(now), "In 40 min");
        assert!(e.soon(now));
        e.at = Some(now - 1);
        assert_eq!(e.status_label(now), "Aired");
        assert!(!e.soon(now));
        e.at = None;
        assert_eq!(e.status_label(now), "Time TBA");
        e.sources = JELLYFIN;
        assert_eq!(e.status_label(now), "New episode");
        e.sources = SEERR;
        assert_eq!(e.status_label(now), "Releases");
        e.status = Status::Requested;
        assert_eq!(e.status_label(now), "Requested");
    }
}
