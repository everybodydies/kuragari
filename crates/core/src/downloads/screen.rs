//! What the screens say about downloads: states, status lines, a show's or
//! film's card, and the parts of a downloaded show's page.

use super::*;
use crate::cards::{format_duration, join};
use crate::lists::about::thousands;
use crate::marking::is_special;

/// The state the screens show: a queued download the space limit holds
/// back is "no-space".
pub fn shown_state(e: &Entry, no_room: bool) -> &'static str {
    if no_room && e.state == State::Queued { "no-space" } else { e.state.as_str() }
}

/// What the whole queue waits for, if anything. `held`: the setting keeps it
/// off this connection.
pub fn waits_for(held: bool, server: Server) -> Option<&'static str> {
    if held {
        return Some("Waiting for Wi-Fi");
    }
    match server {
        Server::Away => Some("Waiting for the server"),
        Server::SignedOut => Some("Waiting for you to sign in"),
        Server::Up | Server::Asked => None,
    }
}

/// "Waiting for space · 1.4 GB".
pub fn no_space_status(e: &Entry) -> String {
    let size = e.expected.map(|x| x.bytes).or(e.total).filter(|b| *b > 0).map(format_bytes).unwrap_or_default();
    join(&["Waiting for space".into(), size])
}

/// "512 MB of 1.0 GB", as far as it is known.
pub fn size_text(e: &Entry) -> String {
    match e.total {
        Some(t) if t > 0 => format!("{} of {}", format_bytes(e.bytes), format_bytes(t)),
        _ if e.bytes > 0 => format_bytes(e.bytes),
        _ => String::new(),
    }
}

/// A download's line. `waits`: what [`waits_for`] says.
pub fn status_text(e: &Entry, waits: Option<&str>) -> String {
    let quality = if e.quality > 0 { format!(" · {} Mbit/s", e.quality) } else { String::new() };
    match e.state {
        State::Queued => {
            let waiting = match (waits, &e.retry.why) {
                (Some(what), _) => what.to_string(),
                (None, Some(why)) if e.retry.at.is_some() => format!("{why}, trying again soon"),
                _ => "Waiting".into(),
            };
            join(&[waiting, size_text(e)])
        }
        State::Downloading => {
            let mut parts = vec![size_text(e)];
            if e.speed > 0.0 {
                parts.push(format!("{}/s", format_bytes(e.speed as u64)));
                if let Some(t) = e.total
                    && t > e.bytes
                {
                    let secs = (t - e.bytes) as f64 / e.speed;
                    parts.push(format!("{} left", format_duration(secs.max(60.0))));
                }
            }
            let text = join(&parts);
            if text.is_empty() { "Starting…".into() } else { text }
        }
        State::Paused | State::Unknown => {
            let restart = if e.quality > 0 && e.bytes > 0 { " (restarts when resumed)" } else { "" };
            format!("{}{restart}", join(&["Paused".into(), size_text(e)]))
        }
        State::Done => {
            let mut s = format_bytes(e.on_disk());
            s.push_str(&quality);
            s
        }
        State::Failed => e.error.clone().unwrap_or_else(|| "Failed".into()),
    }
}

impl Entry {
    /// Bytes of it on this device.
    pub fn on_disk(&self) -> u64 {
        if self.state == State::Done { self.size() } else { self.bytes }
    }

