//! The space limit and the disk: what still fits.

use super::*;

/// Downloads leave this much of the disk free, so the rest of the device
/// goes on working.
pub const KEPT_FREE: u64 = GB / 2;

/// What all downloads together may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub most: u64,
    /// The disk sets it, and not the limit in Settings.
    pub disk: bool,
}

impl Downloads {
    /// The space limit, or what fits on the disk if that is less. `None`: neither
    /// is known.
    pub fn room(&self, limits: &Limits) -> Option<Room> {
        let disk = self.disk.lock().ok().and_then(|d| *d).map(|most| Room { most, disk: true });
        let limit = limits.space.map(|most| Room { most, disk: false });
        limit.into_iter().chain(disk).min_by_key(|r| r.most)
    }

    /// What to name as the reason that downloads wait: the limit as long as it holds
    /// any back, as free space alone wouldn't start those.
    pub fn short_of(&self, limits: &Limits) -> Option<Room> {
        let limit = limits.space.map(|most| Room { most, disk: false });
        let qualities = self.qualities(limits);
        let held = |es: &mut Vec<Entry>| !plan(es, self.set_aside(), limit, limits.space, 0, |_| true, |e| qualities.of(&e.item)).no_room.is_empty();
        if limit.is_some() && self.with_entries(held) == Some(true) { limit } else { self.room(limits) }
    }

    /// The disk has `free` bytes left; `None`: that isn't known. Kept as what fits
    /// beside everything else on it, which stays the same while downloads grow or
    /// are deleted.
    pub fn note_free(&self, free: Option<u64>) {
        let here = |e: &Entry| e.old_bytes() + if e.state == State::Downloading { e.bytes } else { e.committed() };
        // Audio files on their way aren't there yet.
        let on_disk = || self.with_entries(|es| self.trash_bytes() + es.iter().filter(|e| !e.removed).map(here).sum::<u64>());
        let most = free.and_then(|free| Some(on_disk()? + free.saturating_sub(KEPT_FREE)));
        if let Ok(mut disk) = self.disk.lock() {
            *disk = most;
        }
    }
}

/// Asks how much is free on the disk downloads go to. Whether something else
/// waits for space now, or for another reason.
pub async fn look_at_disk(host: &impl Host) -> bool {
    /// A drive may not answer at all.
    const PATIENCE: Duration = Duration::from_secs(5);
    let (list, limits) = (host.downloads(), host.limits());
    let look = async {
        let _one = list.disk_look.lock().await;
        host.free_space().await
    };
    // What was known stays until there is an answer.
    let Ok(free) = tokio::time::timeout(PATIENCE, look).await else { return false };
    let waiting = || (list.no_room(&limits, |_| true), list.short_of(&limits).is_some_and(|r| r.disk));
    let before = waiting();
    list.note_free(free);
    let after = waiting();
    before.0 != after.0 || !after.0.is_empty() && before.1 != after.1
}

/// Ends a message about downloads when `n` of them wait for space. `disk`: what
/// the disk is called, "disk" or "iPhone".
pub fn short_of_space_text(n: usize, room: Option<Room>, disk: &str) -> String {
    match n {
        0 => String::new(),
        n => format!(". {n} wait{} for space{}", if n == 1 { "s" } else { "" }, under(room, disk)),
    }
}

/// "No room for Meridian under your 50 GB limit. Waiting for space."
pub fn no_room_text(what: &str, room: Option<Room>, disk: &str) -> String {
    format!("No room for {what}{}. Waiting for space.", under(room, disk))
}

/// " under your 50 GB limit" or " on this computer".
pub fn under(room: Option<Room>, disk: &str) -> String {
    match room {
        Some(Room { disk: true, .. }) => format!(" on this {disk}"),
        Some(Room { most, .. }) => format!(" under your {} GB limit", most / GB),
        None => String::new(),
    }
}

/// What to do with the queue: the ids to start now, and those the space
/// limit holds back.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub start: Vec<String>,
    pub no_room: HashSet<String>,
}

