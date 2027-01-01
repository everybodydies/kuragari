//! Turning what was watched into queue entries.

use std::collections::HashSet;

use super::*;
use crate::downloads::KeptSeries;

/// "AniList", "AniList and Simkl", "AniList, MyAnimeList and Simkl".
pub fn names_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Which of the services something is for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Services {
    pub simkl: bool,
    pub anilist: bool,
    pub mal: bool,
}

impl Services {
    pub const ALL: Self = Services { simkl: true, anilist: true, mal: true };
    pub const NONE: Self = Services { simkl: false, anilist: false, mal: false };

    pub fn has(self, s: Service) -> bool {
        match s {
            Service::Simkl => self.simkl,
            Service::AniList => self.anilist,
            Service::MyAnimeList => self.mal,
        }
    }

    /// Those that `on` says yes to.
    pub fn of(on: impl Fn(Service) -> bool) -> Self {
        Services { simkl: on(Service::Simkl), anilist: on(Service::AniList), mal: on(Service::MyAnimeList) }
    }

    pub fn iter(self) -> impl Iterator<Item = Service> {
        Service::ALL.into_iter().filter(move |s| self.has(*s))
    }

    pub fn any(self) -> bool {
        self != Self::NONE
    }

    pub fn several(self) -> bool {
        self.iter().count() > 1
    }

    /// The one it is for, when there is just one.
    pub fn only(self) -> Option<Service> {
        self.iter().next().filter(|_| !self.several())
    }

    /// Those that keep anime by season.
    pub fn anime(self) -> Self {
        Services { simkl: false, ..self }
    }

    /// The services in both.
    pub fn and(self, other: Self) -> Self {
        Self::of(|s| self.has(s) && other.has(s))
    }

    /// The services in either.
    pub(super) fn or(self, other: Self) -> Self {
        Self::of(|s| self.has(s) || other.has(s))
    }

    /// The services in this one only.
    pub fn without(self, other: Self) -> Self {
        Self::of(|s| self.has(s) && !other.has(s))
    }

    /// "AniList, MyAnimeList and Simkl".
    pub fn names(self) -> String {
        names_of(&[Service::AniList, Service::MyAnimeList, Service::Simkl].into_iter().filter(|s| self.has(*s)).map(Service::name).collect::<Vec<_>>())
    }

    /// Those connected, or whose sign-in has expired, with "Update ...
    /// automatically" on in Settings, which turns a service off without
    /// signing out.
    pub(super) fn updating(t: &Tracker, prefs: &Rules) -> Self {
        Self::connected(t).or(t.expired()).and(Self::switched_on(t, prefs))
    }

    /// Those that Settings lets have it. One whose sign-in has expired gets it
    /// later, and doesn't keep the others from standing in for it until then.
    fn switched_on(t: &Tracker, prefs: &Rules) -> Self {
        let (connected, expired) = (Self::connected(t), t.expired());
        prefs.updating(connected).or(prefs.updating(connected.or(expired)).and(expired))
    }

    pub(super) fn connected(t: &Tracker) -> Self {
        Self::of(|s| t.connected(s))
    }
}

/// Called on the UI thread when the user finished watching `item` (a movie
/// or an episode; reached the end or passed the "count as watched" mark).
pub fn on_finished(app: &Arc<impl Host>, item: Item) {
    finished_at(app, item, store::unix_now());
}

/// [`on_finished`] for something finished at `at` (unix seconds).
pub fn finished_at(app: &Arc<impl Host>, item: Item, at: i64) {
    let Some(t) = TRACKER.get().cloned() else {
        return;
    };
    if !matches!(item.kind, ItemKind::Movie | ItemKind::Episode) || item.id.is_empty() {
        return;
    }
    // Counted even with the trackers off.
    let rewatch = app.finished_here(&item);
    let prefs = app.rules();
    let on = Services::updating(&t, &prefs);
    if !on.any() {
        return;
    }
    // Saved before the lookups below, so quitting right after an episode
    // ends doesn't lose it: if this task doesn't get to finish, the worker
    // resolves the entry at the next start (like an offline episode). Due
    // only after a grace period, so the worker leaves it to this task.
    let job = LaterJob {
        item_id: item.id.clone(),
        label: label_of(&item),
        item: item.clone(),
        simkl: on.simkl,
        anilist: on.anilist,
        mal: on.mal,
        finished_at: Some(at),
        accepted: false,
        rewatch,
        account: account(app),
        away_since: None,
    };
    let key = job.key();
    let saved = app.store().enqueue_at(SERVICE_LATER, &key, &job, store::unix_now() + LATER_GRACE_SECS).unwrap_or_else(|e| {
        log::warn!("couldn't save {} before matching it: {e}", item.id);
        false
    });
    // `main` also waits a while for this task when quitting.
    let keeper = app.clone();
    let app = app.clone();
    let rt = app.rt().clone();
    let task = rt.spawn(async move {
        let mut looked = Looked::default();
        let (to, unknown) = looked.tracked_or_waits(&app, &item, &prefs, on).await;
        let library_off = on.without(to).without(unknown.as_ref().map_or(Services::NONE, |(s, _)| *s));
        if library_off.any() {
            log::info!("{}: its library is switched off in Settings for {}", item.id, library_off.names());
        }
        let wanted = || !saved || still_waits(app.store(), &key);
        let now = to.and(Services::connected(&t));
        let Enqueued { new, problems, waits } = if now.any() {
            enqueue_finished(&app, &t, &mut looked, &item, now, job.finished_at, rewatch, job.account.as_ref(), wanted).await
        } else {
            Enqueued::default()
        };
        if !problems.is_empty() {
            app.toast(problems.join(" · "), true);
        }
        let mut left = to.without(now);
        // Asked at once again, Jellyfin would only hold up what can be sent.
        let mut due = store::unix_now();
        for (services, away) in [unknown, waits].into_iter().flatten() {
            log::info!("{}: Jellyfin unreachable ({}); the update for {} waits", item.id, away.reason, services.names());
            left = left.or(services);
            due = store::unix_now() + LATER_GRACE_SECS;
        }
        let kept = if !left.any() {
            done_with_later(app.store(), &key)
        } else if saved {
            keep_for(app.store(), &key, job.with(left), due)
        } else {
            // Saving it may have failed. If it waits already, this does nothing.
            app.store().enqueue_at(SERVICE_LATER, &key, &job.with(left), due).map(|_| ())
        };
        if let Err(e) = kept {
            log::warn!("couldn't update the sync queue: {e}");
            if left.any() && !saved {
                app.toast(format!("Couldn't save the tracker update: {e}"), true);
            }
        }
        let queued = new || left.any();
        if queued {
            t.wake.notify_one();
        }
        refresh_sync_status(&app, &t);
    });
    keeper.keep_until_exit(task);
}