    /// How much of it was watched, for its progress bar.
    pub fn watched_fraction(&self) -> f32 {
        if self.played {
            return 1.0;
        }
        match self.item.runtime_secs() {
            Some(runtime) if runtime > 0.0 => (jellyfin::ticks_to_secs(self.position_ticks) / runtime).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    /// Finished, and what was watched of it still has to sync: its line has an
    /// icon for that.
    pub fn is_unsynced(&self) -> bool {
        self.state == State::Done && self.shows_unsent(Instant::now())
    }

    pub fn is_started(&self) -> bool {
        !self.played && self.position_ticks > 0
    }

    /// When it was last watched, here or on another device (Unix seconds).
    fn last_seen(&self) -> Option<i64> {
        [&self.last_played, &self.played_there].into_iter().filter_map(|at| crate::dates::unix(at.as_deref()?)).max()
    }

    /// The item for a card, as far as it was watched here.
    pub fn item_now(&self) -> Item {
        let mut item = self.item_with_progress();
        if let Some(data) = &mut item.user_data {
            // The server's, from when it was downloaded.
            data.played_percentage = None;
        }
        item
    }
}

/// Space used and free: "8.1 GB of 50 GB used · 120.0 GB free". Empty without
/// downloads.
pub fn space_summary<'a>(list: impl IntoIterator<Item = &'a Entry>, limit: Option<u64>, free: Option<u64>) -> String {
    let (n, bytes) = count(list);
    if n == 0 {
        return String::new();
    }
    let used = match limit {
        Some(limit) => format!("{} of {} GB used", format_bytes(bytes), limit / GB),
        None => format!("{} on disk", format_bytes(bytes)),
    };
    join(&[used, free.map(|f| format!("{} free", format_bytes(f))).unwrap_or_default()])
}

/// "6 episodes (8.1 GB)": what deleting a whole show removes.
pub fn delete_label<'a>(list: impl IntoIterator<Item = &'a Entry>) -> String {
    let (n, bytes) = count(list);
    format!("{n} episode{} ({})", plural(n), format_bytes(bytes))
}

fn count<'a>(list: impl IntoIterator<Item = &'a Entry>) -> (usize, u64) {
    list.into_iter().fold((0, 0), |(n, bytes), e| (n + 1, bytes + e.on_disk()))
}

/// Where watching a show has got to: tells whether a download before another,
/// also of an earlier season, still is to be watched. Specials only count among
/// themselves.
pub struct Unwatched {
    /// The first of the episodes, and of the specials.
    first: [Option<(i32, i32)>; 2],
}

impl Unwatched {
    pub fn of(show: &[Entry]) -> Self {
        let first = |special| show.iter().filter(|e| !e.played && is_special(&e.item) == special).filter_map(Self::number).min();
        Self { first: [first(false), first(true)] }
    }

    fn number(e: &Entry) -> Option<(i32, i32)> {
        Some((e.item.parent_index_number?, e.item.index_number?))
    }

    pub fn is_before(&self, e: &Entry) -> bool {
        self.first[usize::from(is_special(&e.item))].zip(Self::number(e)).is_some_and(|(first, at)| first < at)
    }
}

/// The downloads as the screens list them: shows by name, then films. What
/// another account watched of its downloads isn't shown to `viewer`. Signed
/// out (`None`), everything shows as its owner left it.
pub fn in_order(es: &[Entry], viewer: Option<&Account>) -> Vec<Entry> {
    in_order_where(es, viewer, |_| true)
}

/// [`in_order`] of the `wanted` ones only, without copying the others.
pub fn in_order_where(es: &[Entry], viewer: Option<&Account>, wanted: impl Fn(&Entry) -> bool) -> Vec<Entry> {
    let mut list: Vec<&Entry> = es.iter().filter(|e| !e.removed && wanted(e)).collect();
    // Movies after the shows.
    list.sort_by_cached_key(|e| (e.item.kind != ItemKind::Episode, e.sort_key()));
    let mut list: Vec<Entry> = list.into_iter().cloned().collect();
    for e in list.iter_mut().filter(|e| viewer.is_some_and(|v| !e.belongs_to(v))) {
        e.position_ticks = 0;
        e.played = false;
        e.pending_sync = false;
        e.unplaced = false;
        e.last_played = None;
        e.played_there = None;
        e.item.user_data = None;
    }
    list
}

/// A card on the Downloads screen: a show's downloads together, or a film.
pub struct Group<'a> {
    pub key: String,
    pub series: bool,
    pub title: String,
    pub subtitle: String,
    /// "downloading", "queued", "no-space", "paused", "failed" or "".
    pub state: &'static str,
    /// Some of it is still to come.
    pub active: bool,
    pub failed: bool,
    /// How much has arrived.
    pub progress: f32,
    /// How much of a film was watched.
    pub watched: f32,
    pub played: bool,
    /// What was watched of a film still has to sync.
    pub unsynced: bool,
    /// Finished and not watched.
    pub unwatched: usize,
    pub entries: Vec<&'a Entry>,
}

