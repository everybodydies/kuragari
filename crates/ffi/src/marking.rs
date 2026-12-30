//! Marking several episodes of a show at once, with Undo.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use jellyfin::{Client, Item, ItemKind};
use kuragari_core::downloads::{Downloads, Dropped};
use kuragari_core::elsewhere;
use kuragari_core::cards::episode_code;
use kuragari_core::marking::change::{self, Host, Marked, MarkedOne, One, Outcome, Place};
use kuragari_core::marking::{Scope, marked};
use kuragari_core::marking::later::{self, Later};
use kuragari_core::rewatch::Started;
use kuragari_core::versions::ResumePoints;

use crate::downloads::Held;
use crate::{Inner, Kuragari, Result};

/// Counts from here, so an offer's id is none of Seerr's.
const FIRST_OFFER: u64 = 1 << 32;
/// How long an Undo that was tapped can wait for other changes.
const TAKEN_FOR: Duration = Duration::from_secs(120);

/// What to say about a mark, or about its Undo.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MarkDone {
    pub message: String,
    pub error: bool,
    /// For [`Kuragari::undo_mark`], while it can be undone.
    pub undo: Option<u64>,
}

/// The marks that can be undone.
#[derive(Default)]
pub(crate) struct Desk {
    offers: HashMap<u64, Offer>,
    offered: u64,
}

struct Offer {
    back_to: BackTo,
    /// Undo was tapped, and may wait for another change.
    taken: bool,
}

enum BackTo {
    Marks(Marked<Inner>),
    /// One film or episode, marked watched.
    One(Box<One<Inner>>),
    /// Kept until the server is back.
    Later(Later),
    /// `item`, taken out of Continue Watching.
    Resume { item: Box<Item>, client: Client, left_at: ResumePoints, unsent: Dropped },
    /// All of a show or season watched, as before it was started over.
    Finished { client: Client, started: Started, noted: elsewhere::Kept, hold: Option<Held> },
}

