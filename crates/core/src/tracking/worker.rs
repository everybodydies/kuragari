//! The queue worker: sends what is due and reports how it went.

use super::*;

/// Longest the worker sleeps when nothing is due.
pub(super) const MAX_IDLE: Duration = Duration::from_secs(15 * 60);
/// Pause after a 429 without a `Retry-After`.
const DEFAULT_RATE_PAUSE: Duration = Duration::from_secs(60);

/// An update that arrived, and what to say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Success {
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) message: Said,
    /// The switch that turns the message off.
    pub(super) group: Option<MessageGroup>,
}

/// What one pass did, for the UI.
#[derive(Debug, Default)]
pub(super) struct PassReport {
    pub(super) successes: Vec<Success>,
    /// Something arrived, also when it changed nothing there.
    pub(super) sent: bool,
    /// Readable errors.
    pub(super) errors: Vec<String>,
    /// Errors worth a toast (permanent failures).
    pub(super) toasts: Vec<String>,
    /// Notes that arrived on Simkl.
    pub(super) notes: Vec<(simkl::Catalog, u64, String)>,
    /// Simkl refused a rewatch: the account isn't PRO or VIP.
    pub(super) needs_pro: bool,
    /// Services signed out by this pass, with their generation afterwards.
    pub(super) signed_out: Vec<(Service, u64)>,
    /// A full batch was taken: run again right away.
    more: bool,
}

/// A due queue entry.
pub(super) struct Entry {
    pub(super) it: store::PendingUpdate,
    shares: Option<Shares>,
    /// The updates of the same title that go first.
    after: Vec<i64>,
}

/// The due `items` as they are to go out. A list change and what was watched
/// of the title go in the order they were made, whichever is due: a show put
/// on hold would be Watching again by an episode from before. What has to go
/// first comes along even if it isn't due yet.
fn in_order(store: &store::Store, items: Vec<store::PendingUpdate>) -> VecDeque<Entry> {
    let waiting = store.pending(usize::MAX).unwrap_or_else(|e| {
        log::warn!("couldn't read the sync queue: {e}");
        Vec::new()
    });
    // Oldest first, as `waiting` is.
    let mut before: HashMap<i64, Vec<&store::PendingUpdate>> = HashMap::new();
    for change in &waiting {
        let Some(is_before) = watched_before(change) else { continue };
        for (watched, earlier) in waiting.iter().filter_map(|p| Some((p, is_before(p)?))) {
            if earlier {
                before.entry(change.id).or_default().push(watched);
            } else {
                before.entry(watched.id).or_default().push(change);
            }
        }
    }
    let mut queue = VecDeque::with_capacity(items.len());
    let mut taken = std::collections::HashSet::new();
    let mut put = |it: store::PendingUpdate| {
        if taken.insert(it.id) {
            let after = before.get(&it.id).into_iter().flatten().map(|p| p.id).collect();
            queue.push_back(Entry { shares: Shares::of(&it), after, it });
        }
    };
    for it in items {
        for first in before.get(&it.id).into_iter().flatten() {
            for even_before in before.get(&first.id).into_iter().flatten() {
                put((*even_before).clone());
            }
            put((*first).clone());
        }
        put(it);
    }
    queue
}

/// Entries that are equal in this go out in one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shares {
    /// Simkl takes a list of watched episodes and films.
    Simkl,
    /// AniList and MyAnimeList keep one number per entry, so the highest
    /// episode stands for all of them.
    AniList {
        on: Service,
        media_id: u64,
        movie: bool,
        /// When the rewatch they belong to was started.
        rewatch: Option<i64>,
    },
}

