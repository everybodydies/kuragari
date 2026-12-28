//! MyAnimeList beside AniList in the list editor. Both cut anime the same
//! way, so what is changed on AniList's form goes to MyAnimeList too, with
//! dates, rewatches and notes. The form stays AniList's.

use super::*;
use crate::list_entry::both::Beside;
use crate::lists::standing_of;
use crate::tracking::{self, Went};

/// The entry on MyAnimeList beside the one in the form.
#[derive(Clone)]
pub struct OnMal {
    pub media_id: u64,
    /// What a change starts from. A change that waits is on top of it in
    /// `beside`.
    was: Form,
    pub source: Source,
    pub beside: Beside,
}

impl OnMal {
    /// Whether an editor of `own`'s entry changes MyAnimeList too.
    pub fn is_wanted(own: Service) -> bool {
        own == Service::AniList && tracking::mal_goes_along()
    }

    /// `None` when MyAnimeList doesn't have the anime.
    pub async fn read(app: &Arc<impl Host>, media_id: u64, device: &str) -> Result<Option<OnMal>, String> {
        let client = tracking::anime_client(Service::MyAnimeList).ok_or(CONNECT_MAL)?;
        let waiting = tracking::waiting_anilist_change(app.store(), Service::MyAnimeList, media_id);
        let waits = waiting.is_some();
        let (was, there, source, total) = match client.entry(media_id).await {
            Ok(m) => {
                let was = form_of(m.entry.as_ref());
                let there = once_sent(was.clone(), waiting.as_ref(), false);
                (was, there, Source { waiting: waits, ..Source::default() }, m.episodes)
            }
            Err(Error::NotFound(_)) => return Ok(None),
            Err(e) if e.is_retryable() => {
                log::info!("MyAnimeList entry {media_id}: {e}");
                let source = Source { down: true, unread: waiting.as_ref().is_none_or(|c| c.unread), waiting: waits };
                let was = waiting.as_ref().map_or_else(blank, |c| c.was.clone());
                (was, once_sent(blank(), waiting.as_ref(), true), source, None)
            }
            Err(e) => return Err(tracker_error(Service::MyAnimeList, &e, device)),
        };
        let beside = Beside { service: Service::MyAnimeList, there, total: total.unwrap_or(0), out: total, ..Beside::default() };
        Ok(Some(OnMal { media_id, was, source, beside }))
    }

    /// AniList's entry is known. While MyAnimeList is down, it passes for the
    /// one there: only what is changed is sent, once that is read.
    pub fn beside_form(&mut self, was: &Form) {
        if self.source.down && !self.source.waiting {
            self.was.clone_from(was);
            self.beside.there.clone_from(was);
        }
    }

    /// Makes the entry say `now`, or takes it off. `None`: there was nothing
    /// to change.
    pub async fn send(self, app: &Arc<impl Host>, title: &str, now: Option<Form>) -> Result<Option<Did>, String> {
        let listed = self.beside.there.status >= 0;
        let status = now.as_ref().map(|f| standing_of(f).map_or(ListStatus::Planning, |s| s.0));
        let change = ListChange { was: self.was, now, unread: self.source.unread, at: store::unix_now() };
        if change.is_empty() || (change.now.is_none() && change.was.status < 0) {
            // The change that waited isn't wanted after all.
            let waiting = tracking::waiting_anilist_change(app.store(), Service::MyAnimeList, self.media_id);
            tracking::drop_anilist_change(app, Service::MyAnimeList, self.media_id);
            if waiting.is_some_and(|c| rescored(&c)) {
                let score = u8::try_from(change.was.score).ok().filter(|s| *s > 0);
                tracking::anilist_scored(app, Service::MyAnimeList, self.media_id, score);
            }
            return Ok(None);
        }
        let went = tracking::change_now(app, Service::MyAnimeList, self.media_id, title, change).await?;
        Ok(Some(match (went, status) {
            (Went::Waits, _) => Did::waits(Service::MyAnimeList, title),
            (Went::Through, None) => Did::removed(title),
            (Went::Through, Some(status)) => Did::saved(Service::MyAnimeList, title, listed, status),
        }))
    }
}