/// The [`LaterJob`] with this key went to those that are connected. `left` is
/// for the others, once they are signed in to again or Jellyfin answers.
/// `due`: when the worker may take it.
fn keep_for(store: &store::Store, key: &str, left: LaterJob, due: i64) -> store::Result<()> {
    // `None`: marked unwatched meanwhile, or it was finished before today.
    let Some(entry) = store.pending_by_key(key)? else { return Ok(()) };
    // One may have been disconnected meanwhile.
    let still = entry.payload_as::<LaterJob>()?.services().and(left.services());
    if still.any() {
        let left = left.with(still);
        store.enqueue_replacing_at(SERVICE_LATER, &left.key(), &left, due)?;
    }
    store.mark_done(entry.id)?;
    Ok(())
}

/// Puts items in the order they were watched, as a rewatch counts them; a
/// season marked at once has one time for all.
pub fn sort_by_watched(items: &mut [Item]) {
    let now = store::unix_now();
    items.sort_by_cached_key(|i| (watched_at(i).unwrap_or(now), i.parent_index_number, i.index_number));
}

/// Queues what was watched without Kuragari's player, each with when it was watched if Jellyfin says so.
/// The worker does the matching, so a whole show costs few requests.
/// Queueing the same again does nothing, also in a rewatch: the caller
/// notes them as seen ([`Host::finished_here`]) once that is saved.
pub fn on_watched_elsewhere(app: &Arc<impl Host>, items: &[Item]) -> store::Result<()> {
    queue_watched(app, items, 0)
}

/// How long a mark made by hand waits, in case it was a mistake: the
/// services have no undo.
pub(super) const MARK_SETTLE_SECS: i64 = 10;

/// Queues what was just marked watched by hand, for an app that doesn't look
/// for marks itself. [`on_unmarked`] takes it back until it is sent, which is
/// a while after an Undo that shows for `undo_seconds`.
pub fn on_marked(app: &Arc<impl Host>, items: &[Item], undo_seconds: u32) -> store::Result<()> {
    queue_watched(app, items, MARK_SETTLE_SECS + i64::from(undo_seconds))
}

/// A queue payload that says which show and season its item is in, for
/// [`on_unmarked`], and how long it waits at least.
#[derive(Serialize)]
pub(super) struct Placed<'a, T> {
    #[serde(flatten)]
    job: &'a T,
    #[serde(skip_serializing_if = "Option::is_none")]
    season_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    series_id: Option<&'a str>,
    /// See [`store::Store::retry_now`].
    #[serde(skip_serializing_if = "Option::is_none")]
    not_before: Option<i64>,
}

impl<'a, T> Placed<'a, T> {
    pub(super) fn new(job: &'a T, item: &'a Item, not_before: Option<i64>) -> Self {
        Placed { job, season_id: item.season_id.as_deref(), series_id: item.series_id.as_deref(), not_before }
    }
}

/// `ids`, titles, seasons or episodes, were marked unwatched: what still waits
/// to say they were watched isn't sent. Ratings are. Returns the items that
/// was about.
pub fn on_unmarked(app: &Arc<impl Host>, ids: &[String]) -> store::Result<HashSet<String>> {
    not_sent(app, ids, |_| true)
}

/// The rewatch from `started` is undone: [`on_unmarked`] for what was watched
/// in it. What waits from before it stays.
pub fn on_rewatch_undone(app: &Arc<impl Host>, ids: &[String], started: i64) -> store::Result<()> {
    not_sent(app, ids, |p| p["rewatch"]["started"].as_i64() == Some(started)).map(|_| ())
}

fn not_sent(app: &Arc<impl Host>, ids: &[String], of_it: impl Fn(&serde_json::Value) -> bool) -> store::Result<HashSet<String>> {
    let Some(t) = TRACKER.get() else { return Ok(HashSet::new()) };
    let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let of_item = |i: &Item| [Some(i.id.as_str()), i.season_id.as_deref(), i.series_id.as_deref()].into_iter().flatten().any(|id| ids.contains(id));
    let later = |p: &serde_json::Value| of_it(p) && LaterJob::deserialize(p).is_ok_and(|j| of_item(&j.item));
    let matched = |p: &serde_json::Value| of_it(p) && ["item_id", "season_id", "series_id"].iter().any(|of| p[of].as_str().is_some_and(|id| ids.contains(id)));
    let mut dropped = HashSet::new();
    for it in app.store().pending(usize::MAX)? {
        // Those to rate, or to complete a season for a rating, stay.
        let about_it = match Service::parse(&it.service) {
            Some(Service::Simkl) => it.payload_as::<SimklJob>().is_ok() && matched(&it.payload),
            Some(Service::AniList | Service::MyAnimeList) => it.payload_as::<AniListJob>().is_ok() && matched(&it.payload),
            None => it.service == SERVICE_LATER && later(&it.payload),
        };
        if about_it {
            app.store().mark_failed(it.id, "marked unwatched", false)?;
            dropped.extend(it.payload["item_id"].as_str().map(str::to_owned));
        }
    }
    // Matched before counts as done. Marked again, it is matched again.
    app.store().allow_again(SERVICE_LATER, later)?;
    if !dropped.is_empty() {
        refresh_sync_status(app, t);
    }
    Ok(dropped)
}

