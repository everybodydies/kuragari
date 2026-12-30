//! Deleting from the server. See [`kuragari_core::server_delete`].
//!
//! What was confirmed waits here while its Undo is offered, and is sent after
//! that, or once the app is about to be suspended.

use std::collections::HashMap;
use std::sync::MutexGuard;
use std::time::Duration;

use jellyfin::Client;
use kuragari_core::server_delete::{self, Done, Job, UNDO_SECONDS};
use kuragari_core::tracking::Service;

use crate::{Error, Inner, Kuragari, Result};

/// Something to delete, with the words that ask about it. See
/// `server_delete::Choice`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerDelete {
    /// For [`Kuragari::delete_from_server`].
    pub id: u64,
    /// "Whole show", "Season 2"
    pub label: String,
    pub question: String,
    pub text: String,
    /// "Delete 3 episodes"
    pub button: String,
    /// The name to type first, or "".
    pub to_type: String,
}

/// What was confirmed, while it can be undone.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerDeleteOffer {
    pub id: u64,
    /// "Deleting Caminandes from the server"
    pub message: String,
    pub seconds: u32,
}

/// How it ended.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerDeleted {
    pub message: String,
    pub error: bool,
    /// The item that is gone.
    pub gone: Option<String>,
}

#[derive(Default)]
pub(crate) struct Desk {
    counted: u64,
    /// What was read last, by [`ServerDelete::id`].
    choices: HashMap<u64, Job>,
    /// What was confirmed, with who confirmed it.
    waiting: HashMap<u64, Waiting>,
    /// Are being deleted: no way back.
    sending: usize,
}

struct Waiting {
    job: Job,
    client: Client,
    seerr: Option<seerr::Client>,
    /// Its Undo ended early.
    ended: Option<Early>,
}

#[derive(Clone, Copy)]
enum Early {
    /// The app is about to be suspended: it is sent now.
    Leaving,
    /// Whoever confirmed it signed out, and it needs their session.
    SignedOut,
}

#[uniffi::export]
impl Kuragari {
    /// What can be deleted of a film, show or episode: of a show all of it, then
    /// each season. An error says why nothing can.
    pub async fn server_delete_choices(&self, item_id: String) -> Result<Vec<ServerDelete>> {
        let inner = self.inner.clone();
        self.run(async move {
            let (client, seerr) = (inner.client()?, inner.deleting_seerr());
            let plan = server_delete::plan(&client, seerr.as_ref(), &item_id).await.map_err(Error::failed)?;
            let mut desk = inner.deletes();
            desk.choices.clear();
            let choices = plan.choices.into_iter().map(|c| {
                desk.counted += 1;
                let id = desk.counted;
                desk.choices.insert(id, c.job);
                ServerDelete { id, label: c.label, question: c.question, text: c.text, button: c.button, to_type: c.to_type }
            });
            Ok(choices.collect())
        })
        .await
    }

    /// It was confirmed. Nothing is deleted before
    /// [`Self::finish_server_delete`] has waited for Undo.
    pub fn delete_from_server(&self, id: u64) -> Result<ServerDeleteOffer> {
        let inner = &self.inner;
        let client = inner.client()?;
        let seerr = inner.deleting_seerr();
        let mut desk = inner.deletes();
        let Some(job) = desk.choices.remove(&id) else { return Err(Error::failed("Look again at what is there to delete.")) };
        if desk.waiting.values().any(|w| w.job.item_id == job.item_id) {
            return Err(Error::failed(format!("{} is being deleted already.", job.name)));
        }
        let message = server_delete::offer_text(&job);
        desk.waiting.insert(id, Waiting { job, client, seerr, ended: None });
        Ok(ServerDeleteOffer { id, message, seconds: UNDO_SECONDS })
    }

    /// Undo was tapped. False when it is too late.
    pub fn undo_server_delete(&self, id: u64) -> bool {
        let undone = self.inner.deletes().waiting.remove(&id).is_some();
        self.inner.deletes_moved.notify_waiters();
        undone
    }

