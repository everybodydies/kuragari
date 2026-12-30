//! Rating a title on the connected services.

use super::*;
use crate::lists::EntryId;

/// A Simkl rating to send: the title and its ids, and the score (0 clears it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct SimklRate {
    pub(super) show: bool,
    pub(super) title: String,
    #[serde(default)]
    pub(super) year: Option<u32>,
    pub(super) ids: Ids,
    pub(super) rating: u8,
}

/// A score to send to AniList or MyAnimeList, 1 to 100 (0 clears it). `status_if_new`
/// files the entry when it isn't on the list yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct AniListRate {
    pub(super) media_id: u64,
    pub(super) score: u8,
    pub(super) status_if_new: ListStatus,
    /// Of a season: the last episode watched, counted in the entry. A new
    /// one is completed only if that is its last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) watched_to: Option<u32>,
    /// The season, when it was rated without knowing whether all of it is
    /// watched. If this adds the entry, a [`SeasonCheck`] follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) unsure: Option<UnsureSeason>,
}

/// A season rated while Jellyfin couldn't say whether all of it is watched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsureSeason {
    /// Whose episodes: (server id, user id).
    pub(super) account: (String, String),
    pub(super) series_id: String,
    pub(super) season_id: String,
    /// Tells its episodes from specials listed among them.
    pub(super) number: Option<i32>,
}

/// How far a season being rated has been watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Season {
    /// Every episode there is, by their numbers in the library. A new
    /// AniList entry is filed as completed if it has no more.
    Done { first: u32, last: u32 },
    Going,
    Unsure(UnsureSeason),
}

impl Season {
    /// By the server's list of its episodes.
    pub fn of(episodes: &[Item]) -> Season {
        if episodes.is_empty() || !episodes.iter().all(Item::played) {
            return Season::Going;
        }
        let Some(first) = Season::first_of(episodes) else { return Season::Going };
        let last = episodes.iter().filter(|e| e.parent_index_number == first.parent_index_number).max_by_key(|e| last_episode(e));
        Season::through(first, last.unwrap_or(first))
    }

    /// A season's first numbered episode, not one of the specials that may be
    /// listed among them.
    pub fn first_of(episodes: &[Item]) -> Option<&Item> {
        episodes.iter().filter(|e| episode_span(e).is_some()).min_by_key(|e| (e.parent_index_number == Some(0), e.index_number))
    }

    /// Watched from `first` to `last`.
    pub fn through(first: &Item, last: &Item) -> Season {
        match (episode_span(first), last_episode(last)) {
            (Some((first, _)), Some(last)) => Season::Done { first, last },
            _ => Season::Going,
        }
    }

    /// The last episode watched, counted in an entry matched by hand.
    pub(super) fn end_in(&self, pick: &match_fixes::Pick) -> Option<u32> {
        let Season::Done { first, last } = *self else { return None };
        (first..=last).rev().find_map(|n| pick.episode(n))
    }

    /// The same for the entry that has library episode `number` as `episode`.
    pub(super) fn end_from(&self, number: u32, episode: u32) -> Option<u32> {
        let Season::Done { last, .. } = *self else { return None };
        Some(episode + last.checked_sub(number)?)
    }

    /// When the server can't list them; `known` is one of them.
    pub fn unknown(app: &Arc<impl Host>, series_id: &str, season_id: &str, known: &Item) -> Season {
        let Some(account) = account(app) else { return Season::Going };
        Season::Unsure(UnsureSeason {
            account,
            series_id: series_id.to_owned(),
            season_id: season_id.to_owned(),
            number: known.parent_index_number,
        })
    }
}

/// Queue payload for [`SERVICE_LATER`]: a rating added `media_id` to the
/// list as watching. Once Jellyfin answers and says the season is watched,
/// a [`CompleteJob`] finishes it. The `season` key tells it from a
/// [`LaterJob`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct SeasonCheck {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) media_id: u64,
    pub(super) season: UnsureSeason,
    /// The entry is the one on MyAnimeList.
    #[serde(default)]
    pub(super) mal: bool,
}

impl SeasonCheck {
    pub(super) fn service(&self) -> Service {
        if self.mal { Service::MyAnimeList } else { Service::AniList }
    }

    fn key(s: Service, media_id: u64) -> String {
        later_key(&match s {
            Service::MyAnimeList => format!("season:mal:{media_id}"),
            _ => format!("season:{media_id}"),
        })
    }
}

