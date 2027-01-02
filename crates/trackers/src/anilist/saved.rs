//! AniList's answers, kept across restarts. AniList allows few lookups a
//! minute, and most of what it says stays true for hours or days.
//!
//! How long an answer is good for goes by what it is about, see
//! [`Kind::good_for`]. One that isn't any more is asked for again, and a
//! failure then is a failure: nothing old is passed off as an answer. A
//! screen that wants to show something meanwhile asks [`Client::last_known`].
//!
//! Answers about anime also hold where the viewer stands with each of them.
//! That part goes by what is known of the viewer's list since: every change
//! sent from here, and the list itself whenever it is read (see [`Own`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Client, MediaListEntry};
use crate::{Error, Result};

/// Where answers are kept. The calls are short and may block for a moment.
pub trait Shelf: Send + Sync {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn put(&self, key: &str, bytes: &[u8]);
    fn remove(&self, key: &str);
    /// Removes every key that starts with `prefix`, but not those that also
    /// start with `but`.
    fn clear(&self, prefix: &str, but: Option<&str>);
}

/// What every key starts with. The number goes up when the queries change.
const PREFIX: &str = "anilist:6:";
/// The same for any version.
const ANY: &str = "anilist:";
/// The same without a sign-in. Those of a sign-in don't clear these.
const PUBLIC_PREFIX: &str = "anilist-public:5:";
const PUBLIC_ANY: &str = "anilist-public:";

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// How long the viewer's standing in a kept answer is taken as current
/// without having read the list again.
const STANDING: i64 = 30 * MINUTE;

/// What an answer is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The viewer's whole list.
    List,
    /// The part of it that is being followed, with the next episodes.
    Followed,
    /// Everything about one anime.
    Page,
    /// Trending now.
    Trending,
    /// The most popular of a season.
    Season,
    /// The best and most popular of all time.
    AllTime,
    /// What people recommend alongside an anime.
    Recommendations,
    /// A search, or a page of Browse.
    Search,
    /// When episodes air, up to `to` (Unix seconds).
    Schedule { to: i64 },
    /// How far the schedule goes.
    Span,
    /// What the people the viewer follows did.
    Friends,
    /// The next episodes of some anime.
    NextEpisodes,
    /// What an anime was made from.
    Source,
    /// Ids on another site; `all` when none was missing.
    Ids { all: bool },
}

impl Kind {
    /// How long (ms) `data`, asked for at `at`, is good for.
    fn good_for(self, data: &Value, at: i64) -> i64 {
        match self {
            // Screens keep it for a few minutes themselves.
            Kind::List => MINUTE,
            Kind::Followed => until(soonest(data, at), at, 5 * MINUTE),
            Kind::NextEpisodes => until(soonest_of(data, at), at, HOUR),
            Kind::Page if data["Media"].is_null() => 0,
            Kind::Page => page(&data["Media"], at),
            Kind::Trending => 6 * HOUR,
            Kind::Season | Kind::Search | Kind::Span => DAY,
            Kind::AllTime | Kind::Recommendations | Kind::Source => 7 * DAY,
            // Asked for a day later, AniList has moved what was late.
            Kind::Schedule { to } => if at > to.saturating_mul(1000).saturating_add(DAY) { 7 * DAY } else { 3 * HOUR },
            Kind::Friends => HOUR,
            Kind::Ids { all } => if all { 30 * DAY } else { DAY },
        }
    }

    /// Whether it says where the viewer stands with the anime in it.
    fn has_standing(self) -> bool {
        matches!(self, Kind::Page | Kind::Trending | Kind::Season | Kind::AllTime | Kind::Recommendations | Kind::Search)
    }

    /// What a refresh of `what` asks for again.
    fn is_in(self, what: Refresh) -> bool {
        match what {
            Refresh::Own => matches!(self, Kind::List | Kind::Followed | Kind::Friends),
            Refresh::Airing => matches!(self, Kind::Followed | Kind::NextEpisodes | Kind::Schedule { .. } | Kind::Span),
            Refresh::Discover => matches!(self, Kind::Trending | Kind::Season | Kind::AllTime | Kind::Recommendations | Kind::Search),
        }
    }
}

