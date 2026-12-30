//! Watch Together: Jellyfin SyncPlay groups.
//!
//! The server keeps the group's queue and play state. [`Group`] is what one
//! member makes of it: it turns the server's updates and commands into what
//! the player should do ([`Act`]), tells the server when this player is ready
//! or stalls ([`Report`]), and keeps playback in step. Commands carry a server
//! time, turned into local time with a clock offset measured against
//! `/GetUtcTime`; small drift is corrected with playback speed, large drift
//! with a seek. It asks no server and touches no player, so each app does that
//! where its player lives. [`line`] is the connection to the server.

use std::time::{Duration, Instant, SystemTime};

use jellyfin::syncplay::{Command, CommandKind, GroupInfo, GroupState, PlayQueue, PlayerState, QueueReason, TimeSync};
use jellyfin::{Client, Error, Item, ItemKind, secs_to_ticks, ticks_to_secs};

use crate::play::neighbours;

pub mod line;

/// Drift above this is fixed with a seek (seconds).
const SKIP_DRIFT: f64 = 1.0;
/// Drift above this is fixed by playing slightly faster or slower.
const SPEED_DRIFT: f64 = 0.12;
/// Leave playback alone this long after a command or correction.
const SETTLE: Duration = Duration::from_millis(1500);
/// How long a speed correction may run.
const SPEED_WINDOW: Duration = Duration::from_secs(4);
/// Max episodes put in the group queue when playing a show.
const MAX_QUEUE: usize = 50;
/// Drift seeks in a row (without getting back in step) before asking the
/// group to wait and start again together instead.
const MAX_SEEK_FIXES: u32 = 3;
/// Upper bound for how far ahead of the expected position drift seeks aim,
/// to make up for the time the seek itself takes.
const MAX_SEEK_LEAD: f64 = 3.0;

/// The time, here and as the server has it.
#[derive(Debug, Clone)]
pub struct Moment {
    pub server: TimeSync,
    pub wall: SystemTime,
    pub steady: Instant,
}

impl Moment {
    pub fn now(server: TimeSync) -> Self {
        Self { server, wall: SystemTime::now(), steady: Instant::now() }
    }

    /// Seconds until `t` (negative when it has passed).
    fn until(&self, t: SystemTime) -> f64 {
        match t.duration_since(self.wall) {
            Ok(d) => d.as_secs_f64(),
            Err(e) => -e.duration().as_secs_f64(),
        }
    }

    /// Seconds since `t`, 0 before it.
    fn since(&self, t: SystemTime) -> f64 {
        (-self.until(t)).max(0.0)
    }
}

/// What the player should do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// To this many seconds, exactly.
    Seek(f64),
    /// The same, as someone in the group jumped there.
    Jump(f64),
    Pause(bool),
    Speed(f64),
}

/// What the server hears of this player.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Ready, or else Buffering.
    pub ready: bool,
    pub state: PlayerState,
    /// First of all, the group waits for this member again.
    pub rejoins: bool,
}

/// What a new queue means for the player.
#[derive(Debug, Clone, PartialEq)]
pub enum Queued {
    Nothing,
    Stop,
    /// Load `item` at `at` seconds, paused, after sending `report`.
    Play { item: String, at: f64, report: Report },
}

/// What a command means for the player.
#[derive(Debug, Clone, PartialEq)]
pub enum Commanded {
    Nothing,
    Stop,
    /// Do these now, and hand `later` to [`Group::due`] when its time comes.
    Do { acts: Vec<Act>, later: Option<Order> },
}

/// What comes after a file that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The queue is done.
    Over,
    /// Someone else's player was first: the group is on the next one already.
    NextComes,
    /// Ask the server to go on from this entry.
    AskNext(String),
}

/// A command that waits for its time.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    group: u64,
    number: u64,
    entry: String,
    plays: bool,
    when: SystemTime,
    position: Option<f64>,
}

impl Order {
    /// How long to wait for it.
    pub fn delay(&self, now: &Moment) -> Duration {
        Duration::from_secs_f64(now.until(self.when).max(0.0))
    }
}

/// The player, as it is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub position: f64,
    pub paused: bool,
    pub buffering: bool,
    pub seeking: bool,
}

/// What [`Group::tick`] asks for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub act: Option<Act>,
    pub report: Option<Report>,
}