/// Queue payload for AniList or MyAnimeList: complete an entry that a rating added as
/// watching, if `complete` episodes cover it. The `complete` key tells it
/// from the other updates in the queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct CompleteJob {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) media_id: u64,
    /// Episodes watched, from the entry's first on.
    pub(super) complete: u32,
    /// The season's number.
    pub(super) number: Option<i32>,
}

/// How many of `episodes` follow on without a gap, from number `first` on.
pub(super) fn watched_run(episodes: &[Item], first: u32) -> u32 {
    let mut spans: Vec<(u32, u32)> = episodes.iter().filter_map(episode_span).collect();
    spans.sort();
    let next = spans.into_iter().fold(first, |next, (from, to)| if from <= next { next.max(to + 1) } else { next });
    next - first
}

/// The entry a rating added isn't this season's after all: leave it be.
/// Another season of the show may still go by it.
pub(super) fn drop_completion(store: &store::Store, c: &Corrected) -> store::Result<()> {
    let Some(before) = c.before else { return Ok(()) };
    let ours = |number: Option<i32>| c.season.is_none() || positive(number).unwrap_or(1) == c.season.unwrap_or(1);
    for it in store.pending(usize::MAX)? {
        let (title, media_id, number) = if it.payload.get("complete").is_some() {
            let Ok(j) = it.payload_as::<CompleteJob>() else { continue };
            (j.item_id, j.media_id, j.number)
        } else if it.payload.get("season").is_some() {
            let Ok(j) = it.payload_as::<SeasonCheck>() else { continue };
            (j.item_id, j.media_id, j.season.number)
        } else {
            continue;
        };
        if title == c.title.id && media_id == before && ours(number) {
            store.mark_done(it.id)?;
        }
    }
    Ok(())
}

/// Another account on `s` may be connected before Jellyfin answers.
pub(super) fn drop_season_checks(store: &store::Store, s: Service) {
    let waiting = store.due_for(SERVICE_LATER, i64::MAX, usize::MAX).unwrap_or_default();
    let ours = |it: &&store::PendingUpdate| it.payload.get("season").is_some() && it.payload_as::<SeasonCheck>().is_ok_and(|c| c.service() == s);
    for it in waiting.iter().filter(ours) {
        if let Err(e) = store.mark_done(it.id) {
            log::warn!("couldn't drop the check of a rated season: {e}");
        }
    }
}

/// Queue payload of a rating. The `rate` key tells it apart from watched
/// updates in the same service's queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct RateJob<R> {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) rate: R,
}

/// One rating per title and service: a newer one replaces a waiting one.
/// A match corrected by hand (`ids.simkl`) is another title.
pub(super) fn simkl_rate_key(item_id: &str, ids: &Ids) -> String {
    let key = format!("{}:rate:{item_id}", store::SERVICE_SIMKL);
    ids.simkl.map_or(key.clone(), |id| format!("{key}#m{id}"))
}