/// What to ask AniList for again, see [`Client::refresh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// The viewer's own list, and who they follow: they may have been
    /// changed elsewhere.
    Own,
    /// Next episodes and the schedule.
    Airing,
    /// The rows of Discover, and Browse.
    Discover,
}

/// `most`, or less when an episode airs before: then another is the next.
fn until(airing_at: Option<i64>, at: i64, most: i64) -> i64 {
    airing_at.map(|s| s.saturating_mul(1000) - at).filter(|left| *left > 0).map_or(most, |left| left.min(most))
}

fn airing_at(media: &Value) -> Option<i64> {
    media.pointer("/nextAiringEpisode/airingAt")?.as_i64()
}

/// The first episode to air after `at` of a list.
fn soonest(data: &Value, at: i64) -> Option<i64> {
    let lists = data.pointer("/MediaListCollection/lists")?.as_array()?;
    let entries = lists.iter().filter_map(|l| l["entries"].as_array()).flatten();
    entries.filter_map(|e| airing_at(&e["media"])).filter(|s| s.saturating_mul(1000) > at).min()
}

/// The same of a page of anime, or of one.
fn soonest_of(data: &Value, at: i64) -> Option<i64> {
    let page = data.pointer("/Page/media").and_then(Value::as_array);
    page.into_iter().flatten().chain(data.get("Media")).filter_map(airing_at).filter(|s| s.saturating_mul(1000) > at).min()
}

fn page(media: &Value, at: i64) -> i64 {
    let most = match media["status"].as_str() {
        // Scores and recommendations still move for a while after the end.
        Some("FINISHED") => if ended_long_ago(media, at) { 7 * DAY } else { DAY },
        Some("NOT_YET_RELEASED" | "HIATUS" | "CANCELLED") => DAY,
        _ => 6 * HOUR,
    };
    until(airing_at(media), at, most)
}

/// At least about three months before `at`.
fn ended_long_ago(media: &Value, at: i64) -> bool {
    let part = |name: &str| media["endDate"][name].as_i64();
    let Some(year) = part("year") else { return false };
    let months = |year: i64, month: i64| year * 12 + month;
    let Ok(now) = jiff::Timestamp::from_millisecond(at).map(|t| jiff::tz::TimeZone::UTC.to_datetime(t)) else { return false };
    let now = months(now.year().into(), now.month().into());
    now - months(year, part("month").unwrap_or(12)) > 3
}

pub(super) fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Where the viewer stands with their anime, as `mediaListEntry` has it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Own {
    /// When the whole list was asked for, 0 for never.
    at: i64,
    /// By anime, as of then.
    entries: HashMap<u64, Value>,
    /// What was changed from here since, with when.
    changes: HashMap<u64, (i64, Value)>,
    /// Entries deleted from here, by their own id, which is never used again.
    deleted: Vec<u64>,
    /// The last time something was changed or deleted from here.
    #[serde(default)]
    changed: i64,
}

/// Deleted entries remembered. Older ones are long gone from the answers.
const DELETED: usize = 500;

impl Own {
    /// What is known of `media` that an answer asked for at `at` can't know.
    fn since(&self, media: u64, at: i64) -> Option<Value> {
        match self.changes.get(&media) {
            Some((changed, entry)) if *changed >= at => Some(entry.clone()),
            _ if self.at > at => Some(self.entries.get(&media).cloned().unwrap_or(Value::Null)),
            _ => None,
        }
    }

    /// Brings every `mediaListEntry` in `v` up to date.
    fn apply(&self, v: &mut Value, at: i64) {
        match v {
            Value::Array(items) => items.iter_mut().for_each(|v| self.apply(v, at)),
            Value::Object(o) => {
                if let Some(id) = o.get("id").and_then(Value::as_u64)
                    && let Some(entry) = o.get_mut("mediaListEntry")
                {
                    if let Some(known) = self.since(id, at) {
                        *entry = known;
                    }
                    if entry["id"].as_u64().is_some_and(|id| self.deleted.contains(&id)) {
                        *entry = Value::Null;
                    }
                }
                o.values_mut().for_each(|v| self.apply(v, at));
            }
            _ => {}
        }
    }