/// `wait`: seconds until the worker may take them.
fn queue_watched(app: &Arc<impl Host>, items: &[Item], wait: i64) -> store::Result<()> {
    let Some(t) = TRACKER.get() else { return Ok(()) };
    let on = Services::updating(t, &app.rules());
    if !on.any() {
        return Ok(());
    }
    let now = store::unix_now();
    let account = account(app);
    for (item, rewatch) in items.iter().zip(app.would_finish(items)) {
        let job = LaterJob {
            item_id: item.id.clone(),
            label: label_of(item),
            finished_at: Some(watched_at(item).unwrap_or(now).min(now)),
            item: item.clone(),
            simkl: on.simkl,
            anilist: on.anilist,
            mal: on.mal,
            accepted: false,
            rewatch,
            account: account.clone(),
            away_since: None,
        };
        let not_before = (wait > 0).then_some(now + wait);
        app.store().enqueue_at(SERVICE_LATER, &job.key(), &Placed::new(&job, item, not_before), now + wait)?;
    }
    t.wake.notify_one();
    refresh_sync_status(app, t);
    Ok(())
}

/// When Jellyfin says `item` was last played (unix seconds).
pub fn watched_at(item: &Item) -> Option<i64> {
    let date = item.user_data.as_ref()?.last_played_date.as_deref()?;
    crate::dates::unix(date)
}

/// As [`any_connected`], but a service whose updates are switched off in
/// Settings doesn't count.
pub fn any_tracking(rules: &Rules) -> Option<bool> {
    let t = TRACKER.get().filter(|_| RESTORED.load(Ordering::SeqCst))?;
    Some(Services::updating(t, rules).any())
}

/// Jellyfin answered again (e.g. offline progress just synced): match the
/// episodes that finished meanwhile now rather than at their next retry.
pub fn jellyfin_reachable(app: &Arc<impl Host>) {
    match_waiting(app);
}

/// Tries again to match what waits, now rather than at its next retry.
pub(super) fn match_waiting(app: &Arc<impl Host>) {
    let Some(t) = TRACKER.get() else { return };
    match app.store().retry_now(Some(SERVICE_LATER), store::unix_now()) {
        Ok(0) => {}
        Ok(_) => t.wake.notify_one(),
        Err(e) => log::warn!("retry_now failed: {e}"),
    }
}

/// What [`enqueue_finished`] did.
#[derive(Debug, Default, PartialEq)]
struct Enqueued {
    /// At least one job was new in the queue.
    new: bool,
    /// Why a service got none, for a toast.
    problems: Vec<String>,
    /// The services that got nothing yet, because only Jellyfin can tell
    /// what it is there. Try again later.
    waits: Option<(Services, Away)>,
}

/// Why Jellyfin gave no answer that may come later.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Away {
    reason: String,
    /// The server answered, with an error of its own: other titles may work.
    pub(super) this_title: bool,
    /// It answers, but wants a new sign-in.
    signed_out: bool,
}

impl Away {
    /// `None`: asking again won't help. After a new sign-in it does.
    pub(super) fn from(e: &jellyfin::Error) -> Option<Self> {
        // 502 to 504 come from a proxy, or a server that is starting.
        let this_title = matches!(e, jellyfin::Error::Status { status, .. } if !matches!(status, 429 | 502..=504));
        let signed_out = matches!(e, jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn);
        (signed_out || e.is_transient()).then(|| Away { reason: e.to_string(), this_title, signed_out })
    }

    fn signed_out() -> Self {
        Away { reason: "not signed in to Jellyfin".into(), this_title: false, signed_out: true }
    }
}

/// Why there is no series to go by.
enum NoSeries {
    Away(Away),
    /// Asking again won't help.
    Refused(jellyfin::Error),
}

/// What Jellyfin said while matching several items, so the episodes of one
/// show ask once.
#[derive(Default)]
pub(super) struct Looked {
    series: HashMap<String, Item>,
    /// Every episode of a series.
    episodes: HashMap<String, Vec<Item>>,
    /// By series (or film): the services its library is tracked on.
    tracked: HashMap<String, Services>,
    /// Jellyfin didn't answer just now, and may later.
    unreachable: Option<Away>,
    /// It is out of reach for every title, so it isn't asked again.
    pub(super) away: Option<Away>,
}

impl Looked {
    /// The client, while Jellyfin answers.
    fn client(&self, app: &Arc<impl Host>) -> Option<jellyfin::Client> {
        app.jf().filter(|_| self.away.is_none())
    }

    /// Notes that Jellyfin didn't answer. `None`: asking again won't help.
    fn missed(&mut self, e: &jellyfin::Error) -> Option<Away> {
        let away = Away::from(e)?;
        if !away.this_title {
            self.away = Some(away.clone());
        }
        Some(away)
    }

    fn why_away(&self) -> Away {
        self.away.clone().unwrap_or_else(Away::signed_out)
    }

    async fn series(&mut self, app: &Arc<impl Host>, id: &str) -> Result<Item, NoSeries> {
        if let Some(s) = self.series.get(id) {
            return Ok(s.clone());
        }
        let Some(jf) = self.client(app) else { return Err(NoSeries::Away(self.why_away())) };
        match jf.item(id).await {
            Ok(s) => {
                self.series.insert(id.to_owned(), s.clone());
                Ok(s)
            }
            Err(e) => Err(self.missed(&e).map_or(NoSeries::Refused(e), NoSeries::Away)),
        }
    }

    async fn episodes(&mut self, jf: &jellyfin::Client, series: &str) -> anyhow::Result<&[Item]> {
        if !self.episodes.contains_key(series) {
            if let Some(away) = &self.away {
                self.unreachable = Some(away.clone());
                anyhow::bail!("{}", away.reason);
            }
            match jf.episodes(series, None).await {
                Ok(list) => self.episodes.insert(series.to_owned(), list),
                Err(e) => {
                    self.unreachable = self.missed(&e);
                    return Err(e.into());
                }
            };
        }
        Ok(self.episodes.get(series).map(Vec::as_slice).unwrap_or_default())
    }

