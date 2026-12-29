//! The services, and what waits in the queue for them.

use super::*;

/// A service that is told what was watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Simkl,
    AniList,
    MyAnimeList,
}

impl Service {
    pub const ALL: [Service; 3] = [Service::Simkl, Service::AniList, Service::MyAnimeList];
    /// Those with a list of anime alone, an entry for every season. The first
    /// one that has a title is the one shown.
    pub const ANIME: [Service; 2] = [Service::AniList, Service::MyAnimeList];

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Service::Simkl => store::SERVICE_SIMKL,
            Service::AniList => store::SERVICE_ANILIST,
            Service::MyAnimeList => store::SERVICE_MAL,
        }
    }

    pub(super) fn parse(s: &str) -> Option<Self> {
        match s {
            store::SERVICE_SIMKL => Some(Service::Simkl),
            store::SERVICE_ANILIST => Some(Service::AniList),
            store::SERVICE_MAL => Some(Service::MyAnimeList),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::Simkl => "Simkl",
            Service::AniList => "AniList",
            Service::MyAnimeList => "MyAnimeList",
        }
    }

    pub(super) fn token_key(self) -> &'static str {
        match self {
            Service::Simkl => SIMKL_TOKEN,
            Service::AniList => ANILIST_TOKEN,
            Service::MyAnimeList => MAL_TOKEN,
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Service::Simkl => 0,
            Service::AniList => 1,
            Service::MyAnimeList => 2,
        }
    }
}

/// Queue dedupe key: one entry per service and Jellyfin item.
pub(super) fn dedupe_key(service: Service, item_id: &str) -> String {
    format!("{}:{item_id}", service.as_str())
}

/// Queue "service" of episodes finished while Jellyfin couldn't be reached
/// (offline, or the server is down). Matching an episode to Simkl and
/// AniList needs its series from Jellyfin, so these wait in the queue as
/// [`LaterJob`]s and become ordinary jobs once the server answers.
pub(super) const SERVICE_LATER: &str = "later";

/// How long the [`LaterJob`] that [`on_finished`] saves first waits before
/// the worker may pick it up (by then `on_finished` has normally resolved
/// it itself).
pub(super) const LATER_GRACE_SECS: i64 = 120;

/// [`on_finished`] resolved its item: drops the [`LaterJob`] it saved first.
pub(super) fn done_with_later(store: &store::Store, key: &str) -> store::Result<()> {
    // `None`: the worker got to it first.
    if let Some(entry) = store.pending_by_key(key)? {
        store.mark_done(entry.id)?;
    }
    Ok(())
}

pub(super) fn later_key(item_id: &str) -> String {
    format!("{SERVICE_LATER}:{item_id}")
}

/// What an item's queue keys are made from. The queue drops a key sent in
/// the last 24 hours, so watching something again as part of a rewatch gets
/// its own.
pub(super) fn watch_id(item_id: &str, rewatch: Option<Seen>) -> String {
    match rewatch {
        Some(r) => format!("{item_id}@{}", r.started),
        None => item_id.to_owned(),
    }
}

/// Queue payload for Simkl.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct SimklJob {
    pub(super) item_id: String,
    /// "Frieren S1E5" or "Movie (2020)", for messages.
    pub(super) label: String,
    pub(super) media: MediaRef,
    /// The rewatch it belongs to, if Simkl is to keep that apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) rewatch: Option<Seen>,
}

impl SimklJob {
    /// The rewatch and the title, which Simkl has an id for together.
    pub(super) fn rewatched(&self) -> Option<(i64, String)> {
        let ids = serde_json::to_string(&self.media.ids).ok()?;
        Some((self.rewatch?.started, ids))
    }
}

/// Store key of [`SimklRewatches`].
pub(super) const SIMKL_REWATCHES: &str = "simkl.rewatches";
/// The latest rewatches to keep. A forgotten one goes on too, as long as it
/// is the one under way on Simkl.
const SIMKL_REWATCHES_MAX: usize = 200;

