//! Which of Jellyfin, Seerr and the tracking services can't be reached, for the
//! pages. The rules are in `kuragari_core::away`; here each of them reports.
//! Also the one notice about it, whose rules are in `kuragari_core::sign`.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kuragari_core::sign;
use kuragari_core::tracking::Service;

use crate::{Inner, Kuragari};

/// What Kuragari talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum Party {
    Jellyfin,
    Seerr,
    Simkl,
    AniList,
    MyAnimeList,
}

impl From<sign::Party> for Party {
    fn from(party: sign::Party) -> Party {
        match party {
            sign::Party::Jellyfin => Party::Jellyfin,
            sign::Party::Seerr => Party::Seerr,
            sign::Party::Simkl => Party::Simkl,
            sign::Party::AniList => Party::AniList,
            sign::Party::MyAnimeList => Party::MyAnimeList,
        }
    }
}

impl From<Party> for sign::Party {
    fn from(party: Party) -> sign::Party {
        match party {
            Party::Jellyfin => sign::Party::Jellyfin,
            Party::Seerr => sign::Party::Seerr,
            Party::Simkl => sign::Party::Simkl,
            Party::AniList => sign::Party::AniList,
            Party::MyAnimeList => sign::Party::MyAnimeList,
        }
    }
}

impl From<Service> for Party {
    fn from(service: Service) -> Party {
        sign::Party::from(service).into()
    }
}

/// The grey line on a page that shows titles of several, and lacks those of
/// `who`.
#[uniffi::export]
pub fn missing_titles(who: Vec<Party>) -> String {
    sign::missing(&who.into_iter().map(Into::into).collect::<Vec<_>>())
}

/// `why`, which a page would say, is only that somebody can't be reached: the
/// one notice says that.
#[uniffi::export]
pub fn says_gone(why: String) -> bool {
    kuragari_core::away::says_gone(&why)
}

/// What failed with `why` is asked for again by itself.
#[uniffi::export]
pub fn goes_on_itself(why: String) -> bool {
    kuragari_core::again::goes_on_itself(&why)
}

/// The one notice that something can't be reached. It keeps the time itself:
/// tell it what happens and ask how it looks after each, and again after
/// [`SignLook::next`].
#[derive(uniffi::Object)]
pub struct AwaySign(Mutex<sign::Sign>);

/// How the notice looks now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SignLook {
    pub shows: bool,
    /// With its text, and not only the sign.
    pub open: bool,
    /// The user asked to try again just now.
    pub tries: bool,
    /// The iPhone has no connection.
    pub offline: bool,
    pub title: String,
    pub text: String,
    /// In how many seconds to look again, if nothing happens until then.
    pub next: Option<f64>,
}

impl AwaySign {
    fn sign(&self) -> std::sync::MutexGuard<'_, sign::Sign> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl AwaySign {
    #[uniffi::constructor]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        AwaySign(Mutex::new(sign::Sign::new(Instant::now())))
    }

    /// What [`ReachListener::changed`] said.
    pub fn heard(&self, away: Vec<Party>, online: bool) {
        let away: Vec<_> = away.into_iter().map(Into::into).collect();
        self.sign().heard(Instant::now(), &away, !online);
    }

    /// The player is open, or was left.
    pub fn plays(&self, playing: bool) {
        self.sign().plays(Instant::now(), playing);
    }

    /// A page that the user refreshed got no answer.
    pub fn asked(&self) {
        self.sign().asked(Instant::now());
    }

    /// The user tapped it. [`Kuragari::look_again`] asks them all.
    pub fn tries(&self) {
        self.sign().tries(Instant::now());
    }

    /// `device`: "this iPhone". `downloads`: there are some to play.
    pub fn look(&self, device: String, downloads: bool) -> SignLook {
        let look = self.sign().look(Instant::now());
        let (title, text) = if look.shows() { sign::words(&look, &device, downloads) } else { Default::default() };
        SignLook { shows: look.shows(), open: look.open, tries: look.tries, offline: look.offline, title, text, next: look.next.map(|d| d.as_secs_f64()) }
    }
}

/// Hears of it. Called on any thread, one call at a time.
#[uniffi::export(with_foreign)]
pub trait ReachListener: Send + Sync {
    /// `away`: those that can't be reached now. `online`: the iPhone has a
    /// connection.
    fn changed(&self, away: Vec<Party>, online: bool);
}

#[derive(Default)]
pub(crate) struct Desk {
    away: BTreeSet<Party>,
    offline: bool,
    listener: Option<Arc<dyn ReachListener>>,
}

impl Desk {
    fn tell(&self) {
        if let Some(l) = &self.listener {
            l.changed(self.away.iter().copied().collect(), !self.offline);
        }
    }
}

#[uniffi::export]
impl Kuragari {
    /// `listener` hears at once how it stands, and then of each change.
    pub fn watch_reach(&self, listener: Arc<dyn ReachListener>) {
        let mut desk = self.inner.reach();
        desk.listener = Some(listener);
        desk.tell();
    }

    /// Asks all that can't be reached now rather than at the next try.
    pub fn look_again(&self) {
        kuragari_core::tracking::look_again();
        self.inner.seerr_link.look_again();
        if let Some(desk) = self.inner.downloads.get() {
            desk.look_again();
        }
    }
}

impl Inner {
    fn reach(&self) -> std::sync::MutexGuard<'_, Desk> {
        self.reach.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn set_away(&self, who: Party, away: bool) {
        let mut desk = self.reach();
        let changed = if away { desk.away.insert(who) } else { desk.away.remove(&who) };
        if changed {
            desk.tell();
        }
    }

    pub(crate) fn set_online(&self, online: bool) {
        let mut desk = self.reach();
        if desk.offline == online {
            desk.offline = !online;
            desk.tell();
        }
    }
}