/// The group this app is in.
#[derive(Debug)]
pub struct Group {
    /// Tells it from others this app was in.
    number: u64,
    info: GroupInfo,
    state: GroupState,
    queue: Option<PlayQueue>,
    /// Where the group is, in seconds: there since that time while it plays.
    place: (f64, Option<SystemTime>),
    /// Queue entry loaded in the player (`PlaylistItemId`).
    loaded: Option<String>,
    /// It is only asked for so far: what the player says is about the one
    /// before.
    opening: bool,
    /// Send Ready once the file is loaded and the player is done seeking.
    pending_ready: bool,
    /// A Buffering report was sent and Ready is still owed.
    buffering_sent: bool,
    /// Local time at which the player should be at `.1` seconds, while
    /// the group plays.
    anchor: Option<(SystemTime, f64)>,
    settle_until: Option<Instant>,
    speed_until: Option<Instant>,
    /// The user left the player; the group doesn't wait for us.
    ignoring_wait: bool,
    /// Bumped by every command from the server (and a new queue entry), so
    /// a scheduled Unpause or Pause is skipped once a later one arrived.
    commands: u64,
    /// How far ahead drift seeks aim (seconds): learnt from how far behind
    /// the last ones landed.
    seek_lead: f64,
    /// Drift seeks since playback was last in step.
    seek_fixes: u32,
}

impl Group {
    /// `number`: one that no other group of this app had.
    pub fn new(info: GroupInfo, number: u64) -> Self {
        Self {
            number,
            state: info.state,
            info,
            queue: None,
            place: (0.0, None),
            loaded: None,
            opening: false,
            pending_ready: false,
            buffering_sent: false,
            anchor: None,
            settle_until: None,
            speed_until: None,
            ignoring_wait: false,
            commands: 0,
            seek_lead: 0.0,
            seek_fixes: 0,
        }
    }

    pub fn id(&self) -> &str {
        &self.info.group_id
    }

    pub fn name(&self) -> &str {
        &self.info.group_name
    }

    pub fn state(&self) -> GroupState {
        self.state
    }

    pub fn set_state(&mut self, state: GroupState, now: &Moment) {
        // The command that says so may only go to those who watch.
        match state {
            GroupState::Playing if self.place.1.is_none() => self.place.1 = Some(now.wall),
            GroupState::Paused | GroupState::Waiting => self.place = (self.at(now), None),
            _ => {}
        }
        self.state = state;
    }

    /// Where the group is now.
    fn at(&self, now: &Moment) -> f64 {
        self.place.0 + self.place.1.map_or(0.0, |since| now.since(since).max(0.0))
    }

    /// Its members, `you` first as "name (you)", each with their initial.
    pub fn members(&self, you: &str) -> Vec<(String, String)> {
        you_first(unique(&self.info.participants), you)
    }

    pub fn set_members(&mut self, names: Vec<String>) {
        self.info.participants = names;
    }

    /// The server says again that this app is in it. `reconnected`: after the
    /// connection was lost, when it takes this player for one that has to load
    /// first. Returns whether it has to hear once more not to wait for it.
    pub fn joined_again(&mut self, info: GroupInfo, reconnected: bool) -> bool {
        self.state = info.state;
        self.info = info;
        if reconnected && self.loaded.is_some() && !self.ignoring_wait {
            self.pending_ready = true;
        }
        reconnected && self.ignoring_wait
    }

    /// The title the group is on.
    pub fn item(&self) -> Option<&str> {
        self.queue.as_ref()?.playing().map(|e| e.item_id.as_str())
    }

    /// Whether this player plays the group's title (as opposed to being in a
    /// group with nothing of the group's loaded here).
    pub fn plays_here(&self) -> bool {
        self.loaded.is_some()
    }

    /// Whether this player waits for the others.
    pub fn waits(&self) -> bool {
        self.plays_here() && self.state == GroupState::Waiting
    }

    /// Whether a pause now is someone's doing. A group also pauses everyone
    /// while it waits for a member or a seek.
    pub fn paused_by_hand(&self) -> bool {
        !self.plays_here() || self.state == GroupState::Paused
    }

    /// Ready can go out as soon as the player stands still.
    pub fn owes_ready(&self) -> bool {
        self.pending_ready
    }

    // ----- What the server says -------------------------------------------------

    pub fn on_queue(&mut self, queue: PlayQueue, now: &Moment) -> Queued {
        let starts_playback = matches!(
            queue.reason,
            QueueReason::NewPlaylist | QueueReason::SetCurrentItem | QueueReason::NextItem | QueueReason::PreviousItem
        );
        let empty = queue.playing().is_none();
        // The group kept playing since the update was made.
        let since = queue.last_update.filter(|_| queue.is_playing).map(|at| now.server.to_local(at));
        self.place = (ticks_to_secs(queue.start_position_ticks), since);
        self.queue = Some(queue);
        if empty {
            // Queue cleared: stop if we were playing for the group.
            return if self.loaded.take().is_some() { Queued::Stop } else { Queued::Nothing };
        }
        // Away from the player, it is loaded once the user is back.
        if self.is_out() || !(starts_playback || self.loaded.is_some()) {
            return Queued::Nothing;
        }
        self.load(now)
    }