/// Simkl's ids of the rewatches started here, by [`SimklJob::rewatched`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct SimklRewatches(Vec<((i64, String), u64)>);

impl SimklRewatches {
    pub(super) fn id(&self, of: &(i64, String)) -> Option<u64> {
        self.0.iter().find(|(k, _)| k == of).map(|(_, id)| *id)
    }

    pub(super) fn keep(&mut self, of: (i64, String), id: u64) {
        self.0.retain(|(k, _)| *k != of);
        self.0.push((of, id));
        let over = self.0.len().saturating_sub(SIMKL_REWATCHES_MAX);
        self.0.drain(..over);
    }
}

/// Queue payload for AniList or MyAnimeList, already resolved to an AniList
/// entry: MyAnimeList's is found by that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct AniListJob {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) media_id: u64,
    /// `true`: mark the entry completed (movies).
    pub(super) movie: bool,
    /// Episode number within the AniList entry (episodes only).
    #[serde(default)]
    pub(super) episode: u32,
    /// The file also holds the entry's first episode.
    #[serde(default)]
    pub(super) first: bool,
    /// Unix seconds; `None` in updates saved by older versions.
    #[serde(default)]
    pub(super) watched_at: Option<i64>,
    /// Watched as part of a rewatch.
    #[serde(default)]
    pub(super) rewatch: Option<Seen>,
}

impl AniListJob {
    /// The day it was watched, here.
    fn day(&self) -> Option<FuzzyDate> {
        let (year, month, day) = crate::dates::parts(crate::dates::at(self.watched_at?)?.date());
        Some(FuzzyDate { year: Some(year), month: Some(month), day: Some(day) })
    }
}

/// Whether the file of `item`, whose last episode is `last` in its AniList
/// entry, also holds the entry's first.
pub(super) fn holds_first(item: &Item, last: u32) -> bool {
    episode_span(item).is_some_and(|(from, to)| last <= to - from + 1)
}

/// The watched updates of an entry of `s` that wait besides `sending`, e.g.
/// after a failed try. Not those of a rewatch.
pub(super) fn waiting_watched(store: &store::Store, s: Service, media_id: u64, sending: &[Entry]) -> Vec<AniListJob> {
    let pending = store.pending(usize::MAX).unwrap_or_else(|e| {
        log::warn!("couldn't read the sync queue: {e}");
        Vec::new()
    });
    let others = pending.iter().filter(|p| p.service == s.as_str());
    let others = others.filter(|p| p.payload.get("rate").is_none() && sending.iter().all(|e| e.it.id != p.id));
    others.filter_map(|p| p.payload_as().ok()).filter(|j: &AniListJob| j.media_id == media_id && j.rewatch.is_none()).collect()
}

/// Sends what was watched of one entry, not as part of a rewatch. `waiting`:
/// see [`waiting_watched`]; its first episode still says when it was begun.
pub(super) async fn send_watched(client: &anilist::Client, jobs: &[AniListJob], waiting: &[AniListJob]) -> trackers::Result<SaveOutcome> {
    let Some(job) = jobs.first() else { return Err(trackers::Error::InvalidInput("nothing watched".into())) };
    let at = jobs.iter().filter_map(|j| j.watched_at).min();
    if job.movie {
        return client.mark_movie_completed(job.media_id, WatchedDays { first: job.day(), last: job.day(), at }).await;
    }
    let episodes: Vec<_> = jobs.iter().map(|j| (j.episode, j.day())).collect();
    let first = jobs.iter().chain(waiting).filter(|j| j.first).filter_map(AniListJob::day).min();
    client.set_furthest(job.media_id, &episodes, WatchedDays { first, last: None, at }).await
}

/// Store key of the [`RewatchMarks`] of `s`, or for Simkl of its own.
pub(super) fn rewatches_key(s: Service) -> &'static str {
    match s {
        Service::Simkl => SIMKL_REWATCHES,
        Service::AniList => "anilist.rewatches",
        Service::MyAnimeList => "mal.rewatches",
    }
}