#[uniffi::export]
impl Kuragari {
    /// Marks a film, episode, season or show watched or unwatched. Undo is
    /// offered for `undo_seconds`, if not 0, where it can be: for a film or an
    /// episode that wasn't watched or was begun again, and while the server is away. Else the
    /// message is empty.
    pub async fn set_played(&self, id: String, played: bool, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move { inner.mark_one(client, id, played, undo_seconds).await }).await
    }

    /// Marks a whole show, or everything up to and with the episode `up_to`,
    /// earlier seasons too. Undo is offered for `undo_seconds`.
    pub async fn mark_episodes(&self, series: String, up_to: Option<String>, played: bool, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            inner.mark(client, series, up_to.map_or(Scope::Show, Scope::UpTo), played, undo_seconds).await
        })
        .await
    }

    /// Marks every season of a show, Specials aside, with Undo like
    /// [`Self::mark_episodes`].
    pub async fn mark_seasons(&self, series: String, played: bool, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move { inner.mark(client, series, Scope::All, played, undo_seconds).await }).await
    }

    /// Marks one season of a show, with Undo like [`Self::mark_episodes`].
    pub async fn mark_season(&self, series: String, season: String, played: bool, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            // Its name and kind come with its episodes.
            let scope = Scope::Season { id: season, name: String::new(), special: false };
            inner.mark(client, series, scope, played, undo_seconds).await
        })
        .await
    }

    /// Marks the episodes `ids` of a show, with Undo like
    /// [`Self::mark_episodes`].
    pub async fn mark_picked(&self, series: String, ids: Vec<String>, played: bool, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move { inner.mark(client, series, Scope::Picked(ids), played, undo_seconds).await }).await
    }

    /// Takes a title out of Continue Watching: its resume point goes, whether
    /// it was watched stays. Undo is offered for `undo_seconds`.
    pub async fn remove_from_resume(&self, id: String, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            let _turn = inner.marking_turn.lock().await;
            let item = Box::new(client.item(&id).await?);
            let left_at = ResumePoints::of(&client, &item).await;
            let unsent = inner.drop_place(&id);
            let cleared = if left_at.is_empty() {
                // It may be kept with a version that didn't answer.
                client.update_user_data(&id, 0, None, None).await
            } else {
                left_at.clear(&client).await
            };
            if cleared.is_err() {
                inner.unsent_again(&unsent, |_| true);
            }
            cleared?;
            let undo = (!left_at.is_empty() || !unsent.is_empty())
                .then(|| inner.offer_undo(BackTo::Resume { item, client, left_at, unsent }, undo_seconds));
            Ok(MarkDone { message: "Removed from Continue Watching".into(), error: false, undo })
        })
        .await
    }

    /// Undo of this offer still does something. A later mark can end it.
    pub fn can_undo(&self, id: u64) -> bool {
        self.inner.marks().offers.contains_key(&id)
    }

    /// Undo was tapped: the offer stays until [`Self::undo_mark`], which may
    /// have to wait for another change.
    pub fn take_undo(&self, id: u64) {
        if let Some(offer) = self.inner.marks().offers.get_mut(&id) {
            offer.taken = true;
        }
    }

    /// Puts the episodes back as they were.
    pub async fn undo_mark(&self, id: u64, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |_| async move {
            // As it is once it is this one's turn: something may be marked
            // again until then.
            let turn = inner.marking_turn.lock().await;
            let offer = inner.marks().offers.remove(&id);
            let done = match offer.map(|o| o.back_to) {
                Some(BackTo::Marks(marked)) => inner.undo(marked, undo_seconds, turn).await,
                Some(BackTo::One(mut one)) => match change::undo_one(&inner, &mut one, undo_seconds, turn).await {
                    Ok(()) => {
                        inner.release(one.hold);
                        Ok(MarkDone { message: "Put back as it was".into(), error: false, undo: None })
                    }
                    Err(e @ jellyfin::Error::Unauthorized) => Err(e),
                    Err(e) => {
                        log::warn!("couldn't undo a watched mark: {e}");
                        let undo = inner.offer_undo(BackTo::One(one), undo_seconds);
                        Ok(MarkDone { message: "Couldn't put it back. Tap Undo to try again".into(), error: true, undo: Some(undo) })
                    }
                },
                Some(BackTo::Later(kept)) => {
                    drop(turn);
                    Ok(match later::undo(&inner, kept).await {
                        true => MarkDone { message: "Put back as it was".into(), error: false, undo: None },
                        false => MarkDone { message: "Too late to undo that".into(), error: true, undo: None },
                    })
                }
                Some(BackTo::Resume { item, client, left_at, unsent }) => {
                    // Where it stopped on this device needs no server.
                    inner.unsent_again(&unsent, |_| true);
                    match left_at.restore(&client).await {
                        Ok(()) => Ok(MarkDone { message: "Put back as it was".into(), error: false, undo: None }),
                        Err(e @ jellyfin::Error::Unauthorized) => Err(e),
                        Err(e) => {
                            log::warn!("couldn't put back a resume point: {e}");
                            // Nobody else knows where it was.
                            let undo = inner.offer_undo(BackTo::Resume { item, client, left_at, unsent }, undo_seconds);
                            Ok(MarkDone { message: "Couldn't put it back. Tap Undo to try again".into(), error: true, undo: Some(undo) })
                        }
                    }
                }
                Some(BackTo::Finished { client, started, noted, hold }) => {
                    change::undo_rewatch(&inner, &client, &started, &noted, turn).await?;
                    inner.release(hold);
                    Ok(MarkDone { message: "Put back as it was".into(), error: false, undo: None })
                }
                None => Ok(MarkDone { message: "Too late to undo that".into(), error: true, undo: None }),
            };
            // They showed what was marked.
            inner.show_downloads_again();
            done
        })
        .await
    }
}

impl Inner {
    fn marks(&self) -> MutexGuard<'_, Desk> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A message offers to undo a mark, or an Undo has yet to end.
    pub(crate) fn offers_undo(&self) -> bool {
        !self.marks().offers.is_empty()
    }