pub(super) fn anilist_rate_key(s: Service, media_id: u64) -> String {
    format!("{}:rate:{media_id}", s.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum RateDest {
    Simkl(SimklRate),
    /// `on`: AniList, or MyAnimeList for its entry of the same anime.
    AniList { on: Service, media_id: u64, status_if_new: ListStatus, watched_to: Option<u32>, unsure: Option<UnsureSeason> },
}

/// Where a rating of the open title can go, and what it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct RatingTarget {
    pub service: &'static str,
    /// "Whole show", "Season 2 · Frieren 2nd Season", or "" for a film.
    pub scope: String,
    /// 1 to 100 when rated (Simkl's 1 to 10 times ten).
    pub current: Option<u8>,
    /// `current` is queued and not sent yet.
    pub waiting: bool,
    /// The tracker answered just now. Otherwise a missing `current` may
    /// just mean it couldn't be asked.
    pub(super) known: bool,
    pub(super) dest: RateDest,
    /// The entry stands for one season of a show.
    pub(super) seasonal: bool,
}

impl RatingTarget {
    /// Whether it goes to one of these services.
    pub fn is_among(&self, on: Services) -> bool {
        match self.dest {
            RateDest::Simkl(_) => on.simkl,
            RateDest::AniList { on: s, .. } => on.has(s),
        }
    }

    /// The AniList id of the anime it rates, and where: on AniList or on
    /// MyAnimeList.
    pub fn anilist_media(&self) -> Option<(Service, u64)> {
        match self.dest {
            RateDest::AniList { on, media_id, .. } => Some((on, media_id)),
            RateDest::Simkl(_) => None,
        }
    }

    /// The Simkl title it rates, if it is Simkl's and the id is known.
    pub fn simkl_title(&self) -> Option<u64> {
        match &self.dest {
            RateDest::Simkl(rate) => rate.ids.simkl,
            RateDest::AniList { .. } => None,
        }
    }

    /// It rates a film on Simkl, which numbers those apart from the shows.
    pub fn is_simkl_film(&self) -> bool {
        matches!(&self.dest, RateDest::Simkl(rate) if !rate.show)
    }

    /// `score` as the service keeps it: whole tens everywhere but on AniList.
    pub fn keeps(&self, score: u8) -> u8 {
        match self.dest {
            RateDest::AniList { on: Service::AniList, .. } => score,
            _ => to_ten(score) * 10,
        }
    }

    /// `score` (`None`: clear) was given to it and waits to be sent.
    pub fn rated(&mut self, score: Option<u8>) {
        self.current = score.map(|s| self.keeps(s));
        self.waiting = true;
    }

    /// Whether it rates what the tracker pill for `entry` of `service` is
    /// about, on the page of `item_id`.
    pub fn is_pill(&self, item_id: &str, service: &str, entry: &str) -> bool {
        match &self.dest {
            _ if service != self.service || entry.is_empty() => false,
            RateDest::AniList { on, media_id, .. } => entry == ListTitle::anime(*on, *media_id).page_id(),
            RateDest::Simkl(rate) => match rate.ids.simkl {
                Some(id) => simkl_id(entry).is_some_and(|e| e.1 == id),
                // By the show's ids: its one entry, unless seasons have their own.
                None => !match_fixes::with(|f| f.simkl_by_season(item_id)),
            },
        }
    }

    /// One of a season on `on`, for the tests of what goes by them.
    #[cfg(test)]
    pub(crate) fn made_up(on: Service) -> Self {
        let dest = match on {
            Service::Simkl => RateDest::Simkl(SimklRate { show: true, title: "Show".into(), year: None, ids: Ids::default(), rating: 0 }),
            on => RateDest::AniList { on, media_id: 7, status_if_new: ListStatus::Current, watched_to: None, unsure: None },
        };
        RatingTarget { service: on.name(), scope: String::new(), current: None, waiting: false, known: true, dest, seasonal: on != Service::Simkl }
    }

    /// Whether another season is rated elsewhere.
    pub fn one_season(&self) -> bool {
        self.seasonal
    }

    /// Certain to have no score yet.
    pub fn unrated(&self) -> bool {
        self.known && self.current.is_none()
    }

    /// The list editor gave `title` a new score on Simkl. False when this
    /// rates something else.
    pub fn simkl_scored(&mut self, app: &Arc<impl Host>, item_id: &str, title: &SimklTitleRef, score: Option<u8>) -> bool {
        let RateDest::Simkl(rate) = &self.dest else { return false };
        if !title.is(!rate.show, &rate.ids, None) {
            return false;
        }
        keep_score(app.store(), &simkl_rate_key(item_id, &rate.ids), score);
        self.current = score;
        self.waiting = false;
        true
    }

    /// Takes over a score given to `item_id` since this was looked up.
    pub fn refresh(&mut self, app: &Arc<impl Host>, item_id: &str) {
        let key = match &self.dest {
            RateDest::Simkl(rate) => simkl_rate_key(item_id, &rate.ids),
            RateDest::AniList { on, media_id, .. } => anilist_rate_key(*on, *media_id),
        };
        if let Some(score) = queued_score(app, &key) {
            self.current = score;
            self.waiting = true;
        } else if let Some(score) = kept_score(app.store(), &key) {
            self.current = Some(score);
        }
    }

    /// Whether both rate the same entry, for targets of one title.
    pub fn same_place(&self, other: &RatingTarget) -> bool {
        match (&self.dest, &other.dest) {
            (RateDest::Simkl(a), RateDest::Simkl(b)) => a.ids == b.ids,
            (RateDest::AniList { on: s, media_id: a, .. }, RateDest::AniList { on: o, media_id: b, .. }) => (s, a) == (o, b),
            _ => false,
        }
    }
}

/// Another season was picked on the page of a show: until its entries are known,
/// none of the last one's can be rated. `button`: the page has a Rate button,
/// and the services can be asked. Returns whether it stays meanwhile, so that
/// it doesn't blink.
pub fn leave_season(targets: &mut Vec<RatingTarget>, button: bool) -> bool {
    // Without any, that is already so from the season picked before.
    let stays = button && (targets.is_empty() || targets.iter().any(|t| t.anilist_media().is_some()));
    targets.retain(|t| !t.one_season());
    stays
}

/// Whether a service that takes ratings is connected.
pub fn can_rate() -> bool {
    TRACKER.get().is_some_and(|t| Services::connected(t).any())
}

/// Whether the AniList entry of `ep` has episodes after it, aired or not.
/// `None`: not on AniList, out of reach, or it doesn't say how many.
pub async fn anilist_goes_on(app: &Arc<impl Host>, ep: &Item, series: &Item) -> Option<bool> {
    let t = TRACKER.get()?.clone();
    let first = t.first_anime();
    let c = t.anime_client(first)?;
    let jf = app.jf();
    let job = match anilist_fix(ep, Some(series)) {
        Some(choice) => anilist_from_fix(ep, &choice)?,
        None => automatic_anilist(app, &t, &mut Looked::default(), ep, Some(series), None, jf.as_ref()).await.ok()??,
    };
    let media = t.anilist_media(first, &c, job.media_id).await.map_err(|e| log::info!("anilist episodes of {}: {e}", series.name)).ok()?;
    match media.episodes {
        Some(n) => Some(job.episode < n),
        // No total yet: one on the schedule settles it, none doesn't (the
        // last one may just have aired).
        None => media.next_airing_episode.map(|_| true),
    }
}

/// Prefix of the cache keys of [`keep_score`].
pub(super) const SCORE_CACHE: &str = "rated:";

/// Remembers the score a tracker has under a rate key, for showing it while
/// the tracker can't be reached.
pub(super) fn keep_score(store: &store::Store, key: &str, score: Option<u8>) {
    if let Err(e) = store.cache_put(&format!("{SCORE_CACHE}{key}"), &[score.unwrap_or(0)]) {
        log::debug!("remember a rating: {e}");
    }
}

pub(super) fn kept_score(store: &store::Store, key: &str) -> Option<u8> {
    let (bytes, _) = store.cache_get_with_age(&format!("{SCORE_CACHE}{key}")).ok()??;
    bytes.first().copied().filter(|s| (1..=100).contains(s))
}

fn queued_score(app: &Arc<impl Host>, key: &str) -> Option<Option<u8>> {
    queued_score_in(app.store(), key)
}

/// A rating waiting in the queue under `key`, on the 100-point scale:
/// `Some(None)` clears it.
pub(super) fn queued_score_in(store: &store::Store, key: &str) -> Option<Option<u8>> {
    let p = store.pending_by_key(key).ok()??;
    let v = p.payload.get("rate")?;
    let n = match (v.get("rating"), v.get("score")) {
        (Some(r), _) => r.as_u64()?.saturating_mul(10),
        (None, Some(s)) => s.as_u64()?,
        _ => return None,
    };
    Some(u8::try_from(n).ok().filter(|n| (1..=100).contains(n)))
}

/// The score to show for a rate key: one waiting to be sent, else what the
/// tracker says (`None`: it didn't), else the last one seen.
pub(super) fn current_score(store: &store::Store, key: &str, says: Option<Option<u8>>) -> Option<u8> {
    queued_score_in(store, key).or(says).unwrap_or_else(|| kept_score(store, key))
}

/// The user's score of a title on Simkl, 1 to 100; `None` when Simkl doesn't
/// say. `simkl`: its id there, when known.
pub(super) async fn simkl_score(t: &Tracker, c: &simkl::Client, kind: simkl::LookupKind, simkl: Option<u64>, ids: &Ids) -> Option<Option<u8>> {
    let mut rated = t.simkl_rated(c, kind).await?.into_iter().find(|r| r.is(simkl, ids));
    // Simkl keeps anime films among the anime. Only its own id tells there:
    // a film and a show can have the same number elsewhere.
    if rated.is_none() && kind == simkl::LookupKind::Movie && simkl.is_some() {
        rated = t.simkl_rated(c, simkl::LookupKind::Show).await?.into_iter().find(|r| r.simkl == simkl);
    }
    Some(rated.and_then(|r| u8::try_from(r.rating * 10).ok()))
}

/// The user's score of an AniList entry, 1 to 100.
pub(super) fn anilist_score(media: &anilist::Media) -> Option<u8> {
    let score = media.media_list_entry.as_ref()?.score.filter(|s| *s > 0)?;
    u8::try_from(score.min(100)).ok()
}

/// Simkl's 1 to 10 for a 1 to 100 score: 83 is 8, 85 is 9, 4 is 1.
pub fn to_ten(score: u8) -> u8 {
    score.saturating_add(5).div_euclid(10).clamp(1, 10)
}

/// The same, with 0 for no score staying 0.
pub(crate) fn tens(score: u8) -> u8 {
    if score == 0 { 0 } else { to_ten(score) }
}

/// The AniList entry of one episode (a season's first) and how far `season`
/// was watched in it, like the queue resolves it: the episode's own ids, then the anime lists.
pub(super) async fn anilist_entry_of(app: &Arc<impl Host>, t: &Arc<Tracker>, ep: &Item, series: &Item, season: &Season) -> Option<(u64, Option<u32>)> {
    // Of a file with several episodes, the first one.
    let ep = &Item { index_number_end: None, ..ep.clone() };
    let place = |j: AniListJob| (j.media_id, last_episode(ep).and_then(|n| season.end_from(n, j.episode)));
    match anilist_fix(ep, Some(series)) {
        Some(Choice::Use(p)) => return Some((p.id, season.end_in(&p))),
        Some(Choice::Skip) => return None,
        None => {}
    }
    let jf = app.jf();
    match automatic_anilist(app, t, &mut Looked::default(), ep, Some(series), None, jf.as_ref()).await {
        Ok(job) => job.map(place),
        Err(e) => {
            log::info!("AniList entry of {}: {e}", series.name);
            None
        }
    }
}

/// The trackers a rating of `item` (a movie or series) can go to. For a
/// series, `season_first` is the first episode of the season picked on
/// the page: AniList keeps one entry per season, Simkl rates the show.
/// `season`: whether every episode of it is watched (files a new AniList
/// entry as completed rather than watching). A tracker that can't be
/// reached is still offered, with the last score seen: the rating waits.
pub async fn rating_targets(
    app: &Arc<impl Host>,
    item: &Item,
    season_first: Option<&Item>,
    season: Season,
) -> Vec<RatingTarget> {
    let Some(t) = TRACKER.get().cloned() else {
        return Vec::new();
    };
    let show = match item.kind {
        ItemKind::Movie => false,
        ItemKind::Series => true,
        _ => return Vec::new(),
    };
    film_seen(app, item).await;
    let on = left_with(app, &t, item, season_first).await;
    let simkl_task = async {
        let c = t.simkl().filter(|_| on.simkl)?;
        let kind = if show { simkl::LookupKind::Show } else { simkl::LookupKind::Movie };
        let season = season_first.and_then(|e| positive(e.parent_index_number));
        if show && season.is_none() && match_fixes::with(|f| f.simkl_by_season(&item.id)) {
            // Each season has its own entry, and which one this is isn't known.
            return None;
        }
        let (ids, fixed, season) = match simkl_title(item, season) {
            SimklTitle::Off => return None,
            SimklTitle::Auto(ids) => (ids, None, None),
            SimklTitle::Fixed { ids, title, season, .. } => (ids, Some(title), season),
        };
        if ids.is_empty() {
            return None;
        }
        let key = simkl_rate_key(&item.id, &ids);
        let rated = match t.simkl_watch(&c, kind, &ids).await {
            Ok(w) if w.found => simkl_score(&t, &c, kind, w.simkl, &ids).await,
            Ok(_) => return None,
            Err(e) => {
                log::info!("simkl lookup of {}: {e}", item.name);
                if !e.is_retryable() {
                    return None;
                }
                None
            }
        };
        let current = match rated {
            Some(score) => {
                keep_score(app.store(), &key, score);
                score
            }
            None => kept_score(app.store(), &key),
        };
        let queued = queued_score(app, &key);
        Some(RatingTarget {
            service: "Simkl",
            seasonal: season.is_some(),
            scope: match (season, &fixed) {
                (Some(n), Some(title)) => format!("{} · {title}", season_name(n)),
                _ if show => "Whole series".into(),
                _ => String::new(),
            },
            current: queued.unwrap_or(current),
            waiting: queued.is_some(),
            known: rated.is_some(),
            dest: RateDest::Simkl(SimklRate {
                show,
                year: if fixed.is_some() { None } else { year_of(item) },
                title: fixed.unwrap_or_else(|| item.name.clone()),
                ids,
                rating: 0,
            }),
        })
    };
    let on_service = async |s: Service, id: u64, watched_to: Option<u32>| {
        let c = t.anime_client(s)?;
        let media = match t.anilist_media(s, &c, id).await {
            Ok(m) => Some(m),
            Err(e) => {
                log::info!("{} lookup of {}: {e}", s.name(), item.name);
                if !e.is_retryable() {
                    return None;
                }
                None
            }
        };
        let key = anilist_rate_key(s, id);
        let current = match &media {
            Some(m) => {
                let score = anilist_score(m);
                keep_score(app.store(), &key, score);
                score
            }
            None => kept_score(app.store(), &key),
        };
        let queued = queued_score(app, &key);
        let scope = match season_first.and_then(|e| positive(e.parent_index_number)) {
            Some(n) if show => match media.as_ref().and_then(|m| m.title.display()) {
                Some(title) => format!("Season {n} · {title}"),
                None => format!("Season {n}"),
            },
            _ => String::new(),
        };
        let status_if_new = if !show || watched_to.is_some() { ListStatus::Completed } else { ListStatus::Current };
        Some(RatingTarget {
            service: s.name(),
            seasonal: show,
            scope,
            current: queued.unwrap_or(current),
            waiting: queued.is_some(),
            known: media.is_some(),
            dest: RateDest::AniList {
                on: s,
                media_id: id,
                status_if_new,
                watched_to,
                unsure: match &season {
                    Season::Unsure(s) if show => Some(s.clone()),
                    _ => None,
                },
            },
        })
    };
    let anime_task = async {
        if !on.anime().any() {
            return (None, None);
        }
        let place = if show {
            match season_first {
                Some(first) => anilist_entry_of(app, &t, first, item, &season).await,
                None => None,
            }
        } else {
            anilist_id_for(app, &t, item, None).await.map(|id| (id, None))
        };
        let Some((id, watched_to)) = place else { return (None, None) };
        let one = async |s| if on.has(s) { on_service(s, id, watched_to).await } else { None };
        tokio::join!(one(Service::AniList), one(Service::MyAnimeList))
    };
    let (a, (b, c)) = tokio::join!(simkl_task, anime_task);
    a.into_iter().chain(b).chain(c).collect()
}

/// What a service says of an entry of a title that isn't in the library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryScore {
    /// As [`StatusLine::entry`].
    pub entry: String,
    /// As [`StatusLine::scope`].
    pub scope: String,
    /// The user's own there, 1 to 100. `None`: none that is known.
    pub score: Option<u8>,
}