impl Shares {
    /// `None` for ratings and completions, and for what can't be sent anyway.
    fn of(it: &store::PendingUpdate) -> Option<Self> {
        if it.payload.get("rate").is_some() {
            return None;
        }
        match Service::parse(&it.service)? {
            Service::Simkl => {
                let job = it.payload_as::<SimklJob>().ok()?;
                // The answer names the rewatch only for one at a time.
                (job.rewatch.is_none() && simkl::can_mark(&job.media)).then_some(Shares::Simkl)
            }
            on @ (Service::AniList | Service::MyAnimeList) => {
                let job = it.payload_as::<AniListJob>().ok().filter(|j| j.movie || j.episode > 0)?;
                Some(Shares::AniList {
                    on,
                    media_id: job.media_id,
                    movie: job.movie,
                    rewatch: job.rewatch.map(|r| r.started),
                })
            }
        }
    }

    fn most(self) -> usize {
        match self {
            Shares::Simkl => simkl::MARK_ALL_MAX,
            Shares::AniList { .. } => usize::MAX,
        }
    }
}

/// What came of one entry: its label and a success message, or why it can
/// never be sent.
type Sent = Result<(String, Option<Said>), String>;

/// The switch that turns off the `message` about an update that arrived.
/// `None` when it went another way than asked, which always shows.
pub(super) fn group_of(p: &serde_json::Value, message: &str) -> Option<MessageGroup> {
    if p.get("rate").is_none() && p.get("complete").is_none() && !is_list_change(p) {
        Some(MessageGroup::Sync)
    } else {
        (!went_otherwise(message)).then_some(MessageGroup::Lists)
    }
}

pub(super) enum SendError {
    NotSignedIn,
    BadPayload(String),
    /// Permanent failure with a readable message.
    Permanent(String),
    /// Something is wrong with one of several, and it isn't known which.
    /// They go out one by one; what did arrive isn't counted twice.
    Unclear(String),
    Api(trackers::Error),
}

pub(super) async fn worker(app: Arc<impl Host>, t: Arc<Tracker>) {
    loop {
        let more_later = resolve_later(&app, &t).await;
        if offer_undo(&app, &t, more_later).await {
            continue;
        }
        let report = run_pass(&t, app.store()).await;
        apply_report(&app, &t, &report).await;
        if report.more || more_later {
            continue;
        }
        let wait = next_wait(&t, app.store());
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = t.wake.notified() => {}
        }
    }
}

/// Until the next try of any service, or the end of its pause if that is later.
pub(super) fn next_wait(t: &Tracker, store: &store::Store) -> Duration {
    let now = store::unix_now();
    let soonest = || -> store::Result<Option<Duration>> {
        let mut soonest: Option<Duration> = None;
        for service in Service::ALL.map(Service::as_str).into_iter().chain([SERVICE_LATER]) {
            let Some(at) = store.next_due_for(service)? else { continue };
            let due = Duration::from_secs(u64::try_from(at - now).unwrap_or(0));
            let wait = due.max(Service::parse(service).and_then(|s| t.paused_for(s)).unwrap_or_default());
            soonest = Some(soonest.map_or(wait, |s| s.min(wait)));
        }
        Ok(soonest)
    };
    let wait = match soonest() {
        // It came in just now, or couldn't be taken.
        Ok(Some(Duration::ZERO)) => Duration::from_secs(5),
        Ok(Some(wait)) => wait,
        Ok(None) => MAX_IDLE,
        Err(e) => {
            log::warn!("queue read failed: {e}");
            Duration::from_secs(60)
        }
    };
    wait.clamp(Duration::from_secs(1), MAX_IDLE)
}

