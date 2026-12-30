//! What was watched while a service's sign-in had expired. It waits in the
//! queue, and once the service is signed in to again the user is told what is
//! about to be sent. Until that offer ends nothing goes to the service, so
//! Undo means that it is never sent: what a service has can't be put back
//! exactly as it was.

use std::collections::{BTreeSet, HashSet};

use super::*;

/// How often the worker looks whether an offer still holds updates back. Its
/// end wakes it, whenever that is: a message waits while nobody can see it.
const HOLDS: Duration = Duration::from_secs(60);

/// The sign-in of a service ended without the user disconnecting it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(super) struct SignedOut {
    /// When it was signed in to again (unix seconds). It stays until all that
    /// was watched before is matched.
    back: Option<i64>,
}

/// What one service has to do with it.
#[derive(Default)]
pub(super) struct Returning {
    signed_out: Option<SignedOut>,
    offer: Option<Offer>,
    /// The items of offers that ended: that they were sent has been said.
    said: HashSet<String>,
}

struct Offer {
    number: u64,
    items: HashSet<String>,
}

/// Which offer this is, for [`undo_watched`] and [`send_watched_now`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendOffer {
    service: Service,
    number: u64,
}

impl SendOffer {
    #[cfg(test)]
    pub(super) fn latest(t: &Tracker, service: Service) -> Self {
        SendOffer { service, number: t.offers.load(Ordering::SeqCst) }
    }

    /// What to say after Undo.
    pub fn undone(self) -> String {
        format!("Nothing was sent to {}", self.service.name())
    }
}

fn signed_out_key(s: Service) -> String {
    format!("{}.signed_out", s.as_str())
}

/// Whose account it is on a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Who {
    id: Option<u64>,
    pub(super) name: String,
}

impl Who {
    /// The name can be changed there, so it only counts without an id.
    fn is(&self, other: &Who) -> bool {
        match (self.id, other.id) {
            (Some(a), Some(b)) => a == b,
            _ => self.name == other.name,
        }
    }
}

impl From<simkl::User> for Who {
    fn from(u: simkl::User) -> Self {
        Who { id: u.id, name: u.name }
    }
}

impl From<anilist::Viewer> for Who {
    fn from(v: anilist::Viewer) -> Self {
        Who { id: Some(v.id), name: v.name }
    }
}

/// Store key of the account used last, a [`Who`].
fn account_key(s: Service) -> String {
    format!("{}.account", s.as_str())
}

impl Tracker {
    fn returning(&self, s: Service) -> MutexGuard<'_, Returning> {
        self.returning[s.index()].lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Those whose sign-in has expired.
    pub(super) fn expired(&self) -> Services {
        Services::of(|s| !self.connected(s) && self.returning(s).signed_out.is_some())
    }

    /// `s` ended the sign-in.
    pub(super) fn has_expired(&self, s: Service) {
        *self.returning(s) = Returning { signed_out: Some(SignedOut::default()), ..Default::default() };
    }

    /// A sign-in was cancelled. If it followed one that had expired, that is how
    /// things are again.
    pub(super) fn sign_in_cancelled(&self, s: Service) {
        if self.returning(s).signed_out.is_some() {
            self.has_expired(s);
        }
    }

    /// What to say on the card of `s` while it isn't signed in to.
    pub(super) fn label_without(&self, s: Service) -> &'static str {
        if self.expired().has(s) { LABEL_SIGNED_OUT } else { LABEL_NOT_CONNECTED }
    }

    /// How much longer nothing goes to `s`: an offer is up, or it was signed in
    /// to again and [`offer_undo`] has yet to see what waits.
    pub(super) fn held_for(&self, s: Service) -> Option<Duration> {
        let connected = self.connected(s);
        let r = self.returning(s);
        if connected && r.signed_out.is_some_and(|o| o.back.is_none()) {
            return Some(Duration::from_secs(1));
        }
        r.offer.as_ref().map(|_| HOLDS)
    }

    /// Whether the user was told already that this is sent.
    pub(super) fn was_said(&self, s: Service, item_id: &str) -> bool {
        self.returning(s).said.contains(item_id)
    }

    /// Forgets that for what has been sent.
    pub(super) fn forget_said(&self, store: &store::Store) {
        for s in Service::ALL {
            let mut r = self.returning(s);
            if !r.said.is_empty() && let Ok(pending) = store.pending(usize::MAX) {
                let waits: HashSet<String> = pending.iter().filter_map(|p| watched_for(p, s)).map(|w| w.item_id).collect();
                r.said.retain(|id| waits.contains(id));
            }
        }
    }
}