    /// The services of `on` that `item`'s library is tracked on, and those
    /// that have to wait for Jellyfin to say what library that is.
    async fn tracked_or_waits(&mut self, app: &Arc<impl Host>, item: &Item, prefs: &Rules, on: Services) -> (Services, Option<(Services, Away)>) {
        match self.tracked_by(app, item, prefs, on).await {
            Ok(to) => (to, None),
            Err(away) => {
                let unknown = on.and(Services::of(|s| prefs.leaves_out_libraries(Services::of(|o| o == s))));
                (on.without(unknown), Some((unknown, away)))
            }
        }
    }

    /// As [`tracked_by`], but an error that may pass is one: a whole show
    /// would go by it.
    async fn tracked_by(&mut self, app: &Arc<impl Host>, item: &Item, prefs: &Rules, on: Services) -> Result<Services, Away> {
        if !prefs.leaves_out_libraries(on) {
            return Ok(on);
        }
        let id = title_id(item);
        if let Some(tracked) = self.tracked.get(id) {
            return Ok(on.and(*tracked));
        }
        let Some(jf) = self.client(app) else { return Err(self.why_away()) };
        let tracked = match jf.ancestors(&item.id).await {
            Ok(ancestors) => prefs.tracked_among(&ancestors),
            Err(e) => {
                if let Some(away) = self.missed(&e) {
                    return Err(away);
                }
                log::warn!("couldn't look up the library of {}: {e}", item.id);
                return Ok(on);
            }
        };
        self.tracked.insert(id.to_owned(), tracked);
        Ok(on.and(tracked))
    }
}

/// The series of an episode, or the item itself.
fn title_id(item: &Item) -> &str {
    item.series_id.as_deref().filter(|s| !s.is_empty()).unwrap_or(&item.id)
}

/// `on` without the services that "What gets updated" switched `item`'s
/// library off for. If the lookup fails the item is tracked, as before the
/// filter.
pub async fn tracked_by(app: &Arc<impl Host>, item: &Item, prefs: &Rules, on: Services) -> Services {
    if !prefs.leaves_out_libraries(on) {
        return on;
    }
    let Some(jf) = app.jf() else { return on };
    match jf.ancestors(&item.id).await {
        Ok(ancestors) => on.and(prefs.tracked_among(&ancestors)),
        Err(e) => {
            log::warn!("couldn't look up the library of {}: {e}", item.id);
            on
        }
    }
}

/// Whether Rewatch is offered for a film that was watched: a service has it
/// as completed and counts another time. `on`: those told about the film.
pub fn counts_again<'a>(mut stands: impl Iterator<Item = (&'a str, &'a str)>, on: Services, rules: &Rules) -> bool {
    let counts = |service: &str| match service {
        "AniList" => on.anilist,
        "MyAnimeList" => on.mal,
        _ => on.simkl && rules.simkl_rewatches,
    };
    stands.any(|(service, state)| state == "completed" && counts(service))
}

/// Whether the [`LaterJob`] with this key is still in the queue. It is gone
/// if the title was marked unwatched meanwhile.
pub(super) fn still_waits(store: &store::Store, key: &str) -> bool {
    store.pending_by_key(key).map_or(true, |p| p.is_some())
}

/// The series of an episode as it was saved with its download, for when
/// Jellyfin is out of reach. `own`: the account the episode was watched with.
fn saved_series(app: &Arc<impl Host>, item: &Item, own: Option<&(String, String)>, away: &Away) -> Option<KeptSeries> {
    // Another account may not have the show, and after a new sign-in or at the
    // next try the server says itself.
    if away.signed_out || away.this_title || own.is_none() || own != account(app).as_ref() {
        return None;
    }
    app.kept_series(item.series_id.as_deref()?)
}