/// The cards for `list`, in its order. `auto`: whether a show (by its key)
/// auto-downloads.
pub fn group<'a>(list: &'a [Entry], no_room: &HashSet<String>, waits: Option<&str>, auto: impl Fn(&str) -> bool) -> Vec<Group<'a>> {
    grouped(list).into_iter().map(|(key, entries)| group_card(auto(key), key.to_owned(), entries, no_room, waits)).collect()
}

/// The downloads of each show or film with its [`group_key`], in the order
/// they first come.
pub fn grouped<'a>(list: impl IntoIterator<Item = &'a Entry>) -> Vec<(&'a str, Vec<&'a Entry>)> {
    let mut groups: Vec<(&str, Vec<&Entry>)> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for e in list {
        let key = group_key_ref(&e.item);
        let i = *at.entry(key).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[i].1.push(e);
    }
    groups
}

fn group_card<'a>(auto: bool, key: String, entries: Vec<&'a Entry>, no_room: &HashSet<String>, waits: Option<&str>) -> Group<'a> {
    let first = entries[0];
    let series = first.item.kind == ItemKind::Episode;
    let n = entries.len();
    let count = |s: State| entries.iter().filter(|e| e.state == s).count();
    let done = count(State::Done);
    let fails = count(State::Failed);
    let active = entries.iter().any(|e| matches!(e.state, State::Queued | State::Downloading | State::Paused));
    let state = if count(State::Downloading) > 0 {
        "downloading"
    } else if entries.iter().any(|e| e.state == State::Queued && !no_room.contains(&e.id)) {
        "queued"
    } else if entries.iter().any(|e| no_room.contains(&e.id)) {
        "no-space"
    } else if active {
        "paused"
    } else if fails > 0 {
        "failed"
    } else {
        ""
    };
    let bytes: u64 = entries.iter().map(|e| e.size()).sum();
    let subtitle = if series {
        let base = if state == "no-space" {
            format!("Waiting for space · {} of {}", thousands(done), thousands(n))
        } else if fails > 0 {
            // Also while others go on.
            format!("{} failed · {} of {} episodes", thousands(fails), thousands(done), thousands(n))
        } else if active {
            format!("{} of {} episodes", thousands(done), thousands(n))
        } else {
            format!("{} episode{} · {}", thousands(n), plural(n), format_bytes(bytes))
        };
        if auto { format!("{base} · Auto-download") } else { base }
    } else if state == "no-space" {
        no_space_status(first)
    } else if active {
        // How far it is, how fast and how long still, or what it waits for.
        status_text(first, waits)
    } else if first.state == State::Failed {
        // The reason, on the card, so it can be acted on there.
        first.error.clone().unwrap_or_else(|| "Download failed".into())
    } else {
        // With its quality.
        join(&[first.item.production_year.map(|y| y.to_string()).unwrap_or_default(), status_text(first, waits)])
    };
    let total: u64 = entries.iter().map(|e| e.total.unwrap_or(0)).sum();
    let progress = if entries.iter().any(|e| e.state != State::Done && e.total.is_none_or(|t| t == 0)) {
        // The size of some isn't known yet: each counts the same.
        entries.iter().map(|e| e.fraction()).sum::<f32>() / n as f32
    } else if total > 0 {
        let got: u64 = entries.iter().map(|e| if e.state == State::Done { e.total.unwrap_or(0) } else { e.bytes }).sum();
        (got as f64 / total as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    Group {
        key,
        series,
        title: if series {
            first.item.series_name.clone().unwrap_or_else(|| "Unknown series".into())
        } else {
            first.item.name.clone()
        },
        subtitle,
        state,
        active,
        failed: fails > 0,
        progress,
        watched: if series { 0.0 } else { first.watched_fraction() },
        played: entries.iter().all(|e| e.played),
        unsynced: !series && first.is_unsynced(),
        unwatched: entries.iter().filter(|e| !e.played && e.state == State::Done).count(),
        entries,
    }
}

/// How far the downloads of one show are, 0 to 1, as its card has it. `None`
/// while none is on its way.
pub fn coming(show: &[Entry]) -> Option<f32> {
    group(show, &HashSet::new(), None, |_| false).first().filter(|g| g.active).map(|g| g.progress)
}

/// The seasons of `list`, specials last, like on the server.
pub fn seasons_of(list: &[Entry]) -> Vec<i32> {
    let mut seasons: Vec<i32> = list.iter().map(|e| season_of(&e.item)).collect();
    seasons.sort();
    seasons.dedup();
    if seasons.first() == Some(&0) && seasons.len() > 1 {
        seasons.remove(0);
        seasons.push(0);
    }
    seasons
}

pub fn season_name(season: i32) -> String {
    if season == 0 { "Specials".into() } else { format!("Season {season}") }
}

/// The first of a show's downloads `list` that `wanted` says yes to. Specials are
/// listed first, but come last.
fn first_of<'a>(list: impl Iterator<Item = &'a Entry> + Clone, wanted: impl Fn(&Entry) -> bool) -> Option<&'a Entry> {
    let of = |special: bool| list.clone().find(|e| (season_of(&e.item) == 0) == special && wanted(e));
    of(false).or_else(|| of(true))
}