    /// Waits for the time of its Undo, then deletes it. `None` if it was undone.
    pub async fn finish_server_delete(&self, id: u64, undo_seconds: u32) -> Option<ServerDeleted> {
        let inner = self.inner.clone();
        let done = self.run(async move {
            let undone = inner.until_deletes(|d| d.waiting.get(&id).is_none_or(|w| w.ended.is_some()));
            // Ends early when it is undone, or sent as the app is left.
            let _ = tokio::time::timeout(Duration::from_secs(undo_seconds.into()), undone).await;
            Ok(inner.send_delete(id).await)
        });
        done.await.unwrap_or_else(|e| Some(ServerDeleted { message: e.to_string(), error: true, gone: None }))
    }

    /// The app is about to be suspended: deletes what waits for its Undo now,
    /// and ends once that is done, or after `seconds`.
    pub async fn finish_server_deletes(&self, seconds: u32) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                inner.end_deletes(Early::Leaving);
                // One that is confirmed after coming back keeps its Undo.
                let all_sent = inner.until_deletes(|d| d.waiting.values().all(|w| w.ended.is_none()) && d.sending == 0);
                let _ = tokio::time::timeout(Duration::from_secs(seconds.into()), all_sent).await;
                Ok(())
            })
            .await;
    }
}

/// Whether the name was typed well enough to delete it.
#[uniffi::export]
pub fn is_name_typed(name: String, typed: String) -> bool {
    server_delete::is_typed(&name, &typed)
}

impl Inner {
    fn deletes(&self) -> MutexGuard<'_, Desk> {
        self.deletes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Seerr, if its account may delete files.
    fn deleting_seerr(&self) -> Option<seerr::Client> {
        let (client, user) = self.seerr_link.signed_in()?;
        user.is_some_and(|u| u.can_manage_requests()).then_some(client)
    }

    /// Nobody can undo any more what waits.
    fn end_deletes(&self, why: Early) {
        for w in self.deletes().waiting.values_mut() {
            w.ended.get_or_insert(why);
        }
        self.deletes_moved.notify_waiters();
    }

    /// The account signed out. What it can still undo isn't deleted.
    pub(crate) fn drop_deletes(&self) {
        self.deletes().choices.clear();
        self.end_deletes(Early::SignedOut);
    }

    /// Waits until `done`, looking again whenever something was undone or sent.
    async fn until_deletes(&self, done: impl Fn(&Desk) -> bool) {
        loop {
            let moved = self.deletes_moved.notified();
            tokio::pin!(moved);
            // Before looking, or one in between would be missed.
            moved.as_mut().enable();
            if done(&self.deletes()) {
                return;
            }
            moved.await;
        }
    }

    async fn send_delete(&self, id: u64) -> Option<ServerDeleted> {
        let Waiting { job, client, seerr, .. } = {
            let mut desk = self.deletes();
            let waiting = desk.waiting.remove(&id)?;
            if matches!(waiting.ended, Some(Early::SignedOut)) {
                return Some(ServerDeleted { message: server_delete::kept_text(&waiting.job), error: true, gone: None });
            }
            desk.sending += 1;
            waiting
        };
        let ended = server_delete::carry_out(&client, seerr.as_ref(), &job).await;
        self.deletes().sending -= 1;
        self.deletes_moved.notify_waiters();
        // They would still have it as in the library. Also after an error: some of it may be gone.
        crate::calendar::lists_moved();
        [Service::AniList, Service::Simkl].into_iter().for_each(crate::lists::moved);
        Some(match ended {
            Ok(done) => ServerDeleted {
                message: server_delete::done_text(&job, done),
                error: false,
                gone: (done == Done::Gone).then_some(job.item_id),
            },
            Err(message) => {
                // Without the title: a log is something people share.
                log::warn!("{}", message.replace(&job.name, &job.item_id));
                ServerDeleted { message, error: true, gone: None }
            }
        })
    }
}
