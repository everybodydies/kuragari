//! "Fix match": what a film or season goes by on Simkl or AniList, and
//! picking the right title. The rules are [`kuragari_core::matches`]'s.

use std::sync::{Arc, Mutex, MutexGuard};

use jellyfin::ItemKind;
use kuragari_core::matches::{Applied, Match, Sheet};
use kuragari_core::tracking as core;

use crate::{Error, Inner, Kuragari, Result, TrackingService};

/// What a title goes by on a service.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MatchNow {
    /// Picked by the user. `note`: "TV · 2024 · 12 episodes".
    Fixed { title: String, note: String },
    /// Not tracked, as the user wants it.
    Skipped,
    Automatic { title: String, note: String },
    /// Nothing was found for it.
    Unknown,
}

impl From<Match> for MatchNow {
    fn from(m: Match) -> Self {
        match m {
            Match::Fixed { title, note } => Self::Fixed { title, note },
            Match::Skipped => Self::Skipped,
            Match::Automatic { title, note } => Self::Automatic { title, note },
            Match::Unknown => Self::Unknown,
        }
    }
}

/// A title found on a service.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MatchResult {
    pub id: u64,
    pub title: String,
    pub note: String,
    pub poster_url: Option<String>,
}

/// Where the season starts in a title.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MatchStart {
    /// "Season 2, episode 13"
    pub first: String,
    /// Which of the title's episodes that most likely is.
    pub episode: u32,
    /// Said when the title is too short for the season, or "".
    pub short: String,
}

/// The match of one film or season on one service.
#[derive(uniffi::Object)]
pub struct FixMatch {
    inner: Arc<Inner>,
    /// Its results are those of every search, so that one still on screen can
    /// be used while the next search runs.
    sheet: Mutex<Sheet>,
}

#[uniffi::export]
impl Kuragari {
    /// The match of a film, or of a show's `season`, on `service`.
    pub async fn fix_match(&self, id: String, season: Option<String>, service: TrackingService) -> Result<Arc<FixMatch>> {
        let inner = self.inner.clone();
        let (item, episodes) = self
            .ask(move |client| async move {
                let item = client.item(&id).await?;
                let episodes = if item.kind == ItemKind::Series { client.episodes(&id, None).await? } else { Vec::new() };
                Ok((item, episodes))
            })
            .await?;
        let mut sheet = Sheet::new(item, service != TrackingService::Simkl);
        if !sheet.movie() {
            let season = season.ok_or_else(|| Error::failed("Pick a season first."))?;
            sheet.set_season(episodes, &season).map_err(Error::failed)?;
        }
        Ok(Arc::new(FixMatch { inner, sheet: Mutex::new(sheet) }))
    }
}

#[uniffi::export]
impl FixMatch {
    /// What a change covers, or "" for a film.
    pub fn scope(&self) -> String {
        self.sheet().scope()
    }

    /// "Send nothing for the whole show to Simkl"
    pub fn skip_tip(&self) -> String {
        self.sheet().skip_tip()
    }

    /// Asks what it goes by now.
    pub async fn now(self: Arc<Self>) -> Result<MatchNow> {
        let chosen = self.sheet().chosen();
        if let Some(chosen) = chosen {
            return Ok(chosen.into());
        }
        let this = self.clone();
        let found = self.on_runtime(async move {
            let sheet = this.sheet().clone();
            sheet.automatic(&this.inner).await
        });
        let found = found.await?;
        Ok(self.sheet().found_automatic(found).into())
    }

    /// Titles for `text`, best first.
    pub async fn search(self: Arc<Self>, text: String) -> Result<Vec<MatchResult>> {
        let (anilist, movie) = {
            let sheet = self.sheet();
            (sheet.anilist, sheet.movie())
        };
        let found = self.on_runtime(async move { core::search_titles(anilist, movie, &text).await }).await?;
        let shown = found
            .iter()
            .map(|t| MatchResult { id: t.id, title: t.title.clone(), note: t.note.clone(), poster_url: t.poster.clone() })
            .collect();
        let mut sheet = self.sheet();
        for t in found {
            if position(&sheet, t.id).is_none() {
                sheet.results.push(t);
            }
        }
        Ok(shown)
    }

    /// Said when the search for `text` finds nothing.
    pub fn nothing_found(&self, text: String) -> String {
        self.sheet().nothing_found(&text)
    }

    /// Where the season starts in the title `id` that was found. `None`
    /// where that is no question.
    pub fn start_in(&self, id: u64) -> Option<MatchStart> {
        let sheet = self.sheet();
        let start = sheet.start_in(position(&sheet, id)?)?;
        Some(MatchStart { first: start.first, episode: start.episode, short: start.short })
    }

    /// Goes by the title `id` that was found. `start`: which of its
    /// episodes the season starts at, where [`start_in`](Self::start_in)
    /// asks. Answers with what to say.
    pub fn use_title(&self, id: u64, start: Option<u32>) -> Result<String> {
        let sheet = self.sheet().clone();
        let applied = match position(&sheet, id) {
            Some(i) => sheet.use_result(&self.inner, i, start).map_err(Error::failed)?,
            None => None,
        };
        applied.map(|a| self.applied(sheet, a)).ok_or_else(|| Error::failed("Pick a title first."))
    }

    /// Nothing is sent for it any more.
    pub fn skip(&self) -> Result<String> {
        let sheet = self.sheet().clone();
        let applied = sheet.skip(&self.inner).map_err(Error::failed)?;
        Ok(self.applied(sheet, applied))
    }

    /// Back to the automatic match.
    pub fn reset(&self) -> Result<String> {
        let sheet = self.sheet().clone();
        let applied = sheet.reset(&self.inner).map_err(Error::failed)?;
        Ok(self.applied(sheet, applied))
    }
}

fn position(sheet: &Sheet, id: u64) -> Option<usize> {
    sheet.results.iter().position(|t| t.id == id)
}

impl FixMatch {
    fn sheet(&self) -> MutexGuard<'_, Sheet> {
        self.sheet.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn on_runtime<T: Send + 'static>(&self, ask: impl Future<Output = Result<T, String>> + Send + 'static) -> Result<T> {
        let answer = self.inner.rt.spawn(ask).await.unwrap_or_else(|e| {
            log::error!("a request ended early: {e}");
            Err("Something went wrong.".into())
        });
        answer.map_err(Error::failed)
    }

    /// What shows the title by its match asks anew.
    fn applied(&self, sheet: Sheet, applied: Applied) -> String {
        let inner = self.inner.clone();
        inner.match_changed(&sheet.item.id);
        if applied.automatic_unknown {
            self.inner.rt.spawn(async move {
                if sheet.note_automatic(&inner).await {
                    // What loaded meanwhile may have taken that entry for this title.
                    inner.match_changed(&sheet.item.id);
                }
            });
        }
        applied.message
    }
}

impl Inner {
    fn match_changed(&self, id: &str) {
        crate::calendar::lists_moved();
        [core::Service::AniList, core::Service::Simkl].into_iter().for_each(crate::lists::moved);
        self.drop_offer_of(id);
        // Filler labels of the old match are gone.
        self.show_downloads_again();
        self.standings_changed();
    }
}