/// The episode Play starts: one already started, else the first unwatched.
pub fn next_of<'a>(list: impl IntoIterator<Item = &'a Entry, IntoIter: Clone>) -> Option<&'a Entry> {
    let list = list.into_iter();
    let ready = || list.clone().filter(|e| e.state == State::Done);
    ready().find(|e| e.is_started()).or_else(|| first_of(ready(), |e| !e.played)).or_else(|| first_of(ready(), |_| true))
}

/// Continue Watching without the server, of the finished downloads `list` in
/// order: what was begun, also once more, the last one first. Then the next
/// episode of each show that isn't there yet, of the one watched last first.
pub fn go_on(list: &[Entry]) -> Vec<&Entry> {
    /// More are too many to look through.
    const MOST: usize = 12;
    let mut out: Vec<&Entry> = list.iter().filter(|e| e.position_ticks > 0).collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.last_seen()));
    let begun: HashSet<&str> = out.iter().map(|e| group_key_ref(&e.item)).collect();
    let mut shows = grouped(list.iter().filter(|e| e.item.kind == ItemKind::Episode && !begun.contains(group_key_ref(&e.item))));
    shows.sort_by_key(|(_, of)| std::cmp::Reverse(of.iter().filter_map(|e| e.last_seen()).max()));
    out.extend(shows.iter().filter_map(|(_, of)| first_of(of.iter().copied(), |e| !e.played)));
    out.truncate(MOST);
    out
}

/// Whether it is an episode of this season or show.
pub fn is_of(e: &Entry, id: &str) -> bool {
    [&e.item.series_id, &e.item.season_id].into_iter().any(|i| i.as_deref() == Some(id))
}

/// What Play on the page of the season or show `id` starts without the
/// server, of the downloads `list` in order. `named`: the episode its button
/// names, which the server chose. Once that was watched here, the one after it.
pub fn next_in<'a>(list: &'a [Entry], id: &str, named: Option<&str>) -> Option<&'a Entry> {
    let of: Vec<&Entry> = list.iter().filter(|e| is_of(e, id)).collect();
    let from = named.and_then(|n| of.iter().position(|e| e.id == n)).map(|at| &of[at..]);
    from.and_then(|on| on.iter().copied().find(|e| e.state == State::Done && !e.played)).or_else(|| next_of(of.iter().copied()))
}

/// "Resume S1 · E3", or "Play" for a film.
pub fn play_label(e: &Entry) -> String {
    let verb = if e.is_started() { "Resume" } else { "Play" };
    let code = if e.item.kind == ItemKind::Episode { subtitle_of(&e.item) } else { String::new() };
    if code.is_empty() { verb.into() } else { format!("{verb} {code}") }
}

/// "6 episodes from 2 seasons downloaded · 8.1 GB", or "2 of 6 episodes …"
/// while some (all but `done`) are still to come. `bytes`: on disk.
pub fn show_meta(done: usize, episodes: usize, seasons: usize, bytes: u64) -> String {
    let from = if seasons > 1 { format!(" from {seasons} seasons") } else { String::new() };
    let of = if done < episodes { format!("{} of ", thousands(done)) } else { String::new() };
    join(&[format!("{of}{} episode{}{from} downloaded", thousands(episodes), plural(episodes)), format_bytes(bytes)])
}
