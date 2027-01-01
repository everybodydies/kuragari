//! The Calendar: what airs or arrives, by week. What there is comes from
//! [`kuragari_core::calendar`]; this keeps the weeks that are loaded.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use kuragari_core::again::{self, noting, said};
use kuragari_core::calendar::{self as core, Basis, Entry, Open, Picks, day_id, monday};
use kuragari_core::errors::log_failure;
use kuragari_core::lists::EntryId;
use kuragari_core::{anime_match, tracking};
use serde::{Deserialize, Serialize};

use crate::{Again, Card, Error, Inner, Kuragari, Party, Result};

const FILTERS_KEY: &str = "calendar.filters";
/// Opening the Calendar again within this only reads what was watched.
const FRESH_FOR: Duration = Duration::from_secs(15 * 60);
/// Weeks asked for at a time.
const CHUNK: i32 = 4;
/// The most days a reload asks for at once.
const RELOAD_DAYS: usize = 7 * 8;
/// How often further weeks are asked for while those before had nothing.
const EMPTY_CHUNKS: usize = 6;

/// Counts the changes of the AniList lists.
static LISTS: AtomicU64 = AtomicU64::new(0);

/// The anime on the AniList lists may be others now.
pub(crate) fn lists_moved() {
    core::forget();
    LISTS.fetch_add(1, Ordering::SeqCst);
}

/// Something that airs or arrives.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalendarEntry {
    /// Unlike any other's.
    pub key: String,
    /// Its kind is "movie", "episode" or "series" for what the library has.
    /// "request" is one of Seerr's titles, by Seerr's id, and "anime" one the
    /// library lacks, by its entry on AniList ([`crate::Kuragari::found_page`]).
    pub card: Card,
    /// "18:30", or "".
    pub time: String,
    /// "airing", "available" or "requested".
    pub status: String,
    /// "In library", "Requested", "In 40 min", "Aired" …
    pub status_label: String,
    /// It airs within the hour.
    pub soon: bool,
    /// "AniList · Jellyfin"
    pub source: String,
    /// For "anime", whose list it is on, "AniList" or "MyAnimeList", and its
    /// page there.
    #[uniffi(default = "")]
    pub service: String,
    #[uniffi(default = "")]
    pub url: String,
    /// A film, which can be requested only once.
    #[uniffi(default = false)]
    pub is_film: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalendarDay {
    /// Counts up by one from day to day.
    pub id: i32,
    /// "23"
    pub number: String,
    /// "Wed"
    pub weekday: String,
    /// "Wednesday 23 December"
    pub label: String,
    /// "December 2026", which a week can have two of.
    pub month: String,
    pub today: bool,
    pub past: bool,
    pub entries: Vec<CalendarEntry>,
}

/// Monday to Sunday.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalendarWeek {
    /// Its Monday's.
    pub id: i32,
    /// "21 to 27 Dec 2026"
    pub title: String,
    pub days: Vec<CalendarDay>,
}

/// The weeks that are loaded, with nothing left out between them.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalendarPage {
    pub weeks: Vec<CalendarWeek>,
    pub today: i32,
    pub has_earlier: bool,
    pub has_later: bool,
    /// What stands where the dates end.
    pub end_title: String,
    pub end_text: String,
    /// Which source didn't answer, as a sentence, or "".
    pub failed: String,
    /// Those that didn't.
    #[uniffi(default = [])]
    pub silent: Vec<Party>,
    /// All of `silent` can't be reached. Otherwise one answered, but with an
    /// error.
    #[uniffi(default = false)]
    pub away: bool,
    /// Something is missing that a load may get later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
    /// The services to connect for more: "AniList", "Seerr".
    pub missing: Vec<String>,
    pub filters: CalendarFilters,
    /// The filters leave out some of what is loaded.
    pub hiding: bool,
}

/// Nothing picked in a list lets all of it through.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct CalendarFilters {
    /// "anilist", "jellyfin", "seerr".
    pub sources: Vec<String>,
    /// "anime", "show", "movie".
    pub kinds: Vec<String>,
    /// "airing", "available", "requested".
    pub statuses: Vec<String>,
    /// Each day by title instead of by time.
    pub by_title: bool,
}

