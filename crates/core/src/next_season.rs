//! Asking Seerr for a show's next season while the current one is watched, so
//! that it is there by the end.
//!
//! [`find`] says whether there is one to ask for after an episode, and
//! [`Asking`] when to ask: over the end of the episode, then once more on the
//! page the player closes onto. An app says when an episode gets there
//! ([`look`], [`finished`]), shows the question and sends the request as it
//! does any other ([`Host`]).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jellyfin::{ImageType, Item, ItemKind};
use jiff::civil::Date;
use seerr::{EpisodeInfo, MediaStatus, RequestStatus, TvDetails, User};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::again::Passes;
use crate::dates;
use crate::errors::log_failure;
use crate::lists::season_on;
use crate::seerr_link;

/// The seasons that were requested or that someone said no to, with the
/// account: "u1 tv:1429/4".
const DONE: &str = "next-season.done";
/// The seasons whose question was left once without an answer, in the same words.
const PASSED: &str = "next-season.passed";
/// Episodes that were finished, until it is settled what becomes of the next
/// season: found, answered and sent.
pub(crate) const WAITING: &str = "next-season.waiting";
/// So many of them are kept, the newest.
const MOST_WAITING: usize = 20;
/// Services don't agree on the day to the day.
const DAYS_OFF: i64 = 3;
/// How many episodes before the last, until someone picks another number.
pub const BEFORE: u32 = 2;

/// What Settings says to do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum How {
    Off,
    #[default]
    Ask,
    Automatic,
}

impl From<u8> for How {
    fn from(n: u8) -> Self {
        match n {
            0 => How::Off,
            2 => How::Automatic,
            _ => How::Ask,
        }
    }
}

impl From<How> for u8 {
    fn from(how: How) -> u8 {
        match how {
            How::Off => 0,
            How::Ask => 1,
            How::Automatic => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub how: How,
    /// So many episodes before the last of a season.
    pub before: u32,
}

/// A season to request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    /// The account it was found for.
    account: String,
    /// The show in the library.
    pub series_id: String,
    pub show: String,
    /// The tag of its poster there.
    pub poster: Option<String>,
    /// The show and its season on Seerr.
    pub tmdb_id: i32,
    pub season: u32,
    /// How many episodes are left in the season before it.
    pub left: u32,
    /// Ask first, or request it without a word.
    pub asks: bool,
}

impl Next {
    fn key(&self) -> String {
        key(&self.account, self.tmdb_id, self.season)
    }

    /// What to call it in a request: "Meridian Season 3"
    pub fn title(&self) -> String {
        format!("{} Season {}", self.show, self.season)
    }

    /// "2 episodes left in season 2"
    pub fn what(&self) -> String {
        let now = self.season - 1;
        match self.left {
            0 => format!("You finished season {now}"),
            1 => format!("1 episode left in season {now}"),
            n => format!("{n} episodes left in season {now}"),
        }
    }
}

fn key(account: &str, tmdb_id: i32, season: u32) -> String {
    format!("{account} tv:{tmdb_id}/{season}")
}

// ----- Whether there is one ------------------------------------------------

/// Why it isn't known whether there is one.
#[derive(Debug)]
pub enum Failed {
    /// Nobody answers: no other episode gets further.
    Away,
    /// It can be tried again.
    ForNow,
    ForGood,
}

impl Failed {
    fn of(e: &(impl Passes + std::fmt::Display), away: bool) -> Failed {
        log::info!("the next season to request: {e}");
        match e.again() {
            _ if away => Failed::Away,
            Some(_) => Failed::ForNow,
            None => Failed::ForGood,
        }
    }

    fn of_server(e: &jellyfin::Error) -> Failed {
        Failed::of(e, e.is_away())
    }