/// With Jellyfin out of reach, an episode goes by what was saved with its
/// download, but only where that is as sure as asking: by a match corrected by
/// hand, or if the details were checked lately and nothing else is needed.
/// The rest waits. `own`: see [`saved_series`].
///
/// `wanted`: asked after each look-up, which can take a while.
#[allow(clippy::too_many_arguments)]
async fn enqueue_finished(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    looked: &mut Looked,
    item: &Item,
    to: Services,
    finished_at: Option<i64>,
    rewatch: Option<Seen>,
    own: Option<&(String, String)>,
    wanted: impl Fn() -> bool,
) -> Enqueued {
    let label = label_of(item);
    if looked.away.is_none() {
        film_seen(app, item).await;
    }
    // `series_err`: the series lookup failed (as opposed to there being no
    // series to look up).
    let mut series_err: Option<String> = None;
    // Whether the series is as Jellyfin has it, as far as anyone can tell.
    let mut sure = true;
    let series = match item.series_id.as_deref().filter(|id| item.kind == ItemKind::Episode && !id.is_empty()) {
        Some(id) => match looked.series(app, id).await {
            Ok(s) => Some(s),
            Err(NoSeries::Away(away)) => match saved_series(app, item, own, &away) {
                Some(kept) => {
                    sure = kept.is_current(store::unix_now());
                    Some(kept.item)
                }
                None => return Enqueued { waits: Some((to, away)), ..Default::default() },
            },
            Err(NoSeries::Refused(e)) => {
                log::warn!("couldn't load series {id} for tracking: {e}");
                series_err = Some(format!("couldn't load the series from Jellyfin ({e})"));
                None
            }
        },
        None => None,
    };
    let jf = looked.client(app);
    if item.kind == ItemKind::Episode && series.is_none() {
        // Only an episode-level AniList id can still work.
        log::info!(
            "no series info for {}; only episode-level ids can be used",
            item.id
        );
    }

    let mut to = to;
    let mut waits: Option<(Services, Away)> = None;
    let mut wait = |services: Services, away: Away| {
        let before = waits.take().map_or(Services::NONE, |(s, _)| s);
        waits = Some((before.or(services), away));
    };
    let fix = anilist_fix(item, series.as_ref());
    const SIMKL: Services = Services { simkl: true, ..Services::NONE };
    if to.simkl && !app.rules().anime.shown(Services::connected(t)).simkl {
        let anime = if sure || matches!(fix, Some(Choice::Use(_))) {
            is_anime(app, t, looked, item, series.as_ref(), series_err.as_deref(), jf.as_ref()).await
        } else {
            Err(looked.why_away())
        };
        to.simkl = matches!(anime, Ok(false));
        if let Err(away) = anime {
            wait(SIMKL, away);
        }
    }
    if to.simkl && !sure && simkl_fix(item, series.as_ref()).is_none() {
        to.simkl = false;
        wait(SIMKL, looked.why_away());
    }
    if to.anime().any() && !sure && fix.is_none() {
        wait(to.anime(), looked.why_away());
        to = to.without(to.anime());
    }

    let mut queued = false;
    let mut problems: Vec<String> = Vec::new();
    if to.simkl && wanted() {
        let episodes = simkl_jobs(item, series.as_ref());
        if !episodes.is_empty() {
            for (key, media) in episodes {
                let media = match finished_at.and_then(|t| u64::try_from(t).ok()) {
                    Some(secs) => media.with_watched_at(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)),
                    None => media,
                };
                let job = SimklJob {
                    item_id: item.id.clone(),
                    label: label.clone(),
                    media,
                    rewatch: rewatch.filter(|_| app.rules().simkl_rewatches),
                };
                queued |= enqueue(app, Service::Simkl, &watch_id(&key, job.rewatch), &Placed::new(&job, item, None), &mut problems);
            }
        } else if simkl_fix(item, series.as_ref()).is_some() {
            log::info!("{label}: not tracked on Simkl, or outside the entry picked in Fix match");
        } else {
            log::info!("{label}: no ids Simkl can use, skipping");
            if item.kind == ItemKind::Episode && series.is_none() {
                let reason = series_err
                    .clone()
                    .unwrap_or_else(|| "Jellyfin didn't return the series details".into());
                problems.push(format!("Couldn't sync {label} to Simkl: {reason}"));
            }
        }
    }
    if to.anime().any() {
        // Both have the same entry for it.
        let names = to.anime().names();
        let mut queue = |key: &str, job: &AniListJob, problems: &mut Vec<String>| {
            for service in to.anime().iter() {
                queued |= enqueue(app, service, key, &Placed::new(job, item, None), problems);
            }
        };
        let mut job = match &fix {
            Some(choice) => Ok(anilist_from_fix(item, choice)),
            None => automatic_anilist(app, t, looked, item, series.as_ref(), series_err.as_deref(), jf.as_ref()).await,
        };
        // A file with several episodes may finish one entry and begin the next.
        if fix.is_none()
            && let Ok(Some(main)) = &job
        {
            match earlier_entries(app, t, looked, item, series.as_ref(), jf.as_ref(), main.media_id).await {
                Ok(earlier) => {
                    for before in earlier.into_iter().filter(|_| wanted()) {
                        let key = format!("{}#{}", watch_id(&item.id, rewatch), before.media_id);
                        queue(&key, &AniListJob { watched_at: finished_at, rewatch, ..before }, &mut problems);
                    }
                }
                Err(e) => job = Err(e),
            }
        }
        match job {
            Ok(Some(_)) if !wanted() => {}
            Ok(Some(job)) => queue(&watch_id(&item.id, rewatch), &AniListJob { watched_at: finished_at, rewatch, ..job }, &mut problems),
            Ok(None) => log::debug!("{label}: not anime (or not tracked), skipping {names}"),
            Err(reason) => {
                let unasked = (series.is_some() && jf.is_none()).then(|| looked.why_away());
                if let Some(away) = looked.unreachable.take().or(unasked) {
                    wait(to.anime(), away);
                } else {
                    log::warn!("{label}: AniList lookup failed: {reason}");
                    problems.push(format!("Couldn't sync {label} to {names}: {reason}"));
                }
            }
        }
    }
    Enqueued { new: queued, problems, waits }
}

/// How long an update waits for its own Jellyfin account, which may be gone
/// for good, once another one is signed in.
const OTHER_ACCOUNT_DAYS: i64 = 30;

/// When it first looks again whether that account is back.
const ACCOUNT_CHECK_SECS: i64 = 60;

/// Whether `job` has to wait for the Jellyfin account it was watched with:
/// another server doesn't know its series or library, and another user may
/// not see them.
async fn of_another_account(app: &Arc<impl Host>, looked: &mut Looked, job: &LaterJob, prefs: &Rules) -> bool {
    let asks = job.item.kind == ItemKind::Episode || prefs.leaves_out_libraries(job.follows_settings().and(prefs.updating(connected_services())));
    let (Some(own), Some(now)) = (&job.account, account(app)) else { return false };
    if !asks || *own == now {
        return false;
    }
    own.0 != now.0
        || matches!(looked.series(app, title_id(&job.item)).await, Err(NoSeries::Refused(jellyfin::Error::NotFound(_) | jellyfin::Error::Forbidden(_))))
}

/// Whether only some of the services need Jellyfin for a film, to look up
/// its library. The others mustn't wait along when Jellyfin is away. (An
/// episode needs its series for all of them.)
fn waits_for_some(job: &LaterJob, prefs: &Rules, ask: Services, wanted: Services) -> bool {
    let needs_library = |s: &Service| prefs.leaves_out_libraries(ask.and(Services::of(|o| o == *s)));
    let needing = wanted.iter().filter(needs_library).count();
    job.item.kind != ItemKind::Episode && needing > 0 && needing < wanted.iter().count()
}

/// Makes `job` one entry per service of `wanted`, due now.
pub(super) fn split_by_service(store: &store::Store, it: &store::PendingUpdate, job: LaterJob, wanted: Services) -> store::Result<()> {
    // Its match was corrected meanwhile, or the service disconnected.
    if !store.is_pending(it.id)? {
        return Ok(());
    }
    let job = LaterJob { finished_at: job.finished_at.or(Some(it.created_at)), ..job };
    for service in wanted.iter() {
        let one = job.clone().with(Services::of(|s| s == service));
        store.enqueue_replacing(SERVICE_LATER, &one.key(), &one)?;
    }
    store.mark_done(it.id)?;
    Ok(())
}

