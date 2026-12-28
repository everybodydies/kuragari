//! Which of Jellyfin, Seerr and the tracking services can't be reached, for the
//! pages. The rules are in `kuragari_core::away`; here each of them reports.

use std::collections::BTreeSet;
use std::sync::Arc;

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