    fn of_seerr(e: &seerr::Error) -> Failed {
        Failed::of(e, e.is_away())
    }
}

/// The season to request after `episode`, if it is near enough to the end of
/// its own. `again`: it was watched before.
pub async fn find(
    store: &Store,
    jf: &jellyfin::Client,
    (seerr, user): (&seerr::Client, Option<&User>),
    rule: Rule,
    episode: &Item,
    again: bool,
) -> Result<Option<Next>, Failed> {
    if rule.how == How::Off || episode.kind != ItemKind::Episode || user.is_some_and(|u| !u.can_request_tv()) {
        return Ok(None);
    }
    let Some(own) = episode.parent_index_number.filter(|n| *n > 0) else { return Ok(None) };
    let Some(series_id) = episode.series_id.clone() else { return Ok(None) };
    let (series, seasons) = tokio::join!(jf.item(&series_id), jf.seasons(&series_id));
    let (series, seasons) = (series.map_err(|e| Failed::of_server(&e))?, seasons.map_err(|e| Failed::of_server(&e))?);
    // There is something to go on with, whatever Seerr calls it.
    if seasons.iter().any(|s| s.location_type.as_deref() != Some("Virtual") && s.index_number.is_some_and(|n| n > own)) {
        return Ok(None);
    }
    let Some(tmdb_id) = series.provider_id("Tmdb").and_then(|t| t.trim().parse::<i32>().ok()).filter(|id| *id > 0) else { return Ok(None) };
    let tv = seerr.tv_details(tmdb_id as u64).await.map_err(|e| Failed::of_seerr(&e))?;
    let Some((season, left)) = place(seerr, &tv, episode).await? else { return Ok(None) };
    let account = jf.session().map(|s| s.user_id).unwrap_or_default();
    let done = is_done(store, &key(&account, tmdb_id, season + 1));
    let Some(status) = missing(&tv, season + 1).filter(|_| left <= rule.before && !done) else { return Ok(None) };
    Ok(Some(Next {
        account,
        series_id,
        poster: series.image_tag(ImageType::Primary).map(str::to_owned),
        show: series.name,
        tmdb_id,
        season: season + 1,
        left,
        // What was here and got deleted doesn't come back by itself.
        asks: again || status == MediaStatus::Deleted || rule.how == How::Ask,
    }))
}

/// Where a season stands that Seerr can be asked for, if nobody said no to it.
fn missing(tv: &TvDetails, season: u32) -> Option<MediaStatus> {
    let declined = tv.requests.iter().any(|r| !r.is_4k && r.status == RequestStatus::Declined && r.seasons.contains(&season));
    // Without episodes or a day, it is no more than a name so far.
    let listed = tv.seasons.iter().find(|s| s.season_number == season && s.is_requestable() && (s.episode_count > 0 || s.air_date.is_some()))?;
    (!declined).then_some(listed.status)
}

/// The season on Seerr that `episode` is in, and how many come after it there.
/// The library may count the seasons otherwise, so the day it aired has to
/// fit. `None` when that isn't certain.
async fn place(seerr: &seerr::Client, tv: &TvDetails, episode: &Item) -> Result<Option<(u32, u32)>, Failed> {
    let number = |n: Option<i32>| n.and_then(|n| u32::try_from(n).ok());
    let (Some(own), Some(first)) = (number(episode.parent_index_number), number(episode.index_number)) else { return Ok(None) };
    let more = number(episode.index_number_end).map_or(0, |last| last.saturating_sub(first));
    let aired = episode.premiere_date.as_deref().and_then(dates::day_of);
    let by_day = aired.and_then(|day| season_on(&tv.seasons, day));
    let mut seasons = vec![own];
    seasons.extend(by_day.filter(|n| *n != own));
    for season in seasons {
        let Some(listed) = tv.seasons.iter().find(|s| s.season_number == season) else { continue };
        let episodes = seerr.season_episodes(tv.tmdb_id, season).await.map_err(|e| Failed::of_seerr(&e))?;
        let same = (season == own).then_some(first);
        let Some(at) = number_of(&episodes, same, aired, tv.anime) else { continue };
        let last = episodes.iter().map(|e| e.number).max().unwrap_or(0).max(listed.episode_count);
        return Ok(Some((season, last.saturating_sub(at + more))));
    }
    Ok(None)
}

/// The number of an episode among `episodes`: `same`, its number in the
/// library, if the day fits, or else the only one of that day.
fn number_of(episodes: &[EpisodeInfo], same: Option<u32>, aired: Option<Date>, anime: bool) -> Option<u32> {
    let off = |e: &EpisodeInfo| Some(dates::days_between(aired?, dates::day_of(e.air_date.as_deref()?)?).abs());
    if let Some(e) = episodes.iter().find(|e| Some(e.number) == same) {
        match off(e) {
            Some(days) if days <= DAYS_OFF => return Some(e.number),
            // Only anime is often counted in more than one way.
            None if !anime => return Some(e.number),
            _ => {}
        }
    }
    let mut near: Vec<(i64, u32)> = episodes.iter().filter_map(|e| Some((off(e)?, e.number))).filter(|(days, _)| *days <= DAYS_OFF).collect();
    near.sort_unstable();
    match near[..] {
        [(_, n)] => Some(n),
        [(a, n), (b, _), ..] if a < b => Some(n),
        _ => None,
    }
}

// ----- What is remembered --------------------------------------------------

fn read<T: serde::de::DeserializeOwned + Default>(store: &Store, key: &str) -> T {
    store.get(key).unwrap_or_else(|e| {
        log::warn!("reading {key}: {e}");
        None
    }).unwrap_or_default()
}

/// Whether `key` is among the seasons in `list`.
fn has(store: &Store, list: &str, key: &str) -> bool {
    read::<Vec<String>>(store, list).iter().any(|k| k == key)
}

fn add(store: &Store, list: &str, key: String) {
    if !has(store, list, &key) {
        let mut all: Vec<String> = read(store, list);
        all.push(key);
        log_failure("remembering a season that was asked about", store.set(list, &all));
    }
}

fn is_done(store: &Store, key: &str) -> bool {
    has(store, DONE, key)
}

/// Never again for this season.
fn done(store: &Store, key: String) {
    add(store, DONE, key);
}

/// A finished episode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Waiting {
    id: String,
    /// It was watched before.
    again: bool,
}

/// Keeps an episode for [`look_at_waiting`].
fn wait(store: &Store, id: &str, again: bool) {
    let mut all: Vec<Waiting> = read(store, WAITING);
    all.retain(|w| w.id != id);
    all.push(Waiting { id: id.to_owned(), again });
    let old = all.len().saturating_sub(MOST_WAITING);
    all.drain(..old);
    log_failure("keeping an episode to ask Seerr about", store.set(WAITING, &all));
}

/// It is settled what becomes of an episode.
fn settled(store: &Store, id: &str) {
    let mut all: Vec<Waiting> = read(store, WAITING);
    let before = all.len();
    all.retain(|w| w.id != id);
    if all.len() < before {
        log_failure("forgetting an episode to ask Seerr about", store.set(WAITING, &all));
    }
}

// ----- When to ask ---------------------------------------------------------

/// What was found, until it is answered.
#[derive(Debug, Default)]
struct Asking {
    /// For the episode that plays.
    found: Option<(String, Next)>,
    /// Which seasons were asked about in the player, and over which episode.
    shown: Vec<(String, String)>,
    /// For the page the player closes onto, with the episode.
    pages: Vec<(String, Next)>,
    /// The seasons that Seerr is to hear of but may not have yet, with the
    /// episode.
    on_the_way: Vec<(String, Next)>,
}

impl Asking {
    const fn new() -> Self {
        Asking { found: None, shown: Vec::new(), pages: Vec::new(), on_the_way: Vec::new() }
    }