pub(super) async fn run_pass(t: &Tracker, store: &store::Store) -> PassReport {
    let mut report = PassReport::default();
    // Waiting for Jellyfin: [`resolve_later`] handles those.
    let items = match store.due_except(SERVICE_LATER, store::unix_now(), BATCH) {
        Ok(v) => v,
        Err(e) => {
            report
                .errors
                .push(format!("Couldn't read the sync queue: {e}"));
            return report;
        }
    };
    report.more = items.len() == BATCH;
    let mut queue: VecDeque<Entry> = in_order(store, items);
    while let Some(first) = queue.pop_front() {
        let Some(s) = Service::parse(&first.it.service) else {
            crate::errors::log_failure("dropping a queued update", store.mark_failed(first.it.id, "unknown service", false));
            continue;
        };
        if t.paused_for(s).is_some() {
            report.more = false;
            continue;
        }
        // A match corrected during this pass may have revised it.
        if !store.is_pending(first.it.id).unwrap_or(true) {
            continue;
        }
        // One before it couldn't be sent: this one waits as well.
        if first.after.iter().any(|id| store.is_pending(*id).unwrap_or(false)) {
            crate::errors::log_failure("holding back an update", store.mark_failed(first.it.id, "an earlier update of this title waits", true));
            continue;
        }
        let mut entries = vec![first];
        if let Some(shares) = entries[0].shares {
            let mut rest = VecDeque::with_capacity(queue.len());
            for e in queue {
                if e.shares == Some(shares) && e.after == entries[0].after && entries.len() < shares.most() && store.is_pending(e.it.id).unwrap_or(true) {
                    entries.push(e);
                } else {
                    rest.push_back(e);
                }
            }
            queue = rest;
        }
        let generation = t.generation(s);
        let outcome = match (s, entries.as_slice()) {
            (Service::Simkl, [one]) => send_simkl(t, store, &one.it, &mut report).await.map(|sent| vec![Ok(sent)]),
            (Service::Simkl, many) => send_simkl_many(t, many).await,
            (Service::AniList | Service::MyAnimeList, many) => send_anilist(t, s, store, many).await,
        };
        let outcome = match outcome {
            Err(SendError::Api(e)) if s == Service::Simkl && entries.len() > 1 && !e.is_unauthorized() && !e.is_retryable() => {
                Err(SendError::Unclear(e.to_string()))
            }
            other => other,
        };
        let results: Vec<store::Result<bool>> = match outcome {
            Ok(sent) => {
                let mut missing = Vec::new();
                let results = entries
                    .iter()
                    .zip(sent)
                    .map(|(Entry { it, .. }, sent)| match sent {
                        Ok((label, msg)) => {
                            report.sent = true;
                            let item_id = it.payload.get("item_id").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
                            if let Some(message) = msg {
                                let group = group_of(&it.payload, &message.full());
                                report.successes.push(Success { item_id, label, message, group });
                            }
                            store.mark_done(it.id)
                        }
                        Err(msg) => {
                            let r = store.mark_failed(it.id, &msg, false);
                            missing.push(msg);
                            r
                        }
                    })
                    .collect();
                if let Some(msg) = and_more(&missing) {
                    report.toasts.push(msg.clone());
                    report.errors.push(msg);
                }
                results
            }
            Err(SendError::NotSignedIn) => {
                let msg = format!("not signed in to {}", s.name());
                entries.iter().map(|e| store.mark_failed(e.it.id, &msg, true)).collect()
            }
            Err(SendError::BadPayload(e)) => {
                log::warn!("dropping malformed {} queue entry {}: {e}", s.name(), entries[0].it.id);
                entries.iter().map(|x| store.mark_failed(x.it.id, &e, false)).collect()
            }
            Err(SendError::Permanent(msg)) => {
                if entries.iter().any(|e| is_list_change(&e.it.payload)) {
                    // The app shows it as made: what is there is asked again.
                    match s {
                        Service::AniList | Service::MyAnimeList => t.anilist_moved(),
                        Service::Simkl => t.lookups.forget_simkl(),
                    }
                    report.sent = true;
                }
                report.toasts.push(msg.clone());
                report.errors.push(msg.clone());
                entries.iter().map(|e| store.mark_failed(e.it.id, &msg, false)).collect()
            }
            Err(SendError::Unclear(why)) => {
                log::info!("{} updates at once: {why}; sending them one by one", entries.len());
                for e in entries.into_iter().rev() {
                    queue.push_front(Entry { shares: None, ..e });
                }
                continue;
            }
            Err(SendError::Api(e)) => {
                let msg = describe(s, &e);
                log::info!("{} update {} failed: {e}", s.name(), entries[0].it.id);
                let retry = if e.is_unauthorized() {
                    if t.sign_out_if(s, generation) {
                        report.signed_out.push((s, generation + 1));
                    }
                    // Kept like the NotSignedIn entries: a new sign-in
                    // (retry_now) sends it.
                    true
                } else {
                    if let trackers::Error::RateLimited { retry_after } = &e {
                        t.pause(s, retry_after.unwrap_or(DEFAULT_RATE_PAUSE));
                    } else if let Some(d) = e.retry_after() {
                        t.pause(s, d);
                    }
                    let retry = e.is_retryable();
                    if !retry {
                        report.toasts.push(msg.clone());
                    }
                    report.errors.push(msg.clone());
                    retry
                };
                // Too many requests: the others wait out the pause as they
                // are, like the rest of the queue.
                let tried = if t.paused_for(s).is_some() { 1 } else { entries.len() };
                entries.iter().take(tried).map(|x| store.mark_failed(x.it.id, &msg, retry)).collect()
            }
        };
        for e in results.into_iter().filter_map(Result::err) {
            report
                .errors
                .push(format!("Couldn't update the sync queue: {e}"));
        }
    }
    if !report.errors.is_empty() {
        t.set_last_error(report.errors.last().cloned());
    } else if !report.successes.is_empty() {
        t.set_last_error(None);
    }
    report
}