/// What stands for a title that isn't in the library in the queue of ratings:
/// its entry on Simkl, else the first one. A status line calls an anime a show.
fn entry_item_id(entries: impl Iterator<Item = EntryId> + Clone) -> Option<String> {
    let on_simkl = entries.clone().find_map(|e| match e {
        EntryId::Simkl(catalog, id) => Some(simkl_item_id(catalog, id)),
        EntryId::AniList(_) => None,
    });
    on_simkl.or_else(|| entries.map(EntryId::card_id).next())
}

fn simkl_item_id(catalog: simkl::Catalog, id: u64) -> String {
    let kind = if catalog == simkl::Catalog::Movie { catalog } else { simkl::Catalog::Tv };
    simkl_page_id(kind, id)
}

/// The key of a rating given on the page of a title that isn't in the library.
pub(super) fn simkl_entry_rate_key(catalog: simkl::Catalog, id: u64) -> String {
    simkl_rate_key(&simkl_item_id(catalog, id), &Ids { simkl: Some(id), ..Ids::default() })
}

/// The same as [`rating_targets`] for a title that isn't in the library, by
/// its entries, without asking anyone. Also what to call the title in
/// [`rate`]. `None` when no service has it.
pub fn entry_targets(app: &Arc<impl Host>, name: &str, film: bool, known: &[EntryScore]) -> Option<(Item, Vec<RatingTarget>)> {
    let entries: Vec<(EntryId, Service, &EntryScore)> =
        known.iter().filter_map(|k| EntryId::parse(&k.entry).map(|e| (e, e.edited_on(&k.entry), k))).collect();
    let id = entry_item_id(entries.iter().map(|e| e.0))?;
    let targets = entries.into_iter().map(|(entry, on, known)| {
        let (key, dest) = match entry {
            EntryId::Simkl(catalog, simkl) => {
                let ids = Ids { simkl: Some(simkl), ..Ids::default() };
                // An anime film is among the anime there, which go as shows.
                let show = catalog != simkl::Catalog::Movie;
                (simkl_entry_rate_key(catalog, simkl), RateDest::Simkl(SimklRate { show, title: name.to_owned(), year: None, ids, rating: 0 }))
            }
            EntryId::AniList(media_id) => {
                let status_if_new = if film { ListStatus::Completed } else { ListStatus::Current };
                (anilist_rate_key(on, media_id), RateDest::AniList { on, media_id, status_if_new, watched_to: None, unsure: None })
            }
        };
        let queued = queued_score(app, &key);
        RatingTarget {
            service: on.name(),
            scope: known.scope.clone(),
            // Without an answer, the last one seen.
            current: queued.unwrap_or_else(|| known.score.or_else(|| kept_score(app.store(), &key))),
            waiting: queued.is_some(),
            known: known.score.is_some(),
            dest,
            seasonal: !film && entry.is_anime(),
        }
    });
    let targets = targets.collect();
    let kind = if film { ItemKind::Movie } else { ItemKind::Series };
    Some((Item { id, name: name.to_owned(), kind, ..Item::default() }, targets))
}

