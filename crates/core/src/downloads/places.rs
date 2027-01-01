//! Which place wins when a title was watched here without the server and on
//! another device meanwhile: the further one, if the server's has moved since.

use jellyfin::ticks_to_secs;

use super::*;

/// Places closer together than this are the same one.
const SAME_PLACE: i64 = 10 * jellyfin::TICKS_PER_SECOND;

/// A place made here that gave way to the server's.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Kept {
    /// As it was here.
    was: Entry,
    /// What the server has.
    pub there: Item,
}

impl Kept {
    pub(super) fn new(was: &Entry, there: &Item) -> Self {
        Kept { was: was.clone(), there: there.clone() }
    }

    pub fn belongs_to(&self, account: &Account) -> bool {
        self.was.belongs_to(account)
    }

    /// Whether both are of one title and user.
    pub fn is_of(&self, other: &Kept) -> bool {
        let (a, b) = (&self.was, &other.was);
        a.id == b.id && a.server_id == b.server_id && a.user_id == b.user_id
    }
}

impl LeftAt {
    fn on_server(item: &Item) -> Option<Self> {
        item.user_data.as_ref().map(|u| LeftAt { ticks: u.playback_position_ticks, played: u.played })
    }
}

impl Entry {
    /// What the server has of it, as far as known here while nothing waits.
    pub(super) fn known_place(&self) -> LeftAt {
        let listed = self.item.user_data.as_ref().is_some_and(|u| u.played);
        LeftAt { ticks: self.position_ticks, played: self.played || listed }
    }

    /// Whether it wasn't played here since it was `was`.
    fn is_left_as(&self, was: &Entry) -> bool {
        !self.pending_sync && !self.open && self.last_played == was.last_played
    }

    /// Whether another device took the title further than `ticks` while what
    /// was watched here waited to be sent. Never when the server's place is
    /// where it was, so starting over here counts.
    pub fn is_behind(&self, there: &Item, ticks: i64) -> bool {
        let Some((from, there)) = self.begun_from.zip(there.user_data.as_ref()) else { return false };
        // Seen to its end here.
        if self.played && (!from.played || ticks == 0) {
            return false;
        }
        if there.played && !from.played {
            return true;
        }
        // Another cut's place means nothing in this file.
        let same_cut = crate::versions::kept_at(there).is_none_or(|id| self.same_cut(id));
        let place = there.playback_position_ticks;
        same_cut && (place - from.ticks).abs() > SAME_PLACE && place - ticks > SAME_PLACE
    }
}

impl Downloads {
    /// Whether the server may be told that the download `id` plays at `ticks`.
    /// Not while another device got further since playback began without the
    /// server: then [`Downloads::send_progress`] settles it afterwards.
    pub async fn may_report(&self, client: &Client, account: &Account, id: &str, ticks: i64) -> jellyfin::Result<bool> {
        let place = self.with_progress_of(id, account, |e| {
            // It took one just now, so it has nothing newer.
            let told = e.told.is_some_and(|at| at.elapsed() < LIVE_GRACE);
            (e.pending_sync && e.begun_from.is_some() && !told).then(|| e.place().unwrap_or_else(|| e.id.clone()))
        });
        let Some(place) = place.flatten() else { return Ok(true) };
        match client.item(&place).await {
            Ok(there) => Ok(self.with_progress_of(id, account, |e| e.is_behind(&there, ticks)) != Some(true)),
            Err(jellyfin::Error::NotFound(_)) => Ok(true),
            Err(e) => Err(e),
        }
    }

    /// Those of `account` in `kept` that weren't played on from since, here
    /// or on another device. An error when the server can't say.
    pub async fn still_kept(&self, client: &Client, kept: &[Kept], account: &Account) -> jellyfin::Result<Vec<Kept>> {
        let mut still = Vec::new();
        for k in kept.iter().filter(|k| k.belongs_to(account)) {
            if self.with_progress_of(&k.was.id, account, |e| e.is_left_as(&k.was)) == Some(false) {
                continue;
            }
            match client.item(&k.there.id).await {
                Ok(now) if LeftAt::on_server(&now) == LeftAt::on_server(&k.there) => still.push(k.clone()),
                Err(e) if e.is_transient() || is_away(client, &e).await => return Err(e),
                _ => {}
            }
        }
        Ok(still)
    }

    /// The places made here count after all: they wait to be sent again. Not
    /// over what was played since.
    pub fn use_places_from_here(&self, kept: &[Kept], account: &Account) {
        for Kept { was, there } in kept.iter().filter(|k| k.was.belongs_to(account)) {
            let again = |e: &mut Entry| {
                e.position_ticks = was.position_ticks;
                e.last_played = Some(jellyfin::syncplay::time_now());
                e.pending_sync = true;
                e.live = Live::No;
                e.begun_from = LeftAt::on_server(there);
            };
            let known = self.with_progress_of(&was.id, account, |e| {
                if e.is_left_as(was) {
                    again(e);
                }
            });
            if known.is_none() {
                // Deleted meanwhile: it is only there until this is sent.
                let mut gone = Entry { removed: true, file: String::new(), old: None, ..was.clone() };
                again(&mut gone);
                self.with_entries(|es| self.keep_unsent(es, gone));
            }
        }
    }
}

/// What to say about places that gave way, and the button that takes those
/// from here instead. `None` without any.
pub fn kept_text(kept: &[Kept], hide_spoilers: bool) -> Option<(String, String)> {
    let clock = |ticks| crate::cards::format_clock(ticks_to_secs(ticks));
    match kept {
        [] => None,
        [one] => {
            let name = shown_name(&one.was, hide_spoilers);
            let there = one.there.user_data.as_ref();
            let stays = match there.filter(|u| !u.played || u.playback_position_ticks > 0) {
                Some(u) => format!("at {}, where you left it", clock(u.playback_position_ticks)),
                None => "watched, as you left it".into(),
            };
            Some((format!("{name} stays {stays} on another device"), format!("Use {}", clock(one.was.position_ticks))))
        }
        more => Some((format!("{} titles stay where you left them on another device", more.len()), "Use places from here".into())),
    }
}
