//! Changes made in a list editor while the service can't take them. They
//! wait in the queue as what the user changed, not as what to send: only
//! once the service answers again is it known what it has by then.

use crate::dates::{self, Date};

use super::*;
use crate::list_entry::{self, COMPLETED, Form, ListChange};

/// A title on one of the services' lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListTitle {
    AniList(u64),
    /// By its AniList id too.
    MyAnimeList(u64),
    Simkl { catalog: simkl::Catalog, title: SimklTitleRef },
}

impl ListTitle {
    /// The entry of an anime on `s`, one of [`Service::ANIME`].
    pub fn anime(s: Service, media_id: u64) -> Self {
        if s == Service::MyAnimeList { ListTitle::MyAnimeList(media_id) } else { ListTitle::AniList(media_id) }
    }

    fn anime_id(&self) -> Option<u64> {
        match self {
            ListTitle::AniList(id) | ListTitle::MyAnimeList(id) => Some(*id),
            ListTitle::Simkl { .. } => None,
        }
    }

    pub fn service(&self) -> Service {
        match self {
            ListTitle::AniList(_) => Service::AniList,
            ListTitle::MyAnimeList(_) => Service::MyAnimeList,
            ListTitle::Simkl { .. } => Service::Simkl,
        }
    }

    /// The id of its page and card.
    pub fn page_id(&self) -> String {
        match self {
            ListTitle::AniList(id) => format!("al:{id}"),
            ListTitle::MyAnimeList(id) => format!("mal:{id}"),
            ListTitle::Simkl { catalog, title } => simkl_page_id(*catalog, title.simkl),
        }
    }

    /// One change waits per title. A status line only knows a show from a
    /// film, and calls anime a show, so the key does too.
    fn key(&self) -> String {
        match self {
            ListTitle::AniList(id) | ListTitle::MyAnimeList(id) => anilist_change_key(self.service(), *id),
            ListTitle::Simkl { catalog, title } => simkl_change_key(*catalog, title.simkl),
        }
    }
}

fn anilist_change_key(s: Service, media_id: u64) -> String {
    format!("{}:list:{media_id}", s.as_str())
}

fn simkl_change_key(catalog: simkl::Catalog, id: u64) -> String {
    let kind = if catalog == simkl::Catalog::Movie { "movie" } else { "show" };
    format!("{}:list:{kind}:{id}", store::SERVICE_SIMKL)
}

/// Queue payload of a change. The `change` key tells it from the other
/// updates of the same service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ListJob {
    /// Its page id, so that messages about different titles stay apart.
    pub(super) item_id: String,
    pub(super) label: String,
    pub(super) title: ListTitle,
    pub(super) change: ListChange,
}

const WATCHED_SINCE: &str = "because more of it was watched since";
const ON_ANOTHER: &str = "on another list because it isn't over yet";

/// Whether a message says that a change went another way than the user asked.
pub(super) fn went_otherwise(message: &str) -> bool {
    message.ends_with(ON_ANOTHER) || message.ends_with(WATCHED_SINCE)
}

fn kept_on(s: Service) -> Said {
    Said::on(s, "Kept", &format!(", {WATCHED_SINCE}"))
}

pub(super) fn is_list_change(p: &serde_json::Value) -> bool {
    p.get("change").is_some()
}

fn job_of(p: &store::PendingUpdate) -> Option<ListJob> {
    if is_list_change(&p.payload) { p.payload_as().ok() } else { None }
}

/// For a list change: what tells of an update whether it says that something
/// of the title was watched, and then whether that was before the change. By
/// when it happened: what was watched offline is queued later, and so is a
/// change that got another score. `None` for any other update.
pub(super) fn watched_before(change: &store::PendingUpdate) -> Option<impl Fn(&store::PendingUpdate) -> Option<bool>> {
    let ListJob { title, change: ListChange { at, .. }, .. } = job_of(change)?;
    let id = change.id;
    Some(move |p: &store::PendingUpdate| {
        if p.service != title.service().as_str() {
            return None;
        }
        let watched_at = match &title {
            ListTitle::AniList(id) | ListTitle::MyAnimeList(id) => p.payload_as::<AniListJob>().ok().filter(|j| j.media_id == *id)?.watched_at,
            ListTitle::Simkl { title, .. } => {
                let job = p.payload_as::<SimklJob>().ok().filter(|j| is_watched_part(title, j))?;
                job.media.watched_at.and_then(|at| i64::try_from(at).ok())
            }
        };
        Some((watched_at.unwrap_or(p.created_at), p.id) < (at, id))
    })
}

const NOT_RUNNING: &str = "tracking isn't running";