/// Returns (label, success message).
async fn send_simkl(
    t: &Tracker,
    store: &store::Store,
    it: &store::PendingUpdate,
    report: &mut PassReport,
) -> Result<(String, Option<Said>), SendError> {
    let client = t
        .clients
        .read()
        .ok()
        .and_then(|c| c.simkl.clone())
        .ok_or(SendError::NotSignedIn)?;
    if it.payload.get("rate").is_some() {
        let r = send_simkl_rate(&client, it).await;
        t.lookups.forget_simkl();
        t.lookups.rated.clear();
        return r;
    }
    if is_list_change(&it.payload) {
        let r = send_simkl_change(&client, it).await;
        // Also after a failure: part of it may have arrived.
        t.lookups.forget_simkl();
        t.lookups.rated.clear();
        return r.map(|sent| {
            report.notes.extend(sent.note);
            (sent.label, sent.message)
        });
    }
    let job: SimklJob = it
        .payload_as()
        .map_err(|e| SendError::BadPayload(e.to_string()))?;
    let no_match = || SendError::Permanent(format!("Simkl couldn't find “{}”", job.label));
    if let Some(of) = job.rewatched() {
        let r = send_simkl_rewatch(&client, store, &job.media, of).await;
        t.lookups.forget_simkl();
        let message = match r.map_err(SendError::Api)? {
            Rewatched::Saved(_) => Some(Said::on(Service::Simkl, "Rewatch counted", "")),
            Rewatched::FirstWatch | Rewatched::Planned => Some(Said::watched(Service::Simkl, "", None)),
            Rewatched::NeedsPro => {
                report.needs_pro = true;
                None
            }
            Rewatched::TooSoon | Rewatched::Ignored => {
                log::info!("{}: Simkl didn't count it as watched again", job.label);
                None
            }
            Rewatched::NotFound => return Err(no_match()),
        };
        return Ok((job.label, message));
    }
    let r = client.mark_watched(&job.media).await;
    t.lookups.forget_simkl();
    match r {
        Ok(MarkResult::Added { .. }) => Ok((job.label, Some(Said::watched(Service::Simkl, "", None)))),
        Ok(MarkResult::NotFound) => Err(no_match()),
        Err(e) => Err(SendError::Api(e)),
    }
}

