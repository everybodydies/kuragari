//! Watching a finished title again: [`kuragari_core::rewatch`] with this
//! app's settings and downloads.

use std::sync::Arc;
use std::time::Duration;

use jellyfin::Item;
use kuragari_core::downloads::Before;
use kuragari_core::elsewhere;
use kuragari_core::marking::change::Host as _;
use kuragari_core::marking::later;
use kuragari_core::rewatch::{self as core, Host, Rewatches};
use kuragari_core::tracking::{Host as _, restored};

use crate::marking::MarkDone;
use crate::playback::Playback;
use crate::tracking::RESTORE_WAIT;
use crate::{Inner, Kuragari, Result};

/// How long playback waits to know whether to ask.
const ASK_PATIENCE: Duration = Duration::from_secs(2);

/// What the Rewatch button of a show offers.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RewatchChoice {
    /// `None`: the whole show.
    pub season: Option<String>,
    /// "All seasons", "Season 2".
    pub name: String,
    /// "12 episodes", or empty.
    pub detail: String,
}

impl From<core::Choice> for RewatchChoice {
    fn from(c: core::Choice) -> Self {
        Self { detail: c.detail(), season: c.season, name: c.name }
    }
}

/// "Start a rewatch?", asked before the first episode of a finished show.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RewatchOffer {
    pub series: String,
    pub title: String,
    /// What starting over does.
    pub detail: String,
    /// The likeliest first. Never empty.
    pub choices: Vec<RewatchChoice>,
}

#[uniffi::export]
impl Playback {
    /// What to ask before this plays, `None` for nothing. Only for a title
    /// opened from a page, before the player has it.
    pub async fn rewatch_offer(&self) -> Option<RewatchOffer> {
        // Only the server knows.
        if !self.inner.answers_soon() {
            return None;
        }
        let (inner, client, item) = (self.inner.clone(), self.client.clone(), self.item.clone());
        let keeps = inner.rules().simkl_rewatches;
        let asked = self.rt.spawn(async move { tokio::time::timeout(ASK_PATIENCE, core::offer(&inner, &client, &item, keeps)).await.ok()? });
        let offer = asked.await.inspect_err(|e| log::error!("a request ended early: {e}")).ok()??;
        let detail = offer.detail();
        Some(RewatchOffer { detail, series: offer.series, title: offer.title, choices: offer.choices.into_iter().map(Into::into).collect() })
    }
}

#[uniffi::export]
impl Kuragari {
    /// Starts a show called `title`, or one of its seasons, over. Undo is
    /// offered for `undo_seconds`.
    pub async fn rewatch(&self, series: String, title: String, season: Option<RewatchChoice>, undo_seconds: u32) -> Result<MarkDone> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            later::none_left(&inner, &client, &series).await?;
            let _turn = inner.marking_turn.lock().await;
            // First: a clean-up meanwhile would still take them for watched.
            let hold = inner.hold_downloads_of(std::slice::from_ref(&series));
            let season = season.and_then(|s| Some((s.season?, s.name)));
            let _changing = elsewhere::changing();
            restored(RESTORE_WAIT).await;
            let noted = elsewhere::keep();
            let started = core::start(&inner, &client, &series, season).await?;
            inner.marked_again(started.episodes());
            let message = started.message(&title, inner.syncs_show(&series));
            let undo = Some(inner.offer_rewatch_undo(client, started, noted, hold, undo_seconds));
            Ok(MarkDone { message, error: false, undo })
        })
        .await
    }

    /// A finished film is about to be watched again, from the start.
    pub fn rewatch_film(&self, id: String) {
        core::start_film(&self.inner, &id);
    }
}

impl Inner {
    /// The episode a show goes on with: Jellyfin looks past a season that is
    /// being watched again.
    pub(crate) async fn rewatched_next(self: &Arc<Self>, client: &jellyfin::Client, series: &str) -> Option<Item> {
        core::shown(self, client, series).await.next
    }
}

impl Host for Inner {
    fn store(&self) -> &store::Store {
        &self.store
    }

    fn rewatches(&self) -> &Rewatches {
        &self.rewatches
    }

    fn user_id(&self) -> Option<String> {
        Some(self.session().client.as_ref()?.session()?.user_id)
    }

    fn looks_elsewhere(&self) -> bool {
        elsewhere::looks(self)
    }

    fn look_elsewhere(&self) {
        elsewhere::look_now();
    }

    fn unwatched_here(self: &Arc<Self>, episodes: &[String]) {
        elsewhere::marked(self, episodes, false);
    }

    fn unwatch_downloads(self: &Arc<Self>, episodes: &[String]) -> Vec<Before> {
        Inner::unwatch_downloads(self, episodes)
    }

    fn downloads_not_watched(self: &Arc<Self>, episodes: &[String]) {
        Inner::downloads_not_watched(self, episodes);
    }

    fn downloads_rewatched(self: &Arc<Self>, was: &[Before]) {
        Inner::downloads_rewatched(self, was);
    }

    fn film_again(self: &Arc<Self>, id: &str) {
        self.see_download_again(id);
    }

    fn check_downloads(self: &Arc<Self>) {
        self.check_shows();
    }
}