/// How far the latest rewatch of each AniList entry (by media id) has got.
/// Only its first update reopens a completed entry, and one sent late or
/// twice neither reopens it nor counts again.
pub(super) type RewatchMarks = HashMap<u64, RewatchMark>;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct RewatchMark {
    /// The rewatch, by when it was started (unix seconds).
    pub(super) started: i64,
    /// The entry's rewatch count before it.
    pub(super) repeat: u32,
    /// The entry was opened again for it.
    pub(super) begun: bool,
    /// The service has the entry as completed again.
    pub(super) done: bool,
}

/// Queue payload for [`SERVICE_LATER`]: the finished item itself, and the
/// services that were on when it finished.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct LaterJob {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) item: Item,
    pub(super) simkl: bool,
    pub(super) anilist: bool,
    #[serde(default)]
    pub(super) mal: bool,
    /// When playback finished (unix seconds), so Simkl gets the real watch
    /// time even when the entry is sent much later. Older entries lack it;
    /// their queue row's creation time is used instead.
    #[serde(default)]
    pub(super) finished_at: Option<i64>,
    /// It was in the queue of AniList or MyAnimeList before (see [`resend`]):
    /// it goes there
    /// even if automatic updates or its library were turned off since.
    #[serde(default)]
    pub(super) accepted: bool,
    /// As [`AniListJob::rewatch`].
    #[serde(default)]
    pub(super) rewatch: Option<Seen>,
    /// The Jellyfin account it was watched with: (server id, user id).
    /// Older entries lack it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) account: Option<(String, String)>,
    /// Since when it waits for that account to be signed in again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) away_since: Option<i64>,
}

impl LaterJob {
    /// Its queue key. One for a single service has its own, so an update
    /// that waits for one tracker to be signed in and a later viewing for
    /// the other don't get in each other's way.
    pub(super) fn key(&self) -> String {
        let id = watch_id(&self.item_id, self.rewatch);
        match self.services().only() {
            Some(s) => later_key(&dedupe_key(s, &id)),
            None => later_key(&id),
        }
    }
}

/// `s` was disconnected: what waits for it isn't sent any more, and the next
/// account connected hasn't heard of what was.
pub(super) fn forget_updates(store: &store::Store, s: Service) -> store::Result<()> {
    store.clear_pending(s.as_str())?;
    store.allow_again(s.as_str(), |_| true)
}

/// `s` was disconnected: what waits for Jellyfin isn't sent to it any more,
/// nor to the next account connected.
pub(super) fn drop_later(store: &store::Store, s: Service) -> store::Result<()> {
    let wants = |p: &serde_json::Value, s: Service| p[s.as_str()] == true;
    store.revise(
        SERVICE_LATER,
        |p| wants(p, s),
        |old| {
            let mut p = old.payload.clone();
            p[s.as_str()] = false.into();
            // The row is made anew, and with it the time it falls back to.
            if p["finished_at"].is_null() {
                p["finished_at"] = old.created_at.into();
            }
            let left = Service::ALL.into_iter().any(|s| wants(&p, s));
            left.then(|| store::Revised { service: old.service.clone(), dedupe_key: old.dedupe_key.clone(), payload: p }).into_iter().collect()
        },
    )
}

impl LaterJob {
    /// The services it is for.
    pub(super) fn services(&self) -> Services {
        Services { simkl: self.simkl, anilist: self.anilist, mal: self.mal }
    }

    /// The same for `on`.
    pub(super) fn with(self, on: Services) -> Self {
        LaterJob { simkl: on.simkl, anilist: on.anilist, mal: on.mal, ..self }
    }

    /// The services that get it only if Settings still says so.
    pub(super) fn follows_settings(&self) -> Services {
        if self.accepted { Services { simkl: self.simkl, ..Services::NONE } } else { self.services() }
    }

    /// The services that get it whatever Settings says.
    pub(super) fn goes_anyway(&self) -> Services {
        if self.accepted { Services { simkl: false, ..self.services() } } else { Services::NONE }
    }
}