/// Goes through the queue in order with `slots` free. `limit`: the space limit,
/// which can leave more than `room`. `parked`: bytes of
/// deleted downloads still on disk ([`Downloads::trash_bytes`]). A download whose
/// size isn't known yet may start while there is any room: [`Downloads::admit`] looks
/// again once the server has told its size. When an episode doesn't fit,
/// the show's later ones wait behind it, so they arrive in order; other
/// shows and movies may still use the room. They also wait, without being
/// held back, while an earlier one's size is still asked for: whichever
/// was measured first would take the room. One waiting to start again
/// after breaking off keeps its room.
pub fn plan(es: &[Entry], parked: u64, room: Option<Room>, limit: Option<u64>, slots: usize, ready: impl Fn(&Entry) -> bool, quality: impl Fn(&Entry) -> u32) -> Plan {
    let mut out = Plan::default();
    let mut used = parked + es.iter().filter(|e| !e.removed).map(Entry::takes).sum::<u64>();
    let mut stuck: HashSet<String> = HashSet::new();
    let now = Instant::now();
    // Shows with a download that started without a known size.
    let mut measuring: HashSet<String> = es
        .iter()
        .filter(|e| e.state == State::Downloading && !e.removed && e.size_at(quality(e)).is_none() && e.measured.is_none())
        .map(|e| group_key(&e.item))
        .collect();
    for e in es.iter().filter(|e| e.state == State::Queued && !e.removed && ready(e)) {
        let size = e.size_at(quality(e));
        let others = used - e.committed();
        if let Some(Room { most, .. }) = room {
            let key = group_key(&e.item);
            if stuck.contains(&key) || !fits(others, size, most) {
                out.no_room.insert(e.id.clone());
                // One bigger than the whole limit never fits: it doesn't
                // keep the rest waiting. A disk can get room for it.
                if limit.is_none_or(|limit| size.is_none_or(|s| s <= limit)) {
                    stuck.insert(key);
                }
                continue;
            }
            if measuring.contains(&key) && !e.waits_to_retry(now) {
                continue;
            }
        }
        if e.waits_to_retry(now) {
            used = others + size.unwrap_or(0).max(e.bytes);
        } else if out.start.len() < slots {
            used = others + size.unwrap_or(0).max(e.bytes);
            out.start.push(e.id.clone());
            if size.is_none() {
                measuring.insert(group_key(&e.item));
            }
        }
    }
    out
}

/// Whether a file of `size` fits beside `others` bytes. One of unknown
/// size fits while there is any room.
pub(super) fn fits(others: u64, size: Option<u64>, limit: u64) -> bool {
    match size {
        Some(size) => others.saturating_add(size) <= limit,
        None => others < limit,
    }
}

/// Downloads waiting for space, for the notice on the Downloads screen.
pub fn no_space_text(list: &[Entry], no_room: &HashSet<String>, used: u64, room: Room, quality: impl Fn(&Entry) -> u32) -> String {
    let limit = room.most;
    let left = limit.saturating_sub(used);
    let max = format!("{} GB", limit / GB);
    let rest = if left == 0 {
        format!("your {max} limit is used up")
    } else {
        format!("{} of your {max} limit is left", format_bytes(left))
    };
    let name = |e: &Entry| match &e.item.series_name {
        Some(show) => [show.clone(), subtitle_of(&e.item)].iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" "),
        None => e.item.name.clone(),
    };
    let waiting: Vec<&Entry> = list.iter().filter(|e| no_room.contains(&e.id)).collect();
    match waiting.as_slice() {
        [] => String::new(),
        [e] if room.disk => format!("{} is waiting. It starts by itself once there is enough free space.", name(e)),
        more if room.disk => format!("{} downloads are waiting. They start by themselves once there is enough free space.", more.len()),
        [e] => match e.size_at(quality(e)) {
            Some(size) if size > limit => {
                format!("{} is {}, more than your whole {max} limit. Raise the limit to download it.", name(e), format_bytes(size))
            }
            Some(size) => format!("{} needs {}, and {rest}. Delete something or raise the limit.", name(e), format_bytes(size)),
            None => format!("{} is waiting: {rest}. Delete something or raise the limit.", name(e)),
        },
        more => format!("{} downloads are waiting: {rest}. Delete something or raise the limit.", more.len()),
    }
}