    /// The same for the viewer's own list, asked for at `at`. What was added
    /// since isn't in it: only AniList has all that a list shows of it.
    fn apply_to_list(&self, data: &mut Value, at: i64) {
        let lists = data.pointer_mut("/MediaListCollection/lists").and_then(Value::as_array_mut);
        for entries in lists.into_iter().flatten().filter_map(|l| l["entries"].as_array_mut()) {
            entries.retain_mut(|e| {
                if e["id"].as_u64().is_some_and(|id| self.deleted.contains(&id)) {
                    return false;
                }
                let known = e.pointer("/media/id").and_then(Value::as_u64).and_then(|id| self.since(id, at));
                match (known, e.as_object_mut()) {
                    (Some(Value::Object(known)), Some(e)) => e.extend(known),
                    (Some(_), _) => return false,
                    _ => {}
                }
                true
            });
        }
    }

    /// The whole list was read, asked for at `at`.
    fn read(&mut self, data: &Value, at: i64) {
        if at < self.at {
            return;
        }
        let lists = data.pointer("/MediaListCollection/lists").and_then(Value::as_array);
        let entries = lists.into_iter().flatten().filter_map(|l| l["entries"].as_array()).flatten();
        self.entries = entries.filter_map(|e| Some((e.pointer("/media/id").or(e.get("mediaId"))?.as_u64()?, standing(e)))).collect();
        self.at = at;
        self.changes.retain(|_, (changed, _)| *changed >= at);
    }
}

fn standing(e: &Value) -> Value {
    json!({ "id": e["id"], "status": e["status"], "progress": e["progress"], "score": e["score"] })
}

struct State {
    /// Signed out: answers still on their way aren't kept.
    closed: bool,
    /// `None` until it was read from the shelf.
    own: Option<Own>,
    /// By [`Refresh`]: only answers asked for after it count.
    refreshed: [i64; 3],
}

/// The answers kept for one sign-in.
pub(super) struct Saved {
    shelf: Arc<dyn Shelf>,
    prefix: String,
    /// What the keys of its kind start with.
    any: &'static str,
    state: Mutex<State>,
    /// Held while the list is read for its standings, so it is read once.
    pub reading: tokio::sync::Mutex<()>,
}