/// What the entries depend on besides the time.
#[derive(Debug, Clone, PartialEq)]
struct Sources {
    /// Server and user.
    jellyfin: String,
    anilist: bool,
    /// It says which episodes are the last.
    simkl: bool,
    lists: u64,
    seerr: String,
    /// Requests that were sent or changed.
    requests: (u32, u32),
}

struct Loaded {
    basis: Arc<Basis>,
    at: Instant,
    sources: Sources,
    days: Range<i32>,
    /// The first and last day anything is known about.
    known: (i32, i32),
    entries: Vec<Entry>,
    failed: Vec<&'static str>,
    /// Those of them that answered, but with an error.
    erred: Vec<&'static str>,
    /// Those that weeks which came in later lack.
    holes: Vec<&'static str>,
    /// What was missed can pass.
    missed: Option<again::Again>,
    /// The hearts pressed since `basis` was read, for the weeks to come.
    hearts: HashMap<String, bool>,
}

pub(crate) struct Desk {
    filters: CalendarFilters,
    loaded: Option<Loaded>,
    /// Goes up with every load from the start, which drops those before it.
    generation: u64,
}

impl Desk {
    pub(crate) fn new(store: &store::Store) -> Self {
        let filters = store.get(FILTERS_KEY).unwrap_or_else(|e| {
            log::warn!("reading the calendar filters: {e}");
            None
        });
        Desk { filters: filters.unwrap_or_default(), loaded: None, generation: 0 }
    }
}

fn today() -> i32 {
    day_id(kuragari_core::dates::today())
}

/// Nothing on its way here could win over what the server says.
fn hearts(_: &str, server: bool, _: Instant) -> bool {
    server
}

impl CalendarFilters {
    fn picks(&self) -> Picks<&String> {
        Picks { sources: self.sources.iter().collect(), kinds: self.kinds.iter().collect(), statuses: self.statuses.iter().collect() }
    }
}

fn entry(e: &Entry, now: i64) -> CalendarEntry {
    let (id, kind) = e.card();
    let kind = if kind == "request" && matches!(e.open, Open::Anime(_)) { "anime" } else { kind };
    let listed = match e.open {
        Open::Anime(id) if kind == "anime" => Some(EntryId::AniList(id)),
        _ => None,
    };
    CalendarEntry {
        service: listed.map(|l| l.named_on().name().into()).unwrap_or_default(),
        url: listed.map(EntryId::url).unwrap_or_default(),
        key: e.key.clone(),
        card: Card {
            id: id.into_owned(),
            kind: kind.into(),
            title: e.title.clone(),
            subtitle: e.detail.clone(),
            safe_title: e.title.clone(),
            safe_subtitle: e.shown_safely().into(),
            image_url: e.image.clone(),
            still: false,
            backdrop_url: None,
            progress: e.marks.progress,
            started: e.marks.started,
            played: e.marks.played,
            unplayed: 0,
            favourite: e.marks.favourite,
            finale: e.ends_season(),
            series: String::new(),
            missing: false,
        },
        time: e.time(),
        status: e.status.key().into(),
        status_label: e.status_label(now),
        soon: e.soon(now),
        source: e.source_label(),
        is_film: e.kind == core::Kind::Movie,
    }
}

/// Days `days` as the filters leave them, in weeks.
fn weeks(entries: &[Entry], days: &Range<i32>, filters: &CalendarFilters, now: i64, today: i32) -> (Vec<CalendarWeek>, usize) {
    let picks = filters.picks();
    let mut by_day: Vec<Vec<&Entry>> = vec![Vec::new(); days.len()];
    let mut shown = 0;
    for e in entries.iter().filter(|e| picks.pass(e)) {
        let at = usize::try_from(day_id(e.date) - days.start).ok();
        if let Some(day) = at.and_then(|i| by_day.get_mut(i)) {
            day.push(e);
            shown += 1;
        }
    }
    for day in &mut by_day {
        day.sort_by(|a, b| core::order(a, b, filters.by_title));
    }
    let day = |i: usize, entries: &Vec<&Entry>| {
        let id = days.start + i as i32;
        let date = core::date(id);
        CalendarDay {
            id,
            number: date.strftime("%-d").to_string(),
            weekday: date.strftime("%a").to_string(),
            label: date.strftime("%A %-d %B").to_string(),
            month: date.strftime("%B %Y").to_string(),
            today: id == today,
            past: id < today,
            entries: entries.iter().map(|e| entry(e, now)).collect(),
        }
    };
    let all: Vec<CalendarDay> = by_day.iter().enumerate().map(|(i, e)| day(i, e)).collect();
    let weeks = all
        .chunks(7)
        .map(|days| {
            let id = days[0].id;
            CalendarWeek { id, title: core::week_title(id), days: days.to_vec() }
        })
        .collect();
    (weeks, shown)
}