/// Notes that `job` waits for its account from now on, and looks again later.
fn wait_for_account(store: &store::Store, it: &store::PendingUpdate, job: LaterJob) -> store::Result<bool> {
    // Its match was corrected meanwhile, or the service disconnected.
    if !store.is_pending(it.id)? {
        return Ok(true);
    }
    let now = store::unix_now();
    let job = LaterJob { finished_at: job.finished_at.or(Some(it.created_at)), away_since: Some(now), ..job };
    store.enqueue_replacing_at(SERVICE_LATER, &it.dedupe_key, &job, now + ACCOUNT_CHECK_SECS)?;
    Ok(true)
}

/// The account signed in is back: what waited for it no longer does, and if
/// it goes away again, that wait starts anew.
fn account_is_back(store: &store::Store, account: &(String, String)) -> store::Result<()> {
    for it in store.pending(usize::MAX)?.into_iter().filter(|p| p.service == SERVICE_LATER) {
        let Ok(job) = it.payload_as::<LaterJob>() else { continue };
        if job.away_since.is_some() && job.account.as_ref() == Some(account) {
            store.enqueue_replacing(SERVICE_LATER, &it.dedupe_key, &LaterJob { away_since: None, ..job })?;
        }
    }
    Ok(())
}

/// Turns due [`LaterJob`]s into ordinary jobs once Jellyfin answers. After
/// the first one that still can't reach it, the rest do without (see
/// [`enqueue_finished`]) or wait too; when only its title is in trouble, just
/// the rest of that title waits. `true` when more may be due.
pub(super) async fn resolve_later(app: &Arc<impl Host>, t: &Arc<Tracker>) -> bool {
    resolve_later_with(app, t, &app.rules()).await
}

pub(super) async fn resolve_later_with(app: &Arc<impl Host>, t: &Arc<Tracker>, prefs: &Rules) -> bool {
    if let Some(account) = account(app) {
        crate::errors::log_failure("updating the sync queue", account_is_back(app.store(), &account));
    }
    let items = match app.store().due_for(SERVICE_LATER, store::unix_now(), BATCH) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("couldn't read the sync queue: {e}");
            return false;
        }
    };
    let mut more = items.len() == BATCH;
    let mut looked = Looked::default();
    let mut problems: Vec<String> = Vec::new();
    let mut waiting: HashMap<String, String> = HashMap::new();
    for it in items {
        let job = it.payload_as::<LaterJob>();
        let of_title = job.as_ref().ok().and_then(|j| waiting.get(title_id(&j.item)));
        let r = if let Some(reason) = of_title {
            app.store().mark_failed(it.id, reason, true)
        } else if it.payload.get("season").is_some() {
            match it.payload_as::<SeasonCheck>() {
                Ok(check) if looked.away.is_some() => {
                    let msg = format!("Waiting for Jellyfin to check {} ({})", check.label, looked.why_away().reason);
                    app.store().mark_failed(it.id, &msg, true)
                }
                Err(e) => {
                    log::warn!("dropping malformed queue entry {}: {e}", it.id);
                    app.store().mark_failed(it.id, &e.to_string(), false)
                }
                Ok(check) => match watched_of(app, t, &check).await {
                    Ok(0) => app.store().mark_done(it.id),
                    // Its match was corrected meanwhile.
                    Ok(_) if !app.store().is_pending(it.id).unwrap_or(true) => Ok(true),
                    Ok(watched) => {
                        let number = check.season.number.unwrap_or(1);
                        let service = check.service();
                        let key = format!("{}:complete:{}:{number}", service.as_str(), check.media_id);
                        let job = CompleteJob {
                            item_id: check.item_id,
                            label: check.label,
                            media_id: check.media_id,
                            complete: watched,
                            number: check.season.number,
                        };
                        match app.store().enqueue_replacing(service.as_str(), &key, &job) {
                            Ok(()) => app.store().mark_done(it.id),
                            Err(e) => app.store().mark_failed(it.id, &format!("Couldn't save the {} update: {e}", service.name()), true),
                        }
                    }
                    Err(Wait::Jellyfin(away)) => {
                        let msg = format!("Waiting for Jellyfin to check {} ({})", check.label, away.reason);
                        looked.away = Some(away);
                        app.store().mark_failed(it.id, &msg, true)
                    }
                    Err(Wait::Other(reason)) => {
                        app.store().mark_failed(it.id, &format!("Couldn't check {} yet: {reason}", check.label), true)
                    }
                },
            }
        } else {
            match job {
                Err(e) => {
                    log::warn!("dropping malformed queue entry {}: {e}", it.id);
                    app.store().mark_failed(it.id, &e.to_string(), false)
                }
                Ok(job) => {
                    // Switched off in Settings since: not sent. Signed out: it waits.
                    let connected = Services::connected(t);
                    let ask = job.follows_settings().and(Services::switched_on(t, prefs));
                    let wanted = ask.or(job.goes_anyway());
                    if waits_for_some(&job, prefs, ask, wanted) {
                        match split_by_service(app.store(), &it, job, wanted) {
                            Ok(()) => more = true,
                            Err(e) => log::warn!("couldn't update the sync queue: {e}"),
                        }
                        continue;
                    }
                    // Why this one waits. Others of its title may not have to.
                    let mut away = false;
                    let hold = if !wanted.any() {
                        None
                    } else if !wanted.and(connected).any() {
                        Some(format!("not signed in to {}", wanted.names()))
                    } else if of_another_account(app, &mut looked, &job, prefs).await {
                        away = true;
                        Some(format!("{} was watched with another Jellyfin account", job.label))
                    } else {
                        None
                    };
                    // Asked for a signed-out service too: it doesn't wait for
                    // what its libraries leave out.
                    let (to, unknown) = if hold.is_some() {
                        (wanted, None)
                    } else {
                        looked.tracked_or_waits(app, &job.item, prefs, ask).await
                    };
                    let to = to.or(job.goes_anyway());
                    if let Some(why) = hold {
                        match job.away_since {
                            None if away => wait_for_account(app.store(), &it, job),
                            Some(since) if away && since + OTHER_ACCOUNT_DAYS * 24 * 3600 < store::unix_now() => {
                                log::warn!("giving up on a tracker update: {why}");
                                app.store().mark_failed(it.id, &why, false)
                            }
                            _ => app.store().mark_failed(it.id, &why, true),
                        }
                    } else {
                        let mut left = to.without(connected);
                        let to = to.and(connected);
                        let Enqueued { problems: p, waits, .. } = if to.any() {
                            let finished_at = Some(job.finished_at.unwrap_or(it.created_at));
                            enqueue_finished(app, t, &mut looked, &job.item, to, finished_at, job.rewatch, job.account.as_ref(), || still_waits(app.store(), &it.dedupe_key)).await
                        } else {
                            Enqueued::default()
                        };
                        problems.extend(p);
                        let mut why: Option<String> = None;
                        for (services, away) in [unknown, waits].into_iter().flatten() {
                            left = left.or(services);
                            let msg = format!("Waiting for Jellyfin to match {} ({})", job.label, away.reason);
                            if away.this_title {
                                waiting.insert(title_id(&job.item).to_owned(), msg.clone());
                            }
                            why = Some(msg);
                        }
                        match why {
                            _ if !left.any() => app.store().mark_done(it.id),
                            Some(msg) if left == job.services() => app.store().mark_failed(it.id, &msg, true),
                            // Its match was corrected meanwhile, or the service disconnected.
                            _ if !app.store().is_pending(it.id).unwrap_or(true) => Ok(true),
                            why => {
                                // Asked at once again, Jellyfin would only hold up what can be sent.
                                let due = store::unix_now() + if why.is_some() { LATER_GRACE_SECS } else { 0 };
                                let rest = LaterJob { finished_at: job.finished_at.or(Some(it.created_at)), away_since: None, ..job }.with(left);
                                app.store().enqueue_replacing_at(SERVICE_LATER, &rest.key(), &rest, due).and_then(|()| app.store().mark_done(it.id))
                            }
                        }
                    }
                }
            }
        };
        if let Err(e) = r {
            log::warn!("couldn't update the sync queue: {e}");
        }
    }
    if let Some(msg) = and_more(&problems) {
        app.toast(msg, true);
    }
    more
}