/// Queues `score` (1 to 100, or `None` to clear the rating) for each
/// target: AniList gets it as is, the others rounded to 1 to 10. It goes out
/// with the other tracker updates, so offline it waits.
pub fn rate(app: &Arc<impl Host>, item: &Item, targets: &[RatingTarget], score: Option<u8>) -> Result<(), String> {
    let Some(t) = TRACKER.get() else {
        return Err("tracking isn't running".into());
    };
    let value = score.filter(|s| (1..=100).contains(s)).unwrap_or(0);
    for target in targets {
        let r = match &target.dest {
            RateDest::Simkl(rate) => app.store().enqueue_replacing(
                store::SERVICE_SIMKL,
                &simkl_rate_key(&item.id, &rate.ids),
                &RateJob {
                    item_id: item.id.clone(),
                    label: item.name.clone(),
                    rate: SimklRate { rating: tens(value), ..rate.clone() },
                },
            ),
            RateDest::AniList { on, media_id, status_if_new, watched_to, unsure } => app.store().enqueue_replacing(
                on.as_str(),
                &anilist_rate_key(*on, *media_id),
                &RateJob {
                    item_id: item.id.clone(),
                    label: item.name.clone(),
                    rate: AniListRate {
                        media_id: *media_id,
                        score: value,
                        status_if_new: *status_if_new,
                        watched_to: *watched_to,
                        unsure: unsure.clone(),
                    },
                },
            ),
        };
        r.map_err(|e| format!("Couldn't save the rating: {e}"))?;
        let newer = match &target.dest {
            RateDest::Simkl(rate) => rated_since(app.store(), Service::Simkl, |l| matches!(l, ListTitle::Simkl { title, .. } if title.is(!rate.show, &rate.ids, None))),
            RateDest::AniList { on, media_id, .. } => rated_since(app.store(), *on, |l| *l == ListTitle::anime(*on, *media_id)),
        };
        crate::errors::log_failure("taking an older score back", newer);
        // What the tracker will say once it is sent.
        let kept = (value > 0).then(|| target.keeps(value));
        match &target.dest {
            RateDest::Simkl(rate) => keep_score(app.store(), &simkl_rate_key(&item.id, &rate.ids), kept),
            RateDest::AniList { on, media_id, .. } => keep_score(app.store(), &anilist_rate_key(*on, *media_id), kept),
        }
    }
    t.wake.notify_one();
    refresh_sync_status(app, t);
    Ok(())
}