/// Sends something watched as part of the rewatch `of`, or as watched when it
/// is only planned on Simkl.
async fn send_simkl_rewatch(client: &simkl::Client, store: &store::Store, media: &MediaRef, of: (i64, String)) -> trackers::Result<Rewatched> {
    let mut known: SimklRewatches = store.get(SIMKL_REWATCHES).ok().flatten().unwrap_or_default();
    let id = known.id(&of);
    let mut r = client.mark_rewatched(media, id).await?;
    if r == Rewatched::Ignored && id.is_some() {
        // That rewatch may be gone: into the one under way, or a new one.
        r = client.mark_rewatched(media, None).await?;
    }
    match r {
        Rewatched::Saved(Some(new)) if id != Some(new) => {
            known.keep(of, new);
            crate::errors::log_failure("saving a rewatch on Simkl", store.set(SIMKL_REWATCHES, &known));
        }
        // The answer to a free account doesn't say why. A failure here isn't
        // worth sending the update again.
        Rewatched::Ignored if client.user().await.is_ok_and(|u| u.has_rewatches() == Some(false)) => r = Rewatched::NeedsPro,
        _ => {}
    }
    // Simkl did nothing with it: it goes there as it does without rewatches,
    // or something it didn't have yet would be missing.
    if matches!(r, Rewatched::Planned | Rewatched::NeedsPro) && client.mark_watched(media).await? == MarkResult::NotFound {
        return Ok(Rewatched::NotFound);
    }
    Ok(r)
}

/// [`send_simkl`] for several watched updates in one request.
async fn send_simkl_many(t: &Tracker, entries: &[Entry]) -> Result<Vec<Sent>, SendError> {
    let client = t.clients.read().ok().and_then(|c| c.simkl.clone()).ok_or(SendError::NotSignedIn)?;
    let jobs: Vec<SimklJob> = entries
        .iter()
        .map(|e| e.it.payload_as())
        .collect::<store::Result<_>>()
        .map_err(|e| SendError::BadPayload(e.to_string()))?;
    let media: Vec<MediaRef> = jobs.iter().map(|j| j.media.clone()).collect();
    let r = client.mark_all_watched(&media).await;
    t.lookups.forget_simkl();
    let marked = r.map_err(SendError::Api)?;
    if marked.unplaced > 0 {
        return Err(SendError::Unclear(format!("{} not found, without saying which", marked.unplaced)));
    }
    Ok(jobs
        .into_iter()
        .zip(marked.found)
        .map(|(job, found)| match found {
            true => Ok((job.label, Some(Said::watched(Service::Simkl, "", None)))),
            false => Err(format!("Simkl couldn't find “{}”", job.label)),
        })
        .collect())
}

pub(super) fn rewatch_marks(store: &store::Store, s: Service) -> RewatchMarks {
    store.get(rewatches_key(s)).ok().flatten().unwrap_or_default()
}

pub(super) fn mark_rewatch(store: &store::Store, s: Service, media_id: u64, mark: RewatchMark) {
    let mut marks = rewatch_marks(store, s);
    marks.insert(media_id, mark);
    if let Err(e) = store.set(rewatches_key(s), &marks) {
        log::warn!("couldn't save the rewatch of entry {media_id} on {}: {e}", s.name());
    }
}

/// The list editor saved `entry`: a rewatch under way goes on from there. A
/// count raised by hand isn't the rewatch's own, and one set back to
/// Rewatching isn't over.
pub(super) fn rewatch_edited(store: &store::Store, s: Service, entry: &anilist::MediaListEntry) {
    let Some(mut mark) = rewatch_marks(store, s).get(&entry.media_id).copied() else { return };
    mark.repeat = entry.repeat.unwrap_or(0);
    if entry.status == Some(ListStatus::Repeating) {
        mark.begun = true;
        mark.done = false;
    }
    mark_rewatch(store, s, entry.media_id, mark);
}