    /// `next` is what to ask for after `episode`.
    fn found(&mut self, episode: &str, next: Next) {
        self.found = Some((episode.to_owned(), next));
    }

    /// What to ask over the end of `episode`. Of a season, only over one.
    fn at_the_end(&mut self, episode: &str) -> Option<Next> {
        let (_, next) = self.found.iter().chain(&self.pages).find(|(id, next)| id == episode && next.asks)?;
        match self.shown.iter().find(|(season, _)| *season == next.key()) {
            Some((_, over)) if over != episode => return None,
            Some(_) => {}
            None => self.shown.push((next.key(), episode.to_owned())),
        }
        Some(next.clone())
    }

    /// What was found for `episode`, which is over.
    fn finished(&mut self, episode: &str) -> Option<Next> {
        self.found.take_if(|(id, _)| id == episode).map(|(_, next)| next)
    }

    /// `episode` is over, and `next` is what was found. What to request now,
    /// without asking; a question is on [`Asking::page`] then.
    fn goes_on(&mut self, store: &Store, episode: &str, next: Option<Next>) -> Option<Next> {
        let Some(next) = next.filter(|next| !self.is_over(store, next)) else {
            if !self.on_the_way.iter().any(|(id, _)| id == episode) {
                settled(store, episode);
            }
            return None;
        };
        for (older, _) in self.pages.extract_if(.., |(_, n)| n.key() == next.key()).filter(|(id, _)| id != episode) {
            settled(store, &older);
        }
        if next.asks {
            self.pages.push((episode.to_owned(), next));
            return None;
        }
        self.on_the_way.push((episode.to_owned(), next.clone()));
        Some(next)
    }

    /// It was answered or requested meanwhile.
    fn is_over(&self, store: &Store, next: &Next) -> bool {
        self.on_the_way.iter().any(|(_, n)| n.key() == next.key()) || is_done(store, &next.key())
    }

    /// Whether [`look_at_waiting`] has nothing to find out about `episode`.
    fn knows(&self, episode: &str) -> bool {
        self.pages.iter().chain(&self.on_the_way).any(|(id, _)| id == episode)
    }

    /// What to ask on the page: one at a time.
    fn page(&self) -> Option<&Next> {
        self.pages.first().map(|(_, next)| next)
    }

    /// The question about a season was answered: the episode, and what to
    /// request or not.
    fn answered(&mut self, tmdb_id: i32, season: u32) -> Option<(String, Next)> {
        let is_it = |n: &Next| (n.tmdb_id, n.season) == (tmdb_id, season);
        let found = self.found.take_if(|(_, n)| is_it(n));
        let at = self.pages.iter().position(|(_, n)| is_it(n));
        at.map(|at| self.pages.remove(at)).or(found)
    }

    /// The question on the page was left without an answer. The first time it
    /// comes once more: with the next episode or, after the last one, once its
    /// episode is looked at again. Whether it has to be.
    fn left_open(&mut self, store: &Store, tmdb_id: i32, season: u32) -> bool {
        let Some((episode, next)) = self.answered(tmdb_id, season) else { return false };
        let key = next.key();
        if has(store, PASSED, &key) {
            done(store, key);
        } else {
            self.shown.retain(|(season, _)| *season != key);
            add(store, PASSED, key);
            if next.left == 0 {
                return true;
            }
        }
        settled(store, &episode);
        false
    }

    /// These seasons are no longer on the way.
    fn arrived(&mut self, tmdb_id: i32, seasons: &[u32]) -> Vec<(String, Next)> {
        self.on_the_way.extract_if(.., |(_, n)| n.tmdb_id == tmdb_id && seasons.contains(&n.season)).collect()
    }
}

// ----- In an app -----------------------------------------------------------

/// The app that asks.
pub trait Host: seerr_link::Host {
    fn next_seasons(&self) -> &NextSeasons;
    /// The server, unless it can't be reached.
    fn server(&self) -> Option<jellyfin::Client>;
    fn next_season_rule(&self) -> Rule;
    /// [`over_the_end`] or [`on_the_page`] may say something else.
    fn next_season_changed(self: &Arc<Self>);
    /// Requests it, with Undo. What becomes of it goes to [`sent`],
    /// [`not_sent`] or [`later`].
    fn request_next_season(self: &Arc<Self>, next: Next);
}

/// What an app keeps for this.
pub struct NextSeasons(Mutex<Now>);

struct Now {
    /// Goes up when what is being looked up is no longer wanted.
    generation: u64,
    /// The episode that was looked up ahead, and whether that said anything.
    ahead: Option<(String, bool)>,
    asking: Asking,
}