    /// Loads the entry the group is on, unless it is.
    fn load(&mut self, now: &Moment) -> Queued {
        let Some(entry) = self.queue.as_ref().and_then(|q| q.playing().cloned()) else { return Queued::Nothing };
        if self.loaded.as_deref() == Some(entry.playlist_item_id.as_str()) {
            return Queued::Nothing;
        }
        let start = self.at(now);
        self.loaded = Some(entry.playlist_item_id.clone());
        self.opening = true;
        self.pending_ready = false;
        self.buffering_sent = true;
        self.anchor = None;
        self.commands += 1;
        self.seek_fixes = 0;
        let rejoins = std::mem::replace(&mut self.ignoring_wait, false);
        let state = PlayerState {
            when: now.server.to_server(now.wall),
            position_ticks: secs_to_ticks(start),
            is_playing: false,
            playlist_item_id: entry.playlist_item_id,
        };
        Queued::Play { item: entry.item_id, at: start, report: Report { ready: false, state, rejoins } }
    }

    /// `position`: the player's, if it has one.
    pub fn on_command(&mut self, cmd: &Command, position: Option<f64>, now: &Moment) -> Commanded {
        self.commands += 1;
        if cmd.command == CommandKind::Stop {
            self.anchor = None;
            return if self.loaded.take().is_some() { Commanded::Stop } else { Commanded::Nothing };
        }
        let when = cmd.when.map(|w| now.server.to_local(w)).unwrap_or(now.wall);
        let target = cmd.position_ticks.map(ticks_to_secs);
        // The server also sends one player that is out of step to where the group
        // already is.
        let corrects = target.is_some_and(|target| (target - self.at(now)).abs() < 0.5);
        let entry = self.queue.as_ref().and_then(|q| q.playing()).map(|e| e.playlist_item_id.as_str());
        if entry == Some(cmd.playlist_item_id.as_str()) {
            let since = (cmd.command == CommandKind::Unpause).then_some(when);
            self.place = (target.unwrap_or_else(|| self.at(now)), since);
        }
        // Commands for another queue entry (or while we're not playing) don't
        // apply, nor while the user is away from it.
        if self.loaded.as_deref() != Some(cmd.playlist_item_id.as_str()) || self.ignoring_wait {
            return Commanded::Nothing;
        }
        let order = |plays, position| Order {
            group: self.number,
            number: self.commands,
            entry: cmd.playlist_item_id.clone(),
            plays,
            when,
            position,
        };
        match cmd.command {
            CommandKind::Unpause => {
                let target = target.or(position).unwrap_or(0.0);
                // Get there early so the start is instant.
                let acts = if now.until(when) > 0.0 { vec![Act::Seek(target)] } else { Vec::new() };
                Commanded::Do { acts, later: Some(order(true, Some(target))) }
            }
            CommandKind::Pause => Commanded::Do { acts: Vec::new(), later: Some(order(false, target)) },
            CommandKind::Seek => {
                self.anchor = None;
                self.speed_until = None;
                self.pending_ready = true;
                let mut acts = vec![Act::Pause(true), Act::Speed(1.0)];
                acts.extend(target.map(if corrects { Act::Seek } else { Act::Jump }));
                Commanded::Do { acts, later: None }
            }
            _ => Commanded::Nothing,
        }
    }

    /// Its time has come. Nothing when a later command arrived meanwhile (a
    /// Seek or Pause after an Unpause that was still waiting).
    pub fn due(&mut self, order: &Order, position: Option<f64>, now: &Moment) -> Vec<Act> {
        let entry = self.queue.as_ref().and_then(|q| q.playing()).map(|e| e.playlist_item_id.as_str());
        if order.group != self.number
            || order.number != self.commands
            || entry != Some(order.entry.as_str())
            || self.ignoring_wait
        {
            return Vec::new();
        }
        let at = position.unwrap_or(0.0);
        let mut acts = Vec::new();
        if order.plays {
            let from = order.position.unwrap_or(at);
            let target = from + now.since(order.when);
            if (at - target).abs() > 0.25 {
                acts.push(Act::Seek(target));
            }
            acts.push(Act::Pause(false));
            self.anchor = Some((order.when, from));
            self.settle_until = Some(now.steady + SETTLE);
            self.seek_fixes = 0;
        } else {
            acts.extend([Act::Pause(true), Act::Speed(1.0)]);
            if let Some(p) = order.position.filter(|p| (at - p).abs() > 0.1) {
                acts.push(Act::Seek(p));
            }
            self.anchor = None;
            self.speed_until = None;
        }
        acts
    }

    // ----- What the player says -------------------------------------------------

    /// The player finished loading a file.
    pub fn file_loaded(&mut self) {
        self.opening = false;
        if self.loaded.is_some() {
            self.pending_ready = true;
        }
    }