impl Loaded {
    /// The next weeks before or after those that are loaded, as far as
    /// anything is known.
    fn next(&self, before: bool) -> Option<Range<i32>> {
        let days = if before {
            (self.days.start - 7 * CHUNK).max(monday(self.known.0))..self.days.start
        } else {
            self.days.end..(self.days.end + 7 * CHUNK).min(monday(self.known.1) + 7)
        };
        (!days.is_empty()).then_some(days)
    }

    /// Whether a load of `days` around `day` found only what is there already,
    /// and missed the same. `silent`: who said nothing about those days. One that
    /// did can fill the later weeks too.
    fn stays(&self, sources: &Sources, day: i32, days: &Range<i32>, entries: &[Entry], failed: &[&str], silent: &[&str]) -> bool {
        if !self.holes.iter().all(|h| silent.contains(h)) {
            return false;
        }
        if self.sources != *sources || !self.days.contains(&day) || self.failed.len() != failed.len() || !failed.iter().all(|f| self.failed.contains(f)) {
            return false;
        }
        let both = self.days.start.max(days.start)..self.days.end.min(days.end);
        let (old, new) = (core::within(self.entries.clone(), &both), core::within(entries.to_vec(), &both));
        old.len() == new.len() && new.iter().all(|e| old.contains(e))
    }

    fn page(&self, filters: &CalendarFilters, sources: &Sources) -> CalendarPage {
        let today = today();
        let (weeks, shown) = weeks(&self.entries, &self.days, filters, store::unix_now(), today);
        let (end_title, end_text) = core::end_words(true, &self.basis.spans, &self.basis.failed, core::date(today));
        let mut missing = Vec::new();
        if !sources.anilist {
            missing.push("AniList".into());
        }
        if sources.seerr.is_empty() {
            missing.push("Seerr".into());
        }
        CalendarPage {
            weeks,
            today,
            has_earlier: self.next(true).is_some(),
            has_later: self.next(false).is_some(),
            end_title,
            end_text,
            failed: said(&core::failed_note(&self.failed), self.missed),
            silent: self.failed.iter().filter_map(|name| Party::named(name)).collect(),
            away: !self.failed.is_empty() && self.erred.is_empty(),
            again: self.missed.map(Into::into),
            missing,
            filters: filters.clone(),
            hiding: shown < self.entries.len(),
        }
    }
}

#[uniffi::export]
impl Kuragari {
    /// Loads the week of `day` (today without one) and those around it. What
    /// is loaded stays if it is still good and has that day, and `again`
    /// isn't asked for; then only what was watched is read. [`Self::calendar`]
    /// has the outcome.
    pub async fn open_calendar(&self, day: Option<i32>, again: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.open_calendar(day, again).await }).await
    }

    /// Loads further weeks, up to the next that has something.
    pub async fn more_calendar(&self, before: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.more_calendar(before).await }).await
    }

    /// What is loaded, as it stands at this moment. `None` while nothing is.
    pub fn calendar(&self) -> Option<CalendarPage> {
        self.inner.calendar_page()
    }

    pub fn set_calendar_filters(&self, filters: CalendarFilters) {
        log_failure("saving the calendar filters", self.inner.store.set(FILTERS_KEY, &filters));
        self.inner.calendar().filters = filters;
    }
}

fn unreachable(failed: &[&str], missed: Option<again::Again>) -> Error {
    let message = said(&core::unreachable_message(failed, "iPhone"), missed);
    Error::Failed { message, offline: true, again: missed.map(Into::into) }
}