/// How a service's part of a change ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    Through,
    /// The service is down: it goes there later.
    Waits,
}

/// Makes a change to the anime `media_id` on `s` right away, or keeps it for
/// later when the service is down. `change` has to include one waiting
/// already, as in [`change_later`].
pub async fn change_now(app: &Arc<impl Host>, s: Service, media_id: u64, label: &str, change: ListChange) -> Result<Went, String> {
    let t = TRACKER.get().ok_or(NOT_RUNNING)?;
    let title = ListTitle::anime(s, media_id);
    let scored = change.score().or(change.now.is_none().then_some(None));
    let job = ListJob { item_id: title.page_id(), label: label.to_owned(), change, title };
    let sent = match t.anime_client(s) {
        Some(client) => send_anilist_change(t, s, &client, app.store(), job.clone()).await,
        None => Err(SendError::NotSignedIn),
    };
    match sent {
        Ok((_, kept)) if job.change.now.is_none() && kept.as_ref().is_some_and(|k| went_otherwise(&k.full())) => Err(format!("{}.", kept.map(|k| k.full()).unwrap_or_default())),
        Ok(_) => {
            drop_anilist_change(app, s, media_id);
            if job.change.now.is_none() {
                gone_from_anilist(app, s, media_id);
            } else {
                drop_completions_of(app, s, media_id);
            }
            if let Some(score) = scored {
                anilist_scored(app, s, media_id, score);
            }
            Ok(Went::Through)
        }
        Err(SendError::Api(e)) if e.is_retryable() => {
            log::info!("a change on {} waits: {e}", s.name());
            change_later(app, job.title, label, job.change).map(|()| Went::Waits)
        }
        Err(SendError::Api(e)) => Err(describe(s, &e)),
        Err(SendError::NotSignedIn) => Err(crate::lists::editor::connect(s).to_owned()),
        Err(SendError::Permanent(why) | SendError::BadPayload(why) | SendError::Unclear(why)) => Err(why),
    }
}

/// Keeps a change for when the service answers again. It takes the place of
/// one waiting already, so `change` has to include that (see
/// [`waiting_change`]). What else waits for the title and would undo it goes.
pub fn change_later(app: &Arc<impl Host>, title: ListTitle, label: &str, change: ListChange) -> Result<(), String> {
    let Some(t) = TRACKER.get() else { return Err(NOT_RUNNING.into()) };
    let (removed, scored) = (change.now.is_none(), change.score());
    let job = ListJob { item_id: title.page_id(), label: label.to_owned(), change, title: title.clone() };
    app.store()
        .enqueue_replacing(title.service().as_str(), &title.key(), &job)
        .map_err(|e| format!("Couldn't keep the change: {e}"))?;
    let service = title.service();
    match &title {
        ListTitle::AniList(id) | ListTitle::MyAnimeList(id) if removed => gone_from_anilist(app, service, *id),
        ListTitle::AniList(id) | ListTitle::MyAnimeList(id) => {
            if let Some(score) = scored {
                anilist_scored(app, service, *id, score);
            }
            drop_completions_of(app, service, *id);
        }
        ListTitle::Simkl { title, .. } => simkl_edited(app, title, scored.is_some(), removed),
    }
    t.wake.notify_one();
    refresh_sync_status(app, t);
    Ok(())
}

/// The change to the entry of an anime on `s` that waits to be sent.
pub fn waiting_anilist_change(store: &store::Store, s: Service, media_id: u64) -> Option<ListChange> {
    waiting_change(store, &anilist_change_key(s, media_id))
}

/// The same for a title on Simkl.
pub fn waiting_simkl_change(store: &store::Store, catalog: simkl::Catalog, id: u64) -> Option<ListChange> {
    waiting_change(store, &simkl_change_key(catalog, id))
}

fn waiting_change(store: &store::Store, key: &str) -> Option<ListChange> {
    job_of(&store.pending_by_key(key).ok()??).map(|j| j.change)
}

/// Every change that waits for `service`.
pub fn waiting_changes(store: &store::Store, service: Service) -> Vec<(ListTitle, ListChange)> {
    let pending = store.pending(usize::MAX).unwrap_or_else(|e| {
        log::warn!("couldn't read the sync queue: {e}");
        Vec::new()
    });
    pending.iter().filter(|p| p.service == service.as_str()).filter_map(job_of).map(|j| (j.title, j.change)).collect()
}