/// One message for several: the first, and how many more there are.
pub(super) fn and_more(messages: &[String]) -> Option<String> {
    match messages {
        [] => None,
        [one] => Some(one.clone()),
        [first, rest @ ..] => Some(format!("{first} (and {} more)", rest.len())),
    }
}

/// Why a [`SeasonCheck`] has to wait.
pub(super) enum Wait {
    /// Jellyfin can't be reached: nothing else that needs it can go on.
    Jellyfin(Away),
    Other(String),
}

/// How many episodes are watched of a rated season, from the AniList
/// entry's first on; 0 when the entry doesn't start with the season.
pub(super) async fn watched_of(app: &Arc<impl Host>, t: &Arc<Tracker>, check: &SeasonCheck) -> Result<u32, Wait> {
    let s = &check.season;
    let (Some(jf), Some(account)) = (app.jf(), account(app)) else {
        return Err(Wait::Jellyfin(Away::signed_out()));
    };
    if !t.connected(check.service()) {
        return Err(Wait::Other(format!("not signed in to {}", check.service().name())));
    }
    if account != s.account {
        return Err(Wait::Other("it was rated with another Jellyfin account".into()));
    }
    // Read before asking: progress synced meanwhile is in one of the two.
    let here = app.unsynced_watched(&s.season_id, &account);
    let (series, listed) = match tokio::try_join!(jf.item(&s.series_id), jf.episodes(&s.series_id, Some(&s.season_id))) {
        Ok(r) => r,
        Err(e) => {
            if let Some(away) = Away::from(&e) {
                return Err(if away.this_title { Wait::Other(away.reason) } else { Wait::Jellyfin(away) });
            }
            log::info!("episodes of a rated season of {}: {e}", check.label);
            return Ok(0);
        }
    };
    let ours = |e: &Item| e.parent_index_number == s.number;
    let first = listed.iter().filter(|e| ours(e)).filter_map(|e| Some((episode_span(e)?.0, e))).min_by_key(|(n, _)| *n);
    let Some((number, first)) = first else { return Ok(0) };
    // Of a file with several episodes, only the first one counts here.
    let first = Item { index_number_end: None, ..first.clone() };
    let fix = anilist_fix(&first, Some(&series));
    let entry = match fix {
        Some(choice) => anilist_from_fix(&first, &choice),
        None => automatic_anilist(app, t, &mut Looked::default(), &first, Some(&series), None, Some(&jf))
            .await
            .map_err(|e| Wait::Other(e.to_string()))?,
    };
    // An entry that began in an earlier season isn't covered by this one.
    if entry.is_none_or(|e| e.media_id != check.media_id || e.episode != 1) {
        return Ok(0);
    }
    let watched: Vec<Item> = listed.into_iter().filter(Item::played).chain(here).filter(ours).collect();
    Ok(watched_run(&watched, number))
}

/// The AniList entry of a movie or an episode without a correction: by
/// Jellyfin's own AniList ids, else by the anime lists. An id of the series
/// names its first entry only, so where the lists count an episode anew (the
/// second half of a split season), they win.
pub(super) async fn automatic_anilist(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    looked: &mut Looked,
    item: &Item,
    series: Option<&Item>,
    series_err: Option<&str>,
    jf: Option<&jellyfin::Client>,
) -> anyhow::Result<Option<AniListJob>> {
    let provider = anilist_from_provider(item, series);
    if provider.is_some() && ids_of(item).anilist.is_some() {
        return Ok(provider);
    }
    let listed = resolve_with_mapper(app, t, looked, item, series, series_err, jf).await;
    // Newer lists may know a new show, or split a season. With Jellyfin back
    // there are often newer ones too.
    if jf.is_none() && series.is_some() && !t.lists_are_current() {
        anyhow::bail!("the anime ID lists are out of date");
    }
    match listed {
        Ok(listed) if provider.is_none() => Ok(listed),
        Ok(listed) => {
            let mapper = t.mapper(&anime_lists_dir(app)).await?;
            Ok(lists_or_series_id(&mapper, item, series, provider, listed))
        }
        // Without Jellyfin it waits instead.
        Err(e) if provider.is_some() && jf.is_some() => {
            log::info!("{}: going by the series' AniList id alone: {e}", label_of(item));
            looked.unreachable = None;
            Ok(provider)
        }
        Err(e) => Err(e),
    }
}