impl Returning {
    fn end_offer(&mut self) {
        if let Some(offer) = self.offer.take() {
            self.said.extend(offer.items);
        }
    }
}

/// Keeps for the next start whether the sign-in of `s` has expired.
pub(super) fn save_signed_out(store: &store::Store, t: &Tracker, s: Service) {
    let known = t.returning(s).signed_out;
    let r = match known {
        Some(known) => store.set(&signed_out_key(s), &known),
        None => store.delete(&signed_out_key(s)).map(|_| ()),
    };
    crate::errors::log_failure("saving that a sign-in has expired", r);
}

pub(super) fn load_signed_out(store: &store::Store, t: &Tracker) {
    for s in Service::ALL {
        t.returning(s).signed_out = store.get(&signed_out_key(s)).unwrap_or_else(|e| {
            log::warn!("couldn't read whether the {} sign-in has expired: {e}", s.name());
            None
        });
    }
}

/// The user disconnected `s`: the next sign-in starts afresh.
pub(super) fn forget_signed_out_state(store: &store::Store, t: &Tracker, s: Service) {
    *t.returning(s) = Returning::default();
    save_signed_out(store, t, s);
    crate::errors::log_failure("forgetting an account", store.delete(&account_key(s)));
}

/// Remembers who is signed in, to tell whether the next one is the same. After
/// an expired sign-in [`offer_undo`] does that.
pub(super) fn note_account(store: &store::Store, t: &Tracker, s: Service, who: &Who) {
    if t.returning(s).signed_out.is_none() {
        crate::errors::log_failure("saving whose account it is", store.set(&account_key(s), who));
    }
}

/// `s` was signed in to by `who` after its sign-in had expired. What waits for
/// somebody else is dropped. Says so if there was any.
pub(super) fn signed_in_by(store: &store::Store, t: &Tracker, s: Service, who: &Who) -> Option<String> {
    let before: Option<Who> = store.get(&account_key(s)).ok().flatten();
    crate::errors::log_failure("saving whose account it is", store.set(&account_key(s), who));
    let before = before.filter(|before| !before.is(who))?;
    let waited = store.pending(usize::MAX).unwrap_or_default().iter().any(|p| p.service == s.as_str() || later_for(p, s).is_some());
    drop_all_waiting(store, s);
    *t.returning(s) = Returning::default();
    save_signed_out(store, t, s);
    waited.then(|| format!("What waited for {} on {} wasn't sent, as this is another account", before.name, s.name()))
}

/// Drops all that waits for the account of `s`.
pub(super) fn drop_all_waiting(store: &store::Store, s: Service) {
    crate::errors::log_failure("clearing the updates of an account", forget_updates(store, s));
    crate::errors::log_failure("clearing the updates still to be matched", drop_later(store, s));
    if s != Service::Simkl {
        drop_season_checks(store, s);
    }
}

/// Something watched that goes to one service.
struct Watched {
    item_id: String,
    label: String,
    at: i64,
}

/// `p` if it says to `s` that something was watched. Not a rating or a
/// change to a list: those were made by hand while it was still signed in to.
fn watched_for(p: &store::PendingUpdate, s: Service) -> Option<Watched> {
    if p.service != s.as_str() {
        return None;
    }
    let (item_id, label, at) = match s {
        Service::Simkl => {
            let job = p.payload_as::<SimklJob>().ok()?;
            (job.item_id, job.label, job.media.watched_at.and_then(|at| i64::try_from(at).ok()))
        }
        Service::AniList | Service::MyAnimeList => {
            let job = p.payload_as::<AniListJob>().ok()?;
            (job.item_id, job.label, job.watched_at)
        }
    };
    Some(Watched { item_id, label, at: at.unwrap_or(p.created_at) })
}