/// Sends something watched as part of a rewatch (see [`RewatchMarks`]).
async fn send_rewatch(
    s: Service,
    client: &anilist::Client,
    store: &store::Store,
    job: &AniListJob,
    episodes: &[u32],
    seen: Seen,
) -> trackers::Result<SaveOutcome> {
    let media = client.media_to_change(job.media_id).await?;
    let entry = media.media_list_entry.clone();
    let repeat = entry.as_ref().and_then(|e| e.repeat).unwrap_or(0);
    let mut mark = RewatchMark { started: seen.started, repeat, begun: false, done: false };
    match (rewatch_marks(store, s).get(&job.media_id).copied(), entry) {
        // Over, or a newer rewatch has begun: this one came late.
        (Some(old), Some(entry)) if old.started > seen.started || (old.started == seen.started && old.done) => {
            return Ok(SaveOutcome::Unchanged(entry));
        }
        // Counted, but the answer never arrived.
        (Some(old), Some(entry))
            if old.started == seen.started && entry.status == Some(ListStatus::Completed) && repeat > old.repeat =>
        {
            mark_rewatch(store, s, job.media_id, RewatchMark { begun: true, done: true, ..old });
            return Ok(SaveOutcome::Unchanged(entry));
        }
        (Some(old), _) if old.started == seen.started => mark = old,
        // Before sending, so a retry can tell whether it was counted.
        _ => mark_rewatch(store, s, job.media_id, mark),
    }
    let step = RewatchStep {
        episode: if job.movie { None } else { media.furthest(episodes) },
        restart: !mark.begun,
        last: seen.last,
    };
    let out = client.save_rewatch(&media, step).await?;
    let (SaveOutcome::Updated(entry) | SaveOutcome::Unchanged(entry)) = &out;
    let done = entry.status == Some(ListStatus::Completed);
    // Not while the first watch is still on its way there: the entry
    // is completed and opened again later then.
    let begun = mark.begun || done || entry.status == Some(ListStatus::Repeating);
    mark_rewatch(store, s, job.media_id, RewatchMark { begun, done, ..mark });
    Ok(out)
}

/// `s` has nothing for this update.
pub(super) fn no_entry(s: Service, media_id: u64, label: &str) -> SendError {
    SendError::Permanent(match s {
        // The number is AniList's.
        Service::MyAnimeList => format!("MyAnimeList doesn't have “{label}”"),
        _ => format!("{} has no entry {media_id} for “{label}”", s.name()),
    })
}

/// Sends updates of one entry to `s`, AniList or MyAnimeList.
async fn send_anilist(
    t: &Tracker,
    s: Service,
    store: &store::Store,
    entries: &[Entry],
) -> Result<Vec<Sent>, SendError> {
    let client = t.anime_client(s).ok_or(SendError::NotSignedIn)?;
    if let [Entry { it, .. }] = entries {
        if it.payload.get("rate").is_some() {
            return send_anilist_rate(t, s, &client, store, it).await.map(|sent| vec![Ok(sent)]);
        }
        if is_list_change(&it.payload) {
            let job = it.payload_as().map_err(|e| SendError::BadPayload(e.to_string()))?;
            return send_anilist_change(t, s, &client, store, job).await.map(|sent| vec![Ok(sent)]);
        }
        if it.payload.get("complete").is_some() {
            return send_complete(t, s, &client, it).await.map(|sent| vec![Ok(sent)]);
        }
    }
    let jobs: Vec<AniListJob> = entries
        .iter()
        .map(|e| e.it.payload_as())
        .collect::<store::Result<_>>()
        .map_err(|e| SendError::BadPayload(e.to_string()))?;
    let Some(mut job) = jobs.first().cloned() else { return Ok(Vec::new()) };
    let episodes: Vec<u32> = jobs.iter().map(|j| j.episode).collect();
    if let Some(seen) = &mut job.rewatch {
        seen.last = jobs.iter().any(|j| j.rewatch.is_some_and(|r| r.last));
    }
    let all = |msg: Option<Said>| jobs.iter().map(|j| Ok((j.label.clone(), msg.clone()))).collect();
    if !job.movie && job.episode == 0 {
        return Err(SendError::BadPayload("episode 0".into()));
    }
    let r = match job.rewatch {
        Some(seen) => send_rewatch(s, &client, store, &job, &episodes, seen).await,
        None => send_watched(&client, &jobs, &waiting_watched(store, s, job.media_id, entries)).await,
    };
    if let Ok(SaveOutcome::Updated(entry) | SaveOutcome::Unchanged(entry)) = &r {
        t.anilist_saved(s, entry);
    }
    match r {
        Ok(SaveOutcome::Updated(entry)) => {
            let msg = if entry.status == Some(ListStatus::Completed) {
                Said::on(s, "Completed", "")
            } else if entry.status == Some(ListStatus::Repeating) {
                Said::on(s, "Rewatching", &format!(": Ep {}", entry.progress.unwrap_or(job.episode)))
            } else {
                // An episode past the entry's end is saved as its last.
                let there = |j: &AniListJob| entry.progress.map_or(j.episode, |n| n.min(j.episode));
                let watched = |j: &AniListJob| Said::watched(s, &j.label, (!j.movie).then(|| there(j)));
                return Ok(jobs.iter().map(|j| Ok((j.label.clone(), Some(watched(j))))).collect());
            };
            Ok(all(Some(msg)))
        }
        Ok(SaveOutcome::Unchanged(_)) => {
            log::debug!("{} entry {} already up to date", s.name(), job.media_id);
            Ok(all(None))
        }
        // Nothing is wrong: AniList has more, and has it there.
        Err(trackers::Error::NotFound(_)) if s == Service::MyAnimeList && t.connected(Service::AniList) => {
            log::info!("MyAnimeList doesn't have “{}”", job.label);
            Ok(all(None))
        }
        Err(trackers::Error::NotFound(_)) => Err(no_entry(s, job.media_id, &job.label)),
        Err(e) => Err(SendError::Api(e)),
    }
}