    /// The server's and the user's id of whoever is signed in.
    fn account(&self) -> Option<(String, String)> {
        self.client().ok().and_then(|c| c.session()).map(|s| (s.server_id, s.user_id))
    }

    /// Whoever is signed in marked these as watched, and can still undo it:
    /// the downloads haven't heard of it yet.
    pub(crate) fn watched_with_undo(&self) -> HashSet<String> {
        let account = self.account();
        let mut ids = HashSet::new();
        for offer in self.marks().offers.values() {
            match &offer.back_to {
                BackTo::Marks(marked) if marked.played && marked.is_done() && marked.account() == account => ids.extend(marked.ids()),
                BackTo::One(one) if one.is_watched() && one.account() == account => {
                    ids.insert(one.id.clone());
                }
                _ => {}
            }
        }
        ids
    }

    async fn mark_one(self: &Arc<Self>, client: Client, id: String, played: bool, undo_seconds: u32) -> jellyfin::Result<MarkDone> {
        // Nobody was asked: without the resume point there would be no way back.
        let place = if played && undo_seconds > 0 { Place::Needed } else { Place::Goes };
        let one = match change::mark_one(self, client, id, played, place, undo_seconds).await? {
            MarkedOne::Now(one) => one,
            MarkedOne::Later(kept) => {
                let message = kept.message.clone();
                let undo = (undo_seconds > 0).then_some(kept).map(|kept| self.offer_undo(BackTo::Later(kept), undo_seconds));
                if undo.is_none() {
                    self.send_soon();
                }
                return Ok(MarkDone { message, error: false, undo });
            }
        };
        // Of a season or show, what each episode was isn't kept. One that was
        // watched already can have been begun again.
        let title = one.item.as_ref().filter(|i| !i.played() || one.resumes()).and_then(|i| match i.kind {
            // Its name can say too much.
            ItemKind::Episode => Some(episode_code(i)),
            ItemKind::Movie | ItemKind::Video | ItemKind::Trailer | ItemKind::MusicVideo => Some(i.name.clone()),
            _ => None,
        });
        if let Some(title) = title {
            let undo = self.offer_undo(BackTo::One(Box::new(one)), undo_seconds);
            return Ok(MarkDone { message: marked(&title, played), error: false, undo: Some(undo) });
        }
        self.marked_downloads(std::slice::from_ref(&one.id), played);
        self.release(one.hold);
        Ok(MarkDone { message: String::new(), error: false, undo: None })
    }

    async fn mark(self: &Arc<Self>, client: Client, series: String, scope: Scope, played: bool, undo_seconds: u32) -> jellyfin::Result<MarkDone> {
        let (message, error, marked) = match change::mark(self, client, series, scope, played, undo_seconds).await? {
            Outcome::Nothing => return Ok(MarkDone { message: "Nothing left to change there".into(), error: false, undo: None }),
            Outcome::Later(kept) => {
                let message = kept.message.clone();
                return Ok(MarkDone { message, error: false, undo: Some(self.offer_undo(BackTo::Later(kept), undo_seconds)) });
            }
            Outcome::Done(message, marked) => (message, false, marked),
            Outcome::Partly(marked) => (format!("{}: tap Undo to put them back", change::partly(played)), true, marked),
        };
        Ok(MarkDone { message, error, undo: Some(self.offer_undo(BackTo::Marks(marked), undo_seconds)) })
    }

    async fn undo(self: &Arc<Self>, marked: Marked<Inner>, undo_seconds: u32, turn: change::Turn<'_>) -> jellyfin::Result<MarkDone> {
        Ok(match change::undo(self, marked, undo_seconds, turn).await? {
            None => MarkDone { message: "Put back as it was".into(), error: false, undo: None },
            Some(left) => {
                let undo = Some(self.offer_undo(BackTo::Marks(left), undo_seconds));
                MarkDone { message: "Couldn't undo all of it. Tap Undo to try again".into(), error: true, undo }
            }
        })
    }

    pub(crate) fn offer_rewatch_undo(self: &Arc<Self>, client: Client, started: Started, noted: elsewhere::Kept, hold: Option<Held>, undo_seconds: u32) -> u64 {
        self.offer_undo(BackTo::Finished { client, started, noted, hold }, undo_seconds)
    }