fn rated_message(service: Service, score: u8, scale: u8) -> Said {
    if score == 0 {
        Said::on(service, "Rating cleared", "")
    } else {
        Said::on(service, &format!("Rated {score}/{scale}"), "")
    }
}

pub(super) async fn send_simkl_rate(
    client: &simkl::Client,
    it: &store::PendingUpdate,
) -> Result<(String, Option<Said>), SendError> {
    let job: RateJob<SimklRate> = it
        .payload_as()
        .map_err(|e| SendError::BadPayload(e.to_string()))?;
    let r = &job.rate;
    let kind = if r.show { simkl::LookupKind::Show } else { simkl::LookupKind::Movie };
    let res = if r.rating == 0 {
        client.remove_rating(kind, &r.title, r.year, &r.ids).await
    } else {
        client.rate(kind, &r.title, r.year, &r.ids, r.rating).await
    };
    match res {
        Ok(RateResult::Saved { .. }) => Ok((job.label, Some(rated_message(Service::Simkl, r.rating, 10)))),
        Ok(RateResult::NotFound) => Err(SendError::Permanent(format!("Simkl couldn't find “{}” to rate", job.label))),
        Err(trackers::Error::InvalidInput(e)) => Err(SendError::BadPayload(e)),
        Err(e) => Err(SendError::Api(e)),
    }
}