impl Saved {
    /// What was kept for another sign-in goes.
    pub fn new(shelf: Arc<dyn Shelf>, token: Option<&str>) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let (prefix, any) = match token {
            Some(token) => {
                let mut h = DefaultHasher::new();
                token.hash(&mut h);
                (format!("{PREFIX}{:016x}:", h.finish()), ANY)
            }
            None => (PUBLIC_PREFIX.to_owned(), PUBLIC_ANY),
        };
        shelf.clear(any, Some(&prefix));
        let state = State { closed: false, own: None, refreshed: [0; 3] };
        Saved { shelf, prefix, any, state: Mutex::new(state), reading: tokio::sync::Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    fn with_own<T>(&self, s: &mut State, f: impl FnOnce(&mut Own) -> T) -> T {
        let own = s.own.get_or_insert_with(|| {
            let bytes = self.shelf.get(&self.key("own"));
            bytes.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
        });
        f(own)
    }

    fn keep_own(&self, s: &State) {
        if let Some(bytes) = s.own.as_ref().filter(|_| !s.closed).and_then(|o| serde_json::to_vec(o).ok()) {
            self.shelf.put(&self.key("own"), &bytes);
        }
    }

    /// The answer kept under `key` and when it was asked for.
    fn get(&self, key: &str) -> Option<(i64, Value)> {
        let bytes = self.shelf.get(&self.key(key))?;
        let (at, data) = bytes.split_first_chunk::<8>()?;
        Some((i64::from_le_bytes(*at), serde_json::from_slice(data).ok()?))
    }

    /// The same if it is still good, or whatever its age with `any`. The
    /// viewer's standings in it are up to date.
    pub fn answer(&self, kind: Kind, key: &str, any: bool) -> Option<Value> {
        let (at, mut data) = self.get(key)?;
        let mut s = self.state();
        if !any {
            let refreshed = [Refresh::Own, Refresh::Airing, Refresh::Discover].into_iter().filter(|r| kind.is_in(*r)).map(|r| s.refreshed[r as usize]).max();
            let age = now() - at;
            // One from the future: the clock was put back.
            if age < 0 || age >= kind.good_for(&data, at) || refreshed.is_some_and(|r| r >= at) {
                return None;
            }
        }
        if kind.has_standing() {
            self.with_own(&mut s, |own| own.apply(&mut data, at));
        }
        if kind == Kind::List {
            let good = self.with_own(&mut s, |own| {
                own.apply_to_list(&mut data, at);
                any || own.changed < at
            });
            return good.then_some(data);
        }
        Some(data)
    }

    /// Whether the viewer's list was read lately, and since it may have
    /// changed elsewhere.
    pub fn knows_standings(&self) -> bool {
        let mut s = self.state();
        let refreshed = s.refreshed[Refresh::Own as usize];
        let at = self.with_own(&mut s, |own| own.at);
        at > refreshed && (0..STANDING).contains(&(now() - at))
    }

    /// Keeps `data`, asked for at `at`, and brings its standings up to date.
    pub fn keep(&self, kind: Kind, key: &str, at: i64, data: &mut Value) {
        let mut s = self.state();
        let own_list = matches!(kind, Kind::List | Kind::Followed);
        // One asked for before a change may not have it.
        let changed = own_list && self.with_own(&mut s, |own| own.changed >= at);
        if !(s.closed || changed)
            && let Ok(json) = serde_json::to_vec(data)
        {
            let bytes = [&at.to_le_bytes()[..], &json].concat();
            self.shelf.put(&self.key(key), &bytes);
        }
        if kind == Kind::List {
            self.read_own(&mut s, at, data);
        }
        if kind.has_standing() {
            self.with_own(&mut s, |own| own.apply(data, at));
        }
    }

    fn read_own(&self, s: &mut State, at: i64, data: &Value) {
        self.with_own(s, |own| own.read(data, at));
        self.keep_own(s);
    }

    /// The viewer's standings with every anime on their list.
    pub fn standings(&self, at: i64, data: &Value) {
        self.read_own(&mut self.state(), at, data);
    }

    fn change(&self, f: impl FnOnce(&mut Own, i64)) {
        let mut s = self.state();
        let at = now();
        self.with_own(&mut s, |own| {
            own.changed = at;
            f(own, at);
        });
        self.keep_own(&s);
        self.shelf.remove(&self.key(FOLLOWED));
    }

    pub fn saved(&self, media: u64, entry: Value) {
        self.change(|own, at| {
            own.changes.insert(media, (at, entry));
        });
    }

    pub fn deleted(&self, entry: u64) {
        self.change(|own, _| {
            own.deleted.push(entry);
            let over = own.deleted.len().saturating_sub(DELETED);
            own.deleted.drain(..over);
        });
    }

    pub fn refresh(&self, what: Refresh) {
        self.state().refreshed[what as usize] = now();
    }

    fn close(&self) {
        let mut s = self.state();
        s.closed = true;
        s.own = Some(Own::default());
        self.shelf.clear(self.any, None);
    }
}

pub(super) const LIST: &str = "list";
pub(super) const FOLLOWED: &str = "followed";
const VIEWER: &str = "viewer";

/// Only what [`Own`] goes by, for the whole list.
const STANDINGS_QUERY: &str = "query ($userId: Int) { \
MediaListCollection(userId: $userId, type: ANIME) { lists { entries { id mediaId status progress score(format: POINT_100) } } } }";

impl Client {
    /// Keeps answers on `shelf` from now on, for as long as this token is
    /// signed in. What is on it from another one is removed.
    pub fn saving_on(mut self, shelf: Arc<dyn Shelf>) -> Self {
        self.saved = Some(Arc::new(Saved::new(shelf, self.token.as_deref())));
        self
    }

    /// Signed out: everything kept is removed, and nothing is kept any more.
    pub fn forget_saved(&self) {
        if let Some(s) = &self.saved {
            s.close();
        }
        if let Some(list) = self.own_mal() {
            list.close();
        }
    }