/// When what `p` is about was watched, if it still has to be matched for `s`.
fn later_for(p: &store::PendingUpdate, s: Service) -> Option<i64> {
    if p.service != SERVICE_LATER {
        return None;
    }
    let job = p.payload_as::<LaterJob>().ok().filter(|j| j.services().has(s))?;
    Some(job.finished_at.unwrap_or(p.created_at))
}

/// How long until a service that didn't say whose account it is is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(60);

async fn who(t: &Tracker, s: Service) -> trackers::Result<Who> {
    match s {
        Service::Simkl => t.simkl().ok_or(trackers::Error::Cancelled)?.user().await.map(Who::from),
        Service::AniList | Service::MyAnimeList => t.anime_client(s).ok_or(trackers::Error::Cancelled)?.viewer().await.map(Who::from),
    }
}

/// Offers Undo for what is about to go to a service that was signed in to
/// again. `more`: not everything that is due has been matched yet. Answers
/// whether to match the rest before anything is sent.
pub(super) async fn offer_undo(app: &Arc<impl Host>, t: &Arc<Tracker>, more: bool) -> bool {
    let (mut again, now) = (false, store::unix_now());
    for s in Service::ALL.into_iter().filter(|s| t.connected(*s)) {
        let (state, generation) = {
            let r = t.returning(s);
            let Some(state) = r.signed_out.filter(|_| r.offer.is_none()) else { continue };
            (state, t.generation(s))
        };
        let Some(back) = state.back else {
            if t.paused_by_service(s) {
                continue;
            }
            let who = who(t, s).await;
            if t.generation(s) != generation {
                again = true;
                continue;
            }
            match who {
                Ok(who) => {
                    if let Some(dropped) = signed_in_by(app.store(), t, s, &who) {
                        app.toast(dropped, false);
                        refresh_sync_status(app, t);
                        continue;
                    }
                    if let Some(state) = &mut t.returning(s).signed_out {
                        state.back = Some(now);
                    }
                    save_signed_out(app.store(), t, s);
                    retry_waiting(app, t, s);
                    again = true;
                }
                Err(e) => {
                    t.pause(s, ASK_AGAIN);
                    apply_validation(app, t, s, generation, Err(e)).await;
                }
            }
            continue;
        };
        if more {
            again = true;
            continue;
        }
        let pending = match app.store().pending(usize::MAX) {
            Ok(p) => p,
            Err(e) => {
                log::warn!("couldn't read the sync queue: {e}");
                continue;
            }
        };
        let mut r = t.returning(s);
        let watched: Vec<Watched> = pending.iter().filter_map(|p| watched_for(p, s)).filter(|w| w.at <= back && !r.said.contains(&w.item_id)).collect();
        if watched.is_empty() {
            // Jellyfin may have to answer first for the rest.
            if !pending.iter().any(|p| later_for(p, s).is_some_and(|at| at <= back)) {
                r.signed_out = None;
                drop(r);
                save_signed_out(app.store(), t, s);
            }
            continue;
        }
        let number = t.offers.fetch_add(1, Ordering::SeqCst) + 1;
        r.offer = Some(Offer { number, items: watched.iter().map(|w| w.item_id.clone()).collect() });
        drop(r);
        app.tell(News::SendsWatched { message: about_to_send(s, &watched), offer: SendOffer { service: s, number } });
    }
    again
}

/// Whether the sign-in of `s` has expired, so that what is watched waits for the
/// next one. Not after the user disconnected it.
pub fn has_expired(s: Service) -> bool {
    TRACKER.get().is_some_and(|t| t.expired().has(s))
}

/// Undo: none of what the offer was about is sent. `false` when it ended
/// already.
pub fn undo_watched(app: &Arc<impl Host>, offer: SendOffer) -> bool {
    TRACKER.get().is_some_and(|t| undo_offer(app, t, offer))
}