pub(super) async fn send_anilist_rate(
    t: &Tracker,
    s: Service,
    client: &anilist::Client,
    store: &store::Store,
    it: &store::PendingUpdate,
) -> Result<(String, Option<Said>), SendError> {
    let job: RateJob<AniListRate> = it
        .payload_as()
        .map_err(|e| SendError::BadPayload(e.to_string()))?;
    let r = &job.rate;
    let score = (r.score > 0).then_some(r.score);
    if let (Some(season), Some(_)) = (&r.unsure, score) {
        match client.media_to_change(r.media_id).await {
            // Saved before the score: if its answer gets lost, the next try
            // finds the entry on the list.
            Ok(m) if m.media_list_entry.is_none() => {
                let check = SeasonCheck {
                    item_id: job.item_id.clone(),
                    label: job.label.clone(),
                    media_id: r.media_id,
                    season: season.clone(),
                    mal: s == Service::MyAnimeList,
                };
                if let Err(e) = store.enqueue_replacing(SERVICE_LATER, &SeasonCheck::key(s, r.media_id), &check) {
                    log::warn!("couldn't save the check of a rated season: {e}");
                }
            }
            Err(e) if e.is_retryable() => return Err(SendError::Api(e)),
            _ => {} // set_score says what is wrong
        }
    }
    match client.set_score(r.media_id, score, r.status_if_new, r.watched_to).await {
        Ok(entry) => {
            t.anilist_saved(s, &entry);
            let (rated, of) = if s == Service::AniList { (r.score, 100) } else { (tens(r.score), 10) };
            Ok((job.label, Some(rated_message(s, rated, of))))
        }
        // Nothing to clear: the entry is gone.
        Err(trackers::Error::NotFound(_)) if score.is_none() => {
            t.anilist_moved();
            Ok((job.label, None))
        }
        Err(trackers::Error::NotFound(_)) => Err(no_entry(s, r.media_id, &job.label)),
        Err(trackers::Error::InvalidInput(e)) => Err(SendError::BadPayload(e)),
        Err(e) => Err(SendError::Api(e)),
    }
}