    /// Called several times a second while a file is loaded.
    pub fn tick(&mut self, look: Look, now: &Moment) -> Step {
        let Some(entry) = self.loaded.clone().filter(|_| !(self.ignoring_wait || self.opening)) else {
            return Step::default();
        };
        let report = |ready, is_playing| Report {
            ready,
            state: PlayerState {
                when: now.server.to_server(now.wall),
                position_ticks: secs_to_ticks(look.position),
                is_playing,
                playlist_item_id: entry.clone(),
            },
            rejoins: false,
        };
        let says = |report| Step { act: None, report: Some(report) };
        let does = |act| Step { act: Some(act), report: None };
        if self.pending_ready {
            // Ready after loading or a seek.
            if look.seeking || look.buffering {
                return Step::default();
            }
            self.pending_ready = false;
            self.buffering_sent = false;
            return says(report(true, !look.paused));
        }
        // Stalled while the group plays: make it wait for us.
        if look.buffering && !self.buffering_sent && self.anchor.is_some() {
            self.buffering_sent = true;
            return says(report(false, true));
        }
        if !look.buffering && self.buffering_sent {
            self.buffering_sent = false;
            return says(report(true, !look.paused));
        }

        // Drift correction while the group plays.
        let Some((when, from)) = self.anchor else { return Step::default() };
        if look.paused || look.buffering || look.seeking || self.settle_until.is_some_and(|t| now.steady < t) {
            return Step::default();
        }
        let expected = from + now.since(when);
        let drift = look.position - expected;
        if let Some(until) = self.speed_until {
            if drift.abs() < 0.03 || now.steady >= until {
                self.speed_until = None;
                return does(Act::Speed(1.0));
            }
            return Step::default();
        }
        if drift.abs() > SKIP_DRIFT {
            self.settle_until = Some(now.steady + SETTLE);
            if self.seek_fixes > 0 {
                // The last drift seek didn't get us in step: aim further
                // ahead next time, by how far behind it landed.
                self.seek_lead = next_seek_lead(self.seek_lead, drift);
            }
            self.seek_fixes += 1;
            if self.seek_fixes > MAX_SEEK_FIXES {
                // Seeking keeps missing (a slow stream): let the group wait
                // for us and start again together. The Ready that follows is
                // sent after this Buffering.
                log::info!("syncplay: still out of step after {MAX_SEEK_FIXES} seeks; asking the group to wait");
                self.seek_fixes = 0;
                self.anchor = None;
                self.pending_ready = true;
                self.buffering_sent = true;
                return Step { act: Some(Act::Speed(1.0)), report: Some(report(false, true)) };
            }
            return does(Act::Seek(expected + self.seek_lead));
        }
        if drift.abs() > SPEED_DRIFT {
            self.speed_until = Some(now.steady + SPEED_WINDOW);
            // Make up the drift over about two seconds.
            return does(Act::Speed((1.0 - drift / 2.0).clamp(0.9, 1.1)));
        }
        self.seek_fixes = 0;
        Step::default()
    }

    /// The user closed the player: the group goes on without waiting for us,
    /// which the server has to hear. Playing something for the group brings us
    /// back. Returns whether anything of the group's played here.
    pub fn stop_here(&mut self) -> bool {
        if self.loaded.take().is_none() {
            return false;
        }
        self.anchor = None;
        self.pending_ready = false;
        self.buffering_sent = false;
        self.speed_until = None;
        self.ignoring_wait = true;
        true
    }

    /// The user is away from the player, with the group's title still in it.
    /// The server has to hear that it needn't wait. Returns whether that is
    /// news.
    pub fn step_out(&mut self) -> bool {
        if self.loaded.is_none() || self.ignoring_wait {
            return false;
        }
        self.anchor = None;
        self.speed_until = None;
        self.ignoring_wait = true;
        true
    }

    pub fn is_out(&self) -> bool {
        self.loaded.is_some() && self.ignoring_wait
    }

    /// And back again. `None`: it wasn't away. With [`Queued::Nothing`] the
    /// server has to hear that it waits for us again, and answers the Ready
    /// that follows with what the group does. The group may also have gone on
    /// to another title, which is loaded then.
    pub fn step_in(&mut self, now: &Moment) -> Option<Queued> {
        if !self.is_out() {
            return None;
        }
        let queued = self.load(now);
        if queued == Queued::Nothing {
            self.ignoring_wait = false;
            self.pending_ready = true;
        }
        Some(queued)
    }

    // ----- What the user asks for -----------------------------------------------

    /// The group is on a title that this player doesn't have.
    pub fn can_watch(&self) -> bool {
        self.item().is_some() && !self.plays_here()
    }

