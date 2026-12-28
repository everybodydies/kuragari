//! What Home shows, and in what order. And Home as it was last loaded, kept
//! between starts: it shows at once, and what the server says since is put in
//! place.

use std::time::{Duration, SystemTime};

use jellyfin::{Client, Session};
use kuragari_core::arrange::Arrangement;
use kuragari_core::discover::SEERR;
use kuragari_core::errors::log_failure;
use kuragari_core::home::{AIRING, CONTINUE, FAVOURITES, NEXT_UP, OnHome, Unsent, hide_seerr, is_seerr, keep_missing, latest_key, move_row};
use serde::{Deserialize, Serialize};

use crate::browse::LoadedHome;
use crate::{Error, Home, Inner, Kuragari, Result};

const SETTINGS_KEY: &str = "home.settings";
/// Followed by the server and the user it is of.
const LAST_KEY: &str = "home.last.";
/// Older ones say little about what there is now.
const LAST_GOOD_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// Home as it was at some time before.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LastHome {
    pub home: Home,
    pub at: SystemTime,
}

/// [`kuragari_core::airing::ROW_TITLE`], written as iOS does.
pub(crate) const AIRING_TITLE: &str = "Airing This Week";

#[derive(Serialize, Deserialize)]
struct KeptHome {
    home: Home,
    /// Without them, their rows wouldn't be among [`HomeSettings::rows`].
    libraries: Vec<(String, String)>,
    /// What `home` was made of. Older versions of the app didn't keep it.
    #[serde(default)]
    sent: OnHome,
}

fn last_key(session: &Session) -> String {
    format!("{LAST_KEY}{}:{}", session.server_id, session.user_id)
}

/// A row Home can have.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HomeChoice {
    /// The [`crate::HomeRow`]'s or [`crate::SeerrRow`]'s.
    pub key: String,
    pub title: String,
    pub shown: bool,
    /// It's there only while Seerr is connected.
    pub seerr: bool,
    /// It's there only while AniList or Simkl is connected.
    pub lists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HomeSettings {
    /// What to go on watching, across the top.
    pub banner: bool,
    /// First to last, also those that are off. The libraries' rows come with
    /// the first Home that loads.
    pub rows: Vec<HomeChoice>,
    /// A row is off or was moved.
    pub custom: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Choices {
    pub banner: bool,
    pub rows: Arrangement,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { banner: true, rows: Arrangement::default() }
    }
}

#[uniffi::export]
impl Kuragari {
    /// Home as it was last loaded, maybe before the app was started. To show
    /// until [`Kuragari::home`] answers. `None` without one, or when it is
    /// too old to be of use.
    pub fn last_home(&self) -> Option<LastHome> {
        self.inner.last_home()
    }

    /// `home`, which was loaded before, with what was watched here since and
    /// the server hasn't been told. For while it doesn't answer.
    pub fn home_with_unsent(&self, home: Home) -> Home {
        self.inner.home_with_unsent(home)
    }

    pub fn home_settings(&self) -> HomeSettings {
        self.inner.home_settings()
    }

    pub fn set_home_banner(&self, shown: bool) -> Result<()> {
        self.inner.change_home(|c| c.banner = shown)
    }

    pub fn set_home_row(&self, key: String, shown: bool) -> Result<()> {
        self.inner.change_home(|c| c.rows.set_shown(&key, shown))
    }

    /// Moves a row to where the row `target` is.
    pub fn move_home_row(&self, key: String, target: String) -> Result<()> {
        let listed = keys(&self.inner.home_rows());
        self.inner.change_home(|c| move_row(&mut c.rows, &listed, &key, &target))
    }

    /// Every row, in the usual order.
    pub fn reset_home_rows(&self) -> Result<()> {
        self.inner.change_home(|c| c.rows = Arrangement::default())
    }
}

fn keys(listed: &[(String, String)]) -> Vec<String> {
    listed.iter().map(|(key, _)| key.clone()).collect()
}