/// Whether `item` is anime: AniList has it. `Err`: Jellyfin has to answer
/// first.
async fn is_anime(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    looked: &mut Looked,
    item: &Item,
    series: Option<&Item>,
    series_err: Option<&str>,
    jf: Option<&jellyfin::Client>,
) -> Result<bool, Away> {
    if let Some(Choice::Use(_)) = anilist_fix(item, series) {
        return Ok(true);
    }
    match automatic_anilist(app, t, looked, item, series, series_err, jf).await {
        // A season the lists don't place is anime all the same.
        Ok(job) => Ok(job.is_some() || says_anime(series.unwrap_or(item))),
        Err(_) if item.kind == ItemKind::Episode && jf.is_none() => Err(looked.why_away()),
        Err(e) => match looked.unreachable.take() {
            Some(away) => Err(away),
            None => {
                log::info!("{}: going by its genres, the anime lists didn't load: {e}", label_of(item));
                Ok(says_anime(series.unwrap_or(item)))
            }
        },
    }
}

/// Jellyfin's own word for it.
pub(super) fn says_anime(title: &Item) -> bool {
    title.genres.iter().any(|g| g.eq_ignore_ascii_case("anime"))
}

/// The AniList entries that the first episodes of a file belong to, when
/// those aren't in `last`, the entry of its last one. Each up to its last
/// episode in the file. `Err`: only Jellyfin can tell, and it isn't there.
async fn earlier_entries(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    looked: &mut Looked,
    item: &Item,
    series: Option<&Item>,
    jf: Option<&jellyfin::Client>,
    last: u64,
) -> anyhow::Result<Vec<AniListJob>> {
    let mut found: Vec<AniListJob> = Vec::new();
    let Some((from, to)) = episode_span(item).filter(|_| item.kind == ItemKind::Episode) else { return Ok(found) };
    for n in from..to {
        let one = Item { index_number: i32::try_from(n).ok(), index_number_end: None, ..item.clone() };
        let job = match automatic_anilist(app, t, looked, &one, series, None, jf).await {
            Ok(Some(job)) => job,
            Err(e) if jf.is_none() => return Err(e),
            // What can't be looked up now is only this extra.
            Ok(None) | Err(_) => continue,
        };
        if job.media_id != last {
            let first = job.first || found.iter().any(|f| f.media_id == job.media_id && f.first);
            found.retain(|f| f.media_id != job.media_id);
            found.push(AniListJob { label: label_of(item), first, ..job });
        }
    }
    looked.unreachable = None;
    Ok(found)
}

/// AniList target via the anime-id lists. `Ok(None)`: not anime (or not in
/// the lists); `Err`: the lookup itself failed, so we can't tell.
async fn resolve_with_mapper(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    looked: &mut Looked,
    item: &Item,
    series: Option<&Item>,
    series_err: Option<&str>,
    jf: Option<&jellyfin::Client>,
) -> anyhow::Result<Option<AniListJob>> {
    if item.kind == ItemKind::Episode && series.is_none() {
        return match series_err {
            Some(e) => Err(anyhow::anyhow!(e.to_owned())),
            // No series to look up: nothing the lists can match.
            None => Ok(None),
        };
    }
    let mapper = t.mapper(&anime_lists_dir(app)).await?;
    if let Some(job) = anilist_from_mapper(&mapper, item, series, season_one_absolute(item)) {
        return Ok(Some(job));
    }
    // Shows mapped with absolute numbering need the absolute episode:
    // count the episodes of earlier seasons (one request).
    let Some(series) = series else {
        return Ok(None);
    };
    let season = positive(item.parent_index_number).unwrap_or(1);
    let Some(episode) = last_episode(item) else {
        return Ok(None);
    };
    if item.kind != ItemKind::Episode || season <= 1 {
        return Ok(None);
    }
    // Only for shows the lists know at all, so non-anime costs nothing.
    let Some(q) = episode_query(item, series, None) else {
        return Ok(None);
    };
    let known = animemap::EpisodeQuery {
        season: 1,
        episode: 1,
        absolute_episode: Some(1),
        ..q
    };
    if mapper.resolve_episode(&known).is_none() {
        return Ok(None);
    }
    let Some(jf) = jf else {
        anyhow::bail!("the episodes of earlier seasons have to be counted in Jellyfin");
    };
    let episodes = match looked.episodes(jf, &series.id).await {
        Ok(e) => e,
        Err(e) => {
            log::info!("couldn't list episodes of {}: {e}", series.name);
            anyhow::bail!("couldn't list the episodes from Jellyfin ({e})");
        }
    };
    let Some(abs) = absolute_episode(episodes, season, episode) else {
        return Ok(None);
    };
    Ok(anilist_from_mapper(&mapper, item, Some(series), Some(abs)))
}

pub(super) fn enqueue<P: Serialize>(
    app: &Arc<impl Host>,
    s: Service,
    item_id: &str,
    job: &P,
    problems: &mut Vec<String>,
) -> bool {
    match app.store().enqueue(s.as_str(), &dedupe_key(s, item_id), job) {
        Ok(true) => true,
        Ok(false) => {
            log::debug!("{} update for {item_id} already queued or sent", s.name());
            false
        }
        Err(e) => {
            log::warn!("couldn't queue the {} update: {e}", s.name());
            problems.push(format!("Couldn't save the {} update: {e}", s.name()));
            false
        }
    }
}