pub(super) fn undo_offer(app: &Arc<impl Host>, t: &Tracker, offer: SendOffer) -> bool {
    let s = offer.service;
    // Held to the end, so none of it is sent meanwhile.
    let mut r = t.returning(s);
    let Some(items) = r.offer.as_ref().filter(|o| o.number == offer.number).map(|o| o.items.clone()) else { return false };
    let dropped = app.store().pending(usize::MAX).and_then(|pending| {
        for p in pending.iter().filter(|p| watched_for(p, s).is_some_and(|w| items.contains(&w.item_id))) {
            app.store().mark_failed(p.id, "undone", false)?;
        }
        // Matched before counts as done. Marked again, it is matched again.
        app.store().allow_again(SERVICE_LATER, |p| p["item_id"].as_str().is_some_and(|id| items.contains(id)))
    });
    if let Err(e) = dropped {
        log::warn!("couldn't take back what was watched: {e}");
        return false;
    }
    r.offer = None;
    drop(r);
    t.wake.notify_one();
    refresh_sync_status(app, t);
    true
}

/// The offer ended without Undo: it is sent.
pub fn send_watched_now(offer: SendOffer) {
    if let Some(t) = TRACKER.get() {
        end_offer(t, offer);
    }
}

pub(super) fn end_offer(t: &Tracker, offer: SendOffer) {
    let mut r = t.returning(offer.service);
    if r.offer.as_ref().is_some_and(|o| o.number == offer.number) {
        r.end_offer();
        t.wake.notify_one();
    }
}

/// The show that an episode's [`label_of`] names. `None` for a film.
fn show_of(label: &str) -> Option<&str> {
    let (show, code) = label.rsplit_once(' ')?;
    let episode = match code.strip_prefix('S') {
        Some(rest) => rest.split_once('E').filter(|(season, _)| season.parse::<u32>().is_ok())?.1,
        None => code.strip_prefix('E')?,
    };
    episode.split('-').all(|n| n.parse::<u32>().is_ok()).then_some(show)
}

/// "Sending 5 episodes of Frieren and 1 movie to AniList, watched while you
/// were signed out".
fn about_to_send(s: Service, watched: &[Watched]) -> String {
    // A file may be in two entries.
    let mut seen = HashSet::new();
    let labels: Vec<&str> = watched.iter().filter(|w| seen.insert(w.item_id.as_str())).map(|w| w.label.as_str()).collect();
    let what = match labels.as_slice() {
        [one] => (*one).to_owned(),
        _ => {
            let shows: Vec<&str> = labels.iter().filter_map(|l| show_of(l)).collect();
            let films = labels.len() - shows.len();
            let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
            let of = match shows.iter().collect::<BTreeSet<_>>().len() {
                0 | 1 => shows.first().map(|show| (*show).to_owned()).unwrap_or_default(),
                n => format!("{n} series"),
            };
            let episodes = (!shows.is_empty()).then(|| format!("{} of {of}", count(shows.len(), "episode")));
            let films = (films > 0).then(|| count(films, "movie"));
            [episodes, films].into_iter().flatten().collect::<Vec<_>>().join(" and ")
        }
    };
    format!("Sending {what} to {}, watched while you were signed out", s.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(labels: &[&str]) -> String {
        let watched: Vec<Watched> = labels.iter().enumerate().map(|(i, l)| Watched { item_id: i.to_string(), label: (*l).into(), at: 0 }).collect();
        about_to_send(Service::AniList, &watched)
    }

    #[test]
    fn it_says_what_is_sent_and_where() {
        let end = "to AniList, watched while you were signed out";
        for (labels, what) in [
            (&["Frieren S1E5"][..], "Frieren S1E5"),
            (&["Perfect Blue"], "Perfect Blue"),
            (&["Frieren S1E5", "Frieren S1E6-7"], "2 episodes of Frieren"),
            (&["Frieren S1E5", "Mushishi E3"], "2 episodes of 2 series"),
            (&["Frieren S1E5", "Perfect Blue"], "1 episode of Frieren and 1 movie"),
            (&["Perfect Blue", "Apollo 13"], "2 movies"),
        ] {
            assert_eq!(says(labels), format!("Sending {what} {end}"));
        }
    }

    #[test]
    fn only_episodes_name_a_show() {
        assert_eq!(show_of("Frieren S1E5"), Some("Frieren"));
        assert_eq!(show_of("One Piece E1000-1001"), Some("One Piece"));
        for film in ["Perfect Blue", "Plan 9", "Wall E", "S1E5", "Area S51", "Blue E5x"] {
            assert_eq!(show_of(film), None, "{film}");
        }
    }
}