/// What to say of the updates that arrived.
pub(super) fn news_of(shown: &[&Success]) -> Option<News> {
    let message = success_toast(shown)?;
    let first = shown.first()?;
    let group = first.group.filter(|_| shown.iter().all(|s| s.group == first.group));
    // Ratings and changes to lists aren't counted with what was watched.
    let about = (group == Some(MessageGroup::Sync)).then(|| {
        let items: std::collections::BTreeSet<String> = shown.iter().map(|s| s.item_id.clone()).collect();
        About::synced(items.into_iter().collect())
    });
    // The episode that just ended may confirm on the up-next card instead of
    // a toast.
    Some(if shown.iter().all(|s| s.item_id == first.item_id) {
        let told = told_of(&shown.iter().map(|s| &s.message).collect::<Vec<_>>());
        let note = in_words(&told);
        News::Tracked { item_id: first.item_id.clone(), title: first.label.clone(), told, note, message, group, about }
    } else {
        News::Synced { message, group, about }
    })
}

async fn apply_report(app: &Arc<impl Host>, t: &Arc<Tracker>, report: &PassReport) {
    for (catalog, id, note) in &report.notes {
        app.tell(News::SimklNote { catalog: *catalog, id: *id, note: note.clone() });
    }
    if report.sent {
        app.tell(News::Sent);
    }
    for &(s, generation) in &report.signed_out {
        if !forget_signed_out(app, t, s, generation).await {
            continue; // connected again (or disconnected) meanwhile
        }
        app.toast(
            format!(
                "{} signed you out. Connect again in Settings to keep syncing.",
                s.name()
            ),
            true,
        );
    }
    if report.signed_out.is_empty() {
        if let Some(msg) = report.toasts.first() {
            app.toast(msg.clone(), true);
        } else {
            // One message says them all, so what is turned off is left out first.
            let shown: Vec<&Success> = report.successes.iter().filter(|s| s.group.is_none_or(|g| app.shows(g))).collect();
            // An offer to undo has told of these already.
            let shown: Vec<&Success> = shown.into_iter().filter(|s| !(s.group == Some(MessageGroup::Sync) && t.was_said(s.message.service, &s.item_id))).collect();
            if let Some(news) = news_of(&shown) {
                app.tell(news);
            }
        }
    }
    t.forget_said(app.store());
    if report.needs_pro {
        // Last: another toast would take the place of what it says.
        app.tell(News::SimklRewatchesNeedPro);
    }
    refresh_sync_status(app, t);
}