impl Inner {
    fn calendar(&self) -> MutexGuard<'_, Desk> {
        self.calendar.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn calendar_sources(&self) -> Result<Sources> {
        let jellyfin = anime_match::cache_key(&self.client()?);
        let seerr = self.seerr_client().map(|c| c.base_url().to_string()).unwrap_or_default();
        let requests = self.seerr_changes();
        Ok(Sources {
            jellyfin,
            anilist: tracking::anilist_client().is_some(),
            simkl: tracking::simkl_client().is_some(),
            lists: LISTS.load(Ordering::SeqCst),
            seerr,
            requests,
        })
    }

    fn calendar_page(&self) -> Option<CalendarPage> {
        let sources = self.calendar_sources().ok()?;
        let desk = self.calendar();
        let loaded = desk.loaded.as_ref().filter(|l| l.sources.jellyfin == sources.jellyfin)?;
        Some(loaded.page(&desk.filters, &sources))
    }

    async fn open_calendar(self: Arc<Self>, day: Option<i32>, again: bool) -> Result<()> {
        let sources = self.calendar_sources()?;
        let day = day.unwrap_or_else(today);
        let kept = {
            let mut desk = self.calendar();
            let of_another = desk.loaded.as_ref().is_some_and(|l| l.sources.jellyfin != sources.jellyfin);
            if of_another {
                desk.loaded = None;
            }
            desk.loaded.as_ref().is_some_and(|l| {
                !again && l.failed.is_empty() && l.missed.is_none() && l.sources == sources && l.at.elapsed() < FRESH_FOR && l.days.contains(&day)
            })
        };
        if kept {
            self.read_watched().await?;
        } else {
            self.load_calendar(day, again, sources).await?;
        }
        Ok(())
    }

    /// Loads the weeks around `day`, in place of what is loaded. If that has
    /// the day, the same weeks again, so a list that shows them stays put.
    async fn load_calendar(self: &Arc<Self>, day: i32, again: bool, sources: Sources) -> Result<()> {
        let (generation, shown) = {
            let mut desk = self.calendar();
            desk.generation += 1;
            let shown = desk.loaded.as_ref().map(|l| l.days.clone());
            (desk.generation, shown.filter(|d| d.contains(&day) && d.len() <= RELOAD_DAYS))
        };
        let client = self.client()?;
        if again {
            core::forget_all();
        }
        let (jellyfin, anilist, seerr) = (Some(client), tracking::anilist_client(), self.seerr_client().ok());
        // A week before it, so there is something above.
        let from = monday(day) - 7;
        let days = shown.unwrap_or(from..from + 7 * (CHUNK + 1));
        let ((basis, found), missed) = noting(async {
            let (basis, raw) = tokio::join!(core::basis(self, &jellyfin, &anilist, &seerr), core::ask(&jellyfin, &anilist, &days));
            let found = core::found(&basis, raw, jellyfin.as_ref(), &days, hearts).await;
            (basis, found)
        })
        .await;
        let mut failed = basis.failed.clone();
        let silent = found.failed;
        failed.extend(&silent);
        let erred = [&basis.erred[..], &found.erred].concat();
        failed.sort_unstable();
        failed.dedup();
        self.still_signed_in(&failed).await?;
        let any = found.any || seerr.is_some() && !basis.failed.contains(&"Seerr");
        if !any {
            return Err(unreachable(&failed, missed));
        }
        {
            let mut desk = self.calendar();
            // A newer load has the say.
            if desk.generation != generation {
                return Ok(());
            }
            let known = core::known(&basis, today());
            // The week asked for stays, even if nothing has a date there.
            let known = (known.0.min(day), known.1.max(day));
            // Asked for by itself, and nothing new: the list may be longer than
            // what was asked for, and would lose the rest.
            let stays = |l: &&mut Loaded| !again && missed.is_some() && l.stays(&sources, day, &days, &found.entries, &failed, &silent);
            let Some(l) = desk.loaded.as_mut().filter(stays) else {
                let days = days.start.max(monday(known.0))..days.end.min(monday(known.1) + 7);
                let entries = core::within(found.entries, &days);
                // Only what was kept from before answered, and has nothing there:
                // the weeks that are loaded say more than an empty page.
                if entries.is_empty() && !failed.is_empty() && desk.loaded.as_ref().is_some_and(|l| !l.days.contains(&day)) {
                    return Err(unreachable(&failed, missed));
                }
                desk.loaded = Some(Loaded { basis, at: Instant::now(), sources, days, known, entries, failed, erred, holes: Vec::new(), missed, hearts: HashMap::new() });
                return Ok(());
            };
            (l.basis, l.at, l.known, l.erred, l.missed) = (basis, Instant::now(), known, erred, missed);
        }
        // Of the weeks that weren't asked for too.
        if failed.contains(&"Jellyfin") { Ok(()) } else { self.read_watched().await }
    }