/// How many changes and ratings made by hand wait for `service`. For AniList:
/// for the service whose entries are shown as the anime list.
pub fn waiting_count(store: &store::Store, service: Service) -> usize {
    let service = if service == Service::AniList { anime_service() } else { service };
    let pending = store.pending(usize::MAX).unwrap_or_else(|e| {
        log::warn!("couldn't read the sync queue: {e}");
        Vec::new()
    });
    pending.iter().filter(|p| p.service == service.as_str() && (is_list_change(&p.payload) || p.payload.get("rate").is_some())).count()
}

/// `service` answers: list changes waiting for it go out now.
pub fn service_answers(app: &Arc<impl Host>, service: Service) {
    let Some(t) = TRACKER.get() else { return };
    if waiting_changes(app.store(), service).is_empty() {
        return;
    }
    if let Err(e) = app.store().retry_now(Some(service.as_str()), store::unix_now()) {
        log::warn!("retry_now failed: {e}");
    }
    t.wake.notify_one();
}

/// The title was changed on the service itself, by what the user saw in the
/// editor: a change still waiting is part of that, or was taken back.
pub(super) fn drop_change(store: &store::Store, about: impl Fn(&ListTitle) -> bool) -> bool {
    let pending = store.pending(usize::MAX).unwrap_or_default();
    let mut dropped = false;
    for p in pending {
        if job_of(&p).is_some_and(|j| about(&j.title)) {
            crate::errors::log_failure("dropping a waiting list change", store.mark_done(p.id));
            dropped = true;
        }
    }
    dropped
}

/// The change waiting for this entry on `s` isn't wanted any more.
pub fn drop_anilist_change(app: &Arc<impl Host>, s: Service, media_id: u64) {
    if drop_change(app.store(), |t| *t == ListTitle::anime(s, media_id))
        && let Some(t) = TRACKER.get()
    {
        refresh_sync_status(app, t);
    }
}

/// The same for a title on Simkl.
pub fn drop_simkl_change(app: &Arc<impl Host>, catalog: simkl::Catalog, id: u64) {
    let key = simkl_change_key(catalog, id);
    if drop_change(app.store(), |t| t.key() == key)
        && let Some(t) = TRACKER.get()
    {
        refresh_sync_status(app, t);
    }
}

/// A newer score was given with the Rate button: a waiting change keeps the
/// rest of what it has.
pub(super) fn rated_since(store: &store::Store, service: Service, about: impl Fn(&ListTitle) -> bool) -> store::Result<()> {
    let of = |p: &serde_json::Value| {
        let job = if is_list_change(p) { serde_json::from_value::<ListJob>(p.clone()).ok() } else { None };
        job.filter(|j| j.change.score().is_some() && about(&j.title))
    };
    if !waiting_changes(store, service).iter().any(|(title, change)| change.score().is_some() && about(title)) {
        return Ok(());
    }
    store.revise(service.as_str(), |p| of(p).is_some(), |old| {
        let Some(mut job) = of(&old.payload) else { return Vec::new() };
        let Some(now) = &mut job.change.now else { return Vec::new() };
        now.score = job.change.was.score;
        if *now == job.change.was {
            return Vec::new();
        }
        let payload = serde_json::to_value(&job).unwrap_or_else(|_| old.payload.clone());
        vec![store::Revised { service: old.service.clone(), dedupe_key: old.dedupe_key.clone(), payload }]
    })
}

/// What came of a change, for the message about it.
fn sent(job: ListJob, what: Option<Said>) -> Result<(String, Option<Said>), SendError> {
    Ok((job.label, what))
}

fn refused(job: &ListJob, why: &str) -> SendError {
    SendError::Permanent(format!("Couldn't change “{}” on {}. {why}", job.label, job.title.service().name()))
}

/// What the service says about the title rather than about itself.
fn failed(job: &ListJob, e: trackers::Error) -> SendError {
    match e {
        trackers::Error::NotFound(_) => refused(job, "It isn't there any more."),
        trackers::Error::InvalidInput(why) => refused(job, &format!("It wasn't accepted: {why}.")),
        e => SendError::Api(e),
    }
}

/// The user's day when the change was made.
fn day_of(change: &ListChange) -> Date {
    dates::at(change.at).unwrap_or_else(dates::now).date()
}