    fn offer_undo(self: &Arc<Self>, back_to: BackTo, undo_seconds: u32) -> u64 {
        let id = {
            let mut desk = self.marks();
            desk.offered += 1;
            let id = FIRST_OFFER + desk.offered;
            desk.offers.insert(id, Offer { back_to, taken: false });
            id
        };
        // They show what was marked, though they hear of it later.
        self.show_downloads_again();
        let inner = self.clone();
        self.rt.spawn(async move {
            // The message comes up a little after this starts.
            tokio::time::sleep(Duration::from_secs(u64::from(undo_seconds) + 1)).await;
            if inner.marks().offers.get(&id).is_some_and(|m| m.taken) {
                // Not for ever: signed out meanwhile, nobody comes for it.
                tokio::time::sleep(TAKEN_FOR).await;
            }
            // Until it is known what was marked, nothing is compared.
            let _changing = elsewhere::changing();
            let turn = inner.marking_turn.lock().await;
            let offer = inner.marks().offers.remove(&id);
            match offer.map(|o| o.back_to) {
                Some(BackTo::Marks(marked)) => change::settle(&inner, marked, turn).await,
                Some(BackTo::One(one)) => {
                    // Else the downloads of someone else would be told.
                    if one.is_watched() && one.account() == inner.account() {
                        inner.marked_downloads(std::slice::from_ref(&one.id), true);
                    }
                    inner.release(one.hold);
                }
                Some(BackTo::Finished { hold, .. }) => inner.release(hold),
                Some(BackTo::Later(kept)) => {
                    drop(kept);
                    inner.send_soon();
                }
                Some(BackTo::Resume { .. }) | None => {}
            }
        });
        id
    }
}

impl Host for Inner {
    type Hold = Option<Held>;

    fn marking_turn(&self) -> &tokio::sync::Mutex<()> {
        &self.marking_turn
    }

    fn hold(self: &Arc<Self>, ids: &[String]) -> Self::Hold {
        self.hold_downloads_of(ids)
    }

    fn release(self: &Arc<Self>, hold: Self::Hold) {
        if let Some(hold) = hold {
            hold.release_later();
        }
    }

    fn drop_unsent(self: &Arc<Self>, ids: &[String], played: bool) -> Dropped {
        Inner::drop_unsent(self, ids, played)
    }

    fn drop_place(self: &Arc<Self>, id: &str) -> Dropped {
        Inner::drop_place(self, id)
    }

    fn unsent_again(self: &Arc<Self>, dropped: &Dropped, undone: impl Fn(&str) -> bool) {
        Inner::unsent_again(self, dropped, undone);
    }

    fn downloads_marked(self: &Arc<Self>, ids: &[String], played: bool) {
        self.marked_downloads(ids, played);
    }

    fn marked_again(&self, ids: &[String]) {
        let mut desk = self.marks();
        for offer in desk.offers.values_mut() {
            if let BackTo::Marks(marked) = &mut offer.back_to {
                marked.forget(ids);
            }
        }
        let ends = |o: &Offer| match &o.back_to {
            BackTo::One(one) => one.is_in(ids),
            BackTo::Resume { item, .. } => change::is_in(item, ids),
            _ => false,
        };
        let over: Vec<Offer> = desk.offers.extract_if(|_, o| ends(o)).map(|(_, o)| o).collect();
        drop(desk);
        // Whoever marked it now holds its download too.
        drop(over);
    }

    fn downloads(&self) -> Option<&Downloads> {
        self.download_list()
    }

    fn watching_again(self: &Arc<Self>) {
        self.finished_again();
    }

    fn downloads_changed(self: &Arc<Self>) {
        self.save_downloads();
    }

    fn send_soon(&self) {
        self.sync_soon();
    }

    fn newly_watched(self: &Arc<Self>, items: &[Item]) {
        self.marks_heard(items);
    }

    /// iOS may suspend the app right after a mark.
    fn look_tells(&self) -> bool {
        false
    }
}