impl NextSeasons {
    pub const fn new() -> Self {
        NextSeasons(Mutex::new(Now { generation: 0, ahead: None, asking: Asking::new() }))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for NextSeasons {
    fn default() -> Self {
        Self::new()
    }
}

async fn find_for<H: Host>(app: &Arc<H>, episode: &Item, again: bool) -> Result<Option<Next>, Failed> {
    let Some((seerr, user)) = app.seerr_link().signed_in() else { return Ok(None) };
    let jf = app.server().ok_or(Failed::ForNow)?;
    find(app.store(), &jf, (&seerr, user.as_ref()), app.next_season_rule(), episode, again).await
}

/// Whether there is anything to do for `item`.
fn wanted(app: &impl Host, item: &Item) -> bool {
    item.kind == ItemKind::Episode && app.next_season_rule().how != How::Off && app.seerr_link().client().is_some()
}

/// `episode` plays and is well under way: looks ahead, so that the question is
/// ready by its end. Only the first call for an episode does anything.
/// `again`: it was watched before.
pub fn look<H: Host>(app: &Arc<H>, episode: &Item, again: impl FnOnce() -> bool) {
    let is_it = |now: &Now| now.ahead.as_ref().is_some_and(|(id, _)| *id == episode.id);
    if is_it(&app.next_seasons().now()) || !wanted(&**app, episode) {
        return;
    }
    let generation = {
        let mut now = app.next_seasons().now();
        now.ahead = Some((episode.id.clone(), false));
        now.generation
    };
    let again = again();
    let (app2, episode) = (app.clone(), episode.clone());
    app.rt().spawn(async move {
        let found = find_for(&app2, &episode, again).await;
        {
            let mut now = app2.next_seasons().now();
            if now.generation != generation || matches!(found, Err(Failed::Away | Failed::ForNow)) {
                return;
            }
            // Not once it has ended, or another one plays.
            let Some((_, known)) = now.ahead.as_mut().filter(|(id, _)| *id == episode.id) else { return };
            *known = true;
            let Some(next) = found.ok().flatten().filter(|next| !now.asking.is_over(app2.store(), next)) else { return };
            now.asking.found(&episode.id, next);
        }
        app2.next_season_changed();
    });
}

/// `episode` was watched to the end.
pub fn finished<H: Host>(app: &Arc<H>, episode: &Item, again: bool) {
    if !wanted(&**app, episode) {
        return;
    }
    // Kept until it is settled: the app may be closed before that.
    let known = {
        let mut now = app.next_seasons().now();
        wait(app.store(), &episode.id, again);
        now.ahead.take_if(|(id, _)| *id == episode.id).is_some_and(|(_, known)| known)
    };
    if known {
        ended(app, &episode.id, |now| Some(now.asking.finished(&episode.id)));
    } else {
        look_at_waiting(app);
    }
}

/// The episode `id` is over: goes on with what `found` says there is to
/// request. `None`: with nothing, it is too late.
fn ended<H: Host>(app: &Arc<H>, id: &str, found: impl FnOnce(&mut Now) -> Option<Option<Next>>) {
    let next = {
        let mut now = app.next_seasons().now();
        let Some(found) = found(&mut now) else { return };
        now.asking.goes_on(app.store(), id, found)
    };
    if let Some(next) = next {
        app.request_next_season(next);
    }
    app.next_season_changed();
}

/// Looks at the finished episodes that nothing is settled for: the server or
/// Seerr may be back, or the app was closed in between.
pub fn look_at_waiting<H: Host>(app: &Arc<H>) {
    if read::<Vec<Waiting>>(app.store(), WAITING).is_empty() || app.seerr_link().client().is_none() {
        return;
    }
    let generation = app.next_seasons().now().generation;
    let app = app.clone();
    app.rt().clone().spawn(async move {
        for Waiting { id, again } in read::<Vec<Waiting>>(app.store(), WAITING) {
            if app.next_seasons().now().asking.knows(&id) {
                continue;
            }
            let Some(jf) = app.server() else { return };
            let found = match jf.item(&id).await {
                Ok(episode) => find_for(&app, &episode, again).await,
                Err(e) => Err(Failed::of_server(&e)),
            };
            let found = match found {
                Err(Failed::Away) => return,
                Err(Failed::ForNow) => continue,
                Err(Failed::ForGood) => None,
                Ok(found) => found,
            };
            // Unless it was settled while this looked.
            let waits = || read::<Vec<Waiting>>(app.store(), WAITING).iter().any(|w| w.id == id);
            ended(&app, &id, |now| (now.generation == generation && waits()).then_some(found));
        }
    });
}

/// What to ask over the end of the episode `id`.
pub fn over_the_end(app: &impl Host, id: &str) -> Option<Next> {
    app.next_seasons().now().asking.at_the_end(id)
}

/// What to ask on the page.
pub fn on_the_page(app: &impl Host) -> Option<Next> {
    app.next_seasons().now().asking.page().cloned()
}

/// The question about a season was answered.
pub fn answer<H: Host>(app: &Arc<H>, tmdb_id: i32, season: u32, yes: bool) {
    let next = {
        let mut now = app.next_seasons().now();
        let Some((episode, next)) = now.asking.answered(tmdb_id, season) else { return };
        if yes {
            // It may still play, and not be kept yet.
            wait(app.store(), &episode, next.asks);
            now.asking.on_the_way.push((episode, next.clone()));
        } else {
            done(app.store(), next.key());
            settled(app.store(), &episode);
        }
        next
    };
    if yes {
        app.request_next_season(next);
    }
    app.next_season_changed();
}

/// Something else was started with the question about a season on the page.
/// That is no answer, but the second time it counts as a no.
pub fn left_open<H: Host>(app: &Arc<H>, tmdb_id: i32, season: u32) {
    let looks = app.next_seasons().now().asking.left_open(app.store(), tmdb_id, season);
    app.next_season_changed();
    if looks {
        look_at_waiting(app);
    }
}

/// Seerr has a request for these seasons, or someone took it back: neither is
/// asked about again.
pub fn sent<H: Host>(app: &Arc<H>, tmdb_id: i32, seasons: &[u32]) {
    {
        let mut now = app.next_seasons().now();
        for (episode, next) in now.asking.arrived(tmdb_id, seasons) {
            done(app.store(), next.key());
            settled(app.store(), &episode);
        }
        // Requested on the show's page, with the question still open.
        for season in seasons {
            if let Some((episode, _)) = now.asking.answered(tmdb_id, *season) {
                settled(app.store(), &episode);
            }
        }
    }
    app.next_season_changed();
}

/// Seerr didn't take the request, so the next episode may bring it up again.
pub fn not_sent(app: &impl Host, tmdb_id: i32, seasons: &[u32]) {
    for (episode, _) in app.next_seasons().now().asking.arrived(tmdb_id, seasons) {
        settled(app.store(), &episode);
    }
}

/// It can't be requested right now. [`look_at_waiting`] tries again.
pub fn later(app: &impl Host, next: &Next) {
    app.next_seasons().now().asking.arrived(next.tmdb_id, &[next.season]);
}

/// Asks nothing any more: Settings says otherwise, or it is another Seerr.
pub fn clear<H: Host>(app: &Arc<H>) {
    {
        let mut now = app.next_seasons().now();
        // What is on the way still arrives.
        let on_the_way = std::mem::take(&mut now.asking.on_the_way);
        *now = Now { generation: now.generation + 1, ahead: None, asking: Asking { on_the_way, ..Asking::new() } };
    }
    app.next_season_changed();
}

/// [`clear`] for another account.
pub fn forget<H: Host>(app: &Arc<H>) {
    clear(app);
    app.next_seasons().now().asking.on_the_way.clear();
    log_failure("forgetting the episodes to ask Seerr about", app.store().delete(WAITING));
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn rule(how: How, before: u32) -> Rule {
        Rule { how, before }
    }

    async fn answers(srv: &MockServer, at: &str, body: Value) {
        Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(srv).await;
    }

    /// An episode a week from `start`, in January.
    fn weekly(count: u32, month: u32) -> Value {
        let day = |n: u32| dates::plus_days(dates::date(2026, month, 1).unwrap(), 7 * (n as i32 - 1)).to_string();
        json!({ "episodes": (1..=count).map(|n| json!({ "episodeNumber": n, "airDate": day(n) })).collect::<Vec<_>>() })
    }

    /// A show with ten episodes in season 1 from January, and season 2 from
    /// June. The library has season 1.
    struct Server {
        srv: MockServer,
        store: Store,
        tv: Value,
        seasons: Value,
    }

    impl Server {
        async fn new() -> Server {
            let tv = json!({ "id": 50, "name": "Dusk", "seasons": [
                { "seasonNumber": 1, "episodeCount": 10, "airDate": "2026-01-01" },
                { "seasonNumber": 2, "episodeCount": 8, "airDate": "2026-06-01" },
            ] });
            let seasons = json!([{ "Id": "s1", "Type": "Season", "IndexNumber": 1 }]);
            Server { srv: MockServer::start().await, store: Store::open_in_memory().unwrap(), tv, seasons }
        }

        async fn find(&self, rule: Rule, episode: &Item, again: bool) -> Option<Next> {
            self.srv.reset().await;
            answers(&self.srv, "/Items/show", json!({ "Id": "show", "Name": "Dusk", "Type": "Series", "ProviderIds": { "Tmdb": "50" } })).await;
            answers(&self.srv, "/Shows/show/Seasons", json!({ "Items": self.seasons, "TotalRecordCount": 1 })).await;
            answers(&self.srv, "/api/v1/tv/50", self.tv.clone()).await;
            answers(&self.srv, "/api/v1/tv/50/season/1", weekly(10, 1)).await;
            answers(&self.srv, "/api/v1/tv/50/season/2", weekly(8, 6)).await;
            let seerr = seerr::Client::new(&self.srv.uri(), "k").unwrap();
            find(&self.store, &jf(&self.srv.uri()), (&seerr, None), rule, episode, again).await.unwrap()
        }

        async fn left(&self, before: u32, episode: &Item) -> Option<(u32, u32)> {
            self.find(rule(How::Ask, before), episode, false).await.map(|n| (n.season, n.left))
        }
    }

    fn jf(url: &str) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo { client: "test".into(), version: "1".into(), device: "test".into(), device_id: "d".into() };
        let session = jellyfin::Session { access_token: "t".into(), user_id: "u1".into(), user_name: "u".into(), server_id: "s".into() };
        jellyfin::Client::new(url, device).unwrap().with_session(session)
    }

    /// The `n`th of a season that started in `month`.
    fn episode(season: i32, n: i32, month: u32) -> Item {
        Item {
            id: format!("s{season}e{n}"),
            kind: ItemKind::Episode,
            series_id: Some("show".into()),
            parent_index_number: Some(season),
            index_number: Some(n),
            premiere_date: Some(format!("{}T00:00:00Z", dates::plus_days(dates::date(2026, month, 1).unwrap(), 7 * (n - 1)))),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn asks_from_so_many_episodes_before_the_last() {
        let s = Server::new().await;
        assert_eq!(s.left(2, &episode(1, 7, 1)).await, None);
        assert_eq!(s.left(2, &episode(1, 8, 1)).await, Some((2, 2)));
        assert_eq!(s.left(2, &episode(1, 10, 1)).await, Some((2, 0)), "it was off before");
        assert_eq!(s.left(0, &episode(1, 9, 1)).await, None);
        assert_eq!(s.left(20, &episode(1, 1, 1)).await, Some((2, 9)), "a season shorter than that");
        let double = Item { index_number_end: Some(8), ..episode(1, 7, 1) };
        assert_eq!(s.left(2, &double).await, Some((2, 2)));
        assert_eq!(s.left(20, &episode(0, 1, 1)).await, None, "a special");
        assert_eq!(s.find(rule(How::Off, 2), &episode(1, 8, 1), false).await, None);
    }

    #[tokio::test]
    async fn only_a_season_that_nobody_has_asked_for() {
        let mut s = Server::new().await;
        let near = episode(1, 9, 1);
        let request = |status: u32| json!({ "status": 4, "requests": [{ "id": 1, "status": status, "seasons": [{ "seasonNumber": 2 }] }] });
        for (info, why) in [
            (request(1), "waits for approval"),
            (request(3), "declined"),
            (request(4), "failed, and Seerr takes no other"),
            (json!({ "status": 4, "seasons": [{ "seasonNumber": 2, "status": 5 }] }), "there"),
        ] {
            s.tv["mediaInfo"] = info;
            assert_eq!(s.left(2, &near).await, None, "{why}");
        }
        s.tv["mediaInfo"] = json!({ "status": 4, "seasons": [{ "seasonNumber": 2, "status": 7 }] });
        assert!(s.find(rule(How::Automatic, 2), &near, false).await.unwrap().asks, "deleted");
        s.tv["mediaInfo"] = Value::Null;
        assert!(s.left(2, &near).await.is_some());

        s.seasons = json!([{ "Id": "s1", "IndexNumber": 1 }, { "Id": "s2", "IndexNumber": 2, "LocationType": "Virtual" }]);
        assert!(s.left(2, &near).await.is_some(), "only listed");
        s.seasons = json!([{ "Id": "s1", "IndexNumber": 1 }, { "Id": "s2", "IndexNumber": 2 }]);
        assert_eq!(s.left(2, &near).await, None, "in the library, though Seerr doesn't know");
    }

    #[tokio::test]
    async fn a_season_to_come_counts_once_it_has_a_day() {
        let mut s = Server::new().await;
        s.tv["seasons"][1] = json!({ "seasonNumber": 2, "episodeCount": 0, "airDate": "2027-06-01" });
        assert!(s.left(2, &episode(1, 9, 1)).await.is_some());
        s.tv["seasons"][1] = json!({ "seasonNumber": 2, "episodeCount": 0 });
        assert_eq!(s.left(2, &episode(1, 9, 1)).await, None);
        s.tv["seasons"] = json!([s.tv["seasons"][0]]);
        assert_eq!(s.left(2, &episode(1, 9, 1)).await, None, "there is none");
    }

    #[tokio::test]
    async fn goes_by_the_day_where_the_seasons_are_counted_otherwise() {
        let mut s = Server::new().await;
        s.tv["seasons"].as_array_mut().unwrap().push(json!({ "seasonNumber": 3, "episodeCount": 8, "airDate": "2027-01-01" }));
        // One long season in the library, two on Seerr.
        assert_eq!(s.left(2, &Item { index_number: Some(17), ..episode(1, 7, 6) }).await, Some((3, 1)));
        // Season 4 in the library, where Seerr starts to count.
        assert_eq!(s.left(2, &episode(4, 8, 1)).await, Some((2, 2)));
        assert_eq!(s.left(2, &episode(1, 9, 3)).await, None, "no episode of that day");
        let undated = Item { premiere_date: None, ..episode(1, 9, 1) };
        assert_eq!(s.left(2, &undated).await, Some((2, 1)));
        s.tv["keywords"] = json!([{ "id": 210024 }]);
        assert_eq!(s.left(2, &undated).await, None, "an anime without a day");
        assert_eq!(s.left(2, &episode(1, 9, 1)).await, Some((2, 1)));
    }

    #[test]
    fn a_day_with_several_episodes_doesnt_tell_them_apart() {
        let all: Vec<EpisodeInfo> = (1..=8).map(|number| EpisodeInfo { number, air_date: Some("2026-01-01".into()) }).collect();
        let day = dates::date(2026, 1, 1);
        assert_eq!(number_of(&all, Some(6), day, true), Some(6), "its number does");
        assert_eq!(number_of(&all, None, day, true), None);
        assert_eq!(number_of(&all, Some(20), day, false), None);
    }

    #[tokio::test]
    async fn requests_by_itself_only_what_is_watched_for_the_first_time() {
        let s = Server::new().await;
        let near = episode(1, 9, 1);
        assert!(!s.find(rule(How::Automatic, 2), &near, false).await.unwrap().asks);
        assert!(s.find(rule(How::Automatic, 2), &near, true).await.unwrap().asks);
    }

    #[tokio::test]
    async fn never_twice_for_one_account() {
        let s = Server::new().await;
        let near = episode(1, 9, 1);
        let next = s.find(rule(How::Automatic, 2), &near, false).await.unwrap();
        done(&s.store, next.key());
        assert_eq!(s.find(rule(How::Automatic, 2), &near, false).await, None);
        assert!(!is_done(&s.store, &key("u2", 50, 2)), "someone else on this device");
    }

    #[tokio::test]
    async fn trouble_that_passes_is_told_from_the_rest() {
        let srv = MockServer::start().await;
        let store = Store::open_in_memory().unwrap();
        let seerr = seerr::Client::new(&srv.uri(), "k").unwrap();
        for (status, passes) in [(500, true), (404, false)] {
            srv.reset().await;
            Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(status)).mount(&srv).await;
            let failed = find(&store, &jf(&srv.uri()), (&seerr, None), rule(How::Ask, 2), &episode(1, 9, 1), false).await.unwrap_err();
            assert_eq!(matches!(failed, Failed::ForNow), passes, "{status}");
        }
    }

    #[test]
    fn keeps_the_newest_that_wait() {
        let store = Store::open_in_memory().unwrap();
        for n in 1..=25 {
            wait(&store, &format!("s1e{n}"), n == 25);
        }
        wait(&store, "s1e24", false);
        settled(&store, "s1e23");
        let all: Vec<Waiting> = read(&store, WAITING);
        assert_eq!(all.len(), MOST_WAITING - 1);
        assert_eq!(all[17..], [Waiting { id: "s1e25".into(), again: true }, Waiting { id: "s1e24".into(), again: false }]);
    }

    #[test]
    fn asks_over_one_episode_then_on_the_page_until_answered() {
        let store = Store::open_in_memory().unwrap();
        let next = |left, asks| Next { account: "u1".into(), series_id: "show".into(), show: "Dusk".into(), poster: None, tmdb_id: 50, season: 2, left, asks };
        let ends = |a: &mut Asking, episode: &str| {
            wait(&store, episode, false);
            let found = a.finished(episode);
            a.goes_on(&store, episode, found)
        };
        let waits = || read::<Vec<Waiting>>(&store, WAITING).into_iter().map(|w| w.id).collect::<Vec<_>>();
        let mut a = Asking::new();
        a.found("e8", next(2, true));
        assert_eq!(a.at_the_end("e7"), None, "of another episode");
        assert_eq!(a.at_the_end("e8"), Some(next(2, true)));
        assert_eq!(a.at_the_end("e8"), Some(next(2, true)), "back in the credits");
        assert_eq!(ends(&mut a, "e8"), None);
        assert_eq!(a.page(), Some(&next(2, true)));
        assert_eq!(a.at_the_end("e8"), Some(next(2, true)), "the card stays up after it");
        a.found("e9", next(1, true));
        assert_eq!(a.at_the_end("e9"), None, "once in the player");
        assert_eq!(ends(&mut a, "e9"), None);
        assert_eq!(a.page(), Some(&next(1, true)));
        assert_eq!(waits(), ["e9"], "until it is answered");
        assert_eq!(a.answered(50, 3), None);
        assert_eq!(a.answered(50, 2), Some(("e9".into(), next(1, true))));
        assert_eq!(a.page(), None);
        assert_eq!(a.answered(50, 2), None);

        a.found("e8", next(2, false));
        assert_eq!(a.at_the_end("e8"), None, "it won't ask");
        assert_eq!(ends(&mut a, "e8"), Some(next(2, false)));
        a.found("e10", next(0, false));
        assert_eq!(ends(&mut a, "e10"), None, "only once");
        assert_eq!(waits(), ["e9", "e8"]);
    }

    #[test]
    fn says_what_is_left() {
        let what = |left| Next { account: String::new(), series_id: String::new(), show: String::new(), poster: None, tmdb_id: 1, season: 3, left, asks: true }.what();
        assert_eq!([what(0), what(1), what(2)], ["You finished season 2", "1 episode left in season 2", "2 episodes left in season 2"]);
    }

    // ----- In an app -------------------------------------------------------

    struct App {
        rt: tokio::runtime::Handle,
        store: Store,
        link: seerr_link::Link,
        nexts: NextSeasons,
        server: Mutex<Option<jellyfin::Client>>,
        how: How,
        requested: Mutex<Vec<Next>>,
    }

    impl seerr_link::Host for App {
        fn rt(&self) -> &tokio::runtime::Handle {
            &self.rt
        }
        fn store(&self) -> &Store {
            &self.store
        }
        fn secrets(&self) -> store::Result<store::secrets::Secrets> {
            Ok(store::secrets::Secrets::in_memory())
        }
        fn seerr_link(&self) -> &seerr_link::Link {
            &self.link
        }
        fn seerr_changed(self: &Arc<Self>, _: seerr_link::State, _: seerr_link::News) {}
        fn seerr_trouble(self: &Arc<Self>, _: String) {}
    }

    impl Host for App {
        fn next_seasons(&self) -> &NextSeasons {
            &self.nexts
        }
        fn server(&self) -> Option<jellyfin::Client> {
            self.server.lock().unwrap().clone()
        }
        fn next_season_rule(&self) -> Rule {
            rule(self.how, 2)
        }
        fn next_season_changed(self: &Arc<Self>) {}
        fn request_next_season(self: &Arc<Self>, next: Next) {
            self.requested.lock().unwrap().push(next);
        }
    }

    impl App {
        async fn new(s: &Server, how: How) -> Arc<App> {
            // Its answers.
            s.find(rule(How::Off, 2), &episode(1, 9, 1), false).await;
            answers(&s.srv, "/api/v1/status", json!({ "version": "2.7.3" })).await;
            answers(&s.srv, "/api/v1/auth/me", json!({ "id": 1, "displayName": "mika", "permissions": 2 })).await;
            for n in [8, 9, 10] {
                let e = episode(1, n, 1);
                let item = json!({ "Id": e.id, "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": 1, "IndexNumber": n, "PremiereDate": e.premiere_date });
                answers(&s.srv, &format!("/Items/{}", e.id), item).await;
            }
            let app = Arc::new(App {
                rt: tokio::runtime::Handle::current(),
                store: Store::open_in_memory().unwrap(),
                link: seerr_link::Link::new(),
                nexts: NextSeasons::new(),
                server: Mutex::new(Some(jf(&s.srv.uri()))),
                how,
                requested: Mutex::default(),
            });
            seerr_link::connect(&app, &s.srv.uri(), "k".into());
            until(|| app.link.client().is_some()).await;
            app
        }

        fn requests(&self) -> usize {
            self.requested.lock().unwrap().len()
        }

        fn waits(&self) -> usize {
            read::<Vec<Waiting>>(&self.store, WAITING).len()
        }
    }

    async fn until(done: impl Fn() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("timed out");
    }

    #[tokio::test]
    async fn asks_at_the_end_and_then_requests_what_was_answered() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        let near = episode(1, 8, 1);
        look(&app, &near, || false);
        until(|| app.nexts.now().ahead == Some((near.id.clone(), true))).await;
        assert_eq!(on_the_page(&*app), None, "it still plays");
        assert_eq!(over_the_end(&*app, &near.id).map(|n| n.season), Some(2));
        finished(&app, &near, false);
        assert_eq!(on_the_page(&*app).map(|n| n.left), Some(2));
        assert_eq!(app.requests(), 0);
        answer(&app, 50, 2, true);
        answer(&app, 50, 2, true);
        assert_eq!((app.requests(), on_the_page(&*app)), (1, None));
        assert_eq!(app.waits(), 1, "until Seerr has it");
        sent(&app, 50, &[2]);
        assert_eq!(app.waits(), 0);
        look(&app, &episode(1, 9, 1), || false);
        until(|| app.nexts.now().ahead == Some(("s1e9".into(), true))).await;
        assert_eq!(over_the_end(&*app, "s1e9"), None, "answered before");
    }

    /// The question about season 2 after the `n`th episode of season 1, in the
    /// player and then on the page.
    async fn asked_after(app: &Arc<App>, n: i32) -> (bool, bool) {
        let e = episode(1, n, 1);
        look(app, &e, || false);
        until(|| app.nexts.now().ahead == Some((e.id.clone(), true))).await;
        let over = over_the_end(&**app, &e.id).is_some();
        finished(app, &e, false);
        (over, on_the_page(&**app).is_some())
    }

    #[tokio::test]
    async fn a_question_without_an_answer_comes_once_more() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        assert_eq!(asked_after(&app, 8).await, (true, true));
        left_open(&app, 50, 2);
        assert_eq!((on_the_page(&*app), app.waits()), (None, 0), "not before the next episode");
        assert_eq!(asked_after(&app, 9).await, (true, true));
        left_open(&app, 50, 2);
        assert_eq!((on_the_page(&*app), app.waits()), (None, 0));
        assert_eq!(asked_after(&app, 10).await, (false, false), "twice is a no");
    }