    /// What is asked for next comes from AniList, whatever was kept.
    pub fn refresh(&self, what: Refresh) {
        if let Some(s) = &self.saved {
            s.refresh(what);
        }
        if what == Refresh::Own
            && let Some(list) = &self.mal
        {
            list.refresh();
        }
    }

    /// The same client, but it never asks AniList: it has what was kept,
    /// however old, and otherwise an error. To show something at once while
    /// the real answer is on its way.
    pub fn last_known(&self) -> Self {
        Client { offline: true, ..self.clone() }
    }

    /// The answer kept under `key`, if it is still good. The viewer's own
    /// standings are asked for first when they are due.
    pub(super) async fn kept(&self, kind: Kind, key: &str) -> Result<Option<Value>> {
        let Some(saved) = &self.saved else { return Ok(None) };
        if self.offline {
            return Ok(saved.answer(kind, key, true));
        }
        let Some(data) = saved.answer(kind, key, false) else { return Ok(None) };
        if self.token.is_none() || !kind.has_standing() || saved.knows_standings() {
            return Ok(Some(data));
        }
        {
            let _one = saved.reading.lock().await;
            if !saved.knows_standings() {
                let user = self.viewer().await?.id;
                let at = now();
                let list: Value = self.graphql(STANDINGS_QUERY, json!({ "userId": user })).await?;
                saved.standings(at, &list);
            }
        }
        Ok(saved.answer(kind, key, false))
    }

    /// Keeps `data`, asked for at `at`, for next time.
    pub(super) fn keep(&self, kind: Kind, key: &str, at: i64, data: &mut Value) {
        if let Some(s) = &self.saved {
            s.keep(kind, key, at, data);
        }
    }

    /// The kept answer under `key`, or else AniList's, which is kept.
    pub(super) async fn ask(&self, kind: Kind, key: &str, query: &str, variables: Value) -> Result<Value> {
        if let Some(data) = self.kept(kind, key).await? {
            return Ok(data);
        }
        let at = now();
        let mut data: Value = self.graphql(query, variables).await?;
        self.keep(kind, key, at, &mut data);
        Ok(data)
    }

    /// The viewer as last seen.
    pub(super) fn last_viewer(&self) -> Option<super::Viewer> {
        let (_, v) = self.saved.as_ref()?.get(VIEWER)?;
        serde_json::from_value(v).ok()
    }

    pub(super) fn keep_viewer(&self, v: &super::Viewer) {
        self.keep(Kind::Ids { all: true }, VIEWER, now(), &mut json!({ "id": v.id, "name": v.name }));
    }

    /// Notes the outcome of a change to the viewer's list.
    pub(super) fn sent(&self, r: Result<MediaListEntry>) -> Result<MediaListEntry> {
        match &r {
            Ok(e) => self.entry_saved(e),
            Err(e) => self.may_have_changed(e),
        }
        r
    }

    pub(super) fn entry_saved(&self, e: &MediaListEntry) {
        if let Some(s) = &self.saved {
            s.saved(e.media_id, json!({ "id": e.id, "status": e.status, "progress": e.progress, "score": e.score }));
        }
    }

    /// A change failed with `e`, but it may have arrived all the same.
    pub(super) fn may_have_changed(&self, e: &Error) {
        if e.is_retryable() && !matches!(e, Error::RateLimited { .. }) || matches!(e, Error::Decode(_)) {
            self.refresh(Refresh::Own);
        }
    }

    pub(super) fn entry_deleted(&self, entry: u64) {
        if let Some(s) = &self.saved {
            s.deleted(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_episode_is_asked_again_once_it_aired() {
        let media = json!({ "nextAiringEpisode": { "episode": 8, "airingAt": 600 } });
        let good_for = |data: Value| Kind::NextEpisodes.good_for(&data, 300_000);
        assert_eq!(good_for(json!({ "Media": media })), 5 * MINUTE);
        assert_eq!(good_for(json!({ "Page": { "media": [media] } })), 5 * MINUTE);
        assert_eq!(good_for(json!({ "Media": null })), HOUR);
    }
}