    /// Loads that title: back in after closing the player.
    pub fn watch(&mut self, now: &Moment) -> Queued {
        self.load(now)
    }

    /// Play / pause pressed: whether to ask for a pause. `paused`: the player.
    pub fn toggles_to_pause(&self, paused: bool) -> bool {
        match self.state {
            GroupState::Playing => true,
            GroupState::Paused | GroupState::Idle => false,
            _ => !paused,
        }
    }

    /// The queue entry the group is on, and whether there are some before and
    /// after it.
    pub fn neighbours(&self) -> Option<(String, bool, bool)> {
        let q = self.queue.as_ref()?;
        let entry = q.playing()?.playlist_item_id.clone();
        let i = usize::try_from(q.playing_item_index).ok()?;
        Some((entry, i > 0, i + 1 < q.playlist.len()))
    }

    /// The file ended here.
    pub fn file_ended(&mut self) -> Ended {
        if self.opening && self.loaded.is_some() {
            return Ended::NextComes;
        }
        self.anchor = None;
        let has_next = self.neighbours().is_some_and(|(.., next)| next);
        if !has_next {
            self.loaded = None;
        }
        self.loaded.clone().map_or(Ended::Over, Ended::AskNext)
    }
}

/// How far ahead the next drift seek should aim, after the last one still
/// left us `drift` seconds off (negative: behind the group).
fn next_seek_lead(lead: f64, drift: f64) -> f64 {
    (lead - drift).clamp(0.0, MAX_SEEK_LEAD)
}

// ===========================================================================
// What to play, and words
// ===========================================================================

/// The queue that starts with `item`: the episodes that
/// [`neighbours`](crate::play::neighbours) has after it follow. `marks` puts on
/// an item what the server doesn't know yet, `again` as there.
pub async fn queue_from(client: &Client, item: &Item, marks: impl Fn(Item) -> Item, again: Option<Item>) -> Vec<String> {
    let mut ids = vec![item.id.clone()];
    if item.kind == ItemKind::Episode
        && let Some(series) = &item.series_id
        && let Ok(eps) = client.episodes(series, None).await
    {
        let eps: Vec<Item> = eps.into_iter().map(marks).collect();
        let after = neighbours(&eps, &item.id, again.as_ref().map(|e| e.id.as_str())).1;
        ids.extend(after.into_iter().take(MAX_QUEUE - 1).map(|e| e.id));
    }
    ids
}

/// "Meridian · S2 · E5 · Low Water"
pub fn title_of(item: &Item) -> String {
    title_with(item, item.name.clone())
}

/// The same without the name of an episode that isn't started: "Hide
/// spoilers".
pub fn safe_title_of(item: &Item) -> String {
    title_with(item, crate::cards::safe_name(item))
}

fn title_with(item: &Item, name: String) -> String {
    let mut parts = Vec::new();
    if let Some(series) = item.series_name.clone().filter(|s| !s.is_empty()) {
        parts.push(series);
        if let (Some(s), Some(e)) = (item.parent_index_number, item.index_number) {
            parts.push(format!("S{s} · E{e}"));
        }
    }
    if !name.is_empty() {
        parts.push(name);
    }
    parts.join(" · ")
}

/// What a new group is called when nobody named it.
pub fn default_name(user: &str) -> String {
    if user.is_empty() { "Watch Together".into() } else { format!("{user}'s group") }
}

/// `server` is the server's name, so the sentence says which one; "" falls
/// back to "the server".
pub fn error_text(what: &str, e: &Error, server: &str) -> String {
    let server = if server.is_empty() { "the server" } else { server };
    match e {
        Error::Forbidden(_) => {
            "Your account isn't allowed to watch together. A server admin can allow it (Dashboard, Users, SyncPlay).".into()
        }
        Error::NotFound(_) => format!("{what}: that group is gone."),
        Error::Unauthorized | Error::NotSignedIn => format!("{what}: your session has ended. Sign in again."),
        e if e.is_away() => format!("{what}: {server} can't be reached."),
        Error::Status { status, .. } if *status >= 500 => format!("{what}: {server} had a problem. Try again in a moment."),
        _ if e.is_transient() || matches!(e, Error::Socket(_)) => {
            format!("{what}: {server} can't be reached.")
        }
        _ => format!("{what}: {server} didn't answer as expected."),
    }
}

/// Member names without repeats (one user can have several devices in).
pub fn unique(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// The state as the screens' key for its colour and glyph.
pub fn state_key(state: GroupState) -> &'static str {
    match state {
        GroupState::Playing => "playing",
        GroupState::Paused => "paused",
        GroupState::Waiting => "waiting",
        _ => "idle",
    }
}

