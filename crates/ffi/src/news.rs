//! Notifications: new episodes of shows the user has started, Seerr requests
//! that arrived, and finished downloads. The app shows them, and says when to
//! look: iOS lets it run now and then while it is closed.

use std::time::Duration;

use jellyfin::Item;
use kuragari_core::news::{self, Known, Note, Open, Requests};
use serde::{Deserialize, Serialize};

use crate::{Error, Inner, Kuragari, Result};

const SETTINGS_KEY: &str = "news.settings";
const SEEN_KEY: &str = "news.seen";
/// How long a look waits for Seerr's connection, which is made anew when iOS
/// starts the app for it.
const SEERR_WAIT: Duration = Duration::from_secs(8);

/// What the iPhone notifies of.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct NewsSettings {
    /// New episodes of shows the user has started.
    pub episodes: bool,
    /// Seerr requests that are on the server now.
    pub requests: bool,
    pub downloads: bool,
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct News {
    pub title: String,
    pub body: String,
    /// The title a tap opens.
    pub id: Option<String>,
    /// It is about downloads: a tap opens their screen.
    pub downloads: bool,
}

impl From<Note> for News {
    fn from(note: Note) -> Self {
        let id = match note.open {
            Open::Item(id, _) => Some(id),
            Open::Window | Open::Page(_) | Open::Update => None,
        };
        News { title: note.title, body: note.body, id, downloads: false }
    }
}

/// What the last look saw.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    episodes: Option<Known>,
    requests: Option<Requests>,
    /// Found, but perhaps not shown: iOS can end the app in between.
    untold: Vec<News>,
    /// The server and user that `untold` is for.
    whose: Option<(String, String)>,
}

#[uniffi::export]
impl Kuragari {
    /// What there is to notify of, until [`news_told`](Self::news_told) says
    /// that it was. The first look only notes what is there.
    pub async fn look_for_news(&self) -> Vec<News> {
        let inner = self.inner.clone();
        self.run(async move { Ok(inner.look_for_news().await) }).await.unwrap_or_default()
    }

    /// What the last look found was shown, or the user has the app open and
    /// sees it there.
    pub async fn news_told(&self) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                inner.news_told().await;
                Ok(())
            })
            .await;
    }

    pub fn news_settings(&self) -> NewsSettings {
        self.inner.news_settings()
    }

    pub fn set_news_settings(&self, settings: NewsSettings) -> Result<()> {
        self.inner.store.set(SETTINGS_KEY, &settings).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }
}

impl Inner {
    async fn look_for_news(&self) -> Vec<News> {
        let _one = self.news_turn.lock().await;
        let settings = self.news_settings();
        let hide = self.look_settings().hide_spoilers;
        let whose = self.whose();
        let before = self.seen();
        // Someone else may have signed in since.
        let untold = if before.whose == whose { before.untold.clone() } else { Vec::new() };
        // Signed out, or started by iOS while the iPhone is locked, when the
        // sign-in can't be read: the next look compares with the same.
        let Ok(client) = self.client() else { return untold };
        // Turned off: what comes meanwhile isn't news later.
        let mut seen = Seen {
            episodes: before.episodes.clone().filter(|_| settings.episodes),
            requests: before.requests.clone().filter(|_| settings.requests),
            untold: untold.clone(),
            whose: whose.clone(),
        };
        let mut notes = Vec::new();
        if settings.episodes {
            match news::new_episodes(&client, &mut seen.episodes).await {
                Ok(shows) => notes.extend(news::episode_notes(&shows, hide)),
                Err(e) => log::info!("looking for new episodes: {e}"),
            }
        }
        if settings.requests
            && let Some(seerr) = self.seerr_link.soon(SEERR_WAIT).await
        {
            match news::arrived_requests(&seerr, &mut seen.requests).await {
                Ok(arrived) => {
                    let mut found = Vec::new();
                    for a in arrived {
                        let open = news::find_arrived(&client, &a).await;
                        found.push(news::request_note(&a, open));
                    }
                    notes.extend(news::request_notes(found));
                }
                Err(e) => log::info!("looking at the Seerr requests: {e}"),
            }
        }
        seen.untold.extend(notes.into_iter().map(News::from));
        if seen != before
            && let Err(e) = self.store.set(SEEN_KEY, &seen)
        {
            log::warn!("saving what was there at this look: {e}");
            // The next one would find the same again, and again.
            return untold;
        }
        // Signed out meanwhile.
        if self.whose() == whose { seen.untold } else { Vec::new() }
    }

    async fn news_told(&self) {
        let _one = self.news_turn.lock().await;
        let mut seen = self.seen();
        if !std::mem::take(&mut seen.untold).is_empty()
            && let Err(e) = self.store.set(SEEN_KEY, &seen)
        {
            log::warn!("saving that the news were told: {e}");
        }
    }

    fn seen(&self) -> Seen {
        let saved = self.store.get(SEEN_KEY).unwrap_or_else(|e| {
            log::warn!("reading what was there at the last look: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    /// Finished downloads of one film or show, each with whether it was
    /// started already.
    pub(crate) fn news_of_downloads(&self, items: &[(Item, bool)]) -> Option<News> {
        if !self.news_settings().downloads {
            return None;
        }
        let note = news::download_note(items, self.look_settings().hide_spoilers)?;
        Some(News { id: None, downloads: true, ..note.into() })
    }

    pub(crate) fn news_settings(&self) -> NewsSettings {
        let saved = self.store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading what to notify of: {e}");
            None
        });
        saved.unwrap_or_default()
    }
}