/// Sends a change of an entry on `s`, AniList or MyAnimeList.
pub(super) async fn send_anilist_change(
    t: &Tracker,
    s: Service,
    client: &anilist::Client,
    store: &store::Store,
    job: ListJob,
) -> Result<(String, Option<Said>), SendError> {
    let Some(media_id) = job.title.anime_id() else { return Err(SendError::BadPayload("no anime".into())) };
    let media = client.entry(media_id).await.map_err(|e| failed(&job, e))?;
    let there = list_entry::form_of(media.entry.as_ref());
    let Some(to) = job.change.onto(&there) else {
        let Some(entry) = media.entry else { return sent(job, None) };
        if job.change.watched_since(&there) {
            // It was shown as gone.
            t.anilist_saved(s, &entry.summary(media_id));
            return sent(job, Some(kept_on(s)));
        }
        client.delete_entry(entry.id).await.map_err(|e| failed(&job, e))?;
        t.lookups.forget_anilist_entries();
        return sent(job, Some(Said::removed(s)));
    };
    if job.change.was.status >= 0 && media.entry.is_none() {
        return Err(refused(&job, "It is no longer on your list."));
    }
    let mut to = to.at_most(media.episodes);
    if job.change.completes_blind()
        && let Some(total) = media.episodes
    {
        to.progress = total.to_string();
    }
    let edit = list_entry::diff(&there, &to, media.episodes).map_err(|why| refused(&job, &why))?;
    if edit.is_empty() {
        return sent(job, None);
    }
    let entry = client.save_entry(media_id, media.entry.map(|e| e.id), &edit).await.map_err(|e| failed(&job, e))?;
    let entry = entry.summary(media_id);
    if edit.score.is_some() {
        keep_score(store, &anilist_rate_key(s, media_id), edit.score.filter(|s| *s > 0));
    }
    rewatch_edited(store, s, &entry);
    t.anilist_saved(s, &entry);
    sent(job, Some(Said::on(s, "Saved", "")))
}

/// What Simkl took of a change, and the note that was in it.
pub(super) struct SimklSent {
    pub(super) label: String,
    pub(super) message: Option<Said>,
    pub(super) note: Option<(simkl::Catalog, u64, String)>,
}

/// Sends a change of a title on Simkl.
pub(super) async fn send_simkl_change(client: &simkl::Client, it: &store::PendingUpdate) -> Result<SimklSent, SendError> {
    let job: ListJob = it.payload_as().map_err(|e| SendError::BadPayload(e.to_string()))?;
    let ListTitle::Simkl { catalog, title } = &job.title else { return Err(SendError::BadPayload("not Simkl's".into())) };
    let (catalog, id) = (*catalog, title.simkl);
    let progress = client.progress(catalog, id).await.map_err(|e| failed(&job, e))?;
    let known = list_entry::simkl::Known {
        movie: catalog == simkl::Catalog::Movie,
        film: title.film,
        seasons: title.seasons,
        ids: title.ids.clone(),
        progress,
        begun: false,
    };
    // Asking for the score and note takes the whole library. What the editor
    // showed does as well: these go out only if the user changed them.
    let was = &job.change.was;
    let there = Form { score: was.score, notes: was.notes.clone(), ..list_entry::simkl::form_of(&known, None) };
    let done = |label: &str, message: Option<Said>| SimklSent { label: label.to_owned(), message, note: None };
    let Some(to) = job.change.onto(&there) else {
        if known.progress.list.is_none() && known.watched() == 0 {
            return Ok(done(&job.label, None));
        }
        if job.change.watched_since(&there) {
            return Ok(done(&job.label, Some(kept_on(Service::Simkl))));
        }
        client.remove_entry(catalog, id).await.map_err(|e| failed(&job, e))?;
        return Ok(done(&job.label, Some(Said::removed(Service::Simkl))));
    };
    if was.status >= 0 && there.status < 0 {
        return Err(refused(&job, "It is no longer on your list."));
    }
    let day = day_of(&job.change);
    let mut to = if known.movie { to } else { to.at_most(u32::try_from(known.markable()).ok()) };
    if job.change.completes_blind() && !known.movie {
        to.progress = known.markable().to_string();
    }
    if job.change.unread && to.status == COMPLETED && there.status != COMPLETED {
        // The editor couldn't tell what was watched when.
        to.finished = list_entry::simkl::day_text(known.finish_day(day));
    }
    let mut edit = list_entry::simkl::diff(&there, &to, &known, day).map_err(|why| refused(&job, &why))?;
    if edit.is_empty() {
        return Ok(done(&job.label, None));
    }
    if edit.watched_at.is_none() {
        // Simkl would take the time it hears of it.
        edit.watched_at = dates::text(job.change.at);
    }
    let note = edit.note.clone();
    let asked = edit.list;
    let list = client.save_entry(catalog, id, &mut edit).await.map_err(|e| failed(&job, e))?;
    let more = match (asked, list) {
        (Some(asked), Some(list)) if asked != list => format!(", {ON_ANOTHER}"),
        _ => String::new(),
    };
    let message = Said::on(Service::Simkl, "Saved", &more);
    Ok(SimklSent { note: note.map(|n| (catalog, id, n)), ..done(&job.label, Some(message)) })
}

#[cfg(test)]
mod tests;
