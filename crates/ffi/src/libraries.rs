//! Which library something is in, for the languages set per library.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jellyfin::{Client, Item};
use kuragari_core::downloads::{Account, Downloads, Entry, State};
use kuragari_core::item_library::{LibraryView, keep, kept, library_of, subject};

use crate::Inner;

/// How long playback waits to hear which library something is in.
const PATIENCE: Duration = Duration::from_secs(1);

/// What is known of the server's libraries.
#[derive(Default)]
pub(crate) struct Libraries {
    /// The ones shown last, and to which account.
    shown: Mutex<Option<(Account, Vec<LibraryView>)>>,
    /// The downloads whose library was asked for since the app started. Held
    /// while asking, so that only one round at a time does.
    asked: tokio::sync::Mutex<HashSet<(Account, String)>>,
}

pub(crate) fn account_of(client: &Client) -> Option<Account> {
    client.session().map(|s| (s.server_id, s.user_id))
}

impl Inner {
    /// The library `item` is in, if one has languages of its own. Waits a
    /// moment for the server the first time, if `client` can ask one.
    pub(crate) async fn library_for(self: &Arc<Self>, client: Option<&Client>, item: &Item) -> Option<String> {
        if self.player_settings().library_languages.is_empty() {
            return None;
        }
        let known = self.known_library(item);
        if let Some(client) = client {
            // Also when it is known, for the next time: it may have moved.
            let (inner, client, item) = (self.clone(), client.clone(), item.clone());
            let asked = self.rt.spawn(async move { inner.ask_library(&client, &item).await });
            if known.is_none() {
                let _ = tokio::time::timeout(PATIENCE, asked).await;
            }
        }
        known.or_else(|| kept(&self.store, item))
    }

    /// Asks the server which library `item` is in now, if one has languages of
    /// its own, and waits for the answer.
    pub(crate) async fn ask_library(&self, client: &Client, item: &Item) {
        if self.player_settings().library_languages.is_empty() {
            return;
        }
        let Some(shown) = self.shown_libraries(client).await else { return };
        self.look_up_library(client, item, &shown).await;
    }

    /// The library `item` was last seen in, unless that is gone: one that was
    /// made anew has another id.
    fn known_library(&self, item: &Item) -> Option<String> {
        let id = kept(&self.store, item)?;
        let account = self.client().ok().as_ref().and_then(account_of);
        let shown = self.item_libraries.shown.lock().unwrap_or_else(|e| e.into_inner());
        let gone = shown.as_ref().is_some_and(|(whose, shown)| account.as_ref() == Some(whose) && shown.iter().all(|l| l.id != id));
        (!gone).then_some(id)
    }

    async fn shown_libraries(&self, client: &Client) -> Option<Vec<LibraryView>> {
        let account = account_of(client)?;
        match client.user_views().await {
            Ok(views) => {
                let shown: Vec<_> = views.iter().map(LibraryView::from).collect();
                *self.item_libraries.shown.lock().unwrap_or_else(|e| e.into_inner()) = Some((account, shown.clone()));
                Some(shown)
            }
            Err(e) => {
                log::info!("the libraries: {e}");
                None
            }
        }
    }

    /// Asks the server which library `item` is in and keeps the answer. False
    /// if the server is away, so that asking for others would fail too.
    async fn look_up_library(&self, client: &Client, item: &Item, shown: &[LibraryView]) -> bool {
        match client.ancestors(&item.id).await {
            Ok(ancestors) => {
                if let Some(id) = library_of(item, &ancestors, shown) {
                    keep(&self.store, item, &id);
                }
                true
            }
            Err(e) => {
                log::info!("the library of {}: {e}", item.id);
                !e.is_transient()
            }
        }
    }

    /// Looks up the finished downloads whose library isn't known: they may be
    /// played offline later. Each is asked about once per start.
    pub(crate) async fn learn_libraries(&self, list: &Downloads) {
        if self.player_settings().library_languages.is_empty() {
            return;
        }
        let Ok(mut asked) = self.item_libraries.asked.try_lock() else { return };
        let Ok(client) = self.client() else { return };
        let Some(account) = account_of(&client) else { return };
        let done = |e: &&Entry| e.state == State::Done && !e.removed && e.belongs_to(&account);
        let mut items = list.with_entries(|es| es.iter().filter(done).map(|e| e.item.clone()).collect::<Vec<_>>()).unwrap_or_default();
        items.retain(|item| !asked.contains(&(account.clone(), subject(item).to_owned())));
        if items.is_empty() {
            return;
        }
        let Some(shown) = self.shown_libraries(&client).await else { return };
        for item in items {
            // Another episode of the same show may have been first.
            let new = asked.insert((account.clone(), subject(&item).to_owned()));
            if new && self.known_library(&item).is_none() && !self.look_up_library(&client, &item, &shown).await {
                asked.remove(&(account, subject(&item).to_owned()));
                return;
            }
        }
    }
}