    async fn more_calendar(self: Arc<Self>, before: bool) -> Result<()> {
        for _ in 0..EMPTY_CHUNKS {
            let asked = {
                let desk = self.calendar();
                desk.loaded.as_ref().and_then(|l| Some((l.next(before)?, l.basis.clone(), desk.generation)))
            };
            let Some((days, basis, generation)) = asked else { break };
            let (jellyfin, anilist) = (self.client().ok(), tracking::anilist_client());
            let (found, missed) = noting(async {
                let raw = core::ask(&jellyfin, &anilist, &days).await;
                core::found(&basis, raw, jellyfin.as_ref(), &days, hearts).await
            })
            .await;
            self.still_signed_in(&found.failed).await?;
            if !found.any && !found.failed.is_empty() {
                // Earlier weeks load when they are asked for.
                return Err(unreachable(&found.failed, missed.filter(|_| !before)));
            }
            let mut desk = self.calendar();
            let Desk { filters, loaded, generation: now } = &mut *desk;
            let Some(loaded) = loaded.as_mut().filter(|l| *now == generation && l.next(before).as_ref() == Some(&days)) else {
                break;
            };
            if let Some(new) = missed {
                loaded.missed = Some(loaded.missed.map_or(new, |old| old.and(new)));
            }
            loaded.erred.extend(found.erred);
            loaded.holes.extend(&found.failed);
            for f in found.failed {
                if !loaded.failed.contains(&f) {
                    loaded.failed.push(f);
                }
            }
            let mut new = core::within(found.entries, &days);
            for e in &mut new {
                if let Some(on) = loaded.hearts.get(e.card().0.as_ref()) {
                    e.marks.favourite = *on;
                }
            }
            let picks = filters.picks();
            let shows = new.iter().any(|e| picks.pass(e));
            loaded.entries.extend(new);
            if before {
                loaded.days.start = days.start;
            } else {
                loaded.days.end = days.end;
            }
            if shows {
                break;
            }
        }
        Ok(())
    }

    /// Jellyfin among those who `failed` may mean that the session has
    /// expired, which signs out.
    async fn still_signed_in(self: &Arc<Self>, failed: &[&str]) -> Result<()> {
        if !failed.contains(&"Jellyfin") {
            return Ok(());
        }
        let client = self.client()?;
        match client.user_views().await {
            Err(e @ jellyfin::Error::Unauthorized) => Err(self.failed(&client, &e).await),
            _ => Ok(()),
        }
    }

    /// The heart of a title was pressed.
    pub(crate) fn calendar_favourite(&self, id: &str, on: bool) {
        let mut desk = self.calendar();
        let Some(loaded) = &mut desk.loaded else { return };
        loaded.hearts.insert(id.to_owned(), on);
        for e in loaded.entries.iter_mut().filter(|e| e.card().0 == id) {
            e.marks.favourite = on;
        }
    }

    /// Reads again what was watched of the episodes and films that are
    /// loaded.
    async fn read_watched(self: &Arc<Self>) -> Result<()> {
        let mut ids: Vec<String> = {
            let desk = self.calendar();
            desk.loaded.iter().flat_map(|l| &l.entries).filter_map(|e| e.play_id.clone()).collect()
        };
        ids.sort_unstable();
        ids.dedup();
        let client = self.client()?;
        match core::read_marks(&client, ids, hearts).await {
            Ok(marks) => {
                if let Some(l) = &mut self.calendar().loaded {
                    core::adopt_marks(&mut l.entries, &marks);
                }
                Ok(())
            }
            Err(e) => {
                log::info!("calendar: what is watched: {e}");
                self.still_signed_in(&["Jellyfin"]).await
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/calendar.rs"]
mod tests;
