//! The user's lists on Simkl. Simkl wants them read in full once and only what
//! changed after that, so what was read stays in the store ([`Saved`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use store::Store;
use trackers::anilist;
use trackers::simkl::{Catalog, Client, LibrarySnapshot, ListItem};

use crate::my_list;

const LIBRARY_KEY: &str = "simkl_library";

/// Bumped when more is kept of each title.
const VERSION: u32 = 1;

/// Episodes announced or aired since don't count as a change on the user's
/// lists, so everything is read again after this.
const READ_AGAIN: i64 = 7 * 24 * 3600;

/// Bumped when the sign-in ends: what is being read then isn't kept.
static SIGN_INS: AtomicU64 = AtomicU64::new(0);

/// One reading at a time, as Simkl asks: a second one waits, and then has
/// little left to ask for.
static READING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whose sign-in this is, asked once per sign-in and start.
static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Account {
    /// Simkl's number for the account; without one, its name.
    id: String,
    name: String,
}

/// The lists as they were last read, in the store.
#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    version: u32,
    account: Account,
    /// Someone signed in since, who may be another.
    #[serde(default)]
    unsure: bool,
    /// When all of it was read, in Unix seconds.
    read_at: i64,
    library: LibrarySnapshot,
    /// The AniList ids Simkl lacks, by MyAnimeList id; `None` when AniList
    /// has no such anime.
    #[serde(default)]
    anilist: HashMap<u64, Option<u64>>,
}

impl Saved {
    /// Whether it can be brought up to date for `account`.
    fn usable(&self, account: &Account, now: i64) -> bool {
        self.version == VERSION && self.account.id == account.id && (0..READ_AGAIN).contains(&(now - self.read_at))
    }
}

async fn account(client: &Client) -> trackers::Result<Account> {
    if let Some(a) = ACCOUNT.lock().ok().and_then(|a| a.clone()) {
        return Ok(a);
    }
    let user = client.user().await?;
    Ok(Account { id: user.id.map_or_else(|| user.name.clone(), |id| id.to_string()), name: user.name })
}

/// Which account this is, asked once per sign-in and start.
pub async fn account_id(client: &Client) -> trackers::Result<String> {
    Ok(account(client).await?.id)
}

/// The user's name and lists.
pub async fn read(store: &Store, client: &Client, anilist: Option<&anilist::Client>) -> trackers::Result<(String, Vec<ListItem>)> {
    let sign_in = SIGN_INS.load(Ordering::SeqCst);
    let _one = READING.lock().await;
    let account = account(client).await?;
    let now = store::unix_now();
    let saved = store.get::<Saved>(LIBRARY_KEY).unwrap_or_else(|e| {
        log::warn!("couldn't read the saved Simkl lists: {e}");
        None
    });
    let saved = saved.filter(|s| s.usable(&account, now));
    let unsure = saved.as_ref().is_some_and(|s| s.unsure);
    let read_at = saved.as_ref().map_or(now, |s| s.read_at);
    let (before, mut names) = saved.map_or_else(Default::default, |s| (Some(s.library), s.anilist));
    let mut library = client.library(before.clone()).await?;
    let named = names.len();
    my_list::name_all(anilist, &mut library.items, &mut names).await;
    if SIGN_INS.load(Ordering::SeqCst) == sign_in {
        if let Ok(mut a) = ACCOUNT.lock() {
            *a = Some(account.clone());
        }
        if unsure || before.as_ref() != Some(&library) || names.len() != named {
            let saved = Saved { version: VERSION, account: account.clone(), unsure: false, read_at, library, anilist: names };
            if let Err(e) = store.set(LIBRARY_KEY, &saved) {
                log::warn!("couldn't save the Simkl lists: {e}");
            }
            return Ok((account.name, saved.library.items));
        }
    }
    Ok((account.name, library.items))
}

/// Everything on the user's lists as it is now.
pub async fn items(store: &Store, client: &Client, anilist: Option<&anilist::Client>) -> trackers::Result<Vec<ListItem>> {
    Ok(read(store, client, anilist).await?.1)
}

/// The lists as they were last read, however long ago, if they are surely
/// this account's.
pub fn kept(store: &Store) -> Option<Vec<ListItem>> {
    store.get::<Saved>(LIBRARY_KEY).ok().flatten().filter(|s| !s.unsure).map(|s| s.library.items)
}

/// Someone signed in to Simkl. Whose lists are kept shows once they are read.
pub async fn signed_in(store: &Store) {
    crate::followed::forget_simkl();
    crate::airing::forget_simkl();
    let _one = READING.lock().await;
    let saved = store.get::<Saved>(LIBRARY_KEY).and_then(|s| {
        let Some(s) = s else { return Ok(()) };
        store.set(LIBRARY_KEY, &Saved { unsure: true, ..s })
    });
    if let Err(e) = saved {
        log::warn!("couldn't mark the saved Simkl lists: {e}");
    }
}

/// A note was saved: what is kept of the lists has it too.
pub async fn keep_note(store: &Store, catalog: Catalog, id: u64, note: String) {
    let _one = READING.lock().await;
    let saved = store.get::<Saved>(LIBRARY_KEY).and_then(|s| {
        let Some(mut s) = s else { return Ok(()) };
        s.library.set_note(catalog, id, Some(note).filter(|n| !n.is_empty()));
        store.set(LIBRARY_KEY, &s)
    });
    if let Err(e) = saved {
        log::warn!("couldn't keep a note: {e}");
    }
}

/// The sign-in ended: another account may come next.
pub fn signed_out() {
    SIGN_INS.fetch_add(1, Ordering::SeqCst);
    crate::followed::forget_simkl();
    crate::airing::forget_simkl();
    if let Ok(mut a) = ACCOUNT.lock() {
        *a = None;
    }
}

/// Simkl was disconnected.
pub fn forget_account(store: &Store) {
    signed_out();
    if let Err(e) = store.delete(LIBRARY_KEY) {
        log::warn!("couldn't remove the saved Simkl lists: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_lists_are_used_for_their_account_and_a_week() {
        let account = |id: &str| Account { id: id.into(), name: "mia".into() };
        let library = serde_json::from_value(serde_json::json!({ "activities": {}, "items": [] })).unwrap();
        let mut s = Saved { version: VERSION, account: account("1"), unsure: false, read_at: 1000, library, anilist: HashMap::new() };
        assert!(s.usable(&account("1"), 1000 + READ_AGAIN - 1));
        assert!(!s.usable(&account("1"), 1000 + READ_AGAIN));
        assert!(!s.usable(&account("2"), 1000));
        assert!(!s.usable(&account("1"), 900), "the clock was set back");
        s.version -= 1;
        assert!(!s.usable(&account("1"), 1000), "notes weren't kept yet");
    }
}