/// Completes an entry a rating added, unless it was changed since or has
/// more episodes than were watched.
pub(super) async fn send_complete(
    t: &Tracker,
    s: Service,
    client: &anilist::Client,
    it: &store::PendingUpdate,
) -> Result<(String, Option<Said>), SendError> {
    let job: CompleteJob = it.payload_as().map_err(|e| SendError::BadPayload(e.to_string()))?;
    let media = match client.media_to_change(job.media_id).await {
        Ok(m) => m,
        Err(trackers::Error::NotFound(_)) => return Ok((job.label, None)),
        Err(e) => return Err(SendError::Api(e)),
    };
    let watching = media.media_list_entry.as_ref().is_some_and(|e| e.status == Some(ListStatus::Current));
    let total = media.episodes.filter(|n| (1..=job.complete).contains(n));
    let (true, None, Some(total)) = (watching, media.next_airing_episode, total) else {
        return Ok((job.label, None));
    };
    match client.set_progress(job.media_id, total, None).await {
        Ok(SaveOutcome::Updated(entry)) => {
            t.anilist_saved(s, &entry);
            Ok((job.label, Some(Said::on(s, "Completed", ""))))
        }
        Ok(SaveOutcome::Unchanged(_)) => Ok((job.label, None)),
        Err(e) => Err(SendError::Api(e)),
    }
}