pub fn state_label(state: GroupState, in_group: bool) -> &'static str {
    match state {
        GroupState::Playing => "Playing",
        GroupState::Paused => "Paused",
        GroupState::Waiting if in_group => "Waiting for everyone…",
        GroupState::Waiting => "Starting",
        GroupState::Idle if in_group => "Nothing playing yet. Play something to start.",
        _ => "Nothing playing",
    }
}

fn you_first(mut names: Vec<String>, you: &str) -> Vec<(String, String)> {
    if let Some(i) = names.iter().position(|n| !you.is_empty() && n.eq_ignore_ascii_case(you)) {
        let me = names.remove(i);
        names.insert(0, format!("{me} (you)"));
    }
    names
        .into_iter()
        .map(|n| {
            let initial = n.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            (n, initial)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::syncplay::QueueItem;

    const T0: u64 = 1_800_000_000;

    /// `secs` after the start, on a clock that agrees with the server's.
    struct Clock(Instant);

    impl Clock {
        fn at(&self, secs: f64) -> Moment {
            Moment {
                server: TimeSync::default(),
                wall: wall(secs),
                steady: self.0 + Duration::from_secs_f64(secs),
            }
        }
    }

    fn wall(secs: f64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(T0) + Duration::from_secs_f64(secs)
    }

    fn queue(ids: &[&str], at: i32, reason: QueueReason) -> PlayQueue {
        PlayQueue {
            reason,
            last_update: None,
            playlist: ids.iter().map(|id| QueueItem { item_id: format!("item-{id}"), playlist_item_id: (*id).into() }).collect(),
            playing_item_index: at,
            start_position_ticks: 0,
            is_playing: false,
            ..Default::default()
        }
    }

    fn command(kind: CommandKind, entry: &str, when: f64, position: Option<f64>) -> Command {
        Command {
            group_id: "g".into(),
            playlist_item_id: entry.into(),
            when: wall(when).try_into().ok(),
            position_ticks: position.map(secs_to_ticks),
            command: kind,
            emitted_at: None,
        }
    }

    fn look(position: f64) -> Look {
        Look { position, paused: false, buffering: false, seeking: false }
    }

    /// In a group that has just started entry "a", at 0 s.
    fn playing(clock: &Clock) -> Group {
        let mut g = Group::new(GroupInfo { group_id: "g".into(), ..Default::default() }, 1);
        assert!(matches!(g.on_queue(queue(&["a", "b"], 0, QueueReason::NewPlaylist), &clock.at(0.0)), Queued::Play { .. }));
        g.file_loaded();
        assert!(g.tick(Look { paused: true, ..look(0.0) }, &clock.at(0.0)).report.is_some_and(|r| r.ready));
        let Commanded::Do { later: Some(order), .. } = g.on_command(&command(CommandKind::Unpause, "a", 0.0, Some(0.0)), Some(0.0), &clock.at(0.0)) else {
            panic!("an order")
        };
        assert_eq!(g.due(&order, Some(0.0), &clock.at(0.0)), [Act::Pause(false)]);
        g.set_state(GroupState::Playing, &clock.at(0.0));
        g
    }

    #[test]
    fn a_new_queue_is_loaded_at_its_place() {
        let clock = Clock(Instant::now());
        let mut g = Group::new(GroupInfo::default(), 1);
        let mut q = queue(&["a"], 0, QueueReason::NewPlaylist);
        (q.start_position_ticks, q.is_playing, q.last_update) = (secs_to_ticks(60.0), true, wall(0.0).try_into().ok());
        let Queued::Play { item, at, report } = g.on_queue(q.clone(), &clock.at(5.0)) else { panic!("play") };
        assert_eq!((item.as_str(), at.round(), report.ready, report.rejoins), ("item-a", 65.0, false, false));
        assert!(g.plays_here());
        // The same entry again isn't loaded again.
        assert_eq!(g.on_queue(q, &clock.at(6.0)), Queued::Nothing);
        // More queued behind it starts nothing, for someone who left.
        assert!(g.stop_here());
        assert_eq!(g.on_queue(queue(&["a", "b"], 0, QueueReason::Queue), &clock.at(7.0)), Queued::Nothing);
        let Queued::Play { report, .. } = g.on_queue(queue(&["a", "b"], 1, QueueReason::NextItem), &clock.at(8.0)) else {
            panic!("play")
        };
        assert!(report.rejoins, "the group waits for us again");
        assert_eq!(g.on_queue(queue(&[], -1, QueueReason::NewPlaylist), &clock.at(9.0)), Queued::Stop);
    }

    #[test]
    fn a_later_command_cancels_one_that_waits() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        let play = g.on_command(&command(CommandKind::Unpause, "a", 12.0, Some(30.0)), Some(10.0), &clock.at(10.0));
        let Commanded::Do { acts, later: Some(order) } = play else { panic!("an order") };
        // There early, so that the start is instant.
        assert_eq!(acts, [Act::Seek(30.0)]);
        assert_eq!(order.delay(&clock.at(10.0)).as_secs_f64().round(), 2.0);
        let seek = g.on_command(&command(CommandKind::Seek, "a", 10.0, Some(90.0)), Some(30.0), &clock.at(11.0));
        assert_eq!(seek, Commanded::Do { acts: vec![Act::Pause(true), Act::Speed(1.0), Act::Jump(90.0)], later: None });
        assert_eq!(g.due(&order, Some(90.0), &clock.at(12.0)), []);
        // Ready only once it is there.
        assert_eq!(g.tick(Look { seeking: true, ..look(90.0) }, &clock.at(12.0)), Step::default());
        assert!(g.tick(Look { paused: true, ..look(90.0) }, &clock.at(12.5)).report.is_some_and(|r| r.ready));
    }

    #[test]
    fn a_late_start_catches_up_and_a_pause_lands_together() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        let Commanded::Do { later: Some(order), .. } = g.on_command(&command(CommandKind::Unpause, "a", 20.0, Some(20.0)), Some(20.0), &clock.at(23.0)) else {
            panic!("an order")
        };
        assert_eq!(g.due(&order, Some(20.0), &clock.at(23.0)), [Act::Seek(23.0), Act::Pause(false)]);
        let Commanded::Do { later: Some(order), .. } = g.on_command(&command(CommandKind::Pause, "a", 25.0, Some(25.0)), None, &clock.at(24.9)) else {
            panic!("an order")
        };
        assert_eq!(g.due(&order, Some(25.3), &clock.at(25.0)), [Act::Pause(true), Act::Speed(1.0), Act::Seek(25.0)]);
        // Commands for another entry aren't ours.
        assert_eq!(g.on_command(&command(CommandKind::Pause, "b", 30.0, None), None, &clock.at(30.0)), Commanded::Nothing);
        assert_eq!(g.on_command(&command(CommandKind::Stop, "a", 30.0, None), None, &clock.at(30.0)), Commanded::Stop);
        assert!(!g.plays_here());
    }

    #[test]
    fn small_drift_changes_the_speed_and_large_drift_seeks() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        assert_eq!(g.tick(look(0.0), &clock.at(1.0)), Step::default(), "it settles first");
        // Half a second behind.
        assert_eq!(g.tick(look(9.5), &clock.at(10.0)).act, Some(Act::Speed(1.1)));
        assert_eq!(g.tick(look(10.7), &clock.at(11.0)).act, None);
        assert_eq!(g.tick(look(11.99), &clock.at(12.0)).act, Some(Act::Speed(1.0)));
        // Three seconds behind, and every seek lands two behind.
        assert_eq!(g.tick(look(17.0), &clock.at(20.0)).act, Some(Act::Seek(20.0)));
        assert_eq!(g.tick(look(18.0), &clock.at(21.0)).act, None, "it settles first");
        assert_eq!(g.tick(look(20.0), &clock.at(22.0)).act, Some(Act::Seek(24.0)));
        assert_eq!(g.tick(look(22.0), &clock.at(24.0)).act, Some(Act::Seek(27.0)), "at most three ahead");
        let step = g.tick(look(24.0), &clock.at(26.0));
        assert_eq!(step.act, Some(Act::Speed(1.0)));
        assert!(step.report.is_some_and(|r| !r.ready), "the group waits instead");
        assert!(g.tick(look(24.0), &clock.at(26.1)).report.is_some_and(|r| r.ready));
    }

    #[test]
    fn a_stall_makes_the_group_wait() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        let stalled = Look { buffering: true, ..look(5.0) };
        assert!(g.tick(stalled, &clock.at(5.0)).report.is_some_and(|r| !r.ready));
        assert_eq!(g.tick(stalled, &clock.at(6.0)), Step::default(), "said once");
        assert!(g.tick(look(5.0), &clock.at(7.0)).report.is_some_and(|r| r.ready));
    }

    #[test]
    fn stepping_out_and_in_again() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        assert!(g.step_out() && !g.step_out() && g.is_out());
        assert_eq!(g.tick(Look { paused: true, ..look(5.0) }, &clock.at(9.0)), Step::default());
        let pause = command(CommandKind::Pause, "a", 9.0, Some(9.0));
        assert_eq!(g.on_command(&pause, Some(5.0), &clock.at(9.0)), Commanded::Nothing);
        assert_eq!((g.step_in(&clock.at(9.5)), g.step_in(&clock.at(9.5))), (Some(Queued::Nothing), None));
        assert!(g.tick(Look { paused: true, ..look(5.0) }, &clock.at(10.0)).report.is_some_and(|r| r.ready));
        // The group goes on without us, and we go there once we are back.
        assert!(g.step_out());
        assert_eq!(g.on_queue(queue(&["a", "b"], 1, QueueReason::NextItem), &clock.at(20.0)), Queued::Nothing);
        let Some(Queued::Play { item, report, .. }) = g.step_in(&clock.at(30.0)) else { panic!("play") };
        assert_eq!((item.as_str(), report.rejoins, g.is_out()), ("item-b", true, false));
        // Closed for good: nothing to come back to by itself.
        assert!(!g.can_watch() && g.stop_here() && g.step_in(&clock.at(31.0)).is_none());
        assert!(g.can_watch());
        let Queued::Play { item, report, .. } = g.watch(&clock.at(32.0)) else { panic!("play") };
        assert_eq!((item.as_str(), report.rejoins, g.can_watch()), ("item-b", true, false));
    }

    #[test]
    fn back_after_a_lost_connection() {
        let clock = Clock(Instant::now());
        let info = || GroupInfo { group_id: "g".into(), ..Default::default() };
        let mut g = playing(&clock);
        assert!(!g.joined_again(info(), false) && !g.owes_ready());
        assert!(!g.joined_again(info(), true) && g.owes_ready());
        g.stop_here();
        assert!(g.joined_again(info(), true), "the server forgot that it needn't wait");
    }

    #[test]
    fn the_queue_goes_on_until_its_end() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        assert_eq!(g.neighbours(), Some(("a".into(), false, true)));
        assert_eq!(g.file_ended(), Ended::AskNext("a".into()));
        g.on_queue(queue(&["a", "b"], 1, QueueReason::NextItem), &clock.at(1.0));
        assert_eq!(g.neighbours(), Some(("b".into(), true, false)));
        // The one before ends here only now: the next mustn't be skipped for it.
        assert_eq!(g.file_ended(), Ended::NextComes);
        let old = Look { position: 1800.0, paused: false, buffering: false, seeking: false };
        assert_eq!(g.tick(old, &clock.at(1.1)), Step::default());
        g.file_loaded();
        assert_eq!(g.file_ended(), Ended::Over);
        assert!(!g.plays_here());
    }

    #[test]
    fn watching_again_starts_where_the_group_is_by_now() {
        let clock = Clock(Instant::now());
        let mut g = playing(&clock);
        g.stop_here();
        // Nothing plays here, but the group is still followed.
        g.on_command(&command(CommandKind::Unpause, "a", 10.0, Some(100.0)), None, &clock.at(9.0));
        g.on_command(&command(CommandKind::Pause, "a", 40.0, Some(130.0)), None, &clock.at(40.0));
        let Queued::Play { at, .. } = g.watch(&clock.at(7000.0)) else { panic!("play") };
        assert_eq!(at, 130.0);
        // Only the state arrives, for those who don't watch.
        g.stop_here();
        g.set_state(GroupState::Playing, &clock.at(7000.0));
        g.set_state(GroupState::Paused, &clock.at(7020.0));
        let Queued::Play { at, .. } = g.watch(&clock.at(9000.0)) else { panic!("play") };
        assert!((at - 150.0).abs() < 0.01, "{at}");
    }

    #[test]
    fn you_come_first_with_initials() {
        let m = you_first(vec!["kim".into(), "Mara".into(), "ola".into()], "mara");
        assert_eq!(m[0], ("Mara (you)".to_string(), "M".to_string()));
        assert_eq!(m[1], ("kim".to_string(), "K".to_string()));
        assert_eq!(you_first(vec!["kim".into()], "").len(), 1);
    }

    #[test]
    fn error_text_is_plain() {
        let t = error_text("Couldn't join the group", &Error::Forbidden("x".into()), "");
        assert!(!t.contains("forbidden"));
        let t = error_text("Couldn't join the group", &Error::Socket("x".into()), "");
        assert_eq!(t, "Couldn't join the group: the server can't be reached.");
        let t = error_text("Couldn't list groups", &Error::Socket("x".into()), "Living Room");
        assert_eq!(t, "Couldn't list groups: Living Room can't be reached.");
    }

    #[test]
    fn drift_seeks_aim_ahead_by_how_far_behind_they_landed() {
        // Landed 1.4 s behind: aim 1.4 s ahead next time.
        assert!((next_seek_lead(0.0, -1.4) - 1.4).abs() < 1e-9);
        // Still 1.2 s behind with that lead: aim further.
        assert!((next_seek_lead(1.4, -1.2) - 2.6).abs() < 1e-9);
        // Overshot: aim less far, never behind.
        assert!((next_seek_lead(1.0, 1.5) - 0.0).abs() < 1e-9);
        // Capped.
        assert_eq!(next_seek_lead(2.5, -4.0), MAX_SEEK_LEAD);
    }
}