impl Inner {
    pub(crate) fn home_choices(&self) -> Choices {
        let saved = self.store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading what Home shows: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    /// Seerr's rows had one switch, on Seerr's page, before each row had its
    /// own.
    pub(crate) fn adopt_home_switch(&self) {
        let off = |key| self.store.get::<serde_json::Value>(key).ok().flatten().is_some_and(|s| s["on_home"] == false);
        if self.store.get::<Choices>(SETTINGS_KEY).is_ok_and(|saved| saved.is_none()) && off(crate::seerr::SETTINGS_KEY) {
            let _ = self.change_home(|c| hide_seerr(&mut c.rows));
        }
    }

    pub(crate) fn change_home(&self, change: impl FnOnce(&mut Choices)) -> Result<()> {
        let _one = self.home_change.lock().unwrap_or_else(|e| e.into_inner());
        let mut choices = self.home_choices();
        change(&mut choices);
        self.store.set(SETTINGS_KEY, &choices).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    /// The server's libraries, by id and name, unless `client` was signed out
    /// meanwhile.
    pub(crate) fn know_libraries(&self, client: &Client, libraries: Vec<(String, String)>) {
        let token = |c: &Client| c.session().map(|s| s.access_token);
        // Locked, so signing out can't forget them first.
        let session = self.session();
        if session.client.as_ref().is_some_and(|current| token(current) == token(client)) {
            self.set_libraries(libraries);
        }
    }

    /// Keeps what `client` said Home has: what it was made of for as long as it
    /// shows, and if it is `whole`, all of it for the next start. What didn't
    /// load is as in `showing`. Returns it as it is by now, as more may have
    /// been watched while it loaded.
    pub(crate) fn keep_home(&self, client: &Client, loaded: LoadedHome, showing: Option<Home>, whole: bool) -> Home {
        let token = |c: &Client| c.session().map(|s| s.access_token);
        let libraries = self.libraries.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let LoadedHome { home, sent, missing, heroes_missing, order } = loaded;
        // Without what is kept: that would look new at the next start.
        let KeptHome { mut home, mut sent, .. } = {
            let last = KeptHome { home, libraries, sent };
            let bytes = whole.then(|| serde_json::to_vec(&last).inspect_err(|e| log::warn!("saving Home: {e}")).ok()).flatten();
            // Locked, so signing out can't forget it first.
            let session = self.session();
            if let (Some(of), Some(current), Some(bytes)) = (client.session(), &session.client, bytes)
                && token(current) == token(client)
            {
                log_failure("saving Home", self.store.cache_put(&last_key(&of), &bytes));
            }
            last
        };
        if let Some(old) = showing.filter(|_| !missing.is_empty() || heroes_missing) {
            sent.keep(&self.home_sent.lock().unwrap_or_else(|e| e.into_inner()));
            home.kept = old.rows.iter().any(|r| missing.contains(&r.key));
            keep_missing(&mut home.rows, &old.rows, &missing, &order, |r| &r.key);
            if heroes_missing && !old.heroes.is_empty() {
                home.kept = true;
                home.heroes = old.heroes;
            }
            let resume = home.rows.iter().filter(|r| r.key == CONTINUE).flat_map(|r| &r.cards).map(|c| c.id.clone()).collect::<Vec<_>>();
            let resume: Vec<&str> = resume.iter().map(String::as_str).collect();
            for row in home.rows.iter_mut().filter(|r| r.key == NEXT_UP) {
                row.cards.retain(|c| sent.next_up_beside(&c.id, &resume));
            }
            home.rows.retain(|r| !r.cards.is_empty());
        }
        {
            let session = self.session();
            if session.client.as_ref().is_some_and(|current| token(current) == token(client)) {
                *self.home_sent.lock().unwrap_or_else(|e| e.into_inner()) = sent;
            }
        }
        self.home_with_unsent(home)
    }

    fn home_with_unsent(&self, mut home: Home) -> Home {
        let Ok(client) = self.client() else { return home };
        let sent = self.home_sent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let unsent = sent.unsent(&client, |i| self.with_unsent(i));
        Unsent::leave_banner(&unsent, &mut home.heroes, |h| &h.id);
        for hero in &mut home.heroes {
            if let Some(now) = Unsent::find(&unsent, &hero.id) {
                hero.go_on_from(&now.hero);
            }
        }
        for row in &mut home.rows {
            row.cards.retain(|c| !Unsent::leaves(&unsent, &row.key, &c.id));
            for card in &mut row.cards {
                if let Some(now) = Unsent::find(&unsent, &card.id) {
                    card.go_on_from(now.card(row.wide));
                }
            }
        }
        home.rows.retain(|r| !r.cards.is_empty());
        home
    }

    fn last_home(&self) -> Option<LastHome> {
        let session = self.client().ok()?.session()?;
        let kept = self.store.cache_get_with_age(&last_key(&session)).inspect_err(|e| log::warn!("the last Home: {e}"));
        // One from another version of the app may look different.
        let (bytes, age) = kept.ok()??;
        let last: KeptHome = serde_json::from_slice(&bytes).inspect_err(|e| log::info!("the last Home: {e}")).ok()?;
        if age >= LAST_GOOD_FOR || last.home.rows.is_empty() && last.home.heroes.is_empty() {
            return None;
        }
        let mut known = self.libraries.lock().unwrap_or_else(|e| e.into_inner());
        if known.is_empty() {
            *known = last.libraries;
        }
        let now = SystemTime::now();
        drop(known);
        {
            let mut sent = self.home_sent.lock().unwrap_or_else(|e| e.into_inner());
            if *sent == OnHome::default() {
                *sent = last.sent;
            }
        }
        Some(LastHome { home: self.home_with_unsent(last.home), at: now.checked_sub(age).unwrap_or(now) })
    }

    /// The account left: nothing of what it watched stays.
    pub(crate) fn forget_home(&self) {
        *self.home_sent.lock().unwrap_or_else(|e| e.into_inner()) = OnHome::default();
        log_failure("forgetting Home", self.store.cache_clear(LAST_KEY).map(drop));
    }

    pub(crate) fn set_libraries(&self, libraries: Vec<(String, String)>) {
        *self.libraries.lock().unwrap_or_else(|e| e.into_inner()) = libraries;
    }

    /// Every row, by key and title, in the usual order.
    fn home_rows(&self) -> Vec<(String, String)> {
        let first = [(CONTINUE, "Continue Watching"), (NEXT_UP, "Next Up"), (AIRING, AIRING_TITLE), (FAVOURITES, "Favourites")];
        let mut out: Vec<(String, String)> = first.map(|(key, title)| (key.into(), title.into())).to_vec();
        let libraries = self.libraries.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(libraries.iter().map(|(id, name)| (latest_key(id), format!("Recently Added in {name}"))));
        out.extend(SEERR.iter().map(|(key, title)| (key.to_string(), title.to_string())));
        out
    }

    fn home_settings(&self) -> HomeSettings {
        let choices = self.home_choices();
        let listed = self.home_rows();
        let usual = keys(&listed);
        let order = choices.rows.sorted(&usual);
        let rows = order.iter().filter_map(|key| {
            let (_, title) = listed.iter().find(|(k, _)| k == key)?;
            Some(HomeChoice { key: key.clone(), title: title.clone(), shown: choices.rows.shows(key), seerr: is_seerr(key), lists: key == AIRING })
        });
        HomeSettings { banner: choices.banner, custom: !choices.rows.hidden.is_empty() || order != usual, rows: rows.collect() }
    }
}