    #[tokio::test]
    async fn a_question_goes_once_the_season_is_requested_elsewhere() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        assert_eq!(asked_after(&app, 10).await, (true, true));
        sent(&app, 50, &[2]);
        assert_eq!((on_the_page(&*app), app.waits()), (None, 0));
    }

    #[tokio::test]
    async fn an_episode_that_plays_again_doesnt_ask_a_third_time() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        assert_eq!(asked_after(&app, 10).await, (true, true));
        left_open(&app, 50, 2);
        look(&app, &episode(1, 9, 1), || true);
        until(|| app.nexts.now().ahead == Some(("s1e9".into(), true)) && on_the_page(&*app).is_some()).await;
        left_open(&app, 50, 2);
        assert_eq!(over_the_end(&*app, "s1e9"), None);
    }

    #[tokio::test]
    async fn after_the_last_episode_the_page_asks_once_more() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        assert_eq!(asked_after(&app, 10).await, (true, true));
        left_open(&app, 50, 2);
        assert_eq!(app.waits(), 1, "no episode is left to ask with");
        until(|| on_the_page(&*app).is_some()).await;
        left_open(&app, 50, 2);
        assert_eq!((on_the_page(&*app), app.waits()), (None, 0));
    }

    #[tokio::test]
    async fn an_episode_finished_offline_is_looked_at_later() {
        let s = Server::new().await;
        let app = App::new(&s, How::Automatic).await;
        let server = app.server.lock().unwrap().take();
        finished(&app, &episode(1, 8, 1), false);
        finished(&app, &episode(1, 9, 1), false);
        assert_eq!((app.waits(), app.requests()), (2, 0));
        *app.server.lock().unwrap() = server;
        // The server and Seerr can both be back at once.
        look_at_waiting(&app);
        look_at_waiting(&app);
        until(|| app.waits() == 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!((app.waits(), app.requests()), (1, 1), "one season, once");
        not_sent(&*app, 50, &[2]);
        assert_eq!(app.waits(), 0);
        finished(&app, &episode(1, 9, 1), false);
        until(|| app.requests() == 2).await;
    }

    #[tokio::test]
    async fn what_was_not_settled_comes_back_after_a_restart() {
        for how in [How::Ask, How::Automatic] {
            let s = Server::new().await;
            let app = App::new(&s, how).await;
            finished(&app, &episode(1, 8, 1), false);
            let there = |app: &Arc<App>| app.requests() + usize::from(on_the_page(&**app).is_some());
            until(|| there(&app) == 1).await;
            *app.nexts.now() = NextSeasons::new().0.into_inner().unwrap();
            app.requested.lock().unwrap().clear();
            look_at_waiting(&app);
            until(|| there(&app) == 1).await;
        }
    }

    #[tokio::test]
    async fn a_request_that_has_to_wait_is_tried_again() {
        let s = Server::new().await;
        let app = App::new(&s, How::Automatic).await;
        finished(&app, &episode(1, 8, 1), false);
        until(|| app.requests() == 1).await;
        let next = app.requested.lock().unwrap()[0].clone();
        later(&*app, &next);
        look_at_waiting(&app);
        until(|| app.requests() == 2).await;
    }

    #[tokio::test]
    async fn a_show_seerr_has_trouble_with_holds_up_no_other() {
        let s = Server::new().await;
        let app = App::new(&s, How::Automatic).await;
        Mock::given(path("/Items/bad")).respond_with(ResponseTemplate::new(500)).mount(&s.srv).await;
        wait(&app.store, "bad", false);
        finished(&app, &episode(1, 8, 1), false);
        until(|| app.requests() == 1).await;
        assert_eq!(app.waits(), 2);
    }

    #[tokio::test]
    async fn one_that_waited_leaves_the_question_of_the_one_that_plays() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        look(&app, &episode(1, 9, 1), || false);
        until(|| app.nexts.now().ahead == Some(("s1e9".into(), true))).await;
        finished(&app, &episode(1, 8, 1), false);
        until(|| on_the_page(&*app).is_some()).await;
        assert_eq!(on_the_page(&*app).map(|n| n.left), Some(2));
        assert!(over_the_end(&*app, "s1e9").is_some());
        finished(&app, &episode(1, 9, 1), false);
        assert_eq!(on_the_page(&*app).map(|n| n.left), Some(1));
    }

    #[tokio::test]
    async fn what_is_found_after_a_change_in_settings_is_dropped() {
        let s = Server::new().await;
        let app = App::new(&s, How::Ask).await;
        look(&app, &episode(1, 8, 1), || false);
        clear(&app);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(over_the_end(&*app, "s1e8"), None);
    }
}
